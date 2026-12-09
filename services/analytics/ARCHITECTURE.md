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

The service reads one source, the AI service, keeps what it read, and sends nothing. `analytics-domain` holds the
vocabulary of what it reads and keeps; `analytics-sources` the AI service's budgets door; `analytics-storage` the
connection to the service's own database, its migrations, the lock and the readings it keeps; `analytics-telegram`
is the sink, which the binary does not use yet; `analytics-service` composes the others into the binary.

The binary `analytics` reads its configuration from the environment: `ANALYTICS_DATABASE_URL` (required),
`SENTRY_DSN` with `SENTRY_ENVIRONMENT` (both or neither), `SENTRY_RELEASE`, the commit the image was built from,
and `AI_INTERNAL_URL` with `AI_READER_SECRET` (both or neither). A value it cannot use stops it at start with
`analytics: <the variable's name>` on stderr and exit code 1, before it logs or reports anything. It then starts its
log and Sentry, installs its SIGTERM and SIGINT handlers, migrates its database, giving each attempt 30 s and trying
again 5 s after one fails, and runs its loops: the lock loop, the cycle loop and, while the AI source is set, the AI
source's loop. From `service.start` on, a SIGTERM or SIGINT ends the process within
5 s with exit code 0, whether it is connecting, migrating or running its loops; a stop that would take longer
is cut at 5 s and reported as `service.stop` with cause `timeout`. A loop that ends on its own ends the process
with exit code 1, for Docker to start it again. [RUNBOOK.md](RUNBOOK.md) lists every line
it logs and every name it reports to Sentry.

### The lock

One process acts at a time (spec INV-8). The lock loop opens a session of its own, the lock's session, on
which every statement ends within 2 s: the server cancels it at a 2 s `statement_timeout`, and the service
gives up on it at the same deadline. On it the loop asks for the PostgreSQL advisory lock
`7020655987639216483` with `pg_try_advisory_lock`; while another session holds it, the loop logs `lock.wait`
once and asks again every 5 s, so no session of the service waits on the server for the lock. Holding it, the
loop proves the session every 5 s by writing the one row of `heartbeat` through it. A statement that fails or
runs out its deadline means the session, and with it the lock, may be gone: the loop marks the lock not held,
logs `lock.lost`, reports `store.lock`, drops the session and, 5 s later, connects again and asks for the lock
again. A loop that holds nothing claims nothing: the cycle checks in only while the lock is held. A session
the server ends frees the lock at once, and a waiting process takes it at its next ask, within 5 s; the
process that held it marks the lock not held at most 7 s after its last proof that succeeded, the 5 s to its
next proof and that proof's 2 s deadline. So two processes count themselves holders for at most 7 s.

The lock loop publishes the lock in numbered terms: each take, at its first proof, and each loss begins the next.
Whatever acts takes the term at its start and commits only while that term is still the current one, which the
write asks in its own transaction just before it commits; so a reading begun before a loss is never kept, even once the
lock is taken again (`database::Holding`). Within the 7 s two processes can count themselves holders, each may check in
and keep a reading, which is harmless: a check-in twice says the same, and each reading is kept at its own instant.

### The cycle and health

The cycle loop ticks once a minute. Each tick it writes the health file, `analytics-health` in the
temporary directory, holding a deadline two ticks ahead, then, while the lock is held and every registered
loop made progress within its bound, checks in `ok` to the Sentry Cron Monitor `analytics-cycle`. The lock
loop is registered with a bound of 7 s, the 5 s between proofs and a proof's 2 s deadline; a loop past its
bound turns the check-in into a `cycle.stalled` line naming it. `analytics health`, the image's
`HEALTHCHECK`, answers `ready` while the file's deadline is ahead and exits 1 with `not ready` otherwise. So
the container is healthy once it has migrated and while the cycle loop ticks, whether it holds the lock or
waits for it: waiting is how a second process is meant to behave, and the Cron Monitor is what says that no
process acts. The service opens no listener of any kind (spec INV-1).

### The AI source

Every `AI_READ_EVERY`, 60 s, while it holds the lock, the AI source's loop reads `GET /internal/v1/budgets` on the AI
service's internal listener, `AI_INTERNAL_URL`, presenting `AI_READER_SECRET` as a bearer (spec §3.1). The client
follows no redirect, retries nothing, uses no proxy and gives a read 10 s. `AI_INTERNAL_URL` is the listener's bare
origin, `http://ai:8085` in production; the secret has the form the deploy accepts, 32 to 256 letters, digits, `_` or
`-`, and lives only in the request's `Authorization` header: neither it nor the client can be printed. With neither
variable set the source is not read, and `service.start` says so with `ai: false`.

Every amount is an exact decimal string, parsed into integer nano-USD with no floating point (`NanoUsd`, spec
INV-4). Any other form, an unknown budget kind or provider, an answer past 4 MiB, or one the AI service never writes
fails the reading as `decode`: a period that starts before the epoch or not before its end, fuses that do not name each
provider exactly once, or a background hour whose `spent` and `held` together pass 64 bits. The door lists the shared
budgets of every period its ledger keeps; for each of the four pools the reading takes the one whose period, from its
start up to its end, holds the instant of the read. None means the pool is not drawn on in its current period, so it
reads as nothing spent or held, with no limit or reset known. Two leave that pool unread, since the door names no pool
beyond its kind: the pool keeps no sample from this reading, the rest of the reading is kept as usual, and the reading
is partial, with the cause `ambiguous_budget`. A reading the source answered keeps these samples, all at its
instant:

| Metric | Subject | Unit | Value |
|---|---|---|---|
| `ai.pool.spent`, `ai.pool.held` | each pool: `free_day`, `free_month`, `background_day`, `background_month` | `nano_usd` | the current budget's, or 0 |
| `ai.pool.limit` | each pool with a current budget | `nano_usd` | the limit in force |
| `ai.pool.resets_at` | the same | `ms` | the end of its period |
| `ai.fuse.paused` | `anthropic`, `openai` | `flag` | 1 while the fuse is open, else 0 |
| `ai.fuse.spent` | the same | `nano_usd` | the fuse's trailing hour |
| `ai.background_hour.used` | none | `nano_usd` | the background hour's `spent` plus `held` |

Each reading is written on a session of its own, in one transaction, and only while the lock is held in the term it
began in ([The lock](#the-lock)); otherwise it is dropped. One the source answered, partial included, adds its samples
to `samples` and moves its source's `last_ok_ms` in `sources`; one that failed moves `last_failed_ms` and sets
`last_cause`. Each only ever moves forward, since two processes may count themselves holders for a moment. A source
is stale once no reading has succeeded for its `STALE_AFTER`, 10 min for `ai`, and a source never read is stale (spec
§5.2). A failed reading has one cause: `timeout`, `connect` (an answer cut short, or one that is not HTTP),
`status_<code>` or `decode`, never the URL, the secret or what the door answered. The loop is registered with the cycle under
the name `ai` with a bound of two reading intervals, which a read and its write, each within its own deadline, stay
well inside; a tick without the lock reads nothing and counts as progress. Samples are kept with no retention yet;
rules, alerts and the report do not read them yet.

### The Telegram sink

`analytics-telegram` is the service's only sink (spec §8). `Telegram::new` takes the Bot API's base URL
(`Telegram::API` in production, a fake in tests), the bot token, the chat and the owner, and refuses with one
cause: `api_url`, `token`, or `tls` when the HTTP client cannot be built (on Linux, no CA bundle). The token
lives only inside the request URLs, and no URL, token, chat or owner id can be printed. `Message` is built from
escaped text and a closed set of tags (bold, italic, code, a line break), plus an optional Acknowledge button
carrying an alert's id, so no caller can put raw HTML on the wire.

`send` and `edit` refuse a message without visible text as `empty`, without a request. They leave the chat at
most once a second. A `429`'s `retry_after` holds the chat: a hold of up to 5 s is waited out, and while the
chat is held longer they refuse at once with `status_429`, so the sender's backoff owns the wait. An unchanged
edit is success. `poll` deletes any webhook before its first `getUpdates` and again after a `409`, then
long-polls for callbacks only, from the offset the caller stores. The next offset is one past the highest
update id received, even when ids restart lower after a quiet week. It answers each callback from the owner
in the owner's chat and surfaces it as an `Acknowledgement`, and counts every other update by a closed reason.

Every failure is one cause: `timeout`, `connect`, `decode` (Telegram's JSON or its shape), `message_gone`,
`chat_not_found`, `too_long`, `parse`, `empty`, `blocked`, or `status_<code>` for any other refusal. Telegram's
description is matched, never echoed. The client logs `sink.send`, `sink.edit`, `telegram.poll` (a failure,
with the step that failed) and `telegram.update` with their outcome or cause and duration, plus
`retry_after_s` on the line that received a `429`; never content. `crates/telegram/tests/bot_api.rs` plays the
Bot API with an in-process fake on loopback.

## Image and CI

`Dockerfile` builds the binary with the Rust release `rust-toolchain.toml` pins and runs it on slim Debian,
with the system's CA certificates for Sentry's TLS, as the user `analytics` (uid 10003), exposing no port.
`.github/workflows/analytics.yml` runs on a change to what the service reads too, and runs the dependency rule,
formatting, Clippy with warnings denied and the tests against a Postgres 16 service, among them
`crates/sources/tests/ai.rs`, which reads the AI door's `shared` example in
`packages/api-contract/ai/wire/fixtures.json`, past-period row included, with the service's own adapter, and checks that
`services/ai/config/tiers.toml` gives each kind of shared pool one name, since the door names a budget by its kind
alone; runs `backend/test/deploy/analytics_db_test.py`, which provisions
`windmill_analytics` beside the other ledgers; then builds the image and runs it read-only, without
capabilities, against a database of its own, until it holds the lock, turns healthy and stops on SIGTERM.
Backend CI calls that workflow and, on main, publishes `analytics-<sha>` and `analytics-latest` once every
check passes. The deploy runs it as a unit of its own while `ANALYTICS_DB_PASSWORD` is set
([deploy README](../../backend/deploy/README.md#the-analytics-service)).
