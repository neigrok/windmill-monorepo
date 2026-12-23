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


SCHEMA = Path(__file__).resolve().parents[2] / "db/schema.sql"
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

    def apply_schema(self):
        command(["psql", self.database, "-Xq", "-v", "ON_ERROR_STOP=1", "-f", str(SCHEMA)])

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

    def test_every_address_a_session_stored_is_blanked_and_the_rest_of_its_row_is_unchanged(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
insert into users(id,email) values('00000000-0000-4000-8000-0000000000a1','signed-in@example.invalid');
insert into sessions(token_hash,user_id,expires_ms,user_agent,ip,last_seen_ms) values
  ('session-with-address','00000000-0000-4000-8000-0000000000a1',9000000000000,'Firefox/128','203.0.113.7',1),
  ('session-without-address','00000000-0000-4000-8000-0000000000a1',9000000000000,'iPhone','',2);
"""])
        addresses = "select token_hash||' ip='||ip from sessions order by token_hash;"
        kept_rows = "select (to_jsonb(t)-'ip')::text from sessions t order by token_hash;"
        self.assertEqual("session-with-address ip=203.0.113.7\nsession-without-address ip=\n",
                         command([*query, addresses]))
        before = command([*query, kept_rows])
        self.assertEqual(2, len(before.splitlines()))
        for attempt in (1, 2):
            with self.subTest(attempt=attempt):
                self.apply_schema()
                self.assertEqual("session-with-address ip=\nsession-without-address ip=\n", command([*query, addresses]))
                self.assertEqual(before, command([*query, kept_rows]))

    def test_an_owed_calls_table_of_the_image_before_the_fence_takes_its_kind_once_and_keeps_its_rows(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        check = "select pg_get_constraintdef(oid) from pg_constraint where conname='owed_roadmap_calls_kind_check';"
        fresh = command([*query, check])
        command([*query, """
alter table owed_roadmap_calls drop constraint owed_roadmap_calls_kind_check,
  add constraint owed_roadmap_calls_kind_check
  check (kind in ('put-account', 'erase-account', 'revoke-credential', 'plant-signup-fork'));
insert into owed_roadmap_calls(kind,target,body,next_at_ms) values('plant-signup-fork',
  '00000000-0000-4000-8000-000000000046/t_0000000000000001',
  '{"account":"00000000-0000-4000-8000-000000000046","source":"t_0000000000000001"}',15000);
"""])

        self.apply_schema()
        command([*query, "insert into owed_roadmap_calls(kind,target,next_at_ms) "
                         "values('release-fence','00000000-0000-4000-8000-000000000046',0);"])

        self.assertEqual(fresh, command([*query, check]))
        self.assertEqual(command([*query, "select kind||' '||target from owed_roadmap_calls order by id;"]),
                         "plant-signup-fork 00000000-0000-4000-8000-000000000046/t_0000000000000001\n"
                         "release-fence 00000000-0000-4000-8000-000000000046\n")

        upgraded = self.snapshot()
        self.apply_schema()
        self.assertEqual(upgraded, self.snapshot())

    def test_a_name_an_image_before_the_order_owed_is_given_one_order_once(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
insert into owed_roadmap_calls(kind,target,body,next_at_ms,version) values
  ('put-account','00000000-0000-4000-8000-000000000047','{"name":"John Doe"}',0,3),
  ('put-account','00000000-0000-4000-8000-000000000048','{"name":"Jane Doe","order":7}',0,5);
select setval('roadmap_name_orders', 100);
"""])
        owed = "select body||' version='||version from owed_roadmap_calls where kind='put-account' order by target;"

        self.apply_schema()
        given = command([*query, owed])
        upgraded = self.snapshot()
        self.apply_schema()

        self.assertEqual(given, '{"name": "John Doe", "order": 101} version=4\n{"name":"Jane Doe","order":7} version=5\n')
        self.assertEqual(given, command([*query, owed]))
        self.assertEqual(upgraded, self.snapshot())

    def test_load_upgrade_preserves_signed_zero_and_absence_and_has_stable_finite_cent_checks(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
insert into users(id,email) values('00000000-0000-4000-8000-000000000043','loads@example.invalid');
insert into gym_routines(id,user_id,name,position) values('routine-load-schema','00000000-0000-4000-8000-000000000043','Fixture',0);
insert into gym_routine_entries(routine_id,position,exercise_id) values('routine-load-schema',1,'bench-press');
insert into gym_routine_entry_sets(routine_id,position,set_index,reps,weight_kg)
  values('routine-load-schema',1,1,8,-500),('routine-load-schema',1,2,8,0),('routine-load-schema',1,3,8,null);
insert into gym_sessions(id,user_id,started_at) values('session-load-schema','00000000-0000-4000-8000-000000000043',to_timestamp(1));
insert into gym_sets(id,session_id,user_id,exercise_id,set_number,weight_kg,reps,completed_at)
  values('set-load-schema','session-load-schema','00000000-0000-4000-8000-000000000043','bench-press',1,500,1,to_timestamp(2));
insert into gym_set_revisions(set_id,session_id,user_id,exercise_id,set_number,weight_kg,reps,note,completed_at)
  select id,session_id,user_id,exercise_id,set_number,-500,reps,note,completed_at from gym_sets where id='set-load-schema';
set constraints all immediate;
alter table gym_routine_entry_sets drop constraint gym_routine_entry_sets_load_finite_cent,
  alter column weight_kg type numeric(6,2), add check(weight_kg between -500 and 500);
alter table gym_sets drop constraint gym_sets_load_finite_cent,
  alter column weight_kg type numeric(6,2), add check(weight_kg between -500 and 500);
alter table gym_set_revisions alter column weight_kg type numeric(6,2);
"""])
        self.apply_schema()
        before = self.snapshot()
        self.apply_schema()
        self.assertEqual(before, self.snapshot())
        self.assertEqual(command([*query, """
select string_agg(relname||':'||atttypmod,',' order by relname)
from pg_attribute join pg_class on pg_class.oid=attrelid
where relname in ('gym_routine_entry_sets','gym_sets','gym_set_revisions') and attname='weight_kg';
"""]).strip(), "gym_routine_entry_sets:-1,gym_set_revisions:-1,gym_sets:-1")
        self.assertEqual(command([*query, """
select (select weight_kg=-500 from gym_routine_entry_sets where routine_id='routine-load-schema' and set_index=1)
  and (select weight_kg=0 from gym_routine_entry_sets where routine_id='routine-load-schema' and set_index=2)
  and (select weight_kg is null from gym_routine_entry_sets where routine_id='routine-load-schema' and set_index=3)
  and (select weight_kg=500 from gym_sets where id='set-load-schema')
  and (select weight_kg=-500 from gym_set_revisions where set_id='set-load-schema');
"""]).strip(), "t")
        command([*query, """
do $$
declare relation text; sample text;
begin
  foreach relation in array array['gym_routine_entry_sets','gym_sets'] loop
    foreach sample in array array['501','-501','0','0.1','35333333333333.34','1.7976931348623157e308','-1.7976931348623157e308'] loop
      execute format('update %I set weight_kg=$1',relation) using sample::numeric;
    end loop;
    foreach sample in array array['NaN','Infinity','-Infinity','0.001','-0.001'] loop
      begin
        execute format('update %I set weight_kg=$1',relation) using sample::numeric;
        raise exception 'invalid live load was accepted';
      exception when check_violation then null; end;
    end loop;
  end loop;
end $$;
update gym_routine_entry_sets set weight_kg=null where routine_id='routine-load-schema' and set_index=3;
update gym_set_revisions set weight_kg=1.001 where set_id='set-load-schema';
"""])

    def test_other_equipment_upgrade_keeps_legacy_metadata_and_signed_history(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
alter table gym_exercises drop constraint gym_exercises_equipment_check,
  add constraint gym_exercises_equipment_check check (equipment in ('barbell','dumbbell','machine','cable','bodyweight','kettlebell'));
alter table gym_exercise_names drop constraint gym_exercise_names_equipment_check,
  add constraint gym_exercise_names_equipment_check check (equipment in ('barbell','dumbbell','machine','cable','bodyweight','kettlebell'));
insert into users(id,email) values('00000000-0000-4000-8000-000000000042','equipment@example.invalid');
insert into gym_exercises(id,name,pattern,equipment,created_by)
  select 'legacy-'||equipment,equipment,'pull',equipment,'00000000-0000-4000-8000-000000000042'
  from unnest(array['barbell','dumbbell','machine','cable','bodyweight','kettlebell']) equipment;
insert into gym_exercise_names(user_id,exercise_id,equipment,load_count)
  values('00000000-0000-4000-8000-000000000042','dumbbell-row','dumbbell',1);
insert into gym_sessions(id,user_id,started_at)
  values('equipment-session','00000000-0000-4000-8000-000000000042',now());
insert into gym_sets(id,user_id,session_id,exercise_id,set_number,weight_kg,reps,completed_at)
  values('equipment-set','00000000-0000-4000-8000-000000000042','equipment-session','legacy-bodyweight',1,-12.5,8,now());
"""])
        legacy = """
select jsonb_build_object(
  'exercises', (select jsonb_agg(to_jsonb(t) order by id) from gym_exercises t where created_by='00000000-0000-4000-8000-000000000042'),
  'overrides', (select jsonb_agg(to_jsonb(t) order by exercise_id) from gym_exercise_names t where user_id='00000000-0000-4000-8000-000000000042'),
  'sets', (select jsonb_agg(to_jsonb(t) order by id) from gym_sets t where user_id='00000000-0000-4000-8000-000000000042')
)::text;
"""
        before = command([*query, legacy])
        self.apply_schema()
        self.assertEqual(before, command([*query, legacy]))
        command([*query, """
insert into gym_exercises(id,name,pattern,equipment,created_by)
  values('explicit-other','Other fixture','pull','other','00000000-0000-4000-8000-000000000042');
insert into gym_exercise_names(user_id,exercise_id,equipment)
  values('00000000-0000-4000-8000-000000000042','pull-up','other');
do $$ begin
  begin
    update gym_exercises set equipment='unknown' where id='explicit-other';
    raise exception 'unknown custom equipment was accepted';
  exception when check_violation then null; end;
  begin
    update gym_exercise_names set equipment='unknown' where exercise_id='pull-up';
    raise exception 'unknown seed equipment was accepted';
  exception when check_violation then null; end;
end $$;
"""])
        self.assertEqual("other\nother\n", command([*query, """
select equipment from gym_exercises where id='explicit-other'
union all select equipment from gym_exercise_names where exercise_id='pull-up';
"""]))
        upgraded_rows = command([*query, legacy])
        upgraded_constraints = command([*query, CATALOG])
        self.apply_schema()
        self.assertEqual(upgraded_rows, command([*query, legacy]))
        self.assertEqual(upgraded_constraints, command([*query, CATALOG]))

    def test_cutover_copies_are_removed_without_changing_live_rows(self):
        self.apply_schema()
        command(["psql", self.database, "-Xq", "-v", "ON_ERROR_STOP=1", "-c", """
insert into users(id,email,name) values('00000000-0000-4000-8000-000000000041','purge@example.invalid','Purge fixture');
insert into journal_page(user_id,day,body,mood,energy,seq,body_rev)
  values('00000000-0000-4000-8000-000000000041','2026-10-01','Current page',3,2,2,2);
insert into journal_page_revision(user_id,day,body,engine_rev)
  values('00000000-0000-4000-8000-000000000041','2026-10-01','Retained revision',1);
alter table journal_page_revision add column migration_id bigint;
update journal_page_revision set migration_id=1;
create unique index journal_page_revision_migration_id on journal_page_revision(user_id,migration_id);
create function journal_sync_revision_identity_immutable() returns trigger language plpgsql as $$
begin raise exception 'immutable'; end $$;
create trigger journal_sync_revision_identity_immutable before update on journal_page_revision
  for each row execute function journal_sync_revision_identity_immutable();
insert into gym_routines(id,user_id,name,position) values
  ('purge-routine','00000000-0000-4000-8000-000000000041','Current routine',0);
insert into gym_sessions(id,user_id,routine_id,started_at) values
  ('purge-session','00000000-0000-4000-8000-000000000041','purge-routine',now());
create table gym_sync_adoptions(user_id uuid primary key references users(id), frozen_source jsonb);
insert into gym_sync_adoptions select id,'{"notes":"Frozen gym copy"}'::jsonb from users;
create table journal_sync_adoptions(user_id uuid primary key references users(id), frozen_input jsonb);
insert into journal_sync_adoptions select id,'{"body":"Frozen journal copy"}'::jsonb from users;
create table gym_sync_metadata_upgrade_runs(version integer primary key, roster jsonb);
insert into gym_sync_metadata_upgrade_runs values(5,'["account"]');
create table gym_sync_metadata_upgrades(user_id uuid references users(id),
  version integer references gym_sync_metadata_upgrade_runs(version), frozen_source jsonb, result jsonb);
insert into gym_sync_metadata_upgrades select id,5,'{"body":"Frozen metadata copy"}','{}' from users;
"""])
        live_rows = """
select to_jsonb(t)::text from users t order by id;
select to_jsonb(t)::text from journal_page t order by user_id,day;
select (to_jsonb(t)-'migration_id')::text from journal_page_revision t order by user_id,engine_rev;
select to_jsonb(t)::text from gym_routines t order by id;
select to_jsonb(t)::text from gym_sessions t order by id;
select to_jsonb(t)::text from sync_meta t;
"""
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        before = command([*query, live_rows])
        for attempt in (1, 2):
            with self.subTest(attempt=attempt):
                self.apply_schema()
                self.assertEqual(before, command([*query, live_rows]))
                self.assertEqual("0\n", command([*query, """
select count(*) from (
  select tablename as name from pg_tables where schemaname='public' and tablename in
    ('gym_sync_adoptions','journal_sync_adoptions','gym_sync_metadata_upgrade_runs','gym_sync_metadata_upgrades')
  union all select tgname from pg_trigger where tgname in
    ('gym_session_routine_identity','journal_sync_revision_identity_immutable')
  union all select proname from pg_proc where proname in
    ('gym_preserve_routine_identity','journal_sync_revision_identity_immutable')
  union all select column_name from information_schema.columns where table_schema='public'
    and table_name='journal_page_revision' and column_name='migration_id'
) retired;
"""]))

    def test_retired_tree_columns_are_dropped_and_the_rest_of_their_rows_is_unchanged(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        columns = """
select table_name||'.'||column_name||' '||data_type||' '||is_nullable||' '||coalesce(column_default,'-')
from information_schema.columns where table_schema='public' and table_name in ('tree_nodes','tree_kinds')
order by table_name, ordinal_position;
"""
        fresh_columns = command([*query, columns])
        self.assertNotRegex(fresh_columns, r"pos_|cross_branch")
        command([*query, """
alter table tree_nodes add column pos_x double precision, add column pos_y double precision,
  add column pos_hlc text not null default '';
alter table tree_kinds add column cross_branch_exempt boolean not null default false,
  add column cross_branch_exempt_hlc text not null default '';
insert into trees(id,title,title_hlc,visibility,head_seq) values('t_00000000000000d1','Retired columns','1:0:old','unlisted',7);
insert into tree_nodes(tree_id,node_id,created_hlc,deleted_hlc,label,label_hlc,icon,icon_hlc,color,color_hlc,ord,ord_hlc,
  pos_x,pos_y,pos_hlc,status,status_hlc,description,description_hlc,links,links_hlc,opens,opens_hlc,present) values
  ('t_00000000000000d1','hull','1:0:old','','Hull','2:0:old','anchor','1:0:old','sky','1:0:old','a0','3:0:old',
   3.5,-4,'5:0:old','complete','4:0:old','Keel first','6:0:old','[{"url":"https://example.invalid","label":"Plan"}]','7:0:old','t_00000000000000d2','8:0:old',true),
  ('t_00000000000000d1','mast','1:0:old','9:0:old','Mast','1:0:old','','','terracotta','1:0:old','','',
   null,null,'',null,'','','','[]','','','',false);
insert into tree_kinds(tree_id,kind_id,created_hlc,deleted_hlc,hue,hue_hlc,label,label_hlc,description,description_hlc,
  cross_branch_exempt,cross_branch_exempt_hlc,rank,rank_hlc) values
  ('t_00000000000000d1','drill','1:0:old','','gold','1:0:old','Drill','2:0:old','Reps','3:0:old',true,'4:0:old',1.5,'5:0:old'),
  ('t_00000000000000d1','read','1:0:old','','olive','1:0:old','Read','1:0:old','','',false,'',0,'1:0:old');
"""])
        retired = """
select table_name||'.'||column_name from information_schema.columns where table_schema='public'
  and ((table_name='tree_nodes' and column_name in ('pos_x','pos_y','pos_hlc'))
    or (table_name='tree_kinds' and column_name in ('cross_branch_exempt','cross_branch_exempt_hlc')))
order by 1;
"""
        self.assertEqual("tree_kinds.cross_branch_exempt\ntree_kinds.cross_branch_exempt_hlc\n"
                         "tree_nodes.pos_hlc\ntree_nodes.pos_x\ntree_nodes.pos_y\n", command([*query, retired]))
        self.assertEqual("3.5|-4|5:0:old|t|4:0:old\n", command([*query, """
select n.pos_x, n.pos_y, n.pos_hlc, k.cross_branch_exempt, k.cross_branch_exempt_hlc
from tree_nodes n join tree_kinds k on k.tree_id=n.tree_id where n.node_id='hull' and k.kind_id='drill';
"""]))
        kept_rows = """
select 'tree '||to_jsonb(t)::text from trees t where id='t_00000000000000d1'
union all select 'node '||(to_jsonb(t)-array['pos_x','pos_y','pos_hlc'])::text from tree_nodes t
  where tree_id='t_00000000000000d1'
union all select 'kind '||(to_jsonb(t)-array['cross_branch_exempt','cross_branch_exempt_hlc'])::text from tree_kinds t
  where tree_id='t_00000000000000d1'
order by 1;
"""
        before = command([*query, kept_rows])
        self.assertEqual(5, len(before.splitlines()))
        migrated = None
        for attempt in (1, 2):
            with self.subTest(attempt=attempt):
                self.apply_schema()
                self.assertEqual("", command([*query, retired]))
                self.assertEqual(before, command([*query, kept_rows]))
                self.assertEqual(fresh_columns, command([*query, columns]))
                migrated = migrated or self.snapshot()
                self.assertEqual(migrated, self.snapshot())

    def test_the_server_coachs_conversations_and_tending_runs_are_dropped_and_the_rows_beside_them_are_unchanged(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
create table gym_ask_threads (id text primary key, user_id uuid not null references users(id) on delete cascade,
  title text not null, created_at timestamptz not null, asked_at timestamptz not null);
create index gym_ask_threads_user on gym_ask_threads (user_id, asked_at desc);
create index gym_ask_threads_page on gym_ask_threads (user_id, asked_at desc, id desc);
create table gym_ask_turns (thread_id text not null references gym_ask_threads(id) on delete cascade,
  position int not null check (position >= 1), user_id uuid not null references users(id) on delete cascade,
  from_lifter boolean not null, text text not null, said_at timestamptz not null, receipt jsonb, generation_id text,
  results jsonb, request_id text, status text not null default 'completed', attachments jsonb,
  primary key (thread_id, position));
create index gym_ask_turns_user on gym_ask_turns (user_id);
create table gym_ask_generations (id text primary key,
  thread_id text not null references gym_ask_threads(id) on delete cascade,
  user_id uuid not null references users(id) on delete cascade, request_id text not null, payload jsonb not null,
  operation jsonb, created_at timestamptz not null default now(), stop_requested boolean not null default false,
  unique (thread_id, request_id));
create table gym_ask_attachments (id text primary key, user_id uuid not null references users(id) on delete cascade,
  thread_id text not null, linked_thread_id text references gym_ask_threads(id) on delete cascade,
  media_type text not null, width int not null, height int not null, data bytea not null,
  created_at timestamptz not null default now());
create table gym_ask_deleted_threads (id text primary key, user_id uuid not null references users(id) on delete cascade,
  deleted_at timestamptz not null default now());
create table tend_runs (id text primary key, tree_id text not null, user_id uuid not null, prompt text not null,
  status text not null default 'running', refusal text not null default '', summary text not null default '',
  detail text not null default '', edits int not null default 0, seq_from bigint not null default 0,
  seq_to bigint not null default 0, started_at bigint not null default 0, finished_at bigint not null default 0,
  created_node_ids jsonb not null default '[]', created_at timestamptz not null default now());
create index tend_runs_user_started on tend_runs (user_id, started_at);
alter table gym_proposals add constraint gym_proposals_thread_id_fkey
  foreign key (thread_id) references gym_ask_threads(id) deferrable initially deferred;
insert into users(id,email,name) values('00000000-0000-4000-8000-0000000000e1','ask@example.invalid','Ask fixture');
insert into gym_routines(id,user_id,name,position) values
  ('ask-routine','00000000-0000-4000-8000-0000000000e1','Day A',0);
insert into gym_ask_threads values('thr_ask','00000000-0000-4000-8000-0000000000e1','Squat form',now(),now());
insert into gym_ask_turns(thread_id,position,user_id,from_lifter,text,said_at) values
  ('thr_ask',1,'00000000-0000-4000-8000-0000000000e1',true,'How deep?',now()),
  ('thr_ask',2,'00000000-0000-4000-8000-0000000000e1',false,'Below parallel.',now());
insert into gym_ask_generations(id,thread_id,user_id,request_id,payload) values
  ('gen_ask','thr_ask','00000000-0000-4000-8000-0000000000e1','req_ask','{}');
insert into gym_ask_attachments(id,user_id,thread_id,linked_thread_id,media_type,width,height,data) values
  ('att_ask','00000000-0000-4000-8000-0000000000e1','thr_ask','thr_ask','image/png',1,1,'\\x89');
insert into gym_ask_deleted_threads(id,user_id) values('thr_gone','00000000-0000-4000-8000-0000000000e1');
insert into tend_runs(id,tree_id,user_id,prompt,status) values
  ('run_ask','t_00000000000000e1','00000000-0000-4000-8000-0000000000e1','Add a step','done');
insert into gym_proposals(id,routine_id,user_id,intent,base_revision,base_name,proposed_name,state,door,created_at,
  thread_id) values('prop_ask','ask-routine','00000000-0000-4000-8000-0000000000e1','revise',1,'Day A','Day A',
  'pending','ask',now(),'thr_ask');
"""])
        retired = """
select relname from pg_class where relnamespace='public'::regnamespace and relname in
  ('gym_ask_threads','gym_ask_turns','gym_ask_generations','gym_ask_attachments','gym_ask_deleted_threads','tend_runs')
union all select conname from pg_constraint where conname='gym_proposals_thread_id_fkey'
order by 1;
"""
        self.assertEqual(7, len(command([*query, retired]).splitlines()))
        kept_rows = """
select 'user '||to_jsonb(t)::text from users t where id='00000000-0000-4000-8000-0000000000e1'
union all select 'routine '||to_jsonb(t)::text from gym_routines t where id='ask-routine'
union all select 'proposal '||to_jsonb(t)::text from gym_proposals t where id='prop_ask'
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
                migrated = migrated or self.snapshot()
                self.assertEqual(migrated, self.snapshot())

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

    def test_trees_stored_before_subtrees_become_roots_once_and_keep_every_other_column(self):
        self.apply_schema()
        query = ["psql", self.database, "-XAtq", "-v", "ON_ERROR_STOP=1", "-c"]
        command([*query, """
drop trigger trees_place on trees;
drop trigger trees_place_fixed on trees;
drop function trees_place();
drop function trees_place_fixed();
drop index trees_parent_step;
alter table trees drop column parent_tree, drop column parent_step, drop column root_tree, drop column depth;
insert into trees(id,owner_id,title,title_hlc,visibility,head_seq) values
  ('t_00000000000000a1','00000000-0000-4000-8000-000000000044','Standing','1:0:old','unlisted',3),
  ('t_00000000000000a2',null,'Nobody''s','','public',0);
insert into trees(id,owner_id,title,deleted_at) values
  ('t_00000000000000a3','00000000-0000-4000-8000-000000000044','Deleted',now());
"""])
        kept = """
select (to_jsonb(t)-array['parent_tree','parent_step','root_tree','depth'])::text from trees t order by id;
"""
        places = """
select id||' '||coalesce(parent_tree,'-')||' '||coalesce(parent_step,'-')||' '||root_tree||' '||depth from trees order by id;
"""
        before = command([*query, kept])
        self.assertEqual(4, len(before.splitlines()))
        migrated = None
        for attempt in (1, 2):
            with self.subTest(attempt=attempt):
                self.apply_schema()
                self.assertEqual(before, command([*query, kept]))
                self.assertEqual("t_00000000000000a1 - - t_00000000000000a1 0\n"
                                 "t_00000000000000a2 - - t_00000000000000a2 0\n"
                                 "t_00000000000000a3 - - t_00000000000000a3 0\n"
                                 "t_9e407a96b5330ebe - - t_9e407a96b5330ebe 0\n", command([*query, places]))
                migrated = migrated or self.snapshot()
                self.assertEqual(migrated, self.snapshot())
        with self.assertRaisesRegex(RuntimeError, "written once"):
            command([*query, "update trees set depth = 1 where id = 't_00000000000000a1'"])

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
