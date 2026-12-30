#!/usr/bin/env bash
# repeat.sh <runs> <at once> <command…>: runs the command that often, that many at once, and prints how each red one ended.
set -uo pipefail
runs=$1 together=$2
shift 2
logs=$(mktemp -d)
export logs
printf '%s\0' "$@" >"$logs/command"
# shellcheck disable=SC2016
seq "$runs" | xargs -P "$together" -I{} bash -c '
  mapfile -d "" -t command <"$logs/command"
  if RUN={} timeout 300 "${command[@]}" >"$logs/{}.log" 2>&1; then rm "$logs/{}.log"; else echo "run {} red"; fi'
red=$(find "$logs" -name '*.log' | wc -l)
echo "REPEATED $runs times, $red red: $*"
for log in $(find "$logs" -name '*.log' | sort -V | head -6); do
  echo "---- $(basename "$log")"
  sed 's/\x1b\[[0-9;]*m//g' "$log" | grep -E 'STORY|not ok|Error|error|panicked|left|right|FAILED|expected|actual|waiting for' | cut -c1-1800 | head -90
done
