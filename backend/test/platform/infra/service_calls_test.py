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


class PlayedService:
    # A product service's internal doors and Resend's mail door on loopback (roadmap-service.md §8.5): every
    # request kept as its method, path and the bearer it carried, and its body beside it, each answered after `hang`
    # seconds with the status and JSON `replies` holds for its method and path, or else with the status `answer` holds
    # at the time and, where `receipts` holds its path, that JSON.
    def __init__(self):
        self.requests = []
        self.bodies = []
        self.answer = 503
        self.receipts = {}
        self.replies = {}
        self.hang = 0
        self.lock = threading.Lock()
        played = self

        class Door(http.server.BaseHTTPRequestHandler):
            def answer(self):
                length = int(self.headers.get("Content-Length") or 0)
                body = self.rfile.read(length).decode() if length else ""
                with played.lock:
                    played.requests.append((self.command, self.path, self.headers.get("Authorization", "")))
                    played.bodies.append((self.path, body))
                    status, receipt = played.replies.get((self.command, self.path),
                                                         (played.answer, played.receipts.get(self.path, "")))
                    receipt = receipt.encode()
                    hang = played.hang
                time.sleep(hang)
                try:
                    self.send_response(status)
                    self.send_header("Content-Length", str(len(receipt)))
                    self.end_headers()
                    self.wfile.write(receipt)
                except OSError:
                    pass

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

    def sent(self, path):
        with self.lock:
            return [body for asked, body in self.bodies if asked == path]

    def close(self):
        self.server.shutdown()
        self.server.server_close()


@unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
class OwedCallsTest(unittest.TestCase):
    # The real server with roadmap's service configured alone, and in one case with gym's and journal's beside it: a
    # sign-out owes the service its session's revocation, called with the service's secret until the service acknowledges
    # it, across a restart; the same is owed to each of three, each under its own secret, and the session goes once the
    # last has acknowledged it; a sign-in at the address of an
    # account whose erasure is owed waits for the service with its link unspent; a fork sign-up owes its plant until
    # the service plants it, across a restart, answering with the copy only when its own attempt is planted; and fork
    # sign-ins against a service that hangs answer plain by their deadline while the server answers everything else, and
    # a stop answers every one still waiting and writes the link of a fork link waiting on its description; and a link
    # asks the footprint before it writes and the fence under its locks, a refused link releases the fence it asked under
    # the order that fence carried, a later link draws a greater order, and every name owed carries an order greater than
    # the last.

    def sql(self, statement):
        result = subprocess.run(["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", statement],
                                capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr[:300])
        return result.stdout.strip()

    def setUp(self):
        self.database = os.environ.get("DATABASE_URL")
        self.assertTrue(self.database, "WM_PG_TEST requires DATABASE_URL")
        self.user = str(uuid.uuid4())
        self.session = "service-calls-" + uuid.uuid4().hex
        self.secret = "roadmap-" + uuid.uuid4().hex
        self.sql("delete from owed_service_calls")
        self.sql(f"insert into users (id, email) values ('{self.user}', 'service-calls-{self.user[:12]}@example.test')")
        self.digest = hashlib.sha256(self.session.encode()).hexdigest()
        self.session_id = self.sql(
            f"insert into sessions (token_hash, user_id, expires_ms) values ('{self.digest}', '{self.user}', "
            "(extract(epoch from now()) * 1000)::bigint + 3600000) returning id")
        self.service = PlayedService()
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
        self.sql("delete from owed_service_calls")
        self.sql(f"delete from users where id = '{self.user}'")

    def start(self, services=None):
        port = free_port()
        log = tempfile.NamedTemporaryFile(prefix="service-calls-", suffix=".log", delete=False)
        self.logs.append(log)
        environment = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "DATABASE_URL": self.database,
                       "PORT": str(port), "WINDMILL_HOST": "127.0.0.1", "WINDMILL_ALLOWED_ORIGINS": ORIGIN,
                       "ROADMAP_INTERNAL_URL": self.service.url(), "ROADMAP_INTERNAL_SECRET": self.secret,
                       "RESEND_API_KEY": "service-calls-test-key", "RESEND_BASE_URL": self.service.url(),
                       **(services or {})}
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

    def logged(self):
        logged = ""
        for log in self.logs:
            with open(log.name, errors="replace") as text:
                logged += text.read()
        return logged

    def verify(self, port, link):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
        connection.request("POST", "/v1/auth/verify", body=json.dumps({"token": link}),
                           headers={"Content-Type": "application/json", "Origin": ORIGIN})
        answer = connection.getresponse()
        body = answer.read().decode(errors="replace")
        connection.close()
        return answer.status, answer.getheader("Retry-After"), json.loads(body)

    def owe_link(self, email, fork_source):
        link = "service-calls-link-" + uuid.uuid4().hex
        digest = hashlib.sha256(link.encode()).hexdigest()
        self.sql(f"insert into magic_links (token_hash, email, created_ms, expires_ms, fork_source) values ('{digest}', "
                 f"'{email}', (extract(epoch from now()) * 1000)::bigint, (extract(epoch from now()) * 1000)::bigint + "
                 f"900000, nullif('{fork_source}', ''))")
        return link, digest

    def link(self, port, session, token):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
        connection.request("POST", "/v1/auth/link", body=json.dumps({"token": token}),
                           headers={"Content-Type": "application/json", "Authorization": f"Bearer {session}"})
        answer = connection.getresponse()
        body = json.loads(answer.read().decode(errors="replace"))
        connection.close()
        return answer.status, body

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
        self.assertEqual(self.sql("select kind || ' ' || target || ' ' || (attempts > 0)::text from owed_service_calls"),
                         f"revoke-credential {self.session_id} true")
        self.start()
        self.wait_for(lambda: self.revoked_session() == "gone", "the acknowledged session was deleted")
        self.stop()

        revoke = ("POST", f"/internal/credentials/{self.session_id}/revoke", f"Bearer {self.secret}")
        self.assertEqual(set(unanswered), {revoke})
        self.assertEqual(self.service.taken()[len(unanswered):], [revoke])
        self.assertEqual(self.sql("select count(*) from owed_service_calls"), "0")
        logged = self.logged()
        self.assertEqual(re.findall(r"roadmap call=(\S+) answer=(\S+) outcome=(\S+) attempt=1 ", logged),
                         [("revoke-credential", "503", "owed")])
        self.assertIn("roadmap call=revoke-credential answer=204 outcome=done", logged)
        self.assertEqual([marker for marker in (self.session, self.secret, self.session_id) if marker in logged], [])
        self.passed = True

    def test_a_sign_out_is_owed_to_each_service_under_its_own_secret_and_the_session_goes_once_the_last_acknowledges(self):
        gym, journal = PlayedService(), PlayedService()
        self.addCleanup(gym.close)
        self.addCleanup(journal.close)
        gym_secret, journal_secret = "gym-" + uuid.uuid4().hex, "journal-" + uuid.uuid4().hex
        self.service.answer = gym.answer = 204
        port = self.start({"GYM_INTERNAL_URL": gym.url(), "GYM_INTERNAL_SECRET": gym_secret,
                           "JOURNAL_INTERNAL_URL": journal.url(), "JOURNAL_INTERNAL_SECRET": journal_secret})
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request("PUT", "/v1/me/ai-services/echoes", body=json.dumps({"answer": "on", "answeredAt": 1000}),
                           headers={"Content-Type": "application/json", "Authorization": f"Bearer {self.session}"})
        answered = connection.getresponse()
        answered.read()
        connection.request("POST", "/v1/auth/logout", headers={"Authorization": f"Bearer {self.session}"})
        signed_out = connection.getresponse()
        signed_out.read()
        connection.close()
        self.assertEqual((answered.status, signed_out.status), (200, 204))
        self.wait_for(lambda: self.sql("select count(*) from owed_service_calls where acknowledged") == "2",
                      "two services acknowledged the sign-out")
        while_owed = self.revoked_session()

        journal.answer = 204
        self.wait_for(lambda: self.revoked_session() == "gone", "the session went once the last service acknowledged it")
        self.wait_for(lambda: self.sql("select count(*) from owed_service_calls") == "0", "nothing was left owed")
        self.stop()

        self.assertEqual(while_owed, "true")
        revoke = ("POST", f"/internal/credentials/{self.session_id}/revoke")
        self.assertEqual(self.service.taken(), [(*revoke, f"Bearer {self.secret}")])
        self.assertEqual(gym.taken(), [(*revoke, f"Bearer {gym_secret}")])
        self.assertEqual(set(journal.taken()), {(*revoke, f"Bearer {journal_secret}"),
                                                ("PUT", f"/internal/accounts/{self.user}/echoes", f"Bearer {journal_secret}")})
        self.assertEqual(set(journal.sent(f"/internal/accounts/{self.user}/echoes")), {'{"answeredAt":1000,"on":true}'})
        logged = self.logged()
        self.assertEqual([marker for marker in (self.secret, gym_secret, journal_secret, self.session_id) if marker in logged],
                         [])
        self.passed = True

    def test_a_link_fences_under_its_locks_a_refused_link_releases_its_fence_and_each_name_outranks_the_last(self):
        dropped = self.user
        refused = str(uuid.uuid4())
        refused_session = "service-calls-" + uuid.uuid4().hex
        kept = f"service-calls-kept-{uuid.uuid4().hex[:12]}@example.test"
        self.addCleanup(self.sql, f"delete from users where id = '{refused}' or email = '{kept}'")
        self.addCleanup(self.sql, f"delete from magic_links where email = '{kept}'")
        self.sql(f"insert into users (id, email) values ('{refused}', 'service-calls-{refused[:12]}@example.test')")
        self.sql(f"insert into sessions (token_hash, user_id, expires_ms) values "
                 f"('{hashlib.sha256(refused_session.encode()).hexdigest()}', '{refused}', "
                 "(extract(epoch from now()) * 1000)::bigint + 3600000)")
        self.service.answer = 204
        self.service.replies = {
            ("GET", f"/internal/accounts/{dropped}/footprint"): (200, json.dumps({"holds": False})),
            ("POST", f"/internal/accounts/{dropped}/fence"): (200, json.dumps({"holds": False})),
            ("GET", f"/internal/accounts/{refused}/footprint"): (200, json.dumps({"holds": False})),
            ("POST", f"/internal/accounts/{refused}/fence"): (200, json.dumps({"holds": True})),
        }
        linking, _ = self.owe_link(kept, "")
        refusing, refusing_digest = self.owe_link(kept, "")
        port = self.start()

        linked = self.link(port, self.session, linking)
        not_empty = self.link(port, refused_session, refusing)
        self.wait_for(lambda: ("DELETE", f"/internal/accounts/{refused}/fence", f"Bearer {self.secret}")
                      in self.service.taken(), "the refused link's fence was released")
        self.wait_for(lambda: ("DELETE", f"/internal/accounts/{dropped}", f"Bearer {self.secret}")
                      in self.service.taken(), "the dropped account was erased")
        account = linked[1]["user"]["id"]
        self.wait_for(lambda: len(self.service.sent(f"/internal/accounts/{account}")) == 1, "the new account was named")
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request("PATCH", "/v1/me", body=json.dumps({"name": "Kept Again"}),
                           headers={"Content-Type": "application/json", "Authorization": f"Bearer {linked[1]['session']}"})
        renamed = connection.getresponse()
        renamed.read()
        connection.close()
        self.wait_for(lambda: len(self.service.sent(f"/internal/accounts/{account}")) == 2, "the new name was sent")
        self.wait_for(lambda: self.sql("select count(*) from owed_service_calls") == "0", "every call was acknowledged")
        self.stop()

        self.assertEqual((linked[0], linked[1]["linked"]), (200, True))
        self.assertEqual((not_empty[0], not_empty[1]["code"]), (409, "account-not-empty"))
        self.assertEqual(renamed.status, 200)
        self.assertEqual(self.sql(f"select (consumed_ms is null)::text from magic_links "
                                  f"where token_hash = '{refusing_digest}'"), "true")
        asked = self.service.taken()
        self.assertEqual([(method, path) for method, path, _ in asked if f"/accounts/{dropped}" in path],
                         [("GET", f"/internal/accounts/{dropped}/footprint"),
                          ("POST", f"/internal/accounts/{dropped}/fence"),
                          ("DELETE", f"/internal/accounts/{dropped}")])
        self.assertEqual([(method, path) for method, path, _ in asked if f"/accounts/{refused}" in path],
                         [("GET", f"/internal/accounts/{refused}/footprint"),
                          ("POST", f"/internal/accounts/{refused}/fence"),
                          ("DELETE", f"/internal/accounts/{refused}/fence")])
        self.assertEqual({bearer for _, _, bearer in asked}, {f"Bearer {self.secret}"})
        fences = self.service.sent(f"/internal/accounts/{dropped}/fence") + \
            self.service.sent(f"/internal/accounts/{refused}/fence")
        first = json.loads(fences[0])["order"]
        self.assertLess(0, first)
        self.assertEqual(fences, [f'{{"order":{first}}}', f'{{"order":{first + 1}}}', f'{{"order":{first + 1}}}'])
        names = [json.loads(body) for body in self.service.sent(f"/internal/accounts/{account}")]
        self.assertEqual([sorted(name) for name in names], [["name", "order"], ["name", "order"]])
        self.assertEqual(names[1]["name"], "Kept Again")
        self.assertLess(0, names[0]["order"])
        self.assertLess(names[0]["order"], names[1]["order"])

        logged = self.logged()
        self.assertEqual(re.findall(r"roadmap call=fence-account order=(\d+) answer=(\S+) outcome=(\S+) ", logged),
                         [(str(first), "200", "fenced"), (str(first + 1), "200", "holds")])
        self.assertEqual(re.findall(r"roadmap call=release-fence owed=(\S+) order=(\d+)", logged),
                         [("held", str(first)), ("held", str(first + 1)), ("now", str(first + 1))])
        self.assertEqual(re.findall(r"roadmap call=release-fence answer=(\S+) outcome=(\S+) ", logged),
                         [("204", "done")])
        self.assertEqual([marker for marker in (linking, refusing, self.secret, refused_session, self.session)
                          if marker in logged], [])
        calls = "\n".join(line for line in logged.splitlines() if "roadmap call=" in line)
        self.assertEqual([marker for marker in (dropped, refused, account) if marker in calls], [])
        self.passed = True

    def test_a_sign_in_that_meets_an_owed_erasure_answers_503_and_signs_in_with_the_same_link_once_it_is_erased(self):
        closed = str(uuid.uuid4())
        email = f"service-calls-closed-{closed[:12]}@example.test"
        self.addCleanup(self.sql, f"delete from users where email = '{email}'")
        self.sql(f"insert into users (id, email, name, deleted_at, closes_at) values ('{closed}', '{email}', 'Closed', "
                 "now() - interval '31 days', now() - interval '1 hour')")
        link, digest = self.owe_link(email, "")
        port = self.start()

        refused = self.verify(port, link)
        self.assertEqual((refused[0], refused[1], refused[2].get("code")), (503, "1", "account-erasing"))
        self.assertEqual(self.sql(f"select (consumed_ms is null)::text from magic_links where token_hash = '{digest}'"),
                         "true")
        self.assertEqual(self.sql(f"select kind from owed_service_calls where target = '{closed}'"), "erase-account")

        self.service.answer = 204
        self.wait_for(lambda: self.sql(f"select count(*) from users where id = '{closed}'") == "0",
                      "the account was erased once the service answered 204")
        signed_in = self.verify(port, link)
        self.stop()

        self.assertEqual(signed_in[0], 200)
        self.assertNotEqual(signed_in[2]["user"]["id"], closed)
        self.assertEqual(signed_in[2]["user"]["email"], email)
        logged = self.logged()
        self.assertEqual([marker for marker in (link, digest, self.secret) if marker in logged], [])
        self.passed = True

    def test_a_fork_sign_up_owes_its_plant_until_the_service_plants_it_across_a_restart(self):
        source = "t_" + uuid.uuid4().hex[:16]
        copy = "t_" + uuid.uuid4().hex[:16]
        email = f"service-calls-fork-{uuid.uuid4().hex[:12]}@example.test"
        self.addCleanup(self.sql, f"delete from users where email = '{email}'")
        self.service.receipts = {"/internal/signup-forks": json.dumps({"tree": copy})}
        first_link, first_digest = self.owe_link(email, source)
        port = self.start()

        busy = self.verify(port, first_link)
        account = busy[2]["user"]["id"]
        self.assertEqual((busy[0], "forkedTree" in busy[2]), (200, False))
        self.assertEqual(self.sql("select target || ' ' || body || ' ' || (attempts > 0)::text from owed_service_calls "
                                  "where kind = 'plant-signup-fork'"),
                         f'{account}/{source} {{"account":"{account}","source":"{source}"}} true')
        self.stop()

        self.service.answer = 200
        port = self.start()
        self.wait_for(lambda: self.sql("select count(*) from owed_service_calls where kind = 'plant-signup-fork'") == "0",
                      "the plant ended once the service planted it")
        planted_by_the_sweep = len(self.service.sent("/internal/signup-forks"))
        second_link, second_digest = self.owe_link(email, source)
        followed_again = self.verify(port, second_link)
        self.stop()

        self.assertEqual((followed_again[0], followed_again[2]["user"]["id"], followed_again[2].get("forkedTree")),
                         (200, account, copy))
        plant = json.dumps({"account": account, "source": source}, separators=(",", ":"))
        self.assertEqual(self.service.sent("/internal/signup-forks"), [plant] * (planted_by_the_sweep + 1))
        self.assertEqual({asked for asked in self.service.taken() if asked[1] == "/internal/signup-forks"},
                         {("POST", "/internal/signup-forks", f"Bearer {self.secret}")})
        self.assertEqual(self.sql("select count(*) from owed_service_calls where kind = 'plant-signup-fork'"), "0")
        logged = self.logged()
        self.assertEqual(re.findall(r"roadmap call=plant-signup-fork answer=(\S+) outcome=(\S+) attempt=1 ", logged),
                         [("503", "owed"), ("200", "done")])
        self.assertIn("roadmap call=plant-signup-fork answer=200 outcome=done attempt=", logged)
        self.assertEqual([marker for marker in (first_link, first_digest, second_link, second_digest, self.secret, source,
                                                copy) if marker in logged], [])
        self.passed = True

    def test_fork_sign_ins_against_a_hanging_service_answer_plain_by_the_deadline_and_hold_no_io_thread(self):
        self.service.hang = 6
        emails = [f"service-calls-hang-{uuid.uuid4().hex[:12]}@example.test" for _ in range(24)]
        for email in emails:
            self.addCleanup(self.sql, f"delete from users where email = '{email}'")
        sources = ["t_" + uuid.uuid4().hex[:16] for _ in emails]
        links = [self.owe_link(email, source)[0] for email, source in zip(emails, sources)]
        port = self.start()

        answers = [None] * len(links)

        def follow(index):
            began = time.time()
            status, _, body = self.verify(port, links[index])
            answers[index] = (status, "forkedTree" in body, time.time() - began)

        followers = [threading.Thread(target=follow, args=(index,)) for index in range(len(links))]
        for follower in followers:
            follower.start()
        self.wait_for(lambda: "the plant workers full" in self.logged(), "the plant workers filled")

        began = time.time()
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request("GET", "/v1/me", headers={"Origin": ORIGIN})
        plain = connection.getresponse()
        plain.read()
        connection.close()
        plain_took = time.time() - began
        for follower in followers:
            follower.join()
        self.stop()

        self.assertEqual(plain.status, 401)
        self.assertLess(plain_took, 2)

        logged = self.logged()
        turned_away = logged.count("the plant workers full")
        waited = [took for _, _, took in answers if took >= 5]
        self.assertEqual({(status, forked) for status, forked, _ in answers}, {(200, False)})
        self.assertGreater(turned_away, 0)
        self.assertEqual(len(answers) - len(waited), turned_away)
        self.assertLess(max(waited), 10)
        self.assertEqual(self.sql("select count(*) from owed_service_calls where kind = 'plant-signup-fork'"), "24")

        self.assertEqual([marker for marker in links + sources + [self.secret] if marker in logged], [])
        self.passed = True

    def test_a_stop_answers_every_fork_sign_in_waiting_on_its_plant_and_leaves_the_plants_owed(self):
        self.service.hang = 6
        emails = [f"service-calls-stop-{uuid.uuid4().hex[:12]}@example.test" for _ in range(6)]
        linked = f"service-calls-stop-link-{uuid.uuid4().hex[:12]}@example.test"
        for email in emails + [linked]:
            self.addCleanup(self.sql, f"delete from users where email = '{email}'")
        self.addCleanup(self.sql, f"delete from magic_links where email = '{linked}'")
        links = [self.owe_link(email, "t_" + uuid.uuid4().hex[:16])[0] for email in emails]
        port = self.start()

        answers = [None] * len(links)

        def follow(index):
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
            connection.request("POST", "/v1/auth/verify", body=json.dumps({"token": links[index]}),
                               headers={"Content-Type": "application/json", "Origin": ORIGIN})
            answer = connection.getresponse()
            body = json.loads(answer.read().decode(errors="replace"))
            connection.close()
            cookie = answer.getheader("Set-Cookie") or ""
            answers[index] = (answer.status, cookie.startswith("wm_session="), "forkedTree" in body)

        # The link's answer waits on its mail, which the played service holds past the stop, so it is lost.
        def ask_link():
            connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
            try:
                connection.request("POST", "/v1/auth/magic-link",
                                   body=json.dumps({"email": linked, "forkOf": "t_" + uuid.uuid4().hex[:16]}),
                                   headers={"Content-Type": "application/json", "Origin": ORIGIN})
                connection.getresponse().read()
            except (OSError, http.client.HTTPException):
                pass
            finally:
                connection.close()

        followers = [threading.Thread(target=follow, args=(index,)) for index in range(len(links))]
        for follower in followers:
            follower.start()
        self.wait_for(lambda: len(self.service.sent("/internal/signup-forks")) == 4, "four plants in flight")
        self.wait_for(lambda: self.sql("select count(*) from owed_service_calls "
                                       "where kind = 'plant-signup-fork'") == "6", "six plants owed")

        # The link's write waits 2 s on a lock across the stop: only a stop that waits for it leaves its link.
        locker = subprocess.Popen(["psql", self.database, "-XAtq", "-c",
                                   "begin; lock table magic_links in share mode; select pg_sleep(2); commit;"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.wait_for(lambda: self.sql("select count(*) from pg_locks where relation = 'magic_links'::regclass "
                                       "and mode = 'ShareLock' and granted") == "1", "the link writes held")
        asker = threading.Thread(target=ask_link)
        asker.start()
        self.wait_for(lambda: len(self.service.sent("/internal/signup-forks/describe")) == 1, "a description in flight")

        self.stop()
        for follower in followers:
            follower.join()
        asker.join()
        locker.wait(timeout=30)

        self.assertEqual(answers, [(200, True, False)] * 6)
        self.assertEqual(self.sql("select string_agg(attempts || ' ' || coalesce(nullif(last_outcome, ''), '-'), ', ' "
                                  "order by attempts, last_outcome) from owed_service_calls "
                                  "where kind = 'plant-signup-fork'"),
                         "0 -, 0 -, 1 stopping, 1 stopping, 1 stopping, 1 stopping")

        self.assertEqual(self.sql(f"select count(*) || ' ' || count(fork_source) from magic_links "
                                  f"where email = '{linked}'"), "1 1")
        # A mail handed to Resend in the stop's last moment can be lost: its loop quits without letting the send leave.
        mails = [json.loads(body) for body in self.service.sent("/emails")]
        self.assertIn([(mail["to"], mail["template"]["id"]) for mail in mails], ([], [(linked, "magic-link")]))

        logged = self.logged()
        self.assertEqual(logged.count("roadmap call=plant-signup-fork answer=stopping outcome=owed"), 4)
        self.assertEqual(logged.count("the plant workers stopping"), 2)
        self.assertEqual(logged.count("roadmap call=describe-signup-fork answer=stopping outcome=none"), 1)
        self.assertNotIn("cut-at-deadline", logged)
        self.passed = True


if __name__ == "__main__":
    unittest.main(verbosity=2)
