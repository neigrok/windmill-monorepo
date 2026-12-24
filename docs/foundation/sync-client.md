# The sync client in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`C-n`),
rejected shapes (`X-n`), points of law (`L-n`) and questions for the owner (`Q-n`) are numbered so reviews,
code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** A design. Nothing of it is built. A measured trial stands behind §3.5, §3.6, §6.1, §7 and §10
(Appendix T). It is built on the branch `rust-client`, beside the services' move to Rust, and merges after
that move.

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
what a push result or a pulled page does to the store, recovery, the replica lifecycle and sign-in, and
what the engine does next and when. What a platform does better stays native: the database, the network,
background work, the keychain, locks between tabs, and the screens.

The day the web runs the Rust replica, the JS reference becomes what its name says: an independent
implementation the web's engine is checked against (§9.4).

## §2 Principles

- **C-1 engine.md is the law.** The replica implements the client half of engine.md and passes every
  client-role vector of the golden corpus. Where the code and engine.md disagree, engine.md changes first,
  with a corpus vector that pins the change, as sync-server.md S-1 says for the server.
- **C-2 The library names no product.** sync-server.md S-2 holds for the replica's crates. A product
  reaches the replica as data: its registry, its gestures and its answers to questions.
- **C-3 A decision is a function.** Every decision is a pure function of its call and of the slice of the
  store it was given. It answers everything it wants done as one value. Time, randomness and ids are
  arguments. Run twice on the same arguments it answers the same bytes.
- **C-4 Rust never calls the host.** The module imports nothing it could ask for data, so no host code ever
  runs under a Rust frame: no callback, no hook, no load on demand. What a decision lacks it names, the host
  supplies it, and the function is evaluated again.
- **C-5 Nothing is held in Rust.** The store is the only durable state. The one value that lives in memory
  by law, the engine instance's, is held by the host and passed in. Between two calls Rust keeps only the
  registry it was built from, which never changes.
- **C-6 Stored bytes and keys are Rust's.** A host stores and returns bodies under keys Rust composed. It
  never parses a body on its way to the store, never builds one, and asks the store for nothing but a key or
  a range of keys. What a decision would otherwise search for, the replica keeps as rows of its own, which
  by their structure cannot drift from their sources.
- **C-7 Every call is bounded** by the size of its arguments, which the wire's limits (engine.md §9.7) and
  the writer rule (engine.md §2.5) bound in turn. A decision reads what its request and the rows it loaded
  name, never a whole scope, outbox or journal. No call waits, locks or loops on anything else.
- **C-8 Content has no side door.** Rust has no logger and no panic message. An event is a closed enum of
  names, labels and counts, and an error crosses as a code. A person's words, weights and ratings leave Rust
  only inside bodies and answers, which go to the store and the screen.
- **C-9 Cost is pinned.** Module size, load time, time per call and the time of a gesture in the largest
  scope have budgets with gates.
- **C-10 The host schedules nothing.** What runs next, what is sent and when a timer fires are decisions.
  Every outcome names them, and a host does what it is told and reports what it hears.

## §3 The boundary

### §3.1 The picture

```
        host (web: web/src/platform/sync)                      Rust (packages/sync)
 ┌──────────────────────────────────────────────┐      ┌──────────────────────────────────┐
 │ one queue for each engine instance           │      │ sync_replica                     │
 │                                              │      │                                  │
 │ hears an answer, a frame, a failure, a timer │      │                                  │
 │   heard + instance ──────────────────────────┼─────▶│ prepare → instance, next         │
 │                                              │      │                                  │
 │ store: one writer's transaction              │      │                                  │
 │   call + slice ──────────────────────────────┼─────▶│ decide → Lacks | Refused |       │
 │   loads what it lacks, asks again          ◀─┼──────│   Decided: batch, instance, next │
 │   applies the batch, commits                 │      │                                  │
 │                                              │      │                                  │
 │ does what `next` says: runs, sends, arms     │      │                                  │
 │                                              │      │                                  │
 │ observation, a product's function            │      │                                  │
 │   query + slice ─────────────────────────────┼─────▶│ read → records | Lacks           │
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
| `mint(kind, entropy)` | anywhere | the kind of id and random bytes | a replica id, an actor, a fork guard or a gesture id | The alphabets and lengths of D-2 and D-3 stay in Rust, and the id still comes in as an argument (§3.3). |
| `prepare(heard, instance)` | in the instance's queue, outside every transaction | what was heard from outside the store: an answer's status and body, a live frame, a failure, a timer, what the page saw | the new instance value and `next` | Parsing, checking and hashing an answer MUST NOT hold the writer (engine.md §2.5, which has each engine hash a chunk's rows before the chunk's transaction). |
| `decide(call, slice)` | in the instance's queue, inside the writer's transaction | one request with its arguments, and the rows loaded for it | `Decided`, `Lacks`, `Refused` or `Corrupt` | One decision is one transaction: it reads and writes the same snapshot (engine.md §2.5). |
| `read(query, slice)` | inside a read transaction, or the writer's | one query and the rows loaded for it | the records, or `Lacks` | A read has no batch and answers no instance, so it needs neither the writer nor the queue, and cannot write. |

Every call is synchronous, takes bytes and answers bytes, and holds no lock: a `Replica` has no method
that takes `&mut self`.

### §3.3 A call's arguments

`decide`'s call follows the corpus's client-step input (corpus README, Client steps): the same queues of
replica ids, actors, fork guards and draws, and a hook's answers as data, as the corpus's
`renameDeviceKeys` already is. So the corpus is the boundary's written specification:

| Argument | What it is | Where the host gets it |
|---|---|---|
| `request` | One of the closed list of §3.7. | The product's gesture, or a step an outcome's `next` named. |
| `moment` | The clock readings `{wall, mono, boot}` (engine.md §10.4). Read once for a decision. | The platform's clocks. |
| `ids`, `actors`, `forkGuards` | The replica ids, actors and fork guards the decision may take, in order. | `mint`, from the platform's CSPRNG. |
| `draws` | Random bytes. A draw below an alphabet's length takes a byte by rejection, so a corpus draw, an index below that length, is the same byte. | The platform's CSPRNG: 64 bytes cover every ordinary call. |
| `instance` | The engine instance's value (§4). | The host's own variable, in its queue's turn. |
| `answers` | The product's answers to the questions asked so far. | The product's hooks. |
| `binding` | The active binding the request was made under (engine.md §7.12): the active replica's handle and its account. With it a decision names its keys before it has loaded a row. | What the host last published. |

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
    next: Next,
}

pub struct Batch {
    writes: Vec<StoreWrite>,
    change: StoreChange,
    events: Vec<Event>,
}

pub struct Lacks {
    rows: Vec<Selection>,
    questions: Vec<Question>,
    ids: Vec<IdKind>,
    draws: usize,
}

pub struct Next {
    run: Vec<Request>,
    send: Vec<Outbound>,
    wake: Vec<Wake>,
}
```

- **`Decided`** is everything the decision wants done. `writes` put or delete one keyed body each. `change`
  names what moved (scopes with their record ids, entries, notices, the active binding) and carries no
  content: it is what the host tells its observers and its other tabs (engine.md §7.8's
  `changed(scope, ids)`). `events` are telemetry's. `answer` is the request's return value.
- **`Next`** is what the engine does now, and `prepare` answers one too. `run` lists decisions to make at
  once, in order, each in a transaction of its own: a page's chunks, a batch of results. `send` is a
  request to make (its endpoint, and its body if it has one) or the live socket to open or close. `wake`
  gives each timer of a closed list (the sender, the puller, the hello, the holds, the reconcile, the
  live fallback, the cleanup, a sign-out's flush) the monotonic instant it fires at, or disarms it. A
  fired timer and an answer that arrives are things heard, and go to `prepare`. That is the whole of a
  host's scheduler (C-10).
- **`Lacks`** names what the evaluation could not go on without.
- **`Refused`** is an expected refusal with its code (a commit engine.md §7.1 turns away, a request made
  under a binding that no longer stands). Nothing is written.
- **`Corrupt`** names the table of a stored body that does not decode and that nothing else holds (§8).

### §3.5 One decision inside one transaction

The host runs one loop, the same for every request. The sketch leaves out the promise its caller awaits
and the queue's turn it runs in:

```js
decide(call) {
  const transaction = database.transaction(replica.tables, 'readwrite', { durability: 'strict' });
  const slice = new Slice();
  let decided = null;
  transaction.oncomplete = () => this.adopt(decided);

  const round = () => {
    const decision = replica.decide(call, slice);

    if (decision.lacks) {
      const answers = product.answer(decision.lacks.questions);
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
  runs inside the success callback of the last load it asked for. `slice.load` with nothing to load
  calls `round` at once, in the same callback. Nothing in the loop awaits. Measured in Chromium and
  WebKit (Appendix T): 200 rounds committed once, as did rounds that load nothing and rounds of 150 ms
  each; a round costs about 75 µs; a timer between two rounds ends the transaction, which is the
  control.
- **SQLite.** The same loop inside one `BEGIN IMMEDIATE`, with nothing asynchronous in it.
- **A slice that lacks a row.** A slice is a list of *answered selections*: what was asked, and what was
  found. A read inside an answered selection that finds nothing is an absent row, and the decision goes
  on. A read outside every answered selection is a lack. The type that reads the slice has no method
  that answers for a key nobody loaded, so "not loaded" cannot be taken for "not there".
- **Evaluated again, not resumed.** After the host loads, `decide` runs from the start over the larger
  slice. By C-3 it reaches the same point with the same ids and draws, because they are in the call and
  not taken from a source that moved. A product is asked each question once: its answers ride in the
  call.
- **Level by level.** An evaluation does not stop at the first thing it lacks. Its first `Lacks` names
  every selection the request itself names: the head, and for each change of a commit or each result of
  an answer its record, its entry and what is derived from them. Each later one names everything the
  rows loaded so far lead to. So a decision's rounds follow the depth of what it reads and never its
  width: a commit of thirty updates takes the rounds of a commit of one. Over the JS reference, with
  rows loaded when first read, no step vector of the corpus needs more than four levels; evaluated to
  the first missing row, a commit of thirty updates needs 32 rounds (Appendix T).
- **Bounded by progress.** Every `Lacks` MUST name a selection or a question that the call and the slice
  do not already hold. One that does not is the replica's bug: the host aborts the transaction and
  reports it. The store and an answer are finite, so the loop ends. A decision that passes
  `ROUNDS_ALARM` (64) rounds is reported once, with its request's kind and its count, and goes on: a
  fixed limit would refuse the same lawful decision every time it was tried.
- **Only `oncomplete` adopts.** The new instance value, `next`, the change and the events are taken in
  one place, after the transaction has committed. An aborted transaction leaves the host exactly where
  it was.

### §3.6 Product code without callbacks

engine.md gives a product code that runs inside the engine's transaction. Under C-4 none of it is called
from Rust. It is of two kinds.

**Hooks are questions.** A hook takes values and answers values. `decide` asks it in `Lacks`, the host
calls it, and the next round carries the answer. One question carries an ordered list: every call of the
hook that nothing of Rust's separates, for the host to make in order, each over what the one before
left.

| The law's hook | The question |
|---|---|
| `onPushResult` and its `PushAnswer` (engine.md §2.5) | The results of one batch, in order, with the product's device rows. The answer is the rows' edits and the notices each result dismisses. A result whose write map moves device rows ends the list. |
| `rewriteDeviceValue`, `renameDeviceKey`, `mergeDeviceRow` (engine.md §7.7 step 1) | For one joined record, in the law's order: every value to rewrite; then every key to rename; then, for each key that rows meet on, the kept row and the moved ones in order. Three rounds for a joined record, whatever its rows. |
| `adoptDeviceRows`, the pending device-row keys and the rows that end with a sign-out (engine.md §7.10) | One question each, answered as data. |
| `liveHint` (engine.md §7.4, Appendix A) | No question: the host reads the product's view and passes the boolean with the failure it reports to `prepare`. |

Asked one call at a time, an answer of 64 results under a changed epoch takes 65 rounds, and twelve rows
moved onto one key take 13 (Appendix T). As lists each is one round of questions.

**Functions read.** The read-and-commit function, an act's prepare and an act's segments (engine.md §7.1)
read the store and return a gesture. They run in the host, inside the writer's transaction, before the one
`decide` that writes.

- **Their reads are `read`.** The host lends the function readers, and each is a query over the
  transaction's slice. They are what the web's kit reads today through its `Views` and the engine's
  `readMetadata`: a record by type and id, as drawn, as stored, or as confirmed with its `seq`, `rc` and
  `ru`; the visible records of a type; the records that refer to one; whether a type has room under its cap
  (INV-8); where an anchor puts a record (D-25); a spent id's `born` and `seq`; the product's device rows;
  the scope's queued commands and the unsent gestures that write a record; whether its first pull is
  complete, its checkpoint and its freshness. Every answer's head carries the replica's id, the binding, the
  actor, whether the replica is anonymous and the commit's `now`. All but the visible records of a type are
  keys and short ranges (§6.1): a function that asks for every record of a type pays for that type's rows.
- **The act so far is an argument.** A segment reads through every segment before it (engine.md §7.1). The
  host passes the gestures the product has returned so far with each query, and `read` evaluates them over
  the slice before it answers. Nothing tentative is written, so a refused act has nothing to roll back and
  IndexedDB needs no savepoint. A read through a segment that a local rule turns away answers that refusal,
  which is what the law's `stage` answers.
- **An id is a query too.** `recordId` takes the type, the scope, the act so far, the ids already given and
  draws. It answers an id free in that view, among the spent ids and among those given. The host keeps the
  ids it gave, in order. An opaque id is `mint`'s.
- **Run again, not resumed.** A read outside the slice ends the function there, by a signal of the host's
  own that passes through the product's frames and no others. The host loads, and runs the function again
  from the start with the same moment and the same ids in the same order. So a product's function MUST be a
  function of what it is lent (L-3). A SQLite host loads inside the reader and never runs a function twice.
- **Then one decision.** `commit` takes the gesture. `commitAct` takes the whole act: its request, every
  segment's gesture in order, and the ids given. The one hold, the flat local ids and the Undo plan are
  known only with the last segment (engine.md §7.1, §7.3), so one decision makes them and one batch writes
  them.

A hook or a function that throws aborts the transaction in the host, where it was called. No exception
ever unwinds through a Rust frame.

### §3.7 The requests

The lists are closed enums. A request that is one corpus client step has that step's name.

| Runs in | Requests |
|---|---|
| `decide`, from a gesture | `commit`, `commitAct`, `release`, `releaseAll`, `releaseDue`, `undo`, `requestInverse`, `releaseReversibleAct`, `dismiss`, `subscribe`, `unsubscribe`, `reconcile`, `dropDeviceRows` |
| `decide`, from the lifecycle | `engineStart`, `signIn`, `cancelSignIn`, `signOut`, `discardUnsent`, `reidentify`, `epochChange`, `cleanup` (rows a transaction took out of every view, engine.md §2.5), and the seven of the next table |
| `decide`, for the sender and the puller | `push` and `pull`: each names the next request and answers its body, ready to send |
| `decide`, steps a `next` names | a batch of push results, a hello heard, one chunk of a page, one settling slice, a frame, `releaseJoined` |
| `decide`, for the proof | `seedDevice`: a canonical device written through the batch, into an empty store only (§9) |
| `read` | the queries of §3.6; `view` (drawn, stored), `notices`, `subscriptions`, `undoOffers`, `readInverseResult`, `anonCount`, `anonymousRecords`, `hasReplicaOf`, the sign-in questions and the sign-out counts, `freshness`, `status`, `device` (the canonical device) |
| `prepare` | a push, pull or hello answered (status and body), a live frame, the socket opened or closed, a transport failure with `liveHint`, a timer that fired, and what the page saw: visible, online, leaving, restored, leader or not, another tab's `changed` |

**Seven the corpus does not have.** The browser's engine makes them today. engine.md describes most of them
in prose (its §7.5, §7.10 and §9.1), its §2.5 names little of the state they store, and the corpus has no
step for any. Each gets its name, its stored form and its vectors in the law's own pull request, first in
the build order, and none is built before that (L-5).

| What | State the browser's engine stores for it today |
|---|---|
| The session a read of the account found, and the end a store owes it | `DeviceMeta.session`, which engine.md §2.5 names |
| A sign-out's phases: the begin and its flush, the decision, the finish | `DeviceMeta.signOut`, `authGeneration` |
| Cancelling a sign-out | the same |
| An account closure, recorded and cleared | `DeviceMeta.closingAccount` |
| Device cleanup after a sign-out, and a clear the backend reported | `DeviceMeta.deviceCleanup`; `storeCleared`, which engine.md §2.5 names |
| The instant before which a replica does not push again | `ReplicaMeta.pushRetryAt` |
| The upgrade stop (engine.md §7.5) | `DeviceMeta.upgradeStops` |

A request body leaves Rust as the bytes to send, and an answer's body enters Rust as the bytes received.
The host adds the address, the headers and the credentials, and enforces the response bounds of engine.md
§9.7,
which it reads from `Replica::limits` at open instead of from a copy of the constants.

## §4 Who holds the state

| State | Held by | Lives | A second tab | A killed process | A changed account |
|---|---|---|---|---|---|
| The tables of engine.md §2.5, and the rows derived from them | The store | Durably | Reads and writes the same store. Each decision loads inside its own transaction, so it sees every commit before it. | A decision is committed whole or not at all. | The active replica and its binding are rows. Every decision loads them first and decides under them. |
| The engine instance | The host, as one opaque `Instance` value: passed into `prepare` and `decide`, adopted from their outcome at the end of the queue's turn | In memory, as the law has it | Has its own, with its own actor, as D-2 requires. | Is lost, as the law expects: the next launch mints an actor and runs `engineStart`. | The value records the binding it was made under. A decision that loads another binding starts from a fresh value with the same actor, which is the law's "ends every doubt" (engine.md §7.12). |
| The registry | Rust, inside `Replica` | While the store is open; immutable | Has its own copy of the same document. | Read again at open. | Unchanged. |
| The views React draws | The host's observation | In memory, derived | Folds the same `change` from the channel. | Rebuilt by `read`. | Rebuilt by `read`. |

**The instance's parts.** `Instance` is a struct of named parts, one owner each, so a reader of
`instance/` sees who decides what. All of it is the law's in-memory state; none of it is a copy of the
store.

| Part | Holds | Today in `engine.js` | engine.md |
|---|---|---|---|
| `actor` | this engine instance's actor | `actor` | D-2 |
| `binding` | the binding the value was made under | what `activeBinding()` answered | §7.12 |
| `presence` | visible, online, reachable, leader, leaving: what the host last reported | `visible`, `online`, `unreachable`, the leadership | §7.4, §7.8 |
| `sender` | its backoff, the limit a too-large push set, the hello's retry | `wait`, `pushLimit`, `helloRetryAt` | §7.4 |
| `puller` | its backoff, the scopes to pull, those to pull alone, those in flight, whether the last pull was a batch | `pullWait`, `pullDirty`, `repullSolo`, `pullInFlight`, `batchPulledLast` | §7.5, §7.7 |
| `gate` | a registry stop and its backoff | `registryGate.js` | §2.4 |
| `live` | the scopes the open socket follows | `live.following` | §7.5 |
| `doubts` | the doubts | `doubts` | §7.9 |
| `pull_faults` | the joined-pull fault runs | `pullFaults` | §7.7 |

What must survive a restart is a row and not a part: `pushRetryAt`, the upgrade stop and a sign-out's
phase are stored (§3.7).

**One queue.** Everything that answers an instance value runs through one queue for each engine instance,
`prepare` and `decide` alike. A turn takes the value as it stands, and the value its outcome answers is
adopted before the next turn starts: for a `decide` when its transaction completes, for a `prepare` when it
returns. So no call starts from a value another is about to replace. A failure heard while a transaction is
open is prepared after it, and neither the commit nor the backoff is lost; outside a queue one of them
overwrites the other, and a server's "not before 30 s" is forgotten a second later (Appendix T). A gesture's
decision goes ahead of the engine's own steps, as engine.md §2.5 asks of a commit that waits for the writer:
that reorders turns and never overlaps them. `read` answers no instance and does not queue.

Three rules follow, and they are what makes a wrong combination impossible instead of checked:

1. **Memory is never an input.** A decision's inputs are its call and its slice. The slice is loaded in
   the decision's own transaction. The only memory that enters is the instance value, and it enters as an
   argument. So there is no cached copy of the store that could be stale, in any tab.
2. **Views are output only.** What the host keeps for React is derived from `read` answers and feeds no
   decision and no product's function.
3. **One place adopts:** the end of a queue's turn. An aborted transaction adopts nothing, and Rust
   cannot be ahead of it, because Rust was never holding anything.

A request made earlier than its transaction (a gesture on a screen drawn before a sign-out in another
tab) carries the binding it was made under and is `Refused` when it no longer stands. That is the law's
own check of a request (engine.md §7.12), not a check of engine state.

Because of C-5 a host MAY drop the module and build a fresh one at any time: after a trap, or after a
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
  replica.rs  door.rs  call.rs  outcome.rs  errors.rs  identity.rs  clock.rs  wire.rs
  store/      selection.rs  slice.rs  batch.rs  derived.rs: keys, slices and the one way to a write (§6.1)
  model/      the tables of engine.md §2.5, each with its one stored form, and the machines of its §8
  instance/   the engine instance's value, a file for each part (§4)
  decisions/  one file for each request `decide` takes (§3.7)
  recovery/   what a result does to the outbox (engine.md §7.7)
  views/      what `read` answers (engine.md §7.6, and §3.6)
  heard/      what `prepare` takes
packages/sync/crates/replica_wasm/src/
  lib.rs      the exported class and its five methods
```

`door.rs` is the calls over frames of bytes, the one codec (§7.2). `wire.rs` is the bodies a replica sends
and reads (engine.md §9.2–§9.5), and `clock.rs` the offset and the jump (engine.md §10.4).

### §5.2 What `sync_core` gives, and what moves into it

Used as it is: `json`, `jcs`, `number`, `stamp`, `clock` (`Hlc`), `id`, `seq`, `record`, `versions`,
`delta`, `join`, `row`, `digest`, `cursor`, `limits`, `order_key` and `declarations` (the registry). It
compiled for `wasm32-unknown-unknown` unchanged in the trial. The replica does not link `text::merge`:
a client's engine never joins a text (D-9).

A type moves into `sync_core` when both halves name it in a signature, in a pull request of its own that
changes no behaviour and whose proof is the server's tests. Known today:

- `RefusalCode` and `ProductCode` (`sync_server::refusal`) and `ErrorCode` (`sync_server::envelope`): the
  closed lists of engine.md §9.6. The server writes them and the replica matches on them exhaustively, so a
  new code breaks both builds.
- `OrderKey::between` and the drop rule (corpus `fracindex/*`, a client's files): they join
  `OrderKey::after` in `order_key`.

What does not move: the bodies. The server reads a push under its admission bounds and writes results;
the replica writes a push from its outbox and reads results. They are mirror images with different
owners, and the transcripts prove they agree: the client runner asserts each request by JCS and the
server runner each response. The receipt and restore values of K-3 are decided by the same rule at the
pull request that first needs them: they move only if the two definitions would be the same type.

### §5.3 `unsafe`

The workspace forbids `unsafe_code`, and a binding generator's output contains it. Three parts keep the
lint whole.

1. **The door is safe Rust.** `sync_replica::door::Door` is the whole boundary as an ordinary type: bytes
   in, bytes out. Everything that could be wrong about the boundary is in it and is tested natively, by
   the whole corpus.
2. **A binding crate only delegates.** It is the exported class and five methods that call the door, and
   it keeps the workspace's lints, `forbid(unsafe_code)` among them.
3. **That is checked twice.** A crate that exports through `wasm-bindgen` 0.2.130 and one that exports
   through UniFFI 0.29.5 each compile under `forbid(unsafe_code)`, and in each a handwritten `unsafe`
   block fails to compile (Appendix T). The compiler reports this lint for code written in the crate and
   not for code another crate's macro expands. That is how the compiler reports lints, not a promise, so
   `check-dependencies.sh` also fails on the word `unsafe` in any source file of the workspace and on a
   binding crate that grows past its few lines or depends on anything but the replica and its generator.

What is generated is pinned: each generator at an exact version, and the same version of its CLI. The
generated `unsafe` is the generator's, reviewed when the pin moves.

### §5.4 Swift and Kotlin, later

The boundary holds for a phone without change, which is why it has this shape:

- **No callbacks.** UniFFI's callback interfaces, and the threads they come back on, are not needed
  (C-4).
- **No `&mut self`.** A UniFFI object must be `Send + Sync`. `Replica` is, with no lock, because it is
  immutable (C-5).
- **Bytes.** The door's frames are `[Data]` and `List<ByteArray>`. Whether a phone gets generated records
  instead is decided when that host is built, by a measurement like Appendix T's; the door stays.
- **The loop is the same.** §3.5 inside one SQLite transaction, where a load is synchronous and nothing
  is run twice. The iPhone's store already runs load, plan, batch (`apps/ios/Sync/Sources/SyncStore`),
  over planners that are pure and take the instance as a value; this design is that shape taken one step
  further, with the planners in Rust.

Where engine.md gives engines different behaviour (L-3), a phone's variant is a request or an argument,
chosen by the host, never a `cfg`.

## §6 What the host keeps

| Port | What the replica needs of it | The web's |
|---|---|---|
| **Store** | Load a selection; apply a put or a delete; one writer's transaction; read transactions. | `store.js` over IndexedDB (§6.1). |
| **Transport** | Send bytes to `hello`, `push` or `pull` and hand back the status and the body, within the response bounds. | `transport.js`, `HttpTransport`: unchanged but for its bounds, which come from `Replica::limits`. |
| **Live channel** | Open and close when `next` says; hand each frame to `prepare`. | `transport.js`, `LiveChannel`: unchanged. |
| **Leadership** | Say which engine instance is the leader. Whether a leader pushes, pulls or follows is `next`'s. | `leadership.js`: Web Locks and `BroadcastChannel`, as engine.md §7.8 names them. Unchanged. A phone has one instance and no such port. |
| **Observation** | Turn a `change` into the lists a screen draws. | `observation.js` and `react.js` (§6.2). |
| **Telemetry** | Forward events and report failures. | `telemetry.js`: its allowlists stay, and its input becomes the `events` of a batch (§8). |
| **Clocks and entropy** | The `moment` and the random bytes of §3.3. | `performance.now`, `Date.now`, `crypto.getRandomValues`. |
| **Product code** | Answer §3.6's questions, and lend a product's function its readers. | The hooks a product registers with its session (`session.js`), as today. |
| **Wake-ups** | Arm each timer a `next` names and report when it fires; report visibility, connectivity and leaving. | The timers and page-lifecycle handlers of `engine.js`, without their conditions. A phone adds its background tasks here. |
| **Credentials** | Nothing: a request's credentials are the transport's. | The browser's session (engine.md §9.1). A phone's keychain. |

### §6.1 The store, its keys and its derived rows

**The port.** One IndexedDB database for each product, named as engine.md §7.8 names it. Its object stores
are the tables `Replica::tables` lists and its version is `Replica::layout`, so a host copies neither. A key
is an array Rust composed, and a value is the body's bytes. A selection is a list of keys, or a range of
keys with a limit and a direction. A write puts or deletes one key. There is no index, and the store knows
nothing of what a key means: it does not order what it returns, compare versions, find what changed or keep
a copy between transactions. A SQLite host is the same port over one keyed table.

**Keys.** Every key of a replica's row begins with the replica's *handle*, the store's own name for it,
which a re-identify leaves alone (engine.md §2.5, §7.11). The replica's id is a field of `ReplicaMeta` and
part of no key. A handle is the id its replica was created with, and it is never given to another replica
(L-3).

**Derived rows.** A keyed store answers "this key" and "this range". A decision that needed anything
else would read its scope, and the roadmap's registry lets a tree hold 10,000 nodes and 20,000 edges: in
Chromium, loading a scope of that size and handing it to Rust takes 132–230 ms, and the keys one gesture
needs take 0.5 ms (Appendix T). So the replica keeps what it would search for as rows of its own:

| Derived row | Derived from | Answers, by key or short range |
|---|---|---|
| A tally: the alive records of a type in a scope | confirmed rows; queued entries | a cap (INV-8), a count |
| An order row: a record under its order field's value | confirmed rows; queued entries that write the field | the neighbours of an anchor (D-25) |
| A referrer: a record under each record it refers to | confirmed rows; queued entries | who refers to a record |
| A touch: an entry under each record its deltas, predictions or guards name | outbox entries | a record's overlay; the entries a result's receipt reaches |
| A queue row: an entry under its state and commit order, a held one under its deadline | outbox entries | the sender's next entries, the holds due, the `sent` entries of a re-identify |
| A gesture row: a gesture id, for the whole device | outbox entries and notices | whether a gesture id is taken (engine.md §7.1) |
| A preimage row: an act under each record its preimages name | the journal | the preimages a receipt moves (engine.md §7.3) |
| The row set: which stored rows are a scope's confirmed rows | the cursor's record | a staging swap that does not grow with its rows |

With touches and preimage rows a batch's hold follows what its results name and never what the outbox or
the journal holds besides, and with the row set a swap switches a scope's rows and everything derived
from them by one write: both are engine.md §2.5's writer rule.

**They cannot drift.** Three things make a derived row wrong only if its source is:

```rust
pub trait Stored {
    fn key(&self) -> Key;
    fn body(&self) -> Body;
    fn derived(&self) -> Derived;
}

impl Batch {
    pub fn replace(&mut self, loaded: Loaded<'_>, after: Option<&dyn Stored>) { /* … */ }
}
```

1. **What an entity implies is a function of the entity alone.** `derived` answers its rows and what it
   adds to each tally, from its own fields and nothing else.
2. **One method writes.** `Batch::replace` takes a row as the slice loaded it and the entity that stands
   in its place, or none. It writes the body, deletes the derived rows the old one implied and the new
   one does not, puts the others, and moves each tally by the difference. `StoreWrite` has no other
   constructor, and a derived row is not `Stored`: no decision can write one, or a body without them, or
   a row it did not load.
3. **A property rebuilds.** After every corpus vector and every step of the fuzz, every derived row is
   rebuilt from the bodies and compared with what the store holds (§9.3).

The canonical device (the corpus's `DeviceJson`) is the bodies alone. The store's version rises with
this layout; §11 says what that does to a store on a device.

### §6.2 The web's observation

When a turn's outcome is adopted the host publishes the batch's `change`: to its own observers, and to the
other tabs as engine.md §7.8's `changed`. Each observation of a scope asks `read` for the record ids the
change names and replaces those records in its lists, so an unchanged record keeps its object and React
keeps its node. `read` answers each record with the place it takes in the scope's order, as a text that
orders by plain comparison, so the lists insert and remove without knowing the order's rule. A first read of
a large scope is read in key ranges, one bounded call each.

Overlay folding, visibility and counts (engine.md §7.6) move from `observation.js` into `views/`. What stays
in the host is the lists and their identity.

### §6.3 The kit's values

Today 58 files of `web/src` outside `platform/sync` import 15 modules of the reference, 12.8 KB
compressed: the domain kit and the products' own code, for `jcs`, the registry's declarations, `rows`,
`derive`, `values`, `stamp`, `fracindex`, `diff3` and a few more. Production code MUST NOT import the
oracle, or the web keeps a second engine's parts that nothing but itself checks.

**The kit owns its values.** What product code computes on a record without the store (a canonical
comparison, a record's key, a rounded value, a seeded id, a text's three-way merge) is a JS module of
the kit, `web/src/platform/domain-kit/values/`, with no import from the reference. It claims the corpus
files of its functions (`jcs/values`, `stamp/*`, `derive/*`, `identity/seeded`, `fracindex/*`,
`text/diff3`), the same files `sync_core` and the reference claim. What product code asked the reference
about the store goes to `read` instead: a minted id, a placement, a cap, an entry's effects, the limits
(§3.6). A call into the module for each small value is the boundary of X-4, and it is not used.

`check-sync-browser.mjs` enforces it: the shipped bundle holds no file of
`packages/api-contract/sync/reference`. The iPhone's kit names `SyncCore` in the same way, and the same
rule answers it when that host is built: the kit keeps the value code it calls, and the engine's goes.

## §7 Types and how they cross

### §7.1 Types

Inside Rust a decision works on the domain's types and never on JSON passing through. A body is decoded once
into its entity (`OutboxEntry`, `ReplicaMeta`, `ConfirmedRow`, …, one for each table of engine.md §2.5, with
private fields and one stored form) and encoded once on the way out. The only `Json` a decision touches is a
field's value, which is JSON by law. Ids, keys, stamps and digests are `sync_core`'s newtypes, and matches
are exhaustive, as sync-server.md S-6 has it for the server.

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

The trial passed the same inputs and answers three ways (Appendix T). In Chromium a joined record costs
3.9–4.0 µs as UTF-8 bytes of JSON, 3.9–4.1 µs as JSON text and 7.7–7.9 µs as host values read and built
member by member, which also need 20 imports where the others need the generator's own three. Bytes are
chosen over text for C-6: they are what the store holds and what a response body is, on every platform,
with no change of encoding at the door.

Against the reference on objects in memory, a join through the door is about seven times slower and a
row's hash about twice as fast. Neither decides anything: a decision crosses the door once a round and
touches a handful of records, inside a transaction whose smallest durable commit took 0.3 ms in the same
browser. What the figure does rule out is a boundary drawn around small functions called once a record
(X-4).

## §8 Failure

No panic takes a page down, and nothing a person wrote leaves through a failure.

| What happens | What the replica does | What the host does | Reported as |
|---|---|---|---|
| A call is refused (engine.md §7.1's refusals, a binding that no longer stands, a malformed request) | Answers `Refused` with a code. Writes nothing. | Aborts the transaction and gives the product the code, as today's `CommitError`. | One structured line: operation, product, door, the code, duration. Not an issue. |
| A notice, a cursor or a receipt does not decode | What engine.md §7.6, §7.5 and §7.4 say. | Nothing of its own. | As the law says. |
| A confirmed row, a staged row or a spent id does not decode, or a row derived from them | The server holds them: the decision resets that scope (engine.md §7.5), and `next` pulls it again. | Applies the batch like any other. | `sync-storage`, once, with the table's name and nothing of the row. |
| An outbox entry, a meta row or a journal row does not decode, or a row derived from them | Nothing else holds them: answers `Corrupt` with the table's name. Writes nothing. | Aborts the transaction, stops that store's engine and shows the status. It never drops the store by itself. | The same. |
| The module traps (a panic compiles to an abort, which a host sees as `RuntimeError: unreachable`) | Nothing: it is gone. | The one wrapper that calls the module catches it, aborts the open transaction, discards the module and builds a fresh one (about 1 ms). The turn fails as a transaction that did not commit: a gesture answers an error, the sender and the puller back off as for a hook that failed (engine.md §7.4). | `sync-replica`, a new operation, with the request's kind and the trap's stack, which holds function indices and no value. |
| A `Lacks` names nothing new | — | The same as a trap, without discarding the module. | `sync-replica`, with the request's kind. |
| A decision passes `ROUNDS_ALARM` | — | Goes on. | `sync-replica`, once, with the kind and the count. |
| A product's hook or function throws | — | Aborts the transaction, as engine.md §7.4 says for a hook that throws. | `sync-hook`, as today. |
| The transaction does not commit (quota, a closed database) | — | Nothing was adopted. The host's handling of storage failures is unchanged. | `sync-storage`, as today. |

Three structural points:

- **A trapped module is never called again.** In the trial the same instance answered the next call
  after a trap, as if nothing had happened, with whatever its memory then held. So the instance lives in
  a private field of the wrapper, which replaces it before it rethrows. No other code can reach a
  module.
- **A trap loses nothing.** By C-5 there is nothing in the module to lose. The host's instance value is
  the host's, and the transaction did not commit.
- **Content cannot reach a report.** Rust has no logger: the module's imports are three functions of the
  generator's own, and a build check holds the list to exactly those. `Event` has no field that could
  hold a person's text: its fields are enums, counts and durations. No error is formatted: the door
  maps each to its code by a match, and the shipped module holds no `Debug` text of the workspace's
  types, which a build check reads off its unstripped twin. The shipped module is stripped of its
  function names; the twin is kept as an artifact of the same build, and a trap's stack is read against
  it.

## §9 The proof

The replica implements the engine for the client role (engine.md §11) when everything below passes in
CI. §9.1 to §9.5 run through the door, on bytes, natively, so the codec is proven by the same runs. They
prove the decisions and say nothing of a host's own code, which §9.6 to §9.9 prove.

### §9.1 The corpus

`sync_conformance`'s ledger keeps one standing for every corpus file (sync-server.md §12.1). For a file
of client steps it keeps one for every vector, because a vector runs steps that different pull requests
build. The corpus has 93 files:

| Role | Files | Standing |
|---|---|---|
| all (30) | `constants.json`, `stamp/{order,codec}`, `hlc/{tick,observe}`, `jcs/values`, `join/{lww,ranked,fww,life,born,record}`, `derive/{slug,bounded}`, `identity/seeded`, `digest/{row,scope}`, `registry/{refusals,ids,references}`, `text/{tokens,script,diff3}` | Claimed once, by `sync_core`, which both halves link. Nothing new to claim. |
| | `protocol/{hello,push,pull,live,join,skew,whole}.jsonl` | The server runner's today. The replica adds the client runner (§9.2). |
| client (34) | `hlc/{offset,jump}`, `fracindex/{between,drop}`, `machine/{intent,replica}`, `view/{drawn,stored,declared}`, `commit/{acts,deltas,grouping,guards,ids,retire,supersede,throws}`, `hold/{release,undo}`, `undo/{journal,restore}`, `refusal/{base-unknown,fold,pull-faults,restamp,transport}`, `write/{map,references,scoped-predictions}`, `refs/traversal`, `lineage/{signin,signout,start}`, `pull/pages` | Claimed, every vector: `fracindex/*` by `sync_core`'s `order_key`, where the type lives; the rest by `sync_replica`. 24 of these files hold the 586 vectors of client steps, run by the client-step runner. |
| server (29) | `admit/*` (18), `identity/table`, `text/merge`, `envelope/{credentials,bodies,versions}`, `push/{serve,response-bound}`, `pull/{serve,hello}`, `live/death`, `machine/scope` | The server's. Not the replica's. |

Each product's corpus runs with that product's registry and no product code. Roadmap's and journal's
`client.json` are claimed. The products' `admit.json`, and journal's `hello.json` and `revisions.json`,
are the server's.

A vector is `pending` from the pull request that adds the ledger's client column until the one that
claims it (§12). `pending` is printed with its count in every run and is not a pass: the gate of the
whole replica is a ledger with none.

### §9.2 The transcripts

A client runner for all seven transcripts, as the corpus README defines it: it builds each device,
performs the client actions, asserts that the replica sends exactly each `request`, feeds each `response`
and frame, and asserts the `end` line's devices and `ended` logs. A second run plays each transcript with
the Rust server in memory (`sync_memory`) answering the Rust replica, so one process holds both halves
and both sides of every line are asserted.

### §9.3 Properties

engine.md §11.2's properties that are a client's, and the boundary's own:

- a decision is deterministic: the same call and slice answer the same bytes;
- a decision evaluated over a larger slice than it needs answers the same batch;
- every body round-trips through its entity to the same bytes;
- a batch applied to a store and read back is the device the corpus expects;
- every derived row equals its rebuild from the bodies, after every vector and every step (§6.1);
- a decision's rounds do not grow with its width: a commit of 1, 30 and 300 like changes takes the same
  number of rounds, and so does an answer of 1, 64 and 500 like results;
- a product's function run again is given the same ids, and its act decides the same batch.

### §9.4 The JS reference as the oracle

The reference stays what it is: the oracle, and the generator of the corpus. Once every client runs the
replica it is the only independent client, and a replica checked only against itself is the position the
web is in today.

A differential, beside the server's (sync-server.md §12.2). A seeded generator makes client steps. The
Rust server in memory answers the pushes and pulls. The JS reference's client, in a Node process spoken to
in JSON lines, and the Rust replica, through the door, are given the same steps, the same ids and draws
and the same answers' bytes. After every step their return values, their canonical devices, their `ended`
logs and their events are compared by JCS. A difference is reported as its seed and its step.

### §9.5 Replay fuzz

engine.md §11.3's simulator, in Rust: several replicas, each an in-memory host over the door, against the
Rust server in memory, with its fault list and the coverage rule of the corpus README (Replay
coverage): a floor for each listed event, at the sizes its own survey shows. A process death drops a
host's instance value and whatever was not committed; a death between two chunks, two settling slices or
two result batches falls out of `next`, where each is its own `decide`. Two instances over one store are
two tabs. Any panic is a failure.

### §9.6 The web's loop

Everything above runs on the Rust host in memory, so a wrong loop, queue or adoption in the web's
JavaScript would pass it all. The web's host has a proof of its own: on the built module, over IndexedDB
on disk, in Chromium and WebKit.

- One decision of many rounds, with loads, with none and with a question, commits once, and its outcome
  is adopted once.
- A failure heard while a transaction is open: the commit and the backoff both stand (§4's queue).
- A product's function that reads outside the slice runs again and is given the same ids.
- A refused act leaves no row.
- Two real tabs on one store: each decision sees every commit before it, each tab has its own instance
  and actor, and a `changed` reaches the other's observation.
- One tab killed in the middle of a transaction, between two rounds and again after its writes were
  placed: the other tab finds the store as it was, and goes on.
- A trap in the middle of a transaction: aborted, the module replaced, the next call answered.
- The store port alone: a range with a limit in both directions, absent keys, a put and a delete.

### §9.7 The web's suite as acceptance

`web/test/platform/sync` is 19 files and about 220 tests, and it is the acceptance test for §11: it MUST
pass against the Rust-backed engine with its assertions unchanged. Today it cannot be that. It reads the
engine's memory in about 450 places, writes it in about 90, replaces a method of the engine in about 90
and edits a value in place in about 30. So it moves in two steps:

1. Before the swap, against today's engine, the suite stops touching the engine's memory:
   - it **reads** state through one helper that answers the canonical device;
   - it **seeds** state through one helper that takes a canonical device, before the engine starts;
   - it **injects faults at named seams**, which are the host's ports, each a fake given to the engine's
     constructor: the transport (a status, a body, a failure, no answer), the store (a transaction that
     aborts, a death before a commit), the timers and the clocks, entropy, a product's hooks, the live
     channel, leadership and the page's lifecycle. No test replaces a method.

   Today's engine answers the two helpers from its memory. The suite stays green, and from then on it
   tests behaviour and not a mechanism.
2. In the swap, the helpers' bodies change to `device` and `seedDevice`. No assertion changes.

A test of a mechanism that goes away (the control records cached by revision, the write found by
comparing, the shared row generations) is deleted with it, and the swap's pull request names each deleted
test beside the test of §9.6 that replaces it.

After the swap `corpus.test.js` runs the client corpus through the built module in Node, and
`fuzz/runtime.test.js` keeps a reference device beside the engine and compares the two after every step.

### §9.8 Privacy

A canary run: the replay fuzz with a marker string in every field value, every note and every id a
person could type. No event, no refusal, no `Corrupt` and no frame 0 of an outcome outside its `answer`
may contain the marker. It is a test of C-8 and runs with the fuzz.

### §9.9 The built module

Checked on the built `.wasm` in CI: its imports are exactly the allowed three; its compressed size is
within §10; its unstripped twin holds no `Debug` text of the workspace's types and no text merge; a
deliberate trap is caught, the module replaced and the next call answered; the client corpus passes
through it in Node, seeded by `seedDevice` and read by `device`.

## §10 Budgets

Measured on the trial module, which holds `sync_core` (the registry's loader, JSON, JCS, records, joins,
rows, digests). It holds none of the replica's decisions, so the size of the real module is an estimate
until the web's module is built (§12, step 9).

| What | Today's JS engine | The trial | Budget for the replica | Gate |
|---|---|---|---|---|
| Compressed size (brotli 11), stripped | 65.7 KB for the whole engine bundle | 117.7 KB for the core as the module ships it, and 2.6 KB of glue | **400 KB**. Estimated 300–420 KB (below). | The built module's size, in CI. Passing 400 KB stops the work for the owner's decision (Q-1); it is not raised in passing. |
| Raw size | 236 KB minified | 332 KB | Within the offline shell's precache budget, of which it will take about a quarter | `offlineShell.js`'s own check. |
| Load: fetch from cache, compile, start, read the registries, first call | 4.3–5.1 ms to import the bundle; 5.7–5.9 ms at 4× CPU throttle | 5.0–7.7 ms; 16.3–17.5 ms at 4× | **40 ms at 4×**, and never before first paint: the module is fetched beside the store's opening | The Chromium script of Appendix T, in CI, on the built module. |
| A gesture in the largest scope, from the call to `oncomplete`: a create among 10,000 nodes and 10,766 edges | 29 ms for the reference's commit alone, in memory; 124 ms at 4×; 60 ms in WebKit | 0.5 ms for six keys read and one written durably; 2.8 ms at 4× | **8 ms** median and **30 ms at 4×**; until the swap, never more than the JS engine's in the same run | A browser script on the built module with the product's own function, in Chromium and WebKit, in CI. |
| A decision for one gesture (a commit of up to ten changes), Rust's time over all its rounds | Not measured apart from its transaction | 4–5 µs for each record that crosses | **200 µs** median | `sync_conformance`'s latencies, natively, and the Node script on the module. |
| A pulled row: decode, hash, store | 5.5–6.6 µs a row to hash | 2.8–3.5 µs a row | **5 µs** a row; a chunk holds the writer within the writer rule (engine.md §2.5) | The same, and `benchmark-pull-chunks.mjs` on the swap. |
| A view's record, from the store to an object | 3.5 µs: 62 ms to load the largest scope's 20,766 rows as objects and 11 ms to fold them | 7 µs: 97 ms to load them as bytes, 30 ms for Rust to parse them, 25 ms for `JSON.parse` | **10 µs** a record; a first read in slices of 16 ms or less | The same, and `benchmark-board.mjs` on the swap. |
| The module's memory | — | Not measured | Pinned with the web's module, with `MODULE_MEMORY_MAX` (§4) | A first pull of the largest fixture. |

- **The size estimate.** As the trial built it the core is 140.3 KB compressed. The module ships no
  `Debug` text (C-8) and no text merge (D-9), which the trial measured at 13.1 KB and 9.8 KB: that
  leaves 117.7 KB, 332 KB raw. The replica adds its decisions. Three pairs give the ratio of a replica to
  its core: 1.5 by lines in Swift (9,023 to 6,020), 2.1 by minified bytes in the JS bundle (101 KB to
  49 KB), and 2.6 when a third of the web's own 84 KB is counted with the reference's client, for the
  scheduling and the lifecycle this design moves into Rust. That is 500–860 KB more code, a module of
  0.8–1.2 MB raw and, at the trial's ratio of 0.35, 300–420 KB compressed. The top of the estimate passes
  the gate, and the gate is where the work stops for a decision.
- **What it replaces.** The reference is about 42 KB of today's 65.7 KB, and 12.8 KB of that stays as
  the kit's values (§6.3). So the module replaces about 29 KB of JS, and the web's sync engine grows
  five to seven times in transfer size.
- **Levers, unused.** The registry's loader with its checks is 58.7 KB of the trial's compressed size,
  42 %, and CI already makes those checks on every registry a build ships. Leaving out the five that are
  passes of their own saves 7.1 KB. The rest are woven into the reader, so the larger part needs a
  second form of a registry, checked in CI and trusted by the module: two forms of one fact, which waits
  for the gate to ask. `opt-level = "z"` is 5 % smaller and 30–60 % slower, so `"s"` is chosen.
  `wasm-opt -Oz` makes the module 10 % smaller raw and 1 % larger compressed, so it is not run.
- **A product's function is inside the gesture's gate.** The budget of 8 ms is for a function that
  reads by key, by reference and by placement. One that asks for every record of a type reads that
  type's rows inside the transaction: 36 ms for 10,000 of gym's sets before Rust or the product has
  looked at one. The gate runs each product's own functions, so such a read shows there and is the
  product's to narrow.
- **A first read costs two to three times today's.** By its measured parts the largest scope reads in
  150–220 ms where today's takes 73 ms, in slices. The first lever, if the board's benchmark asks: a
  record that no queued entry touches is answered as the stored frame it already is, so Rust neither
  decodes nor copies it.
- **Against the JS engine on the day:** `benchmark-pull-chunks.mjs` and `benchmark-board.mjs` run on both
  engines on one machine, side by side in the swap's pull request. A figure more than a quarter worse
  than today's, other than size and the first read, is explained there or fixed first.
- **The longest call** is `prepare` on the largest answer engine.md §9.7 allows. If the puller's step or
  the sender's measures it past 16 ms at 4×, `prepare` answers a continuation (the bytes left over) for
  the host to pass back, which is still no state in Rust. The widest answer of all is an opted push
  response (`SCOPED_RESPONSE_MAX_BYTES`): the sender's step measures the module's time and memory on
  one, and `MODULE_MEMORY_MAX` is set from it.

## §11 The day the web moves

One pull request, the last of §12. No compatibility is kept.

**What changes in `web/`:**
- `src/platform/sync/replica/` (new): the module's loader, the wrapper that owns it (§8), the two frame
  functions and `replica.d.ts`.
- `store.js` becomes the store port of §6.1 and the loop of §3.5.
- `engine.js` stops importing the reference and stops deciding. Each of its methods builds a request and
  runs the loop; its timers, page lifecycle and session handling report what they hear and do what
  `next` says.
- `observation.js` keeps its lists and takes its records from `read` (§6.2).
- `transport.js` reads its bounds from `Replica::limits`. `leadership.js`, `session.js`, `react.js` and
  `telemetry.js` keep their shape.
- The build makes the module (`scripts/build-sync-replica.mjs`, in `pretest` and `prebuild`, skipped
  when its inputs did not change), serves it as an asset and precaches it in the offline shell. The web's
  CI job gains the Rust toolchain and the pinned `wasm-bindgen` CLI.
- `scripts/check-sync-browser.mjs` turns around: the bundle MUST hold no file of the reference and MUST
  hold the replica's module.

**What goes away:** the reference from the shipped bundle; the device built whole in memory for every
transaction; the write found by comparing that device with what was loaded; the control records cached
by revision; the replay after a missing scope; `registryGate.js` and the engine's scheduling fields,
whose state is the instance's; the overlay fold in `observation.js`. The reference stays in the
repository as the oracle and as the corpus's generator, imported by tests only.

**The stores on devices.** The store's version rises, and the new layout does not read the old one. At
its first open the new build deletes the old object stores and pulls again. What the server holds comes
back. Work not yet sent on that day is lost with the old store: every entry that was held, ready or sent
without an answer, and everything in a signed-out replica, which exists nowhere else. The owner has
ruled that it may be. Whoever wants to lose nothing opens the last JS build online until nothing is
unsent, and signs in on a browser that holds signed-out records.

## §12 The build order

Each step is one pull request: whole, tested, small enough to review. The law comes first, before any
code. The corpus is the test written first: from step 3 every client vector is in the ledger as
`pending`, so a step is done when its vectors are claimed and nothing is skipped in silence.

| # | Pull request | Proves | After |
|---|---|---|---|
| 1 | **The law.** engine.md: L-1 to L-5. The corpus: a name, a stored form and vectors for each of §3.7's seven; an answer under a changed epoch with many hooked results; a vector for whatever L-3 and L-4 change. The reference implements them. | The corpus, on the reference. | — |
| 2 | **Core moves.** The codes of engine.md §9.6 and `OrderKey::between` into `sync_core` (§5.2). | The server's suite, unchanged. `fracindex/*` claimed whole. | — |
| 3 | **The replica's model and its door.** The entities of engine.md §2.5 and their stored forms, the slice, the batch and the derived rows, the instance, the machines, the clock's offset and jump, the views, the door's codec, `seedDevice` and `device`, the in-memory host and the client-step runner, the ledger's client column. | `machine/{intent,replica}`, `hlc/{offset,jump}`, `view/{drawn,stored}`; §9.3's properties of bodies, slices and derived rows. | 1, 2 |
| 4 | **Commit, holds and Undo.** | 200 of the 586 step vectors; `refs/traversal`. | 3 |
| 5 | **The lifecycle.** Engine start, sign-in, sign-out and its phases, the session, re-identify, the fork guard. | 241. | 4 |
| 6 | **The sender and recovery.** Numbering, results, refusal, fold, the write map, restamp, the sender's part of the instance. | 399. | 4 |
| 7 | **The puller and the live channel.** Pages, chunks, settling, reset, epoch change, frames, subscriptions, doubts, the puller's part of the instance. | All 586; `refusal/pull-faults`. | 4, 5, 6 |
| 8 | **The whole replica.** The transcripts' client runner, the products' client files, the differential (§9.4), the replay fuzz (§9.5), the canary (§9.8), the latencies. | All seven transcripts, `roadmap` and `journal` `client.json`, a ledger with nothing pending. The replica implements the engine for its role. | 7 |
| 9 | **The web's module.** `sync_replica_wasm`, its build, §9.9's checks and the store port with §9.6's proof. | The real size, load, memory and gesture against §10. Q-1 is asked here, with the figure. | 3; its gates need 8 |
| 10 | **The web's suite off the engine's memory** (§9.7, step 1). In `web/` only, against today's engine. | The suite is green, reads and writes no engine memory and replaces no method. | — |
| 11 | **The kit off the reference** (§6.3). In `web/` only, against today's engine. | No file outside `platform/sync` imports the reference; the kit's values claim their corpus files. | — |
| 12 | **The web on the replica** (§11). | The suite of step 10 with no assertion changed; the benchmarks side by side. | 8, 9, 10, 11 |

Steps 4 to 7 may be written side by side: each owns its files under `decisions/`, `recovery/`, `heard/`
or `instance/`. They are claimed in this order because a vector is claimed when every client step it
runs exists, and the vectors of one area run the steps of others. Counted by the steps each vector
runs, the sender's files alone pass 35 of their 172 vectors, commit's 191 of 300, the puller's 41 of 76
and the lifecycle's 29 of 35. Step 9 runs beside them once step 3 has the door. Steps 2, 10 and 11 are
free of the rest, but each touches code another branch owns (the server's crate, `web/`), so each lands
when that branch is quiet.

An older plan in the Rust tree puts some fifteen test-first steps before the replica is built. This list
proves the same with what already exists: the corpus is the suite written first (steps 3 to 8), the
transcripts and the differential are the wire and interoperation tests, the replay fuzz is the fault
suite, the canary is the telemetry test, and the web's own suite is the host's.

## §13 Rejected shapes

- **X-1 Network and database in Rust too.** In a browser the database is IndexedDB, which answers only
  through the event loop. Rust would reach it through hundreds of imported functions, a transaction's
  life would depend on how a Rust future is resumed, and C-4's proof, a module with three imports, would
  be gone. The network is platform policy with a platform's lifecycle (cookies and keepalive, trust
  stores, proxies, background sessions) and holds no rule of engine.md. Deterministic simulation, the
  reason to want them in Rust, is already had: every decision is pure, so the fuzz runs the real
  decisions over a store in memory (§9.5).
- **X-2 The whole state in Rust memory.** Loaded at open and written behind. A second tab has a second
  memory over the same store, so every write must invalidate the other, which is a check, not a
  structure. A transaction that aborts leaves memory ahead of the store. A trap takes the state with it.
  The store's content is held twice, in memory that never shrinks. The web's engine today is half of
  this shape, a device in JS memory checked against a revision, and its suite reaches into that memory.
- **X-3 The JS reference kept as the web's engine.** It works today. But then the client's decisions are
  written in JS, Swift, Kotlin and, for the phones, Rust, and the web keeps the one engine that no
  independent implementation can check. The web is also the cheapest place to prove the replica: its
  tests run in Node in seconds, with the reference beside it on the same machine.
- **X-4 Rust for the shared rules alone** (stamps, joins, digests, the registry, with each platform's
  decisions left as they are). It draws the boundary around small functions called once a record. The
  trial measured that boundary: in the browser a join through it costs 3.9–4.0 µs against 0.55–0.60 µs
  in JS, for every record of every view. It would ship at least 118 KB to share the code that is
  duplicated least and breaks least, and leave the outbox, Undo, recovery and sign-in, where the engines
  differ, written three times.
- **X-5 Callbacks from Rust into the host,** for loads or for hooks. A load cannot be answered
  synchronously by IndexedDB, so the host would have to load whole scopes first. Host code under a Rust
  frame can call the module again, and a hook that throws unwinds through it. On a phone it means
  callback interfaces and their threads. §3.5 costs one more evaluation of a pure function.
- **X-6 One exported function for each operation,** with generated typed arguments. Forty exports, each
  with its glue, drifting apart on each platform. One door with a closed list of requests keeps a binding
  to a few lines, and the corpus already types the requests.
- **X-7 Host values across the boundary** (`serde` with a value bridge). Twice the time and seventeen
  more imports in the trial, and a serialization framework in a workspace that has none.
- **X-8 A binary format of our own** (bincode, postcard, a schema). The law already defines one
  canonical form for the wire and the corpus one for the device. A second codec would be written and
  proven for every entity in Rust and again in each host, to save the 1 µs a row that parsing costs.
- **X-9 The module in a worker.** It would take every read off the main thread and make every view
  asynchronous, to save tens of microseconds a call. Because Rust has no ambient I/O, a host can move
  the module into a worker later without the boundary changing.
- **X-10 An index in the store port** (an IndexedDB index, a SQL index). Each host would declare and keep
  the same indexes in its own schema language, a store would have to look inside a body to index it,
  which C-6 forbids, and nothing in Rust could prove that an index matches its rows. A derived row is
  written by the one method that writes its source and is rebuilt by a property (§6.1).
- **X-11 A whole scope loaded for a decision or for a product's function,** which is today's shape. It
  makes every gesture cost its scope: 132–230 ms for the largest tree in Chromium, where the keys the
  gesture needs cost 0.5 ms (Appendix T).
- **X-12 An act written one segment at a time,** each segment a decision whose writes the next one
  reads. The one hold and the Undo plan are known only after the last segment, so the earlier writes
  would be written again, and a refused segment would need a savepoint, which IndexedDB does not have.

## §14 Dirty shapes seen

Each beside its cleaner alternative. All but the last two exist today; this design removes them or names
the step that does.

| Dirty | Cleaner | Where |
|---|---|---|
| The web's store finds what to write by comparing the whole device before and after a change. | The decision names its writes: a batch. | §3.4, §11 |
| The web keeps the store's control records in memory and trusts them while a revision number matches. | Memory is never an input. | §4 |
| What the engine does next lives in a dozen fields and timers of `engine.js`, each with its own condition. | One `Instance` of named parts, and a `next` in every outcome. | §3.4, §4 |
| The web's tests read and write the engine's memory and replace its methods. | The canonical device read and seeded, and faults at the ports. | §9.7 |
| The reference is the web's production engine, and product code imports its parts. | The reference is tests only; the kit owns its values. | §6.3, §9.4 |
| Product hooks run inside the engine's transaction, under its frames. | Questions and answers. | §3.6 |
| A host copies the law's constants (the response bounds in `transport.js`, the writer's slice in `store.js`). | `Replica::limits`. | §3.7 |
| The browser's engine stores state that the law's types do not name and the corpus does not run. | The law names it, with vectors, before it is built again. | §3.7, L-5 |
| `sync_server` holds the codes both halves name, because it was built first. | They are `sync_core`'s. | §5.2 |
| engine.md states several rules once for each engine. | One rule, or one named argument. | L-3 |
| A module instance still answers after it trapped. | The wrapper owns it and replaces it. | §8 |
| A registry in two forms, one checked and one trusted, to save a tenth of the module. | One form, until the size gate asks. | §10 |

## §15 Open: the law, and the owner

### What the law must settle

This design works around none of these. Each is a change to engine.md with its corpus vectors, and
together they are the first pull request of §12.

- **L-1 No Rust client.** engine.md §0 lists the clients as JS, Swift and Kotlin, and §11 gives the
  client role to those three. The replica needs a place in both before it claims a vector.
- **L-2 Nine corpus files have no role in engine.md §11.1's table:** `derive/bounded`, the three of
  `registry/`, `push/response-bound`, `refs/traversal`, `refusal/pull-faults`, `write/references` and
  `write/scoped-predictions`. The corpus README gives each a role, and §9.1 follows the README.
- **L-3 Rules stated once for each engine.** With one replica each becomes one rule, or an argument a
  host passes. Found so far:
  - engine.md §7.1: "Browser storage may replay pure deterministic load", "Native prepare loads once",
    and no decision or segment callback is replayed. Under §3.5 and §3.6 any host that loads
    asynchronously evaluates a decision again, and runs a product's function again, over a larger slice,
    and no identity is drawn twice, because ids ride in the call. The law needs one rule in their place:
    a product's function is a function of what it is lent.
  - engine.md §7.7 step 1: each client takes the device hooks once, as `DeviceHooks` on Swift and Kotlin
    and "in the write's context" on the reference and the web. §3.6 asks them as questions on every
    host.
  - engine.md §7.4: a hook whose answer cannot be applied is reported "under its own static operation",
    but "the Swift engine's hooks cannot throw; an answer it cannot apply fails the batch as malformed".
    One replica needs one of the two. This design takes the first.
  - engine.md §7.12: `activeBinding()` is defined three ways (a string read from the store in the
    browser, a count in Swift, a seat key in Kotlin). This design takes the browser's for every host: the
    handle and the account, read from the store. That holds only if a deleted replica's handle is never
    given out again, and the law must say so: the Swift store gives a deleted replica's row to the next
    one, which is why Swift counts instead.
  - engine.md §2.5: `DeviceMeta.session` is "the browser engine's alone", and the browser keeps no
    `pendingSignIn`. These stay a host's variants (§5.4), which the law should name as such.
- **L-4 A stored row that does not decode.** The law says what an undecodable notice (§7.6), cursor
  (§7.5) and receipt (§7.4) do, and is silent on every other table. §8 proposes two rules, by who else
  holds the row. A confirmed row, a staged row and a spent id are the server's too: that scope is reset
  and pulled again. An outbox entry, a meta row and a journal row exist nowhere else: nothing is written,
  that store's engine stops and reports, and nothing is dropped.
- **L-5 Requests the corpus does not run.** The seven of §3.7, with the state the browser's engine stores
  for them, most of which engine.md §2.5 does not name. Each needs its name, its stored form and its
  vectors before the replica builds it.

### What only the owner can answer

- **Q-1 The module's size.** Asked at step 9 of §12, with the measured figure in place of §10's
  estimate. Nothing before that step depends on the answer. The alternative to accepting it is X-3: the
  web keeps the JS engine and Rust serves the phones only.
- **Q-2 Which phone follows the web.** Open, and nothing here depends on it. The iPhone's store already
  runs load, plan and batch, so its host would change least.

## Appendix T: the trial

**What was built.** A scratch crate outside the repository, depending on `sync_core` by path:
`crate-type = ["cdylib"]`, toolchain 1.99.1 with the `wasm32-unknown-unknown` target, `wasm-bindgen`
0.2.130 and its CLI at the same version, `unsafe_code = "forbid"`, release profile `opt-level = "s"`,
`lto = true`, `codegen-units = 1`, `panic = "abort"`. `sync_core` compiled for the target unchanged.

It exports one class that holds a parsed registry, as `Replica` would, and three pieces of work on the
corpus's own inputs, each taking a list and answering a list: a **join** (`join/record.json`: decode a
record and a delta, join them, encode the record), a **digest** (`digest/row.json` and
`digest/scope.json`: decode each row, hash its page form, sum the digest) and the server's text
**merge** (`text/merge.json`), which is there to be measured out. Each is offered three ways: JSON text,
UTF-8 bytes, and host values read and built through `js-sys`. One more method parses its bytes and
answers a count, and one panics on purpose.

**How it was measured.** One workload file is run by a Node script and by a page in headless Chromium
(Playwright's Chromium 145, the module fetched from a local server and compiled with
`compileStreaming`). The JS reference runs the same inputs through `joinRecord` and `scopeDigest` on
objects already parsed. Before anything is timed, every answer of every way is compared with the
reference's by JCS: 639 inputs, all equal. A figure is the median of five rounds, each long enough to
pass 40–50 ms; a load figure is the median of 20 fresh modules, or 10 at the throttle. The machine is an
M3 Pro Mac with other work running: its one-minute load average was between 3.5 and 6.5 through every
run. Each script ends in under a minute and was run twice; where two medians are given they are the two
runs. A page's timer has a resolution of 0.1 ms in Chromium and 1 ms in WebKit. One Node run of the
digest was noisy (the reference at 15.4 µs a row) and was repeated four times for the table's figures.

**Size** (bytes):

| Build | Raw | gzip 9 | brotli 11 |
|---|---|---|---|
| `opt-level = "s"`, function names kept | 555,507 | 185,789 | 154,070 |
| `"s"`, stripped | 420,185 | 172,081 | 143,098 |
| `"s"`, stripped, without the host-values way: the base of the five rows below | 409,674 | 168,736 | 140,268 |
| no `Debug` text | 361,452 | 151,606 | 127,217 |
| no text merge | 380,155 | 156,248 | 130,464 |
| neither | 331,984 | 139,984 | 117,701 |
| the registry's loader without its five separate checks | 385,320 | 159,644 | 133,164 |
| no loader at all | 201,626 | 94,896 | 81,563 |
| `"z"`, stripped | 382,168 | 159,283 | 135,716 |
| `opt-level = 3`, stripped | 568,776 | 207,328 | 164,758 |
| `"s"`, stripped, after `wasm-opt -Oz` | 377,516 | 172,649 | 144,317 |
| the generated glue, with and without the host-values way | 16,946 and 12,467 | | 3,378 and 2,627 |
| today's JS engine, one minified ES module (esbuild 0.21.5 from `web/src/platform/sync/engine.js`) | 236,175 | 76,041 | 65,655 |
| the 15 reference modules that 58 files outside `platform/sync` import, bundled alone | 37,671 | | 12,754 |

Of the JS engine's bytes 49,326 are the reference's core, 101,446 its client and 84,215 the web's own
files. Of the trial module's 366,367 bytes of code, the registry's declarations are 31 %, JSON 13 %, ids
8 %, errors 7 %, records 5 %, formatting 5 % and the text merge 5 %; its data is 49,012 bytes.

In the five rows under the base: a fault answers one fixed word where the base formats its error's
`Debug` text; the merge is not exported; a copy of `sync_core` outside the repository leaves out
`check_types`, `check_commands`, `check_codes`, `check_defaults` and the refusal in `find_opener`; and
the last exports no constructor, so nothing reaches the loader. The first four still load the four
registries and answer the 621 join and digest inputs as the reference does.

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
| Digest 1,024 rows in one call, a row (157 B) | the reference | 6.5–6.6 | 5.5–5.7 |
| | wasm, UTF-8 bytes | 3.3–3.5 | 2.8 |
| | wasm, JSON text | 3.5 | 2.9 |
| | wasm, host values | 10–13 | 4.8 |

By profile, in Node, UTF-8 bytes: a join is 3.9 µs at `opt-level = 3`, 4.7–5.5 at `"s"` and 7.3 at `"z"`;
a digested row is 2.7, 3.3–3.5 and 5.2.

**The loop.** A page in Chromium 145 and in WebKit 26 (Playwright's builds) over an IndexedDB store of
10,000 rows of 200 B. One `readwrite` transaction at `strict` durability; each round places a few `get`s
from the success callback of the round before, and the last round places the writes:

| The loop | Chromium | WebKit |
|---|---|---|
| 8 rounds of 5 keys | 1.2 ms | 2 ms |
| 200 rounds of 3 keys | 15.3 ms | 14 ms |
| 60 rounds, every other one loading nothing | 2.1 ms | 2 ms |
| 8 rounds with 150 ms of evaluation in each | commits | commits |
| 6 rounds, each a `getAll` of the 10,000 rows | 102 ms | 72 ms |
| A `setTimeout` between two rounds, the control | `TransactionInactiveError` | the same |

Every row but the control committed once, after its writes. A second connection's transaction, opened
5 ms into a loop of 40 rounds, committed after it.

**A scope read whole, and by key.** The same two browsers, IndexedDB on disk, medians of five runs (ms).
Roadmap's largest scope is 10,000 nodes and 10,766 edges of 448 B a row:

| Work | Chromium | Chromium at 4× | WebKit |
|---|---|---|---|
| Load every body and key of the scope | 97 | 166 | 85 |
| Pack them as frames | 5.5 | 19 | 2 |
| Rust parses the bodies | 30 | 116 | 25 |
| Rust decodes them as rows and hashes them | 98 | 385 | 115 |
| `JSON.parse` of every body | 25 | 102 | 19 |
| Today: load the same rows as objects | 62 | 115 | 71 |
| Today: the reference folds the drawn view, in memory | 11 | 54 | 28 |
| Today: the reference commits one create, in memory | 29 | 124 | 60 |
| Six keys read and one written, committed durably | 0.5 | 2.8 | 1 |

Gym's 10,000 sets of 488 B load in 36, 80 and 26 ms and parse in Rust in 20, 84 and 18. One small put in
a transaction of its own took 0.3 ms at `strict` durability and 0.1 at `relaxed`. Writing 10,000 rows of
160 B in one transaction took 224–243 ms as objects, as text and as bytes alike.

**Rounds.** The JS reference was run over the corpus's 586 step vectors with each confirmed row and spent
id loaded when first read, and each step evaluated again from its start after every load. Every vector
still answers what the corpus expects. Going on past a missing row and naming every one it met, no step
takes more than four rounds of rows. Ending at the first missing row, a commit takes up to nine. One
commit of 4, 8 and 30 updates to as many records takes 6, 10 and 32 rounds either way, because the
reference reads each record as it reaches it. With each call of a product's hook as a question of its
own, an answer of 1, 8 and 64 results under a changed epoch takes 2, 9 and 65 rounds, and a write map
that moves 4 and 12 rows onto one key takes 5 and 13.

**The queue.** A model of a host over the reference's `SenderWait`: a `503` that asks for 30 s is heard
one second into an open transaction. Adopted outside a queue, in either order, the sender may push one
second later. Prepared in the queue behind the transaction, it waits out the 30 s.

**The trap.** The panic reached the host as `RuntimeError: unreachable`. The same instance then answered
the next call. A fresh module with its registry answered 0.8–1.3 ms later.

**Stripping.** `strip = true` in the profile removes a section the CLI reads, and the CLI warns. Its own
`--remove-name-section` gives the same size (419,839 raw, 143,059 brotli) without the warning, and is what
the real build uses. A trap in the stripped module reports its frames as `wasm-function[761]:0x5a7eb`,
which the unstripped twin's names resolve.

**The lint.** The trial's crate compiles under `forbid(unsafe_code)`. Added to it one at a time, a
handwritten `unsafe` block, a handwritten `#[unsafe(no_mangle)]` function and `#[allow(unsafe_code)]` each
fail to compile. A crate that exports an object taking and answering `Vec<Vec<u8>>` through UniFFI 0.29.5
compiles under the same lint, and a handwritten `unsafe` block added to it does not.

**What the trial does not show.** The size, load and memory of a module with the replica's decisions in
it. What the derived rows add to a write. A phone. Safari itself: the WebKit here is Playwright's build.
A processor slower than this one's a quarter.
