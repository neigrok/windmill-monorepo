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
| at rest | 25 |
| held by the doors and by agents | 96 |
| answers to links nobody has read yet | 16 |
| an answer each worker makes, 68 each | 136, for 2 |
| 384 of the 512 public connections, 170 KiB each behind Caddy | 64 |
| the other 128 of them, live sockets of 330 KiB each, 4 MiB of what waits in them and 4 of the scopes they follow | 49 |
| 819 internal ones, 120 KiB each behind the agents' gateway: the calls it has room for | 96 |
| **the most** | **482** |
| `mem_limit` | 512 |

`backend/test/deploy/deploy_production_test.py` holds these to the compose file and the library's limits. What a connection
and a live socket take was measured in [roadmap's container](../roadmap/RUNBOOK.md#memory), which also says what it means
when live sockets run out.

**What a read of the log takes is not in the sum.** The statistics, the last times, a page of the log and a live link
each load every set the account holds, about 3 KiB a set, and let it go once they have answered. They take what the
rest of the sum leaves free, 30 MiB with all of it at its most. So few work at once, whoever asks, and the next waits its
turn for 10 s, then is told `busy`, having done nothing:
- two tools (`Service::TOOLS_AT_ONCE`);
- one read by a link (`SharedReads::AT_ONCE`), in a line of its own, so a stranger never stands before the owner's agent.

Together they take three of the doors' four connections. The fourth is left for a hello, a list of links and `/health`.

Measured on 2026-12-24 on a Mac under other work, a debug build, by the process's highest resident memory, a new process
for each line and each workout of 25 sets with a note on each:

| Asked at once | 10 000 sets | 50 000 sets |
|---|---|---|
| nothing | 27 MiB | 26 MiB |
| the statistics, the last times, a page of the log or a live link, one alone | 58 to 64 | 177 to 192 |
| a snapshot link | 36 | 61 |
| four statistics, two of them waiting | 99 | 367 |
| four tools of three kinds, two of them waiting | 97 | 356 |
| two statistics and a live link | 96 | 407 |
| four statistics, a pull and two reads of a live link | 123 | 479 |
| readers of a live link, asking on and on | 87 | 288 |
| 980 readers of a snapshot link who take nothing of their answers | 107 | |
| two tools, asking on and on | | 455 |
| two tools and two readers of a live link, asking on and on | 161 | **668** |

**At 50 000 sets, some ten years of training, two tools and a link asked without a pause pass the limit.** Either alone
stays within it. By these numbers that takes a log of some 36 000 sets with the rest of the sum nearly empty, and of some
600 with all of it at its most. Docker then starts the service again on the same store, and a call it cut off is sent
again. To end it, revoke the link.

A tool that reads a whole log counts it in one go, and until it has, the service may answer no one else. That is most of the
time the read takes: at 50 000 sets 4 s in a debug build, where a link's read, on a thread of its own, holds nobody up.

## The share links

A link is known by its token, which no line of the log holds. From `docker compose exec db psql -U windmill_gym windmill_gym`:

- **A workout's link** is its row in `gym.session_shares`. The row goes when the link is ended or its workout dies.
- **A link to the log** is its row in `gym.log_shares`, kept for good with `is_revoked`, so its id makes no second one.
  What a snapshot froze is in `gym.log_share_sessions`: it goes when the link is revoked, and an expired link's goes when
  the account makes its next one.

An erased account's links go with it.
