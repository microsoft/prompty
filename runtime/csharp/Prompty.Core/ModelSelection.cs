// Copyright (c) Microsoft. All rights reserved.

namespace Prompty.Core;

/// <summary>
/// Raised when a model call is made without an explicit <c>model.id</c> (spec §7.0).
/// Carries the canonical kind <c>model_id_required</c> plus the provider and apiType.
/// Subclasses <see cref="InvalidOperationException"/>, the runtime's configuration error type.
/// </summary>
public sealed class ModelIdRequiredException : InvalidOperationException
{
    /// <summary>Canonical error kind.</summary>
    public const string ErrorKind = "model_id_required";

    /// <summary>Canonical error kind (always <c>model_id_required</c>).</summary>
    public string Kind => ErrorKind;

    /// <summary>The agent's provider (e.g. <c>openai</c>, <c>foundry</c>, <c>anthropic</c>).</summary>
    public string Provider { get; }

    /// <summary>The apiType as requested by the caller (e.g. <c>agent</c>, <c>chat</c>).</summary>
    public string ApiType { get; }

    public ModelIdRequiredException(string provider, string apiType)
        : base(
            $"model.id is required for provider '{provider}' apiType '{apiType}'. " +
            "Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).")
    {
        Provider = provider;
        ApiType = apiType;
    }
}

/// <summary>
/// Explicit model selection shared by every provider (spec §7.0). <c>model.id</c> is
/// required for every provider and apiType, including embeddings. No provider may
/// substitute a hard-coded default model or fall back to environment variables.
/// </summary>
public static class ModelSelection
{
    /// <summary>
    /// Return the agent's <c>model.id</c> verbatim, or throw <see cref="ModelIdRequiredException"/>.
    /// Call before any client, authentication, or URL setup.
    /// </summary>
    public static string SelectModelId(Agent? agent, string apiType)
    {
        var id = agent?.Model?.Id;
        if (id is not null && id.Trim().Length > 0)
            return id;

        throw new ModelIdRequiredException(agent?.Model?.Provider ?? string.Empty, apiType);
    }
}
