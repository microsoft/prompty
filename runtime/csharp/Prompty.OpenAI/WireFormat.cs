// Copyright (c) Microsoft. All rights reserved.

#pragma warning disable OPENAI001 // Responses API is in preview

using System.ClientModel.Primitives;
using System.Text.Json;
using System.Text.Json.Nodes;
using OpenAI.Chat;
using OpenAI.Responses;
using Prompty.Core;

namespace Prompty.OpenAI;

/// <summary>
/// Shared helpers for converting Prompty types to OpenAI SDK wire format.
/// Used by both OpenAI and Foundry providers.
/// </summary>
public static class WireFormat
{
    // -----------------------------------------------------------------------
    // Chat Completions wire format
    // -----------------------------------------------------------------------

    /// <summary>
    /// Convert a Prompty Message to an OpenAI ChatMessage.
    /// </summary>
    public static ChatMessage MessageToWire(Message msg)
    {
        var content = msg.ToTextContent();

        return msg.Role switch
        {
            Role.System => new SystemChatMessage(msg.Text),
            Role.Developer => new DeveloperChatMessage(msg.Text),
            Role.User => content switch
            {
                string text => new UserChatMessage(text),
                _ => new UserChatMessage(BuildContentParts(msg.Parts)),
            },
            Role.Assistant => BuildAssistantMessage(msg),
            Role.Tool => new ToolChatMessage(
                msg.Metadata?.TryGetValue("tool_call_id", out var id) == true ? id?.ToString() ?? "" : "",
                msg.Text),
            _ => new UserChatMessage(msg.Text),
        };
    }

    private static IEnumerable<ChatMessageContentPart> BuildContentParts(IList<ContentPart> parts)
    {
        foreach (var part in parts)
        {
            switch (part)
            {
                case TextPart t:
                    yield return ChatMessageContentPart.CreateTextPart(t.Value);
                    break;
                case ImagePart i:
                    yield return ChatMessageContentPart.CreateImagePart(
                        new Uri(i.Source),
                        i.Detail switch
                        {
                            "high" => ChatImageDetailLevel.High,
                            "low" => ChatImageDetailLevel.Low,
                            _ => ChatImageDetailLevel.Auto,
                        });
                    break;
                case AudioPart a:
                    yield return ChatMessageContentPart.CreateInputAudioPart(
                        BinaryData.FromBytes(Convert.FromBase64String(a.Source)),
                        AudioFormatFromMediaType(a.MediaType));
                    break;
            }
        }
    }

    private static AssistantChatMessage BuildAssistantMessage(Message msg)
    {
        var assistant = new AssistantChatMessage(msg.Text);

        // Attach tool calls from metadata if present
        if (msg.Metadata is not null && msg.Metadata.TryGetValue("tool_calls", out var tcObj) && tcObj is List<ToolCall> toolCalls)
        {
            foreach (var tc in toolCalls)
            {
                assistant.ToolCalls.Add(
                    ChatToolCall.CreateFunctionToolCall(tc.Id, tc.Name, BinaryData.FromString(tc.Arguments)));
            }
        }

        return assistant;
    }

    /// <summary>
    /// Map an audio MIME type to the OpenAI chat input-audio format. Notably
    /// <c>audio/mpeg</c> maps to <c>mp3</c> (not <c>mpeg</c>), per spec §7.1.2.
    /// </summary>
    private static ChatInputAudioFormat AudioFormatFromMediaType(string? mediaType) => mediaType switch
    {
        "audio/mpeg" or "audio/mp3" => ChatInputAudioFormat.Mp3,
        _ => ChatInputAudioFormat.Wav,
    };

    /// <summary>
    /// Convert Prompty tools to OpenAI ChatTool definitions.
    /// </summary>
    public static List<ChatTool>? ToolsToWire(Core.Agent agent)
    {
        if (agent.Tools is null || agent.Tools.Count == 0)
            return null;

        var tools = new List<ChatTool>();

        foreach (var tool in agent.Tools)
        {
            if (tool is Core.FunctionTool ft)
            {
                var boundNames = BoundParameterNames(ft);
                var parameters = SchemaHelpers.PropertiesToJsonSchema(
                    ft.Parameters,
                    ft.Strict == true,
                    boundNames,
                    supportsOneOf: false);
                var chatTool = ChatTool.CreateFunctionTool(
                    ft.Name ?? "",
                    ft.Description,
                    BinaryData.FromString(JsonSerializer.Serialize(parameters)),
                    ft.Strict == true);
                tools.Add(chatTool);
            }
        }

        return tools.Count > 0 ? tools : null;
    }

    /// <summary>
    /// Convert outputs to OpenAI response_format.
    /// </summary>
    public static ChatResponseFormat? OutputSchemaToWire(Core.Agent agent)
    {
        if (agent.Outputs is null || agent.Outputs.Count == 0)
            return null;

        var schema = SchemaHelpers.PropertiesToJsonSchema(agent.Outputs, strict: true, supportsOneOf: false);

        return ChatResponseFormat.CreateJsonSchemaFormat(
            "structured_output",
            BinaryData.FromString(JsonSerializer.Serialize(schema)),
            jsonSchemaIsStrict: true);
    }

    /// <summary>
    /// Embedding inputs per §7.2: one entry per message (its text content), in order;
    /// messages without text are skipped.
    /// </summary>
    public static List<string> EmbeddingInputs(IEnumerable<Message> messages) =>
        messages.Select(m => m.Text).Where(t => !string.IsNullOrEmpty(t)).ToList();

    /// <summary>
    /// Build ChatCompletionOptions from agent's ModelOptions.
    /// Note: ModelOptions.ToWire("openai") is available for raw HTTP providers,
    /// but this method uses the strongly-typed OpenAI SDK ChatCompletionOptions object.
    /// </summary>
    public static ChatCompletionOptions BuildOptions(Core.Agent agent)
    {
        var options = new ChatCompletionOptions();
        var opts = agent.Model?.Options;

        if (opts is null)
            return options;

        if (opts.Temperature is not null)
            options.Temperature = (float)opts.Temperature;
        if (opts.MaxOutputTokens is not null)
            options.MaxOutputTokenCount = (int)opts.MaxOutputTokens;
        if (opts.TopP is not null)
            options.TopP = (float)opts.TopP;
        if (opts.FrequencyPenalty is not null)
            options.FrequencyPenalty = (float)opts.FrequencyPenalty;
        if (opts.PresencePenalty is not null)
            options.PresencePenalty = (float)opts.PresencePenalty;
        if (opts.Seed is not null)
            options.Seed = (long)opts.Seed;
        if (opts.StopSequences is not null)
        {
            foreach (var s in opts.StopSequences)
                options.StopSequences.Add(s);
        }
        // Chat Completions keeps reasoning_effort flat (§7.1.5); sent as written.
        if (!string.IsNullOrEmpty(opts.ReasoningEffort))
            options.ReasoningEffortLevel = new ChatReasoningEffortLevel(opts.ReasoningEffort);

        // Tools
        var tools = ToolsToWire(agent);
        if (tools is not null)
        {
            foreach (var tool in tools)
                options.Tools.Add(tool);
        }

        // Structured output
        var responseFormat = OutputSchemaToWire(agent);
        if (responseFormat is not null)
            options.ResponseFormat = responseFormat;

        // Passthrough: additionalProperties from ModelOptions MUST be merged into
        // the request as top-level keys (§7.1.5). ChatCompletionOptions has no typed
        // surface for arbitrary fields, but the SDK's generated model round-trips
        // unknown JSON properties through its serialized additional data. Merge the
        // passthrough keys into the serialized options and read them back so they
        // survive to the wire when the executor sends the typed options.
        // `stream` is excluded: it selects the executor's streaming call (see
        // Streaming.IsRequested) and the SDK sets the wire flag itself.
        if (opts.AdditionalProperties is { Count: > 0 })
            options = MergeAdditionalProperties(options, WithoutStream(opts.AdditionalProperties));

        return options;
    }

    private static IDictionary<string, object?> WithoutStream(IDictionary<string, object?> additional) =>
        additional.ContainsKey(Streaming.Key)
            ? additional.Where(kvp => kvp.Key != Streaming.Key).ToDictionary(kvp => kvp.Key, kvp => kvp.Value)
            : additional;

    /// <summary>
    /// Merge arbitrary passthrough keys into a <see cref="ChatCompletionOptions"/> by
    /// round-tripping through JSON. The returned options re-emit the extra top-level
    /// keys when the SDK serializes the request body.
    /// </summary>
    private static ChatCompletionOptions MergeAdditionalProperties(
        ChatCompletionOptions options, IDictionary<string, object?> additional)
    {
        var wire = ModelReaderWriter.Write(options, ModelReaderWriterOptions.Json);
        var obj = JsonNode.Parse(wire.ToString())?.AsObject() ?? new JsonObject();
        foreach (var kvp in additional)
            obj[kvp.Key] = kvp.Value is null ? null : JsonSerializer.SerializeToNode(kvp.Value);

        return ModelReaderWriter.Read<ChatCompletionOptions>(
                   BinaryData.FromString(obj.ToJsonString()), ModelReaderWriterOptions.Json)
               ?? options;
    }

    // -----------------------------------------------------------------------
    // Responses API wire format
    // -----------------------------------------------------------------------

    /// <summary>
    /// Build CreateResponseOptions for the Responses API.
    /// Converts messages to input items, extracts instructions from system/developer messages.
    /// </summary>
    public static CreateResponseOptions BuildResponsesOptions(string model, Core.Agent agent, List<Message> messages)
    {
        var options = new CreateResponseOptions
        {
            Model = model,
        };

        // Extract system/developer messages as instructions
        var instructionParts = new List<string>();
        foreach (var msg in messages)
        {
            if (msg.Role is Role.System or Role.Developer)
            {
                var text = msg.Text;
                if (!string.IsNullOrEmpty(text))
                    instructionParts.Add(text);
            }
        }
        if (instructionParts.Count > 0)
            options.Instructions = string.Join("\n\n", instructionParts);

        // Convert non-system/non-developer messages to input items
        foreach (var msg in messages)
        {
            if (msg.Role is Role.System or Role.Developer)
                continue;

            var item = MessageToResponsesInput(msg);
            if (item is not null)
                options.InputItems.Add(item);
        }

        // Model options
        var opts = agent.Model?.Options;
        if (opts is not null)
        {
            if (opts.Temperature is not null)
                options.Temperature = (float)opts.Temperature;
            if (opts.MaxOutputTokens is not null)
                options.MaxOutputTokenCount = (int)opts.MaxOutputTokens;
            if (opts.TopP is not null)
                options.TopP = (float)opts.TopP;
            // Responses nests effort as reasoning.effort (§7.4.2)
            if (!string.IsNullOrEmpty(opts.ReasoningEffort))
                options.ReasoningOptions = new ResponseReasoningOptions
                {
                    ReasoningEffortLevel = new ResponseReasoningEffortLevel(opts.ReasoningEffort),
                };
        }

        // Tools — flat Responses format
        var responsesTools = ToolsToResponsesWire(agent);
        if (responsesTools is not null)
        {
            foreach (var tool in responsesTools)
                options.Tools.Add(tool);
        }

        // Structured output → text.format (json_schema)
        if (agent.Outputs is not null && agent.Outputs.Count > 0)
        {
            var schema = SchemaHelpers.PropertiesToJsonSchema(agent.Outputs, strict: true, supportsOneOf: false);
            options.TextOptions ??= new ResponseTextOptions();
            options.TextOptions.TextFormat = ResponseTextFormat.CreateJsonSchemaFormat(
                "structured_output",
                BinaryData.FromString(JsonSerializer.Serialize(schema)),
                jsonSchemaIsStrict: true);
        }

        // additionalProperties deep-merge; typed (mapped) values win (§7.4.2).
        // `stream` is excluded — the executor's streaming call owns that flag.
        if (opts?.AdditionalProperties is { Count: > 0 })
            options = MergeMissingResponsesProperties(options, WithoutStream(opts.AdditionalProperties));

        return options;
    }

    /// <summary>
    /// Deep-merge passthrough keys into <see cref="CreateResponseOptions"/> by
    /// round-tripping through JSON. Keys already set by typed options win; sibling
    /// keys inside shared containers (e.g. <c>reasoning.summary</c>) survive.
    /// </summary>
    private static CreateResponseOptions MergeMissingResponsesProperties(
        CreateResponseOptions options, IDictionary<string, object?> additional)
    {
        var wire = ModelReaderWriter.Write(options, ModelReaderWriterOptions.Json);
        var obj = JsonNode.Parse(wire.ToString())?.AsObject() ?? new JsonObject();
        var src = JsonSerializer.SerializeToNode(additional)?.AsObject() ?? new JsonObject();
        MergeMissing(obj, src);

        return ModelReaderWriter.Read<CreateResponseOptions>(
                   BinaryData.FromString(obj.ToJsonString()), ModelReaderWriterOptions.Json)
               ?? options;
    }

    private static void MergeMissing(JsonObject dst, JsonObject src)
    {
        foreach (var kvp in src)
        {
            if (dst[kvp.Key] is JsonObject existing && kvp.Value is JsonObject incoming)
                MergeMissing(existing, incoming);
            else if (!dst.ContainsKey(kvp.Key))
                dst[kvp.Key] = kvp.Value?.DeepClone();
        }
    }

    /// <summary>
    /// Convert a Prompty Message to a Responses API input item.
    /// </summary>
    public static ResponseItem? MessageToResponsesInput(Message msg)
    {
        // Pass through function call items stored in metadata
        if (msg.Metadata is not null && msg.Metadata.TryGetValue("responses_function_call", out var fcObj) && fcObj is ResponseItem fcItem)
            return fcItem;

        // Tool result → function_call_output
        if (msg.Role == Role.Tool && msg.Metadata is not null && msg.Metadata.TryGetValue("tool_call_id", out var tcId))
        {
            return ResponseItem.CreateFunctionCallOutputItem(
                tcId?.ToString() ?? "",
                msg.Text);
        }

        // User messages
        if (msg.Role is Role.User)
            return ResponseItem.CreateUserMessageItem(msg.Text);

        // Assistant messages
        if (msg.Role is Role.Assistant)
            return ResponseItem.CreateAssistantMessageItem(msg.Text);

        // Default: treat as user
        return ResponseItem.CreateUserMessageItem(msg.Text);
    }

    /// <summary>
    /// Convert Prompty tools to Responses API tool definitions (flat format).
    /// </summary>
    public static List<ResponseTool>? ToolsToResponsesWire(Core.Agent agent)
    {
        if (agent.Tools is null || agent.Tools.Count == 0)
            return null;

        var tools = new List<ResponseTool>();

        foreach (var tool in agent.Tools)
        {
            if (tool is Core.FunctionTool ft)
            {
                var boundNames = BoundParameterNames(ft);
                var parameters = SchemaHelpers.PropertiesToJsonSchema(
                    ft.Parameters,
                    ft.Strict == true,
                    boundNames,
                    supportsOneOf: false);
                var responseTool = ResponseTool.CreateFunctionTool(
                    ft.Name ?? "",
                    BinaryData.FromString(JsonSerializer.Serialize(parameters)),
                    ft.Strict == true,
                    ft.Description);
                tools.Add(responseTool);
            }
        }

        return tools.Count > 0 ? tools : null;
    }

    private static ISet<string>? BoundParameterNames(Core.Tool tool)
    {
        if (tool.Bindings is null || tool.Bindings.Count == 0)
            return null;

        return tool.Bindings
            .Where(binding => !string.IsNullOrEmpty(binding.Name))
            .Select(binding => binding.Name!)
            .ToHashSet(StringComparer.Ordinal);
    }
}
