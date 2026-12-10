#!/usr/bin/env python3
# The Roadmap room driven end to end (roadmap-ios.md §10) on Roadmap Coach's local stack (tools/coach-e2e/room_stack.py):
# the backend serving roadmap through the sync engine and signing passes, the AI service with the provider the room stack
# plays, *Learn to sail* and its two conversations seeded for the Coach suite, and the phone's one origin, which here can
# also go away and come back as a phone's connection does and fail a route it is told to. Beside them: the web app on vite,
# a mail sink keeping the sign-in code the backend mails each address, and a control listener through which a suite begins
# each case with accounts of its own, has a browser of an account read or change it (browser.mjs), seeds Coach's
# conversations for it (room_seed.mjs), opens a page of the web app in a real browser (page.mjs), and ends the case, which
# writes what the stack saw of it beside the run: the phone's events, the server's write lines, the origin's requests and
# the Sentry reports, each searched for the words and ids the case wrote.
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys
import threading
import time
import urllib.parse
import http.server

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "coach-e2e"))
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, Origin, status  # noqa: E402
from room_stack import Provider, RoomStack  # noqa: E402

# Every account a case begins with holds Windmill One, as the Coach suite's does, so the room's Coach answers each alike.
POOL = 80
SIGN_IN_WAIT = 30
EVENTS_QUIET = 4
# The phone sends its events again 30 seconds after a send that failed, and every 30 seconds besides.
EVENTS_WAIT = 75


# The phone's origin, as the room stack's, which a case can take away, as the phone's connection goes: every request is
# closed unanswered and every socket ended, the sync engine's with the rest, until the case gives it back. A route the case
# names fails as many times as it asks, answered 500. Sentry's envelopes always reach the stack.
class DriveOrigin(Origin):
    def forward(self):
        stack = self.server.stack
        path = urllib.parse.urlsplit(self.path).path
        if stack.away:
            stack.log("origin", self.command, path.split("/")[1] if "/" in path else path, "away")
            self.close_connection = True
            return
        if stack.failing(path):
            stack.log("origin", self.command, "failed", 500)
            body = b'{"error":"failing"}'
            self.send_response(500)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)
            self.close_connection = True
            return
        super().forward()

    def carry(self):
        if self.server.stack.away:
            self.close_connection = True
            return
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


# The listener the suite's test process calls, on a port the stack tells the suite alone, and the backend's mail provider.
class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        parts = self.path.strip("/").split("/")
        try:
            if len(parts) == 4 and parts[0] == "case" and parts[2] == "code":
                return self.answer(200, self.server.stack.code(parts[1], int(parts[3])))
        except (KeyError, ValueError, IndexError) as error:
            return self.answer(400, {"error": type(error).__name__})
        self.answer(404, {"error": "unknown"})

    def do_POST(self):
        stack = self.server.stack
        parts = self.path.strip("/").split("/")
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        try:
            if parts == ["emails"]:
                return self.answer(200, stack.mailed(body))
            if len(parts) == 2 and parts[0] == "fault":
                return self.answer(200, stack.fault(parts[1], body))
            if len(parts) == 3 and parts[0] == "case":
                act = {"begin": stack.begin, "browser": stack.browser, "coach": stack.coach, "page": stack.page, "end": stack.end}[parts[2]]
                return self.answer(200, act(parts[1], body))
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
        args.web_root = None
        super().__init__(args)
        for port in (args.control_port, args.web_port):
            with socket.socket() as probe:
                if probe.connect_ex(("127.0.0.1", port)) == 0:
                    raise SystemExit("port " + str(port) + " is already taken; this run starts nothing on it")
        self.control_port, self.web_port = args.control_port, args.web_port
        self.web_origin = "http://localhost:" + str(args.web_port)
        self.origin = "http://127.0.0.1:" + str(self.origin_port)
        self.pool = [Account("drive-" + secrets.token_hex(4) + "@example.com") for _ in range(POOL)]
        self.sessions = self.scratch / "sessions"
        self.cases_folder = self.scratch / "cases"
        self.away = False
        self.failures = {}
        self.codes = {}
        self.cases = {}
        self.envelopes = []
        self.guard = threading.Condition()

    def start(self):
        self.sessions.mkdir(mode=0o700, exist_ok=True)
        self.cases_folder.mkdir(exist_ok=True)
        self.serve(Provider, self.provider_port)
        self.serve(DriveOrigin, self.origin_port)
        self.serve(Control, self.control_port)
        control = "http://127.0.0.1:" + str(self.control_port)
        self.start_backend(self.backend_port, self.web_origin, [self.account.email] + [account.email for account in self.pool],
                           ["gym.coach", "roadmap.coach"], {"WINDMILL_ALLOWED_ORIGINS": self.web_origin + "," + self.origin,
                                                            "RESEND_BASE_URL": control, "RESEND_API_KEY": "local-drive-only",
                                                            "RESEND_FROM": "Windmill <drive@example.test>"})
        self.sign_in(self.account)
        self.start_ai(self.ai_port, self.internal_port, {"AI_ANTHROPIC_KEY": "local-fixture",
                      "AI_ANTHROPIC_URL": "http://127.0.0.1:" + str(self.provider_port)})
        self.account.write(self.session_file)
        with (self.scratch / "seed.log").open("w") as log:
            seeded = subprocess.run(["node", str(ROOT / "tools/coach-e2e/room_seed.mjs")], env={**os.environ, "PORT": str(self.backend_port),
                                    "WM_COACH_E2E_SESSION": str(self.session_file)}, stdout=log, stderr=subprocess.STDOUT, timeout=150)
        if seeded.returncode != 0:
            raise SystemExit("the browser could not seed the Coach account; see " + str(self.scratch / "seed.log"))
        web = self.start_process(["node", "node_modules/vite/bin/vite.js", "--port", str(self.web_port), "--strictPort", "--host", "127.0.0.1"],
                                 {"PATH": os.environ["PATH"], "TZ": "UTC", "VITE_API_BASE_URL": "http://localhost:" + str(self.backend_port)},
                                 "web", ROOT / "web")
        self.wait_for(web, lambda: status(self.web_port, "/") == 200, 90, "the web app")
        self.owner, self.reader = self.signed("owner"), self.signed("reader")
        planted = self.run_browser(self.owner[1], "plant", {"title": "E2E Plan", "done": ["Choose a sailing course"]}, self.scratch / "owner.log")
        if "tree" not in planted:
            raise SystemExit("the owner's roadmap could not be planted; see " + str(self.scratch / "owner.log"))

    # A pool account signed in by rows in the backend's database, its session written where the suite reads it.
    def signed(self, name):
        account = self.pool.pop()
        self.sign_in(account)
        session = self.sessions / (name + ".json")
        account.write(session)
        return account, session

    # What the suite runs with: the phone's origin and its Sentry DSN there, the control listener, the web app, the sharing
    # suite's two accounts and the owner's roadmap, and the Coach suite's seeded account.
    def values(self):
        return {"WM_ROADMAP_E2E_SERVER": self.origin, "WM_ROADMAP_E2E_SENTRY": "http://ios@127.0.0.1:" + str(self.origin_port) + "/42",
                "WM_ROADMAP_E2E_CONTROL": "http://127.0.0.1:" + str(self.control_port), "WM_ROADMAP_E2E_WEB": self.web_origin, "WM_ROADMAP_E2E_OWNER": str(self.owner[1]),
                "WM_ROADMAP_E2E_READER": str(self.reader[1]), "WM_ROADMAP_E2E_ROADMAP": "E2E Plan",
                "WM_COACH_E2E_SERVER": self.origin, "WM_COACH_E2E_SESSION": str(self.session_file), "WM_COACH_E2E_EMAIL": self.account.email}

    def run_browser(self, session, command, arguments, log):
        with log.open("a") as written:
            run = subprocess.run(["node", str(ROOT / "tools/roadmap-e2e/browser.mjs"), command, json.dumps(arguments)], cwd=ROOT,
                                 env={**os.environ, "PORT": str(self.backend_port), "WM_ROADMAP_E2E_SESSION": str(session)},
                                 stdout=subprocess.PIPE, stderr=written, text=True, timeout=150)
        lines = [line for line in run.stdout.splitlines() if line.startswith("{")]
        return json.loads(lines[-1]) if lines else {"error": "no answer", "exit": run.returncode}

    def ios_events(self, after):
        rows = self.sql(self.rest, "SELECT coalesce(json_agg(json_build_object('name', name, 'props', props) ORDER BY id), '[]') FROM events "
                        "WHERE id > " + str(after) + " AND props->>'platform' = 'ios'")
        return json.loads(rows or "[]")

    def backend_bytes(self):
        return (self.scratch / "backend.log").stat().st_size

    # A case begun again, as a second run of its suite begins it, keeps its evidence in a folder of its own beside the first.
    def begin(self, name, body):
        folder = next(self.cases_folder / (name + suffix) for suffix in ("", *("-" + str(run) for run in range(2, 100)))
                      if not (self.cases_folder / (name + suffix)).exists())
        folder.mkdir()
        marks = {"events": int(self.sql(self.rest, "SELECT coalesce(max(id), 0) FROM events")), "backend": self.backend_bytes(),
                 "envelopes": len(self.envelopes), "requests": len(self.requests)}
        accounts = [self.signed(name + "-" + str(index)) for index in range(int(body.get("accounts", 1)))]
        self.cases[name] = Case(name, accounts, folder, marks)
        self.log("stack", "case", name, "begun with", len(accounts), "accounts")
        return {"accounts": [{"email": account.email, "session": str(session)} for account, session in accounts]}

    def browser(self, name, body):
        case = self.cases[name]
        answer = self.run_browser(case.accounts[int(body.get("account", 0))][1], body["command"], body.get("arguments", {}),
                                  case.folder / "browser.log")
        case.ids.update(filter(None, [answer.get("tree"), *answer.get("steps", {}).values()]))
        return answer

    # Coach's conversations seeded for an account as room_seed.mjs seeds the Coach suite's, or read back once the phone has
    # applied the proposal: whether it ran clean.
    def coach(self, name, body):
        case = self.cases[name]
        arguments = ["read-back"] if body.get("readBack") else []
        with (case.folder / "seed.log").open("a") as log:
            run = subprocess.run(["node", str(ROOT / "tools/coach-e2e/room_seed.mjs"), *arguments],
                                 env={**os.environ, "PORT": str(self.backend_port), "WM_COACH_E2E_SESSION": str(case.accounts[int(body.get("account", 0))][1])},
                                 stdout=log, stderr=subprocess.STDOUT, timeout=150)
        return {"ok": run.returncode == 0}

    def page(self, name, body):
        case = self.cases[name]
        run = subprocess.run(["node", str(ROOT / "tools/roadmap-e2e/page.mjs"), self.web_origin + body["path"], str(case.folder / "page.png"),
                              json.dumps(body.get("words", []))], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=150)
        (case.folder / "page.log").write_text(run.stdout)
        lines = [line for line in run.stdout.splitlines() if line.startswith("{")]
        return json.loads(lines[-1]) if lines else {"found": [], "failed": True}

    def mailed(self, body):
        code = ((body.get("template") or {}).get("variables") or {}).get("sign_in_code")
        address = body.get("to")
        with self.guard:
            if code and isinstance(address, str):
                self.codes[address.lower()] = code
                self.guard.notify_all()
        self.log("stack", "mail", "code" if code else "link")
        return {"id": "local-" + secrets.token_hex(4)}

    # The newest code mailed to the case's account, once the backend has sent it.
    def code(self, name, index):
        address = self.cases[name].accounts[index][0].email
        with self.guard:
            self.guard.wait_for(lambda: address in self.codes, SIGN_IN_WAIT)
            return {"code": self.codes.pop(address, "")}

    def fault(self, kind, body):
        if kind == "away":
            self.away = True
            self.network.close()
        elif kind == "back":
            self.away = False
        elif kind == "fail":
            with self.guard:
                self.failures[body["route"]] = int(body.get("times", 1))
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
    # asks for have come: its events, the server's write lines, the origin's requests and each Sentry event the phone sent,
    # written to the case's folder; and how many of the words the case wrote, with every id its browsers planted, an event
    # or a report carries.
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
        with (self.scratch / "backend.log").open("rb") as log:
            log.seek(case.marks["backend"])
            writes = [line for line in log.read().decode(errors="replace").splitlines() if "write {" in line]
        reports = [item for envelope in self.envelopes[case.marks["envelopes"]:] for item in sentry_events(envelope)]
        (case.folder / "events.json").write_text(json.dumps(events, indent=1))
        (case.folder / "writes.log").write_text("\n".join(writes) + "\n")
        (case.folder / "requests.log").write_text("\n".join(self.requests[case.marks["requests"]:]) + "\n")
        (case.folder / "sentry.json").write_text(json.dumps(reports, indent=1))
        words = [word for word in set(body.get("words", [])) | case.ids if len(word) >= 3]
        told = json.dumps([event["props"] for event in events], ensure_ascii=False)
        sent = "".join(envelope.decode(errors="replace") for envelope in self.envelopes[case.marks["envelopes"]:])
        leaks = {"events": sum(1 for word in words if word in told), "reports": sum(1 for word in words if word in sent)}
        (case.folder / "leaks.json").write_text(json.dumps(leaks))
        for _, session in case.accounts:
            session.unlink(missing_ok=True)
        self.log("stack", "case", name, "ended:", len(events), "events,", len(writes), "write lines,", len(reports), "reports")
        operations = Counter(" ".join(re.findall(r'"(?:operation|outcome)":"([^"]+)"', line)) for line in writes)
        return {"events": [event["name"] for event in events], "writes": dict(operations),
                "reports": [{"operation": str(report["tags"].get("operation", "")), "kind": str(report["tags"].get("failure_kind", ""))}
                            for report in reports], "leaks": leaks}

    def hold(self):
        (self.scratch / "suite.json").write_text(json.dumps(self.values(), indent=1))
        os.chmod(self.scratch / "suite.json", 0o600)
        print("serving", json.dumps({"suite": str(self.scratch / "suite.json")}), flush=True)
        try:
            time.sleep(self.args.suite_seconds)
        except SystemExit:
            pass

    def close(self):
        for session in self.sessions.glob("*.json"):
            session.unlink(missing_ok=True)
        (self.scratch / "suite.json").unlink(missing_ok=True)
        super().close()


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
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend-binary", type=Path, required=True)
    parser.add_argument("--ai-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--command-file", type=Path, help="the suite's command, a JSON argv array; with none the stack serves until it is stopped")
    parser.add_argument("--client-cwd", type=Path, default=ROOT)
    parser.add_argument("--database-prefix", default="wm_drive_")
    parser.add_argument("--ports", type=int, nargs=5, default=[18088, 18092, 18094, 18093, 18091],
                        help="backend, AI service, provider, AI service internal, the phone's origin")
    parser.add_argument("--control-port", type=int, default=18095)
    parser.add_argument("--web-port", type=int, default=15173)
    parser.add_argument("--suite-seconds", type=int, default=5400, help="the longest the suite may run, or the stack serve")
    args = parser.parse_args()
    LocalStack.stop_on_signals()
    stack = DriveStack(args)
    code = 1
    try:
        stack.start()
        if args.command_file:
            code = stack.run_suite(json.loads(args.command_file.read_text()), args.client_cwd, stack.values(), args.suite_seconds)
        else:
            stack.hold()
    finally:
        stack.close()
    evidence = stack.evidence()
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    print("suite exit" if args.command_file else "served", code if args.command_file else "", json.dumps(evidence))
    if RoomStack.exposed(evidence):
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code if args.command_file else 0)


if __name__ == "__main__":
    main()
