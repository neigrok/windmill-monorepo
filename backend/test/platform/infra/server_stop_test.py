import hashlib
import http.client
import json
import os
import re
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import uuid


SERVER = sys.argv.pop(1)
# ProcessStop::kStopBudget and ProcessStop::kExitFlushLimit, in seconds: a stop is over within their sum.
BUDGET = 5.0
EXIT_FLUSH = 3.0
ORIGIN = "http://localhost:5173"
# A reporter that cannot reach its host: an unroutable address.
UNREACHABLE_REPORTS = {"SENTRY_DSN": "https://k@10.255.255.1/1"}
CRASHED = re.compile(r"Segmentation|Abort trap|terminate called|libc\+\+abi|pure virtual|CRASHED")


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


@unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
class ServerStopTest(unittest.TestCase):
    """The real server told to stop: what it exits with, by when, and what it took after the signal.

    A case waits for what it needs to be true — a statement waiting on a lock, a store asleep in a write, the listener
    refusing — and never for a length of time, and bounds what it measures only by the server's own deadline.
    """

    def sql(self, statement):
        result = subprocess.run(["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", statement],
                                capture_output=True, text=True, timeout=60)
        self.assertEqual(result.returncode, 0, result.stderr[:300])
        return result.stdout.strip()

    # What a case's server is started with beside the usual.
    ENVIRONMENT = {"test_a_stop_whose_reports_cannot_be_sent_ends_inside_the_deadline_uncut": UNREACHABLE_REPORTS}

    def setUp(self):
        self.database = os.environ.get("DATABASE_URL")
        self.assertTrue(self.database, "WM_PG_TEST requires DATABASE_URL")
        self.user = str(uuid.uuid4())
        self.cookie = "stop-" + uuid.uuid4().hex
        self.tag = uuid.uuid4().hex[:12]
        self.sql(f"insert into users (id, email) values ('{self.user}', 'stop-{self.tag}@example.test')")
        digest = hashlib.sha256(self.cookie.encode()).hexdigest()
        self.sql(f"insert into sessions (token_hash, user_id, expires_ms) values ('{digest}', '{self.user}', "
                 "(extract(epoch from now()) * 1000)::bigint + 3600000)")
        self.port = free_port()
        self.log = tempfile.NamedTemporaryFile(prefix="server-stop-", suffix=".log", delete=False)
        self.holders = []
        self.triggers = []
        self.server = subprocess.Popen(
            [SERVER], stdout=self.log, stderr=subprocess.STDOUT,
            env={"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "DATABASE_URL": self.database,
                 "PORT": str(self.port), "WINDMILL_HOST": "127.0.0.1", "WINDMILL_ALLOWED_ORIGINS": ORIGIN,
                 **self.ENVIRONMENT.get(self._testMethodName, {})})
        until = time.time() + 120
        while time.time() < until:
            try:
                socket.create_connection(("127.0.0.1", self.port), timeout=0.5).close()
                break
            except OSError:
                self.assertIsNone(self.server.poll(), "the server ended before it listened")
                time.sleep(0.1)
        else:
            self.fail("the server did not listen within 120 s")

    def tearDown(self):
        if self.server.poll() is None:
            self.server.kill()
            self.server.wait(timeout=10)
        for holder in self.holders:
            if holder.poll() is None:
                holder.kill()
            holder.wait(timeout=10)
        for table, name in self.triggers:
            self.sql(f"drop trigger if exists {name} on {table}; drop function if exists {name}()")
        self.sql(f"delete from sessions where user_id = '{self.user}'")
        self.sql(f"delete from users where id = '{self.user}'")
        self.log.close()
        os.unlink(self.log.name)

    # ---- the doors

    def connection(self, timeout=30):
        return http.client.HTTPConnection("127.0.0.1", self.port, timeout=timeout)

    def signed_in(self):
        return {"Cookie": f"wm_session={self.cookie}", "Origin": ORIGIN, "content-type": "application/json"}

    # A request of the signed-in person's own: the status it is answered with.
    def ask(self, method, path, body=None, timeout=30):
        conn = self.connection(timeout)
        conn.request(method, path, json.dumps(body) if body else None, self.signed_in())
        response = conn.getresponse()
        response.read()
        return response.status

    # The person's name as the server's table holds it.
    def name(self):
        return self.sql(f"select name from users where id = '{self.user}'")

    def slow(self, table, when, seconds, event="update"):
        kept = "old" if event == "delete" else "new"
        name = f"wm_stop_{self.tag}_{len(self.triggers)}"
        self.triggers.append((table, name))
        self.sql(f"create function {name}() returns trigger language plpgsql as $$ begin perform pg_sleep({seconds}); "
                 f"return {kept}; end $$; create trigger {name} before {event} on {table} for each row when ({when}) "
                 f"execute function {name}()")

    def refuse(self, table, when):
        name = f"wm_stop_{self.tag}_{len(self.triggers)}"
        self.triggers.append((table, name))
        self.sql(f"create function {name}() returns trigger language plpgsql as $$ begin raise exception 'refused'; end $$; "
                 f"create trigger {name} before insert or update on {table} for each row when ({when}) execute function {name}()")

    def backends(self, state):
        return int(self.sql(f"select count(*) from pg_stat_activity where datname = current_database() and {state}"))

    def await_backends(self, state, what, more_than=0):
        until = time.time() + 60
        while time.time() < until:
            if self.backends(state) > more_than:
                return
            time.sleep(0.05)
        self.fail(f"no statement was {what} within 60 s")

    def await_a_statement_waiting_on_a_lock(self):
        self.await_backends("wait_event_type = 'Lock'", "waiting on a lock")

    def await_the_store_asleep_in_a_write(self):
        # The slow trigger's sleep, in a backend of the server's: the write is with the store.
        self.await_backends("wait_event = 'PgSleep' and query not like 'begin;%'", "asleep in a write")

    def hold(self, statement, seconds):
        asleep = "wait_event = 'PgSleep' and query like 'begin;%'"
        already = self.backends(asleep)
        holder = subprocess.Popen(["psql", self.database, "-XAtq", "-c", f"begin; {statement}; select pg_sleep({seconds}); rollback;"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.holders.append(holder)
        self.await_backends(asleep, "holding its lock", more_than=already)

    def in_flight(self, call):
        outcome = {}

        def run():
            try:
                outcome["answer"] = call()
            except Exception as error:  # the caller's view: no answer, and how the connection ended
                outcome["unanswered"] = type(error).__name__
        thread = threading.Thread(target=run)
        thread.start()
        return thread, outcome

    def stop(self, within):
        told = time.time()
        self.server.send_signal(signal.SIGTERM)
        try:
            code = self.server.wait(timeout=within + 20)
        except subprocess.TimeoutExpired:
            self.fail(f"the server was still running {within + 20:.0f} s after the signal")
        return code, time.time() - told

    def logged(self):
        self.log.flush()
        with open(self.log.name, errors="replace") as log:
            return log.read()

    def assert_clean_exit(self, code, took, within):
        log = self.logged()
        self.assertEqual(code, 0, "the server did not exit 0: " + "; ".join(CRASHED.findall(log))[:200])
        self.assertLessEqual(took, within)
        self.assertIsNone(CRASHED.search(log))
        self.assertNotIn("%00", log)
        self.assertNotIn("\x00", log)

    # ---- the cases

    def test_a_stop_whose_reports_cannot_be_sent_ends_inside_the_deadline_uncut(self):
        # A write that failed before the stop leaves a report the reporter cannot send. The stop itself is over at once;
        # the watch on it ends before the report is tried, so it is not cut while it writes it out, and the report is
        # waited for no longer than its limit.
        self.refuse("users", f"new.id = '{self.user}'")
        self.assertEqual(self.ask("PATCH", "/v1/me", {"name": "John Doe"}), 500)

        code, took = self.stop(BUDGET + EXIT_FLUSH)

        self.assert_clean_exit(code, took, BUDGET + 1.0)
        log = self.logged()
        self.assertIn('"operation":"platform.PATCH.v1.me","outcome":"failed"', log)  # the failure a report is owed for
        self.assertNotIn("cut-at-deadline", log)

    def test_a_stop_with_a_request_still_running_exits_by_the_deadline_and_that_request_is_not_answered(self):
        # Closing the account ends its session and stamps its row: two statements of one transaction, each asleep inside
        # the pool's 5 s statement_timeout and together past the budget.
        self.slow("sessions", f"old.user_id = '{self.user}'", 4, event="delete")
        self.slow("users", f"new.id = '{self.user}'", 4)
        caller, told = self.in_flight(lambda: self.ask("DELETE", "/v1/me", {"account": self.user}, timeout=40))
        self.await_the_store_asleep_in_a_write()

        code, took = self.stop(BUDGET + EXIT_FLUSH)
        caller.join(timeout=30)

        self.assert_clean_exit(code, took, BUDGET + EXIT_FLUSH)
        self.assertGreaterEqual(took, BUDGET - 0.5)
        self.assertNotIn("answer", told)
        self.assertIn(told.get("unanswered"), ("RemoteDisconnected", "ConnectionResetError", "IncompleteRead", "BrokenPipeError"))
        self.assertEqual(len(re.findall(r"server_stop outcome=cut-at-deadline budget_ms=5000", self.logged())), 1)

    def test_a_request_that_reaches_the_server_once_it_is_stopping_is_answered_a_bare_503_after_the_one_ahead_of_it(self):
        self.slow("users", f"new.id = '{self.user}'", 1)
        write = json.dumps({"name": "John Doe"})
        # Two requests in one write on one connection: the second is read with the first and reached after it.
        both = (f"PATCH /v1/me HTTP/1.1\r\nHost: 127.0.0.1:{self.port}\r\nOrigin: {ORIGIN}\r\n"
                f"Cookie: wm_session={self.cookie}\r\ncontent-type: application/json\r\n"
                f"Content-Length: {len(write)}\r\n\r\n{write}"
                f"GET /v1/me HTTP/1.1\r\nHost: 127.0.0.1:{self.port}\r\nCookie: wm_session={self.cookie}\r\n\r\n")
        caller = socket.create_connection(("127.0.0.1", self.port), timeout=BUDGET + EXIT_FLUSH + 20)
        caller.sendall(both.encode())
        self.await_the_store_asleep_in_a_write()

        told = time.time()
        self.server.send_signal(signal.SIGTERM)
        received = b""
        try:
            while chunk := caller.recv(65536):
                received += chunk
        except OSError:
            pass
        caller.close()
        code = self.server.wait(timeout=BUDGET + EXIT_FLUSH + 20)

        self.assert_clean_exit(code, time.time() - told, BUDGET + EXIT_FLUSH)
        self.assertEqual(re.findall(rb"HTTP/1\.1 (\d+)", received), [b"200", b"503"])
        unavailable = received[received.rindex(b"HTTP/1.1 503"):].lower()
        self.assertIn(b"content-length: 0\r\n", unavailable)
        self.assertTrue(unavailable.endswith(b"\r\n\r\n"), "the 503 carries no body")
        self.assertEqual(self.name(), "John Doe")

    def test_a_request_a_worker_answers_after_the_loops_stopped_is_logged_by_its_route(self):
        # An installation's door reads the caller on a worker, which waits here on the lock.
        self.hold("lock table sessions in access exclusive mode", 2.5)
        caller, _ = self.in_flight(lambda: self.ask("GET", "/v1/ai/installations/current",
                                                    timeout=BUDGET + EXIT_FLUSH + 20))
        self.await_a_statement_waiting_on_a_lock()

        code, took = self.stop(BUDGET + EXIT_FLUSH)
        caller.join(timeout=30)

        self.assert_clean_exit(code, took, BUDGET + EXIT_FLUSH)
        after = self.logged()
        self.assertRegex(after, r"http GET /v1/ai/installations/current \d+ ",
                         "the read was not in flight at the signal: the case proves nothing")


if __name__ == "__main__":
    unittest.main()
