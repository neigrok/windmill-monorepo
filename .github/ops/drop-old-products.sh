#!/usr/bin/env bash
# drop-old-products.sh <stamp> <windmill>: runs <windmill>/drop_old_products.sql on the backend's database, once the named
# backup stands with its recorded sha256 and holds the old tables, since they come back from nothing else.
set -euo pipefail

stamp=${1:?the stamp of the backup, as Production backup printed it}
windmill=${2:?the folder of the deploy}

if [[ ! $stamp =~ ^[0-9]{8}T[0-9]{6}Z-[0-9]+$ ]]; then
  printf 'FAIL old products: %q is no stamp of a backup\n' "$stamp" >&2
  exit 2
fi

cd "$windmill"
backup=backups/products-$stamp.dump
if ! sha256sum --check --status "$backup.sha256"; then
  printf 'FAIL old products: %s does not match its recorded sha256\n' "$backup" >&2
  exit 1
fi

contents=$(docker compose exec -T db pg_restore --list < "$backup")
if ! grep -qE ' TABLE DATA public sync_scopes ' <<< "$contents"; then
  printf 'FAIL old products: %s holds none of the old tables\n' "$backup" >&2
  exit 1
fi

answered=$(docker compose exec -T db sh -ec \
  'psql -X -v ON_ERROR_STOP=1 --username="$POSTGRES_USER" --dbname="$POSTGRES_DB"' < drop_old_products.sql)
if [[ ${answered##*$'\n'} != COMMIT ]]; then
  printf 'FAIL old products: nothing was dropped\n' >&2
  exit 1
fi
printf 'PASS old products: dropped, and kept in %s\n' "$backup"
