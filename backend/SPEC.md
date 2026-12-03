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

- `LooseGraph` — the authoritative state. Nodes are `NodeRecord`s (an `ElementSet` life plus LWW
  registers: label, icon, color, order, status, description, links, opens); edges are an
  `ElementSet` per `(from, to)`.
- `opens` — a node's pointer at another tree: that tree's id, or empty for none. A document node
  carries it as `opens` and omits it when empty; a lattice entry carries `opens` and `opensAt`. The
  room and the socket hold a write to the id length and to nothing about its target, so a
  pointer may name a tree that is absent, deleted, someone else's or a subtree. The MCP door is
  stricter: every non-empty `opens` a `create_node`, `update_nodes` or `import_subgraph` call carries
  must be valid (Legacy pointers), judged on one read for the whole call
  (`TreeRepository::pointerTargets`), or the call is refused with nothing written (Legacy pointers).
  That read is made under the strand of the tree being written, not the target's, so an edit racing the
  target's removal can still set a pointer at it, which then points nowhere. A node may open the tree it is in. The tree a node opens may be private, so only a caller who
  can write the tree receives the pointer: `readerView` (`domain/Subgraph.h`) is what every other
  reader gets from `GET /v1/trees/{id}` (`data` and `state`), the subscribe delta and a live frame —
  a document node without `opens`, a
  lattice entry with `opens` empty and `opensAt` unset, and no entry for a node the frame then says
  nothing about. MCP `get_tree`, `get_nodes` and `find_nodes` answer it when `fields` names `opens`,
  as `opens: {treeId, title, state}`, to a caller who can write the tree and only while the node
  opens that tree — its pointer is valid, or it owns that subtree; the key is omitted otherwise. A step that owns a
  subtree opens that subtree in every read, whatever this register holds (Subtrees), and the register
  takes no write (Legacy pointers).
- `OpenedTrees` (`domain/OpenedTrees.h`) — an owner's standing trees under the owner's marks, judged
  once, each with where it hangs. A pointer is valid when its target is a root that stands and belongs
  to the owner of the tree the node is in (`pointsAt`, Legacy pointers). A step that owns a subtree
  opens it, whatever its pointer holds, in every projection a read makes of a document — the room's
  (`TreeRoom::snapshot`, `pointers`), the stored rows' (`TreeRepository` lists, `openedFrom`'s walk)
  and reminder readiness — and that subtree is opened while its branch stands (Subtrees): `opens`
  judges a step's link, the subtree it owns or a valid pointer, and every projection below asks it, so
  completion carries forward through ownership by this one rule. For a caller who can write the tree, a node with a valid pointer is complete exactly when the
  opened tree is complete for them, whatever its own prerequisites, as a mark made out of order is;
  until then it is locked or available by its prerequisites, and a mark stored on it is kept and
  ignored. A tree is complete for a reader when it holds at least one node and every node is
  complete: a node with a valid pointer by its tree, any other node by the reader's mark.
  Completeness is the least answer that satisfies this over all the owner's standing trees, one
  answer per owner whichever tree is being read: a tree on a loop is never complete, however long
  the loop, a chain of any length completes, and a tree reached along two ways is judged once. It is
  computed by one pass that walks each tree-to-tree pointer at most once. `completedAt` is the
  latest mark, by stamp, in what completed a tree: of the owner's complete marks on its nodes that
  follow no tree and, for each tree its nodes follow, of what completed that one. It is found in
  that same pass and carries the instant that mark was recorded; a mark a node holds beside a
  valid pointer completed nothing and is not among them, and a mark stored with no stamp (empty or
  `0:0:`) counts toward completion and never toward `completedAt`, which a tree completed by such
  marks alone does not have. `followed` gives a
  tree's completed set — marks on ordinary nodes, plus the nodes whose opened tree is complete —
  that `UnlockRules::derive` and `treeStats` are handed, so MCP `state`, the `state` filter, the
  registry counts (`GET /v1/trees`, `list_trees`) and reminder readiness agree. `openings` says
  what each pointer of a tree comes to: `missing` for one that is not valid, else the opened tree's
  title, whether it is complete and `done` of `total` (its present nodes, those complete for the
  reader); `leadingBackTo` names the trees whose pointers lead to a tree, at any distance. A node
  whose pointer is not valid is an ordinary node, and so is every node for a reader who cannot write
  the tree: their state follows their own mark, and nothing they receive says a node opens a tree
  but the subtree a step owns, which every reader is told (Subtrees).
  `diagnose` says what is wrong with a tree's pointers (`PointerDiagnostics`), each list in node id
  order. `treeLoops` holds one entry per node whose pointer leads back to the node's own tree, with
  a shortest way back: each tree on it with its title, the tree the node opens first and the node's
  own tree last — one entry, that tree, for a node that opens the tree it is in — and the smaller
  tree id wherever two ways are as short, so the way does not depend on the order the trees are
  visited in. `danglingPointers` holds one entry per node whose pointer is not empty and not valid,
  with the pointer as it is stored. A loop among other trees that does not lead back to the tree
  is not that tree's: it is reported when one of those trees is read. The answer is bounded where
  it is made: each list holds its first 50 nodes (`kMaxTreeLoops`, `kMaxDanglingPointers`) and
  counts the rest in `treeLoopsOmitted` and `danglingPointersOmitted`, and a way of more than 8
  trees (`kMaxLoopPath`) is cut to its first 8, so it does not end with the node's own tree, with
  `pathOmitted` counting the trees left off, that tree the last of them. What is past a cap is
  counted and never built. `waysBackTo` is the walk under it and under `leadingBackTo`: from the
  tree up its openers a level at a time, it reads each pointer between two standing trees at most
  once and leaves every tree that leads back its fewest pointers and the tree it steps to first,
  so `diagnose` costs the account's pointers plus the capped lists, whatever the tree holds.
  The raw mark (`status`, `get_progress`, and `GET …/progress` for a caller who can write the tree)
  stays the raw mark; every other reader of `GET …/progress`, and the gallery, are shown the
  owner's marks through `readerView`. `get_progress` answers the caller's own marks on the nodes the
  tree holds alone (`Progress::restrictedTo`): a mark on a deleted node stays stored, shows again on
  a revive, and still reaches the socket's overlay graft and, for a caller who can write the tree,
  `GET …/progress`, which serve the stored marks. For a tree that is absent, or that the caller
  cannot read, `get_progress` answers `no such tree`, the same for both, as every MCP read does.
- `readerView` (`domain/OpenedTrees.h`) — an owner's stored marks on a tree as a caller who cannot
  write it is shown them: the owner's derived completion, and nothing of the trees its nodes open. A
  node with a valid pointer has a row only while the tree it opens is complete for the owner, by the
  completeness `followed` reads, and none otherwise, whatever mark it holds. That row is `complete`
  and never `outOfOrder`. It is the node's stored mark when that says complete under a stamp; else
  its time is the later of the opened tree's `completedAt`, with the instant that mark was
  recorded as `markedAt`, and the stamp the node's pointer was set under, with that stamp's own
  milliseconds as `markedAt`. So the time never predates the pointer and never comes from a mark
  with no stamp, and a twin whose same steps were marked by hand at those stamps answers the same
  bytes. Every other node's row is the stored one, so a step that opens a tree that is not complete
  reads as a step nobody marked. `OwnerProgress::shownToReaders` feeds it for the two doors that
  serve an owner's marks to such a caller, `GET /v1/trees/{id}/progress` and the gallery. The
  pointers, each with the stamp it was set under, come from the tree's room, or for the gallery
  from the listed documents. Each owner whose trees hold a pointer is followed in one `openedFrom`
  read under a 750 ms budget (`kReaderFollowBudget`) after the strand is released, and trees that
  hold no pointer make none. The gallery follows its owners in the order the wall shows their cards
  as far as it is known before their marks are — by forks, then the tree's own last edit, then
  tree id — and spends at most 1,500 ms on follows in all (`GalleryApi::kFollowCap`): an owner the
  cap cuts short or never reaches is shown unread for that view alone. When an owner's read fails or
  runs its whole budget, the door still answers, leaving out the row of every node of that owner's
  that holds a pointer, so no step is shown done that may not be, and every other owner is followed
  as ever. That owner then cools off: for five minutes (`kFollowCoolOff`) every door shows them
  unread at once without trying, and the first follow after it that answers ends it. The cool-offs
  live in the process's memory, keyed by owner, at most 1,024 of them (`kMaxCoolingOff`), the one
  begun first let go to make room.
- A node with a valid pointer takes no mark from a caller who can write the tree, and a step that owns
  a subtree takes none from anyone. The room hands that caller the nodes that open a tree, and anyone
  else the steps that own a subtree alone, each read among the owner's trees
  (`TreeRoom::followedStepsFor`); `following` names the ones whose pointer is valid or whose subtree
  stands, and `ProgressService::mark`, which both doors that write
  progress call, leaves a mark on one of them, `complete` or `none`, out of the write and answers it
  refused under the code `opens-a-tree`: MCP `update_nodes` and the `progress[]` of an
  `import_subgraph` say so (`adapters/mcp/README.md`), and a socket `progress` frame's ack lists it
  (WebSocket surface). The other marks of the call are recorded, and each `prerequisitesMet` is
  judged on the `followed` set, so a step behind such a node is met when the opened tree is
  complete, whatever mark the node holds. A mark such a node already held stays stored until the
  node is deleted, when it is cleared as every mark of the caller's on what a delete removes is. From
  a caller who cannot write the tree the same mark is an ordinary one: recorded, answered exactly as
  on a node that opens nothing, and judged on their own marks.
- The domain is fed two ways. A read of one tree (`get_tree`, `get_nodes`, `find_nodes`,
  `GET /v1/trees/{id}`) takes the tree from its live room, a progress write (`update_nodes`, the
  `progress[]` of an `import_subgraph`, a socket `progress` frame) only its nodes that open a tree,
  and each asks `TreeRepository::openedFrom(owner, opened)` for each tree it opens that stands and
  is the owner's and every such tree their steps open — the subtree a step owns, found through
  `trees_parent_step`, else the tree its pointer names while that pointer is valid, a subtree standing
  while its branch does, its path read for a subtree alone: one statement over `trees`,
  `tree_nodes` and the owner's `node_progress` that reaches each tree once and answers, per tree and
  tree it opens, how many present nodes open it — the step that owns it apart from the steps whose
  pointer names it — how many of those the owner marked and the latest of those marks, beside the
  tree's title, where it hangs and its nodes that open none. Each reached tree's nodes
  are read through `tree_nodes_pkey`, and the owner's marks on it through an index that leads with
  both the tree and the reader (`node_progress_pkey`, or `node_progress_user_tree`, whichever the
  planner takes), so the cost follows the trees reached and the owner's marks on them, and not the
  size of the tables or other accounts' marks on the same trees. It is made once per reply, call or
  frame, after the tree's strand is released, and not at all for a read whose fields ask for neither
  `state` nor `opens`, for a write with no mark to judge, or for a tree that holds no pointer. On
  these doors a caller who cannot write the tree causes no such read, but for `GET /v1/trees/{id}` of
  a tree whose steps own subtrees, which follows those subtrees for them (HTTP surface); the two
  doors that show such a caller the owner's marks make it as `readerView` says. The tree's diagnostics (`get_diagnostics`,
  `GET /v1/trees/{id}/diagnostics`) make the same read for `OpenedTrees::diagnose`: once per reply,
  after the strand is released, for a caller who can write the tree and a tree that holds a pointer,
  and not for an MCP call that sends `includePointers: false`; under the strand they take the tree's
  pointers alone (`TreeRoom::pointers`). An MCP edit that changes the tree a node opens to a tree
  (`create_node`, `update_nodes` or `import_subgraph`) makes it once
  more, after the edit is saved and the strand is released, starting from the trees those nodes now
  open (`pointersSetSince`) and under a budget of its own, 750 ms, in place of the pool's statement
  limit: its receipt names in `introducedDiagnostics`, after the graph's errors and within that
  list's five lines, each of those nodes whose tree leads back, and a read that runs past the budget
  leaves the receipt `pointerDiagnosticsUnavailable: true`. No other edit makes that read: a dry
  run, an edit that only clears a pointer and one that re-sends the tree a node already opens among
  them. Where every tree of an owner is already loaded with its marks (`TreeRegistry::list`,
  `PgReminderRepository::readinessFor`), `openedAmong` (`domain/TreeSummary.h`) judges the account
  once in memory with no further read.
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
  trees and a dangling pointer (`PointerDiagnostics`) are reported beside it, as smells are, and
  change neither `clean()` nor what it gates — the `SkillTree` projection and a receipt's
  `diagnosticsClean`.
- `SkillTree` — the validated projection, constructible only from a clean graph; it throws
  `InvalidTree` on a duplicate id, a dangling prerequisite or a cycle. Indexes the DAG, the topo
  order, ancestry and the render model.
- `Legend` — up to 6 kinds per tree, one per hue, sorted by `rank` then id. A tree created with no
  kinds is seeded with three: build · learn · milestone.
- `title` and `guide` — the tree's own LWW text registers, beside its graph and legend. The title
  names the tree. The guide is one plain-text note the owner writes on what the tree is and how to
  work it, for agents and for people; an empty guide, or one of only whitespace, is no guide, and a
  guide a fork copied from someone else's tree stays its author's words until the owner writes one.
  Nodes carry no part of it.
- `guides` (`domain/Guides.h`) — guides add: one tree holds the method, each tree worked under it
  adds what is particular to it, and none overrides another. A tree P is directly above a tree T,
  both standing and one owner's, when T is a subtree whose parent is P (Subtrees), or when T is a
  root and a present step of P that owns no subtree points at T. So a subtree's trees above are its
  ancestors, read up its parents, and the trees above its root; a pointer at a subtree makes nothing
  above it. Above is that relation followed upward within 8 levels, each tree at its shortest
  distance, and a tree is never above itself, whatever loops exist. Only the reader's own trees count: for a caller who
  cannot write the tree being read, nothing is above it. `guidesFor` answers what a reading of a
  tree carries as `guides`, each entry `{treeId, title, text, yours}`: the guides of the trees
  above, farthest first and by tree id within one distance, then the tree's own guide last. A tree
  whose guide is empty is left out, the tree's own included; each tree appears once; and past 8
  entries the farthest are dropped, so the nearest trees and the tree's own guide keep their
  places. Where that cut falls inside one distance the smaller tree ids are kept, ids compared as
  bytes. `yours` says the reader owns that tree and wrote its current guide. The trees above come
  from `TreeRepository::guidedTreesAbove(owner, tree)`, which answers the 8 nearest that carry a
  guide by that same rule (`nearestGuided`), so a reply never loads a guide it cannot keep. It is
  one statement keyed on the owner's own standing trees: it takes each subtree's parent off the rows
  it read, reads the roots each tree's steps point at through `tree_nodes_pointers_idx`, leaving out a
  step that owns a subtree (`trees_parent_step`), walks those upward from the tree, a tree once per
  distance and no further than 8 levels, and reads the title and guide of the trees it keeps through
  `trees_pkey`, a subtree named by its owning step's label. Its cost follows the
  owner's own trees and the pointers among them, whichever tree is read, and does not grow with
  the pointers other accounts plant at a tree. It is made once per reply that answers the guides
  above, after the tree's strand is released, and not at all for a caller who cannot write the
  tree, who is answered the tree's own guide alone.
- Subtrees (`domain/Subtree.h`) — each tree has a place among trees. A root has no parent, is its
  own root and sits at depth 0. A subtree is owned by one step of another tree, its owning step in
  its parent tree; it has its parent's root and owner and sits one deeper, at most `kMaxTreeDepth`
  (8). Its path is its owning steps from its root down, one per level. It has no access of its own:
  it is read by its root's owner and visibility, and stands only while its branch does (Lifetime,
  below; Authorization). The place is written once, when the tree is created, and
  never changed, and a subtree is always a new tree under a standing one: a subtree has one parent,
  never moves, never closes a loop and is never another account's. A step owns at most one subtree.
  The store enforces all of it whatever writes it (Persistence). `PUT /v1/trees/{tree}/steps/{step}/subtree` (HTTP
  surface) and MCP `create_subtree` create one, through `TreeRegistry::createSubtree` (below): keyed by the step, so a
  retry answers the subtree it already owns `created: false`, and born with the legend the call sends or the default
  one, never a copy of the parent's (`adapters/mcp/README.md`, A step's subtree).

  A subtree reads as one step of its parent:

  - **Name.** A subtree's name is its owning step's label, read through on every read that names
    it — the tree read, a `path`, the guides read and every guide's title, the share page and its
    metadata, the subscribe answer's title, a pointer's `opens` title and MCP `get_tree`'s `title` —
    off the stored rows (`TreeRepository::placeOf`, and `treeNameColumn` in a statement). A read of
    the name that fails answers as the read's own failure does, and never with another name: the
    tree and guides reads `404`, the share page the shell unchanged, the subscribe a `server-error`
    reject, and `get_tree` a failed call. Its own title register is read by nothing: no read answers
    it and the subscribe answer neither sends nor covers it. A rename never writes it; the socket's
    `subgraph` frame still does. Renaming a subtree (`PATCH
    /v1/trees/{id} {title}`, MCP `update_tree {title}`) writes that label in the parent's room, under
    the parent's strand, as an ordinary label write of the step (`RenameNode`, one seq of the parent's
    stream, broadcast and logged as any other). A rename the step's label already holds lands nothing,
    and a step gone from its parent answers as an absent tree. MCP `update_tree` sending a title and a
    guide lands the title in the parent and then the guide in the subtree's own room, so a guide that
    fails leaves the label landed, and answers the seq of the subtree's own stream, its head when
    only the title moved. A rename whose save in the parent fails is held in the parent's room and
    retried there, as any write of the parent's is (Runtime): the caller is told it is applied and held
    (`PATCH` `202`, MCP `saved: false`, also when only the guide's save in the subtree's room is
    held), and the parent's room and its open pages show the new label at once. Meanwhile the
    subtree's name, read off the stored rows, is the label the store holds — the name before the
    rename — on the subtree's tree read, every `path` through it, its guides, its share page, its
    subscribe answer and `get_tree`; each reads the new name once the held save lands, and a restart
    before then loses the rename.
  - **Place.** A tree read answers `root`, `parent: {tree, step} | null`, `path: [{tree, step,
    title}]` — the trees above it, root first, each with its step the way passes through and its
    name — and `depth`, to anyone who may read it; a root answers `parent: null`, `path: []` and
    `depth: 0`. MCP `get_tree` answers them in `tree` on every page; a tend is answered none of them
    (`ScopedToolHost`), as it is answered no guide of a tree above.
  - **The owning step's child.** A step that owns a subtree opens it, whatever its pointer holds
    (`OpenedTrees`), so it takes no hand mark at any door from anyone, its owner or a reader (`opens-a-tree`;
    `TreeRoom::followedStepsFor`), and its writer is
    answered its subtree wherever a pointer is answered. Every node read of `GET /v1/trees/{id}`
    carries `subtree: {id, done, total, state}` on such a step, to anyone who may read the tree, and so
    do MCP `get_tree`, whose default fields name it, and `get_nodes` and `find_nodes` when `fields` does:
    `done` of `total` the subtree's present steps, those complete for the owner, and `state`
    `complete` or `open`. A subtree is complete when it holds at least one step and every one is,
    however deep, so an empty one is unfinished and a leaf reopened reopens every owning step above
    it; nothing of it is stored. A reader is shown that one source: the step's MCP `state`, the `state`
    filter and their marks' `prerequisitesMet` follow the owner's completion of the subtree, whatever mark
    the reader holds, as `GET …/progress` shows them the owner's derived completion. MCP `find_nodes {owns:
    true}` keeps the steps that own one. An MCP read whose follow of the trees the steps open is not made in
    time answers `subtree` with its id alone, each such step not complete, and `openedTreesUnavailable`
    (`adapters/mcp/README.md`, A step's subtree). The subscribe answer lists the subtree each step owns
    (WebSocket surface), which heals a `subtree` frame a client missed.
  - **Lists show roots only.** A subtree is no row of `GET /v1/trees`, MCP `list_trees`, the gallery or
    reminder readiness; it counts in its parent as the one step that owns it, and a reminder names
    that step by its label.
  - **Links.** `GET /v1/trees/{subtree}` and `/t/{subtree}` open a subtree by its own id for anyone who
    may read its root while its branch stands, the share page indexed as its root is.

  A subtree's lifetime follows its owning steps and its root:

  - **Standing.** A subtree stands while its root stands and every owning step on its path is
    present; a branch is a subtree with everything under it. Deleting an owning step hides its branch
    at once, on every gate, for its owner and every reader alike, and the step's revive — the delete's
    Undo — shows it again, whether or not the parent's save has landed (Authorization). Every door asks
    the gate (`RoomRegistry::accessOf`, or a live room's `readableBy`) before it reads anything of a
    tree, and what it reads past the gate — the tree's place and name (`placeOf`) among it — does not
    judge standing again. A tree whose branch is hidden answers every read, and every write but a
    create at its id, as an absent tree does. The door that creates at an id cannot: an absent id
    is one it creates at, and a hidden tree's row is there. `POST /v1/trees` with its id
    answers `409` — `not-a-root` to its owner, `id-taken` to anyone else — where it creates at an
    absent one (HTTP surface). A new write aimed at a
    hidden tree is refused as one aimed at an absent tree — `no-such-tree` on the socket — and writes
    nothing; only a write the gate admitted before the delete landed — a frame in flight, a held save,
    a server-origin edit such as a removal's cascade — applies, and stays hidden. The refusal turns a
    client's writes back unwritten, and a client keeps them owed, so they land when the branch
    returns. A hidden branch counts nowhere — lists, the gallery, reminders, the derivation, its
    parent's `subtree` and `subtrees` — since in each only a present step owns a subtree, and every
    list and count over the stored rows applies the same condition (`branchStandsCondition`), lagging a
    held save as every read of the stored rows does (Runtime). Nothing purges: a hidden tree keeps its
    rows, its content and everyone's marks, and a subtree's row is never retired
    (`TreeRepository::softDelete` retires a root's alone).
  - **Not a root.** Nothing deletes, restores or forks a subtree by its own id. `DELETE
    /v1/trees/{subtree}`, MCP `delete_tree`, a fork (`POST /v1/trees/{subtree}/fork`, a signup's
    fork) and a visibility change are refused `not-a-root`, naming the step it hangs from and its
    root, to a caller who may read it; `POST /v1/trees` with a subtree's id, standing or hidden, is
    refused `not-a-root` to its owner, `id-taken` to anyone else, and is never answered `existed`. No door restores a tree: a root's deletion is final,
    and a subtree comes back only with its owning step's revive.
  - **The guarded delete.** A write that deletes an owning step names the subtree it takes in
    `branches: [subtreeId]`: the socket's `subgraph` frame, MCP `delete_node` and `import_subgraph`'s
    `tombstone[]`. One that does not is refused `branch-unconfirmed` whole, with nothing written,
    whatever the subtree holds, so a client that never saw the subtree cannot hide it. The parent's
    room decides alone (`TreeRoom::unconfirmedBranches`, over the pure `unconfirmedBranches`, asked at
    admission), and its join refuses an unconfirmed removal as a fault. Each unconfirmed branch is
    named with its size, `{step, subtree, steps, subtrees}` (`BranchSize`): `steps` the present steps
    of the subtree and of each standing subtree under it, `subtrees` how many those are, read off the
    stored rows once the parent's strand is released (`TreeRepository::branchSizes`) and left out when
    that read fails. `update_nodes` deletes no step. A root
    removal's cascade never reaches an owning step, which opens its subtree and not the removed root.
  - **A root's deletion** takes every branch under it, by standing alone: the subtrees' rows are left
    as they are and read as absent. Each row of `GET /v1/trees` carries `branch: {subtrees, steps}`,
    what the removal would take — its standing subtrees and the present steps of the root and of each
    — counted from the rows the list already reads, and the removal's answer repeats it.
  - **A fork** of a root copies the root and its standing branch in one transaction (Runtime).

  `TreeRegistry::createSubtree(parent, step, caller, {proposedId?, kinds?})` is the one operation
  that creates one, for every door to call. It is keyed by the pair (`parent`, `step`). The kinds,
  when sent, are judged first as `create_tree` judges its `kinds` (`admitBornKinds`: the same caps,
  refusals and words) and a refusal writes nothing. The rest runs under the parent's strand, so it
  is serialised with every other write to the parent, a step's deletion among them. In order it
  checks that the caller may read the parent (`no-such-tree` for an absent, deleted or
  private-denied tree, or one whose root is deleted, alike) and write it (`not-yours`, or
  `nobodys-tree` for a tree no account owns, as every write door refuses it), and that the step is
  present (`step-gone`). The create stores the parent's head at the room's next seq, in its own
  transaction, so it runs only over a room that is flushed (`RoomRegistry::flushed`): every
  write the room holds is stored and no save of it is running. A head stored past writes that are
  not would leave no gap to show them lost, and a save still running would write an older head over
  the create's. A parent whose save failed and is being retried (Runtime) refuses the create as
  `save-pending`, with nothing written; the refusal lifts when that save lands, and the caller sends
  the create again. A parent whose write is being saved is waited for, with the strand let go
  (`RoomRegistry::flush`), and judged again from the gates, three times at most, each wait letting
  another write in; a save that fails meanwhile, or a third look that still finds a write unsaved,
  is the same `save-pending`. It then reads the stored site (`TreeRepository::subtreeSite`),
  and a parent's room whose head is behind the stored one takes it. A step that already owns a
  subtree answers it, `created: false`, and writes nothing, so a retry after a lost reply and a
  create that lost a race both find the one child; a parent's room that missed it records it, with
  no seq. Otherwise it is refused when the child would sit
  deeper than the cap (`depth-limit`) and when the step's pointer is valid (Legacy pointers): at a
  standing root of the same owner's, the parent itself included when it is a root
  (`step-opens-a-tree`). A pointer that leads nowhere — at a subtree, a deleted or absent tree, or
  someone else's — does not stop it. A `proposedId` that is a well-formed tree id and
  names no row, standing or deleted, anyone's, is kept, and any other is replaced by a minted id.
  The child is stored with its legend, and the parent's head moved to its next seq, in one
  transaction (`TreeRepository::createSubtree`) that holds the owner's account as `create` does: an
  empty tree with an empty title, at seq 0, its own room, born with the kinds it was sent or, with
  none, the default legend. That transaction first holds the root's row in the mode the root's removal
  takes it, so a create racing the removal of its root waits for it and then stores nothing, answered
  as an absent tree, and a removal that begins after it takes the child with the branch. A step another writer filled between the site and the store is read
  again and answered as owned, and an id another writer took is replaced by a minted one; a second
  conflict is a failure. The stored seq is then the parent's `subtree` event, which every
  subscriber of the parent is sent (WebSocket surface); it changes no register and leaves no
  `tree_ops` row. The answer is `{created, subtree: {id, root, parent: {tree, step}, depth, seq},
  parentSeq}`, `parentSeq` the seq the event took, or the parent's head when the step already owned
  the child, at or past the seq the child took. A failure before the transaction commits leaves no
  row, no seq and no event; one after it, in telling the subscribers, leaves the child and its seq
  taken, and a retry answers that child.

- Legacy pointers — until the owner's conversion runs, a step may still hold the pointer register
  `opens` beside the ownership links, and one rule judges every read of it. A pointer is valid only at a
  root that stands and is the owner's of the tree the step is in: `OpenedTrees::pointsAt` in memory, and
  on the stored rows the condition every statement that decides inside Postgres shares
  (`pointerTargetCondition`, `adapters/postgres/PgTreeRepository.h`), the two pinned to each other on
  one fixture by a Postgres case. A tree that has a parent is never a valid target: a pointer at a
  subtree leads nowhere for every caller and on every projection — completion and `state`, the
  `opens` answers, the registry counts and openers, reminder readiness, the owner's overlay a reader is
  shown, the guides above, the read a root's removal makes and `createSubtree`'s `step-opens-a-tree` —
  and its step is an ordinary step, whose own mark counts and whose pointer `danglingPointers` lists.
  The rule judges the target alone: a step of a subtree whose pointer names a root opens that root, and
  a loop it closes through ownership is one (`treeLoops`).

  A step that owns a subtree opens it whatever its register holds, and the register takes no write on
  any write path — a socket frame, a command, a graft — an echo of its own subtree and the
  clear a create or a revive synthesizes included (`TreeRoom` on its write paths, `withoutOwnedPointers`),
  so no value, stale or late, changes the step's child.

  A pointer a write sends such a step is refused `owns-a-subtree` for that step alone when it would
  have changed the step's register and names another tree than the step's subtree, an empty one
  included (`TreeRoom::refusedPointers`): a frame's whose stamp the join would take, and a server-stamped
  write's — MCP — naming a value the register does not hold (`refusedPointers`). So a pointer the
  register holds under that stamp, one an older stamp loses to, the value the register already holds and
  an echo of the subtree are no refusal, and a retried frame, which the room has joined before, is
  answered as the duplicate it is. The rest of the write applies: the socket acks the refused steps in
  `subgraphAck.refused` (WebSocket surface), MCP `create_node`, `update_nodes` and `import_subgraph` in
  `opensRefused` with `opensError`, dry runs too (`adapters/mcp/README.md`), each in the order the write
  sent them. Each names the step and nothing of its subtree,
  and only a caller who can write the tree is told: every other caller's write meets the write gate first,
  as ever. A socket frame or an MCP call whose whole word was such a pointer lands nothing, takes no seq
  and completes under `owns-a-subtree`, a line and never an Issue; a dry run of one writes nothing and
  completes `ok`; any other write completes as it would without the refused pointer. Every write line but
  a dry run's counts the refused pointers as `refused` (`OBSERVABILITY.md`).

  MCP judges a new pointer's target before it writes anything, on a step that owns no subtree. A pointer
  sent a step that owns one, present or deleted, is judged by the register rule above alone, whatever it
  names: an echo of its own subtree passes and lands nothing, so the create or the import that revives the
  step may carry it, and any other is refused for that step with the rest of the call applied. A pointer
  any other step is sent at a subtree of the caller's whose branch stands is refused whole as
  `opens-a-subtree`, in words that say its owning step opens it and `list_trees` lists the roots a step may
  open; one at a tree that is absent, hidden or someone else's is refused `opens-not-yours`, in one
  sentence for all three.

  So a pointer whose target becomes a subtree reads as leading nowhere from then on, with no rewrite; a
  step comes to own a subtree only while its pointer leads nowhere, and its register is frozen from
  then on; a revive, a replay and a late write from a stale tab or a released client meet the same
  rules; and a fork keeps or clears the register as Runtime says, the copy's pointers judged by the same
  rule and the copy's owning steps opening their copied subtrees.

Derived read models:

- `UnlockRules::derive(nodes|tree, progress) → map<NodeId, NodeState>` where `NodeState ∈
  {locked, available, complete}`. It reads only nodes and prerequisites, so it also runs
  over a graph `SkillTree` would refuse: a prerequisite naming no node locks its dependant, and a
  cycle locks every member. The completed set it is handed is the reader's marks, or for the
  tree's owner `OpenedTrees::followed`.
- `TrunkTree` — elects one trunk parent per node (same-kind parents win, then shallowest, then
  smallest id) and derives branch root, trunk depth, leaf weight, and `EdgeKind ∈ {trunk,
  in_branch, cross_branch}`.

`NodeColor ∈ {terracotta, olive, gold, brick, sky, plum}`.

The server never computes layout and never renders, and a node holds no position: every client lays
the graph out itself. A document or a frame that still carries a node's `position` or `positionAt`
is taken without them, key by key, and is never refused for them.

### Progress

Private, per user, per tree — outside the lattice and outside the op log. A `Progress` holds a
`ProgressMark {status, at, markedAt, outOfOrder}` per node plus the projected `completed` /
`cleared` sets; `record` is the only way in, so the sets cannot drift from the registers.
`ProgressStatus ∈ {none, complete}`; **`none` is a value, not a row delete**, so a clear
converges across devices and a stale mark cannot resurrect it. `markedAt` is the server clock at
the moment the mark was recorded and is the only instant a reader may date a step by; the HLC
beside it orders writes and is never served back as a time.

Compatibility inputs `active` and `inProgress` normalize to `none` in progress and authored seeds.

One status per node is structural. "Complete only when every prerequisite is complete" is
advisory: the mark is recorded either way and the outcome reports `prerequisitesMet` so a surface
can warn. It reads the completed set `UnlockRules::derive` is handed: the caller's marks, or for the
tree's writer `OpenedTrees::followed`. `outOfOrder` is the marker's word that the inversion was
meant; it is part of the status value under the same stamp, so a later mark on the node carries its
own word or none. Only an MCP mark sets it — an `update_nodes` row or an `import_subgraph` progress
row; a socket `progress` frame lands it false. Progress therefore never depends on the tree being a
valid DAG.

## Convergence

All traffic flows through the server: one convergent lattice per tree, with the room as sequencer.
Replicas never merge with each other.

- **LWW register** (`Lww<T>`) — highest HLC wins. HLC text is `physicalMs:counter:actor`; the
  unset sentinel is `0:0:`.
- **Element set** (`ElementSet`) — add-biased: present iff added and no strictly-later remove
  cancelled it. A tie between add and remove favours add.
- **Join** — `LooseGraph::join(GraphState)` folds a partial state entry by entry, field by field.
  Absence at every granularity (missing entry, missing field, unset stamp) means "no information",
  so a join only ever adds. Commutative, associative, idempotent.

### Commands

`Command` is the server-and-agent-side write path (MCP, tending, imports); it rides the same op
log, undo and broadcast machinery, and `TreeRoom::applyCommand` emits its writes as one subgraph.
`CreateNode` and `AnnotateNode` carry the tree a node `opens` as an optional: unset leaves the
pointer, set writes it, and `""` clears it. MCP `create_node` always sets it, `""` when the call
names no tree, so a created node opens the tree its call names and no other, on an id a deleted node
held too; a stored `CreateNode` row without the field decodes as unset. An `import_subgraph` graft
(`graftState`) holds a node it brings back from a delete to the same rule: `opens` left out of the
batch is cleared there, where every other register left out keeps what the node held, and on a node
the tree holds a left-out `opens` stays as it stands. Neither clear reaches a step that owns a subtree,
whose pointer takes no write (Model, Legacy pointers). The activity feed projects
neither the pointer nor `AnnotateNode`.
`TreeRoom::applyCommands` lands several as one frame under one seq and queues them as one `Batch`
op, so the feed tells the whole edit; an empty list mints nothing.

A room never writes the op log itself: each write queues its row (`pendingOps`), and the room's
save — asked for by `RoomRegistry::persist`, the step every write path takes before it answers —
stores the lattice at the head it copied first and appends the rows queued at that copy after
(`RoomRegistry::land`); the ones that landed then leave the queue (`dropLandedOps`). One save of a
room runs at a time, so rows land in seq order, each after the save that covers it. A crash between
the two leaves a lattice at `N` with no row at `N`: the feed misses one deed and the tree nothing. A
row the lattice cannot back cannot be written. An append that fails is logged and never surfaced:
the lattice is durable, so the write answers as applied and the socket still acks; the rows stay
queued for the next save, and `tree_ops` is unique on `(tree_id, op_id)`, so a row that
committed before its connection dropped lands once. Only a room closing — `evict` after its save,
`retire`, shutdown — drops queued rows, and the room's teardown logs
`N op rows for <tree> never landed`.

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
  kind and one brought back is under it. A record never created is not repainted. The frame carries
  a deleted node's colour as that one register, with no life stamp: a replica moves the colour and
  the node stays deleted. An import's re-hue repaints by the same rule (`repaintOf`), and a replica's
  own re-hue arrives as the frame it sent, which the server joins as sent.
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
field including ids and edge endpoints, so a byte sequence Postgres would reject never reaches a
live room. A NUL, which a Postgres text value ends at, is refused the same way with `<field>
contains a NUL character`, so a room never holds text its row would cut short. The MCP surface adds two byte budgets on top: a `get_tree`/`find_nodes` page carrying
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

A title past its cap is refused wherever one is planted or copied: a posted document, a socket frame,
MCP `create_tree` and `update_tree`, and the `title` a fork is asked to carry. `PATCH /v1/trees/{id}`
alone cuts one to the cap, since a rename trims and truncates (`TreeRegistry::titleFrom`). A tree that
already holds a longer title keeps it and reads as it is.

`validate()` judges a single command; `admit()` judges arrivals that mint no command — a posted
document, an MCP graft, a client lattice frame. `admit` returns `Admission{verdict ∈ {tooLarge,
malformed}, reason}`; an HTTP door answers 413 for `tooLarge` and 400 for `malformed`. Caps are
asked against what the graph would **hold** once the arrival lands, joined not estimated.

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
(Model, `readerView`), and its time (`updatedAt`) is the later of the tree's own last edit and the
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

