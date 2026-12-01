#!/usr/bin/env python3
# Roadmap Coach on the local stack (tools/local-stack) for a phone's suite: the backend signing passes and serving roadmap
# through the sync engine, the AI service, a provider the stack plays and one origin in front, then the suite the command
# file names.
import argparse
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, Origin  # noqa: E402


def texts(body):
    content = body["messages"][0]["content"]
    return [block.get("text", "") for block in content if block.get("type") == "text"]


# Anthropic's streaming Messages API, playing a story by the question the round's first content ends with: "add a subtask:
# <words>" calls update_node on the step the conversation is about, or the roadmap's first; asked from the New step form,
# whose draft the first content holds after the context, any question calls draft_step, filling the draft's description,
# kind and what it requires; anything else answers in words.
class Provider(http.server.BaseHTTPRequestHandler):

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path.endswith("count_tokens"):
            return self.json({"input_tokens": 10})
        parts = texts(body)
        question = parts[-1] if parts else ""
        answered = any(message["role"] == "user" and any(block.get("type") == "tool_result" for block in message["content"])
                       for message in body["messages"][1:] if isinstance(message.get("content"), list))
        self.server.stack.log("provider", "round", "answered" if answered else "first")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        self.events([{"type": "message_start", "message": {"id": "msg_local", "role": "assistant", "content": [],
            "usage": {"input_tokens": 10, "output_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}}])
        told = [json.loads(part.split("\n", 1)[1]) for part in parts if "\n{" in part]
        context = next(iter(told), {})
        draft = next((part for part in told if "requires" in part), None)
        steps = context.get("steps", [])
        if draft is not None and not answered:
            wind = next((line["id"] for line in steps if line.get("label") == "Read the wind"), "")
            learn = next((kind["id"] for kind in context.get("tree", {}).get("kinds", []) if kind.get("label") == "Learn"), "learn")
            return self.tool("draft_step", {"treeId": draft["treeId"], "description": "How to reduce sail area safely in stronger wind.",
                                            "kind": learn, "requires": [wind]})
        subtask = re.search(r"add a subtask:\s*(.+)", question, re.IGNORECASE)
        if subtask and not answered:
            step = (context.get("step") or (steps[0] if steps else {})).get("id", "")
            words = subtask.group(1).strip()
            return self.tool("update_node", {"treeId": context.get("tree", {}).get("id", ""), "nodeId": step,
                                             "subtasks": [words[:1].upper() + words[1:]]})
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


class RoomStack(LocalStack):
    def __init__(self, args):
        super().__init__(args.scratch, args.database_prefix, args.backend_binary, args.ai_binary, args.ports)
        self.args = args
        self.backend_port, self.ai_port, self.provider_port, self.internal_port, self.origin_port = args.ports
        self.account = Account("room-" + secrets.token_hex(4) + "@example.com")

    def start(self):
        self.serve(Provider, self.provider_port)
        self.serve(Origin, self.origin_port)
        self.start_backend(self.backend_port, "http://127.0.0.1:" + str(self.origin_port), [self.account.email],
                           ["gym.coach", "roadmap.coach"], {"ROADMAP_ENGINE_ENABLED": "1"})
        self.sign_in(self.account)
        self.start_ai(self.ai_port, self.internal_port, {"AI_ANTHROPIC_KEY": "local-fixture",
                      "AI_ANTHROPIC_URL": "http://127.0.0.1:" + str(self.provider_port)})
        self.account.write(self.session_file)
        with (self.scratch / "seed.log").open("w") as log:
            seeded = subprocess.run(["node", str(ROOT / "tools/coach-e2e/room_seed.mjs")], env={**os.environ, "PORT": str(self.backend_port),
                                    "WM_COACH_E2E_SESSION": str(self.session_file)}, stdout=log, stderr=subprocess.STDOUT, timeout=150)
        if seeded.returncode != 0:
            raise SystemExit("the browser could not seed the account; see " + str(self.scratch / "seed.log"))

    # Once the suite has run, a second browser of the account reads by sync the proposal the phone applied; a read that runs
    # past its time read nothing.
    def read_back(self):
        with (self.scratch / "seed.log").open("a") as log:
            try:
                read = subprocess.run(["node", str(ROOT / "tools/coach-e2e/room_seed.mjs"), "read-back"], env={**os.environ, "PORT": str(self.backend_port),
                                      "WM_COACH_E2E_SESSION": str(self.session_file)}, stdout=log, stderr=subprocess.STDOUT, timeout=150)
            except subprocess.TimeoutExpired:
                log.write("the read-back ran past its time\n")
                return False
        return read.returncode == 0

    def evidence(self):
        backend = (self.scratch / "backend.log").read_text(errors="replace")
        ai = (self.scratch / "ai.log").read_text(errors="replace")
        names = [event["name"] for event in self.events]
        coach = sorted(name for name in set(names) if name.startswith(("roadmap_coach_", "roadmap_proposal_")))
        return {"leaks": self.leaks, "sessionLogged": self.account.token in backend or self.account.token in ai,
                "passesSigned": backend.count("ai.pass.sign"), "calls": sum(1 for request in self.requests if request.startswith("PUT /v1/calls/")),
                "requests": len(self.requests), "coachEvents": {name: names.count(name) for name in coach}}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend-binary", type=Path, required=True)
    parser.add_argument("--ai-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--command-file", type=Path, required=True, help="the suite's command, a JSON argv array")
    parser.add_argument("--client-cwd", type=Path, default=ROOT)
    parser.add_argument("--database-prefix", default="wm_coach_room_")
    parser.add_argument("--ports", type=int, nargs=5, default=[8302, 8303, 8304, 8305, 8306],
                        help="backend, AI service, provider, AI service internal, the phone's origin")
    parser.add_argument("--suite-seconds", type=int, default=1500)
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = RoomStack(args)
    read_back, code = False, 1
    try:
        stack.start()
        code = stack.run_suite(args.command_file, args.client_cwd, {
            "WM_COACH_E2E_SERVER": "http://127.0.0.1:" + str(stack.origin_port), "WM_COACH_E2E_SESSION": str(stack.session_file),
            "WM_COACH_E2E_EMAIL": stack.account.email}, args.suite_seconds)
        read_back = stack.read_back()
    finally:
        stack.close()
    evidence = {**stack.evidence(), "browserReadsApplied": read_back}
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit", code, json.dumps(evidence))
    proposed = all(evidence["coachEvents"].get(name, 0) > 0 for name in ("roadmap_proposal_review_opened", "roadmap_proposal_decided"))
    if evidence["leaks"] or evidence["sessionLogged"] or not evidence["passesSigned"] or not evidence["browserReadsApplied"] or not proposed:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
