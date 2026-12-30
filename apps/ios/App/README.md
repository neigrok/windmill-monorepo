# Windmill · Roadmap, Journal and Gym

The product app uses `works.windmill.app`, the previous TestFlight bundle identifier. iOS 18 is the
minimum. Generate the project with `python3 Tools/generate_project.py`, then open `Windmill.xcodeproj`. Generate it
again after a file is added or removed, before any build or test run: the project is not tracked, and one generated
before a file existed builds and tests without that file, every test still passing.

The default build connects to `https://windmill.works` and saves on the phone without an account.
Configure `WM_SERVER_BASE_URL` with a local server origin, or launch with `-server` followed by one. Every product's
service stands under its own name on that one server, and the account, the subscription and AI under `/v1`; native
authentication uses `/v1/auth`. `tools/local-stack/local_stack.py` starts every service behind one origin: an app launched
with `-server http://127.0.0.1:18600` signs in there with any address and the code `482913` (the verify skill, "The iPhone
against the stack"). Sessions come from the response body and are kept in Keychain; native authentication does not retain
cookies.

The phone keeps one store a product, roadmap, gym and journal (engine §2.4 One registry a product), each with its own
engine and service: roadmap's syncs through `<base>/roadmap/v1/sync`, gym's through `<base>/gym/v1/sync` and journal's
through `<base>/journal/v1/sync`. A product's own requests go to its service too: gym's shares and Coach's under
`/gym/v1`, journal's echoes under `/journal/v1`, and a roadmap's forks and progress at the addresses the
roadmap service keeps. `AppRuntime` builds the three from the domains' registries over one `ServiceTransports`, HTTP or
the in-app model of each service, and holds them as `SyncReplicas`: one session, one account change over all of them,
roadmap's the seat that says whose phone it is. A room writes and reads through its own store's runner (`roadmapRunner`,
`gymRunner`, `journalRunner`); the shell reads the account across all three: *Backed up*, which waits for every change
no service has confirmed and every refused save the person has not dismissed, kept work, a session refused, an update
needed, while offline is the device's network path, which every store reads alike. A store that never joined
the account the seat holds, its service out of reach as the person signed in, joins once it answers, by the shell's one
loop. The stores stand under `WindmillStores` in Application Support, a folder a product. A phone updated from a build
of one store for every product signs in again: its folder, `WindmillSync`, is deleted unread at the launch, and a
deletion that fails is reported (`storage_delete`) and tried again at the next. A person's words stay out of every
report, and each one of a store's says its `product`.

Apple sign-in is off by default and the built app declares no Sign in with Apple entitlement.
Set `WM_APPLE_SIGN_IN_ENABLED=YES` only for a server configured for native Apple verification; the
release workflow reads it from the repository variable `IOS_APPLE_SIGN_IN_ENABLED` (default NO). Device
Release builds use automatic development signing with your team; App Store export signs for distribution. Enable Sign in with Apple for this bundle ID.
An actual Apple ID on a device is required for the production Apple flow.

Debug simulator launches support `-model-server` for the full engine model transport. It answers inside the app,
so the engine counts it online whatever the simulator's network path reports. It supplies email code `482913` and a fake Apple identity; these authentication shortcuts are absent in Release.
An unbound fake Apple identity returns a memory-only ticket before any account or session exists.
`-apple-fixture linking` uses a relay address; `offline` loses connectivity after Apple authorization;
`expired` advances that ticket past its 15-minute lifetime; `taken` binds Apple to an account with
data; `empty` binds it to an empty account whose door can move. Boards `23-start`, `23a`–`23d` and
`24a`–`24d` seed the existing email account through the real engine. `23-start` opens Keep for full
interaction; `23c` holds the linked receipt for screenshot inspection. `-adoption-workouts N` and
`-adoption-pages N` set what the phone holds before `23d`'s sign-in (one page by default; workouts give
the account training too), so it asks the sign-in question of 23d–23j. Board `16e` leaves three
changes the server never confirms, with You open on Sign out. Board `02-returning` seeds an account of 142 journal
pages and 38 workouts, the gym last written to, which Apple opens from Where to start?; `02-returning-held` serves small pull
pages, answers four signed-in pulls a second apart and holds the rest, so *Bringing it back* climbs, then stands part-way. A new address plus a valid
code exercises `no-account`; wrong digits exercise the collapsed code refusal. `hello-failure` fails
the first authenticated engine hello after an Apple ticket and freezes the authentication backoff
clock, so Try again exercises manual recovery without racing automatic recovery or reusing the
consumed ticket. `-restore-board` retains the board database and skips reseeding for
relaunch content checks. The model also
supports subject/email matches, spent/unknown tickets, code reuse and a concurrent subject-binding
race in `AppleLinkingTests`. All writes and reads use the existing auth diagnostics with bounded
labels; no fixture secret enters telemetry.
`-board <PNG stem>` isolates a fixed-date fixture using the real journal actions and engine.
A launch with a board or a scenario presents no introduction, except on a board named `onboarding-…`, whose launches, the
one that seeds it and each `-restore-board` after it, decide it as a launch without a board does: `onboarding-fresh` is a
phone holding nothing, `onboarding-holding` one that already holds a journal page, and `onboarding-live-activity` a phone
holding nothing that keeps the phone's own clock, as every board with `live-activity` in its name does, for the Live Activity
of a workout started on it.
On the `workout-inflight` boards, `-log-set-on-signal` logs a Pull-up set each time a UI test posts the Darwin notification
`works.windmill.fixture.log-set`, as a set logged outside the app lands under a sheet open over the workout.
`-scenario <name>` isolates a launch's storage under that name.
`-scenario <name> -report <absolute JSON path>` exercises anonymous writing, Keep, email sign-in,
backup, session revocation, same-account reauthentication, sign-out Keep, and a second sign-in. A local
server run supplies `-code-file <absolute path>` with development codes in its isolated database.
Gym end-to-end tests use `-scenario gym-e2e` (signed in) or `gym-e2e-anonymous`; for Gym, `-code-file` names a JSON native session (`account`, `token`, `email`), as the local stack keeps one. Against the stack, `GymIntegrationFlowTests` reads the accounts, the loads, the proposal and the removal `tools/gym-e2e/drive_stack.py` prepared for it from the files `WM_GYM_E2E_IDENTITIES`, `WM_GYM_LOAD_CASES`, `WM_GYM_E2E_PROPOSAL` and `WM_GYM_E2E_REMOVAL` name, and what the server holds through gym's tools at `/mcp`, and `TEST_RUNNER_WM_GYM_E2E_SENTRY` names the Sentry DSN those runs report to. These simulator-only fixtures use the real engine and native UI. `JournalIntegrationFlowTests` writes, waits offline and backs up against `tools/local-stack/local_stack.py`, reading `WM_STACK_ORIGIN` and `WM_STACK_SESSION`; without them it skips. `JournalTalkIntegrationFlowTests` runs five takes through the real pass door and AI service against `tools/talk-e2e/talk_stack.py` (a take that ends, one the allowance cuts, one whose cut connection goes on in a new session, one whose connection dies silently and one recovered after the app is ended), reading `WM_TALK_E2E_SERVER`, `WM_TALK_E2E_SESSION`, `WM_TALK_E2E_CONTROL` and `WM_TALK_E2E_SENTRY`, which its launches pass as `-sentry-dsn`; without them it skips. Its launches add `-talk-microphone played`, which in Debug simulator builds gives the driver `TalkDriver.make` composes the fixture's played microphone (`PlayedMicrophone`), saying a second of speech and pausing two, in place of the system's.
Without `WM_GYM_E2E_SERVER`, conflicting-workout adoption uses `-scenario gym-e2e-conflict`.
A separate client seeds the model server through real Gym actions; atomic snapshots
preserve server rows and email sessions across explicit app relaunches. A simulator-only accessibility
value exposes confirmed rows to the same assertions the stack's runs use. Missing, corrupt or
unwritable snapshots fail the fixture. Against the stack, the test reads those rows through gym's tools.
The report pauses at `revoke-session` and `signed-out`; a local verifier performs the server step and
writes that checkpoint name to `<report>.ready`. The signed-out checkpoint includes the credential
for local replay verification; the final report contains no credential.

`SubscriptionModel` (`Sources/SubscriptionModel.swift`, wire types in `Sources/SubscriptionWire.swift`, StoreKit 2 and HTTP
adapters and the AI allowance reader in `Sources/SubscriptionStore.swift`) owns `GET /v1/subscription`, the AI service's
`GET /v1/allowance` (through the app's AI client under gym Coach's use, a new pass each read, read again after 2, 5 and
15 seconds while an account holding Windmill One reads as free there, its grant not yet arrived), INV-12 purchasable gating,
StoreKit 2 purchase and restore for `works.windmill.app.one.monthly` (a restore says apart an App Store that holds no
Windmill One, `restoreFailed(.nothingFound)`; one it could not reach, `restoreFailed(.storeUnreachable)`, whose Try again
restores and never buys; and a purchase the service took that turns on no Windmill One for the account,
`restoreFailed(.notEntitled)`), `POST /v1/subscription/app-store/claims` (finishing transactions on 200, 202 and 409,
polling on 202 until `windmillOne` is true, keeping transactions unfinished on 400, 401, 429, 503 and transport errors; a
purchase's or restore's claim refused with 429, 503 or a transport error is tried again after 5, 15, 30, 60 and 120
seconds while the sheet says Windmill is still adding it, a try on a paused session counting as refused, then
`claimStopped` says it could not be added and its Try again, `claimAgain()`, starts the tries over), unfinished transaction reclaim at signed-in launch and `Transaction.updates`
(skipping transactions whose `appAccountToken` names another account), and account-change resets. `Sources/WindmillOne/`
holds the one Windmill One screen, `WindmillOneScreen`, which every door opens: You's Plan row pushes it, and Coach's
`Get Windmill One` and Talk's press without Windmill One, when `canBuyAppStore` is true (`CoachTab.swift`,
`JournalModel.open(_:)`), open it over the room as `WindmillOneSheet`, both through `openWindmillOne()`. Top to bottom it is
the stained-glass `Roundel`, in every state; one headline; what the account holds, with its Manage and refund doors; what
Windmill One gives; and, in the reach band, the one act the state allows. `WindmillOneState` decides all of it from three
values: `PlanStanding`, what the account holds in every §3.2 state, with its lines, facts and footer; `PurchaseProgress`,
where a purchase or a restore stands; and `canBuyAppStore`. What Windmill One gives is said to whoever has it or may buy it
and to no one else, and an ended subscription is bought again in place. Every opening reads the plan
again, `refresh(quietly:)`, under the plan already shown. At the accessibility text sizes the band ends the
page instead of standing over it. The picture is 208 pt, and on a short screen gives way to the words under it. The picture is `Assets.xcassets/windmill-one/offer.imageset/offer.jpg`: a square cut to
the glass's circle, without its frame, at least 624 px a side, replaced by replacing that file. Beside the screen stand Apple's Manage
Subscriptions / Refund / billing-message sheets (`StoreKitActions`, `StoreKitMessagesModifier`), and
the first fact of account deletion (`DeletionPlanFact`, drawn in `AccountDeletion.swift`): one short line for each
subscription that keeps charging, a sandbox one too, each with `Manage subscription` under it; that the plan is not known
when it did not load; and Delete held while the plan is read. A sentence that names Apple or the App Store is said of an App Store subscription alone; another
store's subscription keeps its fields, and its `Manage subscription` when the response's `manage` names that store with a
URL. The lines that say AI runs on the free allowance are said of a production subscription, unless the loaded allowance
is tier `one`. Nothing about Windmill One is shown while signed out,
and no buy control appears while `purchasable` is empty or before the app's own `AppTransaction` verifies. A TestFlight
or App Review build buys in sandbox as a production build buys for real: a sandbox purchase counts for every account
(subscriptions.md §6.2), so the reviewer signs in with Sign in with Apple and buys with their own sandbox account. The
response's `allowlisted`, always true, is no longer decoded. `TalkAccess` (`Sources/Subscription.swift`) still reads
`GET /v1/subscription` on its own.

**The answers about AI services** (`docs/design/ios/ai-consent.md`). Coach, Talk and Echoes work with an AI service, and
each waits for the person to turn it on. The answers model is pure and product-neutral, so it lives in the platform beside
the AI client (`WindmillKit/Sources/WindmillPlatform/AiServices.swift`): the three answers, which ask a use raises
(`AiServiceAnswers.ask(at:)`), the choices each ask offers, what Settings draws, and the device copy (`AiDeviceCopy`) with
where each answer came from: given here signed out, or mirrored from an account. Its operations (`answer`, `merge`,
`adopt`, `writes(owedTo:)`, `signIn`) claim the shared vectors in `packages/api-contract/ai-services/`. The moment an
account signs in, the copy keeps only the answers given signed out and those waiting for that account; every other
feature stands unasked until the account's read lands, so a failed or slow read never lets one account's answers decide
another's uses. A launch already signed in keeps the copy as it is. At the read, only the answers given signed out carry
into an account that has none, and an answer still waiting for another account is dropped and told (`ai_consent_dropped`).
`AiServicesModel` (`Sources/AiServices/AiServicesModel.swift`) keeps the copy under the `aiServices` preference, which no
account change clears. Signed in, one run makes the door's requests one at a time (`AiServicesDoor`, `AiServicesREST`):
the account's answers read at sign-in, at each foreground and whenever the door can be reached again, then each answer
still waiting for the account, written as it stands. A write the door cannot reach stays waiting in the copy, across
launches, and goes at the next read; a write the account refuses is passed over and not sent again in that launch. The
newest `answeredAt` wins. A board's model server and the unit tests compose `UnreachableAiServicesDoor`, and automated
launches start with all three on, as given signed out, but those `-ai-services-unasked` names
(`-ai-services-unasked coach,echoes`, `AiServicesFixture` in `Sources/ShellFixtures.swift`).
The ask is one sheet (`AiServicesAskSheet` in `Sources/AiServices/AiServicesAsk.swift`, raised by `.aiServicesAsk`). Each
ask stands over the one presenter its use came from, and goes when that presenter goes, so it comes back only at a use; a
followed roadmap link sends the roadmap's ask away unanswered with the room's other sheets (`RoadmapModel.Raised.aiAsk`).
Every use waits for a read of the account's answers in flight (`AiServicesModel.readInFlight`), since the account may have
answered on another device:
- gym Coach (`CoachConversation.ask(over:)`, the Coach tab or Coach over the workout) and roadmap Coach
  (`RoadmapCoach.send`, over its chat) ask at Send and at a photo's send while
  Coach is not on; the question stays in the field on Not now and goes with no second press after Turn on. `GymCoach.send`
  and `RoadmapCoach.send` refuse before the installation credential or any request, and again after the credential is
  taken; a turn asks `TurnRuntime.mayShare` before its upload and each round (coach-engine.md R-7), and
  `RoadmapCoach.readAllowance` reads nothing while Coach is not on;
- Talk asks once a press while Talk is not on has lifted: `TalkAccess` holds `notTurnedOn` after every other row of its
  check and before the microphone's prompt, and opens no press quick while Talk is not on;
- the journal asks, blocking, whenever it stands in front while Echoes is unasked (`JournalModel.echoesAsk`): a read of the
  account's answers in flight only delays the ask, the page takes no input and the ink notes wait until it is answered.
  Echoes found before stay and open while Echoes is off; the server finds no new ones.

You › AI services (`AiServicesView`) is a Toggle per feature over the privacy policy, signed in and signed out;
its row's value (`AiServiceAnswers.summary`) names the features that are on, or reads Off.

`AppModel` coordinates one account, runtime and active replica for the rooms. The engine subscribes
every product its registry lists for the iPhone: gym's, journal's and roadmap's scopes
(`AppSettings.engineConfig`). Gym and Journal run their actions on the runtime's `runner`, which removes at once; roadmap's
take `roadmapRunner`, which holds a removal for the engine's nine seconds. Writes made anonymously stay
local until adoption. Occupied accounts ask one question naming every room's work by kind
(`AdoptionQuestion`): workouts, routines, weigh-ins, movements, notes, journal pages, roadmaps and Coach's
conversations, each room's other records as its changes, and what the account already holds of each room. What it names of
gym's work, the roadmaps and the conversations is what was made signed out and still stands (`AppModel.signedOutWork(_:in:)`): gym's records made and deleted count as
changes where nothing it names stands. A workout is named as the workout it is, never also as the copy a sign-in saves of it.
With no roadmap standing, roadmap's work joins the account unasked, its conversations with it, as the journal's does with no
page written. One Add/Discard answers every room, persists against the exact counted work and
completes together. Changed work asks again about the room that changed. Sign-in from signed out, sign-out and account
deletion flush the rooms and then, past every check of the app's that could still refuse, the Roadmap room
(`AppModel.beforeAccountChange()`): its open note is saved and its band leaves. The sign-out question counts every room's
unconfirmed changes, each act once however many scopes it
wrote (`AppModel.signOutChanges`, so a roadmap made is one change), with the workouts trained signed out that the account has
not taken (the one device row they wait in is one piece of work, as engine.md §7.10 counts it) and each conversation with
gym's Coach holding a message not sent, whose file Discard deletes; it keeps dormant work only for its account. Deleting the
account counts those workouts too. A
finished sign-out also forgets which roadmap the room had open and each roadmap's view.

Routine-removal reviews commit their proposal snapshot beside the Apply command in the replica's
`rack:removalReceipts` device row, whose outcome Gym's `commandResultWrites` writes as the answer lands
(`AppRuntime.deviceHooks`); test stores which host these reviews install the same hooks.
Retries reuse the pending decision. Pending and settled receipts survive engine/store relaunch and
account switches. Routines exposes unseen settled receipts; an active, visible review acknowledges
its receipt after showing the outcome, while the current model keeps the successful review available.

The Gym UI contract is `Sources/Gym/GymModel.swift` plus `GymRoom.swift`. `GymRoom(gym:app:)` owns a
native TabView (Routines · The log · Coach), independent NavigationStacks and full-screen
`WorkoutScreen` while logging, finishing or showing its receipt. A gym that holds anything opens on Routines; an empty one
chooses its first tab before it draws one, so it opens on Coach's setup with no Routines on the way. A hidden workout
comes back from the tab bar's accessory on iOS 26 and from the Hidden row at the head of The log on iOS 18, both through `GymModel.openHiddenWorkout(from:)`. Each UI track owns its folder and root view:
`Routines/RoutinesTab.swift`, `Log/LogTab.swift`, `Coach/CoachTab.swift`, and
`Workout/WorkoutScreen.swift`; `Recovery/` holds the signed-out workouts the account has not taken — the log's
**On this phone** row and the list it opens, Inspect and Fix workout — with their model. Each root takes `gym: GymModel`; the room
supplies account/navigation callbacks and Coach handoffs. A model extension lives in the folder of the one track that
reads it; a rule several tracks read, such as what is unsent, is `GymModel.swift`'s own. What more than one track
draws lives once in `Components/`: the page chrome (page modifier, an editing sheet's commit from its bar, keyboard
bar, More menu), the transient band, the
two-line row, the set row and fact tiles, the load field and reps wheel and the Fix set editor, a typed name read through its own domain rule
(`NameField.swift`: a movement's through `exercise.name`, a routine's through `routine.name`), a movement's equipment
field read through GymDomain's `Equipment` (`MovementEquipment.swift`), the rename sheet with its model extension, the one count formatter, the one date formatter (`GymDate`) and the Instant–Date bridge.

The Roadmap room ([Roadmap on iOS](../../../docs/foundation/roadmap-ios.md), boards on the Roadmap file's iOS page) is in
every build, and `AppModel.roadmap` holds its model: none only for an `AppModel` made with no runtime, as unit tests make
it. `Sources/Roadmap/RoadmapModel.swift` observes the
engine's views of every record of the person's roadmaps (`RoadmapModel.Records`, one view a type in each roadmap's tree scope
and in their overlay of it, the marks, the pointers and the workspace's subtasks, links and notes) and reads them through
`RoadmapDomain`: the list from `RoadmapAccount.list()`, each roadmap as
`RoadmapTree(id:listed:tree:overlay:read:)`, and the open one as `RoadmapModel.OpenRoadmap` (`OpenRoadmap.swift`, with
the rows, the groups, a step's page and the tree scopes it is read over), which holds its `BoardRead`, every step's row
by the step's id (`OpenRoadmap.step(_:)`; `Row`: the step, its card, the kind that owns its hue, and whether
the room offers Complete, Reset and Delete on it) and the person's workspace of each step (`OpenRoadmap.workspaces`, read by
`StepWorkspace.read(_:)` from the open roadmap's overlay). That one row is what a Board group, the step's own page and a row of
another step's page show. `OpenRoadmap.page(of:)` composes a step's page from it (`OpenStep`: the row, the rows of the steps
the step requires and of the steps it opens, how many of those Reset would lock again, and the step's workspace). A roadmap's
place in the list follows every record of its overlay, so a workspace changed on another device moves it up as a mark
does, as the web's list reads it. The model opens the roadmap last
open, else the most recent, and makes no request. `open(_:from:)` makes another roadmap the open one and remembers it
(`RoadmapModel.lastOpen`), and the roadmap the room waits for is opened once the list holds it, landed at one point of
the read (`RoadmapModel.Arrival`): one the room made, a fork's copy, and the person's own roadmap a link named, on the
step's page. The model keeps the screens on the room's stack (`path`, each a `Visit`: All Roadmaps, the whole list of
Locked or of Done, a step's page with what opened it, a step's History, the list a roadmap
is attached from, or a roadmap gone into, after which the screens are that roadmap's room's), which empties once a step
whose page, History or attach list is open goes, deleted here or by another device, once no step leads into a
roadmap gone into (`Visit.stands(in:)`), or once the last
roadmap goes; a page that holds words of a step deleted elsewhere stays with them. It also holds what is being written of
a step (`StepEditor`): one editor for each step whose page stands on the stack (`editors`, seated as `path` changes), New
Step's (`creating`) and the one a step's Details stand open on (`stepDetails`, the page's own where its page is under
them). And it holds Roadmap Details (`details`, a
`DetailsSheet`), which closes once its roadmap is not the open one, unless its guide holds words not saved; and
the view the bar's button chose of each roadmap (`lens`, set by `show(_:)` and kept on the phone under
`RoadmapModel.lastLens`, the Board until it is
switched, as the web's `ViewPrefs` keeps it), the step selected on the Graph (`selected`, set by `select(_:)`, which goes
once its step does or another roadmap opens), and the open roadmap's Graph (`graph`, a `RoadmapGraph`), which it has
follow the roadmap as the phone's copy reads it while the Graph is the view. `pick(_:)` selects a step chosen from the
Graph's *Next*, while it stands, and has the Graph bring it into view, and `fit()` has the Graph show the whole roadmap.
`openInGraph(_:from:)`, from a Board row's long-press menu or a step page's … menu, shows the Graph with the
step selected and has the Graph bring it into view once its picture is laid out. Beside the model, and held by it, stand
what the Board shows of the open roadmap (`reading`, a `BoardReading`: the order of Up next and Locked, which lasts the
visit, and Find's words and kinds, which last as long as Find; the model tells it each read of the open roadmap and the
view it shows, so Find ends once the Graph is shown or another roadmap opens, telling words not yet told as it closes, and
stays up while a step's page is pushed from the Board and popped), how the Board settles after a step is completed
(`BoardSettling`: it holds the Board as it was drawn, one `BoardReading.Shown` that every part of the Board reads, for two
seconds, in which the ring takes the mark back, or for as long as VoiceOver stands on the row and two seconds more; then
the steps it unlocked are washed; a mark taken back holds it until the phone's copy no longer reads the step Done), the
steps chosen while the Board selects several (`selection`, a `BoardSelection`, which
`startSelecting(_:from:)` makes and `endSelecting(via:)` lets go, and which goes once another roadmap opens), and what the
Board measures of itself (`boardFrames`, a `BoardFrames`). The model also holds the Kinds sheet New Step or a step's
Details raise (`kinds`, a `KindsSheet`: where it was raised and the roadmap it was raised over). The open roadmap reads its
legend once (`OpenRoadmap.legend`, a `RoadmapLegend`), which the Kind row's menu, Kinds, Find's kinds
and Recolor all show.

The model's write door is `write(_:as:)`: one act of `RoadmapDomain` run on `AppRuntime.roadmapRunner`, several as one
gesture (`ActionRunner.runComposed`), each reading what the ones before it wrote, or a draft's one save
(`ActionRunner.save`, whose receipt the door answers as an act's). It answers what the write came to
(`RoadmapModel.Written`: committed with its receipt, unchanged, the domain's refusal, or failed), and tells it in one place
whoever asked (`told(as:_:)`): a refusal as an event, and at the foot where it is a limit, and a failed commit as a
report. The room takes no act back, so the door has the engine let go of each act as it lands (`forget(_:)`).
An act runs under the engine's binding the root's room last read the phone's copy under (`seat`, from `Sync.binding`, kept
where the read lands), so a write a sign-in or a sign-out overtook before the room read again writes nothing
(`ReplicaChanged`): the door answers `overtaken`, which is no report, and the room shows nothing of it. Coach's Apply runs
under the binding its review was read under.
`complete(_:by:)` and `reset(_:)` run `MarkStep`; a delete is asked first
(`askDelete(_:by:)`, the question the model holds with what goes and where it was asked) and, answered *Delete Step*,
`delete(_:by:)` runs `DeleteStep`, which is final, lets what was being written of the step go and leaves the room on the
Board. New
Roadmap's draft
(`newRoadmap`, a `NewRoadmapDraft`) runs `CreateRoadmap`, then, for a plan, `MarkStep.complete` of the steps it brings done
as one act, and Roadmap Details' name runs `WriteRoadmap` (`DetailsSheet.commitName()`). Paste Steps' sheet
(`pasting`, a `PastedSteps`) runs the plan's `ImportSteps`, with the marks it brings done, and a `CreateKind` for each kind
it adds as one act. A roadmap's delete is asked first too (`askDelete(_:from:)`, with what else goes) and, answered
*Delete Roadmap*, `delete(_:from:)` runs `DeleteRoadmap`:
the room then opens the most recent other roadmap, or holds none. `newStep(from:named:)` reads first how many steps the
roadmap holds against the registry's cap, through the kit's `Capacity`, and at the cap refuses where the gesture is
made, in a popover over the control, which stays in sight (`RoadmapModel.Refusing`, `RefusedHere`), and nothing opens.
*Delete N Steps* over every starting step refuses the same way, its words standing on the Board over the bar. What the foot
tells in place of what stands there is the room's one band
(`RoadmapModel.Band`), which a newer one replaces and which stands six seconds: a change of the person's that met one made
elsewhere, a write refused at a limit no control of the screen can say on itself, and a paste that read nothing. Any other
refusal shows nothing. Facts the model reads or settles itself, as the web's room does. From the
domain's `EffectsRead` (`OpenRoadmap.effects(of:)`, which the web's room reads through `readEffects`), what a delete, a
Reset, a paste or a new link would do: the one starting step a roadmap keeps, which offers no Delete; that steps holding every step the
roadmap starts from cannot be deleted; the steps outside them that follow one of them, which a step's page lists under
*Opens*; and what Reset would return to Locked (`OpenStep.Offers.resetRelocks`), the steps a Done
step opened that stand Up next; where a paste lands (`under`); the steps a Done mark set aside while its step opens a
roadmap holds Locked, which the step's page counts (`OpenRoadmap.setAside(of:)`); and the steps a new link
of a step would close a loop with (`StepDraftFields.blocked`), which Requires and Opens keep behind their last line. From the domain's read of
every roadmap, once the phone has read each of the person's: the steps of their other roadmaps, standing or hidden, whose
pointer opens a roadmap or one under it (`openers(of:)`, the domain's `openers(of:)`), which the server deletes with a
roadmap and which show Not found once a step's subtree goes. And of a name: it is
written without the blanks around it (`name(typed:)`, the web's `NewTreeBirth.plant` and `ReplicaSession.renameTree`), and a
blank roadmap starts with one step, named as the roadmap, in the first kind's colour: the empty plan, named
(`NewRoadmapDraft.planting`, the web's `NewTreeBirth.plant`). Of a roadmap's kinds (`RoadmapLegend`), from the
domain's `LegendRead`, which the web's `model/Legend.js` reads too: its legend is each kind that owns its hue in the
roadmap's order, then each hue steps wear that no kind claims, called by the hue, each with how many steps wear it
(`steps`); the six kinds a step may wear, the named ones first (`choices`); the kinds Find lists, the
ones steps wear, none where steps wear one hue alone (`filters`); the hue Add Kind takes, the first no entry has
(`free`); and only a kind no step wears may be removed (`removable`, which `onRemoveKind` reads). A step an act made is
brought into view and washed once the phone's copy holds it, Find letting go of what alone hides it, and ending once it
looks for nothing (`BoardReading.bring(_:intoView:)`); under a chat it waits until the chat closes.

`Coach/` is Roadmap Coach in the room (roadmap-ios.md §8), which every build carries, signed in and signed out, made with
the room (`AppModel`) and bound to the engine's change of seat (`RoadmapBinding`). A chat and a turn belong to no screen:
`CoachChat.swift` holds the seat's chats, one for each thing asked about (`About`: a roadmap, one step of it, or every
roadmap), each with the conversation open in it and its draft; which of them a door opens, to be typed in or to be read;
and how a turn ended out of sight (`Ended`), which a foot says until the chat is opened and a relaunch forgets.
`RoadmapCoach` is the room's Coach: a turn sent, stopped,
recovered by its mark and a turn nobody ends ended stale, holding a question in the field while a turn is read back or the
seat changes, each direct write told by its receipt in the conversation, the conversation, History and
its delete, which asks once, read from the phone's copy, a photo in a draft, and each proposal: its card and review read
from the domain's
`ProposalReview`, read once a revision, the review a large sheet over the chat, the opening marking a proposal that no
longer folds out of date and keeping
why a roadmap still arriving or a roadmap gone stop it, and run again where the copy changes under it, Apply as one act
and then settled, Reject, a row found applying settled and stray photo
rows swept as Coach starts, and the chats closed and forgotten as the seat changes; `RoadmapTurnHost` is the Coach
engine's tool host over the room's runner and `RoadmapToolHost`, writing the turn's records as roadmap's acts under the
turn's lease, the text at most once a second, a proposal through the tool host's propose route, and at the end the facts of
its calls and receipts; `CoachProfile` reads the words the bundle carries
from `packages/api-contract/roadmap/coach/` and the catalog; `CoachWords` words a receipt and a proposal, as `receipts.json` and `changes.json` hold them; `CoachComposer`
is the composer in the shared `CoachCapsule`, its suggestions, its attach menu and the photo in its draft, Stop, and the
notice above it; `RoadmapCoachPage` is a chat's page on the room's stack (`Visit.coach`), drawn by the shared
`CoachTranscript`, with History and What Coach Read pushed over it, a receipt that opens its step, and
an answer that ended with nothing to show saying how it ended, a turn an earlier version left in its New Step form among them; `ChatZoom`
grows it out of the foot's *Ask Coach* and back into it, a crossfade with Reduce Motion; `CoachReview` is the card
and the review sheet, whose close says *Close* before iOS 26, whose Graph seats the review's union on the room's `RoadmapGraph` and draws its marks
(`GraphMarks`), and whose Apply stands over Reject at the accessibility sizes, as the card's Review over Reject (12.4);
`Sources/Coach/CoachPhoto.swift` prepares a photo for either room;
`Sources/Coach/Transcript/` is the chat both rooms draw, ported in look and timing from opencode's iPhone app (MIT, its notice
in `Resources/Licenses/opencode-MIT.txt`): `AnswerMarkdown` reads an answer into blocks, `StreamedAnswer` holds which
characters came when and when each has settled, `ArrivingText` fades them in, `RowStack` owns every row's height and eases its
growth, `ReaderPlace`, `HeldRoom`, `JumpGlide` and `SendFlight` are the motion, and `TranscriptReader` keeps what the reader opened.
A room gives `CoachTranscript`, the list, a `TranscriptContent`: its rows, which conversation they are, and which question just left.
`TranscriptLines` stands between the two and turns the rows into lines, one a cell: a question, a card and a footer are a line each,
and an answer is a line a block, the first by the answer's own id. It says which lines a change drew, so new words redraw only the
block they reach, however long the answer, and a row takes its height once it is seen or its end comes near; `Sources/Coach/CoachCapsule.swift` is the composer's glass capsule; and
`PlayedAiService`, Debug alone, is the AI service a launch plays with `-coach-play` (and `-coach-allowance spent` or
`capacity`), which the flows (`RoadmapCoachFlowTests`, `RoadmapProposalFlowTests`) and captures (`RoadmapCoachCaptures`)
run their turns on, with `-coach-photo` handing Choose File a photo and `-coach-refuse arriving` or
`gone`
refusing every Apply; a model-server launch that plays no service asks a closed origin, so no fixture or unit test reaches
the AI service. A board launched with `-coach-play` runs the
phone's clock, and the model server's with it, on from the board's moment (`RunningBoardClock`), so turns asked one after
another are said in that order; `-board roadmap-signed-out` is a phone never signed in that holds *Learn to sail* with
three steps done, and `-board roadmap-coach-history` an account whose other phone had five conversations, today, yesterday
and days before, about *Learn to sail*, its *Read the wind*, every roadmap, *Spanish B1* and *Become a day skipper*, the
last two answered by a proposal the person rejected and one out of date;
`-board roadmap-coach-proposal` an account whose other phone asked about *Learn to sail* and got the boards' proposal of
three changes, and `-changed` and `-deleted` beside it the same, once the launched phone holds the proposal with that phone
rewriting *Rig the boat*'s description, or with the launched phone deleting the step while the server answers none of what
it sends, and `-offline` the same, the launched phone losing its connection once it has asked a question of its own.
`RoadmapIntegrationFlowTests`, `RoadmapSyncIntegrationFlowTests` and `RoadmapCoachIntegrationFlowTests` drive the room
end to end against `tools/roadmap-e2e/drive_stack.py`, as the verify skill's *Roadmap, and the three rooms together*
says: its variables, the run and the evidence each case leaves.

`RoadmapRoom.swift` is the room's one `NavigationStack` over the model's `path`: the room menu in the bar, and the open
roadmap in the view the room shows of it (`RoadmapViews`, which a roadmap gone into and a reader's cover draw too), its
name and progress over its title menu, one button at the bar's end for the other view, whose symbol is that view, and the
foot (`Components/RoomFoot.swift`). The foot is one row of glass: *Ask Coach*, or a reader's *Fork Roadmap*, as a capsule
that says what Coach is doing while a turn runs and *Answer ready* once one ended out of sight; one circle the view asks for, Find on a Board of more than thirty steps,
*Next* on the Graph while no Up next step is in view, *Fit* while part of the roadmap is out of it; and + at the end. A
band, or the step selected on the Graph, takes the capsule's place, and Coach, or Fork, is then the one circle beside it.
The foot leaves while Find is up and while several steps are selected. The bar's button and the foot's circles keep the
size the system's bar items keep at every text size, and
a long press at the accessibility sizes shows each in the Large Content Viewer by its own title and symbol
(`heldAtBarSize`, 12.1). The foot's + and *Next* keep their long-press menus at every text size and show no viewer, as the
owner ruled of + on 2026-11-30: with the viewer, a long press at the accessibility sizes showed the viewer, and lifting
the finger opened New Step, so *Paste Steps* could not be reached. What the foot tells is announced once, and an act shown
where it stands is felt once (`RoadmapModel.felt`), whichever screen stands over it. The foot's + is a button whose tap is
New Step and whose context menu, on a long press, offers *New Step* and *Paste Steps* (02.16). Before the phone's copy is
first read the room is its bar alone, and a large spinner shows once the read has run half a second
(`RoadmapRoom.FirstRead`, 01.5b), which is told, and how the wait ended: read, failed, or the room put away first; a read that fails says *Couldn’t load this roadmap* and *The copy on this iPhone
couldn’t be read.* with *Try Again*, which asks the engine for every view anew (01.5c). A roadmap made on this phone, which
its `made:<tree>` row says, reads as read while a pull lands its tree scope before its overlay (the domain's
`RoadmapTree`), so it stays shown with every screen on the stack over it; any other waits until each of its scopes has
been read whole. A subtree the server joins to the one another device planted under the same step first loses that row,
and its landing note follows to the joined subtree, joining a note already there (`RoadmapEntry.renameDeviceKey` and
`mergeDeviceRow`, roadmap's write map hooks, composed with every product's in `AppRuntime.deviceHooks`). The title's progress is joined by
*Offline* while the engine's status says the phone has no connection (10.1). The title's menu (`RoadmapTitle`,
`.toolbarTitleMenu`) holds at most seven items (F.18): the two roadmaps opened last before this one, by name, and *All
Roadmaps…*; *Find a Step* and *Select Steps*; *Share*, which is `Sharing/`'s; and *Roadmap Details*. While a change is set
aside *N Set Aside* takes the second roadmap's row (10.5a). A roadmap gone into lists no other roadmap, and a reader has
*Find a Step* and *Share* alone. While several steps are
selected the title counts them, with no progress and no menu. Before iOS 26 the name and the progress stand in the bar's
principal slot (`roomTitle`) with the same menu attached.

`Details/` is Roadmap Details (F.20), a large sheet with its own stack the title menu raises. `Details/DetailsSheet.swift`
is its model: the name in its field, written as the field is left, an emptied one taking the old name back; and the pages
pushed inside the sheet, *Guide* (*Guides* while guides from above apply, its spoken label counting them), *Kinds* and
*Activity*. `Details/RoadmapDetails.swift` is the form over it, which also holds *Order*, how Up next and Locked are
listed, *Paste Steps*, which opens its sheet once this one is down, *Export*, and *Delete Roadmap*, which asks on its row,
naming the steps of other roadmaps that open this one. A roadmap gone into has no name and no delete there.

`Roadmaps/RoadmapsList.swift` is All Roadmaps, pushed on the stack: the person's folders by name, then the roadmaps in none
in the domain's order, the open one checked; with no folder it is every roadmap. That order is by when a server last received each, or, for a roadmap no server has received, by the newest
stamp the phone holds of it, the most recent first, so on a phone never signed in the roadmap made last comes first. A row
opens its roadmap on its Board and slides left for *Move* and *Delete*, which asks on the row, never
commits by a full swipe, and leaves the list on screen; past eight roadmaps in all the bar's drawer finds them
by name through every folder (`RoadmapListing`); and + makes a roadmap or a folder. All Roadmaps lists the person's own roadmaps and nothing more: the iPhone carries no
public gallery ([Roadmap on iOS](../../../docs/foundation/roadmap-ios.md) R-16). `Roadmaps/NewRoadmap.swift` is the
sheet All Roadmaps and *No roadmaps yet* open, over its draft (`Roadmaps/NewRoadmapDraft.swift`): a
name, held to the length the domain takes, *Cancel* and *Create*, and *Start from* (01.6) with *A Copied Plan*, the
system's `PasteButton`, and *A File*, the system's `.fileImporter` for Markdown, by the identifier the Info.plist imports
(`net.daringfireball.markdown`), and plain text. A file is read off the main actor as the web reads one, its bytes as
UTF-8 with a leading byte order mark dropped, up to 2,000,000 bytes; one that cannot be opened is named in *Start
from*'s footer (01.8c), reports, and reads nothing, as does an importer that hands back none, and one past the bound is
named there as too large to read. A plan from either is read by `RoadmapPlan` over the genesis kinds, off the main
actor, and read back before anything is written
(01.8): its counts (`Components/PlanReadBack.swift`, `PlanCounts`) and its first six steps in the states they will land
in (`PlannedStepRow`, the domain's `Planting.landing`), with *Clear*, which returns to *Start from*. An empty name field
takes the plan's name, which plants the plan under its own as the web does, a file's title with its padding; a name
typed names the roadmap and the step that stands for the plan's name, and Create plants
it and opens it; a name alone plants a blank roadmap with its one
starting step and opens it. A simulator launch that names `-roadmap-file` hands *A File* the boards' plan, or a file that
cannot be read, in place of the system's importer (`RoadmapFixture.chosenFile()`, which the app hands the room's model as
`handedFile`). All of it works on the phone's copy,
signed in or out.

`Folders/` is the person's folders (Roadmap · iOS FI.1 to FI.11). `Folders/RoomFolders.swift` is their model, which the
root's room keeps: the alert that names one, the Move sheet, a folder's guide, and each act, written through the room's door.
A name another folder holds brings the alert back with the words typed and why, and two folders that two devices made under
one name settle into the elder, silently, once the phone has read the whole list. `Folders/FolderPage.swift` is a folder's
page, pushed as `Visit.folder`, with the row that opens it, its menu and the alert; + there makes a roadmap in the folder.
`Folders/MoveRoadmap.swift` is the sheet a row's *Move* raises, where *New Folder…* makes a folder with the roadmap in it.
*Delete Folder* asks once (`DeleteFolderQuestion`): *Delete Folder Only* leaves its roadmaps in none, and the other answer
takes the ones the question counted, a roadmap that arrived since staying in none; one with no roadmap and no guide goes at
once. What the room holds of a folder, its page, the name typed, its guide's words, New Roadmap and the question, goes on
with the elder where another device merged the two (`RoomFolders.follow()`). Where the folder is gone the rename ends and
the band says why, and a guide holding words says it in its footer with *Copy* in *Save*'s place. A room with folders and no
roadmap keeps *All Roadmaps* under *New Roadmap*. A folder's guide is the roadmap's guide page in a sheet of its own,
and stands first among the guides from above in each roadmap of the folder. Roadmap Details files a top-level roadmap from
its *Folder* row, which shows once the person has a folder.

`Board/RoadmapBoard.swift` is the Board's list (F.1): Up next whole on one card; Locked's five nearest with *Show All*,
and after them a step just made that is none of the five; and Done as one line that opens its list, or its rows once every
step is done. A whole group is a list of its own pushed on the stack (`GroupList`). `Board/BoardRow.swift` is a row of two
lines, two controls: the state's symbol, which on an Up next step is a ring that completes it, and the link to its page,
the name over what finishing the step unlocks, or how far the roadmap it opens is. A Locked row is quiet, with *N to go*
at its end, and a Done row says the day it was completed. A completed row stays where it is for two seconds with its ring
filled, and a second tap takes the mark back (F.5, F.6). An Up next row that opens no roadmap slides right for *Complete*,
and a row that opens one it can go into for *Open*; every Up next and Locked row but the kept one slides left for
*Delete*, which asks once on the row with what goes, and a Done row for *Reset*; a long press lists *Complete*, *Add Next
Step*, *Ask Coach*, *Edit*, which raises the step's Details, *Open in Graph*, *Select* and *Delete Step*, and on a Done row
*Reset* alone. A full swipe commits neither. Find, from the title menu and from the foot, gives the list the system's
search while it is up, its field at the foot above the keyboard with the bar kept, and shows the Board where the Graph
stood: before anything is typed it lists the kinds steps wear, and a kind picked joins the field as a token; the steps
whose name or description holds the words, in the kinds picked, stay in their groups, each listed whole under its count, a
description's match on the row's second line; and a Board left with nothing says *No steps match “…”* with *New Step “…”*,
which opens New Step named so. The subtitle
counts the whole roadmap whatever the Board shows. Select and Select Steps put the list in the system's edit mode
(`BoardSelectionBar`), its groups listed whole: *Select All* or *Deselect All* and the checkmark in the bar, and the
bottom toolbar's *Recolor*, a menu of the six kinds, and *Delete N Steps*, which asks once on itself with what goes, or,
where the steps chosen hold every starting step, as it is tapped or as a sync has left it by the answer, says so in a
popover over itself. Recolor and the delete are one gesture
each; either ends the selection, and a step the Board stops showing is chosen no longer. `Board/BoardSettling.swift` is
how the Board settles after a completion or an arrival, and `Board/BoardReading.swift` and `Board/BoardSelection.swift`
are the Board's query and its selection, each the domain's read and acts. `Deleting/` holds the delete questions, each
naming what goes and saying *You can’t undo this.*, and the deletes they answer. `Board/BoardFrames.swift` measures the
time from the switch to the
Board's first frame and the frames each scroll is given, on a launch that names a file for them, and reports nothing.
`Board/PasteSteps.swift` is Paste Steps, from the foot's + held and from Roadmap Details (02.16 to 02.18): the room asks
the clipboard whether it holds text, which raises no prompt, and says *No text to paste* at the foot where it holds none
(02.16b); reads the text,
which the system may ask the person to allow, and says *Paste not allowed* with *Settings*, which opens Windmill's page
in Settings, where they did not (02.16c); and otherwise reads it into the open roadmap by `RoadmapPlan` over the
roadmap's legend, the domain's legend shown (`LegendRead.shown`), grafted under its starting step, the first in authored
order of the steps that follow nothing (the domain's `EffectsRead.under`), the grammar run off the main actor. A text that lands no step says *No text to
paste* too. The read-back is a medium sheet of its counts and each step in the state it will land in,
read over the roadmap's own graph as *Add* would leave it (`Graft.landing(over:)`, the domain's `EffectsRead.pasted`); *Add* writes the steps with the marks the text brings done and the kinds it adds as one act, and
the steps are washed in their groups; an *Add* the domain
refuses leaves the sheet open, *Add* off, and says why under its counts in the room's words (`pasteWords`); *Cancel*
writes nothing. The room reads the clipboard through a `Clipboard`, which Set Aside's *Copy* writes to, the system's in
the app and a test's own in a test; the system's text is read off the main actor, which the system's question would
otherwise hold until it is answered.

`Step/RoadmapStepPage.swift` is a step's page (S.1 to S.8), pushed on the room's stack: one list under the step's name,
which the bar takes once it has scrolled away. Under the name stands one line (`StepLine`): the state's symbol, the kind's
name (the hue's where no kind names it) and what the step waits for, what finishing it unlocks or what it opened. The line
unfolds in place into *Requires* and *Opens*, each row opening its step, and opens folded on every visit; it has no
chevron where the page has nothing more to show. A Locked step keeps the steps it waits for in view, three of them and
*2 more*. Then the description, eight lines of a long one and *More*; the links the step shares, each opened where its
address is `http`, `https` or `mailto`; and the roadmap the step opens (`OpenedRow`), its name and count over a bar, which
is no door. The person's own card is `Step/StepCard.swift`. The foot (`StepFoot`) has *Complete*, or *Open Roadmap*,
*Open Subtree* or *Choose Roadmap*, with Coach in the circle beside it, and *Ask Coach* alone where there is nothing to
complete; for the moment the Board keeps a completed row, *Reset* stands in Complete's place. The … menu (`StepMenu`)
holds *Reset* on a Done step with how many steps it returns to Locked, *Add Next Step*, *Edit Details*, *Open in Graph*,
*History*, *Copy Link* where other people can see the roadmap, and *Delete Step*, which asks on the … button and,
answered, returns to the Board; the roadmap's one starting step has no *Delete Step*. The menu takes one value of what
it offers (`OpenStep.Offers`) and reads nothing of the phone's copy: every reading of it draws the page anew, and a menu
drawn anew under a finger lets the press go. Its acts name the step by its id and take it as it is by then. At the
accessibility sizes the foot's act has a row of its own with the Coach circle under it (12.2). A reader's page is the
same without the card, the fields and the menu.

`Nested/` is a step that opens a roadmap ([Roadmap on iOS](../../../docs/foundation/roadmap-ios.md) §6, boards 04.6,
07.1 to 07.12b and 14.1 to 14.13). `OpenedRoadmap.swift` is what a row holds of the roadmap its step opens (`RoadmapModel.Opened`, from the
domain's `OpeningRead`): the roadmap, whether the step owns it as its subtree, the one of the web's faces it comes to
(open, complete, empty, loop, missing, unread; a pointer at a roadmap the phone holds no copy of, or one that is not the
person's, reads as missing), its name and count, the roadmap a subtree a pointer opens stands in, which the pill names
where another of the person's roadmaps carries its name, and the words the Board's pill, the Graph's line, the page's
row (`OpenedRow`), what stands in its way under it (`notes(on:in:detaches:)`) and its foot say of it. A step that opens a roadmap is complete as the roadmap is, so it
takes no *Complete* or *Reset*, nor does one whose roadmap is gone, as the domain writes no mark on either (the domain's
`EffectsRead.marks`); a Done mark made by hand is set aside while it opens one that is not complete, which
its page says with the steps that lock again (`OpenRoadmap.setAside(of:)`, the domain's `EffectsRead.setAside`). `RoomStack.swift` is the room's one stack: going in (`goIn(_:by:)`) pushes a `Visit.roadmap`
through the step gone in by on the room's path, which Back returns to, told as a subtree gone into where that step owns
it, and the room makes the roadmap a room of its own (`inside`, in the role `.inside`, one deeper than the
room it was gone into from, `outside`), which reads the phone's copy as that room last read it and holds its own Board,
Graph, step pages and sheets. A roadmap a room on the stack already shows is gone into no deeper (`goesIn(to:)`), so a
loop is gone round once. The root's stack is every room's path in turn (`stack`, each visit a `Stacked` by its depth),
and a screen keeps the room it last found while it slides away (`RoadmapScreen`). A room whose visit leaves the stack
goes, however many Back passes at once: each from the deepest first, what was being written on its pages kept and its Back
told (`cameBack(from:)`), and the app leaving the front or the account changing keeps what is being written in every room on
the stack (`flush()`). The band is
the stack's one, kept by the root's room, so going in or back leaves it standing, and the sheets stand on the
stack, raised by the room on top (`deepest`). `NestedScreens.swift` is the pill (`OpeningPill`) and a roadmap gone into (`RoadmapInside`), the room's own bar, title menu and foot with Back in the
room menu's place; one the phone has yet to read waits with a spinner, or with no connection says *Needs a
connection*. `AttachRoadmap.swift` is the list a roadmap is attached from, pushed by the Roadmap row of a step's Details and
of New Step, and as `Visit.attach` by *Choose Roadmap* at the foot of a page whose roadmap cannot be found: the person's roadmaps as the domain's `openable(from:)` lists them, each holding the
roadmaps under it in a disclosure (`AttachRoadmap.Choices`), found by name at every depth under the roadmaps above it,
each a step here would close a loop with dimmed and saying why, its disclosure still open, the one it opens checked under
*None* and shown, the roadmaps above it disclosed; a choice runs `PointStep` at once (`attach(_:to:)`,
`detach(_:)`), a refused one saying why under the list, and in New Step sets the draft, which Create writes. A pasted
link
to one of the person's roadmaps, a subtree included, chooses it, and one a step here would close a loop with chooses
nothing, discloses its row and says why under the paste in its row's words; to someone else's, `PastedRoadmap` follows its tree scope through the engine while the list
stands and names it above theirs with *Fork Roadmap*, which needs a connection, a line over it says so otherwise, and a
session, signed out *Sign In to Fork* raising the shell's sign-in; to none they can read, the list says so under the
pasted row, while a copy on this phone that cannot be read waits for the engine's retry, as one still loading does. A
reader's cover counts the subtree as the owner's progress tells it.

`Activity/RoadmapActivity.swift` is a roadmap's Activity and a step's History (boards 01.13, 01.13b, 01.15 and 03.12),
Activity a page of Roadmap Details, History pushed on the room's stack from a step's page. Both show the
domain's `ActivityRead` of the open roadmap as the phone's copy reads it: each step's creation and completion the copy
holds a time for, newest first, each at the time the person did it, the device's, and the server's receipt only where
the copy holds none ([the shared cases](../../../packages/api-contract/roadmap/domain/activity.json)), so
they make no request, read the same signed out and with no connection, and show a change made elsewhere once the copy
holds it; the model reads it once for each read of the copy (`RoadmapModel.activity(of:)`). `ActivityDays` lays the rows
out under Today, Yesterday and Earlier, by the engine's clock in the phone's zone (`RoadmapModel.moment`, which a midnight
passing lays out again), Today's and Yesterday's at their clock time and Earlier's at their date, the year only for
another year; on Activity more than three steps added within a minute of the first of them fold into one
`DisclosureGroup` row, *12 steps*, which a tap opens in place, told with its steps as a bucket, and which stays open as a
step lands within that minute. An Activity row is the step's symbol, a plus for a
creation and a check for a completion, in its kind's colour, its name and its time, and opens the step's page, which its
event tells with door activity; VoiceOver reads *Completed Rig the boat, 9:12*, and the fold *Added 12 steps, 8:02*. A
roadmap with no step says *No activity yet*. History is the same read narrowed to the step, *Completed* and *Added* with
their times under the step's name, and opens nothing. Opening either is told with what its read came to.

`Landing/` is what the room says of a change that met one made elsewhere and the one list of what could not land
([Roadmap on the sync engine](../../../docs/foundation/roadmap-on-the-engine.md) §6, boards 10.2 to 10.5c). The model
reads sync beside its records through `RoadmapModel.Sync`: the engine's status for *Offline*, roadmap's `NoticesView`,
which the person's own room holds so it stays live and observed, a notice's dismissal, and the engine's binding its writes
are planned under, read beside the account the engine's status shows, so the room reads again once a sign-in or a sign-out
has reached its views, even where nothing they hold moved; a reader's cover and a test that tells nothing of them read
`Sync.none`. A draft's save, letting an act go and Coach's writes other than Apply run under no binding: before an account
changes (`AppModel.beforeAccountChange`) what is being written of a step is kept and the band leaves, and Coach
holds while the seat changes. The root's room keeps all of it in one `RoadmapModel.Landed` (`Landed.swift`),
which an account change empties. Each room reads the domain's `LandingRead` of the roadmap it shows, after every read,
into lines (`Landed.Line`): a step the person made or linked that now follows something else through a step deleted
elsewhere before their change landed, and a step their change brought back, the second once the server's revival has
brought its name, since a step the phone knew only by its spent id holds no more than the change wrote until then. A
line no board words, of a step that follows nothing past the deleted one or one whose removed step's name the note never
kept, stays in the note untold. One place offers the band the next line waiting of the roadmap on top of the stack
(`offerLanding`), whenever the band frees, a line is heard, the room comes before the person (`faces`: on screen, in the
foreground, under no sheet of the shell's) or the stack changes, and a landing band of a roadmap no longer on top leaves.
The line is told only once its band is drawn (`seen`, from the band's own view): a foot draws the band only where it can
be seen (`drawsBand`), not while it is away and, on the room's own screens, not under a sheet or a cover the room raised
(`raisesSheet`). A tap on it pushes the step's page, which says the step's lines under its own line while its
roadmap stands on the stack, and tells one the band has not yet. A line told is let go from the phone's note by the
domain's `ClearLanding`, so a later launch is quiet, and the note of a roadmap that leaves the
person's list goes whole. `SetAside.swift` is the one list: roadmap's notices read through the domain's `CannotLand`, each
change with words of the person's under the roadmap its notice's scope names and its reason, named by what it wrote or
by the name the room last read since the account last changed (`Landed.remembered`), the phone keeping nothing of a
roadmap deleted elsewhere; a note goes by its step's name. Its sheet, from the title menu, groups the changes
by roadmap with the reason as the footer; what was being written of a step whose step or roadmap went elsewhere stands
among them (`StepDrafts.lost`), unless its page is open and shows it; a row's … menu and its trailing swipe offer *Copy*, every word the person
wrote, and *Discard*, which asks nothing and dismisses the notice; *Discard All* asks once on its row; the sheet closes
once the list holds nothing. Each change that cannot land is told once on this phone, by the ids of the notices it has
told that the engine still holds (`RoadmapModel.toldNotices`), which signing out and deleting the account clear.

`Step/StepEditor.swift` is what a person writes of one step: the words edited where they stand, what its Details set, and
everything New Step holds before *Create*. It stands over the domain's `StepDraft`, which knows its step, what the step
held as last read and what the person has made of it, and which decides what each act of theirs writes and leaves
(`StepDraft.taking`), what follows the step when it changes elsewhere and when letting go asks first. The editor carries
the act out through the room's door (`take(_:)`), one write after another:

- **The device keeps the draft** (`KeepStepDraft`, the row `stepDrafts:<roadmap>`, never sent) a second after the last
  key, when the app leaves the front or the account changes, and when the page or the sheet goes. A roadmap holds one
  draft of each step and one of a new step at most. The page, or New Step, opens again on what was kept. A draft goes with
  the check, with the cross, with its step or its roadmap deleted on this phone, whose question names it, and with
  *Discard* at a sign-out.
- **The keyboard goes before an act reads the words** (`Keyboard.resign()`): it may correct the last word as it goes, and
  a field gives its owner each key at once, so the check, *Create*, the cross and Back meet the words as they are seen. An
  editor the room no longer holds keeps nothing.
- **The check writes everything typed**: a note by the kit's own `Draft<StepNote>`, which merges it, then the rest as one
  gesture, which lets the kept draft go. On a step deleted elsewhere the rest goes first, which brings the step back, and
  the note after it. Return on a new subtask or link writes that line alone, and a pick in Details its
  own part, whatever else is still being typed. A link typed in Details and left waits on the page for the check. Refused or
  failed, the words stay and the line at the foot says so (`UnsavedLine`), or that the choice was not made, and VoiceOver
  hears it.
- **The cross lets the draft go** and asks *Discard Changes?* once where a description or a note goes with it, as Back does.
  A note left empty asks *Delete this note?*, over the check that asked or the note whose own *Delete* it is. A step may
  have two pages on the stack, which share its editor; the one shown asks.
- **A step changed elsewhere** is followed where the person typed nothing (`follow()`). A step deleted elsewhere leaves
  the page standing with the words and says so, to VoiceOver too; the check alone writes, and brings the step back with
  them, and the cross lets both go. Words whose page is not open go to Set Aside.

`Step/OpenEditors.swift` is where the room keeps its editors: one of each step whose page stands on the stack, New Step's
and Details', and the drafts the device holds under them.

`Step/StepWords.swift` is those words on the screen: a field held to the domain's limit (`HeldField`), the line at the end
of a list (`LineField`), the note's field, the bar over the keyboard (`EditBar`), its symbols that make a line a link or
the note, the question before words go (`DiscardQuestion`) and a long text's fold.
`Step/StepCard.swift` is the person's card: the note, their links, their subtasks, each a square a tap checks, which
VoiceOver hears as a switch, and *New Subtask* last, a dashed square where a tap starts a line. A row slides left for
*Delete* and a long press has *Rename* and *Delete*; a line goes at once, the note asks once. A web address pasted whole on
a new line makes it a link's. *Only you* stands under the card while other people can see the roadmap.
`Step/StepWorkspace.swift` is that card as the page reads it. `StepWorkspace.read(_:)`
composes every step's workspace from one overlay's records, as the web's room does (`HeldRoadmap.workspace`): the
subtasks and the links in the order of their overlay's lists, a link only where its address is one a page opens, and
the note the overlay draws. A tap that checks a subtask and a swipe that deletes a line are each one act of the domain
under the write name `workspace`. Every record of the workspace is the overlay's: nothing of it is written to the
roadmap's tree scope.
`Step/StepDetails.swift` is a step's Details (S.12): its name, and the rows that place it (`StepPlaces`): *Kind*, a menu of
the six with *Edit Kinds…* last, *Requires*, *Opens*, *Roadmap*, the attach list of `Nested/`, and *Links*. A pick is
written at once; the name waits for the check. *Requires* and *Opens* (`StepChoices`, S.15) list the steps chosen first,
then Up next, Locked and Done, a tap taking or dropping one in place; the steps that would close a loop stand behind one
last line that says why, and past one screen the list has search. *Links* holds the shared links, a new one at the end,
over the person's own. Details stands as tall as its rows; a list it opens takes the whole screen (`StepSheet`), and Back
gives the rows their height again. New Step's lists stand in its sheet as it is.
`Step/NewStep.swift` is New Step (S.13, S.14): a name, a description and one line that says where the step will land
(`StepDraft.lands`, the domain's `EffectsRead.lands`), which unfolds the same rows and answers each choice at once.
*Create* waits for a name and writes the step, what it requires, opens and shares as one gesture; the Board scrolls to it
and washes it. Its close button lets a name go without a word and asks *Discard Step?* once a description is typed.
`Step/NoteText.swift` is the dialect the web's page writes and reads (`renderMarkdown`, `formatNote`): a line
that starts with a dash is a list item, and within a line `**bold**`, `*italic*` and `[words](address)`, read a code
point at a time as the web's patterns read them. On iOS 26 the note's field is the system's formatted editor
(`TextEditor` over an `AttributedString`): a selection's *Format* menu sets words bold or italic, the field shows them
so, and each change is written back to the note's text between the web's marks; a link the phone opens shows as its
words, and every other mark stands as it is written. The field takes a font and a link alone, so the menu offers
*Bold*, *Italic* and *More…*, the system's panel of typeface, size and colour, and no Underline; the note's text keeps
bold and italic alone. What the dialect cannot hold is written plain: bold and italic at once is written bold, and bold
or italic words that hold an asterisk lose their marks. The system's menu offers no link and no list, so on the phone a
list item is a line typed with its dash and a new link is typed with its marks. Before iOS 26 the field edits the
note's text as it is written.
`Components/RoadmapStepRow.swift` is the row every list of steps draws and the words a step is said in; at the
accessibility sizes its symbol leads the step's name alone and the lines under the name take the row's width (12.1);
`Components/RoadmapChrome.swift` is the foot the room's other screens stand on (`roadmapFoot`: the band over the screen's
own control), the band's words, the popover a control says a refusal in, a menu's item that takes something away
(`DestructiveItem`), and a sheet's close (`SheetClose`): the system's close button on iOS 26, and before it *Done*, or *Close* on Coach's sheets.
A menu's row that opens something is a plain button, and the screen under the menu opens it (`CoachComposer`,
`RoadmapReaderShare`): a `PhotosPicker` or a `ShareLink` in a menu goes with the menu as it closes, and nothing opens.

`Graph/` is the Graph, the room's one custom part (boards F.2 to F.4 and 04.1 to 04.4; [Roadmap on
iOS](../../../docs/foundation/roadmap-ios.md)
§5). `GraphPicture.swift` is a roadmap's picture as `RoadmapLayout` draws it: the steps the domain reads, each with what
it follows through any step that is gone and whether it is done, their seats, tiers and bows, and each step's caption
wrapped under the canvas's 13 pt semibold. It is made off the main actor; the seats and tiers are the layout's and the
picture decides neither. A picture made after another borrows its seats and captions where only a step's being done
changed. `GraphCamera.swift` is the camera: the world point at the canvas's centre and the zoom, opened where the
layout's `fitFrame` puts it and held between the layout's zoom floor and the web's pinch ceiling of 2.5, with the
roadmap's box never out of what the bars leave. It keeps the place a move left it at, and over another canvas or other
bars holds a copy of that place, so a band or a keyboard that comes and goes leaves the picture where it was. `centred(on:)` is the camera brought to a seat, the seat at the centre
of what the bars leave and no farther out than the phone's working zoom, and `GraphCamera.Glide` the way there: 0.48,
0.6 or 0.72 s by how far the centre travels, under the web's easing, as a pinch about the one point of the canvas at
which both ends show the same place, or a pan between two ends at one zoom. `GraphDrawing.swift` draws one frame into a
`GraphicsContext`: the
connectors, 2 pt at the phone's working zoom and lit where they leave a done step; the discs in the kit's forms, each a
share of the body the layout gives a step, a crowned root 1.55 times wider; the selection ring; and each caption in the
box the layout gave it, once it is past its wait. It draws only what the camera holds: a connector whose curve's box
misses the canvas and a disc whose reach misses it are left out, connectors thinner than a fifth of a point are not
drawn, and each form is one path a colour. `GraphSurface.swift` is the view that draws it: the picture on one `Canvas`
under a camera, which draws again only when its drawing differs. While a pinch, a finger's or a glide's, moves a
crowd of more than 500 steps in view (`GraphDrawing.crowd`), the surface holds its picture: the canvas draws only at
the pinch's stops, the zooms half again apart counted from where the pinch began (`GraphDrawing.reach`), and that
drawing is scaled to the camera between them, with no caption. Once the pinch rests, and at any camera that holds no
crowd, the picture is drawn anew at every camera. The surface shows nothing past its own frame, so a drawing scaled up
covers nothing beside it, as in Coach's review. `RoadmapGraph.swift` is the Graph's state,
which the model owns: it lays the
picture out off the main actor, one layout at a time and only the latest read next, keeps the camera where a person left
it when the picture, the canvas or its bars change, asks the layout's `CaptionPlacer` for the captions at each camera and again when the next
caption is due, answers which step a tap takes (the nearest whose disc, or whose 44 pt target where the disc is
smaller, holds the point), holds the pinch under way with the camera it began from and the point it zooms about, glides
the camera to a step (`bring(_:)`) and to the whole roadmap (`fit()`), at once under Reduce Motion, stops a glide where
it has got to (`halt()`) once a tap selects another step, and reads at rest what the foot offers (`look()`): *Next* while
no Up next step is in view, else *Fit* while part of the roadmap is out of it. The room reads `framed`, whether there is a
camera, and that offer, and never the camera, which changes every frame. It measures the Graph against the budget: the
first frame after the tap that showed
it, and the frames a display link sees while a gesture or a glide moves the camera (`GraphFrames`).
`RoadmapGraphCanvas.swift` is the
view: the surface under the room's bars, a `DragGesture` and a `MagnifyGesture` that move the camera, and a tap that
selects. The foot's *Next* goes to the first Up next step, and its long press lists every Up next step in Roadmap Order;
either selects the step and brings it to the centre of the canvas, and the selected step at the foot pushes its page.
VoiceOver hears the canvas as one element, *Graph*, with the roadmap's progress and the hint that the Board lists every
step. A step that opens a roadmap wears the stack mark before its caption and the roadmap's line under it
(`RoadmapGraph.marks`). Find from the Graph shows the Board.

`Sharing/` is a roadmap's link and a shared roadmap's cover, Share and Export ([Roadmap on
iOS](../../../docs/foundation/roadmap-ios.md) §3, §4, §7.3 and §7.4, boards 09.1a to 09.11). Every build claims the site's roadmap addresses: both
`Tools/Windmill-NO.entitlements` and `-YES`, the one `project.yml` selects by `WM_APPLE_SIGN_IN_ENABLED`, carry
`applinks:windmill.works`. A `RoadmapModel` is made in a role (`RoadmapModel.Role`): the owner's, with
the links the room follows (`RoadmapLinks`), or a reader's, with the read of one roadmap someone else shared
(`SharedRead`), whose acts all refuse at the model's write door. `WindmillApp` hands every URL the system gives it, by
`onOpenURL` or as a browsing activity, to `AppModel.open(_:)`, once the model is made where the URL came first, which opens
it as a door (`AppModel.Door`): a roadmap's link waits while the account changes, and any later door overtakes what an
earlier link left waiting, in the shell or in the room (`RoadmapLinks.overtake(in:)`). A door of any kind, a quick action and
the Live Activity's among them, that would close a form holding words no one has saved asks the form, once for each door, to
let them go, and opens once they are saved or discarded (`AppModel.openPendingDoor`): gym's forms by the alert *Discard
Changes?*, New Roadmap by *Discard draft?* (`View.doorQuestion`), a guide by its Cancel's own question; an unchanged form
closes at once. A link that opens switches to the Roadmap room,
and `RoadmapLinks.follow(_:in:)` follows it (a `ClaimedLink` named by the domain's `RoadmapAddress`) once the room has
read the phone's copy and the person's list has arrived, or no connection can bring it: their own roadmap opens on its
Board, or with the page of the step it names pushed, and a subtree of theirs on the roadmap it stands in; an address
that names no roadmap opens All Roadmaps; any other raises a `RoadmapCover` over the room as a full-screen cover
(`RoadmapLinks.cover`), closing one that stands, which stays where it shows that same roadmap. A cover holds a room in
the reader's role, which its `SharedRead` reads: the roadmap's tree scope, and each one above it as their metas name
them, followed through the engine (`RoadmapCover.Sources`) and let go as the cover closes, with the owner's progress from
the backend (`RoadmapSharing.progress`, an `OwnersProgress`), or the steps' own seeds where that read fails, as the web's
room falls back. The cover follows no subtree its steps own: the account counts each as that answer's `subtrees` row tells
it (`RoadmapAccount(_:told:)`), so a step that owns one is Done once every step inside is, as on the web's cover. The
room's Board and Graph (`RoadmapViews`), its foot, its title menu, its step page and History draw it, the `OpenRoadmap`
offering no Complete, Reset or Delete, and the Board and the page leaving out what the boards do not draw there: swipes,
the long-press menu, *Select Steps*, New Step, *Edit* and the workspace. Every screen on the cover's stack finds the cover
in its environment,
for Fork at its foot and the page's *Copy Link*, the step's share address on the pasteboard. A cover lands on the Graph,
keeps no view on the phone, and opens the step its link names once. Its bar holds the close button, the roadmap's name
over *Shared roadmap* and its progress, with *Find a Step* and *Share*, the share's address in the system's share sheet,
in the title menu, and the button for the other view. Until the copy holds the
roadmap and the progress has answered it is its close button and a spinner; with no connection and no copy it says
*Needs a connection* with *Try Again*, and asks again by itself when the connection returns; a roadmap read and holding
nothing, or one the engine answers gone, says *This roadmap can’t be opened*, with *Sign In* signed out; and a copy that
could not be read says *Couldn’t load this roadmap* with *Try Again*. *Fork Roadmap* stands at the foot of every screen of
a cover but a subtree's (`RoomFoot`, and `ForkFoot` on its other screens), which the server does not fork, as the web
offers no Fork there: Fork needs a connection, so with none it is dimmed and a line over it says *Forking needs a
connection.*; it needs a session the phone can send as now, so
signed out, while the session waits to be renewed, or when the server answers 401, the cover asks for the shell's
sign-in, a sheet of its own (`AppModel.signIn(for:)`, `Sheet.roomSignIn`) that leaves the journal's offer to keep its
pages as it was. A sign-in closed with no fresh session ends the fork; a fresh one follows the link again, so the
person's own roadmap opens in the room, and on someone else's the fork runs. Fork asks the backend
(`RoadmapSharing.fork`, one request id a cover, so a fork asked again answers the same copy) and shows *Forking…*,
taking no second tap. The room opens the copy once its list holds it, on its Board, and the cover closes then, or after
fifteen seconds, leaving the room to open the copy when it lands. A fork that comes to nothing says *Couldn’t fork this
roadmap. Try again.* over the button. A fork is one
`RoadmapFork` for the roadmap it copies, which the cover and the attach list hold: what it needs, its request and what
it tells, its holder deciding what the copy does. `SharingRequests` makes the two requests over HTTP
with the account's token; a 503 is the server busy, and a request given up is no failure.

Share (`RoadmapShare.swift`, 09.1a to 09.2b, 09.1d to 09.1g) is a medium sheet the title menu's *Share* raises over a root
(`ShareSheet`, which the room holds as `share` and lets go once another roadmap is open); a roadmap gone into has none.
Its one switch, *Public link*, reads the roadmap's `visibility` from the phone's copy and writes it by the domain's
`SetVisibility` through the room's write door, `public` on and `private` off, with nothing to confirm, and
shows the choice at once while the phone's copy is read again; the
server then writes the reach of the roadmap and of every subtree under it. The switch needs an account and a connection:
signed out it is dimmed, the footer says *Sign in to share a roadmap.* and *Sign In* at the sheet's foot opens the shell's
sign-in over the sheet (`AppModel.RoomSignIn.share`); offline it is dimmed and the footer says *Sharing needs a
connection.* A link opens for no one until Windmill holds the change, so the sheet reads what Windmill holds beside the
phone's copy, with each read of it (`ShareSheet.Heard`): the confirmed row of the roadmap's meta, the server's copy as
the phone last heard it (`ScopeReader.confirmed`), whether it is public, and whether it holds the phone's latest change of
the visibility, its stamp then the one the phone's copy holds. A change sent and taken is heard only at the next pull.
While what the sheet shows may not be Windmill's yet, public says *This link opens once the change reaches Windmill.*
before what public means, and private *The link keeps opening until the change reaches Windmill.*; offline, either adds
*when you’re online again*. Once the change is heard the sentence fades into the one true now; where the read fails, or
no roadmap is open, the sheet claims nothing of Windmill. *Share Link* and *Copy Link* tell whether the link opens now.
Otherwise the footer is the one sentence true now, naming subtrees where a step owns one. While the roadmap is public,
with a connection or without, *Share Link* hands its share address (`/t/<id>` on the site,
`RoadmapCover.Sources.address(of:)`) to the system's share sheet and *Copy Link* puts it on the pasteboard. A reader's
*Share* (`RoadmapReaderShare.swift`) opens that same sheet over the cover. Export
(`RoadmapExport.swift`, 09.3), in Roadmap Details, writes the open roadmap by
the domain's `PlanFile(_:in:)`, the plan grammar's file of the phone's copy as the room shows it, and hands it to the
system's `.fileExporter` as `RoadmapMarkdown`, named as the roadmap and typed `net.daringfireball.markdown`, the
identifier the Info.plist imports; New Roadmap's *A File* reads it back to the same steps. It asks nothing of a server. A
simulator launch that names `-roadmap-export` has Export write the file there in place of the system's exporter
(`RoadmapFixture.exportFile()`), which `-roadmap-file` of the same name then hands *A File*.

`Kinds/` is a roadmap's kinds. `Kinds/RoadmapLegend.swift` is the legend the open roadmap reads once. `Kinds/KindsSheet.swift`
is Kinds, a page of Roadmap Details and a sheet over New Step or a step's Details, and its acts, each one act of the domain through the
door, written only while the roadmap the sheet was
raised over is the open one, since a genesis kind or a hue is the same subject on every roadmap, so a sheet the room has left
(a delete on another device opens the next roadmap) writes to none; each acts on an entry by its subject as the legend holds
it when the act is made, so a kind a step has come to wear is not removed: Add Kind makes a kind at once, unnamed, on the
first hue no entry has (`CreateKind`); a name and a description, each held to the domain's 24 and 80 characters, are
written as their field
leaves them (`ChangeKind`), and a hue no kind names that is given one becomes a kind wearing it (`CreateKind`); a free hue
chosen recolors the kind and every step that wears it (`RecolourKind`, the server's command, predicted on the phone), or
moves the steps of a hue no kind names in one gesture (`ChangeStep`); and a kind no step wears is deleted after one
question on its row (`DeleteKind`). `Kinds/RoadmapKinds.swift` is its list (`KindsList`), which Roadmap Details pushes,
and the sheet the Kind row's menu raises from *Edit Kinds…*, a large one with its own stack: the legend
under the roadmap's name, each entry with its disc, name, description and how many steps wear it, pushing its page; *Add
Kind* while a hue is free, which opens the kind's page with Name focused once the phone's copy holds it, and at six the
footer saying why it is gone; and the system's edit mode and swipe, which delete only a kind no step wears, the footer
then saying why the others cannot go. A kind's page is a settings-style form with
no Save: Name, *What belongs here?*, and *Color*, the six hues as an inline picker, a hue another entry has dimmed with
whose it is. While the entry a name or a colour moved it to is still to be read, the page draws the entry it read last
(`LastRead`, as a step's page does while it leaves), so its form and the keyboard stay.

`Guide/` is a roadmap's guide (boards 08.1 to 08.5), a page of Roadmap Details, and a folder's, in a sheet. `Guide/GuideSheet.swift` is the page's
model, which stands while the page does: the open roadmap's guide as the phone's copy holds it, and the
guides of the roadmaps above it, which the domain's `RoadmapAccount.guides(_:)` reads with it, at most eight, and the
open roadmap holds nearest first and equals in id byte order (`OpenRoadmap.guidesAbove`, by each guide's `distance`),
so the guide the person writes stands first. *Edit*, or *Add Guide* on a roadmap with none, opens one draft of the guide
(`GuideDraft`), which keeps every character typed but a NUL, which a guide cannot hold, and counts them as the domain
counts a guide, in code points: from 4,500 of the domain's 5,000 the footer says how many it may still hold, and past
them how many it is over, which is refused there and told once as it goes over. *Save* waits for a change that fits,
writes the draft once by the domain's `WriteRoadmap` through the door under the write name `guide`, a blank draft
writing no guide; until the phone's copy is next read the page reads the guide it wrote. *Cancel* leaves an
unchanged draft at once and asks *Discard draft?* on a changed one. A draft with no change follows the guide another
device writes; one with a change keeps the person's words, which its save writes over the guide, told as a conflict.
`Guide/RoadmapGuide.swift` is the page: read, the guide as one column with, where the
phone is signed in, who else reads it, then each guide from above under its roadmap's name, read-only, and the room's
empty view with *Add Guide* where the roadmap has no guide of its own; writing, one field over the draft with the keyboard
up, *Cancel* and *Save* in the bar and the counter in the footer, in ink past the limit. A swipe down does not send a
sheet whose guide has changed away.

A roadmap with no step says *Your first step* over *New Step*, which opens as from the foot's +, under the Graph
as under the Board, and one with every step done says so over Done, whose rows then stand on the Board, with *Share* where
the title menu offers it. Debug
simulator boards
(`RoadmapFixture`): `-board roadmap-empty` opens the room on a phone that holds no roadmap; `-board roadmap-learn-to-sail`
signs the phone in to an account whose eight-step roadmap another phone planted on the model server, three steps done a second
apart and *Read the wind* sharing one link, so it arrives by sync; `-board roadmap-all-done` is that roadmap with every step
done; `-board roadmap-no-steps` is *Night sailing*, with no step; `-board roadmap-several` is that account with two
more roadmaps, each received a second after the one before so the list has an order: *Learn to sail* the most recent,
then *Spanish B1* with the steps 01.11 draws, and *Become a day skipper*, whose step *Learn to sail* opens that roadmap
by its pointer; `-board roadmap-workspace` is *Learn to sail* with the workspace the boards draw on *Read the wind*, two
subtasks, the first checked, a note and one link, planted by the account's other phone; `-board roadmap-two-phones` is
*Learn to sail* whose account's other phone stays on the model server until the room has a step's page open, then adds
the subtask *Ask about the tide table* to that step; `-board roadmap-busy` is *Learn to sail* whose *Leave the dock* the
phone itself renames ten times a second, by the room's own runner, while a step's page stands with no Details over it, from
the second page opened on;
`-board roadmap-guide` is *Learn to sail* with the guide 08.1 draws, `-board roadmap-guide-long` with a guide 15
characters short of its limit, which ends as 08.3 draws it, and `-board roadmap-guide-above` is `roadmap-several` with
that guide and *Become a day skipper*'s; `-board roadmap-sign-in` leaves the phone signed out, its room holding no
roadmap, beside the account `roadmap-fixture@example.com`, which holds *Learn to sail*; `-board roadmap-unconfirmed` is
*Learn to sail* after the server stops answering, its last five steps completed on the phone, so the account has not
confirmed them; `-board roadmap-many` is a phone never signed in that holds the nine roadmaps All Roadmaps draws,
*Learn to sail* the one last open, listed in the order of their ids: no server has received them, and the board's clock
stands still, so the newest stamp the phone holds of each is of one millisecond; `-board roadmap-folders` is such a phone
with the folders *Windmill*, which has a guide, and *Health* over *Learn to sail* and *Learn Spanish*, and `-board
roadmap-folders-many` the same with a ninth roadmap, so All Roadmaps finds; `-board roadmap-folders-gone` is the first of
these whose *Windmill* is ungrouped, as another device would, a second after its guide or its name is written or its delete
is asked, and `-board
roadmap-folders-alone` holds two folders and no roadmap; `-board
roadmap-handbook` is a phone never signed in that holds *Coastal navigation handbook*, the 5,000 steps, links and colours
of the layout's shared fixture, read from the repository the build was made in and planted through the domain, so its
steps' ids are the phone's, with the first 120 of the fixture's 1,800 done steps marked, since signed out each mark's
commit reads everything the phone has still to send; `-board roadmap-full` is a phone never signed in that holds *Every
harbour in Europe*, as many steps as the registry lets a roadmap hold, each harbour entered Up next and its berth Locked
behind it; `-board roadmap-unreadable` opens the room over views it cannot make; `-board roadmap-unwritable` is a phone
never signed in that holds *Learn to sail*, whose store fails every commit once it is planted, as a full disk would; and a
shared roadmap's covers
(`RoadmapFixture.prepareCover`): `-board roadmap-cover` has another account plant *Learn to sail*, complete three steps
and make it public, signs the phone in to an account of its own and opens the roadmap's link, and
`-board roadmap-cover-signed-out` opens it signed out; `-board roadmap-cover-offline` opens it with no connection;
`-board roadmap-cover-private` and `roadmap-cover-private-signed-out` open the link to it left private; and
`-board roadmap-cover-no-connection` opens a link with no connection to a roadmap the phone holds no copy of. Nested
roadmaps (`RoadmapFixture.prepareNested`): `-board roadmap-nested` has another account make *Reefing course* public and
puts its link on the pasteboard, and another phone of the person's account plant *Learn to sail* with three steps done,
*Become a day skipper* as the boards draw it (`plantSkipper`), its *Learn to sail* opening *Learn to sail*, and *Spanish
B1* and *Coastal navigation handbook* far smaller than the boards count them, a second apart so the list stands as 07.6
draws it, and opens the room on *Become a day skipper* signed in; `-board roadmap-nested-offline` is the same with no
connection for the board's requests; `-board roadmap-nested-signed-out` plants the person's roadmaps on the phone itself,
never signed in; `-board roadmap-nested-done` has every step of *Learn to sail* done; `-board
roadmap-nested-unattached` is the same whose *Learn to sail* opens no roadmap yet; `-board roadmap-nested-odd` is the
boards' variation whose *Learn to sail* opens a roadmap that leads back, *Night passage* one with no steps and *Log 100
miles* one no phone holds; and `-board roadmap-nested-subtree` the variation whose *Night passage* owns a subtree of five
steps, one done. `-board roadmap-nested-many` plants section 14's roadmaps instead (`plantManyPlaces`): *My year*, whose
*Learn to sail* owns a subtree of *Learn to sail*'s steps, *Reading list*, *Work*, two of whose steps open that subtree,
and *Holidays*, one of whose steps does, listed as 14.1 draws them, with *Work*'s link on the pasteboard, and opens the
room on *Holidays*; `-board roadmap-nested-many-year` and `roadmap-nested-many-work` open it on *My year* and *Work*, and
`-board roadmap-nested-many-gone` on *Holidays* once *My year*'s *Learn to sail* is deleted. On the cover's and the nested boards the board's own requests stand in for the backend's
(`RoadmapFixture.BoardSharing`): the owner's progress is read from the owner's phone, each subtree counted as the owner's
account reads it, and a fork is made by another phone of the reader's account, so the copy arrives by sync;
`-fork-held` leaves a fork unanswered. Section 10's boards (`RoadmapFixture.prepareSync`) have another phone of the
person's account plant their roadmaps, sign the phone in, and once the room has read them, take the model server's
connection from the phone (`BoardConnectivity`, the connection every model-server launch has, online until a board cuts
it): `-board roadmap-sync-offline` makes *Reefing basics* in the room's own form with no connection (10.1);
`-board roadmap-sync-landed` does the same while the other phone deletes *Read the wind*, lets the receipt go and gives
the connection back, so the step lands following *Name the boat parts* (10.2, 10.3); `-board roadmap-sync-came-back`
has the other phone delete *Reefing basics* and, once that has reached the phone, writes an edit of it there, which
brings it back (10.4); and `-board roadmap-sync-set-aside` holds *Winter refit* beside *Learn to sail*, *Spanish B1* and
*Coastal navigation handbook*, which the other phone deletes while the phone, offline, adds *Anchor at night* to it and
writes the note of its *Plan the watch rota*, and gives the connection back, so neither lands (10.5a to 10.5c). A
simulator launch with
`-graph-measures <path>` appends what the Graph measures of itself to that file, a proposal's review's Graph and each
reading of the review with it, and with `-board-measures <path>` what the Board measures, one JSON line a measure; and with
`-graph-crowd <count>` a pinch holds its picture past that many steps in view, so it holds on a board of eight steps. With
`-band-stands <seconds>` a line at the foot stands that long in place of its six seconds, and a completed row in place of
its two (`RoadmapFixture.wait()`): the flows that act on either launch with it, so a slow runner cannot outlast them, and
the flows that watch one leave launch without it. A flow holds
that a control not built yet is absent with `for unbuilt in [...]`, so a change that builds one searches `UITests/` for
`unbuilt` and takes it off the list, and a change to words the room shows, a subtitle or a label, searches `UITests/`
for those words too. The roadmaps
under *Learn to sail* hold a few steps
each, not the counts the boards draw, and the account's board holds three roadmaps, not nine: it is planted by a
second engine on the model server, which takes about half a second longer for every roadmap the account already
holds. A board's clock stands still.

`GymModel(runner:runtime:telemetry:)` exposes engine-backed log/catalogue/routines/notes/bodyweight/
preferences/proposals, sessions/sets/openSession, account/isAnonymous/authPaused, notices,
refusal/error/readFailed, and the one unsent rule: signed out nothing is unsent; signed in,
`unsentSets(_:)` and `sessionIsUnsent(_:)` mark what the log has not confirmed while no connection, a paused session
or a refused push holds it back. Use `run(_:)` for GymDomain actions, `save(_:)` for drafts,
`dismissNotice(_:)`, and `refresh()`. `refresh()` reads the room as one `GymRead` (`Sources/Gym/GymRead.swift`), which lists
each type once as the phone holds it and once as the room draws it; only a proposal not yet decided loads more, what the
domain judges it by. What a view shows of a proposal comes from the model and not from the store. An answer can be drawn
a moment before the room has read the change it names (`proposal(named:in:)`): its card stays blank while the phone holds
the proposal and the room has yet to read it, and says it is gone only once the phone holds none, by the one rule both
list proposals by (`heldProposals`). Between `start()` and `stop()` the room is read when a record or a refusal of the log
changes, when the account or its pause does, and, while a finish, a decision, a removal's receipt or a saved workout waits
on the log (`awaitsLog`), when the log settles any entry. The connection, the pushes and another room's writes read
nothing. The clock turns each minute, as the app returns and as the room comes to the front (`turnClock()`): it moves the
log's moment over the records already read and asks for the open workout's Live Activity; a new day and an open workout
gone stale are read. Whose log it is, `GymSeat`, is one value: the replica, whether the phone is signed out, the account and
its pause, read whole and set at once, and read again by `GymBinding` before a seat change ends. The screen that
shows Coach's conversation has it `follow()` the seat as it appears; from then on it turns by itself, and no view asks the store
whose log it is. The app constructs Gym's ActionRunner with immediate removals. Whole-workout and conversation deletes ask for confirmation;
there is no Undo band or deletion delay. `flush()` keeps pending work before account transitions.
What is typed where nothing has to be saved by hand is kept as the app leaves the front (`AppModel.keepTyping()`), in the
background time the runtime borrows for it, while Gym's live sync and REST work continue: the journal's page, the open
workout's fields, a step's words and its note, and what is typed to Roadmap's Coach; gym's Coach writes its field down as it
is typed. A form with its own Save keeps nothing until it is saved, and is gone if the system ends the app under it: a note
for gym's Coach, a set, a routine, a movement, a weigh-in, a workout's planned sets, a saved workout's fix, a roadmap's guide
and New Roadmap. A roadmap's name in Roadmap Details, and a kind's name and description, are written as their field is left.
No door outside the app closes such a form unasked: each says whether it holds words (`OpenForms`, `View.holdsWords`,
`RoadmapModel.formToAsk`), and the door waits on it (above, `AppModel.openPendingDoor`). While it holds them `View.holdsWords`
keeps its sheet under a swipe and a tap beside it, so they go only by its *Cancel*.
Gym's `accountTransition` pauses training only while sign-out is open (`accountChanging`, set by the
app) and while the engine changes the replica (`replicaChanging`, set by `GymBinding`). Pending
sign-in, hello and adoption questions leave training available. `rest` is the authenticated
client handle for shares, Coach's share calls and Connected tools, and engine-backed training writes use domain actions.
Gym includes routine planning and movement creation, the live set rack and finish receipt, session history/sharing and strength/bodyweight charts, and Coach, account-only proposal review, Notes and Connected tools.
Tapping a routine opens a native summary sheet with Edit and Start. Movements are reached through a
routine or its editor. Coach has a direct History button, listing the engine's conversations beside this phone's drafts;
Notes opens from Coach’s bar beside History, and Connected tools from You.
On a resolved empty anonymous replica, or a signed-in account whose first Gym pull has completed with no personal data, the room
opens Coach. Existing drafts/conversations, account adoption, workout and navigation state take
precedence. Coach greets the user locally in its own prose — who it is, then what it can do, each line led by its anchor
word (signed in: Build, Goals, Notes, Changes; signed out: Build, Goals, Account) — with Add screenshot and Build my own
right above the composer. A signed-in gym that already holds routines opens on an empty conversation. The greeting persists through typing, photo selection/cancellation, navigation,
relaunch and failed sends until the first accepted message, and steps aside while a message is on its
way. Goals and constraints use plain dialogue.
Routines, empty or not, has *New routine* as the toolbar plus, alone at the bar's trailing end, opening the
routine editor, a Form (`docs/design/ios/routines.md`). The editor pushes the movement picker and stacks
the movement form over it: name, equipment and the dumbbell count beside the targets and rest the
movement takes in this routine. Add/Save on the form changes the routine draft; the editor's Save
commits the routine and changed exercise metadata atomically through `SaveRoutinePlan`. The editor's
Cancel discards those staged edits; the form's Cancel restores the entry draft. Exercise metadata
applies across the account, while targets belong to that routine entry. The form keeps open plans,
open reps, per-set targets and one/two-dumbbell units on stock Steppers, a decimal Load
field, a Toggle and menu Pickers. Stale metadata or a changed owner refuses the whole save. Received Other movements
retain their category and signed targets through name-only and target edits. Other uses kg without
an equipment glyph; its rack and Fix set loads take negative, zero and positive values through the ± key. The six
existing equipment picker choices remain, and the Other movement's Targets section has no basis help.

The Log groups workouts, every weigh-in and optional records by local date. Timed entries share a
chronological sequence; a backdated or legacy weight with day-only precision follows timed entries
on that day. Workouts use filled cards, weights use separated rows and records use inset markers.
Weights remain factual rows regardless of highlight limits. Workout and weight rows open their
respective detail/correction; derived records open progress and have no independent Delete. A weight’s
context menu opens the Bodyweight chart. Weigh in floats directly above the canvas.

The weigh-in sheet is a content-sized native grouped `Form`: Weight and Date in one section, a refusal as its
footer, and on a correction Delete weigh-in in a section of its own. It preserves the typed weight while a native
graphical `DatePicker` stages another day in its own section; Back cancels the date change and checkmark accepts it
without saving the weight. The calendar dismisses the keyboard and expands within the same sheet. Correction keeps
its day fixed.

A conversation's messages are engine records (`thread`, `message`; Coach §9.1) that sync for an account and
stay on the phone signed out. Each turn runs on this phone on the Coach engine (`apps/ios/Agent`) with gym's host
and profile (`Coach/Turn/`; gym Coach on the AI service §4): admitted locally (a connection, the replica's first
pull, 8,000 bytes, one picture), recorded in one engine gesture as the lifter message and the running Coach
message, and opened with the newest completed turns, which workout is open when one is, and the question, in the words
the bundle carries under `gym/coach`: Coach reads the log itself, through its tools. The records are admitted in
the same span as the check of the seat they are written under, and pass to the engine only once its open has read
everything: a seat change before then ends them interrupted, and records the engine never took (another turn held it,
or its open failed) are withdrawn, the question going back to the field. A question asked while the mark still names a
running turn of this replica's ends that turn interrupted first. A picture's model copy is
uploaded to the AI service once and named in every round. Each round is one call to the service's text door under a
pass the backend signs, asked with the session and the installation credential beside it signed in and the
installation alone signed out. The model's calls run on the replica through `GymDomain.AbilityExecutor` under ids
minted from the turn, the engine's gate refusing a second proposal or note in one turn; a share goes through the
door the Share sheet calls. The text streams onto the Coach message in coalesced commits, and the turn ends with
its state and the receipt its calls derive. The mark (`runningTurn`, `runningRound`) names the round in flight: a
dropped stream is read again from the round's result, showing *Reconnecting…* until the service answers; a turn
the process died under is read back from its last round at start, or ends interrupted where the service no longer
holds it; a sign-in, a sign-out or a rebind ends the running turn interrupted before the seat changes. Only the
replica named on the message writes it, and another phone shows the turn as answering elsewhere; each minute while
Coach runs, a running Coach message no write has reached for thirty minutes by the server's clock, as the live sync
connection measures it, is ended interrupted (`InterruptStaleTurn`).
Draft text and photos, the drafts a signed-out start left, the signed-out onboarding answers earlier
versions kept and the acceptance marks live in an account- or replica-scoped Coach archive, out of
backups. One object holds the archives of every seat (`GymModel.coachArchives`, `CoachArchives`): each is read once and
held, and the room, History, sign-in's move and account deletion all go through it. On the phone an archive is a file of
words, a file that names the conversation on screen, and a file for each photo a draft names, so a letter writes the words
alone and going from one conversation to another writes neither. The words are written as they are typed, before the
field's next letter. A draft whose photo has no file, as one an earlier version kept among the words, draws it as
unavailable, and Send asks to remove it.
Deliberately entering the Coach tab opens a fresh canvas; History lists every conversation
and draft. A fresh draft shows Answer in progress and View chat while a turn runs on another
conversation. The archive applies adoption or deletion to all conversations for the captured owner.
Coach keeps the full tab bar while scrolling; the composer has no backing panel. Programmatic end
scrolling targets the content’s bottom edge, including its existing padding. Returning from a pushed
screen restores that edge only when the conversation was at its end; finger scrolling cancels the hold.
Signed in or out, `create_routine` lands on the replica under the turn and is drawn as one receipt per
routine created. The drafts card (*3 NEW ROUTINES*, each routine a heading that opens in place to its
movements as added blocks, then **Apply** and **Reject**) stands only under an archived signed-out
onboarding answer of an earlier version: Apply commits its routines and their replay receipt in one domain
action (`ImportCoachRoutineBatch`, the shared vectors' action), under a receipt key of the answer's result,
so a retried Apply returns the routines it made; an answer imported under the earlier single receipt
(`rack:coachOnboarding`) replays its routines from there, and adoption rewrites a joined routine or movement
id in every import receipt. Reject drops the drafts on this phone with *Rejected · 3 routines*, which stays
through a new chat, an opened or deleted conversation and adoption. A movement the phone does not know
yet reads *New movement*. After sign-in and *Add* the adopted conversation stays on screen, and the next
question goes to the account's seat, which can answer it with a change to a routine the conversation
created. Existing routine changes are decided on their proposal card.

Allowance refusals keep the draft, with no balance indicator: a refusal before the first round withdraws the
turn's records so the refused question stays in the field, and the refusal is drawn once, centred in
the conversation — the sentence for its code — with *Sign in to continue.* and Sign in only signed out,
where the phone's own AI allowance refused the send or its AI access belongs to an account; a shared free
day's pause and concurrency refusals offer nothing to do. A `subject_exhausted` refusal says what the
allowance the service answered beside it shows holds the request: *You have used all of your AI
allowance.* with nothing left or reserved, *Your earlier AI requests hold the rest of your AI allowance
until their cost is confirmed, at most 10 minutes after each began.* with nothing left but something
reserved, *This request needs more AI capacity than your remaining allowance.* with something left, and
*Your AI allowance has no room for this request.* where no allowance came. A turn the allowance refuses
mid-way ends failed with its partial text and the sentence its allowance gives. A paused shared month says
*Coach is paused for everyone this month.* over *Use your own AI agent*, and *It comes back on Nov 1.*, in the phone's
zone and date order, where the service's allowance names the moment. The reset line of an
archived signed-out answer stands where its allowance named a reset. Signed in there is no upgrade
while paid plans are closed (01.12 is not built). The service's rate limit, and a service busy or paused, read
*You can ask again later.*, since none names a moment, with *Use your own AI agent*. A session the pass door no longer
takes, and Coach signed out switched off on the server, read *Coach needs your workout log. Please sign in.* over
**Sign in** (board 08.58); a pass door that fails behind a proxy, a 5xx naming no refusal, is *Coach didn’t answer. Try
again in a moment.* Each refusal is said with the allowance it carried, never one an earlier turn read. The composer
stays closed only on a spent allowance or a paused shared pool whose allowance names the moment it lifts, until that
moment, and on a deployment without Coach; every other refusal is said once, and the next Send clears it and asks again.
A capped or refused question is never sent again on its own: it stays in the field, and only Send asks again, with what
the field then holds.

Signed out, Coach is the same turn against the `anon` replica (Coach §8): the server issues a separate
installation credential in device-only Keychain storage, the pass names it, and the AI service applies the
installation's allowance and the shared budgets; an unreadable or rejected credential never creates a replacement. The shares
need the account, so a signed-out turn is not offered them. This phone is then the log: `readCoachProposals` waits on no
command, so Apply and Reject settle a card as they are made, and `ProposalState` sets aside a proposal whose routine changed
after it or that a newer one replaced, as the account would at sign-in. A picture leaves the phone only as its
model copy, uploaded to the AI service, on every seat. Open and Start work before sign-in
once a routine is created. Keep uses existing account adoption; usage binds before the account's seat is
used, independently of Add/Discard. A binding outage leaves authentication and manual Gym available.
Local drafts and archived answers transfer to the account archive on Add or empty-account adoption and
are removed on explicit Discard; the conversation records move with the replica, and `GymBinding` moves
the drafts and answers in that same seat change, so the conversation on screen goes on signed in. A move
that fails is reported and made at the next launch; a Discard that no seat change took is given up. Work
from a previous account/replica cannot publish into the active seat.

The live workout's ledger is a card as tall as its rows, up to the room left 8 points above the rack,
past which it scrolls; at accessibility sizes it takes the page's height. A logged set's note stands under its numbers,
two lines of it, the whole of it in Fix set. Movement paging dots and clocks
remain, without the duplicate set statistics strip. Assembly, the movement menu's Add movement and the picker share one sheet destination. Selecting a
movement returns to its live logger with existing sets and draft intact; cancellation leaves the workout unchanged.
The movement's name is its native menu: a movement with nothing logged offers Edit sets and Swap movement, every one
Add movement and Edit movement. A movement with a logged set keeps its plan. Edit sets (`Workout/EditSets.swift`) saves
the whole entry once on ✓ as `ReviseWorkoutPlan` operations; Add movement, removal and Swap write the plan and the
`rack:<session-id>` walk in one gesture (`ReviseWorkout`). After any plan edit the Live Activity's durable offer is
minted again, and the rack prefills again only when the edit moved the selected movement's current slot and the lifter
has not touched the rack since its last prefill.

The open workout's name is a `toolbarTitleMenu`: Hide Workout, and Discard Workout behind the actual-set-count question.
`WorkoutState.discard` runs `DiscardOpenSession`, which finishes and removes the workout as one act, so it lands whole or
not at all, offline and signed out too; the cover closes, the Live Activity ends and no receipt shows. A workout another
device removed before this phone's finish arrived is told as *This is no longer available.* where Finish ended it here, and
not where this phone discarded it too (`PhoneFinishes`).

The finished-workout receipt is one list: the outcome over the workout in one line, the record the review names, a line
per movement (`WorkoutReceiptData.lines`) with what the workout changed in its plan and what it compares with, and the
*Save to ‹routine›* switch that Done commits through `SaveRoutinePlan` while the routine stands at its revision at the
start. Coach, with the original-color `gym/coach-crown` image asset, stands beside the primary Done at 52-point minimum
heights, 12 points apart, over it at accessibility sizes; both are disabled during account transitions. Keep and review retry
remain in the scrollable content. Signed out, the phone's first receipt suggests Keep once (03.15): *Only on this phone ·
Keep it* under the facts. The phone keeps that workout's id in its preferences, so the same receipt drawn again still
suggests it and no later receipt does, signed out or in.

A movement's record (`Log/MovementRecordScreen.swift`) and Bodyweight (`Log/BodyweightScreen.swift`) are one page twice:
one number, `LogDatedChart` over its `ChartWindowRow` (the window's menu beside what it holds, which a scrubbed point's
reading replaces), and one plain list.

`GymRoom` keeps `WorkoutScreen` as its full-screen cover through finish and receipt and, on
dismissal, consumes the workout's handoff once: a finished workout's detail opens in The log, the
receipt's Keep it opens it there with Keep over it, Coach sends *Check my last workout.* in a new conversation, and the
movement picker's written-program door opens Coach with its question ready. Both work signed out; while the account's session
is lapsed they open the sign-in first (`gym.coachNeedsSignIn`), and the handoff belongs to the seat it was asked under.
`gym.startWorkout(routineId:)` never joins an open workout (`joinOpenSession: false`); with one
open, the start is refused and the open workout returns. The device row `rack:<session-id>` holds
the workout's movement order, selected movement and hidden status; a start the server joins to the workout already
open, as one an earlier build queued can be, takes the row to the joined session (`WorkoutWalk.renameDeviceKey`). A closing
receipt forgets every walk but the open workout's (`ForgetPastWalks`). Lifting above the plan only
logs the set; a routine's targets change in the routine editor, through Coach's proposals or through the receipt's
Save to ‹routine›. A set logged before the clock passes the latest set completes 1 ms
after it, so every surface draws sets in logged order. Before the engine changes the replica,
`GymBinding` saves the rack's pending value, ends the Live Activity and snapshots each signed-out workout for recovery; a failed
snapshot aborts the account change. The copies stand in the device row `rack:adoption` until the account holds the workout:
gym's own work at a sign-in and a sign-out (`SignedOutWorkout.pendingWork`), joined workout by workout to those the account
already waits on (`SignedOutWorkout.adoptDeviceRows`). `WorkoutActivityController` keeps the Live Activity's
pre-minted offer and its dismissal in the device row `rack:liveactivity`, which a start the server joins to the workout
already open takes to the joined session with its dismissal, dropping the offer and the Activity drawn for the id the start
minted (`WorkoutActivityRecord.rewriteDeviceValue`); the widget's
`WorkoutLogSetIntent` runs in the app and logs through the same runner as the rack only while the
offer still matches this phone's open workout, its owner and a resolved identity, and otherwise
opens the workout. A set logged outside the app (the Live Activity's or the control's *Log set*, or the shortcut's) that
completes its movement's plan moves the rack on in the same save (`LogWorkoutSet`'s walk, `WorkoutWalk.movingOn`): to
the next movement in order still waiting on a set, with plan sets left or open with nothing logged (in a workout that
follows a plan, only one the plan still names), from the top again past the end, so the card offers that movement's
next set without opening the app; a set short of the plan, past it, or logged in the app leaves the rack where it
stands. The App Shortcuts *Log set* and *Start workout* (`WorkoutActivityShared/WorkoutIntents.swift`) run
in the app too: *Log set* without an offer logs the rack's and answers with it, and *Start workout* opens Routines at its
root, or the logger while a workout is open. The workout control (Control Center, the Lock Screen, the Action button)
draws only what `WorkoutActivityController` last wrote to the App Group `group.works.windmill.app`: *Log set* with
the rack's numbers, *Open workout*, or *Start workout*. The Home Screen's quick actions (`Sources/QuickActions.swift`)
are *Write tonight*, which opens tonight's page with the keyboard up, and *Start ‹routine›* for the routine last trained
(else the first in Routines; none without a routine), which starts its workout, or *Open workout* while one runs. The
items follow the gym as it changes; one that launches Windmill waits for the first screen and opens past the
introduction. Parity with Android is tracked in `PARITY.md`.

Every room and the shell follow Appearance in You (Light · Dark · System, System by default): Gym
answers with Instrument or Daylight, Journal with Night or Day. The choice is the hosting window's interface style,
so the status bar, keyboards and sheets follow it too. The window also carries the front room's accent as its tint —
the shell's brand while You, Keep, sign-in or Where to start? is in front — so selection and the share sheet never
fall back to system blue. The keyboard takes no tint, so the gym's fields keep the plain return key rather than a blue
*Done*; a searchable field's *Search* key stays the system's.

`Sources/You/` is the shell's one sheet, `AccountSheet`: You, or a sign-in on its own (`SignInSheet`). `YouSheet` is two
cards with no headings. The first is the person: the account's name over its one status, which opens `AccountScreen` (How you
sign in, *Sign out*, which raises its one alert, and *Delete account*); then the one act syncing waits for, *Sign in again*
or *Get the update*; then Windmill One's row, whose line is `WindmillOneLine`, or a plain *Plan* where the account cannot
buy. Signed out it says what this phone holds in one line (`AppModel.phoneHoldings`) over the Apple and email doors
(disabled offline, with *Sign-in needs a connection.* as their footer). The second card is the same signed in or out:
Appearance, AI services, Connected tools and About Windmill, each value beside its name while it fits and under it when it
does not (`SettingRow`). *Sign in again* raises the sign-in steps over You (`AppModel.signInAgain`). The step leaves once the
account's pause has cleared, 3 seconds after its sign-in at most, and You stands under it and under the question that sign-in
may end in, which rises once the step has gone. The gym's Notes opens from Coach's bar beside History, signed in or out. A
sign-in link is offered only on the code step. The keyboard goes from field to field through the address, the code and the link
(`FieldPages`): the page left stays behind the next one, unseen, until that one's field has the keyboard. The address and the
code are UIKit's own fields (`SuggestedField`): SwiftUI's take the tap on what iOS suggests over the keyboard and stay empty.

When the server needs a newer app — the engine's `status.upgradeRequired`, or a 426 at sign-in — one *Update
required* alert speaks when the flag flips, and once more per cold launch while it holds; a sign-in refused for it
asks again as that attempt's answer, and keeps the sign-in pending for the update. You's identity reads *Syncing
paused* over a *Get the update* row; the alert and the row open TestFlight, and a destination that cannot open
leaves the shell's transient *Couldn't open the update. Try again.* The rooms keep working on the phone. The
`update-required` board signs in against a model server that answers 426 (and keeps answering it across
`-restore-board`); `update-sign-in` answers 426 only to the sign-in; `auth-paused` ends the session of a backed-up account;
`keep-gym` opens the gym's Keep sheet.

`GymAnonymousCoachFlowTests` runs one flow in the standard Coach UI through the deterministic installation fixture,
the played AI service and the real local engine: signed out, one question creates three routines on the phone, the next changes
one and applies at once, Keep your routines signs in, and the same conversation goes on with the change in place. Set
`TEST_RUNNER_WM_ANONYMOUS_COACH_SERVER` to run it against an isolated backend, where a second phone of the account then finds
the routine changed, and `TEST_RUNNER_WM_ANONYMOUS_COACH_SHOTS` for PNG captures. `CoachTurnTests` runs turns on
the engine against an AI service the test scripts in the shapes of `packages/api-contract/ai/wire/fixtures.json`.
`GymCoachIntegrationFlowTests` runs gym Coach against `tools/coach-e2e/gym_stack.py`, the AI service and a provider the
stack plays: a question answered, calls that write on the phone, a proposal applied, a share, a picture, Stop, a cut
round read again, an app ended in its last round, an app ended as a question is typed and a month's allowance used up,
its reports going to the stack's Sentry. Without the stack's variables it skips, as it does in CI's UI lanes (`check_ui_results.py`'s expected skips).

Debug simulator Coach launches add `-coach-fixture`: a signed-in account with a routine, a workout and notes, and an AI
service played inside the app (`Coach/PlayedCoachService.swift`) whose first round of a turn asks the calls the phone's
executor runs for real — the default conversation reads that workout and proposes a change to Push A. Startup prepares the account and fixture before
publishing the app model. Scenarios prefixed `gym-e2e-anonymous` remain anonymous until the test signs in through the
account flow; view-time preparation can seed an existing account but cannot sign in. Add `-coach-setup-fixture` for an
empty signed-in account, and `-coach-archived-answer` beside it for one holding an archived signed-out answer with routine
drafts. `-coach-removal` makes the
conversation one that proposes the routine's removal from your totals, `-coach-created` one that creates the routine
and saves a note, `-coach-out-of-date` has a newer proposal replace the turn's once the answer settles,
`-coach-decision-stall` leaves a card's Apply unanswered past its 15-second wait, `-coach-decision-unreachable` leaves every push
four seconds in flight, then unanswered, `-coach-markdown` answers in Markdown, `-coach-streaming` holds Coach mid-answer,
`-coach-thinking` holds it before its first word, `-coach-board <name>` (`CoachBoard.all`) seeds the routines of a board and
answers its questions with the proposals, routines and note the board names, `-coach-draft-photo` puts a program screenshot
in the composer, `-coach-daily-cap` refuses every question after the first at the pass door's rate limit, `-coach-allowance-spent` answers
the first question and refuses the next `subject_exhausted`, `-coach-history` seeds four conversations in History, `-coach-one-draft`
makes the setup fixture's drafts one routine, `-coach-kept-draft` keeps a signed-out start's draft on the phone beside the
account's own, `-coach-board after-sign-in` creates three full-body days, answers *Swap chin-ups for pulldowns* with a change to
*Full body B* and *How heavy should I start squats?* in words, on either seat, `-coach-offline` takes Coach and its REST reads offline and
`-coach-unavailable` answers as a deployment without Coach. The local Coach's boards are `-coach-board` cases too: `steps`
holds a turn after its calls with the last of them on the line under it, `resume` cuts that stream and answers the read of its result
from where it broke, `movement` makes a movement, `truncated`, `declined`, `failed` and `stopped` end a turn each way,
`interrupted` cuts its stream so that a launch again (`-restore-board`, the fixture's account kept) reads the round back,
finds it gone and ends it,
`no-connection`, `log-arriving` and `too-long` refuse the send after the first answer on this phone,
`invalid-installation`, `device-bound`, `free-month` and `update-required` refuse it from the server, `signed-out-reads`
seeds two workouts on the anonymous replica, `another-device` seeds a turn another phone is answering, and
`account-changing` begins an account change under a draft.

Debug simulator offline launches seed an isolated `-scenario` with `-offline-fixture seed-signed-in`
or `seed-signed-out`, then reopen it with `-restore-board -server http://127.0.0.1:9` and
`-offline-fixture no-network`, `unreachable` or `stalled` (`OfflineFixture.Mode`). Each mode's HTTP loader
injects a missing network, a refused connection or a request that never answers; only `no-network` also
removes the path. `-offline-fixture black-hole` with `https://192.0.2.1` uses the ordinary HTTP transport and
path monitor, with no loader or connectivity substitution. These fixtures use the fixed `BoardClock` across
seeding, cold launch and resume. `StartupRecoveryTests` runs every mode, signed in and out, through
`OfflineFixture.runtime`: journal writing, a routine and its workout, room switching, resume and a cold launch
stay on the phone, and You keeps or lacks the account. `OfflineFlowTests` drives the black-hole launch signed
in and a resume during a stalled hello signed out through the native UI. No host networking changes or real
credentials are used.

No unit test leaves the loopback. `Tests/TestEnvironment.swift` is the `WindmillTests` bundle's principal class
(`NSPrincipalClass` in `project.yml`): before any test runs it installs `LoopbackGuard`, a `URLProtocol` that refuses
every http, https, ws and wss request to a host other than 127.0.0.1, localhost or ::1, and a method it cannot replace
stops the run before it starts. It sits in every session a test makes: first in one made from `default` or `ephemeral`,
after the protocol classes a test or the app sets (told apart by the bundle each comes from, so an `@objc(Name)` stub
keeps its place), before the system's, and registered for `URLSession.shared`. A refused request fails with
`notConnectedToInternet` and records an issue naming the test whose session asked, carried as the `X-Windmill-Test`
header every such session adds. The issue is recorded on the URL loading system's thread: XCTest fails the test itself,
while Swift Testing can only file an issue for the test whose task records it, so it shows as `Test «unknown»`, the test
passes, and the run fails with the test named in the issue. A background session's requests leave from the system's
daemon, which no protocol class sees: the guard cannot hold them, so a test makes none. Settings come from a bundle
every caller names (`AppSettings(bundle:)`): the app's own in the app, `Bundle.tests` in a test, whose Info names no
server, so a test that needs one names a loopback origin (`-server http://127.0.0.1:1`, or the offline fixture's
`http://127.0.0.1:9`). `LoopbackGuardTests` pins the guard.

Run the `WindmillTests` scheme tests for deterministic domain and lineage flows, and
`WindmillUITests` for the native sheet/keyboard round trip. An expectation compares small values — a code, a flag, a
count, a string — never a model, conversation, engine or store: a failing `#expect` describes every value it captured
in full, and one such failure grew `xcodebuild` past 45 GB. `Tests/TestMirrors.swift` reflects the app's models as their
type's name, so a failure that does capture one stays small. All product persistence is in the engine's
protected Application Support directory. `JournalDomain` owns writing and first-run state.
The journal geometry and echo flows use `-journal-layout-test` on Debug simulators to read selection, focus and text,
ink visibility, and UIKit's caret and last-line rectangles in window coordinates, through the editor's accessibility value.

A journal day exists only while its body contains writing. Whitespace and ratings alone do not count;
clearing the body removes the day from journal reads and exports. Synchronization retains empty
version markers to keep older offline writing from returning.
Native editing writes today's page only; past days are read-only. While today is on the screen, a tap on the canvas
outside the earlier pages opens the keyboard with the caret at the end; with words selected on an earlier page the tap
lets go of them instead (`JournalScreen.writeOnTheCanvas`, `PageSelection`), and once an earlier page fills the screen
only Write writes. The canvas is two views, one under the other (`JournalScreen.journal`): the earlier pages
(`EarlierPages`), in a lazy stack of their own that mounts only those near the screen, and today's (`TodayPage`), always
mounted, which alone reads what is written on it, so a letter draws today's page and no other.
`JournalModel.earlierPages` changes only where an earlier page does. `JournalScreen.bring` glides to a page that is laid
out: today's, always, and an earlier one once it is mounted. An echo's way and the trail's back are
`JournalScreen.follow` (`JournalEchoWay.swift`), which glides there too, but reaches a page far from the screen without
motion: the lazy stack does not know the heights of pages it has not mounted, so the canvas goes from the page nearest to
the goal, a step a frame, until the goal is mounted and the canvas rests, a finger takes the canvas, or sixty steps are
done. The lazy stack stands from iOS 27 on (`EarlierPages.mountsOnlyNearby`); below it every page is mounted, so
`follow` always glides. Words selected on an earlier page are let go once it is far from the screen. Holding an earlier
page's date opens its menu (`JournalPageMenu`): Copy, and Delete Page, which asks
once above the date, naming the day, and removes the page whole with no Undo (`DeletePage`); VoiceOver has both as the
date's actions. A delete the phone's store does not take leaves the page and says so in the room's band. The body
reserves at least three lines at the current text size. An empty, unfocused page shows a still lamp caret.
The iOS journal draws no mood or energy:
no scale rows and no ratings on earlier pages; the stored values, the domain and sync keep them, and
the Keep offer follows the first kept page. The room (`JournalScreen`, Journal · iOS 05) is one
`NavigationStack` with no tab bar: Talk and Write stand at the trailing end of the system's bottom bar, in one glass
capsule on iOS 26 and the classic bar on iOS 18, Write disabled during read-only transitions, account sheets and while Talk
holds the page. iOS 18's bar stands its buttons anew as an item joins them, so there the Talk line has its place from the
start and a hold on Talk keeps its finger (`JournalBar`). The room menu, the top bar's one item, leaves while the person
writes or a take runs and comes back after (`JournalScreen.wordsGoIn`); the bar itself stays, empty, so the foot of the page stands still. From anywhere in the canvas Write brings today into view and opens the keyboard at its end. Search (05.7P)
is not built. The room counts no words and draws no saved state: while saving works nothing
shows. While writing, the keyboard's own bar, UIKit's toolbar since SwiftUI's keyboard toolbar never
reaches the UIKit editor, holds Done alone, trailing. A save the phone could not make says so in ink
under the page with its cloud symbol, and a borderless *Try again* while the writing waits unsaved. A save (`SavePage`)
names the page as the editor holds it and the page it was typed over, and writes what differs: the ratings another surface
set and a `spoken` source stay, and words that came to the page meanwhile, from another device or under this one's hand,
are joined, none lost (engine §6.11). A page emptied of words is removed whole; one the phone had not read is left alone.
The editor takes the page the store holds whenever nothing typed is unsaved (`JournalModel.refresh`), the caret keeping
its place in the text, so no save goes over a page that is not on the screen. The text view tells each change with the
text it held before it (`JournalBodyText.didType`): where that is not the page's, as before it has drawn a page that
came, the change is an edit of the words it shows, which join the page once. Words an input method still holds marked
count as typing unsaved (`JournalModel.typingUnsaved`), though a save has taken them as they stood: the page waits until
they are finished. A page that turns read-only while it is written on keeps its keyboard through SwiftUI's update and
resigns in the turn after it (`JournalBodyText.updateUIView`), since inside the update the keyboard's leaving can loop
SwiftUI's graph for good. A page the account refused stands in the editor with its words, the room says it is not backed up, and
the next save carries them (`JournalRoom.Day.refusals`); a save of words the phone's own page draws already leaves them to
the one after it (`PageEdit.isDrawn(in:)`), since the engine sends none of what it draws. A page over its limit is not saved, and the room says to shorten
it: *This page is full. Shorten it to save what you typed.*
An echo sheet up when an account sheet is asked for steps aside first (`AppModel.roomSheetUp`), since one
presenter holds one sheet.
The room seat (`RoomMenu`) is the room's symbol, heard by the room's name: a native menu of the three rooms (`AppModel.Room`),
Journal · Gym · Roadmap, with the current room checked, then a divider and You, which opens the account sheet. While syncing
waits on the person, to sign in again or to update Windmill (`AppModel.syncingPaused`), You carries *Syncing paused* under its
name. The menu waits while an account changes or finishes signing in (`AppModel.editorReadOnly`), and You also while the gym's
replica changes hands (`GymModel.accountTransition`). The last room persists across launches. The
introduction opens the first plain launch on which this install has not presented it, whatever the phone holds, and is
marked `windmillIntroductionPresented` as it opens (`OnboardingLaunch`). The `windmillIntroductionShown` an
updated install can carry does not say the introduction was presented and is not read, so that install presents once. A door
is a link, a user activity, one of Windmill's quick actions or an intent that brings Windmill forward: Start workout from
Shortcuts or Siri, and the Control Center control or a Log set from outside when it opens the app. Each tells the launch as it
arrives (`OnboardingLaunch.doorOpened`). A door known before the launch decides, from what UIKit hands the connecting scene
(`QuickActionSceneDelegate`) or from a callback or an intent that ran first, opens with no introduction and leaves it to the
next plain launch. A door that opens while the introduction is up closes it and clears the mark, so the next plain launch
presents it again. The launch decides once for the process, and the replay from About Windmill never touches the mark. After
the introduction a phone holding work opens its room, and a phone holding nothing stands on Where to start?
(`WhereToStart.swift`, Shell
[`617:15499`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=617-15499)), which draws every room as an arched
stained-glass window, Roadmap, Journal and Gym from the left, each one button named by its room that opens the room
(`AppModel.openRoom`). `WhereToStart.Windows`
sizes the windows from the screen and the measured words: each stands by its left edge, 12 pt from the screen's sides
and 6 pt apart; a picture box gives up height to the words, cut top and bottom by each picture's own share; and the
three plates draw their words at one scale, the one that stands the widest inside its plate. Under the windows the
kept-work note and Sign in, the system's glass button, end the screen. Where the windows can't hold the words — at the
accessibility text sizes, where that scale would fall under four fifths, or where the screen leaves a picture under
three fifths of its height — each room is a row of a scrolling column, the introduction's round picture of the room
beside its name, and the rows draw their words at one scale too, the one that stands the widest whole on one line
(`WhereToStart.Rows`). Sign in then stands whole at the foot of the screen; the column ends in the kept-work note and
fades into the canvas above Sign in and at the status bar (`SoftEdge`). Sign in opens the account sheet as *Pick up
where you left off* (02b). After that
sign-in, *Bringing it back* (02c) counts each room's visible records as they land against the totals the account's
hello tallies by the same rule (`SignInRestore`), and opens the room the person last wrote to once its own records are
in; the other keeps arriving behind it. A lost connection or session opens that room at once, and so do ten seconds
in which nothing lands (a hung pull, a server backing off).
One hand-drawn Caveat ink note, *Just start typing* at the lit caret, appears automatically only on a true first Journal open. Previous Journal
visits, retained history and unreadable state suppress automatic presentation; restored sign-in
stays quiet. Writing or a tap lifts it, and so does a press of Talk that begins a take
that goes on to connect, which retires the placeholder as the first keystroke does (`JournalModel.liftFirstRunNotes`); a
press refused, or one the take ends at once, retires nothing, and the sign-in sheet a signed-out press opens lifts the
note as any sheet does. A placeholder that cannot retire is reported (`journal_choice`) and shows no line. While the note
stands, today sits higher, clear of the bottom bar (`JournalScreen.inkClearance`).
`journal-empty-later` and `journal-history` board fixtures seed past pages through
the journal actions; `journal-history-refused` leaves today's save refused as `JournalModel.save` does. A `-RM`
suffix exercises the journal's Reduce Motion scroll.
Focus and dismissal emit the bounded `first_run_choice` actions `write` and `done_writing` on the
`journal` screen, without page content. When the local day changes at
midnight or after a timezone change, what is typed is saved on the day it was typed, and today's page opens as the phone
holds it (`JournalModel.turnDay`); words an input method still holds stay until they are finished, and a save that failed
keeps its day on the screen until the person changes the page.

Startup reads the phone's stores and leaves room controls available while hello, sync and retained
session revocations run. First-pull status controls backup labels and first-run invitations, not
local editing. Account requests can be dismissed with Back, Close or Done; cancellation suppresses
late navigation, and a pending sign-in or adoption can be deferred while the phone remains usable. Adoption and
sign-out flush dirty writing and recount before completion. A paused session plainly shows that backup
is paused and offers email or Apple sign-in to the same account; reauthentication retains its replicas.
Delete account, from You signed in, confirms with the account's email, flushes and holds every
room and door as sign-out does, sends `DELETE /v1/me` naming the signed-in user id, then
discards this phone's copy and the account's Coach drafts; 27d waits for that discard, and Done returns
to You signed out. From the server's close, or a 401 after the confirm (which lands on You signed out),
the phone owes the discard: preferences keep `accountDiscardOwed`, the rooms stay held, and Try again or
the next launch, before any room opens, settles it. The `-delete-fixture held` and `offline` launch
arguments hold or refuse that request on the model server. Confirmed Keep and Discard sign-out revoke the captured bearer session. If offline, a separate
Keychain queue retains every revocation and retries on the next launch with network, when connectivity
returns, and at most once per 30 seconds while open. Cancel leaves the server session active.

Offline boundary observations:

| Boundary | UI behavior and limit |
|---|---|
| Startup hello and pending-session recovery | Local reads and ordinary launch controls do not wait for hello. The engine bounds hello at `REQUEST_TIMEOUT_MS`, skips a known missing path, and ignores late cancellation results. Pending account recovery can be deferred with Done. |
| Local journal, routines, sets, preferences and movement rename | Read and commit against the local replica. First-pull status describes incomplete history and backup confidence. Workout logging and restoration remain local during pending sign-in, including before Cancel sign-in. Adoption recounts any new work before completion. |
| Auth and Gym REST | No wait for connectivity; 8-second idle and 15-second total deadlines. Back, Close and Done cancel active auth work. Late responses cannot navigate or change the active account after cancellation. |
| Workout Finish | No wait, whatever the network: Finish saves the finish on the phone with its prediction, the receipt shows from it, and the engine sends `gym.finish` after every set logged before it. The receipt reads its review from the log on the phone, once the account's whole log is here. A finish the server refuses gives the workout back to logging and takes its receipt down. A finish queued without its prediction keeps Log set and Finish locked until the log answers it, and its receipt follows the confirmation. Unconfirmed sets on an already-synced workout remain editable. At accessibility text sizes a message above the rack wraps in a bounded band while Log set and Hide remain reachable. |
| Coach turns | Each model round is one call to the AI service under the round's own deadline. A stream that breaks is read again from the round's result, *Reconnecting…* showing until the service answers; a refusal the service lifts in moments is asked again within its window, and any other ends the turn with the boards' words. A pass door that fails behind a proxy is Coach not answering. Stop ends the turn stopped before its next round or call, with no connection needed; the round in flight finishes on the service. A turn keeps running under a background task while the system lends time. |
| Revocation and telemetry | Run independently of launch, room refresh and local sign-out. Offline events stay queued; repeated connection failures coalesce into one content-free state. |

The network-dependent native features are Coach, journal echoes, account authentication, sharing and
connected-log management. None blocks the local rooms: echoes show nothing extra offline, and the others
state their connection requirement.

Journal echoes live in `Sources/Journal/Echoes`. `JournalEchoView.swift` owns their presentation, as
Journal · iOS 02.3P–02.5P draw it: a lamp count, the stock bordered mini capsule at the end of a day's date line
with a 44 pt target, opens one stock sheet (`JournalEchoSheet`) at `.medium`, `.large` at accessibility sizes, with
`.height(140)`, `.medium` and `.large` detents and the page above readable and scrollable. The sheet draws no title,
and VoiceOver hears *From your journal* on its list. Each passage stands in ink under its date stamp, with no distance
from the page, by year at `.large`, with borderless *Useful* and *Not useful* in the sheet's foot. Useful marks
every passage the sheet holds; Not useful retires the page's echo. Close, a swipe down, the count again or the
keyboard closes it, and today's count does not draw while writing. A passage flies the canvas to its source with
highlighting and lowers the sheet to `.height(140)`: the source's stamp and a regular-glass *Back to tonight*, whose
menu holds the trail's days; back at tonight the sheet goes. The first echo an install receives heads its sheet
with one line, *Older lines that echo what you wrote today.*, once: closing the sheet ends it. Echoes ask for no
Windmill One: a signed-in account past the server's page floor sees them.
The model re-locates every full quotation in the phone's current pages before showing its count.
Shared journal vectors pin NFC-equivalent matching and UTF-16 anchors into the unchanged source;
equivalent edits retain an echo, while edits that remove its quotation retract it. The model
follows the server's 20-page floor and waiver, provenance and Useful state. The first-echo
line requires an explicit server flag; the current list route does not supply it.
Reads poll every 15 seconds only while the room is active. All reads and verdicts use the existing
REST echoes routes; writing continues through the sync engine. Offline, empty and failed reads
show no echo surface; a busy service (`503`) takes nothing away, and the next poll asks again. A
request ends after 30 seconds, since a list may wait ten for its turn at the service. Requests are
cancelled and old replies discarded across account or lifecycle changes. Verdict failures roll back
without a retry queue; opened signals never delay source navigation. HTTP caching is disabled.

The `journal-echoes` board fixture uses real journal actions with a deterministic echoes service;
`journal-echoes-first` carries the first-echo flag. `journal-echoes-AX3-RM` covers larger type and the
source-scroll Reduce Motion path, including Back to tonight. The source quote sits after 14 paragraphs;
the echo flows use the Debug simulator's UIKit quote rectangle to check that the exact passage reaches the
visible canvas centre above the lowered sheet and remains read-only. `JournalEchoFlowTests` walks the light flow;
the larger-type, Reduce Motion and canvas-end checks run in the opt-in `NightlyFlowTests`.

Journal's principles are in `docs/design/brand-foundations.md`; the room's boards are the Journal file
`pC6ciOUnfLmI42oMihd7l3`, iOS page `202:2`, sections 01 and 02 ([the flow index](../../../docs/index.md)).

Talk's microphone capture lives in `Sources/Journal/Talk` ([Journal Talk](../../../docs/foundation/journal-talk.md)
§5.2). `MicrophoneCapture` owns its take: it starts only in the foreground with the microphone granted, tells frames of
2,400 16-bit samples at 24 kHz mono in the order they are heard, and then one stop: its owner's (a stop, a reader that
stops reading, or the capture let go), the system taking the microphone for a call, an alarm or the assistant, the
microphone's device going, the app going into the background, or a failure. An app made inactive, under Control Centre
or in the App Switcher, keeps its take. At most 20 frames, two seconds, wait for their reader; the frame that finds them
waiting ends the take as an overflow, and an input silent for two seconds ends it as stalled. The session records in
category Record, mode Measurement, so the system adds no voice processing, automatic gain, noise suppression or echo
cancellation; Bluetooth earbuds worn are heard through their own microphone, and haptics still play. Starting a take
stops other apps' audio, and ending it tells them they may resume. `FrameConverter` mixes the input's channels to one and
converts any rate. A frame is held only until its reader takes it, and the samples short of a frame are dropped when the
capture ends. The microphone is asked for through `AVAudioApplication`, with the purpose the owner approved for Talk,
kept in `project.yml` and `Resources/InfoPlist.xcstrings` like the app's name. Only the driver below starts a capture.
The app declares no audio background mode, and a unit test holds that.

`TalkAccess` (`Sources/Journal/Talk/TalkAccess.swift`) is the check a press of Talk runs (§4): before the microphone
opens on a slow press, and while it keeps what it hears on a quick one (D-7). Signed out, with a session the server refused, or offline, it reads nothing. Otherwise it first waits until a pull since the app started has brought the journal's scope to its head
(`SyncEngine.pulledSinceStart`, §5.1 step 1), looking again every 100 ms on the driver's monotonic clock, so a page
another device wrote is the take's head. At each look the session gone or refused is signed out and the connection lost
is offline; no such pull within `OPEN_WAIT` (15 s) of the press, however often the check starts over, is offline too,
and it has read nothing. While it waits a slow press shows connecting and a quick one listens; a quick open whose take's
wait for `started`, `BRIDGE_WAIT` (10 s) from the touch, runs out first is offline, its check let go
(`waitsForPull`). Then it reads Windmill One from
`GET /v1/subscription` through `SubscriptionREST` (`Sources/Subscription.swift`, which names no product and refuses
redirects) and the allowance under Talk's use `journal.talk` from the AI service, both at once; the subscription's read
ends by its 10-second deadline and the allowance's, its pass included, is given up after 10 seconds. It answers nil, a
take may open, or the first `TalkRefusal` that holds, told as `journal_talk_refused`. Each press first drops the pass the
client keeps (`ServiceAiClient.forgetPass()`), so its allowance is read under the plan the account holds now, as after a
purchase. With both answers in and the connection gone, it is offline. A cancelled press tells nothing. A refused microphone
is the last row, and the microphone is asked for only once no row has held. Answers read while the account or seat
changed, or the session changed during the system's prompt, start it over once, and a second time it is busy; a check
under another account than the last one's first tells the client its seat changed. Presses made while a check runs share
it. Its pass is fetched with the session of the account signed in and no installation credential. A check whose two
reads both answered for the session's account keeps what they found (`TalkAccess.Standing`): the account, and whether it
holds Windmill One with Talk funded and the allowance not used up. Talk keeps it through a port, `TalkStandings`, which
the app implements over its preferences outside `Journal/Talk` (`TalkStandingPreferences`, key `journalTalkStanding`, in
`Sources/Journal/JournalModel.swift`), so no file of Talk names a store; the app forgets it at a change of seat
(`AppModel.beforeAccountChange`) and when the account leaves the phone (`forgetAccount`). The next press opens quick
(`opensQuick()`) only where that standing is the signed-in account's and found Talk funded, the session is not paused,
the microphone is already allowed and the app is connected; a check that finds otherwise, a take the live door ends with
`funding_required` or `subject_exhausted`, or another account signed in, makes the next press slow. The standing names no
amount, date or code, and every `journal_talk_refused` says whether the microphone had opened at the touch (`open`).
While the system asks for the microphone, `asksForMicrophone` is true, which tells the room the question took the finger.
`TalkAccess.make(runtime:telemetry:standings:microphone:transport:clock:)` composes it from the runtime, and
`TalkRefusal(firstFailure:allowance:)` reads a take refused as it opens; the driver calls both.

`TalkDriver` (`Sources/Journal/Talk/TalkDriver.swift`) runs a take (§5) for the room's screen to draw. A press has the
room hand its page over, its typing saved, and runs the check, and answers its task for whoever waits on it. A slow
press opens its take once the check passes; a quick one steps `listen` at the touch, so its microphone opens at once
and the frames it hears are kept, and its take hears the check's answer as `checked`: a pass opens the live door and
the kept frames are sent first once it says `started`, a refusal drops them unsent. A quick take ended before its check
answered lets the check go, and a quick press whose microphone does not open ends as a capture failure, reading no
check. A slow press let go by Stop or a lift while its check runs opens nothing and is told as `journal_talk_cancelled`.
A second press during a check joins it, a
press while a take runs or still ends does nothing, one whose session went once its check passed is signed out, and one
whose read of the store fails is busy. The app leaving, a change of seat and a driver let go each let the press in flight
go, so it opens nothing and the next press runs its own check; the check holds no driver, so a screen that taps and lets
go keeps nothing alive. Each input, the person's, the microphone's, the live door's, a result read's or its one timer's,
goes to the journal domain's `Talk` with the page and the mark as the store holds them, and each step is carried out whole
before the next: its saves through the runner until one does not commit, then its frames on the current session's
connection, then its orders to open or close the microphone and to open, close or read a session, and then, where a save
did not commit, the store's word on it, `unsaved` over the page and the mark as the store now holds them, carried out
the same way. A press whose read of the store fails is not stepped; the store's word, and any other input
of a running take, are stepped over the page as last read, which a step's one save that did not commit leaves the store
as. A take is timed on the store's clock read at its press and run on by
a monotonic clock, and each input is stepped at the later of that clock and the store's: a clock stepped back cannot
stretch a take, and one stepped on ends it inside the store's day. Each step is given the offset of the store's own zone
at its instant, the runtime's `DeviceZone` (`TimeZone.autoupdatingCurrent`), so a take keeps to the day the journal dates
its saves by. `timeChanged()`, which `make` subscribes to the system's zone and significant time changes for as long as
the driver is held, steps a running take, or an ended one whose words are on today's page, at once: a take that left
its day ends there, and the words of a day gone by are no longer lit. It holds a frame's bytes from capture until sent,
`BRIDGE_WAIT` of them at most, a quick open's before
the first `started` and a bridge's after it, keeps the screen awake while a take runs (R-11), holds background time while a take that
left the foreground ends (R-5), and forgets the take at a change of seat; let go, it closes everything it holds and lets
the screen sleep.

What it publishes, for the screen: `phase` and `page`, the acting part's, the page with the words not yet saved as
`unsettled` and the take's own words as `passage`, which the screen lights; `microphoneOpen`, since when
(`listeningSince`, which the take's time counts from) and `trace`, the energies of the frames it heard last, newest last;
`refusal`, why the last press opened no take or the door refused one; `ended`, how the last take ended and whether its
first session said `started`; `endedWhy`, the row of §4 its code reads as, with the date its allowance
gives, none for a code no row names, and for a take the door refused the refusal it published; `stop`, the capture's stop
where the microphone or the capture ended it; `addedWords`, whether the words the take added are on today's page, which is
where the logic would offer an Undo, one the iPhone does not have (journal-talk.md R-25); `mustEndBy`; `checking`;
`pressed`, tap, hold or lock as the room's finger made the press (D-6), which the
take's end tells; `felt`, each step the screen plays as a haptic (`TalkFeel`); and `now()`, the take's clock while one runs and the store's otherwise. A
`refusal` is what the last press said and wins over an earlier take's `ended`. `endedWhy` speaks for a take that ended
`refused` or `service`; for a failed bridge the sentence comes from the end's cause. `mustEndBy` and `addedWords` are
read from every step, since a step by a new offset can bring the end nearer or leave the words on a day gone by.
`page` is `Equatable`, so a step that shows the same page notifies nothing.
`TalkDriver.make(runtime:telemetry:standings:room:transport:)` composes it from the runtime in its room (`TalkRoom`, which the
journal room is), its `transport` the place for `PlayedTalkService` (Debug, simulator), which plays the AI service's
doors for tests.

The journal room runs Talk from Journal · iOS 03T, "Talk you can see" ([the design](../../../docs/design/ios/journal-talk.md)).
`AppModel` builds one driver where the build has a server, files `journal-talk-access` unexpected where it cannot compose
one (that build has no Talk button), tells it when the app leaves the foreground, and tells the room before every account
change and again once that change has finished, failed or been called off (`JournalModel.talkSeatSettled`): in between
the driver begins nothing, neither a press nor a recovery. The driver holds its room weakly and asks it three things
(`TalkRoom`). Its hand-over is the room's (`JournalModel.handOverToTalk`): the editor lets go of the keyboard, typing
that waits unsaved is saved, and the page is Talk's (`pageHold`) until the press is answered or its take has ended and a
read of the page Talk left has succeeded. That read takes the page whatever the editor was doing, since nothing can be
typed meanwhile; one that fails keeps the page Talk's (`PageHold.unread`), shows the room's failed read, files
`journal-talk-hand-back` once, and the poll reads again, so the room's own save, which writes the document whole, never
writes the page from before a take. While that read has failed Talk takes no press, and the hand-over refuses one
(`pageUnread`); once `PageHold.unreadableAfter` (3) reads in a row have failed the store stays unreadable
(`storeUnreadable`, journal-talk.md R-23) and the room's line becomes *Your words are saved. To write, close Windmill and
open it again.* until a read succeeds or the app starts again. Leaving the foreground saves nothing under the hold, and a
room opened over a store it still cannot read takes no typing until a read succeeds (`pageNeverRead`). While Talk holds the page the editor takes no typing and
today is drawn from what Talk shows (`JournalModel.drawnToday`): unsettled words in ink-dim, dotted underneath under
Differentiate Without Colour, settling to ink in a 200 ms fade unless motion is reduced, and hidden from VoiceOver, which
reads the settled words. The room follows whether Talk runs, not each word: it reads the page when Talk lets go
and at a change of seat, the last before the account changes. Talk listens only while its Stop is on screen
(R-15): another room, the welcome or the
arrival in the room's place, or the account sheet or one of the room's own sheets over it, ends a take as Stop does,
and leaving the room takes the band and the light on the take's words with it.
The model holds the rules the screen reads: the page drawn and
its lit passage, the Talk line (`talkLine`), whether the editor takes typing (`editorEditable`) and whether Talk takes a
press (`talkPressable`), which Magic Tap asks too. Write tonight, the home screen's action, opens the keyboard only where
the room is `writable`. The bar (`JournalBar`, in `JournalScreen.swift`) holds Talk beside Write (`TalkKey`); from the
press until the last words settle the Talk line (`TakeState`) opens at its leading edge, a `ToolbarItem` as wide as the
row allows, and once no finger holds Talk, or its hold locked, the trailing end holds Stop alone (`TakeStop`,
`stopShown`); while a take ends, Talk and Write, disabled. Before iOS 26 the bar is the classic one, and at the
accessibility sizes the line stands in a glass pill above the bar and Talk takes a tap alone. The Talk line holds
`mic.fill` in the lamp, the level (`TakeLevel`, a trace of `trace`, still under Reduce Motion and ink-dim during a
bridge) and the time from the microphone's opening on a timeline of its own, the time left in the last minute; while the
microphone is closed, the spinner alone. Its state is VoiceOver's label and is never drawn (R-19). Talk's finger
(`TalkFinger`, `Sources/Journal/Talk/TalkPress.swift`) presses at the touch, a `DragGesture` from zero distance: a finger
still down at `holdMin` makes the press a hold and raises the lock (`TalkLock`, over the room, placed by Talk's frame),
a rise of `lockTravel` locks it, and a lift ends an unlocked hold as Stop does (`JournalModel.liftTalkFinger`). Stop
takes Talk's place once a hold locks, so the key lets its finger go as it leaves. A touch the system takes ends the take
as a lift would (`talkFingerTaken`), but for the system's question on the microphone, after which a hold goes on as a
tapped take, told as a tap. VoiceOver, Switch Control and Magic Tap press as a tap. The band (`TalkBand`,
`Sources/Journal/Talk/TalkWords.swift`, which holds every
sentence of the design's tables) says why the last press could not start, which wins over an earlier take's end, and why a
take ended by itself; the words a take added are lit in lamp-soft behind their lines, under the band or, after the person's
own Stop, with nothing said (`TalkAnswer`). The band leaves by its control, a swipe, Talk,
Write, leaving the room or a new day, which keeps only the band of a take the day's end itself ended, and runs no timer;
its Update and Open Settings are told as `journal_talk_band`. Signed out, a press opens the Shell's sign-in door
with Talk's reason (`AppModel.RoomSignIn.talk`), and a sign-in from it presses again. Without Windmill One a press
opens the store door, the Windmill One screen, once the finger lifts where the room `canBuyWindmillOne` (`TalkLift.windmillOne`,
which the driver decides as it publishes the refusal, so the band and the haptic agree; a door the app keeps shut at the
lift hands the band back, `doorStayedShut`), and otherwise the band says *Talk is part of Windmill One.* with the dismiss
(`TalkBand.refused`, R-13). Each press forgets what the last one met, so a press let go opens no door. Magic Tap starts and
ends a take, the band's sentence is announced once it stands, and the take's haptics play as the design's table names
them: an impact for the press, the microphone opening, the lock and the person's end, a warning for a take that ended
by itself and an error for a refusal, none for one a door answers. The
screen is kept awake through `ScreenAwake.app`, the app's one hold on it, which the workout screen holds too.

A mark a take left standing, by an app ended during it or a take that ended with a lost session's result still to come,
is recovered (§5.6) through the driver's `recover()`. The room gives that word (`JournalModel.recoverTalk`) when it
opens and at every poll of the app's (`AppModel.poll`), which runs at launch, at each return to the foreground and at
each change the sync engine reports, a pull landing among them; never while a press is being checked or a take runs or
still ends, nor while the room is held (`editorReadOnly`, as for an account change or an owed discard), the hold a press
answers to as well. The driver gives it itself after a step that ended a take with its mark standing (`recoversEndedTakes`,
which the shared stories' replay turns off, as they feed `recover` themselves). It begins a recovery only signed in
with a session the server takes, with no press, take or recovery under way, over the journal's scope pulled whole since
the app started, the seat last changed and the app last came back to the foreground (`SyncEngine.pulledSinceStart`,
§5.6), and a mark
standing, so a launch with no mark tells nothing; the account is asked for last, and the recovery reads under its seat. A recovery's steps are
carried out as a take's are: its result reads, its saves with the store's word after one that did not commit, its timer
for `RESULT_POLL` and `RECOVER_FOR`, the store zone's offset, and `timeChanged()`. It opens no door and no microphone,
keeps the screen awake for nothing and asks for no background time; the app leaving changes nothing of it, a read in
flight answering or failing on the return. A press that ends it lets its reads go, and so does its own end. It
takes no hold of the page, and a session's answer is stepped over the page as the editor has it saved (R-16): before it,
the room saves typing that waits unsaved (`JournalModel.saveTypingBeforeTalk`), as at a press but taking no hold and
leaving the keyboard alone, so typing wins; where that save does not commit the answer is fed as a read that failed and
read again `RESULT_POLL` later, as is an answer whose step could not read the store, a wake whose read failed being
stepped over the page last read. Each of its writes of the page that committed is read into the editor in the same turn
(`JournalModel.readPageTalkWrote`), whatever the editor's focus, and the editor keeps the caret's place in the text,
on a character's edge (`JournalBodyText.Coordinator.keptSelection`). Nothing is said of a recovery: no band, no line, no haptic.

The `journal-talk-<script>` boards (`TalkFixture`, Debug simulator) sign in on the model server, all but `signed-out`;
write the design's Thursday, Friday and Saturday pages; and give the room's driver the played AI service, subscription and
microphone, so a press of Talk plays the script by its name: `listening`, `words`, `connecting`, `last-minute`, `limit`,
`midnight`, `microphone-taken`, `microphone-gone`, `capture-failed`, `idle`, `allowance-cut`, `funding-cut`,
`paused-cut`, `unnamed-cut`, `busy-failed`, `bridge`, `bridge-failed` and `page-full` play a take; `finishing` plays
`words` with the service twelve seconds settling the take's end, so a test reads the screen while a take ends;
`offline`, `update`, `no-windmill-one`, `unfunded`, `allowance-used`, `microphone-off`, `page-full-press` and
`day-end-press` answer the press;
`another-request`, `busy`, `off` and `defect` are the door's first failure; `microphone-ask` asks the system for the
microphone; `signed-out` opens the sign-in door and, signed in, plays `words`. `-DWC` and `-RM` at a board's end draw
unsettled words as Differentiate Without Colour and Reduce Motion do. The take's clock skips ahead for `last-minute`,
`limit` and `midnight`, and `midnight` and `day-end-press` read the store's moment as 90 and 10 seconds before the day's
end. Wherever the app runs on the model server, the driver it composes talks to a played AI service
(`TalkFixture.transport`), and a board whose take speaks, launched again with `-restore-board` after the app was ended
during that take, answers the take's first session with its settled words a moment after launch, so its mark is seen
recovered. A Talk board's model server is kept across that launch (`model-server.json`), as a real server outlives the
app, so the launch again pulls the journal whole before the recovery begins (§5.6). `JournalTalkFlowTests` walks a take to words on the page and Stop, the bar after it with no
Undo, a refusal, the sign-in door from Talk, the
app leaving during a take, a take the app was ended during recovered once it is launched again, and the largest text; `JournalTalkCaptures` takes every board's state.
A UI test asserts final states or states that stand until it acts, and a window a fixture holds open for the test is at
least ten seconds, since one read of the screen can take four on the runner.

Text is set in the system face, SF: every number gym shows takes its monospaced digits, and only code and keys take
SF Mono. The one bundled face is [Caveat](https://github.com/google/fonts/tree/main/ofl/caveat), regular, for the
journal's ink notes, from its official OFL source with its licence beside it. The room colour roles (one
asset catalogue, one palette enum per room), the named type roles, the spacing scale and the room-neutral controls
(the reach band and its primary, the transient, the bar's tint, the soft edge, the door chevron) live in
`Sources/Theme/`, which the Live Activity extension compiles too; the colour values follow
[the iOS colour roles](../../../docs/design/ios/ios-redesign.md) and, for roadmap,
[Roadmap · iOS](../../../docs/design/ios/roadmap.md), which `Tools/tests/test_theme_assets.py`
checks against the asset catalogue. The first run keeps its pictures, the introduction's four round ones and
Where to start?'s three window cuts of the same scenes, and their lead rim's colour under `onboarding/` in
`Resources/Assets.xcassets`.
The [six-flow Gym handoff](../../../docs/engineering/ios-gym-ui-flows.md) records approved designs,
accepted runtime captures, scoped verification results and remaining performance/coverage limits.
`python3 Tools/check_theme_literals.py` rejects, outside `Sources/Theme/` in the app, widget and
Activity shared sources, numeric and hex colour construction, system named colours, the asset accent
colour, UIKit semantic and label colours, the system's label hierarchy (`.primary` to `.quinary`,
`.placeholder`, `.separator`), asset colour lookups by string and appearance branches between colours.
A fade is a role, so everywhere but `Sources/Theme/Palettes.swift`, `Sources/Theme/` included, it also
rejects `opacity` or `withAlphaComponent` on a palette role, a `Color(…)` or a
local colour alias, `.mix(with:by:)`, a hierarchical level, bare or after `.tint`, `.foreground`, a role or
an alias, and a view `opacity` with a constant other than 0 or 1. Its allowlist names each remaining exception
and why, the check prints every allowed line with its reason, and an entry that no longer matches fails
the check. Project generation and both target builds run the check;
`python3 -m unittest discover -s Tools/tests -v` includes its rejection cases.

Every `@Observable` class of the app and of the sync engine tells its readers of a change once it is stored, through
`SyncObservation`'s `DidSetRegistrar`: its body opens with
`@ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()`. `python3 Tools/check_observed_models.py`,
which the app's build runs, names each class without that line.

Telemetry uses Sentry Cocoa for failures and first-party `/v1/events` for product events. Debug
telemetry is off unless `WM_DEBUG_TELEMETRY=YES` is supplied; simulator verification can use
`-telemetry -sentry-dsn http://ios@127.0.0.1:8091/42`. Release builds require `IOS_SENTRY_DSN`.
See [iOS observability](../../../docs/IOS_OBSERVABILITY.md) for the complete event allowlist,
privacy rules, queue behavior and release verification. Subscription boundaries report technical failures to Sentry under
static operations `subscription.storekit` (`failure_kind`: `storekit`, `unverified`), `subscription.read` and
`subscription.claim` (`route`: `/v1/subscription`, reporting 5xx/transport/decode and verified-transaction 400
`invalid_transaction`, never 409 `bound_to_another_account`, 401 or 429) and emit allowlisted product events
`subscription_buy_shown`, `subscription_purchase_started`, `subscription_purchase_completed`, `subscription_purchase_cancelled`,
`subscription_purchase_failed`, `subscription_claim_accepted`, `subscription_claim_refused`, `subscription_claim_retry`,
`subscription_restore_started`, `subscription_restore_completed` and `subscription_manage_opened` with bounded snake_case
labels only (never JWS payloads,
transaction IDs, subscription IDs, account hints, tokens or emails). CI uses `python3 Tools/generate_project.py`
with a nonproduction DSN. [TestFlight releases](#testflight-releases) use the manual GitHub Actions pipeline.

The UI test bundle presses Home and activates SpringBoard, waiting for its event loop and animations
to become idle. It requires the foreground Home screen and a hittable Safari icon before any test
begins. A failed preflight stops the bundle before an app launch. Launches with `-model-server`, a board or a scenario
run without UIKit animations: an open iOS 26 menu never lets them settle, so XCTest would wait out its idle timeout
after every menu tap.

A flow never uses `XCTExpectFailure`. Every flow class stops at its first failure (`continueAfterFailure = false`), and
there an expected one ends the test on the spot too, while the log and so the result check count the test as passed.

The Live Activity UI test waits for published Island content and presses SpringBoard's Activity
container to expand it. To check its minimal layout too, `WM_ACTIVITY_RENDER_MEDIA` can point to a local
audio page whose Play QA tone button changes to QA tone is playing after playback starts. Audio must
continue while Safari is backgrounded. The test finishes the workout and verifies that the Activity
disappears after logging from the Island.

`NightlyFlowTests` holds the slow end-to-end checks a daily run is enough for: the workout control in Control
Center, the Home Screen's quick actions from the background and from a cold start, the doors from outside that the
introduction gives way to (a Live Activity's body after its Log set woke the app, a quick action over the introduction, the
Start workout shortcut and the control), the journal's Write and Done geometry (Reduce Motion and the largest text
included), echoes at accessible text, and the introduction at the accessibility sizes. `GymNightlyFlowTests` holds the
gym's layout checks at the screen's edges: the log's end clear
of the tab bar and the accessory, and the conversation's end clear of the composer, after a pushed screen pops or a bounce brings the bar back. XCTest
skips both classes unless the test runner sees `WM_NIGHTLY_UI=1` (`TEST_RUNNER_WM_NIGHTLY_UI=1` when invoking
xcodebuild); [iOS nightly](../../../.github/workflows/ios-nightly.yml) runs them once a day.

## Localization

The app and its Live Activity extension speak English and seven more languages: German (`de`), Spanish (`es`), French
(`fr`), Brazilian Portuguese (`pt-BR`), Russian (`ru`), Bengali (`bn`) and Indonesian (`id`). `CFBundleLocalizations` in
`project.yml` declares the eight for both bundles, and iOS picks the app's language from them: the first of the person's
languages the app ships, matched by language — `de-AT` reads German, `pt-PT` Brazilian Portuguese, `in` Indonesian —
else English (`Tests/Theme/AppLocaleTests.swift`). Copy reads from String Catalogs, every string in all eight languages;
the App Shortcut phrases alone stay in code and in English, since Siri's phrases localize through an
`AppShortcuts.xcstrings`, which the app does not have. What the server sends stays as it comes. The gym draws its
numbers and words — loads, schemes, units, *max*, *last*, *open*, *Free workout*, how long ago — through `GymReadout`
(`Sources/Gym/Components/GymFormat.swift`), which reads in English exactly as GymDomain's `Readout`, the shared vectors'
English, and in every other language as that language writes them. A line of a proposal comes from the domain as values, and
`ChangeField` words it; the English the shared vectors read of it is `package`, which the app cannot see. What Coach did
with an ability is `GymAbilityName.words`, a switch over the names the catalog generates, so a new ability does not build
until it has words; the catalog's phrase is the model's. The other display strings the domains produce stay as they come.
Each bundle has two catalogs: `Resources/Localizable.xcstrings` and `Resources/InfoPlist.xcstrings` for the app,
`WorkoutActivityWidget/Localizable.xcstrings` and `WorkoutActivityWidget/InfoPlist.xcstrings` for the extension.
`WorkoutActivityShared/` and `Sources/Theme/` compile into both bundles, so their strings stand in both catalogs. A key
is its English text. An `InfoPlist.xcstrings` entry is kept by hand under the Info.plist key it localizes: the name under
the icon, `CFBundleDisplayName`, and any `…UsageDescription` the app adds.

**The formatting locale.** `Locale.app` (`Sources/Theme/AppLocale.swift`) is the locale every number, date, time, list,
duration and plural is written in: the app's language, with the phone's region, clock, first weekday, units and calendar
when the person reads that language, and the language's own conventions when the app fell back to English. Its digits
are Latin in every language, Bengali included. `Locale.current` is no stand-in: it keeps the phone's region and digits
whatever language the app fell back to. `Locale.app` is read anew each time, and the scene's root sets it again when the
phone's region or clock changes. The root sets it as SwiftUI's `\.locale`, with its calendar as `\.calendar`, and so
does each view that hosts itself outside the scene — a workout page in its pager, each Live Activity region — so a
`Text` interpolation, a `DatePicker` and a chart format in it. Code that formats a value passes it:
`.formatted(… .locale(.app))`, a date's `.app()` style (`Date.FormatStyle(locale:)` alone keeps the phone's calendar),
a `DateFormatter`'s `locale` and `calendar`, a duration's `.time(pattern:)` or `.units(…)`, and `uppercased(with: .app)`
for copy set in capitals. A date set in a fixed design, the journal's *WED 23 SEP*, takes its order from a catalog
message and its names from the formatter; a date that starts its line starts with the capital its language gives a
sentence's start (`GymDate.heading`), *Mer. 28 oct.* in French. Counts are grouped as the locale groups them, *1,234
sets*; loads and weights never are, *12500 kg*. A clock, *2:14*, is a duration the locale writes, *2.14* in
Indonesian, never joined by hand.

**Number entry.** A field where a person types a number — a load, a weigh-in, a sign-in code — reads it with
`TypedNumber` (`Sources/Theme/AppLocale.swift`): the decimal digits of any script, with the point, the comma, the Arabic
separator or the locale's as the decimal mark, so *72,5* reads as 72.5 and never as 72. A field shows the number it holds
in the locale's separator (`TypedNumber.typed`), *72,5* in German; the system's decimal pad shows the phone's.

A new string follows these rules:

- `Text`, `Button`, `Label`, `navigationTitle`, `alert` and the accessibility modifiers given a literal already
  localize it. A parameter or property that only ever holds literals and that only a view draws is a
  `LocalizedStringResource`, drawn with `Text(resource)`: `sheetCommit("Save", …)`, an onboarding page's title. Copy
  decided in a model or a helper, or held as a `String` — a message a model raises, a refusal's sentence, a value an
  alert, UIKit, ActivityKit or a test reads — is `String(localized: "…")`, resolved where it is decided. User content
  and what the server sends are shown as they are, never looked up.
- A message interpolates only a `String` or an `Int`. A `Double`, a `Date` or a measurement is formatted first with the
  formatter the screen already uses, and that `String` is interpolated: an interpolated `Double` renders through
  `%lf`, *2.500000*. A `String(localized:)` that interpolates an `Int` passes `locale: .app`: the locale writes the
  number and picks its plural form, and the current one would pick the phone's, *1 sets* on a Japanese phone. A SwiftUI
  literal that interpolates an `Int` — `Text("\(count)")`, `Section("Set \(index + 1)")`, an accessibility label —
  formats in the view's locale, `Locale.app`.
- A sentence is one message with placeholders, never joined from fragments. A word set in its own style is a `Text`
  interpolated into the whole message: `Text("\(Text("Build").fontWeight(.semibold)) — a program from a screenshot or
  your own words.")`. A count that changes its words is one `%lld` message with a plural variation in the catalog, and
  English's `one` and `other` must read as the app reads for every count it can receive. A plural variation shows its
  number; words that follow a count the text does not show, *it* or *them*, are two whole messages chosen by
  `count == 1`.
- A `comment:` says what the English alone leaves unclear: a word with more than one reading, the term a placeholder
  stands for, a fragment such as *since %@*. Where the call takes no comment — a `Section`, a `LabeledContent`, a
  picker's title, an App Intent's parameter — the comment is written in the catalog, where the sync keeps it. A word
  with two senses gets an explicit key for one of them, its English as the default value:
  `String(localized: "connected-tool.write", defaultValue: "Write", comment: …)` stands beside the verb `Write`.
- A key that holds no word is not for translators, and the catalog tool marks it `"shouldTranslate" : false`: a
  placeholder, digits or a mark alone, and joins by space, middle dot, dash, bullet, slash or ×. Joins by comma, colon or
  full stop are translatable, since their punctuation varies by language.
- A counted thing of the gym, *3 sets* or *1 routine*, is `GymCount.of(_:_:)` in
  `Sources/Gym/Components/GymFormat.swift`, one plural message per noun. The sign-in question writes its counts out
  itself, with the same messages, so the catalog holds each once.

Then regenerate the catalogs, give each new string its translation in every language, and commit them:

```sh
python3 Tools/generate_project.py
python3 Tools/string_catalogs.py
```

A translation stands in the catalog under its language's code with `"state" : "translated"`, in Xcode's catalog editor
or in the JSON. It keeps the English's placeholders, reordered only by position (`%1$@`, `%2$lld`). A plural gives every
form its language picks — `de` and `bn` one and other; `es`, `fr` and `pt-BR` one, many and other; `ru` one, few, many and
other; `id` other — each showing its number, except a *one* that only ever means 1, in German and Spanish. A
substitution's forms do the same with `%arg`.

The tool builds the app in Release for the simulator, in the DerivedData folder Xcode keeps for the project, where
`SWIFT_EMIT_LOC_STRINGS` has the compiler record every localized string in a `.stringsdata` file. It syncs each
bundle's `Localizable.xcstrings` with `xcstringstool` from the files of the sources its target compiles: a new string
arrives, a string no source names leaves, plural variations and comments stay, and a key without a word is marked as
above. Before it builds, it holds the English kept by hand to its key: a value, and a plural's `other` form, reads as
its key once its positions, numbered in order, are dropped and each substitution reads as its `other` form; every other
form takes the key's placeholders; a substitution counts one of the key's `%lld`; and every plural has its `one` and
`other` forms, each showing its number. An explicit key's value is its English and answers to no key. It fails when
`xcstringstool` skips a file it could not read, and holds each `InfoPlist.xcstrings` to the built bundle's Info.plist,
whose `CFBundleLocalizations` must name English and the languages the tool's `LANGUAGES` lists. With
`--derived-data <path>` it reads an existing Release simulator build instead of building; `--check` changes nothing and
fails when a catalog differs, or when a string of any of the four catalogs, not marked off for translators, lacks a
translation as above in any language, which [CI](../../../.github/workflows/ios.yml) runs on main's Release build.
`--translations` builds nothing and fails on that last finding alone; CI runs it before any lane on every pull request,
push and nightly run, so a string owed a translation fails in seconds. A new string ships in all eight languages or not at all.

`python3 Tools/check_copy_literals.py` fails on a literal a person could read that is no key of its bundle's catalog,
matched with each interpolation as a placeholder, in `Sources/`, `WorkoutActivityShared/` and `WorkoutActivityWidget/`;
the launch fixtures, `Verification.swift`, `ModelBackend.swift` and the lines inside `#if DEBUG` or
`#if targetEnvironment(simulator)` stay out. It reads a literal as a name, not copy, when it is one lowercase word, an
identifier, a path, a URL or a file; when it is handed to a call or a label that names — an identifier, a symbol, a
telemetry event or property, a log line (`print`, `NSLog`, `os_log`, a `logger`'s calls), a key, a font's name, a date
format or template, a URL's query item, a keychain attribute — or set to such a property; and when it is a dictionary
key, a subscript, a side of a comparison, a `switch` pattern or an enum's one-word raw value. A raw value with spaces
between its words is copy. Copy that is one lowercase word reads as a name too, so it reaches the catalog only through
review. It also fails on a `String(localized:)` whose shape matches a key that counts an `Int`, even when a `%@` twin of
that shape exists, without `locale: .app`. Its allowlist names each remaining literal by its text and
why, the check prints every allowed literal with its reason, and an entry that no longer matches fails the check. Both
targets run it before they build, except the build `string_catalogs.py` makes, so a new string can reach its catalog;
`python3 -m unittest discover -s Tools/tests -v` includes its cases and runs it over the shipped sources.

## The Graph's benchmark

`Tools/graph_bench.sh` measures the Graph against its budget ([Roadmap on iOS](../../../docs/foundation/roadmap-ios.md) §5:
a first frame under a second and 60 frames a second, at 5,000 steps) inside an iOS simulator, on a Release-configuration
build that compiles the simulator boards in, which no release carries:

```sh
bash apps/ios/App/Tools/graph_bench.sh    # SIM=<udid> uses a booted simulator, DERIVED_DATA=<path> a build folder
```

`Tests/Roadmap/Graph/GraphBenchmarks.swift`, hosted in the app, times the picture of the layout's 5,000-step handbook
fixture, with its seats, its model and every caption wrapped; the picture after one step is marked done; the domain's
read of the same roadmap, planted through the domain, taken as the layout's steps; and at five cameras the room's own
part of a frame: the zoom floor, the opening frame, the zoom at which connectors are first drawn, the working zoom and
the pinch ceiling. That part is the captions placed and the canvas's drawing issued; the offscreen render printed
beside them draws into a bitmap, which takes hundreds of times the main actor's work in a frame of the same picture on
a screen, and carries no budget.
`UITests/RoadmapGraphBenchmarks.swift` launches `-board roadmap-handbook`, switches to the Graph, and drives four pans of
the whole roadmap, five pinches in with a pan after each, and five pinches out. The app measures itself there
(`RoadmapGraph.Measure`, written to the launch's `-graph-measures` file): the time from the switch to the first frame
that draws the picture, with the layout's share of it, and for each gesture the gaps between the frames a display link
on the main actor sees and how long the main actor worked in each, its commit to the screen included (`GraphFrames`).

`apps/ios/GraphBench` puts the same Graph on a device's own screen, in an app of its own that compiles `RoadmapGraph`
and `RoadmapGraphCanvas`, with what they draw with, from here and shows the handbook on the room's own canvas, alone on
the screen, the canvas standing in the bench where it stands in the room (`GraphRoom`) ([its
README](../GraphBench/README.md)). One command builds it, runs it on a phone or on a simulator and removes it: a
script's finger pans and pinches the Graph at five cameras, the Graph measuring its frames as it does in the room, at
5,000 steps and at the first 1,000, three runs of each. `SHORT=1` runs the 5,000 steps at the whole roadmap and at
zoom 0.011 alone. It judges a pan or a pinch over its budget when more than a tenth of its frames are later than a
frame and a half, or when it is given fewer than nine tenths of the 180 frames its three seconds owe.

On an iPhone 13 mini (iOS 27.2.1, a 60 Hz screen, thermal state nominal, Low Power Mode off), the room's Graph, three
runs at each size:

| | 5,000 steps | 1,000 steps |
|---|---|---|
| The first frame, with the picture's making | 162 to 173 ms | 53 to 54 ms |
| The whole roadmap, a pan: frames given of 180, and late | 174 or 175, 1 to 4 | 178, none |
| The whole roadmap, a pinch: the same | 178, none | 178, none |
| The whole roadmap, a pinch: the main actor's work in a frame, median and nineteenth of twenty | 3.4 to 6.0 ms, 8.3 to 11.1 ms | 2.6 ms, 4.9 to 5.2 ms |
| The whole roadmap, a pinch: the finger's move, median | 2.8 to 5.0 ms | 1.5 ms |
| Zoom 0.011, a pan and a pinch: frames given of 180, and late | 178, none | 178, none |
| Zoom 0.011: the main actor's work in a frame, median | 6.3 to 7.8 ms | 5.3 to 6.3 ms |
| The three closer cameras: frames given of 180, and late | 178, none | 177 to 179, one late frame in one gesture of eighteen |
| The three closer cameras: the main actor's work in a frame, median | 5.6 to 8.8 ms | 5.1 to 7.9 ms |

While a pinch moves more than 500 steps in view, the surface holds its picture (`GraphSurface`): drawn anew, a pinch
of all 5,000 steps on a 13 mini comes late about one frame in seven, against the tenth the budget allows. At zoom
0.011 some 280 steps are in view, so the picture there is drawn anew at every camera. An iPhone 13 mini is faster than
the oldest phone the app supports, so a camera that misses here misses there.

In `graph_bench.sh` each measure prints one `bench` line beside its budget with the share of the budget it used, and a
measure over its budget fails the run. The budgets are §5's own: a second for the first frame and for each part of it, a frame at 60 a
second for the room's part of a frame and for the median of the main actor's work in a gesture's frames, and no more
than a tenth of a gesture's frames later than a frame and a half. Now and then a frame or two of a gesture stall, at
the closest zoom too, where the canvas draws a step or two; their cause is not found, and the nineteenth of twenty is
printed and not judged. The budgets are held on the Mac that runs the simulator, which is faster than any iPhone
the app supports: a run under budget does not say a phone holds it, and the share says how wide the margin is. A
display link sees the main actor's frames, not what the screen composited after them. Both classes
run only under `WM_GRAPH_BENCH=1`, which the script sets, so the unit tests and CI's UI lanes skip them.

## The Board's benchmark

`Tools/board_bench.sh` measures the Board against the same budget ([Roadmap on iOS](../../../docs/foundation/roadmap-ios.md)
§5: from the tap that opens a roadmap of 5,000 steps to the Board's first frame under a second, and 60 frames a second)
inside an iOS simulator, on the same kind of Release-configuration build:

```sh
bash apps/ios/App/Tools/board_bench.sh    # SIM=<udid> uses a booted simulator, DERIVED_DATA=<path> a build folder
```

`Tests/Roadmap/Board/BoardBenchmarks.swift`, hosted in the app, plants the 5,000-step handbook through the domain and
times the room's read of the open roadmap from its records (the domain's records of it, the account's read, the domain's
Board and legend, every step's row, the groups and what follows each step), against the first frame's second. It times
the domain's reading of the roadmap again after a change, which the model takes on the main actor at every change of the
phone's copy: after a change of marks alone, read over the tree scope the room holds (`RoadmapModel.TreeScopes`), against
a frame at 60 a second, and after a change of a step, whose view hands back every other record as it held it, so the
scope decodes only the one, against the web's 50 ms. It times the Board read again under each query a person asks of it
(*Newest First*, one kind shown, Find's first key, a word, a branch), against a frame at 60 a second, since Find reads it
at every key. It times a tap's read of a step the handbook planted, one transaction of its own on twenty steps a fifth
of the roadmap apart, against a frame at 60 a second: the phone is never signed in, so the entry of 500 records that
planted the step is still unsent, and the read decodes it once and folds the one step it names. It times *Recolor* and
*Delete N Steps* too, each one act of a hundred parts and of a thousand on a phone never signed in, against the two
seconds past which the App Hang report names the app frozen, since the room writes on the main actor. On an iPhone 17
simulator (iOS 27.0) on an M3 Pro whose load average stood near 26, three runs: the read of a planted step takes 3.8 to
3.9 ms at the median of twenty, a quarter of its frame; Recolor takes 127 to 136 ms for a hundred steps and 543 to 575 ms
for a thousand, and Delete 170 to 182 ms and 649 to 685 ms, a third of the two seconds at most. It times a paste of a
thousand steps under a heading the roadmap has no kind for, read over the roadmap's legend and written as Paste Steps
writes it (02.17), into roadmaps of a thousand, three thousand and five thousand steps planted on a phone never signed
in, against the same two seconds, and reports beside them a roadmap planted at its cap of 10,000 steps in one act. In
one run on the same simulator, under a load average between 90 and 135: the paste takes 291, 434 and 571 ms, under a
third of the two seconds, growing by about 70 ms a thousand steps the roadmap holds; the planting takes 1.27 s.
`UITests/RoadmapBoardBenchmarks.swift` launches `-board roadmap-handbook`, switches to the Graph and back to the Board
three times, and flings the list eight times down through Up next and Locked and eight times back. The app measures
itself there (`BoardFrames`, written to the launch's `-board-measures` file): the time from the switch's tap to the
Board's first frame, and for each scroll, from the finger's first move to the list at rest, the gaps between the frames
a display link on the main actor sees and how long the main actor worked in each, judged as a Graph gesture's are. In
the first of those runs: the room's read of the open roadmap takes 43 ms at the median of five, 4% of the first frame's
second; the domain's reading after a change of marks takes 5.9 ms, a third of a frame, and after a change of a step 31
ms, 61% of its 50 ms; the Board read again under a query takes 2.0 ms (a branch) to 4.8 ms (one kind shown), an eighth
to under a third of a frame; the switch to the Board's first frame takes 77 to 94 ms, a tenth of its second; and sixteen
flings through the list are given 2,426 frames, two of them later than a frame and a half, with the main actor's work in
a frame at 2.0 ms at the median, 10.3 ms at the nineteenth of twenty and 24 ms at most. The same cautions hold as
for the Graph's: the Mac is faster than any iPhone the app supports, so the share is the margin a phone has to spend,
and no phone has run the Board's benchmark. Both classes run only under `WM_BOARD_BENCH=1`, which the script sets, so
the unit tests and CI's UI lanes skip them.

## Design captures

The design capture suite in `UITests/DesignCapture/` screenshots screens and sheets for design review, each in Dark
and Daylight. `DesignCapture.swift` holds the shared base: launch, capture, the gym's tab and sheet navigation, and
the opt-in skip. XCTest skips every capture unless the test runner sees `WM_DESIGN_CAPTURE=1`; Xcode forwards
`TEST_RUNNER_`-prefixed variables to the runner without the prefix. Each area keeps its captures in its own file and
class, a subclass of `DesignCapture`: `ShellCaptures`, `JournalCaptures`, `JournalTalkCaptures`, `ChromeCaptures`, `CoachCaptures`,
`NotesCaptures`, `RoutinesCaptures`, `WorkoutCaptures`, `LogCaptures`, `RecoveryCaptures`, `RoadmapCaptures`, `RoadmapStepCaptures`, `RoadmapNestedCaptures`, `RoadmapFolderCaptures`,
`RoadmapSharingCaptures`, `RoadmapCoachCaptures` and `AiConsentCaptures`. CI's UI lanes leave
the suite out and check that its guard remains.

A capture's name is its screen, then the phone's width on a phone narrower than 380 pt (`-375`, `-320`), the
accessibility text size it is taken at (`-ax3`, `Look.bothAtAX3`, or `-ax5` at the largest text, `Look.bothAtAX5`), and its
appearance: `gym-log-end-375-ax3-dark`, `12.5-roadmap-board-320-dark`. A screen drawn on a Figma board starts with the board's number, its direction letter included: `02L.1-routines-dark`
and `02.1-routines-daylight` sit beside board 02.1. Every test takes its captures in both appearances, and
`captureBoard` takes one board's pair in one call:

```swift
func testRoutines() {
  captureBoard("02.1-routines", settle: 1.5) { look in
    let app = launchSignedInCoach(look)
    open(.routines, app)
    XCTAssertTrue(app.buttons["routine-proposal"].waitForExistence(timeout: 10))
    return app
  }
}
```

An empty gym opens on Coach (`openGymFromJournal(app, opensOn: .coach)`) and a gym holding routines or workouts
opens on Routines. `launchSignedInCoach` launches with `-coach-fixture`, which signs in and seeds a routine, notes, a
workout and a waiting proposal once Coach opens; `-gym-log-fixture` seeds a routine, 35 workouts and
weigh-ins once The log opens. The boards outside the app (04.x, `WorkoutCaptures`) set the simulator's appearance for each look, leave a
workout running with its Live Activity, and add the workout control to Control Center when the simulator lacks it.
A launch from the Home Screen carries no arguments, so a UI test that needs one launches first with `-keep-for-relaunch`:
every later launch without arguments takes that launch's arguments with its board restored, until a launch with other
arguments drops them (`RelaunchArguments`, simulator debug builds only).

Run one capture test, or a whole area by its class, then export it. From this directory, with your own simulator
and a fresh result path:

```sh
python3 Tools/generate_project.py
TEST_RUNNER_WM_DESIGN_CAPTURE=1 xcodebuild test -project Windmill.xcodeproj -scheme Windmill \
  -destination "platform=iOS Simulator,name=$SIMULATOR" -parallel-testing-enabled NO \
  -resultBundlePath "$RESULT" -only-testing:WindmillUITests/RoutinesCaptures/testRoutines
python3 Tools/export_design_captures.py --result "$RESULT" --output "$CAPTURES"
```

Repeat `-only-testing:` for more tests, or name `WindmillUITests/RoutinesCaptures` for an area.
`RoadmapCaptures/testFiveThousandSteps` (02.14) needs a Release-configuration build that compiles the boards in, as
`Tools/board_bench.sh` builds it (`-configuration Release ENABLE_TESTABILITY=YES
'SWIFT_ACTIVE_COMPILATION_CONDITIONS=$(inherited) DEBUG'`): in a Debug build the app plants the 5,000-step handbook as
it launches and answers no query for longer than XCTest waits for one, so the capture's first query fails.
`TEST_RUNNER_WM_CAPTURE_ARGUMENTS` adds launch arguments to every capture the app launches itself, such as
`-AppleLanguages (ar) -AppleLocale ar_SA` to capture the app under another system language. The exporter writes
one PNG per capture named by the capture, `$CAPTURES/02L.1-routines-dark.png`, replacing that capture's PNG from an
earlier export, and a `capture-manifest.json` linking each PNG to its test and result bundle. Two captures with one
name in a result fail the export.

The Windmill One screens are captured from the unit tests, since an automated launch has no StoreKit product and no
subscription service: `Tests/PlanCaptures.swift` hosts the Windmill One screen, over a room and pushed from You, its row in You,
You with it on, free and unpaid, and Delete account over a played store and service, and writes one `<state>.png` per state
into the folder `WM_PLAN_CAPTURE` names. Without that variable the suite is skipped. The captures are Dark unless
`WM_PLAN_CAPTURE_LOOK` names other looks, with commas between them: `daylight` writes `<state>-daylight.png`; `ax5` writes
`<state>-ax5.png` at the largest text size and `<state>-ax5-whole.png`, the same screen on a window tall enough to show
what that size scrolls to; `320` writes `<state>-320.png` on a screen that many points wide; and `ax5-daylight` joins two.
The screens speak the simulator's language, which `-testLanguage` does not set for the unit tests, so boot the simulator
and set its language before each run:

```sh
xcrun simctl bootstatus "$SIMULATOR_ID" -b
xcrun simctl spawn "$SIMULATOR_ID" defaults write "Apple Global Domain" AppleLanguages -array de
xcrun simctl spawn "$SIMULATOR_ID" defaults write "Apple Global Domain" AppleLocale de_DE
xcodebuild build-for-testing -project Windmill.xcodeproj -scheme Windmill -destination 'generic/platform=iOS Simulator' \
  -derivedDataPath "$BUILD" ARCHS=arm64
TEST_RUNNER_WM_PLAN_CAPTURE="$CAPTURES/de" xcodebuild test-without-building -xctestrun "$BUILD"/Build/Products/*.xctestrun \
  -destination "platform=iOS Simulator,id=$SIMULATOR_ID" -parallel-testing-enabled NO -only-testing:WindmillTests/PlanCaptures
```

Section 12 of the Roadmap · iOS page takes the room at the largest text, on a 320 pt screen and on iOS 18, in the tests
of `RoadmapCaptures`, `RoadmapStepCaptures` and `RoadmapCoachCaptures` whose captures start `12.`. `RoadmapStepCaptures`
takes the boards of one step (S.1 to S.16) at the largest text too. 12.4 also takes the review's Graph, which no
board draws at that size. The boards draw the iPhone 17's 402 × 874 pt, so the captures are taken on an iPhone 17. 12.5 runs on an iPhone SE (3rd generation)
zoomed to 320 × 568 pt and skips on any other screen. simctl sets no Display Zoom, so it is set in the simulator's
Settings after each boot: Developer › Display Zoom › View, *Larger Text*, *Set*, then *Use Zoomed*, after which
SpringBoard restarts zoomed until the simulator shuts down. 12.6 to 12.10 draw iOS 18 and skip on iOS 26 and later.

## TestFlight releases

TestFlight releases run through [`.github/workflows/ios-release.yml`](../../../.github/workflows/ios-release.yml).
The workflow uses the repository's signing credentials, builds with Xcode 27.3 (the iOS 27 SDK) and uploads to
App Store Connect. Normal uploads do not require an interactive App Store Connect login. Separate
Apple processing or distribution troubleshooting may require App Store Connect access.

Before a dispatch, drive the app as it ships, on a Mac of ours, over the commit to be uploaded.
`tools/release-e2e/drive_stack.py` starts the [local stack](../../../tools/local-stack/local_stack.py), fills an account with
a year of work and runs `ReleaseFlowTests` over a Release build: it signs in on a fresh install, writes a line on today's
page, shows every room and a roadmap's Graph, ends the app and opens it again, signs out and signs in again. The verify
skill's *The iPhone's Release build* gives its commands, and it takes about eleven minutes once the app and the backend are
built. The app is built for it with this machine's addresses inside, and the drive refuses one that would go to production
when iOS starts it without arguments. Dispatch only when it exits 0. A Debug run does not stand in for it: build 71 passed
every Debug test and stopped at each sign-in, through a fault of the optimiser. The workflow itself runs the engine's and the
domains' tests optimised.

Drive the update too, since a phone keeps its store through one: the same drive with `--older` and the app of the newest
build in TestFlight, built from that build's commit. That app fills its store through its own screens, most of it away from
the server: a line in the journal, a chat with a photo and an unsent question in Gym's Coach, a question with a photo of
about 4 MB in Roadmap's, an open workout, and another account's page kept at its sign-out. The commit to be uploaded is
installed over it, and all of that must stand before the phone has a connection and past an end, and reach the server once.
A journal line is looked for on the page of the day it was written, so a drive may run past midnight. Both cases together
take about half an hour.

Check recent release runs for an existing upload and verify the intended commit is on remote `main`
before dispatching. The workflow is manual and does not run on push:

```sh
gh run list --workflow ios-release.yml --limit 5
gh api repos/neigrok/windmill-monorepo/git/ref/heads/main --jq '.object.sha'
gh workflow run ios-release.yml --ref main
```

GitHub sometimes has no `xcode-27` Mac to give, and the job ends after 15 minutes with *The job was not acquired by
Runner of type hosted*. No step ran, so dispatching again is safe. A Mac of ours registered as a
[self-hosted runner](https://docs.github.com/en/actions/reference/runners/self-hosted-runners) can take the job instead.
It needs Xcode 27.3 with its iOS platform and first launch done; the job brings its own XcodeGen:

```sh
gh api repos/neigrok/windmill-monorepo/actions/runners --jq '.runners[] | "\(.name) \(.status) busy=\(.busy)"'
gh workflow run ios-release.yml --ref main -f runner=self-hosted -f xcode=/Applications/Xcode.app
```

The job holds the repository's signing secrets, so a runner stays registered only while the repository is private. For
one job on any other Mac, or on a public repository, use an ephemeral runner, which GitHub removes after its job: give it
one random label and none of the default ones, dispatch first, and start it once the job waits.

```sh
LABEL="windmill-mac-$(openssl rand -hex 8)"
gh workflow run ios-release.yml --ref main -f runner="$LABEL" -f xcode=/Applications/Xcode.app
# In an empty folder holding GitHub's runner, its checksum verified:
./config.sh --unattended --ephemeral --disableupdate --no-default-labels --labels "$LABEL" --name "$LABEL" \
  --url https://github.com/neigrok/windmill-monorepo \
  --token "$(gh api -X POST repos/neigrok/windmill-monorepo/actions/runners/registration-token --jq .token)"
env -i HOME="$HOME" USER="$USER" PATH="$PATH" LANG=en_US.UTF-8 ./run.sh
gh api repos/neigrok/windmill-monorepo/actions/runners --jq '.runners[].name' # without it once the job is over
```

Find the newly created run explicitly:

```sh
gh run list --workflow ios-release.yml --branch main --event workflow_dispatch --limit 5 \
  --json databaseId,headSha,number,url,status
```

Record its `url` and use its `databaseId` as `RUN_ID` in
`gh api repos/neigrok/windmill-monorepo/actions/runs/RUN_ID` to inspect `head_sha` and `run_number`.
The marketing version comes from `project.yml`; `Tools/generate_project.py --release`
sets both app and widget build numbers to `GITHUB_RUN_NUMBER`. Verify the selected SHA matches the
intended release and avoid dispatching a duplicate run while it is queued or building.

Monitor the run with `gh run watch RUN_ID --exit-status`, then inspect its job steps and upload log.
Archive, stored-certificate verification, release-symbol retention, and export/upload must pass.
The workflow retains `ios-dsyms-RUN_NUMBER` for 30 days. *Upload succeeded* and *EXPORT SUCCEEDED*
confirm Apple's acceptance of the upload. The read-only status step then checks that archive's exact
version and build through App Store Connect for up to ten minutes. `testflight-status-RUN_NUMBER`
records `processingState`, `internalBuildState`, `externalBuildState`, the checked plist hash, source
SHA and workflow run. Optional paired `reference_version`/`reference_build` dispatch inputs identify
an independently verified prior upload. The helper lists the app’s groups, selects internal groups
whose build relationships contain that prior upload, reads
the target build’s exact membership and counts existing tester relationships. Each group reports
Apple’s literal `hasAccessToAllBuilds` flag, membership and count; no tester IDs, names or emails enter receipts.
`betaAccess=VERIFIED` requires the target to be `VALID` and internally `READY_FOR_BETA_TESTING` or
`IN_BETA_TESTING`, with every established group containing the target and at least one tester.
Expired, compliance-blocked and unknown states remain incomplete even when membership is present.
It does not prove a particular device installed the build. Missing reference, missing distribution
or incomplete membership stays explicit; no groups, invitations or distribution settings change.

The separate [read-only status workflow](../../../.github/workflows/ios-beta-status.yml) accepts
exact target and reference version/build pairs without uploading again. Its receipt labels identity
as dispatch inputs; the release workflow reads identity from the actual archive plist. Both use only
signed GET requests and retain bounded status artifacts. Pagination stays on the same Apple endpoint.
A failed read reports only its static route and allowlisted Apple error code/parameter; response text,
resource IDs and user fields are excluded. A failed read leaves access unverified.
If the status step fails after upload, do not rerun the release workflow: the upload already exists.
The run's log and its `testflight-status-RUN_NUMBER` artifact (kept 30 days) are the release's record.
