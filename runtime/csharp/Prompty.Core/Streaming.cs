// Copyright (c) Microsoft. All rights reserved.

using System.Text.Json;

namespace Prompty.Core;

/// <summary>
/// Resolves whether an agent requests a streaming response.
/// </summary>
public static class Streaming
{
    /// <summary>The option / metadata key that requests streaming.</summary>
    public const string Key = "stream";

    /// <summary>
    /// Returns <c>true</c> when the agent requests streaming.
    /// <para>
    /// <c>model.options.additionalProperties.stream</c> is the canonical switch, matching the
    /// Python, TypeScript, and Rust runtimes. When it is set (true or false) it wins. The legacy
    /// <c>agent.Metadata["stream"]</c> flag is consulted only when the option is absent.
    /// </para>
    /// </summary>
    public static bool IsRequested(Agent agent)
    {
        var additional = agent.Model?.Options?.AdditionalProperties;
        if (additional is not null && additional.TryGetValue(Key, out var optionValue)
            && TryAsBool(optionValue, out var fromOptions))
            return fromOptions;

        return agent.Metadata?.TryGetValue(Key, out var metaValue) == true
            && TryAsBool(metaValue, out var fromMetadata) && fromMetadata;
    }

    private static bool TryAsBool(object? value, out bool result)
    {
        switch (value)
        {
            case bool b:
                result = b;
                return true;
            case JsonElement { ValueKind: JsonValueKind.True }:
                result = true;
                return true;
            case JsonElement { ValueKind: JsonValueKind.False }:
                result = false;
                return true;
            case string s when bool.TryParse(s, out var parsed):
                result = parsed;
                return true;
            default:
                result = false;
                return false;
        }
    }
}
