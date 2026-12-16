// Copyright (c) Microsoft. All rights reserved.

namespace Prompty.Core;

/// <summary>
/// Loads .prompty files into typed Prompty instances.
/// Flow: read file → parse frontmatter/body → check endpoint trust (§2.5.1) → resolve ${env:}/${file:} refs → Prompty.Load().
/// </summary>
public static class PromptyLoader
{
    /// <summary>
    /// Load a .prompty file and return a fully typed Prompty instance.
    /// </summary>
    /// <param name="path">Path to the .prompty file (absolute or relative to cwd).</param>
    /// <param name="options">Optional load behavior, including additional allowed file roots.</param>
    /// <returns>A loaded Prompty instance with instructions from the markdown body.</returns>
    /// <exception cref="FileNotFoundException">If the file does not exist.</exception>
    /// <exception cref="InvalidOperationException">If frontmatter is invalid or env vars are missing.</exception>
    public static Agent Load(string path, PromptyLoadOptions? options = null)
    {
        var fullPath = Path.GetFullPath(path);
        if (!File.Exists(fullPath))
            throw new FileNotFoundException($"Prompty file not found: '{fullPath}'", fullPath);

        var contents = File.ReadAllText(fullPath);
        return Build(contents, fullPath, options);
    }

    /// <summary>
    /// Asynchronously load a .prompty file and return a fully typed Prompty instance.
    /// </summary>
    /// <param name="path">Path to the .prompty file (absolute or relative to cwd).</param>
    /// <param name="cancellationToken">Optional cancellation token.</param>
    /// <returns>A loaded Prompty instance with instructions from the markdown body.</returns>
    public static async Task<Agent> LoadAsync(string path, CancellationToken cancellationToken = default)
    {
        return await LoadAsync(path, options: null, cancellationToken);
    }

    /// <summary>
    /// Asynchronously load a .prompty file with explicit load options.
    /// </summary>
    /// <param name="path">Path to the .prompty file (absolute or relative to cwd).</param>
    /// <param name="options">Optional load behavior, including additional allowed file roots.</param>
    /// <param name="cancellationToken">Optional cancellation token.</param>
    /// <returns>A loaded Prompty instance with instructions from the markdown body.</returns>
    public static async Task<Agent> LoadAsync(
        string path,
        PromptyLoadOptions? options,
        CancellationToken cancellationToken = default)
    {
        var fullPath = Path.GetFullPath(path);
        if (!File.Exists(fullPath))
            throw new FileNotFoundException($"Prompty file not found: '{fullPath}'", fullPath);

        var contents = await File.ReadAllTextAsync(fullPath, cancellationToken);
        return Build(contents, fullPath, options);
    }

    /// <summary>
    /// Core loading logic shared by sync and async paths.
    /// </summary>
    private static Agent Build(string contents, string fullPath, PromptyLoadOptions? options)
    {
        // 1. Split frontmatter + body. A YAML parse failure surfaces as a typed
        //    invalid_frontmatter load error rather than a raw YamlDotNet exception.
        Dictionary<string, object?> data;
        try
        {
            data = FrontmatterParser.Parse(contents);
        }
        catch (PromptyLoadException)
        {
            throw;
        }
        catch (Exception ex)
        {
            throw new PromptyLoadException(
                "invalid_frontmatter",
                $"Invalid frontmatter in '{fullPath}': {ex.Message}");
        }

        // A bare-string template (e.g. `template: jinja2`) is not valid v2 — it must be
        // an object with format/parser. ${...} references are resolved later, so skip them.
        if (data.TryGetValue("template", out var tmpl)
            && tmpl is string templateString
            && !templateString.StartsWith("${", StringComparison.Ordinal))
        {
            throw new PromptyLoadException(
                "invalid_template",
                $"Template must be an object with format/parser, got string '{templateString}'.");
        }

        // 2. Endpoint trust (spec §2.5.1) runs on the RAW connection, before references resolve.
        //    File-backed model/connection content is inlined first so the load uses the checked content.
        EndpointTrust.CheckConnectionTrust(
            ReferenceResolver.InlineRawConnection(data, fullPath, options?.AllowedFileRoots),
            options?.TrustedEndpoints);

        // 3. Load via typed model with ${env:}/${file:} resolution
        var ctx = new LoadContext
        {
            PreProcess = ReferenceResolver.CreatePreProcess(fullPath, options?.AllowedFileRoots),
        };

        var agent = Agent.Load(data, ctx);

        // 4. Attach source path in metadata
        agent.Metadata ??= new Dictionary<string, object?>();
        agent.Metadata["__source_path"] = fullPath;

        return agent;
    }
}
