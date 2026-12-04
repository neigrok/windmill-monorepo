#!/usr/bin/env python3
# The subscriptions-db one-shot (deploy/subscriptions-db) against the production compose's Postgres 16 holding
# rows of the backend's: whatever rules or live pg_hba.conf it meets, and wherever a stop or a kill finds it, the
# backend's role keeps its database. Each test runs on a volume of its own. Needs Docker with compose.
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


class SubscriptionsDbTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="subscriptions-db-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        shutil.copytree(DEPLOY / "subscriptions-db", self.project / "subscriptions-db")
        self.name = "subscriptions-db-test-" + secrets.token_hex(4)
        self.superuser_password = secrets.token_hex(16)
        self.password = secrets.token_hex(32)
        self.write_env(password="")
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        self.compose("exec", "-T", "db", "psql", "-XAq", "-v", "ON_ERROR_STOP=1", "-U", "windmill", "windmill",
                     "-c", "create table backend_rows (id int primary key)",
                     "-c", "insert into backend_rows select generate_series(1, 3)")

    def write_env(self, password):
        (self.project / ".env").write_text(
            f"POSTGRES_PASSWORD={self.superuser_password}\nSUBSCRIPTIONS_DB_PASSWORD={password}\n"
            "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    def provision(self):
        return self.compose("run", "--rm", "-T", "subscriptions-db", check=False)

    def add_rule(self, rule):
        rules = self.project / "subscriptions-db/pg_hba.conf"
        rules.write_text(rules.read_text() + rule + "\n")

    def hba(self):
        return self.compose("exec", "-T", "db", "cat", HBA).stdout

    # The names in the cluster's data directory.
    def files(self):
        return self.compose("exec", "-T", "db", "ls", "-A", "/var/lib/postgresql/data").stdout.split()

    # Runs the one-shot up to the `step`-th command that names the cluster's pg_hba.conf, a file the one-shot writes
    # beside it, or a reload, and there stops it as `docker stop` does, with the image's stop signal, SIGINT, and KILL
    # 3 s later, or kills it. Returns whether the run got that far, and its exit code.
    def provision_stopped(self, step, signal):
        pause = self.project / "pause"
        pause.mkdir(exist_ok=True)
        pause.chmod(0o777)
        (pause / "reached").unlink(missing_ok=True)
        (pause / "hook.sh").write_text(
            "set -o functrace\n"
            "steps=0\n"
            "pattern='\\$(hba|next|candidate|previous)|pg_reload_conf'\n"
            f"trap 'if (( BASHPID == $$ )) && [[ $BASH_COMMAND =~ $pattern ]] && (( ++steps == {step} )); then"
            " : > /pause/reached; while :; do sleep 0.1; done; fi' DEBUG\n")
        container = f"{self.name}-stopped-{step}"
        run = subprocess.Popen(["docker", "compose", "-p", self.name, "run", "--rm", "-T", "--name", container,
                                "-v", f"{pause}:/pause", "-e", "BASH_ENV=/pause/hook.sh", "subscriptions-db"],
                               cwd=self.project, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        deadline = time.monotonic() + 30
        while not (pause / "reached").exists() and run.poll() is None and time.monotonic() < deadline:
            time.sleep(0.05)
        reached = (pause / "reached").exists()
        if reached:
            stop = ["stop", "--time", "3"] if signal == "stop" else ["kill"]
            subprocess.run(["docker", *stop, container], capture_output=True, timeout=30, check=True)
        return reached, run.wait(timeout=60)

    def test_a_stop_at_any_step_leaves_the_rules_in_force_as_they_were_and_nothing_beside_them(self):
        self.add_rule("host    windmill    windmill    0.0.0.0/0    reject")
        self.write_env(self.password)
        before, files = self.hba(), self.files()

        for step in itertools.count(1):
            reached, code = self.provision_stopped(step, "stop")
            if not reached:
                break
            with self.subTest(step=step):
                self.assertEqual((code, self.hba(), self.files(), self.backend()), (130, before, files, ("3", "3")))
            self.put_in_force(before)

        self.assertEqual((code, self.hba(), self.files(), self.backend()), (1, before, files, ("3", "3")))

    def test_a_stop_at_any_step_of_an_install_leaves_the_rules_as_they_were_or_as_installed_and_nothing_beside_them(self):
        self.write_env(self.password)
        before, files = self.hba(), self.files()
        self.assertEqual(self.provision().returncode, 0)
        installed = self.hba()

        for step in itertools.count(1):
            self.put_in_force(before)
            reached, code = self.provision_stopped(step, "stop")
            if not reached:
                break
            with self.subTest(step=step):
                self.assertEqual((code, self.hba() in (before, installed), self.files(), self.backend()),
                                 (130, True, files, ("3", "3")))

        self.assertEqual((code, self.hba(), self.files(), self.backend()), (0, installed, files, ("3", "3")))

    def test_a_kill_at_any_step_of_an_install_leaves_the_rules_as_they_were_or_as_installed_and_the_next_run_clears_up(self):
        self.write_env(self.password)
        before, files = self.hba(), self.files()
        self.assertEqual(self.provision().returncode, 0)
        installed = self.hba()

        for step in itertools.count(1):
            self.put_in_force(before)
            reached, code = self.provision_stopped(step, "kill")
            if not reached:
                break
            with self.subTest(step=step):
                self.assertEqual((code, self.hba() in (before, installed), self.backend()), (137, True, ("3", "3")))

        self.assertEqual((code, self.hba(), self.files(), self.backend()), (0, installed, files, ("3", "3")))

    def test_a_kill_at_any_step_never_puts_on_disk_rules_that_would_turn_the_backend_away(self):
        self.add_rule("host    all    windmill    all    reject")
        self.write_env(self.password)
        before, files = self.hba(), self.files()

        for step in itertools.count(1):
            reached, code = self.provision_stopped(step, "kill")
            if not reached:
                break
            with self.subTest(step=step):
                self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "windmill", "-c",
                             "select pg_reload_conf()")
                self.assertEqual((code, self.hba(), self.backend()), (137, before, ("3", "3")))
            self.put_in_force(before)

        self.assertEqual((code, self.hba(), self.files(), self.backend()), (1, before, files, ("3", "3")))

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
        return self.reach("windmill", "windmill", self.superuser_password, BACKEND_ROWS)

    def test_without_its_password_it_provisions_nothing(self):
        before = self.hba()

        result = self.provision()

        self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1]), (1, "",
            "FAIL windmill_subscriptions database: SUBSCRIPTIONS_DB_PASSWORD is not set"))
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))
        self.assertEqual(self.reach("windmill", "windmill", self.superuser_password,
                                    "select count(*) from pg_roles where rolname = 'windmill_subscriptions'"),
                         ("0", "0"))

    def test_twice_with_its_password_it_closes_the_ledger_to_every_role_but_its_own(self):
        self.write_env(self.password)

        first = self.provision()
        installed = self.hba()
        second = self.provision()

        self.assertEqual([(first.returncode, first.stdout), (second.returncode, second.stdout)], [
            (0, "PASS windmill_subscriptions database: provisioned, refused to the backend role (rules installed)\n"),
            (0, "PASS windmill_subscriptions database: provisioned, refused to the backend role (rules unchanged)\n")])
        self.assertEqual(self.hba(), installed)
        self.assertEqual(installed.count("# BEGIN windmill_subscriptions"), 1)
        self.assertEqual(self.backend(), ("3", "3"))
        self.assertEqual([
            self.reach("windmill", "windmill_subscriptions", self.superuser_password),
            self.reach("windmill_subscriptions", "windmill_subscriptions", self.password, "select current_user"),
            self.reach("windmill_subscriptions", "windmill_subscriptions", "not-its-password"),
            self.reach("windmill_subscriptions", "windmill", self.password),
            self.reach("windmill_subscriptions", "postgres", self.password)], [
            ("rejected", "rejected"),
            ("windmill_subscriptions", "windmill_subscriptions"),
            ("password refused", "password refused"),
            ("rejected", "rejected"),
            ("rejected", "rejected")])

    def test_rules_without_a_final_newline_still_close_their_block(self):
        rules = self.project / "subscriptions-db/pg_hba.conf"
        rules.write_text(rules.read_text().rstrip("\n"))
        self.write_env(self.password)

        first, second = self.provision(), self.provision()

        self.assertEqual([(first.returncode, first.stdout[-17:]), (second.returncode, second.stdout[-17:])],
                         [(0, "rules installed)\n"), (0, "rules unchanged)\n")])
        self.assertIn("\n# END windmill_subscriptions\n", self.hba())
        self.assertEqual(self.backend(), ("3", "3"))

    def test_a_block_left_open_in_the_live_file_stops_the_run_and_changes_nothing(self):
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i",
                     "1i # BEGIN windmill_subscriptions: opened by hand", HBA)
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_subscriptions database: pg_hba.conf holds a windmill_subscriptions block with no end,"
                      " so it is left as it was", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))

    def test_a_rule_ahead_that_postgres_reads_as_admitting_stops_the_run_however_it_is_written(self):
        self.write_env(self.password)
        self.assertEqual(self.provision().returncode, 0)
        installed = self.hba()
        for name, rule in (("a trailing comment", "local all all trust # reject"),
                           ("a continued line", "local\\\n  windmill_subscriptions windmill trust")):
            with self.subTest(name):
                edited = "# BEGIN windmill_ai: edited by hand\n" + rule + "\n# END windmill_ai\n" + installed
                self.put_in_force(edited)

                result = self.provision()

                self.assertEqual(result.returncode, 1)
                self.assertIn("FAIL windmill_subscriptions database: a rule ahead of the windmill_subscriptions block in pg_hba.conf"
                              " could admit a role to it, so the file is left as it was, for that rule to be removed by"
                              " hand", result.stderr.splitlines())
                self.assertEqual(self.hba(), edited)
                self.put_in_force(installed)

    # Writes pg_hba.conf as its OS user and reloads it, as a hand edit on the host would.
    def put_in_force(self, text):
        subprocess.run(["docker", "compose", "-p", self.name, "exec", "-T", "-u", "postgres", "db", "sh", "-c",
                        "cat > " + HBA], cwd=self.project, input=text, text=True, check=True, timeout=60)
        self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "windmill", "-c", "select pg_reload_conf()")

    def test_rules_that_would_turn_the_backend_away_are_never_put_in_force(self):
        self.add_rule("host    all    windmill    all    reject")
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_subscriptions database: the rewritten pg_hba.conf would not admit the backend's role,"
                      " so it is left as it was", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))

    def test_rules_that_turn_the_backend_away_once_reloaded_are_taken_back(self):
        self.add_rule("host    windmill    windmill    0.0.0.0/0    reject")
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_subscriptions database: the reloaded rules did not hold for the backend's role, so the"
                      " previous pg_hba.conf is back in force", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))


if __name__ == "__main__":
    unittest.main()
