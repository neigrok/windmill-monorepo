#!/usr/bin/env python3
# Journal Talk through the real door (journal-talk.md §9): the backend signing passes for `journal.talk`, the AI service
# transcribing through a realtime provider the stack plays, and one origin in front, then the suite the command file names.
# Each case begins at the control listener with an account of its own holding Windmill One; once the suite has run, the
# stack checks one settled charge a session in the ledger, the events the phone posted, and that no log holds a word the
# provider said, a session, a pass or a callId, and writes `evidence.json`.
import argparse
import base64
from decimal import Decimal
import hashlib
import http.client
import http.server
import json
import math
import os
from pathlib import Path
import re
import secrets
import signal
import socketserver
import struct
import subprocess
import sys
import threading
import time
import tomllib
import urllib.parse

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, Origin, wait_for  # noqa: E402

USE = "journal.talk"
BYTES_PER_SECOND = 48_000
SLICE_SECONDS = 60
SETTLE_BOUND = 60
EVENTS_BOUND = 90
SYLLABLES = ("zor", "vex", "plim", "quan", "dle", "thra", "miv", "oks", "pel", "ruv", "sid", "tav", "glo", "nup", "wex", "fen")


def receive_frame(connection):
    def take(length):
        data = bytearray()
        while len(data) < length:
            chunk = connection.recv(length - len(data))
            if not chunk:
                raise EOFError
            data.extend(chunk)
        return bytes(data)
    first, second = take(2)
    length = second & 127
    if length == 126:
        length = struct.unpack("!H", take(2))[0]
    if length == 127:
        length = struct.unpack("!Q", take(8))[0]
    mask = take(4) if second & 128 else None
    data = take(length)
    if mask:
        data = bytes(value ^ mask[index % 4] for index, value in enumerate(data))
    return first & 15, data


def send_frame(connection, opcode, data):
    length = len(data)
    head = bytes([128 | opcode, length if length < 126 else 126 if length <= 65535 else 127])
    if length >= 126:
        head += struct.pack("!H" if length <= 65535 else "!Q", length)
    connection.sendall(head + data)


# What the provider heard and said in one session: the sentences of its turns in the order they were committed, the words
# of the turn under way it has sent so far, and whether the service has closed the session.
class Spoken:
    def __init__(self):
        self.settled = []
        self.arriving = []
        self.closed = False


# The made-up words the played provider says: a sentence a turn of three sentinel tokens, each two made-up syllables and the
# turn's number in the run, so every turn of every session says its own words and a word found in a log names its turn.
class Words:
    def __init__(self):
        self.played = []
        self.turns = 0
        self.case = None
        self.lock = threading.Lock()

    def sentence(self):
        with self.lock:
            self.turns += 1
            tokens = ["".join(secrets.choice(SYLLABLES) for _ in range(2)) + str(self.turns) for _ in range(3)]
            self.played += tokens
            return " ".join(tokens) + "."

    def session(self):
        with self.lock:
            spoken = Spoken()
            if self.case:
                self.case.spoken.append(spoken)
            return spoken


# OpenAI's realtime transcription session as the service's adapter speaks it (services/ai/crates/providers/src/realtime.rs):
# the session configured, audio appended, a turn finished by a commit. A turn whose audio holds speech is a sentence: its
# words arrive as deltas while its speech does, the last after the commit, then its final transcript with the audio's
# duration as usage; a turn of silence is an empty transcript, and a commit of nothing is the provider's error.
class Provider(socketserver.BaseRequestHandler):
    def handle(self):
        stack = self.server.stack
        connection = self.request
        head = bytearray()
        while not head.endswith(b"\r\n\r\n"):
            byte = connection.recv(1)
            if not byte:
                return
            head.extend(byte)
        lines = head.decode("latin-1").split("\r\n")
        fields = {name.strip().lower(): value.strip() for name, value in (line.split(":", 1) for line in lines[1:] if ":" in line)}
        if not lines[0].startswith("GET /v1/realtime?intent=transcription ") or not fields.get("authorization", "").startswith("Bearer "):
            connection.sendall(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
            return
        accepted = base64.b64encode(hashlib.sha1((fields["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        connection.sendall(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: "
                            + accepted + "\r\nx-request-id: req_" + secrets.token_hex(8) + "\r\n\r\n").encode())
        spoken = stack.words.session()
        stack.log("provider", "session opened")
        self.say({"type": "session.created", "session": {"type": "transcription"}})
        audio = speech = 0
        item, previous, sentence = None, None, []
        try:
            while True:
                opcode, data = receive_frame(connection)
                if opcode == 9:
                    send_frame(connection, 10, data)
                    continue
                if opcode == 8:
                    send_frame(connection, 8, data[:2])
                    break
                if opcode != 1:
                    continue
                event = json.loads(data)
                if event["type"] == "session.update":
                    self.say({"type": "session.updated", "session": event["session"]})
                elif event["type"] == "input_audio_buffer.append":
                    pcm = base64.b64decode(event["audio"])
                    audio += len(pcm)
                    if any(pcm):
                        if not sentence:
                            item, sentence = "item_" + secrets.token_hex(8), stack.words.sentence().split(" ")
                        speech += len(pcm)
                        while len(spoken.arriving) < len(sentence) - 1 and speech >= (len(spoken.arriving) + 1) * BYTES_PER_SECOND * 3 // 10:
                            self.delta(item, sentence, spoken)
                elif event["type"] == "input_audio_buffer.commit":
                    if audio == 0:
                        self.say({"type": "error", "error": {"type": "invalid_request_error", "code": "input_audio_buffer_commit_empty"}})
                        continue
                    item = item or "item_" + secrets.token_hex(8)
                    self.say({"type": "input_audio_buffer.committed", "item_id": item, "previous_item_id": previous})
                    while sentence and len(spoken.arriving) < len(sentence):
                        self.delta(item, sentence, spoken)
                    transcript = " ".join(sentence)
                    self.say({"type": "conversation.item.input_audio_transcription.completed", "item_id": item, "content_index": 0,
                              "transcript": transcript, "usage": {"type": "duration", "seconds": math.ceil(audio / BYTES_PER_SECOND)}})
                    stack.log("provider", "turn", "seconds=" + str(math.ceil(audio / BYTES_PER_SECOND)), "speech" if sentence else "silence")
                    if transcript:
                        spoken.settled.append(transcript)
                    spoken.arriving = []
                    previous, item, sentence, audio, speech = item, None, [], 0, 0
        except (EOFError, OSError, ValueError):
            pass
        spoken.closed = True
        stack.log("provider", "session closed")

    def say(self, event):
        send_frame(self.request, 1, json.dumps({"event_id": "event_" + secrets.token_hex(8), **event}).encode())

    def delta(self, item, sentence, spoken):
        word = sentence[len(spoken.arriving)]
        self.say({"type": "conversation.item.input_audio_transcription.delta", "item_id": item, "content_index": 0,
                  "delta": ("" if not spoken.arriving else " ") + word})
        spoken.arriving.append(word)


# One case of the suite as the stack keeps it: its account, the allowance it was given, what its events must say, the
# ledger as it stood at its begin, what the provider said in each of its sessions, the faults injected, and its record.
class Case:
    def __init__(self, name, account, allowance, ends, recovered):
        self.name, self.account, self.allowance, self.ends, self.recovered = name, account, allowance, ends, recovered
        self.began, self.began_wall = time.monotonic(), time.time()
        self.spoken = []
        self.faults = []
        self.record = None
        self.retried = False


# The listener the suite's test process calls, on a port the phone never sees.
class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        parts = self.path.strip("/").split("/")
        if len(parts) == 3 and parts[0] == "case" and parts[2] == "state":
            return self.answer(200, self.server.stack.state(parts[1]))
        self.answer(404, {"error": "unknown"})

    def do_POST(self):
        stack = self.server.stack
        parts = self.path.strip("/").split("/")
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        try:
            if len(parts) == 3 and parts[0] == "case" and parts[2] == "begin":
                return self.answer(200, stack.begin(parts[1], body))
            if len(parts) == 3 and parts[0] == "case" and parts[2] == "end":
                return self.answer(200, stack.end(parts[1]))
            if len(parts) == 2 and parts[0] == "fault" and parts[1] in ("cut", "silence", "hold", "clear"):
                return self.answer(200, stack.fault(parts[1]))
        except (KeyError, ValueError) as error:
            return self.answer(400, {"error": type(error).__name__})
        self.answer(404, {"error": "unknown"})

    def answer(self, status, value):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class TalkStack(LocalStack):
    def __init__(self, args):
        super().__init__(args.scratch, args.database_prefix, args.backend_binary, args.ai_binary)
        self.args = args
        self.backend_port, self.ai_port, self.internal_port, self.provider_port, self.origin_port, self.control_port = args.ports
        self.origin = "http://127.0.0.1:" + str(self.origin_port)
        self.owners = ["talk-" + secrets.token_hex(4) + "@example.com" for _ in range(args.accounts)]
        self.words = Words()
        self.cases = {}
        self.passes = []
        self.session_file = self.scratch / "session.json"
        price = next(model for model in tomllib.loads((ROOT / "services/ai/config/prices.toml").read_text())["models"]
                     if model["model"] == "gpt-live-transcribe")
        self.slice_nanos = int(Decimal(price["audio_per_minute"]) * 10**9 * SLICE_SECONDS / 60)

    def start(self):
        provider = socketserver.ThreadingTCPServer(("127.0.0.1", self.provider_port), Provider)
        provider.daemon_threads = True
        provider.stack = self
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        self.servers.append(provider)
        self.serve(Origin, self.origin_port)
        self.serve(Control, self.control_port)
        self.start_backend(self.backend_port, self.origin, self.owners, [USE])
        self.start_ai(self.ai_port, self.internal_port, {"AI_OPENAI_KEY": "local-fixture",
                      "AI_OPENAI_URL": "ws://127.0.0.1:" + str(self.provider_port) + "/v1/realtime?intent=transcription"})

    # The passes the phone fetched, for the log scan.
    def heard(self, method, path, headers, body, status, answer):
        super().heard(method, path, headers, body, status, answer)
        if path == "/v1/ai/passes" and status == 200 and answer:
            self.passes.append(json.loads(answer)["pass"])

    def ledger(self, query):
        return [line.split("|") for line in self.sql(self.ai_database, query).splitlines() if line]

    # A case's account, signed in and written to the session file the suite reads, holds Windmill One as an owner: a pass
    # the backend signs for it and a read of its allowance open its owner grant, which `short` leaves one LIVE_SLICE of.
    def begin(self, name, body):
        allowance = body.get("allowance", "funded")
        if allowance not in ("funded", "short") or not self.owners:
            raise ValueError
        if name in self.cases:
            self.cases[name].retried = True
            attempt = name + " attempt " + str(sum(1 for key in self.cases if key == name or key.startswith(name + " attempt ")))
            self.cases[attempt] = self.cases.pop(name)
        self.network.reset()
        account = Account(self.owners.pop(0))
        self.sign_in(account)
        account.write(self.session_file)
        signed = self.fetch(self.backend_port, "POST", "/v1/ai/passes", account.token, {"client": "ios", "use": USE, "version": 1})
        self.passes.append(signed["pass"])
        self.fetch(self.ai_port, "GET", "/v1/allowance", signed["pass"])
        budget, limit = self.ledger("SELECT b.id,b.limit_nanos FROM ai_grants g JOIN ai_budgets b ON b.id=g.budget_id WHERE g.account_id='"
                                    + account.id + "' AND g.source='owner'")[0]
        if allowance == "short":
            self.sql(self.ai_database, "UPDATE ai_budgets SET spent=" + str(int(limit) - self.slice_nanos) + " WHERE id=" + budget)
        case = Case(name, account, allowance, body.get("ends"), body.get("recovered"))
        case.budget = budget
        case.spent, case.limit = (int(value) for value in self.ledger("SELECT spent,limit_nanos FROM ai_budgets WHERE id=" + budget)[0])
        self.cases[name] = case
        self.words.case = case
        self.log("stack", "begin", name, allowance)
        return {"allowance": allowance, "remainingNanos": case.limit - case.spent}

    def fetch(self, port, method, path, bearer, value=None):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
        try:
            body = None if value is None else json.dumps(value)
            connection.request(method, path, body, {"Authorization": "Bearer " + bearer, "Content-Type": "application/json"})
            response = connection.getresponse()
            data = response.read()
            if response.status != 200:
                raise SystemExit(method + " " + path + " answered " + str(response.status))
            return json.loads(data)
        finally:
            connection.close()

    def state(self, name):
        case = self.cases[name]
        return {"sessions": [{"settled": list(spoken.settled), "arriving": list(spoken.arriving), "closed": spoken.closed}
                             for spoken in case.spoken],
                "held": self.network.held(), "live": sum(1 for line in self.network.lines if line.state == "passing")}

    def fault(self, kind):
        getattr(self.network, kind)()
        if self.words.case and kind != "clear":
            self.words.case.faults.append({"fault": kind, "atSeconds": round(time.monotonic() - self.words.case.began, 1)})
        self.log("stack", "fault", kind)
        return {"fault": kind}

    # Every session the case opened, once each has ended within SETTLE_BOUND: its state, why it stopped, its seconds of
    # audio, its charge and the spend events that carry it; one charge is a settled call whose one spend event is its charge.
    def end(self, name):
        case = self.cases[name]
        calls = lambda: self.ledger("SELECT state,coalesce(stop,''),coalesce(code,''),audio_seconds,coalesce(charged,-1),"
                                    "(SELECT count(*) FROM ai_spend_events e WHERE e.call_id=c.id),"
                                    "(SELECT coalesce(sum(delta),0) FROM ai_spend_events e WHERE e.call_id=c.id) "
                                    "FROM ai_calls c WHERE principal_id='" + case.account.id + "' ORDER BY id")
        deadline = time.monotonic() + SETTLE_BOUND
        while any(row[0] in ("reserved", "dispatched") for row in calls()) and time.monotonic() < deadline:
            time.sleep(0.5)
        rows = calls()
        sessions = [{"state": state, "stop": stop, "code": code, "seconds": int(seconds), "chargedNanos": int(charged),
                     "spendEvents": int(events), "spentNanos": int(spent)} for state, stop, code, seconds, charged, events, spent in rows]
        spent, held = (int(value) for value in self.ledger("SELECT spent,held FROM ai_budgets WHERE id=" + case.budget)[0])
        charged = sum(max(session["chargedNanos"], 0) for session in sessions)
        answer = {"sessions": len(sessions), "settled": sum(1 for session in sessions if session["state"] == "settled"),
                  "open": sum(1 for session in sessions if session["state"] in ("reserved", "dispatched")),
                  "charges": sum(1 for session in sessions if session["state"] == "settled" and session["chargedNanos"] > 0
                                 and session["spendEvents"] == 1 and session["spentNanos"] == session["chargedNanos"]),
                  "boundSeconds": SETTLE_BOUND}
        case.record = {**answer, "allowance": case.allowance, "ledger": sessions, "chargedNanos": charged,
                       "budgetBalanced": spent - case.spent == charged and held == 0, "withinAllowance": charged <= case.limit - case.spent,
                       "providerSessions": len(case.spoken), "providerTurns": sum(len(spoken.settled) for spoken in case.spoken),
                       "faults": case.faults, "seconds": round(time.monotonic() - case.began, 1)}
        self.log("stack", "end", name, answer["sessions"], answer["settled"], answer["open"], answer["charges"])
        return answer

    def run_suite(self):
        command = json.loads(self.args.command_file.read_text())
        values = {"WM_TALK_E2E_SERVER": self.origin, "WM_TALK_E2E_SESSION": str(self.session_file),
                  "WM_TALK_E2E_CONTROL": "http://127.0.0.1:" + str(self.control_port)}
        env = {**os.environ, **values, **{"TEST_RUNNER_" + name: value for name, value in values.items()}}
        self.suite_began = time.time()
        with (self.scratch / "suite.log").open("ab") as log:
            suite = subprocess.Popen(command, cwd=self.args.client_cwd, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
            try:
                return suite.wait(timeout=self.args.suite_seconds)
            except subprocess.TimeoutExpired:
                os.killpg(suite.pid, signal.SIGKILL)
                suite.wait(timeout=30)
                self.log("stack", "the suite ran past its time")
                return 124
            finally:
                self.suite_ended = time.time()

    # The events each case's session posted, by name with their properties, and whether they say what the case expects:
    # its take started; its take ended with the cause it should, or never ended where the app was ended during it; and the
    # pages a recovery wrote. Delivery is the phone's queue's, so the events are awaited within EVENTS_BOUND.
    def events_of(self, case):
        return [{"name": event["name"], "props": event["props"], "atSeconds": round(event["clientMs"] / 1000 - case.began_wall, 1)}
                for event in self.events if event["session"] == case.account.token and event["name"].startswith("journal_talk_")]

    def events_hold(self, case):
        events = self.events_of(case)
        named = lambda name: [event["props"] for event in events if event["name"] == name]
        ended = named("journal_talk_ended")
        return (len(named("journal_talk_started")) >= 1
                and (ended == [] if case.ends is None else any(props.get("cause") == case.ends for props in ended))
                and (case.recovered is None or any(str(props.get("written")) == str(case.recovered) for props in named("journal_talk_recovered"))))

    def await_events(self):
        deadline = time.monotonic() + EVENTS_BOUND
        while time.monotonic() < deadline and not all(self.events_hold(case) for case in self.cases.values()):
            time.sleep(1)

    # What no log may hold: every word the provider said, every session, every pass the backend issued (to the phone and to
    # the stack) and every callId the service admitted.
    def unlogged(self):
        call_ids = [row[0] for row in self.ledger("SELECT DISTINCT caller_id FROM ai_calls")]
        return {"word": set(self.words.played), "session": {case.account.token for case in self.cases.values()},
                "pass": set(self.passes), "callId": set(call_ids)}

    # The app process's unified log over the suite's window, read from the simulator booted again where the suite shut it
    # down, in two files: the app's own lines (`app-unified.log`) and those of the system's frameworks inside the process,
    # a `com.apple.` subsystem's, XCTest's agent among them (`app-frameworks.log`); none where it could not be read.
    def unified_log(self):
        if not self.args.simulator:
            return None, None
        path, frameworks = self.scratch / "app-unified.log", self.scratch / "app-frameworks.log"
        subprocess.run(["xcrun", "simctl", "bootstatus", self.args.simulator, "-b"], capture_output=True, timeout=600)
        start = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(self.suite_began - 5))
        end = time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(self.suite_ended + 5))
        shown = subprocess.run(["xcrun", "simctl", "spawn", self.args.simulator, "log", "show", "--start", start, "--end", end,
                                "--info", "--debug", "--style", "compact", "--predicate", 'process == "Windmill"'],
                               capture_output=True, timeout=600)
        if shown.returncode != 0:
            return None, None
        files = {False: [], True: []}
        system = False
        for line in shown.stdout.splitlines(keepends=True):
            if re.match(rb"\d{4}-\d\d-\d\d ", line):
                system = re.search(rb"\] \[com\.apple\.", line) is not None
            files[system].append(line)
        path.write_bytes(b"".join(files[False]))
        frameworks.write_bytes(b"".join(files[True]))
        return path, frameworks


# One hit names the file and the kind of secret, never the secret. A product log that holds one is removed once scanned.
def scan(files, secrets_by_kind):
    hits = []
    for path in files:
        if path is None or not path.exists():
            continue
        text = path.read_bytes()
        found = sorted({kind for kind, values in secrets_by_kind.items() for value in values if value and value.encode() in text})
        hits += [{"file": path.name, "kind": kind} for kind in found]
    return hits


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend-binary", type=Path, required=True)
    parser.add_argument("--ai-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--command-file", type=Path, required=True, help="the suite's command, a JSON argv array")
    parser.add_argument("--client-cwd", type=Path, default=ROOT)
    parser.add_argument("--simulator", help="the suite's simulator, whose unified log the scan reads")
    parser.add_argument("--database-prefix", default="wm_talk_e2e_")
    parser.add_argument("--ports", type=int, nargs=6, default=[8412, 8413, 8414, 8415, 8416, 8417],
                        help="backend, AI service public, AI service internal, provider, the phone's origin, control")
    parser.add_argument("--accounts", type=int, default=8, help="accounts holding Windmill One, one a case")
    parser.add_argument("--suite-seconds", type=int, default=2100)
    args = parser.parse_args()
    if args.scratch.exists() and any(args.scratch.iterdir()):
        raise SystemExit("the scratch folder must be empty")
    stack = TalkStack(args)
    code, secrets_by_kind, unified, frameworks = 1, {}, None, None
    try:
        stack.start()
        code = stack.run_suite()
        stack.await_events()
        secrets_by_kind = stack.unlogged()
        unified, frameworks = stack.unified_log()
    finally:
        stack.close()
        stack.session_file.unlink(missing_ok=True)
    device = Path.home() / "Library/Logs/CoreSimulator" / (args.simulator or "-") / "system.log"
    products = [stack.scratch / name for name in ("backend.log", "ai.log", "origin.log", "provider.log", "stack.log")] + [unified, device]
    hits = scan(products, secrets_by_kind)
    suite_hits = scan([stack.scratch / "suite.log", frameworks], secrets_by_kind)
    for path in (unified, frameworks):
        if path and any(hit["file"] == path.name for hit in hits + suite_hits):
            path.unlink()
    cases = {name: {**(case.record or {"ended": False}), "events": stack.events_of(case), "eventsHold": stack.events_hold(case),
                    "retried": case.retried} for name, case in stack.cases.items()}
    evidence = {"suiteExit": code, "cases": cases, "leaks": stack.leaks, "passesIssued": len(secrets_by_kind.get("pass", ())),
                "callIds": len(secrets_by_kind.get("callId", ())), "wordsPlayed": len(secrets_by_kind.get("word", ())),
                "scan": {"files": [path.name for path in products if path and path.exists()], "hits": hits},
                "frameworkAndSuiteScan": {"files": ["suite.log"] + ([frameworks.name] if frameworks else []), "hits": suite_hits}}
    (stack.scratch / "evidence.json").write_text(json.dumps(evidence, indent=1))
    failures = [name for name, case in cases.items() if not case["retried"] and (
                not case.get("sessions") or case["sessions"] != case["settled"] or case["open"] or case["charges"] != case["sessions"]
                or not case["budgetBalanced"] or not case["withinAllowance"] or not case["eventsHold"])]
    if args.simulator and unified is None:
        failures.append("the app's unified log was not read")
    if code != 0 or failures or hits or stack.leaks or not cases:
        raise SystemExit("the stack's evidence fails: suite " + str(code) + ", cases " + ", ".join(failures) + ", "
                         + str(len(hits)) + " log hits; see " + str(stack.scratch / "evidence.json"))
    print("the suite and the stack's checks passed; see " + str(stack.scratch / "evidence.json"))


if __name__ == "__main__":
    main()
