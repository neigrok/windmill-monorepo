import http.client
import os
import socket
import subprocess
import sys
import tempfile
import time
import unittest


SERVER = sys.argv.pop(1)
ORIGIN = "http://localhost:5173"
# A database nobody answers at: a server that refuses opens no connection first.
NOWHERE = "postgresql://127.0.0.1:9/none?connect_timeout=1"


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


# The settings by which `service` is called, its doors at a port nobody answers at.
def called(service):
    return {f"{service}_INTERNAL_URL": f"http://127.0.0.1:{free_port()}",
            f"{service}_INTERNAL_SECRET": "PRIVATE-internal-" + service}


class ServiceSettingsTest(unittest.TestCase):
    # The real server started with the settings of the product services it works with unset, in part, whole or equal.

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

    def ask(self, port, method, path):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        connection.request(method, path)
        response = connection.getresponse()
        response.read()
        connection.close()
        return response.status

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
            self.assertEqual(self.ask(port, "GET", "/v1/me"), 401)
            output = self.stopped()
            self.assertEqual([value for value in settings.values() if "PRIVATE" in value and value in output], [])
            said[services] = [name for name in ("product services: off", "roadmap service: each call", "gym service: each call",
                                                "journal service: each call", "internal doors listening") if name in output]

        self.assertEqual(said, {
            (): ["product services: off"],
            ("ROADMAP",): ["roadmap service: each call", "internal doors listening"],
            ("ROADMAP", "GYM", "JOURNAL"): ["roadmap service: each call", "gym service: each call",
                                            "journal service: each call", "internal doors listening"]})
        self.passed = True


if __name__ == "__main__":
    unittest.main(verbosity=2)
