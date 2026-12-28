// Copyright (c) Microsoft. All rights reserved.

using Prompty.Core.Tracing;

namespace Prompty.Core;

/// <summary>
/// Orchestrates the Prompty pipeline: render → parse → execute → process.
/// All methods accept either a file path or a pre-loaded Prompty instance.
/// </summary>
public static class Pipeline
{
    private static void EmitFailedTurnEnd(EventCallback? onEvent, Exception exception, int iterations, object? response = null)
    {
        var payload = new Dictionary<string, object?>
        {
            ["iterations"] = iterations,
            ["status"] = exception is OperationCanceledException ? "cancelled" : "error"
        };
        if (response is not null)
        {
            payload["response"] = response;
        }
        AgentEvents.EmitEvent(onEvent, AgentEventType.TurnEnd, payload);
    }

    // -----------------------------------------------------------------------
    // Input Validation
    // -----------------------------------------------------------------------

    /// <summary>
    /// Validates inputs against the agent's declared input schema.
    /// Fills in defaults for missing optional inputs.
    /// </summary>
    public static Dictionary<string, object?> ValidateInputs(Agent agent, Dictionary<string, object?>? inputs)
    {
        var result = inputs is not null
            ? new Dictionary<string, object?>(inputs)
            : new Dictionary<string, object?>();

        if (agent.Inputs is null || agent.Inputs.Count == 0)
            return result;

        foreach (var prop in agent.Inputs)
        {
            if (string.IsNullOrEmpty(prop.Name))
                continue;

            if (result.ContainsKey(prop.Name))
                continue;

            if (prop.Default is not null)
            {
                result[prop.Name] = prop.Default;
            }
            else if (prop.Example is not null)
            {
                result[prop.Name] = prop.Example;
            }
            else if (prop.Required == true)
            {
                throw new ArgumentException(
                    $"Required input '{prop.Name}' is missing and has no default value.");
            }
        }

        return result;
    }

    // -----------------------------------------------------------------------
    // Pipeline Steps
    // -----------------------------------------------------------------------

    /// <summary>
    /// Render the agent's instructions template with the given inputs.
    /// </summary>
    public static async Task<string> RenderAsync(Agent agent, Dictionary<string, object?> inputs)
    {
        return await Trace.TraceAsync<string>("Prompty.Core.Pipeline.RenderAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name, ["inputs"] = inputs });
            var formatKind = agent.Template?.Format?.Kind ?? "jinja2";
            var renderer = InvokerRegistry.GetRenderer(formatKind);
            var template = agent.Instructions ?? "";
            var result = await renderer.RenderAsync(agent, template, inputs);
            return result;
        });
    }

    /// <summary>
    /// Parse rendered text into a list of Messages.
    /// </summary>
    public static async Task<List<Message>> ParseAsync(Agent agent, string rendered, Dictionary<string, object?>? context)
    {
        return await Trace.TraceAsync<List<Message>>("Prompty.Core.Pipeline.ParseAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name });
            var parserKind = agent.Template?.Parser?.Kind ?? "prompty";
            var parser = InvokerRegistry.GetParser(parserKind);
            return await parser.ParseAsync(agent, rendered, null);
        });
    }

    /// <summary>
    /// Execute an LLM call with the given messages.
    /// </summary>
    public static async Task<object> ExecuteAsync(Agent agent, List<Message> messages)
    {
        return await Trace.TraceAsync<object>("Prompty.Core.Pipeline.ExecuteAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name, ["message_count"] = messages.Count });
            var provider = agent.Model?.Provider ?? "openai";
            var executor = InvokerRegistry.GetExecutor(provider);
            return await executor.ExecuteAsync(agent, messages);
        });
    }

    /// <summary>
    /// Post-process a raw LLM response.
    /// </summary>
    public static async Task<object> ProcessAsync(Agent agent, object response)
    {
        return await Trace.TraceAsync<object>("Prompty.Core.Pipeline.ProcessAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name });
            var provider = agent.Model?.Provider ?? "openai";
            var processor = InvokerRegistry.GetProcessor(provider);
            return await processor.ProcessAsync(agent, response);
        });
    }

    // -----------------------------------------------------------------------
    // Composed Operations
    // -----------------------------------------------------------------------

    /// <summary>
    /// Render + Parse: produce messages ready for execution.
    /// Handles input validation, template rendering, parsing, and thread expansion.
    /// </summary>
    public static async Task<List<Message>> PrepareAsync(
        Agent agent,
        Dictionary<string, object?>? inputs = null)
    {
        return await Trace.TraceAsync<List<Message>>("Prompty.Core.Pipeline.PrepareAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name, ["inputs"] = inputs });
            var validatedInputs = ValidateInputs(agent, inputs);

            var parserKind = agent.Template?.Parser?.Kind ?? "prompty";
            var parser = InvokerRegistry.GetParser(parserKind);

            string rendered;
            Dictionary<string, object?>? parserContext = null;

            // Strict mode defaults on; only an explicit `strict: false` skips the nonce pre-render.
            if (parser is IPreRenderable preRenderable && agent.Template?.Format?.Strict != false)
            {
                var (sanitized, ctx) = preRenderable.PreRender(agent.Instructions ?? "");
                parserContext = ctx;
                var formatKind = agent.Template?.Format?.Kind ?? "jinja2";
                var renderer = InvokerRegistry.GetRenderer(formatKind);
                rendered = await renderer.RenderAsync(agent, sanitized, validatedInputs);
            }
            else
            {
                rendered = await RenderAsync(agent, validatedInputs);
            }

            var messages = await parser.ParseAsync(agent, rendered, parserContext);
            messages = ExpandThreadMarkers(messages, validatedInputs);
            return messages;
        });
    }

    /// <summary>
    /// Execute + Process: send messages to LLM and post-process the response.
    /// Standalone building block with its own trace span.
    /// </summary>
    public static async Task<object> RunAsync(
        Agent agent,
        List<Message> messages,
        bool raw = false)
    {
        return await Trace.TraceAsync<object>("prompty.run", async (emit) =>
        {
            emit("signature", "prompty.run");
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name, ["message_count"] = messages.Count });
            var response = await ExecuteAsync(agent, messages);
            if (raw) return response;
            return await ProcessAsync(agent, response);
        });
    }

    /// <summary>
    /// Full pipeline: Load (if path) → Prepare → Run.
    /// </summary>
    public static async Task<object> InvokeAsync(
        string path,
        Dictionary<string, object?>? inputs = null,
        bool raw = false)
    {
        return await Trace.TraceAsync<object>("Prompty.Core.Pipeline.InvokeAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["path"] = path, ["inputs"] = inputs });
            var agent = PromptyLoader.Load(path);
            return await InvokeAsync(agent, inputs, raw);
        });
    }

    /// <summary>
    /// Full pipeline: Prepare → Execute → Process (directly, not via RunAsync).
    /// </summary>
    public static async Task<object> InvokeAsync(
        Agent agent,
        Dictionary<string, object?>? inputs = null,
        bool raw = false)
    {
        return await Trace.TraceAsync<object>("Prompty.Core.Pipeline.InvokeAsync", async (emit) =>
        {
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name, ["inputs"] = inputs });
            var messages = await PrepareAsync(agent, inputs);
            var response = await ExecuteAsync(agent, messages);
            if (raw) return response;
            return await ProcessAsync(agent, response);
        });
    }

    // -----------------------------------------------------------------------
    // Turn — conversational round-trip (prepare + [agent loop with tools] + process)
    // -----------------------------------------------------------------------

    /// <summary>
    /// Conversational round-trip: Prepare → [Execute → check tool_calls → execute tools → loop] → Process.
    /// If no tools are provided, performs a single Prepare → Execute → Process pass.
    /// Calls executor and processor directly (not via RunAsync).
    /// </summary>
    public static async Task<object> TurnAsync(
        Agent agent,
        Dictionary<string, object?>? inputs = null,
        Dictionary<string, Func<string, Task<string>>>? tools = null,
        int maxIterations = 10,
        bool raw = false,
        int? turnNumber = null,
        EventCallback? onEvent = null,
        CancellationToken cancellationToken = default,
        int? contextBudget = null,
        Guardrails? guardrails = null,
        Steering? steering = null,
        bool parallelToolCalls = false,
        int maxLlmRetries = 3,
        CompactionStrategy? compaction = null)
    {
        var label = turnNumber.HasValue ? $"turn {turnNumber.Value}" : "turn";
        return await Trace.TraceAsync<object>($"prompty.turn", async (emit) =>
        {
            emit("signature", "prompty.turn");
            emit("inputs", new Dictionary<string, object?> { ["agent"] = agent.Name, ["label"] = label, ["maxIterations"] = maxIterations });
            var messages = await PrepareAsync(agent, inputs);
            AgentEvents.EmitEvent(onEvent, AgentEventType.TurnStart,
                new Dictionary<string, object?>
                {
                    ["agent"] = agent.Name,
                    ["inputs"] = inputs ?? new Dictionary<string, object?>(),
                    ["maxIterations"] = maxIterations
                });

            // Simple path: no tools on agent, no user tools, and no agent-loop features → single execute + process
            var hasAgentTools = agent.Tools is not null && agent.Tools.Count > 0;
            var hasUserTools = tools is not null && tools.Count > 0;
            var hasAgentFeatures = guardrails is not null || steering is not null || contextBudget is not null;
            if (!hasAgentTools && !hasUserTools && !hasAgentFeatures)
            {
                AgentEvents.EmitEvent(onEvent, AgentEventType.LlmStart,
                    new Dictionary<string, object?>
                    {
                        ["provider"] = agent.Model?.Provider,
                        ["modelId"] = agent.Model?.Id,
                        ["messageCount"] = messages.Count,
                        ["attempt"] = 0
                    });
                object response;
                try
                {
                    response = await ExecuteAsync(agent, messages);
                }
                catch (Exception ex)
                {
                    EmitFailedTurnEnd(onEvent, ex, 0);
                    throw;
                }
                AgentEvents.EmitEvent(onEvent, AgentEventType.LlmComplete, new Dictionary<string, object?>());
                if (raw)
                {
                    AgentEvents.EmitEvent(onEvent, AgentEventType.TurnEnd,
                        new Dictionary<string, object?> { ["iterations"] = 0, ["status"] = "success", ["response"] = response });
                    return response;
                }
                object processed;
                try
                {
                    processed = await ProcessAsync(agent, response);
                }
                catch (Exception ex)
                {
                    EmitFailedTurnEnd(onEvent, ex, 0, response);
                    throw;
                }
                AgentEvents.EmitEvent(onEvent, AgentEventType.TurnEnd,
                    new Dictionary<string, object?> { ["iterations"] = 0, ["status"] = "success", ["response"] = processed });
                return processed;
            }

            // Agent loop: execute → check tool_calls → dispatch tools → loop
            var executor = InvokerRegistry.GetExecutor(agent.Model?.Provider ?? "openai");
            object? response2 = null;
            int iteration = 0;

            while (true)
            {
                if (iteration >= maxIterations)
                {
                    EmitFailedTurnEnd(onEvent, new InvalidOperationException("Agent loop exceeded maximum iterations."), iteration);
                    throw new InvalidOperationException(
                        $"Agent loop exceeded maximum iterations ({maxIterations}).");
                }

                // Cancellation check at loop start
                try
                {
                    cancellationToken.ThrowIfCancellationRequested();
                }
                catch (OperationCanceledException)
                {
                    AgentEvents.EmitEvent(onEvent, AgentEventType.Cancelled,
                        new Dictionary<string, object?> { ["iteration"] = iteration, ["reason"] = "cancellation_requested" });
                    EmitFailedTurnEnd(onEvent, new OperationCanceledException(), iteration);
                    throw;
                }

                // Drain steering messages
                if (steering is not null)
                {
                    var steered = steering.Drain();
                    if (steered.Count > 0)
                    {
                        messages.AddRange(steered);
                        AgentEvents.EmitEvent(onEvent, AgentEventType.MessagesUpdated,
                            new Dictionary<string, object?> { ["source"] = "steering", ["count"] = steered.Count });
                    }
                }

                // Context window trimming
                if (contextBudget is not null)
                {
                    var (droppedCount, droppedMessages) = ContextWindow.TrimToContextWindow(messages, contextBudget.Value);
                    if (droppedCount > 0)
                    {
                        AgentEvents.EmitEvent(onEvent, AgentEventType.MessagesUpdated,
                            new Dictionary<string, object?> { ["source"] = "context_trim", ["dropped"] = droppedCount });

                        if (compaction is not null)
                        {
                            await ApplyCompactionAsync(compaction, droppedMessages, messages, onEvent);
                        }
                    }
                }

                // Input guardrail
                if (guardrails is not null)
                {
                    var inputCheck = guardrails.CheckInput(messages);
                    if (!inputCheck.Allowed)
                    {
                        AgentEvents.EmitEvent(onEvent, AgentEventType.Error,
                            new Dictionary<string, object?> { ["guardrail"] = "input", ["reason"] = inputCheck.Reason });
                        EmitFailedTurnEnd(onEvent, new GuardrailError(inputCheck.Reason ?? "Input guardrail denied"), iteration);
                        throw new GuardrailError(inputCheck.Reason ?? "Input guardrail denied");
                    }
                    if (inputCheck.Rewrite is List<Message> rewrittenMessages)
                    {
                        messages = rewrittenMessages;
                    }
                }

                // Cancellation check before LLM call
                try
                {
                    cancellationToken.ThrowIfCancellationRequested();
                }
                catch (OperationCanceledException)
                {
                    AgentEvents.EmitEvent(onEvent, AgentEventType.Cancelled,
                        new Dictionary<string, object?> { ["iteration"] = iteration, ["reason"] = "cancelled_before_llm" });
                    EmitFailedTurnEnd(onEvent, new OperationCanceledException(), iteration);
                    throw;
                }

                AgentEvents.EmitEvent(onEvent, AgentEventType.Status,
                    new Dictionary<string, object?> { ["iteration"] = iteration, ["phase"] = "executing" });

                AgentEvents.EmitEvent(onEvent, AgentEventType.LlmStart,
                    new Dictionary<string, object?>
                    {
                        ["provider"] = agent.Model?.Provider,
                        ["modelId"] = agent.Model?.Id,
                        ["messageCount"] = messages.Count,
                        ["attempt"] = 0,
                        ["iteration"] = iteration
                    });
                try
                {
                    response2 = await InvokeWithRetryAsync(agent, messages, maxLlmRetries, onEvent, cancellationToken);
                }
                catch (Exception ex)
                {
                    EmitFailedTurnEnd(onEvent, ex, iteration);
                    throw;
                }
                AgentEvents.EmitEvent(onEvent, AgentEventType.LlmComplete,
                    new Dictionary<string, object?> { ["iteration"] = iteration });

                // If response is a stream, consume it fully before processing.
                if (response2 is PromptyStream stream)
                {
                    try
                    {
                        await foreach (var chunk in stream)
                        {
                            if (chunk is string tokenText && tokenText.Length > 0)
                            {
                                AgentEvents.EmitEvent(onEvent, AgentEventType.Token,
                                    new Dictionary<string, object?> { ["token"] = tokenText });
                            }
                        }
                    }
                    catch (Exception ex)
                    {
                        EmitFailedTurnEnd(onEvent, ex, iteration, response2);
                        throw;
                    }
                    response2 = stream;
                }

                object result;
                try
                {
                    result = raw ? response2! : await ProcessAsync(agent, response2!);
                }
                catch (Exception ex)
                {
                    EmitFailedTurnEnd(onEvent, ex, iteration, response2);
                    throw;
                }

                if (result is ToolCallResult toolResult && toolResult.ToolCalls.Count > 0)
                {
                    // Dispatch tool calls (parallel or sequential)
                    var toolResults = new List<string>();

                    if (parallelToolCalls && toolResult.ToolCalls.Count > 1)
                    {
                        // Parallel dispatch via Task.WhenAll
                        var tasks = new List<Task<(int Index, string Result)>>();
                        for (int ti = 0; ti < toolResult.ToolCalls.Count; ti++)
                        {
                            var call = toolResult.ToolCalls[ti];
                            var capturedIndex = ti;

                            // Tool guardrail (with rewrite support)
                            if (guardrails is not null)
                            {
                                var args = ToolDispatch.ParseArguments(call.Arguments);
                                var toolCheck = guardrails.CheckTool(call.Name, args);
                                if (!toolCheck.Allowed)
                                {
                                    var deniedMsg = $"Tool denied by guardrail: {toolCheck.Reason}";
                                    AgentEvents.EmitEvent(onEvent, AgentEventType.ToolResult,
                                        new Dictionary<string, object?> { ["tool"] = call.Name, ["result"] = deniedMsg });
                                    AgentEvents.EmitEvent(onEvent, AgentEventType.ToolCallComplete,
                                        new Dictionary<string, object?> { ["name"] = call.Name, ["success"] = false, ["result"] = deniedMsg, ["errorKind"] = "guardrail_denied" });
                                    tasks.Add(Task.FromResult((capturedIndex, deniedMsg)));
                                    continue;
                                }
                                if (toolCheck.Rewrite is Dictionary<string, object?> rewrittenArgs)
                                {
                                    call.Arguments = System.Text.Json.JsonSerializer.Serialize(rewrittenArgs);
                                }
                            }

                            AgentEvents.EmitEvent(onEvent, AgentEventType.ToolCallStart,
                                new Dictionary<string, object?> { ["tool"] = call.Name, ["arguments"] = call.Arguments });

                            tasks.Add(Task.Run(async () =>
                            {
                                var toolStarted = DateTimeOffset.UtcNow;
                                string toolResponse;
                                try
                                {
                                    toolResponse = await Trace.TraceAsync<string>("Prompty.Core.ToolDispatch.Execute", async (toolEmit) =>
                                    {
                                        toolEmit("inputs", new Dictionary<string, object?> { ["tool"] = call.Name, ["arguments"] = call.Arguments });
                                        return await ToolDispatch.DispatchAsync(agent, call, tools, inputs) ?? string.Empty;
                                    });
                                }
                                catch (Exception ex) when (ex is not OperationCanceledException)
                                {
                                    toolResponse = $"Error: Tool '{call.Name}' failed: {ex.Message}";
                                    AgentEvents.EmitEvent(onEvent, AgentEventType.Error,
                                        new Dictionary<string, object?> { ["tool"] = call.Name, ["error"] = ex.Message });
                                }
                                AgentEvents.EmitEvent(onEvent, AgentEventType.ToolCallComplete,
                                    new Dictionary<string, object?>
                                    {
                                        ["name"] = call.Name,
                                        ["success"] = !toolResponse.StartsWith("Error:", StringComparison.Ordinal),
                                        ["result"] = toolResponse,
                                        ["durationMs"] = (DateTimeOffset.UtcNow - toolStarted).TotalMilliseconds,
                                        ["errorKind"] = toolResponse.StartsWith("Error:", StringComparison.Ordinal) ? "tool_error" : null
                                    });
                                return (capturedIndex, toolResponse);
                            }));
                        }

                        (int Index, string Result)[] completed;
                        try
                        {
                            completed = await Task.WhenAll(tasks);
                        }
                        catch (Exception ex)
                        {
                            EmitFailedTurnEnd(onEvent, ex, iteration);
                            throw;
                        }
                        // Maintain order
                        var ordered = new string[toolResult.ToolCalls.Count];
                        foreach (var (index, res) in completed)
                        {
                            ordered[index] = res;
                        }
                        toolResults.AddRange(ordered);

                        for (int ti = 0; ti < toolResult.ToolCalls.Count; ti++)
                        {
                            AgentEvents.EmitEvent(onEvent, AgentEventType.ToolResult,
                                new Dictionary<string, object?> { ["tool"] = toolResult.ToolCalls[ti].Name, ["result"] = toolResults[ti] });
                        }
                    }
                    else
                    {
                        // Sequential dispatch
                        foreach (var call in toolResult.ToolCalls)
                        {
                            // Tool guardrail (with rewrite support)
                            if (guardrails is not null)
                            {
                                var args = ToolDispatch.ParseArguments(call.Arguments);
                                var toolCheck = guardrails.CheckTool(call.Name, args);
                                if (!toolCheck.Allowed)
                                {
                                    var deniedMsg = $"Tool denied by guardrail: {toolCheck.Reason}";
                                    AgentEvents.EmitEvent(onEvent, AgentEventType.ToolResult,
                                        new Dictionary<string, object?> { ["tool"] = call.Name, ["result"] = deniedMsg });
                                    AgentEvents.EmitEvent(onEvent, AgentEventType.ToolCallComplete,
                                        new Dictionary<string, object?> { ["name"] = call.Name, ["success"] = false, ["result"] = deniedMsg, ["errorKind"] = "guardrail_denied" });
                                    toolResults.Add(deniedMsg);
                                    continue;
                                }
                                if (toolCheck.Rewrite is Dictionary<string, object?> rewrittenArgs)
                                {
                                    call.Arguments = System.Text.Json.JsonSerializer.Serialize(rewrittenArgs);
                                }
                            }

                            AgentEvents.EmitEvent(onEvent, AgentEventType.ToolCallStart,
                                new Dictionary<string, object?> { ["tool"] = call.Name, ["arguments"] = call.Arguments });

                            var toolStarted = DateTimeOffset.UtcNow;
                            string toolResponse;
                            try
                            {
                                toolResponse = await Trace.TraceAsync<string>("Prompty.Core.ToolDispatch.Execute", async (toolEmit) =>
                                {
                                    toolEmit("inputs", new Dictionary<string, object?> { ["tool"] = call.Name, ["arguments"] = call.Arguments });
                                    return await ToolDispatch.DispatchAsync(agent, call, tools, inputs);
                                });
                            }
                            catch (Exception ex) when (ex is not OperationCanceledException)
                            {
                                toolResponse = $"Error: Tool '{call.Name}' failed: {ex.Message}";
                                AgentEvents.EmitEvent(onEvent, AgentEventType.Error,
                                    new Dictionary<string, object?> { ["tool"] = call.Name, ["error"] = ex.Message });
                            }
                            catch (OperationCanceledException ex)
                            {
                                EmitFailedTurnEnd(onEvent, ex, iteration);
                                throw;
                            }
                            toolResults.Add(toolResponse);

                            AgentEvents.EmitEvent(onEvent, AgentEventType.ToolResult,
                                new Dictionary<string, object?> { ["tool"] = call.Name, ["result"] = toolResponse });
                            AgentEvents.EmitEvent(onEvent, AgentEventType.ToolCallComplete,
                                new Dictionary<string, object?>
                                {
                                    ["name"] = call.Name,
                                    ["success"] = !toolResponse.StartsWith("Error:", StringComparison.Ordinal),
                                    ["result"] = toolResponse,
                                    ["durationMs"] = (DateTimeOffset.UtcNow - toolStarted).TotalMilliseconds,
                                    ["errorKind"] = toolResponse.StartsWith("Error:", StringComparison.Ordinal) ? "tool_error" : null
                                });
                        }
                    }

                    // Delegate message formatting to the executor (provider-specific)
                    List<Message> toolMessages;
                    try
                    {
                        toolMessages = executor.FormatToolMessages(
                            response2, toolResult.ToolCalls, toolResults, toolResult.Content);
                    }
                    catch (Exception ex)
                    {
                        EmitFailedTurnEnd(onEvent, ex, iteration, response2);
                        throw;
                    }
                    messages.AddRange(toolMessages);

                    AgentEvents.EmitEvent(onEvent, AgentEventType.MessagesUpdated,
                        new Dictionary<string, object?> { ["source"] = "tool_results", ["count"] = toolMessages.Count });

                    iteration++;
                    continue;
                }

                // Output guardrail on final response
                if (guardrails is not null)
                {
                    var outputMsg = result switch
                    {
                        string resultText => new Message
                        {
                            Role = Role.Assistant,
                            Parts = [new TextPart { Value = resultText }]
                        },
                        Message msg => msg,
                        _ => new Message
                        {
                            Role = Role.Assistant,
                            Parts = [new TextPart { Value = result?.ToString() ?? "" }]
                        },
                    };
                    var outputCheck = guardrails.CheckOutput(outputMsg);
                    if (!outputCheck.Allowed)
                    {
                        AgentEvents.EmitEvent(onEvent, AgentEventType.Error,
                            new Dictionary<string, object?> { ["guardrail"] = "output", ["reason"] = outputCheck.Reason });
                        EmitFailedTurnEnd(onEvent, new GuardrailError(outputCheck.Reason ?? "Output guardrail denied"), iteration + 1, result);
                        throw new GuardrailError(outputCheck.Reason ?? "Output guardrail denied");
                    }
                    if (outputCheck.Rewrite is not null)
                    {
                        result = outputCheck.Rewrite;
                    }
                }

                AgentEvents.EmitEvent(onEvent, AgentEventType.Done,
                    new Dictionary<string, object?> { ["iterations"] = iteration + 1 });
                AgentEvents.EmitEvent(onEvent, AgentEventType.TurnEnd,
                    new Dictionary<string, object?> { ["iterations"] = iteration + 1, ["status"] = "success", ["response"] = result });

                return result!;
            }
        });
    }

    /// <summary>
    /// Conversational round-trip with path-based loading.
    /// </summary>
    public static async Task<object> TurnAsync(
        string path,
        Dictionary<string, object?>? inputs = null,
        Dictionary<string, Func<string, Task<string>>>? tools = null,
        int maxIterations = 10,
        bool raw = false,
        int? turnNumber = null,
        EventCallback? onEvent = null,
        CancellationToken cancellationToken = default,
        int? contextBudget = null,
        Guardrails? guardrails = null,
        Steering? steering = null,
        bool parallelToolCalls = false,
        int maxLlmRetries = 3,
        CompactionStrategy? compaction = null)
    {
        var agent = PromptyLoader.Load(path);
        return await TurnAsync(agent, inputs, tools, maxIterations, raw, turnNumber, onEvent,
            cancellationToken, contextBudget, guardrails, steering, parallelToolCalls, maxLlmRetries, compaction);
    }

    // -----------------------------------------------------------------------
    // Generic (typed) overloads
    // -----------------------------------------------------------------------

    /// <summary>
    /// Invoke a prompt and cast the result to a typed object.
    /// </summary>
    public static async Task<T> InvokeAsync<T>(Agent agent, Dictionary<string, object?>? inputs = null)
    {
        var result = await InvokeAsync(agent, inputs);
        return PromptyCast.Cast<T>(result);
    }

    /// <summary>
    /// Invoke from a .prompty file path and cast the result to a typed object.
    /// </summary>
    public static async Task<T> InvokeAsync<T>(string path, Dictionary<string, object?>? inputs = null)
    {
        var result = await InvokeAsync(path, inputs);
        return PromptyCast.Cast<T>(result);
    }

    /// <summary>
    /// Conversational round-trip and cast the result to a typed object.
    /// </summary>
    public static async Task<T> TurnAsync<T>(
        Agent agent,
        Dictionary<string, object?>? inputs = null,
        Dictionary<string, Func<string, Task<string>>>? tools = null,
        int maxIterations = 10,
        bool raw = false,
        int? turnNumber = null,
        EventCallback? onEvent = null,
        CancellationToken cancellationToken = default,
        int? contextBudget = null,
        Guardrails? guardrails = null,
        Steering? steering = null,
        bool parallelToolCalls = false,
        int maxLlmRetries = 3,
        CompactionStrategy? compaction = null)
    {
        var result = await TurnAsync(agent, inputs, tools, maxIterations, raw, turnNumber, onEvent,
            cancellationToken, contextBudget, guardrails, steering, parallelToolCalls, maxLlmRetries, compaction);
        return PromptyCast.Cast<T>(result);
    }

    /// <summary>
    /// Conversational round-trip from a .prompty file path and cast the result to a typed object.
    /// </summary>
    public static async Task<T> TurnAsync<T>(
        string path,
        Dictionary<string, object?>? inputs = null,
        Dictionary<string, Func<string, Task<string>>>? tools = null,
        int maxIterations = 10,
        bool raw = false,
        int? turnNumber = null,
        EventCallback? onEvent = null,
        CancellationToken cancellationToken = default,
        int? contextBudget = null,
        Guardrails? guardrails = null,
        Steering? steering = null,
        bool parallelToolCalls = false,
        int maxLlmRetries = 3,
        CompactionStrategy? compaction = null)
    {
        var result = await TurnAsync(path, inputs, tools, maxIterations, raw, turnNumber, onEvent,
            cancellationToken, contextBudget, guardrails, steering, parallelToolCalls, maxLlmRetries, compaction);
        return PromptyCast.Cast<T>(result);
    }

    // -----------------------------------------------------------------------
    // Compaction Helper
    // -----------------------------------------------------------------------

    /// <summary>
    /// Apply a compaction strategy to replace the default dropped-message summary.
    /// On failure, the existing SummarizeDropped summary is preserved.
    /// </summary>
    internal static async Task ApplyCompactionAsync(
        CompactionStrategy compaction,
        List<Message> dropped,
        List<Message> messages,
        EventCallback? onEvent)
    {
        AgentEvents.EmitEvent(onEvent, AgentEventType.CompactionStart,
            new Dictionary<string, object?> { ["dropped_count"] = dropped.Count });
        try
        {
            var summary = await compaction.CompactAsync(dropped);
            if (!string.IsNullOrWhiteSpace(summary))
            {
                ReplaceSummaryMessage(messages, summary);
                AgentEvents.EmitEvent(onEvent, AgentEventType.CompactionComplete,
                    new Dictionary<string, object?> { ["summary_length"] = summary.Length });
            }
            else
            {
                AgentEvents.EmitEvent(onEvent, AgentEventType.CompactionFailed,
                    new Dictionary<string, object?> { ["reason"] = "empty result" });
            }
        }
        catch (Exception ex)
        {
            AgentEvents.EmitEvent(onEvent, AgentEventType.CompactionFailed,
                new Dictionary<string, object?> { ["reason"] = ex.Message });
        }
    }

    /// <summary>
    /// Replace the first "[Context summary:" message with a compaction-produced summary.
    /// </summary>
    internal static void ReplaceSummaryMessage(List<Message> messages, string newSummary)
    {
        for (int i = 0; i < messages.Count; i++)
        {
            if (messages[i].Text.StartsWith("[Context summary:"))
            {
                messages[i] = new Message
                {
                    Role = messages[i].Role,
                    Parts = [new TextPart { Value = newSummary }]
                };
                return;
            }
        }
    }

    // -----------------------------------------------------------------------
    // LLM Retry Helper (§9.10)
    // -----------------------------------------------------------------------

    private static readonly HashSet<int> RetryableHttpStatuses = [408, 409, 429];

    /// <summary>
    /// Return the provider HTTP status carried by <paramref name="ex"/> or its inner exceptions
    /// (<see cref="System.Net.Http.HttpRequestException.StatusCode"/> or an integer <c>Status</c>
    /// property such as <c>System.ClientModel.ClientResultException.Status</c>).
    /// </summary>
    internal static int? HttpStatusOf(Exception ex)
    {
        for (var current = ex; current is not null; current = current.InnerException)
        {
            if (current is System.Net.Http.HttpRequestException { StatusCode: { } code })
            {
                return (int)code;
            }

            if (current.GetType().GetProperty("Status")?.GetValue(current) is int status && status is >= 100 and <= 599)
            {
                return status;
            }
        }

        return null;
    }

    /// <summary>
    /// §9.10: retry 408/409/429/5xx and errors without an HTTP status (connection, timeout);
    /// other 4xx are deterministic and fail fast with the provider exception unchanged.
    /// </summary>
    internal static bool IsRetryableLlmError(Exception ex)
    {
        var status = HttpStatusOf(ex);
        return status is null || RetryableHttpStatuses.Contains(status.Value) || status is >= 500 and <= 599;
    }
    /// <summary>
    /// Invoke ExecuteAsync with exponential backoff retry on transient failures.
    /// </summary>
    private static async Task<object> InvokeWithRetryAsync(
        Agent agent,
        List<Message> messages,
        int maxRetries,
        EventCallback? onEvent,
        CancellationToken cancellationToken)
    {
        var attempts = 0;
        while (true)
        {
            try
            {
                return await ExecuteAsync(agent, messages);
            }
            catch (Exception ex) when (ex is not OperationCanceledException && IsRetryableLlmError(ex))
            {
                attempts++;
                if (attempts >= maxRetries)
                {
                    throw new ExecuteError(
                        $"LLM call failed after {maxRetries} retries: {ex.Message}",
                        new List<Message>(messages));
                }

                AgentEvents.EmitEvent(onEvent, AgentEventType.Status,
                    new Dictionary<string, object?>
                    {
                        ["message"] = $"LLM call failed, retrying (attempt {attempts + 1}/{maxRetries})..."
                    });
                AgentEvents.EmitEvent(onEvent, AgentEventType.Retry,
                    new Dictionary<string, object?>
                    {
                        ["operation"] = "llm",
                        ["attempt"] = attempts + 1,
                        ["maxAttempts"] = maxRetries,
                        ["reason"] = ex.Message
                    });

                // Exponential backoff with jitter, capped at 60s
                var backoff = Math.Min(Math.Pow(2, attempts) + Random.Shared.NextDouble(), 60);
                await Task.Delay(TimeSpan.FromSeconds(backoff), cancellationToken);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Thread Expansion
    // -----------------------------------------------------------------------

    /// <summary>
    /// Expands ThreadMarker placeholders in messages with actual conversation history
    /// from inputs. Thread-kind inputs are lists of Messages to splice in.
    /// </summary>
    internal static List<Message> ExpandThreadMarkers(
        List<Message> messages,
        Dictionary<string, object?> inputs)
    {
        var threadNonceRegex = new System.Text.RegularExpressions.Regex(
            @"__PROMPTY_THREAD_[a-f0-9]{8}_(\w+)__");

        var result = new List<Message>();

        foreach (var msg in messages)
        {
            var text = msg.Text;
            var match = threadNonceRegex.Match(text);

            if (!match.Success)
            {
                result.Add(msg);
                continue;
            }

            var inputName = match.Groups[1].Value;

            // Get thread messages from inputs
            if (!inputs.TryGetValue(inputName, out var threadValue) || threadValue is not IList<Message> threadMessages)
            {
                result.Add(msg);
                continue;
            }

            // Split text around the nonce
            var before = text[..match.Index].TrimEnd();
            var after = text[(match.Index + match.Length)..].TrimStart();

            // Add any text before the nonce as a message (if non-empty)
            if (!string.IsNullOrWhiteSpace(before))
            {
                result.Add(new Message
                {
                    Role = msg.Role,
                    Parts = [new TextPart { Value = before }],
                    Metadata = msg.Metadata is not null ? new Dictionary<string, object?>(msg.Metadata) : new Dictionary<string, object?>(),
                });
            }

            // Splice in the thread messages
            result.AddRange(threadMessages);

            // Add any text after the nonce as a message (if non-empty)
            if (!string.IsNullOrWhiteSpace(after))
            {
                result.Add(new Message
                {
                    Role = msg.Role,
                    Parts = [new TextPart { Value = after }],
                    Metadata = msg.Metadata is not null ? new Dictionary<string, object?>(msg.Metadata) : new Dictionary<string, object?>(),
                });
            }
        }

        return result;
    }
}

/// <summary>
/// Result from a processor indicating the LLM wants to call tools.
/// Processors return this instead of a plain string when tool_calls are present.
/// </summary>
public class ToolCallResult
{
    public string? Content { get; set; }
    public List<ToolCall> ToolCalls { get; set; } = [];
}

/// <summary>
/// Error from agent loop that includes accumulated conversation state (§9.10).
/// </summary>
public class ExecuteError : Exception
{
    public List<Message> Messages { get; }

    public ExecuteError(string message, List<Message> messages)
        : base(message)
    {
        Messages = messages;
    }
}
