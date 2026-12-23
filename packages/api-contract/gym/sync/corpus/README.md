# Gym's sync corpus

The vectors of gym's sync, run against `../gym.registry.json` and gym's product binding (engine.md Appendix A.2).
`../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and they are
never edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and `--check` fails
while they differ from what the reference generates. Their conventions, constants and client-step language are the
engine corpus's ([../../../sync/corpus/README.md](../../../sync/corpus/README.md)).

## The binding

The rules below are the ones the reference models; A.2 also specifies gym's server-origin doors (MCP, the server Coach
and the import door).

**Product state.** Gym's `product` in the server state holds the seed catalog, the command receipts
only:

```ts
product: {
  seeds: {[exerciseId]: {name}},                                  // the global catalog, outside every scope
  starts?: {[scopeKey]: {[calledSessionId]: resolvedSessionId}},   // gym.start: a create maps id → id, a join id → the open one
  imports?: {[scopeKey]: {[sessionId]: args}},                     // gym.importSession: the raw arguments
  corrections?: {[scopeKey]: {[requestId]: {sessionId, args}}},    // gym.correctSession
  proposalApplies?: {[scopeKey]: {[proposalId]: true}}            // successful gym.applyProposal, retained after proposal death
}
```

R118's routine revision/count, frozen proposal base/count and note content time are server-written
registers on the rows. `routineCreation.snapshot` is an independent immutable register over the
existing Coach receipt table, with no life or live-routine reference.

A seed exercise id is `foreign` to every account (§4.2): the binding's `elsewhere` reports it held
outside every scope. A proposal's unset `state` reads as `pending`, the registry's `default`.

**Commands** (in `self/gym`):
- `gym.closeStale {}` (server-internal, `beforePull`): the open session (alive, `finishedAt` unset) whose
  last activity, its last alive set's `completedAt` else its `startedAt`, is 4 h (14 400 000 ms) or more
  before `serverNow` gets `finishedAt :=` that activity and `closedBy := stale`; write `[]`.
- `gym.start {id, routineId?, startedAt, joinOpenSession}`: first the close above, in the same intent.
  1. A start receipt for `id`, or else a session of the caller's scope under `id`, alive or dead, names
     the session `R`: `ok`; write `[{t: "session", id: R, born}]`, with `from: id` when `R ≠ id`, while `R`
     is alive, else `[]`.
  2. An open session `o`: with `joinOpenSession: true`, record `id → o` and write
     `[{t: "session", id: o, from: id, born}]`; otherwise `session-open`.
  3. Otherwise create session `id` with `startedAt` and record `id → id`. With `routineId`: while that
     routine is alive, `routineId`, `historyRoutineId :=` it and `plan := {routine: its name, entries: its
     entries}`; otherwise `routineId` and `plan` null. The write map names every field written.
- `gym.importSession {id, routineId?, startedAt, finishedAt, sets}`: first the close.
  1. An import receipt for `id`: equal arguments → `ok`, writing the session and its sets still alive;
     other arguments → `payload-conflict`. A session of the caller's scope under `id` that no import
     made → `payload-conflict`; a `foreign` one → `id-taken`.
  2. Two sets with one id → `invalid`. `finishedAt < startedAt`, `finishedAt > serverNow`, or a set
     outside `[startedAt, finishedAt]` → `bad-instant`.
  3. A crossing → `session-overlap` with detail `{sessionId}`: the earliest (by `startedAt`, then id)
     other finished session whose span crosses the import's, a span being `[startedAt,
     max(finishedAt, startedAt + 1))`.
  4. Otherwise create the session finished (`closedBy: finish`, `routineId` and `plan` as `gym.start`
     gives them) and its sets, `note` default `""`, numbered in argument order; record the receipt.
- `gym.correctSession {sessionId, requestId, startedAt, finishedAt, routineName, sets, preserveOtherSets?}`: no close.
  1. The session absent or `foreign` → `unknown-record`; dead → `record-dead`.
  2. A correction receipt for `requestId`: same session and equal arguments → `ok`, writing the
     session and its named sets still alive; otherwise `payload-conflict`.
  3. `finishedAt` unset → `session-open`. No set, two sets with one id, or two with one
     `(exerciseId, setNumber)`, or a set number outside 1–2 147 483 647 → `invalid`. Instants as for the import → `bad-instant`; a crossing →
     `session-overlap`.
  4. The session takes `startedAt`, `finishedAt`, `closedBy: finish` and `displayName := routineName`.
     A named set standing in the session keeps its movement (another → `invalid`), takes
     `weightKg`, `reps`, `completedAt` and `setNumber`, and `note` only when named. A new one
     is created with its `setNumber`. Every standing set left out dies
     unless optional `preserveOtherSets` is true. That mode leaves unnamed rows unchanged; their
     numbers must not collide with named sets, and their times must remain within the interval.
     The 200-set limit applies to the argument. Record the receipt.
- `gym.finish {sessionId, finishedAt}`: absent or `foreign` → `unknown-record`; dead → `record-dead`;
  `finishedAt` zero or before `startedAt` → `bad-instant`. Unfinished → `finishedAt` and `closedBy:
  finish`. Closed `stale` at `f` → `closedBy: finish` and `finishedAt := f` when `finishedAt > f + 4 h`,
  else `max(f, finishedAt)`. Otherwise (closed `finish`, or finished with `closedBy` unset) `ok`, write
  `[]`.
- `gym.applyProposal {proposalId}`, `gym.dismissProposal {proposalId}`: an account-owned apply
  receipt answers Apply `ok`, write `[]`, before guards or identity checks, including after proposal
  death or an epoch change. Without that receipt, absent or `foreign` → `unknown-record`; dead → `record-dead`.
  - Apply: `applied` → `ok`, write `[]`; `dismissed` → `proposal-settled` `{state}`; `superseded` →
    `proposal-superseded` `{reason}`; pending with the routine's revision ≠ its base revision →
    `proposal-superseded` `{reason: "routine-changed"}`, leaving pending and `settledAt` unchanged. Otherwise `state := applied`, `settledAt := serverNow`, and a
    revise writes the routine's `name := proposedName` and `entries :=` its changes other than `removed`,
    in order, each `{exerciseId, ...after}`; a removal kills the routine. Every successful Apply
    records its receipt atomically with these effects; replay changes neither records nor receipts.
  - Dismiss: `dismissed` → `ok`, write `[]`; `applied` → `proposal-settled` `{state}`; `superseded` →
    `proposal-superseded` `{reason}`; otherwise `state := dismissed`, `settledAt := serverNow`. No revision check.
  - `reason`: `replaced` when `supersededBy` is set; else `routine-changed` when the routine's revision
    ≠ the proposal's base revision; else `superseded`.

**Checks**, record by record in intent order, on stored records with joined records and earlier
staged effects over them. Routine revisions are projected from the joined documents before proposal
bases are captured:
- **Set.** A supplied or automatic `setNumber` outside 1–2 147 483 647 → `invalid`. Automatic
  numbering reads stored alive sets and earlier numbered new sets, including a stored set deleted
  by the intent. A create that is not a command's, in an alive session with `finishedAt` set: closed `stale`
  and `completedAt ≤ finishedAt + 4 h` lands and moves `finishedAt` to `max(finishedAt, completedAt)`;
  otherwise `session-finished`. Then any set create whose `exerciseId` is neither a seed nor an alive
  exercise of the scope → `unknown-exercise`. A delta, not a command's, that writes `completedAt` of a
  standing set → `invalid`.
- **Session.** A create that is not a command's → `invalid`. A death of a session with `finishedAt`
  unset whose last activity is less than 4 h before `serverNow` → `session-open`; a death kills the
  session's alive sets.
- **Routine.** A create, or a change of `entries`, needs one entry or more, no `sets: []` (else
  `invalid`) and every entry's `exerciseId` a seed or an alive exercise of the scope (else
  `unknown-exercise`). A create takes revision 1; a change of `name` or `entries` adds 1 and writes
  `state := superseded`, `settledAt := serverNow` on every alive pending proposal of the routine (no
  `supersededBy`). A death kills the routine's proposals and writes `routineId := null` on its sessions. R118 emits
  server `revision`/`createdEntries` fields; an ask create freezes an independent `routineCreation`
  snapshot which survives that death. Equal or losing writes and position-only edits move no revision.
- **Exercise.** A death → `invalid`. A create without `stepKg` → `invalid`. A change of `name` writes
  `aliases := [the name it replaced, ...the aliases without that name or the new one]`, at most 5.
- **ExerciseName.** Keyed by a seed: a change of the displayed name (the register, else the seed's name)
  writes `aliases` as for an exercise. Keyed by a custom movement alive in the joined rows (stored, or
  created in the same intent, in either order): only `equipment` and `loadCount`, and a `name` → `invalid`.
  Keyed by any other id → `invalid`. A null `name`, `equipment` or `loadCount` → `invalid`.
- **Note.** Create or a net title/body value change writes server `updatedAt := serverNow`. Reorder,
  equal-value restamp, losing writes and retries preserve it, although `ru` can move.
- **Weighin.** An alive put of a day later than the UTC date of `serverNow + 86 400 000` → `bad-instant`.
- **Thread.** A create without `title` → `invalid`. A death kills the conversation's alive messages and writes
  `threadId := null` on every alive proposal naming it.
- **Message.** A create without `role` or `at` → `invalid`. A lifter message (`role: lifter`) carries `threadId`,
  `role`, `text`, `pictures` and `at` only: a delta writing `replica`, `state`, `truncated`, `receipt` or `calls` on
  one → `invalid`, and a `text` beyond 8,000 UTF-8 bytes → `invalid`. A Coach message's create carries `replica`
  (else `invalid`). The `calls` and `receipt` a delta writes take the shapes of
  `../../domain/coach-message.schema.json`, every shape a client writes (else `invalid`), checked before
  finality. `state` is ranked (running 0; interrupted 1; completed, declined, failed, stopped 2), so a
  writer's terminal state beats `interrupted` whatever the stamps; any replica of the account and the server's
  door write `interrupted` on a running message, and a writer's terminal state is admitted from any replica of the
  account, since a moved or re-identified replica pushes its writer's end under another id. Once the stored
  `state` is a writer's terminal state, a delta writing `state`, `text`, `receipt` or `calls` → `message-final`;
  `truncated` and a delete stay admitted.
- **Proposal.** A replica's create needs `door: ask` and `connection` and `agent` unset or `""` (else
  `invalid`), plus guards on both routine `entries` and `name` at their read stamps; moved stamps →
  `stale`. The check requires those stamps to match the joined routine (`invalid`). Every create
  carries the canonical diff: match proposed lines to the first unmatched base occurrence of their
  exercise; equal sides are kept, unequal sides retargeted, unmatched proposed lines added, then
  unmatched base lines removed in base order. A revision leaves 1–50 entries, a nonempty name and no
  empty set scheme; a removal leaves no proposed entries. A forged diff → `invalid`. A create whose
  `routineId` is absent, `foreign` or dead → `unknown-record`. It captures the joined routine’s final
  revision and name as its base and writes `state := superseded`, `supersededBy :=` its id and
  `settledAt := serverNow` on stored and earlier created pending proposals of the same routine, door
  and connection. The last same-key create remains pending. R118 freezes server `baseRevision`, `baseName` and
  `changeCount`: non-kept rows + one rename + each kept row that moved among matched surviving base occurrences: a line at the same
  place in both never moved, a line that crosses one of those moved, and of what is left the longest run in base order stands, the one
  whose places come first of equal runs.
  Settlement preserves those fields; no client re-counts without the frozen base order.
- **Metadata writers.** Public replica/server-door deltas supplying metadata, and every public
  `routineCreation` delta (including an empty one), refuse `invalid`; only the binding writes them.

## `admit.json` (server)

The shape of `admit/*.json`, against gym's registry and binding: `{name, input: {state, origin,
intent, serverNow}, expect: {result, state}}`. The server states hold `acct:A/gym` and `acct:B/gym`.
Their product state's `seeds` give each seed exercise its `name` and `equipment`, and `loadCount: 1` for
a single dumbbell, as the load floor reads them.
Its R118 vectors pin mixed-intent joined bases, forging refusals, no-op and losing writes, content
time after reorder and snapshot retention after routine death.

## The conversation a proposal names

`threadId` on `proposal` and `workoutProposal` is a `ref` to `thread`, so a server can find the proposals a
conversation's death unlinks. It is no parent. A proposal minted in a conversation the account never held, or has
deleted, is admitted, applied, dismissed, superseded and relinked as any other, and keeps the `threadId` it holds. Only
its shape is checked: a value that could be no thread's id is `invalid`, as is any `threadId` a replica writes, since the
field is the server's.

## A seed's first name

An `exerciseName` that holds a loading and no `name` takes its first name as a change: a blank one is `invalid`.

## A create that lacks a register

A create carries every register gym reads its record by (engine.md A.2, "Whole creates"), before any other rule is
asked: a set without `reps`, a movement without `pattern` and a routine without `name` are `invalid`.
