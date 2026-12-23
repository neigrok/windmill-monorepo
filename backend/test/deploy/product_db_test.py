#!/usr/bin/env python3
# The one-shot of each product's database (the rules in deploy/<product>-db, run by deploy/subscriptions-db/provision.sh)
# on the production compose's Postgres 16 beside the other ledgers: a product's database admits its own role alone, that
# role reaches no other database, and the backend and each ledger keep theirs. Each test runs on a volume of its own.
# Needs Docker with compose.
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import unittest


DEPLOY = Path(__file__).resolve().parents[2] / "deploy"


class ProductDbTest(unittest.TestCase):
    # A failure shows the whole pg_hba.conf it met.
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="product-db-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        for folder in ("subscriptions-db", "ai-db", "analytics-db", "roadmap-db", "journal-db"):
            shutil.copytree(DEPLOY / folder, self.project / folder)

        self.passwords = {"windmill": secrets.token_hex(16), "windmill_subscriptions": secrets.token_hex(32),
                          "windmill_ai": secrets.token_hex(32), "windmill_analytics": secrets.token_hex(32),
                          "windmill_roadmap": secrets.token_hex(32), "windmill_journal": secrets.token_hex(32)}
        self.write_env(self.passwords)

        self.name = "product-db-test-" + secrets.token_hex(4)
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        self.compose("exec", "-T", "db", "psql", "-XAq", "-v", "ON_ERROR_STOP=1", "-U", "windmill", "windmill",
                     "-c", "create table backend_rows (id int primary key)",
                     "-c", "insert into backend_rows select generate_series(1, 3)")

    def write_env(self, passwords):
        variables = {"POSTGRES_PASSWORD": passwords["windmill"],
                     **{ledger.removeprefix("windmill_").upper() + "_DB_PASSWORD": password
                        for ledger, password in passwords.items() if ledger != "windmill"},
                     "DOMAIN_APP": "app.localhost", "DOMAIN_API": "api.localhost", "ACME_EMAIL": "ops@example.invalid"}
        (self.project / ".env").write_text("".join(f"{key}={value}\n" for key, value in variables.items()))

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    # Each one-shot alone, as the deploy runs it once the one before it has exited.
    def provision(self, one_shot):
        return self.compose("run", "--rm", "--no-deps", "-T", one_shot, check=False)

    def hba(self):
        return self.compose("exec", "-T", "db", "cat", "/var/lib/postgresql/data/pg_hba.conf").stdout

    # What `role` gets on `database` with its own password, from another container as a service connects and over the db
    # container's socket: the query's answer, or how it was turned away.
    def reach(self, role, database, query="select current_user"):
        def outcome(result):
            if result.returncode == 0:
                return result.stdout.strip()
            if "pg_hba.conf rejects connection" in result.stderr:
                return "rejected"
            return "failed: " + result.stderr.strip().splitlines()[-1]

        network = subprocess.run(
            ["docker", "run", "--rm", "--network", self.name + "_default", "-e", "PGPASSWORD", "postgres:16",
             "psql", "-XAtw", f"host=db user={role} dbname={database}", "-c", query],
            env={**os.environ, "PGPASSWORD": self.passwords[role]}, capture_output=True, text=True, timeout=60)
        socket = self.compose("exec", "-T", "-e", "PGPASSWORD", "db", "psql", "-XAtw", "-U", role, database, "-c",
                              query, check=False, environment={"PGPASSWORD": self.passwords[role]})
        return outcome(network), outcome(socket)

    def test_without_its_password_it_provisions_nothing(self):
        self.write_env({**self.passwords, "windmill_roadmap": "", "windmill_journal": ""})
        before = self.hba()

        for product in ("roadmap", "journal"):
            with self.subTest(product):
                result = self.provision(product + "-db")

                roles = self.reach("windmill", "windmill",
                                   f"select count(*) from pg_roles where rolname = 'windmill_{product}'")
                unset = f"FAIL windmill_{product} database: {product.upper()}_DB_PASSWORD is not set"
                self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1], roles),
                                 (1, "", unset, ("0", "0")))
                self.assertEqual(self.hba(), before)

    def test_after_the_other_ledgers_each_admits_its_own_role_alone_and_theirs_stay_closed_to_it(self):
        one_shots = ("subscriptions-db", "ai-db", "analytics-db", "roadmap-db", "journal-db")
        ledgers = ["windmill_ai", "windmill_analytics", "windmill_journal", "windmill_roadmap", "windmill_subscriptions"]
        products = ["windmill_roadmap", "windmill_journal"]

        first = [self.provision(one_shot).returncode for one_shot in one_shots]
        written = self.hba()
        again = [self.provision(one_shot) for one_shot in one_shots]

        self.assertEqual((first, [result.returncode for result in again]), ([0] * 5, [0] * 5))
        self.assertEqual([result.stdout for result in again[-2:]],
                         [f"PASS {product} database: provisioned, refused to the backend role (rules unchanged)\n"
                          for product in products])
        self.assertEqual(self.hba(), written)
        blocks = [line.split(":")[0] for line in written.splitlines() if line.startswith(("# BEGIN ", "# END "))]
        self.assertEqual(blocks, [f"# {edge} {ledger}" for ledger in ledgers for edge in ("BEGIN", "END")])

        for product in products:
            others = [role for role in self.passwords if role != product]
            refused = {**{(role, product): self.reach(role, product) for role in others},
                       **{(product, database): self.reach(product, database) for database in (*others, "postgres")}}
            self.assertEqual(refused, {pair: ("rejected", "rejected") for pair in refused})
        self.assertEqual({ledger: self.reach(ledger, ledger) for ledger in ledgers},
                         {ledger: (ledger, ledger) for ledger in ledgers})
        self.assertEqual(self.reach("windmill", "windmill", "select count(*) from backend_rows"), ("3", "3"))


if __name__ == "__main__":
    unittest.main()
