#!/usr/bin/env python3
# Gym Coach on the local stack (tools/local-stack) for the iPhone's suite: the stack with a provider it plays and an origin
# through which every byte of the phone passes, then the suite the command file names, or with none it serves until it is
# stopped. The provider plays a story by the question a turn's first content ends with; the origin cuts one round's stream
# mid-way, and once one round has ended the stack spends the rest of the account's month in its throwaway ledger.
import http.server
import json
from pathlib import Path
import secrets
import sys
import threading
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import Account, LocalStack  # noqa: E402
from origin import Origin  # noqa: E402

# The questions the suite asks, each the story the provider plays; any other is answered in words.
ROUTINE, PROPOSAL, SHARE = "Make me a push day", "Make Push day heavier", "Share my last workout"
STOP, LOST, SLOW, SPEND = "Take your time", "Lose the connection", "Answer slowly", "Use up my allowance"
PICTURE = "What is in this picture?"
# GymAnonymousCoachFlowTests, signed out, asks for three days at once, then for a change to the second.
SETUP, SWAP = "Build a short full body routine for three days each week", "Swap chin-ups for pulldowns"
# What a story reads before it acts, since a question carries nothing of the log: the routine to change, the newest workout.
READS = {PROPOSAL: ("list_routines", {"routineId": None}), SWAP: ("list_routines", {"routineId": None}),
         SHARE: ("list_sessions", {"before": None, "beforeId": None, "limit": 1})}
# What a story's case leaves in the stack's counts once it has run: a workout shared, a round's result read again.
LEAVES = {SHARE: "shares", LOST: "resultReads", SLOW: "resultReads"}
# What the lifter and the provider write in the stories, by kind, which no log but the suite's may hold: the questions, the
# answers, and the names of the routines and the proposal's summary.
WRITTEN = {
    "question": [ROUTINE, PROPOSAL, SHARE, STOP, LOST, SLOW, SPEND, PICTURE, SETUP, SWAP],
    "answer": ["Let me read your notes first.", "Start light, add five kilos a week, and rest two days.",
               "Rest is where you grow, so sleep well tonight.", "I see your picture: three days of full-body work.",
               "That was a long answer.", "Start with the empty bar and add five kilos a set.", "Push day is in your routines.",
               "Apply it when you are ready.", "Your notes are empty.", "Three full-body days are in your routines.", "I see no picture.",
               "That did not work."],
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
# came to.
class Provider(http.server.BaseHTTPRequestHandler):

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path.endswith("count_tokens"):
            return self.json({"input_tokens": 10})
        question, picture = first_content(body)
        answered = results(body)
        self.server.stack.asked.add(question)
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
        if question == PICTURE:
            self.server.stack.pictured.append(picture)
            return self.said(["I see your picture: three days of full-body work." if picture else "I see no picture."])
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
    def streamed(self, body, response):
        stack = self.server.stack
        question = self.question(body)
        cut = question == LOST and stack.cut_once()
        texts = 0
        for line in super().streamed(body, response):
            yield line
            texts += line.startswith(b"event: text")
            if cut and texts == 3 and line == b"\n":
                stack.log("origin", "PUT", "/v1/calls/{callId}", "cut")
                return
        if question == SPEND:
            stack.spend()

    @staticmethod
    def question(body):
        try:
            parts = json.loads(body)["messages"][0]["parts"]
            return [part["text"] for part in parts if "text" in part][-1]
        except (ValueError, KeyError, IndexError, TypeError):
            return ""


class GymStack(LocalStack):
    ORIGIN = GymOrigin

    def __init__(self, args):
        super().__init__(args)
        self.account = Account("gym-coach-" + secrets.token_hex(4) + "@example.com")
        self.cuts = 0
        # Every question asked, and whether each about a picture came with one.
        self.asked = set()
        self.pictured = []
        self.lock = threading.Lock()

    # The account holds no Windmill One, so its month is the free tier's.
    def start(self):
        self.serve(Provider, "provider")
        super().start(["owner@example.com"], {"AI_ANTHROPIC_KEY": "local-fixture", "AI_ANTHROPIC_URL": "http://" + self.address("provider")})
        self.sign_in(self.account)
        self.account.write(self.session_file)

    def cut_once(self):
        with self.lock:
            self.cuts += 1
            return self.cuts == 1

    # The account's month spent to its limit in the throwaway ledger, as the Talk stack spends a grant: the operator's
    # correction moves only a call the service had to assume.
    def spend(self):
        self.sql(self.databases["ai"], "UPDATE ai_budgets SET spent = limit_nanos WHERE kind = 'account_month'")
        self.log("stack", "spend")

    # What the run leaves to judge it by: what no run may show, and every log but the suite's own, which quotes what the test
    # typed and looked for, searched for what the lifter and the provider wrote and the account's email, a hit named by its
    # kind alone; the Coach events and the Sentry reports the phone sent.
    def evidence(self):
        products = "".join(path.read_text(errors="replace") for path in sorted(self.scratch.glob("*.log")) if path.name != "suite.log")
        names = [event["name"] for event in self.events]
        coach = sorted(name for name in set(names) if name in ("coach_turn", "coach_ability", "gym_ask_started", "gym_ask_outcome", "gym_proposal_outcome"))
        left = {"shares": sum(1 for request in self.requests if request.startswith("POST /gym/v1/sessions/")),
                "resultReads": sum(1 for request in self.requests if request.startswith("GET /v1/calls/") and request.endswith("/result"))}
        return {**self.exposed(), "removed": self.removed, "errors": self.errors(),
                "writtenLogged": sorted(kind for kind, values in WRITTEN.items() if any(value in products for value in values)),
                "emailLogged": self.account.email in products, "unreadableEnvelopes": self.unreadable,
                "passesSigned": (self.scratch / "server.log").read_text(errors="replace").count("ai.pass.sign"),
                "calls": sum(1 for request in self.requests if request.startswith("PUT /v1/calls/")),
                "picturesPut": sum(1 for request in self.requests if request.startswith("PUT /v1/pictures/")), "pictured": self.pictured,
                **left, "missing": sorted({count for question, count in LEAVES.items() if question in self.asked and not left[count]}),
                "reports": self.reports, "coachEvents": {name: names.count(name) for name in coach}}

    # The run fails on anything exposed, a credential the origin took off an upgrade among them, since the phone sends none
    # to the AI service, on a run with no pass signed or no turn told, on a story asked that did not leave what it leaves, on a
    # question about a picture that came without one, and on any Sentry report: no case of a suite causes one, so each the
    # phone sent, or one the stack could not read, is a failure the run found.
    @staticmethod
    def fails(evidence):
        exposed = evidence["leaks"] or evidence["removed"] or evidence["logged"] or evidence["writtenLogged"] or evidence["emailLogged"]
        ran = evidence["passesSigned"] and evidence["coachEvents"].get("coach_turn", 0) and all(evidence["pictured"]) and not evidence["missing"]
        reported = evidence["reports"] or evidence["unreadableEnvelopes"]
        return bool(exposed or not ran or reported)


def main():
    args = LocalStack.arguments("wm_stack_gym_coach_", 2400).parse_args()
    LocalStack.stop_on_signals()
    stack = GymStack(args)
    code = 1
    try:
        stack.start()
        sentry = "http://public@" + stack.address("origin") + "/1"
        code = stack.run({"WM_COACH_E2E_SERVER": stack.origin, "WM_COACH_E2E_SESSION": str(stack.session_file), "WM_COACH_E2E_SENTRY": sentry,
                          "WM_ANONYMOUS_COACH_SERVER": stack.origin, "WM_GYM_E2E_SENTRY": sentry})
    finally:
        stack.close()

    evidence = stack.evidence()
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print(json.dumps(evidence))
    if args.command_file and GymStack.fails(evidence):
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
