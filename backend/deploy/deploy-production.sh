#!/usr/bin/env bash
set -euo pipefail

if ! command -v python3 > /dev/null 2>&1; then
  printf 'FAIL required host command missing: python3\n' >&2
  exit 1
fi
if ! docker compose version > /dev/null 2>&1; then
  printf 'FAIL required host command unavailable: docker compose\n' >&2
  exit 1
fi
if ! command -v flock > /dev/null 2>&1; then
  printf 'FAIL required host command missing: flock\n' >&2
  exit 1
fi

# The host's lock (README.md, "The host's lock"). Ops · roadmap copy holds .vps-ops.lock for its whole run on the host,
# which goes on to its end when its connection is lost, and its start-roadmap while it starts the service. The deploy
# takes the lock before it touches compose or any image and keeps it to its end, waiting 10 minutes at most for the
# operation that holds it, so it never prunes or recreates under a copy.
exec 9> .vps-ops.lock
if ! flock -n 9; then
  printf 'NOTE another operation holds the host (~/windmill/.vps-ops.lock): a roadmap copy, its start-roadmap, or an earlier deploy still running there; the deploy waits for it to end, 10 minutes at most\n'
  if ! flock -w 600 9; then
    printf 'FAIL another operation still holds the host (~/windmill/.vps-ops.lock) after 10 minutes: a roadmap copy, its start-roadmap, or an earlier deploy still running there; nothing was deployed, so run Deploy to VPS again once it has ended\n' >&2
    exit 1
  fi
fi

# Run from ~/windmill. All candidate files are uploaded under separate names so a rejected
# image/configuration cannot change the live environment or recreate any old container.
if [[ ! -d subscriptions-db.next ]]; then
  printf 'FAIL candidate subscriptions-db folder is missing\n' >&2
  exit 1
fi
if [[ ! -d ai-db.next ]]; then
  printf 'FAIL candidate ai-db folder is missing\n' >&2
  exit 1
fi
if [[ ! -d analytics-db.next ]]; then
  printf 'FAIL candidate analytics-db folder is missing\n' >&2
  exit 1
fi
if [[ ! -d roadmap-db.next ]]; then
  printf 'FAIL candidate roadmap-db folder is missing\n' >&2
  exit 1
fi
# Roadmap's switch onto the sync engine is the host's own (README.md, "Roadmap's switch onto the sync engine"): no
# deploy renders or changes roadmap-engine.env, so none can turn roadmap back to its own sync. Compose reads it into
# the server; once nothing below refuses, a missing one is created empty, which keeps roadmap's scopes withheld.
roadmap_switch=
[[ ! -e roadmap-engine.env ]] || roadmap_switch=$(cat roadmap-engine.env)
if [[ -n "$roadmap_switch" && "$roadmap_switch" != ROADMAP_ENGINE_ENABLED=1 ]]; then
  printf 'FAIL roadmap-engine.env holds something other than ROADMAP_ENGINE_ENABLED=1\n' >&2
  exit 1
fi
# The cutover's floor and the database decide too: once a cutover ran here, or the engine holds roadmap's scopes, a server
# off the engine would serve roadmap's old tables beside them, so a switch lost or emptied is refused, not recreated off.
if [[ -z "$roadmap_switch" && -s roadmap-engine.floor ]]; then
  printf 'FAIL roadmap-engine.floor says roadmap is on the sync engine here, and roadmap-engine.env does not say ROADMAP_ENGINE_ENABLED=1\n' >&2
  exit 1
fi
if [[ -z "$roadmap_switch" && -f .env ]]; then
  # A database that is down is started as it stands, as the deploy would start it anyway, so that it can answer.
  if [[ -z "$(docker compose ps -q db 2> /dev/null)" ]]; then
    docker compose up -d --no-deps --no-recreate db > /dev/null 2>&1 || true
    for ((attempt = 0; attempt < 120; attempt++)); do
      docker compose exec -T db pg_isready --username=windmill --dbname=windmill > /dev/null 2>&1 && break
      sleep 1
    done
  fi
  on_engine=$(docker compose exec -T db psql --username=windmill --dbname=windmill -XAtq -v ON_ERROR_STOP=1 \
    -c "select to_regclass('public.sync_scopes') is not null" 2> /dev/null) || on_engine=unread
  if [[ "$on_engine" == t ]]; then
    on_engine=$(docker compose exec -T db psql --username=windmill --dbname=windmill -XAtq -v ON_ERROR_STOP=1 \
      -c "select exists (select 1 from sync_scopes where kind <> 'product' or key like 'acct:%/roadmap')" 2> /dev/null) ||
      on_engine=unread
  fi
  if [[ "$on_engine" == t ]]; then
    printf 'FAIL the database holds roadmap on the sync engine, and roadmap-engine.env does not say ROADMAP_ENGINE_ENABLED=1\n' >&2
    exit 1
  fi
  if [[ "$on_engine" != f ]]; then
    printf 'FAIL whether the database holds roadmap on the sync engine could not be read\n' >&2
    exit 1
  fi
fi
[[ -e roadmap-engine.env ]] || : > roadmap-engine.env
# The site's pause, which Caddy mounts and only roadmap's cutover and Ops · maintenance set and lift (README.md,
# "Pause the site"), and the App Store door's switch, which Ops · subscriptions sets and lifts; a deploy keeps both as
# they are.
mkdir -p maintenance
# Validate before pruning, pulling, changing HBA, or promoting any live file.
python3 - rendered.env <<'PYAI'
import base64
import json
import re
import sys

def refuse():
    raise SystemExit("FAIL AI service configuration is missing or invalid")

values = {}
for line in open(sys.argv[1]):
    key, separator, value = line.rstrip("\n").partition("=")
    if separator:
        if key in values or "\r" in value:
            refuse()
        values[key] = value
if not re.fullmatch(r"[0-9a-f]{64}", values.get("AI_DB_PASSWORD", "")):
    refuse()
carry = values.get("AI_CARRY_KEY", "")
if not re.fullmatch(r"[A-Za-z0-9_-]{43}", carry):
    refuse()
try:
    raw = base64.urlsafe_b64decode(carry + "=")
    if len(raw) != 32 or base64.urlsafe_b64encode(raw).decode().rstrip("=") != carry:
        refuse()
    keys = json.loads(values.get("AI_PASS_KEYS") or "{}")
    if not isinstance(keys, dict):
        refuse()
    for kid, key in keys.items():
        if not re.fullmatch(r"[a-z0-9-]{1,32}", kid) or kid.startswith("test-") or not isinstance(key, str) or not re.fullmatch(r"[A-Za-z0-9_-]{43}", key):
            refuse()
        if len(base64.urlsafe_b64decode(key + "=")) != 32:
            refuse()
except (ValueError, TypeError):
    refuse()
secrets = [values.get(key, "") for key in ("AI_FUNDING_SECRET", "AI_OPERATOR_SECRET")]
if values.get("AI_READER_SECRET"):
    secrets.append(values["AI_READER_SECRET"])
if any(not re.fullmatch(r"[A-Za-z0-9_-]{32,256}", secret) for secret in secrets) or len(set([carry, *secrets])) != len(secrets) + 1:
    refuse()
if any("$" in value for key, value in values.items() if key.startswith("AI_")):
    refuse()
PYAI
# The analytics service runs only while its database's password is set (README.md, "The analytics service"), and the
# password sits in its database URL unescaped. A password that is not hex, or an image this deploy cannot pin, leaves
# the service out of the deploy as an empty password does: `analytics_left_out` says why, and the run turns red once
# every other unit has passed.
analytics_password=$(sed -n 's/^ANALYTICS_DB_PASSWORD=//p' rendered.env)
analytics_left_out=
if [[ -n "$analytics_password" && ! "$analytics_password" =~ ^[0-9a-f]{64}$ ]]; then
  analytics_left_out='ANALYTICS_DB_PASSWORD is not 64 lowercase hex characters'
fi
# The analytics service's reader of the backend's database, windmill_analytics_reader, is provisioned by analytics-db
# while ANALYTICS_READER_DB_PASSWORD and ANALYTICS_TIME_ZONE are set, and analytics-db says how that went. A password
# that is not hex is not taken: the live .env keeps its line, so analytics-db provisions the reader with the password it
# has, `reader_password_refused` says why, and the run turns red once every other unit has passed.
reader_password=$(sed -n 's/^ANALYTICS_READER_DB_PASSWORD=//p' rendered.env)
reader_password_refused=
if [[ -n "$reader_password" && ! "$reader_password" =~ ^[0-9a-f]{64}$ ]]; then
  reader_password_refused='ANALYTICS_READER_DB_PASSWORD is not 64 lowercase hex characters'
fi
# The roadmap service runs only while its three secrets are set (README.md, "The roadmap service"). None set leaves it
# out with a NOTE; some without the others, a malformed one, or routes on with no service to take them refuse the deploy
# here, named, before anything on the host changes. An image this deploy cannot pin leaves the service out as it does
# analytics: `roadmap_left_out` says why, and the run turns red once every other unit has passed.
roadmap_service=$(python3 "$(dirname "$0")/roadmap_settings.py" rendered.env)
roadmap_left_out=
candidate_env=.env.next
verification=$(mktemp -d)
trap 'rm -f "$candidate_env"; rm -rf "$verification"' EXIT
live() {
  [[ ! -f .env ]] || sed -n "s/^$1=//p" .env
}
write_candidate() {
  sed "/^$1=/d" "$candidate_env" > "$verification/candidate.env"
  printf '%s=%s\n' "$1" "$2" >> "$verification/candidate.env"
  mv "$verification/candidate.env" "$candidate_env"
}
# What is left out keeps every line the live deployment holds for it, so nothing of it changes: the analytics service
# its own lines and its reader's, the reader its password, and the roadmap service its own lines, its routes among them.
keep_live() {
  local key
  for key in "$@"; do
    sed "/^$key=/d" "$candidate_env" > "$verification/candidate.env"
    [[ ! -f .env ]] || grep "^$key=" .env >> "$verification/candidate.env" || true
    mv "$verification/candidate.env" "$candidate_env"
  done
}
analytics_lines=(ANALYTICS_DB_PASSWORD ANALYTICS_READER_DB_PASSWORD ANALYTICS_TIME_ZONE ANALYTICS_TELEGRAM_TOKEN
                 ANALYTICS_TELEGRAM_CHAT_ID ANALYTICS_TELEGRAM_OWNER_ID ANALYTICS_INPUTS ANALYTICS_IMAGE)
roadmap_lines=(ROADMAP_DB_PASSWORD ROADMAP_PLATFORM_SECRET ROADMAP_INTERNAL_SECRET ROADMAP_ROUTES ROADMAP_INPUTS ROADMAP_IMAGE)
cp rendered.env "$candidate_env"
[[ -z "$analytics_left_out" ]] || keep_live "${analytics_lines[@]}"
[[ -z "$reader_password_refused" ]] || keep_live ANALYTICS_READER_DB_PASSWORD
prior_pg=$(live POSTGRES_PASSWORD | head -1)
[[ -z "$prior_pg" ]] || write_candidate POSTGRES_PASSWORD "$prior_pg"
candidate=(docker compose --env-file "$candidate_env" -f docker-compose.next.yml)
"${candidate[@]}" config -q
# The backend starts before the services beside it and the one-shots of their databases; their runtime health cannot
# hold it back.
services=$("${candidate[@]}" config --services)
backend=()
while read -r service; do
  case "$service" in
    subscriptions | ai | ai-db | analytics | analytics-db | roadmap | roadmap-db) ;;
    *) backend+=("$service") ;;
  esac
done <<< "$services"
# Images no container uses come back from their registry on demand; pruning them before the pull keeps the
# disk to the live images plus the candidate. Volumes are never pruned.
docker image prune -af > /dev/null
docker builder prune -af > /dev/null
# Backend CI builds every image again for each commit, so content IDs differ where nothing an image is built from did.
# A unit is unchanged when this commit leaves its inputs as the live deployment has them (image_inputs.py, rendered by
# the deploy workflow) and the image it is pinned to is still here, which the prune leaves any image a container uses.
# An unchanged unit keeps that image and it is not pulled; compose recreates its container only for a value it
# reads that changed. This prints why a unit is not unchanged, and nothing for one that is.
replacement() {
  local inputs live_inputs pinned
  inputs=$(sed -n "s/^$1=//p" "$candidate_env")
  live_inputs=$(live "$1")
  pinned=$(live "$2")
  if [[ ! "$inputs" =~ ^[a-f0-9]{64}$ ]]; then
    echo "this commit's render holds no fingerprint for it"
  elif [[ ! "$live_inputs" =~ ^[a-f0-9]{64}$ ]]; then
    echo "the live deployment holds no fingerprint for it"
  elif [[ "$inputs" != "$live_inputs" ]]; then
    echo "this commit changes what it is built from"
  elif [[ ! "$pinned" =~ ^sha256:[a-f0-9]{64}$ ]]; then
    echo "the live deployment pins no image for it"
  elif ! docker image inspect --format '{{.Id}}' "$pinned" > /dev/null 2>&1; then
    echo "the image it is pinned to is not on this host"
  fi
}
# The backend's commit, BACKEND_TAG, names the embedder's image and the server's release, so an unchanged backend
# keeps it too. Only the server and its migration are pinned by content ID: every other image the backend's services
# run, the embedder's at that commit, Caddy's and PostgreSQL's at its digest among them, is pulled on every deploy, so a
# compose file that names another one finds it here.
backend_tag=$(live BACKEND_TAG)
backend_replaced=$(replacement BACKEND_INPUTS SERVER_IMAGE)
[[ -n "$backend_replaced" || "$backend_tag" =~ ^[a-f0-9]{40}$ ]] || backend_replaced="the live deployment records no commit for it"
if [[ -z "$backend_replaced" ]]; then
  write_candidate BACKEND_TAG "$backend_tag"
  write_candidate SERVER_IMAGE "$(live SERVER_IMAGE)"
  printf 'NOTE backend: nothing it is built from changed, so it keeps its image, built at %s\n' "$backend_tag"
  unpinned=()
  for service in "${backend[@]}"; do
    [[ "$service" == server || "$service" == migrate ]] || unpinned+=("$service")
  done
  "${candidate[@]}" pull "${unpinned[@]}"
else
  printf "NOTE backend: pulls this commit's image, since %s\n" "$backend_replaced"
  write_candidate BACKEND_TAG "$(sed -n 's/^IMAGE_TAG=//p' "$candidate_env")"
  "${candidate[@]}" pull "${backend[@]}"
fi
python3 "$(dirname "$0")/sync_compatibility.py" preflight "$candidate_env" sync-cutover.json "$verification/sync.json"
# A subscription service that changed runs the image built for this commit, pinned to the content ID it was pulled as,
# like the server and the migration. A commit that has none, as an image built before Backend CI published the service,
# keeps the container the live service runs, untouched: recreating it under the candidate compose could start an
# older image on configuration it cannot read. Its container also keeps its image on the host through the prune.
# A container kept for want of an image runs what the live inputs describe, so those are what the candidate records,
# and the next deploy pulls again.
kept_subscriptions=
subscriptions_replaced=$(replacement SUBSCRIPTIONS_INPUTS SUBSCRIPTIONS_IMAGE)
[[ -z "$subscriptions_replaced" ]] || printf "NOTE subscription service: pulls this commit's image, since %s\n" "$subscriptions_replaced"
if [[ -z "$subscriptions_replaced" ]]; then
  subscriptions_id=$(live SUBSCRIPTIONS_IMAGE)
  printf 'NOTE subscription service: nothing it is built from changed, so it keeps its image, %s\n' "$subscriptions_id"
elif "${candidate[@]}" pull subscriptions; then
  subscriptions_image=$("${candidate[@]}" config --format json |
    python3 -c 'import json, sys; print(json.load(sys.stdin)["services"]["subscriptions"]["image"])')
  subscriptions_id=$(docker image inspect --format '{{.Id}}' "$subscriptions_image")
  if [[ ! "$subscriptions_id" =~ ^sha256:[a-f0-9]{64}$ ]]; then
    printf 'FAIL candidate subscription image has no immutable content ID\n' >&2
    exit 1
  fi
else
  subscriptions_id=
  [[ ! -f .env ]] || kept_subscriptions=$(docker compose ps -q subscriptions 2> /dev/null || true)
  [[ -z "$kept_subscriptions" ]] || subscriptions_id=$(docker inspect --format '{{.Image}}' "$kept_subscriptions")
  if [[ ! "$subscriptions_id" =~ ^sha256:[a-f0-9]{64}$ ]]; then
    printf 'FAIL no subscription service image could be pulled for this commit, and none runs here to keep\n' >&2
    exit 1
  fi
  printf 'NOTE subscription service: no image could be pulled for this commit, so its running container is kept as it is, on %s\n' \
    "$subscriptions_id"
  write_candidate SUBSCRIPTIONS_INPUTS "$(live SUBSCRIPTIONS_INPUTS)"
fi
write_candidate SUBSCRIPTIONS_IMAGE "$subscriptions_id"

# The AI, analytics and roadmap services are pinned the same way, but one that changed and has no image for this commit keeps the
# image the live deployment pins it to, while that is still on this host. For a unit it cannot pin it writes nothing and
# says why in `unpinned`.
pin() {
  local name=$1 service=$2 inputs=$3 pinned=$4 replaced image id
  unpinned=
  replaced=$(replacement "$inputs" "$pinned")
  [[ -z "$replaced" ]] || printf "NOTE %s service: pulls this commit's image, since %s\n" "$name" "$replaced"
  if [[ -z "$replaced" ]]; then
    id=$(live "$pinned")
    printf 'NOTE %s service: nothing it is built from changed, so it keeps its image, %s\n' "$name" "$id"
  elif "${candidate[@]}" pull "$service"; then
    image=$("${candidate[@]}" config --format json |
      python3 -c 'import json, sys; print(json.load(sys.stdin)["services"][sys.argv[1]]["image"])' "$service")
    id=$(docker image inspect --format '{{.Id}}' "$image")
    if [[ ! "$id" =~ ^sha256:[a-f0-9]{64}$ ]]; then
      unpinned="candidate $name image has no immutable content ID"
      return 0
    fi
  else
    id=$(live "$pinned")
    if [[ ! "$id" =~ ^sha256:[a-f0-9]{64}$ ]] ||
       ! docker image inspect --format '{{.Id}}' "$id" > /dev/null 2>&1; then
      unpinned="no $name service image could be pulled for this commit, and none runs here to keep"
      return 0
    fi
    printf 'NOTE %s service: no image could be pulled for this commit, so it keeps the one it runs, %s\n' "$name" "$id"
    write_candidate "$inputs" "$(live "$inputs")"
  fi
  write_candidate "$pinned" "$id"
}
pin AI ai AI_INPUTS AI_IMAGE
if [[ -n "$unpinned" ]]; then
  printf 'FAIL %s\n' "$unpinned" >&2
  exit 1
fi
if [[ -n "$analytics_password" && -z "$analytics_left_out" ]]; then
  pin analytics analytics ANALYTICS_INPUTS ANALYTICS_IMAGE
  analytics_left_out=$unpinned
  [[ -z "$analytics_left_out" ]] || keep_live "${analytics_lines[@]}"
fi
if [[ "$roadmap_service" == deploy ]]; then
  pin roadmap roadmap ROADMAP_INPUTS ROADMAP_IMAGE
  roadmap_left_out=$unpinned
  [[ -z "$roadmap_left_out" ]] || keep_live "${roadmap_lines[@]}"
fi

# The inspected images and sync minimum are approved before any migration or container changes.
[[ ! -f .env ]] || cp .env .env.bak
mv "$candidate_env" .env
mv docker-compose.next.yml docker-compose.yml
rm -rf subscriptions-db
mv subscriptions-db.next subscriptions-db
rm -rf ai-db
mv ai-db.next ai-db
rm -rf analytics-db
mv analytics-db.next analytics-db
rm -rf roadmap-db
mv roadmap-db.next roadmap-db
if cmp -s Caddyfile.next Caddyfile; then
  rm Caddyfile.next
else
  mv Caddyfile.next Caddyfile
fi
# A prior deploy may have promoted the file before recreating Caddy. Inspect the
# running mount so retrying the same candidate also repairs that interrupted deploy.
caddy_changed=1
if docker compose exec -T caddy cat /etc/caddy/Caddyfile > "$verification/Caddyfile.before" 2>/dev/null &&
   cmp -s Caddyfile "$verification/Caddyfile.before"; then
  caddy_changed=0
fi
# The ledger services wait for provisioning and start after backend verification, below.
if ! docker compose up -d --pull never "${backend[@]}"; then
  printf 'FAIL backend containers did not start on the promoted files; .env.bak holds the previous .env\n' >&2
  exit 1
fi
# A single-file bind mount retains its inode across mv. Recreate to bind the new file.
if [[ "$caddy_changed" == 1 ]]; then
  docker compose up -d --no-deps --force-recreate --pull never caddy
fi
# Recreated containers may not have opened their admin listener when up returns.
caddy_ready=0
for ((attempt=0; attempt<30; attempt++)); do
  if docker compose exec -T caddy caddy reload --config /etc/caddy/Caddyfile --adapter caddyfile > "$verification/reload.log" 2>&1; then
    caddy_ready=1
    break
  fi
  sleep 1
done
if [[ "$caddy_ready" != 1 ]]; then
  cat "$verification/reload.log" >&2
  printf 'FAIL Caddy did not load the deployed configuration\n' >&2
  exit 1
fi
# Prove both the mount and the active admin configuration match the intended file.
docker compose exec -T caddy cat /etc/caddy/Caddyfile > "$verification/Caddyfile"
cmp Caddyfile "$verification/Caddyfile"
docker compose exec -T caddy caddy adapt --config /etc/caddy/Caddyfile --adapter caddyfile > "$verification/expected.json"
docker compose exec -T caddy wget -qO- http://127.0.0.1:2019/config/ > "$verification/active.json"
python3 - "$verification/expected.json" "$verification/active.json" <<'PY'
import json
import sys
if json.load(open(sys.argv[1])) != json.load(open(sys.argv[2])):
    raise SystemExit("FAIL running Caddy configuration differs from Caddyfile")
PY
python3 - <<'PY'
import json
import subprocess

def capture(arguments):
    result = subprocess.run(arguments, capture_output=True, text=True, timeout=5)
    if result.returncode:
        raise RuntimeError("runtime command failed")
    return result.stdout.strip()

try:
    server = json.loads(capture(["docker", "compose", "config", "--format", "json"]))["services"]["server"]
    installations = server["environment"]["AI_INSTALLATIONS_ENABLED"]
    proxy = server["environment"]["AI_INSTALLATION_PROXY_MODE"]
    if installations not in ("true", "1", "false", "0") or proxy != "cloudflare":
        raise SystemExit("FAIL invalid intended installation configuration")
    if installations in ("true", "1") and len(server["environment"].get("AI_INSTALLATION_IP_HMAC_KEY", "")) < 32:
        raise SystemExit("FAIL anonymous AI requires an installation network key")
    container = capture(["docker", "compose", "ps", "-q", "server"])
    actual = json.loads(capture(["docker", "inspect", "--format",
        '{"image":{{json .Config.Image}},"id":{{json .Image}}}', container]))
    intended_id = capture(["docker", "image", "inspect", "--format", "{{.Id}}", server["image"]])
    if actual != {"image": server["image"], "id": intended_id}:
        raise SystemExit("FAIL running server image differs from intended image")
    for key, expected in (("AI_INSTALLATIONS_ENABLED", installations), ("AI_INSTALLATION_PROXY_MODE", proxy)):
        check = subprocess.run(["docker", "compose", "exec", "-T", "server", "sh", "-eu", "-c",
            'grep -Fzxq -- "$1=$2" /proc/1/environ', "sh", key, expected], capture_output=True, timeout=5)
        if check.returncode:
            raise SystemExit("FAIL running server " + key + " differs from intended configuration")
    if installations in ("true", "1"):
        check = subprocess.run(["docker", "compose", "exec", "-T", "server", "sh", "-eu", "-c",
            'grep -Ezq -- "^AI_INSTALLATION_IP_HMAC_KEY=.{32,1024}$" /proc/1/environ', "sh", "installation-key-present"],
            capture_output=True, timeout=5)
        if check.returncode:
            raise SystemExit("FAIL running server installation network key is unavailable")
    roadmap = "1" if open("roadmap-engine.env").read().strip() else ""
    if server["environment"].get("ROADMAP_ENGINE_ENABLED", "") != roadmap:
        raise SystemExit("FAIL compose does not read roadmap-engine.env into the server")
    check = subprocess.run(["docker", "compose", "exec", "-T", "server", "sh", "-eu", "-c",
        'if [ -n "$1" ]; then grep -Fzxq -- "ROADMAP_ENGINE_ENABLED=$1" /proc/1/environ; '
        'else ! grep -Ezq -- "^ROADMAP_ENGINE_ENABLED=" /proc/1/environ; fi', "sh", roadmap, "roadmap-switch"],
        capture_output=True, timeout=5)
    if check.returncode:
        raise SystemExit("FAIL running server ROADMAP_ENGINE_ENABLED differs from roadmap-engine.env")
    # An image that does not act on the switch serves roadmap's old sync beside the engine's (spec §8.3).
    if roadmap:
        retired = subprocess.run(["docker", "compose", "exec", "-T", "server", "curl", "--silent", "--output", "/dev/null",
            "--max-time", "5", "--write-out", "%{http_code}", "http://127.0.0.1:8080/v1/socket"], capture_output=True,
            text=True, timeout=10)
        if retired.stdout != "410":
            raise SystemExit("FAIL the running server does not retire roadmap's socket while roadmap is on the sync engine")
except Exception:
    raise SystemExit("FAIL server runtime verification could not complete")
PY
python3 "$(dirname "$0")/sync_compatibility.py" verify "$verification/sync.json"
rm -f .env.bak rendered.env sync-cutover.json
if [[ -n "$roadmap_switch" ]]; then
  printf 'PASS roadmap: the server runs with ROADMAP_ENGINE_ENABLED=1, kept from roadmap-engine.env\n'
fi
# The subscription database's one-shot ran with `up`, and nothing there waits on it, so its outcome is read
# here, once the backend is verified. A FAIL turns this run red while the backend stays deployed and serving,
# and leaves the services beside it as they were.
provisioning=$(docker compose ps -aq subscriptions-db)
if [[ -z "$provisioning" ]]; then
  printf 'FAIL subscription database provisioning did not run; the backend is deployed and serving\n' >&2
  exit 1
fi
for ((attempt=0; attempt<60; attempt++)); do
  outcome=$(docker inspect --format '{{.State.Status}} {{.State.ExitCode}}' "$provisioning")
  [[ "$outcome" == exited* ]] && break
  sleep 1
done
docker compose logs --no-log-prefix --tail 1 subscriptions-db
case "$outcome" in
  "exited 0") ;;
  exited*)
    printf 'FAIL subscription database provisioning exited with code %s; the backend is deployed and serving\n' \
      "${outcome#exited }" >&2
    exit 1 ;;
  *)
    printf 'FAIL subscription database provisioning was still %s after 60 s; the backend is deployed and serving\n' \
      "${outcome%% *}" >&2
    exit 1 ;;
esac
# Each service after the backend starts on its own: one that fails ends its own step and leaves the next to start, and
# a failure of any turns the run red once all have had their turn. None is rolled back, and the backend stays deployed
# and serving.
# The subscription service starts on the database its provisioning has just passed, or a kept one goes on as it runs.
start_subscriptions() {
  if [[ -n "$kept_subscriptions" ]]; then
    subscriptions=$kept_subscriptions
  else
    if ! docker compose up -d --no-deps --pull never subscriptions; then
      printf 'FAIL subscription service did not start; the backend is deployed and serving\n' >&2
      return 1
    fi
    subscriptions=$(docker compose ps -aq subscriptions)
  fi
  for ((attempt=0; attempt<60; attempt++)); do
    health=$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' \
      "$subscriptions")
    [[ "$health" == healthy || "$health" == unhealthy ]] && break
    sleep 1
  done
  if [[ "$health" != healthy ]]; then
    printf 'FAIL subscription service was %s after %s s; the backend is deployed and serving\n' "$health" "$attempt" >&2
    return 1
  fi
  if [[ "$(docker inspect --format '{{.Image}}' "$subscriptions")" != "$(sed -n 's/^SUBSCRIPTIONS_IMAGE=//p' .env)" ]]; then
    printf 'FAIL running subscription service image differs from intended image; the backend is deployed and serving\n' >&2
    return 1
  fi
  if [[ -n "$kept_subscriptions" ]]; then
    printf 'PASS subscription service: its running container kept, not recreated, healthy on its image\n'
  else
    printf 'PASS subscription service: healthy on its pinned image\n'
  fi
}
# A service with a database of its own starts once the one-shot that provisions it has exited 0: under --no-deps compose
# does not wait on its depends_on. Each one-shot rewrites HBA, so each starts only once the one before it has exited:
# ai-db after subscriptions-db, read above, then analytics-db, then roadmap-db. None waits on another service. Compose
# leaves a running container whose image and configuration are unchanged; one it replaces waits out the old process's grace
# first, `replacing` says how long, with nothing printed meanwhile. A one-shot that exits 3 provisioned the database and
# not its reader (provision.sh): the service starts all the same, and the step returns 3 once it has passed.
start_beside() {
  local name=$1 service=$2 provisioning=$3 pinned=$4 replacing=$5 provision outcome provisioned running container health
  if ! docker compose up -d --no-deps --pull never "$provisioning"; then
    printf 'FAIL %s database provisioning did not start; the backend is deployed and serving\n' "$name" >&2
    return 1
  fi
  provision=$(docker compose ps -aq "$provisioning")
  if [[ -z "$provision" ]]; then
    printf 'FAIL %s database provisioning did not run; the backend is deployed and serving\n' "$name" >&2
    return 1
  fi
  for ((attempt=0; attempt<60; attempt++)); do
    outcome=$(docker inspect --format '{{.State.Status}} {{.State.ExitCode}}' "$provision")
    [[ "$outcome" == exited* ]] && break
    sleep 1
  done
  docker compose logs --no-log-prefix --tail 1 "$provisioning"
  case $outcome in
    'exited 0') provisioned=0 ;;
    'exited 3')
      printf "FAIL %s database's reader provisioning did not succeed; the backend is deployed and serving\n" "$name" >&2
      provisioned=3
      ;;
    *)
      printf 'FAIL %s database provisioning did not succeed; the backend is deployed and serving\n' "$name" >&2
      return 1
      ;;
  esac
  running=$(docker compose ps -q "$service" 2> /dev/null || true)
  if [[ -n "$running" && "$(docker inspect --format '{{.Image}}' "$running")" != "$(sed -n "s/^$pinned=//p" .env)" ]]; then
    printf 'NOTE %s service: its running container runs another image, so compose replaces it, %s\n' "$name" "$replacing"
  fi
  if ! docker compose up -d --no-deps --pull never "$service"; then
    printf 'FAIL %s service did not start; the backend is deployed and serving\n' "$name" >&2
    return 1
  fi
  container=$(docker compose ps -aq "$service")
  for ((attempt=0; attempt<60; attempt++)); do
    health=$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$container")
    [[ "$health" == healthy || "$health" == unhealthy ]] && break
    sleep 1
  done
  if [[ "$health" != healthy ]]; then
    printf 'FAIL %s service was %s after %s s; the backend is deployed and serving\n' "$name" "$health" "$attempt" >&2
    return 1
  fi
  if [[ "$(docker inspect --format '{{.Image}}' "$container")" != "$(sed -n "s/^$pinned=//p" .env)" ]]; then
    printf 'FAIL running %s service image differs from intended image; the backend is deployed and serving\n' "$name" >&2
    return 1
  fi
  if [[ -n "$running" && "$running" == "$container" ]]; then
    printf 'PASS %s service: its running container kept, not recreated, healthy on its pinned image\n' "$name"
  else
    printf 'PASS %s service: healthy on its pinned image\n' "$name"
  fi
  return "$provisioned"
}
start_after_ai_db() {
  if [[ "$(docker inspect --format '{{.State.Status}} {{.State.ExitCode}}' "$(docker compose ps -aq ai-db)")" != 'exited 0' ]]; then
    printf "FAIL %s database provisioning waits on the AI database's, which did not succeed; the backend is deployed and serving\n" "$1" >&2
    return 1
  fi
  start_beside "$@"
}
# Bash ignores errexit inside a function called with || or &&, so each step runs in a subshell under set -e of its own:
# any command that fails in it ends that step.
set +e
(set -e; start_subscriptions)
subscriptions_status=$?
(set -e; start_beside AI ai ai-db AI_IMAGE 'waiting up to 720 s for it to drain')
ai_status=$?
analytics_status=0
reader_status=0
if [[ -n "$analytics_left_out" ]]; then
  printf 'FAIL analytics service: %s, so its database is not provisioned and the service is not started; the backend is deployed and serving\n' \
    "$analytics_left_out" >&2
  analytics_status=1
elif [[ -n "$analytics_password" ]]; then
  (set -e; start_after_ai_db analytics analytics analytics-db ANALYTICS_IMAGE 'waiting up to 10 s for it to stop')
  case $? in
    0) ;;
    3) reader_status=1 ;;
    *) analytics_status=1 ;;
  esac
else
  printf 'NOTE analytics service: ANALYTICS_DB_PASSWORD is not set, so its database is not provisioned and the service is not started\n'
fi
if [[ -n "$reader_password_refused" ]]; then
  printf 'FAIL analytics reader: %s, so the reader keeps the password it has; the backend is deployed and serving\n' \
    "$reader_password_refused" >&2
  reader_status=1
fi
# The roadmap service is dark: no route of Caddy's leads to it while ROADMAP_ROUTES is off, so one that does not start
# turns the run red and reaches nobody.
roadmap_status=0
if [[ -n "$roadmap_left_out" ]]; then
  printf 'FAIL roadmap service: %s, so its database is not provisioned and the service is not started; the backend is deployed and serving\n' \
    "$roadmap_left_out" >&2
  roadmap_status=1
elif [[ "$roadmap_service" == deploy ]]; then
  (set -e; start_after_ai_db roadmap roadmap roadmap-db ROADMAP_IMAGE 'waiting up to 15 s for it to stop')
  roadmap_status=$?
else
  printf 'NOTE roadmap service: its secrets are not set, so its database is not provisioned and the service is not started\n'
fi
set -e
failed=
[[ $subscriptions_status -eq 0 ]] || failed='the subscription service'
[[ $ai_status -eq 0 ]] || failed="${failed:+$failed, }the AI service"
[[ $analytics_status -eq 0 ]] || failed="${failed:+$failed, }the analytics service"
[[ $reader_status -eq 0 ]] || failed="${failed:+$failed, }the analytics reader"
[[ $roadmap_status -eq 0 ]] || failed="${failed:+$failed, }the roadmap service"
if [[ -n "$failed" ]]; then
  [[ "$failed" != *', '* ]] || failed="${failed%, *} and ${failed##*, }"
  printf 'FAIL deploy: %s did not pass; the backend is deployed and serving\n' "$failed" >&2
  exit 1
fi
printf 'PASS deployed: immutable image, sync compatibility, process environment and Caddy verified; DB password preserved\n'
