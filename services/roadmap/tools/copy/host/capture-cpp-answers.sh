#!/usr/bin/env bash
# The C++ server's answers roadmap-copy holds the service's reads to (services/roadmap/RUNBOOK.md, "Copy roadmap's
# data"), read from a scratch C++ server over a clone of the run's restore, so the copy's source and the answers are one
# state. Copy-roadmap.sh runs it:
#
#   capture-cpp-answers.sh --network <name> --postgres <container> --source <database> --server-image <image> \
#     --capture-image <image> --server-memory <bytes> --reader-memory <bytes> --oom-score-adj <score> \
#     --app-origin <origin> --answers <folder>
#
# The server is the deployment's own image on the run's internal network alone, with no mail, Sentry or AI key: it
# reaches neither production's database nor anything outside. It signs in to the run's Postgres as a role that may
# connect to the clone alone, so nothing it writes reaches the copy's source. Sessions and MCP keys are minted in the
# clone alone, and the capture image reads through the server's doors.
set -euo pipefail

# What the capture makes, each removed when it ends with the volumes its images declare.
server='roadmap-copy-cpp-server'
reader='roadmap-copy-capture'
clone='capture'
role='roadmap_copy_capture'

postgres=''

fail() {
  echo "capture-cpp-answers.sh: $1" >&2
  exit 1
}

finish() {
  local status=$?
  set +e

  docker rm -f -v "$reader" "$server" > /dev/null 2>&1
  if [ -n "$postgres" ]; then
    docker exec "$postgres" dropdb -U postgres --if-exists "$clone"
    docker exec "$postgres" psql -X -q -U postgres -d postgres -c "drop role if exists $role"
  fi

  exit "$status"
}

main() {
  local -A options=(
    [--network]='' [--postgres]='' [--source]='' [--server-image]='' [--capture-image]=''
    [--server-memory]='' [--reader-memory]='' [--oom-score-adj]='' [--app-origin]='' [--answers]=''
  )
  while (($# > 0)); do
    if (($# < 2)); then
      fail "$1 takes a value"
    fi
    if [ -z "${options[$1]+known}" ]; then
      fail "$1 is no option"
    fi
    options[$1]=$2
    shift 2
  done
  local name
  for name in "${!options[@]}"; do
    if [ -z "${options[$name]}" ]; then
      fail "$name is required"
    fi
  done
  local network=${options[--network]} source=${options[--source]} origin=${options[--app-origin]}
  local oom_score_adj=${options[--oom-score-adj]}
  postgres=${options[--postgres]}
  trap finish EXIT

  # The clone, whose closing accounts are opened again: their close keeps them from signing in, and from the MCP keys
  # the capture reads as them, while no roadmap read of the C++ server looks at it. Copied file by file, its WAL stays
  # small. The server's role may connect to it, and to no database that holds the copy's source.
  local password
  password=$(od -An -tx1 -N16 /dev/urandom | tr -d ' \n')
  docker rm -f -v "$reader" "$server" > /dev/null 2>&1 || true
  docker exec "$postgres" dropdb -U postgres --if-exists "$clone"
  docker exec "$postgres" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d postgres \
    -c "drop role if exists $role" \
    -c "create role $role login password '$password'" \
    -c "revoke connect on database $source from public"
  docker exec "$postgres" createdb -U postgres --strategy=file_copy --owner "$role" -T "$source" "$clone"
  docker exec "$postgres" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d "$clone" \
    -c "revoke connect on database $clone from public" \
    -c "grant usage on schema public to $role" \
    -c "grant select, insert, update, delete on all tables in schema public to $role" \
    -c "grant usage, select, update on all sequences in schema public to $role" \
    -c 'update users set deleted_at = null, closes_at = null where deleted_at is not null'
  echo "cloned: the run's Postgres holds $(docker exec "$postgres" sh -c 'du -sb "$PGDATA"' | cut -f1) bytes"

  local server_image=${options[--server-image]}
  local sync_schema
  sync_schema=$(docker run --rm --pull never --memory 64m --memory-swap 64m --network none --entrypoint cat \
    "$server_image" /app/sync-compatibility.json | sed -n 's/.*"schema": *\([0-9][0-9]*\).*/\1/p')
  if [ -z "$sync_schema" ]; then
    fail "the server image $server_image names no sync schema in /app/sync-compatibility.json"
  fi

  # WINDMILL_WITHHELD_PRODUCTS empty: the server serves roadmap, which a build of the cut-over withholds.
  local server_memory=${options[--server-memory]}
  DATABASE_URL="postgresql://$role:$password@$postgres:5432/$clone" docker run -d --name "$server" \
    --network "$network" --memory "$server_memory" --memory-swap "$server_memory" --oom-score-adj "$oom_score_adj" \
    -e DATABASE_URL -e PORT=8080 \
    -e WINDMILL_APP_URL="$origin" -e WINDMILL_API_URL="$origin" -e WINDMILL_WITHHELD_PRODUCTS= \
    "$server_image" windmill_server
  local attempt answered
  for attempt in $(seq 60); do
    if [ "$(docker inspect --format '{{.State.Running}}' "$server")" != true ]; then
      docker logs "$server" >&2
      fail "the scratch C++ server stopped before it answered"
    fi
    answered=$(docker exec "$server" curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8080/ || true)
    if [ -n "$answered" ] && [ "$answered" != 000 ]; then
      break
    fi
    if [ "$attempt" -eq 60 ]; then
      docker logs "$server" >&2
      fail "the scratch C++ server did not answer within a minute"
    fi
    sleep 1
  done

  # Each owner of an alive roadmap, signed in to the clone as the server signs in: a session of 48 random hex digits,
  # its sha256 kept, for a day. The capture reads as them, then as nobody.
  local reader_memory=${options[--reader-memory]}
  docker exec "$postgres" psql -X -q -At -v ON_ERROR_STOP=1 -U postgres -d "$clone" -c "
    with owners as (
      select owner as id, json_agg(substr(key, 6) order by key) as trees
      from sync_scopes where kind = 'tree' and state = 'alive' group by owner
    ), minted as materialized (
      select id, trees, substr(md5(gen_random_uuid()::text) || md5(gen_random_uuid()::text), 1, 48) as session
      from owners
    ), signed_in as (
      insert into sessions (token_hash, user_id, expires_ms)
      select encode(sha256(convert_to(session, 'UTF8')), 'hex'), id,
             (extract(epoch from now()) * 1000)::bigint + 86400000
      from minted
    )
    select coalesce(json_agg(json_build_object('id', id, 'session', session, 'trees', trees) order by id), '[]')
    from minted" |
    docker run -i --rm --name "$reader" --network "$network" --memory "$reader_memory" --memory-swap "$reader_memory" \
      --oom-score-adj "$oom_score_adj" --user "$(id -u):$(id -g)" -v "${options[--answers]}:/answers" \
      "${options[--capture-image]}" --origin "http://$server:8080" --sync-schema "$sync_schema" --out /answers
}

main "$@" < /dev/null
