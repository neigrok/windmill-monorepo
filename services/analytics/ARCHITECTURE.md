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

The service reads two sources, the AI service and the backend's database, keeps what it read, judges the rules of
`config/rules.toml`, the owner's catalog (spec §5.3), after each reading, and sends the alerts they open to the owner on
Telegram while its Telegram values are set. While the owner's time zone is set it makes the daily report each morning
and sends it the same way. `analytics-domain` holds the vocabulary of what it reads and keeps, the rule kinds, the life
of an alert and the daily report's assembly; `analytics-sources` the AI service's budgets door and the backend's reader;
`analytics-storage` the connection to the service's own database, its migrations, the lock, the readings, the alerts,
the reports and the chats told it keeps, and the report's clock its database answers; `analytics-telegram` the Bot API client, its chat's
digest, an alert's messages, a report's parts and the connected message; `analytics-service` composes the others into
the binary.

The binary `analytics` reads its configuration from the environment: `ANALYTICS_DATABASE_URL` (required),
`SENTRY_DSN` with `SENTRY_ENVIRONMENT` (both or neither), `SENTRY_RELEASE`, the commit the image was built from,
`AI_INTERNAL_URL` with `AI_READER_SECRET` (both or neither), and `ANALYTICS_READER_DATABASE_URL` with
`ANALYTICS_TIME_ZONE`, read only while both are set and the zone is not `malformed`, the zone alone turning the daily
report on, and the three Telegram values,
`ANALYTICS_TELEGRAM_TOKEN`, `ANALYTICS_TELEGRAM_CHAT_ID` and `ANALYTICS_TELEGRAM_OWNER_ID`, all three or none, with
`ANALYTICS_TELEGRAM_API_URL`, which only tests set, `https://` or `http://` to a loopback or private address. A value it
cannot use stops it at start with `analytics: <the variable's name>` on stderr and exit code 1, before it logs or
reports anything. It then starts its log and Sentry, installs its SIGTERM and SIGINT handlers and reads
`config/rules.toml` from its working directory ([The rules file](#the-rules-file)); a file it cannot take stops it with
one `config.load` line, `analytics: config.load` on stderr and exit code 1. It migrates its database, giving each attempt
30 s and trying again 5 s after one fails, and runs its loops: the lock loop, the cycle loop, a loop for each source that
is set, the sender, retention, while the Telegram values are set the Telegram poller, and while the zone is set the
report's clock. From `service.start` on, a
SIGTERM or SIGINT ends the process within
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
the server ends frees the lock at once, and a waiting process takes it at its next ask, within 5 s. A proof waits
behind the fenced work queued before it, at most one write of each loop that fences, each within 2 s
(`database::fenced_within`), so the process that held the lock marks it not held at most 5 s, then 2 s for each loop
that fences and 2 s for the proof itself, after its last proof that succeeded: 17 s with both readers, the Telegram
poller, the report's clock and the sender, and 2 s less for each of them that does not run. So two processes count themselves holders for
at most that long. INV-8 does not rest on this window: a write commits only on the lock's own session, so only the
process whose session holds the lock can commit one.

The lock loop publishes the lock in numbered terms: each take, at its first proof, and each loss begins the next.
Whatever acts takes the term at its start and commits only while that term is still the current one, which the
write asks in its own transaction just before it commits; so a reading begun before a loss is never kept, even once the
lock is taken again (`database::Holding`). Within that window two processes can count themselves holders, each may check in
and keep a reading or a retention pass, which is harmless: a check-in twice says the same, each reading is kept at its
own instant, and a day rolled twice keeps its first row.

Every write to an alert, a report and the Telegram offset included, runs on the lock's own session (`Holding::fenced`), so it
commits only while that session holds the lock. The lock loop keeps the session in the `Lease`; fenced work takes it one
at a time, in the order it asked, only while the lock is held in the term the work began in, and gives up at 2 s. Work
begun in a term a loss ended is dropped unrun, even once the lock is taken again on a new session. Work cut off by its
deadline or by the connection (`StoreError::leaves_session_unknown`) leaves the session's state unknown, a transaction
perhaps still open on the server: it ends the term and closes the session at once, and its outcome is `Fenced::Unknown`,
since a commit cut off may have landed. The lock loop, finding no session at its next proof, logs `lock.lost` with no
report of its own, the work's line being the report, and takes the lock again on a new session in a new term. Work the
server refused with a SQLSTATE leaves the session as it is. Every session of the service asks the server for TCP keepalives, idle 20 s and then every 5 s, 4 unanswered
ending it, and a 40 s user timeout, so the session of a process that vanished is ended, and its lock freed, within about
40 s.

### The cycle and health

The cycle loop ticks once a minute. Each tick it writes the health file, `analytics-health` in the temporary directory,
holding a deadline two ticks ahead, then, while the lock is held and every registered loop made progress within its
bound, checks in `ok` to the Sentry Cron Monitor `analytics-cycle`. Each bound is the longest stretch the loop can go
without progress, and counts `CONNECT_DEADLINE`, 10 s, wherever the loop connects; each loop's `bound` says its stretch
beside the code. Fenced work is bounded as a whole by 2 s for each loop that fences and 2 s more, 12 s with both
readers, the poller, the report's clock and the sender. With all five running, the lock loop is registered with a bound
of 17 s, the 5 s between proofs and a proof behind that fenced work; the sender with 140 s, a minute's wait, then at a
take of the lock the retiring of alerts and the read of whether the chat was told, and a message's record, fenced work
each, its loads of alerts and of reports on a session of its own (10 s to connect and two 2 s statements) and one
message's two calls of at most 15 s each; the Telegram poller with 92 s, a poll's 80 s deadline and its fenced commit,
its backoff after a failed poll making progress each minute; the report's clock with 90 s, a minute's wait, a 10 s
connect, its four 2 s reads (whether the zone is one it takes, the clock, whether its report is kept and what it reads)
and its fenced commit, its backoff after failed makes making progress each minute; retention with 100 s, a minute's
wait, a 10 s connect and its pass's 30 s. A loop past its bound turns the check-in into a `cycle.stalled` line naming
it. `analytics health`, the image's `HEALTHCHECK`, answers `ready` while the file's deadline is ahead and exits 1 with
`not ready` otherwise. So the container is healthy once it has migrated and while the cycle loop ticks, whether it holds
the lock or waits for it: waiting is how a second process is meant to behave. A missed check-in would say that no
process acts, but the Cron Monitor is disabled in Sentry (spec R-11), so a daily report that does not arrive says it.
The service opens no listener of any kind (spec INV-1).

### The AI source

As the process takes the lock, and then every `AI_READ_EVERY`, 60 s, while it holds it, the AI source's loop reads
`GET /internal/v1/budgets` on the AI service's internal listener, `AI_INTERNAL_URL`, presenting `AI_READER_SECRET` as a bearer (spec §3.1). The client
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
`status_<code>` or `decode`, never the URL, the secret or what the door answered. The loop is registered with the cycle
under the name `ai` with a bound of 82 s, the longest it goes without progress: a tick, then a reading that runs to its
10 s deadline and keeps what it read on a session of its own (10 s to connect and a 2 s statement); an evaluation's
load and fenced commit is shorter. While the lock is not held the loop reads nothing: it waits for the lock's take or its next tick, and counts each
as progress. After a reading is kept, the rules that read the source judge it ([Evaluation](#evaluation)); samples are
kept for 35 days ([Retention](#retention)).

### The backend source

As the process takes the lock, and then every `BACKEND_READ_EVERY`, 15 min, while it holds it, the backend source's
loop reads the backend's database as `windmill_analytics_reader`, through the count functions in the schema
`analytics_reader` and nothing else (spec §3.2,
[deploy README](../../deploy/README.md#the-reader-of-the-backends-database)). Each reading holds one session,
named `analytics`, from its start to its end, so the service never takes the second of the reader's two sessions,
which the deploy's check that the role can sign in needs; the whole reading ends within 60 s, and each call within the
5 s and 1 s the reader's role gives a statement and a lock. The URL, its password and the owner's time zone,
`ANALYTICS_TIME_ZONE`, are never printed: neither `BackendSource` nor `TimeZone` can be. With either variable empty,
or the zone `malformed`, the source is not read, `service.start` says `backend: false`, and the source is stale.

A reading first loads from the service's own database what it already holds of the backend's counts, its cursor over
events and the latest `DAYS_BACK` closed days it has counted, on a session of its own; one that cannot be loaded is
`store.read` and leaves the backend unread until the next tick. It then asks the backend, in this order:

1. The `DAYS_BACK`, 35, days before today in the owner's zone at the reading's instant, each with the instant it closed,
   the instant the next day began there, in one statement: `(to_timestamp(at) at time zone zone)::date - n` for n from
   1 to 35, and `extract(epoch from (day + 1)::timestamp at time zone zone)`. Postgres decides both, across a change of
   the clocks too, so the service carries no time-zone database and nothing past the reading needs the zone.
2. `one_paying()`, kept as `one.paying` at the reading's instant.
3. In one statement, `events_cursor` at `CURSOR_LAG`, 1 min, before the instant, which `events_cursor` cuts to the
   whole minute, and `events_cursor('infinity')`, the highest id of any client's event. Both pass the server's own
   events by.
4. `events_counted` once, with every allowlisted name, over the step `CursorMove` decides (below), when it spans any
   id: one scan of at most `EVENT_STEP_MAX`, 100,000, ids.
5. For each of those days it has not counted and that closed at least `DAY_SETTLE`, 6 h, before the reading, oldest
   first: `accounts_created`, `accounts_active` once for each product with that product's names, `one_periods_started`,
   `one_periods_refunded` and `feedback_kept`. A day missed while the service was down, or while the backend could not be read, is
   counted as it returns, back to 35 days, the month a report compares against; the backend keeps its events 180 days.
   The settle lets a sign-up still committing at midnight, and a paid period the subscription feed brings late, into
   the day's count; `DAY_SETTLE` and `BACKEND_READ_EVERY` together stay inside the eight hours from midnight to the
   09:00 report, a domain test says so.

The allowlist is `analytics_domain::Event`, the names an account's activity is read from (spec §3.2). Each is a change a
person made to their roadmap, journal or training log, or a question they put to its Coach, from the closed sets the
clients send to `POST /v1/events`; opening a screen, onboarding, sign-in, sync and the app's own lifecycle are left out,
and so are the events the server records itself, which name no product use. A name is left out too when it also tells
an opening, a cancel or a failure, which a count by name cannot tell from a change (`roadmap_step_edit`,
`roadmap_board_create`, `roadmap_write`), or when it tells again a change another name counts
(`gym_activity_set_logged`, recorded beside `gym_set_logged` for a set logged outside the app; `gym_ask_outcome` after
`gym_ask_started`).

| Name | Product | What it shows | Sent by |
|---|---|---|---|
| `birth` | roadmap | a roadmap planted | web, iOS |
| `roadmap_board_complete` | roadmap | a step marked done | web, iOS |
| `roadmap_board_edit` | roadmap | a step's edit saved | web, iOS |
| `roadmap_coach_turn` | roadmap | a turn asked of the roadmap Coach | web, iOS |
| `journal_line_saved` | journal | a page with text saved | iOS |
| `journal_talk_started` | journal | a Talk take begun | iOS |
| `gym_session_started` | gym | a workout started | web, iOS, Android |
| `gym_set_logged` | gym | a set logged | web, iOS, Android |
| `gym_session_finished` | gym | a workout finished | web, iOS, Android |
| `gym_routine_saved` | gym | a routine saved | iOS, Android |
| `gym_bodyweight_saved` | gym | a weigh-in saved | Android |
| `gym_ask_started` | gym | a question put to the gym Coach | web, iOS, Android |

A reading the backend answered keeps, in one transaction, only while the lock is held in the term it began in:

| What | Where | Kept |
|---|---|---|
| `one.paying` | `samples`, at the reading's instant | every reading |
| each closed day's `accounts.created`, `accounts.active` by product, `one.periods_started`, `one.periods_refunded`, `feedback.kept` by what it is | `day_counts`, under the day it counts, at the instant the day closed in the owner's zone (`closes_at_ms`), with the instant of the reading that counted it (`read_at_ms`) | once: a day already counted keeps its first count |
| `events.counted` for each allowlisted name, the events past the service's cursor and through where the step ends | `samples`, at the reading's instant | only while `events_cursor` still holds the id the step began from, which moves to where it ended in the same transaction, and never to a lower id but after a restore |

So the count for day D is the one row of `day_counts` with that day, metric and subject, or none while D is not counted
yet; it never changes once written. It stands at the instant D closed: rules and the report load day counts by
`closes_at_ms` within a window (`Session::day_counts`), so a reading that counts several missed days places each at its
own close and never sums them into one window. What a reading kept, not what it read, is what its `ok` line says:
`samples` and `days` count the rows its transaction added (`Recorded::Kept`), so a day another reading kept first, or a
step another process kept first, adds nothing to them.

`CursorMove` (`crates/domain/src/backend.rs`) decides how a reading moves the cursor, from the one the service holds,
the backend's, `to`, and the highest client id, `last`:

- `Place`, on the first reading: the cursor goes to `to` and nothing is counted, so the events recorded before the
  service first read the backend are never counted.
- `Count`, on every other: the step spans the ids past the service's cursor through `to`, but never past
  `EVENT_STEP_MAX` ids beyond it and never below it. A backend cursor behind the service's, as a reading at an earlier
  instant sees after the clock moved back, or as a second process does whose instant falls a moment before a whole
  minute, spans nothing and leaves the cursor where it stands. The store's update refuses a lower id too
  (`… WHERE event_id = $from AND $through >= $from`).
- `Restore`, when `last` is below the service's cursor: the backend holds no client event as high as the cursor, so
  its database was restored from a dump taken before the cursor passed them. The cursor goes to `to`, where a first
  reading would place it, and nothing is counted. The restore procedure
  ([deploy README](../../deploy/README.md#restore-a-database-backup)) runs `analytics-db`, then starts
  `analytics` and waits for its backend `source.read` line before it starts the server, so no event is recorded between
  the restore and that reading, and nothing recorded after the restore is lost.

An event is counted by the first step whose span holds its id, and no step is kept twice: a second process that read
from the same cursor in the moment both counted themselves holders finds the cursor moved and keeps none of its step. A
day's events are the steps whose readings fall in that day, so an event recorded in the last minutes before midnight is
counted in the day after.

An event is counted once while the transaction that recorded it commits within `CURSOR_LAG` of its start: the cursor
moves only past events whose time, the start of their transaction, is at least a minute before the reading, and a
transaction that took a lower id and commits after a higher one is still counted while it commits within that minute.
A client's event is a single short insert of its own; one whose transaction outlasted the lag would be passed by the
cursor before it committed, and never counted (`crates/sources/tests/backend.rs`). The server's own events, which carry
a `server_key`, are written in transactions that can outlast the lag and take its start as their time, so
`events_cursor` passes them by: the cursor stands on client events alone, and a server event timed minutes back never
carries it past a client's event still committing.

A reading fails with one cause and keeps nothing but its cause: `timeout` (the reading past 60 s, or a statement the
server cancelled), `connect` (no session, or one cut off without an answer), a five-character SQLSTATE the server
answered, or `decode`. The SQLSTATEs a reading meets are `42703` (a function reads a column the backend no longer has),
`42501` (a column made anew, or a `windmill` restored, that `analytics-db` has not provisioned the reader for since),
`55P03` (a function waited past its 1 s for a lock), `57P01` (the server ended the session), `53300` (the reader's two
sessions are taken), `28P01` (the password is refused), `3D000` (no database `windmill`) and `22023` (a zone Postgres
does not know); never the driver's message, the URL or the zone. The source is stale once no reading has succeeded for 60 min (`Source::Backend`). The loop is
registered with the cycle under the name `backend` with a bound of 984 s: its 15 min interval, a session of its own to
load the counts it holds, a reading's 60 s deadline and another session to keep it. A failure of the service's own
database while reading, `store.connect`, `store.read` with `what` `counts` or `history`, or `store.record`, is that
reading's line, with `door`, `source` and `duration_ms`; the reading is not kept.

### The Telegram sink

`analytics-telegram` is the service's only sink (spec §8). `Telegram::new` takes the Bot API's base URL
(`Telegram::API` in production, a fake in tests), the bot token, the chat and the owner, and refuses with one
cause: `api_url`, `token`, or `tls` when the HTTP client cannot be built (on Linux, no CA bundle). The token
lives only inside the request URLs, and no URL, token, chat or owner id can be printed. `Telegram::chat_digest` is the
chat as the service keeps it, a `ChatDigest`: HMAC-SHA256 keyed by the token over the chat's id in decimal, so a new
token or chat is a chat not yet told (spec §8). `Message` is built from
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
description is matched, never echoed. `send` and `edit` return what came of the call and write no line, so the
sender writes each call's line with the alert it was for; the client logs `telegram.poll` (a failure, with the step
that failed) and `telegram.update` with their outcome or cause and duration, plus `retry_after_s` on the line that
received a `429`; never content. `Failure::stops_sending` tells a failure of the
sink itself, `timeout`, `connect`, `decode`, `blocked`, `status_401`, `status_403`, `status_429` or a `5xx`, from the
refusal of one message. `crates/telegram/tests/bot_api.rs` plays the Bot API with an in-process fake on loopback,
`tests/support/fake_bot_api.rs`, which the service's tests share.

`Message::alert(id, alert, kind, now)` renders an alert's message from its typed values alone (spec INV-3): a head
saying what happened (`Warning`, `Critical`, `Rose to critical`, `Still critical`, `Resolved`) with the rule's id, the
metric and subject, the facts its rule fired with in dollars, percent and counts, the reading it judged, when it
opened and, as they happen, when it was acknowledged, which a resolved alert's message keeps, and when it resolved at
its peak, with the Acknowledge button while it is open. An alert of a metric this build no longer knows is named
`unknown` in place of its metric and subject. `Message::resolution(alert, now)` is the quiet message a resolution sends,
and `Message::connected()` the one that tells a chat the service writes to it: `Connected`, then `Alerts from Windmill
analytics come to this chat, and are acknowledged here.` Every instant is UTC and ends in
` UTC`, with its date when it is not on today's UTC day; one still to come says how far off it is, `in 3 h 20 min
(14:05 UTC)`. The widest message the renderer can make, every value at its extreme, is under 1,024 characters, a test
renders it, so no alert's message is `too_long`.

`Message::report(report)` renders a daily report from its stored numbers alone: an opening line, `Daily report · as of
<the instant it was built>`, then its four sections (spec §7). Every instant it shows carries its date, `2026-12-10
01:00 UTC`, so a part sent again says what it said the first time and none says how far off it is. A number stale for
the instant it stands for says `(last read …)`, one with no reading `not read`, a day the backend has not counted `not
counted`; the fuses' paused time and the background hour's peak say `(AI unread …)` while the AI source was unread for
part of their UTC day. It joins the opening line and the sections, a blank line between them, into as few parts as hold
them, a section never split: `Message::length` is what Telegram measures against
`Message::LIMIT`, 4,096, the UTF-16 code units of the text once its entities are parsed, and a part holds at most 96
fewer. Every section's lists are bounded (`REPORT_ALERTS_SHOWN`, 20 alerts, and `REPORT_STALE_SHOWN`, 3 stretches), so
each fits one part whatever its values: a test renders every section at the extremes its types hold, the longest the
alerts at 3,885 units, and checks that the parts join back into the opening line and the sections.

## Image and CI

`Dockerfile` builds the binary with the Rust release `rust-toolchain.toml` pins and runs it on slim Debian,
with the system's CA certificates for Sentry's and Telegram's TLS, as the user `analytics` (uid 10003), exposing no
port, from the working directory `/srv/analytics`, which holds the image's copy of `config/rules.toml`.
`.github/workflows/analytics.yml` runs on a change to what the service reads too, and runs the dependency rule,
formatting, Clippy with warnings denied and the tests against a Postgres 16 service, among them
`crates/sources/tests/backend.rs` and the backend tests of `crates/service/tests/poll.rs`, which build the backend's
database from `services/accounts/migrations` with `psql` and provision the reader on it with
`deploy/analytics-db/reader.sql` as `provision.sh` does, one test at a time since the reader's role belongs to
the whole server, and `crates/sources/tests/ai.rs`, which reads the AI door's `shared` example in
`packages/api-contract/ai/wire/fixtures.json`, past-period row included, with the service's own adapter, and checks that
`services/ai/config/tiers.toml` gives each kind of shared pool one name, since the door names a budget by its kind
alone; runs `deploy/test/analytics_db_test.py`, which provisions
`windmill_analytics` beside the other ledgers; then builds the image and runs it read-only, without
capabilities, against a database of its own and with fake Telegram values aimed at an address that never answers, so
it builds its TLS client from the image's CA bundle and contacts no Telegram, until it holds the lock, says
`"telegram":true` on `service.start`, turns healthy and stops on SIGTERM.
Backend CI calls that workflow and, on main, publishes `analytics-<sha>` and `analytics-latest` once every
check passes. The deploy runs it as a unit of its own while `ANALYTICS_DB_PASSWORD` is set
([deploy README](../../deploy/README.md#the-analytics-service)).

## Rules and alerts

`analytics-domain` judges the rules (spec §5) and walks each alert through its life (spec §6) with no I/O.
`analytics-service`'s `rules_file` reads the rules file at start; each source's loop judges its rules after a reading,
the sender sends what each alert is owed and the Telegram poller takes the owner's presses, each writing alerts on the
lock's own session ([The lock](#the-lock)).

### The rules file

`config/rules.toml` holds one `[[rules]]` table for each rule and ships the eight rules of the owner's catalog (spec
§5.3), each with a line saying what it means for the owner; it holds no `runway` (spec R-9).
`crates/service/tests/rules_file.rs` reads the shipped file itself: it loads with those rules, each judged after its
source's readings, and readings judged through `Judgement` open each at the severity the catalog gives it and resolve it
as its kind says. `rules_file::load` reads it strictly with serde and `deny_unknown_fields`. Every rule has an `id` (1
to 64 lowercase letters, digits, `.` or `_`, unique in the file), a `kind`, a `metric` key and, for a metric with
subjects, a `subject`: one of the metric's subjects, or `each`, which stands for every one of them, each watched by an
alert of its own. Each kind takes its own fields and no others:

| Kind | Watches | Fields |
|---|---|---|
| `level` | a pool, named by `metric = "ai.pool.spent"` | `warning`, `critical` or both, whole percent above 5 and at most 100, warning below critical |
| `runway` | a pool, named the same way | `window` (at least `SHORTEST_RUNWAY_WINDOW`), `lead`, `severity` |
| `flag` | a metric whose unit is `flag` | `duration`, `severity` |
| `count` | a metric whose unit is `count`, except `one.paying` | `window` (over a metric counted by closed day, longer than `DAY_COUNT_LAG`), `reaches` (at least 1), `severity` |

A span is a whole number with no leading zero and a unit, `min`, `h` or `d`, of at most a year: `60min`, `24h`, `1d`. A
severity is `warning` or `critical`. A file that does not load is one `RulesFileError`: the rule's index among the tables
(`rules[2]`) and its id when it has a valid one, and one problem from a closed set. A problem names a field only by the
loader's own name for it; a key the loader does not know is told by its line. No key or value written in the file is
repeated, so the error is safe in a log line and in Sentry. A serde error is placed by the span toml gives it, matched
against where each rule's keys and values sit in the text.

### Rule kinds

`Rule::new` refuses a rule its kind does not fit (`Unfit::Metric`); a runway whose window is shorter than
`SHORTEST_RUNWAY_WINDOW`, ten readings at `AI_READ_EVERY` (`Unfit::RunwayWindow`), whose gap rule could never pass; and
a count of a metric counted by closed day whose window is not longer than `DAY_COUNT_LAG`, `DAY_SETTLE` and
`BACKEND_READ_EVERY` together (`Unfit::DayCountWindow`): a day's count stands at its day's close and is first read by
the first backend reading `DAY_SETTLE` after it, so a window no longer could pass before any reading holds it. The
loader says either window refusal as `window` holding a value it cannot take.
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
- **`flag`** fires once the flag has been up for `duration` less `FLAG_TOLERANCE`, half of `AI_READ_EVERY`, from the
  first sample of its run of samples at 1 to the latest reading: readings stamped by the wall clock a period apart may
  fall a millisecond short of it. A gap in the samples is not a fall: two samples at 1 with none at 0 between show it
  held between them. An open alert stays open while the flag is up and clears after `CLEAR_AFTER` readings in a row with
  it down; a reading up again starts that count over, so a fuse hovering at its cap stays one alert (spec R-10).
- **`count`** sums the samples whose instant lies after `now − window` and up to `now`, and fires while the sum reaches
  `reaches`. Each sample counts what no other sample of its metric counts: a step of events at the reading that took it,
  or a closed day's count at the instant the day closed, so a day's count holds the window for the window's length after
  its day closed, and a reading that counts several missed days at once never sums them into one window.

A `Firing` keeps the instant of the reading it judged (`read_at`) and the readings in a row toward `CLEAR_AFTER` (`lower`,
toward a fall, and `clear`, toward the clear), so a restart keeps them. A level, runway or flag evaluated again on the
reading its open firing judged, after a restart or a failed read, answers that firing unchanged, so `CLEAR_AFTER` counts
readings, not evaluations. `Unknown` changes nothing, the counts included.

### The life of an alert

An `Alert` is opened by a rule's first firing for a subject with none open, at its severity (INV-7). `update` takes each
later verdict: a higher severity rises at once (`Rose`), a lower one falls (`Fell`), a newer reading keeps it
(`Held`), the reading it holds already changes nothing (`Unchanged`), `Clear` resolves it, and `Unknown` leaves it as it
is. A resolved alert stays resolved; the next firing opens a new one. `peak` keeps the highest severity it reached.
`acknowledge(shown, now)` records the severity the pressed message last showed, which `alert_messages` keeps, and
covers that severity and the ones below: a rise the message never showed leaves the alert open, to be sent and repeated,
and an acknowledgement of what is covered already, or of a resolved alert, changes nothing.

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

### Where alerts are kept

Migration `0004_alerts` adds `alerts`, one row an alert: its rule, metric and subject, its severity, the reading it
judged and its counts toward `CLEAR_AFTER`, its facts by kind, its peak, acknowledgement and resolution, and what the
sink was last given, `sent_state`, `sent_severity`, `sent_highest`, `sent_repeat_at_ms` and the `message_id` an edit
changes. The partial unique index `alerts_open` is INV-7 in the database: one alert not resolved for a rule, metric
and subject, a subject of none included. `alert_messages` holds, for each message sent with the Acknowledge button, the
severity it last showed; `telegram_offset` the poller's next update id; `daily_samples` one row a UTC day, metric and
subject. Migration `0005_telegram_connected` adds `telegram_connected`, one row a chat told that the service writes to
it, keyed by its 32-byte `ChatDigest` alone, with when it was told.

`Lock::commit(Batch)` writes in one transaction a batch's changes, then its new alerts, then its deliveries, the offset
and the chat told, so an alert a batch resolves makes room for the one it opens for the same rule and subject. A chat
told keeps its first record. A delivery writes only what was sent, and upserts the message's shown severity when it
carries the button. `Lock::open_alerts` and `Lock::pressed(alert, message)` and `Lock::told(chat)` read on the lock's
session; `Session::unfinished` loads every alert whose resolution was not yet sent, oldest change first. A stored metric
or subject this build no longer knows loads as `Metric::Unknown`, which no rule watches and no source gives, so its
alert retires and its samples are in no history; any other row of `alerts` that does not decode is left out of
`Alerts::stored` and counted in `Alerts::undecodable`, which its loader writes as `store.read` with `what: alerts`,
`outcome: partial` and `cause: decode`.

### Evaluation

After a source's reading is kept, while the file holds a rule that reads the source, its loop loads the samples and day
counts the rules read (`Rules::reads`) on a session of its own, then, fenced on the lock's session, loads the open
alerts, judges them (`Judgement::new`) and commits what opened, changed and retired. It logs `rules.evaluate` with
`judged` and `unknown`, then a line for each alert opened, risen, fallen or resolved, and wakes the sender when any of
them is more than a newer reading. A history it cannot load is that failure's `store.*` line and no evaluation: judged
without its history, a count would clear. An evaluation the lock was lost under is `dropped`; one whose commit was cut
off is `store.record` with `outcome: unknown`, and wakes the sender, so what did land is sent at once.

### The sender

One loop, `send::Sender`, sends (spec §6.2). At each take of the lock it resolves every open alert no rule watches any
more (`Rules::retire`), with door `clock` and reason `retired`, and then, in a fenced read of its own so a failure never
holds the retirement back, reads whether the sink's chat was told (`Lock::told`). A read that fails is `store.read` with
`what: told` and is tried again at the loop's next turn; until a read succeeds in a term, the chat is not told. Each
message a pass owes is a `Letter`: first `Connected`, while a read found the chat not told, then each unfinished
alert's, asked what it is owed (`Alert::owed`), then each part of each unfinished report the sink has not taken
(`Session::unfinished_reports`), in order. A pass loads alerts, then reports, on one session of its own: a load of
alerts that fails ends the pass, to be tried again 5 s later; a load of reports that fails, `store.read` with `what:
reports`, holds no alert back: the pass sends the connected message and the alerts and no report, and loads reports
again 5 s later, their backoffs kept. A connected message backing off for its chat alone, like a chat not yet
read, holds back no alert: they are sent, and it follows. Every letter goes through the one loop: an alert's message is
sent by `deliver` and the connected one by `send`, quietly and with no button, and the record of it, `Alert::delivered`
or the chat told, commits fenced on the lock's session once the sink took it, so a crash between the two sends it again
(INV-5). A report's part is sent quietly with no button, carrying the sink it goes to, and recorded once the sink takes it
(`ReportDelivery::Part`), its last finishing the report as `sent`, so a crash between parts sends again only a part not
recorded. While the sink is not configured a resolution's record, and a report's, commits with no message, said as
`sink.send` with `outcome: spared`; a report whose numbers this build cannot read is never sent and finishes as
`undecodable`, said as `sink.send` with `outcome: undecodable` and as `store.read` with `what: reports`.

- New messages, escalations and repetitions are sent anew; an edit edits the message last sent, and one whose message is
  gone is sent anew, quietly; a resolution edits it, skipping one gone or refused for that message alone, and sends its
  quiet message; a collapse sends the quiet message alone.
- A refusal of one message backs off what it was for alone, the alert, the chat or the report (`About`); a failure of
  the sink itself (`Failure::stops_sending`) ends the pass and backs off every send. Each refusal is `sink.telegram`
  with `scope` (`message` or `sink`), the alert, kind and severity (the connected message: kind `connected` alone; a
  report's part: kind `report`, its `period` and `part`), `cause` and `backoff_ms`, reported at once and then hourly. A backoff is `DELIVERY_BACKOFF`, 5 s doubling to 5 min, counted
  from refusals in a row, and ends with the next message the sink takes.
- A record that fails, or whose outcome is unknown, after the sink took the message is `store.record` with `outcome:
  failed` or `unknown`; the message is owed again and backs off what it was for as a refusal of it does, on the same
  count, so a record that keeps failing does not give the sink the same message at every retry. The pass ends, to go
  on 5 s later with what is not backing off.
- Messages left past `UNSENT_AFTER`, the connected one and a report's parts included, a part waiting from when its
  report was built or the sink configured, whichever came later, are `sink.unsent`, once a pass at most, with how many
  and how long the oldest waited,
  and the cause of the latest refusal; reported at once and then hourly by its name alone.
- A record dropped because the lock was lost after the sink took the message is `sink.send` (or `sink.edit`) with
  `outcome: dropped` and `cause: lock_lost`; the next holder sends it again.

A pass begins when woken, by a reading's change (door `poll`), an acknowledgement (door `telegram`) or a report made
(door `clock`), or by the clock (door `clock`) at the earliest instant still ahead of the last pass: the end of the sink's backoff or of the backoff of an
alert still owed, an alert's next repetition while the sink is configured (`Alert::next_due`), or a minute. An instant
already past is never waited for, and the backoff of an alert no longer owed is dropped each pass. Every line of a call
to the sink carries the door, the alert, the kind, the severity, whether it rang and its outcome or cause at its top
level; the connected message's carries kind `connected` and no alert or severity, and a report's part kind `report`,
its `period` and its `part` from 1. While the sink is backing off, a wake waits for the backoff's end.

### Acknowledgement

While the lock is held and the Telegram values are set, `acknowledge::poll` loads the stored offset once each term and
long-polls from it. A poll that brought presses or moved the offset is judged fenced on the lock's session: each press
reads its alert and the severity its message showed, and `Alert::acknowledge` takes it, on the alert's current message
at the lower of that and the alert's severity now (`Alert::pressed`); the acknowledged alerts and the offset past the
poll commit together. Each press is one `alert.acknowledge` line, `acknowledged`, `covered`, `resolved`,
`unknown_alert` or `unknown_message`, and an acknowledgement wakes the sender, whose edit shows it. A poll whose commit
fails is polled again from the same offset; one whose commit was cut off wakes the sender too. A poll that fails is
`sink.telegram` with `scope: poll` and its cause, reported at once and then hourly, and the next waits out
`DELIVERY_BACKOFF`, 5 s doubling to 5 min, until a poll succeeds.

### Retention

`retention::run` runs a pass as the lock is taken and every hour after, on a session of its own, within 30 s, kept only
while the lock is held in the term it began (`Session::retain`, spec §4). `Retention::at(now)` names the UTC days to
roll, those that ended at least `DAILY_SETTLE` (1 h) ago, and the cutoff, the start of the UTC day 35 days ago. A pass
rolls at most 35 days without a daily row into `daily_samples`, the day's sum for `events.counted` and the last value of
every other metric, then deletes the samples of the oldest UTC day that ended by the cutoff, one day a pass. It logs
`samples.retain` with `days`, `daily` and `deleted`, `dropped` when the lock was lost, or `store.retain` with its cause.

### The daily report

While `ANALYTICS_TIME_ZONE` is set and not `malformed`, `report::Clock` runs (spec §7), only while the lock is held: at
each take of the lock, at the next `REPORT_AT` and at least each cycle, or, after makes that failed in a row, once
their backoff ends, `DELIVERY_BACKOFF`'s 5 s doubling to 5 min, until a make answers. It never computes a zone itself.
`Session::report_clock(zone, at)` asks the service's own database, the zone a bound parameter, first whether the zone
is one it takes: a name `pg_timezone_names` holds that `pg_timezone_abbrevs` does not, UTC and GMT aside, which mean the
same either way, since `AT TIME ZONE` reads an abbreviation as its fixed offset; the deploy's `analytics-db` step asks
the same. For one it does not take there is no clock, and the make fails with `cause: zone_unknown`, reported to
Sentry as `report.make`. Otherwise it answers `ReportClock`: the owner's 09:00 today once it has passed and yesterday's
until then, the date before it with that date's first instant and the next date's, and the next 09:00. Unless a report
of its kind is kept for that date or a later one (`Session::reported`, `period >=`), or this loop found that date kept
in this term already, it reads what the report reads (`ReportReads::new`, then `Session::observe`, one read-only
snapshot: the AI samples of the UTC day and of `STALE_AFTER` past it, the latest `one.paying`, each source's reading
instants from the last before the date or the UTC day began, whichever is earlier, the seven days' counts, and every
alert not resolved before the date), assembles `DailyReport::new` in the domain from them and the sources configured,
and keeps it fenced on the lock's session (`Lock::keep_report`, an insert guarded by the same `period >=` and `ON
CONFLICT DO NOTHING` on kind and period), then wakes the sender. So a date the service was down across is never
reported, a restart makes no second report, and a wall clock stepped back across 09:00 makes no report for a date
older than one kept. A row deleted is made again only once the lock is taken again before the next 09:00. Each make is
one `report.make` line, door `clock`, with the kind, the period once the clock answered, and its outcome: `made` with
the parts it renders in, `exists`, `dropped` with `cause: lock_lost`, or `failed` or `unknown` with its cause, after
that failure's `store.connect`, `store.read` (`what: report`) or `store.record` line, or `failed` with `cause:
zone_unknown` alone. No line carries the zone.

`DailyReport` holds only typed values: `Read<T>` for a number from samples, `Current`, `Stale` with its reading or
`NotRead`, by its source's `STALE_AFTER` before the instant the number stands for; `Count` for a closed day's count,
`NotCounted` or `NotRead`; `Week` for the seven days' sum and how many were counted; `AiMoney::unread`, the time the AI
source was stale in the UTC day its money covers, which the fuses' paused time and the background hour's peak may have
missed; the alert lines and stale `Stretch`es, each list cut at its bound and the rest counted. A source not configured
has every number `NotRead` and no stale stretch; one configured with no reading by the build has every number `NotRead`
too, and is stale the whole date. Migration `0006_reports` adds `reports`, one row a kind and period: when it was built,
its numbers as JSON (`storage::reports::Numbers`, every label from a closed set and every field known, or the row is
undecodable), the parts the sink took and when, and how it finished, `sent`, `spared` or `undecodable`. Reports are kept
for as long as the service runs.
