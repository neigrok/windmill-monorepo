#!/usr/bin/env bash
# backup-retention.sh <list|delete> <cutoff> <folder>: a production backup made before the cutoff (20261122T000000Z) is old once
# a newer one of the same database exists whose bytes still have the sha256 recorded beside it. Any other file is left alone.
set -euo pipefail
shopt -s nullglob

mode=${1:?list or delete}
cutoff=${2:?a cutoff such as 20261122T000000Z}
folder=${3:?the folder of the backups}

if [[ $mode != list && $mode != delete ]]; then
  printf 'FAIL backup retention: the mode is list or delete, not %s\n' "$mode" >&2
  exit 2
fi
if [[ ! $cutoff =~ ^[0-9]{8}T[0-9]{6}Z$ ]]; then
  printf 'FAIL backup retention: %s is no cutoff\n' "$cutoff" >&2
  exit 2
fi

cd "$folder"
databases=(products subscriptions ai roadmap gym journal)
named="^($(IFS='|'; printf '%s' "${databases[*]}"))-([0-9]{8}T[0-9]{6}Z)-[0-9]+\\.dump\$"

seen=0
for database in "${databases[@]}"; do
  newest=
  for backup in "$database"-*.dump; do
    if [[ ! $backup =~ $named || ! -s $backup.sha256 ]]; then
      continue
    fi

    recorded=$(cut -d ' ' -f 1 "$backup.sha256")
    actual=$(sha256sum < "$backup" | cut -d ' ' -f 1)
    if [[ $actual == "$recorded" ]]; then
      newest=$backup
    else
      printf 'damaged  %s is not what its sha256 records\n' "$backup"
    fi
  done

  for backup in "$database"-*.dump; do
    if [[ ! $backup =~ $named ]]; then
      continue
    fi
    made=${BASH_REMATCH[2]}
    seen=$((seen + 1))
    bytes=$(wc -c < "$backup" | tr -d ' ')

    if [[ ! $backup < $newest || ! $made < $cutoff ]]; then
      printf 'kept     %s  %s bytes\n' "$backup" "$bytes"
      continue
    fi
    if [[ $mode == list ]]; then
      printf 'old      %s  %s bytes\n' "$backup" "$bytes"
      continue
    fi

    rm -f -- "$backup" "$backup.sha256"
    printf 'deleted  %s  %s bytes\n' "$backup" "$bytes"
  done
done

for file in *; do
  if [[ -f $file && ! ${file%.sha256} =~ $named ]]; then
    printf 'left     %s  %s bytes\n' "$file" "$(wc -c < "$file" | tr -d ' ')"
  fi
done

if [[ $seen == 0 ]]; then
  printf 'FAIL backup retention: %s holds no backup\n' "$folder" >&2
  exit 1
fi
