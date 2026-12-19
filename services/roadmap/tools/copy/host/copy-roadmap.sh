#!/usr/bin/env bash
# Ops · roadmap copy's run on the host (services/roadmap/RUNBOOK.md, "Copy roadmap's data"); roadmap's rows never leave
# it. Once the run ends, stdout carries one tar of the copy's report and every command's output, for the runner to seal,
# and stderr the sentences this script wrote, none worded from the data; held back until then, they show no stage's
# time in the public log. The sealed log has each sentence with its time. It holds the host's lock for its whole run.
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
probe='roadmap-copy-probe'
scratch_service='roadmap-copy-service'
copy_run='roadmap-copy-run'

# The host's lock (backend/deploy/README.md, "The host's lock"): held for the run's life, even once its connection is
# lost. A second run refuses while it is held; a deploy waits for it.
lock_file='.vps-ops.lock'

mib=1048576
# The kernel kills the run's containers before any live service's when the host runs short of memory.
oom_score_adj=500

# The bundle is padded to this, or past it to a whole MiB, so its sealed size says nothing of how much roadmap holds
# until the report and the log outgrow it.
bundle_floor=$((4 * mib))

work=''
holds_lock=false
loaded_images=()
restart_service=false

say() {
  printf '%s %s\n' "$(date -u +%FT%TZ)" "$1"
  printf '%s\n' "$1" >> "$work/public"
}

refuse() {
  say "Refused: $*."
  exit 1
}

# Runs on every exit, and runs to its end with the connection gone: removes what the run made, puts the roadmap service
# back as the run found it, then hands the runner the public sentences and the padded bundle.
finish() {
  local status=$?
  trap '' PIPE
  set +e

  if [ "$holds_lock" = true ]; then
    docker rm -f -v "$copy_run" "$scratch_service" "$probe" "$postgres" > /dev/null 2>&1
    docker network rm "$network" > /dev/null 2>&1
    local image
    for image in "${loaded_images[@]}"; do
      docker image rm "$image" > /dev/null 2>&1
    done

    if [ "$restart_service" = true ]; then
      if docker compose start roadmap; then
        say "The roadmap service runs again."
      else
        say "The roadmap service did not start again: dispatch Ops · roadmap copy with action start-roadmap."
        status=1
      fi
    fi
  fi

  exec 1> /dev/null 2>&4
  cat "$work/public" >&4
  local members=(run.log)
  if [ -s "$work/report.json" ]; then
    members+=(report.json)
  fi
  tar -C "$work" -cf "$work/bundle.tar" "${members[@]}"
  local size
  size=$(wc -c < "$work/bundle.tar")
  if [ "$size" -lt "$bundle_floor" ]; then
    head -c $((bundle_floor - size)) /dev/zero >> "$work/bundle.tar"
  else
    head -c $((mib - size % mib)) /dev/zero >> "$work/bundle.tar"
  fi
  cat "$work/bundle.tar" >&3
  rm -rf "$work"

  exit "$status"
}

main() {
  work=$(mktemp -d)
  exec 3>&1 4>&2 1>> "$work/run.log" 2>&1
  : > "$work/public"
  trap finish EXIT

  local deployment='' rehearse='' target='' origin='' capture='' capture_image_archive='' image_archive=''
  while (($# > 0)); do
    if (($# < 2)); then
      refuse "$1 takes a value"
    fi
    # The files the run brought are named from the folder it started in, which it leaves for the deployment's.
    case "$1" in
      --deployment) deployment=$2 ;;
      --rehearse) rehearse=$2 ;;
      --target) target=$2 ;;
      --app-origin) origin=$2 ;;
      --capture) capture=$(realpath -m -- "$2") ;;
      --capture-image-archive) capture_image_archive=$(realpath -m -- "$2") ;;
      --image-archive) image_archive=$(realpath -m -- "$2") ;;
      *) refuse "$1 is no argument of this script" ;;
    esac
    shift 2
  done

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
    refuse "--capture names no executable at $capture, so the C++ server's answers cannot be captured"
  fi
  if [ ! -f "$capture_image_archive" ]; then
    refuse "the capture runs in the image the run brings, and no file is at $capture_image_archive"
  fi
  if [ "$target" = scratch ] && [ "$rehearse" = false ]; then
    refuse "a copy commits only into the service's database; rehearse into a scratch one"
  fi
  if [ "$target" = scratch ] && [ ! -f "$image_archive" ]; then
    refuse "a scratch target is copied into by the roadmap image the run brings, and no file is at $image_archive"
  fi
  if [ "$target" = service ] && [ -n "$image_archive" ]; then
    refuse "the service's database is copied into by the service's own image, never by one the run brings"
  fi
  cd "$deployment" || refuse "--deployment names no folder"

  exec 9> "$lock_file"
  if ! flock -n 9; then
    refuse "another operation holds the host's lock: a deploy, or a roadmap copy, which runs on to its end even when" \
      "its connection was lost; dispatch again once it has ended"
  fi
  holds_lock=true

  say "Reading the deployment."
  local db
  if ! db=$(docker compose ps -q db); then
    refuse "docker compose could not list the deployment's containers; the sealed log says why"
  fi
  if [ -z "$db" ]; then
    refuse "the deployment runs no db service"
  fi
  local postgres_image cpp_database
  postgres_image=$(docker inspect --format '{{.Config.Image}}' "$db")
  if ! cpp_database=$(docker exec "$db" printenv POSTGRES_DB); then
    refuse "the db container's environment names no POSTGRES_DB, the C++ server's database"
  fi
  local postgres_command
  mapfile -t postgres_command < <(docker inspect --format '{{join .Config.Cmd "\n"}}' "$db")
  local server
  if ! server=$(docker compose ps -q server); then
    refuse "docker compose could not list the deployment's containers; the sealed log says why"
  fi
  if [ -z "$server" ]; then
    refuse "the deployment runs no server service, whose image answers as the C++ server"
  fi
  local server_image
  server_image=$(docker inspect --format '{{.Config.Image}}' "$server")
  local password
  password=$(od -An -tx1 -N16 /dev/urandom | tr -d ' \n')
  local source_url="postgresql://postgres:$password@$postgres:5432/source"

  local copy_image target_url roadmap=''
  local copy_networks=()
  if [ "$target" = service ]; then
    say "Reading the roadmap service's image, database and networks from its container."
    local services
    if ! services=$(docker compose config --services); then
      refuse "docker compose could not read the deployment's services; the sealed log says why"
    fi
    if ! grep -qx roadmap <<< "$services"; then
      refuse "the deployment has no roadmap service yet: deploy it first, or rehearse into a scratch database"
    fi
    if ! roadmap=$(docker compose ps -a -q roadmap); then
      refuse "docker compose could not list the deployment's containers; the sealed log says why"
    fi
    if [ -z "$roadmap" ]; then
      refuse "this deployment holds no roadmap container yet: rehearse into a scratch database"
    fi
    copy_image=$(docker inspect --format '{{.Config.Image}}' "$roadmap")
    target_url=$(docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "$roadmap" |
      sed -n 's/^ROADMAP_DATABASE_URL=//p')
    # shellcheck disable=SC2016 # Go template variables, for docker to expand.
    local networks_format='{{range $name, $network := .NetworkSettings.Networks}}{{println $name}}{{end}}'
    mapfile -t copy_networks < <(docker inspect --format "$networks_format" "$roadmap" | sed '/^$/d')
    if [ -z "$target_url" ]; then
      refuse "the roadmap container's environment holds no ROADMAP_DATABASE_URL"
    fi
    local target_database=${target_url##*/}
    if [ "${target_database%%\?*}" = "$cpp_database" ]; then
      refuse "the roadmap container's ROADMAP_DATABASE_URL names $cpp_database, the C++ server's database"
    fi
    if ! docker run --rm --pull never --memory $((64 * mib)) --network none --entrypoint sh "$copy_image" \
      -c 'command -v roadmap-copy'; then
      refuse "the roadmap service's image $copy_image does not carry roadmap-copy: deploy a commit whose image does"
    fi

    # The store's state, read before anything stops: a store that holds a copy or was never opened refuses the copy,
    # and stopping the service for it would cost an outage for nothing.
    docker rm -f -v "$probe" > /dev/null 2>&1 || true
    TARGET_URL=$target_url docker create --name "$probe" --network "${copy_networks[0]}" --memory $((64 * mib)) \
      --memory-swap $((64 * mib)) --oom-score-adj "$oom_score_adj" -e TARGET_URL -i --entrypoint sh "$postgres_image" \
      -c 'psql "$TARGET_URL" -X -q -At -v ON_ERROR_STOP=1 -f -'
    local probe_network
    for probe_network in "${copy_networks[@]:1}"; do
      docker network connect "$probe_network" "$probe"
    done
    local store_state
    store_state=$(docker start -a -i "$probe" <<'SQL'
select to_regclass('sync.scopes') is not null as migrated \gset
\if :migrated
select case when exists (select 1 from sync.scopes) then 'holds' else 'empty' end;
\else
select 'unmigrated';
\endif
SQL
    ) || true
    docker rm -f -v "$probe" > /dev/null
    case "$store_state" in
      empty) ;;
      holds) refuse "the service's store holds roadmap already, so a copy into it refuses; the run stopped nothing" ;;
      unmigrated) refuse "the service's store was never opened: deploy the service, which opens it, first" ;;
      *) refuse "the service's store could not be read; the sealed log says why" ;;
    esac
  fi

  say "Measuring roadmap's tables in production's database."
  local table_list="${tables[*]} ${server_tables[*]}"
  local measured
  measured=$(docker exec "$db" sh -c \
    'psql -X -q -At -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "$1"' sh \
    "select coalesce(sum(pg_total_relation_size(format('public.%I', name)::regclass)), 0)
     from unnest(string_to_array('$table_list', ' ')) as name")
  echo "measured: production's database holds $measured bytes for the tables restored, indexes included"

  # Memory, from the measured bytes M. The run's Postgres keeps its data in a tmpfs, charged to its own limit beside
  # its 64 MiB of shared buffers and its backends: the restore (about M once restored with its indexes), then the
  # capture's clone of it or the scratch target, WAL bounded at 64 MiB and four databases' catalogs; 4 M and 192 MiB
  # hold them. The capture's reader holds the answers, and the copy the snapshot, the answers and the rows it writes.
  # The busiest moment is the Postgres beside the larger of the capture's two containers, the scratch service and the
  # copy. The host must have that free, with a margin for its own swings; the run's containers are the first the
  # kernel kills should a live service outgrow it meanwhile.
  local tmpfs_bytes=$((4 * measured + 192 * mib))
  local postgres_memory=$((tmpfs_bytes + 192 * mib))
  local server_memory=$((256 * mib))
  local reader_memory=$((128 * mib + 4 * measured))
  local service_memory=$((192 * mib))
  local copy_memory=$((256 * mib + 6 * measured))
  local beside=$((server_memory + reader_memory))
  if [ "$copy_memory" -gt "$beside" ]; then
    beside=$copy_memory
  fi
  if [ "$service_memory" -gt "$beside" ]; then
    beside=$service_memory
  fi
  local memory_need=$((postgres_memory + beside))
  local memory_margin=$((256 * mib))
  local available_kib
  available_kib=$(sed -n 's/^MemAvailable: *\([0-9][0-9]*\) kB$/\1/p' /proc/meminfo)
  if [ -z "$available_kib" ]; then
    refuse "the host's free memory could not be read from /proc/meminfo"
  fi
  local memory_free=$((available_kib * 1024))
  echo "memory: $memory_free bytes available; the run's limits reach $memory_need bytes at their busiest" \
    "(Postgres $postgres_memory with a $tmpfs_bytes tmpfs, beside $beside), with $memory_margin to spare"
  if [ "$memory_free" -lt $((memory_need + memory_margin)) ]; then
    refuse "the host has too little memory free to run beside the live services; the sealed log has the numbers"
  fi

  # Disk: the images loaded (twice their archives' unpacked size, the layers and their unpacked copies) under Docker's
  # root, and the answers, the report and the bundle in the run's folder, each with a margin.
  local unpacked=0 archive
  for archive in "$capture_image_archive" "$image_archive"; do
    if [ -n "$archive" ]; then
      unpacked=$((unpacked + $(gzip -l "$archive" | awk 'NR == 2 { print $2 }')))
    fi
  done
  local docker_root
  docker_root=$(docker info --format '{{.DockerRootDir}}')
  local docker_need=$((2 * unpacked + 512 * mib))
  local work_need=$((8 * measured + bundle_floor + 64 * mib))
  local docker_free work_free docker_mount work_mount
  if ! docker_free=$(df --output=avail -B1 "$docker_root" | tail -n 1) ||
    ! work_free=$(df --output=avail -B1 "$work" | tail -n 1) ||
    ! docker_mount=$(df --output=target "$docker_root" | tail -n 1) ||
    ! work_mount=$(df --output=target "$work" | tail -n 1); then
    refuse "the host's free disk could not be read; the sealed log says why"
  fi
  if [ "$docker_mount" = "$work_mount" ]; then
    docker_need=$((docker_need + work_need))
    work_need=0
  fi
  echo "disk: $docker_free bytes free under $docker_root for $docker_need; $work_free free under $work for $work_need"
  if [ "$docker_free" -lt "$docker_need" ] || [ "$work_free" -lt "$work_need" ]; then
    refuse "the host's disk lacks room for the run; the sealed log has the numbers"
  fi

  if [ "$target" = scratch ]; then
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

  # Its WAL and shared buffers kept small: nothing here is replicated or survives the run.
  say "Starting the run's own Postgres, on a network with no way out."
  docker rm -f -v "$copy_run" "$scratch_service" "$postgres" > /dev/null 2>&1 || true
  docker network rm "$network" > /dev/null 2>&1 || true
  docker network create --internal "$network"
  POSTGRES_PASSWORD=$password docker run -d --name "$postgres" --network "$network" \
    --memory "$postgres_memory" --memory-swap "$postgres_memory" --oom-score-adj "$oom_score_adj" \
    --tmpfs "/scratch:size=$tmpfs_bytes,mode=1777" -e PGDATA=/scratch/data -e POSTGRES_PASSWORD -e POSTGRES_DB=source \
    "$postgres_image" "${postgres_command[@]}" -c shared_buffers=64MB -c wal_level=minimal -c max_wal_senders=0 \
    -c max_wal_size=32MB -c min_wal_size=32MB -c fsync=off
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
  echo "restored: the run's Postgres holds $(docker exec "$postgres" du -sb /scratch/data | cut -f1) bytes"

  say "Capturing the C++ server's answers through a scratch C++ server's doors, over a clone of the restore."
  mkdir "$work/answers"
  if ! "$capture" --network "$network" --postgres "$postgres" --source source --server-image "$server_image" \
    --capture-image "$capture_image" --server-memory "$server_memory" --reader-memory "$reader_memory" \
    --oom-score-adj "$oom_score_adj" --app-origin "$origin" --answers "$work/answers"; then
    refuse "the C++ server's answers could not be captured; the sealed log says why"
  fi
  chmod -R a+rX "$work/answers"

  if [ "$target" = scratch ]; then
    say "Starting the service once on a scratch database, as it starts on its own, then stopping it."
    docker exec "$postgres" createdb -U postgres target
    local secret
    secret=$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')
    ROADMAP_DATABASE_URL=$target_url ROADMAP_PLATFORM_SECRET=$secret ROADMAP_INTERNAL_SECRET=$secret \
      docker run -d --name "$scratch_service" --network "$network" --memory "$service_memory" \
      --memory-swap "$service_memory" --oom-score-adj "$oom_score_adj" -e ROADMAP_DATABASE_URL \
      -e WINDMILL_APP_URL="$origin" -e WINDMILL_API_URL="$origin" -e ROADMAP_PLATFORM_URL=http://127.0.0.1:9 \
      -e ROADMAP_PLATFORM_SECRET -e ROADMAP_INTERNAL_SECRET \
      -v "$PWD/web:/srv/windmill-web:ro" -e WINDMILL_WEB_ROOT=/srv/windmill-web "$copy_image"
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
  elif [ "$(docker inspect --format '{{.State.Running}}' "$roadmap")" = true ]; then
    say "Stopping the roadmap service for the copy; the run starts it again when it ends."
    restart_service=true
    docker compose stop roadmap
  else
    echo "The roadmap service was found stopped, and the run leaves it so; action start-roadmap starts it."
  fi

  local copy_arguments=(--answers /answers --report /dev/stdout --app-origin "$origin")
  if [ "$rehearse" = true ]; then
    copy_arguments=(--rehearse "${copy_arguments[@]}")
    say "Rehearsing the copy into the $target database: it rolls back once every check has passed."
  else
    say "Copying into the service's database."
  fi
  SOURCE_DATABASE_URL=$source_url DATABASE_URL=$target_url docker create --name "$copy_run" --network "$network" \
    --memory "$copy_memory" --memory-swap "$copy_memory" --oom-score-adj "$oom_score_adj" \
    -e SOURCE_DATABASE_URL -e DATABASE_URL \
    -v "$work/answers:/answers:ro" "$copy_image" roadmap-copy "${copy_arguments[@]}"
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
