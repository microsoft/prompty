//! Explicit model selection (spec §7.0).
//!
//! Model selection is explicit and required: no provider substitutes a
//! hard-coded default model, and no environment variable or connection default
//! supplies a missing id. [`select_model_id`] is the single pure selector shared
//! by every provider crate (OpenAI, Foundry / Azure OpenAI, Anthropic). It never
//! performs I/O; executors call it at the start of each call, before any client,
//! authentication, or URL setup.

use crate::model::Agent;
use crate::model_access::{model_id, model_provider};

/// Provider assumed when `agent.model.provider` is absent (matches the pipeline's
/// executor resolution default).
const DEFAULT_PROVIDER: &str = "openai";

/// Vector-facing kind for a missing `model.id`.
pub const MODEL_ID_REQUIRED: &str = "model_id_required";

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

/// Select the model id for a call without side effects (spec §7.0).
///
/// A non-blank `model.id` is returned verbatim (untrimmed). A missing or blank id
/// fails with [`ModelIdRequiredError`] for every provider and apiType, including
/// embeddings. Executors call this before any client, authentication, or URL
/// setup so a missing id surfaces before a connection error.
pub fn select_model_id(agent: &Agent, api_type: &str) -> Result<String, ModelIdRequiredError> {
    let id = model_id(&agent.model);
    if !id.trim().is_empty() {
        return Ok(id);
    }
    Err(ModelIdRequiredError {
        provider: model_provider(&agent.model).unwrap_or_else(|| DEFAULT_PROVIDER.to_string()),
        api_type: api_type.to_string(),
    })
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
    fn explicit_id_is_verbatim() {
        let id = select_model_id(
            &agent(json!({"id": " my-dep ", "provider": "foundry"})),
            "chat",
        )
        .unwrap();
        assert_eq!(id, " my-dep ");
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
    fn openai_embedding_requires_id() {
        let err = select_model_id(&agent(json!({"provider": "openai"})), "embedding").unwrap_err();
        assert_eq!(err.kind(), "model_id_required");
        assert_eq!(err.provider, "openai");
        assert_eq!(err.api_type, "embedding");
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
