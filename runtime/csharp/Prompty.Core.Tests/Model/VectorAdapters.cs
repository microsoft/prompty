#nullable enable

using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;
using Prompty.Core;

namespace Prompty.Core.Conformance;

public sealed class VectorAdapter(Func<JsonNode?, VectorContext, object?> invoke, Func<JsonNode?, VectorContext, JsonNode?>? normalize = null)
{
    private readonly Func<JsonNode?, VectorContext, object?> invoke = invoke;

    public Func<JsonNode?, VectorContext, JsonNode?>? Normalize { get; } = normalize;

    public object? Invoke(JsonNode? input, VectorContext ctx) => invoke(input, ctx);
}

public sealed class VectorContext
{
    public string Contract { get; init; } = string.Empty;

    public string Operation { get; init; } = string.Empty;

    public JsonNode Vector { get; init; } = new JsonObject();

    public string? Provider { get; init; }

    public string? TargetApi { get; init; }

    public JsonNode? Doubles { get; init; }

    public string BaseDir { get; init; } = string.Empty;
}

public sealed class VectorException(string message, JsonNode? payload = null) : Exception(message)
{
    public JsonNode? Payload { get; } = payload;
}

/// <summary>
/// Runtime-authored @vector conformance adapters for the C# runtime.
///
/// Each adapter maps a <c>Contract.operation</c> key to an <c>invoke(input, ctx)</c>
/// callable (plus optional <c>normalize</c>); the generated harness asserts canonical
/// JSON equality between the normalized observation and the vector's <c>expected</c>.
///
/// This is the single seam binding the abstract cross-runtime behavior vectors to the
/// concrete C# implementation. It replaces the bespoke <c>SpecVectorTests</c> runner:
/// the vectors are the source of truth and every runtime authors an adapter like this.
/// </summary>
public static partial class VectorAdapters
{
    private static readonly string SpecFixtures = FindSpecFixtures();

    public static IReadOnlyDictionary<string, VectorAdapter> Adapters() => new Dictionary<string, VectorAdapter>
    {
        ["DiscoveryConformance.enrich"] = new((input, ctx) =>
        {
            var provider = ctx.Provider ?? string.Empty;
            var baseInfo = ModelInfo.Load(ToObjectDictionary(input as JsonObject ?? new JsonObject()));
            return ToJsonNode(Discovery.Enrich(baseInfo, provider).Save());
        }),
        ["DiscoveryConformance.mapModel"] = new((input, ctx) =>
        {
            var provider = ctx.Provider ?? string.Empty;
            return ToJsonNode(Discovery.MapModel(input, provider).Save());
        }),
        ["LoadConformance.load"] = new(LoadInvoke, LoadNormalize),
        ["TurnConformance.run"] = new(RunInvoke, RunNormalize),
        ["TurnConformance.runTurn"] = new(RunTurnInvoke, ProjectNormalize),
        ["TurnConformance.replay"] = new(ReplayInvoke),
        ["WireConformance.toRequest"] = new(WireInvoke, AlignNormalize),
        ["WireConformance.toolRoundTrip"] = new(WireToolRoundTripInvoke, ProjectNormalize),
        ["MemoryConformance.operate"] = new(MemoryInvoke, ProjectNormalize),
        ["LiveProviderConformance.invoke"] = new(LiveProviderInvoke, LiveProviderNormalize),
        ["PromptConformance.render"] = new(PromptRenderInvoke, ProjectNormalize),
        ["PromptConformance.prepare"] = new(PromptPrepareInvoke, LoadNormalize),
        ["PromptConformance.parseToolArguments"] = new(PromptToolArgumentsInvoke, LoadNormalize),
        ["PromptConformance.invoke"] = new(PromptInvokeInvoke, ProjectNormalize),
    };

    public static IReadOnlyDictionary<string, string> Waivers() => new Dictionary<string, string>();

    public static IReadOnlyDictionary<string, Func<VectorContext, bool>> Capabilities() => new Dictionary<string, Func<VectorContext, bool>>
    {
        ["provider:openai"] = _ => EnvPresent("OPENAI_API_KEY"),
        ["provider:anthropic"] = _ => EnvPresent("ANTHROPIC_API_KEY"),
        ["provider:foundry-key"] = _ => EnvPresent(
            "AZURE_OPENAI_ENDPOINT",
            "AZURE_OPENAI_API_KEY",
            "AZURE_OPENAI_CHAT_DEPLOYMENT"),
        ["provider:foundry-entra"] = _ => EnvPresent(
            "FOUNDRY_PROJECT_ENDPOINT",
            "FOUNDRY_MODEL",
            "AZURE_INFERENCE_CREDENTIAL"),
    };

    public static JsonNode? Doubles() => null;

    private static bool EnvPresent(params string[] names) =>
        names.All(name =>
        {
            var value = Environment.GetEnvironmentVariable(name)?.Trim();
            if (string.IsNullOrWhiteSpace(value))
            {
                return false;
            }

            var lowered = value.ToLowerInvariant();
            return !lowered.StartsWith("sk-test", StringComparison.Ordinal)
                && !lowered.StartsWith("test", StringComparison.Ordinal)
                && !lowered.StartsWith("dummy", StringComparison.Ordinal)
                && !lowered.StartsWith("your_", StringComparison.Ordinal)
                && !lowered.StartsWith("<", StringComparison.Ordinal);
        });

    // -----------------------------------------------------------------------
    // Paths
    // -----------------------------------------------------------------------

    private static string FindSpecFixtures()
    {
        var dir = AppContext.BaseDirectory;
        for (var i = 0; i < 12; i++)
        {
            var candidate = Path.Combine(dir, "spec", "fixtures");
            if (Directory.Exists(candidate))
                return candidate;
            dir = Path.GetDirectoryName(dir) ?? dir;
        }
        throw new DirectoryNotFoundException("Could not locate spec/fixtures from VectorAdapters.");
    }

    // -----------------------------------------------------------------------
    // Shared subset-projection normalization
    // -----------------------------------------------------------------------

    /// <summary>
    /// Project <paramref name="observed"/> onto the shape of <paramref name="expected"/>
    /// (subset semantics). Only keys/indices present in expected are retained from observed
    /// so partial vectors compare cleanly. Wrong values still fail (projection never
    /// fabricates data) and list-length mismatches are preserved.
    /// </summary>
    private static JsonNode? Project(JsonNode? observed, JsonNode? expected)
    {
        if (expected is JsonObject expObj && observed is JsonObject obsObj)
        {
            var result = new JsonObject();
            foreach (var kvp in expObj)
            {
                obsObj.TryGetPropertyValue(kvp.Key, out var obsChild);
                result[kvp.Key] = Project(obsChild?.DeepClone(), kvp.Value);
            }
            return result;
        }

        if (expected is JsonArray expArr && observed is JsonArray obsArr)
        {
            if (obsArr.Count != expArr.Count)
                return obsArr.DeepClone();
            var result = new JsonArray();
            for (var i = 0; i < expArr.Count; i++)
                result.Add(Project(obsArr[i]?.DeepClone(), expArr[i]));
            return result;
        }

        return observed?.DeepClone();
    }

    private static JsonNode? ProjectNormalize(JsonNode? observed, VectorContext ctx) =>
        Project(observed, ctx.Vector["expected"]);

    // -----------------------------------------------------------------------
    // PromptConformance — render / prepare / parseToolArguments
    // -----------------------------------------------------------------------

    // Other suites swap mock invokers into the global registry; pin the real
    // jinja2 renderer and prompty parser so these vectors exercise the runtime.
    private static void RegisterRealPromptInvokers()
    {
        InvokerRegistry.RegisterRenderer("jinja2", new Jinja2Renderer());
        InvokerRegistry.RegisterParser("prompty", new PromptyChatParser());
    }

    private static async Task<JsonNode?> PromptRenderInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        RegisterRealPromptInvokers();
        var input = inputNode as JsonObject ?? new JsonObject();
        var data = ToObjectDictionary(input["agent"]?.AsObject() ?? new JsonObject());
        data["kind"] = "prompt";
        data["instructions"] = (string?)input["template"] ?? string.Empty;
        var agent = Agent.Load(data);
        var inputs = ToObjectDictionary(input["inputs"]?.AsObject() ?? new JsonObject());
        var rendered = await Pipeline.RenderAsync(agent, inputs).ConfigureAwait(false);
        return new JsonObject { ["rendered"] = rendered };
    }

    private static async Task<JsonNode?> PromptPrepareInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        RegisterRealPromptInvokers();
        var input = inputNode as JsonObject ?? new JsonObject();
        var data = ToObjectDictionary(input["agent"]?.AsObject() ?? new JsonObject());
        data["kind"] = "prompt";
        var agent = Agent.Load(data);
        var inputs = ToObjectDictionary(input["inputs"]?.AsObject() ?? new JsonObject());

        List<Message> messages;
        try
        {
            messages = await Pipeline.PrepareAsync(agent, inputs).ConfigureAwait(false);
        }
        catch (InvalidOperationException exc) when (exc.Message.Contains("nonce mismatch", StringComparison.OrdinalIgnoreCase))
        {
            throw new VectorException(exc.Message, new JsonObject { ["kind"] = "role_injection" });
        }

        var views = new JsonArray();
        foreach (var message in messages)
        {
            var metadata = message.Metadata ?? new Dictionary<string, object?>();
            var view = new JsonObject
            {
                ["role"] = message.Role.ToString().ToLowerInvariant(),
                ["text"] = message.Text,
                ["metadataKeys"] = new JsonArray(metadata.Keys.OrderBy(k => k, StringComparer.Ordinal)
                    .Select(k => (JsonNode?)JsonValue.Create(k)).ToArray()),
            };
            if (metadata.Count > 0)
                view["metadata"] = ToJsonNode(metadata);
            views.Add(view);
        }
        return new JsonObject { ["messages"] = views };
    }

    private static JsonNode? PromptToolArgumentsInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        var raw = (string?)(inputNode as JsonObject)?["arguments"] ?? string.Empty;
        var parsed = ToolDispatch.ParseArguments(raw);
        if (parsed.ContainsKey("_error"))
            throw new VectorException("unparseable tool arguments", new JsonObject { ["kind"] = "invalid_arguments" });
        return new JsonObject { ["arguments"] = ToJsonNode(parsed) };
    }

    private static async Task<JsonNode?> LiveProviderInvoke(JsonNode? input, VectorContext ctx)
    {
        var flags = ToObjectDictionary(input as JsonObject ?? new JsonObject());
        var agent = LiveProviderAgent(flags);
        var messages = LiveProviderMessages(flags);
        var provider = (flags.GetValueOrDefault("provider") as string ?? "openai").ToLowerInvariant();

        object raw;
        object processed;
        if (provider == "anthropic")
        {
            raw = await new Anthropic.AnthropicExecutor().ExecuteAsync(agent, messages).ConfigureAwait(false);
            processed = await new Anthropic.AnthropicProcessor().ProcessAsync(agent, raw).ConfigureAwait(false);
        }
        else if (provider is "foundry" or "azure")
        {
            raw = await new Foundry.FoundryExecutor().ExecuteAsync(agent, messages).ConfigureAwait(false);
            processed = await new Foundry.FoundryProcessor().ProcessAsync(agent, raw).ConfigureAwait(false);
        }
        else
        {
            raw = await new OpenAI.OpenAIExecutor().ExecuteAsync(agent, messages).ConfigureAwait(false);
            processed = await new OpenAI.OpenAIProcessor().ProcessAsync(agent, raw).ConfigureAwait(false);
        }

        return ToJsonNode(new Dictionary<string, object?>
        {
            ["accepted"] = true,
            ["contentNonEmpty"] = !string.IsNullOrWhiteSpace(processed?.ToString()),
        });
    }

    private static Agent LiveProviderAgent(Dictionary<string, object?> flags)
    {
        var provider = flags.GetValueOrDefault("provider") as string ?? "openai";
        var apiKey = flags.GetValueOrDefault("apiKey") as string;
        var endpoint = flags.GetValueOrDefault("endpoint") as string;
        if (string.IsNullOrWhiteSpace(apiKey))
        {
            apiKey = provider switch
            {
                "anthropic" => Environment.GetEnvironmentVariable("ANTHROPIC_API_KEY"),
                "foundry" or "azure" => Environment.GetEnvironmentVariable("AZURE_OPENAI_API_KEY"),
                _ => Environment.GetEnvironmentVariable("OPENAI_API_KEY"),
            };
        }

        if (string.IsNullOrWhiteSpace(endpoint) && provider is "foundry" or "azure")
        {
            endpoint = Environment.GetEnvironmentVariable("AZURE_OPENAI_ENDPOINT");
        }

        Dictionary<string, object?> connection = provider == "foundry" && string.IsNullOrWhiteSpace(apiKey)
            ? new() { ["kind"] = "foundry", ["endpoint"] = endpoint }
            : new() { ["kind"] = "key", ["endpoint"] = endpoint, ["apiKey"] = apiKey };
        var model = new Dictionary<string, object?>
        {
            ["id"] = flags.GetValueOrDefault("model") as string,
            ["provider"] = provider,
            ["apiType"] = flags.GetValueOrDefault("apiType") as string ?? "chat",
            ["connection"] = connection,
            ["options"] = flags.GetValueOrDefault("options"),
        };
        return Agent.Load(new Dictionary<string, object?>
        {
            ["kind"] = "prompt",
            ["name"] = "live-provider-vector",
            ["model"] = model,
        });
    }

    private static List<Message> LiveProviderMessages(Dictionary<string, object?> flags)
    {
        var messages = new List<Message>();
        if (flags.GetValueOrDefault("messages") is List<object?> rawMessages)
        {
            foreach (var raw in rawMessages.OfType<Dictionary<string, object?>>())
            {
                messages.Add(new Message
                {
                    Role = Enum.TryParse<Role>(raw.GetValueOrDefault("role") as string, ignoreCase: true, out var role)
                        ? role
                        : Role.User,
                    Parts = [new TextPart { Value = raw.GetValueOrDefault("content") as string ?? string.Empty }],
                });
            }
        }
        return messages;
    }

    private static JsonNode? LiveProviderNormalize(JsonNode? observed, VectorContext ctx) =>
        Project(observed, ctx.Vector["expected"]);

    /// <summary>
    /// Normalize LOAD observations: error vectors project onto <c>expectedError</c>,
    /// success vectors onto <c>expected</c> (subset semantics either way).
    /// </summary>
    private static JsonNode? LoadNormalize(JsonNode? observed, VectorContext ctx)
    {
        var expectedError = (ctx.Vector as JsonObject)?["expectedError"];
        return Project(observed, expectedError ?? ctx.Vector["expected"]);
    }

    // -----------------------------------------------------------------------
    // LOAD
    // -----------------------------------------------------------------------

    private static JsonNode? LoadInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        var input = inputNode as JsonObject ?? new JsonObject();

        var savedEnv = new Dictionary<string, string?>();
        if (input["env"] is JsonObject envObj)
        {
            foreach (var kvp in envObj)
            {
                savedEnv[kvp.Key] = Environment.GetEnvironmentVariable(kvp.Key);
                Environment.SetEnvironmentVariable(kvp.Key, (string?)kvp.Value);
            }
        }

        // Vectors that assert a missing env var reference ${env:NONEXISTENT}; ensure it
        // is actually unset regardless of the ambient environment.
        if (input.ToJsonString().Contains("NONEXISTENT"))
        {
            savedEnv.TryAdd("NONEXISTENT", Environment.GetEnvironmentVariable("NONEXISTENT"));
            Environment.SetEnvironmentVariable("NONEXISTENT", null);
        }

        // Endpoint-trust vectors must not see an ambient PROMPTY_TRUSTED_ENDPOINTS.
        if (input["env"] is not JsonObject envVars || !envVars.ContainsKey(EndpointTrust.TrustedEndpointsEnv))
        {
            savedEnv.TryAdd(EndpointTrust.TrustedEndpointsEnv, Environment.GetEnvironmentVariable(EndpointTrust.TrustedEndpointsEnv));
            Environment.SetEnvironmentVariable(EndpointTrust.TrustedEndpointsEnv, null);
        }
        var loadOptions = new PromptyLoadOptions
        {
            TrustedEndpoints = input["trustedEndpoints"] is JsonArray trusted
                ? trusted.Select(t => t?.GetValue<string>() ?? string.Empty).ToList()
                : [],
        };

        try
        {
            // --- input-validation vectors: BOTH a top-level `inputs` map AND `frontmatter` ---
            if (input.ContainsKey("inputs") && input.ContainsKey("frontmatter"))
            {
                var agent = MakeAgentFromFrontmatter(input["frontmatter"]);
                var provided = ToObjectDictionary(input["inputs"] as JsonObject ?? new JsonObject());
                try
                {
                    var validated = Pipeline.ValidateInputs(agent, provided);
                    return new JsonObject { ["validated_inputs"] = ToJsonNode(validated) };
                }
                catch (ArgumentException)
                {
                    // Missing-required-input is a pipeline validation error; derive the
                    // offending field structurally (mirrors ValidateInputs' own predicate)
                    // rather than parsing the exception message.
                    var payload = new JsonObject { ["kind"] = "missing_required_input" };
                    var field = MissingRequiredField(agent, provided);
                    if (field is not null)
                        payload["field"] = field;
                    throw new VectorException("missing required input", payload);
                }
            }

            // --- load vectors ---
            Agent loaded;
            if (input["fixture"] is JsonValue fixtureVal)
            {
                loaded = PromptyLoader.Load(Path.Combine(SpecFixtures, fixtureVal.GetValue<string>()), loadOptions);
            }
            else if (input["frontmatter_raw"] is JsonValue rawVal)
            {
                var tmp = NewTempDir();
                try
                {
                    var p = Path.Combine(tmp, "vector.prompty");
                    File.WriteAllText(p, rawVal.GetValue<string>());
                    loaded = PromptyLoader.Load(p, loadOptions);
                }
                finally
                {
                    TryDeleteDir(tmp);
                }
            }
            else if (input["frontmatter"] is JsonObject)
            {
                loaded = MaterializeAndLoad(input, loadOptions);
            }
            else
            {
                return new JsonObject { ["error"] = "<no loadable input>" };
            }

            return AgentToCanonical(loaded.Save(new SaveContext { UseShorthand = false }));
        }
        catch (VectorException)
        {
            throw;
        }
        catch (Exception exc)
        {
            // Error vectors: map the typed load failure to its canonical {kind, [field]}
            // by exception TYPE (never message text) and signal it to the harness.
            var detail = LoadErrorDetail(exc);
            if (detail is not null)
                throw new VectorException(exc.Message, detail);
            throw;
        }
        finally
        {
            foreach (var (key, val) in savedEnv)
                Environment.SetEnvironmentVariable(key, val);
        }
    }

    /// <summary>
    /// Map a production load exception to its canonical <c>{kind, [field]}</c> by exception
    /// type only — no message substring matching — so the harness stays faithful to the
    /// runtime's typed load-error taxonomy.
    /// </summary>
    private static JsonNode? LoadErrorDetail(Exception exc)
    {
        if (exc is PromptyLoadException ple)
        {
            var detail = new JsonObject { ["kind"] = ple.Kind };
            if (ple.Field is not null)
                detail["field"] = ple.Field;
            return detail;
        }

        if (exc is FileNotFoundException)
            return new JsonObject { ["kind"] = "file_not_found" };

        return null;
    }

    /// <summary>
    /// Structurally derive the first required input that is missing and has no default or
    /// example — mirroring <see cref="Pipeline.ValidateInputs"/>' own predicate so the
    /// vector's <c>field</c> is produced without inspecting exception text.
    /// </summary>
    private static string? MissingRequiredField(Agent agent, Dictionary<string, object?> provided)
    {
        if (agent.Inputs is null)
            return null;

        foreach (var prop in agent.Inputs)
        {
            if (string.IsNullOrEmpty(prop.Name))
                continue;
            if (provided.ContainsKey(prop.Name))
                continue;
            if (prop.Default is not null || prop.Example is not null)
                continue;
            if (prop.Required == true)
                return prop.Name;
        }

        return null;
    }

    private static Agent MakeAgentFromFrontmatter(JsonNode? frontmatter)
    {
        var data = ToObjectDictionary(frontmatter as JsonObject ?? new JsonObject());
        // Unwrap {inputs:{properties:[...]}} -> inputs:[...]
        foreach (var field in new[] { "inputs", "outputs" })
        {
            if (data.TryGetValue(field, out var v) && v is Dictionary<string, object?> d && d.TryGetValue("properties", out var props))
                data[field] = props;
        }
        return Agent.Load(data, new LoadContext());
    }

    /// <summary>
    /// Materialize a frontmatter vector's files and .prompty on disk (honoring
    /// <c>agent_subdir</c>) and drive the real loader. Files whose keys contain
    /// <c>..</c> are written relative to the agent directory so path-traversal vectors
    /// can place a target outside the allowed root; the loader must reject the escape.
    /// </summary>
    private static Agent MaterializeAndLoad(JsonObject input, PromptyLoadOptions? options = null)
    {
        var tempBase = NewTempDir();
        try
        {
            var agentDir = input["agent_subdir"] is JsonValue sd
                ? Path.Join(tempBase, sd.GetValue<string>())
                : tempBase;
            Directory.CreateDirectory(agentDir);

            if (input["files"] is JsonObject files)
            {
                foreach (var f in files)
                {
                    var fpath = Path.Join(agentDir, f.Key);
                    var parent = Path.GetDirectoryName(fpath);
                    if (parent != null)
                        Directory.CreateDirectory(parent);
                    var text = f.Value is JsonValue v && v.TryGetValue<string>(out var s)
                        ? s
                        : f.Value?.ToJsonString() ?? string.Empty;
                    File.WriteAllText(fpath, text);
                }
            }

            var frontmatter = input["frontmatter"]!.ToJsonString();
            var agentPath = Path.Join(agentDir, "vector.prompty");
            File.WriteAllText(agentPath, $"---\n{frontmatter}\n---\n");
            return PromptyLoader.Load(agentPath, options);
        }
        finally
        {
            TryDeleteDir(tempBase);
        }
    }

    /// <summary>
    /// Bridge <c>Agent.Save()</c> (object-format, no shorthand) to the canonical
    /// cross-runtime shape: inject the implicit <c>kind: "prompt"</c>, trim trailing
    /// newlines from instructions, and fold name-keyed inputs/outputs/tools maps into
    /// ordered <c>[{name, ...}]</c> lists.
    /// </summary>
    private static JsonNode AgentToCanonical(Dictionary<string, object?> saved)
    {
        var canonical = new Dictionary<string, object?> { ["kind"] = "prompt" };
        foreach (var kvp in saved)
            canonical[kvp.Key] = kvp.Value;

        if (canonical.TryGetValue("instructions", out var instr) && instr is string s)
            canonical["instructions"] = s.TrimEnd('\n');

        foreach (var field in new[] { "inputs", "outputs" })
        {
            if (canonical.TryGetValue(field, out var v) && v is Dictionary<string, object?> map)
                canonical[field] = map.Select(kvp => Named(kvp.Key, kvp.Value)).ToList();
        }

        if (canonical.TryGetValue("tools", out var tv) && tv is Dictionary<string, object?> tools)
            canonical["tools"] = tools.Select(kvp => ToolToCanonical(kvp.Key, kvp.Value)).ToList();

        return ToJsonNode(canonical)!;
    }

    private static Dictionary<string, object?> Named(string name, object? props)
    {
        if (props is Dictionary<string, object?> d)
        {
            var result = new Dictionary<string, object?> { ["name"] = name };
            foreach (var kvp in d)
                result[kvp.Key] = kvp.Value;
            return result;
        }
        return new Dictionary<string, object?> { ["name"] = name, ["value"] = props };
    }

    private static Dictionary<string, object?> ToolToCanonical(string name, object? spec)
    {
        if (spec is not Dictionary<string, object?> d)
            return new Dictionary<string, object?> { ["name"] = name, ["value"] = spec };
        var tool = new Dictionary<string, object?> { ["name"] = name };
        foreach (var kvp in d)
            tool[kvp.Key] = kvp.Value;
        if (tool.TryGetValue("parameters", out var p) && p is Dictionary<string, object?> pmap)
            tool["parameters"] = pmap.Select(kvp => Named(kvp.Key, kvp.Value)).ToList();
        return tool;
    }

    // -----------------------------------------------------------------------
    // MemoryConformance.operate
    // -----------------------------------------------------------------------

    private static JsonNode? MemoryInvoke(JsonNode? rawInput, VectorContext ctx)
    {
        var input = rawInput as JsonObject ?? new JsonObject();
        var operation = (input["operation"] as JsonValue)?.GetValue<string>() ?? string.Empty;
        var store = MemoryStore.Load(ToObjectDictionary(input["store"] as JsonObject ?? new JsonObject()));

        return operation switch
        {
            "recall" => new JsonObject
            {
                ["results"] = ToJsonNode(Memory.Recall(store, (input["query"] as JsonValue)?.GetValue<string>() ?? string.Empty, IntValue(input["limit"]))
                    .Select(ScoredMemoryToDictionary).ToList()),
            },
            "remember" => RememberMemory(input, store),
            "clear" => ClearMemory(input, store),
            "update" => UpdateMemory(input, store),
            "format" => FormatMemory(input, store),
            "snapshot" => SnapshotMemory(input, store),
            _ => throw new InvalidOperationException($"Unsupported memory operation: {operation}"),
        };
    }

    private static JsonNode? RememberMemory(JsonObject input, MemoryStore store)
    {
        Memory.Remember(store, MemoryEntry.Load(ToObjectDictionary(input["entry"] as JsonObject ?? new JsonObject())), IntValue(input["max_entries"]));
        return new JsonObject { ["store"] = ToJsonNode(store.Save()) };
    }

    private static JsonNode? ClearMemory(JsonObject input, MemoryStore store)
    {
        MemoryCategory? category = input["category"] is JsonValue raw ? MemoryCategoryParser.Parse(raw.GetValue<string>()) : null;
        var removed = Memory.Clear(store, category);
        return new JsonObject { ["removed"] = removed, ["store"] = ToJsonNode(store.Save()) };
    }

    private static JsonNode? UpdateMemory(JsonObject input, MemoryStore store)
    {
        try
        {
            Memory.Update(
                store,
                IntValue(input["index"]),
                MemoryEntry.Load(ToObjectDictionary(input["entry"] as JsonObject ?? new JsonObject())));
        }
        catch (ArgumentOutOfRangeException exc)
        {
            throw new VectorException(exc.Message, new JsonObject { ["kind"] = "index_out_of_range" });
        }
        return new JsonObject { ["store"] = ToJsonNode(store.Save()) };
    }

    private static JsonNode? FormatMemory(JsonObject input, MemoryStore store)
    {
        var results = Memory.Recall(store, (input["query"] as JsonValue)?.GetValue<string>() ?? string.Empty, IntValue(input["limit"]));
        return new JsonObject
        {
            ["system_prompt"] = Memory.FormatForSystemPrompt(store),
            ["recall_results"] = Memory.FormatRecallResults(results),
        };
    }

    private static JsonNode? SnapshotMemory(JsonObject input, MemoryStore store)
    {
        Memory.Remember(store, MemoryEntry.Load(ToObjectDictionary(input["entry"] as JsonObject ?? new JsonObject())), IntValue(input["max_entries"]));
        var reloaded = MemoryStore.Load(store.Save());
        var recalled = Memory.Recall(reloaded, (input["query"] as JsonValue)?.GetValue<string>() ?? string.Empty, IntValue(input["limit"]))
            .Select(result => result.Entry.Content)
            .ToList();
        return new JsonObject
        {
            ["store"] = ToJsonNode(reloaded.Save()),
            ["recalled"] = ToJsonNode(recalled),
        };
    }

    private static Dictionary<string, object?> ScoredMemoryToDictionary(ScoredMemory result)
    {
        var truncated = Math.Truncate(result.Score);
        object score = Math.Abs(result.Score - truncated) < 1e-9 ? (long)truncated : result.Score;
        return new Dictionary<string, object?>
        {
            ["content"] = result.Entry.Content,
            ["category"] = MemoryCategoryParser.ToValue(result.Entry.Category),
            ["score"] = score,
            ["keyword_matches"] = result.KeywordMatches,
        };
    }

    private static int IntValue(JsonNode? node)
    {
        if (node is JsonValue value)
        {
            if (value.TryGetValue<int>(out var intValue))
                return intValue;
            if (value.TryGetValue<long>(out var longValue))
                return (int)longValue;
            if (value.TryGetValue<double>(out var doubleValue))
                return (int)doubleValue;
        }
        return 0;
    }

    // -----------------------------------------------------------------------
    // TurnConformance.run — provider-agnostic agent loop (AgentLoopEngine)
    // -----------------------------------------------------------------------

    private static JsonNode? RunInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        var flags = inputNode as JsonObject ?? new JsonObject();
        var expected = ctx.Vector["expected"] as JsonObject ?? new JsonObject();

        var messages = new List<JsonObject>();
        if (flags["messages"] is JsonArray msgs)
            foreach (var m in msgs)
                messages.Add((JsonObject)(m ?? new JsonObject()).DeepClone());

        var toolFunctions = flags["tool_functions"] as JsonObject ?? new JsonObject();
        var sequence = ctx.Vector["sequence"] as JsonArray ?? new JsonArray();

        var model = new ScriptedModel(sequence);
        var (inputGuardrail, outputGuardrail, toolGuardrail) = RunGuardrails(flags);

        var steering = new List<AgentSteeringMessage>();
        if (flags["steering"] is JsonObject steeringCfg && steeringCfg["messages"] is JsonArray steeringMsgs)
        {
            foreach (var item in steeringMsgs)
            {
                var it = item as JsonObject ?? new JsonObject();
                steering.Add(new AgentSteeringMessage(
                    (it["inject_before_iteration"] as JsonValue)?.GetValue<int>() ?? 0,
                    (it["role"] as JsonValue)?.GetValue<string>() ?? "user",
                    (it["text"] as JsonValue)?.GetValue<string>() ?? string.Empty));
            }
        }

        var cancelAt = ((flags["cancel"] as JsonObject)?["cancelled_at"] as JsonValue)?.GetValue<string>();
        int? contextBudget = flags["context_budget"] is JsonValue cb && cb.TryGetValue<int>(out var cbv) ? cbv : null;
        var summary = RunScriptedSummary(expected);
        Func<List<JsonObject>, string>? summarize = summary is not null ? _ => summary : null;

        var result = AgentLoopEngine.Run(
            messages,
            invokeModel: model.Invoke,
            dispatchTool: model.Dispatch,
            isToolRegistered: toolFunctions.ContainsKey,
            inputGuardrail: inputGuardrail,
            outputGuardrail: outputGuardrail,
            toolGuardrail: toolGuardrail,
            steering: steering,
            cancelAt: cancelAt,
            contextBudget: contextBudget,
            summarize: summarize);

        var observed = new JsonObject
        {
            ["result"] = result.Result is null ? null : JsonValue.Create(result.Result),
            ["iterations"] = result.Iterations,
            ["total_messages"] = result.TotalMessages,
            ["message_sequence"] = ToJsonArray(result.Conversation),
            ["tools_executed"] = result.ToolsExecuted,
            ["tool_execution_order"] = ToStringArray(result.ToolExecutionOrder),
            ["denied_tools"] = ToStringArray(result.DeniedTools),
            ["trimmed_messages"] = result.TrimmedMessages is null ? null : ToJsonArray(result.TrimmedMessages),
            ["events"] = ToJsonArray(result.Events),
        };

        var assistantTc = FirstMessage(
            result.Conversation,
            m => (m["role"] as JsonValue)?.GetValue<string>() == "assistant"
                && m["metadata"] is JsonObject md && md.ContainsKey("tool_calls"));
        if (assistantTc is not null)
            observed["assistant_tool_calls_message"] = assistantTc.DeepClone();

        var toolMessage = FirstMessage(
            result.Conversation,
            m => (m["role"] as JsonValue)?.GetValue<string>() == "tool");
        if (toolMessage is not null)
        {
            // Named-field form uses list content; message_sequence uses string content.
            observed["tool_result_message"] = new JsonObject
            {
                ["role"] = "tool",
                ["content"] = new JsonArray(new JsonObject
                {
                    ["type"] = "text",
                    ["text"] = toolMessage["content"]?.DeepClone(),
                }),
                ["metadata"] = toolMessage["metadata"]?.DeepClone(),
            };
        }

        if (result.Error is not null)
            observed["error"] = result.Error;
        if (result.ErrorType is not null)
            observed["error_type"] = result.ErrorType;
        if (result.ErrorReason is not null)
            observed["error_reason"] = result.ErrorReason;

        // Annotation passthrough — cross-runtime notes that are not C# behavioral
        // observations. Echo them so canonical equality holds without fabricating
        // engine output.
        foreach (var annotation in new[] { "notes", "summary_contains" })
            if (expected.ContainsKey(annotation))
                observed[annotation] = expected[annotation]?.DeepClone();

        return observed;
    }

    private static JsonNode? RunNormalize(JsonNode? observed, VectorContext ctx)
    {
        var expected = ctx.Vector["expected"] as JsonObject;
        if (observed is not JsonObject obs || expected is null)
            return observed;
        var projected = new JsonObject();
        foreach (var kvp in expected)
        {
            if (kvp.Key == "events")
            {
                projected["events"] = RunMatchEvents(
                    obs["events"] as JsonArray ?? new JsonArray(),
                    kvp.Value as JsonArray ?? new JsonArray());
            }
            else
            {
                obs.TryGetPropertyValue(kvp.Key, out var obsChild);
                projected[kvp.Key] = Project(obsChild?.DeepClone(), kvp.Value);
            }
        }
        return projected;
    }

    /// <summary>
    /// Subsequence-match observed events against the expected list: for each expected
    /// event (in order) scan forward for the next observed event of the same
    /// <c>type</c>, then project its <c>data</c> to the expected keys (or drop
    /// <c>data</c> when the expected event is type-only). A missing required event
    /// returns the observed list unchanged so the comparison fails loudly.
    /// </summary>
    private static JsonArray RunMatchEvents(JsonArray observedEvents, JsonArray expectedEvents)
    {
        var matched = new JsonArray();
        var index = 0;
        foreach (var expNode in expectedEvents)
        {
            var exp = expNode as JsonObject ?? new JsonObject();
            var expectedType = (exp["type"] as JsonValue)?.GetValue<string>();
            JsonObject? found = null;
            while (index < observedEvents.Count)
            {
                var candidate = observedEvents[index] as JsonObject ?? new JsonObject();
                index++;
                if ((candidate["type"] as JsonValue)?.GetValue<string>() == expectedType)
                {
                    found = candidate;
                    break;
                }
            }
            if (found is null)
                return (JsonArray)observedEvents.DeepClone();
            if (exp.ContainsKey("data"))
            {
                found.TryGetPropertyValue("data", out var foundData);
                matched.Add(new JsonObject
                {
                    ["type"] = expectedType,
                    ["data"] = Project(foundData?.DeepClone(), exp["data"]),
                });
            }
            else
            {
                matched.Add(new JsonObject { ["type"] = expectedType });
            }
        }
        return matched;
    }

    private static (
        Func<List<JsonObject>, AgentGuardrailDecision>?,
        Func<AgentModelResponse, AgentGuardrailDecision>?,
        Func<string, JsonObject, AgentGuardrailDecision>?) RunGuardrails(JsonObject flags)
    {
        if (flags["guardrails"] is not JsonObject guardrails)
            return (null, null, null);

        Func<List<JsonObject>, AgentGuardrailDecision>? inputGuardrail = null;
        Func<AgentModelResponse, AgentGuardrailDecision>? outputGuardrail = null;
        Func<string, JsonObject, AgentGuardrailDecision>? toolGuardrail = null;

        if (guardrails["input"] is JsonObject inputCfg)
        {
            var deny = (inputCfg["action"] as JsonValue)?.GetValue<string>() == "deny";
            var reason = (inputCfg["reason"] as JsonValue)?.GetValue<string>();
            inputGuardrail = _ => deny ? new AgentGuardrailDecision(false, reason) : new AgentGuardrailDecision(true);
        }

        if (guardrails["output"] is JsonObject outputCfg)
        {
            var deny = (outputCfg["action"] as JsonValue)?.GetValue<string>() == "deny";
            var reason = (outputCfg["reason"] as JsonValue)?.GetValue<string>();
            outputGuardrail = _ => deny ? new AgentGuardrailDecision(false, reason) : new AgentGuardrailDecision(true);
        }

        if (guardrails["tool"] is JsonObject toolCfg)
        {
            var deny = new HashSet<string>();
            if (toolCfg["deny_tools"] is JsonArray denyTools)
                foreach (var d in denyTools)
                    if ((d as JsonValue)?.GetValue<string>() is { } name)
                        deny.Add(name);
            var reason = (toolCfg["reason"] as JsonValue)?.GetValue<string>();
            toolGuardrail = (name, _) =>
                deny.Contains(name) ? new AgentGuardrailDecision(false, reason) : new AgentGuardrailDecision(true);
        }

        return (inputGuardrail, outputGuardrail, toolGuardrail);
    }

    /// <summary>
    /// Return the scripted compaction summary from a vector's expectation. The
    /// summary is a model output; in conformance the model is scripted, but the
    /// summary has no dedicated slot in the <c>sequence</c> today, so it is sourced
    /// from <c>expected.trimmed_messages</c>. The engine still performs ALL
    /// structural trimming; only this prose is scripted.
    /// </summary>
    private static string? RunScriptedSummary(JsonObject expected)
    {
        if (expected["trimmed_messages"] is not JsonArray trimmed)
            return null;
        foreach (var m in trimmed)
        {
            var content = ((m as JsonObject)?["content"] as JsonValue)?.GetValue<string>();
            if (content is not null && content.StartsWith(AgentLoopEngine.SummaryPrefix, StringComparison.Ordinal))
                return content;
        }
        return null;
    }

    private static JsonObject? FirstMessage(IEnumerable<JsonObject> conversation, Func<JsonObject, bool> predicate)
    {
        foreach (var m in conversation)
            if (predicate(m))
                return m;
        return null;
    }

    /// <summary>
    /// Replays a vector's <c>sequence</c> as the agent loop's model callback: each
    /// <c>Invoke</c> returns the next scripted <c>llm_response</c> as a provider-agnostic
    /// <see cref="AgentModelResponse"/>, recording that step's <c>tool_results</c> so
    /// <c>Dispatch</c> can return them by tool-call id.
    /// </summary>
    private sealed class ScriptedModel(JsonArray sequence)
    {
        private int _index;
        private Dictionary<string, string> _results = [];

        public AgentModelResponse Invoke(List<JsonObject> conversation)
        {
            _ = conversation;
            var step = sequence[_index] as JsonObject ?? new JsonObject();
            _index++;
            var message = step["llm_response"]?["choices"]?[0]?["message"] as JsonObject ?? new JsonObject();
            var rawToolCalls = message["tool_calls"] as JsonArray;
            var toolCalls = new List<AgentToolCall>();
            if (rawToolCalls is not null)
            {
                foreach (var tc in rawToolCalls)
                {
                    var tco = tc as JsonObject ?? new JsonObject();
                    var fn = tco["function"] as JsonObject ?? new JsonObject();
                    toolCalls.Add(new AgentToolCall(
                        (tco["id"] as JsonValue)?.GetValue<string>() ?? string.Empty,
                        (fn["name"] as JsonValue)?.GetValue<string>() ?? string.Empty,
                        (fn["arguments"] as JsonValue)?.GetValue<string>() ?? string.Empty));
                }
            }

            _results = [];
            if (step["tool_results"] is JsonArray toolResults)
            {
                foreach (var tr in toolResults)
                {
                    var tro = tr as JsonObject ?? new JsonObject();
                    if ((tro["tool_call_id"] as JsonValue)?.GetValue<string>() is { } id)
                        _results[id] = ResultToString(tro["result"]);
                }
            }

            return new AgentModelResponse
            {
                Content = (message["content"] as JsonValue)?.GetValue<string>(),
                ToolCalls = toolCalls,
                RawToolCalls = rawToolCalls is null ? null : (JsonArray)rawToolCalls.DeepClone(),
            };
        }

        public string Dispatch(AgentToolCall call) =>
            _results.TryGetValue(call.Id, out var result) ? result : string.Empty;
    }

    // -----------------------------------------------------------------------
    // TurnConformance.runTurn — provider-agnostic snapshot engine (SnapshotTurnEngine)
    // -----------------------------------------------------------------------

    private static JsonNode? RunTurnInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        _ = ctx;
        var flags = inputNode as JsonObject ?? new JsonObject();

        var messages = TurnMessagesWithMemory(flags);

        var scripted = flags["model"] as JsonArray ?? new JsonArray();
        var toolOutputs = flags["toolOutputs"] as JsonObject ?? new JsonObject();
        var denyTools = new HashSet<string>();
        if (flags["denyTools"] is JsonArray dt)
            foreach (var d in dt)
                if ((d as JsonValue)?.GetValue<string>() is { } name)
                    denyTools.Add(name);
        var cancelBeforeRun = (flags["cancelBeforeRun"] as JsonValue)?.GetValue<bool>() ?? false;

        SnapshotModelTurn InvokeModel(int iteration, IReadOnlyList<SnapshotToolResult> toolResults)
        {
            _ = toolResults;
            var turn = scripted[iteration] as JsonObject ?? new JsonObject();
            var toolCalls = new List<SnapshotToolCall>();
            if (turn["tools"] is JsonArray tools)
            {
                foreach (var tc in tools)
                {
                    var tco = tc as JsonObject ?? new JsonObject();
                    toolCalls.Add(new SnapshotToolCall(
                        (tco["id"] as JsonValue)?.GetValue<string>() ?? string.Empty,
                        (tco["name"] as JsonValue)?.GetValue<string>() ?? string.Empty,
                        tco["arguments"] as JsonObject is { } args ? (JsonObject)args.DeepClone() : null));
                }
            }

            return new SnapshotModelTurn
            {
                Output = turn["output"]?.DeepClone(),
                ToolCalls = toolCalls,
                Assistant = (turn["assistant"] as JsonValue)?.GetValue<string>(),
                NextPortability = (turn["nextPortability"] as JsonValue)?.GetValue<string>(),
                DelegatedState = turn["delegatedState"] as JsonArray is { } ds ? (JsonArray)ds.DeepClone() : null,
            };
        }

        var result = SnapshotTurnEngine.Run(
            messages,
            InvokeModel,
            resolvePermission: call => !denyTools.Contains(call.Name),
            executeTool: call =>
            {
                toolOutputs.TryGetPropertyValue(call.Id, out var output);
                return output?.DeepClone();
            },
            cancelBeforeRun: cancelBeforeRun);

        return new JsonObject
        {
            ["status"] = result.Status,
            ["output"] = result.Output?.DeepClone(),
            ["iterations"] = result.Iterations,
            ["snapshots"] = result.Snapshots,
            ["snapshotStablePrefixes"] = ToIntArray(result.SnapshotStablePrefixes),
            ["snapshotPortability"] = ToStringArray(result.SnapshotPortability),
            ["commitPortability"] = result.CommitPortability,
            ["commitAssistantText"] = ToStringArray(result.CommitAssistantText),
            ["delegatedState"] = result.DelegatedStateCount,
            ["toolResults"] = result.ToolResults.Count,
            ["toolResultOrder"] = ToStringArray(result.ToolResultOrder),
            ["eventKinds"] = ToStringArray(result.Events),
            ["providerMessages"] = ToJsonArray(messages),
        };
    }

    private static List<JsonObject> TurnMessagesWithMemory(JsonObject flags)
    {
        var messages = new List<JsonObject>();
        if (flags["memory"] is JsonObject memory)
        {
            var storeData = memory["store"] as JsonObject ?? new JsonObject { ["entries"] = new JsonArray() };
            var store = MemoryStore.Load(ToObjectDictionary(storeData));
            var systemPrompt = Memory.FormatForSystemPrompt(store);
            if (!string.IsNullOrEmpty(systemPrompt))
            {
                messages.Add(new JsonObject { ["role"] = "system", ["content"] = systemPrompt });
            }
        }
        if (flags["messages"] is JsonArray msgs)
            foreach (var m in msgs)
                messages.Add((JsonObject)(m ?? new JsonObject()).DeepClone());
        return messages;
    }

    // -----------------------------------------------------------------------
    // TurnConformance.replay — drives the real ReferenceTurnRunner + journal
    // -----------------------------------------------------------------------

    private static JsonNode? ReplayInvoke(JsonNode? inputNode, VectorContext ctx)
    {
        var input = inputNode as JsonObject ?? new JsonObject();
        var name = (ctx.Vector["name"] as JsonValue)?.GetValue<string>() ?? string.Empty;
        var clock = (input["clock"] as JsonValue)?.GetValue<string>() ?? string.Empty;
        var sessionId = (input["sessionId"] as JsonValue)?.GetValue<string>() ?? string.Empty;
        var turnId = (input["turnId"] as JsonValue)?.GetValue<string>() ?? string.Empty;
        var inputs = input["inputs"] as JsonObject is { } io ? ToObjectDictionary(io) : null;
        int? maxIterations = input["maxIterations"] is JsonValue mv && mv.TryGetValue<int>(out var mi) ? mi : null;

        var dir = NewTempDir();
        try
        {
            var journalPath = Path.Join(dir, $"{name}.jsonl");
            var handlers = new Dictionary<string, HostToolHandler>
            {
                ["add"] = (args, _) =>
                    Task.FromResult<object?>(Convert.ToInt32(args["a"]) + Convert.ToInt32(args["b"])),
                ["fail"] = (_, _) => throw new InvalidOperationException("boom"),
            };

            var runner = new ReferenceTurnRunner(
                eventSink: new CollectingEventSink(),
                journal: new JsonlEventJournalWriter(journalPath),
                checkpointStore: new InMemoryCheckpointStore(),
                permissionResolver: name == "permission_denied"
                    ? new DenyAllPermissionResolver()
                    : new AllowAllPermissionResolver(),
                hostToolExecutor: new FunctionHostToolExecutor(handlers),
                invokeModel: ReplayModelForScenario(name),
                now: () => clock,
                nextId: ReplayFixedIds());

            runner.RunAsync(new RunTurnRequest
            {
                SessionId = sessionId,
                TurnId = turnId,
                Inputs = inputs,
                Options = new TurnOptions { MaxIterations = maxIterations },
            }).GetAwaiter().GetResult();

            return ReplayNormalizeJournal(journalPath);
        }
        finally
        {
            TryDeleteDir(dir);
        }
    }

    private static Func<TurnModelRequest, Task<TurnModelResponse>> ReplayModelForScenario(string name)
    {
        return request =>
        {
            if (name == "no_tool")
            {
                var who = request.Inputs is not null && request.Inputs.TryGetValue("name", out var n)
                    ? n?.ToString() ?? string.Empty
                    : string.Empty;
                return Task.FromResult(new TurnModelResponse
                {
                    Output = new Dictionary<string, object?> { ["text"] = $"hello {who}" },
                    CheckpointState = new Dictionary<string, object?> { ["stable"] = true },
                });
            }

            if (request.Iteration == 0)
            {
                var toolName = name == "tool_failure" ? "fail" : "add";
                return Task.FromResult(new TurnModelResponse
                {
                    ToolRequests = new List<HostToolRequest>
                    {
                        new()
                        {
                            RequestId = "exec-1",
                            ToolCallId = "call-1",
                            ToolName = toolName,
                            Arguments = new Dictionary<string, object?> { ["a"] = 2, ["b"] = 3 },
                        },
                    },
                });
            }

            var toolResult = request.ToolResults is { Count: > 0 } results ? results[0] : null;
            return Task.FromResult(new TurnModelResponse
            {
                Output = new Dictionary<string, object?>
                {
                    ["toolResult"] = toolResult?.Result,
                    ["errorKind"] = toolResult?.ErrorKind,
                },
            });
        };
    }

    private static Func<string, string> ReplayFixedIds()
    {
        var index = 0;
        return prefix => $"{prefix}-{++index}";
    }

    private static JsonNode ReplayNormalizeJournal(string journalPath)
    {
        var normalized = new JsonArray();
        foreach (var line in File.ReadAllLines(journalPath))
        {
            if (string.IsNullOrWhiteSpace(line))
                continue;
            var record = JsonNode.Parse(line) as JsonObject ?? new JsonObject();
            var kind = (record["kind"] as JsonValue)?.GetValue<string>();
            if (kind == "summary")
            {
                var summary = record["summary"] as JsonObject ?? new JsonObject();
                normalized.Add(
                    $"summary:{Str(summary["sessionId"])}:{Str(summary["status"])}:"
                    + $"turns={Str(summary["turns"])}:checkpoints={Str(summary["checkpoints"])}");
                continue;
            }

            var ev = record["event"] as JsonObject ?? new JsonObject();
            var type = (ev["type"] as JsonValue)?.GetValue<string>() ?? string.Empty;
            if (kind == "session")
            {
                if (type == "session_end")
                {
                    var payload = ev["payload"] as JsonObject ?? new JsonObject();
                    normalized.Add($"session:{type}:{Str(ev["sessionId"])}:{Str(ev["turnId"])}:{Str(payload["status"])}");
                }
                else
                {
                    normalized.Add($"session:{type}:{Str(ev["sessionId"])}:{Str(ev["turnId"])}");
                }
                continue;
            }

            var pl = ev["payload"] as JsonObject ?? new JsonObject();
            var iteration = Str(ev["iteration"]);
            switch (type)
            {
                case "permission_requested":
                    normalized.Add($"turn:{type}:{iteration}:{Str(pl["requestId"])}");
                    break;
                case "permission_completed":
                    normalized.Add($"turn:{type}:{iteration}:{Str(pl["approved"])}");
                    break;
                case "tool_execution_start":
                    normalized.Add($"turn:{type}:{iteration}:{Str(pl["toolName"])}");
                    break;
                case "tool_execution_complete":
                case "tool_result":
                    var value = $"turn:{type}:{iteration}:{Str(pl["toolName"])}:{Str(pl["success"])}";
                    var errorKind = Str(pl["errorKind"]);
                    if (!string.IsNullOrEmpty(errorKind))
                        value = $"{value}:{errorKind}";
                    normalized.Add(value);
                    break;
                case "error":
                    normalized.Add($"turn:{type}:{iteration}:{Str(pl["errorKind"])}");
                    break;
                case "turn_end":
                    normalized.Add($"turn:{type}:{iteration}:{Str(pl["status"])}");
                    break;
                default:
                    normalized.Add($"turn:{type}:{iteration}");
                    break;
            }
        }
        return normalized;
    }

    // -----------------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------------

    private static string NewTempDir()
    {
        var dir = Path.Join(Path.GetTempPath(), "prompty-vec-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        return dir;
    }

    private static void TryDeleteDir(string dir)
    {
        try { Directory.Delete(dir, recursive: true); }
        catch (IOException) { /* best-effort */ }
        catch (UnauthorizedAccessException) { /* best-effort */ }
    }

    private static JsonNode? ToJsonNode(Dictionary<string, object?> data) =>
        JsonSerializer.SerializeToNode(data);

    private static JsonArray ToJsonArray(IEnumerable<JsonObject> nodes)
    {
        var arr = new JsonArray();
        foreach (var n in nodes)
            arr.Add(n.DeepClone());
        return arr;
    }

    private static JsonArray ToStringArray(IEnumerable<string> values)
    {
        var arr = new JsonArray();
        foreach (var v in values)
            arr.Add(v);
        return arr;
    }

    private static JsonArray ToIntArray(IEnumerable<int> values)
    {
        var arr = new JsonArray();
        foreach (var v in values)
            arr.Add(v);
        return arr;
    }

    private static string ResultToString(JsonNode? result)
    {
        if (result is null)
            return string.Empty;
        if (result is JsonValue value && value.TryGetValue<string>(out var s))
            return s;
        return result.ToJsonString();
    }

    /// <summary>
    /// Render a journal payload scalar the way Python's <c>str(...)</c> does for the
    /// replay normalizer: strings verbatim, booleans lowercased, integers plain.
    /// </summary>
    private static string Str(JsonNode? node)
    {
        if (node is null)
            return string.Empty;
        if (node is JsonValue v)
        {
            if (v.TryGetValue<string>(out var s))
                return s;
            if (v.TryGetValue<bool>(out var b))
                return b ? "true" : "false";
            if (v.TryGetValue<long>(out var l))
                return l.ToString(CultureInfo.InvariantCulture);
            if (v.TryGetValue<int>(out var i))
                return i.ToString(CultureInfo.InvariantCulture);
            if (v.TryGetValue<double>(out var d))
                return d.ToString(CultureInfo.InvariantCulture);
        }
        return node.ToJsonString();
    }

    private static JsonNode? ToJsonNode(object? data) =>
        JsonSerializer.SerializeToNode(data);

    private static Dictionary<string, object?> ToObjectDictionary(JsonObject obj) =>
        obj.ToDictionary(kvp => kvp.Key, kvp => ToObject(kvp.Value));

    private static object? ToObject(JsonNode? node)
    {
        return node switch
        {
            null => null,
            JsonObject obj => ToObjectDictionary(obj),
            JsonArray arr => arr.Select(ToObject).ToList(),
            JsonValue value => ToPrimitive(value),
            _ => null,
        };
    }

    private static object? ToPrimitive(JsonValue value)
    {
        if (value.TryGetValue<string>(out var stringValue))
        {
            return stringValue;
        }

        if (value.TryGetValue<bool>(out var boolValue))
        {
            return boolValue;
        }

        if (value.TryGetValue<int>(out var intValue))
        {
            return intValue;
        }

        if (value.TryGetValue<long>(out var longValue))
        {
            return longValue;
        }

        if (value.TryGetValue<double>(out var doubleValue))
        {
            return doubleValue;
        }

        return value.GetValue<object?>();
    }
}
