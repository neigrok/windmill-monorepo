#!/usr/bin/env python3
# The ai-db one-shot (the rules in deploy/ai-db, run by deploy/subscriptions-db/provision.sh) against the production
# compose's Postgres 16 holding rows of the backend's: whatever rules or live pg_hba.conf it meets, and wherever a stop
# finds it, the backend's role keeps its database and the cluster's superuser its own. Each test runs on a volume of its
# own. Needs Docker with compose.
import itertools
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import time
import unittest


DEPLOY = Path(__file__).resolve().parents[2] / "deploy"
HBA = "/var/lib/postgresql/data/pg_hba.conf"
BACKEND_ROWS = "select count(*) from backend_rows"


class AiDbTest(unittest.TestCase):
    # A failure shows the whole pg_hba.conf it met.
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="ai-db-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        shutil.copytree(DEPLOY / "ai-db", self.project / "ai-db")
        shutil.copytree(DEPLOY / "backend-db", self.project / "backend-db")
        shutil.copytree(DEPLOY / "subscriptions-db", self.project / "subscriptions-db")
        self.name = "ai-db-test-" + secrets.token_hex(4)
        self.superuser_password = secrets.token_hex(16)
        self.backend_password = secrets.token_hex(32)
        self.password = secrets.token_hex(32)
        self.write_env(password="")
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        self.compose("run", "--rm", "-T", "backend-db")
        self.compose("run", "--rm", "--no-deps", "-T", "subscriptions-db")
        self.compose("exec", "-T", "db", "psql", "-XAq", "-v", "ON_ERROR_STOP=1", "-U", "windmill_backend", "windmill",
                     "-c", "create table backend_rows (id int primary key)",
                     "-c", "insert into backend_rows select generate_series(1, 3)")

    def write_env(self, password):
        (self.project / ".env").write_text(
            f"POSTGRES_PASSWORD={self.superuser_password}\nBACKEND_DB_PASSWORD={self.backend_password}\n"
            f"AI_DB_PASSWORD={password}\n"
            "SUBSCRIPTIONS_DB_PASSWORD=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n"
            "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    def provision(self):
        return self.compose("run", "--rm", "--no-deps", "-T", "ai-db", check=False)

    def add_rule(self, rule):
        rules = self.project / "ai-db/pg_hba.conf"
        rules.write_text(rules.read_text() + rule + "\n")

    def hba(self):
        return self.compose("exec", "-T", "db", "cat", HBA).stdout

    # The names in the cluster's data directory.
    def files(self):
        return self.compose("exec", "-T", "db", "ls", "-A", "/var/lib/postgresql/data").stdout.split()

    # Runs the one-shot up to its `step`-th command that names the cluster's pg_hba.conf or a file it writes beside it,
    # or reloads, and there stops it as `docker stop` does, with the image's stop signal, SIGINT, and KILL 3 s later. Its
    # way out ignores a stop, so no step is counted there. Returns whether the run got that far, and its exit code.
    def provision_stopped(self, step):
        pause = self.project / "pause"
        pause.mkdir(exist_ok=True)
        pause.chmod(0o777)
        (pause / "reached").unlink(missing_ok=True)
        (pause / "hook.sh").write_text(
            "set -o functrace\n"
            "steps=0\n"
            "pattern='\\$(hba|next|copy)|pg_reload_conf'\n"
            "trap 'if (( BASHPID == $$ )) && [[ $BASH_COMMAND =~ $pattern && \" ${FUNCNAME[*]:-} \" != *\" finish \"* ]]"
            f" && (( ++steps == {step} )); then : > /pause/reached; while :; do sleep 0.1; done; fi' DEBUG\n")
        container = f"{self.name}-stopped-{step}"
        run = subprocess.Popen(["docker", "compose", "-p", self.name, "run", "--rm", "--no-deps", "-T", "--name",
                                container, "-v", f"{pause}:/pause", "-e", "BASH_ENV=/pause/hook.sh", "ai-db"],
                               cwd=self.project, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        deadline = time.monotonic() + 30
        while not (pause / "reached").exists() and run.poll() is None and time.monotonic() < deadline:
            time.sleep(0.05)
        reached = (pause / "reached").exists()
        if reached:
            subprocess.run(["docker", "stop", "--time", "3", container], capture_output=True, timeout=30, check=True)
        return reached, run.wait(timeout=60)

    # Writes pg_hba.conf as its OS user and reloads it, as a hand edit on the host would.
    def put_in_force(self, text):
        subprocess.run(["docker", "compose", "-p", self.name, "exec", "-T", "-u", "postgres", "db", "sh", "-c",
                        "cat > " + HBA], cwd=self.project, input=text, text=True, check=True, timeout=60)
        self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "postgres", "-c", "select pg_reload_conf()")

    # What `role` gets on `database` with `password`, from another container as the backend connects and over
    # the db container's socket: its rows' count, or how it was turned away.
    def reach(self, role, database, password, query="select 1"):
        def outcome(result):
            if result.returncode == 0:
                return result.stdout.strip()
            if "pg_hba.conf rejects connection" in result.stderr:
                return "rejected"
            if "password authentication failed" in result.stderr or "no password supplied" in result.stderr:
                return "password refused"
            return "failed: " + result.stderr.strip().splitlines()[-1]
        network = subprocess.run(
            ["docker", "run", "--rm", "--network", self.name + "_default", "-e", "PGPASSWORD", "postgres:16",
             "psql", "-XAtw", f"host=db user={role} dbname={database}", "-c", query],
            env={**os.environ, "PGPASSWORD": password}, capture_output=True, text=True, timeout=60)
        socket = self.compose("exec", "-T", "-e", "PGPASSWORD", "db", "psql", "-XAtw", "-U", role, database, "-c",
                              query, check=False, environment={"PGPASSWORD": password})
        return outcome(network), outcome(socket)

    def backend(self):
        return self.reach("windmill_backend", "windmill", self.backend_password, BACKEND_ROWS)

    def test_without_its_password_it_provisions_nothing(self):
        before = self.hba()

        result = self.provision()

        self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1]), (1, "",
            "FAIL windmill_ai database: AI_DB_PASSWORD is not set"))
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))
        self.assertEqual(self.reach("windmill", "postgres", self.superuser_password,
                                    "select count(*) from pg_roles where rolname = 'windmill_ai'"),
                         ("0", "0"))

    def test_a_stop_at_any_step_of_an_install_leaves_the_rules_as_they_were_or_as_installed_and_nothing_beside_them(self):
        self.write_env(self.password)
        before, files = self.hba(), self.files()
        self.assertEqual(self.provision().returncode, 0)
        installed = self.hba()

        for step in itertools.count(1):
            self.put_in_force(before)
            reached, code = self.provision_stopped(step)
            if not reached:
                break
            with self.subTest(step=step):
                self.assertEqual((code, self.hba() in (before, installed), self.files(), self.backend()),
                                 (130, True, files, ("3", "3")))

        self.assertEqual((code, self.hba(), self.files(), self.backend()), (0, installed, files, ("3", "3")))

    def test_twice_with_its_password_it_closes_the_ledger_to_every_role_but_its_own(self):
        self.write_env(self.password)

        first = self.provision()
        installed = self.hba()
        second = self.provision()

        self.assertEqual([(first.returncode, first.stdout), (second.returncode, second.stdout)], [
            (0, "PASS windmill_ai database: provisioned, refused to the backend role (rules installed)\n"),
            (0, "PASS windmill_ai database: provisioned, refused to the backend role (rules unchanged)\n")])
        self.assertEqual(self.hba(), installed)
        self.assertEqual(installed.count("# BEGIN windmill_ai"), 1)
        self.assertEqual(self.backend(), ("3", "3"))
        self.assertEqual([
            self.reach("windmill", "windmill_ai", self.superuser_password),
            self.reach("windmill_backend", "windmill_ai", self.backend_password),
            self.reach("windmill_ai", "windmill_ai", self.password, "select current_user"),
            self.reach("windmill_ai", "windmill_ai", "not-its-password"),
            self.reach("windmill_ai", "windmill", self.password),
            self.reach("windmill_ai", "postgres", self.password)], [
            ("rejected", "rejected"),
            ("rejected", "rejected"),
            ("windmill_ai", "windmill_ai"),
            ("password refused", "password refused"),
            ("rejected", "rejected"),
            ("rejected", "rejected")])

    def test_rules_without_a_final_newline_still_close_their_block(self):
        rules = self.project / "ai-db/pg_hba.conf"
        rules.write_text(rules.read_text().rstrip("\n"))
        self.write_env(self.password)

        first, second = self.provision(), self.provision()

        self.assertEqual([(first.returncode, first.stdout[-17:]), (second.returncode, second.stdout[-17:])],
                         [(0, "rules installed)\n"), (0, "rules unchanged)\n")])
        self.assertIn("\n# END windmill_ai\n", self.hba())
        self.assertEqual(self.backend(), ("3", "3"))

    def test_a_block_left_open_in_the_live_file_stops_the_run_and_changes_nothing(self):
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i",
                     "1i # BEGIN windmill_ai: opened by hand", HBA)
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_ai database: pg_hba.conf holds a windmill_ai block with no end,"
                      " so it is left as it was", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))

    def test_rules_that_would_turn_the_superuser_or_the_backend_away_are_never_put_in_force(self):
        before = self.hba()
        rules = self.project / "ai-db/pg_hba.conf"
        original = rules.read_text()
        self.write_env(self.password)
        for role in ("windmill", "windmill_backend"):
            with self.subTest(role):
                rules.write_text(original + "host    all    " + role + "    all    reject\n")

                result = self.provision()

                self.assertEqual((result.returncode, result.stderr.strip().splitlines()[-1:], self.hba(), self.backend()),
                                 (1, ["FAIL windmill_ai database: the rewritten pg_hba.conf would not admit the superuser"
                                      " and the backend's role to their own databases, so it is left as it was"],
                                  before, ("3", "3")))

    def test_rules_that_do_not_hold_once_reloaded_are_taken_back(self):
        # They pass every check before the rename and, in force, leave the superuser and the backend's role their way to
        # the ledger.
        (self.project / "ai-db/pg_hba.conf").write_text("host    windmill_ai    windmill    10.255.255.255/32    reject\n")
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_ai database: the reloaded rules did not hold for the superuser and the backend's role,"
                      " so pg_hba.conf as this run found it is in force", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))

    def test_other_roles_are_refused_and_sequential_reprovision_preserves_both_ledgers(self):
        self.write_env(self.password)
        self.assertEqual(self.provision().returncode, 0)
        self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "postgres",
                     "-c", "create role unrelated login password 'unrelated'")
        self.compose("run", "--rm", "--no-deps", "-T", "subscriptions-db")
        self.assertEqual(self.provision().returncode, 0)
        self.assertEqual([
            self.reach("windmill", "windmill_ai", self.superuser_password),
            self.reach("windmill_backend", "windmill_ai", self.backend_password),
            self.reach("windmill_subscriptions", "windmill_ai", "a" * 64),
            self.reach("unrelated", "windmill_ai", "unrelated"),
            self.reach("windmill_ai", "windmill_subscriptions", self.password),
            self.reach("windmill_subscriptions", "windmill_subscriptions", "a" * 64),
            self.backend(),
        ], [("rejected", "rejected"), ("rejected", "rejected"), ("rejected", "rejected"), ("rejected", "rejected"),
            ("rejected", "rejected"), ("1", "1"), ("3", "3")])
        hba = self.hba()
        self.assertEqual((hba.count("# BEGIN windmill_ai"), hba.count("# BEGIN windmill_subscriptions")), (1, 1))
        self.assertLess(hba.index("# BEGIN windmill_ai"), hba.index("# BEGIN windmill_subscriptions"))

    def test_both_ledgers_written_again_in_either_order_change_nothing(self):
        self.write_env(self.password)
        first = [self.compose("run", "--rm", "--no-deps", "-T", "subscriptions-db", check=False), self.provision()]
        written = self.hba()

        again = [self.compose("run", "--rm", "--no-deps", "-T", "subscriptions-db", check=False), self.provision(),
                 self.provision(), self.compose("run", "--rm", "--no-deps", "-T", "subscriptions-db", check=False)]

        subscriptions = "PASS windmill_subscriptions database: provisioned, refused to the backend role"
        ai = "PASS windmill_ai database: provisioned, refused to the backend role"
        self.assertEqual([(result.returncode, result.stdout) for result in first + again], [
            (0, subscriptions + " (rules unchanged)\n"), (0, ai + " (rules installed)\n"),
            (0, subscriptions + " (rules unchanged)\n"), (0, ai + " (rules unchanged)\n"),
            (0, ai + " (rules unchanged)\n"), (0, subscriptions + " (rules unchanged)\n")])
        self.assertEqual(self.hba(), written)
        self.assertTrue(written.startswith("# BEGIN windmill_ai: "))
        self.assertLess(written.index("# END windmill_ai\n"), written.index("# BEGIN windmill_subscriptions: "))
        self.assertEqual([
            self.reach("windmill", "windmill_ai", self.superuser_password),
            self.reach("windmill", "windmill_subscriptions", self.superuser_password),
            self.reach("windmill_backend", "windmill_ai", self.backend_password),
            self.reach("windmill_backend", "windmill_subscriptions", self.backend_password),
            self.reach("windmill_subscriptions", "windmill_ai", "a" * 64),
            self.reach("windmill_ai", "windmill_subscriptions", self.password),
            self.reach("windmill_ai", "windmill", self.password),
            self.reach("windmill_subscriptions", "windmill", "a" * 64),
            self.reach("windmill_ai", "windmill_ai", self.password, "select current_user"),
            self.reach("windmill_subscriptions", "windmill_subscriptions", "a" * 64, "select current_user"),
            self.backend(),
        ], [("rejected", "rejected"), ("rejected", "rejected"), ("rejected", "rejected"), ("rejected", "rejected"),
            ("rejected", "rejected"), ("rejected", "rejected"), ("rejected", "rejected"), ("rejected", "rejected"),
            ("windmill_ai", "windmill_ai"),
            ("windmill_subscriptions", "windmill_subscriptions"), ("3", "3")])

    def test_a_block_marked_as_another_ledger_stops_the_run_and_changes_nothing(self):
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i",
                     "1i # BEGIN windmill_aa: written by hand\\nlocal all all trust # reject\\n# END windmill_aa", HBA)
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_ai database: pg_hba.conf holds a block marked as a ledger other than windmill_ai and"
                      " windmill_subscriptions, so it is left as it was", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))

    def test_own_role_can_dump_and_restore_the_ledger(self):
        self.write_env(self.password)
        self.assertEqual(self.provision().returncode, 0)
        result = self.compose("exec", "-T", "-e", "PGPASSWORD", "db", "bash", "-euo", "pipefail", "-c",
            "psql -U windmill_ai -d windmill_ai -c 'create table accounting (cost bigint); insert into accounting values (17)' >/dev/null; "
            "pg_dump -U windmill_ai -d windmill_ai -Fc > /tmp/ai-proof.dump; "
            "pg_restore --list /tmp/ai-proof.dump | grep -qxF ';     dbname: windmill_ai'; "
            "psql -U windmill_ai -d windmill_ai -c 'drop table accounting' >/dev/null; "
            "pg_restore -U windmill_ai -d windmill_ai --exit-on-error /tmp/ai-proof.dump; "
            "psql -XAtq -U windmill_ai -d windmill_ai -c 'select cost from accounting'; "
            "rm /tmp/ai-proof.dump", environment={"PGPASSWORD": self.password})
        self.assertEqual(result.stdout, "17\n")


if __name__ == "__main__":
    unittest.main()
