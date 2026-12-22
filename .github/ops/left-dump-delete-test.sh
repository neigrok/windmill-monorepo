#!/usr/bin/env bash
# Runs left-dump-delete.sh over a folder of made-up files and compares its answers and what it leaves.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/left-dump-delete.sh
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT

mkdir "$folder/backups"
printf 'keep' > "$folder/outside.dump"
for name in roadmap-cutover-10-1-20261121T010440Z before-the-move products-20261003T170417Z-10; do
  printf 'dump' > "$folder/backups/$name.dump"
  printf 'sum' > "$folder/backups/$name.dump.sha256"
done

answer=$(bash "$script" roadmap-cutover-10-1-20261121T010440Z.dump "$folder/backups")
if [[ $answer != 'deleted  roadmap-cutover-10-1-20261121T010440Z.dump  4 bytes' ]]; then
  printf 'FAIL left dump: it answered %s\n' "$answer" >&2
  exit 1
fi

for refused in roadmap-cutover-10-1-20261121T010440Z.dump products-20261003T170417Z-10.dump ../outside.dump before-the-move.dump.sha256 '*.dump' -rf.dump; do
  if bash "$script" "$refused" "$folder/backups" 2> /dev/null; then
    printf 'FAIL left dump: %s was taken\n' "$refused" >&2
    exit 1
  fi
done

left=$(cd "$folder" && find . -type f | LC_ALL=C sort)
diff <(printf '%s\n' ./backups/before-the-move.dump ./backups/before-the-move.dump.sha256 ./backups/products-20261003T170417Z-10.dump \
  ./backups/products-20261003T170417Z-10.dump.sha256 ./outside.dump) <(printf '%s\n' "$left")
printf 'PASS left dump\n'
