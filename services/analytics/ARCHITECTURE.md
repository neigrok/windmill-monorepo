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

## Rules and alerts

`analytics-domain` judges the rules (spec §5) and walks each alert through its life (spec §6) with no I/O, and
`analytics-service`'s `rules_file` reads the rules file. Nothing calls either yet: no loop evaluates a rule, no alert is
stored and nothing is sent.

### The rules file

`config/rules.toml` holds one `[[rules]]` table for each rule and ships with none. `rules_file::load` reads it strictly
with serde and `deny_unknown_fields`. Every rule has an `id` (1 to 64 lowercase letters, digits, `.` or `_`, unique in the
file), a `kind`, a `metric` key and, for a metric with subjects, a `subject`: one of the metric's subjects, or `each`, which
stands for every one of them, each watched by an alert of its own. Each kind takes its own fields and no others:

| Kind | Watches | Fields |
|---|---|---|
| `level` | a pool, named by `metric = "ai.pool.spent"` | `warning`, `critical` or both, whole percent above 5 and at most 100, warning below critical |
| `runway` | a pool, named the same way | `window` (at least `SHORTEST_RUNWAY_WINDOW`), `lead`, `severity` |
| `flag` | a metric whose unit is `flag` | `duration`, `severity` |
| `count` | a metric whose unit is `count`, except `one.paying` | `window`, `reaches` (at least 1), `severity` |

A span is a whole number with no leading zero and a unit, `min`, `h` or `d`, of at most a year: `60min`, `24h`, `1d`. A
severity is `warning` or `critical`. A file that does not load is one `RulesFileError`: the rule's index among the tables
(`rules[2]`) and its id when it has a valid one, and one problem from a closed set. A problem names a field only by the
loader's own name for it; a key the loader does not know is told by its line. No key or value written in the file is
repeated, so the error is safe in a log line and in Sentry. A serde error is placed by the span toml gives it, matched
against where each rule's keys and values sit in the text.

### Rule kinds

`Rule::new` refuses a rule its kind does not fit (`Unfit::Metric`) and a runway whose window is shorter than
`SHORTEST_RUNWAY_WINDOW`, ten readings at `AI_READ_EVERY` (`Unfit::Window`), whose gap rule could never pass.
`Rule::reads(subject, now)` names the metrics an evaluation reads and from when; the caller loads those samples into a
`History` with the source's `ReadState`, each at the instant it stands for: the reading that took it, or, for a closed
day's count, the instant that day closed in the owner's time zone. `Rule::evaluate` answers `Firing`, `Clear` or
`Unknown`. A stale source answers `Unknown` for every kind (spec §5.2), and so does a pool its latest reading left unread.
Money compares in 128-bit integers (spec INV-4).

- **`level`** reads the pool's latest reading. A pool with no `limit` there is not drawn on in its period and clear. It
  fires at the highest share that `spent + held` reaches, judged as the AI service judges its thresholds:
  `used × 100 ≥ limit × share`. An open alert keeps its severity while the level lies above that share less
  `LEVEL_MARGIN` (5 points), so a value hovering at a share's edge keeps the higher severity. After `CLEAR_AFTER` (3)
  readings in a row at least that far below, critical falls to warning; after `CLEAR_AFTER` at least that far below the
  lowest share, it clears. A reading at or past the end of the period the alert fired in clears it at once.
- **`runway`** projects from `spent` alone, from the samples inside its window whose reset is the latest reading's. They
  must cover half the window with no gap longer than a tenth of it, and no `spent` among them may be negative, or the
  answer is `Unknown`. It fires when, at the rate `spent` grew from the first to the last of them, the limit is reached at
  least `lead` before the reset the source gave. The projection multiplies with checked 128-bit operations, and one too
  large for them is `Unknown`. An open alert clears after `CLEAR_AFTER` readings without the projection, or at once on a
  reading past its period.
- **`flag`** fires once the flag has been up for `duration`, from the first sample of its run of samples at 1 to the latest
  reading. A gap in the samples is not a fall: two samples at 1 with none at 0 between show it held between them. An open
  alert stays open while the flag is up and clears once a reading says it is down.
- **`count`** sums the samples whose instant lies after `now − window` and up to `now`, and fires while the sum reaches
  `reaches`. Each sample counts what no other sample of its metric counts: a step of events at the reading that took it,
  or a closed day's count at the instant the day closed, so a day's count holds the window for the window's length after
  its day closed, and a reading that counts several missed days at once never sums them into one window.

A `Firing` keeps the instant of the reading it judged (`read_at`) and the readings in a row toward `CLEAR_AFTER` (`lower`,
toward a fall, and `clear`, toward the clear), so a restart keeps them. A level or runway evaluated again on the reading
its open firing judged, after a restart or a failed read, answers that firing unchanged, so `CLEAR_AFTER` counts
readings, not evaluations. `Unknown` changes nothing, the counts included.

### The life of an alert

An `Alert` is opened by a rule's first firing for a subject with none open, at its severity (INV-7). `update` takes each
later verdict: a higher severity rises at once (`Rose`), a lower one falls (`Fell`), a newer reading keeps it
(`Held`), the reading it holds already changes nothing (`Unchanged`), `Clear` resolves it, and `Unknown` leaves it as it
is. A resolved alert stays resolved; the next firing opens a new one. `peak` keeps the highest severity it reached.
`acknowledge` records the severity the owner's message shows (`sent`'s, or the alert's own before anything is sent), which
covers that severity and the ones below: a rise the message never showed leaves the alert open, to be sent and repeated,
and an acknowledgement of what is covered already changes nothing.

### What the sink is owed

`Alert::owed(sink, now)` compares the alert with `sent`, what the sink was last given, and answers at most one message,
the `Sent` record to keep once the sink takes it, and since when the sink could have taken it:

- nothing sent yet: a new message, with sound for a critical, or, for an alert that opened and resolved meanwhile, one
  quiet message saying it resolved at the highest severity it reached;
- a severity above the highest sent: a new message, though the alert was acknowledged below it;
- a critical not acknowledged whose `repeat_at` has come: the same message again with the latest reading, due again
  `REPEAT_EVERY` (30 min) later; a warning is never repeated;
- a different state or severity, a fall, an acknowledgement or a rise back to a severity already sent among them: an
  edit of the message last sent; a critical's repetition restarts from that edit;
- a resolution: the edit, then one quiet message saying it resolved at the highest severity it reached;
- a resolution recorded: nothing, ever again.

`Sink::Configured { since }` carries the instant the sender started with the sink configured, and no `Owed.since` is
earlier, so time the sink could not have taken a message is never counted as unsent. While the sink is not configured an
open alert is owed nothing, and a resolution is owed a record with no message, so once the sink is configured only what
is still open is sent. A sender commits each change to the alert before it asks what is owed and calls
`Alert::delivered` with the record only once the sink took the message, so a crash between the two sends that message
again and never loses one (spec INV-5).
