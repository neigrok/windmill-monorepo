#!/usr/bin/env python3
# Roadmap Coach on the local stack (tools/local-stack) for a phone's suite or the web's: the backend signing passes and
# serving roadmap through the sync engine, the AI service, a provider the stack plays and one origin in front, a built web
# app on an origin of its own where one is given, then the suite the command file names, or with none it serves until it
# is stopped.
import argparse
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, Origin, status  # noqa: E402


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


class RoomStack(LocalStack):
    def __init__(self, args):
        super().__init__(args.scratch, args.database_prefix, args.backend_binary, args.ai_binary, args.ports)
        self.args = args
        self.backend_port, self.ai_port, self.provider_port, self.internal_port, self.origin_port = args.ports
        self.account = Account("room-" + secrets.token_hex(4) + "@example.com")
        # A browser's cookie is believed only under its page's origin, so the web origin is the app's and both are allowed.
        self.web_origin = "http://127.0.0.1:" + str(args.web_port) if args.web_root else None
        # Every pass signed and every installation issued through the origin, kept to search the logs for.
        self.passes, self.credentials = set(), set()

    def start(self):
        origin = "http://127.0.0.1:" + str(self.origin_port)
        self.serve(Provider, self.provider_port)
        self.serve(Origin, self.origin_port)
        self.start_backend(self.backend_port, self.web_origin or origin, [self.account.email], ["gym.coach", "roadmap.coach"],
                           {"WINDMILL_ALLOWED_ORIGINS": ",".join(filter(None, [self.web_origin, origin]))})
        self.sign_in(self.account)
        self.start_ai(self.ai_port, self.internal_port, {"AI_ANTHROPIC_KEY": "local-fixture",
                      "AI_ANTHROPIC_URL": "http://127.0.0.1:" + str(self.provider_port)})
        self.account.write(self.session_file)
        with (self.scratch / "seed.log").open("w") as log:
            seeded = subprocess.run(["node", str(ROOT / "tools/coach-e2e/room_seed.mjs")], env={**os.environ, "PORT": str(self.backend_port),
                                    "WM_COACH_E2E_SESSION": str(self.session_file)}, stdout=log, stderr=subprocess.STDOUT, timeout=150)
        if seeded.returncode != 0:
            raise SystemExit("the browser could not seed the account; see " + str(self.scratch / "seed.log"))
        if self.web_origin:
            web = self.start_process(["node", str(ROOT / "web/scripts/serve-built.mjs"), "--root", str(self.args.web_root.resolve()),
                                      "--port", str(self.args.web_port), "--backend", origin, "--duration", str(self.args.suite_seconds + 600)],
                                     {"PATH": os.environ["PATH"], "TZ": "UTC"}, "web", ROOT)
            self.wait_for(web, lambda: status(self.args.web_port, "/") == 200, 60, "the web origin")

    def heard(self, method, path, headers, body, status, answer):
        super().heard(method, path, headers, body, status, answer)
        if path in ("/v1/ai/passes", "/v1/ai/installations") and status < 300 and answer:
            answered = json.loads(answer)
            self.passes.update(filter(None, [answered.get("pass")]))
            self.credentials.update(filter(None, [answered.get("credential")]))

    # With no suite to run, the stack says where it serves and stays up until it is stopped or its time passes; either
    # way the run goes on to judge what it served.
    def hold(self):
        print("serving", json.dumps({"api": "http://127.0.0.1:" + str(self.origin_port), "web": self.web_origin,
                                     "session": str(self.session_file)}), flush=True)
        try:
            time.sleep(self.args.suite_seconds)
        except SystemExit:
            pass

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

    # What the run leaves to judge it by. Every log and record the stack wrote in its scratch folder, in any folder there,
    # the services', the web origin's, the seed's and the suite's among them, is searched for each session it signed in,
    # for a pass signed and for a credential issued.
    def evidence(self):
        logs = "".join(path.read_text(errors="replace") for path in sorted(self.scratch.rglob("*")) if path.suffix in (".log", ".json"))
        backend = (self.scratch / "backend.log").read_text(errors="replace")
        names = [event["name"] for event in self.events]
        coach = sorted(name for name in set(names) if name.startswith(("roadmap_coach_", "roadmap_proposal_")))
        return {"leaks": self.leaks, "sessionLogged": any(account.token in logs for account in self.signed_in),
                "passLogged": any(value in logs for value in self.passes),
                "credentialLogged": any(value in logs for value in self.credentials),
                "passesSigned": backend.count("ai.pass.sign"), "calls": sum(1 for request in self.requests if request.startswith("PUT /v1/calls/")),
                "requests": len(self.requests), "coachEvents": {name: names.count(name) for name in coach}}

    @staticmethod
    def exposed(evidence):
        return bool(evidence["leaks"] or evidence["sessionLogged"] or evidence["passLogged"] or evidence["credentialLogged"])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend-binary", type=Path, required=True)
    parser.add_argument("--ai-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--command-file", type=Path, help="the suite's command, a JSON argv array; with none the stack serves until it is stopped")
    parser.add_argument("--client-cwd", type=Path, default=ROOT)
    parser.add_argument("--database-prefix", default="wm_coach_room_")
    parser.add_argument("--ports", type=int, nargs=5, default=[8302, 8303, 8304, 8305, 8306],
                        help="backend, AI service, provider, AI service internal, the phone's origin")
    parser.add_argument("--web-root", type=Path, help="a built web app to serve on an origin of its own")
    parser.add_argument("--web-port", type=int, default=5302, help="the web origin's port")
    parser.add_argument("--suite-seconds", type=int, default=1500, help="the longest the suite may run, or the stack serve")
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = RoomStack(args)
    read_back, code = False, 1
    try:
        stack.start()
        if args.command_file:
            code = stack.run_suite(json.loads(args.command_file.read_text()), args.client_cwd, {
                "WM_COACH_E2E_SERVER": "http://127.0.0.1:" + str(stack.origin_port), "WM_COACH_E2E_SESSION": str(stack.session_file),
                "WM_COACH_E2E_EMAIL": stack.account.email, **({"WM_COACH_E2E_WEB": stack.web_origin} if stack.web_origin else {})},
                args.suite_seconds)
            read_back = stack.read_back()
        else:
            stack.hold()
    finally:
        stack.close()
    if not args.command_file:
        served = stack.evidence()
        (stack.scratch / "evidence.json").write_text(json.dumps(served, indent=1))
        print("served", json.dumps(served))
        if RoomStack.exposed(served):
            raise SystemExit("the stack's evidence fails: " + json.dumps(served))
        return
    evidence = {**stack.evidence(), "browserReadsApplied": read_back}
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit", code, json.dumps(evidence))
    proposed = all(evidence["coachEvents"].get(name, 0) > 0 for name in ("roadmap_proposal_review_opened", "roadmap_proposal_decided"))
    if RoomStack.exposed(evidence) or not evidence["passesSigned"] or not evidence["browserReadsApplied"] or not proposed:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
