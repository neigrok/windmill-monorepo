import hashlib
import http.client
import http.server
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import uuid


SERVER = sys.argv.pop(1)
ORIGIN = "http://localhost:5173"


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


class PlayedRoadmapService:
    # The roadmap service's internal doors on loopback (roadmap-service.md §8.5): every request kept as its method, path and
    # the bearer it carried, each answered with the status `answer` holds at the time.
    def __init__(self):
        self.requests = []
        self.answer = 503
        self.lock = threading.Lock()
        played = self

        class Door(http.server.BaseHTTPRequestHandler):
            def answer(self):
                length = int(self.headers.get("Content-Length") or 0)
                if length:
                    self.rfile.read(length)
                with played.lock:
                    played.requests.append((self.command, self.path, self.headers.get("Authorization", "")))
                    status = played.answer
                self.send_response(status)
                self.send_header("Content-Length", "0")
                self.end_headers()

            do_POST = do_PUT = do_DELETE = do_GET = answer

            def log_message(self, *arguments):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Door)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def url(self):
        return f"http://127.0.0.1:{self.server.server_address[1]}"

    def taken(self):
        with self.lock:
            return list(self.requests)

    def close(self):
        self.server.shutdown()
        self.server.server_close()


@unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
class RoadmapCallsTest(unittest.TestCase):
    # The real server with a roadmap service configured: a sign-out owes the service its session's revocation, called
    # with the service's secret until the service acknowledges it, across a restart; and a sign-in at the address of an
    # account whose erasure is owed waits for the service with its link unspent.

    def sql(self, statement):
        result = subprocess.run(["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", statement],
                                capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr[:300])
        return result.stdout.strip()

    def setUp(self):
        self.database = os.environ.get("DATABASE_URL")
        self.assertTrue(self.database, "WM_PG_TEST requires DATABASE_URL")
        self.user = str(uuid.uuid4())
        self.session = "roadmap-calls-" + uuid.uuid4().hex
        self.secret = "roadmap-" + uuid.uuid4().hex
        self.sql("delete from owed_roadmap_calls")
        self.sql(f"insert into users (id, email) values ('{self.user}', 'roadmap-calls-{self.user[:12]}@example.test')")
        self.digest = hashlib.sha256(self.session.encode()).hexdigest()
        self.session_id = self.sql(
            f"insert into sessions (token_hash, user_id, expires_ms) values ('{self.digest}', '{self.user}', "
            "(extract(epoch from now()) * 1000)::bigint + 3600000) returning id")
        self.service = PlayedRoadmapService()
        self.server = None
        self.logs = []
        self.passed = False

    # The servers' logs go once a run is clean, and stay, named on stderr, when it is not.
    def tearDown(self):
        if self.server and self.server.poll() is None:
            self.server.kill()
            self.server.wait(timeout=10)
        self.service.close()
        for log in self.logs:
            log.close()
            if self.passed:
                os.unlink(log.name)
            else:
                print(f"a server's log is kept at {log.name}", file=sys.stderr)
        self.sql("delete from owed_roadmap_calls")
        self.sql(f"delete from users where id = '{self.user}'")

    def start(self):
        port = free_port()
        log = tempfile.NamedTemporaryFile(prefix="roadmap-calls-", suffix=".log", delete=False)
        self.logs.append(log)
        environment = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "DATABASE_URL": self.database,
                       "PORT": str(port), "WINDMILL_HOST": "127.0.0.1", "WINDMILL_ALLOWED_ORIGINS": ORIGIN,
                       "ROADMAP_INTERNAL_URL": self.service.url(), "ROADMAP_INTERNAL_SECRET": self.secret}
        self.server = subprocess.Popen([SERVER], stdout=log, stderr=subprocess.STDOUT, env=environment)
        until = time.time() + 120
        while True:
            try:
                socket.create_connection(("127.0.0.1", port), timeout=0.5).close()
                return port
            except OSError:
                self.assertIsNone(self.server.poll(), f"the server ended before it listened; its log is {log.name}")
                self.assertLess(time.time(), until, f"the server did not listen within 120 s; its log is {log.name}")
                time.sleep(0.1)

    def stop(self):
        self.server.terminate()
        self.assertEqual(self.server.wait(timeout=30), 0, f"the server's log is {self.logs[-1].name}")

    def wait_for(self, done, what):
        until = time.time() + 30
        while not done():
            self.assertLess(time.time(), until, f"{what} within 30 s")
            time.sleep(0.1)

    def revoked_session(self):
        return self.sql(f"select coalesce((select (revoked_ms is not null)::text from sessions "
                        f"where id = '{self.session_id}'), 'gone')")

    def test_a_sign_out_owes_its_revocation_until_the_service_acknowledges_it_across_a_restart(self):
        port = self.start()
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request("POST", "/v1/auth/logout", headers={"Authorization": f"Bearer {self.session}"})
        signed_out = connection.getresponse()
        signed_out.read()
        connection.close()
        self.assertEqual(signed_out.status, 204)
        self.assertEqual(self.revoked_session(), "true")
        self.wait_for(lambda: len(self.service.taken()) >= 1, "the revocation was called")
        self.stop()

        unanswered = self.service.taken()
        self.service.answer = 204
        self.assertEqual(self.sql("select kind || ' ' || target || ' ' || (attempts > 0)::text from owed_roadmap_calls"),
                         f"revoke-credential {self.session_id} true")
        self.start()
        self.wait_for(lambda: self.revoked_session() == "gone", "the acknowledged session was deleted")
        self.stop()

        revoke = ("POST", f"/internal/credentials/{self.session_id}/revoke", f"Bearer {self.secret}")
        self.assertEqual(set(unanswered), {revoke})
        self.assertEqual(self.service.taken()[len(unanswered):], [revoke])
        self.assertEqual(self.sql("select count(*) from owed_roadmap_calls"), "0")
        logged = ""
        for log in self.logs:
            with open(log.name, errors="replace") as text:
                logged += text.read()
        self.assertEqual(re.findall(r"roadmap call=(\S+) answer=(\S+) outcome=(\S+) attempt=1 ", logged),
                         [("revoke-credential", "503", "owed")])
        self.assertIn("roadmap call=revoke-credential answer=204 outcome=done", logged)
        self.assertEqual([marker for marker in (self.session, self.secret, self.session_id) if marker in logged], [])
        self.passed = True

    def test_a_sign_in_that_meets_an_owed_erasure_answers_503_and_signs_in_with_the_same_link_once_it_is_erased(self):
        closed = str(uuid.uuid4())
        email = f"roadmap-calls-closed-{closed[:12]}@example.test"
        self.addCleanup(self.sql, f"delete from users where email = '{email}'")
        self.sql(f"insert into users (id, email, name, deleted_at, closes_at) values ('{closed}', '{email}', 'Closed', "
                 "now() - interval '31 days', now() - interval '1 hour')")
        link = "roadmap-calls-link-" + uuid.uuid4().hex
        digest = hashlib.sha256(link.encode()).hexdigest()
        self.sql(f"insert into magic_links (token_hash, email, created_ms, expires_ms) values ('{digest}', '{email}', "
                 "(extract(epoch from now()) * 1000)::bigint, (extract(epoch from now()) * 1000)::bigint + 900000)")
        port = self.start()

        def verify():
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
            connection.request("POST", "/v1/auth/verify", body=json.dumps({"token": link}),
                               headers={"Content-Type": "application/json", "Origin": ORIGIN})
            answer = connection.getresponse()
            body = answer.read().decode(errors="replace")
            connection.close()
            return answer.status, answer.getheader("Retry-After"), json.loads(body)

        refused = verify()
        self.assertEqual((refused[0], refused[1], refused[2].get("code")), (503, "1", "account-erasing"))
        self.assertEqual(self.sql(f"select (consumed_ms is null)::text from magic_links where token_hash = '{digest}'"),
                         "true")
        self.assertEqual(self.sql(f"select kind from owed_roadmap_calls where target = '{closed}'"), "erase-account")

        self.service.answer = 204
        self.wait_for(lambda: self.sql(f"select count(*) from users where id = '{closed}'") == "0",
                      "the account was erased once the service answered 204")
        signed_in = verify()
        self.stop()

        self.assertEqual(signed_in[0], 200)
        self.assertNotEqual(signed_in[2]["user"]["id"], closed)
        self.assertEqual(signed_in[2]["user"]["email"], email)
        logged = ""
        for log in self.logs:
            with open(log.name, errors="replace") as text:
                logged += text.read()
        self.assertEqual([marker for marker in (link, digest, self.secret) if marker in logged], [])
        self.passed = True


if __name__ == "__main__":
    unittest.main(verbosity=2)
