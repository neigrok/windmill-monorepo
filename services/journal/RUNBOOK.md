# Operating the journal service

The [architecture](ARCHITECTURE.md) describes the crates; the [specification](../../docs/foundation/journal-service.md)
the doors, the store and Echoes. Production runs it on a database of its own, and Caddy routes journal's paths to it. How it
is deployed, its secrets and its database are in
[backend/deploy/README.md](../../backend/deploy/README.md#the-product-services). What every product's service does the same
way is said once, in [roadmap's runbook](../roadmap/RUNBOOK.md): the start and the stop, the health check, the doors of the
accounts and the credentials, and the public layer. Read `journal` there for `roadmap`, 8090 for 8086 and 8091 for 8087.

Never paste a session token, a cookie, `JOURNAL_PLATFORM_SECRET`, `JOURNAL_INTERNAL_SECRET`, `JOURNAL_ADMIN_TOKEN` or a
client's address into tickets, chat or logs, nor an answer of the explain door, which holds a person's words. The service's
own lines name none of them.

## Build and local checks

From `services/journal`:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The tests that need a PostgreSQL are built where `JOURNAL_TEST_DATABASE_URL` names a server on which the role may create
databases. Each makes a `journals_…` database of its own and drops it, even when it fails:

```sh
JOURNAL_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' cargo test --locked
```

The image builds from the repository root, with the shared packages, the products' rules and the contract as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context service=packages/service \
  --build-context products=packages/products --build-context contract=packages/api-contract \
  -t windmill-journal services/journal
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `JOURNAL_DATABASE_URL` | required | `postgres://` or `postgresql://` URL of the service's database. Never a pooler that pools by transaction: the store's claim is its session's |
| `JOURNAL_PUBLIC_ADDRESS` | `0.0.0.0:8090` | the public listener, which only Caddy reaches |
| `JOURNAL_INTERNAL_ADDRESS` | `0.0.0.0:8091` | the internal listener. Production names the service's alias on `internal-doors`, `journal-internal:8091`, so it answers there only |
| `JOURNAL_ENGINE_CONNECTIONS` | `8` | the engine's pool, one worker for each connection. Production sets `2` ([Memory](#memory)) |
| `JOURNAL_DOOR_CONNECTIONS` | `4` | the pool of hello, the doors' own reads and Echoes. Production sets `3` |
| `JOURNAL_DOORS_HELD_MIB` | `256` | the MiB requests may hold, all of it the doors', since journal serves no agents. `68` or more, the longest answer. Production sets `128` ([Memory](#memory)) |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `JOURNAL_PLATFORM_URL` | required | the C++ backend's internal listener, such as `http://server:8081`: sessions, and a pass for each paid call |
| `JOURNAL_PLATFORM_SECRET` | required | the shared secret those doors take, sent as `Authorization: Bearer` |
| `JOURNAL_INTERNAL_SECRET` | required | the shared secret this service's internal doors take from the C++ backend |
| `JOURNAL_AI_SERVICE_URL` | required | the AI service's public listener, such as `http://ai:8084`, which cuts pages and judges them |
| `JOURNAL_EMBEDDER_URL` | required | Windmill's embedder, such as `http://embedder:8081`, which places passages |
| `JOURNAL_ADMIN_TOKEN` | none | what the owner sends beside their session to have a page explained. Without it the door is closed to everyone. The deploy takes 64 lowercase hex characters alone |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

A variable the service cannot start by stops it before it listens: one line on stderr,
`windmill-journal: <variable> <what it must hold>`, and exit `1`. None of the three services it asks is asked at start: an
unreachable platform shows first as `503`s, an unreachable embedder or AI service as Echoes that waits.

In production the service holds at most 6 connections: the two pools and the session of the store's claim.

## Memory

Reaching the container's `mem_limit` kills the process, and `restart: unless-stopped` starts it again on the same store. So
the numbers in [docker-compose.yml](../../backend/deploy/docker-compose.yml) are chosen together. The most they can take is a
sum, in MiB:

| | As deployed |
|---|---|
| at rest | 7 |
| held by the doors (`JOURNAL_DOORS_HELD_MIB`) | 128 |
| an answer each worker makes, 68 each, for 2 (`JOURNAL_ENGINE_CONNECTIONS`) | 136 |
| 384 of the 512 public connections, 170 KiB each behind Caddy | 64 |
| the other 128 of them, live sockets of 330 KiB each, 4 MiB of what waits in them and 4 of the scopes they follow | 49 |
| the page that Echoes compares with the account's newest 20 000 passages | 70 |
| the list of echoes that is read, 5 000 at most (`EchoList::MOST_ECHOES`) and 4 older pages at a time | 23 |
| lists that are sent and not yet taken (`EchoLists::HELD`) | 12 |
| **the most** | **489** |
| `mem_limit` | 512 |

`backend/test/deploy/deploy_production_test.py` holds the table to the compose file and the library's limits. What a
connection and a live socket take was measured in [roadmap's container](../roadmap/RUNBOOK.md#memory), which bounds what
the kernel holds of them alike; the same section says what it means when live sockets run out. Journal has no tools, so its
internal connections are a few. One page is compared at a time, whoever asks, and its passages are let go before the
curator is asked, so its share is never there twice. One list is read at a time too, whoever asks: the next waits 10 s at
most, then is told `503`, and so is an account whose lists fill its part of the room, 3 MiB and 4 lists.

Measured on 2026-12-24 on a Mac by the process's physical footprint, with the settings deployed and an unoptimised build,
each page compared with 20 000 passages of 384 numbers; the container was not measured yet:

| Under way | Footprint after | Its peak |
|---|---|---|
| nothing | 5 MiB | 5 MiB |
| 6 pulls of 64 MiB at once, three times over (one scope named 64 times), each read as it comes: all answered | 12 MiB | 75 MiB |
| a page of 10 passages judged | 8 MiB | 45 MiB |
| a page of 100 | 14 MiB | 50 MiB |
| a list of 5 000 echoes of 200 letters, from 500 pages of 10 KB or of 128 KiB | 14 to 20 MiB | 23 MiB |
| a list of 5 000 echoes of 456 letters, about 80 words, the answer 2.6 MiB | 16 MiB | 21 MiB |
| the same from 50 pages of 1 MiB, the longest there are | 22 MiB | 28 MiB |
| 900 connections that ask for that list and read nothing: 3 answered, the rest told `503` | 31 MiB | 31 MiB |
| together: 1 000 heads of 60 kB that never end, 4 accounts' 12 pulls of 64 MiB that wait 6 s to be read (3 answered, 9 told `503`), and a page of 1 000 passages compared | 130 MiB, the heads and the page still there | 224 MiB |

They were taken with `MallocLargeCache=0`. Without it the Mac's allocator keeps large pieces that the service gave back, and
the same pulls showed anything from 190 to 1 126 MiB. The image's allocator, glibc's, returns pieces of that size as they are freed.

The choice among the passages took under 2 s for the page of 100 and 12 s for that of 1 000, reading them included, with that
one crate optimised. It runs on a thread of its own: of a listing asked every few milliseconds meanwhile the median took 3 to
5 ms and the longest under 140, as long beside the page of 10 as beside that of 1 000.

The lists were measured with the crates that read them optimised, which took more memory than without. One person asked for
those 5 000 echoes 6 and 20 at a time without a pause, from pages of 10 KB and of 128 KiB: every hello, answer about Echoes,
`/health`, pull and push beside them was answered, the slowest in 0.15 s. Another person's list waits behind four of theirs
at most. The list that quotes pages of 1 MiB, a hundred times each, takes 30 to 40 s, and other lists are told `503` meanwhile.

**On the host** the AI service, roadmap's, gym's and this one, all at their limits at once, are 678 MiB more than it has, and
it has no swap ([roadmap's runbook](../roadmap/RUNBOOK.md#memory) has the sum). At rest this service takes about what
roadmap's does.

## Echoes

Two workers run beside the doors. Neither has a queue in memory: what is owed is in `journal.echo_pages`, so a restart
forgets nothing.

**`echoes`** brings one page a pass one step on, and rests 5 s where nothing is due. A derivation leaves one line,
`journal.echo.derive`, with its `cause` (`saved`, `match_changed`, `history_changed`, `version_moved`), its `work` (`derive`,
`cut_alone`, `place_alone`) and its `outcome`:

| `outcome` | Says |
|---|---|
| `ok` | how many passages were cut (`cut`), how many pairs were put to the curator (`proposed`) and how many are echoes (`kept`) |
| `lost` | the page was saved, deleted or erased meanwhile, or the person turned Echoes off: nothing was stored |
| `refused` | a call ended without an answer, or was not made, and `code` says why: `declined`, `unusable`, `provider_failed`, `embedder_failed`, `result_gone`, `no_answer`, `unexpected`; `subject_exhausted`, `account_busy`, `service_unavailable`; `pass_expired`, `pass_refused`, `echoes_off`, `account_gone`; `stopping` |
| `waiting` | nothing was claimed: `no_embedder`, or `embedder_moving` where the embedder named another version twice in a row. It is asked again after a minute |
| `transient` | the store did not answer; the worker rests 10 s |
| `fault` | the store failed, or a row could not be read, with its `error`; the worker rests 5 minutes |

Each paid call leaves a `journal.echo.call` line with its `step`, how often it was asked, its duration and its end as `code`:
the AI service's own word, `unknown` for one that Echoes does not know, `unreadable`, or `broken` and `unreached` where no
answer came. A `refused` line at `ERROR` is titled in Sentry by one of three names, so its history goes on: `journal.echo.derive`,
`journal.echo.pass_refused`, `journal.echo.unexpected_answer`. What each code does to the page is the table in
[journal-service.md §7.4](../../docs/foundation/journal-service.md#74-the-calls-and-the-persons-answer).

**`echoes_watch`** leaves a `journal.echo.owed` line every hour: how many pages are `ready`, the `oldest_wait_ms`, and
`unanswered_ms`, for how long a page has waited for an answer that no paid call got, whoever's. It is an `ERROR` with
`outcome=neglected` while an account that nothing holds back had nothing derived for a day, and the two times say why:

- **a day of `oldest_wait_ms`:** pages are ready and nobody takes them up. The embedder is away (`no_embedder` above), or the
  service was. After a downtime of a day the first line says so too, and is true.
- **a day of `unanswered_ms`:** calls are made and none is answered. The AI service is away, busy or loses its results: the
  `code` of the `refused` lines says which. Look at `JOURNAL_AI_SERVICE_URL` first where a deploy came before it.

It is told every hour until a paid call is answered. A page that waits for a limit is not neglected, unless calls that nobody
answered are what reached it.

Nothing has to be done after an outage of the embedder or the AI service: pages stay due, wait longer each time, and are
served once it answers. To see what an account's pages wait for:

```sql
select state, cause, count(*), min(to_timestamp(ready_at / 1000)) as ready_at,
  min(to_timestamp(unanswered_since / 1000)) as unanswered_since
from journal.echo_pages where account = '<account>' group by 1, 2;
select is_on, to_timestamp(held_until / 1000) as held_until, to_timestamp(paid_at / 1000) as paid_at,
  cardinality(judged_at) as judged, cuts
from journal.echo_accounts where account = '<account>';
```

### The person's answer

The C++ backend tells whether a person has Echoes on, and owes the call until it is acknowledged:

```sh
curl -fsS -X PUT -H "Authorization: Bearer $JOURNAL_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"on": true, "answeredAt": 1798761600000}' http://127.0.0.1:8091/internal/accounts/<account>/echoes
```

`204`, also for an answer that is not later than the one held, which changes nothing. The stored answer only schedules: each
paid call needs a pass, which the platform refuses while Echoes is off.

### Why a page has its echoes

For the owner's own pages alone:

```sh
curl -fsS -H "Authorization: Bearer <the owner's session>" -H "x-admin-token: $JOURNAL_ADMIN_TOKEN" \
  https://<domain>/journal/v1/admin/echoes/explain/2026-10-01
```

- `page` is what is owed for it: its state, since when it is due, and the versions it was cut, placed and judged by.
- `triggers` are its passages, each with the older ones that came near and what became of each (`fate`). They are chosen
  again from what is stored now, so they can differ from what the curator was asked then. No model is asked and nothing is
  written.
- `echoes` are the ones it has, those the reader waved away among them.

`403` without the token, or for a session that is not the owner's; `404` for a day Echoes knows no page of. It waits while
the worker compares a page, since one page is compared at a time.
