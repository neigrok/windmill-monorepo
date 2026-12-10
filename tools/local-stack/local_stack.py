#!/usr/bin/env python3
# The local stack a phone's or a browser's suite runs against (tools/coach-e2e/room_stack.py,
# tools/coach-e2e/gym_stack.py, tools/talk-e2e/talk_stack.py, tools/talk-e2e/web_talk_stack.py): throwaway databases on
# the local Postgres socket in /tmp, on the port PGPORT names or 5432, the C++ backend signing passes with the published
# development key, the Rust AI service with its provider on loopback, and one origin in front of both through which
# every byte of the phone passes. A stack starts only on ports no one holds, stops only the processes it started, drops
# and creates the databases of its prefix, and removes them, its session file and its holds when it closes, on its own
# end or on TERM, INT, HUP or ALRM; it never reads a provider credential and never calls a provider.
import base64
import getpass
import hashlib
import http.client
import http.cookies
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import select
import signal
import socket
import subprocess
import threading
import time
import urllib.parse
import uuid
import zlib

ROOT = Path(__file__).resolve().parents[2]
CALL = re.compile(r"^/v1/calls/[^/]+")
ENVELOPE = re.compile(r"^/api/\d+/envelope/?$")
ENVELOPE_MAX = 8 << 20
STOP_WAIT = 6
STOPPING = (signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGALRM)
PG_PORT = os.environ.get("PGPORT", "5432")


def status(port, path):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        connection.request("GET", path)
        return connection.getresponse().status
    finally:
        connection.close()


# A route as a log may name it: a call's id stands as `{callId}`.
def route(path):
    return CALL.sub("/v1/calls/{callId}", urllib.parse.urlsplit(path).path)


# A JSON file only its owner may read from the moment it exists, a session's or a suite's variables: one there already
# is narrowed before a byte is written.
def private_json(path, value):
    with open(path, "w", opener=lambda name, flags: os.open(name, flags, 0o600)) as file:
        os.fchmod(file.fileno(), 0o600)
        json.dump(value, file)


# An account signed in by rows in the backend's own throwaway database: its id, its session and its email, written for a
# suite as the journal suite's `-code-file` reads them.
class Account:
    def __init__(self, email):
        self.id = str(uuid.uuid4())
        self.token = secrets.token_hex(24)
        self.email = email

    def write(self, path):
        private_json(path, {"account": self.id, "token": self.token, "email": self.email})


# The network between the phone and the AI service's live door (`/v1/calls/…` WebSockets), as a suite breaks it: a cut
# closes the door's connections open now, both ways; silence stops carrying their bytes either way without closing them,
# and holds a door's connection opened meanwhile unconnected; a hold keeps every read of a call's result unanswered; clear
# lets held connections and reads go on and new ones pass. A silenced connection stays dead. Every other WebSocket, the
# sync engine's among them, is carried untouched.
class Network:
    def __init__(self):
        self.changed = threading.Condition()
        self.lines = []
        self.silent = False
        self.holding = False

    def door(self):
        return [line for line in self.lines if line.door]

    def cut(self):
        with self.changed:
            for line in self.door():
                if line.state in ("passing", "dead"):
                    line.close()
            self.changed.notify_all()

    def silence(self):
        with self.changed:
            self.silent = True
            for line in self.door():
                if line.state == "passing":
                    line.state = "dead"
            self.changed.notify_all()

    def hold(self):
        with self.changed:
            self.holding = True

    def clear(self):
        with self.changed:
            self.silent = self.holding = False
            for line in self.lines:
                if line.state == "held":
                    line.state = "passing"
            self.changed.notify_all()

    # Before a case: no fault stands, and what an earlier case left dead is closed.
    def reset(self):
        self.clear()
        with self.changed:
            for line in self.lines:
                if line.state == "dead":
                    line.close()
            self.lines = [line for line in self.lines if line.state != "closed"]

    def count(self, state):
        with self.changed:
            return sum(1 for line in self.door() if line.state == state)

    def wait_while_holding(self, seconds):
        with self.changed:
            self.changed.wait_for(lambda: not self.holding, seconds)

    def close(self):
        self.clear()
        with self.changed:
            for line in self.lines:
                line.close()


# One WebSocket through the origin: the phone's socket, the upstream's once connected, whether it is the AI service's live
# door, and whether bytes pass.
class Line:
    def __init__(self, phone, door):
        self.phone = phone
        self.service = None
        self.door = door
        self.state = "passing"

    def close(self):
        self.state = "closed"
        for end in (self.phone, self.service):
            if end is None:
                continue
            try:
                end.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            end.close()


# The one origin the phone or the page talks to: the AI service's public routes to it, the app's Sentry envelopes to the
# stack, every other route to the backend; a WebSocket upgrade is carried byte for byte, the live door's under the stack's
# network. The stack hears each answered exchange.
class Origin(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Upgrade", "").lower() == "websocket":
            return self.carry()
        self.forward()

    def do_POST(self):
        if ENVELOPE.match(urllib.parse.urlsplit(self.path).path):
            return self.report()
        self.forward()

    def do_PUT(self):
        self.forward()

    def do_DELETE(self):
        self.forward()

    # The port a path goes to. On the way to the AI service the backend's credentials stay behind, as production's proxy
    # removes them (backend/deploy/Caddyfile, `ai_doors`): a browser adds its session cookie to every WebSocket of its own
    # origin, so one on an upgrade is removed and counted apart; on any other request the client sent it, and it is a leak.
    def upstream(self, path):
        stack = self.server.stack
        if not (path.startswith(("/v1/calls/", "/v1/pictures/")) or path == "/v1/allowance"):
            return stack.backend_port
        if any(key.lower() in ("cookie", "x-windmill-installation") for key in self.headers.keys()):
            upgrade = self.headers.get("Upgrade", "").lower() == "websocket"
            (stack.removed if upgrade else stack.leaks).append(route(path))
            del self.headers["Cookie"]
            del self.headers["X-Windmill-Installation"]
        return stack.ai_port

    # A Sentry envelope the app sent, as its SDK compresses it, taken by the stack and answered as Sentry answers; one the
    # stack cannot read (an encoding it does not know, a body that does not decompress or passes ENVELOPE_MAX, an item
    # that does not parse) is counted unreadable, kept nowhere, and answered 400.
    def report(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        encoding = self.headers.get("Content-Encoding", "")
        try:
            if encoding in ("gzip", "deflate"):
                inflate = zlib.decompressobj(31 if encoding == "gzip" else 15)
                body = inflate.decompress(body, ENVELOPE_MAX + 1)
                if inflate.unconsumed_tail or not inflate.eof:
                    raise ValueError
            elif encoding not in ("", "identity"):
                raise ValueError
            if len(body) > ENVELOPE_MAX:
                raise ValueError
            self.server.stack.reported(body)
            status = 200
        except (ValueError, TypeError, zlib.error):
            self.server.stack.unreadable += 1
            status = 400
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", "2")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(b"{}")
        self.close_connection = True

    def forward(self):
        stack = self.server.stack
        path = urllib.parse.urlsplit(self.path).path
        port = self.upstream(path)
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if path.startswith("/v1/calls/") and path.endswith("/result"):
            stack.network.wait_while_holding(120)
        headers = {key: value for key, value in self.headers.items() if key.lower() not in ("host", "connection", "content-length")}
        upstream = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
        answered = None
        try:
            upstream.request(self.command, self.path, body or None, headers)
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
            else:
                self.end_headers()
                while line := response.readline():
                    self.wfile.write(line)
                    self.wfile.flush()
            stack.heard(self.command, path, self.headers, body, response.status, answered)
        except OSError:
            stack.log("origin", self.command, route(path), "broken")
        finally:
            upstream.close()
            self.close_connection = True

    # A WebSocket: the upgrade and every frame after it carried as bytes, both ways, while the network lets them pass.
    def carry(self):
        stack = self.server.stack
        path = urllib.parse.urlsplit(self.path).path
        port = self.upstream(path)
        network = stack.network
        line = Line(self.connection, path.startswith("/v1/calls/"))
        with network.changed:
            if network.silent and line.door:
                line.state = "held"
            network.lines.append(line)
            network.changed.wait_for(lambda: line.state != "held", 120)
            if line.state != "passing":
                line.close()
                self.close_connection = True
                return
        stack.heard("GET", path, self.headers, b"", 101, None)
        head = self.requestline + "\r\n" + "".join(key + ": " + value + "\r\n" for key, value in self.headers.items()) + "\r\n"
        service = socket.create_connection(("127.0.0.1", port), timeout=10)
        with network.changed:
            if line.state != "passing":
                service.close()
                self.close_connection = True
                return
            line.service = service
        service.sendall(head.encode("latin-1"))
        stack.log("origin", "GET", route(path), "live")
        ends = {self.connection: service, service: self.connection}
        while line.state != "closed":
            if line.state == "dead":
                time.sleep(0.1)
                continue
            try:
                readable, _, _ = select.select(list(ends), [], [], 0.1)
                for end in readable:
                    if line.state != "passing":
                        break
                    data = end.recv(65536)
                    if not data:
                        line.close()
                        break
                    ends[end].sendall(data)
            except (OSError, ValueError):
                line.close()
        stack.log("origin", "GET", route(path), "closed")
        self.close_connection = True


class LocalStack:
    def __init__(self, scratch, database_prefix, backend_binary, ai_binary, ports):
        self.scratch = scratch.resolve()
        self.scratch.mkdir(parents=True, exist_ok=True)
        self.database_prefix = database_prefix
        self.backend_binary, self.ai_binary = backend_binary.resolve(), ai_binary.resolve()
        self.processes, self.servers, self.databases = [], [], []
        self.requests, self.leaks, self.removed, self.events, self.reports = [], [], [], [], []
        # Every account signed in by the stack's rows, whose sessions no log may hold.
        self.signed_in = []
        self.unreadable = 0
        self.network = Network()
        self.vectors = json.loads((ROOT / "packages/api-contract/ai/passes/vectors.json").read_text())
        self.session_file = self.scratch / "session.json"
        self.writing = threading.Lock()
        self.closed = False
        for port in ports:
            with socket.socket() as probe:
                if probe.connect_ex(("127.0.0.1", port)) == 0:
                    raise SystemExit("port " + str(port) + " is already taken; this run starts nothing on it")

    # TERM, INT, HUP and ALRM end the run as its own end does, through the caller's `finally`: ALRM is what a run bounded
    # by `perl -e 'alarm shift; exec @ARGV'` receives.
    @staticmethod
    def stop_on_signals():
        def stop(number, frame):
            raise SystemExit("stopped by signal " + str(number))
        for number in STOPPING:
            signal.signal(number, stop)

    # A line of the stack's own part's log (`origin`, `provider`, `stack`), which names no id, word or credential.
    def log(self, part, *words):
        with self.writing, (self.scratch / (part + ".log")).open("a") as log:
            log.write(time.strftime("%H:%M:%S ") + " ".join(str(word) for word in words) + "\n")

    def sql(self, database, query):
        result = subprocess.run(["psql", "-XAtq", "-v", "ON_ERROR_STOP=1", "-h", "/tmp", "-d", database], input=query,
                                capture_output=True, text=True, timeout=60)
        if result.returncode != 0:
            raise SystemExit("SQL failed on " + database + ": " + result.stderr[-400:])
        return result.stdout.strip()

    def database(self, suffix):
        name = self.database_prefix + suffix
        self.sql("postgres", "DROP DATABASE IF EXISTS " + name)
        self.sql("postgres", "CREATE DATABASE " + name + " ENCODING 'UTF8' TEMPLATE template0")
        self.databases.append(name)
        return name

    # A child in a process group of its own, which `close` stops by its handle; a log of its own in the scratch folder.
    def start_process(self, command, env, name, cwd):
        log = (self.scratch / (name + ".log")).open("ab")
        process = subprocess.Popen(command, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
        self.processes.append(process)
        return process

    # A started child's port answering within `seconds`; a child that exits first fails the run at once.
    def wait_for(self, process, check, seconds, what):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise SystemExit(what + " exited before it answered; see its log in " + str(self.scratch))
            try:
                if check():
                    return
            except (OSError, http.client.HTTPException):
                pass
            time.sleep(0.2)
        raise SystemExit(what + " did not answer within " + str(seconds) + " s")

    def serve(self, handler, port):
        server = http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)
        server.stack = self
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.servers.append(server)
        return server

    # The backend over its two throwaway databases, signing passes for `uses` and holding Windmill One for `owners`.
    def start_backend(self, port, origin, owners, uses, environment=None):
        rest, sync = self.database("rest"), self.database("sync")
        for name in (rest, sync):
            self.sql(name, (ROOT / "backend/db/schema.sql").read_text())
        self.rest = rest
        socket_url = lambda name: "postgresql:///" + name + "?host=/tmp&port=" + PG_PORT
        backend = self.start_process([str(self.backend_binary)], {
            "PATH": os.environ["PATH"], "TZ": "UTC", "DATABASE_URL": socket_url(rest), "WM_SYNC_DATABASE_URL": socket_url(sync),
            "PORT": str(port), "WINDMILL_HOST": "127.0.0.1", "WINDMILL_APP_URL": origin, "WINDMILL_ALLOWED_ORIGINS": origin,
            "WINDMILL_OWNER_EMAILS": ",".join(owners), "AI_INSTALLATIONS_ENABLED": "true",
            "AI_INSTALLATION_PROXY_MODE": "direct", "AI_INSTALLATION_IP_HMAC_KEY": "k" * 40,
            "AI_PASS_PRIVATE_SEED": self.vectors["privateSeed"], "AI_PASS_KID": self.vectors["kid"], "AI_PASS_ENVIRONMENT": "development",
            "AI_PASS_MIN_VERSIONS": json.dumps({use: 1 for use in uses}), "REMINDERS_ENABLED": "false",
            **(environment or {})}, "backend", ROOT / "backend")
        self.wait_for(backend, lambda: status(port, "/v1/me") == 401, 90, "the backend")

    # The AI service over its own throwaway database, pinning the development key, its providers as `providers` names them.
    def start_ai(self, public, internal, providers):
        self.ai_database = self.database("ai")
        ai = self.start_process([str(self.ai_binary)], {
            "PATH": os.environ["PATH"], "TZ": "UTC", "AI_ENVIRONMENT": "development",
            "AI_DATABASE_URL": "postgres://" + getpass.getuser() + "@localhost:" + PG_PORT + "/" + self.ai_database + "?host=/tmp",
            "AI_PUBLIC_ADDRESS": "127.0.0.1:" + str(public), "AI_INTERNAL_ADDRESS": "127.0.0.1:" + str(internal),
            "AI_PASS_KEYS": json.dumps({self.vectors["kid"]: self.vectors["publicKey"]}),
            "AI_CARRY_KEY": base64.urlsafe_b64encode(bytes(32)).decode().rstrip("="),
            "AI_FUNDING_SECRET": "f" * 32, "AI_OPERATOR_SECRET": "o" * 32, **providers}, "ai", ROOT / "services/ai")
        self.wait_for(ai, lambda: status(public, "/health") == 200, 90, "the AI service")

    def sign_in(self, account):
        expires = int(time.time() * 1000) + 6 * 3_600_000
        self.sql(self.rest, "INSERT INTO users(id,email) VALUES ('" + account.id + "','" + account.email + "'); "
                 "INSERT INTO sessions(token_hash,user_id,expires_ms) VALUES ('" + hashlib.sha256(account.token.encode()).hexdigest()
                 + "','" + account.id + "'," + str(expires) + ")")
        self.signed_in.append(account)

    # The suite's command, an argv list, in a process group of its own that `close` stops too, with `values` in its
    # environment and in the `TEST_RUNNER_` copies Xcode forwards; its exit code, or 124 where it ran past `seconds`.
    def run_suite(self, command, cwd, values, seconds):
        env = {**os.environ, **values, **{"TEST_RUNNER_" + name: value for name, value in values.items()}}
        suite = self.start_process(command, env, "suite", cwd)
        try:
            return suite.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            self.halt([suite])
            self.log("stack", "the suite ran past its time")
            return 124

    # An exchange the origin answered: the request and, unless it streamed, the answer's body. Events the client posted are
    # kept by the session that sent them, a phone's as its bearer and a page's as its cookie, with their names, bounded
    # properties and the client's own instant, and each body as it came in `events.log`, which the scan reads.
    def heard(self, method, path, headers, body, status, answer):
        self.requests.append(method + " " + route(path))
        self.log("origin", method, route(path), status)
        if path != "/v1/events" or status != 202:
            return
        with self.writing, (self.scratch / "events.log").open("ab") as log:
            log.write(body + b"\n")
        cookie = http.cookies.SimpleCookie(headers.get("Cookie", ""))
        session = headers.get("Authorization", "").removeprefix("Bearer ") or (cookie["wm_session"].value if "wm_session" in cookie else "")
        for event in json.loads(body or b"{}").get("events", []):
            self.events.append({"session": session, "name": event.get("name", ""), "props": event.get("props", {}),
                                "clientMs": event.get("clientMs", 0)})

    # A Sentry envelope read item by item, as the envelope format lays it out: its header line, then each item's header
    # and its payload, of the header's `length` or to the line's end. Each event item is a report, by its static operation
    # (an app's `operation` tag, the web's exception message) and its kind, empty where it names none; tags come as an
    # object or as pairs. Raises ValueError for a body that is not an envelope; a readable one is kept whole in
    # `sentry.log` for the scan.
    def reported(self, body):
        def line(at):
            end = body.find(b"\n", at)
            return (body[at:], len(body)) if end < 0 else (body[at:end], end + 1)
        header, at = line(0)
        json.loads(header)
        reports = []
        while at < len(body):
            item_header, at = line(at)
            if not item_header.strip():
                continue
            item = json.loads(item_header)
            if not isinstance(item, dict):
                raise ValueError
            if isinstance(item.get("length"), int):
                payload, at = body[at:at + item["length"]], at + item["length"] + 1
            else:
                payload, at = line(at)
            if item.get("type") != "event":
                continue
            event = json.loads(payload)
            tags = event.get("tags", {}) if isinstance(event, dict) else None
            tags = dict(tags) if isinstance(tags, list) else tags
            if not isinstance(tags, dict):
                raise ValueError
            message = ((event.get("exception") or {}).get("values") or [{}])[0].get("value", "")
            reports.append({"operation": str(tags.get("operation", message)), "kind": str(tags.get("failure_kind", ""))})
        with self.writing, (self.scratch / "sentry.log").open("ab") as log:
            log.write(body + b"\n")
        self.reports += reports

    # The session file first, then the holds and every connection, every process the run started, every listener and every
    # database it created. A further TERM, INT, HUP or ALRM is ignored once it has begun. Each part is tried whatever the
    # one before did; the first failure is raised.
    def close(self):
        if self.closed:
            return
        self.closed = True
        for number in STOPPING:
            signal.signal(number, signal.SIG_IGN)
        failures = []
        steps = [lambda: self.session_file.unlink(missing_ok=True), self.network.close, lambda: self.halt(self.processes)]
        steps += [lambda server=server: (server.shutdown(), server.server_close()) for server in self.servers]
        steps += [lambda name=name: self.drop(name) for name in reversed(self.databases)]
        for step in steps:
            try:
                step()
            except (OSError, SystemExit, subprocess.SubprocessError) as error:
                failures.append(error)
        if failures:
            raise SystemExit("the stack could not close: " + str(failures[0]))

    # Each process's group told TERM at once, and those still running after STOP_WAIT told KILL, so a stop fits inside the
    # 10 s timeout.sh gives before its own KILL. A group gone meanwhile is passed over: macOS answers EPERM, not ESRCH, for
    # a group left with only its exited leader, not yet reaped.
    def halt(self, processes):
        running = [process for process in processes if process.poll() is None]
        for process in running:
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except (ProcessLookupError, PermissionError):
                pass
        deadline = time.monotonic() + STOP_WAIT
        while time.monotonic() < deadline and any(process.poll() is None for process in running):
            time.sleep(0.1)
        for process in running:
            if process.poll() is None:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    pass
                process.wait(timeout=5)

    def drop(self, name):
        self.sql("postgres", "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname='" + name + "'")
        self.sql("postgres", "DROP DATABASE IF EXISTS " + name)
