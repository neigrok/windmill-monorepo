#!/usr/bin/env bash
# What drop-old-products.sh lets through, against a docker that plays the host's database.
set -euo pipefail

script=$(cd "$(dirname "$0")" && pwd)/drop-old-products.sh
windmill=$(mktemp -d)
trap 'rm -rf "$windmill"' EXIT
mkdir "$windmill/bin" "$windmill/backups"
echo 'drop table trees;' > "$windmill/drop_old_products.sql"

cat > "$windmill/bin/docker" <<'DOCKER'
#!/usr/bin/env bash
if [[ "$*" == *pg_restore* ]]; then cat; exit; fi
cat > "$PLAYED/ran.sql"
printf '%s\n' "$ANSWER"
DOCKER
chmod +x "$windmill/bin/docker"

dump() {
  printf '%s\n' "$2" > "$windmill/backups/products-$1.dump"
  (cd "$windmill" && sha256sum "backups/products-$1.dump" > "backups/products-$1.dump.sha256")
}

expect() {
  local wanted=$1 stamp=$2 answer=$3 said ran=no
  rm -f "$windmill/ran.sql"
  said=$(PATH="$windmill/bin:$PATH" PLAYED=$windmill ANSWER=$answer bash "$script" "$stamp" "$windmill" 2>&1) || true
  if [[ -f $windmill/ran.sql ]]; then ran=yes; fi
  if [[ "$said, ran: $ran" != "$wanted" ]]; then
    printf 'FAIL wanted: %s\n       said: %s, ran: %s\n' "$wanted" "$said" "$ran" >&2
    exit 1
  fi
}

old='4000; 0 16400 TABLE DATA public sync_scopes windmill'
dump 20270101T000000Z-1 "$old"
dump 20270102T000000Z-2 '4000; 0 16400 TABLE DATA public users windmill'
dump 20270103T000000Z-3 "$old"
echo 'cut short' > "$windmill/backups/products-20270103T000000Z-3.dump"

expect 'PASS old products: dropped, and kept in backups/products-20270101T000000Z-1.dump, ran: yes' \
  20270101T000000Z-1 $'BEGIN\nDROP TABLE\nCOMMIT'
expect 'FAIL old products: nothing was dropped, ran: yes' 20270101T000000Z-1 $'BEGIN\nROLLBACK'
expect 'FAIL old products: backups/products-20270102T000000Z-2.dump holds none of the old tables, ran: no' \
  20270102T000000Z-2 COMMIT
expect 'FAIL old products: backups/products-20270103T000000Z-3.dump does not match its recorded sha256, ran: no' \
  20270103T000000Z-3 COMMIT
expect "FAIL old products: ../users is no stamp of a backup, ran: no" ../users COMMIT
echo 'PASS the old tables are dropped only behind a verified backup that holds them'
