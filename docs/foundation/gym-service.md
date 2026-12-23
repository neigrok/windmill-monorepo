# The gym service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`) and rulings
(`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Designed and reviewed on 2026-12-22, and mended after that review. The owner ruled that day on what §14 marks
*ruled*; §15 lists what still needs their word. The seed movements and the domain are being built. Gym runs inside the C++ backend (`backend/products/gym`), on the shared sync
engine. The work belongs under the node `move-gym` of the Rust engine tree (`t_b367a955fc55bdce`), one node a pull
request.

**Scope:** `services/gym` is a Rust service that owns everything gym keeps on a server:
- the scope `acct:<A>/gym` and its sync, through the sync-server library ([sync-server.md](sync-server.md));
- the MCP endpoint `/mcp`;
- the share links, and the history a shared log shows;
- the closing of a workout nobody finished.

**Not here:** What gym's records mean stays in [engine.md](engine.md) A.2 and Appendix C and in the registry
(`packages/api-contract/sync/gym.registry.json`). Coach's turns run on the devices
([gym-coach-on-ai-service.md](gym-coach-on-ai-service.md)); the server holds a conversation's records as it holds
any other. Sessions, OAuth and accounts stay in the C++ backend.

**What it takes from roadmap.** [roadmap-service.md](roadmap-service.md) settled how a product's service is built.
Where this document says nothing, that one holds: credentials (its §8.2), the layer in front of the routes (§8.1),
the internal doors (§8.5) and the MCP protocol (§7.1).

## §1 Why, and what is different from roadmap

The C++ gym works, and its rules are right. Its shape is what a rewrite mends:
- **Every write reads everything.** A check or a command loads every row of all 13 types and every receipt the
  account has (`load` in `backend/products/gym/sync/GymProduct.cpp`). Logging one set costs the whole history.
- **Two engines in one process.** `GymDoor` runs its own store, clock and worker pool beside the shared engine.
- **One record, many tables.** 27 tables hold 13 types, six kinds of receipt and the shares. A routine alone takes
  three.
- **Reads that scan.** `get_stats` loads the history before it filters by movement, and `get_last_times` asks once
  for each movement.

Three things set gym apart from roadmap:
- **People may have trained in it.** Losing a logged set is the worst outcome here, so nothing in this design
  refuses one. There is no way back (R-10), so the rehearsals carry the weight one would have.
- **It has released phones**, Android among them, which has one store and no way to hold a second.
- **It keeps the shared composition's address.** Roadmap has left by then and journal leaves in the same window, which
  is what the design turns on (§3).

## §2 Principles

- **P-1 A logged set is never refused by the move.** At every step an app either syncs or waits with its outbox
  whole. So gym is never withheld, as roadmap is: that refuses a write `forbidden`, which is final on every client,
  takes the set out of the outbox and leaves only a notice.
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
| The table of 34 retired paths | one rule: a path under `/v1/gym/` the service does not serve answers `410` (§8.2) |
| Unprefixed MCP names and `retiredTools()` | gone: a tool has its `gym_` name alone |
| An id spent without a record, when a start joins the open workout or Coach saves a note that already stands (`reserveSpent`) | gone: the receipt answers every repeat, and the library needs no call for it |
| `WINDMILL_MCP_TOKEN`, one bearer that acts for a fixed account with every grant | gone: whoever uses it takes a personal MCP key |
| `interrupt`, the server door engine.md A.2 still names | the text goes: the code went with the server's Coach (gym-coach-on-ai-service.md §9) |

### §2.2 What is new

- `gym.sessions` and `gym.sets`, the log as the reads ask for it (§6.3).
- `ref: thread` on the `threadId` of both proposal types, so a conversation's end finds its proposals (§6.1).
- A `next` marker on `list_sessions`, which hands out a cursor today without saying whether to use it.
- The C++ tool `windmill_sync_rows`, which writes a product's rows out of the C++ store (§9).

## §3 One switch for gym and journal

**The rule.** Gym and [journal](journal-service.md) move together: one window, one app release, after roadmap's
cut-over. Journal goes to rails of its own. Gym's service takes over the addresses the apps and the agents already use.

1. Roadmap has moved to rails of its own.
2. One release, version 17, minimum 17, drops roadmap and journal from the shared composition. What stays is gym. The
   web and the iPhone give journal its own store in the same release (journal-service.md §10).
3. In the window both products' data is copied, and the routes turn in Caddy: `/v1/sync/*`, `/v1/gym/*`, `/mcp` and its
   `.well-known` resource go to the gym service, and journal's paths to the journal service.
4. The release goes out as the window closes.

The C++ server never serves version 17. It serves 16 until the window stops it, and the gym service serves 17 from its
first request.

**What an app sees:**
- **Updated:** some minutes without sync, then a new epoch, which every client already handles (engine.md §7.5). It takes
  a new replica id, boots its scope again, and sends again whatever the old server acknowledged and the new pages do not
  show.
- **Not updated:** `426 upgrade-required`. It shows its update notice, goes on working on the device, keeps its outbox,
  and sends everything after the update. Until then it does not sync; the owner accepts this (R-2). One rule it meets as
  any offline phone does: a workout it started while another stood open on the account is refused `session-open`, and its
  sets go to a notice (engine.md A.2).
- **Updated past roadmap's release:** its shared store may still hold roadmap's rows, and edits it never sent. The rows are
  ignored (engine.md §7.6). The edits are never sent, since a store sends no entry of a product its registry does not
  declare (journal-service.md E-1), so they hold up none of gym's sets. They stay in the store, and the app says nothing of
  them (R-15).

**What the kept address saves,** compared with giving gym a second store as roadmap has:

| | A second store | The kept address |
|---|---|---|
| Android | an engine that runs two stores, and the outbox carried from one to the other | nothing |
| iPhone, web | gym carried between stores beside journal | nothing |
| Agents | add `/gym/mcp`, or wait for the gateway | keep `/mcp` |

**What one switch costs.** Two products change in one window, and neither can be put back alone. So the window opens only
when both services and both copies have been rehearsed clean, and a copy that fails for either ends it for both.

**The two shapes that are less than clean:**
- **The address says nothing of gym.** Roadmap's is `/roadmap/v1/sync` and gym's stays `/v1/sync`. The cleaner
  shape is `/gym/v1/sync`. But builds of version 16 must hear their `426` where they know to ask, so gym's service
  has to own `/v1/sync` anyway. A later release MAY move the base; it moves no data.
- **The composition is named `windmill`.** Here the clean shape is free: hello names its composition only from
  version 17 (engine.md §2.4), so no app has ever heard the old name. The release that leaves gym alone MUST call
  it `gym`. **The name is the wire's alone.** Clients name a rails store after its composition, and gym's is no such
  store: its directory, its Keychain service, its database and its base MUST stay the shared ones (`StoreName.shared`,
  `/v1/sync`). A store named `gym` would open empty, and the sets not yet sent would stay behind in the old one.

## §4 Structure

As roadmap-service.md §4, with the same dependency rule and the same `check-dependencies.sh`, and one edge more:
`storage` may use `sync_core`, whose `AccountId` keys every row of its tables.

```
services/gym/
  crates/
    domain/     records, values, rules, reads. No I/O, no engine type
    binding/    registry, codec, rules and commands on the library's ports, projections
    actions/    one file an action: load, decide, persist
    storage/    PostgreSQL repositories, one for each table of the schema `gym`
    mcp/        gym's 24 tools and their catalogue
    rest/       the share routes, one file each
    server/     composition root, configuration, telemetry names
  tools/copy/   the move in (§9)
  tests/api/    one functional crate, laid out as the routes are
  migrations/
```

Two crates are shared and not written twice:
- **The service shell:** credentials and their cache, revocation, the internal doors, rate limit, CORS and
  telemetry. It is taken out of `services/roadmap/crates/server` once, for journal and gym (node `service-shell`).
- **The MCP protocol:** sessions, versions, batches, wire form and gate. Gym is its second user, so gym's move
  takes it out of `services/roadmap/crates/mcp`, which mixes it with roadmap's tools: `protocol.rs` imports each of
  them by name. The shared crate holds the protocol and asks a `Tools` trait for the catalogue and the calls.

## §5 Domain (`domain`)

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
  record holds is read and shown as it stands (engine.md Appendix C): `HeldLoad` is such a load, and only a new write is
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

### §6.1 Registry and composition

**Where it lives.** Version 17 is `packages/api-contract/gym/sync/`: `composition.json`, `gym.registry.json` and its corpus, as
roadmap has. The shared files stay at 16 until the C++ engine goes: C++ embeds them, the web is built from them until its
release, and journal's carry reads them. Written into the shared files, 17 would hold every backend and web deploy from
that merge to the window.

The composition becomes gym's own at version 17, minimum 17, in the client release of §3. It changes three things:
- `journal` and `roadmap` are dropped;
- the composition is named `gym`;
- `threadId` on `proposal` and `workoutProposal` declares `ref: thread`. A `ref` that is no parent checks an id's
  shape alone (engine.md §6.1 step 2), and a thread's id has the shape the field already asks for. So no write is
  judged differently. Nothing sets the field any more, and only old proposals hold one; retiring it would be cleaner
  still, but it moves every digest, so it waits for a release that has another reason to.

No type, field or command changes otherwise. Gym has no inverses.

**One rule is stricter.** From version 17 a create that lacks a register gym reads its record by is refused (engine.md A.2,
"Whole creates"). Version 16 admits most of them. The web and the iPhone write every such register already.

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
- **What is not here:** names, plans, notes and equipment. A page of the log takes its keys here and those from the
  engine's rows in the same snapshot, so a rename needs no rewriting.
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
  kind    text  collate "C" not null,        -- start | import | correction | proposal | workout_proposal
  id      text  collate "C" not null,        -- | set | note | movement
  digest  bytea,                             -- of what was asked, where a repeat must ask the same
  result  text,                              -- what the first call answered, where a repeat needs it
  primary key (account, kind, id)
);
```

A command reads its one receipt by key at the replay step (`find_replay`), never the account's. A call begun before the
cut-over replays after it, so each digest is one that C++'s own records can give:
- **`import` and `correction`** hold the sha256 of the request's canonical JSON (JCS), for the commands and the doors
  alike. The copy computes it from the stored request (`sync_args`). C++ hashes the same request a second way in its doors
  (`GymDoorHash`, over jsoncpp's own text), and that way ends with it. A receipt that kept no request keeps its old hash
  behind the mark `door:` in `digest`, where a request's own stands bare. A repeat of it is compared by the hash C++'s
  doors made, computed again from what the repeat asks.
- **`set`** keeps `gymSetRequestHash`, tried again with the retired RPE values as `gymSetReceiptHolds` does.
- **`correction`** keeps its workout's id in `result`, which a replay compares.

No shared vectors exist for these today. The binding records them from C++ first.

## §7 MCP (`mcp`)

- **Address.** `/mcp`, with `/.well-known/oauth-protected-resource` and
  `/.well-known/oauth-protected-resource/mcp`. Tokens bound to `/mcp` and personal MCP keys stay valid, but for an OAuth
  token that has no grant row: C++ serves it, and the resolve door does not know it. The census counts those, and their
  owners connect again. The gateway
  that later presents every product at one address takes `/mcp` over, and gym's endpoint then moves behind it.
- **Tools.** The 24 that MCP lists today, under their `gym_` names, from `catalog-3.json`: names, descriptions,
  inputs and levels are the file's. `propose_workout_change` stays Coach's own and is not listed.
- **Grants.** `gym:read`, `gym:write`, `gym:delete`, none implying another.
- **The resolve door** serves roadmap alone today, in two places, and both MUST follow the service that asks, which its
  secret names. It answers roadmap's grants (`kServedProduct` in `InternalDoors.cpp`), and it knows only the OAuth
  tokens bound to `/roadmap/mcp` (`mcpResource_` in `CredentialResolution.cpp`), so every agent connected to `/mcp` would
  be turned away. A test resolves a token bound to each address for each service.
- **What no tool does,** at any grant: apply a proposal, edit or delete a logged set, write a weigh-in, or read a
  conversation. The actions have no such operation, so no tool can reach one.
- **Repeats** are known by the ids a caller sends, as today. A gym call carries no `requestId` for the engine.
- **Better than today:** `list_sessions` answers `next`; `get_stats` for one movement reads that movement's sets;
  `get_last_times` is one query for all its movements.

**Two recordings hold it to parity.** `packages/api-contract/gym/abilities-3` holds the answers each device's Coach
reproduces. The C++ server records it today and the gym service takes that over, byte for byte. A transcript of the
protocol and of every tool, recorded from C++ on synthetic accounts, is replayed against the service; each
difference is listed with its reason.

## §8 Doors

### §8.1 Sync

`/v1/sync/hello`, `push`, `pull` and `live`, by `sync_http`. The service serves composition `gym`, answers `426`
below version 17, and closes a stale workout before a pull (`gym.closeStale`, the registry's `beforePull`), as the
reads §5.4 names do.

A push answered `200` reports its replica to C++, which `/v1/me` answers as `syncReplica`. The door is roadmap's,
`PUT /internal/sessions/{sid}/replicas/roadmap`, with `gym` for the product; it writes the existing column
`sessions.sync_replica`.

### §8.2 REST

| Route | Who |
|---|---|
| `POST`, `DELETE /v1/gym/sessions/{id}/share` | the owner: web, iPhone, Android and Coach |
| `GET /v1/gym/shared/{token}` | anyone with the link |
| `POST`, `GET /v1/gym/log-shares`, `DELETE /v1/gym/log-shares/{id}` | the owner, on the web |
| `GET /v1/gym/shared-logs/{token}` | anyone with the link |

- **The wire** of these seven stays: `gym-history.md` and the C++ answers, `Sync-Schema` and the
  `426 client-update-required` included. `GET /log-shares` takes `limit` and `offset`, and without them answers as
  today.
- **The iPhone's two** are `GET /sessions/{id}/review` and `GET /routines/{id}`, the second only to ask whether a
  routine exists. The phone holds both answers (`TrainingHistory.review` in `GymDomain` is the first). The version
  17 build reads them from its own log, so no build the service admits asks for them.
- **Anything else under `/v1/gym/`** answers `410 client-update-required`, whatever the method, before credentials
  are read. It MUST NOT be `404`: Android 0.5 to 0.10 keeps a queued write on `410` and destroys it on `404`.
- **`tools/lift-import`** is the only caller of `GET /exercises` and `POST /sessions/import`. It is deleted (R-11). An
  agent imports through `gym_import_session`.

### §8.3 Shares

Three tables, one repository each: `gym.session_shares`, `gym.log_shares` and `gym.log_share_sessions`, the facts a
snapshot link froze. Tokens are copied, so every link sent keeps working.
- A share is an action beside the engine, since no device syncs one. Minting twice answers the same link; revoking
  twice answers `204`.
- A live link reads the owner's log through the one `history` read. A snapshot reads only its frozen rows.
- The death of a workout deletes its link, in the projection's transaction.
- The page itself is the web app's (`/#/gym/shared/<token>`), so the service draws no HTML.

### §8.4 Internal doors

Roadmap's, with their wires (roadmap-service.md §8.5): put an account, erase it, its footprint, the fence, and
revoke a credential. The C++ side keeps one table of owed calls and one client for each service
(journal-service.md §8.4, C-1). An account's deletion completes only when every service has acknowledged it. The platform
starts to owe gym its calls at the stop, before the dump, and the service opens its internal doors only after the import, as
journal-service.md §8.4 says.

## §9 The copy

**One form.** The library's import reads a plain text form with a checksum on every line (sync-server.md
§9.6). The C++ store has a law of its own: a row read back equals the row applied (`TypeStore`,
`feed(apply(x)) == x`). So one small C++ program, `windmill_sync_rows export <product>`, needs no knowledge of any typed
table: it writes a product's scopes, rows and spent ids in the import form, through each type's `feed`. It serves gym and
journal.

Roadmap's copy rebuilds rows from typed tables in Rust. Gym's would be 17 tables of that. The program replaces it, and
goes with the C++ gym.

**The way in**, `tools/copy`, in one transaction:
1. **Refuse** unless the target holds no scope and no row of gym's. The dark service is stopped first, since a store a
   running service holds is refused, and its next start opens the new epoch.
2. **Export** with writes stopped, and prove each scope: the digest of its rows MUST equal the one C++ stored. Rows, receipts,
   shares and the C++ answers of step 5 all come from **one restored dump**: sign-in and account deletion stay up in the
   window, so separate reads could disagree. An account erased since the dump is imported, and erased when the service opens
   its internal doors.
3. **Import** the engine's part under a fresh epoch, keeping ids, `seq`, `rc` and `ru`.
4. **Fill** gym's own tables: sessions and sets projected from the rows, receipts and shares from their C++ tables.
5. **Verify** against the C++ server's own answers, captured from a scratch server over the same data: each
   account's tool reads, and each share link as a stranger reads it. Then the digest audit and the audit of §6.3.
6. **Commit**, or roll back when rehearsing.

It runs as a CI workflow on the host. Its report names scopes, types, ids and rules, never a note, a name or a
message, and is sealed to the ops key, since the repository's logs are public.

**What the import may refuse** is known before anything else is built. Of the shared corpus's own states it refuses
routines with an empty name and sets whose workout is absent. The census (§12) counts the records that break any rule the
import checks. Each kind is then mended in C++ before the copy, with the owner's word, and by an admission: a change by
SQL would leave the scope's digest wrong. The copy drops none.

## §10 Clients

There is one release, version 17, for gym and journal, on the web and the iPhone. **Android gets none** (the owner, 2026-12-23):
its builds hear `426` from the switch and work on the device alone.

| App | What version 17 brings |
|---|---|
| All | the registry of §6.1, named `gym` |
| iPhone | the workout's review and the routine check read on the device (§8.2) |
| Web, iPhone | journal's own store, and the carry into it (journal-service.md §10). The web's shared store goes to version 5 with it, which shuts an older tab out (journal-service.md R-13) |
| Web, iPhone | **a store that waits says so.** A version 17 build that starts before the switch meets a hello that names no composition, and stops with its outbox whole. The iPhone shows that as "update the app" today (`AppRuntime.upgradeRequired`), to someone who just did. It MUST say that nothing is backed up yet |
| Web | gym declares its rails (`products/gym/rails.js`): the registry of §6.1 on the shared store and address, with `/v1/me`'s `syncReplica` for its key. The shared rails, `windmill`'s, go |

**One build switch.** Version 17's code lands on `main` before the window, and a merge there releases the web. So each app has
one build position, 16 unless it is set to 17, as roadmap's `VITE_ROADMAP_RAILS` and `WM_ROADMAP_RAILS` are. The release
sets it, for the web by a commit on `main`: a later web deploy back at 16 would hear `426`, and could not open a store at
version 5.

**Nothing on a device moves.** One test for each app: a store written at version 16 with unsent sets, opened at 17, sends
them.

No version 17 build syncs with the C++ server, and no older build with the new one. So the builds are made and ready to go
out before the window, and go out as it closes. Until the routes turn, `/v1/sync` is the C++ server's, so version 17 is
tested on a scratch stack, through the build's base address. Only §11.2's own steps test it on the real address.

## §11 Cut-over

One window for gym and journal.

### §11.1 Before

- Roadmap is live on its own rails.
- Both services run dark with empty databases, and the host's memory has been measured with both (§12). What is tried on
  them uses accounts made for it, on builds with a store of their own: a real account's writing would leave its phone's
  store and be gone when the database is emptied for the copy.
- The guards of §12 know the window, and the whole of §11.2 has been rehearsed on a scratch stack: stop, unstop, turn, release.
- Both copies have been rehearsed on production with a rollback until their reports are clean.
- The version 17 builds are ready: uploaded and tested on the iPhone, and the web's bundle built.

### §11.2 The window

1. **Stop** the C++ engine, by one setting (journal-service.md C-6). The server answers `503` on `/v1/sync`, `/v1/gym`,
   `/v1/journal`, `/v1/admin/journal` and `/mcp`, and its background work for both products stands still. Sign-in and roadmap
   stay up. Apps go on working on the device. The stop MUST be set with both services' `*_INTERNAL_URL` and
   `*_INTERNAL_SECRET`, and the server refuses to start without them: a service that lacks them is never told of an
   account erased during the window, and would keep its copy for good.
2. **Dump** the C++ database, and keep the dump apart from `~/windmill/backups`, whose dumps go after 30 days.
3. **Copy** both products and read both reports, then start both services.
4. **Smoke** each service at its own port, on accounts made for it: a hello, a pull and a write; one share link; one MCP read;
   one echo list. **This is the last step that can be undone.** If a report is not clean or a check fails, the window ends:
   unset the stop, let the platform stop owing the services their calls, and empty both databases. Nothing has changed for
   anybody.
5. **Turn** the routes to the two services, on both hosts: the API host proxies to C++ as well. From here agents write to the new
   services, and a version 16 tab that hears `426` stays stopped until the web's next release. So a fault is mended
   forward (R-10).
6. **Release** version 17: the web at once, then the iPhone. A hello, a share link and an MCP read through Caddy
   come first.
7. **Check** on a real iPhone and the web: a set and a page written on each during the stop appear on
   the others that carry the product.

**How the steps reach the host.** The stop and the turn are each a file of the host's own, as `roadmap-engine.env` and
`maintenance/` are: Compose and Caddy read them, and no deploy renders them or ships over them. One ops workflow writes or
removes a file and reloads, and deploys no image. In `.env` or the Caddyfile they would last until the next backend deploy,
which replaces both, and would then send everybody back to an engine whose data has moved. Once the routes have turned, a
deploy that finds either file missing is refused.

A deploy also cannot run beside a stopped engine today: `sync_compatibility.py` takes its `503` for a fault, refuses the next
backend deploy and holds the web release. §12's guards mend that. No other deploy runs during the window.

An account deleted during the window owes each service its erasure like any other, so it is erased there too.

### §11.3 After

For a week the C++ code and tables stay as they were, unused: they and the dump are what a repair can read. Then both
products' code and tables go, and the dump is deleted with them (R-14): an account erased later must not live on in it. No product is left on the C++ engine at that point, so the engine, its probe, the MCP host
and the `sync_*` tables go with them. The C++ backend is then the platform alone: accounts, sessions, OAuth, events and
mail.

## §12 The order of work

| Unit | Waits for |
|---|---|
| **Census:** a read-only workflow, one with journal's, sealed to the ops key: accounts with gym rows and active ones, the app builds in use, records the import would refuse, rows and receipts by kind, OAuth tokens with no grant, seed rows that differ from §5.3's file | done on 2026-12-22: the import refuses no record, every seed row is §5.3's, and no token lacks its grant. The counts stay with the owner, since this repository is public |
| **Seed movements** in one file (§5.3) | nothing |
| **`gym-law`:** version 17's registry, composition and corpus (§6.1), and engine.md §2.4 and A.2 with it | nothing |
| **`windmill_sync_rows`**, gym's half. Its file, imported by the library, leaves `sync-digest audit` clean and every row equal to the corpus's. Journal's revisions follow | nothing; `revision-budget` for the revisions |
| **Domain** (§5) | nothing |
| **Binding**, on the corpus and a differential | the domain, `gym-law`, the vectors of §6.4 |
| **The guards** (§11.2): the deploy's checks know a stopped engine, the web's preflight asks the service that holds the shared address and judges the version the build position gives, not the shared files' 16, a deploy refuses to run where the turn's files are missing, and one ops workflow stops, unstops and turns | roadmap's cut-over |
| **Service shell, C++ platform doors** (journal-service.md §16) | roadmap's service deployed dark; nothing for the doors |
| **MCP protocol crate**, taken out of roadmap | roadmap's transcript with every tool |
| **Actions, MCP, REST** | the binding, the shared shell |
| **Version 17** in the web and the iPhone | the iPhone's redesign for the iPhone, `journal-law` for the entries a store passes over (§3), the services to test against |
| **Copy, dark launch, rehearsals** | the doors |
| **The switch**, with journal | version 17 ready, both products' rehearsals, the owner |

**The servers no longer wait for roadmap's switch** (the owner, 2026-12-23); the switches keep their order.
Journal's units run beside these. Changes to `packages/sync` and to the C++ platform go one at a time.

**The host.** One machine of 3.8 GB carries everything. Gym's database is one more database and role in the one
PostgreSQL, as the other services have (`windmill_gym`), and joins the backup workflow. Its connections are 13 like
roadmap's, which with journal's 8 makes 79 of 97. Memory is not settled: roadmap's container needs 1 GiB or
more at its worst (roadmap-service.md §8.1), and three such do not fit in the 2.4 GB that were free on 2026-12-04, nor in
the about 1.1 GB that are free while the AI service is at its limit (services/roadmap/RUNBOOK.md). The window needs room
for the copy's scratch Postgres and C++ server besides. So the host may have to grow (§15).
Measured after roadmap's deploy, 2026-12-23: roadmap's service, dark and idle, holds 3.5 MB, and 2.4 GB are free, as on
2026-12-04. It MUST be measured again with both new services dark, since they arrive together; what one holds under load
is known only from a container on its own. Gym starts with 4 workers rather than 8 unless the measure allows more.

## §13 Testing

- **`domain`.** Unit tests, and the server's share of `packages/api-contract/gym/domain/training-reads.json`.
- **`binding`.** The 413 cases of `packages/api-contract/gym/sync/corpus/admit.json`, which the library leaves to the
  product, over both stores; a conversation's death finding its proposals through their `threadId`, and an imported
  proposal whose conversation is gone; a differential fuzz against the JS reference and the C++ server; the costs of
  §6.2; the audit of §6.3.
- **`mcp`.** `abilities-3` and the transcript (§7).
- **`tests/api`.** Sync over HTTP and the socket, each REST route, the internal doors, on a real PostgreSQL, happy
  paths only.
- **The copy.** Every digest equals the source's. An edited line, a missing receipt and a changed C++ answer each stop
  it with the target empty.
- **The switch,** end to end on a scratch stack: a version 16 build and a version 17 build of each app, each with unsent
  sets, before, during and after the window; a device that skipped roadmap's release; and stop, unstop, turn and the web's
  release through the guards.
- **Privacy.** A test inserts synthetic text into notes, names, messages and tokens and scans every captured line.

**Telemetry** is `sync.*` from the library, and `gym.mcp.<tool>`, `gym.rest.<route>` and `gym.internal.<door>` with
an outcome and a duration. The share tokens in a path are redacted, as C++ redacts them. The events the analytics
service counts (`gym_set_logged` and the others) come from the apps through the platform's own door, so nothing
moves.

## §14 Rulings

**Ruled** by the owner on 2026-12-22:
- **R-1 Gym and journal move in one window,** after roadmap, with one app release.
- **R-2 The switch is on the day of the release.** An app that has not updated works on the device and does not sync.
- **R-10 No way back.** A fault after the switch is mended on the new services. The C++ tables and a dump are kept.
- **R-11 `tools/lift-import` is deleted.**
- **R-13 The smoke test comes before the routes turn,** so the window can be undone until then.
- **R-14 The dump goes with the C++ tables,** a week after the switch.
- **R-15 Roadmap edits a device never sent before roadmap's release are left in its store without a word** (§3).

**Proposed:**
- **R-3 The composition is `gym` from version 17,** the first version whose name an app hears.
- **R-4 Find by an index, judge by a record** (§6.2). No write reads a history.
- **R-5 One table of receipts,** copied with the data, so what was begun before the move replays after it.
- **R-6 REST is the share links.** Everything else a device reads from its own log or an agent asks through MCP.
- **R-7 An unknown path under `/v1/gym/` is `410`,** for as long as an old Android build may hold a write.
- **R-8 The data moves in the library's import form,** written by the C++ store's own code.
- **R-9 One PostgreSQL,** a database and a role for each service.
- **R-12 Gym keeps `/v1/sync` and `/mcp`** (§3), so no app gets a second store for it.

## §15 For the owner

1. **When is the window?** At an hour the census showed quiet, which the owner picks. It is minutes long if both copies
   are clean, and the census found nothing the import would refuse.
2. **Does "no way back" still read right, now that the census has counted who uses gym and journal?** It was ruled before
   the count. If other people train or write here, a fault after the switch reaches them too. The new registry, the new name
   and both services all meet real people in the same hour.
3. **Does the host grow before both services are deployed?** The measurement of §12 decides it.
