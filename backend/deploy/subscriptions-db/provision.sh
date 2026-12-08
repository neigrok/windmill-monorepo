#!/usr/bin/env bash
# One ledger's database: the database named by the first argument, owned by a role of the same name that signs in with
# the password in the variable named by the second, and closed to every other role by the pg_hba.conf rules in the file
# named by the third. The compose one-shots subscriptions-db and ai-db run it for windmill_subscriptions and
# windmill_ai on every `up`, before anything uses the database, under an init that hands it the stop signal, as the
# cluster's OS user with the cluster's volume mounted, so it can rewrite pg_hba.conf. Every step can run again.
#
# psql reaches the cluster as its superuser through PGHOST, PGUSER, PGPASSWORD and PGDATABASE, the postgres database,
# which no other role can write to: a superuser session in the backend's database could run that role's code. The rules
# must leave two roles their own database: the superuser, and the backend's role (backend-db/provision.sh), which signs
# in with BACKEND_DB_PASSWORD.
set -euo pipefail

# What any way out of the script, a stop among them, has to undo: once this run holds the lock, `hba` names the live
# pg_hba.conf and the files beside it are this run's; while `replaced` is set, the file this run found waits beside it
# as pg_hba.conf.previous, to go back in force. The traps come first, so no stop finds the script without them. The
# way out ignores every stop, so a second one cannot cut putting back short, and a session that has gone fails a write
# instead of ending the script.
hba=
scratch=
replaced=

# Puts pg_hba.conf as this run found it back in place and in force: through the held session, or a fresh one should
# that have gone.
put_back() {
  [[ ! -e "$hba.previous" ]] || mv "$hba.previous" "$hba" || return 1
  held 'select pg_reload_conf();' t || [[ $(psql -XAtq -c 'select pg_reload_conf()' 2> /dev/null) == t ]] || return 1
  replaced=
}

finish() {
  trap '' HUP INT TERM
  set +e
  if [[ -n "$replaced" ]] && put_back; then
    printf 'FAIL %s database: the run ended before the rewritten pg_hba.conf was seen to hold, so pg_hba.conf as this run found it is in force\n' "$ledger" >&2
  elif [[ -n "$replaced" ]]; then
    printf 'FAIL %s database: the run ended before the rewritten pg_hba.conf was seen to hold, and pg_hba.conf as this run found it could not be put back in force: follow "Let the backend in again" in backend/deploy/README.md\n' "$ledger" >&2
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

ledgers=(windmill_ai windmill_subscriptions)
printf -v named '%s and ' "${ledgers[@]}"
named=${named% and }
if [[ $# -ne 3 || " ${ledgers[*]} " != *" $1 "* || ! "$2" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
  printf 'FAIL ledger database: provision.sh takes one of %s, the variable holding its password and its rules\n' \
    "$named" >&2
  exit 1
fi
ledger=$1
password_variable=$2
rules=$3
backend_role=windmill_backend
backend_database=windmill

fail() {
  printf 'FAIL %s database: %s\n' "$ledger" "$1" >&2
  exit 1
}

[[ -n "${!password_variable:-}" ]] || fail "$password_variable is not set"
[[ -n "${BACKEND_DB_PASSWORD:-}" ]] || fail "BACKEND_DB_PASSWORD is not set"

# Whether a pg_hba.conf rule turns `role` away from `database` over the network, the path the server takes.
refused() {
  local answer
  if answer=$(psql -XAtq "dbname=$2 user=$1" -c 'select 1' 2>&1); then
    return 1
  fi
  [[ "$answer" == *'pg_hba.conf rejects connection'* ]]
}

# Whether fresh connections of the superuser and the backend's role reach their own databases.
admitted() {
  psql -XAtq -c 'select 1' > /dev/null 2>&1 &&
    PGPASSWORD=$BACKEND_DB_PASSWORD psql -XAtq "dbname=$backend_database user=$backend_role" -c 'select 1' \
      > /dev/null 2>&1
}

# Whether the superuser and the backend's role are both turned away from the ledger's database.
closed() {
  refused "$PGUSER" "$ledger" && refused "$backend_role" "$ledger"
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
    fail "$1, and pg_hba.conf as this run found it, in force again, turns the superuser or the backend's role away: follow \"Let the backend in again\" in backend/deploy/README.md"
  fail "$1, so pg_hba.conf as this run found it is in force"
}

# 1. The rules go in first, so the database never exists without them. Each ledger's rules stand between markers of
#    their own, and the ledgers' blocks lead pg_hba.conf, where the first matching line decides, in the order of their
#    names: every run for either ledger writes the same file, so a run that changes no rule leaves it as it is. The
#    rewrite is read by a Postgres of this one-shot's own, never the cluster's, before it may replace the live file:
#    it must parse, its first rule that may apply to the superuser on its database, or to the backend's role on its
#    own, must surely apply and admit it, and what stands ahead of this ledger's block must admit nothing to the
#    ledger's database or role.
#    Only a rewrite that passes replaces the live file, in one rename. Every run then reloads and waits for the rules
#    to hold; until they do, any way out of this script puts the file it found back, in force where the rewrite was.
found=$(psql -XAtq -c 'show hba_file') || fail "the cluster does not answer its superuser"
admitted ||
  fail "the backend's role does not sign in to its database with BACKEND_DB_PASSWORD, so pg_hba.conf is left as it was"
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

# `awk 1` ends every line of the rules with a newline, the last one included, so the end marker always stands on a
# line of its own.
{
  printf '# BEGIN %s: written by %s-db on every deploy\n' "$ledger" "${ledger#windmill_}"
  awk 1 "$rules"
  printf '# END %s\n' "$ledger"
} > "$scratch/block"
# The live file's leading blocks are read whole, this ledger's own dropped wherever it stands, and the rest kept as it
# is. A block left open would take every line after it, and a block of another ledger than these would stand ahead
# of theirs, so either stops the run instead.
next=$(mktemp "$hba.next.XXXXXX")
status=0
awk -v mine="$ledger" -v ledgers=" ${ledgers[*]} " -v block="$scratch/block" '
  index($0, "# BEGIN windmill_") == 1 {
    ledger = substr($0, 9)
    sub(/[: \t].*/, "", ledger)
    if (index(ledgers, " " ledger " ") == 0) {
      forged = 1
      exit
    }
  }
  BEGIN { leading = 1 }
  leading && open == "" && index($0, "# BEGIN windmill_") == 1 {
    open = ledger
    if (open != mine) order[++count] = open
  }
  open != "" {
    if (open != mine) text[open] = text[open] $0 "\n"
    if (index($0, "# END " open) == 1) open = ""
    next
  }
  { leading = 0 }
  index($0, "# BEGIN " mine) == 1 { inside = 1 }
  !inside { rest = rest $0 "\n" }
  index($0, "# END " mine) == 1 { inside = 0 }
  END {
    if (forged) exit 2
    if (inside || open == mine) exit 1
    if (open != "") exit 3
    for (i = 1; i <= count; i++) if (order[i] < mine) printf "%s", text[order[i]]
    while ((getline rule < block) > 0) print rule
    for (i = 1; i <= count; i++) if (order[i] > mine) printf "%s", text[order[i]]
    printf "%s", rest
  }' "$hba" > "$next" || status=$?
case $status in
  0) ;;
  1) fail "pg_hba.conf holds a $ledger block with no end, so it is left as it was" ;;
  2) fail "pg_hba.conf holds a block marked as a ledger other than $named, so it is left as it was" ;;
  3) fail "pg_hba.conf holds another ledger's block with no end, so it is left as it was" ;;
  *) fail "pg_hba.conf could not be rewritten, so it is left as it was" ;;
esac

# Postgres reads the rewrite where it stands, beside the live file, so included files resolve as they would for the
# cluster: comments, continued lines and included files alike.
initdb --no-sync --no-instructions --auth=trust -D "$scratch/cluster" > "$scratch/initdb.log" 2>&1 ||
  fail "no Postgres could be set up here to read the rewritten pg_hba.conf, so it is left as it was"
postgres --single -j -D "$scratch/cluster" -c hba_file="$next" -c windmill.ledger="$ledger" \
  -c windmill.roles="$PGUSER $backend_role" -c windmill.databases="$PGDATABASE $backend_database" \
  -c windmill.first="$(grep -n -m 1 "^# BEGIN $ledger:" "$next" | cut -d: -f1)" \
  -c windmill.last="$(grep -n -m 1 "^# END $ledger\$" "$next" | cut -d: -f1)" \
  postgres > /dev/null 2>&1 <<SQL
copy (
  with kept as (
    -- The superuser on its database, and the backend's role on its own.
    select * from unnest(string_to_array(current_setting('windmill.roles'), ' '),
                         string_to_array(current_setting('windmill.databases'), ' ')) as kept(role, home)
  ), kept_rule as (
    select role, rule_number, type, auth_method in ('trust', 'scram-sha-256', 'md5', 'password') as admits,
      -- It may apply to the role on its database: by name, keyword, group or pattern, from any address.
      exists (select from unnest(database) as named
              where named in ('all', 'sameuser', 'samerole', 'samegroup', home) or named !~ '^[a-z_][a-z0-9_]*\$')
        and exists (select from unnest(user_name) as named
                    where named in ('all', role) or named !~ '^[a-z_][a-z0-9_]*\$')
        as may_apply,
      -- It surely applies: to every database or the role's, every role or this one, from every address.
      (database @> '{all}' or database @> array[home]) and (user_name @> '{all}' or user_name @> array[role])
        and (type = 'local' or type = 'host' and address = 'all') as surely_applies
    from pg_hba_file_rules, kept
  )
  select
    -- It parses, and for each kept role, over the socket and over the network, of the rules that may apply to it on
    -- its database, the first that may turn it away or surely applies surely applies and admits it.
    not exists (select from pg_hba_file_rules where error is not null)
      and (select bool_and(coalesce((
             select admits from kept_rule
             where kept_rule.role = kept.role and (type = path or path = 'host' and type like 'host%') and may_apply
               and (not admits or surely_applies)
             order by rule_number limit 1), false))
           from kept, unnest(array['local', 'host']) as path),
    -- Every rule ahead of this block's first rejects, or names neither this database nor this role, by name, keyword,
    -- group or pattern.
    not exists (select from pg_hba_file_rules where error is not null)
      and block.first is not null
      and not exists (
        select from pg_hba_file_rules ahead
        where ahead.rule_number < block.first and ahead.auth_method <> 'reject'
          and (exists (select from unnest(ahead.database) as named
                       where named = current_setting('windmill.ledger') or named !~ '^[a-z_][a-z0-9_]*\$'
                         or named in ('all', 'sameuser', 'samerole', 'samegroup', 'replication'))
            or exists (select from unnest(ahead.user_name) as named
                       where named = current_setting('windmill.ledger') or named = 'all'
                         or named !~ '^[a-z_][a-z0-9_]*\$')))
  from (select min(rule_number) as first from pg_hba_file_rules
        where file_name = current_setting('hba_file')
          and line_number between current_setting('windmill.first')::int and current_setting('windmill.last')::int)
       as block
) to '$scratch/answer';

SQL
read -r admits clear 2> /dev/null < "$scratch/answer" ||
  fail "no Postgres here could read the rewritten pg_hba.conf, so it is left as it was"
[[ "$admits" == t ]] ||
  fail "the rewritten pg_hba.conf would not admit the superuser and the backend's role to their own databases, so it is left as it was"
[[ "$clear" == t ]] ||
  fail "a rule ahead of the $ledger block in pg_hba.conf could admit a role to it, so the file is left as it was, for that rule to be removed by hand"

# A rewrite equal to the live file leaves it as it is. The file this run found goes beside it whole, under its own name
# only once copied, before the rewrite takes its place. Either way the live file is reloaded and must hold, since a
# file on disk is the one in force from the next reload or restart on.
coproc HELD { exec psql -XAtq -v VERBOSITY=sqlstate 2>&1; }
held "select 'held';" held ||
  fail "no session of the superuser could be held open, so pg_hba.conf is left as it was"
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
  closed && break
  sleep 0.1
done
closed && admitted || take_back "the reloaded rules did not hold for the superuser and the backend's role"
replaced=
rm -f "$hba.previous"
held_input=${HELD[1]}
exec {held_input}>&-
wait "$HELD_PID" || true

# 2. The role takes the password the service is given on every run, so rotating the secret rotates it. A statement
#    below carries the password, so this session logs no statement on the server, even one that fails or runs long,
#    and psql reports an error by its SQLSTATE alone.
psql -XAq -v ON_ERROR_STOP=1 -v ledger="$ledger" -v password_variable="$password_variable" <<'SQL' \
  || fail "the role or the database could not be created"
\set VERBOSITY sqlstate
set log_statement = 'none';
set log_min_error_statement = panic;
set log_min_duration_statement = -1;
\getenv password :password_variable
select format('create role %I', :'ledger') where not exists (select from pg_roles where rolname = :'ledger') \gexec
alter role :"ledger" with login nosuperuser nocreatedb nocreaterole noreplication nobypassrls password :'password';
select format('create database %I owner %I', :'ledger', :'ledger')
  where not exists (select from pg_database where datname = :'ledger') \gexec
alter database :"ledger" owner to :"ledger";
revoke all on database :"ledger" from public;
SQL

# 3. The ledger's own credentials work; over the network, the path this one-shot has, the superuser and the backend's
#    role are refused the ledger's database, the ledger's role their databases and every other ledger's, and the role
#    of every other ledger whose block stands in pg_hba.conf, refused by its own rules every database but its own, the
#    ledger's database; and both still reach their own. The socket's rules are the ones step 1 read from Postgres's
#    own parse.
PGPASSWORD=${!password_variable} psql -XAtq "dbname=$ledger user=$ledger" -c 'select 1' > /dev/null 2>&1 ||
  fail "the role $ledger cannot sign in to its database"
pairs=("$PGUSER $ledger" "$backend_role $ledger" "$ledger $PGDATABASE" "$ledger $backend_database")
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
admitted || fail "the superuser or the backend's role no longer reaches its own database"

printf 'PASS %s database: provisioned, refused to the backend role (rules %s)\n' "$ledger" "$outcome"
