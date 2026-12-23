#!/usr/bin/env bash
# The host's half of Ops · roadmap copy (README.md beside this): copies roadmap's, gym's and journal's data out of the
# C++ server's database into three new databases, and gives them their services' names, all at once, only when all three
# copies passed every check. Until then nothing uses them, and a run that stops drops them.
#
#   copy-products.sh --rehearse <true|false> --images <archive> --deployment <folder>
#
# A rehearsal is the same run to its end; its new databases stand in the run's own Postgres, which goes with it, and
# not in production's. It reads production's database, writes nothing to it and stops nothing. The copy that counts stops
# the C++ server and any service of the three first. All stay down until the release starts them on what was copied, or
# start again, on what they had, when a copy stops: those too that a run killed outright had left down.
#
# The rows never leave the host, nor reach its disk but in the new databases themselves: the run's Postgres and files
# are in memory, and what the C++ server answers goes down a pipe. Once the run has ended, stdout carries one tar of its
# log and the three reports, for the runner to seal, and stderr the sentences this script wrote, none worded from the
# data; held back until then, they show no step's time in the public log.
set -euo pipefail

# What the run makes on the host. Each goes when it ends, and first, when a run killed outright left it behind.
network='products-copy'
scratch='products-copy-postgres'
old_server='products-copy-old-server'
puller='products-copy-pull'
copier='products-copy-run'
images=(windmill-copy-roadmap windmill-copy-gym windmill-copy-journal windmill-copy-pull)
folders='/dev/shm/products-copy'

# The tables of the C++ server's database that the copies, and the server that answers the pulls, read.
tables='^(users|ai_consent|sync_(scopes|spent|meta)|tree_ops|roadmap_.*|gym_.*|journal_(page|sync_state))$'

# The host's lock (backend/deploy/README.md, "The host's lock"), held for the run's life, even once its connection is
# lost. A second run refuses while it is held; a deploy waits for it.
lock_file='.vps-ops.lock'

mib=1048576
# Nothing a container prints is kept on the disk, and the kernel kills the run's containers before any live service's.
confined=(--rm --pull never --log-driver none --oom-score-adj 500)
# A server of the run ends by itself after this many seconds, should the script be killed outright.
lifetime=3600
# The bundle is padded to this, or past it to a whole MiB, so its sealed size says nothing of how much was copied.
bundle_floor=$((4 * mib))

work=''
may_sweep=false
rehearse=''
archive=''
deployment=''
halted=()
# Whether the three databases took their services' names: true, false, or unknown when their Postgres does not say.
kept=false
stopped=()
sentences=()

# A sentence goes to the sealed log with its time, and at the end to the public one. It is kept here until then: a full
# /dev/shm may lose the first, never the second, and stops nothing.
say() {
  sentences+=("$*")
  printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" || true
}

refuse() {
  say "Refused: $*."
  exit 1
}

# SQL from stdin to a database of a container's Postgres, as its superuser. Terse, an error leaves out the row it met.
sql() {
  docker exec -i "$1" sh -c \
    'exec psql -X -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=terse -U "$POSTGRES_USER" -d "$1"' sh "$2"
}

# Removes whatever this run or one before it made. Production's Postgres is written to by a copy that counts alone.
sweep() {
  docker rm -f -v "$copier" "$puller" "$old_server" "$scratch"
  docker network rm "$network"
  docker image rm "${images[@]}"
  find "${folders%/*}" -maxdepth 1 -name "${folders##*/}.*" ! -path "$work" -exec rm -rf {} +

  if [ "$rehearse" = false ]; then
    sql "$db" postgres << 'SQL'
drop database if exists windmill_roadmap_copy with (force);
drop database if exists windmill_gym_copy with (force);
drop database if exists windmill_journal_copy with (force);
drop role if exists products_copy;
SQL
  fi
}

# Runs on every exit, and to its end with the connection gone: removes what the run made, then hands the runner the
# public sentences and the padded bundle.
finish() {
  local status=$?
  trap '' PIPE HUP INT TERM
  set +e

  if [ "$may_sweep" = true ] && ! sweep; then
    say "Production's Postgres may still hold databases named windmill_*_copy, which nothing uses; the next copy drops them."
    status=1
  fi
  if [ "$kept" = false ] && ((${#halted[@]} > 0)); then
    say "Starting again on what they had: ${halted[*]}."
    if ! docker start "${halted[@]}"; then
      say "Not every one of them started: run docker start ${halted[*]} on the host."
    fi
  fi

  exec 1> /dev/null 2>&1
  local sentence size
  for sentence in "${sentences[@]}"; do
    echo "$sentence" >&4
  done

  # Measured, then sent as it is made: kept in /dev/shm, a bundle would be cut short when that is full.
  size=$(tar -C "$work" -cf - products-copy | wc -c)
  size=$(((size / mib + 1) * mib))
  if [ "$size" -lt "$bundle_floor" ]; then
    size=$bundle_floor
  fi
  { tar -C "$work" -cf - products-copy; cat /dev/zero; } | head -c "$size" >&3
  if [ "${PIPESTATUS[1]}" -ne 0 ]; then
    echo "The bundle left the host cut short: its reports may be incomplete, and its size may tell how much was copied." >&4
    status=1
  fi
  rm -rf "$work"

  exit "$status"
}

read_arguments() {
  while (($# > 1)); do
    case "$1" in
      --rehearse) rehearse=$2 ;;
      --images) archive=$(realpath -m -- "$2") ;;
      --deployment) deployment=$2 ;;
      *) refuse "$1 is no argument of this script" ;;
    esac
    shift 2
  done

  case "$rehearse" in
    true | false) ;;
    *) refuse "--rehearse is true or false" ;;
  esac
  if [ ! -f "$archive" ]; then
    refuse "--images names no file, and the copies run from the images the run brings"
  fi
  cd "$deployment" || refuse "--deployment names no folder"
}

take_lock() {
  exec 9> "$lock_file"
  if ! flock -n 9; then
    refuse "another operation holds the host's lock: a deploy, or a copy, which runs on to its end even when its" \
      "connection was lost; dispatch again once it has ended"
  fi
}

# Production's Postgres, and the C++ server's image: its container's own, which a stopped server keeps.
read_deployment() {
  say "Reading the deployment."
  local server
  if ! db=$(docker compose ps -q db) || ! server=$(docker compose ps -a -q server); then
    refuse "docker compose could not list the deployment's containers; the sealed log says why"
  fi
  if [ -z "$db" ]; then
    refuse "the deployment runs no db service"
  fi
  if [ -z "$server" ]; then
    refuse "the deployment holds no server container, whose image answers as the C++ server"
  fi

  postgres_image=$(docker inspect --format '{{.Image}}' "$db")
  mapfile -t postgres_command < <(docker inspect --format '{{join .Config.Cmd "\n"}}' "$db")
  server_image=$(docker inspect --format '{{.Image}}' "$server")
  source_database=$(docker exec "$db" printenv POSTGRES_DB)
}

# Gym's and journal's databases are made by a copy that counted, or by a release, whose C++ server answers no pull. Beside
# them roadmap's may stand from before, its service deployed and never opened to anyone; a copy sets that one aside.
refuse_second_copy() {
  local held
  held=$(sql "$db" postgres <<< "select string_agg(datname, ' and ' order by datname) from pg_database
                                 where datname in ('windmill_gym', 'windmill_journal')")
  if [ -n "$held" ]; then
    refuse "production's Postgres holds $held already: a copy has counted, or the release came first"
  fi
}

# Memory and disk, by M, what the tables take in production with their indexes. The run's Postgres keeps its data in a
# tmpfs charged to its own limit: the restore, the three new databases of a rehearsal, and bounded WAL. Beside it, at
# the busiest, stand the C++ server, the pull and one copy. A copy that counts asks for as much as its rehearsal did,
# though its databases are on the disk. README.md has the figures measured.
refuse_without_room() {
  local measured memory_free memory_need docker_root disk_free disk_need
  measured=$(sql "$db" "$source_database" <<< "select coalesce(sum(pg_total_relation_size(relid)), 0)
                                               from pg_stat_user_tables where relname ~ '$tables'")
  data_memory=$((192 * mib + 4 * measured))
  scratch_memory=$((data_memory + 96 * mib))
  server_memory=$((256 * mib))
  pull_memory=$((64 * mib))
  copy_memory=$((64 * mib + 6 * measured))

  memory_need=$((scratch_memory + server_memory + pull_memory + copy_memory))
  memory_free=$(($(awk '$1 == "MemAvailable:" { print $2 }' /proc/meminfo) * 1024))
  echo "memory: the tables take $measured bytes, the run at most $memory_need, and the host has $memory_free available"
  if [ "$memory_free" -lt $((memory_need + 256 * mib)) ]; then
    refuse "the host has too little memory free to run beside the live services; the sealed log has the numbers"
  fi

  # The images take their unpacked size twice, as layers and as files; a copy that counts writes its databases there too.
  docker_root=$(docker info --format '{{.DockerRootDir}}')
  disk_free=$(df --output=avail -B1 "$docker_root" | tail -n 1)
  disk_need=$((512 * mib + 2 * $(gzip -dc "$archive" | wc -c) + 6 * measured))
  echo "disk: the run may take $disk_need bytes under $docker_root, which has $disk_free free"
  if [ "$disk_free" -lt "$disk_need" ]; then
    refuse "the host's disk lacks room for the run; the sealed log has the numbers"
  fi
}

# What the C++ server took after the restore would be lost, and a database in use takes no other name. One that is down
# already was left so by a run killed outright, and counts too: should this one stop, it starts them all again.
halt_production() {
  local held
  held=$(docker compose ps -a -q |
    xargs docker inspect --format '{{index .Config.Labels "com.docker.compose.service"}} {{slice .Name 1}}')
  mapfile -t halted < <(awk '$1 ~ /^(server|roadmap|gym|journal)$/ { print $2 }' <<< "$held")
  if ((${#halted[@]} > 0)); then
    say "Stopping what writes to these products: ${halted[*]}."
    docker stop "${halted[@]}"
  fi
}

# Waits a minute at most for something the run started to answer the command given.
await() {
  local what=$1
  shift
  for _ in $(seq 60); do
    if "$@"; then
      return
    fi
    sleep 1
  done
  refuse "$what did not answer within a minute; the sealed log says why"
}

# The run's own Postgres, in memory, on a network with no way out. A Postgres and a server print into the sealed log.
start_postgres() {
  say "Starting the run's own Postgres."
  password=$(od -An -tx1 -N24 /dev/urandom | tr -d ' \n')
  docker network create --internal "$network"
  POSTGRES_PASSWORD=$password docker run "${confined[@]}" --name "$scratch" --network "$network" \
    --memory "$scratch_memory" --memory-swap "$scratch_memory" --tmpfs "/scratch:size=$data_memory,mode=1777" \
    -e PGDATA=/scratch/data -e POSTGRES_USER=postgres -e POSTGRES_PASSWORD -e POSTGRES_DB=source \
    --entrypoint timeout "$postgres_image" "$lifetime" docker-entrypoint.sh "${postgres_command[@]}" \
    -c shared_buffers=32MB -c wal_level=minimal -c max_wal_senders=0 -c max_wal_size=32MB -c min_wal_size=32MB \
    -c fsync=off -c log_error_verbosity=terse -c log_min_error_statement=panic 3>&- 4>&- 9>&- &

  await "The run's Postgres" docker exec "$scratch" pg_isready -q -h 127.0.0.1 -U postgres -d source
}

# The whole schema, then the rows of the tables read, all of them at one instant.
restore() {
  say "Restoring what the copies read of production's database into it."
  local name chosen=()
  while read -r name; do
    chosen+=("--table=public.$name")
  done < <(sql "$db" "$source_database" <<< "select relname from pg_stat_user_tables where relname ~ '$tables'")

  docker exec "$db" sh -c 'exec pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" --schema-only --no-owner --no-privileges' |
    sql "$scratch" source
  docker exec "$db" sh -c 'exec pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" --data-only --disable-triggers "$@"' sh \
    "${chosen[@]}" | sql "$scratch" source
}

# Each new database is its service's role's, which the deploy later gives a password; the copies sign in as a role of
# the run's own that acts as it. A failed statement is kept out of the server's log, for the password it may carry.
make_databases() {
  say "Making the three new databases, under names no service uses."
  sql "$target" postgres << SQL
set log_min_error_statement = panic;
select format('create role %I', name) from unnest(array['windmill_roadmap', 'windmill_gym', 'windmill_journal']) name
  where not exists (select from pg_roles where rolname = name) \gexec
create role products_copy login password '$password' in role windmill_roadmap, windmill_gym, windmill_journal;
create database windmill_roadmap_copy owner windmill_roadmap;
create database windmill_gym_copy owner windmill_gym;
create database windmill_journal_copy owner windmill_journal;
SQL
}

# The C++ server production ran, over the restore, with no mail, Sentry or AI key, serving the products the cut-over
# withholds. An account that is closing could not sign in to be pulled, so it is opened again there; no copy reads that.
start_old_server() {
  say "Starting the C++ server over the restore."
  sql "$scratch" source <<< 'update users set deleted_at = null, closes_at = null where deleted_at is not null'

  DATABASE_URL="postgresql://postgres:$password@$scratch:5432/source" \
    docker run "${confined[@]}" --name "$old_server" --network "$network" \
    --memory "$server_memory" --memory-swap "$server_memory" -e DATABASE_URL -e PORT=8080 \
    -e WINDMILL_APP_URL=http://127.0.0.1:8080 -e WINDMILL_API_URL=http://127.0.0.1:8080 -e WINDMILL_WITHHELD_PRODUCTS= \
    "$server_image" timeout "$lifetime" windmill_server 3>&- 4>&- 9>&- &

  await "The C++ server" docker exec "$old_server" curl -s -o /dev/null http://127.0.0.1:8080/
}

# One product's scope of every account that holds one, as that server answers it. Each signs in as the server signs it
# in: a session of 48 random hex digits, its sha256 kept, for a day.
pull() {
  sql "$scratch" source << SQL | docker run -i "${confined[@]}" --name "$puller" --network "$network" \
    --memory "$pull_memory" --memory-swap "$pull_memory" windmill-copy-pull --origin "http://$old_server:8080" --scope "self/$1"
with owners as (
  select distinct owner as id from sync_scopes where key like 'acct:%/$1'
), minted as materialized (
  select id, substr(md5(gen_random_uuid()::text) || md5(gen_random_uuid()::text), 1, 48) as session from owners
), signed_in as (
  insert into sessions (token_hash, user_id, expires_ms)
  select encode(sha256(convert_to(session, 'UTF8')), 'hex'), id, (extract(epoch from now()) * 1000)::bigint + 86400000
  from minted
)
select coalesce(json_agg(session), '[]') from minted;
SQL
}

# One product's copy into its new database, from its service's own image: the pulls on stdin, its report on stdout.
copy() {
  SOURCE_DATABASE_URL="postgresql://postgres:$password@$scratch:5432/source" \
    DATABASE_URL="postgresql://products_copy:$password@$target_host:5432/windmill_$1_copy?options=-c%20role%3Dwindmill_$1" \
    docker create -i "${confined[@]}" --name "$copier" --network "$network" --memory "$copy_memory" \
    --memory-swap "$copy_memory" -e SOURCE_DATABASE_URL -e DATABASE_URL "windmill-copy-$1" "$1-copy" >&2 || return
  if [ "$rehearse" = false ]; then
    docker network connect "$target_network" "$copier" >&2 || return
  fi
  docker start -a -i "$copier"
}

# A copy that stopped stops none after it, so one run names what every product has to say.
tell() {
  if [ "$2" -eq 0 ]; then
    say "The copy of $1 passed every check."
    return
  fi
  stopped+=("$1")
  if [ "$2" -eq 137 ]; then
    say "The copy of $1 was killed, as the kernel kills one that outgrows its memory; its report is empty."
    return
  fi
  say "The copy of $1 stopped; its sealed report names the step and the reason."
}

# The one moment a copy counts: the three names in one transaction, so all of them are taken or none. From here on a
# signal no longer ends the run, which would start the C++ server again beside copies that are kept.
name_databases() {
  trap '' PIPE HUP INT TERM
  sql "$target" postgres << 'SQL'
begin;
drop role products_copy;
select 'alter database windmill_roadmap rename to windmill_roadmap_unused'
  from pg_database where datname = 'windmill_roadmap' \gexec
alter database windmill_roadmap_copy rename to windmill_roadmap;
alter database windmill_gym_copy rename to windmill_gym;
alter database windmill_journal_copy rename to windmill_journal;
commit;
SQL
}

# What stands when that transaction failed, or its answer was lost, which says nothing of whether it committed. Whoever
# drops the role first has decided: with the role gone, the names are taken, or that transaction can no longer take them.
ask_names() {
  local taken
  kept=unknown
  for _ in $(seq 60); do
    if taken=$(sql "$target" postgres << 'SQL'
set lock_timeout = '5s';
drop role if exists products_copy;
select case when exists (select from pg_database where datname = 'windmill_gym') then 'true' else 'false' end;
SQL
    ); then
      kept=$taken
      return
    fi
    sleep 1
  done
}

main() {
  work=$(mktemp -d "$folders.XXXXXX")
  mkdir "$work/products-copy"
  exec 3>&1 4>&2 1>> "$work/products-copy/run.log" 2>&1
  trap finish EXIT

  read_arguments "$@"
  take_lock
  read_deployment
  may_sweep=true
  sweep || true

  if [ "$rehearse" = true ]; then
    target=$scratch
    target_host=$scratch
  else
    refuse_second_copy
    target=$db
    target_host=$(docker inspect --format '{{slice .Name 1}}' "$db")
    # shellcheck disable=SC2016 # Go template variables, for docker to expand.
    target_network=$(docker inspect --format '{{range $name, $_ := .NetworkSettings.Networks}}{{println $name}}{{end}}' \
      "$db" | head -n 1)
  fi
  refuse_without_room

  say "Loading the images the run brought."
  docker load -i "$archive"
  if [ "$rehearse" = false ]; then
    halt_production
  fi
  start_postgres
  restore
  make_databases

  # Roadmap's rows are read as production holds them, so before a server runs over the restore.
  local report="$work/products-copy" copied=0
  copy roadmap < /dev/null > "$report/roadmap.json" || copied=$?
  tell roadmap "$copied"

  start_old_server
  local product
  for product in gym journal; do
    copied=0
    pull "$product" | copy "$product" > "$report/$product.json" || copied=$?
    tell "$product" "$copied"
  done

  if ! docker inspect "$old_server" > /dev/null; then
    say "The run's C++ server ended before the pulls did: the kernel kills one that outgrows its memory."
  fi
  if ((${#stopped[@]} > 0)); then
    refuse "the three are kept together or not at all, and ${stopped[*]} stopped; no service's database was made"
  fi
  if name_databases; then
    kept=true
  else
    ask_names
  fi
  if [ "$kept" = unknown ]; then
    refuse "the answer to the transaction that names the three databases was lost, and their Postgres does not say" \
      "whether it committed. What was stopped stays down: once Postgres answers, dispatch again, which refuses if the" \
      "names are taken and copies anew if not"
  fi
  if [ "$kept" = false ]; then
    refuse "the three databases could not take their services' names, so none did; the sealed log says why"
  fi
  if [ "$rehearse" = true ]; then
    say "The rehearsal passed: all three were copied and named in the run's own Postgres, which goes with it."
    return
  fi
  say "All three copies are kept: production's Postgres holds windmill_roadmap, windmill_gym and windmill_journal. What" \
    "was stopped stays down until the release."
}

main "$@" < /dev/null
