#!/usr/bin/env bash
# Ops · roadmap copy's part on the host (services/roadmap/RUNBOOK.md, "Copy roadmap's data"); roadmap's rows never leave it.
# Stdout carries one tar of the copy's report and every command's output, for the runner to seal; stderr only sentences
# this script writes, none of them worded from the data.
set -euo pipefail

# The C++ server's tables roadmap-copy reads, restored from production's database in one snapshot.
tables=(
  users sync_scopes sync_spent tree_ops
  roadmap_trees roadmap_metas roadmap_nodes roadmap_edges roadmap_kinds roadmap_progress roadmap_pointers
  roadmap_subtasks roadmap_step_links roadmap_step_notes roadmap_step_notes_revisions
  roadmap_coach_threads roadmap_coach_messages roadmap_coach_proposals roadmap_coach_write_fates
)
# Beside them, in the same snapshot, what the scratch C++ server the capture runs needs to start: the sync epoch's row.
server_tables=(sync_meta)

# What the run makes on the host, each removed when it ends with the volumes its images declare, and first, when a run
# cut short left it behind.
network='roadmap-copy'
postgres='roadmap-copy-postgres'
scratch_service='roadmap-copy-service'
copy_run='roadmap-copy-run'

# The run's Postgres keeps its data in memory: the restore, the capture's clone of it and a scratch target, each about
# the size of roadmap's tables in production, so those may take a quarter of it.
tmpfs_mib=1024
tables_limit_bytes=$((tmpfs_mib * 1048576 / 4))

work=''
loaded_images=()
restart_service=false

say() {
  printf '%s\n' "$1" >&4
}

refuse() {
  say "Refused: $1."
  exit 1
}

# Runs on every exit: removes what the run made, puts the roadmap service back as the run found it, then hands the
# runner the bundle, padded to a whole MiB so its sealed size says nothing of how much roadmap holds.
finish() {
  local status=$?
  set +e

  docker rm -f -v "$copy_run" "$scratch_service" "$postgres" > /dev/null 2>&1
  docker network rm "$network" > /dev/null 2>&1
  local image
  for image in "${loaded_images[@]}"; do
    docker image rm "$image" > /dev/null
  done

  if [ "$restart_service" = true ]; then
    if docker compose start roadmap; then
      say "The roadmap service runs again."
    else
      say "The roadmap service did not start again: start it before anything else; the sealed log says why."
      status=1
    fi
  fi

  exec 1> /dev/null 2>&4
  local members=(run.log)
  if [ -s "$work/report.json" ]; then
    members+=(report.json)
  fi
  tar -C "$work" -cf "$work/bundle.tar" "${members[@]}"
  local size
  size=$(wc -c < "$work/bundle.tar")
  head -c $((1048576 - size % 1048576)) /dev/zero >> "$work/bundle.tar"
  cat "$work/bundle.tar" >&3
  rm -rf "$work"

  exit "$status"
}

main() {
  work=$(mktemp -d)
  exec 3>&1 4>&2 1>> "$work/run.log" 2>&1
  trap finish EXIT

  local deployment='' rehearse='' target='' origin='' capture='' capture_image_archive='' image_archive=''
  while (($# > 0)); do
    if (($# < 2)); then
      refuse "$1 takes a value"
    fi
    case "$1" in
      --deployment) deployment=$2 ;;
      --rehearse) rehearse=$2 ;;
      --target) target=$2 ;;
      --app-origin) origin=$2 ;;
      --capture) capture=$2 ;;
      --capture-image-archive) capture_image_archive=$2 ;;
      --image-archive) image_archive=$2 ;;
      *) refuse "$1 is no argument of this script" ;;
    esac
    shift 2
  done
  # The files the run brought are named from the folder it started in, which it leaves for the deployment's.
  case "$capture" in
    '' | /*) ;;
    *) capture=$PWD/$capture ;;
  esac
  case "$capture_image_archive" in
    '' | /*) ;;
    *) capture_image_archive=$PWD/$capture_image_archive ;;
  esac
  case "$image_archive" in
    '' | /*) ;;
    *) image_archive=$PWD/$image_archive ;;
  esac

  case "$rehearse" in
    true | false) ;;
    *) refuse "--rehearse is true or false" ;;
  esac
  case "$target" in
    scratch | service) ;;
    *) refuse "--target is scratch or service" ;;
  esac
  if [[ ! "$origin" =~ ^https?://[A-Za-z0-9.-]+(:[0-9]{1,5})?$ ]]; then
    refuse "--app-origin is an http or https origin"
  fi
  if [ ! -x "$capture" ]; then
    refuse "--capture names no executable, so the C++ server's answers cannot be captured"
  fi
  if [ ! -f "$capture_image_archive" ]; then
    refuse "the capture runs in the image the run brings, and --capture-image-archive names no file"
  fi
  if [ "$target" = scratch ] && [ "$rehearse" = false ]; then
    refuse "a copy commits only into the service's database; rehearse into a scratch one"
  fi
  if [ "$target" = scratch ] && [ ! -f "$image_archive" ]; then
    refuse "a scratch target is copied into by the roadmap image the run brings, and --image-archive names no file"
  fi
  if [ "$target" = service ] && [ -n "$image_archive" ]; then
    refuse "the service's database is copied into by the service's own image, never by one the run brings"
  fi
  cd "$deployment" || refuse "--deployment names no folder"

  say "Reading the deployment."
  local db
  db=$(docker compose ps -q db)
  if [ -z "$db" ]; then
    refuse "the deployment runs no db service"
  fi
  local postgres_image
  postgres_image=$(docker inspect --format '{{.Config.Image}}' "$db")
  local postgres_command
  mapfile -t postgres_command < <(docker inspect --format '{{join .Config.Cmd "\n"}}' "$db")
  local server
  server=$(docker compose ps -q server)
  if [ -z "$server" ]; then
    refuse "the deployment runs no server service, whose image answers as the C++ server"
  fi
  local server_image
  server_image=$(docker inspect --format '{{.Config.Image}}' "$server")
  local password
  password=$(od -An -tx1 -N16 /dev/urandom | tr -d ' \n')
  local source_url="postgresql://postgres:$password@$postgres:5432/source"

  local copy_image target_url
  local copy_networks=()
  if [ "$target" = service ]; then
    say "Reading the roadmap service's image, database and networks from compose."
    local read_status=0 roadmap
    roadmap=$(docker compose config --format json | python3 -c '
import json, sys
config = json.load(sys.stdin)
roadmap = config["services"].get("roadmap")
if roadmap is None:
    sys.exit(3)
url = (roadmap.get("environment") or {}).get("ROADMAP_DATABASE_URL")
if not url:
    sys.exit(4)
print(roadmap["image"])
print(url)
for name in roadmap.get("networks") or {"default": None}:
    print(config["networks"][name]["name"])
') || read_status=$?
    case "$read_status" in
      0) ;;
      3) refuse "this deployment holds no roadmap service yet: rehearse into a scratch database" ;;
      4) refuse "the roadmap service's environment holds no ROADMAP_DATABASE_URL" ;;
      *) refuse "compose's configuration could not be read; the sealed log says why" ;;
    esac
    local service_lines
    mapfile -t service_lines <<< "$roadmap"
    copy_image=${service_lines[0]}
    target_url=${service_lines[1]}
    copy_networks=("${service_lines[@]:2}")

    if ! docker image inspect "$copy_image" > /dev/null; then
      refuse "the roadmap service's image is not on this host: deploy it first"
    fi
    if ! docker run --rm --pull never --entrypoint sh "$copy_image" -c 'command -v roadmap-copy'; then
      refuse "the roadmap service's image does not carry roadmap-copy: deploy a commit whose image does"
    fi
  else
    say "Loading the roadmap image the run brought."
    copy_image=$(docker load -i "$image_archive" | sed -n 's/^Loaded image: //p')
    if [ -z "$copy_image" ]; then
      refuse "the roadmap archive the run brought loads no tagged image"
    fi
    loaded_images+=("$copy_image")
    target_url="postgresql://postgres:$password@$postgres:5432/target"
  fi

  say "Loading the capture image the run brought."
  local capture_image
  capture_image=$(docker load -i "$capture_image_archive" | sed -n 's/^Loaded image: //p')
  if [ -z "$capture_image" ]; then
    refuse "the capture archive the run brought loads no tagged image"
  fi
  loaded_images+=("$capture_image")

  say "Measuring roadmap's tables in production's database."
  local table_list="${tables[*]} ${server_tables[*]}"
  local tables_bytes
  tables_bytes=$(docker exec "$db" sh -c 'psql -X -q -At -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "$1"' sh \
    "select coalesce(sum(pg_total_relation_size(format('public.%I', name)::regclass)), 0)
     from unnest(string_to_array('$table_list', ' ')) as name")
  echo "roadmap's tables take $tables_bytes bytes in production's database; the run's Postgres holds $tmpfs_mib MiB"
  if [ "$tables_bytes" -gt "$tables_limit_bytes" ]; then
    refuse "roadmap's tables outgrow what the run's Postgres holds in memory; the sealed log has their size"
  fi

  say "Starting the run's own Postgres, on a network with no way out."
  docker rm -f -v "$copy_run" "$scratch_service" "$postgres" > /dev/null 2>&1 || true
  docker network rm "$network" > /dev/null 2>&1 || true
  docker network create --internal "$network"
  POSTGRES_PASSWORD=$password docker run -d --name "$postgres" --network "$network" \
    --memory "$((tmpfs_mib + 256))m" --memory-swap "$((tmpfs_mib + 256))m" --tmpfs "/scratch:size=${tmpfs_mib}m,mode=1777" \
    -e PGDATA=/scratch/data -e POSTGRES_PASSWORD -e POSTGRES_DB=source "$postgres_image" "${postgres_command[@]}"
  local attempt
  for attempt in $(seq 60); do
    if docker exec "$postgres" pg_isready -q -h 127.0.0.1 -U postgres; then
      break
    fi
    if [ "$attempt" -eq 60 ]; then
      refuse "the run's Postgres did not accept connections within a minute"
    fi
    sleep 1
  done

  say "Restoring production's schema, then roadmap's tables in one snapshot, into the run's Postgres."
  docker exec "$db" sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" --schema-only --no-owner --no-privileges' |
    docker exec -i "$postgres" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d source
  docker exec "$db" sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" --data-only --disable-triggers "$@"' sh \
    "${tables[@]/#/--table=public.}" "${server_tables[@]/#/--table=public.}" |
    docker exec -i "$postgres" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d source

  say "Capturing the C++ server's answers through a scratch C++ server's doors, over a clone of the restore."
  mkdir "$work/answers"
  if ! SOURCE_DATABASE_URL=$source_url "$capture" --network "$network" --postgres "$postgres" \
    --server-image "$server_image" --capture-image "$capture_image" --app-origin "$origin" --answers "$work/answers"; then
    refuse "the C++ server's answers could not be captured; the sealed log says why"
  fi
  chmod -R a+rX "$work/answers"

  if [ "$target" = scratch ]; then
    say "Starting the service once on a scratch database, as it starts on its own, then stopping it."
    docker exec "$postgres" createdb -U postgres target
    local secret
    secret=$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')
    ROADMAP_DATABASE_URL=$target_url ROADMAP_PLATFORM_SECRET=$secret ROADMAP_INTERNAL_SECRET=$secret \
      docker run -d --name "$scratch_service" --network "$network" -e ROADMAP_DATABASE_URL \
      -e WINDMILL_APP_URL="$origin" -e WINDMILL_API_URL="$origin" -e ROADMAP_PLATFORM_URL=http://127.0.0.1:9 \
      -e ROADMAP_PLATFORM_SECRET -e ROADMAP_INTERNAL_SECRET "$copy_image"
    for attempt in $(seq 60); do
      if [ "$(docker exec "$scratch_service" curl -fsS http://127.0.0.1:8087/health)" = '{"status":"ready"}' ]; then
        break
      fi
      if [ "$attempt" -eq 60 ]; then
        refuse "the service did not answer ready on the scratch database within a minute"
      fi
      sleep 1
    done
    docker stop "$scratch_service"
    if [ "$(docker inspect --format '{{.State.ExitCode}}' "$scratch_service")" != 0 ]; then
      refuse "the service did not stop clean on the scratch database"
    fi
  else
    if [ -n "$(docker compose ps -q --status running roadmap)" ]; then
      say "Stopping the roadmap service for the copy; the run starts it again when it ends."
      restart_service=true
      docker compose stop roadmap
    fi
  fi

  local copy_arguments=(--answers /answers --report /dev/stdout --app-origin "$origin")
  if [ "$rehearse" = true ]; then
    copy_arguments=(--rehearse "${copy_arguments[@]}")
    say "Rehearsing the copy into the $target database: it rolls back once every check has passed."
  else
    say "Copying into the service's database."
  fi
  SOURCE_DATABASE_URL=$source_url DATABASE_URL=$target_url docker create --name "$copy_run" --network "$network" \
    -e SOURCE_DATABASE_URL -e DATABASE_URL -v "$work/answers:/answers:ro" "$copy_image" roadmap-copy \
    "${copy_arguments[@]}"
  local copy_network
  for copy_network in "${copy_networks[@]}"; do
    docker network connect "$copy_network" "$copy_run"
  done
  local copied=0
  docker start -a "$copy_run" > "$work/report.json" || copied=$?

  if [ "$copied" -ne 0 ]; then
    say "The copy stopped: the sealed report names the step and the reason."
    return "$copied"
  fi
  if [ "$rehearse" = true ]; then
    say "The rehearsal passed every check and rolled back."
    return 0
  fi
  say "The copy passed every check and committed."
}

main "$@" < /dev/null
