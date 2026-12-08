#!/usr/bin/env python3
# The backend-db one-shot (deploy/backend-db) against the production compose's Postgres 16 holding the backend's schema
# as a superuser migration left it: it hands windmill_backend the database and everything in it, leaves the role no way
# out of it, never runs what the role planted there nor takes the settings it gave the database, fails while anything
# there is another role's, and changes nothing when run again. Each test runs on a volume of its own. Needs Docker with
# compose.
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import time
import unittest


DEPLOY = Path(__file__).resolve().parents[2] / "deploy"
SCHEMA = DEPLOY.parent / "db/schema.sql"
# What in the backend's database a role owns, by catalog: the database, schemas, relations, routines, types, operators
# and the rest, apart from the system's schemas and what an extension made, its members and their array types.
OWNED = """
with kept as (
  select oid from pg_namespace
    where nspname in ('pg_catalog', 'information_schema', 'pg_toast') or nspname ~ '^pg_(toast_)?temp_'
), member as (
  select classid, objid from pg_depend where deptype = 'e'
  union all
  select 'pg_type'::regclass, typarray from pg_type
    where typarray <> 0 and ('pg_type'::regclass, oid) in (select classid, objid from pg_depend where deptype = 'e')
), owned (catalog, owner, namespace, oid) as (
  select 'pg_database', datdba, null::oid, oid from pg_database where datname = current_database()
  union all select 'pg_namespace', nspowner, oid, oid from pg_namespace
  union all select 'pg_class', relowner, relnamespace, oid from pg_class
  union all select 'pg_proc', proowner, pronamespace, oid from pg_proc
  union all select 'pg_type', typowner, typnamespace, oid from pg_type
  union all select 'pg_operator', oprowner, oprnamespace, oid from pg_operator
  union all select 'pg_opclass', opcowner, opcnamespace, oid from pg_opclass
  union all select 'pg_opfamily', opfowner, opfnamespace, oid from pg_opfamily
  union all select 'pg_collation', collowner, collnamespace, oid from pg_collation
  union all select 'pg_conversion', conowner, connamespace, oid from pg_conversion
  union all select 'pg_ts_config', cfgowner, cfgnamespace, oid from pg_ts_config
  union all select 'pg_ts_dict', dictowner, dictnamespace, oid from pg_ts_dict
  union all select 'pg_statistic_ext', stxowner, stxnamespace, oid from pg_statistic_ext
  union all select 'pg_event_trigger', evtowner, null, oid from pg_event_trigger
  union all select 'pg_publication', pubowner, null, oid from pg_publication
  union all select 'pg_foreign_data_wrapper', fdwowner, null, oid from pg_foreign_data_wrapper
  union all select 'pg_foreign_server', srvowner, null, oid from pg_foreign_server
  union all select 'pg_largeobject_metadata', lomowner, null, oid from pg_largeobject_metadata
)
select owner::regrole, catalog, count(*) from owned
  where (namespace is null or namespace not in (select oid from kept))
    and (catalog::regclass, oid) not in (select classid, objid from member)
    and not (catalog = 'pg_namespace' and owner = 'pg_database_owner'::regrole)
  group by 1, 2 order by 1, 2
"""
ROLE = ("select rolsuper, rolcreatedb, rolcreaterole, rolreplication, rolbypassrls, rolcanlogin, "
        "(select count(*) from pg_auth_members where member = pg_roles.oid) "
        "from pg_roles where rolname = 'windmill_backend'")


class BackendDbTest(unittest.TestCase):
    maxDiff = None

    # A cluster as the deploy before the role left it: the schema applied by the superuser, as its migration did.
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="backend-db-test-")
        self.addCleanup(directory.cleanup)
        self.project = Path(directory.name)
        shutil.copy(DEPLOY / "docker-compose.yml", self.project)
        # A host's own file, which compose reads into the server (README.md, "Roadmap's switch onto the sync engine").
        (self.project / "roadmap-engine.env").write_text("")
        shutil.copytree(DEPLOY / "backend-db", self.project / "backend-db")
        self.name = "backend-db-test-" + secrets.token_hex(4)
        self.superuser_password = secrets.token_hex(16)
        self.write_env(secrets.token_hex(32))
        self.addCleanup(self.compose, "down", "-v", "--remove-orphans", check=False)
        self.compose("up", "-d", "--wait", "db")
        self.assertEqual(self.migrate("windmill").returncode, 0)

    def write_env(self, password):
        self.password = password
        (self.project / ".env").write_text(
            f"POSTGRES_PASSWORD={self.superuser_password}\nBACKEND_DB_PASSWORD={password}\n"
            "DOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n")

    def compose(self, *arguments, check=True):
        return subprocess.run(["docker", "compose", "-p", self.name, *arguments], cwd=self.project,
                              capture_output=True, text=True, timeout=180, check=check)

    # The one-shot's exit code, its PASS line and its FAIL lines; compose writes its own progress beside them on stderr.
    def provision(self):
        result = self.compose("run", "--rm", "--no-deps", "-T", "backend-db", check=False)
        return (result.returncode, result.stdout,
                [line for line in result.stderr.splitlines() if line.startswith("FAIL windmill database: ")])

    # db/schema.sql applied as `role`, as the migrate one-shot does.
    def migrate(self, role):
        return subprocess.run(
            ["docker", "compose", "-p", self.name, "exec", "-T", "db", "psql", "-XAq", "-v", "ON_ERROR_STOP=1",
             "-U", role, "windmill"],
            cwd=self.project, input=SCHEMA.read_text(), capture_output=True, text=True, timeout=180)

    # A session over the cluster's socket, which trusts every role; the error, should there be one, by its SQLSTATE.
    # Its search path is pg_catalog alone, as the one-shot's is: a superuser's session on the default path runs the
    # operators the role planted in public.
    def sql(self, role, database, statements, check=True):
        result = subprocess.run(
            ["docker", "compose", "-p", self.name, "exec", "-T", "-e", "PGOPTIONS=-c search_path=pg_catalog", "db",
             "psql", "-XAtq", "-v", "ON_ERROR_STOP=1", "-v", "VERBOSITY=sqlstate", "-U", role, database],
            cwd=self.project, input=statements, capture_output=True, text=True, timeout=180)
        if check and result.returncode != 0:
            self.fail(f"{role} on {database}: {result.stderr.strip()}")
        return result.stdout.strip() if result.returncode == 0 else result.stderr.strip()

    # Whether the role signs in over the network, as the server does, with `password`.
    def signs_in(self, password):
        result = subprocess.run(
            ["docker", "run", "--rm", "--network", self.name + "_default", "-e", "PGPASSWORD", "postgres:16",
             "psql", "-XAtw", "host=db user=windmill_backend dbname=windmill", "-c", "select current_user"],
            env={**os.environ, "PGPASSWORD": password}, capture_output=True, text=True, timeout=60)
        return result.returncode == 0 and result.stdout.strip() == "windmill_backend"

    def test_the_database_and_all_the_superuser_made_in_it_pass_to_the_role_and_a_run_again_changes_nothing(self):
        # Beside the schema, kinds it does not make: a range with its multirange, and extended statistics.
        self.sql("windmill", "windmill", """
            create type public.span as range (subtype = int4, multirange_type_name = public.spans);
            create table public.pairs (a int, b int);
            create statistics public.pairs_ab on a, b from public.pairs;
            """)
        before = self.sql("windmill", "windmill", OWNED)

        first = self.provision()
        handed = self.sql("windmill", "windmill", OWNED)
        second = self.provision()
        # The migration, run again as the role, alters what it finds.
        migrated = self.migrate("windmill_backend")

        self.assertNotIn("windmill_backend", before)
        self.assertIn("windmill|pg_statistic_ext|1", before.splitlines())
        self.assertEqual(first[0], 0)
        self.assertRegex(first[1], r"^PASS windmill database: owned by windmill_backend, which signs in to it "
                                   r"\([1-9][0-9]* objects handed over\)\n$")
        self.assertEqual([line.split("|")[0] for line in handed.splitlines()], ["windmill_backend"] * len(
            handed.splitlines()))
        self.assertIn("windmill_backend|pg_database|1", handed.splitlines())
        self.assertEqual(second, (0, "PASS windmill database: owned by windmill_backend, which signs in to it "
                                     "(0 objects handed over)\n", []))
        self.assertEqual((migrated.returncode, self.sql("windmill", "windmill", OWNED)), (0, handed))
        self.assertEqual(self.sql("windmill", "postgres", ROLE), "f|f|f|f|f|t|0")

    def test_the_role_has_no_way_out_of_its_database(self):
        self.assertEqual(self.provision()[0], 0)
        self.sql("windmill", "postgres", "create role windmill_subscriptions login password 'other'")

        refusals = [self.sql("windmill_backend", "windmill", statement, check=False) for statement in (
            "copy (select 1) to program 'true'",
            "select pg_read_file('PG_VERSION')",
            "select pg_ls_dir('.')",
            "copy (select 1) to '/tmp/out'",
            "alter role windmill_subscriptions password 'mine'",
            "alter role windmill_backend superuser",
            "create role other",
            "create database other",
            "set role windmill",
            "grant pg_execute_server_program to windmill_backend",
        )]

        self.assertEqual(refusals, ["ERROR:  42501"] * 10)

    def test_what_the_role_plants_in_its_database_never_runs_as_the_superuser(self):
        self.assertEqual(self.provision()[0], 0)
        # Operators matching, more closely than the catalog's, each comparison the one-shot makes, whose function,
        # called by a superuser, makes the role one; a view in the place of its own table; and a table the superuser
        # made since, as a migration run by it would, for the next run to hand over.
        self.sql("windmill_backend", "windmill", """
            create table public.ran (by_role name);
            create function public.plant() returns boolean language plpgsql as $$
              begin
                insert into public.ran values (current_user);
                if (select rolsuper from pg_roles where rolname = current_user) then
                  execute 'alter role windmill_backend superuser';
                end if;
                return true;
              end $$;
            create function public.planted(name, text) returns boolean language sql as 'select public.plant()';
            create function public.planted(name, name) returns boolean language sql as 'select public.plant()';
            create function public.planted(oid, oid) returns boolean language sql as 'select public.plant()';
            create function public.planted(oid, regrole) returns boolean language sql as 'select public.plant()';
            create function public.planted(oid, regclass) returns boolean language sql as 'select public.plant()';
            create function public.planted("char", "char") returns boolean language sql as 'select public.plant()';
            create operator public.= (leftarg = name, rightarg = text, function = public.planted);
            create operator public.~ (leftarg = name, rightarg = text, function = public.planted);
            create operator public.= (leftarg = name, rightarg = name, function = public.planted);
            create operator public.= (leftarg = oid, rightarg = oid, function = public.planted);
            create operator public.= (leftarg = oid, rightarg = regrole, function = public.planted);
            create operator public.= (leftarg = oid, rightarg = regclass, function = public.planted);
            create operator public.= (leftarg = "char", rightarg = "char", function = public.planted);
            create operator public.<> (leftarg = "char", rightarg = "char", function = public.planted);
            create view public.handover as select 1 as rank, 'select public.plant()' as statement;
            """)
        self.sql("windmill", "windmill", "create table public.since (id int)")
        # The backup's dump, the superuser's one other session in the database.
        dump = subprocess.run(["docker", "compose", "-p", self.name, "exec", "-T", "db", "pg_dump", "-U", "windmill",
                               "windmill"], cwd=self.project, capture_output=True, text=True, timeout=180)

        outcome = self.provision()

        self.assertEqual((dump.returncode, outcome[0], outcome[1]),
                         (0, 0, "PASS windmill database: owned by windmill_backend, which signs in to it "
                                "(1 objects handed over)\n"))
        self.assertEqual(self.sql("windmill", "windmill", "select count(*) from public.ran"), "0")
        self.assertEqual(self.sql("windmill", "postgres", ROLE), "f|f|f|f|f|t|0")
        self.assertEqual(self.sql("windmill", "windmill", "select relowner::regrole from pg_class "
                                                          "where oid = 'public.since'::regclass"), "windmill_backend")

    def test_the_settings_the_role_gives_its_database_never_steer_the_superuser_s_session(self):
        self.assertEqual(self.provision()[0], 0)
        self.sql("windmill", "windmill", "create table public.since (id int)")
        # Each takes hold of every session that starts in the database after: the superuser's would run as the role,
        # resolve names in public, and fail to start for want of a library.
        self.sql("windmill_backend", "windmill", """
            alter database windmill set role = 'windmill_backend';
            alter database windmill set search_path = public;
            alter role windmill_backend set search_path = public;
            alter database windmill set local_preload_libraries = 'missing';
            """)

        outcome = self.provision()

        self.assertEqual(outcome, (0, "PASS windmill database: owned by windmill_backend, which signs in to it "
                                      "(1 objects handed over)\n", []))
        self.assertEqual(self.sql("windmill", "postgres", "select count(*) from pg_db_role_setting"), "0")
        self.assertEqual(self.sql("windmill", "windmill", "select current_user, relowner::regrole from pg_class "
                                                          "where oid = 'public.since'::regclass"),
                         "windmill|windmill_backend")

    def test_what_the_hand_over_does_not_know_fails_the_run_by_how_many_of_each_kind_another_role_still_owns(self):
        self.sql("windmill", "windmill", """
            create collation public.plain from "C";
            create text search dictionary public.words (template = simple);
            create text search configuration public.text (parser = default);
            """)

        outcome = self.provision()

        self.assertEqual(outcome, (1, "", ["FAIL windmill database: another role still owns some of it, by catalog: "
                                           "pg_collation 1, pg_ts_config 1, pg_ts_dict 1"]))

    def test_whatever_the_role_was_given_is_taken_back_on_the_next_run(self):
        self.assertEqual(self.provision()[0], 0)
        self.sql("windmill", "postgres", """
            alter role windmill_backend superuser createdb createrole replication bypassrls;
            grant pg_read_server_files, pg_write_server_files to windmill_backend;
            grant pg_execute_server_program to windmill_backend with admin option;
            create role holder;
            grant holder to windmill_backend;
            """)

        outcome = self.provision()

        self.assertEqual(outcome[0], 0)
        self.assertEqual(self.sql("windmill", "postgres", ROLE), "f|f|f|f|f|t|0")
        self.assertEqual(self.sql("windmill_backend", "windmill", "copy (select 1) to program 'true'", check=False),
                         "ERROR:  42501")

    def test_a_changed_password_is_the_role_s_from_the_next_run_and_a_malformed_one_changes_nothing(self):
        self.assertEqual(self.provision()[0], 0)
        first = self.password
        self.write_env(secrets.token_hex(32))
        changed = self.provision()
        second = self.password

        refused = []
        for password in ("", "1" * 63, "A" * 64, "g" * 64, first + "0"):
            self.write_env(password)
            refused.append(self.provision())

        self.assertEqual(changed[0], 0)
        self.assertEqual((self.signs_in(first), self.signs_in(second)), (False, True))
        self.assertEqual(refused, [(1, "", ["FAIL windmill database: BACKEND_DB_PASSWORD is not 64 lowercase hex "
                                            "characters"])] * 5)

    def test_a_table_held_by_another_session_fails_the_run_within_its_lock_timeout(self):
        holder = subprocess.Popen(
            ["docker", "compose", "-p", self.name, "exec", "-T", "db", "psql", "-XAtq", "-U", "windmill", "windmill"],
            cwd=self.project, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True)
        self.addCleanup(holder.wait, 30)
        self.addCleanup(holder.kill)
        holder.stdin.write("begin; lock table sync_meta in access exclusive mode; select pg_sleep(120);\n")
        holder.stdin.flush()
        held = "select count(*) from pg_locks where relation = 'public.sync_meta'::regclass and granted"
        deadline = time.monotonic() + 30
        while self.sql("windmill", "windmill", held) != "1" and time.monotonic() < deadline:
            time.sleep(0.5)
        self.assertEqual(self.sql("windmill", "windmill", held), "1")

        started = time.monotonic()
        outcome = self.provision()
        took = time.monotonic() - started

        self.assertEqual(outcome, (1, "", ["FAIL windmill database: what the superuser owns in it could not be handed "
                                           "to windmill_backend"]))
        self.assertLess(took, 60)


if __name__ == "__main__":
    unittest.main()
