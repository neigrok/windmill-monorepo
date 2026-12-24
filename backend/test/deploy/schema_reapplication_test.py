#!/usr/bin/env python3
import argparse
import difflib
import os
from pathlib import Path
import re
import subprocess
import unittest
from urllib.parse import urlsplit, urlunsplit
import uuid


DB = Path(__file__).resolve().parents[2] / "db"
CATALOG = """
select definition from (
select 'constraint' as kind, r.relname as relation, c.conname as name,
  json_build_object('kind', 'constraint', 'table', r.relname,
  'name', c.conname, 'oid', c.oid, 'definition', pg_get_constraintdef(c.oid),
  'delete_action', c.confdeltype, 'update_action', c.confupdtype,
  'deferrable', c.condeferrable, 'deferred', c.condeferred, 'validated', c.convalidated)::text as definition
from pg_constraint c join pg_class r on r.oid=c.conrelid
join pg_namespace n on n.oid=r.relnamespace
where n.nspname='public'
union all
select 'trigger' as kind, r.relname as relation, t.tgname as name,
  json_build_object('kind', 'trigger', 'table', r.relname,
  'name', t.tgname, 'oid', t.oid, 'definition', pg_get_triggerdef(t.oid),
  'enabled', t.tgenabled, 'internal', t.tgisinternal)::text as definition
from pg_trigger t join pg_class r on r.oid=t.tgrelid
join pg_namespace n on n.oid=r.relnamespace
where n.nspname='public'
) catalog order by kind, relation, name;
"""


def command(arguments):
    result = subprocess.run(arguments, capture_output=True, text=True)
    if result.returncode:
        raise RuntimeError(f"{Path(arguments[0]).name} failed: {result.stderr}")
    return result.stdout


class SchemaReapplicationTest(unittest.TestCase):
    maintenance = os.environ.get("DATABASE_URL", "postgresql:///postgres?host=/tmp")

    def setUp(self):
        name = "wm_schema_reapplication_" + uuid.uuid4().hex[:12]
        command(["createdb", "--maintenance-db=" + self.maintenance, name])
        self.addCleanup(command, ["dropdb", "--maintenance-db=" + self.maintenance, name])
        parts = urlsplit(self.maintenance)
        self.database = urlunsplit(parts._replace(path="/" + name))
        if not parts.netloc:
            self.database = parts.scheme + ":///" + name + ("?" + parts.query if parts.query else "")

    # What the script's notices said of its one-time steps.
    def apply(self, name):
        applied = subprocess.run(["psql", self.database, "-Xq", "-v", "ON_ERROR_STOP=1", "-f", str(DB / name)],
                                 capture_output=True, text=True)
        if applied.returncode:
            raise RuntimeError(f"{name} failed: {applied.stderr}")
        return re.findall(r"NOTICE:  (scopes: .*)", applied.stderr)

    def apply_schema(self):
        return self.apply("schema.sql")

    def snapshot(self):
        dump = command(["pg_dump", "--dbname=" + self.database])
        return {"pg_dump": re.sub(r"^\\(?:un)?restrict .+\n", "", dump, flags=re.MULTILINE),
                "constraints and triggers": command(["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c", CATALOG])}

    def test_reapplying_schema_to_a_fresh_database_changes_nothing(self):
        self.apply_schema()
        before = self.snapshot()
        self.apply_schema()
        after = self.snapshot()
        for name in before:
            with self.subTest(snapshot=name):
                difference = "".join(difflib.unified_diff(before[name].splitlines(keepends=True),
                    after[name].splitlines(keepends=True), fromfile="first apply", tofile="second apply"))
                self.assertEqual(before[name], after[name], f"{name} changed:\n{difference}")

    # Production holds the old products' tables beside this schema until drop_old_products.sql has run there.
    def test_dropping_the_old_products_leaves_the_schema_and_its_rows_and_a_repeat_finds_nothing(self):
        self.apply_schema()
        fresh = self.snapshot()["pg_dump"]
        self.apply("old_products.sql")
        beside = self.snapshot()
        self.apply("old_products.sql")
        self.apply_schema()
        self.assertEqual(beside, self.snapshot())
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
insert into users(id,email) values('00000000-0000-4000-8000-0000000000d1','john.doe@example.invalid');
insert into sessions(token_hash,user_id,expires_ms,sync_replica) values
  ('session-kept','00000000-0000-4000-8000-0000000000d1',9000000000000,'rp_dropped');
insert into trees(id,owner_id,title) values('t_dropped','00000000-0000-4000-8000-0000000000d1','Big task');
insert into journal_page(user_id,day,body) values('00000000-0000-4000-8000-0000000000d1','2026-01-01','Dropped page');
create view funnel_activation as select id from trees;
create view funnel_weekly_activation as select id from funnel_activation;
"""])

        for attempt in (1, 2):
            with self.subTest(attempt=attempt):
                self.apply("drop_old_products.sql")
                self.assertEqual("john.doe@example.invalid session-kept\n", command([*query, """
select email||' '||token_hash from users join sessions on user_id=users.id;
"""]))
        command([*query, "delete from users; delete from owed_subscription_unbinds;"])
        self.assertEqual(fresh, self.snapshot()["pg_dump"])

    def test_deleting_a_users_row_owes_the_subscription_service_its_unbind_once_after_every_apply(self):
        self.apply_schema()
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        self.assertEqual(command([*query, """
select count(*) from pg_trigger where tgrelid = 'users'::regclass and tgname = 'users_owe_subscription_unbind';
"""]).strip(), "1")
        command([*query, """
insert into users(id,email) values('00000000-0000-4000-8000-000000000044','unbind@example.invalid'),
  ('00000000-0000-4000-8000-000000000045','kept@example.invalid');
delete from users where id='00000000-0000-4000-8000-000000000044';
insert into users(id,email) values('00000000-0000-4000-8000-000000000044','unbind-again@example.invalid');
delete from users where id='00000000-0000-4000-8000-000000000044';
"""])
        self.apply_schema()
        self.assertEqual(command([*query, """
select string_agg(account_id::text || ':' || attempts, ',') from owed_subscription_unbinds;
"""]).strip(), "00000000-0000-4000-8000-000000000044:0")

    def test_every_running_periods_grant_is_owed_to_the_ai_service_again_once(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
delete from schema_steps where step = 'period_grants_owed_for_ai_grant_starts';
insert into users(id,email) values('00000000-0000-4000-8000-000000000046','grants@example.invalid');
insert into period_grants(period_id,account_id,period_start_ms,period_end_ms,recorded_seq,statement_epoch,statement_seq,
  owed_since_ms,attempts,next_attempt_ms,reported_at_ms,answer,answered_at_ms) values
  ('00000000-0000-4000-8000-0000000000a1','00000000-0000-4000-8000-000000000046',1000,4102444800000,1,'e',1,
   null,2,null,7,'funded',5),
  ('00000000-0000-4000-8000-0000000000a2','00000000-0000-4000-8000-000000000046',1000,4102444800000,2,'e',2,
   11,2,99,null,null,null),
  ('00000000-0000-4000-8000-0000000000a3','00000000-0000-4000-8000-000000000046',1000,2000,3,'e',3,
   null,0,null,null,'funded',5);
"""])
        grants = """
select right(period_id::text,2)||' owed='||case when owed_since_ms is null then '-'
  when owed_since_ms > 1000000000000 then 'now' else owed_since_ms::text end||' attempts='||attempts||
  ' next='||coalesce(next_attempt_ms::text,'-')||' reported='||coalesce(reported_at_ms::text,'-')||
  ' answer='||coalesce(answer,'-') from period_grants order by period_id;
"""
        self.apply_schema()
        self.assertEqual("a1 owed=now attempts=0 next=- reported=- answer=funded\n"
                         "a2 owed=11 attempts=2 next=99 reported=- answer=-\n"
                         "a3 owed=- attempts=0 next=- reported=- answer=funded\n", command([*query, grants]))
        command([*query, "update period_grants set owed_since_ms = null where right(period_id::text,2) = 'a1';"])
        self.apply_schema()
        self.assertEqual("a1 owed=- attempts=0 next=- reported=- answer=funded\n"
                         "a2 owed=11 attempts=2 next=99 reported=- answer=-\n"
                         "a3 owed=- attempts=0 next=- reported=- answer=funded\n", command([*query, grants]))
        self.assertEqual("1", command([*query, """
select count(*) from schema_steps where step = 'period_grants_owed_for_ai_grant_starts';
"""]).strip())

    # A database from before the step holds a key, a grant, a code and tokens that name no scope, some of them in blanks
    # alone, and each has a neighbour that names one. An empty scope reads as nothing, so the rows are written before the
    # server that reads it so starts.
    def test_every_empty_scope_names_roadmap_and_gym_once_and_no_table_takes_an_empty_one_again(self):
        self.apply_schema()
        schema = lambda: re.sub(r"^\\(?:un)?restrict .+\n", "", command(["pg_dump", "--schema-only", "--dbname=" + self.database]),
                                flags=re.MULTILINE)
        fresh = schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        tables = ("mcp_keys", "oauth_grants", "oauth_codes", "oauth_tokens")
        command([*query, "delete from schema_steps where step = 'scopes_written_out';" + "".join(
            f"alter table {table} drop constraint {table}_scope_named, alter column scope set default '';" for table in tables)])
        command([*query, """
insert into users(id,email) values('00000000-0000-4000-8000-000000000051','scopes@example.invalid');
insert into oauth_clients(client_id,client_name,redirect_uris) values('empty','Claude','{}'),('named','Cursor','{}');
insert into mcp_keys(token_hash,user_id,name,scope,created_ms,revoked_ms) values
  ('empty','00000000-0000-4000-8000-000000000051','Laptop','',1,null),
  ('empty-revoked','00000000-0000-4000-8000-000000000051','Phone','',1,2),
  ('blank','00000000-0000-4000-8000-000000000051','Tablet',E' \\t\\n\\x0B\\f\\r ',1,null),
  ('named','00000000-0000-4000-8000-000000000051','Watch','gym:read',1,null);
insert into oauth_grants(user_id,client_id,scope,granted_ms) values
  ('00000000-0000-4000-8000-000000000051','empty','',1),
  ('00000000-0000-4000-8000-000000000051','named','roadmap:read',1);
insert into oauth_codes(code_hash,client_id,user_id,redirect_uri,code_challenge,resource,scope,expires_ms) values
  ('empty','empty','00000000-0000-4000-8000-000000000051','https://client.example/cb','c','https://api.example/mcp','',1),
  ('named','named','00000000-0000-4000-8000-000000000051','https://client.example/cb','c','https://api.example/mcp','gym:read',1);
insert into oauth_tokens(token_hash,refresh_hash,client_id,user_id,resource,scope,expires_ms,refresh_expires_ms,rotated_ms) values
  ('empty','empty-refresh','empty','00000000-0000-4000-8000-000000000051','https://api.example/mcp','',1,9000000000000,null),
  ('empty-spent','empty-spent-refresh','empty','00000000-0000-4000-8000-000000000051','https://api.example/mcp','',1,2,1),
  ('blank','blank-refresh','empty','00000000-0000-4000-8000-000000000051','https://api.example/mcp','  ',1,9000000000000,null),
  ('named','named-refresh','named','00000000-0000-4000-8000-000000000051','https://api.example/mcp','journal:read',1,9000000000000,null);
"""])
        everything = " union all ".join(f"select '{table} '||to_jsonb(t)::text from {table} t" for table in tables)
        rows = lambda: sorted(command([*query, everything]).splitlines())
        before = rows()
        unnamed = r'"scope": "(?: |\\t|\\n|\\u000b|\\f|\\r)*"'
        self.assertEqual(8, sum(bool(re.search(unnamed, row)) for row in before))

        written = self.apply_schema()

        self.assertEqual(["scopes: roadmap and gym written into 3 keys, 1 grants, 1 codes and 3 tokens whose scope was empty"],
                         written)
        named = '"scope": "roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete"'
        after = sorted(re.sub(unnamed, named, row) for row in before)
        self.assertEqual(after, rows())
        for table in tables:
            for scope in ("''", "'  '", "E'\\t\\n'"):
                with self.subTest(table=table, scope=scope):
                    self.assertRaisesRegex(RuntimeError, f"{table}_scope_named", command,
                                           [*query, f"update {table} set scope = {scope};"])

        self.assertEqual([], self.apply_schema())
        self.assertEqual(after, rows())
        self.assertEqual(fresh, schema())

    # An older schema keeps bindings under the table's former name and, applied over this one, puts that table back
    # empty: a rollback and a roll forward again. Every binding written under either name stays.
    def test_installation_bindings_written_under_either_table_name_survive_a_rollback_and_match_a_fresh_schema(self):
        self.apply_schema()
        schema = lambda: re.sub(r"^\\(?:un)?restrict .+\n", "", command(["pg_dump", "--schema-only", "--dbname=" + self.database]),
                                flags=re.MULTILINE)
        fresh = schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        older_schema = """
create table if not exists ai_budget_device_accounts (
  device_id   text primary key,
  account_id  text not null,
  bound_at_ms bigint not null
);
create index if not exists ai_budget_device_accounts_account on ai_budget_device_accounts (account_id);
"""
        command([*query, """
alter table ai_installation_accounts rename to ai_budget_device_accounts;
alter index ai_installation_accounts_pkey rename to ai_budget_device_accounts_pkey;
alter index ai_installation_accounts_account rename to ai_budget_device_accounts_account;
""" + older_schema + """
insert into ai_budget_device_accounts(device_id,account_id,bound_at_ms)
  values('installation_before','00000000-0000-4000-8000-000000000047',1);
"""])
        self.apply_schema()
        command([*query, """
insert into ai_installation_accounts(device_id,account_id,bound_at_ms)
  values('installation_between','00000000-0000-4000-8000-000000000048',2);
"""])
        command([*query, older_schema + """
insert into ai_budget_device_accounts(device_id,account_id,bound_at_ms)
  values('installation_after','00000000-0000-4000-8000-000000000049',3),
        ('installation_between','00000000-0000-4000-8000-000000000050',4);
"""])
        self.apply_schema()
        rolled_forward = self.snapshot()
        self.apply_schema()
        self.assertEqual(rolled_forward, self.snapshot())
        self.assertEqual(fresh, schema())
        self.assertEqual("""installation_after 00000000-0000-4000-8000-000000000049 3
installation_before 00000000-0000-4000-8000-000000000047 1
installation_between 00000000-0000-4000-8000-000000000048 2
old table: -
""", command([*query, """
select device_id||' '||account_id||' '||bound_at_ms from ai_installation_accounts
union all select 'old table: '||coalesce(to_regclass('ai_budget_device_accounts')::text, '-') order by 1;
"""]))

    def test_the_backends_ai_ledger_and_admission_rows_are_dropped_and_the_installations_beside_them_are_unchanged(self):
        self.apply_schema()
        schema = lambda: re.sub(r"^\\(?:un)?restrict .+\n", "", command(["pg_dump", "--schema-only", "--dbname=" + self.database]),
                                flags=re.MULTILINE)
        fresh = schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
create table ai_usage (id bigserial primary key, ts timestamptz not null default now(), user_id uuid,
  product text not null, operation text not null, model text not null, cost_nanos bigint);
create index ai_usage_user_ts on ai_usage (user_id, ts);
create table ai_budget_grants (id text primary key, account_id text not null, source text not null,
  funding_reference text not null, period_start_ms bigint not null, period_end_ms bigint not null,
  amount_nanos bigint not null, closed_at_ms bigint, unique (source, funding_reference));
create table ai_budget_balances (scope text not null, subject_key text not null, period_start_ms bigint not null,
  period_end_ms bigint not null, limit_nanos bigint not null, spent_nanos numeric not null default 0,
  primary key (scope, subject_key, period_start_ms));
create table ai_budget_reservations (id text primary key, subject_kind text not null, subject_id text not null,
  grant_id text references ai_budget_grants(id), amount_nanos bigint not null, state text not null);
create table ai_budget_alerts (id text primary key, scope text not null, subject_key text not null,
  threshold_percent int not null, next_attempt_ms bigint not null);
create table ai_installation_network_admissions (installation_id text not null references ai_installations(id),
  request_id text not null, expires_at_ms bigint not null, primary key (installation_id, request_id));
insert into ai_installations(id,token_digest,created_at_ms) values ('installation_kept',repeat('a',64),1);
insert into ai_installation_accounts(device_id,account_id,bound_at_ms)
  values ('installation_kept','00000000-0000-4000-8000-0000000000e2',2);
insert into ai_installation_network_limits(network_digest,expires_at_ms,count) values (repeat('b',64),3,1);
insert into ai_installation_network_admissions values ('installation_kept','request',3);
insert into ai_usage(user_id,product,operation,model,cost_nanos)
  values ('00000000-0000-4000-8000-0000000000e2','gym','coach','model',1);
insert into ai_budget_grants(id,account_id,source,funding_reference,period_start_ms,period_end_ms,amount_nanos)
  values ('grant','00000000-0000-4000-8000-0000000000e2','subscription','period',0,1,7000000000);
insert into ai_budget_balances(scope,subject_key,period_start_ms,period_end_ms,limit_nanos) values ('free_day','pool',0,1,5);
insert into ai_budget_reservations values ('hold','account','00000000-0000-4000-8000-0000000000e2','grant',1,'settled');
insert into ai_budget_alerts values ('alert','free_day','pool',50,0);
"""])
        retired = """
select relname from pg_class where relnamespace='public'::regnamespace and relkind='r' and relname in
  ('ai_usage','ai_budget_grants','ai_budget_balances','ai_budget_reservations','ai_budget_alerts',
   'ai_installation_network_admissions')
order by 1;
"""
        self.assertEqual(6, len(command([*query, retired]).splitlines()))
        kept_rows = """
select 'installation '||to_jsonb(t)::text from ai_installations t
union all select 'binding '||to_jsonb(t)::text from ai_installation_accounts t
union all select 'limit '||to_jsonb(t)::text from ai_installation_network_limits t
order by 1;
"""
        before = command([*query, kept_rows])
        self.assertEqual(3, len(before.splitlines()))
        migrated = None
        for attempt in (1, 2):
            with self.subTest(attempt=attempt):
                self.apply_schema()
                self.assertEqual("", command([*query, retired]))
                self.assertEqual(before, command([*query, kept_rows]))
                self.assertEqual(fresh, schema())
                migrated = migrated or self.snapshot()
                self.assertEqual(migrated, self.snapshot())

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--maintenance-db", default=SchemaReapplicationTest.maintenance)
    arguments, remaining = parser.parse_known_args()
    SchemaReapplicationTest.maintenance = arguments.maintenance_db
    unittest.main(argv=[__file__, *remaining])
