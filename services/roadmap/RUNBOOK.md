# Operating the roadmap service

The [architecture](ARCHITECTURE.md) describes the crates; the [specification](../../docs/foundation/roadmap-service.md)
the doors, the store and the cut-over. Production runs it on a database of its own, and Caddy routes roadmap's paths to it.
How it is deployed, its secrets and its database are in
[deploy/README.md](../../deploy/README.md#the-product-services).

Never paste a session token, a cookie, `ROADMAP_PLATFORM_SECRET`, `ROADMAP_INTERNAL_SECRET` or a client's address
into tickets, chat or logs. The service's own lines name none of them, nor any roadmap text.

## Build and local checks

From `services/roadmap`:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

The functional tests in `tests/api` need a PostgreSQL they may create databases beside, and are ignored
without one. Each creates `roadmap_pg_test_<test>_<pid>` and drops it, even when it fails:

```sh
docker run -d --name roadmap-test-pg -e POSTGRES_PASSWORD=ci -p 127.0.0.1:55432:5432 postgres:16
ROADMAP_TEST_DATABASE_URL=postgresql://postgres:ci@127.0.0.1:55432/postgres cargo test --locked
docker rm -f roadmap-test-pg
```

The image builds from the repository root, with the sync-server library and the contract as named contexts:

```sh
docker build --build-context sync=packages/sync --build-context service=packages/service --build-context contract=packages/api-contract -t windmill-roadmap services/roadmap
```

## Configuration

| Variable | Default | Holds |
|---|---|---|
| `ROADMAP_DATABASE_URL` | required | `postgres://` or `postgresql://` URL of the service's database. Never a pooler that pools by transaction: the store's claim is its session's |
| `ROADMAP_PUBLIC_ADDRESS` | `0.0.0.0:8086` | the public listener, which only Caddy reaches |
| `ROADMAP_INTERNAL_ADDRESS` | `0.0.0.0:8087` | the internal listener. Production names the service's alias on the `internal-doors` network, `roadmap-internal:8087`, so it answers there only |
| `ROADMAP_ENGINE_CONNECTIONS` | `8` | the engine's pool, one worker for each connection. Production sets `4` ([Memory](#memory)) |
| `ROADMAP_DOORS_HELD_MIB` | `256` | the MiB requests may hold: a quarter for the bodies of `/mcp`, the rest for the sync doors' bodies and answers and the REST fork's bodies. `91` or more, so the doors' part holds the longest answer, 68. Production sets the default, by name ([Memory](#memory)) |
| `ROADMAP_DOOR_CONNECTIONS` | `4` | the pool of hello and the doors' own reads |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists, and the one the pages and MCP's answers link to: a share page's address and the site's card, `<origin>/og-image.png` |
| `WINDMILL_WEB_ROOT` | required | the deployed web, mounted read-only (`/srv/windmill-web`, the deployment's `./web`, as the web deploy leaves it): the pages serve its `index.html` and `gallery.html`, read as each page is asked. The service does not start unless both are there, each holding its markers; one that loses a marker later, or a store that fails a share page's read, is served the shell as read, `200 no-store`; a store that fails the gallery's read answers `503 no-store` with `Retry-After: 60` and a notice that the wall didn't load; each with a `fault` line at error level |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `ROADMAP_PLATFORM_URL` | required | the accounts service's internal listener, such as `http://server:8081`, where credentials resolve |
| `ROADMAP_PLATFORM_SECRET` | required | the shared secret the accounts service's internal doors take, sent as `Authorization: Bearer` |
| `ROADMAP_INTERNAL_SECRET` | required | the shared secret this service's internal doors take from the accounts service, as `Authorization: Bearer`; `/health` takes none |
| `SENTRY_DSN`, `SENTRY_RELEASE`, `SENTRY_ENVIRONMENT` | none | where errors are reported; the image sets the release |

Each address is a host and a port, an IPv6 host in brackets. A host may be a name, resolved when the listener binds: the
service listens on the address the name has then, and does not start where it has none.

A variable the service cannot start by stops it before it listens: the process prints one line to stderr,
`windmill-roadmap: <variable> <what it must hold>`, and exits `1`. A value that is not UTF-8 is refused the
same way, never read altered. The platform's door is not asked at start; a platform URL it cannot reach shows
first as `503`s once the doors are bound.

The service holds at most 13 connections: the two pools and the session of the store's claim. In production, with
`ROADMAP_ENGINE_CONNECTIONS` at `4`, it holds at most 9.

## Memory

Reaching the container's `mem_limit` kills the process, and `restart: unless-stopped` starts it again on the same store.
So four numbers in [docker-compose.yml](../../deploy/docker-compose.yml) are chosen together: the workers
(`ROADMAP_ENGINE_CONNECTIONS`), what requests may hold (`ROADMAP_DOORS_HELD_MIB`), what the kernel holds of a connection
(`sysctls`) and the limit. The most they can take is a sum ([sync-server.md](../../docs/foundation/sync-server.md) §11), in MiB:

| | As deployed | The defaults |
|---|---|---|
| at rest | 7 | 7 |
| held by the doors: three quarters of the setting | 192 | 192 |
| held by agents, their messages and then their answers: the other quarter | 64 | 64 |
| an answer each worker makes, 68 each | 272, for 4 | 544, for 8 |
| 819 internal connections, 120 KiB each behind the agents' gateway: the calls it has room for | 96 | 96 |
| 384 of the 512 public connections, 170 KiB each behind Caddy | 64 | 64 |
| the other 128 of them, live sockets of 330 KiB each | 41 | 41 |
| what waits in them, a change once for all who follow it | 4 | 4 |
| the scopes they follow | 4 | 4 |
| **the most** | **744** | **1 016** |
| `mem_limit` | 768 | 1 024 |

`deploy/test/deploy_production_test.py` holds the deployed column to the compose file and the library's limits.

Measured on 2026-12-23 in the container as compose runs it, by the cgroup's `memory.peak`, with the settings deployed
and with smaller ones, 2 workers and 128 MiB held in a limit of 512:

| Under way | Settings | Peak |
|---|---|---|
| nothing | smaller | 9 MiB |
| 4 accounts pulling 64 MiB each, three times | smaller | 201 MiB |
| 1 000 heads of 60 KB that never end, an answer of 64 MiB no one reads, 6 accounts pulling 64 MiB twice | smaller | 279 MiB |
| the same with 3 such answers no one reads | deployed | 537 MiB |

Measured on 2026-12-25 the same way, with the sum's own bounds met at once: 512 public connections, each with a head of
60 KB in 98 lines, whose unread answers fill the doors' room, and 819 agents' unread answers of 78 KB, which fill theirs.
Then 8 accounts asked for 64 MiB four times each. The peak was 651 MiB. The next connection was closed as it was accepted,
which Caddy answers `502` within 5 ms, and one was served again as soon as another had ended.

What a connection takes beside its answer's share was measured with 500 to 800 of a kind at once: 165 KiB for a public one
with such a head and an unread answer, 68 of them the kernel's; 112 KiB for an internal one with a head of 15 KB in 95
lines, 44 of them the kernel's; 74 KiB for one that has sent 60 KB of a head without its end.

A live socket takes 24 KiB while it waits. With 100 at once, each with the longest text it may send, the longest change
read and three more left unread, it took 327, 46 of them the kernel's. A change is there once for all who follow it: with
128 on one tree, half of which left 14 changes of 62 KB unread, all of it took 16 to 24 MiB. A scope takes 500 bytes at
most for each socket that follows it, and some 130 where many follow the same. With 128 that read nothing, 63 scopes
followed by each and the 4 MiB of what waits full, all of it was 45 MiB at the highest.

A pull that finds no room is answered `503 unavailable` and asked again by the client.

**When live sockets run out**, a line says so, once in five minutes for each bound, with how many are open and never whose.
A device without one sees changes at its pulls, and nothing is lost. Two of them are reports:
- `live sockets have no place for one more`: the service's 128 are taken, or the 64 of them for people who are not signed
  in. It means more people than the numbers were made for ([sync-server.md](../../docs/foundation/sync-server.md) §8.5 has
  the way to more).
- `live sockets hold more than they may together`: more than 4 MiB of changes and requests waited in them, or the scopes
  they follow took more than 4 MiB. The client that held or followed the most lost the socket that did, and opens it
  again. The sockets' own lines, `a live socket ended` with `reason=no-room` or `reason=too-much-followed`, say how many.

The third is a warning, as one client reaches it alone:
- `a client has no place for one more live socket`: an account or an address has 8 open. It means an app that opens
  sockets and does not end them, or a person with a ninth screen open.

**The host** has 3 814 MiB and no swap. On 2026-12-04 it had 2 394 MiB available with the AI service idle, so 1 114 MiB
with that service at its limit of 1 280 MiB. Of those 1 114, this service's limit of 768 leaves 346 MiB, and at rest it
takes about 10. Gym's and journal's limits are 512 each, so all four at their limits at once are 678 MiB more than the
host has. The defaults need 1 GiB, so 8 workers do not fit beside the AI service and the other two at
their limits.

**The bodies of `/mcp` and the REST fork** are in the sums. A post's caller is known before its body is read; a
refused one's body is thrown away as it arrives, and an admitted one's is held until it is answered: an agent's in the
agents' room, a fork's in the doors' (roadmap-service.md §7.3, §8.3). An agent's answer takes its message's place there
until its client has read it all, so an agent that reads nothing is refused past its account's 32 MiB: nine accounts that
asked for five pages of 8 MiB each and read none had seven held and the rest refused, at a peak of 96 MiB. So what agents
hold is no phone's. Measured the same day and way, each body as long as its route takes, sent but for its last byte and
held open:

| Under way | Settings | Peak |
|---|---|---|
| 250 forks of 2 MiB without a credential, then each answered `401` | smaller | 58 MiB |
| 1 000 of them | smaller | 157 MiB |
| the same 1 000 | deployed | 158 MiB |
| 200 accounts' signed-in forks: 64 held of 128 MiB, before the agents' room was split off | smaller | 193 MiB |

**What an agent's call makes and does not yet hold is in none of the sums.** An account's agents have four requests in
hand at once, so four of each of these:
- **its message, parsed:** at most 200 000 marks (roadmap-service.md §7.3), which take up to 60 MiB; four at once from one
  account 231, and 32 from eight accounts 542;
- **the roadmap it loads:** the same for every read and edit, since each loads the whole roadmap. Only two calls have
  theirs at once, whatever accounts they are of: the next wait their turn, up to 10 s (roadmap-service.md §7.3);
- **its answer, before it is counted and held:** at most one on each of the runtime's threads, one for each processor. The
  longest takes some 50 MiB, the list of an account of 20 000 roadmaps. An answer past 16 MiB is counted and never
  written.

Measured the same day and way, with the deployed settings, but the parsed messages, which are heap in a test program:

| Under way | One call | Four of one account at once |
|---|---|---|
| the marks and the tree of 10 000 steps with short ids, 20 000 edges, all done | 58, 47 MiB | 114, 153 MiB |
| each read of the fullest roadmap: as many steps and edges, ids of 128 emoji and labels of 200 | 151 MiB | 232 to 383 MiB, all answered within 4.4 s |
| the same reads by four clients that never pause, for 150 s | | 567 MiB |
| an edit of one step of it | 151 MiB | 465 MiB, all answered within 6.3 s |
| the same edits by four clients that never pause, for 150 s | | 743 MiB, and not killed |

**The worst:** three accounts that each send four of the densest messages at once, some 700 MiB beside what the doors hold
(an estimate). That is accepted as it is. It can take the container past its limit, and edits of the fullest roadmap sent
without a pause come near it. Docker then restarts it on the same store: a call it cut off is sent again under its
`requestId` and lands once.

**glibc keeps to two arenas** (`MALLOC_ARENA_MAX` in the image). By itself it gives each thread one, up to eight a
processor, and each keeps what it freed: 16 imports at once with the deployed settings peaked at 244 MiB on a machine
of 11 processors, and with two arenas at 87 and 101 in two runs. What two cost in speed was not measured.

## Start and stop

The binary, in order: reads its config; builds its client of the platform's doors; migrates the `sync` schema,
waiting for any other migration; creates the store under an epoch the database draws where it holds none
(`"the store is created under a fresh epoch"`); takes the store's claim, waiting `LOCK_TIMEOUT` for a tool that
has it; binds both listeners; and logs `"the service serves"`. A step that fails logs `"the service did not
start"` with its error at `ERROR`, prints `windmill-roadmap: <the error>` to stderr and exits `1`. `SIGTERM` or
`SIGINT` during the start stops it there, `"the service stops before it serves"`, and exits `0`.

It serves until `SIGTERM` or `SIGINT`, or until its claim is lost: the claim is confirmed every 5 s, and a
claim whose session the database ended stops the service: one `ERROR` line, `"the service stops"` with `"the
service's claim on the store was lost: …"`, the same words on stderr, and exit `1`, so the container restarts
and claims the store again. A listener that ends or panics stops it the same way, named. Stopping, it accepts
nothing new, gives the public listener's requests `Connections::STOP` (5 s) to be answered, gives the claim up
and logs `"the service stopped"`; told to stop, it then exits `0`.

While it serves, a tool that takes the store whole (`sync-epoch rotate`, `sync-visibility rebuild`, an import
or a pending migration) answers that a service has the store: stop the service first.

## Health

```sh
curl -fsS http://127.0.0.1:8087/health
```

`200 {"status":"ready"}` while the database answers within 1 s, `503 {"status":"unavailable"}` otherwise, each
with a `roadmap.internal.health` line naming its outcome and `micros`. The image's health check reads it.

## The internal doors

The accounts service calls these on the internal listener, each with `Authorization: Bearer $ROADMAP_INTERNAL_SECRET`
(roadmap-service.md §8.5 holds their wire):

```sh
curl -fsS -X PUT -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"name": "John Doe", "order": 7}' http://127.0.0.1:8087/internal/accounts/<account>
curl -fsS -X DELETE -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/accounts/<account>
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/credentials/<id>/revoke
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"source": "<tree>"}' http://127.0.0.1:8087/internal/signup-forks/describe
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"source": "<tree>", "account": "<account>"}' http://127.0.0.1:8087/internal/signup-forks
```

- `PUT` keeps the name a tree page's header shows, `204`; `410` for an erased account, `400` for an `order` of 0. A
  name whose `order` is below the kept one's is dropped, `204`, and leaves a `WARN` line naming both orders: the
  platform sent it before the name kept, or its sequence went back
  ([a step after a restore](../accounts/RUNBOOK.md#after-a-restore) sets it past the kept orders).
- `DELETE` erases the account for good, the library's rows and roadmap's own (activity, forks, listings, refreshes)
  in the same commits, closes its live sockets, and answers `204`, again for an account already erased. One erasure
  of an account runs at a time; another waits for it. A `503` or `500` may have come before anything was erased or
  partway through; either way the next call goes on from what is left, and calling it again by hand is safe.
- `POST …/revoke` drops every cached resolution naming the credential and closes the live sockets of a session of
  that id, then answers `204`, also for an id nothing names.
- `POST /internal/signup-forks/describe` answers the source's `{"title", "meta"}`, `404` `no-source` where it is no
  open root. `POST /internal/signup-forks` plants the fork keyed `signup-<source>` and answers `{"tree"}`, the same
  copy each time. It answers `503` `busy` while the same plant still runs; after a later admit failed, or the
  service stopped under a plant, it answers so until the request's lease passes (60 s), and the same plant then
  resumes from what landed. A plant cut short leaves the copies' `tree` rows, which no list shows until it ends.
  If the source changed before the plant was sent again, the resend kills those copies and answers `409`
  `source-moved`, then the same each time: the account holds no copy, and nothing is left to mend. If the account
  deleted its copy first, the resend answers `409` `copy-gone`, then the same each time.
- A plant whose request stored an answer that is no plant outcome answers `409` `fork-failed` each time, and logs
  once per send at `ERROR` with outcome `failed`, naming the request and the code it stored. It is a bug of ours:
  the request's stored answer never changes, so report it rather than resending.

Every failure answers `{"code", "error"}`, a `401` included; the sentence of a `503`, a `500` or a `fork-failed` never
says what failed, which the log line does. Each answer leaves one `roadmap.internal.<door>` line (`put_account`,
`erase_account`, `revoke_credential`, `describe_signup_fork`,
`plant_signup_fork`, `close_roadmap`, `reopen_roadmap`, `reported_roadmap`) with its `outcome` (`ok`, `refused`, `failed`, `transient` or `fault`, a failure and a fault at
`ERROR`), its `status` and `micros`. A body the door cannot read is logged by what kind of fault it is and its line and
column, never by its text, which the answer has. A request without the secret, or with another, is answered `401` and
leaves a `roadmap.internal.secret` line: on the `internal-doors` network that means the two services hold different
secrets.

## When a report comes in

Anyone may report a public roadmap, and a person an answer of Coach's, from the app. Each report is a row of `feedback` in
the accounts service's database, and one `accounts.feedback` line of its log says which of the two it was. The morning after
a day with a report, the owner's chat says how many came, as
[`feedback.roadmap_report`](../analytics/RUNBOOK.md#feedbackroadmap_report) or
[`feedback.coach_answer`](../analytics/RUNBOOK.md#feedbackcoach_answer). Whoever runs the service does all of this, on the
host in `~/windmill`, on the day of that message. What a report says is somebody's words: read it there, and copy no part of
it into a ticket, a chat or a log.

1. **Read what came.**

   ```sh
   docker compose exec -T db psql -U windmill windmill -XAc "
     select id, ts, context, message from feedback
     where context in ('roadmap-report', 'coach-answer') and ts > now() - interval '7 days' order by ts"
   ```

   A `roadmap-report` holds what the person says is wrong and, on its last line, the roadmap's id, `t_` and 16 digits. A
   `coach-answer` holds the question and the answer: nobody else ever saw it, so there is nothing to close, and what is
   wrong with it is mended in Coach.

2. **Look at the roadmap** signed out, at `https://windmill.works/t/<tree>`, with its steps, links and guide. Where the
   page opens the bare app, nobody but its owner can read it any more: go on at 5.

3. **Decide by [the terms](../../web/public/terms.html)**, *Acceptable use*: nothing illegal, no harassment, no spam and no
   malware. A roadmap that is only poor, wrong or not to somebody's taste stays.

4. **Close it.** This function calls a door from inside the service's container, so the secret is never typed:

   ```sh
   closing() {
     docker compose exec -T roadmap sh -ec 'curl -sS --fail-with-body -X "$1" \
       -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" \
       "http://$ROADMAP_INTERNAL_ADDRESS/internal/closed-roadmaps/$2"' _ "$1" "$2"
   }
   closing PUT "<tree>"
   ```

   No answer is a yes. On a `busy` or an `internal`, send it again until it is quiet: the closing may stand already with
   the roadmap still shown. Then look at the page once more, signed out. The gallery follows within seconds.

5. **Close its public copies.** A copy is a roadmap of its own, and closing the first does not touch it:

   ```sh
   closing GET "<tree>?limit=100"
   ```

   lists them under `copies`, newest first, with the date each was made, and `count` says how many there are; `offset`
   skips those read. `closedAt` and `public` tell how the roadmap itself stands. Look at each copy as at 2, since its owner
   may have changed it, close each that is no better, and list the copies of that one too. A private copy is not listed and
   may be shared later, so list them again after a week. The owner's own copies stand in the list as anybody's do.

6. **Tell its owner**, as the terms promise. `owner` in the same answer is their account, and their address is

   ```sh
   docker compose exec -T db psql -U windmill windmill -XAtc "select email from users where id = '<owner>'"
   ```

   Write to them by hand which roadmap it is, what rule it breaks, and that they may answer if we are wrong. They keep the
   roadmap, read and edit it, and may still press *Share*, which shows nobody anything: their app does not say so yet, so
   the letter does. Never tell them who reported it. The person who reported hears nothing, unless the row has an `email`.

7. **Open it again** if we were wrong, or once the owner has mended it and you have read what stands there now:

   ```sh
   closing DELETE "<tree>"
   ```

   It is then as public as its owner shares it at that moment. Each copy closed with it is opened by its own id.

Every closing and its end leave a `roadmap.internal.close_roadmap` or `roadmap.internal.reopen_roadmap` line, which names
no roadmap. What is closed now, with its date:

```sh
docker compose exec -T db psql -U windmill windmill_roadmap -XAc \
  "select root, owner, to_timestamp(at / 1000) as closed_at from roadmap.closed_roadmaps order by at desc"
```

Closing takes no one's right to share: the same person may make another roadmap public, which is another report.

## The public layer

Every public answer carries `Vary: Origin`, and a listed origin's also `Access-Control-Allow-Origin` and
`Access-Control-Allow-Credentials: true`. A preflight answers `204` and is not counted.
Each address in `CF-Connecting-IP` may send 25 requests a second in bursts of 50; past it the answer is `429
{"code":"rate_limited","error":"rate limited"}` and a `roadmap.public.rate_limit` line. A request without the
header is served uncounted and leaves a line with `addressed=false`: in production that means Caddy or
Cloudflare does not write it, so no address is limited.
