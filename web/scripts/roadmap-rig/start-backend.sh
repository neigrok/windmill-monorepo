#!/bin/sh
# Starts windmill_server on 8088 and the roadmap service on 8086, each reaching the other's internal listener, 8081 and
# 8087, with secrets made for this run. The server's env comes from backend/.env, the overrides from here.
#   usage: start-backend.sh
#   needs: backend/build/windmill_server; services/roadmap/target/debug/windmill-roadmap, or WM_RIG_ROADMAP; and the
#          service's database, windmill_roadmap on /tmp, or WM_RIG_ROADMAP_DATABASE_URL
#   logs:  $WM_RIG_LOGS/backend-8088.log and roadmap-8086.log (default ${TMPDIR:-/tmp}/windmill-rig)
REPO=$(cd "$(dirname "$0")/../../.." && pwd)
LOGS=${WM_RIG_LOGS:-${TMPDIR:-/tmp}/windmill-rig}
ROADMAP=${WM_RIG_ROADMAP:-$REPO/services/roadmap/target/debug/windmill-roadmap}
for port in 8081 8086 8087 8088; do
  if lsof -ti "tcp:$port" -sTCP:LISTEN >/dev/null; then echo "port $port busy: $(lsof -ti "tcp:$port" -sTCP:LISTEN | tr '\n' ' ')"; exit 1; fi
done
mkdir -p "$LOGS"
cd "$REPO/backend" || exit 1

set -a
. ./.env
WINDMILL_ALLOWED_ORIGINS=http://localhost:5173,http://localhost:5174,http://localhost:5175,http://localhost:5176,http://localhost:5177,http://localhost:5178
WINDMILL_INTERNAL_ADDRESS=127.0.0.1:8081
ROADMAP_INTERNAL_URL=http://127.0.0.1:8087
ROADMAP_PLATFORM_SECRET=$(openssl rand -hex 32)
ROADMAP_INTERNAL_SECRET=$(openssl rand -hex 32)
set +a

nohup ./build/windmill_server > "$LOGS/backend-8088.log" 2>&1 &
echo "backend pid $! (log $LOGS/backend-8088.log)"

ROADMAP_DATABASE_URL=${WM_RIG_ROADMAP_DATABASE_URL:-postgresql:///windmill_roadmap?host=/tmp} \
  ROADMAP_PUBLIC_ADDRESS=127.0.0.1:8086 ROADMAP_INTERNAL_ADDRESS=127.0.0.1:8087 \
  ROADMAP_PLATFORM_URL=http://127.0.0.1:8081 WINDMILL_API_URL=http://localhost:8088 \
  WINDMILL_APP_URL="${WINDMILL_APP_URL:-http://localhost:5173}" \
  WINDMILL_WEB_ROOT="$REPO/services/roadmap/tests/api/web" \
  nohup "$ROADMAP" > "$LOGS/roadmap-8086.log" 2>&1 &
echo "roadmap pid $! (log $LOGS/roadmap-8086.log)"
