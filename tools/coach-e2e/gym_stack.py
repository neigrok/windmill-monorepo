#!/usr/bin/env python3
# Gym Coach on the local stack (tools/local-stack) for the iPhone's suite: the backend signing passes for `gym.coach`,
# serving the gym through the sync engine and its Share door, the AI service, a provider the stack plays and one origin in
# front through which every byte of the phone passes, then the suite the command file names, or with none it serves until
# it is stopped. The provider plays a story by the question a turn's first content ends with; the origin cuts one round's
# stream mid-way, and once one round has ended the stack spends the rest of the account's month in its throwaway ledger.
import argparse
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import secrets
import sys
import threading
import time
import urllib.parse

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, Origin  # noqa: E402

# The questions the suite asks, each the story the provider plays; any other is answered in words.
ROUTINE, PROPOSAL, SHARE = "Make me a push day", "Make Push day heavier", "Share my last workout"
STOP, LOST, SLOW, SPEND = "Take your time", "Lose the connection", "Answer slowly", "Use up my allowance"
# GymAnonymousCoachFlowTests, signed out, asks for three days at once, then for a change to the second.
SETUP, SWAP = "Build a short full body routine for three days each week", "Swap chin-ups for pulldowns"
# The code a phone types to sign in, in place of the one the backend mailed.
SIGN_IN_CODE = "482913"
# What a story reads before it acts, since a question carries nothing of the log: the routine to change, the newest workout.
READS = {PROPOSAL: ("list_routines", {"routineId": None}), SWAP: ("list_routines", {"routineId": None}),
         SHARE: ("list_sessions", {"before": None, "beforeId": None, "limit": 1})}
# What the lifter and the provider write in the stories, by kind, which no log but the suite's may hold: the questions, the
# answers, and the names of the routines and the proposal's summary.
WRITTEN = {
    "question": [ROUTINE, PROPOSAL, SHARE, STOP, LOST, SLOW, SPEND, SETUP, SWAP],
    "answer": ["Let me read your notes first.", "Start light, add five kilos a week, and rest two days.",
               "Rest is where you grow, so sleep well tonight.", "I see your picture: three days of full-body work.",
               "That was a long answer.", "Start with the empty bar and add five kilos a set.", "Push day is in your routines.",
               "Apply it when you are ready.", "Your notes are empty.", "Three full-body days are in your routines.", "That did not work."],
    "name": ["Push day", "Full body A", "Full body B", "Full body C", "Five kilos more.", "Pulldowns for chin-ups."],
}


def first_content(body):
    content = body["messages"][0]["content"]
    texts = [block.get("text", "") for block in content if block.get("type") == "text"]
    return (texts[-1] if texts else ""), any(block.get("type") == "image" for block in content)


# The turn's calls so far, each by its ability's name with its result, in order.
def results(body):
    blocks = [block for message in body["messages"] if isinstance(message.get("content"), list) for block in message["content"]]
    names = {block["id"]: block["name"] for block in blocks if block.get("type") == "tool_use"}
    return [(names[block["tool_use_id"]], block) for block in blocks if block.get("type") == "tool_result"]


def answer(result):
    content = result["content"]
    return json.loads(content if isinstance(content, str) else "".join(block.get("text", "") for block in content))


# Anthropic's streaming Messages API, playing a story by the question: a question answered in words, a routine created, a
# change proposed to it, the workout the lifter logged shared through the Share door, a picture seen, a round slow enough
# to stop, to lose the connection under or to end the app in, and a round the stack then charges the month's whole
# allowance. A story that needs the log reads it first (`READS`), and the round after a story's last call says what it
# came to. It takes the backend's mail too.
class Provider(http.server.BaseHTTPRequestHandler):

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path == "/emails":
            self.server.stack.mail(body)
            return self.json({"id": "local-fixture"})
        if self.path.endswith("count_tokens"):
            return self.json({"input_tokens": 10})
        question, picture = first_content(body)
        answered = results(body)
        self.server.stack.log("provider", "round", "answered" if answered else "first")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        self.events([{"type": "message_start", "message": {"id": "msg_local", "role": "assistant", "content": [],
            "usage": {"input_tokens": 10, "output_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}}])
        if question in READS and not answered:
            return self.tool(*READS[question])
        if question in READS and len(answered) == 1:
            read = answer(answered[0][1])
        elif answered:
            return self.said(self.after(question, answered[-1][1]))
        bench = {"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": 40}] * 3}
        chin_up, pulldown = {"exerciseId": "chin-up", "sets": [{"reps": 8}] * 3}, {"exerciseId": "lat-pulldown", "sets": [{"reps": 8, "weightKg": 45}] * 3}
        if question == ROUTINE:
            return self.tool("create_routine", {"id": "push-day-0001", "name": "Push day", "position": 1, "entries": [bench]})
        if question == SETUP:
            return self.tools([("create_routine", {"id": "full-body-000" + str(day), "name": "Full body " + "ABC"[day - 1], "position": day,
                                                   "entries": [bench, chin_up] if day == 2 else [bench]}) for day in (1, 2, 3)])
        if question == SWAP:
            second = next((routine["id"] for routine in read["routines"] if routine["name"] == "Full body B"), "")
            return self.tool("propose_routine_change", {"id": "proposal-0002", "routineId": second, "name": None, "summary": "Pulldowns for chin-ups.",
                                                        "entries": [bench, pulldown]})
        if question == PROPOSAL:
            push = next((routine["id"] for routine in read["routines"] if routine["name"] == "Push day"), "")
            return self.tool("propose_routine_change", {"id": "proposal-0001", "routineId": push, "name": None, "summary": "Five kilos more.",
                                                        "entries": [{"exerciseId": "bench-press", "sets": [{"reps": 5, "weightKg": 45}] * 3}]})
        if question == SHARE:
            return self.tool("share_session", {"sessionId": next((session["id"] for session in read["sessions"]), "")})
        if question == STOP:
            self.slowly(["Let me ", "read ", "your ", "notes ", "first."], 1.5)
            return self.tool("list_notes", {}, index=1)
        if question == LOST:
            return self.said(["Start ", "light, ", "add ", "five ", "kilos ", "a week, ", "and rest ", "two days."], 0.8)
        if question == SLOW:
            return self.said(["Rest ", "is ", "where ", "you ", "grow, ", "so sleep ", "well ", "tonight."], 2.5)
        if picture:
            return self.said(["I see your picture: three days of full-body work."])
        if question == SPEND:
            return self.said(["That was a long answer."])
        self.said(["Start with the empty bar and add five kilos a set."])

    def after(self, question, result):
        if result.get("is_error"):
            return ["That did not work."]
        if question == SHARE:
            return ["Here is the link: " + answer(result).get("url", "")]
        return {ROUTINE: ["Push day is in your routines."], PROPOSAL: ["Apply it when you are ready."], SWAP: ["Apply it when you are ready."],
                STOP: ["Your notes are empty."], SETUP: ["Three full-body days are in your routines."]}.get(question, ["Done."])

    def said(self, words, pace=0.0):
        self.slowly(words, pace)
        self.events([{"type": "content_block_stop", "index": 0}])
        self.stop("end_turn")

    def slowly(self, words, pace):
        self.events([{"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}])
        for word in words:
            self.events([{"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": word}}])
            time.sleep(pace)

    def tool(self, name, arguments, index=0):
        if index:
            self.events([{"type": "content_block_stop", "index": 0}])
        self.tools([(name, arguments)], first=index)

    def tools(self, calls, first=0):
        for index, (name, arguments) in enumerate(calls, start=first):
            self.events([{"type": "content_block_start", "index": index, "content_block": {"type": "tool_use", "id": "toolu_" + secrets.token_hex(6), "name": name, "input": {}}},
                         {"type": "content_block_delta", "index": index, "delta": {"type": "input_json_delta", "partial_json": json.dumps(arguments)}},
                         {"type": "content_block_stop", "index": index}])
        self.stop("tool_use")

    def stop(self, reason):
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


# The origin of every stack, which also breaks the one round the story asks it to: the stream of a call whose question is
# LOST closes after its third text event, once, so the phone reads the round's result from where it broke; and once the
# stream of a call whose question is SPEND has ended, the account's month is spent.
class GymOrigin(Origin):

    def do_PUT(self):
        path = urllib.parse.urlsplit(self.path).path
        if not path.startswith("/v1/calls/"):
            return self.forward()
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        question = self.question(body)
        stack = self.server.stack
        headers = {key: value for key, value in self.headers.items() if key.lower() not in ("host", "connection", "content-length")}
        upstream = http.client.HTTPConnection("127.0.0.1", self.upstream(path), timeout=120)
        try:
            upstream.request("PUT", self.path, body, headers)
            response = upstream.getresponse()
            self.send_response(response.status)
            for key, value in response.getheaders():
                if key.lower() not in ("connection", "transfer-encoding", "content-length"):
                    self.send_header(key, value)
            self.send_header("Connection", "close")
            if "text/event-stream" not in (response.getheader("Content-Type") or ""):
                answered = response.read()
                self.send_header("Content-Length", str(len(answered)))
                self.end_headers()
                self.wfile.write(answered)
                stack.heard("PUT", path, self.headers, body, response.status, answered)
                return
            self.end_headers()
            cut = question == LOST and stack.cut_once()
            texts = 0
            while line := response.readline():
                self.wfile.write(line)
                self.wfile.flush()
                texts += line.startswith(b"event: text")
                if cut and texts == 3 and line == b"\n":
                    stack.log("origin", "PUT", "/v1/calls/{callId}", "cut")
                    break
            stack.heard("PUT", path, self.headers, body, response.status, None)
            if question == SPEND:
                stack.spend()
        except OSError:
            stack.log("origin", "PUT", "/v1/calls/{callId}", "broken")
        finally:
            upstream.close()
            self.close_connection = True

    @staticmethod
    def question(body):
        try:
            parts = json.loads(body)["messages"][0]["parts"]
            return [part["text"] for part in parts if "text" in part][-1]
        except (ValueError, KeyError, IndexError, TypeError):
            return ""


class GymStack(LocalStack):
    def __init__(self, args):
        super().__init__(args.scratch, args.database_prefix, args.backend_binary, args.ai_binary, args.ports)
        self.args = args
        self.backend_port, self.ai_port, self.provider_port, self.internal_port, self.origin_port = args.ports
        self.account = Account("gym-coach-" + secrets.token_hex(4) + "@example.com")
        self.passes, self.credentials = set(), set()
        self.cuts = 0
        self.lock = threading.Lock()

    def start(self):
        origin = "http://127.0.0.1:" + str(self.origin_port)
        self.serve(Provider, self.provider_port)
        self.serve(GymOrigin, self.origin_port)
        # The account holds no Windmill One, so its month is the free tier's.
        self.start_backend(self.backend_port, origin, ["owner@example.com"], ["gym.coach"],
                           {"RESEND_BASE_URL": "http://127.0.0.1:" + str(self.provider_port), "RESEND_API_KEY": "local-fixture"})
        self.sign_in(self.account)
        self.start_ai(self.ai_port, self.internal_port, {"AI_ANTHROPIC_KEY": "local-fixture",
                      "AI_ANTHROPIC_URL": "http://127.0.0.1:" + str(self.provider_port)})
        self.account.write(self.session_file)

    # A code the backend mailed is never written down: its row takes the code the suite types, before the phone hears of it.
    def mail(self, message):
        code = ((message.get("template") or {}).get("variables") or {}).get("sign_in_code", "")
        mailed, typed = (hashlib.sha256(value.encode()).hexdigest() for value in (code, SIGN_IN_CODE))
        self.sql(self.rest, "UPDATE magic_links SET code_hash = '" + typed + "' WHERE code_hash = '" + mailed + "'")
        self.log("stack", "mail")

    def cut_once(self):
        with self.lock:
            self.cuts += 1
            return self.cuts == 1

    # The account's month spent to its limit in the throwaway ledger, as the Talk stack spends a grant: the operator's
    # correction moves only a call the service had to assume.
    def spend(self):
        self.sql(self.ai_database, "UPDATE ai_budgets SET spent = limit_nanos WHERE kind = 'account_month'")
        self.log("stack", "spend")

    def heard(self, method, path, headers, body, status, answer):
        super().heard(method, path, headers, body, status, answer)
        if path in ("/v1/ai/passes", "/v1/ai/installations") and status < 300 and answer:
            answered = json.loads(answer)
            self.passes.update(filter(None, [answered.get("pass")]))
            self.credentials.update(filter(None, [answered.get("credential")]))

    def hold(self):
        print("serving", json.dumps({"api": "http://127.0.0.1:" + str(self.origin_port), "session": str(self.session_file)}), flush=True)
        try:
            time.sleep(self.args.suite_seconds)
        except SystemExit:
            pass

    # What the run leaves to judge it by: every log the stack writes searched for the session, a pass and a credential;
    # every log but the suite's own, which quotes what the test typed and looked for, searched for what the lifter and the
    # provider wrote and the account's email, a hit named by its kind alone; the Coach events and the Sentry reports the
    # phone sent.
    def evidence(self):
        paths = sorted(self.scratch.glob("*.log"))
        logs = "".join(path.read_text(errors="replace") for path in paths)
        products = "".join(path.read_text(errors="replace") for path in paths if path.name != "suite.log")
        backend = (self.scratch / "backend.log").read_text(errors="replace")
        names = [event["name"] for event in self.events]
        coach = sorted(name for name in set(names) if name in ("coach_turn", "coach_ability", "gym_ask_started", "gym_ask_outcome", "gym_proposal_outcome"))
        return {"leaks": self.leaks, "removed": self.removed, "sessionLogged": self.account.token in logs, "passLogged": any(value in logs for value in self.passes),
                "credentialLogged": any(value in logs for value in self.credentials),
                "writtenLogged": sorted(kind for kind, values in WRITTEN.items() if any(value in products for value in values)),
                "emailLogged": self.account.email in products, "unreadableEnvelopes": self.unreadable,
                "passesSigned": backend.count("ai.pass.sign"), "calls": sum(1 for request in self.requests if request.startswith("PUT /v1/calls/")),
                "pictures": sum(1 for request in self.requests if request.startswith("PUT /v1/pictures/")),
                "shares": sum(1 for request in self.requests if request.startswith("POST /v1/gym/sessions/")),
                "resultReads": sum(1 for request in self.requests if request.startswith("GET /v1/calls/") and request.endswith("/result")),
                "turnRoutes": sum(1 for request in self.requests if "/v1/gym/coach/" in request),
                "reports": self.reports, "coachEvents": {name: names.count(name) for name in coach}}

    # The run fails on anything exposed, a credential the origin took off an upgrade among them, since the phone sends none
    # to the AI service, on a story that did not run, and on any Sentry report: no case of the suite causes one, so each
    # the phone sent, or one the stack could not read, is a failure the run found.
    @staticmethod
    def fails(evidence):
        exposed = (evidence["leaks"] or evidence["removed"] or evidence["sessionLogged"] or evidence["passLogged"] or evidence["credentialLogged"]
                   or evidence["writtenLogged"] or evidence["emailLogged"])
        ran = evidence["passesSigned"] and evidence["pictures"] and evidence["shares"] and evidence["resultReads"] and not evidence["turnRoutes"]
        reported = evidence["reports"] or evidence["unreadableEnvelopes"]
        return bool(exposed or not ran or reported or evidence["coachEvents"].get("coach_turn", 0) == 0)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend-binary", type=Path, required=True)
    parser.add_argument("--ai-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--command-file", type=Path, help="the suite's command, a JSON argv array; with none the stack serves until it is stopped")
    parser.add_argument("--client-cwd", type=Path, default=ROOT)
    parser.add_argument("--database-prefix", default="wm_coach_gym_")
    parser.add_argument("--ports", type=int, nargs=5, default=[8402, 8403, 8404, 8405, 8406],
                        help="backend, AI service, provider, AI service internal, the phone's origin")
    parser.add_argument("--suite-seconds", type=int, default=2400, help="the longest the suite may run, or the stack serve")
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = GymStack(args)
    code = 1
    try:
        stack.start()
        if args.command_file:
            sentry = "http://public@127.0.0.1:" + str(stack.origin_port) + "/1"
            code = stack.run_suite(json.loads(args.command_file.read_text()), args.client_cwd, {
                "WM_COACH_E2E_SERVER": "http://127.0.0.1:" + str(stack.origin_port), "WM_COACH_E2E_SESSION": str(stack.session_file),
                "WM_COACH_E2E_SENTRY": sentry, "WM_ANONYMOUS_COACH_SERVER": "http://127.0.0.1:" + str(stack.origin_port),
                "WM_GYM_E2E_SENTRY": sentry},
                args.suite_seconds)
        else:
            stack.hold()
    finally:
        stack.close()
    evidence = stack.evidence()
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit", code, json.dumps(evidence))
    if args.command_file and GymStack.fails(evidence):
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code if args.command_file else 0)


if __name__ == "__main__":
    main()
