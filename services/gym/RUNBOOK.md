# Operating the gym service

The [architecture](ARCHITECTURE.md) describes the crates; the [specification](../../docs/foundation/gym-service.md) the
doors, the store and the copy. How it is deployed, its secrets, its database and its network are in
[backend/deploy/README.md](../../backend/deploy/README.md#the-product-services). What every product's service shares
around its product starts, stops, turns healthy and answers as roadmap's does: "Start and stop", "Health", the internal
doors' first part and "The public layer" of [roadmap's runbook](../roadmap/RUNBOOK.md) hold here, with `gym` for `roadmap`.

Never paste a session token, a cookie, `GYM_PLATFORM_SECRET`, `GYM_INTERNAL_SECRET`, a link's address or a client's
address into tickets, chat or logs. The service's own lines name none of them, nor any weight, count, name or note.

## Build and local checks

From `services/gym`:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The tests on PostgreSQL are ignored without a server they may create databases beside. Each makes `gyms_…` and drops it.
The differential needs Node besides:

```sh
docker run -d --name gym-test-pg -e POSTGRES_PASSWORD=ci -p 127.0.0.1:55432:5432 postgres:16
GYM_TEST_DATABASE_URL=postgresql://postgres:ci@127.0.0.1:55432/postgres cargo test --locked
docker rm -f gym-test-pg
```

The image builds from the repository root, with the two shared packages and the contract as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context service=packages/service --build-context contract=packages/api-contract -t windmill-gym services/gym
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `GYM_DATABASE_URL` | required | `postgres://` or `postgresql://` URL of the service's database, whose role owns it. Never a pooler that pools by transaction: the store's claim is its session's |
| `GYM_PUBLIC_ADDRESS` | `0.0.0.0:8088` | the public listener, which only Caddy reaches |
| `GYM_INTERNAL_ADDRESS` | `0.0.0.0:8089` | the internal listener. Production names the service's alias on the `internal-doors` network, `gym-internal:8089`, so it answers there only |
| `GYM_ENGINE_CONNECTIONS` | `8` | the engine's pool, one worker for each connection. Production sets `2` ([Memory](#memory)) |
| `GYM_DOORS_HELD_MIB` | `256` | the MiB requests may hold: a quarter for the bodies of `/gym/mcp`, the rest for the sync doors' and the share routes'. `91` or more, so the doors' part holds the longest answer, 68. Production sets `96` ([Memory](#memory)) |
| `GYM_DOOR_CONNECTIONS` | `4` | the pool of hello and the doors' own reads |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists, and the one every link to a workout or to the log opens on |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `WINDMILL_API_URL` | required | the server's public origin, which issues MCP's OAuth tokens: `/gym/mcp`'s protected-resource metadata names it as the authorization server and its resource as `<this>/gym/mcp` |
| `WINDMILL_MCP_ALLOWED_ORIGINS` | none | the browser origins that may read `/gym/mcp`'s answers, comma-separated, or `*` for any |
| `GYM_PLATFORM_URL` | required | the server's internal listener, such as `http://server-internal:8081`, where credentials resolve |
| `GYM_PLATFORM_SECRET` | required | the bearer of the server's internal doors |
| `GYM_INTERNAL_SECRET` | required | the bearer of this service's own; `/health` takes none |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

A variable the service cannot start by stops it before it listens, with one line to stderr, `windmill-gym: <variable>
<what it must hold>`, and exit `1`.

The service holds at most 13 connections: the two pools and the session of the store's claim. In production, with
`GYM_ENGINE_CONNECTIONS` at `2`, it holds at most 7.

## Memory

Three numbers in [docker-compose.yml](../../backend/deploy/docker-compose.yml) are chosen together: the workers
(`GYM_ENGINE_CONNECTIONS`), what requests may hold (`GYM_DOORS_HELD_MIB`) and the container's `mem_limit`. The most they
can take is a sum, in MiB:

| | As deployed |
|---|---|
| at rest | 25 |
| held by the doors and by agents | 96 |
| an answer each worker makes, 68 each | 136, for 2 |
| buffers of 1 024 connections, 128 KiB each | 128 |
| **the most** | **385** |
| `mem_limit` | 512 |

`backend/test/deploy/deploy_production_test.py` holds these to the compose file and the library's limits.

**What a read of the log takes is not in the sum.** The statistics, the last times, a page of the log and a shared log
each load every set the account holds, about 3 KiB a set, and let it go once they have answered. The 127 MiB over are
for these. Measured on 2026-12-23 on a Mac, a debug build, by the process's resident memory, each workout of 25 sets with
a note on each:

| Under way | 10 000 sets | 50 000 sets |
|---|---|---|
| nothing | 25 MiB | 25 MiB |
| a whole pull, the first page of 1 MiB | 34 | 31 |
| a page of the log, the last times or the statistics, one after another | 76 | 210 |
| a snapshot link made and read, a live one read | 93 | 293 |
| four statistics at once | 169 | 688 |

So 50 000 sets, some ten years of training, read four times at once would pass the limit. Docker then starts the
service again on the same store, and a call it cut off is sent again.

## The share links

A link is known by its token, which no line of the log holds. From `docker compose exec db psql -U windmill_gym windmill_gym`:

- **A workout's link** is its row in `gym.session_shares`. The row goes when the link is ended or its workout dies.
- **A link to the log** is its row in `gym.log_shares`, kept for good with `is_revoked`, so its id makes no second one.
  What a snapshot froze is in `gym.log_share_sessions`: it goes when the link is revoked, and an expired link's goes when
  the account makes its next one.

An erased account's links go with it.
