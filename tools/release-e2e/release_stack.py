#!/usr/bin/env python3
# The local stack (tools/local-stack/local_stack.py) as the drive of an app that ships needs it, whatever phone the app is on:
# an account that holds a year of work, filled by grown.mjs through the web's own engine and domain; an origin that goes away
# as a phone's connection goes; a Coach that answers every question in the same words; and a listener by which the drive
# takes the origin away, gives it back, and asks what the services hold. The iPhone's drive is drive_stack.py, over this one;
# any other is the command of `--command-file`, run with the names this stack goes by in its environment.
import http.server
import json
import os
from pathlib import Path
import subprocess
import sys
import threading

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "coach-e2e"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from doors import ROOT  # noqa: E402
import gym_stack  # noqa: E402
from local_stack import SIGN_IN_CODE, LocalStack  # noqa: E402
from origin import Origin  # noqa: E402

# The account that holds a year of work.
GROWN = "grown@example.com"
FILL_SECONDS = 20 * 60
ANSWER = "One small task a day is enough."
# What an answer waits at most that the drive has asked the provider to hold.
HOLD_SECONDS = 10 * 60


# The phone's origin, which the suite takes away as a phone's connection goes: every request is closed unanswered and every
# socket ended, until the suite gives it back.
class PhoneOrigin(Origin):
    def forward(self):
        if self.server.stack.away:
            self.close_connection = True
            return
        super().forward()

    def carry(self):
        if self.server.stack.away:
            self.close_connection = True
            return
        super().carry()


# Coach's provider, which answers every question in the same words and tells the stack the question and how many pictures
# came with it.
class Provider(gym_stack.Provider):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if self.path.endswith("count_tokens"):
            return self.json({"input_tokens": 10})
        question, _ = gym_stack.first_content(body)
        pictures = sum(1 for block in body["messages"][0]["content"] if block.get("type") == "image")
        self.server.stack.asked.append({"question": question, "pictures": pictures})
        self.server.stack.log("provider", "round")

        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        self.events([{"type": "message_start", "message": {"id": "msg_local", "role": "assistant", "content": [],
            "usage": {"input_tokens": 10, "output_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}}])
        self.said(self.words())

    # The answer at once, or its first words now and the rest once the drive lets it go on.
    def words(self):
        if self.server.stack.goes_on.is_set():
            yield ANSWER
            return

        first = ANSWER.index("a day")
        yield ANSWER[:first]
        self.server.stack.goes_on.wait(HOLD_SECONDS)
        yield ANSWER[first:]


# The listener the suite's test process calls, on a port the stack tells the suite alone.
class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        stack = self.server.stack
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        try:
            self.answer(200, stack.acts()[self.path](**body))
        except (KeyError, TypeError, OSError, subprocess.SubprocessError, SystemExit) as error:
            self.answer(500, {"error": str(error)})

    def answer(self, code, value):
        data = json.dumps(value).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class ReleaseStack(LocalStack):
    ORIGIN = PhoneOrigin

    def __init__(self, args):
        super().__init__(args)
        self.away = False
        # The questions Coach's provider was asked, in order.
        self.asked = []
        self.goes_on = threading.Event()
        self.goes_on.set()

    def start(self):
        self.serve(Provider, "provider")
        self.serve(Control, "control")
        super().start(providers={"AI_ANTHROPIC_KEY": "local-fixture", "AI_ANTHROPIC_URL": "http://" + self.address("provider")})

    # What the drive may ask of the stack, by the path it asks at.
    def acts(self):
        return {"/away": self.go_away, "/back": self.come_back, "/hold": self.hold_answers, "/go-on": self.go_on, "/held": self.held,
                "/asked": lambda: {"questions": self.asked}, "/told": self.told}

    # The year of work, over as many workouts as `workouts` says or as grown.mjs makes by itself.
    def fill(self, workouts=None):
        account = {"WM_GROWN_ORIGIN": self.origin, "WM_GROWN_EMAIL": GROWN, "WM_GROWN_CODE": SIGN_IN_CODE,
                   **({"WM_GROWN_WORKOUTS": str(workouts)} if workouts else {})}
        fill = self.start_process(["node", "tools/release-e2e/grown.mjs"], {"PATH": os.environ["PATH"], "TZ": "UTC", **account}, "fill", ROOT)
        if fill.wait(timeout=FILL_SECONDS) != 0:
            raise SystemExit("the account could not be filled; see " + str(self.scratch / "fill.log"))

    def go_away(self):
        self.away = True
        self.network.close()
        return {}

    def come_back(self):
        self.away = False
        return {}

    # Every answer from now on stops in the middle, until it may go on.
    def hold_answers(self):
        self.goes_on.clear()
        return {}

    def go_on(self):
        self.goes_on.set()
        return {}

    # What the apps told of themselves, by their own clocks, and without whose session it was.
    def told(self):
        return {"events": [{"name": event["name"], "props": event["props"], "at": event["clientMs"]} for event in self.events]}

    # The records a product's service holds for an account, each as the text a pull carries.
    def held(self, product, email):
        account = self.sql(self.databases["server"], "SELECT id FROM users WHERE email = '" + email + "'")
        rows = self.sql(self.databases[product], "SELECT coalesce(json_agg(convert_from(wire, 'UTF8')), '[]') FROM sync.rows "
                        "JOIN sync.scopes ON scopes.id = scope_id WHERE owner = '" + account + "' AND rows.state = 'present'")
        return {"records": json.loads(rows)}

    def values(self):
        return {"WM_RELEASE_SERVER": self.origin, "WM_RELEASE_EMAIL": GROWN, "WM_RELEASE_CODE": SIGN_IN_CODE,
                "WM_RELEASE_CONTROL": "http://" + self.address("control")}


def main():
    parser = LocalStack.arguments("wm_stack_release_", 2700)
    parser.add_argument("--workouts", type=int, help="how many workouts the account holds; without it as many as grown.mjs makes by itself")
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = ReleaseStack(args)
    code = 1
    try:
        stack.start()
        stack.fill(args.workouts)
        code = stack.run(stack.values())
    finally:
        stack.close()

    # A drive names no report of its own, so any that came is of something that broke.
    evidence = {**stack.exposed(), "errors": stack.errors(), "asked": stack.asked, "misreported": stack.misreported([])}
    print(json.dumps(evidence))
    if evidence["leaks"] or evidence["logged"] or evidence["misreported"]:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
