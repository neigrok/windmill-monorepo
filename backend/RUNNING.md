# Running the Windmill backend locally

One binary — `windmill_server` — serves every product: the REST API, the sync engine and MCP,
all from one process against one Postgres. Every write is behind a session, so a signed-out caller
can read a public tree and nothing else. `CLAUDE.md` in this directory is the map of the tree;
`deploy/README.md` is the production runbook.

## 1. Dependencies

```sh
brew install cmake postgresql@14 openssl@3 jsoncpp c-ares brotli libpqxx
```

Drogon is not among them: the build makes its own, from the pinned release and the patches in
`third_party/drogon` (its `README.md`).

## 2. Database

```sh
brew services start postgresql@14        # or: pg_ctl -D /opt/homebrew/var/postgresql@14 start
createdb windmill
psql windmill -f db/schema.sql
```

`db/schema.sql` builds every product and the sync engine and is idempotent — re-run it after
pulling. It also removes retired gym and journal cutover copies; current user rows and engine
tables remain. The server-file purge and backup retention are in [the production runbook](deploy/README.md#day-to-day).

The subscription service (`services/subscriptions`) keeps its ledger in a database of its own, owned by
a role of the same name. Locally the role needs no password, since Homebrew's cluster trusts every
connection over its socket, and the service migrates the empty database itself when it starts:

```sh
createuser -h /tmp windmill_subscriptions
createdb -h /tmp -O windmill_subscriptions windmill_subscriptions
```

Its URL is `postgresql:///windmill_subscriptions?host=/tmp&user=windmill_subscriptions`;
[§4](#the-subscription-service) runs the service. The production rules that keep the backend's role out
of this database are not part of the local cluster.

The AI service (`services/ai`) uses a third database, `windmill_ai`, owned by its own role:

```sh
createuser -h /tmp windmill_ai
createdb -h /tmp -O windmill_ai windmill_ai
```

Run it from `services/ai` with the pinned Rust toolchain and `AI_DATABASE_URL` set to
`postgresql:///windmill_ai?host=/tmp&user=windmill_ai`; its [architecture](../services/ai/ARCHITECTURE.md)
names the remaining required configuration. It listens on 8084/8085. Keep `AI_PASS_KEYS={}` and
provider keys absent for a dark local process. `AI_TEST_DATABASE_URL` names a disposable maintenance
database for the Rust tests, which create isolated databases. Production HBA isolation is exercised
with `python3 backend/test/deploy/ai_db_test.py -v` from the repository root, using Docker Postgres 16.

The backend mounts `POST /v1/ai/passes` only with `AI_PASS_PRIVATE_SEED` set. Configure the 32-byte
Ed25519 seed as unpadded base64url, `AI_PASS_KID`, `AI_PASS_ENVIRONMENT=development` and
`AI_PASS_MIN_VERSIONS` as an object of profile names to positive integer minimum versions. Pin its
public key under the same kid in the service's `AI_PASS_KEYS`. The published test seed in the pass
vectors is accepted only in development under a `test-` kid. A production backend rejects that
public key under every kid, and rejects every `test-` kid.

The pass lasts 600,000 ms. An account pass carries what `Entitlements::accessOf` holds for the account: `plan`
`one` while it holds Windmill One and `none` otherwise, and `ownerGrant` for an owner or a sandbox subscription
(`Standing::fundedAsOwner`). It names a presented installation only when it is bound to that account.

With the seed set, `AI_SERVICE_URL` (the service's public listener, `http://127.0.0.1:8084` locally) arms journal
echoes: their two model calls go to the service as the writer's background work, under a server pass the backend
signs for itself. Without either, echoes stay dark.
`AI_INTERNAL_URL` (the service's internal listener, `http://127.0.0.1:8085` locally) and `AI_FUNDING_SECRET`, the
service's own, arm the grant sweep: each paid production period the feed records is funded as a grant there
(`subscription.grant.deliver`). Neither leaves each grant recorded owed in `period_grants`; one alone refuses to start.
An installation alone must be unbound and anonymous admission enabled. Its pass takes a slot of its
network's durable address bucket, 30/hour by default (`AI_INSTALLATION_GENERATIONS_PER_HOUR`); installation
issuance remains 10/day. A separate principal token bucket allows 30 passes/minute, with burst 30. The route strictly
checks header occurrences and JSON keys; cookie sessions require an allowlisted Origin and JSON.
Every response is `no-store`. Existing installation routes keep their contracts.

## 3. Build

```sh
cmake -S . -B build
cmake --build build --target windmill_server
```

The first configure builds the patched Drogon into `~/.cache/windmill/drogon-<version>-<key>` (about
20 seconds on an M-series Mac) and every later one, in any checkout, reuses it; `-DWM_DROGON_PREFIX`
puts it elsewhere. A missing dependency fails the configure.

## 4. Run

```sh
DATABASE_URL="postgresql:///windmill?host=/tmp" PORT=8088 ./build/windmill_server
```

`:8088` is what `web/src/shell/apiBase.js` falls back to outside a production build, so the web app
finds it with no configuration. The default is `:8080`, which Docker Desktop usually holds.

Everything else is optional and each feature stays dark without its key — copy `.env.example` to
`.env` and `set -a; source .env; set +a` before the binary.

The server serves roadmap's scopes through the sync engine (`products/roadmap/sync/`), on the `roadmap_*` tables
`db/schema.sql` builds, and feeds roadmap's read models from them: the activity feed, the owner's progress, the share
page with its card and video, the gallery and reminders' readiness (`application/EngineReadModels`). The socket and
routes of roadmap's own sync are retired (`products/roadmap/routes.cpp`): `/v1/socket`, `GET`/`POST /v1/trees`,
`GET`/`PATCH`/`DELETE /v1/trees/{id}`, its `/guides` and `/diagnostics` and `PUT …/subtree` answer 410
`client-update-required` before authentication.

### The internal listener

`ROADMAP_PLATFORM_SECRET`, `GYM_PLATFORM_SECRET` and `JOURNAL_PLATFORM_SECRET`, any of them, open a second listener,
where the product services call the platform ([roadmap-service.md](../docs/foundation/roadmap-service.md) §8.5,
[gym-service.md](../docs/foundation/gym-service.md) §8.4, [journal-service.md](../docs/foundation/journal-service.md)
§8.4): at `WINDMILL_INTERNAL_ADDRESS`, a host and a port (an IPv6 host in brackets), `127.0.0.1:8081` when unset. The
host is resolved once, at start, to the address the listener binds: of a name's several, the first IPv4 one, as the
subscription service takes its own. It is the address each service's own `<SERVICE>_PLATFORM_URL` names. Without a secret
the listener is off. An address without one, one that is not a host and a port, a host that resolves to nothing, or
`PORT`'s own port refuses to start, naming the variable and never its value.

Each service holds a secret of its own, and the secret says which service asks: it opens that service's doors and no
other's. So two equal secrets refuse to start, naming both variables, wherever they are set: among the three here and the
three of the calls the platform owes (below). Neither side sets a minimum length; the backend refuses a secret holding
whitespace or a control character, so one generated as `SUBSCRIPTIONS_INTERNAL_TOKEN` is (`openssl rand -hex 32`) passes
both.

In production the GitHub secret `ROADMAP_PLATFORM_SECRET`, 64 lowercase hex characters, opens it
([deploy/README.md](deploy/README.md#the-roadmap-service)). Compose gives the `server` service the alias
`server-internal` on `internal-doors` and, only while the secret is set, `WINDMILL_INTERNAL_ADDRESS:
server-internal:8081`; the roadmap service, on `internal-doors` too, takes `ROADMAP_PLATFORM_URL:
http://server-internal:8081` and the same secret. The alias resolves on that network only, so neither Caddy nor any
service off it reaches the doors. An empty secret leaves the listener off. A secret set without the address binds `127.0.0.1:8081` inside
the container, which no other container reaches.

It serves these paths, a service's own only while its secret is set, and the public listener serves none of them (`404`):

- `GET /health`, open: `200 {"status":"serving"}` while the process serves. It asks nothing of the database.
- `POST /internal/credentials/resolve`: what a token is to the audience that asks, `app` or `mcp`. A session answers to
  either, and journal, which gives an owner more curations, is told whether its account is an owner's (`owner`,
  `WINDMILL_OWNER_EMAILS`); a personal MCP key, and an OAuth token bound to the asking service's own MCP resource, to `mcp`
  alone, with the grants on that service's product: `<WINDMILL_API_URL>/roadmap/mcp` for roadmap, the backend's own
  MCP address, `/mcp`, for gym, and none for journal, which has no MCP. Anything else answers `{"kind":"unknown"}`.
  A resolution is a use: a session resolved for `app` rolls forward as the
  platform's own requests roll it (one asked about for `mcp`, which MCP refuses, is only read), and a key or an OAuth
  grant stamps its last use, at most once a minute.
- `PUT /internal/sessions/{sid}/replicas/<service>`, for the service that asks: records the replica a session pushed for,
  roadmap's on `sessions.roadmap_replica`, gym's on `sync_replica`, the one this backend's own sync writes, and journal's
  on `journal_replica`. `GET /v1/me` answers them as `roadmapReplica`, `syncReplica` and `journalReplica`, the last only
  for a session that has one. `204`, or `404` when the session is gone, which is no fault and logs below WARN.
- `POST /internal/ai-passes`, journal's alone: a pass for one background model call for an account
  (`{"account": …, "feature": "echoes"}`), signed under `AI_PASS_PRIVATE_SEED` only where the account's answer for Echoes,
  read now, is on. `200 {"pass": …, "expiresAt": …}`; `409 {"code": "feature_unasked"}` or `{"code": "feature_off"}` as
  the person answered; `404` for an account that is gone or closed, its 30 days not yet over among them; `400` for any
  other feature; `503` where the backend signs no passes.

Each door asks for `Authorization: Bearer <the service's PLATFORM_SECRET>`, compared in constant time, and answers `401`
with no body without one, before CORS, the rate limiter or a write's observation reads the request, and `401` to another
service's secret. Every other path there answers `404`, and each door also answers `404` to a request that reached
another listener's port.

```sh
DATABASE_URL="postgresql:///windmill?host=/tmp" PORT=8088 \
  WINDMILL_INTERNAL_ADDRESS=127.0.0.1:8081 ROADMAP_PLATFORM_SECRET=dev-platform-secret ./build/windmill_server
curl -sS http://127.0.0.1:8081/health
curl -sS http://127.0.0.1:8081/internal/credentials/resolve -H 'Authorization: Bearer dev-platform-secret' \
  -H 'Content-Type: application/json' -d '{"token":"<a session token>","audience":"app"}'
```

The roadmap service runs against it with `ROADMAP_PLATFORM_URL=http://127.0.0.1:8081` and the same
`ROADMAP_PLATFORM_SECRET` (`services/roadmap/RUNBOOK.md`).

### The calls owed to the product services

`ROADMAP_INTERNAL_URL`, the roadmap service's internal listener as an http(s) origin (`http://127.0.0.1:8087` locally),
and `ROADMAP_INTERNAL_SECRET`, the bearer its doors take, turn on the calls the platform owes it
([roadmap-service.md](../docs/foundation/roadmap-service.md) §8.5); `GYM_INTERNAL_URL` and `GYM_INTERNAL_SECRET`, and
`JOURNAL_INTERNAL_URL` and `JOURNAL_INTERNAL_SECRET`, do the same for theirs. Both of a service's or neither: one without
the other, a URL that is no origin, or a secret holding whitespace, a control character or another variable's value
refuses to start, naming the variable and never its value. Everything below is said of one service and holds for each that
is configured, on its own: one that is down holds back no call of another's. Four things differ between them or join them:

- **What each is owed.** The plant of a sign-up's fork, and its description, are roadmap's alone. The person's answer about
  Echoes is journal's alone (`PUT /internal/accounts/{id}/echoes`, `{"answeredAt": …, "on": …}`), owed in the transaction
  that records the answer, one an account, the latest in place of one not yet acknowledged. An answer given no later than
  the last recorded, in the same millisecond or on a clock that stepped back, is neither recorded nor owed, so what journal
  hears only rises. It is not sent while the account's name is still owed to journal, which knows no such account yet.
- **An ending is over once every configured service has acknowledged it.** An account's erasure and a credential's
  revocation are owed to each service; a `204` marks that service's call `acknowledged` and leaves it standing while
  another's is not, and the last one deletes the platform's own rows and then every call of the ending. Meanwhile the
  session, key or grant stays marked and the account's address stays refused, as for one service. A service configured
  while an ending waits is owed it too, and one whose settings were taken away again still holds its endings back (below).
- **A link asks every configured service**, roadmap first, then gym, then journal, at the footprint and at the fence, all
  its fences under one order. Where one of them holds data, refuses or gives no answer, the link ends and the release of
  every fence it may have taken is owed at once; a release to a service that never held the fence does nothing there. So a
  link waits on as many answers as there are services, 2 s each at most.
- **Lines and threads carry the service's name**: `gym call=…`, `journal-calls`.

For each configured service:

- every change the service must hear of owes it a call in the change's own transaction, a row of `owed_service_calls`
  that names the service: a new account's name and each rename (`PUT /internal/accounts/{id}`, one owed an account, the latest name replacing one
  not yet acknowledged, its body `{"name": …, "order": …}` with an order drawn anew from the `roadmap_name_orders`
  sequence each time a name is owed and sent as owed on every attempt, so the service keeps a later name over an earlier
  one whichever lands last), the erasure of an account whose close turned final or that a link drops
  (`DELETE /internal/accounts/{id}`), each session, MCP key and OAuth grant that ends
  (`POST /internal/credentials/{id}/revoke`), the plant of a fork a sign-in followed (`POST /internal/signup-forks`,
  owed with the sign-in's session, one an account and source, dropped by the account's erasure), and the release of the
  fence a link asked (`DELETE /internal/accounts/{id}/fence`, below);
- an ended credential is marked `revoked_ms` in its row, which every reader takes for gone and no refresh revives, and the
  row goes once the service answered `204`; an account whose close turned final keeps its rows, its address included,
  until the service answered its erasure `204`, so a sign-in at that address meanwhile answers
  `503 account-erasing` with `Retry-After: 1` and keeps the link or code it came with ([AUTH.md](AUTH.md));
- both link doors ask the service whether the account they drop holds data, and an answer that is no `200` with a
  boolean `holds` fails the link: once before they write anything, at `GET …/footprint`, and once inside the link's
  transaction with both accounts' rows locked, at `POST …/fence`, which fences an account that holds nothing there
  ([AUTH.md](AUTH.md), Identities). Both are asked on the link request's IO thread, which no worker can carry with the
  transaction's locks: a hung service holds that thread, and every request behind it on its loop, 2 s a read, 4 s a
  link. A door that gave no answer at all answers the link `503 unavailable` with Retry-After 1 s, worded from the door
  and its fault. One line a fence, `roadmap call=fence-account order=<n> answer=<status or fault>
  outcome=<holds|fenced|unanswered|superseded|failed> <ms>ms`;
- ordering is the guarantee between links: each link draws one fence order from the `roadmap_fence_orders` sequence, its
  fence's body is `{"order":N}` and its release's body is the same `{"order":N}`, sent byte for byte on every attempt,
  and the service keeps the greatest order it has seen, so no late fence or release undoes a later link's. A
  `409 fence-superseded` to a fence means a later fence or release of the account reached the service first: the link
  rolls back as below, or, where its release row moved for nobody, the sequence went back below an order the service
  keeps (restoring a database, below) and the link fails, logged at error and reported;
- the fence's release is owed before the fence is asked, in a transaction of its own, due 30 s later, taking over
  whatever release of the account is owed, held, waiting or claimed, under an order drawn once the owings before it
  committed, so above theirs, and none where the account's erasure is owed; a link that drops the account deletes
  it, at the version it owed it at, in the transaction that owes the account's erasure. Where the release moved before
  the link held the account's row (then no fence is asked), before its fence stood or before the drop committed, the
  link rolls back answering `503` with Retry-After 1 s, worded from how the account's rows moved: its erasure is owed,
  a later link took the release over with a greater order, it outlasted the 30 s hold and a sweep claimed it, or the
  service answered a release of it. Every other end of the link owes it again due at once, never lowering a greater
  order a later link owes. Each owing that writes is one line, `roadmap call=release-fence owed=<held|now> order=<n>`,
  or `owed=none erasure=owed`; a rollback one warning, `owed=erasure`, `owed=overtaken order=<n> by=<m>`,
  `owed=outlasted order=<n> hold=30000ms` or `owed=answered order=<n>`, and a superseded fence over a row nobody moved
  one error, `owed=unmoved order=<n>`. The service's own `503` to a footprint or a fence is as no answer: the link
  answers `503` "the roadmap service is busy …" and stays unspent;
- the service describes a sign-up's fork for its mail (`POST /internal/signup-forks/describe`, 2 s, anything but a `200`
  a plain mail) and plants it in place of the backend's own `ForkSignup`, neither on an IO thread. A description runs on
  the `fork-descriptions` workers (4 threads, 4 more waiting at most), so a mail waits behind no plant and on at most
  one other description for a worker, and workers too full to take it mail plain at once. A fork sign-in owes its plant
  held by itself and makes it once before it answers, on the `sign-in-plants` workers (4 threads, 16 more waiting at
  most): the request waits on it 5 s at most. A `200` names the copy (`forkedTree`); anything else, or the deadline
  passing first, answers a plain sign-in and leaves the plant to the sweep, and workers too full to take it answer plain
  at once. Both pools are set in `main.cpp`;
- `CallSweep`, one a service, makes every due call each second from start, a restart's owed ones included, in lanes on
  threads of their own: `roadmap-calls` for the `PUT`s, revocations and fence releases, `roadmap-plants` for the plants,
  `roadmap-erasures` for the `DELETE`s, so a sign-out's revocation never waits behind a plant's 5 s or an erasure's
  30 s. `CallAttempts` makes each attempt, the sweep's and a sign-in's: it claims the call in one write, calls
  with the door's deadline (2 s, 5 s for a plant, 30 s for an erasure), and finishes it with the version it claimed. The
  sweep claims a due call over the version it read, which any claim since has moved; a sign-in claims its plant only
  while it is at version 0, which every claim moves past and owing it again keeps. An answer that ends a call deletes it
  once its follow-up ran; one that leaves it owed moves it by a wait from 1 s doubling to 5 min; a `400` of a `PUT`, a
  `DELETE` or a release parks it, reported, for an operator. One line an attempt,
  `roadmap call=<kind> answer=<status or fault> [code=<the service's code>] outcome=<done|acknowledged|owed|stopped>
  attempt=<n> <ms>ms`, names no id, name or secret; `acknowledged` is an ending that still waits for another service, and a
  `-moved` after an outcome says the row had moved since it was claimed, so nothing was written. A plant's `409` ends it at its code's level: `fork-failed` an error (a bug of
  ours), `source-moved` and `copy-gone` a warning (the person gets no copy), the rest info;
- a row of a kind this image does not call, one a later image owes and a rollback left, is left alone: each pass of
  `roadmap-calls` reports how many are due, once, and makes every other call;
- a stop runs in one order at the signal, on a thread of its own inside the stop's 5 s budget, while the server's loops
  still run to send what it answers. First the sweep and both pools take nothing more, and a job still queued answers
  plain without calling. Then the doors end every call in flight, within about 1 s (curl's progress poll). Then the
  sweep and both pools join. Every sign-in waiting on a plant is answered plain, and every call stays owed. A fork link
  waiting on its description goes on to its link and hands its plain mail to Resend. The mail is lost if Resend's loop
  stops before it leaves (`ResendClient::stop` does not wait for it), and the link's answer is lost if the mail answers
  after the loops stop, as a plain link's is. A link door still asking the footprint or the fence answers
  `503 unavailable` (`the roadmap service did not answer the fence: stopping`), and its link stays unspent; at the fence
  the account it links to is made if it was new, and the fence's release is owed again at once.

A parked call (`next_at_ms` null, `last_outcome` `400`) waits for an operator: mend what the service refused, then make
it due again, and the next pass calls it. An acknowledged call has a null `next_at_ms` too, and waits for another service's,
not for an operator:

```sh
psql "$DATABASE_URL" -c "select id, service, kind, attempts, last_outcome from owed_service_calls where next_at_ms is null and not acknowledged"
psql "$DATABASE_URL" -c "update owed_service_calls set next_at_ms = 0 where id = <id>"
```

With no service configured, nothing is owed and every credential goes at once, as before the services. A call owed while a
service was configured waits, with every row it marked, until its settings are set again, and an ending waits with it
whichever other services acknowledged theirs.

Nothing is owed to a service for what happened while its settings were unset: it never hears which accounts ended, nor which
names and answers about Echoes are new, and it would keep the ended accounts' data for good. So before setting them again,
empty its data and copy it again. Or keep its data and, as soon as the settings are set, owe it the erasure of every account
it holds and this database does not. A `users` table restored from a backup lacks accounts that still stand, and this would
erase them there, so read first how many there are, with `select count(*) from held where not exists (…)` as the last command:

```sh
psql "$SERVICE_DATABASE_URL" -tAc "select id from sync.accounts union select owner from sync.scopes" |
  psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c "create temp table held (id text)" -c "\copy held from pstdin" \
    -c "insert into owed_service_calls (service, kind, target, next_at_ms) select '<service>', 'erase-account', id, 0 from held where not exists (select 1 from users where users.id::text = held.id) on conflict do nothing"
```

Where a service is taken away for good, or its data given up, drop what it is owed and let the others' endings finish, with
the settings already gone. The sessions, keys and grants already revoked stay marked and unusable:

```sh
psql "$DATABASE_URL" -c "begin; delete from owed_service_calls where service = '<service>'; update owed_service_calls set acknowledged = false, next_at_ms = 0, version = version + 1 where acknowledged; commit"
```

A database an image before `owed_service_calls` served may hold calls in that image's table, `owed_roadmap_calls`. The
first start with roadmap configured moves them over as roadmap's, with their attempts and waits, before anything is owed;
a call owed in both keeps the body with the greater order.

Restoring a database, the platform's from a backup or into a new one, can move both order sequences back below orders
the service keeps: renames would then be dropped as older, and every link would fail on `409 fence-superseded`. Before
the backend starts on the restored database, read the greatest orders the service keeps, on its database:

```sh
psql "$ROADMAP_DATABASE_URL" -tAc "select coalesce(max(name_order), 0) from sync.accounts"
psql "$ROADMAP_DATABASE_URL" -tAc "select coalesce(max(fence_order), 0) from sync.account_fences"
```

and set each sequence past its value, never below its own `last_value`, on the platform's (`<names>` and `<fences>` are
the two numbers read):

```sh
psql "$DATABASE_URL" -c "select setval('roadmap_name_orders', greatest(<names> + 1, (select last_value from roadmap_name_orders)))"
psql "$DATABASE_URL" -c "select setval('roadmap_fence_orders', greatest(<fences> + 1, (select last_value from roadmap_fence_orders)))"
```

Production sets none of these while the services stand dark: with roadmap's two the backend would describe and plant every
fork at sign-up in the service's empty store, and owe it calls. The cut-over sets them: the `server` service takes
`ROADMAP_INTERNAL_URL: http://roadmap-internal:8087`, the service's alias on `internal-doors`, and the
`ROADMAP_INTERNAL_SECRET` the service already holds.

The switch turned on mid-life, at the cut-over, covers what is changed from that start alone: a credential ended before
it was deleted then and owes nothing; an account made or renamed before it owes no `PUT`, so the copy
(`copy-workflow`) carries every account's name; an account erased before it is gone here and was never at the service.
Turned off again, it leaves its marked rows unusable and its owed calls waiting. The same holds of gym's and journal's: each
one's copy carries the name of every account that stands then, a closed one still in its 30 days too, since only its
erasure will be owed; and journal's copy carries every recorded answer about Echoes with its `answeredAt`, which no call
sends again. Neither carries an account already erased or folded away, nor a credential that already ended. An ending owed
to another service and not yet over at that start is owed to the new one too.

An image older than the latest that owes a call kind is unsafe once the switch is on, so `cutover`, which sets the two
variables, moves `IMAGE_FLOOR` in `.github/workflows/deploy.yml` in the same change to that image, today the merge of
the footprint's fence, and no rollback reaches below it:
- an image before the calls reads no `revoked_ms`, so every marked session, key and grant would authenticate again;
- an image before the plant neither knows its kind nor drops owed plants at an erasure, so a plant left owed reaches an
  erased account, whose `500` keeps it owed for good; and with the switch on it plants through the backend's own
  `ForkSignup`, into the store nothing reads after the cut-over;
- an image before the fence calls no release, so an account a link fenced and then kept stays fenced, and owes a name
  with no order, which the service refuses `400`.

```sh
DATABASE_URL="postgresql:///windmill?host=/tmp" PORT=8088 \
  ROADMAP_INTERNAL_URL=http://127.0.0.1:8087 ROADMAP_INTERNAL_SECRET=dev-internal-secret ./build/windmill_server
psql "postgresql:///windmill?host=/tmp" -c 'select service, kind, attempts, next_at_ms, last_outcome, acknowledged from owed_service_calls'
```

### Stopping the sync engine for gym and journal

`WINDMILL_SYNC_STOPPED=1` stops this backend's sync engine for the day gym's and journal's data moves to their services
([gym-service.md](../docs/foundation/gym-service.md) §11, [journal-service.md](../docs/foundation/journal-service.md)
§11). Unset, the engine runs. Any other value refuses to start, so a value meant to stop it never leaves it running
unnoticed. So does a stop without gym's and journal's services both configured (`GYM_INTERNAL_URL` and `_SECRET`,
`JOURNAL_INTERNAL_URL` and `_SECRET`), naming the variables that are missing: a service without them would never be told
of an account erased while the engine is stopped, and would keep the copy it had already made of that person's data for
good. The stop takes effect at a start, and one warning says it stands (`sync engine: stopped`).

While it stands:

- `/v1/sync` and `/v1/sync/live`, `/v1/gym`, `/v1/journal`, `/v1/admin/journal` and the MCP path answer `503` with
  `Retry-After: 30` before the rate limits and before anything reads the caller's session. Under `/v1/sync` the body is the
  engine's own `unavailable` with `retryAfterMs`, which both the web and the iPhone wait out; the others carry a sentence
  and `code: unavailable`. A preflight is answered as ever.
- None of gym's or journal's background work runs: the nudge sweep, the echo sweep with its catch-ups, the live echo
  derivations with the page watcher and the feed that fill them, and the live sync sockets are not started. Gym has no
  worker of its own.
- Sign-in, the account, feedback, subscriptions, roadmap's own doors and every other sweep go on, the closed-account sweep
  among them, so an account whose 30 days end is still erased, here and at every configured service.

While gym's and journal's services are configured and not yet serving, a link that folds one account into another is
refused with "try again in a moment", since it needs their fences; a sign-in without a link asks them nothing.

### The subscription service

Run from `services/subscriptions/`, once its database exists (§2); it migrates the ledger before it
listens. `SUBSCRIPTIONS_APP_STORE_TEST_ROOT` makes its App Store notification door trust the test chain
beside Apple's root, so a notification `app_store_test_signer` signs is believed. The service refuses that
variable at start unless `SENTRY_ENVIRONMENT` is `local`, `development`, `test` or `ci`; without it the
door trusts Apple's root alone, as production does.

```sh
TOKEN=$(openssl rand -hex 32)
SUBSCRIPTIONS_PUBLIC_ADDRESS=127.0.0.1:8082 SUBSCRIPTIONS_INTERNAL_ADDRESS=127.0.0.1:8083 \
  SUBSCRIPTIONS_DATABASE_URL="postgresql:///windmill_subscriptions?host=/tmp&user=windmill_subscriptions" \
  SUBSCRIPTIONS_APP_STORE_TEST_ROOT=tests/fixtures/app_store/test-chain/root.cer \
  SUBSCRIPTIONS_INTERNAL_TOKEN="$TOKEN" SENTRY_ENVIRONMENT=local cargo run --bin subscriptions
```

`SUBSCRIPTIONS_INTERNAL_TOKEN` is the bearer secret of the backend's reads on the internal port; without it
they answer 401. The backend follows the feed with the same secret in its `.env` beside
`SUBSCRIPTIONS_INTERNAL_URL=http://127.0.0.1:8083`.

In a second terminal, from the same directory and with the same `TOKEN`, sign one of the example
notifications (`tests/fixtures/app_store/test-payloads/`) and post it as Apple does:

```sh
SIGNED=$(cargo run -q -p app_store_test_signer < tests/fixtures/app_store/test-payloads/started.json)
curl -s -w '%{http_code}\n' localhost:8082/v1/stores/app-store/notifications \
  -H 'content-type: application/json' -d "{\"signedPayload\":\"$SIGNED\"}"              # 200
psql -h /tmp -U windmill_subscriptions windmill_subscriptions \
  -c 'select environment, outcome from inbox' -c 'select seq, type from events order by seq'
```

The inbox holds the notification `applied`, and the events are `started`, `bound` and `period_recorded`,
which the feed serves to the bearer, and the public port does not:

```sh
curl -s "localhost:8083/internal/v1/feed?after=0&limit=500" -H "authorization: Bearer $TOKEN"
curl -s -o /dev/null -w '%{http_code}\n' "localhost:8082/internal/v1/feed?after=0&limit=500"   # 404
```

The same `SIGNED` posted again answers 200 and adds nothing; a service started without
`SUBSCRIPTIONS_APP_STORE_TEST_ROOT` answers it `400 {"error":"refused"}` and keeps nothing, and its
`store.notification` line says `untrusted_chain`. Each delivery writes one such line to the service's
stdout, and the sweep one `sweep.inbox` line a minute
([ARCHITECTURE.md](../services/subscriptions/ARCHITECTURE.md#the-app-store-notification-door)). Locally
the service is reached directly; in production Caddy lets only Apple's subnet reach the door. Stop the
service by its ports.

#### A claim and a refresh

The claim door and the refresh take the subscription's state from the App Store Server API, so they need
an in-app purchase key and an Apple to call; without the key they answer `503
{"code":"store_api_unavailable"}`. Locally the run serves Apple itself: a directory holding the status
Get All Subscription Statuses answers, signed under the test chain, which `SUBSCRIPTIONS_APP_STORE_API_TEST_URL`
names (refused outside `local`, `development`, `test` and `ci`), and any P-256 key, since that Apple checks
no token. Sign the status first, so the notification posted after it is the newer statement. In a third
terminal, from `services/subscriptions/`:

```sh
APPLE=$(mktemp -d) && mkdir -p "$APPLE/inApps/v1/subscriptions"
jq 'del(.statusResponse.data[0].lastTransactions[0][].appAccountToken?)' \
  tests/fixtures/app_store/test-payloads/subscription-status.json \
  | cargo run -q -p app_store_test_signer > "$APPLE/inApps/v1/subscriptions/2000000000000001"
python3 -m http.server 8084 --bind 127.0.0.1 --directory "$APPLE"
```

Start the service as above with the key and that Apple beside the other variables:

```sh
SUBSCRIPTIONS_PUBLIC_ADDRESS=127.0.0.1:8082 SUBSCRIPTIONS_INTERNAL_ADDRESS=127.0.0.1:8083 \
  SUBSCRIPTIONS_DATABASE_URL="postgresql:///windmill_subscriptions?host=/tmp&user=windmill_subscriptions" \
  SUBSCRIPTIONS_APP_STORE_TEST_ROOT=tests/fixtures/app_store/test-chain/root.cer \
  SUBSCRIPTIONS_APP_STORE_API_ISSUER_ID=local SUBSCRIPTIONS_APP_STORE_API_KEY_ID=local \
  SUBSCRIPTIONS_APP_STORE_API_PRIVATE_KEY="$(openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256)" \
  SUBSCRIPTIONS_APP_STORE_API_TEST_URL=http://127.0.0.1:8084 \
  SUBSCRIPTIONS_INTERNAL_TOKEN="$TOKEN" SENTRY_ENVIRONMENT=local cargo run --bin subscriptions
```

Post the purchase without its hint, then claim it for an account, as the backend does for the phone that
bought it:

```sh
SIGNED=$(jq 'del(.notification.data[].appAccountToken?)' tests/fixtures/app_store/test-payloads/started.json \
  | cargo run -q -p app_store_test_signer)
curl -s localhost:8082/v1/stores/app-store/notifications -H 'content-type: application/json' \
  -d "{\"signedPayload\":\"$SIGNED\"}"
TRANSACTION=$(jq 'del(.transaction.appAccountToken)' tests/fixtures/app_store/test-payloads/purchase-transaction.json \
  | cargo run -q -p app_store_test_signer)
ACCOUNT=$(uuidgen | tr A-Z a-z)
curl -s localhost:8083/internal/v1/app-store/claims -H "authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' -d "{\"accountId\":\"$ACCOUNT\",\"signedTransaction\":\"$TRANSACTION\"}"
```

It answers `{"seq":4,"entitlement":…}`: the feed holds `started` and `period_recorded` under no account, then
`bound` and `period_recorded` under `ACCOUNT`, and `store_hints` the account owed to Apple. The same claim
again answers the same `seq` and records nothing; another account's answers `409
{"code":"bound_to_another_account"}`. The sweep tries the owed hint each minute; this Apple answers its
`PUT` with 501, so the hint stays owed and each try logs `store.hint` `write_failed` `api_server_error`. A refresh
of the subscription, its id the feed's `subscriptionId`, pulls the same status again and answers its newest
`seq`:

```sh
curl -s -X POST "localhost:8083/internal/v1/subscriptions/$SUBSCRIPTION_ID/refresh" -H "authorization: Bearer $TOKEN"
```

Each claim and refresh writes one `store.claim` or `store.refresh` line
([ARCHITECTURE.md](../services/subscriptions/ARCHITECTURE.md#the-claim-and-refresh-doors)).

#### A claim through the backend

A phone claims through the backend, never the internal port: the backend forwards the signed transaction
under the account its session names and answers from its copy once the follower has brought it there
([subscriptions.md](../docs/foundation/subscriptions.md) §5.3). With the service running with its key and
Apple as above and the purchase posted without its hint, start the backend beside it in place of the
internal claim. The test signer signs in sandbox, which counts for every account (§6.2). From `backend/`, on a database
`db/schema.sql` built (§2):

```sh
SUBSCRIPTIONS_INTERNAL_URL=http://127.0.0.1:8083 SUBSCRIPTIONS_INTERNAL_TOKEN="$TOKEN" \
  WINDMILL_HOST=127.0.0.1 PORT=8088 ./build/windmill_server
```

Sign `ios-dev@example.com` in with a code as [the engine server](#engine-server-for-the-ios-simulator) does,
its `session` being `SESSION`, and claim the same `TRANSACTION`:

```sh
curl -s localhost:8088/v1/subscription/app-store/claims -H "authorization: Bearer $SESSION" \
  -H 'content-type: application/json' -d "{\"signedTransaction\":\"$TRANSACTION\"}"
curl -s localhost:8088/v1/subscription -H "authorization: Bearer $SESSION"
```

The claim answers 200 with the account's `SubscriptionResponse`, `windmillOne` true in `sandbox`, and
`GET /v1/subscription` answers the same; it answers 202 instead when the follower has not brought the copy to the
claim within 5 s. The same claim again answers alike; another account's answers
`409 {"code":"bound_to_another_account"}`, a caller with no session 401, a body that holds no compact JWS
`400 {"code":"invalid_transaction"}`, and a service without its key, a service that is down or a backend with the
follower off `503 {"code":"subscriptions_unavailable"}`. Each claim writes one `subscription.claim` line
([OBSERVABILITY.md](OBSERVABILITY.md)).

#### An erasure

The backend's erasure of a finally closed account owes the service the unbind of everything the account held
([subscriptions.md](../docs/foundation/subscriptions.md) §6.4). The service's door takes it directly too, and
answers 204 the first time and every time after:

```sh
curl -s -o /dev/null -w '%{http_code}\n' -X DELETE "localhost:8083/internal/v1/accounts/$ACCOUNT" \
  -H "authorization: Bearer $TOKEN"                                                                   # 204
psql -h /tmp -U windmill_subscriptions windmill_subscriptions \
  -c 'select account_id is null as unbound from subscriptions' -c 'select left_with_no_one from periods'
```

The feed ends with `unbound` under the account, its entitlement holding nothing, and the periods it paid for stay
with no one. Each call writes one `account.unbind` line. A backend that erases the account while the service is down
keeps the unbind in `owed_subscription_unbinds` and its sweep tries it again, a minute or two later at first
(`subscription.unbind`, [OBSERVABILITY.md](OBSERVABILITY.md)).

### Engine server for the iOS simulator

Run from `backend/`. This serves `windmill_server` on an isolated local database, and the simulator
reaches it at `http://127.0.0.1:<port>`; choose the port with `WM_ENGINE_PORT`. The probe product and
its dev endpoints are absent from this server.

```sh
WM_ENGINE_DB=wm_ios_engine
WM_ENGINE_PORT=8088
createdb -h /tmp "$WM_ENGINE_DB"
export DATABASE_URL="postgresql:///$WM_ENGINE_DB?host=/tmp"
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f db/schema.sql
RESEND_API_KEY= JOURNAL_EMBEDDER_URL= \
  WINDMILL_HOST=127.0.0.1 WINDMILL_APP_URL="http://127.0.0.1:$WM_ENGINE_PORT" \
  PORT="$WM_ENGINE_PORT" ./build/windmill_server
```

In a second terminal, seed a development code using the direct-database path, then verify through
the normal app door. No Resend request or mail is needed. Repeat the SQL to issue a fresh code after
the single-use credential expires or is consumed. Set the same database and port as above.

```sh
WM_ENGINE_DB=wm_ios_engine
WM_ENGINE_PORT=8088
export DATABASE_URL="postgresql:///$WM_ENGINE_DB?host=/tmp"
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 <<'SQL'
insert into magic_links(token_hash,code_hash,email,created_ms,expires_ms)
  select encode(sha256(convert_to(gen_random_uuid()::text,'UTF8')),'hex'),
    encode(sha256(convert_to('483201','UTF8')),'hex'),'ios-dev@example.com',
    (extract(epoch from clock_timestamp())*1000)::bigint,
    (extract(epoch from clock_timestamp())*1000)::bigint+900000;
SQL
curl -sS "http://127.0.0.1:$WM_ENGINE_PORT/v1/auth/verify-code" \
  -H 'Content-Type: application/json' \
  -d '{"email":"ios-dev@example.com","code":"483201","sessionTransport":"bearer"}'
```

The code sign-in creates the account on first use. The response's `session` is the bearer secret and
`user.id` is the engine account. The app stores the secret in its Keychain and sends
`Authorization: Bearer <session>` with `Sync-Schema: <version>`, its registry's version, on hello, push
and pull; live uses `/v1/sync/live?schema=<version>`. Existing web and Android callers omit `sessionTransport` and
receive their existing bodies. Read [AUTH.md](AUTH.md) for native Apple configuration and its
identity-token/nonce exchange.

#### A server that requires an update (426)

Hello, push, pull and the live upgrade answer `426 upgrade-required` to a registry version below the
server's minimum. `SyncApi` takes that minimum from the `minVersion` of the composed
registries embedded at build time; no environment variable changes it. To drive the app's update
path, build a second binary from a copy of the contract whose composed registries all stand one version
ahead, with `minVersion` equal to `version`:

```sh
WM_426_CONTRACT=$(mktemp -d)/api-contract
cp -R ../packages/api-contract "$WM_426_CONTRACT"
python3 - "$WM_426_CONTRACT/sync" <<'PY'
import json, sys
for name in json.load(open(sys.argv[1] + "/composition.json"))["registries"]:
    path = f"{sys.argv[1]}/{name}"
    with open(path) as file:
        registry = json.load(file)
    registry["version"] = registry["minVersion"] = registry["version"] + 1
    with open(path, "w") as file:
        json.dump(registry, file, indent=2)
PY
cmake -S . -B build-426 -DWM_API_CONTRACT_DIR="$WM_426_CONTRACT"
cmake --build build-426 --target windmill_server
```

Stop the engine server by its port and serve `./build-426/windmill_server` with the same command and
database. The copied registries now require version 16; the app's version 15 is refused:

```sh
curl -si "http://127.0.0.1:$WM_ENGINE_PORT/v1/sync/hello" -H 'Sync-Schema: 15'
# HTTP/1.1 426 Upgrade Required … {"epoch":"…","error":"upgrade-required","serverTime":…}
```

Serving `./build/windmill_server` again lowers the minimum. An engine that has seen the 426 stops
syncing for the rest of its process, so the app syncs again once it relaunches.

After the simulator run, stop the listener by its chosen port and remove the local database:

```sh
WM_ENGINE_PID=$(lsof -tiTCP:"$WM_ENGINE_PORT" -sTCP:LISTEN)
if [ -n "$WM_ENGINE_PID" ]; then kill $WM_ENGINE_PID; fi
dropdb -h /tmp "$WM_ENGINE_DB"
```

## 5. Exercise it

You need a session first. Signing in through the web app needs a working `RESEND_API_KEY`: without
it `POST /v1/auth/magic-link` answers `502`. On a bare machine, mint the session by hand —
`sessions.token_hash` is the hex SHA-256 of the cookie value:

```sh
psql windmill -c "insert into users (id, email, name) values (gen_random_uuid(), 'you@example.com', 'You') on conflict (email) do nothing"
HASH=$(printf %s localdev | shasum -a 256 | cut -d' ' -f1)
psql windmill -c "insert into sessions (token_hash, user_id, expires_ms) select '$HASH', id, 99999999999999 from users where email='you@example.com'"
```

Then every call carries `-b wm_session=localdev`. A roadmap is planted through the sync engine, as the web app plants
one, or through MCP, as an agent does (`WINDMILL_MCP_TOKEN` acts as `WINDMILL_MCP_USER`, `.env.example`):

```sh
curl -b wm_session=localdev localhost:8088/v1/me                    # -> { "user": { … } }
SESSION=$(curl -si localhost:8088/mcp -H 'Authorization: Bearer devtoken' -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"curl","version":"0"}}}' \
  | awk -F': ' 'tolower($1)=="mcp-session-id" {print $2}' | tr -d '\r')
curl -s localhost:8088/mcp -H 'Authorization: Bearer devtoken' -H 'content-type: application/json' -H "Mcp-Session-Id: $SESSION" \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"roadmap_create_tree","arguments":{"title":"Demo"}}}'
                                                                     # -> … "treeId": "t_…" …
curl -b wm_session=localdev localhost:8088/v1/trees/$TREE/progress  # $TREE the id it answered -> { "marks": [], "subtrees": [] }
```

A new roadmap is `private`, so the same read without the cookie answers `404 no such tree` — byte-identical to a
roadmap that does not exist, deliberately.

## 6. Point the frontend at it

Nothing to swap. `HttpTreeRepository` takes its base URL from `web/src/products/roadmap/rails.js`, which
falls back to `web/src/shell/apiBase.js`'s, `http://localhost:8088` outside a production build. Run the server on `:8088`, then
`cd ../web && npm run dev`. `VITE_API_BASE_URL` overrides.

## 7. Tests

```sh
cmake --build build -j8
ctest --test-dir build --output-on-failure       # six C++ suites and seventeen script checks
ctest --test-dir build -V                        # …and their summary lines
```

`domain`, `mcp`, `sync`, `adapters`, `period_grants` and `carried_answer` are the C++ suites; `carried_answer` runs
in a process of its own because its last case stops the framework. `one_definition` checks that no two files of
`platform/` and `products/` define a class or struct under one qualified name: every binary links them all, and the
linker would keep one copy of the inline code the two share. `log_sources` checks that every file of them that writes a
`LOG_` line is one `privacySafeLogBody` keeps the lines of, and that it names no other: a line from a file it does not
name reaches the log and Sentry Logs as `framework diagnostic suppressed`. `sync_composition` checks that the manifest
and explicit server bindings name the same registries without duplicates. `deploy` checks that the production
Caddyfile forwards every credential line as received, `deploy_stop_grace` that the time the compose
file gives the server to stop covers the server's own deadline and exit flush, `deploy_production` runs
`deploy/deploy-production.sh` against a modeled Docker host, `auth_differential` tests the
authentication differential's comparator (`test/e2e/README.md`), `gym_http` runs the unit
tests of the gym HTTP compatibility helper (`gym_http_test.py`), and
`log_lifecycle` drives the log shutdown of a process that logs as a tool process does (`windmill_log_lifecycle_probe`,
an MCP stdio loop whose one tool refuses) at stdin EOF, on a fatal signal and with stalled
stderr. `sync_epoch` checks the restore tool's refusals and bounded logging; under `WM_PG_TEST` it also
checks committed rotation, concurrent retries, rollback and lock timeouts using `psql`.
`server_stop` runs only under `WM_PG_TEST`: it starts `windmill_server` on a free port over
`DATABASE_URL` and tells it to stop — with a write of roadmap's door still running, with a second request read
behind one being served and with a sync pull a worker answers late — and checks its exit code, the deadline it exits by, what landed
after the signal and its log. `retired_routes` runs only under `WM_PG_TEST`: it starts `windmill_server` over
`DATABASE_URL` and asks every route of roadmap's own sync, `/v1/socket`'s upgrade and a plain GET of it, and the
routes the move keeps, with a body none can parse: each of the former, signed out and signed in, answers 410
`client-update-required` with the CORS headers an allow-listed origin reads, logged once under its static operation in a
line that names no tree, session or body, and none of the kept routes answers 410. It asks the backend's AI allowance
read, `GET /v1/ai/allowance`, the same way: each answers 410 with one WARN completion and one WARN access line.
`internal_listener` runs only under `WM_PG_TEST`: it starts `windmill_server` with its internal listener at
`localhost:<port>` and asks both listeners. A door's request without the secret, a CORS preflight included, answers
`401` with no CORS header and no write line; the public listener answers `404` to every door and `/health`, however the
path is spelled; the internal one answers `404` to `GET /v1/me` and to the sync socket's upgrade; one resolution and one
replica report land, and a report for a gone session logs below WARN. No line names the session, its id, the replica or
the secret. With three services' secrets, each opens its own replica door and no other's, and journal's alone the pass door.
`service_calls` runs only under `WM_PG_TEST`: it starts `windmill_server` with `ROADMAP_INTERNAL_URL` naming a played
roadmap service on loopback and signs a session out. The session reads as gone at once and stays in its row, revoked;
the service is asked to revoke it with `ROADMAP_INTERNAL_SECRET` and the session's id and answers `503`, so the call
stays owed across a restart; the restarted server asks again, the service answers `204`, and the row goes. A sign-up
through a fork link owes its plant: the service answers `503`, so the sign-in answers plainly and the plant stays owed
across a restart; the restarted server plants it with the same body once the service answers `200`, the row goes, and a
second follow of the fork answers with the copy. One line an attempt names the call's kind, the answer and the outcome,
and no line names the session, its id, the link, the source, the copy or the secret.
A link asks `POST …/fence`, a refused one's `DELETE …/fence` arrives, and each name's `order` outranks the last. With
gym's and journal's services beside roadmap's, a sign-out is asked of each under its own secret, and the session goes once
the last has acknowledged it.
`service_settings` starts `windmill_server` with half a service, two equal secrets or an address with no secret, over a
database nobody answers at: it exits 1 with one line naming the variables and never a value. Under `WM_PG_TEST` it also
starts it with no service, with roadmap's alone and with all three, and with the sync engine stopped: gym's, journal's and
MCP's doors and the live socket's upgrade answer `503`, none of their background work starts, and a person signs in, reads
the gallery and closes the account.
`apple_settings` starts `windmill_server` with Sign in with Apple's settings malformed, over a database nobody answers
at: it exits 1 with one line naming the variable (`AUTH.md`, Apple's tokens). Under `WM_PG_TEST` it also starts it over
`DATABASE_URL` with them unset or in part: it serves, and one line says which setting is unset. Its output never carries
a value. `subtree_inventory` checks the subtree inventory tool's refusals; under `WM_PG_TEST` it builds
databases of its own beside `DATABASE_URL`'s, which the role must be allowed to create, and checks the
counts the tool prints, that they name no roadmap or account, that the tool writes nothing, and that it fails saying so
when stdout takes nothing. `roadmap_seed_demo` checks the demo seeder's refusals; under `WM_PG_TEST`
it builds databases of its own beside `DATABASE_URL`'s from `db/schema.sql` and seeds the demo on them: what it adopts, a
second run that writes nothing, and a database with no demo rows (`products/roadmap/adoption/README.md`).

Each binary ends with one line — `N/M cases passed, X stopped before the end, Y skipped, Z
assertion(s) failed`. *Stopped before the end* counts cases a failing `REQUIRE` cut short; *skipped*
counts cases the environment could not run, never folded into the passed count. A case that takes
the process down is named (`*** CRASHED mid-case … ***`) and re-raised, so the exit status is honest.

The Postgres integration cases run only under `WM_PG_TEST` and require two fresh throwaway databases,
each built by `db/schema.sql`. `DATABASE_URL` holds it alone. `WM_SYNC_DATABASE_URL` also holds
`db/probe.sql`: the `sync` suite runs there, and so does every gym case in `mcp` and `adapters` that
writes through `GymDoor` (`test/products/gym/sync/GymDoorFixture.h`). The gym HTTP
and MCP cases that only read run over a read-only fake store (`test/products/gym/Fakes.h`). The sync
suite wipes sync, probe, gym and journal data as it replays the corpus, store and concurrency cases;
run these binaries serially. Create the test databases explicitly as UTF-8; the Unicode contract
cases must not inherit a SQL_ASCII maintenance database.

```sh
createdb -h /tmp --template=template0 --encoding=UTF8 wm_rest_test
createdb -h /tmp --template=template0 --encoding=UTF8 wm_sync_test
psql -h /tmp -d wm_rest_test -v ON_ERROR_STOP=1 -f db/schema.sql
psql -h /tmp -d wm_sync_test -v ON_ERROR_STOP=1 -f db/schema.sql -f db/probe.sql
WM_PG_TEST=1 DATABASE_URL="postgresql:///wm_rest_test?host=/tmp" \
  WM_SYNC_DATABASE_URL="postgresql:///wm_sync_test?host=/tmp" \
  ctest --test-dir build -R '^(domain|sync|adapters|period_grants|mcp|sync_epoch|subtree_inventory|roadmap_seed_demo|server_stop|retired_routes|internal_listener|service_calls|service_settings|apple_settings)$' -V
```

`period_grants` follows feed pages into `period_grants`, drives the grant sweep through
outages, lost answers, restores and erasures in flight, and checks what `period_grants` and the AI service's ledger come
to. Its sweep brings a model of the AI service's ledger along (`test/platform/subscriptions/PgPeriodGrantsTest.cpp`).
Where `WM_AI_GRANTS_URL` names the internal listener of a running `windmill-ai`, it brings that service's own ledger
instead: through the backend's client of its grants door under `WM_AI_FUNDING_SECRET`, reading and restoring the
service's grants in `WM_AI_DATABASE_URL`, and emptying them as each case begins. A database that has served any AI call
fails every case instead of being emptied. `test/platform/subscriptions/with_windmill_ai.py` starts a `windmill-ai`
built from `services/ai` (its `RUNBOOK.md`) on a database of its own, hands a command those three, and stops it; the
service migrates the empty database as it starts:

```sh
(cd ../services/ai && cargo build --locked --bin windmill-ai)
createdb -h /tmp windmill_ai_grants_test
WM_PG_TEST=1 DATABASE_URL="postgresql:///wm_rest_test?host=/tmp" \
  python3 test/platform/subscriptions/with_windmill_ai.py --binary ../services/ai/target/debug/windmill-ai \
    --database 'postgresql:///windmill_ai_grants_test?host=/tmp' -- build/windmill_period_grants_tests
```

`windmill_server_probe` is `windmill_server` with the sync engine mounted over the probe product
instead of the product composition, for the throwaway sync database only; it refuses to start where
`WINDMILL_APP_URL` is https. It also mounts the dev stack's endpoints
(`products/probe/adapters/http/DevApi.h`), which native end-to-end runs drive:

- `POST /v1/dev/sign-in` `{"email"}` → `{"account", "token"}`: finds or creates the account and mints a
  new session with no mail. The token works as `Authorization: Bearer` wherever the `wm_session` cookie
  does, the `/v1/sync/live` upgrade included, and `POST /v1/auth/logout` with it revokes it.
- `POST /v1/dev/sync/epoch` → `{"epoch"}`: regenerates `sync_meta.epoch` as a restore would. Hello, push,
  pull and live frames carry the new one at once; the schema refusals (400, 426) and every 503
  keep the epoch read at boot until the process restarts.

`test/e2e/sync_probe.sh` drives it over HTTP, with the session cookie scoped to `Domain=sync-probe.test` so
a sign-in shows both of the cookie's scopes. The server refuses a `Domain` with no registrable domain, such
as `localhost` (`AUTH.md`), so the script reaches it as that dotted host through `curl --resolve`; every
other local run keeps the cookie host-only:

```sh
DATABASE_URL="postgresql:///wm_sync_test?host=/tmp" PORT=8089 WINDMILL_COOKIE_DOMAIN=sync-probe.test ./build/windmill_server_probe &
WM_E2E_DB=wm_sync_test PORT=8089 bash test/e2e/sync_probe.sh
```

`test/e2e/deployment_conformance.mjs` checks what engine.md asks of a deployment against the same server:
over raw HTTP/1.1 to it directly, then through the production edge, `deploy/Caddyfile` in Caddy's own
image with only its upstream pointed at the server. It rewrites the corpus's sessions in the database,
needs Docker and curl, and checks the Caddyfile first (the `deploy` test).

- **§9.1 Credentials.** It replays `envelope/credentials.json` on hello, pull, push and the live socket,
  through the edge over HTTP/1.1 and HTTP/2. Over HTTP/1.1 each runs on a connection of its own, then
  hello, pull and push all on one keep-alive connection, then all pipelined at once. A live socket is
  judged by the `as` of the frame a `sub` for a missing tree answers. A request that is not valid HTTP
  may be refused before the origin reads it, never served: the vector that spells `Cookie` with a Kelvin
  sign, and over HTTP/2 one whose value ends in space or tab (RFC 9113 §8.2.1); only a bare `400` or a
  reset stream counts as that refusal. The run says so when the edge offers no HTTP/2 extended CONNECT
  (RFC 8441), so that the live socket goes over HTTP/1.1 alone.
- **§6.8 The idle live socket.** A socket to the server and one through the edge say nothing for
  `LIVE_PING_MS + LIVE_PONG_MS` (35 s) and a second more, and must still be open and answer a `ping`
  with `pong` within a second. The server's idle limit (60 s, `kIdleConnectionLimit` in
  `platform/adapters/http/ReplyWait.h`) is longer, and the production Caddyfile sets no `stream_timeout`, so
  neither needs a setting for it.

```sh
WM_E2E_DB=wm_sync_test PORT=8089 EDGE_PORT=8443 node test/e2e/deployment_conformance.mjs
```

After stopping the probe server and finishing verification, remove the throwaway databases:

```sh
dropdb -h /tmp wm_rest_test
dropdb -h /tmp wm_sync_test
```

The Docker build's `test` stage runs `ctest` with no database beside it, so its Postgres cases skip. Backend CI's
`postgres` job runs them over the builder stage the `build` job compiled: the `domain`, `mcp`, `sync`, `adapters`,
`period_grants`, `sync_epoch`, `subtree_inventory`, `roadmap_seed_demo`, `retired_routes`, `internal_listener`, `service_calls`, `service_settings`, `server_stop` and `apple_settings` tests under `WM_PG_TEST`, dealt
over three runners because the suites share tables, each against a Postgres 16 service of its own with the same
two-database setup above (`windmill_test` for `DATABASE_URL`, `windmill_sync_test` for `WM_SYNC_DATABASE_URL`). Its
`e2e` job serves the stage's own `windmill_server_probe` on a sync database and runs
`test/e2e/deployment_conformance.mjs` against it, and serves `windmill_server` on a third database holding
`db/schema.sql` alone, where `WM_E2E_CATALOG=products` runs the same direct and edge suite over the product
composition's catalog and its three product scopes. On that runner itself, `test/deploy/schema_reapplication_test.py` checks that re-applying `db/schema.sql`, as
every deploy does, changes nothing, and that repeated application removes retired cutover storage and the retired tree
columns, and blanks every address a session row stored, while preserving the rest of the live rows. Its `period-grants-on-windmill-ai` job builds `windmill-ai` from the commit's
`services/ai` and runs the stage's `period_grants` suite against it through `with_windmill_ai.py`, the service on a
database of its own beside the backend's.

The domain suite's pattern fuzz matches the sync registry's `Pattern` against the JS reference
(`packages/api-contract/sync/reference/core/registry.js`) on patterns and values the reference
generates and answers. It runs only when `WM_PATTERN_CASES` names a case file; the `postgres` job
generates one for a fresh seed on every run, and `--seed <n>` replays one:

```sh
node test/platform/domain/sync/reference_pattern_cases.mjs > /tmp/pattern-cases.json
WM_PATTERN_CASES=/tmp/pattern-cases.json ctest --test-dir build -R domain -V
```

## Model calls in tests

Tests and automation must not call a real LLM. The backend calls no provider; its clients of the AI service are tested
against a loopback service that answers scripted replies (`test/platform/ai_service/`), without credentials.

## API contracts

[The roadmap spec](SPEC.md) documents the tree HTTP surface. Journal and gym keep
contracts in their [journal](products/journal/ARCHITECTURE.md) and
[gym](products/gym/ARCHITECTURE.md) architecture documents; each product's `routes.cpp` registers its
current endpoints.
