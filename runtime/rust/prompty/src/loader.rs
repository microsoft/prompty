//! Prompty loader — loads `.prompty` files into typed `Prompty` objects.
//!
//! Splits frontmatter (YAML) from the markdown body, resolves
//! `${protocol:value}` references (env vars, file includes) via
//! `LoadContext.pre_process`, and delegates to `Prompty::load_from_value()`.

use std::path::{Path, PathBuf};

use crate::model::Agent;
use crate::model::context::LoadContext;

pub mod endpoint_trust;
mod error;
mod frontmatter;
mod resolve;

pub use error::LoadError;

/// Options for loading `.prompty` files.
#[derive(Clone, Debug, Default)]
pub struct LoadOptions {
    /// Additional directories that `${file:...}` references may read from.
    /// The prompt file's directory is always allowed.
    pub allowed_file_roots: Vec<PathBuf>,
    /// Additional origins (e.g. `https://my-proxy.contoso.com`,
    /// `https://*.contoso.com`, or `*`) trusted to receive ambient credentials
    /// (spec §2.5.1). Built-in provider origins and the comma-separated
    /// `PROMPTY_TRUSTED_ENDPOINTS` env var are always included.
    pub trusted_endpoints: Vec<String>,
}

/// Load a `.prompty` file and return a typed `Prompty`.
///
/// Per the spec, the runtime MUST NOT auto-load `.env` files.
/// Environment variable loading is the application's responsibility.
///
/// # Errors
///
/// Returns `LoadError` if the file cannot be read, the frontmatter is
/// malformed, or `${env:VAR}` / `${file:path}` references cannot be resolved.
pub fn load(path: impl AsRef<Path>) -> Result<Agent, LoadError> {
    load_with_options(path, LoadOptions::default())
}

/// Load a `.prompty` file with explicit load options.
///
/// By default, `${file:...}` references are limited to the prompt file's
/// directory tree. Use `LoadOptions::allowed_file_roots` to opt into
/// additional directories.
pub fn load_with_options(path: impl AsRef<Path>, options: LoadOptions) -> Result<Agent, LoadError> {
    let resolved = path
        .as_ref()
        .canonicalize()
        .map_err(|e| LoadError::FileNotFound(path.as_ref().to_path_buf(), e.to_string()))?;

    let span = crate::tracing::Tracer::start("load");
    span.emit("signature", &serde_json::json!("prompty.load"));
    span.emit(
        "inputs",
        &serde_json::json!({ "path": resolved.display().to_string() }),
    );

    let raw = std::fs::read_to_string(&resolved)
        .map_err(|e| LoadError::FileNotFound(resolved.clone(), e.to_string()))?;

    // Normalize line endings (Windows \r\n → \n)
    let raw = raw.replace("\r\n", "\n");

    match build_agent(&raw, &resolved, &options) {
        Ok(agent) => {
            span.emit("result", &serde_json::json!({ "name": agent.name }));
            span.end();
            Ok(agent)
        }
        Err(e) => {
            span.emit("error", &serde_json::json!(e.to_string()));
            span.end();
            Err(e)
        }
    }
}

/// Asynchronously load a `.prompty` file and return a typed `Prompty`.
///
/// Uses `tokio::fs` for non-blocking file I/O, avoiding blocking the async
/// runtime's thread pool. Equivalent to `load()` but suitable for async contexts.
///
/// # Errors
///
/// Returns `LoadError` if the file cannot be read, the frontmatter is
/// malformed, or `${env:VAR}` / `${file:path}` references cannot be resolved.
pub async fn load_async(path: impl AsRef<Path>) -> Result<Agent, LoadError> {
    load_async_with_options(path, LoadOptions::default()).await
}

/// Asynchronously load a `.prompty` file with explicit load options.
pub async fn load_async_with_options(
    path: impl AsRef<Path>,
    options: LoadOptions,
) -> Result<Agent, LoadError> {
    let path_buf = path.as_ref().to_path_buf();
    let resolved = tokio::fs::canonicalize(&path_buf)
        .await
        .map_err(|e| LoadError::FileNotFound(path_buf.clone(), e.to_string()))?;

    let span = crate::tracing::Tracer::start("load");
    span.emit("signature", &serde_json::json!("prompty.load"));
    span.emit(
        "inputs",
        &serde_json::json!({ "path": resolved.display().to_string() }),
    );

    let raw = tokio::fs::read_to_string(&resolved)
        .await
        .map_err(|e| LoadError::FileNotFound(resolved.clone(), e.to_string()))?;

    // Normalize line endings (Windows \r\n → \n)
    let raw = raw.replace("\r\n", "\n");

    // build_agent may do blocking FS for ${file:} resolution — offload to blocking pool
    let resolved_clone = resolved.clone();
    let result = tokio::task::spawn_blocking(move || build_agent(&raw, &resolved_clone, &options))
        .await
        .map_err(|e| LoadError::Other(format!("spawn_blocking panicked: {e}")))?;

    match result {
        Ok(agent) => {
            span.emit("result", &serde_json::json!({ "name": agent.name }));
            span.end();
            Ok(agent)
        }
        Err(e) => {
            span.emit("error", &serde_json::json!(e.to_string()));
            span.end();
            Err(e)
        }
    }
}

/// Load from raw `.prompty` content with an explicit base path for
/// `${file:...}` resolution.
///
/// Useful when the `.prompty` content comes from a string rather than a file.
pub fn load_from_string(raw: &str, base_path: impl AsRef<Path>) -> Result<Agent, LoadError> {
    load_from_string_with_options(raw, base_path, LoadOptions::default())
}

/// Load from raw `.prompty` content with explicit load options.
pub fn load_from_string_with_options(
    raw: &str,
    base_path: impl AsRef<Path>,
    options: LoadOptions,
) -> Result<Agent, LoadError> {
    build_agent(raw, base_path.as_ref(), &options)
}

// ---------------------------------------------------------------------------
// Internal pipeline
// ---------------------------------------------------------------------------

fn build_agent(raw: &str, file_path: &Path, options: &LoadOptions) -> Result<Agent, LoadError> {
    // 1. Split frontmatter + body
    let (mut data, body) = frontmatter::split(raw)?;

    // 2. If there's a body (instructions), merge it in
    //    Trim trailing newlines (editors add them) but preserve leading/internal whitespace
    let body = body.trim_end_matches('\n').trim_end_matches('\r');
    if !body.is_empty() {
        data.insert(
            "instructions".to_string(),
            serde_json::Value::String(body.to_string()),
        );
    }

    // 3. Inject kind = "prompt" — .prompty files are always PromptAgents
    data.insert(
        "kind".to_string(),
        serde_json::Value::String("prompt".to_string()),
    );

    // 4. Build LoadContext with ${env:} / ${file:} resolution as pre_process
    let agent_dir = file_path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let ctx = make_load_context(agent_dir.clone(), options.allowed_file_roots.clone());

    // 5. Endpoint trust (spec §2.5.1) runs on the RAW connection, before references resolve.
    //    File-backed model/connection content is inlined into `data` so the trust
    //    check and the load use the same content (each file is read once).
    let connection = inline_raw_connection(&mut data, &agent_dir, &options.allowed_file_roots)?;
    endpoint_trust::check_connection_trust(connection.as_ref(), &options.trusted_endpoints)?;

    // 6. Resolve references on the top-level data before loading
    //    (pre_process handles nested dicts as the model recurses)
    let mut value = serde_json::Value::Object(data);
    resolve::resolve_references(&mut value, &agent_dir, &options.allowed_file_roots)?;

    // 7. Validate before loading. In Typra 0.6.2 the generated
    //    `load_from_value` panics on validation failure (missing required
    //    fields, malformed collections). Surface those as a recoverable
    //    `LoadError` by validating first — this keeps negative-path callers
    //    (e.g. a bare-string `template`) on the `Result` seam instead of
    //    unwinding.
    //
    //    A bare-string (or otherwise non-object) `template` is reported as a
    //    distinct `InvalidTemplate` so conformance can classify it separately
    //    from generic frontmatter shape errors.
    if let Some(template) = value.get("template") {
        if !template.is_object() && !template.is_null() {
            return Err(LoadError::InvalidTemplate(format!(
                "template must be an object, got {template}"
            )));
        }
    }
    if let Err(message) = Agent::validate_input_at(&value, "") {
        return Err(LoadError::InvalidFrontmatter(message));
    }

    // 8. Load via emitter-generated typed constructor with context
    let agent = Agent::load_from_value(&value, &ctx);

    // 9. Store source path in metadata for relative reference resolution
    let mut result = agent;
    let meta = ensure_metadata_object(&mut result);
    meta.insert(
        "__source_path".to_string(),
        serde_json::Value::String(file_path.to_string_lossy().to_string()),
    );

    Ok(result)
}

/// Inline whole-value `${file:...}` references at `model` and `model.connection`,
/// returning the unresolved connection for the endpoint trust check.
fn inline_raw_connection(
    data: &mut serde_json::Map<String, serde_json::Value>,
    agent_dir: &Path,
    allowed_file_roots: &[PathBuf],
) -> Result<Option<serde_json::Value>, LoadError> {
    let Some(model) = data.get_mut("model") else {
        return Ok(None);
    };
    resolve::inline_file_ref(model, "model", agent_dir, allowed_file_roots)?;
    let Some(connection) = model.as_object_mut().and_then(|m| m.get_mut("connection")) else {
        return Ok(None);
    };
    resolve::inline_file_ref(connection, "connection", agent_dir, allowed_file_roots)?;
    Ok(Some(connection.clone()))
}

/// Build a `LoadContext` with `pre_process` wired to resolve `${env:}` / `${file:}`.
fn make_load_context(agent_dir: PathBuf, allowed_file_roots: Vec<PathBuf>) -> LoadContext {
    LoadContext {
        pre_process: Some(Box::new(move |mut value| {
            // Walk all string values in this dict and resolve ${protocol:value} refs
            if let Some(obj) = value.as_object_mut() {
                for val in obj.values_mut() {
                    if let Some(s) = val.as_str() {
                        if let Some(resolved) =
                            resolve::resolve_single_ref(s, &agent_dir, &allowed_file_roots)
                        {
                            *val = resolved;
                        }
                    }
                }
            }
            value
        })),
        post_process: None,
    }
}

/// Ensure `metadata` is an object; create one if it's null or not already an object.
fn ensure_metadata_object(agent: &mut Agent) -> &mut serde_json::Map<String, serde_json::Value> {
    if !agent.metadata.is_object() {
        agent.metadata = serde_json::Value::Object(serde_json::Map::new());
    }
    // Safety: we just ensured it's an object above
    agent.metadata.as_object_mut().unwrap()
}
