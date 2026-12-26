import pytest

from prompty.model import Agent
from prompty.parsers.prompty import PromptyChatParser


@pytest.mark.parametrize(
    ("template", "metadata"),
    [
        ('user[name="Alice"]:\nhi', {"name": "Alice"}),
        ('user[name="Alice", pinned=true,]:\nhi', {"name": "Alice", "pinned": True}),
        ('user[nonce="authored"]:\nhi', {}),
        ("user:\nhi", {}),
    ],
)
def test_strict_mode_keeps_role_attributes(template, metadata):
    parser = PromptyChatParser()
    agent = Agent.load({"name": "t"})

    sanitized, context = parser.pre_render(template)
    messages = parser.parse(agent, sanitized, **context)

    assert [message.metadata for message in messages] == [metadata]
