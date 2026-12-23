# Gym domain corpus

The shared gym vectors follow [the domain kit](../../../../docs/foundation/domain-kit.md) §15.3.
Swift `GymDomain`, Kotlin `:gym:domain` and the web's gym domain run every case over the shared
v16/minimum-16 registry composition and reproduce each `expect` by JCS equality; every file runs in all three but two,
which the web alone runs: `refused-start-actions.json`, while the phones' recovery of a start that lost a race waits on
its design ([open problems](../../../../docs/foundation/local-first-open-problems.md) LP-6), and
`rest-settings-actions.json`, while no phone sets the default rest or the rest sound.
`workout-plan-actions.json` and `workout-proposals-actions.json` hold the open workout's editable plan and its
workout proposals. R118 metadata reads remain optional
for legacy records. The pinned rule book covers ten entities, `WorkoutProposal` the newest; `RoutineCreation`
decodes separately.

The server claims the `training-reads.json` cases that make an estimate, by the one e1RM rule it holds as
`Estimate` (`backend/products/gym/domain/Progress.h`), and the cases that list a movement's sets: every `GymEstimate` and
`GymEstimateScore` case in its domain suite (`backend/test/products/gym/domain/ProgressTest.cpp`), and every
`StatsProgress` case and `TrainingHistory` review, stats, last-time, last-sets and record case over Postgres
(`backend/test/products/gym/application/TrainingReadsCorpusTest.cpp`), which seeds each case's records into the engine's
stores and reads them through `TrainingService`. The server's wire states a review's, the statistics' and a record's
estimates to a tenth, so those expectations are stated the same way before the bytes are compared, and it numbers every
set it holds, so a set a case leaves unnumbered is compared without its number. That test names the cases the server
answers otherwise, each by the one field it reads by another rule, and the one case its store cannot hold (a set
without its session).

The ability conformance corpus beside this one, `../abilities/` ([README](../../README.md)), is claimed by the Swift replica
executor (`apps/ios/Domain/Sources/GymDomain/Coach/`, `CoachAbilitiesTests`) and the Kotlin one
(`apps/android/gym/domain/src/main/kotlin/works/windmill/gym/domain/coach/`, `CorpusTests`): each case runs through `RunAbility` over its
given records as the case's seat at its moment, and the result's JCS bytes, its SHA-256 and the records the gesture writes
are compared with the server's golden. The Coach `thread` and `message` entities keep a rule book of their own
(`CoachRules.book` in Swift and Kotlin, `CoachBook.book` on the web), so `rules.json` stays the book the three share.

`coach-message.schema.json` holds no vectors: it is the shape of a Coach message's `calls` and `receipt`, every shape a
client on `main` or a released build writes, with each call's optional `round`. A call records its read as identities,
or as counts with `readTruncated: true`; its outcome is `ok` or an ability refusal code; a created record is a routine,
movement, note or proposal of either kind. The server admits a write of either register only in its shape (`invalid`
otherwise; `backend/products/gym/sync/GymRules.cpp`), and the sync reference reads the same file
(`../../sync/reference/gym/product.js`). It uses only the JSON Schema keywords `backend/platform/adapters/json/JsonSchema.h`
reads, and no definition whose `$ref`s and `anyOf` branches come back to it: both readers refuse such a file as it loads.

## Files

| File | Cases |
|---|---|
| `rules.json` | Entity facts and the complete rule book, compared by `RuleBookParity` |
| `values.json` | Every LOCAL spec and writable entity check; action-only LOCAL rules also have violation cases in the action files |
| `notes-actions.json` | Idempotent Coach note saves, capacity and single-note moves across held deletes |
| `bodyweight-actions.json` | Whole-day weigh-in saves, corrections and held deletes |
| `routines-actions.json` | Guarded editor saves, atomic routine/catalogue plans, reorder, delete, ordered targets, frozen-plan decoding |
| `coach-onboarding-actions.json` | One batch of preassigned routines and required custom movements with a transactional per-result replay receipt; Swift, Kotlin and the web claim the cases |
| `coach-conversation-actions.json` | A phone turn's records: `OpenTurn`, the text a message holds of an answer as it streams and at the end, `EndTurn` with the receipt its calls derive, `FailTurn` for an end the record refused, a call's record as the calls bound fills, a share's record, a turn whose own message's calls or receipt do not decode, and a read's week. Kotlin, Swift and the web (`web/src/products/gym/domain/coach/`) claim the cases |
| `catalogue-actions.json` | Create (a dumbbell movement's count included), rename, seed overrides, aliases, byte-sensitive search, decoding failures |
| `preferences-actions.json` | Draft preference saves and rest defaults |
| `rest-settings-actions.json` | Settings' default rest and rest sound: a default, Off as a null register, the sound, both in one change, an untouched change, a rest outside 15–900 s or of no whole second refused at `prefs.restSeconds`, a rule outside the pinned book while the web alone sets it, and a save that leaves the phones' three preferences unwritten and unguarded. The web claims the cases; both phones list the file as not applicable |
| `training-actions.json` | Start, append, correct/delete set, discard, finish, import, replace completed workout; serial, time, overlap and log reads |
| `recovery-actions.json` | A saved signed-out workout the account has not taken: its review row and reason, the fix editor's live line, which notices it owns, keep/restart adoption, stranded-set recovery, discard, and the proposal a signed-out phone held minted again once the account holds its workout. Swift `GymDomain`, Kotlin `:gym:domain` and the web claim the cases |
| `refused-start-actions.json` | A start refused `session-open`, as one that lost a race with another device's is: the sets its notice holds saved as a copy under `rack:adoption` for the review, and what saves nothing. The web claims the cases; both phones list the file as not applicable |
| `proposals-actions.json` | Propose, apply/dismiss, the proposal state's refusals and out of date, ordered diff, change count, the card's change blocks, provenance and optional R118 metadata reads |
| `workout-plan-actions.json` | Every `ReviseWorkoutPlan` operation, the logged-movement refusal per operation, stale bases, closed and missing workouts, unknown and duplicate movements, bounds; and the reads over an edited plan: prefill, the workout and review documents, the receipt's plan changes |
| `workout-proposals-actions.json` | Propose a workout change (diff, swap, reorder, unchanged, refusals), apply/dismiss with every out-of-date reason, and the card's `WorkoutOutOfDate` |
| `training-reads.json` | Prefill and the loads it offers ahead, the rest target, last time, readouts, the canonical estimate, complete progress projection, movement records, the log's new bests, chart windows and shared history documents |
| `units.json` | Units, signed weight ladder, formatting, rounding and rep steps |
| `../rules/bodyweight.json` | Bodyweight stance, readings, chart windows and gaps |
| `../rules/collation.json` | The kit's `Collation`, which orders `list_exercises`: `{read: "collation", names}` → `{result: {order}}`, the names sorted stably. Accents composed and decomposed, the marks of combining class 0 (U+FE0F, U+0E31, U+0941), case, punctuation, digits, emoji, ties at each level, and every edge of the combining table the toolchains share. The Swift rule writes the expectations; Swift, Kotlin and the web claim them |
| `../../gym-ladder.json` | The existing cross-surface ladder, also run directly by both domains |

Entity vectors may name `nonFinite: {path, value}` with `NaN`, `Infinity` or `-Infinity` to exercise the declared field check on a typed draft value. The harness exercises that check before completing whole-entity validation, keeping non-finite numbers outside wire JSON and production decoders.

Every JSON vector file is an array of `{name, input, expect}`. The kit's
[forms](../../domain-kit/README.md) define specs, violations, row scenes, gestures and decisions.
An action scene has `{action, input, records:{drawn, stored?, device?}, ids?, now, offsetSeconds}`;
`stored` defaults to `drawn` and is also what the scene confirms, and `device` lists device keys with their values (the saved
workouts under `rack:adoption`); `ids` are minted in order, a correction's `requestId` included. A read scene replaces `action` with `read` and may specify
`firstPullComplete:false`. That flag prevents absence and lifetime-best claims over a booting history.
Pure value reads use their input directly. Malformed decode cases return
`{decodeError:{type,field,reason}}`. An unreadable frozen session plan is retained as exact JSON,
with `planUnreadable` marking its absent presentation; other session facts and writes remain available.

## Public entities and values

`Note`, `WeighIn`, `Routine`, `Exercise`, `ExerciseName`, `Session`, `TrainingSet`,
`GymPreferences`, `Proposal` and `WorkoutProposal` use `{id,fields}`. The writable form excludes server metadata,
exercise aliases, session fields, and a set's authoritative `setNumber`. Confirmed serials come
from scene rows; an input set's `setNumber` names the identity retained by a correction.
Sets have no type: every logged set counts. No stored row, writable form, command argument or read
document carries one.

`ExerciseName` is a metadata override keyed by a movement: a seed's carries `name`, `equipment` and
`loadCount`, a custom movement's only `equipment` and `loadCount` (its name lives on `exercise.name`). Its
writable form omits every null field, `name` included.

**Load count.** Volume and tonnage count each set as `max(0, weightKg) × reps × count`: a load is
entered per dumbbell, so `count` is the resolved `loadCount` for a movement whose resolved equipment is
`dumbbell` (the override's `loadCount`, else the seed's, else two; `goblet-squat`, `dumbbell-row`,
`suitcase-carry` and `overhead-triceps-extension` hold one), and one for every other equipment, a
`loadCount` left on a non-dumbbell override included. A bodyweight set counts only positive added load;
an assisted set counts nothing. Every volume read takes the resolved catalogue.

**Load unit.** `Readout.loadUnit` takes resolved `equipment` and `loadCount`: two dumbbells read
`kg each`, one reads `kg`; barbell reads `kg total`; bodyweight reads `kg added`, including negative
loads. Machine, cable, kettlebell, unknown equipment and a missing exercise read `kg`. This is a
presentation read: it does not convert loads or volume. Its shared read cases use
`{operation:"loadUnit", equipment?, loadCount}`. Screen formatters insert a space before this unit;
Coach action and review presentation keeps its existing formatter.

**Load floor.** `ExerciseRules.loadFloor` takes resolved `equipment` and `loadCount`: a movement whose
loading choice is barbell or dumbbell (two dumbbells) has a floor of 0; every other loading, one
dumbbell included, keeps its sign. The floor guards a load a person enters now; a load already
recorded is never refused by it. `AppendSet`, `CorrectSet`, `ImportSession` and `CorrectSession` are
the person's doors: once their other checks pass, each set whose movement the catalogue resolves and
whose movement or load differs from the set recorded under its id is refused under the floor with
`set.loadFloor` (`reason` `below`, `min` 0), at `weightKg` for one set and `sets.<i>.weightKg` for a
session. Each door's `recorded` is the replay of facts already recorded (a signed-out workout's
import, start or sets, an owed set or fix, a stranded set's recovery): the same checks and write,
without the floor. `AdoptWorkout` and `RecoverStrandedSets` replay the saved copy; a `revised` copy's
sets whose load differs from the saved copy meet the floor at `sets.<i>.weightKg` of the copy, and
`WorkoutFix` reports the same refusal live. `SaveRoutinePlan` refuses a target load under
the floor with `routine.loadFloor` at `entries.<i>.sets.<j>.weightKg` on each line whose targets
changed or whose staged movement changed its loading; a line the save leaves alone keeps its loads.
A proposal of either kind meets the same floor on its change lines when it is made and when it is applied:
`ProposeRoutine`, `ApplyProposal`, `ProposeWorkout` and `ApplyWorkoutProposal` refuse with `routine.loadFloor`
at `changes.<i>.after.sets.<j>.weightKg` on each `added` line and each `retargeted` line whose `sets` changed,
the movement resolved from the catalogue the action reads (a routine proposal's `stored`, a workout proposal's
open workout's); a kept line, or a retarget of rest alone, keeps its loads.
`ProposeRoutine` floors after its unknown-movement check, `ProposeWorkout` after its logged-movement check, and
the two applies a pending proposal only, after the refusal of its state. `ImportCoachRoutineBatch` floors every
line of each routine it creates, after that routine's identity and movement checks, at
`routines.<k>.entries.<i>.sets.<j>.weightKg`, a movement the import brings resolved from the import.

**Load bound.** A load a write enters lies within −2000…2000 kg once rounded to the cent. The bound is a rule beside
the floor, listed in `rules.json` ahead of it and stated by no `weightKg` spec, and it follows the floor's paths and its one test of what
a write enters (`SetRules.enteredLoad`, `RoutineEntry`'s held line): `AppendSet`, `CorrectSet`, `ImportSession` and
`CorrectSession` refuse each set whose movement or load differs from the set recorded under its id with
`set.loadBound` (`reason` `above` with `max` 2000, or `below` with `min` −2000), at `weightKg` for one set and
`sets.<i>.weightKg` for a session; `SaveRoutinePlan`, `ReviseWorkoutPlan`, `ProposeRoutine`, `ApplyProposal`,
`ProposeWorkout`, `ApplyWorkoutProposal` and `ImportCoachRoutineBatch` refuse each target on a line the write adds or
whose `sets` it changes with `routine.loadBound`, at the floor's path (`entries.<i>.sets.<j>.weightKg`,
`plan.entries.<i>.sets.<j>.weightKg`, `changes.<i>.after.sets.<j>.weightKg`,
`routines.<k>.entries.<i>.sets.<j>.weightKg`); a proposal's `before` side is never judged. Each action judges every
bound before any floor, once its own checks pass. Unlike the floor, the `recorded` replays meet the bound, as the
server refuses a load past it on every door: a set recorded with the same id, movement and load stays a fact it never
refuses, so `AdoptWorkout`'s `prepare` imports a signed-out workout holding a set an older build stored past the bound,
the account refuses that import, and the copy stays saved for `keep`. `keep`, `restart` and `WorkoutFix` judge every set
of the copy at `sets.<i>.weightKg`, so the person brings the load within the bound in the fix editor. What a write
leaves as it stood keeps its load: `CorrectSet` of a set's reps, a line a save or a revision leaves untouched, and
`StartSession`, which freezes a routine's targets as they stand. A record stored past the bound decodes and reads as it
stands, every read and total finite or null (`training-reads.json`). The server's binding holds the bound on the same
terms (engine A.2): an entry a write leaves as it stood keeps what it held, and a set keeps a load the write does not
change.

`RoutineEntry` has `exerciseId`, optional `sets` and optional `restSeconds`.
`ImportCoachRoutineBatch` takes the captured replica, full result identity, a supplied SHA-256 fingerprint of the normalized payload, a bounded device receipt key, preassigned routine identities and required custom movements. The adapter derives `rack:coachImport` plus 48 lowercase hexadecimal SHA-256 digits from the result identity; its 59-character rack suffix fits the existing device-key grammar. One Plan writes every record and that receipt together. A matching receipt returns the same identities without writes; a full result-identity or fingerprint conflict refuses. Receipt keys are separate per result so Add preserves unrelated account and anonymous receipts. Record-identity adoption rewrites the receipt's routine and movement references while retaining its fingerprint. Swift also replays, without writing, a result an earlier iOS build imported under the single `rack:coachOnboarding` key.
A `SetTarget` has optional `reps` and `weightKg`; omission means max reps or last load.
Absent sets mean an open line. `SessionPlan` is `{routine,entries}`: the routine's as the start took them, then
as the lifter and applied workout proposals revise it while the workout is open. `plan` is a session's one
writable field; its check bounds `entries` to 0–50 (`session.plan.entries`), and a revision validates the
entries its operations wrote as routine entries (`routine.*` rules, at `plan.entries.<i>`). An untouched entry
stands as stored. `planRevision` and `routineRevision` are server fields outside the session's fields.
`WorkoutProposal` carries `sessionId`, `summary`, `changes`, `door`, `connection` and `agent`, with a
proposal's specs under `workoutProposal.*`. A session's malformed
frozen plan stays in its fields through closure and correction and cannot block editing sets or removal.

**Rest target.** `RestTarget` (`{planEntry?, sinceMs}`, the rest preference read from the drawn `prefs` record) is the
plan entry's `restSeconds`, else the preference's `restSeconds`, else none: `{seconds, reached}` or `null`. `reached`
turns true the moment `sinceMs` comes to `seconds × 1000`, and stays true past it.

`ImportedSet` carries `id,exerciseId,weightKg,reps,completedAt` and optional `note`.
`CorrectedSet` adds required `setNumber`. `CorrectSession` can preserve unnamed sets with `preserveOtherSets: true`.
Command arguments retain their raw loads and an omitted versus a named `note` for
receipt identity. Predictions use checked, rounded values and never invent serials.

Optional read-only fields are `Routine.revision/createdEntries/createdDoor`,
`Proposal.baseRevision/baseName/changeCount/threadId/state/supersededBy/settledAt`,
`Note.updatedAt` and `RoutineCreation.snapshot` (exact JSON). `RoutineCreation` is decoded
separately and is outside the v4 rule book because v4 has no such type.

## Actions

| Action | Input | Result |
|---|---|---|
| `SaveRoutine`, `SavePreferences` | Editor fields; vectors open the drawn entity or a new blank draft | `{values,exists}` from the draft save |
| `SaveRestSettings` | `{restSeconds?, restSound?}`; `restSeconds` null is Off, and a setting left out keeps the stored one. It opens the drawn record or a new blank draft as it loads | `{values,exists}` from the draft save; it writes the rest settings it changed, nothing when none changed |
| `SaveRoutinePlan` | `{base,current,isNew,movements:[{base,current}]}`; routine values use `{id,fields}`, movement values use `{id,fields,loadCount?}`, and a new movement has `base:null`. Omitted count means two for dumbbells; other equipment always uses one. | Routine id; one atomic gesture for touched routine fields and staged catalogue identity. Checks captured bases, guards changed fields and target load units, omits removed movements. Device-only former names are excluded from the shared gesture. |
| `SaveWeighIn` | `{day,kg}`; vectors open the drawn day or a new blank draft | `{id,fields}`; every save writes the whole fact with the save's moment |
| `DeleteRoutine`, `DeleteSet`, `DeleteWeighIn` | `{id}` or `{day}` | `null`; held, with Undo on a real engine |
| `ReorderRoutines` | `{order:[routineId]}` | `null`; a complete permutation, changed positions only |
| `CreateExercise` | `{exercise:{id,fields},loadCount?}`; `loadCount` is how many dumbbells a dumbbell movement holds, two when absent | Exercise id; a dumbbell movement holding one also writes `exerciseName` `{loadCount:1}` under the new id in the same gesture |
| `RenameExercise` | `{id,name}` | `null`; a custom rename, or a seed override writing `{name}` alone over any equipment or count it holds |
| `SaveNoteCall` | `{note:{id,fields}}` | Call id, or the stored note with the same words |
| `MoveNote` | `{id,below}`; `below:null` means the top | `null`; only the moved note's order changes, a drop in place writes nothing |
| `StartSession` | `{id,routineId?,startedAt?}` | Predicted session id; sends `joinOpenSession:false`. A replay of its own id is `unchanged`; otherwise a session `drawn` holds open, by the stale rule over the `stored` sets, refuses it `sessionOpen`: a set held for deletion has not been sent, so its workout is still open on the account |
| `FinishSession` | `{id,finishedAt?}`; without `finishedAt` it finishes at the later of now and the workout's last activity (its last `stored` set's `completedAt`, else its start), and a `finishedAt` before that is `badInstant` | `null` |
| `AppendSet`, `CorrectSet` | `{set:{id,fields}}` | Set id or `null` |
| `AppendSet.recorded`, `CorrectSet.recorded`, `ImportSession.recorded`, `CorrectSession.recorded` | as the action | as the action; the replay of a recorded fact, never refused by the load floor and held to the load bound |
| `DiscardSession` | `{id}` | `null`; held, refuses an active non-stale session |
| `ImportSession` | `{id,routineId?,startedAt,finishedAt,sets:[ImportedSet]}` | Session id |
| `CorrectSession` | `{sessionId,requestId,startedAt,finishedAt,routineName,sets:[CorrectedSet],preserveOtherSets?}` | `null` |
| `AdoptWorkout` | `{id, mode: "keep" \| "restart", revised?}` over the saved copy under `rack:adoption` | `null`; keep imports the copy after the phone's checks (window, past now, movements, crossing); restart queues the start and every set in one plan or refuses the first set the phone would |
| `RecoverStrandedSets` | `{id, placement: "intoWorkout" \| "separately", revised?}` | `null`; the window's sets append to an open workout or correct into a finished one; the rest become a saved copy of their own with its import queued |
| `DiscardSignedOutWorkout` | `{id}` | `null`; the copy leaves the device key |
| `SaveRefusedStart` | `{notice}`, a `gym.start` refused `session-open` in the kit's notice form, its sets folded into its dependents | `null`; the start's workout as it predicted it (`historyRoutineId` its `routineId`), finished where a folded `gym.finish` says, with every set born in the notice as its last write there left it and a set deleted there left out, saved beside the other copies; nothing for another notice, a notice holding no set, a copy already saved or a workout the log holds |
| `ProposeRoutine` | `{id,routineId,name,entries,summary,removing?}` | Proposal id; guards routine name and entries |
| `ApplyProposal`, `DismissProposal` | `{id}` | `null` |
| `ReviseWorkoutPlan` | `{sessionId,base,operations}`; `base` is the plan the editor read, `operations` a non-empty list applied in order (below) | `null`; one guarded write of the whole `plan`, or nothing when the plan stands |
| `ProposeWorkout` | `{id,sessionId,entries,summary}`; `entries` is the whole plan proposed | Proposal id; the diff against the stored plan, guarding `plan`; the stored plan makes no proposal |
| `ApplyWorkoutProposal`, `DismissWorkoutProposal` | `{id}` | `null`; apply predicts the settled state and the session's `plan` |
| `OpenTurn` | `{thread?,question,pictures?}`; `pictures` are `{id,mediaType,localOnly?}`; `ids` mint the thread when none is named, the lifter's message, then the Coach message | `{thread,lifter,coach}`; one gesture of the thread, the two messages and the `runningTurn` device row |
| `EndTurn` | `{message,state,text?,truncated?}`; `text` absent keeps the partial text | `null`; one gesture of `state`, `text` as `CoachRules.held` holds it, `receipt` and `truncated` with `runningTurn` and `runningRound` cleared unless `runningTurn` names another turn, or nothing once a writer ended the turn; `truncated` is `true` when the end asks it, when the bound cut the text or when the message holds `true`, so no end writes `false` over a stored `true`; `gone` for a message `drawn` lacks or a lifter's; `coach-message-unreadable` for a message its writer has not ended whose `calls` or `receipt` do not decode |
| `FailTurn` | `{message}`, a turn whose end the record refused | `null`; `state: failed` alone, with `runningTurn` and `runningRound` cleared unless `runningTurn` names another turn, over a running message or one another device marked `interrupted`, its `calls` read or not; `gone` for a message `drawn` lacks or a lifter's; nothing once a writer ended the turn |
| `BeginRound` | `{message,callId,bytesBefore}` | `null`; the `runningRound` device row `{message,callId,bytesBefore}`, nothing when it already holds them; `gone` for a message `drawn` lacks or a lifter's, `message-final` unless the message is its writer's to answer, as `StreamTurnText` says, and `runningTurn` names it |
| `StreamTurnText` | `{message,text}` | `null`; the message's `text` as `CoachRules.held` holds it, and `truncated: true` in the same write when the bound cut it and the message does not hold `true` already; nothing when the message holds both; never `truncated: false`; `gone` for a message `drawn` lacks or a lifter's; nothing unless the message is this replica's and its writer has not ended it: `running`, or `interrupted` by another device while `runningTurn` names it (the writer's own end clears `runningTurn`) |
| `RunAbility` | `{message,seat,call:{round?,callId,name,input}}`, the catalog `catalog-3.json`; `round` is the 22-character AI service `callId` of the round that delivered the call and `callId` the model's tool-use id, and a context read the turn makes at its opening has no `round` and the `callId` `context-<ability>` | as `abilities-3/` answers, `{result,sha256}` or `{refused}`, with the call on the message, its record holding `round` when a round delivered it; a call is the pair `(round,callId)`, so its ordinal, its record's place and a run again under it are matched on both, the same `callId` in two rounds is two calls, and a record with no `round` (a context read, or a call recorded before calls named their round) is another call than any a round delivered; a recorded call whose `outcome` this build does not know reads as `refused`, admitted, so it keeps its ordinal; `message-final` unless the message is its writer's to answer, as `StreamTurnText` says; then `coach-message-unreadable`, before any gate or record, when the message's `calls` or `receipt` do not decode |
| `RecordShareCall` | `{message,call:{round?,callId,name,input},outcome}`; `name` a share the Share door makes (`share_session`, `share_log`, `revoke_share`), `outcome` `{result}`, the door's answer, or `{refused}`, its code | as `RunAbility`: the call recorded on the message with the door's outcome, and its refusals, `coach-message-unreadable` included |
| `RecoverMark` | `{}` over the `runningTurn` and `runningRound` device rows | `{turnId,callId,textBytesBeforeRound}`; a round counts only when its `message` is `runningTurn` and it holds `callId` of 22 base64url characters and an integer `bytesBefore` in 0..131072; any other round row is no round (`callId` null, 0 bytes) and the decision clears it |
| `ForgetRunningTurn` | `{message}` | `null`; `runningTurn` and `runningRound` cleared when `runningTurn` names the message, otherwise nothing |
| `WithdrawTurn` | `{thread,lifter,coach}` | the picture ids removed; the turn's messages, their local pictures, the thread when it held nothing else, and `runningTurn` and `runningRound` cleared |
| `DeleteConversation` | `{thread}` | the picture ids removed; the thread, its messages, their local pictures, and `runningTurn` and `runningRound` cleared when `runningTurn` names one of its messages |
| `AbilityCall.recorded` | `{message:{id,fields},call}`, with no records: a pure rule; a `call` whose `outcome` this build does not know reads as `refused` | `{recorded,callsBytes}`: the first form the message's calls hold within 32,768 UTF-8 bytes of JCS, in order whole (the read less the rows earlier `ok` calls hold by identity), without `input`, its read as counts alone (`readTruncated`), refused `coach-turn-volume` with its `round`, id and name alone, or `null`; `callsBytes` is the calls' size after it |
| `ReadServed.week` | `{at}`, with no records: a pure rule | `{week}`: the Monday 00:00 UTC at or before `at`, at least 1 |
| `CoachRules.held` | `{answer}`, with no records: a pure rule | `{held,truncated}`: the text a Coach message holds of the answer: every U+0000 removed, which the text rule refuses, then whole within 131,072 UTF-8 bytes or cut at the last boundary between two Unicode scalars within them, so a combining mark across the bound goes and the character it marks stays; `truncated` when the bound cut it |

**Plan operations.** Each names an entry by its `index` in the plan and a planned set by `set`, both from 0:
`{op:"retarget",index,set,target:{reps?,weightKg?}}` replaces one planned set's target;
`{op:"add_set",index}` appends a copy of the last target, `{}` on an open line; `{op:"remove_set",index,set}`
removes one, and the last one leaves an open line; `{op:"swap",index,exerciseId}` puts a movement in the entry's
place with its planned sets and rest, keeping loads only when `Readout.loadUnit` of the two movements is equal
and otherwise dropping every `weightKg`; `{op:"add_movement",exerciseId}` appends an open line;
`{op:"remove_movement",index}`; `{op:"set_rest",index,restSeconds}`, null for the rest preference.

**Plan rules.** In order: a session `drawn` lacks is `gone`; a finished session, or one the client stale rule
closes over its `stored` sets (a held delete of its last set keeps it open), is `sessionFinished`; a session with no plan is `session.plan.absent`; a stored plan unequal to
`base` is `stale`. Then per operation: an index or set the entry
lacks is `session.plan.operation` (`outOfRange`, at `operations.<k>`); an entry whose movement has a set alive
in `drawn` or `stored` is `planLogged` with `{exerciseId}`; a target movement neither a seed nor drawn is
`unknownExercise`; one the plan already names is `session.plan.duplicate` (at `operations.<k>.exerciseId`);
one with a logged set is `planLogged`. Then the bounds. `ProposeWorkout` reads the same session rules, then
validates the proposal, then refuses an unknown movement, a duplicate entry (at `entries.<i>.exerciseId`) and a
changed logged movement, the first in the order the stored and then the proposed plan name movements, its
refusals about the proposal. Applying a pending workout proposal is refused `proposalSuperseded` with reason
`workout-finished` when its session is closed, `workout-changed` when `planRevision` (1 when unset) is not its
`baseRevision` or when its diff, recomputed against the `stored` plan, is not its `changes` (kept lines included),
and `workout-moved` when a movement it changes has a logged set; `replaced` and `workout-changed` name a superseded one with and without `supersededBy`.
The recomputed diff is INV-9 applied to a plan edit the server has not confirmed: `stored` holds that edit and
moves no `planRevision`, so it still decides, and the phone omits an Apply the server would refuse once the edit
lands. No plan operation reorders movements; an unsent Apply of a proposal that only reorders them leaves an
identical diff, so a second proposal reads current until the server's revision arrives.

A decision is `{decision:{write:{gesture,result}}}`, `{decision:{unchanged:{result}}}` or
`{decision:{refuse:<GymRefusal>}}`. The gym refusal is `{invalid:<violation>}`, or
`stale/gone/taken/future:{subject,path}`, `full:{type,cap,path}`, or one of
`sessionFinished/sessionOpen/sessionOverlap/payloadConflict/unknownExercise/badInstant/proposalSettled/proposalSuperseded/other`
holding the complete `{code,subject,detail,path}`; `planLogged` is `plan-logged`'s, its detail
`{exerciseId}`. Predicted and notice paths retain their meaning.

## Proposal state

`StateRefusal` (`{proposal, routine?, confirmedRoutine?, routineVisible?, applying}` → `{refusal}`) and `OutOfDate`
(the same input without `applying` → `{outOfDate}`) read a proposal with its routine as the phone stores it, as the log
last confirmed it (`confirmedRoutine`, the stored routine when absent) and whether it is in sight (`routineVisible`,
true when absent). Applying a pending proposal is refused `proposalSuperseded` with reason `routine-changed` when the
routine's revision moved or its name or movements differ from the confirmed copy, an edit the log will count before it
reads the decision; a reorder alone does not refuse. It is refused `gone` when the routine is absent or out of sight.
`ApplyProposal` and `DismissProposal` read the confirmed routine only while it is visible: a dead confirmed row has no
fields to read and is no confirmed copy.
Turning down ignores both. A proposal is out of date when it is superseded, replaced, or pending with its Apply refused.

## Change blocks

`ChangeBlocks` (`{proposal, routine?, units?, each?}` → `{blocks, unchanged}`) reads a proposal as its card draws it.
Blocks list a new name, then movements that only moved, changed movements, removals and additions, each kind in the
proposal's order; `unchanged` counts the movements it keeps in place. A move is read against the routine only while the
proposal is pending: a movement whose place is the same in the routine and the proposal never moved; of the rest, those
in the longest run that keeps the routine's order stand — of equal runs, the one whose routine places come first — and
every other kept movement moved, *Order 3rd → 1st*. A moved
and retargeted movement is one changed block with its order first. A field is `{label, before, after, state}`: no
before is new, no after is gone, equal is same. While every set on both sides is the same a movement reads *Sets*,
*Reps* (*Max* with none) and *Load* (only when a side has a weight; *Last time* with none); once sets differ it reads
*Set N* per set, *5 × 80 kg* (*8 reps* unweighted); an open side reads one *Target* line, *None* against *3 × 10* or
*3 × 5 at 80 kg*; a changed rest reads *Rest*, in seconds under two minutes (*60 s*, *90 s*), whole minutes from two (*2 min*), else seconds, or *Default*. Loads format through `Readout.weight` in the
requested units, *each* for a movement in `each`. A removal proposal has no blocks.

## Reads

`WorkoutRecovery` (read scene with `input.notices` in the kit's notice form, `dismissed?` added) lists a row per
saved copy the account has not taken: the newest live notice it owns names the reason, else the phone's import
checks, else `unsent`; a landed copy's row holds the saved sets the log does not draw, and none when every set is
drawn. `owns` answers whether a notice is the copy's: its import, start or correction, or the creation of one of its
sets. `WorkoutFix` opens the review's row (a landed copy edits its stranded sets alone) and reports its live refusal.

`TrainingLog` draws local staleness without submitting `gym.closeStale`, hides sets with an absent
parent and orders ties by id. `SessionRules` pins the four-hour boundary, late-set admission,
finish behavior, start bounds, the finish bounds (`canFinishAt` over the read's `stored` sets: no earlier than the
start or the last set) and half-open overlap. `SetRules` pins next-number overflow.

`LastTime` selects the latest finished movement session; it is unread when it found none and the account's history
is not all here. `Prefill` follows ordered targets, last-time rows and today's sets. A scheme is straight when its
sets agree, loads compared on the ladder's grid (`SetTarget.straight`); an open line is straight. `ExpectedLoads` is
the load the plan expects at every set still to lift, the set in hand first: the target's own, else last time's as the
prefill resolves a "last" target with nothing logged today; today's sets never enter it, and a load that would come from
an unread last time is null. `SessionReadout` provides duration, set
and movement counts, volume and the session estimate. `StatsProgress` groups
finished facts in total order, with full-precision estimate values. `MovementProgress`
provides twelve-week/all windows, best, heaviest, most reps, record steps, sparse-chart eligibility
and gaps; the twelve-week window starts 84 days before today (`windowStart`). All estimates use `GymEstimate`: positive load, 1–10 reps;
one rep is the load itself, otherwise Epley. Incomplete history does not assert a best or absence.
Estimate ordering compares exact cent-load scores: load in cents multiplied by 30 for one rep or
by `30 + reps` otherwise. Equal scores retain the earliest session, then lowest session identity;
within a session, the lowest set identity wins.
`BodyweightReps` exposes the independent zero-load repetition fact of each session and its best
in the requested window. Higher assisted repetitions or equally repeated added load never replace
that fact; the all-load `mostReps` read retains its own ordering. Partial history has facts but no best.
`ProgressRecords` (`input:{}`) is the log's new bests. A movement's first estimate is its baseline, never a new best;
a later estimate is a new best when, stated to a tenth of a kilogram, it beats the best before it as stated. Each names
its session, the best it beat (`previous`), its stated `estimate` and its `gain` over that best to a tenth; the read
also lists the sessions that set one. Partial history has none. A slight workout (fewer than four sets) sets new
bests and record steps like any other: slightness silences only its review, which states no `record` or `against`,
and so the session summary's `record`. It runs in all three; the web's log weaves no new
bests yet.

`PlanChanges` (`{sessionId}` → `{changes,changeCount,offer}`) is the receipt's card, drawn only for a workout whose
own plan changed: the server's `planRevision` is set. It is the proposal diff of the session's plan against its
routine as drawn, with R118's count and no name term; `offer` is `save` when the routine's `revision` equals the
session's `routineRevision`, `routineChanged` when both are known and differ, and `none` when either is unknown — the
changes still listed, neither save nor sentence offered. With no changes it is `none` when `planRevision` is unset
(a routine that moved under an unedited plan, or a plan edit the server has not stamped yet), when the plan matches,
has no routine or does not exist. iOS also hands this read the plan the workout started with, which the phone that made
its first change keeps on the device until the receipt closes: the changes are then that plan's, before the stamp and
whatever became of the routine, and `offer` is `save` only while the routine also still reads as that plan, since an
edit the server has not stamped moves no revision. iOS names the changes that moved, for the receipt to say. No vector
carries either. `WorkoutOutOfDate` (`{id}` →
`{outOfDate}`) is null for a current, applied or dismissed proposal, else `{reason}` with apply's reasons,
`workout-moved` naming the movement as `exerciseId`.

`TrainingHistory` composes the mirror documents through the same entities and reads. Its vectors use
`input:{method,args}` and preserve catalogue and routine joins, proposal provenance, last-set selection,
session summaries, reviews, record details and weekly totals. The last-time and record documents list a day's
sets in logged order (`completedAt`, then identity), as every read does: a set number is the server's serial and
absent until it answers. A record's `recentDays` are the movement's ten newest finished days (`recentDays`). History filters apply before summary and
facet aggregation; only the returned session page uses the cursor and limit. Equal session timestamps
sort by ascending identity, and the next page excludes identities through `beforeId`. Tonnage sums
loads in their storage quanta; estimates retain full precision. Record steps include the first baseline.
The training-read cases include complete mirror documents, adversarial read scenes and one override scene
read through history, session summaries, exercise documents, `SessionReadout` and `TrainingLog`.

The engines accept create/update/write/removal predictions. Omitted sets in completed-session
replacement and a proposal-removed routine disappear locally while their command is pending;
a refusal restores them. Joined session identities and pending
set parents reconcile through the engine's write map. UI callers read the view again after resolution.

Start, import and completed-session correction defer receipt-sensitive life, ownership, open state,
clock and overlap checks to the server. Import and start accept a matching stored receipt first; correction checks session life before its receipt.
Intrinsic instant bounds, payload intervals, identities and counts still validate locally.
