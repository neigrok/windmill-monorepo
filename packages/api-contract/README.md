# api-contract

Wire shapes shared across backend, web and native. Executable fixtures are tested by each implementing
surface; written contracts specify API behavior and compatibility.

## `sync/`

The sync engine's conformance contract ([engine.md](../../docs/foundation/engine.md) §11): the
authoritative registry schema, the test-only `probe` product, the reference model in plain Node.js,
and the golden corpus every engine implementation passes for its role. [sync/README.md](sync/README.md)
has the layout and commands; [sync/corpus/README.md](sync/corpus/README.md) the vector shapes.

## `subscriptions/`

Windmill One's wire shapes ([subscriptions.md](../../docs/foundation/subscriptions.md) §5): golden
fixtures of the entitlement, the feed, both claim doors and `GET /v1/subscription`.
[subscriptions/README.md](subscriptions/README.md) lists the files, who writes and reads each, their rules,
and the generator and checker that keep them.

## `ai-services/`

Whether Coach, Talk and Echoes may use an AI service ([ai-consent](../../docs/design/ios/ai-consent.md)): a person's
answer, the merge at every read of the account's `/v1/me/ai-services`, a write's reply adopted, the ask each use raises
and the switches Settings draws. [ai-services/README.md](ai-services/README.md) lists the files and their rulings; the
web and the iPhone claim every file.

## `gym/catalog-3.json` and `gym/abilities-3/`

`catalog/3`, the gym ability catalog every door shares ([gym_coach.md](../../docs/foundation/mobile/gym_coach.md) §3.1,
Appendix C; [Gym Coach on the AI service](../../docs/foundation/gym-coach-on-ai-service.md) §3), written to the
provider's strict mode: `{"catalog": "catalog/3", "abilities": [...]}`, one entry per ability with `name`,
`description`, `input`, `result`, `class`, `agent`, `seats`, `strict`, `phrase` and `ui`.
`propose_workout_change` carries `since: "catalog/2"`, the version that added it.

- An entry marked `"declared": false` names an ability the server declares no tool for (`get_record`,
  `get_preferences`, `share_log`, and the withheld log, note, bodyweight and settings edits). Its `input`
  and `result` are drawn from the domain; the pin skips it.
- In its inputs no keyword strict mode refuses, every object lists `required`, and a bound strict mode cannot
  state is in the description of the parameter it bounds.
- `result` is the JSON Schema of the payload the server tool answers on success, its `read` tally
  included. Four tools (`log_sets`, `import_session`, `get_sessions`, `get_last_times`) publish their
  `result` as an MCP `outputSchema`. `list_sessions`' row names the lift behind its numbers and holds no
  frozen plan: `movements` is one line per movement, in `exerciseId` order, with that movement's heaviest set
  and its own `topE1rm`; `topSet` names its `exerciseId`; and `routineName` is the name the workout went by,
  the display override else the frozen plan's routine.
- `class`, `agent` and `seats` follow Appendix C, with `save_note` at `seats: "bound"`. A `read` is a
  `read`-level tool, a `remove` a `delete`-level one, and only a `propose_*` tool `proposes`.
- Each ability's `strict` says whether a device turn declares its tool strict to the provider:
  `create_routine`, `create_exercise` and the three `propose_*` writes are, and the model's own
  adherence holds the rest, so the grammar the provider compiles stays one it accepts. MCP never sends
  `strict`.
- `phrase` is the step-line text a Coach client prints for a call.

`windmill_gym` embeds the file at configure time (`catalog3Text()`) and declares its tools from it
(`gymToolCatalog()`): each tool's name, description and input schema are the file's, and its grant level is its
`class`'s, so MCP lists its schemas. `CatalogContractTest.cpp` holds the file to this shape and pins what MCP
lists to it byte for byte; a change that breaks either fails `ctest -R mcp`. The web's, Android's and Swift's
replica executors read it too (`web/src/products/gym/domain/coach/`, `apps/android/gym/domain/.../coach/`,
`apps/ios/Domain/Sources/GymDomain/Coach/`), and so does each device's Coach turn.

- `strict.py` checks it in the Coach contracts workflow: every ability says `strict` as a boolean,
  every ability's input holds only keywords and shapes strict mode accepts, strict or not, each
  seat's strict tools (`agent` `runs` or `proposes`, declared, admitting the seat, `strict`) stay
  within 20 strict tools, 24 optional parameters and 16 union-typed parameters, counted at every
  depth, and every `abilities-3/` input stands inside its schema.
  These are the limits the provider publishes, and it checks those only: the provider can still
  refuse a seat's tools together, which only a real round proves (the spec's §3 and §10).
  `python3 packages/api-contract/gym/strict.py` runs both and prints the counts; given a catalog
  path, it checks that catalog alone. `strict_test.py`, run in the same step, holds a schema for each
  rule it refuses and each way it counts.

`abilities-3/` is the ability conformance corpus (gym_coach.md §3.5): one `<name>.json` for every declared
ability Coach is offered (`agent` other than `withheld`), and one for each withheld ability the server runs for
MCP, each an array of `{case, seat, now, zone, given, call: {name, input}, expect}`.

- `given.records` are engine records as a page carries them (`engine.md` §9.1): `{t, id, seq, rc, ru,
  born?, life?, f: {field: [value, stamp]}, v?}`, in the field names of `sync/gym.registry.json`.
  `given.shares` lists workouts holding a live share link, a server record that only the server
  executor reads. `given.appBaseUrl` is the app origin an executor builds links on: every case of
  `propose_routine_change`, `propose_routine_removal` and `share_session` carries it, and an executor
  is handed it as an input: `reviewUrl` is `<appBaseUrl>/#/gym/proposals/<id>` and a share's `url`
  `<appBaseUrl>/#/gym/shared/<token>`. A case whose result links into the app without it fails.
- `expect` is `{result, sha256, writes}` or `{refused: <code>}`. `sha256` is the SHA-256 of the JCS
  bytes of `result`. A `result` carries only what every executor knows (INV-3): no `rc`, `ru` or
  server admission instant (a proposal's `createdAt`, a note's `updatedAt`), and a server-written
  register only where a replica computes it by rule, as a routine's `revision`.
- `writes` are the intent's own records (INV-2): each record whose `life` or **client-written**
  fields the call changed, by `t` and `id`, with `life` and those fields. A field
  `sync/gym.registry.json` declares `"writer": "server"` never appears (`revision`, `createdDoor`,
  `createdEntries`, note `updatedAt`, proposal `baseRevision`, `baseName`, `changeCount`, `threadId`,
  `state`, `supersededBy`, `settledAt`, set `setNumber`), and nor do stamps, `seq`, `rc` or `ru`. A
  record the server changed only in such fields, as the sibling proposal a new one supersedes, is no
  write of the call's, and a type with no client-written field (`routineCreation`) is never listed.
- An input's text may arrive decomposed. A field `gym/domain/rules.json` marks `nfc` is stored and
  answered in NFC (gym_coach.md §3.3), and a replay or duplicate is matched on that composed form,
  as the decomposed cases in `create_routine` and `save_note` pin.
- A refusal's code is the server tool's outcome code: `refused` for a rule's refusal, `load-bound`
  for a load past ±2,000 kg, `load-floor` for a target below its movement's load floor, `invalid-arguments`
  for a malformed input. The files hold a refusal for each value just outside every bound that moved out of a
  schema into its description, and such a value is refused `invalid-arguments` before any rule reads the store,
  so a refusal case's records need not make the rest of the call succeed, though each case's do. They also hold
  a refusal just outside the load bound (±2,000 kg), which no schema states.
- `list_sessions.json` adds a case for each part of its row: the heaviest set and the best estimate on different
  movements, a tie across movements, and each source of `routineName`. The fields `list_routines` answers with
  that a write ignores are not in the write schemas, so no case sends them; that a day read back over MCP is a day
  sent is the server door's own test (`GymToolsTest.cpp`).
- `start_session`, `log_set`, `log_sets`, `import_session`, `finish_session` and `update_exercise`
  are withheld from Coach; their files hold the refusals of their bounds and the load bound alone, for the server
  executor, which runs them for MCP.

Every executor claims the corpus. The server executor claims every case, by SHA-256 of canonical bytes, in
`backend/test/products/gym/adapters/mcp/AbilitiesCorpusTest.cpp` under `WM_PG_TEST` (`backend/RUNNING.md` §7):
each case seeds its records into the account's gym scope on `WM_SYNC_DATABASE_URL`, calls `GymTools` directly,
for the account, with proposals stamped `door: ask` as Coach's are, compares the answer's JCS bytes and SHA-256, and
holds the answer to the ability's `result`. The web's claims them in `web/test/products/gym/domain/corpus.test.js`,
Kotlin's in `apps/android/gym/domain/src/test/.../sync/CorpusTests.kt` and Swift's in
`apps/ios/Domain/Tests/GymDomainTests/CoachAbilitiesTests.swift`: a withheld ability's and a share's as
`not-offered`, which each answers, and every other case byte for byte, but for one `create_exercise` case whose
id no turn seeds.

## `gym/movements.json`

The movements every gym account starts with: an array in the order they were seeded, each
`{id, name, pattern, equipment, stepKg, loadCount}`. The file is the source, written by hand; change a movement here first.

- `id` never changes: logged sets, routines and overrides name a movement by it. No account can take one for its own.
- `pattern`, `equipment` and `stepKg` keep to what `sync/gym.registry.json` admits of an `exercise`.
- `loadCount` is how many dumbbells one repetition moves, 1 or 2. Every dumbbell movement states it and no other does:
  a movement a person moves to dumbbells counts two unless they say one.

Who reads it, and what holds a copy to it:

- The web reads the file (`web/src/products/gym/domain/seedExercises.js`).
- The iPhone's list is generated from it: `swift run CatalogGen` in `apps/ios/Domain` writes
  `SeedExercises.generated.swift`, and `CatalogGenTests` and `CatalogGen --check` fail while it is stale.
- Android's list, `SeedExercises.kt` in `:gym:domain`, is written by hand, and `CataloguePreferencesTests` holds it to the
  file.
- `backend/db/schema.sql` seeds the same rows until the C++ backend goes, and leaves a pair's count null.
  `web/test/products/gym/domain/seedExercises.test.js` holds the rows to the file; the web's workflow runs on a change to
  either.
- Expected results repeat the movements and stay written out, so a changed movement fails them until they follow:
  - all 64, in `gym/domain/catalogue-actions.json` ("the seed catalogue is exactly the canonical 64 movements", every field
    but the count), `gym/domain/training-reads.json` ("shared mirror 01 exercises []" and "the exercise documents carry each
    resolved equipment and dumbbell count") and `gym/abilities-3/list_exercises.json` (two cases, each with a SHA-256);
  - all 64 again in the C++ backend's `seedCatalog()`, in `backend/test/products/gym/sync/GymCatalogDoorTest.cpp`, and their
    number, first and last in `PgCatalogRepositoryTest.cpp`. Both compare with `schema.sql` under Postgres, in the backend's
    CI alone;
  - the few a case lifts, by name, field or count, in other cases of those `gym/domain` files, in `training-actions.json`,
    `routines-actions.json` and `proposals-actions.json` beside them, and in `gym/abilities-3/list_sessions.json`.

## `gym/coach/`

The words the model reads in a gym Coach turn: the system prompt, the words of the first content and
the sentence beside each refusal code. The apps ship them as they are.
[gym/coach/README.md](gym/coach/README.md) has the files and how a turn puts them together.

## `gym/sync/`

Gym's sync rails ([gym-service.md](../../docs/foundation/gym-service.md) §6.1): the registry `gym.registry.json`,
version 17, minimum 17, which is `sync/gym.registry.json` with a proposal's `threadId` declared a `ref` to its
conversation; its composition `gym` in `composition.json`; and `corpus/`, the vectors the sync reference generates for
them. [gym/sync/corpus/README.md](gym/sync/corpus/README.md) has what they add to the shared gym vectors.

## `journal/sync/`

Journal's sync rails ([journal-service.md](../../docs/foundation/journal-service.md) §6.1): the registry
`journal.registry.json`, version 17, minimum 17, which is `sync/journal.registry.json` with one more device row, the
unsent page of a day, and with a save's `over` and a page's `clearedOver`, which say what a clearing had seen; its
composition `journal` in `composition.json`; and `corpus/`, the vectors the sync reference generates for them. [journal/sync/corpus/README.md](journal/sync/corpus/README.md) has what they add to the shared
journal vectors, the carry between two stores among them.

## `genesis.js`

The kinds a roadmap is born with when it is given none: build · learn · milestone. Two modules import
them from here: the web's `model/Legend.js` and the sync reference's roadmap product
(`sync/reference/roadmap/product.js`, whose `GENESIS_KINDS` adds each kind's `ord`). Two keep a copy
pinned to these bytes: the web domain's `GENESIS_KINDS` (`domain/roadmapRules.js`, by `rules.test.js`)
and the backend's `Legend::bornWith` (by `LegendTest`,
`the_kinds_a_roadmap_is_born_with_are_the_shared_contracts_seed`); the backend's subtree births
(`kGenesisKinds`, `sync/RoadmapRules.h`) are pinned to `Legend::bornWith`. `GENESIS_STAMP` is the stamp
the kinds carry in a device's old local store, which the web's carry-over reads.

## `roadmap/sync/`

Roadmap's sync rails ([roadmap-service.md](../../docs/foundation/roadmap-service.md) §6.1): the registry
`roadmap.registry.json`, version 18, minimum 17, which is `sync/roadmap.registry.json` with folders added; its
composition `roadmap` in `composition.json`; and `corpus/`, the vectors the sync reference generates for them.
[roadmap/sync/corpus/README.md](roadmap/sync/corpus/README.md) has what they add to the shared roadmap vectors.

## `roadmap/mcp/`

Roadmap's MCP contract ([roadmap-service.md](../../docs/foundation/roadmap-service.md) §7.4): `transcript.jsonl`, one
session of calls through the server and the bytes the server answers each, with the world it starts from. The C++
backend replays it byte for byte (`WireCorpusTest.cpp`), and so does the Rust roadmap service, whose own answers, where
they differ on purpose, are `service-answers.jsonl`.
[roadmap/mcp/README.md](roadmap/mcp/README.md) has the line format, the fixture and how to regenerate.

## `roadmap/layout/`

Roadmaps and the picture the web's Graph draws of each — seats, tiers, link bows, framing and caption
placements — with the values of the arithmetic the picture is computed with
([roadmap-ios.md](../../docs/foundation/roadmap-ios.md) §5). The web writes the files and
`web/test/products/roadmap/layout/fixtures.test.js` fails when one is not what it draws; a port reproduces every
number. [roadmap/layout/README.md](roadmap/layout/README.md) has the format, how each number is derived, and the
arithmetic, ordering and text rules a port must keep.

## `roadmap/plan/`

The plan grammar's cases ([roadmap-ios.md](../../docs/foundation/roadmap-ios.md) §7.1): a pasted text read to a plan,
a plan as the input of the domain's `CreateRoadmap` and `ImportSteps`, and a roadmap written as Markdown and read back.
[roadmap/plan/README.md](roadmap/plan/README.md) states the grammar and each file's shapes. Read as a test by
`web/test/products/roadmap/paste/corpus.test.js`, which claims every file by name.

## `roadmap/catalog.json`, `roadmap/limits.json` and `roadmap/abilities/`

Roadmap Coach's abilities, which the web and the iPhone each run on the device's own copy of a roadmap, or, for
`draft_step`, on the draft of the New step form a turn was asked from ([Roadmap Coach](../../docs/foundation/roadmap-coach.md)
§3 to §7).

- `catalog.json` is catalog `roadmap/1`, `{catalog, abilities}`, each entry with `name`, `description`, `input`,
  `result`, `class`, `agent`, `seats`, `strict`, `phrase` and `ui`, so the domain kit's catalog types read it as they
  read gym's. Every `seats` is `any`, since Coach works signed out, and every `strict` is `false`.
- Every input is closed at every depth and keeps to the shared vocabulary: the keywords every schema check reads that
  the provider's strict mode also accepts (`type`, `description`, `properties`, `required`, `additionalProperties`,
  `items`, `enum`, `const`, `minItems` of 0 or 1 and `pattern`), with patterns of explicit classes. So declaring an
  ability strict is one word. A cap of §6 is no keyword of an input: the ability refuses past it as `over-limit`.
- `result` is the JSON Schema of every ability's answer, beside a read's `maxBytes`, 16384, the most its canonical text
  takes (§5.2).
- `limits.json` holds the caps the server enforces, which every client checks first (§6, rule 4). Each names its
  `max`; its `unit`, `characters` counted as Unicode code points, `bytes` of canonical text, or `items`; the constant of
  `backend/products/roadmap/domain/Command.h` that holds it, where one does; every declaration of
  `sync/roadmap.registry.json` the sync engine admits it by; and, where the web's domain holds one, its spec in
  `RoadmapSpecs` (`web/src/products/roadmap/domain/roadmapRules.js`).
- `abilities/` holds the ability vectors; [roadmap/abilities/README.md](roadmap/abilities/README.md) has their format,
  and what of them the check holds and what it leaves to the executors.

`check.py` runs in the Coach contracts workflow (`.github/workflows/coach.yml`), which runs when any of the three, the
spec, `Command.h`, the registry, `roadmapRules.js` or the domain's actions change. It holds:

- the catalog to the kit's shape and the shared vocabulary, inputs and answers alike, and to the spec's tables: §4's
  abilities, with every `seats` `any` and no tool strict; §5.1's fields and states; §6's actions and answers; §7's ops,
  each line of `propose_roadmap_change`'s description against §7's row; the registry's hues; and, of `draft_step`, that
  its fills write the fields the call names as the domain stores them (§6.2);
- each vector to the format the vectors' README gives, and to what the case itself gives, as that README lists;
- `limits.json` to §6's table of caps, and each cap to the backend's constant, to every registry declaration in value
  and unit, and to the web's spec in value, unit and path, a constant or a spec defined twice refused.

`check_test.py`, run in the same step, holds a broken case for each refusal `check.py` makes, and the words it is
refused with.

## `roadmap-addresses.json`

Where a roadmap and its steps open on the web, as what follows the app's origin: `/#/app/<treeId>` and
`/#/app/<treeId>?step=<id>` for a tree the reader owns, `/t/<treeId>` and `/t/<treeId>#?step=<id>` for
one they can only read. A tree id is always `t_` plus 16 hex and is written as it is; a step id is
encoded as `encodeURIComponent` does. The backend builds every case (`domain/WebAddress`, tested by
`WebAddressTest`, which reads the file at run time; the image copies it in `backend/Dockerfile`),
`web/test/products/roadmap/addresses.test.js` proves the router opens each one, and the iPhone reads and writes each by
`RoadmapAddress` (`apps/ios/Domain/Sources/RoadmapDomain/Addresses.swift`, run by `AddressesTests`). `localOrigin` is the
origin a local stack serves the app on: the backend's default when `WINDMILL_APP_URL` is unset
(`platform/infra/AppOrigin.h`) and the port `web/vite.config.js` pins the dev server to, each held to
it by the same two tests, so an address a locally run server hands out opens the local app.

## `roadmap-link-urls.json`

Which link urls a person is shown on a node: a url as the server stores it, trimmed of the whitespace
around it, and whether the web shows it — `http:`, `https:` or `mailto:`, in any case. The backend's
`shownLinkUrl` (`backend/products/roadmap/domain/Command`, tested by `CommandTest`, which reads the file
at run time; the image copies it in `backend/Dockerfile`) takes exactly the shown ones, and
`web/test/products/roadmap/domain/rules.test.js` proves `SAFE_URL`, the web domain's rule the room and Roadmap Coach
read, shows exactly those.

## `roadmap/quests/`

The roster of quests ([roadmap-ios.md](../../docs/foundation/roadmap-ios.md) §7.1): `roster.json`, the nine
ready-made roadmaps in their order, each with the input of the domain's `CreateRoadmap` it plants. The file
is the source: the web's shelf reads it, and `web/test/products/roadmap/quests/roster.test.js` holds what the
web plants to it. [roadmap/quests/README.md](roadmap/quests/README.md) has the shape, the rules every quest
keeps and how its words are shown.

## `gym-ladder.json`

- The step pair is chosen by the **magnitude** of the weight, never its sign: under 20 kg ±1 / ±2.5,
  under 50 kg ±2.5 / ±5, at or above 50 kg ±2.5 / ±10.
- A step that *reduces the magnitude* picks its band with `magnitude <= boundary` rather than `<`,
  so a step landing on a boundary is undone by its opposite (`19 +1→ 20 −1→ 19`) while a step that
  crosses one is not (`19.5 +1→ 20.5 −2.5→ 18`).
- Lightening is `direction × weight < 0`, not "going down": the ladder walks through zero into
  assisted territory. `bump(−w, −direction, big) == −bump(w, direction, big)` for every input.
- Weights are stored to two decimals, rounded **half away from zero**: `round(−x) == −round(x)`.
  JavaScript's `Math.round` is half-up, so round the magnitude and reapply the sign. The rounding is
  `round(x × 100) ÷ 100` in IEEE-754 doubles, not decimal rounding of the typed string.
- The rep floor is **1**, and it clamps into the range rather than holding: `bumpReps(0, −1)` is `1`.

Read as a test — each from this file in the repo, never a bundled copy — by:

- `web/test/products/gym/logger/ladder.test.js` → `web/src/products/gym/logger/ladder.js`
- `apps/android/gym/src/test/kotlin/works/windmill/gym/presentation/LadderTests.kt` → `apps/android/gym/src/main/kotlin/works/windmill/gym/presentation/Ladder.kt`

## `gym-history.md`

Filtered workout history, complete scope totals and progress, local month indexes, snapshot/live log
links and the display name a workout correction sets. Backend HTTP and Postgres tests cover the
contract; session reads and workout shares keep their own fields.
