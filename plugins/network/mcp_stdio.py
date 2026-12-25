"""Single local stdio adapter for the existing bounded Network aggregate."""
from __future__ import annotations

import argparse
import asyncio
from collections.abc import Callable
from typing import Annotated, Literal
from urllib.error import URLError

from mcp import types
from mcp.server import Server
from mcp.server.stdio import stdio_server
from pydantic import BaseModel, ConfigDict, Field, TypeAdapter, ValidationError

from .readout import Scope, Readout, read

DEFAULT_PORT = 9090  # trusted host startup configuration, never a tool argument

class StrictModel(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True)

class NetworkRequest(StrictModel):
    scope: Scope

class Counts(StrictModel):
    healthy: Annotated[int, Field(ge=0)]
    failed: Annotated[int, Field(ge=0)]
    unknown: Annotated[int, Field(ge=0)]

class Observed(StrictModel):
    schemaVersion: Literal[1]
    scope: Scope
    observedAt: Annotated[float, Field(allow_inf_nan=False)]
    maxAgeSeconds: Literal[300]
    state: Literal["HEALTHY", "DEGRADED", "UNKNOWN"]
    counts: Counts

class Unavailable(StrictModel):
    schemaVersion: Literal[1] = 1
    scope: Scope
    state: Literal["UNKNOWN"] = "UNKNOWN"
    error: Literal["OBSERVATION_UNAVAILABLE"] = "OBSERVATION_UNAVAILABLE"

RESULT = TypeAdapter(Observed | Unavailable)
TOOL_NAME = "network_readout"


def build_server(reader: Callable[[Scope, int], Readout] = read, *, port: int = DEFAULT_PORT) -> Server:
    if type(port) is not int or not 1 <= port <= 65535:
        raise ValueError("invalid local startup port")
    async def list_tools(context, params):
        return types.ListToolsResult(tools=[types.Tool(
            name=TOOL_NAME,
            description="Read current aggregate Windows or WSL probe observations from the fixed local primary; does not establish route readiness or complete discovery.",
            input_schema=NetworkRequest.model_json_schema(),
            output_schema={"type": "object", **RESULT.json_schema()},
            annotations=types.ToolAnnotations(readOnlyHint=True, destructiveHint=False, idempotentHint=True, openWorldHint=False),
        )])

    async def call_tool(context, params):
        if params.name != TOOL_NAME:
            return types.CallToolResult(is_error=True, content=[types.TextContent(type="text", text="UNKNOWN_TOOL")])
        try:
            request = NetworkRequest.model_validate(params.arguments or {})
        except ValidationError:
            return types.CallToolResult(is_error=True, content=[types.TextContent(type="text", text="INVALID_ARGUMENTS")])
        try:
            result = await asyncio.to_thread(reader, request.scope, port)
            value = Observed.model_validate(result)
            if value.scope != request.scope:
                raise ValueError("scope mismatch")
        except (OSError, URLError, ValueError, TypeError, KeyError, IndexError, OverflowError):
            value = Unavailable(scope=request.scope)
        return types.CallToolResult(content=[], structured_content=value.model_dump())

    return Server("ordivon-network-readout", version="0.1.0", on_list_tools=list_tools, on_call_tool=call_tool)


async def serve(server: Server) -> None:
    async with stdio_server() as (received, sent):
        await server.run(received, sent, server.create_initialization_options())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=DEFAULT_PORT, help="trusted loopback Prometheus port")
    args = parser.parse_args()
    asyncio.run(serve(build_server(port=args.port)))
