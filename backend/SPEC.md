# Roadmap tree engine — spec

The roadmap product's tree model: the loose-graph domain and the lattice its writes are planned in, the HTTP surface
the server keeps beside sync, and the tables underneath. Code lives in `products/roadmap/`. The sync engine holds
roadmap's records ([roadmap on the engine](../docs/foundation/roadmap-on-the-engine.md)); every server write for a
person is a call of roadmap's door, which plans the edit in a `TreeRoom` built from the tree scope's rows
(`application/RoadmapRows`), and the routes and the socket of roadmap's own sync answer `410` (HTTP surface).

Other references: `AUTH.md` (sign-in) · `AUTHZ.md` (authorization) · `RUNNING.md` (local run) ·
`db/schema.sql` (schema) · `CLAUDE.md` (build, pool, CI).

## Model

A tree is a **loose graph**: a node set and a prerequisite-edge set that permits cycles,
self-edges and edges to absent nodes. Every write merges into it; graph writes are never
rejected for structure. Validity is a read model, not a gate.

The sync engine holds each roadmap as records in its scopes (`products/roadmap/sync/README.md`,
[roadmap on the engine](../docs/foundation/roadmap-on-the-engine.md) §4): a roadmap's own `tree` scope holds its
steps, links, kinds and meta, and each person's overlay of it holds their marks and, in the owner's, the pointers
its steps hold. The server writes them through roadmap's door, which plans a call's edit in a `TreeRoom` built from
the tree scope's rows (`application/RoadmapRows`) and writes what the edit touched as the intent's deltas.

- `LooseGraph` — the graph the door plans in. Nodes are `NodeRecord`s (an `ElementSet` life plus LWW
  registers: label, icon, color, order, status, description, links, opens); edges are an
  `ElementSet` per `(from, to)`.
- `TreeDiagnostics::assess` — a pure report over a loose graph and its legend: `cycles`, `dangling`,
  `selfEdges`, `smells`, `maskedWork` (tombstoned parents with present children). `clean()` is
  true when cycles, dangling and self-edges are all empty. The assessment holds every error, since
  a receipt's `introducedDiagnostics` compares the one before an edit with the one after; a reply
  carries the first 50 of each list and the count of the rest (`Listed`) — cycles by the first
  member of each, dangling and self-edges by `from` and then `to`, masked work by node id — and of a
  cycle the count of its members and the first ten (`Cycle::counted`), so a tree broken at every
  node answers as shortly as one broken at fifty. Smell kinds: `label-too-long`
  (> 256 bytes), `empty-icon` and `high-in-degree` (> 4), one line each for every node they cover;
  `unclaimed-hue`, one line per hue present nodes wear that no kind does, with that `hue`; each line
  the `count` of its nodes and the first ten of them (`CountedNodes`), so the smells stay a few short
  lines whatever the tree's size; and `empty-legend`, one line naming no node for a tree with nodes
  and no kind, in place of the hue lines. It reads one graph and its legend, and no pointer: a loop of
  trees and a dangling pointer are reported beside it (Reading), and change neither `clean()` nor what
  it gates — the `SkillTree` projection and a receipt's `diagnosticsClean`.
- `SkillTree` — the validated projection, constructible only from a clean graph; it throws
  `InvalidTree` on a duplicate id, a dangling prerequisite or a cycle. Indexes the DAG, the topo
  order, ancestry and the render model.
- `SkillTree` — the validated projection, constructible only from a clean graph; it throws
  `InvalidTree` on a duplicate id, a dangling prerequisite or a cycle. Indexes the DAG, the topo
  order, ancestry and the render model.
- `Legend` — up to 6 kinds per tree, one per hue, sorted by `rank` then id. A tree created with no
  kinds is seeded with three: build · learn · milestone, every register at `Hlc{1,0,"genesis"}`, byte-equal to
  `packages/api-contract/genesis.js` (`LegendTest`).
- `title` and `guide` — the tree's own LWW text registers, in its meta. The title names the tree. The guide is
  one plain-text note the owner writes on what the tree is and how to work it, for agents and for people; an empty
  guide, or one of only whitespace, is no guide, and a guide a fork copied from someone else's tree stays its
  author's words until the owner writes one. Nodes carry no part of it.
- `opens` — a step's pointer at another tree: that tree's id, or empty for none. It is a record of the owner's
  overlay, apart from the step, so a step an import brings back from a delete opens the tree it opened before
  (`DoorToolsTest`). A pointer the door is sent on a step that owns no subtree must name a standing root of the
  caller's: one at a subtree of theirs is refused `opens-a-subtree`, and one at a tree that is absent, hidden or
  someone else's `opens-not-yours`, nothing written. A step that owns a subtree takes no pointer write
  (Subtrees). The tree a step opens may be private, so only a caller who can write the tree is told it.

### Subtrees

`domain/Subtree.h`: each tree has a place among trees. A root has no parent, is its own root and sits at depth
0. A subtree is owned by one step of another tree, its owning step in its parent tree; it has its parent's root
and owner and sits one deeper, at most `kMaxTreeDepth` (8). Its path is its owning steps from its root down. It
has no access of its own: it is read by its root's owner and visibility (Authorization). A step owns at most one
subtree, and a subtree has one parent and never moves.

- **Creating one.** MCP `create_subtree` is the one door that creates one: the engine command
  `roadmap.createSubtree`, keyed by the step, so a call sent again answers the subtree the step already owns,
  `created: false`, and writes nothing. The kinds it is sent are judged first, as `create_tree` judges its own
  (`kinds-refused`); then it is refused `no-such-tree` for a tree the caller cannot write and cannot read,
  `not-yours` for one they may only read, `step-gone` for a step that is not present, `depth-limit` past the
  cap and `step-opens-a-tree` for a step whose pointer is valid. The subtree is born with the kinds it was sent,
  or the default legend; it never copies the parent's.
- **Standing.** A subtree stands while its root stands and every owning step on its path is present, as the
  read domain reads it (`domain/read/`). Deleting an owning step hides its branch from every read, and the step's
  revive shows it again.
- **The guarded delete.** A write that deletes an owning step names the subtree it takes in
  `branches: [subtreeId]`: MCP `delete_node` and `import_subgraph`'s `tombstone[]`. One that does not is refused
  `branch-unconfirmed` whole, with nothing written (`TreeRoom::unconfirmedBranches`); a write that would land one
  anyway is a fault (`std::logic_error`), refused before anything lands.
- **The owning step's pointer.** A step that owns a subtree opens it, whatever its pointer register holds, and the
  register takes no write on any write path, an echo of its own subtree included (`withoutOwnedPointers`). A
  pointer the door is sent on such a step is refused `owns-a-subtree` for that step alone when it names another
  tree than the subtree and the register does not hold it (`refusedPointers`), the rest of the call applied;
  `opensRefused` and `opensError` name the step and nothing of its subtree.
- **Not a root.** A fork of a subtree's id is refused `not-a-root`, naming the step it hangs from and its root
  (`DoorForks`).

### Reading

What a step follows, its `state`, a tree's completion, the subtree counts and what a reader who cannot write a
tree is shown of the owner's marks are read from the engine's records by the read domain
(`products/roadmap/domain/read/`: `RoadmapTree`, `RoadmapAccount`, `FollowGraph`, `Reads`), which claims the shared
read vectors (`packages/api-contract/roadmap/domain`) and reads through absent steps (D-5, roadmap on the engine
§5). MCP's reads (`adapters/mcp/README.md`) and the server's read models (`application/EngineReadModels`: the
activity, the owner's progress shown to readers, the share page, the gallery and reminders' readiness) read through
it. `get_diagnostics` answers the graph's `TreeDiagnostics` and, to a caller who can write the tree, what is wrong
with its pointers (`treeLoops`, `danglingPointers`, `read::pointerDiagnostics`). `guides`, on `get_tree`'s first page, are the guides of the caller's own
trees above the tree read, then its own (`RoadmapAccount::guides`); a caller who cannot write the tree is answered
its own guide alone.

Derived read models of one graph:

- `UnlockRules::derive(nodes|tree, progress) → map<NodeId, NodeState>` where `NodeState ∈
  {locked, available, complete}`, which reminders' readiness reads (`domain/Reminders`). It reads only nodes and
  prerequisites, so it also runs over a graph `SkillTree` would refuse: a prerequisite naming no node locks its
  dependant, and a cycle locks every member.
- `TrunkTree`, which the activity feed reads — elects one trunk parent per node (same-kind parents win, then shallowest, then
  smallest id) and derives branch root, trunk depth, leaf weight, and `EdgeKind ∈ {trunk,
  in_branch, cross_branch}`.

`NodeColor ∈ {terracotta, olive, gold, brick, sky, plum}`.

The server never computes layout and never renders, and a node holds no position: every client lays
the graph out itself. A document that still carries a node's `position` or `positionAt` is taken without them,
key by key, and is never refused for them.

### Progress

Private, per person, per tree: marks are records of the person's overlay of the tree, outside its own scope.
A `ProgressMark {status, at, markedAt, outOfOrder}` holds one step's mark. `ProgressStatus ∈ {none, complete}`;
**`none` is a value, not a delete**, so a clear converges across devices and a stale mark cannot resurrect it.
`markedAt` is the server clock at the moment the mark was recorded and is the only instant a reader may date a
step by; the stamp beside it orders writes and is never served back as a time.

Compatibility inputs `active` and `inProgress` normalize to `none` in progress and authored seeds.

One status per node is structural. "Complete only when every prerequisite is complete" is advisory: the mark is
recorded either way and the outcome reports `prerequisitesMet` so a surface can warn. `outOfOrder` is the marker's
word that the inversion was meant. A step that opens a tree of the writer's, or owns a subtree, takes no mark of its
own: MCP answers such a mark refused under `opens-a-tree` and records the call's other marks
(`ToolErrorContractTest`, `ScopedToolHostTest`).

## Convergence

Every write to a roadmap lands through the sync engine (`docs/foundation/engine.md`): the server's door and every
replica's push are admitted on the same records, and replicas never merge with each other.

- **LWW register** (`Lww<T>`) — highest HLC wins. HLC text is `physicalMs:counter:actor`; the
  unset sentinel is `0:0:`.
- **Element set** (`ElementSet`) — add-biased: present iff added and no strictly-later remove
  cancelled it. A tie between add and remove favours add.
- **Join** — `LooseGraph::join(GraphState)` folds a partial state entry by entry, field by field.
  Absence at every granularity (missing entry, missing field, unset stamp) means "no information",
  so a join only ever adds. Commutative, associative, idempotent.

### Commands

`Command` is the door's planning vocabulary for MCP and tending: `TreeRoom::applyCommand` applies one at the room's
next stamp, and `applyCommands` several as one edit under one stamp. `CreateNode` and `AnnotateNode` carry the tree a
node `opens` as an optional: unset leaves the pointer, set writes it, and `""` clears it. MCP `create_node` always sets
it, `""` when the call names no tree. Neither reaches a step that owns a subtree, whose pointer takes no write
(Subtrees). The activity feed reads the deeds roadmap's binding records in `tree_ops` (`products/roadmap/sync/README.md`),
not the commands.

`RenameNode` · `SetNodeColor` · `RepositionNode` · `CreateNode` · `AnnotateNode` · `AddEdge` ·
`RemoveEdge` · `ReconnectEdge` · `DeleteNode` · `TransitiveReduction` · `PruneDangling` ·
`RenameKind` · `DescribeKind` · `AddKind` · `RemoveKind` · `ReorderKinds` · `RecolorKind`.

- `DeleteNode` is a plain tombstone. The record and every field survive so the node can be
  resurrected; its edges stay in the document and are filtered from the derived DAG view. A child
  that loses its only live parent becomes a root — visible as `maskedWork`, never re-tethered.
- `RepositionNode`, `TransitiveReduction` and `PruneDangling` are written by nothing. A row of any
  of them that the log holds still decodes, for the feed, and lands nothing where it is merged. A
  node holds no position, so the feed skips a `RepositionNode`, alone or inside a `Batch` whose
  other members it tells, and a stored `CreateNode` row's `x` and `y` are read past. The Activity feed still tells a past
  `TransitiveReduction`.
- A `DescribeKind` without a description sets nothing, and the feed skips it,
  alone or inside a `Batch` whose other members it tells.
- `RecolorKind` is atomic: it swaps a kind's hue and repaints every node holding the old hue
  (`holdersOf`) — the present nodes wearing it (`wearersOf`, the ones a receipt counts) and the
  deleted nodes whose colour register holds it, stamped or not, so a deleted node moves with its
  kind and one brought back is under it. A record never created is not repainted. An import's
  re-hue repaints by the same rule (`repaintOf`).
- `validate(graph, legend, command)` runs at the edge. A graph command is refused only for a
  malformed or over-cap field, for a `CreateNode` that would take the tree past its node ceiling or,
  by the edges its prerequisites add, its edge ceiling (`growthWithin`, the sentence every door
  uses), or — `RenameNode` · `SetNodeColor` · `AnnotateNode` — an id no
  present node carries (`no node in this tree is named "x"`), so no edit plants a phantom. Legend
  commands may be refused — hue uniqueness, ≤6 kinds, no in-use removal, length caps are all locally
  decidable on the authoritative state.


### Bounds

Declared in `domain/Command.h` for the backend's own doors, and in roadmap's sync registry
(`packages/api-contract/sync/roadmap.registry.json`) for what the sync engine admits.
`packages/api-contract/roadmap/limits.json` holds the caps Roadmap Coach checks first, and the Coach contracts
workflow fails when one differs from either. The MCP surface tells a cap in the refusal past it and publishes
none in a tool's schema (`adapters/mcp/README.md`). Every length
is counted in characters — Unicode code points, `codePointCount` — never bytes, and a refusal
names each field over its cap and by how much. Text that is not valid UTF-8 (an overlong form, a
surrogate, a code point past U+10FFFF, a lone or missing continuation byte) is refused at the same
door with `<field> is not valid UTF-8` — `isValidUtf8` runs before any cap is counted, on every
field including ids and edge endpoints, so a byte sequence Postgres would reject is never written. A
NUL, which a Postgres text value ends at, is refused the same way with `<field> contains a NUL character`. The MCP surface adds two byte budgets on top: a `get_tree`/`find_nodes` page carrying
`description` ends at 4 MB of serialized nodes (the reply says `pageBytes` beside `nextCursor`),
and one `import_subgraph` call carries at most 6 MB of description text, under the 8 MB HTTP body limit.

| Bound | Value |
| --- | --- |
| id length | 128 characters |
| node `opens` | 128 characters (a tree id) |
| node label | 200 characters |
| icon token | 64 characters |
| node description | 16000 characters (an `AnnotateNode` append is held to the joined body) |
| links per node | 32 (label 200, url 2048 characters) |
| present nodes per tree | 10000 |
| present edges per tree | 20000 |
| tree title | 200 characters |
| tree guide | 5000 characters |
| legend kinds | 6 (label 24, description 80 characters) |

A title past its cap is refused wherever one is planted or copied on the server: MCP `create_tree` and
`update_tree`, and the `title` a fork is asked to carry. A roadmap that already holds a longer title keeps it
through every other write and reads as it is (`ToolErrorContractTest`).

`validate()` judges a single command; `admit()` judges an MCP graft, which mints no command. `admit` returns
`Admission{verdict ∈ {tooLarge, malformed}, reason}`. Caps are asked against what the graph would **hold** once
the arrival lands, joined not estimated.

## Authorization

Read: `canRead(caller, owner, visibility)` — `private` is owner-only; `public` is readable by anyone
holding the id. `parseVisibility` fails closed: any text but `public`, `unlisted` among them, reads as
private. New trees are private.

Write: `canWrite(caller, owner)` — a tree is its owner's to change and nobody else's. An unowned
tree is readable by the world and writable by no one. `WriteRefusal ∈ {notYours, nobodysTree}`;
clients branch on the code, humans read the sentence.

`public` is consent as well as permission: it admits the tree to the gallery and lets its share page
be indexed.

A subtree's access is its root's (Model, Subtrees): the root's owner and visibility, as the engine's records hold
them, the subtree's `reach`. The door reads it from the tree scope's rows (`RoadmapDoor::accessOf`), and the read
models from the engine's records (`EngineReadModels::open`, `access`). No tree ever admits a reader its root and its
path do not.

Absent and private-denied answer identically on every surface — no existence leak.

## HTTP surface

Registered in `products/roadmap/routes.cpp`. A roadmap is written through the sync engine and roadmap's door, not
through these routes. The routes and the socket of roadmap's own sync are retired ([roadmap on the
engine](../docs/foundation/roadmap-on-the-engine.md) §7, §8.3): they answer 410 `client-update-required` before
authentication or parsing (`WriteRoutes::retire`, `retireSocket`), each logged under its static operation.

| Method | Path | |
| --- | --- | --- |
| POST · GET | `/v1/trees` | retired |
| GET · PATCH · DELETE | `/v1/trees/{id}` | retired |
| PUT | `/v1/trees/{tree}/steps/{step}/subtree` | retired |
| GET | `/v1/trees/{id}/guides` | retired |
| GET | `/v1/trees/{id}/diagnostics` | retired |
| GET (and an upgrade) | `/v1/socket` | retired |
| POST | `/v1/trees/{id}/fork` | |
| GET | `/v1/trees/{id}/progress` | |
| GET | `/v1/trees/{id}/activity` | |
| PUT | `/v1/trees/{id}/og-image` | |
| PUT · GET | `/v1/trees/{id}/og-video` | |
| POST | `/v1/trees/{id}/tend` | |
| GET | `/v1/tend/{runId}` | |
| GET | `/v1/tending` | |
| GET · PATCH | `/v1/reminders` | |
| POST | `/v1/reminders/pause` | |
| POST | `/v1/reminders/unsubscribe` | |
| POST | `/v1/admin/reminders/sweep` | |
| GET | `/v1/gallery` | |
| GET | `/gallery` | |
| GET | `/t/{id}` | |
| GET | `/og/{id}.png` | |

Every read route reads the engine's records (`EngineReadModels`). Inbound models are suffixed `Request`, outbound
`Response`.

A tree id is `t_` plus 16 lowercase hex characters (`wellFormedTreeId`); a client-supplied id (a fork's) must match
byte for byte.

`POST /v1/trees/{id}/fork` copies a root and its standing branch into the caller's account through roadmap's door
(`DoorForks`) and answers `201 {seq, data}`, the root copy's document. A requested `title` past 200 characters is refused
`400` with the admission's sentence, and nothing is copied; so is a request key (`requestId`) that could name a part or
runs past 128 characters. A source that is absent, hidden or not the caller's to read answers `404`; a subtree's id is
refused `409` `not-a-root`. A fork the engine could not take now answers `503 busy`, and a key sent before with another
fork `409 request-conflict`.

`POST /v1/trees/{id}/tend` runs only on a tree its caller can write, since the run writes as its
caller. A tree it cannot is a persisted refused run, answered `200` like every tend refusal and started
on no work: `no-such-tree` for an absent tree and a private one alike, `not-yours` or `nobodys-tree`
for one the caller may read.

`GET /v1/trees/{id}/progress` answers the owner's overlay, `{marks: [{node, status, at, markedAt,
outOfOrder?}]}`, to anyone who can read the tree: the stored marks to a caller who can write it and `readerView` of them
(Model) to every other reader. It also answers `subtrees: [{node, tree, done, total}]`, what each standing subtree of the
roadmap has come to. An absent tree, one the caller may not read and one whose read fails answer `404` alike.

`/v1/gallery` and `/gallery` are anonymous-allowed; a session only adds the two facts a row wears
about its reader and never changes which trees are listed, the public roots alone. A card's `done` counts the owner's marks
as `readerView` shows them, in at most one follow per owner whose listed trees hold a pointer
(Model, Reading), and its time (`updatedAt`) is the later of the tree's own last edit and the
latest `markedAt` among those rows, so a card's time and place on the wall come from what a reader is
shown and from no mark they are not. The reminders pause POST carries no
credential — only the secret from the recipient's own mail — and answers 204 either way. The admin
sweep is closed unless `REMINDERS_ADMIN_TOKEN` is set.

## Persistence

PostgreSQL; `db/schema.sql` is the one file, applied in order and idempotent. Roadmap's records live in the sync
engine's `roadmap_*` tables (`products/roadmap/sync/README.md`). Beside them:

| Table | Holds |
| --- | --- |
| `tree_ops` | append-only log of deeds, `(tree_id, seq)` pk, `unique (tree_id, op_id)`: roadmap's binding writes one row a gesture (`products/roadmap/sync/README.md`), and `ActivityFeed` projects it |
| `tree_og_images` / `tree_og_videos` | the share card PNG and loop, inline `bytea`, one row per tree, addressed by tree id and read behind the access a door asks of the engine's records, so a stray row is unreachable |
| `trees`, `tree_nodes`, `tree_edges`, `tree_kinds`, `node_progress` | the tables of roadmap's own sync, which production's roadmaps were adopted from (roadmap-on-the-engine.md §8.1). The server serves nothing from them; an account's erasure deletes its rows in them (`adapters/postgres/PgRoadmapErasure`) |

## Subtree inventory

`windmill_subtree_inventory` (`platform/infra/subtree_inventory.cpp`) counts the sync engine's roadmaps by owner and
visibility and its pointers alive with no `opens`. It reads `DATABASE_URL`, prints one JSON object of counts on stdout and
nothing else, and never writes. A failure prints one fixed sentence on stderr and exits 2 without `DATABASE_URL`, 1
otherwise. Its completion is `roadmap.subtree.inventory` (`OBSERVABILITY.md`). On production it runs inside the live server
container through the **Ops · subtree inventory** workflow, which seals the counts to the owner's certificate and keeps them
as the run's artifact, out of the public job log (`deploy/README.md`).

It reads the engine's `roadmap_*` tables (`products/roadmap/sync/`) in one transaction, `REPEATABLE READ READ ONLY`, so its
two statements read one snapshot. It is a hand-run read of whole tables, so it sets `statement_timeout` to 60 s for itself,
past the pool's 5 s: a large table is counted, not cut off, and a read past a minute fails like any other.

- `visibility` — every roadmap whose `tree` record is alive, once, by whose it is: `house`, the roadmaps
  of the house account (`kHouseAccount`, `domain/Access.h`), which owns every roadmap nobody owned
  before roadmap's move onto the engine, the public demo among them, told apart by its product scope
  key, as the gallery leaves it out; and `people`, every other account's. Within each, `roots` counts a
  root by the `visibility` its meta holds, and `subtrees` counts a roadmap whose `tree` record holds a
  `parent` by its `reach`, since only a root holds a visibility
  (`docs/foundation/roadmap-on-the-engine.md` §4). Each splits into:
  - `private` and `public`. A subtree's `private` includes the subtrees whose owning step is deleted,
    since that step's death writes their reach private.
  - `unset`, no meta or a meta that holds none, which reads as private. Among roots it holds one whose
    creation or fork is under way, which has no meta yet, stands nowhere and is hidden, and a fork's
    copy whose visibility nobody has set since, as a fork writes none.
  - `other`, any other value, `unlisted` among them, which admission refuses.
- `pointersWithoutOpens` — the `pointer` rows alive with no `opens` in an overlay that is alive, by the
  door their life stamp's actor names: `restore` for the server's `srv`, as an Undo's restore that
  wrote the life alone leaves it, and `clientPut` for any other actor, a client's put that revived the
  pointer.

## Open items

- A tombstoned node's edges are retained for resurrection and nothing compacts them, so the
  lattice grows monotonically.
- `label` is LWW, so a concurrent rename drops the loser.
- `ActivityFeed::displayActor` recognizes `dev` and guest IDs, but renders real user UUIDs as the
  tree itself.

