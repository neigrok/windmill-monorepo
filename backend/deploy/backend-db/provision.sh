#!/usr/bin/env bash
# The backend's database, windmill, and its owner, windmill_backend, the role the server and the migration sign in as
# with BACKEND_DB_PASSWORD. The compose one-shot backend-db runs it on every `up`, before the migration, as the
# cluster's superuser through PGHOST, PGUSER, PGPASSWORD and PGDATABASE, the postgres database. Every step can run
# again.
#
# A superuser session in a database the role owns runs the role's operators and functions wherever it compares or calls
# one. So the superuser enters windmill only in step 2, with its search path pinned to pg_catalog, reading the catalog
# and changing owners; every session here pins that path.
set -euo pipefail

fail() {
  printf 'FAIL windmill database: %s\n' "$1" >&2
  exit 1
}

[[ "${BACKEND_DB_PASSWORD:-}" =~ ^[0-9a-f]{64}$ ]] || fail "BACKEND_DB_PASSWORD is not 64 lowercase hex characters"
export PGOPTIONS='-c search_path=pg_catalog'

# 1. The role takes its password and its attributes on every run, so rotating the secret rotates it: no superuser, no
#    role or database of its own making, no replication, no way past row security, and a member of no role, the
#    server-file and program roles among them. It owns the database. The statement carrying the password is logged
#    nowhere on the server, and psql reports an error by its SQLSTATE alone.
psql -XAq -v ON_ERROR_STOP=1 <<'SQL' || fail "the role windmill_backend could not be provisioned"
\set VERBOSITY sqlstate
set log_statement = 'none';
set log_min_error_statement = panic;
set log_min_duration_statement = -1;
\getenv password BACKEND_DB_PASSWORD
select 'create role windmill_backend' where not exists (select from pg_roles where rolname = 'windmill_backend') \gexec
alter role windmill_backend with login nosuperuser nocreatedb nocreaterole noreplication nobypassrls
  password :'password';
select format('revoke %I from windmill_backend granted by %I', granted.rolname, grantor.rolname)
  from pg_auth_members
  join pg_roles as granted on granted.oid = roleid
  join pg_roles as grantor on grantor.oid = grantor
  where member = 'windmill_backend'::regrole \gexec
alter database windmill owner to windmill_backend;
SQL

# 2. Every object the superuser owns in the database passes to the role, so the migration alters what it finds: the
#    schemas, the relations, the routines and the types it made. The system's schemas and the extensions' members
#    stay as they are; a table takes its indexes, row type and the sequences its columns own along with it. Each
#    statement waits at most 10 s for its lock, so a held table fails the run instead of stalling the deploy.
handed=$(psql -XAtq -v ON_ERROR_STOP=1 -d windmill <<'SQL'
\set VERBOSITY sqlstate
set lock_timeout = '10s';
create temporary table handover as
  with kept as (
    select oid from pg_namespace
      where nspname in ('pg_catalog', 'information_schema', 'pg_toast') or nspname ~ '^pg_(toast_)?temp_'
  ), member as (
    select classid, objid from pg_depend where deptype = 'e'
  )
  select 1 as rank, format('alter schema %I owner to windmill_backend', nspname) as statement
    from pg_namespace
    where nspowner = current_user::regrole and oid not in (select oid from kept)
      and ('pg_namespace'::regclass, oid) not in (select classid, objid from member)
  union all
  select 2, format('alter %s %s owner to windmill_backend',
                   case relkind when 'v' then 'view' when 'm' then 'materialized view' when 'S' then 'sequence'
                                when 'f' then 'foreign table' else 'table' end, oid::regclass)
    from pg_class
    where relowner = current_user::regrole and relkind in ('r', 'p', 'v', 'm', 'S', 'f')
      and relnamespace not in (select oid from kept)
      and ('pg_class'::regclass, oid) not in (select classid, objid from member)
      and (relkind <> 'S' or not exists (
        select from pg_depend
        where classid = 'pg_class'::regclass and objid = pg_class.oid and refclassid = 'pg_class'::regclass
          and deptype in ('a', 'i')))
  union all
  select 3, format('alter routine %s owner to windmill_backend', oid::regprocedure)
    from pg_proc
    where proowner = current_user::regrole and pronamespace not in (select oid from kept)
      and ('pg_proc'::regclass, oid) not in (select classid, objid from member)
  union all
  select 4, format('alter %s %s owner to windmill_backend', case typtype when 'd' then 'domain' else 'type' end,
                   oid::regtype)
    from pg_type
    where typowner = current_user::regrole and typnamespace not in (select oid from kept)
      and ('pg_type'::regclass, oid) not in (select classid, objid from member)
      and (typtype in ('d', 'e', 'r') or typtype = 'c' and (select relkind from pg_class where oid = typrelid) = 'c');
select statement from handover order by rank, statement \gexec
select count(*) from handover;
SQL
) || fail "what the superuser owns in it could not be handed to windmill_backend"

# 3. The role signs in to its database over the network, as the server does.
PGPASSWORD=$BACKEND_DB_PASSWORD psql -XAtq "dbname=windmill user=windmill_backend" -c 'select 1' > /dev/null 2>&1 ||
  fail "the role windmill_backend cannot sign in to it"

printf 'PASS windmill database: owned by windmill_backend, which signs in to it (%s objects handed over)\n' "$handed"
