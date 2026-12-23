import base64
import hashlib
import http.client
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import uuid


SERVER = sys.argv.pop(1)
ORIGIN = "http://localhost:5173"
RESOLVE = "/internal/credentials/resolve"
WRITE_LINE = re.compile(r"\b(DEBUG|INFO|WARN|ERROR) +write (\{.*?\}) - ")


def free_ports(count):
    probes = [socket.socket() for _ in range(count)]
    try:
        for probe in probes:
            probe.bind(("127.0.0.1", 0))
        return [probe.getsockname()[1] for probe in probes]
    finally:
        for probe in probes:
            probe.close()


@unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
class InternalListenerTest(unittest.TestCase):
    # The real server with its internal listener on (roadmap-service.md §8.5), asked on both listeners what each serves,
    # and with three services' secrets, what each opens.

    def sql(self, statement):
        result = subprocess.run(["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", statement],
                                capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr[:300])
        return result.stdout.strip()

    def setUp(self):
        self.database = os.environ.get("DATABASE_URL")
        self.assertTrue(self.database, "WM_PG_TEST requires DATABASE_URL")
        self.user = str(uuid.uuid4())
        self.session = "internal-" + uuid.uuid4().hex
        self.platform_secret = "platform-" + uuid.uuid4().hex
        self.sql(f"insert into users (id, email) values ('{self.user}', 'internal-{self.user[:12]}@example.test')")
        self.digest = hashlib.sha256(self.session.encode()).hexdigest()
        self.session_id = self.sql(
            f"insert into sessions (token_hash, user_id, expires_ms) values ('{self.digest}', '{self.user}', "
            "(extract(epoch from now()) * 1000)::bigint + 3600000) returning id")
        self.server = None
        self.passed = False

    # The server's log goes once a run is clean, and stays, named on stderr, when it is not.
    def tearDown(self):
        if self.server and self.server.poll() is None:
            self.server.kill()
            self.server.wait(timeout=10)
        if self.server:
            self.log.close()
            if self.passed:
                os.unlink(self.log.name)
            else:
                print(f"the server's log is kept at {self.log.name}", file=sys.stderr)
        self.sql(f"delete from sessions where user_id = '{self.user}'")
        self.sql(f"delete from users where id = '{self.user}'")

    # The server on two loopback ports: the public listener's, and the internal one's, named by a host to resolve.
    def start(self, settings=None):
        public, internal = free_ports(2)
        self.log = tempfile.NamedTemporaryFile(prefix="internal-listener-", suffix=".log", delete=False)
        environment = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "DATABASE_URL": self.database,
                       "PORT": str(public), "WINDMILL_HOST": "127.0.0.1", "WINDMILL_ALLOWED_ORIGINS": ORIGIN,
                       "WINDMILL_INTERNAL_ADDRESS": f"localhost:{internal}",
                       "ROADMAP_PLATFORM_SECRET": self.platform_secret, **(settings or {})}
        self.server = subprocess.Popen([SERVER], stdout=self.log, stderr=subprocess.STDOUT, env=environment)
        until = time.time() + 120
        for port in (public, internal):
            while True:
                try:
                    socket.create_connection(("127.0.0.1", port), timeout=0.5).close()
                    break
                except OSError:
                    self.assertIsNone(self.server.poll(), f"the server ended before it listened; its log is {self.log.name}")
                    self.assertLess(time.time(), until, f"the server did not listen within 120 s; its log is {self.log.name}")
                    time.sleep(0.1)
        return public, internal

    # The server's log and its write lines with their levels, once it has stopped and written them all out.
    def stopped(self):
        self.server.terminate()
        self.assertEqual(self.server.wait(timeout=30), 0, f"the server's log is {self.log.name}")
        with open(self.log.name, errors="replace") as text:
            lines = text.read()
        return lines, [(level, json.loads(line)) for level, line in WRITE_LINE.findall(lines)]

    def ask(self, port, method, path, headers, body=None):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request(method, path, body=body, headers=headers)
        response = connection.getresponse()
        answer = (response.status, {name.lower(): value for name, value in response.getheaders()}, response.read())
        connection.close()
        return answer

    def door(self, port, method, path, body, secret=None):
        return self.ask(port, method, path, {"Authorization": f"Bearer {secret or self.platform_secret}",
                                             "Content-Type": "application/json"}, json.dumps(body))

    # An upgrade on a connection of its own: its status line.
    def upgrade(self, port, path):
        key = base64.b64encode(os.urandom(16)).decode()
        with socket.create_connection(("127.0.0.1", port), timeout=10) as connection:
            connection.sendall((f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n"
                                f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                                f"Origin: {ORIGIN}\r\nCookie: wm_session={self.session}\r\n\r\n").encode())
            received = b""
            while b"\r\n" not in received:
                chunk = connection.recv(4096)
                self.assertTrue(chunk, "the server closed the upgrade before its answer")
                received += chunk
            return received.split(b"\r\n", 1)[0].decode()

    # The listener answers a door's request without the secret before CORS, the rate limiter or a write's observation
    # reads it, serves its doors and /health alone, and the public listener serves none of them in any spelling.
    def test_the_internal_listener_refuses_before_every_other_advice_and_serves_its_doors_alone(self):
        public, internal = self.start()
        replica = "rp_" + uuid.uuid4().hex

        refused = [
            self.ask(internal, "OPTIONS", RESOLVE, {"Origin": ORIGIN, "Access-Control-Request-Method": "POST",
                                                    "Access-Control-Request-Headers": "authorization, content-type"}),
            self.ask(internal, "POST", RESOLVE, {"Origin": ORIGIN, "Content-Type": "application/json"},
                     json.dumps({"token": self.session, "audience": "app"})),
            self.ask(internal, "POST", RESOLVE, {"Origin": ORIGIN, "Authorization": "Bearer not-the-secret"}, "{}"),
        ]
        self.assertEqual([(status, sorted(name for name in headers if name.startswith("access-control-")), body)
                          for status, headers, body in refused], [(401, [], b"")] * 3)

        on_public = [self.door(public, "POST", path, {"token": self.session, "audience": "app"})[0]
                     for path in (RESOLVE, "//internal/credentials/resolve", "/x/../internal/credentials/resolve",
                                  "/Internal/Credentials/Resolve")]
        on_public.append(self.ask(public, "GET", "/health", {})[0])
        on_public.append(self.door(public, "PUT", f"/internal/sessions/{self.session_id}/replicas/roadmap",
                                   {"replica": replica})[0])
        self.assertEqual(on_public, [404] * 6)

        me = self.ask(internal, "GET", "/v1/me", {"Cookie": f"wm_session={self.session}"})
        self.assertEqual((me[0], me[2]), (404, b""))
        self.assertEqual(self.upgrade(internal, "/v1/sync/live"), "HTTP/1.1 404 Not Found")

        health = self.ask(internal, "GET", "/health", {})
        self.assertEqual((health[0], json.loads(health[2])), (200, {"status": "serving"}))
        resolved = self.door(internal, "POST", RESOLVE, {"token": self.session, "audience": "app"})
        expires = self.sql(f"select expires_ms from sessions where token_hash = '{self.digest}'")
        self.assertEqual((resolved[0], json.loads(resolved[2])),
                         (200, {"kind": "session", "id": self.session_id, "account": self.user,
                                "expiresAt": int(expires)}))
        recorded = self.door(internal, "PUT", f"/internal/sessions/{self.session_id}/replicas/roadmap",
                             {"replica": replica})
        gone = self.door(internal, "PUT", f"/internal/sessions/{uuid.uuid4()}/replicas/roadmap", {"replica": replica})
        self.assertEqual([recorded[0], gone[0]], [204, 404])
        self.assertEqual(self.sql(f"select roadmap_replica from sessions where id = '{self.session_id}'"), replica)

        text, written = self.stopped()
        self.assertEqual([(level, line["operation"], line["outcome"]) for level, line in written
                          if line["door"] == "internal" and level in ("WARN", "ERROR")], [])
        self.assertEqual([line["operation"] for _, line in written if line["outcome"] == "failed"], [])
        self.assertEqual(sorted((line["operation"], line["outcome"]) for _, line in written if line["door"] == "internal"),
                         [("auth.credentials.resolve", "ok"), ("auth.session.roadmap_replica", "ok"),
                          ("auth.session.roadmap_replica", "unchanged")])
        self.assertEqual(re.findall(r"\b(INFO|WARN|ERROR) +http (\S+ \S+ \d+) ", text),
                         [("INFO", f"POST {RESOLVE} 200"), ("INFO", "PUT /internal/sessions/{sid}/replicas/roadmap 204"),
                          ("INFO", "PUT /internal/sessions/{sid}/replicas/roadmap 404")])
        self.assertEqual([marker for marker in (self.session, self.platform_secret, self.session_id, replica)
                          if marker in text], [])
        self.passed = True

    # Each service resolves and records under its own secret, a replica under its own name alone; journal alone is told a
    # session's owner and signs a pass, once the account's answer about Echoes is on.
    def test_each_service_s_secret_opens_its_own_doors_and_no_other_s(self):
        secrets = {"roadmap": self.platform_secret, "gym": "gym-" + uuid.uuid4().hex, "journal": "journal-" + uuid.uuid4().hex}
        _, internal = self.start({"GYM_PLATFORM_SECRET": secrets["gym"], "JOURNAL_PLATFORM_SECRET": secrets["journal"],
                                  "WINDMILL_OWNER_EMAILS": f"internal-{self.user[:12]}@example.test",
                                  "AI_PASS_PRIVATE_SEED": base64.urlsafe_b64encode(os.urandom(32)).rstrip(b"=").decode(),
                                  "AI_PASS_KID": "internal-test", "AI_PASS_MIN_VERSIONS": "{\"gym.coach\":1}"})
        replicas = {name: "rp_" + uuid.uuid4().hex for name in secrets}
        asked_pass = {"account": self.user, "feature": "echoes"}

        owners = {name: json.loads(self.door(internal, "POST", RESOLVE, {"token": self.session, "audience": "app"},
                                             secret)[2]).get("owner") for name, secret in secrets.items()}
        recorded = {(asker, name): self.door(internal, "PUT", f"/internal/sessions/{self.session_id}/replicas/{name}",
                                             {"replica": replicas[name]}, secrets[asker])[0]
                    for asker in secrets for name in secrets}
        unasked = {name: self.door(internal, "POST", "/internal/ai-passes", asked_pass, secret)[0]
                   for name, secret in secrets.items()}
        self.sql("insert into ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) "
                 f"values ('{self.user}', 'echoes', 'on', 1000, 1000)")
        signed = self.door(internal, "POST", "/internal/ai-passes", asked_pass, secrets["journal"])

        self.assertEqual(owners, {"roadmap": None, "gym": None, "journal": True})
        self.assertEqual(recorded, {(asker, name): 204 if asker == name else 401 for asker in secrets for name in secrets})
        self.assertEqual(self.sql("select roadmap_replica || ' ' || sync_replica || ' ' || journal_replica from sessions "
                                  f"where id = '{self.session_id}'"),
                         f"{replicas['roadmap']} {replicas['gym']} {replicas['journal']}")
        self.assertEqual(unasked, {"roadmap": 401, "gym": 401, "journal": 409})
        body = json.loads(signed[2])
        self.assertEqual((signed[0], sorted(body), body["pass"].startswith("wm-pass.v1.internal-test.")),
                         (200, ["expiresAt", "pass"], True))

        text, _ = self.stopped()
        self.assertEqual([marker for marker in (*secrets.values(), *replicas.values(), body["pass"], self.session,
                                                self.session_id) if marker in text], [])
        self.passed = True


if __name__ == "__main__":
    unittest.main(verbosity=2)
