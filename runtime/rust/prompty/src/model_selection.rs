//! Explicit model selection (spec §7.0).
//!
//! Model selection is explicit and required: no provider substitutes a
//! hard-coded default model, and no environment variable or connection default
//! supplies a missing id. [`select_model_id`] is the single pure selector shared
//! by every provider crate (OpenAI, Foundry / Azure OpenAI, Anthropic). It never
//! performs I/O; executors call [`resolve_model_id`] at the start of each call,
//! which runs the selector and emits any deprecation warning it reports.

use crate::model::Agent;
use crate::model_access::{model_id, model_provider};

/// Provider assumed when `agent.model.provider` is absent (matches the pipeline's
/// executor resolution default).
const DEFAULT_PROVIDER: &str = "openai";

/// Vector-facing kind for a missing `model.id`.
pub const MODEL_ID_REQUIRED: &str = "model_id_required";

/// Warning code for the deprecated OpenAI embedding fallback (removed in 2.3.0).
pub const MODEL_ID_MISSING_EMBEDDING_DEFAULT: &str = "model_id_missing_embedding_default";

/// Deprecated embedding model used when an OpenAI embedding call omits `model.id`.
const DEPRECATED_EMBEDDING_MODEL: &str = "text-embedding-ada-002";

/// A missing `model.id` for a provider / apiType that requires one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelIdRequiredError {
    /// The provider the call was made against (e.g. `openai`, `foundry`, `anthropic`).
    pub provider: String,
    /// The apiType the caller requested (e.g. `chat`, `agent`, `embedding`).
    pub api_type: String,
}

impl ModelIdRequiredError {
    /// The vector-facing error kind (`model_id_required`).
    pub fn kind(&self) -> &'static str {
        MODEL_ID_REQUIRED
    }
}

impl std::fmt::Display for ModelIdRequiredError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "model.id is required for provider '{}' apiType '{}'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name).",
            self.provider, self.api_type
        )
    }
}

impl std::error::Error for ModelIdRequiredError {}

/// The outcome of [`select_model_id`]: the id to send and an optional warning code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSelection {
    /// The model id (or deployment name) sent to the provider verbatim.
    pub id: String,
    /// A deprecation warning code (e.g. [`MODEL_ID_MISSING_EMBEDDING_DEFAULT`]).
    pub warning: Option<&'static str>,
}

/// Select the model id for a call without side effects (spec §7.0).
///
/// - A non-blank `model.id` is returned verbatim (untrimmed) with no warning.
/// - An OpenAI `embedding` call with a missing id falls back to
///   `text-embedding-ada-002` with the `model_id_missing_embedding_default` warning.
/// - Anything else fails with [`ModelIdRequiredError`].
pub fn select_model_id(
    agent: &Agent,
    api_type: &str,
) -> Result<ModelSelection, ModelIdRequiredError> {
    let id = model_id(&agent.model);
    if !id.trim().is_empty() {
        return Ok(ModelSelection { id, warning: None });
    }
    let provider = model_provider(&agent.model).unwrap_or_else(|| DEFAULT_PROVIDER.to_string());
    if api_type == "embedding" && provider == "openai" {
        return Ok(ModelSelection {
            id: DEPRECATED_EMBEDDING_MODEL.to_string(),
            warning: Some(MODEL_ID_MISSING_EMBEDDING_DEFAULT),
        });
    }
    Err(ModelIdRequiredError {
        provider,
        api_type: api_type.to_string(),
    })
}

/// Run [`select_model_id`] for a live call and emit any warning it reports.
///
/// Executors call this before any client, authentication, or URL setup so a
/// missing id surfaces as [`ModelIdRequiredError`] rather than a connection error.
pub fn resolve_model_id(agent: &Agent, api_type: &str) -> Result<String, ModelIdRequiredError> {
    let selection = select_model_id(agent, api_type)?;
    if let Some(code) = selection.warning {
        emit_model_selection_warning(code, &selection.id);
    }
    Ok(selection.id)
}

/// Format the caller-visible text for a model selection warning code.
pub fn model_selection_warning_message(code: &str, model: &str) -> String {
    format!(
        "[prompty] warning {code}: model.id is not set for an OpenAI embedding call; falling back to '{model}'. \
This fallback is deprecated and becomes an error (model_id_required) in 2.3.0. Set model.id in the .prompty frontmatter."
    )
}

fn emit_model_selection_warning(code: &str, model: &str) {
    eprintln!("{}", model_selection_warning_message(code, model));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::context::LoadContext;
    use serde_json::json;

    fn agent(model: serde_json::Value) -> Agent {
        Agent::load_from_value(
            &json!({"name": "t", "kind": "prompt", "model": model, "instructions": "x"}),
            &LoadContext::default(),
        )
    }

    #[test]
    fn explicit_id_is_verbatim_without_warning() {
        let selection = select_model_id(
            &agent(json!({"id": " my-dep ", "provider": "foundry"})),
            "chat",
        )
        .unwrap();
        assert_eq!(selection.id, " my-dep ");
        assert_eq!(selection.warning, None);
    }

    #[test]
    fn whitespace_id_is_missing() {
        let err = select_model_id(&agent(json!({"id": "   ", "provider": "openai"})), "agent")
            .unwrap_err();
        assert_eq!(err.provider, "openai");
        assert_eq!(err.api_type, "agent");
        assert_eq!(err.kind(), "model_id_required");
    }

    #[test]
    fn openai_embedding_falls_back_with_warning() {
        let selection =
            select_model_id(&agent(json!({"provider": "openai"})), "embedding").unwrap();
        assert_eq!(selection.id, "text-embedding-ada-002");
        assert_eq!(selection.warning, Some(MODEL_ID_MISSING_EMBEDDING_DEFAULT));
        let message = model_selection_warning_message(selection.warning.unwrap(), &selection.id);
        assert!(message.contains(MODEL_ID_MISSING_EMBEDDING_DEFAULT));
        assert!(message.contains("2.3.0"));
        assert!(message.contains("Set model.id"));
    }

    #[test]
    fn foundry_embedding_requires_id() {
        let err = select_model_id(&agent(json!({"provider": "foundry"})), "embedding").unwrap_err();
        assert_eq!(
            err.to_string(),
            "model.id is required for provider 'foundry' apiType 'embedding'. Set model.id in the .prompty frontmatter (for Azure OpenAI / Foundry, set it to the deployment name)."
        );
    }
}
