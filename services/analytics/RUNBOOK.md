# Operating the analytics service

The analytics service runs in production with its own database, `windmill_analytics`: it migrates that database,
holds its lock, checks in to Sentry once a minute while it holds it and, while it holds it, reads its sources and keeps
what it read: the AI service's budgets door once a minute while its reader secret is set, and the backend's database
every 15 minutes while its reader's password and the owner's time zone are set. After each reading it judges the rules
of the image's `config/rules.toml`, which ships the owner's catalog ([The alerts](#the-alerts)), and while its three
Telegram values are set it sends the alerts they open to the owner and takes the owner's Acknowledge presses. While the
owner's time zone is set it makes the daily report each morning at 09:00 in that zone and sends it the same way
([When the daily report does not arrive](#when-the-daily-report-does-not-arrive)). The deploy
passes it the three from the repository's secrets, all three or none
([Connect it to Telegram](#connect-it-to-telegram)), and the service tells each chat once, for each token, that it
writes to it. The [architecture](ARCHITECTURE.md) explains the lock, the cycle and health; the
[specification](../../docs/foundation/analytics-service.md) what the service is for. Its database, its
container and how a deploy treats it belong to the
[deployment runbook](../../deploy/README.md#the-analytics-service).

## Build and local checks

Run from `services/analytics`. Rustup reads the pinned toolchain. The storage, source and service tests need a
disposable PostgreSQL 16 in `ANALYTICS_TEST_DATABASE_URL`, whose role is a superuser, as CI's `postgres` is: it
creates, alters and drops databases, ends sessions and creates `windmill_analytics_reader`. Each test makes databases
of its own and drops them. The backend source's tests build the backend's database from `services/accounts/migrations` and
provision the reader on it with `deploy/analytics-db/reader.sql`, both through `psql`, which must be on the
`PATH`; the reader's role and its two sessions belong to the whole server, so those tests take turns.

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
ANALYTICS_TEST_DATABASE_URL=postgresql://postgres:<password>@127.0.0.1:<port>/postgres cargo test --workspace --locked
```

`python3 deploy/test/analytics_db_test.py`, from the repository root, provisions
`windmill_analytics` beside the subscription and AI ledgers on the production compose file's Postgres and
needs Docker with compose. `python3 deploy/test/analytics_reader_test.py` builds the backend's database from
`services/accounts/migrations` there, provisions the reader on it and calls every function as the reader, as Analytics CI's
`backend-reader` job does.

## What it logs

Every line is one JSON object on stdout with `timestamp`, `level`, `message`, `operation` and
`product: analytics`. Nothing in a line or a Sentry report carries the database URL, a password, a driver's
message or a panic's message.

| `operation` | Level | When | Fields |
|---|---|---|---|
| `service.start` | INFO | its signal handlers are in place and its rules file loaded | `release`, `sentry` (whether a DSN is set), `ai` (whether the AI source is set), `backend` (whether the backend source is set), `telegram` (whether the Telegram values are set), `report` (whether the daily report is made: `ANALYTICS_TIME_ZONE` set and not `malformed`), `rules` (how many rules the file holds) |
| `config.load` | ERROR | the rules file could not be taken, and the service stops | `cause` (below), `rule` (its index among the `[[rules]]` tables), `id` (when the rule has a valid one), `field` (by the loader's own name) or `line` (for a key it does not know or a layout it cannot parse), `sentry_event_id` |
| `store.migrate` | INFO | its database is migrated | `outcome: ok`, `duration_ms` |
| `lock.wait` | INFO | another session holds the lock; it asks again every 5 s and logs this once until it takes it | |
| `lock.held` | INFO | it took the lock | |
| `lock.lost` | WARN | a proof of the lock's session failed, or work cut off on it closed it (that work's `store.*` line says why, and no `store.lock` follows), so it holds nothing and will ask again 5 s later | |
| `cycle.stalled` | WARN | a tick found a loop past its bound, so it did not check in | `stalled`, the loop's name: `lock`, `ai`, `backend`, `sender`, `telegram`, `retention` or `report` |
| `source.read` | INFO | a reading of a source succeeded and was kept | `door: poll`, `source: ai` or `backend`, `outcome: ok`, `samples` (every value it kept, its closed days' and its step's included), `days` (for `backend`, the closed days it kept), `duration_ms` |
| `source.read` | WARN | a reading left a pool unread, every time; the rest of it is kept | `door: poll`, `source: ai`, `outcome: partial`, `cause: ambiguous_budget`, `ambiguous` (the pools left unread, comma-separated), `samples`, `duration_ms`, `sentry_event_id` when this one was reported |
| `source.read` | ERROR | a reading failed, every time | `door: poll`, `source: ai` or `backend`, `outcome: failed`, `cause`, `stale` (whether the source is stale after it; absent when its own database could not keep the reading), `duration_ms`, `sentry_event_id` when this one was reported |
| `source.read` | WARN | a reading was not kept because the lock was lost after it began; never reported | `door: poll`, `source: ai` or `backend`, `outcome: dropped`, `cause: lock_lost`, `duration_ms` |
| `rules.evaluate` | INFO | a kept reading's rules were judged and what they changed committed | `door: poll`, `source`, `outcome: ok`, `judged` (the subjects judged), `unknown` (those that answered unknown), `duration_ms` |
| `rules.evaluate` | WARN | an evaluation was not kept because the lock was lost after it began; never reported | `door: poll`, `source`, `outcome: dropped`, `cause: lock_lost`, `duration_ms` |
| `alert.open`, `alert.escalate`, `alert.fall`, `alert.resolve` | INFO | an alert opened, rose, fell or resolved | `door` (`poll`, or `clock` for a rule retired as the lock was taken), `alert` (its id), `rule`, `metric`, `subject`, `severity` (for `alert.resolve` the highest it reached), `reason` on `alert.resolve`: `clear` or `retired` |
| `alert.acknowledge` | INFO | a press on an Acknowledge button was taken, with the poll's offset | `door: telegram`, `alert`, and for an alert and message it holds `rule`, `metric`, `subject` and `severity` (what the pressed message showed; for the alert's current message, the lower of what was recorded for it and the alert's severity now); `outcome`: `acknowledged`, `covered` (an earlier acknowledgement covers it), `resolved`, `unknown_alert` or `unknown_message`; `duration_ms` |
| `sink.send` | INFO | Telegram took a message; a resolution or a report was recorded while the Telegram values are unset; or a report whose numbers this build cannot read was marked done, never to be sent, after its `store.read` line with `what: reports` | `door` (the door that woke the pass), `alert`, `kind` (`new`, `escalation`, `repeat`, `edit`, `resolution` or `collapsed`; `connected` for the message that tells a chat the service writes to it, and `report` for a report, which name no `alert` or `severity`), `severity` (the alert's), `period` and `part` (a report's date, `YYYY-MM-DD`, and its part from 1, which a report spared or undecodable has none of), `loud`, `outcome: sent`, `spared` or `undecodable`, `duration_ms` |
| `sink.edit` | INFO | Telegram changed a message, or found it unchanged | as `sink.send`, with `outcome: edited` or `unchanged` |
| `sink.send`, `sink.edit` | WARN | Telegram refused a call; a resolution's edit refused for its message alone is skipped, and its quiet message still sent | as above, with `outcome: failed` and `cause` |
| `sink.send`, `sink.edit` | WARN | Telegram took a message, but the lock was lost before its record committed, so the next holder sends it again; never reported | as above, with `outcome: dropped` and `cause: lock_lost` |
| `sink.telegram` | ERROR | a refusal, every time; the alert, the connected message or the report, every send, or the poll for presses waits out its backoff | `door`, `scope` (`message`: this alert, the connected message or this report alone; `sink`: every send; `poll`: the poll for presses), for `message` and `sink` the `alert`, `kind` and `severity` (`kind: connected` alone for the connected message; `kind: report`, `period` and `part` for a report's part), `cause`, `backoff_ms`, `sentry_event_id` when this one was reported |
| `sink.unsent` | WARN | after a pass, at most once a pass, while the oldest message not sent has waited past 15 minutes | `door`, `unsent` (how many messages wait, the connected one and each report's parts not sent included), `oldest_s`, `cause` (the latest refusal's, or `none`), `sentry_event_id` when this one was reported |
| `telegram.poll` | WARN | a long poll failed; its `sink.telegram` line follows, and the next poll waits out `DELIVERY_BACKOFF`, 5 s doubling to 5 min, until one succeeds | `door: telegram`, `step` (`delete_webhook` or `get_updates`), `outcome: failed`, `cause`, `retry_after_s` on a `429`, `duration_ms` |
| `telegram.update` | INFO, WARN | an update was ignored, or a press accepted; WARN when its answer to Telegram failed | `door: telegram`, `outcome: ignored` with `reason` (`not_callback`, `other_chat`, `other_user`, `bad_data`), or `outcome: accepted` with `answer` (`answered` or the answer's cause), `duration_ms` |
| `samples.retain` | INFO | a retention pass committed, as the lock was taken and every hour after | `door: clock`, `outcome: ok`, `days` (UTC days rolled), `daily` (daily rows made), `deleted` (samples deleted), `duration_ms` |
| `samples.retain` | WARN | a retention pass was not kept because the lock was lost after it began; never reported | `door: clock`, `outcome: dropped`, `cause: lock_lost`, `duration_ms` |
| `report.make` | INFO | the daily report owed was made and kept, at the first turn after 09:00 in the owner's zone or as the lock was taken after it; or found kept already, for its date or a later one, once each take of the lock | `door: clock`, `kind: daily`, `period` (the owner's date it covers, `YYYY-MM-DD`), `outcome: made` with `parts` (the Telegram messages it renders in), or `outcome: exists`, `duration_ms` |
| `report.make` | WARN | a report was not kept because the lock was lost after it began; the next holder makes it; never reported | `door: clock`, `kind`, `period`, `outcome: dropped`, `cause: lock_lost`, `duration_ms` |
| `report.make` | ERROR | the service's own database failed while the report was asked for, read or kept, its `store.connect`, `store.read` or `store.record` line coming first and being the one reported; or, with `cause: zone_unknown` and no line before it, `ANALYTICS_TIME_ZONE` is not a zone the service takes, which this line reports. Makes that fail in a row are asked again after `DELIVERY_BACKOFF`, 5 s doubling to 5 min, until one answers | `door: clock`, `kind`, `period` (once the clock answered: absent after `store.connect`, a failed read of the clock and `zone_unknown`), `outcome: failed`, or `unknown` for a keep cut off that may have landed, `cause`, `sentry_event_id` when this one was reported, `duration_ms` |
| `store.connect`, `store.migrate`, `store.lock`, `store.read`, `store.record`, `store.retain`, `health.write`, `service.stop` | ERROR | a failure, every time it happens. `store.read` is a load from the service's own database that failed, named by `what`: `counts` (the backend's counts it holds, without which a backend reading reads nothing), `alerts`, `offset` (the Telegram poll's), `history` (the samples an evaluation judges), `told` (whether the chat was told that the service writes to it, read at a take of the lock after its retirement and tried again at the sender's next turn, while the chat waits untold and alerts are still sent), `report` (the daily report's clock, whether it is kept and what it reads, door `clock`) or `reports` (the reports the sender owes, loaded after its alerts: alerts do not wait on it, and the pass sends them and no report, loading reports again 5 s later). `store.record` is a write fenced on the lock's session that failed, a read inside its transaction included; a message the sink took whose record failed is owed again and backs off as a refusal of it does, 5 s doubling to 5 min, rather than going to the sink at every retry. `service.stop` is a stop that did not end within 5 s of its signal, and takes the place of the `INFO` line | `door` on every `store.*` line (`clock` for `store.migrate`, `store.lock` and `store.retain`), `cause`, `sentry_event_id` when this one was reported; from a loop that acts also `outcome` (`failed`, or `unknown` for a write cut off by its deadline or the connection, which may have landed and wakes the sender) and `duration_ms`, `what` on `store.read`, and from a source's loop `source` |
| `store.read` | WARN | a load of alerts or reports left out rows this build cannot read; every other row still loads, and a report left out is marked done, never sent | `door`, `what: alerts` or `reports`, `outcome: partial`, `cause: decode`, `undecodable` (how many rows), `sentry_event_id` when this one was reported |
| `service.panic` | ERROR | a panic | `location`, `sentry_event_id` |
| `service.stop` | INFO | it stopped on a signal | `signal` |

`cause` is a closed set. For `store.*`: `connection`, `timeout`, `protocol`, `decode`, `migration`,
`configuration`, `other`, or a five-character SQLSTATE, such as `57P01` for a session the server ended, `55000` for a
database that takes no connections and `28P01` for a refused password; `timeout` is a connection past 10 s, a
migration past 30 s, a statement on the lock's session, a reading's write, an alert's or a report's write, or a statement
of the report's clock past 2 s, a retention pass past 30 s. Work on the lock's session cut off (`timeout`, `connection`, `protocol` or `other`) closes that session,
whose state is no longer known, and the lock is taken again on a new one. `io` for `health.write`;
`timeout` for a stop past 5 s. For a failed `source.read` of `ai`: `timeout` (no answer within 10 s), `connect` (no
connection, an answer cut short, or an answer that is not HTTP), `status_<code>` (the door refused, such as
`status_401` for a reader secret it does not accept) and `decode` (an answer that is not the door's shape or not exact
money, past 4 MiB, or one the AI service never writes: a period that starts before the epoch or not before its end,
fuses that do not name each provider once, a background hour past 64 bits). For `backend`: `timeout` (the reading
past 60 s, or a statement the server cancelled), `connect` (no session, or one cut off without an answer), `decode`, or
the five-character SQLSTATE the backend's database answered, which the [section below](#when-the-backend-source-fails-or-goes-stale)
reads. A partial one has `ambiguous_budget` (two budgets of one pool in the period holding the read), a dropped one
`lock_lost`. For Telegram (`sink.*`, `telegram.*`): `timeout`, `connect` (a body cut short included), `decode`
(Telegram's JSON or its shape), `message_gone`, `chat_not_found`, `too_long`, `parse`, `empty`, `blocked` (the owner
blocked the bot) and `status_<code>` for any other refusal, never Telegram's description. For `config.load`:
`unreadable` (no file at `config/rules.toml` in the working directory, or one it cannot read), `layout`,
`unknown_field`, `invalid`, `missing`, `not_taken` (a field the rule's kind does not take), `unknown_kind`,
`unknown_metric`, `unknown_subject`, `wrong_metric` (a kind on a metric it cannot watch), `shares` (a level's share
not above 5 or past 100, or a warning not below its critical) and `duplicate_id`.

A reading the service keeps writes its samples and its source's last good read on a session of its own. When that
fails, the `store.connect` or `store.record` line, with the reading's `source` and `duration_ms`, is the reading's line
and no `ok` follows it; a reading whose source failed still writes its failed `source.read`, without `stale`. A reading
begun before the process lost the lock is not kept either, even once it holds the lock again, and says `dropped`.
`samples` and `days` count what the reading added: a closed day another reading kept first adds nothing.

A value the service cannot use stops it before it logs: `analytics: ANALYTICS_DATABASE_URL`, `analytics: SENTRY_DSN`,
`analytics: SENTRY_ENVIRONMENT`, `analytics: AI_INTERNAL_URL` (set without the secret, or not a bare `http` or `https`
origin) or `analytics: AI_READER_SECRET` (set without the address, or not 32 to 256 letters, digits, `_` or `-`),
`analytics: ANALYTICS_READER_DATABASE_URL` (set with a time zone, and not a `postgresql://` URL), `analytics:
ANALYTICS_TELEGRAM_TOKEN`, `analytics: ANALYTICS_TELEGRAM_CHAT_ID` or `analytics: ANALYTICS_TELEGRAM_OWNER_ID` (the
first of the three, in that order, that is unset while another is set, or that it cannot use: a token of other than
letters, digits, `:`, `_` or `-`, a chat id that is not a nonzero 64-bit integer, an owner id that is not a positive
one), then `analytics: ANALYTICS_TELEGRAM_API_URL` (not `https://`, nor `http://` to a loopback or private address) on
stderr, exit code 1; `analytics: tls` when its HTTP client cannot be built. A rules file it cannot take stops it after
one `config.load` line, with `analytics: config.load` on stderr, exit code 1. A loop that ended on its own stops it with
`analytics: loop_ended`, exit code 1.

## What it reports to Sentry

The service shares the backend's Sentry project and `SENTRY_ENVIRONMENT`; its release is the commit its
image was built from.

- **Issues.** `store.connect`, `store.migrate`, `store.lock`, `store.read`, `store.record`, `store.retain`,
  `health.write`, `service.stop`, `config.load`, `source.read` (a failed or a partial reading), `sink.telegram`,
  `sink.unsent` and `report.make` (with `cause: zone_unknown` alone), each an event whose message is the name, tagged
  `operation` and `cause`. Most carry a label too, and are grouped by the name, the label and the cause: `source.read`
  its `source`, `sink.telegram` its `scope`, and every `store.*` and `report.make` its `door`, with a load's `what` and
  a reading's `source` as further tags. Each is reported at once, then at
  most once an hour for its name, label and cause while it lasts: a source that fails for a day sends 24 events, and a
  cause it changes to is reported when it first appears. `sink.unsent` is grouped and kept to once an hour by its name
  alone, its cause a tag. `config.load` is tagged with its `rule`, `id`, `field` and `line` where it has them. The log
  line is written every time.
  `service.panic` is an unhandled `panic` exception whose value is `panicked at <file>:<line>`, with the
  stack up to the panic.
- **Logs.** Every line above, as Sentry Logs.
- **The Cron Monitor `analytics-cycle`.** An `ok` check-in once a minute, sent by the cycle loop while the
  service holds the lock and every loop made progress within its bound. Each check-in carries the monitor's
  configuration, so the first one creates it: an interval of 1 minute, a margin of 2 minutes and a maximum
  runtime of 1 minute. The margin covers a deploy replacing the container and a lock taken again after a
  lost session, both well under a minute, beside a tick that comes late; the maximum runtime is Sentry's
  least and bounds only in-progress check-ins, which the service never sends. A process that stops, panics,
  waits for the lock, has lost it, or whose lock loop has stalled sends nothing. The monitor is disabled in
  Sentry, which drops every check-in ([spec](../../docs/foundation/analytics-service.md) R-11), so nothing
  marks it missed: a dead service shows as a daily report that does not arrive. Enabled in Sentry's Crons, it
  is marked missed 3 minutes after the last check-in, and an alert rule set there sends a miss to the owner;
  neither needs a change here.

## Read its logs on the host

From `~/windmill`:

```sh
docker compose ps analytics
docker inspect --format '{{json .State.Health}}' "$(docker compose ps -q analytics)"
docker compose logs --since 1h analytics
docker compose logs --since 1h analytics | grep -E '"operation":"(lock\.|store\.|cycle\.|service\.)'
docker compose logs --since 1h analytics | grep '"operation":"source.read"' | tail -5
docker compose logs --since 24h analytics | grep -E '"operation":"(rules\.|alert\.|sink\.|telegram\.|samples\.|report\.)'
```

A healthy container has logged `service.start`, `store.migrate` and either `lock.held` or `lock.wait`, and, holding
the lock, a `source.read` line for `ai` each minute with `ai: true` and one for `backend` as it took the lock and every
15 minutes after with `backend: true`.

What it kept, as its own role, which asks for `ANALYTICS_DB_PASSWORD` from `.env`:

```sh
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "select * from sources"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select metric, subject, value from samples where read_at_ms = (select max(read_at_ms) from samples)
  order by metric, subject"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select day, metric, subject, value, to_timestamp(closes_at_ms / 1000.0) as closed from day_counts
  where day >= current_date - 3 order by day, metric, subject"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "select event_id from events_cursor"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select id, rule, subject, severity, peak, acknowledged_severity, to_timestamp(resolved_at_ms / 1000.0) as resolved,
         sent_state, sent_severity, sent_highest, to_timestamp(sent_repeat_at_ms / 1000.0) as repeat_at, message_id
  from alerts order by id desc limit 20"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "select * from telegram_offset"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select encode(chat_digest, 'hex') as chat, to_timestamp(told_at_ms / 1000.0) as told from telegram_connected"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select day, count(*) from daily_samples group by day order by day desc limit 5"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select id, kind, period, to_timestamp(built_at_ms / 1000.0) as built, parts_sent,
         to_timestamp(sent_at_ms / 1000.0) as sent, finished, to_timestamp(finished_at_ms / 1000.0) as finished_at
  from reports order by period desc limit 7"
```

An alert whose `sent_state` is `resolved` is owed nothing. Its state is `resolved` once `resolved` is set, else
`acknowledged` while `acknowledged_severity` covers `severity`, else `open`. While the sink is configured any other alert
is still owed a message, and the sender's lines say why it waits, when its `sent_state` is empty (a new message, or
one quiet resolution if it already resolved); when its state is `resolved` (a resolution); when its `severity` is above
`sent_highest` (an escalation); when its state is `open` at `critical` and `sent_repeat_at_ms` has passed (a
repetition); or when its state or `severity` differs from `sent_state` or `sent_severity` (an edit). While the sink is
not configured only a resolved alert is owed, and its record is kept as spared, with no message.

## The alerts

The image's `config/rules.toml` holds the owner's catalog, eight rules
([spec](../../docs/foundation/analytics-service.md) §5.3; each in [What each alert means](#what-each-alert-means));
none warns that a pool will run out before it reaches a share of its limit (spec R-9). Its AI rules are judged after
each reading of the AI service, once a minute, and `one.refund` and the three on feedback after each reading of the
backend, every 15 minutes; while a source is stale its rules answer unknown and no alert of it opens, changes or
resolves. A message's first line
says what happened, `Warning`, `Critical`, `Rose to critical`, `Still critical` or `Resolved`, with the rule's id, and
its second the metric and subject; then the facts its rule fired with, `Read:` for the reading it judged, `Opened:`
and, as they happen, `Acknowledged:` and `Resolved:` with the highest severity it reached, every instant in UTC. An open
alert's message carries the Acknowledge button. A warning is sent once, quietly. A critical rings and is sent again
every 30 minutes as `Still critical` until Acknowledge is pressed, it falls to a warning or it resolves. A warning
that first rises to critical is sent anew as `Rose to critical`, ringing; a critical that fell to a warning and rises
again is edited quietly, and repeats 30 minutes later. A resolution edits the message and sends one quiet `Resolved`
with the highest severity the alert reached.

An alert's lines are `alert.open`, `alert.escalate`, `alert.fall` and `alert.resolve` with its `rule` and `alert` id,
each after the `rules.evaluate` of the reading that changed it; its messages are the `sink.send` and `sink.edit` lines
with that `alert` id. From `~/windmill`, a rule's lines and its latest alerts:

```sh
docker compose logs --since 24h analytics | grep -F '"rule":"ai.free_day.level"'
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select id, subject, severity, peak, to_timestamp(opened_at_ms / 1000.0) as opened,
         to_timestamp(acknowledged_at_ms / 1000.0) as acknowledged, to_timestamp(resolved_at_ms / 1000.0) as resolved
  from alerts where rule = 'ai.free_day.level' order by id desc limit 5"
```

What its rule read: a pool's latest reading in nano-USD and milliseconds (`free_day`, `free_month` or
`background_month`), the fuses' latest reading, and the refunds and the feedback of the latest closed days:

```sh
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select to_timestamp(read_at_ms / 1000.0) as read, metric, value from samples
  where metric like 'ai.pool.%' and subject = 'free_day' and read_at_ms = (
    select max(read_at_ms) from samples where metric like 'ai.pool.%' and subject = 'free_day')
  order by metric"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select to_timestamp(read_at_ms / 1000.0) as read, metric, subject, value from samples
  where metric in ('ai.fuse.paused', 'ai.fuse.spent') and read_at_ms = (
    select max(read_at_ms) from samples where metric in ('ai.fuse.paused', 'ai.fuse.spent'))
  order by metric, subject"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select day, value, to_timestamp(closes_at_ms / 1000.0) as closed, to_timestamp(read_at_ms / 1000.0) as read
  from day_counts where metric = 'one.periods_refunded' order by day desc limit 3"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select day, subject, value, to_timestamp(closes_at_ms / 1000.0) as closed, to_timestamp(read_at_ms / 1000.0) as read
  from day_counts where metric = 'feedback.kept' order by day desc, subject limit 9"
```

## What each alert means

One entry for each rule of the catalog. Why the owner wants each is in the
[spec](../../docs/foundation/analytics-service.md) §5.3, and which alerts repeat is its ruling R-5.

### `ai.free_day.level`

- **Fires** when the free day's pool, which every free person and anonymous phone draws on, has spent and held 80% of
  its limit, as `Warning`, or 95%, as `Critical`. Run out, it refuses them as `free_day_exhausted` until it resets at
  00:00 UTC ([ai-service.md](../../docs/foundation/ai-service.md) §5.3).
- **Its message** shows `Used:`, what is spent and held of the limit with its share, then `Spent:` and `held:` apart,
  and `Resets:`, when the pool's day ends.
- **Rings**: a warning never; it is sent once. A critical rings and is sent again every 30 minutes as `Still critical`
  until Acknowledge is pressed, it falls to a warning or it resolves. A warning's first rise is sent anew as
  `Rose to critical`, ringing; a rise back after a fall is a quiet edit that repeats 30 minutes later.
- **Clears**: a critical falls to a warning, by an edit, after 3 readings in a row at 90% or below; the alert resolves
  after 3 in a row at 75% or below, or at the first reading after the pool resets.
- **What to do**: read what draws on the pool with **Ops · AI ledger read**, `budgets` for the pool and `since` for the
  calls that ended since an instant ([deploy README](../../deploy/README.md#read-the-ai-ledger)). To keep free
  AI open until the reset, raise the `limit` of `day_pool` in both rows that carry it, `anonymous` and `free`, in
  `services/ai/config/tiers.toml`, through a reviewed change and deploy
  ([AI runbook](../ai/RUNBOOK.md#change-policy-or-rotate-credentials)). The new limit governs the pool's current day
  from the restart that loads it ([ai-service.md](../../docs/foundation/ai-service.md) §5.1, R-13), and the next
  readings judge the share against it; the same change updates the limit that ai-service.md §3 states. Otherwise the
  pool refuses until it resets, and the alert resolves then.

### `ai.free_month.level`

The same as `ai.free_day.level` for the free month's pool, which refuses as `free_month_exhausted` until the UTC month
ends: the same shares, message, rings and clearing, and the same actions on `month_pool` in place of `day_pool`.

### `ai.background_month.level`

- **Fires** when the shared background month's pool, Windmill's own cost of work nobody waits on, has spent and held
  95% of its limit, as `Warning`. The rule holds no critical.
- **Its message** shows the same lines as a free pool's.
- **Rings**: never. It is sent once.
- **Clears**: after 3 readings in a row at 90% or below, or at the first reading after the pool's month resets.
- **What to do**: nothing waits on it. Its limit is an amount the owner ruled
  ([Echoes on the AI service](../../docs/foundation/echoes-on-ai-service.md) R-4; ai-service.md R-18), so raising it,
  for Echoes to go on deriving this month, is the owner's call: `month` under `[background]` in `tiers.toml`, raised as
  a free pool's limit is, in a change that also updates those rulings, ai-service.md §3, Echoes on the AI service §11
  and the value `services/ai/crates/server/tests/policy.rs` pins. Otherwise the pool refuses background work until the
  month ends, Echoes defers its pages meanwhile (Echoes on the AI service §5), and the alert resolves then.

### `ai.fuse.open`

- **Fires**, one alert for each provider, `anthropic` and `openai`, as `Critical` once the AI service's fuse for that
  provider has been open for a minute, at the second reading in a row that finds it open. The fuse opens when what the
  provider's calls cost over the trailing hour passes `hourly_fuse` in `services/ai/config/tiers.toml`, and every call
  to that provider is refused as `paused` until that sum falls ([ai-service.md](../../docs/foundation/ai-service.md)
  §5.7).
- **Its message** names the provider in its second line, `ai.fuse.paused · anthropic`, and shows no amount; what the
  reading held of the hour's spend is in its samples ([The alerts](#the-alerts)).
- **Rings** and is sent again every 30 minutes as `Still critical` until Acknowledge is pressed or it resolves; the rule
  holds no warning to fall to.
- **Clears** after 3 readings in a row with the fuse closed. A reading with it open again starts that count over, so a
  fuse hovering at its cap stays one alert (spec R-10).
- **What to do**: the AI service reports `provider.fuse` to Sentry, a warning tagged with the provider, at most once a
  minute while calls to that provider meet the open fuse ([ai-service.md](../../docs/foundation/ai-service.md) §5.7;
  [AI runbook](../ai/RUNBOOK.md#shutdown-recovery-and-acceptance)). Read what spent the hour with **Ops · AI ledger
  read**, `since` the epoch milliseconds of an hour ago
  ([deploy README](../../deploy/README.md#read-the-ai-ledger)). The fuse closes by itself as the hour's spend
  falls; Acknowledge stops the repetition meanwhile. A raised `hourly_fuse`, changed as a pool's limit is
  ([AI runbook](../ai/RUNBOOK.md#change-policy-or-rotate-credentials)), decides calls from the restart that loads it,
  in a change that also updates `HOURLY_FUSE` in ai-service.md §9, the fuse Echoes on the AI service §11 names and the
  value `services/ai/crates/server/tests/policy.rs` pins.

### `one.refund`

- **Fires** as `Warning` once a closed day in the owner's time zone counted at least one paid period of Windmill One
  refunded. It opens at the first backend reading 6 hours after that day closed. A day first read more than a day after
  it closed, as after the backend could not be read that long, raises nothing.
- **Its message** shows `Counted:`, the refunded periods it counted; its second line is the metric alone,
  `one.periods_refunded`.
- **Rings**: never. It is sent once.
- **Clears** at the first backend reading a day after the day closed.
- **What to do**: Windmill acts on the refund by itself. Access and the period's remaining funded allowance end when
  the store reports the refund, and spent allowance is not recovered
  ([subscriptions spec](../../docs/foundation/subscriptions.md) R-5); the backend closes the period's AI grant at the
  refund (§6.3 there). The counted days are in `day_counts` ([The alerts](#the-alerts)). No runbook action learns
  which account was refunded: the alert and this service hold only each day's count, and the subscription
  service's lookup starts from an account id
  ([subscription runbook](../subscriptions/RUNBOOK.md#1-look-up-an-accounts-subscription)).

### `feedback.roadmap_report`

- **Fires** as `Warning` once a closed day in the owner's time zone counted at least one report of a public roadmap. It
  opens at the first backend reading 6 hours after that day closed, so in the morning after the report. A day first read
  more than a day after it closed, as after the backend could not be read that long, raises nothing: read the reports of
  those days yourself.
- **Its message** shows `Counted:`, the reports of that day; its second line is `feedback.kept · roadmap-report`. It
  holds no word of a report, no roadmap and no person, since this service reads none.
- **Rings**: never. It is sent once.
- **Clears** at the first backend reading a day after the day closed, whether or not anybody acted on the report. A report
  of the next day opens an alert of its own.
- **What to do**: [When a report comes in](../roadmap/RUNBOOK.md#when-a-report-comes-in), all of it: read the report, look
  at the roadmap, decide by the terms, close it and its copies, write to its owner.

### `feedback.coach_answer`

- **Fires**, **rings** and **clears** as [`feedback.roadmap_report`](#feedbackroadmap_report) does, for a day with at
  least one report of an answer of Coach's.
- **Its message** shows `Counted:`, the reports of that day; its second line is `feedback.kept · coach-answer`.
- **What to do**: step 1 of [When a report comes in](../roadmap/RUNBOOK.md#when-a-report-comes-in). Nobody else saw the
  answer, so there is nothing to close: what is wrong with it is mended in Coach.

### `feedback.other`

- **Fires**, **rings** and **clears** as [`feedback.roadmap_report`](#feedbackroadmap_report) does, for a day with at
  least one feedback that is neither of the two reports.
- **Its message** shows `Counted:`, how many came that day; its second line is `feedback.kept · other`.
- **What to do**: read them, on the host in `~/windmill`, and answer whoever left an `email`. They are somebody's words:
  copy no part of them into a ticket, a chat or a log.

  ```sh
  docker compose exec -T db psql -U windmill windmill -XAc "
    select id, ts, email, message from feedback
    where coalesce(context, '') not in ('roadmap-report', 'coach-answer') and ts > now() - interval '7 days' order by ts"
  ```

## When the service is down or stuck

1. **Is the service meant to run?** A deploy whose `ANALYTICS_DB_PASSWORD` is empty prints `NOTE analytics
   service: ANALYTICS_DB_PASSWORD is not set, so its database is not provisioned and the service is not
   started`, and touches neither. One whose secret is not 64 lowercase hex characters, or that cannot pin an
   analytics image, touches neither too, keeps the live `.env`'s `ANALYTICS_` lines, prints `FAIL analytics
   service: <why>, so its database is not provisioned and the service is not started; …` and ends red once
   everything else has deployed. A container started by an earlier deploy keeps running on what it was given;
   stop it with `docker compose stop analytics` when the service is meant to be off.
2. **Is it running?** `docker compose ps analytics`. A container that restarts in a loop says why on stderr:
   a variable's name, `config.load` (its `config.load` line names the problem), `loop_ended` or a panic's
   `service.panic` line. `docker inspect --format
   '{{.State.OOMKilled}}'` on it is `true` when it reached its memory limit.
3. **Did it migrate?** A container that logs `store.migrate` with a `cause` and no `outcome: ok` has not
   migrated and is not ready; it tries again 5 s after each failure. `timeout` there means an attempt passed
   30 s, as one does while another session holds the migration's own advisory lock: the query in step 5 lists
   every session holding an advisory lock on the service's database, that one included.
4. **Does it hold the lock?** The last of `lock.held`, `lock.wait` and `lock.lost` in its log says. After
   `lock.lost` the `store.lock` and `store.connect` lines name the database's answer by `cause`, or, with no
   `store.lock`, the `store.*` line just before it names the work cut off on the lock's session; the service
   asks again every 5 s and logs `lock.held` once the database answers. Check the database with `docker
   compose ps db` and `docker compose logs --since 1h db`.
5. **Who holds it, when it waits?** Every session of the service names itself `analytics`. As the backend's
   role, on its own database, which sees every database's sessions:

   ```sh
   docker compose exec -T db psql -U windmill windmill -XAc "
     select a.pid, a.application_name, a.client_addr, a.backend_start, a.state
     from pg_locks l join pg_stat_activity a using (pid)
     where l.locktype = 'advisory' and l.granted
       and l.database = (select oid from pg_database where datname = 'windmill_analytics')"
   ```

   A session that belongs to no running container is ended with `select pg_terminate_backend(<pid>)`; the
   waiting service takes the lock at its next ask, within 5 s, and logs `lock.held`.
6. **Is the cycle stalled?** `cycle.stalled` names the loop past its bound. `docker compose restart analytics`
   starts the process again.
7. **Did the check-in leave?** A running service that holds the lock and logs no `cycle.stalled` sends a
   check-in each minute. `sentry` is `false` on `service.start` when the container has no `SENTRY_DSN`; a DSN
   Sentry does not accept, or a host that cannot reach Sentry, leaves no trace in the service's log.

## When the rules file does not load

The service stops at start with `analytics: config.load` and one `config.load` line naming the problem by `cause`, the
rule by `rule`, its index among the `[[rules]]` tables counted from 0, and `id`, and the field by `field` or the place by
`line`. The image carries `config/rules.toml` in `/srv/analytics`, so `unreadable` means an image built without it or a
container whose working directory was changed. Any other cause is the file in the commit the image was built from; fix
it there, since the image is the only copy the container reads.

## Connect it to Telegram

The service sends to one chat, the owner's private chat with the bot, and takes presses from one Telegram user, the
owner. It reads three GitHub secrets, which the deploy passes to it all three or none: `ANALYTICS_TELEGRAM_TOKEN` (the
bot's token from BotFather), `ANALYTICS_TELEGRAM_CHAT_ID` and `ANALYTICS_TELEGRAM_OWNER_ID`. None of them goes into a
file, a chat, an issue or a command's arguments, where a shell history or `ps` would keep it.

1. Create the bot with BotFather's `/newbot` and keep the token it gives you in your password manager.
2. Open the bot in Telegram and send it any message, so the chat exists and holds an update to read. Do this while the
   service holds no token for this bot: a running service polls the same bot and takes the update first.
3. On your own machine, read the token without echoing it and ask Telegram who wrote to the bot. The URL goes to curl on
   its stdin, so the token never appears in a command's arguments:

   ```sh
   read -rs TOKEN
   printf 'url = "https://api.telegram.org/bot%s/getUpdates"\n' "$TOKEN" | curl -s --config - |
     jq '.result[] | .message // empty | {chat: .chat.id, owner: .from.id}'
   unset TOKEN
   ```

   In the owner's private chat with the bot, `chat` and `owner` are the same number: the owner's user id.
4. Set each secret, giving gh the value when it asks for it, never with `--body`:

   ```sh
   gh secret set ANALYTICS_TELEGRAM_TOKEN
   gh secret set ANALYTICS_TELEGRAM_CHAT_ID
   gh secret set ANALYTICS_TELEGRAM_OWNER_ID
   ```

5. Run the deploy. The service logs `service.start` with `"telegram":true`, and the chat receives one quiet message with
   no button: **Connected**, then `Alerts from Windmill analytics come to this chat, and are acknowledged here.` Its line
   is `sink.send` with `kind: connected` and `outcome: sent`. The service records the chat by a digest of it, HMAC-SHA256
   keyed by the token over the chat's id, never the id itself, so a later deploy with the same token and chat sends
   nothing; a new token or chat is told once more. A crash between the send and its record can tell the chat twice.

The deploy checks the three before it renders them, in forms the service always takes: the token is digits, `:` and 20
to 100 of `A-Za-z0-9_-`; the chat a nonzero integer and the owner a positive one, each of at most 18 digits with no
leading zero. Once any is set, a set with one unset or malformed is rendered as all three empty, and the render step
writes a warning that names each value at fault and never a value, for example
`::warning::The analytics service sends nothing to Telegram: unset or malformed: ANALYTICS_TELEGRAM_OWNER_ID`. The
rest of the deploy goes on; the service runs, logs `"telegram":false` and sends nothing. Set the named secrets again
and deploy.

## Rotate the bot's token

Rotate it when it may have leaked, or when a send fails with `status_401`.

1. In BotFather, `/revoke` the bot's token. The old one stops working at once: until the deploy, every send and poll
   fails with `status_401` and backs off, and alerts wait to be sent.
2. `gh secret set ANALYTICS_TELEGRAM_TOKEN` with the new token at the prompt.
3. Run the deploy. Compose recreates the container with the new token; the chat's digest changes with the token, so the
   chat receives **Connected** once more, then every alert that waited.

## When an alert is not delivered

The sender writes `sink.telegram` for each refusal, with `scope` and `cause`, and reports it at once, then at most once
an hour for its scope and cause. With `scope: message` only that alert waits, backing off 5 s, 10 s, 20 s and so on to 5 minutes,
while the others are sent; with `scope: sink` every send waits the same way. Each alert's latest state is sent once
Telegram takes it, so an alert that opened and resolved meanwhile arrives as one quiet resolution saying the highest
severity it reached. Past 15 minutes unsent, `sink.unsent` says how many wait and for how long. By `cause`:

- **`status_401`**: the token was revoked in BotFather or is not a bot's. Set a new one and deploy
  ([Rotate the bot's token](#rotate-the-bots-token)).
- **`blocked`** or **`status_403`**: the owner blocked the bot, or the bot may not write to the chat. Unblock it in
  Telegram; sends resume at the next try.
- **`chat_not_found`**: `ANALYTICS_TELEGRAM_CHAT_ID` is not a chat the bot can write to; the owner must have started a
  chat with the bot. It backs off each message alone, the connected one included, so every alert waits.
- **`status_429`**: Telegram holds the chat longer than 5 s; the backoff owns the wait.
- **`timeout`**, **`connect`** or **`status_5xx`**: Telegram or the host's network. Nothing to do; it retries.
- **`too_long`**, **`parse`** or **`empty`**: a message the renderer made that Telegram refused, a defect: the line
  names the alert, kind and severity, or a report's period and part, and that alert or report waits while others are
  sent.

A press on Acknowledge is one `telegram.update` with `outcome: accepted` and one `alert.acknowledge`. A press made while
the service was down or waiting for the lock is taken once it holds the lock, while Telegram still keeps it, for 24
hours; past that it is lost, and pressing again takes it. `telegram.update` with `reason: other_user` or `other_chat`
is a press from someone else or another chat, ignored.

## When the daily report does not arrive

The report owed at any instant covers the owner's date before the latest 09:00 passed in `ANALYTICS_TIME_ZONE`. It is
made at the first turn of the report's clock after that 09:00, within a minute, or as the lock is taken after it, and
sent in the same minute after any alert the sender owes. A date whose 09:00 passed while the service was down, or
waiting for the lock, until the next 09:00 is never reported: the clock makes only the latest report owed, and never
one for a date earlier than a report kept, as after a wall clock stepped back across 09:00.

1. **Is it on?** `service.start` says `"report":true`. With `false`, the live `.env`'s `ANALYTICS_TIME_ZONE` is empty,
   or `malformed` because the secret is not one the render accepts ([deployment
   runbook](../../deploy/README.md#the-analytics-service)). Set it with `gh secret set ANALYTICS_TIME_ZONE`, a
   name from `pg_timezone_names` given at the prompt that is no abbreviation, UTC and GMT aside (`Europe/Berlin`, not
   `CET`), and deploy. The same zone turns the backend's reader on, and no line of the service prints it.
2. **Does it hold the lock?** The clock acts only while the lock is held: [When the service is down or
   stuck](#when-the-service-is-down-or-stuck). A clock past its bound is `cycle.stalled` with `stalled: report`.
3. **Was it made?** Its `report.make` line, door `clock`, says by `outcome`:
   - **`made`**, with `period` the date it covers and `parts` the messages it renders in, and **`exists`**, once each
     take of the lock after: the report, or one for a later date, is kept; read on at step 4.
   - **`failed`** with `cause: zone_unknown`, and no line before it: the zone is one Postgres does not name in
     `pg_timezone_names`, or one it also reads as an abbreviation of a fixed offset, so no report is made on it. The
     deploy's `analytics-db` step fails on the same zone, whether or not the reader's password is set, `FAIL
     windmill_analytics_reader role: ANALYTICS_TIME_ZONE names no time zone Postgres knows`, and ends the deploy red.
     Set a zone it takes, as at step 1, and deploy.
   - **`failed`** after a `store.connect`, `store.read` (`what: report`) or `store.record` line: the service's own
     database, its cause read as in [What it logs](#what-it-logs).
   - Either `failed` is asked again after a backoff, 5 s doubling to 5 min, until a make answers; every `failed` line
     after the clock answered names the `period`.
   - **`unknown`**: its keep was cut off and may have landed. The lock is taken again on a new session, and the next
     take finds the report kept, or makes it.
   - **`dropped`**: the lock was lost before it was kept; the next holder makes it.
4. **Was it sent?** `sink.send` lines with `kind: report` and its `period`, one for each part with `outcome: sent`. With
   `outcome: spared` it was made while the Telegram values were unset and is never sent. With `outcome: undecodable`,
   after `store.read` with `what: reports` and `outcome: partial`, its stored numbers are ones this build cannot read,
   as after a rollback to a build older than the one that kept it, and it is never sent. A `sink.telegram` line with
   `kind: report` is a refusal, read as in [When an alert is not delivered](#when-an-alert-is-not-delivered): with
   `scope: message` that report alone backs off, while alerts are still sent.

The query under [Read its logs on the host](#read-its-logs-on-the-host) lists the reports kept. `parts_sent` counts the
parts the sink took; a report whose `finished` is empty is still owed its next part, and a restart sends only the parts
not counted. `finished` is `sent`, `spared` or `undecodable`. A report is made again only when its row is deleted and
the lock is then taken again, as at `docker compose restart analytics`, before the next 09:00: within a take of the
lock the clock does not ask again about a date it found kept, and a row deleted while a later date's is kept is never
made again. Deleting a row is a change to production data, which is the owner's call.

## When the AI source fails, reads in part or goes stale

A failed reading writes `source.read` with its `cause` every minute and reports it at once, then at most once an hour
while it lasts; `stale` turns `true` once no reading has succeeded for 10 minutes. The AI service writes no line for a
read it refuses, so its log says nothing of this one. By `cause`:

- **`status_401`**: the door does not accept this service's reader secret. Both containers read `AI_READER_SECRET`
  from the host's `.env`, and a deploy that writes a new one recreates each; a container a deploy did not touch, such
  as an analytics service the deploy left out, keeps the one it started with. An AI service with no reader secret
  answers `401` too.
- **`connect`** or **`timeout`**: the AI service is down or not answering on 8085, or what answers there does not
  speak HTTP. `docker compose ps ai`, and the [AI runbook](../ai/RUNBOOK.md).
- **`status_<code>`**, another code: the door's own refusal, such as `503` while its ledger is unreachable; the AI
  runbook names each.
- **`decode`**: the door answers in a shape, a form of money or with values this service does not read, which its CI
  should have caught in the pull request that changed the AI wire (spec §10.3); the reader changes with it.

A partial reading, `outcome: partial` with `cause: ambiguous_budget`, keeps everything but the pools its `ambiguous`
names and is reported like a failure; the source is not stale, but those pools have no new samples. The AI ledger keys
a shared budget by its kind, its pool's name and its period's start, and the door names only the kind, so a pool
renamed in `services/ai/config/tiers.toml` during a period opens a second budget of the same kind beside the one the
period began with. The pool then reads ambiguous until that period ends, at the end of the UTC day for `free_day` and
`background_day` and of the month for `free_month` and `background_month`, and reads again from the next period, which
only the new name draws on. Confirm it with one hand read of the door, the `budgets` mode of the `Ops · AI ledger read`
workflow: two budgets of that kind with the same period and different ids. Wait for the period's end; renaming the
pool back does not help, since both budgets stay in the period. Tiers whose pools of one kind carried different names at
once would open two budgets of that kind in every period both draw on; this service's CI refuses such a `tiers.toml`.

The same hand read is what the stored samples are checked against: each pool's `ai.pool.spent`, `ai.pool.held`,
`ai.pool.limit` and `ai.pool.resets_at` are the current period's `spent`, `held`, `limit` and `period.end`, in
nano-USD and milliseconds.

## When the backend source fails or goes stale

A failed reading writes `source.read` with `source: backend` and its `cause` every 15 minutes and reports it at once,
then at most once an hour while it lasts; `stale` turns `true` once no reading has succeeded for 60 minutes. It keeps
nothing but its cause: no day is counted and the cursor does not move, so the next reading that succeeds counts every
closed day it missed, back to 35 days, and every event past the cursor. By `cause`:

- **`42703`**: a function reads a column the backend no longer has, after a migration that dropped or renamed it.
  Every backend reading fails, since a failed reading keeps nothing and the next one meets the same function again,
  so the source goes stale until `reader.sql` matches the schema. `reader.sql` must change with the migration; until
  it does, `analytics-db` fails too and ends in `FAIL windmill_analytics_reader role: reader.sql could not be applied`
  (deploy README, "The reader of the backend's database").
- **`42501`**: the reader may not do what a reading asks, until `analytics-db` runs again: a column a function reads
  was dropped and added again, a new column without the definer's grant; or `windmill` was restored and `analytics-db`
  has not run since, so the reader lacks `USAGE` on the schema. A deploy runs `analytics-db` after `migrate`, and the
  restore procedure runs it before it starts this service; otherwise run `docker compose run --rm --no-deps -T
  analytics-db` and read its last line. It passes by the catalog row a dropped column leaves behind.
- **`55P03`**: a function waited its 1 s for a lock a migration or the backend held. One now and then is a deploy's
  migration and needs nothing; one every reading is a lock held for long, which `pg_locks` names.
- **`57P01`**: the server ended the reader's session, as `pg_terminate_backend`, a restart of `db` or the deploy's
  emptying of a secret does. The next reading opens a session of its own.
- **`53300`**: the reader's two sessions are taken. The service holds one at most; list who holds them with
  `select pid, application_name, backend_start from pg_stat_activity where usename = 'windmill_analytics_reader'
  and backend_type = 'client backend'`, as the backend's role, and end what belongs to no running container.
- **`28P01`**: the database refuses the reader's password: a deploy that rotated `ANALYTICS_READER_DB_PASSWORD` and
  left this container on the old one, or an `analytics-db` that has not run since. Run `analytics-db`, then `docker
  compose up -d --no-deps analytics`.
- **`3D000`**: there is no database `windmill`, as in the middle of a restore. The restore procedure stops this service
  first ([deploy README](../../deploy/README.md#restore-a-database-backup)).
- **`22023`**: Postgres knows no time zone by the name `ANALYTICS_TIME_ZONE` holds. `analytics-db` fails on the same
  zone whether or not the reader's password is set, its last line saying so, and the report's clock writes
  `report.make` with `cause: zone_unknown`; set the GitHub secret to a name `pg_timezone_names` holds that is no
  abbreviation, UTC and GMT aside, and deploy.
- **`connect`** or **`timeout`**: `db` is down or not answering, or a reading took past 60 s. `docker compose ps db`.
- **`store.read`** with `what: counts`, beside no `source.read`: the service's own database did not give it the counts
  it holds, so it read nothing; the `store.*` steps above apply.

A source that is never read, `backend: false` on `service.start`, is stale too: its URL or its zone is empty, or the
zone is `malformed`. The deploy's lines for `analytics-db` say which secret is missing.

The counts it kept are checked against the backend by calling the same functions as the reader (below). A day's row in
`day_counts` is the count of that day taken by the reading at `read_at_ms`, the first reading at least 6 h after the
day closed; it stands at `closes_at_ms`, the instant the day closed in the owner's time zone, and is never written
again. `events.counted` samples are the events of the step each reading took, at most 100,000 ids a reading, so a
day's events are the steps read that day and a backlog drains over several readings. The cursor never moves back but
after a restore (below).

## After a restore of the backend's database

The restore procedure ([deploy README](../../deploy/README.md#restore-a-database-backup)) runs `analytics-db`,
then starts this service and waits for its first `source.read` line with `"source":"backend","outcome":"ok"` before it
starts the server and Caddy. When the dump was taken before the cursor passed its last events, that reading finds no
client event as high as the cursor, places it again where a first reading would and counts nothing; otherwise it
counts on from the cursor. Either way every event recorded after the restore is counted once, and each day counted
before the restore keeps its count.

When the script started the server without that line, because `analytics-db` failed or no reading came within two
minutes, an event recorded between the server's start and the service's first good reading may go uncounted when its
id does not pass the old cursor, since that reading either counts on from the old cursor or places the cursor again at
the backend's, and counts neither way what lies below. Every event recorded after that reading is counted. Read
`analytics-db`'s last line and the service's log from the restore on, as above, put right what they name, and start
the service with `docker compose up -d --no-deps analytics`. To see where the cursor stands, as the service's own role
on its database:

```sh
PGPASSWORD="$(sed -n 's/^ANALYTICS_DB_PASSWORD=//p' .env)" docker compose exec -T -e PGPASSWORD db \
  psql "host=db user=windmill_analytics dbname=windmill_analytics" -XAtc 'select event_id from events_cursor'
```

## Its reader of the backend's database

`windmill_analytics_reader` may call the count functions in the schema `analytics_reader` of the backend's database,
`windmill`, and nothing else; they count by day in the owner's time zone, `ANALYTICS_TIME_ZONE`. The service signs in
as it to read the backend, on one session at a time. `analytics-db` provisions it on every deploy while `ANALYTICS_READER_DB_PASSWORD` and `ANALYTICS_TIME_ZONE`
are set, and the deploy prints its outcome: `PASS windmill_analytics_reader role: …`, `FAIL windmill_analytics_reader
role: <what failed>`, `NOTE windmill_analytics_reader role: …` while either secret is empty, or `FAIL analytics
reader: …` while the password is not 64 lowercase hex characters
([deployment runbook](../../deploy/README.md#the-reader-of-the-backends-database)). To call a function as the
reader, from `~/windmill`:

```sh
PGPASSWORD="$(sed -n 's/^ANALYTICS_READER_DB_PASSWORD=//p' .env)" docker compose exec -T -e PGPASSWORD db \
  psql "host=db user=windmill_analytics_reader dbname=windmill" -XAtc 'select analytics_reader.one_paying()'
```

## Memory limit

Production runs the container under `mem_limit: 64m` (`deploy/docker-compose.yml`). Its cgroup's `memory.peak`,
which counts the process, the page cache it touched and kernel memory, reached at most 14,127,104 bytes (13.5 MiB) in a
container that started, migrated, took the lock, checked in, read the AI source and kept its samples, then failed to
read it for ten minutes with `status_401`, reporting it to Sentry once, until the source went stale; 8.1 MiB of it was
the process's own. With the backend source alone, it reached at most 13,516,800 bytes (12.9 MiB) in a container that
read the backend's database as it took the lock, counting 35 closed days, was started again to fail with `42703`, and
again to read the events recorded since. Sending, it reached at most 14,725,120 bytes (14.0 MiB) in a container run as
compose runs it, against a fake AI door and a fake Bot API, that read the AI source each minute, opened a critical alert
and sent it, took an Acknowledge press and a repeated one, edited the message, and resolved the alert three readings
later with its edit and quiet message. Making the daily report, it reached at most 11,124,736 bytes (10.6 MiB), the
process's own high-water mark 10,660 kB, in a container run as compose runs it, under the 64 MiB limit, that read a UTC
day of 15,455 AI samples, eleven series a minute with a 35-minute gap, with their reading instants, a week of counts and
three alerts, made the report and sent it after an alert. All four were measured on Docker Desktop, `linux/arm64`; the
VPS runs `linux/amd64`. An evaluation loads only the history its source's rules read back to their longest lookback.
With the shipped rules, that is the AI source's last 11 minutes of readings, the fuse's minute and the 10 minutes before
the source goes stale, at most 18 samples a reading: the four pool metrics of each of four pools and the two fuses'
flags. For the backend it is one row for each day-counted metric and subject of each day that closed in the last day,
the refund's window. The service holds at most seven database sessions at once, counted from the code: the lock's; the
AI source loop's on its own database; the backend source loop's, on its own database or its reader's on the backend's,
one at a time; the sender's; the Telegram poller's; retention's; and the report's clock's; one answer of the AI door,
which it refuses past 4 MiB; one Telegram call and one long poll; and Sentry's queue, which holds at most 30 envelopes
and drops the next while each send gives up after 2 s. The limit leaves 4.5 times the highest peak for what that queue
holds while Sentry is slow and for an answer near 4 MiB; the measurements read answers under 1 KB. Reaching the limit
kills the process, `docker inspect --format '{{.State.OOMKilled}}'` turns `true`, and `restart: unless-stopped` starts
it again. Measure again, the same way, after a change to what the service holds:

```sh
docker exec "$(docker compose ps -q analytics)" cat /sys/fs/cgroup/memory.peak
```
