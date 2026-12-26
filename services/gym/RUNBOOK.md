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

The image builds from the repository root, with the shared packages, the products' rules and the contract as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context service=packages/service \
  --build-context products=packages/products --build-context contract=packages/api-contract \
  -t windmill-gym services/gym
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `GYM_DATABASE_URL` | required | `postgres://` or `postgresql://` URL of the service's database, whose role owns it. Never a pooler that pools by transaction: the store's claim is its session's |
| `GYM_PUBLIC_ADDRESS` | `0.0.0.0:8088` | the public listener, which only Caddy reaches |
| `GYM_INTERNAL_ADDRESS` | `0.0.0.0:8089` | the internal listener. Production names the service's alias on the `internal-doors` network, `gym-internal:8089`, so it answers there only |
| `GYM_ENGINE_CONNECTIONS` | `8` | the engine's pool, one worker for each connection. Production sets `2` ([Memory](#memory)) |
| `GYM_DOORS_HELD_MIB` | `256` | the MiB requests may hold: a quarter for the bodies of `/mcp`, the rest for the sync doors' and the share routes'. `91` or more, so the doors' part holds the longest answer, 68. Production sets `96` ([Memory](#memory)) |
| `GYM_DOOR_CONNECTIONS` | `4` | the pool of hello and the doors' own reads |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists, and the one every link to a workout or to the log opens on |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `GYM_PLATFORM_URL` | required | the server's internal listener, such as `http://server-internal:8081`, where credentials resolve |
| `GYM_PLATFORM_SECRET` | required | the bearer of the server's internal doors |
| `GYM_INTERNAL_SECRET` | required | the bearer of this service's own; `/health` takes none |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

A variable the service cannot start by stops it before it listens, with one line to stderr, `windmill-gym: <variable>
<what it must hold>`, and exit `1`.

The service holds at most 13 connections: the two pools and the session of the store's claim. In production, with
`GYM_ENGINE_CONNECTIONS` at `2`, it holds at most 7.

## Memory

Four numbers in [docker-compose.yml](../../backend/deploy/docker-compose.yml) are chosen together: the workers
(`GYM_ENGINE_CONNECTIONS`), what requests may hold (`GYM_DOORS_HELD_MIB`), what the kernel holds of a connection (`sysctls`)
and the container's `mem_limit`. The most they can take is a sum, in MiB:

| | As deployed |
|---|---|
| at rest | 23 |
| held by the doors and by agents | 96 |
| answers to links nobody has read yet | 16 |
| an answer each worker makes, 68 each | 136, for 2 |
| 384 of the 512 public connections, 170 KiB each behind Caddy | 64 |
| the other 128 of them, live sockets of 330 KiB each, 4 MiB of what waits in them and 4 of the scopes they follow | 49 |
| 819 internal ones, 120 KiB each behind the agents' gateway: the calls it has room for | 96 |
| a whole log, up to 40 000 sets, one at a time | 29 |
| **the most** | **509** |
| `mem_limit` | 512 |

`backend/test/deploy/deploy_production_test.py` holds these to the compose file and the library's limits. What a connection
and a live socket take was measured in [roadmap's container](../roadmap/RUNBOOK.md#memory), which also says what it means
when live sockets run out.

**A whole log is read in its turn,** one at a time (`Service::LOGS_AT_ONCE`), so the sum counts one: by the statistics, a
page of the log, workouts with their reviews, what a link opens, and the making of a snapshot. It holds each set as
`gym.sets` does, some 400 bytes, and reads the notes and plans of the workouts it answers with alone. The last times find
their workouts in gym's tables and take no turn. Who waits for the turn has no connection yet, no snapshot of the store and
no lock, and after 10 s is told `busy`, with nothing begun.

Before that turn each reader stands in a line of its own: two tools work at once (`Service::TOOLS_AT_ONCE`), and one read by
a link (`SharedReads::AT_ONCE`), so at most one stranger stands before the owner's agent. Together they take three of the
doors' four connections. The fourth is left for a hello, a list of links and `/health`.

Measured on 2026-12-25 with the deployed settings and a release build without link-time optimisation, in MiB, by the
container's highest memory: a new container for each number, and each workout of 25 sets with a note on each.

| Asked | 10 000 sets | 20 000 | 40 000 | 50 000 |
|---|---|---|---|---|
| nothing | 23 | 22 | 22 | 23 |
| the last times of eight movements | 25 | 25 | | 26 |
| the statistics, a page of the log or a page of reviews, one alone | 27 to 29 | 32 | 40 | 43 to 45 |
| a snapshot made | 29 | 33 | 39 | 42 |
| a link's page of the log, or of the progress | 29 to 30 | 34 to 35 | 44 | 49 to 50 |
| the statistics, asking on and on | 29 | 34 | 43 | 48 |
| two statistics, two pages, four readers of links and a snapshot at once, asking on and on | 35 | 40 | 51 | 57 |

The last line is the row of the sum: 29 over the container at rest, for one log at a time. Another 10 000 sets take 6 more.

**glibc keeps to one arena** (`MALLOC_ARENA_MAX` in the image), where the other services have two. Each arena keeps what a
log took in it, so a second one would hold a log's room twice.

All of the sum at once but its live sockets, links' answers and full messages of agents took 354 MiB, measured the same way
with the logs of 40 000 sets read on and on: 504 public connections, most of them with an answer nobody reads, 819 of agents
and four accounts asking for the longest answer again and again.

A tool counts the log it has read in one go, on one of the threads the service answers everyone from, one for each
processor. That is a part of the read's whole time, which at 50 000 sets is 0.2 s for the statistics and 0.6 s for twenty
workouts with their reviews.

## The share links

A link is known by its token, which no line of the log holds. From `docker compose exec db psql -U windmill_gym windmill_gym`:

- **A workout's link** is its row in `gym.session_shares`. The row goes when the link is ended or its workout dies.
- **A link to the log** is its row in `gym.log_shares`, kept for good with `is_revoked`, so its id makes no second one.
  What a snapshot froze is in `gym.log_share_sessions`: it goes when the link is revoked, and an expired link's goes when
  the account makes its next one.

An erased account's links go with it.
