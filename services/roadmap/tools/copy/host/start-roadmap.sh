#!/usr/bin/env bash
# Ops · roadmap copy's action start-roadmap on the host (services/roadmap/RUNBOOK.md, "Copy roadmap's data"): starts
# the roadmap service a run cut short left stopped, which no run starts on its own. Stdout carries a tar of compose's
# output, for the runner to seal; stderr only sentences this script writes. It holds the host's lock, so it never
# starts the service under a copy, which starts it itself when it ends, or under a deploy.
set -euo pipefail

# The host's lock (backend/deploy/README.md, "The host's lock").
lock_file='.vps-ops.lock'

work=''

say() {
  printf '%s %s\n' "$(date -u +%FT%TZ)" "$1"
  printf '%s\n' "$1" >&4
}

refuse() {
  say "Refused: $*."
  exit 1
}

finish() {
  local status=$?
  trap '' PIPE
  set +e

  exec 1> /dev/null 2>&4
  tar -C "$work" -cf - run.log >&3
  rm -rf "$work"

  exit "$status"
}

main() {
  work=$(mktemp -d)
  exec 3>&1 4>&2 1>> "$work/run.log" 2>&1
  trap finish EXIT

  local deployment=''
  while (($# > 0)); do
    if (($# < 2)); then
      refuse "$1 takes a value"
    fi
    case "$1" in
      --deployment) deployment=$2 ;;
      *) refuse "$1 is no argument of this script" ;;
    esac
    shift 2
  done
  cd "$deployment" || refuse "--deployment names no folder"

  exec 9> "$lock_file"
  if ! flock -n 9; then
    refuse "another operation holds the host's lock: a deploy, or a roadmap copy, which starts the service again" \
      "itself if it stopped it; dispatch again once it has ended"
  fi

  local services
  if ! services=$(docker compose config --services); then
    refuse "docker compose could not read the deployment's services; the sealed log says why"
  fi
  if ! grep -qx roadmap <<< "$services"; then
    refuse "the deployment has no roadmap service yet: deploy it first"
  fi
  local roadmap
  if ! roadmap=$(docker compose ps -a -q roadmap); then
    refuse "docker compose could not list the deployment's containers; the sealed log says why"
  fi
  if [ -z "$roadmap" ]; then
    refuse "the deployment holds no roadmap container: Deploy to VPS creates it"
  fi
  if [ "$(docker inspect --format '{{.State.Running}}' "$roadmap")" = true ]; then
    say "The roadmap service already runs."
    return 0
  fi

  say "Starting the roadmap service."
  if ! docker compose start roadmap; then
    refuse "docker compose could not start the roadmap service; the sealed log says why"
  fi

  # Compose waits for health only from v5, newer than the host's may be, so the script watches the container itself.
  local state_format='{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}unchecked{{end}}'
  local deadline=$((SECONDS + 120))
  local state status health refusal
  while true; do
    if ! state=$(docker inspect --format "$state_format" "$roadmap"); then
      refuse "docker could not read the roadmap container after starting it; the sealed log says why"
    fi
    status=${state% *}
    health=${state#* }

    if [ "$status" != running ]; then
      refusal="the roadmap service is not running: its container is $status"
      break
    fi
    case "$health" in
      healthy)
        say "The roadmap service runs again, healthy."
        return 0
        ;;
      unchecked)
        say "The roadmap service runs again; it has no health check, so nothing more was checked."
        return 0
        ;;
      unhealthy)
        refusal="the roadmap service runs, but its health check fails"
        break
        ;;
      starting) ;;
    esac
    if ((SECONDS >= deadline)); then
      refusal="the roadmap service runs, but its health was still $health after two minutes"
      break
    fi
    sleep 2
  done

  docker logs --tail 50 "$roadmap"
  refuse "$refusal; the sealed log holds its last lines"
}

main "$@" < /dev/null
