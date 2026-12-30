-- What windmill_analytics_reader may do in the backend's database (docs/foundation/analytics-service.md §3.2): call the
-- functions in the schema analytics_reader, which return counts and nothing else. provision.sh applies this file in one
-- transaction, as the backend's role, each time analytics-db provisions the reader, with the psql variable `zone`: the
-- owner's time zone, a name pg_timezone_names holds. Every statement can run again. Each grant and revoke is read from
-- the catalog and issued only where it changes something, so a run with nothing to change rewrites no table's,
-- column's, schema's or the database's privileges. Each function is replaced in place, keeping its identity, so a run
-- beside a reading never fails the reading. A PL/pgSQL body holds no dependency on a column, so a backend migration
-- that drops or renames one still applies, and the function that reads it fails until this file reads it again.

-- The definer owns the functions and reads, through them alone, the columns granted to it below. It cannot sign in.
select 'create role windmill_analytics_definer'
where not exists (select from pg_roles where rolname = 'windmill_analytics_definer') \gexec
alter role windmill_analytics_definer with nologin nosuperuser nocreatedb nocreaterole noreplication nobypassrls;

-- The reader holds at most two sessions. Each starts under these limits, which a session may change for itself; the
-- lock_timeout each function sets holds whatever the session set.
alter role windmill_analytics_reader with connection limit 2;
alter role windmill_analytics_reader set statement_timeout = '5s';
alter role windmill_analytics_reader set lock_timeout = '1s';
alter role windmill_analytics_reader set idle_in_transaction_session_timeout = '10s';

-- Neither role holds a privilege on a whole table, view or sequence. Revoking one revokes it on each column too.
select format('revoke %s on %s %s from %s', grant_.privilege_type,
              case class.relkind when 'S' then 'sequence' else 'table' end, class.oid::regclass, grant_.grantee::regrole)
from pg_class class, aclexplode(class.relacl) as grant_
where grant_.grantee in ('windmill_analytics_definer'::regrole, 'windmill_analytics_reader'::regrole) \gexec

-- The definer reads these columns, and neither role holds any other privilege on a column.
with wanted (relation, column_name) as (
  values ('public.users'::regclass, 'created_at'::name),
         ('public.events'::regclass, 'id'::name), ('public.events'::regclass, 'ts'::name),
         ('public.events'::regclass, 'name'::name), ('public.events'::regclass, 'user_id'::name),
         ('public.events'::regclass, 'server_key'::name),
         ('public.account_entitlements'::regclass, 'production_access_until'::name),
         ('public.period_grants'::regclass, 'period_start_ms'::name),
         ('public.period_grants'::regclass, 'refunded_at_ms'::name),
         ('public.feedback'::regclass, 'ts'::name), ('public.feedback'::regclass, 'context'::name)
), held as (
  select attribute.attrelid::regclass as relation, attribute.attname as column_name, grant_.grantee,
         grant_.privilege_type,
         grant_.grantee = 'windmill_analytics_definer'::regrole and grant_.privilege_type = 'SELECT'
           and not grant_.is_grantable and (attribute.attrelid::regclass, attribute.attname) in (select * from wanted)
           as kept
  from pg_attribute attribute, aclexplode(attribute.attacl) as grant_
  where grant_.grantee in ('windmill_analytics_definer'::regrole, 'windmill_analytics_reader'::regrole)
    and not attribute.attisdropped
)
select statement from (
  select 1 as step, format('revoke %s (%I) on table %s from %s', privilege_type, column_name, relation,
                           grantee::regrole) as statement
  from held where not kept
  union all
  select 2, format('grant select (%I) on table %s to windmill_analytics_definer', column_name, relation)
  from wanted where (relation, column_name) not in (select relation, column_name from held where kept)
) as statements order by step \gexec

-- The reader connects to this database and does nothing else in it, and no role makes a temporary table here but the
-- backend's, which owns the database and keeps TEMPORARY with it.
select statement from (
  select 1 as step, format('revoke %s on database %I from %s', grant_.privilege_type, database.datname,
                           case grant_.grantee when 0 then 'public' else grant_.grantee::regrole::text end) as statement
  from pg_database database, aclexplode(coalesce(database.datacl, acldefault('d', database.datdba))) as grant_
  where database.datname = current_database()
    and (grant_.grantee = 'windmill_analytics_reader'::regrole and (grant_.privilege_type <> 'CONNECT' or grant_.is_grantable)
         or grant_.grantee = 0 and grant_.privilege_type = 'TEMPORARY')
  union all
  select 2, format('grant connect on database %I to windmill_analytics_reader', database.datname)
  from pg_database database
  where database.datname = current_database() and not exists (
    select from aclexplode(database.datacl) as grant_
    where grant_.grantee = 'windmill_analytics_reader'::regrole and grant_.privilege_type = 'CONNECT'
      and not grant_.is_grantable)
) as statements order by step \gexec

-- No role but the backend's takes an advisory lock here, where the backend takes its own, or writes a large object:
-- every role may otherwise, through PUBLIC, and the reader is one.
select format('revoke execute on function %s from public', proc.oid::regprocedure)
from pg_proc proc
where proc.pronamespace = 'pg_catalog'::regnamespace
  and (proc.proname like 'pg\_advisory\_%' or proc.proname like 'pg\_try\_advisory\_%'
       or proc.proname in ('lo_create', 'lo_creat', 'lo_from_bytea', 'lo_put', 'lowrite', 'lo_import', 'lo_open'))
  and exists (select from aclexplode(coalesce(proc.proacl, acldefault('f', proc.proowner))) as grant_
              where grant_.grantee = 0) \gexec

-- The definer owns the schema, and the reader uses it and does nothing else in it.
create schema if not exists analytics_reader authorization windmill_analytics_definer;
select 'alter schema analytics_reader owner to windmill_analytics_definer'
from pg_namespace where nspname = 'analytics_reader' and nspowner <> 'windmill_analytics_definer'::regrole \gexec
select statement from (
  select 1 as step, format('revoke %s on schema analytics_reader from %s', grant_.privilege_type,
                           case grant_.grantee when 0 then 'public' else grant_.grantee::regrole::text end) as statement
  from pg_namespace namespace, aclexplode(namespace.nspacl) as grant_
  where namespace.nspname = 'analytics_reader' and grant_.grantee <> namespace.nspowner
    and not (grant_.grantee = 'windmill_analytics_reader'::regrole and grant_.privilege_type = 'USAGE'
             and not grant_.is_grantable)
  union all
  select 2, 'grant usage on schema analytics_reader to windmill_analytics_reader'
  from pg_namespace namespace
  where namespace.nspname = 'analytics_reader' and not exists (
    select from aclexplode(namespace.nspacl) as grant_
    where grant_.grantee = 'windmill_analytics_reader'::regrole and grant_.privilege_type = 'USAGE'
      and not grant_.is_grantable)
) as statements order by step \gexec

-- The schema holds the functions below and no other: one no longer defined here is dropped. The definer owns them,
-- whoever made them, as a restore leaves them its own role's, and replaces each in place. Each runs as the definer,
-- with a search_path no caller can change, names every table by its schema, waits at most a second for a lock whatever
-- its caller set, and runs in the owner's time zone, so a day runs from its midnight to the next there.
select format('drop function %s', oid::regprocedure) from pg_proc
where pronamespace = 'analytics_reader'::regnamespace
  and format('%s(%s)', proname, oidvectortypes(proargtypes)) not in (
    'accounts_created(date)', 'accounts_active(date, text[])', 'events_cursor(timestamp with time zone)',
    'events_counted(bigint, bigint, text[])', 'one_paying()', 'one_periods_started(date)',
    'one_periods_refunded(date)', 'feedback_kept(date)') \gexec
select format('alter function %s owner to windmill_analytics_definer', oid::regprocedure) from pg_proc
where pronamespace = 'analytics_reader'::regnamespace and proowner <> 'windmill_analytics_definer'::regrole \gexec
set local role windmill_analytics_definer;

-- Accounts created on day.
create or replace function analytics_reader.accounts_created(day date) returns bigint
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return (select count(*) from public.users where created_at >= day::timestamptz and created_at < (day + 1)::timestamptz);
end $$;

-- Accounts that recorded an event named in event_names on day, each counted once: an account id leaves this function
-- only as part of that count.
create or replace function analytics_reader.accounts_active(day date, event_names text[]) returns bigint
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return (select count(distinct user_id) from public.events
          where ts >= day::timestamptz and ts < (day + 1)::timestamptz and name = any (event_names));
end $$;

-- The highest id of an event a client recorded before the minute before_at falls in, or 0: how far a cursor over events
-- may move. It tells an event's time to the minute, never finer. The server's own events are passed by: one it records
-- late in a long transaction takes that transaction's start as its time, and could carry the cursor past a client's
-- event not yet committed.
create or replace function analytics_reader.events_cursor(before_at timestamptz) returns bigint
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return (select coalesce(max(id), 0) from public.events
          where ts < date_trunc('minute', before_at) and server_key is null);
end $$;

-- For each name in event_names with an event past after_id and through through_id, its count, in one scan of the step.
create or replace function analytics_reader.events_counted(after_id bigint, through_id bigint, event_names text[])
returns table (name text, counted bigint)
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return query select event.name, count(*) from public.events event
               where event.id > after_id and event.id <= through_id and event.name = any (event_names)
               group by event.name;
end $$;

-- Accounts whose production access holds now; access holds until its epoch millisecond.
create or replace function analytics_reader.one_paying() returns bigint
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return (select count(*) from public.account_entitlements
          where production_access_until > extract(epoch from now()) * 1000);
end $$;

-- Paid production periods that started on day.
create or replace function analytics_reader.one_periods_started(day date) returns bigint
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return (select count(*) from public.period_grants
          where period_start_ms >= extract(epoch from day::timestamptz) * 1000
            and period_start_ms < extract(epoch from (day + 1)::timestamptz) * 1000);
end $$;

-- Paid production periods refunded on day.
create or replace function analytics_reader.one_periods_refunded(day date) returns bigint
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return (select count(*) from public.period_grants
          where refunded_at_ms >= extract(epoch from day::timestamptz) * 1000
            and refunded_at_ms < extract(epoch from (day + 1)::timestamptz) * 1000);
end $$;

-- Feedback kept on day, by what it is: a report on a public roadmap, one on an answer of Coach's, and every other. These
-- are the labels the accounts service logs, and no other context leaves this function, since one may name a person's page.
create or replace function analytics_reader.feedback_kept(day date) returns table (label text, counted bigint)
language plpgsql stable security definer
set search_path = pg_catalog, pg_temp set lock_timeout = '1s' set timezone = :'zone' as $$
begin
  return query select case when feedback.context in ('roadmap-report', 'coach-answer') then feedback.context
                           else 'other' end, count(*)
               from public.feedback feedback
               where feedback.ts >= day::timestamptz and feedback.ts < (day + 1)::timestamptz
               group by 1;
end $$;

revoke all on all functions in schema analytics_reader from public;
grant execute on all functions in schema analytics_reader to windmill_analytics_reader;
