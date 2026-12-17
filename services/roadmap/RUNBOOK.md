# Operating the roadmap service

The [architecture](ARCHITECTURE.md) describes the crates; the [specification](../../docs/foundation/roadmap-service.md)
the doors, the store and the cut-over. The service is not deployed yet: its compose service, Caddy block and
database come with the deployment, and this runbook grows with them.

Never paste a session token, a cookie, `ROADMAP_PLATFORM_SECRET` or a client's address into tickets, chat or
logs. The service's own lines name none of them, nor any roadmap text.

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

The image builds from the repository root, with the sync-server library as a named context:

```sh
docker build --build-context sync=packages/sync -t windmill-roadmap services/roadmap
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `ROADMAP_DATABASE_URL` | required | `postgres://` or `postgresql://` URL of the service's database. Never a pooler that pools by transaction: the store's claim is its session's |
| `ROADMAP_PUBLIC_ADDRESS` | `0.0.0.0:8086` | the public listener, which only Caddy reaches |
| `ROADMAP_INTERNAL_ADDRESS` | `0.0.0.0:8087` | the internal listener, on the `internal-doors` network only |
| `ROADMAP_ENGINE_CONNECTIONS` | `8` | the engine's pool, one worker for each connection |
| `ROADMAP_DOOR_CONNECTIONS` | `4` | the pool of hello and the doors' own reads |
| `ROADMAP_DOORS_HELD_MIB` | `256` | what the doors may hold of bodies and answers at once, set by the container's memory |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `ROADMAP_PLATFORM_URL` | required | the C++ backend's internal listener, such as `http://server:8081` |
| `ROADMAP_PLATFORM_SECRET` | required | the shared secret the C++ internal doors take |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

A variable the service cannot start by stops it before it listens, named with what it must hold.

The service holds at most 13 connections: the two pools and the session of the store's claim.

## Start and stop

The binary, in order: reads its config; migrates the `sync` schema; creates the store under a fresh epoch
where it holds none (`"the store is created under a fresh epoch"`); takes the store's claim, waiting
`LOCK_TIMEOUT` for a tool that has it; binds both listeners; and logs `"the service serves"`. Any step that
fails ends the process with a non-zero code and the step's error.

It serves until `SIGTERM` or `SIGINT`, or until its claim is lost: the claim is confirmed every 5 s, and a
claim whose session the database ended stops the service (`"the service's claim on the store was lost"`), so
the container restarts and claims the store again. Stopping, it accepts nothing new, gives the public
listener's requests `Connections::STOP` (5 s) to be answered, gives the claim up and logs
`"the service stopped"`, then exits `0`.

While it serves, a tool that takes the store whole (`sync-epoch rotate`, `sync-visibility rebuild`, an import
or a pending migration) answers that a service has the store: stop the service first.

## Health

```sh
curl -fsS http://127.0.0.1:8087/health
```

`200 {"status":"ready"}` while the database answers within 1 s, `503 {"status":"unavailable"}` otherwise, each
with a `roadmap.internal.health` line naming its outcome and `micros`. The image's health check reads it.

## The public layer

Every public answer carries `Vary: Origin`, and a listed origin's also `Access-Control-Allow-Origin` and
`Access-Control-Allow-Credentials: true`. A preflight answers `204`, except at `/roadmap/mcp`. Each address in
`CF-Connecting-IP` may send 25 requests a second in bursts of 50; past it the answer is `429
{"code":"rate_limited","error":"rate limited"}` and a `roadmap.public.rate_limit` line. A request without the
header is served uncounted and leaves a line with `addressed=false`: in production that means Caddy or
Cloudflare does not write it, so no address is limited.
