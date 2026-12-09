# Operating the analytics service

The analytics service runs in production with its own database, `windmill_analytics`, and reads nothing
and sends nothing: it migrates that database, holds its lock and checks in to Sentry once a minute while it
holds it. The [architecture](ARCHITECTURE.md) explains the lock, the cycle and health; the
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
| `service.start` | INFO | its signal handlers are in place | `release`, `sentry` (whether a DSN is set) |
| `store.migrate` | INFO | its database is migrated | `outcome: ok`, `duration_ms` |
| `lock.wait` | INFO | another session holds the lock; it asks again every 5 s and logs this once until it takes it | |
| `lock.held` | INFO | it took the lock | |
| `lock.lost` | WARN | a proof of the lock's session failed, so it holds nothing and will ask again 5 s later | |
| `cycle.stalled` | WARN | a tick found a loop past its bound, so it did not check in | `stalled`, the loop's name |
| `store.connect`, `store.migrate`, `store.lock`, `health.write`, `service.stop` | ERROR | a failure, every time it happens; `service.stop` is a stop that did not end within 5 s of its signal, and takes the place of the `INFO` line | `cause`, `sentry_event_id` when this one was reported |
| `service.panic` | ERROR | a panic | `location`, `sentry_event_id` |
| `service.stop` | INFO | it stopped on a signal | `signal` |

`cause` is a closed set: `connection`, `timeout`, `protocol`, `decode`, `migration`, `configuration`, `other`,
`io` for `health.write`, or a five-character SQLSTATE, such as `57P01` for a session the server ended,
`55000` for a database that takes no connections and `28P01` for a refused password. `timeout` is a connection
past 10 s, a migration past 30 s, a statement on the lock's session past 2 s, or a stop past 5 s.

A value the service cannot use stops it before it logs: `analytics: ANALYTICS_DATABASE_URL`, `analytics:
SENTRY_DSN` or `analytics: SENTRY_ENVIRONMENT` on stderr, exit code 1. A loop that ended on its own stops
it with `analytics: loop_ended`, exit code 1.

## What it reports to Sentry

The service shares the backend's Sentry project and `SENTRY_ENVIRONMENT`; its release is the commit its
image was built from.

- **Issues.** `store.connect`, `store.migrate`, `store.lock`, `health.write` and `service.stop`, each an event whose message
  is the name, tagged `operation` and `cause` and grouped by the two, at most once a minute for each pair.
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
```

A healthy container has logged `service.start`, `store.migrate` and either `lock.held` or `lock.wait`.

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
`memory.peak`, which counts the process, the page cache it touched and kernel memory, reached at most 14,016,512
bytes (13.4 MiB) for the image built from this tree, in a container that started, migrated, waited for the lock,
took it once the server ended the holder's session, checked in, and kept it while a third process waited and
stopped; it settles near 12 MiB, about 8 MiB of it the process's own. It was measured on Docker Desktop, `linux/arm64`; the VPS runs
`linux/amd64`. The service holds one database session at a time, and Sentry's queue, which holds at most 30
envelopes and drops the next while each send gives up after 2 s. The limit leaves 4.8 times the peak for what
that queue holds while Sentry is slow. Reaching the limit kills the process, `docker inspect --format
'{{.State.OOMKilled}}'` turns `true`, and `restart: unless-stopped` starts it again. Measure again, the same way,
when the service starts reading or sending:

```sh
docker exec "$(docker compose ps -q analytics)" cat /sys/fs/cgroup/memory.peak
```
