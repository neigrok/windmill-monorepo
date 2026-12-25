# An agent of an account's on a local stack: what it does to a product it does over MCP at the one address agents have, as
# one a person connected would.
import json
import urllib.request


def post(address, body, headers):
    request = urllib.request.Request(address, json.dumps(body).encode(), {"Content-Type": "application/json", **headers})
    with urllib.request.urlopen(request, timeout=20) as answer:
        return json.load(answer)


# A tool that refused the agent, in the tool's words.
class AgentRefused(Exception):
    pass


# An agent connected by a key its account made. The key's name is the agent's, as the phone names it.
class Agent:
    def __init__(self, origin, account, name):
        self.address = origin + "/mcp"
        self.name = name

        minted = post(origin + "/v1/mcp-keys", {"name": name}, {"Authorization": "Bearer " + account.token})
        self.key = minted["token"]
        self.headers = {"Authorization": "Bearer " + self.key}

        opened = post(self.address, {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": name, "version": "1"}}}, self.headers)
        self.headers["MCP-Protocol-Version"] = opened["result"]["protocolVersion"]

    def call(self, tool, arguments):
        answer = post(self.address, {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}},
                      self.headers)
        if answer["result"]["isError"]:
            raise AgentRefused(tool + " was refused: " + answer["result"]["content"][0]["text"])
        return answer["result"]["structuredContent"]
