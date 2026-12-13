# Windmill roadmap service — architecture

Roadmap's backend, rewritten in Rust from the C++ `backend/products/roadmap`. Specification:
[roadmap-service.md](../../docs/foundation/roadmap-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and one crate, `domain`. It holds no I/O, no async and no dependency outside its tests.

- **Records** (`records.rs`, `ids.rs`, `time.rs`): `Tree` (with its place and folder), `Meta`, `Step`, `Edge`,
  `Kind`, `Mark` and `Pointer`, each with private fields and getters. `Life` is the one trait of a record with a
  life, implemented by every such record here and in `folders.rs` and `coach.rs`; `Touched` is a record before and
  after a commit, read as its `LifeChange`. The ids `TreeId`, `FolderId`, `StepId`, `KindId` and Coach's minted ids
  are built only from values matching their registry patterns, and a refused one names the bounds that refused it;
  `AccountId::HOUSE` is the house account. `time.rs` holds the hybrid-clock `Stamp`, the wall-clock `EpochMillis`
  and a stamp dated by one, `DatedStamp`.
- **Intent** (`intent.rs`): what an intent says, as the rules read it: its `Origin` and what it writes
  (`TreeWrite`, `RoadmapWrite` with the `WrittenLife` a step or kind write carries, `MetaRegister`,
  `OverlayRecord`, `MessageRegister`).
- **Changes** (`changes.rs`): what the rules append, one `Change` per thing said, and `Changes`, which says each
  once so outcomes merge in order.
- **Folders** (`folders.rs`): `Folder`; `FolderName`, the name as written with its key (trimmed of JavaScript's
  blanks, ASCII case folded); and `Folders`, the alive folders with each twin read as the first born.
- **Coach** (`coach.rs`): `CoachThread`, `CoachMessage`, `CoachProposal` and `CoachWriteFate`, and `Coach`, which
  groups them once by what names them: a conversation's messages and proposals, a message's write fates, and the
  conversations and proposals about a roadmap.
- **Roadmap** (`roadmap.rs`): one tree's records, knowing its tree, with steps and kinds in authored order
  (`ord`, birth, id). `with_changes` answers the roadmap with the changes said of it applied, so a rule that runs
  later in a commit reads what earlier ones appended.
- **Account** (`account.rs`): the account model of §5.2, built from its owner, the tree records and the roadmaps
  read, holding the owner's `Folders` beside them.
  `Account::new` runs the stages in order, each an immutable type built from the ones before:
  - `Standings`: standing, root and depth (D-3), passed down from the trees that hold their own;
  - `Opened`: each standing, read roadmap's openings, stale branches, counts and latest mark, completed as a
    least fixed point over openers;
  - `Loops`: loops among roadmaps.

  Ways back up are read on demand, and so are a tree's openers up the chain (`opened_by`): every roadmap whose
  counts its completion moves, since an opening, a subtree's or a pointer's, counts toward its holder.
- **Reads** (`reads/`): `graph` (D-5: what a step follows through absent steps, its state and what it unlocks;
  `Debt` is what it owes), `progress`, `guides`, `legend` (with the hue a roadmap wears most), `search` and
  `diagnostics` (a roadmap's and its pointers'). Their results, caps and orders are those of
  `backend/products/roadmap/domain/read`; each cap is a constant of the type whose rule it bounds.
- **Branches** (`branches.rs`): the owner's tree records read as branches: where a subtree hangs, its root, the
  alive subtrees under a roadmap and under a step, and how deep a subtree sits; `MAX_DEPTH` is defined here once.
- **Rules** (`rules/`): each rule answers the `Changes` it appends or a `Refusal`. Every rule takes the records it
  judges in one order: `stored`, then `after`, then what the intent `written`, each where it reads it.
  - `writes.rs`: the rules of one record's write, functions grouped by the record they judge and named for what
    they do: `refuse_deletion`, `refuse_folder`, `refuse_visibility`, `own_guide`, `revive`, `subtree_depth`,
    `refuse_reader_write` and `refuse_final_turn`. What a rule consults besides the record comes first: the
    owner's `Branches`, the intent's `Origin`.
  - The cascades across records are types built with `::new` over the records as the intent leaves them, so the
    type holds `after` and the method that compares takes `stored`: `Reach` and `RoadmapDeath` over `Branches` and
    roadmaps, `CoachEnding` over `Coach`. `RoadmapDeath` also answers what a death ends and the steps that go
    with it (`ended`, `openers`), for a declare or an Undo to read before anything dies. `Reach` runs over the
    roadmaps with the commit's earlier changes applied, so a step `revive` brings back brings its subtree's reach
    back too.
  - `step_writes.rs`: `StepWrites`, the door's rules on a write to a step, over the stored account:
    `present_step`, `refuse_unconfirmed_branches`, `refuse_pointer` and `refuse_mark`.
- **Deeds** (`deeds.rs`): the typed `Deed`s one commit tells, declared in feed order and derived from the
  records it touched, and the `ActivityRow` a later intent of the same gesture folds into.
- **Gallery** (`gallery.rs`): activity and forks are projected in the admitting transaction, and listings are
  marked stale there and refreshed by a worker. Once it refreshes a tree, the worker marks stale the root of every
  roadmap that opens it (`Account::opened_by`).
  - `ForkChange` is what a commit says of a fork: it came with a meta born with `forkedFrom`, or went with its
    tree record's death.
  - `Exhibit::new(&Account, root, forks, OwnScopeEditedAt)` is the worker's call. The `Exhibit` is either the
    `Listing`, which is the row with every column the store keeps (its `updated_at` included), or the reason the
    root is `Unlisted`, among them `Absent` when the account holds no roadmap for it. `Listing::new` is the one way
    to build a row, for `Exhibit::new` and the store's decode alike, and it takes every column: the `Cover` the
    card shows (title, counts, dominant kind), the `Ranking` that orders it (forks, `updated_at`), source and
    reach.
  - `Listing::rank` is the gallery's order, the `Ranking`'s (forks, then `updated_at` newest first) and then the
    id; the store's index follows it.
  - `Source` names a fork's source only while that source is an alive public root with a title.
  - `Gallery` is one page of listings with the store's count and sources. It adds what depends on the `Asker`.
- **Reachability** (`reachability.rs`): the bit sets, strongly connected components and reachability the
  graph and the account's loops read through.
- **Errors** (`errors.rs`): every refusal of the crate (`IdError`, `RoadmapError`, `AccountError`,
  `FolderError`, `CoachError`, `ActivityError`), and `Refusal`, one variant per decision a rule answers, each
  with its product code, worded from the values that decided it.

`crates/domain/tests/vectors` claims every case of the shared vectors the
[corpus README](../../packages/api-contract/roadmap/domain/README.md) marks as the server's, by
comparing each whole result, and names every other file of the corpus a device's.

## What is to come

In the order of the design: edit plans (§5.4) in `domain`; then the crates `binding`, `storage`,
`actions`, `mcp` and `server`, the `roadmap` schema's migrations, the copy from the C++ database
(`tools/copy`) and the functional tests (`tests/api`).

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
