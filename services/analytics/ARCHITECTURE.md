# Analytics service

The [specification](../../docs/foundation/analytics-service.md) defines what the service reads, keeps,
evaluates and sends the owner. The repository's layout and its own dependency rule are in
[STRUCTURE.md](../../STRUCTURE.md); this file holds the service's.

## Crates

| Crate | Owns (spec §10.1) | Depends on within this workspace |
|---|---|---|
| `analytics-domain` | metrics, units, rule kinds, the alert lifecycle, report assembly, the rules file's types | nothing |
| `analytics-sources` | one module per source, each turning what it reads into samples | `analytics-domain` |
| `analytics-telegram` | the Bot API client, long polling and rendering a message | `analytics-domain` |
| `analytics-storage` | the service's own database and its migrations | `analytics-domain` |
| `analytics-service` | the composition root, built as the binary `analytics` | all four |

`check-dependencies.sh` reads `cargo metadata`, `Cargo.toml` and `Cargo.lock`. It fails on any other edge
between the crates, normal or build; on any dependency of `analytics-domain` outside its tests, so the domain
pulls in no async runtime, serializer, database or network crate; and, so no crate is shared with
`services/ai` or `services/subscriptions`, on a path dependency outside this workspace, a local crate in the
lock that is not a member, a git dependency, and a `[patch]` or `[replace]` table. Every crate inherits `[workspace.lints]`, which forbids `unsafe`
code.

## What exists

The service reads nothing and sends nothing. `analytics-domain`, `analytics-sources` and `analytics-telegram`
are empty; `analytics-storage` owns the connection to the service's own database, its one migration and the
lock; `analytics-service` composes them.

The binary `analytics` reads its configuration from the environment: `ANALYTICS_DATABASE_URL` (required),
`SENTRY_DSN` with `SENTRY_ENVIRONMENT` (both or neither), and `SENTRY_RELEASE`, the commit the image was built
from. A value it cannot use stops it at start with `analytics: <the variable's name>` on stderr and exit code 1,
before it logs or reports anything. It then starts its log and Sentry, installs its SIGTERM and SIGINT
handlers, migrates its database, retrying every 5 s until it can, and runs two loops: the lock loop and the
cycle loop. A SIGTERM or SIGINT ends both within 5 s and the process exits 0; a loop that ends on its own
ends the process with exit code 1, for Docker to start it again. [RUNBOOK.md](RUNBOOK.md) lists every line
it logs and every name it reports to Sentry.

### The lock

One process acts at a time (spec INV-8). The lock loop opens a session of its own, the lock's session, and
takes the PostgreSQL advisory lock `7020655987639216483` on it; while another session holds it, the loop logs
`lock.wait` and waits on `pg_advisory_lock`. Holding it, the loop proves the session every 5 s by writing the
one row of `heartbeat` through it, under a 5 s statement timeout and a 10 s deadline. A write that fails means
the session, and with it the lock, may be gone: the loop marks the lock not held, logs `lock.lost`, reports
`store.lock`, drops the session and, 5 s later, connects again and asks for the lock again. A loop that holds
nothing claims nothing: the cycle checks in only while the lock is held. A session the server ends frees the lock
at once and a waiting process takes it, while the process that held it learns at its next proof, within 5 s;
until then both count themselves holders. The service's one action is a check-in, which two can send without
harm.

### The cycle and health

The cycle loop ticks once a minute. Each tick it writes the health file, `analytics-health` in the
temporary directory, holding a deadline two ticks ahead, then, while the lock is held and every registered
loop made progress within its bound, checks in `ok` to the Sentry Cron Monitor `analytics-cycle`. The lock
loop is registered with a bound of 15 s, three proofs; a loop past its bound turns the check-in into a
`cycle.stalled` line naming it. `analytics health`, the image's `HEALTHCHECK`, answers `ready` while the
file's deadline is ahead and exits 1 with `not ready` otherwise. So the container is healthy once it has
migrated and while the cycle loop ticks, whether it holds the lock or waits for it: waiting is how a second
process is meant to behave, and the Cron Monitor is what says that no process acts. The service opens no
listener of any kind (spec INV-1).

## Image and CI

`Dockerfile` builds the binary with the Rust release `rust-toolchain.toml` pins and runs it on slim Debian,
with the system's CA certificates for Sentry's TLS, as the user `analytics` (uid 10003), exposing no port.
`.github/workflows/analytics.yml` runs the dependency rule, formatting, Clippy with warnings denied and the
tests against a Postgres 16 service; runs `backend/test/deploy/analytics_db_test.py`, which provisions
`windmill_analytics` beside the other ledgers; then builds the image and runs it read-only, without
capabilities, against a database of its own, until it holds the lock, turns healthy and stops on SIGTERM.
Backend CI calls that workflow and, on main, publishes `analytics-<sha>` and `analytics-latest` once every
check passes. The deploy runs it as a unit of its own while `ANALYTICS_DB_PASSWORD` is set
([deploy README](../../backend/deploy/README.md#the-analytics-service)).
