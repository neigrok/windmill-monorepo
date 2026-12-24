#!/usr/bin/env python3
# The whole of Windmill on this machine, which a phone's, a browser's or an agent's suite runs against (tools/web-e2e,
# tools/gym-e2e, tools/roadmap-e2e, tools/coach-e2e, tools/talk-e2e, tools/agents-e2e): the C++ server signing passes with
# the published development key, the roadmap, gym and journal services, the AI service with its provider on loopback, each on
# a throwaway database of its own on the Postgres socket in /tmp, on the port PGPORT names or 5432; the agents' gateway, on
# none; the web app where one is asked for; and in front of all of them the one origin (origin.py). A stack starts only on
# ports no one holds, stops only the processes it started, drops and creates the databases of its prefix, and removes them,
# its session file and its holds when it closes, on its own end or on TERM, INT, HUP or ALRM; it never reads a provider
# credential and never calls a provider.
import argparse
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
import signal
import socket
import subprocess
import sys
import threading
import time
import urllib.parse
import uuid

from doors import CADDYFILE, ROOT, Doors
from origin import Network, Origin, route
from suite_log import SuiteLog

STOP_WAIT = 6
STOPPING = (signal.SIGTERM, signal.SIGINT, signal.SIGHUP, signal.SIGALRM)
PG_PORT = os.environ.get("PGPORT", "5432")
PRODUCTS = ("roadmap", "gym", "journal")
# What a stack listens on, in the order it takes the ports from its first: the origin, each program by its name in
# production's compose and its internal listener, the web app, and what the stack plays, the mail provider, a suite's own
# provider and its control, and an origin of the phone's alone where a suite breaks it. Nothing listens for `subscriptions`,
# whose doors the origin answers 502.
LISTENERS = ("origin", "server", "server-internal", "roadmap", "roadmap-internal", "gym", "gym-internal", "journal", "journal-internal",
             "agents-gateway", "ai", "ai-internal", "web", "mail", "provider", "control", "phone", "subscriptions")
# Each program where this checkout builds it.
PROGRAMS = {"server": "backend/build/windmill_server", **{program: "services/" + program + "/target/debug/windmill-" + program
                                                          for program in ("ai", *PRODUCTS, "agents-gateway")}}
# The shells roadmap's pages are served from where the stack serves no web app.
SHELLS = ROOT / "services/roadmap/tests/api/web"
# A line a program logged at ERROR. Drogon says one of its own for each of its type names macOS cannot spell out, at start.
ERROR_LINE = re.compile(r"\b(ERROR|FATAL|panicked)\b(?!.*DrClassMap\.h)")
# The code every suite types to sign in, in place of the one the server mailed.
SIGN_IN_CODE = "482913"
# The address the server mails nothing and lets in by that code every time (backend/AUTH.md, The reviewer's account).
REVIEWER = "reviewer@example.com"


def status(port, path):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        connection.request("GET", path)
        return connection.getresponse().status
    finally:
        connection.close()


# A JSON file only its owner may read from the moment it exists, a session's or a suite's variables: one there already
# is narrowed before a byte is written.
def private_json(path, value):
    with open(path, "w", opener=lambda name, flags: os.open(name, flags, 0o600)) as file:
        os.fchmod(file.fileno(), 0o600)
        json.dump(value, file)


# An account signed in by rows in the server's own throwaway database: its id, its session and its email, written for a
# suite as the journal suite's `-code-file` reads them.
class Account:
    def __init__(self, email):
        self.id = str(uuid.uuid4())
        self.token = secrets.token_hex(24)
        self.email = email

    def write(self, path):
        private_json(path, {"account": self.id, "token": self.token, "email": self.email})


# The mail provider, which a suite's browser asks for the link its person was mailed.
class Mail(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        message = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        if message["to"] in self.server.stack.UNDELIVERABLE:
            self.server.stack.turned_away += 1
            return self.answer(422, {"name": "validation_error"})
        self.server.stack.mailed(message)
        self.answer(200, {"id": "local-" + secrets.token_hex(4)})

    def do_GET(self):
        address = urllib.parse.unquote(self.path.removeprefix("/links/"))
        link = self.server.stack.links.pop(address, None)
        self.answer(200 if link else 404, {"link": link})

    def answer(self, status, value):
        data = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


# A listener of the stack's own. A page opens many connections at once, and past the queue macOS resets them.
class Listener(http.server.ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 128

    # A client that goes away in the middle is its own affair.
    def handle_error(self, request, client_address):
        if not isinstance(sys.exc_info()[1], ConnectionError):
            super().handle_error(request, client_address)


class LocalStack:
    ORIGIN = Origin
    # The uses the server signs passes for, as production lists them; with none it is a Windmill without AI.
    USES = ("gym.coach", "journal.talk", "roadmap.coach")
    # The addresses the mail provider turns away.
    UNDELIVERABLE = ()

    # What every stack's script is run with.
    @staticmethod
    def arguments(database_prefix, suite_seconds, web=None):
        parser = argparse.ArgumentParser()
        parser.add_argument("--programs", type=Path, help="a folder holding windmill_server, windmill-ai, windmill-roadmap, "
                            "windmill-gym, windmill-journal and windmill-agents-gateway; without it each is taken where this "
                            "checkout builds it")
        parser.add_argument("--scratch", type=Path, required=True, help="where the stack keeps its logs and what a suite leaves")
        parser.add_argument("--web", default=web, help="the web app behind the origin: `vite`, or the folder of a built one")
        parser.add_argument("--command-file", type=Path, help="a suite's command, a JSON argv array; with none the stack serves until it is stopped")
        parser.add_argument("--client-cwd", type=Path, default=ROOT, help="the folder the suite runs in")
        parser.add_argument("--database-prefix", default=database_prefix)
        parser.add_argument("--first-port", type=int, default=18600, help="the first of " + str(len(LISTENERS)) + " ports in a row")
        parser.add_argument("--suite-seconds", type=int, default=suite_seconds, help="the longest the suite may run, or the stack serve")
        return parser

    def __init__(self, args):
        self.args = args
        self.scratch = args.scratch.resolve()
        self.scratch.mkdir(parents=True, exist_ok=True)
        self.programs = {name: args.programs.resolve() / Path(built).name if args.programs else ROOT / built
                         for name, built in PROGRAMS.items()}
        self.ports = {name: args.first_port + place for place, name in enumerate(LISTENERS)}
        self.origin = "http://127.0.0.1:" + str(self.ports["origin"])
        self.doors = Doors(CADDYFILE.read_text())
        self.web = args.web
        self.processes, self.servers, self.databases = [], [], {}
        self.requests, self.leaks, self.removed, self.events, self.reports = [], [], [], [], []
        # Every account signed in by the stack's rows, every pass signed, and every credential: an installation's issued through
        # the origin, and an agent's key where a suite is given one. No log may hold any of them.
        self.signed_in, self.passes, self.credentials = [], set(), set()
        # The link each address was last mailed, until a suite asks for it.
        self.links = {}
        # The mails the provider turned away, and the Sentry envelopes that could not be read.
        self.turned_away = 0
        self.unreadable = 0
        self.network = Network()
        self.vectors = json.loads((ROOT / "packages/api-contract/ai/passes/vectors.json").read_text())
        self.session_file = self.scratch / "session.json"
        self.writing = threading.Lock()
        self.closed = False
        missing = [str(program) for program in self.programs.values() if not program.is_file()]
        if missing:
            raise SystemExit("not built: " + ", ".join(missing))
        for port in self.ports.values():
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

    # A program's own database, empty: its URL as the program takes it.
    def database(self, program):
        name = self.args.database_prefix + program
        self.sql("postgres", "DROP DATABASE IF EXISTS " + name)
        self.sql("postgres", "CREATE DATABASE " + name + " ENCODING 'UTF8' TEMPLATE template0")
        self.databases[program] = name
        return "postgresql://" + getpass.getuser() + "@localhost:" + PG_PORT + "/" + name + "?host=/tmp"

    def address(self, listener):
        return "127.0.0.1:" + str(self.ports[listener])

    # A child in a process group of its own, which `close` stops by its handle; a log of its own in the scratch folder.
    def start_process(self, command, env, name, cwd):
        with (self.scratch / (name + ".log")).open("ab") as log:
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

    def serve(self, handler, listener):
        server = Listener(("127.0.0.1", self.ports[listener]), handler)
        server.stack = self
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.servers.append(server)
        return server

    # Every program, each asked for its health before the next that needs it starts: the server holds Windmill One for
    # `owners`, and the AI service calls its providers where `providers` names them.
    def start(self, owners=(), providers=None):
        self.serve(self.ORIGIN, "origin")
        self.serve(Mail, "mail")
        shells = self.start_web() if self.web else SHELLS
        platform = {product: secrets.token_hex(32) for product in PRODUCTS}
        internal = {product: secrets.token_hex(32) for product in PRODUCTS}
        self.start_server(owners, platform, internal)
        self.start_ai(providers or {})
        # No embedder stands here: journal's worker says so each time it looks, and no page gets an echo.
        own = {"roadmap": {"WINDMILL_WEB_ROOT": str(shells)}, "gym": {},
               "journal": {"JOURNAL_AI_SERVICE_URL": "http://" + self.address("ai"), "JOURNAL_EMBEDDER_URL": "http://127.0.0.1:9"}}
        for product in PRODUCTS:
            self.start_product(product, platform[product], internal[product], own[product])
        self.start_agents_gateway()

    # The server over its own database, which each product's service asks who a caller is and which reaches each service's
    # internal doors for an account's footprint and its erasure (docs/foundation/roadmap-service.md §8.5).
    def start_server(self, owners, platform, internal):
        database = self.database("server")
        self.sql(self.databases["server"], (ROOT / "backend/db/schema.sql").read_text())
        products = {}
        for product in PRODUCTS:
            products[product.upper() + "_INTERNAL_URL"] = "http://" + self.address(product + "-internal")
            products[product.upper() + "_INTERNAL_SECRET"] = internal[product]
            products[product.upper() + "_PLATFORM_SECRET"] = platform[product]
        passes = {
            "AI_INSTALLATIONS_ENABLED": "true", "AI_INSTALLATION_PROXY_MODE": "cloudflare", "AI_INSTALLATION_IP_HMAC_KEY": "k" * 40,
            "AI_PASS_PRIVATE_SEED": self.vectors["privateSeed"], "AI_PASS_KID": self.vectors["kid"],
            "AI_PASS_ENVIRONMENT": "development", "AI_PASS_MIN_VERSIONS": json.dumps({use: 1 for use in self.USES})} if self.USES else {}
        server = self.start_process([str(self.programs["server"])], {
            "PATH": os.environ["PATH"], "TZ": "UTC", "DATABASE_URL": database, "WINDMILL_HOST": "127.0.0.1",
            "PORT": str(self.ports["server"]), "WINDMILL_INTERNAL_ADDRESS": self.address("server-internal"),
            "WINDMILL_APP_URL": self.origin, "WINDMILL_API_URL": self.origin, "WINDMILL_OWNER_EMAILS": ",".join(owners),
            "WINDMILL_REVIEWER_EMAIL": REVIEWER, "WINDMILL_REVIEWER_CODE": SIGN_IN_CODE,
            "RESEND_BASE_URL": "http://" + self.address("mail"), "RESEND_API_KEY": "local-fixture",
            "RESEND_FROM": "Windmill <local@example.test>", **passes, **products},
            "server", ROOT / "backend")
        self.wait_for(server, lambda: status(self.ports["server-internal"], "/health") == 200, 90, "the server")

    # A product's service over its own database, with the secret it asks the server's internal doors with and the one its
    # own take; `own` is what this product alone is set with.
    def start_product(self, product, platform, internal, own):
        named = {"DATABASE_URL": self.database(product), "PUBLIC_ADDRESS": self.address(product),
                 "INTERNAL_ADDRESS": self.address(product + "-internal"), "ENGINE_CONNECTIONS": "2", "DOOR_CONNECTIONS": "2",
                 "PLATFORM_URL": "http://" + self.address("server-internal"), "PLATFORM_SECRET": platform, "INTERNAL_SECRET": internal}
        service = self.start_process([str(self.programs[product])], {
            "PATH": os.environ["PATH"], "TZ": "UTC", "WINDMILL_APP_URL": self.origin,
            **{product.upper() + "_" + name: value for name, value in named.items()}, **own}, product, self.scratch)
        self.wait_for(service, lambda: status(self.ports[product + "-internal"], "/health") == 200, 90, product + "'s service")

    # The agents' gateway in front of the two products with tools, journal having none.
    def start_agents_gateway(self):
        services = ",".join(product + "=http://" + self.address(product + "-internal") for product in ("roadmap", "gym"))
        gateway = self.start_process([str(self.programs["agents-gateway"])], {
            "PATH": os.environ["PATH"], "TZ": "UTC", "AGENTS_GATEWAY_ADDRESS": self.address("agents-gateway"),
            "AGENTS_GATEWAY_SERVICES": services, "WINDMILL_API_URL": self.origin}, "agents-gateway", self.scratch)
        self.wait_for(gateway, lambda: status(self.ports["agents-gateway"], "/health") == 200, 90, "the agents' gateway")

    # The AI service over its own database, pinning the development key.
    def start_ai(self, providers):
        ai = self.start_process([str(self.programs["ai"])], {
            "PATH": os.environ["PATH"], "TZ": "UTC", "AI_ENVIRONMENT": "development", "AI_DATABASE_URL": self.database("ai"),
            "AI_PUBLIC_ADDRESS": self.address("ai"), "AI_INTERNAL_ADDRESS": self.address("ai-internal"),
            "AI_PASS_KEYS": json.dumps({self.vectors["kid"]: self.vectors["publicKey"]}),
            "AI_CARRY_KEY": base64.urlsafe_b64encode(bytes(32)).decode().rstrip("="),
            "AI_FUNDING_SECRET": "f" * 32, "AI_OPERATOR_SECRET": "o" * 32, **providers}, "ai", ROOT / "services/ai")
        self.wait_for(ai, lambda: status(self.ports["ai"], "/health") == 200, 90, "the AI service")

    # The web app, built or on vite, asking the origin that serves it for everything; the folder of the shells roadmap's
    # service puts its pages in, which vite makes as it answers them.
    def start_web(self):
        port, env = self.ports["web"], {"PATH": os.environ["PATH"], "TZ": "UTC", "VITE_API_BASE_URL": ""}
        if self.web != "vite":
            built = Path(self.web).resolve()
            web = self.start_process(["node", "scripts/serve-built.mjs", "--root", str(built), "--port", str(port), "--backend", self.origin,
                                      "--duration", str(self.args.suite_seconds + 600)], env, "web", ROOT / "web")
            self.wait_for(web, lambda: status(port, "/") == 200, 60, "the web app")
            return built

        web = self.start_process(["node", "node_modules/vite/bin/vite.js", "--port", str(port), "--strictPort", "--host", "127.0.0.1"],
                                 env, "web", ROOT / "web")
        self.wait_for(web, lambda: status(port, "/") == 200, 90, "the web app")
        shells = self.scratch / "shells"
        shells.mkdir(exist_ok=True)
        for shell in ("index.html", "gallery.html"):
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
            connection.request("GET", "/" + shell)
            (shells / shell).write_bytes(connection.getresponse().read())
            connection.close()
        return shells

    def sign_in(self, account):
        expires = int(time.time() * 1000) + 6 * 3_600_000
        self.sql(self.databases["server"], "INSERT INTO users(id,email) VALUES ('" + account.id + "','" + account.email + "'); "
                 "INSERT INTO sessions(token_hash,user_id,expires_ms) VALUES ('" + hashlib.sha256(account.token.encode()).hexdigest()
                 + "','" + account.id + "'," + str(expires) + ")")
        self.signed_in.append(account)

    # A mail the server sends: the link in it is kept until a suite asks for it. A code is never written down: its row takes
    # the code every suite types before the client hears that it was sent.
    def mailed(self, message):
        variables = (message.get("template") or {}).get("variables") or {}
        if "magic_link" in variables:
            self.links[message["to"]] = variables["magic_link"]
        if "sign_in_code" in variables:
            minted, typed = (hashlib.sha256(code.encode()).hexdigest() for code in (variables["sign_in_code"], SIGN_IN_CODE))
            self.sql(self.databases["server"], "UPDATE magic_links SET code_hash = '" + typed + "' WHERE code_hash = '" + minted + "'")
        self.log("stack", "mail", "code" if "sign_in_code" in variables else "link")

    # The suite the command file names; with none the stack prints what one would have been told and stays up until it is
    # stopped or its time passes, and the run goes on to judge what it served.
    def run(self, values):
        if self.args.command_file:
            return self.run_suite(json.loads(self.args.command_file.read_text()), self.args.client_cwd, values)
        print("serving", json.dumps(values), flush=True)
        try:
            time.sleep(self.args.suite_seconds)
        except SystemExit:
            pass
        return 0

    # The suite's command, an argv list, in a process group of its own that `close` stops too, with `values` in its
    # environment and in the `TEST_RUNNER_` copies Xcode forwards; its exit code, or 124 where it ran past its time. The line
    # it prints counts the cases. A suite that ended well and ran nothing it was asked for proves nothing, so it answers 1.
    def run_suite(self, command, cwd, values):
        env = {**os.environ, **values, **{"TEST_RUNNER_" + name: value for name, value in values.items()}}
        log = self.scratch / "suite.log"
        log.unlink(missing_ok=True)
        suite = self.start_process(command, env, "suite", cwd)
        try:
            code = suite.wait(timeout=self.args.suite_seconds)
        except subprocess.TimeoutExpired:
            self.halt([suite])
            self.log("stack", "the suite ran past its time")
            code = 124

        told = SuiteLog(command, log.read_text(errors="replace"))
        print("suite exit", str(code) + ":", told.summary(), flush=True)
        if code != 0:
            return code

        unrun = told.unrun()
        for sentence in unrun:
            print(sentence, flush=True)
        return 1 if unrun else 0

    # What is wrong with the Sentry reports a run sent, a sentence each: one that is not among the `named`, which its cases
    # cause on purpose, one named that did not come, and an envelope the stack could not read.
    def misreported(self, named):
        unnamed = ["a report no case names: " + report["operation"] for report in self.reports if report not in named]
        unreadable = [str(self.unreadable) + " Sentry envelope(s) the stack could not read"] if self.unreadable else []
        unsent = ["a report named and not sent: " + report["operation"] for report in named if report not in self.reports]
        return unnamed + unreadable + unsent

    # What no run may show: a credential of the server's sent toward the AI service, and a session, a pass or a
    # credential in any log or record under the scratch folder, a suite's own among them, each named by its kind alone.
    def exposed(self):
        logs = "".join(path.read_text(errors="replace") for path in sorted(self.scratch.rglob("*")) if path.suffix in (".log", ".json"))
        secrets_by_kind = {"session": {account.token for account in self.signed_in}, "pass": self.passes, "credential": self.credentials}
        return {"leaks": self.leaks, "logged": sorted(kind for kind, values in secrets_by_kind.items() if any(value in logs for value in values))}

    # The lines a program logged at ERROR, by program.
    def errors(self):
        logs = {program: (self.scratch / (program + ".log")).read_text(errors="replace").splitlines() for program in PROGRAMS}
        lines = {program: [line for line in log if ERROR_LINE.search(line)] for program, log in logs.items()}
        return {program: found for program, found in lines.items() if found}

    # An exchange the origin answered: the request and, unless it streamed, the answer's body. Events the client posted are
    # kept by the session that sent them, a phone's as its bearer and a page's as its cookie, with their names, bounded
    # properties and the client's own instant, and each body as it came in `events.log`, which the scan reads.
    def heard(self, method, path, headers, body, status, answer):
        self.requests.append(method + " " + route(path))
        self.log("origin", method, route(path), status)
        if path in ("/v1/ai/passes", "/v1/ai/installations") and status < 300 and answer:
            answered = json.loads(answer)
            self.passes.update(filter(None, [answered.get("pass")]))
            self.credentials.update(filter(None, [answered.get("credential")]))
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
            exception = ((event.get("exception") or {}).get("values") or [{}])[0]
            message = exception.get("value") or exception.get("type") or ""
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
        steps += [lambda name=name: self.drop(name) for name in reversed(self.databases.values())]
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


# The stack alone, for a person or an agent to drive by hand or for a suite that needs no more: john@example.com signed in,
# with Windmill One.
def main():
    args = LocalStack.arguments("wm_stack_", 6 * 3600).parse_args()
    LocalStack.stop_on_signals()
    stack = LocalStack(args)
    account = Account("john@example.com")
    try:
        stack.start(owners=[account.email])
        stack.sign_in(account)
        account.write(stack.session_file)
        code = stack.run({"WM_STACK_ORIGIN": stack.origin, "WM_STACK_MAIL": "http://" + stack.address("mail"),
                          "WM_STACK_SESSION": str(stack.session_file)})
    finally:
        stack.close()

    evidence = {**stack.exposed(), "errors": stack.errors()}
    print(json.dumps(evidence))
    if evidence["leaks"] or evidence["logged"]:
        raise SystemExit("the stack's evidence fails: " + json.dumps(evidence))
    raise SystemExit(code)


if __name__ == "__main__":
    main()
