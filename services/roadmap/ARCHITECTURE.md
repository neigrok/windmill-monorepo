# Windmill roadmap service — architecture

Roadmap's backend, rewritten in Rust from the C++ `backend/products/roadmap`. Specification:
[roadmap-service.md](../../docs/foundation/roadmap-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and its crates: `domain`, `binding`, `storage`, `actions`, `mcp`, and `server`, the composition
root, which serves the sync doors and MCP. `domain` holds no I/O and runs no future: its repository ports return the standard
library's futures, which `storage` implements. Outside its tests it depends only on `sha2`, a pure hash with no
I/O, the one crate `check-dependencies.sh` allows it.

- **Records** (`records.rs`, `ids.rs`, `time.rs`): `Tree` (with its born, place and folder), `Meta`, `Step`, `Edge`,
  `Kind`, `Mark` and `Pointer`, each with private fields and getters. `Life` is the one trait of a record with a
  life, implemented by every such record here and in `folders.rs` and `coach.rs`; `Touched` is a record before and
  after a commit, read as its `LifeChange`. The ids `TreeId`, `FolderId`, `StepId`, `KindId` and Coach's minted ids
  are built only from values matching their registry patterns, and a refused one names the bounds that refused it;
  `AccountId::HOUSE` is the house account. `StepId::derived` is the id a step takes from its label (D-26), and
  `FracKey::after` the order key after the last valid one, the key a created step or kind takes. `IdSeed` is the
  one place a plan's minted ids derive (§5.4): from the caller and the call's `RequestId`, or from injected
  `Entropy`; it answers the tree a create plants, a fork's copy of each source tree and a folder per row, each
  the first 16 hex digits of a SHA-256, but for the tree of a drawn seed, which is the draw's last eight bytes. `time.rs` holds
  the hybrid-clock `Stamp`; `RecordStamp`, a record's stamp, `Minted` or `Unstamped` (a record a plan builds, or
  one read without a stamp, which sorts first as an unset clock does and which the action stamps when it writes
  it); the wall-clock `EpochMillis`; and a stamp dated by one, `DatedStamp`.
- **Values** (`values.rs`): what a caller sends, capped at `::new` in code points, each bound an associated
  constant: `StepLabel`, `StepIcon`, `StepDescription` (with the blank line an appended one follows),
  `KindLabel`, `KindDescription`, `TreeTitle`, `GuideText` (blank reads as cleared), and `Links`, which also
  says which urls a person is shown and how added links join the held ones.
- **Addresses** (`addresses.rs`): `AppOrigin`, the app's origin and the addresses on it that
  `packages/api-contract/roadmap-addresses.json` holds: a tree and a step, the owner's in the app and anyone else's
  on its share page, encoded as the web's router decodes them; `tests/vectors/addresses.rs` claims the file. MCP's
  answers and the pages link by it alike, one value the service builds once from `WINDMILL_APP_URL`.
- **Intent** (`intent.rs`): what an intent says, as the rules read it: its `Origin` and what it writes. A `Write<R>` is a record and the registers written on it, an equal value included; `merge`
  folds a later write's registers onto it, `onto` lands it on the held record, `touched` reads it as the rules'
  `Touched` and `life` as its `WrittenLife`. `Record` is the trait each written record implements once (`Tree`,
  `Folder`, `Meta`, `Step`, `Edge`, `Kind`, `Mark`, `Pointer`), naming its key and its registers. `RecordWrites`
  keys one record type's writes by id (an edge by its `EdgeKey`); `AccountWrites` is the owner's scope (tree
  records and folders), `RoadmapWrites` (meta, steps, edges, kinds) and `OverlayWrites` are a tree's scopes, and
  `Writes` every scope of one gesture that writes something, so equal writes are equal values, each merging with
  a later one. `Writes::touches_openings` says whether a gesture writes a register the account's stages read (a
  tree's life or parent, a step's life or branch, a mark, a pointer), and `described_trees` names the trees whose
  meta it writes.
  `OverlayRecord` and `MessageRegister` say the rest. `Revived` names the steps and kinds an intent revives, all that
  `revive` reads of it: a create is another op of the engine's, so the rule never sees one.
- **Changes** (`changes.rs`): what the rules append, one `Change` per thing said, and `Changes`, which says each
  once so outcomes merge in order.
- **Folders** (`folders.rs`): `Folder`; `FolderName`, the name as written with its key (trimmed of JavaScript's
  blanks, ASCII case folded); `SentFolderName`, a sent name trimmed and bounded, the only name a plan takes, which
  refuses itself when it collides with another folder; and `Folders`, every folder held with each alive twin read
  as the first born, its `group` (the eldest and its twins), its count against `MAX_FOLDERS`, and `with_writes`,
  the folders after a gesture, twinned again only when the gesture writes a folder.
- **Coach** (`coach.rs`): `CoachThread`, `CoachMessage`, `CoachProposal` and `CoachWriteFate`, and `Coach`, which
  groups them once by what names them: a conversation's messages and proposals, a message's write fates, and the
  conversations and proposals about a roadmap.
- **Roadmap** (`roadmap.rs`): one tree's records, knowing its tree, with steps and kinds in authored order
  (`ord`, birth, id), and its capacities. `with_changes` answers the roadmap with the changes said of it applied,
  so a rule that runs later in a commit reads what earlier ones appended; `with_writes` answers it with the
  writes said of it landed, touching only the records written.
- **Account** (`account.rs`): the account model of §5.2, built from its owner, the tree records and the roadmaps
  read, holding the tree records as its `Branches` and the owner's `Folders` beside them.
  `Account::new` runs the stages in order, each an immutable type built from the ones before:
  - `Standings`: standing, root and depth (D-3), passed down from the trees that hold their own;
  - `Opened`: each standing, read roadmap's openings, stale branches, counts and latest mark, completed as a
    least fixed point over openers;
  - `Loops`: loops among roadmaps.

  Ways back up are read on demand, and so are a tree's openers up the chain (`opened_by`): every roadmap whose
  counts its completion moves, since an opening, a subtree's or a pointer's, counts toward its holder.
  `roots_counting` is the listing worker's wider read: the root of every standing roadmap with an opening, in any
  state, of a tree or of one under it, and so on up the chain.
  `with_writes` answers the account after a gesture's `Writes`, a tree a write plants holding an empty roadmap.
  Its stages are built again only when the writes bring in a tree record, give a tree its first meta, or write a
  register `touches_openings` names; a filing or a rewritten meta moves none of them. A mark stays among them,
  since counts and the latest mark read it.
  A step owns the live tree seated at it, the first by id (`owned_subtree`, a lookup in `Branches`), whatever the
  step's branch names, as the C++ `Roadmaps::ownedBy` reads it.
- **Reads** (`reads/`): `graph` (D-5: what a step follows through absent steps, its state and what it unlocks;
  `Debt` is what it owes), `progress` (with `ShownProgress`, the marks a `Reader` is shown: the owner his own, anyone
  else the marks of steps opening no followed roadmap and a complete mark on each step whose roadmap is complete,
  as C++ `EngineReadModels` derives them, beside each loaded subtree's counts), `activity` (`ActivityAsk`, the
  feed's `since` and `limit`, and `ActivityEvent`, a row told by the roadmap as it stands now: a one-deed row in its
  own sentence, a row of several summed by verb, C++ `ActivityFeed`'s words), `guides`, `legend` (with the hue a roadmap wears most), `search` and
  `diagnostics` (a roadmap's `GraphFaults`, the cycles and broken edges a write can bring in, inside its
  `Diagnostics`, and its pointers'). Their results, caps and orders are those of
  `backend/products/roadmap/domain/read`; each cap is a constant of the type whose rule it bounds. `head`'s
  `TreeHead` is a tree as the reads keyed by its id find it, which decides whether a `Reader` reads on (a signed-in
  account or no one, `reads/reader.rs`), and `Around` what of the owner's account the read then loads;
  `neighbourhood`'s `Neighbourhood` is the one rule of the waves
  that load the roadmaps around a tree, each `Wave` the tree records, the present trees' roadmaps or the openers
  it asks next, none asked twice: by its `Reach`, the tree, what it opens in turn and every tree above, for a read
  of the tree and a `Shown` refresh, and for a `Counted` refresh besides every tree record and each root its
  counts may reach, with the trees under each by `parent` and those whose pointers open one; `reading`'s
  `TreeRead` is one roadmap as its caller reads it, what each step opens to him decided there; `summaries` lists
  an owner's top-level roadmaps from their dates; `share`'s `SharedRoadmap` is what a roadmap's share page tells
  anyone with its link (its title, present steps, forks and `Lineage`, the source named only as `Source` names it),
  none where that reader may not read it or it does not stand.
- **Branches** (`branches.rs`): the owner's tree records, held and read as branches: where a subtree hangs, its
  root, the alive subtrees under a roadmap and under a step (each seat mapped to its live trees), and how deep a
  subtree sits; `with_writes` lands a gesture's tree writes and indexes them again. The account holds one, and the
  plans read it there; `MAX_DEPTH` is defined here once.
  `refuse_subtree` is the one `not-a-root` refusal of a write only a root takes (a person's deletion, a folder,
  visibility, a fork), naming the step the subtree hangs from and its root.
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
- **Plans** (`plans/`): each MCP write is a plan, a pure function from the account as the caller reads it, the
  `Caller` (account and grants) and the parsed arguments to a `Planned`: the `Writes` by scope and the tool's
  receipt. A plan never stamps, mints no seq and checks no `expectedSeq`; the action does, against the store.
  A plan that writes the caller's own account (`create_tree`, `update_folders`) takes his `Caller` and the account
  his action read as his; the forker's side of `fork` takes the grants and builds its `Caller` from that account's
  owner.
  - `planned.rs`: `Planned`, `Grant` and `Caller` (the grants a plan asks for first, which roadmap it reads,
    which it writes and which tree record it owns), `HueChoice` (a sent colour or kind resolved against a legend,
    and the unnamed-hue refusal), `SentKind`, `BornLegend` (the legend a new roadmap is born with: the kinds sent,
    1 to 6, each id and hue once, or the genesis Build, Learn and Milestone), `Filing` (a root filed into a
    folder or out of one), `GraphProblems` and `Introduced`, the diagnostics a write brings in, with the tree
    loops named once it sets a pointer.
  - `marks.rs`: `PlannedMarks`, the caller's marks decided row by row and answered against the account after,
    and `unchanged`, the one rule of a call that writes nothing new beside its marks.
  - `pointers.rs`: `SentPointers`, the pointers a batch sends, refused when foreign, refused per row when the step
    owns a subtree, and written as they differ.
  - One file per tool: `update_nodes`, `change_edges`, `create_node`, `add_kind`, `update_kind`, `remove_kind`,
    `delete_node`, `import_subgraph`, `create_tree`, `create_subtree`, `update_tree`, `delete_tree`,
    `update_folders` and `fork`, each with its input types, refused at `::new` for what the batch alone decides,
    and its receipt. `delete_tree` answers a `RoadmapRemoval` (its branch counted and the steps elsewhere that
    `RoadmapDeath` takes with it), which a folder's deletion answers too; `update_folders` plans its rows in
    order, each on the account the rows before it leave, and holds the folder cap on what the last row leaves;
    `fork` copies a branch in one pass through `ForkedBranch`, writing a step's description and links only when
    set, and owns the call's whole plan: `ForkRead` is one send's read, the heads it read and the `ForkPlan` they
    make or its refusal; `ForkPlan` holds the receipt (`Forked`: the copies and the `SourceHeads` as read, each
    source tree's and, where the owner forks her own pointers, her overlay's of each), every write and the
    `ForkStage`s in C++ DoorForks' order; and `ForkRead::stages` decides a resume from the receipt its opening
    stored and the stages its parts finished, going on only where this read plans that very receipt and no part
    holds the copies' deaths, else killing every copy and ending `SourceMoved`.
- **Deeds** (`deeds.rs`): the typed `Deed`s one commit tells, declared in feed order and derived from the
  records it touched, and the `ActivityRow` a later intent of the same gesture folds into.
- **Gallery** (`gallery.rs`): activity and forks are projected in the admitting transaction, and listings are
  marked stale there and refreshed by a worker. Once it refreshes a tree whose counts moved, the worker marks stale
  every root those counts reach (`Account::roots_counting`).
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
  - `GalleryAsk` is a page asked, its limit 1 to 60 and its cursor, a `RankCursor`: the rank of the last listing a
    page served, `<forks>.<updatedAt>.<id>`, carried whole so the next page needs no lookup of its listing, and
    refused (`AskError::Cursor`) unless it is such a rank. `Gallery` is one page of the
    listings read past the cursor, one more than the page where more remain (`next_cursor`), with the store's count
    and the sources its forks name (`forked_from`, then `with_sources`). It adds what depends on the `Asker`.
  - `PageLimit` (`values.rs`) is a page's size: its read's default unasked, else 1 up to its read's most, refused
    outside it (`AskError`), as the gallery and the activity feed ask it.
- **Commit** (`commit.rs`): `Commit`, one admission as the read models read it, built whole: its actor, gesture
  and time, the tree records it touched, each `TouchedRoadmap` (meta, steps, kinds and edges, at the latest seq it
  left) and the trees of the overlays it wrote. It derives the activity rows, the `ForkChange`s and, given the gesture's
  stored rows and the forks it ends, the `Batch` it writes: a gesture's row folded, forks put or deleted, and
  every tree it touched marked stale.
- **Refresh** (`refresh.rs`): `ListingRefresh`, the listing worker's unit of work, versioned by the store and
  `Stale`, `Claimed` for a lease or `Fresh`. `claim` takes it for a worker; `refresh` writes the `Exhibit` and,
  for a change its openers count (`Staleness::Counted`), marks `Shown` every root `roots_counting` reads, so a
  passed-up refresh passes nothing further and a loop of openings ends; `unlist` deletes the listing of an
  erased account whose tree still stands; `forget` deletes the listing and the refresh of a tree the store holds
  no head of, the refresh at the version it was loaded at, so a fork's death that marks its erased source writes
  nothing lasting and a mark or a birth landing meanwhile is read again; the tree's other rows are its purge's.
- **Batch** (`batch.rs`): `Batch`, every blind write of the read models' tables keyed as each table is, so a later
  key stands: rows put and deleted, stale marks, purges, and an erasure with the forks it takes, whose sources it
  marks. `VersionedBatch` adds the refreshes a worker saves or deletes, each at the version it was loaded at.
- **Repositories** (`repositories.rs`): the read models' ports, one per table, each generic over the handle it
  reads through (the admitting transaction's storage or a snapshot), and `BatchWriter`: `write` takes a `Batch`
  and fails only by a fault, `save` takes a `VersionedBatch` and refuses it whole with an `OptimisticLockingError`
  when a refresh moved since it was loaded.
- **Reachability** (`reachability.rs`): the bit sets, strongly connected components and reachability the
  graph and the account's loops read through.
- **Errors** (`errors.rs`): every refusal of the crate (`IdError`, `RoadmapError`, `AccountError`,
  `FolderError`, `CoachError`, `ActivityError`, `TextError`, `LinksError`, and `PlanError`, what a plan refuses),
  and `Refusal`, one variant per decision a rule answers, each
  with its product code, worded from the values that decided it.

`crates/domain/tests/vectors` claims every case of the shared vectors the
[corpus README](../../packages/api-contract/roadmap/domain/README.md) marks as the server's, by
comparing each whole result, and names every other file of the corpus a device's. It also replays the step
cases of `sync/corpus/derive/slug.json` through `Roadmap::derived_step_id`, every case of
`roadmap-link-urls.json` through `Links::shown_url`, and holds `BornLegend::genesis` to the
`DEFAULT_KINDS` of `genesis.js`.

### `binding`

Roadmap on the library's rails (roadmap-service.md §6.2), depending on `domain`, `sync_core` and `sync_server`
alone.

- **Codec** (`codec.rs`): `RecordCodec`, the one place that knows both shapes. It decodes the engine's rows into
  domain records, naming the row and field of a value it cannot read (`CodecError`), and encodes the domain's
  `Changes` into `ServerDelta`s. `RoadmapType` lists the registry's types, each with the fields the codec names,
  checked when it binds by the library's `TypeTable`.
- **Rules** (`rules.rs`): `RoadmapRules`. `declare` names the scopes of reach, of a step's branch and of the
  openers of a dying roadmap; `check` reads the scopes it declared, decodes the stored and joined rows into a
  domain `Held` (`held.rs`) and hands them to the domain's `Consequences`, whose refusals answer by their wire
  code (`WireRefusals`).
- **Discovery** (`discovery.rs`): the owner's trees, branches and openers, read through the `OwnerReads` port.
  `StoredOwnerReads` reads them from the write transaction until the `roadmap` schema keeps them.
- **Commands** (`commands/`): one file per command, `create_roadmap.rs`, `create_subtree.rs`, `recolour_kind.rs`,
  `undo_create_roadmap.rs`, `undo_create_subtree.rs` and `redo_create_subtree.rs`, and `dispatch.rs`, which
  binds each registry name to its command exhaustively.
- **Sources** (`stored_sources.rs`): `StoredSources::find`, the roadmaps a gallery page's forks were copied from,
  each a tree record and meta read from one snapshot by its tree's head, the dead ones left out.
- **Binding** (`binding.rs`): `RoadmapBinding::new()` loads the registry; `into_binding` composes the library's
  `Binding` over the projection it is given, keeping the latest revision of each record, and answers
  `BindError::Binding` for a projection whose codec resolved another registry, naming the part and both
  fingerprints. Each part answers the registry its codec resolved (`ResolvedPart`), the declarations it reads by;
  `RoadmapCommands` and `RoadmapInverses` build their command tables from their codec's registry, so the two cannot
  disagree, and `RoadmapElsewhere` holds no declaration and answers none. `RoadmapProjection::new`
  takes the codec and the read models' tables, built at the composition root. It decodes each commit into the
  domain's `Commit` (`project`, pure), then reads the gesture's activity rows and the ended forks, and writes the
  commit's `Batch` in the admitting transaction; a purge writes its own, and an erasure reads the account's forks
  and writes its own.
- **Built calls** (`calls/`): the server's calls of several admits (engine.md §6.3), each built under its own
  lock. `built.rs` holds the `BuiltCall` a tool implements, with its `Receipt`, its `Stage` and its own
  `Refusal`, and `BuiltAdmits`, the library's `CallAdmits` over one, given the codec: the opening admit judges
  under its lock and plants, then each stage writes what its scope lacks (`absent`), planned against the receipt
  the opening stored, an intent of at most `PUSH_MAX_BYTES` at a time, until it lacks nothing. Every part stores
  the receipt and the stage it wrote, so whichever part ends the call answers the receipt, and a resend replays
  them and goes on with the first stage no part finished of the list the call makes from the receipt and the
  finished stages. `answer` reads the call's stored answer into its receipt, the call's own refusal
  (`CallRefusal::Own`), the library's about the request, or `CallAnswer::Undecoded`, named by the code it holds.
  `fork.rs` only encodes the domain's `ForkRead`: its opening declines, transient and unstored, where the read
  refused or any tree of the branch moved or turned unreadable since the read, and refuses a copy id the caller
  holds in any state (`id-taken`, naming it); its stages write the plan's deltas, the copies' deaths, and the
  stored `stale` refusal (`{"source": tree}`) a moved source ends a resume with, decoded as `SourceMoved`; a stage
  whose copy the caller deleted is refused `scope-dead` before it builds, decoded as `CopyGone`.
  `planned.rs` holds the calls whose admits one plan fixed before the call, as MCP's edits are: `PlannedCall`
  and its `CallPlan`, the plan's `Writes` mapped whole to `PlannedAdmit`s in landing order (the account, each
  tree, each overlay naming the trees its pointers open), so no write can miss its admit. Every admit pins its own
  scope at the head its plan read (`ReadHeads`, where a scope the read never asked is no head at all); the first
  also pins every other scope the plan read and no kept admit pins as it writes (`PlannedAdmit::pinning`): the trees
  it names, and the caller's own scopes it names to the engine as `Initial::Scope::own`. A plan reads the trees it
  writes and those whose rows its receipt counts (`Planned::counted`, a delete's steps and openers), with the
  caller's overlays of the counted ones, so an answer counts what its call landed on. It declines
  (`TransientCause::Declined`), unstored, where one moved or turned unreadable. It keeps the rest with the
  reply and the heads, and each kept admit refuses `stale`, stored, where a tree it opens no longer stands
  (`{"tree": id}`) or its own scope moved.
  `PlannedAdmits::answer` tells the action a decline from the engine's own failure, and which admits' scopes
  (`AdmitScope`) landed before a refusal and which did not (`LandedAdmits`): counted by the send, the first admit's
  own scope stored in its detail so a resend counts it, or unknown where a request's stored answer is replayed.
  `edit.rs` makes one tree's edit such a call (`EditCall`), the tree and the trees it would open pinned as
  `EditedTree` names them, and the caller's account and overlay read beside them.
- **Stored account** (`stored_account.rs`): `StoredAccount`, the owner's whole account as one read of the store
  holds it, with each tree's `OwnScopeEditedAt` for the copy's exhibits, each tree record's dates for
  `list_trees`, and the `ru` of each mark as its `recorded_at`. It reads his trees and every alive tree's rows and
  marks in one read (`find_owned_rows`), a statement for his scopes and one for each slice of them, however many
  trees he holds, and his folders only where its caller's `AccountRead` takes them: `list_trees` and the owner's
  guided `get_tree` do, the fork and the copy never decode one.
- **Stored neighbourhood** (`stored_neighbourhood.rs`): `StoredNeighbourhood`, the owner's trees around one tree,
  read wave by wave as the domain's `Neighbourhood` asks, each wave in a fixed number of statements: tree records
  by id or every one he keeps, the present trees' roadmaps together (`StoredRoadmap::find_many`), and the trees
  whose pointers open some by `opens` in all his overlays (`find_owned_by_ref`); with the tree's
  `OwnScopeEditedAt`. `ReadTree`, the apps' `ReadProgress` and `ReadActivity`, and the listing worker read through
  it.
- **What MCP reads** (`stored_*.rs`): `StoredRoadmap`, one roadmap decoded from its `RoadmapRows`, with the newest
  `ru` of its scope and of its owner's marks on it, the rows taken from `find_owned_rows`, or with other trees' by
  their scopes (`find_many`, `find_rows_in_scopes`) in a statement for those scopes and one for each 128 trees;
  `StoredTree`, a tree read by its keys, its living head and its meta in two statements whatever the store holds;
  `StoredMarks`, a caller's own marks on a roadmap.

`tests/rails` claims the rails corpus `admit.json` through `sync_conformance` on the memory store, and on
PostgreSQL beside `ROADMAP_TEST_DATABASE_URL`; `neighbourhood.rs` refreshes every tree of one store, `Shown` and
`Counted`, from its neighbourhood and from the whole account, and finds the two `edited_at` and batches the same,
for eighteen planted trees (a seat without its branch, two trees at one seat and a branch naming a tree seated
elsewhere among them) and for proptest's accounts under `TestRunner::deterministic()`.

### `storage`

The read models' tables in the `roadmap` schema (`migrations/`, `0001_roadmap.sql` and `0002_listings_public.sql`,
migrated by `schema::MIGRATOR` after the engine's own), one repository per table, each on its own table alone:
`PgActivity` (a tree's latest rows after a seq, read newest first and answered oldest first), `PgForks`,
`PgListings` (the gallery's page in `Listing::rank` order, sought past a `RankCursor` by a row comparison that
bounds `listings_gallery`'s scan at the cursor, so a page reads what it holds whatever its depth, and the count of
public listings read from the partial index `listings_public` alone) and `PgRefreshes`, whose every write draws a version
from one sequence, a stale row keeping the version it turned stale at (`stale_since`) for the claim's order.
`PgBatchWriter` writes a `Batch` or saves a `VersionedBatch` through them, every refresh row of one transaction,
saved, deleted, marked or purged, in tree order, so two transactions never wait on each other's refresh rows in a
circle. The library's `PgHandle` is what they run on: the engine's `PgProductStorage`, a `PgRead` snapshot or a
connection. A repository given no keys runs no statement. `tests/postgres` pins the gallery's order, its plans on 8,000 listings (the first page and a
seek at the 4,000th public listing, custom and generic, before and after `analyze`, and the count once the
visibility map covers the table), and the projection moving and rolling back with
its admission, a refused one included: a gesture's row folding to the later seq, and a fork's birth and death
through the server's door and a replica. It pins the tree order too: a save, a write and a purge, each held between
its two refresh rows by a third session's row lock while a writer of the same rows comes second, finish first, and
the second waits for them, with no deadlock.

### `actions`

MCP's two read actions, each from one snapshot behind the `Reads` port (`reads.rs`): `ReadTree` reads a tree's
head and meta, refuses a tree closed to its caller at the cost of one that is not, then loads the roadmaps around
it (`StoredNeighbourhood`), or the owner's whole account where he asks for his guides, and the caller's own marks;
`ListTrees` reads the caller's whole account. `tests/postgres` pins a closed tree's refusal, a read around each
tree answering as the whole account does, a read's statements the same over 1 roadmap and 100 with a refusal's the
same whether the tree is closed or absent, the owner's guided read and the list the same over 1 and 100 too, and
the list's order, dates and folders.

The apps' three reads, each from one snapshot for a `Reader`, signed in or not, refusing a tree closed to it as one
that is absent: `ReadProgress` (`read_progress.rs`) loads the roadmaps around the tree (`StoredNeighbourhood`,
`Reach::Tree`) and the owner's marks and
answers the domain's `ShownProgress`; `ReadActivity` (`read_activity.rs`) reads the tree's latest rows past `since`
from `roadmap.activity` and tells each by the roadmap as it stands; `ReadGallery` (`read_gallery.rs`) reads the
count, one page past the cursor's rank, the signed-in asker's forks and the page's sources (1 statement for the
heads, then 2 for each living source: the engine's read port reads rows of one scope at a time). The copy's
verification calls `ReadActivity` and `ReadGallery` inside its own read (`run_in`). `ReadSharedRoadmap`
(`read_shared_roadmap.rs`) is the share page's read, as anyone with the link reads: the tree's head, refusing a
closed one as an absent one after the head alone, then the roadmaps around it, its fork count from `roadmap.forks`
and its source's head and meta, and the domain's `SharedRoadmap`. `tests/postgres/app_reads.rs`
pins progress as owner and as reader with a subtree, a closed tree's refusal in as many statements as an absent
one's, a signed-in stranger shown what anyone is, the feed paged by `since` and `limit` and told by the roadmap now,
and the gallery walked page by page by its cursor, signed in and anonymous, a cursor whose listing moved up or
turned private walking on past its rank.

The fork's two actions: `DescribeFork` (`describe_fork.rs`), the source's title and present steps for the
sign-up mail, from one snapshot; and `ForkTree` (`fork_tree.rs`), which checks the write grant, takes a place under
the `CallCeiling` it shares with every other fork (`max(1, workers / 4)` at once; past it, `ForkFailure::Crowded`
before any read or turn) and hands it to each call, reads the source's
account and the heads of its branch and of its owner's overlays, reads the fork in the domain (`ForkRead`) and makes
the `ForkCall` through the `ServerCalls` port (`calls.rs`, beside `CallCeiling` and its `CallPlace`, an `Arc` the
call's work holds to its end and gives back as the last holder drops it) even where that read refuses, so a request whose opening
stood ends `source-moved`; a fresh request's opening then declines and the read's refusal is answered, nothing
stored. It reads, plans and calls whole again while the source moves under the call, at most `ATTEMPTS` times. A
stored answer that is no fork outcome comes back as `ForkFailure::Stored`, named by its request and code alone.
`ForkTree::run` takes a `&RequestId`, never an `Option`: a fork of several admits resumes only through its stored
parts, and the copies' ids come from the request alone. The port takes an `Option<&RequestId>`, since a planting is
sent without one as agents send it today.

MCP's edits behind the `Edits` port (`edits.rs`, which `StoreEdits` serves over the store and the engine): `EditTree`
(`edit_tree.rs`) runs any `TreeEdit`, one file each (`update_nodes.rs`, `change_edges.rs`, `create_node.rs`,
`delete_node.rs`, `import_subgraph.rs`, `update_tree.rs`, `delete_tree.rs`, `add_kind.rs`, `update_kind.rs`,
`remove_kind.rs`). Each edit names what it reads around its tree (`EditRead`): the neighbourhood, that and the owner's
folders (`update_tree`), or every tree record and the roots its openers hang from (`delete_tree`). From one snapshot it
reads the tree's head, the roadmaps around the tree and around every tree the edit would open
(`StoredNeighbourhood::find_waves`, `Neighbourhood::with_opening`), a reader's own marks; plans in the domain; reads, in
the same snapshot, the heads of every scope the plan writes; and makes the `EditCall` through the `PlannedCalls` port
(`calls.rs`), planning again where its first admit declines, at most `ATTEMPTS` times (roadmap-service.md §7.3). An edit
refused under a request, by its plan or since its tree is gone, still calls: `EditCall::declined` opens on the caller's
own account, which stands whatever became of the tree, so a reply its request stored answers first and the refusal only
where none is stored. A refusal stored for a tree gone since answers as gone too (`answer_refused`). An edit takes no
`CallPlace`: a message is 1 MiB at most, so its caller's share of the turns bounds it. Its request is optional, and a
send without one that may have landed its tree alone says so. `tests/postgres/edit_tree.rs` pins each tool's landing, a
resend's one write, races on one tree, a dying target, a reader's own marks, a call cut between its admits and finished
by its resend, a kept pointer whose tree died since, a kept admit whose own scope moved, an edit replanned on its
caller's account moved since its read, a reader's mark landing once while the owner writes the tree, the replay of a
stored refusal, a resend once its tree is deleted and one of an edit whose tree died before its call, an answer lost
after its commit, and the three-plan bound.

`EditAccount` (`edit_account.rs`) runs an `AccountEdit` on the caller's own account (`update_folders.rs`): it draws the
call's id seed once, before it reads, reads the whole account with its folders, plans, reads the heads of the account
and of every scope the plan writes, and makes an `AccountCall` whose first admit names the account, planning again on a
decline as `EditTree` does. `CreateTree` (`create_tree.rs`) draws its seed the same way, reads what holds the new id, if
anything does, and the caller's folders, never his roadmaps, plans the `Founding` in the domain, and makes the
`RoadmapCall` through the `ServerCalls` port: one admit of the `roadmap.createRoadmap` command founds the roadmap whole,
its record in the account and its title and legend in its own scope, so a call cut before it lands leaves nothing, and a
plan refused under a request declines as a planting's does. `CreateSubtree` (`create_subtree.rs`) draws its seed the
same way, reads the holder as a tree edit does and plans it in the domain for its refusals and the answer's place, then
makes the `SubtreeCall` through the `ServerCalls` port under a `CallPlace` of its own ceiling: the
`roadmap.createSubtree` command plants the subtree whole, and the sent legend follows in a stage. A planting the command
refuses once the plan passed comes back as `SubtreeRefused`, worded from the step and the depth cap. A plan refused
under a request still calls, opening `SubtreeOpening::Declines`, so a planting its request stored answers first
(`SubtreeCreated::stored`) and the plan's refusal only where none is stored. A send that may have written part of its
call names the parts (`EditPart`) its tool words, each by what its admit writes: the scope, and for the edited tree the
registers of its meta (`AdmitPart`, read from the plan's deltas and stored with the first admit). A send that wrote
nothing, its plan finding nothing left or no thread or connection free for it, says so and asks for the same call again
(`Resend::Same`); under a request that a send before it landed, that answers the stored reply.
`tests/postgres/tree_writes.rs` pins each tool's landing and read-back, a delete of what is gone, a resend's one write,
a tool past its grant, the ids a call without a request spends, a removed kind refused to `update_kind`, two kinds added
to one legend at once, calls cut between their admits and finished or answered after, a founding cut at its commit
leaving an empty account empty, a landed rename's and a landed founding's resends cut with nothing left to write, two
plantings at once, a subtree renamed under a racing holder edit, a delete's counts raced by a phone, and the statements
a delete and a folder's delete cost at 1 and 60 roadmaps.

The listing worker's two actions, each retried whole on an `OptimisticLockingError`: `ClaimListingRefresh`
(`claim_listing_refresh.rs`) claims the longest stale refresh for a lease, and `RefreshListing`
(`refresh_listing.rs`) refreshes one from one snapshot of its tree's neighbourhood (`StoredNeighbourhood`,
`Reach::CountingRoots` where it is `Counted`), never the owner's whole roadmaps, and commits it once: under
`Store::write(owner)`, or under a maintenance write unlisted where the owner is erased and forgotten where the
tree is gone, so none is written once the owner's erasure has closed the account. `tests/postgres` pins a pass-up,
the claim's order, a fork counted while it lives, a root's death, two racing workers, a refresh refused and read
again after a write moved it, a headless tree's refresh forgotten alone and one born between its read and its
write refreshed, a refresh on either side of an erasure's close and racing one, an erased forker's forks, and a
refresh's statements and rows beside 1 roadmap, 100 more and 100 that open it. Its fork tests pin a branch copied
stage by stage in C++'s order under ids from its key, its receipt answered again even once the copy and its source
died, every refusal made before a copy is written (a held copy id alive or dead among them), a subtree's death, a
rename and a root turned private between the read and the lock, a call cut short answering busy until its lease
lapses, refusing a grantless resend and then finished from its stored parts around a step its new owner deleted, a
resume whose source moved since (a kind swapped, a hidden subtree revived, a finished copy's source killed, the
owner's pointer retargeted) killing every copy and answering `source-moved` again, a sleeper waking after a resend
stored those deaths answering the same, a copy deleted before the fork landed answering `copy-gone`, a request
holding no fork outcome failing for good, and a fork at the legal maximum.

### `mcp`

The MCP protocol over the `Reads` and `Edits` ports, with no HTTP in it (§7): `protocol.rs`'s `Endpoint` answers a
JSON-RPC message, or a batch of up to `MAX_BATCH` under `2025-03-26`, by its method, each request's `Answered` its result
and the tool call it made, after `TransportHeaders` reads the headers' bytes and holds a session to the version
it agreed; it holds
the `Sessions` (`sessions.rs`), each bound to the credential that opened it and to its `ProtocolVersion`
(`protocol_version.rs`), capped per credential and in all, each eviction through idle-ordered indexes;
`catalogue.rs` declares the tools and their schemas, `gate.rs` checks a tool's grant before its arguments,
`arguments.rs` reads them and words each refusal from what was sent, `shapes.rs` shapes the domain's answers (its
links by the domain's `AppOrigin`), and
`tools/` holds one file per tool. `resources.rs` serves `quickstart.md`, which the crate embeds. Its answers are
held to the MCP transcript by the functional tests, which replay it whole.

### `rest`

The REST routes' answers as the web and the iPhone parse them (roadmap-service.md §8.3), one file per route:
`ProgressOut`, `ActivityOut`, `GalleryOut` and `ForkOut`, each built `From` the domain's answer. The server ships
them and the copy's verification compares them with what C++ answered, so the two never drift apart.

### `server`

The binary `windmill-roadmap` (`main.rs` only starts it) and the library it starts (§4, §8, §12). Each module
reads one concern; the composition root hands each part only its piece of the config.

- **Config** (`config.rs`): the environment read once into typed pieces: the two listeners' addresses (a
  `ListenAddress`: a host, by its IP or a name the listener resolves as it binds, and a port), the
  internal doors' secret (a `Secret`, which `admits` a presented one in constant time), the
  `DatabaseConfig` with its two pools (8 engine connections, so 8 workers, and 4 for the doors' reads), the
  `AllowedOrigins`, the `PlatformConfig` (the C++ internal listener and its secret, a `Secret` that prints
  nowhere) and the `TelemetryConfig`. A refused variable, one that is not UTF-8 among them, is named with what
  it must hold, never with its value. What exchanges may hold is one of the pieces, `held()`: with the workers it is what
  the container's memory is chosen by. `HeldRooms` is the one place that splits it, a quarter for agents, half of that
  for one account's, and the rest for the doors; a part for the doors under the longest answer is refused.
  The variables are in [RUNBOOK.md](RUNBOOK.md), and what production sets them to in its "Memory".
- **Service** (`service.rs`): `Service::run` listens for `SIGTERM` and `SIGINT`, which stop the start as well
  as the serving, and logs once the failure it ends by; `main` prints it once to stderr and exits `1`.
  `Service::start` composes the `CredentialCache` over `PlatformCredentials`, opens the engine's threads, the
  engine's store on them and the doors' store, migrates the `sync` schema, creates the store with the
  library's `PgStore::create()` (an epoch the database draws, where it holds none), takes the store's
  `ServiceClaim` and binds both listeners, in that order, failing at the first step that fails. `serve` serves
  until it is told to stop, its claim is lost (`confirm()` every `CLAIM_CONFIRM`, 5 s) or a `Listener` ends or
  panics (`Listener::serve` catches the panic and names the listener); then it stops both listeners, the
  public one through `Connections`' stop, and gives the claim up. Both stores and the engine hold one load of
  `RoadmapBinding`'s registry. After the claim, `start` reads the store's epoch and clock floor, composes the
  engine on its threads (`RandomKeyHash` gates, `OsEntropy`, `TokioRuntime`, the `LiveHub` it publishes to)
  and mounts the library's doors at `SYNC_BASE`, `/roadmap/v1/sync/hello`, `push`, `pull` and `live`, over
  `EngineActions` with the `CredentialCache` and `PlatformSessionReplicas`, holding at most `HeldRooms::doors()`. The
  internal router it builds there over the same engine, cache and hub.
- **The host** (`clock.rs`): `WallClock`, the host's time as the library's `Clock`, and `OsEntropy`, its
  random source as the library's `Entropy`.
- **The public layer** (`public/`): `PublicLayer` wraps the whole public router, the sync doors among them. It answers a preflight (`cors.rs`: `Cors` and the `Exposure` it dresses every answer
  with: `Vary: Origin`, and for a listed origin `Access-Control-Allow-Origin` and `-Credentials`;
  `Exposure::Own` for `Cors::OWN_POLICY`, `/roadmap/mcp`, whose route dresses its own answers and preflights),
  then holds the client's address to `RateLimit` (`rate_limit.rs`: 25 a second in bursts of 50 per
  `ClientAddress`, a `429` dressed like any answer). No preflight is counted. The address is read by the
  library's `AddressSource` from `CF-Connecting-IP`, the one rule the doors read it by; a request with none is
  not counted and its line says `addressed=false`.
- **A route's body** (`public/body.rs`): `BodyReader` reads a body once its route knows the caller, into the caller's
  `Share` of the `Allowance` it is given, as it arrives: the room is taken before the memory is, never past the route's
  bound, and given back with the `HeldBody` that holds the bytes. A refused request's body it discards, holding none of
  it, on an exchange of the address, so a client still sending reads the refusal; it is waited for
  `BodyReader::DISCARD`, 5 s, and an address with every exchange taken is answered at once. Neither waits once the
  engine's threads close. `UnreadBody` (`errors.rs`) says why a body was not read whole. `McpRoute` (`routes/mcp.rs`)
  reads its bodies through one: `admit` refuses from the head alone, the origin, then the credential, then the
  transport's headers; the body keeps its share until its calls are answered, so an account has
  `HeldRooms::ACCOUNT_AGENTS` requests in hand at most; one past `BODY_BYTES` is a `TransportRefusal` answered `413`,
  and a refusal for want of room or at the stop one answered `503` with `Retry-After`. Its bodies are held in the
  agents' room and its calls' shares counted in another, both of which `Service::start` puts beside the doors'
  (`Allowance::beside`), so nothing an agent holds is taken from a phone. `fork_tree` reads its own, in the doors' room,
  through another, bounded by `ForkTreeIn::BODY_BYTES`, once the credential names an account, and a body unread is an
  `ApiError` like its other refusals.
- **Credentials** (`credentials/`): §8.2's resolution. `credential.rs` holds what a token resolves to, a
  `Credential` (a library `Session`, or an `McpCredential`: an MCP key or OAuth token with its `Grant`s and an
  expiry where it has one), the `Audience` that asks (`App` for the doors and REST, `Mcp` for `/roadmap/mcp`)
  and the `CredentialSource` port. `PlatformCredentials` (`platform.rs`) speaks the resolve door's wire of
  roadmap-service.md §8.5 within `DEADLINE`: an unreachable, late, broken-off or `502`-`504` platform is
  transient, any other answer it cannot read a fault, an MCP kind answered to `App` among them, each worded
  from what the door said. `CredentialCache` (`cache.rs`) stands in front of it and is itself a
  `CredentialSource`, and the library's `Credentials` for `App`, which takes sessions alone: each answer kept
  `KEEP` (30 s) by the audience and the token's SHA-256, never past its expiry, by an injected `Clock`; a
  fault is never kept; credentials and unknown tokens are bounded apart (`MAX_CREDENTIALS`, `MAX_UNKNOWNS`),
  the oldest going first, so a flood of unknown tokens pushes out no credential; `revoke` drops every answer
  naming a `CredentialId` and keeps none asked across it. `Service::start` composes it; the doors take it with
  the binding, `/roadmap/mcp` with `mcp`, and the revoke door through `Revocation` (`revocation.rs`), whose one
  `revoke` drops the cache's answers, then sweeps the `LiveHub`, the order sync-server.md §8.4 requires.
  `PlatformSessionReplicas` (`session_replicas.rs`) reports the replica a session pushed as to
  `PUT /internal/sessions/{sid}/replicas/roadmap` within its `DEADLINE`; a failure is a fault the push reports.
- **The apps' routes** (`public/routes/`): the REST routes the web and the iPhone call (roadmap-service.md §8.3),
  one file per route: `fork_tree.rs` (`POST /v1/trees/{id}/fork`, `ForkTreeIn`: its request id from the body's
  `requestId` or the `Idempotency-Key`, refused when the two differ or neither is sent, answering `201`
  `{"data": {"id"}}`, sent as JSON), `tree_progress.rs` (`GET /v1/trees/{id}/progress`), `tree_activity.rs`
  (`GET /v1/trees/{id}/activity?since&limit`) and `gallery.rs` (`GET /v1/gallery?limit&cursor`). `AppAdmission`
  (`credentials/admission.rs`) admits the web's cookie or the iPhone's bearer through the `CredentialCache`: a lone
  credential naming no one reads as anonymous, as C++ reads a lapsed session; two that disagree are refused, and
  malformed ones refused as malformed. A route maps each failure to `ApiError` once (`errors.rs`) and `AppRoute`
  logs its answer once by its `Outcome`, as `roadmap.rest.<route>`, every refusal answering `{error, code}` as C++
  did. The answers' shapes, `ProgressOut`, `ActivityOut`, `GalleryOut` and `ForkOut`, live in the `rest` crate, so
  the copy's verification compares the very wire the routes ship. The public layer's CORS and rate limit hold for
  them as for every public route.
- **The pages** (`public/pages/`): roadmap-service.md §8.4's pages, whole in one feature module. `routes/` holds one
  file per page: `share.rs` (`GET /t/{id}`), `gallery.rs` (`GET /gallery`) and `og_card.rs` (`GET /og/{id}.png`,
  a `302` to the site's card, reading nothing; a name that is no tree id and `.png` is `404 no-such-card`).
  `PageRoutes` is what they act through: the `WebRoot`, the `AppOrigin` and the reads `ReadSharedRoadmap` and
  `ReadGallery`. A route reads its page's content, one `PageContent` named by its page (`Share` or `Gallery`,
  each holding what goes between the shell's markers, nothing, or the failure of its read), and hands it to
  `Page::html`, which makes the page of it with `WebRoot::page` and answers it as the page it names. A page reads
  no credential: it is what anyone with its link reads, the same for every asker. A page made whole says
  `Cache-Control: no-cache`, since its shell names the hashed assets the next web deploy deletes; a page without
  its content says `no-store`, and so does a failure, its status and sentence in plain text; the card's `302`
  alone says `public, max-age=300`. `Page` logs each answer once by its `Outcome`, as `roadmap.page.<page>`. A
  tree closed to anyone with the link, an absent one and an id that is no tree id are all answered the shell as
  it is, `200`, alike.
  - `shell.rs`: the deployed web and what a page makes of it. `ShellFile`, each shell's file and markers;
    `Shell`, a shell cut once at its markers, refused (`UnmarkedShell`) unless the start one is there and the end one
    follows it, then spliced between them; `WebRoot`, the deployed web mounted read-only at `WINDMILL_WEB_ROOT`,
    read per request, since the web deploys on its own. `WebRoot::new` reads every shell at start and refuses one
    unread or without its markers (`StartError::WebRootUnread`, `StartError::WebRootUnmarked`). `WebRoot::page`
    is the pages' one fallback, `PageText::Fallback`, and takes the shell from the content (`PageContent::file`):
    content whose read failed goes out with the shell's `ShellFile::stand_in`, the gallery's notice that the wall
    didn't load, or as read for the index, whose own meta holds, and its `PageFault::ReadFailed` records which; a
    shell that lost a marker after start goes out as read, its `PageFault` naming the failed read too. A shell that
    cannot be read makes no page (`UnmadePage`, naming a failed read too). `Page::html` answers a fallback
    `no-store` with one `fault` line at error level, `503` and `Retry-After: 60` where the gallery's read failed
    and `200` otherwise, so the front door opens whenever the file can be read; only an unmade page answers `500`.
    The page, its shell and its read's failure all come of the one `PageContent`, so none the service makes names another page's.
    `WebRoot::card_url` is the site's card (`/og-image.png`) on the app's origin, which every share page and
    gallery card shows. `HtmlContext` escapes a value for where it lands: `& < >` in text, and the quotes besides
    in a quoted attribute.
  - `share_meta.rs`: `ShareMeta`, the title, description, address and card a shared roadmap's unfurl reads, as
    C++ `SharePageApi` wrote them; `wall_cards.rs`: `WallCards`, the gallery's first page as `GalleryApi`'s
    cards, each over the site's card. Both are `format!` templates over values escaped where they land.
- **The internal listener** (`internal/`): the doors the C++ backend calls (roadmap-service.md §8.5), one file per
  route under `routes/`, and `GET /health`, `{"status":"ready"}` while the database answers within
  `Health::WAIT`, else `503 {"status":"unavailable"}`, each with a `roadmap.internal.health` line.
  - `routes/mod.rs`: `router` mounts `/health` open and every other door behind `require_secret`, which answers
    `401` to a request whose bearer the internal `Secret` does not admit before any door reads it.
    `InternalDoors` is what those doors act through: an `Accounts`, the `SignupForks` and a `Revocation`.
    `InternalDoor` names each door and logs its answer once, as `roadmap.internal.<door>` with its outcome, status
    and duration; every failure, the guard's `401` included, answers `{code, error}` (`InternalErrorOut`), whose
    sentence never says what failed.
  - `signup_forks.rs`: `SignupForks`, the port of the sign-up fork doors (`describe`, `plant`, keyed
    `signup-<source>`), and `ActionForks`, which runs `DescribeFork` and `ForkTree`, its calls on the engine's threads
    through `EngineCalls` (`engine_calls.rs`), each on a turn of its caller's share of them: the sync doors'
    `Allowance`, whose turns the agents' room shares, so an account holds at most half of them across every door. The call's place, share and turn move
    into the work the threads run, which runs on after a hung-up caller, so all three are held until it ends. That
    work is the engine's admitting of the built call behind `ToolCalls`, which the engine implements; its unit test
    holds a gated one on the library's real threads, drops the caller mid-work, and sees the place kept until the
    work ends. The doors' tests answer it with a fake.
  - `accounts.rs`: `Accounts`, the port of what the doors ask of an account (`put`, `erase`, `footprint`, `fence`,
    `release_fence`), and
    `EngineAccounts`, which runs each on the engine's threads: the library's `put_account`, its `erase_account`,
    whose acts write roadmap's own rows through the binding's projection in their own commits and close the
    account's sockets as the first commits, one at a time per account through `ErasureTurns` (`erasures.rs`: 64
    stripes picked by a per-process `RandomState`, each turn waited for off the engine's threads), and
    the store's `find_footprint`, anything the engine holds of the account being roadmap data as the platform
    counts it, and the library's `fence_account` and `release_fence` at the link's `FenceOrder`, the footprint and
    the fence decided in one write under the account's key (`FenceFailure::Superseded` for an order at or below the
    one kept). An erasure first takes a place under the erasures' own `CallCeiling` (`max(1, workers / 4)`; past it,
    `EngineFailure::Crowded`, `503`), held by its work to its end. The doors' tests answer it with a fake.
  - `put_account.rs` (`PUT /internal/accounts/{id}`, `AccountIn` with the name's positive `order`, a name sent
    before the kept one dropped with a `WARN` naming both orders), `erase_account.rs` (`DELETE`),
    `account_footprint.rs` (`GET …/footprint`, `FootprintOut` from a `Footprint`), `fence_account.rs` (`POST
    …/fence`, `FenceIn` with the link's order, answering a `FootprintOut` or `409 fence-superseded`),
    `release_fence.rs` (`DELETE …/fence`, the same `FenceIn`, `204` once decided) and `revoke_credential.rs`
    (`POST /internal/credentials/{id}/revoke`), `signup_forks_describe.rs` (`POST /internal/signup-forks/describe`)
    and `signup_forks.rs` (`POST /internal/signup-forks`): each parses its id or body at the edge and maps its failure
    once through `InternalError`, whose `InternalCode` gives its status and how it is told. The revoke door answers
    once its `Revocation` has run.
- **Telemetry** (`telemetry.rs`): a JSON line on stdout for each event of the service's and the library's
  crates, errors to Sentry where a DSN is set, and a panic one `ERROR` line by its location alone, which is
  its one Sentry report. One filter over the whole subscriber decides whose lines are kept, and no layer has a
  filter of its own: a layer's filter remembers a question asked with no line after it, as sqlx asks after a slow
  statement, and drops the next `ERROR` for it.
- **Listing worker** (`listing_worker.rs`): `ListingWorker` runs its `ListingPass` one after another while the
  service serves, and rests while no listing is stale, for the rest it is given (`Service::LISTING_REST`). A pass
  that fails or panics is logged, and the worker rests and goes on. A stop lets the pass under way finish, then ends
  the worker before another rest or pass, and ends a rest at once. `PgListingPass` is the pass `Service::start`
  gives it: the longest stale listing claimed at its `Clock`'s now, then refreshed. Unit tests run the worker on a
  scripted pass under tokio's paused clock.
- **Errors** (`errors.rs`): `ConfigError`, `StartError`, `UnreadShell` (a page's shell the web root could not
  give), `UnmarkedShell` (a shell without its markers in order, by the file and its `MissingMarker`),
  `ContentFault` (the read that fills a page, failed, named by its page), `PageFault` (why a page went out without
  its content) and `UnmadePage` (why none went out), `RunError`, `ServiceError`, `PlatformError` (mapped to
  the port's `CredentialsFault` once), `Refusal`, what the layer answers itself, `PutAccountFailure` and
  `EngineFailure`, why an `Accounts` operation failed, `InternalError`, what an internal door answers in place
  of its success, by its `InternalCode`: the code its body names, its status and its `Outcome` (refused, failed,
  transient or fault), and `ApiError`, a REST route's or a page's, which `ApiError::log` logs by its outcome. What a
  body said is told to its sender alone: serde's words may quote it, so a line has a `BodyFault`, the kind of the fault
  and where the body stopped, and names an id that is none without repeating it.
  `ForkCode` is a fork's failure as both its doors answer it, one classification of `ForkFailure` the REST fork
  and the sign-up plant read alike.

Unit tests pin each decision in its module, the internal doors' secret, status classes and failure bodies over a
fake `Accounts` and a fake `SignupForks` among them; the credentials vectors of
`packages/api-contract/sync/corpus/envelope/credentials.json` are claimed over HTTP on the mounted hello,
against a fake C++ resolve door (`tests/api/public/sync.rs`), beside a roadmap and its step pushed and pulled
back through the doors. The functional tests in
`tests/api`, laid out as the routes are, start the service as its binary does on a scratch database beside
`ROADMAP_TEST_DATABASE_URL`'s (`roadmap_pg_test_*`, dropped even when a test fails), and are ignored without it.
`tests/api/public` drives each REST route's happy path whole against what the apps parse, on a clock the test sets
(`Service::start` takes the `Clock` every part reads): a fork from the web, its resend from the iPhone and one asking
another copy under the same request, progress as owner and as reader, the feed paged with `since`, the gallery
paged anonymous and signed in, and through `/roadmap/mcp` a roadmap made, its legend changed, filed in a new
folder, branched, read back and deleted; `tests/api/public/pages` serves each page from a fixture web root
(`tests/api/web/`) and pins it byte for byte: a public roadmap's share page and its published fork's, naming its
source, escaped; a private, an absent and a malformed id answered the shell as it is; the gallery's wall, empty and
walled, then 60 cards of 64 listings once 61 are written straight to `roadmap.listings`; the card's `302` and a
malformed card's `404`; each page's headers. The share page's test asks the gallery's page too, once the listings
are fresh, then both again with the tables they read renamed away, the share page answered its shell as read and the
gallery `503` with its notice; it captures every line the service writes meanwhile, as production keeps them, pins
each page's line, the two faults at error level, and finds the roadmaps' identifying titles in none. Beside them, a
long fork on an engine of two workers holds the one fork place, so a second account's fork is busy, and its caller's
one turn, so his own pushes wait it out, while another account's pushes go on beside it, each in under a quarter of
the fork's time; the second account asks once a push of the forker's stalls on his held turn.
`tests/api/internal` drives each internal door's happy path against a fake C++ resolve door: a put, a rename and a
late older put that leaves the newer name, two links' fences that refuse the account's push, a late POST refused
`409` and a late DELETE that lifts nothing, until the last link's release lets it land,
the footprint from an account's first roadmap to its erasure and of an account holding a request alone, an erasure
twice that closes the account's live socket and leaves every table the catalog lists in `sync` and `roadmap`, read
by primary key, holding the other account's rows and the erasure's mark alone, then a fork's death that leaves no
refresh of the erased source; two erasures holding the ceiling's two places, the first held at its mark and running
on without its caller, the second waiting its turn, so a third account's is busy while a footprint is answered;
and a revocation that closes a live socket before its `204` and has
the token resolved again after it.

## What is to come

In the order of the design: the sign-up fork doors and the copy from the C++ database (`tools/copy`).

## Dependency rule

| Crate | May depend on |
|---|---|
| `domain` | nothing |
| `binding` | `domain`, `sync_core`, `sync_server` |
| `storage` | `domain`, `binding`, `sync_server`, `sync_postgres` |
| `actions` | `domain`, `binding`, `sync_server` |
| `mcp` | `domain`, `actions` |
| `rest` | `domain` |
| `server` | every crate above, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |
| `tools/copy` | `domain`, `binding`, `storage`, `actions`, `mcp`, `rest`, `sync_core`, `sync_server`, `sync_postgres` |

`check-dependencies.sh` reads `cargo metadata` and fails, naming each offending edge, in two cases of edges:
- a normal or build dependency between the service's crates and the sync-server library's is not in the table;
- `domain` has a normal or build dependency other than the pure crates `DOMAIN_ALLOWED_CRATES` names (`sha2`).

It also runs the library's product rules, `packages/sync/check-product-source.pl`, over each crate in
`PRODUCT_SOURCES`: `crates/binding/src` and `crates/storage/src`, whose code runs on the storage the engine lends.
It fails at the file and line that names a `sync.*` table, an advisory lock or an engine module of `sync_postgres`
(sync-server.md §5.3).

It runs the library's comment rule too, `packages/sync/check-comments.awk`, over every `.rs` file under `crates`,
`tests` and `tools`: it fails at the file and line of a comment that goes past one line, a doc comment (`///` or `//!`)
or a comment that cites a section (`§`), which belongs in a commit message.

Dev-dependencies build tests only and are not counted. Every crate inherits `[workspace.lints]`, which
forbids `unsafe` code.
