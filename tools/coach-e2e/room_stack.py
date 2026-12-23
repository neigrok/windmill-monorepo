#!/usr/bin/env python3
# Roadmap Coach on the local stack (tools/local-stack) for a phone's suite or the web's: the stack with a provider it plays,
# and an account holding *Learn to sail* and two conversations about it, then the suite the command file names, or with
# none it serves until it is stopped.
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import threading

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack  # noqa: E402


WORDS = json.loads((ROOT / "packages/api-contract/roadmap/coach/first-content.json").read_text())


def texts(body):
    content = body["messages"][0]["content"]
    return [block.get("text", "") for block in content if block.get("type") == "text"]


# What the part of the first content under this lead tells, none where no part is.
def told(parts, lead):
    return next((json.loads(part[len(lead):]) for part in parts if part.startswith(lead)), None)


# What each call the turn has made was answered, in order.
def results(body):
    return [block["content"] for message in body["messages"][1:] if message["role"] == "user" and isinstance(message.get("content"), list)
            for block in message["content"] if block.get("type") == "tool_result"]


# Anthropic's streaming Messages API. About one roadmap it reads that roadmap first, as the model does, and then plays a
# story by the question the first content ends with: "add a subtask: <words>" calls update_node on the step the
# conversation is about, or the roadmap's first; asked from the New step form, whose draft the first content holds after
# the setting, any question calls draft_step, filling the draft's description, kind and what it requires; anything else
# answers in words.
class Provider(http.server.BaseHTTPRequestHandler):

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path.endswith("count_tokens"):
            return self.json({"input_tokens": 10})
        parts = texts(body)
        question = parts[-1] if parts else ""
        answers = results(body)
        self.server.stack.log("provider", "round", "answered" if answers else "first")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        self.events([{"type": "message_start", "message": {"id": "msg_local", "role": "assistant", "content": [],
            "usage": {"input_tokens": 10, "output_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}}])
        setting = told(parts, WORDS["setting"]["roadmap"]) or {}
        draft = told(parts, WORDS["draftLead"])
        tree = setting.get("roadmap", {}).get("id")
        if tree and not answers:
            return self.tool("get_tree", {"treeId": tree})
        read = json.loads(answers[0]) if tree else {}
        steps = read.get("steps", [])
        answered = len(answers) > (1 if tree else 0)
        if draft is not None and not answered:
            wind = next((line["id"] for line in steps if line.get("label") == "Read the wind"), "")
            learn = next((kind["id"] for kind in read.get("tree", {}).get("kinds", []) if kind.get("label") == "Learn"), "learn")
            return self.tool("draft_step", {"treeId": draft["treeId"], "description": "How to reduce sail area safely in stronger wind.",
                                            "kind": learn, "requires": [wind]})
        subtask = re.search(r"add a subtask:\s*(.+)", question, re.IGNORECASE)
        if subtask and not answered:
            step = (setting.get("step") or (steps[0] if steps else {})).get("id", "")
            words = subtask.group(1).strip()
            return self.tool("update_node", {"treeId": tree, "nodeId": step, "subtasks": [words[:1].upper() + words[1:]]})
        if answered:
            return self.stop("end_turn", closed=True)
        frontier = [line["label"] for line in steps if line.get("state") == "available"]
        self.text(" ".join(frontier[:2]) + " are open now." if frontier else "Start at the top.")
        self.stop("end_turn")

    def text(self, words):
        self.events([{"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
                     {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": words}}])

    def tool(self, name, arguments):
        self.events([{"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "toolu_" + secrets.token_hex(6), "name": name, "input": {}}},
                     {"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": json.dumps(arguments)}},
                     {"type": "content_block_stop", "index": 0}])
        self.stop("tool_use", closed=True)

    def stop(self, reason, closed=False):
        if not closed:
            self.events([{"type": "content_block_stop", "index": 0}])
        self.events([{"type": "message_delta", "delta": {"stop_reason": reason}, "usage": {"output_tokens": 10}}, {"type": "message_stop"}])

    def events(self, events):
        for event in events:
            self.wfile.write(("event: " + event["type"] + "\ndata: " + json.dumps(event) + "\n\n").encode())
            self.wfile.flush()

    def json(self, value):
        data = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


# The longest a script of the stack runs; each ends itself within it.
SCRIPT_SECONDS = 150


# A script the stack could not run, its cause in words a suite's test fails with.
class ScriptFailed(Exception):
    pass


class RoomStack(LocalStack):
    def __init__(self, args):
        super().__init__(args)
        self.account = Account("room-" + secrets.token_hex(4) + "@example.com")
        self.guard = threading.Condition()
        self.closing = False

    def start(self, owners=()):
        self.serve(Provider, "provider")
        super().start([self.account.email, *owners], {"AI_ANTHROPIC_KEY": "local-fixture", "AI_ANTHROPIC_URL": "http://" + self.address("provider")})
        self.sign_in(self.account)
        self.account.write(self.session_file)
        if not self.seed(self.session_file, [], self.scratch / "seed.log"):
            raise SystemExit("the browser could not seed the account; see " + str(self.scratch / "seed.log"))

    # A browser of the session's account that seeds Coach's conversations, or with `read-back` reads the proposal the phone
    # applied: whether it ran clean.
    def seed(self, session, arguments, path):
        with path.open("a") as log:
            code, said = self.script("tools/coach-e2e/room_seed.mjs", arguments, {"WM_COACH_E2E_SESSION": str(session)}, log)
            log.write(said)
        return code == 0

    # A node script of the repository run to its end against roadmap's service, its errors to `log`: its exit code and what it
    # printed. It runs in a process group of its own, which a closing stack stops with its other processes and which is
    # stopped the same way once it runs past SCRIPT_SECONDS; none starts once the stack is closing.
    def script(self, path, arguments, env, log):
        with self.guard:
            if self.closing:
                raise ScriptFailed("the stack is closing")
            process = subprocess.Popen(["node", str(ROOT / path), *arguments], cwd=ROOT, stdout=subprocess.PIPE, stderr=log, text=True,
                                       env={**os.environ, "WM_STACK_ROADMAP": "http://" + self.address("roadmap") + "/roadmap", **env},
                                       start_new_session=True)
            self.processes.append(process)
        try:
            said, _ = process.communicate(timeout=SCRIPT_SECONDS)
        except subprocess.TimeoutExpired:
            self.halt([process])
            process.communicate()
            raise ScriptFailed(path + " ran past " + str(SCRIPT_SECONDS) + " s; its log is " + log.name)
        return process.returncode, said

    # No script starts once the stack is closing, so every one running is among the processes its close stops.
    def close(self):
        with self.guard:
            self.closing = True
        super().close()

    # What the run leaves to judge it by.
    def evidence(self):
        names = [event["name"] for event in self.events]
        coach = sorted(name for name in set(names) if name.startswith(("roadmap_coach_", "roadmap_proposal_")))
        return {**self.exposed(), "errors": self.errors(), "passesSigned": (self.scratch / "server.log").read_text(errors="replace").count("ai.pass.sign"),
                "calls": sum(1 for request in self.requests if request.startswith("PUT /v1/calls/")),
                "requests": len(self.requests), "coachEvents": {name: names.count(name) for name in coach}}


def main():
    args = LocalStack.arguments("wm_stack_room_", 1500).parse_args()
    LocalStack.stop_on_signals()
    stack = RoomStack(args)
    read_back, code = False, 1
    try:
        stack.start()
        code = stack.run({"WM_COACH_E2E_SERVER": stack.origin, "WM_COACH_E2E_SESSION": str(stack.session_file), "WM_COACH_E2E_EMAIL": stack.account.email,
                          **({"WM_COACH_E2E_WEB": stack.origin} if stack.web else {})})
        if args.command_file:
            read_back = stack.seed(stack.session_file, ["read-back"], stack.scratch / "seed.log")
    finally:
        stack.close()

    evidence = {**stack.evidence(), "browserReadsApplied": read_back}
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit", code, json.dumps(evidence))
    proposed = all(evidence["coachEvents"].get(name, 0) > 0 for name in ("roadmap_proposal_review_opened", "roadmap_proposal_decided"))
    exposed = evidence["leaks"] or evidence["logged"]
    if exposed or args.command_file and not (evidence["passesSigned"] and read_back and proposed):
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
