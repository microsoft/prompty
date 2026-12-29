import asyncio
import inspect

from prompty.core.tool_decorator import tool
from prompty.core.tool_dispatch import dispatch_tool_async


@tool(register=False)
async def double(x: int):
    return x * 2


def test_decorated_async_tool_is_awaited():
    assert inspect.iscoroutinefunction(double)
    assert asyncio.run(dispatch_tool_async("double", '{"x": 5}', {"double": double}, None, {})) == "10"
