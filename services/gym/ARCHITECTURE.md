# Windmill gym service — architecture

Gym's backend. Specification:
[gym-service.md](../../docs/foundation/gym-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule, and
[RUNBOOK.md](RUNBOOK.md) how it is run.

## What exists

Seven crates. `domain` is gym's records, rules and reads. `binding` answers for gym's registry on the ports of the
[sync library](../../packages/sync/ARCHITECTURE.md), and `storage` keeps gym's own tables in PostgreSQL. With them a gym
write is admitted, stored and pulled. `actions` is what the service's own doors ask for, `mcp` is the 26 tools an agent
calls, `rest` what the share routes answer, and `server` the binary `windmill-gym`, which serves them all. Beside them
stands `tools/copy`, which fills the service's database once.

### `domain`

It holds no I/O, reads no clock, zone or random source, names no register stamp, and depends on no crate.

- **Records** (`workout.rs`, `routine.rs`, `movement.rs`, `proposal.rs`, `note.rs`, `body.rs`, `coach.rs`,
  `plan.rs`): each with private fields, getters, and `with_*` methods for what may change. `LoggedWorkout` is a
  workout with every set logged into it, and the one place its last activity, a stale close and "over" are decided,
  so a pull and a read answer the same. Its sets stand in the order they were done, those of one instant by their
  ids, and every read takes them so. A `LoggedSet` is a set as the log counts it and has no note to ask for. What was
  noted beside it is a `NotedSet`, which whoever logs a set sends and whoever is shown one reads, and a `NotedWorkout`
  is a workout with those. `Span` is the time a workout took and holds the overlap rule. `Diff` is what a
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
  a start answers which workout it began or joined as well. Those a tool's write makes (`create_routine`, `save_note`,
  `propose_routine`, `log_sets` and their like) answer the record to create, or that it stands already.
- **Changes** (`changes.rs`): what a rule or a command decided, in order. Outcomes merge in that order, and the
  binding turns each change into the registers its name says.
- **Refusals** (`errors.rs`): one variant for each decision, worded from the values that made it; `code` is the word
  the wire answers.
- **Reads** (`reads/`): what a person or an agent is told of the log, each from the workouts it is given: the last
  time, a movement's record and progress, a workout's review, the statistics, the log's rows, the history with its
  totals and facets, and the receipt of what a read covered. `Standing` holds the bests of every movement up to a
  point in the log and takes the next workout, so a page of the log is one walk whatever its length.

### `binding`

- **Declarations** (`declarations.rs`): the registry's types as `GymType`, resolved by the library's
  `TypeTable`, and its references as `GymLink`, checked with them. A registry that names more or less does not bind.
- **Codec** (`records.rs`, `wire.rs`, `coach_shapes.rs`, `deltas.rs`): `GymRecord` reads a stored row as a domain
  record, and `ChangeDeltas` writes a domain `Change` as the server's registers. A load from before today's bound is read
  as held. A register a client's create left out is its refusal; one a stored row lacks is a fault that names the row.
- **Reads** (`neighbours.rs`, `stored_rows.rs`): `Neighbours` states what each write reads, from the intent alone, and
  `StoredRows` finds it: by id, by parent or by reference, each row once. No write reads a history.
- **Rules** (`rules.rs`, `intent_writes.rs`): the joined records become a domain `Intent`, the domain settles it over
  what `Neighbours` found, and its changes are the check's effects.
- **Commands** (`commands/`): one file each over `CommandDesk`, which holds what they share: the rows, the two log
  lookups and the receipts. `dispatch.rs` names them all.
- **Projection** (`log_tables.rs`, `projection.rs`): `gym.sessions` and `gym.sets`, a row for each alive workout and set,
  written in the admission's own commit, so in one snapshot or under the account's lock they say what the engine's rows
  say. A rule takes only ids from them and reads the rows again as the engine holds them, because it judges the whole
  record. A read of the log takes its sets themselves: a row of `gym.sets` is a `LoggedSet` whole, at a seventh of the
  memory and without the engine's parsing. It has no note, so what shows one reads it from the engine's rows.
- **Doors** (`door/`): what an action stands on. A `WriteAction` decides over a `HeldAccount`, the account as the admission
  holds it under its lock, and `DoorAdmits` hands the engine what it decided as the call's one intent, or none. A
  `ReadAccount` is the account in one snapshot. `share_tables.rs` is the ports of the two kinds of link: a workout's, and
  the log's with what its snapshots froze. Both are found by their token, in whatever account holds them.
- **Audit** (`audit.rs`): `LogAudit` reads every alive record of an account in one read. It names each that gym does not
  read, by its type, its id and the register it lacks, and rebuilds both tables from the rest to answer what differs.
  `rebuild` is how the copy fills the tables.
- **Receipts** (`receipts.rs`): the one way to know a call that is sent again. A write that carries an id leaves the digest
  of what was sent, so the same body gets the record as it now stands and another body under that id is refused.

### `storage`

`PgWorkouts`, `PgSets`, `PgReceipts`, `PgWorkoutShares`, `PgLogShares` and `PgFrozenWorkouts`, each over its own table, on any of the library's `PgHandle`s: the
admitting transaction, a snapshot or a connection. `MIGRATOR` runs `migrations/` after the library's own. The workouts a span crosses are found
through a GiST index over the span (`btree_gist`, a trusted extension), so an import reads what it crosses and not the
history. A link's row refers to its workout's, so it goes with it. `PgLogShares` keeps its snapshots through
`PgFrozenWorkouts`. Each table of links writes the rows it is given as they are, ended and expired ones too, and reads all
of them back, which is what the copy fills them by.

### `actions`

One file an action, each named for what it does. `Reads` and `Writes` are the two ports a door holds them by.
- **A write** (`writes.rs`) loads what it needs from the held account, asks the domain and answers with the records to
  write and the record as it leaves it. The decision and the write are one admission, so nothing can move between them, and
  no write reads a second time once the lock is gone. `DoorAnswer` tells gym's own refusal from the engine's, which is an
  answer too and never lost. The engine's own fault is neither: it is a failure, with its detail for the log.
- **A read** (`reads.rs`) runs over one snapshot. It says itself whether an abandoned workout is closed first
  (`close_stale.rs`); a read of what a write has just left never does.
- **A whole log** is held whole by whoever reads one, so it is read in a turn of `LogTurns`: by the reads that say they
  need it, by the making of a snapshot, and in `server` by a link. The turn comes before all else, so who waits for it has
  begun nothing. It is let go with the log, and a snapshot's with the write, whose caller may be gone by then.

### `mcp`

Gym's tools behind the shared protocol of [`service_mcp`](../../packages/service/ARCHITECTURE.md).
- **Catalogue** (`catalogue.rs`): `Tool` names the 26, and `Contract` reads what each says, takes, answers and needs from
  `catalog-3.json`, which is built in. A tool the file does not declare stops the start. Names in the descriptions take the
  prefix `gym_`.
- **A call** (`account_gym.rs`): `ToolCall` is one tool, its arguments read whole before anything is asked and its answer made
  through `AccountGym`, the caller's gym. Each tool has its file in `tools/`, and `gym_tools.rs` names them all.
- **Arguments** (`arguments.rs`): a value is built by the domain type that keeps its bound, and a refusal names its path.
- **Refusals** (`refusals.rs`): the one place they are worded. A load past its bound or under its movement's floor has a code
  of its own, `load-bound` and `load-floor`, and so has a proposal that takes out other movements than its call named,
  `removes-differ`, as on every device. The next step it advises is chosen from the tool and what
  the tool met. The service's own failure tells its detail to the log alone.
- **Shapes** (`shapes.rs`): the answers, each made from its entity.

### `rest`

What the share routes answer, one shape a file, each made from its entity: a workout's link (`workout_share.rs`), the
workout it opens (`shared_workout.rs`), a link to the log (`log_share.rs`), the history it opens (`history.rs`) and the
progress beside it (`progress.rs`). The bodies are
[gym-history.md](../../packages/api-contract/gym-history.md)'s. None names the owner or holds a plan. A shared workout
keeps what was noted on its sets, as it always has; a shared log holds no note.

### `server`

What every product's service has around its product is
[`service_shell`](../../packages/service/ARCHITECTURE.md)'s, which builds every path, variable and operation from `GYM`
(`product.rs`: the name and the ports 8088 and 8089). The variables and the telemetry under it are `service_process`'s. This
crate is what gym adds.
- **Service** (`service.rs`): `Service::start` reads as a list of what gym is: its binding and schema given to
  `Host::start`, then the share routes and the tools, each composed from what the host lends. Two tools run at once
  (`TOOLS_AT_ONCE`) and one whole log is read at once (`LOGS_AT_ONCE`), which the sum of the service's memory rests on
  ([RUNBOOK.md](RUNBOOK.md#memory)).
- **The line to a whole log** (`log_line.rs`): the `LogTurns` that the tools, the links (`public/shared_reads.rs`) and the
  route that makes a snapshot are all given. The links have a line of their own before it, and always take the two in that
  order.
- **Connections:** the container bounds what the kernel holds of each to 64 KiB each way, so that the service's memory is a
  sum ([RUNBOOK.md](RUNBOOK.md#memory)). That is safe because both ends of each are on one host, Sentry's short reports
  aside: over a longer way a connection carries no more than its buffer at each round trip.
- **The engine's writes** (`engine_writes.rs`): `EngineWrites` is the actions' `Writes`: one call of the engine, on a turn of
  its account's share of the threads. The share routes hold one and the tools another, each with its own share.
- **The share routes** (`public/routes/`): one file a route. The shell's `AppAdmission` tells whose request it is; a route a
  link opens asks for nobody. `AppRoute` answers and logs each once, as `gym.rest.<route>`, with its outcome, status and
  time and nothing of what was asked: a refusal's sentence, which may quote the path, is told to the caller alone.
- **What links open** (`public/shared_reads.rs`): `SharedReads` holds the two reads by a link, which pass the shell's
  `HeavyReads` one at a time and share its room by the address that asks, as anyone may. What it reads comes with its
  `ReaderTurn`, by which alone it is answered. The answer is `no-store`, and its address, which holds the token, is told to
  no other site.
- **Time zones** (`public/time_zone.rs`): a history's months are counted in the zone it is asked in, by the names of a
  library that carries its own list, so the image needs none.

### `tools/copy`

The one-off copy of the specification's §9, deleted once the switch is checked. `gym-copy` reads a C++ server's answers from
its stdin, one a line, as [pull.py](../../tools/products-copy/README.md) writes them, with `SOURCE_DATABASE_URL` and
`DATABASE_URL` set, and writes its report to stdout:
- `copy.rs` is the copy, step by step; `report.rs` names the step it reached, how it ended, and what it leaves behind.
- `pulls.rs` reads the pulls and `source.rs` the C++ tables beside them, which `counts.rs` counts by type;
  `SourceGym::prove` holds one to the other.
- `import.rs` reads each record by the service's registry and writes the library's import form.
- `links.rs` holds the share links in the C++ server's terms. `GymLinks` is what the service makes of them, and what it reads
  back is put into those terms again, so the verification holds both ways of the mapping to the source.
- `verification.rs` reads back what was written, in the transaction that wrote it.

`fixture/generate.py` made `fixture/pulls.jsonl` and `fixture/source.sql` on a C++ server of `main`: two people and one
without a name, every type, every way a record ends, and links that open, were revoked or ran out. The tests copy them, so
CI needs no C++ server.

## Tests

Each rule and command is pinned beside its code. `tests/vectors` claims the server's cases of
[training-reads.json](../../packages/api-contract/gym/domain/training-reads.json) and holds Coach's types to
`coach-message.schema.json`. Loads are compared exactly, so a decoder must read a JSON number to the nearest `f64`:
`serde_json` does so only with its `float_roundtrip` feature.

`crates/storage/tests/rails` drives the binding through the library's engine, on the memory store and, where
`GYM_TEST_DATABASE_URL` names a server, on PostgreSQL in databases it makes and drops:
- **`corpus`** claims every case of [admit.json](../../packages/api-contract/gym/sync/corpus/README.md), the state left
  included.
- **`differential`** replays histories that `fuzz.mjs` draws from the JS reference, a seed each: every answer, the state
  at the end, and an audit that finds nothing. They draw commands with deltas beside them and creates that lack a
  register. `GYM_FUZZ_SEED` and `GYM_FUZZ_HISTORIES` make another or a longer run. It needs Node.
- **`costs`** pins the statements and rows of a set and of an idle pull at 10 and 2 000 workouts.
- **`proposals`** pins what a proposal's answer rests on beside it: its routine, its workout's sets, its movements.
- **`shares`** writes links as the copy will, ended and expired ones too, and reads every one of them back.
- **`tables`** and **`audited`** hold the receipts, an account's erasure, the audit, an import and the overlap's plan.

`tools/copy/tests/postgres` copies the fixture whole, opens every link of it on the copy, spoils the pulls or the source one
way at a time, and spoils what was written before it is verified.

`crates/actions/tests/postgres` runs the writes and the reads over one account on PostgreSQL. `crates/mcp/tests/postgres`
does the same through the tools:
- **`abilities`** claims every case of [abilities-3](../../packages/api-contract/README.md) that a tool serves, what a
  proposal says of its source aside, which names the agent here.
- **`tools`** calls every tool once and holds each whole answer to its schema, and a refusal of each to its sentence.

`tests/api` starts the service whole on PostgreSQL, beside a platform it plays itself, and drives its doors over HTTP: an
agent logs a workout that a pull then shows, the live socket, the stale workout a pull closes, both kinds of link from
making to ending, an account's erasure, and **`lines`**, which writes a secret word everywhere a person can write one and a
weight nobody else has, and finds none of them in what the service logs, nor any link's token.

**No value a person entered prints.** An error tells the kind and the bound it broke, and the value types write their
`Debug` by hand, so a line of a log can hold a workout and tell no weight, count, note or name. A test prints them.

## Dependency rule

`check-dependencies.sh` holds the crate table of the specification: an edge it does not name fails, and `domain`
depends on no other crate. It reads the sources of `binding` and `storage` by the library's product rules: no `sync.*`
table, no advisory lock, no engine module of `sync_postgres`. It also keeps every comment to one line, in `tools` too.
