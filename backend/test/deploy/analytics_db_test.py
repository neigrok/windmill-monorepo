#!/usr/bin/env python3
# The analytics-db one-shot (the rules in deploy/analytics-db, run by deploy/subscriptions-db/provision.sh) on the
# production compose's Postgres 16 beside the subscription and AI databases: its ledger admits its own role alone, theirs
# stay closed to it, and the backend keeps its rows. Each test runs on a volume of its own. Needs Docker with compose.
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import unittest


DEPLOY = Path(__file__).resolve().parents[2] / "deploy"
HBA = "/var/lib/postgresql/data/pg_hba.conf"


class AnalyticsDbTest(unittest.TestCase):
    # A failure shows the whole pg_hba.conf it met.
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="analytics-db-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        for folder in ("subscriptions-db", "ai-db", "analytics-db"):
            shutil.copytree(DEPLOY / folder, self.project / folder)
        self.name = "analytics-db-test-" + secrets.token_hex(4)
        self.passwords = {"POSTGRES_PASSWORD": secrets.token_hex(16), "SUBSCRIPTIONS_DB_PASSWORD": secrets.token_hex(32),
                          "AI_DB_PASSWORD": secrets.token_hex(32), "ANALYTICS_DB_PASSWORD": secrets.token_hex(32)}
        self.write_env(self.passwords)
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        self.compose("exec", "-T", "db", "psql", "-XAq", "-v", "ON_ERROR_STOP=1", "-U", "windmill", "windmill",
                     "-c", "create table backend_rows (id int primary key)",
                     "-c", "insert into backend_rows select generate_series(1, 3)")

    def write_env(self, passwords):
        (self.project / ".env").write_text("".join(f"{key}={value}\n" for key, value in passwords.items()) +
                                           "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    # Each one-shot alone, as the deploy runs it once the one before it has exited.
    def provision(self, one_shot):
        return self.compose("run", "--rm", "--no-deps", "-T", one_shot, check=False)

    def hba(self):
        return self.compose("exec", "-T", "db", "cat", HBA).stdout

    # What `role` gets on `database` with its own password, from another container as a service connects and over the db
    # container's socket: the query's answer, or how it was turned away.
    def reach(self, role, database, query="select 1"):
        password = {"windmill": self.passwords["POSTGRES_PASSWORD"], "windmill_subscriptions":
                    self.passwords["SUBSCRIPTIONS_DB_PASSWORD"], "windmill_ai": self.passwords["AI_DB_PASSWORD"],
                    "windmill_analytics": self.passwords["ANALYTICS_DB_PASSWORD"]}[role]

        def outcome(result):
            if result.returncode == 0:
                return result.stdout.strip()
            if "pg_hba.conf rejects connection" in result.stderr:
                return "rejected"
            return "failed: " + result.stderr.strip().splitlines()[-1]
        network = subprocess.run(
            ["docker", "run", "--rm", "--network", self.name + "_default", "-e", "PGPASSWORD", "postgres:16",
             "psql", "-XAtw", f"host=db user={role} dbname={database}", "-c", query],
            env={**os.environ, "PGPASSWORD": password}, capture_output=True, text=True, timeout=60)
        socket = self.compose("exec", "-T", "-e", "PGPASSWORD", "db", "psql", "-XAtw", "-U", role, database, "-c",
                              query, check=False, environment={"PGPASSWORD": password})
        return outcome(network), outcome(socket)

    def test_without_its_password_it_provisions_nothing(self):
        self.write_env({**self.passwords, "ANALYTICS_DB_PASSWORD": ""})
        before = self.hba()

        result = self.provision("analytics-db")

        roles = self.compose("exec", "-T", "db", "psql", "-XAtq", "-U", "windmill", "windmill",
                             "-c", "select count(*) from pg_roles where rolname = 'windmill_analytics'")
        self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1], roles.stdout),
                         (1, "", "FAIL windmill_analytics database: ANALYTICS_DB_PASSWORD is not set", "0\n"))
        self.assertEqual(self.hba(), before)

    def test_after_the_other_ledgers_it_admits_its_own_role_alone_and_theirs_stay_closed_to_it(self):
        one_shots = ("subscriptions-db", "ai-db", "analytics-db")
        first = [self.provision(one_shot) for one_shot in one_shots]
        written = self.hba()
        again = [self.provision(one_shot) for one_shot in reversed(one_shots)]

        passed = {"subscriptions-db": "windmill_subscriptions", "ai-db": "windmill_ai", "analytics-db": "windmill_analytics"}
        # Without the reader's secrets, analytics-db ends on a line that says so.
        dark = {"analytics-db": "NOTE windmill_analytics_reader role: ANALYTICS_READER_DB_PASSWORD and ANALYTICS_TIME_ZONE "
                                "are not set, so windmill_analytics_reader is not provisioned\n"}
        self.assertEqual([(result.returncode, result.stdout) for result in first + again], [
            *[(0, f"PASS {passed[one_shot]} database: provisioned, refused to the backend role (rules installed)\n" +
              dark.get(one_shot, "")) for one_shot in one_shots],
            *[(0, f"PASS {passed[one_shot]} database: provisioned, refused to the backend role (rules unchanged)\n" +
              dark.get(one_shot, "")) for one_shot in reversed(one_shots)]])
        self.assertEqual(self.hba(), written)
        self.assertTrue(written.startswith("# BEGIN windmill_ai: "))
        self.assertLess(written.index("# END windmill_ai\n"), written.index("# BEGIN windmill_analytics: "))
        self.assertLess(written.index("# END windmill_analytics\n"), written.index("# BEGIN windmill_subscriptions: "))
        self.assertEqual([
            self.reach("windmill", "windmill_analytics"),
            self.reach("windmill_ai", "windmill_analytics"),
            self.reach("windmill_subscriptions", "windmill_analytics"),
            self.reach("windmill_analytics", "windmill"),
            self.reach("windmill_analytics", "windmill_ai"),
            self.reach("windmill_analytics", "windmill_subscriptions"),
            self.reach("windmill_analytics", "postgres"),
            self.reach("windmill_analytics", "windmill_analytics", "select current_user"),
            self.reach("windmill_ai", "windmill_ai", "select current_user"),
            self.reach("windmill_subscriptions", "windmill_subscriptions", "select current_user"),
            self.reach("windmill", "windmill", "select count(*) from backend_rows"),
        ], [("rejected", "rejected")] * 7 + [("windmill_analytics", "windmill_analytics"), ("windmill_ai", "windmill_ai"),
                                              ("windmill_subscriptions", "windmill_subscriptions"), ("3", "3")])


if __name__ == "__main__":
    unittest.main()
