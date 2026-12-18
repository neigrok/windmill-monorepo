# Operating the roadmap service

The [architecture](ARCHITECTURE.md) describes the crates; the [specification](../../docs/foundation/roadmap-service.md)
the doors, the store and the cut-over. The service is not deployed yet: its compose service, Caddy block and
database come with the deployment, and this runbook grows with them.

Never paste a session token, a cookie, `ROADMAP_PLATFORM_SECRET`, `ROADMAP_INTERNAL_SECRET` or a client's address
into tickets, chat or logs. The service's own lines name none of them, nor any roadmap text.

## Build and local checks

From `services/roadmap`:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The functional tests in `tests/api` need a PostgreSQL they may create databases beside, and are ignored
without one. Each creates `roadmap_pg_test_<test>_<pid>` and drops it, even when it fails:

```sh
docker run -d --name roadmap-test-pg -e POSTGRES_PASSWORD=ci -p 127.0.0.1:55432:5432 postgres:16
ROADMAP_TEST_DATABASE_URL=postgresql://postgres:ci@127.0.0.1:55432/postgres cargo test --locked
docker rm -f roadmap-test-pg
```

The image builds from the repository root, with the sync-server library and the contract as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context contract=packages/api-contract -t windmill-roadmap services/roadmap
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `ROADMAP_DATABASE_URL` | required | `postgres://` or `postgresql://` URL of the service's database. Never a pooler that pools by transaction: the store's claim is its session's |
| `ROADMAP_PUBLIC_ADDRESS` | `0.0.0.0:8086` | the public listener, which only Caddy reaches |
| `ROADMAP_INTERNAL_ADDRESS` | `0.0.0.0:8087` | the internal listener, on the `internal-doors` network only |
| `ROADMAP_ENGINE_CONNECTIONS` | `8` | the engine's pool, one worker for each connection |
| `ROADMAP_DOOR_CONNECTIONS` | `4` | the pool of hello and the doors' own reads |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `WINDMILL_API_URL` | required | the C++ backend's public origin, which issues MCP's OAuth tokens: `/roadmap/mcp`'s protected-resource metadata names it as the authorization server and its resource as `<this>/roadmap/mcp` |
| `WINDMILL_MCP_ALLOWED_ORIGINS` | none | the browser origins that may read `/roadmap/mcp`'s answers and its `Mcp-Session-Id`, comma-separated, or `*` for any; never with cookies, as MCP's credentials are bearers |
| `ROADMAP_PLATFORM_URL` | required | the C++ backend's internal listener, such as `http://server:8081`, where credentials resolve |
| `ROADMAP_PLATFORM_SECRET` | required | the shared secret the C++ internal doors take, sent as `Authorization: Bearer` |
| `ROADMAP_INTERNAL_SECRET` | required | the shared secret this service's internal doors take from the C++ backend, as `Authorization: Bearer`; `/health` takes none |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

A variable the service cannot start by stops it before it listens: the process prints one line to stderr,
`windmill-roadmap: <variable> <what it must hold>`, and exits `1`. A value that is not UTF-8 is refused the
same way, never read altered. The platform's door is not asked at start; a platform URL it cannot reach shows
first as `503`s once the doors are bound.

The service holds at most 13 connections: the two pools and the session of the store's claim.

## Start and stop

The binary, in order: reads its config; builds its client of the platform's doors; migrates the `sync` schema,
waiting for any other migration; creates the store under an epoch the database draws where it holds none
(`"the store is created under a fresh epoch"`); takes the store's claim, waiting `LOCK_TIMEOUT` for a tool that
has it; binds both listeners; and logs `"the service serves"`. A step that fails logs `"the service did not
start"` with its error at `ERROR`, prints `windmill-roadmap: <the error>` to stderr and exits `1`. `SIGTERM` or
`SIGINT` during the start stops it there, `"the service stops before it serves"`, and exits `0`.

It serves until `SIGTERM` or `SIGINT`, or until its claim is lost: the claim is confirmed every 5 s, and a
claim whose session the database ended stops the service: one `ERROR` line, `"the service stops"` with `"the
service's claim on the store was lost: …"`, the same words on stderr, and exit `1`, so the container restarts
and claims the store again. A listener that ends or panics stops it the same way, named. Stopping, it accepts
nothing new, gives the public listener's requests `Connections::STOP` (5 s) to be answered, gives the claim up
and logs `"the service stopped"`; told to stop, it then exits `0`.

While it serves, a tool that takes the store whole (`sync-epoch rotate`, `sync-visibility rebuild`, an import
or a pending migration) answers that a service has the store: stop the service first.

## Health

```sh
curl -fsS http://127.0.0.1:8087/health
```

`200 {"status":"ready"}` while the database answers within 1 s, `503 {"status":"unavailable"}` otherwise, each
with a `roadmap.internal.health` line naming its outcome and `micros`. The image's health check reads it.

## The internal doors

The C++ backend calls them on the internal listener, each with `Authorization: Bearer $ROADMAP_INTERNAL_SECRET`
(roadmap-service.md §8.5 holds their wire):

```sh
curl -fsS -X PUT -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"name": "John Doe"}' http://127.0.0.1:8087/internal/accounts/<account>
curl -fsS -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/accounts/<account>/footprint
curl -fsS -X DELETE -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/accounts/<account>
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/credentials/<id>/revoke
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"source": "<tree>"}' http://127.0.0.1:8087/internal/signup-forks/describe
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"source": "<tree>", "account": "<account>"}' http://127.0.0.1:8087/internal/signup-forks
```

- `PUT` keeps the name a tree page's header shows, `204`; `410` for an erased account.
- `GET …/footprint` answers `{"holds":true}` while the engine holds anything of the account: a scope, alive or dead,
  a replica or a request.
- `DELETE` erases the account for good, the library's rows and roadmap's own (activity, forks, listings, refreshes)
  in the same commits, closes its live sockets, and answers `204`, again for an account already erased. One erasure
  of an account runs at a time; another waits for it. A `503` or `500` may have come before anything was erased or
  partway through; either way the next call goes on from what is left, and calling it again by hand is safe.
- `POST …/revoke` drops every cached resolution naming the credential and closes the live sockets of a session of
  that id, then answers `204`, also for an id nothing names.
- `POST /internal/signup-forks/describe` answers the source's `{"title", "meta"}`, `404` `no-source` where it is no
  open root. `POST /internal/signup-forks` plants the fork keyed `signup-<source>` and answers `{"tree"}`, the same
  copy each time. It answers `503` `busy` while the same plant still runs; after a later admit failed, or the
  service stopped under a plant, it answers so until the request's lease passes (60 s), and the same plant then
  resumes from what landed. A plant cut short leaves the copies' `tree` rows, which no list shows until it ends.
  If the source changed before the plant was sent again, the resend kills those copies and answers `409`
  `source-moved`, then the same each time: the account holds no copy, and nothing is left to mend. If the account
  deleted its copy first, the resend answers `409` `copy-gone`, then the same each time.
- A plant whose request stored an answer that is no plant outcome answers `409` `fork-failed` each time, and logs
  once per send at `ERROR` with outcome `failed`, naming the request and the code it stored. It is a bug of ours:
  the request's stored answer never changes, so report it rather than resending.

Every failure answers `{"code", "error"}`, a `401` included; the sentence of a `503`, a `500` or a `fork-failed`
never says what failed, which the log line does. Each answer leaves one `roadmap.internal.<door>` line (`put_account`, `erase_account`,
`account_footprint`, `revoke_credential`, `describe_signup_fork`, `plant_signup_fork`) with its `outcome` (`ok`,
`refused`, `failed`, `transient` or `fault`, a failure and a fault at `ERROR`), its `status` and `micros`. A request without the secret, or
with another, is answered `401` and leaves a `roadmap.internal.secret` line: on the `internal-doors` network that
means the two services hold different secrets.

## The public layer

Every public answer carries `Vary: Origin`, and a listed origin's also `Access-Control-Allow-Origin` and
`Access-Control-Allow-Credentials: true`. A preflight answers `204`. `/roadmap/mcp` keeps a CORS policy of its
own, as the C++ backend's MCP does, so the layer dresses none of its answers and counts none of its preflights.
Each address in `CF-Connecting-IP` may send 25 requests a second in bursts of 50; past it the answer is `429
{"code":"rate_limited","error":"rate limited"}` and a `roadmap.public.rate_limit` line. A request without the
header is served uncounted and leaves a line with `addressed=false`: in production that means Caddy or
Cloudflare does not write it, so no address is limited.
