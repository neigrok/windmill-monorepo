#!/usr/bin/env bash
# One ledger's database: the database named by the first argument, owned by a role of the same name that signs in with
# the password in the variable named by the second, and closed to the backend's role by the pg_hba.conf rules in the
# file named by the third. The compose one-shots subscriptions-db and ai-db run it for windmill_subscriptions and
# windmill_ai on every `up`, before anything uses the database, under an init that hands it the stop signal, as the
# cluster's OS user with the cluster's volume mounted, so it can rewrite pg_hba.conf. Every step can run again.
#
# psql reaches the cluster as the backend does: PGHOST, PGUSER (the backend's role, the cluster's superuser),
# PGPASSWORD and PGDATABASE (the backend's database) are the backend's.
set -euo pipefail

# What this run has put beside the live pg_hba.conf or in its place, for any way out of the script, a stop among them,
# to take away or put back. The traps come first, so no stop finds the script without them, and putting back holds
# until the previous rules are in force again, so a stop in the middle of it only runs it again.
hba=
scratch=
candidate=
previous=
replaced=
reloaded=

put_back() {
  [[ -z "$previous" ]] || mv "$previous" "$hba"
  previous=
  [[ -z "$reloaded" ]] || held 'select pg_reload_conf();'
  replaced=
}

finish() {
  set +e
  [[ -z "$replaced" ]] || put_back
  [[ -z "$candidate" ]] || rm -f "$candidate"
  [[ -z "$previous" ]] || rm -f "$previous"
  [[ -z "$scratch" ]] || rm -rf "$scratch"
}
trap finish EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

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

fail() {
  printf 'FAIL %s database: %s\n' "$ledger" "$1" >&2
  exit 1
}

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

# Through the session held open across the reload, from which a reload never takes the connection away.
held() {
  printf '%s\n' "$1" >&"${HELD[1]}"
  read -r -t 10 held_answer <&"${HELD[0]}"
}

# 1. The rules go in first, so the database never exists without them. Each ledger's rules stand between markers of
#    their own, and the ledgers' blocks lead pg_hba.conf, where the first matching line decides, in the order of their
#    names: every run for either ledger writes the same file, so a run that changes no rule leaves it as it is. The
#    rewrite is read by a Postgres of this one-shot's own, never the cluster's, before it may replace the live file:
#    it must parse, its first rule for the backend's role on the backend's database must not reject it, and what
#    stands ahead of this ledger's block must admit nothing to the ledger's database or role. Only a rewrite that
#    passes replaces the live file, in one rename. Until the reloaded rules are seen to hold, any way out of this
#    script puts the previous file back, in force where the rewrite was.
hba=$(psql -XAtq -c 'show hba_file') || fail "the cluster does not answer the backend's role"
[[ -w "$hba" ]] || fail "the cluster's pg_hba.conf is not writable from this container"
scratch=$(mktemp -d)

# A run killed outright leaves its files beside pg_hba.conf, and the next run takes them away.
rm -f "$hba".next.?????? "$hba".previous.??????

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
candidate=$(mktemp "$hba.next.XXXXXX")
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
  }' "$hba" > "$candidate" || status=$?
case $status in
  0) ;;
  1) fail "pg_hba.conf holds a $ledger block with no end, so it is left as it was" ;;
  2) fail "pg_hba.conf holds a block marked as a ledger other than $named, so it is left as it was" ;;
  3) fail "pg_hba.conf holds another ledger's block with no end, so it is left as it was" ;;
  *) fail "pg_hba.conf could not be rewritten, so it is left as it was" ;;
esac

# Postgres reads the rewrite where it stands, beside the live file, so included files resolve as they would for the
# cluster: comments, continued lines and included files alike. Rules for one address are not the backend's path.
initdb --no-sync --no-instructions --auth=trust -D "$scratch/cluster" > "$scratch/initdb.log" 2>&1 ||
  fail "no Postgres could be set up here to read the rewritten pg_hba.conf, so it is left as it was"
postgres --single -j -D "$scratch/cluster" -c hba_file="$candidate" -c windmill.ledger="$ledger" \
  -c windmill.role="$PGUSER" -c windmill.database="$PGDATABASE" \
  -c windmill.first="$(grep -n -m 1 "^# BEGIN $ledger:" "$candidate" | cut -d: -f1)" \
  -c windmill.last="$(grep -n -m 1 "^# END $ledger\$" "$candidate" | cut -d: -f1)" \
  postgres > /dev/null 2>&1 <<SQL
copy (
  select
    -- It parses, and its first rule for the backend's role on its database, over the network and over the socket,
    -- admits it.
    not exists (select from pg_hba_file_rules where error is not null)
      and (select bool_and(coalesce((
             select auth_method <> 'reject' from pg_hba_file_rules
             where type = path and (path = 'local' or address = 'all')
               and (database @> '{all}' or database @> array[current_setting('windmill.database')])
               and (user_name @> '{all}' or user_name @> array[current_setting('windmill.role')])
             order by rule_number limit 1), false))
           from unnest(array['local', 'host']) as path),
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
[[ "$admits" == t ]] || fail "the rewritten pg_hba.conf would not admit the backend's role, so it is left as it was"
[[ "$clear" == t ]] ||
  fail "a rule ahead of the $ledger block in pg_hba.conf could admit a role to it, so the file is left as it was, for that rule to be removed by hand"

if cmp -s "$candidate" "$hba" && refused "$PGUSER" "$ledger"; then
  rules=unchanged
else
  coproc HELD { exec psql -XAtq -v VERBOSITY=sqlstate 2>&1; }
  held "select 'held';" && [[ "$held_answer" == held ]] ||
    fail "no session of the backend's role could be held open, so pg_hba.conf is left as it was"
  previous=$(mktemp "$hba.previous.XXXXXX")
  cp -p "$hba" "$previous"
  replaced=1
  mv "$candidate" "$hba"
  candidate=
  reloaded=1
  held 'select pg_reload_conf();' || fail "Postgres could not be asked to reload, so pg_hba.conf is left as it was"
  for _ in $(seq 50); do
    refused "$PGUSER" "$ledger" && break
    sleep 0.1
  done
  if ! refused "$PGUSER" "$ledger" || ! admitted; then
    put_back || true
    for _ in $(seq 50); do
      admitted && break
      sleep 0.1
    done
    admitted || fail "the reloaded rules turned the backend's role away, and the previous pg_hba.conf, back on disk, is not in force: follow \"Let the backend in again\" in backend/deploy/README.md"
    fail "the reloaded rules did not hold for the backend's role, so the previous pg_hba.conf is back in force"
  fi
  replaced=
  rm "$previous"
  previous=
  held_input=${HELD[1]}
  exec {held_input}>&-
  wait "$HELD_PID" || true
  rules=installed
fi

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

printf 'PASS %s database: provisioned, refused to the backend role (rules %s)\n' "$ledger" "$rules"
