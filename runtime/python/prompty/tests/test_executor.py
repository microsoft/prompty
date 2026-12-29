"""Tests for OpenAIExecutor and FoundryExecutor.

All tests mock the OpenAI API — no real API calls are made.
"""

from __future__ import annotations

from pathlib import Path
from unittest.mock import MagicMock, patch

import pytest

from prompty.core.types import AudioPart, FilePart, ImagePart, Message, TextPart
from prompty.model import Agent
from prompty.providers.foundry.executor import FoundryExecutor
from prompty.providers.openai.executor import (
    OpenAIExecutor,
    _build_options,
    _message_to_wire,
    _output_schema_to_wire,
    _part_to_wire,
    _property_to_json_schema,
    _schema_to_wire,
    _tools_to_wire,
)

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _make_agent(**kwargs) -> Agent:
    data = {
        "name": "test",
        "model": {
            "id": "gpt-4",
            "provider": "openai",
            "apiType": "chat",
            "connection": {"kind": "key", "apiKey": "test-key"},
            "options": {"temperature": 0.7, "maxOutputTokens": 100},
        },
    }
    data.update(kwargs)
    return Agent.load(data)


def _make_foundry_agent(**kwargs) -> Agent:
    data = {
        "name": "test-foundry",
        "model": {
            "id": "gpt-4",
            "provider": "foundry",
            "apiType": "chat",
            "connection": {
                "kind": "key",
                "endpoint": "https://myendpoint.openai.azure.com",
                "apiKey": "test-key",
            },
            "options": {"temperature": 0.5},
        },
    }
    data.update(kwargs)
    return Agent.load(data)


def _make_messages() -> list[Message]:
    return [
        Message(role="system", parts=[TextPart(value="You are helpful.")]),
        Message(role="user", parts=[TextPart(value="Hello!")]),
    ]


# ---------------------------------------------------------------------------
# Wire format mapping
# ---------------------------------------------------------------------------


class TestMessageToWire:
    def test_text_message(self):
        msg = Message(role="user", parts=[TextPart(value="Hello")])
        wire = _message_to_wire(msg)
        assert wire == {"role": "user", "content": "Hello"}

    def test_multimodal_message(self):
        msg = Message(
            role="user",
            parts=[
                TextPart(value="Look at this:"),
                ImagePart(source="https://example.com/img.png"),
            ],
        )
        wire = _message_to_wire(msg)
        assert wire["role"] == "user"
        assert isinstance(wire["content"], list)
        assert wire["content"][0] == {"type": "text", "text": "Look at this:"}
        assert wire["content"][1]["type"] == "image_url"
        assert wire["content"][1]["image_url"]["url"] == "https://example.com/img.png"

    def test_image_with_detail(self):
        part = ImagePart(source="https://img.com/x.png", detail="high")
        wire = _part_to_wire(part)
        assert wire["image_url"]["detail"] == "high"

    def test_audio_part(self):
        part = AudioPart(source="base64data", media_type="audio/wav")
        wire = _part_to_wire(part)
        assert wire["type"] == "input_audio"
        assert wire["input_audio"]["format"] == "wav"

    def test_file_part(self):
        part = FilePart(source="https://example.com/doc.pdf")
        wire = _part_to_wire(part)
        assert wire["type"] == "file"

    def test_metadata_passthrough(self):
        msg = Message(
            role="user",
            parts=[TextPart(value="Hi")],
            metadata={"name": "Alice"},
        )
        wire = _message_to_wire(msg)
        assert wire["name"] == "Alice"


class TestBuildOptions:
    def test_basic_options(self):
        agent = _make_agent()
        opts = _build_options(agent)
        assert opts["temperature"] == 0.7
        assert opts["max_completion_tokens"] == 100
        assert "stop" not in opts

    def test_stop_sequences_only_when_present(self):
        agent = _make_agent()
        assert agent.model.options is not None
        agent.model.options.stop_sequences = ["END"]
        opts = _build_options(agent)
        assert opts["stop"] == ["END"]

    def test_no_options(self):
        agent = _make_agent()
        agent.model.options = None
        opts = _build_options(agent)
        assert opts == {}


class TestResponsesReasoningPassthrough:
    def _args(self, model_id: str, options: dict) -> dict:
        agent = Agent.load(
            {
                "name": "t",
                "model": {"id": model_id, "provider": "openai", "apiType": "responses", "options": options},
            }
        )
        return OpenAIExecutor()._build_responses_args(agent, _make_messages())

    def test_effort_is_never_stripped_for_any_model_name(self):
        args = self._args(
            "my-gpt4o-deployment",
            {"reasoningEffort": "low", "additionalProperties": {"reasoning": {"summary": "auto"}}},
        )
        assert args["reasoning"] == {"effort": "low", "summary": "auto"}
        assert "reasoning_effort" not in args


class TestModelSelection:
    def _agent(self, api_type: str, model_id: str | None = None, provider: str = "openai") -> Agent:
        model: dict = {"provider": provider, "apiType": api_type}
        if model_id is not None:
            model["id"] = model_id
        return Agent.load({"name": "t", "model": model})

    def test_missing_id_raises_before_client_setup(self):
        from prompty.core.model_selection import ModelIdRequiredError

        executor = OpenAIExecutor()
        with patch.object(executor, "_resolve_client") as resolve_client:
            with pytest.raises(ModelIdRequiredError, match="provider 'openai' apiType 'chat'"):
                executor.execute(self._agent("chat"), _make_messages())
        resolve_client.assert_not_called()

    def test_missing_embedding_id_raises_before_client_setup(self):
        from prompty.core.model_selection import ModelIdRequiredError

        executor = OpenAIExecutor()
        with patch.object(executor, "_resolve_client") as resolve_client:
            with pytest.raises(ModelIdRequiredError, match="provider 'openai' apiType 'embedding'"):
                executor.execute(self._agent("embedding"), "hi")
        resolve_client.assert_not_called()

    def test_explicit_embedding_id_is_sent_verbatim(self):
        args = OpenAIExecutor()._build_embedding_args(self._agent("embedding", "my-embed"), "hi")
        assert args["model"] == "my-embed"


class TestToolsToWire:
    def test_function_tool(self):
        agent = _make_agent(
            tools=[
                {
                    "name": "get_weather",
                    "kind": "function",
                    "description": "Get weather",
                    "parameters": [
                        {
                            "name": "location",
                            "kind": "string",
                            "description": "City",
                        }
                    ],
                }
            ]
        )
        tools = _tools_to_wire(agent)
        assert tools is not None
        assert len(tools) == 1
        assert tools[0]["type"] == "function"
        assert tools[0]["function"]["name"] == "get_weather"
        assert "location" in tools[0]["function"]["parameters"]["properties"]

    def test_no_tools(self):
        agent = _make_agent()
        assert _tools_to_wire(agent) is None

    def test_strict_on_function_def(self):
        """strict should appear at the function definition level, not inside parameters."""
        agent = _make_agent(
            tools=[
                {
                    "name": "strict_fn",
                    "kind": "function",
                    "strict": True,
                    "parameters": [
                        {"name": "x", "kind": "string"},
                    ],
                }
            ]
        )
        tools = _tools_to_wire(agent)
        assert tools is not None
        func = tools[0]["function"]
        assert func["strict"] is True
        # strict should NOT be inside the parameters JSON Schema
        assert "strict" not in func["parameters"]
        # additionalProperties: false should be in the parameters schema
        assert func["parameters"]["additionalProperties"] is False


class TestSchemaToWire:
    def test_converts_property_schema(self):
        agent = _make_agent(
            tools=[
                {
                    "name": "test",
                    "kind": "function",
                    "parameters": [
                        {"name": "x", "kind": "integer", "description": "A number"},
                        {
                            "name": "y",
                            "kind": "string",
                            "enumValues": ["a", "b"],
                        },
                    ],
                }
            ]
        )
        from prompty.model import FunctionTool

        tool = agent.tools[0]
        assert isinstance(tool, FunctionTool)
        result = _schema_to_wire(tool.parameters)
        assert result["properties"]["x"]["type"] == "integer"
        assert result["properties"]["y"]["enum"] == ["a", "b"]

    def test_array_of_objects(self):
        """Array items with nested object properties must produce full JSON Schema."""
        agent = _make_agent(
            tools=[
                {
                    "name": "log_encounters",
                    "kind": "function",
                    "parameters": [
                        {
                            "name": "encounters",
                            "kind": "array",
                            "description": "List of encounters",
                            "items": {
                                "kind": "object",
                                "properties": [
                                    {"name": "title", "kind": "string", "required": True},
                                    {"name": "difficulty", "kind": "integer"},
                                ],
                            },
                        },
                    ],
                }
            ]
        )
        from prompty.model import FunctionTool

        tool = agent.tools[0]
        assert isinstance(tool, FunctionTool)
        result = _schema_to_wire(tool.parameters)

        enc = result["properties"]["encounters"]
        assert enc["type"] == "array"
        assert "items" in enc
        items = enc["items"]
        assert items["type"] == "object"
        assert "title" in items["properties"]
        assert items["properties"]["title"]["type"] == "string"
        assert items["properties"]["difficulty"]["type"] == "integer"
        assert "required" in items
        assert "title" in items["required"]
        assert items["additionalProperties"] is False

    def test_nested_object(self):
        """Object properties must produce nested JSON Schema."""
        agent = _make_agent(
            tools=[
                {
                    "name": "save_idea",
                    "kind": "function",
                    "parameters": [
                        {
                            "name": "idea",
                            "kind": "object",
                            "properties": [
                                {"name": "name", "kind": "string"},
                                {"name": "description", "kind": "string"},
                            ],
                        },
                    ],
                }
            ]
        )
        from prompty.model import FunctionTool

        tool = agent.tools[0]
        assert isinstance(tool, FunctionTool)
        result = _schema_to_wire(tool.parameters)

        idea = result["properties"]["idea"]
        assert idea["type"] == "object"
        assert "name" in idea["properties"]
        assert "description" in idea["properties"]
        assert idea["additionalProperties"] is False

    def test_deeply_nested(self):
        """Verify recursion beyond two levels: array → object → array → string."""
        agent = _make_agent(
            tools=[
                {
                    "name": "deep",
                    "kind": "function",
                    "parameters": [
                        {
                            "name": "chapters",
                            "kind": "array",
                            "items": {
                                "kind": "object",
                                "properties": [
                                    {"name": "title", "kind": "string"},
                                    {
                                        "name": "tags",
                                        "kind": "array",
                                        "items": {"kind": "string"},
                                    },
                                ],
                            },
                        },
                    ],
                }
            ]
        )
        from prompty.model import FunctionTool

        tool = agent.tools[0]
        assert isinstance(tool, FunctionTool)
        result = _schema_to_wire(tool.parameters)

        chapters = result["properties"]["chapters"]
        assert chapters["type"] == "array"
        item_schema = chapters["items"]
        assert item_schema["type"] == "object"
        assert item_schema["properties"]["tags"]["type"] == "array"
        assert item_schema["properties"]["tags"]["items"]["type"] == "string"

    def test_strict_schema_uses_nullable_required_optionals_and_rejects_one_of(self):
        agent = _make_agent(
            tools=[
                {
                    "name": "strict",
                    "kind": "function",
                    "strict": True,
                    "parameters": [
                        {
                            "name": "choice",
                            "kind": "string",
                            "enumValues": ["a", "b"],
                        },
                        {"name": "extension", "kind": "extension", "nullable": True},
                    ],
                }
            ]
        )
        tools = _tools_to_wire(agent)
        assert tools is not None
        schema = tools[0]["function"]["parameters"]
        assert schema["required"] == ["choice", "extension"]
        assert schema["properties"]["choice"] == {"type": ["string", "null"], "enum": ["a", "b", None]}
        assert schema["properties"]["extension"] == {}

        invalid = _make_agent(
            outputs=[
                {
                    "name": "choice",
                    "kind": "union",
                    "oneOf": [{"kind": "string"}, {"kind": "integer"}],
                }
            ]
        )
        with pytest.raises(ValueError, match="oneOf"):
            _output_schema_to_wire(invalid)


# ---------------------------------------------------------------------------
# OpenAIExecutor
# ---------------------------------------------------------------------------


class TestOpenAIExecutor:
    def test_execute_calls_api(self):
        agent = _make_agent()
        messages = _make_messages()
        executor = OpenAIExecutor()

        mock_response = MagicMock()
        mock_response.choices = [MagicMock()]
        mock_response.choices[0].message.content = "Hi there!"

        with patch("openai.OpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.chat.completions.create.return_value = mock_response

            result = executor.execute(agent, messages)

        assert result == mock_response
        mock_client.chat.completions.create.assert_called_once()
        call_args = mock_client.chat.completions.create.call_args
        assert call_args.kwargs["model"] == "gpt-4"
        assert len(call_args.kwargs["messages"]) == 2

    def test_includes_tools_in_args(self):
        agent = _make_agent(
            tools=[
                {
                    "name": "get_weather",
                    "kind": "function",
                    "description": "Get weather",
                    "parameters": [
                        {"name": "loc", "kind": "string"},
                    ],
                }
            ]
        )
        messages = _make_messages()
        executor = OpenAIExecutor()

        with patch("openai.OpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.chat.completions.create.return_value = MagicMock()

            executor.execute(agent, messages)

        call_args = mock_client.chat.completions.create.call_args
        assert "tools" in call_args.kwargs

    def test_client_kwargs_from_connection(self):
        executor = OpenAIExecutor()
        agent = _make_agent()
        kwargs = executor._client_kwargs(agent)
        assert kwargs["api_key"] == "test-key"


# ---------------------------------------------------------------------------
# FoundryExecutor
# ---------------------------------------------------------------------------


class TestFoundryExecutor:
    def test_execute_calls_azure_api(self):
        agent = _make_foundry_agent()
        messages = _make_messages()
        executor = FoundryExecutor()

        mock_response = MagicMock()

        with patch("openai.AzureOpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.chat.completions.create.return_value = mock_response

            result = executor.execute(agent, messages)

        assert result == mock_response
        MockClient.assert_called_once()
        ctor_kwargs = MockClient.call_args.kwargs
        assert "azure_endpoint" in ctor_kwargs or "api_key" in ctor_kwargs

    def test_resolve_client_with_api_key(self):
        executor = FoundryExecutor()
        agent = _make_foundry_agent()
        with patch("openai.AzureOpenAI") as MockClient:
            executor._resolve_client(agent)
        MockClient.assert_called_once()
        kwargs = MockClient.call_args.kwargs
        assert kwargs["api_key"] == "test-key"
        assert kwargs["azure_endpoint"] == "https://myendpoint.openai.azure.com"
        assert "api_version" in kwargs

    def test_resolve_client_with_foundry_project_endpoint_uses_openai_v1_base_url(self):
        executor = FoundryExecutor()
        agent = _make_foundry_agent(
            model={
                "id": "gpt-4",
                "provider": "foundry",
                "apiType": "chat",
                "connection": {
                    "kind": "foundry",
                    "endpoint": "https://myendpoint.services.ai.azure.com/api/projects/dev-models",
                },
            }
        )
        with (
            patch("azure.identity.DefaultAzureCredential"),
            patch("azure.identity.get_bearer_token_provider", return_value=lambda: "token"),
            patch("openai.OpenAI") as MockClient,
        ):
            executor._resolve_client(agent)

        kwargs = MockClient.call_args.kwargs
        assert kwargs["base_url"] == "https://myendpoint.openai.azure.com/openai/v1"
        assert "api_key" in kwargs

    def test_resolve_client_no_api_key_raises(self):
        executor = FoundryExecutor()
        agent = _make_foundry_agent(
            model={
                "id": "gpt-4",
                "provider": "foundry",
                "apiType": "chat",
                "connection": {
                    "kind": "key",
                    "endpoint": "https://myendpoint.openai.azure.com",
                    # No apiKey
                },
            }
        )
        with pytest.raises(ValueError, match="no apiKey"):
            executor._resolve_client(agent)

    def test_resolve_client_reference_connection(self):
        from prompty.core.connections import clear_connections, register_connection

        executor = FoundryExecutor()
        agent = Agent.load(
            {
                "name": "test-ref",
                "model": {
                    "id": "gpt-4",
                    "provider": "foundry",
                    "connection": {"kind": "reference", "name": "my-foundry"},
                },
            }
        )
        mock_client = MagicMock()
        register_connection("my-foundry", client=mock_client)
        try:
            client = executor._resolve_client(agent)
            assert client is mock_client
        finally:
            clear_connections()


# ---------------------------------------------------------------------------
# Structured Output (outputs → response_format)
# ---------------------------------------------------------------------------


class TestPropertyToJsonSchema:
    def test_string_property(self):
        from prompty.model import Property

        prop = Property.load({"name": "answer", "kind": "string", "description": "The answer"})
        result = _property_to_json_schema(prop)
        assert result == {"type": "string", "description": "The answer"}

    def test_integer_property(self):
        from prompty.model import Property

        prop = Property.load({"name": "count", "kind": "integer"})
        result = _property_to_json_schema(prop)
        assert result == {"type": "integer"}

    def test_float_to_number(self):
        from prompty.model import Property

        prop = Property.load({"name": "score", "kind": "float"})
        result = _property_to_json_schema(prop)
        assert result["type"] == "number"

    def test_enum_values(self):
        from prompty.model import Property

        prop = Property.load({"name": "status", "kind": "string", "enumValues": ["ok", "error"]})
        result = _property_to_json_schema(prop)
        assert result["enum"] == ["ok", "error"]

    def test_array_with_items(self):
        from prompty.model import Property

        prop = Property.load(
            {
                "name": "tags",
                "kind": "array",
                "items": {"name": "tag", "kind": "string"},
            }
        )
        result = _property_to_json_schema(prop)
        assert result["type"] == "array"
        assert result["items"] == {"type": "string"}

    def test_object_with_properties(self):
        from prompty.model import Property

        prop = Property.load(
            {
                "name": "person",
                "kind": "object",
                "properties": [
                    {"name": "name", "kind": "string"},
                    {"name": "age", "kind": "integer", "required": True},
                ],
            }
        )
        result = _property_to_json_schema(prop)
        assert result["type"] == "object"
        assert "name" in result["properties"]
        assert "age" in result["properties"]
        assert result["properties"]["age"]["type"] == "integer"
        assert result["required"] == ["age"]
        assert result["additionalProperties"] is False

    @pytest.mark.parametrize(
        "union",
        [
            {"kind": "union"},
            {
                "kind": "union",
                "oneOf": [{"kind": "string"}],
                "anyOf": [{"kind": "integer"}],
            },
        ],
    )
    def test_invalid_union_is_rejected(self, union):
        from prompty.model import Property

        with pytest.raises(ValueError, match="exactly one non-empty composition"):
            _property_to_json_schema(Property.load({"name": "choice", **union}))


class TestOutputSchemaToWire:
    def test_simple_schema(self):
        agent = _make_agent(
            outputs=[
                {"name": "answer", "kind": "string", "description": "The answer"},
                {"name": "confidence", "kind": "float", "required": True},
            ]
        )
        result = _output_schema_to_wire(agent)
        assert result is not None
        assert result["type"] == "json_schema"
        assert result["json_schema"]["name"] == "structured_output"
        assert result["json_schema"]["strict"] is True
        schema = result["json_schema"]["schema"]
        assert schema["type"] == "object"
        assert "answer" in schema["properties"]
        assert schema["properties"]["answer"]["type"] == ["string", "null"]
        assert schema["properties"]["answer"]["description"] == "The answer"
        assert schema["properties"]["confidence"]["type"] == "number"
        assert schema["required"] == ["answer", "confidence"]
        assert schema["additionalProperties"] is False

    def test_no_output_schema(self):
        agent = _make_agent()
        result = _output_schema_to_wire(agent)
        assert result is None

    def test_nested_object(self):
        agent = _make_agent(
            outputs=[
                {
                    "name": "person",
                    "kind": "object",
                    "properties": [
                        {"name": "name", "kind": "string"},
                        {"name": "age", "kind": "integer"},
                    ],
                }
            ]
        )
        result = _output_schema_to_wire(agent)
        assert result is not None
        schema = result["json_schema"]["schema"]
        person = schema["properties"]["person"]
        assert person["type"] == ["object", "null"]
        assert "name" in person["properties"]
        assert person["additionalProperties"] is False

    def test_array_property(self):
        agent = _make_agent(
            outputs=[
                {
                    "name": "items",
                    "kind": "array",
                    "items": {"name": "item", "kind": "string"},
                }
            ]
        )
        result = _output_schema_to_wire(agent)
        assert result is not None
        schema = result["json_schema"]["schema"]
        items_prop = schema["properties"]["items"]
        assert items_prop["type"] == ["array", "null"]
        assert items_prop["items"]["type"] == "string"

    def test_name_is_fixed(self):
        """Schema name is always 'structured_output' regardless of agent name."""
        agent = _make_agent(
            name="My Cool Agent",
            outputs=[
                {"name": "x", "kind": "string"},
            ],
        )
        result = _output_schema_to_wire(agent)
        assert result is not None
        assert result["json_schema"]["name"] == "structured_output"


class TestBuildArgsResponseFormat:
    def test_response_format_included(self):
        agent = _make_agent(
            outputs=[
                {"name": "answer", "kind": "string"},
            ]
        )
        executor = OpenAIExecutor()
        args = executor._build_chat_args(agent, _make_messages())
        assert "response_format" in args
        assert args["response_format"]["type"] == "json_schema"

    def test_no_response_format_without_schema(self):
        agent = _make_agent()
        executor = OpenAIExecutor()
        args = executor._build_chat_args(agent, _make_messages())
        assert "response_format" not in args

    def test_foundry_response_format_included(self):
        agent = _make_foundry_agent(
            outputs=[
                {"name": "result", "kind": "string"},
            ]
        )
        executor = FoundryExecutor()
        args = executor._build_chat_args(agent, _make_messages())
        assert "response_format" in args


# ---------------------------------------------------------------------------
# API Type Dispatch (Embedding + Image)
# ---------------------------------------------------------------------------


def _make_embedding_agent(**kwargs) -> Agent:
    data = {
        "name": "test-embed",
        "model": {
            "id": "text-embedding-ada-002",
            "provider": "openai",
            "apiType": "embedding",
            "connection": {"kind": "key", "apiKey": "test-key"},
        },
    }
    data.update(kwargs)
    return Agent.load(data)


def _make_image_agent(**kwargs) -> Agent:
    data = {
        "name": "test-image",
        "model": {
            "id": "dall-e-3",
            "provider": "openai",
            "apiType": "image",
            "connection": {"kind": "key", "apiKey": "test-key"},
        },
    }
    data.update(kwargs)
    return Agent.load(data)


class TestEmbeddingDispatch:
    def test_calls_embeddings_create(self):
        agent = _make_embedding_agent()
        executor = OpenAIExecutor()

        mock_response = MagicMock()

        with patch("openai.OpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.embeddings.create.return_value = mock_response

            result = executor.execute(agent, "hello world")

        assert result == mock_response
        mock_client.embeddings.create.assert_called_once()
        call_args = mock_client.embeddings.create.call_args
        assert call_args.kwargs["input"] == "hello world"
        assert call_args.kwargs["model"] == "text-embedding-ada-002"

    def test_list_input_passthrough(self):
        agent = _make_embedding_agent()
        executor = OpenAIExecutor()

        with patch("openai.OpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.embeddings.create.return_value = MagicMock()

            executor.execute(agent, ["hello", "world"])

        call_args = mock_client.embeddings.create.call_args
        assert call_args.kwargs["input"] == ["hello", "world"]

    def test_foundry_embedding(self):
        agent = _make_embedding_agent(
            model={
                "id": "text-embedding-ada-002",
                "provider": "foundry",
                "apiType": "embedding",
                "connection": {
                    "kind": "key",
                    "endpoint": "https://myendpoint.openai.azure.com",
                    "apiKey": "test-key",
                },
            }
        )
        executor = FoundryExecutor()

        with patch("openai.AzureOpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.embeddings.create.return_value = MagicMock()

            executor.execute(agent, "test")

        mock_client.embeddings.create.assert_called_once()


_EMBEDDING_PROMPTY = str(Path(__file__).parent / "prompts" / "embedding.prompty")


def _embedding_response():
    from openai.types import CreateEmbeddingResponse

    return CreateEmbeddingResponse.model_validate(
        {
            "object": "list",
            "model": "text-embedding-3-small",
            "data": [{"object": "embedding", "index": 0, "embedding": [0.1, 0.2]}],
            "usage": {"prompt_tokens": 1, "total_tokens": 1},
        }
    )


def _multi_part_history() -> list[Message]:
    return [
        Message(role="user", parts=[TextPart(value="first"), ImagePart(source="https://example.com/cat.png")]),
        Message(role="user", parts=[ImagePart(source="https://example.com/dog.png")]),
        Message(role="assistant", parts=[TextPart(value="second")]),
    ]


class TestEmbeddingInvoke:
    """Regression: invoke() on an embedding .prompty must send text, not Message objects (§7.2)."""

    def test_invoke_single_text(self):
        import prompty

        with patch("openai.OpenAI") as MockClient:
            mock_client = MockClient.return_value
            mock_client.embeddings.create.return_value = _embedding_response()

            result = prompty.invoke(_EMBEDDING_PROMPTY, {"text": "hello world"})

        assert mock_client.embeddings.create.call_args.kwargs["input"] == "hello world"
        assert result == [0.1, 0.2]

    def test_invoke_multiple_text_parts(self):
        import prompty

        with patch("openai.OpenAI") as MockClient:
            mock_client = MockClient.return_value
            mock_client.embeddings.create.return_value = _embedding_response()

            prompty.invoke(_EMBEDDING_PROMPTY, {"text": "hello", "history": _multi_part_history()})

        assert mock_client.embeddings.create.call_args.kwargs["input"] == ["hello", "first", "second"]

    @pytest.mark.asyncio
    async def test_invoke_async_multiple_text_parts(self):
        from unittest.mock import AsyncMock

        import prompty

        with patch("openai.AsyncOpenAI") as MockClient:
            mock_client = MockClient.return_value
            mock_client.embeddings.create = AsyncMock(return_value=_embedding_response())

            result = await prompty.invoke_async(_EMBEDDING_PROMPTY, {"text": "hello", "history": _multi_part_history()})

        assert mock_client.embeddings.create.call_args.kwargs["input"] == ["hello", "first", "second"]
        assert result == [0.1, 0.2]

    def test_foundry_message_list(self):
        agent = _make_embedding_agent(
            model={
                "id": "text-embedding-ada-002",
                "provider": "foundry",
                "apiType": "embedding",
                "connection": {
                    "kind": "key",
                    "endpoint": "https://myendpoint.openai.azure.com",
                    "apiKey": "test-key",
                },
            }
        )
        messages = [
            Message(role="user", parts=[TextPart(value="a")]),
            Message(role="user", parts=[TextPart(value="b")]),
        ]

        with patch("openai.AzureOpenAI") as MockClient:
            mock_client = MockClient.return_value
            FoundryExecutor().execute(agent, messages)

        assert mock_client.embeddings.create.call_args.kwargs["input"] == ["a", "b"]


class TestImageDispatch:
    def test_calls_images_generate(self):
        agent = _make_image_agent()
        executor = OpenAIExecutor()

        mock_response = MagicMock()

        with patch("openai.OpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.images.generate.return_value = mock_response

            result = executor.execute(agent, "a cat sitting on a mat")

        assert result == mock_response
        mock_client.images.generate.assert_called_once()
        call_args = mock_client.images.generate.call_args
        assert call_args.kwargs["prompt"] == "a cat sitting on a mat"
        assert call_args.kwargs["model"] == "dall-e-3"

    def test_foundry_image(self):
        agent = _make_image_agent(
            model={
                "id": "dall-e-3",
                "provider": "foundry",
                "apiType": "image",
                "connection": {
                    "kind": "key",
                    "endpoint": "https://myendpoint.openai.azure.com",
                    "apiKey": "test-key",
                },
            }
        )
        executor = FoundryExecutor()

        with patch("openai.AzureOpenAI") as MockClient:
            mock_client = MagicMock()
            MockClient.return_value = mock_client
            mock_client.images.generate.return_value = MagicMock()

            executor.execute(agent, "a sunset")

        mock_client.images.generate.assert_called_once()


class TestUnsupportedApiType:
    def test_raises_on_unknown(self):
        import pytest

        agent = _make_agent(
            model={
                "id": "gpt-4",
                "provider": "openai",
                "apiType": "unknown_type",
                "connection": {"kind": "key", "apiKey": "test-key"},
            }
        )
        executor = OpenAIExecutor()

        with patch("openai.OpenAI") as MockClient:
            MockClient.return_value = MagicMock()
            with pytest.raises(ValueError, match="Unsupported apiType"):
                executor.execute(agent, _make_messages())
