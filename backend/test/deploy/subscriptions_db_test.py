#!/usr/bin/env python3
# The subscriptions-db one-shot (deploy/subscriptions-db) against the production compose's Postgres 16 holding
# rows of the backend's: whatever rules or live pg_hba.conf it meets, and wherever a stop or a kill finds it, the
# backend's role keeps its database and the cluster's superuser its own. Each test runs on a volume of its own. Needs
# Docker with compose.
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
# The one-shot's commands that name the cluster's pg_hba.conf or a file it writes beside it, and its reloads.
STEPS = r"\$(hba|next|copy)|pg_reload_conf"
# Its commands from the copy of the file it found to the last reload, where a stop or a kill can find a rewrite on disk.
REWRITE = r"^(cp|mv) |pg_reload_conf"


class SubscriptionsDbTest(unittest.TestCase):
    # A failure shows the whole pg_hba.conf it met.
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="subscriptions-db-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        shutil.copytree(DEPLOY / "backend-db", self.project / "backend-db")
        shutil.copytree(DEPLOY / "subscriptions-db", self.project / "subscriptions-db")
        self.name = "subscriptions-db-test-" + secrets.token_hex(4)
        self.superuser_password = secrets.token_hex(16)
        self.backend_password = secrets.token_hex(32)
        self.password = secrets.token_hex(32)
        self.write_env(password="")
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        self.compose("run", "--rm", "-T", "backend-db")
        self.compose("exec", "-T", "db", "psql", "-XAq", "-v", "ON_ERROR_STOP=1", "-U", "windmill_backend", "windmill",
                     "-c", "create table backend_rows (id int primary key)",
                     "-c", "insert into backend_rows select generate_series(1, 3)")

    def write_env(self, password):
        (self.project / ".env").write_text(
            f"POSTGRES_PASSWORD={self.superuser_password}\nBACKEND_DB_PASSWORD={self.backend_password}\n"
            f"SUBSCRIPTIONS_DB_PASSWORD={password}\n"
            "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    def provision(self):
        return self.compose("run", "--rm", "--no-deps", "-T", "subscriptions-db", check=False)

    def add_rule(self, rule):
        rules = self.project / "subscriptions-db/pg_hba.conf"
        rules.write_text(rules.read_text() + rule + "\n")

    # Rules for the ledger that pass every check before the rename and, in force, leave the superuser and the backend's
    # role their way to the ledger's database: only the reload shows them wrong.
    def write_rules_that_do_not_hold(self):
        (self.project / "subscriptions-db/pg_hba.conf").write_text(
            "host    windmill_subscriptions    windmill    10.255.255.255/32    reject\n")

    def hba(self):
        return self.compose("exec", "-T", "db", "cat", HBA).stdout

    # The names in the cluster's data directory.
    def files(self):
        return self.compose("exec", "-T", "db", "ls", "-A", "/var/lib/postgresql/data").stdout.split()

    # Runs the one-shot up to its `step`-th command that matches `pattern`, and there stops it as `docker stop` does,
    # with the image's stop signal, SIGINT, and KILL 3 s later, or kills it. Its way out ignores a stop, so no step is
    # counted there; a test of its own stops it there. Returns whether the run got that far, and its exit code.
    def provision_stopped(self, step, signal, pattern=STEPS):
        pause = self.project / "pause"
        pause.mkdir(exist_ok=True)
        pause.chmod(0o777)
        (pause / "reached").unlink(missing_ok=True)
        (pause / "hook.sh").write_text(
            "set -o functrace\n"
            "steps=0\n"
            f"pattern='{pattern}'\n"
            "trap 'if (( BASHPID == $$ )) && [[ $BASH_COMMAND =~ $pattern && \" ${FUNCNAME[*]:-} \" != *\" finish \"* ]]"
            f" && (( ++steps == {step} )); then : > /pause/reached; while :; do sleep 0.1; done; fi' DEBUG\n")
        container = f"{self.name}-stopped-{step}"
        run = subprocess.Popen(["docker", "compose", "-p", self.name, "run", "--rm", "--no-deps", "-T", "--name", container,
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

    def test_a_stop_at_any_step_of_a_change_that_does_not_hold_leaves_the_rules_in_force_as_they_were(self):
        self.write_env(self.password)
        self.assertEqual(self.provision().returncode, 0)
        installed, files = self.hba(), self.files()
        self.write_rules_that_do_not_hold()

        for step in itertools.count(1):
            reached, code = self.provision_stopped(step, "stop", REWRITE)
            if not reached:
                break
            with self.subTest(step=step):
                self.assertEqual((code, self.hba(), self.files(), self.ledger_to_backend(), self.backend()),
                                 (130, installed, files, (("rejected", "rejected"),) * 2, ("3", "3")))
            self.put_in_force(installed)

        self.assertEqual((code, self.hba(), self.files(), self.ledger_to_backend(), self.backend()),
                         (1, installed, files, (("rejected", "rejected"),) * 2, ("3", "3")))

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

    # Has Postgres read pg_hba.conf from disk again, as a hand reload or a restart would.
    def reload(self):
        self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "postgres", "-c", "select pg_reload_conf()")

    def test_a_kill_at_any_step_of_a_change_that_does_not_hold_leaves_the_next_run_to_put_the_rules_it_found_back(self):
        self.write_env(self.password)
        self.assertEqual(self.provision().returncode, 0)
        installed, files = self.hba(), self.files()
        self.write_rules_that_do_not_hold()

        for step in itertools.count(1):
            reached, code = self.provision_stopped(step, "kill", REWRITE)
            if not reached:
                break
            retry = self.provision()
            self.reload()
            with self.subTest(step=step):
                self.assertEqual((code, retry.returncode, retry.stderr.strip().splitlines()[-1:], self.hba(),
                                  self.files(), self.ledger_to_backend(), self.backend()),
                                 (137, 1, ["FAIL windmill_subscriptions database: the reloaded rules did not hold for the"
                                           " superuser and the backend's role, so pg_hba.conf as this run found it is"
                                           " in force"],
                                  installed, files, (("rejected", "rejected"),) * 2, ("3", "3")))

        self.assertEqual((code, self.hba(), self.files(), self.ledger_to_backend(), self.backend()),
                         (1, installed, files, (("rejected", "rejected"),) * 2, ("3", "3")))

    def test_a_kill_after_the_rename_of_a_first_install_leaves_the_next_run_to_put_the_rules_it_found_back(self):
        self.write_rules_that_do_not_hold()
        self.write_env(self.password)
        before, files = self.hba(), self.files()

        reached, code = self.provision_stopped(1, "kill", "pg_reload_conf")
        renamed = self.hba()
        retry = self.provision()
        self.reload()

        self.assertEqual((reached, code, renamed != before, retry.returncode, retry.stderr.strip().splitlines()[-1:],
                          self.hba(), self.files(), self.backend()),
                         (True, 137, True, 1, ["FAIL windmill_subscriptions database: the reloaded rules did not hold for"
                                               " the superuser and the backend's role, so pg_hba.conf as this run found"
                                               " it is in force"],
                          before, files, ("3", "3")))

    def test_a_second_stop_while_the_rules_it_found_go_back_waits_for_them_to_be_in_force(self):
        self.write_env(self.password)
        self.assertEqual(self.provision().returncode, 0)
        installed, files = self.hba(), self.files()
        self.write_rules_that_do_not_hold()
        pause = self.project / "pause"
        pause.mkdir(exist_ok=True)
        pause.chmod(0o777)
        # Holds each reload after the first, the one of the rules that do not hold, until the test lets it through.
        (pause / "hook.sh").write_text(
            "reloads=0\n"
            "printf() {\n"
            "  if (( BASHPID == $$ )) && [[ $* == *pg_reload_conf* ]] && (( ++reloads > 1 )); then\n"
            "    : > /pause/reached$reloads\n"
            "    until [[ -e /pause/go$reloads ]]; do command sleep 0.1; done\n"
            "  fi\n"
            "  builtin printf \"$@\"\n"
            "}\n")
        container = f"{self.name}-stopped-twice"
        run = subprocess.Popen(["docker", "compose", "-p", self.name, "run", "--rm", "--no-deps", "-T", "--name", container,
                                "-v", f"{pause}:/pause", "-e", "BASH_ENV=/pause/hook.sh", "subscriptions-db"],
                               cwd=self.project, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        def held_at(reload):
            deadline = time.monotonic() + 30
            while not (pause / f"reached{reload}").exists() and run.poll() is None and time.monotonic() < deadline:
                time.sleep(0.05)
            return (pause / f"reached{reload}").exists()

        first = held_at(2)
        subprocess.run(["docker", "kill", "-s", "INT", container], capture_output=True, timeout=30, check=True)
        second = held_at(3)
        subprocess.run(["docker", "kill", "-s", "INT", container], capture_output=True, timeout=30, check=True)
        time.sleep(1)
        for reload in (2, 3):
            (pause / f"go{reload}").touch()
        _, errors = run.communicate(timeout=60)

        self.assertEqual((first, second, run.returncode, errors.strip().splitlines()[-1:], self.hba(), self.files(),
                          self.ledger_to_backend(), self.backend()),
                         (True, True, 130, ["FAIL windmill_subscriptions database: the run ended before the rewritten"
                                            " pg_hba.conf was seen to hold, so pg_hba.conf as this run found it is in"
                                            " force"], installed, files, (("rejected", "rejected"),) * 2, ("3", "3")))

    def test_a_kill_at_any_step_never_puts_on_disk_rules_that_would_turn_the_superuser_away(self):
        self.add_rule("host    all    windmill    all    reject")
        self.write_env(self.password)
        before, files = self.hba(), self.files()

        for step in itertools.count(1):
            reached, code = self.provision_stopped(step, "kill")
            if not reached:
                break
            with self.subTest(step=step):
                self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "postgres", "-c",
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
        return self.reach("windmill_backend", "windmill", self.backend_password, BACKEND_ROWS)

    # How the backend's role and the superuser fare on the ledger's database.
    def ledger_to_backend(self):
        return (self.reach("windmill_backend", "windmill_subscriptions", self.backend_password),
                self.reach("windmill", "windmill_subscriptions", self.superuser_password))

    def test_without_its_password_it_provisions_nothing(self):
        before = self.hba()

        result = self.provision()

        self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1]), (1, "",
            "FAIL windmill_subscriptions database: SUBSCRIPTIONS_DB_PASSWORD is not set"))
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))
        self.assertEqual(self.reach("windmill", "postgres", self.superuser_password,
                                    "select count(*) from pg_roles where rolname = 'windmill_subscriptions'"),
                         ("0", "0"))

    def test_without_the_backend_role_s_password_or_with_another_it_provisions_nothing(self):
        before = self.hba()
        for password in ("", secrets.token_hex(32)):
            with self.subTest(password=bool(password)):
                self.write_env(self.password)
                (self.project / ".env").write_text((self.project / ".env").read_text().replace(
                    "BACKEND_DB_PASSWORD=" + self.backend_password, "BACKEND_DB_PASSWORD=" + password))

                result = self.provision()

                self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1]), (1, "",
                    "FAIL windmill_subscriptions database: " + (
                        "the backend's role does not sign in to its database with BACKEND_DB_PASSWORD, so pg_hba.conf is"
                        " left as it was" if password else "BACKEND_DB_PASSWORD is not set")))
                self.assertEqual(self.hba(), before)
                self.assertEqual(self.backend(), ("3", "3"))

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
            self.reach("windmill_backend", "windmill_subscriptions", self.backend_password),
            self.reach("windmill_subscriptions", "windmill_subscriptions", self.password, "select current_user"),
            self.reach("windmill_subscriptions", "windmill_subscriptions", "not-its-password"),
            self.reach("windmill_subscriptions", "windmill", self.password),
            self.reach("windmill_subscriptions", "postgres", self.password)], [
            ("rejected", "rejected"),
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
        self.compose("exec", "-T", "db", "psql", "-XAq", "-U", "windmill", "postgres", "-c", "select pg_reload_conf()")

    def test_rules_that_would_turn_the_superuser_or_the_backend_away_are_never_put_in_force(self):
        before = self.hba()
        rules = self.project / "subscriptions-db/pg_hba.conf"
        original = rules.read_text()
        self.write_env(self.password)
        for role in ("windmill", "windmill_backend"):
            with self.subTest(role):
                rules.write_text(original + "host    all    " + role + "    all    reject\n")

                result = self.provision()

                self.assertEqual((result.returncode, result.stderr.strip().splitlines()[-1:], self.hba(), self.backend()),
                                 (1, ["FAIL windmill_subscriptions database: the rewritten pg_hba.conf would not admit the"
                                      " superuser and the backend's role to their own databases, so it is left as it was"],
                                  before, ("3", "3")))

    def test_rules_that_could_turn_the_backend_away_by_keyword_pattern_group_kind_or_address_are_never_put_in_force(self):
        self.write_env(self.password)
        before = self.hba()
        rules = self.project / "subscriptions-db/pg_hba.conf"
        original = rules.read_text()
        for rule in ("local   sameuser    windmill                reject",
                     "host    samerole    windmill       all      reject",
                     "host    all         /^windmill$    all      reject",
                     "host    all         +windmill      all      reject",
                     "hostnossl all       windmill       all      reject",
                     "host    all         windmill       samenet  reject",
                     "host    postgres    windmill    0.0.0.0/0   reject",
                     "local   samerole    windmill_backend        reject",
                     "host    all         /_backend$     all      reject",
                     "host    windmill    windmill_backend 0.0.0.0/0 reject"):
            with self.subTest(rule):
                rules.write_text(rule + "\n" + original)

                result = self.provision()

                self.assertEqual((result.returncode, result.stderr.strip().splitlines()[-1:], self.hba(), self.backend()),
                                 (1, ["FAIL windmill_subscriptions database: the rewritten pg_hba.conf would not admit"
                                      " the superuser and the backend's role to their own databases, so it is left as"
                                      " it was"], before, ("3", "3")))
                self.put_in_force(before)

    def test_rules_that_do_not_hold_once_reloaded_are_taken_back(self):
        self.write_rules_that_do_not_hold()
        before = self.hba()
        self.write_env(self.password)

        result = self.provision()

        self.assertEqual(result.returncode, 1)
        self.assertIn("FAIL windmill_subscriptions database: the reloaded rules did not hold for the superuser and the"
                      " backend's role, so pg_hba.conf as this run found it is in force", result.stderr.splitlines())
        self.assertEqual(self.hba(), before)
        self.assertEqual(self.backend(), ("3", "3"))

if __name__ == "__main__":
    unittest.main()
