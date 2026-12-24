#!/usr/bin/env bash
# left-dump-delete.sh <file> <folder>: deletes one dump that backup-retention.sh prints as `left`, and its recorded sha256.
# A backup job's own dump is refused: only its age and a newer verified one decide about that.
set -euo pipefail

file=${1:?the dump, as the list prints it}
folder=${2:?the folder of the backups}

if [[ ! $file =~ ^[A-Za-z0-9][A-Za-z0-9.-]*\.dump$ ]]; then
  printf 'FAIL left dump: %q is no name of a dump\n' "$file" >&2
  exit 2
fi
if [[ $file =~ ^(products|subscriptions|ai|roadmap|gym|journal)-[0-9]{8}T[0-9]{6}Z-[0-9]+\.dump$ ]]; then
  printf 'FAIL left dump: %s is a backup, which the retention decides about\n' "$file" >&2
  exit 2
fi

cd "$folder"
if [[ ! -f $file ]]; then
  printf 'FAIL left dump: %s is not there\n' "$file" >&2
  exit 1
fi

bytes=$(wc -c < "$file" | tr -d ' ')
rm -f -- "$file" "$file.sha256"
printf 'deleted  %s  %s bytes\n' "$file" "$bytes"
