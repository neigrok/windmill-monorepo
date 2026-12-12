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
    name's `_MS` or `_DAYS`, since its type carries the unit.
  - `errors`: every error the crate answers, `NumberError`, `LiteralError`, `JsonError` and
    `CanonicalError`, each worded from the byte offset or value that caused it.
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
  `constants.json` and `jcs/`.

## Crates

| Crate | State |
|---|---|
| `sync_core` | built: `json`, `number`, `jcs`, `limits`, `errors`; stamps, ids, the registry, joins, text, digest, rows and cursors to come |
| `sync_server` | to come |
| `sync_postgres` | to come |
| `sync_http` | to come |
| `sync_memory` | to come |
| `sync_probe` | to come |
| `sync_conformance` | built: the ledger and the `constants` and `jcs` runners |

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
