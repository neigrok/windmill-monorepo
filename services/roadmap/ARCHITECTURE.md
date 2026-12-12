# Windmill roadmap service — architecture

Roadmap's backend, rewritten in Rust from the C++ `backend/products/roadmap`. Specification:
[roadmap-service.md](../../docs/foundation/roadmap-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and one crate, `domain`. It holds no I/O, no async and no dependency outside its tests.

- **Records** (`records.rs`, `ids.rs`, `time.rs`): `Tree`, `Meta`, `Step`, `Edge`, `Kind`, `Mark` and
  `Pointer`, each with private fields and getters. The ids `TreeId`, `StepId` and `KindId` are built only from
  values matching their registry patterns. `time.rs` holds the
  hybrid-clock `Stamp`, the wall-clock `EpochMillis` and a stamp dated by one, `DatedStamp`.
- **Roadmap** (`roadmap.rs`): one tree's records, knowing its tree, with steps and kinds in authored order
  (`ord`, birth, id).
- **Account** (`account.rs`): the account model of §5.2, built from the tree records and the roadmaps read.
  `Account::new` runs the stages in order, each an immutable type built from the ones before:
  - `Standings`: standing, root and depth (D-3), passed down from the trees that hold their own;
  - `Opened`: each standing, read roadmap's openings, stale branches, counts and latest mark, completed as a
    least fixed point over openers;
  - `Loops`: loops among roadmaps.

  Ways back up are read on demand.
- **Reads** (`reads/`): `graph` (D-5: what a step follows through absent steps, its state and what it unlocks;
  `Debt` is what it owes), `progress`, `guides`, `legend`, `search` and `diagnostics` (a roadmap's and its
  pointers'). Their results, caps and orders are those of `backend/products/roadmap/domain/read`; each cap is a
  constant of the type whose rule it bounds.
- **Reachability** (`reachability.rs`): the bit sets, strongly connected components and reachability the
  graph and the account's loops read through.
- **Errors** (`errors.rs`): every refusal of the crate (`IdError`, `RoadmapError`, `AccountError`), worded from
  the values refused.

`crates/domain/tests/vectors` claims every case of the shared vectors the
[corpus README](../../packages/api-contract/roadmap/domain/README.md) marks as the server's, by
comparing each whole result, and names every other file of the corpus a device's.

## What is to come

In the order of the design: the folder records and the folder's guide (§5.5), Coach records (§5.6),
rules (§5.3) and edit plans (§5.4) in `domain`; then the crates `binding`, `storage`, `actions`, `mcp`
and `server`, the `roadmap` schema's migrations, the copy from the C++ database (`tools/copy`) and the
functional tests (`tests/api`).

## Dependency rule

| Crate | May depend on |
|---|---|
| `domain` | nothing |
| `binding` | `domain`, `sync_core`, `sync_server` |
| `storage` | `domain`, `binding`, `sync_server`, `sync_postgres` |
| `actions` | `domain`, `binding`, `sync_server` |
| `mcp` | `domain`, `actions` |
| `server` | every crate above, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |
| `tools/copy` | `binding`, `storage`, `sync_core`, `sync_postgres` |

`check-dependencies.sh` reads `cargo metadata` and fails, naming each offending edge, in two cases:
- a normal or build dependency between the service's crates and the sync-server library's is not in the table;
- `domain` has any normal or build dependency (`DOMAIN_ALLOWED_CRATES` is empty).

Dev-dependencies build tests only and are not counted. Every crate inherits `[workspace.lints]`, which
forbids `unsafe` code.
