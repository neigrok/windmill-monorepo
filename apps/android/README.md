# Windmill Android

A Kotlin/Compose app for gym: workout entry, routines, history and Coach. It shares the Windmill
account and backend. There is no subscription surface.

## Layout

| Module | Responsibility |
|---|---|
| `:platform` | Bearer HTTP transport, the Coach AI client and its runtime (`platform/ai`, `platform/agent`), account/session storage, sign-in, tokens and product-neutral shell. |
| `:gym` | Android training runtime, device storage, presentation models (`works.windmill.gym.presentation`, the screens' projection of `:gym:domain`), network/notification adapters and Compose UI. |
| `:app` | Composition root; one auth store, gym runtime, training store and notification adapters shared by activity, receivers and the Quick Settings service. |
| `:sync-core` | JVM JSON/JCS, registry descriptors, clocks, joins, identities, fractional order and digests. |
| `:sync-api` | JVM product values, Replica port, transaction readers and typed commit failures; depends only on sync-core. |
| `:sync-schema` | Generated JVM gym and journal registries and composition. |
| `:sync-engine` | Android memory/SQLite engine, writer slices, observations, HTTP/live transport, recovery, subscriptions and lifecycle sessions; bounded injected telemetry. |
| `:sync-model-server` | JVM reference model with probe, gym and journal bindings, admission, replay and live events. |
| `:sync-testing` | JVM strict client/server corpus, stepped memory engine, simulated network, mandatory properties, replay fuzz and layering. |
| `:domain-kit` | JVM values, readers, plans, drafts, action runner, ordering, refusal subjects, and what an ability is: catalog, seats and schema check. |
| `:domain-kit-testing` | JVM strict kit corpus, checks and layering. |
| `:agent` | The JVM product-neutral Coach engine (`agent/coach`): the loop, the gate and the mark of a turn the phone runs, each model round a call to the AI service. `:gym`'s Coach runs on it. See [Agent turns](agent/README.md). |
| `:gym:domain` | JVM gym actions (`works.windmill.gym.domain.sync`), training reads, progress, units and rules, including signed-out workout recovery (saved-copy checks, stranded-set placement, separate-restore steps); every shared gym domain vector. `gym/store/WorkoutImports.kt` keeps the saved-workout journal's I/O and state machine. |

The JVM sync and kit modules and the Android engine library contain the SyncAPI, client runtime, model
server and kit. The full build enforces corpus coverage, properties, replay fuzz, schema freshness and
strict layering; see [coverage, gates and remaining work](SYNC_FOUNDATION.md). The app composes
that runtime for gym, with signed-out workout imports and account decisions. `SyncRuntime.freshness(scope)` exposes corrected server time only after a completed first pull and an actual live subscription, with a clock sample and no seat/auth transition or clock jump.

Products depend on `:platform`, never on each other. See [repository structure](../../STRUCTURE.md).
Screens read colour from `MaterialTheme.colorScheme` and the room's own `MaterialTheme.gymColors`, and type from
`MaterialTheme.typography`, the brand's `WindmillType` and the room's `GymType` (`gym/ui/GymMaterial.kt`,
`gym/ui/GymType.kt`, `platform/design/Tokens.kt`); `ThemeRolesTests` keeps type sizes and hex colours out of screens.
Dynamic colour is off: the brand palette is fixed.
The app is portrait-only. Shared gym rules live in
[backend architecture](../../backend/products/gym/ARCHITECTURE.md), UI rules in
[brand foundations](../../docs/design/brand-foundations.md) and the Gym Figma file. Coach's turn is in
[Gym Coach on the AI service](../../docs/foundation/gym-coach-on-ai-service.md) §4, and its abilities, gate, records
and pictures in [Gym Coach on the client](../../docs/foundation/mobile/gym_coach.md).

## Build

Run from `apps/android`:

```sh
export JAVA_HOME=…    # JDK 17+; CI uses Temurin 21
ANDROID_SENTRY_DSN=https://local-check@telemetry.invalid/1 ./gradlew build --max-workers=4
```

- `local.properties` supplies `sdk.dir`; Android Studio writes it on first open.
- Modules use `compileSdk 36`, `minSdk 26` and Java/JVM target 17.
- Keep the full monorepo: the ladder suite reads `packages/api-contract/gym-ladder.json` directly.
- Compose UI tests use Robolectric. Gradle fetches its `android-all` jars (the root build's `robolectricAndroidAll`
  list) and the tests read them through `robolectric-deps.properties`; a Robolectric bump updates that list.
  Each Android unit-test task spreads its classes over one fork per two cores.
- On Robolectric `waitUntil` only sleeps on the main thread, so its condition goes through `runOnIdle` or the semantics tree,
  which idle the main looper. `WaitsRunTheLooperTests` holds the rule.
- Release builds use R8 and resource shrinking; debug stays unminified. `:app:verifyReleaseMapping`
  gates release assembly on the R8 mapping, listed throwable names and bundled library rules.
  Each release APK carries a deterministic ProGuard UUID in `assets/sentry-debug-meta.properties`.
- The app's lint reads `:platform`, `:gym` and `:sync-engine` with it, so an unused resource in any
  of them fails the build.
- Sync foundation checks read the shared registries and corpora directly; the schema generator and
  independent JCS oracle checks also require Python 3 and Node.js.
- `-Pwindmill.apiBase=http://10.0.2.2:8088` targets the host's local backend from an emulator.
  Empty means the production host; any other value must be an http(s) URL, or the app stops at launch.

The placeholder Sentry DSN above is for local build validation. Release assembly requires
`ANDROID_SENTRY_DSN`, or `-Pwindmill.sentryDsn`, for the dedicated Android project. Debug telemetry
is disabled unless `-Pwindmill.debugTelemetry=true` is supplied. Error reporting, event delivery,
privacy and collector tests are described in [Android observability](../../docs/ANDROID_OBSERVABILITY.md).

## Account and device storage

Sign-in uses an emailed six-digit code (`door:"app"`, `POST /v1/auth/verify-code`). The same field
accepts a pasted magic link or `token=` parameter. Other entries are codes; malformed codes are
refused locally. There are no app links.

`SessionStore` seals the credential and verified user together through `SecretVault` (AES-GCM,
Android Keystore). Account and engine credentials share one vault. Installation access uses the
same Keystore key through its own vault; its installation boundary owns failure reporting. Each vault
loads its Keystore key once, and again after a failed seal or open. It keeps the last eight secrets
it opened or sealed in memory, never a failure. A sealed value that a write removes, replaces or
fails to store leaves that memory; the vault lists the last 32 such values and never keeps them
again, not even for a read already in flight. Restoring an unchanged account, or saving the engine
credential already stored, seals and writes nothing. Backup is disabled by both manifest and
extraction rules; a Keystore failure has no plaintext fallback. An older build's plaintext session
is used only after it is sealed and persisted. If migration fails, it stays unused on the phone
for a later launch to recover; reads do not retry the failed migration during that process.
Offline restore retains a previously bound account as unverified. Only a confirmed 401 expires
identity. Sign-out stores the exact account, Keep/Discard choice and engine completion phase in a
sealed intent. Startup resolves that intent before ordinary auth restore, credential bootstrap or
sync workers, and finishes an unreadable choice as Keep; a finished engine transition retries only the original account’s credential cleanup.
Verified sign-in proposals have a separate sealed credential. The current account changes only
after the engine accepts the decision; cancelling a proposal keeps the previous account and work.

Account deletion has a separate sealed operation record, read before ordinary auth restore and
sync startup. An unknown result keeps the exact account, proof and request instant fenced until
session-independent result recovery proves closure, or until the operation is proven to have changed
nothing: a refusal for this phone's date and time (409 `clock-ahead`, or 404 `unavailable` for a send
that left at least 90 seconds inside the five minutes after its stamp by the monotonic clock), or an
unavailable receipt followed by the identical close, still accepted by its session, answering 404.
Either clears the record and lifts the fence without a restart. Known closure persists cleanup owed before
Discard, removes the original replica, owner workout controls and Coach archive/photos, and clears
only the captured credentials. Decryption or storage ambiguity fails closed. Coach owner epochs
reject late writes after cleanup, including after a fresh verified sign-in restores the same account
during its grace period. The anonymous installation identity and binding are retained.

The application owns one SQLite engine and runtime, with separate anonymous, bound and dormant
account replicas. Android subscribes only to gym; signed-out work never pushes. An empty account
accepts signed-out training automatically. When both sides hold training, sign-in presents pinned
**Add** / **Discard** counts, including refused imports retained on this phone. Work changed while
the choice is open requires a fresh decision. Sign-out asks before ending the account. Unconfirmed
changes offer **Keep** in the dormant account replica or **Discard** from this phone; **Cancel**
restores the current account’s writable standing. The held question survives UI recreation, and
local writes and ordinary sync activity remain fenced until the choice resolves.

Before numbering each nonempty outgoing batch, the runtime makes a fresh authenticated hello and
requires the server's `schema` to meet the client's registry `minVersion`. An unknown or older
server leaves ready work unchanged and retries with exponential jitter and a one-second minimum;
commit, foreground and leave wakeups do not bypass that floor. Cached schema metadata is for reads,
not delivery authorization. Idle, held-only and dependency-blocked queues make no delivery hello.
This adds one handshake per push batch. Reads remain available while the server is older; the
server's own `426 upgrade-required` still stops an older client normally.

Before every sign-in, `WorkoutImports` prepares each signed-out workout for the account. A finished
workout becomes one durable atomic strict import. An unfinished one becomes a start that refuses
joining another open workout; once the account confirms that start, a proposal Coach made on it is
minted again under its own id against the plan the account holds, then its sets follow under their own
identities and the server assigns their set numbers. A finished workout's proposal has nothing left to
apply and does not follow it. A planned start waits for the
account pull and refuses a changed frozen routine plan. Conflicting workouts remain inspectable on
the phone, with an explicit **Keep** action that imports them finished at their last set.
An unexpected failure preparing one item is reported once and keeps its source locally for retry;
other items adopt normally. Reconciliation retries that item after the account pull. A failure outside
an individual item retains the anonymous replica while sign-in selects the account; sign-out returns
to that replica so a later adoption pass can retry its work.
Dismissing a notice does not remove workout content. Refused imports retain their source on the
phone. Gym settings shows the reason and offers explicit correction and retry; dates, sets and
frozen routine lineage are never silently changed.

## Training runtime

`gym/store/` holds one feature store per screen family, each constructor-injected with the shared
`TrainingSeat` (whose replica is in hand, whether this phone may write it, and the one guarded read):
`WorkoutSession` (the workout in hand: rack, sets, movement walk, finish, and corrections to a set or
workout already on the log), `HistoryReads` (log pages and foot, opened details, record, routine
history, progress), `RoutinesStore` (routines, movement catalogue, proposals), `RecoveryStore`
(imports and On this phone), `DeletionsStore` (withheld deletes and their Undo), `BodyweightStore`,
`NotesStore` and `SharingStore` (connected log and share links). `HeldDeletes` holds the weigh-in holds and
the room's settled set deletes: weigh-in lists read the first and set lists the second. `TrainingStore` composes them with `CoachChats` and moves them together on a
change of account, an engine refresh, a restore and an account transition. Screens take a narrow
state interface and an events interface, bound to the stores by a `…Binding` class beside each
screen; previews draw each screen's main states in Dark and Daylight. The stores run training reads
and writes through `EngineTraining` and `:gym:domain`; a write commits to the selected replica at
once and the engine delivers it. Bulk history, session, record and progress reads use an injected background dispatcher;
Compose state and writes remain on the main dispatcher. Parsed history is shared per replica and
engine revision, including device-journal changes, and expires at the next session auto-close
boundary. A superseded read cannot publish into a different seat. Movement records and progress share one guarded read.
An opened workout deleted elsewhere leaves its page and says “That workout is no longer on the log.” Pending status shown by the
workout uses a published read plus unconfirmed local set values, without storage reads during
recomposition. A refusal by the log's rules is said on screen and is not reported as a failure.
`WorkoutControls` (`windmill-gym-sets.json`) holds the open workout's device controls used by the
shared `GymRuntime` and notification receivers: movement order, the movement in hand, the rack's
offer and the clock each set was logged at. It is a projection of the selected replica, rebuilt
when the replica changes. It also retains accepted sets until their engine commit succeeds. The engine keeps the
controls in the device rows `movementOrder:`, `movement:` and `rack:<session>` (`ControlsRow`, through `EngineTraining.persistControls`,
`restoreControls`); a start the server joins to the workout already open, as one an earlier build queued can be, takes
them to the joined session (the `renameKey` of `EngineTraining.deviceHooks`, gym's device hooks, engine.md §7.7), and the
`rack:deletedSet` row of each set deleted from it names the joined session too (their `rewriteValue`).
Finish and projection refreshes recover those sets before clearing the controls; a failed recovery
keeps them for retry. An adopted workout's Finish also waits for its start acknowledgment and
commits its owed sets before the finish command; while waiting, it retains the controls for Retry.
Finish receipts read the committed replica. The adoption journal retains submitted sets until their
server results arrive. A locally stranded set can be retried into the finished workout through a
guarded correction when the server advertises registry 6. A late `session-finished` refusal, a
finish or overlap that prevents correction, or a server advertising an older registry uses a
separate workout with new account identities: its
start, complete saved set and finish are acknowledged in order. The original source, values and
time survive; concurrent changes leave the source available for another retry. Settings Retry
schedules reconciliation before reporting completion. Sets carry no kind: every logged set counts
toward training totals and history.
The native **Workout** Quick Settings tile uses the notification snapshot. Its subtitle advances
only while the shade listens; reopening restores the current workout and latest-set clock. An
inactive tap opens Routines without starting anything. An active tap rechecks the owner and workout
before opening it. Routines requests clear read-only pushed navigation and preserve open drafts;
each request is consumed once, including across activity recreation.

`GymNavigator` keeps the tab and the pushed stack across recreation, and `Standing` decides what
Back means. `GymStage` moves the room's frame and keeps each frame's saved state under the frame's
key. Each pushed visit has its own identity, and its saved state leaves with it. Pushes and pops
travel along the shared X axis and tab changes fade through, 300 ms with
emphasized easing. A back gesture shrinks a pushed screen, the logger or the routine editor toward
90 % over the frame its release returns to. A Back that lands during a release cannot stop the pop
it committed to; it waits for the stage to settle and then acts on where the room stands. A busy
`BackHandler` swallows the gesture. A `BackGuard` vetoes the preview and asks instead of leaving;
only the standing frame's guard counts. The routine editor registers one: on a draft holding unsaved
work, Back, the gesture and its back arrow ask *Discard routine changes?*, a clean draft leaves at
once, and a save in flight swallows Back.
`KeepOnBack` lets a screen keep typed entry before Back leaves it; the logger's rack registers one.
Every sheet is a `WindmillSheet`, which previews Back from its own window and finishes a close it
has begun even when another Back arrives. With Remove animations on, all of these cut.

The rack and Fix set keep native number input separate from committed values. IME Done and explicit
Log set / Save fix validate the current buffer. Leaving a field commits a valid typed value the way
Done does, and an invalid one keeps its refusal and the committed value; Cancel restores the
committed value. The logger owns the rack's entry, so Hide, Finish, Back and a move to another
movement commit a valid typed value first.
`NumberEntry` owns signed/comma parsing and performed-set bounds, while `NumberStepper` owns the
stable editor, accessibility actions and accepted-change feedback. Planned target fields retain
separate domain rules. Focused number editing owns horizontal drag so it cannot page movements.

The routine movement form edits Name, Equipment and Targets together. Add/Done stages the outer
routine draft; only its Save writes the existing `SaveRoutinePlan`. Drafts retain opening movement
metadata, raw legacy equipment/count, rest intervals and stable creation identities. The store owns
an admitted save through caller disposal; the room checks its owner, identity revision, replica and
save attempt before closing the editor. A signed Regular load moves its unit below when the inline
content would clip, retaining the chosen text size, side controls and native horizontal editing.

App workouts start from a saved routine. Workouts received from another surface without a routine
retain their movement picker and read as **Free workout**. Receipts do not create routines.
The bundled movement catalogue, `SeedExercises` in `:gym:domain`, is the contract's `packages/api-contract/gym/movements.json`
written out, and a test holds it there. Only shares and connected-log credentials use REST, through `GymRest`.
`coach/turn/` is the phone Coach: `CoachTurns` (one per application, handed out by
`TrainingStore.coachTurns`) admits a question, records it and runs the turn on `:agent`'s `TurnRunner` with gym's
profile (`GymProfile`: catalog/3's tools for the seat, each strict as the catalog states it, and the words in
`gym-coach/`) and the AI client over the API origin, the pass asked with the session and the installation credential
beside it, or the installation credential alone signed out; `GymTurnHost` runs each step under the seat the turn opened with, through `EngineTraining.pinnedOn`, which keeps
`writable`'s one rule and holds to the replica and to whether it is anonymous, so a turn reads and writes nothing
during a transition, under a sign-in's open decision, or under the seat that replaced its own: it waits out what can
still be cancelled, and a change of the active replica or a rebind ends it through the engine. It runs each call
through the replica executor, a share through the Share door, writes the mark's round row at each round, and at start
recovers a turn a process death left in its last round. The record takes the streamed text every 5 s, at each round,
when the app stops and at the end, and the room draws `CoachTurns.liveAnswer`, the engine's text, meanwhile. `PictureFiles`
keeps a turn's originals and model copies in `noBackupFilesDir/coach-pictures`, with one metadata row per picture on
the replica; the engine stays in `filesDir`, and neither rides a backup or a device transfer. `TurnLease` holds an
expedited WorkManager job for the length of a turn on API 31 and above. WorkManager starts on demand
(`TurnLeaseHost`, the application's `Configuration.Provider`), `gym/src/main/AndroidManifest.xml` removes its startup
initializer, its foreground service and the permissions it asks for beyond what a job on JobScheduler uses, and a job the system restarts in a
new process finds no turn and ends. The ability catalog is the contract's own `gym/catalog-3.json`, copied into `:gym`'s
generated assets by a Gradle task and parsed at the first send.

`coach/` groups conversation models, storage, photos and screens. A conversation is the engine's `thread` and
`message` records, on both seats. While a screen of Coach stands in a started app (its tab, a pushed chat, the sheet over
the workout, History), `CoachConversations` reads them off the main thread through the seat's guarded read, again on each
revision of the engine: the chat on screen, every thread's title, and History's rows only while History is up, from what
each row says of a message alone. What Coach read's details wait for its sheet: each time it opens it asks `CoachConversations.withDetails` for one read off the
main thread. A turn running with no such screen keeps its words and asks for no read. `CoachExchange` and `CoachReply` are what a screen draws of them. `CoachChats` holds what the
composer needs for the seat in hand and starts turns; `TrainingStore` composes it with the seat's account.
`LocalCoach` atomically retains what is no engine record: the chats (the composer's identity before a turn opens a
thread, then the thread it opened, and the reader's place), composer drafts, kept drafts and draft photos, under owner
epochs that reject a late write after an account's cleanup. It also retains the onboarding answers earlier versions
stored, readable and with their drafts saveable through `CoachRoutineImports` on the replica they were had on. It drops
the conversations, requests and confirmations earlier versions kept at first load, keeping every draft, and removes the
photos only they named; their conversations stay on the server and on the web, and History starts empty.
A send goes through `CoachTurns` on both seats and its draft stays until the turn is recorded: a refusal keeps it, and a
turn withdrawn before the AI service admitted anything returns the question and its photo to the field. Stop asks the
engine, which ends the turn after the round in flight. Nothing resumes
per chat, since `CoachTurns` owns the one running turn and it survives every screen. A repeated finish share opens one
turn: its key and its turn commit in one transaction in a `rack:` device row (`OpenTurnOnce`), so a death before the chat
holds its thread finds the first turn again. A deliberate Coach entry or New chat creates a fresh identity; History,
sheets and recreation restore the selected identity. A running turn stays in its own chat while other chats remain
available. Signed-out conversations join the account through the engine's signed-out decision, so no transcript moves
by hand; a signed-out draft moves into the account's chat. An available anonymous installation can ask; bound or
unavailable installations keep History and drafts without an anonymous composer. A routine Coach creates lands at once,
with its card. Ordinary messages use native chat bubbles and the system sans; a long press opens the message's Copy
action. Finished http(s) links open in a Custom Tab, and Copy answer keeps their URLs. Long press also offers Copy link
when the full answer has exactly one distinct link. Markdown tables keep structured cells and tab-joined copy. The reveal
stays mounted from the empty pending message through its terminal answer; Stop exposes all received text. Material3
decorates the existing state input, so selection and draft ownership remain in one place.
After successful owned routine and workout reads, an empty Gym initially opens Coach when Coach can
answer: signed in, or signed out while this phone's anonymous access is available. Otherwise it opens
Routines; an account waits for its first pull. Saved or deliberately chosen navigation wins. Setup chats retain two local
greeting bubbles until their first accepted message, with the native photo picker and new-routine
editor doors. Ordinary fresh chats keep the empty composer.
Equipment metadata resolves through the current catalogue for history and training receipts; set volume
counts one or two dumbbells while estimates keep the entered weight unit. Shared HTTP framing lives in `net/GymHttp.kt`.
`sharing/` owns public workout links and their card; sharing a workout does not involve a Coach conversation.

Notes live with the account. They retain an unread state until the account's first pull
completes; subsequent pulls refresh the open notebook, and refused saves show their refusal.

Applying a routine removal saves its proposal snapshot and command identity together in the
account replica's device journal. Retry and reopening use that same command. Its explicit server
result survives interrupted waits, timeouts and relaunch; the receipt stays durable until its review
footer is visible while the app is resumed. Routines keeps an unshown removal review reachable
after the routine disappears. Refusals retain their engine notice; dismissing it clears the refused
journal entry. Receipt acknowledgment failures keep the receipt available and report
`gym.proposal_receipt_shown`; successful presentation emits `gym_proposal_receipt_shown` with
`outcome=applied`.

Workout logging persists consumed actions and timestamps. Rack, movement, account and finish
changes invalidate stale actions. Notification logging requires unlock and current identity;
native paging must settle before rack edits or logging. The silent ongoing notification can become
a system Live Update. Dismiss hides it for that workout; Show workout restores it. Elapsed and
latest-set clocks survive relaunch and freeze at finish. There are no rest alerts or set-confirmation
signals. The UI displays kilograms even with an account preference of lb.

A 426 from the engine presents **Update required**.
The local replica remains intact while network synchronization is paused. Update destination
configuration and observability are documented in [Android observability](../../docs/ANDROID_OBSERVABILITY.md).

## Local verification

The [design capture rig](tools/DESIGN_CAPTURE.md) builds against an isolated local stack, captures
current native board states in both appearances on an API 36+ Pixel emulator, and checks cold
startup with a private debug readiness probe. It preserves the APK, screenshots, manifest and an
open-workout CPU trace. Its recipes grow alongside the Android board tasks.

Use the full build above for both variants, lint, assembly and shared engine/domain gates. For
device checks, build with `-Pwindmill.apiBase=http://10.0.2.2:8096` and use `Pixel_API34_Root`.
Follow [the backend runbook](../../backend/RUNNING.md) with a separate database loaded from
`schema.sql`, on port 8096.

Changes to Kotlin in `:app`, `:platform` or `:gym` run the app's source checks alongside the changed
module's focused tests. These checks read all three modules, including library code with no screen.
From `apps/android`, run them before the full build:

```sh
./gradlew :app:testDebugUnitTest --tests '*CopyInResourcesTests' \
  --tests '*ObservabilityDocTests' --tests '*ThemeRolesTests' --max-workers=4
```

Install an APK built from `android-v0.11.0` with the same test signing key, log finished and
unfinished workouts signed out, then install this build over its data and sign in: the workouts
arrive as imports with their IDs and frozen routine lineage. Check crash/restart and
refused-import recovery. Log offline, restart, reconnect and verify the server records; exercise
Add and Discard with data on both sides, and Keep at sign-out. A same-debug-key source upgrade
does not establish published release signing.

`CoachTurnsLiveWireTests` runs gym Coach end to end on the real engine and AI client: a question answered, an ability
that writes, a proposal applied, a share, a picture, Stop, a connection lost and found, a sign-in under a running turn,
an app killed in its last round and an allowance used up. `tools/coach_turn_stack.py` stands up its stack on fresh
`wm_gact_*` databases in the local socket Postgres: the backend signing passes, the AI service, a provider it plays
and one origin in front of both, which the test steers. It runs the suite and removes its databases and listeners
after. Build `windmill_server` (backend `RUNNING.md`) and `windmill-ai` (`cargo build --bin windmill-ai` in
`services/ai`) first; without `WM_ANDROID_TURN_WIRE_TEST=1` the test skips:

```sh
python3 tools/coach_turn_stack.py --backend-binary <build>/windmill_server --ai-binary <target>/debug/windmill-ai \
  --scratch <empty folder> --ports 8475 8476 8477 8478 8479
```

No test covers: a real provider round; an NFC or collation case on an old device, since the JVM that runs the corpus and
the device hold different Unicode tables; a turn routed across server processes, since production runs one; whether
the expedited job's quota holds in real use on Android 12 and later.

The other live-wire suite requires a fresh local account credential and a single-use magic-link token
issued against that backend; the runbook's direct-database development code uses the normal auth
door. Keep credentials out of logs. Run each variant with:

```sh
WM_ANDROID_WIRE_TEST=1 WM_WIRE_BASE=http://127.0.0.1:8096 \
  WM_WIRE_BEARER="$WM_LOCAL_BEARER" WM_WIRE_LINK_TOKEN="$WM_LOCAL_LINK" \
  ./gradlew :gym:testDebugUnitTest --tests '*LiveWireTests' --max-workers=4
# Repeat with :gym:testReleaseUnitTest and a fresh single-use link.
```

Stop listeners by the selected port, drop the test database, stop the emulator and any ADB/Gradle
daemon started for the check, and remove temporary credentials. `./gradlew --stop` stops every daemon
of that Gradle version for the user, other agents' included; give each run its own `GRADLE_USER_HOME`
so that `--stop` stops only its own. Verification counts and installed
app observations belong in the task report, rather than a lasting evidence file.

## Localization

The app speaks eight languages: English, the source and the fallback, and German, Spanish, French, Portuguese,
Russian, Bengali and Indonesian. `AppLanguage` (`platform/i18n/AppLanguage.kt`) speaks the first of the person's
languages it ships, matched by language alone (de-AT is German, pt-PT Portuguese, `in` and `id` Indonesian), else
English. On Android 13 and later the system's per-app language setting offers the eight that
`app/src/main/res/xml/locales_config.xml` lists, and the language chosen there stands first in that list; the app has
no picker of its own. The build reads its `localeFilters` off the same file, so a release build's library strings, such
as Material's date picker, speak only those languages. Debug builds carry the pseudolocales, and with them the
libraries' Arabic: Developer options' English (XA) draws every string longer and accented, for checking layouts.

Copy a person reads is a string resource in the module that reads it:
`gym/src/main/res/values/strings_<area>.xml`, one file per area (the welcome carousel keeps `onboarding.xml`),
`platform/src/main/res/values/strings.xml` and `app/src/main/res/values/strings.xml`. Names carry their module and
area, `gym_<area>_<thing>`, `platform_<thing>` and `app_<thing>`, so merged resources cannot collide; the carousel's
are `onboarding_<thing>`. A verb more than one module says — Add, Cancel, Done, Try again — is one `platform_<verb>`
that `:gym` and `:app` read as `PlatformR`; a module's own strings carry its sentences. Manifest labels point at
resources too.

A new or changed string ships in all eight languages in the same change: its translations go to `values-de`,
`values-es`, `values-fr`, `values-pt`, `values-ru`, `values-bn` and `values-in` (Android's folder for Indonesian)
beside `values/`, in a file of the same name, translatable entries only. A plural gives every form its language uses:
one, few, many and other in Russian; one, many and other in Spanish, French and Portuguese; other alone in
Indonesian; one and other in German and Bengali. `TranslationsTests` (`:app`) reads every `values*/` file of the three
modules and fails on a missing or extra name, a string where English has plurals or the reverse, a placeholder that
differs from the English, a `%` that opens no placeholder in a formatted message, a plural form the language lacks or
does not use, a one-form that drops more than the count, and an ASCII quote; lint's `MissingTranslation` and
`ExtraTranslation` fail every build, release included.

- A composable reads `stringResource(R.string.x, …)`; code outside composition reads `context.getString(…)`.
- Copy decided where no Context stands — a readout in `gym/presentation`, a store's refusal, Coach's models, a
  platform API failure — is a `Words` value (`platform/i18n/Words.kt`): a `Message`, a `Counted` message, `Plain`
  text that already is what is said (a name, the server's own sentence), or a value to write: `Number`, `Date`,
  `Time`. A composable spells it with `words.text()`, other code with `words.text(context)`. It is `Serializable`, so
  saved state keeps it and spells it again after a configuration change.
- A count reads `pluralString(R.plurals.x, count, …)` from the same file, never `pluralStringResource` or
  `getQuantityString`: Android picks a plural's category by the system's first language even when the app does not
  ship it, so a Ukrainian phone would read "21 change". A sentence that carries a count is a plural, never a plain
  string, and a number is never spelled out in words: other languages agree a number word with its noun.
- `Formats` writes numbers, days and clock times in the formatting locale: the app's language with the person's region
  when they speak it (en-GB, de-AT), Latin digits always (`-u-nu-latn`, Bengali included). A whole number (`Int`,
  `Long`) handed to a message or to `pluralString` is written by it, grouped as the locale groups thousands; a decimal
  is `Words.Number(value, fraction)`, and a weight, load, tonnage or estimate is `grouped = false`, one run of digits; a
  value that rounds to zero carries no sign; a day is `Words.Date(date, skeleton)` with a Unicode date skeleton
  (`dMMMy`, `EEEdMMM`, `MMMM`), so the locale orders it and names its weekday and month; a clock time is `Words.Time`
  on the phone's 24-hour or 12-hour setting; a range is `Readout.range`. A composable reads `formats()`. No month
  table, AM/PM or hand-joined digits.
- Placeholders are positional `%1$s`, given a value `Formats` already wrote. `%d` and `%f` format in the system's
  locale and print Bengali digits on a Bengali phone.
- A number field holds its value with a point (`NumberEntry.text`, `Bodyweight.field`) and shows the person's own
  decimal separator over it (`Formats.shown`); what they type reads back as a point (`Formats.typed`), and every reader
  takes a point or a comma as the decimal, so `72,5` is never `72`.
- A sentence is one message: a value fills a placeholder, never a fragment beside it. Words said one after another
  join through `platform_words_joined` ("%1$s · %2$s"), which is `translatable="false"`. A word that could read two
  ways ("Set", "max", "All") carries a translator note above it.
- Translated text is capitalised in the app's language (`Formats.capitalized`), as a line that opens with a weekday is
  (French and Russian write weekdays lowercase); no code reads meaning out of it.
- User content, server text, test tags, telemetry names and log lines stay in Kotlin.
- `CopyInResourcesTests` (`:app`) reads the main Kotlin of `:app`, `:platform` and `:gym`, previews aside, and fails on:
  - a literal of two words or more, unless it is handed to `check`, `checkNotNull`, `require`, `requireNotNull`,
    Kotlin's `error`, an `…Exception` constructor, a `Log` call, `testTag`, `Regex` or an animation's `label`, is what
    a `throw` throws, is a `toString` that prints its class, or is a date pattern that quotes no words;
  - a literal with a letter that stands as the copy of a `Text`, an `Icon`'s description, a `contentDescription`, a
    `label`, `title`, `subtitle`, `placeholder`, `description`, `stateDescription` or `…Label`, an accessibility
    action, a toast, a snackbar, `drawText`, a notification or its channel, a shortcut label, a share sheet's title or
    text, or `Plain` — through an `if`, a `when`, an elvis or a lambda such as `ifBlank { … }`, never inside another
    call;
  - a capitalised word written straight into a list, a set or a map;
  - `pluralStringResource` or `getQuantityString` outside `Words.kt`, and a literal manifest label;
  - a resource that formats a number with `%d` or `%f`;
  - a call that names its resource but gives a different number of arguments than the resource takes.

  Its `allowed` list names the few literals that read like copy and are not. The app's lint fails on an unused
  resource.

A ninth language ships as its `values-<language>/` folders in every module, one more `<locale>` in
`locales_config.xml` and one more entry in `AppLanguage.shipped`, in one change; `TranslationsTests` holds the last two
together. `AppLanguage` matches a system language by language alone, so a language shipped per region or script
(`zh-TW` beside `zh-CN`) teaches it to match those too.

## Writing Kotlin here

- Every bound is UTF-8 bytes. `jcs` returns a `String`, so measure `encodeToByteArray()`, never `length`.
- `CancellationException` extends `IllegalStateException`, so a broad catch rethrows it, or a teardown files a failure
  that did not happen.
- `WindmillJson` leaves `encodeDefaults` off, so a field equal to its declared default leaves the body. A wire type
  declares no default on a field the server requires.
- Whatever takes a clock reads only that clock. Robolectric cannot see a read of the ambient clock behind an injected
  one, and CI's slower machines can.

## CI and releases

Recipe, once the commit is on `main` (`V` the version, `SHA` the commit):

1. `git tag android-vV SHA && git push origin android-vV`. CI tests, assembles and uploads
   `windmill-V-signing-input-run-<run id>-<attempt>`: the candidate APK, its SHA-256 and provenance, the mapping.
2. `gh run watch <run id> --exit-status`, then `gh run download <run id> -n <artifact> -D signing-input`.
3. `security find-generic-password -s works.windmill.android.release-signing -a windmill-android -w | python3 tools/release.py finalize --candidate signing-input/windmill-V-signing-input.apk --provenance signing-input/windmill-V-signing-input.apk.provenance.json --mapping signing-input/windmill-V-mapping.txt --keystore ~/.local/share/windmill/signing/android-release.p12 --out final --build-tools "$ANDROID_HOME/build-tools/36.0.0" --expected-event push --expected-ref refs/tags/android-vV --expected-version V --expected-commit SHA --expected-workflow-commit SHA --expected-run-id <run id> --expected-run-number <run number> --expected-run-attempt <attempt>`.
   The `--expected-*` values come from the run, not from the artifact's own provenance.
4. `sentry-cli upload-proguard --uuid <apk.proguardUuid of final/windmill-V.apk.provenance.json> final/windmill-V-mapping.txt`.
5. Acceptance on `Release_API34`: the eight steps below.
6. `gh release create android-vV final/windmill-V.apk final/windmill-V.apk.sha256 final/windmill-V.apk.provenance.json --title "Android V" --notes-file <notes>`, then record the release below.

[Android CI](../../.github/workflows/android.yml) builds/tests relevant main pushes and pull
requests. It deals `./gradlew build` over five parallel runners (`:sync-testing:check`, each gym unit-test
variant, `lint`, and the rest of `build`) and runs the tools' Python tests on a sixth. An `android-v*` tag or versioned dispatch also produces unpublished signing inputs:
a non-debuggable, minified APK, SHA-256, R8 mapping and schema 3 source/run provenance. The temporary signature is not the
release identity. CI has read-only repository permissions and no private signing key.
`versionCode` is the workflow run number and must exceed every previously published version code.

Release signing is local, on the owner's Mac, and the key never enters the repository or CI: the
repository is public, and a sideload signing key cannot be rotated without ending in-place updates for
every installed copy, so a compromised CI must not be able to produce a validly signed APK. The retained
PKCS12 key is `~/.local/share/windmill/signing/android-release.p12` (alias `windmill-android`), with a
copy under `~/Library/Application Support/Windmill/Backups/` and a custody record beside the key naming
both. Its password is the macOS Keychain item with service `works.windmill.android.release-signing` and
account `windmill-android`, piped into the helper's stdin as step 3 shows; it is never written to a file
or a command line. `release-signing.json` pins the public certificate. `tools/release.py finalize` checks independently
verified commit/ref/version/workflow/run identities, receives the password through stdin, verifies
the input, signs and checks the certificate and unchanged application contents. Pass
`--mapping signing-input/windmill-<version>-mapping.txt` alongside `--candidate`, `--provenance`
and the independently verified `--expected-*` arguments. The mapping filename and digest must
match provenance before the helper reads the password. The final output retains the mapping and
its digest, and `apk.proguardUuid` binds the Sentry identifier to the inspected APK. Its APK, digest
and provenance remain unpublished until native acceptance and a same-key update check pass.

After finalization and before acceptance, the release agent uploads only the finalized mapping
whose SHA-256 matches `mapping.sha256` in the finalized provenance. With the Android project
selected through local `SENTRY_ORG` and `SENTRY_PROJECT` and a locally available Sentry token, run:

```sh
sentry-cli upload-proguard --uuid <apk.proguardUuid> <final-output>/windmill-<version>-mapping.txt
```

Check the installed CLI command first with `sentry-cli upload-proguard --help`. Sentry CLI
[supports the UUID override](https://github.com/getsentry/sentry-cli/blob/master/src/commands/proguard/upload.rs);
newer versions mark it deprecated. Confirm that the Android project’s Debug Files page lists the
exact UUID. If no local token is available, record the upload and Debug Files check as pending in
that release’s notes. The mapping goes only to Sentry; never attach it to a GitHub release. CI has
no Sentry upload token, and builds and the release helper perform no mapping upload. Do not force
a production Issue: the release Robolectric envelope test and Debug Files listing provide proof.

Minified acceptance runs after review on a freshly wiped `Release_API34` Google APIs emulator,
using the retained-key candidate with a version code above 703:

1. Check non-debuggable badging with `aapt2`, the asset UUID against provenance, and record APK
   sizes before and after minification in the release notes.
2. Install published 0.23.0/code 703. Signed out, create a finished two-set workout, an open
   workout with a logged set, a bodyweight routine with negative per-set loads, a set note (a set note
   needs no account; the Notes notebook does) and a weigh-in. Update with `adb install -r`; preserve all data and finish
   the open workout. Check the image's keyboard (Gboard on `Release_API34`) minus key for uniform and per-set loads.
3. Check that `adb logcat -b crash` stays empty and logcat contains no `SerializationException`,
   `ClassNotFoundException`, `NoSuchMethodError`, `NoSuchFieldException`,
   `Resources$NotFoundException`, `Crash reporting unavailable` or `Error delivery unavailable`.
4. Exercise process death with HOME followed by `adb shell am kill works.windmill.app`. Restore
   a routine draft with Vary by set open, logger Assembly/Picker/Fix sheets, a pushed navigation
   frame, session detail and Finish sheet.
5. In airplane mode, log a set, force-stop, restart offline and finish offline.
6. Request sign-in and reach the check-email state using the owner-designated address. If the
   owner signs in, verify session restoration after force-stop, sync pull, a streaming Coach
   answer and sign-out. Record any signed-in checks not run.
7. Independently verify that a clean install opens the introduction and that Skip or Get started
   opens Coach where the phone can ask Coach signed out (it reached the AI service and holds an
   installation no account has claimed), and Routines where it cannot (offline, or the service
   refuses); the Routines tab is empty either way. On an emulator with TalkBack,
   also verify heading navigation reaches Movements, History and Performed.
8. Across devices, on one account: a conversation started on iOS reads on Android and the reverse, a running turn
   shows as answering on the other device, and a seat change interrupts it. The web's History holds both phones'
   conversations, and the phones' hold the web's.

The published [0.23.0/code703 release](https://github.com/neigrok/windmill-monorepo/releases/tag/android-v0.23.0)
speaks sync schema 16 / minimum 16, and eight languages.

- **Build.** It uses tag `android-v0.23.0` at `ee6fd7acbf00b984ad03925b5a8dfbd34478d090`, built from a tag push by
  [Actions run 48171758408](https://github.com/neigrok/windmill-monorepo/actions/runs/48171758408), attempt 1. Every
  job passed.
- **Signing.** Local finalization verified the retained certificate, the non-debuggable package, unchanged application
  contents and linked provenance. All three anonymously downloaded assets are byte-identical to the accepted files.
- **APK.** SHA-256 `8f963c6cc61e36e52f1f310e1a95e839efd09a958f2bc110bd48f8e9aec04307`, at 8,017,070 bytes; the
  unsigned CI candidate is 7,997,347 bytes, and an unminified debug build of the same commit 21,145,699 bytes. Its
  locales are the eight `locales_config.xml` lists, with no pseudolocale.
- **Update destination.** The release workflow supplies
  `-Pwindmill.updateUrl=https://github.com/neigrok/windmill-monorepo/releases/latest`. The APK contains that
  destination, which resolves to this release.
- **Mapping.** The R8 mapping, bound to the APK by `apk.proguardUuid` `9fdb1536-c391-30f5-9e10-8c1146fde9f4`, is not
  yet uploaded to Sentry: the release machine has no Sentry CLI or token. The upload and the Debug Files check are
  pending, as they still are for the mappings of:
  - 0.22.0 (`4565117a-319f-3143-8092-623ee35894f5`);
  - 0.21.0 (`24461190-6bb0-3c04-8cfd-c118700f8cf2`);
  - 0.20.0 (`969472fb-bb68-38b1-8a73-94760b1ee641`);
  - 0.19.0 (`a3dba18e-f4e1-325f-b2b2-ca4462321444`);
  - 0.18.0 (`521624fb-c3da-3d83-bf78-26510bdddd86`);
  - 0.17.0 (`1188ef80-1e35-3047-9c30-8c724578bb4c`);
  - 0.16.0 (`2be7ac5f-e208-3acb-9550-b6cfc08892fb`).

Android 14 acceptance ran on a freshly wiped API 34 Google APIs emulator against the production configuration,
signed out, on the release-signed APK:

- **Update in place.** The public 0.22.0/code694 APK's records survived `adb install -r`, which is the same-key update
  check: a finished two-set workout with a set note, an open workout with one logged set, a bodyweight routine with
  negative per-set loads, and a weigh-in. The first start from the launcher after the update showed the introduction
  once, over those records, and later starts did not. On 0.23.0 the open workout logged two sets and finished.
- **Negative loads.** Gboard's minus key entered `−20` as a uniform load and `−7` as a per-set load.
- **Process death.** HOME then `am kill` restored, each at the first try:
  - a routine draft with Vary by set open;
  - the logger's Assembly, Picker (with its search) and Fix (with an unsaved edit) sheets;
  - a pushed movement page;
  - session detail;
  - the Finish sheet.
- **Offline.** In airplane mode a set logged, survived a force-stop and an offline restart, and the workout finished
  offline.
- **Clean install.** The introduction opened from the launcher. Skip from its first page and Get started from its last
  each opened Coach with its greeting. While the AI service refused the test network's new installations (429, its
  per-network limit), both opened Routines with an empty list. With TalkBack, heading navigation reached Movements,
  History and Performed.
- **A door.** On an install that had not shown the introduction, the quick-settings tile's intent, sent with `adb`,
  opened Routines with no introduction, and the next start from the launcher showed it, with the process alive and
  after a force-stop.
- **Replay.** You → About Windmill replayed the four pages, with Back in place of Skip and Done on the last.
- **Languages.** In each of the eight languages the introduction's four pages hold the picture at one size and one
  place, split, clip or overlap no word, and give the Journal page one sentence. Bengali's product label above each
  title draws smaller than the other languages'. At font scale 2.0 in English the words lead on all four pages and
  nothing is cut. Material's date picker wrote Bengali digits on 0.21.0 and was not checked on this build.
- **Crashes.** The crash buffer held no app crash, and logcat held none of the listed exceptions.
- **Not run:**
  - 6, because sign-in and everything behind it need the owner's address and inbox;
  - 8, because cross-device needs a signed-in account on two devices;
  - a question to Coach;
  - the workout notification as a door, and a tap on the quick-settings tile itself;
  - a door opened over the introduction, which `OnboardingFlowTests` covers;
  - the app's other screens in the seven languages.

Distribution is by sideload. Published APKs through 0.7.1 use different debug certificates and
cannot update in place with the retained release key. This build reads no device records written
by 0.10.0 or earlier; installing 0.11.0 first moves them into the engine. Uninstalling removes
device-only records; preserve them before changing installation. When both sides hold training,
choose Add to transfer signed-out records.

A spoken TalkBack pass (TalkBack 16, API 37 emulator, 2026-11-01) covered Routines, the routine editor
and its movement sheet, the rack, Finish, signed-out Coach, and a signed-in Coach answer on the capture
rig's local stack. Each element was touched through the emulator's own touchscreen (`adb emu event
mouse`), which TalkBack's touch exploration treats as a finger; adb's `input tap` bypasses touch
exploration, and `uiautomator dump` suspends TalkBack while it reads the screen. With TalkBack's log
level at verbose, logcat records every utterance (`SpeechControllerImpl: Speaking fragment`) and the
text-to-speech engine's word ranges for it. An emulator has no audio check, so the speech is verified
from that log, not by ear. Heard: steppers say their value, *Edit box* and their label once (*3, Edit
box, Sets*); outlined fields say their name once; the editor's discard question is announced as it opens; the routine sheet's
*A workout is already open. Finish it first.* is announced as it appears; *Read 12 workouts · 5 weeks*
is a button. Still said twice: a rack set row (its description, then its drawn set and target), the
editor's movement row (the drag handle's *Move Bench Press, 1 of 1*, then the name), and Finish's
facts read each value apart from its label.
