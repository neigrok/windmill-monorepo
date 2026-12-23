#!/usr/bin/env bash
# Runs backup-retention.sh over folders of made-up backups and compares its whole answer.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/backup-retention.sh
folders=$(mktemp -d)
trap 'rm -rf "$folders"' EXIT

backup() {
  printf 'dump' > "$folder/$1.dump"
}

verified() {
  backup "$1"
  printf '%s  backups/%s.dump\n' "$(sha256sum < "$folder/$1.dump" | cut -d ' ' -f 1)" "$1" > "$folder/$1.dump.sha256"
}

expect() {
  local answer
  answer=$(bash "$script" "$1" 20261122T000000Z "$folder")
  diff <(printf '%s\n' "$2") <(printf '%s\n' "$answer") || {
    printf 'FAIL backup retention: %s\n' "$3" >&2
    exit 1
  }
}

folder=$folders/usual
mkdir -p "$folder/restore-1"
verified products-20261003T170417Z-10
verified products-20261121T235959Z-20
verified products-20261122T000000Z-30
verified products-20261222T175743Z-40
verified subscriptions-20261003T170417Z-10
verified ai-20261003T170417Z-10
verified ai-20261004T170417Z-20
backup ai-20261114T183306Z-30
verified roadmap-20261003T170417Z-10
verified roadmap-20261222T175743Z-20
verified products-20261003T170417Z-before
printf 'note' > "$folder/before-the-move.sql"

listed='old      products-20261003T170417Z-10.dump  4 bytes
old      products-20261121T235959Z-20.dump  4 bytes
kept     products-20261122T000000Z-30.dump  4 bytes
kept     products-20261222T175743Z-40.dump  4 bytes
kept     subscriptions-20261003T170417Z-10.dump  4 bytes
old      ai-20261003T170417Z-10.dump  4 bytes
kept     ai-20261004T170417Z-20.dump  4 bytes
kept     ai-20261114T183306Z-30.dump  4 bytes
old      roadmap-20261003T170417Z-10.dump  4 bytes
kept     roadmap-20261222T175743Z-20.dump  4 bytes
left     before-the-move.sql  4 bytes
left     products-20261003T170417Z-before.dump  4 bytes
left     products-20261003T170417Z-before.dump.sha256  112 bytes'

expect list "$listed" 'what is old'
expect delete "${listed//old    /deleted}" 'a list deleted nothing, and a delete removes the old alone'
expect delete "$(grep -v '^old' <<< "$listed")" 'a second delete finds nothing old'

left=$(cd "$folder" && printf '%s\n' *.sha256)
diff <(printf '%s\n' ai-20261004T170417Z-20 products-20261003T170417Z-before products-20261122T000000Z-30 \
  products-20261222T175743Z-40 roadmap-20261222T175743Z-20 subscriptions-20261003T170417Z-10 | sed 's/$/.dump.sha256/') <(printf '%s\n' "$left")

folder=$folders/damaged
mkdir "$folder"
verified ai-20261001T000000Z-10
verified ai-20261002T000000Z-20
verified ai-20261220T000000Z-30
: > "$folder/ai-20261220T000000Z-30.dump"

expect delete 'damaged  ai-20261220T000000Z-30.dump is not what its sha256 records
deleted  ai-20261001T000000Z-10.dump  4 bytes
kept     ai-20261002T000000Z-20.dump  4 bytes
kept     ai-20261220T000000Z-30.dump  0 bytes' 'a damaged newest backup saves the newest whole one'

folder=$folders/unverified
mkdir "$folder"
verified products-20261222T000000Z-10
backup ai-20261001T000000Z-10
backup ai-20261002T000000Z-20
: > "$folder/ai-20261002T000000Z-20.dump.sha256"

expect delete 'kept     products-20261222T000000Z-10.dump  4 bytes
kept     ai-20261001T000000Z-10.dump  4 bytes
kept     ai-20261002T000000Z-20.dump  4 bytes' 'a database with no verified backup keeps every one'

folder=$folders/empty
mkdir "$folder"
if bash "$script" list 20261122T000000Z "$folder" 2> /dev/null; then
  printf 'FAIL backup retention: an empty folder passed for one with nothing old\n' >&2
  exit 1
fi

folder=$folders/usual
if bash "$script" purge 20261122T000000Z "$folder" 2> /dev/null || bash "$script" delete yesterday "$folder" 2> /dev/null; then
  printf 'FAIL backup retention: a wrong mode or cutoff was taken\n' >&2
  exit 1
fi
printf 'PASS backup retention\n'
