import base64
import os
import secrets
import socket
import subprocess
import sys
import tempfile
import time
import unittest


SERVER = sys.argv.pop(1)
# A database nobody answers at: a server that refuses opens no connection first.
NOWHERE = "postgresql://127.0.0.1:9/none?connect_timeout=1"
PEM_NOT_A_KEY = "-----BEGIN PRIVATE KEY-----\nbm90IGEga2V5\n-----END PRIVATE KEY-----\n"


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def seal_key():
    return base64.urlsafe_b64encode(secrets.token_bytes(32)).rstrip(b"=").decode()


def environment(port, database, apple):
    return {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/"), "PORT": str(port),
            "WINDMILL_HOST": "127.0.0.1", "DATABASE_URL": database, **apple}


class AppleSettingsTest(unittest.TestCase):
    # The real server started with Sign in with Apple's settings unset, in part, or malformed (AUTH.md, Apple's tokens).

    def output(self, log):
        with open(log.name, errors="replace") as text:
            return text.read()

    def started(self, apple):
        port = free_port()
        log = tempfile.NamedTemporaryFile(prefix="apple-settings-", suffix=".log", delete=False)
        server = subprocess.Popen([SERVER], stdout=log, stderr=subprocess.STDOUT,
                                  env=environment(port, os.environ.get("DATABASE_URL"), apple))
        try:
            until = time.time() + 120
            while True:
                self.assertIsNone(server.poll(), f"the server ended before it listened; its log is {log.name}")
                self.assertLess(time.time(), until, f"the server did not listen within 120 s; its log is {log.name}")
                try:
                    socket.create_connection(("127.0.0.1", port), timeout=0.5).close()
                    break
                except OSError:
                    time.sleep(0.1)
            # Said while it serves, as a running deployment's log shows it, not only once it exits.
            said_by = time.time() + 10
            while "apple tokens:" not in self.output(log):
                self.assertLess(time.time(), said_by, f"no apple tokens line while it served; its log is {log.name}")
                time.sleep(0.1)
            server.terminate()
            self.assertEqual(server.wait(timeout=30), 0, f"the server's log is {log.name}")
            return self.output(log)
        finally:
            if server.poll() is None:
                server.kill()
                server.wait(timeout=10)
            log.close()

    def refused(self, apple):
        log = tempfile.NamedTemporaryFile(prefix="apple-settings-", suffix=".log", delete=False)
        server = subprocess.Popen([SERVER], stdout=log, stderr=subprocess.STDOUT,
                                  env=environment(free_port(), NOWHERE, apple))
        try:
            self.assertEqual(server.wait(timeout=60), 1, f"the server's log is {log.name}")
            return self.output(log)
        finally:
            if server.poll() is None:
                server.kill()
                server.wait(timeout=10)
            log.close()

    @unittest.skipUnless(os.environ.get("WM_PG_TEST"), "SKIP: set WM_PG_TEST and DATABASE_URL for Postgres cases")
    def test_keys_unset_start_the_server_and_one_line_says_which_is_unset_and_none_of_its_value(self):
        self.assertTrue(os.environ.get("DATABASE_URL"), "WM_PG_TEST requires DATABASE_URL")
        sealed_alone = seal_key()
        cases = [
            ({}, "apple tokens: kept=no client_id=unset sign_in_key=unset seal_key=unset"),
            ({"APPLE_CLIENT_ID": "com.example.settings", "APPLE_TOKEN_SEAL_KEY": sealed_alone},
             "apple tokens: kept=no client_id=set sign_in_key=unset seal_key=set"),
        ]
        for apple, line in cases:
            with self.subTest(set=sorted(apple)):
                output = self.started(apple)
                said = [text[text.index("apple tokens:"):text.rindex(" - ")] for text in output.splitlines()
                        if "apple tokens:" in text]
                self.assertEqual(said, [line])
                self.assertNotIn(sealed_alone, output)

    def test_a_key_set_but_malformed_refuses_to_start_naming_its_variable_and_none_of_its_value(self):
        team, key = "TEAM123456", "KEY1234567"
        whole = {"APPLE_CLIENT_ID": "com.example.settings", "APPLE_TEAM_ID": team, "APPLE_KEY_ID": key,
                 "APPLE_PRIVATE_KEY": PEM_NOT_A_KEY}
        cases = [
            ({"APPLE_TEAM_ID": team},
             "APPLE_TEAM_ID, APPLE_KEY_ID and APPLE_PRIVATE_KEY are set together or not at all"),
            ({**whole, "APPLE_TEAM_ID": "team-0123"}, "APPLE_TEAM_ID must be the ten-character Apple team identifier"),
            ({**whole, "APPLE_KEY_ID": "key-012345"},
             "APPLE_KEY_ID must be the ten-character identifier of the Sign in with Apple key"),
            (whole, "APPLE_PRIVATE_KEY must be the Sign in with Apple key's .p8, a PKCS#8 P-256 key"),
            ({"APPLE_TOKEN_SEAL_KEY": "c2hvcnQtc2VhbC1rZXk"},
             "APPLE_TOKEN_SEAL_KEY must be 32 random bytes as unpadded base64url"),
        ]
        for apple, message in cases:
            with self.subTest(message=message):
                output = self.refused(apple)
                self.assertEqual([text for text in output.splitlines() if "refusing to start" in text],
                                 ["refusing to start: " + message])
                for name, value in apple.items():
                    if name != "APPLE_CLIENT_ID":
                        self.assertNotIn(value.strip(), output)


if __name__ == "__main__":
    unittest.main()
