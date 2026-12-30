import hashlib
import http.client
import http.server
import json
import os
import random
import re
import signal
import socket
import subprocess
import tempfile
import threading
import time
import unittest
import uuid
from pathlib import Path
from urllib.parse import urlencode

REPOSITORY = Path(__file__).resolve().parents[4]
ORIGIN = "http://localhost:5173"
MINUTE = 60_000
DAY = 24 * 60 * MINUTE


def now():
    return int(time.time() * 1000)


def digest(secret):
    return hashlib.sha256(secret.encode()).hexdigest()


# Below the ports a system gives to outgoing connections, one of which could take a port between this look and the server's.
def free_ports(count):
    free = []
    for port in random.sample(range(20_000, 32_000), 100):
        with socket.socket() as probe:
            if probe.connect_ex(("127.0.0.1", port)) != 0:
                free.append(port)
        if len(free) == count:
            return free
    raise AssertionError(f"not {count} free ports among a hundred")


class Answer:
    def __init__(self, response):
        self.status = response.status
        self.headers = response.headers
        self.text = response.read().decode(errors="replace")

    @property
    def json(self):
        return json.loads(self.text)

    # What a caller reads: the status, with the body where there is one.
    @property
    def said(self):
        return (self.status, self.json) if self.text else (self.status, None)

    @property
    def cookies(self):
        return self.headers.get_all("Set-Cookie") or []


# The mail service and the products' internal doors on one loopback port. Every request is kept; a mail is answered 200, a call
# to a product 204, which acknowledges it, and either with the status `answers` holds for its method and path instead, or with
# the status and the JSON, or with what a function there returns, which may wait for another request. A service with a state of
# its own is played by `play`, which answers whatever it knows of.
class Outside:
    def __init__(self):
        self.requests = []
        self.answers = {}
        self.play = lambda method, path, body: None
        self.lock = threading.Lock()
        outside = self

        class Door(http.server.BaseHTTPRequestHandler):
            def answer(self):
                body = self.rfile.read(int(self.headers.get("Content-Length") or 0)).decode()
                with outside.lock:
                    outside.requests.append((self.command, self.path, self.headers.get("Authorization", ""), body))
                    usual = 200 if self.path == "/emails" else 204
                    status = outside.play(self.command, self.path, body) or outside.answers.get((self.command, self.path), usual)
                status = status() if callable(status) else status
                status, said = status if isinstance(status, tuple) else (status, {})
                self.send_response(status)
                payload = b"" if status == 204 else json.dumps(said).encode()
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

            do_POST = do_PUT = do_DELETE = do_GET = answer

            def log_message(self, *arguments):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Door)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"

    def taken(self):
        with self.lock:
            return list(self.requests)

    def close(self):
        self.server.shutdown()
        self.server.server_close()


# One accounts service, the program ACCOUNTS_SERVER names, on a database of its own, which it makes its tables in. It is
# judged by its wire and by the rows other programs read, so the same cases hold for the binary and for the image.
class WireTest(unittest.TestCase):
    # What the server is told beside the usual, or how it is worded with the address of the outside.
    settings = {}

    @classmethod
    def setUpClass(cls):
        program = os.environ["ACCOUNTS_SERVER"]
        cls.closing = []
        cls.addClassCleanup(cls.close_all)

        cls.maintenance = os.environ.get("ACCOUNTS_TEST_DATABASE_URL", "postgresql:///postgres?host=/tmp")
        name = "wm_accounts_wire_" + uuid.uuid4().hex[:12]
        cls.psql(cls.maintenance, f"create database {name} template template0 encoding 'UTF8'")
        cls.closing.append(lambda: cls.psql(cls.maintenance, f"drop database {name} with (force)"))
        cls.database = cls.beside(name)

        cls.outside = Outside()
        cls.closing.append(cls.outside.close)
        cls.prepare()
        cls.port, cls.internal_port = free_ports(2)
        cls.log = tempfile.NamedTemporaryFile(prefix="accounts-wire-", suffix=".log")
        cls.closing.append(cls.log.close)
        environment = {
            "PATH": os.environ["PATH"],
            "HOME": os.environ.get("HOME", "/"),
            "DATABASE_URL": cls.database,
            "PORT": str(cls.port),
            "WINDMILL_HOST": "127.0.0.1",
            "WINDMILL_INTERNAL_ADDRESS": f"127.0.0.1:{cls.internal_port}",
            "WINDMILL_APP_URL": ORIGIN,
            "WINDMILL_API_URL": f"http://127.0.0.1:{cls.port}",
            "WINDMILL_ALLOWED_ORIGINS": ORIGIN,
            "RESEND_API_KEY": "test-mail-key",
            "RESEND_BASE_URL": cls.outside.url,
            **{f"{service}_{name}": value for service in ("ROADMAP", "GYM", "JOURNAL") for name, value in (
                ("PLATFORM_SECRET", f"{service.lower()}-asks-the-platform-0123456789"),
                ("INTERNAL_SECRET", f"platform-asks-{service.lower()}-0123456789"),
                ("INTERNAL_URL", cls.outside.url),
            )},
            **(cls.settings(cls.outside.url) if callable(cls.settings) else cls.settings),
        }
        cls.server = subprocess.Popen([program], stdout=cls.log, stderr=subprocess.STDOUT, env=environment)
        cls.closing.append(cls.stop)
        cls.wait(lambda: cls.listening(), "the server listens")

    # The database of that name in the cluster the tests are given.
    @classmethod
    def beside(cls, name):
        return re.sub(r"(//[^/]*/)[^?]*", rf"\g<1>{name}", cls.maintenance, count=1)

    # What the outside plays from before the server's first call.
    @classmethod
    def prepare(cls):
        pass

    @classmethod
    def close_all(cls):
        for close in reversed(cls.closing):
            close()

    @classmethod
    def stop(cls):
        cls.server.send_signal(signal.SIGTERM)
        try:
            cls.server.wait(timeout=30)
        finally:
            cls.server.kill()

    @classmethod
    def listening(cls):
        if cls.server.poll() is not None:
            raise AssertionError("the server ended before it listened:\n" + Path(cls.log.name).read_text()[-2000:])
        try:
            socket.create_connection(("127.0.0.1", cls.port), timeout=0.5).close()
            return True
        except OSError:
            return False

    @staticmethod
    def wait(done, what, seconds=30):
        until = time.time() + seconds
        while not done():
            if time.time() > until:
                raise AssertionError(f"not within {seconds} s: {what}")
            time.sleep(0.05)

    @staticmethod
    def psql(database, statement):
        ran = subprocess.run(["psql", database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-f", "-"], input=statement,
                             capture_output=True, text=True, timeout=60)
        if ran.returncode:
            raise AssertionError(ran.stderr[:600])
        return ran.stdout.strip()

    def sql(self, statement):
        return self.psql(self.database, statement)

    def ask(self, method, path, body=None, bearer=None, cookie=None, headers=None, form=None, port=None):
        sent = dict(headers or {})
        payload = None
        if form is not None:
            payload = urlencode(form)
            sent["Content-Type"] = "application/x-www-form-urlencoded"
        elif body is not None:
            payload = body if isinstance(body, str) else json.dumps(body)
            sent.setdefault("Content-Type", "application/json")
        if bearer:
            sent["Authorization"] = f"Bearer {bearer}"
        if cookie:
            sent["Cookie"] = f"wm_session={cookie}"
        connection = http.client.HTTPConnection("127.0.0.1", port or self.port, timeout=20)
        try:
            connection.request(method, path, payload, sent)
            return Answer(connection.getresponse())
        finally:
            connection.close()

    def ask_inside(self, method, path, body=None, service="roadmap", secret=None):
        return self.ask(method, path, body, bearer=secret or f"{service}-asks-the-platform-0123456789",
                        port=self.internal_port)

    def address(self, name="john.doe"):
        return f"{name}.{uuid.uuid4().hex[:8]}@example.com"

    # Asks for a mail as a person does and reads what the mail service was given: the template's variables.
    def mailed(self, email, door="web", **asked):
        before = len(self.outside.taken())
        self.assertEqual(self.ask("POST", "/v1/auth/magic-link", {"email": email, "door": door, **asked}).said,
                         (200, {"status": "sent"}))
        mails = [json.loads(body) for method, path, bearer, body in self.outside.taken()[before:] if path == "/emails"]
        self.assertEqual([mail["to"] for mail in mails], [email])
        return mails[0]["template"]["variables"]

    def mailed_link(self, email):
        return self.mailed(email)["magic_link"].split("token=")[1]

    def mailed_code(self, email):
        return self.mailed(email, door="app")["sign_in_code"]

    # A signed-in person: their account's id, their address and the session's token.
    def person(self, name="john.doe"):
        email = self.address(name)
        signed_in = self.ask("POST", "/v1/auth/verify",
                             {"token": self.mailed_link(email), "sessionTransport": "bearer"})
        self.assertEqual(signed_in.status, 200)
        return Person(signed_in.json["user"]["id"], email, signed_in.json["session"])


class Person:
    def __init__(self, account, email, session):
        self.account = account
        self.email = email
        self.session = session
