# The sync server in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`S-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Designed, not built. The C++ server in `backend/platform` serves every product today. The
build order lives in the Rust tree (`t_b367a955fc55bdce`). Its step `implement-sync-server` opens the
build tree, and each node there lands as one pull request.

**Scope:** This document covers the server half of the sync engine as a Rust library in `packages/sync`:
- its crates and their dependency rule;
- its storage layout in PostgreSQL;
- its ports and the product binding;
- its admission, paging and live machinery;
- its concurrency and fault model;
- its performance budgets;
- how it proves conformance.

Each product's service links the library and serves one composition: roadmap first
([roadmap-service.md](roadmap-service.md)), then gym and journal.

**Not here:** What the engine does lives in [engine.md](engine.md): the wire, the registry, admission,
pulls, live frames, digests and retention. This document never restates a rule of engine.md. It says how
the Rust code is shaped to obey it, and cites the section. The client half, the Rust replica, is out of
scope and keeps its own nodes in the Rust tree.

## §1 Why a library

The owner ruled on 2026-12-12 that each product syncs on rails of its own. A product's service owns
its database, its process and its deploys, and the apps run one replica per product's rails. The
alternative was one engine process admitting every product, and its costs are visible in the C++
server:
- One `/v1/sync` request carries every product's scopes.
- One composition's version gates every product's clients.
- A product reads the engine's tables directly.
- Gym runs a second server clock.

The engine's rules stay product-neutral, so each service links the same library and plugs in only its
registry, its rules, its commands and its projections.

## §2 Principles

- **S-1 engine.md is the law.** The library implements the server half of engine.md and passes every
  server-role file of the golden corpus
  ([`packages/api-contract/sync/corpus`](../../packages/api-contract/sync/corpus/README.md)). Where the
  code and engine.md disagree, engine.md changes first, in the same pull request, with a corpus vector
  that pins the change, and the JS reference follows.
- **S-2 The library names no product.** No crate in `packages/sync` mentions roadmap, gym or journal.
  The only product it ships is the probe, the corpus's test product, and only as a test crate.
- **S-3 One write path.** Every row change, from a replica, a server door, a `beforePull` command or a
  maintenance sweep, goes through admission (engine.md §6.1) in one transaction and publishes after
  its commit. There is no second way to write a row.
- **S-4 Decisions are pure.** Every decision is a pure function of loaded state, the intent and a
  clock reading: shape, access, identity, guards, join, checks, serials, caps, apply, digest and
  paging. I/O happens only at the ports. Over the in-memory store the whole server is deterministic,
  which is what the corpus and the fuzzers run.
- **S-5 Everything is bounded.** Every queue, buffer, body, page, frame, retry and wait has a stated
  bound (§11), and crossing it answers a refusal or a `503`, never a slow death. Memory at peak is a
  sum of those bounds.
- **S-6 Wrong states do not compile.** Ids, scope keys, stamps, digests, cursors, canonical bytes and
  registry indices are newtypes, and a value that parses once is never re-parsed. Matches are
  exhaustive.
- **S-7 Cost is pinned, not hoped for.** Each operation has a fixed number of database round trips that
  does not grow with the number of rows it touches, and the tests assert that number exactly (§12.5).
  The read path never re-encodes a stored row.

## §3 Workspace

`packages/sync` is a Cargo workspace on the services' toolchain (`rust-version` and
`rust-toolchain.toml` as in `services/ai`), with `unsafe_code = "forbid"`, the lints of `AGENTS.md`
and its own `Cargo.lock`. A product service depends on its crates by path.

| Crate | Owns | May depend on |
|---|---|---|
| `sync_core` | JSON values and JCS, numbers, stamps and the HLC, ids, the registry and compositions, registers and joins, text merge, the scope digest, rows, cursors, limits and constants | nothing from the workspace; `sha2`, `base64`, `ryu-js`, `serde_json` (parsing only) |
| `sync_server` | admission, push, pull, hello, server-origin calls, engine commands, the live hub, maintenance, the ports and the product binding | `sync_core`, `tokio` (sync and time only), `tracing` |
| `sync_postgres` | the store port over PostgreSQL, the `sync` schema and its migrator | `sync_server`, `sync_core`, `sqlx` |
| `sync_http` | the doors: `/v1/sync/hello`, `push`, `pull` and the `live` socket, the body limits and the error envelope | `sync_server`, `sync_core`, `axum` |
| `sync_memory` | the store port in memory, and its codec to and from the corpus's server state | `sync_server`, `sync_core` |
| `sync_probe` | the probe product's binding (test-only) | `sync_server`, `sync_core` |
| `sync_conformance` | the corpus runner, the differential driver against the JS reference and the statement-budget harness (test-only) | every crate above |

`check-dependencies.sh` fails the build on any other edge, as in `services/subscriptions`. A
product service's domain crate depends on none of these: only its binding crate does
([roadmap-service.md §4](roadmap-service.md)).

```text
packages/sync/
  crates/
    core/src/        json.rs jcs.rs number.rs stamp.rs clock.rs id.rs registry.rs composition.rs
                     register.rs join.rs text.rs digest.rs row.rs cursor.rs limits.rs
    server/src/      engine.rs principal.rs refusal.rs
                     ports/       store.rs clock.rs product.rs publisher.rs
                     admission/   admit.rs shape.rs access.rs identity.rs guards.rs effects.rs join.rs
                                  check.rs serial.rs caps.rs apply.rs lifecycle.rs result.rs working.rs
                     actions/     push.rs pull.rs hello.rs call.rs sweep.rs
                     commands/    capture.rs restore.rs
                     live/        hub.rs socket.rs access.rs frame.rs
    postgres/src/    store.rs scopes.rs rows.rs revisions.rs replicas.rs results.rs requests.rs meta.rs
                     migrate.rs  (+ migrations/*.sql)
    http/src/        router.rs hello.rs push.rs pull.rs live.rs envelope.rs limits.rs
    memory/src/      store.rs state.rs
    probe/src/       binding.rs rules.rs commands.rs
    conformance/     src/ (runner, families, budgets)  tests/ (one binary)
  check-dependencies.sh
```

## §4 The core model (`sync_core`)

### §4.1 Values and canonical bytes

- `Json` is the library's own value type: null, bool, `Number`, string, array, object. A `Number` holds
  an `f64` that is finite and not negative zero. Integers on the wire are safe integers (engine.md
  §9.1), checked when parsed.
- `Canonical` is a byte string that the JCS encoder (RFC 8785) produced. The encoder is its only
  constructor besides the checked `Canonical::parse`, which rejects any input that does not re-encode
  to itself. Object keys sort by UTF-16 code units, as RFC 8785 requires. Records sort by the UTF-8 bytes
  of their ids' JCS, as the corpus requires. These are two different orders, and each has its own named
  function and its own test.
- Numbers serialize the ECMAScript way (`ryu-js`), so a stored row, its hash and every implementation
  agree on every byte.
- The encoder writes into one caller-owned `Vec<u8>` and builds no intermediate strings.

### §4.2 Stamps, ids and the registry

- `Stamp {ms, counter, actor}` parses once from its wire text (D-1). Its order is total and derived
  from its fields in that order. `Actor` is a small inline string.
- The server's HLC is `sync_core::clock::Hlc`, a pure value that `tick`s and `observe`s (engine.md
  §10.3). Time reaches it only as an argument.
- The registry is parsed and validated once at startup into `Registry`, which interns type, field and
  command names into `TypeId`, `FieldId` and `CommandId` (`u16` newtypes). Admission and paging compare
  indices and never strings. A registry that is ambiguous, for example two governing types, a field that
  is both server-written and client-lattice, or a duplicate name, MUST fail to load. Loading never takes
  the first match. A `Composition` binds one or more registries to a deployment's name and version
  window.
- `ScopeKey` (`acct:<A>/<product>`, `tree:<T>` or `acct:<A>/overlay/<T>`), `AccountId`, `ReplicaId`,
  `RequestId` and `RecordKey {type, id}` are newtypes. Each is built from validated parts only.

### §4.3 Registers, joins, text and the digest

- `Record` holds a row's life, born, lattice registers, text values and serial values, keyed by
  `FieldId` in a small sorted vector. `join(before, delta) -> after` is engine.md's `joinRecord`. It is
  pure, it allocates only for the fields it changes, and property tests prove it associative,
  commutative and idempotent.
- Text merge implements engine.md §6.11 (token diff3 bounded by `MERGE_WORK_CELLS`).
- `Digest` is a 256-bit unsigned integer held as four `u64` limbs, with `add` and `sub` modulo 2^256.
  `RowHash` is the SHA-256 of a row's `Canonical` page form (engine.md §6.12). A digest changes only by
  `digest - h(before) + h(after)`, and `h(before)` is read from storage, never recomputed (§5.1).
- `Cursor` is engine.md §9.4's cursor. It decodes strictly and re-encodes to itself, or it is
  undecodable.

## §5 Storage (`sync_postgres`)

### §5.1 The schema

The engine's tables live in the PostgreSQL schema `sync` of the product service's own database. A
product's tables live in a schema named after the product, which the engine never reads (R-7).

```sql
create table sync.meta (
  singleton  boolean primary key default true check (singleton),
  epoch      text    not null,
  created_at timestamptz not null default now()
);

create table sync.scopes (
  id          bigint generated always as identity primary key,
  key         text collate "C" not null unique,
  kind        sync.scope_kind not null,            -- product | tree | overlay
  owner       text collate "C" not null,
  governed_by bigint references sync.scopes (id),  -- an overlay's tree
  state       sync.scope_state not null,           -- alive | dead
  seq         bigint not null,
  counters    jsonb  not null,                     -- alive rows per capped type
  digest      bytea  not null check (octet_length(digest) = 32),
  open        boolean not null,                    -- the scope opens to readers (D-4)
  clock_ms    bigint not null,                     -- the greatest server stamp written here
  dead_at     bigint,
  created_at  bigint not null
);

create table sync.rows (
  scope_id bigint not null references sync.scopes (id),
  type     text collate "C" not null,
  id       bytea not null,                         -- JCS of the id: its bytes are its order
  seq      bigint not null,
  state    sync.row_state not null,                -- present | dead | spent
  wire     bytea not null,                         -- exactly what a page carries for this row
  body     bytea,                                  -- the full record, iff a dead row keeps fields
  hash     bytea check (octet_length(hash) = 32),  -- h(wire), iff the row counts in the digest
  rc       bigint not null,
  ru       bigint not null,
  primary key (scope_id, type, id)
);
create unique index rows_feed on sync.rows (scope_id, seq, type, id);

create table sync.accounts (
  id   text collate "C" primary key,              -- the platform's account id
  name text not null                              -- what a tree page's header shows (engine.md §6.7 step 6)
);

create table sync.text_revisions (...);  -- engine.md §6.11 bases, keyed (scope_id, type, id, field, rev)
create table sync.replicas (...);        -- engine.md §2.1
create table sync.results (...);         -- (replica, n)
create table sync.requests (...);        -- (account, request_id) and its parts
```

`body` is set only for a dead row of a revivable type, which keeps its fields while its page form is
thin. A row is loaded for a join as `coalesce(body, wire)`.

### §5.2 Why one row table

The C++ engine keeps one typed table per record type, with a column per field and a column per stamp.
That layout existed so gym and journal could be adopted in place. Its costs:
- every page merges up to fourteen tables and `sync_spent`;
- every field a registry adds needs a migration;
- the products' SQL reads the engine's columns.

Here a scope's feed is one range scan of `rows_feed` in exactly engine.md §6.7's order: seq, then
type, then the bytes of the id's JCS, with `collate "C"` making type order bytewise. A spent id is a
row in `state = spent`, so the scan never merges a second table. A page is the concatenation of stored
`wire` bytes, so the read path decodes nothing and encodes nothing.

Scope keys are interned to `bigint` ids, so the indexes carry eight bytes where a key would carry
twenty-five or more.

### §5.3 What products store

A product keeps its own read models, which engine.md §6.9 calls projections: its activity feed, its
listings and its media. They live in the product's own tables, and the product's `Projection` writes
them in the admitting transaction (§6.4). Nothing in `sync` references a product table and nothing
cascades between them. Deleting a scope is an explicit store operation with a product hook (§9.3).

### §5.4 Migrations

`sync_postgres::migrate(pool)` applies the library's numbered, forward-only SQL files under a session
advisory lock, recording them in `sync.migrations`. A product service runs it before its own
migrations, which own its own schema. The two ledgers never share version numbers.

## §6 Ports and the product binding (`sync_server::ports`)

### §6.1 Store

```rust
pub trait Store: Send + Sync + 'static {
    type Write<'a>: WriteTransaction where Self: 'a;
    type Read<'a>: ReadTransaction where Self: 'a;

    async fn write(&self) -> Result<Self::Write<'_>, StoreFault>;
    async fn read(&self) -> Result<Self::Read<'_>, StoreFault>;   // REPEATABLE READ, read only
}
```

- **Write transaction.** It exposes one repository per table: scopes, rows, revisions, replicas,
  results, requests and meta. Each repository reads and locks only its own table, and every call takes
  every key at once, as `= any($1)` or `unnest`. A `Batch` collects every write of an admission and
  `commit(batch)` issues one statement per table it touches. Then it commits.
- **Read transaction.** It exposes scope heads and `page(scope, after, budget)`, which streams stored
  `wire` bytes in feed order until the byte budget. It also exposes typed range reads for products:
  `rows(scope, type)` and `rows_by_ids(scope, type, ids)`, which return decoded `Record`s.
- **Static dispatch.** The engine is generic over `S: Store`. `sync_postgres` and `sync_memory` are its
  two implementations.

### §6.2 Clock, ids and publication

- `Clock` gives wall time in milliseconds. The engine owns the one `Hlc` of its process (R-10) and seeds
  it at startup from `max(clock_ms)` over `sync.scopes`, so a restart never stamps below what is stored.
- `Entropy` gives random bytes for an epoch and for any id the server mints at random.
- `Publisher` takes committed frames (§8.3). The in-process live hub implements it. It is the boundary
  engine.md §6.1 step 3.1 names `ChangeFeed`, and a later multi-process relay plugs in there.

### §6.3 Principal

Doors resolve a credential into a `Principal`, which is an account with its session or anonymous,
through the service's `Authenticator`. The library never parses a credential. A `Principal` carries
its session id and its expiry, so the live hub can close what a revocation or an expiry ends (§8.4).

### §6.4 The product binding

A product plugs in through one `Binding`, composed of named traits rather than a trait hierarchy.
The sketches here are illustrative: the code settles exact signatures, but not the boundaries.

```rust
pub struct Binding<S: Store, P: Projection<S>> {
    pub registry: Registry,
    pub rules: Box<dyn Rules>,                      // engine.md §6.1 steps 8 and 10, Appendix A
    pub commands: Vec<Box<dyn Command>>,            // one per product command
    pub projection: P,                              // product tables in the admitting transaction
}

pub trait Rules: Send + Sync {
    fn declare(&self, intent: &IntentView<'_>) -> Declared;                   // effect scopes
    fn check(&self, joined: &mut Joined<'_>) -> Result<(), Refusal>;          // derive, refuse, append
}

pub trait Command: Send + Sync {
    fn id(&self) -> CommandId;
    fn declare(&self, args: &Json, view: &IntentView<'_>) -> Declared;
    fn replay(&self, args: &Json, locked: &Locked<'_>) -> Option<Replay>;
    fn run(&self, args: &Json, scope: &mut CommandScope<'_>) -> Result<CommandOutcome, Refusal>;
}

pub trait Projection<S: Store>: Send + Sync {
    async fn write(&self, tx: &mut S::Write<'_>, committed: &Committed) -> Result<(), StoreFault>;
    async fn scope_purged(&self, tx: &mut S::Write<'_>, scope: &ScopeKey) -> Result<(), StoreFault>;
    async fn account_erased(&self, tx: &mut S::Write<'_>, account: &AccountId) -> Result<(), StoreFault>;
}
```

- **Locked state.** `Joined`, `Locked` and `CommandScope` give a product the locked rows and staged
  changes of the admission, decoded, and nothing else. A product reads more rows only through them,
  which locks those rows on demand as engine.md §6.1 step 3.6 allows.
- **Engine commands.** The capture and restore commands of engine.md §6.4 belong to the library
  (`commands/`). A registry that marks a command `engine: capture` or `engine: restore` gets them, so a
  product writes none of that code.

## §7 Admission (`sync_server::admission`)

### §7.1 One action, pure stages

`admit` is one async action. Its I/O is the port calls, and every decision is a pure stage between
them. The stages are engine.md §6.1's steps, named the same and in the same order:

| engine.md §6.1 | Stage | I/O before it |
|---|---|---|
| 1–2 | `shape::check` (types, fields, bounds, quanta, NUL, skew, clamps) | none |
| 3.1 | owner gate, then origin scope mutex (§7.2) | in-process |
| 3.2–3.5 | `access::refuse` | `BEGIN`; replica row or request lock; overlay tree `FOR KEY SHARE`; scope rows and argument trees in one ascending pass |
| 3.6 | — | advisory locks on fresh global ids, ascending |
| 4 | server-origin lookup (§9.1) | request row |
| 5–6 | `identity::apply` | lock the touched rows, one statement |
| 7 | `guards::hold` (replay first) | none |
| 8 | `effects::declare`, then the command | lock declared target scopes, ascending; load target rows |
| 9 | `join::run` (server stamps, text merge, `MAX_RECORD_BYTES`) | none |
| 10 | `check::run` (product rules, then `parent-dead`) | rows the rules ask for, on demand |
| 11 | `serial::assign` | none |
| 12 | `caps::check` | none |
| 13–14 | `apply::scopes` (seq, counters, rows, spent, `rc`/`ru`, digest) | none |
| 15 | `lifecycle::deaths` | lock the dying scopes: tree, then overlays, ascending |
| 16 | `result::store` | none (joins the batch) |
| 17 | `Batch` commit, projection, publication | one statement per table, then `COMMIT` |

- **The working set.** One admission owns a `Working` value: the locked scope heads and the loaded
  rows. Stages read it and add `Changes` to it, and no stage writes storage. `apply` turns `Changes`
  into a `Batch`: a row's new `wire`, `body`, `hash`, seq, `rc`/`ru`, and each scope's new head.
- **Step R.** Engine.md's step R is one function, `refuse::store`. It rolls back, then writes the
  refusal's result in a new transaction.

The rejected alternative is a sans-IO state machine that yields lock and load requests. It is equally
pure, but it reads as a protocol interpreter rather than as engine.md's steps. An async pipeline over a
port is just as deterministic over `sync_memory`, so the corpus loses nothing (R-4).

### §7.2 Locks

Locks follow engine.md §6.1 step 3's order and nothing else:

1. **The owner gate.** A striped set of 4 096 async mutexes keyed by the hash of the scope's owner
   account, taken with `LOCK_TIMEOUT_MS`.
2. **The origin scope mutex.** A second striped set of 4 096, keyed by the hash of the scope key, also
   taken with `LOCK_TIMEOUT_MS`. Both stay held through commit and publication.
3. **PostgreSQL locks:** the replica row or the request's advisory lock; the overlay's tree `FOR KEY
   SHARE`; scope and argument-tree rows in one ascending-key pass; fresh global ids ascending; the rows;
   declared targets ascending; lifecycle scopes, tree first.

Stripes keep the gates' memory constant whatever the number of accounts. A collision only serializes
two admissions that could have run side by side. Every PostgreSQL lock is taken in one statement per
step, ordered by key, under `SET LOCAL lock_timeout`.

This is one admitting process, as engine.md §6.1 step 3.1 contracts. The in-process gates make it
fast, and the PostgreSQL locks make it correct. A second process, such as a maintenance tool, takes the
same row locks and so cannot corrupt a scope.

### §7.3 Faults and retries

Engine.md §6.6 classifies every failure, and `StoreFault` carries that class from the adapter:
- **Transient:** a deadlock, a serialization failure, a lock timeout or a lost connection before
  commit. The action retries from the top, which means it loads, decides and writes again, up to the
  spec's bound with jittered backoff inside `PUSH_WORK_MS`. Then it answers `503 unavailable` with
  `retryAfterMs`.
- **Poison:** an intent that faults `K_POISON` times is answered `internal`, as engine.md says.
- **Technical:** any other fault rolls back and answers `internal`.

A fault after `COMMIT` but before publication loses only frames. Clients recover them by pulling
(engine.md §7.5), so publication is never retried.

### §7.4 Round trips

An admission costs a fixed number of statements: one per lock step it needs, one to lock its rows, one
per table in the batch, and `BEGIN` and `COMMIT`. That number does not depend on how many deltas,
rows or scopes the intent touches. `sync_conformance` asserts the exact number for each operation from
`budgets.json`, and a change that adds a statement changes that file in review (§12.5).

## §8 Doors (`sync_server::actions`, `sync_http`)

### §8.1 Hello, push and pull

- **Order of checks.** Each door checks engine.md §9.1's envelope in order: credential, size measured
  while the body streams and before it is parsed, shape, then version. It answers with engine.md §9.6's
  closed list of codes.
- **Push** (§6.2). It reads `serverNow` once and admits each intent in turn, each in its own
  transaction.
- **Pull** (§6.7). It runs each requested scope in one `REPEATABLE READ` transaction: the access check,
  any `beforePull` commands first and in their own admissions, the head, and the page.
  - A page is assembled into one buffer from stored `wire` bytes.
  - `PULL_PAGE_BYTES` is checked as each row is appended, against its known length.
  - The page's `seq` and `digest` are the head's in the same snapshot.
- **Hello** (§9.2). It answers from one read snapshot. It adds `composition`, the deployment's
  composition name, so a replica pointed at the wrong rails stops before it pulls (R-9).

### §8.2 The live hub (`sync_server::live`)

- **Subscribers.** The hub keeps, for each scope, the sockets subscribed to it, and for each socket,
  its principal, its subscriptions and a bounded outbound queue: `LIVE_QUEUE_FRAMES` frames or
  `LIVE_QUEUE_BYTES` bytes. The hub's maps are sharded by scope.
- **Access.** Access is in memory, as engine.md §6.8 requires. Each scope's owner, `open` and state are
  loaded at the first `sub`. Every commit that writes an `opens` field or kills a scope updates them,
  before the commit's frames go out. When access changes, the hub sends `not-found` and drops the
  subscription.

### §8.3 Publication

- **When.** Publication runs at step 17, after `COMMIT` and while the owner gate and origin mutex are
  still held, so a scope's frames leave in seq order.
- **Encoding.** A frame's rows are encoded once per publication. Only `as` differs between sockets, so
  the frame is assembled once for each distinct principal among the scope's subscribers.
- **Bounded enqueue.** Enqueueing never waits. A socket whose queue is full is closed, so its replica
  reconnects and pulls (engine.md §7.5). A slow reader never holds an admission and never grows memory
  (R-11).
- **Order.** The frame order is engine.md §6.8's: origin first, then other changed scopes by key, then
  lifecycle deaths.

### §8.4 Credentials ending

- **Expiry.** A socket is closed when its principal's credential expires. The expiry is checked before
  every frame and `sub` answer, and a timer closes an idle socket.
- **Revocation.** `Engine::revoke(session)` closes every socket of that session before it returns. It
  is the one revocation path engine.md §6.8 requires. A product service calls it from its internal door
  (roadmap-service.md §8.5).
- **Keepalive.** `ping` is answered at once with `pong`. An idle socket stays open for at least
  `LIVE_PING_MS + LIVE_PONG_MS`.

## §9 Server-origin calls and maintenance

### §9.1 Calls

`Engine::call` is engine.md §6.3: requests deduplicated by `(account, requestId)`, a lease, parts
`requestId#k`, and a builder that reads under the scope lock.
- A builder implements `IntentBuilder::build(&self, view: &Locked<'_>) -> Result<Built, Refusal>`.
- It reads only locked state, so an MCP tool's reads and writes come from one snapshot.
- A call's admits run in order and stop at the first refusal.

### §9.2 Epoch

`sync.meta.epoch` is drawn from `Entropy` when the schema is created. `sync-epoch rotate --expect
<epoch>` is the only way to change it (engine.md §7.5): a binary in `sync_postgres` that refuses unless
the stored epoch equals `--expect`.

### §9.3 Retention

The C++ server never ran G3, G4 or G5 (engine.md §6.10). The library runs them from its first release,
as `actions::sweep`:
- **G3:** delete replicas unseen for `REPLICA_GC`, with their results.
- **G4:** delete requests older than `REQUEST_RETENTION`.
- **G5:** a scope dead for `SCOPE_HORIZON` loses its rows, its digest becomes 0, and its scope row
  stays. Before deleting, it calls the product's `Projection::scope_purged` hook in the same
  transaction, so the product drops what it keyed by that scope.

Each sweep is a batch of at most `SWEEP_BATCH` keys in one transaction, run by a scheduled task
holding a session advisory lock. Sweeps never contend with admission beyond the rows they delete.

### §9.4 Accounts

Accounts belong to the platform, and the C++ backend owns them. A product service holds only what
its engine needs: each owner's display name for a page's `header` and a key for `owner`. Two
operations keep that copy:
- **`Engine::put_account(id, name)`** upserts the account. The platform calls it on sign-up and on a
  rename, through the product service's internal door.
- **`Engine::erase_account(id)`** runs in one transaction:
  - deletes every scope the account owns, with its rows and revisions;
  - deletes every overlay governed by those trees, whoever owns it;
  - deletes the account's replicas, results and requests;
  - calls the product's `Projection::account_erased` hook;
  - closes the account's sockets.

  It is idempotent: an absent account answers as erased.

### §9.5 Digest audit

`sync-digest audit` recomputes every scope's digest from its rows in a read snapshot and reports each
scope whose stored digest differs. It is a tool, never a repair path. Engine.md has no repair, and a
mismatch is a defect to find.

## §10 Observability

- **Spans.** Every door and every admission stage is a `tracing` span named
  `sync.<door>.<stage>`, with bounded fields: product, scope kind, outcome code, row count and byte
  count. Content, ids and credentials are never fields.
- **Metrics:**
  - door latency histograms;
  - lock wait per gate;
  - statements per operation;
  - transient retries;
  - poison answers;
  - live sockets, subscriptions, queue depth and slow-consumer closes;
  - sweep counts.
- **Reports.** The service reports `503 unavailable` once per window, as engine.md §9.6 says the C++
  server does. Client-visible refusals are never reported as failures.

## §11 Bounds

Engine.md §9.7 and Appendix B fix the protocol limits. The library adds only bounds on its own
resources. Each is a constant in `sync_core::limits`, and a test pins it.

| Bound | Value | Effect when reached |
|---|---|---|
| `ADMISSION_SLOTS` | the store's pool size | an admission waits at most `LOCK_TIMEOUT_MS` for a slot, then answers `503 unavailable` |
| `LIVE_QUEUE_FRAMES` / `LIVE_QUEUE_BYTES` | 256 / 4 MiB per socket | the socket is closed |
| `LIVE_SOCKETS` | 4 096 per process | the upgrade answers `503` |
| `SWEEP_BATCH` | 500 keys | the sweep continues in the next transaction |
| Owner gate and scope mutex stripes | 4 096 each | — |

## §12 Conformance and tests

### §12.1 The corpus

`sync_conformance` discovers every file of the golden corpus and runs every server-role and all-role
file (corpus README, "Role"). It fails on a file it finds no runner for, on a runner whose file has
vanished, and on any skipped vector. Server state is seeded and dumped through `sync_memory`'s codec,
which is exactly the corpus's state JSON. Each file is also run against `sync_postgres` on a scratch
database, so both stores pass the same vectors.

### §12.2 The JS reference as oracle

`sync_conformance` drives the JS reference server
(`packages/api-contract/sync/reference/server`) as a subprocess over JSON lines. Seeded random
intents, from replicas and server origins and over the probe and each linked product, are applied to
both servers. After every step it compares results, pages, heads and digests byte for byte. A
disagreement prints the seed and the shortest failing prefix.

### §12.3 Properties

- Joins are associative, commutative and idempotent.
- The incremental digest equals the full recomputation after any admission sequence.
- A cursor round-trips.
- Pages partition a scope's feed for every page budget, with no gap and no duplicate.
- The decision stages are deterministic for a fixed clock.

### §12.4 PostgreSQL

On a real PostgreSQL these tests show that the locks hold and every failure rolls back completely:
- concurrent pushes from one replica, competing writers in one scope, and cross-owner overlay writes
  against a tree's death, with zero deadlocks outside the step-15 cases engine.md allows;
- a fault injected at every statement of an admission, after which nothing is written and nothing is
  published.

### §12.5 Budgets

`budgets.json` names, for each operation, its exact statement count, and the harness counts statements
through the store. Latency budgets are measured by a `criterion` suite and a load test in CI:
- decision stages on the memory store, per intent of 16 deltas: p99 ≤ 100 µs;
- push of one intent on a local PostgreSQL: p99 ≤ 10 ms;
- a 1 MiB boot page from a 10 000-row scope: p99 ≤ 20 ms;
- one frame to 1 000 subscribers: ≤ 2 ms.

CI fails at twice a budget, which catches a regression of shape rather than noise. Statement counts are
exact.

### §12.6 Mutants

`cargo mutants` runs on `sync_core` and `admission/` in their own `CARGO_TARGET_DIR`. A mutant that
survives the suite is either a test to write or dead code to delete.

## §13 Rulings

- **R-1 Placement.** The library is a workspace at `packages/sync`, beside the contract it implements.
  The replica half joins it later as its own crates.
- **R-2 One row table.** Generic rows in their page form replace typed per-type tables (§5.2). Products
  query their own projections, never engine rows by field.
- **R-3 Stored page form.** A row is stored as the bytes a page carries, with its hash. Pages
  concatenate stored bytes, and digests subtract stored hashes.
- **R-4 Async pipeline over ports.** It was chosen over a sans-IO state machine (§7.1).
- **R-5 `sqlx`.** It is the house driver. Batching by `unnest` and `= any` fixes the round trips, and
  the tests pin them. Pipelining with `tokio-postgres` was not taken.
- **R-6 One admitting process.** In-process striped gates are the fast path, PostgreSQL locks are the
  authority, and `Publisher` is the relay boundary.
- **R-7 Schemas apart.** The engine lives in schema `sync` and a product in its own. The engine never
  reads product tables, a product never reads `sync` tables except through the store port, and there is
  no cross-schema cascade.
- **R-8 Retention from day one.** G3, G4 and G5 run as sweeps.
- **R-9 Hello names its composition.** This is additive to engine.md §9.2. A replica compares it with
  its own composition and stops on a mismatch. The C++ server answers `windmill` until it composes
  nothing.
- **R-10 One clock per process.** The engine owns it, and nothing else stamps.
- **R-11 Slow readers are closed.** A full socket queue closes the socket. It is never an unbounded
  buffer.
- **R-12 Strict registries.** An ambiguous registry fails to load.
