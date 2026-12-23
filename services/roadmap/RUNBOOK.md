# Operating the roadmap service

The [architecture](ARCHITECTURE.md) describes the crates; the [specification](../../docs/foundation/roadmap-service.md)
the doors, the store and the cut-over. Production runs it on a database of its own, and Caddy routes roadmap's paths to it.
How it is deployed, its secrets and its database are in
[backend/deploy/README.md](../../backend/deploy/README.md#the-product-services).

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
| `ROADMAP_DOORS_HELD_MIB` | `256` | the MiB requests may hold: a quarter for the bodies of `/roadmap/mcp`, the rest for the sync doors' bodies and answers and the REST fork's bodies. `91` or more, so the doors' part holds the longest answer, 68. Production sets the default, by name ([Memory](#memory)) |
| `ROADMAP_DOOR_CONNECTIONS` | `4` | the pool of hello and the doors' own reads |
| `WINDMILL_APP_URL` | required | the app's origin, the first the CORS layer lists, and the one the pages and MCP's answers link to: a share page's address and the site's card, `<origin>/og-image.png` |
| `WINDMILL_WEB_ROOT` | required | the deployed web, mounted read-only (`/srv/windmill-web`, the deployment's `./web`, as the C++ server mounts it): the pages serve its `index.html` and `gallery.html`, read as each page is asked. The service does not start unless both are there, each holding its markers; one that loses a marker later, or a store that fails a share page's read, is served the shell as read, `200 no-store`; a store that fails the gallery's read answers `503 no-store` with `Retry-After: 60` and a notice that the wall didn't load; each with a `fault` line at error level |
| `WINDMILL_ALLOWED_ORIGINS` | none | more origins, comma-separated, each as a browser sends it |
| `WINDMILL_API_URL` | required | the C++ backend's public origin, which issues MCP's OAuth tokens: `/roadmap/mcp`'s protected-resource metadata names it as the authorization server and its resource as `<this>/roadmap/mcp` |
| `WINDMILL_MCP_ALLOWED_ORIGINS` | none | the browser origins that may read `/roadmap/mcp`'s answers and its `Mcp-Session-Id`, comma-separated, or `*` for any; never with cookies, as MCP's credentials are bearers |
| `ROADMAP_PLATFORM_URL` | required | the C++ backend's internal listener, such as `http://server:8081`, where credentials resolve |
| `ROADMAP_PLATFORM_SECRET` | required | the shared secret the C++ internal doors take, sent as `Authorization: Bearer` |
| `ROADMAP_INTERNAL_SECRET` | required | the shared secret this service's internal doors take from the C++ backend, as `Authorization: Bearer`; `/health` takes none |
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
So three numbers in [docker-compose.yml](../../backend/deploy/docker-compose.yml) are chosen together: the workers
(`ROADMAP_ENGINE_CONNECTIONS`), what requests may hold (`ROADMAP_DOORS_HELD_MIB`) and the limit. The most they can
take is a sum ([sync-server.md](../../docs/foundation/sync-server.md) §11), in MiB:

| | As deployed | The defaults |
|---|---|---|
| at rest | 7 | 7 |
| held by the doors: three quarters of the setting | 192 | 192 |
| held by agents, their messages and then their answers: the other quarter | 64 | 64 |
| an answer each worker makes, 68 each | 272, for 4 | 544, for 8 |
| buffers of 1 024 connections, 128 KiB each | 128 | 128 |
| **the most** | **663** | **935** |
| `mem_limit` | 768 | over 1 024 |

`backend/test/deploy/deploy_production_test.py` holds the deployed column to the compose file and the library's limits.

Measured on 2026-12-23 in the container as compose runs it, by the cgroup's `memory.peak`, with the settings deployed
and with smaller ones, 2 workers and 128 MiB held in a limit of 512:

| Under way | Settings | Peak |
|---|---|---|
| nothing | smaller | 9 MiB |
| 4 accounts pulling 64 MiB each, three times | smaller | 201 MiB |
| 1 000 heads of 60 KB that never end, an answer of 64 MiB no one reads, 6 accounts pulling 64 MiB twice | smaller | 279 MiB |
| the same with 3 such answers no one reads | deployed | 537 MiB |

A pull that finds no room is answered `503 unavailable` and asked again by the client.

**The host** has 3 814 MiB and no swap. On 2026-12-04 it had 2 394 MiB available with the AI service idle, so 1 114 MiB
with that service at its limit of 1 280 MiB. Of those 1 114, this service's limit of 768 leaves 346 MiB, and at rest it
takes about 10. Gym's and journal's limits are 512 each, so all four at their limits at once are 678 MiB more than the
host has. The defaults need more than 1 GiB, so 8 workers do not fit beside the AI service at its limit.

**The bodies of `/roadmap/mcp` and the REST fork** are in the sums. A post's caller is known before its body is read; a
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

The C++ backend calls them on the internal listener, each with `Authorization: Bearer $ROADMAP_INTERNAL_SECRET`
(roadmap-service.md §8.5 holds their wire):

```sh
curl -fsS -X PUT -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"name": "John Doe", "order": 7}' http://127.0.0.1:8087/internal/accounts/<account>
curl -fsS -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/accounts/<account>/footprint
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"order": 7}' http://127.0.0.1:8087/internal/accounts/<account>/fence
curl -fsS -X DELETE -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"order": 7}' http://127.0.0.1:8087/internal/accounts/<account>/fence
curl -fsS -X DELETE -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/accounts/<account>
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" http://127.0.0.1:8087/internal/credentials/<id>/revoke
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"source": "<tree>"}' http://127.0.0.1:8087/internal/signup-forks/describe
curl -fsS -X POST -H "Authorization: Bearer $ROADMAP_INTERNAL_SECRET" -H 'Content-Type: application/json' \
  -d '{"source": "<tree>", "account": "<account>"}' http://127.0.0.1:8087/internal/signup-forks
```

- `PUT` keeps the name a tree page's header shows, `204`; `410` for an erased account, `503` for a fenced one, `400`
  for an `order` of 0. A name whose `order` is below the kept one's is dropped, `204`, and leaves a `WARN` line
  naming both orders: the platform sent it before the name kept, or its sequence went back (RUNNING.md's restore
  step sets it past the kept orders).
- `GET …/footprint` answers `{"holds":true}` while the engine holds anything of the account: a scope, alive or dead,
  a replica or a request.
- `POST …/fence` carries the order the platform drew for the link and answers as the footprint does; with
  `{"holds":false}` it leaves the account fenced at that order: its pushes, hellos and live upgrades answer `401`,
  its calls `503`. An order at or below the one `sync.account_fences` keeps for the account is refused `409
  fence-superseded`, worded from both orders and logged `WARN`: a POST that came late, after its own release or
  behind a later link. The platform owes `DELETE …/fence` with the same order, which lifts a fence standing at that
  order or an earlier one, `204`, also with no fence standing; a release below the fence standing lifts nothing and
  is logged `WARN` with both orders. An account a link left fenced (its phone keeps asking to sign in, `select
  fence_order from sync.account_fences where standing and mark = sha256(convert_to('<account>', 'UTF8'))`) is
  released by hand with the `DELETE` at the standing order; an erasure ends a fence too. Should the platform's
  `roadmap_fence_orders` go back (a restore), every fence is refused until RUNNING.md's restore step sets it past
  `select max(fence_order) from sync.account_fences`.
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
`erase_account`, `account_footprint`, `fence_account`, `release_fence`, `revoke_credential`, `describe_signup_fork`,
`plant_signup_fork`) with its `outcome` (`ok`, `refused`, `failed`, `transient` or `fault`, a failure and a fault at
`ERROR`), its `status` and `micros`. A body the door cannot read is logged by what kind of fault it is and its line and
column, never by its text, which the answer has. A request without the secret, or with another, is answered `401` and
leaves a `roadmap.internal.secret` line: on the `internal-doors` network that means the two services hold different
secrets.

## The public layer

Every public answer carries `Vary: Origin`, and a listed origin's also `Access-Control-Allow-Origin` and
`Access-Control-Allow-Credentials: true`. A preflight answers `204`. `/roadmap/mcp` keeps a CORS policy of its
own, so the layer dresses none of its answers and counts none of its preflights.
Each address in `CF-Connecting-IP` may send 25 requests a second in bursts of 50; past it the answer is `429
{"code":"rate_limited","error":"rate limited"}` and a `roadmap.public.rate_limit` line. A request without the
header is served uncounted and leaves a line with `addressed=false`: in production that means Caddy or
Cloudflare does not write it, so no address is limited.

## Copy roadmap's data

At the cut-over (roadmap-service.md §11, step 4) `roadmap-copy` moves roadmap's data from the C++ server's database into
the service's, as §9 lays out, and stops at the first check that fails. It rides in this image beside the service, and
runs only through **Ops · roadmap copy** (`.github/workflows/ops-roadmap-copy.yml`), dispatched by hand from `main`:

| Input | Holds |
|---|---|
| `action` | `copy` (the default): the copy, as `rehearse` and `target` say. `start-roadmap`: starts the `roadmap` service a run left stopped. |
| `rehearse` | `true` (the default): every step runs and every check is made, then the copy rolls back, writing nothing. `false`: it commits. |
| `target` | `scratch` (the default): a database the run makes and drops, which the service prepares as it starts on any. `service`: the database the `roadmap` service's container holds. |
| `confirm` | For `rehearse: false` alone, exactly `copy roadmap at the cut-over`. |

### What a run does

Its first job refuses before anything reaches the host: from any ref but `main`; a copy into `scratch`; a copy without
the confirmation; while a deploy runs or waits to run. Its second job takes the `deploy-vps` lock, which every deploy
takes, and holds it until the host's run has ended, so no deploy runs beside it. It refuses again if a deploy was
cancelled after the first job's check, and refuses a certificate that cannot seal. It then builds the capture image
(`tools/copy/cpp_answers`) and, for `scratch`, this image from the dispatched commit, and sends them to the host with
the host's scripts, once the host has room for them in its temporary folder.

On the host, `services/roadmap/tools/copy/host/copy-roadmap.sh` runs from `~/windmill`, in this order:

1. Takes the host's lock, `~/windmill/.vps-ops.lock`, for its whole life, even once its connection is lost: a second
   run refuses while it is held, and so does a run while a deploy holds it; a deploy waits for it
   ([backend/deploy/README.md](../../backend/deploy/README.md#the-hosts-lock)).
2. Reads the deployment: the images the live `db` and `server` run. For `service`, it reads the `roadmap` container:
   its image, the build that will open the store, its `ROADMAP_DATABASE_URL` and its networks. It refuses a deployment
   whose compose has no `roadmap` service, or holds no `roadmap` container, as production holds none until a deploy
   with the service's secrets set has started it, a URL that names the C++ server's database, an image that does not carry `roadmap-copy`, and a
   store that holds roadmap already or was never opened, before anything is stopped.
3. Measures the tables it restores in production's database (`pg_total_relation_size`, indexes included), then sizes
   the run from that M, as the table below says, and refuses when the host's `MemAvailable` falls short of the run's
   busiest moment plus 256 MiB, or its disk of the images loaded and the run's files. The numbers go to the sealed log
   alone.
4. Loads the images the run brought, and starts its own Postgres from the image production's `db` runs, on an
   internal network with no way out, its data in a tmpfs, its WAL bounded at 64 MiB.
5. Restores production's schema into it, then the tables the copy reads and `sync_meta`, whose one row the C++ server
   needs to start, in one snapshot: `pg_dump` in the live `db` container is the only connection to production's
   database, and it only reads.
6. Captures the C++ server's answers (`host/capture-cpp-answers.sh`), so the answers and the copy's source are one
   state:
   - clones the restore file by file, and opens the clone's closing accounts again: a close keeps an account from
     signing in, while no roadmap read looks at it;
   - starts the live `server` image on the clone, on the internal network alone, with no mail, Sentry or AI key, and
     `WINDMILL_WITHHELD_PRODUCTS` empty. It signs in as a role that may connect to the clone alone, so nothing it
     writes reaches the copy's source;
   - mints a session in the clone for each owner of an alive roadmap, and the capture image reads through the
     server's own doors, as `fixture/generate.py` does: an MCP key per owner, each alive roadmap's `get_tree` pages and
     activity, each owner's `list_trees`, and the gallery for each owner and for nobody. It refuses a server whose
     hello holds roadmap records for no owner: an image that withholds roadmap whatever the switch says;
   - removes the server, the clone and the role, whatever the server wrote.
7. For `scratch`, starts the service once on a new database in the run's Postgres until it answers ready, then stops
   it, which migrates the store and creates it as a first start does. For `service`, stops the `roadmap` service if it
   runs: the import takes the store's claim, and refuses `Claimed` while a service holds it. A service it finds
   stopped it leaves stopped, and says so in the sealed log.
8. Runs `roadmap-copy` with the restore as its source.
9. However it ended, even with its connection lost: removes its containers, network and images, starts the `roadmap`
   service again if it stopped it, then hands the runner its sentences and the report with every command's output,
   which the runner seals.

The run's limits, from the measured bytes M. Each container is capped, memory and swap alike, and ranked first for the
kernel's OOM killer, so a live service that outgrows the host meanwhile costs the run, never production:

| Container | Limit | Holds |
|---|---|---|
| the run's Postgres | tmpfs + 192 MiB | 64 MiB of shared buffers and its backends, beside its tmpfs |
| its tmpfs | 4 M + 192 MiB | the restore, then the clone or the scratch target, about M each, WAL and four databases' catalogs |
| the scratch C++ server | 256 MiB | |
| the capture's reader | 128 MiB + 4 M | the answers |
| the scratch service | 192 MiB | |
| `roadmap-copy` | 256 MiB + 6 M | the snapshot, the answers and the rows it writes |

The busiest moment is the Postgres beside the larger of the C++ server with the reader, the scratch service and the
copy. On the host of 3.8 GB, whose live services leave about 2.4 GB with the AI service idle and about 1.1 GB with it
at its limit, a roadmap of 65 MB needs about 1.5 GB with the margin.

The run stops and starts one service, `roadmap`, and only for `target: service`; it never touches the C++ server or any
other. The store's claim guards what the run cannot: a service started while the copy writes refuses `Maintained` once
its wait for the claim runs out, and one that holds its share when the copy begins makes the copy refuse `Claimed`.
The job log says whether the host's run ended clean and the sentences it wrote, all at once when it ended, so no
stage's length shows; the report is in the sealed bundle, opened as
[backend/deploy/README.md](../../backend/deploy/README.md#open-the-roadmap-copys-bundle) says.

### Beside deploys

A deploy dispatched, or a merge to `main` that deploys, while a run holds `deploy-vps` waits for the run to end, then
deploys. Only one deploy waits: a newer one replaces the older, as it does behind any deploy, and the newest commit
carries both. A run that waited behind a deploy would cancel any deploy already waiting, so the first job refuses while
a deploy runs or waits: a run of any workflow whose concurrency can take `deploy-vps`, the web release's deploy job
among them. A deploy that starts in the seconds between the first job's check and the host job makes the host job wait
behind it, having touched nothing; a newer deploy then cancels the waiting job, and when one was cancelled since the
check, the host job refuses as it starts.

A run whose connection is lost, or whose job is cancelled or runs out of time, releases `deploy-vps` while the host's
run goes on to its end, still holding the host's lock. A deploy that starts then waits on the host for that lock, 10
minutes at most, before it touches compose or any image, so it never prunes or recreates under the run; past that it
fails having changed nothing, and says to run it again once the operation holding the lock has ended. The deploy's log
shows when a held lock was released: GitHub stamps each line with its time, and the line after the `NOTE` is the first
the deploy writes holding the lock.

### Its environment, optional hardening

The host job names the environment `vps`. Nothing waits on it: GitHub creates an environment a job names on its first
run, with no protection rule and no secret, and the job reads the repository's SSH secrets as before. As it stands,
then, a dispatch from any branch runs that branch's YAML, without the refusals above. The owner can make the `main`
refusal structural when they choose: limit the environment's deployment branches to `main` (Settings → Environments
→ `vps`) and move the secrets `SSH_KEY`, `SSH_HOST` and `SSH_USER` and the variable `SSH_PORT` into it, once every
workflow that reaches the host names it.

### When something is left

- **The connection was lost** (`ssh` ended 255): the host's run goes on to its end, and a copy that commits may still
  commit. Its bundle is lost. Dispatch a rehearsal into `service`: it refuses while the lost run holds the host's lock;
  once that run has ended, it refuses on a store that holds roadmap, which means the copy committed, and otherwise
  rehearses.
- **The `roadmap` service stays stopped** (the host rebooted, or the run was killed before its cleanup): no run starts
  it on its own. Dispatch `action: start-roadmap`, which starts the service's container and watches it for two minutes
  at most until it runs healthy, or runs, when it has no health check. It refuses, naming what it saw, when the
  container is not running, when its health check fails and when it is not healthy within the two minutes, and leaves
  the container's last 50 lines in the sealed log. It refuses as well while a copy or a deploy holds the host's lock,
  since a copy starts the service again itself, and while the deployment has no `roadmap` service yet.

### At the cut-over

1. Any time before: rehearse into `scratch`. Its report must read `rehearsed`, with no difference and no audit finding.
2. Once the service is deployed: rehearse into `service`, which also proves its store is empty and migrated.
3. With the window open (§11, step 3): `rehearse: false`, `target: service`, and the confirmation. A report reading
   `committed` means every check of §9 passed in the transaction that committed. A copy that stopped wrote nothing; a
   second copy into a store that holds one refuses before it stops the service.
4. Smoke (§11, step 5).

### What the public log still shows

The repository's logs are public. Each run shows its inputs, which steps ran and how long each took, the host step's
length among them, which is the whole run's on the host; the sentences the host wrote, which name the stage a run
stopped at; the sealed bundle's sha256; and the artifact's size, 4 MiB unless the report and the log outgrow it.
Roadmap's size shows only through the host step's length, which grows with the number of roadmaps, their nodes and
their owners.
