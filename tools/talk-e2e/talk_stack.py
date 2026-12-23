#!/usr/bin/env python3
# Journal Talk through the real door (journal-talk.md §9): the backend signing passes for `journal.talk`, the AI service
# transcribing through a realtime provider the stack plays, and one origin in front, then the suite the command file names.
# Each case begins at the control listener with an account of its own holding Windmill One and names the events and
# reports it must cause; once the suite has run, the stack reads every case's ledger again for one settled charge a
# session, checks the events and the Sentry reports the phone sent, and that no log holds a word the provider said, a
# session, a pass or a callId, and writes `evidence.json`.
import argparse
import base64
from decimal import Decimal
import hashlib
import http.client
import http.server
import json
import math
from pathlib import Path
import re
import secrets
import socketserver
import struct
import subprocess
import sys
import threading
import time
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "local-stack"))
from local_stack import ROOT, Account, LocalStack, Origin  # noqa: E402

USE = "journal.talk"
BYTES_PER_SECOND = 48_000
SLICE_SECONDS = 60
SETTLE_BOUND = 60
EVENTS_BOUND = 90
MAX_FRAME = 1 << 20
SYLLABLES = ("zor", "vex", "plim", "quan", "dle", "thra", "miv", "oks", "pel", "ruv", "sid", "tav", "glo", "nup", "wex", "fen")
# The app process's lines a hit is expected in, by subsystem and the kind of secret, each the platform's or the test's and
# not the app's own: the network stack names each request's URL, a callId in its path; XCTest's agent describes the screen.
FRAMEWORKS = {("com.apple.network", "callId"), ("com.apple.CFNetwork", "callId"), ("com.apple.dt.xctest", "word")}
# What an event may carry that its case does not name: the labels the app's telemetry puts on every event, and those of a
# take that follow the clock, its start's wait and its end's length bucket, turns and commits.
METADATA = {"platform", "version", "build", "release", "environment"}
CLOCK = {"wait", "seconds", "turns", "commits"}
LOG_LINE = re.compile(rb"^\d{4}-\d\d-\d\d \S+ +\S+ +Windmill\[[^\]]+\] (?:\[([^\]:]+):([^\]]*)\])?")


# One WebSocket message from the service's adapter, its fragments joined; a frame above MAX_FRAME ends the session.
def receive_message(connection):
    def take(length):
        data = bytearray()
        while len(data) < length:
            chunk = connection.recv(length - len(data))
            if not chunk:
                raise EOFError
            data.extend(chunk)
        return bytes(data)
    message, kind = bytearray(), None
    while True:
        first, second = take(2)
        length = second & 127
        if length == 126:
            length = struct.unpack("!H", take(2))[0]
        if length == 127:
            length = struct.unpack("!Q", take(8))[0]
        if length > MAX_FRAME:
            raise EOFError
        mask = take(4) if second & 128 else None
        data = take(length)
        if mask:
            data = bytes(value ^ mask[index % 4] for index, value in enumerate(data))
        opcode = first & 15
        if opcode >= 8:
            return opcode, data
        kind = kind if opcode == 0 else opcode
        message.extend(data)
        if first & 128:
            return kind, bytes(message)


def send_frame(connection, opcode, data):
    length = len(data)
    head = bytes([128 | opcode, length if length < 126 else 126 if length <= 65535 else 127])
    if length >= 126:
        head += struct.pack("!H" if length <= 65535 else "!Q", length)
    connection.sendall(head + data)


# What the provider heard and said in one session: the sentences of its turns in the order they were committed, the words
# of the turn under way it has sent so far, the seconds of audio it heard as the service counts them (each turn rounded up
# to a second), and whether the service has closed the session.
class Spoken:
    def __init__(self):
        self.settled = []
        self.arriving = []
        self.seconds = 0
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


# The provider's listener, which takes its address again at once, so a run right after another on the same ports starts.
class ProviderServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


# OpenAI's realtime transcription session as the service's adapter speaks it (services/ai/crates/providers/src/realtime.rs):
# the session configured, audio appended, a turn finished by a commit. A turn whose audio holds speech is a sentence: its
# words arrive as deltas while its speech does, the last after the commit, then its final transcript with the audio's
# duration as usage; a turn of silence is an empty transcript, and a commit of nothing is the provider's error.
class Provider(socketserver.BaseRequestHandler):
    def handle(self):
        stack = self.server.stack
        connection = self.request
        head = bytearray()
        while not head.endswith(b"\r\n\r\n") and len(head) < 16384:
            byte = connection.recv(1)
            if not byte:
                return
            head.extend(byte)
        lines = head.decode("latin-1").split("\r\n")
        fields = {name.strip().lower(): value.strip() for name, value in (line.split(":", 1) for line in lines[1:] if ":" in line)}
        if (not lines[0].startswith("GET /v1/realtime?intent=transcription ") or not fields.get("authorization", "").startswith("Bearer ")
                or not fields.get("sec-websocket-key")):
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
                opcode, data = receive_message(connection)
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
                    transcript, seconds = " ".join(sentence), math.ceil(audio / BYTES_PER_SECOND)
                    self.say({"type": "conversation.item.input_audio_transcription.completed", "item_id": item, "content_index": 0,
                              "transcript": transcript, "usage": {"type": "duration", "seconds": seconds}})
                    stack.log("provider", "turn", "seconds=" + str(seconds), "speech" if sentence else "silence")
                    if transcript:
                        spoken.settled.append(transcript)
                    spoken.seconds += seconds
                    spoken.arriving = []
                    previous, item, sentence, audio, speech = item, None, [], 0, 0
        except (EOFError, OSError, ValueError, KeyError):
            pass
        spoken.seconds += math.ceil(audio / BYTES_PER_SECOND)
        spoken.closed = True
        stack.log("provider", "session closed")

    def say(self, event):
        send_frame(self.request, 1, json.dumps({"event_id": "event_" + secrets.token_hex(8), **event}).encode())

    def delta(self, item, sentence, spoken):
        word = sentence[len(spoken.arriving)]
        self.say({"type": "conversation.item.input_audio_transcription.delta", "item_id": item, "content_index": 0,
                  "delta": ("" if not spoken.arriving else " ") + word})
        spoken.arriving.append(word)


# One case of the suite as the stack keeps it: its account, the allowance it was given, the events and reports it must
# cause, the ledger as it stood at its begin, what the provider said in each of its sessions, the faults injected, the
# results the phone read, what its end answered, and whether its test was begun again after it.
class Case:
    def __init__(self, name, account, allowance, events, reports):
        self.name, self.account, self.allowance, self.events, self.reports = name, account, allowance, events, reports
        self.began, self.began_wall = time.monotonic(), time.time()
        self.spoken = []
        self.faults = []
        self.results = 0
        self.answered = None
        self.retried = False


# The listener the suite's test process calls, on a port the stack tells the suite alone.
class Control(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        parts = self.path.strip("/").split("/")
        if len(parts) == 3 and parts[0] == "case" and parts[2] == "state":
            return self.answer(200, self.server.stack.state(parts[1]))
        if len(parts) == 3 and parts[0] == "case" and parts[2] == "events" and parts[1] in self.server.stack.cases:
            return self.answer(200, self.server.stack.events_of(self.server.stack.cases[parts[1]]))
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
        except (KeyError, ValueError, TypeError) as error:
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
        super().__init__(args.scratch, args.database_prefix, args.backend_binary, args.ai_binary, args.ports)
        self.args = args
        self.backend_port, self.ai_port, self.internal_port, self.provider_port, self.origin_port, self.control_port = args.ports
        self.origin = "http://127.0.0.1:" + str(self.origin_port)
        self.owners = ["talk-" + secrets.token_hex(4) + "@example.com" for _ in range(args.accounts)]
        self.words = Words()
        self.cases = {}
        self.passes = []
        price = next(model for model in tomllib.loads((ROOT / "services/ai/config/prices.toml").read_text())["models"]
                     if model["model"] == "gpt-live-transcribe")
        self.slice_nanos = int(Decimal(price["audio_per_minute"]) * 10**9 * SLICE_SECONDS / 60)

    def start(self):
        provider = ProviderServer(("127.0.0.1", self.provider_port), Provider)
        provider.stack = self
        threading.Thread(target=provider.serve_forever, daemon=True).start()
        self.servers.append(provider)
        self.serve(Origin, self.origin_port)
        self.serve(Control, self.control_port)
        self.start_backend(self.backend_port, self.origin, self.owners, [USE])
        self.start_ai(self.ai_port, self.internal_port, {"AI_OPENAI_KEY": "local-fixture",
                      "AI_OPENAI_URL": "ws://127.0.0.1:" + str(self.provider_port) + "/v1/realtime?intent=transcription"})

    # The passes the phone fetched, for the log scan, and the results of the case's sessions it read.
    def heard(self, method, path, headers, body, status, answer):
        super().heard(method, path, headers, body, status, answer)
        if path == "/v1/ai/passes" and status == 200 and answer:
            self.passes.append(json.loads(answer)["pass"])
        if path.startswith("/v1/calls/") and path.endswith("/result") and status == 200 and self.words.case:
            self.words.case.results += 1

    def ledger(self, query):
        return [line.split("|") for line in self.sql(self.ai_database, query).splitlines() if line]

    # A case's account, signed in and written to the session file the suite reads, holds Windmill One as an owner: a pass
    # the backend signs for it and a read of its allowance open its owner grant, which `short` leaves one LIVE_SLICE of. A
    # case begun again keeps its earlier attempt, marked retried.
    def begin(self, name, body):
        allowance, events, reports = body.get("allowance", "funded"), body["events"], body.get("reports", [])
        if allowance not in ("funded", "short") or not self.owners or not all(isinstance(event.get("name"), str) for event in events):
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
        case = Case(name, account, allowance, events, reports)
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

    # What the provider has said in each of the case's sessions, the results of them the phone has read, and the live
    # door's connections the origin holds unconnected and those it carries.
    def state(self, name):
        case = self.cases[name]
        return {"sessions": [{"settled": list(spoken.settled), "arriving": list(spoken.arriving), "closed": spoken.closed}
                             for spoken in case.spoken],
                "results": case.results, "held": self.network.count("held"), "live": self.network.count("passing")}

    def fault(self, kind):
        getattr(self.network, kind)()
        if self.words.case and kind != "clear":
            self.words.case.faults.append({"fault": kind, "atSeconds": round(time.monotonic() - self.words.case.began, 1)})
        self.log("stack", "fault", kind)
        return {"fault": kind}

    # The case's money as the ledger holds it now: each session's state, why it stopped, its seconds of audio, its charge
    # and the spend events that carry it; one charge is a settled call whose one spend event is its charge. The grant's
    # spending must have moved by exactly the charges and hold nothing, and each session must have heard what the
    # provider heard, its seconds equal.
    def money(self, case):
        rows = self.ledger("SELECT state,coalesce(stop,''),coalesce(code,''),audio_seconds,coalesce(charged,-1),"
                           "(SELECT count(*) FROM ai_spend_events e WHERE e.call_id=c.id),"
                           "(SELECT coalesce(sum(delta),0) FROM ai_spend_events e WHERE e.call_id=c.id) "
                           "FROM ai_calls c WHERE principal_id='" + case.account.id + "' ORDER BY id")
        sessions = [{"state": state, "stop": stop, "code": code, "seconds": int(seconds), "chargedNanos": int(charged),
                     "spendEvents": int(events), "spentNanos": int(spent)} for state, stop, code, seconds, charged, events, spent in rows]
        spent, held = (int(value) for value in self.ledger("SELECT spent,held FROM ai_budgets WHERE id=" + case.budget)[0])
        charged = sum(max(session["chargedNanos"], 0) for session in sessions)
        heard = [spoken.seconds for spoken in case.spoken]
        counts = {"sessions": len(sessions), "settled": sum(1 for session in sessions if session["state"] == "settled"),
                  "open": sum(1 for session in sessions if session["state"] in ("reserved", "dispatched")),
                  "charges": sum(1 for session in sessions if session["state"] == "settled" and session["chargedNanos"] > 0
                                 and session["spendEvents"] == 1 and session["spentNanos"] == session["chargedNanos"])}
        holds = (counts["settled"] == counts["charges"] == counts["sessions"] and counts["open"] == 0
                 and spent - case.spent == charged and held == 0 and charged <= case.limit - case.spent
                 and len(heard) == len(sessions) and all(session["seconds"] == seconds for session, seconds in zip(sessions, heard)))
        return counts, {"ledger": sessions, "chargedNanos": charged, "providerSeconds": heard,
                        "providerTurns": sum(len(spoken.settled) for spoken in case.spoken), "moneyHolds": holds}

    # The case's sessions once each has ended within SETTLE_BOUND, as counts; the stack reads them again after the suite.
    def end(self, name):
        case = self.cases[name]
        deadline = time.monotonic() + SETTLE_BOUND
        while self.money(case)[0]["open"] and time.monotonic() < deadline:
            time.sleep(0.5)
        case.answered = {**self.money(case)[0], "boundSeconds": SETTLE_BOUND}
        case.ended = round(time.monotonic() - case.began, 1)
        self.log("stack", "end", name, case.answered["sessions"], case.answered["settled"], case.answered["open"], case.answered["charges"])
        return case.answered

    # The `journal_talk_` events the case's session posted, in the order the phone stamped them, by name with their
    # properties; they hold when they are exactly the case's, name by name, each property the case names equal and none
    # the case does not name but METADATA and CLOCK. One the case says `mayCome` is held to that only where it was posted.
    def events_of(self, case):
        posted = sorted((event for event in self.events if event["session"] == case.account.token and event["name"].startswith("journal_talk_")),
                        key=lambda event: event["clientMs"])
        return [{"name": event["name"], "props": event["props"], "atSeconds": round(event["clientMs"] / 1000 - case.began_wall, 1)}
                for event in posted]

    def events_hold(self, case):
        posted = self.events_of(case)
        posted_names = {event["name"] for event in posted}
        named = [event for event in case.events if not event.get("mayCome") or event["name"] in posted_names]
        return (len(posted) == len(named)
                and all(event["name"] == expected["name"]
                        and all(str(event["props"].get(key)) == str(value) for key, value in expected.items() if key not in ("name", "mayCome"))
                        and set(event["props"]) <= set(expected) | METADATA | CLOCK
                        for event, expected in zip(posted, named)))

    def await_events(self):
        deadline = time.monotonic() + EVENTS_BOUND
        while time.monotonic() < deadline and not all(self.events_hold(case) for case in self.cases.values() if not case.retried):
            time.sleep(1)

    # What no log may hold: every word the provider said, every session, every pass the backend issued (to the phone and to
    # the stack) whole and its payload and signature apart, and every callId the service admitted.
    def unlogged(self):
        call_ids = [row[0] for row in self.ledger("SELECT DISTINCT caller_id FROM ai_calls")]
        passes = set(self.passes) | {part for signed in self.passes for part in signed.split(".")[3:]}
        return {"word": set(self.words.played), "session": {case.account.token for case in self.cases.values()},
                "pass": passes, "callId": set(call_ids)}

    # The app process's unified log over the suite's window, named in UTC whatever zone the simulator keeps, read from the
    # simulator booted again where the suite shut it down, in two files: the app's own lines (`app-unified.log`) and those
    # whose own subsystem field is a `com.apple.` one, the system's frameworks' inside the process (`app-frameworks.log`).
    # Answers the files and their lines' counts, or none where it could not be read.
    def unified_log(self):
        path, frameworks = self.scratch / "app-unified.log", self.scratch / "app-frameworks.log"
        subprocess.run(["xcrun", "simctl", "bootstatus", self.args.simulator, "-b"], capture_output=True, timeout=600)
        start = time.strftime("%Y-%m-%d %H:%M:%S+0000", time.gmtime(self.suite_began - 5))
        end = time.strftime("%Y-%m-%d %H:%M:%S+0000", time.gmtime(self.suite_ended + 5))
        shown = subprocess.run(["xcrun", "simctl", "spawn", self.args.simulator, "log", "show", "--start", start, "--end", end,
                                "--info", "--debug", "--style", "compact", "--predicate", 'process == "Windmill"'],
                               capture_output=True, timeout=600)
        if shown.returncode != 0:
            return None
        files, counts, system = {False: [], True: []}, {False: 0, True: 0}, False
        for line in shown.stdout.splitlines(keepends=True):
            header = LOG_LINE.match(line)
            if header:
                system = (header.group(1) or b"").startswith(b"com.apple.")
                counts[system] += 1
            files[system].append(line)
        path.write_bytes(b"".join(files[False]))
        frameworks.write_bytes(b"".join(files[True]))
        return path, frameworks, {"appLines": counts[False], "frameworkLines": counts[True]}


# One hit names the file and the kind of secret, never the secret; the scan is of the exact values unlogged() names.
def scan(files, secrets_by_kind):
    hits = []
    for path in files:
        if path is None or not path.exists():
            continue
        text = path.read_bytes()
        found = sorted({kind for kind, values in secrets_by_kind.items() for value in values if value and value.encode() in text})
        hits += [{"file": path.name, "kind": kind} for kind in found]
    return hits


# A hit in the frameworks' lines names the subsystem and category of the line it is in, which hold no content.
def scan_frameworks(path, secrets_by_kind):
    hits, where = set(), (b"", b"")
    for line in path.read_bytes().splitlines():
        header = LOG_LINE.match(line)
        if header:
            where = (header.group(1) or b"", header.group(2) or b"")
        for kind, values in secrets_by_kind.items():
            if any(value and value.encode() in line for value in values):
                hits.add((where[0].decode(), where[1].decode(), kind))
    return [{"file": path.name, "subsystem": subsystem, "category": category, "kind": kind,
             "platform": (subsystem, kind) in FRAMEWORKS} for subsystem, category, kind in sorted(hits)]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--backend-binary", type=Path, required=True)
    parser.add_argument("--ai-binary", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--command-file", type=Path, required=True, help="the suite's command, a JSON argv array")
    parser.add_argument("--client-cwd", type=Path, default=ROOT)
    parser.add_argument("--simulator", required=True, help="the suite's simulator, whose unified log the scan reads")
    parser.add_argument("--cases", nargs="+", required=True, help="the cases the run must hold")
    parser.add_argument("--database-prefix", default="wm_talk_e2e_")
    parser.add_argument("--ports", type=int, nargs=6, default=[8412, 8413, 8414, 8415, 8416, 8417],
                        help="backend, AI service public, AI service internal, provider, the phone's origin, control")
    parser.add_argument("--accounts", type=int, default=12, help="accounts holding Windmill One, one a case or attempt")
    parser.add_argument("--suite-seconds", type=int, default=2100)
    args = parser.parse_args()
    if args.scratch.exists() and any(args.scratch.iterdir()):
        raise SystemExit("the scratch folder must be empty")
    LocalStack.stop_on_signals()
    stack = TalkStack(args)
    code, secrets_by_kind, unified, money = 1, {}, None, {}
    try:
        stack.start()
        stack.suite_began = time.time()
        code = stack.run_suite(json.loads(args.command_file.read_text()), args.client_cwd, {
            "WM_TALK_E2E_SERVER": stack.origin, "WM_TALK_E2E_SESSION": str(stack.session_file),
            "WM_TALK_E2E_CONTROL": "http://127.0.0.1:" + str(stack.control_port),
            "WM_TALK_E2E_SENTRY": "http://public@127.0.0.1:" + str(stack.origin_port) + "/1"}, args.suite_seconds)
        stack.suite_ended = time.time()
        stack.await_events()
        money = {name: stack.money(case) for name, case in stack.cases.items()}
        secrets_by_kind = stack.unlogged()
        unified = stack.unified_log()
    finally:
        stack.close()
    app_log, frameworks, lines = unified or (None, None, {"appLines": 0, "frameworkLines": 0})
    device = Path.home() / "Library/Logs/CoreSimulator" / args.simulator / "system.log"
    names = ("backend.log", "ai.log", "origin.log", "provider.log", "stack.log", "events.log", "sentry.log")
    products = [stack.scratch / name for name in names] + [app_log, device]
    hits = scan(products, secrets_by_kind)
    framework_hits = scan_frameworks(frameworks, secrets_by_kind) if frameworks else []
    suite_hits = scan([stack.scratch / "suite.log"], secrets_by_kind)
    for path in (app_log, frameworks, stack.scratch / "events.log", stack.scratch / "sentry.log"):
        if path and path.exists() and any(hit["file"] == path.name for hit in hits + framework_hits):
            path.unlink()
    expected_reports = [report for case in stack.cases.values() for report in case.reports]
    unexpected_reports = [report for report in stack.reports if report not in expected_reports]
    missing_reports = [report for report in expected_reports if report not in stack.reports]
    cases = {}
    for name, case in stack.cases.items():
        counts, record = money.get(name, ({}, {"moneyHolds": False}))
        cases[name] = {**counts, **record, "answeredAtEnd": case.answered, "endedAtSeconds": getattr(case, "ended", None),
                       "readAgainAsAnswered": None if case.answered is None else all(case.answered[key] == counts[key] for key in counts),
                       "allowance": case.allowance, "faults": case.faults, "resultsRead": case.results,
                       "events": stack.events_of(case), "eventsHold": stack.events_hold(case), "retried": case.retried}
    events_leaked = any(hit["file"] == "events.log" for hit in hits)
    evidence = {"suiteExit": code, "casesNamed": args.cases, "cases": cases, "leaks": stack.leaks, "removed": stack.removed,
                "reports": stack.reports, "unexpectedReports": unexpected_reports, "missingReports": missing_reports,
                "unreadableEnvelopes": stack.unreadable,
                "passesIssued": len(stack.passes), "callIds": len(secrets_by_kind.get("callId", ())),
                "wordsPlayed": len(secrets_by_kind.get("word", ())), "appLog": lines,
                "scan": {"files": [path.name for path in products if path and path.exists()], "hits": hits},
                "frameworkScan": framework_hits, "suiteScan": {"files": ["suite.log"], "hits": suite_hits}}
    if events_leaked:
        for case in cases.values():
            case["events"] = [{"name": event["name"]} for event in case["events"]]
    evidence_path = stack.scratch / "evidence.json"
    evidence_path.write_text(json.dumps(evidence, indent=1))
    evidence_hits = scan([evidence_path], secrets_by_kind)
    failures = []
    if code != 0:
        failures.append("the suite exited " + str(code))
    began = {name for name, case in cases.items() if not case["retried"]}
    if began != set(args.cases):
        failures.append("the cases begun are not the cases named")
    for name, case in cases.items():
        if not case["moneyHolds"] or case["readAgainAsAnswered"] is False:
            failures.append(name + ": its money")
        if not case["retried"] and (not case.get("sessions") or case["readAgainAsAnswered"] is None):
            failures.append(name + ": it opened no session or never ended")
        if not case["retried"] and not case["eventsHold"]:
            failures.append(name + ": its events")
    if lines["appLines"] + lines["frameworkLines"] == 0:
        failures.append("the app's unified log held no line in the suite's window")
    failures += [hit["file"] + " holds a " + hit["kind"] for hit in hits + evidence_hits]
    failures += [hit["subsystem"] + " holds a " + hit["kind"] for hit in framework_hits if not hit["platform"]]
    failures += ["a " + (report["operation"] or "nameless") + " report no case names" for report in unexpected_reports]
    if stack.unreadable:
        failures.append(str(stack.unreadable) + " Sentry envelope(s) the stack could not read")
    failures += ["a " + report["operation"] + " report named and not sent" for report in missing_reports]
    if stack.leaks or stack.removed:
        failures.append("the phone sent a backend credential toward the AI service")
    if failures:
        raise SystemExit("the stack's evidence fails: " + "; ".join(failures) + "; see " + str(evidence_path))
    print("the suite and the stack's checks passed; see " + str(evidence_path))


if __name__ == "__main__":
    main()
