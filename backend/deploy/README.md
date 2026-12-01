# Deploying windmill-backend

Backend CI publishes the server, embedder, subscription and AI service images. The deploy workflow runs
the stack on one VPS under `docker compose`. That second workflow runs itself, and refuses to run on
anything but a SUCCESSFUL `push`-triggered Backend CI/CD on `main` — a red `ctest`, a branch, or a
pull request all stop at the image. It deploys the sha that passed, never `:latest`, so two pushes in
a row cannot ship each other's binary. A manual dispatch runs from `main` and requires a full image
commit SHA. The server, migration, subscription and AI services are pinned to the inspected Docker
content IDs before promotion. The backend, the subscription service and the AI service each get a new
image only from a commit that changes what it is built from; a commit that changes only a service
replaces that service's container alone ([What a deploy replaces](#what-a-deploy-replaces)).
Every candidate carries `sync-compatibility.json`, generated from the same composed registries as its
binary. A missing manifest or unreadable live hello stops deployment before migration, environment
promotion or container replacement. Any change to the minimum accepted schema needs the manual
acknowledgement described below; ordinary backend batches cannot make that cutoff.

Deploys, Web Deploy's `build-and-deploy` job, the production backup, the digest resum, the roadmap copy, roadmap's
cutover and its restore door run one at a time under the `deploy-vps` lock. A pull request's runs never take it, and
neither does a `build-and-deploy` job whose type check or suite did not pass. GitHub keeps one waiting run or job per
lock and cancels it when another arrives, in both directions: a `build-and-deploy` job arriving to wait cancels a
waiting backend deploy or backup, as one of those arriving cancels a waiting `build-and-deploy`. A newer backend deploy
replaces an older one safely.

Web Deploy's runs that can reach the VPS go one at a time under a lock of their own, `deploy-vps-web`, in the order they
began to wait, which for pushes that are not simultaneous is the order they were pushed. A waiting run is replaced by
the next to wait, and a later push carries its commits. Such a run tests the suite with roadmap's room `on`, the
reading production serves, and its `build-and-deploy` job stops before it builds where the running server's room is
anything else. Only that job takes `deploy-vps`, once the type check and the suite have passed, and keeps it from
reading the host's switch to the rsync.

A Web Deploy run on `main` ends `cancelled` in three ways. One replaced while it waited in `deploy-vps-web` ran no
jobs, and the later push carries its commits: nothing to do. One with a `test` leg that hit its time limit skipped
`build-and-deploy`, and one whose `build-and-deploy` was cancelled while it waited for `deploy-vps` built nothing: for
either, on the run of the last merge that touched the web, re-run its failed jobs. Never re-run an older run once a
newer one has deployed: nothing holds a re-run behind a newer release, and its build would land over the newer one.

```
 push to main ─▶ build (the builder image, compiled once)
                   └▶ test (ctest in that image), postgres and e2e (against it)
                        └▶ build-and-push (server, embedder, subscriptions and AI images ─▶ ghcr.io)
                             └▶ deploy.yml, automatically, on that run's success

 (or by hand) run deploy.yml ─▶ render ~/windmill/.env ─▶ ship compose + Caddyfile ─▶ prune + pull + up + migrate

 VPS
 ┌──────────────────── docker compose (private network) ────────────────────┐
 │  caddy :80/:443  ─▶  server :8080   (HTTP + WebSocket + MCP at /mcp)      │
 │       │          ─▶  subscriptions :8082 (/v1/stores/* only)              │
 │       │          ─▶  ai :8084 (/v1/calls/* and /v1/allowance)               │
 │       │          ─▶  /srv/windmill-web (the rsynced SPA, file_server)     │
 │       │              subscriptions :8083 (internal-doors: server only)    │
 │       │              ai :8085 (internal; this network only)               │
 │       │              embedder :8081  (journal echo vectors; model mount)  │
 │       │              migrate (one-shot: applies db/schema.sql)            │
 │       │              subscriptions-db, then ai-db (one-shot ledgers)     │
 │       │              db     :5432   postgres 16  (volume: pgdata)         │
 └───────┴──────────────────────────────────────────────────────────────────┘
   only :80/:443 are exposed, and only to Cloudflare's ranges
```

## What lives where

| Piece | File |
| --- | --- |
| Build (Drogon + libpqxx, compile, `ctest`) | `backend/Dockerfile` |
| Build + test + publish the images (on push to `main`) | `/.github/workflows/backend.yml` |
| The AI service image and its own checks | `/services/ai/Dockerfile`, `/.github/workflows/ai.yml` |
| The subscription service's image and its own checks | `/services/subscriptions/Dockerfile`, `/.github/workflows/subscriptions.yml` |
| Deploy to the VPS (automatic on a green Backend CI/CD; renders `~/windmill/.env`) | `/.github/workflows/deploy.yml` |
| VPS runtime topology | `deploy/docker-compose.yml` |
| Promote the candidate files, prove Caddy loaded them, verify both ledger databases and start their services (runs on the VPS) | `deploy/deploy-production.sh` |
| Disk report, and by choice a clean of unused images, build cache and the journal beyond 200 MB (by hand) | `/.github/workflows/ops-disk.yml` |
| Count how the roadmap's pointers between trees meet one owned subtree per step, its roadmaps by owner and visibility and its pointers alive with no `opens` (by hand, never during a deploy; reads only) | `/.github/workflows/ops-subtree-inventory.yml` |
| Copy roadmap's rows for a rehearsal of its cutover, encrypted to the owner (by hand, with the owner's approval, never during a deploy; reads only), and its test | `/.github/workflows/ops-roadmap-copy.yml`, `test/deploy/ops_roadmap_copy_test.py` |
| Roadmap's cutover onto the sync engine (by hand; it moved production in run 44846026848 and refuses there now), its host stages and their test, which also drives it against a local stack | `/.github/workflows/roadmap-cutover.yml`, `deploy/roadmap-cutover.sh`, `test/deploy/roadmap_cutover_test.py` |
| Pause the site or lift the pause (by hand) | `/.github/workflows/ops-maintenance.yml` |
| Run a cutover's restore again where it stopped (by hand, with the owner's word; production's host refuses it, its floor written) | `/.github/workflows/ops-roadmap-restore.yml` |
| Generate image metadata, guard the cutoff and verify sync admission | `deploy/sync_compatibility.py` |
| What each unit's images are built from, and its fingerprint at a commit, which the deploy renders | `deploy/image_inputs.py` |
| TLS + reverse proxy, and the test that drives it against stand-ins for all public upstreams | `deploy/Caddyfile`, `test/deploy/caddyfile_routes_test.py` |
| The subscription service's database, its role and its `pg_hba.conf` rules (the `subscriptions-db` one-shot; shipped as `subscriptions-db.next` and promoted with the compose file) | `deploy/subscriptions-db/` |
| The AI ledger's database, role and HBA rules, serialized after subscription provisioning | `deploy/ai-db/` |
| Env keys the deploy renders | `deploy/.env.example` |

## One-time VPS bootstrap

1. **Install Docker + compose v2**:
   ```sh
   curl -fsSL https://get.docker.com | sh
   sudo usermod -aG docker "$USER"   # log out/in so the deploy user can run docker
   ```
2. **Open the firewall**: inbound `22` from anywhere, and `80`/`443` from Cloudflare only.
   ```sh
   sudo ufw allow 22/tcp
   for cidr in $(curl -sf https://api.cloudflare.com/client/v4/ips \
                 | jq -r '(.result.ipv4_cidrs + .result.ipv6_cidrs)[]'); do
     sudo ufw allow proto tcp from "$cidr" to any port 80,443
   done
   sudo ufw --force enable && sudo ufw status numbered
   ```
   Caddy refuses non-Cloudflare traffic with a 403 too (the `(cloudflare_only)` gate in
   `deploy/Caddyfile`); the firewall is the layer that survives a Caddyfile mistake.

   A visitor from a range not in the list gets a connection timeout — the site is up for most people
   and dead for some. Re-run the loop whenever a deploy logs a changed list, and prune old rules with
   `sudo ufw status numbered` / `sudo ufw delete <n>`.

   Port 22 is deliberately not restricted, so a bad list is recoverable over SSH:
   `sudo ufw allow 80,443/tcp`, fix, re-tighten (`sudo ufw disable` from the provider's serial
   console if SSH is gone too). Certificate issuance direct to the origin needs 80 wide open — a
   non-issue while DNS is proxied, but re-open 80 on a grey-clouded record until the cert issues.
3. **DNS**: point `DOMAIN_APP` and `DOMAIN_API` A records at the VPS IP. Certs will not issue until
   this resolves.
4. **Authorize the CI key**: append the deploy public key to the SSH user's `~/.ssh/authorized_keys`.

The deploy job creates `~/windmill/` and everything under it.

## GitHub configuration

**Secrets** — Settings → Secrets and variables → Actions → Secrets:

| Secret | Value |
| --- | --- |
| `SSH_HOST` | VPS IP or hostname |
| `SSH_USER` | deploy user (must be in the `docker` group) |
| `SSH_PORT` | SSH port (e.g. `22`) |
| `SSH_KEY` | CI deploy **private** key (whole PEM) |
| `POSTGRES_PASSWORD` | Postgres password |
| `AI_DB_PASSWORD` | AI database role password, 64 lowercase hex characters |
| `AI_PASS_PRIVATE_SEED` | Optional backend-only Ed25519 32-byte private seed as unpadded base64url; empty leaves its pass door unmounted and journal echoes dark, since the backend signs its own background passes to the AI service with it (`AI_SERVICE_URL` is `http://ai:8084` in the compose file) |
| `AI_CARRY_KEY` | 32 random bytes encoded as unpadded base64url |
| `AI_FUNDING_SECRET`, `AI_OPERATOR_SECRET` | Distinct 32–256 character bearer secrets; ASCII letters, digits, `_`, `-`. The funding secret also reaches the server, whose grant sweep funds each paid period's grant on the AI service's internal listener ([The AI service](#the-ai-service)) |
| `SUBSCRIPTIONS_DB_PASSWORD` | The subscription database role's password, 64 lowercase hex characters ([below](#the-subscription-database)) |
| `APPLE_TEAM_ID` | The ten-character Apple team identifier, which the web build writes into the iPhone app's association file ([below](#frontend)) |

**Variables** — same page → Variables:

| Variable | Value |
| --- | --- |
| `DOMAIN_APP` | the single origin (SPA + path-routed backend), e.g. `example.com` |
| `DOMAIN_API` | alias for the API host, e.g. `api.example.com` |
| `ACME_EMAIL` | Let's Encrypt contact address |
| `RESEND_FROM` | verified sender address |
| `AI_PASS_KID`, `AI_PASS_MIN_VERSIONS` | Optional backend issuer key ID and JSON profile minimum versions; required when its seed is set. Compose fixes its environment to production. The pass door signs for the uses the object lists and answers any other `invalid_request`: production lists `gym.coach`, `journal.talk` and `roadmap.coach`, each at 1. The render does not check the object, and a server given one it cannot read does not start: read the variable before changing it and keep every key |
| `AI_PASS_KEYS` | JSON object mapping key IDs to 32-byte public keys encoded as unpadded base64url; `{}` keeps public AI admission dark |
| `WINDMILL_MCP_ALLOWED_ORIGINS` | comma-separated Origins, or empty for all |

Those two tables are the minimum that makes the deploy run, not the whole set. Every other key —
vendor credentials, admin bearers, the reminder and nudge arming pairs — is read by `deploy.yml`'s
`env:` block and written by its hand-maintained key list. **That file is the authority**: a name in
`env:` but missing from the list is never written and is unsettable from GitHub. Add a key in both
places, and describe it in `deploy/.env.example`.

`GITHUB_TOKEN` publishes the images to GHCR. The VPS pulls them anonymously, so the GHCR package
must be public.

## Day-to-day

- **Deploy**: automatic on every green Backend CI/CD run on `main`; Actions → Deploy to VPS → Run
  workflow is the by-hand path. It rewrites `~/windmill/.env` wholesale from GitHub secrets +
  variables — only `POSTGRES_PASSWORD` is preserved from the host, beside the commit and image pins of
  each unit it keeps ([What a deploy replaces](#what-a-deploy-replaces)) — and refuses before touching the
  box if `DOMAIN_APP`, `DOMAIN_API`, `ACME_EMAIL`, `POSTGRES_PASSWORD`, `SUBSCRIPTIONS_DB_PASSWORD` or
  `RESEND_FROM`, `AI_DB_PASSWORD`, `AI_CARRY_KEY`, `AI_FUNDING_SECRET` or `AI_OPERATOR_SECRET` is unset.
  `CF_IPS` is configured nowhere: the job fetches Cloudflare's live edge list, falls back to the
  committed default in `deploy/docker-compose.yml`, and refuses on the same guard if both come back
  empty — an empty allow-list would make Caddy 403 the whole site.
  Success also requires the running server's image reference and content ID to match the pinned
  image, a hello advertising that image's exact schema/minimum, and the PID 1 allowance mode and
  Coach output cap to match resolved Compose configuration. Readiness is retried up to 30 times;
  each probe has a timeout. The excluded boundary schema and every previously supported schema
  removed by the cutoff must return `426 upgrade-required` at hello, push, pull and WebSocket
  upgrade. The runtime receipt names the checks that passed. Last, the `subscriptions-db` one-shot must
  pass ([below](#the-subscription-database)) and the subscription service must turn healthy on its pinned
  image ([below](#the-subscription-service)). Then AI provisioning and its service must pass
  ([below](#the-ai-service)). Credentials and failed command output are never
  dumped. This proves configuration reached PID 1 and the selected
  image serves HTTP; output-cap enforcement requires a binary that supports that setting.
- **Logs**: `cd ~/windmill && docker compose logs -f server` (or `caddy`, `db`, `embedder`, `subscriptions`, `ai`).
- **Status**: `docker compose ps`.
- **Rollback**: dispatch the deploy workflow with `image_tag` set to the chosen commit SHA. Each unit
  whose inputs at that commit differ from the live deployment's goes back to that commit's image, and
  one whose inputs match keeps the image it runs, which was built from them
  ([What a deploy replaces](#what-a-deploy-replaces)). A backend that goes back needs the server and
  `embedder-<sha>` images, and the server image must contain its compatibility manifest. A commit
  with no `subscriptions-<sha>`, as one built before Backend CI published the service, deploys its
  backend and leaves the running subscription container as it is, never recreating it, printing
  `NOTE subscription service: no image could be pulled for this commit, so its running container is kept as
  it is, on sha256:…` and `PASS subscription service: its running container kept, not recreated, healthy on
  its image`. On a host where no subscription container runs, it is refused before anything changes with
  `FAIL no subscription service image could be pulled for this commit, and none runs here to keep`. A
  `subscriptions-<sha>` built before the internal doors (`subscriptions · the backend reads the feed and each
  account behind the internal listener's secret`) cannot read the alias compose gives it in
  `SUBSCRIPTIONS_INTERNAL_ADDRESS`: rolled back to, it exits at start with `SUBSCRIPTIONS_INTERNAL_ADDRESS is
  malformed` and restarts in a loop, the run turns red at its health check, and Caddy answers `/v1/stores/*`
  with 502; dispatch with that commit or a newer one. An `ai-<sha>` built before the AI ledger's
  `0002_background.sql` (`ai · a call under a server pass is background work, paid from Windmill's own
  budgets`) refuses a ledger that has applied it: rolled back to, it exits at start and restarts in a loop,
  and `/v1/calls/*` answers 502; dispatch with that commit or a newer one
  ([services/ai/RUNBOOK.md](../../services/ai/RUNBOOK.md)). Only the images go back: the run renders `.env` and ships `docker-compose.yml`, the Caddyfile and
  `deploy-production.sh` from the branch it is dispatched on (`main` only), and `migrate` applies the
  selected image's own `db/schema.sql`.
  A lower minimum is a compatibility change too and requires exact manual acknowledgement. That
  acknowledgement does not make old binaries safe for data written under newer rules.
- **Rollback floor**: the oldest image that is safe to run is `c0b57e16f`, the commit roadmap's
  cutover onto the sync engine ran from: `roadmap-engine.floor` on the host names it, and the deploy
  refuses an image that does not descend from it, since an older image ignores roadmap's switch
  ([below](#roadmaps-cutover-onto-the-sync-engine)). It descends from the two floors before it: the
  commit `backend · purge the retired gym and journal cutover copies`, below which an image's schema
  recreates retired cutover storage its binary depends on, and `0255cb907`, below which an image
  writes `tree_nodes`' `pos_x`, `pos_y` and `pos_hlc` on every tree save, columns no image's schema
  puts back. Restoring a pre-engine backup is unsupported. A restore from an engine-era
  backup must apply the current schema before starting writers and regenerate `sync_meta.epoch`
  as [the engine restore contract](../../docs/foundation/engine.md) requires.
- **Migrations**: `db/schema.sql` is idempotent and re-applied on every deploy by the `migrate`
  one-shot, a plain `psql`. It removes the retired gym and journal cutover copies while keeping
  the engine tables and current user data.
- **Native Apple sign-in**: the identity-token exchange defaults off (`APPLE_NATIVE_ENABLED=0`);
  [AUTH.md](../AUTH.md) names its audience and app configuration.
- **Backup**: the dispatch-only `gym-backup.yml` writes a custom-format dump of the products database,
  and separate dumps of the subscription and AI databases once provisioned, to
  `~/windmill/backups/` on the VPS, checks that `pg_restore --list` names each one's database, and
  records each sha256.
  Dumps made before the cutover-copy purge retain those copies. The repository defines no scheduled
  database backup or backup rotation; this workflow keeps each dump until it is removed manually.
  The cutover evidence purge does not touch this directory. Host-managed cron jobs and provider
  backup policies must be checked on the host and with the provider.
- **DB shell**: `docker compose exec db psql -U windmill windmill`.
- **Disk**: every deploy prunes images no container uses and the Docker build cache before it pulls,
  so the host keeps the live images plus the candidate; volumes are never pruned. Actions → Ops · VPS
  disk → `report` prints `df`, Docker usage, image and container sizes and `~/windmill` by folder;
  `clean` also prunes images and build cache and, where the deploy user has passwordless sudo, trims the
  systemd journal to 200 MB. Neither touches volumes, containers or `~/windmill/backups`.

## The AI service

The AI container serves public port 8084 and internal port 8085 on the private Compose network.
The server's grant sweep is the internal listener's one caller: compose hands the server `AI_FUNDING_SECRET` and sets
its `AI_INTERNAL_URL` to `http://ai:8085` only with it, so the server holds both or neither and never starts with one
of the pair. With both, every paid production period the feed records is brought to the grants door until the
service takes it ([Windmill One: the entitlement copy](#windmill-one-the-entitlement-copy)); with the AI service down
each grant waits owed in `period_grants`, and the sweep funds it at its next attempt once the service answers again:
a minute after the first attempt it missed, at most an hour after a long outage.
Caddy routes exactly `/v1/calls/*`, `/v1/pictures/*` and `/v1/allowance` to 8084 before the backend catch-all, and
preserves WebSocket upgrades. It strips the product session cookie and installation header. Caddy's
global runtime log encoder removes request objects and headers, including on upstream errors, so
neither passes in `Sec-WebSocket-Protocol` nor caller IDs in URLs enter those logs.

`windmill_ai` is a separate database owned by the nonsuperuser role `windmill_ai`. The `ai-db`
one-shot runs after `subscriptions-db`, giving the shared HBA file one writer at a time, and writes
its block as `subscriptions-db` writes its own ([The subscription database](#the-subscription-database)):
the two blocks lead the file, `windmill_ai` first, so a deploy that changes neither set of rules prints
`rules unchanged` for both. Its rules admit only that role to its ledger, reject every other role
(including the backend's superuser), and deny its role access to all other databases. Before
reloading, it validates that the backend can still connect; after reloading, it probes that path and
restores the old HBA file on failure. Both TCP and local socket paths use these rules. The AI
process migrates its ledger on startup.

A deployment validates the AI credentials and, before promoting any files, pins `ai-<sha>` to its
immutable image ID, or keeps the pinned image when nothing it is built from changed. When that tag is
absent, an existing pinned AI image may be retained; a fresh host is refused. AI provisioning and
startup happen after backend verification, so an AI startup failure makes deployment red while the
backend continues serving. The process has a read-only root, a small memory-backed `/tmp`, no host
ports, no Linux capabilities, no privilege escalation and core dumps disabled. Its image contains the release identity used by Sentry.

Docker allows AI 720 seconds to stop, beyond its 660-second drain and 600-second text-call deadline.
The infrastructure check asserts this ordering. The deploy waits for graceful replacement and then
for ledger-backed health. `/health` is readiness of the process and ledger; it does not contact a
provider. The optional `AI_ANTHROPIC_KEY` and `AI_OPENAI_KEY` reach only this container.
Existing backend provider credentials remain while their feature callers have not migrated.

The new required secrets must be configured before this deployment path runs. Generate each database
and internal bearer secret separately with `openssl rand -hex 32`. Generate the carry key with
`openssl rand -base64 32 | tr '+/' '-_' | tr -d '=\n'`. Keep that key stable across releases so
existing carry remains readable. `AI_PASS_KEYS={}` is the default; opening caller admission requires
production issuer public keys. Transcription also needs an active One grant and a configured
provider. Its billing verification is a deployment acceptance gate in the service runbook; no
deployment command performs a billable provider call.

The backup workflow dumps this database as its own role, verifies `pg_restore --list` identifies
`windmill_ai`, and records a checksum separately from product and subscription dumps. Recover an AI
HBA block that was edited manually by removing only the lines between `# BEGIN windmill_ai` and
`# END windmill_ai` from the cluster's HBA file as its OS user, reloading Postgres, then rerunning
`ai-db`; do not remove the subscription block.

### Restore the AI database

Replacing production accounting data needs the owner's approval. Pause deployments and persist
`AI_PASS_KEYS={}` in both the deployment configuration and the host's `.env` before restoring.
Keep the previous public-key set securely for the later decision to reopen admission. Stop AI;
the product and subscription services can keep serving.

From `~/windmill`, verify the dump's recorded checksum and `pg_restore --list` identifies
`windmill_ai`. Then restore through its own role:

```sh
set -eu
AI_RESTORE_DUMP="$PWD/backups/<ai-backup>.dump"
export PGPASSWORD=$(sed -n 's/^AI_DB_PASSWORD=//p' .env)
docker compose stop ai
docker compose exec -T db dropdb -U windmill windmill_ai
docker compose run --rm --no-deps -T ai-db
docker compose exec -T -e PGPASSWORD db pg_restore -U windmill_ai -d windmill_ai \
  --single-transaction --exit-on-error --no-owner --no-acl < "$AI_RESTORE_DUMP"
docker compose up -d --no-deps --pull never ai
docker compose exec -T ai curl -fsS http://127.0.0.1:8085/health
```

Startup migrates the restored database and ends orphan reservations conservatively. The grants a restore lost
need no step: once a day the server's grant sweep brings the service again to every grant of a running period it
settled, whatever the service answered, so within a day of the restore the service holds them as `period_grants` does. Results were
memory-only and cannot be restored. Inspect assumed calls and pinned budgets through the internal
doors in [the AI runbook](../../services/ai/RUNBOOK.md). Keep caller admission closed until the
owner has reconciled the interval after the backup with provider accounting: a backup cannot
recover missing calls or their charges, and restoring an older fuse total is not evidence of new
spending capacity. Reopening admission is a separate decision after that accounting gap is settled.

## What a deploy replaces

Backend CI builds every image again for each commit it runs on, and no two builds share a content ID,
so the deploy decides what to replace from what each image is built from. Three units deploy apart:

| Unit | Its images | Built from |
| --- | --- | --- |
| backend | the server's, which `migrate` runs too, and `embedder-<sha>`; every other image its services run, `postgres:16` and `caddy:2` among them, is pulled on every deploy | `backend/` but `deploy/` and `test/deploy/`, though `deploy/sync_compatibility.py` counts; `services/embedder/`; `packages/api-contract/`, which `backend/Dockerfile` copies whole |
| subscription service | `subscriptions-<sha>` | `services/subscriptions/` |
| AI service | `ai-<sha>` | `services/ai/` |

`.github/workflows/backend.yml`, which builds them all, counts for every unit, and Markdown for none;
`deploy/image_inputs.py` holds the rules. The deploy workflow renders each unit's fingerprint at the
commit it deploys, `BACKEND_INPUTS`, `SUBSCRIPTIONS_INPUTS` and `AI_INPUTS`: the sha256 of the git
tree entries the unit counts there. A unit is unchanged when its fingerprint is the live `.env`'s and
the image it is pinned to (`SERVER_IMAGE`, `SUBSCRIPTIONS_IMAGE`, `AI_IMAGE`) is still on the host,
which the prune leaves any image a container uses; the backend also needs the live `.env` to name its
commit, `BACKEND_TAG`. An unchanged unit keeps its pin, and the backend its `BACKEND_TAG`; nothing
pinned is pulled for it, and the run prints `NOTE backend: nothing it is built from changed, so it keeps
its image, built at <sha>`, or `NOTE subscription service: …` and `NOTE AI service: …, sha256:…`. A
kept backend still pulls every image of its services that no content ID pins (its embedder's at
`BACKEND_TAG`, the database's, Caddy's and the one-shots'), so a compose file that names another one
finds it. Every other unit is pulled at the commit and pinned to the content ID it was pulled as, and
the run says why: `NOTE <unit>: pulls this commit's image, since` this commit changes what it is built
from, the live deployment holds no fingerprint for it (as on the first deploy on a host), pins no
image for it or records no commit for it, or the image it is pinned to is not on this host. A service
kept for want of an image at the commit keeps the live fingerprint too, so the next deploy pulls it
again. A backend whose containers do not start under the promoted files stops the run with `FAIL
backend containers did not start on the promoted files; .env.bak holds the previous .env`.

`BACKEND_TAG` names the server's image, its embedder's and the server's Sentry release, which is also
the MCP handshake's `serverInfo.version`; a kept backend goes on reporting the commit it was built
from. Each service's image carries its own release.

Every deploy still runs `docker compose up` for every service, and every check in this runbook.
Compose recreates a container whose resolved configuration changed, on the image it is pinned to:
a secret or variable a kept unit reads that changed in GitHub, or a change to its own definition in
`docker-compose.yml`, recreates that unit's container, which the run then verifies like any other; one
it does not read leaves it running. The one-shots `migrate`, `subscriptions-db` and `ai-db` run again,
and Caddy follows the rule below.

A rollback fingerprints the commit it names, so it returns each unit whose inputs there differ from
the live ones to that commit's image ([Rollback](#day-to-day)).

## What a deploy does to the running server

A deploy replaces the server's container when the backend changed, or a value the server reads did
([What a deploy replaces](#what-a-deploy-replaces)). While the old container stops and the new one
starts, Caddy answers 502 to a request the server does not take. A deploy that ships a changed
Caddyfile also recreates Caddy, which refuses connections until it listens again. A rehearsal of such
a deploy on a stand-in server, probing the edge every 0.2 s, saw about 2 s of 502 and then about 1 s
of refused connections.

When `docker compose up -d` replaces the server's container, Docker sends it `SIGTERM`, waits
`stop_grace_period`, then sends `SIGKILL`. Two numbers decide whether the server gets to finish, and
they are kept together:

| What | Value | Where |
| --- | --- | --- |
| The server's deadline for everything still running after the signal | 5 s | `RoomRegistry::kShutdownSaveBudget` |
| The time Docker gives the container to stop | 10 s | `stop_grace_period` of `server` in `docker-compose.yml` |

At the signal the server takes no new write on any door: a new connection is refused, an open one
is closed once the request on it has been answered, and a request that still reaches it is answered
a bare `503`. It saves what is in flight and what its rooms still hold. A stop that is over inside
the 5 s ends by itself. One that is not is cut there, whatever is still running: the server logs
`server_stop outcome=cut-at-deadline`, then `roadmap_tree_save outcome=lost-at-shutdown rooms=N` for
the rooms that hold a write the store does not. Either way it writes out its log and its failure
reports within 3 s more (`ProcessStop::kExitFlushLimit`), leaving reports it cannot send by then,
and exits 0 (`SPEC.md`, "The server stops in one order").
The 10 s is that deadline, the 3 s, and room to spare, rounded up; a stop cut at the deadline
with no report left to send measures 5.0 to 5.1 s. Compose's own default, were the line removed, is also 10 s, and stating it
is what keeps the two numbers together: a server killed at the end of the grace period loses what it
had acked and not stored without the `lost-at-shutdown` line, so the deadline may be raised only
with the grace period, and the `deploy_stop_grace` check in ctest fails when the grace no longer
covers both. The first deploy that carries a new `stop_grace_period` stops the old container under
the grace that container was created with, so a changed value holds from the deploy after.

## Coordinated client cutoff

The repository registry is schema 16 / minimum 16. Every schema in that interval carries explicit gym
`other`, finite normalized loads without a fixed kg cap, nullable derived metrics and sets with neither a kind nor an
RPE.

- **Production.** Its hello advertises schema 16 / minimum 16 and answers schema 15 `426 upgrade-required`.
  - [Deploy to VPS 46619235928](https://github.com/neigrok/windmill-monorepo/actions/runs/46619235928) moved it from
    15 / 15 on 2026-12-01, with the image of `3a95e2458` (image ID `sha256:a66cb986…`).
  - An anonymous hello at 16 (16 / 16) and at 15 (`426`) after it confirmed this.
- **Android.** The latest published release is
  [0.20.0 / code 592](https://github.com/neigrok/windmill-monorepo/releases/tag/android-v0.20.0), tag
  `android-v0.20.0` at `9c187c7b`. It speaks schema 16 / minimum 16.
  - The signed APK updated 0.19.0 in place and kept its local work.
  - Debug builds of both tags met a local server of schema 16 (step 3 below). 0.19.0's signed-out and queued sets
    arrived without `rpe` after the update. Before it, 0.19.0 showed Update required and kept its work
    ([the release record](../../apps/android/README.md#ci-and-releases)).
- **iOS.** 0.2.0 (44), from `5f35b6d43` through [iOS release 46598773723](https://github.com/neigrok/windmill-monorepo/actions/runs/46598773723),
  is VALID, internally IN_BETA_TESTING and externally READY_FOR_BETA_SUBMISSION; its receipt reads `betaAccess`
  VERIFIED (one internal group with access to all builds, two testers). It speaks schema 16 / minimum 16.
- **Digests.** [Digest resum 46619526018](https://github.com/neigrok/windmill-monorepo/actions/runs/46619526018)
  ran after the schema 16 deploy: 53 scopes seen, two digests moved.

Web Deploy promotes each web push to `main` once the live hello admits it.

- **The last complete promotion.**
  [Run 46600746356](https://github.com/neigrok/windmill-monorepo/actions/runs/46600746356), attempt 2, source
  `e4e117ff3`, schema 16 / minimum 16. It was held at 15 / 15 until the deploy above. The live gym chunks carry the
  schema 16 client.
- **Not monitored:** the host's free disk.
- **Unverified:** queued client delivery and final native availability.

The deployment guard requires exact acknowledgement for any further minimum change.

Schema 16 drops the gym set's `rpe` (engine.md §2.4). A client of 15 or older would still write it and be refused, so
the minimum rises to 16 with it: a server at 16 answers a client of 15 or older `426 upgrade-required` at hello, push,
pull and the live upgrade. It drops a lattice field, so the digest resum runs once the deploy is live
([below](#resum-the-scope-digests)). The schema drops `gym_sets.rpe`, `rpe_stamp` and `gym_set_revisions.rpe` while the
old server still runs, and that server's set reads name `rpe`: until the new server replaces it, gym reads answer 500
and report to Sentry. The burst ends with the swap and is not a regression.

Schema 15 narrows roadmap's `meta.visibility` and `meta.reach` to private and public, and `reach` opens a roadmap at
public alone (engine.md §2.4, A.1): Share has two states, and no roadmap holds `unlisted`. A rule clients enforce
changes, so the minimum rises to 15 with it. A server at 15 answers a client of 14 or older `426 upgrade-required` at
hello, push, pull and the live upgrade; Web Deploy holds a schema 15 web until the live hello advertises 15; and Deploy
to VPS takes the raise only with its exact acknowledgement (step 4 below).

Schema 14 adds `values` to a restore that brings a keyed record back alive (engine.md §6.4) and keeps minimum 11, so
the promotion rule below admits a schema 14 web against a schema 13 server; a client sends the values only once a
hello served as its account advertises 14, and to an older server the life alone, which it admits.

Schema 13 composes roadmap's registry beside gym's and journal's, and the server binds it
(`products/roadmap/sync/`). The server reads `ROADMAP_ENGINE_ENABLED` only from the host's `roadmap-engine.env`, which
holds `ROADMAP_ENGINE_ENABLED=1` ([below](#roadmaps-cutover-onto-the-sync-engine)), so production serves roadmap's
scopes from the `roadmap_*` tables `db/schema.sql` creates, into which the cutover
([roadmap on the engine](../../docs/foundation/roadmap-on-the-engine.md) §8.1) adopted production's roadmaps, and the
rooms' routes and `/v1/socket` answer 410 `client-update-required` (`SPEC.md`, HTTP surface). Roadmap's own tables
stay beside them, served by nothing, until the Roadmap on the engine tree's node `m5-delete-roadmaps-own-sync` deletes
them with roadmap's own sync.

A change of the registry's minimum ships in these steps. The old minimum is the live hello's `minSchema` and the new
one the composed registries' `minVersion`; for schema 16 they are 15 and 16, so schema 15 is refused.

1. Keep a maintenance image of the live server's interval available. Automatic deployment refuses a candidate minimum
   that differs from the live server's.
2. Prepare readers of the new registry on every surface, keeping stored values and pending writes. Web Deploy retains
   the complete pinned `dist`, source/file-hash manifest and composed compatibility artifact before checking the live
   anonymous hello. It holds promotion before mkdir/rsync unless live schema is at least the client minimum and live
   minimum accepts the client schema; incompatible or unreadable state leaves the served web files intact. Each bound
   sender keeps writes ready until an owner/token/replica/epoch-matched fresh hello advertises a server schema at least
   the client's generated registry minimum.
3. Verify the signed Android update over the public replacement floor, including retained local work and delivery
   against a server of the new registry. Upload the exact iOS version/build through the manual `ios-release.yml`
   workflow and check processing, beta readiness and intended tester availability. Verify both native replacements
   against the candidate, publish the Android release, and verify both upgrade destinations. TestFlight status alone
   proves no tester access.
4. Record the full backend commit SHA and the immutable image ID: what the host's `docker image inspect --format
   '{{.Id}}' ghcr.io/neigrok/windmill-monorepo:<sha>` gives.
   - The host stores images by their manifest-list digest, which Backend CI/CD's `build-and-push` job prints under
     *ImageID*. The registry is private.
   - A merge to `main` cancels a Backend CI/CD run in progress, so take the latest `main` commit that has an image.

   Read the live minimum again, then dispatch **Deploy to VPS**
   from `main` with that `image_tag`, `expected_old_minimum` the live minimum, `expected_new_minimum` the registries'
   `minVersion` and `expected_image_id` the recorded ID (`15`, `16` and the ID for schema 16). Both raises and lowers
   require exact acknowledgement. An interrupted attempt reads live state again. A fresh host uses old minimum 0.
5. The deploy's verify step requires the new schema and minimum at hello, and `426 upgrade-required` at hello, push,
   pull and WebSocket upgrade for every schema from the old minimum to the one below the new (15 alone for schema 16);
   it fails the deploy otherwise. Verify `windmill_resum_sync_digests` completed ("Resum the scope digests" below).
   Active Gym HTTP routes require the generated minimum header and return `426 client-update-required` for
   missing/old carriers before JSON, image or SSE delivery. Verify queued native/web work delivers only after a fresh
   compatible hello. Cached web and old native clients retain local work and show their existing update-required
   surface. Retry the held Web Deploy run after the backend is compatible, or dispatch the exact accepted main source.
   Each attempt retains a separate pinned web artifact; inspect its full source SHA, schema and file hashes. The
   preflight reads the current compose deployment and promotes no backend state. Verify the new web release and real
   queued delivery after promotion.
6. Keep a maintenance image of the new interval available. Roll back only to an image whose registry reads every value
   the live database holds. Automation resumes when candidate and live minimum match. Server and migration use the
   same pinned image ID.

The guard queries anonymous hello with a high schema header to read live metadata even during a
manually acknowledged downgrade. This is a metadata read, not a client capability claim. It neither
uses account credentials nor changes the running stack. It runs after candidate validation/pull and
before any candidate migration or promotion.

## Restore a database backup

Keep deployments paused and stop any database writers outside this Compose stack. Close client
ingress first; restore, migrate, rotate and verify the epoch with the server stopped, then restart
the server before reopening ingress. This avoids serving the restored database under its saved
epoch, but cannot force a reconnecting client to pull before pushing. Use an image compatible with
the dump and containing `windmill_rotate_sync_epoch`. From `~/windmill`, verify the backup's recorded
sha256 and `pg_restore --list` before replacing the database. Each actual restore, including another
restore of the same dump, needs a fresh random epoch.

```sh
set -eu
RESTORE_DUMP="$PWD/backups/<backup>.dump"
RESTORE_DIR=$(mktemp -d "$PWD/backups/restore-XXXXXXXX")
openssl rand -hex 16 > "$RESTORE_DIR/new-epoch"
docker compose stop caddy
docker compose stop server migrate
docker compose exec -T db dropdb -U windmill windmill
docker compose exec -T db createdb -U windmill -O windmill windmill
docker compose exec -T db pg_restore -U windmill -d windmill \
  --single-transaction --exit-on-error --no-owner --no-acl < "$RESTORE_DUMP"
docker compose run --rm migrate
docker compose exec -T db psql -U windmill -d windmill -XAt \
  -v ON_ERROR_STOP=1 -c 'select epoch from sync_meta' > "$RESTORE_DIR/old-epoch"
docker compose run --rm --no-deps -T server windmill_rotate_sync_epoch \
  "$(cat "$RESTORE_DIR/old-epoch")" "$(cat "$RESTORE_DIR/new-epoch")" \
  >> "$RESTORE_DIR/epoch.log" 2>&1
cat "$RESTORE_DIR/epoch.log"
test "$(docker compose exec -T db psql -U windmill -d windmill -XAt \
  -v ON_ERROR_STOP=1 -c 'select epoch from sync_meta')" = "$(cat "$RESTORE_DIR/new-epoch")"
docker compose up -d server
docker compose up -d caddy
```

Keep the restore directory as the receipt. If rotation times out, is interrupted or its answer is
lost, retry **only the tool command** with those same two saved epochs. It locks `sync_meta` and
commits one update; concurrent/repeated calls with the same pair return `already-applied` without
writing. An unexpected current epoch refuses with `epoch-mismatch`. Exit 0 means rotated or already
applied, 2 means invalid arguments/configuration or a mismatch, and 1 means an unexpected failure.
On any failure, keep the server stopped; inspect the completion before retrying. Do not regenerate
the receipt, read a new expected epoch, or rerun `pg_restore` as a rotation retry. Ordinary deploys
and process restarts never rotate the epoch.

The tool uses `DATABASE_URL` and the server's Sentry settings. It emits a structured
`sync.epoch.rotate` completion (`ok`, `already-applied`, or a refusal/failure) with duration, without
credentials or epoch values. Rotation changes only `sync_meta.epoch`, leaving restored rows intact.
When a client processes the epoch change, it clears cursors and staging, re-identifies and
rebootstraps. This single durable transition retains unsent entries and returns still-pending
old-epoch acknowledgements to ready at their original commit positions, ahead of dependent edits
and deletes. A validated, authenticated push success or replica conflict with a changed epoch
triggers recovery before retry, including a `409 gap`, so recovery works whether push or pull
arrives first. When no older acknowledgement needs replay, a successful changed-epoch response is
recorded atomically with that transition. Otherwise the older work replays first. A command retains
its resolved identities so its next write map moves pending dependents to the recreated record's
id and `born`, even when earlier starts joined a different session. Later retained commands that
shared that target also follow it, preventing replay from creating a second session. Successful
proposal applies have durable server receipts, so replay cannot turn an applied removal into a
refusal after its routine and proposal have been deleted. If another replica's delete arrives before
a retained create, the server stores the absent record's death so the later create cannot resurrect
it. A delete aimed at a live record with a different `born` is refused `unknown-record`, keeping the
delete in a notice.

While the client's local store survives, work still owed by its outbox survives the restore
([spec §7.5](../../docs/foundation/engine.md#75-puller-reset-and-epoch-change)). Recovery replays it
in commit order; an unreplayable intent is refused with its content retained in a notice. Fully
settled server writes newer than the backup are lost; rotation cannot reconstruct work no client
still owes. Restoring a backup also cannot recover a cleared or lost client store.
These guarantees require both the updated server and updated clients. Older clients can settle a
dependent delete before replaying its source; older servers can acknowledge an absent delete
without preserving its death or lack a successful command's durable replay receipt. Epoch rotation
alone cannot correct those implementations.

## The subscription service

`subscriptions` runs the Windmill One subscription service
([ARCHITECTURE.md](../../services/subscriptions/ARCHITECTURE.md)) from
`ghcr.io/neigrok/windmill-monorepo:subscriptions-<sha>`, the image Backend CI builds from
`services/subscriptions` for the same commit as the server's. The public listener answers `GET /health`
and the App Store notification door, `POST /v1/stores/app-store/notifications`, which trusts Apple's root
alone, and 404s every other path; no App Store Connect setting sends notifications to it yet.

- **Routing**: Caddy forwards `/v1/stores/*`, on both hosts and behind the Cloudflare gate, to the public
  port, 8082, and nothing else; the server never sees such a path. Under `/v1/stores/app-store/` it
  answers 403 to any client whose `CF-Connecting-IP` is outside 17.0.0.0/8, the one subnet Apple documents
  for App Store Server Notifications, so a probe of the door from anywhere else is refused at the edge; to
  probe the service itself, `docker compose exec -T subscriptions curl` it on its own port. The internal port,
  8083, is published nowhere and no Caddy route names it. The internal listener binds `subscriptions-internal`,
  the service's alias on `internal-doors`, an `internal: true` network only the server shares, so Caddy and
  the embedder cannot reach it; its doors also ask for `SUBSCRIPTIONS_INTERNAL_TOKEN`
  ([below](#windmill-one-the-entitlement-copy)).
- **Healthy** means the image's `HEALTHCHECK`, a `curl` of the internal listener's `/health` every 10 s,
  answers 200 `{"status":"ready"}`: the service opened and migrated its ledger before it listened, and the
  ledger answers. Three failures in a row make it `unhealthy`. Docker restarts the container when its
  process exits (`restart: unless-stopped`), never because it is unhealthy.
- **Status**: `docker compose ps subscriptions` shows `(healthy)`, and
  `docker compose exec -T subscriptions curl -s subscriptions-internal:8083/health` prints the answer.
- **Logs**: `docker compose logs -f subscriptions`, one JSON object per line: `ledger open` with the
  ledger's epoch at start, then one line per request, one `store.notification` line per App Store
  delivery with its `outcome` and `code`, and one `sweep.inbox` line for each sweep pass that met a row. Its Logs and failure reports go to the server's
  Sentry project under the same environment, with the commit the image was built from as release; the
  `operation` tag, such as `ledger.open`, names a failure.
- **Restart**: `docker compose restart subscriptions`. It stops within Docker's 10 s and exits 0.
- **In a deploy**: `deploy-production.sh` pins the service to the content ID it pulled
  (`SUBSCRIPTIONS_IMAGE` in `.env`), or keeps the one it is pinned to when nothing it is built from
  changed ([What a deploy replaces](#what-a-deploy-replaces)), before anything changes, and starts it with
  `docker compose up -d --no-deps --pull never subscriptions` once the backend is verified and
  `subscriptions-db` has passed. AI provisioning follows the subscription service's health check.
  It waits up to 60 s for `healthy`, checks that the container runs the
  pinned content ID, and prints `PASS subscription service: healthy on its pinned image`. Otherwise it
  prints `FAIL subscription service …; the backend is deployed and serving` and the run is red, with the
  container it started left as it is and nothing rolled back; while the service is down, Caddy answers
  `/v1/stores/*` with 502. A `subscriptions-db` FAIL ends the run before this step and leaves the running
  service as it was. A commit without its own `subscriptions-<sha>` keeps the live service's container as it runs
  ([Rollback](#day-to-day)).
- **What gates it**: Backend CI calls the service's own checks, `subscriptions.yml`, as a job its image
  publish needs, so a red check publishes no image and deploys nothing. A commit that changes only
  `services/subscriptions` runs every Backend CI check and replaces the service's container alone
  ([What a deploy replaces](#what-a-deploy-replaces)).

## The subscription database

The subscription service keeps its ledger in `windmill_subscriptions`, a database of its own in this
cluster, owned by a role of the same name. The `subscriptions-db` one-shot
(`deploy/subscriptions-db/provision.sh`) provisions the database on every `docker compose up`, so on
every deploy and against the existing volume, as `migrate` applies the schema. Its `psql` connects as the
backend does, as `windmill` over the network to the backend's database.

1. It puts the rules in `deploy/subscriptions-db/pg_hba.conf` between lines starting
   `# BEGIN windmill_subscriptions` and `# END windmill_subscriptions` that each run replaces. The
   ledgers' blocks (this one and `ai-db`'s `windmill_ai`) lead the cluster's `pg_hba.conf` in the order
   of their names, so `windmill_ai` stands first and either one-shot, run again with its rules as they
   are, writes the file it found. A live file holding a ledger block with no end, or a block marked as
   any ledger but the two, stops the run with the file as it was. What stands ahead of this block is
   read as Postgres reads the file, from `pg_hba_file_rules`, so comments, continued lines and included
   files count as they do for a connection: every rule ahead of the block's first must reject, or name
   neither `windmill_subscriptions` nor its role, as a name, `all`, a `same…` keyword, a group or a
   pattern. A rule that does not stops the run and leaves the file as it was, in force or not, for that
   rule to be removed by hand; a run over such a file never reports `rules unchanged`. A rewrite that
   does not parse, or whose first rule for `windmill` on its database, over the network or the socket,
   rejects it, is never put in force. Otherwise it holds a
   session of `windmill` open, reloads Postgres, and waits until `windmill` is refused
   `windmill_subscriptions` while a fresh connection of `windmill` still reaches its own database; when
   either does not hold, it puts the previous file back and reloads through the held session. Unchanged
   rules already in force are not reloaded. To write the file it mounts the `pgdata` volume and runs as
   the cluster's OS user; it never starts a Postgres.
2. It creates the role and the database where they are missing, sets the role's password to
   `SUBSCRIPTIONS_DB_PASSWORD`, makes the role the database's owner and revokes the database from
   `PUBLIC`. A changed secret is the role's password from the next deploy on. That session logs no
   statement on the server, since one carries the password.
3. It signs in as the role, checks over the network that `windmill` is refused
   `windmill_subscriptions` and the role both the backend's database and `windmill_ai`, and that
   `windmill` still reaches its own database. The one-shot has no path to the cluster's socket, so the
   socket's rules are the ones step 1 read from Postgres's own parse. `ai-db` checks the pairs its rules
   refuse the same way: `windmill` and `windmill_subscriptions` on `windmill_ai`, and `windmill_ai` on
   the backend's database and `windmill_subscriptions`.

It ends in one line, `PASS subscriptions database: …` with `rules installed` or `rules unchanged`, or
`FAIL subscriptions database: <what failed>` on stderr with exit code 1. Only the subscription service
waits on it, so it never holds up the backend. `deploy-production.sh` reads its outcome once the backend
is verified and prints that line; a FAIL turns the deploy run red, while the backend it deployed stays up
and serving.

The GitHub secret `SUBSCRIPTIONS_DB_PASSWORD` is the role's password, generated as hex so it sits in the
service's `postgres://` URL unescaped:

```sh
openssl rand -hex 32
```

The render refuses to deploy while the secret is missing or holds anything else, naming the variable and
never its value. The first deploy with it prints `PASS … (rules installed)` and each one after it
`PASS … (rules unchanged)`; on the host `docker compose exec -T db psql -U windmill windmill_subscriptions
-c 'select 1'` fails with `pg_hba.conf rejects connection`. Run without the password, as a local compose
may be, the one-shot prints `SKIP subscriptions database: SUBSCRIPTIONS_DB_PASSWORD is not set, so
nothing was provisioned`, exits 0 and touches nothing: no rule, role or database.

- **What the rules hold**: a `pg_hba.conf` rule binds `windmill` although it is the cluster's
  superuser, so no connection as the backend's role reaches the database, from its container or over
  the cluster's own socket. The role `windmill_subscriptions` needs its password on both paths and
  reaches no other database. The rules cannot stop that superuser from reaching the database another
  way when it sets out to: by changing the role's password, by creating a role of its own, granting it
  the database and connecting as it with `dblink` or `postgres_fdw` over the socket, which trusts every
  other role, or by reading the cluster's files or running a program from SQL. Only a backend that
  does not run as a superuser closes that.
- **DB shell**: `docker compose exec db psql -U windmill_subscriptions windmill_subscriptions`, which asks
  for the role's password, `SUBSCRIPTIONS_DB_PASSWORD` in `.env`.
- **Backup**: wherever `windmill_subscriptions` exists, `gym-backup.yml` dumps it as its own role, with the
  password in `.env`, to `backups/subscriptions-<stamp>.dump`, and fails when the dump does not work or
  `pg_restore --list` does not name `windmill_subscriptions`. Where it does not exist, it prints `SKIP
  subscriptions backup: windmill_subscriptions does not exist`.

### Restore the subscription database

Verify the dump's recorded sha256 and its `pg_restore --list` first. A restored ledger takes a new
epoch, every time, so that a reader's cursor from before the restore means nothing after it (spec
§5.2). From `~/windmill`, with deployments paused; the first line stops the service, the only other
client of the database:

```sh
set -eu
RESTORE_DUMP="$PWD/backups/<backup>.dump"
export PGPASSWORD=$(sed -n 's/^SUBSCRIPTIONS_DB_PASSWORD=//p' .env)
docker compose stop subscriptions
docker compose exec -T db dropdb -U windmill windmill_subscriptions
docker compose run --rm -T subscriptions-db
docker compose exec -T -e PGPASSWORD db pg_restore -U windmill_subscriptions -d windmill_subscriptions \
  --single-transaction --exit-on-error --no-owner --no-acl < "$RESTORE_DUMP"
docker compose exec -T -e PGPASSWORD db psql -U windmill_subscriptions -d windmill_subscriptions -XAtq \
  -v ON_ERROR_STOP=1 -c 'update ledger set epoch = gen_random_uuid() returning epoch'
docker compose start subscriptions
```

`subscriptions-db` recreates the database empty, owned by its role and behind its rules; the `update`
prints the new epoch, and the service, started again, logs `ledger open` with it.

### Let the backend in again

Should `pg_hba.conf` ever turn `windmill` away from its own database, `psql` as `windmill` cannot repair
it, over the network or the socket. Write the file the image's `initdb` wrote from a container mounting
the volume, as the cluster's OS user, then have Postgres read it again. From `~/windmill`:

```sh
docker compose run --rm --no-deps -T --entrypoint sh subscriptions-db -ec '
cat > /var/lib/postgresql/data/pg_hba.conf <<HBA
local   all             all                                     trust
host    all             all             127.0.0.1/32            trust
host    all             all             ::1/128                 trust
local   replication     all                                     trust
host    replication     all             127.0.0.1/32            trust
host    replication     all             ::1/128                 trust
host    all             all             all                     scram-sha-256
HBA'
docker compose kill -s HUP db
docker compose exec -T db psql -U windmill windmill -XAtc 'select 1'
```

Until the next deploy puts the subscription rules back, `windmill` reaches `windmill_subscriptions`.

### Run it locally

The production compose runs the service from a local image when `SUBSCRIPTIONS_IMAGE` names one in
place of the published `subscriptions-<sha>`. From the repository root, with Docker running:

```sh
(
  set -eu
  REHEARSAL_ENV=$(mktemp)
  rehearse() {
    docker compose -p subscriptions-rehearsal --env-file "$REHEARSAL_ENV" -f backend/deploy/docker-compose.yml "$@"
  }
  : > backend/deploy/roadmap-engine.env
  trap 'rehearse down -v; rm -f "$REHEARSAL_ENV" backend/deploy/roadmap-engine.env' EXIT
  docker build -t windmill-subscriptions:local services/subscriptions
  printf 'POSTGRES_PASSWORD=%s\nSUBSCRIPTIONS_DB_PASSWORD=%s\nSUBSCRIPTIONS_IMAGE=%s\nSENTRY_ENVIRONMENT=local\nDOMAIN_APP=app.localhost\nDOMAIN_API=api.localhost\nACME_EMAIL=ops@example.invalid\n' \
    "$(openssl rand -hex 16)" "$(openssl rand -hex 32)" windmill-subscriptions:local > "$REHEARSAL_ENV"
  rehearse up -d --wait subscriptions
  rehearse logs subscriptions-db subscriptions
  rehearse exec -T subscriptions curl -s subscriptions-internal:8083/health
  if rehearse exec -T db psql -U windmill windmill_subscriptions -c 'select 1'; then
    echo 'FAIL the backend role reached windmill_subscriptions'
    exit 1
  fi
)
```

`up` starts only `db`, `subscriptions-db` and the service: a fresh volume, the rules installed, the
service migrating the empty ledger and answering `{"status":"ready"}`. The `psql` line is refused
with `pg_hba.conf rejects connection`, and the stack and its volume are removed however the run ends.
`test/deploy/subscriptions_db_test.py`, which Backend CI runs, drives the one-shot without its
password and over rules and live files that would lock the backend out.

## Resum the scope digests

Run `windmill_resum_sync_digests` once after any deploy whose registry drops or renames a lattice
field. A scope's stored digest is the §6.12 sum over its alive rows as `feed` returns them, and
admission only ever moves it by a difference, so such a registry change leaves every stored digest
stale: each client would hit the §7.5 digest-mismatch reset twice and then stop checking. With the
new server and schema live, dispatch **Resum production sync digests** (`sync-digest-resum.yml`), or from
`~/windmill` on the host:

```sh
docker compose run --rm --no-deps -T server windmill_resum_sync_digests
```

It uses `DATABASE_URL` and the server's Sentry settings, lists the alive scopes, and rewrites each
one's digest from its feed in a transaction of its own under that scope's row lock, leaving `seq`,
counters and `open` as they were; dead scopes are skipped. The server may keep serving meanwhile:
a write that lands between two scopes moves the digest it finds by the same difference either way.
It prints one line, `scopes seen N, digests moved M` — `N` alive scopes summed, `M` of them whose
stored digest differed from the sum — and emits a structured `sync.digest.resum` completion. A
second run prints `digests moved 0`; a run that fails midway leaves the scopes it committed right
and is simply run again. Exit 0 means every scope was summed, 2 means `DATABASE_URL` is unset, and
1 means an unexpected failure.

The [restore proof](../test/e2e/README.md) runs both pull-first and push-first reconnects against a
real dump, restore and epoch rotation. It checks durable reload before and after the epoch
transition, independent acknowledged and unsent creates, dependent offline edits/deletes, and a
replayed command whose new `born` must reach its pending delete. Other replicas delete before a
source replays and after a command without a prediction recreates its record. Bootstrap must leave
the client and server in agreement; the wrong-incarnation delete must remain in a durable refusal
notice, and all other fixture work must settle with its intended effect. Two more runs use the
production composition's test clock: two starts that joined the same session must carry their offline
delete through one changed replay target, and applied removals must retain success with and without
an older acknowledgement to replay. The proof advances the clock five hours before deleting the
joined session, and checks successful callbacks, receipt replay and durable reload.

## Count the roadmap's pointers and visibility

The inventory counts how the roadmap's pointers between trees meet one owned subtree per step, and,
under `engine`, every alive roadmap of the sync engine by the visibility it reads as, the house's and
people's apart and roots and subtrees apart, with the pointers alive with no `opens` by the door that
left them: an Undo's restore or a client's put ([SPEC.md](../SPEC.md#subtree-inventory)).

Dispatch **Ops · subtree inventory** (`ops-subtree-inventory.yml`), never during a deploy: a deploy's
migration alters `trees`, would wait behind the inventory's read, and would hold every roadmap read
behind it. Its first step refuses to start while any workflow whose concurrency can take the
`deploy-vps` lock (Deploy to VPS, Web Deploy, the production backup, the digest resum) has a run queued
or running, a pull request's run aside, since it takes no lock and reaches no server. It then runs
`windmill_subtree_inventory` inside the live `server` container, which already holds `DATABASE_URL`;
the tool never writes, and no credential leaves the host. Its one JSON object of counts ([SPEC.md](../SPEC.md#subtree-inventory)) is
private: this repository's logs are public, where few accounts hold pointers the counts are one
person's structure, and the visibility counts are one person's private facts even with no pointers:
where few people hold roadmaps, they say how someone shares theirs. So the runner seals them to
`.github/ops/inventory-recipient.pem` as they arrive, and the job log shows the sealed file's size and
sha256 and the tool's completion line, nothing else. The certificate is public; its private key is the
owner's and is kept out of the repository. On any failure the job keeps no file and fails; against an
image that does not carry the tool, it says so.

The artifact `subtree-inventory-<run id>-<attempt>` keeps `counts.pem` for a day, and this repository's
artifacts are public: download it into a new folder, delete it at once
(`gh api -X DELETE repos/<owner>/<repo>/actions/artifacts/<artifact id>`), check its sha256 against the log's, and
open it with the private key that belongs to the certificate:

```sh
gh run download <run id> -n subtree-inventory-<run id>-<attempt> -D "$(mktemp -d)"
openssl smime -decrypt -inform PEM -inkey <key> -in counts.pem
```

From `~/windmill` on the host, the tool prints the counts in the clear:

```sh
docker compose exec -T server windmill_subtree_inventory
```

Exit 0 means the counts were printed, 2 means `DATABASE_URL` is unset, and 1 means the read failed or
stdout did not take the counts.

## Copy production's roadmaps for a rehearsal

Dispatch **Ops · roadmap copy** (`ops-roadmap-copy.yml`) only with the owner's approval of that copy. It copies what
`windmill_roadmap_adopt`, the tool of roadmap's cutover onto the sync engine, reads, for the cutover's rehearsal against a
copy of production ([§8.1](../../docs/foundation/roadmap-on-the-engine.md)). Those are roadmap's own tables, which
serve nothing in production since the cutover ([below](#roadmaps-cutover-onto-the-sync-engine)): a copy holds the
roadmaps as those tables hold them, not as the engine does. Its first job refuses while any workflow
whose concurrency takes the `deploy-vps` lock has a run queued or running, as the subtree inventory's does, because a run
waiting for the lock is cancelled by the next one to wait; only then does the copy job queue for the lock, so no deploy
runs beside it. It only reads: both of its sessions run with `default_transaction_read_only`.

- `tables.dump.enc`: a custom-format `pg_dump --strict-names` of `trees`, `tree_nodes`, `tree_edges`, `tree_kinds`,
  `node_progress` and `tree_ops`.
- `ids.tsv.enc`: one `copy` of the id of every account that owns a roadmap, a mark or a roadmap scope, of each roadmap
  with a share card or a share video, and the key of every roadmap scope `sync_scopes` holds, a label and an id a line.
  The move reads only that these exist, so no address, name, card or video leaves the host. It is read after the dump: an
  account erased between the two leaves its roadmaps ownerless in the copy.
- `key.pem`: a key made for the run, sealed to `.github/ops/inventory-recipient.pem`. The runner encrypts both files
  with it as they arrive from ssh (`openssl enc -aes-256-cbc -pbkdf2`), so no plaintext reaches its disk or the log.

Beside the step's script and ssh's own notices, the job log shows each file's size and sha256. The artifact
`roadmap-copy-<run id>` keeps the three files for a day, and this repository's artifacts are public: download it into a
new folder and delete it at once (`gh api -X DELETE repos/<owner>/<repo>/actions/artifacts/<artifact id>`). The
digests in the log are the copy's only proof of where it came from, so check all three before opening anything. The log
masks every secret's value wherever it appears, a digest included: mask your digest the same way before comparing it.
Open it outside any checkout, so no plaintext can be committed, with the private key that belongs to the certificate:

```sh
umask 077
plain=$(mktemp -d)
ROADMAP_COPY_KEY=$(openssl smime -decrypt -inform PEM -inkey <key> -in key.pem)
export ROADMAP_COPY_KEY
openssl enc -d -aes-256-cbc -pbkdf2 -pass env:ROADMAP_COPY_KEY -in tables.dump.enc -out "$plain/tables.dump"
openssl enc -d -aes-256-cbc -pbkdf2 -pass env:ROADMAP_COPY_KEY -in ids.tsv.enc -out "$plain/ids.tsv"
unset ROADMAP_COPY_KEY
```

Then delete the downloaded files. The dump is Postgres 16's, so it restores with `pg_restore` 16 or later. It carries
the six tables' rows and none of `trees`' trigger functions: restore it with `--data-only --disable-triggers` into a
throwaway database that `db/schema.sql` built, after emptying those six tables of the demo rows the schema seeds, and
give `users` one row an account id. The copy is private data: it lives only in that database and folder, and both are
deleted when the rehearsal ends.

## Pause the site

While `~/windmill/maintenance/on` exists, Caddy answers every request on both hosts, but an ACME challenge and
`/.well-known/apple-app-site-association`, with `503`, `Retry-After: 600`, `Cache-Control: no-store` and one sentence of
plain text: *Windmill is down for a planned update and will be back shortly.* The association file is still served from
the web directory, since Apple fetches it on its own schedule and a refused fetch shows only as a roadmap's link opening
the browser; the API host holds no such file, and that path reaches `server` there. The Cloudflare gate still answers
first, so a request from outside Cloudflare is refused `403`.
Caddy mounts `~/windmill/maintenance` read-only and looks for the file on each request, so pausing and lifting need no
reload, and a deploy that recreates Caddy finds the pause as it was. `deploy-production.sh` creates the folder and never
the file. `test/deploy/caddyfile_routes_test.py` drives both states.

**Ops · maintenance** (`ops-maintenance.yml`) is the door by hand, from `main`: `pause` writes the file and `lift`
removes it, each proven through the public page (`503` paused, anything else lifted). It refuses while a cutover or its restore has a run queued or running. While paused, every sync engine
backs off from the bare `503`, a foreign one in [engine](../../docs/foundation/engine.md) §9.6's words, which files its
Sentry issue once per outage, and a browser tab keeps what it writes in its own store. The sentence is the whole page:
no designed pause page exists.

## Roadmap's cutover onto the sync engine

**Roadmap cutover** (`roadmap-cutover.yml`) moved production's roadmaps onto the sync engine
([roadmap on the engine](../../docs/foundation/roadmap-on-the-engine.md) §8.1) in
[run 44846026848](https://github.com/neigrok/windmill-monorepo/actions/runs/44846026848), attempt 1, dispatched from
`main` at `c9184bdc1` with the server image `c0b57e16f`. Its host stages live in `deploy/roadmap-cutover.sh`, which a
run ships to `~/windmill` and calls one stage a step. Every stage prints counts and verdicts alone. What a run keeps in
its folder on the host, `roadmap-cutover/<run>-<attempt>` (the move's private record and what Postgres says of a failed
restore), leaves the host only sealed to `.github/ops/inventory-recipient.pem`.

### What the cutover left

- **Its record.** Every stage passed. The move adopted 80 roadmaps, 23 standing and 57 deleted with their ids spent; the
  audit found the 23 the same after the move as before it, and 48 of 48 scope digests summed. The site was paused for
  about 54 s, from **Pause the site** to **Lift the pause**. The run's log keeps each stage's line, read by the table
  below. The dispatch before it, 44834992098, stopped at its web build and reached no host.
- **The host's switch and floor.** `~/windmill/roadmap-engine.env` holds `ROADMAP_ENGINE_ENABLED=1`, and
  `~/windmill/roadmap-engine.floor` names `c0b57e16f28ac38ca23d77cff82bc7be9d44e945`, the commit the cutover ran from.
  Every deploy keeps both and refuses an emptied or missing switch (How the switches persist, below): each
  **Deploy to VPS** run prints `PASS roadmap: the server runs with ROADMAP_ENGINE_ENABLED=1, kept from
  roadmap-engine.env`, each **Web Deploy** run on `main` prints `Roadmap's room: on`, and a deploy of an image that does
  not descend from the floor stops with `Refusing deploy: roadmap is on the sync engine, and the selected image is older
  than the commit its cutover ran from.`
- **Doors that refuse.** **Roadmap cutover**, dispatched again, refuses at its check before anything pauses: given the
  live `image_tag`, because `roadmap is on the sync engine here already`. **Ops · roadmap restore** refuses on the host:
  for `44846026848-1` because `roadmap's floor is written, so the server may have served on the engine and the cutover
  goes forward only`, and for any other run because `this run holds no verified backup`. Production goes forward only:
  a failure is fixed forward through **Deploy to VPS** and **Web Deploy**, which keep roadmap on the engine, and a pause
  left on is lifted by **Ops · maintenance**.
- **The sealed record.** The run sealed its folder into the artifact `roadmap-cutover-record-44846026848-1`, which
  GitHub keeps for a day, until 2026-11-22 01:05 UTC, and holds no copy of after that (Opening a sealed record, below).
  On the host the run's folder holds the backup's path alone.
- **The backup.** `~/windmill/backups/roadmap-cutover-44846026848-1-20261121T010440Z.dump`, 6,248,894 bytes, sha256
  `44196934acb8fb6b16255fe38e2148fa60cfcda9abf3c02ed2ecb654635889e3`: the database as it stood before the move,
  private data the owner removes once the cutover is settled. The run restored nothing, so it left no
  `windmill_cutover_<run>_<attempt>` database.

### The stages

A run's jobs, in order, and what each prints; run 44846026848's log reads by this table:

| Job · step | Host stage | What it does | What it prints |
| --- | --- | --- | --- |
| `web` · Confirm the backup, Build | — | Refuses a run from anything but `main`, another `backup` text or a short `image_tag`; builds the web as Web Deploy does, with `VITE_ROADMAP_REPLICA_ROOM=on`, before anything pauses; keeps it as the run's artifact | the build's own output |
| `guard` | — | Refuses while any workflow naming the `deploy-vps` lock, another cutover and the restore door among them, has a run queued or running | which one is busy |
| `cutover` · Check the host is ready | `check` | Refuses unless `.env` names `image_tag`, the server runs its pinned image carrying the tool, `roadmap-engine.env` is empty, compose reads it, Caddy mounts the pause, the site is not paused and the disk holds three times the database and a GiB more; then starts the pinned image once outside compose, with no setting but a throwaway database of its own schema, its port and `ROADMAP_ENGINE_ENABLED=1`, and refuses unless it answers `GET /v1/socket` and `POST /v1/trees` `410 client-update-required`, keeping a probe that does not answer so its last 200 log lines go to the run's folder | the database's size and the free disk in MB; the probe's two answers; `PASS check`, or the probe's container state |
| Pause the site | `pause` | Writes `maintenance/on`, then waits for the public page and API to answer `503` | `PASS pause`, `PASS site … 503` |
| Stop the server | `stop` | `docker compose stop server`, then waits up to 30 s for no client session on `windmill` | `PASS stop`, or the sessions by application name |
| Back up the database | `backup` | A custom-format `pg_dump` of `windmill` to `backups/roadmap-cutover-<run>-<attempt>-<stamp>.dump`, read back by `pg_restore --list`, with its sha256 | the file, its bytes and sha256 |
| Adopt roadmap's rows and check every digest | `adopt` | `windmill_roadmap_adopt all` in a one-off container of the live image, its private record in the run's folder; `all` ends in its `digests` stage | the count of expected ownerless roadmaps; each stage's line, only in its own shape; `PASS adopt`, `STOP adopt` (exit 3), or that the tool exited before any stage answered |
| Start the server on the sync engine | `start` | Writes `ROADMAP_ENGINE_ENABLED=1` to `roadmap-engine.env`, then the image's commit to `roadmap-engine.floor`, and recreates the server; writes resume here | `PASS start` with hello's schema and minimum, or the server's container state |
| Promote the web whose room reads the replica | — | The web preflight, which also holds a release whose room the running server's is not, then the rsync, the IndexNow proof kept | the preflight's verdict; the count of files |
| Walk the stack | `smoke` | Inside the server's container: hello `200`, `GET /v1/socket` and `POST /v1/trees` `410 client-update-required`, the public demo's progress and activity, its share page and the gallery `200` | one line a check, and after a failed one the server's container state |
| Lift the pause | `lift` | Removes `maintenance/on`, then waits for the public page and API to answer `200` | `PASS lift`, `PASS site … 200` |
| Seal what the run kept on the host | `record` | Removes a tool container still running, then streams the run's folder into an encryption under a run key sealed to the owner; after a failure too, from a failed check on | the two files' sizes and sha256 |
| Keep the sealed record for a day, Forget what the run kept | `forget` | The artifact `roadmap-cutover-record-<run>-<attempt>`; once it is kept, the run's folder is emptied but for the backup's path | `PASS forget` |
| `walk` | — | Web Smoke's read-only walk of the live site | its checks |

A cancel does not cut the cutover job short: it re-evaluates a running job's condition, and the job's `always()` holds
it, so each stage runs on within its own deadline. A failure before the start stage writes the floor puts the site back:
**Restore the backup** (`restore`) restores a verified backup into `windmill_restore`, renames `windmill` to
`windmill_cutover_<run>_<attempt>` and the restored database to `windmill`, applies the schema, starts the server off the
engine and lifts the pause; with no backup taken yet, **Return the site as it was** (`undo`) starts the server and lifts
the pause. **Ops · roadmap restore** (`ops-roadmap-restore.yml`, from `main` with the run's `<run id>-<attempt>` and
`confirm` typed as `restore the backup`) runs a restore that did not finish again where it stopped, beside no other
workflow that reaches the host, and the host refuses it unless the site is paused, the server stopped, no floor written
and the run not yet `restored`. From the moment the start stage writes the floor, a run goes forward only. **A stop** is
a stage whose verdict does not pass: its line names the verdict and counts, and the sealed record names the roadmaps.

### Opening a sealed record

Download the artifact into a new folder outside any checkout and delete it at once, as the copy's: this repository's
artifacts are public, and it is kept for a day.

```sh
umask 077
ROADMAP_CUTOVER_KEY=$(openssl smime -decrypt -inform PEM -inkey <key> -in key.pem)
export ROADMAP_CUTOVER_KEY
openssl enc -d -aes-256-cbc -pbkdf2 -pass env:ROADMAP_CUTOVER_KEY -in record.tar.enc | tar -xf -
unset ROADMAP_CUTOVER_KEY
```

It holds `record/`, the tool's files (`products/roadmap/adoption/README.md`) and its `tool.stderr`, after a restore
`restore.log` and `migrate.log`, and the last 200 lines of a server that did not serve: `probe.log` from a failed check,
`server.log` from a failed start, walk or restore. Its access lines name the accounts it served, which is why they are
sealed and never printed. Where a seal fails, the run's folder keeps the record and the logs on the host until a run of
the restore door seals them.

### How the switches persist

- **The server**: `~/windmill/roadmap-engine.env`, which compose reads into the server alone (`env_file`), holds
  `ROADMAP_ENGINE_ENABLED=1`. Only the cutover writes it; no deploy renders, ships or changes it. `deploy-production.sh`
  creates it empty where it is missing and refuses any other content before anything changes. While
  `roadmap-engine.floor` names a commit, or the database holds any of roadmap's scopes on the engine (a database that is
  down is started, as it stands, to be asked), it refuses the file empty or missing too, so a switch lost on the host
  stops a deploy rather than turning roadmap back to its own sync. After the server starts, it checks the running server
  holds exactly what the file says and, while it is on, that the server answers `GET /v1/socket` `410`; it prints
  `PASS roadmap: …`.
- **The image**: `~/windmill/roadmap-engine.floor` names the commit the cutover ran from. While that file names a
  commit, **Deploy to VPS** refuses, before anything reaches the host, an `image_tag` that does not descend from it, a
  rollback among them: an older image ignores the switch. A deploy that keeps the backend's image
  ([What a deploy replaces](#what-a-deploy-replaces)) runs every check here as one that replaces it: the floor is
  checked against the `image_tag` dispatched, whose backend inputs the kept image was built from, and the kept server's
  switch and `410` are checked after `up` like a new one's.
- **The web**: Web Deploy reads the running server's switch before it builds. A run that can deploy has tested the
  suite with the room `on` alone, so it holds its release there unless the switch reads `on`, and builds
  `VITE_ROADMAP_REPLICA_ROOM` `on`; a pull request's build reaches no host and builds it off, after its suite ran under
  both readings. Its preflight holds any release whose room the running server's is not, the cutover's own among them.

No GitHub variable names the switch, and `deploy.yml` never renders or ships either file. `test/deploy/deploy_production_test.py`
pins all three, and `test/deploy/roadmap_cutover_test.py` the cutover: the order of its stages, the probe of the image,
the restore before writes resume and the forward-only path after, a connection lost mid-move and at the start, a start
cut short between the switch and the floor, the restore door beside a floor or a switch the server holds, a server that
does not serve, whose log reaches the record alone, that only a stage's own line in its own shape reaches the log, and
that what the run kept reaches the artifact only encrypted.

### Run it locally

From `backend/`, with the built tool and server and a local Postgres, the same test drives the cutover job step by step
against a local stack in the VPS's place: Postgres databases named `wm_roadmap_cutover_*` seeded with
`test/platform/infra/roadmap_adopt_fixture.sql`, the server on port 5426, its probe on 5427, and the production Caddyfile
in Caddy's image in front of the server, needing Docker. It moves the fixture through every stage, runs the tool again to
show the second run changes nothing, and stops a move to show the restore returns the database exactly as the backup
holds it:

```sh
WM_CUTOVER_TOOL=build/windmill_roadmap_adopt WM_CUTOVER_SERVER=build/windmill_server \
  DATABASE_URL='postgresql:///postgres?host=/tmp' python3 test/deploy/roadmap_cutover_test.py -v CutoverOnALocalStackTest
```

## Windmill One: the entitlement copy

The server follows the subscription service's feed into `account_entitlements`, its own copy of every
account's entitlement ([subscriptions.md](../../docs/foundation/subscriptions.md) §6.1), once
`SUBSCRIPTIONS_INTERNAL_URL` and `SUBSCRIPTIONS_INTERNAL_TOKEN` are both set. With neither it logs at
start that the follower is off; with one alone it refuses to start, naming the other. The same pages
record the subscription lifecycle events into `events` and forward them to Amplitude
([OBSERVABILITY.md](../OBSERVABILITY.md)); a key in `server_event_keys` is an event recorded, so a page
read again or a rebuild after a restore records none twice. Windmill One and `GET /v1/subscription` read the
copy whether or not the follower runs, so an account the feed has not reached holds Windmill One only through
`WINDMILL_OWNER_EMAILS`.

Each paid production period the feed records funds that account's AI allowance for the period, and a refund
closes it (§6.3), so the follower needs the AI ledger: with both set and `AI_ALLOWANCES_ENABLED` off the
server refuses to start, since a cursor moved past a period never funds it. A paid period left unfunded,
because another account holds it or nothing of it is left beside the grants the account holds, writes a
`subscription.fund` (or, for a reopen, `subscription.refund`) `conflict` line and files a Sentry warning of
that name; the page still applies.

The same pages record the grant each paid production period owes the AI service into `period_grants`
([ai-service.md](../../docs/foundation/ai-service.md) I-7), and the grant sweep brings the service's grants door to
each one until the service takes it: soon after the page, then every minute while it is owed, with a wait that
doubles from one minute to an hour for a grant the service did not answer. The service decides by its own rules. As
the backend does, it funds a renewal the store dated inside the period it renews for the rest of it, and each Fund of
a grant it holds moves the grant's start back to where the period would be funded from today. When the service takes
a Close of one of an account's grants, the sweep owes the account's other grants of running periods again at once,
those answered `funded` and `conflict` alike, so a start the Close frees moves back within a minute. A period funded
there under another account, one with nothing left beside the account's grants or still overlapping one, or a reopen
that would overlap another grant answers `conflict`: the line `subscription.grant.deliver` `conflict` and a Sentry
warning of that name say a paid period is left unfunded in the AI service, and the sweep asks again each day and
whenever the service takes a Close of one of that account's grants. One such warning leaves nobody short: a refund
reversed after the service moved the next period's start back to that refund's instant is a reopen that overlaps the
next period there, while the backend's ledger, which never moves a start, reopens it, and the person's cover is whole
in both. A grant still owed five minutes on is an Issue under `subscription.grant.deliver`, outcome `owed`, tagged
with the step and the door's answer (`401` is a funding secret the two containers do not share). With
`AI_INTERNAL_URL` and `AI_FUNDING_SECRET` unset the server says at start that the grants door is off; that, or the
sweep's lock held by another session, files an Issue `unattempted` with the count of grants owed past five minutes,
then hourly. An erasure keeps the account's rows without it until the service has taken each one's Close.

While both ledgers fund a paid period, the GitHub variable `AI_ONE_PERIOD_USD`, if set, must equal the AI service's
`one` amount in `services/ai/config/tiers.toml`: the checks hold every default in the repository to it
(`test/deploy/ai_infrastructure_test.py`), and the live variable is the one place none of them reads. Where the
grants stand:

```sh
docker compose exec db psql -U windmill windmill -c \
  "SELECT answer, owed_since_ms IS NOT NULL AS owed, count(*) FROM period_grants GROUP BY 1, 2"
```

A backend whose follower read period events before it recorded grants records them by reading the feed again
from zero, every consumer being idempotent: `UPDATE subscription_feed_cursor SET seq = 0`.

Two GitHub variables, both empty by default, decide what the copy is read against. `WINDMILL_SANDBOX_EMAILS`
names the accounts whose sandbox purchases count (the team's testers and the App Review account); every
other sandbox purchase entitles no one (§6.2). `SUBSCRIPTIONS_PURCHASABLE_STORES` names the stores the paid
line is open on (`app_store`, `play_store`), the one switch that lets a surface offer a buy
control (INV-12); empty keeps it closed on every store. The deploy refuses to render a value that names anything but
those two, `paddle` included, before anything reaches the host; a server given one all the same keeps that name closed, serves, and
logs and reports it at start (`subscription.paid_line`).

In production both come from one GitHub secret, `SUBSCRIPTIONS_INTERNAL_TOKEN`: 64 lowercase hex
characters (`openssl rand -hex 32`), which the deploy refuses in any other non-empty form. The deploy
renders it into `.env`, and compose hands it to the server and to the subscription service, whose
internal doors ask for it as a bearer. Compose sets the server's `SUBSCRIPTIONS_INTERNAL_URL`, to
`http://subscriptions-internal:8083`, only while the token is set. With the secret unset or empty both
containers get the variables as empty strings: the server reads an empty `SUBSCRIPTIONS_INTERNAL_URL` and
`SUBSCRIPTIONS_INTERNAL_TOKEN` as unset, so the follower stays off, and every internal door answers 401. The
deploy after the secret is set turns the follower on, and it reads the feed from zero. That deploy starts the
server before it replaces the subscription container, so until it does the follower writes `subscription follow:
the feed is unavailable (401)`; a later deploy that replaces the container leaves the read that meets it gone
to write `(unreachable)` once. The follower reads again 30 s after either, and files a stall Issue only past 60 s
without progress.

The subscription service reads Apple's App Store Server API with the in-app purchase key an App Store Connect
admin mints: the repository variables `SUBSCRIPTIONS_APP_STORE_API_ISSUER_ID` and
`SUBSCRIPTIONS_APP_STORE_API_KEY_ID`, and the secret `SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY` (the `.p8` PEM). The
deploy renders the PEM onto one `.env` line with its line breaks removed, which the service reads. With any of the
three empty, a claim and a refresh answer 503 `store_api_unavailable` (the device sees `subscriptions_unavailable`)
and the hints owed to Apple wait; the service still starts (`services/subscriptions/ARCHITECTURE.md`).

**A page the backend cannot apply stops the copy for every account, by design.** A page applies whole
or not at all, and the follower skips no entry, since a skipped entry would leave someone's paid state
wrong. A page with an entry the contract does not describe, one that does not continue the cursor, or
one the service refuses is read again every 30 s and never applied. Every row stays as the last page
left it: access still lapses on time, since each row holds the instant it ends (INV-3), but no
renewal, refund or purchase reaches the copy. The way out is a fix on the service's side; nothing on
the backend's side moves the cursor past such a page. Only what decides access stops it: the shape of a
page and an entry's `environment`. A word the contract does not name yet, an event type, a store or an
offer, does not: the entry still reaches the copy, later consumers skip an event they do not know, and
the follower writes `subscription follow: the feed names a word the backend does not know (type=…)`
and files one `subscription.follow.unknown_word` Issue per word per process. Teach the backend the word.

To see the cause, read the server's log, which Sentry Logs also holds: each attempt writes
`subscription follow: the feed is unavailable (<answer>)`, and once the cursor has not moved for 60 s
the follower writes `subscription follow: the cursor has stalled (cause=…)` and files a
`subscription.follow.stalled` Issue, at most once per 5 minutes. The Issue carries no detail, so the
line is where the cause is. The answer is a bounded word: `malformed` (an entry the contract does not
describe), `out-of-order`, `epoch-changed` or `behind` (pages that do not chain), `timeout`,
`unreachable`, `network`, `tls` or `bad-reply` (the transport), or an HTTP status such as `401` (a
token the service does not take). Where the copy stands:

```sh
docker compose exec db psql -U windmill windmill -c "SELECT epoch, seq FROM subscription_feed_cursor"
```

## Frontend

The frontend is the `web/` half of this monorepo — a static Vite SPA, no container, no registry.
`.github/workflows/web.yml` tests, builds, and rsyncs `dist/` into `~/windmill/web/` on a push to
`main`; Caddy serves it at `DOMAIN_APP`, path-routes `/v1/stores/*` to `subscriptions` and the rest of
`/v1`, `/mcp` and `/oauth` to `server`. One origin, so the build bakes in no API host.

The build writes `.well-known/apple-app-site-association`, the file iOS reads before it opens a roadmap's link in the
iPhone app ([Roadmap on iOS](../../docs/foundation/roadmap-ios.md) §4), from the secret `APPLE_TEAM_ID`, and the workflow
holds a release that carries none before it reaches the host. Caddy serves the file as `application/json` with no
redirect, through a pause too ([above](#pause-the-site)), and Web Smoke holds the live answer to what the build writes.

`server` mounts that directory read-only as `WINDMILL_WEB_ROOT` to splice unfurl meta into the
`/t/:id` share pages, and `embedder` mounts `web/models` for its weights. **On a fresh host, run the
web deploy first** — the backend comes up either way, but the embedder's mount is empty and
`/health` reports the missing path.

## Notes

- The image carries every service binary; `command:` in compose selects one. Only `windmill_server`
  is run — one process serves REST, `/v1/sync` and MCP; roadmap's collab socket answers `410` there, roadmap
  being on the sync engine (Roadmap's cutover onto the sync engine, above).
- `windmill_server` has no health route, so its container health check only confirms the port answers
  HTTP.

## Anonymous Coach access

`AI_INSTALLATIONS_ENABLED=true` enables server-issued installation credentials for Gym Coach
onboarding. It requires `AI_ALLOWANCES_ENABLED=true` and the GitHub secret
`AI_INSTALLATION_IP_HMAC_KEY` containing at least 32 random bytes. The deployment renderer refuses
an enabled installation mode without those prerequisites. Configure the optional
`AI_INSTALLATION_ISSUES_PER_DAY` and `AI_INSTALLATION_GENERATIONS_PER_HOUR` variables to override
10 new installation credentials per UTC day and 30 new generations per UTC hour per network.

Setting `AI_INSTALLATIONS_ENABLED=false` stops new credentials and anonymous generation. Keep
`AI_ALLOWANCES_ENABLED=true` to retain existing credential authentication, allowance reads, account
binding and saved preview recovery; these operations do not require the network secret. Signed-in
Coach can therefore finish binding a retained installation after anonymous access is turned off.

Production Compose fixes `AI_INSTALLATION_PROXY_MODE=cloudflare`. Keep the server port private,
keep the Cloudflare gate first on both Caddy hosts and maintain the Cloudflare firewall allowlist.
The backend requires one canonical `CF-Connecting-IP`; it does not trust X-Forwarded-For or fall
back to an unlimited bucket. IPv6 network budgets aggregate /64 prefixes. Local direct mode uses
the socket peer and rejects forwarded identity headers.

The deploy receipt verifies the running process's installation flag and proxy mode alongside
its image, allowance flag, output cap and schema readiness. Enabled mode also checks that a
network key is present in the running process, without printing or comparing its secret value.
Key rotation changes active network buckets; installation credentials and lifetime balances do
not change. Keep the key stable during ordinary deployment. Resetting or losing an installation
credential is not physical-device attestation and cannot be identified reliably.
