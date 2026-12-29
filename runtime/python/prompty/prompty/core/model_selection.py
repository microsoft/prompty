"""Explicit model selection (spec §7.0).

``model.id`` is required for every provider and apiType. The only exception is
a deprecated, one-release fallback for OpenAI embeddings.
"""

from __future__ import annotations

import warnings

from ..model import Agent

__all__ = [
    "DEPRECATED_EMBEDDING_MODEL",
    "MODEL_ID_MISSING_EMBEDDING_DEFAULT",
    "MODEL_ID_REQUIRED",
    "ModelIdRequiredError",
    "resolve_model_id",
    "select_model_id",
]

MODEL_ID_REQUIRED = "model_id_required"
MODEL_ID_MISSING_EMBEDDING_DEFAULT = "model_id_missing_embedding_default"
DEPRECATED_EMBEDDING_MODEL = "text-embedding-ada-002"


class ModelIdRequiredError(ValueError):
    """Raised when a call is made without an explicit ``model.id``."""

    kind = MODEL_ID_REQUIRED

    def __init__(self, provider: str, api_type: str) -> None:
        self.provider = provider
        self.api_type = api_type
        super().__init__(
            f"model.id is required for provider '{provider}' apiType '{api_type}'. "
            "Set model.id in the .prompty frontmatter "
            "(for Azure OpenAI / Foundry, set it to the deployment name)."
        )


def select_model_id(agent: Agent, api_type: str) -> tuple[str, str | None]:
    """Return ``(model_id, warning_code)`` for a call, or raise :class:`ModelIdRequiredError`.

    Pure: never emits a warning itself. ``warning_code`` is set only for the
    deprecated OpenAI embedding fallback.
    """
    model_id = agent.model.id if agent.model is not None else None
    if model_id is not None and model_id.strip():
        return model_id, None
    provider = (agent.model.provider if agent.model is not None else None) or ""
    if api_type == "embedding" and provider == "openai":
        return DEPRECATED_EMBEDDING_MODEL, MODEL_ID_MISSING_EMBEDDING_DEFAULT
    raise ModelIdRequiredError(provider, api_type)


def resolve_model_id(agent: Agent, api_type: str) -> str:
    """Select the model id and emit the native warning for the embedding fallback."""
    model_id, warning = select_model_id(agent, api_type)
    if warning is not None:
        warnings.warn(
            f"[{warning}] model.id is missing for an OpenAI embedding call; falling back to "
            f"'{DEPRECATED_EMBEDDING_MODEL}'. This fallback is deprecated and becomes an error in "
            "2.3.0. Set model.id in the .prompty frontmatter.",
            FutureWarning,
            stacklevel=3,
        )
    return model_id
