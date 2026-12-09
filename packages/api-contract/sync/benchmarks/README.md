# Roadmap scale measurements

These opt-in harnesses measure the size cases in
[roadmap-on-the-engine.md §10](../../../../docs/foundation/roadmap-on-the-engine.md).
They use the synthetic probe registry. They do not register roadmap or ship probe in a production app.

`fixtures.mjs` is the common input definition for every surface. Generate it into a private scratch directory:

```sh
node packages/api-contract/sync/benchmarks/fixtures.mjs /tmp/windmill-scale/fixtures
```

The three inputs are a tree with 10,000 tags and 20,000 links, 500 boards with one child tree each, and
a signed-out copy with the same 30,000 tree records represented by 10,001 pending entries. The pending
queue includes the governing board create; a tag and two links share each remaining entry. The manifest
records the expected counts. Fixtures and generated reports stay outside the repository.

Each client measures initial pull, reopening the disk copy, the first drawn read, one tag update, and
sign-in API completion. Reopen uses a new engine over the same database in the same process; operating
system pages may remain warm. These are engine measurements without screen rendering. The pending
case signs in to an empty account, then pulls the product scope while its governing create and tree
records remain queued. That first pull measures adoption's empty-account synchronization, not upload
of the 10,001-entry queue. Assertions preserve the records and queue through that pull.

Run one harness at a time. Apply a process-group timeout to every command; use a private build/cache
directory and at most two build workers. Record `git rev-parse HEAD`, tool versions, build mode and host
with the report. Measurements are evidence, not CI wall-time assertions.

## Browser

Install the web workspace's existing dependencies and its Playwright Chromium browser, then run:

```sh
node packages/api-contract/sync/benchmarks/browser.mjs \
  --fixtures /tmp/windmill-scale/fixtures --output /tmp/windmill-scale/browser.json --port 5347
```

The runner serves an isolated Vite page, uses Chromium's real IndexedDB, and sends HTTP requests to
the JavaScript model server. Timers are disabled so explicit engine pull rounds cannot race a sender.
`--scenario large|many|pending` selects one case. Each case has a fresh browser profile and database.
`--storage disk`, the default, keeps that profile in a temporary directory, so IndexedDB writes to
disk as a person's browser does. `--storage memory` uses an ephemeral context instead, whose in-memory
IndexedDB costs more per row as the database grows. `--profile DIRECTORY` writes one V8 CPU profile per
measured phase, `<scenario>-<phase>.cpuprofile`, which DevTools opens; profiled timings include the
sampler's overhead. The report includes the source commit, dirty-tree flag, storage, browser/host
versions, client timings, every write transaction's writer hold by phase (`transactions`: from its
first request to its durable completion, queue excluded), the writer telemetry the engine delivered
(`writer`, at most 100 events a minute), and individual model-server request times. The server,
browser and profile directory close on completion or failure.

## Swift

From `apps/ios/Sync`, with the installed Xcode selected:

```sh
SYNC_BENCH=1 SYNC_ROADMAP_SCALE_FIXTURES=/tmp/windmill-scale/fixtures \
SYNC_BENCH_REPORT=/tmp/windmill-scale/swift.jsonl SYNC_BENCH_SOURCE_HEAD="$(git rev-parse HEAD)" \
xcrun swift test -c release -Xswiftc -enable-testing --disable-sandbox \
  --scratch-path /tmp/windmill-scale/swift --jobs 2 \
  --explicit-target-dependency-import-check error --filter RoadmapScale
```

This uses the real SQLite store in WAL/FULL mode and `SyncEngine` step mode, with an in-process model
server on system clocks. No sender drains the queue. The report has separate open/read measurements,
and every transaction's writer hold by phase (the `writer` lines, with their samples).
`pendingAdoptionPlan` also measures the pure lifecycle plan over the common queue, with exact adopted
entry and batch-write assertions; database persistence is excluded from that separate diagnostic.
`SYNC_ROADMAP_SCALE_SCENARIO` selects one case.

## Android kernel

From `apps/android`, with the configured JDK and Android SDK available:

```sh
SYNC_ROADMAP_SCALE_FIXTURES=/tmp/windmill-scale/fixtures \
SYNC_BENCH_REPORT=/tmp/windmill-scale/kotlin.jsonl SYNC_BENCH_SOURCE_HEAD="$(git rev-parse HEAD)" \
./gradlew --no-daemon --max-workers=2 --project-cache-dir /tmp/windmill-scale/gradle \
  :sync-engine:testDebugUnitTest --tests works.windmill.sync.engine.RoadmapScaleBenchmarks --rerun
```

The harness uses disk `AndroidSqlite` in WAL/FULL mode with Robolectric's NATIVE SQLite implementation
at SDK 35. It measures actual `SyncRuntime.signIn`, and steps the engine's pull request/application
paths against the Kotlin model server. It does not measure a physical Android device or ART. Returning
account sign-in completes before its asynchronous hello; the report distinguishes this from anonymous
adoption, which waits for hello. The report has every transaction's writer hold by phase (`writer`)
and the model server's own time by phase (`serverMs`). `SYNC_ROADMAP_SCALE_SCENARIO` selects one
case; Gradle does not see the environment, so `--rerun` runs the test again.

## C++ server over Postgres

Configure a private optimized backend build (`Release` or `RelWithDebInfo`) and build the opt-in target
`windmill_sync_scale` with two workers. Apply `backend/db/schema.sql` and `backend/db/probe.sql` to an
isolated database whose name contains `_scale_`. The runner resets sync and probe data in that database.
It requires a separate URL and an explicit reset switch; it never uses the application's database URL.

```sh
WM_PG_TEST=1 WM_SCALE_ALLOW_RESET=1 WM_SCALE_DATABASE_URL=postgresql://localhost/wm_roadmap_scale_local \
SYNC_BENCH_SOURCE_HEAD="$(git rev-parse HEAD)" \
/tmp/windmill-scale/build/windmill_sync_scale /tmp/windmill-scale/fixtures /tmp/windmill-scale/cpp.jsonl
```

The server report times real `SyncService.hello`, paged `pull`, and `push` calls through Postgres.
Fixture loading is excluded. Large/many cases pull all seeded product/tree/overlay scopes and admit
one tag update. The pending case pulls the empty product, then admits its governing create and first
three-row tree intent. The remaining pending queue is not uploaded. HTTP/TLS, client reopen, client
read and client adoption are not server equivalents and are not included in those numbers.

## Budgets and figures

The budgets each engine meets before roadmap's registry is pinned
([roadmap-on-the-engine.md §10](../../../../docs/foundation/roadmap-on-the-engine.md), "Size"). A person
sees the same phases on each device, so Swift and the Android kernel share the browser's budgets, case
by case. The reference machine is an Apple M3 Pro Mac. A figure is the median of three runs of the
commands above, each started with the 1-minute load average below 4. A client's first pull includes its
harness's in-process model server; where the report gives that server's time apart, it stands beside
the figure, and the client is judged on the rest, since the server has its own budget. **Over** marks
a figure past its budget.

Every write transaction other than a commit holds the writer at most `WRITER_SLICE_MS` (25 ms,
[engine.md §2.5](../../../../docs/foundation/engine.md)); adopting a signed-out queue at sign-in is one
§7.10 transaction and the exception. On Android the runtime holds the engine lock for a whole pull
response (§2.5); the kernel harness steps the pull itself, so its pull holds are each chunk's, reported
and not judged. A holds table gives, for a case's transactions other than commits over its three runs,
their count, the median of the runs' p50 and p99, the largest hold, and how many passed 25 ms, in bold
where that breaks the rule; a transaction it leaves out held the writer under 7 ms.

### Browser

The harness's Chromium (HeadlessChrome 145) with `--storage disk`.

| Case | Phase | Budget | 8d4056408 |
|---|---|---|---|
| large | one gesture | 50 ms | 20.6 ms |
| large | open and first read | 250 ms | 222 ms |
| large | sign-in (returning) | 50 ms | 3.6 ms |
| large | first pull | 2.5 s | 1.82 s (model server 256 ms) |
| many | one gesture | 25 ms | 15.9 ms |
| many | open and first read | 50 ms | 40.4 ms |
| many | sign-in (returning) | 50 ms | 27.1 ms |
| many | first pull | 1 s | 440 ms (model server 11 ms) |
| pending | one gesture | 100 ms | 36.1 ms |
| pending | open and first read | 250 ms | 247 ms |
| pending | sign-in (adoption of 10,002 entries) | 1 s | 477 ms |
| pending | first pull | 250 ms | 50.4 ms |

| Case | Transactions | Count | p50 | p99 | Largest | Over 25 ms |
|---|---|---|---|---|---|---|
| large | first pull | 372 | 11.1 ms | 14.5 ms | 19.5 ms | 0 |
| many | first pull | 162 | 3.4 ms | 10.2 ms | 10.6 ms | 0 |
| pending | sign-in | 6 | 13.6 ms | 407 ms | 416 ms | 3, each the adoption |
| pending | start after adoption | 3 | 21.3 ms | 21.3 ms | 21.4 ms | 0 |
| pending | first pull | 9 | 12.4 ms | 14.3 ms | 14.5 ms | 0 |

### Swift

A release build with Swift 6.4 on macOS 27.

| Case | Phase | Budget | 8d4056408 |
|---|---|---|---|
| large | one gesture | 50 ms | 1.0 ms |
| large | open and first read | 250 ms | 245 ms |
| large | sign-in (returning) | 50 ms | 0.6 ms |
| large | first pull | 2.5 s | 1.46 s |
| many | one gesture | 25 ms | 3.4 ms |
| many | open and first read | 50 ms | 9.6 ms |
| many | sign-in (returning) | 50 ms | 6.2 ms |
| many | first pull | 1 s | **7.54 s, over** |
| pending | one gesture | 100 ms | 3.2 ms |
| pending | open and first read | 250 ms | **689 ms, over** |
| pending | sign-in (adoption of 10,002 entries) | 1 s | **1.05 s, over** |
| pending | first pull | 250 ms | **936 ms, over** |

The pure adoption plan over the same queue (`pendingAdoptionPlan`) takes 269 ms.

| Case | Transactions | Count | p50 | p99 | Largest | Over 25 ms |
|---|---|---|---|---|---|---|
| large | first pull | 279 | 11.8 ms | 20.1 ms | 20.9 ms | 0 |
| many | first pull | 3,222 | 7.1 ms | 9.6 ms | 21.0 ms | 0 |
| pending | open | 6 | 0.0 ms | 233 ms | 233 ms | **3, each the store's start** |
| pending | sign-in | 12 | 0.2 ms | 818 ms | 834 ms | 6: the adoptions, and **the sign-in's first transactions at 223–235 ms** |
| pending | first pull | 21 | 1.9 ms | 241 ms | 241 ms | **6, each a round's subscription reconcile** |

Where the time goes: each of the many case's 1,074 page transactions loads the product scope's 500
boards and works out the subscription set again, so the first pull grows with the square of the
boards. In the pending case the store decodes the whole outbox of 10,002 entries at its start, in each
subscription reconcile and pull plan, and in the sign-in's first transaction, and the first read
decodes it again.

### Android kernel

JDK 21 with Robolectric's native SQLite on macOS 27, not ART.

| Case | Phase | Budget | 8d4056408 |
|---|---|---|---|
| large | one gesture | 50 ms | 9.8 ms |
| large | open and first read | 250 ms | **955 ms, over** |
| large | sign-in (returning) | 50 ms | 0.4 ms |
| large | first pull | 2.5 s | **3.15 s (model server 553 ms), over** |
| many | one gesture | 25 ms | 5.6 ms |
| many | open and first read | 50 ms | 6.0 ms |
| many | sign-in (returning) | 50 ms | 18.7 ms |
| many | first pull | 1 s | **3.49 s (model server 36 ms), over** |
| pending | one gesture | 100 ms | **248 ms, over** |
| pending | open and first read | 250 ms | **701 ms, over** |
| pending | sign-in (adoption of 10,002 entries) | 1 s | **1.03 s, over** |
| pending | first pull | 250 ms | **709 ms, over** |

| Case | Transactions | Count | p50 | p99 | Largest | Over 25 ms |
|---|---|---|---|---|---|---|
| large | first pull, pull | 661 | 11.7 ms | 20.0 ms | 32.8 ms | 4, not judged |
| many | first pull, pull | 6,117 | 1.3 ms | 4.9 ms | 24.1 ms | 0 |
| pending | sign-in, lifecycle | 6 | 139 ms | 751 ms | 784 ms | 6: the adoptions, and **the sign-in's first transactions at 132–141 ms** |
| pending | sign-in, hello | 3 | 131 ms | 131 ms | 138 ms | **3** |
| pending | first pull, pull | 12 | 76.3 ms | 128 ms | 134 ms | 12, not judged |
| pending | first pull, subscription | 6 | 93.3 ms | 105 ms | 106 ms | **6** |
| pending | first pull, storage | 3 | 69.4 ms | 69.4 ms | 71.0 ms | **3** |

Where the time goes: every transaction builds the whole device state, its outbox and cursors
included, as JSON before and after and compares the two, then compares each outbox entry's JSON. With
10,002 entries queued, each pending transaction other than the adoption and the commit holds the
writer 68–141 ms; with 1,001 followed scopes the same work runs in each of the many case's 2,039 page
transactions. The large first pull is its 221 page transactions of about 11.7 ms each, and the large
read is the reader listing and sorting the tree's rows.

### Server

A `Release` build over Postgres 14 on the same Mac. For each case the server's own time for the whole
first pull is at most half the client's first-pull budget, and one hello and one admitted push each at
most 50 ms.

| Case | Measure | Budget | 8d4056408 |
|---|---|---|---|
| large | first pull: 4 requests, 30,001 rows | 1.25 s | 937 ms |
| large | hello | 50 ms | 0.5 ms |
| large | admitted push | 50 ms | 8.4 ms |
| many | first pull: 16 requests, 1,001 scopes | 500 ms | 404 ms |
| many | hello | 50 ms | 0.4 ms |
| many | admitted push | 50 ms | 1.9 ms |
| pending | first pull: the empty product | 125 ms | 0.4 ms |
| pending | hello | 50 ms | 0.5 ms |
| pending | admitted push, the longer of two | 50 ms | 2.7 ms |

The slowest single request is a page of the large first pull, 6,211 to 9,552 rows, at 280–309 ms.
