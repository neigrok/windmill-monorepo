# Android sync foundation

A1 provides the Kotlin sync engine, domain kit and gym domain surface. The Gradle build enforces
client and kit corpus coverage, mandatory properties, replay fault coverage, schema freshness and
strict layering. A2 composes that engine into the shipping gym, imports signed-out workouts at
sign-in and uses engine account decisions. See
[the app verification loop](README.md#local-verification).

## Modules

There are 13 Gradle projects: nine JVM modules, Android `:sync-engine`, and `:app`, `:platform`, `:gym`; `:agent`
holds no sync code.

`ScopeReader.serverSchema()` reads the account's last successful hello version, or null before it
is known. The engine persists it with account metadata, replaces it on downgrade and clears it
after an unauthenticated hello. `SyncStatus` publishes changes; sign-in, bound-account restoration
and reconnection refresh the advertisement. `ActionRunner` requires an injected
`ActionContext`: the synchronous pure kit reads its nesting flag through that port. The testing
coroutine-context element and entry helper live in `:domain-kit-testing`; the shipping adapter is
`gym/store/EngineTraining.kt`. Child contexts copy the flag, dispatcher hops retain it, and
independent entries are isolated. No coroutine owner exception is used.

The engine has normalized device, stable replica-handle, row-set, row/reference, spent, cursor,
known-scope, outbox/touch, notice and device-row storage. Staging swaps and forgetting/purging
release row sets atomically; deletion follows in bounded transactions. A fair lock serializes
writes. A transaction changes a structural copy of the device. When the copy differs, the store
rewrites the device row, every replica row and every staging row set's payload, writes the outbox,
touch, notice, journal, inverse, cancellation, cursor, known-scope, spent and device rows that
changed, and reconciles staged rows with what the database holds. A failure before the commit leaves
the device it started from; one after keeps what it committed. Each pull chunk rechecks its replica,
subscription/known scope and requested cursor inside the transaction. Pull chunks, settling slices
and push result batches adapt to measured writer time, including metadata persistence and commit.
The crash hook stops after a durable transaction, before publication; a body failure still rolls
back. Corpus crash budgets use deterministic slices.
Deleting the last device key removes its empty product map, matching journal vectors and SQLite.

Records views expose loading/loaded states, retain their last snapshot on a same-account read failure,
retry, share weak cached identities and update affected records. Each refresh covers an invalidation
version and replica; an advance before acquiring the writer forces a full read. Publication stays
under the writer lock. Replica/account transitions clear cached record snapshots before a new read,
including failed reads. HTTP hello/push/pull and bounded live frames
use strict JSON, account checks and cancellation. The runtime owns sender/puller/live workers,
request deadlines, server waits, backoff, heartbeat, holds, subscriptions and cleanup. Sign-in/out
sessions pin decisions, account and hold generation. Lineage, fork guards, reidentification, epoch
changes, refusal folding, restamping, write maps and intent-result/device hooks are transactional.
The sender conforms each entry it numbers or sends again to the registry (engine §7.4, `push/conform.json`):
a queued write is sent without the names its registry retires, and an entry left with nothing ends silently,
with no notice, while the intent-result hook answers its gesture `ok`. Views draw a pending write with
declared fields only. A restore built at Reserve or Materialize names only declared fields; a restore an
older build already bound is sent as bound, and admission's `invalid` settles its slot skipped.

The release timer retries a store failure on its own backoff ladder, never sooner than a second, and
preserves cancellation. A live worker that cannot read its seat waits out its backoff, which no wake
cuts short, before it reads the seat again, and waits even when the backoff drew no time.
Removal predictions stamp life dead, retain a minted/derived record's born,
and carry no born for keyed records. Seven deterministic public-path regressions cover the queued
partial-refresh/sign-out race, clearing snapshots when the new account's read fails, three failed
release transactions followed by a real push, shutdown during release backoff, and ActionRunner
removals through ApplyProposal, CorrectSession and a non-wholePut keyed test binding. Each removal
case checks offline drawn state, server acceptance/settling and refusal rollback. The seven tests
failed before their fixes.

Keyed predictions carry the drawn life when their presence does not change, matching Swift.
Refusal and held Undo fold commands whose predictions inherit the source's life, including
transitive predictions, while preserving unrelated intent deltas. Four public-path regressions
cover intent and predicted deletions, restored confirmed-alive rows, records views and notices.

An opted command (engine §2.4) keeps its prediction as one projection per scope in its outbox
entry's JSON (`predictions`), its origin's always present, and from its `ok` the receipt it was
accepted with (`acceptedEffects`). Both are additive: entries written before them read unchanged.
`outbox_touch` names every scope an entry's deltas are in.
A projection draws over its own scope until that scope's cursor covers its accepted seq or the scope
ends; the entry resolves when every projection is covered. Once its receipt applies, the command's own
intent draws, and later queued work follows, at the versions the server accepted. `HTTPTransport` takes the registry's opted
command names: a push carrying one may be answered with up to `SCOPED_RESPONSE_MAX_BYTES`, and every
other push within `PUSH_RESPONSE_MAX_BYTES` (4 MiB), and a hello within `HELLO_RESPONSE_MAX_BYTES` (64 KiB). Android's
registries declare no opted command.

The registry compiles every place it declares a record identity — ids, key parts, `ref` fields,
`ref<t>` arguments and `refPaths` leaves (engine §2.4 References) — once, into `Registry.references`.
Value and argument checks, dependents and every write map read identities only through it; a map
renames each delta, guard, receipt row and argument in two passes, global leaves first and then
scope-local ones, and a proposed creation moves only with its own retained target.

An act opted into Undo (engine §7.3 Undo of an act, `ActRequest.undo`) journals each segment's source
entry with its recipes, its first local preimages (each with the confirmed row and epoch it was read at,
stepped over each of the device's own acknowledged writes of the record whose receipt continues it, at the
capture or at that write's ACK) and the values it left, and each `ok` or terminal refusal in the result's own
transaction. An Undo skips a field unless the journal's own receipts chain from that row to the act's last write; a Redo writes back
the values the act left. An `ok` whose receipt or inverse outcomes the replica cannot read still
acknowledges its entry, ends its projections and reports `sync-push-malformed`. The `Replica` port's `cancelHeld` is the held-only Undo; its `requestInverse` cancels a
wholly held act, or reserves inverse slots at the end of commit order that stop the sender until the
act's sources are authoritative, then binds them into restore or product inverse commands;
`readInverseResult` and `releaseReversibleAct` answer and release. The kit's `ActionRunner` offers them as
`cancelHeld`, `undo`, `redo`, `inverseResult` and `release` (domain-kit §9.6). The journal,
inverse requests and cancellation receipts are replica JSON (`journal`, `inverses`, `cancellations`);
SQLite schema version 2 keeps each as one row of its replica in `reversible_act`, `inverse_request` and
`cancellation`, written only when it changes. A version 1 store gains the three empty tables when it
opens. Android's registries declare no restore or inverse command.

A composed act (engine §7.1, domain-kit §9.7) decides in parts inside one act's prepare: `ActContext.stage`
commits a part's segment to a tentative copy of the replica and answers its local refusal, and `beginPart`
opens the next part's load, which reads and mints through every staged segment. The copy is thrown away;
the request's segments commit afresh under the act's one hold. The kit's `ActionRunner.runComposed` runs
its parts this way and refuses them all, in the refusing part's words, before anything is written.

The JVM model server implements probe, gym, journal and roadmap bindings. Step mode drives the production
engine's sender/result batches and puller/page chunks/settling, with virtual clocks and transport.
Step mode leaves sender waits pending until the caller advances its virtual clock; timed-out pulls
retry, and live/pull answers remain bound to the requested replica across lineage changes. Live
channels close on replica renewal, leave, authentication pause and shutdown.

Gym consumes registry v16/minimum 16. The model server binds the Coach conversation types `thread` and
`message` (gym Coach §9.1), and authors routine revision/original count,
proposal base revision/name/change count, note content time and immutable Coach creation snapshots.
The gym domain decodes that metadata without including it in client fields, plans or guards;
`RoutineCreation` is an independent read-only entity. Note positions are dense ranks from zero;
held notes keep their stored rank until removal is released.

The network simulator covers all required faults and engine paths, served-principal isolation,
active-replica announcements, every seat's draining, admission/view equality, caps, digests, access
and non-resurrection. Journal fuzz independently tracks document winners through reordered saves,
claim replay/conflict, blanks and future content, and checks full pages, digests, clocks and audit
retention after every admission. Neither simulator implements client reconciliation.

Telemetry defaults to no-op, uses bounded 64-event drop-oldest queues and a 2s cooperative sink
deadline, and never waits in the writer. Only operation/outcome enums and allowlisted static codes
are emitted; no content, token, account or raw exception message enters events. Storage, transport,
lifecycle/cancel and shutdown expose injected hooks. Diagnostic/testing histories retain at most
1024 entries. Delivery may drop events on overflow/shutdown. The app supplies Sentry/event adapters
through `Telemetry`.

## A1 gates

Each gate below names what it runs and what must hold. Re-run
[the app verification loop](README.md#local-verification) for current results.

Run from `apps/android`, with `ANDROID_HOME` pointing to the SDK:

```sh
export JAVA_HOME="$HOME/Applications/Android Studio.app/Contents/jbr/Contents/Home"
export ANDROID_SENTRY_DSN=https://local-check@telemetry.invalid/1
./gradlew build --max-workers=4
./gradlew :sync-testing:conformance :sync-testing:serverCorpus :domain-kit-testing:corpus --max-workers=4
python3 tools/schema_gen.py --check
```

| Gate | What it runs and what must hold |
|---|---|
| Full build | `./gradlew --max-workers=4 build`: app, platform and gym debug and release assembly, normal lint, and every module's `check`. |
| Client corpus | Every client corpus file is claimed: 0 unclaimed. Every protocol transcript generates requests through Engine, uses actual model replies, and compares client returns and final devices/ended/server state. |
| Server corpus | The model server runs every server-role file and protocol transcript, 0 failures. |
| Kit corpus | Every kit corpus file is claimed: 0 unclaimed. Every gym domain corpus file is claimed: the gym domain suite runs it, another suite reads it, or it is named not applicable. Every vector the suite runs passes. |
| API and engine | API tests, and engine tests per debug/release variant: 0 failures, the opt-in scale benchmark skipped without its fixtures. They include native SQLite on SDK 26/27/28/29/35 and transport/runtime failure paths. |
| Kit and model units | Kit, kit-testing, gym-domain and model-server tests: 0 failures. |
| Test execution | Sync-testing's ordinary and mandatory-property tests: 0 skips, 0 failures. App and platform tests per variant: 0 failures. Gym tests per variant: the live-wire tests skipped without their environment, 0 failures. |
| Properties | P1/P3/P4/P5/P6/P7/P8: 128 distinct seeds each. P1 asserts laws; P3 compares drawn rows after each result and pull; P4 checks admissions; P5 order; P6 digests; P7 merges and token occurrences; P8 frozen-server-clock recovery under holds, undo, retire, keyed carriers, orphans, later writes, epochs and 409. |
| Network replay | 128 seeds × 128 steps check every entry and produce every coverage event. Five seeds × 128 steps × 2 runs pass deterministic equality. Thirty 60×60 coverage surveys (first seeds 1,1001,…,29001) pass with 0 misses, each event produced by at least 10 of a survey's seeds on average. |
| Journal replay | 60 seeds × 160 steps from replica and server origins produce every journal path and every failure event: rollback, process death, unauthorized reply and lost reply. Thirty 60×160 coverage surveys pass with 0 misses, each event produced by at least 10 of a survey's seeds on average. Deterministic replay passes. |
| Layering | Root and kit suites: every deterministic module's compiled classes, 0 findings. The project model rejects every model attack, and every owner attack fixture is denied except the allowed ones. JVM engine artifact: 0 Android references. |
| Schema | `--check`: 0 stale files; its generator tests pass. |
| Independent oracle | JCS: 4096 random finite IEEE-754 patterns plus integer/format boundaries, 0 differences. Portable patterns are accepted, refused and matched as whole values. Subprocess tests cover stalled I/O, bounded draining, limits, exit, crash and startup failure. |

The shipping Coach continuation test awaits its asynchronous answer becoming visible before
checking the retained conversation/request identity. Compose idleness does not track the store's
IO work; the wait is bounded and retains the original visibility assertion.

`check` depends on full client/server conformance, mandatory properties, the replay fuzzes (replay
invariants and coverage surveys, a test JVM each) and layering; ordinary tests also enforce every client
file. The kit check includes its strict corpus and layering. Android CI runs the same gates;
no CMake or Docker target owns these modules.

## Interpretations and discrepancies

- Generate the full gym+journal+roadmap composition v16/minVersion 16; production automatic
  subscriptions remain gym-only. Journal client vectors and fuzz are mandatory. The corpus README
  includes `journal/claim-edit.json`, which §11.1's table omits; the client runner claims it too.
- The runner guard follows Kotlin's coroutine context through an injected pure port. It cannot
  discover CoroutineContext from a synchronous function while obeying §2.3's owner denial; the
  actual context adapter belongs at the permitted boundary. No SyncAPI change or layering exception.
- The `Nfc` class needs both `Normalizer` and `Normalizer$Form`. Invokedynamic exceptions name only
  actual bootstrap owners.
- JSON follows Swift's depth-128, duplicate-key, surrogate, UTF-8 and nonzero-underflow checks.
  JCS keys sort by UTF-16; byte ordering uses UTF-8 without NFC normalization. NFC belongs to kit
  text values. Registry integers use Long; mint length must also fit Kotlin Int allocations.
  Schema-valid but unsatisfiable domains are retained, matching reference validation.
- Fractional quantum whose reciprocal overflows is rejected like JS; Swift Quantum currently
  accepts Infinity through rounding. Other quantum arithmetic follows the binary64 oracle.
- API26/27 use DELETE rollback journal + FULL durability because those framework versions cannot
  configure every WAL connection's synchronous mode. API28/29 use FULL OpenParams; newer APIs use
  per-connection FULL. Native tests cover the selected SDKs.
- Write maps retain Swift's keyed guard IDs and base-text key rewriting. JS `rewriteEntry` omits
  both; suspected reference omissions because later guards/base-unknown recovery need resolved IDs.
  No supplied vector distinguishes them. No executed shared vector is believed wrong.
- Removal predictions follow the kit's existing `Prediction.remove` mapping: Delete for
  minted/derived identities and Put(false) for keyed life. The shared corpus covers predicted life,
  serial overlays and refusal/Undo folding. Keyed predictions use a non-wholePut binding because
  the registry prohibits commands predicting wholePut types.
- `LEAVE_DEBOUNCE_MS` applies to web tabs. Android process-level leave releases holds immediately
  and makes one bounded best-effort push. Product liveHint is injected and defaults false.
- Journal fuzz seeds old/future content and revision history through server-origin saves.
  A1 introduces no store migration.

## Remaining and verification limits

A2 implements product lifecycle, transport/token/fork-guard/telemetry composition and UI. Its
installed-app evidence and limits are recorded separately. Nightly replay
against the real backend/Postgres remains unwired; its CI workflow is outside this territory.
Physical power loss and Android writer latency were not verified in the A1 gate. Android CI runs
the gates on hosted Linux for every pull request and every merge to main. Native Robolectric SQLite
and MockWebServer cover transactional failure,
close/reopen, cancelled requests, stalled output, bounded queues and shutdown. Coroutine deadlines
require cooperative suspension; synchronous commit bodies cannot be preempted.

Whole-repository searches found no external Kotlin consumer of changed runtime/testing surfaces.
All ActionRunner construction sites and test display consumers were updated. Wire/schema/corpus
formats are unchanged. Outside-territory documentation inventories remain for their
owners: root `CLAUDE.md:11`, `STRUCTURE.md:33`, `STRUCTURE.md:106` and the model-server module inventory in
`docs/foundation/domain-kit.md:166`/`:182`; A2 observability/flow inventory
belongs in `docs/ANDROID_OBSERVABILITY.md`. R118's delivery notes in
`docs/foundation/engine.md:3235` still describe Kotlin's v5 work as pending, and its Swift consumer
inventory at `:3244` predates the current Swift v5 implementation; those shared notes are outside
the Android territory.
