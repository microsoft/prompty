"""Foundry executor — calls Azure OpenAI APIs (chat, embedding, image).

Uses ``AzureOpenAI`` from the ``openai`` package. Supports three connection modes:

- ``kind: key`` with ``apiKey`` — direct API key authentication.
- ``kind: reference`` with ``name`` — looks up a pre-registered client via
  :func:`prompty.register_connection`.
- ``kind: foundry`` — Entra ID (DefaultAzureCredential) authentication via
  ``azure-identity``. No API key required; uses token-based auth with scope
  ``https://cognitiveservices.azure.com/.default``.

Registered as ``foundry`` in ``prompty.executors``.
"""

from __future__ import annotations

from typing import Any
from urllib.parse import urlsplit, urlunsplit

from ..._version import VERSION
from ...core.connections import get_connection
from ...core.model_selection import select_model_id
from ...model import (
    Agent,
    ApiKeyConnection,
    FoundryConnection,
    ReferenceConnection,
)
from ...tracing.tracer import Tracer, trace
from ..openai.executor import _BaseExecutor

__all__ = ["FoundryExecutor"]

_FOUNDRY_TOKEN_SCOPE = "https://ai.azure.com/.default"
_FOUNDRY_SERVICES_HOST_SUFFIX = ".services.ai.azure.com"
_AZURE_OPENAI_HOST_SUFFIX = ".openai.azure.com"


def _to_openai_base_url(endpoint: str) -> str:
    """Convert a Foundry project endpoint to an OpenAI/v1 base URL."""
    parts = urlsplit(endpoint)
    hostname = parts.hostname or ""
    if hostname.endswith(_FOUNDRY_SERVICES_HOST_SUFFIX):
        hostname = f"{hostname[: -len(_FOUNDRY_SERVICES_HOST_SUFFIX)]}{_AZURE_OPENAI_HOST_SUFFIX}"

    netloc = hostname
    if parts.port is not None:
        netloc = f"{netloc}:{parts.port}"

    return urlunsplit((parts.scheme, netloc, "/openai/v1", "", ""))


class FoundryExecutor(_BaseExecutor):
    """Executor for Azure OpenAI via the Foundry provider.

    Registered as ``foundry`` in ``prompty.executors``.

    Connection handling:

    - ``kind: key`` + ``apiKey`` → builds ``AzureOpenAI`` with the API key.
    - ``kind: key`` without ``apiKey`` → raises ``ValueError``.
    - ``kind: reference`` → looks up a pre-registered client by name.
    - ``kind: foundry`` → Entra ID auth via ``DefaultAzureCredential``.
    """

    _trace_prefix = "AzureOpenAI"

    @trace
    def execute(self, agent: Agent, data: Any) -> Any:
        api_type = agent.model.api_type or "chat"
        select_model_id(agent, api_type)
        client = self._resolve_client(agent)

        if api_type == "chat":
            return self._execute_chat(client, agent, data)
        elif api_type == "embedding":
            return self._execute_embedding(client, agent, data)
        elif api_type == "image":
            return self._execute_image(client, agent, data)
        elif api_type == "responses":
            return self._execute_responses(client, agent, data)
        else:
            raise ValueError(f"Unsupported apiType: {api_type}")

    @trace
    async def execute_async(self, agent: Agent, data: Any) -> Any:
        api_type = agent.model.api_type or "chat"
        select_model_id(agent, api_type)
        client = self._resolve_client_async(agent)

        if api_type == "chat":
            return await self._execute_chat_async(client, agent, data)
        elif api_type == "embedding":
            return await self._execute_embedding_async(client, agent, data)
        elif api_type == "image":
            return await self._execute_image_async(client, agent, data)
        elif api_type == "responses":
            return await self._execute_responses_async(client, agent, data)
        else:
            raise ValueError(f"Unsupported apiType: {api_type}")

    def _resolve_client(self, agent: Agent) -> Any:
        """Resolve the sync Azure OpenAI client from connection config."""
        conn = agent.model.connection

        if isinstance(conn, ReferenceConnection):
            return get_connection(conn.name)

        if isinstance(conn, FoundryConnection):
            return self._build_client_from_entra(conn, agent)

        if isinstance(conn, ApiKeyConnection):
            return self._build_client_from_key(conn)

        raise ValueError(
            f"Foundry executor requires connection kind 'key', 'reference', or 'foundry', got: {type(conn).__name__}"
        )

    def _resolve_client_async(self, agent: Agent) -> Any:
        """Resolve the async Azure OpenAI client from connection config."""
        conn = agent.model.connection

        if isinstance(conn, ReferenceConnection):
            return get_connection(conn.name)

        if isinstance(conn, FoundryConnection):
            return self._build_async_client_from_entra(conn, agent)

        if isinstance(conn, ApiKeyConnection):
            return self._build_async_client_from_key(conn)

        raise ValueError(
            f"Foundry executor requires connection kind 'key', 'reference', or 'foundry', got: {type(conn).__name__}"
        )

    def _build_client_from_key(self, conn: ApiKeyConnection) -> Any:
        """Build a sync AzureOpenAI client from an ApiKeyConnection."""
        from openai import AzureOpenAI

        if not conn.api_key:
            raise ValueError(
                "Foundry connection has kind 'key' but no apiKey. "
                "Either provide an apiKey (e.g., apiKey: ${env:AZURE_OPENAI_API_KEY}), "
                "or use kind 'reference' with a registered client:\n"
                "  connection:\n"
                "    kind: reference\n"
                "    name: my-foundry\n"
                "Then call: prompty.register_connection('my-foundry', client=AzureOpenAI(...))"
            )

        kwargs: dict[str, Any] = {"api_key": conn.api_key, "api_version": "2024-12-01-preview"}
        if conn.endpoint:
            kwargs["azure_endpoint"] = conn.endpoint

        with Tracer.start("AzureOpenAI") as t:
            t("type", "LLM")
            t("signature", "AzureOpenAI.ctor")
            client = AzureOpenAI(
                default_headers={
                    "User-Agent": f"prompty/{VERSION}",
                    "x-ms-useragent": f"prompty/{VERSION}",
                },
                **kwargs,
            )
        return client

    def _build_async_client_from_key(self, conn: ApiKeyConnection) -> Any:
        """Build an async AsyncAzureOpenAI client from an ApiKeyConnection."""
        from openai import AsyncAzureOpenAI

        if not conn.api_key:
            raise ValueError(
                "Foundry connection has kind 'key' but no apiKey. "
                "Either provide an apiKey (e.g., apiKey: ${env:AZURE_OPENAI_API_KEY}), "
                "or use kind 'reference' with a registered client:\n"
                "  connection:\n"
                "    kind: reference\n"
                "    name: my-foundry\n"
                "Then call: prompty.register_connection('my-foundry', client=AsyncAzureOpenAI(...))"
            )

        kwargs: dict[str, Any] = {"api_key": conn.api_key, "api_version": "2024-12-01-preview"}
        if conn.endpoint:
            kwargs["azure_endpoint"] = conn.endpoint

        with Tracer.start("AsyncAzureOpenAI") as t:
            t("type", "LLM")
            t("signature", "AsyncAzureOpenAI.ctor")
            client = AsyncAzureOpenAI(
                default_headers={
                    "User-Agent": f"prompty/{VERSION}",
                    "x-ms-useragent": f"prompty/{VERSION}",
                },
                **kwargs,
            )
        return client

    def _build_client_from_entra(self, conn: FoundryConnection, agent: Agent) -> Any:
        """Build a sync AzureOpenAI client using Entra ID (DefaultAzureCredential)."""
        from azure.identity import DefaultAzureCredential, get_bearer_token_provider
        from openai import OpenAI

        credential = DefaultAzureCredential()
        token_provider = get_bearer_token_provider(credential, _FOUNDRY_TOKEN_SCOPE)

        kwargs: dict[str, Any] = {
            "api_key": token_provider,
        }
        if conn.endpoint:
            kwargs["base_url"] = _to_openai_base_url(conn.endpoint)

        with Tracer.start("OpenAI(FoundryEntraID)") as t:
            t("type", "LLM")
            t("signature", "OpenAI.ctor(FoundryEntraID)")
            client = OpenAI(
                default_headers={
                    "User-Agent": f"prompty/{VERSION}",
                    "x-ms-useragent": f"prompty/{VERSION}",
                },
                **kwargs,
            )
        return client

    def _build_async_client_from_entra(self, conn: FoundryConnection, agent: Agent) -> Any:
        """Build an async AsyncAzureOpenAI client using Entra ID (DefaultAzureCredential)."""
        from azure.identity.aio import DefaultAzureCredential, get_bearer_token_provider
        from openai import AsyncOpenAI

        credential = DefaultAzureCredential()
        token_provider = get_bearer_token_provider(credential, _FOUNDRY_TOKEN_SCOPE)

        kwargs: dict[str, Any] = {
            "api_key": token_provider,
        }
        if conn.endpoint:
            kwargs["base_url"] = _to_openai_base_url(conn.endpoint)

        with Tracer.start("AsyncOpenAI(FoundryEntraID)") as t:
            t("type", "LLM")
            t("signature", "AsyncOpenAI.ctor(FoundryEntraID)")
            client = AsyncOpenAI(
                default_headers={
                    "User-Agent": f"prompty/{VERSION}",
                    "x-ms-useragent": f"prompty/{VERSION}",
                },
                **kwargs,
            )
        return client
