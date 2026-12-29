from typing import Optional

from prompty.core.tool_decorator import tool


def test_optional_parameters_keep_their_type():
    @tool(register=False)
    def search(limit: int | None = None, tags: Optional[list[str]] = None):  # noqa: UP045
        pass

    assert [(p.name, p.kind) for p in search.__tool__.parameters] == [("limit", "integer"), ("tags", "array")]


def test_variadic_parameters_are_not_declared():
    @tool(register=False)
    def search(query: str, *args, **kwargs):
        pass

    assert [p.name for p in search.__tool__.parameters] == ["query"]
