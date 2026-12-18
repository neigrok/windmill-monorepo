#!/usr/bin/env python3
# Seeds a throwaway C++ backend database the way production holds roadmap, then writes the copy tool's fixture from it:
# source.sql, the data of the tables the copy reads, and the C++ server's read answers as each roadmap's owner gets them.
#
# It runs in two phases around the server's start, against a fresh database (the accounts' ids are fixed):
#
# - `adopt`, before any server holds the database: the public demo's legacy activity, rows the pre-engine server wrote
#   into tree_ops, then `windmill_roadmap_seed_demo`, which adopts the demo from the rows db/schema.sql seeds into the
#   engine's tables under the house account, as production's move did.
# - `seed`, against the running server: accounts and sessions minted in SQL, every roadmap record written through the
#   server's doors (MCP, /v1/sync, the fork route, the account's close), then the captures and the dump.
#
# From the repository root:
#
#   cmake -S backend -B <build> && cmake --build <build> --target windmill_server windmill_roadmap_seed_demo -j6
#   createdb -h /tmp wm_verify_copy_fixture
#   psql 'postgresql:///wm_verify_copy_fixture?host=/tmp' -v ON_ERROR_STOP=1 -f backend/db/schema.sql
#   python3 services/roadmap/tools/copy/fixture/generate.py adopt \
#     --database 'postgresql:///wm_verify_copy_fixture?host=/tmp' --seed-demo <build>/windmill_roadmap_seed_demo
#   (cd backend && set -a && . ./.env.example && set +a && unset OPENAI_API_KEY &&
#    PORT=8391 DATABASE_URL='postgresql:///wm_verify_copy_fixture?host=/tmp' <build>/windmill_server) &
#   python3 services/roadmap/tools/copy/fixture/generate.py seed --origin http://127.0.0.1:8391 \
#     --database 'postgresql:///wm_verify_copy_fixture?host=/tmp' --out services/roadmap/tools/copy/fixture
#   lsof -ti tcp:8391 -sTCP:LISTEN | xargs kill; dropdb -h /tmp wm_verify_copy_fixture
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
# - source.sql: the dumped tables' rows as data-only INSERTs, each table's sorted.
#
# The closing account's answers are captured before it closes: the close revokes its sessions and keys, and the server
# refuses them from then on. A refused write stops the run.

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
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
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

DEMO = "t_9e407a96b5330ebe"
ACTIVITY_LIMIT = 500
GET_TREE_PAGE = 4
GALLERY_PAGE = 2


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
NAMELESS = Account(
    id="00000000-0000-4000-8000-00000000000c",
    email="no.name@example.com",
    name="",
    replica="rp_0000000000000000000000000000000c",
    actor="r_nonamephone",
)
RICHARD = Account(
    id="00000000-0000-4000-8000-00000000000d",
    email="richard.roe@example.com",
    name="Richard Roe",
    replica="rp_0000000000000000000000000000000d",
    actor="r_richardroephone",
)
HOUSE = Account(
    id="00000000-0000-4000-8000-00000000d3e0",
    email="house@windmill.invalid",
    name="Windmill",
    replica="rp_0000000000000000000000000000d3e0",
    actor="r_housephone",
)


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


def quoted(text: str) -> str:
    return "'" + text.replace("'", "''") + "'"


def create_account(database: str, account: Account):
    psql(database, f"insert into users (id, email, name, created_at) values "
                   f"('{account.id}', {quoted(account.email)}, {quoted(account.name)}, '2026-01-01T00:00:00Z')")


def sign_in(database: str, account: Account):
    account.session = secrets.token_hex(24)
    token_hash = hashlib.sha256(account.session.encode()).hexdigest()
    expires = int(time.time() * 1000) + 86_400_000
    psql(database, f"insert into sessions (token_hash, user_id, expires_ms) values "
                   f"('{token_hash}', '{account.id}', {expires})")


def connect(server: Server, account: Account, schema: int):
    _, _, minted = server.request("POST", "/v1/mcp-keys", account.session, {"name": "Copy fixture"})
    account.mcp = Mcp(server, minted["token"])
    account.sync = Replica(server, account, schema)


# ── The demo's legacy life: what the pre-engine server left of it, then its adoption ──────────────────────────────────


@dataclass
class LegacyOp:
    seq: int
    actor: str
    op_id: str
    verb: str
    payload: dict
    hlc: str
    created_at: datetime


def legacy_demo_activity() -> list[LegacyOp]:
    # The demo's activity as the pre-engine server logged it, one op a day from 2025-03-01: client op ids, its stamps
    # in `hlc`, actors as it named them ("dev" its owner, "u<n>" a guest, '' the tree itself), and every verb of its
    # algebra, among them the ones the engine burned and payloads the C++ server can no longer decode.
    first = datetime(2025, 3, 1, 9, 0, tzinfo=timezone.utc)
    told = [
        ("dev", "CreateNode", {"id": "harbour-chat", "parentId": "first-aboard", "icon": "", "color": "sky"}),
        ("u3", "RenameNode", {"id": "dream", "label": "Dream of the sea"}),
        ("dev", "SetNodeColor", {"id": "dream", "color": "chartreuse"}),
        ("dev", "SetNodeColor", {"id": "capsize", "color": "sky"}),
        ("dev", "ReorderKinds", {"order": ["learn", "milestone", "build"]}),
        ("u3", "RepositionNode", {"id": "docking", "x": 120, "y": 80}),
        ("", "TransitiveReduction", {}),
        ("", "PruneDangling", {}),
        ("dev", "AnnotateNode", {"id": "forecast", "description": "Check two forecasts before you leave.",
                                 "icon": "cloud"}),
        ("dev", "ReconnectEdge", {"oldFrom": "tacking", "oldTo": "docking", "newFrom": "jibing", "newTo": "docking"}),
        ("dev", "DescribeKind", {"id": "learn", "description": "Drills on the water"}),
        ("dev", "DescribeKind", {"id": "build"}),
        ("dev", "AddKind", {"id": "weather", "hue": "chartreuse", "label": "Weather"}),
        ("dev", "RecolorKind", {"id": "milestone", "hue": "mauve"}),
        ("dev", "Batch", {"commands": [
            {"kind": "RenameNode", "payload": {"id": "jibing", "label": "Gybing"}},
            {"kind": "SetNodeColor", "payload": {"id": "jibing", "color": "chartreuse"}}]}),
        ("u7", "Batch", {"commands": [
            {"kind": "RepositionNode", "payload": {"id": "tacking", "x": 40, "y": 60}},
            {"kind": "RenameNode", "payload": {"id": "tacking", "label": "Tacking upwind"}},
            {"kind": "AddEdge", "payload": {"from": "forecast", "to": "night-sail"}}]}),
    ]
    ops = []
    for seq, (actor, verb, payload) in enumerate(told, start=1):
        created_at = first + timedelta(days=seq - 1)
        stamp_ms = int(created_at.timestamp() * 1000)
        ops.append(LegacyOp(seq=seq, actor=actor, op_id=f"5eed0000-0000-4000-8000-{seq:012d}", verb=verb,
                            payload=payload, hlc=f"{stamp_ms}:0:{actor or 'genesis'}", created_at=created_at))
    return ops


def plant_legacy_demo_activity(database: str) -> list[LegacyOp]:
    # Seqs 1..n, the demo's head at the last: the adoption continues its scope above them, so no engine seq meets one.
    ops = legacy_demo_activity()
    rows = ",\n".join(
        f"('{DEMO}', {op.seq}, {quoted(op.actor)}, {quoted(op.op_id)}, {quoted(op.verb)}, "
        f"{quoted(json.dumps(op.payload))}::jsonb, {quoted(op.hlc)}, {quoted(op.created_at.isoformat())})"
        for op in ops)
    psql(database, f"insert into tree_ops (tree_id, seq, actor_id, op_id, kind, payload, hlc, created_at) values\n{rows};"
                   f"update trees set head_seq = {ops[-1].seq}, created_at = '2025-02-01T00:00:00Z', "
                   f"updated_at = {quoted(ops[-1].created_at.isoformat())} where id = '{DEMO}'")
    return ops


def adopt_the_demo(database: str, seed_demo: Path):
    finished = subprocess.run([str(seed_demo)], capture_output=True, text=True,
                              env={**os.environ, "DATABASE_URL": database, "SENTRY_DSN": ""})
    if finished.returncode != 0:
        raise Refused(f"windmill_roadmap_seed_demo exited {finished.returncode}: {finished.stdout}{finished.stderr}")
    verdict = json.loads(finished.stdout)
    if verdict["verdict"] != "seeded":
        raise Refused(f"windmill_roadmap_seed_demo did not adopt the demo: {finished.stdout}")
    print(finished.stdout, end="")


# ── Roadmaps written through the server's doors ───────────────────────────────────────────────────────────────────────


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


def plant_bowline_subtree(john: Account, knots: str) -> str:
    bowline = john.mcp.write("roadmap_create_subtree", "john-bowline-subtree",
                             {"treeId": knots, "nodeId": "tie-a-bowline"})["subtree"]["id"]
    john.mcp.write("roadmap_import_subgraph", "john-bowline-steps", {"treeId": bowline, "nodes": [
        {"id": "tie-it-slowly", "label": "Tie it slowly", "kind": "learn"},
        {"id": "tie-it-one-handed", "label": "Tie it one-handed", "kind": "build", "prerequisites": ["tie-it-slowly"]},
        {"id": "tie-it-behind-your-back", "label": "Tie it behind your back", "kind": "build",
         "prerequisites": ["tie-it-slowly"]},
        {"id": "tie-it-blindfolded", "label": "Tie it blindfolded", "kind": "milestone",
         "prerequisites": ["tie-it-one-handed", "tie-it-behind-your-back"]},
        {"id": "teach-a-friend", "label": "Teach a friend", "kind": "milestone",
         "prerequisites": ["tie-it-blindfolded"]},
    ]})
    return bowline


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


def plant_make_tomato_sauce(jane: Account, grow_tomatoes: str) -> str:
    # The roadmap a step of Grow tomatoes opens through its overlay pointer, deleted later so the pointer opens a dead
    # tree.
    tree = jane.mcp.write("roadmap_create_tree", "jane-plant-make-tomato-sauce",
                          {"title": "Make tomato sauce"})["treeId"]
    jane.mcp.write("roadmap_import_subgraph", "jane-make-tomato-sauce-steps", {"treeId": tree, "nodes": [
        {"id": "peel-the-tomatoes", "label": "Peel the tomatoes", "kind": "build"},
        {"id": "simmer", "label": "Simmer", "kind": "build", "prerequisites": ["peel-the-tomatoes"]},
    ]})
    jane.mcp.write("roadmap_create_node", "jane-cook-a-sauce", {
        "treeId": grow_tomatoes, "id": "cook-a-sauce", "label": "Cook a sauce", "kind": "milestone",
        "prerequisites": ["harvest"], "opens": tree})
    return tree


def plant_learn_to_cook(jane: Account) -> str:
    # A legend at the kind cap: six alive kinds, a seventh refused, and one removed kind's row beside them.
    legend = [
        {"id": "knife", "hue": "brick", "label": "Knife work"},
        {"id": "heat", "hue": "terracotta", "label": "Heat"},
        {"id": "sauce", "hue": "olive", "label": "Sauces"},
        {"id": "bake", "hue": "gold", "label": "Baking"},
        {"id": "plating", "hue": "plum", "label": "Plating"},
        {"id": "milestone", "hue": "sky", "label": "Milestone", "description": "A meal worth sharing"},
    ]
    tree = jane.mcp.write("roadmap_create_tree", "jane-plant-learn-to-cook",
                          {"title": "Learn to cook", "kinds": legend})["treeId"]
    jane.mcp.write("roadmap_remove_kind", "jane-remove-plating-kind", {"treeId": tree, "id": "plating"})
    jane.mcp.write("roadmap_add_kind", "jane-add-tasting-kind", {
        "treeId": tree, "id": "tasting", "hue": "plum", "label": "Tasting", "description": "Season as you go"})
    jane.mcp.write("roadmap_import_subgraph", "jane-learn-to-cook-steps", {"treeId": tree, "nodes": [
        {"id": "chop-an-onion", "label": "Chop an onion", "kind": "knife"},
        {"id": "sear-a-steak", "label": "Sear a steak", "kind": "heat"},
        {"id": "make-a-roux", "label": "Make a roux", "kind": "sauce", "prerequisites": ["chop-an-onion"]},
        {"id": "bake-a-pie", "label": "Bake a pie", "kind": "bake"},
        {"id": "season-to-taste", "label": "Season to taste", "kind": "tasting"},
        {"id": "cook-dinner-for-four", "label": "Cook dinner for four", "kind": "milestone",
         "prerequisites": ["sear-a-steak", "make-a-roux", "bake-a-pie", "season-to-taste"]},
    ]})

    try:
        jane.mcp.write("roadmap_add_kind", "jane-add-a-seventh-kind",
                       {"treeId": tree, "id": "grill", "hue": "brick", "label": "Grilling"})
    except Refused:
        return tree
    raise Refused(f"the C++ server took a seventh alive kind in Learn to cook ({tree}); its cap is 6")


def plant_learn_to_juggle(nameless: Account) -> str:
    tree = nameless.mcp.write("roadmap_create_tree", "nameless-plant-learn-to-juggle",
                              {"title": "Learn to juggle"})["treeId"]
    nameless.mcp.write("roadmap_import_subgraph", "nameless-learn-to-juggle-steps", {"treeId": tree, "nodes": [
        {"id": "toss-one-ball", "label": "Toss one ball", "kind": "learn"},
        {"id": "exchange-two-balls", "label": "Exchange two balls", "kind": "learn", "prerequisites": ["toss-one-ball"]},
        {"id": "cascade-three-balls", "label": "Cascade three balls", "kind": "build",
         "prerequisites": ["exchange-two-balls"]},
        {"id": "juggle-for-a-minute", "label": "Juggle for a minute", "kind": "milestone",
         "prerequisites": ["cascade-three-balls"]},
        {"id": "juggle-at-a-party", "label": "Juggle at a party", "kind": "milestone",
         "prerequisites": ["juggle-for-a-minute"]},
    ]})
    nameless.mcp.write("roadmap_update_nodes", "nameless-mark-toss-one-ball", {"treeId": tree, "updates": [
        {"nodeId": "toss-one-ball", "status": "complete"}]})
    return tree


def plant_paint_the_fence(richard: Account) -> str:
    tree = richard.mcp.write("roadmap_create_tree", "richard-plant-paint-the-fence",
                             {"title": "Paint the fence"})["treeId"]
    richard.mcp.write("roadmap_import_subgraph", "richard-paint-the-fence-steps", {"treeId": tree, "nodes": [
        {"id": "sand-the-boards", "label": "Sand the boards", "kind": "build"},
        {"id": "prime-the-wood", "label": "Prime the wood", "kind": "build", "prerequisites": ["sand-the-boards"]},
        {"id": "first-coat", "label": "First coat", "kind": "build", "prerequisites": ["prime-the-wood"]},
        {"id": "second-coat", "label": "Second coat", "kind": "build", "prerequisites": ["first-coat"]},
        {"id": "admire-the-fence", "label": "Admire the fence", "kind": "milestone", "prerequisites": ["second-coat"]},
    ]})
    richard.mcp.write("roadmap_update_nodes", "richard-mark-sand-the-boards", {"treeId": tree, "updates": [
        {"nodeId": "sand-the-boards", "status": "complete"}]})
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


def edit_the_demo(house: Account):
    # One engine deed on the adopted demo, logged above the legacy activity.
    house.mcp.write("roadmap_update_nodes", "house-rename-dream", {"treeId": DEMO, "updates": [
        {"nodeId": "dream", "label": "Dream about sailing"}]})


def mark_progress_through_mcp(john: Account, jane: Account, trees: dict):
    john.mcp.write("roadmap_update_nodes", "john-mark-learn-to-sail", {"treeId": trees["learn_to_sail"], "updates": [
        {"nodeId": "wear-a-life-jacket", "status": "complete"},
        {"nodeId": "rig-the-boat", "status": "complete"},
        {"nodeId": "sail-solo", "status": "complete", "outOfOrder": True}]})
    john.mcp.write("roadmap_update_nodes", "john-mark-knots", {"treeId": trees["knots"], "updates": [
        {"nodeId": "tie-a-cleat-hitch", "status": "complete"}]})
    john.mcp.write("roadmap_update_nodes", "john-mark-tie-it-slowly", {"treeId": trees["bowline"], "updates": [
        {"nodeId": "tie-it-slowly", "status": "complete"}]})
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
    jane.mcp.write("roadmap_update_nodes", "jane-mark-chop-an-onion", {"treeId": trees["learn_to_cook"], "updates": [
        {"nodeId": "chop-an-onion", "status": "complete"}]})


def mark_progress_through_sync(jane: Account, grow_tomatoes: str):
    stamp = jane.sync.stamp()
    jane.sync.push(f"self/overlay/{grow_tomatoes}", [
        {"t": "progress", "id": "buy-seeds", "f": {"mark": [{"status": "complete", "outOfOrder": False}, stamp]}}])


def publish_through_sync(owner: Account, tree: str):
    owner.sync.push(f"tree/{tree}", [
        {"t": "meta", "id": "meta", "f": {"visibility": ["public", owner.sync.stamp()]}}])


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


def write_rich_coach_messages(john: Account, knots: str):
    # One conversation holding every message variant the registry admits: pictures sent and kept on the device, a
    # coach answer with calls, receipts and a pending proposal, a refusal, a failure, a truncated answer, an
    # interrupted one and one still running, and a write the server refused.
    stamp = john.sync.stamp()
    at = int(stamp.split(":")[0])
    thread = ["coachThreadKnots", stamp]

    def message(message_id: str, role: str, offset: int, fields: dict) -> dict:
        registers = {name: [value, stamp] for name, value in fields.items()}
        return {"t": "coachMessage", "id": message_id, "born": stamp, "life": ["alive", stamp],
                "f": {"threadId": thread, "role": [role, stamp], "replica": [john.replica, stamp],
                      "at": [at + offset, stamp], **registers}}

    john.sync.push("self/roadmap", [
        {"t": "coachThread", "id": "coachThreadKnots", "born": stamp, "life": ["alive", stamp],
         "f": {"treeId": [knots, stamp], "stepId": ["tie-a-bowline", stamp], "title": ["Check my bowline", stamp]}},
        message("coachMessageKnotsPhoto", "person", 0, {
            "text": "Is this bowline tied right?", "state": "completed",
            "pictures": [{"id": "pictureBowline01", "mediaType": "image/jpeg"}]}),
        message("coachMessageKnotsLocalPhoto", "person", 1, {
            "text": "And this cleat hitch?", "state": "completed",
            "pictures": [{"id": "pictureCleatHitch02", "mediaType": "image/heic", "localOnly": True}]}),
        message("coachMessageKnotsAnswer", "coach", 2, {
            "text": "The bowline is right. Add a figure eight to stop the rope running out.",
            "state": "completed", "proposalId": "coachProposalKnots",
            "calls": [{"tool": "roadmap_get_tree", "arguments": {"treeId": knots}},
                      {"tool": "roadmap_create_node", "arguments": {"treeId": knots, "label": "Tie a figure eight"}}],
            "receipts": [{"tool": "roadmap_get_tree", "ok": True},
                         {"tool": "roadmap_create_node", "ok": False, "code": "awaiting-review"}]}),
        message("coachMessageKnotsDeclined", "coach", 3, {
            "text": "", "state": "declined", "refusal": "off-topic"}),
        message("coachMessageKnotsFailed", "coach", 4, {
            "text": "", "state": "failed", "refusal": "service-unavailable"}),
        message("coachMessageKnotsTruncated", "coach", 5, {
            "text": "Start with the bowline, then the clove hitch, then", "state": "stopped", "truncated": True}),
        message("coachMessageKnotsInterrupted", "coach", 6, {
            "text": "The reef knot joins two ends of", "state": "interrupted", "truncated": True}),
        message("coachMessageKnotsRunning", "coach", 7, {"text": "Let me look at"}),
        {"t": "coachProposal", "id": "coachProposalKnots", "born": stamp, "life": ["alive", stamp],
         "f": {"treeId": [knots, stamp], "threadId": thread, "messageId": ["coachMessageKnotsAnswer", stamp],
               "base": [{"seq": 3}, stamp], "changes": [[{"op": "createNode", "label": "Tie a figure eight"}], stamp]}},
        {"t": "coachWriteFate", "id": "coachWriteFateKnots", "born": stamp, "life": ["alive", stamp],
         "f": {"messageId": ["coachMessageKnotsAnswer", stamp], "receipt": [1, stamp], "fate": ["refused", stamp],
               "code": ["step-not-found", stamp]}},
    ])


def fork(server: Server, reader: Account, source: str, request_id: str) -> str:
    _, _, forked = server.request("POST", f"/v1/trees/{source}/fork", reader.session, {"requestId": request_id})
    return forked["data"]["id"]


def delete_tree(owner: Account, tree: str, request_id: str):
    owner.mcp.write("roadmap_delete_tree", request_id, {"treeId": tree})


def close_account(server: Server, account: Account):
    server.request("DELETE", "/v1/me", account.session, {"account": account.id})
    try:
        server.request("GET", "/v1/me", account.session)
    except Refused:
        return
    raise Refused(f"the C++ server still takes {account.email}'s session after closing the account")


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


# ── Captures: the C++ server's answers as each owner reads them ───────────────────────────────────────────────────────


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


def read_get_tree_fields(account: Account) -> tuple[list, list]:
    listed = account.mcp.rpc("tools/list", {})["tools"]
    [get_tree] = [tool for tool in listed if tool["name"] == "roadmap_get_tree"]
    properties = get_tree["inputSchema"]["properties"]
    return properties["fields"]["items"]["enum"], properties["kindFields"]["items"]["enum"]


def read_list_trees_arguments(account: Account) -> dict:
    listed = account.mcp.rpc("tools/list", {})["tools"]
    [list_trees] = [tool for tool in listed if tool["name"] == "roadmap_list_trees"]
    offered = set(list_trees["inputSchema"].get("properties", {}))
    if offered - {"limit", "cursor"}:
        raise Refused(f"roadmap_list_trees offers arguments the fixture does not send: {sorted(offered)}")
    return {"limit": 2} if "limit" in offered else {}


def tool_pages(account: Account, tool: str, arguments: dict) -> list:
    pages = [account.mcp.call(tool, arguments)]
    while "nextCursor" in pages[-1]:
        pages.append(account.mcp.call(tool, {**arguments, "cursor": pages[-1]["nextCursor"]}))
    return pages


def gallery_pages(server: Server, bearer: str | None) -> list:
    _, _, page = server.request("GET", f"/v1/gallery?limit={GALLERY_PAGE}", bearer)
    pages = [page]
    while "nextCursor" in pages[-1]:
        cursor = urllib.parse.quote(pages[-1]["nextCursor"], safe="")
        _, _, page = server.request("GET", f"/v1/gallery?limit={GALLERY_PAGE}&cursor={cursor}", bearer)
        pages.append(page)
    return pages


def owned_alive_trees(database: str, owner: Account) -> list[str]:
    return psql(database, f"select substr(key, 6) from sync_scopes where kind = 'tree' and state = 'alive' "
                          f"and owner = '{owner.id}' order by key").split()


def capture_owner(server: Server, database: str, owner: Account, answers: Answers):
    node_fields, kind_fields = read_get_tree_fields(owner)
    for tree in owned_alive_trees(database, owner):
        arguments = {"treeId": tree, "fields": node_fields, "kindFields": kind_fields, "includeEdges": True,
                     "includeGuides": True, "limit": GET_TREE_PAGE}
        answers.get_tree[tree] = tool_pages(owner, "roadmap_get_tree", arguments)
        answers.get_tree_arguments[tree] = arguments

        _, _, activity = server.request("GET", f"/v1/trees/{tree}/activity?since=0&limit={ACTIVITY_LIMIT}",
                                        owner.session)
        if len(activity["events"]) >= ACTIVITY_LIMIT:
            raise Refused(f"the activity of {tree} holds {ACTIVITY_LIMIT} events; one page may not hold it whole")
        answers.activity[tree] = activity

    arguments = read_list_trees_arguments(owner)
    answers.list_trees[owner.id] = tool_pages(owner, "roadmap_list_trees", arguments)
    answers.list_trees_arguments[owner.id] = arguments
    answers.gallery[owner.id] = gallery_pages(server, owner.session)


def check_every_alive_tree_captured(database: str, answers: Answers):
    alive = set(psql(database, "select substr(key, 6) from sync_scopes where kind = 'tree' and state = 'alive'").split())
    missed = alive - set(answers.get_tree)
    if missed:
        raise Refused(f"no owner the fixture signs in owns the alive trees {sorted(missed)}")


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


def adopt(args) -> int:
    if psql(args.database, f"select 1 from roadmap_trees where id = '{DEMO}'").strip():
        raise Refused("the demo is adopted already; run adopt against a fresh database")

    ops = plant_legacy_demo_activity(args.database)
    adopt_the_demo(args.database, args.seed_demo)
    print(json.dumps({"demo": DEMO, "legacyOps": len(ops)}, indent=2))
    return 0


def seed(args) -> int:
    if not psql(args.database, f"select 1 from roadmap_trees where id = '{DEMO}'").strip():
        raise Refused("the demo is not adopted; run generate.py adopt before the server starts")

    server = Server(args.origin)
    schema = sync_schema()
    for account in (JOHN, JANE, NAMELESS, RICHARD):
        create_account(args.database, account)
    for account in (JOHN, JANE, NAMELESS, RICHARD, HOUSE):
        sign_in(args.database, account)
        connect(server, account, schema)

    trees = {"demo": DEMO, "learn_to_sail": plant_learn_to_sail(JOHN)}
    trees["knots"], trees["navigation"] = plant_learn_to_sail_subtrees(JOHN, trees["learn_to_sail"])
    trees["bowline"] = plant_bowline_subtree(JOHN, trees["knots"])
    trees["run_a_marathon"] = plant_run_a_marathon(JOHN)
    trees["bake_bread"] = plant_bake_bread(JOHN)
    trees["grow_tomatoes"] = plant_grow_tomatoes(JANE)
    trees["make_tomato_sauce"] = plant_make_tomato_sauce(JANE, trees["grow_tomatoes"])
    trees["learn_to_cook"] = plant_learn_to_cook(JANE)
    trees["learn_to_juggle"] = plant_learn_to_juggle(NAMELESS)
    trees["paint_the_fence"] = plant_paint_the_fence(RICHARD)

    edit_learn_to_sail(JOHN, trees["learn_to_sail"], trees["run_a_marathon"])
    edit_the_demo(HOUSE)
    publish_through_sync(JOHN, trees["learn_to_sail"])
    publish_through_sync(JOHN, trees["bake_bread"])
    publish_through_sync(NAMELESS, trees["learn_to_juggle"])
    publish_through_sync(RICHARD, trees["paint_the_fence"])
    mark_progress_through_mcp(JOHN, JANE, trees)
    mark_progress_through_sync(JANE, trees["grow_tomatoes"])
    write_step_workspace(JOHN, trees["learn_to_sail"])
    write_coach_conversations(JOHN, trees["learn_to_sail"], trees["bake_bread"])
    write_rich_coach_messages(JOHN, trees["knots"])

    trees["jane_learn_to_sail"] = fork(server, JANE, trees["learn_to_sail"], "jane-fork-learn-to-sail")
    trees["jane_bake_bread"] = fork(server, JANE, trees["bake_bread"], "jane-fork-bake-bread")
    publish_through_sync(JANE, trees["jane_learn_to_sail"])
    publish_through_sync(JANE, trees["jane_bake_bread"])
    delete_tree(JOHN, trees["bake_bread"], "john-delete-bake-bread")
    delete_tree(JANE, trees["make_tomato_sauce"], "jane-delete-make-tomato-sauce")

    answers = Answers()
    capture_owner(server, args.database, RICHARD, answers)
    close_account(server, RICHARD)
    for owner in (JOHN, JANE, NAMELESS, HOUSE):
        capture_owner(server, args.database, owner, answers)
    answers.gallery["anonymous"] = gallery_pages(server, None)
    check_every_alive_tree_captured(args.database, answers)

    args.out.mkdir(parents=True, exist_ok=True)
    answers.write(args.out)
    dump_source(args.database, args.out)
    print(json.dumps(trees, indent=2))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Seed a C++ backend and write the roadmap copy tool's fixture.")
    phases = parser.add_subparsers(dest="phase", required=True)

    adopting = phases.add_parser("adopt", help="the demo's legacy activity and its adoption, before the server starts")
    adopting.add_argument("--database", required=True)
    adopting.add_argument("--seed-demo", required=True, type=Path)
    adopting.set_defaults(run=adopt)

    seeding = phases.add_parser("seed", help="roadmaps through the running server's doors, the captures and the dump")
    seeding.add_argument("--origin", required=True)
    seeding.add_argument("--database", required=True)
    seeding.add_argument("--out", required=True, type=Path)
    seeding.set_defaults(run=seed)

    args = parser.parse_args()
    return args.run(args)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as refusal:
        print(f"generate.py: {refusal}", file=sys.stderr)
        sys.exit(1)
