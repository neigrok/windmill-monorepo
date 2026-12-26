# The gym service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`) and rulings
(`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Designed on 2026-12-22; the switch was made simpler on 2026-12-23 (§3). The service and the copy (§9) are built.
Until the switch gym runs inside the C++ backend on `main`. The work is the node `gym-server` of the Rust
engine tree (`t_b367a955fc55bdce`) and those around it.

**Scope:** `services/gym` is a Rust service that owns everything gym keeps on a server:
- the scope `acct:<A>/gym` and its sync, through the sync-server library ([sync-server.md](sync-server.md));
- the 24 tools an agent calls, behind the one address of [agents-gateway.md](agents-gateway.md);
- the share links, and the history a shared log shows;
- the closing of a workout nobody finished.

**Not here:** What gym's records mean stays in [engine.md](engine.md) A.2 and in the registry
(`packages/api-contract/gym/sync/gym.registry.json`). Coach's turns run on the devices
([gym-coach-on-ai-service.md](gym-coach-on-ai-service.md)); the server holds a conversation's records as it holds
any other. Sessions, OAuth and accounts stay in the C++ backend.

**What it takes from roadmap.** [roadmap-service.md](roadmap-service.md) settled how a product's service is built.
Where this document says nothing, that one holds: credentials (its §8.2), the layer in front of the routes (§8.1),
the internal doors (§8.5) and the MCP protocol (§7.1).

## §1 Why, and what is different from roadmap

The C++ gym works, and its rules are right. Its shape is what a rewrite mends:
- **Every write reads everything.** A check or a command loads every row of all 13 types and every receipt the
  account has (`load` in its `GymProduct.cpp`). Logging one set costs the whole history.
- **Two engines in one process.** `GymDoor` runs its own store, clock and worker pool beside the shared engine.
- **One record, many tables.** 27 tables hold 13 types, six kinds of receipt and the shares. A routine alone takes
  three.
- **Reads that scan.** `get_stats` loads the history before it filters by movement, and `get_last_times` asks once
  for each movement.

One thing sets gym apart from roadmap: **a logged set is somebody's work.** Nothing in this design refuses one without
saying so.

## §2 Principles

- **P-1 A logged set is never dropped in silence.** It lands, or its refusal reaches the person as a notice.
- **P-2 A rule finds by an index and judges by a record.** What a rule has to look for (the open workout, one that
  overlaps, a proposal of a conversation) it finds by a key. What it decides, it decides on the engine's own rows.
- **P-3 The server serves what a device cannot.** A device holds its account's whole log, so REST is left with the
  links people without an account open.
- **P-4 Each thing is written once.** One table for receipts, one file for the seed movements, one form for the
  data as it moves.
- **P-5 The domain is pure.** As roadmap-service.md P-5.

### §2.1 What burns

| C++ today | In the rewrite |
|---|---|
| `GymDoor`'s store, clock and pool | server-origin calls on the one engine (sync-server.md §9.1) |
| `GymFacts`: the whole scope and every receipt, on each intent | the rows §6.2 names |
| 17 typed tables and the `PgGym` mapping | `sync.rows` |
| `gym_write_receipts`, `gym_correction_receipts`, `gym_proposal_applies`, `gym_workout_proposal_applies`, `gym_note_saves`, `gym_exercise_updates` | one table, `gym.receipts` (§6.4) |
| `gym_set_revisions` | gone: its one reader asks whether a set was deleted, which the engine's spent id answers |
| The seed movements as rows of `schema.sql`, repeated in three apps | one file in the contract (§5.3) |
| 17 of the 24 REST routes | gone: 15 have no caller in an app, and the iPhone's two are read on the device (§8.2) |
| The table of 34 retired paths | gone: no app asks for them |
| Unprefixed MCP names and `retiredTools()` | gone: a tool has its `gym_` name alone |
| An id spent without a record, when a start joins the open workout or Coach saves a note that already stands (`reserveSpent`) | gone: the receipt answers every repeat, and the library needs no call for it |
| `WINDMILL_MCP_TOKEN`, one bearer that acts for a fixed account with every grant | gone: whoever uses it takes a personal MCP key |
| `interrupt`, the server door engine.md A.2 still names | the text goes: the code went with the server's Coach (gym-coach-on-ai-service.md §9) |

### §2.2 What is new

- `gym.sessions` and `gym.sets`, the log as the reads ask for it (§6.3).
- `ref: thread` on the `threadId` of both proposal types, so a conversation's end finds its proposals (§6.1).
- A `next` marker on `list_sessions`, which hands out a cursor today without saying whether to use it.

## §3 The switch

Gym moves with roadmap and journal in one downtime: [roadmap-service.md](roadmap-service.md) §10 and §11. It gets addresses
of its own, shaped like roadmap's: `/gym/v1/sync` and `/gym/v1/…`. `/v1/sync`, `/v1/gym` and `/mcp` go with the C++
engine. Every app keeps gym in a store of its own, which starts empty.

## §4 Structure

As roadmap-service.md §4, with the same dependency rule and the same `check-dependencies.sh`, and one edge more:
`storage` may use `sync_core`, whose `AccountId` keys every row of its tables.

```
services/gym/
  crates/
    binding/    registry, codec, rules and commands on the library's ports, projections
    actions/    one file an action: load, decide, persist
    storage/    PostgreSQL repositories, one for each table of the schema `gym`
    mcp/        gym's 24 tools and their catalogue
    rest/       what the share routes answer
    server/     composition root, configuration, the share routes, one file each
  tools/copy/   the move in (§9)
  tests/api/    one functional crate, laid out as the routes are
  migrations/
packages/products/crates/gym/   records, values, rules, commands and reads. No I/O, no engine type
```

`product_gym`, what gym is whoever runs it, stands apart from the service, because the phone's app is built from it as well
([android.md](android.md) D-4).

Three crates of `packages/service` are shared and not written twice
([ARCHITECTURE.md](../../packages/service/ARCHITECTURE.md) says what a product writes to be served):
- **The service shell** (`service_shell`): credentials and their cache, revocation, the internal doors, CORS, settings, the
  start and the stop.
- **What any process has** (`service_process`): its variables, telemetry and the limit on an address.
- **The MCP protocol** (`service_mcp`): messages, versions, wire form and gate. It asks a `Tools` trait for the
  catalogue and the calls.

## §5 Domain (`product_gym`)

### §5.1 Records

| Module | Holds |
|---|---|
| `workout.rs` | `Workout` (start, finish, who closed it, the frozen plan and its revision, the name shown) and its `LoggedSet`s; `last_activity`, `is_stale`, `continues` |
| `plan.rs` | `PlanEntry` and `SetTarget`; one type for a routine's lines, a frozen plan and a proposal's document |
| `routine.rs` | `Routine` and `RoutineCreation`, the routine as Coach created it |
| `movement.rs` | `Movement`: a seed or a person's own, with its override laid over it (name, equipment, load count, aliases) |
| `proposal.rs` | `RoutineProposal`, `WorkoutProposal`, the diff they share, `ProposalState` and why one is out of date |
| `coach.rs` | `Thread` and `Message`, and which registers are final |
| `note.rs`, `body.rs` | `Note`; `WeighIn` and `Preferences` |
| `intent.rs`, `rows.rs`, `changes.rs` | what an intent did, the alive rows its rules may read, and what a rule answers: `Changes`, which the binding turns into registers, or a refusal with its code |

- **Values** hold their own bounds: `Load` (finite, two decimals, ±2 000 kg, negative for assisted work), `Reps`
  (1–500), a plan's `TargetReps` (1–100), `RestSeconds`, `MovementId`. A value from outside the bounds that an old
  record holds is read and shown as it stands: `HeldLoad` is such a load, and only a new write is
  judged, as a `Load`. What an old record may hold is the registry's declared domain, which the import checks (§9), so
  nothing outside it ever reaches the service.
- **`Message`** holds `calls` and `receipt` as types, which the binding decodes from their JSON. The JSON Schema file
  stays the shared contract, and the tests hold the types to it.

### §5.2 Rules

Every rule of `checkGym` and `runGym` moves with its refusal code; the corpus holds each (§13): one file a record in
`rules/`, and one a command in `commands/`. Four of them depend
on things the C++ code gets from its order of reading, so they are written down here:
- **The open workout** is the one alive workout with no finish. A start closes a stale one first, in the same
  admission.
- **An overlap** names the crossing workout with the earliest start, then the lowest id. A workout of zero length
  counts as one millisecond.
- **A finish** lands no earlier than the last set, and past four hours after a stale close it lands at that close.
- **A superseding proposal** takes the place of a pending one for the same routine or workout, from the same door
  and the same connection.

### §5.3 The seed movements

The 64 seed movements move to one file, `packages/api-contract/gym/movements.json`, with id, name, pattern,
equipment, step and load count. The service compiles it in. The binding's `Elsewhere` answers with its ids, so no
account can take one. The web reads the same file, the iPhone's list is generated from it, and a test holds Android's
list to it, and `schema.sql` until the C++ gym goes. The load count is stated on dumbbell movements alone. This stands on its own and lands first.

### §5.4 Reads

One module a read, each a pure function: `last_time`, `record`, `review`, `stats` (with the progress projection),
`history`, `log` and `receipt`, the tally an agent's reply ends with. The estimate of a one-rep maximum has one type,
`Estimate`. These are the reads the server claims in `training-reads.json` today. Two answers differ from C++'s on
purpose, as the devices give them: sets of one instant are ordered by id, and the history filter orders movements by the
Unicode value of their names, not by the database's collation.

These reads close a stale workout first, as C++ does: sessions, the log, a workout, statistics, progress, records, history and
the making of a log share. Otherwise an agent would see open what every device shows closed. `last_time`, `review` and what
a stranger reads by a link write nothing: closing the workout someone is in would refuse every set after it.

## §6 The engine binding (`binding`)

### §6.1 Registry

`packages/api-contract/gym/sync` holds gym's registry and its vectors. `threadId` on `proposal` and `workoutProposal`
declares `ref: thread`, so a conversation's end finds its proposals. A create that lacks a register gym reads its record by
is refused (engine.md A.2, "Whole creates"). Gym has no inverses.

### §6.2 What each write reads

| Write | Finds | Judges |
|---|---|---|
| a set | its workout and its movement by id; the workout's sets by parent | the workout and its sets |
| `gym.start` | the open workout by `gym.sessions`; the row under its own id; the routine; the start's receipt | that workout, its sets and the routine |
| `gym.closeStale` | the open workout by `gym.sessions` | it and its sets |
| `gym.finish` | the workout by id | it and its sets |
| `gym.importSession` | crossing workouts and the open one by `gym.sessions`; the row under the workout's own id; the sets and movements it names by id; the routine; the receipt | the workout and its sets, the routine for its plan, and the stale workout it closes |
| `gym.correctSession` | crossing workouts by `gym.sessions`; the row under the workout's own id; the sets and movements it names by id; the receipt | the workout and its sets |
| a routine | its proposals and, at its death, its workouts, by `ref`; the movements its lines name; the `routineCreation` of one Coach made | the movements and the creation |
| a workout's death | its sets by parent; its proposals by `ref` | what it found |
| a routine proposal, applied or not | the proposal and its routine by id; the receipt; its pending proposals by `ref`; the movements its lines name; and the routine's workouts, where it removes the routine | all but the workouts |
| a workout plan or its proposal | the proposal and its workout by id; the receipt; its proposals by `ref`; the movements it names | the workout, its sets, proposals and movements |
| an `exerciseName` | the `exercise` of the same id, where the id is no seed | it |
| a conversation's death | its messages by parent; its proposals by `ref` | what it found |
| a message, note, weigh-in, preference, movement | itself | itself |

- **A movement a line names** is its own row, the person's override of a seed, or the seed itself.
- **Finding is not deciding.** A row found through `gym.sessions` is read again as the engine holds it, under the
  scope's lock, before a rule judges it.
- **The cost is pinned.** The library's harness counts statements and rows (sync-server.md §12.5). A test logs a
  set into an account of 10 workouts and into one of 2 000 and requires the same counts, and another holds an idle
  pull with no open workout to a fixed count. Both are `move-gym`'s and `gym`'s conditions in the tree.

### §6.3 Projections

Two tables, written in the admitting transaction, hold the log as the reads ask for it:

```sql
create table gym.sessions (                  -- one row an alive workout
  account     text   collate "C" not null,
  id          text   collate "C" not null,
  started_at  bigint not null,
  finished_at bigint,                        -- none while it is open
  routine     text   collate "C",            -- the routine it was started from, kept after the routine's death
  primary key (account, id)
);
create index sessions_log  on gym.sessions (account, started_at desc, id desc);
create index sessions_open on gym.sessions (account) where finished_at is null;
create index sessions_span on gym.sessions
  using gist (account gym.gist_text_ops, int8range(started_at, greatest(finished_at, started_at + 1)))
  where finished_at is not null;

create table gym.sets (                      -- one row an alive set
  account      text    collate "C" not null,
  id           text    collate "C" not null,
  session      text    collate "C" not null,
  exercise     text    collate "C" not null,
  number       integer not null,
  load_kg      numeric not null,
  reps         integer not null,
  completed_at bigint  not null,
  primary key (account, id)
);
create index sets_by_session  on gym.sets (account, session);
create index sets_by_exercise on gym.sets (account, exercise, completed_at desc);
```

- **`sessions_open` is not unique.** One open workout is the rule's to keep. A second would make the projection
  fail a commit the engine had accepted, and data from before the rule may hold one.
- **The overlap read** goes through `sessions_span`, by the account and the time a finished workout took, so it touches the
  workouts a span crosses and no other: over `(account, started_at, finished_at)` it would walk the account's history. An
  index that leads with the account needs `btree_gist`, which the migration creates in the schema `gym`. The extension is
  trusted, so no superuser is needed: the role that migrates MUST own its database or hold `create` on it, as a ledger's
  role made by `provision.sh` does.
- **What is not here:** names, plans, notes and equipment. A page of the log takes its keys and its sets here and those
  from the engine's rows in the same snapshot, so a rename needs no rewriting.
- **What a read may take from here:** a set, as the log counts it. The row was written in the commit of the admission
  that logged, corrected or ended the set, and a read holds one snapshot, so it finds here what the engine's rows would
  tell it. In the domain it is a `LoggedSet`, which has no note: whoever shows what was noted asks the engine's row for
  it. A rule still decides on the engine's rows alone (§6.2), and the audit tells where the two differ.
- **An audit** rebuilds both tables from `sync.rows` and compares. It also reads every alive record of every type and names
  each that gym does not read, by its type, its id and the register it lacks: the import takes such a row, and from then on
  every write that reads it would fail. It runs in the tests, after the copy, and by hand; the copy commits only where it
  finds nothing.

Routines, movements, notes, weigh-ins, preferences and proposals have no table: an account holds few, and a read
takes them whole through `find_owned_rows`.

### §6.4 Receipts

```sql
create table gym.receipts (
  account text  collate "C" not null,
  kind    text  collate "C" not null,        -- which write: start | import | correction | set | routine | ...
  id      text  collate "C" not null,        -- the id the caller minted for it
  digest  text  collate "C",                 -- of what was sent, where a repeat must send the same
  result  text,                              -- the record it came to, where that is not the id's own
  primary key (account, kind, id)
);
```

**The receipt is the one way to know a call that is sent again.** Every write that carries an id leaves one: a workout's start,
the one that joined an open workout too, its import and its correction, a set, a routine, a movement and its edit, a note and
both proposals. The same body answers with the record as it now stands, and another body under that id is refused, a proposal
with another `summary` too. An id whose record stands without a receipt is taken. The receipt of an applied proposal holds no
digest: a proposal is applied once, whatever a repeat sends beside its id.

A command reads its one receipt by key at the replay step (`find_replay`), never the account's. `digest` is the library's
`PayloadDigest`, the sha256 of the canonical JSON (JCS) of what was sent, for the commands and the doors alike. `correction`
keeps its workout's id in `result`, which a replay compares, and a start and a note the record they came to.

## §7 MCP (`mcp`)

- **Address.** `/mcp` of the internal listener, as roadmap's (roadmap-service.md §7.1), behind the one address agents
  connect to. Personal keys stay valid.
- **Tools.** The 24 that MCP lists today, under their `gym_` names, from `catalog-3.json`: names, descriptions,
  inputs and levels are the file's. `propose_workout_change` stays Coach's own and is not listed.
- **A key the schema does not declare is refused.** So are the ones `list_routines` answers with and no write takes: a
  routine's `revision`, `lastTrainedAt` and `pendingProposal`, and a line's `position`. The C++ tools dropped them.
- **Grants.** `gym:read`, `gym:write`, `gym:delete`, none implying another.
- **What no tool does,** at any grant: apply a proposal, edit or delete a logged set, write a weigh-in, or read a
  conversation. The actions have no such operation, so no tool can reach one.
- **Repeats** are known by the receipt of the id a caller sends (§6.4). A gym call carries no `requestId` for the engine.
- **A write** is decided under the account's lock, in the one admission that carries it. So a tool refuses before anything
  is written, and it answers with the record as it leaves it, with no second read.
- **A refusal says what to do next,** chosen from the tool and what it met: a set for a workout that is over is the person's to
  add on the web, and a workout that is over beside an open one goes in whole through `gym_import_session`. The engine's own
  fault is a failure of the service and never a refusal.
- **Bounds.** A number, a name or a list out of its bounds is refused by the type that keeps the bound, so an agent hears
  the same limit a device does. `get_sessions` and `get_last_times` answer 262 144 bytes at most, as their descriptions say.
- **Results.** Every tool publishes the catalogue's `result` as its `outputSchema`, and its answers are held to it in the tests.
- **Better than today:** `list_sessions` answers `next`; `get_last_times` finds each movement's last finished workout in
  gym's tables and reads those workouts alone. `get_stats` for one movement still counts the weeks of the whole log and
  narrows only its lines, as the devices do.

**The tools do the job the C++ tools did;** their text need not match. `packages/api-contract/gym/abilities-3` holds the
answers each device's Coach reproduces, and the gym service reproduces them too. A test calls every tool once, with its
refusals.

## §8 Doors

### §8.1 Sync

`/gym/v1/sync/hello`, `push`, `pull` and `live`, by `sync_http`. The service closes a stale workout before a pull
(`gym.closeStale`, the registry's `beforePull`), as the reads §5.4 names do. A push answered `200` reports its replica to
the platform (`PUT /internal/sessions/{sid}/replicas/gym`), which `/v1/me` answers.

### §8.2 REST

| Route | Who |
|---|---|
| `POST`, `DELETE /gym/v1/sessions/{id}/share` | the owner: web, iPhone and Coach |
| `GET /gym/v1/shared/{token}` | anyone with the link |
| `POST`, `GET /gym/v1/log-shares`, `DELETE /gym/v1/log-shares/{id}` | the owner, on the web |
| `GET /gym/v1/shared-logs/{token}` | anyone with the link |

- **The bodies** are `gym-history.md`'s, and every answer is JSON, one to a path that is no text included. `GET /log-shares`
  takes `limit` and `offset`. A query with a parameter no route knows is refused.
- **What a link opens passes one line,** both routes together: one read at a time. The next waits its turn 10 s at most,
  then answers `503 busy`. The owner's routes, the phone and the agents are not in it.
- **A whole log is read in its turn, one at a time,** whoever reads it: a link, the making of a snapshot or an agent's
  tool. The turn is taken before a connection, a snapshot of the store or the account's lock, so who waits for it holds
  none, and it is kept until the log is let go. A link takes it after its place in the links' line, never before, so at
  most one stranger stands before the log's owner. It too comes within 10 s or the answer is `busy`.
- **What a link's answers hold until they are read** is counted in a room of its own, 16 MiB and 4 MiB an address, so
  what strangers leave unread takes nothing from the sync doors. With no room it answers `busy`.
- **A share names no account.** What a link opens says nothing of whose it is.
- **Everything else** a device reads from its own log, or an agent asks through MCP. The iPhone's two reads
  (`GET /sessions/{id}/review`, `GET /routines/{id}`) move onto the device: it holds both answers.
- **`tools/lift-import`** is deleted (R-11). An agent imports through `gym_import_session`.

### §8.3 Shares

Three tables, one repository each: `gym.session_shares`, `gym.log_shares` and `gym.log_share_sessions`, the facts a
snapshot link froze. Tokens are copied, so every link sent keeps working.
- No device syncs a share, so no record holds one. Making or ending one is still a write under the account's lock, as every
  tool's is, so a link and its workout's death cannot cross. Minting twice answers the same link. Revoking is idempotent: it
  answers that no link opens the workout now, whether one did or not, `204` over REST and `revoked` over MCP.
- A live link reads the owner's log through the one `history` read. A snapshot reads only its frozen rows.
- A revoked log link keeps its row, so its id makes no other. What its snapshot froze is deleted with the revocation, and
  an expired snapshot's when its account makes the next link.
- The death of a workout deletes its link, in the projection's transaction: `gym.session_shares` refers to `gym.sessions`,
  and its row goes with the workout's.
- The page itself is the web app's (`/#/gym/shared/<token>`), so the service draws no HTML.

### §8.4 Internal doors

Roadmap's, with their wires (roadmap-service.md §8.5): put an account, erase it, its footprint, the fence, and revoke a
credential. An account's deletion completes only when every service has acknowledged it.

## §9 The copy

`tools/copy` fills a new database once, on the day of the switch, from what the C++ database holds restored on a scratch
PostgreSQL, and a scratch C++ server over it. [tools/products-copy](../../tools/products-copy/README.md) runs it with
roadmap's and journal's: its `pull.py` asks that server, and the Rust program `gym-copy` reads the answers from its stdin.
It opens the database as the service's first start does, refusing one that was opened before, and does the rest in one
transaction of it:
1. **Read** each account's gym scope through that server's own sync address, with a session minted for it there. A
   pull gives every row as the engine holds it, with its `seq`, `rc`, `ru` and stamps, and every spent id, so no typed
   table is mapped a second time. The answers are the training log in the clear, so they go down a pipe, untouched, and are
   in no file. By SQL the program reads what a pull does not say: the accounts' names, and the share links.
2. **Prove** the pull: the rows sum to the digest the server told and still keeps, at the same `seq`. A pull hides a
   row the engine never took, so the rows and the spent ids are also counted, type by type, in the C++ tables. The digest
   covers no spent id, so each is held to its own row there: its type, id, `born`, life stamp and `seq`. A value the
   engine never stamped is in no pull and stays behind: the report counts those by table and column.
3. **Map** to this service's registry. Version 17 keeps every field of version 16 under the same rule, so gym drops
   nothing and its digests stay as they were. A field it does not declare, or a value off its field's rule, stops the
   copy, named by record and field and never by the value. So does a link, or a set a snapshot froze, that breaks a rule
   of the service's own types.
4. **Write** the records through the library's import (sync-server.md §9.6), ids kept, under a fresh epoch; it takes
   an empty store alone. Then gym's own tables: workouts and sets projected from the rows just written, and the share
   links from their C++ tables, so every link sent keeps working. The revoked and the expired come too, and open nothing,
   as before. What a snapshot froze is kept as the C++ server reads it, where a pair of dumbbells moves its load twice.
5. **Verify** what was written, read back: each head, row and spent id against the pull, each account and each link with
   what it froze against the source, the library's digest audit and gym's audit of its own tables (§6.3). Then commit.

Whatever does not hold stops the copy with nothing written.

**Not copied:** receipts, since a call begun before the switch is not repeated after it.

It runs as a CI workflow on the host. Its report names scopes, types, ids and rules, never a note, a name, a message or a
link's token, and is encrypted to the ops key, since the repository's logs are public.

## §12 The host

One machine of 3.8 GB carries everything. Gym's database is one more database and role in the one PostgreSQL
(`windmill_gym`), and joins the backup workflow.
- **2 workers,** a connection each, 4 connections for hello and the doors' own reads, and the session of the store's claim.
  That is 7, and with roadmap's 9, journal's 6 and the other services' 45, 67 of the 97 PostgreSQL gives.
- **2 tools and 1 read by a link at once,** whoever asks, and of the three one at most reads a whole log (§8.2), which
  the sum counts once. The next waits its turn 10 s at most. Of the 4 connections this leaves one for a hello and
  `/health`.
- **512 MiB** for the container. [RUNBOOK.md](../../services/gym/RUNBOOK.md#memory) has the sum and what was measured. It is
  measured again on the host once all three services run.

## §13 Testing

- **`product_gym`.** Unit tests, and the server's share of `packages/api-contract/gym/domain/training-reads.json`.
- **`binding`.** The 413 cases of `packages/api-contract/gym/sync/corpus/admit.json`, which the library leaves to the
  product, over both stores; a conversation's death finding its proposals through their `threadId`, and an imported
  proposal whose conversation is gone; a differential fuzz against the JS reference; the costs of §6.2; the audit of §6.3;
  the links' tables, written with given rows and read back.
- **`mcp`.** `abilities-3`, and one call of every tool (§7).
- **`tests/api`.** The service whole on a real PostgreSQL, beside a platform the test plays, laid out as the routes are:
  - an agent logs a workout, and a phone's pull shows it;
  - a push is told to a live socket, and an abandoned workout is closed before it is pulled;
  - a workout's link opens until it is ended or its workout dies;
  - a live link shows the log as it stands and a snapshot as it stood, each until it is ended;
  - reads by a link go one at a time while the phone is served, and what nobody reads fills only its own room;
  - an agent that asks for the whole log while a link reads it waits with nothing begun, and is told to ask again;
  - an account's erasure leaves no row of it in any table of gym.
- **The copy.** Every digest equals the source's. Each link that opened opens the same at its token, and a revoked or
  expired one opens nothing. An edited row stops it with the target empty.
- **Privacy.** A test of `tests/api` puts a synthetic word wherever a person can write one, a load and a count nobody else
  has, and scans every captured line for them, for the credentials and for the links' tokens.

**Telemetry** is `sync.*` from the library, and `gym.mcp.<tool>`, `gym.rest.<route>` and `gym.internal.<door>` with
an outcome and a duration. No line holds a path, so none holds a link's token. The events the analytics
service counts (`gym_set_logged` and the others) come from the apps through the platform's own door, so nothing
moves.

## §14 Rulings

By the owner, on 2026-12-22 and 2026-12-23:
- **R-1 Roadmap, gym and journal move in one switch,** with a downtime and no old app served.
- **R-2 Devices start with empty stores.** Work that was not synced before the switch may be lost.
- **R-10 No way back.** A fault after the switch is mended on the new services.
- **R-11 `tools/lift-import` is deleted.**
- **R-14 The dump is deleted a week after the switch.**

By design:
- **R-4 Find by an index, judge by a record** (§6.2). No write reads a history.
- **R-5 One table of receipts.**
- **R-6 REST is the share links.** Everything else a device reads from its own log or an agent asks through MCP.
- **R-8 The data moves as the rows the engine serves.**
- **R-9 One PostgreSQL,** a database and a role for each service.
