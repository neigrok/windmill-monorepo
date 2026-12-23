# Deploying windmill-backend

Backend CI publishes the server, embedder, subscription, AI, analytics and roadmap service images. The deploy
workflow runs the stack on one VPS under `docker compose`. That second workflow runs itself, and refuses to run on
anything but a SUCCESSFUL `push`-triggered Backend CI/CD on `main` — a red `ctest`, a branch, or a
pull request all stop at the image. It deploys the sha that passed, never `:latest`, so two pushes in
a row cannot ship each other's binary. A manual dispatch runs from `main` and requires a full image
commit SHA. The server, migration, subscription, AI, analytics and roadmap services are pinned to the inspected Docker
content IDs before promotion, the analytics service only while it is deployed ([below](#the-analytics-service)), and
the roadmap service likewise ([below](#the-roadmap-service)). The
backend and each service get a new image only from a commit that changes what it is built from; a commit that changes
only a service replaces that service's container alone ([What a deploy replaces](#what-a-deploy-replaces)).
Every candidate carries `sync-compatibility.json`, generated from the same composed registries as its
binary. A missing manifest or unreadable live hello stops deployment before migration, environment
promotion or container replacement. Any change to the minimum accepted schema needs the manual
acknowledgement described below; ordinary backend batches cannot make that cutoff.

Deploys, Web Deploy's `build-and-deploy` job, the production backup and the digest resum
run one at a time under the `deploy-vps` lock. A pull request's runs never take it, and
neither does a `build-and-deploy` job whose type check or suite did not pass. GitHub keeps one waiting run or job per
lock and cancels it when another arrives, in both directions: a `build-and-deploy` job arriving to wait cancels a
waiting backend deploy or backup, as one of those arriving cancels a waiting `build-and-deploy`. A newer backend deploy
replaces an older one safely.

Web Deploy's runs that can reach the VPS go one at a time under a lock of their own, `deploy-vps-web`, in the order they
began to wait, which for pushes that are not simultaneous is the order they were pushed. A waiting run is replaced by
the next to wait, and a later push carries its commits. Its `build-and-deploy` job stops before it builds where the
running server's roadmap switch is anything but `on`, as the room reads the device's copy. Only that job takes `deploy-vps`, once the type check and the suite have passed, and keeps it from
reading the host's switch to the rsync.

A Web Deploy run on `main` ends `cancelled` in three ways. One replaced while it waited in `deploy-vps-web` ran no
jobs, and the later push carries its commits: nothing to do. One with a `test` leg that hit its time limit skipped
`build-and-deploy`, and one whose `build-and-deploy` was cancelled while it waited for `deploy-vps` built nothing: for
either, on the run of the last merge that touched the web, re-run its failed jobs. Never re-run an older run once a
newer one has deployed: nothing holds a re-run behind a newer release, and its build would land over the newer one.

```
 push to main ─▶ build (the builder image, compiled once)
                   └▶ test (ctest in that image), postgres and e2e (against it)
                        └▶ build-and-push (server, embedder, subscriptions, AI, analytics and roadmap images ─▶ ghcr.io)
                             └▶ deploy.yml, automatically, on that run's success

 (or by hand) run deploy.yml ─▶ render ~/windmill/.env ─▶ ship compose + Caddyfile ─▶ prune + pull + up + migrate

 VPS
 ┌──────────────────── docker compose (private network) ────────────────────┐
 │  caddy :80/:443  ─▶  server :8080   (HTTP + WebSocket + MCP at /mcp)      │
 │       │          ─▶  subscriptions :8082 (/v1/stores/* only)              │
 │       │          ─▶  ai :8084 (/v1/calls/* and /v1/allowance)               │
 │       │          ─▶  /srv/windmill-web (the rsynced SPA, file_server)     │
 │       │              subscriptions :8083 (internal-doors only)           │
 │       │              ai :8085 (internal; this network only)               │
 │       │              analytics (no listener; its own database alone)      │
 │       │  (off)   ─▶  roadmap :8086 (roadmap's paths, once switched on)    │
 │       │              roadmap :8087, server :8081 (internal-doors only)    │
 │       │              embedder :8081  (journal echo vectors; model mount)  │
 │       │              migrate (one-shot: applies db/schema.sql)            │
 │       │              subscriptions-db, ai-db, analytics-db, roadmap-db   │
 │       │              (one-shots, one database each)                       │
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
| The analytics service's image and its own checks | `/services/analytics/Dockerfile`, `/.github/workflows/analytics.yml` |
| The roadmap service's image and its own checks | `/services/roadmap/Dockerfile`, `/.github/workflows/roadmap.yml` |
| Deploy to the VPS (automatic on a green Backend CI/CD; renders `~/windmill/.env`) | `/.github/workflows/deploy.yml` |
| VPS runtime topology | `deploy/docker-compose.yml` |
| Promote the candidate files, prove Caddy loaded them, verify the ledger databases and start their services (runs on the VPS) | `deploy/deploy-production.sh` |
| Disk report, and by choice a clean of unused images, build cache and the journal beyond 200 MB (by hand) | `/.github/workflows/ops-disk.yml` |
| Count the roadmaps by owner and visibility and the pointers alive with no `opens` (by hand, never during a deploy; reads only) | `/.github/workflows/ops-subtree-inventory.yml` |
| Count what gym and journal hold, for their move to services of their own (by hand, from `main`, never during a deploy; reads only, sealed) | `/.github/workflows/ops-gym-journal-census.yml`, `/.github/ops/gym-journal-census.sql` |
| Count what journal pages emptied before 23 December 2026 left behind, or erase it (by hand, from `main`; an erase only over a verified backup of the last two hours; sealed) | `/.github/workflows/ops-journal-emptied-pages.yml`, `/.github/ops/journal-emptied-pages.sql` |
| Read the AI service's operator door: a principal, the calls that carry a callId, one call, the calls since an instant, or the shared budgets (by hand; reads only, sealed) | `/.github/workflows/ops-ai-ledger.yml` |
| Copy roadmap's data from the C++ database into the roadmap service's, or rehearse it, or start the roadmap service a copy left stopped (by hand, from `main`, never beside a deploy; sealed) | `/.github/workflows/ops-roadmap-copy.yml`, `/services/roadmap/tools/copy/host/` |
| Pause the site or lift the pause (by hand) | `/.github/workflows/ops-maintenance.yml` |
| Generate image metadata, guard the cutoff and verify sync admission | `deploy/sync_compatibility.py` |
| What each unit's images are built from, and its fingerprint at a commit, which the deploy renders | `deploy/image_inputs.py` |
| TLS + reverse proxy, and the test that drives it against stand-ins for all public upstreams | `deploy/Caddyfile`, `test/deploy/caddyfile_routes_test.py` |
| The subscription service's database, its role and its `pg_hba.conf` rules (the `subscriptions-db` one-shot; shipped as `subscriptions-db.next` and promoted with the compose file), and `provision.sh`, the script every ledger one-shot runs | `deploy/subscriptions-db/` |
| The AI ledger's `pg_hba.conf` rules, provisioned by the `ai-db` one-shot after subscription provisioning; shipped as `ai-db.next` and promoted with the compose file | `deploy/ai-db/` |
| The analytics database's `pg_hba.conf` rules, and the rules and SQL of its reader of the backend's database (`reader.pg_hba.conf`, `reader.sql`), provisioned by the `analytics-db` one-shot after AI provisioning; shipped as `analytics-db.next` and promoted with the compose file | `deploy/analytics-db/` |
| The roadmap database's `pg_hba.conf` rules, provisioned by the `roadmap-db` one-shot after AI provisioning; shipped as `roadmap-db.next` and promoted with the compose file | `deploy/roadmap-db/` |
| Whether a rendered `.env` deploys the roadmap service, and what is wrong with its settings where they are not whole | `deploy/roadmap_settings.py` |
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

The deploy job creates `~/windmill/` and everything under it. Its SSH and scp connections send a keepalive every
30 s and give up after six go unanswered, and the job is stopped after 45 minutes. A run ended either way may stop
`deploy-production.sh` mid-step on the host, with a container replaced only in part: read `docker compose ps -a`
there before dispatching again.

## GitHub configuration

**Secrets** — Settings → Secrets and variables → Actions → Secrets:

| Secret | Value |
| --- | --- |
| `SSH_HOST` | VPS IP or hostname |
| `SSH_USER` | deploy user (must be in the `docker` group) |
| `SSH_KEY` | CI deploy **private** key (whole PEM) |
| `POSTGRES_PASSWORD` | Postgres password |
| `AI_DB_PASSWORD` | AI database role password, 64 lowercase hex characters |
| `AI_PASS_PRIVATE_SEED` | Optional backend-only Ed25519 32-byte private seed as unpadded base64url; empty leaves its pass door unmounted and journal echoes dark, since the backend signs its own background passes to the AI service with it (`AI_SERVICE_URL` is `http://ai:8084` in the compose file) |
| `AI_CARRY_KEY` | 32 random bytes encoded as unpadded base64url |
| `AI_FUNDING_SECRET`, `AI_OPERATOR_SECRET` | Distinct 32–256 character bearer secrets; ASCII letters, digits, `_`, `-`. The funding secret also reaches the server, whose grant sweep funds each paid period's grant on the AI service's internal listener ([The AI service](#the-ai-service)) |
| `SUBSCRIPTIONS_DB_PASSWORD` | The subscription database role's password, 64 lowercase hex characters ([below](#the-subscription-database)) |
| `ANALYTICS_DB_PASSWORD` | Optional: the analytics database role's password, 64 lowercase hex characters; empty leaves the analytics service undeployed ([below](#the-analytics-service)) |
| `ANALYTICS_READER_DB_PASSWORD` | Optional: the password of `windmill_analytics_reader`, the analytics service's reader of the backend's database, 64 lowercase hex characters; empty provisions no reader ([below](#the-reader-of-the-backends-database)) |
| `ANALYTICS_TIME_ZONE` | Optional: the owner's time zone as Postgres names it (`Europe/Berlin`, no abbreviation such as `CET`), in which the reader's functions count days and the analytics service makes its daily report at 09:00; empty provisions no reader and makes no report ([below](#the-reader-of-the-backends-database)) |
| `ANALYTICS_TELEGRAM_TOKEN`, `ANALYTICS_TELEGRAM_CHAT_ID`, `ANALYTICS_TELEGRAM_OWNER_ID` | Optional, all three or none: the analytics service's bot token, the chat its alerts go to and the owner's Telegram user id; none leaves it sending nothing, and a set with one unset or malformed renders all three empty with a warning ([below](#the-analytics-service); [how to find each](../../services/analytics/RUNBOOK.md#connect-it-to-telegram)) |
| `ROADMAP_DB_PASSWORD`, `ROADMAP_PLATFORM_SECRET`, `ROADMAP_INTERNAL_SECRET` | Optional, all three or none, each 64 lowercase hex characters and a value of its own: the roadmap database role's password, the bearer of the server's internal doors and the bearer of the service's own. None leaves the roadmap service undeployed; any other set refuses the deploy ([below](#the-roadmap-service)) |
| `APPLE_TEAM_ID` | The ten-character Apple team identifier, which the web build writes into the iPhone app's association file ([below](#frontend)) |
| `ACME_EMAIL` | Let's Encrypt contact address |

**Variables** — same page → Variables:

| Variable | Value |
| --- | --- |
| `SSH_PORT` | SSH port, e.g. `22`. No secret: GitHub masks a secret's value wherever it appears in a run's public log, so a secret this short hides every count equal to it, and the counts beside it give it away |
| `DOMAIN_APP` | the single origin (SPA + path-routed backend), e.g. `example.com` |
| `DOMAIN_API` | alias for the API host, e.g. `api.example.com` |
| `RESEND_FROM` | verified sender address |
| `AI_PASS_KID`, `AI_PASS_MIN_VERSIONS` | Optional backend issuer key ID and JSON profile minimum versions; required when its seed is set. Compose fixes its environment to production. The pass door signs for the uses the object lists and answers any other `invalid_request`: production lists `gym.coach`, `journal.talk` and `roadmap.coach`, each at 1. The render does not check the object, and a server given one it cannot read does not start: read the variable before changing it and keep every key |
| `AI_PASS_KEYS` | JSON object mapping key IDs to 32-byte public keys encoded as unpadded base64url; `{}` keeps public AI admission dark |
| `WINDMILL_MCP_ALLOWED_ORIGINS` | comma-separated Origins, or empty for all |
| `ROADMAP_ROUTES` | Optional: `on` sends roadmap's paths to the roadmap service; `off`, or unset, sends it nothing. It stays off until the cut-over ([below](#the-roadmap-service)) |

Those two tables are the minimum that makes the deploy run, not the whole set. Every other key —
vendor credentials, admin bearers, the reminder and nudge arming pairs — is read by `deploy.yml`'s
`env:` block and written by its hand-maintained key list. **That file is the authority**: a name in
`env:` but missing from the list is never written and is unsettable from GitHub. Add a key in both
places, and describe it in `deploy/.env.example`.

A key that holds an address or names accounts — `ACME_EMAIL`, `WINDMILL_OWNER_EMAILS`, `REMINDERS_ALLOWLIST`,
`JOURNAL_NUDGE_ALLOWLIST` — is a secret. The repository is public, so its run logs are, and a
step's log prints every variable it reads in clear text. `test/deploy/deploy_production_test.py` fails a workflow that
reads such a key from `vars`.

### Apple's keys

The repository holds three Apple private keys, each a `.p8` file Apple names `AuthKey_<key id>.p8`. The file names
look alike, but each key does one job and Apple refuses it for the others. Apple offers each file for download once;
a lost file means a new key and its secrets set again.

| Key | Made in | Repository settings | Read by |
| --- | --- | --- | --- |
| App Store Connect API key | App Store Connect → Users and Access → Integrations → App Store Connect API | secrets `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8_BASE64` (the file, base64) | `ios-release.yml` (signing and the TestFlight upload) and `ios-beta-status.yml` |
| In-App Purchase key | App Store Connect → Users and Access → Integrations → In-App Purchase | variables `SUBSCRIPTIONS_APP_STORE_API_ISSUER_ID`, `SUBSCRIPTIONS_APP_STORE_API_KEY_ID`; secret `SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY` (the PEM) | the subscription service, through `deploy.yml` ([below](#windmill-one-the-entitlement-copy)) |
| Sign in with Apple key | developer.apple.com → Certificates, Identifiers & Profiles → Keys, with Sign in with Apple on and the app `works.windmill.app` as its primary App ID | secrets `APPLE_KEY_ID`, `APPLE_PRIVATE_KEY` (the PEM) | the server, through `deploy.yml`, with `APPLE_TEAM_ID` and the secret `APPLE_TOKEN_SEAL_KEY` (32 random bytes as unpadded base64url, sealing the refresh tokens kept). The server redeems an authorization code for Apple's refresh token and revokes it when its door goes ([AUTH.md](../AUTH.md), "Apple's tokens"). Keep the seal stable: a new one leaves every revoke still owed unsealable |

Beside them, without a key:
- the secret `APPLE_TEAM_ID`, which the web build writes into the association file, `ios-release.yml` signs with and
  the server names as the Sign in with Apple key's team;
- the variables `APPLE_NATIVE_ENABLED` and `APPLE_CLIENT_ID`, the server's native identity-token exchange, which needs
  no key;
- `IOS_APPLE_SIGN_IN_ENABLED`, which builds the iPhone app with Sign in with Apple.

`GITHUB_TOKEN` publishes the images to GHCR. The VPS pulls them anonymously, so the GHCR package
must be public.

## Day-to-day

- **Deploy**: automatic on every green Backend CI/CD run on `main`; Actions → Deploy to VPS → Run
  workflow is the by-hand path. It rewrites `~/windmill/.env` wholesale from GitHub secrets +
  variables — only `POSTGRES_PASSWORD` is preserved from the host, beside the commit and image pins of
  each unit it keeps ([What a deploy replaces](#what-a-deploy-replaces)) — and refuses before touching the
  box if `DOMAIN_APP`, `DOMAIN_API`, `ACME_EMAIL`, `POSTGRES_PASSWORD`, `SUBSCRIPTIONS_DB_PASSWORD` or
  `RESEND_FROM`, `AI_DB_PASSWORD`, `AI_CARRY_KEY`, `AI_FUNDING_SECRET` or `AI_OPERATOR_SECRET` is unset, or where the
  roadmap service's settings are not whole ([below](#the-roadmap-service)).
  `CF_IPS` is configured nowhere: the job fetches Cloudflare's live edge list, falls back to the
  committed default in `deploy/docker-compose.yml`, and refuses on the same guard if both come back
  empty — an empty allow-list would make Caddy 403 the whole site.
  Success also requires the running server's image reference and content ID to match the pinned
  image, a hello advertising that image's exact schema/minimum, and PID 1's
  `AI_INSTALLATIONS_ENABLED` and `AI_INSTALLATION_PROXY_MODE` to match resolved Compose configuration. Readiness is retried up to 30 times;
  each probe has a timeout. The excluded boundary schema and every previously supported schema
  removed by the cutoff must return `426 upgrade-required` at hello, push, pull and WebSocket
  upgrade. The runtime receipt names the checks that passed. Last, the `subscriptions-db` one-shot must
  pass ([below](#the-subscription-database)) and the subscription service must turn healthy on its pinned
  image ([below](#the-subscription-service)). Then, whether or not that service turned healthy, AI provisioning
  and its service must pass ([below](#the-ai-service)), and then, while `ANALYTICS_DB_PASSWORD` is set, analytics
  provisioning and its service ([below](#the-analytics-service)), and last, while its three secrets are set, roadmap
  provisioning and its service ([below](#the-roadmap-service)); a failure of any turns the run red once each has had
  its turn, ending on `FAIL deploy: … did not pass`. Credentials and failed command output are never
  dumped. This proves configuration reached PID 1 and the selected
  image serves HTTP; output-cap enforcement requires a binary that supports that setting.
- **Logs**: `cd ~/windmill && docker compose logs -f server` (or `caddy`, `db`, `embedder`, `subscriptions`, `ai`,
  `analytics`, `roadmap`).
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
  `0005_threshold_limits.sql` (`ai · a closed period keeps the limit it last admitted under, and a crossing
  fires once for each limit`) refuses a ledger that has applied it:
  rolled back to, it exits at start and restarts in a loop, and `/v1/calls/*` answers 502; dispatch
  with that commit or a newer one ([services/ai/RUNBOOK.md](../../services/ai/RUNBOOK.md)). Only the images go back: the run renders `.env` and ships `docker-compose.yml`, the Caddyfile and
  `deploy-production.sh` from the branch it is dispatched on (`main` only), and `migrate` applies the
  selected image's own `db/schema.sql`.
  A lower minimum is a compatibility change too and requires exact manual acknowledgement. That
  acknowledgement does not make old binaries safe for data written under newer rules.
- **Rollback floor**: the oldest image that is safe to run is `35d3d8c70` (`backend · the AI ledger and its
  provider clients are gone`), the first commit whose server neither requires `AI_ALLOWANCES_ENABLED`, which the
  run no longer renders, nor reads bindings from `ai_budget_device_accounts`, which the schema renamed
  `ai_installation_accounts`: an older image refuses to start on the rendered `.env`, and would read every
  installation as unbound. `IMAGE_FLOOR` in `deploy.yml` names it, and the run refuses an `image_tag` that does
  not descend from it before anything reaches the host. It descends from `c0b57e16f`, the first commit whose server
  serves roadmap on the sync engine, which `roadmap-engine.floor` on the host names and the deploy checks too, since
  an older image ignores roadmap's switch ([below](#roadmaps-switch-onto-the-sync-engine)). That one descends from
  the two floors before it: the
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
  database backup. Actions → Ops · backup retention → `list` names the dumps older than 30 days, and
  `delete` removes them; the newest dump of each database that still has its recorded sha256 always
  stays. `delete` passes over a file no backup job names, such as an old cutover's dump, and prints it as
  `left`: a person judges it, and `delete-left` with a dump's name removes that dump.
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
one-shot runs after `subscriptions-db`, giving the shared HBA file one writer at a time, and runs the
same script with `AI_DB_PASSWORD` and the rules in `deploy/ai-db/pg_hba.conf`, through the same steps
([The subscription database](#the-subscription-database)): the ledgers' blocks lead the file, `windmill_ai`
first, so a deploy that changes neither set of rules prints `rules unchanged` for both. Its rules admit
only that role to its ledger, reject every other role (including the backend's superuser), and deny its
role access to all other databases. Both TCP and local socket paths use these rules. It ends in
`PASS windmill_ai database: …` or `FAIL windmill_ai database: <what failed>`. The AI process migrates
its ledger on startup.

A deployment validates the AI credentials and, before promoting any files, pins `ai-<sha>` to its
immutable image ID, or keeps the pinned image when nothing it is built from changed. When that tag is
absent, an existing pinned AI image may be retained; a fresh host is refused. AI provisioning and
startup happen after backend verification, so an AI startup failure makes deployment red while the
backend continues serving. They wait on `subscriptions-db`'s outcome, never on the subscription service's health: a
subscription service that fails its check still lets a changed AI service start. A running container on another
image is replaced after `NOTE AI service: its running container runs another image, so compose replaces it, waiting
up to 720 s for it to drain`. A running AI container that compose leaves in place prints `PASS AI service: its
running container kept, not recreated, healthy on its pinned image`; one it starts prints `PASS AI service: healthy
on its pinned image`. The process has a read-only root, a small memory-backed `/tmp`, no host ports, no Linux
capabilities, no privilege escalation and core dumps disabled. Its image contains the release identity used by Sentry.

Docker allows AI 720 seconds to stop, beyond its 660-second drain and 600-second text-call deadline.
The infrastructure check asserts this ordering. The container may hold 1280 MiB; how that was measured, and what
happens when the service reaches it, is in [the AI runbook](../../services/ai/RUNBOOK.md#memory-limit). The deploy waits for graceful replacement and then
for ledger-backed health. `/health` is readiness of the process and ledger; it does not contact a
provider. The optional `AI_ANTHROPIC_KEY` reaches only this container. `AI_OPENAI_KEY` is rendered from the
repository secret `OPENAI_API_KEY`; the backend holds no provider key. The optional repository secret
`AI_READER_SECRET` opens the internal listener's budgets door and nothing else
([ai-service.md](../../docs/foundation/ai-service.md) §6.5) and reaches this container and the analytics service, which
reads that door with it ([The analytics service](#the-analytics-service)); empty, it opens nothing. The render refuses one that is
not 32–256 letters, digits, `_` or `-`, or that repeats the carry key or another internal secret.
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

## The analytics service

The analytics service ([services/analytics/RUNBOOK.md](../../services/analytics/RUNBOOK.md)) migrates its own database,
holds its lock, checks in to the Sentry Cron Monitor `analytics-cycle` while it holds it, and keeps what it reads: while
`AI_READER_SECRET` is set, the AI service's budgets door each minute, and while `ANALYTICS_READER_DB_PASSWORD` and
`ANALYTICS_TIME_ZONE` are set, the backend's database every 15 minutes through [its
reader](#the-reader-of-the-backends-database). While its three Telegram secrets are set it sends the alerts its rules
open to the owner's Telegram chat, which it tells once for each token that it writes to it. While `ANALYTICS_TIME_ZONE`
is set it also makes a daily report each morning at 09:00 in that zone and sends it to the same chat; empty, it makes
none. A deploy runs it only while the GitHub secret `ANALYTICS_DB_PASSWORD` is set, 64 lowercase hex characters from
`openssl rand -hex 32`.

While the secret is empty the deploy pins no analytics image, runs neither `analytics-db` nor `analytics`, and prints
one line where it would start them: `NOTE analytics service: ANALYTICS_DB_PASSWORD is not set, so its database is not
provisioned and the service is not started`. Every other unit deploys as it does with the secret set. A container that
an earlier deploy started keeps running as it is, on the password it was given, until it is stopped by hand
(`docker compose stop analytics`).

A deploy also leaves the service out when the secret holds anything else, or when it cannot pin an analytics image. It
pins nothing for it, runs neither `analytics-db` nor `analytics`, keeps every `ANALYTICS_` line of the live `.env` as
it is, and prints one line where it would start them: `FAIL analytics service: <why>, so its database is not
provisioned and the service is not started; the backend is deployed and serving`. `<why>` is `ANALYTICS_DB_PASSWORD is
not 64 lowercase hex characters`, which the render passes on as the word `malformed` instead of the secret's value;
`no analytics service image could be pulled for this commit, and none runs here to keep`; or `candidate analytics image
has no immutable content ID`. Every other unit deploys and is verified as it is with the service started, and the run
then ends red with `FAIL deploy: the analytics service did not pass; the backend is deployed and serving`.

With the secret set, the deploy pins `analytics-<sha>` before promotion as it pins the AI service, by the same rules
([What a deploy replaces](#what-a-deploy-replaces)). A commit with no `analytics-<sha>`, as one from before Backend CI
published it, keeps the image the live deployment pins while that is on the host; where none is, the service is left
out of the deploy as above. Once the AI service has had its turn, and only when `ai-db` exited 0, it runs
`analytics-db`, which provisions `windmill_analytics` and its role of the same name with `provision.sh` and the rules
in `deploy/analytics-db/pg_hba.conf`, through the steps [The subscription database](#the-subscription-database) lists:
the backend's role and every other ledger's role are refused the database, and its role every other database, over the
network and the socket. Its block stands between `windmill_ai`'s and `windmill_subscriptions`'. The one-shot ends in
`PASS windmill_analytics database: …` or `FAIL windmill_analytics database: <what failed>`, and then provisions the
reader of the backend's database while its two secrets are set ([below](#the-reader-of-the-backends-database)). Once
it has run, a `provision.sh` whose ledger list lacks `windmill_analytics` fails `subscriptions-db` and `ai-db` on that
block, so a revert keeps `windmill_analytics` in the list, or first removes the block, `# BEGIN windmill_analytics` to
`# END windmill_analytics`, from `pg_hba.conf` by hand. Then the deploy starts `analytics` and waits up to 60 s for it
to turn healthy on its pinned image: `PASS analytics service: healthy on its pinned image`, or `… its running container
kept, not recreated, …` when compose left it in place. A running container on another image is replaced after `NOTE
analytics service: its running container runs another image, so compose replaces it, waiting up to 10 s for it to
stop`; on SIGTERM the service ends within 5 s, whatever it was doing, and its lock goes with its session. When `ai-db`
did not exit 0, the run prints `FAIL analytics database provisioning waits on the AI database's, which did not
succeed`. Any analytics failure turns the run red, while the backend and the other services stay deployed.

The container runs on the compose network `default` alone, which reaches `db` and the AI service's internal listener
`ai:8085`, never on `internal-doors`, with no host port and no listener of any kind. It has a read-only root, a 1 MiB
memory-backed `/tmp` where it keeps its health file, no Linux capabilities, no privilege escalation, core dumps disabled
and a memory limit set from a measurement ([its runbook](../../services/analytics/RUNBOOK.md#memory-limit)). Its
environment is its database URL, built from `ANALYTICS_DB_PASSWORD`; `AI_READER_SECRET`, and `AI_INTERNAL_URL` set to
`http://ai:8085` only with it, so the service holds both or neither and, with neither, reads no AI source;
`ANALYTICS_READER_DATABASE_URL`, built from `ANALYTICS_READER_DB_PASSWORD` as
`postgresql://windmill_analytics_reader:…@db:5432/windmill` and empty without it, and `ANALYTICS_TIME_ZONE`, so that
with either empty, or the zone `malformed`, it reads no backend, and with the zone empty or `malformed` it makes no
daily report; `ANALYTICS_TELEGRAM_TOKEN`,
`ANALYTICS_TELEGRAM_CHAT_ID` and `ANALYTICS_TELEGRAM_OWNER_ID` as the render wrote them, never
`ANALYTICS_TELEGRAM_API_URL`, so it calls Telegram itself; and `SENTRY_DSN` and `SENTRY_ENVIRONMENT`. The render checks
the Telegram three before it writes them, in the forms [the service's
runbook](../../services/analytics/RUNBOOK.md#connect-it-to-telegram) states, each one the service takes: once any is
set, a set with one unset or malformed is written as all three empty, and the step warns `::warning::The analytics
service sends nothing to Telegram: unset or malformed: <names>`, naming each value at fault and never a value; the
deploy goes on and the service sends nothing. Its image carries its own release. Compose recreates the container when
any of these changes, so a deploy that writes a new `AI_READER_SECRET`, reader password, time zone or Telegram value
restarts it on the new value; none of them is built into the image, so none counts toward `ANALYTICS_INPUTS`. A deploy
that leaves the analytics service out leaves its container on the values it started with: a rotated `AI_READER_SECRET`
the AI service then refuses, and the service reports `source.read` with cause `status_401`; a rotated reader password
the database refuses once `analytics-db` has run, with cause `28P01`.

- **Healthy** means it has migrated its database and its cycle loop ticks, whether it holds the lock or waits for it
  ([services/analytics/ARCHITECTURE.md](../../services/analytics/ARCHITECTURE.md#the-cycle-and-health)). A missed
  `analytics-cycle` check-in would say that no process acts, but the monitor is disabled in Sentry
  ([spec](../../docs/foundation/analytics-service.md) R-11), so a daily report that does not arrive says it
  ([runbook](../../services/analytics/RUNBOOK.md#when-the-daily-report-does-not-arrive)).
- **DB shell**: `docker compose exec db psql -U windmill_analytics windmill_analytics`, which asks for the role's
  password, `ANALYTICS_DB_PASSWORD` in `.env`.
- **Backup**: `gym-backup.yml` does not dump `windmill_analytics`, which holds the lock's heartbeat, the samples the
  service read and their daily rollups, each source's last reading, each closed day's counts and its cursor over the
  backend's events, the alerts with what was last sent for each, the severity each message with an Acknowledge button
  showed, the Telegram poll's offset, and the digest of each chat told that the service writes to it.

### The reader of the backend's database

`windmill_analytics_reader` is the role the analytics service reads the backend's database, `windmill`, as
([analytics-service.md §3.2](../../docs/foundation/analytics-service.md)): it may call the functions in the schema
`analytics_reader`, which return counts and nothing else, and reaches no table, column or other database. The service
signs in as it on one session at a time, every 15 minutes, with the URL compose builds from its password
([services/analytics/ARCHITECTURE.md](../../services/analytics/ARCHITECTURE.md#the-backend-source)), and so leaves the
second session free for the check below that the role can sign in. `analytics-db` provisions it in the same run as its ledger
while two GitHub secrets are set: `ANALYTICS_READER_DB_PASSWORD`, 64 lowercase hex characters from `openssl rand -hex
32`, and `ANALYTICS_TIME_ZONE`, the owner's time zone as Postgres names it, a secret so the zone appears in no public
log. Once the ledger has passed, `provision.sh` takes a fourth step:

1. It puts the rules in `deploy/analytics-db/reader.pg_hba.conf` in a block of their own, `# BEGIN
   windmill_analytics_reader` to `# END windmill_analytics_reader`, between `windmill_analytics`' and
   `windmill_subscriptions`', with the checks, the rename, the reload and the putting back of [step
   1](#the-subscription-database), and waits until the reader is refused the database `postgres`. The reader reaches
   `windmill` with its password over the network, and no database
   over the cluster's socket or any other database by any path.
2. It sets the role's password, then applies `deploy/analytics-db/reader.sql` in one transaction as `windmill`, with the
   time zone: the role `windmill_analytics_definer`, which cannot log in, holds `SELECT` on the columns the functions
   read and on nothing else; the schema `analytics_reader`, owned by it, holds the PL/pgSQL `SECURITY DEFINER`
   functions below and no other, each with a fixed `search_path` and the owner's time zone, executable by the reader
   alone; the reader may connect to `windmill` and do nothing else there; and `PUBLIC` loses `TEMPORARY` on `windmill`
   and, in `windmill`, every advisory-lock function and the large-object writers `lo_create`, `lo_creat`,
   `lo_from_bytea`, `lo_put`, `lowrite`, `lo_import` and `lo_open`. The backend's role owns the database and keeps
   all of them. Each grant and revoke is read from the catalog and made only where it changes something, so a run
   with nothing to change rewrites no table's privileges. Each function is replaced in place on every run, keeping its
   identity, so a run beside a reading never fails the reading, and only a function `reader.sql` no longer defines is
   dropped.
3. Over the network, the reader signs in to `windmill` and is refused every ledger's database and `postgres`, and
   `windmill` still reaches its own. Read from the catalog, so a lock a migration holds does not hold the step up, the
   reader holds no privilege on a table, view, sequence or column of `windmill`, may make no temporary table there and
   create nothing in any schema, and may call no advisory-lock function or large-object writer.

Each function counts in the owner's time zone, where a day runs from one midnight to the next:

| Function | What it counts |
| --- | --- |
| `accounts_created(day date)` | Accounts created on `day` |
| `accounts_active(day date, event_names text[])` | Accounts that recorded an event named in `event_names` on `day`, each once |
| `events_cursor(before_at timestamptz)` | The highest id of an event a client recorded before the minute `before_at` falls in, or 0; the server's own events, those with a `server_key`, are passed by |
| `events_counted(after_id bigint, through_id bigint, event_names text[])` | For each name in `event_names`, the events of that name with an id past `after_id` and through `through_id` |
| `one_paying()` | Accounts whose production access holds now |
| `one_periods_started(day date)` | Paid production periods that started on `day` |
| `one_periods_refunded(day date)` | Paid production periods refunded on `day` |

The account and period counts cover whole days, so no difference of two calls narrows an account's moment below a day.
The two event functions together tell, for each event id, its name and, for a client's event, the minute it was
recorded, and never its account; that much is accepted, and no small count is held back.

The reader holds at most 2 sessions, and each function waits at most 1 s for a lock whatever its session set, so a call
never waits long behind a migration's lock. Each session starts with `statement_timeout` 5 s, `lock_timeout` 1 s and
`idle_in_transaction_session_timeout` 10 s, which the session may change for itself. A session can therefore still
hold a transaction open after a call, keeping a share lock on each table the call read: a compromised analytics
container could stall a migration that needs one of those tables, and every backend query queued behind it, for as
long as it holds that transaction. That risk stands.

The step ends in `PASS windmill_analytics_reader role: provisioned, admitted to the database windmill alone` with
`rules installed` or `rules unchanged`, or in `FAIL windmill_analytics_reader role: <what failed>`, and `analytics-db`
then exits 3: its ledger passed and its reader did not. The deploy prints the one-shot's last line, which is then the
reader's. After an exit 3 it prints `FAIL analytics database's reader provisioning did not succeed; …`, starts
`analytics` all the same, and ends red with `FAIL deploy: the analytics reader did not pass; …` once every other unit
has had its turn. A plain `docker compose up` reads an exit 3 as a failure and does not start `analytics`.

Before anything else, whenever the time zone is set and whatever the password, the step checks that it is a zone the
analytics service takes: a name `pg_timezone_names` holds that is no abbreviation in `pg_timezone_abbrevs`, `UTC` and
`GMT` aside, the rule its report's clock applies too. While either secret is empty, nothing of the reader is made, and
`analytics-db` ends in `NOTE windmill_analytics_reader role: <secret> is not set, so windmill_analytics_reader is not
provisioned`. Emptying either once the reader exists keeps its role and its rules, takes its login away and ends its
sessions: `… so windmill_analytics_reader cannot sign in`. Setting both again gives the login back. A time zone the
check refuses fails the step before it changes anything, whether or not the password is set: `FAIL
windmill_analytics_reader role: ANALYTICS_TIME_ZONE names no time zone Postgres knows, so the reader is left as it was`,
and the deploy ends red as for any failure of the reader's step. The service still starts with that zone, and its
report's clock makes no report on it, writing `report.make` with `cause: zone_unknown` instead. The render passes a zone
of more than 64 characters, or of any character but letters, digits, `/`, `_`, `+` and `-`, on as the word `malformed`,
and no line prints the zone. A password that is not 64 lowercase hex characters, which the render also passes on as
`malformed`, is not taken: the live `.env` keeps its `ANALYTICS_READER_DB_PASSWORD` line, so `analytics-db` provisions
the reader with the password it has, the run prints `FAIL analytics reader: ANALYTICS_READER_DB_PASSWORD is not 64
lowercase hex characters, so the reader keeps the password it has; the backend is deployed and serving`, and it ends red
with `FAIL deploy: the analytics reader did not pass; …`.

No function depends on a column, so a backend migration that drops or renames a column one reads still applies. Every
backend reading of the analytics service then fails until `reader.sql` matches the schema, and so does the reader's
step, at the definer's grant on the column that went. A column dropped and added again is a new column without the
definer's grant: the functions that read it fail until `analytics-db` runs again, as every deploy runs it after
`migrate`, and the step passes by the catalog row a dropped column leaves behind. Analytics CI's
`backend-reader` job builds a database from `backend/db/schema.sql` and calls every function as the reader, so the pull
request that changes the column fails first; it changes `reader.sql` with it. Once the reader's block stands in
`pg_hba.conf`, a `provision.sh` that does not know `windmill_analytics_reader` fails every ledger's one-shot on that
block, so a revert keeps it known, or first removes the block from `pg_hba.conf` by hand.

## The roadmap service

The roadmap service ([services/roadmap/RUNBOOK.md](../../services/roadmap/RUNBOOK.md)) is roadmap's backend in Rust. It
stands dark until the cut-over ([roadmap-service.md §11](../../docs/foundation/roadmap-service.md)): it runs beside the
server on an empty database of its own, no route of Caddy's leads to it, and the server is not told of it, so roadmap is
served by the server exactly as without it.

**Its settings.** A deploy runs it only while its three GitHub secrets are set, each 64 lowercase hex characters from
`openssl rand -hex 32` and each a value of its own:

| Secret | What it is | Who holds it |
| --- | --- | --- |
| `ROADMAP_DB_PASSWORD` | the password of the role `windmill_roadmap` | `roadmap-db`, which sets it, and `roadmap`, in `ROADMAP_DATABASE_URL` |
| `ROADMAP_PLATFORM_SECRET` | the bearer of the server's internal doors, where a token is resolved | `server`, which opens its internal listener only with it, and `roadmap` |
| `ROADMAP_INTERNAL_SECRET` | the bearer of the service's own internal doors | `roadmap`; the server once the cut-over gives it to it |

`roadmap_settings.py` reads them from the rendered `.env`, in the workflow before anything reaches the host and in
`deploy-production.sh` before anything there changes:
- **None set:** the deploy goes on without the service. It pins no roadmap image, runs neither `roadmap-db` nor
  `roadmap`, leaves the server's internal listener off, and prints `NOTE roadmap service: its secrets are not set, so
  its database is not provisioned and the service is not started`. A container an earlier deploy started keeps running
  until it is stopped by hand (`docker compose stop roadmap`).
- **Some set, one malformed or two alike, `ROADMAP_ROUTES` neither `on` nor `off`, or `on` with none set:** the whole
  deploy is refused with a line for each fault, `FAIL roadmap service: …`, which names the variables and never a value.

**A deploy** pins `roadmap-<sha>` as it pins the AI service ([What a deploy replaces](#what-a-deploy-replaces)). Once
every other unit has had its turn, and only when `ai-db` exited 0, it runs `roadmap-db`, which provisions
`windmill_roadmap` and its role with `provision.sh` and the rules in `deploy/roadmap-db/pg_hba.conf`
([The subscription database](#the-subscription-database)): the server's role and every other ledger's are refused the
database, and its role every other. Then it starts `roadmap` and waits up to 60 s for it to turn healthy on its pinned
image.

**A roadmap service that fails stops nothing else.** An image that cannot be pinned, provisioning that fails or a
service that does not turn healthy is named in a `FAIL` line, after every other unit is deployed and verified, and the
run ends red with `FAIL deploy: the roadmap service did not pass; the backend is deployed and serving`. Nothing is rolled
back, as for the other services: the container restarts until it can start, and while it is dark nobody waits for it.
With no image to pin, the live `.env` keeps every `ROADMAP_` line it has.

**Its network.** The container has no host port. Its public listener, 8086, is on `default`, where Caddy is, and on
`internal-doors`. The two internal listeners answer on `internal-doors` alone, each bound to an alias that resolves on
that network and nowhere else: the server's at `server-internal:8081` and the service's at `roadmap-internal:8087`. From
a container on `default`, Caddy's among them, the aliases do not resolve and both ports refuse.
`test/deploy/roadmap_compose_test.py`, which Roadmap CI runs, shows it for the service.

**The switch.** The Caddyfile holds the service's paths, `/roadmap/v1/*`, `/roadmap/mcp`,
`/.well-known/oauth-protected-resource/roadmap/mcp`, `/v1/trees/*`, `/v1/gallery`, `/t/*`, `/gallery` and `/og/*`, on
both hosts. The GitHub variable `ROADMAP_ROUTES` says whether they are on: unset or `off`, the configuration Caddy loads
is the one it would load without them. Turning it takes a deploy, which recreates Caddy
([What a deploy does to the running server](#what-a-deploy-does-to-the-running-server)). Do not turn it on by itself: the
cut-over is one deploy that does it with the rest of §11's step 3.

The container has a read-only root, a 1 MiB memory-backed `/tmp`, no Linux capabilities, no privilege escalation, core
dumps disabled and a limit of 512 MiB, worked out with its workers and what its doors hold in
[its runbook](../../services/roadmap/RUNBOOK.md#memory). The deployed web, `~/windmill/web`, is mounted read-only: the
service serves its pages from it and does not start on a host where the web was never deployed.

- **Healthy** means the image's `HEALTHCHECK` reads `{"status":"ready"}` from the internal listener's `/health`: the
  service opened its store, holds its claim on it and its database answers. It does not ask the server, so with the
  server down, or the two holding different platform secrets, it stays healthy and answers `503` where a credential must
  be resolved.
- **DB shell**: `docker compose exec db psql -U windmill_roadmap windmill_roadmap`, which asks for the role's
  password, `ROADMAP_DB_PASSWORD` in `.env`.
- **Backup**: `gym-backup.yml` does not dump `windmill_roadmap`, which holds nobody's data until the cut-over's copy.
  The cut-over adds it.
- **A plain `docker compose up -d`** with the secrets unset exits 1 at `roadmap-db`, as it does at `analytics-db`.

**When something goes wrong.** Each command runs in `~/windmill`:

- **The server does not start and its log names `WINDMILL_INTERNAL_ADDRESS`:** its alias does not resolve, and the site
  answers `502`. No deploy repairs it, not even one that takes the secrets or the commit back: a deploy first asks the
  running server for its hello. Put the alias back:

  ```sh
  docker compose up -d --force-recreate --no-deps --pull never server
  ```

  If that does not help, close the listener. Then delete the three GitHub secrets, or the next deploy opens it again:

  ```sh
  sed -i 's/^ROADMAP_PLATFORM_SECRET=.*/ROADMAP_PLATFORM_SECRET=/' .env
  docker compose up -d --no-deps --pull never server
  ```
- **A deploy was cut off and left the server `Created`:** `docker compose up -d --no-deps --pull never server`, then
  deploy again.
- **A rollback to an image before `owed_service_calls`** (the table of the calls the server owes every product service;
  [RUNNING.md](../RUNNING.md) §4): until the cut-over gives the server `ROADMAP_INTERNAL_URL` it owes no call, so nothing
  is needed. After it, the older image reads its own table, `owed_roadmap_calls`, and never makes the calls the newer one
  left: a revoked session would stay in its row and an erased account's address stay refused. Once the older image runs,
  hand them back:

  ```sh
  docker compose exec -T db psql -v ON_ERROR_STOP=1 -U windmill windmill <<'SQL'
  begin;
  insert into owed_roadmap_calls (kind, target, body, attempts, next_at_ms, last_outcome)
    select kind, target, body, attempts, case when acknowledged then 0 else next_at_ms end, last_outcome
    from owed_service_calls where service = 'roadmap' order by id
    on conflict (kind, target) do nothing;
  delete from owed_service_calls where service = 'roadmap';
  commit;
  SQL
  ```

  Going forward again needs nothing: the newer image takes them over as it starts. The older one knows no gym or journal
  service and would tell them of no ended session and no erased account, so once either is configured no rollback reaches
  below the newer: `IMAGE_FLOOR` in `deploy.yml` moves with that switch.
- **To take the service away while the server serves:** delete the three secrets, deploy, then
  `docker compose stop roadmap`. It needs no revert.
- **To take the commit back:** a `provision.sh` whose ledger list lacks `windmill_roadmap` fails every ledger's one-shot
  on its block in `pg_hba.conf`, so each deploy ends red and leaves subscriptions, AI and analytics as they were. A
  revert keeps the name in the list, or first removes the block, and after it the two containers no compose file names:

  ```sh
  docker compose exec -T db sed -i '/^# BEGIN windmill_roadmap/,/^# END windmill_roadmap/d' /var/lib/postgresql/data/pg_hba.conf
  docker rm -f windmill-roadmap-1 windmill-roadmap-db-1
  ```

## The host's lock

`~/windmill/.vps-ops.lock` keeps three operations apart. Each takes it with `flock` and holds it to its end:

- `deploy-production.sh` takes it before it touches compose or any image. When it is held, the deploy says so in a
  `NOTE` line and waits 10 minutes at most, then fails having changed nothing.
- Ops · roadmap copy's run on the host (`services/roadmap/tools/copy/host/copy-roadmap.sh`) takes it for its whole run,
  which goes on to its end when its connection is lost, and refuses when it is held.
- Its action `start-roadmap` (`start-roadmap.sh`) takes it to start the service, and refuses when it is held.

Two other operations on the host do not take it: Ops · VPS disk's `clean`, which prunes images no container uses, and
Resum production sync digests, which runs a one-off server container. Only GitHub keeps them apart from a copy, and
only while the copy is connected: Ops · VPS disk shares its group `vps-ops`, the resum the deploy lock `deploy-vps`.

The deploy lock on GitHub (`deploy-vps`) keeps a deploy and a copy apart while both are connected; this lock keeps them
apart on the host once a copy's connection is lost, its job cancelled or out of time.

## What a deploy replaces

Backend CI builds every image again for each commit it runs on, and no two builds share a content ID,
so the deploy decides what to replace from what each image is built from. Five units deploy apart:

| Unit | Its images | Built from |
| --- | --- | --- |
| backend | the server's, which `migrate` runs too, and `embedder-<sha>`; every other image its services run, `caddy:2` among them, is pulled on every deploy, and PostgreSQL's is pinned ("The database") | `backend/` but `deploy/` and `test/deploy/`, though `deploy/sync_compatibility.py` counts; `services/embedder/`; `packages/api-contract/`, which `backend/Dockerfile` copies whole |
| subscription service | `subscriptions-<sha>` | `services/subscriptions/` |
| AI service | `ai-<sha>` | `services/ai/` |
| analytics service, while `ANALYTICS_DB_PASSWORD` is set | `analytics-<sha>` | `services/analytics/` |
| roadmap service, while its three secrets are set | `roadmap-<sha>` | `services/roadmap/`; the sync-server library, `packages/sync/`; what every product's service shares, `packages/service/`; the two registries of `packages/api-contract/` it compiles in |

`.github/workflows/backend.yml`, which builds them all, counts for every unit, and Markdown for none;
`deploy/image_inputs.py` holds the rules. The deploy workflow renders each unit's fingerprint at the
commit it deploys, `BACKEND_INPUTS`, `SUBSCRIPTIONS_INPUTS`, `AI_INPUTS`, `ANALYTICS_INPUTS` and `ROADMAP_INPUTS`: the
sha256 of the git tree entries the unit counts there. A unit is unchanged when its fingerprint is the live `.env`'s and
the image it is pinned to (`SERVER_IMAGE`, `SUBSCRIPTIONS_IMAGE`, `AI_IMAGE`, `ANALYTICS_IMAGE`, `ROADMAP_IMAGE`) is still on the host,
which the prune leaves any image a container uses; the backend also needs the live `.env` to name its
commit, `BACKEND_TAG`. An unchanged unit keeps its pin, and the backend its `BACKEND_TAG`; nothing
pinned is pulled for it, and the run prints `NOTE backend: nothing it is built from changed, so it keeps
its image, built at <sha>`, or `NOTE subscription service: …`, `NOTE AI service: …`, `NOTE analytics service: …`
and `NOTE roadmap service: …, sha256:…`. A kept backend still pulls every image of its services that no content ID pins (its embedder's at
`BACKEND_TAG`, Caddy's, and PostgreSQL's at its digest), so a compose file that names another one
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

Every deploy still runs `docker compose up` for every service it deploys, and every check in this runbook.
Compose recreates a container whose resolved configuration changed, on the image it is pinned to:
a secret or variable a kept unit reads that changed in GitHub, or a change to its own definition in
`docker-compose.yml`, recreates that unit's container, which the run then verifies like any other; one
it does not read leaves it running. The one-shots `migrate`, `subscriptions-db` and `ai-db` run again, and
`analytics-db` while `ANALYTICS_DB_PASSWORD` is set and `roadmap-db` while the roadmap service's secrets are, and Caddy
follows the rule below. An empty `ANALYTICS_DB_PASSWORD` leaves the analytics unit out of all of this: no pin, no pull,
no `up` ([The analytics service](#the-analytics-service)). Empty roadmap secrets leave out the roadmap unit the same way
([The roadmap service](#the-roadmap-service)).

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
| The server's deadline for everything still running after the signal | 5 s | `ProcessStop::kStopBudget` |
| The time Docker gives the container to stop | 10 s | `stop_grace_period` of `server` in `docker-compose.yml` |

At the signal the server takes no new write on any door: a new connection is refused, an open one
is closed once the request on it has been answered, and a request that still reaches it is answered
a bare `503`, with no body. A request being served at the signal is answered as it would be. A stop
that is over inside the 5 s ends by itself. One that is not is cut there, whatever is still running —
a request, a worker of the sync engine, a statement: the server logs
`server_stop outcome=cut-at-deadline budget_ms=5000`, and a request cut there was never answered, while what it had
already stored is stored. Either way it writes out its log and its failure reports within 3 s more
(`ProcessStop::kExitFlushLimit`), leaving reports it cannot send by then, and exits 0
(`platform/application/ProcessStop.h`, `platform/infra/main.cpp`).
The 10 s is that deadline, the 3 s, and room to spare, rounded up; a stop cut at the deadline
with no report left to send measures 5.0 to 5.1 s. Compose's own default, were the line removed, is also 10 s, and stating it
is what keeps the two numbers together: a server killed at the end of the grace period ends without
its log and its failure reports, so the deadline may be raised only
with the grace period, and the `deploy_stop_grace` check in ctest fails when the grace no longer
covers both. The first deploy that carries a new `stop_grace_period` stops the old container under
the grace that container was created with, so a changed value holds from the deploy after.

## The database

`docker-compose.yml` names the PostgreSQL image once, by digest, for `db` and the one-shots beside it. An image
published under `postgres:16` reaches production only when a pull request changes that digest, and so does a setting of
the server, in `db`'s `command`. Either one recreates `db` on the deploy that ships it. Every connection closes; the
backend's server and the subscription, AI and analytics services keep running and open new ones once it answers.
`.github/workflows/postgres-release.yml` fails once a week while production pins an older 16.x than the newest, and
prints the digest to pin. It passes while the same 16.x is only rebuilt, as a Debian update does, so a pin moved for
those fixes is moved by hand. Another major version does not read this volume.

## Coordinated client cutoff

The repository registry is schema 16 / minimum 16. Every schema in that interval carries explicit gym
`other`, finite normalized loads with no registry kg cap (gym's binding holds a write to ±2,000 kg), nullable derived
metrics and sets with neither a kind nor an RPE.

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
(`products/roadmap/sync/`). Production serves roadmap's scopes from the `roadmap_*` tables `db/schema.sql` creates,
which hold production's roadmaps, and the routes of roadmap's own sync and `/v1/socket` answer 410
`client-update-required` (`SPEC.md`, HTTP surface). Roadmap's own tables stay beside them, served by nothing.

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
docker compose stop server migrate analytics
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
ANALYTICS_STARTED=$(date -u +%Y-%m-%dT%H:%M:%SZ)
if docker compose run --rm --no-deps -T analytics-db; then
  docker compose up -d --no-deps analytics
  for _ in $(seq 60); do
    docker compose logs --since "$ANALYTICS_STARTED" --no-log-prefix analytics \
      | grep -Eq '"backend":false|"source":"backend","outcome":"ok"' && break
    sleep 2
  done
fi
docker compose up -d server
docker compose up -d caddy
```

The script stops the analytics service with the server, so nothing signs in as [the analytics
reader](#the-reader-of-the-backends-database) while `windmill` is made anew and no session of it keeps `dropdb` from
dropping the database. The restore makes `windmill` anew, so `PUBLIC` holds `TEMPORARY` and every advisory-lock and
large-object function there again, and `--no-owner --no-acl` leaves the schema `analytics_reader` and its
`SECURITY DEFINER` functions owned by `windmill`, so each runs as the backend's role and every role may call it, and
the reader without `USAGE` on the schema, until `reader.sql` puts back what the reader may and may not do. So the script
runs `analytics-db` next, then starts the analytics service and waits up to two minutes for its first reading of the
backend, a `source.read` line with `"source":"backend","outcome":"ok"`, or for its start line to say it reads no
backend, before it starts the server and Caddy. When the dump was taken before the service's cursor over events passed
its last events, that reading finds no client event as high as the cursor and places the cursor again where a first
reading would; otherwise it counts on from the cursor
([services/analytics/ARCHITECTURE.md](../../services/analytics/ARCHITECTURE.md#the-backend-source)). Either way nothing
recorded after the restore is lost, and each day the service counted before the restore keeps its count. When
`analytics-db` fails, or no reading comes, the server starts all the same, and an event it records before the
service's first reading may then go uncounted when its id does not pass the service's old cursor: read
`analytics-db`'s last line and the service's log ([services/analytics/RUNBOOK.md](../../services/analytics/RUNBOOK.md),
"After a restore"). An empty `ANALYTICS_DB_PASSWORD` fails `analytics-db` too, and the service, meant to be off, stays
stopped.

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
  probe the service itself, `docker compose exec -T subscriptions curl` it on its own port. Past that 403, while
  `~/windmill/maintenance/app-store-door-closed` stands, Caddy answers Apple 503 there, reading the file on each request
  as it reads the site's pause: the door closed by hand for a check (Ops · subscriptions `door-close`, `door-drill`,
  in the service's [runbook](../../services/subscriptions/RUNBOOK.md)). The internal port,
  8083, is published nowhere and no Caddy route names it. The internal listener binds `subscriptions-internal`,
  the service's alias on `internal-doors`, an `internal: true` network it shares with the server and the roadmap service
  alone, so Caddy and the embedder cannot reach it; its doors also ask for `SUBSCRIPTIONS_INTERNAL_TOKEN`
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
  `subscriptions-db` has passed. AI provisioning follows it, whether or not the service turns healthy.
  It waits up to 60 s for `healthy`, checks that the container runs the
  pinned content ID, and prints `PASS subscription service: healthy on its pinned image`. Otherwise it
  prints `FAIL subscription service …; the backend is deployed and serving` and the run is red once the AI
  service has had its turn, with the container it started left as it is and nothing rolled back; while the
  service is down, Caddy answers `/v1/stores/*` with 502. A `subscriptions-db` FAIL ends the run before this step
  and the AI service's, and leaves both running services as they were. A commit without its own
  `subscriptions-<sha>` keeps the live service's container as it runs ([Rollback](#day-to-day)).
- **What gates it**: Backend CI calls the service's own checks, `subscriptions.yml`, as a job its image
  publish needs, so a red check publishes no image and deploys nothing. A commit that changes only
  `services/subscriptions` runs every Backend CI check and replaces the service's container alone
  ([What a deploy replaces](#what-a-deploy-replaces)).

## The subscription database

The subscription service keeps its ledger in `windmill_subscriptions`, a database of its own in this
cluster, owned by a role of the same name. The `subscriptions-db` one-shot provisions the database on
every `docker compose up`, so on every deploy and against the existing volume, as `migrate` applies the
schema. It runs `deploy/subscriptions-db/provision.sh` with the ledger's name, the variable holding its
role's password and its rules; `ai-db` runs the same script for `windmill_ai`, `roadmap-db` for `windmill_roadmap`, and
`analytics-db` for `windmill_analytics`, with three more for its reader ([The reader of the backend's
database](#the-reader-of-the-backends-database)). The script lives in the folder every ledger one-shot mounts, among those the deploy ships
and promotes with the compose file, so no folder of its own has to travel with them. Its `psql` connects as the
backend does, as `windmill` over the network to the backend's database.

1. It puts the rules in `deploy/subscriptions-db/pg_hba.conf` between lines starting
   `# BEGIN windmill_subscriptions` and `# END windmill_subscriptions` that each run replaces. The
   ledgers' blocks (this one, `ai-db`'s `windmill_ai`, `roadmap-db`'s `windmill_roadmap` and `analytics-db`'s
   `windmill_analytics`, with its reader's `windmill_analytics_reader`) lead the cluster's `pg_hba.conf` in the order of their names, so `windmill_ai`
   stands first and any of the one-shots, run again with its rules as they are, writes the file it found. A marker
   names its block whole, so `windmill_analytics` never names `windmill_analytics_reader`. A live file holding a
   block with no end, or a block marked as any name but those five, stops the run with the file as it was. The rewrite is written beside the live
   file and read by a Postgres the one-shot starts in its own `/tmp`, never the cluster's, with the
   rewrite as its `hba_file`; that Postgres's `pg_hba_file_rules` is what the checks below read, so
   comments, continued lines and included files count as they do for a connection. Every rule ahead
   of the block's first must reject, or name
   neither `windmill_subscriptions` nor its role, as a name, `all`, a `same…` keyword, a group or a
   pattern. A rule that does not stops the run and leaves the file as it was, in force or not, for that
   rule to be removed by hand; a run over such a file never reports `rules unchanged`. A rewrite that
   does not parse never replaces the live file, nor one in which, over the network or the socket, a rule
   that may apply to `windmill` on its database stands before one that surely admits it: a rule of any
   connection type, keyword, group, pattern or address that rejects, or admits by anything but `trust` or
   a password, counts against it. The one-shot then holds a session of `windmill` open. A rewrite that
   differs from the live file replaces it in one rename, with the file it found kept whole beside it as
   `pg_hba.conf.previous`; one equal to it leaves it as it is, and the run prints `rules unchanged`.
   Either way it reloads Postgres through the held session and waits until `windmill` is refused
   `windmill_subscriptions` while a fresh connection of `windmill` still reaches its own database, so a
   PASS means the file on disk is the one in force and it holds. When either does not hold, it puts the
   file it found back and reloads through the held session, or a fresh one should that have gone. One run
   at a time rewrites the file, under a lock on the data directory. To write the file it mounts the
   `pgdata` volume and runs as the cluster's OS user; it never starts the cluster's Postgres.
2. It creates the role and the database where they are missing, sets the role's password to
   `SUBSCRIPTIONS_DB_PASSWORD`, makes the role the database's owner and revokes the database from
   `PUBLIC`. A changed secret is the role's password from the next deploy on. That session logs no
   statement on the server, since one carries the password.
3. It signs in as the role, checks over the network that `windmill` is refused
   `windmill_subscriptions`, the role both the backend's database and `windmill_ai`, and `windmill_ai`,
   once its block stands in the file, `windmill_subscriptions`; and that `windmill` still reaches its own
   database. The one-shot has no path to the cluster's socket, so the socket's rules are the ones step 1
   read from Postgres's own parse. Every ledger's one-shot runs the same checks for its own: `windmill`
   is refused its database, its role the backend's database and every other ledger's, and the role of
   every other ledger whose block stands in the file its database.

It ends in one line, `PASS windmill_subscriptions database: …` with `rules installed` or `rules
unchanged`, or `FAIL windmill_subscriptions database: <what failed>` on stderr with exit code 1. A
missing password is a FAIL that changes nothing: no rule, role or database. Only the subscription service
waits on it, so it never holds up the backend. `deploy-production.sh` reads its outcome once the backend
is verified and prints that line; a FAIL turns the deploy run red, while the backend it deployed stays up
and serving.

Every ledger one-shot runs under an init (`init: true`), which hands the script the stop signal `docker stop`
sends, SIGINT for the Postgres image. Stopped anywhere, the script leaves in force the rules it found, or
the ones it installed once they were seen to hold, and nothing of its own in the data directory. A stop
that finds a rewrite in place has it put the file it found back; from then on it ignores every further
stop until it has asked Postgres to reload that file, and prints one line on stderr saying whether that
reload went through. A kill (SIGKILL) cannot be handled: it may leave on disk a rewrite that passed the
checks, with the file the run found beside it as `pg_hba.conf.previous`, and half-written
`pg_hba.conf.next.*` or `pg_hba.conf.previous.*` files. The next run, before it reads the live file,
removes the half-written files, puts `pg_hba.conf.previous` back in its place and has Postgres reload it;
when that reload cannot be asked for, it fails pointing here, to
[Let the backend in again](#let-the-backend-in-again).

The GitHub secret `SUBSCRIPTIONS_DB_PASSWORD` is the role's password, generated as hex so it sits in the
service's `postgres://` URL unescaped:

```sh
openssl rand -hex 32
```

The render refuses to deploy while the secret is missing or holds anything else, naming the variable and
never its value. The first deploy with it prints `PASS … (rules installed)` and each one after it
`PASS … (rules unchanged)`; on the host `docker compose exec -T db psql -U windmill windmill_subscriptions
-c 'select 1'` fails with `pg_hba.conf rejects connection`.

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

Until the next deploy puts the ledgers' rules back, `windmill` reaches `windmill_subscriptions`,
`windmill_ai`, `windmill_analytics` and `windmill_roadmap`, and `windmill_analytics_reader` signs in to every database it may connect to,
`postgres` among them, with no more than its privileges.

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
password, over rules and live files that would lock the backend out, stopped or killed at each step that
touches `pg_hba.conf` and run again after each kill, and stopped a second time while it puts the file it
found back.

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

The inventory counts every alive roadmap of the sync engine by the visibility it reads as, the house's and
people's apart and roots and subtrees apart, with the pointers alive with no `opens` by the door that
left them: an Undo's restore or a client's put ([SPEC.md](../SPEC.md#subtree-inventory)).

Dispatch **Ops · subtree inventory** (`ops-subtree-inventory.yml`), never during a deploy. Its first step refuses to start while any workflow whose concurrency can take the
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

## Count what gym and journal hold

The census counts what gym and journal hold in production, for their move to services of their own
(`docs/foundation/gym-service.md`, `docs/foundation/journal-service.md`): whom the switch meets, when it is quiet, what the
copy carries and which rules of the import it breaks, and which app builds still sync. What it prints explains itself: every
heading asks a question and names the decision its numbers make.

Dispatch **Ops · gym and journal census** (`ops-gym-journal-census.yml`) from `main`. It refuses any other branch, since it
sends its queries to production, and it refuses while a deploy runs or waits to, as the subtree inventory does. It runs
`.github/ops/gym-journal-census.sql` through `psql` in the live `db` container, after asking Docker for each container's
memory. The queries read one snapshot as a role that can only read. A query that runs for 30 seconds, or that waits 2
seconds for a table, ends the census. Ops CI (`ops-ci.yml`) runs its test, `.github/ops/gym_journal_census_test.py`, on a
synthetic database.

Where few accounts exist a count is one person's private fact, so the counts are sealed to
`.github/ops/inventory-recipient.pem` on the runner and padded to one size. The job log shows the sealed file's sha256 and
nothing else. A query that fails shows its SQLSTATE alone, since PostgreSQL's message can quote a value, and then nothing
is sealed.

The artifact `gym-journal-census-<run id>-<attempt>` keeps `counts.pem` for a day, and this repository's artifacts are
public: download it, delete it at once, check its sha256 against the log's, and open it with the private key that belongs
to the certificate:

```sh
cd "$(mktemp -d)"
gh run download <run id> -R <owner>/<repo> -n gym-journal-census-<run id>-<attempt>
gh api repos/<owner>/<repo>/actions/runs/<run id>/artifacts --jq '.artifacts[].id'
gh api -X DELETE repos/<owner>/<repo>/actions/artifacts/<artifact id>
shasum -a 256 counts.pem
openssl smime -decrypt -binary -inform PEM -inkey <key> -in counts.pem
```

## Erase what emptied journal pages left

Since 23 December 2026 the save that leaves a journal page with no writing deletes the page's older versions, its passages and
the echoes from it or into it. Pages emptied before that kept theirs. **Ops · journal emptied pages**
(`ops-journal-emptied-pages.yml`) counts those rows, or erases them, by `.github/ops/journal-emptied-pages.sql`. No step runs
beside a deploy:

1. Dispatch it from `main` with `count`, which reads as a role that can only read.
2. Dispatch **Production backup**, which takes the deploy's lock.
3. Within two hours, dispatch `erase`. Without a verified backup that fresh it refuses. One transaction erases the rows, then
   counts what is left.
4. If anything is left, or the run failed or was cut off, dispatch `count`, then `erase` again: an echo written while the
   erase waited for its page can outlast it, and a connection lost at the end does not say whether the rows went.

The run is sealed and opened as the census is, from the artifact `journal-emptied-pages-<run id>-<attempt>`. The backup of
step 2 still holds what was erased, until backup retention deletes it.

## Open the roadmap copy's bundle

**Ops · roadmap copy** (`ops-roadmap-copy.yml`) runs roadmap's copy on the host; what it does, its inputs and its
refusals are in [the roadmap service's runbook](../../services/roadmap/RUNBOOK.md#copy-roadmaps-data). The copy's
report names scopes and ids, and the copy's own lines may quote a value, so the runner seals both to
`.github/ops/inventory-recipient.pem` as they arrive. The job log shows the host's sentences once its run has ended,
the sealed file's sha256 and whether the run ended clean, nothing else. The bundle is padded to 4 MiB, so its size says
nothing of how much roadmap holds; a report with differences enough to outgrow it grows it by whole MiBs. It is kept
even when the copy stopped, since the report says where and why. Action `start-roadmap`'s bundle holds `run.log` alone.

The artifact `roadmap-copy-<run id>-<attempt>` keeps `bundle.pem` for a day. Download it into a new folder, delete it at
once and check its sha256 against the log's, as the inventory's `counts.pem` above. Then decrypt it to a file before
reading it: `tar` stops at the archive's end, before the padding, and the pipe would cut `openssl` short.

```sh
cd "$(mktemp -d)" && gh run download <run id> -n roadmap-copy-<run id>-<attempt>
openssl smime -decrypt -inform PEM -inkey <key> -in bundle.pem -out bundle.tar
tar -xf bundle.tar
```

`report.json` is the copy's report: its `outcome` (`rehearsed`, `committed` or `stopped`) and each step's, the stopped
step's `code`, the counts by scope, the audit, what verify held and compared, and every difference by read, key and
JSON pointer. It is absent when the run stopped before the copy ran. `run.log` holds every command the host ran, in
order, and each sentence with its time: the size of the tables restored, the memory and disk the run counted on, the
dump and restore, the capture with the scratch C++ server's own log, the service's stop and start, and the copy's own
line on stderr.

## Read the AI ledger

Dispatch **Ops · AI ledger read** (`ops-ai-ledger.yml`) with `read` set to:
- `principal`, with `kind` and its `id`;
- `call`, with the caller's callId as `id`;
- `row`, with the service's numeric call id as `id`;
- `since`, the calls that ended since an instant, with epoch milliseconds as `id` (a call still running is not one);
- or `budgets`.

`principal`, `call` and `since` return at most 1,000 calls, highest service id first. To read the next page, dispatch
again with the answer's `nextBeforeId` as `before`.

It runs one `GET` of the AI service's operator door ([ai-service.md](../../docs/foundation/ai-service.md) §6.5) inside the
live `ai` container, which already holds `AI_OPERATOR_SECRET`, so no credential leaves the host, and the door only reads.
The runner checks the whole path against the door's read shapes before anything reaches the host. It reads `id` and
`before` from the event, never from the step's environment, so the job log never shows a principal's id or a callId:
it shows `read` and `kind`, the sealed file's size and sha256, and on a failure the ssh, docker or curl error line.
The answer names a principal and its calls, so the runner seals it to `.github/ops/inventory-recipient.pem` as it
arrives. The artifact `ai-ledger-<run id>-<attempt>` keeps `answer.pem` for a day; download, delete and open it as the
inventory's `counts.pem` above.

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
removes it, each proven through the public page (`503` paused, anything else lifted). While paused, every sync engine
backs off from the bare `503`, a foreign one in [engine](../../docs/foundation/engine.md) §9.6's words, which files its
Sentry issue once per outage, and a browser tab keeps what it writes in its own store. The sentence is the whole page:
no designed pause page exists.

## Roadmap's switch onto the sync engine

Production serves roadmap through the sync engine ([roadmap on the engine](../../docs/foundation/roadmap-on-the-engine.md)).
The server serves roadmap on the engine whatever the switch says, and reads no `ROADMAP_ENGINE_ENABLED`; an image
built before it stopped reading the switch serves roadmap on the engine only with the switch on. Two host files keep
that switch on for such an image, and no deploy writes either:

- **The server**: `~/windmill/roadmap-engine.env`, which compose reads into the server alone (`env_file`), holds
  `ROADMAP_ENGINE_ENABLED=1`. No deploy renders, ships or changes it. `deploy-production.sh` creates it empty where it
  is missing and refuses any other content before anything changes. While `roadmap-engine.floor` names a commit, or the
  database holds any of roadmap's scopes on the engine (a database that is down is started, as it stands, to be asked),
  it refuses the file empty or missing too, so a switch lost on the host stops a deploy rather than turning roadmap back
  to its own sync. After the server starts, it checks the running server holds exactly what the file says and, while it
  is on, that the server answers `GET /v1/socket` `410`; it prints `PASS roadmap: the server runs with
  ROADMAP_ENGINE_ENABLED=1, kept from roadmap-engine.env`.
- **The image**: `~/windmill/roadmap-engine.floor` names `c0b57e16f28ac38ca23d77cff82bc7be9d44e945`, the first commit
  whose server serves roadmap on the engine. **Deploy to VPS** refuses, before anything reaches the host, an `image_tag`
  that does not descend from it, a rollback among them: an older image ignores the switch. A deploy that keeps the
  backend's image ([What a deploy replaces](#what-a-deploy-replaces)) runs every check here as one that replaces it: the
  floor is checked against the `image_tag` dispatched, whose backend inputs the kept image was built from, and the kept
  server's switch and `410` are checked after `up` like a new one's.
- **The web**: every build's room reads the device's copy, which an image built before the server stopped reading the
  switch answers only with the switch on. Web Deploy reads the running server's switch before it builds and holds its
  release unless it reads `on`; its preflight holds any release the running server's switch does not serve.

No GitHub variable names the switch, and `deploy.yml` never renders or ships either file.
`test/deploy/deploy_production_test.py` pins all three.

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

The same pages record the grant each paid production period owes the AI service into `period_grants`
([ai-service.md](../../docs/foundation/ai-service.md) I-7), and the grant sweep brings the service's grants door to
each one until the service takes it: soon after the page, then every minute while it is owed, with a wait that
doubles from one minute to an hour for a grant the service did not answer. The service decides by its own rules
([subscriptions.md](../../docs/foundation/subscriptions.md) §6.3): it keeps every period as its Fund states it, beside
any other grant of the account, and never refuses a Close or a Reopen. A Fund of a period whose reference the service
holds under another account or another period answers `conflict`: the line `subscription.grant.deliver` `conflict`
and a Sentry warning of that name say a paid period is left unfunded in the AI service, and the sweep asks again each
day. A grant the service stored before its `0004_grant_requested_start_and_legs.sql` may start later than the period
it was paid for; a replayed Fund records that start only on a service that carries that migration. The first deploy
whose `migrate` meets the schema step `period_grants_owed_for_ai_grant_starts` owes every running period's grant to the
service once more: the `migrate` one-shot's log holds a `NOTICE` reading `period_grants: N grants of running periods
owed to the AI service again`, and the sweep's passes that follow, 20 grants a minute, write one
`subscription.grant.deliver` line for each, `funded` with `step=reopen code=ok` for an open grant and `closed` or
`unchanged` for a closed one. The server can start before the deploy replaces the AI container, so those passes may
reach a service without `0004`, which answers `replay` and records nothing; what records every start is the daily
re-check, which sends each open grant of a running period again within 24 h. The service logs each start it records
on its `grant.fund` line as `recorded_start`, and its [RUNBOOK](../../services/ai/RUNBOOK.md) has a read-only query
counting the grants of running periods whose start is still unrecorded. A grant still owed five minutes on is an Issue under `subscription.grant.deliver`,
outcome `owed`, tagged with the step and the door's answer (`401` is a funding secret the two containers do not
share). With
`AI_INTERNAL_URL` and `AI_FUNDING_SECRET` unset the server says at start that the grants door is off; that, or the
sweep's lock held by another session, files an Issue `unattempted` with the count of grants owed past five minutes,
then hourly. An erasure keeps the account's rows without it until the service has taken each one's Close.

The amount a paid period funds is the AI service's `one` amount in `services/ai/config/tiers.toml`; the backend
quotes it on the buy sheet from `platform/ai_service/AiTiers.h`, which `test/deploy/ai_infrastructure_test.py`
holds equal to it. Where the grants stand:

```sh
docker compose exec db psql -U windmill windmill -c \
  "SELECT answer, owed_since_ms IS NOT NULL AS owed, count(*) FROM period_grants GROUP BY 1, 2"
```

A backend whose follower read period events before it recorded grants records them by reading the feed again
from zero, every consumer being idempotent: `UPDATE subscription_feed_cursor SET seq = 0`.

A sandbox purchase counts for every account (§6.2), so no setting names testers. `SUBSCRIPTIONS_PURCHASABLE_STORES`,
a variable empty when unset, names the stores the paid line is open on (`app_store`, `play_store`), the one switch that
lets a surface offer a buy control (INV-12); empty keeps it closed on every store. The deploy refuses to render a value that names anything but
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
  is run — one process serves REST, `/v1/sync` and MCP; roadmap's retired socket answers `410` there.
- `windmill_server` has no health route, so its container health check only confirms the port answers
  HTTP.

## Anonymous Coach access

`AI_INSTALLATIONS_ENABLED=true` enables server-issued installation credentials, which a signed-out
device presents for its Coach passes (`POST /v1/ai/passes`). It requires the GitHub secret
`AI_INSTALLATION_IP_HMAC_KEY` containing at least 32 random bytes. The deployment renderer refuses
an enabled installation mode without it. Configure the optional
`AI_INSTALLATION_ISSUES_PER_DAY` and `AI_INSTALLATION_GENERATIONS_PER_HOUR` variables to override
10 new installation credentials per UTC day and 30 signed-out passes per UTC hour per network.

Setting `AI_INSTALLATIONS_ENABLED=false` stops new credentials and signed-out passes. Existing credentials
still authenticate, read their installation and bind to the account that signs in on them; these operations do not
require the network secret. A device that signs in can therefore still bind its installation after anonymous access
is turned off.

Production Compose fixes `AI_INSTALLATION_PROXY_MODE=cloudflare`. Keep the server port private,
keep the Cloudflare gate first on both Caddy hosts and maintain the Cloudflare firewall allowlist.
The backend requires one canonical `CF-Connecting-IP`; it does not trust X-Forwarded-For or fall
back to an unlimited bucket. IPv6 network budgets aggregate /64 prefixes. Local direct mode uses
the socket peer and rejects forwarded identity headers.

The deploy receipt verifies the running process's installation flag and proxy mode alongside
its image and schema readiness. Enabled mode also checks that a
network key is present in the running process, without printing or comparing its secret value.
Key rotation changes active network buckets; installation credentials and lifetime balances do
not change. Keep the key stable during ordinary deployment. Resetting or losing an installation
credential is not physical-device attestation and cannot be identified reliably.
