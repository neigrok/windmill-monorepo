# The sync client in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`C-n`),
rejected shapes (`X-n`), points of law (`L-n`) and questions for the owner (`Q-n`) are numbered so reviews,
code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** A design. Nothing of it is built. A measured trial stands behind §3.5, §3.6, §6.1, §7 and §10
(Appendix T). It is built on the branch `rust-client`, beside the services' move to Rust, and merges after
that move.

**Scope:** The client half of the sync engine, the *replica*, as a Rust library in `packages/sync`: what
crosses between it and a host, who holds the state, what a host keeps, how it is proven, and the day the web
moves onto it.

The web is the first host. Android is the second, and its host is written in Rust: [android.md](android.md)
designs it, and Appendix R answers what it asked of this document. A phone's host is
described here only as far as the boundary must hold for it (§5.4, §6).

**Not here:** What a replica does lives in [engine.md](engine.md): the local store (§2.5), what clients
join (§3.4), the client algorithms (§7), the machines (§8), the wire (§9) and the clocks (§10). This
document restates no rule of it: it says how the Rust code is shaped to obey it, and cites the section. The
products' own rules (the domain kits) stay where they are. The server half is
[sync-server.md](sync-server.md), whose form this document follows.

## §1 Why once

Two engines implement engine.md §7 today: the JS reference (`packages/api-contract/sync/reference`,
7,264 lines, which the web also runs as its production engine) and Swift (`apps/ios/Sync`, 15,043 lines of
core and replica). A change to the law is written twice on the
clients and once on the server, and on the web the oracle and the subject are one program.

The owner ordered on 2026-12-24 that the client's decisions be written once in Rust, the web first, and
integrated later. *Decisions* are what engine.md §7 decides: the commit and its outbox, holds and Undo,
what a push result or a pulled page does to the store, recovery, the replica lifecycle and sign-in, and
what the engine does next and when. What a platform does better stays native: the database, the network,
background work, the keychain, locks between tabs, and the screens.

The day the web runs the Rust replica, the JS reference becomes what its name says: an independent
implementation to check it against (§9.4).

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
- **C-6 Stored bytes and keys are Rust's.** A host stores a body under a key Rust composed, with the search
  keys Rust composed for it, in one put. It never parses a body on its way to the store, never builds one,
  and asks the store for nothing but a key or a range of keys. A body and what finds it are one record, so
  they cannot drift apart.
- **C-7 Every call is bounded** by the size of its arguments, which the wire's limits (engine.md §9.7) and
  the writer rule (engine.md §2.5) bound in turn. A decision reads what its request and the rows it loaded
  name, never a whole scope, outbox or journal. No call waits, locks or loops on anything else.
- **C-8 Content has no side door.** Rust has no logger and no panic message. An event is a closed enum of
  names, labels and counts, and an error crosses as a code. A person's words, weights and ratings leave Rust
  only inside bodies and answers, which go to the store and the screen.
- **C-9 Cost is pinned.** Module size, load time, time per call and the time of a gesture in the largest
  scope have budgets with gates.
- **C-10 The host schedules nothing.** What runs next, what is sent and when a timer fires are decisions.
  Every outcome names them, and a host does what it is told and reports what it hears. Two things are a
  host's own: the live socket's reconnect (§6) and how many rows a page's chunk takes (§3.7).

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
 │   loads what it lacks, asks again          ◀─┼──────│   Decided: writes, instance, next│
 │   applies the writes, commits                │      │                                  │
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
| `Replica::new(registry)` | once for each product's store, at open | the registry, loaded. The law's limits are the replica's and never a call's: `Replica::with_limits` gives a replica of the same registry under bounds a test shrinks, as the corpus's `limits` does, and `Door::with_limits` the same door, for a host in Rust alone, since no frame carries a bound. `CommitLimits` holds what a commit is held to and a vector shrinks, which is `PUSH_MAX_BYTES` | the replica. The registry's refusal is its loading's, which the door's `Door::new` answers from the document's bytes (§7.2) | The registry is parsed once (0.1–1.1 ms, Appendix T) and never changes while the store is open (engine.md §2.4). |
| `mint(kind, entropy)` | anywhere | the kind of id and random bytes | a replica id, an actor, a fork guard or a gesture id | The alphabets and lengths of D-2 and D-3 stay in Rust, and the id still comes in as an argument (§3.3). A fork guard and a gesture id have D-3's forms, which were the iPhone's: `fg_` and 32 lowercase hex characters, and `g_` and 24 of `[0-9a-z]`, which is 124 bits where engine.md §7.1 asks for 122. |
| `prepare(heard, instance)` | in the instance's queue, outside every transaction | what was heard from outside the store: an answer's status and body with the request it answers, a live frame, a failure, a timer, what the page saw | the new instance value and `next` | Parsing, checking and hashing an answer MUST NOT hold the writer (engine.md §2.5, which has each engine hash a chunk's rows before the chunk's transaction). |
| `decide(call, slice)` | in the instance's queue, inside the writer's transaction | one request with its arguments, and the rows loaded for it | `Decided`, `Lacks`, `Refused`, `Forgets` or `Corrupt` | One decision is one transaction: it reads and writes the same snapshot (engine.md §2.5). |
| `read(query, slice)` | inside a read transaction, or the writer's | one query, the instance if it asks after it (`freshness`, `pulledSinceStart`, `status`), and the rows loaded for it | the records, `Lacks`, `Refused`, `Forgets` or `Corrupt` | A read has no writes and answers no instance, so it needs neither the writer nor the queue, and cannot write. One query refuses: `head`, the gate of a write (§3.6). |

Every call is synchronous and holds no lock: a `Replica` has no method that takes `&mut self`.

**The calls are the library's own types.** Each is a public method over them,
`Replica::decide(&self, call: &Call, loaded: Slice) -> Decision` and
`Replica::read(&self, query: &Query, loaded: &Slice) -> Reading`, and likewise `prepare`. `mint` reads nothing of
a replica, so it is the kind's own, `IdKind::mint(self, entropy: &[u8]) -> Result<Minted, EntropyError>`, and
answers the id as its own type. Random bytes that run out before an id is whole mint nothing. A host
written in Rust (§5.4) makes them as they are: it packs no frame, and a `Lacks` never leaves the language.
`door.rs` is the byte form of exactly these five and of nothing more (§7.2): it reads a frame into the same
`Call`, makes the same call and writes the same `Decision`. A host in another language, the web, has the door
and nothing else. C-4 holds for both: the replica calls nobody.

**`decide` owns the slice for one evaluation.** It takes the slice by value. Where it decides, the slice is spent
with the writes that were held against it (§6.1), and `Decided` carries writes and never a batch. Where it lacks,
the slice comes back beside the `Lacks`, and the host adds the round's answers to it for the next evaluation. So
no host holds a decision's writes against a slice the decision did not read, and none evaluates over a slice whose
writes are already out: neither call can be written. A `read` borrows its slice: it writes nothing, and a
product's function makes many reads over one. The door builds the slice from each call's frames and drops the one
a `Lacks` gives back, since its host keeps the bodies.

### §3.3 A call's arguments

`decide`'s call follows the corpus's client-step input (corpus README, Client steps): the same queues of
replica ids, actors, fork guards and draws, and a hook's answers as data. So the corpus is the boundary's
written specification:

| Argument | What it is | Where the host gets it |
|---|---|---|
| `request` | One of the closed list of §3.7. | The product's gesture, or a step an outcome's `next` named. |
| `moment` | The clock readings `{wall, mono, boot}` (engine.md §10.4). Read once for a decision. | The platform's clocks. `mono` is the one that counts sleep where the platform has it, since a clock that stands still makes every sleep a jump (engine.md §10.4). `boot` is any value that changes with each start of the machine: on Android the system's boot count. |
| `ids`, `actors`, `forkGuards` | The replica ids, actors and fork guards a decision takes, each list in order, as the corpus's queues of those names. A request that makes no replica, re-identifies none and starts no instance is handed none of them, and a list its request does not read is a fault at that list, as an `instance` is (§7.2). `engineStart` reads all three (step 5's S): one actor and one fork guard at most, and a replica id for a new store's first replica or for each replica of a store that forked. What it lacks it names in `Lacks`, each kind once for each id, all in one round (§3.4). An id given beyond need is not taken. A guard not taken is not the store's, so the decision says which guard its host keeps a copy of (`next.keep_guard`, §6). | `mint`, from the platform's CSPRNG. |
| `gestureIds` | The gesture ids the host minted for a request that names a gesture: for a `commit` one, or none. A decision that is to write and was handed none names the kind in `Lacks` (§3.4). One the gesture did not take, because its product gave its own, is spent. | `mint`. |
| `draws` | Random bytes, for a `commit` that mints a record's id (engine.md §7.1 step 5). A commit is handed them as it is handed `gestureIds`: a frame that may be empty, and that no other call takes. A byte below the last whole run of the alphabet among the 256 chooses a symbol, `alphabet[byte % symbols]`, and any other byte chooses none, so no symbol is likelier than another, and a corpus draw, an index below the alphabet's length, is the same byte. A decision that is to mint and has too few names in `Lacks` (§3.4) how many it wants in all: those it was given and, for each id still to mint, what that id's recipe asks. A recipe asks a byte a symbol where every byte chooses one, and else twice what its symbols take on average and 32 more, so that a second round is improbable: for no alphabet and no length up to 200 is its chance above 5 in 100,000 million. The rule stands beside the recipe, in core. A host that gives more is not at fault, and one that gives fewer is asked again. A host fills them in pieces where its source gives only so many at once: a browser gives 65,536 in one call, and 993 minted ids of 66 bytes pass that. | The platform's CSPRNG. |
| `instance` | The engine instance's value (§4). It is one member of what the host gives beside the arguments, as `moment` is (§7.2): the request or the query takes what it reads, and one that reads none cannot be handed one. | The host's own variable, in its queue's turn. |
| `answers` | The product's answers to the questions asked so far. | The product's hooks. |
| `binding` | The active binding the request was made under (engine.md §7.12): the active replica's handle and its account. With it a decision names its keys before it has loaded a row. | What the host last published. |

**An id its host mints is taken on trust.** That it is new is the random source's promise, and no decision asks: a
gesture under a minted id that stands already would take the place of the one before it. Only a gesture id a product
gave is looked for among those the device carries (engine.md §7.1).

### §3.4 What a decision answers

```rust
pub enum Decision {
    Decided(Box<Decided>),
    Lacks(Lacks, Slice),
    Refused(Refusal),
    Forgets(UnreadScopes),
    Corrupt(BodyError),
}

pub struct Decided {
    writes: Vec<StoreWrite>,
    change: StoreChange,
    events: Vec<Event>,
    telemetry: Vec<Telemetry>,
    answer: Answer,
    instance: Instance,
    next: Next,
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
    keep_guard: Option<ForkGuard>,
}
```

- **`Decided`** is everything the decision wants done, boxed in `Decision` since it is by far the largest of the
  four. `writes` put and delete records, in order (§6.1). `change` names what moved (scopes with their record
  ids, device rows, entries, notices) and carries no content: it is what the host tells its observers and its
  other tabs (engine.md §7.8's `changed(scope, ids)`). It speaks of the active replica alone, as every view
  does: what moves in another replica is not named. The binding is no member of it: a new active replica is said
  one way, by the event of that name. `events` are the engine's own, of a closed list, which the law names and
  whoever observes the engine hears: `activeReplicaChanged(previous, replica)` (engine.md §7.12), the corpus's
  `events`. They hold ids and nothing a person wrote. `telemetry` is what the host forwards (§8), the corpus's
  `telemetry`. `answer` is the request's return value.
- **`Next`** is what the engine does now, and `prepare` answers one too (C-10).
  - `run` lists decisions to make at once, in order, each in a transaction of its own: a page's chunks, a
    batch of results. A step that is refused or does not commit ends its list, and `prepare` hears of it.
  - `send` is a request to make (its endpoint, and its body if it has one), the live socket to open or
    close, or what this tab tells the others (engine.md §7.8).
  - `wake` gives each timer of a closed list the monotonic instant it fires at, or disarms it: the sender,
    the puller, the hello, the holds, the reconcile, the live fallback (which also pulls a doubted scope
    again), the cleanup, a sign-out's flush, and the leaving of a hidden tab, which leaves after
    `LEAVE_DEBOUNCE_MS` if no other tab is visible. A timer MAY be reported late by any time: a process the
    system froze fires every timer late and several at once. So whatever hears one compares its deadline with
    `moment` again and arms it anew if it has not come, a deadline on the monotonic clock as one on the wall
    clock (`releaseAt`, `pushRetryAt`). After a host says it is in front again, `next` names every timer of the
    list anew (§3.7), so a host needs no word for "look at them all".
  - `keep_guard` is the fork guard a start made the store's own. Its host writes its copy of that guard once the
    writes are in, and of no other guard it minted (§6).
- **`Lacks`** names what the evaluation could not go on without. The slice it read comes back beside it (§3.2).
  Once every row is in, it names the ids its host mints for it (`ids`), each kind once for each id it lacks, so
  one more round brings them all: a restored store of two replicas lacks an actor, two replica ids and a fork
  guard, and names four. A commit asks for its gesture id last,
  where engine.md §7.1 mints it, so a gesture that is refused takes none; a host that gave one with the call
  never sees that round. A commit that mints a record's id and was handed too few random bytes names how many
  it wants in all (`draws`, §3.3), before it reads anything an id decides.
- **`Refused`** is what the law throws and a host must hear, with its code: a store that is not writable, a
  request made under a binding that no longer stands, a malformed gesture (§8). Nothing is written. The law's
  own `Refused` of a commit is a result and no failure (engine.md §7.1), so it is a decided answer, `{"refused":
  code}`: `scope-dead`, `cap` and `too-large`. A `cap` comes with its `detail`, `{"type", "cap"}`: the type that
  would grow past its cap and that cap, which are the registry's words, so nothing of a person leaves with
  them. It writes nothing and takes no gesture id. A gesture too large writes its
  notice and nothing else (engine.md §7.1 step 8). A typed leaf of a value a gesture writes or
  predicts, or of its command's arguments (engine.md §7.1 step 4), is held to its rule where the gesture is
  read. **A gesture may call a command**: `cmd`, with `predict` beside it for what the command is expected to
  leave in the gesture's own scope. The entry keeps the prediction, which is drawn and never sent, and an answer
  settles it with the sender's step. **A command with `scopedEffects` predicts scope by scope** (`scopedPredict`, as
  built, step 6's B): each group names one scope once and its changes, the gesture's own scope among them or not, and
  a prediction of its shape alone, or beside `predict`, or for a command without such effects, is a fault at
  `args.opts.scopedPredict`. Each group is planned over what its own scope draws. The gesture is refused `scope-dead`
  if any scope it names is dead, and `too-large` where the predictions together, as the entry keeps them, are past
  `EFFECT_MAX_BYTES`: the reference throws a gesture away then, so nothing is written and no notice is.
- **`Forgets`** names the scopes of which a loaded body does not decode that the server gives again, and the tables
  they were met in (step 7's C). A `read` answers it too. The host asks `forget` with it and makes its call again
  (§3.7). It is no error: nothing is lost and nothing stops.
- **`Corrupt`** carries the `BodyError` of a stored body that does not decode and that nothing else holds (§8):
  its table and why, and nothing of the body. A `read` over such a store answers the same type, as every step of
  the corpus does. An evaluation that met such a body and also lacks rows answers `Corrupt`: no further round
  mends it.

**What stands of it** (step 4's first piece and its holds, and step 5's S). `Decided` holds `writes`, `change`,
`answer`, `instance`, `events` and `next`, `Next` holds `send`, `keep_guard` and, since step 6's A, `again`, `ask` and
`acked` (§3.7), and `Lacks` holds `rows`,
`ids`, `draws` and, since step 5's Q, the one `question` a decision asks at a time. `change` stands since step
4's holds. `events` has its one event since S, whose start is the first decision to emit one; a sign-in and a
sign-out that make another replica the active one emit it too. `telemetry` stands since step 5's E. A step that goes
on is asked again by the same call (`again`), so `run` has no use yet, and the one timer of the sender is `ask`; the
others of `wake` come with the puller. Its words are a closed list, `Telemetry`, each with bounded
labels and counts and nothing else: `sync-inverse` (`outcome`: `settled`, `applied` and `skipped`), said once by
the step that ended the last entry of an inverse request, and `sync-store-cleared`, `sync-push-malformed` (the server could not read a push, or a receipt of its answer does not hold
together) and `sync-orphan-origin-gone`, which have no member at all.
No word holds an id, an account, a scope or a text, and none can, since the list has no place for one. A host
sends them once the transaction is in. A request that answers nothing has no `answer`. One that took no instance
answers none, and one that only read the instance it took, as a `commit` does, answers none either, so a host
adopts an instance only from a decision it handed one. The one exception is `engineStart`, which is handed none
and answers the first (§4). A decision's answer is a closed list of its own, `subscribe`'s `gone`, what a
`commit` answers, what a start answers and whether a release or an `undo` did what it was asked, apart from what
a reading answers: a request returns a word about what it did, and a query the records themselves.

**The change** (as built, step 4's holds). Its form is canonical JSON of five lists, each in a fixed order and
each empty where it names nothing:

```text
{"scopes":[{"scope":"…","records":[{"t":"…","id":…}]}],"rows":[{"product":"…","keys":["…"]}],
 "entries":["<localId>"],"ended":[{"localId":"…","outcome":"…","event":"…","orphanOf":"…"}],"notices":["<scope>"]}
```

- `scopes` names each record whose drawing may have moved, under the scope it is drawn in: what an entry writes
  and what it predicts, in the scope it does so.
- `rows` names device rows by their product and key.
- `entries` names the entries of the queue that stand and moved or are new, by their local ids. `ended` names
  each entry that left the queue with its outcome and the corpus's word for how, and `orphanOf` where it has
  one: the runner's `ended` list is these, in order. An entry is in one of the two and never both. A decision
  that ends entries of a replica that is not the active one, or is not once it is in, names those as `ended`
  too, since whoever waits for one hears of its end wherever it lay: a sign-in that discards, a sign-out and
  `discardUnsent`. It names nothing else of such a replica, and an observer that heard `activeReplicaChanged`
  reads anew whatever it shows.
- `notices` names each scope whose notices moved.

A decision that moved nothing of these names no change, and its `decided` carries none. A `commit` names the
entries it enqueued, the records they draw, the device rows its gesture writes, and the scope of a notice it
wrote in place of a gesture too large; and of what it retired or superseded, each entry that ended, each that
the fold left changed and the records those drew. A release names its entries and no record, since a held entry is drawn
before and after. An `undo` names every entry it ended, the gesture's and each dependent's, with the records
those drew and the journaled rows it put back. A `dismiss` names the scope of each notice a read showed before
it, and of one dismissed already names nothing. A decision that moves an entry of the active replica names it,
whichever decision it is, so that nobody has to know which decisions are silent and the proof below needs no
exemption: an `engineStart` names the entries whose hold it ended and those it sends again under a new replica
id, and no record. `seedDevice` alone names none: it is the proof's, and its host reads the store anew. The
client-step runner holds every step to it: it reads what the active replica shows before and after, and a
record, a device row, an entry or a notice that moved unnamed fails the vector (§9.3).

**The holds** (as built, step 4's holds). `release` ends the hold of one entry of the active replica and answers
whether it found it held. `releaseAll`, which a host calls as its app is left, and `releaseDue`, which its timer
calls, end holds in every replica of the store, since a hold's deadline does not wait for its replica to be the
active one: `releaseDue` reads the device's clock from its host and each entry's deadline from the store, never
from the timer. `undo` takes a gesture of the active replica back while every entry of it is held, and answers
whether it did: its entries end `undone` with the entries that depend on them (engine.md §7.3), the device rows
its gesture journaled are put back where they still read as it wrote them, and an inverse request each of whose
slots has then settled is closed and the journal collected. None of the four emits an event, and the word of a
request that settled is telemetry's (`sync-inverse`, §3.4). `undoOffers` reads, for a scope, the gestures that can still
be taken back with their deadlines and the records they drew.

**What a commit ends** (as built, step 4's holds). `opts.retire` lists records as `{"t", "id"}` and
`opts.supersede` gesture ids, and what they end is the law's (engine.md §7.1 step 4). The commit plans that
ending first, as one value: the entries the gesture ends itself and the silent fold of what depends on them.
Every reading of the queue takes an ending, the ending of nothing where a decision ends none, so the views the
gesture is diffed against, the counts its caps are held to, the places its anchors drop into and the order its
entries follow are all read as the ending leaves the queue, and a reading that passes it by cannot be written.
One reading takes the ending of nothing on purpose: the record that governs the gesture's tree, since the law
judges the scope before the gesture ends anything. A supersede the law throws on is `malformed` with a reason
of its own, `supersede-bound` where the replica is not anonymous and `supersede-gesture` where the queue does
not bear a gesture it names, and it is said where the law judges it, after the scope and the clock. What ended
leaves the queue in the batch that enqueues the gesture, the inverse requests whose slots ended settle as under
an `undo`, and a commit that is refused writes none of it. `OutboxEntry::is_unsent` is the one test of a
gesture that may be replaced: the commit holds a supersede to it, and the reader of unsent writes (step 5's U)
offers a product only what passes it.

### §3.5 One decision inside one transaction

The host runs one loop, the same for every request. The sketch leaves out the promise its caller awaits
and the queue's turn it runs in:

```js
decide(call) {
  const transaction = database.transaction(replica.tables, 'readwrite', { durability: 'strict' });
  const slice = new Slice();
  let outcome = null;
  transaction.oncomplete = () => this.adopt(outcome);
  transaction.onabort = () => this.fail(transaction.error ?? outcome);

  const evaluate = () => {
    const decision = replica.decide(call, slice);

    if (decision.lacks) {
      const answers = product.answer(decision.lacks.questions);
      const drawn = entropy.supply(decision.lacks);
      call = call.with(answers, drawn);
      slice.load(transaction, decision.lacks.rows, round);
      return;
    }

    outcome = decision;
    if (!decision.decided) {
      transaction.abort();
      return;
    }

    store.apply(transaction, decision.decided.writes);
  };

  const round = () => {
    try {
      evaluate();
    } catch (failure) {
      outcome = failure;
      transaction.abort();
    }
  };

  round();
}
```

- **IndexedDB.** A transaction ends by itself once no request is pending and control returns to the
  event loop. The first `decide` runs in the task that opened the transaction, and every later round
  runs inside the success callback of the last load it asked for. `slice.load` with nothing to load
  calls `round` at once, in the same callback. Nothing in the loop awaits. In Chromium and WebKit 200 rounds
  committed once, at about 75 µs a round (Appendix T).
- **SQLite.** The same loop inside one `BEGIN IMMEDIATE`, with nothing asynchronous in it. A host in Rust hands
  `decide` the slice and takes it back with a `Lacks`: `loaded = read.with(answered)` is its whole round (§3.2).
- **A slice that lacks a row.** A slice is a list of *answered selections*: what was asked, and what was
  found. A read inside an answered selection that finds nothing is an absent row, and the decision goes
  on. A read outside every answered selection is a lack. The type that reads the slice has no method
  that answers for a key nobody loaded, so "not loaded" cannot be taken for "not there". An answer holds only
  what its selection could have found, as far as keys tell. Under keys named and under a range of keys a record
  whose key the selection does not hold, a key that does not follow the one before it in the walk's direction, a
  key a second time or a record past its limit makes it no answer, at `Answered::new` for a host in Rust and at
  the door for another (§7.2). Under a range of search keys the key that tells is the search key a record was
  met at, which an answer brings with it (§6.1): one the range does not hold, an entry that does not follow the
  one before it, by its search key and then by its record's key, or an entry past the limit makes it no answer,
  at `Answered::met`. So two answers that changed places, or a walk handed back against its direction, are no
  answer under any selection, and are not read as a row that is absent. Keys do not tell a walk of one record
  answered from the other end of its range: there a store's mistake can still read as an absent row, and what
  holds a host to it is its port's proof (§9.6).
- **Evaluated again, not resumed.** After the host loads, `decide` runs from the start over the larger
  slice. By C-3 it reaches the same point with the same ids and draws, because they are in the call. A
  product is asked each question once: its answers ride in the call too.
- **Level by level.** An evaluation does not stop at the first thing it lacks. Its first `Lacks` names
  every selection the request itself names: the head, and for each change of a commit or each result of
  an answer its record, its entry and the search keys that find the rest. Each later one names everything the
  rows loaded so far lead to, and the standing of every writing among them (§6.1): joining an entry's two
  records costs one round a decision, never one a level. So rounds follow the depth of what a decision reads
  and never its width: a commit of thirty updates takes the rounds of a commit of one, where stopping at the
  first missing row takes 32. A commit is decided in its third evaluation: the binding it was planned under
  names its keys before the replicas are in, so its first load brings the replicas with the scope's cursor,
  what the replica knows of the scope, the last entry of each state and the ranges of the queue, and its second
  the rows, whose keys the cursor names (§6.1), and the other half of each entry met. A commit in a scope that
  was never pulled, with nothing queued for its records, is decided in its second. What a commit leaves to its
  scope costs a load only where the load before named what to ask. A label and a cap cost none: the ids that
  begin as the label does and the capped type's count are asked for with the records. An id the commit mints is
  known from its draws and is found free in a load of its own once the records it names are in, which is the
  second where it names none. A record dropped below another asks for the places past that one, and where a
  member stands there, for what is queued for that member: two loads, and one where it is dropped at the end.
  So a record that is minted and dropped below one that another follows is decided in its sixth. An answer,
  whose entries the sender names by key (§4), in its second, or by its fourth where it reaches other entries.
  The memory host measures it (§9.3).
- **Bounded by progress.** Every `Lacks` MUST name a selection or a question that the call and the slice
  do not already hold. One that does not is the replica's bug: the host aborts the transaction and
  reports it. A host holds each `Lacks` against what its transaction was asked for before, so a round of its
  own that loaded nothing ends the same way, at the `Lacks` that comes again. The ids a decision lacks it names
  all at once, when every row is in, so one that names ids again was handed them and did not take them, and ends
  the same way too. For hosts in Rust `sync_replica` holds that rule once, as `Rounds`. The store and an answer are
  finite, so the loop ends. A decision that passes
  `ROUNDS_ALARM` (64) rounds is reported once, with its request's kind and its count, and goes on: a
  fixed limit would refuse the same lawful decision every time it was tried.
- **Only `oncomplete` adopts** the new instance value, `next`, the change and the events. An aborted
  transaction leaves the host exactly where it was.
- **A throw aborts, and every turn ends.** The first round runs under no request's callback, so an
  exception there would let an empty transaction commit; the loop catches it and aborts. A turn ends when its
  transaction completes or aborts, or when opening one throws, as on a connection another tab's upgrade closed.

### §3.6 Product code without callbacks

engine.md gives a product code that runs inside the engine's transaction. Under C-4 none of it is called
from Rust. It is of two kinds.

**Hooks are questions.** A hook takes values and answers values. `decide` asks it in `Lacks`, the host
calls it, and the next round carries the answer. One question carries an ordered list: every call of the
hook that nothing of Rust's separates, for the host to make in order, each over what the one before
left.

| The law's hook | The question |
|---|---|
| `onPushResult` and its `PushAnswer` (engine.md §2.5) | The results of one batch, in order, with the product's device rows of the kinds its hook reads. The answer is the rows' edits and the notices each result dismisses. A result that may move the product's rows or notices, a refusal or a command whose records the server resolved, ends the list. |
| `rewriteDeviceValue`, `renameDeviceKey`, `mergeDeviceRow` (engine.md §7.7 step 1) | For one joined record: every row of the kinds the hook reads, with the two names, for the key and the value each is to have (`renamedRows`); then, for the keys rows meet on, the kept row and the moved ones in the order of their old keys (`landedRows`). Two rounds for a joined record, whatever its rows, and one where none meet. |
| `adoptDeviceRows`, the pending device-row keys and the rows that end with a sign-out (engine.md §7.10) | One question each, answered as data. |
| `liveHint` (engine.md §7.4, Appendix A) | No question: the host reads the product's view and passes the boolean with the failure it reports to `prepare`. |

Asked one call at a time, an answer of 64 results takes 65 rounds (Appendix T). As a list it takes one.

**A question carries the device rows of named kinds.** A device row can hold a photo of several megabytes
(engine.md Appendix A: `picture:<id>`, `chatDrafts:<T>`), and a question that carried every row of a product
would carry it through each batch of results. So a hook names, where its product registers it, the kinds of
device row it reads, which are the device rows its registry declares (engine.md §2.4), and its question carries
those and no others. A reader asks for one kind too. A row is found by its kind through a search key (§6.1),
since a `keyPattern` is no range of keys. No decision but a photo's own loads such a body, and a sign-in or a
sign-out that counts pending work (engine.md §7.10).

**The three of an account change stand** (step 5's Q). They are `pendingRows`, `adoptedRows` and `endingRows`, each
asked once in a transaction and of every product that registered it at once, so an account change takes three rounds
for them at most.

- **`Hooks`** says, for each hook, which products have it and the kinds of device row it reads. `Replica::with_hooks`
  and the door's hold it to the registry: a kind its product does not declare is a fault of the open. A product that
  registers no hook is asked nothing.
- **A question** is a value, `Question`, in `Lacks` beside the rows it waited for. Its answer, `HookAnswer`, rides in
  the call from then on, and the decision is evaluated again over the slice it had. An answer names every product it
  was asked of, and rows it was asked about, or for `adoptedRows` rows of the kinds the hook reads. One that does not
  ends the change (`misanswered`), with nothing written.
- **`pendingRows`** answers the keys of the rows that hold work. Each is counted beside the entries and pinned by its
  key and the hash of its value (engine.md §7.10), so an answer covers a draft as it was when it was counted.
- **`adoptedRows`** answers the rows as they stand once two replicas' meet, whole: a row it leaves out is gone. Rows
  of a kind it does not read keep the older rule, that the account's stands under a key both hold, except over
  pending work: where that differs the sign-in ends (`device-rows-differ`) and both stay where they were. That is
  stricter than the reference for a kind a product merges and does not name, since its hook sees every row.
- **`endingRows`** answers the keys a `keep` drops.
- **Through the door** a `Lacks` names the hook, the frame its rows are in and `asked`, how many questions the call
  asked before it. The call's `hookAnswers` is a list, `[{"hook","answered"}]`, in the order they were asked, each
  naming the frame of its answers: an answer to a push asks one hook more than once. `Turn::with_products` and `Engine::with_products` call a phone's products themselves
  (`ProductHooks`).

**The three of an answer stand** (step 6's B). `pushResults`, `renamedRows` and `landedRows` are asked inside the turn of
`pushResponse` that applies the results, and what they answer is in that turn's writes: a row changes with its result
or not at all.

- **`pushResults`** gives each product the next results with the command each entry carried, its rows and what its
  undismissed notices tell. It answers, for each result, the rows it puts, those it drops and the notices it
  dismisses. A product that counts results hears each once, over what the one before left, though a process that
  dies between two turns has the answer said to it again.
- **An answer to what was not asked** ends the turn (`misanswered`) with nothing written: a result left out, a row of
  a kind the hook did not name or under a key its product declares none for, a notice nobody was told of. The
  reference writes any row a product declares, so this is stricter: a hook names each kind it writes.
- **A hook that throws, or answers so,** leaves the results of that turn untaken and everything it is about still
  sent. The host reports it as a failure of the hook, says `unanswered`, and the push goes again after a backoff.

**A host written in Rust asks itself.** Its product's hooks are its own functions: between two evaluations it
calls them in the same transaction, and they read through `read` (§5.4). The question and its answer are the
same values, so the corpus's answers serve both hosts.

**Functions read.** The read-and-commit function, an act's prepare and its segments (engine.md §7.1) read
the store and return a gesture. The condition under which a product dismisses notices reads it and answers
yes or no. They run in the host, inside the writer's transaction, before the one `decide` that writes.

- **Their reads are `read`.** Each query is a `TypedQuery`, with the type of its own answer, so a host in Rust
  reads a value by its type; the closed list the door decodes, `Query`, is one more, answered by the closed list
  of their answers. The host lends the function readers, and each is a query over the
  transaction's slice. They are what the web's kit reads today through its `Views` and the engine's
  `readMetadata`: a record by type and id, as drawn, stored or confirmed (with its `seq`, `rc` and `ru`, and the
  `rev` of each text); the visible records of a type; the records that refer to one; whether a type has room
  under its cap (INV-8);
  where an anchor puts a record (D-25); a spent id's `born` and `seq`; the product's device rows of a kind;
  the scope's queued commands and the unsent gestures that write a record; whether its first pull is complete,
  its checkpoint and its freshness. All but the visible records of a type are keys and ranges (§6.1). A record
  read by its name loads its row, by its key, and every queued entry that names it or refers to it, both halves
  of each. So no other row of its scope is loaded for it, while a record that 5,000 queued entries refer to is
  read with those 5,000, as its scope's whole view is. Such an entry may be another scope's: one of them
  damaged answers the read by name `Corrupt` where the scope's whole view answers (§6.1).
- **The readers the first room reads stand** (step 5's readers), each a query of `read` in a file of its own.
  `records` takes a scope and names, and answers each named record the scope draws: as drawn, as stored and, where
  a row confirms it, as confirmed with the row's `seq`, `rc` and `ru` and the `rev` of each text; and `pending`,
  whether an entry of the queue still draws it there: one that only guards it or refers to it changes nothing
  of it and leaves it not pending. It is one query for the three forms, and its answer is a value
  a host in Rust reads by its type, `NamedRecords`: the canonical form is the door's and the proof's. `view` takes a
  `type` in place of names, and answers what the scope's whole view holds of that type from the one range its
  rows are (§6.1). `spent` takes names and answers the spent ids among them, each as the law's form of it.
  `deviceRows` takes the product's scope and either keys or one kind, and answers each row found, its value under
  its key. `recordId` takes the scope, the type, the ids given, `taken`, and the host's draws: it mints of the
  bytes in order, as a commit does, and answers the first id that is not given, that its scope has not spent
  and under which it draws no record, a dead one included: no row holds one and no queued entry draws one. It
  asks for more bytes where they run out. `referring` takes the scope, a type, the field of
  it that names a record, `via`, and an id, and answers what a view of the type shows of the records that name
  that id there. A parent's children are found by the parent (§6.1): by the key each row carries for it, and in
  the queue by the entries that touch it. Then the entries that draw one of those records are read by its name, so
  a child is folded without the type's other records, though the queue of somebody signed out holds years of them.
  No key finds
  the holders of another reference, so the type's rows are read for it, as `view` by `type` reads them: whether
  such a reference earns a key is step 9's, on its figures (§10). `room` takes a capped type and answers how
  many records of it what is stored shows, beside the cap: the cursor's count set right by the records the
  queue draws, and no other row of the type. `lastPlace` takes a type and the field its records are in the
  order of, and answers the last member of that list in what is stored, its id and its key, which a drop at the
  bottom is dropped below (D-25): the last few confirmed places, and a longer range where none of those is still
  at the end, since the queue took them from it or they are dead records their type keeps. Where a held move of
  that last record waits, a drop below it goes by where the move draws it: the commit looks its anchor up as drawn
  first. These three fold *candidates*: the rows their own key met, with the records of the
  type that the queue draws in the scope. `room` and `lastPlace` read those off the queue's index, which names each
  record with the scope it lives in, so their rows are asked before any entry is whole. A type its scope does not hold, a
  kind or a key its product does not declare, a type whose ids are not minted or that has no cap, and a field
  that names no record or orders no list are faults of the call. A reader is held to them where it is made,
  once: a call's decoder reads the JSON and makes the reader by the constructor a host in Rust makes it by, so
  both are told the same fault of the same argument, and no host checks one again. Each names what it lacks in a view's three rounds: the replicas, then all that the
  active handle keys, then what the cursor's row set and the entries met name. Two may take more: `lastPlace` one
  for each longer range, and `recordId` one for each id it finds taken. Names by the thousand are asked
  as two are, their rows as one selection of keys, so 5,000 names cost work that grows in a line.
- **Step 7b's readers stand.** `records` takes a scope whole, one type of it or names, as `view` does, so a
  product's reading of a whole scope has each record's `seq`, `rc` and `ru` and whether an entry of the queue
  still changes it. `anchorPlace` takes a type, the field its records are in the order of, the id of the record
  that is dropped and the one it is dropped `below`, none at the top, and answers the key a commit would give it, or
  none where that record is not in its list. `pulled` takes a scope and answers its `checkpoint`, the seq and the
  epoch it is clean through, none while a pull is owed, and `firstPullComplete`: its first pull ended, or it waits for none,
  since a scope the replica does not follow is never pulled. With step 7's C it says `pulledSinceStart` too: whether
  the copy was read to the server's head since this engine began, and not forgotten since. **`freshness`** (step 7's C)
  takes a scope and `moment` and answers `{serverNow, syncLive}`, which engine.md §7.9 gives a product's client: the
  server's time while the live channel follows the scope and that time is known, and otherwise null and false.
- **The queue's two readers stand** (step 5's U). `unsentWrites` takes a scope and names, and answers the
  gestures, oldest first and each once, whose entries were never sent and write a record named: what a save made
  signed out replaces by `supersede` (engine.md §7.1 step 4), so that one write of a record waits for a
  sign-in and not one for each pause in writing. An entry counts where its own deltas write the record in the
  scope asked: what a command predicts, what a guard names and what another scope's entry writes there replace
  nothing. A gesture is replaced whole, so one of several entries is answered where any of them writes the
  record. "Never sent" is the law's condition, held or ready and under no number, which the entry answers
  itself, so the reader offers no gesture a supersede then throws on. Several names answer one list, which is
  what a supersede takes. Once an account holds the replica there are none, which the replicas alone tell, in
  one round; signed out it is a record's three rounds. `queuedCommands` takes a scope and answers each of its
  entries that carries a command, as committed: the gesture, the command, whether a supersede may take it, and
  whether the server took it, which a replica an account holds answers too. It loads every entry that writes
  the scope, as the scope's whole view does: the queue keeps no key for a command.
- **`pendingRecords`** takes a scope and answers the names of its records an entry of the queue still draws, each
  once: those `records` calls pending, by one rule. It loads the same entries and no row, so a product that asks
  what its account has not yet pays for what waits and not for all the scope holds.
- **A product's notices stand** (step 5's N). `notices` takes a product and answers what engine.md §7.6 says
  it is told: every notice of the active replica whose scope is one of the product's, whole, in the order they
  were written, but a dismissed one; and `unread`, how many notices that replica holds that do not decode,
  whatever product they were of. It reads every body the replica keeps as a notice and no scope's rows, so a
  notice outlives its scope: its product is read off its scope's name alone, which for a tree is the product of
  the type that governs trees, whether or not the store holds the tree. A notice decodes when each part is of
  its wire type and its scope is of a product the registry declares; one that does not, bytes that do not parse
  among them, hides itself alone. A product the registry does not declare is a fault of the call. It is two
  rounds: the replicas, then the active one's notices.
- **The gate is the head.** Before the function runs the host asks `head` under the binding the write was
  planned under, at the write's one moment. It answers the replica's id, the binding, the instance's actor and
  the commit's `now`, or refuses as the write itself would (engine.md §7.1 step 1, §7.12): `not-writable` in a
  store of no replica that writes, `replica-changed` under a binding that no longer stands. Whether the replica
  is anonymous is the binding's account. `binding` answers what `activeBinding()` does, which the host
  publishes, and `head` takes back what it answered: none where no replica was active, and a write planned
  under none is `replica-changed` once one is.
- **The act so far is an argument.** A segment reads through every segment before it (engine.md §7.1). The
  host passes the gestures returned so far with each query, and `read` evaluates them over the slice before it
  answers. Nothing tentative is written, so a refused act has nothing to roll back. A read through a segment
  that a local rule turns away answers that refusal, as the law's `stage` does.
  **Stands**, for every query at once: `Replica::read_through` takes the `CommitAct` with the gestures there are
  so far, stages each segment's writes over the slice and asks the query of what they leave. At the door it is the
  argument `act` beside the query's own, a `commitAct`'s arguments, and a refusal is the outcome `actRefused`.
  What an evaluation lacks says whether it is the act's or the query's (`act`), since each draws its own bytes. The
  host keeps the bytes an act's labels were made of and hands them to the commit, so the ids are the ones the
  function saw.
- **What an act costs.** Nothing staged is kept between two questions: each stages the act again, so a
  function that reads after each of its gestures pays for the square of their number, and more (§10). An act of
  five is not felt. One of 25 is, and a product that writes so many puts them in one gesture where they share a
  scope, or reads before the first. A host that kept the writes of the segments would spare it; none does yet.
- **An id is a query too.** `recordId` takes the type, the scope, the act so far, the ids already given and
  draws. It answers an id free in that view, among the spent ids and among those given. Of the five the web's
  door takes the type and the ids given alone, `recordId(type, taken)`: the scope and the act so far are bound
  in the view that is asked, and the draws are the host's. The host keeps the ids it gave, in order. The kit
  asks it where today it looks through every record of the type. An opaque id is `mint`'s.
- **What a question counts is read, too.** A product words a sign-in's or a sign-out's question from what the
  counted work writes. `countedWrites` takes the ids the question counts and answers for each entry, in the
  order the device committed them, its gesture, its scopes and its records `{scope, t, id}`;
  `anonymousRecords` answers the scopes and the records of the whole anon replica. No product reads an entry.
- **Run again, not resumed.** A read outside the slice ends the function there, by a signal of the host's
  own that passes through the product's frames and no others. The host loads, and runs the function again
  from the start with the same moment and the same ids in the same order. So a product's function MUST be a
  function of what it is lent (L-3), and reports nothing from inside: gym reports a plan it cannot read from a
  watcher of the scope, not from the reads that meet one (Appendix T has what those did). A SQLite host loads
  inside the reader and never runs a function twice.
- **Then one decision.** `commit` takes the gesture. `commitAct` takes the whole act: its request, every
  segment's gesture in order, and the ids given. The one hold, the flat local ids and the Undo plan are
  known only with the last segment (engine.md §7.1, §7.3), so one decision makes them and one batch writes
  them. **Stands** but for the Undo plan, which is step 4's J: `commitAct` takes `gestures`, `hold`, `gestureId`
  and `given`, each id given with its scope and type. A segment that writes a tree or an overlay in which an id was
  given and that the store does not know is `malformed`, `unborn`, unless the record that governs it is alive as
  the segments before it leave it. A malformed segment is named by its place, `segment`, beside the change's.

A hook or a function that throws aborts the transaction in the host, where it was called. No exception
ever unwinds through a Rust frame.

### §3.7 The requests

The lists are closed enums. A request that is one corpus client step has that step's name.

| Runs in | Requests |
|---|---|
| `decide`, from a gesture | `commit`, `commitAct`, `release`, `releaseAll`, `releaseDue`, `undo`, `requestInverse`, `releaseReversibleAct`, `dismiss`, `subscribe`, `unsubscribe`, `reconcile`, `dropDeviceRows` |
| `decide`, from the lifecycle | `engineStart`, `beginSignIn`, `askSignIn`, `signIn`, `cancelSignIn`, `signOut`, `discardUnsent`, `reidentify`, `epochChange`, `cleanup` (rows a transaction took out of every view, engine.md §2.5), and the six of the next table |
| `decide`, for the sender and the puller | `push` and `pull`: each names the next request and answers its body, ready to send; `pushResponse` and `hello`: what the server answered |
| `decide`, the turns of one answer | `pullResponse`, called again while `next.again`: a chunk of a page's rows, a slice of its settling or a sweep in each |
| `decide`, for the live socket | `frame`: one message of it |
| `decide`, after a call that was answered `Forgets` | `forget`: it lets go of the scopes the answer named |
| `decide`, for the proof | `seedDevice`: a canonical device written through the batch, into an empty store only (§9) |
| `read` | the queries of §3.6; `view` (drawn, stored), `notices`, `subscriptions`, `undoOffers`, `readInverseResult`, `anonCount`, `anonymousRecords`, `countedWrites`, the sign-in questions and the sign-out counts, `freshness`, `pulled`, `settledHolder`, `sessionAccount`, `cleanupOwed`, `standing` (where the store stands in an account change), `status`, `due`, `device` (the canonical device) |
| `prepare` | a pull without an answer, what wakes the puller, the socket opened, ended or closed, a kick of the sender, a push or a hello that has no answer with `liveHint`, a timer that fired, a step that did not commit, what another tab said (engine.md §7.8), what `due` answered, and what the page or the app saw: visible, online, leaving, restored, leader or not |

A decision names its own wakes: a commit its hold's deadline; a release, a numbering and a batch of results
the next hold and whether a push is due. What another tab wrote, a tab learns from `due`: a `read` of the first
hold, the sender's next entry and `pushRetryAt`, made when a `changed` arrives. The host hands its answer to
`prepare`, which only brings a wake forward: a stale answer wakes a tab early, and no tab takes the writer
because another one wrote. A chunk of a pulled page takes 64 rows and a slice of its settling 32 entries, by
`Limits`: engine.md §2.5 leaves the count to the implementation. A host that measured longer turns may set fewer.
`dismiss` takes one notice or several, each once (as built, step 5's N), and answers for each, in the order it
names them, whether the active replica holds it (engine.md D-17): true for one it holds, dismissed already or
not, and false for one it does not hold or that does not decode, which is no failure. It writes the notices it
newly dismisses and nothing else, in one transaction, and reads no binding: another replica's notice is one the
active replica does not hold. A notice named twice is a fault of the call. The corpus's step names one, which is
a list of one. Content that folds into a dismissed notice shows it again: the fold clears the mark (step 6's A),
and the store keeps beside the notice how many of its dependents the dismissal had met, so
`Notice::undismissed_content` answers only what came since. A notice may also be named as it was read
(`Notice::as_read`), by its id and how many dependents it held: what a push's answer folded in between the
reading and the dismissal nobody was told of, so it stays and is told alone. A person's discard is named so, and
`letGo` takes nothing else; an id alone, the corpus's form, dismisses all that the notice holds. A commit whose
gesture names notices in `letGo` dismisses them in its own transaction (engine.md §7.1), by the same
`Dismissal`.

**Sending** (as built, step 6's A). Three requests and one thing heard, and the law's loop (engine.md §7.4) is a
host's loop over them. The replica decides everything of it: what goes, in which order and under which number, what
an answer means, what is tried again and when.

- **`push`** takes the app's version and `moment`, and answers the body to post, as bytes, or none. It numbers the
  ready entries a push has room for, passes over what is held back, stops after a command, and refuses into a notice
  an entry that outgrew a push alone. Entries already sent and not answered go first, under the numbers and with the
  bytes they went with, so asking again after a lost answer sends the same intents. It answers none before the server
  said hello, while the account is signed out for its server, under a registry or an upgrade stop, while a sign-out
  holds the sender, and within the wait the server asked for, which the store keeps: there `next` says when.
- **A long queue is read by its beginning.** A numbering reads the first 128 ready entries, with every held, sent and
  acked one, and four times as many each time all of those wait behind others. 6,000 unsent entries cost it no more
  than 128 do.
- **`pushResponse`** takes the app's version, the status, the body's bytes, the clocks as the request left and as the
  answer came, `live` (engine.md §7.4's `liveHint`), `moment` and a backoff's 8 random bytes. A status and a body are
  all it is told, so what an answer is stands in one place. A 200 that takes and refuses entries is taken **in turns**:
  the first holds the answer together whole and changes nothing of the queue but the sampled clock, and each later one
  takes the next 16 results. While `next.again` is true the host makes the same call again, with the instance the last
  one answered, and a commit may go between two of them. A process that dies between two has the results so far, and
  the rest still sent, for `ackThrough` moves in the last. Everything else is one turn, a changed epoch among it.
- **An answer nobody can read is refused** by the code `unread-answer`, and nothing is written: a body that is no
  JSON object under a status whose body decides (a network's sign-in page answers 200), an epoch or a result that
  lacks what the law gives it. Its host then says `unanswered`, as for a request that failed.
- **`hello`** takes what `pushResponse` does but `moment`, with the binding it was asked under, and answers whether the
  store may go on: `null`, or why it stopped. An engine that starts asks for one before anything else. Where a person
  signed in since it was asked, what the server says of itself is taken, and that it knows nobody pauses nothing.
- **What `prepare` hears of it** is `kick`, that there may be something to send or the server may be back, and
  `unanswered`, with `live` and 8 random bytes, that the request that was out has no answer. Both read no store.
- **`next` names one thing to ask**, `helloAt` or `pushAt`, the instant of the monotonic clock from which on, and
  none while a push is out. It replaces what the host had armed. The scopes whose entries an answer acked are pulled
  next: its last turn leaves them with the puller, in the instance.
- **A server that takes no push at all** (a 400 to every one, a fault of its own release, or a 413 of a proxy whose
  limit is too small) is taken at its word, as the law says: a push is halved until one entry goes alone, and that entry
  ends refused, `invalid` or `too-large`, in a notice with what hangs on it. **The next push then waits** (engine.md
  §7.4 **The wait after a lone refusal**), longer with each such refusal in a row, until a push is taken. A queue of
  6,000 entries loses about 32 in the first hour, and 24 in each one after. Before the wait it lost as many as the
  network answered for, seven requests each: all 6,000 in 35 minutes at 50 ms a request, some 5,100 in an hour at
  100 ms. An entry that is truly malformed costs those behind it one wait of less than a second, half of one on average.
  - The wait is the server's own kind: a floor in the instance, and `pushRetryAt` in the store, written with the
    refusal. No kick cuts it short, and no sign-out's flush passes it. A 413 has it as well: the replica never sends
    an entry alone that is over the law's limit, so one that is refused alone was most likely refused by mistake.
  - **An engine started anew** waits out what is left of it. How many refusals came in a row is memory, so after that
    it waits below one second again, then below two: each start costs about nine entries before the wait is at its
    ceiling again, over some four minutes. A count in the store would be one more word of the law for that.
  - It ends at most five minutes after the server is mended, also with a live channel open.
  - Each 400 reports `sync-push-malformed`, so whoever runs the service hears of it with the first one.
  - **Today's web and iPhone engines have no such wait** and still drain at once. The web's calls the reference's
    `SenderWait` but not what this adds to it (`RequestWait` here), and takes the replica's with step 12.
- **The sender's part of the instance** is memory alone: whether the hello is awaited, the wait, how often it
  failed and how many lone entries were refused in a row, the halved limit, and the push that is out: its replica, its first number, its count and how far its answer
  is taken. A new process starts without it and loses a backoff, never an entry.
- **The journal's part of an answer waits for step 4's J**, which writes the first act: the receipt kept for a source
  entry, the rows a preimage steps over, the inverse's outcome and the journal's side of a write map. No store of
  this library holds an act before it, and a numbering stops at an inverse, so none is sent and answered without it.

**What a host does to send, exactly.** It holds the network, one timer and one lane for each store, and no rule:

1. After `engineStart` it says `kick`, and from then on obeys the last `next` that named something to ask: at that
   instant, or at once where it has passed, it asks `hello` of the server or calls `push`. It reads `binding` before it
   asks a `hello`, and hands it over with the answer: a person may sign in meanwhile.
2. It posts a push's bytes as they are, one at a time, reads the clocks before and after, and calls `pushResponse` or
   `hello` with the status and the body whatever they are. It repeats `pushResponse` while `next.again`.
3. A request that failed, that timed out, or whose answer was refused `unread-answer`, it gives up for good and says
   `unanswered`. An answer that comes after that it drops: the entries may have other numbers by then.
4. It says `kick` after a commit, a release, an undo, a sign-in and a discard, when the network is back, when the app
   comes to the front and when a credential was renewed. A kick that comes too often costs nothing, and one that never
   comes costs the delay until the next.
5. It runs all of these in the store's lane, one at a time and **in the order they were asked**, and adopts the
   instance each answers once its writes are in. The next turn of an answer is asked for only once the last one ended,
   and queues behind what came meanwhile, so a person's write waits for one turn and not for the answer. It never
   holds the lane while the network works.
6. It forwards `telemetry`, shows notices as it shows any row that `change` names, and lets the credentials go or asks
   a person to sign in as its account state says. It never reads a code of an answer itself.
7. It gives up what it was sending when the store's replica changes under it (`activeReplicaChanged`): an answer for
   a replica that left changes nothing, and the next ask is in `next`. It gives up as well every request that went with
   a credential that was replaced since, by a new sign-in of the same account too, where the binding is the same: a late
   401 for the old one would pause sync under the new, and the replica sees no credential to tell them by.

**Holding a scope open** (as built, step 3c). `subscribe` takes a tree or an overlay. Its argument is a type that
holds nothing else, `OpenScope`, made from a scope in one place, so no decision meets a product's scope or a
device's, and the door answers one as a fault of shape at `args.scope` (§7.2). No act of a person leads there,
so the law needs no refusal for it. The decision counts a holder in the instance's `open` (§4) whatever the store
holds. Then it does what engine.md §7.9 says of what the replica knows of the scope and, for a tree of a bound
replica, of its overlay: it answers `gone` and writes nothing, or forgets each `not-found`. That takes two
rounds: the replicas' metas, then the one or two `KnownScope` records by their keys. A store of no active replica
counts the holder and writes nothing. A scope known gone is counted and told to the other tabs like any other,
where today's engine leaves it out of what it tells: its holder still lets go once, and nothing follows it,
since the set leaves out every scope the replica knows the end of. The decision does not read the subscription
set: it leaves the scope with the puller, and `next` says when to pull (**Pulling**).

**Pulling** (as built, step 7's A). Two requests and two things heard, beside `reconcile` and `unsubscribe`. The
replica decides which scopes are read, from where, in which order, what a page means and when to ask again.

- **`pull`** takes the app's version and `moment`, and answers the body to post, or none. Each run that has anything to
  look for reads the subscription set first and lets go of what the replica holds outside it (engine.md §7.9). It then
  names at most 16 scopes: those wanted, and those that joined the set since the last run. A tree whose record is still
  to be sent waits until something was. A scope that a command's answer waits for goes alone, so that its fault is told
  from another's. It answers none before the hello, while the account is signed out for its server, under a stop, and
  while a pull is out.
- **`PullAnswer`** is the answer's bytes read once, off the store: the envelope, where each row stands, and whether each
  row reads. A page with a row that does not read is not taken, and the pages beside it are.
- **`pullResponse`** takes the app's version, that answer, `live`, `moment` and a backoff's 8 random bytes. It is called
  again, with the instance the last one answered, while `next.again`: first the clock, the account and the epoch, then
  64 rows or 32 settled entries a turn. A page's cursor is written with its last rows, and a boot over rows a view reads
  is staged beside them until then. So a view never shows some of each.
- **Each turn holds to what was so when the pull went**: the replica, the epoch, the scope in the set, its cursor. Where
  one moved, by a sign-in, a restored server or another tab, the rest of the page is let go of and the scope is asked
  for again from where it stands.
- **What a person wrote and has not sent** is in the queue, which no page writes. It is drawn over every row that
  comes, and a gesture between two turns is decided over the rows that are in by then.
- **A process that ends between two turns** leaves the old cursor and so a page that is asked for again. Rows already
  written are written the same again, and those staged go with the next boot. Nothing half read counts as read. If the
  cursor was in and some of the entries it covers were not yet let go of, the next pull lets them go. If the server
  was restored in between, they are sent to it again, once.
- **What a phone holds in memory** while it pulls is the body once, 8 bytes for each row, and the rows of the one turn.
  The answer is never held parsed. The server's bound for an answer is 8 MB, so the highest is some 8.3 MB for 40,000
  rows. Nothing of it is on disk before its turn: when Android ends the process, the rows not yet written are asked for
  again. Through the door the bytes are read once each turn, which the web's step has to settle.
- **`next.pull`** is the instant from which the next `pull` is due, or none. With nobody to call it the puller looks
  again five minutes after an answer, and only while a person is there.
- **One place is left for the journal** (step 4's J): `Work::end_scope`, through which a `gone`, a `not-found` or a
  board's death ends a scope. The journal drops there what it holds of the scope. An entry that settles asks nothing of
  it (engine.md §2.5), nor does a scope that only left the subscription set.

**What a host does to pull, exactly,** beside what it does to send and in the same lane:

1. It obeys the last `next` that came: at the instant `next.pull` names, or at once where it has passed, it calls
   `pull`. None means none is due. A timer it had armed for an earlier one it lets go of.
2. It posts the bytes `pull` answered as they are, one pull at a time, a push beside it or not, and reads the clocks
   before and after. It makes the `PullAnswer` of the status and the whole body on another thread than the store's lane.
3. It calls `pullResponse` with it, and again while `next.again`. Each turn queues in the lane behind what came
   meanwhile, so a person's write waits for one turn and not for the answer. It never asks for the next turn before the
   last one ended, and never holds the lane while the network works.
4. A pull that failed, that timed out, or whose answer was refused `unread-answer`, it gives up for good and says
   `pullUnanswered`. An answer that comes after that it drops.
5. It says `woken` when the network is back, when a credential was renewed and when the account changed, and `front`
   when a person comes to the app. Each scope is then read again from its cursor, which costs one request where nothing moved.
6. It says `subscribe` as a screen opens a tree and `unsubscribe` as it closes it, once each.
7. It forwards `telemetry`. A scope that `change.scopes` names was replaced whole and is read again whole.

**Forgetting** (as built, step 7's C). The reference reads its whole store as an engine starts and forgets there what
does not decode. The replica reads what a call asks for, so it meets such a body at any call, long after the start.

- **The call says so and changes nothing.** `decide` and `read` answer `Forgets`: the scopes, each with its replica's
  handle, and the tables. A product's function that ran is thrown away with its transaction, as with any turn that did
  not commit, and its host runs it again if it can.
- **`forget`** is a request of its own, with those words and `moment`. It deletes the scopes' rows, cursors, spent ids
  and what is known of them, and answers a change that names them, `next.pull`, due at once, and `sync-undecodable`
  once for each table. The queue and the journal are not touched: a person's unsent work is drawn over what is there,
  which is nothing until the pull is in, and sent as before.
- **It is safe at any time.** A scope that is whole again, because another call forgot and pulled it, is pulled once
  more. A pull that is out for the scope brings nothing: its cursor is no longer the one the pull went from. A process
  that ends before `forget` meets the body again.
- **What a person sees** is the scope as at a first sign-in, for as long as one pull takes. For the account's own scope
  that is the list of trees too, so the trees leave the subscription set and come back with it. The reference does the same.
- **`pulledSinceStart`** begins anew with the engine. The law lets a phone begin it anew as it comes back to the front
  too. That needs nothing of the replica but a word, and waits for the step that brings the iPhone over.

**What a host does to forget, exactly:** a call that is answered `Forgets` it asks once more after `forget` with the
same words, in the same lane, and adopts that turn's change, `next` and telemetry like any other's. If the second
asking is answered `Forgets` again, it does the same again: each time names scopes the last did not. It shows nothing
and reports only the telemetry.

**The live channel** (as built, step 7's B). One request and three things heard. The replica decides when there is a
socket, what it follows, what a message changes and what is pulled for it.

- **`next.live`** says whether a socket is kept: while a person is there, the server may be asked, and the set holds
  anything. It holds for whatever answered an instance, as `next.pull` does. After an account change or a new id it is
  false until the socket opened before is closed, and then true again.
- **`next.send`** holds what the socket is told, `sub` and `unsub`, as the bytes to send. One function writes them and
  what the instance holds as followed, `Instance::in_step`, at the start of a pull, at the end of its answer, after a
  message and as a socket opens. It leaves out a scope whose record is still to be sent, one in doubt, and one the
  server ended while a pull of it is out.
- **`frame`** takes the app's version, the message's bytes, the binding its socket was opened under, `moment` and a
  sleep's 8 random bytes, and is one turn. A change is applied where it is the next after the rows the device holds
  whole. Any other brings a pull of its scope, and so does one that covers more of what a person sent than one turn lets
  go of. One of more rows than one turn takes, 64, is left to that pull whole, as those are whose rows the server leaves
  out for their size. There the replica differs from the reference, which applies all of them at once: 600 rows held the
  store for 20 to 100 ms. While a pull of the scope is out nothing is applied, and the scope is pulled once more after
  it. The message itself is not kept, since that pull brings the same.
- **What a message answers**: `applied`, `pull`, `gone`, `not-found`, `ignored`, `outside` or `paused`, which a host
  may count and need not read.
- **A scope in doubt** (engine.md §7.9) is one the server ended where the replica knows better. It is pulled alone
  after a sleep that doubles up to thirty seconds, which `next.pull` names among the rest, and followed again once its
  rows came. A pull of it that failed puts its next one off in the same way.
- **What another tab holds open** moves the set, so its `scopes` and `bye` make a pull due where they change anything.

**What a host does with the socket, exactly,** in the same lane:

1. Where `next.live` is true and it has no socket and opens none, it reads `binding` and opens one with the account's
   credential, at once or when its own backoff allows. Where it is false and there is one, it closes it, forwards nothing
   more of it, and says `liveClosed`.
2. The backoff is its own: a random wait below 1 s · 2^k and at most 30 s, k one more with each open that failed and
   each socket that ended of itself, and 0 again once one stayed open 30 s or a credential was renewed. No kick, no
   pull and no message cuts it short.
3. As the socket opens it says `liveOpened` with that binding, and `missed` where k is above 0. It sends what
   `next.send` holds, in order, before it asks for the pull that is due.
4. It hands each message to `frame` in the order they came, with that binding. One refused `unread-answer` it takes for a
   socket that broke. `ping` and `pong` are its own (engine.md §7.5): it sends a `ping` after 25 s with nothing heard,
   and takes the socket for broken when 10 s bring nothing after it. It hands no `pong` on.
5. A socket that did not open, that ended or that broke it says `liveEnded` of, once.
6. It says `front` when a person comes to the app. When the app is left it calls `releaseAll`, sends what is ready, and
   then says `behind`, upon which `next.live` is false.

Holders are a count for each scope, as the corpus's `unsubscribe` has it, and not the identity of a holder: that
a holder lets go once is its handle's guarantee, in the host's shell. An `unsubscribe` with no holder left
changes nothing. Today's engine guards one race by an opening's identity: every holder gone before the
subscribe resolved. Here it cannot be written, since the holder is counted in the decision's own turn and a
later `unsubscribe` queues behind it (§4).

A decision that changes what this tab holds open says so to the other tabs in `next.send`, as engine.md §7.8's
`scopes(open)`, to which the host adds the id it posts under. `prepare` hears theirs: a peer's `scopes(open)`
replaces what that tab held, its `bye` drops it, and its `hello` or `visible` is answered with this tab's own.
A peer that ends without a `bye` keeps its scopes here for as long as this instance lives, today as in the law.

**The subscription set is read and never kept.** `subscriptions` answers engine.md §7.9's set, in the order the
reference builds it, from the store and from `open`, inside whichever transaction asks: the active replica's
meta, each product the registry declares, the governing records alive in either view of that product's scope,
the scopes any tab holds open, the projections no cursor covers, and none that a `KnownScope` names. Nothing
derived is kept in the instance (§4's first rule), so no set can be stale against the store it was read from.
A store of no active replica is subscribed to nothing. A signed-out replica's set reads its meta and what it
knows of scopes: its queue only grows, nothing of it is followed, and so the set never loads it. Of the product
scope a bound replica's set reads the governing type's rows alone, and folds both views from that one reading
(§6.2): the scope may hold far more than them (§10). So a row of another type that does not decode stops a
view of that scope and not the set, which goes on naming the scopes whose pulls mend it. The replica
takes no surface: a store's replica subscribes each product its registry declares, and which stores a host
opens is the host's (engine.md §2.4).

Of the three that follow, `cleanupOwed` stands (step 5's O2) and answers the account and the token a finished
sign-out left its host, or nothing. The other two are the web's shell's and come with step 9.
`settledHolder` answers whose the store is once no account change is under way in it: an account, the anonymous
person, or nobody yet. The shell reads its own note of a closure beside it (§11). `sessionAccount` answers the
account of the session the browser still holds. Whether the tab a sign-out's row names still lives stays the
host's question, which it asks of Web Locks.

**What a store waits for and owes** (as built, with android.md's step 18). `due` answers three things for a host
that no decision told them: when the first hold ends, of whichever replica (`firstHold`, by the wall clock); for
which replica and account this version of the app asks its server (`asksFor`), which is none while nobody is signed
in, while the credential fails, and once the server refused the build; and whether that replica holds anything
held, ready, or sent without an answer (`owes`). Where it asks for nothing, a host in Rust also reads why (`silence`):
the build is refused, or the credential fails. The refused build is said first, since signing in again would not help
it. Where nobody is signed in that has a name of its own (`ReaderRefused`): such a device owes nothing and only cannot
ask what others show. A pause of nobody's has none: a request without a credential is anonymous (engine.md §9.1), so
neither a sign-in nor a newer build is what it lacks. It takes one entry of each range of the standing keys (§6.1), so
it costs the same over any queue. At `firstHold` its host asks `releaseDue`. The sender's next ask and `pushRetryAt`
are in the `next` a kick answers, and whether the engine is at rest is that `next` too: nothing out and nothing to ask.
A `next` carries no `owes`: it says what to do now, and what is owed is a fact of the store.

**Where there is one instance.** A phone has no tabs, so its host says two of the page's words and no others.
*Behind* is `leaving`, said at the process's stop, which engine.md §7.3 names as leaving for a phone; `hidden` and
`LEAVE_DEBOUNCE_MS` are a tab's. The `next` it answers runs `releaseAll`, then the one push of what is ready,
and closes the live socket, in that order (engine.md §7.3, §7.5). *In front* is `visible`: the puller pulls every
subscribed scope, the socket opens and every timer is named anew (engine.md §7.5, §7.9).

**Nobody present.** A process the system starts with no person before it, a job that sends what is left or a
set logged from a notification, says so to `engineStart`, as an argument (§5.4). What such a start does is
engine.md §7.5's: it says hello, sends what it owes, pulls once and opens no socket. The host ends the process
when nothing is out and `next` names nothing to ask, and asks the system for another start if the store still owes.

**The start** (as built, step 5's S). `engineStart` is the engine's first call in a process. It takes whether
anybody is present and the host's copy of the fork guard, which is absent where the host keeps none, as a
browser, and null where its copy is missing. It takes no instance and no clock. In order:

1. It reads the store's own record and every replica's, together. One that does not decode answers `Corrupt`,
   and nothing is written (§8).
2. It judges what the start is of: the first launch of a store that holds no replica, and a store that forked,
   which holds a guard that its host's copy is missing or differs from (engine.md §7.11).
3. It reads every replica's held entries and, of a store that forked, every sent one, in one round.
4. It names what it lacks of its host's minting, all at once (§3.3): an actor, always; a replica id for the first
   replica, or one for each replica of a store that forked; a fork guard where the host keeps a copy and the
   store holds none or forked.
5. It writes, in one transaction: the store's record first, with the mark of §6.1 at a first launch and the new
   guard where it took one; at a first launch nobody's replica, which writes at once (engine.md §8.2); every held
   entry of every replica as ready, with its deadline (engine.md §7.3); and of a store that forked each replica
   under a new id, in the order of their handles, numbered from one with nothing acknowledged, and each entry it
   had sent ready again without the number it went under.
6. It tells whoever observes the engine of the active replica's new id, where it has one (engine.md §7.12).
7. It answers the first instance, with its actor, nothing open and who is present; `{actor, reidentified}`, and
   with them the sign-in a process left incomplete (`pendingSignIn`), for its host to resume; and in `next` the
   guard to keep a copy of.

Over a store another registry keyed it takes more turns than one (§6.1): each but the last answers no instance,
and in `next` the key it came to, `keyed_through`, with which its host asks the same start again at once. Nobody is
handed an engine before the last.

It leaves a sign-out's phase, the upgrade stop, an owed cleanup, the session and `pushRetryAt` as they stand. A
store that keeps a session and forked remembers the ids its replicas gave up (`formerReplicas`).
The journal's part of a start comes with step 4's J, and the hello it owes and what nobody-present changes with
steps 6 and 7. The reference's start makes no replica and no vector starts an empty store, so the first launch
is held by tests of its own (§9.3).

**A sign-in and a sign-out** (as built, step 5's I1 and O1). `signIn` takes the account, the products it holds
records in, as a hello said, and the person's answer for each product they were asked about, with the entries
that answer counted. One question is due for each product that the account holds records of and that work was
made in signed out. Until every one is answered for the work as it stands, the sign-in waits: the holds end, the
store remembers whose it is (`pendingSignIn`), and nothing else changes. Then one batch does the whole of it.

- **Which replica the account takes.** Its own, where it left one here: the work joins it behind its last entry,
  with the notices, the device rows it holds no row under the key of, and the journal, and nobody's replica goes
  whole. Else nobody's as it stands, where work is left in it. Else a new one beside nobody's, for an id its host
  mints. The state carries the account, so no replica is bound without one, and every entry in it takes that
  account as its lineage in the same batch.
- **A replica left beside the account's keeps no tree a person opened signed out**, and one that is taken up
  again keeps no cursor and no confirmed row of before: it follows every scope anew. The law keeps the rows; no
  view reads one without its cursor.
- **`signOut`** counts what the server may not hold, the entries it did not accept and the refused saves nobody
  dismissed, one whose bytes do not decode among them, and the device rows its products say hold work. Without a choice it answers the count. A `keep` leaves
  that work, the notices, the device rows but those that end, and the journal under the account's name in a dormant replica and
  deletes the rest; a `discard` deletes the replica. Nobody's replica is the active one after either.
- **`discardUnsent`** deletes a dormant replica. One that is gone already is no fault, and one that is not
  dormant is refused (`not-dormant`).
- **What is refused.** A sign-in while an account is signed in (`signed-in`): the law has that account sign out
  first, where the reference would bind a second replica. Either while a sign-out is open (`sign-out-open`), and
  a sign-out of nobody (`signed-out`).
- **The journal at a sign-in** (step 5's I2). A Discard takes the product's part of every record in it, settles the
  slots of the requests whose entries ended, and drops what the journal then keeps no longer. An act that joins the
  account's own replica gives up each field of a record that replica wrote before it, in an entry or by a receipt: it
  never read those writes, and an Undo would put its own older value over them. A request that waits counts each such
  field skipped (`history-changed`) and its entry draws what is left.
- **`cancelSignIn`** (step 5's I2) takes the account and ends its wait. Another account's stands. It is refused once
  the sign-in is complete (`signed-in`). `anonCount` answers how many records a replica's queue creates or changes in a
  product, by type; of a replica the store does not hold it answers none, where the reference throws.
- **The word of what a decision settled.** A sign-in whose Discard ends the last entry of an inverse request says
  so (`sync-inverse`, §3.4), as a commit and an `undo` do.

**A sign-out's phases** (as built, step 5's O2). A sign-out may be one call or several. Several are for a host with
more than one instance on its store: the row `DeviceMeta.signOut` tells the others who asks its person, and holds
every sender from the decision on.

- **`beginSignOut`** takes the `holder`'s name and whether it is `online`. It releases every hold of the active
  replica and opens at `flush` with a deadline, `SIGNOUT_FLUSH` after its host's clock, or offline at `decision`.
- **`flushSignOut`** answers the phase, or nothing where none is open. It goes to `decision` once nothing stands
  ready or sent, or at the deadline.
- **`signOut`** with a `holder` finishes the sign-out that holder began, and puts it at `decision` where it asks
  instead. A `holder` that is missing or another's is refused while one is open (`sign-out-open`); a holder whose
  own is gone, since another page found it dead and cancelled it, is refused too (`sign-out-ended`). The reference
  throws at both without saying which. With `cleanup`, a token, the finish records the token and the account in the
  same transaction (`cleanupOwed`).
- **`cancelSignOut`** ends a sign-out, of the holder it names or of anybody where it names none, and answers whether
  it did. What was released stays released. A page that finds a holder gone says so with its name.
- **`clearCleanup`** ends what is owed under its own token and answers whether it did, so a sweep that ends late
  clears no later one's.
- **`OpenSignOut::holds_sender`** says whether, at an instant, the sender must rest. It is a value for step
  6, which reads it; a `flush` past its deadline holds as a `decision` does.

**The session** (as built, step 5's E) is a browser's: the engine never sees its cookie, so the store remembers whose
it is by its id, and whether its end is owed to the server.

- **`hearSession`** takes what a read of the account answered, a session or null, and the id the store knew when
  the read was sent (`since`). It answers false for a read that something overtook, and changes nothing then. A
  session that ended or whose end is owed is not taken up again. An account's replica is paused where the read
  names no session of its account.
- **`signIn`** and **`cancelSignIn`** take a `session` in place of an `account`; a call that says both, or
  neither, is a fault of its arguments. A session the store does not hold any longer answers `{"complete": false,
  "superseded": true}`. One whose account is signed in already is complete. With `asks` false nothing is
  asked again: where an answer no longer covers the work, all of it joins the account, what was answered Discard with
  it, so nothing is lost. No `pendingSignIn` is written: the session is what a start finds. A
  cancel by it owes its end, and answers whether it did.
- **A finish of a sign-out owes the session its end** (`owed`), and `endSession` says it was given (`ended`). With
  `knownSession` a sign-out whose store knows another session, or none, answers `{"complete": false}` and changes
  nothing.
- **`formerReplicas`** holds the last 32 ids the store's replicas gave up: by a new id, a new epoch, a fork, a join,
  a Discard and `discardUnsent`. Only a store that keeps a session writes them. A session that pushed under an id
  that is none of these nor of a replica here was a cleared store's: `storeCleared` says of whose account, once,
  with its word (`sync-store-cleared`).

**What a phone needs of these.** On a phone one process holds each store, so no other instance reads the row, and
engine.md §2.5 lets such an engine keep an open sign-out in memory. A sign-out is not durable (engine.md §7.10): a
process that dies before the finish leaves the account signed in, which is what a store without a row says.

| A phone's sign-out | By |
|---|---|
| Releases every hold, then sends what is ready for at most `SIGNOUT_FLUSH` | `releaseAll` and the sender, which its host stops at the deadline and for as long as the question stands |
| Counts what is left and asks | `signOut` without a choice |
| Finishes, again with a new question where the work changed | `signOut` with the choice, what it counted, and a `cleanup` token |
| Empties what the account left outside the store's rows | `cleanupOwed` at its start and after the finish, and `clearCleanup` once done. This one is durable, and a phone needs it: the process may die between the two |

It leaves out `beginSignOut`, `flushSignOut`, `cancelSignOut` and the holder's name: to cancel is to send again, and
no page can find another dead. It leaves out the session with `formerReplicas` and `storeCleared`: it holds its
credential itself and deletes it at a start that finds no account bound and no sign-in pending (engine.md §7.10). A host that calls none of
these writes none of their members. While a phone's sign-out is open in memory its host lets no sign-in through,
which the row would have refused.

**One account change over several stores** (as built, step 5b). A host with several stores changes its account by the
steps `AccountStores::next_step` names, in `sync_replica`'s `account_change`. It is made of the stores in the host's one
order, the seat first, each with its `StoreStanding`; of what remembers a sign-in, every store (`EveryStore`, the
browser) or the seat alone (`TheSeat`, a phone); and of the accounts whose credential the host keeps itself. It is pure
and keeps nothing between two steps, so the host reads the standings again before each, and a process that died after any
store asks with `Resume` and goes on. Three calls of a store came with it:

- **`standing`**, a query, answers whose the store is, whether that account is paused, the dormant replicas, and of the
  device's record the pending sign-in, the session, the open sign-out and the cleanup owed.
- **`beginSignIn`** remembers whose sign-in begins before any service is asked. For the account signed in already it ends
  the pause (engine.md §8.2). Another account's is refused (`signed-in`), and so is any beside an open sign-out.
- **`askSignIn`** ends every hold and answers what a `signIn` would ask, and remembers nothing. It is a request and no
  query, since the holds end before anything is counted and a product's hook says which device rows hold work (§3.6).

`signIn` by an account takes `asks` too: with false, work its answers do not cover joins the account whole, which is
how every store after the first binds.

What Android's host does, its stores being `roadmap` (the seat), `journal` and `gym`, and its own `phone.db` beside them.
In every change it repeats: `standing` of each store, `next_step`, the step. It asks `Resume` until `Done` as it starts and
before any other change. One lane of the host does all of it, so no two changes run at once.

1. **Sign-in.** It saves the credential, then asks with `SignIn`. The steps come as `BeginSignIn` at the seat; one
   `AskSignIn` for every store not bound, which is a hello of each as the account, side by side, then `askSignIn` of each
   with the products the hello named. A store with nothing to ask needs no hello: where its service is out of reach it
   counts as if the account held records of its product. A store with work and no `200` leaves the sign-in pending, and
   the next `Resume` asks again.
2. It adds up what every store has `due` and puts one question, or none where nothing is; `anonCount` says
   what else joins unasked. It asks again with
   `Question::answered` of those stores. `CheckSignIn` reads each once more by `askSignIn`: work that was not counted is
   asked about, else the question is `standing`.
3. `SignIn` binds one store at a time, `journal`, `gym`, then the seat, by `signIn` with the answers, what they counted
   and the step's `asks`. No service is asked between two. A `signIn` that answers `complete: false` had new work: ask again.
4. **Cancel.** `CancelSignIn` with the stores asked: `cancelSignIn` at the seat, `ForgetCredential`, then `signOut` with
   Keep of each store a run cut short had bound.
5. **Sign-out.** `BeginSignOut`: `releaseAll` of each store, their senders for at most `SIGNOUT_FLUSH`, then
   `signOut` without a choice, which counts. One question for all of it, then `CheckSignOut` the same way. The person's
   Cancel here is the host's alone: it asks nothing more and the senders go on.
6. `SignOut` of the seat first, with the answer, what it counted and a new `cleanup` token. Then `ForgetCredential`,
   `SignOut` of `journal` and `gym`, and for each `Clear`: the host empties what lies outside the store's rows, its log
   among it, and then `clearCleanup` with the token. A Discard whose work changed is asked about again at the seat
   (`Otherwise::Ask`) and kept in the stores after it (`Otherwise::Keep`).
7. **Deletion.** Once the server deleted the account the host notes it in `phone.db`, asks with `Close` until `Done`, and
   takes the note away. A process that finds the note asks with `Close` and not `Resume`. `SignOut` discards all in each
   store, and `DiscardUnsent` what the account left there before.

**A sign-out goes on as it was answered.** A person who chose Discard, perhaps before the phone goes to somebody else,
does not find the work kept because the process died. So the answer outlives it:

- **The note.** Once `CheckSignOut` counted the same again the host writes `AnsweredSignOut` to `phone.db`, before it
  asks for the next step, which is the seat's `SignOut`. It holds the account, the answer, and for each store asked the names
  its work was counted by: an entry's local id, a notice's id, and of a device row the product, the key and a hash of
  its value. Nothing a person wrote is in it.
- **A process that finds it** asks with its `change()` where it would ask with `Resume`, before any service is asked and
  before any other change, until `Done`. Each `SignOut` hands back what the note counted for that store. So a sign-out that
  died before the seat left ends as answered too. Work the note does not count is asked about again at the seat, where the
  account is still signed in, and kept in a store after it.
- **What ends it.** `Done`, and nothing else: the host takes the note away then, in a write of its own, and only after that
  lets anybody sign in. A sign-in beside it could be signed out by an answer given before it. A deletion is noted in the
  same place, so one change is noted at a time.
- **A note that cannot be read** counts nothing, so nothing is discarded by it. The host reports it by a code of its own,
  takes it away and asks with `Resume`: an account still signed in stays so, and what the seat had left behind goes with
  Keep.

A process that dies before the note is written leaves the account signed in as it was, and the person is asked again.

**A new id and a new epoch** (as built, step 5's X). `reidentify` gives the active replica an id its host mints, numbers
from one again and makes ready what was sent; the instance goes on under a new actor. `epochChange` takes the epoch the
server is in and does that too, after what the restore costs: every entry whose answer is of another epoch is ready
again, each cursor goes back to its start over the rows it holds, a boot's staging goes, and the journal forgets what
another epoch proved. An act whose entry is gone and whose proof was of another epoch can no longer be taken back
(`unavailable`). The change names each record such an entry draws again, for a cursor may have covered it. Both are
requests a host makes: the hello and the pull that find them out come with steps 6 and 7.

**Six the browser's engine made alone.** engine.md §2.5 names each with its stored form and the corpus
runs each: the law's own pull request, first in the build order (L-5). An account's closure is the shell's (§4).

| What | Stored as |
|---|---|
| The session a read of the account found, and the end a store owes it | `DeviceMeta.session`, `formerReplicas` |
| A sign-out's phases: the begin and its flush, the decision, the finish | `DeviceMeta.signOut` |
| Cancelling a sign-out | the same |
| The cleanup a finished sign-out owes, and a clear the backend reported | `DeviceMeta.cleanupOwed`, `storeCleared` |
| The instant before which a replica does not push again | `ReplicaMeta.pushRetryAt` |
| The upgrade stop (engine.md §7.5) | `DeviceMeta.upgradeStop` |

A request body leaves Rust as the bytes to send, and an answer's body enters Rust as the bytes received.
The host adds the address, the headers and the credentials, and enforces the response bounds of engine.md
§9.7, which it reads from `Replica::limits` at open.

## §4 Who holds the state

| State | Held by | Lives | A second tab | A killed process | A changed account |
|---|---|---|---|---|---|
| The tables of engine.md §2.5 | The store | Durably | Reads and writes the same store. Each decision loads inside its own transaction, so it sees every commit before it. | A decision is committed whole or not at all. | The active replica and its binding are rows. Every decision loads them first and decides under them. |
| The engine instance | The host, as one opaque `Instance` value: passed into `prepare` and `decide`, adopted from their outcome at the end of the queue's turn | In memory | Has its own, with its own actor (D-2). | Is lost: the next launch mints an actor and runs `engineStart`. | The value records the binding it was made under. A decision that loads another binding starts from a fresh value with the same actor, which is the law's "ends every doubt" (engine.md §7.12). |
| The registry | Rust, inside `Replica` | While the store is open; immutable | Has its own copy of the same document. | Read again at open. | Unchanged. |
| The views React draws | The host's observation | In memory, derived | Folds the same `change` from the channel. | Rebuilt by `read`. | Rebuilt by `read`. |

**The instance's parts.** `Instance` is a struct of named parts, one owner each. All of it is the law's
in-memory state; none of it is a copy of the store.

| Part | Holds | Today in `engine.js` | engine.md |
|---|---|---|---|
| `actor` | this engine instance's actor | `actor` | D-2 |
| `binding` | the binding the value was made under | what `activeBinding()` answered | §7.12 |
| `presence` | visible, online, reachable, leader, leaving, whether another tab is visible, and whether anybody is present: what the host last reported | `visible`, `online`, `unreachable`, the leadership and its `anyVisible()` | §7.4, §7.8 |
| `open` | the trees this tab holds open, each with its holders, and those the other tabs hold | `openings`, `openScopes`, `peerScopes` | §7.8, §7.9 |
| `sender` | the local ids of the entries in the push that is out, its backoff, the limit a too-large push set, the hello's retry | `sending`, `wait`, `pushLimit`, `helloRetryAt` | §7.4 |
| `puller` | its backoff, the scopes to pull and those that wait for their record's create, the set as last reconciled, the pull that is out with how far its answer is taken, when it looks again uncalled, and the scopes pulled to their head since the start | `pullWait`, `pullDirty`, `pullInFlight`, `pulledWhole`, `batchPulledLast` | §7.5, §7.7, §7.9 |
| `gate` | a registry stop and its backoff | `registryGate.js` | §2.4 |
| `live` | `Closed`, or `Open` with the scopes the socket follows, `Following` | `live.following` | §7.5 |
| `doubts` | for each scope followed or in doubt: whether it is doubted, how many sleeps it had, when it is pulled again, since when it is followed | `doubts` | §7.9 |
| `pull_faults` | the joined-pull fault runs | `pullFaults` | §7.7 |

What must survive a restart is a row and not a part: `pushRetryAt`, the upgrade stop and a sign-out's
phase are stored (§3.7). The replica stores what one of its decisions reads, or what must commit with one;
everything else is the host's, an account's closure among it (§11).

**A part arrives with the step that first reads or writes it.** `open` stands (step 3c). `presence` stands since
step 5's S, which writes it, with one member: whether anybody is present, as the host said it to `engineStart`
(§3.7). What a page reports joins it with the steps that read it (6 and 7). `engineStart` makes the first
value, with its actor, and is handed none (§3.7).

**No instance bears the server's actor.** An instance's actor is an `EngineActor`, a type the server's `srv`
cannot be made into. So a Rust host cannot write such an instance, and the door answers a start that is given
`srv`, or an instance that names it, as a fault of shape (§7.2).

**A browser's later tab** opens a store its first tab started. It needs an instance of its own and releases no
hold: the start is the first tab's (engine.md §7.3). How it gets its instance is step 12's. Until then the
proof's hosts make a second tab's value from `Instance::new(actor)`, which is public for them.

**`live` is `Closed` or `Open(Following)`,** and comes whole with step 7. A socket the server refused at its
bound, one the network dropped and one nobody asked for are one state, `Closed`, with no reason beside it. No
decision differs by the reason. A replica without a socket is an ordinary state and no error, since the server
bounds the sockets of a client and of a service and so refuses an upgrade in the ordinary course; engine.md
§7.5's fallback pull serves every scope meanwhile. When to ask again, and that backoff, are the host's (C-10,
§6). `Open` holds the binding the socket was opened under and whether the replica outlived it. `Following` changes only in the one function that also writes the `sub` and `unsub` frames into
`next.send`, so what the instance says is followed is what the socket was told. The puller owns it. Step 6's
sender answers which scopes its last batch acked and reads nothing of the socket, and step 7's puller decides
whether to pull them (§12).

**One queue.** Everything that answers an instance value runs through one queue for each engine instance,
`prepare` and `decide` alike. A turn takes the value as it stands, and the value its outcome answers is
adopted before the next turn starts: for a `decide` when its transaction completes, for a `prepare` when it
returns. So no call starts from a value another is about to replace: a `503` heard while a commit is open is
prepared after it, and neither the commit nor the server's "not before 30 s" is lost (Appendix T). `read`
answers no instance and does not queue.

Turns are reordered and never overlap. What the page saw goes first, so no push is decided after the lock
was lost, and on `pagehide` the leaving push goes ahead of a page's chunks. A gesture's decision goes ahead of
the engine's own steps, as engine.md §2.5 asks of a commit that waits for the writer. So a burst of
gestures holds the sync back for its own length and loses nothing: a stated limit.

Two rules follow, and they make a wrong combination impossible instead of checked:

1. **Memory is never an input.** A decision's inputs are its call and a slice loaded in its own transaction.
   The one value that lives in memory enters as an argument, and the sender's local ids in it say what an
   answer loads first, never which entries it answers. So no tab has a cached copy of the store that
   could be stale, and Rust cannot be ahead of a transaction that aborts.
2. **Views are output only.** What the host keeps for React is derived from `read` answers and feeds no
   decision and no product's function.

A request made before its transaction (a gesture on a screen drawn before a sign-out in another tab) carries
its binding and is `Refused` when that no longer stands, which is the law's own check (engine.md §7.12).

Because of C-5 a host MAY drop the module and build a fresh one at any time: after a trap, or after a call that
grew its memory past `MODULE_MEMORY_MAX`, since a module's memory never shrinks. It takes about 1 ms.

## §5 Workspace

### §5.1 Crates

| Crate | Holds | May depend on |
|---|---|---|
| `sync_core` | As today, plus what §5.2 moves in. | `base64`, `ryu-js`, `sha2` |
| `sync_replica` | The replica: its model, its decisions, its views, its calls and the door that carries them as bytes. | `sync_core` |
| `sync_replica_wasm` | The web's binding: `#[wasm_bindgen]` delegations to the door. No logic. | `sync_replica`, `wasm-bindgen` |
| `sync_replica_sqlite` (android.md, its step 7) | A phone's host, in Rust (§5.4): one SQLite file, the loop of §3.5 inside one transaction, the readers it lends a product's functions, and what changed. It names no product, no screen and no binding. | `sync_core`, `sync_replica`, `rusqlite`, and `getrandom` for its random bytes |
| `sync_conformance` | Gains `replica/`: the in-memory host, the client-step runner, which takes its host as a parameter, the differential and the simulator (§9). | every crate, as today, but `sync_replica_sqlite` |

`check-dependencies.sh` gains these crates and edges. `sync_replica` MUST NOT depend on `sync_server`,
`sync_memory`, `sync_postgres` or `sync_http`, and takes no crate from outside the workspace. Only
`sync_replica_wasm` may name `wasm-bindgen`, and only `sync_replica_sqlite` may name `rusqlite` and `getrandom`.
The tests of every service link `sync_conformance`, so it names no host with a store of its own: such a host
proves itself, by tests of its own that take the runner from there (§9), and no server compiles a phone's store.
No crate here names `uniffi`: a phone's binding stands above its products, in `packages/device` (android.md §3).

```
packages/sync/crates/replica/src/
  replica.rs  door.rs  call.rs  outcome.rs  errors.rs  identity.rs  clock.rs  wire.rs
  store/      key.rs  body.rs  selection.rs  slice.rs  batch.rs: keys, slices and the one way to a write (§6.1)
  model/      the tables of engine.md §2.5, each with its one stored form, and the machines of its §8
  instance/   the engine instance's value, a file for each part (§4)
  decisions/  one file for each request `decide` takes (§3.7)
  recovery/   what a result does to the outbox (engine.md §7.7)
  views/      what `read` answers (engine.md §7.6, and §3.6)
  heard/      what `prepare` takes
packages/sync/crates/replica_wasm/src/
  lib.rs      the exported class and its five methods
packages/sync/crates/replica_sqlite/
  sqlite.toml the flags SQLite is compiled with, which each workspace that builds the crate includes
  src/        file.rs  connections.rs  errors.rs: a file, whose it is, and the connections to it (§5.4)
              lane.rs: one turn at a time, readings beside it, and what stops both
              turn.rs  port.rs: the store and its one transaction
              engine.rs  asked.rs  entropy.rs: the engine over them, what it is asked and its random bytes
              keyed_table.rs: the phone's own entries, which are no product's
  tests/      the proof's host over a file, and the corpus through it (§9)
```

`door.rs` is the calls over frames of bytes, the one codec (§7.2). `wire.rs` is the bodies a replica sends
and reads (engine.md §9.2–§9.5), and `clock.rs` the offset and the jump (engine.md §10.4).

### §5.2 What `sync_core` gives, and what moves into it

Used as it is: `json`, `jcs`, `number`, `stamp`, `clock` (`Hlc`), `id`, `seq`, `record`, `versions`,
`delta`, `join`, `row`, `digest`, `cursor`, `limits`, `order_key` and `declarations` (the registry). It
compiled for `wasm32-unknown-unknown` unchanged in the trial. The replica does not link `text::merge`:
a client's engine never joins a text (D-9).

A type moves into `sync_core` when both halves name it in a signature, in a pull request of its own that
changes no behaviour and whose proof is the server's tests. Moved so:

- `codes`: the closed lists of engine.md §9.6. `ErrorCode` with the `HttpStatus` it is answered with
  (`status`) and the wait before the same request goes again (`retry_after`, which only `unavailable`
  names), and `RefusalCode` with a `ProductCode`, checked against the registry's product codes
  (`errors::ProductCodeError`). The server writes them and the replica matches on them exhaustively, so a
  new code breaks both builds. Each has the one path: `sync_server` gives none of them again.
- `order_key`: `OrderKey::before`, `between` and `dropped`, the drop rule of D-25, beside `after`; a list
  that gives no key says why (`errors::OrderKeyError`). The corpus's `fracindex/*` are a client's files,
  and the ledger claims them whole because the core holds their rule. A record whose order field holds no
  key, as `"Big task"` is none, takes no place in its list (`OrderKey::placed`), so a create or a move beside it drops
  where the list without it has its place, and carries a key of its own. The reference throws there and writes
  nothing. Neither server refuses what the replica makes: admission judges each value a delta writes and never the
  list, so both take the create, a move of the record itself, which mends it, and an edit of its title. Both refuse a
  delta that writes such a value (`invalid`), so a row can hold one only from before its field was an order field.

- `receipt`: `EffectReceipt` and its `RowReceipt` (engine.md §6.4), beside `versions`, whose `SlotVersion` a
  row's receipt lists. The server's admission writes them into the detail of a `scopedEffects` command, and the
  replica keeps them as an entry's and a journal's `acceptedEffects` (engine.md §2.5): one type for one wire
  shape. The server's own part stays the server's: which scopes a receipt names, and its bound in bytes.

What does not move: the bodies. The server reads a push under its admission bounds and writes results; the
replica writes a push from its outbox and reads results. They are mirror images with different owners, and the
transcripts prove they agree. The restore values of K-3 move as the receipt did, at the pull request that
first needs them.

### §5.3 `unsafe`

The workspace forbids `unsafe_code`, and a binding generator's output contains it. Three parts keep the
lint whole.

1. **The door is safe Rust.** `sync_replica::door::Door` is the whole boundary as an ordinary type: bytes
   in, bytes out. Everything that could be wrong about the boundary is in it and is tested natively, by
   the whole corpus.
2. **A binding crate only delegates.** It is the exported class and five methods that call the door, and
   it keeps the workspace's lints, `forbid(unsafe_code)` among them.
3. **That is checked twice.** Under `forbid(unsafe_code)` a crate that exports through `wasm-bindgen` or
   UniFFI compiles, and a handwritten `unsafe` block in it does not (Appendix T): the compiler reports this
   lint for code written in the crate and not for what another crate's macro expands. That is how it behaves
   and not a promise, so `check-dependencies.sh` also fails on the word `unsafe` in any source file of the
   workspace, and on a binding crate that grows past its few lines or depends on anything but the replica and
   its generator.

What is generated is pinned: each generator at an exact version, and the same version of its CLI. The
generated `unsafe` is the generator's, reviewed when the pin moves. `sync_replica_sqlite` is no binding: it is
ordinary safe Rust, and the `unsafe` of `rusqlite` is that crate's own, reviewed when its pin moves.

### §5.4 A phone's host

Android is built on the replica from its first line (android.md), and its host is Rust: `sync_replica_sqlite`.
So nothing of a decision crosses a language there. What crosses to Kotlin is an act and what a screen shows,
above the products, and is not this document's.

- **The calls, not the door.** A host in Rust makes `decide`, `prepare`, `read` and `mint` over the library's
  types (§3.2). The door stays the web's, and the corpus passes through both (§9).
- **The loop is the same,** inside one `BEGIN IMMEDIATE`, where a load is synchronous: the host loads what a
  `Lacks` names and evaluates again. A product's function is a function of the host, reads through `read`, and
  is never run twice (§3.6). `Engine::write_through` runs one in a turn: the gate, then the function over the
  store as the turn finds it, then the commit of the gesture it made, so nothing it read has changed by then. One
  that makes no gesture writes nothing. The function is lent the head, the readers and ids, none twice, and a
  question that failed ends the turn whatever the function makes of it. `Engine::read_through` runs one that only
  reads, over one state of the store, beside the turns. `Engine::act_through` runs one that writes several
  gestures: its desk lends what a writing function has, takes each gesture by `stage`, and reads the store through
  those staged, a product's own readers too, which are handed the same `LentStore`. Once the function ends its
  gestures are committed as one act, or the act's refusal is answered (`Acted::Refused`) and nothing is written. What
  is drawn through an act is kept for nobody.
  Each question loads a slice of its own, and that stays: over a year of gym work, 200 sessions of 25 sets, on a
  Mac, one session by its name takes 0.03 ms, ten in ten questions 0.35 ms and in one 0.19 ms, a session's sets
  0.16 ms and every session 0.7 ms. Every set of the year takes 24 ms, and so do the sets of one exercise, since no
  key finds the holders of that reference: on a phone neither is read where a screen waits.
- **No callbacks and no `&mut self`,** as on the web (C-4, C-5). `Replica` is `Send + Sync` with no lock,
  because it is immutable, so a store's writer and its readers share one.
- **A phone's variant is an argument,** chosen by the host and never a `cfg`, wherever engine.md gives engines
  different behaviour (L-3): how a sign-in is remembered, the order of an account change over its stores
  (§3.7), whether anybody is present at a start (§3.7).
- **The store is the same port** (§6.1), over two tables. `body` holds each body under the bytes of its key, with
  a number of its own, and `search` holds each search key beside the number of its record's body. So an index
  never holds a body, which may be a photo. A walk over search keys sorts places alone, by the search key and
  then by the record's key, and reads the bodies it stopped at once it has stopped; and a record written again
  changes only the search keys that changed.
- **A file says whose it is.** Its header holds a number of this library's (`application_id`) and the layout its
  records are kept in (`user_version`, which is `Replica::layout`), both written in the transaction that makes the
  tables. A host reads them before it sets anything on the file, so a store of another layout (§6.1) or a file of
  another program is refused, and it and its log hold what they held. A file that holds nothing becomes a store, so a
  process killed while it made one leaves nothing in the way. Only the first opening of an engine makes one. A later
  one, after a panic or for another reading, finds the file it had or fails, and never goes on over an empty one:
  whoever deletes a store closes its engine first.
- **What was removed is not in the file.** SQLite writes zeros over what it deletes (`secure_delete`): without
  that, 19,989 of 20,000 deleted texts still stood in the file's bytes. The log holds what earlier turns wrote
  until it begins again, so a host that has removed what must not stay, an account's rows at a sign-out, says so
  in a word, `empty_log`, once that turn has committed: the log is moved into the file and cut to nothing. It is
  not done after every delete, since it waits for each reader's turn to end, and it answers `Busy` where one
  outlasts the wait. An engine that is dropped closes the connection that writes last, and SQLite then takes the
  log away. The log has no bound while readings overlap without a pause, which no phone does: under five that
  never rest it grew to 609 MB in 20 s, and `empty_log` still emptied it. This says what the files hold and not
  what the hardware does: a phone's flash writes a page anew in another place and keeps the old one, below the
  file system, until it clears it. There only the encryption of the phone's storage stands before it.
- **One engine for one store,** `Engine`, called from any thread. It holds what §4 gives a host: the one instance,
  and the queue every call that may write passes, which here is a lock around the connection that writes, `Lane`.
  The lock says that no two turns overlap; in which order they come is their callers' to say. The instance a
  decision answers is adopted while the lock is held and once the transaction has committed, so any other turn
  leaves the instance as it was, and the store too but where its commit is unsettled (below). A reading takes the
  instance as the last turn left it and a connection no other reading uses, and waits for no turn, however long
  one is. So its instance may be one turn older than the store it then sees: only the subscription set reads the
  instance, and whoever watches that asks again after a change.
- **What changed is told by the calls, and never by a callback.** An answer of `Engine::read` or `read_through`
  comes with a `Watch`: what it was made from, its `Basis`, and the last turn that was in when it began. A turn
  answers what it decided as a `Settled`, which knows which turn it was. Whoever shows an answer asks each later
  `Settled` whether it outdates the answer's watch, and asks again where it does. A reading runs beside the turns, so
  one that began before a turn ended may have missed it, however late its answer comes: then the turn outdates it.
  Each query says its own `Basis`, by what it asks alone, and `TypedQuery` requires it, so a new one cannot forget to;
  a function's is that of its questions together. A basis may name more than its answer took and never less, so the
  worst it costs is one reading that finds nothing new. A new active replica outdates every answer.
- **Whether all of a scope is here is asked, and never read off its rows.** `LentStore::is_whole` is true once the
  scope's first pull ended, where the replica does not follow the scope, and with nobody signed in;
  `has_caught_up` is false besides while a write of the server's is known to be missing. Which scopes are followed
  depends on what the engine holds open, so both are answered with its instance.
- **What a screen draws is kept, and what moved is read.** `LentStore::drawn` answers what a `ViewQuery` of what is
  drawn would, and the engine keeps the last four such views. A decision's change names every record that may be drawn
  otherwise after it (§3.4, `scopes`), which the proof holds each step of the corpus to, and a record is drawn from its own row
  and the entries that touch it alone. So a view that hears of each turn lets go of those records at once, reads them by
  name when it is asked for, and is what a reading of the whole answers. Words that somebody erased leave the view in the
  turn that erases them, whether or not anybody asks again. A reading that began before that turn may still hold them as it
  ends: the view it leaves is handed to nobody, and goes with the next turn or the next reading of the same part. What tells
  one state of the store from another is the store's own: the file counts the turns that wrote to it, in the transaction of
  each, and a reading takes the count in the state it sees. A view stands at one count and is handed to a reading of
  that count alone. So a reading that began before a turn, a turn of another process, one that was not heard of and one
  that never committed can each cost a whole reading and never show an old one; a second panic ends the engine and its
  views with it. A view is let go when the active replica changes, and when more than a tenth of its records, and more
  than 64, have moved, since a record read by its name costs about ten times what it does among the others.
  Over 5,000 steps and 4,999 links on a Mac, as medians: signed out, where each is an entry of the queue, the first
  reading takes 114 ms, one after a mark 0.07 and one after a new step 0.5; with every record confirmed the first takes
  35 to 40 ms. The commit of one more step takes 27 to 37 ms signed out, where it took 200 while its cap was counted by reading every entry.
- **An engine starts in its first turn.** Opening one runs `engineStart` (§3.7) and answers the engine with what
  the start decided: its answer, its events, and the guard its `next` names, whose copy the caller writes (§6).
  Two things only the caller knows, so both are arguments and neither is guessed. One is whether anybody is
  present: the same code opens a store for an app in front of a person and for a wake-up with nobody there. The
  other is the fork guard's copy, or none where it is missing; a phone always keeps one, so a host that keeps none
  cannot be said here. A start that fails makes no engine. One whose commit is unsettled may stand: the next then
  finds a guard that no copy names, re-identifies once more and loses nothing (§6).
- **What it is asked lacks only what the engine gives.** `AskedRequest` and `AskedQuery` name the requests and the
  queries a product makes, each with its `moment` where it reads one, and hold no instance: the engine gives the
  one it holds, so nobody can hand it another. The ids a decision lacks are minted in its own turn, the random
  bytes of the records' ids are drawn there, and the same call is evaluated again over the rows it has
  (`Call::with_minted`, `Call::with_draws`). All of it comes from the `Entropy` the engine was opened with, the
  system's but in a test. A source that has none ends the turn, with nothing written.
- **A panic is not caught here.** It unwinds to the one entry of the process, which reports it (§8). As it passes,
  the transaction is rolled back and the connection it ran on is closed, and the next turn opens the store again and
  goes on from the instance the engine held. Two turns that panic one after the other stop the engine. One that
  ends in any other way between them parts them, and a reading does not: it runs beside the turns. A reading that
  panics closes its own connection alone and is not counted, since it held nothing that could be left half done.
- **A stopped engine answers every call with why,** readings among them, until the process opens the store with
  another. Four things stop one: the second panic, a store that is `Corrupt` (§8), a file that is damaged, and a
  commit whose end is not known. Corrupt and damaged do not mend by themselves, and it is the same whether a turn
  met them, a reading, or an opening of the file. The call that met it is told what it met, and each later one
  what stopped the engine, so a host reports it once. A body the server gives again stops nothing: the call is
  answered `Forgets` (§3.4), and its caller goes on once it asked for that.
- **A turn that is not answered is refused, failed or unsettled.** Refused, or failed, it is not written, and a
  file that is full or busy or could not be opened fails a call and stops nothing. A commit may fail with no such
  answer. SQLite writes the turn into the log, marks its last page as committed, syncs the log and then enters the
  turn in the log's index. Where the sync fails, or a full disk has no room for a longer index, the turn stands in
  the log whole while SQLite reports an error, and a host that read it as not written would find it at its next
  start. So a commit that failed is `Unsettled` whatever its code, but for the one of a page that found no room
  (`SQLITE_FULL`): the mark stands in the header of the last page's frame, which the SQLite locked here (3.55) writes
  after the page, and once (`POWERSAFE_OVERWRITE`), so a frame that found no room bears none. The code of any other
  statement decides nothing of the kind.
- **The way out of an unsettled turn is one:** drop the engine, open the store again and ask it. The instance is not
  adopted, and the engine has stopped. What the store shows then is what stands, whether the process dies after it or
  the power goes. For that the engine closes each of its connections before it answers, once the readings that run
  have ended: connections share one index of the log, which does not name the turn, and only the first to open the
  file reads the log itself, as the first after a death does. On a full phone the opening may find no room itself.
  That is an opening that failed, which stops nothing: a later one tries again.
- **What an opening shows is on the disk.** A turn is answered once its pages of the log are synced. The log may hold
  one that is not: its process was killed before the sync, or the sync failed. The next opening finds that turn whole
  in the system's memory, and nothing need ever write it: where a sync fails, Linux takes the pages for written, and
  answers the next sync that all is well. A cut of the power would then take a turn that was shown, and every answered
  turn behind it. So the connection that writes takes the file's one write as it opens, writes the log's bytes over
  themselves, and syncs them. Only then is there a `Writer`, and anything of the store told. Writing them again harms
  none that is on the disk already. Where it fails, the file did not open, and a later opening tries again.
- **The log goes into the file only by a connection that knows the log is on the disk.** By any other, a cut in the
  middle of the move leaves a turn by half in the file. So every connection is told, before anything is asked of the
  file, to leave the log as it closes (`SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE`), and a `Writer` takes that back once it has
  synced the log. A commit that ends unsettled says it again. So an engine that is dropped still leaves no log, and
  one whose commit was unsettled, an opening that failed, and a file that is refused each leave the log to the next
  opening. SQLite's own move once the log has 1,000 pages, and `empty_log`, run on a `Writer` alone and keep the rule
  by themselves.
- **What is promised of a cut of the power** is this: a turn that was answered, or that an opening showed, stands
  after it, and no turn stands by half. It is promised of a disk that keeps what it answered a sync for, and that may
  forget what a sync failed for, as long as that sync says so. Of a phone that answers a sync before its flash has the
  bytes nothing is promised, here or by SQLite. Android's makers choose that as they mount the disk (f2fs's
  `fsync_mode=nobarrier`), and no app can tell it otherwise. On Apple's systems an ordinary sync is such an answer,
  and SQLite makes no other unless it is asked (`fullfsync`), so a host there would ask for it first.
- **An opening costs what its log holds,** and most starts find a log, since a system ends an app without a close.
  The log written again and synced is the most of it that is new. On a Mac, as medians of 60 openings: 0.6 ms with no
  log, as before; 5 ms over the log of ten turns, where it took 1; 52 to 57 ms over one of 1,000 pages, 4 MB, where
  SQLite's own reading of it took 31; and 9 ms over one of 4 MiB of which only ten turns are alive, where it took 1 to
  2. A phone's own are to be measured at step 1's probe (android.md §12). An `empty_log` as the app goes to the
  background would leave the next start no log to read or to write. No host says it yet.
- **What is the phone's and no product's** stands in a file of its own, `KeyedTable`: entries, each a value under a
  key, both bytes, whose names and forms are its caller's (android.md D-10). It goes through a lane of its own, so
  turns, readings, panics and stops are as an engine's, and it holds no instance. It has its own letters in the
  file's header and its own count of layouts, so neither a store nor an entries' file is ever opened as the other. It
  answers one value, and the first entries whose keys begin alike, in the order of their bytes. It takes several
  writes in one turn, all or none. One of them puts an entry in place of what stands there, one deletes, and one adds
  an entry that must be new: where its key is taken nothing of the turn is written, so two callers that chose the
  same next key cannot lose either's.
- **The crate reads no clock.** Each reading of a `moment` is handed in by what stands above the products, and so
  is a word like `empty_log`. It decides nothing, names no product, and lets out no type of the database.

The iPhone keeps its Swift engine. Its store already runs load, plan, batch over planners that are pure and
take the instance as a value (`apps/ios/Sync/Sources/SyncStore`), so this host would serve it too. Whether it
moves is the owner's (Q-2). If it does, its files come in two forms that differ in one table, for as long as
the app stays installed: `device_row` is `WITHOUT ROWID` where build 72 or an earlier one made the file, and an
ordinary table with the same primary key where 1.0 did. Statements over it name no `rowid`, open no incremental
blob and say their order, so one set serves both. A binding of the door for a host written in Swift or Kotlin
is rejected (X-13).

## §6 What the host keeps

| Port | What the replica needs of it | The web's |
|---|---|---|
| **Store** | Load a selection; apply a put or a delete; one writer's transaction; read transactions. | `store.js` over IndexedDB (§6.1). |
| **Transport** | Send bytes to `hello`, `push` or `pull` and hand back the status and the body, within the response bounds. | `transport.js`, `HttpTransport`: unchanged but for its bounds, which come from `Replica::limits`. |
| **Live channel** | Open and close when `next` says; hand each frame to `prepare`. | `transport.js`, `LiveChannel`: unchanged. Its reconnect and that backoff stay here, written once for each platform. |
| **Leadership** | Say which engine instance is the leader, and carry what the tabs tell each other. Whether a leader pushes, pulls or follows is `next`'s. | `leadership.js`: Web Locks and `BroadcastChannel`, as engine.md §7.8 names them. Unchanged. A phone has one instance and no such port. |
| **Observation** | Turn a `change` into the lists a screen draws. | `observation.js` and `react.js` (§6.2). |
| **Telemetry** | Forward events and report failures. | `telemetry.js`: its allowlists stay, and its input becomes the `telemetry` of a decision (§3.4, §8). |
| **Clocks and entropy** | The `moment` and the random bytes of §3.3. | `performance.now`, `Date.now`, `crypto.getRandomValues`. |
| **Product code** | Answer §3.6's questions, and lend a product's function its readers. | The hooks a product registers with its session (`session.js`), as today. |
| **Wake-ups** | Arm each timer a `next` names and report when it fires; report visibility, connectivity and leaving. | The timers and page-lifecycle handlers of `engine.js`, without their conditions. A phone adds its background tasks here. |
| **Credentials** | Nothing: a request's credentials are the transport's. | The browser's session (engine.md §9.1). A phone's keychain. |
| **The fork guard's copy** | Read at the start and given to `engineStart`; written when the transaction that made a new guard has committed, and not before, with the guard its `next` names (`keep_guard`, §3.4). | None: the web runs no fork guard (engine.md §2.5). A phone keeps a file outside every backup. |

**The fork guard is written in the store first.** Its copy is a file outside the store and cannot commit with
it (engine.md §7.11). The transaction that mints a guard, at a first launch or with a re-identify, commits, and
the host writes the copy after it: nothing outside the store is written for a decision that did not commit
(§3.5). A process killed between the two finds them different at its next start, re-identifies once more and
loses nothing, since every `sent` entry is `ready` again and is numbered anew.

**The host keeps a copy of the guard the decision names, and of no other.** A host MAY mint a guard before it
knows that the start lacks one, as it may hand a commit its gesture id. A start that takes none leaves the store
as it was, and a copy of that guard would differ from the store's at the next start, which would then take the
store for a restored one. So `next.keep_guard` names the guard when the store took one, and is absent otherwise.

### §6.1 The store and its keys

**The port.** One IndexedDB database for each product, named as engine.md §7.8 names it. Its object stores
are the tables `Replica::tables` lists and its version is `Replica::layout`, so a host copies neither: one
across the door asks `Door::stores` for both before its first call, when it has no store yet to load from (§7.2).
A stored record is a body, as bytes, under a key Rust composed, with the *search keys* Rust composed for it.
Every object store has the same one index, `multiEntry` over the search keys. A selection is a set of keys, or
a range of keys or of search keys with a limit and a direction. Keys named are a set by their type, so none is
asked twice, and a host that answers key by key answers each once. Under keys named and under a range of keys a
store holds each record once, in the keys' order, and a limit counts records. Under a range of search keys a
record lies at each of its search keys in the range, and **an answer is the list of what the walk met**: each
entry of the index, which is a record with the search key it stands at there, in the order of the search keys
and under one search key in the order of the records' own keys. A limit counts entries, as both stores count by
themselves: an index's first two entries are one record twice where two of its search keys come first, and a
host hands both back. So a host keeps no rule here. It does not drop a repeat, which would read as the range's
end, and it does not count records. Rust holds each entry to the range, to the walk's order and to the limit by
the search key it came with (§3.5), and a decision that reads such a range finds a record once for each search
key it was met at. That order is what every host keeps: a walk goes by the search key and then by the
record's key. How a store reaches it, and what it keeps beside a body to do so, is the store's own (§5.4 has
SQLite's). IndexedDB gives the search key through a cursor over the index, as its `key` beside `primaryKey`
and `value`, or through `getAllRecords` where a browser has it; `getAll` answers the records without it.
What a long range costs by a cursor is measured with the web's port (step 9). A delete names keys, or a
range of keys or of search keys, and takes every record of it: it carries no limit and no direction, so no host
has to end a walk where another does, and a decision that needs the first records of a range reads them and
names their keys. The store knows nothing of what a key means: it does not order what it returns, compare
versions, find what changed or keep a copy between transactions.

**Keys.** Every key of a replica's row begins with the replica's *handle*, the store's own name for it,
which a re-identify leaves alone (engine.md §2.5, §7.11). A handle is the id its replica was created with, and
it is never given to another replica (L-3). A key's parts are strings and whole numbers: IndexedDB stores a
record whose search key it cannot hold and drops that key without a word. A number orders before a text, and a
text part orders by its UTF-8 bytes in every store, as the law orders ids. A limited range must end at the same
record in every host.

**A key is its bytes.** `sync_replica` gives every key and search key one encoding whose bytewise order is that
order: the table's number, one byte; then for each part its kind, `01` for a number and `02` for a text; a number as
eight bytes, the greatest first; a text as its UTF-8 bytes, with a zero byte written `00 FF` and the part ended by
`00`. A search key begins with the number of its record's table, so one side table holds every table's. No part
begins with `FF` and no text holds it, so a key orders before every longer key it begins, and a range is two byte
strings: the least bytes a key of it may have, and the bytes its last keys begin with followed by `FF`, which every
key of it orders below. A host stores the bytes and compares nothing else. IndexedDB orders a binary key by its
bytes, which ends its other order for a string past the basic plane, where it compares UTF-16 code units; SQLite
orders a `BLOB` the same way. No host encodes or reads a key, so there is one implementation and nothing for a
second to agree with: unit tests pin the bytes over parts chosen to break the order, and over every device of the
corpora the order of the bytes is the order of the keys, and a range's two bounds find in a store of bytes what its
parts find (§9.3). The encoding lives in `sync_replica`, since no code of the server names a store's key (§5.2).

**Search keys.** A decision that looked for a record by anything but its key would read its scope, and the
roadmap's registry lets a tree hold 10,000 nodes and 20,000 edges: in Chromium, loading a scope of that size
and handing it to Rust takes 132–230 ms, and the keys one gesture needs take 0.5 ms (Appendix T). So a body
carries every key it will be looked for by:

| A body | Carries a key for | Which finds |
|---|---|---|
| A confirmed record; an entry's writing, for each record it writes or predicts, in the scope it does so | the record's place: its type and its order field's value | the neighbours of an anchor (D-25) |
| A confirmed record | its parent, which its `parent: true` reference names (engine.md §2.4) | a parent's children |
| An entry's writing | each record it touches, by one of two keys: *drawn*, a record a delta of its own names, written or predicted; *referred*, any other that its deltas, predictions or guards refer to or guard, its command's arguments name or its bound targets name. After the record's type and id each names the scope that record lives in: the scope that writes, for a record it writes, guards or binds, and for a reference the scope its leaf declares (engine.md D-10) | a record's overlay and a parent's queued children; the entries a receipt reaches, a refusal folds or a write map renames, and none that names another scope's record of the same id; by the range of a type and an id, the records of every scope; by the range of a type alone among the drawn, every record of that type the queue draws, each with its scope, which a reader folds beside the rows its own key met (§3.6); by a parent, the children queued for it. A view is asked of the drawn alone, and what holds an entry to a record it need not write (a receipt's stamps, a write map, a fold) of both |
| An entry's writing | each scope it writes: its intent's, and each its command predicts in | what the queue holds for a scope, a command that names no record there and a prediction without deltas included |
| An entry's standing | its state and commit order, and a held one's deadline | the sender's next entries, the holds due, the `sent` entries of a re-identify |
| An entry's writing, a notice, a reversible act, an inverse request, a cancellation | each gesture id it holds, without the handle | whether a gesture id is taken on the device (engine.md §7.1): the five ranges of an id its product gave, of which the commit reads no body, since that one is met is the answer. An id a host minted is asked of none (engine.md §7.1 step 7) |
| A notice | its position among its replica's notices, after the handle | the replica's last notice, which the next one follows (engine.md §2.5). A commit that refuses a gesture as too large reads that one notice, and a gesture that fits reads none |
| A reversible act | each record its preimages name | the preimages a receipt moves (engine.md §7.3) |
| A device row | its kind, after the handle and its product: the name the product's registry declares its key's pattern under (engine.md §2.4). A row under a key no pattern takes carries none | a product's device rows of one kind (§3.6), since a `keyPattern` is no range of keys |

```rust
pub struct StoredRecord {
    body: Body,                     // a key and the bytes under it
    search_keys: Vec<SearchKey>,
}

pub trait Stored {
    // Every record a store holds of this entity as it now is: one for most, and two for an outbox entry.
    fn stored(&self) -> Vec<StoredRecord>;
}

pub trait Entity: Stored + Sized {
    // The keys it is written under, in the order `stored` gives its records.
    fn keys(&self) -> Vec<Key>;
    // What the bodies say. Only `read` calls it, since nothing else makes a `Bodies`.
    fn decode(bodies: &Bodies<'_>, registry: &Registry) -> Result<Self, BodyError>;
    // The one way out of a store: the body under an entity's key, with the others where it is stored under two.
    fn read(body: &Body, others: &[Body], registry: &Registry) -> Result<Self, BodyError> { /* … */ }
}

impl Batch {
    pub fn put(&mut self, entity: &dyn Stored) { /* … */ }
    // The records named, whole: keys, a range of keys or a range of search keys. A walk with a limit is a read's.
    pub fn delete(&mut self, key_set: KeySet) { /* … */ }
    // What a store that held the slice's bodies has to apply. The slice is spent with the batch.
    pub fn into_writes(self, loaded: Slice) -> Vec<StoreWrite> { /* … */ }
}
```

1. **A body and its search keys are one record,** written by one put. The keys are a function of the body and
   the registry, and a write takes the entity, never a key by itself. A second put of a key in one decision takes
   the first one's place at the end of the batch, so a delete of a range that stands between them spares it. A
   delete takes the keys along, so a discard and `cleanup` delete ranges they never read. It names its records
   whole: were it to stop at a limit, the put that went from before it would let it take another record. **No
   entity says that it need not be put.** The batch has one way out, and it takes the slice the decision read, by
   value, since a slice tells of the store before these writes and serves no second batch: a put of a body the slice
   holds under the same key is left out, unless a delete that stands before it in the batch may take that record.
   So a record a decision read and left alone costs no write, one that moved to another key is written whole, and
   a decision that forgets the slice writes too much and never too little. Only `decide` holds a batch and takes
   that way out (§3.2): a host is handed writes, and the proof seeds its stores through `seedDevice`. A put costs
   the logarithm of the batch;
   the way out is one pass over it, where a put the slice holds is held against the deletes before it.
2. **A key names candidates, never an answer.** An entry may have moved a confirmed record, removed it or
   brought it back. So a record carries its keys visible or not, and the reader folds each candidate with the
   entries that draw it, and decides. Over the corpus the candidates held everything the law's walk of a
   whole scope finds, and the fold dropped one in nine (Appendix T).
3. **A key has one source.** After the handle a confirmed record's keys name its *row set*, then its type and
   its id: the rows of one type in a row set are one range of keys, which ends with the type's name whole, as a
   text part ends, so a type whose name begins another's brings none of its rows. Within that range the ids
   stand in the order of their canonical text, so the rows of a type whose ids begin with a text are one range
   too. A create that leaves its id to a label reads that one: every id a label derives is its stem, or its
   stem cut for a number's sake with the number behind it, so the ids that can be taken from it begin as the
   stem does where the longest number cuts it, and a tap on *Add Step* in a tree of 10,000 steps loads the
   rows, spent ids and queued writings that begin so. For a title of Latin letters or digits those are the few
   that title gave, never the type. A title that holds none derives from its type's fallback, so in a tree
   whose titles are Russian, Bengali or Chinese they are every id the fallback gave, which is every step. A
   gesture therefore asks each beginning once, however many of its labels share it. Those of an entry's writing
   name the scope that writes: its intent's, or a prediction's own. Its key for a record it touches names the
   scope that record lives in, as the law's one traversal resolves it (engine.md §2.4 References): for a record
   it writes that is the same scope, and for a reference the target's own, so that a step's id, which each tree
   derives for itself, finds the entries that name this tree's step and no other tree's. Those of its standing
   name no scope: the sender reads the queue across scopes. The cursor's record names the scope's current row set, and a staging
   swap (engine.md §7.5) writes that one record and nothing else. A reference into another scope is kept under the
   row set of the scope that holds it, and a reader asks each scope whose records can refer to its target. The
   queue is asked once: an entry's key for a record it touches names the record's type and id before its scope,
   so one key finds a referrer in another tree (`node.branch`, `meta.root`, `pointer.opens`). A record an entry
   draws and refers to as well stands under the drawn key alone, so an entry has one key for each record it
   touches, and whoever asks for all that touch one asks both ranges.
4. **A number is not a key.** Counting a range of 10,000 takes 35 ms in Chromium and 5–7 ms in WebKit, so
   the count a cap needs is kept: the cursor's record holds, beside the scope's digest, how many visible
   confirmed records each capped type has. The one method that writes or removes a confirmed row loads the row
   it replaces, to take its hash from the digest (engine.md §6.12), and moves the count with it. A staging set
   has its own of both until the swap. A cap (INV-8) is that count corrected by the records of the type that
   entries not held draw, each compared as confirmed and as folded.
5. **A confirmed record is found by its key, its place and its parent.** The law walks no other reference of
   one: dependents and the write map (D-10) walk what is queued or journaled. A write map reads the journal by
   its range, since an act carries no key for the values it holds: a map is rare, and an answer is not.

**An outbox entry is two records.** What a gesture wrote changes only when the law rewrites it; where it stands
changes at each step.

- Its *writing* is what it wrote: the intent with its scope and gesture id, its stamp, the predictions, the
  texts it was edited from, a command's bound targets and what the server accepted.
- Its *standing* is where it is: its state, commit order, lineage, number and digest, its deadline, the seq
  and epoch of its answer, which of its scopes are covered, and the entry whose notice it rides as an orphan.

`OutboxEntry` is one entity. It gives a batch both halves, always, and keeps nothing of what it was read from. The
batch leaves out the half the store holds as it is (rule 1): the writing of an entry that moved a step, and both
of one a decision read and left alone. An entry moved into another replica at a sign-in has other keys, so both of
its halves are written there. So no decision chooses a half, or remembers which steps rewrite one. One decision
creates the pair and one deletes it, by the one range their keys share, each in one transaction.

So a half without the other is a damaged store, and it is `Corrupt` (§8) to the reading that meets it. The keys
that find an entry by what it wrote (a scope, a record it names, its gesture, a place in a list) stand on its
writing, and those that find it by where it stands (its state in commit order, its deadline) on its standing:

- a view, of a scope or of records named, meets writings and finds a standing missing. An entry whose writing
  is lost it does not meet, and it answers without that entry;
- a reading by state or by deadline meets standings and finds a writing missing;
- a reading of the whole queue meets every body and finds either. The set of a bound replica answers
  `Corrupt`; `device`, the proof's reading of a store as it is, answers the store with the lone half among the
  bodies it kept as stored (below).

No search key stands on the standing for the first case: the two are written together, and a store that lost
one body is not made whole by a key on the other. A body in the queue's table under a key that is neither half
of an entry is `Corrupt` to every reading that meets it.

**A queued write under another registry.** A store may hold what another registry wrote (engine.md §2.4, §7.6): a
newer tab's under an older leader, or an older build's after an update. So an entry's deltas, guards and command,
and a notice's, are read by the wire's shape (engine.md §9.1) and kept as they came: a type, a field, a rank or a
command the registry does not declare is pushed as it was committed, as a confirmed row of an undeclared type is
kept. Search keys come from what the registry declares, and so does what a view draws (§6.2).

**No entity is read from a body alone.** Every entity leaves a store by `Entity::read`, which the trait
provides and no entity writes: it holds each key against its table first, then decodes, then holds the keys read
against `keys`, the keys the decoded entity is written under. `Table::key_parts` says what stands in each place of a
table's keys (a handle, a scope, a whole number or a text) and how many places there are, in one exhaustive
`match`, so a table added to the layout says its keys or the crate does not build; and a decoder takes a
`Bodies`, which only `read` makes, so a new entity cannot be decoded past it. A key with a part its table does
not write, with one too many or too few, or one that names another record than its body does, is no store of
this build, and the reading is `Corrupt` (§8). What a body does not say of its key cannot be held to it: a
device row's body is its value, a cursor's and a known scope's name no scope, a meta names no handle, a row's
names its type and id and not its row set, and an entry's standing names no entry. Moved among keys of its own
table such a body reads as the record its key names, and over every body of the corpora's devices put under
the next key of its table the test says, by table, which are refused and which are not (§9.3).

**A body its type does not read.** engine.md §2.5 says what follows from one by who else holds its table, and
that it is never guessed at, repaired or deleted alone. So a reading of a store refuses nothing but a key: one
its table does not write, or one that names another record than its body. A body its type does not read is kept
as `Unread`, the bytes as stored with the fault that
says why, in one list beside its replica's tables, and a put of it writes the same bytes again, found by the
gesture id its key names where it names one. What follows is a decision's (steps 4 and 5): the scope's reset or
`Corrupt`, each naming the body's table as the law names it. A row's is `Staging` where its scope's cursor record
names its row set as a boot's staging.

- **A notice is the exception the law makes** (engine.md §7.6). Its body is the law's form beside the position
  its store keeps for it, and a form its type does not read is a notice still: hidden and kept as it came,
  one of those the `notices` read counts as `unread`. So is one whose bytes do not parse, which no build wrote:
  it is kept under its key, counted, and left out of the canonical device, which has no form for it. Every
  other table's body is kept only as canonical text. A notice under a key its table does not write is no
  notice, and ends every reading of its store.
- **An Undo record is read as engine.md §7.8 has it.** A member a newer build adds at a level that paragraph
  names is passed over and goes when the record is next put. One inside a shape the wire or the engine API
  carries (a target, a receipt, a recipe, a reference, a result) makes the record one its type does not read,
  as a `version` other than 1 does.

**A store is keyed for one registry, and says which.** Places, parents, the records an entry touches, the kind
of a device row and the counts under a cap come from the registry, and a body kept without `card.ord` is in no
list after the update that declares it. So the store keeps the registry version its keys and counts were made for, beside the device's own
rows and, like a notice's position, outside the canonical device. It is a member of `DeviceMeta`'s body,
`keyedFor`, which the law's form of that record does not name, as `CursorRec` keeps its tallies beside its
cursor: no table is added for it. Whatever makes a store's first record writes it: `seedDevice`, and the first
launch of `engineStart` (step 5's S).

- **Engine start compares it with its own** (step 5's K, which stands). Where they differ, up or down, it reads the
  bodies whose keys or counts come from the registry, which are the confirmed rows with their cursors' tallies, the
  queue's writings and the device rows, and puts them again, in slices: 1,000 rows, 100 entries or 16 device rows a
  turn, since one of those may be a photo. A put of a body the slice already holds is written all the same
  (`Batch::put_again`), since the slice does not say which keys the store finds it by. The first turn takes the mark
  away and the last writes this registry's, so a store keyed in part is keyed for nobody: whichever build starts over
  it next begins again, the one that keyed it before included. No list or cap is answered before it is done. A row the
  registry does not read is in no list and counts for nothing until its scope's reset. A confirmed row
  or a device row whose bytes are no record is kept as it stands, without the keys that would list it, and the start
  goes on (§8). An entry that does not decode answers `Corrupt` as anywhere, and leaves the mark to the build that
  does read it.
- **Bodies do not change,** so nothing is pulled again and nothing queued offline is lost. This is what a phone
  does on a store of the layout it knows whose keys a build with another registry made (engine.md §7.8
  Downgrades), and it refuses nobody.
- **Another form of the keys is no reason to key again, so it must be read beside the old one.** The mark tells
  registries apart and not the words the engine finds a body by. Every key of an entry that takes another word is
  written anew at a random place: three years of sets that were never sent took 3 s on an M-series Mac, and six years
  7.6 s, while the references alone were moved. So the records an entry draws kept the word that once stood for all it
  touches, `touched`, and only what it refers to got one of its own, `referred`. In a store from before, a reader finds
  the entries that refer to a record among those that draw it, and passes them over as it always did. The entries
  written since stand beside them.
- **On the web two builds may hold one store open at once,** and the mark alone would have them undo each other.
  There the IndexedDB version rises with the registry as with the layout, and `versionchange` closes the older tab,
  as engine.md §7.8 does it today for a new store version (step 9). The law's sentence that the registry version
  keys none changes with step 12, where §7.8's line on the store changes.

**A store of a newer layout is refused.** `Replica::layout` is the store's version in every host. A build that
finds a greater one than its own opens nothing, changes nothing and says that the saved work needs the newer
app: a body half understood is worse than a store that asks for the newer app. So a newer build that adds a
member an older one would not read raises the layout. The exception is engine.md §7.8's Downgrades: a record
that never leaves the device and carries no version, which is a projection, a clock reading and an offset
sample, gains only keys an older build passes over, and that build drops them when it next writes the record.
On the web the upgrade already shuts an older bundle out (engine.md §7.8). On Android the case is a developer's
own, since Google Play gives a phone no older version than it has (android.md §7.2). The mark of the registry
is another thing: it refuses nobody. A device row's search key by its kind came with step 5's readers and left
the layout at 1: no product has a store yet, so no store holds a device row without it.

The canonical device (the corpus's `DeviceJson`) is the bodies, without search keys and counts, and with each
entry's halves joined, so the corpus sees one entry. It names each record once. A seed puts all a device holds
and a store keeps one record under a key, so a device that names two under one key, whichever table's and
whether or not its type reads them, is refused where it is read, by the table and the later one's place: a
vector that named a record twice would otherwise be seeded as less than it says.

### §6.2 The web's observation

When a turn's outcome is adopted the host publishes the decision's `change`: to its own observers, and to the
other tabs as engine.md §7.8's `changed`. Each observation of a scope asks `read` for the record ids the
change names and replaces those records in its lists, so an unchanged record keeps its object and React
keeps its node. `read` answers each record with the place it takes in the scope's order, as a text that
orders by plain comparison, so the lists insert and remove without knowing the order's rule. A first read of
a large scope is read in key ranges, one bounded call each.

Overlay folding, visibility and counts (engine.md §7.6) move from `observation.js` into `views/`. The lists
and their identity stay in the host.

**A view as it is built** (step 3c) is the corpus's `view` step: a scope whole, drawn or stored, with no place
and no record asked by its id, which come with this observation (step 9). It reads the active replica from the
store, since the law names it by the replicas' states (engine.md §7.12) and no record holds it, in three rounds:
every replica's meta; then the scope's cursor by its key and the queue's writings for the scope by their search
key; then the rows of the cursor's row set and each writing's standing. The writings are the first range of
search keys a call lacks, answered as the list of what its walk met (§6.1), and the standings leave as one
selection of keys, each asked before any is read. With `binding` (§3.3), which arrives with step 4's `commit`,
the first round goes. A store of no active replica views nothing. A body the view meets that its type does not
read answers `Corrupt` with its table (§8), whichever table: what the host then does for a row the server holds
too, which the law pulls again (engine.md §2.5), is settled with the step that builds that reset.

**What a view is folded from** is a value of its own, `ViewSource`: the scope's rows and every entry that
writes in it, as those rounds bring them, read once, from which either view is folded. It is asked for the
rows of every type or of one (`ViewTypes`). One type's rows are one range of keys (§6.1), so nothing of
another type is loaded, and a view folded from them holds that type's records as the whole view holds them:
a record is joined with the deltas of its own name alone, and a delta of another type is left out, since its
confirmed row was not read. It is the reading a product's function wants when it asks for every record of a
type (§10). The subscription set reads its governing type so (§3.7).

**What a gesture is diffed against** is one value as well, `Records`: the records of a source as they are
drawn, as they are stored and as their rows confirmed them, made once from the source and the queue. A change
is diffed against the drawn record, a guard stands at the stored one, and a text is based on the confirmed one
(engine.md §7.1). A commit makes one for the records its gesture names and a second for the record that
governs its tree. The diff reads the value and never makes a view, so it knows nothing of the queue: an act,
whose later segments are diffed against its tentative copy (engine.md §7.1), is another maker of the same
value.

**What a pending write draws** is what the registry declares of it (engine.md §7.6): a field, a text or a rank
it does not declare is kept for the push and drawn nowhere, and likewise a `life` on a type without one, a `born`
on a type that has none, a predicted serial under a name that is no serial, and the whole delta of a type the
registry does not declare. A confirmed row keeps what it came with. engine.md names the fields, the texts and
the ranks today; its §7.6 takes the rest over, and its §7.1 that no commit writes a `born` on such a type,
after iPhone 1.0, in one change with every client that reads them. Until their vectors come a unit test of
`views/view.rs` is the proof.

### §6.3 The kit's values

Before step 11 of §12, 63 files of `web/src` outside `platform/sync` imported 15 modules of the reference,
12.8 KB compressed: the domain kit and the products' own code, for `jcs`, the registry's declarations, `rows`,
`derive`, `values`, `stamp`, `fracindex`, `diff3` and a few more. Three of the 63 named no reference, only a
file of the engine's that re-exported it. Production code MUST NOT import the oracle, or the web keeps a second
engine's parts that nothing but itself checks.

**The kit owns its values.** What product code computes on a record without the store (a canonical
comparison, a record's key, a seeded id, a text's three-way merge, what a registry declares) is a layer of the
kit, `web/src/platform/domain-kit/core/`: files under the reference's names that import only each other. The kit's
own `values.js` rounds to a quantum and measures a text. The layer claims the corpus files of its functions
(`jcs/values`, `stamp/*`, `identity/seeded`, `fracindex/*`, `text/diff3`), as `sync_core` and the reference do.
What product code asked the reference about the store goes to `read` instead (§3.6). A call into the module for
each small value is the boundary of X-4.

`web/test/domain-layering.test.js` enforces it in the source: no file outside `platform/sync` names the
reference, a typedef's import counted, and `platform/sync` hands on one name of it, `CommitError`, which its own
writes throw. From step 12 `check-sync-browser.mjs` enforces it in the bundle, which then holds no file of
`packages/api-contract/sync/reference`. The iPhone's kit names `SyncCore` in the same way, and the same rule
answers it when that host is built.

## §7 Types and how they cross

### §7.1 Types

Inside Rust a decision works on the domain's types and never on JSON passing through. A body is decoded once
into its entity (`OutboxEntry`, `ReplicaMeta`, `ConfirmedRow`, …, one for each table of engine.md §2.5, with
private fields and one stored form, an outbox entry's being two records) and encoded once on the way out. The
only `Json` a decision touches is a field's value, which is JSON by law. Ids, keys, stamps and digests are
`sync_core`'s newtypes, and matches are exhaustive, as sync-server.md S-6 has it for the server.

On the web the host's side is typed by a handwritten `replica.d.ts` beside the module's loader, one type
for each request, query and answer, checked against the corpus, which uses every one.

### §7.2 Carriage: frames

A call and its outcome are each a list of byte strings, *frames*, and each list crosses as one byte string: every
frame behind its length, eight bytes, the greatest first. There is no count, no magic and no version, since a door
and its host are built together (§9.9).

**Frame 0 is JSON, and it names every other frame once, by its index.** A call's is read strictly, as a wire
record is: its members in any order, and none the door does not read. An outcome's is canonical. A host looks
inside frame 0 only. Every other frame is a key, a bound, a body, a selection or an answer, which a host stores,
compares bytewise or hands back, and never builds or reads.

| Frame 0 of | Members |
|---|---|
| a call | `request` (for `decide`) or `query` (for `read`): its name. `args`: its arguments (§3.3), with what its host gives where it reads it: `instance`, the frame of the instance, `moment`, `gestureIds`, a list of strings, `draws`, the frame of the random bytes, `ids`, `actors` and `forkGuards`, each a list of strings, and `keyedThrough`, the frame a start answered under that name. `slice`: each answered selection, `{"selection": s, "found": [{"key": k, "body": b}]}`, and under a range of search keys each record found with `"searchKey": k`, the search key it was met at |
| a `mint` | `kind`: `replica`, `actor`, `forkGuard` or `gesture`. `entropy`: the frame of random bytes |
| `minted` | `id`: an id is nothing a person wrote, so it rides in frame 0 |
| `decided` | `writes`, in order: a put, `{"write": "put", "table", "key": k, "body": b, "searchKeys": [k]}`, or a key set with `"write": "delete"`. `next`: `{"send": [f]}`, each the frame of a post as its channel carries it, with it `keepGuard`, the fork guard to keep a copy of, where a start made one the store's (§6), and `keyedThrough`, the frame of the key a start keyed its store through, where it has more to key (§6.1). `instance`: the frame of the instance to adopt, where the request changed the one it took or, as a start, made the first: a `commit` takes one and answers none. `events`, where the decision has any: each the frame of one, as the corpus has it. `answer`: a frame of canonical JSON, where the request answers one |
| `lacks` | `rows`: each a key set with `"selection": s`, and for a range its `direction` and, where it has one, its `limit`. `ids`, where every row is in and the call lacks an id its host mints: the kinds, as `mint` names them, each once for every id lacked. `draws`, where it lacks random bytes: how many it wants in all, a count |
| `refused` | `code` (§8). For `malformed`, its `reason`, a word of a closed list (`absent`, `no-born`, `twice`, `anchor`, `id`, `gesture-taken`, `nul`, `too-deep`, `clock`, `supersede-bound`, `supersede-gesture`), and `change`, the index of the change it stands at, where it stands at one |
| `corrupt` | `table` (§8) |
| `answered` | `answer`: a frame of canonical JSON, which a host parses where it wants an object |
| `unreadable` | `frame`, the `fault`'s word, one of `cut`, `missing`, `named-twice`, `unnamed`, `json`, `shape`, `key`, `stray`, `device` and `entropy`, and, for a fault of shape, its `place` (§8) |
| `stores` | `layout`, the store's version (§6.1), and `tables`, the name of each table |

A `decided` names `change` too, the frame of the canonical change (§3.4), where its decision moved anything
the active replica shows, and leaves it out where it moved nothing.

A *key set* is in the store's terms (§6.1): `{"by": "keys", "keys": [{"table", "key": k}]}`, each key once, or
`{"by": "keyRange", "table", "lower": k, "upper": k}`, or the same with `"by": "searchRange"` over the search keys.
A table is its name, and every `k`, `b` and `s` is the index of a frame.

**A host makes its stores before its first call.** `Door::stores` takes nothing, needs no registry and answers
one frame, held to the byte by a unit test of `door.rs`:

```text
{"layout":1,"outcome":"stores","tables":["DeviceMeta","ReplicaMeta","ConfirmedRow","SpentId","CursorRec",
 "KnownScope","OutboxEntry","Notice","DeviceRow","ReversibleAct","InverseRequest","CancellationReceipt"]}
```

A host opens its database at `layout` and makes one store for each name, each keyed by a key's bytes with the
one index over its records' search keys (§6.1); a SQLite host makes its one keyed table and its side table, and
keeps `layout` as that store's version. These are the names every `table` of a key set and of a write carries.
A store of a greater layout than the door answers is refused by the host that opens it (§6.1).

**A query's arguments are its corpus step's** (§3.7). `device` takes none. `view` takes `scope` and `withHeld`,
as the corpus's `view` step does, and its answer is `{"records": […], "visible": [[t, id], …]}`: every record
of the scope as a row carries it, with each text plain and nothing of its place in the scope, and the name of
each record the view shows. A cap's count is the number of those names of its type. With `names`, a list of
`[t, id]` that says each once, it answers those records alone, in the same form, and loads no other.
`subscriptions` takes `instance` and answers the names of the set's scopes, in its order. `binding` takes none
and answers `{"handle": …, "account": …}`, without `account` for a replica nobody is signed in to, or `null`
in a store of no active replica. `head` takes that answer back as `binding`, the clocks as `moment`
(`{"wall", "mono", "boot"}`) and `instance`, and answers `{"actor", "binding", "now", "replica"}`; refused, it
answers `{"code": …, "outcome": "refused"}` as a decision does. Of the requests, `subscribe` takes `scope` and
`instance`, and answers `"gone"` or nothing. `engineStart` takes the step's `backupGuard`, a fork guard, `null`
or no such member, and `present`, a boolean it is always told; of what its host gives it takes `actors`, `ids`,
`forkGuards` and `keyedThrough`; and it answers `{"actor", "reidentified"}`, with `pendingSignIn` where the store
holds one. `beginSignIn` takes an `account` and answers nothing, `askSignIn` `holdsRecords`, and `standing` no argument.
`signIn` takes the step's `account` or `session`, `holdsRecords`, `decisions`, `counted` and `asks`,
`signOut` its `holder`, `choice`, `counted`, `cleanup` and `knownSession`, each with `ids`, and `discardUnsent` its
`replica`; `beginSignOut` takes `holder`, `online` and `moment`, `flushSignOut` a `moment`, `cancelSignOut` a `holder`,
`clearCleanup` a `token`, `hearSession` a `read` and `since`, and `endSession` a `session`. Each answers what the
corpus's step returns, and `cleanupOwed` `{"account", "token"}` or `null`. A decision's words of telemetry follow its
events, a frame each.
`commit` takes the step's `scope`, `changes` and `opts`, the
`binding` as it was answered, and `instance`, `moment` and `gestureIds`; it answers `{"localIds", "retired",
"stamp"}`, with `"superseded"` where it superseded any gesture, or `{"refused": code}` for the law's local
refusal. Of a change and of `opts` it reads the members
this build has built, and any other is a fault of shape at its place, so nothing a product says is passed over.

**The instance is one opaque frame.** It is named by `instance` in a call's `args` and in `decided`. A host keeps
the frame in memory, hands it back and never reads it. It has no version because no host may store it: it does
not outlive its page (§4), and a door and its host are built together (§9.9). A frame that is no instance as
this build answers one is a fault of its frame, `json`, or `shape` with the place `instance`, and never a fresh
instance in silence: a host that lost its instance has a fault to report. An instance that bears the server's
actor is none (§4). `engineStart` answers the first instance (step 5's S). For a second tab the proof's host of
bytes takes the frame of `Instance::new(actor)` from the library, until step 12 says how a later tab gets its
own (§4). `prepare` has no frame yet: it gets one with the first host that calls it through the door (step 9).

**What a host gives beside the arguments is one value.** `instance`, `moment`, `gestureIds`, `draws`, `ids`,
`actors` and `forkGuards` are the host's and no step's: they ride among a call's `args`, where the door takes
them out, so that the arguments left are those of the corpus's step. A request or a query is found by its name
alone, and takes from that value what it reads. One it reads and was not handed is a fault of shape at that
member's place, `args.instance`, `args.moment` or `args.gestureIds`, and so is one it was handed and does not
read: the door refuses what nobody took, at the place of the member that was left, so a host cannot hand a call
something that is passed by unread. A member of the wrong form is a fault of the same place, or of its own frame
for the instance: an actor that is the server's, a second actor or a second fork guard for a start, which takes
one of each at most, an id that is no replica's. A list of ids that a start may lack is no fault when it is
absent: the start names what it lacks (§3.4).

**The door keeps nothing between two calls.** A `Lacks` gives each selection twice: as the key set its host asks
the store for, and as a frame only Rust reads, the selection by its parts. The host hands that frame back with
what the store found, beside every answer of the rounds before, in any order. A selection that comes back
without its answer is lacked again, so a host that drops one ends where a round names nothing new (§3.5).
What comes back with a selection is held against it: a record that it could not have found is `unreadable` as
`stray`, at the frame of the key it was met at. That is a key outside its keys or its range; under a range of
keys, a key that does not follow the one before it in the walk's direction, so a host hands a walk's records
back in the order its store gave them; a key a second time; a record past its limit. Under a range of search
keys each record comes with the frame of the search key the index met it at, as the index gave it, and that key
is held as a range's is: one the range does not hold, an entry that does not follow the one before it, and an
entry past the limit are `stray` at the search key's frame, and bytes that are no search key of the record's
table are `key` there. A record met at two search keys comes twice, each time with a frame for its key, its
body and its search key, since frame 0 names a frame once (§3.5, §6.1).

```text
decide ←  00 00 00 00 00 00 00 45
          {"args":{"device":{"replicas":[]}},"request":"seedDevice","slice":[]}

       →  frame 0   {"outcome":"lacks","rows":[{"by":"keyRange","direction":"ascending","limit":1,
                     "lower":2,"selection":1,"table":"DeviceMeta","upper":3}, … one for each table]}
          frame 1   {"by":"keyRange","direction":"ascending","limit":1,"table":"DeviceMeta","within":[]}
          frame 2   01                      the least bytes of a key of table 1
          frame 3   01 FF                   the bytes past every key of table 1
          … 37 frames in all, three for each of the twelve tables

decide ←  frame 0   {"args":{"device":{"replicas":[]}},"request":"seedDevice","slice":[
                     {"found":[],"selection":1}, … ,{"found":[],"selection":12}]}
          frames 1–12, the twelve selections as they came

       →  00 00 00 00 00 00 00 79
          {"next":{"send":[]},"outcome":"decided","writes":[{"body":2,"key":1,"searchKeys":[],"table":"DeviceMeta",
           "write":"put"}]}
          00 00 00 00 00 00 00 01   01
          00 00 00 00 00 00 00 0E   {"keyedFor":6}
```

That is a device of no replica, seeded into a store that holds nothing: the first evaluation lacks the first
record of each table, the store finds none, and the second writes the device's one record under the key `01`,
which says the registry version the store's keys are made for and nothing else (§6.1). A unit test of `door.rs`
holds the first call, what it lacks and the last outcome to the byte.

```text
decide ←  frame 0   {"args":{"backupGuard":null,"present":true},"request":"engineStart","slice":[
                     {"found":[],"selection":1},{"found":[],"selection":2}]}
          frames 1–2  the selections of every replica's meta and of the store's record, as the first round
                      lacked them

       →  frame 0   {"ids":["actor","replica","forkGuard"],"outcome":"lacks","rows":[]}

decide ←  frame 0   {"args":{"actors":["r_cccccccccccc"],"backupGuard":null,
                     "forkGuards":["fg_000000000000000000000000000000f1"],
                     "ids":["rp_000000000000000000000000000000c1"],"present":true},"request":"engineStart",
                     "slice":[ … as before]}

       →  frame 0   {"answer":6,"instance":5,"next":{"keepGuard":"fg_000000000000000000000000000000f1","send":[]},
                     "outcome":"decided","writes":[
                     {"body":2,"key":1,"searchKeys":[],"table":"DeviceMeta","write":"put"},
                     {"body":4,"key":3,"searchKeys":[],"table":"ReplicaMeta","write":"put"}]}
          frame 2   {"forkGuard":"fg_000000000000000000000000000000f1","keyedFor":6}
          frame 4   the first replica's record: nobody's, numbered from one, its clock at zero
          frame 5   {"actor":"r_cccccccccccc","open":{"held":[],"peers":[]},"presence":{"present":true}}
          frame 6   {"actor":"r_cccccccccccc","reidentified":false}
```

That is the first launch of a phone whose copy of the guard is missing, in its second and third rounds: the
store holds neither record, so the start names the three kinds it lacks at once, and with them writes the
store's record and nobody's replica, answers the first instance and names the guard to keep a copy of. A unit
test of `door.rs` holds the three rounds to the byte.

```text
decide ←  frame 0   {"args":{"instance":1,"scope":"tree/b_00000001"},"request":"subscribe","slice":[
                     {"found":[],"selection":2}]}
          frame 1   {"actor":"r_aaaaaaaaaaaa","open":{"held":[],"peers":[]},"presence":{"present":true}}
                    the instance, as the door last answered it
          frame 2   the selection of every replica's meta, as the first round lacked it

       →  frame 0   {"instance":2,"next":{"send":[1]},"outcome":"decided","writes":[]}
          frame 1   {"scopes":["tree/b_00000001"],"type":"scopes"}
          frame 2   {"actor":"r_aaaaaaaaaaaa","open":{"held":[{"holders":1,"scope":"tree/b_00000001"}],
                     "peers":[]},"presence":{"present":true}}
```

That is a tree opened in a store of no replica, in its second round: the holder is counted, nothing is written,
the tab tells the others what it holds, and the instance comes back as a frame to hand to the next call. A
unit test of `door.rs` holds both of its rounds whole.

- A body is the canonical JSON (RFC 8785) of its entity, as bytes. A confirmed row's body carries its
  hash, so a digest subtracts without hashing again, as sync-server.md R-3 has it for the server.
- A body goes from a store to Rust and from Rust to a store without passing through a host's JSON
  parser (C-6). A body that a host parsed and wrote again would no longer be the bytes Rust hashed.
- Rust decodes a body when a decision first reads it. A chunk of a pulled page is stored without its
  bodies being decoded in `decide` at all: the directory carries each row's key, seq and hash.
- What a screen needs as objects (a view's records, a notice, an answer) is `JSON.parse` of an answer
  frame, done by the host, for the records that changed.

The trial passed the same inputs and answers three ways (Appendix T). Bytes and text cost the same, and host
values read and built member by member twice as much, with seventeen more imports. Bytes are chosen over text
for C-6: they are what the store holds and what a response body is, on every platform, with no change of
encoding at the door.

Against the reference on objects in memory, a join through the door is about seven times slower and a row's
hash about twice as fast. Neither matters to a decision, which crosses the door once a round with a handful of
records; it rules out X-4.

**Measured natively:** an optimised build on an Apple-silicon laptop, the median of 301 calls. The web's
figures come with step 9. A round carries its call whole, arguments and slice, so a call of two rounds is read twice:
the seed below reads its 11 KB of arguments in the first round too, which takes 0.11 ms to say what it lacks.

| One call | In: frames, bytes | Out: frames, bytes | Time |
|---|---|---|---|
| The seed of the largest corpus device (23 records, 12 KB of keys and bodies), its second round | 13, 12.8 KB | 79, 16.2 KB | 0.22 ms |
| That device read back, the round that carries its bodies | 59, 14.1 KB | 2, 11.4 KB | 0.21 ms |
| A read over twelve answered selections with seven records, the median corpus device: what a commit's usual slice is taken to be until step 4 has a commit | 27, 2.9 KB | 2, 1.3 KB | 0.03 ms |
| A `lacks` of twelve rows, answered to a call of no slice | 1, 47 B | 37, 2.2 KB | 0.01 ms |

These were measured again with the door's mends, the door as merged beside the mended one in the same hour.
Holding every record to its key (§6.1) costs a read 6 %: the largest device is read back in 0.20 ms without it
and 0.21 ms with it, since an entity composes its keys again and encodes nothing. The figures this table first
held, 0.61, 0.53, 0.07 and 0.03 ms, were taken on a busier machine and are 2.6 times these throughout.

**What a room and Coach read,** over SQLite in a release build on an Apple-silicon laptop, at the median, in
milliseconds. The roadmap has 5,000 steps and 4,999 links, the log 6,000 sets in 240 workouts, all of them confirmed.

| Asked in one turn | Time |
|---|---|
| The whole roadmap: its records drawn; in their three forms; again, as the engine keeps it | 36; 38; 0.00 |
| Its steps; in their three forms; its links | 21; 23; 14 |
| One step by its name; 50 in one question; 50 in 50 questions | 0.04; 0.9; 1.7 |
| Room for one more step; a place below a step; the last step's place | 0.03; 0.09; 1.9 |
| Every workout; one workout's sets; those of ten in ten questions | 0.8; 0.15; 1.5 |
| Every set; in its three forms; the sets of one exercise, which no key finds | 29; 30; 30 |
| An act of 1, 5 and 25 new steps, each with an id minted, committed | 0.6; 3.4; 149 |
| The same, one step read after each | 0.8; 6.8; 435 |
| An act of 5 new steps, the whole roadmap read after each | 399 |
| An act of 1, 5 and 25 new sets, each with an id minted, committed | 0.4; 1.9; 53 |
| The same, the workout's sets read after each | 1.0; 9.7; 693 |

So a room reads a scope whole once and keeps it, and Coach reads by names or a workout at a time. An act that reads a
whole scope through itself pays for that scope each time. A phone is slower by a factor nobody has measured yet.

## §8 Failure

No panic takes a page down, and nothing a person wrote leaves through a failure.

| What happens | What the replica does | What the host does | Reported as |
|---|---|---|---|
| A call is refused: a store that is not writable, a binding that no longer stands, or a gesture that is malformed, which is one a person's act can lead to (a second tap on an id that is taken, a record the store has moved from under a screen, a drop below a record that is gone from its list, a label no id of its type's length can be made of, U+0000 in what was typed, a value too deep to store) | Answers `Refused` with a code. A malformed gesture's is `malformed`, with a reason of a closed list and the index of the change it stands at, which cross the door beside the code (§7.2), and nothing of what was typed. Writes nothing. A value is too deep where the delta that writes it nests past what a store holds (128 containers, `STORED_MAX_DEPTH`) less what the deepest form lays over a written delta, which is the five a notice lays over a dependent's (engine.md §7.1 step 7): so whatever a refusal later folds a written delta into is a form every client's store takes. A prediction for a scope of its own lies one container pair deeper there, inside its scope's group, and is held to two fewer. Depth is judged once no string holds U+0000, the gesture id's among them, and before the gesture takes an id. The count is the law's form's, so one gesture is taken or refused alike on every client; this store keeps a notice one container down, beside its position, in a body its own parser reads. Through the door such a value is `too-deep` as by the calls, until the frame that carries it nests past what the door's own parser reads (1,000 containers, `JSON_MAX_DEPTH`): there the call is `unreadable`, as frames the door cannot read are (below), which is the door's bound and no person's act through a screen. A device row a gesture puts is stored as it is written, so it is held to the 128 containers whole. | Aborts the transaction and gives the product the code, as today's `CommitError`. | One structured line: operation, product, door, the code, duration. Not an issue. |
| A commit answers the law's local refusal (engine.md §7.1) | Decides, with the refusal as its answer, and writes what the law says of it: nothing for `scope-dead` and for `cap`, which says the type and its cap (§3.4), and for `too-large` the notice that holds the gesture, with no entry, no device row and no clock. The notice follows its replica's last by the position the index holds for that one, whose body is not read: a last notice that does not decode hides itself (engine.md §7.6) and stops no gesture. | Applies the writes like any other, and gives the product the answer. | The same line, with the refusal as its outcome. |
| A gesture's arguments are not of the shape its registry reads: an op its type does not take, a field no client writes, a text that is none of its type's or stands beside a delete or a revive, an anchor on an op that is dropped nowhere or on a field that orders no list, a value for the field an anchor places, a label where its type derives no id or beside an id, a device row under a key no row of its product takes, a member this build does not read. An update that names the field a move of the same record places is refused here too, as said twice: the move writes that field, and the two are one change (engine.md §7.1 step 4) | Never decides: its reader refuses it, at the door as `unreadable` with the place (§7.2). | As for frames it packed wrongly: the product's code made that gesture, and no person's act did. One act of a person could make such a call, a text cut inside an emoji, which leaves half a surrogate pair: no Rust string holds one and the law calls such a body malformed (engine.md §9.1). So it never reaches the door: a host makes each text a person typed well-formed before it packs the call, every lone half becoming U+FFFD, and mends no id and no key so. | `sync-replica`, with the request's kind and the place. |
| A start finds the store's guard and its host's copy apart: the copy is missing or another, after a restore, a clone, or a process killed between a start's commit and the writing of the copy (§6) | Decides, as engine.md §7.11 says: every replica under a new id and a new guard, each sent entry ready again, and the active replica's new id told to whoever observes. Nothing is lost. | Mints what the start names, and writes its copy of the guard `next` names once the writes are in. | Nothing: it is a start like any other, and its answer says `reidentified`. |
| A host mints for a start what it does not take: a fork guard for a store that keeps its own, a replica id for one that did not fork | Takes none of it, and names no guard to keep (§3.4). | Drops them. It writes a copy only of a guard `next` names, so it never holds one the store does not. | Nothing. |
| A notice or a receipt does not decode | What engine.md §7.6 and §7.4 say. | Nothing of its own. | As the law says. |
| A confirmed row, a staged row, a spent id, a cursor or a `KnownScope` does not decode | The server gives them again. The call that read one answers `Forgets` with every scope it met one in, and writes nothing; `forget` then lets go of those scopes and `next` pulls them (engine.md §2.5). The queue is not touched. | Aborts the transaction, runs `forget` with what it was told as a turn of its own, and makes its call again, once. | `sync-undecodable`, one for each table met, with the table's name and nothing of the row. |
| A device row does not decode | Its value is its product's to read (engine.md §2.5), so it hides itself and nothing else: it is in no answer of `deviceRows` and asked of no hook, a sign-in moves it with the others and an Undo leaves it. A row that decodes takes its place: what its product writes there next, or at a sign-in the one the other side holds under its key. It counts as no work at a sign-out, since nothing can say what it held. | Nothing of its own. | Nothing: the law names no word for it. |
| An outbox entry, a meta row or a journal row does not decode, or a reading meets half an entry whose other half the store does not hold (§6.1 says which reading meets which) | Nothing else holds them: answers `Corrupt` with the table's name. Writes nothing. Each call answers so once it reads the record: a start that keys a store, a sign-in and a sign-out read the whole queue, and meet any entry; an ordinary start reads the held entries and those a fork sent, so it passes a damaged one that is ready, which stops the first call that reads it. **The sender** reads every held, sent and acked entry and the beginning of what is ready, so it stops at a damaged one when the queue comes to it: `push` sends nothing, neither past it nor before it, `pushResponse` takes no result, and what was sent stays sent. It is neither skipped nor refused into a notice, since nobody can say what it held, and a later gesture may rest on it. | Aborts the transaction, stops that store's engine and shows the status. It never drops the store by itself. What waits in the queue is not sent until a build reads the entry or a person gives the account's work up, so the status says that work on this device is not reaching the server. | The same. |
| The module traps (a panic compiles to an abort, which a host sees as `RuntimeError: unreachable`) | Nothing: it is gone. | The one wrapper that calls the module catches it, discards the module and builds a fresh one (about 1 ms). The turn fails as a transaction that did not commit: a gesture answers an error, the sender and the puller back off as for a hook that failed (engine.md §7.4). | `sync-replica`, a new operation, with the request's kind and the trap's stack, which holds function indices and no value. |
| A call panics in a host of the same process (a phone's, §5.4) | Nothing: the stack unwound. `Replica` is immutable, so it is as good as before. | Its one entry catches the panic. The transaction ends with its connection and nothing was adopted, so the instance stays the host's as it was, as after a trap. The turn fails as a transaction that did not commit. It opens its store again, and a second panic in a row stops that store's engine (§5.4). | `sync-replica`, with the request's kind and the panic's file and line. Never its message: C-8 cannot promise what a standard library's message quotes. |
| A `Lacks` names nothing new | — | As for a trap, but keeps the module. | `sync-replica`, with the request's kind. |
| A host lets a `prepare` in between two rounds of a decision, which §4's queue forbids | Nothing: each evaluation answers from the instance its call carried. | Loses what was prepared when it adopts the decision's instance: what a peer said it holds open is gone until that tab says it again. A test holds what breaking the queue costs. | Nothing: no call can see it. |
| The door cannot read a call's frames: the bytes end inside one, frame 0 is not the members it reads, a frame is named twice or by nothing, a key is no key, a selection is not one it wrote, an instance is not one it answered, a record came back with a selection that could not have found it, or out of its walk's order, or the random bytes of a `mint` ran out | Answers `unreadable` with the frame's index and the fault's word, of a closed list (§7.2). Evaluates nothing. | As for a `Lacks` that names nothing new: the host's own code packed those frames. | `sync-replica`, with the request's kind, the frame's index and the fault's word. |
| A decision passes `ROUNDS_ALARM` | — | Goes on. | `sync-replica`, once, with the kind and the count. |
| A product's hook or function throws | — | Aborts the transaction, as engine.md §7.4 says for a hook that throws. | `sync-hook`, as today. |
| The transaction does not commit (quota, a closed database) | — | Nothing was adopted. The host's handling of storage failures is unchanged. | `sync-storage`, as today. |

Four structural points:

- **A trapped module is never called again.** In the trial the same instance answered the next call after a
  trap, with whatever its memory then held. So the instance lives in a private field of the wrapper, which
  replaces it before it rethrows, and no other code can reach a module.
- **The library unwinds as well as it aborts.** The module is built with `panic = "abort"`, the native tests
  run with `"unwind"`, and a phone's host links the build that unwinds. Nothing in the library depends on which:
  it holds no lock and no state that a panic could leave half written (C-5), and a call takes the instance by
  reference, so the one a host holds is never a panicked call's.
- **A trap loses nothing.** By C-5 there is nothing in the module to lose. The host's instance value is
  the host's, and the transaction did not commit.
- **Content cannot reach a report.** Rust has no logger: the module's imports are three functions of the
  generator's own, and a build check holds the list to those. A telemetry event has no field for a person's
  text, only enums, counts and durations, and an engine's event holds ids and nothing else (§3.4). The door
  maps each error to its code by a match and formats none, and a build
  check reads off the module's unstripped twin that it holds no `Debug` text of the workspace's types. The twin
  is kept with the build, and a trap's stack is read against it.

## §9 The proof

The replica implements the engine for the client role (engine.md §11) when everything below passes in
CI. §9.1 to §9.5 run through the door, on bytes, natively, so the codec is proven by the same runs. They
prove the decisions and say nothing of a host's own code, which §9.6 to §9.9 prove.

The client-step runner takes its host as a parameter, and names in one table what each call is handed beside
its arguments, which a host hands and nothing else: a call the table gives too little or too much is found by
the call. A decision that lacks a gesture id is handed the corpus's next, `g1`, `g2` and so on, with the same
call again. A start is handed none of what its host mints at first, and then, with the same call again, the
next of the vector's `ids`, `actors` and `forkGuards` for each kind it names: a vector that lists too few
fails, and one that lists more than its starts take leaves the rest unread, as the reference does. The tab the
vector's later steps run in is the one its last start made, as the reference's runner follows a renewed actor.
What a vector answers names the events its decisions emitted, where there are any, as the corpus does. A throw
of the corpus is a request the
replica refuses or a call it cannot read, and a test holds which of the two each claimed vector's is, and why.
Its host is the runner's own port, a named trait in `sync_conformance`, which holds two over a store in memory:
one goes through the door, as the web does, and one through the calls themselves, as a phone does. So the two
forms of a call are held to each other by the corpus. A host with a store of its own implements the trait beside
that store, as `sync_replica_sqlite`'s tests do (§5.4). There is one ledger: a vector that is claimed is claimed
of every host the runner is handed, and one a host did not answer is as red as one it answered wrongly.

### §9.1 The corpus

`sync_conformance`'s ledger keeps one standing for every corpus file (sync-server.md §12.1). For a file
of client steps it keeps one for every vector, because a vector runs steps that different pull requests
build. The corpus has 100 files:

| Role | Files | Standing |
|---|---|---|
| all (30) | `constants.json`, `stamp/{order,codec}`, `hlc/{tick,observe}`, `jcs/values`, `join/{lww,ranked,fww,life,born,record}`, `derive/{slug,bounded}`, `identity/seeded`, `digest/{row,scope}`, `registry/{refusals,ids,references}`, `text/{tokens,script,diff3}` | Claimed once, by `sync_core`, which both halves link. Nothing new to claim. |
| | `protocol/{hello,push,pull,live,join,skew,whole}.jsonl` | The server runner's today. The replica adds the client runner (§9.2). |
| client (41) | `hlc/{offset,jump}`, `fracindex/{between,drop}`, `machine/{intent,replica}`, `view/{drawn,stored,declared}`, `commit/{acts,deltas,grouping,guards,ids,retire,supersede,throws}`, `hold/{release,undo}`, `undo/{journal,restore}`, `refusal/{base-unknown,fold,pull-faults,restamp,transport,server-wait,upgrade,undecodable}`, `write/{map,references,scoped-predictions,push-answers}`, `refs/traversal`, `lineage/{signin,signout,start,signout-session,session,binding}`, `pull/pages` | Claimed, every vector: `fracindex/*` by `sync_core`'s `order_key`, where the type lives; the rest by `sync_replica`. 31 of these files hold the 663 vectors of client steps, run by the client-step runner. |
| server (29) | `admit/*` (18), `identity/table`, `text/merge`, `envelope/{credentials,bodies,versions}`, `push/{serve,response-bound}`, `pull/{serve,hello}`, `live/death`, `machine/scope` | The server's. Not the replica's. |

Each product's corpus runs with that product's registry and no product code. Roadmap's and journal's
`client.json` are claimed. The products' `admit.json`, and journal's `hello.json` and `revisions.json`,
are the server's.

A vector is `pending` from the pull request that adds the ledger's client column until the one that
claims it (§12). `pending` is not a pass: a test holds its count, for the library's corpus and for each product's
`client.json`, so a claim changes a figure in the same change, and the gate of the whole replica is a ledger with
none. A file of steps that is claimed in part is `stepped`: the runner runs it, on every host, but for the
vectors a list beside the ledger names, each of which waits and counts as pending. A name on the list that its
file does not hold is a finding, and a vector off it that the runner cannot run fails.

### §9.2 The transcripts

A client runner for all seven transcripts, as the corpus README defines it: it builds each device, performs
the client actions, asserts that the replica sends exactly each `request`, feeds each `response` and frame, and
asserts the `end` line's devices and `ended` logs. A second run lets the Rust server in memory (`sync_memory`)
answer the Rust replica, so both sides of every line are asserted in one process.

### §9.3 Properties

engine.md §11.2's properties that are a client's, and the boundary's own:

- a decision is deterministic: the same call and slice answer the same bytes;
- a decision evaluated over a larger slice than it needs answers the same writes;
- every body round-trips through its entity to the same bytes;
- the order of two keys is the order of their bytes, a key's bytes begin every longer key that it begins, and a
  range's two bounds hold the keys its parts hold and no other (§6.1);
- under a range of search keys a store answers each entry of its index and a limit counts those: over every
  range a key or a search key of the corpora's devices lies in, asked whole, for its first one upwards and for
  its first two downwards, what a store of bytes met is the answer a store of parts gives, read as the door
  reads it, and the count says how many of those entries are a record met again (§6.1);
- the door answers every byte string: a call cut at any byte or with a bit flipped is answered with an outcome a
  host can read, and nothing is taken or kept by a number read from a frame (§7.2, §8);
- what the door leaves in a store of bytes is what the calls themselves leave, a host that hands its answers
  back in another order is answered the same, and one that hands the records of one selection back under
  another, or a range's records against its walk, is answered `unreadable`;
- no entity is read from a body alone: a record under a key its table does not write is `corrupt` whatever its
  body says, and over every device of the corpora each body in turn is put under the next key of its table,
  an entry's half under the next entry's key of that half, and the reading is counted by table and outcome.
  Where a body names its record it is `corrupt`; where it does not, the count says so and §6.1 says why;
- what a decision lacks by name leaves as one selection, however many keys it is, and the one answer to it
  tells of every one of them: 5,000 keys are one selection, and the next evaluation lacks none (§10);
- a record read by its name is the record its scope's whole view holds: over every device of the corpora and
  every scope it names, drawn and stored, each record alone, all of them at once, and a name the view holds no
  record of, through the calls and through the door. Reading it loads its row and the entries that name it or
  refer to it, and no other row or entry (§3.6);
- the device is read back from the stored bodies after every step, never from an entity in memory, so a part
  of an entry that changed and was not put is a wrong device;
- after every vector and every step of the fuzz, each question of §6.1 has one answer, found through the keys
  and found by the law's walk of the whole scope: the neighbours of an anchor, a parent's children, an
  entry's dependents, whether a gesture id is taken, the count under a cap;
- a record whose bytes a step left alone is not written again, either half of an entry among them, while one the
  step deleted before by its key or a range and put again is;
- a decision's rounds do not grow with its width: a commit of 1, 30 and 300 like changes takes the same
  number of rounds, and so does an answer of 1, 64 and 500 like results. The memory host counts each step's
  rounds and prints the most for each kind of request (§3.5);
- an engine's first start in a store that holds nothing leaves the device the law describes, on both hosts:
  nobody's replica, which writes at once, and the store's guard where its host keeps a copy. The next start
  takes an actor and nothing else, and changes the store only by the holds it releases (§3.7);
- a start that stopped after any of its writes, which a store that applies a decision whole never lets happen,
  is finished by the start made again, and ends where the whole start made twice ends: it costs what a process
  killed before its host saved the guard costs (§6), and no more. Over a first launch, a restored store of two
  replicas and a store that takes its first guard, on both hosts; the first two end as the whole start left
  them. A start tells of the active replica's new id only where it finds the replica under its old one;
- a store an older or a newer registry keyed holds, once a start over it is done, every record with the search
  keys and the counts of a store today's registry made; one whose start was cut after any of its turns is keyed for
  neither, and either build's next start ends in that build's own store. Over more rows, entries and device rows
  than a turn takes, through the calls and the door, and over a file with the process killed at each statement;
- two accounts and nobody take turns at one store, and what each made stands after every turn where its person
  left it, and nowhere once they gave it up. Over a file, with the process killed at each statement of each turn:
  the store stands between two turns, and the turns left end in the store the whole run leaves;
  Among the turns are a new id, a new epoch and a sign-in that is cancelled and made again, and the probe's hooks
  answer in each. A sign-out is run so too: heard, begun, flushed, cancelled, begun again, finished, its session
  ended and its cleanup cleared, over a file, with the page that holds it killed at each statement. The next page
  ends the dead one's by its name and finishes its own, or ends what the finished one owes, and the store ends the
  same wherever the page died;
- a record whose bytes are no record at all, found by its search key still: a device row and a confirmed row are kept
  byte for byte and out of every list, through a keying start, a sign-in and an Undo, and an entry stops each call
  that reads it with nothing written;
- a store that keeps a session remembers each id it lets go of, and one that keeps none writes none;
- an answer to a push is taken in turns of 16 results, and a process killed around the commit of any of them (and,
  once by hand, at each of the run's 852 statements) ends where the whole run ends, with the last push heard or lost
  on its way: a phone sends to a server that refuses,
  joins a record, calls its id forked twice and is restored twice, and the store, the notices, the device rows and
  what the server holds are the same each time;
- a product hears each result once over what the one before it left, wherever its process died;
- no first frame of an outcome, no error, event or telemetry of a push and its answers holds a word a person wrote,
  over answers that take, refuse, conflict and cannot be read (§9.8's canary, ahead of the fuzz);
- what a product answers of its device rows holds: work in a row is counted, pinned as it stood and never lost under
  a key both sides hold; a question carries no row of a kind its hook did not name; and an answer of what was not
  asked writes nothing;
- a product's function run again is given the same ids, and its act decides the same writes.

### §9.4 The JS reference as the oracle

The reference stays the oracle and the generator of the corpus. Once every client runs the replica it is the
only independent client, and a replica checked only against itself is the position the web is in today.

A differential, beside the server's (sync-server.md §12.2): a seeded generator makes client steps, and the
Rust server in memory answers the pushes and pulls. The JS reference's client, in a Node process spoken to in
JSON lines, and the Rust replica, through the door, are given the same steps, ids, draws and answers' bytes.
After every step their return values, canonical devices, `ended` logs and events are compared by JCS. A
difference is reported as its seed and its step.

**Run ahead of it for the sender** (step 6's B), by hand and not in CI: engine.md §11.3's simulator, the reference's
own, stops where a device is about to send, and from that device a session of up to three rounds is made over the
reference's server, with commits between them. Its answers are changed on the way: refused in part or whole, cut
short, reversed, for another account, of a new epoch, 400, 401, 409, 413, 500, 503, without an epoch, with odd
receipts; and the process ends after some results. 9,793 such
sessions, each through the calls, through the door and over a file, end as the reference's do but one: a process that
ends before the first result of an answer that holds none has not taken the epoch it named, and takes it from the next.

### §9.5 Replay fuzz

engine.md §11.3's simulator, in Rust: several replicas, each an in-memory host over the door, against the
Rust server in memory, with its fault list and a floor for each listed event (corpus README, Replay coverage).
A process death drops a host's instance value and whatever was not committed; a death between two chunks, two
settling slices or two result batches falls out of `next`, where each is its own `decide`. Two instances over
one store are two tabs. Any panic is a failure. It is the first runner of engine.md §11.2's property 9, since
its hosts load by rounds.

### §9.6 The web's loop

Everything above runs on the Rust host in memory, so a wrong loop, queue or adoption in the web's
JavaScript would pass it all. The web's host is proven on the built module, over IndexedDB on disk, in
Chromium and WebKit.

- One decision of many rounds, with loads, with none and with a question, commits once, and its outcome
  is adopted once. One that throws, in its first round or a later one, writes and adopts nothing, and the
  next turn runs.
- A failure heard while a transaction is open: the commit and the backoff both stand (§4's queue).
- A product's function that reads outside the slice runs again and is given the same ids.
- A refused act leaves no row.
- Two real tabs on one store: each decision sees every commit before it, each tab has its own instance
  and actor, and a `changed` reaches the other's observation.
- One tab killed in the middle of a transaction, between two rounds and again after its writes were
  placed: the other tab finds the store as it was, and goes on.
- A trap in the middle of a transaction: aborted, the module replaced, the next call answered.
- A lost lock heard behind a queued push: nothing is sent. A leaving push goes ahead of queued chunks.
- Another tab's `changed`: `due` arms the hold it finds and puts no wake back.
- The store port alone: a range of keys and of search keys, with a limit, in both directions; for every table
  with a walk, the first one and the last one of a range of at least three, limit 1, in both directions, each
  held to the record, since no key tells a walk of one answered from the other end (§3.5); a walk of no limit
  held to every record of its range, since a port that drops one is read as a range without it: the door holds
  what comes back to its selection and cannot miss what does not; a record with many
  search keys in one range, met at each with the search key it stands at, and a limit that counts each; absent
  keys; a second put, which leaves no search key of the first; a delete of keys, of a range of keys and of a
  range of search keys, each whole.
- After a cleanup no row belongs to a scope no replica holds: what a person read of a tree or an account they
  have left does not stay on the device.

**A phone's host** is proven in Rust, over files on disk, by the tests of `sync_replica_sqlite` (§5.4):

- Over every device of the three corpora, each scope opened and each query is answered as the host in memory
  answers it and in as many rounds, the queries through a second connection that only reads.
- The store port alone is held to the store in memory over random stores and random selections: every record the
  corpus holds, rows that share a place and texts whose bytes order otherwise than their characters, put,
  put again and deleted in random batches, and after each batch every table whole and twenty selections drawn
  over each kind, limit and direction.
- A photo is not read for its neighbours' sake: with each page it spills into pointed past the file's end, the
  records before it and behind it are found from both ends, and only a walk that takes the photo fails.
- What was removed, a photo among it, is searched for in the bytes of the file and of the log.
- A turn that ends in the middle of its writes, or in its commit, leaves the store as it was, and the next one runs. No
  second writer begins while one writes, and a reader holds the one state it began with.
- A closed file of another layout, of another program or of no database is left as it was, byte for byte.
- A process is killed at each statement of a turn that adds records, writes a photo of 6 MB over another and
  deletes a device row, and once more after its commit. The store then holds, body for body and search key for
  search key, what it held before, or after the commit what the turn left; most of the photo stood in the log
  before that, and is no part of it. The next process writes the same gesture whole.
- A file that is deleted or emptied under an engine is not made again by its next opening, and an engine that is
  dropped leaves no log behind.
- Two threads write through one engine and a third reads. Each gesture is met whole or not at all, no reading goes
  back, and no turn's instance is lost. While a turn is stopped as it commits, and until its instance is adopted,
  no other takes one. While a turn is held open in its middle no other begins, and readings answer.
- Calls of the system fail under the log. A disk without room cuts a turn of five pages every 500 bytes, its last
  page and the mark among them: each time the turn is said to be not written, the files as a death would leave
  them do not hold it, and the same engine goes on. A sync fails, once or for good: the turn is said to be
  unsettled, and the next opening shows it, as the files left by a death do, with the stopped engine still there and
  with a reading that ran beside the turn. So it is where the log of a large turn outgrows its index. A gesture that
  found no room, and one whose sync failed, are each followed by the death of their process: the first is gone and
  the second stands.
- The power goes. The disk of these tests keeps apart what of the log has reached it: a sync that fails brings
  nothing there, and no later one does either, unless it is written again. A sync fails, the next opening shows the
  turn, nine more are answered, and the power goes: all ten stand, an engine's gestures and the phone's entries alike.
  A process is killed at the sync itself: the turn is gone if the power goes before the next opening, and stands if it
  goes after. One opening finds no room to write the log again and the sync of another fails: neither opens the file,
  and where the power goes three pages into whatever the store is then given, no turn stands by half and the file is
  sound. The opening after them goes on. An opening waits for the turn that runs, and a file of another layout keeps
  its log.
- A turn whose commit fails after every write is in leaves the instance as it was. So does one that panics, at the
  minting of its id, inside its transaction: the next opens the store again and goes on, and two in a row stop the
  engine, as a body that does not decode does. So does a damaged file, met by a turn, by a reading, or as it is opened
  again; one that is full or busy, or that did not open, stops nothing. Readings that panic in a row close their own
  connections and stop nothing either.
- Of the phone's entries: a process killed at each statement of a write of six leaves all of it or none. Two threads
  that add under the same next keys, beside a third that takes from the front, lose and double none of 600. What was
  replaced, deleted, or refused with its write stands in neither file once the log is emptied.

Only the calls that write the store, its log and the log's index, and those that sync the log, are made to fail
there. What a read that fails in the middle of a turn, or a file that cannot be locked, leaves behind rests on
SQLite's own proof and is not shown by this one. Nor is a real phone that loses its power: the disk of the tests
forgets what a sync failed for and keeps what it answered for, and §5.4 says of which disks that is true.

### §9.7 The web's suite as acceptance

`web/test/platform/sync` is 20 test files and 388 tests, and it is the acceptance test for §11: it MUST
pass against the Rust-backed engine with its assertions unchanged. It could not while it read the engine's
memory in about 450 places, wrote it in about 90, and replaced a method of the engine in about 90. So it
moves in two steps:

1. Before the swap the suite stops touching the engine's memory:
   - it **reads** state through one helper that answers the canonical device;
   - it **seeds** state through one helper that takes a canonical device, before the engine starts;
   - it **injects faults at the host's ports**, each a fake given to the engine's constructor: the transport,
     the store (a transaction that aborts, a death before a commit), the timers and the clocks, entropy, a
     product's hooks, the live channel, leadership and the page's lifecycle. No test replaces a method;
   - it **drives** the engine through the same ports, as a browser and a server do: time passes until nothing
     is due and no transaction is open, the page hides, a frame lands, an answer comes late. No test calls a
     step of the engine. The **face** holds it to that: a test holds an engine that answers only the names
     the app asks of one, a list the suite checks against the app's source.

   The helpers open the store themselves, beside whatever engine keeps it, and the suite stays green. The
   tests of a mechanism that goes away stand in one file, the only one that opens an engine without its face.
2. In the swap the bodies of the four helpers in `device.js` change, and no assertion does: `readDevice` and
   `seedDevice` become `device` and `seedDevice`; `readRowsAtRest`, every pulled row the store still holds,
   reads the new layout; and `readClosure` reads the note of a closure where the shell keeps it (§11). One
   Chromium test plays a newer build by the constructor's `store`, which the swap has to play another way.

A test of a mechanism that goes away (the control records cached by revision, the write found by
comparing, the shared row generations) is deleted with it, and the swap's pull request names each deleted
test beside the test of §9.6 that replaces it.

After the swap `corpus.test.js` runs the client corpus through the built module in Node, and
`fuzz/runtime.test.js` keeps a reference device beside the engine and compares the two after every step.

### §9.8 Privacy

A canary run: the replay fuzz with a marker string in every field value, every note and every id a
person could type. No event, no refusal, no `Corrupt` and no frame 0 of an outcome may contain the marker: an
answer is a frame of its own (§7.2). It is a test of C-8 and runs with the fuzz.

**What a host may log of the library.** An error's `Display` is written for a log: `DeviceError`, `BodyError`,
`KeyError`, `AnswerError` and `FrameError` say a table, a place by its position, a count and this library's own
words, and hold no text they were handed. A device refused for its active replica names that replica by its
place in the device's list, and one refused for a digest names the cursor by its place; a body that is not
JSON names the byte, and a record its type refuses names no member, since a damaged body words its members
itself. Unit tests of `errors.rs` hold each to its text over inputs that carry a person's words. **A host never
logs a library type by `Debug`.** A `Body` prints its key and how many bytes it holds, and `Frames` how long each
frame is, so a slice, an answered selection and a held write, which hold bodies, print no body either. But a key
holds ids, and an id a person could type is one; and an entity, a call and an answer print what they hold, which
tests need, so a device's `Debug` is a person's words. The rule is the guard, and the types only make a slip
smaller. `check-dependencies.sh` holds what each host in Rust ships to it (§5.4), as the module's twin is checked
for the web (§9.9). SQLite words its own errors and may quote what it stumbled over, so a phone's host keeps the
code of one and none of its message.

### §9.9 The built module

Checked on the built `.wasm` in CI: its imports are exactly the allowed three; its compressed size is
within §10; its unstripped twin holds no `Debug` text of the workspace's types and no text merge; a
deliberate trap is caught, the module replaced and the next call answered; the client corpus passes
through it in Node, seeded by `seedDevice` and read by `device`.

## §10 Budgets

Measured on the trial module, which holds `sync_core` and none of the replica's decisions. The size is the
exception: since the commit's first piece it is measured on the library itself, built as the module will be,
and it is a projection until step 9 of §12 builds the module.

| What | Today's JS engine | The trial | Budget for the replica | Gate |
|---|---|---|---|---|
| Compressed size (brotli 11), stripped | 65.7 KB for the whole engine bundle | 117.7 KB for the core as the module ships it, and 2.6 KB of glue | **400 KB**. 560.0 KB measured with step 7b, which is past it; about 650 KB projected for the whole (below). | The built module's size, in CI. The owner has the projection, and decides at step 9 with the built module's figure (Q-1). Nothing stops before it: the phone needs the library whatever the web's answer. |
| Raw size | 236 KB minified | 332 KB | Within the offline shell's precache budget, of which it will take about a quarter | `offlineShell.js`'s own check. |
| Load: fetch from cache, compile, start, read the registries, first call | 4.3–5.1 ms to import the bundle; 5.7–5.9 ms at 4× CPU throttle | 5.0–7.7 ms; 16.3–17.5 ms at 4× | **40 ms at 4×**, and never before first paint: the module is fetched beside the store's opening | The Chromium script of Appendix T, in CI, on the built module. |
| A gesture in the largest scope, from the call to `oncomplete`: a create among 10,000 nodes and 10,766 edges | 29 ms for the reference's commit alone, in memory; 124 ms at 4×; 60 ms in WebKit | 0.5 ms for six keys read and one written durably; 2.8 ms at 4× | **8 ms** median and **30 ms at 4×**; until the swap, never more than the JS engine's in the same run | A browser script on the built module with the product's own function, in Chromium and WebKit, in CI. |
| A decision for one gesture (a commit of up to ten changes), Rust's time over all its rounds | Not measured apart from its transaction | 4–5 µs for each record that crosses | **200 µs** median | `sync_conformance`'s latencies, natively, and the Node script on the module. |
| A pulled row: decode, hash, store | 5.5–6.6 µs a row to hash | 2.8–3.5 µs a row | **5 µs** a row; a chunk holds the writer within the writer rule (engine.md §2.5) | The same, and `benchmark-pull-chunks.mjs` on the swap. |
| A first pull of the roadmap's largest scope, the store's work alone: 20,766 rows, 10,000 search keys | 0.70 s in Chromium, 0.90 s in WebKit | 1.02 s and 1.52 s with every reference keyed, 31,532 keys; not measured with places alone | **Twice today's** in the same run | `benchmark-pull-chunks.mjs` on the built module, in both browsers. |
| The same for gym's: 10,000 sets, each with its session's key | 0.33 s and 0.37 s | 0.41 s and 0.56 s | **Twice today's** in the same run | The same. |
| A view's record, from the store to an object | 3.5 µs: 62 ms to load the largest scope's 20,766 rows as objects and 11 ms to fold them | 7 µs: 97 ms to load them as bytes, 30 ms for Rust to parse them, 25 ms for `JSON.parse` | **10 µs** a record; a first read in slices of 16 ms or less | The same, and `benchmark-board.mjs` on the swap. |
| The module's memory | — | Not measured | Pinned with the web's module, with `MODULE_MEMORY_MAX` (§4) | A first pull of the largest fixture. |

- **The size, measured.** With each piece of step 4 the library is built as the module will be (`opt-level =
  "s"`, fat LTO, one codegen unit, stripped, the door as plain exports without the 2.6 KB of glue) and
  compressed with brotli 11. It was 256.3 KB before a gesture was decided (`095d447a9`), 279.5 KB with the
  commit's first piece (`d27288205`), 284.0 KB with texts, device rows and the bound of a push (`e9de8b51b`),
  286.7 KB once that piece's review was mended (`051c01331`), where holding the confirmed rows by the name of
  their record cost 2.7 KB for 40 lines, and 308.5 KB with the ids, the places and the caps a gesture leaves to
  its scope. A tidy pass then took 2.0 KB out with no rule changed, to 306.5 KB: what the rows confirmed is the
  view's own fold over no entry, in place of a second map of them; what a decision lacked stands in the order
  it was first asked, with no sort back to it; and the ids a gesture's labels may not take are drawn as one
  view. The three pieces cost 23.2 KB for 1,350 lines outside tests, 7.2 KB for 553 and 21.8 KB for 1,006:
  17, 13 and 22 KB for each 1,000, and 18 over the three. Over all of it, the replica's 13,105 lines with what
  they draw from the core brought the module from the 100.7 KB of the registry's reader alone to its 306.5 KB:
  16 KB for each 1,000. Step 5's S, the engine's start, brought it to 313.7 KB. The module before it, built again
  by the same scripts, is 306.7 KB, so the start cost 7.1 KB for 742 lines outside tests: 10 KB for each
  1,000, on one small piece. Step 5's readers brought it to 325.4 KB, 11.7 KB for 1,392 lines: 6.0 for the 749
  that read by a name and by a key, 5.1 for the 522 that read a key's candidates, and 0.6 for what holds a
  reader to its registry where it is made. Step 5's N, a product's notices and their dismissal, brought it to
  328.3 KB: 2.9 KB for 299 lines. Step 5's U, the queue's two readers, brought it to 329.8 KB: 1.5 KB for 273
  lines. The first half of step 4's holds brought it to 352.8 KB. Built in the same sitting, the module before it
  is 331.3 KB, so the holds cost 21.5 KB for some 1,500 lines outside tests: 14 KB for each 1,000. Their second
  half, what a commit retires and supersedes, brought it to 358.9 KB: 6.2 KB. Judging a cap by the queue's index, and
  keys that are copied by sharing, brought it to 362.4 KB: 3.5 KB. The view a phone keeps is not in it. Step 5's I1, O1 and K, a sign-in, a
  sign-out and the keying of a store again, brought it to 391.3 KB. Built in the same sitting, the module before
  them is 367.0 KB, so they cost 24.3 KB for some 1,460 lines outside tests: 17 KB for each 1,000. Step 5's Q, I2
  and X, the questions, the journal at a sign-in, the new id and the new epoch, brought it to 424.5 KB: 33.2 KB for
  some 2,000 lines, 17 KB for each 1,000, spread over them with no one part that stands out. Its O2 and E, a sign-out's
  phases, the session and telemetry, brought it to 432.4 KB: 7.9 KB for some
  1,270 lines, 6 KB for each 1,000. That is past the budget. Step 6's A, the sender, brought it to 508.6 KB: 76.2 KB
  for some 4,800 lines, 16 KB for each 1,000. Its B, what a product adds, brought it to 538.8 KB: 30.2 KB for
  some 1,230 lines, 24 KB for each 1,000, the dearest rate so far. Step 5b, one account change over several stores,
  brought it to 541.9 KB. Step 7b, the act and the readers, brought it to 560.0 KB: 18 KB. Step 7's A, pulling, brought
  it to 602.5 KB: 42.5 KB. Its B, the live channel, brought it to 619.9 KB: 17 KB. The forgetting and the journal's
  part of an answer are unwritten.
- **The projection.** By the plan about 14,700 lines are still to write, 6,700 of step 4 and 8,000 of steps 5
  to 7b. At the replica's rate so far the whole module is about 540 KB, and at the rate of step 4's three
  pieces about 570: past the budget at either. One small piece is thin ground for a rate: the second stood at
  9 KB for each 1,000 before its review, and alone gave 420 KB for the whole before the third was measured.
  Step 6 passed both figures. What the reference still has that this library lacks, its puller, acts, journal and
  inverses, is some 1,800 lines, which at the 3.7 lines of Rust for each of its lines and 17 KB for each 1,000 so far
  is about 110 KB more: some 650 KB for the whole.
- **The first estimate was too low.** It gave 300–420 KB: the core's 332 KB raw, and for the replica 1.5 times
  its core by lines in Swift (9,023 to 6,020), 2.1 times by minified bytes in the JS bundle (101 KB to 49 KB),
  and 2.6 with a third of the web's own 84 KB, so 500–860 KB more code at the trial's ratio of 0.35. The
  library is 1,048 KB raw now, inside the 830–1,190 KB that estimate gave the whole, with more than half of
  the replica's lines still to write.
- **What it replaces:** about 42 KB of today's 65.7 KB, of which 12.8 KB stays as the kit's values (§6.3). So
  the web's sync engine grows about nine times in transfer size.
- **Levers, unused.** The registry's loader with its checks is 42 % of the trial's compressed size, and CI
  already makes those checks on every registry a build ships. But most are woven into the reader, so leaving
  them out needs a second form of a registry, trusted by the module: two forms of one fact, which waits for the
  gate to ask. `opt-level = "z"` is 5 % smaller and 30–60 % slower, and `wasm-opt -Oz` 1 % larger compressed.
  A single reader over a description of a form, in place of each form read and written member by member,
  would touch the two largest parts of the module, `replica::model` (65 KB compressed of the 306.5) and
  `core::declarations` (36 KB): it is a change of the design and no tidying, and waits for step 9's figure.
  With step 6 the standard library's sort is in the module 75 times, once for each kind of list that is collected into
  a map or a set or put in order: 296 KB raw and some 39 KB compressed, beside 59 KB for the maps' own code. No rule of
  the sender is there twice. Filling maps one entry at a time would take most of the sorts out.
  An object's members are put in order twice, by their bytes wherever they are collected into a map, which
  compiles the same sort once for each kind of list they come from (five copies, 20 KB raw), and by JCS in
  `Object::new`. Taking them there as they come would leave one copy, about 5 KB compressed, and changes a
  constructor of `sync_core` that the server and the services call. The two calls the proof alone makes,
  `seedDevice` and `device`, are in the module with the device's corpus form: 89 KB raw of its 988 KB of code,
  about 21 KB compressed, which a feature of the crate would leave out of a module no proof runs against.
- **A product's function is inside the gesture's gate.** One that looks for a record by a reference other
  than its parent, or asks for every record of a type, reads that type's rows inside the transaction: 26–36 ms
  to load 10,000 of gym's sets and 18–20 ms for Rust to parse them. The case to look at is the roadmap's edges
  of a node: the largest tree holds 10,766, and an edge names no parent. The gate runs each product's own
  functions, and step 9 says whether a further reference earns a key.
- **Two decisions are as wide as what they move: a stated limit.** In engine.md §2.5's own case, births beside
  one Delete of all 5,000, each batch of answers that moves a stamp in the Delete puts its writing again
  with 5,000 search keys. That holds the writer 0.8 s in WebKit and 48 ms in Chromium; the body alone, as today,
  13 and 7 ms. Its lever is a record of their own for those keys, since no stamp changes them. A sign-in that
  brings signed-out work into the account's dormant replica (engine.md §7.10) puts every row of the signed-out
  one again, under the other handle; its lever, moving the smaller replica, needs engine.md §7.12's leave.
  Neither is built.
- **What the sender holds the store for, turn by turn.** The app writes on the same store between two turns, so the
  longest is what counts. Measured by hand with `sending_costs.rs`, a release build over SQLite on a laptop that was
  building other things, a bound replica of 5,000 confirmed cards:

  | What | Turns | The longest | All |
  |---|---|---|---|
  | A push with 128 unsent entries, and with 6,000 | 1 | 3.5 ms, 3.2 ms | |
  | An answer that takes 64, the most one push carries, with 6,000 in the queue | 5 | 1.5 ms | 5.6 ms |
  | The same beside 2,000 entries answered before, that wait for their pull | 5 | 1.4 ms | 5.5 ms |
  | A push beside those 2,000 | 1 | 24 ms | |
  | An answer that takes 500, of a store seeded so | 33 | 12 to 15 ms | 160 to 190 ms |
  | A clock that ran ahead, with 6,000 unsent: every stamp after it is new | 2 | 290 ms | |
  | A server restored, with 6,000 unsent | 2 | 95 ms | |
  | A card refused that 5,999 later titles rest on, folded into one notice | 2 | 280 ms | |

  **A person's write asked for in the middle of an answer** waits for one turn. From the tap to its commit it took
  1.6 ms at worst beside an answer of 64 and 15.7 ms beside one of 500, in a lane that takes requests in the order they
  were asked. A phone five times slower stays under 16 ms for 64, which no push exceeds, and not for 500. Two threads
  that only fight for `Engine`'s lock waited up to 53 ms, several turns, since a lock is not fair: so the order is the
  host's to keep (§3.7 **Sending**).

  Three rows move the whole queue in one turn, since a queue half restamped or half folded is a state the law
  does not know. They come once in a long absence and are a stated limit: on a phone several times slower a gesture
  made in that moment may wait a second or more. The lever, unused, is a law that lets them stop midway. A push reads every answered
  entry for the births a join only guessed, 12 µs each: its lever is a search key for those alone.
- **What the puller holds the store for, turn by turn.** Measured by hand with `pulling_costs.rs`, a release build over
  SQLite on a laptop (M3 Pro, eleven cores) that was building other things, at a load of 12 to 38:

  | What | Turns | The longest | All |
  |---|---|---|---|
  | 20,000 rows over an empty scope | 315 | 3.4 to 4.5 ms | 0.31 s |
  | 20,000 rows read anew over as many, staged | 628 | 3.9 to 17 ms | 0.45 s |
  | 20,000 rows that moved, over as many | 315 | 3.6 to 14 ms | 0.36 to 0.5 s |
  | 2,000 answered entries a page covers | 65 | 5 ms | 0.13 s |
  | The `pull` that asks, beside a year of rows | 1 | 0.6 ms | |
  | A message of the live socket with 64 rows, the most it is taken with, over 20,000 | 1 | 2.3 ms at best, 5.7 at worst | |

  The 4 MB of the first answer are read off the store in 40 to 60 ms. A person's write beside a year of rows waited
  12 ms at worst over three runs, and took 0.3 ms alone at best.

  **The `pull` that asks** reads the subscription set, and so the boards and the queue. It asked the store for each
  tree's record in a round of its own, and decoded the boards' rows again in each. Step 7's B asks for all of them
  together. Before and after in one sitting, at a load of 24 to 30, the shortest of twenty in each of three runs:

  | Boards and unsent entries | Before | After |
  |---|---|---|
  | 50 and 100 | 2.2 to 3.0 ms | 1.1 to 1.2 ms |
  | 500 and 100 | 20 to 29 ms | 7.0 to 10.2 ms |
  | 50 and 6,000 | 18 to 24 ms | 14 to 28.5 ms |
  | 500 and 6,000 | 39 to 62 ms | 26 to 28 ms |

  At a load of 7 the four took 1.0 to 1.2, 6.5 to 7.1, 12.5 to 17.1 and 18.1 to 20.5 ms over three runs. So the
  last may hold a write longer than 16 ms, mostly for the queue's 6,000 search keys, which are walked for the scopes
  they name. The lever left is a turn of its own for reconciling the set, before the one that asks. It is not
  pulled, by decision of 2026-12-28: it changes what every host does, and gains only where a store holds some 500
  boards and 6,000 unsent entries at once, where the turn takes 18.1 to 20.5 ms at a load of 7. With either alone it
  stays at 17 ms or under.
- **Keys named by the thousand cost their logarithm.** That Delete names 5,000 records by their keys, so the
  library's own work over them is held by counts, in `slice.rs`: named keys are a set by their type, what one
  evaluation lacks by name leaves as one selection however many keys it is, and its one answer tells of each
  of them, so 5,000 keys are one load and the next evaluation asks one answer 5,000 times and lacks none.
  Measured natively, an optimised build, the median of 31, in three runs on a laptop that was building other
  things: that answer is judged in 2.5–3.4 ms (155 ms while the keys were a list), the 5,000 are found lacking
  and named in 1.7–2.1 ms, and all of them are read as absent in 1.1–1.2 ms (175 ms as 5,000 answers of one
  key). Through the door the same answer is a call of 0.94 MB, read in 10–20 ms, and read again in every round,
  since a round carries its call whole (§7.2). That is past a gesture's 8 ms in its first round. Its lever,
  unused: 48 % of that call is the selection's frame, which spells each key by its parts as JSON beside the
  key's own bytes.
- **The subscription set reads its governing type's rows, not its product scope.** `subscribe` reads the
  replicas' metas and what is known of the tree and of its overlay, whatever the account holds: three records
  and 555 bytes in the account below. `subscriptions` reads the views of the scope its governing type lives in
  (§3.7), beside what the replica knows of scopes and its queue, and the roadmap's product scope also holds
  Coach's conversations. As first built it read that scope whole and decoded it once for each view, so its cost
  followed the conversations and not the trees. It now asks for the governing type's rows alone, which are one
  range of keys (§6.1), and folds both views from the one reading (§6.2). Counted through the door, natively,
  over a bound roadmap account of 500 trees in 20 folders, as records and bytes of keys and bodies:

  | The product scope holds beside them | Read whole | The governing type alone |
  |---|---|---|
  | nothing | 530 records, 155 KB | 510 records, 149 KB |
  | 40 conversations of 25 messages of 400 bytes, and 3 edits that wait | 1,579 records, 0.98 MB | 519 records, 151 KB |
  | 200 conversations of 50 messages of 2,000 bytes, and the 3 edits | 10,739 records, 24.3 MB | 519 records, 151 KB |

  Either way it is three loads and four evaluations, with the bulk in one call: 24.8 MB of it in the last row
  before, 172 KB now, for a set of 1,013 scopes. No time is stated: the laptop was building other things. What
  is left is the trees' own, about 290 bytes a tree with its key, so 150 KB at 500 trees in every reading of the
  set, which step 7 reads at each reconcile. Whether that asks for more is step 9's, with a time from the
  browser beside it; nothing is cached before a number asks for it. A signed-out replica's set reads its meta
  and what it knows of scopes, and nothing else.
- **A private window of Chromium does not keep the writer rule,** today or with search keys. There the
  database lives in memory: 159 of the pull's 302 chunks held the writer past `WRITER_SLICE_MS` (52 of 250 in
  today's form), and the pull takes 8.6 s for today's 3.0. On disk 1 chunk of 755 did. The law knows the case
  (engine.md §2.5): the rule is a latency intent, and a chunk may take as few rows as it likes. Smaller chunks
  make the long holds rarer and not fewer (149 of 1,139, down to 8 rows): the browser's commit stalls whatever
  it holds. A gesture there waits for one chunk, 52 ms or less for nine in ten.
- **A first read costs two to three times today's:** by its measured parts 150–220 ms for the largest scope,
  in slices, where today's takes 73 ms. The first lever, if the board's benchmark asks: a record no queued
  entry touches is answered as the stored frame it already is, neither decoded nor copied.
- **Against the JS engine on the day:** both benchmarks run on both engines on one machine, side by side in
  the swap's pull request. A figure more than a quarter worse than today's, other than size, the first pull and
  the first read, is explained there or fixed first.
- **The longest call** is `prepare` on the largest answer engine.md §9.7 allows, an opted push response
  (`SCOPED_RESPONSE_MAX_BYTES`). The sender's step measures its time and memory and sets `MODULE_MEMORY_MAX`
  from it. Past 16 ms at 4×, `prepare` answers a continuation (the bytes left over) for the host to pass back,
  which is still no state in Rust.

## §11 The day the web moves

One pull request, the last of §12. No compatibility is kept.

**What changes in `web/`:**
- `src/platform/sync/replica/` (new): the module's loader, the wrapper that owns it (§8), the two frame
  functions and `replica.d.ts`.
- `store.js` becomes the store port of §6.1 and the loop of §3.5, and keeps its chunk sizer.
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
transaction, and the write found by comparing it with what was loaded; the control records cached by
revision; the replay after a missing scope; `registryGate.js` and the engine's scheduling fields, whose state
is the instance's; the overlay fold in `observation.js`.

**The shell's note of a closure** leaves the shared store (§4), where it survived a killed page and every
other tab read it in the transaction that opened its seat. The shell keeps both: the note is durable before
the closure's first request, and a tab reads it before it opens a seat, since a tab opened while the closing
tab is dead hears no message.

**The stores on devices.** The store's version rises, and the new layout does not read the old one. At its
first open the new build deletes the old object stores and pulls again. What the server holds comes back. Work
not yet sent on that day is lost with the old store: every entry held, ready or sent without an answer, and
everything in a signed-out replica. The owner has ruled that it may be. Whoever wants to lose nothing opens the
last JS build online until nothing is unsent, and signs in on a browser that holds signed-out records.

## §12 The build order

Each step is one pull request: whole, tested, small enough to review. The law comes first, before any
code. From step 3 every client vector is in the ledger as `pending`, so a step is done when its vectors are
claimed and nothing is skipped in silence.

| # | Pull request | Proves | After |
|---|---|---|---|
| 1 | **The law.** engine.md: L-1 to L-5. The corpus: a name, a stored form and vectors for each of §3.7's six; an answer under a changed epoch with many hooked results; a vector for whatever L-3 and L-4 change. The reference implements them. | The corpus, on the reference. | — |
| 2 | **Core moves.** The codes of engine.md §9.6 and `OrderKey::between` into `sync_core` (§5.2). | The server's suite, unchanged. `fracindex/*` claimed whole. | — |
| 3a | **The replica at rest.** The entities of engine.md §2.5 but the Undo tables, and their stored forms; the slice, the batch and the search keys; the machines; the clock's offset and jump; `Device`, which seeds a store and is read back from it; the memory store; the ledger's `pending`. | `machine/{intent,replica}`, `hlc/{offset,jump}`; §9.3's properties of bodies, slices and search keys over every device of the corpora that decodes and holds no Undo table, the rest counted; 700 vectors pending, and each product's `client.json`. | 1, 2 |
| 2b | **A core move: one receipt.** `EffectReceipt` and its row receipt into `sync_core`, beside `Slot` and `SlotVersion`: the server's admission writes it and the replica reads it, one type for one wire shape. | The server's suite, unchanged. | 3a |
| 3b | **The rest of the tables.** The Undo tables of engine.md §2.5 with their search keys, `EffectReceipt` as the core has it, and a body its type does not read, kept as stored under its table's name. | 3a's properties over every device of the corpora, nothing left out: all 1,370 are seeded and read back, 13 bodies kept as stored under seven of the law's table names and 24 notices hidden; by hand, the kinds of a slot's recipe, of a reference and of a result that the corpora do not hold, with `retained: false`, and a newer build's member at each level engine.md §7.8 opens and inside a shape it does not. | 2b |
| 3c | **The replica's calls and their door.** The five calls over the library's own types (§3.2), and the door as their byte form, with a key as its bytes (§6.1). **These stand:** `Replica::new`, `Replica::tables` and `Replica::layout`; `decide` with `seedDevice`, and `read` with `device` and `view` (§6.2); `mint`, as `IdKind::mint`; `Door::new`, `Door::stores`, `Door::mint`, `Door::decide` and `Door::read` with the door's codec; the one way an entity leaves a store, `Entity::read` (§6.1); the answer of a range of search keys as the list of what its walk met, `Answered::met` (§6.1); the in-memory host and the host of bytes; and the frame of the client-step runner, which takes its host (§9): it seeds each vector's device and reads it back, and runs no step; `Replica::prepare`, which hears what another tab posts and has no frame at the door until a host reads one; the instance with its `open` part, one opaque frame at the door (§7.2); `subscribe`, and `read` with `subscriptions` (§3.7). **These are to come:** a notice's reading, its scope's product with it, and `dismiss`. | `view/{drawn,stored}`; every device of the 663 step vectors seeded and read back through the door; over every device of the corpora the order of a key's bytes is the order of the keys, and each body under the next key of its table is `corrupt` wherever it names its record; over every device of the corpora the door opens each tree and overlay the device names and answers the subscription set as the calls do, before and after. No corpus file runs `subscribe` or `subscriptions` alone, so none is claimed by them. | 3b |
| 4 | **Commit, holds and Undo.** With the client-step runner's table of steps. Its `commit` is the first request a product makes, so it settles what the door answers an argument that does not parse: until then that is `unreadable` (§7.2), and §8 names a malformed request among the refusals. | 202 of the 663 step vectors; `refs/traversal`, which replaces 3a's bound from both sides on the records a delta refers to; over the corpus, a change of an entry's state alone puts one of its two records and a change of its writing alone the other. | 3c |
| 5 | **The lifecycle.** Engine start, told whether anybody is present (§3.7), which makes the first instance with its actor (§4), with the store's mark of the registry its keys were made for and the putting again of §6.1; sign-in, sign-out and its phases, the session, re-identify, epoch change, the fork guard. The device row's search key by its kind comes with this step's readers (§3.6), the first to read by it, and this step's questions, the first to carry device rows, read it after. The `notices` read is this step's, whose sign-in vectors are the first to run it, and `dismiss` comes with it. A fault older than the read is mended with it: `device` answers `corrupt` where a notice's bytes do not parse, in either replica, though such a notice hides itself alone (engine.md §7.6). The step is built in pieces (below). | 284. A store keyed for another registry, older or newer, answers today's lists and caps once the start is done, and a start cut short begins again. No question carries a device row of a kind its hook did not name. The replica's state takes its account into itself (`Bound(account)`, `Dormant(account)`), so a state that has an account and a record without one cannot be written apart. | 4 |
| 5b | **One account change over several stores.** The order of engine.md §7.10 as one pure function in `sync_replica`: from where each store stands, and the order its host names, which is the browser's, the iPhone's or Android's, which store takes which request next. The law's vectors for it, which the reference generates (L-7). **It stands** (§3.7), with `standing`, `beginSignIn` and `askSignIn`. The door carries those three and not the function, which the web takes with step 12. | A change cut short after each store goes on from where the stores stand, in each of the three orders: `account-changes/order.json` (411 vectors) and `steps.json` (12), and a sign-in, a sign-out with either answer, a cancel and a deletion over three real stores, cut before every turn of every store, in memory in the three orders and in Android's files with the process killed. Work that comes between any two turns goes only where a question counted it. | 5 |
| 6 | **The sender and recovery.** Numbering, results, the settling of what the cursor already covers, refusal, fold, the write map, restamp, the sender's part of the instance. Content that folds into a dismissed notice shows it again (engine.md D-17): step 5's N dismisses, and the fold that clears the mark is owed here, with the vector of `refusal/fold` that pins it. The decision of an answer's last batch answers the scopes of the entries it acked, an opted command's the scope of each marker: once for an answer, never for an entry. It reads nothing of the socket (§4). | 473. | 5 |
| 7 | **The puller and the live channel.** Pages, chunks, settling in slices, reset, frames, reconciling, doubts, the puller's part of the instance. `live`, whole, with the socket's two words for `prepare`, opened and closed (§4). `unsubscribe`, which lets one holder go, `reconcile`, and the pull a `subscribe` names; with them what a peer's `scopes(open)` and `bye` make a leader do (engine.md §7.8), which `prepare` then names in `next`. Whether the scopes a push's answer acked are pulled, once engine.md §7.5 has that trigger (after iPhone 1.0), and the pull a scope is owed after its `sub`: both need a host to send a `next`'s `send` before it runs its `run`, which this step states. The forgetting of a scope whose row, cursor or `KnownScope` does not decode (engine.md §2.5). A view may answer without an outbox entry that does not decode, which no search key finds: a start decodes what it loads and walks no whole outbox (step 5's S). Whether one should is decided again here, on a phone's figures. | 537 of the 663, all but step 4's J; `refusal/pull-faults`. | 6 |
| 7b | **The readers.** What a product's function reads through `read` (§3.6): a record by type and id, the records of a type and a scope's `view`, each through the act so far, which is step 4's act with fewer gestures: its request and the gestures returned so far. The records that refer to one, a type's count under its cap, an anchor's place, a spent id, the device rows of a kind, a scope's queued commands and unsent gestures, its first pull, its checkpoint and its freshness; `recordId`. Those the first room reads stand since step 5's readers, without the act, which this step adds to all of them at once. A view a function reads carries each record's `seq`, `rc` and `ru` and whether a queued entry still changes it, which a product's reading of a whole scope asks. **Its gate: `commitAct` takes the ids given.** Step 4 builds the request without them, and one rule reads them: an act that drew an identity in a scope not yet born creates the governing record before that scope's first segment (engine.md §7.1). Step 9's gesture runs a product's function through these. **Stands,** but for a scope's freshness, which the live channel of step 7 brings. With it `commit/acts` is claimed, 412 of the 663. | Over every act of the corpus, the `view` through its first k gestures is the view after the act of those k segments is committed; each reader's answer is what the scope's whole view holds; the rule of the ids given by hand, since the corpus gives an act as data. | 7 |
| 8 | **The whole replica.** The transcripts' client runner, the products' client files, the differential (§9.4), the replay fuzz (§9.5), the canary (§9.8), the latencies. | All seven transcripts, `roadmap` and `journal` `client.json`, a ledger with nothing pending. The replica implements the engine for its role. | 7 |
| 9 | **The web's module.** `sync_replica_wasm`, its build, §9.9's checks and the store port with §9.6's proof. The port keeps every record under the bytes Rust composed, as binary keys, and its IndexedDB version rises with the layout and with the registry (§6.1). A product's gesture is first measured here. One gesture of many drops over a long queue asks for the queue's places of a list once for each drop: if the measure asks, they are asked once for all the drops of a gesture, with one stored view of those members, and not before. Many dead rows past an anchor cost as many queued places do (1,000 creates at the top over 500 dead rows: 26 s unoptimised), so the measure looks at both. A reading of names asks the queue one range for each name, 5,001 selections for 5,000 names in one round (step 5's readers): the measure says whether IndexedDB wants one range for each type in their place, as a reader over candidates asks (§3.6). A record met at many search keys crosses the door as one frame that each meeting names (X-16), before a host calls a reader over candidates. `queuedCommands` loads every entry that writes its scope (step 5's U): whether an entry that carries a command earns a key is measured here too. A commit that ends entries takes more loads than the two of any other. A supersede takes three, since the last entries of each state are asked for once its ending is planned, as many as ended and one more. A retire takes four, since a gesture that may retire is read whole before it is judged, which is a load of its own. If the measure asks, the last entries are asked from the first load, one more than the gestures named, and a gesture that touches a listed record is read whole with the other halves: neither before. The module a product loads is built without the proof's two calls, `seedDevice` and `device`, and without the device's corpus form they write and read (§10): no product asks either. The build that §9.9's corpus passes through keeps them, and is the same code beside. | The real size, load, memory and gesture against §10, the first pull with binary keys among them. Q-1 is asked here, with the figure. A tab of an older registry is closed by `versionchange` and never writes keys beside a newer one's. | 3c; its gates need 8 |
| 10 | **The web's suite off the engine's memory** (§9.7, step 1). In `web/` only, against today's engine. | The suite is green, reads and writes no engine memory and replaces no method. | — |
| 11 | **The kit off the reference** (§6.3). In `web/` only, against today's engine. | No file outside `platform/sync` imports the reference; the kit's values claim their corpus files. No product's function reports from inside (§3.6). | — |
| 11a | **The raw engine out of the web's other tests.** 46 test files outside `test/platform/sync` and 5 hosts beside them reach today's engine: 33 of the 51 open one, and the rest take the suite's fakes or its sign-in. The app comes first: `web/src` outside the engine's own files asks it by a name that says what is asked (§3.7) and reads none of its memory. The tests then hold it by its face, and `leading` and the write in `signIn.js`, which stand for them alone, go. The three tools that import the fakes move with them: `tools/local-stack/roadmapBrowser.mjs`, `services/roadmap/tools/web-sync.mjs` and `web/scripts/benchmark-pull-chunks.mjs`. | No file under `web/test` but `face.js` and `mechanisms.test.js` opens an engine itself, and none of `web/src` but the engine's own files reads its memory. | 10, 11 |
| 12 | **The web on the replica** (§11), with engine.md §7.8's line on the store, which today says version 1 and one index, `type`, its sentence that the registry version keys no name, which the store's version now follows (§6.1), and with the shell's own note of a closure. The web's actors and gesture ids come from `mint` from here on, in D-2's alphabet and D-3's form: today's actors are drawn from 62 characters and its gesture ids are UUIDs, which the server takes, so nothing is migrated. The host makes each text a person typed well-formed before it packs a call, a lone half of a surrogate pair becoming U+FFFD, and mends no id and no key so (§8). A tab finishes only the sign-out it began (engine.md §7.10). Today's engine refuses a finish only while the tab has not heard of the other tab's sign-out, which is all the suite pins; the tab that has heard joins it here. The kit's reads outside a commit take their time from the engine's `physNow()` until then: this step reads the kit from the replica, and decides whether they take the `now` of an answer's head (§3.6). | The suite of step 10 with no assertion changed, and beside `web/test/platform/sync` two tests of the products, `web/test/products/gym/domain/coach/turn.test.js` and `web/test/products/roadmap/accountAnswers.test.js`, which alone notice an engine that ignores what a product wants forgotten at a sign-out; the benchmarks side by side. | 8, 9, 10, 11a |

Steps 4 to 7 may be written side by side: each owns its files under `decisions/`, `recovery/`, `heard/`
or `instance/`. A vector is claimed when everything it runs exists, and the order was checked by tracing the
reference's functions through the 585 before the law's 78, which are placed by the steps they run: none
runs one that a later step builds. Step 9 runs beside them once
step 3c has the door. Steps 2, 10, 11 and 11a are free of the rest, but each touches code another branch owns (the
server's crate, `web/`), so each lands when that branch is quiet.

**Step 5 in pieces,** each a pull request, in this order. A piece is named with its step, "step 5's I1", since
step 4 has pieces of the same letters.

| Step 5's | What | Claims |
|---|---|---|
| S | Engine start (§3.7): the first replica, the fork guard and its re-identify, the fresh actor, the first instance with who is present, the mark written (§6.1). The replica's state takes its account into itself, and an instance's actor is a type the server's cannot be (§4). **Stands.** | `lineage/start`, 4 of its 6: one waits for step 5's I1 and one for step 6's sender. 100 of the 663 are claimed with it. |
| The readers | The readers of step 7b that need nothing of steps 5 to 7, which is what the first room of `packages/device`'s kit reads (§3.6): `records`, `view` by `type`, `spent`, `recordId`, `deviceRows` with the device row's search key by its kind (§6.1), `referring`, `room` and `lastPlace`. Each takes an act since step 7b. **Stands.** | None: no vector asks a reader. Each is held, over every device of the corpora, to the scope's whole views and to the raw device. |
| N | `notices` and `dismiss` (§3.6, §6.1), and the mend of `device`: a notice whose bytes do not parse ends no reading (§6.1). **Stands.** | `refusal/fold`, 1 of its 30: its three more that dismiss wait for step 6's sender. One of `lineage/signin` and one of `lineage/signout` read notices too, which I1 and O1 claim. 101 of the 663 are claimed with it. |
| U | `unsentWrites` and `queuedCommands` (§3.6), with `OutboxEntry::is_unsent`, which step 4's `supersede` reads too. **Stands.** | None: no vector asks either. Each is held, over every device of the corpora, to a walk of the raw device's queue. |
| I1 | Sign-in: what is due, pins, Add and Discard, the bind, the join, lineage, `pendingSignIn`, the anon replica emptied. **Stands.** | `lineage/signin` 13, `lineage/start` 1, `lineage/binding` 1. |
| O1 | Sign-out in one step, and `discardUnsent`. **Stands.** | `lineage/signout` 12, `lineage/binding` 2, `commit/throws` 1. 185 of the 663 are claimed with it. |
| K | A store keyed for another registry: the start compares the mark and puts again (§6.1). **Stands.** | None: properties of its own. |
| Q | The three questions of a sign-in and a sign-out (§3.6), which read the device rows of a kind by the search key the readers brought. Gym's sign-in asks first: the workout a person began signed out is a device row its hook adopts, and on the web gym is the one product that answers these today. **Stands.** | None: the reference's runner registers no hook, so it is held against the reference with the probe's hooks registered. |
| I2 | Cancelling a sign-in, `anonCount`, the journal at a sign-in. **Stands.** | `lineage/signin` 4. The five of `undo/journal` and the one of `undo/restore` that end in a sign-in begin with `commitAct` or `requestInverse`, so step 4's J claims them; until then the journal here is held against the reference (§9.3). |
| X | `reidentify` and `epochChange` as requests. **Stands.** | `lineage/binding` 1, `write/references` 1, `write/scoped-predictions` 1, and three more of `write/references`, whose commits throw. 195 of the 663 are claimed with it. |
| O2 | A sign-out's phases: the begin, the flush, the cancel, the holder, the cleanup. **Stands.** | `lineage/signout-session`, 12 of its 18: six wait for step 6. |
| E | The session: heard, ended, a sign-in and a cancel by it, `formerReplicas`, `storeCleared`; `telemetry` (§3.4), and with it `sync-inverse`, the word of an inverse request that settled. The web engine's `sync-auth-paused` is the shell's word of a read of the account and comes with step 9. **Stands.** | `lineage/session` 22. 229 of the 663 are claimed with it. |

**Step 6 in pieces,** each a pull request, in this order.

| Step 6's | What | Claims |
|---|---|---|
| A | The sender (§3.7 **Sending**): the numbering with what is held back, the push that is out, the answer in turns, the settling of what a cursor covers, refusal, fold into a notice that shows again, the write map with its restamps, joins and births, scoped receipts and accepted versions, the recovery of a clock that ran ahead, a new id and a new epoch by the server's word, the pauses and the stops, the hello, the wait, and the phone's engine for all of it. `reidentify` and `epochChange` (step 5's X) go through the same work. **Stands.** | 144 more, 373 of the 663: all of `refusal/fold`, `refusal/base-unknown`, `write/references`, `commit/retire`, `commit/throws`, `hold/*` and `lineage/*`, and what of `refusal/restamp`, `refusal/server-wait`, `refusal/transport`, `refusal/upgrade` and `write/map`, `write/scoped-predictions` and `view/declared` asks no pull, no act and nothing of B. |
| B | What a product adds to it: a command's predictions in scopes beside its own (`scopedPredict`), and the hooks a product has in an answer (§3.6): `onPushResult`, and the device rows of a joined record. The generated comparison with the reference (§9.4) over both hosts, the process killed between any two statements, and the costs (§10). **Stands.** | 30 more, 403 of the 663: all of `write/push-answers`, and what of `write/scoped-predictions` and the others pulls nothing. |

What of the corpus then still waits for an answer to a push waits for a pull too (step 7) or for an act (step 4's J).

**Step 7 in pieces,** each a pull request, in this order.

| Step 7's | What | Claims |
|---|---|---|
| A | Pulling (§3.7 **Pulling**): `pull` and `pullResponse`, chunks, staging and the swap, settling in slices, reset, the digest, scopes gone and not found, a new epoch by a pull's word, joined births, the waits and the runs of failed pulls, `reconcile` and `unsubscribe`, the puller's part of the instance, and the phone's engine for all of it. **Stands.** | 500 of the 663 stand with it, and the seven runs of `refusal/pull-faults`, which have no steps and so are not among the 663. |
| B | The live channel (§3.7 **The live channel**): `live`, frames, `sub` and `unsub`, doubts, and what a peer's `scopes(open)` and `bye` make a leader do. **Stands.** | The 28 of `pull/pages` that hear a frame: 528 of the 663. |
| C | The forgetting of a scope whose row, cursor or `KnownScope` does not decode (§3.7 **Forgetting**), `freshness`, `pulledSinceStart`, and the generated comparison with the reference over all of it. **Stands.** | The 9 of `refusal/undecodable`: 537 of the 663. The one that asks for an inverse is answered before the ask is read. |

The seven runs of `refusal/pull-faults` stand beside them. The other 126 hold an act's Undo, and are step 4's J.

**One count for a cap is owed,** as a piece of its own once step 4's holds and its commit's last piece stand.
A capped type's count is read two ways today: a commit reads the cursor's count and the queue's entries in a
round more than `room` does, which reads it over candidates (§3.6), and the two share only the value both make
of what they read. The commit then reads its count over candidates too, which moves the loads its proofs pin.

**A phone's host is not a step here.** `sync_replica_sqlite` is android.md's step 7, begun once step 3c has the
calls. Its store, its one transaction, the engine over them and the phone's own entries stand (§5.4), with every
claimed vector through the transaction. The engine starts by `engineStart` since step 5's S. A product's
function runs inside the writer's transaction (§5.4), of one scope and one gesture, and each answer knows which later
turns outdate it. With it come still the report of a decision past `ROUNDS_ALARM`, `prepare` with the first thing a phone hears, a phone's `leaving`, and the law's vectors for a
start with nobody present (L-6). No step of the web waits for any of it, and none of it changes a type a web
step builds: `engineStart` is told who is present from step 5, and `due` answers what a store owes and whether
its engine rests from the step that builds it. Step 5b serves the web as well, which takes it with step 12 or
after.

## §13 Rejected shapes

- **X-1 Network and database in Rust too.** In a browser the database is IndexedDB, which answers only
  through the event loop. Rust would reach it through hundreds of imported functions, a transaction's
  life would depend on how a Rust future is resumed, and C-4's proof, a module with three imports, would
  be gone. The network is platform policy and holds no rule of engine.md. Deterministic simulation, the
  reason to want them in Rust, is already had: the fuzz runs the real decisions over a store in memory (§9.5).
- **X-2 The whole state in Rust memory,** loaded at open and written behind. A second tab has a second
  memory over the same store, so every write must invalidate the other, which is a check, not a
  structure. A transaction that aborts leaves memory ahead of the store, and a trap takes the state with it.
  The web's engine today is half of this shape.
- **X-3 The JS reference kept as the web's engine.** It works today. But then the client's decisions are
  written in JS, Swift and, for Android, Rust, and the web keeps the one engine that no
  independent implementation can check.
- **X-4 Rust for the shared rules alone** (stamps, joins, digests, the registry, with each platform's
  decisions left as they are). It draws the boundary around small functions called once a record: in the
  browser a join through it costs 3.9–4.0 µs against 0.55–0.60 µs in JS. It would ship at least 118 KB to share
  the code that breaks least, and leave the outbox, Undo, recovery and sign-in, where the engines differ,
  written three times.
- **X-5 Callbacks from Rust into the host,** for loads or for hooks. IndexedDB cannot answer a load
  synchronously, so the host would have to load whole scopes first. Host code under a Rust frame can call the
  module again, a hook that throws unwinds through it, and on a phone it means callback interfaces and their
  threads. §3.5 costs one more evaluation of a pure function.
- **X-6 One exported function for each operation,** with generated typed arguments: forty exports, each
  with its glue, drifting apart on each platform. One door with a closed list of requests keeps a binding
  to a few lines, and the corpus already types the requests.
- **X-7 Host values across the boundary** (`serde` with a value bridge). Twice the time and seventeen
  more imports in the trial, and a serialization framework in a workspace that has none.
- **X-8 A binary format of our own** (bincode, postcard, a schema). The law already defines one canonical form
  for the wire and the corpus one for the device. A second codec would be proven for every entity in Rust and
  in each host, to save the 1 µs a row that parsing costs.
- **X-9 The module in a worker.** It would make every view asynchronous, to save tens of microseconds a call.
  Rust has no ambient I/O, so a host can do it later without the boundary changing.
- **X-10 Rows kept for searching, or an index over a body's fields.** A row that repeats part of a body can
  drift from it, every write must first load what it replaces, and the first pull of §10 took 1.8 s in Chromium
  with such rows where search keys took 1.0. An index over fields each host would declare in its own schema
  language, and its store would look inside a body, which C-6 forbids.
- **X-11 A whole scope loaded for a decision or for a product's function,** which is today's shape. It
  makes every gesture cost its scope (§6.1).
- **X-12 An act written one segment at a time,** each segment a decision whose writes the next one
  reads. The one hold and the Undo plan are known only after the last segment, so the earlier writes
  would be written again, and a refused segment would need a savepoint, which IndexedDB does not have.
- **X-13 A host in Swift or Kotlin over the door,** which a crate `sync_replica_ffi` was to serve. The loop of
  §3.5 would cross a language in both directions several times for one tap, each time with a decision's rows as
  frames, and a product's rules would be written once more on the far side (android.md §2, its X-1 and X-2). A
  host in Rust makes the calls as they are, and what its binding carries is an act and what a screen shows.
- **X-14 A bound in bytes on a selection, or keys with their lengths and no bodies.** A walk that stops before
  a large body lacks what it must then ask for again, so the bound keeps nothing out. An answer of lengths is a
  second kind of answer, which a slice would have to tell from a key nobody loaded (§3.5). What keeps a photo out
  of a decision is that no question and no reader asks for its kind (§3.6).
- **X-15 A word `awake`, or a flag in `next` that says the engine rests.** Each would say a second time what a
  host already hears or reads: coming to the front names every timer anew (§3.4), and what a store owes and
  whether its engine rests is `due`'s (§3.7).
- **X-16 A range of search keys answered as records, each once.** A host would count records where its store
  counts entries, and the host that drops a repeat ends the range early (§6.1); and a body alone does not say
  which range found it, so two answers that changed places would read as rows that are absent (§3.5). Two other
  forms were weighed for the same end. Records as the index gave them, each with all its search keys, from which
  Rust works out where each was met: `getAll` then serves the web in one request, but the judgement is of a whole
  answer and no longer of each entry, a put's search keys cross on every read, and SQLite gathers them for each
  record. And the walk as pairs of a search key and a key, beside each body once: it spares a record met twice
  its second body, and gives an answer two lists that a host keeps in step. Neither is needed for what it costs
  a host in Rust: the copies of a `Body` share its bytes, and SQLite's store reads a record its walks meet once for a whole load, so a gesture
  that creates 1,000 steps, which a reader over candidates (§3.6) and a commit's ids meet at each of them, is
  held once. The door still carries a body for each meeting, 215 MB for that gesture of 215 KB. The web's host is
  the first to pay it, so how its frames name a body once is step 9's (§12).

## §14 Dirty shapes seen

Each beside its cleaner alternative. All exist today; this design removes them.

| Dirty | Cleaner | Where |
|---|---|---|
| The web's store finds what to write by comparing the whole device before and after a change. | The decision names its writes: a batch. | §3.4, §11 |
| The web keeps the store's control records in memory and trusts them while a revision number matches. | Memory is never an input. | §4 |
| What the engine does next lives in a dozen fields and timers of `engine.js`, each with its own condition. | One `Instance` of named parts, and a `next` in every outcome. | §3.4, §4 |
| The browser's engine stores state that the law's types do not name and the corpus does not run. | The law names it, with vectors, before it is built again. | §3.7, L-5 |

## §15 Open: the law and the owner

### What the law settles

This design works around none of these. Each is a rule of engine.md with its corpus vectors, written by the
first pull request of §12. L-6 to L-8 came after it: their sentences stand in engine.md, and each names the step
that brings its vectors. L-9 to L-11 are owed: engine.md does not say them yet, and each names when it will. L-12 is
said and has no vector yet.

- **L-1 The Rust client** has its place in engine.md §0 and §11: a host that runs the replica is a client
  through it.
- **L-2 Every corpus file has a role** in engine.md §11.1, and a runner names each file it does not run.
- **L-3 One rule where each engine had its own.** A product's function is a function of what it is lent
  (§7.1). Hooks are questions (§7.7), and one whose answer cannot be applied fails its batch alone (§7.4).
  `activeBinding()` is the handle and the account, and a handle is never given to another replica (§7.12).
  How a sign-in is remembered is a host's variant (§2.5).
- **L-4 A stored row that does not decode** (§2.5). One the server holds too has its scope forgotten and
  pulled again; one of the device's own stops that store's engine (§8).
- **L-5 The six of §3.7** have their names, their stored forms and their vectors.
- **L-6 A start with nobody present** (§7.5) says hello, sends what it owes, pulls once and rests, and opens no
  socket. Its vectors come with steps 5 and 7 of §12, which build the start and the puller.
- **L-7 The order of an account change over several stores is an argument** (§7.10): the browser's, the
  iPhone's, and Android's, which the law names as its third. Its vectors came with step 5b. They stand beside the corpus, in
  `packages/api-contract/sync/account-changes`, since the web's and the iPhone's runners claim every file of the
  corpus and keep an order as code of their own. One case is written down and left: after a browser's Cancel a store
  bound to the account before the sign-in stays bound and paused, as the law says, and the next page's `Resume`, by the
  law's other rule, takes a store out that the seat's account does not cover. And one is decided apart from the
  law on Android: §7.10 says that a sign-out is not durable, that a death before the finish leaves the account signed in,
  and that a store left bound behind the seat goes with Keep. An answer noted on the device (§3.7) finishes both as it was
  given. The law says so of no host yet, and the browser and the iPhone do as it says.
- **L-8 A rank that a registry does not declare,** in a queued delta, is kept and not drawn, like a field it
  does not declare (§7.6). Its vector comes with L-9's change, beside `view/declared`: a vector in `view/` binds
  every client that runs the corpus. Until then the replica's own test holds it (§6.2).
- **L-9 The rest of a pending delta that its registry does not declare** is not drawn either (§6.2), and no commit
  writes a `born` on a type whose identity gives none. engine.md §7.6 and §7.1 say so after iPhone 1.0, with the
  reference, the vectors and every client in one change.
- **L-10 Holders of an open scope are counted by the replica** (§3.7), where engine.md §7.9 gives a native client
  one entry for each scope. A client that subscribes a scope once sees no difference. §7.9 is amended with the
  step that puts Android on the replica.
- **L-11 A settled inverse request at a start.** Engine start releases every act that no unsettled request reads
  (engine.md §7.3), and the law does not say what becomes of a settled request whose act it so releases. The
  reference and the iPhone leave it in the store, and so does the replica, so that no device differs. That a
  start drops it with its act is owed after iPhone 1.0, with the reference, a vector and the iPhone in one
  change.
- **L-12 An answer that lands after a sign-in.** engine.md §7.12 says that an answer to a pull or to a hello, asked under
  another binding than the one that stands, pauses nothing. No vector lands an answer so. Two are owed after
  iPhone 1.0, in one change with the step runners, for no runner can play them as they are:
  - the reference's `steps.js` holds a pull to the replica object, which a sign-in in place keeps, and hands `onHello`
    no binding. It has to keep the account beside the replica, and to let an answer to a hello go whose step names
    another binding;
  - the iPhone's `ClientSteps.swift` holds a pull to the replica's id alone, and its hello takes no binding. It has to
    do the same two things;
  - a Rust `hello` takes `binding` already, and its runner has to hand the step's over.

  Until then `a_hello_asked_for_before_a_person_signed_in_does_not_sign_him_out` holds the hello in Rust, and the
  puller brings a test of its own for the pull. Both vectors seed this device, nobody's, with a change that was not sent:

  ```json
  {"active":"rp_000000000000000000000000000000a0",
  "replicas":[{"meta":{"replica":"rp_000000000000000000000000000000a0","state":"anon","nextN":1,"hlc":{"ms":3000,
  "counter":0},"hlcHigh":"3000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,"offsetSamples":[],
  "serverEpoch":null,"ackThrough":0,"authPaused":false},"outbox":[{"localId":"g1/0","gestureId":"g1",
  "lineage":"anon","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
  "stamp":"3000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","d":[{"t":"card","id":"card0009",
  "born":"3000:0:r_aaaaaaaaaaaa","life":["alive","3000:0:r_aaaaaaaaaaaa"],"f":{"title":["Offline",
  "3000:0:r_aaaaaaaaaaaa"]}}],"gestureId":"g1"}}]}]}
  ```

  Both expect it bound to `A` in place and not paused, with nothing `ended`:

  ```json
  {"active":"rp_000000000000000000000000000000a0",
  "replicas":[{"meta":{"replica":"rp_000000000000000000000000000000a0","state":"bound","nextN":1,"hlc":{"ms":3000,
  "counter":0},"hlcHigh":"3000:0:r_aaaaaaaaaaaa","admittedHigh":"0:0:","serverOffsetMs":0,"offsetSamples":[],
  "serverEpoch":null,"ackThrough":0,"authPaused":false,"account":"A"},"outbox":[{"localId":"g1/0",
  "gestureId":"g1","lineage":"A","scope":"self/probe","state":"ready","commitOrder":1,"releaseAt":0,
  "stamp":"3000:0:r_aaaaaaaaaaaa","intent":{"scope":"self/probe","d":[{"t":"card","id":"card0009",
  "born":"3000:0:r_aaaaaaaaaaaa","life":["alive","3000:0:r_aaaaaaaaaaaa"],"f":{"title":["Offline",
  "3000:0:r_aaaaaaaaaaaa"]}}],"gestureId":"g1"}}]}]}
  ```

  The first for `lineage/binding`, *an answer to a pull that was asked for before the person signed in is let go of, and its scopes are
  asked for again*, with its steps and then what they return:

  ```json
  [{"op":"subscribe","scope":"tree/b_00000001"},{"op":"pull"},{"op":"signIn","account":"A",
  "holdsRecords":{"probe":false},"deviceNow":6000},{"op":"pullResponse","deviceNow":6001,"response":{"status":200,
  "body":{"as":null,"epoch":"ep-1","pages":[]}}},{"op":"pull"}]
  ```

  ```json
  [null,{"scopes":[{"scope":"tree/b_00000001","cursor":null}]},{"complete":true,"due":[]},null,
  {"scopes":[{"scope":"self/probe","cursor":null},{"scope":"tree/b_00000001","cursor":null},
  {"scope":"self/overlay/b_00000001","cursor":null}]}]
  ```

  The second for `lineage/binding`, *a hello that was asked before the person signed in does not pause the replica bound since*, the same
  way:

  ```json
  [{"op":"signIn","account":"A","holdsRecords":{"probe":false},"deviceNow":6000},{"op":"hello",
  "binding":{"handle":"rp_000000000000000000000000000000a0","account":null},"deviceNow":6001,
  "response":{"status":200,"body":{"as":null,"epoch":"ep-1","minSchema":1,"registry":"probe","schema":1}}}]
  ```

  ```json
  [{"complete":true,"due":[]},null]
  ```

  A copy of the reference with those two changes in its runner gives both answers. Without them it pauses the
  replica of `A` in both. The hello's answer names no `serverTime`, because the law lets an engine take what the
  server says of itself or leave it.

### What only the owner can answer

- **Q-1 The module's size.** Asked at step 9 of §12 (§10). The alternative to accepting it is X-3: the
  web keeps the JS engine and Rust serves the phones only.
- **Q-2 Which phone follows the web.** Answered on 2026-12-24: Android, built from nothing on the replica, with
  its host in Rust (android.md). Whether the iPhone moves onto it is open, and nothing here depends on it.
- **Q-3 Whether a refused gesture can be sent again.** A notice offers a copy of its words and nothing more, also
  where the fault was the server's and is mended. Proposed: a notice whose code is `invalid` or `too-large` offers
  *Try again*, a new gesture of its own. The product builds it from the notice's content through its own actions, as if
  the person had typed it, so today's rules and today's record decide, and a card that was deleted since is made anew or
  said to be gone. In the turn that commits the new gesture the old notice is dismissed, so nothing is there
  twice. The replica has the call it needs, a commit that lets go of a notice (engine.md §7.1, `letGo`). Sending the old entries
  again as they were is no way: their stamps are old, their ids may be taken, and one that is truly malformed would
  come straight back. Nothing of it is built.

## Appendix R: what android.md asked

android.md §14 makes ten requests of this document, each complete in itself. Each is answered here, and the
answer is written in its place above.

| | Asked | Answer | Why, and where |
|---|---|---|---|
| RC-1 | A host written in Rust: the five calls public over the library's types, the door as their byte form, `sync_replica_sqlite` in the place of `sync_replica_ffi`, and a client-step runner that takes its host. | Taken, first. | A decision's rows then cross no language on a phone. The host over a file is proven beside its store and not in `sync_conformance`, which every service's tests link. §3.2, §5.1, §5.4, §9; step 3c. |
| RC-2 | One encoding of a key to bytes, in `sync_core`, with corpus vectors. | Taken otherwise. | The encoding is `sync_replica`'s, since no code of the server names a store's key, and no host encodes one, so there is nothing for a vector to hold a second implementation to. It ends IndexedDB's other order for strings, so the web's port needs it too. What a host keeps is the order of a walk; how its store reaches it is the store's. §6.1; steps 3c and 9. |
| RC-3 | A panic that unwinds: caught at the host's one entry, reported by kind, file and line, the instance dropped. | Taken, one point otherwise. | The instance is kept, as after a trap: a call takes it by reference and only a committed turn adopts another. §8. |
| RC-4 | Nobody present, as the host's word at a start; and a `next` that says when nothing is left. | Taken, the law first; the second half otherwise. | What such a start does is the law's (L-6, engine.md §7.5). What is left is `due`'s to say, not `next`'s (X-15). §3.7. |
| RC-5 | `due` answers whether a store owes anything, without the writer. | Taken. | Three limited ranges over keys the store already has. §3.7. |
| RC-6 | Timers on a machine that sleeps; `mono` counts sleep; `boot` any value that changes with a start; one `awake` for every timer due. | Taken, `awake` otherwise. | Coming to the front names every timer anew, so no new word is needed (X-15). §3.3, §3.4. |
| RC-7 | Leaving where there is one instance. | Taken. | A phone says `leaving` and `visible`, and never `hidden`; engine.md §7.3 already names its stop as leaving. §3.7. |
| RC-8 | Three stores and one account: the replica's part and the host's, the host's as one pure function. | Taken, as a step of its own. | The replica's part is each store's own requests and reads; the order across stores is one function, with the order as an argument (L-7). §12, step 5b. |
| RC-9 | A bound in bytes on a selection, and keys with lengths. | Taken otherwise. | Neither keeps a photo out of a decision (X-14). A question and a reader that name the kinds of device row they read do. §3.6; step 5. |
| RC-10 | P-1 settled: the store's layout version refuses the older build. The fork guard's order. | Taken, both. | §6.1; §6, the fork guard is written in the store first. |

## Appendix T: the trial

**What was built.** A scratch crate outside the repository, depending on `sync_core` by path: a `cdylib` for
`wasm32-unknown-unknown`, toolchain 1.99.1, `wasm-bindgen` 0.2.130 and its CLI at the same version,
`unsafe_code = "forbid"`, release profile `opt-level = "s"`, `lto = true`, `codegen-units = 1`,
`panic = "abort"`. It exports one class that holds a parsed registry, as `Replica` would, and three pieces of
work on the corpus's own inputs, each over a list: a **join** (`join/record.json`), a **digest**
(`digest/row.json` and `digest/scope.json`) and the server's text **merge** (`text/merge.json`), which is there
to be measured out. Each is offered as JSON text, as UTF-8 bytes, and as host values read and built through
`js-sys`.

**How it was measured.** One workload file, run by a Node script and by a page in headless Chromium
(Playwright's Chromium 145). The JS reference runs the same inputs on objects already parsed, and every answer
is first compared with its own by JCS: 639 inputs, all equal. A figure is the median of five rounds of
40–50 ms or more, a load figure of 20 fresh modules, or 10 at the throttle. The machine is an M3 Pro Mac with
other work running, at a load average of 3.5 to 6.5. Two medians are two runs. A page's timer has a resolution
of 0.1 ms in Chromium and 1 ms in WebKit.

**Size** (bytes):

| Build | Raw | gzip 9 | brotli 11 |
|---|---|---|---|
| `"s"`, stripped | 420,185 | 172,081 | 143,098 |
| `"s"`, stripped, without the host-values way: the base of the five rows below | 409,674 | 168,736 | 140,268 |
| no `Debug` text | 361,452 | 151,606 | 127,217 |
| no text merge | 380,155 | 156,248 | 130,464 |
| neither | 331,984 | 139,984 | 117,701 |
| the registry's loader without its five separate checks | 385,320 | 159,644 | 133,164 |
| no loader at all | 201,626 | 94,896 | 81,563 |
| `"z"`, stripped | 382,168 | 159,283 | 135,716 |
| `"s"`, stripped, after `wasm-opt -Oz` | 377,516 | 172,649 | 144,317 |
| the generated glue, with and without the host-values way | 16,946 and 12,467 | | 3,378 and 2,627 |
| today's JS engine, one minified ES module (esbuild 0.21.5 from `web/src/platform/sync/engine.js`) | 236,175 | 76,041 | 65,655 |
| the 15 reference modules that 63 files outside `platform/sync` imported, bundled alone | 37,671 | | 12,754 |

In the five rows under the base a fault answers one fixed word, the merge is not exported, a copy of
`sync_core` leaves out five of the loader's checks, and the last exports no constructor, so nothing reaches the
loader. The first four still answer the 621 join and digest inputs as the reference does.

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

At `"z"` a join takes 7.3 µs in Node, and a digested row 5.2.

**The loop.** A page in Chromium 145 and in WebKit 26 (Playwright's builds) over an IndexedDB store of
10,000 rows of 200 B. One `readwrite` transaction at `strict` durability; each round places a few `get`s
from the success callback of the round before, and the last round places the writes:

| The loop | Chromium | WebKit |
|---|---|---|
| 8 rounds of 5 keys | 1.2 ms | 2 ms |
| 200 rounds of 3 keys | 15.3 ms | 14 ms |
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
a transaction of its own took 0.3 ms at `strict` durability and 0.1 at `relaxed`.

**Search keys.** After every client step of 583 vectors the keys of §6.1 were composed from each body of the
reference's device alone, and what they find was compared with the reference's walk of the whole scope. No
place in an order (194), reference (1,842) or gesture id (9,655) was missing, and the fold dropped 264 of 2,300
candidates. The trial keyed every reference of a confirmed record; §6.1 keys its parent alone. The count,
corrected as §6.1 has it, was right all 24,801 times; adding up what each body
contributes by itself is wrong 215 times of 6,692, because an entry and the confirmed row of its record are one
record. Of 1,194 dependents of an entry, 190 are found only by the range of their scope and 13 only by what a
command's arguments refer to.

**Counting, and a first pull.** IndexedDB on disk unless named, medians. `count` over an index range of 10,000
keys took 35–37 ms in Chromium and 5–7 ms in WebKit; over 10,000 records' own keys, 9–10 and 5–6 ms; one `get`
in Chromium 0.1 ms. A pull is written in chunks the web's own rule sizes, each with one range read and one
record for the scope. The machine's load average was 4 to 18, and the private window is a Playwright context
kept in memory. A range that holds 1,000 search keys of one 200 KB body took 245 and 323 ms by the index's
`getAll`, which answers the body 1,000 times, and 5 and 3 ms by its keys first.

| First pull, the store's work alone | Today's form | With search keys |
|---|---|---|
| Roadmap's largest scope, Chromium | 0.70 s | 1.02 s |
| The same, WebKit | 0.90 s | 1.52 s |
| Gym's 10,000 sets, Chromium | 0.33 s | 0.51 s; 0.41 s with one key a set |
| The same, WebKit | 0.37 s | 1.06 s; 0.56 s with one key a set |
| Roadmap's largest scope, a private window of Chromium | 3.0 s | 8.6 s |

The first four are medians of five or seven runs in alternating order, each in a fresh profile; the last is one
run. WebKit's spread widely: gym's pairs gave 1.9 to 3.4 times.

**The two halves of an entry.** For entries of 10, 300 and 5,000 records, on disk, the commit took 0.6, 2.3
and 43 ms in Chromium and 2, 7 and 754 ms in WebKit, and the entry's own answer as long. A step that puts the
standing alone took 0.5–1.5 and 1–2 ms at every width; as one record it would cost the commit again. Over the
608 step vectors of the shared, roadmap and journal corpora the halves joined back to the entry in all 5,448
states met. Of 1,434 changes to an entry, 907 left its writing alone, 604 of the 622 numberings among them;
296 were its own answer, and 231 another step's. Beside a waiting entry of 5,000 records, 64 answers
in one transaction took 6 ms in Chromium and 8 ms in WebKit; 48 and 807 ms with that entry's writing put
again, 7 and 13 ms with its body alone.

**A turn that fails.** In both browsers a throw in the first round of §3.5's loop, in a later one or in one that
loaded nothing, and a refusal, each aborted and wrote nothing. Without its catch, a throw in the first round
committed an empty transaction and `oncomplete` adopted nothing.

**Run again.** In a copy of `web/` every product function was ended at its first read, then its second, its
fourth and so on, and run again over fresh records with the ids it had been given: 4,215 functions and 8,820
repeats, under 1,369 of the web's tests, none of them a browser's or the engine's own. No `catch` took the
signal, and the one test that failed gives its function no views at all. One unreadable plan and three saves made
`reportUnreadablePlans` report 12 times instead of once.

**Rounds.** The JS reference ran the corpus's 586 step vectors with each confirmed row and spent id loaded
when first read, and each step evaluated again from its start after every load. The queue, the journal and
the cursors were in memory whole. Every vector still answers what
the corpus expects. Naming every row it met, no step takes more than four rounds of rows; ending at the first
missing row, a commit takes up to nine, and one of 4, 8 and 30 updates takes 6, 10 and 32. With each call of a
hook as a question of its own, an answer of 1, 8 and 64 results under a changed epoch takes 2, 9 and 65 rounds,
and a write map that moves 4 and 12 rows onto one key takes 5 and 13.

**The queue.** Over the reference's `SenderWait`, a `503` that asks for 30 s is heard one second into an open
transaction. Adopted outside a queue, in either order, the sender may push one second later. Prepared behind
the transaction, it waits out the 30 s.

**The trap.** The panic reached the host as `RuntimeError: unreachable`. The same instance then answered the next
call; a fresh module with its registry did so 0.8–1.3 ms later.

**Stripping.** The real build uses the CLI's `--remove-name-section`. A trap in the stripped module reports its
frames as `wasm-function[761]:0x5a7eb`, which the unstripped twin's names resolve.

**The lint.** In the trial's crate a handwritten `unsafe` block, a handwritten `#[unsafe(no_mangle)]` function
and `#[allow(unsafe_code)]` each fail to compile. A crate that exports an object of `Vec<Vec<u8>>` through
UniFFI 0.29.5 compiles under the same lint, and with a handwritten `unsafe` block does not.

**What the trial does not show.** The size, load and memory of a module with the replica's decisions in
it. A phone, or the slower disk of one. Safari itself: the WebKit here is Playwright's build.
A processor slower than this one's a quarter.
