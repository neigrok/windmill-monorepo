import base64
import hashlib
import http.client
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import uuid


SERVER = sys.argv.pop(1)
ORIGIN = "http://localhost:5173"
# A database nobody answers at: a server that refuses opens no connection first.
NOWHERE = "postgresql://127.0.0.1:9/none?connect_timeout=1"
STOPPED = "sync engine: stopped (WINDMILL_SYNC_STOPPED=1)"
BACKGROUND_WORK = ("journal nudge: heartbeat armed", "journal echo: repair heartbeat armed",
                   "journal echo: live derivations armed")


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


# The settings by which `service` is called, its doors at a port nobody answers at.
def called(service):
    return {f"{service}_INTERNAL_URL": f"http://127.0.0.1:{free_port()}",
            f"{service}_INTERNAL_SECRET": "PRIVATE-internal-" + service}


class ServiceSettingsTest(unittest.TestCase):
    # The real server started with the settings of the product services it works with unset, in part, whole or equal, and
    # with its sync engine stopped for gym and journal and running (RUNNING.md §4).

    def setUp(self):
        self.server = None
        self.logs = []
        self.passed = False

    # The servers' logs go once a run is clean, and stay, named on stderr, when it is not.
    def tearDown(self):
        if self.server and self.server.poll() is None:
            self.server.kill()
            self.server.wait(timeout=10)
        for log in self.logs:
            log.close()
            if self.passed:
                os.unlink(log.name)
            else:
                print(f"a server's log is kept at {log.name}", file=sys.stderr)

    def spawn(self, port, database, settings):
        log = tempfile.NamedTemporaryFile(prefix="service-settings-", suffix=".log", delete=False)
        self.logs.append(log)
        environment = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "DATABASE_URL": database,
                       "PORT": str(port), "WINDMILL_HOST": "127.0.0.1", "WINDMILL_ALLOWED_ORIGINS": ORIGIN, **settings}
        self.server = subprocess.Popen([SERVER], stdout=log, stderr=subprocess.STDOUT, env=environment)
        return log

    def start(self, settings):
        port = free_port()
        log = self.spawn(port, os.environ["DATABASE_URL"], settings)
        until = time.time() + 120
        while True:
            try:
                socket.create_connection(("127.0.0.1", port), timeout=0.5).close()
                return port
            except OSError:
                self.assertIsNone(self.server.poll(), f"the server ended before it listened; its log is {log.name}")
                self.assertLess(time.time(), until, f"the server did not listen within 120 s; its log is {log.name}")
                time.sleep(0.1)

    # What the server wrote, once it has stopped as asked.
    def stopped(self):
        self.server.terminate()
        self.assertEqual(self.server.wait(timeout=30), 0, f"the server's log is {self.logs[-1].name}")
        with open(self.logs[-1].name, errors="replace") as text:
            return text.read()

    def refusal(self, database, settings):
        log = self.spawn(free_port(), database, settings)
        self.assertEqual(self.server.wait(timeout=60), 1, f"the server's log is {log.name}")
        with open(log.name, errors="replace") as text:
            output = text.read()
        self.assertEqual([value for value in settings.values() if "PRIVATE" in value and value in output], [])
        return [line for line in output.splitlines() if "refusing to start" in line]

    def ask(self, port, method, path, headers=None, body=None):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request(method, path, body=body, headers=headers or {})
        response = connection.getresponse()
        answer = (response.status, {name.lower(): value for name, value in response.getheaders()}, response.read())
        connection.close()
        return answer

    # An upgrade on a connection of its own: its status line.
    def upgrade(self, port, path):
        key = base64.b64encode(os.urandom(16)).decode()
        with socket.create_connection(("127.0.0.1", port), timeout=10) as connection:
            connection.sendall((f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n"
                                f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                                f"Origin: {ORIGIN}\r\n\r\n").encode())
            received = b""
            while b"\r\n" not in received:
                chunk = connection.recv(4096)
                self.assertTrue(chunk, "the server closed the upgrade before its answer")
                received += chunk
            return received.split(b"\r\n", 1)[0].decode()

    def test_half_a_service_a_secret_held_twice_and_a_door_with_no_secret_refuse_to_start_naming_no_value(self):
        equal = "hold one secret: each door must open to a secret of its own"
        cases = [
            ({"GYM_INTERNAL_URL": "http://gym:8098"}, "GYM_INTERNAL_SECRET is required with GYM_INTERNAL_URL"),
            ({"JOURNAL_INTERNAL_SECRET": "PRIVATE-1"}, "JOURNAL_INTERNAL_URL is required with JOURNAL_INTERNAL_SECRET"),
            ({"ROADMAP_INTERNAL_URL": "http://roadmap:8098/internal", "ROADMAP_INTERNAL_SECRET": "PRIVATE-1"},
             "ROADMAP_INTERNAL_URL must be an http or https origin, such as http://roadmap:8098"),
            ({"ROADMAP_PLATFORM_SECRET": "PRIVATE-1", "JOURNAL_PLATFORM_SECRET": "PRIVATE-1"},
             f"ROADMAP_PLATFORM_SECRET and JOURNAL_PLATFORM_SECRET {equal}"),
            ({"ROADMAP_PLATFORM_SECRET": "PRIVATE-1", "GYM_INTERNAL_URL": "http://gym:8098",
              "GYM_INTERNAL_SECRET": "PRIVATE-1"}, f"ROADMAP_PLATFORM_SECRET and GYM_INTERNAL_SECRET {equal}"),
            ({"WINDMILL_INTERNAL_ADDRESS": "127.0.0.1:8081"},
             "ROADMAP_PLATFORM_SECRET, GYM_PLATFORM_SECRET or JOURNAL_PLATFORM_SECRET is required with "
             "WINDMILL_INTERNAL_ADDRESS: its doors take no request without a service's secret"),
        ]
        for settings, message in cases:
            with self.subTest(message=message):
                self.assertEqual(self.refusal(NOWHERE, settings), ["refusing to start: " + message])
        self.passed = True

    @unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
    def test_the_server_works_with_no_service_with_roadmap_alone_and_with_all_three(self):
        def whole(service):
            return {**called(service), f"{service}_PLATFORM_SECRET": "PRIVATE-platform-" + service}

        def listening(services):
            return {"WINDMILL_INTERNAL_ADDRESS": f"127.0.0.1:{free_port()}"} if services else {}

        said = {}
        for services in ((), ("ROADMAP",), ("ROADMAP", "GYM", "JOURNAL")):
            settings = {name: value for service in services for name, value in whole(service).items()}
            port = self.start({**settings, **listening(services)})
            self.assertEqual(self.ask(port, "GET", "/v1/me")[0], 401)
            output = self.stopped()
            self.assertEqual([value for value in settings.values() if "PRIVATE" in value and value in output], [])
            self.assertEqual([line for line in BACKGROUND_WORK if line not in output], [])
            self.assertNotIn(STOPPED, output)
            said[services] = [name for name in ("roadmap service: off", "roadmap service: each call", "gym service: each call",
                                                "journal service: each call", "internal doors listening") if name in output]

        self.assertEqual(said, {
            (): ["roadmap service: off"],
            ("ROADMAP",): ["roadmap service: each call", "internal doors listening"],
            ("ROADMAP", "GYM", "JOURNAL"): ["roadmap service: each call", "gym service: each call",
                                            "journal service: each call", "internal doors listening"]})
        self.passed = True

    # With the stop set gym's and journal's doors answer "try later" to each kind of client and none of their work runs by
    # itself, while a person signs in, uses roadmap and closes the account, whose end is owed to both services; unset, every
    # door serves as ever.
    @unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
    def test_the_stop_closes_gym_and_journal_and_leaves_sign_in_roadmap_and_account_deletion_open(self):
        user, session = str(uuid.uuid4()), "service-settings-" + uuid.uuid4().hex
        self.addCleanup(self.sql, f"delete from users where id = '{user}'")
        owed = ("from owed_service_calls where target in "
                f"(select id::text from sessions where user_id = '{user}' union select '{user}')")
        self.addCleanup(self.sql, "delete " + owed)
        self.sql(f"insert into users (id, email) values ('{user}', 'service-settings-{user[:12]}@example.test')")
        self.sql(f"insert into sessions (token_hash, user_id, expires_ms) values "
                 f"('{hashlib.sha256(session.encode()).hexdigest()}', '{user}', "
                 "(extract(epoch from now()) * 1000)::bigint + 3600000)")
        signed_in = {"Authorization": f"Bearer {session}", "Origin": ORIGIN, "Content-Type": "application/json",
                     "Sync-Schema": "1000"}
        closed = [("POST", "/v1/sync"), ("GET", "/v1/sync"), ("GET", "/v1/gym/routines"), ("GET", "/v1/journal/nudge"),
                  ("GET", "/v1/admin/journal/echo/explain/2026-01-01"), ("POST", "/mcp")]

        running = self.start({})
        served = [self.ask(running, method, path, signed_in, "{}" if method == "POST" else None)[0]
                  for method, path in closed]
        upgraded = self.upgrade(running, "/v1/sync/live")
        unstopped = self.stopped()

        port = self.start({"WINDMILL_SYNC_STOPPED": "1", **called("GYM"), **called("JOURNAL")})
        refused = [self.ask(port, method, path, signed_in, "{}" if method == "POST" else None) for method, path in closed]
        live = self.upgrade(port, "/v1/sync/live")
        preflight = self.ask(port, "OPTIONS", "/v1/sync", {"Origin": ORIGIN, "Access-Control-Request-Method": "POST",
                                                           "Access-Control-Request-Headers": "content-type"})
        me = self.ask(port, "GET", "/v1/me", signed_in)
        gallery = self.ask(port, "GET", "/v1/gallery", signed_in)
        closed_account = self.ask(port, "DELETE", "/v1/me", signed_in, json.dumps({"account": user}))
        output = self.stopped()

        self.assertEqual(served[2:4], [200, 200])
        self.assertNotIn(503, served)
        self.assertNotIn(" 503 ", upgraded)
        self.assertNotIn(STOPPED, unstopped)
        self.assertEqual([(status, headers.get("retry-after")) for status, headers, _ in refused], [(503, "30")] * 6)
        engine = [json.loads(body) for _, _, body in refused[:2]]
        self.assertEqual([(sorted(body), body["error"], body["retryAfterMs"]) for body in engine],
                         [(["epoch", "error", "retryAfterMs", "serverTime"], "unavailable", 30000)] * 2)
        self.assertEqual([json.loads(body) for _, _, body in refused[2:]],
                         [{"code": "unavailable", "error": "Windmill is being updated. Try again in a few minutes."}] * 4)
        self.assertEqual([headers.get("access-control-allow-origin") for _, headers, _ in refused[:5]], [ORIGIN] * 5)
        self.assertTrue(live.startswith("HTTP/1.1 503 "), live)
        self.assertEqual((preflight[0] // 100, preflight[1].get("access-control-allow-origin")), (2, ORIGIN))
        self.assertEqual((me[0], json.loads(me[2])["user"]["id"], gallery[0], closed_account[0]), (200, user, 200, 200))
        self.assertEqual(self.sql(f"select (deleted_at is not null)::text from users where id = '{user}'"), "true")
        self.assertEqual(self.sql(f"select service, kind {owed} order by id"),
                         "gym|revoke-credential\njournal|revoke-credential")
        self.assertIn(STOPPED, output)
        self.assertEqual([line for line in BACKGROUND_WORK if line in output], [])
        self.passed = True

    @unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
    def test_a_stop_that_is_not_1_or_lacks_gym_s_or_journal_s_service_refuses_to_start(self):
        def requires(variables):
            return (f"WINDMILL_SYNC_STOPPED=1 requires {variables}: a service without them is never told of an account "
                    "erased while the engine is stopped")

        gym, journal = "GYM_INTERNAL_URL, GYM_INTERNAL_SECRET", "JOURNAL_INTERNAL_URL, JOURNAL_INTERNAL_SECRET"
        cases = [
            ("true", {**called("GYM"), **called("JOURNAL")},
             "WINDMILL_SYNC_STOPPED must be 1, which stops the sync engine, or be unset, which runs it"),
            ("1", {}, requires(f"{gym}, {journal}")),
            ("1", called("GYM"), requires(journal)),
            ("1", called("JOURNAL"), requires(gym)),
        ]
        for stop, services, message in cases:
            with self.subTest(message=message):
                self.assertEqual(self.refusal(os.environ["DATABASE_URL"], {"WINDMILL_SYNC_STOPPED": stop, **services}),
                                 ["refusing to start: " + message])
        self.passed = True

    def sql(self, statement):
        result = subprocess.run(["psql", os.environ["DATABASE_URL"], "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", statement],
                                capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr[:300])
        return result.stdout.strip()


if __name__ == "__main__":
    unittest.main(verbosity=2)
