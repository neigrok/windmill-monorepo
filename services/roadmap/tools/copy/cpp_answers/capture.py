#!/usr/bin/env python3
# The C++ server's read answers that roadmap-copy holds the service's reads to, read through the server's own doors (MCP
# and REST) as each roadmap's owner and as nobody. One capture for both of its callers: the fixture generator
# (fixture/generate.py) reads a server it seeded, and Ops · roadmap copy (host/capture-cpp-answers) reads a scratch
# server over the restore of production's database, running this file's main in the image built beside it:
#
#   python3 capture.py --origin http://<server>:8080 --sync-schema <version> --out <dir> < readers.json
#
# readers.json names each owner of an alive roadmap, a session minted for it, and the alive roadmaps it owns:
#
#   [{"id": "<account id>", "session": "<token>", "trees": ["t_…", …]}, …]
#
# What it writes, every answer as the roadmap's owner reads it:
#
# - get_tree.json: tree id → the roadmap_get_tree pages of every alive roadmap, each page asked with
#   get_tree_arguments.json's arguments and, after the first, the previous page's nextCursor as `cursor`.
# - list_trees.json: account id → the roadmap_list_trees pages of every account that owns a roadmap, asked with
#   list_trees_arguments.json's arguments in the same way.
# - activity.json: tree id → GET /v1/trees/{id}/activity?since=0&limit=500 of every alive roadmap.
# - gallery.json: "anonymous" or account id → the GET /v1/gallery?limit=2 pages, each after the first asked with the
#   previous page's nextCursor as `cursor`.
#
# A refused read stops the capture, named on stderr, and nothing is written.

import argparse
import json
import sys
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path

ACTIVITY_LIMIT = 500
GET_TREE_PAGE = 4
GALLERY_PAGE = 2
ANONYMOUS = "anonymous"


class Refused(Exception):
    pass


class Server:
    def __init__(self, origin: str):
        self.origin = origin.rstrip("/")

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
            with urllib.request.urlopen(request, timeout=60) as reply:
                text = reply.read().decode()
                return reply.status, reply.headers, json.loads(text) if text else None
        except urllib.error.HTTPError as error:
            raise Refused(f"{method} {path} answered {error.code}: {error.read().decode()}") from None


class Mcp:
    def __init__(self, server: Server, token: str):
        self.server = server
        self.token = token
        self.calls = 0
        _, headers, _ = server.request("POST", "/mcp", token, {
            "jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "copy-fixture", "version": "0"}}})
        self.session = headers["Mcp-Session-Id"]

    # A personal MCP key the session's account mints through the server's own door, and an MCP session on it.
    @staticmethod
    def new_key(server: Server, session: str, name: str) -> "Mcp":
        _, _, minted = server.request("POST", "/v1/mcp-keys", session, {"name": name})
        return Mcp(server, minted["token"])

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


# An account the answers are read as: its id, a session of its own and an MCP key minted on that session.
@dataclass
class Reader:
    id: str
    session: str
    mcp: Mcp


@dataclass
class Answers:
    get_tree: dict = field(default_factory=dict)
    get_tree_arguments: dict = field(default_factory=dict)
    list_trees: dict = field(default_factory=dict)
    list_trees_arguments: dict = field(default_factory=dict)
    activity: dict = field(default_factory=dict)
    gallery: dict = field(default_factory=dict)

    def write(self, out: Path):
        write_json(out / "get_tree.json", self.get_tree)
        write_json(out / "get_tree_arguments.json", self.get_tree_arguments)
        write_json(out / "list_trees.json", self.list_trees)
        write_json(out / "list_trees_arguments.json", self.list_trees_arguments)
        write_json(out / "activity.json", self.activity)
        write_json(out / "gallery.json", self.gallery)


def write_json(path: Path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True, ensure_ascii=False) + "\n")


def read_get_tree_fields(reader: Reader) -> tuple[list, list]:
    listed = reader.mcp.rpc("tools/list", {})["tools"]
    [get_tree] = [tool for tool in listed if tool["name"] == "roadmap_get_tree"]
    properties = get_tree["inputSchema"]["properties"]
    return properties["fields"]["items"]["enum"], properties["kindFields"]["items"]["enum"]


def read_list_trees_arguments(reader: Reader) -> dict:
    listed = reader.mcp.rpc("tools/list", {})["tools"]
    [list_trees] = [tool for tool in listed if tool["name"] == "roadmap_list_trees"]
    offered = set(list_trees["inputSchema"].get("properties", {}))
    if offered - {"limit", "cursor"}:
        raise Refused(f"roadmap_list_trees offers arguments the capture does not send: {sorted(offered)}")
    return {"limit": 2} if "limit" in offered else {}


def tool_pages(reader: Reader, tool: str, arguments: dict) -> list:
    pages = [reader.mcp.call(tool, arguments)]
    while "nextCursor" in pages[-1]:
        pages.append(reader.mcp.call(tool, {**arguments, "cursor": pages[-1]["nextCursor"]}))
    return pages


def gallery_pages(server: Server, bearer: str | None) -> list:
    _, _, page = server.request("GET", f"/v1/gallery?limit={GALLERY_PAGE}", bearer)
    pages = [page]
    while "nextCursor" in pages[-1]:
        cursor = urllib.parse.quote(pages[-1]["nextCursor"], safe="")
        _, _, page = server.request("GET", f"/v1/gallery?limit={GALLERY_PAGE}&cursor={cursor}", bearer)
        pages.append(page)
    return pages


# Every answer the reader gets as the owner of `trees`, its alive roadmaps: each one's pages and activity, then its list
# and its gallery.
def capture_reader(server: Server, reader: Reader, trees: list[str], answers: Answers):
    node_fields, kind_fields = read_get_tree_fields(reader)
    for tree in trees:
        arguments = {"treeId": tree, "fields": node_fields, "kindFields": kind_fields, "includeEdges": True,
                     "includeGuides": True, "limit": GET_TREE_PAGE}
        answers.get_tree[tree] = tool_pages(reader, "roadmap_get_tree", arguments)
        answers.get_tree_arguments[tree] = arguments

        _, _, activity = server.request("GET", f"/v1/trees/{tree}/activity?since=0&limit={ACTIVITY_LIMIT}",
                                        reader.session)
        if len(activity["events"]) >= ACTIVITY_LIMIT:
            raise Refused(f"the activity of {tree} holds {ACTIVITY_LIMIT} events; one page may not hold it whole")
        answers.activity[tree] = activity

    arguments = read_list_trees_arguments(reader)
    answers.list_trees[reader.id] = tool_pages(reader, "roadmap_list_trees", arguments)
    answers.list_trees_arguments[reader.id] = arguments
    answers.gallery[reader.id] = gallery_pages(server, reader.session)


# A server that withholds roadmap (SyncCatalog::withhold) answers no one's hello with roadmap records, while these
# readers own alive roadmaps: its reads would not be roadmap's answers.
def check_roadmap_served(server: Server, readers: list[Reader], sync_schema: int):
    for reader in readers:
        _, _, hello = server.request("GET", "/v1/sync/hello", reader.session, headers={"Sync-Schema": str(sync_schema)})
        if hello.get("holdsRecords", {}).get("roadmap"):
            return
    if readers:
        raise Refused("the C++ server withholds roadmap: no owner of an alive roadmap holds roadmap records in its "
                      "hello, so its image withholds roadmap whatever WINDMILL_WITHHELD_PRODUCTS says")


def main() -> int:
    parser = argparse.ArgumentParser(description="Capture the C++ server's roadmap answers for roadmap-copy.")
    parser.add_argument("--origin", required=True)
    parser.add_argument("--sync-schema", required=True, type=int)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    server = Server(args.origin)
    owners = json.load(sys.stdin)
    readers = [Reader(owner["id"], owner["session"], Mcp.new_key(server, owner["session"], "Roadmap copy"))
               for owner in owners]
    check_roadmap_served(server, readers, args.sync_schema)

    answers = Answers()
    for reader, owner in zip(readers, owners):
        capture_reader(server, reader, owner["trees"], answers)
    answers.gallery[ANONYMOUS] = gallery_pages(server, None)

    answers.write(args.out)
    print(f"capture.py: {len(readers)} owners' answers, and nobody's gallery", file=sys.stderr)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as refusal:
        print(f"capture.py: {refusal}", file=sys.stderr)
        sys.exit(1)
