# Operating the analytics service

The analytics service runs in production with its own database, `windmill_analytics`, and sends nothing: it
migrates that database, holds its lock, checks in to Sentry once a minute while it holds it and, while it holds it
and its reader secret is set, reads the AI service's budgets door once a minute and keeps what it read. The [architecture](ARCHITECTURE.md) explains the lock, the cycle and health; the
[specification](../../docs/foundation/analytics-service.md) what the service is for. Its database, its
container and how a deploy treats it belong to the
[deployment runbook](../../backend/deploy/README.md#the-analytics-service).

## Build and local checks

Run from `services/analytics`. Rustup reads the pinned toolchain. The storage and service tests need a
disposable PostgreSQL 16 in `ANALYTICS_TEST_DATABASE_URL`, whose role may create databases, terminate
sessions and alter databases, as CI's `postgres` does; each test makes databases of its own and drops them.

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
ANALYTICS_TEST_DATABASE_URL=postgresql://postgres:<password>@127.0.0.1:<port>/postgres cargo test --workspace --locked
```

`python3 backend/test/deploy/analytics_db_test.py`, from the repository root, provisions
`windmill_analytics` beside the subscription and AI ledgers on the production compose file's Postgres and
needs Docker with compose. `python3 backend/test/deploy/analytics_reader_test.py` builds the backend's database from
`backend/db/schema.sql` there, provisions the reader on it and calls every function as the reader, as Analytics CI's
`backend-reader` job does.

## What it logs

Every line is one JSON object on stdout with `timestamp`, `level`, `message`, `operation` and
`product: analytics`. Nothing in a line or a Sentry report carries the database URL, a password, a driver's
message or a panic's message.

| `operation` | Level | When | Fields |
|---|---|---|---|
| `service.start` | INFO | its signal handlers are in place | `release`, `sentry` (whether a DSN is set), `ai` (whether the AI source is set) |
| `store.migrate` | INFO | its database is migrated | `outcome: ok`, `duration_ms` |
| `lock.wait` | INFO | another session holds the lock; it asks again every 5 s and logs this once until it takes it | |
| `lock.held` | INFO | it took the lock | |
| `lock.lost` | WARN | a proof of the lock's session failed, so it holds nothing and will ask again 5 s later | |
| `cycle.stalled` | WARN | a tick found a loop past its bound, so it did not check in | `stalled`, the loop's name: `lock` or `ai` |
| `source.read` | INFO | a reading of a source succeeded | `door: poll`, `source: ai`, `outcome: ok`, `samples`, `duration_ms` |
| `source.read` | WARN | a reading left a pool unread, every time; the rest of it is kept | `door: poll`, `source: ai`, `outcome: partial`, `cause: ambiguous_budget`, `ambiguous` (the pools left unread, comma-separated), `samples`, `duration_ms`, `sentry_event_id` when this one was reported |
| `source.read` | ERROR | a reading failed, every time | `door: poll`, `source: ai`, `outcome: failed`, `cause`, `stale` (whether the source is stale after it; absent when its own database could not keep the reading), `duration_ms`, `sentry_event_id` when this one was reported |
| `source.read` | WARN | a reading was not kept because the lock was lost after it began; never reported | `door: poll`, `source: ai`, `outcome: dropped`, `cause: lock_lost`, `duration_ms` |
| `store.connect`, `store.migrate`, `store.lock`, `store.record`, `health.write`, `service.stop` | ERROR | a failure, every time it happens; `service.stop` is a stop that did not end within 5 s of its signal, and takes the place of the `INFO` line | `cause`, `sentry_event_id` when this one was reported |
| `service.panic` | ERROR | a panic | `location`, `sentry_event_id` |
| `service.stop` | INFO | it stopped on a signal | `signal` |

`cause` is a closed set. For `store.*`: `connection`, `timeout`, `protocol`, `decode`, `migration`,
`configuration`, `other`, or a five-character SQLSTATE, such as `57P01` for a session the server ended, `55000` for a
database that takes no connections and `28P01` for a refused password; `timeout` is a connection past 10 s, a
migration past 30 s, a statement on the lock's session or a reading's write past 2 s. `io` for `health.write`;
`timeout` for a stop past 5 s. For a failed `source.read`: `timeout` (no answer within 10 s), `connect` (no connection,
an answer cut short, or an answer that is not HTTP), `status_<code>` (the door refused, such as `status_401` for a
reader secret it does not accept) and `decode` (an answer that is not the door's shape or not exact money, past 4 MiB,
or one the AI service never writes: a period that starts before the epoch or not before its end, fuses that do not
name each provider once, a background hour past 64 bits). A partial one has `ambiguous_budget` (two budgets of one
pool in the period holding the read), a dropped one `lock_lost`.

A reading the service keeps writes its samples and its source's last good read on a session of its own; when that
fails, `source.read` still says what was read, and `store.connect` or `store.record` says why it was not kept. A
reading begun before the process lost the lock is not kept either, even once it holds the lock again, and says
`dropped`.

A value the service cannot use stops it before it logs: `analytics: ANALYTICS_DATABASE_URL`, `analytics:
SENTRY_DSN`, `analytics: SENTRY_ENVIRONMENT`, `analytics: AI_INTERNAL_URL` (set without the secret, or not a bare
`http` or `https` origin) or `analytics: AI_READER_SECRET` (set without the address, or not 32 to 256 letters, digits,
`_` or `-`) on stderr, exit code 1; `analytics: tls` when its HTTP client cannot be built. A loop that ended on its own stops
it with `analytics: loop_ended`, exit code 1.

## What it reports to Sentry

The service shares the backend's Sentry project and `SENTRY_ENVIRONMENT`; its release is the commit its
image was built from.

- **Issues.** `store.connect`, `store.migrate`, `store.lock`, `store.record`, `health.write` and `service.stop`, each an
  event whose message is the name, tagged `operation` and `cause` and grouped by the two. `source.read`, from a failed
  or a partial reading, is tagged `source` too and grouped by the three. Each is reported at once, then at most once an
  hour for its operation, source and cause while it lasts: a source that fails for a day sends 24 events, and a cause
  it changes to is reported when it first appears. The log line is written every time.
  `service.panic` is an unhandled `panic` exception whose value is `panicked at <file>:<line>`, with the
  stack up to the panic.
- **Logs.** Every line above, as Sentry Logs.
- **The Cron Monitor `analytics-cycle`.** An `ok` check-in once a minute, sent by the cycle loop while the
  service holds the lock and every loop made progress within its bound. Each check-in carries the monitor's
  configuration, so the first one creates it: an interval of 1 minute, a margin of 2 minutes and a maximum
  runtime of 1 minute. The margin covers a deploy replacing the container and a lock taken again after a
  lost session, both well under a minute, beside a tick that comes late; the maximum runtime is Sentry's
  least and bounds only in-progress check-ins, which the service never sends. A process that stops, panics,
  waits for the lock, has lost it, or whose lock loop has stalled sends nothing, and Sentry marks the monitor
  missed 3 minutes after the last check-in. Routing a missed check-in to the owner is a Sentry alert rule,
  set in Sentry, not here.

## Read its logs on the host

From `~/windmill`:

```sh
docker compose ps analytics
docker inspect --format '{{json .State.Health}}' "$(docker compose ps -q analytics)"
docker compose logs --since 1h analytics
docker compose logs --since 1h analytics | grep -E '"operation":"(lock\.|store\.|cycle\.|service\.)'
docker compose logs --since 1h analytics | grep '"operation":"source.read"' | tail -5
```

A healthy container has logged `service.start`, `store.migrate` and either `lock.held` or `lock.wait`, and, holding
the lock with `ai: true`, a `source.read` line each minute.

What it kept, as its own role, which asks for `ANALYTICS_DB_PASSWORD` from `.env`:

```sh
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "select * from sources"
docker compose exec db psql -U windmill_analytics windmill_analytics -XAc "
  select metric, subject, value from samples where read_at_ms = (select max(read_at_ms) from samples)
  order by metric, subject"
```

## When `analytics-cycle` misses

1. **Is the service meant to run?** A deploy whose `ANALYTICS_DB_PASSWORD` is empty prints `NOTE analytics
   service: ANALYTICS_DB_PASSWORD is not set, so its database is not provisioned and the service is not
   started`, and touches neither. One whose secret is not 64 lowercase hex characters, or that cannot pin an
   analytics image, touches neither too, keeps the live `.env`'s `ANALYTICS_` lines, prints `FAIL analytics
   service: <why>, so its database is not provisioned and the service is not started; …` and ends red once
   everything else has deployed. A container started by an earlier deploy keeps running on what it was given;
   stop it with `docker compose stop analytics` when the service is meant to be off.
2. **Is it running?** `docker compose ps analytics`. A container that restarts in a loop says why on stderr:
   a variable's name, `loop_ended` or a panic's `service.panic` line. `docker inspect --format
   '{{.State.OOMKilled}}'` on it is `true` when it reached its memory limit.
3. **Did it migrate?** A container that logs `store.migrate` with a `cause` and no `outcome: ok` has not
   migrated and is not ready; it tries again 5 s after each failure. `timeout` there means an attempt passed
   30 s, as one does while another session holds the migration's own advisory lock: the query in step 5 lists
   every session holding an advisory lock on the service's database, that one included.
4. **Does it hold the lock?** The last of `lock.held`, `lock.wait` and `lock.lost` in its log says. After
   `lock.lost` the `store.lock` and `store.connect` lines name the database's answer by `cause`; the service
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

## Its reader of the backend's database

`windmill_analytics_reader` may call the count functions in the schema `analytics_reader` of the backend's database,
`windmill`, and nothing else; they count by day in the owner's time zone, `ANALYTICS_TIME_ZONE`. No process signs in
as it yet. `analytics-db` provisions it on every deploy while `ANALYTICS_READER_DB_PASSWORD` and `ANALYTICS_TIME_ZONE`
are set, and the deploy prints its outcome: `PASS windmill_analytics_reader role: …`, `FAIL windmill_analytics_reader
role: <what failed>`, `NOTE windmill_analytics_reader role: …` while either secret is empty, or `FAIL analytics
reader: …` while the password is not 64 lowercase hex characters
([deployment runbook](../../backend/deploy/README.md#the-reader-of-the-backends-database)). To call a function as the
reader, from `~/windmill`:

```sh
PGPASSWORD="$(sed -n 's/^ANALYTICS_READER_DB_PASSWORD=//p' .env)" docker compose exec -T -e PGPASSWORD db \
  psql "host=db user=windmill_analytics_reader dbname=windmill" -XAtc 'select analytics_reader.one_paying()'
```

## Memory limit

Production runs the container under `mem_limit: 64m` (`backend/deploy/docker-compose.yml`). Its cgroup's
`memory.peak`, which counts the process, the page cache it touched and kernel memory, reached at most 14,127,104
bytes (13.5 MiB) for the image built from this tree, in a container that started, migrated, took the lock, checked in,
read the AI source and kept its samples, then failed to read it for ten minutes with `status_401`, reporting it to
Sentry once, until the source went stale; 8.1 MiB of it was the process's own. It was
measured on Docker Desktop, `linux/arm64`; the VPS runs `linux/amd64`. The service holds at most two database sessions,
the lock's and a reading's, one answer of the AI door, which it refuses past 4 MiB, and Sentry's queue, which holds at
most 30 envelopes and drops the next while each send gives up after 2 s. The limit leaves 4.7 times the peak for what
that queue holds while Sentry is slow and for an answer near 4 MiB; the measurement read answers under 1 KB.
Reaching the limit kills the process, `docker inspect --format '{{.State.OOMKilled}}'` turns `true`, and
`restart: unless-stopped` starts it again. Measure again, the same way, when the service starts sending:

```sh
docker exec "$(docker compose ps -q analytics)" cat /sys/fs/cgroup/memory.peak
```
