#!/usr/bin/env python3
# The analytics service's reader of the backend's database, windmill_analytics_reader, as the analytics-db one-shot
# provisions it (deploy/analytics-db/reader.pg_hba.conf and reader.sql, run by deploy/subscriptions-db/provision.sh), on
# the production compose's Postgres 16 and a database the accounts service's migrations build: the reader calls every
# function for exact counts by the owner's day and reaches nothing else; a migration that drops or renames a column a
# function reads still applies and fails that function and the provisioning until the column is back; an empty secret
# keeps the reader from signing in; and each failure of the reader's step exits 3 with its own line. Each test runs on a
# volume of its own. Needs Docker with compose.
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import time
import unittest


DEPLOY = Path(__file__).resolve().parents[1]
MIGRATIONS = Path(__file__).resolve().parents[2] / "services/accounts/migrations"
HBA = "/var/lib/postgresql/data/pg_hba.conf"
LEDGER_PASSED = "PASS windmill_analytics database: provisioned, refused to the backend role (rules unchanged)\n"


class AnalyticsReaderTest(unittest.TestCase):
    # A failure shows the whole pg_hba.conf or catalog it met.
    maxDiff = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="analytics-reader-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        for folder in ("subscriptions-db", "ai-db", "analytics-db"):
            shutil.copytree(DEPLOY / folder, self.project / folder)
        self.name = "backend-reader-test-" + secrets.token_hex(4)
        self.settings = {"POSTGRES_PASSWORD": secrets.token_hex(16), "SUBSCRIPTIONS_DB_PASSWORD": secrets.token_hex(32),
                         "AI_DB_PASSWORD": secrets.token_hex(32), "ANALYTICS_DB_PASSWORD": secrets.token_hex(32),
                         "ANALYTICS_READER_DB_PASSWORD": secrets.token_hex(32), "ANALYTICS_TIME_ZONE": "America/New_York"}
        self.write_env(self.settings)
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        migrated = self.migrate()
        self.assertEqual(migrated.returncode, 0, migrated.stderr)

    def write_env(self, settings):
        (self.project / ".env").write_text("".join(f"{key}={value}\n" for key, value in settings.items()) +
                                           "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True, environment=None):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              env={**os.environ, **(environment or {})}, capture_output=True, text=True,
                              timeout=180, check=check)

    def password(self, role):
        return {"windmill": self.settings["POSTGRES_PASSWORD"], "windmill_analytics": self.settings["ANALYTICS_DB_PASSWORD"],
                "windmill_analytics_reader": self.settings["ANALYTICS_READER_DB_PASSWORD"]}[role]

    # The psql command line of `role` with its own password, from another container as a service connects.
    def psql_command(self, role, database, *options):
        return ["docker", "run", "--rm", "-i", "--network", self.name + "_default", "-e", "PGPASSWORD", "postgres:16",
                "psql", "-XAtqw", *options, f"host=db user={role} dbname={database}", "-f", "-"]

    def psql(self, role, database, script, *options):
        return subprocess.run(self.psql_command(role, database, *options), input=script,
                              env={**os.environ, "PGPASSWORD": self.password(role)}, capture_output=True, text=True,
                              timeout=120)

    # The accounts service's migrations in their order.
    def migrate(self):
        migrations = "\n".join(path.read_text() for path in sorted(MIGRATIONS.glob("*.sql")))
        return self.psql("windmill", "windmill", migrations, "-v", "ON_ERROR_STOP=1")

    # What the backend's role reads over the db container's socket.
    def backend(self, script):
        return self.compose("exec", "-T", "db", "psql", "-XAtq", "-v", "ON_ERROR_STOP=1", "-U", "windmill", "windmill",
                            "-c", script).stdout

    # Each one-shot alone, as the deploy runs it once the one before it has exited; with `hook`, bash reads it first.
    def provision(self, one_shot, hook=None):
        if hook is None:
            return self.compose("run", "--rm", "--no-deps", "-T", one_shot, check=False)
        (self.project / "hook").mkdir(exist_ok=True)
        (self.project / "hook/hook.sh").write_text(hook)
        return self.compose("run", "--rm", "--no-deps", "-T", "-v", f"{self.project / 'hook'}:/hook:ro",
                            "-e", "BASH_ENV=/hook/hook.sh", one_shot, check=False)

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

    # The catalog rows a run would rewrite were it to change a privilege, each with the transaction that last wrote it.
    def written(self):
        return self.backend("""
            select 'class', class.oid::regclass, class.xmin
            from pg_class class join pg_namespace namespace on namespace.oid = class.relnamespace
            where namespace.nspname !~ '^pg_' and namespace.nspname <> 'information_schema' order by 2::text;
            select 'column', attrelid::regclass, attname, xmin from pg_attribute where attacl is not null order by 2::text, 3;
            select 'database', xmin from pg_database where datname = 'windmill';
            select 'schema', xmin from pg_namespace where nspname = 'analytics_reader';
            select 'catalog function', oid::regprocedure, xmin from pg_proc
            where pronamespace = 'pg_catalog'::regnamespace and proacl is not null order by 2::text;
        """)

    def test_the_reader_counts_by_the_owners_day_and_reaches_no_table_lock_large_object_or_other_database(self):
        one_shots = ("subscriptions-db", "ai-db", "analytics-db")
        first = [self.provision(one_shot) for one_shot in one_shots]
        written = self.hba()
        before = self.written()
        again = [self.provision(one_shot) for one_shot in reversed(one_shots)]
        after = self.written()
        account = lambda n: f"'00000000-0000-0000-0000-00000000000{n}'"
        ms = lambda moment: f"(extract(epoch from timestamptz '{moment}') * 1000)::bigint"
        # In America/New_York, 2026-12-01 runs from 05:00 UTC to 05:00 UTC the next day, and 2026-03-09 from 04:00 UTC,
        # the night clocks went forward.
        self.backend(f"""
            insert into users (id, email, created_at) values
              ({account(1)}, 'one@example.invalid', '2026-12-01T04:59:59.999Z'),
              ({account(2)}, 'two@example.invalid', '2026-12-01T05:00:00Z'),
              ({account(3)}, 'three@example.invalid', '2026-12-02T04:59:59Z'),
              ({account(4)}, 'four@example.invalid', '2026-12-02T05:00:00Z'),
              ({account(5)}, 'five@example.invalid', '2026-03-09T04:30:00Z');
            insert into events (id, ts, user_id, name) values
              (1, '2026-12-01T05:00:00Z', {account(1)}, 'session_started'),
              (2, '2026-12-01T06:00:00Z', {account(1)}, 'session_started'),
              (3, '2026-12-01T07:00:00Z', {account(2)}, 'workout_finished'),
              (4, '2026-12-01T08:00:00Z', null, 'session_started'),
              (5, '2026-12-01T09:00:00Z', {account(3)}, 'page_viewed'),
              (6, '2026-12-02T04:59:59Z', {account(4)}, 'session_started'),
              (7, '2026-12-02T05:00:00Z', {account(3)}, 'session_started');
            insert into events (id, ts, user_id, name, server_key) values
              (8, '2026-12-01T06:30:00Z', {account(1)}, 'subscription_started', 'subscription:1');
            insert into account_entitlements (account_id, production_access_until, entitlement, seq) values
              ({account(1)}, (extract(epoch from now() + interval '1 day') * 1000)::bigint, '{{}}', 1),
              ({account(2)}, (extract(epoch from now() + interval '1 hour') * 1000)::bigint, '{{}}', 2),
              ({account(3)}, null, '{{}}', 3),
              ({account(4)}, (extract(epoch from now() - interval '1 second') * 1000)::bigint, '{{}}', 4);
            insert into period_grants (period_id, account_id, period_start_ms, period_end_ms, recorded_seq, refunded_at_ms,
                                       statement_epoch, statement_seq) values
              ({account(6)}, {account(1)}, {ms("2026-12-01T05:00:00Z")}, {ms("2026-12-31T05:00:00Z")}, 1, null, 'e', 1),
              ({account(7)}, {account(2)}, {ms("2026-12-02T04:00:00Z")}, {ms("2027-01-02T04:00:00Z")}, 2,
               {ms("2026-12-01T04:59:59.999Z")}, 'e', 2),
              ({account(8)}, {account(3)}, {ms("2026-12-01T04:59:59.999Z")}, {ms("2026-12-31T04:59:59.999Z")}, 3,
               {ms("2026-12-01T05:00:00Z")}, 'e', 3),
              ({account(9)}, {account(4)}, {ms("2026-12-02T05:00:00Z")}, {ms("2027-01-02T05:00:00Z")}, 4,
               {ms("2026-12-02T04:00:00Z")}, 'e', 4);
            insert into feedback (ts, message, context) values
              ('2026-12-01T04:59:59.999Z', 'A test of a report', 'roadmap-report'),
              ('2026-12-01T05:00:00Z', 'A test of a report', 'roadmap-report'),
              ('2026-12-01T06:00:00Z', 'A test of a report', 'roadmap-report'),
              ('2026-12-01T07:00:00Z', 'A test of an answer', 'coach-answer'),
              ('2026-12-01T08:00:00Z', 'A test message', null),
              ('2026-12-01T09:00:00Z', 'A test message', '/t/t_0000000000000001'),
              ('2026-12-02T05:00:00Z', 'A test of an answer', 'coach-answer');
        """)
        counts = self.psql("windmill_analytics_reader", "windmill", """
            select analytics_reader.accounts_created('2026-11-30'), analytics_reader.accounts_created('2026-12-01'),
                   analytics_reader.accounts_created('2026-03-08'), analytics_reader.accounts_created('2026-03-09');
            select analytics_reader.accounts_active('2026-12-01', array['session_started', 'workout_finished']),
                   analytics_reader.accounts_active('2026-12-02', array['session_started']);
            select analytics_reader.events_cursor('2026-12-01T07:00:59.999Z'),
                   analytics_reader.events_cursor('2026-12-01T07:01:00Z'),
                   analytics_reader.events_cursor('2026-11-01T00:00:00Z'),
                   analytics_reader.events_cursor('infinity');
            select * from analytics_reader.events_counted(0, 8, array['session_started', 'workout_finished', 'birth'])
            order by name;
            select * from analytics_reader.events_counted(1, 4, array['session_started']);
            select analytics_reader.one_paying();
            select analytics_reader.one_periods_started('2026-12-01'), analytics_reader.one_periods_refunded('2026-12-01');
            select * from analytics_reader.feedback_kept('2026-12-01') order by label;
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
                  "pg_advisory_lock": "select pg_advisory_lock(1)",
                  "pg_advisory_xact_lock_shared": "select pg_advisory_xact_lock_shared(1, 2)",
                  "pg_try_advisory_lock": "select pg_try_advisory_lock(1)",
                  "pg_advisory_unlock_all": "select pg_advisory_unlock_all()",
                  "lo_create": "select lo_create(0)", "lo_creat": "select lo_creat(-1)",
                  "lo_from_bytea": "select lo_from_bytea(0, 'x')", "lo_put": "select lo_put(1, 0, 'x')",
                  "lowrite": "select lowrite(0, 'x')", "lo_import": "select lo_import('/etc/hostname')",
                  "lo_import_oid": "select lo_import('/etc/hostname', 1)", "lo_open": "select lo_open(1, 131072)",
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
            select 'catalog functions', count(*),
                   count(*) filter (where has_function_privilege('windmill_analytics_reader', oid, 'EXECUTE'))
            from pg_proc where pronamespace = 'pg_catalog'::regnamespace
              and (proname like 'pg\\_advisory\\_%' or proname like 'pg\\_try\\_advisory\\_%'
                   or proname in ('lo_create', 'lo_creat', 'lo_from_bytea', 'lo_put', 'lowrite', 'lo_import', 'lo_open'));
        """)

        passed = {"subscriptions-db": "PASS windmill_subscriptions database: provisioned, refused to the backend role "
                                      "(rules {})\n",
                  "ai-db": "PASS windmill_ai database: provisioned, refused to the backend role (rules {})\n",
                  "analytics-db": "PASS windmill_analytics database: provisioned, refused to the backend role (rules {})\n"
                                  "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill "
                                  "alone (rules {})\n"}
        self.assertEqual([(result.returncode, result.stdout) for result in first + again], [
            *[(0, passed[one_shot].format("installed", "installed")) for one_shot in one_shots],
            *[(0, passed[one_shot].format("unchanged", "unchanged")) for one_shot in reversed(one_shots)]])
        self.assertEqual(self.hba(), written)
        self.assertEqual(after, before)
        reader_block = ("# BEGIN windmill_analytics_reader: written by analytics-db on every deploy\n" +
                        (DEPLOY / "analytics-db/reader.pg_hba.conf").read_text() + "# END windmill_analytics_reader\n")
        self.assertIn("# END windmill_analytics\n" + reader_block + "# BEGIN windmill_subscriptions: ", written)
        self.assertEqual((counts.returncode, counts.stdout, counts.stderr), (0, "1|2|0|1\n3|1\n2|3|0|7\n"
                         "session_started|5\nworkout_finished|1\nsession_started|2\n2\n2|2\n"
                         "coach-answer|1\nother|2\nroadmap-report|2\n", ""))
        self.assertEqual((refusals.returncode, dict(line.rsplit(" ", 1) for line in refusals.stdout.splitlines())),
                         (0, {label: "42501" for label in probes}))
        self.assertLessEqual({"public.users", "public.events", "public.events_id_seq", "public.account_entitlements",
                              "public.period_grants", "public.feedback"}, set(relations))
        executes = "{windmill_analytics_definer=X/windmill_analytics_definer,windmill_analytics_reader=X/windmill_analytics_definer}"
        functions = (("accounts_active(date,text[])", "bigint"), ("accounts_created(date)", "bigint"),
                     ("events_counted(bigint,bigint,text[])", "record"),
                     ("events_cursor(timestamp with time zone)", "bigint"), ("feedback_kept(date)", "record"),
                     ("one_paying()", "bigint"),
                     ("one_periods_refunded(date)", "bigint"), ("one_periods_started(date)", "bigint"))
        columns = (("account_entitlements", "production_access_until"), ("events", "id"), ("events", "name"),
                   ("events", "server_key"), ("events", "ts"), ("events", "user_id"),
                   ("feedback", "context"), ("feedback", "ts"),
                   ("period_grants", "period_start_ms"), ("period_grants", "refunded_at_ms"), ("users", "created_at"))
        self.assertEqual(catalog.splitlines(), [
            "role|windmill_analytics_definer|f|f|t|f|f|f|f|-1|",
            "role|windmill_analytics_reader|t|f|t|f|f|f|f|2|"
            "{statement_timeout=5s,lock_timeout=1s,idle_in_transaction_session_timeout=10s}",
            "database|{=c/windmill,windmill=CTc/windmill,windmill_analytics_reader=c/windmill}",
            "schema|analytics_reader|windmill_analytics_definer|{windmill_analytics_definer=UC/windmill_analytics_definer,"
            "windmill_analytics_reader=U/windmill_analytics_definer}",
            *[f'function|analytics_reader.{function}|windmill_analytics_definer|t|s|plpgsql|'
              f'{{"search_path=pg_catalog, pg_temp",lock_timeout=1s,TimeZone=America/New_York}}|{executes}|{returns}'
              for function, returns in functions],
            *[f"column|{table}|{column}|windmill_analytics_definer|SELECT" for table, column in columns],
            "catalog functions|29|0"])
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
            ("windmill_analytics", "windmill_analytics"), ("5", "5")])

    def test_a_migration_dropping_or_renaming_a_column_a_function_reads_applies_and_fails_that_function_and_the_reader(self):
        calls = {"accounts_created": "analytics_reader.accounts_created(current_date)",
                 "accounts_active": "analytics_reader.accounts_active(current_date, array['a'])",
                 "events_cursor": "analytics_reader.events_cursor(now())",
                 "events_counted": "analytics_reader.events_counted(0, 10, array['a'])",
                 "one_paying": "analytics_reader.one_paying()",
                 "one_periods_started": "analytics_reader.one_periods_started(current_date)",
                 "one_periods_refunded": "analytics_reader.one_periods_refunded(current_date)",
                 "feedback_kept": "analytics_reader.feedback_kept(current_date)"}
        reads = {("users", "created_at"): ["accounts_created"], ("events", "id"): ["events_cursor", "events_counted"],
                 ("events", "ts"): ["accounts_active", "events_cursor"],
                 ("events", "name"): ["accounts_active", "events_counted"], ("events", "user_id"): ["accounts_active"],
                 ("events", "server_key"): ["events_cursor"],
                 ("account_entitlements", "production_access_until"): ["one_paying"],
                 ("period_grants", "period_start_ms"): ["one_periods_started"],
                 ("period_grants", "refunded_at_ms"): ["one_periods_refunded"],
                 ("feedback", "ts"): ["feedback_kept"], ("feedback", "context"): ["feedback_kept"]}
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
                dropped = self.psql("windmill", "windmill", "begin;\n"
                                    f"alter table public.{table} drop column {column};\n\\echo dropped :SQLSTATE\n"
                                    "set local role windmill_analytics_reader;\n" +
                                    "".join(f"savepoint call;\nselect {calls[name]};\n\\echo {name} :SQLSTATE\n"
                                            "rollback to savepoint call;\n" for name in calls) + "rollback;\n")
                renamed = self.psql("windmill", "windmill", f"alter table public.{table} rename column {column} to {column}_renamed")
                failing = answers(self.psql("windmill_analytics_reader", "windmill", call_all))
                refused = self.provision("analytics-db")
                self.backend(f"alter table public.{table} rename column {column}_renamed to {column}")
                restored = self.provision("analytics-db")
                working = answers(self.psql("windmill_analytics_reader", "windmill", call_all))

                broken = {name: "42703" if name in readers else "00000" for name in calls}
                self.assertEqual((dropped.returncode, answers(dropped)), (0, {"dropped": "00000", **broken}))
                self.assertEqual((renamed.returncode, failing), (0, broken))
                self.assertEqual((refused.returncode, refused.stdout, refused.stderr.strip().splitlines()[-1]), (
                    3, LEDGER_PASSED, "FAIL windmill_analytics_reader role: reader.sql could not be applied"))
                self.assertEqual((restored.returncode, restored.stdout, working), (0, LEDGER_PASSED +
                    "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill alone (rules "
                    "unchanged)\n", {name: "00000" for name in calls}))

    def test_a_column_dropped_for_good_fails_the_reader_until_it_is_added_again_and_then_regains_its_grant(self):
        cursor = "select analytics_reader.events_cursor(now());\n\\echo events_cursor :SQLSTATE\n"
        answers = lambda result: dict(line.rsplit(" ", 1) for line in result.stdout.splitlines() if " " in line)
        grants = ("select attname, attisdropped, attacl from pg_attribute "
                  "where attrelid = 'public.events'::regclass and attacl is not null order by attnum")
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        # Dropped outside any transaction, the column leaves its catalog row behind with the grant it held.
        self.backend("alter table public.events drop column server_key")
        missing = self.provision("analytics-db")
        failing = answers(self.psql("windmill_analytics_reader", "windmill", cursor))
        self.backend("alter table public.events add column server_key text")
        ungranted = answers(self.psql("windmill_analytics_reader", "windmill", cursor))
        restored = self.provision("analytics-db")
        again = self.provision("analytics-db")
        working = answers(self.psql("windmill_analytics_reader", "windmill", cursor))
        held = self.backend(grants).splitlines()

        self.assertEqual(provisioned, [0, 0, 0])
        self.assertEqual((missing.returncode, missing.stdout, missing.stderr.strip().splitlines()[-1]), (
            3, LEDGER_PASSED, "FAIL windmill_analytics_reader role: reader.sql could not be applied"))
        self.assertEqual((failing, ungranted, working),
                         ({"events_cursor": "42703"}, {"events_cursor": "42501"}, {"events_cursor": "00000"}))
        passed = (LEDGER_PASSED + "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill "
                  "alone (rules unchanged)\n")
        self.assertEqual([(restored.returncode, restored.stdout), (again.returncode, again.stdout)],
                         [(0, passed), (0, passed)])
        granted = "{windmill_analytics_definer=r/windmill}"
        self.assertEqual(held, [
            f"id|f|{granted}", f"ts|f|{granted}", f"user_id|f|{granted}", f"name|f|{granted}",
            f"........pg.dropped.8........|t|{granted}", f"server_key|f|{granted}"])

    # The deploy README's restore, as the backend's role: --no-owner --no-acl leaves the schema and its functions to
    # that role and the reader without the schema, so every call is refused until analytics-db runs.
    def test_a_restored_windmill_refuses_the_reader_until_analytics_db_runs_and_then_holds_its_rules_again(self):
        calls = ("select analytics_reader.one_paying();\n\\echo one_paying :SQLSTATE\n"
                 "select analytics_reader.events_cursor(now());\n\\echo events_cursor :SQLSTATE\n")
        answers = lambda result: dict(line.rsplit(" ", 1) for line in result.stdout.splitlines() if " " in line)
        held = ("select distinct proowner::regrole from pg_proc where pronamespace = 'analytics_reader'::regnamespace;\n"
                "select nspowner::regrole from pg_namespace where nspname = 'analytics_reader';\n"
                "select has_database_privilege('windmill_analytics_reader', 'windmill', 'TEMPORARY');")
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        self.compose("exec", "-T", "db", "pg_dump", "-U", "windmill", "-Fc", "-f", "/tmp/windmill.dump", "windmill")
        self.compose("exec", "-T", "db", "dropdb", "-U", "windmill", "windmill")
        self.compose("exec", "-T", "db", "createdb", "-U", "windmill", "-O", "windmill", "windmill")
        self.compose("exec", "-T", "db", "pg_restore", "-U", "windmill", "-d", "windmill", "--single-transaction",
                     "--exit-on-error", "--no-owner", "--no-acl", "/tmp/windmill.dump")
        refused = answers(self.psql("windmill_analytics_reader", "windmill", calls))
        restored = self.backend(held).splitlines()
        provisioned_again = self.provision("analytics-db")
        working = answers(self.psql("windmill_analytics_reader", "windmill", calls))
        again = self.backend(held).splitlines()

        self.assertEqual(provisioned, [0, 0, 0])
        self.assertEqual((refused, restored),
                         ({"one_paying": "42501", "events_cursor": "42501"}, ["windmill", "windmill", "t"]))
        self.assertEqual((provisioned_again.returncode, provisioned_again.stdout), (0, LEDGER_PASSED +
            "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill alone (rules "
            "unchanged)\n"))
        self.assertEqual((working, again), ({"one_paying": "00000", "events_cursor": "00000"},
                                            ["windmill_analytics_definer", "windmill_analytics_definer", "f"]))

    def test_without_its_password_or_time_zone_nothing_of_the_reader_is_made_and_with_both_only_its_block_joins(self):
        one_shots = ("subscriptions-db", "ai-db", "analytics-db")
        self.write_env({**self.settings, "ANALYTICS_READER_DB_PASSWORD": "", "ANALYTICS_TIME_ZONE": ""})
        dark = [self.provision(one_shot) for one_shot in one_shots]
        before = self.hba()
        halves = []
        for missing in ("ANALYTICS_READER_DB_PASSWORD", "ANALYTICS_TIME_ZONE"):
            self.write_env({**self.settings, missing: ""})
            halves.append(self.provision("analytics-db"))
        self.write_env({**self.settings, "ANALYTICS_TIME_ZONE": "PRIVATE_ZONE_CANARY"})
        unknown = self.provision("analytics-db")
        made = self.backend("""
            select (select count(*) from pg_roles where rolname = 'windmill_analytics_definer'),
                   (select count(*) from pg_namespace where nspname = 'analytics_reader'),
                   (select datacl from pg_database where datname = 'windmill')
        """)
        self.write_env(self.settings)
        lit = self.provision("analytics-db")
        after = self.hba()
        again = [self.provision(one_shot) for one_shot in one_shots]

        not_provisioned = "NOTE windmill_analytics_reader role: {}, so windmill_analytics_reader is not provisioned\n"
        unchanged = {"subscriptions-db": "PASS windmill_subscriptions database: provisioned, refused to the backend role "
                                         "(rules unchanged)\n",
                     "ai-db": "PASS windmill_ai database: provisioned, refused to the backend role (rules unchanged)\n",
                     "analytics-db": LEDGER_PASSED + "PASS windmill_analytics_reader role: provisioned, admitted to the "
                                     "database windmill alone (rules unchanged)\n"}
        self.assertEqual([(result.returncode, result.stdout) for result in dark + halves], [
            (0, "PASS windmill_subscriptions database: provisioned, refused to the backend role (rules installed)\n"),
            (0, "PASS windmill_ai database: provisioned, refused to the backend role (rules installed)\n"),
            (0, "PASS windmill_analytics database: provisioned, refused to the backend role (rules installed)\n" +
             not_provisioned.format("ANALYTICS_READER_DB_PASSWORD and ANALYTICS_TIME_ZONE are not set")),
            (0, LEDGER_PASSED + not_provisioned.format("ANALYTICS_READER_DB_PASSWORD is not set")),
            (0, LEDGER_PASSED + not_provisioned.format("ANALYTICS_TIME_ZONE is not set"))])
        self.assertEqual((unknown.returncode, unknown.stdout, unknown.stderr.strip().splitlines()[-1]), (3, LEDGER_PASSED,
            "FAIL windmill_analytics_reader role: ANALYTICS_TIME_ZONE names no time zone Postgres knows, so the reader "
            "is left as it was"))
        self.assertNotIn("PRIVATE_ZONE_CANARY", unknown.stdout + unknown.stderr)
        self.assertEqual(made, "0|0|\n")
        self.assertNotIn("windmill_analytics_reader", before)
        self.assertEqual((lit.returncode, lit.stdout), (0, LEDGER_PASSED + "PASS windmill_analytics_reader role: "
                         "provisioned, admitted to the database windmill alone (rules installed)\n"))
        reader_block = ("# BEGIN windmill_analytics_reader: written by analytics-db on every deploy\n" +
                        (DEPLOY / "analytics-db/reader.pg_hba.conf").read_text() + "# END windmill_analytics_reader\n")
        self.assertEqual(after, before.replace("# BEGIN windmill_subscriptions: ",
                                               reader_block + "# BEGIN windmill_subscriptions: ", 1))
        self.assertEqual([(result.returncode, result.stdout) for result in again],
                         [(0, unchanged[one_shot]) for one_shot in one_shots])
        self.assertEqual(self.hba(), after)

    def test_a_zone_postgres_does_not_know_fails_the_reader_whatever_its_password_and_utc_passes(self):
        refused = []
        for password, zone in (("", "PRIVATE_ZONE_CANARY"), (self.settings["ANALYTICS_READER_DB_PASSWORD"], "CET"),
                               ("", "EST")):
            self.write_env({**self.settings, "ANALYTICS_READER_DB_PASSWORD": password, "ANALYTICS_TIME_ZONE": zone})
            refused.append(self.provision("analytics-db"))
        self.write_env({**self.settings, "ANALYTICS_READER_DB_PASSWORD": "", "ANALYTICS_TIME_ZONE": "UTC"})
        utc = self.provision("analytics-db")
        made = self.backend("select count(*) from pg_roles where rolname = 'windmill_analytics_reader'")

        unknown = ("FAIL windmill_analytics_reader role: ANALYTICS_TIME_ZONE names no time zone Postgres knows, so the "
                   "reader is left as it was")
        self.assertEqual([(result.returncode, result.stdout, result.stderr.strip().splitlines()[-1])
                          for result in refused], [
            (3, LEDGER_PASSED.replace("unchanged", "installed"), unknown), (3, LEDGER_PASSED, unknown),
            (3, LEDGER_PASSED, unknown)])
        self.assertNotIn("PRIVATE_ZONE_CANARY", refused[0].stdout + refused[0].stderr)
        self.assertEqual((utc.returncode, utc.stdout), (0, LEDGER_PASSED + "NOTE windmill_analytics_reader role: "
                         "ANALYTICS_READER_DB_PASSWORD is not set, so windmill_analytics_reader is not provisioned\n"))
        self.assertEqual(made, "0\n")

    def test_an_emptied_secret_keeps_the_reader_from_signing_in_and_ends_its_sessions_until_both_are_set_again(self):
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        installed = self.hba()
        functions = "select proconfig from pg_proc where proname = 'accounts_created'"
        zone = self.backend(functions)
        session = subprocess.Popen(self.psql_command("windmill_analytics_reader", "windmill"), stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                   env={**os.environ, "PGPASSWORD": self.password("windmill_analytics_reader")})
        self.addCleanup(session.kill)
        session.stdin.write("select 'open';\n")
        session.stdin.flush()
        sessions = "select count(*) from pg_stat_activity where usename = 'windmill_analytics_reader'"
        deadline = time.monotonic() + 30
        while self.backend(sessions) != "1\n" and time.monotonic() < deadline:
            time.sleep(0.2)
        open_sessions = self.backend(sessions)
        retired = []
        for missing in ("ANALYTICS_READER_DB_PASSWORD", "ANALYTICS_TIME_ZONE"):
            self.write_env({**self.settings, missing: ""})
            retired.append(self.provision("analytics-db"))
            retired.append(self.provision("analytics-db"))
        left = self.backend(sessions)
        cannot = self.reach("windmill_analytics_reader", "windmill", "select current_user")[0]
        session.communicate("select 'still open';\n", timeout=60)
        ended = session.returncode
        dark = (self.backend("select rolcanlogin from pg_roles where rolname = 'windmill_analytics_reader'"),
                self.hba(), self.backend(functions))
        self.write_env(self.settings)
        restored = self.provision("analytics-db")
        signed_in = self.reach("windmill_analytics_reader", "windmill", "select current_user")[0]

        cannot_sign_in = "NOTE windmill_analytics_reader role: {} is not set, so windmill_analytics_reader cannot sign in\n"
        self.assertEqual(provisioned, [0, 0, 0])
        self.assertEqual(open_sessions, "1\n")
        self.assertEqual([(result.returncode, result.stdout) for result in retired], [
            (0, LEDGER_PASSED + cannot_sign_in.format("ANALYTICS_READER_DB_PASSWORD"))] * 2 + [
            (0, LEDGER_PASSED + cannot_sign_in.format("ANALYTICS_TIME_ZONE"))] * 2)
        self.assertEqual(left, "0\n")
        self.assertRegex(cannot, r'^failed: psql: error: connection to server at "db" \([0-9.]+\), port 5432 failed: '
                                 r'FATAL:  role "windmill_analytics_reader" is not permitted to log in$')
        self.assertNotEqual(ended, 0)
        self.assertEqual(dark, ("f\n", installed, zone))
        self.assertEqual((restored.returncode, restored.stdout, signed_in), (0, LEDGER_PASSED +
            "PASS windmill_analytics_reader role: provisioned, admitted to the database windmill alone (rules unchanged)\n",
            "windmill_analytics_reader"))

    def test_the_readers_check_reads_privileges_not_tables_so_a_held_lock_passes_and_any_grant_fails_it(self):
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        holder = subprocess.Popen(["docker", "compose", "-p", self.name, "exec", "-T", "db", "psql", "-XAtq", "-U",
                                   "windmill", "windmill"], cwd=self.project, stdin=subprocess.PIPE,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True)
        self.addCleanup(holder.kill)
        holder.stdin.write("begin;\nlock table users in access exclusive mode;\n")
        holder.stdin.flush()
        held = "select count(*) from pg_locks where relation = 'users'::regclass and mode = 'AccessExclusiveLock'"
        deadline = time.monotonic() + 30
        while self.backend(held) != "1\n" and time.monotonic() < deadline:
            time.sleep(0.2)
        locked = self.backend(held)
        under_lock = self.provision("analytics-db")
        started = time.monotonic()
        waited = self.psql("windmill_analytics_reader", "windmill",
                           "set lock_timeout = 0;\nset statement_timeout = 0;\n"
                           "select analytics_reader.accounts_created(current_date);\n\\echo call :SQLSTATE\n")
        waited_for = time.monotonic() - started
        holder.stdin.write("commit;\n")
        holder.stdin.close()
        holder.wait(timeout=60)
        # What reader.sql takes back, and what it leaves for the check to find: a grant to every role, or a function's
        # to the reader.
        healed = []
        for grant in ("grant select on public.users to windmill_analytics_reader",
                      "grant update (email) on public.users to windmill_analytics_definer",
                      "grant temporary on database windmill to public",
                      "grant execute on function pg_try_advisory_lock(bigint) to public"):
            self.backend(grant)
            healed.append(self.provision("analytics-db"))
        held_back = self.backend("""
            select has_table_privilege('windmill_analytics_reader', 'public.users', 'SELECT'),
                   has_column_privilege('windmill_analytics_definer', 'public.users', 'email', 'UPDATE'),
                   has_database_privilege('windmill_analytics_reader', 'windmill', 'TEMPORARY'),
                   has_function_privilege('windmill_analytics_reader', 'pg_try_advisory_lock(bigint)', 'EXECUTE')
        """)
        failures = []
        for grant, revoke in (("grant select on public.users to public", "revoke select on public.users from public"),
                              ("grant usage on sequence public.events_id_seq to public",
                               "revoke usage on sequence public.events_id_seq from public"),
                              ("grant create on schema public to public", "revoke create on schema public from public"),
                              ("grant execute on function pg_advisory_lock(bigint) to windmill_analytics_reader",
                               "revoke execute on function pg_advisory_lock(bigint) from windmill_analytics_reader")):
            self.backend(grant)
            failures.append(self.provision("analytics-db"))
            self.backend(revoke)
        closed = self.provision("analytics-db")

        must_not = "FAIL windmill_analytics_reader role: the role windmill_analytics_reader may use what it must not in the " \
                   "database windmill: "
        passed = LEDGER_PASSED + ("PASS windmill_analytics_reader role: provisioned, admitted to the database windmill "
                                  "alone (rules unchanged)\n")
        self.assertEqual((provisioned, locked), ([0, 0, 0], "1\n"))
        self.assertEqual((under_lock.returncode, under_lock.stdout), (0, passed))
        self.assertEqual(waited.stdout, "call 55P03\n")
        self.assertLess(waited_for, 10)
        self.assertEqual([(result.returncode, result.stdout) for result in healed], [(0, passed)] * 4)
        self.assertEqual(held_back, "f|f|f|f\n")
        self.assertEqual([(result.returncode, result.stdout, result.stderr.strip().splitlines()[-1])
                          for result in failures], [
            (3, LEDGER_PASSED, must_not + "users"), (3, LEDGER_PASSED, must_not + "events_id_seq"),
            (3, LEDGER_PASSED, must_not + "CREATE in the schema public"),
            (3, LEDGER_PASSED, must_not + "pg_advisory_lock(bigint)")])
        self.assertEqual((closed.returncode, closed.stdout), (0, passed))

    def test_a_reader_step_that_cannot_finish_fails_alone_with_its_own_line_and_leaves_pg_hba_conf_as_it_was(self):
        self.write_env({**self.settings, "ANALYTICS_READER_DB_PASSWORD": ""})
        provisioned = [self.provision(one_shot).returncode for one_shot in ("subscriptions-db", "ai-db", "analytics-db")]
        before = self.hba()
        self.write_env(self.settings)
        # A Postgres that writes no answer for the reader's block, and a copy of pg_hba.conf that fails.
        unread = self.provision("analytics-db", 'postgres() { if [[ "$*" == *windmill.block=windmill_analytics_reader* ]];'
                                                ' then cat > /dev/null; return 0; fi; command postgres "$@"; }\n')
        uncopied = self.provision("analytics-db", "cp() { return 1; }\n")
        after = self.hba()
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i",
                     "1i # BEGIN windmill_ai_reader: written by hand\\nlocal all all reject\\n# END windmill_ai_reader", HBA)
        forged = self.hba()
        stranger = self.provision("analytics-db")
        kept = self.hba()
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i", "1,3d", HBA)
        lit = self.provision("analytics-db")
        self.compose("exec", "-T", "-u", "postgres", "db", "sed", "-i", "/^# END windmill_analytics_reader$/d", HBA)
        open_ended = self.hba()
        unended = self.provision("analytics-db")

        self.assertEqual(provisioned, [0, 0, 0])
        self.assertEqual((unread.returncode, unread.stdout, unread.stderr.strip().splitlines()[-1]), (3, LEDGER_PASSED,
            "FAIL windmill_analytics_reader role: no Postgres here could read the rewritten pg_hba.conf, so it is left "
            "as it was"))
        self.assertEqual((uncopied.returncode, uncopied.stdout), (3, LEDGER_PASSED))
        self.assertRegex(uncopied.stderr.strip().splitlines()[-1],
                         r"^FAIL windmill_analytics_reader role: a command failed at line \d+ of provision\.sh$")
        self.assertEqual(after, before)
        self.assertEqual((stranger.returncode, stranger.stdout, stranger.stderr.strip().splitlines()[-1]), (1, "",
            "FAIL windmill_analytics database: pg_hba.conf holds a block marked as a reader other than "
            "windmill_analytics_reader, so it is left as it was"))
        self.assertEqual(kept, forged)
        self.assertEqual(lit.returncode, 0)
        self.assertEqual((unended.returncode, unended.stdout, unended.stderr.strip().splitlines()[-1]), (1, "",
            "FAIL windmill_analytics database: pg_hba.conf holds another ledger's or reader's block with no end, so it "
            "is left as it was"))
        self.assertEqual(self.hba(), open_ended)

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


if __name__ == "__main__":
    unittest.main()
