#!/usr/bin/env bash
# The backend's database, windmill, and its owner, windmill_backend, the role the server and the migration sign in as
# with BACKEND_DB_PASSWORD. The compose one-shot backend-db runs it as the cluster's superuser through PGHOST, PGUSER,
# PGPASSWORD and PGDATABASE, the postgres database: a deploy runs it on its own before it changes any backend
# container, and `up` runs it again before the migration. Every step can run again.
#
# A superuser session in a database the role owns runs the role's operators and functions wherever it compares or calls
# one, and starts with the settings the role gave that database. So the superuser enters windmill only in step 2, once
# step 1 has cleared those settings, reading the catalog and changing owners; every session here pins its search path
# to pg_catalog and its role to the one it signed in as.
set -euo pipefail

fail() {
  printf 'FAIL windmill database: %s\n' "$1" >&2
  exit 1
}

[[ "${BACKEND_DB_PASSWORD:-}" =~ ^[0-9a-f]{64}$ ]] || fail "BACKEND_DB_PASSWORD is not 64 lowercase hex characters"
export PGOPTIONS='-c search_path=pg_catalog -c role=none'

# 1. The role takes its password and its attributes on every run, so rotating the secret rotates it: no superuser, no
#    role or database of its own making, no replication, no way past row security, and a member of no role, the
#    server-file and program roles among them. It owns the database, and the settings it gave the database or itself
#    are cleared; nothing sets one on purpose. The statement carrying the password is logged nowhere on the server, and
#    psql reports an error by its SQLSTATE alone.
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
alter database windmill reset all;
alter role windmill_backend reset all;
alter role windmill_backend in database windmill reset all;
SQL

# 2. Every object the superuser owns in the database passes to the role, so the migration alters what it finds: the
#    schemas, the relations, the routines, the types and the extended statistics it made. The system's schemas and the
#    extensions' members stay as they are; a table takes its indexes, row type and the sequences its columns own along
#    with it. Each statement waits at most 10 s for its lock, so a held table fails the run instead of stalling the
#    deploy. Then the run fails if anything there is another role's, naming how many of each kind.
handover=$(psql -XAtq -v ON_ERROR_STOP=1 -d windmill <<'SQL'
\set VERBOSITY sqlstate
set lock_timeout = '10s';
create temporary view kept as
  select oid from pg_namespace
    where nspname in ('pg_catalog', 'information_schema', 'pg_toast') or nspname ~ '^pg_(toast_)?temp_';
-- What an extension made: its members, and their array types, which Postgres makes beside them.
create temporary view member as
  select classid, objid from pg_depend where deptype = 'e'
  union all
  select 'pg_type'::regclass, typarray from pg_type
    where typarray <> 0 and ('pg_type'::regclass, oid) in (select classid, objid from pg_depend where deptype = 'e');
create temporary table handover as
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
      and (typtype in ('d', 'e', 'r', 'm') or typtype = 'c' and (select relkind from pg_class where oid = typrelid) = 'c')
  union all
  select 5, format('alter statistics %s.%I owner to windmill_backend', stxnamespace::regnamespace, stxname)
    from pg_statistic_ext
    where stxowner = current_user::regrole and stxnamespace not in (select oid from kept)
      and ('pg_statistic_ext'::regclass, oid) not in (select classid, objid from member);
select statement from handover order by rank, statement \gexec
select count(*) from handover;
select string_agg(format('%s %s', catalog, objects), ', ' order by catalog)
  from (
    select catalog, count(*) as objects
      from (
        select 'pg_database' as catalog, datdba as owner, null::oid as namespace, oid
          from pg_database where datname = current_database()
        union all select 'pg_namespace', nspowner, oid, oid from pg_namespace
        union all select 'pg_class', relowner, relnamespace, oid from pg_class
        union all select 'pg_proc', proowner, pronamespace, oid from pg_proc
        union all select 'pg_type', typowner, typnamespace, oid from pg_type
        union all select 'pg_statistic_ext', stxowner, stxnamespace, oid from pg_statistic_ext
        union all select 'pg_operator', oprowner, oprnamespace, oid from pg_operator
        union all select 'pg_opclass', opcowner, opcnamespace, oid from pg_opclass
        union all select 'pg_opfamily', opfowner, opfnamespace, oid from pg_opfamily
        union all select 'pg_collation', collowner, collnamespace, oid from pg_collation
        union all select 'pg_conversion', conowner, connamespace, oid from pg_conversion
        union all select 'pg_ts_config', cfgowner, cfgnamespace, oid from pg_ts_config
        union all select 'pg_ts_dict', dictowner, dictnamespace, oid from pg_ts_dict
        union all select 'pg_event_trigger', evtowner, null, oid from pg_event_trigger
        union all select 'pg_publication', pubowner, null, oid from pg_publication
        union all select 'pg_foreign_data_wrapper', fdwowner, null, oid from pg_foreign_data_wrapper
        union all select 'pg_foreign_server', srvowner, null, oid from pg_foreign_server
        union all select 'pg_largeobject_metadata', lomowner, null, oid from pg_largeobject_metadata
      ) as owned
      where owner <> 'windmill_backend'::regrole and (namespace is null or namespace not in (select oid from kept))
        and (catalog::regclass, oid) not in (select classid, objid from member)
        and not (catalog = 'pg_namespace' and owner = 'pg_database_owner'::regrole)
      group by catalog
  ) as unhanded
  having count(*) > 0;
SQL
) || fail "what the superuser owns in it could not be handed to windmill_backend"
[[ "$handover" != *$'\n'* ]] || fail "another role still owns some of it, by catalog: ${handover#*$'\n'}"

# 3. The role signs in to its database over the network, as the server does.
PGPASSWORD=$BACKEND_DB_PASSWORD psql -XAtq "dbname=windmill user=windmill_backend" -c 'select 1' > /dev/null 2>&1 ||
  fail "the role windmill_backend cannot sign in to it"

printf 'PASS windmill database: owned by windmill_backend, which signs in to it (%s objects handed over)\n' "$handover"
