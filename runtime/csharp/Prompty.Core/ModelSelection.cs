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

/// <summary>Result of <see cref="ModelSelection.SelectModelId"/>.</summary>
/// <param name="Id">The model id (or deployment name) to send verbatim.</param>
/// <param name="WarningCode">A deprecation warning code, or <c>null</c> when none applies.</param>
public readonly record struct ModelSelectionResult(string Id, string? WarningCode);

/// <summary>
/// Explicit model selection shared by every provider (spec §7.0). No provider may
/// substitute a hard-coded default model or fall back to environment variables.
/// </summary>
public static class ModelSelection
{
    /// <summary>Warning code for the deprecated OpenAI embedding fallback.</summary>
    public const string MissingEmbeddingDefaultWarning = "model_id_missing_embedding_default";

    /// <summary>Deprecated embedding fallback; removed in 2.3.0.</summary>
    private const string DeprecatedEmbeddingModel = "text-embedding-ada-002";

    /// <summary>
    /// Pure selector: return the agent's <c>model.id</c> verbatim, the deprecated OpenAI
    /// embedding fallback (with a warning code), or throw <see cref="ModelIdRequiredException"/>.
    /// </summary>
    public static ModelSelectionResult SelectModelId(Agent? agent, string apiType)
    {
        var id = agent?.Model?.Id;
        if (id is not null && id.Trim().Length > 0)
            return new ModelSelectionResult(id, null);

        var provider = agent?.Model?.Provider ?? string.Empty;
        if (apiType == "embedding" && provider == "openai")
            return new ModelSelectionResult(DeprecatedEmbeddingModel, MissingEmbeddingDefaultWarning);

        throw new ModelIdRequiredException(provider, apiType);
    }

    /// <summary>
    /// Select the model id for an actual call and emit any deprecation warning to stderr.
    /// Call before any client, authentication, or URL setup.
    /// </summary>
    public static string ResolveForCall(Agent? agent, string apiType)
    {
        var (id, warning) = SelectModelId(agent, apiType);
        if (warning is not null)
            Console.Error.WriteLine(FormatWarning(warning));
        return id;
    }

    /// <summary>Human-readable text for a model-selection warning code.</summary>
    public static string FormatWarning(string warningCode) => warningCode switch
    {
        MissingEmbeddingDefaultWarning =>
            $"[prompty] warning: {warningCode}: model.id is not set for an OpenAI embedding call; " +
            $"falling back to '{DeprecatedEmbeddingModel}'. This fallback is deprecated and becomes an error " +
            "in 2.3.0. Set model.id in the .prompty frontmatter.",
        _ => $"[prompty] warning: {warningCode}",
    };
}
