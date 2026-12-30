"""Explicit model selection (spec §7.0).

``model.id`` is required for every provider and apiType, including embeddings.
"""

from __future__ import annotations

from ..model import Agent

__all__ = [
    "MODEL_ID_REQUIRED",
    "ModelIdRequiredError",
    "select_model_id",
]

MODEL_ID_REQUIRED = "model_id_required"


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


def select_model_id(agent: Agent, api_type: str) -> str:
    """Return the model id for a call, or raise :class:`ModelIdRequiredError`."""
    model_id = agent.model.id if agent.model is not None else None
    if model_id is not None and model_id.strip():
        return model_id
    provider = (agent.model.provider if agent.model is not None else None) or ""
    raise ModelIdRequiredError(provider, api_type)
