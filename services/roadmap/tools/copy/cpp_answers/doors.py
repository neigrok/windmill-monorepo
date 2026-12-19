#!/usr/bin/env python3
# The C++ server's doors as a client meets them: REST with a bearer, and MCP over a personal key. The fixture generator
# (fixture/generate.py) writes and reads through them; the capture (capture.py) reads through them.

import json
import urllib.error
import urllib.request


class Refused(Exception):
    pass


class Server:
    def __init__(self, origin: str, timeout: float | None = None):
        self.origin = origin.rstrip("/")
        self.timeout = timeout

    def request(self, method: str, path: str, bearer: str | None, body=None, headers=None):
        sent = {}
        if bearer is not None:
            sent["Authorization"] = "Bearer " + bearer
        data = None
        if body is not None:
            sent["Content-Type"] = "application/json"
            data = json.dumps(body).encode()
        sent.update(headers or {})
        request = urllib.request.Request(self.origin + path, data=data, headers=sent, method=method)
        try:
            with urllib.request.urlopen(request, timeout=self.timeout) as reply:
                text = reply.read().decode()
                return reply.status, reply.headers, json.loads(text) if text else None
        except urllib.error.HTTPError as error:
            raise Refused(f"{method} {path} answered {error.code}: {error.read().decode()}") from None


class Mcp:
    def __init__(self, server: Server, token: str, client: str):
        self.server = server
        self.token = token
        self.calls = 0
        _, headers, _ = server.request("POST", "/mcp", token, {
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": client, "version": "0"}}})
        self.session = headers["Mcp-Session-Id"]

    # A personal MCP key the session's account mints through the server's own door, named `key`, and an MCP session on
    # it that introduces itself as `client`.
    @staticmethod
    def new_key(server: Server, session: str, key: str, client: str) -> "Mcp":
        _, _, minted = server.request("POST", "/v1/mcp-keys", session, {"name": key})
        return Mcp(server, minted["token"], client)

    def rpc(self, method: str, params: dict) -> dict:
        self.calls += 1
        _, _, reply = self.server.request("POST", "/mcp", self.token,
                                          {"jsonrpc": "2.0", "id": self.calls, "method": method, "params": params},
                                          {"Mcp-Session-Id": self.session})
        if "error" in reply:
            raise Refused(f"{method} failed: {reply['error']}")
        return reply["result"]

    def call(self, tool: str, arguments: dict) -> dict:
        result = self.rpc("tools/call", {"name": tool, "arguments": arguments})
        if result.get("isError"):
            raise Refused(f"{tool} {json.dumps(arguments)} was refused: {result['content'][0]['text']}")
        if "structuredContent" in result:
            return result["structuredContent"]
        return json.loads(result["content"][0]["text"])

    def write(self, tool: str, request_id: str, arguments: dict) -> dict:
        return self.call(tool, {**arguments, "requestId": request_id})
