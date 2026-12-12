# Sync server library — architecture

The server half of the sync engine as a Rust library. Its design is
[sync-server.md](../../docs/foundation/sync-server.md), its behaviour is
[engine.md](../../docs/foundation/engine.md), and the golden corpus
([`packages/api-contract/sync/corpus`](../api-contract/sync/corpus/README.md)) is its proof. No service
links it yet: the C++ server in `backend/platform` serves every product.

## What exists

- **`sync_core`** holds the library's JSON and its constants:
  - `json`: the `Json` value and its strict parser. It refuses what engine.md §9.1 makes malformed: a
    number literal that is not a finite double, a nonzero literal that rounds to zero, a key repeated
    in one object, and nesting deeper than `JSON_MAX_DEPTH`. It also refuses a lone surrogate. The
    parser is iterative, with an explicit stack of at most `JSON_MAX_DEPTH` open containers, so depth
    is policy and stack use is constant. An object keeps its keys sorted by UTF-16 code units
    (`Object::compare_keys`), so encoding never sorts.
  - `number`: a finite `Number` that is never negative zero, its ECMAScript text through `ryu-js`, and
    the safe-integer check. A literal's errors (`LiteralError`) and a value's (`NumberError`) are
    apart.
  - `jcs`: `Canonical`, the RFC 8785 text of a value, written into one caller-owned `String`.
    `Canonical::compare_record_ids` is the bytewise order records take by their ids.
  - `limits`: every constant `constants.json` holds, with durations as `std::time::Duration`, sizes as
    `ByteCount` and counts as `usize`, and the library's own bounds. A duration drops the corpus
    name's `_MS` or `_DAYS`, since its type carries the unit. A bound of one rule lives on the type
    that keeps it instead, as an associated const (`Actor::MAX_BYTES`, `Pattern::MAX_STEPS`,
    `DeriveRule::BASE_MAX_CHARS`, `TypeId::MAX_COUNT`, `ReplicaId::LENGTH`). 2^53 - 1 is
    `Number::MAX_SAFE_INTEGER`, and as an unsigned count `Number::MAX_SAFE_COUNT`.
  - `stamp` and `clock`: a `Stamp` parses once from its wire text (D-1) and orders by ms, counter and
    the actor's bytes; its `Actor` is inline, 1 to 64 printable ASCII bytes. `Stamp::new` holds the
    one 2^53 rule. `Hlc` is a pure value holding the last stamp it issued or observed; `tick` takes the
    physical time as its argument (§10.3), builds the next stamp through `Stamp::new`, and on a refusal
    names the physical time or the clock that would pass 2^53 ms.
  - `id`: `RecordId`, a string or tuple id held as its JCS and ordered by those bytes; `RecordKey`; the
    principals and request ids of §9.1 (`AccountId`, `ReplicaId`, `RequestId`); `ScopeRef` and the
    `ScopeKey` it resolves to for the served account; D-26's `DeriveRule`, D-8's `SeededId` and
    `MintRecipe`; and the `TypeId`, `FieldId`, `CommandId` and `ProductId` a registry interns, each
    bounded by its `MAX_COUNT`.
  - `declarations`: the registry of §2.4. `Registry::load` reads a registry document strictly: an
    undeclared member, a name declared twice and every rule of the reference's `registry.js` and
    `references.js` refuse it with a `RegistryError` naming the declaration and the rule. Every object
    of declarations is read as a map in the bytewise order of its names, and products, types, fields
    and commands are interned by their rank in those maps, so an id's order is its name's; each
    declaration carries the id it got, and past an id's `MAX_COUNT` there are no names to load. A type
    holds its own fields, which take consecutive field ids, and its identity holds the ids it accepts.
    The refusals are the reference's and the schema's, never more: every member is read for its shape,
    and one another identity or kind uses is otherwise ignored, as the reference ignores it. The
    commands each kind of scope runs before a pull are found once, at load.
    Its files: `reader` (the strict member reader), `names` (the name grammars and the interning of
    names to ids), `pattern` (§2.4's portable patterns, compiled once to a bounded Pike machine whose
    matcher steps in buffers it owns), `domain` (domains, bounds and quanta), `types` (types, their
    scopes, origins and dead rows), `identity` (D-8's identities, id rules and id spaces), `fields`
    (fields, their kinds and writers), `commands`, `products` (products, codes, devices and surfaces),
    `leaves` (E-8's typed references, compiled once) and `values` (ids, field values and arguments
    against the declarations).
  - `composition`: `Composition::load` reads a `composition.json` and the registries it lists, checks
    them as the reference's `composition.js` does, and loads them joined under the composition's name.
    It reads no file past `Composition::MAX_FILE_BYTES`.
  - `errors`: every error the crate answers, one variant per decision, each worded from the values
    that decided it: `NumberError`, `LiteralError`, `JsonError` and `CanonicalError`; `StampError` and
    `IdError`; `PatternError`, `RegistryError` and `ValueError`; and `CompositionError`. They are plain
    data: the module imports no declaration or stamp, and a bound a refusal names travels in the
    refusal. A value an error found prints through `FoundText`: whole up to 40 bytes of JCS, past that
    by its kind.
- **`sync_conformance`** (test-only) holds the corpus ledger and its runners. The ledger gives every
  corpus file one standing (sync-server.md §12.1):
  - claimed by a runner of this crate;
  - pending, with the build node that claims it;
  - client, for a client-role file;
  - product, for a product's server rules, which that product's own server runs, never the library
    (S-2).

  `corpus` reads each file once into a `Document` (vectors, constants, or a `.jsonl` script).
  `names` holds `CorpusPath` and `EntryName`, the name of a file's entry: a vector, or a constant of
  `constants.json`. `roles` reads the README's role table. `runner` holds the runners and their runs,
  each of which judges its own answers. `ledger` holds the standings and reconciles them with the files
  and roles. `findings` holds `Finding`, `families` holds one runner per claimed family, and `errors`
  holds `CorpusError`.
  The corpus README's role table is input: client holds exactly the client-role files, and the other
  standings hold only all-role and server-role files. A family only answers; its run compares each
  answer with the file's `expect` by JCS. The test fails on a corpus file with no standing, a standing
  for a file that is gone, a file the role table gives no single role, a standing outside its file's
  role, and a claimed entry that is unanswered, answered twice or answered differently. Claimed:
  `constants.json`, `jcs/`, `stamp/`, `hlc/tick.json`, `hlc/observe.json`, `derive/`, `registry/` and
  `identity/seeded.json`. Its tests also load every `composition.json` under `packages/api-contract`
  through the registries each lists.

## Crates

| Crate | State |
|---|---|
| `sync_core` | built: `json`, `number`, `jcs`, `limits`, `errors`, `stamp`, `clock`, `id`, `declarations`, `composition`; joins, text, digest, rows and cursors to come |
| `sync_server` | to come |
| `sync_postgres` | to come |
| `sync_http` | to come |
| `sync_memory` | to come |
| `sync_probe` | to come |
| `sync_conformance` | built: the ledger and the `constants`, `jcs`, `stamp`, `hlc`, `derive`, `registry` and `identity` runners |

## Dependency rule

sync-server.md §3's table. `check-dependencies.sh` reads `cargo metadata` and fails, naming the
offence, on a crate outside the table, a crate of the table still listed as to come, an edge between
the crates outside `ALLOWED_EDGES`, or a normal dependency of `sync_core` outside
`CORE_ALLOWED_CRATES`. Dev-dependencies count for none of them.

## Checks

From `packages/sync`, as `.github/workflows/sync.yml` runs them:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```
