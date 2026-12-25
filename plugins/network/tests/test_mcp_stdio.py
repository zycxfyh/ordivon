"""Protocol-level controls using the official SDK over a real subprocess stdio pipe."""
import asyncio
from pathlib import Path
import sys
import unittest

from mcp import Client, StdioServerParameters

ROOT = Path(__file__).resolve().parents[3]


def fixture(scope, port):
    if port != 39090:
        raise AssertionError("the caller cannot select a port")
    if scope == "wsl":
        raise OSError("synthetic source unavailable")
    return {"schemaVersion":1,"scope":"windows","observedAt":123.0,"maxAgeSeconds":300,"state":"DEGRADED","counts":{"healthy":2,"failed":1,"unknown":1}}


class ProtocolTests(unittest.IsolatedAsyncioTestCase):
    async def test_discovery_and_calls(self):
        params = StdioServerParameters(command=sys.executable, args=["-B", str(Path(__file__).resolve()), "--fixture-server"], cwd=str(ROOT), env={"PATH":"/usr/bin:/bin"})
        async with Client(params, read_timeout_seconds=10) as client:
            tools = (await client.list_tools()).tools
            self.assertEqual([t.name for t in tools], ["network_readout"])
            tool = tools[0]
            self.assertEqual(set(tool.input_schema["properties"]), {"scope"})
            self.assertIs(tool.input_schema["additionalProperties"], False)
            self.assertIs(tool.annotations.read_only_hint, True)
            self.assertEqual(tool.output_schema["type"], "object")
            good = await client.call_tool(tool.name,{"scope":"windows"})
            self.assertFalse(good.is_error)
            self.assertEqual(good.structured_content,fixture("windows",39090))
            unavailable = await client.call_tool(tool.name,{"scope":"wsl"})
            self.assertFalse(unavailable.is_error)
            self.assertEqual(unavailable.structured_content,{"schemaVersion":1,"scope":"wsl","state":"UNKNOWN","error":"OBSERVATION_UNAVAILABLE"})
            for args in [{}, {"scope":"invalid"}, {"scope":1}, {"scope":"windows","port":9090}, {"scope":"windows","path":"/etc/passwd"}, {"scope":"windows","query":"up"}, {"scope":"Windows"}, {"scope":["windows"]}]:
                with self.subTest(args=args):
                    bad=await client.call_tool(tool.name,args)
                    self.assertTrue(bad.is_error)
                    self.assertEqual(bad.content[0].text,"INVALID_ARGUMENTS")
                    self.assertIsNone(bad.structured_content)
            bad=await client.call_tool("arbitrary_host",{})
            self.assertTrue(bad.is_error)
            self.assertEqual(bad.content[0].text,"UNKNOWN_TOOL")


if __name__ == "__main__" and sys.argv[1:] == ["--fixture-server"]:
    sys.path.insert(0,str(ROOT))
    from plugins.network.mcp_stdio import build_server, serve
    asyncio.run(serve(build_server(fixture, port=39090)))
