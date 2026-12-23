# Windmill gym service — architecture

Gym's backend, rewritten in Rust from the C++ `backend/products/gym`. Specification:
[gym-service.md](../../docs/foundation/gym-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and its first crate, `domain`: gym's records, rules and reads. It holds no I/O, reads no clock, zone
or random source, names no register stamp, and depends on no crate. The sync binding, storage, the actions and the
doors come later; until they do, nothing calls it.

- **Records** (`workout.rs`, `routine.rs`, `movement.rs`, `proposal.rs`, `note.rs`, `body.rs`, `coach.rs`,
  `plan.rs`): each with private fields, getters, and `with_*` methods for what may change. `LoggedWorkout` is a
  workout with every set logged into it, and the one place its last activity, a stale close and "over" are decided,
  so a pull and a read answer the same. Its sets stand in the order they were done, those of one instant by their
  ids, and every read takes them so. `Span` is the time a workout took and holds the overlap rule. `Diff` is what a
  proposal changes line by line, built from two documents, and the one place its document and change count are read
  back. `Proposal<I>` is what a routine's proposal and a workout's share: its diff, its source, the revision it was
  made over and its state, with the one ladder from pending to applied, dismissed or superseded.
- **Values** (`values.rs`, `ids.rs`, `time.rs`): built only within their bounds, each bound a constant of its type.
  A load is the exception: a record may hold one from before today's bounds, so records carry `HeldLoad`, and only
  `HeldLoad::entered` makes the `Load` a write is judged by. `Held` does the same for a message's calls and receipt.
- **Movements** (`movement.rs`): `Seeds` comes in as a value; `Movements` resolves an id to a `Movement`, a seed or
  the account's own with its override laid over it.
- **Intent** (`intent.rs`): one intent as the rules read it. `Write<R>` is a record created, changed or ended;
  `Written` names the record beside what its rule asks and the two rows cannot say (who made it, whether a guard
  held, whether its name was written). `Named<R>` is what stands under an id a command names, whoever holds it.
- **Rows** (`rows.rs`): the alive records an intent's rules may read, each found by its id, its parent or a
  reference to it.
- **Rules** (`rules/`): one file for each record. A rule is a function of the rows it judges and answers `Changes` or
  a `Refusal`. `consequences.rs` runs them over an intent: each record in its order, each read as the ones before
  left it. `entered_lines.rs` judges the lines a routine or a plan did not hold before.
- **Commands** (`commands/`): one file for each. A command takes what it names as `Named` and answers `Changes`;
  a start answers which workout it began or joined as well.
- **Changes** (`changes.rs`): what a rule or a command decided, in order. Outcomes merge in that order, and the
  binding turns each change into the registers its name says.
- **Refusals** (`errors.rs`): one variant for each decision, worded from the values that made it; `code` is the word
  the wire answers.
- **Reads** (`reads/`): what a person or an agent is told of the log, each from the workouts it is given: the last
  time, a movement's record and progress, a workout's review, the statistics, the log's rows, the history with its
  totals and facets, and the receipt of what a read covered. `Standing` holds the bests of every movement up to a
  point in the log and takes the next workout, so a page of the log is one walk whatever its length.

## Tests

Each rule and command is pinned beside its code. `tests/vectors` claims the server's cases of
[training-reads.json](../../packages/api-contract/gym/domain/training-reads.json) and holds Coach's types to
`coach-message.schema.json`. Loads are compared exactly, so a decoder must read a JSON number to the nearest `f64`:
`serde_json` does so only with its `float_roundtrip` feature.

## Dependency rule

`check-dependencies.sh` holds the crate table of the specification: an edge it does not name fails, and `domain`
depends on no other crate. It also keeps every comment to one line.
