-- What windmill_analytics_reader may do in the backend's database (docs/foundation/analytics-service.md §3.2): call the
-- functions in the schema analytics_reader, which count and return only counts, and nothing else. provision.sh applies
-- this file in one transaction, as the backend's role, each time analytics-db provisions the reader; every statement
-- can run again. A PL/pgSQL body holds no dependency on a column, so a backend migration that drops or renames one
-- still applies, and the function that reads it fails until this file reads it again.

-- The definer owns the functions and reads, through them alone, the columns granted to it below. It cannot sign in.
do $$
begin
  if not exists (select from pg_roles where rolname = 'windmill_analytics_definer') then
    create role windmill_analytics_definer;
  end if;
end $$;
alter role windmill_analytics_definer with nologin nosuperuser nocreatedb nocreaterole noreplication nobypassrls;

-- The reader holds at most two sessions, and none runs a statement past READER_STATEMENT_TIMEOUT (§13).
alter role windmill_analytics_reader with connection limit 2;
alter role windmill_analytics_reader set statement_timeout = '5s';

-- The definer reads these columns and no other column, table or sequence. Revoking a table's privileges revokes its
-- columns' too, so a grant made by hand does not outlive this file.
revoke all on all tables in schema public from windmill_analytics_definer;
revoke all on all sequences in schema public from windmill_analytics_definer;
grant select (created_at) on public.users to windmill_analytics_definer;
grant select (id, ts, name, user_id) on public.events to windmill_analytics_definer;
grant select (production_access_until) on public.account_entitlements to windmill_analytics_definer;
grant select (period_start_ms, refunded_at_ms) on public.period_grants to windmill_analytics_definer;

-- The reader connects, uses the schema and executes its functions. It reads no table or sequence, and no role makes a
-- temporary table here but the backend's, which owns the database and keeps TEMPORARY with it.
revoke all on all tables in schema public from windmill_analytics_reader;
revoke all on all sequences in schema public from windmill_analytics_reader;
revoke all on database windmill from windmill_analytics_reader;
grant connect on database windmill to windmill_analytics_reader;
revoke temporary on database windmill from public;

create schema if not exists analytics_reader authorization windmill_analytics_definer;
alter schema analytics_reader owner to windmill_analytics_definer;
revoke all on schema analytics_reader from public;
grant usage on schema analytics_reader to windmill_analytics_reader;

-- The schema holds the functions below and no other. The definer makes them, so it owns them. Each runs as the
-- definer, with a search_path no caller can change, and names every table by its schema.
set local role windmill_analytics_definer;
do $$
declare
  stale regprocedure;
begin
  for stale in select oid from pg_proc where pronamespace = 'analytics_reader'::regnamespace loop
    execute format('drop function %s', stale);
  end loop;
end $$;

-- Accounts created in [from_at, to_at).
create function analytics_reader.accounts_created(from_at timestamptz, to_at timestamptz) returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select count(*) from public.users where created_at >= from_at and created_at < to_at);
end $$;

-- Accounts that recorded an event named in event_names in [from_at, to_at), each counted once: an account id leaves
-- this function only as part of that count.
create function analytics_reader.accounts_active(from_at timestamptz, to_at timestamptz, event_names text[])
returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select count(distinct user_id) from public.events
          where ts >= from_at and ts < to_at and name = any (event_names));
end $$;

-- The highest id of an event recorded before before_at, or 0: how far a cursor over events may move.
create function analytics_reader.events_cursor(before_at timestamptz) returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select coalesce(max(id), 0) from public.events where ts < before_at);
end $$;

-- Events named event_name with an id past after_id and up to through_id.
create function analytics_reader.events_counted(after_id bigint, through_id bigint, event_name text) returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select count(*) from public.events where id > after_id and id <= through_id and name = event_name);
end $$;

-- Accounts whose production access holds at as_of; access holds until its epoch millisecond.
create function analytics_reader.one_paying(as_of timestamptz) returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select count(*) from public.account_entitlements
          where production_access_until > extract(epoch from as_of) * 1000);
end $$;

-- Paid production periods that started in [from_at, to_at).
create function analytics_reader.one_periods_started(from_at timestamptz, to_at timestamptz) returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select count(*) from public.period_grants
          where period_start_ms >= extract(epoch from from_at) * 1000 and period_start_ms < extract(epoch from to_at) * 1000);
end $$;

-- Paid production periods refunded in [from_at, to_at).
create function analytics_reader.one_periods_refunded(from_at timestamptz, to_at timestamptz) returns bigint
language plpgsql stable security definer set search_path = pg_catalog, pg_temp as $$
begin
  return (select count(*) from public.period_grants
          where refunded_at_ms >= extract(epoch from from_at) * 1000 and refunded_at_ms < extract(epoch from to_at) * 1000);
end $$;

revoke all on all functions in schema analytics_reader from public;
grant execute on all functions in schema analytics_reader to windmill_analytics_reader;
