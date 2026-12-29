import pytest

from prompty.model import Agent
from prompty.parsers.prompty import PromptyChatParser


@pytest.mark.parametrize("strict", [False, True])
def test_quoted_attribute_value_keeps_commas(strict):
    parser = PromptyChatParser()
    text = 'user[name="Doe, John", id=7]:\nhi'
    context = {}
    if strict:
        text, context = parser.pre_render(text)

    [message] = parser.parse(Agent(name="test"), text, **context)

    assert message.metadata == {"name": "Doe, John", "id": 7}


def test_text_inside_quotes_is_not_another_attribute():
    [message] = PromptyChatParser().parse(Agent(name="test"), 'user[name="a, pinned=true"]:\nhi')

    assert message.metadata == {"name": "a, pinned=true"}
