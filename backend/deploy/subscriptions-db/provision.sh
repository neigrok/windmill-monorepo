#!/usr/bin/env bash
# One ledger's database: the database named by the first argument, owned by a role of the same name that signs in with
# the password in the variable named by the second, and closed to the backend's role by the pg_hba.conf rules in the
# file named by the third. The compose one-shots subscriptions-db, ai-db, analytics-db, roadmap-db and journal-db run it
# for windmill_subscriptions, windmill_ai, windmill_analytics, windmill_roadmap and windmill_journal on every `up`,
# before anything uses the database, under an init that hands it the stop signal, as the cluster's OS user with the
# cluster's volume mounted, so it can rewrite pg_hba.conf. Every step can run again.
#
# A ledger may have a reader of the backend's database, a role named after it with `_reader`: four more arguments name
# the variable holding the reader's password, the variable holding the time zone it counts days in, its pg_hba.conf
# rules and the SQL that gives it what it may call there. analytics-db names windmill_analytics_reader so. The init
# hands its stop signal to this process alone, so the reader is provisioned here too, in step 4, never by a script run
# after this one.
#
# It exits 0 once everything it provisions has passed, 3 once the ledger has and its reader has not, so the ledger's
# service starts either way, and 1, or a stop's code, otherwise.
#
# psql reaches the cluster as the backend does: PGHOST, PGUSER (the backend's role, the cluster's superuser),
# PGPASSWORD and PGDATABASE (the backend's database) are the backend's.
set -euo pipefail

# What any way out of the script, a stop among them, has to undo: once this run holds the lock, `hba` names the live
# pg_hba.conf and the files beside it are this run's; while `replaced` is set, the file this run found waits beside it
# as pg_hba.conf.previous, to go back in force. `subject` is what the run's lines are about. The traps come first, so no
# stop finds the script without them. The way out ignores every stop, so a second one cannot cut putting back short,
# and a session that has gone fails a write instead of ending the script.
hba=
scratch=
replaced=
subject=

# Puts pg_hba.conf as this run found it back in place and in force: through the held session, or a fresh one should
# that have gone.
put_back() {
  [[ ! -e "$hba.previous" ]] || mv "$hba.previous" "$hba" || return 1
  held 'select pg_reload_conf();' t || [[ $(psql -XAtq -c 'select pg_reload_conf()' 2> /dev/null) == t ]] || return 1
  replaced=
}

finish() {
  trap '' HUP INT TERM
  trap - ERR
  set +e
  if [[ -n "$replaced" ]] && put_back; then
    printf 'FAIL %s: the run ended before the rewritten pg_hba.conf was seen to hold, so pg_hba.conf as this run found it is in force\n' "$subject" >&2
  elif [[ -n "$replaced" ]]; then
    printf 'FAIL %s: the run ended before the rewritten pg_hba.conf was seen to hold, and pg_hba.conf as this run found it could not be put back in force: follow "Let the backend in again" in backend/deploy/README.md\n' "$subject" >&2
  fi
  [[ -z "$hba" ]] || rm -f "$hba".next.?????? "$hba".previous.??????
  [[ -z "$hba" || -n "$replaced" ]] || rm -f "$hba.previous"
  [[ -z "$scratch" ]] || rm -rf "$scratch"
}
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
trap '' PIPE

# The names given, as a sentence lists them: a, b and c.
listing() {
  local all=$1
  shift
  while [[ $# -gt 1 ]]; do
    all+=", $1"
    shift
  done
  printf '%s' "$all${1:+ and $1}"
}

# Every block pg_hba.conf may hold: one for each ledger and one for each ledger's reader.
ledgers=(windmill_ai windmill_analytics windmill_journal windmill_roadmap windmill_subscriptions)
readers=(windmill_analytics_reader)
named=$(listing "${ledgers[@]}")
variable='^[A-Za-z_][A-Za-z0-9_]*$'
if [[ ! ($# -eq 3 || $# -eq 7) || " ${ledgers[*]} " != *" $1 "* || ! "$2" =~ $variable ||
      $# -eq 7 && (" ${readers[*]} " != *" ${1}_reader "* || ! "$4" =~ $variable || ! "$5" =~ $variable) ]]; then
  printf "FAIL ledger database: provision.sh takes one of %s, the variable holding its password and its rules, then, for a ledger with a reader, the variables holding the reader's password and its time zone, its rules and its SQL\n" \
    "$named" >&2
  exit 1
fi
ledger=$1
password_variable=$2
rules=$3
reader=
if [[ $# -eq 7 ]]; then
  reader=${ledger}_reader
  reader_password_variable=$4
  zone_variable=$5
  reader_rules=$6
  reader_sql=$7
fi
subject="$ledger database"
failure_status=1

fail() {
  printf 'FAIL %s: %s\n' "$subject" "$1" >&2
  exit "$failure_status"
}
# A command that fails where nothing checks it ends the run as fail does, so no failure leaves without its line.
set -E
trap 'fail "a command failed at line $LINENO of provision.sh"' ERR

[[ -n "${!password_variable:-}" ]] || fail "$password_variable is not set"

# Whether a pg_hba.conf rule turns `role` away from `database` on the path the backend takes.
refused() {
  local answer
  if answer=$(psql -XAtq "dbname=$2 user=$1" -c 'select 1' 2>&1); then
    return 1
  fi
  [[ "$answer" == *'pg_hba.conf rejects connection'* ]]
}

# Whether a fresh connection of the backend's role reaches the backend's database.
admitted() {
  psql -XAtq -c 'select 1' > /dev/null 2>&1
}

# Whether `statement` answers `answer` through the session held open across the reload, from which a reload never takes
# the connection away. A session that has gone answers nothing. No redirection wraps it: a stop landing inside one
# would carry the redirection onto the way out and lose the line that tells what went back.
held() {
  local answer=
  [[ -n "${HELD[1]:-}" ]] && printf '%s\n' "$1" >&"${HELD[1]:-}" && read -r -t 10 answer <&"${HELD[0]:-}" &&
    [[ "$answer" == "$2" ]]
}

# Stops the run once the reloaded rules fail it, for `reason`, with pg_hba.conf as this run found it in force again.
take_back() {
  put_back ||
    fail "$1, and pg_hba.conf as this run found it could not be put back in force: follow \"Let the backend in again\" in backend/deploy/README.md"
  for _ in $(seq 50); do
    admitted && break
    sleep 0.1
  done
  admitted ||
    fail "$1, and pg_hba.conf as this run found it, in force again, turns the backend's role away: follow \"Let the backend in again\" in backend/deploy/README.md"
  fail "$1, so pg_hba.conf as this run found it is in force"
}

# Puts the rules in the file named by the second argument in force in pg_hba.conf as the block named by the first, as
# step 1 tells. The third argument names whose way the rules close, and the rest is the command that answers once they
# hold. `outcome` says whether the file changed.
install_rules() {
  local block=$1 block_rules=$2 whose=$3 answer_file="$scratch/$1.answer" next copy status=0 admits clear held_input
  shift 3
  # `awk 1` ends every line of the rules with a newline, the last one included, so the end marker always stands on a
  # line of its own.
  {
    printf '# BEGIN %s: written by %s-db on every deploy\n' "$block" "${ledger#windmill_}"
    awk 1 "$block_rules"
    printf '# END %s\n' "$block"
  } > "$scratch/block"
  # The live file's leading blocks are read whole, this block dropped wherever it stands, and the rest kept as it is.
  # A marker names a block whole: windmill_analytics never names windmill_analytics_reader. A block left open would take
  # every line after it, and a block of another name than these would stand ahead of theirs, so either stops the run
  # instead; a name ending in _reader is told apart as a reader's.
  next=$(mktemp "$hba.next.XXXXXX")
  awk -v mine="$block" -v known=" ${ledgers[*]} ${readers[*]} " -v block="$scratch/block" '
    function marks(line, word, name,   after) {
      if (index(line, "# " word " " name) != 1) return 0
      after = substr(line, length("# " word " " name) + 1)
      return after == "" || after ~ /^[: \t]/
    }
    index($0, "# BEGIN windmill_") == 1 {
      name = substr($0, 9)
      sub(/[: \t].*/, "", name)
      if (index(known, " " name " ") == 0) {
        forged = name ~ /_reader$/ ? 4 : 2
        exit
      }
    }
    BEGIN { leading = 1 }
    leading && open == "" && index($0, "# BEGIN windmill_") == 1 {
      open = name
      if (open != mine) order[++count] = open
    }
    open != "" {
      if (open != mine) text[open] = text[open] $0 "\n"
      if (marks($0, "END", open)) open = ""
      next
    }
    { leading = 0 }
    marks($0, "BEGIN", mine) { inside = 1 }
    !inside { rest = rest $0 "\n" }
    marks($0, "END", mine) { inside = 0 }
    END {
      if (forged) exit forged
      if (inside || open == mine) exit 1
      if (open != "") exit 3
      for (i = 1; i <= count; i++) if (order[i] < mine) printf "%s", text[order[i]]
      while ((getline rule < block) > 0) print rule
      for (i = 1; i <= count; i++) if (order[i] > mine) printf "%s", text[order[i]]
      printf "%s", rest
    }' "$hba" > "$next" || status=$?
  case $status in
    0) ;;
    1) fail "pg_hba.conf holds a $block block with no end, so it is left as it was" ;;
    2) fail "pg_hba.conf holds a block marked as a ledger other than $named, so it is left as it was" ;;
    3) fail "pg_hba.conf holds another ledger's or reader's block with no end, so it is left as it was" ;;
    4) fail "pg_hba.conf holds a block marked as a reader other than $(listing "${readers[@]}"), so it is left as it was" ;;
    *) fail "pg_hba.conf could not be rewritten, so it is left as it was" ;;
  esac

  # Postgres reads the rewrite where it stands, beside the live file, so included files resolve as they would for the
  # cluster: comments, continued lines and included files alike. Each block has an answer file of its own, so a block's
  # read never finds another's answer.
  [[ -d "$scratch/cluster" ]] ||
    initdb --no-sync --no-instructions --auth=trust -D "$scratch/cluster" > "$scratch/initdb.log" 2>&1 ||
    fail "no Postgres could be set up here to read the rewritten pg_hba.conf, so it is left as it was"
  postgres --single -j -D "$scratch/cluster" -c hba_file="$next" -c windmill.block="$block" \
    -c windmill.role="$PGUSER" -c windmill.database="$PGDATABASE" \
    -c windmill.first="$(grep -n -m 1 "^# BEGIN $block:" "$next" | cut -d: -f1)" \
    -c windmill.last="$(grep -n -m 1 "^# END $block\$" "$next" | cut -d: -f1)" \
    postgres > /dev/null 2>&1 <<SQL ||
copy (
  with backend_rule as (
    select rule_number, type, auth_method in ('trust', 'scram-sha-256', 'md5', 'password') as admits,
      -- It may apply to the backend's role on its database: by name, keyword, group or pattern, from any address.
      exists (select from unnest(database) as named
              where named in ('all', 'sameuser', 'samerole', 'samegroup', current_setting('windmill.database'))
                 or named !~ '^[a-z_][a-z0-9_]*\$')
        and exists (select from unnest(user_name) as named
                    where named in ('all', current_setting('windmill.role')) or named !~ '^[a-z_][a-z0-9_]*\$')
        as may_apply,
      -- It surely applies: to every database or the backend's, every role or the backend's, from every address.
      (database @> '{all}' or database @> array[current_setting('windmill.database')])
        and (user_name @> '{all}' or user_name @> array[current_setting('windmill.role')])
        and (type = 'local' or type = 'host' and address = 'all') as surely_applies
    from pg_hba_file_rules
  )
  select
    -- It parses, and over the socket and over the network, of the rules that may apply to the backend's role on its
    -- database, the first that may turn it away or surely applies surely applies and admits it.
    not exists (select from pg_hba_file_rules where error is not null)
      and (select bool_and(coalesce((
             select admits from backend_rule
             where (type = path or path = 'host' and type like 'host%') and may_apply
               and (not admits or surely_applies)
             order by rule_number limit 1), false))
           from unnest(array['local', 'host']) as path),
    -- Every rule ahead of this block's first rejects, or names neither a database nor a role of the block's name, by
    -- name, keyword, group or pattern.
    not exists (select from pg_hba_file_rules where error is not null)
      and block.first is not null
      and not exists (
        select from pg_hba_file_rules ahead
        where ahead.rule_number < block.first and ahead.auth_method <> 'reject'
          and (exists (select from unnest(ahead.database) as named
                       where named = current_setting('windmill.block') or named !~ '^[a-z_][a-z0-9_]*\$'
                         or named in ('all', 'sameuser', 'samerole', 'samegroup', 'replication'))
            or exists (select from unnest(ahead.user_name) as named
                       where named = current_setting('windmill.block') or named = 'all'
                         or named !~ '^[a-z_][a-z0-9_]*\$')))
  from (select min(rule_number) as first from pg_hba_file_rules
        where file_name = current_setting('hba_file')
          and line_number between current_setting('windmill.first')::int and current_setting('windmill.last')::int)
       as block
) to '$answer_file';

SQL
    fail "no Postgres here could read the rewritten pg_hba.conf, so it is left as it was"
  read -r admits clear 2> /dev/null < "$answer_file" ||
    fail "no Postgres here could read the rewritten pg_hba.conf, so it is left as it was"
  [[ "$admits" == t ]] || fail "the rewritten pg_hba.conf would not admit the backend's role, so it is left as it was"
  [[ "$clear" == t ]] ||
    fail "a rule ahead of the $block block in pg_hba.conf could admit a role to it, so the file is left as it was, for that rule to be removed by hand"

  # A rewrite equal to the live file leaves it as it is. The file this run found goes beside it whole, under its own
  # name only once copied, before the rewrite takes its place. Either way the live file is reloaded and must hold, since
  # a file on disk is the one in force from the next reload or restart on.
  coproc HELD { exec psql -XAtq -v VERBOSITY=sqlstate 2>&1; }
  held "select 'held';" held ||
    fail "no session of the backend's role could be held open, so pg_hba.conf is left as it was"
  if cmp -s "$next" "$hba"; then
    rm "$next"
    outcome=unchanged
  else
    copy=$(mktemp "$hba.previous.XXXXXX")
    cp -p "$hba" "$copy"
    mv "$copy" "$hba.previous"
    replaced=1
    mv "$next" "$hba"
    outcome=installed
  fi
  held 'select pg_reload_conf();' t || take_back "Postgres could not be asked to reload"
  for _ in $(seq 50); do
    "$@" && break
    sleep 0.1
  done
  "$@" && admitted || take_back "the reloaded rules did not hold for $whose"
  replaced=
  rm -f "$hba.previous"
  held_input=${HELD[1]}
  exec {held_input}>&-
  wait "$HELD_PID" || true
}

# Gives the role named by the first argument the login it signs in with and no other power, and the password in the
# variable named by the second, on every run, so rotating the secret rotates it. The statement carries the password, so
# this session logs no statement on the server, even one that fails or runs long, and psql reports an error by its
# SQLSTATE alone.
sign_in() {
  psql -XAq -v ON_ERROR_STOP=1 -v role="$1" -v password_variable="$2" <<'SQL'
\set VERBOSITY sqlstate
set log_statement = 'none';
set log_min_error_statement = panic;
set log_min_duration_statement = -1;
\getenv password :password_variable
select format('create role %I', :'role') where not exists (select from pg_roles where rolname = :'role') \gexec
alter role :"role" with login nosuperuser nocreatedb nocreaterole noreplication nobypassrls password :'password';
SQL
}

# 1. The rules go in first, so the database never exists without them. Each ledger's rules stand between markers of
#    their own, and the blocks lead pg_hba.conf, where the first matching line decides, in the order of their names:
#    every run for any ledger writes the same file, so a run that changes no rule leaves it as it is. The rewrite is
#    read by a Postgres of this one-shot's own, never the cluster's, before it may replace the live file: it must
#    parse, its first rule that may apply to the backend's role on the backend's database must surely apply and admit
#    it, and what stands ahead of this ledger's block must admit nothing to the ledger's database or role. Only a
#    rewrite that passes replaces the live file, in one rename. Every run then reloads and waits for the rules to hold,
#    once the backend's role is refused the ledger's database; until they do, any way out of this script puts the file
#    it found back, in force where the rewrite was.
found=$(psql -XAtq -c 'show hba_file') || fail "the cluster does not answer the backend's role"
[[ -w "$found" ]] || fail "the cluster's pg_hba.conf is not writable from this container"
# One run at a time rewrites pg_hba.conf, holding a lock on the directory it stands in.
exec {lock}< "${found%/*}"
flock -w 60 "$lock" || fail "another run kept pg_hba.conf for a minute, so it is left as it was"
hba=$found
scratch=$(mktemp -d)

# A run killed outright leaves its files beside pg_hba.conf: the half-written ones go, and the file it found, kept
# whole as pg_hba.conf.previous, goes back in place and in force.
rm -f "$hba".next.?????? "$hba".previous.??????
if [[ -e "$hba.previous" ]]; then
  mv "$hba.previous" "$hba"
  [[ $(psql -XAtq -c 'select pg_reload_conf()' 2> /dev/null) == t ]] ||
    fail "pg_hba.conf as a killed run found it is back on disk, and Postgres could not be asked to reload it: follow \"Let the backend in again\" in backend/deploy/README.md"
fi

install_rules "$ledger" "$rules" "the backend's role" refused "$PGUSER" "$ledger"

# 2. The role takes the password the service is given (sign_in), then the database is created where it is missing, owned
#    by the role and revoked from `PUBLIC`.
sign_in "$ledger" "$password_variable" && psql -XAq -v ON_ERROR_STOP=1 -v ledger="$ledger" <<'SQL' \
  || fail "the role or the database could not be created"
\set VERBOSITY sqlstate
select format('create database %I owner %I', :'ledger', :'ledger')
  where not exists (select from pg_database where datname = :'ledger') \gexec
alter database :"ledger" owner to :"ledger";
revoke all on database :"ledger" from public;
SQL

# 3. The ledger's own credentials work; over the network, the path this one-shot has, the backend's role is refused
#    the ledger's database, the ledger's role every other database, and the role of every other ledger whose block
#    stands in pg_hba.conf, refused by its own rules every database but its own, the ledger's database; and the
#    backend still reaches its own. The socket's rules are the ones step 1 read from Postgres's own parse.
PGPASSWORD=${!password_variable} psql -XAtq "dbname=$ledger user=$ledger" -c 'select 1' > /dev/null 2>&1 ||
  fail "the role $ledger cannot sign in to its database"
pairs=("$PGUSER $ledger" "$ledger $PGDATABASE")
for other in "${ledgers[@]}"; do
  [[ "$other" != "$ledger" ]] || continue
  pairs+=("$ledger $other")
  if grep -q "^# BEGIN $other:" "$hba"; then
    pairs+=("$other $ledger")
  fi
done
for pair in "${pairs[@]}"; do
  read -r role database <<< "$pair"
  refused "$role" "$database" || fail "the role $role reaches the database $database"
done
admitted || fail "the backend's role no longer reaches its own database"

printf 'PASS %s database: provisioned, refused to the backend role (rules %s)\n' "$ledger" "$outcome"

# 4. The ledger's reader, when it has one. A time zone that is set is checked first, whatever the password: one Postgres
#    does not name in pg_timezone_names, or names but also reads as an abbreviation of a fixed offset (UTC and GMT
#    aside, which mean the same either way), leaves the reader as it is, and the analytics service's report clock
#    refuses it too. While its password or its time zone is empty, nothing of it is made, and a reader an earlier run
#    made keeps its role and its rules but can no longer sign in, and loses its sessions. Its rules go in as in step 1,
#    in a block of their own, and hold once its role is refused the database `postgres`. The role then takes its
#    password, and the reader's SQL runs in one transaction, as the backend's role in the backend's database, with the
#    time zone as the psql variable `zone`. Over the network the reader signs in to the backend's database and is
#    refused every ledger's and `postgres`, and the backend still reaches its own. Read from the catalog, which waits on
#    no lock a table holds, the reader holds no privilege on a table, view, sequence or column of the backend's
#    database, may make no temporary table and create nothing there, and may take no advisory lock and write no large
#    object.
[[ -n "$reader" ]] || exit 0
subject="$reader role"
failure_status=3
if [[ -n "${!zone_variable:-}" ]]; then
  known=$(psql -XAtq -v ON_ERROR_STOP=1 -v zone="${!zone_variable}" <<'SQL'
select exists (select from pg_timezone_names where name = :'zone')
  and (:'zone' in ('UTC', 'GMT') or not exists (select from pg_timezone_abbrevs where abbrev = :'zone'));
SQL
  ) || fail "the time zones Postgres knows could not be read"
  [[ "$known" == t ]] || fail "$zone_variable names no time zone Postgres knows, so the reader is left as it was"
fi
if [[ -z "${!reader_password_variable:-}" || -z "${!zone_variable:-}" ]]; then
  if [[ -z "${!reader_password_variable:-}" && -z "${!zone_variable:-}" ]]; then
    why="$reader_password_variable and $zone_variable are not set"
  elif [[ -z "${!reader_password_variable:-}" ]]; then
    why="$reader_password_variable is not set"
  else
    why="$zone_variable is not set"
  fi
  made=$(psql -XAtq -v ON_ERROR_STOP=1 -v role="$reader" <<'SQL'
select exists (select from pg_roles where rolname = :'role');
SQL
  ) || fail "whether the role exists could not be read"
  if [[ "$made" == f ]]; then
    printf 'NOTE %s: %s, so %s is not provisioned\n' "$subject" "$why" "$reader"
    exit 0
  fi
  psql -XAq -v ON_ERROR_STOP=1 -v role="$reader" > /dev/null <<'SQL' || fail "the role could not be kept from signing in"
alter role :"role" with nologin;
select pg_terminate_backend(pid) from pg_stat_activity where usename = :'role';
SQL
  printf 'NOTE %s: %s, so %s cannot sign in\n' "$subject" "$why" "$reader"
  exit 0
fi
install_rules "$reader" "$reader_rules" "the reader's role" refused "$reader" postgres
sign_in "$reader" "$reader_password_variable" || fail "the role could not be created"
psql -XAq -1 -v ON_ERROR_STOP=1 -v VERBOSITY=terse -v zone="${!zone_variable}" -c 'set client_min_messages = warning' \
  -f "$reader_sql" || fail "${reader_sql##*/} could not be applied"
PGPASSWORD=${!reader_password_variable} psql -XAtq "dbname=$PGDATABASE user=$reader" -c 'select 1' > /dev/null 2>&1 ||
  fail "the role $reader cannot sign in to the database $PGDATABASE"
for database in "${ledgers[@]}" postgres; do
  refused "$reader" "$database" || fail "the role $reader reaches the database $database"
done
admitted || fail "the backend's role no longer reaches its own database"
reached=$(psql -XAtq -v ON_ERROR_STOP=1 -v role="$reader" <<'SQL'
select coalesce(string_agg(what, ', ' order by what), '') from (
  select class.oid::regclass::text as what
  from pg_class class join pg_namespace namespace on namespace.oid = class.relnamespace
  where class.relkind in ('r', 'p', 'v', 'm', 'f', 'S')
    and namespace.nspname <> 'information_schema' and namespace.nspname !~ '^pg_'
    and case class.relkind
          when 'S' then has_sequence_privilege(:'role', class.oid, 'USAGE, SELECT, UPDATE')
          else has_table_privilege(:'role', class.oid, 'SELECT, INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER')
            or has_any_column_privilege(:'role', class.oid, 'SELECT, INSERT, UPDATE, REFERENCES')
        end
  union all
  select privilege || ' on the database' from unnest(array['CREATE', 'TEMPORARY']) as privilege
  where has_database_privilege(:'role', current_database(), privilege)
  union all
  select format('CREATE in the schema %I', nspname) from pg_namespace
  where nspname <> 'information_schema' and nspname !~ '^pg_' and has_schema_privilege(:'role', oid, 'CREATE')
  union all
  select proc.oid::regprocedure::text from pg_proc proc
  where proc.pronamespace = 'pg_catalog'::regnamespace
    and (proc.proname like 'pg\_advisory\_%' or proc.proname like 'pg\_try\_advisory\_%'
         or proc.proname in ('lo_create', 'lo_creat', 'lo_from_bytea', 'lo_put', 'lowrite', 'lo_import', 'lo_open'))
    and has_function_privilege(:'role', proc.oid, 'EXECUTE')
) as reached;
SQL
) || fail "what the role may do in the database $PGDATABASE could not be read"
[[ -z "$reached" ]] || fail "the role $reader may use what it must not in the database $PGDATABASE: $reached"
printf 'PASS %s role: provisioned, admitted to the database %s alone (rules %s)\n' "$reader" "$PGDATABASE" "$outcome"
