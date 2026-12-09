#!/usr/bin/env python3
# The analytics service's reader of the backend's database, windmill_analytics_reader, as the analytics-db one-shot
# provisions it (deploy/analytics-db/reader.pg_hba.conf and reader.sql, run by deploy/subscriptions-db/provision.sh), on
# the production compose's Postgres 16 and a database db/schema.sql builds as migrate does: the reader calls every
# function for exact counts and reaches no table, sequence, temporary table or other database; a migration that drops
# or renames a column a function reads still applies and fails that function and the provisioning until the column is
# back. Each test runs on a volume of its own. Needs Docker with compose.
from datetime import datetime
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import unittest


DEPLOY = Path(__file__).resolve().parents[2] / "deploy"
SCHEMA = Path(__file__).resolve().parents[2] / "db/schema.sql"
HBA = "/var/lib/postgresql/data/pg_hba.conf"


class AnalyticsReaderTest(unittest.TestCase):
    # A failure shows the whole pg_hba.conf or catalog it met.
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="analytics-reader-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        for folder in ("subscriptions-db", "ai-db", "analytics-db"):
            shutil.copytree(DEPLOY / folder, self.project / folder)
        self.name = "backend-reader-test-" + secrets.token_hex(4)
        self.passwords = {"POSTGRES_PASSWORD": secrets.token_hex(16), "SUBSCRIPTIONS_DB_PASSWORD": secrets.token_hex(32),
                          "AI_DB_PASSWORD": secrets.token_hex(32), "ANALYTICS_DB_PASSWORD": secrets.token_hex(32),
                          "ANALYTICS_READER_DB_PASSWORD": secrets.token_hex(32)}
        self.write_env(self.passwords)
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        migrated = self.migrate()
        self.assertEqual(migrated.returncode, 0, migrated.stderr)

    def write_env(self, passwords):
        (self.project / ".env").write_text("".join(f"{key}={value}\n" for key, value in passwords.items()) +
                                           "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    def password(self, role):
        return {"windmill": self.passwords["POSTGRES_PASSWORD"], "windmill_analytics": self.passwords["ANALYTICS_DB_PASSWORD"],
                "windmill_analytics_reader": self.passwords["ANALYTICS_READER_DB_PASSWORD"]}[role]

    # psql as `role` with its own password, from another container as a service connects, reading `script`.
    def psql(self, role, database, script, *options):
        return subprocess.run(
            ["docker", "run", "--rm", "-i", "--network", self.name + "_default", "-e", "PGPASSWORD", "postgres:16",
             "psql", "-XAtqw", *options, f"host=db user={role} dbname={database}", "-f", "-"],
            input=script, env={**os.environ, "PGPASSWORD": self.password(role)}, capture_output=True, text=True,
            timeout=120)

    # db/schema.sql applied as migrate applies it, with `migration` after it.
    def migrate(self, migration=""):
        return self.psql("windmill", "windmill", SCHEMA.read_text() + migration, "-v", "ON_ERROR_STOP=1")

    # What the backend's role reads over the db container's socket.
    def backend(self, script):
        return self.compose("exec", "-T", "db", "psql", "-XAtq", "-v", "ON_ERROR_STOP=1", "-U", "windmill", "windmill",
                            "-c", script).stdout

    # Each one-shot alone, as the deploy runs it once the one before it has exited.
    def provision(self, one_shot):
        return self.compose("run", "--rm", "--no-deps", "-T", one_shot, check=False)

    def hba(self):
        return self.compose("exec", "-T", "db", "cat", HBA).stdout

    # What `role` gets on `database` with its own password, over the network and over the db container's socket: the
    # query's answer, or how it was turned away.
    def reach(self, role, database, query="select 1"):
        def outcome(result):
            if result.returncode == 0:
                return result.stdout.strip()
            if "pg_hba.conf rejects connection" in result.stderr:
                return "rejected"
            return "failed: " + result.stderr.strip().splitlines()[-1]
        network = self.psql(role, database, query)
        socket = self.compose("exec", "-T", "-e", "PGPASSWORD", "db", "psql", "-XAtqw", "-U", role, database, "-c",
                              query, check=False, environment={"PGPASSWORD": self.password(role)})
        return outcome(network), outcome(socket)

    def test_the_reader_calls_every_function_for_counts_and_reaches_no_table_temporary_table_or_other_database(self):
        ms = lambda moment: int(datetime.fromisoformat(moment + "+00:00").timestamp() * 1000)
        account = lambda n: f"'00000000-0000-0000-0000-00000000000{n}'"
        one_shots = ("subscriptions-db", "ai-db", "analytics-db")
        first = [self.provision(one_shot) for one_shot in one_shots]
        written = self.hba()
        again = [self.provision(one_shot) for one_shot in reversed(one_shots)]
        migrated = self.migrate()
        self.backend(f"""
            insert into users (id, email, created_at) values
              ({account(1)}, 'one@example.invalid', '2026-12-01T10:00:00Z'),
              ({account(2)}, 'two@example.invalid', '2026-12-02T10:00:00Z'),
              ({account(3)}, 'three@example.invalid', '2026-12-03T00:00:00Z'),
              ({account(4)}, 'four@example.invalid', '2026-11-30T23:59:59.999Z');
            insert into events (id, ts, user_id, name) values
              (1, '2026-12-01T01:00:00Z', {account(1)}, 'session_started'),
              (2, '2026-12-01T02:00:00Z', {account(1)}, 'session_started'),
              (3, '2026-12-01T03:00:00Z', {account(2)}, 'workout_finished'),
              (4, '2026-12-01T04:00:00Z', null, 'session_started'),
              (5, '2026-12-01T05:00:00Z', {account(3)}, 'page_viewed'),
              (6, '2026-12-02T00:00:00Z', {account(4)}, 'session_started');
            insert into account_entitlements (account_id, production_access_until, entitlement, seq) values
              ({account(1)}, {ms("2026-12-10T00:00:00")}, '{{}}', 1),
              ({account(2)}, {ms("2026-12-05T00:00:00")}, '{{}}', 2),
              ({account(3)}, null, '{{}}', 3),
              ({account(4)}, {ms("2026-12-04T00:00:00")}, '{{}}', 4);
            insert into period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, refunded_at_ms,
                                       statement_epoch, statement_seq) values
              ({account(5)}, {account(1)}, {ms("2026-12-01T00:00:00")}, {ms("2026-12-31T00:00:00")}, 1, null, 'e', 1),
              ({account(6)}, {account(2)}, {ms("2026-12-02T12:00:00")}, {ms("2027-01-02T12:00:00")}, 2,
               {ms("2026-12-03T00:00:00")}, 'e', 2),
              ({account(7)}, {account(3)}, {ms("2026-12-03T00:00:00")}, {ms("2027-01-03T00:00:00")}, 3,
               {ms("2026-12-02T00:00:00")}, 'e', 3),
              ({account(8)}, {account(4)}, {ms("2026-11-30T23:59:59.999")}, {ms("2026-12-30T00:00:00")}, 4,
               {ms("2026-11-30T00:00:00")}, 'e', 4);
        """)
        counts = self.psql("windmill_analytics_reader", "windmill", """
            select analytics_reader.accounts_created('2026-12-01T00:00:00Z', '2026-12-03T00:00:00Z');
            select analytics_reader.accounts_active('2026-12-01T00:00:00Z', '2026-12-02T00:00:00Z',
                                                    array['session_started', 'workout_finished']);
            select analytics_reader.events_cursor('2026-12-01T04:30:00Z');
            select analytics_reader.events_cursor('2026-11-01T00:00:00Z');
            select analytics_reader.events_counted(1, 4, 'session_started');
            select analytics_reader.events_counted(0, 6, 'session_started');
            select analytics_reader.one_paying('2026-12-05T00:00:00Z');
            select analytics_reader.one_paying('2026-12-04T23:59:59.999Z');
            select analytics_reader.one_periods_started('2026-12-01T00:00:00Z', '2026-12-03T00:00:00Z');
            select analytics_reader.one_periods_refunded('2026-12-01T00:00:00Z', '2026-12-03T00:00:00Z');
        """, "-v", "ON_ERROR_STOP=1")
        relations = self.backend("""
            select format('%I.%I', namespace.nspname, class.relname)
            from pg_class class join pg_namespace namespace on namespace.oid = class.relnamespace
            where class.relkind in ('r', 'p', 'v', 'm', 'f', 'S')
              and namespace.nspname <> 'information_schema' and namespace.nspname !~ '^pg_'
            order by 1
        """).split()
        probes = {"temporary": "create temporary table probe ()", "public": "create table public.probe ()",
                  "analytics_reader": "create function analytics_reader.probe() returns int language sql as 'select 1'",
                  "definer": "set role windmill_analytics_definer",
                  **{relation: f"select from {relation} limit 1" for relation in relations}}
        refusals = self.psql("windmill_analytics_reader", "windmill",
                             "".join(f"{statement};\n\\echo {label} :SQLSTATE\n" for label, statement in probes.items()))
        catalog = self.backend("""
            select 'role', rolname, rolcanlogin, rolsuper, rolinherit, rolcreaterole, rolcreatedb, rolreplication,
                   rolbypassrls, rolconnlimit, rolconfig
            from pg_roles where rolname in ('windmill_analytics_definer', 'windmill_analytics_reader') order by rolname;
            select 'member', roleid::regrole, member::regrole from pg_auth_members
            where roleid::regrole::text in ('windmill_analytics_definer', 'windmill_analytics_reader')
               or member::regrole::text in ('windmill_analytics_definer', 'windmill_analytics_reader');
            select 'database', datacl from pg_database where datname = 'windmill';
            select 'schema', nspname, nspowner::regrole, nspacl from pg_namespace where nspname = 'analytics_reader';
            select 'function', proc.oid::regprocedure, proowner::regrole, prosecdef, provolatile, lanname, proconfig,
                   proacl, prorettype::regtype
            from pg_proc proc join pg_language language on language.oid = proc.prolang
            where pronamespace = 'analytics_reader'::regnamespace order by proc.oid::regprocedure::text;
            select 'relation', class.oid::regclass, grant_.grantee::regrole, grant_.privilege_type
            from pg_class class join pg_namespace namespace on namespace.oid = class.relnamespace,
                 aclexplode(class.relacl) grant_
            where namespace.nspname <> 'information_schema' and namespace.nspname !~ '^pg_'
              and grant_.grantee <> class.relowner;
            select 'column', attrelid::regclass, attname, grant_.grantee::regrole, grant_.privilege_type
            from pg_attribute attribute join pg_class class on class.oid = attribute.attrelid
                 join pg_namespace namespace on namespace.oid = class.relnamespace, aclexplode(attacl) grant_
            where namespace.nspname <> 'information_schema' and namespace.nspname !~ '^pg_'
            order by attrelid::regclass::text, attname;
            select 'default', defaclrole::regrole, defaclacl from pg_default_acl;
        """)

        passed = {"subscriptions-db": "PASS windmill_subscriptions database: provisioned, refused to the backend role "
                                      "(rules {})\n",
                  "ai-db": "PASS windmill_ai database: provisioned, refused to the backend role (rules {})\n",
                  "analytics-db": "PASS windmill_analytics database: provisioned, refused to the backend role (rules {})\n"
                                  "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill "
                                  "alone (rules {})\n"}
        self.assertEqual([(result.returncode, result.stdout) for result in first + again + [migrated]], [
            *[(0, passed[one_shot].format("installed", "installed")) for one_shot in one_shots],
            *[(0, passed[one_shot].format("unchanged", "unchanged")) for one_shot in reversed(one_shots)], (0, "")])
        self.assertEqual(self.hba(), written)
        reader_block = ("# BEGIN windmill_analytics_reader: written by analytics-db on every deploy\n" +
                        (DEPLOY / "analytics-db/reader.pg_hba.conf").read_text() + "# END windmill_analytics_reader\n")
        self.assertIn("# END windmill_analytics\n" + reader_block + "# BEGIN windmill_subscriptions: ", written)
        self.assertEqual((counts.returncode, counts.stdout, counts.stderr), (0, "2\n2\n4\n0\n2\n4\n1\n2\n2\n1\n", ""))
        self.assertEqual((refusals.returncode, dict(line.rsplit(" ", 1) for line in refusals.stdout.splitlines())),
                         (0, {label: "42501" for label in probes}))
        self.assertLessEqual({"public.users", "public.events", "public.events_id_seq", "public.account_entitlements",
                              "public.period_grants"}, set(relations))
        executes = "{windmill_analytics_definer=X/windmill_analytics_definer,windmill_analytics_reader=X/windmill_analytics_definer}"
        functions = ("accounts_active(timestamp with time zone,timestamp with time zone,text[])",
                     "accounts_created(timestamp with time zone,timestamp with time zone)",
                     "events_counted(bigint,bigint,text)", "events_cursor(timestamp with time zone)",
                     "one_paying(timestamp with time zone)",
                     "one_periods_refunded(timestamp with time zone,timestamp with time zone)",
                     "one_periods_started(timestamp with time zone,timestamp with time zone)")
        columns = (("account_entitlements", "production_access_until"), ("events", "id"), ("events", "name"),
                   ("events", "ts"), ("events", "user_id"), ("period_grants", "period_start_ms"),
                   ("period_grants", "refunded_at_ms"), ("users", "created_at"))
        self.assertEqual(catalog.splitlines(), [
            "role|windmill_analytics_definer|f|f|t|f|f|f|f|-1|",
            "role|windmill_analytics_reader|t|f|t|f|f|f|f|2|{statement_timeout=5s}",
            "database|{=c/windmill,windmill=CTc/windmill,windmill_analytics_reader=c/windmill}",
            "schema|analytics_reader|windmill_analytics_definer|{windmill_analytics_definer=UC/windmill_analytics_definer,"
            "windmill_analytics_reader=U/windmill_analytics_definer}",
            *[f'function|analytics_reader.{function}|windmill_analytics_definer|t|s|plpgsql|'
              f'{{"search_path=pg_catalog, pg_temp"}}|{executes}|bigint' for function in functions],
            *[f"column|{table}|{column}|windmill_analytics_definer|SELECT" for table, column in columns]])
        self.assertEqual([
            self.reach("windmill_analytics_reader", "windmill", "select current_user"),
            self.reach("windmill_analytics_reader", "windmill_analytics"),
            self.reach("windmill_analytics_reader", "windmill_ai"),
            self.reach("windmill_analytics_reader", "windmill_subscriptions"),
            self.reach("windmill_analytics_reader", "postgres"),
            self.reach("windmill_analytics", "windmill_analytics", "select current_user"),
            self.reach("windmill", "windmill", "create temporary table probe as select count(*) from users; "
                                               "select * from probe"),
        ], [("windmill_analytics_reader", "rejected"), *[("rejected", "rejected")] * 4,
            ("windmill_analytics", "windmill_analytics"), ("4", "4")])

    def test_a_migration_dropping_or_renaming_a_column_a_function_reads_applies_and_fails_that_function_and_the_provisioning(self):
        calls = {"accounts_created": "analytics_reader.accounts_created(now() - interval '1 day', now())",
                 "accounts_active": "analytics_reader.accounts_active(now() - interval '1 day', now(), array['a'])",
                 "events_cursor": "analytics_reader.events_cursor(now())",
                 "events_counted": "analytics_reader.events_counted(0, 10, 'a')",
                 "one_paying": "analytics_reader.one_paying(now())",
                 "one_periods_started": "analytics_reader.one_periods_started(now() - interval '1 day', now())",
                 "one_periods_refunded": "analytics_reader.one_periods_refunded(now() - interval '1 day', now())"}
        reads = {("users", "created_at"): ["accounts_created"], ("events", "id"): ["events_cursor", "events_counted"],
                 ("events", "ts"): ["accounts_active", "events_cursor"],
                 ("events", "name"): ["accounts_active", "events_counted"], ("events", "user_id"): ["accounts_active"],
                 ("account_entitlements", "production_access_until"): ["one_paying"],
                 ("period_grants", "period_start_ms"): ["one_periods_started"],
                 ("period_grants", "refunded_at_ms"): ["one_periods_refunded"]}
        call_all = "".join(f"select {call};\n\\echo {name} :SQLSTATE\n" for name, call in calls.items())
        answers = lambda result: dict(line.rsplit(" ", 1) for line in result.stdout.splitlines() if " " in line)
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        self.assertEqual(provisioned, [0, 0, 0])
        self.assertEqual(answers(self.psql("windmill_analytics_reader", "windmill", call_all)),
                         {name: "00000" for name in calls})
        for (table, column), readers in reads.items():
            with self.subTest(column=f"{table}.{column}"):
                # Dropped by a migration, in a transaction that ends unwritten, so the next column meets the database
                # whole: the migration applies, and each function that reads the column fails as the reader.
                dropped = self.psql("windmill", "windmill", "begin;\n" + SCHEMA.read_text() +
                                    f"alter table public.{table} drop column {column};\n\\echo dropped :SQLSTATE\n"
                                    "set local role windmill_analytics_reader;\n" +
                                    "".join(f"savepoint call;\nselect {calls[name]};\n\\echo {name} :SQLSTATE\n"
                                            "rollback to savepoint call;\n" for name in calls) + "rollback;\n")
                renamed = self.migrate(f"alter table public.{table} rename column {column} to {column}_renamed;\n")
                failing = answers(self.psql("windmill_analytics_reader", "windmill", call_all))
                refused = self.provision("analytics-db")
                self.backend(f"alter table public.{table} rename column {column}_renamed to {column}")
                restored = self.provision("analytics-db")
                working = answers(self.psql("windmill_analytics_reader", "windmill", call_all))

                broken = {name: "42703" if name in readers else "00000" for name in calls}
                self.assertEqual((dropped.returncode, answers(dropped)), (0, {"dropped": "00000", **broken}))
                self.assertEqual((renamed.returncode, failing), (0, broken))
                self.assertEqual((refused.returncode, refused.stdout, refused.stderr.strip().splitlines()[-1]), (
                    1, "PASS windmill_analytics database: provisioned, refused to the backend role (rules unchanged)\n",
                    "FAIL windmill_analytics_reader role: reader.sql could not be applied"))
                self.assertEqual((restored.returncode, restored.stdout, working), (0,
                    "PASS windmill_analytics database: provisioned, refused to the backend role (rules unchanged)\n"
                    "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill alone (rules "
                    "unchanged)\n", {name: "00000" for name in calls}))

    def test_without_its_password_nothing_of_the_reader_is_made_and_with_it_only_its_block_joins_pg_hba_conf(self):
        one_shots = ("subscriptions-db", "ai-db", "analytics-db")
        self.write_env({**self.passwords, "ANALYTICS_READER_DB_PASSWORD": ""})
        dark = [self.provision(one_shot) for one_shot in one_shots]
        before = self.hba()
        made = self.backend("""
            select (select count(*) from pg_roles
                    where rolname in ('windmill_analytics_definer', 'windmill_analytics_reader')),
                   (select count(*) from pg_namespace where nspname = 'analytics_reader'),
                   (select datacl from pg_database where datname = 'windmill')
        """)
        self.write_env(self.passwords)
        lit = self.provision("analytics-db")
        after = self.hba()
        again = [self.provision(one_shot) for one_shot in one_shots]

        unchanged = {"subscriptions-db": "PASS windmill_subscriptions database: provisioned, refused to the backend role "
                                         "(rules unchanged)\n",
                     "ai-db": "PASS windmill_ai database: provisioned, refused to the backend role (rules unchanged)\n",
                     "analytics-db": "PASS windmill_analytics database: provisioned, refused to the backend role "
                                     "(rules unchanged)\nPASS windmill_analytics_reader role: provisioned, admitted to the "
                                     "database windmill alone (rules unchanged)\n"}
        self.assertEqual([(result.returncode, result.stdout) for result in dark], [
            (0, "PASS windmill_subscriptions database: provisioned, refused to the backend role (rules installed)\n"),
            (0, "PASS windmill_ai database: provisioned, refused to the backend role (rules installed)\n"),
            (0, "PASS windmill_analytics database: provisioned, refused to the backend role (rules installed)\n")])
        self.assertEqual(made, "0|0|\n")
        self.assertNotIn("windmill_analytics_reader", before)
        self.assertEqual((lit.returncode, lit.stdout), (0, "PASS windmill_analytics database: provisioned, refused to the "
                         "backend role (rules unchanged)\nPASS windmill_analytics_reader role: provisioned, admitted to "
                         "the database windmill alone (rules installed)\n"))
        reader_block = ("# BEGIN windmill_analytics_reader: written by analytics-db on every deploy\n" +
                        (DEPLOY / "analytics-db/reader.pg_hba.conf").read_text() + "# END windmill_analytics_reader\n")
        self.assertEqual(after, before.replace("# BEGIN windmill_subscriptions: ",
                                               reader_block + "# BEGIN windmill_subscriptions: ", 1))
        self.assertEqual([(result.returncode, result.stdout) for result in again],
                         [(0, unchanged[one_shot]) for one_shot in one_shots])
        self.assertEqual(self.hba(), after)

    def test_a_windmill_analytics_block_with_no_end_is_never_closed_by_the_readers_end(self):
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i", "/^# END windmill_analytics$/d", HBA)
        broken = self.hba()
        result = self.provision("analytics-db")

        self.assertEqual(provisioned, [0, 0, 0])
        self.assertIn("# BEGIN windmill_analytics_reader: ", broken)
        self.assertEqual((result.returncode, result.stdout, result.stderr.strip().splitlines()[-1]), (1, "",
            "FAIL windmill_analytics database: pg_hba.conf holds a windmill_analytics block with no end, so it is left as "
            "it was"))
        self.assertEqual(self.hba(), broken)

    def test_a_table_every_role_reads_fails_the_provisioning_of_the_reader(self):
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        self.backend("grant select on public.users to public")
        opened = self.provision("analytics-db")
        self.backend("revoke select on public.users from public")
        closed = self.provision("analytics-db")

        self.assertEqual(provisioned, [0, 0, 0])
        self.assertEqual((opened.returncode, opened.stderr.strip().splitlines()[-1]), (1,
            "FAIL windmill_analytics_reader role: the role windmill_analytics_reader reads a table or makes a temporary "
            "table in the database windmill"))
        self.assertEqual((closed.returncode, closed.stdout), (0,
            "PASS windmill_analytics database: provisioned, refused to the backend role (rules unchanged)\n"
            "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill alone (rules unchanged)\n"))


if __name__ == "__main__":
    unittest.main()
