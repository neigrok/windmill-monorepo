# The sync server in Rust

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`S-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Being built in `packages/sync`, whose [ARCHITECTURE.md](../../packages/sync/ARCHITECTURE.md)
says what exists. The roadmap service runs it; gym's and journal's are being built on it. The build order
lives in the Rust tree (`t_b367a955fc55bdce`). Its step `implement-sync-server` opens the build tree,
and each node there lands as one pull request.

**Scope:** This document covers the server half of the sync engine as a Rust library in `packages/sync`:
- its crates and their dependency rule;
- its storage layout in PostgreSQL;
- its ports and the product binding;
- its admission, paging and live machinery;
- its concurrency and fault model;
- its performance budgets;
- how it proves conformance.

Each product's service links the library and serves one registry: roadmap first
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
- One version gates every product's clients.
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
  The only product it ships is the probe, the corpus's test product, and only as a test crate. The
  conformance ledger (§12.1) names corpus files by path, `gym/admit.json` among them: that is data
  naming data, not product logic.
- **S-3 One write path.** Every row change goes through admission (engine.md §6.1) in one transaction
  and publishes after its commit, whether it comes from a replica, a server door or a `beforePull`
  command. Three operations write outside admission, and each is named, runs inside the service's own
  process, and tells the live hub what it did:
  - G5's purge of a dead scope (§9.3);
  - `erase_account` (§9.4);
  - `import`, which loads an empty store from another server (§9.6).

  No other process writes a row while the service runs, and a tool that writes the store runs only while no
  service does (§9.2).
- **S-4 Decisions are pure.** Every decision is a pure function of loaded state, the intent and a
  clock reading: shape, access, identity, guards, join, checks, serials, caps, apply, digest and
  paging. I/O happens only at the ports. Over the in-memory store the whole server is deterministic,
  which is what the corpus and the fuzzers run.
- **S-5 Everything is bounded.** Every queue, buffer, body, page, frame and wait has a stated bound
  (§11), and crossing it answers a refusal or a `503`, never a slow death. Memory at peak is a sum of
  those bounds.
- **S-6 Wrong states do not compile.** Ids, scope keys, stamps, digests, cursors, canonical bytes and
  registry indices are newtypes, and a value that parses once is never re-parsed. Matches are
  exhaustive.
- **S-7 Cost is pinned, not hoped for.** An operation's database round trips are a fixed function of
  its shape: the scopes it locks, its discovery passes and the on-demand reads its rules make. They
  never depend on how many rows it touches. The tests assert the exact count for each corpus scenario
  (§12.5), and the read path never re-encodes a stored row.

## §3 Workspace

`packages/sync` is a Cargo workspace on the services' toolchain (`rust-version` and
`rust-toolchain.toml` as in `services/ai`), with `unsafe_code = "forbid"`, the lints of `AGENTS.md`
and its own `Cargo.lock`. A product service depends on its crates by path.

| Crate | Owns | May depend on |
|---|---|---|
| `sync_core` | JSON values and JCS, numbers, stamps and the HLC, ids, the registry, registers and joins, text merge, the scope digest, rows, cursors, limits and constants | nothing from the workspace; `sha2`, `base64`, `ryu-js` |
| `sync_server` | admission, push, pull, hello, server-origin calls, engine commands, the live hub, maintenance, the engine runtime, the ports and the product binding | `sync_core`, `tokio`, `tracing` |
| `sync_postgres` | the store port over PostgreSQL, the `sync` schema and its migrator, the import, and the store's tools and their binaries | `sync_server`, `sync_core`, `sqlx`, `tokio` (the binaries' runtime), `futures-util` (a statement's stream of rows) |
| `sync_http` | the doors `/v1/sync/hello`, `push`, `pull` and `live`, what their requests may hold, the connections they come over, the live sockets upgraded from them and the stop | `sync_server`, `sync_core`, `axum`, `hyper`, `hyper-util`, `http-body`, `http-body-util`, `bytes`, `form_urlencoded`, `futures-util`, `tokio`, `tokio-tungstenite`, `tokio-util`, `tracing` |
| `sync_memory` | the store port in memory, and its codec to and from the corpus's server state | `sync_server`, `sync_core` |
| `sync_probe` | the probe product's binding, and its storage over the memory store and over PostgreSQL (test-only) | `sync_server`, `sync_memory`, `sync_postgres`, `sync_core`, `sqlx` |
| `sync_conformance` | the corpus runner, the differential driver against the JS reference, the statement-budget harness, the latency load test and the scratch databases of tests (test-only) | every crate above, `sqlx`, `tokio`, `futures-util` |

`check-dependencies.sh` fails the build on any other edge, as in `services/subscriptions`. It also reads the
product crates it lists, today `sync_probe` alone, and fails where one names a `sync.*` table, an advisory lock or
an engine module of `sync_postgres` (§5.3); a service's own product crate is read by that service's script, through
the same `check-product-source.pl`. A product's own crate, in `packages/products`, depends on none of these: only its service's
binding crate does
([roadmap-service.md §4](roadmap-service.md)).

```text
packages/sync/
  crates/
    core/src/        json.rs jcs.rs number.rs stamp.rs clock.rs id.rs seq.rs
                     record.rs versions.rs delta.rs join.rs row.rs digest.rs cursor.rs limits.rs errors.rs
                     declarations/  registry.rs types.rs fields.rs identity.rs domain.rs values.rs
                                    commands.rs products.rs names.rs pattern.rs leaves.rs reader.rs
                     text/          tokens.rs script.rs edit.rs diff3.rs merge.rs
    server/src/      engine.rs envelope.rs access.rs pages.rs push.rs hello.rs retention.rs refusal.rs threads.rs
                     client.rs errors.rs erasure.rs fence.rs revisions.rs
                     ports/       store.rs clock.rs product.rs call.rs inverse.rs publisher.rs principal.rs
                                  before_pull.rs
                     admission/   admit.rs sender.rs requests.rs bounds.rs shape.rs delta_shape.rs access.rs
                                  identity.rs guards.rs effects.rs command.rs restore_shape.rs restore.rs
                                  evidence.rs generated.rs locked.rs join.rs check.rs serial.rs caps.rs
                                  apply.rs lifecycle.rs result.rs scoped_receipt.rs working.rs gates.rs
                                  scopes.rs rows.rs
                     actions/     push.rs pull.rs before_pull.rs hello.rs call.rs open_live.rs sweep.rs
                                  erase_account.rs put_account.rs fence_account.rs release_fence.rs
                     live/        hub.rs audience.rs roster.rs socket.rs inbox.rs subscriber.rs outbox.rs
                                  frame.rs metrics.rs
    postgres/src/    store.rs scopes.rs rows.rs revisions.rs replicas.rs results.rs requests.rs meta.rs
                     accounts.rs account_fences.rs erased_accounts.rs columns.rs errors.rs migrate.rs
                     visibility.rs claims.rs scope_sums.rs
                     import/      form.rs checks.rs open_scope.rs record_rules.rs trees.rs import_store.rs
                                  errors.rs
                     tools/       rotate_epoch.rs audit_digests.rs rebuild_visibility.rs database.rs
                     bin/         sync-epoch.rs sync-digest.rs sync-visibility.rs
                     (+ migrations/0001_sync.sql 0002_boot_and_visible.sql 0003_children.sql 0004_alive_rows.sql
                      0005_proven_texts.sql 0006_retention.sql 0007_proven_texts_and_visibility.sql
                      0008_erased_accounts.sql 0009_held_epoch.sql 0010_refs.sql
                      0011_owned_refs.sql 0012_account_fences.sql 0013_revision_budget.sql 0014_replaced_texts.sql)
    http/src/        doors.rs actions.rs head.rs exchange.rs allowance.rs answer.rs line.rs
                     connections.rs places.rs deadline.rs written.rs errors.rs
                     routes/      hello.rs push.rs pull.rs live.rs
                     live/        handshake.rs socket.rs sockets.rs
    memory/src/      store.rs tables.rs state.rs gates.rs clock.rs publisher.rs credentials.rs
                     session_replicas.rs errors.rs
    probe/src/       binding.rs tables.rs memory.rs postgres.rs rules.rs elsewhere.rs projection.rs fields.rs
                     errors.rs  (+ migrations/0001_probe.sql 0002_findings.sql)
                     commands/    dispatch.rs arguments.rs start.rs end.rs tick.rs copy.rs branch.rs
                                  unbranch.rs sprout.rs adopt.rs
    conformance/     src/ (runner, stores, relay, scratch_database, families, budgets, latency,
                          bin/latencies)  benches/  budgets.json
                     tests/ (corpus/, admission/, live/, doors/: a binary each)
  check-dependencies.sh
  check-product-source.pl
```

## §4 The core model (`sync_core`)

### §4.1 Values and canonical bytes

- `Json` is the library's own value type: null, bool, `Number`, string, array, object. A `Number` holds
  an `f64` that is finite and not negative zero. Integers on the wire are safe integers (engine.md
  §9.1). The parser keeps any finite literal, and the typed decoder that reads an integer field checks
  `Number::safe_integer()`.
- `Canonical` is the text that the JCS encoder (RFC 8785) produced. The encoder is its only
  constructor besides two that prove a text: `Canonical::parse`, which rejects any input that does not
  re-encode to itself, and `Canonical::proven`, which takes a stored text only with the sha256 kept for
  it and rejects any text that hashes to another. Object keys sort by UTF-16 code units, as RFC 8785
  requires. Records sort by the UTF-8 bytes of their ids' JCS, as the corpus requires. These are two
  different orders, and each has its own named function and its own test.
- Numbers serialize the ECMAScript way (`ryu-js`), so a stored row, its hash and every implementation
  agree on every byte.
- The encoder writes into one caller-owned `String` and builds no intermediate strings. A `Canonical`
  gives its `String` up whole (`into_string`) to a writer that takes it, such as a live socket's, so no text
  is copied on its way out.

### §4.2 Stamps, ids and the registry

- `Stamp {ms, counter, actor}` parses once from its wire text (D-1). Its order is total and derived
  from its fields in that order. `Actor` is a small inline string.
- The server's HLC is `sync_core::clock::Hlc`, a pure value that `tick`s and `observe`s (engine.md
  §10.3). Time reaches it only as an argument.
- The registry is parsed and validated once at startup into `Registry`, which interns type, field and
  command names into `TypeId`, `FieldId` and `CommandId` (`u16` newtypes). Admission and paging compare
  indices and never strings. A registry that is ambiguous, for example two governing types, a field that
  is both server-written and client-lattice, or a duplicate name, MUST fail to load. Loading never takes
  the first match. A service serves one registry.
- `ScopeKey` (`acct:<A>/<product>`, `tree:<T>` or `acct:<A>/overlay/<T>`), `AccountId`, `ReplicaId`,
  `RequestId` and `RecordKey {type, id}` are newtypes. Each is built from validated parts only.

### §4.3 Registers, joins, text and the digest

- `Record` is a record of one declaration, which it carries as an `Arc<TypeDecl>`: its life, born and
  lattice registers, its text values and its serial values, keyed by the declaration's own fields in
  small sorted vectors. A registry is what the engine reads of its document: `RegistryFingerprint`, the
  first 128 bits of the SHA-256 of the canonical text of that reading (no `$schema`, and products, types
  and commands each keyed by name, since ids are given by name and never by place), is carried by the
  registry and by each of its type and field declarations. So every load of one document, and of one
  that reorders its types or commands, is one registry, and two documents the engine reads apart never
  alias; any other array keeps its order in the fingerprint, so reordering one is another registry. A
  write of another type's field is refused, naming the type and the field, and one of another
  registry's, naming both fingerprints too. A read through any load of the record's registry finds its
  fields, and finds nothing for a field the record lacks, another type's included. Every meeting of two
  registries the engine can see is refused: `Binding::new` refuses a product part that answers another
  (`BindingError::ForeignPart`), `Engine::new` and `EngineActions::new` a store of another
  (`BindingError::ForeignRegistry`), every read port, the product's and the store's, a declaration of
  another (`FaultCause::ForeignRead`), `EffectShape` an effect of another (`FaultCause::ForeignEffect`),
  and both stores a row of another on `apply` and `commit`, as `MemoryStore::new` refuses tables holding
  one (`FaultCause::ForeignRow`). A read of another registry's field, and `Record::opens` under another
  registry, is a precondition the engine cannot check: a part that answers one registry and reads a row
  it found honestly by a field of another reaches it, as does a caller holding two registries. It stops
  at a `panic!` worded from the type, the field and both fingerprints, never a silent default; admission
  runs every part inside `Panic::catch`, so the intent is a counted `FaultCause::Panicked` fault, whose
  place the process's panic hook tells, and the process goes on. `Delta` is a partial record of one declaration, and `Row`
  a record in its place (`id`, `seq`, `rc`, `ru`) with its page form and, for a dead row of a revivable
  type, its `body`. `Joined::new(before, delta)` is engine.md's `joinRecord`. It is pure, refuses a
  delta of another registry, naming both fingerprints, or of another type, allocates nothing for a delta
  that loses or ties (but for comparing two different container values at a stamp tie) and only for the
  fields it changes otherwise, and property tests prove it associative, commutative and idempotent.
  `Record::encode()` writes a record by its own declaration. Nothing recurses on a value's depth past
  what `JSON_MAX_DEPTH` keeps within a 2 MiB thread.
- Text merge implements engine.md §6.11 (a word diff3, its scripts bounded by `MERGE_CHANGES`).
- `Digest` is a 256-bit unsigned integer held as four `u64` limbs, with `add_hash` and `sub_hash`
  modulo 2^256.
  `RowHash` is the SHA-256 of a text a row stores: h(row) is that of a present row's page form
  (engine.md §6.12). A digest changes only by `digest - h(before) + h(after)`, and `h(before)` is the hash
  kept in storage, which proves the text it is read with (§7.4).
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
  visibility text    not null default '{}',       -- the rule each type's `visible` follows, {type: rule}
  created_at timestamptz not null default now()
);

create table sync.accounts (
  id         text collate "C" primary key,        -- the platform's account id
  name       text not null,                       -- what a tree page's header shows (engine.md §6.7 step 6)
  name_order bigint not null default 0            -- migration 0012: the order the platform sent the name in, §9.4
);

create table sync.erased_accounts (                -- migration 0008: kept for good, §9.4
  mark bytea primary key check (octet_length(mark) = 32)  -- sha256 of an erased account's id
);

create table sync.account_fences (                 -- migration 0012: a link's fence at its order, §9.4
  mark        bytea primary key check (octet_length(mark) = 32),  -- sha256 of the account's id
  fence_order bigint not null check (fence_order > 0),            -- the order the platform drew for the link
  standing    boolean not null                                    -- false once released: the order's high-water mark
);

create table sync.scopes (
  id          bigint generated always as identity primary key,
  key         text collate "C" not null unique,
  kind        sync.scope_kind not null,            -- product | tree | overlay
  owner       text collate "C" not null,
  tree        text collate "C",                    -- a tree's or an overlay's tree id, from its key
  governor_scope text collate "C",                 -- a tree's governing record: its scope's key,
  governor_type  text collate "C",                 -- and its type; its id is the tree id
  state       sync.scope_state not null,           -- alive | dead | purged
  seq         bigint not null,
  counters    jsonb  not null,                     -- alive rows per capped type
  digest      bytea  not null check (octet_length(digest) = 32),
  open        boolean not null,                    -- the scope opens to readers (D-4)
  clock_ms    bigint not null,                     -- the greatest ms of a server stamp stored here
  dead_at     bigint,                              -- none iff alive
  constraint scopes_died check ((state = 'alive') = (dead_at is null))
);
create index scopes_dead on sync.scopes (dead_at, key) where state = 'dead';  -- G5's keys (§9.3)

create table sync.rows (
  scope_id bigint not null references sync.scopes (id),
  type     text collate "C" not null,
  id       bytea not null,                         -- JCS of the id: its bytes are its order
  seq      bigint not null,
  state    sync.row_state not null,                -- present | dead | spent
  wire     bytea not null,                         -- exactly what a page carries for this row
  hash     bytea not null check (octet_length(hash) = 32),  -- sha256 of wire: h(row) of a present row
  body     bytea,                                  -- the full record, iff dead and revivable
  body_hash bytea check (octet_length(body_hash) = 32),     -- sha256 of body, iff there is one
  rc       bigint,                                 -- none iff spent
  ru       bigint,
  boot     boolean not null,                       -- in a boot: present, or derived and dead or spent
  visible  boolean not null,                       -- a present row's record is visible (engine.md §7.6)
  parent   bytea,                                  -- JCS of the id its parent field names, if any
  refs     bytea[],                                -- an alive row's entries by ref, if it names any
  primary key (scope_id, type, id),
  constraint rows_refs_present check (refs is null or (state = 'present' and cardinality(refs) > 0))
);
create unique index rows_feed on sync.rows (scope_id, seq, type, id);
create index rows_boot on sync.rows (scope_id, seq, type, id) where boot;
create index rows_visible on sync.rows (scope_id, type, ru) where visible;
create index rows_children on sync.rows (scope_id, type, parent, id) where parent is not null;
create index rows_alive on sync.rows (scope_id, type, id) where state = 'present';
create index rows_refs on sync.rows using gin (refs) with (fastupdate = off) where refs is not null;
create index rows_global on sync.rows (type, id);  -- engine.md §4.2: a global id, in any scope
create index scopes_overlays on sync.scopes (tree) where kind = 'overlay';  -- a tree's overlays

create table sync.row_serials (        -- engine.md §6.1 step 11's peers: alive rows' set serials
  scope_id bigint not null,
  type     text collate "C" not null,
  id       bytea not null,
  field    text collate "C" not null,              -- the serial field
  grp      bytea not null check (octet_length(grp) = 32),  -- sha256 of its serialNext JCS
  serial   bigint not null check (serial > 0),
  primary key (scope_id, type, id, field),         -- a row's entries, replaced by its next write
  foreign key (scope_id, type, id) references sync.rows (scope_id, type, id) on delete restrict
);
create index row_serials_groups on sync.row_serials (grp, scope_id, type, field, serial);

create table sync.text_revisions (     -- engine.md §6.11 bases, the texts that writes replaced (§6.4)
  scope_id bigint not null references sync.scopes (id),
  type     text collate "C" not null,
  id       bytea not null,
  field    text collate "C" not null,
  rev      bigint not null,
  text     bytea not null,                         -- UTF-8 bytes: text refuses U+0000
  text_hash    bytea not null check (octet_length(text_hash) = 32),     -- its sha256
  archived_at  bigint not null,                    -- ms: when an admission replaced it, by that admission's clock
  text_bytes   integer not null generated always as (octet_length(text)) stored,
  primary key (scope_id, type, id, field, rev) include (archived_at, text_bytes)
);
create table sync.replicas (             -- engine.md §2.1
  id        text collate "C" primary key,
  account   text collate "C" not null,
  last_n    bigint not null,
  last_seen bigint not null                        -- its account's last push, to LAST_SEEN_STEP (G3)
);
create index replicas_seen on sync.replicas (last_seen, id);             -- G3's keys
create table sync.results (              -- (replica, n), with the fault count of §6.6
  replica text collate "C" not null,
  n       bigint not null,
  digest  bytea not null check (octet_length(digest) = 32),
  result  text,                                    -- canonical JSON text; none while it faults
  faults  bigint not null,
  result_hash bytea check (octet_length(result_hash) = 32),  -- sha256 of result, iff there is one
  primary key (replica, n)
);
create table sync.requests (             -- (account, request_id) and its parts
  account    text collate "C" not null,
  request_id text collate "C" not null,
  digest     bytea not null check (octet_length(digest) = 32),
  state      sync.request_state not null,          -- running | done
  result     text,                                 -- canonical JSON text, iff done
  started_at bigint not null,
  parts      text not null,                        -- canonical JSON text: [{k, result}]
  result_hash bytea check (octet_length(result_hash) = 32),  -- sha256 of result, iff there is one
  parts_hash  bytea not null check (octet_length(parts_hash) = 32),
  primary key (account, request_id)
);
create index requests_started on sync.requests (started_at, account, request_id);  -- G4's keys
```

- **`body`** is set only for a dead row of a revivable type, which keeps its fields while its page
  form is thin. A row is loaded for a join as `coalesce(body, wire)`. A dead row of a type that does
  not revive keeps no field, so its thin `wire` is the whole record.
- **Governors.** An overlay's tree is read from its key. A tree keeps the address of the record that
  governs it, whose id is the tree's own id. The governing scope is kept by key, not by id: a tree
  may stand while its governing scope has no head (the corpus seeds such states).
- **`spent` rows** count as absent for `rc`: a keyed record that becomes alive again over its spent
  row takes `rc := serverNow`, as a new row does.
- **`row_serials`** exists because a row is stored as opaque `wire` bytes: a group's greatest serial
  could otherwise only be found by decoding every peer, a read that grows with the group (and
  `jsonb` refuses U+0000). The rows statement of a commit keeps it, in a data-modifying CTE that
  replaces each written row's entries: a present row holds one per serial it has set; a dead or
  spent row, or an unset serial, holds none. That rule is `Record::peer_serials`, which both stores
  take from the write: a `Batch` takes each row as a `RowWrite` built from the `Row` its writer
  holds (§6.1), which carries the answer, so neither a commit nor a read decodes a row for it. An
  entry's `grp` is the sha256 of `Record::serial_next` (the JCS of its `serialNext`
  registers, absent ones left out), taken by SQL's `sha256()` on the write and on the probe alike: a
  `serialNext` value is as long as its field allows, and a B-tree entry must fit a third of a page.
  `find_max_serials` reads a group's greatest as one backward probe of `row_serials_groups`, whatever
  its size, and the primary key's `(scope_id, type, id)` prefix finds a row's entries for its next
  write and for its delete, which has PostgreSQL look for an entry that still names the row. That look-up
  is planned for the average scope, so the group's index starts with `grp`: one that started with
  `scope_id` would cost the same on paper wherever most scopes hold one entry, and would read a large
  scope's every entry for each row it loses. The foreign key is `on delete restrict` for the same reason:
  without it PostgreSQL also looks for another row of the same key, and may do so through `rows_global`,
  past every scope that holds the id.
- **`boot` and `visible`** are what a row's write derives for the reads that answer only some rows,
  written by the commit's rows statement beside the row, as `row_serials` is. `boot` is
  `Feed::Boot.keeps` of the stored row, and `visible` is `Record::is_visible` of the record the
  `RowWrite` was built from (§6.1). Each has the partial index its reads walk, so a dead or spent row
  costs a boot or a hello nothing:
  - a boot page reads `rows_boot` from its mark and `count_boot_rows` counts it through `as_of`;
    `sync.read_feed` opens one query per feed, so the boot's plan names `r.boot` and the planner
    sees the partial index, and a live page reads `rows_feed`;
  - `holds_visible(scope, types)` is one `exists` over the types, each one ordered probe of
    `rows_visible` (`order by ru desc limit 1`): a bare `exists` lets the planner cost a sequential
    scan to its first match beside a few large scopes, and read a whole table for a scope that holds
    none;
  - `tally_visible(scope, type)` counts the type's entries of `rows_visible` and takes its greatest
    `ru` as one backward probe of it, in one statement.

  SQL cannot derive either flag, so migration `0002` adds both without a default, and a store that
  already holds rows refuses it.
- **`parent`** is the id a row's parent field names, as `Record::parent` reads it from the record
  its `RowWrite` was built from, and the commit's rows statement writes it beside the row. A row
  names it only where what it stores holds fields: dead rows kept whole keep it; a thin dead row, a
  spent row, and a row whose type declares no parent field, hold none, so a store rebuilt from its
  dump reads back the parents its writes named.
  `find_children` reads `rows_children` per parent in one statement, so a parent's children cost
  one probe whatever its scope and its siblings hold. SQL cannot read it out of a record either, so
  migration `0003` adds it, and a store that already holds rows refuses it.
- **`rows_alive`** holds a scope's alive rows alone, for the one read that answers a whole scope: a
  command that copies a tree (`find_alive`, §6.1). Its predicate is the row's own `state`, so migration
  `0004` is the index and needs no fresh store.
- **`refs`** holds one entry for each id an alive row's findable refs name (§5.3), as `Record::refs`
  reads them: the JCS of `[scope key, type, field, id]`, and an overlay's row, where the ref names ids
  of global space (`OwnerWideRef`, §6.1), besides the JCS of `[owner, "overlays", type, field, id]`, by
  which `find_owned_by_ref` finds it among all its owner's overlays; a scope's ids name nothing in
  another scope, so a ref to them is entered for its own scope alone. A dead or spent row, and an alive
  one whose refs all hold null, store none, so `rows_refs` holds alive rows alone; `rows_refs_present`
  holds the table to it, as `rows_visible_present` does a flag, so no write can put a dead row in the
  index. The commit's rows statement writes it from one array of entries that each row takes its slice
  of, so a write costs no statement more. `find_by_ref` asks `rows_refs` for the entries of its scope,
  type, field and ids, and nothing else, and `find_by_ref_in_overlays` each overlay it finds for that
  overlay's own: an entry names its scope and type, so no plan reaches a scope's rows by `(scope_id,
  type)`, which the planner costs for the average scope and reads whole for a large one, and the read
  costs the rows that name the ids whatever the scope and the type hold. SQL cannot read refs out of a
  record, so migration `0010` adds the column and its index, and a store that already holds alive rows
  refuses it; `0011` adds no column but the owners' entries, and refuses a store whose overlays already
  hold rows with entries.
- **A keyed statement takes its scope id per key**, as `(select s.id from sync.scopes s where s.key
  = k.scope)`, never by a join with `sync.scopes`, which leaves the planner free to probe a table by
  `scope_id` alone and read a whole scope for one key.
- **A row is found by its key in one ordered probe**, `r.id between k.id and k.id order by r.id limit
  1` in a lateral subquery, by `rows.find`, `rows.lock` and `find_rows_by_ids`. As a plain join on the
  key's three columns the planner may take `rows_global`, which costs it the same where an id is mostly
  one scope's, and read the row of every scope that has the id.
- **Every text is proven as it is read.** A row's `wire` and `body`, a revision's text, a result,
  and a request's result and parts each have their sha256 beside them, written by the statement
  that writes the text and read by the one that reads it, so a proof costs no round trip. A text that
  hashes to another is a `StoreFault::Fault` that names its column and both hashes: a merge takes no
  altered base, and a resend no altered answer. A read, or a resend of what was answered,
  faults at each try until an operator has repaired it. An edit has `K_POISON` tries: one that merges over an
  altered revision is refused `internal` for good at the last (§7.3), and no repair brings it back. The fault
  of a row names it, that of another text its column alone, and the audit (§9.5) reads the rows alone, so the
  operator finds the rest so:

  ```sql
  select scope_id, type, id, field, rev from sync.text_revisions
   where text_hash <> sha256(text);
  select replica, n from sync.results where result_hash <> sha256(convert_to(result, 'UTF8'));
  select account, request_id from sync.requests
   where result_hash <> sha256(convert_to(result, 'UTF8')) or parts_hash <> sha256(convert_to(parts, 'UTF8'));
  ```
- **A budget reads an index, never a text.** The key of `sync.text_revisions` carries the two values a revision
  budget weighs (§6.4), so a prune reads its own scope's range of that one index and no text it keeps. The
  scope's budget bounds the range. Until a vacuum marks a page's rows visible, an entry of that page also reads
  its row, though never a text kept out of line. The key's columns come first, so `Latest`, `All` and a merge's base
  still read a field's own entries.
- **An erased account is a mark.** `sync.erased_accounts` keeps the SHA-256 of each erased account's id,
  for good: the one thing kept of the account, and it names nobody (§9.4). `sync.account_fences` keeps
  the same mark with the order of the last fence or release the platform sent for it, and whether that
  fence stands; the account's erasure deletes the row. `sync.account_state(mark)`, a `stable` function,
  says once which comes first: `erased` while the mark is kept, else `fenced` while a fence stands, else
  `open`. Every write of an account reads it through `sync.refuse_closed(mark)`, which raises `SYE01` for
  an erased account and `SYE04` for a fenced one, in its BEGIN's last statement (§6.1), and
  `find_account_state` reads it in one statement. `scopes_owned (owner, key)` and `replicas_owned (account,
  id)` find an account's scopes and replicas for its erasure, and `requests`' primary key its requests.
- **No `jsonb` for answers.** A result, and a request's result and parts, are
  canonical JSON in `text`, and a revision's text is its UTF-8 in `bytea`. `jsonb` and `text` refuse
  U+0000, which a string may hold (engine.md §2.4), and `jsonb` would not keep the canonical bytes a
  replay answers with. Only `counters`, which the engine writes from counts alone, is `jsonb`.

### §5.2 Why one row table

The C++ engine keeps one typed table per record type, with a column per field and a column per stamp.
That layout existed so gym and journal could be adopted in place. Its costs:
- every page merges up to fourteen tables and `sync_spent`;
- every field a registry adds needs a migration;
- the products' SQL reads the engine's columns.

Here a scope's feed is a range scan of `rows_feed` in exactly engine.md §6.7's order: seq, then
type, then the bytes of the id's JCS, with `collate "C"` making type order bytewise. It is read in
keyset chunks of 256 rows, so the planner sees a limit and keeps the index scan. A spent id is a
row in `state = spent`, so the scan never merges a second table. A page is the concatenation of stored
`wire` bytes, so the read path decodes nothing and encodes nothing.

Scope keys are interned to `bigint` ids, so the indexes carry eight bytes where a key would carry
twenty-five or more.

### §5.3 What products store

A product keeps its own read models, which engine.md §6.9 calls projections: its activity feed, its
listings and its media. They live in the product's own tables, and the product's `Projection` writes
them in the admitting transaction (§6.4), through the store's product storage (§6.1). The engine finds rows by
the value of one kind of field alone, a ref that holds a record id: a scope's alive rows of a type whose ref field
names one of some ids (`find_by_ref`, §6.4), such as the coach threads and proposals a dying roadmap's `treeId`
names. A ref holds an id on an `lww`, `fww` or `const` field, the registers whose value the engine holds to the
target's ids, and every such ref but a parent is found so, with no registry key to ask for it. A parent's rows are
its children, read by `find_children`. A `ref` on a field of another kind, `text`, `serial`, `ranked` or `time`,
holds no id the engine checks, so asking by it is a fault, as asking by a field with no `ref` is. No other field is
found by its value: a command that finds a record so, such as an open run or the tag a label names, reads such a
model by key. Nothing in `sync` references a product table and nothing cascades between them. Purging a scope is
an explicit store operation with a product hook (§9.3).

A model that spans an account, such as roadmap's listings and its MCP reads, is built from the account whole, read
outside admission by `find_owned_rows(owner, types)` (§6.1):
- **Its reach.** The asked types' present and dead rows in every alive scope the account owns: his product scopes,
  his trees and his overlays, his overlays of another's trees included. A scope is alive by its head's state, so a
  dead scope's rows, which wait for its purge (§9.3), are never read, whatever its governing record holds: from an
  erasure's act 2 to its act 3 (§9.4) his trees' heads are dead while their records live, and the read answers
  those trees empty. Nor is a spent id read, nor any scope of another account's, its overlays of his trees
  included. The read checks no access: it holds his overlays of trees he can no longer read (engine.md D-4), and a
  door that answers him from it leaves out what his reader would not see.
- **Its cost.** His alive scopes' ids in one statement, one range of `scopes_owned`, then their rows in slices of
  `OWNED_SLICE_SCOPES` (256) scopes, one statement a slice: in each scope, a range of the primary key for each asked
  type that lives in a scope of its kind. So it reads his heads and the rows it answers alone, whatever other
  accounts hold, and a dead scope costs it one index entry. A slice holds his product scope and 127 trees with
  their overlays, so most accounts take two statements, and a larger one takes one more for each further slice.
- **Its bound.** A statement reads one slice's scopes under `STATEMENT_TIMEOUT`, its rows decoded while it runs. More
  trees cost more statements; bigger trees cost more time in each, as the registry's caps allow up to about 30,000
  alive rows a tree, so a slice of large trees can outgrow the timeout, and the read then faults with it. The memory it takes is the account decoded, each row as it arrives, his
  dead rows and his overlays of others' trees included; no statement's raw rows, nor their stored copies, are held
  beside it. Only he grows it: only he writes rows into his scopes (engine.md D-4), and each type's cap bounds its
  alive rows in a scope. A read transaction holds one pooled connection and makes one statement at a time, so the
  read pool's size bounds how many accounts are read at once, and the listing worker reads one.
- **No lock.** Its statements share the read's one `REPEATABLE READ` snapshot, so every scope it reads, in
  whichever slice, stands at one moment, and a reader of an account decides no write: what a product writes from it
  is its own model, saved under that model's version, as a listing's refresh is refused whole once a commit has
  marked it stale again (roadmap-service.md §6.3).

In PostgreSQL the product's storage is `PgProductStorage`: the admitting transaction, whose connection the
product's SQL runs on, so its tables commit with the admission. It lends that connection and nothing else: no
repository of the engine's and no method that commits or rolls back. Nor can a product build a repository on that
connection: every engine repository's constructor, and `PgWrite`'s and `PgRead`'s, is `sync_postgres`'s own
(`pub(crate)`), as two `compile_fail` doctests beside `PgProductStorage` pin (`constructor_bounds.md`). So the
engine's tables are reached only through the store's ports, and the engine's rows reach a product through `Locked`
alone (§6.4).

No type reads what a product sends on the connection it is lent, so the law is the product's. Its SQL there:
- names only its own schema, never `sync.*`;
- never ends or reshapes the admitting transaction: no `COMMIT`, `ROLLBACK` or `SET`, which only the engine's write
  sends;
- takes no advisory lock: the store's claims and an account's gate are advisory locks, and one taken at session
  level outlives the write in the pool;
- and the product never swaps out the connection itself (`std::mem::replace` compiles), which would keep the
  admitting session and hand the engine's writes another.

`check-dependencies.sh` reads, whole and as text through `check-product-source.pl`, the product crates in its
`PRODUCT_SOURCES`, today `sync_probe`'s source, and fails, naming the file and the line, where one names a `sync.*`
table in any case, an advisory lock (`pg_advisory…`), or one of `sync_postgres`'s engine modules (its tables' and its
claims'), by a path or by a `use` across lines and braces. It fails too where it could not read a source whole. A
service's product crate lives outside `packages/sync`, as roadmap's does, and brings its own line: its service's
script runs the same `check-product-source.pl` over it. A transaction's end, its settings and the lent connection
itself are the law's alone, since a comment names `commit` as freely as SQL does; a schema spelled apart
(`"sync".rows`, `format!`) or an aliased crate escapes the text check as well. The product's migrations run on the
pool before the service serves, outside any storage, and are not read: they may read `sync.*` to refuse a store they
cannot cut over, as the probe's `0002_findings.sql` refuses one that holds rows.

### §5.4 Migrations

`sync_postgres::migrate(pool)` applies the library's numbered, forward-only SQL files under a session
advisory lock, recording them in `sync.migrations`. A product service runs it before its own
migrations, which own its own schema. The two ledgers never share version numbers.

The process on the old binary stops before `migrate` runs, and the new one starts once it has ended. A
migration that is pending holds them to it: `migrate` takes the store whole for it (§9.2), so while a
service or a tool has the store it changes nothing and names the version that the store lacks. With nothing
pending it needs no claim. Of two new processes that start at once, one applies what is pending and the
other waits for it, and both come up.

A migration may replace what the old binary calls: 0006 gives `sync.bind_replica` another signature
and `sync.replicas` a column no old insert fills, so a process left running answers every push `503
unavailable`. No intent is lost, as its replicas send them again. While a migration runs it has the store and
the tables it alters: a write beside it runs into its lock timeout, and a pull waits for as long as
the migration takes.

## §6 Ports and the product binding (`sync_server::ports`)

### §6.1 Store

The sketches here are illustrative: the code settles exact signatures, but not the boundaries. Every
port method that does I/O returns `impl Future + Send`, never an `async fn` in a public trait.

```rust
pub trait Store: Send + Sync + 'static {
    type ProductStorage: Send;                                                       // a binding's `T` (§6.4)
    type Write: WriteTransaction<ProductStorage = Self::ProductStorage>;             // lends it by `product_storage()`
    type Read: ReadTransaction;

    fn registry(&self) -> &Arc<Registry>;                                            // what it reads rows under
    fn write(&self, account: &AccountId) -> impl Future<Output = Result<Self::Write, OpenError>> + Send;
    fn maintain(&self) -> impl Future<Output = Result<Self::Write, StoreFault>> + Send;
    fn read(&self) -> impl Future<Output = Result<Self::Read, StoreFault>> + Send;   // REPEATABLE READ
}
```

- **Every write is an account's, or maintenance.** `write(account, epoch)` opens the transaction of a push, a
  call, a `beforePull` command or a rename, as `account`; it answers `OpenError::Erased` once the account
  is erased and `OpenError::Fenced` while it is fenced, and nothing else of it is written (§9.4).
  `maintain()` opens one of no account's: a sweep, an erasure, a fence's release, an import, a test's
  seed. In PostgreSQL both BEGIN in one query, written in one place
  (`postgres/src/store.rs`): read committed, `lock_timeout`, `statement_timeout` and the store's share
  (§9.2), then for a write, in this order, the epoch's proof `sync.refuse_other_epoch(epoch)` (§9.2), the
  account's key whole `pg_advisory_xact_lock(k)`, `k` the mark's first eight bytes (§7.2), and the closed
  check `select sync.refuse_closed(mark)`. `k` lives in PostgreSQL's one-key space, apart from the two-key
  one of the claim and the migrations; the other one-key locks there, an id's and a request's, are
  `hashtextextended` of text that starts `id ` or `request `, so `k` meets one only by a coincidence of two
  64-bit hashes, which would cost a wait and never an answer. The mark is read by a statement of its own: a
  read committed statement takes its snapshot as it starts, so one that waited for the erasure's key within
  the lock's statement would not see the mark the erasure committed meanwhile. A maintenance's statements,
  and each silence between two, may take `SWEEP_TIMEOUT`. sqlx counts a transaction as begun once its
  BEGIN is sent and queues a ROLLBACK when the query fails, so a refused write's connection goes back to the
  pool holding nothing. The memory store refuses a write on a snapshot that holds the mark or a standing
  fence, and one begun before either loses at its commit to the erasure or the fence that committed first.
  It takes no account's lock: it serves one process, whose gates order an account's admissions. Its
  commits are optimistic, so a fence, a release or an erasure in flight loses as transient to any
  account's commit, not only its own account's: the same safety as PostgreSQL's, with less liveness,
  which its one process's gates and the platform's retry make up for.

- **One registry, whichever loads it.** A record carries the declaration it was read under, and one of
  another registry joins nothing (§4.3). So `Engine::new` takes a store and a binding whose registries
  have one fingerprint, two loads of one document included, and answers `BindingError::ForeignRegistry`,
  naming both registries and both fingerprints, for two documents. `EngineActions::new` holds the
  endpoints' store to the same check, and `Binding::new` each product part: a part answers the registry
  it resolved its declarations under (`ResolvedPart`, none for a part holding no declaration), and one
  of another is `BindingError::ForeignPart`, naming the part and both fingerprints. Every read port, the
  product's and the store's `ReadTransaction` alike, takes the `TypeDecl` it reads by, never a bare
  `TypeId`, so another registry's id cannot travel without its fingerprint, and faults on one of another
  (`FaultCause::ForeignRead`) before it reads. `Engine::new` answers `BindingError::WideHello` for a
  registry whose widest hello (`HelloAnswer::widest`) passes `HELLO_RESPONSE_MAX_BYTES`, so no service
  answers a longer one.
- **Owned transactions.** A transaction borrows nothing of the store. A PostgreSQL write is an
  `sqlx::Transaction<'static, Postgres>` begun on the pool, and a memory write holds an `Arc` of the
  store's committed tables. So the engine bounds a binding by `S::ProductStorage`, which the write owns, with
  no higher-ranked lifetime, and an admission's future is `Send`, which the engine's runtime (§7.5) needs to
  spawn it.
  `sync_probe` pins this with an admission's port calls over the memory store, run in a future that
  must be `Send`.

- **Write transaction.** It exposes one repository per table: scopes, rows, revisions, replicas, results
  and requests, and lends the product its storage apart from them (Product storage, below). It has none for
  `sync.meta`: the engine holds its epoch (§9.2). Each repository reads and
  locks only its own table, every call takes every key at once, as `= any($1)` or `unnest`, and every
  query is a verb: `find`, `find_children`, `find_holders`, `find_max_serials`, `lock`. Accounts are the
  platform's (§9.4): a batch carries `put_account`, `erase_account`, which deletes the account's row and its
  fence and keeps its erasure (`Batch::erasures`), and `put_fence` (`Batch::fences`, an `AccountFence`:
  the account, its `FenceOrder` and whether it stands); the accounts repository has `lock(account)`, the
  account's key taken whole for its erasure, its fence or its release, and `find(ids)`, the names a put
  holds its order to, and the fences repository `find(account)`, the fence kept. A store keeps the
  erasures and the fences in tables and repositories of their own (`sync.erased_accounts`,
  `PgErasedAccounts`, `sync.account_fences`, `PgAccountFences`; `ErasedAccountTable` and
  `AccountFenceTable` in memory). A write transaction reads `find_account_state(account)` and
  `find_footprint(account)` under the account's key, as a fence decides by them. A read transaction reads
  the accounts for a page's header, `find_account_state(account)`, open, fenced or erased, for a hello and
  an upgrade, and `find_footprint(account)`, what the store holds of the account (`Footprint::Holds` or
  `Empty`), for the footprint a product reports to the platform (roadmap-service.md §8.5): a scope it
  owns, alive or dead, a replica or a request, each one `exists` on its index (`scopes_owned`,
  `replicas_owned`, the requests' primary key). Both transactions read the footprint the same way, so the
  fence and the footprint door count one list of sources.
  - **An account's own.** `scopes.find_owned(owner)` finds every scope the account owns in key order;
    `replicas.lock_owned(account)` and `requests.lock_owned(account)` lock its replicas and its requests
    in the sweep's key order; `scopes.lock_with_overlays(scope)` locks one scope and, for a tree, then
    every overlay of it in key order, dead ones too, in a statement after the tree's, so none is created
    of a tree held so. A batch's `purge(PurgedScope)` carries how a purge ends: `PurgeEnd::Stays`, the
    head kept as purged (§9.3), or `PurgeEnd::Goes`, the head deleted after its rows.
  - **Global ids.** `rows.find_holders(&[RecordKey])` finds global ids of every type in any scope
    through `rows_global`, in one statement. `rows.lock_ids(&[RecordKey])` takes transaction advisory
    locks on them in ascending order of their lock keys. Admission takes them for the ids its scope's
    rows lack, and for the governing ids of step 8's targets where no tree exists under them, and only for
    those (engine.md §4.2), so a fresh id stays held while nothing holds it yet.
  - **Serials.** `rows.find_max_serials(&[SerialGroup])` answers each group's greatest stored serial:
    a group is a scope, a type, a serial field and the JCS of its `serialNext` register values
    (absent registers omitted, null kept). Peers are stored rows whose life is absent or alive, each
    holding the serials `Record::peer_serials` names, as the `RowWrite` that stored it carried them.
    A group the map leaves out starts at 1; step 11 combines the admission's own numbered records.
    PostgreSQL answers from `sync.row_serials` (§5.1), one index probe per group.
  - **Rows with their heads.** `rows.find`, `rows.find_children`, `rows.find_alive`, `rows.find_by_ref` and
    `rows.find_by_ref_in_overlays` lock nothing and answer `FoundRows`: the rows in address order, and the head
    of every scope they were asked for in, none for an absent one, all of one moment (engine.md §6.1 step 8). Its
    rows come out through a `Reader` alone: `readable` answers all of them or `not-found`, `read_by` those of the
    scopes he reads, and `owned_by` those of the alive scopes he owns, as discovery reads his trees by id and his
    overlays by ref. In PostgreSQL that is one statement, so one snapshot, and each of its lines is a head or a
    row: a head travels once, whatever its scope holds. `rows.lock` answers rows alone, since a lock holds their
    scope still.
  - **Children.** `rows.find_children(parents: &[RowAddress], child_type: TypeId) -> FoundRows` finds the
    child type's rows, in each parent's scope, whose parent field names the parent, dead ones kept whole
    included. A parent of a type the child's parent field does not name has none. PostgreSQL reads
    `sync.rows.parent` through `rows_children` (§5.1); the memory store keeps each scope's child ids
    by type and parent, as the writes named them.
  - **A tree's rows.** `rows.find_alive(scope: &ScopeKey) -> FoundRows` finds every alive row of one scope
    over `rows_alive`, so its dead and spent rows cost nothing. Only a product's `find_alive_rows` (§6.4)
    reaches it, over a scope it was let into.
  - **By ref.** `rows.find_by_ref(scope: &ScopeKey, field: &FieldDecl, ids: &[RecordId]) -> FoundRows`
    finds the alive rows of the field's type in one scope whose field, a findable ref (§5.3), names one of
    the ids, in one statement. PostgreSQL reads `sync.rows.refs` through `rows_refs` alone (§5.1); the
    memory store keeps each scope's alive ids by type, field and the id named, as the writes named them.
    Only a product's `find_by_ref` (§6.4) reaches it. `rows.find_by_ref_in_overlays(owner: &AccountId, trees:
    &[TreeId], field: &FieldDecl, ids: &[RecordId]) -> FoundRows` finds them in each alive overlay the account
    keeps of those of the trees it owns, beside the heads of the overlays they stand in, in one statement. Each
    tree named costs one probe of its overlay's key, which the store builds from the owner and the tree, in a
    subquery of its own, so no plan walks `sync.scopes` however many of the keys miss, as a join of them all does
    once they outnumber what the planner expects. Each overlay found costs one probe of its tree's key and one
    ask of `rows_refs` for its own slice of the entries, one for each id: no ask holds more entries than the ids,
    so neither plan prices the index above a walk of `sync.rows`, as it does an ask of every tree's entries at
    once past some forty of them. So it reads the rows that name the ids, never the owner's other rows nor
    another account's, and sends the heads of those overlays alone. Only discovery's `find_own_by_ref` (§6.4)
    reaches it. A read transaction's `find_owned_by_ref(owner, field, ids)` asks every alive overlay the account
    keeps of a tree it owns, naming none. Its field is proven first, for no ids too, by `OwnerWideRef::new`: a
    findable ref (`FindableRef`, so a parent, a field without `ref`, one of a kind that holds no ids or of another
    registry is the fault `RefField`), of an overlay type (else `OverlaylessTypeOwnerWide`), naming ids of global
    space (else `ScopedRefOwnerWide`, since a scope's id names nothing across the owner's other overlays). The
    writes enter such a field's rows by their owner's entry, the JCS of `[owner, "overlays", type, field, id]`
    (five long, so never a scope's entry), and only such a field's, so the registry's own declarations decide
    which refs cost the second entry. The read probes one entry for each id, however many overlays he keeps, and
    keeps each row it finds where its overlay stands and he owns its tree. It answers the rows that name the ids,
    beside no head, so a product's projection worker finds what opens a tree without reading the owner's trees.
  - **A type's rows.** `rows.find_by_type(scope, type) -> FoundRows` finds every row of one type in one scope,
    present, dead or spent, over a range of the primary key: a product's `find_rows`, and discovery's of the
    caller's product scope (§6.4). `rows.find_in_overlays(owner, type) -> FoundRows` finds the type's rows in
    every alive overlay the account keeps of an alive tree it owns, beside those overlays' heads, in one
    statement: the owner's scopes through `scopes_owned`, each overlay's tree by its key, then a range of the
    primary key per overlay, so it reads the owner's scopes and rows alone, however many others hold.
  - **Governed overlays.** `scopes.lock_governed(trees: &[Writable]) -> Vec<ScopeHead>` locks every
    overlay of the dying trees `for update`, in key order, in one statement over `scopes_overlays`.
  - **Revisions.** `revisions.find(&[RevisionKey])` reads the `{rev}` bases a join names, by key. An
    admission that replaces a text hands its batch the prune its binding's policy asks for (§6.4), and one
    that forgets a text names it there; the commit applies both, and no admission loads a history.
  - **No lock before access.** A `ScopeLocks` entry is made of a `Writable`, a scope its caller may write, or
    a `Readable`, a tree he reads, which only `Reader`, the one access rule, makes. So a lock on a scope nobody
    judged does not compile (engine.md §6.1 step 3). Two maintenances answer nobody and lock what nobody
    judged: a sweep, through `ScopeLocks::purge`, `pub(crate)`, which only G5 asks for a dead scope (§9.3),
    and an erasure, through `scopes.lock_with_overlays(&ScopeKey)`, a scope of the erased account with every
    overlay of it.
    `scopes.find(&[ScopeKey])` reads the heads they are judged on and waits for nothing.
  - **Insert, then lock.** Two writes happen ahead of the commit, because a row must exist before it
    can be locked. `scopes.lock(&ScopeLocks)` takes a lock pass in ascending key order, each scope in
    the strongest `LockMode` asked of it, and inserts the head a `ScopeLock` carries when its scope is
    absent (`insert … on conflict do nothing`, then `select … for <mode>`). It answers each head as a
    `HeldScope { head, mode, inserted }`, so the admission knows from the store's answer which scopes it
    created, and which are only guarded.
    `replicas.bind(replica, account, now)` does the same for a replica and answers `Bound { replica,
    inserted }`. Two pushes that bind one new replica both succeed, and neither resets its `last_n`. A
    bind by the replica's own account dates it at `now` (`last_seen`), but only where its date is
    `LAST_SEEN_STEP` old or older: every intent binds, and each date written is a new version of the row and
    an entry in the index of dates. So a replica's last bind is less than a step after its date. Any other
    bind, another account's among them, locks the row and writes nothing.
  - **Batch.** A `Batch` collects every other engine write of an admission. It holds one uniform
    write per table, keyed by the table's key: a put, or a delete where the table has one (a revision,
    a replica, a request). A replica's results and their prune are one write, which prunes through its mark
    and then puts, and `drop_replica` prunes all of them, so no batch deletes a replica and leaves a
    result. It names each text whose whole history goes (`forget_text`): no revision of it stays, none this
    batch puts included. It holds at most one `RevisionPrune`, applied to what its puts, its drops and the texts
    it forgets leave: `Latest`, each field to its newest n by rev, or `Within`, the fields it replaced and the
    budget their scopes are cut to.
    `apply(batch)` issues one statement per table it touches: the rows statement keeps `sync.row_serials`
    and the revisions statement forgets and prunes, each in the same statement. `commit(batch)` applies and
    then commits. A sweep applies its batch and then commits an empty one, so what fails there is the COMMIT
    alone (§9.3).
    `rollback(self)` ends a write undone, and answers only once the store has released every lock
    the write took: PostgreSQL sends `ROLLBACK` and awaits its answer, where a dropped `sqlx`
    transaction would only queue it. Every attempt that stops rolls back before it answers or waits
    (§7.2, §7.3), and a `commit` whose write fails does so too.
    A row goes in as a `RowWrite`, by `Batch::put_row(&mut self, row: RowWrite)`, and is built from
    the `Row` its writer holds, so its peer serials and its visibility come from that record and no
    write decodes: `RowWrite::new(scope: ScopeKey, row: &Row) -> RowWrite` stores the row with
    `row.record().peer_serials()`, `row.record().is_visible()`, `row.record().refs()`, which names
    none for a dead record, and, where what it stores holds fields (present, or dead with a body),
    `row.record().parent()`, and
    `RowWrite::spent(scope: ScopeKey, type_decl: Arc<TypeDecl>, id: RecordId, seq: Seq, thin:
    Canonical) -> RowWrite` stores a spent id's thin form, holding no peer, not visible and naming no
    parent and no ref. A `StoredRow` read back has no record, so it cannot enter a batch as it is: only
    `RowWrite::decoded(stored_row: StoredRow) -> Result<RowWrite, StoreFault>`, which decodes it
    once for its peers, visibility, parent and refs, takes one, and only the corpus dump calls it.
    `Batch::rows(&self)` answers `&BTreeMap<RowAddress, RowWrite>`, and a store reads `stored_row()`,
    `peer_serials()`, `visible()`, `parent()` and `refs()` from each. A read decodes
    nothing for either: `StoredRow::loaded` takes the stored columns as they are and returns the
    row, infallibly, and `RowState::Present` holds the hash, `rc` and `ru` alone.
  - **Purge.** `Batch::purge(PurgedScope)` is the one way a scope loses its rows: one type with two ends.
    The batch deletes its revisions, its serials and its rows, spent ids included, then as
    `PurgeEnd::Stays` stores its head as `ScopeState::Purged`, with no counters and digest 0, or as
    `PurgeEnd::Goes` deletes the head. Only a dead scope's head makes one that stays
    (`ScopeHead::purged`), and only an erasure one that goes (`ScopeHead::erased`, which takes the
    `ClosedAccount` only act 1's `Erasure::close` makes, none for an alive tree,
    whose readers must hear it die first), so a sweep's purge of an alive scope does not compile. Its
    caller holds the scope in `LockMode::Update` (engine.md G2) and calls `Projection::scopes_purged` in
    the same transaction.
  - **Retention** (§9.3). `claim_sweep()` makes the transaction the store's one sweeper until it ends, or
    answers false at once; the sweep's bounds are its maintenance transaction's. `replicas.find_seen_before`, `requests.find_started_before` and
    `scopes.find_dead_before` each answer at most `limit` keys from before a time and after a key, the
    oldest first and each `Dated` by its time, and lock none. `replicas.lock_all` and
    `requests.lock_started` then read what is still there under its locks, as `scopes.lock` does.
    `count_removals(&Batch)` says how many entries of each table a batch's deletes and purges take,
    counted under those locks.
- **Product storage.** A product's tables are not the store's. Each store names a type for them,
  `Store::ProductStorage`, which its write transaction owns and lends by `product_storage()`, apart from the
  transaction: it carries no engine repository, implements no engine port, and the write's own repositories go
  through it. `sync_postgres`'s `PgProductStorage` holds the admitting `sqlx` transaction and lends its connection
  alone, the commit and the rollback staying `PgWrite`'s (§5.3); `sync_memory`'s `MemoryProductStorage<P>` holds
  the transaction's copy-on-write `Arc` of the product's table and whether it was written, which the commit
  installs. Each product defines its own async storage trait and implements it, in the product's crate, for each
  store's product storage, never for a transaction: the probe's `ProbeTables` (receipts, copies, branches and
  findings) for `MemoryProductStorage<MemoryProbeTables>` and `PgProductStorage`. The library's ports never name a
  product table (§6.4).
- **Read transaction.** It exposes the scope heads, the accounts a page header names, the clock
  floor (§6.2), and the three reads engine.md §6.7 needs, each streaming stored `wire` bytes in feed
  order until a byte budget:
  - `read_boot_page(scope, &BootPosition, budget)`: rows with `seq ≤ as_of` that are present, or
    dead or spent of a derived type. A `BootPosition` refuses a mark past its `as_of`;
  - `count_boot_rows(scope, as_of)`: those rows counted;
  - `read_live_page(scope, &FeedMark, budget)`: every row, dead ones thin;
  - `holds_visible(scope, types)` and `tally_visible(scope, type)`: a hello's visible rows, by the
    declarations of the product's primary and headline types.

  No read walks a row it does not answer with, beyond what engine.md forces: a boot's `total` counts
  its kept rows and a tally its visible ones. Both stores keep one shape: each scope's rows carry a
  boot index, the rows a boot keeps by seq, and a visible index per type (PostgreSQL's `rows_boot`
  and `rows_visible`, §5.1), so a scope's dead and spent rows cost its boot and its hello nothing.

  For products there are the typed range reads `find_rows(scope, type)` and
  `find_rows_by_ids(scope, type, ids)`, which return decoded `Row`s, and an account read whole,
  each taking the declarations it reads by and faulting on one of another registry (§6.1),
  `find_owned_rows(owner, types) -> OwnedRows`: the types' rows of every alive scope he owns, by scope and type, in a
  statement for his scopes and one for each slice of them (§5.3), and `find_rows_in_scopes(scopes, types) ->
  OwnedRows`, the same for the alive scopes asked, whoever owns them: a statement for their ids, each key probed in
  a fenced lateral of its own so no plan walks `sync.scopes`, and one for each slice of them, each id probed so too.
- **Faults.** `StoreFault` names §7.3's classes, each with the adapter's `AdapterReport`: transient
  `Deadlock`, `Serialization`, `LockTimeout`, `Connection`, `Pool` and `Shutdown`, and the engine's
  own `Contended { contended }`, the owner each attempt met in order (§7.2); fault
  `StatementTimeout`, `Adapter` (any other failure of the adapter's own) and a stored row the engine
  cannot read back. The memory store's lost race is `Serialization`, and its poisoned mutex a fault.
- **Static dispatch.** The engine is generic over `S: Store`, and over a binding whose parts implement
  `Rules<S::ProductStorage>`, `Commands<S::ProductStorage>`, `Inverses<S::ProductStorage>`,
  `Elsewhere<S::ProductStorage>` and `Projection<S::ProductStorage>`.
  `sync_postgres` and `sync_memory` are its two implementations.

### §6.2 Clock, ids and publication

- `Clock` gives wall time in milliseconds. The engine owns the one `Hlc` of its process (R-10).
  A refused admission's ticks stay in it, as engine.md §10.3 allows: no transaction holds it, so no
  rollback takes them back. Every scope keeps `clock_ms`, the greatest ms of a server stamp it stores,
  which apply raises with each stamp it writes there. `ScopeHead::with_server_stamp` takes a `ServerStamp`, which only a
  stamp of the server's own actor builds, so no replica's stamp raises the floor. At startup the engine reads the `ClockFloor`, `max(clock_ms)` over
  `sync.scopes`, and seeds its `Hlc` at `(max + 1, 0)`, so a restart never stamps at or below a
  stored stamp, whatever the wall clock says.
- `Entropy` gives random bytes for any id the server mints at random, such as the gesture of a call
  without a request (§9.1); the database draws every epoch (§9.2). The engine holds it beside its clock.
- `Publisher` takes the `Frame`s one admission, or one act of an erasure, committed (§8.3): a `Change` of a
  scope with the rows it inlines, the `Birth` of a tree created without a row of its own, and the `Death` of
  a scope, each with the scope's head. The in-process live hub implements it. It is the boundary engine.md
  §6.1 step 3.1 names `ChangeFeed`, and a later multi-process relay plugs in there.

### §6.3 Principal

Doors resolve the credentials engine.md §9.1 lists into a `Principal` through the service's
`Credentials` port: an account with its session, or anonymous. The library applies §9.1's rules about
which credentials a request sent and how many, then asks the port to resolve each token, which
answers a `Session` (its id, its account and when it expires) or none, and fails with its own
`CredentialsFault`: transient while what keeps the sessions restarts or is out of reach, or a fault. It
never learns how a token is stored. A `Principal` carries every session its request sent, the cookie's
and the bearer's alike, all of one account, so the live hub can close what the end of either ends (§8.4).

### §6.4 The product binding

A product plugs in through one `Binding`, composed of named traits rather than a trait hierarchy.
Each is generic over `T`, the store's product storage (§6.1), which the product bounds by its own storage
trait:

```rust
pub struct Binding<R, C, I, E, P> {
    registry: Arc<Registry>,
    rules: R,                                       // engine.md §6.1 steps 8 and 10, Appendix A
    commands: C,                                    // every product command but its inverses, one dispatching trait
    inverses: I,                                    // the commands that undo its acts, K-3
    elsewhere: E,                                   // ids the product holds outside every scope (§4.2)
    projection: P,                                  // product read models in the admitting transaction
}

pub struct ReadScope<L> { key: ScopeKey, .. }       // a scope a product may read: only admission's view `L` makes one

pub trait OwnScope<T>: Send + Sized {               // what a replay rule alone is handed at step 7: the intent's own scope
    fn storage(&mut self) -> &mut T;                // the store's product storage, no transaction
    fn own_scope(&self) -> ReadScope<Self>;         // the intent's own, which step 3.7 cleared, and its one scope
    fn head(&mut self, scope: &ReadScope<Self>) -> Option<&ScopeHead>;        // as locked, or held to the closing read
    fn owner(&self, scope: &ReadScope<Self>) -> Option<&AccountId>;            // its account, which no write changes
    fn find_children(&mut self, parents: &[(ReadScope<Self>, RecordKey)], child_type: &TypeDecl) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;
    fn find_stored(&mut self, scope: &ReadScope<Self>, type_decl: &TypeDecl, ids: &[RecordId]) -> impl Future<Output = Result<Vec<Stored>, RuleError>> + Send;
    fn find_alive_rows(&mut self, scope: &ReadScope<Self>) -> impl Future<Output = Result<Vec<Row>, RuleError>> + Send;
    fn find_rows(&mut self, scope: &ReadScope<Self>, type_decl: &TypeDecl) -> impl Future<Output = Result<Vec<Row>, RuleError>> + Send;
    fn find_by_ref(&mut self, scope: &ReadScope<Self>, field: &FieldDecl, ids: &[RecordId]) -> impl Future<Output = Result<Vec<Row>, RuleError>> + Send;
}

pub trait Locked<T>: OwnScope<T> {                 // what a check, a command's answer, an undo and a builder are handed
    fn declares(&self, scope: &ScopeKey) -> bool;   // whether `declared` answers it
    fn declared(&self, scope: &ScopeKey) -> Result<ReadScope<Self>, StoreFault>;   // the own one, or a target step 8 cleared
    fn readable(&mut self, tree: &TreeId) -> Result<ReadScope<Self>, RuleError>;   // a tree the intent names, held as `head` is, or `not-found`
    fn named_own(&self, scope: &ScopeRef) -> Result<ReadScope<Self>, StoreFault>;  // one of his own its builder named, keyed for him
    fn find_id_states(&mut self, scope: &ReadScope<Self>, type_decl: &TypeDecl, ids: &[RecordId]) -> impl Future<Output = Result<BTreeMap<RecordId, IdState>, RuleError>> + Send;
}

pub trait Discovery<T>: Locked<T> {                // what a `declare` alone is handed: the caller's own scopes, unlocked
    fn find_own_rows(&mut self, type_decl: &TypeDecl) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;
    fn find_own_tree_rows(&mut self, type_decl: &TypeDecl, ids: &BTreeMap<TreeId, BTreeSet<RecordId>>) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;
    fn find_own_by_ref(&mut self, trees: &[TreeId], field: &FieldDecl, ids: &[RecordId]) -> impl Future<Output = Result<BTreeMap<RowAddress, Row>, RuleError>> + Send;
    fn find_own_trees(&mut self, trees: &[TreeId]) -> impl Future<Output = Result<Vec<ScopeHead>, RuleError>> + Send;
}

pub trait ResolvedPart {                            // what `Binding::new` holds each part to
    fn registry_fingerprint(&self) -> Option<RegistryFingerprint>;              // the registry it resolved under, none if it holds no declaration
}

pub enum BindingPart { Rules, Commands, Inverses, Elsewhere, Projection }       // the part a `ForeignPart` names

pub trait Rules<T>: Send + Sync {
    fn declare<D: Discovery<T>>(&self, intent: &IntentView<'_>, discovery: &mut D) -> impl Future<Output = Result<Declared, RuleError>> + Send;
    fn check<L: Locked<T>>(&self, intent: &IntentView<'_>, joined: &[Change], locked: &mut L) -> impl Future<Output = Result<Effects<ServerDelta>, RuleError>> + Send;
}

pub trait Commands<T>: Send + Sync {
    type Replay: Send;                                                           // what step 7 finds, carried to step 8
    fn find_replay<O: OwnScope<T>>(&self, call: &CommandCall<'_>, own: &mut O) -> impl Future<Output = Result<Option<Self::Replay>, RuleError>> + Send;
    fn declare<D: Discovery<T>>(&self, call: &CommandCall<'_>, discovery: &mut D) -> impl Future<Output = Result<Declared, RuleError>> + Send;
    fn replay<L: Locked<T>>(&self, call: &CommandCall<'_>, replay: Self::Replay, locked: &mut L) -> impl Future<Output = Result<CommandOutcome, RuleError>> + Send;
    fn run<L: Locked<T>>(&self, call: &CommandCall<'_>, locked: &mut L) -> impl Future<Output = Result<CommandOutcome, RuleError>> + Send;
}

pub trait Inverses<T>: Send + Sync {
    fn declare<D: Discovery<T>>(&self, call: &InverseCall<'_>, discovery: &mut D) -> impl Future<Output = Result<Declared, RuleError>> + Send;
    fn proves(&self, call: &InverseCall<'_>) -> bool;                            // pure: the evidence names all it undoes
    fn undo<L: Locked<T>>(&self, call: &InverseCall<'_>, locked: &mut L) -> impl Future<Output = Result<Undo, RuleError>> + Send;
}

pub trait Elsewhere<T>: Send + Sync {
    fn held<L: Locked<T>>(&self, keys: &[RecordKey], locked: &mut L) -> impl Future<Output = Result<Vec<RecordKey>, StoreFault>> + Send;
}

pub trait Projection<T>: Send + Sync {
    type Writes: Send;
    fn project(&self, committed: &Committed) -> Self::Writes;                            // pure
    fn write(&self, writes: Self::Writes, storage: &mut T) -> impl Future<Output = Result<(), StoreFault>> + Send;
    fn scopes_purged(&self, scopes: &[ScopeKey], storage: &mut T) -> impl Future<Output = Result<(), StoreFault>> + Send;
    fn account_erased(&self, account: &AccountId, storage: &mut T) -> impl Future<Output = Result<(), StoreFault>> + Send;
}
```

- **Product storage.** A rule, a command and the projection reach the product's tables through
  `OwnScope::storage()` or the `storage` each `Projection` method is handed: the store's product storage (§6.1),
  in the admitting transaction. So a product's writes commit or roll back with the engine's, and the library
  names no product table. `sync_memory` holds a product's tables as one opaque copy-on-write value of the
  product's own type, seeded and dumped through its `ProductSection`.
- **Judged scopes only.** `Locked` gives a product the heads, rows, stored records (a spent id as the
  thin record it died in) and id states of the scopes the admission has judged and locked, staged changes
  included, decoded. It is async because a rule or a command reads rows on demand, as engine.md §6.4
  lets it. A read is confined to those scopes, and to trees the caller can read (INV-7(e)):
  - **A read takes a proof.** Every read of `Locked` asks for a `ReadScope`, which only admission makes and
    which belongs to the view that made it, so a product can neither read a scope through `Locked` that it
    was not let into nor keep a proof for a later admission. `own_scope` is the intent's, which step 3.7
    cleared; `declared` is a target step 8 cleared; `readable` is a tree the intent names.
  - **`storage()` reaches no engine row.** It holds the product's own tables and needs no proof, since it
    reaches nothing else: it is no transaction, carries no engine repository and implements no engine port. A
    product written for a store's product storage finds no `rows()` or `scopes()` there, and one that bounds
    `T` by the library's `WriteTransaction` compiles alone but binds into no engine, whose parts are bound by
    `S::ProductStorage`: four `compile_fail` doctests beside `Projection` pin both, a check's and a
    projection's, with a compiling twin (`product_storage_bounds.md`). Nor does a product build an engine
    repository on the connection a PostgreSQL storage lends: their constructors are the store's own, as
    `constructor_bounds.md` pins. What no type can stop is what a product's own SQL does on that connection, which
    is the admitting transaction because the product's writes must commit with it: name `sync.*`, end the
    transaction, take an advisory lock. The law forbids each (§5.3); `check-dependencies.sh` reads the product
    crates it lists for the first and the last.
  - **A refusal tells nothing apart.** `readable` applies the engine's one access rule and answers
    `not-found` alike for a tree private to another, dead or absent, so a product neither repeats the rule
    nor learns which of the three it met.
  - **A tree that is only guarded stands alone at each read.** An overlay's tree is held off from its death
    and from nothing else, so its owner may write to it and close it between two reads. None of its rows is
    locked, each read answers the tree of one moment, `not-found` where it was closed then, and `head` is the
    one those reads stand on, or the one seen where none did, held to the closing read as theirs are. A
    builder or a command that needs one state of the tree names it, which holds it still and holds her
    writes off (engine.md §6.1 step 3). Where it needs only who owns it, `owner` reads that, which stands on
    nothing.
  - A product never adds a scope after the lock pass (§6.1 step 8, §6.3). A scope never declared, or a
    tree the intent names nowhere, is a technical contract failure (§6.6), never a new lock. A check that
    reads what its discovery chose asks `declares` first, as roadmap's does for the overlays a death's
    discovery found an opening step in: discovery reads before the locks what a check cannot read after them.
  - `find_alive_rows` answers a whole scope, as `probe.copy` needs: the alive rows stored before the
    intent, not its staged changes. `find_rows` answers one type's rows of a scope as stored before the
    intent, dead ones included, as `roadmap.recolourKind` repaints every step wearing a hue, present or not.
  - `find_by_ref(scope, field, ids)` answers the scope's alive rows of the field's type whose field names
    one of the ids, as stored before the intent, by id, in one store read: the coach threads and proposals
    whose `treeId` names a dying roadmap, and the proposals whose `threadId` names a dying thread. A ref
    holds a record id or null, and null names nothing. The field names its type, so the read takes no
    other. A ref on an `lww`, `fww` or `const` field, but a parent, is findable (§5.3). Any other field is a
    fault, raised before any read, even for no ids, never an empty answer: one of another registry
    (`RefFieldError::Foreign`), a parent (`Parent`), one that declares no `ref` (`Undeclared`), and a `ref`
    on a field of another kind, which holds no id (`Kind`, naming the field and its kind). `FindableRef::new`
    (sync_core, beside the registry) is that rule and the one proof both reads build before they read.
  - A global id that a command's arguments or `check` reveal goes through `find_id_states`, which locks it
    where the scope does not hold it (§4.2). `Elsewhere::held` reads under that lock, inside the
    admitting transaction.
- **Discovery reads the caller's own scopes.** Step 8 declares what an intent's consequences reach before
  any of it is locked, so a `declare`, of the rules, a command or an inverse, is handed a `Discovery`: a
  `Locked` that also reads, unlocked, the scopes only the caller writes. Engine.md Appendix A's roadmap
  reads such: its account's `tree` records, the pointers in the owner's overlays of his roadmaps that open a
  dying one, the steps those pointers sit on, and which of his trees stand.
  - `find_own_rows(type)` answers a type's rows, dead ones included, where it lives among the caller's own:
    his scope of its product, or every alive overlay he keeps of a tree he owns, which is alive too, since no
    overlay outlives its tree; every overlay in one statement. A tree type's rows are read by id alone, below,
    since a tree may hold some 30,000 alive rows (§5.3): asking for all of them is a technical contract failure
    (§6.6), `TreeTypeDiscovered`.
  - `find_own_tree_rows(type, ids)` answers a tree type's rows, dead ones included, at the ids asked in each
    tree, in those of the trees he owns that stand alive: one statement, `rows.find` by key, for as many ids as
    the product names, however much the trees hold, and none for no ids. A death's discovery reads so the steps
    its pointers sit on. Another's tree, open or not, a dead one of his or an absent one answers none, as a
    spent id does, so discovery learns nothing of another's and reads no scope a sweep may purge under it. A
    type no tree holds is a technical contract failure (`TreelessTypeDiscovered`), raised before any read, even
    for no ids.
  - `find_own_by_ref(trees, field, ids)` answers an overlay type's alive rows whose field names one of the
    ids, in his alive overlays of those of the trees he owns: one statement (`rows.find_by_ref_in_overlays`,
    §6.1), and none for no trees or no ids. It costs one key probe for each tree named, one more for each
    overlay of his found, and the rows that name the ids, however many rows his overlays or his other scopes
    hold, and answers the heads of the overlays those rows stand in alone. A death's discovery reads so the
    pointers that open a dying roadmap, in his overlays of the roadmaps that stay, never every pointer he keeps.
    Another's tree, his overlay of it, a dead overlay of his or one he never kept answers none, as `find_own_rows`
    reads none of them. The field is judged as `find_by_ref` judges it, with its four faults, and a type no
    overlay holds is a technical contract failure (`OverlaylessTypeDiscovered`), each raised before any read,
    even for no trees or no ids.
  - `find_own_trees(trees)` answers the heads, alive or dead, of those of the trees he owns; another's tree,
    or an absent one, answers none, so discovery learns nothing of another's.
  - A tree a product declares only while it stands is declared by one rule: one of the caller's own where the
    head `find_own_trees` answers is alive, as `probe.sprout` declares its step's tree, and one it cannot answer,
    another's that an inverse's input may name, through `Declared::with_standing_trees`, as roadmap's Undo and
    Redo of a subtree declare the trees their input names. Step 8's `Declarations` hold each declared scope
    with its `Reach`: a target, or a tree only where it stands. Such a tree is read with the targets, before any of step 8's locks, and where it is absent its
    governing id is locked and it is read again. Only a tree its caller reads is a target: it is judged as one
    on that unlocked read, so another's open tree is `forbidden` there, then locked and judged again with the
    others. One he does not read is no target: its scope is never locked, nothing is refused for it and no
    receipt names it. Hidden from him at its read, it stays so to the admission's end, as `KnownScopes` keeps
    it; dead, nothing recreates it; absent under its governing id, no create of it lands before the commit.
    Once the lock pass is over, `Declarations::settled` makes them the `Targets` the rest of the admission
    takes, which hold no reach, and the product never learns which it was.
  - "His own" is the intent's account, never a key or a prefix the product passes: the library builds the
    product scope's key from the caller and the type, and the store finds overlays and trees by owner.
  - What discovery reads stands until the commit. Only the caller writes what it reads (engine.md D-4): his product
    scope; his trees, whether an intent names one or a command's effect reaches it, since step 8 finds a target
    writable by its owner alone; and his overlays of them, which die only with them. Until his erasure closes the
    account, each such write, and every birth or death of a tree of his, is an admission of the caller's, his own or
    a server call as him, which holds his account's lock in the database from its BEGIN to its end, as the erasure's
    first act does (§7.2); in one process his gate orders them before that. The admission that discovers holds that
    lock from before its discovery to its commit, so no other write of his lands between the two. The erasure's
    later acts start once no write of his can open (§9.4). A sweep changes only dead scopes, and discovery reads the
    rows of none: `find_own_rows`, `find_own_tree_rows` and `find_own_by_ref` answer alive scopes alone, and a dead
    tree's head is one the product never declares. A tool that writes the store takes it whole, so none writes
    beside an admission (§9.2). So discovery owes `Moment` no closing read, and every scope declared from it is
    cleared before its lock and after it, as step 8 judges any target. A read by ref only chooses what to declare:
    no row of his comes to name an id, or stops naming it, before the commit, and each overlay declared from it is
    read again under its lock, as roadmap's check reads the pointers there by `find_by_ref`.
  - A pointer and the death of what it opens are both the owner's writes, so one commits after the other,
    and a death's discovery finds every pointer committed before it that opens what it kills. A pointer that
    reaches the server after the death, as a replica's offline write may, is the one dangling end the law leaves,
    and roadmap's `get_diagnostics` lists it in `danglingPointers` (Roadmap on the sync engine §5).
  - A check, a command's replay found and answered, its run, and an undo are bound by `OwnScope` or `Locked`: an
    impl of one that asks for a `Discovery` does not compile (E0276), as five `compile_fail` doctests beside
    `Discovery` pin, with a compiling twin. `Locked`'s reads stop at the scopes the admission locked or cleared, and
    `storage()` reaches none of the engine's rows (Product storage, above).
- **What a product reads and returns.** An `IntentView` carries the intent's scope, caller, `Origin`
  (D-23: a replica's numbered intent, or the server with its request), the server's time, the epoch,
  and its deltas and guards parsed once at step 2 (S-6, D-19). `Effects` are typed deltas by scope: a
  check's `ServerDelta`s, a command's `CommandDelta`s, which may carry replacements. A
  `CommandOutcome` carries its effects, its D-20 write map as a list of `WriteEntry`s, and
  its detail.
- **Server stamps.** Each stamp a `ServerDelta` or a `WriteEntry` names is a `WriteStamp`: `Minted`
  where step 9 mints it (engine.md §10.3), which the JS reference writes as a null stamp, and
  `Carried` where the product keeps a stored stamp, as `probe.copy` keeps its source rows' stamps and
  roadmap keeps a dead record's life. A delta's life and each register carry their own, so a delta
  may mix them. A command replaces a text head with its text alone (engine.md §6.4), checked as a text field of
  the type's own.
- **Commands.** `Commands` and `Inverses` are each one dispatching trait. When a product's part of the
  binding is built, a `CommandTable` resolves that port's command ids into the product's own
  `ProductCommand` enum, which says whether it names inverses. It refuses a registry command the product
  leaves unbound and a product command the registry does not declare there (`BindingError`), so a dispatch
  is an exhaustive match, and no port meets a command of the other's.
  - **A replay is found before the guards and answered under the locks.** Step 7 asks `find_replay`, handed an
    `OwnScope`: the intent's own scope, which 3.5 locked, and the product's storage. It finds the product's
    `Replay`, what its rule found there, judged once. It has no `readable`, no `declared` and no
    `find_id_states`, so it reads no scope but its own and locks no global id: it decides and never refuses, as
    the reference's `isReplay` answers yes or no. It has `storage()` because a replay is found by its receipt,
    which the product keeps in its own tables (engine.md §6.4: the arguments, or their digest, "stored with its
    receipt"). The library names no product table: `storage()` hands the product its own type, whose reads take
    whatever key the product names, a plain `ScopeKey` and no `ReadScope`, so the product holds those reads to
    the own scope, not the type. A rule that asks step 7 for a `Locked`, a tree, a declared scope or id states
    does not compile, as four `compile_fail` doctests beside `OwnScope` pin with a compiling twin
    (`own_scope_bounds.md`). A replay skips the intent's guards and nothing else. Its call's
    `declare` is asked at step 8 as a first call's is, so the scopes its answer reads are cleared and locked in
    the one pass, and `replay` answers with the `Replay` under those locks, handed a `Locked` as `run` is, since
    a replay may read and write beyond its own scope: `roadmap.createSubtree` revives a dead step in its tree
    (Appendix A). Its effects are shaped and joined as a first call's are, and `run` serves first calls alone.
    Finding the replay after step 8 would lock a stale intent's targets only to refuse it, and refuse it by a
    target where the reference answers `stale`. Reading a target at step 7 would let a refusal of it, such as
    `not-found`, come before the guards and before the targets step 8 judges in their order.
  - **A product says it has no inverse.** The binding takes the inverses as a part of their own, with no
    default, so a product that forgets them does not compile. `NoInverses` stands for none, and
    `NoInverses::new(&Registry)` refuses a registry that declares one. `NoCommands` does the same for commands,
    and `NothingElsewhere` stands for a product that holds no global id outside its scopes.
  - **Two readings of the arguments.** `CommandCall::args` are engine.md §6.1 step 2's, a time past the
    clock's bound clamped to it, and are what a command writes. `sent_args` are the ones sent, for a product
    whose replay rule compares a call with the one its receipt keeps: a clamped time differs at every send.
- **Projections.** `project` is pure and turns `Committed`, the admission's caller, origin, gesture, server
  time, changes, forgotten texts and created scopes, into the product's writes. `write` puts them through the
  product's storage in the admitting transaction, so the statement budget counts them. A text is told as
  forgotten where its older versions went (engine.md §6.11 step 5), of a record the admission left as it was
  too: a product that keeps anything made from those words has to let it go. `scopes_purged`
  deletes what the product keeps of scopes whose rows are purged, in the purging transaction (§9.3), and
  an erasure's (§9.4). `account_erased(account, storage)` deletes what the product keeps by the account
  alone, in the erasure's first transaction, at each call: it is idempotent. A listing of the account's
  trees goes there, so no listing shows one once the account is closed; the probe deletes what its tables
  keep of every scope whose key names the account, its boards among them.
- **Product codes.** A product's refusal carries a `ProductCode`, checked against the codes its
  registry declares when it is made.
- **Text revisions.** The binding states what its replaced texts are kept by, Appendix A's G6, as its
  `RevisionsKept`; there is no default. Each revision holds the server time of the admission that replaced it
  (`archived_at`).
  - `All` keeps every one, and `Latest(n)` the newest n of each field by rev.
  - `Within(RevisionBudget)` bounds each scope by four values: `latest_per_field`, `latest_per_scope`,
    `bytes_per_scope` (of the texts' UTF-8) and `age`. Engine.md A.3's rule for a journal is ten, 500, 8 MiB
    and 90 days, in journal's own binding.

  Only an admission that replaces a text prunes, in the statement that writes the replaced one: a first text,
  a merge that changes nothing and a read prune nothing, so an old revision stands until the scope's next one.
  A budget cuts in A.3's order, over the replaced texts as they then stand:
  1. each field this admission replaced, to its newest `latest_per_field`;
  2. the scope, to its newest within `latest_per_scope` and `bytes_per_scope`: a text stays while it and every
     newer one together fit both;
  3. what was replaced longer ago than `age`.

  Bytes and age are inclusive: texts of exactly `bytes_per_scope` stay, and so does one replaced exactly `age`
  ago. The newest is the last replaced; of one time, the highest rev. One admission may replace several texts of a
  scope, which then share both. The law leaves that tie open, and the library breaks it by the text's place in
  ascending order: its type's name, its id's JCS bytes, its field's name. So of a tie the first in that order is
  kept longest.

  `BudgetPrune::find_past` is the rule, a pure function over ordered revisions. The memory store runs it, and
  PostgreSQL's statement is held to it over random lives (§12.4). A merge over a pruned base is refused
  `base-unknown`, as over one that never stood (engine.md §6.11).
- **Forgotten texts.** Which texts forget is the registry's to say (`blankForgets`, engine.md §6.11 step 5),
  whatever a binding's policy keeps.
  - Every revision the field had goes, and the head this admission replaced with them, whichever of its writes
    came first. It goes in the admission's batch (§6.1), also where no row is written: the head may stay as
    it was while an older version holds the deleted words.
  - An admission that only forgets prunes nothing. One that also replaces another text prunes for that text,
    and its budget weighs no revision of the forgotten one. A refused intent and an answer given again forget
    nothing.
  - A merge over a forgotten base is refused `base-unknown`, as over a pruned one, in the same admission too.
    The client sends it again over its base's text, which the merge reads and no table keeps: a request and a
    result hold a digest of what was sent, and no log line prints a text (§10).
  - From its commit on, no read of the store finds what went. A backup taken earlier still holds it.
- **Engine commands.** The capture and restore commands of engine.md §6.4 belong to the library. A
  registry that marks a command `engine: capture` or `engine: restore` gets them, so a product writes
  none of that code. `admission::command` is the one place that chooses: an `IntentCall` is the product's,
  a capture, a restore or an inverse, and answers the call's replay, what it declares and what it does. A
  capture adds nothing to the intent's own deltas and answers write `[]`.
- **Restores.** Step 2 reads a restore's arguments into a `Restore`, whose one constructor is its parse,
  so an operation engine.md §6.4 refuses `invalid` is never built. Its records are the intent's own: step 5
  locks them in the one call it makes for the deltas', whatever their number, and `restore::run` is a pure
  function of what it locked. A rule declares the scopes a restore reaches as it does for an intent's deltas,
  from `IntentView::restorable_slots`: the record and the slot each operation writes where its condition
  holds, a record created or taken back being written at its life. The operations themselves stay the
  engine's, since some may yet skip: `check` follows `joined`, the only list of what was written, and runs
  after a command that skipped as after any other.
- **Inverses.** An inverse's evidence is the engine's to judge and its product's to require. The engine parses
  it at step 2 (`invalid` without it), locks what it names, and asks in this order: `proves`, and a call whose
  evidence does not name all it undoes is `invalid`; the evidence's own conditions, and the first one broken
  is the call's `skipped` outcome; then `undo`. So the shape keeps the rules:
  - An inverse writes the engine's rows through `undo` alone, which is asked only while every condition
    holds, so it writes none of them for an act whose evidence is broken. The product's own tables are outside
    this, as they are outside `ReadScope`'s proof: what `declare`, or an `undo` that answers `Skipped`,
    writes through `OwnScope::storage()` commits beside the `skipped` outcome.
  - It returns no detail. `Undo::Applied` and `Undo::Skipped` become the outcome engine.md §6.4 reports, so an
    inverse that reports none cannot be written.
  - An inverse has no replay rule, so it has none to ask: called again, it meets what its first call left.
  - Evidence of a tree its caller cannot read answers as that of an absent one (INV-7(e)): `KnownScopes`
    (§7.1) hides it from the conditions, the targets, the receipt and the reads that follow.

### §6.5 What every product would write itself

A product hands in its name, which it states once, and takes these as they are:
- **`TypeTable`** (`sync_server::ports::product`). It resolves the registry's types and fields into the product's own
  `ProductType` enum as its binding is built, and refuses a type or a field that only one side names
  (`BindingError`). So a lookup by the enum, or by the id of a type the engine holds, never fails. It also names an
  account's one scope of the product.
- **`PgHandle`** (`sync_postgres::store`). What a product's repository runs its statements on: the admitting
  transaction, a read snapshot or a connection. One repository serves all three.
- **`UnreadColumn`** (`sync_postgres::errors`) and **`StoreFault::adapter`** (`sync_server::errors`). A stored value the
  product does not read back is a fault that names its column, and a product's own error becomes a fault in its own
  words, each under the product's name. A fault's text reaches the log and Sentry, so neither may hold a text a person
  wrote: `UnreadColumn::new` tells how long the value is, `UnreadColumn::quoted` tells the value itself and takes only a
  closed set's name, an id or a number, and a product's error tells a value by its kind (`Json::kind`).
- **`ScratchDatabase`** (`sync_conformance`, for tests alone). An empty database beside the one a variable names, for
  one test. `lend` drops it once the test has passed or panicked, and the test's panic goes on after, with a database
  that could not be dropped named on stderr. Which stores, migrations and pools stand on it is the product's.

What two products solve in different shapes stays theirs: how a row it cannot decode is told, which links its rules
read by, and how the rows a rule has read are kept.

## §7 Admission (`sync_server::admission`)

### §7.1 One action, pure stages

`admit` is one async action. Its I/O is the port calls, and every decision is a pure stage between
them. The stages are engine.md §6.1's steps, named the same and in the same order:

| engine.md §6.1 | Stage | I/O before it |
|---|---|---|
| 1–2 | `shape::open`: the intent through `shape::check` (types, fields, bounds, quanta, NUL, skew, clamps), each delta through `DeltaShape`, or a builder's scope and trees (§9.1) | none |
| 3.1 | owner gates, the caller's and those an earlier attempt learned (§7.2) | in-process |
| 3.2–3.3, 4 | the sender's row: a replica's next `n`, or `CallPart::claim` (§9.1) | `BEGIN`; the replica row, or the request lock and its row |
| 3.4 | `Clearance`: the access engine.md §6.1 step 3.7 asks, and the locks it lets the intent ask for | the heads of the intent's scope and of the trees it names, unlocked; none for a product scope that names no tree |
| 3.5, 3.7 | `Clearance` again, then a call's builder, whose intent passes `shape::check`, `access::refuse_built` and `Clearance` (§9.1) | in the one order (§7.2), the overlay's tree `FOR KEY SHARE`, then the scope `FOR NO KEY UPDATE`; no argument tree; what the builder reads under them |
| 5, 3.6, 6 | `identity::apply` | lock the touched rows; take advisory locks on the global ids they lack, ascending; find those through `rows_global` |
| 7 | the command's `find_replay`, else `guards::hold` | what the command's replay rule reads of the intent's own scope |
| 8 | `Declarations` of what the rules and the command, replayed or not, declare and of what an inverse's evidence names, cleared before its locks and after them and settled into `Targets`, then the command's `replay` or its run, `restore::run`, or `Proof::broken_condition` and the inverse's `undo`, its deltas through `EffectShape` | what each `declare` reads of the caller's own scopes through `Discovery`, unlocked; the heads of their trees, unlocked; the governing ids of the declared trees that do not exist, and those trees again; in the one order (§7.2), every tree first, then the other scopes; the evidence's rows, then the target rows; an argument tree's rows beside its head |
| 9 | `join::run` (server stamps, text merge, `MAX_RECORD_BYTES`) | none |
| 10 | `check::run` (product rules, then `parent-dead`) | rows the rules read, on demand, inside locked scopes |
| 11 | `serial::assign` | none |
| 12 | `caps::check` | none |
| 13–14 | `apply::scopes` (seq, counters, rows, spent, `rc`/`ru`, digest) | none |
| 15 | `lifecycle::deaths` | try the dying overlays' owners' gates, else rerun from 3.1; lock the dying scopes: tree, then overlays, ascending |
| 16 | `ScopedReceipt` for a `scopedEffects` command, then `result::store` | none (joins the batch) |
| 17 | `Moment::moved`, then the `Batch` commit with the projection's writes, then publication | the heads read beside rows, again in one statement; one statement per table, then `COMMIT` |

- **The working set.** One admission owns a `Working` value: the scopes it knows and the loaded
  rows. `KnownScopes` keeps each scope as it was locked or last read, and access is judged by it alone. A
  tree the caller may not read is hidden there: it answers as an absent one to the admission's end. A scope
  is held there only by a lock that holds it still, as `LockMode::holds_still` says: a tree that is only
  guarded is seen.
- **One way to read rows.** `KnownRows` asks the store for every stored row an admission or its product
  reads, in the scopes the caller reads, as `KnownScopes` knows each: locked in one of his own that is held,
  and in any other read with the scope's head in one statement, as `FoundRows` that the head judges.
- **One moment.** A scope the admission only sees, an argument tree, an overlay's tree or another's
  evidence, is never locked to be read: its owner may write it, close it or kill it meanwhile. A product
  reads such a scope through `LockedView` in as many statements as it likes, so `Moment` keeps the head each
  of those reads first found beside its rows, or the one `hold_rows` found there before them, and the one a
  `head` or `readable` read alone judged by, found or absent. Of these, a head stands only where another may move
  the scope meanwhile (`KnownScopes::another_may_move`): any scope of another account, a tree absent, which
  another may make, the caller's overlay of a tree not known to be his, which dies with it, and any dead scope he
  sees, which the sweep purges under no account's lock. His alive product scope, trees and overlay of his own tree are moved
  only under his account's lock, an advisory lock across processes in PostgreSQL, and no scope of his comes but
  by his write, so none of those stands. `readable` judges the intent's own tree as locked, or as guarded and judged
  after its lock, so a reader's mark never reads it again. Before the commit one `ScopeRepository::find`
  reads them all again. The answer, an `ok` or a refusal, stands only while each
  is where it stood: present or absent alike, at the same seq, and alive or dead alike, as a death changes
  no seq (`ScopeHead::stands_in`). Where one moved, the attempt rolls back and makes its transaction again,
  under the gates it holds; it is made at most `ADMISSION_READS` times, past which the intent is transient,
  `TransientCause::Moved` naming what moved under the last. Another's evidence is read by `hold_rows` in one
  statement, judged by the heads read beside it and held by the working set from then on: of one moment, it
  owes no closing read.
  Stages read the set and add `Changes` to it, and no stage writes storage. `apply` turns `Changes`
  into a `Batch`: a row's new `wire`, `body`, `hash`, seq, `rc`/`ru`, and each scope's new head.
- **One delta shape.** `DeltaShape::new(registry, kind, writer).check(&ServerDelta)` is engine.md §4.1 and
  §4.4 for one delta: its type in the scope's kind, its id, stamps, life, writers, values, whole put and
  op. Step 2 checks an intent's deltas with it and step 8 every generated one, so both refuse in one
  order. `EffectShape` adds what only generated deltas have: a declared scope, no NUL, and one
  `EFFECT_MAX_BYTES` budget that `Working` carries from the command's pass into the check's.
  A delta built under another registry is a fault naming both fingerprints, never a refusal of the
  caller's; one built under another load of the engine's registry is the engine's.
- **One pass over a delta's texts.** `Pending::texts` orders a delta's merges and replacements by field, and
  step 9 writes each head in that one order, so two texts of one delta refuse as the reference does.
- **One `ok`.** `Engine::settle` alone builds an admission's `ok`, stores it and hands the projection its
  changes. A command's detail is its own; a builder's is beside deltas or nothing, never beside a command
  (`Built`), so no rule chooses between two. Before it stores an intent's `ok` it measures the push response
  that would carry it alone (`WidestAnswer::alone`) against `SCOPED_RESPONSE_MAX_BYTES` for a scoped command
  and `PUSH_RESPONSE_MAX_BYTES` for any other; past it the admission is `too-large` and rolls back whole.
- **Scoped receipts.** `ScopedReceipt::new(working, applied, declared)` is pure and reads the rows as locked
  against the rows as applied, once step 15 has settled every seq. It names the caller's scopes alone, so
  another reader's overlay that dies with a tree is left out. `detail` puts it beside the command's own and
  holds it to `RECEIPT_MAX_BYTES`; past it the admission is `too-large` and rolls back whole.
  A receipt is the caller's private data: it reaches the stored result and the answer, and no log, span or
  error.
- **Bounds.** An admission's five byte bounds (a record, its effects, a receipt, a scoped response, a push
  response) are one `Bounds` value of the engine, which starts at engine.md §9.7's and has only `shrink_*`
  methods, so a test may lower one and nothing raises one.
- **Step R.** Engine.md's step R is one function, `Engine::refuse`. Once the attempt has rolled back, it
  locks and checks the sender's row again in a new transaction, and writes the refusal there.

The rejected alternative is a sans-IO state machine that yields lock and load requests. It is equally
pure, but it reads as a protocol interpreter rather than as engine.md's steps. An async pipeline over a
port is just as deterministic over `sync_memory`, so the corpus loses nothing (R-4).

### §7.2 Locks

Locks follow engine.md §6.1 step 3's order and nothing else:

1. **The owner gates.** A striped set of 4 096 async mutexes keyed by the hash of an account, taken
   with `LOCK_TIMEOUT_MS` in one ascending pass: the calling account's, and every owner an earlier
   attempt learned at step 15. The caller is known before any read, and every scope an admission
   writes is the caller's own, so keying by the caller is keying by the owner of everything it touches.
   The gates stay held through commit and publication, and they are the only lock an admission waits for
   in the process: no scope has one of its own.
2. **The account's lock.** The write's BEGIN takes its account's key whole, `pg_advisory_xact_lock(k)`, `k`
   the first eight bytes of the account's mark (§5), and holds it to the transaction's end: after only its
   share of the store and its epoch's proof (§9.2), before any lock of a row, a scope or an id. An erasure's
   first act takes the same key the same way, first. So across processes an account's writes take turns as
   its admissions take turns at its gate within one, and each waits for it before it holds any lock another
   write waits for. An account's pushes and admissions therefore take turns in the database too, its
   binds, prunes and renames among them: the cost of one account's devices pushing at once, paid for an
   order that no second process can break.
3. **The sender's row:** the replica's, or the request's advisory lock.
4. **The scopes, rows and ids.** Every pass on scope rows takes them in one order: every tree first,
   ascending, each once in its one mode, then the other scopes, ascending. `ScopePasses { trees, scopes }`
   is that order, and step 3.5's, step 8's and a death's all take it:
   - step 3.5's: the overlay's tree `FOR KEY SHARE`, then the scope `FOR NO KEY UPDATE`;
   - the rows;
   - the global ids the scope does not hold, ascending;
   - the governing ids of step 8's absent target trees and absent trees declared where they stand, then every
     tree it locks first, ascending, each in its one mode: a target overlay's tree `FOR KEY SHARE`, a target or
     a tree declared where it stands that its caller reads `FOR NO KEY UPDATE`, a tree of an inverse's
     evidence that its caller may write `FOR SHARE` and one it may kill `FOR UPDATE`, the strongest where a
     tree has several uses; then its other scopes, ascending, in the same modes;
   - lifecycle scopes, tree first.

No tree is locked for being named as an argument: it is read beside its head, as of one moment (§7.1),
and locked only as a target or as evidence, so a stranger's copy holds off none of its owner's writes.
A pass takes each row in its own mode, and one SQL statement has one lock strength, so a pass is one
call to `sync.lock_scopes`. That PL/pgSQL function, shipped in the
library's migrations, takes one array per column of `sync.scopes` and one of modes:

```sql
sync.lock_scopes(keys text[], kinds text[], owners text[], trees text[], governor_scopes text[],
                 governor_types text[], states text[], seqs bigint[], counter_objects text[],
                 digests text[], opens boolean[], clocks bigint[], dead_ats bigint[], modes text[])
  returns table (head sync.scopes, inserted boolean)
```

It walks the keys in byte order. A key whose columns are null is only locked; one whose columns are
set is a head to create, inserted `on conflict do nothing` first. It returns each head as it locks it,
with `inserted` read from that insert's own `found`: the store says which scopes this pass created.
Each pass, step 3.5's two and step 8's two, is the same function.

An account's stripe comes from the `KeyHash` the `Gates` are built with. A service gives `RandomKeyHash`,
seeded per process, so nobody can steer two accounts onto one stripe, whoever mints their ids. A test gives
each account its own number, so that no collision decides its outcome.

Stripes keep the gates' memory constant whatever the number of accounts. A collision only serializes
two admissions that could have run side by side. The origin scope, an overlay and every target are the
caller's own (§6.1 steps 3.7 and 8), so the owner gate keeps the frames of every scope one admission
touches in seq order. Step 15's deaths and an erasure's second act (§9.4) alone kill other accounts'
overlays, and a death frame leaves after every frame those owners committed first because each holds their
gates too. Each only tries them, without waiting, once the dying scopes are locked (`Held::try_owners`).
When one is held, the attempt rolls back and awaits the rollback, so every row lock it took is free, drops
every gate, waits for that gate holding nothing, releases it, and reruns, taking the owners it learned in
one ascending pass (`Attempts`). So a death and every call of an owner whose overlay dies by it wait for
each other. Past `ADMISSION_ATTEMPTS` it answers transient, naming the owner each attempt met. A gate is
waited for only in an ascending pass or alone, with nothing held, and never while a row lock is held, so
the gates close no cycle.

**How long a statement may take.** `LOCK_TIMEOUT_MS` bounds a statement's wait for one holder, and a statement
may wait for one after another: a death would wait for as long as overlay calls on its tree overlap, holding
its gate and a connection. So `PgStore` sets `STATEMENT_TIMEOUT` beside it in the `BEGIN` of every write, and in
that of every read, as the C++ server does on every connection. A sweep's claim gives its own transaction
`SWEEP_TIMEOUT` instead (§9.3).

**What a service must configure.** The pool's size, `max_connections`, no smaller than the admissions it runs at
once: nothing in the library notices a smaller one. An admission asks the pool for a connection only once its
gates are held, so none that waits at a gate holds one. With fewer connections the others wait for the pool,
and past its timeout answer transient (`TransientCause::Pool`). `sync_http` runs at most as many admissions at
once as it has engine threads, so its service sizes the pool by that number.

This is one admitting process, as engine.md §6.1 step 3.1 contracts. The in-process gates make it fast,
and the PostgreSQL locks make it correct: what an admission reads of its caller's own scopes without a lock
stands because his account's lock orders every write of them, whichever process makes it, and the gate is
only the fast path to the same order. No other process writes rows while the service runs (S-3), so every
commit passes through the hub.

### §7.3 Faults

Engine.md §6.6 classifies every failure, and `StoreFault` carries that class from the adapter. The
library implements §6.6 as written, with no retry of its own:
- **Transient.** A connection failure, pool exhaustion, a database out of a shared resource, a gate or
  `lock_timeout` timeout, a statement that does nothing but wait for locks (`rows.lock_ids`, `scopes.lock`)
  past `statement_timeout`, a serialization failure, a deadlock or shutdown. `scopes.lock_governed` also
  finds the overlays it locks, so its timeout stays a fault.
  - It rolls back, records nothing and stops the request.
  - The push answers the results so far with `retry {n, retryAfterMs: 1000}`.
  - Before the push takes its first intent, the bind included, it answers `503 unavailable` instead, and
    so does a bind that faults.
- **Fault.** Any other failure, any other statement past `statement_timeout` and a panic included.
  - It rolls back, then in a new transaction locks the replica row, re-checks it, and counts
    `faults + 1` on `sync_results`.
  - At `K_POISON` it stores `refused internal` and moves `last_n`.
  - Otherwise it stops the request with `retry {n, retryAfterMs: 0}`.
- **A panic** is caught around the opening of an intent (engine.md §6.1 steps 1 and 2) and around each
  transaction of its admission: an attempt, step R and the count of a fault. There it is the fault of what
  it ended. An attempt's is counted before its gates are dropped, as a returned fault is, so however many
  pushes of one intent overlap, it is attempted `K_POISON` times (INV-9).
- **A server-origin admit** that faults answers `refused internal`, final at its first fault, since its
  caller holds no queue. With a request, its part and the whole request store that answer, `done`, in
  one transaction under the request lock, which first looks the part up again.
- **A call's final write** changes no answer (engine.md §6.3 step 3). Where it fails, transient, fault or
  panic, the call logs the failure and leaves the request `running`, as a crash would. An error here
  would have the caller repeat, under another request, what is already written.
- **A rollback that fails.** A stop that decided its answer keeps it, since nothing committed: a
  refusal is still answered and stored, for a replica or as a call's part, and the failed rollback is
  logged. A contended attempt decided nothing, so its rollback's failure is its answer, classed as above.

After `COMMIT` the admission stands, whatever its publication does: a publisher that panics is logged and
changes no answer. What fails there loses only frames, which clients recover by pulling (engine.md §7.5),
so publication is never retried.

### §7.4 Round trips

An admission costs one statement per lock step it takes, one per discovery pass and on-demand read,
one per table in its batch, and `BEGIN` and `COMMIT`. None of these grows with the number of deltas or
rows, and none reads past its keys: a keyed statement takes its scope id per key (§5.1), so it reads
its keys' index entries however the store's scopes are sized. Each keyed call takes all its keys, of
every type, at once: `lock_ids` and `find_holders` for
every global id the scope does not hold, `find_max_serials` for every serial group, `revisions.find` for
every base. A batch's serial entries ride its rows statement, and the texts it forgets and its revision prune
its revisions statement, so a commit stays one statement per table. A budget's prune is the one that reads past
its keys: one entry of the key's index for each text its scope keeps, which the budget itself bounds, however
many the scope has ever replaced (§6.4). A forgotten text reads the entries of its own revisions and the rows it
deletes, and no other text's. A command's reads are its own fixed count: each
finds by key in the product's read model or takes a whole tree at once. A statement is one round trip
once its connection has prepared it and two the first time; a connection's return to the pool costs
one more, off the request's path. `sync_conformance` counts the statements themselves, at the
connection, for every corpus scenario and compares them with `budgets.json`, so a change that adds one
changes that file in review (§12.5).

**Stored texts.** Each text a row stores has its sha256 beside it, `hash` of its `wire` and `body_hash`
of its `body`, and whoever reads a text from PostgreSQL proves it by that hash, in `RowColumns` and
nowhere else. A present row's `hash` is its h(row). A dead or spent row's is never in a digest, so
`StoredRow::hash` answers none for it. A text that hashes to another value is a fault that names the
row and both hashes, at every reader alike: a page, a lock, a find, an admission's write. Such a row is
never served and never rewritten, so the damage stays where it can be found. A page reads no body, so it
proves none. A record id has no hash and places its row, so it is read back proven canonical. A reader
that decodes a record still refuses a text that is no JSON, is no record of its type, names another
record than its row's, or holds another `seq`, `rc` or `ru` than its row's columns. A page orders its rows
by the `seq` column and decodes none, so there only the audit (§9.5) finds that column altered.

### §7.5 Runtime

Engine.md §6 requires push, pull and server-origin admission to run off the HTTP and socket I/O loops.
The service runs two tokio runtimes:
- **The doors' runtime** accepts connections, reads bodies and writes answers. It also checks each
  request's envelope and runs hello, which is one short snapshot, and every live socket: its upgrade, its
  reads and writes and its `sub`s, each of which reads one snapshot.
- **The engine's runtime**, `EngineThreads`, has its own worker threads and runs every push and pull. A
  CPU-bound stage, such as a text merge of up to `MERGE_CHANGES`, runs on the engine's blocking pool,
  so it never stalls another admission's I/O.

**Its queue.** Work takes its turn in the order it came, one turn for each worker. At most `ENGINE_QUEUE`
wait for one, and the next is answered `503 unavailable` at once. Work that waits is its caller's own
future, so once the door sees that its client has left, it never begins and its place is free. The door sees
that by the connection's end. Behind anything more the client sent after its request the end is not read until
the request is answered, so that work keeps its place and may still begin, until the request's deadline. Work
that has begun runs to its end whoever still waits for it, so no transaction is dropped half done.

**A client's turns.** An account, or an address where it is anonymous, has at most half of the workers' turns
at once, and never less than one. Its further work waits for one of them in the order it came and has no
place in the queue meanwhile, so one client's largest pulls leave the other workers to everyone else.

**Two pools.** Each runtime has a store of its own over one pool of connections, both under one
registry, whichever load each holds:
- **The engine's** holds a connection for each worker, as a push or a pull uses one at a time.
- **The doors'** holds a few, as a hello, an upgrade and a `sub` are each one short snapshot. With one pool
  for both, they would wait behind every admission that waits for a lock.

A connection belongs to the runtime it was opened on, so a service opens the engine's pool from work it
gives to `EngineThreads::run`.

## §8 Doors (`sync_server::actions`, `sync_http`)

### §8.1 Hello, push and pull

- **Order of checks.** Each action checks engine.md §9.1's envelope in its order: version, credential
  through the principal port, size, shape, then count. It answers with engine.md §9.6's closed list of
  codes; a refusal before the credential resolves carries no `as`, and a `401` carries `as: null`. The
  version is a JSON integer in the safe range or `400 malformed`, and one below `minSchema` is `426`.
  A `Received` request keeps each header line as sent, its value as bytes: a credential whose value is
  not UTF-8, or not of its form, is malformed and answers `401`, never the anonymous answer. The epoch
  every answer carries is read once per request, in a snapshot of its own that closes before anything
  waits (§9.2: it changes only while the service is stopped).
- **The HTTP door** (`sync_http`) reads a request, gives it to its action and writes what the action
  answers. It decides nothing of the protocol.
  - **The envelope first.** `Received::envelope` checks the version and the credential before a byte of the
    body is read, and the action checks them again. So a body is only ever held for an account or for the
    anonymous.
  - **Its share** (`Allowance`). Every exchange then takes a share of its account, or of its address where
    it is anonymous. The share counts what the exchange holds: its body as it streams in, then its answer
    until the last byte of it has been written. A client has at most `Allowance::CLIENT_EXCHANGES` shares.
    - **Nothing is held without asking.** `Share::hold` is the one way to take room. It checks the client's
      bound, `Allowance::CLIENT_HELD`, and the doors', which the service gives, and takes the room under one
      lock, so neither bound is ever passed. Whatever it refuses is answered `503 unavailable`.
    - **It is asked three times:** for the body as it comes, for a page beside it as the work begins, so a
      client with no room costs no worker, and for the answer once it is made. The room of the body and the
      page is held through the work and the answer takes their place, so one no longer than both is never
      refused.
    - **A client that holds nothing else is served whatever its answer's length**, while the doors have room for
      it; `Allowance::CLIENT_HELD` bounds what it holds beside that. So an answer is refused each time it is asked
      for only when it is longer than all the doors may hold.
    - **A service's other callers may have a room beside the doors'** (`Allowance::beside`), with bytes, a client's bound
      and exchanges of its own, so what they hold is never taken from a replica. A client's turns on the engine are the
      same in both, so it still holds at most half of them.
    - **A push may be refused after its commit**, where its receipts are longer than that and its client or the
      doors hold too much for them. What it wrote stays, and the push is answered from its stored results when
      it comes again (engine.md §6.2).
  - **A request refused with its body unread**, or read in part, takes its *address's* share before the
    rest is drained, whether its envelope, its share or a fault refused it: an answer given while the
    client still sends is lost to it. With no share left, the answer is given at once and the
    connection closes on the body. So one address holds a few connections with bodies it has no session for.
    Many addresses together can still hold them all, which is the edge's to prevent (below).
  - **The body** is measured as it comes, whatever `Content-Length` says. It is cut one byte past the
    endpoint's bound, which its action answers `413`, and as much again is drained. A longer one may have its
    connection reset before the `413` is read, and no client sends one. A body that breaks off is answered
    `503` and never `400`: a client gives up a push answered `400`.
  - **The address** (`AddressSource`) is the connection's peer, or the one header the service names. A
    service names a header only where nothing but its edge reaches the listener and the edge writes that
    header over a client's own. One that comes twice, is empty or is no address counts as the peer's, so
    a client that forges one shares with every other that does, and the request's line says `addressed=false`
    (§10). An IPv6 client is its /64.
  - **What it answers itself** carries the epoch the service read as it started, which changes only while
    none runs (§9.2).
- **Connections** (`Connections`) are HTTP/1.1 alone, as the edge speaks it to its origin.
  - **One deadline each.** A connection that sends no whole head within `Connections::IDLE` is dropped, and so
    is one whose exchange has not ended `REQUEST_TIMEOUT` after its head. An exchange ends when the last byte
    of its answer has left the process's buffers, so a client that reads nothing holds neither its
    connection nor its share past that, and the requests it sends meanwhile put nothing off. An answer passed on
    piece by piece brings its share in its extensions, and keeps it until its last piece has left them too.
  - **One place each.** A connection takes one of `Connections::OPEN` places as it is accepted
    (`ConnectionPlace`), and its live socket keeps that place after the switch. It is free once neither has any
    of the connection left, however it ended. So the bound is on every connection there is.
  - **At `Connections::OPEN`** the next one is accepted and closed, whether it brings a request or an upgrade.
    Left unaccepted, its client would wait out the whole request. Answered `503`, its head would have to be read
    first, from one more place that needs a bound of its own. Closed, it makes the edge answer `502` at once,
    from which every client backs off as from a `503`.
  - **The stop.** Nothing more is accepted, what waits for the engine or still sends its body is answered
    `503`, and what runs has `Connections::STOP` to end and be answered. What is left is cut, and its client
    sends it again: an admission that committed answers the same result (engine.md §6.2). Work that was cut
    still runs after `serve` has returned, for as long as the service holds its `EngineThreads`.
  - **What the edge must do.** Two things cannot be prevented here, because all of a head is read before its
    client is known and each IPv6 /64 is a client of its own, 65 536 of them in one /48:
    - It reads a whole head before it connects. Otherwise `Connections::OPEN` slow heads take every connection
      for `Connections::IDLE`.
    - It limits how many connections one network has, or takes a whole body in before it connects. Otherwise 32
      addresses with no session, each with 16 slow bodies, take every connection for `REQUEST_TIMEOUT`.

    It also sends one request at a time on a connection, and no head beyond some 20 KB: what a connection weighs (§11)
    rests on that.
- **Push** (§6.2). It reads `serverNow` once and admits each intent in turn, each in its own
  transaction.
  - **Binding.** The replica is bound in a transaction of its own, whose answer says whether this push
    inserted it. Only a push that did takes it back with its `409`, under the replica's lock, while the row
    is as it was inserted and no fault is counted under it.
  - **Its batch** is split off the request before anything is admitted: the ordinary intents up to the
    first `scopedEffects` command, or that command alone. Copies of one `n` are one turn, admitted once;
    a copy with another payload answers `replica-forked` after its first is admitted, as a resend would.
  - **Its answer** is `PushAnswer`, measured as `WidestAnswer` is: the envelope with `serverTime`, `lastN`
    and `retry` at 2^53 − 1, and each result as written under its own `n`. An ordinary batch takes each
    turn's results, one per copy, while they keep it within `PUSH_RESPONSE_MAX_BYTES`. Its first turn
    always goes with every copy; a later one that would pass it stops the push after its admission, with
    `retry {n, retryAfterMs: 0}` naming that `n`, which the next push answers from its stored result.
    Admission refused alone what could pass the bound, so a stop never leaves a result that no answer can
    carry. `PushAnswer::answered` makes that one decision and measures once: it carries the turn and the
    push goes on, or it stops the push.
  - **Its decisions** on an `n` (stored, forked, a gap) are the admission's alone, under the replica's
    lock. For an intent the push leaves, it locks the replica's row and reads it, never binding it, so
    the answer is a `409 gap` or a `retry` by what the replica has admitted by then. The row's account is
    checked first, and a row that is gone stands as this account's with nothing admitted.
  - **Its work bound** is the engine's `Clock` against `serverNow`, read between intents once one was
    admitted.
  - **After a `200`** it prunes in one statement and hands the session's replica to the
    `ports::principal::SessionReplicas` port. Neither failure changes the answer, a panic included; each is
    logged, as a `409` whose binding could not be taken back is. The push waits for the port, so an
    implementation bounds its own time.
- **Pull** (§6.7) runs each requested scope in three steps:
  1. Check access in a read snapshot of its own, then release it.
  2. Run the scope's `beforePull` commands, each in its own admission.
  3. Open a fresh `REPEATABLE READ` snapshot and read the head and the page from it, so the page sees
     what those commands wrote.

  No read connection is held while an admission waits. A page is assembled into one buffer from stored
  `wire` bytes, and `PULL_PAGE_BYTES` is checked as each row is appended, against its known length.
  The page's `seq` and `digest` are the head's, from the same snapshot, which checks access again. A
  scope kind that declares no `beforePull` command skips steps 1 and 2. A run's answer does not change
  the pull: whatever it answers, step 3 reads the page, and a refused or failed run is logged with its
  scope, command and answer. The seam is the `ports::before_pull::BeforePull` port, and `Engine` is its one
  implementation in a service: a run is a call of the server's (§9.1) as the scope's owner, with no request
  to replay. The engine knows no pull, so a service builds the engine first and then
  `Pull::new(engine.store(), &credentials, &engine, limits)`.
- **Hello** (§9.2). It answers from one read snapshot, opened once the credential has resolved:
  `holdsRecords` and `holdings` are store reads of each product scope's visible rows (`holds_visible`,
  `tally_visible`), never a scan in the service. It carries the registry's name
  (R-9). `HelloAnswer::new` writes an account's answer, walking the registry's products and taking each
  one's `Holding` by its `ProductId`; `HelloAnswer::anonymous` writes one for no one, and `HelloAnswer::widest` measures the registry's longest with every member at engine.md §9.7's
  widest. The epoch it carries is an `Epoch`, which holds D-18 by construction: a store whose epoch is empty
  or passes it faults where it is read. A client's `expectedEpoch` is an `ExpectedEpoch`, any text but an empty one,
  so a claim past D-18 is another epoch and skips `epoch-changed`. A row's stored visibility is derived, as
  it is written, from its type's `visibleWhen` and `life` in the registry, so a service serves only a store
  whose flags follow its own registry's rules (§9.7).

- **A panic outside an admission** that no step above catches, such as one in either bind, the envelope or
  the epoch's read, unwinds through its action. The door catches it, reports it and answers `503
  unavailable` with `retryAfterMs: 1000`, as the C++ doors' worker does (`SyncApi::onWorker`), so a panic
  never costs a client its answer.

### §8.2 The live hub (`sync_server::live`)

The hub runs inside every admission, so nothing in it waits: no I/O, no `await`, and no lock held while a
frame is written.

- **Opening.** `OpenLive` serves an upgrade. It resolves the request's credentials, enters a socket in
  the hub's roster as their principal (`LiveHub::register`), and resolves them a second time
  (`Registered::prove`). Only that second proof gives the door its socket, so a session revoked at any
  point of the upgrade either resolves no more or has closed it already. Then it reads the account's
  state: an erasure that closed the account before the read refuses the upgrade `401`, and one after
  finds the socket in the roster and closes it; a fence standing at the read refuses it `401` too (§9.4).
- **The door's three parts.** An upgrade opens as three values, which the door runs side by side:
  - `Inbox::receive` takes each text the client sends, and never waits. It answers a `ping` at once and
    puts a `sub` or an `unsub` behind those that came before it.
  - `Subscriber::run` carries those out one after another, in that order, until the socket closes.
  - `Outbox` gives each text the socket sends, in order, `pong` and the answers to a `sub` among them.
    The door takes one from `next` and writes it within `while_open`.

  So a `sub` that waits for a connection, or for its answers to be read, holds back no `pong`, and the door
  has no way to reorder two requests or to lose one: letting go of any of the three ends the socket.
- **Sockets.** A socket holds its principal, the scopes it follows, at most `LIVE_SUBSCRIPTIONS`, the
  requests it has yet to carry out, at most `LIVE_REQUEST_BYTES` of them, and a queue of at most
  `LIVE_QUEUE_FRAMES` frames or `LIVE_QUEUE_BYTES` bytes.
- **The room.** What waits in all sockets together, requests and frames, is counted in one `LiveRoom`: a change once,
  however many wait to send it, until the last of them lets go of it. The room refuses nothing. Whoever added to it
  past `LIVE_ROOM_BYTES` has it emptied at once (`Roster::make_room`): the client whose sockets hold the most together
  loses its fullest one, `no-room`, until what is left fits. A client that keeps up holds nothing, so it is not chosen
  while another holds something, and no publication waits. Many clients that each hold less than one slow reader can
  so have that reader closed first; it opens again and pulls.
- **What is followed.** The scopes that all sockets follow are bounded the same way, by `LIVE_FOLLOWED_BYTES`. Each
  counts `Socket::FOLLOW` and its name twice, as if nobody else followed it, so no less is counted than is held. A `sub`
  that passes the bound has room made before its trees are read (`Roster::make_room_to_follow`): the client that follows
  the most loses the socket that does, `too-much-followed`. It is not the one that asked: a client could otherwise
  take all of it and have everyone after it closed at their first `sub`.
- **Clients.** The roster counts each socket as its `Client`'s: its account, or for an anonymous one its
  `ClientAddress`, an IPv4 address or an IPv6 /64, as the doors count a client's exchanges. A client holds
  at most `LIVE_CLIENT_SOCKETS`, and anonymous clients together at most `LIVE_ANONYMOUS_SOCKETS`, half of
  `LIVE_SOCKETS`: a /48 of IPv6 is 65 536 clients, and so could otherwise fill the process, while each
  signed-in socket is an account the platform issued. Past either bound `register` refuses, as past
  `LIVE_SOCKETS` (`LiveRefusal`). A client with no place sees changes at its pulls. A socket's place is its connection's:
  it is given back when the `Inbox` is let go of, after the close frame and its reply, as the buffers are there till then.
- **Silence.** A socket on which nothing whole passed either way for `LIVE_SILENCE`, twice a ping's interval
  and its wait for the pong, closes (`Silent`). A text, a ping, a pong or a close frame read counts, and a
  text written whole; a text that is being written does not, so a client that reads nothing ends silent too.
- **Audiences.** An access decision reads a tree for the tree itself and for its overlays. The hub therefore keeps one
  `Audience` for each scope that decides access (`ScopeKey::access_scope`: an overlay's tree, every other scope
  itself), with the followers of every scope it decides for and, of the tree's newest head, its seq and who may read
  it (`Readership`). Its shards are keyed by that scope, so each decision, change and death is one step under one
  lock. Sharding by each scope's own key would split a decision over two locks. An audience is forgotten with its last
  follower, and shrinks with every other.
- **Locks.** At most one shard's lock is held at a time. A socket's state or the roster is locked under it
  or alone, always last and never both. A socket's connection lock comes before those two and is never held
  with a shard's: only the socket's `Outbox` and `Inbox` take it, for one poll of a write or a read
  (`while_open`), and a revocation, which holds nothing else. So the locks close no cycle, and no admission
  waits for a connection. The room is a number and takes none; emptying it looks at the roster and then at each
  socket's state, one at a time, once the shard whose change filled it is let go.
- **A `sub`.** It is answered as a pull would be, at most `PULL_MAX_SCOPES` scopes at a time. It first
  asks to follow each scope, then reads the trees' heads in one snapshot, then decides each scope by
  the newer of the head it read and the one published. Asking and deciding are one value
  (`Asked`), and only it reads, so no read comes before its asking. While it reads, the socket hears
  nothing and keeps the newest change it could read as that change was committed. It is sent that one as
  it is let in, so a change it missed before shows as a gap in `seq`. `LIVE_READS` sockets are read for at once,
  in the order they asked, and one that waits its turn keeps its changes the same way. So however many sockets ask
  together, they hold the heads of one read, and take one of the doors' connections: a push or a pull has the
  engine's own.
- **Access.** The head of a change is learned in the same step that queues the change, and the heads of a
  publication's deaths before its first frame. The one read rule, `Reader`, then decides who hears it.
  Nobody is sent a change they could not read as it was committed, nor one they cannot read now:
  - the owner of a dying tree alone gets its final change, then `gone`;
  - a former reader gets only `not-found`, also when that final change made the tree private.
- **Closing.** A socket closes once, for one `CloseReason`: a slow reader, no room for what waits in it or for what it
  follows, too many requests or subscriptions, a session revoked or expired, an account erased, silence, a store that
  did not answer its `sub`, the doors' stop, its client's fault (a message too long, a text that is not UTF-8, a
  broken protocol), or a door that let go of it with no reason of its own. It frees all that waits in it and is open
  no more from that step on, and its `Outbox` gives the reason in place of any later frame, for the door to choose the
  close code. The door lets go of its `Subscriber`, and so of all it follows, before it waits for its client's reply.
  The roster counts each close under its reason's name, the name the socket's line gives too (§10). `not-found` is
  never how a bound answers: a replica forgets a scope so answered (engine.md §7.5).
- **Erasure.** `erase_account` publishes `Frame::Erased { account }` once its first act commits, and the
  hub closes every socket of the account, `account-erased`, one still being proven among them: the
  roster keeps each socket by its account, beside its session, and `LiveHub::erase` closes them as
  `revoke` closes a session's. Then each tree's death sends every other reader `not-found`, so the
  account's sockets are closed before anyone hears its trees go. The deaths of a tree's overlays come
  before the tree's own, as an admission publishes them: with a tree's death the hub forgets every
  follower of its overlays without a frame, so one whose overlay died after it would never hear of it.

### §8.3 Publication

- **When.** Publication runs at step 17, after `COMMIT` and while the owner gates are
  still held, so a scope's frames leave in seq order.
- **Encoding.** A change is written once, in full but for its `as`, and only when its scope has an
  audience. Its sockets share that text. `as` is the first member of a frame in jcs order, and each
  socket's own task adds it as it takes the frame, so one more subscriber costs an admission one push
  to a queue and the wake of one task.
- **Bounded enqueue.** Enqueueing never waits. A socket whose queue is full is closed, so its replica
  reconnects and pulls (engine.md §7.5). A slow reader never holds an admission and never grows memory
  (R-11). So an author who writes faster than a follower reads has that follower closed, by some 16 of the longest
  changes unread.
- **Order.** The frame order is engine.md §6.8's: origin first, then other changed scopes by key, then
  births, then lifecycle deaths. The hub sends nothing for a birth: a replica's `sub` for a tree it just
  created may be read before the commit, and the birth is what decides it.

### §8.4 Credentials ending

- **Revocation.** `LiveHub::revoke(session)` closes every socket opened on that session, as its cookie's
  or its bearer's, before it returns. From then on no poll of their connections that may write a text is
  under way, and none begins again, a read as much as a write: a read flushes the pong it owes, and with it
  the rest of a text that a writer gave up. It waits out the one such poll that may be under way, which is a
  call to the connection and never a client's reading. That holds for a socket closed before it too, which a
  full queue may have done in the middle of a write: its session finds it until its `Outbox` is let go of.
  Only a socket that was writing no text is still sent its close frame, `1008`, and has its client's reply
  read, through no gate: nothing of a text is left in its connection to follow them (§8.5). It is the one
  revocation path engine.md §6.8 requires. The service
  calls it from its internal door when the platform deletes a session for any reason: sign-out,
  revocation, account deletion or the expiry sweep (roadmap-service.md §8.5). It first deletes the
  session and drops its cached resolution, so an upgrade under way finds neither.
- **Expiry.** A socket closes the moment the first of its sessions expires, with whatever it had queued
  unsent. The clock is read before every poll of a write. Nobody is told that a session expired as it does,
  so an expiry owes no one what a revocation owes its caller; the sweep that deletes expired sessions
  revokes each of them.
- **A frame being written.** The door writes through `Outbox::while_open`, which gives the write up when
  the socket closes, so a client that reads nothing holds no revoked socket open. A part of the text may
  have left by then, or wait in the connection's own buffer, so the door sends nothing after it, not even a
  close frame, and drops the connection.
- **Keepalive.** `ping` is answered with `pong` as it is read, whatever the socket is carrying out, through
  the queue every frame goes through. A client that sends more than `LIVE_QUEUE_FRAMES` pings and reads no
  answer is closed as any slow reader is; one that reads them keeps only its own connection busy. An idle
  socket stays open for `LIVE_SILENCE`, twice `LIVE_PING_MS + LIVE_PONG_MS`, so a client that pings on time
  is never closed silent.

### §8.5 The live door (`sync_http::live`)

`GET /v1/sync/live?schema=<version>` is served over HTTP/1.1 alone: on HTTP/2 a socket would ride a stream
whose buffers no gate reaches. Every refusal is an HTTP answer given before the connection switches, never
a socket that opens and closes.

- **The upgrade.** `Handshake::new` refuses, in this order, a page from an origin the service does not name
  (`403`, `untrusted-origin`), a request over another version than HTTP/1.1 (`400`, `not-http1`), and one that
  is no upgrade to a WebSocket version 13 with a key (`400`, `not-an-upgrade`, `not-version-13`, `no-key`).
  `Origins` are the service's, given as the doors are made: each `Origin` a request names must be one of them
  byte for byte, and one that names none, or an empty one, as the phones send, passes. Only then is the
  envelope read, the version from the query's last `schema` (`RequestHead::with_query_schema`), and
  `OpenLive` run, whose refusal is its own answer: `401`, or `503` past a bound. A fault resolving the
  credentials is answered and logged once by its level, as at every door. The upgrade takes a share of its
  client's exchanges while it is answered, and its socket keeps its connection's place (§8.3).
- **The socket.** `LiveSocket::run` is one task on the doors' runtime, in `LiveSockets`, beside the
  subscriber that carries out what its client asks. It reads each message whole through `Inbox::while_open`
  and writes each text through `Outbox::while_open`, so every poll of the connection that may write a text
  takes the socket's one lock. A text is taken by `Inbox::receive`, a binary message is counted and ignored
  (`NotText`), and a ping, a pong or a close frame of the WebSocket's own is heard; the reader yields after
  each, so a flood leaves the writer its turn. The connection reads `LiveSocket::READ_BUFFER` at a time and holds at most
  `LiveSocket::WRITE_BUFFER` unwritten: a whole text beside a pong and a close frame.
- **Its weight.** A socket that waits takes some 24 KiB, as measured, and 330 at worst: its buffers never shrink, so a
  client's longest text leaves it 128 and the longest change some 126, in a buffer that doubles as it grows, and the
  kernel holds 48 of the next one while its client reads nothing (§11). The change it sends is its own copy, taken from
  the room before it is written.
- **The way to more sockets.** Changes sent in fragments of 4 KiB leave a socket no whole copy of one, and with a
  client's texts bounded at 16 KiB a socket would take 48 KiB after its longest texts and 92 at worst. Neither is done:
  fragments are untried in Safari, on Android and at Cloudflare, and the shorter bound changes what clients send. Both
  are the way once a service needs more than `LIVE_SOCKETS`.
- **Its end.** `LiveSocket::run` ends for one `Ending`, which names its close code as the clients read it: a
  phone ends quietly on `1000` and `1001`, records a refusal on `1008` and a fault on the others, and every
  client opens again after its backoff. Its task ends for one `SocketEnd`: that `Ending`, or `cut` or
  `panicked`.

  | Ending | Close |
  |---|---|
  | `Closed`: the hub closed it while no text was written: `session-revoked`, `session-expired`, `account-erased` | `1008`, through no gate, then the client's reply waited for |
  | the same: `slow-reader`, `no-room`, `too-much-followed`, `too-many-requests`, `too-many-subscriptions`, `unavailable` | `1013`, the same |
  | the same: `silent`, `departed` | `1001`, the same |
  | `Closing`: its client sent a message past `LIVE_FRAME_BYTES` (`too-long`), a text that is not UTF-8 (`not-utf8`), or broke the protocol (`broken`) | `1009`, `1007`, `1002`, through the gate behind the rest of a text under way, so a revocation still wins |
  | the same: the doors stop (`stopping`) | `1001`, the same |
  | `GivenUp`: the hub, a failed connection or a client that read nothing for `CLOSE` ended it in the middle of a text or of the door's close frame | none: the connection is dropped, as part of either may have left |
  | `Lost`: its connection ended, failed, or its client closed it (`departed`) | none |
  | the stop's bound passed (`cut`), or a panic ended it (`panicked`) | none |

  Each name is the `CloseReason` the hub counts the close under, so the socket's line and
  `LiveHub::metrics` read alike. A door that closes a socket itself ends it in the hub for its reason
  (`Outbox::leave`) once its close frame has passed, or was given up: a closed socket's gate refuses the
  frame, so it cannot end it before. Once the frame has passed the connection writes nothing more, not even a
  pong, so the client's reply is read through no gate. A socket the stop cut or a panic unwound is let go
  of `departed`, as one whose connection was lost. A close frame and its reply have `LiveSocket::CLOSE`.
  Dropped at once, a connection whose client has unread texts and sends on could be reset and the code
  lost.
- **The stop.** `Connections::serve` stops its sockets with its connections: each finishes the text it
  writes and closes with `1001` inside `Connections::STOP`, and what is left then is cut. A panic in a
  socket ends that socket alone.

## §9 Server-origin calls and maintenance

### §9.1 Calls

`Engine::call` is engine.md §6.3: requests deduplicated by `(account, requestId)`, a lease, parts
`requestId#k`, and builders that read under the scope lock. It is the only way the server writes:
`Engine::admit` takes a replica's intent alone, so no server intent skips its request.

```rust
pub async fn call<A: CallAdmits<S::ProductStorage>>(
    &self, caller: &AccountId, request: Option<&str>, tool: &str, args: &Json, admits: &A,
) -> Result<Admitted, CallError>;

pub trait CallAdmits<T>: Send + Sync {
    type Builder: IntentBuilder<T>;
    fn first(&self) -> Self::Builder;
    fn next(&self, results: &[Json]) -> Option<Self::Builder>;    // from the results so far, stored ones alike
}

pub trait IntentBuilder<T>: Send + Sync {
    fn initial(&self) -> Initial<'_>;                             // a whole intent, or a scope, its trees and his own it reads
    fn build<L: Locked<T>>(&self, server_now: EpochMs, locked: &mut L) -> impl Future<Output = Result<Built, RuleError>> + Send;
}
```

- **One lookup.** `CallRequest::look_up` is the one decision over a request's row as its lock read it:
  the request to go on with, or the call's answer. Every admit (`CallPart::claim`) and the final write
  go through it. It reads the row by the call's `Standing`: `New`, `Resumed` once it has replayed a part,
  `Started` once it has stored one. Only a new call opens a row, and only a started one goes on whoever
  holds the lease. The row under the lock says which parts exist, so there is no fencing token.
- **A part.** `claim` answers the part's stored result, the call's answer, or a `PartReceipt`, the only
  thing that stores one. Step 16, step R and a fault each write through it, in the transaction that
  locked the row.
- **A builder** opens a scope and the trees its command will name, judged and locked at step 3, then builds from
  what `Locked` shows it, as a rule does and by the same proofs (`own_scope`, `readable`), so an MCP tool
  reads and writes one state of its scope and of the trees it named. A builder that plans on its caller's
  other scopes, his account's or an overlay, names them in `Initial::Scope::own` as references, which the
  library keys for him: step 3.4 reads their heads with the trees, `named_own` answers each, and `head` reads
  it as `KnownScopes` says another may move it, while his account's lock holds off every write of his but
  this one. So it declines where one moved since its plan read it, with `TransientCause::Declined` naming
  them, which the engine does not attempt again: its caller plans anew. A reference there that is no declared
  product or overlay, a tree or a device among them, breaks the builder's contract, a fault
  (`FaultCause::UndeclaredOwnScope`) before it is asked, as `named_own` of one it never named is
  (`UnnamedOwnScope`). It answers `Built::Initial` (the
  intent it opened with), `Built::Intent` (another whole intent), `Built::Deltas` (deltas and guards of its
  own), or `Built::Nothing`, which advances and publishes nothing. The last two alone may carry a `detail`, the
  output a later admit or the caller needs: an intent that calls a command answers with the command's.
  `FixedIntent` is the builder of an intent known whole, and `InOrder` the admits of a call that needs
  nothing from its results.
- **Its time.** Each admit reads its own `serverNow`, which renews the lease. A push reads one for all
  its intents.
- **Its gesture.** Every intent of a call carries the request's id, or one id minted from `Entropy` when
  it has none, whatever the intent itself names.
- **Its failures.** `CallError` is a call with no answer, whose earlier parts stand: `Transient`, where
  an admit failed transient, or `Unrecorded`, where one faulted and storing its `refused internal` failed
  too. The door answers both as §6.6's transient failure, `503 unavailable` with `retryAfterMs: 1000`:
  past the lease the same request goes on from its parts. It reports both faults of an `Unrecorded`.
  A call without a request has no parts to go on from, so sending it again repeats the admits that
  stand: where a tool runs several, its door asks the caller to read before repeating, never to repeat.
- **Its request id.** engine.md §6.3 sets no length, so each door bounds the id it takes and answers a
  longer one `invalid`. The engine can't: `sync.requests` keys on the id and PostgreSQL holds no key past
  2,704 bytes, so such a call writes nothing and fails as one worth repeating, every time.

### §9.2 Epoch

`sync.meta.epoch` is drawn when the store is created. A service creates its store at each start, after its
migrations and before its claim: `PgStore::create()` writes `sync.meta`'s one row with an epoch the database
draws, as `rotate` draws one, and answers whether this call created it. Where the row is there already it writes
nothing and the store keeps its epoch, so every start may call it, and two starting at once create one store.
The claim then reads that row's rules (§9.7). `sync-epoch rotate --expect <epoch>`
changes it (engine.md §7.5), and only an import (§9.6) changes it besides. It is a binary in `sync_postgres`,
and it refuses unless the stored epoch equals `--expect`, changing nothing. The database draws the new one,
122 random bits, so a tool needs no source of randomness of its own. It reads no registry.

**What a service holds.** An engine holds one epoch for its life (engine.md §6.2 step 2): the one its
service read as it started (§8.1), once its claim was taken (§9.2, "Who has the store"), which `Engine::new`
takes with its store. Every write an answer reports, each opened by `Store::write`, proves it in its
`BEGIN`'s query, after the store's shared lock, by `sync.refuse_other_epoch`, which costs no round trip; one
that finds another is refused transient, naming both, and one that finds none is refused as a store with no
epoch. A maintenance write (`Store::maintain`, a sweep's or an erasure's) answers no client an epoch, so it
proves none. The claim alone would not do: a claim lost while its service runs lets a tool rotate the epoch
before the service learns it, and the writes in flight go on once the tool has ended. A rotation or an
import therefore needs every service started again, as its claim does already. A read takes no shared lock,
so it proves nothing: `hello` and a pull read the epoch in their own snapshot.

**Who has the store.** `claims::ServiceClaim::new(&store)` takes a service's share of the store, on a
connection of its own, before the service serves; `release()` gives it up once the service has stopped, and
it ends with its connection besides. Every service shares one advisory lock, and whatever writes
the store from outside takes that lock whole: `sync-epoch rotate`, `sync-visibility rebuild`, an import and a
pending migration each answer at once that a service or another tool has the store. A service that starts
while a tool runs waits `LOCK_TIMEOUT` and then refuses to serve.

**No write lands beside a tool.** Every write transaction shares the same lock too, from its `BEGIN` to its
end and in the `BEGIN`'s own query, so it costs no round trip. Beside a tool it waits `LOCK_TIMEOUT` and then
ends transient, as at any lock, and a tool never begins beside one. That holds for a service without a claim
too. What its claim still does:
- it keeps a tool out while the service is idle;
- it ties the service to its rules (§9.7). One without a claim writes on once the tool has ended, its flags by
  its own registry's rules, whatever the tool made of them. So a service's binary MUST take its claim first;
- a claim whose connection was lost is gone while the service still runs. `confirm()` asks, and the service
  calls it every 5 s (`Service::CLAIM_CONFIRM` in the roadmap service). It and `release()` end within
  `LOCK_TIMEOUT`: a connection that does not answer by then is a claim lost.
- a service whose `confirm()` failed stops as if told to: it stops its listeners, closes the sockets the doors
  hold, gives up what is left of its claim, and exits with a failure, reported once, that names the lost claim.
  Its orchestrator starts it again, and the new start takes a claim of its own. Until then a tool may take the
  store, and the writes still in flight wait for the tool or fail transient, as above.

The claim is its session's, so `DATABASE_URL` leads to PostgreSQL itself or to a pooler that keeps a session
on one connection, never to one that pools by transaction.

### §9.3 Retention

The library runs engine.md §6.10's G3, G4 and G5 as `actions::sweep`. `Sweep::new(&engine)` then
`run(serverNow)` is one turn: at most one batch of each kind, each in a transaction of its own. It answers
`Swept`, what each kind came to, and `has_more()` says whether a batch was full, so the next turn has work
now. A `Sweep` is one pass over what is expired: the service owns the timer, makes a `Sweep` at each tick
and runs turns of it while there is more. G6 is not a sweep: text revisions follow the binding's policy
(§6.4), pruned in the transaction that replaces a text. So a budget's age is no deadline: a scope whose texts
nobody replaces again, or forgets, keeps what it has.

| Kind | What expires | Since | Kept | A batch | What goes |
|---|---|---|---|---|---|
| `ReplicaRetention` (G3) | a replica | a push of its account dated it (`last_seen`, §6.1) | `REPLICA_GC` and `LAST_SEEN_STEP` | `SWEEP_BATCH` | the replica and all its results |
| `RequestRetention` (G4) | a request | its call started, or stored its last part (`started_at`, engine.md §6.3) | `REQUEST_RETENTION` | `SWEEP_BATCH` | the request, its parts and its answer, which are one row |
| `ScopeRetention` (G5) | a dead scope | its death (`dead_at`) | `SCOPE_HORIZON` | `SWEEP_SCOPES` | its rows, spent ids, serials and revisions, and what the product keeps of it |

- **One way to remove.** `retention::Retention` is what a kind says of itself: its name, how long it keeps an
  entry and how many it takes, how to find keys, how to lock and read their entries, when an entry's time
  began, and what goes with it. `Sweep` runs every kind through the same steps: claim the sweeper's place,
  find keys from before the horizon, lock them, read their entries again, and remove those that are still
  expired. `Retention::remove` takes `Expired` entries, which only `Horizon::expired` makes from an entry
  and its time, so a kind cannot remove what was not read again under its lock. A new sweep is a new type
  with its `Pass` in `Sweep`.
- **The horizon** is `serverNow` less the retention, to the millisecond. An entry is expired when its time is
  before it, so an entry exactly as old as its retention is kept. A replica's last push may be up to
  `LAST_SEEN_STEP` later than its date, so it is kept that step longer: never less than `REPLICA_GC` after
  its last push, and less than a step more.
- **The locks** are the ones every other writer takes, so a race has two outcomes and no third:
  - a push locks its replica's row before it reads a result. It keeps the replica and every stored answer,
    or it finds the replica gone and meets a fresh one, with `last_n` 0: its next intent is then a
    `409 gap` (engine.md §6.2);
  - a call holds its request's row from its read of it on, in the weakest mode that a delete waits for. It
    gets the whole stored answer, or finds none and runs as new. A sweep that meets a call under way waits
    for the part it stores, and then finds the lease renewed; past its lock timeout the batch fails, and a
    later pass takes it. A call resumed past the retention whose row
    goes between two of its parts answers `internal` (engine.md §6.3), and its repeat runs as new;
  - the scope is locked in `LockMode::Update`, which waits for every admission that holds it in any mode,
    one that read a global id there among them (engine.md G2, §4.2). A death is final (INV-13), so no admission
    revives a scope between the find and the purge, and the answers of a purged scope are those of a dead
    one: a pull is `gone` or `not-found`, a write and a restore are `scope-dead`. Its ids are free again.
- **One scope is one transaction.** A scope half purged would answer a digest its rows do not sum to, so a
  purge is whole, whatever the scope holds. It deletes the revisions, then the serials, then the rows, one
  statement each, and takes one advisory lock and its tables' locks: a row's lock is in the row, so the
  server's lock table does not grow with the scope. Two writers wait for it, each up to its lock timeout:
  one into the dead scope, and one into an overlay of the dead tree. Everyone else is answered at once, from
  what is committed: a pull of the scope is `gone`, a claim of a global id it still holds is `id-taken`, and
  another scope's write, a tree's creation or death among them, never meets it.
- **One sweeper.** Each batch claims a transaction advisory lock with `pg_try_advisory_xact_lock`, so the
  place and the deletes end together and no session keeps the place past its work. Where another holds it,
  the kind answers `Elsewhere` and does nothing. A holder that dies, is cancelled or loses its connection is
  rolled back by the server, which frees the place with nothing half deleted. A holder that falls silent, or
  whose statement does not end, is ended by the server after `SWEEP_TIMEOUT`, by the
  `idle_in_transaction_session_timeout` and `statement_timeout` it sets for its transaction alone. The
  memory store has no place to claim: of two turns that overlap, its commit lets the first win, as it does
  for any two writers.
- **A batch ends before the next begins.** It writes its deletes with `apply`, then ends in a ROLLBACK or a
  COMMIT, and that end is awaited, so the next batch finds the place free. Each of its steps, the opening,
  the deletes and the end, is given up after twice `SWEEP_TIMEOUT`: a statement too long for the server ends
  there first, and a batch of many slow ones is rolled back once its last has ended.
- **A failure is one kind's.** A batch that fails, panics or runs out of time is logged and leaves the other
  kinds their turn. It is whole or untouched. One that failed before its COMMIT is undone, and
  `SweptBatch::Failed` says no more. Where the COMMIT itself failed, its answer may be all that was lost:
  `may_have_removed` then holds what the batch would have removed, and only the next pass finds which it
  was. What becomes of the kind's pass:
  - a batch that found keys may have failed by one of them, whatever the failure says: a value that does not
    decode, a statement past its time, a panic in the product's hook, a session that ends at one scope each
    time. So the pass goes on behind its keys. The next pass meets them again, so a damaged entry stays
    until it is repaired, with whatever shares its batch, and everything behind it goes;
  - a batch that failed before it found a key ends the pass for its kind, as there is nothing to go on
    behind. So a server that stops answering ends it at the next batch, which cannot open its transaction;
  - `SWEEP_FAILURES` failed batches end the pass for the kind: that many say that the store is at fault and
    not an entry, and a store where everything fails logs no more than that a pass. As many damaged entries
    at the front therefore hold back what is behind them, until one is repaired.

  A kind is also out of the pass once a batch was not full, or where another sweeper holds its place. That
  may be its own last session for a moment, where the server ended it and has yet to free its locks. The
  next pass begins at the oldest again.
- **What a sweep trusts.** Two things outside it decide what it deletes, and it cannot tell that they are
  wrong:
  - the clock. `serverNow` far ahead makes entries look old: a replica goes and starts afresh at its next
    push, a request goes and its repeat runs a second time, and a dead scope frees its ids early. It reaches
    nothing else. An alive scope has no time of death, so no clock purges one;
  - the registry. A dead scope whose counters name a type that the registry no longer declares does not
    decode, so its batch fails at every pass, and `SWEEP_FAILURES` of them stop G5 for every scope behind.
    Whoever retires a type clears the dead scopes that hold it first.
- **The oldest first, by an index.** Each kind's keys come from its own index (§5.1), in the order of their
  time and never past the batch, so a find costs its batch and not its table. Within a pass a batch goes on
  after the last key of the one before (`Dated`): PostgreSQL keeps the index entries of deleted rows while
  any older snapshot is open, so a batch that began at the oldest again would walk all that its pass had
  deleted, and would meet a damaged entry every time. The steps after the find probe by key.

### §9.4 Accounts

Accounts belong to the platform, and the C++ backend owns them. A product service holds only what
its engine needs: each owner's display name for a page's `header` and a key for `owner`. Its
operations keep that copy, each called through the product service's internal door
(roadmap-service.md §8.5):
- **`Engine::put_account(id, name, order)`** upserts the account, on sign-up and on a rename. A name is an
  `AccountName`: any text PostgreSQL stores, empty too, of at most 320 bytes; one holding U+0000 or longer
  is refused `PutAccountError::Name` before any statement. It is written under `Store::write(id)`, so an
  erased account answers `PutAccountError::Erased` and a fenced one `PutAccountError::Fenced`. The order is
  the `NameOrder` the platform sent the name with, a safe integer that grows with each name it sends: under
  the account's key the put reads the name kept and keeps its own only if it is not older
  (`Account::is_older_than`), so a put that arrives late leaves the newer name and answers
  `Named::Superseded`, writing nothing. A name kept before orders existed, or one a server state or an
  import names, holds order 0. A rename reaches no live socket: a page shows it the next time its tree is
  pulled.
- **`Engine::fence_account(id, order)`** answers what the account holds (`Footprint`, as
  `find_footprint` counts it) and, where it holds nothing, fences it at `order`, the `FenceOrder` the
  platform drew for the link (1 to 2^53 - 1, greater for each link after). It decides in one write under
  the account's gate and key: `write(id)`, or a maintenance write where the account is fenced or erased,
  then `accounts().lock(id)`, then the account's state, the fence kept and the footprint, all read in that
  transaction, so a push admitted before it is found and one after it is refused, never both, and a release
  that committed before the lock is seen. The decision is `FenceAsk::raise` (`server/src/fence.rs`):
  - an order at or below the one kept, standing or released, is refused `FenceError::Superseded`, worded
    from both orders, and nothing is written: a POST the platform's deadline cut and that lands late, after
    its own release or behind a later link, raises nothing;
  - an open account holding nothing, or one fenced by an earlier link, is fenced at `order`, so that
    earlier link's late release no longer lifts it;
  - an open account holding data keeps `order` as the mark, released, and is left open;
  - an erased account writes nothing.
  While a fence stands no write of the account opens: a push, a hello and a live upgrade answer `401` with
  `as: null`, as for an erased account, so a client keeps what it sent and sends it again once signed in;
  a call answers `CallError::Fenced`, transient, a rename `Fenced`, and an import refuses the account's
  line. The platform fences an account it is about to link away (roadmap-service.md §8.5), so nothing lands
  between its footprint and the link's commit. An open socket is not closed: nothing of the account is
  written to tell it.
- **`Engine::release_fence(id, order)`** decides by `FenceAsk::release` under the account's key in a
  maintenance write, and answers what it came to (`Released`): a standing fence of `order` or an earlier one
  is lifted (`Lifted`), and `order` kept released as the mark; one standing at a later order is left as it
  stands (`Older`, logged WARN with both orders), as the release of a link that a later link overtook; with
  no fence standing, `order` is kept as the mark where it is greater than the one kept (`Recorded`), else
  nothing changes (`Already`). It is idempotent. An erased account writes nothing (`Erased`): its erasure
  deleted the fence's row, and the mark kept for good refuses every write after it, so no order need
  outlive it.
- **`Engine::erase_account(id)`** removes everything of the account for good, and nothing of anyone else's
  (engine.md G2). It is idempotent: an erased or unknown account answers as erased, with nothing removed.
  It runs as three acts, each tree and scope in a transaction of its own, so none holds more than one
  tree and its overlays; no act waits for a tree while it holds another, or for a gate while it holds a row:
  1. **Close.** Under the account's gate (§7.2), a maintenance transaction takes the account's key whole,
     then locks its replicas, then its requests, each in the sweep's key order, before any scope: a push
     holds its replica and a call its request, and each then takes its scopes. It deletes them, the
     replicas' results, and the account's row, keeps its mark, and calls the product's `account_erased`.
     Once it commits no write of the account opens: a push answers `401` with `as: null`, a call
     `internal`, a `beforePull` and a rename `Erased`; a write that waited for the key reads the mark
     after it. Then `Frame::Erased` closes the account's sockets (§8.2).
  2. **Kill.** Each tree of the account that is alive dies with every overlay of it, whoever's, one tree a
     transaction (`lock_with_overlays`), and its deaths are published as it commits: every other reader
     hears `not-found`. A tree dies under the account's gate and those of the owners whose overlays die,
     trying theirs as step 15 does (§7.2): one held, it rolls back, waits for it holding nothing and goes
     again, so the deaths leave after every change those owners committed first. Past
     `ADMISSION_ATTEMPTS` the act is transient, and the platform calls again.
  3. **Purge.** Each tree, then each other scope the account owns, goes with its head, its rows, spent ids,
     serials and revisions, a tree with every overlay of it, one a transaction, the product's
     `scopes_purged` beside it. A tree's deaths are published again before its rows go, for one whose
     first answer was lost. A tree found alive here faults (`FaultCause::ErasedAlive`): its readers have not
     heard it die.

  An erasure that fails leaves the account closed and the rest to the next call, which the platform makes
  until one answers: each act finds what is left by the account's key, and a dead tree is purged as an
  alive one is. The mark is the account id's SHA-256, kept for good: account ids are never used again
  (engine.md G2), so it refuses no one else, and it is what makes a late push, call, bind or `beforePull`
  find nothing to write into, however long it waited. A new account's first push, which may come before
  its `put_account`, has no mark and is admitted.

  An import (§9.6) brings no erased account back: one the store's marks hold refuses it.

  **Not settled.** A push that holds the account's key past `LOCK_TIMEOUT` makes act 1 transient, and the
  platform calls again. A backup restored from before an erasure holds the account again: it is erased a
  second time.

### §9.5 Digest audit

`sync-digest audit --registry <file>` holds every scope's head against what its rows come to, and
every row against what the engine would write for its record. It reports:
- each head that does not decode, or whose kind, owner or tree is not the one its key names, or for a tree
  whose governing record is not its owner's;
- each head whose digest, whose count of a capped type or whose `open` is not what its rows come to, or whose
  clock is behind a server stamp they hold. `ScopeSums` works these out, for an import (§9.6) as well. Of a
  scope with a row that does not decode, it compares the digest alone;
- each row that does not decode, whose text is not the one its hash was kept for or not the one the engine
  writes for its record, whose `seq`, `rc` or `ru` is not its text's, whose `boot`, `visible`, `parent` or
  `refs` is not what its record makes it, or whose seq is past its scope's head's.

It holds `boot`, `visible`, `parent` and `refs` to the registry it is given, so one whose rules are not those on record
(§9.7) finds each flag that differs.

It reads one snapshot, so it may run beside a service, in slices of `TOOL_SLICE_SCOPES` heads and of
`TOOL_SLICE_ROWS` rows or `TOOL_SLICE_BYTES`, so its memory does not grow with the store. A finding never
stops it: it prints the first `TOOL_FINDINGS`, how many more there are, and how many scopes and rows it read.
A fault does, such as a slice that runs out of `STATEMENT_TIMEOUT`: it prints what it found and read before it,
then the fault, and exits 2.
It is a tool, never a repair path. Engine.md has no repair, and a mismatch is a defect to find.

**A clean audit does not say** that the store is whole. It leaves unread:
- what is gone: a dead row or a spent id, which no digest covers, and a tree's or an overlay's head without
  an alive row, deleted. A spent id that is gone can be used again;
- a head's `seq` ahead of its rows', its clock ahead of theirs, and its `dead_at`;
- whether a tree, its record and its overlays live and die together, and whether a child's parent is there.
  An import checks both;
- `row_serials`, which the next serial is taken from, and a head's count of a type without a cap, which
  nothing reads;
- revisions, accounts, replicas, results and requests. A read proves the texts among them (§5.1).

Every binary of `sync_postgres` reads `DATABASE_URL`, and takes the service's registry file where it
reads rows. Its exit code is 0 when it did what it was asked, 1 when the store's
state refused it, an audit found anything or a rebuild met a row it cannot read, and 2 when it did not run to
its end.

### §9.6 Import

`import::ImportStore::new(server_now).run(write, input)` fills a store that holds no scope from another
server's. It is the only bulk write, and a service's own tool runs it once, before the service serves. It
writes the engine's part in the transaction it is given and hands it back, so the caller writes the
product's tables and commits both, or rolls back and has had a rehearsal. One that fails is rolled back. It
takes the store whole in that transaction (§9.2), so beside a service it is refused, and a second import waits
at its own `BEGIN` and ends transient.

**The input** is UTF-8 text, one entry a line. A line is the lowercase hex sha256 of the entry's JSON, a
space, the entry's canonical JSON and `\n`, at most `IMPORT_LINE_BYTES` long. An entry is an object of one
member. They stand in one order, which the reader holds them to:

| Entry | Holds | Stands |
|---|---|---|
| `account` | `{id, name}` | first, by the bytes of the id |
| `scope` | `{key, state, deadAt?, owner?, seq, clock, open, counters, digest, rows, spent, revisions}`: its head, and how many of each entry below follow | after the accounts, by the bytes of the key |
| `row` | a row in its full form: `{t, id, life?, born?, f?, x?, v?, seq, rc, ru}` | after its scope, by type and then by the bytes of the id's JCS, the spent ids among the rows |
| `spent` | a spent id's thin form: `{t, id, life, born?, seq}` | the same |
| `revision` | `{field, rev, text, archivedAt}`: a superseded head of a text field, and when it was replaced | after its row, by field and rev |
| `end` | `{accounts, scopes}`: how many of each there were | last |

- A row stands in its full form, not its page form: a dead row of a revivable type keeps its fields, and no
  page carries them.
- `deadAt` stands iff the scope is dead or purged, `owner` iff it is a tree: every other key names its own.
- A product's governing record is found by the tree's id, so no line names it.
- `archivedAt` always stands: there is one form, and a `revision` entry without it, as an older exporter wrote, is
  refused. A server that kept no such time has its exporter write the export's own, so the age counts from there.
  The import prunes nothing: the scope's next replaced text does, as it would have in the source.
- `ImportWriter` writes the form, and a test reads back what it writes.

**No mark** is imported: `tools/copy` reads the C++ database, which keeps none, as it deletes an erased
user with everything of it. An exporter of a Rust store must write its marks, and the import keep them, or
the store it fills forgets who was erased.

**No replica, result or request** is imported. Under a fresh epoch every client takes a new replica id
(engine.md §7.5), so nothing would ever ask for them, and none has a date to make up. A client sends again
what the old server had acknowledged and its new pages do not show. A call of the server's that is repeated
across the import runs as new.

**The checks.** A digest covers only what a page shows, so an import holds each entry to what an admission
could have written:
- **The line:** its sha256, its length, canonical JSON without U+0000, one entry of the shape above, in its
  place.
- **The account:** one the store has not erased (§9.4). An account whose mark the store holds refuses the
  import, named by its line as `account <id> is erased in this store`, whatever it holds: the import stays
  whole or nothing, and its operator copies again from a source taken after the erasure. The import holds
  the store's claim whole, which every erasure shares, so no erasure commits while it reads the marks.
- **The scope:** a key this registry serves, and an owner with an account; a death where its kind may die, its
  date and its clock at most `MAX_SKEW` past now, the date at most `MAX_SKEW` before the greatest `ru` of its
  rows, and the clock no lower than a server stamp below it; the
  digest of its alive rows; as many rows, spent ids and revisions as it tells of, and none if it was purged;
  a counter for each capped type and for no other, as many as its rows alive; `open` as its opener says.
- **Any record:** a type this registry declares in this kind of scope; an id its pattern takes; a seq from 1 to
  its scope's; every stamp set, and it, `rc` and `ru` at most `MAX_SKEW` past now; each
  field one the registry declares, its value in its domain and under its length; each text's rev from 1 to the row's seq; no more than `MAX_RECORD_BYTES`.
- **An alive record:** a life where its type has one, and `born` where its ids are minted; every client field
  of a type put whole at its life's stamp; every serial set; a parent in its own scope where its type has one.
- **A dead one:** a row only where its type keeps its dead, with no field where it never revives, and a spent
  id only where its type spends them.
- **A revision:** of a text field, under its length, older than the text its row holds, or than the row
  where it holds none, under no blank text that forgets, and replaced no later than the import's own clock.
- **The store:** one scope for each global id; for each tree its governing record in its owner's scope, alive
  as long as the tree is, and for each such record alive its tree; for each overlay its tree, dead from the
  same moment or alive as it is.

**A refusal** names every fault it found, each by its line, its scope, its record and the rule, with the
values that broke it, and stops at `TOOL_FINDINGS`. Nothing is kept of a refused import, its epoch
included.

**Not checked,** since the input cannot tell or an admission allows it:
- whether a field's value is the one the old server held: a value changed together with its line's hash and
  its scope's digest is another valid store. The exporter proves what it read (a service's copy compares);
- when a scope died that holds no row: a wrong `deadAt` there has nothing to lose. Where one holds rows, the next
  sweep would purge them by a date in the wrong unit, so one before their last write is refused. A true death
  that a clock set back dated so is refused with it: its exporter dates the tree and its overlays at their rows'
  greatest `ru`, which only puts the purge off;
- an `rc` past its `ru`, which a write after the clock was set back leaves, and a revision's time against
  another's of its text, for the same reason;
- a life's stamp against its `born`, which an admission may set apart;
- a head's seq above its greatest row's, which deletes and purges leave;
- the actor of the stamp on a field the server writes;
- a `time` value past now;
- what only a product's rules say of its records, whether a reference names a record, and whether a child's
  parent is alive;
- a count above its cap, which a lowered cap leaves behind;
- two equal serials of one group, which a command may write.

**Its cost.** It reads the input once and writes it in slices of `TOOL_SLICE_ROWS` entries or
`TOOL_SLICE_BYTES`. It holds one slice; of the open scope its counts and the ids of its parents and their
children; and of the whole store each account's id, each scope's key, 16 bytes for each global id, and the
32 bytes of each mark the store held before it.

### §9.7 Visibility

A row's `visible` flag follows the rule its type had when it was written: `TypeDecl::visibility`, which is
its `life`, its `visibleWhen`, or that it holds any register or text, whatever its name (engine.md §2.4).
`sync.meta.visibility` records the rule of each type.
- **What makes a rule another one** is a `visibleWhen` that lists other fields, and a type that moves between
  the three. A field added to a type or taken from it is none: without a `visibleWhen` its rule names no field.
  So a release that adds one serves at once, and so does the one before it if it comes back. Going back to a
  registry with another `visibleWhen` needs a rebuild, as going forward did.
- **At its start** a service's claim (§9.2) compares the rules on record with its registry's. A type whose
  rule differs, or has none on record, refuses the service if the store holds a row of it, and the refusal
  names the type and both rules. A type the store never held is no mismatch. The claim then records the
  registry's rules, in the same transaction, so every flag a service writes follows a rule on record. Two
  services whose rules differ never serve one store at once.
- **`sync-visibility rebuild --registry <file>`** derives every flag again by the new registry, of
  every type, so it also mends a flag that went wrong under a rule on record. It walks the whole store by the
  primary key in the audit's slices, each committed by itself.
  It runs while no service does: a hello in its midst would count some rows by the old rule and some by the
  new. It takes the stale rules off the record first and records the new ones last, so after one that was cut
  short neither registry's service serves until another has run to its end. One cut short by a fault prints
  what it found, read and changed before it, then the fault, and exits 2.
- **A row it cannot read stops nobody else.** It keeps the flag it had, the walk goes on and the new rules are
  recorded, so every service serves. The rebuild prints the first `TOOL_FINDINGS` such rows and how many more
  there are, and exits 1. Such a row may be counted by the old rule in a hello until it is repaired and
  another rebuild has run; every read of the row itself faults. A row of a type the registry does not declare is
  one of them.
- **The other derived columns** (`parent`, `refs`, `boot`, `row_serials`) have no such record. A registry that
  names another parent field, adds, drops or moves a ref, changes which rows a boot carries, or numbers by
  other fields needs its stored rows written again. The audit finds the first three.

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
  - open live sockets, the scopes they follow, the frames and bytes queued, the longest queue, what the room holds and
    the closes by reason (`LiveHub::metrics`);
  - sweep counts, by kind: the events below carry them.
- **The request's line.** Every hello, push and pull leaves one `info` line as its answer ends or its
  connection does: `operation`, `outcome`, `status`, `addressed`, `received`, `sent` and `micros`. A request that
  reaches no door leaves none: a `404`, a `405` (a `HEAD` among them) and a head answered a bare `400`, `414` or
  `431`. `outcome` is `ok`, the answer's code, or why the door answered itself: `client-exchanges`,
  `client-held`, `doors-held`, `queue-full`, `stopping`, `faulted`, `panicked`, `broken-body`. It has no `status`
  where the connection ended before the answer was given, and is `unanswered` where no outcome was known by
  then. It is `untaken` where the connection ended before its socket took the whole answer.
  `sent` is what the socket took of the answer's body, which is not proof that the client read it.
  `addressed` is false where the service's edge named no one address for the client: on every line, it means
  that the edge or the header's name is set up wrong. The line names no account, address, scope or token.
  A request its door has no answer to leaves one line more, and none leaves a third of the door's own.
  An upgrade leaves its line as any request does, its `outcome` `upgraded` with `status` `101`, or why its
  head was refused: `untrusted-origin`, `not-http1`, `not-an-upgrade`, `not-version-13`, `no-key`.
- **The socket's line.** Every live socket leaves one `info` line as it is let go of: its `reason`, by the
  name the hub counts its close under, the `code` of its close frame where it sent one, `micros`, the texts
  it `sent` and their `sent_bytes`, and the messages it `received` and `ignored`. A socket the stop cut ends
  `cut`, and one a panic ended `panicked`.
  It names no account, address, scope or token.
- **Logs.** Each decision a client cannot see is a structured `tracing` event naming the values that
  made it. Of what a request's body, cursor or frame holds, a line prints the id of a replica it refuses, and no
  other text: a fault is told by its kind and its place. **An error never holds a value that was sent or stored**,
  text or number, since a rating or a lift is a person's as much as a sentence is. It holds the value's kind and
  the bound it broke (`a number above 10`), so neither its message nor its `Debug` can tell more. The numbers it
  prints are the engine's own, a seq, a time, a count or a length, and those of a registry's declaration
  (`DeclaredValue`). A name or an id is quoted up to 40 bytes (`FoundName`, `FoundId`), so no client sets the length of a
  line. A caught panic is told as `a panic`: its message is not kept, and the process's own panic hook tells its
  place. A product quotes a column it cannot read (`UnreadColumn::quoted`) only where the column holds a closed set's
  name, an id or a count of its own. A data exception of PostgreSQL (class 22) is told by its code, since its message
  quotes the value:
  - a refused or failed `beforePull` run: `warn`, its scope, command and the answer or the `CallError`;
  - a push body that is not a push request: `info`, the `PushRequestError`;
  - a push that names another account than it is served as: `warn`; one whose replica is bound to another
    account: `warn`, the `AdmitError`;
  - a push that stopped at an intent: `warn`, its `n` and the `AdmitError`;
  - an admission of a replica's intent that faulted: `error`, the `StoreFault`;
  - an admission whose publisher panicked after its commit: `error`, that it did;
  - a push that could not bind its replica, so took no intent: the `StoreFault`, `warn` where it is
    transient and `error` where it is a fault;
  - what a push could not do beside its answer: `warn`, the fault or panic of taking its binding back, of
    its prune or of its session's replica, and the fault of reading the intent it left;
  - a pull body that is not a pull request: `info`, the `PullRequestError`;
  - a cursor reset: `info`, its scope and `ResetCause`;
  - a call its request answers: `info`, the tool, the part it stopped at, the answer's code and whether
    the request had stored it;
  - a call's result its request takes no more: `info`, the tool, and the same two of the request's answer;
  - an admit of a call that faulted: `error`, the `StoreFault`;
  - a call's last transaction that failed: `error`, the `StoreFault`, the tool and the code of the result
    that stands;
  - a stopped admission whose rollback failed: `warn`, the `StoreFault`;
  - a live frame that is none of `sub`, `unsub` and `ping`, or misshapen: `info`, the `ClientFrameError`;
  - a live socket closed because its `sub` could not read the trees it names: `warn`, the `StoreFault`;
  - live sockets with no place for one more in the process, or for one more anonymous client, the `LiveRefusal`, and
    those that hold or follow more than they may together, the `CloseReason`: `error`, with how many are open and never
    whose, once a window for each bound;
  - a client with no place for one more live socket, the `LiveRefusal`: `warn`, the same way, as one person or one
    script reaches that bound alone. Every upgrade refused is on its request's line, as `503`, and every close on its
    socket's, with its reason;
  - a live socket's first message that is no frame: `info`, the `ClientFrameError`. The rest are counted on
    its line;
  - a connection or a live socket that panicked: `error`, that it did;
  - a batch of a sweep: `info`, its kind, how many replicas, results, requests, scopes, rows and revisions
    it deleted, and whether more is left; `info` where another sweeper holds the place; and where it failed
    the `StoreFault`, `warn` where it is transient and `error` where it is a fault, with whether the pass
    goes on. A batch that found keys also tells since when its first and last entries were kept, so an
    operator finds it between those times by its kind's index, and one whose COMMIT failed what it may have
    removed. No key is named, as a request's is any text its client chose.
  - an erasure: `info` as it answers, with how many trees it killed and how many replicas, results,
    requests, scopes, rows and revisions it removed, and no account id; `info` for a push, a call or an
    upgrade of an erased account refused, and for a call's result left unwritten;
  - a request its door has no answer to: `warn` where its `StoreFault` or `CredentialsFault` is transient,
    `error` for any other fault and for a panic. It is written once, where the fault came to light and before
    anything more is waited for, so it is there though the client has left;
  - a request refused with `503` as the doors' room or the engine's queue is full: `error`, the `ShareRefusal` or the
    `EngineRefusal`; and one refused at a bound of its client's own, its exchanges or its bytes: `warn`. Each once a
    window for its bound. Every such request is on its own line, by its `outcome`;
  - a connection closed at `Connections::OPEN`: `warn`, how many are open and how many live sockets are among them. The
    edge answers `502` at once for what it brought. A request is sent again after its client's backoff; a device whose
    upgrade it was sees changes at its pulls until it opens a socket;
  - a listener that accepts nothing: `error`, the system's error, and it is asked again;
  - the stop: `info` with `unanswered`, how much of the engine's work ended with its client gone, or `warn`
    with the connections and the work it cut.
- **Reports.** An `error` line is a report. A failure that repeats while its cause lasts is told by one a window, five
  minutes (`FailureWindow`): live sockets that lack a place or room, and requests that lack room. A client at its own
  bound is told of the same way, by a line that is no report. No other refusal is told as a failure.

## §11 Bounds

Engine.md §9.7 and Appendix B fix the protocol limits. The library adds only bounds on its own
resources. Each is a constant in `sync_core::limits` or on the type it bounds, and a test pins it.

| Bound | Value | Effect when reached |
|---|---|---|
| `JSON_MAX_DEPTH` | 1 000 levels of arrays and objects | the body is malformed (engine.md §9.1); the parser holds at most this many open containers |
| `ENGINE_QUEUE` | 256 pushes or pulls waiting | the door answers `503 unavailable` |
| Engine runtime workers | the engine's pool size, which the service gives | — |
| A client's turns | half of the workers, at least one, in the doors' room and any beside it together | its further work waits, with no place in the queue |
| The doors' pool | the service gives it; 4 connections are a reasoned start, as a hello is one short snapshot | a hello waits for one |
| `Allowance::CLIENT_EXCHANGES` | 16 for an account or an address: eight devices, each with a push and a pull | the door answers `503 unavailable` |
| `Allowance::CLIENT_HELD` | `SCOPED_RESPONSE_MAX_BYTES`, 68 MiB of bodies and answers for an account or an address beside one exchange, which is served alone whatever its length. It is the longest answer engine.md bounds: a scoped push's, which stands alone in its batch, or a pull's of 64 pages with 64 KiB for what each has beside its rows | the door answers `503 unavailable` until some of it is written |
| What the doors hold, and a room beside them | the service gives it, from its container's memory; 256 MiB for both is a reasoned start | the door answers `503 unavailable` |
| `Connections::OPEN` | 512, the live sockets among them, unless a listener has another bound: not a guess, but what a service's sum of memory carries beside its rooms and its workers | the next connection is closed as it is accepted |
| `Connections::IDLE` | 150 s without a whole head, past the 2 minutes Caddy keeps an idle connection | the connection is dropped |
| `REQUEST_TIMEOUT` | 60 s from a request's head to the last byte of its answer | the connection is dropped |
| `Connections::HEAD_BYTES` / `HEAD_LINES` | 64 KiB read without a head's end, unless a listener has another bound / 100 header lines, each of which takes over a hundred bytes once it is parsed | a bare `431` |
| `Connections::STOP` | 5 s | what is under way is cut |
| `LIVE_QUEUE_FRAMES` / `LIVE_QUEUE_BYTES` | 256 / 1 MiB per socket, some 16 of the longest changes | the socket is closed |
| `LIVE_REQUEST_BYTES` | 1 MiB of requests not carried out per socket; to leave 4 096 scopes and follow as many takes half of it | the socket is closed |
| `LIVE_ROOM_BYTES` | 4 MiB waiting in all sockets together, a change counted once: some 64 of the longest | the client that holds the most loses its fullest socket, until the rest fits |
| `LIVE_FOLLOWED_BYTES` | 4 MiB for the scopes that all sockets follow, 432 bytes and its name twice for each that follows one: some 8 000, so 500 trees with their overlays on each of a person's 8 devices | the client that follows the most loses the socket that does, until the rest fits. An account of more has its sockets close in turn, each opening again after its backoff, and lives on its pulls between |
| `LIVE_READS` | 1 socket's `sub` read for at once, 64 scopes at a time | the next waits its turn, and misses no change |
| `LIVE_SOCKETS` | 128 per process, a quarter of `Connections::OPEN`, each until its connection is gone | the upgrade answers `503` |
| `LIVE_CLIENT_SOCKETS` | 8 for an account or an address: a person's devices, on each of which a browser's tabs share one | the upgrade answers `503`, and the client sees changes at its next pull |
| `LIVE_ANONYMOUS_SOCKETS` | 64 for every anonymous client together, half of `LIVE_SOCKETS` | the upgrade answers `503`: past 64 readers of public trees at once, each further one sees changes by its pulls, at most `BACKOFF_LIVE_CEILING` apart |
| `LIVE_SILENCE` | 70 s with nothing whole either way, twice a ping and its pong | the socket closes with `1001` |
| `LiveSocket::CLOSE` | 5 s for a close frame and its reply | the connection is dropped |
| `LiveSocket::READ_BUFFER` / `WRITE_BUFFER` | 4 KiB read at once / 256 KiB unwritten, a whole text beside a pong and a close | — / the socket ends |
| `LIVE_SUBSCRIPTIONS` | 4 096 scopes per socket: a product scope and 2 047 trees with their overlays | the socket is closed. An account that follows 2 048 trees with their overlays is closed at every connection, and lives on its pulls |
| `AccountName::MAX_BYTES` | 320 bytes, an e-mail address's longest | `put_account` answers `PutAccountError::Name` before any statement |
| `ClientFrame::MAX_SCOPE_BYTES` | 16 384, whose answer fits `LIVE_FRAME_BYTES` with every byte escaped | the client's frame is ignored |
| `LiveHub::SHARDS` | 256 | — |
| `STATEMENT_TIMEOUT` | 5 s a statement of a write or a read | the transaction is undone: transient where it only waited for locks, else a fault (§7.3) |
| `SWEEP_BATCH` | 500 replicas or requests a batch | the sweep says there is more, for its next turn |
| `SWEEP_SCOPES` | 1 scope a batch | the same; a scope's rows have no bound of their own here, only their caps |
| `SWEEP_TIMEOUT` | 60 s a statement, twice that a step of a batch | the batch is undone and its place is free |
| `SWEEP_FAILURES` | 10 failed batches of a kind in a pass | the kind's pass ends; the next one begins at the oldest |
| `TOOL_SLICE_SCOPES` / `TOOL_SLICE_ROWS` / `TOOL_SLICE_BYTES` | 500 heads / 1 000 rows or entries / 4 MiB | the slice ends there, and the tool or the import goes on with the next |
| `IMPORT_LINE_BYTES` | 8 MiB | the line is refused |
| `TOOL_FINDINGS` | 100 | the import is read no further; the audit and the rebuild print no more, and say how many more there are |
| `LAST_SEEN_STEP` | 1 day | a replica's next bind dates it; G3 keeps it that much longer than `REPLICA_GC` |
| Owner gate stripes | 4 096 | — |

**Who can fill the doors.** Of 256 MiB, three accounts that read none of their answers leave 52 MiB to
everyone else, and it takes a fourth to fill them. They hold it until `REQUEST_TIMEOUT` at most, and may ask
again. An account needs few rows for it: a pull may name one scope `PULL_MAX_SCOPES` times, so 1 MiB is enough.
An answer engine.md bounds fits one allowance: a hello's within `HELLO_RESPONSE_MAX_BYTES`, 64 KiB, an
ordinary push's stops within `PUSH_RESPONSE_MAX_BYTES`, 4 MiB, and a scoped push's and a pull's within
`SCOPED_RESPONSE_MAX_BYTES`, which `Allowance::CLIENT_HELD` is. One answer can pass it: the copies of a
batch's first `n` go together whatever their size, up to `PUSH_MAX_INTENTS` results of 4 MiB each, and
only a client that does not conform sends copies. An account whose one answer is longer than
`Allowance::CLIENT_HELD` holds that much alone, up to all the doors hold, and may ask for it again from its
stored results.

**What is in memory beside what is held:**
- **Answers while they are made.** Room is asked for an answer once it is there, and one that finds none is
  dropped. So at most one answer for each engine worker is in memory unheld, of which one client makes at most
  half: `Allowance::CLIENT_HELD` each, for the answers engine.md bounds.
- **A body as it grows.** Room is asked for what has just been read of it, so at most one body's growth is
  unheld for each exchange that reads.
- **The live sockets.** `LIVE_SOCKETS` of 330 KiB each (§8.5), `LIVE_ROOM_BYTES` and `LIVE_FOLLOWED_BYTES`, 49 MiB in
  all. A followed scope takes some 500 bytes at most, for an overlay whose tree nobody else follows, and 120 to 170
  where many follow the same.
- **The other connections,** 384 of `Connections::OPEN` while every socket is open. Behind such an edge as §8.1
  describes, each takes up to 170 KiB beside its answer's share, as
  measured: a head as read and parsed, and 68 KiB that the kernel holds of an answer nobody reads. The kernel's part is
  that small only where the deployment bounds it. A container's `tcp_rmem` and `tcp_wmem` do, for every connection it
  has; 64 KiB each way is no slower between two containers of one host.

A service leaves room for all four. Measured on Linux with 8 workers, 256 MiB for the doors and the probe's
engine over PostgreSQL, the process's resident memory, before a client's turns and the check of each answer
were added, so one account could make all 8 answers at once:

| Under way | Highest |
|---|---|
| nothing yet | 7 MiB |
| 8 pulls of 64 MiB | 580 MiB, and 72 MiB once they are answered |
| 3 such answers no one reads, then 8 such pulls, beside 1 000 heads of 60 KB that never end | 881 MiB |

## §12 Conformance and tests

### §12.1 The corpus

`sync_conformance` discovers every file of the golden corpus and keeps a ledger that gives each file
one standing:
- **claimed**: a runner of the crate answers every vector of the file;
- **client**: a client-role file, which no runner of the crate runs.

A product's corpus stands beside its registry, and that product's service runs its share.

The standings follow the role table of the corpus README: client holds client-role files only, and a
client-role file is claimed where `sync_core` holds its rule: `fracindex/*`, the order key's
([sync-client.md](sync-client.md) §9.1). The test fails on a file
with no standing, a standing whose file has vanished, a file the role table gives no single role, a
standing outside its file's role, and a claimed file's vector that is unanswered, answered twice or
answered other than its `expect`. Every all-role and server-role file is claimed.

Each claimed file that holds server states runs against both stores through one harness, which asks a
store three things: to seed a state, to dump all it holds, and how many statements it sent:
- **`sync_memory`**, whose codec is exactly the corpus's server state JSON;
- **`sync_postgres`** on a scratch database. Each dump is seeded again, and every column of every table
  must come out of it as the engine left it, so a column no dump shows is compared too.

A claimed file that holds none runs once, and the test finds out one that holds a state and is served
by no store.

The state's parts are split across the engine:
- `clock` seeds the engine's `Hlc` and is read back from it;
- `product` is the probe's own tables, through its storage trait and the memory store's
  `ProductSection`, which is handed the state's rows and projects the probe's findings from them, so
  the state's JSON carries no read model;
- a revision carries the time it was replaced, `archivedAt`;
- every scope with rows or spent ids has its head, so the codec refuses a headless one.

So a PostgreSQL run seeds and compares exactly what a memory run does, a crash, a failure and a fault of
a commit included. Every server state the corpus writes round-trips through both stores, none pinned. The
one part PostgreSQL does not hold is the section of a product whose tables the library does not build: it is
kept beside the store, and the test pins how many states have one.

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
- Every live socket is sent exactly the frames a plain model of engine.md §6.8 gives it, after every step
  of random scripts that subscribe, ping, commit, publish, kill, revoke, expire and close in any order, a
  `sub` stopped before and after its read, with others waiting behind it, among them.

### §12.4 PostgreSQL

On a real PostgreSQL these tests show that the locks hold and every failure rolls back completely:
- concurrent pushes from one replica, competing writers in one scope, and cross-owner overlay writes
  against a tree's death, with zero deadlocks outside the step-15 cases engine.md allows;
- a `409` taking its binding back while another server pushes as the same replica, at each point the two
  can cross; and a push cut off before and after every store call it makes, or cancelled while its commit
  is in flight, then sent again, each intent applied once;
- a push's statements: the same for each intent it admits, each it answers again and for its bind and
  prune (`budgets.json`), however many results are stored, the two reading only their own replica's
  entries;
- each statement of one admission of every kind failing, transient and as a fault, and of a command and a
  refusal having its connection lost: nothing is written but the fault's own count, nothing is published,
  and the next push goes on;
- each statement of a call of two parts broken, the parts committed by then standing: after a transient
  failure or a lost connection the same call past its lease ends with each part once, and a fault refuses
  the call for good;
- a present, a dead, a dead revivable and a spent row whose text is altered, cut short, respaced or another
  row's: one fault to a page, a lock, a find and a write, and no table changes; and a present row whose
  `seq`, `rc` or `ru` column is altered: a fault to its write, and no table changes;
- every keyed statement reading only its keys' index entries, counted in the transaction beside a
  few large scopes and again beside thousands of small ones, one of the ids asked for in every scope, each table
  vacuumed, under the plan made for its own values and under the general one;
- a hello's reads and a boot's page and count, beside the same two layouts, reading only the rows
  they answer with however many dead and spent rows lie between them;
- `find_alive` reading only a scope's alive rows, and each of the probe's finds only what it answers,
  beside the same two layouts;
- `find_owned_rows` reading only the account's heads and the asked types' rows of his alive scopes, one range of the
  primary key for each scope and type of its kind, beside 20,000 rows of another type in his own scope, a closed
  tree of his and the same two layouts of other accounts, and answering as the memory store does;
- the journal's vectors of kept revisions, each played through both stores, and 300 random batches under a budget
  of each bound alone and of all at once, both stores keeping the same texts after each: ties of time and rev, a
  clock that steps back, texts put again, dropped and forgotten, and two scopes in one batch;
- one life of two texts, forgotten alone, twice, both at once and beside a replaced one in either order, refused,
  answered again and undone, admitted through both stores alike, exported and imported, each audit clean;
- a replaced text in accounts of 9, 499 and 500 kept ones under a budget of 500, under both plans and beside the
  same two layouts, the table vacuumed: one index entry for each it keeps, no row and no TOAST chunk of any, and
  beside those only the row and the chunks of the one it removes;
- a text of 300 revisions forgotten in an account of 500, and all 201 texts of it at once, under both plans and
  beside the same two layouts: their own entries and rows alone, and with a replaced text beside the one, an entry
  more for each text the account held;
- `find_rows_in_scopes` probing each key and each scope it finds once, under both plans before and after an
  `ANALYZE`, for 6 keys and for 602 past two slices, beside 2,000 other accounts' trees, and answering as the
  memory store does for a dead, a missing, a repeated and another owner's key and for none;
- every probe command taking as many statements beside sixty rows and twenty-five deltas as beside
  one, and leaving in PostgreSQL the answers, the state and the findings it leaves in memory;
- two servers at once, over one database: two replicas of one account that start a run share the one
  run, and two accounts that copy onto one fresh board make it once, the second refused `id-taken`;
- live sockets on several threads: a `sub` against its tree closing, dying and being created, a publication
  against a full queue and against a revocation, and two commits into one scope. No socket is sent a frame
  its reader may not read or one after it closed, and none misses a `seq` of a scope it follows. A write
  polled on one thread while its session is revoked on another is never polled once the revocation returned;
- `holds_visible`, `tally_visible` and `count_boot_rows` answering as the memory store does through
  rows written, killed, spent and revived, and every corpus state seeded into PostgreSQL answering
  every scope's hello reads as the memory store does.

The sweeps (§9.3) are held to the same, and to the millisecond on both stores:
- each kind's entries on both sides of its horizon, and one more than a batch, taken oldest first;
- a replica kept `REPLICA_GC` after its last bind though its date is older, and its binds within a day of its
  date leaving its row's version as it is;
- a damaged scope between two others, unreadable, refusing its rows' delete or ending the session that
  deletes them, kept while they go; a product's hook that panics at every scope, or a lock that fails at every
  one, ending the pass at its tenth; and a store gone silent ending it at the next batch;
- every failed batch, and every commit whose write failed, answering only once its ROLLBACK was sent;
- over many rounds, a sweep against a push of the replica it deletes, against a replay of the request, and
  against a restore and a pull of the dead tree and a claim of a global id it held: every stored answer
  whole or a fresh start, and no scope left half purged;
- a purge waiting for a transaction that holds its scope in the lightest mode, and a sweep of requests for a
  call that has read its own;
- each statement of a turn failing, transient and as a fault, and having its connection or its answer lost;
  and a turn cancelled before and after every store call: each kind whole or untouched, and the next pass
  finishes it;
- one sweeper at a time, and a second that takes over from one whose session was ended or fell silent;
- every find, lock, count and delete reading only its batch's entries beside hundreds of thousands, without
  statistics, as after a restore, and after a plain `ANALYZE`; a batch reading none of what the one before
  it deleted while an older snapshot is open; and a large scope's purge reading each of its rows once where
  most scopes hold one.

The tools (§9.2, §9.5–§9.7) are held to these:
- a store of 10,000 random admissions, exported, imported and compared: every column, every page from a
  cursor and from none, and the answers to 1,000 admissions more;
- replaced texts exported and imported later: each keeps its time, and the next text replaced drops in both
  stores the same ones;
- each rule of §9.6 broken alone, each line of an input missing, doubled, moved and altered, and a fault
  after slices were written, which leaves the store as it was;
- each binary as a process: its output, its exit code and the store after;
- a changed `visibleWhen` refused, rebuilt, cut in its midst, rebuilt again and served, with a hello's count, and
  the same there and back over a row that cannot be read;
- a head and a derived column altered in each way the audit compares, one at a time;
- a service and a tool, and two tools, each kept out by the other; a write kept out by a tool and a tool by a
  write; a service that lost its claim, and one whose connection fell silent; and a pending migration beside a
  service and beside another new process;
- a revision, a result and a request's result and parts altered into other JSON: one fault each;
- a tool's slice reading only its own rows, without statistics, as an import leaves a store, and with them.

The memory store serializes its writers globally instead: of two overlapping commits the first wins
and the other fails transient, and a transaction that wrote nothing commits without moving the store
on. So admission's lock order and blocking are tested on PostgreSQL only, and the memory store's own
stress test pins that it loses no update and never shows a torn commit.

### §12.5 Budgets

`budgets.json` names, for each operation, its exact statement count and the corpus vector it is counted
at; for a push, what it sends once and for each intent; and for each file the stores serve, its total.
The harness counts statements at the connection, through a relay between the store and the server. A
statement is a query the store sends, simple or prepared: the first use's preparing and a connection's
return to the pool are trips and not statements, so a count does not depend on what ran before it. The
relay counts rows too: one for each DataRow the server answers, counted before the relay forwards it. That
includes the rows of a statement that later fails, and those the relay swallows once it falls silent. A
product's tests pin by them that a read does not grow with what else a scope holds (roadmap-service.md
§6.2).
Latency budgets are the design's targets, held on the reference machine, an Apple M-series Mac like the one they
were read on:
- decision stages on the memory store, per intent of 16 deltas: p99 ≤ 100 µs;
- push of one intent on a local PostgreSQL: p99 ≤ 10 ms;
- a 1 MiB boot page from a 10 000-row scope: p99 ≤ 20 ms;
- one frame to 1 000 subscribers: ≤ 2 ms.

Statement counts are exact. Latencies are held by three checks of one load test, `sync_conformance`'s
`latencies`, each catching a regression of shape rather than noise:
- **Against the base, in CI.** The tree this one merges into is built and run on the same runner. A scenario fails
  past 1.5 times its p99 in the median of paired rounds: one step's cost.
- **Against the anchor, in CI.** The commit `crates/conformance/latency-anchor` names is built and run on the same
  runner in the same rounds, and a scenario fails past 1.5 times its p99 likewise. This bounds drift: steps each
  within 1.5 times their base cannot add up past 1.5 times the anchor.
- **The reference, on the reference machine.** `latencies --reference` runs the head alone, and a scenario fails past
  twice its budget. CI holds no absolute time: one shared runner reads twice what another does for the same tree.

The load test times each scenario in nine rounds of at least 300 runs, after a warm-up of a tenth of a round, so a
round's p99 is a quantile of real runs, and a build's p99 is the least of its rounds', since noise only adds time.
In each round the head and every build beside it run the scenario back to back, each first in turn, so all see the
same load and none always opens a round warm; a round gives one ratio for each build beside the head, the head's
p99 over that build's. A scenario fails when the median of its nine ratios to a build passes 1.5: a doubled cost
fails, the runner's speed cancels out, and a build slowed in a few rounds does not hide a slower head. The count is
odd, so the median is one round's ratio, and fixed, so every run is judged by one rule. The boot page's tree is
vacuumed once seeded, as autovacuum leaves a store; otherwise an autovacuum reaches one build's database and not yet
another's, and the two read the tree by different plans. Where the base has no `latencies`, or not that scenario, or
speaks another protocol to its workers, the head is not compared with it, and the test says so: the change may bring
the scenario or the protocol. The anchor may not be absent so, as the drift would go unbounded: an anchor without
`latencies` fails, and so does each scenario it does not run. Every build is compiled by the head's toolchain, each
with its own `Cargo.lock`, so the checks in CI compare code under one compiler, and a toolchain's own cost shows only
under `--reference`. Locally, `latencies --base` and `--anchor` compare the tree with builds of any commits
(packages/sync/ARCHITECTURE.md, Checks), and the same scenarios run under `criterion` to read one closely.

The anchor file holds the anchor's full SHA on its first line, and on its second what that commit is. CI fails
without the file, and unless its first line is 40 lowercase hex characters naming a commit on the head's history. A
pull request moves the anchor in its last commit, which changes only the file and names the commit before it: the
pull request's own change. Its CI's base check measures that change against the tree it merges into, and its body
carries a `latencies --reference` run of the new anchor; any budget that run passes twice moves in the same review.
Merges keep the named commit on main's history, so the next pull request is held to the new anchor from its first
run. The anchor moves after an improvement, to tighten the bound, and with a change that adds or renames a scenario
or changes the worker protocol, which no earlier anchor would run. A change meant to cost more, past 1.5 times its
base, moves it too: its base check fails in its own pull request, where its author says why, and once more in main's
run of its merge, and it lands by review. No flag skips either check.

The load test runs the scenarios in this order, each round of a scenario timing the runs below:

| Scenario | Budget | The reference fails past | Runs a round |
|---|---|---|---|
| decision stages on the memory store, intent of 16 deltas | 100 µs | 200 µs | 1 000 |
| one frame to 1 000 followers | 2 ms | 4 ms | 1 000 |
| push of one intent over PostgreSQL | 10 ms | 20 ms | 300 |
| boot page of 1 MiB from 10 000 rows over PostgreSQL | 20 ms | 40 ms | 300 |

A run's log holds what it measured: each scenario's least p99, each build's beside it and the median of their
ratios. The load test's values move with every landing and every machine, so they are read there and in the pull
request that moves the anchor, and this law keeps none of them. The reference run is read on a quiet machine: one
busy with other work can pass twice a budget the code holds.

Two reads grow with a scope's rows: every boot page's `total` (engine.md §6.7 step 3) counts the boot's rows,
and hello's `holdings` (engine.md §9.2) counts the headline type's visible rows. Measured on an Apple M3 Pro
against PostgreSQL 14 with no other load: without statistics, as an import leaves a store, and after `analyze`
or `vacuum analyze`. A count's, the tally's and hello's p99 are of 30 calls, so each is the slowest of them; the
first page's is the least of five rounds of 100, as the load test read it then; a whole boot was walked five
times.

| Read | 10 000 rows | 100 000 rows |
|---|---|---|
| the boot's count, p50 | 0.5–0.9 ms | 7.4–9.2 ms |
| the first boot page, least p99 | 11.3–11.6 ms | 15.2–16.6 ms |
| every page of a boot, median | 6.7–9.0 ms (2 pages) | 15.0–18.4 ms (18 full pages of 19) |
| every page of a boot, worst | 7.5–13.5 ms | 24.7–25.4 ms |
| the holdings tally, p50 | 0.9–1.0 ms | 10.9–12.8 ms |
| the holdings tally, p99 | 1.3–1.9 ms | 12.1 ms analyzed, 25.5 ms without statistics |
| hello, p99 | 1.3–1.4 ms | 14.6–18.2 ms |

At 100 000 rows the first page's least p99, hello's p99 and every page's median stay within the boot page's
20 ms. A boot's worst page and the tally's p99 without statistics pass it; in a rerun at a load average of 3–4 a
single round's p99 of the first page ranged 16–41 ms, past 20 ms in 8 of 15 rounds; and with other units' tests
running against the same PostgreSQL the pages took medians of 21–42 ms. Both counts grow linearly, by about
8–9 ms per 100 000 rows, so the first page's least p99 passes 20 ms at about 150 000. Until a vacuum marks a
scope's rows visible neither count reads its index alone: the boot's count is a bitmap heap scan over
`rows_boot` (4 001 heap blocks at 100 000 rows), and the tally an index scan fetching every row, or, analyzed
on a table of one scope, a sequential scan. Once vacuumed each is a count of index entries. A counter on the
scope row, moved by each commit at step 13 as the digest is, is the only way found to remove the growth; it is
not taken, as no product comes near 100 000 rows in a scope.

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
  authority, the account's lock each write holds whole first among them, and `Publisher` is the relay
  boundary.
- **R-7 Schemas apart.** The engine lives in schema `sync` and a product in its own. The engine never
  reads product tables, a product never reads `sync` tables except through the store port, and there is
  no cross-schema cascade.
- **R-8 Retention from day one.** G3, G4 and G5 run as sweeps (§9.3).
- **R-9 Hello names its registry.** engine.md §2.4 defines it: a replica says hello first and sends no pull, push or
  live upgrade until a hello names its registry; one that names another, or none, stops its whole store.
- **R-10 One clock per process.** The engine owns it, and nothing else stamps.
- **R-11 Slow readers are closed.** A full socket queue closes the socket. It is never an unbounded
  buffer.
- **R-12 Strict registries.** An ambiguous registry fails to load.
- **R-13 Credentials stay the platform's.** A service accepts exactly engine.md §9.1's credentials and
  resolves them through its `Credentials` port, whose cache never outlives the session's expiry. A product's
  service mints no credential of its own, and a session's deletion completes only once every service has acknowledged the
  revocation the platform owes it (engine.md §2.4 One registry a product).
