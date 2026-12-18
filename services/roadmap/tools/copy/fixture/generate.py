#!/usr/bin/env python3
# Seeds the C++ backend with two synthetic accounts' roadmaps through its own doors (MCP, /v1/sync and the fork route),
# then writes the copy tool's fixture: source.sql, the data of the tables the copy reads, and get_tree.json, the C++
# server's roadmap_get_tree answer for every alive roadmap as its owner reads it, with get_tree_arguments.json beside it.
#
# Run it from the repository root against a fresh throwaway database (the accounts' ids are fixed) and a server of
# its own:
#
#   cmake -S backend -B <build> && cmake --build <build> --target windmill_server -j6
#   createdb -h /tmp wm_verify_copy_fixture
#   psql 'postgresql:///wm_verify_copy_fixture?host=/tmp' -v ON_ERROR_STOP=1 -f backend/db/schema.sql
#   (cd backend && set -a && . ./.env && set +a && unset OPENAI_API_KEY &&
#    PORT=8391 DATABASE_URL='postgresql:///wm_verify_copy_fixture?host=/tmp' <build>/windmill_server) &
#   python3 services/roadmap/tools/copy/fixture/generate.py --origin http://127.0.0.1:8391 \
#     --database 'postgresql:///wm_verify_copy_fixture?host=/tmp' --out services/roadmap/tools/copy/fixture
#   lsof -ti tcp:8391 -sTCP:LISTEN | xargs kill; dropdb -h /tmp wm_verify_copy_fixture
#
# Accounts and sessions are minted in SQL; every roadmap record is written by the server. A refused write stops the run.

import argparse
import hashlib
import json
import os
import re
import secrets
import subprocess
import sys
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[5]

DUMPED_TABLES = [
    "users",
    "sync_scopes",
    "sync_spent",
    "tree_ops",
    "roadmap_trees",
    "roadmap_metas",
    "roadmap_nodes",
    "roadmap_edges",
    "roadmap_kinds",
    "roadmap_progress",
    "roadmap_pointers",
    "roadmap_subtasks",
    "roadmap_step_links",
    "roadmap_step_notes",
    "roadmap_step_notes_revisions",
    "roadmap_coach_threads",
    "roadmap_coach_messages",
    "roadmap_coach_proposals",
    "roadmap_coach_write_fates",
]


class Refused(Exception):
    pass


@dataclass
class Account:
    id: str
    email: str
    name: str
    replica: str
    actor: str
    session: str = ""
    mcp: "Mcp | None" = None
    sync: "Replica | None" = None


JOHN = Account(
    id="00000000-0000-4000-8000-00000000000a",
    email="john.doe@example.com",
    name="John Doe",
    replica="rp_0000000000000000000000000000000a",
    actor="r_johndoephone",
)
JANE = Account(
    id="00000000-0000-4000-8000-00000000000b",
    email="jane.doe@example.com",
    name="Jane Doe",
    replica="rp_0000000000000000000000000000000b",
    actor="r_janedoephone",
)


class Server:
    def __init__(self, origin: str):
        self.origin = origin.rstrip("/")

    def request(self, method: str, path: str, bearer: str, body=None, headers=None):
        sent = {"Authorization": "Bearer " + bearer}
        data = None
        if body is not None:
            sent["Content-Type"] = "application/json"
            data = json.dumps(body).encode()
        sent.update(headers or {})
        request = urllib.request.Request(self.origin + path, data=data, headers=sent, method=method)
        try:
            with urllib.request.urlopen(request) as reply:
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


class Replica:
    def __init__(self, server: Server, account: Account, schema: int):
        self.server = server
        self.account = account
        self.headers = {"Sync-Schema": str(schema)}
        self.n = 0
        self.last = (0, 0)
        server.request("GET", "/v1/sync/hello", account.session, headers=self.headers)

    def stamp(self) -> str:
        now = int(time.time() * 1000)
        ms, counter = self.last
        self.last = (now, 0) if now > ms else (ms, counter + 1)
        return f"{self.last[0]}:{self.last[1]}:{self.account.actor}"

    def push(self, scope: str, deltas: list) -> int:
        self.n += 1
        body = {"replica": self.account.replica, "account": self.account.id, "ackThrough": 0,
                "intents": [{"n": self.n, "scope": scope, "d": deltas}]}
        _, _, reply = self.server.request("POST", "/v1/sync/push", self.account.session, body, self.headers)
        [result] = reply["results"]
        if result["s"] != "ok":
            raise Refused(f"push to {scope} was refused: {json.dumps(result)}")
        return result["seq"]


def psql(database: str, sql: str) -> str:
    finished = subprocess.run(["psql", database, "-X", "-q", "-At", "-v", "ON_ERROR_STOP=1", "-c", sql],
                              check=True, capture_output=True, text=True)
    return finished.stdout


def sign_in(database: str, account: Account):
    account.session = secrets.token_hex(24)
    token_hash = hashlib.sha256(account.session.encode()).hexdigest()
    expires = int(time.time() * 1000) + 86_400_000
    psql(database, f"insert into users (id, email, name, created_at) values "
                   f"('{account.id}', '{account.email}', '{account.name}', '2026-01-01T00:00:00Z');"
                   f"insert into sessions (token_hash, user_id, expires_ms) values "
                   f"('{token_hash}', '{account.id}', {expires})")


def connect(server: Server, account: Account, schema: int):
    _, _, minted = server.request("POST", "/v1/mcp-keys", account.session, {"name": "Copy fixture"})
    account.mcp = Mcp(server, minted["token"])
    account.sync = Replica(server, account, schema)


def plant_learn_to_sail(john: Account) -> str:
    legend = [
        {"id": "skill", "hue": "sky", "label": "Skill", "description": "Something to practise on the water"},
        {"id": "theory", "hue": "olive", "label": "Theory", "description": "Something to read about ashore"},
        {"id": "milestone", "hue": "gold", "label": "Milestone", "description": "A day worth remembering"},
    ]
    tree = john.mcp.write("roadmap_create_tree", "john-plant-learn-to-sail",
                          {"title": "Learn to sail", "kinds": legend})["treeId"]
    john.mcp.write("roadmap_import_subgraph", "john-learn-to-sail-steps", {"treeId": tree, "nodes": [
        {"id": "rig-the-boat", "label": "Rig the boat", "kind": "skill", "icon": "⛵"},
        {"id": "knots", "label": "Knots", "kind": "skill", "prerequisites": ["rig-the-boat"]},
        {"id": "navigation", "label": "Navigation", "kind": "theory"},
        {"id": "sail-solo", "label": "Sail solo", "kind": "milestone", "prerequisites": ["knots", "navigation"],
         "description": long_description(),
         "links": [{"url": "https://example.com/sailing/solo", "label": "Solo sailing checklist"}]},
    ]})
    john.mcp.write("roadmap_update_tree", "john-learn-to-sail-guide", {
        "treeId": tree, "guide": "Practise every knot until you can tie it with your eyes closed."})
    return tree


def plant_learn_to_sail_subtrees(john: Account, learn_to_sail: str) -> tuple[str, str]:
    knots = john.mcp.write("roadmap_create_subtree", "john-knots-subtree",
                           {"treeId": learn_to_sail, "nodeId": "knots"})["subtree"]["id"]
    john.mcp.write("roadmap_import_subgraph", "john-knots-steps", {"treeId": knots, "nodes": [
        {"id": "tie-a-bowline", "label": "Tie a bowline", "color": "sky"},
        {"id": "tie-a-cleat-hitch", "label": "Tie a cleat hitch", "color": "sky"},
        {"id": "tie-a-reef-knot", "label": "Tie a reef knot", "color": "olive", "prerequisites": ["tie-a-bowline"]},
    ]})

    navigation = john.mcp.write("roadmap_create_subtree", "john-navigation-subtree", {
        "treeId": learn_to_sail, "nodeId": "navigation",
        "kinds": [{"id": "theory", "hue": "olive", "label": "Theory"},
                  {"id": "skill", "hue": "sky", "label": "Skill"}]})["subtree"]["id"]
    john.mcp.write("roadmap_create_node", "john-read-a-chart",
                   {"treeId": navigation, "id": "read-a-chart", "label": "Read a chart", "kind": "theory"})
    john.mcp.write("roadmap_create_node", "john-take-a-bearing", {
        "treeId": navigation, "id": "take-a-bearing", "label": "Take a bearing", "kind": "skill",
        "prerequisites": ["read-a-chart"]})
    john.mcp.write("roadmap_create_node", "john-plot-a-course", {
        "treeId": navigation, "id": "plot-a-course", "label": "Plot a course", "kind": "skill",
        "prerequisites": ["take-a-bearing"]})
    return knots, navigation


def plant_run_a_marathon(john: Account) -> str:
    tree = john.mcp.write("roadmap_create_tree", "john-plant-run-a-marathon", {"title": "Run a marathon"})["treeId"]
    john.mcp.write("roadmap_import_subgraph", "john-run-a-marathon-steps", {"treeId": tree, "nodes": [
        {"id": "run-5-km", "label": "Run 5 km", "kind": "build"},
        {"id": "run-10-km", "label": "Run 10 km", "kind": "build", "prerequisites": ["run-5-km"]},
        {"id": "run-a-half-marathon", "label": "Run a half marathon", "kind": "milestone",
         "prerequisites": ["run-10-km"]},
        {"id": "run-the-marathon", "label": "Run the marathon", "kind": "milestone",
         "prerequisites": ["run-a-half-marathon"]},
    ]})
    return tree


def plant_bake_bread(john: Account) -> str:
    tree = john.mcp.write("roadmap_create_tree", "john-plant-bake-bread", {"title": "Bake bread"})["treeId"]
    john.mcp.write("roadmap_import_subgraph", "john-bake-bread-steps", {"treeId": tree, "nodes": [
        {"id": "mix-the-dough", "label": "Mix the dough", "kind": "build"},
        {"id": "knead", "label": "Knead", "kind": "build", "prerequisites": ["mix-the-dough"]},
        {"id": "bake-the-loaf", "label": "Bake the loaf", "kind": "milestone", "prerequisites": ["knead"]},
    ]})
    return tree


def plant_grow_tomatoes(jane: Account) -> str:
    tree = jane.mcp.write("roadmap_create_tree", "jane-plant-grow-tomatoes", {"title": "Grow tomatoes"})["treeId"]
    jane.mcp.write("roadmap_import_subgraph", "jane-grow-tomatoes-steps", {"treeId": tree, "nodes": [
        {"id": "buy-seeds", "label": "Buy seeds", "kind": "build"},
        {"id": "sow-indoors", "label": "Sow indoors", "kind": "learn", "prerequisites": ["buy-seeds"]},
        {"id": "plant-out", "label": "Plant out", "kind": "build", "prerequisites": ["sow-indoors"]},
        {"id": "harvest", "label": "Harvest", "kind": "milestone", "prerequisites": ["plant-out"]},
    ]})
    return tree


def edit_learn_to_sail(john: Account, learn_to_sail: str, run_a_marathon: str):
    john.mcp.write("roadmap_add_kind", "john-add-safety-kind", {
        "treeId": learn_to_sail, "id": "safety", "hue": "brick", "label": "Safety",
        "description": "What keeps you afloat"})
    john.mcp.write("roadmap_update_kind", "john-update-safety-kind", {
        "treeId": learn_to_sail, "id": "safety", "label": "Safety first", "hue": "plum"})

    john.mcp.write("roadmap_create_node", "john-wear-a-life-jacket", {
        "treeId": learn_to_sail, "id": "wear-a-life-jacket", "label": "Wear a life jacket", "kind": "safety"})
    john.mcp.write("roadmap_create_node", "john-build-stamina", {
        "treeId": learn_to_sail, "id": "build-stamina", "label": "Build stamina", "kind": "skill",
        "opens": run_a_marathon})
    john.mcp.write("roadmap_create_node", "john-capsize-drill", {
        "treeId": learn_to_sail, "id": "capsize-drill", "label": "Capsize drill", "kind": "safety"})

    john.mcp.write("roadmap_update_nodes", "john-rename-rig-the-boat", {"treeId": learn_to_sail, "updates": [
        {"nodeId": "rig-the-boat", "label": "Rig the dinghy"}]})
    john.mcp.write("roadmap_update_nodes", "john-recolour-capsize-drill", {"treeId": learn_to_sail, "updates": [
        {"nodeId": "capsize-drill", "color": "brick"}]})
    john.mcp.write("roadmap_update_nodes", "john-describe-knots", {"treeId": learn_to_sail, "updates": [
        {"nodeId": "knots", "description": "Six knots every sailor ties without looking."}]})
    john.mcp.write("roadmap_update_nodes", "john-icon-navigation", {"treeId": learn_to_sail, "updates": [
        {"nodeId": "navigation", "icon": "🧭"}]})
    john.mcp.write("roadmap_update_nodes", "john-link-rig-the-boat", {"treeId": learn_to_sail, "updates": [
        {"nodeId": "rig-the-boat", "addLinks": [{"url": "https://example.com/sailing/rigging", "label": "Rigging guide"}]}]})
    john.mcp.write("roadmap_update_nodes", "john-file-build-stamina", {"treeId": learn_to_sail, "updates": [
        {"nodeId": "build-stamina", "kind": "milestone"}]})

    john.mcp.write("roadmap_change_edges", "john-add-safety-edges", {"treeId": learn_to_sail, "add": [
        {"from": "wear-a-life-jacket", "to": "rig-the-boat"},
        {"from": "wear-a-life-jacket", "to": "capsize-drill"}]})
    john.mcp.write("roadmap_change_edges", "john-reroute-capsize-drill", {
        "treeId": learn_to_sail,
        "remove": [{"from": "wear-a-life-jacket", "to": "capsize-drill"}],
        "add": [{"from": "rig-the-boat", "to": "capsize-drill"}]})
    john.mcp.write("roadmap_change_edges", "john-remove-capsize-edge", {
        "treeId": learn_to_sail, "remove": [{"from": "rig-the-boat", "to": "capsize-drill"}]})

    john.mcp.write("roadmap_delete_node", "john-delete-capsize-drill",
                   {"treeId": learn_to_sail, "nodeId": "capsize-drill"})
    john.mcp.write("roadmap_update_tree", "john-rename-learn-to-sail",
                   {"treeId": learn_to_sail, "title": "Learn to sail a dinghy"})
    john.mcp.write("roadmap_update_tree", "john-rename-learn-to-sail-back",
                   {"treeId": learn_to_sail, "title": "Learn to sail"})


def mark_progress_through_mcp(john: Account, jane: Account, trees: dict):
    john.mcp.write("roadmap_update_nodes", "john-mark-learn-to-sail", {"treeId": trees["learn_to_sail"], "updates": [
        {"nodeId": "wear-a-life-jacket", "status": "complete"},
        {"nodeId": "rig-the-boat", "status": "complete"},
        {"nodeId": "sail-solo", "status": "complete", "outOfOrder": True}]})
    john.mcp.write("roadmap_update_nodes", "john-mark-knots", {"treeId": trees["knots"], "updates": [
        {"nodeId": "tie-a-bowline", "status": "complete"}]})
    john.mcp.write("roadmap_update_nodes", "john-mark-read-a-chart", {"treeId": trees["navigation"], "updates": [
        {"nodeId": "read-a-chart", "status": "complete"}]})
    john.mcp.write("roadmap_update_nodes", "john-clear-read-a-chart", {"treeId": trees["navigation"], "updates": [
        {"nodeId": "read-a-chart", "status": "none"}]})
    john.mcp.write("roadmap_update_nodes", "john-mark-run-5-km", {"treeId": trees["run_a_marathon"], "updates": [
        {"nodeId": "run-5-km", "status": "complete"}]})
    john.mcp.write("roadmap_update_nodes", "john-mark-mix-the-dough", {"treeId": trees["bake_bread"], "updates": [
        {"nodeId": "mix-the-dough", "status": "complete"}]})

    jane.mcp.write("roadmap_update_nodes", "jane-mark-johns-rig-the-boat", {"treeId": trees["learn_to_sail"], "updates": [
        {"nodeId": "rig-the-boat", "status": "complete"}]})
    jane.mcp.write("roadmap_update_nodes", "jane-mark-johns-mix-the-dough", {"treeId": trees["bake_bread"], "updates": [
        {"nodeId": "mix-the-dough", "status": "complete"}]})


def mark_progress_through_sync(jane: Account, grow_tomatoes: str):
    stamp = jane.sync.stamp()
    jane.sync.push(f"self/overlay/{grow_tomatoes}", [
        {"t": "progress", "id": "buy-seeds", "f": {"mark": [{"status": "complete", "outOfOrder": False}, stamp]}}])


def publish_through_sync(john: Account, tree: str):
    john.sync.push(f"tree/{tree}", [
        {"t": "meta", "id": "meta", "f": {"visibility": ["public", john.sync.stamp()]}}])


def write_step_workspace(john: Account, learn_to_sail: str):
    overlay = f"self/overlay/{learn_to_sail}"
    stamp = john.sync.stamp()
    john.sync.push(overlay, [
        {"t": "subtask", "id": "subtaskCheckForecast", "born": stamp, "life": ["alive", stamp],
         "f": {"step": ["sail-solo", stamp], "label": ["Check the forecast", stamp], "done": [True, stamp],
               "ord": ["a0", stamp]}},
        {"t": "subtask", "id": "subtaskFileSailPlan", "born": stamp, "life": ["alive", stamp],
         "f": {"step": ["sail-solo", stamp], "label": ["File a sail plan", stamp], "ord": ["a1", stamp]}},
        {"t": "stepLink", "id": "stepLinkTideTables", "born": stamp, "life": ["alive", stamp],
         "f": {"step": ["sail-solo", stamp], "url": ["https://example.com/sailing/tide-tables", stamp],
               "title": ["Tide tables", stamp], "ord": ["a0", stamp]}},
        {"t": "subtask", "id": "subtaskBuyAWhistle", "born": stamp, "life": ["alive", stamp],
         "f": {"step": ["wear-a-life-jacket", stamp], "label": ["Buy a whistle", stamp], "ord": ["a0", stamp]}},
    ])
    john.sync.push(overlay, [
        {"t": "subtask", "id": "subtaskBuyAWhistle", "born": stamp, "life": ["dead", john.sync.stamp()]}])

    first = john.sync.push(overlay, [
        {"t": "stepNote", "id": "rig-the-boat", "x": {"text": {"text": "Check the halyards.", "base": {"rev": 0}}}}])
    john.sync.push(overlay, [
        {"t": "stepNote", "id": "rig-the-boat",
         "x": {"text": {"text": "Check the halyards and the sheets.", "base": {"rev": first}}}}])


def write_coach_conversations(john: Account, learn_to_sail: str, bake_bread: str):
    stamp = john.sync.stamp()
    at = int(stamp.split(":")[0])
    john.sync.push("self/roadmap", [
        {"t": "coachThread", "id": "coachThreadSailing", "born": stamp, "life": ["alive", stamp],
         "f": {"treeId": [learn_to_sail, stamp], "stepId": ["sail-solo", stamp],
               "title": ["Plan my first solo sail", stamp]}},
        {"t": "coachMessage", "id": "coachMessageSailingAsk", "born": stamp, "life": ["alive", stamp],
         "f": {"threadId": ["coachThreadSailing", stamp], "role": ["person", stamp],
               "replica": [john.replica, stamp], "text": ["What should I practise before I sail solo?", stamp],
               "state": ["completed", stamp], "at": [at, stamp]}},
        {"t": "coachMessage", "id": "coachMessageSailingAnswer", "born": stamp, "life": ["alive", stamp],
         "f": {"threadId": ["coachThreadSailing", stamp], "role": ["coach", stamp],
               "replica": [john.replica, stamp], "text": ["Practise the capsize drill twice first.", stamp],
               "state": ["completed", stamp], "proposalId": ["coachProposalSailing", stamp],
               "calls": [[{"tool": "create_node", "label": "Capsize drill"}], stamp],
               "receipts": [[{"applied": True}], stamp], "at": [at + 1, stamp]}},
        {"t": "coachProposal", "id": "coachProposalSailing", "born": stamp, "life": ["alive", stamp],
         "f": {"treeId": [learn_to_sail, stamp], "threadId": ["coachThreadSailing", stamp],
               "messageId": ["coachMessageSailingAnswer", stamp], "base": [{"seq": 1}, stamp],
               "changes": [[{"op": "createNode", "label": "Capsize drill"}], stamp], "state": ["applied", stamp]}},
        {"t": "coachWriteFate", "id": "coachWriteFateSailing", "born": stamp, "life": ["alive", stamp],
         "f": {"messageId": ["coachMessageSailingAnswer", stamp], "receipt": [0, stamp], "fate": ["undone", stamp]}},
        {"t": "coachThread", "id": "coachThreadAllRoadmaps", "born": stamp, "life": ["alive", stamp],
         "f": {"treeId": [None, stamp], "title": ["What should I learn next?", stamp]}},
        {"t": "coachThread", "id": "coachThreadBread", "born": stamp, "life": ["alive", stamp],
         "f": {"treeId": [bake_bread, stamp], "title": ["Why is my loaf flat?", stamp]}},
    ])


def fork_learn_to_sail(server: Server, jane: Account, learn_to_sail: str) -> str:
    _, _, forked = server.request("POST", f"/v1/trees/{learn_to_sail}/fork", jane.session,
                                  {"requestId": "jane-fork-learn-to-sail"})
    return forked["data"]["id"]


def delete_bake_bread(john: Account, bake_bread: str):
    john.mcp.write("roadmap_delete_tree", "john-delete-bake-bread", {"treeId": bake_bread})


def long_description() -> str:
    sentences = [
        "Sailing solo is the day the boat is yours alone, from the first knot to the last line made fast.",
        "Pick a light breeze, a sheltered bay and a morning with nothing else planned.",
        "Tell someone ashore where you are going and when you mean to be back.",
        "Rig the dinghy slowly, checking every shackle, pin and line as you go.",
        "Push off, settle on a close reach and let the boat find its speed before you try anything new.",
        "Tack a few times, then gybe once the tacks feel calm, and count each one aloud.",
        "When a gust comes, ease the mainsheet first and think second.",
        "Come back to the slipway before you are tired, because the landing is the hardest part.",
    ]
    text = ""
    while len(text) < 3000:
        for sentence in sentences:
            if len(text) + len(sentence) + 1 > 3000:
                return text
            text = f"{text} {sentence}" if text else sentence
    return text


def read_get_tree_fields(account: Account) -> tuple[list, list]:
    listed = account.mcp.rpc("tools/list", {})["tools"]
    [get_tree] = [tool for tool in listed if tool["name"] == "roadmap_get_tree"]
    properties = get_tree["inputSchema"]["properties"]
    return properties["fields"]["items"]["enum"], properties["kindFields"]["items"]["enum"]


def record_get_tree(database: str, accounts: list[Account], out: Path):
    owners = {account.id: account for account in accounts}
    alive = psql(database, "select substr(key, 6), owner from sync_scopes "
                           "where kind = 'tree' and state = 'alive' order by key").split()
    node_fields, kind_fields = read_get_tree_fields(accounts[0])

    answers = {}
    arguments = {}
    for line in alive:
        tree, owner = line.split("|")
        sent = {"treeId": tree, "fields": node_fields, "kindFields": kind_fields, "includeEdges": True,
                "includeGuides": True, "limit": 1000}
        answer = owners[owner].mcp.call("roadmap_get_tree", sent)
        if "nextCursor" in answer:
            raise Refused(f"get_tree of {tree} paged; raise the limit so one page holds the whole tree")
        answers[tree] = answer
        arguments[tree] = sent

    write_json(out / "get_tree.json", answers)
    write_json(out / "get_tree_arguments.json", arguments)


def write_json(path: Path, value):
    path.write_text(json.dumps(value, indent=2, sort_keys=True, ensure_ascii=False) + "\n")


def dump_source(database: str, out: Path):
    tables = [argument for table in DUMPED_TABLES for argument in ("--table", f"public.{table}")]
    dumped = subprocess.run(["pg_dump", "--data-only", "--column-inserts", "--no-owner", "--no-privileges",
                             *tables, database], check=True, capture_output=True, text=True,
                            env={**os.environ, "PGTZ": "UTC"}).stdout

    preamble = []
    blocks = {}
    statement = ""
    open_quote = False
    for line in dumped.splitlines(keepends=True):
        if not statement and (line.startswith("--") or line.startswith("\\") or not line.strip()):
            continue
        statement += line
        open_quote ^= line.count("'") % 2 == 1
        if open_quote or not line.rstrip().endswith(";"):
            continue
        inserted = re.match(r"INSERT INTO public\.(\w+) ", statement)
        if inserted:
            blocks.setdefault(inserted.group(1), []).append(statement)
        else:
            preamble.append(statement)
        statement = ""
    if statement:
        raise Refused(f"pg_dump ended inside a statement: {statement[:200]}")

    sections = ["".join(preamble)]
    for table, statements in blocks.items():
        sections.append("".join(sorted(statements)))
    (out / "source.sql").write_text("\n".join(sections))


def sync_schema() -> int:
    contract = REPOSITORY / "packages/api-contract/sync"
    composition = json.loads((contract / "composition.json").read_text())
    [version] = {json.loads((contract / name).read_text())["version"] for name in composition["registries"]}
    return version


def main() -> int:
    parser = argparse.ArgumentParser(description="Seed a C++ backend and write the roadmap copy tool's fixture.")
    parser.add_argument("--origin", required=True)
    parser.add_argument("--database", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()

    server = Server(args.origin)
    schema = sync_schema()
    for account in (JOHN, JANE):
        sign_in(args.database, account)
        connect(server, account, schema)

    trees = {"learn_to_sail": plant_learn_to_sail(JOHN)}
    trees["knots"], trees["navigation"] = plant_learn_to_sail_subtrees(JOHN, trees["learn_to_sail"])
    trees["run_a_marathon"] = plant_run_a_marathon(JOHN)
    trees["bake_bread"] = plant_bake_bread(JOHN)
    trees["grow_tomatoes"] = plant_grow_tomatoes(JANE)

    edit_learn_to_sail(JOHN, trees["learn_to_sail"], trees["run_a_marathon"])
    publish_through_sync(JOHN, trees["learn_to_sail"])
    publish_through_sync(JOHN, trees["bake_bread"])
    mark_progress_through_mcp(JOHN, JANE, trees)
    mark_progress_through_sync(JANE, trees["grow_tomatoes"])
    write_step_workspace(JOHN, trees["learn_to_sail"])
    write_coach_conversations(JOHN, trees["learn_to_sail"], trees["bake_bread"])

    trees["jane_learn_to_sail"] = fork_learn_to_sail(server, JANE, trees["learn_to_sail"])
    delete_bake_bread(JOHN, trees["bake_bread"])

    args.out.mkdir(parents=True, exist_ok=True)
    record_get_tree(args.database, [JOHN, JANE], args.out)
    dump_source(args.database, args.out)
    print(json.dumps(trees, indent=2))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as refusal:
        print(f"generate.py: {refusal}", file=sys.stderr)
        sys.exit(1)
