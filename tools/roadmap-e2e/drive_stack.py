#!/usr/bin/env python3
# The Roadmap room driven end to end (roadmap-ios.md §10) on Roadmap Coach's local stack
# (tools/coach-e2e/room_stack.py), with the web app and an origin of the phone's own, which can go away and come back as a
# phone's connection does and fail a route it is told to. A control listener lets a suite begin each case with accounts of
# its own, sign one in by the fixture code, have a browser of an account read or change it (browser.mjs), seed Coach's
# conversations for it (room_seed.mjs), have an agent of it train, open a page of the web app in a real browser (page.mjs),
# read what a product's service holds for it, take one product's service away alone or have it find the phone too old, and
# end the case, which writes what the stack saw of it beside the run: the phone's events, what was written, the origin's
# requests and the Sentry reports, each searched for the words, ids, emails and addresses no event or report may carry.
from collections import Counter
import json
from pathlib import Path
import re
import secrets
import sys
import time
import urllib.parse
import http.server

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "coach-e2e"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from agent import Agent  # noqa: E402
from local_stack import SIGN_IN_CODE, Account, LocalStack, private_json  # noqa: E402
from origin import Origin  # noqa: E402
from room_stack import RoomStack, ScriptFailed  # noqa: E402

# Every account a case begins with holds Windmill One, as the Coach suite's does, so the room's Coach answers each alike:
# the server's owner list names them all when it starts, so a stack has this many and no more. The Roadmap room's suites take
# 17, the sharing suite's owner and reader and the 15 their cases begin with, and RoomsIntegrationFlowTests one a case.
POOL = 80
SIGN_IN_WAIT = 30
EVENTS_QUIET = 4
# The phone sends its events again 30 seconds after a send that failed, and every 30 seconds besides.
EVENTS_WAIT = 75
SCHEMA = re.compile(r"\bschema=\d+")
# How a product's service stands to the phone, as a case sets it.
SERVICE_STATES = ("running", "stopped", "outdated")


# The phone's origin, which a case can take away, as the phone's connection goes: every request is closed unanswered and
# every socket ended, the sync engine's with the rest, until the case gives it back. A route the case names fails as many
# times as it asks, answered 500. A product's service alone is `stopped`, as the edge answers for one that is, or finds the
# phone `outdated`: it is asked at a version it no longer serves and answers for itself. Sentry's envelopes always reach the
# stack.
class PhoneOrigin(Origin):
    def service(self):
        return self.server.stack.services.get(urllib.parse.urlsplit(self.path).path.split("/")[1], "running")

    def forward(self):
        stack = self.server.stack
        path = urllib.parse.urlsplit(self.path).path
        if stack.away:
            stack.log("origin", self.command, path.split("/")[1] if "/" in path else path, "away")
            self.close_connection = True
            return
        if stack.failing(path):
            stack.log("origin", self.command, "failed", 500)
            return self.answer(500, b'{"error":"failing"}')
        if self.service() == "stopped":
            return self.answer(502, b"{}")
        if self.service() == "outdated" and "Sync-Schema" in self.headers:
            self.headers.replace_header("Sync-Schema", "0")
        super().forward()

    def carry(self):
        if self.server.stack.away or self.service() == "stopped":
            self.close_connection = True
            return
        if self.service() == "outdated":
            self.path = SCHEMA.sub("schema=0", self.path)
            self.requestline = SCHEMA.sub("schema=0", self.requestline)
        super().carry()


# One case of a suite: the accounts it began with, where the stack's evidence stood when it began, and the ids its browsers
# planted, which no event or report may carry.
class Case:
    def __init__(self, name, accounts, folder, marks):
        self.name = name
        self.accounts = accounts
        self.folder = folder
        self.marks = marks
        self.ids = set()


# The listener the suite's test process calls, on a port the stack tells the suite alone.
class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        stack = self.server.stack
        parts = self.path.strip("/").split("/")
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        try:
            if len(parts) == 2 and parts[0] == "fault":
                return self.answer(200, stack.fault(parts[1], body))
            if len(parts) == 3 and parts[0] == "case":
                act = {"begin": stack.begin, "code": stack.code, "browser": stack.browser, "coach": stack.coach, "train": stack.train,
                       "held": stack.held, "page": stack.page, "end": stack.end}[parts[2]]
                return self.answer(200, act(parts[1], body))
        except ScriptFailed as failure:
            return self.answer(500, {"error": str(failure)})
        except (KeyError, ValueError, TypeError, IndexError) as error:
            return self.answer(400, {"error": type(error).__name__})
        self.answer(404, {"error": "unknown"})

    def answer(self, code, value):
        data = json.dumps(value).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class DriveStack(RoomStack):
    def __init__(self, args):
        super().__init__(args)
        self.pool = [Account("drive-" + secrets.token_hex(4) + "@example.com") for _ in range(POOL)]
        self.sessions = self.scratch / "sessions"
        self.cases_folder = self.scratch / "cases"
        self.away = False
        self.failures = {}
        # The products whose service the phone's origin does not hand its requests to as they are: `stopped` or `outdated`.
        self.services = {}
        # The addresses the server has mailed a sign-in code and no case has asked for yet; never the code itself.
        self.coded = set()
        self.cases = {}
        self.envelopes = []

    def start(self):
        self.sessions.mkdir(mode=0o700, exist_ok=True)
        self.cases_folder.mkdir(exist_ok=True)
        self.serve(PhoneOrigin, "phone")
        self.serve(Control, "control")
        super().start([account.email for account in self.pool])
        self.owner, self.reader = self.signed("owner"), self.signed("reader")
        planted = self.run_browser(self.owner[1], "plant", {"title": "E2E Plan", "done": ["Choose a sailing course"]}, self.scratch / "owner.log")
        if "tree" not in planted:
            raise SystemExit("the owner's roadmap could not be planted; see " + str(self.scratch / "owner.log"))

    # A pool account signed in by rows in the server's database, its session written where the suite reads it.
    def signed(self, name):
        if not self.pool:
            raise ScriptFailed("the stack's " + str(POOL) + " accounts are spent; a fresh stack has them all")
        account = self.pool.pop()
        self.sign_in(account)
        session = self.sessions / (name + ".json")
        account.write(session)
        return account, session

    # What the suite runs with: the phone's origin and its Sentry DSN there, the control listener, the web app, the sharing
    # suite's two accounts and the owner's roadmap, and the Coach suite's seeded account.
    def values(self):
        phone = self.address("phone")
        return {"WM_ROADMAP_E2E_SERVER": "http://" + phone, "WM_ROADMAP_E2E_SENTRY": "http://ios@" + phone + "/42",
                "WM_ROADMAP_E2E_CONTROL": "http://" + self.address("control"), "WM_ROADMAP_E2E_WEB": self.origin,
                "WM_ROADMAP_E2E_OWNER": str(self.owner[1]), "WM_ROADMAP_E2E_READER": str(self.reader[1]), "WM_ROADMAP_E2E_ROADMAP": "E2E Plan",
                "WM_COACH_E2E_SERVER": "http://" + phone, "WM_COACH_E2E_SESSION": str(self.session_file), "WM_COACH_E2E_EMAIL": self.account.email}

    def run_browser(self, session, command, arguments, log):
        with log.open("a") as written:
            code, said = self.script("tools/roadmap-e2e/browser.mjs", [command, json.dumps(arguments)], {"WM_ROADMAP_E2E_SESSION": str(session)},
                                     written)
        lines = [line for line in said.splitlines() if line.startswith("{")]
        return json.loads(lines[-1]) if lines else {"error": "no answer", "exit": code}

    def ios_events(self, after):
        rows = self.sql(self.databases["server"], "SELECT coalesce(json_agg(json_build_object('name', name, 'props', props) ORDER BY id), '[]') FROM events "
                        "WHERE id > " + str(after) + " AND props->>'platform' = 'ios'")
        return json.loads(rows or "[]")

    # How far each program that a case writes to has logged.
    def logged(self):
        return {program: (self.scratch / (program + ".log")).stat().st_size for program in ("server", "roadmap")}

    # What was written since `marks`, a line each: the server's writes and the pushes roadmap's service answered.
    def writes(self, marks):
        lines = []
        for program, mark in marks.items():
            with (self.scratch / (program + ".log")).open("rb") as log:
                log.seek(mark)
                lines += [line for line in log.read().decode(errors="replace").splitlines() if "write {" in line or '"operation":"push"' in line]
        return lines

    # A case begun again, as a second run of its suite begins it, keeps its evidence in a folder of its own beside the first.
    def begin(self, name, body):
        folder = next(self.cases_folder / (name + suffix) for suffix in ("", *("-" + str(run) for run in range(2, 100)))
                      if not (self.cases_folder / (name + suffix)).exists())
        folder.mkdir()
        marks = {"events": int(self.sql(self.databases["server"], "SELECT coalesce(max(id), 0) FROM events")), "logged": self.logged(),
                 "envelopes": len(self.envelopes), "requests": len(self.requests)}
        accounts = [self.signed(name + "-" + str(index)) for index in range(int(body.get("accounts", 1)))]
        self.cases[name] = Case(name, accounts, folder, marks)
        self.services.clear()
        self.log("stack", "case", name, "begun with", len(accounts), "accounts")
        return {"accounts": [{"email": account.email, "session": str(session)} for account, session in accounts]}

    def browser(self, name, body):
        case = self.cases[name]
        answer = self.run_browser(case.accounts[int(body.get("account", 0))][1], body["command"], body.get("arguments", {}),
                                  case.folder / "browser.log")
        case.ids.update(filter(None, [answer.get("tree"), *answer.get("steps", {}).values()]))
        return answer

    # Coach's conversations seeded for an account as the Coach suite's are, or read back once the phone has applied the
    # proposal: whether it ran clean.
    def coach(self, name, body):
        case = self.cases[name]
        session = case.accounts[int(body.get("account", 0))][1]
        return {"ok": self.seed(session, ["read-back"] if body.get("readBack") else [], case.folder / "seed.log")}

    # A finished workout of one set an agent of the account's writes, from `startedAt` to `finishedAt`.
    def train(self, name, body):
        account = self.cases[name].accounts[int(body.get("account", 0))][0]
        started, finished = body["startedAt"], body["finishedAt"]
        agent = Agent(self.origin, account, "Claude")
        self.credentials.add(agent.key)
        workout = "ses_" + secrets.token_hex(8)
        try:
            agent.call("gym_import_session", {"id": workout, "startedAt": started, "finishedAt": finished, "sets": [
                {"id": "set_" + secrets.token_hex(8), "exerciseId": "barbell-row", "weightKg": 40, "reps": 8, "completedAt": finished}]})
        except SystemExit as refusal:
            raise ScriptFailed(str(refusal))
        return {"workout": workout}

    # The records a product's service holds for the account, each as the text a pull carries.
    def held(self, name, body):
        account = self.cases[name].accounts[int(body.get("account", 0))][0]
        rows = self.sql(self.databases[body["product"]], "SELECT coalesce(json_agg(convert_from(wire, 'UTF8')), '[]') FROM sync.rows "
                        "JOIN sync.scopes ON scopes.id = scope_id WHERE owner = '" + account.id + "' AND rows.state = 'present'")
        return {"records": json.loads(rows)}

    def page(self, name, body):
        case = self.cases[name]
        with (case.folder / "page.log").open("a") as log:
            _, said = self.script("tools/roadmap-e2e/page.mjs", [self.origin + body["path"], str(case.folder / "page.png"),
                                                                 json.dumps(body.get("words", []))], {}, log)
            log.write(said)
        lines = [line for line in said.splitlines() if line.startswith("{")]
        return json.loads(lines[-1]) if lines else {"found": [], "failed": True}

    # The fixture code for the case's account, once the server has mailed it one of its own, whose row has taken the fixture's.
    def code(self, name, body):
        address = self.cases[name].accounts[int(body.get("account", 0))][0].email
        with self.guard:
            if not self.guard.wait_for(lambda: address in self.coded, SIGN_IN_WAIT):
                raise ScriptFailed("the server mailed the case's account no sign-in code within " + str(SIGN_IN_WAIT) + " s")
            self.coded.discard(address)
        return {"code": SIGN_IN_CODE}

    def mailed(self, message):
        super().mailed(message)
        if "sign_in_code" in message["template"]["variables"]:
            with self.guard:
                self.coded.add(message["to"])
                self.guard.notify_all()

    def fault(self, kind, body):
        if kind == "away":
            self.away = True
            self.network.close()
        elif kind == "back":
            self.away = False
        elif kind == "fail":
            with self.guard:
                self.failures[body["route"]] = int(body.get("times", 1))
        elif kind == "service":
            if body["state"] not in SERVICE_STATES:
                raise ValueError(body["state"])
            self.services[body["product"]] = body["state"]
            self.network.close()
        else:
            raise KeyError(kind)
        self.log("stack", "fault", kind)
        return {"away": self.away}

    def failing(self, path):
        with self.guard:
            left = self.failures.get(path, 0)
            if left:
                self.failures[path] = left - 1
            return left > 0

    def reported(self, body):
        super().reported(body)
        self.envelopes.append(body)

    # The case's evidence, once the phone's events and reports have stopped arriving and the events and reports the case
    # asks for have come: its events, what was written, the origin's requests and each Sentry event the phone sent,
    # each in the case's folder; and how many of the words the case wrote, the ids its browsers planted, the emails of the
    # accounts the stack signed in and the stack's hosts the phone's events carry, and how many its envelopes carry.
    def end(self, name, body):
        case = self.cases.pop(name)
        count, quiet, deadline = None, time.monotonic(), time.monotonic() + EVENTS_WAIT
        wanted_events = set(body.get("events", []))
        wanted_envelopes = case.marks["envelopes"] + int(body.get("reports", 0))
        while time.monotonic() < deadline:
            names = [event["name"] for event in self.ios_events(case.marks["events"])]
            if (len(names), len(self.envelopes)) != count:
                count, quiet = (len(names), len(self.envelopes)), time.monotonic()
            if time.monotonic() - quiet >= EVENTS_QUIET and wanted_events <= set(names) and len(self.envelopes) >= wanted_envelopes:
                break
            time.sleep(0.5)
        events = self.ios_events(case.marks["events"])
        writes = self.writes(case.marks["logged"])
        envelopes = self.envelopes[case.marks["envelopes"]:]
        reports = [item for envelope in envelopes for item in sentry_events(envelope)]
        (case.folder / "events.json").write_text(json.dumps(events, indent=1))
        (case.folder / "writes.log").write_text("\n".join(writes) + "\n")
        (case.folder / "requests.log").write_text("\n".join(self.requests[case.marks["requests"]:]) + "\n")
        (case.folder / "sentry.json").write_text(json.dumps(reports, indent=1))
        words = [word for word in set(body.get("words", [])) | case.ids if len(word) >= 3]
        # Every address of the stack names one of its two hosts, a port after it.
        searched = words + [account.email for account in self.signed_in] + ["127.0.0.1", "localhost"]
        told = json.dumps([event["props"] for event in events], ensure_ascii=False)
        sent = "".join(without_dsn(envelope) for envelope in envelopes)
        leaks = {"events": sum(1 for word in searched if word in told), "reports": sum(1 for word in searched if word in sent)}
        (case.folder / "leaks.json").write_text(json.dumps(leaks))
        for _, session in case.accounts:
            session.unlink(missing_ok=True)
        self.log("stack", "case", name, "ended:", len(events), "events,", len(writes), "write lines,", len(reports), "reports")
        operations = Counter(" ".join(re.findall(r'"(?:operation|outcome)":"([^"]+)"', line)) for line in writes)
        return {"events": [event["name"] for event in events], "writes": dict(operations),
                "reports": [{"operation": str(report["tags"].get("operation", "")), "kind": str(report["tags"].get("failure_kind", ""))}
                            for report in reports], "leaks": leaks}

    def close(self):
        for session in self.sessions.glob("*.json"):
            session.unlink(missing_ok=True)
        (self.scratch / "suite.json").unlink(missing_ok=True)
        super().close()


# An envelope as the case's scan reads it: whole, but for the DSN its header may name, the stack's address the phone was
# given rather than anything it reported.
def without_dsn(envelope):
    header, _, items = envelope.partition(b"\n")
    named = json.loads(header)
    named.pop("dsn", None)
    return json.dumps(named) + "\n" + items.decode(errors="replace")


# The event items of one Sentry envelope the stack has read already (LocalStack.reported), item by item as the envelope
# format lays them out, each with its tags as an object.
def sentry_events(envelope):
    def line(at):
        end = envelope.find(b"\n", at)
        return (envelope[at:], len(envelope)) if end < 0 else (envelope[at:end], end + 1)
    _, at = line(0)
    events = []
    while at < len(envelope):
        header, at = line(at)
        if not header.strip():
            continue
        item = json.loads(header)
        if isinstance(item.get("length"), int):
            payload, at = envelope[at:at + item["length"]], at + item["length"] + 1
        else:
            payload, at = line(at)
        if item.get("type") == "event":
            event = json.loads(payload)
            tags = event.get("tags", {})
            event["tags"] = dict(tags) if isinstance(tags, list) else tags
            events.append(event)
    return events


def main():
    args = LocalStack.arguments("wm_stack_drive_", 5400, web="vite").parse_args()
    LocalStack.stop_on_signals()
    stack = DriveStack(args)
    code = 1
    try:
        stack.start()
        private_json(stack.scratch / "suite.json", stack.values())
        code = stack.run(stack.values())
    finally:
        stack.close()

    evidence = stack.evidence()
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit", code, json.dumps(evidence))
    if evidence["leaks"] or evidence["logged"]:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
