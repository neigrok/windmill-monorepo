# The sync client in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`C-n`),
rejected shapes (`X-n`), points of law (`L-n`) and questions for the owner (`Q-n`) are numbered so reviews,
code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** A design. Nothing of it is built. One measured trial stands behind §7 and §10 (Appendix T). It
is built on the branch `rust-client`, beside the services' move to Rust, and merges after that move.

**Scope:** The client half of the sync engine, the *replica*, as a Rust library in `packages/sync`:
- what crosses between Rust and a host, call by call (§3);
- who holds the state (§4);
- its crates and their dependency rule (§5);
- what a host keeps, as named ports, with the web's written out (§6);
- its types and how they cross (§7);
- failure (§8), the proof (§9) and the budgets (§10);
- the day the web moves onto it (§11), the build order (§12) and the shapes rejected (§13).

The web is the first host. The iPhone and Android hosts are described only as far as the boundary must
hold for them (§5.4, §6); they are not designed here.

**Not here:** What a replica does lives in [engine.md](engine.md): the local store (§2.5), what clients
join (§3.4), the client algorithms (§7), the machines (§8), the wire (§9) and the clocks (§10). This
document never restates a rule of engine.md. It says how the Rust code is shaped to obey it, and cites the
section. The products' own rules (the domain kits) stay where they are. The server half is
[sync-server.md](sync-server.md), whose form this document follows.

## §1 Why once

Three engines implement engine.md §7 today: the JS reference (`packages/api-contract/sync/reference`,
7,264 lines, which the web also runs as its production engine), Swift (`apps/ios/Sync`, 15,043 lines of
core and replica) and Kotlin (`apps/android/sync-*`). A change to the law is written three times on the
clients and once on the server. On the web the reference checks itself: the oracle and the subject are
one program.

The owner ordered on 2026-12-24 that the client's decisions be written once in Rust, the web first, and
integrated later. *Decisions* are what engine.md §7 decides: the commit and its outbox, holds and Undo,
what a push result or a pulled page does to the store, recovery, the replica lifecycle and sign-in. What
a platform does better stays native: the database, the network, background work, the keychain, locks
between tabs, and the screens.

The day the web runs the Rust replica, the JS reference becomes what its name says: an independent
implementation the web's engine can be checked against (§9.4).

## §2 Principles

- **C-1 engine.md is the law.** The replica implements the client half of engine.md and passes every
  client-role file of the golden corpus (§9.1). Where the code and engine.md disagree, engine.md changes
  first, with a corpus vector that pins the change, as sync-server.md S-1 says for the server.
- **C-2 The library names no product.** sync-server.md S-2 holds for the replica's crates. A product
  reaches the replica as data: its registry, and its answers to the questions of §3.6.
- **C-3 A decision is a function.** Every decision is a pure function of its call and of the slice of
  the store it was given. It answers everything it wants done as one value. Time, randomness and ids are
  arguments (§3.3). Run twice on the same arguments it answers the same bytes.
- **C-4 Rust never calls the host.** The module imports nothing it could ask for data, so no host code
  ever runs under a Rust frame: no callback, no hook, no load on demand. What a decision lacks it names,
  the host supplies it, and the function is evaluated again (§3.5).
- **C-5 Nothing is held in Rust.** The store is the only durable state. The one value that lives in
  memory by law, the engine instance's, is held by the host and passed in (§4). Between two calls Rust
  keeps only the registry it was built from, which never changes.
- **C-6 Stored bytes are Rust's.** A host stores and returns bodies. It never parses one on its way to
  the store and never builds one (§7.2).
- **C-7 Every call is bounded** by the size of its arguments, which the wire's limits (engine.md §9.7)
  and the writer rule (engine.md §2.5) bound in turn. No call waits, locks or loops on anything else.
- **C-8 Content has no side door.** Rust has no logger and no panic message. An event is a closed enum
  of names, labels and counts, and an error crosses as a code (§8). A person's words, weights and ratings
  leave Rust only inside bodies and answers, which go to the store and the screen.
- **C-9 Cost is pinned.** Module size, load time and time per call have budgets with gates (§10).

## §3 The boundary

### §3.1 The picture

```
        host (web: web/src/platform/sync)                      Rust (packages/sync)
 ┌──────────────────────────────────────────────┐      ┌──────────────────────────────────┐
 │ transport, live channel, timers, leadership  │      │ sync_replica                     │
 │   hears an answer, a frame, a failure ───────┼─────▶│   prepare(heard) → steps, waits  │
 │                                              │      │                                  │
 │ store: one writer's transaction              │      │                                  │
 │   call + slice ──────────────────────────────┼─────▶│   decide(call, slice)            │
 │   loads what it lacks, answers, asks again ◀─┼──────│     → Lacks | Decided | Refused  │
 │   applies the batch, commits                 │      │                                  │
 │                                              │      │                                  │
 │ observation: a read transaction              │      │                                  │
 │   query + slice ─────────────────────────────┼─────▶│   read(query, slice) → records   │
 │   lists for React                            │      │                                  │
 └──────────────────────────────────────────────┘      │ sync_core  (stamps, joins, rows, │
   holds: the store, one instance value                │   digests, the registry)         │
                                                       └──────────────────────────────────┘
                                                         holds: the registry, nothing else
```

### §3.2 The calls, by where they run

A host makes five calls. They are named for where they run, because that is what a host must get right.

| Call | Runs | Takes | Answers | Why there |
|---|---|---|---|---|
| `Replica::new(registry, limits)` | once for each product's store, at open | the registry document, and the law's limits, which only a test shrinks, as the corpus's `limits` does | the replica, or the registry's refusal | The registry is parsed once (0.1–1.1 ms, Appendix T) and never changes while the store is open (engine.md §2.4). |
| `mint(kind, entropy)` | anywhere | the kind of id and random bytes | a replica id, an actor or a fork guard | The alphabets and lengths of D-2 and D-3 stay in Rust, and the id still comes in as an argument (§3.3). |
| `prepare(heard)` | outside every transaction | what was heard from outside the store: an answer's status and body, a live frame, a transport failure, a timer | the decisions to run, in order, each sized for one writer slice; the waits to arm; the new instance value | Parsing, checking and hashing an answer MUST NOT hold the writer (engine.md §2.5, which has each engine hash a chunk's rows before the chunk's transaction). |
| `decide(call, slice)` | inside the writer's transaction | one request with its arguments, and the rows loaded for it | `Decided`, `Lacks`, `Refused` or `Corrupt` (§3.4) | One decision is one transaction: it reads and writes the same snapshot (engine.md §2.5). |
| `read(query, slice)` | inside a read transaction, or the writer's | one query and the rows loaded for it | the records, or `Lacks` | A read has no batch by its type, so it needs no writer and cannot write. |

Every call is synchronous, takes bytes and answers bytes (§7.2), and holds no lock: a `Replica` has no
method that takes `&mut self`.

### §3.3 A call's arguments

`decide`'s call follows the corpus's client-step input (corpus README, Client steps): the same queues of
replica ids, actors, fork guards and draws, and a hook's answers as data, as the corpus's
`renameDeviceKeys` already is. So the corpus is the boundary's written specification:

| Argument | What it is | Where the host gets it |
|---|---|---|
| `request` | One of the closed list of §3.7. | The product's gesture, or a step `prepare` handed back. |
| `moment` | The clock readings `{wall, mono, boot}` (engine.md §10.4). Read once for a decision. | The platform's clocks. |
| `ids`, `actors`, `forkGuards` | The replica ids, actors and fork guards the decision may take, in order. | `mint`, from the platform's CSPRNG. |
| `draws` | Random bytes. A draw below an alphabet's length takes a byte by rejection, so a corpus draw, an index below that length, is the same byte. | The platform's CSPRNG: 64 bytes cover every ordinary call. |
| `instance` | The engine instance's value (§4). | The host's own variable. |
| `answers` | The product's answers to the questions asked so far (§3.6). | The product's hooks. |
| `binding` | The active binding the request was made under (engine.md §7.12). | What the host last published. |

### §3.4 What a decision answers

```rust
pub enum Decision {
    Decided(Decided),
    Lacks(Lacks),
    Refused(Refusal),
    Corrupt(CorruptRow),
}

pub struct Decided {
    batch: Batch,
    answer: Answer,
    instance: Instance,
}

pub struct Batch {
    writes: Vec<StoreWrite>,
    change: StoreChange,
    events: Vec<Event>,
}

pub struct Lacks {
    rows: Vec<Selection>,
    answers: Vec<Question>,
    ids: Vec<IdKind>,
    draws: usize,
}
```

- **`Decided`** is everything the decision wants done. `writes` put or delete one keyed body each.
  `change` names what moved (scopes with their record ids, entries, notices, the active binding) and
  carries no content: it is what the host tells its observers and its other tabs
  (engine.md §7.8's `changed(scope, ids)`). `events` are §8's. `answer` is the request's return value.
- **`Lacks`** names what the evaluation could not go on without (§3.5).
- **`Refused`** is an expected refusal with its code (a commit engine.md §7.1 turns away, a request made
  under a binding that no longer stands). Nothing is written.
- **`Corrupt`** names the table of a stored body that does not decode (§8).

### §3.5 One decision inside one transaction

The host runs one loop, the same for every request. The sketch leaves out the promise its caller awaits:

```js
decide(call) {
  const transaction = database.transaction(TABLES, 'readwrite', { durability: 'strict' });
  const slice = new Slice();
  let decided = null;
  transaction.oncomplete = () => this.adopt(decided);

  const round = () => {
    const decision = replica.decide(call, slice);

    if (decision.lacks) {
      const answers = product.answer(decision.lacks.answers);
      const drawn = entropy.supply(decision.lacks);
      call = call.with(answers, drawn);
      slice.load(transaction, decision.lacks.rows, round);
      return;
    }

    if (!decision.decided) {
      transaction.abort();
      return;
    }

    decided = decision.decided;
    store.apply(transaction, decided.batch.writes);
  };

  round();
}
```

- **IndexedDB.** A transaction ends by itself once no request is pending and control returns to the
  event loop. The first `decide` runs in the task that opened the transaction, and every later round
  runs inside the success callback of the last load it asked for, so a request is always pending or
  about to be placed. `slice.load` with nothing to load calls `round` at once, in the same callback.
  Nothing in the loop awaits: `decide` is synchronous, and so are a product's answers, as its hooks are
  today.
- **SQLite.** The same loop inside one `BEGIN IMMEDIATE`, with nothing asynchronous in it.
- **A slice that lacks a row.** A slice is a list of *answered selections*: what was asked, and what was
  found. A read inside an answered selection that finds nothing is an absent row, and the decision goes
  on. A read outside every answered selection ends the evaluation with `Lacks` naming the selection. The
  type that reads the slice has no method that answers for a key nobody loaded, so "not loaded" cannot
  be taken for "not there".
- **Evaluated again, not resumed.** After the host loads, `decide` runs from the start over the larger
  slice. By C-3 it reaches the same point with the same ids and draws, because they are in the call and
  not taken from a source that moved. A product is asked each question once: its answers ride in the
  call. This is engine.md §7.1's rule that no decision, identity draw or callback happens twice, kept by
  construction.
- **Bounded.** Most requests name their reads from the request alone and are decided in the second
  round. A decision that needs more than `DECIDE_ROUNDS` (8) rounds, or a `Lacks` that names nothing the
  call and slice do not already hold, is the replica's bug: the host aborts the transaction and reports
  it (§8).
- **Only `oncomplete` adopts.** The new instance value, the change and the events are taken in one
  place, after the transaction has committed. An aborted transaction leaves the host exactly where it
  was.
- **One at a time.** An engine instance runs its decisions through one queue: a transaction is opened
  after the one before it has completed or aborted and its outcome has been adopted. The store would
  order the transactions anyway; the queue orders the adoption of the instance value with them, so no
  decision starts from a value another is about to replace. Reads do not queue.

Two decisions in one transaction compose through the store: the host applies the first batch and the
second decision loads what it needs, which the transaction answers with its own writes. That is how the
read-and-commit form of `commit` and an ordered local act (engine.md §7.1) run: a `read` for the views,
the product's function over them, then `decide`, segment by segment, in one transaction.

### §3.6 Product code without callbacks

engine.md gives a product hooks that run inside the engine's transaction. Under C-4 none of them is
called from Rust. Each crosses in one of three ways:

| The law's hook | How it crosses |
|---|---|
| `rewriteDeviceValue`, `renameDeviceKey`, `mergeDeviceRow` (§7.7 step 1) | Questions, in the law's order: `decide` answers `Lacks` with the rows to rewrite, the host calls the hook for each, and the next round carries the answers. A join asks at most three rounds. |
| `onPushResult` and its `PushAnswer` (§2.5) | A question holding the result. The answer is the product's edits to its device rows and the notices it dismisses, as data. |
| `adoptDeviceRows` (§7.10), the pending device-row keys and the rows that end with a sign-out (§7.10) | Questions, answered as data. |
| the read-and-commit function, an act's `prepare` and segments (§7.1) | The host's sequence of `read`, the product's function and `decide` in one transaction (§3.5). |
| `liveHint` (§7.4, Appendix A) | An argument: the host reads the product's view and passes the boolean with the failure it reports to `prepare`. |

A hook that throws aborts the transaction in the host, where it was called. No exception ever unwinds
through a Rust frame.

### §3.7 The requests

The lists are closed enums. A request that is one corpus client step has that step's name; a step the
reference runs as several transactions (a pull's answer, chunk by chunk) is the same requests, which
`prepare` hands the host in order.

| Runs in | Requests |
|---|---|
| `decide`, from a gesture | `commit`, `commitAct` (one segment), `release`, `releaseAll`, `releaseDue`, `undo`, `requestInverse`, `releaseReversibleAct`, `dismiss`, `subscribe`, `unsubscribe`, `reconcile` |
| `decide`, from the lifecycle | `engineStart`, `signIn`, `cancelSignIn`, `signOut`, `discardUnsent`, `reidentify`, `epochChange`, `cleanup` (rows a transaction took out of every view, engine.md §2.5) |
| `decide`, for the sender | `push`: numbers the next request and answers its body, ready to send |
| `decide`, steps from `prepare` | a batch of push results, a hello heard, one chunk of a page, one settling slice, a frame, `releaseJoined` |
| `read` | `view` (drawn, stored), `notices`, `subscriptions`, `undoOffers`, `readInverseResult`, `anonCount`, the sign-in questions and the sign-out counts, `pull` (the request's body), `freshness`, `device` (the canonical device, for tests and support) |
| `prepare` | a push, pull or hello answered (status and body), a live frame, a transport failure with `liveHint`, a timer that fired |

A request body leaves Rust as the bytes to send, and an answer's body enters Rust as the bytes received.
The host adds the address, the headers and the credentials, and enforces the response bounds of
engine.md §9.7, which it reads from `Replica::limits` at open instead of from a copy of the constants.

## §4 Who holds the state

| State | Held by | Lives | A second tab | A killed process | A changed account |
|---|---|---|---|---|---|
| The tables of engine.md §2.5 | The store | Durably | Reads and writes the same store. Each decision loads inside its own transaction, so it sees every commit before it. | A decision is committed whole or not at all. | The active replica and its binding are rows. Every decision loads them first and decides under them. |
| The engine instance: its actor (D-2), the sender's backoff, the doubts (§7.9), the joined-pull fault runs (§7.7), a registry stop (§2.4) | The host, as one opaque `Instance` value passed into each call and adopted from `Decided` or `Prepared` | In memory, as the law has it | Has its own, with its own actor, as D-2 requires. | Is lost, as the law expects: the next launch mints an actor and runs `engineStart`. | The value records the binding it was made under. A decision that loads another binding starts from a fresh value with the same actor, which is the law's "ends every doubt" (§7.12). |
| The registry | Rust, inside `Replica` | While the store is open; immutable | Has its own copy of the same document. | Read again at open. | Unchanged. |
| The views React draws | The host's observation | In memory, derived | Folds the same `change` from the channel. | Rebuilt by `read`. | Rebuilt by `read`. |

Three rules follow, and they are what makes a wrong combination impossible instead of checked:

1. **Memory is never an input.** A decision's inputs are its call and its slice. The slice is loaded in
   the decision's own transaction. The only memory that enters is the instance value, and it enters as an
   argument. So there is no cached copy of the store that could be stale, in any tab.
2. **Views are output only.** What the host keeps for React is derived from `read` answers and feeds no
   decision.
3. **One place adopts.** The host takes a new instance value where the transaction completes and nowhere
   else (§3.5). Rust cannot be ahead of an aborted transaction, because Rust was never holding anything.

A request made earlier than its transaction (a gesture on a screen drawn before a sign-out in another
tab) carries the binding it was made under and is `Refused` when it no longer stands. That is the law's
own check of a request (engine.md §7.12), not a check of engine state.

Because of C-5 a host MAY drop the module and build a fresh one at any time: after a trap (§8), or after a
call that grew its memory past `MODULE_MEMORY_MAX`, since a module's memory never shrinks. Building one
with its registry took about 1 ms in the trial.

## §5 Workspace

### §5.1 Crates

| Crate | Holds | May depend on |
|---|---|---|
| `sync_core` | As today, plus what §5.2 moves in. | `base64`, `ryu-js`, `sha2` |
| `sync_replica` | The replica: its model, its decisions, its views, its calls and the door that carries them as bytes. | `sync_core` |
| `sync_replica_wasm` | The web's binding: `#[wasm_bindgen]` delegations to the door. No logic. | `sync_replica`, `wasm-bindgen` |
| `sync_replica_ffi` (later) | The phones' binding: UniFFI delegations to the door (§5.4). | `sync_replica`, `uniffi` |
| `sync_conformance` | Gains `replica/`: the in-memory host, the client-step runner, the differential and the simulator (§9). | every crate, as today |

`check-dependencies.sh` gains these crates and edges. `sync_replica` MUST NOT depend on `sync_server`,
`sync_memory`, `sync_postgres` or `sync_http`, and takes no crate from outside the workspace. Only a
binding crate may name `wasm-bindgen` or `uniffi`.

```
packages/sync/crates/replica/src/
  lib.rs
  replica.rs          Replica: the registry and the calls
  door.rs             Door: the calls over frames of bytes, the one codec (§7.2)
  call.rs             Call, Request, Query, Heard, Moment, Question and its answers
  outcome.rs          Decision, Decided, Lacks, Reading, Prepared, Refusal, CorruptRow, Event
  errors.rs
  identity.rs         minted ids and draws (D-2, D-3)
  clock.rs            offset and jump (engine.md §10.4)
  wire.rs             the bodies a replica sends and reads (engine.md §9.2–§9.5)
  store/
    selection.rs      Table, Key, Selection
    slice.rs          Slice: answered selections, bodies decoded when first read
    batch.rs          Batch, StoreWrite, StoreChange
  model/              the tables of engine.md §2.5, each with its one stored form
    device.rs  replica_meta.rs  entry.rs  confirmed.rs  notice.rs  device_row.rs  journal.rs
    instance.rs       the engine instance's value (§4)
    machines.rs       the intent and replica machines (engine.md §8.1, §8.2)
  decisions/          one file for each request `decide` takes (§3.7)
    commit.rs  commit_act.rs  hold.rs  inverse.rs  dismiss.rs  subscribe.rs  reconcile.rs
    push.rs  push_results.rs  hello.rs  page_chunk.rs  settle.rs  frame.rs  release_joined.rs
    engine_start.rs  sign_in.rs  sign_out.rs  reidentify.rs  epoch_change.rs  cleanup.rs
  recovery/           what a result does to the outbox (engine.md §7.7)
    refusal.rs  fold.rs  write_map.rs  restamp.rs  joined_predictions.rs
  views/              what `read` answers (engine.md §7.6)
    drawn.rs  stored.rs  notices.rs  counts.rs
  heard/              what `prepare` takes
    push_answer.rs  pull_answer.rs  hello_answer.rs  live_frame.rs  failure.rs  writer_slices.rs
packages/sync/crates/replica_wasm/src/
  lib.rs              the exported class and its five methods
```

### §5.2 What `sync_core` gives, and what moves into it

Used as it is: `json`, `jcs`, `number`, `stamp`, `clock` (`Hlc`), `id`, `seq`, `record`, `versions`,
`delta`, `join`, `row`, `digest`, `cursor`, `limits`, `order_key` and `declarations` (the registry). It
compiled for `wasm32-unknown-unknown` unchanged in the trial. The replica does not link `text::merge`:
a client's engine never joins a text (engine.md D-9).

A type moves into `sync_core` when both halves name it in a signature, in a pull request of its own that
changes no behaviour and whose proof is the server's tests. Known today:

- `RefusalCode` and `ProductCode` (`sync_server::refusal`) and `ErrorCode` (`sync_server::envelope`): the
  closed lists of engine.md §9.6. The server writes them and the replica matches on them exhaustively, so
  a new code breaks both builds.
- `OrderKey::between` and the drop rule (corpus `fracindex/*`, a client's files): they join
  `OrderKey::after` in `order_key`.

What does not move: the bodies. The server reads a push under its admission bounds and writes results;
the replica writes a push from its outbox and reads results. They are mirror images with different
owners, and the transcripts prove they agree (§9.2): the client runner asserts each request by JCS and
the server runner each response. The receipt and restore values of K-3 are decided by the same rule at
the pull request that first needs them: they move only if the two definitions would be the same type.

### §5.3 `unsafe`

The workspace forbids `unsafe_code`, and a binding generator's output contains it. The solution has three
parts.

1. **The door is safe Rust.** `sync_replica::door::Door` is the whole boundary as an ordinary type: bytes
   in, bytes out. Everything that could be wrong about the boundary is in it and is tested natively, by
   the whole corpus (§9).
2. **A binding crate only delegates.** `sync_replica_wasm` is the exported class and five methods that
   call the door. It keeps the workspace's lints, `forbid(unsafe_code)` among them.
3. **That is checked twice.** The trial compiled a `#[wasm_bindgen]` crate under `forbid(unsafe_code)`,
   and three controls failed to compile in the same crate: a handwritten `unsafe` block, a handwritten
   `#[unsafe(no_mangle)]` export, and `#[allow(unsafe_code)]`. The compiler reports this lint for code
   written in the crate and not for code another crate's macro expands. That is how the compiler reports
   lints, not a promise, so `check-dependencies.sh` also fails on the word `unsafe` in any source file of
   the workspace and on a binding crate that grows past its few lines or depends on anything but the
   replica and its generator.

What is generated is pinned: `wasm-bindgen` at an exact version, and the same version of its CLI. The
generated `unsafe` is the generator's, reviewed when the pin moves.

This is verified for `wasm-bindgen` 0.2.130 and not for UniFFI. If UniFFI's output is reported by the
lint, `sync_replica_ffi` alone leaves the workspace's lint table for a copy that differs in
`unsafe_code = "deny"` and allows it on the one generated module. The textual check still finds no
handwritten `unsafe`. That fallback is the dirty shape; it is used only if the clean one fails.

### §5.4 Swift and Kotlin, later

The boundary holds for a phone without change, which is why it has this shape:

- **No callbacks.** UniFFI's callback interfaces, and the threads they come back on, are not needed
  (C-4).
- **No `&mut self`.** A UniFFI object must be `Send + Sync`. `Replica` is, with no lock, because it is
  immutable (C-5).
- **Bytes.** The door's frames are `[Data]` and `List<ByteArray>`. Whether a phone gets generated records
  instead is decided when that host is built, by a measurement like Appendix T's; the door stays.
- **The loop is the same.** §3.5 inside one SQLite transaction. The iPhone's store already runs load,
  plan, batch (`apps/ios/Sync/Sources/SyncStore`), over planners that are pure and take the instance as
  a value; this design is that shape taken one step further, with the planners in Rust.

Where engine.md gives engines different behaviour (§15), a phone's variant is a request or an argument,
chosen by the host, never a `cfg`.

## §6 What the host keeps

| Port | What the replica needs of it | The web's |
|---|---|---|
| **Store** | Load a selection; apply a put or a delete; one writer's transaction; read transactions. | `store.js` over IndexedDB (§6.1). |
| **Transport** | Send bytes to `hello`, `push` or `pull` and hand back the status and the body, within the response bounds. | `transport.js`, `HttpTransport`: unchanged but for its bounds, which come from `Replica::limits`. |
| **Live channel** | Hand each frame to `prepare`; open under a binding and close when it changes (engine.md §7.12). | `transport.js`, `LiveChannel`: unchanged. |
| **Leadership** | Decide which engine instance runs the sender, the puller and the live channel. | `leadership.js`: Web Locks and `BroadcastChannel`, as engine.md §7.8 names them. Unchanged. A phone has one instance and no such port. |
| **Observation** | Turn a `change` into the lists a screen draws. | `observation.js` and `react.js` (§6.2). |
| **Telemetry** | Forward events and report failures. | `telemetry.js`: its allowlists stay, and its input becomes the `events` of a batch (§8). |
| **Clocks and entropy** | The `moment` and the random bytes of §3.3. | `performance.now`, `Date.now`, `crypto.getRandomValues`. |
| **Product answers** | Answer §3.6's questions synchronously. | The hooks a product registers with its session (`session.js`), as today. |
| **Wake-ups** | Arm the waits `prepare` and `decide` answer; report visibility, connectivity and leaving. | The timers and page-lifecycle handlers of `engine.js`. A phone adds its background tasks here. |
| **Credentials** | Nothing: a request's credentials are the transport's. | The browser's session (engine.md §9.1). A phone's keychain. |

### §6.1 The web's store

One IndexedDB database for each product, named as engine.md §7.8 names it, with one object store for each
table of engine.md §2.5. A key is an array the replica composed (the replica id first, then the table's
own parts); a value is the body's bytes. There is no index: a selection is a list of keys or a key
prefix, with an optional limit, and a prefix is a key range. A write puts or deletes one key.

The store knows tables and keys and nothing of what they mean. It does not order what it returns (the
replica orders a slice), compare versions, find what changed or keep a copy between transactions. A
SQLite host is the same port over one keyed table.

The store's version rises with this layout. §11 says what that does to a store on a device.

### §6.2 The web's observation

After `oncomplete` the host publishes the batch's `change`: to its own observers, and to the other tabs as
engine.md §7.8's `changed`. Each observation of a scope asks `read` for the record ids the change names
and replaces those records in its lists, so an unchanged record keeps its object and React keeps its
node. `read` answers each record with the place it takes in the scope's order, as a text that orders by
plain comparison, so the lists insert and remove without knowing the order's rule. A first read of a
large scope is read in key ranges, one bounded call each.

Overlay folding, visibility and counts (engine.md §7.6) move from `observation.js` into `views/`. What
stays in the host is the lists and their identity.

## §7 Types and how they cross

### §7.1 Types

Inside Rust a decision works on the domain's types and never on JSON passing through. A body is decoded
once into its entity (`OutboxEntry`, `ReplicaMeta`, `ConfirmedRow`, …, one for each table of engine.md
§2.5, with private fields and one stored form) and encoded once on the way out. The only `Json` a
decision touches is a field's value, which is JSON by law. Ids, keys, stamps and digests are
`sync_core`'s newtypes, and matches are exhaustive, as sync-server.md S-6 has it for the server.

On the web the host's side is typed by a handwritten `replica.d.ts` beside the module's loader: one type
for each request, query and answer. It is checked against the corpus, which uses every one.

### §7.2 Carriage: frames of canonical JSON bytes

A call's argument and its answer are each a list of byte strings, *frames*. Frame 0 is the call (or the
outcome) as canonical JSON: the request and its arguments, and a directory of the slice (each answered
selection and the keys found). Every further frame is one body, in the directory's order. A host packs
and unpacks frames with two small functions and looks inside frame 0 only.

- A body is the canonical JSON (RFC 8785) of its entity, as bytes. A confirmed row's body carries its
  hash, so a digest subtracts without hashing again, as sync-server.md R-3 has it for the server.
- A body goes from a store to Rust and from Rust to a store without passing through a host's JSON
  parser (C-6). A body that a host parsed and wrote again would no longer be the bytes Rust hashed.
- Rust decodes a body when a decision first reads it. A chunk of a pulled page is stored without its
  bodies being decoded in `decide` at all: the directory carries each row's key, seq and hash.
- What a screen needs as objects (a view's records, a notice, an answer) is `JSON.parse` of an answer
  frame, done by the host, for the records that changed.

The trial measured three ways to pass the same inputs and answers (Appendix T, Chromium, medians):

| Way | Join one record | Digest 1,024 rows, a row | Imports the module needs |
|---|---|---|---|
| UTF-8 bytes of JSON both ways | 3.9–4.0 µs | 2.8 µs | 3, all the generator's own |
| JSON text both ways (a string in, a string out) | 3.9–4.1 µs | 2.9 µs | 3 |
| Host values both ways (objects read and built member by member) | 7.7–7.9 µs | 4.8 µs | 20 |
| of which: parsing the bytes alone | 1.2–1.3 µs | 1.0 µs | |
| the JS reference on objects already in memory | 0.55–0.60 µs | 5.5–5.7 µs | |

Bytes and text cost the same within the noise, and host values cost twice as much and need seventeen more
imports. Bytes are chosen over text for C-6: they are what the store holds and what a response body is,
on every platform, with no change of encoding at the door.

Against the reference on objects in memory, a join through the door is about seven times slower, and a
row's hash about twice as fast. Neither decides anything. A decision crosses the door once and touches a
handful of records, so it costs tens of microseconds, inside a transaction whose smallest durable commit
took 0.3 ms in the same browser. What the figure does rule out is a boundary drawn around small
functions called once a record (§13, X-4).

A binary format of our own (bincode, postcard, a schema) is rejected: the law already defines one
canonical form for the wire and the corpus one for the device, a second codec would have to be written
and proven for every entity in Rust and again in each host, and what it would save is the 1 µs a row that
parsing costs.

## §8 Failure

No panic takes a page down, and nothing a person wrote leaves through a failure.

| What happens | What the replica does | What the host does | Reported as |
|---|---|---|---|
| A call is refused (engine.md §7.1's refusals, a binding that no longer stands, a malformed request) | Answers `Refused` with a code. Writes nothing. | Aborts the transaction and gives the product the code, as today's `CommitError`. | One structured line: operation, product, door, the code, duration. Not an issue. |
| A stored body does not decode | For a notice, a cursor and a receipt, what engine.md §7.6, §7.5 and §7.4 say. For any other table, answers `Corrupt` with the table's name. Writes nothing. | Aborts the transaction, stops that store's engine and shows the status. It never drops the store by itself: unsent work may be in it. | `sync-storage`, once, with the table's name and nothing of the row. |
| The module traps (a panic compiles to an abort, which a host sees as `RuntimeError: unreachable`) | Nothing: it is gone. | The one wrapper that calls the module catches it, aborts the open transaction, discards the module and builds a fresh one (about 1 ms). The operation fails as a transaction that did not commit: a gesture answers an error, the sender and the puller back off as for a hook that failed (engine.md §7.4). | `sync-replica`, a new operation, with the request's kind and the trap's stack, which holds function indices and no value. |
| A decision does not settle in `DECIDE_ROUNDS`, or asks for what it has | — | The same as a trap, without discarding the module. | `sync-replica`, with the request's kind. |
| A product's hook throws while answering a question | — | Aborts the transaction, as engine.md §7.4 says for a hook that throws. | `sync-hook`, as today. |
| The transaction does not commit (quota, a closed database) | — | Nothing was adopted (§3.5). The host's handling of storage failures is unchanged. | `sync-storage`, as today. |

Three structural points:

- **A trapped module is never called again.** In the trial the same instance answered the next call
  after a trap, as if nothing had happened, with whatever its memory then held. So the instance lives in
  a private field of the wrapper, which replaces it before it rethrows. No other code can reach a
  module.
- **A trap loses nothing.** By C-5 there is nothing in the module to lose. The host's instance value is
  the host's, and the transaction did not commit.
- **Content cannot reach a report.** Rust has no logger: the module's imports are three functions of the
  generator's own, and a build check holds the list to exactly those (§9.8). `Event` has no field that
  could hold a person's text: its fields are enums, counts and durations. A panic has no message,
  because none is formatted. An error's text stays in Rust for its tests, and the door carries its code.
  The shipped module is stripped of its function names (11 KB of the trial's compressed size). Its
  unstripped twin is kept as an artifact of the same build, and a trap's stack is read against it.

## §9 The proof

The replica implements the engine for the client role (engine.md §11) when everything below passes in CI.
Everything runs through the door, on bytes, natively, so the codec is proven by the same runs.

### §9.1 The corpus

`sync_conformance`'s ledger keeps one standing for every corpus file (sync-server.md §12.1). The replica
claims every file whose standing is the client's today. The corpus has 93 files:

| Role | Files | Standing |
|---|---|---|
| all (30) | `constants.json`, `stamp/{order,codec}`, `hlc/{tick,observe}`, `jcs/values`, `join/{lww,ranked,fww,life,born,record}`, `derive/{slug,bounded}`, `identity/seeded`, `digest/{row,scope}`, `registry/{refusals,ids,references}`, `text/{tokens,script,diff3}` | Claimed once, by `sync_core`, which both halves link. Nothing new to claim. |
| | `protocol/{hello,push,pull,live,join,skew,whole}.jsonl` | The server runner's today. The replica adds the client runner (§9.2). |
| client (34) | `hlc/{offset,jump}`, `fracindex/{between,drop}`, `machine/{intent,replica}`, `view/{drawn,stored,declared}`, `commit/{acts,deltas,grouping,guards,ids,retire,supersede,throws}`, `hold/{release,undo}`, `undo/{journal,restore}`, `refusal/{base-unknown,fold,pull-faults,restamp,transport}`, `write/{map,references,scoped-predictions}`, `refs/traversal`, `lineage/{signin,signout,start}`, `pull/pages` | Claimed, every vector: `fracindex/*` by `sync_core`'s `order_key`, where the type lives (§5.2); the rest by `sync_replica`, the files of client steps through the client-step runner. |
| server (29) | `admit/*` (18), `identity/table`, `text/merge`, `envelope/{credentials,bodies,versions}`, `push/{serve,response-bound}`, `pull/{serve,hello}`, `live/death`, `machine/scope` | The server's. Not the replica's. |

Each product's corpus runs with that product's registry and no product code. Roadmap's and journal's
`client.json` are claimed. The products' `admit.json`, and journal's `hello.json` and `revisions.json`,
are the server's.

A file is `pending` from the pull request that adds the ledger's client column until the one that claims
it (§12). `pending` is printed with its count in every run and is not a pass: the gate of §12's step 7
is a ledger with none.

### §9.2 The transcripts

A client runner for all seven transcripts, as the corpus README defines it: it builds each device,
performs the client actions, asserts that the replica sends exactly each `request`, feeds each `response`
and frame, and asserts the `end` line's devices and `ended` logs. A second run plays each transcript with
the Rust server in memory (`sync_memory`) answering the Rust replica, so one process holds both halves
and both sides of every line are asserted.

### §9.3 Properties

engine.md §11.2's properties that are a client's, and four of the boundary's own: a decision is
deterministic (the same call and slice answer the same bytes); a decision evaluated over a larger slice
than it needs answers the same batch; every body round-trips through its entity to the same bytes; a
batch applied to a store and read back is the device the corpus expects.

### §9.4 The JS reference as the oracle

A differential, beside the server's (sync-server.md §12.2). A seeded generator makes client steps. The
Rust server in memory answers the pushes and pulls. The JS reference's client, in a Node process spoken to
in JSON lines, and the Rust replica, through the door, are given the same steps, the same ids and draws
and the same answers' bytes. After every step their return values, their canonical devices, their `ended`
logs and their events are compared by JCS. A difference is reported as its seed and its step.

This is the check the web cannot have today, and it is why the reference is kept as it is: once the web
runs Rust, the reference is the web's only independent implementation.

### §9.5 Replay fuzz

engine.md §11.3's simulator, in Rust: several replicas, each an in-memory host over the door, against the
Rust server in memory, with the fault list of §11.3 and the coverage rule of the corpus README (Replay
coverage): a floor for each listed event, at the sizes its own survey shows. A process death drops a
host's instance value and whatever was not committed; a death between two chunks, two settling slices or
two result batches falls out of §3.2, where each is its own `decide`. Two instances over one store are
two tabs. Any panic is a failure.

### §9.6 The web's suite as acceptance

`web/test/platform/sync` is 19 files and about 230 tests, and it is the acceptance test for §11: it MUST
pass against the Rust-backed engine with its assertions unchanged. Today it cannot be that, because it
reads the engine's memory in about 510 places (`engine.device`, `activeReplica`). So it moves in two
steps:

1. Before the swap, against today's engine: the tests read state only through one helper that answers
   the canonical device, the corpus's `DeviceJson`. Today's engine answers it from its memory. The suite
   stays green, and from then on it tests behaviour and not a mechanism.
2. In the swap, the helper's body changes to the `device` query of §3.7. No assertion changes.

A test of a mechanism that goes away (the control records cached by revision, the write found by
comparing, the shared row generations) is deleted with it, and the swap's pull request names each deleted
test beside the store-port test that replaces it.

After the swap `corpus.test.js` runs the client corpus through the built module in Node, and
`fuzz/runtime.test.js` keeps a reference device beside the engine and compares the two after every step.

### §9.7 Privacy

A canary run: the replay fuzz with a marker string in every field value, every note and every id a
person could type. No event, no refusal, no `Corrupt` and no frame 0 of an outcome outside its `answer`
may contain the marker. It is a test of C-8 and runs with the fuzz.

### §9.8 The built module

Checked on the built `.wasm` in CI: its imports are exactly the allowed three; its compressed size is
within §10; a deliberate trap is caught, the module replaced and the next call answered; the client
corpus passes through it in Node.

## §10 Budgets

Measured on the trial module, which holds `sync_core` (the registry's loader, JSON, JCS, records, joins,
rows, digests) and the text merge, which the replica will not link. It holds none of the replica's
decisions, so the size of the real module is an estimate until §12's step 8 measures it.

| What | Today's JS engine | The trial | Budget for the replica | Gate |
|---|---|---|---|---|
| Compressed size (brotli 11), stripped | 65.7 KB for the whole engine bundle, of which the reference is about 42 KB | 143.1 KB, and 2.6–3.4 KB of glue | **400 KB**. Estimated 330–410 KB (below). | The built module's size, in CI. Passing 400 KB stops the work for a decision; it is not raised in passing. |
| Raw size | 236 KB minified | 420 KB | Within the offline shell's precache budget, of which it will take about a quarter | `offlineShell.js`'s own check. |
| Load: fetch from cache, compile, start, read the registries, first call | 4.3–5.1 ms to import the bundle; 5.7–5.9 ms at 4× CPU throttle | 5.0–7.7 ms; 16.3–17.5 ms at 4× | **40 ms at 4×**, and never before first paint: the module is fetched beside the store's opening | The Chromium script of Appendix T, in CI, on the built module. |
| A decision for one gesture (a commit of up to ten changes), Rust's time | Not measured apart from its transaction | 4–5 µs for each record that crosses | **200 µs** median | `sync_conformance`'s latencies, natively, and the Node script on the module. |
| A pulled row: decode, hash, store | 5.5–6.6 µs a row to hash | 2.8–3.5 µs a row | **5 µs** a row; a chunk holds the writer within the writer rule (engine.md §2.5) | The same, and `benchmark-pull-chunks.mjs` on the swap. |
| A view's record, from the store to an object | A fold over rows in memory | 3.3–4.1 µs to cross, plus `JSON.parse` | **10 µs** a record; a first read of 10,000 records in slices of 16 ms or less | The same. |
| The module's memory | — | Not measured | Pinned at step 8, with `MODULE_MEMORY_MAX` (§4) | A first pull of the largest fixture. |

- **The size estimate.** The replica adds its decisions to the trial's 366 KB of code. Two existing
  pairs give the ratio of a replica to its core: 1.5 by lines in Swift (9,023 to 6,020) and 2.1 by
  minified bytes in the JS bundle (101 KB to 49 KB). That is 550–770 KB more code, a module of about
  1.0–1.2 MB raw and, at the trial's ratio of 0.34, 330–410 KB compressed. The top of the estimate
  passes the gate, and the gate is where the work stops for a decision. The module replaces about 42 KB
  of JS (the reference's share of the bundle's minified bytes), so the web's sync engine grows between
  five and seven times in transfer size.
- **Known levers,** unused: `opt-level = "z"` (5 % smaller and 30–60 % slower in the trial, so `"s"` is
  chosen); `wasm-opt`, not measured; error texts as codes (`errors` is 26 KB of code and part of 49 KB of
  data); the registry's loader, 31 % of the trial's code.
- **Against the JS engine on the day:** `benchmark-pull-chunks.mjs` and `benchmark-board.mjs` are run on
  both engines on one machine, and the swap's pull request shows them side by side. A figure more than a
  quarter worse than today's, other than size, is explained there or fixed first.
- **The longest call** is `prepare` on the largest answer engine.md §9.7 allows. If step 5 or step 4
  measures it past 16 ms at 4×, `prepare` answers a continuation (the bytes left over) for the host to
  pass back, which is still no state in Rust. The widest answer of all is an opted push response
  (`SCOPED_RESPONSE_MAX_BYTES`): step 4 measures the module's time and memory on one, and
  `MODULE_MEMORY_MAX` is set from it.

## §11 The day the web moves

One pull request, after §12's steps 1 to 9. No compatibility is kept.

**What changes in `web/`:**
- `src/platform/sync/replica/` (new): the module's loader, the wrapper that owns it (§8), the two frame
  functions and `replica.d.ts`.
- `store.js` becomes the store port of §6.1 and the loop of §3.5.
- `engine.js` stops importing the reference. Each of its methods builds a request and runs the loop. Its
  transport, timers, page lifecycle and session handling stay.
- `observation.js` keeps its lists and takes its records from `read` (§6.2).
- `transport.js` reads its bounds from `Replica::limits`. `leadership.js`, `session.js`, `react.js` and
  `telemetry.js` keep their shape.
- The build makes the module (`scripts/build-sync-replica.mjs`, in `pretest` and `prebuild`, skipped
  when its inputs did not change), serves it as an asset and precaches it in the offline shell. The web's
  CI job gains the Rust toolchain and the pinned `wasm-bindgen` CLI.
- `scripts/check-sync-browser.mjs` turns around: the bundle MUST hold no module of the reference and MUST
  hold the replica's module.

**What goes away:** the reference from the shipped bundle (151 KB minified of 236 KB); the device built
whole in memory for every transaction; the write found by comparing that device with what was loaded;
the control records cached by revision; the replay after a missing scope; `registryGate.js`, whose state
is the instance's; the overlay fold in `observation.js`. The reference stays in the repository as the
oracle and as the corpus's generator, imported by tests only.

**The stores on devices.** The store's version rises, and the new layout does not read the old one. At
its first open the new build deletes the old object stores and pulls again. What the server holds comes
back. **Work not yet sent on that day is lost with the old store:** every entry that was held, ready or
sent without an answer, and everything in a signed-out replica, which exists nowhere else. This is the
price of keeping no compatibility, and it is the owner's to accept (§15, Q-2). The way to lose nothing
without writing any compatibility code is to drain first: open the last JS build online until nothing is
unsent, and sign in on a browser that holds signed-out records.

## §12 The build order

Each step is one pull request: whole, tested, small enough to review. The corpus is the test written
first. From step 2 every client file is in the ledger as `pending`, so a step is done when its files are
claimed and nothing is skipped in silence.

| # | Pull request | Proves | After |
|---|---|---|---|
| 1 | **Core moves.** The codes of engine.md §9.6 and `OrderKey::between` into `sync_core` (§5.2). | The server's suite, unchanged. `fracindex/*` claimed whole. | — |
| 2 | **The replica's model and its door.** The entities of engine.md §2.5 and their stored forms, the slice, the batch, the machines, the clock's offset and jump, the views, the door's codec, the in-memory host and the client-step runner, the ledger's client column. | `machine/{intent,replica}`, `hlc/{offset,jump}`, `view/*`; §9.3's round-trip and determinism properties. | 1 |
| 3 | **Commit, holds and Undo.** | `commit/*`, `hold/*`, `undo/*`, `refs/traversal`. | 2 |
| 4 | **The sender and recovery.** Numbering, results, refusal, fold, the write map, restamp. | `refusal/{fold,restamp,base-unknown,transport}`, `write/*`. | 2 |
| 5 | **The puller and the live channel.** Pages, chunks, settling, reset, epoch change, frames, subscriptions, doubts. | `pull/pages`, `refusal/pull-faults`. | 2 |
| 6 | **The lifecycle.** Engine start, sign-in, sign-out, re-identify, the fork guard. | `lineage/*`. | 2 |
| 7 | **The whole replica.** The transcripts' client runner, the products' client files, the differential (§9.4), the replay fuzz (§9.5), the canary (§9.7), the latencies. | All seven transcripts, `roadmap` and `journal` `client.json`, a ledger with nothing pending. The replica implements the engine for its role. | 3, 4, 5, 6 |
| 8 | **The web's module.** `sync_replica_wasm`, its build, and §9.8's checks. | The real size, load and memory against §10. | 2; its gates need 7 |
| 9 | **The web's suite off the engine's memory** (§9.6, step 1). In `web/` only, against today's engine. | The suite is green and reads no engine memory. | — |
| 10 | **The web on the replica** (§11). | The suite of step 9 with no assertion changed; the benchmarks side by side. | 7, 8, 9 |

Steps 3, 4, 5 and 6 run beside each other: each owns its files under `decisions/`, `recovery/` or
`heard/` and its corpus files, and starts every vector from a device the corpus gives. Step 8 runs
beside them once step 2 has the door. Steps 1 and 9 are free of the rest, but each touches code another
branch owns (the server's crate, `web/`), so each lands when that branch is quiet.

An older plan in the Rust tree puts some fifteen test-first steps before the replica is built. This list
proves the same with what already exists: the corpus is the suite written first (steps 2 to 7), the
transcripts and the differential are the wire and interoperation tests, the replay fuzz is the fault
suite, the canary is the telemetry test, and the web's own suite is the host's.

## §13 Rejected shapes

- **X-1 Network and database in Rust too.** In a browser the database is IndexedDB, which answers only
  through the event loop. Rust would reach it through hundreds of imported functions and asynchronous
  glue, a transaction's life would depend on how a Rust future is resumed, and C-4's proof, a module
  with three imports, would be gone. The network is the same story on every platform: cookies and
  keepalive in a browser, the system's trust store, proxies and background sessions on a phone. They are
  platform policy with platform lifecycles, they hold no rule of engine.md, and a second network stack
  in each app would be weight with no decision in it. Deterministic simulation, the reason to want them
  in Rust, is already had: every decision is pure, so the fuzz runs the real decisions over a store in
  memory (§9.5).
- **X-2 The whole state in Rust memory.** Loaded at open and written behind. A second tab has a second
  memory over the same store, so every write must invalidate the other, which is a check, not a
  structure. A transaction that aborts leaves memory ahead of the store. A trap takes the state with it.
  The store's content is held twice, in memory that never shrinks. The web's engine today is half of
  this shape, a device in JS memory checked against a revision, and its suite reaches into that memory
  in 510 places.
- **X-3 The JS reference kept as the web's engine.** It works today. But then the client's decisions are
  written in JS, Swift, Kotlin and, for the phones, Rust, and the web keeps the one engine that no
  independent implementation can check. The web is also the cheapest place to prove the replica: its
  tests run in Node in seconds, with the reference beside it on the same machine.
- **X-4 Rust for the shared rules alone** (stamps, joins, digests, the registry, with each platform's
  decisions left as they are). It draws the boundary around small functions called once a record. The
  trial measured that boundary: in the browser a join through it costs 3.9–4.0 µs against 0.55–0.60 µs
  in JS, for every record of every view. It would ship at least 143 KB to share the code that is
  duplicated least and breaks least, and leave the outbox, Undo, recovery and sign-in, where the engines
  differ, written three times.
- **X-5 Callbacks from Rust into the host,** for loads or for hooks. A load cannot be answered
  synchronously by IndexedDB, so the host would have to preload whole scopes, which is today's replay
  after a missing scope. Host code under a Rust frame can call the module again, and a hook that throws
  unwinds through it. On a phone it means callback interfaces and their threads. §3.5 costs one more
  evaluation of a pure function.
- **X-6 One exported function for each operation,** with generated typed arguments. Thirty exports, each
  with its glue, drifting apart on each platform. One door with a closed list of requests keeps a binding
  to a few lines, and the corpus already types the requests.
- **X-7 Host values across the boundary** (`serde` with a value bridge). Twice the time and seventeen
  more imports in the trial, and a serialization framework in a workspace that has none.
- **X-8 A binary format of our own.** §7.2.
- **X-9 The module in a worker.** It would take every read off the main thread and make every view
  asynchronous, to save tens of microseconds a call. Because Rust has no ambient I/O, a host can move
  the module into a worker later without the boundary changing.
- **X-10 A view form stored beside each row,** so that a row without overlay reaches a screen without
  crossing. Two forms of one fact. Not before a measurement asks for it.

## §14 Dirty shapes seen

Each beside its cleaner alternative. The first six are in today's code; this design removes them or names
the step that does.

| Dirty | Cleaner | Where |
|---|---|---|
| The web's store finds what to write by comparing the whole device before and after a change. | The decision names its writes: a batch. | §3.4, §11 |
| The web keeps the store's control records in memory and trusts them while a revision number matches. | Memory is never an input. | §4 |
| The web's tests read the engine's memory. | One read of the canonical device. | §9.6 |
| The reference is the web's production engine, so the oracle and the subject are one. | The reference is tests only. | §9.4 |
| Product hooks run inside the engine's transaction, under its frames. | Questions and answers. | §3.6 |
| A host copies the law's constants (the response bounds in `transport.js`, the writer's slice in `store.js`). | `Replica::limits`. | §3.7 |
| `sync_server` holds the codes both halves name, because it was built first. | They are `sync_core`'s. | §5.2 |
| A module instance still answers after it trapped. | The wrapper owns it and replaces it. | §8 |
| A binding crate that must allow `unsafe_code` for its generator. | The door is safe Rust and the binding only delegates. | §5.3 |
| engine.md states several rules once for each engine. | One rule, or one named argument. | §15 |

## §15 Open: the law, and the owner

### What the law must settle

This design works around none of these. Each is written down for engine.md's editor.

- **L-1 No Rust client.** engine.md §0 lists the clients as JS, Swift and Kotlin, and §11 gives the
  client role to those three. The replica needs a place in both before it claims a file.
- **L-2 Nine corpus files have no role in §11.1's table:** `derive/bounded`, the three of `registry/`,
  `push/response-bound`, `refs/traversal`, `refusal/pull-faults`, `write/references` and
  `write/scoped-predictions`. The corpus README gives each a role, and §9.1 follows the README.
- **L-3 Rules stated once for each engine.** With one replica each becomes one rule, or an argument a
  host passes. Found so far:
  - §7.1: "Browser storage may replay pure deterministic load", "Native prepare loads once". Under §3.5
    every host may evaluate a decision again over a larger slice, and no draw or callback happens twice.
    The behaviour the rule protects is unchanged; its wording names engines.
  - §7.7 step 1: each client takes the device hooks once, as `DeviceHooks` on Swift and Kotlin and "in
    the write's context" on the reference and the web. §3.6 asks them as questions on every host.
  - §7.4: a hook whose answer cannot be applied is reported "under its own static operation", but "the
    Swift engine's hooks cannot throw; an answer it cannot apply fails the batch as malformed". One
    replica needs one of the two. This design takes the first.
  - §7.12: `activeBinding()` is defined three ways (a string read from the store in the browser, a count
    in Swift, a seat key in Kotlin). This design takes the browser's, because it is the store's.
  - §2.5: `DeviceMeta.session` is "the browser engine's alone", and the browser keeps no
    `pendingSignIn`. These stay a host's variants (§5.4), which the law should name as such.
- **L-4 A stored row that does not decode.** The law says what an undecodable notice (§7.6), cursor
  (§7.5) and receipt (§7.4) do. It is silent on a confirmed row, an outbox entry, a meta row or a journal
  row. §8 proposes: nothing is written, that store's engine stops and reports, and nothing is dropped.

### What only the owner can answer

- **Q-1 The module's size.** The web's sync engine grows from about 66 KB to an estimated 350–440 KB
  compressed, for one engine on every platform and a reference that can check it. **Recommended: accept,
  with the gate at 400 KB for the module,** fetched beside the first paint and held by the offline
  shell. The alternative is X-3: the web keeps the JS engine and Rust serves the phones only.
- **Q-2 Work not yet sent on the day the web moves** (§11). **Recommended: drop the old store and drain
  by hand first,** while every browser that holds a store can be reached. If by then people other than
  the team hold signed-out records in a browser, write a one-time import through the canonical device
  instead, and delete it a release later.
- **Q-3 Which phone follows the web.** **Recommended: the iPhone,** whose store already runs load, plan
  and batch, so its host changes least; then Android, whose engine is the oldest shape.
- **Q-4 The reference's future.** Once every client runs the replica, the JS reference is the only
  independent client and the generator of the corpus. **Recommended: keep it as both,** and keep paying
  for its upkeep. A replica checked only against itself is the position the web is in today.

## Appendix T: the trial

**What was built.** A scratch crate outside the repository, with its own target directory, depending on
`sync_core` by path: `crate-type = ["cdylib"]`, toolchain 1.99.1 with the `wasm32-unknown-unknown` target,
`wasm-bindgen` 0.2.130 and its CLI at the same version installed into the trial's folder,
`unsafe_code = "forbid"`, release profile `opt-level = "s"`, `lto = true`, `codegen-units = 1`,
`panic = "abort"`. `sync_core` compiled for the target unchanged. No `wasm-opt` was run.

It exports one class that holds a parsed registry, as `Replica` would, and three pieces of work on
inputs from the corpus, each taking a list of inputs and answering a list:
- **join**: `join/record.json`'s `{type, a, b}`: decode a record and a delta, join them, encode the
  record;
- **merge**: `text/merge.json`'s `{stored, base, mine, revisions}`: the server's text merge;
- **digest**: `digest/row.json`'s and `digest/scope.json`'s rows: decode each row, take its page form's
  hash, sum the digest.

Each is offered three ways: JSON text in and out, UTF-8 bytes in and out, and host values in and out
(objects read and built through `js-sys`). A fourth method parses its bytes and answers a count, and a
fifth panics on purpose.

**How it was measured.** One workload file is run by a Node script and by a page in headless Chromium
(Playwright's Chromium 145, the module fetched from a local server and compiled with
`compileStreaming`). The JS reference runs the same inputs through `joinRecord`, `mergeText` and
`scopeDigest` on objects already parsed. Before anything is timed, every answer of every way is compared
with the reference's by JCS: 639 inputs, all equal. A figure is the median of five rounds, each long
enough to pass 40–50 ms; a load figure is the median of 20 fresh modules, or 10 at the throttle. The
machine is an M3 Pro Mac with other work running: the one-minute load average was between 4.6 and 5.6
through every run and is the same for every figure below. Each script ends in under 20 s. Every script
was run twice; where two medians are given they are the two runs. The page's timer has a resolution of
0.1 ms. In Node the digest of 1,024 rows was noisy: in its first run the reference's median read 15.4 µs
a row and the bytes way 5.2, and four later runs gave what the table holds. The host-values way stayed
noisy there and is given as its range.

**Size** (bytes):

| Build | Raw | gzip 9 | brotli 11 |
|---|---|---|---|
| `opt-level = "s"`, function names kept | 555,507 | 185,789 | 154,070 |
| `"s"`, stripped | 420,185 | 172,081 | 143,098 |
| `"s"`, stripped, without the host-values way | 410,098 | 168,803 | 140,278 |
| `"z"`, stripped | 382,168 | 159,283 | 135,716 |
| `opt-level = 3`, stripped | 568,776 | 207,328 | 164,758 |
| the generated glue, with and without the host-values way | 16,946 and 12,467 | | 3,378 and 2,627 |
| today's JS engine, one minified ES module (esbuild 0.21.5 from `web/src/platform/sync/engine.js`) | 236,175 | 76,041 | 65,655 |

Of the JS engine's bytes 49,326 are the reference's core, 101,446 its client and 84,215 the web's own
files. Of the trial module's 366,367 bytes of code, the registry's declarations are 31 %, JSON 13 %, ids
8 %, errors 7 %, records 5 %, formatting 5 % and the text merge 5 %; its data is 49,012 bytes.

**Imports.** With the host-values way the module imports 20 functions. Without it, three:
`__wbg_Error`, `__wbindgen_throw` and `__wbindgen_init_externref_table`.

**Load** (ms, median of fresh modules, `"s"` build):

| Step | Node 20.13 | Chromium 145 | Chromium at 4× CPU throttle |
|---|---|---|---|
| Import the glue | 0.8 | 1.1–1.8 | 1.7–1.8 |
| Compile (in Chromium: fetch and `compileStreaming`) | 0.1 | 1.2–2.9 | 3.2–3.4 |
| Instantiate and start | 0.2–0.3 | 0.1–0.2 | 0.6–0.7 |
| Read the registries (roadmap 25 KB, gym 29 KB, journal 4 KB, probe 13 KB) | 1.0–1.1, 1.1, 0.1, 0.5 | 2.5–2.6 for the four | 10.9–11.1 |
| The first call, then the second | 0.06, 0.01 | 0.1 | 0.3–0.6 |
| All of it | | 5.0–7.7 | 16.3–17.5 |
| Import today's JS engine, minified | 3.5–3.6 | 4.3–5.1 | 5.7–5.9 |

**Calls** (µs a call, medians, `"s"` build):

| Work | Way | Node | Chromium |
|---|---|---|---|
| Join one record (175 B in, 99 B out) | the reference, objects in memory | 0.52–0.68 | 0.55–0.60 |
| | wasm, UTF-8 bytes | 4.7–5.5 | 3.9–4.0 |
| | wasm, JSON text | 5.7–6.2 | 3.9–4.1 |
| | wasm, host values | 10.3–10.5 | 7.7–7.9 |
| | wasm, bytes parsed and nothing else | 1.4 | 1.2–1.3 |
| Join 576 records in one call, a record | the reference | 0.51–0.53 | 0.59–0.60 |
| | wasm, UTF-8 bytes | 4.0–4.1 | 3.3–3.4 |
| | wasm, host values | 9.6–13.1 | 7.0–7.1 |
| Merge one short text (111 B) | the reference | 3.2–3.7 | 1.7 |
| | wasm, UTF-8 bytes | 3.4–3.5 | 3.0 |
| Merge one long text (7,376 B) | the reference | 28,700–29,700 | 29,700–29,800 |
| | wasm, UTF-8 bytes | 7,600–7,800 | 4,700–4,800 |
| Digest 1,024 rows in one call, a row (157 B) | the reference | 6.5–6.6 | 5.5–5.7 |
| | wasm, UTF-8 bytes | 3.3–3.5 | 2.8 |
| | wasm, JSON text | 3.5 | 2.9 |
| | wasm, host values | 10–13 | 4.8 |

By profile, in Node, UTF-8 bytes: a join is 3.9 µs at `opt-level = 3`, 4.7–5.5 at `"s"` and 7.3 at `"z"`;
a digested row is 2.7, 3.3–3.5 and 5.2.

**The store's own cost**, in Chromium with a profile on disk: one small put in a transaction of its own
took 0.3 ms at `strict` durability (0.1 at `relaxed`, the timer's resolution). 10,000 rows of about
160 B, read whole with `getAll`, took 19 ms as structured objects (today's form), 14 ms as JSON text and
17 ms as UTF-8 bytes; making objects of them took a further 4.6 ms for the text and 7.5 ms for the bytes.
Writing them in one transaction took 224–243 ms in every form.

**The trap.** The panic reached the host as `RuntimeError: unreachable`. The same instance then answered
the next call. A fresh module with its registry answered 0.8–1.3 ms later.

**Stripping.** `strip = true` in the profile removes a section the CLI reads, and the CLI warns. Its own
`--remove-name-section` gives the same size (419,839 raw, 143,059 brotli) without the warning, and is what
the real build uses. A trap in the stripped module reports its frames as `wasm-function[761]:0x5a7eb`,
which the unstripped twin's names resolve.

**The lint.** The crate compiles under `forbid(unsafe_code)`. Added to it one at a time, a handwritten
`unsafe` block, a handwritten `#[unsafe(no_mangle)]` function and `#[allow(unsafe_code)]` each fail to
compile.

**What the trial does not show.** The size, load and memory of a module with the replica's decisions in
it. A phone. Safari, where the web's own browser tests run and this trial did not. A processor slower
than this one's a quarter.
