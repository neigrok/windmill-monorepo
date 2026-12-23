# The roadmap service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Built, and running in production without traffic. It goes live together with gym's and journal's services (§11).
Until then the C++ backend on `main` serves roadmap. The build tree is opened by the step
`rewrite-roadmap-s-backend` of the Windmill tree (`t_9362d9bc883e0a1e`), and each of its nodes lands as one pull
request. The parity survey and the owner's decisions of 2026-12-12 are in the doc
[Roadmap feature parity](https://claude.ai/artifact/XrkQHYADzq8CYsCwArYukP).

**Scope:** `services/roadmap` is a Rust service that owns everything roadmap keeps on a server:
- the roadmap scopes and their sync, on rails of its own, through the sync-server library
  ([sync-server.md](sync-server.md));
- the roadmap MCP endpoint;
- the REST routes and pages roadmap serves;
- the Coach records;
- folders.

**Not here:** What roadmap's records mean and how a device edits them stays in
[roadmap-on-the-engine.md](roadmap-on-the-engine.md): the registry, its rules, gestures and landing.
This document cites it and changes it only where this design burns or adds something (§2). The apps
change in one way: they sync roadmap with this service as a second replica (§10). Their credentials
and every REST call stay as they are.

## §1 Why a rewrite

The C++ roadmap went through several changes of direction, and each one left its machinery behind:
- the socket-era CRDT room now plans MCP writes;
- a legacy command algebra still drives the activity feed;
- two loaders feed one read domain, and they already disagree;
- reminders, adoption and the legacy tables were still built and deployed;
- gallery reads scan every owner's roadmaps under time budgets.

The owner ruled on 2026-12-12:
- rewrite roadmap's backend in Rust and refactor it tightly;
- burn the legacy instead of porting it;
- give roadmap sync rails of its own;
- switch over in one step with downtime, since roadmap has no users besides the owner;
- copy the data from one database to the other.

## §2 Principles

- **P-1 Parity is the wire the current apps speak.** The rewrite answers every request the shipped web
  and iPhone apps make, with the same credentials, and only the sync base URL changes (§10). It does not
  answer what only older builds sent, and legacy is no reason to keep code.
- **P-2 One model.** Engine records decode into one domain model, and every door reads that model:
  MCP, REST, pages and fork. There is one loader, one tree builder and one place for each rule.
- **P-3 Writes are records.** An edit computes the record changes it wants and hands them to admission
  as one server-origin intent. No intermediate CRDT and no second clock exist (sync-server.md R-10).
- **P-4 Read models are projections.** Anything a door lists across owners, such as the gallery, fork
  counts or activity, is a product table that admission writes in the same transaction, or marks
  stale there for a worker to refresh. No door scans roadmaps to answer.
- **P-5 The domain is pure.** The `domain` crate has no dependencies. Every rule, read and edit plan
  is a function over its records and is unit-tested there.

### §2.1 What burns

| C++ today | In the rewrite |
|---|---|
| `TreeRoom`, `LooseGraph`, `Legend`, `Graft`, `Subgraph`, `Crdt.h`, `GraphState`, `VersionVector` | gone: an edit plans record changes directly (§5.4) |
| The `Command` algebra and `CommandJson`, with `RepositionNode`, `TransitiveReduction`, `PruneDangling` and `ReorderKinds` | gone: activity derives typed deeds from record changes (§6.3) |
| `RoadmapRows` beside `PgRoadmapRecords`, and three `TreeData` builders | one decoder into `domain::Account` (§5.2) |
| `SkillTree`, `TrunkTree` (the " · cross-branch" suffix) | gone |
| `NodeQuery`, `Vec2`, `TreeDiagnostics::assess`, `maskedWork`, `forkState`, `admitStampedGuide` | gone (dead today) |
| Reminders: domain, sweep, API, repository, mail and webhook stream | burned (owner, 2026-12-12) |
| `adoption/`, `roadmap_seed_demo`, the tables `trees`, `tree_nodes`, `tree_edges`, `tree_kinds`, `node_progress`, the status shims (`active`, `inProgress`) | burned; the house account's roadmaps arrive by the copy like any other (§9) |
| The 8 retired `/v1/trees*` routes (`/guides` among them) and `/v1/socket`, each answering 410 | burned, and the 410 with them |
| `tree_ops`: legacy verbs, `hlc ''`, a 10 000-row scan | `roadmap.activity`, typed deeds, indexed by `(tree, seq)` (§6.3) |
| Gallery follows: per-owner scans, a 750 ms budget and an in-memory cool-off | `roadmap.listings`, one indexed read (§6.3) |
| `tree_og_images`, `tree_og_videos`, `PUT`/`GET og-image` and `og-video` | burned: no app uploads either; the share page and the gallery use the site's card, and `/og/{id}.png` stays only as a `302` to it for links already shared |
| `kMaxTreeDepth`, `kMaxDepth` and the legacy trigger | one `MAX_DEPTH` in `domain` |
| `RoadmapDoor`'s worker pool and `DoorBusy` | the engine's admission slots (sync-server.md §11) |
| `McpAuth`'s shared token, its `dev` fallback user and the `everything` scope | gone: every MCP request carries a credential (§8.2) |
| Unprefixed MCP tool aliases | gone: tools keep the `roadmap_` names agents use today |

### §2.2 What is new

- **Folders** are in from the first landing (§5.5), per the rulings on node `rule-how-folders-work`
  (tree `t_ddf7bb59673e8e4c`) and the approved Figma flow.
- **The MCP gaps are fixed from the start** (§7.1): protocol version negotiation, an authorised
  session `DELETE`, and output schemas on every tool.
- **Retention runs**, through the library's sweeps (sync-server.md §9.3).
- **Hello names its composition**, `roadmap` (sync-server.md R-9).

## §3 Vocabulary

Roadmap's words are roadmap-on-the-engine.md's: roadmap, subtree, step, edge, kind, mark, pointer,
opening, reach, guide, branch and Coach thread. This document adds:
- **Rails:** a product's own sync deployment, meaning its service, database, composition and replica on
  each device.
- **Credential resolution:** the service asks the C++ backend, which owns sessions, whose a credential
  is (§8.2).
- **Projection:** a product table written in the admitting transaction (sync-server.md §5.3).
- **Copy:** the one-off move of roadmap's data from the C++ database into this service's (§9).

## §4 Structure

```text
services/roadmap/
  crates/
    domain/     records, the account model, rules, reads, edit plans, fork plan, deeds, listings,
                and the ports of the product's own tables
    binding/    the engine binding: registry, record codec, rules, commands, projection
    actions/    one file per operation the doors call, over the engine and the domain's ports
    storage/    the `roadmap` schema: activity, forks and listings, implementing the domain's ports
    mcp/        the tool catalog, the 19 tools, their arguments and error sentences, read shapes, quickstart
    rest/       the REST routes' answers as the apps parse them, which the server ships and the copy compares
    server/     the composition root: config, HTTP routes, pages, the sign-up fork doors, the listing worker
  migrations/   the `roadmap` schema (the `sync` schema is the library's own)
  tools/copy/   the one-off copy from the C++ database (§9)
  tests/api/    functional tests, one crate, laid out as the routes are
  check-dependencies.sh  ARCHITECTURE.md  RUNBOOK.md  Dockerfile  rust-toolchain.toml
```

| Crate | May depend on |
|---|---|
| `domain` | nothing |
| `binding` | `domain`, `sync_core`, `sync_server` |
| `storage` | `domain`, `binding`, `sync_server`, `sync_postgres` |
| `actions` | `domain`, `binding`, `sync_server` |
| `mcp` | `domain`, `actions`, `service_mcp` |
| `rest` | `domain` |
| `server` | every crate above, `service_shell`, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |
| `tools/copy` | `domain`, `binding`, `storage`, `actions`, `mcp`, `rest`, `service_mcp`, `sync_core`, `sync_server`, `sync_postgres` |

`check-dependencies.sh` enforces the table. The domain owns the ports of the product's own tables,
`ActivityRepository`, `ForkRepository` and `ListingRepository`. `storage` implements them, `actions` reads through them,
and `server` wires the two together.

What every product's service has around its product is not roadmap's own: it is `packages/service`
([ARCHITECTURE.md](../../packages/service/ARCHITECTURE.md)), which journal's and gym's services stand on too. Its
`service_mcp` is the MCP protocol (§7.1), and its `service_shell` the credentials (§8.2), the service's own layer (§8.1),
the internal doors every product has (§8.5), the settings, the telemetry, the start and the stop.

## §5 Domain (`domain`)

### §5.1 Records

Each registry type is one record struct with private fields and getters: `Tree`, `Meta`, `Step`,
`Edge`, `Kind`, `Mark`, `Pointer`, `Subtask`, `StepLink`, `StepNote`, `Folder`, `CoachThread`,
`CoachMessage`, `CoachProposal` and `CoachWriteFate`. Every id is a newtype (`TreeId`, `StepId`,
`KindId`, `FolderId`, `ThreadId`, …) that is built only from a value matching its registry pattern.
Statuses, colours, hues, visibilities and marks are enums, and every match on them is exhaustive.

### §5.2 The account model

`Account` holds one account's roadmaps as the engine holds them, decoded once:
- its `tree` and `folder` records;
- each tree's meta, steps, edges and kinds;
- its own overlays.

The binding builds it from the store's typed range reads, in one read snapshot. Everything a door
answers is a read of it:
- **Standing:** which roadmaps stand, their places, paths and depths (D-3).
- **Openings:** subtree, else pointer; loaded, unread, unknown or dangling.
- **Graph:** what a step follows through absent steps (D-5), its state, what it unlocks.
- **Progress:** completed steps in authored order with their dates.
- **Legend:** hue owners, collisions and choices.
- **Search:** ranked as today.
- **Diagnostics and pointer diagnostics:** as today, capped as today.
- **Guides:** the folder's guide first, then the eight nearest non-empty guides, farthest first
  (§5.5).

The shapes and caps of these reads are those roadmap had in C++. They are pinned
by the shared vectors in `packages/api-contract/roadmap/domain`, which this crate claims.

### §5.3 Rules

Roadmap's rules are roadmap-on-the-engine.md §4's:
- reach follows the holder across a branch;
- a step's death or revival rewrites reach;
- a roadmap's death ends its subtrees, its Coach threads and proposals, and the steps elsewhere that
  open it (`openers_deleted`);
- `not-a-root`, `depth-limit`, `step-opens-a-tree`, `step-gone`, `branch-unconfirmed`,
  `owns-a-subtree`, `opens-a-tree`, owner-only overlay types (`forbidden`), clearing `guideInherited`,
  revive on change, and Coach's `turn-final`.

Each rule is a pure function over the records it reads and returns the record changes it appends. The
binding (§6) calls them from the engine's `check`. `MAX_DEPTH` is 8, defined once.

### §5.4 Edit plans

Each MCP write and each REST write is a plan: a pure function from the account model and the tool's
parsed arguments to `Planned`, which holds the record changes by scope, the ids it minted and the
receipt it answers. The plans:
- `update_nodes`, `change_edges`, `create_node`, `add_kind`, `update_kind`, `remove_kind`,
  `import_subgraph`;
- `create_tree`, `create_subtree`, `update_tree`, `delete_tree`, `delete_node`;
- `update_folders`;
- `fork`.

Ids a plan mints derive as today:
- with a `requestId`, `t_` and the first 16 hex characters of `sha256(caller\nrequestId)`;
- without one, random bytes from the engine's `Entropy`, since a call with no `requestId` is not
  deduplicated (engine.md §6.3): a tree's id is the draw's last eight bytes as they come;
- a fork's copies from `sha256(owner\nkey\nsource)`.

A plan never stamps: admission mints every stamp.

A fork is a call of several admits (engine.md §6.3), planned whole by `domain::plans::fork` from one read of its
source:
- **Opening.** It stores the receipt, the copies and the head each source tree was read at, with the head of the
  owner's overlay of each where the owner forks her own and so copies her pointers, and plants the copies' `tree`
  records. A fork is always sent under a request id, since only its stored parts resume it. A read that refuses opens nothing, and a branch that moved or turned unreadable since the read
  is read again, so the only refusal an opening stores is `id-taken`, for a copy id the caller holds in any state.
- **Stages.** Each copy's content, the subtrees' metas deepest first, the owner's pointers, and the root's meta
  last, so nothing of the copy stands until all of it has landed. Each stage plans against the receipt the
  opening stored, never a fresh copy map.
- **A resume never mixes two reads.** A resend reads the source again. Where every head equals the one the receipt
  stored, the read plans that very receipt and the call goes on from what landed. Where any head moved, the call
  kills every copy the opening planted and ends with the stored refusal `source-moved`, worded from the tree that
  moved. It is final and leaves no hidden tree row; the caller may fork again under a new request id.
- **Any workspace edit moves a self-fork's source.** The overlay's head moves on every write to it: a mark, a
  pointer, a subtask, a step link or a step note. So any such edit by the owner ends her cut self-fork with
  `source-moved`, not only a pointer's. That is conservative; a digest of the copied pointers would be precise, and
  is the fix if it is ever met in practice.
- **Stored deaths decide the rest.** Once a part holds those deaths, every later send ends `source-moved` whatever
  its own read plans, so a sleeper past its lease (engine.md §6.3) that wakes after a resend killed the copies
  writes none of them again.
- **A deleted copy ends the fork.** Where the caller deleted a copy before the fork landed, the next stage's scope
  is dead and the call ends with the stored refusal `copy-gone`, worded from the root's copy: final as well.
- **A stored answer that is no fork outcome** is a bug of ours, final as stored: the service reports it once,
  naming the request and the code it stored, and answers it as `fork-failed`.
- **`copy-gone` and `fork-failed` write no deaths**, since the refusal that ends them reaches no builder. They may
  leave the opening's copies alive and hidden: never standing, never listed, and counted toward no cap.

### §5.5 Folders

`folder` is a record in the owner's product scope (`self/roadmap`):
- **Identity.** Minted, in the scope's id space: `f_` and 16 hex characters.
- **Life.** Not revivable, with dead rows kept: a folder's death is final, its dead row keeps no field and
  a revival is refused `id-spent`. Capped at 200 folders a scope.
- **Fields.** `name`, 1 to 200 characters, and `guide`, at most 5 000. The device and MCP trim a name
  before they write it; the registry bounds the raw value.
- **Membership.** `tree.folder` is a nullable `ref<folder>`, and only a root takes one: a folder on a
  subtree is refused `not-a-root`. A `tree.folder` naming a dead or absent folder is admitted.
- **Duplicate names.** Two folders collide when their names are equal after trimming and folding ASCII
  case. MCP refuses a create or rename that collides with an alive folder, and a device refuses it
  before it commits. Admission never refuses a replica's colliding folder, because an offline creation
  always lands. Folders that still meet, from two offline devices or a sign-in, are twins and read as
  one: the first born keeps its name and guide, and a device settles them by moving the others'
  roadmaps in and deleting them.
- **Delete and ungroup** are held deletes: an Undo within the 9-second hold cancels them, and once the
  hold ends they are final.
  - Deleting a folder kills it, its twins and exactly the roadmaps the person saw in it, in one intent.
    A roadmap that another device moved in meanwhile stays, in no folder.
  - Ungroup kills only the folder and its twins. Its roadmaps keep naming it, so they read as in no
    folder.
- **Undo.** The Undo of a create kills the folder it created, and the Undo of a rename or a re-guide
  writes the earlier values back, both through `roadmap.restore`. A filing's Undo writes the roadmap's
  earlier folder back as a new write, since `tree` governs its roadmap and no restore reaches it.
- **Reads.** A roadmap whose folder is gone reads as in no folder. A fork arrives in no folder.
- **Privacy.** Folders and their guides live in the owner's scope, so only the owner and the owner's
  agents ever read them.
- **Over MCP:** `update_folders` (§7.2), and the `folder` argument of `list_trees`, `create_tree` and
  `update_tree`. A row that deletes needs the delete grant.

### §5.6 Coach

The Coach's agent loop runs on the device, which calls models through the AI service. The server
keeps the four Coach records: replica-origin only, `turn-final`, and the cascades on thread, message
and roadmap death. Nothing else of the Coach is a server concern.

## §6 The engine binding (`binding`)

### §6.1 Registry and composition

- **Registry.** Roadmap's rails registry is `packages/api-contract/roadmap/sync/roadmap.registry.json`,
  with its composition `roadmap` (`composition.json`) beside it.
  - Its numbering continues from the shared composition: version 18, minimum 17. Clients gate
    behaviour by version, for example `REVIVAL_VALUES_SCHEMA = 14` in the JS and Swift restore, so a
    fresh numbering would turn those behaviours off. Version 18 adds `roadmap.createRoadmap`, a
    command only the server sends, so a replica at 17 is still accepted.
  - It holds every type and field the current apps use, plus `folder`, `tree.folder`,
    `roadmap.restore` of a folder and `roadmap.createRoadmap`, and nothing retired.
- **Vectors.** Its corpus vectors live under `packages/api-contract/roadmap/sync/corpus/`. They are
  generated by the JS reference's roadmap product, which learns folders in the same landing.
- **The old files.** `packages/api-contract/sync/roadmap.registry.json` and its vectors stay as the
  C++ server claims them until the C++ roadmap is removed (§11 step 9).

### §6.2 Rules and commands

- **Codec.** `RecordCodec` decodes engine `Record`s into domain records and encodes domain changes back
  into deltas. It is the only code that knows both shapes.
- **Rules.** `RoadmapRules` implements the library's `Rules`: `declare` names the effect scopes of
  reach, deaths and openers; `check` calls the domain rules (§5.3).
- **What the account check reads.** No read walks his scope; each is bounded by what the intent ends
  (sync-server.md §6.4):
  - his `tree` records by type, dead ones included, only when a tree dies or the intent writes a tree
    that hangs from a step, since his branches decide the subtrees that die and the root a subtree's
    refusal names. This costs his roadmaps, deleted ones included. A planted subtree is the command's
    write, not the intent's, so the account check of a planting reads none of them; discovery and the
    command have read them already;
  - a lost roadmap's openers: its overlays' pointers by `opens`, and the steps they sit on by id;
  - the Coach rows a death ends: threads and proposals by `treeId`, an ending thread's proposals by
    `threadId`, its messages and their write fates as children. This costs the conversations that end,
    never his Coach history.

  The codec refuses a registry whose `treeId`, `threadId` or `opens` is no ref the store finds records
  by, whose message `threadId` or write fate `messageId` is not its type's parent, or whose link names
  another type than roadmap reads it as naming. Discovery reads the same way, unlocked: the pointers by
  `opens` in his overlays of the roadmaps that stay (`find_own_by_ref`), then, by id in his trees, the steps
  they sit on (`find_own_tree_rows`), so a death costs the pointers that open what it loses and two key
  probes for each roadmap that stays, never every pointer he keeps, and it declares the openers' overlays
  alone.
- **Product commands:** `roadmap.createRoadmap`, `roadmap.createSubtree`, `roadmap.recolourKind`,
  `roadmap.undoCreateRoadmap`, `roadmap.undoCreateSubtree` and `roadmap.redoCreateSubtree`. The capture and
  restore commands are the library's. `roadmap.createRoadmap` is sent by the server alone, for the MCP
  door's `create_tree`: it founds a top-level roadmap in one admit, as `roadmap.createSubtree` plants a
  subtree for the door's `create_subtree` and for replicas.

### §6.3 Projections

`RoadmapProjection` projects each commit purely, and adds its writes to the admission's batch
(sync-server.md §6.4). Activity and forks are projected in the admitting transaction. Listings are
only marked stale there, and a worker refreshes them: what a listing shows spans scopes a commit does
not lock. A mark in `acct:X/overlay/S` moves the progress of S's root without locking the root's branch,
and a fork's death does not carry its meta.
- **`roadmap.activity`** `(tree, seq, gesture, actor, deeds jsonb, at)`, primary key `(tree, seq)`.
  - Deeds are a typed enum derived from the record changes of the commit, such as step added or
    renamed, edge drawn and kind recoloured. Completions are not deeds: marks live in the overlay,
    and the web reads them from the tree.
  - Later intents of one gesture fold into its row, which moves to the latest seq.
  - `GET /v1/trees/{id}/activity` reads one index range. Its wire shape is the one the web renders
    today, and any verb the web no longer renders is dropped.
- **`roadmap.forks`** `(fork, source, owner)`, primary key `fork`, indexed by source and by owner.
  - Projected from a pure `domain::ForkChange` of the committed records: `Came { fork, source }` from
    a meta born with `forkedFrom`, and `Went { fork }` from a tree record's death, which deletes the
    fork's row if it has one.
  - A source's forks are a count of its rows, so no counter drifts. `forkedSources` reads the rows of
    one owner.
- **`roadmap.listings`**, one row per listed root, holding what the gallery shows of it whoever asks.
  - **Fields:** title, `done` and `total` (from the owner's overlay marks), `dominantKind`, forks,
    `updatedAt`, source and reach. `updatedAt` is the later of the root's `editedAt` (the newest `ru`
    of the root's own tree scope, not its subtrees' or overlays') and the latest mark the gallery
    shows of the owner's.
  - **Marked stale** in the admitting transaction, for each tree the commit touched. A mark is
    `Counted` where the tree's own counts may have moved, and `Shown` where only what its listing shows
    did; a stale row keeps the stronger of its marks until a refresh finishes it.
    - `Counted`: its tree scopes, the trees of its overlays and the tree records it changed;
    - `Shown`: the source of a fork that came or went. `Went` reads the source from the row it deletes.
    - An erasure deletes the account's listings and its forks, read through `ForkRepository`, and marks
      each fork's source `Shown`.
  - **Refreshed** by a worker. It claims a stale tree, reads the root's branch and the owner's overlay
    through the store, and calls `domain::Exhibit::new(&Account, root, forks, editedAt)`. The
    `Exhibit` is either the `Listing`, the row written whole, or the reason the root is unlisted,
    which deletes the row. Today's reasons are kept: a subtree, a dead root, the house account's, a
    title that is empty or only whitespace, and a roadmap under three steps. A root the account holds
    no roadmap for is absent, and unlisted for that reason. The worker writes a listing under
    `Store::write(owner)` or the tree's lock, so none is written of an erased account's tree once its
    erasure has closed it (sync-server.md §9.4).
  - **Claimed** longest stale first. A row keeps the version it turned stale at, `stale_since`, through
    every later mark until a refresh finishes it, and the claim takes the lowest. A claim and a refresh
    are versioned saves: one that moved since it was read is refused whole, and the worker reads again.
  - **Cost:** one refresh reads in one repeatable-read snapshot: its row, the epoch, the root's head, what decides
    it and the fork count, never the owner's whole roadmaps. What decides it is read wave by wave as
    `domain::Neighbourhood` asks (`StoredNeighbourhood`), each wave in a fixed number of statements: tree records,
    by id, or for a `Counted` refresh every one he keeps, dead ones included, one small row a tree and never its
    steps; the roadmaps of a wave's present trees together, a statement for their scopes and one for each 128 of
    them (`find_rows_in_scopes`, sync-server.md §6.1); and the trees whose pointers open a wave's trees, by
    `opens` in his overlays (`find_owned_by_ref`), in one. A `Shown` refresh reads the tree, what it opens in turn
    and every tree above. A `Counted` one reads besides each root its counts may reach, the tree's own and that of
    each tree whose pointer opens one it holds, with the trees under each by their records' `parent`, as
    `Account::roots_counting` walks them, and the trees above. So it reads a row for each of his tree records and
    the roadmaps that open or are opened by its tree; its waves follow how far those openings chain, not how many
    roadmaps open it. Its write marks each root a statement of its own. `tests/postgres` pins 14 statements and 17
    rows for an owner of one roadmap, 117 rows beside 100 more that open nothing, and 117 statements and 5,817
    rows where those 100 open it: three reads more, their roadmaps' rows, and a write for each root marked.
  - **Passed up** by the same worker. An opening counts toward its holder, a pointer's as much as a
    subtree's: a mark that completes Q's last step also completes R's step that points at Q. So a
    `Counted` refresh of T marks `Shown` the root of every standing roadmap with an opening of T or of a tree
    under T, hidden ones included, in any state: loaded, unread or dangling, so an opening the change
    itself ended is among them. It marks up the whole chain at once: each root it reaches passes on to
    the roots of every standing roadmap with an opening of that root or of any tree under it
    (`Account::roots_counting`). That can mark a root whose counts did not move, which costs one
    refresh and never a wrong count. A `Counted` refresh does not mark its own tree, and a `Shown`
    refresh passes nothing up.
  - **Read:** the gallery reads one page of the public rows from the index, in `Listing::rank` order
    (forks, then `updatedAt` newest first, then id), with the total `count`. At read time it adds what
    depends on who asks: `mine`, `forked`, and `sourceTitle`, which names a source only while that
    source is an alive public root with a title (`domain::Source`).

`scopes_purged` and `account_erased` delete what each projection keyed by that scope or account.

## §7 MCP (`mcp`)

### §7.1 Protocol

- **Transport.** Streamable HTTP at `/roadmap/mcp`, with JSON-RPC 2.0.
- **Version negotiation.** `initialize` agrees a protocol version: the client's when the service
  supports it, else the newest the service supports; a `protocolVersion` that is not a string is refused
  `-32602`, as C++ refuses it. Requests of every method carry `MCP-Protocol-Version` and are refused `400`
  on an unsupported version, and a version or session header that is empty or not visible ASCII is refused
  `400`, never read as absent. The supported versions are one enum, pinned by a test. On a session the
  header names the version that session agreed, or is absent: another supported version is refused `400`,
  "MCP-Protocol-Version 2025-06-18 is not this session's: it agreed 2025-03-26", on `POST` and `DELETE`.
- **Messages.** A notification or a client's own JSON-RPC response answers `202`. Valid JSON that is not an
  object or an array answers `-32600`, not a parse error. A session negotiated at `2025-03-26` takes
  batches, as that version requires: each element in order, one array of answers, `202` where none asks
  for one, and an `initialize` inside answered `-32600`; under any other version a batch answers `-32600`
  "batches are not supported". A batch holds at most 4 messages (`Endpoint::MAX_BATCH`): a longer one is
  refused `400` whole, before any message runs, `-32600` "a batch holds at most 4 messages, got 5", so
  one POST costs at most 4 reads, which with the layer's 25 a second per address keeps the door pool's
  load bounded. An `initialize` sent as a notification is refused `400` and opens nothing; inside a batch
  it is refused by the same `-32600` error as that batch's element, with a null id, since it names no id to
  answer and JSON-RPC answers an invalid element of a batch in place while the rest run.
- **Sessions.** A session id is issued at `initialize` and bound to the principal, the credential that
  opened it, and keeps its negotiated version. A credential holds at most 100 sessions: past that its own
  idlest session goes, never another's, and past 10 000 in all, the idlest of all; each eviction is
  O(log n) through idle-ordered indexes. `DELETE` ends a session only with that principal's credential:
  another principal's answers `404`, one without `Mcp-Session-Id` answers `400`, and an absent
  credential answers `401`.
- **Origins.** A browser origin the policy refuses answers `403` with C++'s JSON-RPC body,
  `{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"origin not allowed"}}`.
- **Departures kept.** Each tool has its `roadmap_` name alone: C++'s unprefixed aliases are dropped.
  `serverInfo.name` is `windmill-roadmap`, since this endpoint serves roadmap alone, where C++'s
  `windmill` names the combined server. `DELETE` answers `204` where C++ answers `200`.
- **Tools.** Every tool declares an input schema and an output schema, answers `structuredContent`, and
  carries annotations: read-only, destructive, idempotent.
- **Discovery.** `/.well-known/oauth-protected-resource/roadmap/mcp` names the C++ backend as the
  authorization server.

### §7.2 Tools

There are 19 tools, keeping today's names with the `roadmap_` prefix, arguments, limits and receipts.
`requestId` stays optional, as roadmap-on-the-engine.md §7 has it:
- **Read:** `get_nodes`, `list_trees`, `get_tree`, `get_diagnostics`, `get_progress`, `find_nodes`.
- **Write:** `update_nodes`, `change_edges`, `create_tree`, `create_subtree`, `update_tree`,
  `create_node`, `add_kind`, `update_kind`, `import_subgraph`, `update_folders`.
- **Delete:** `delete_tree`, `delete_node`, `remove_kind`.

A read of one tree decides from reads keyed by its id alone, its scope's head and its meta, whether its caller
reads on: a tree closed to him answers `no such tree` as one nobody holds does, after the same two statements,
whatever the owner's account holds. It then loads the roadmaps around the tree, as C++'s `Around::tree` does: the
tree, what its steps open in turn and every roadmap above those, through the listing worker's
`StoredNeighbourhood` in a fixed number of statements a wave, so its cost follows the tree's neighbourhood, not
the account. Only the owner's `get_tree` loads his whole account, since his guides come from every roadmap that
opens the tree, a pointer anywhere in it among them. It and `list_trees` read the whole account
(`StoredAccount::find`), in statements that do not grow with the trees he holds, each tree record once with its
dates.

A page of `get_tree` or `find_nodes` ends at `limit` nodes, or sooner once its nodes pass 4 MiB, whatever fields they
carry: it then says `pageBytes` beside its `nextCursor`. A page holds one node at least, so a long node never stops a
reader.

A grant is `roadmap:read`, `roadmap:write` or `roadmap:delete`, and none implies another. Every write
is a server-origin call (sync-server.md §9.1), deduplicated when it carries a `requestId`, with its
builder reading under the scope lock, so a tool's reads and writes come from one snapshot. That includes `create_subtree`,
whose holder C++ reads in a separate snapshot today.

### §7.3 Errors and limits

- **Error sentences.** A tool error keeps today's sentence shape: `<tool>: <argument|JSON path> <what's
  wrong>, <value given>, <limit or legal set>. <next move>`. It is built in one place
  (`mcp/arguments.rs`) from the values that decided the refusal. Caps count code points, after the UTF-8
  and NUL checks.
- **Limits of a call.** The read limits are today's `ReadShape` values. An endpoint's batch is at most 4 messages and its
  body 1 MiB, many times the longest call an agent writes, and one `import_subgraph` call carries at most 768 KiB of
  description text. What a body takes once it is parsed grows with its values and keys, so a body holds at most 200 000
  marks that open, name or part them (`{`, `[`, `,` and `:` outside strings, `Messages::MOST_MARKS`), counted before it
  is parsed: the densest import a roadmap takes, 10 000 short steps with six fields each, has 140 000. Past the body's
  bytes or marks the answer is `413` with a null-id JSON-RPC error, past the text a tool error, and each names its bound
  and says to send the work in parts.
- **An answer's length.** One call is answered with at most 16 MiB (`ToolAnswer::MOST_BYTES`), more than the longest page
  and within the agents' room at the least a service may hold. Past it the answer is a tool error. A read's says how long
  the answer is, and to ask for fewer `fields` or a smaller `limit` where the tool takes them. A write's change is made
  by then, so its error says so and names the read that shows it.
- **Two tool calls at once,** reads and edits of every account alike, since each loads whole roadmaps, up to some 150 MiB
  for the fullest. The next wait in the package's one line, up to 10 s, and only then answer `busy`: the call did not begin
  and wrote nothing (`ToolLine`, packages/service/ARCHITECTURE.md).
- **A body is read for a caller it knows.** The origin, the credential and the transport's headers are judged from the
  head, and a request they refuse has its body discarded and never held, waited for 5 s at most. An admitted body is
  held in its account's share of the agents' room (§8.1) as it arrives, so an account has 4 requests in hand at once.
  With no room, with those 4 under way or half the room taken by them, or as the service stops, the answer is `503` with
  `Retry-After: 1` and a null-id JSON-RPC error that says which. A body that stops arriving is given up with its
  connection, unanswered, 60 s after the request's head, as every public request is (sync-server.md §8.1).
- **An answer is held until it has left.** In its request's share the body gives way to the answer, counted before it is
  written and held until its last byte is sent or its connection is gone. So an account that reads none of its answers
  is refused past its part, and no one else is. Where there is no room the answer is `503` with `Retry-After: 1`, saying
  whether this account's own unread answers or everyone's fill it, and that what was called has run: the same request
  under its `requestId` and body reads the answer it left. A batch whose answers no room could hold together is refused
  `400`, to be sent as fewer messages.
- **How a call ended** is one word on its line (§12): `ok`; `invalid-arguments` for arguments that no state of a roadmap
  would take, undeclared, missing, too long, too many or of the wrong kind; `refused`, or a rule's own code such as
  `depth-limit`, for a sound call the roadmap turned down; `answer-too-long`; `busy`; `failed`; `not-granted`; `no-such-tool`; and `cut` where its client left before it
  ended.
- **Two admits, not one.** A write lands its tree first, then the caller's own marks and pointers, each
  under its own lock; C++ wrote them together, or not at all. Between the two a reader may see the tree's
  edit without the caller's marks or pointers, never the marks or pointers without the tree. A call
  stopped between them answers so: the roadmap refusing the second admits answers that it wrote the tree
  and not the marks or pointers; a tree the pointers open deleted between them answers the same, naming
  the tree; a call cut off answers `busy` with "may have written the tree". A resend under a `requestId`
  already answered replays that answer, and the send cannot count what landed before it: a deleted tree
  answers as it did, whether the call edits it or its pointers open it, and any other refusal says the
  earlier send may have written the tree, so read it with `get_tree` before a new edit. Only a refusal this
  send counted before any admit landed says nothing was written. A call of one admit whose answer is lost, a
  connection dropped after its commit among them, answers that it may have been written.
- **Each admit decides from what its lock shows.** Every admit pins its own scope at the head the plan
  read, and the plan reads the head of every scope an admit of it can write: the edited tree, the caller's
  account and his overlay of the tree. The first admit pins every other scope the plan read too: each tree
  it opens, through the engine's `readable`, and the caller's account and overlay, which it names as his
  own (`Initial::Scope::own`). A head that moved, or a tree that is no longer readable, declines the first
  admit (`TransientCause::Declined`), and the call plans again on what stands; so a change to his account
  rows between the plan's read and its lock replans an edit that writes only the tree. Each head a builder
  reads and each tree `readable` judges hold to its admission's commit where another may move them:
  a tree the caller only reads, as a reader's pin on the owner's tree, is read again before the commit, and
  the admission made again where it moved; his account, his trees and his overlay of his own tree move only
  under his lock while alive, so they cost no read again, though a dead one, which the sweep may purge, does;
  and a kept admit's trees, which its pointers open, are his. A reader's mark, which judges the owner's tree by who owns it alone,
  lands once while the owner writes the tree. A later admit lands after the first, so it refuses instead,
  stored: under its own lock, on the first send and on a resend alike, every tree its pointers open is still
  readable and its own scope stands where the plan read it, or the call ends there.
  The openers a plan finds by ref in the owner's other overlays are not pinned: a head per scope cannot
  name an overlay that gains one after the read.
- **Three plans at most.** A call whose tree moves under each of its three plans answers `busy`: nothing
  was written, send the same call again.
- **`busy`.** It is also answered when the engine answers `503 unavailable`: "send the same call again". A call
  without a `requestId` that runs several admits may have written some of them, so its `busy` says to read
  the tree before repeating (sync-server.md §9.1). `request-running` answers that another send of the same
  `requestId` is still running and may have written: send it again later with the same `requestId`, and it
  answers what that send wrote.

### §7.4 The transcript

Today's MCP contract is data: `packages/api-contract/roadmap/mcp/transcript.jsonl` holds the world a session
starts from and one line per call, with its arguments and the whole result the server answers. The C++ server
replays it (`WireCorpusTest`), and the Rust service replays it whole, byte for byte, through its own endpoint, edits
and reads (`tests/api/public/mcp_transcript`). C++ still serves the contract, so the transcript does not change until
the cut-over. Where this design changes an answer (output schemas, a refusal's public name, a dry run under a
`requestId`), the service's answer is a line of `service-answers.jsonl` beside it, naming the change by the id the
contract's README gives it, and the review reads that line. A difference that no line names fails the replay, and so
does a tool, an argument or a listed value of the catalogue that no successful step sends. At the cut-over the lines
take their steps' places in the transcript.

The replay runs on the memory store. Every tool's action is written against the engine's `Store`, no tool reads the
product's own tables, and the engine's conformance corpora hold the memory store and PostgreSQL to the same answers;
so it needs no database, and every plain `cargo test` runs it.

## §8 Doors

### §8.1 Sync

`/roadmap/v1/sync/hello`, `push`, `pull` and `live`, served by `sync_http`, so a client's transport
base is `/roadmap`. Caddy sends the service only its own paths, ahead of the backend:
- `/roadmap/v1/*` and `/roadmap/mcp`;
- `/.well-known/oauth-protected-resource/roadmap/mcp`;
- `/v1/trees/*`, `/v1/gallery`, `/t/*`, `/gallery` and `/og/*`.

The web's landing page at `/roadmap/` stays with the static site. Caddy forwards `Cookie` and
`Authorization` untouched, as engine.md §9.1 requires of an edge.

**What the service gives the doors** (sync-server.md §7.5, §8.1):
- **Two pools:** 4 connections for the engine, which makes 4 workers, and 4 for hello and the doors' own
  reads. PostgreSQL allows 100 connections (the compose file sets no other number), 3 of them kept for a
  superuser. In use at most: the C++ backend 20, subscriptions 9 (its pool of 8 and its health check), AI 8,
  analytics 8 (one for each loop that asks the database, and one that reads the backend's). This service
  holds 9: its two pools, and the session that holds its claim on the store (sync-server.md §9.2), which
  no pool lends since the claim lives as long as that session. That is 54 of 97.
- **What they may hold:** 256 MiB (`ROADMAP_DOORS_HELD_MIB`), set by the container's memory, in two rooms.
  - **The agents' room** is a quarter: the bodies of `/roadmap/mcp` and its answers until they are read (§7.3), one
    account's at most 4 and half of it. The exchanges of its calls are counted apart, 4 at once too. So agents can shut out other agents, and never a phone,
    their own account's included.
  - **The doors' room** is the rest: the sync doors' bodies and answers and the REST fork's bodies (§8.3). Three
    quarters hold two of the longest answers, 68 MiB each, at 256 MiB, and one with 28 MiB beside it at 128. A
    setting under 91 leaves it less than one, and the service does not start.
  - **A client's turns on the engine are the same in both**, so an account's phones and agents together hold at most
    half of them.
- **Beside it** the container
  needs room for the answers being made (at worst one of 68 MiB for each worker) and for
  the connections' buffers (128 MiB at worst). With 8 workers the worst of it measured 934 MiB for the whole
  container (sync-server.md §11), with 63 MiB of the 256 not taken, and neither live sockets nor this service's
  own routes in it, so 1 GiB leaves them no room. The host also carries PostgreSQL, the C++ backend, the AI
  service (1 280 MiB) and the others, so a smaller container takes fewer workers, not less room for each. The
  service has 4 workers and a container of 768 MiB; 8 workers do not fit beside the AI service at its limit
  ([RUNBOOK.md](../../services/roadmap/RUNBOOK.md#memory) has the sums and what was measured).
- **The client's address:** `CF-Connecting-IP`. It can be trusted because Caddy refuses whatever does not
  come from Cloudflare (`cloudflare_only`), Cloudflare writes it over a client's own, and only Caddy reaches
  the service's public listener. Each of the three is a condition: a service published any other way names
  its peer instead.
- **What the edge must do for the doors** (sync-server.md §8.1), tried with Caddy 2.11.9 and a plain
  `reverse_proxy`, which is how our Caddyfile proxies every service:
  - **It reads whole heads:** yes. Caddy connects to the service only once it has the whole head, and ended a
    half one after 60 s.
  - **It limits one network's connections:** no. Caddy passes a slow body straight on, and 300 of them from one
    address took 300 of the service's connections. Our Caddyfile limits no client, and Cloudflare buffers a
    body's prefix at most unless its zone is set otherwise, which this repository does not say.
  - **What mends it:** `request_buffers` of a little over 2 MiB in this service's `reverse_proxy`. Caddy then
    connects only once it has the whole body, so a slow one costs Caddy's memory and none of the service's
    connections. The service's block in the Caddyfile sets it.

**The service's own layer** stands in front of every public route, the sync doors among them, as the C++
backend's does today:
- **Rate limit:** 25 requests a second for each client address, in bursts of 50. Past it the answer is `429`
  with `{"code": "rate_limited", "error": "rate limited"}`. A preflight is not counted, nor is a request
  that came through no proxy. It also bounds how often one address has a credential resolved, which a door
  does before the request has a share.
- **CORS:** the app's own origin and those `WINDMILL_ALLOWED_ORIGINS` adds, never a reflected one. Every
  answer carries `Vary: Origin`. One to a listed origin, a `429` among them, also carries
  `Access-Control-Allow-Origin` and `Access-Control-Allow-Credentials: true`. A preflight answers `204` with
  the methods `GET, PUT, PATCH, POST, DELETE, OPTIONS`, the headers `content-type, authorization, sync-schema,
  x-windmill-installation` and a max age of 600 s.
- **MCP's own CORS:** `/roadmap/mcp` keeps a policy of its own, as the C++ backend's MCP does
  (`backend/platform/infra/main.cpp`). To an origin `WINDMILL_MCP_ALLOWED_ORIGINS` lists, or to any where it
  lists `*`, it answers `Access-Control-Allow-Origin` (`*` or that origin), `Access-Control-Expose-Headers:
  Mcp-Session-Id` and `Vary: Origin`, never `Access-Control-Allow-Credentials`: its credentials are tokens,
  not cookies. It answers its own preflight. The layer's own answer there, a `429`, wears this policy too, and the
  layer counts none of its preflights.

### §8.2 Credentials

The service accepts exactly engine.md §9.1's credentials, the `wm_session` cookie and `Authorization:
Bearer`, with its rules on how many a request may send and which combinations answer `401`. The C++
backend owns sessions, so the service resolves each token through it:
- **Resolution.** The service asks `POST /internal/credentials/resolve` on the C++ internal listener about
  each token, naming who asks (the wire is §8.5's): `app` for the sync doors and the REST routes, `mcp` for
  `/roadmap/mcp`.
  - A session token resolves for either audience. The resolve door answers it, but `/roadmap/mcp` admits
    only a credential that carries grants: it reads the `Authorization: Bearer` header alone, never the
    cookie, and answers a session, or a request with only a cookie, `401` with `resource_metadata`, as it
    answers an absent credential. Each `401` says what was sent: no `Authorization`, one sent twice or not
    as `Bearer <token>`, a cookie it does not read, a session, or a token it does not know. A cookie it read would let any page call MCP as its visitor, since a simple
    form POST carries a Lax cookie.
  - A personal MCP key, or an OAuth access token bound to `/roadmap/mcp`, resolves for `mcp` alone and is
    unknown to `app`. So an MCP credential never opens a sync session (engine.md §9.1).
  - The answer names the credential's kind, its id, its account, its grants where the kind carries them, and
    its expiry where it has one.
  - The service caches each answer for `CredentialCache::KEEP` (30 s), keyed by the audience and the token's
    SHA-256, and never serves it past the credential's expiry. A failed resolution is never cached.
  - Credentials and unknown tokens are cached under bounds of their own, 16 384 each, and past its bound the
    oldest answer goes. So a flood of tokens no one holds pushes out only other unknown tokens.
- **Revocation.** Every deletion of a session or MCP credential in the C++ backend, whatever its cause,
  goes through one path:
  1. In one transaction it marks the credential unusable, so resolution answers unknown at once, and
     records durably the revocation it owes the service. It answers the deleting request then.
  2. It calls `POST /internal/credentials/{id}/revoke` on the service, with the id resolution named. The
     service drops every cached answer naming that credential and, for a session, closes its sockets before
     it answers (sync-server.md §8.4). An answer already on its way when the door is called is served to the
     request that asked for it, never cached; the credential was marked unusable before the call, and a live
     socket it opened is closed by the same revocation. The backend retries the owed revocation, across
     restarts, until the service acknowledges it.
  3. It deletes the credential only after that acknowledgement.

  Raising `users.oauth_generation`, which ends every OAuth token of an account at once, is such a deletion
  for each of the account's grants: the transaction that raises it also records a revocation owed for each,
  and the backend calls the revoke door by each grant's id (§8.5) until it is acknowledged, as in step 2.

  So no frame follows a deletion, as engine.md §6.8 requires (engine.md §2.4 Product rails). The door took a
  session's id, `{sid}`, until MCP credentials came through resolution; it takes any credential's id now, the
  platform keeping one id space across kinds.
- **The session's replica.** For engine.md §6.2 step 7, a push answered `200` reports its replica to
  `PUT /internal/sessions/{sid}/replicas/roadmap` (§8.5), off the answer's path: the push hands `(sid, replica)`
  to one reporter task through a bounded queue of 1,024 and answers. A full queue drops the pair and reports the
  drop. The reporter skips a pair it last recorded for that session, remembering at most 10,000 sessions, the
  oldest forgotten first, as the credential cache forgets. A failure is reported and changes no answer.

Before resolution, a request whose credentials break §9.1's rules answers `401`. A request with none is
anonymous and reads what is open to readers.

### §8.3 REST

| Route | Caller today | Notes |
|---|---|---|
| `POST /v1/trees/{id}/fork` | web, iPhone | the fork plan through a server-origin call, sent as `Content-Type: application/json` (`415` `bad-content-type` otherwise; both apps send it); `Idempotency-Key` or `requestId`, one of them required and the two the same where both are sent, the copy's `id` and `title` bound to it (another under the same request is `409` `request-conflict`); answers `201 {"data": {"id"}}`, the copy's id being all either app reads of C++'s `TreeData` |
| `GET /v1/trees/{id}/progress` | web, iPhone | owner's marks or what readers see, with subtree counts |
| `GET /v1/trees/{id}/activity?since&limit` | web | one range read of `roadmap.activity`, `limit ≤ 500` |
| `GET /v1/gallery?limit&cursor` | web | one page of `roadmap.listings` in `Listing::rank` order, `limit ≤ 60`, with the count and the sources' titles; `forkedSources` from `roadmap.forks` for a signed-in caller; `nextCursor` is the last entry's rank, `<forks>.<updatedAt>.<id>`, opaque to the web, and the next page seeks `listings_gallery` past it: a listing that moved up or turned private since never serves twice nor stops the walk, but one whose rank fell during a walk (a fork of it deleted) is served again on a later page, which ranking by a changing count makes inherent; a cursor that is no such rank, or holds a number past a signed 64-bit column, is `400` `bad-cursor`; the count reads `listings_public` alone |

Every route takes the credentials the apps send today, the web's cookie and the iPhone's bearer,
resolved as §8.2 says. A lone credential that names no one reads as anonymous, as C++ reads a lapsed session; the
fork then answers `401`, and credentials that are malformed (two bearers, two `wm_session` cookies, a scheme that is
no bearer) answer `401` saying so. Every refusal answers `{"error": "<a sentence>", "code": "…"}`, a fork's
`not-a-root` with the root and the `parent` it hangs from, and a limit outside its range is refused (`bad-limit`),
never clamped.

The fork alone takes a body, up to 2 MiB, read as `/roadmap/mcp` reads its own (§7.3): the credential is judged first,
and the body is counted in the caller's share of the doors' allowance until it is parsed. A longer one is `413`
`bad-body`, one broken off `400` `bad-body`, and one there is no room for, or that the stop meets, `503` `busy`.

The fork answers each failure as the sign-up plant does (§8.5), by one classification of `ForkFailure`
(`ApiError`'s): `404` `no-source`, the `409`s, `503` `busy`, `500` `internal`. A stored answer that
is no fork outcome is `409` `fork-failed`, logged at error level as `failed`; a missing grant is impossible on a
route that holds every grant, so it is `500` `internal`.

- **Turns.** A fork is the longest engine call there is: a large one runs many admits back to back on one turn of
  the engine's threads. Two rules bound it, both shared with the sign-up plant:
  - At most `max(1, workers / 4)` forks run at once (`CallCeiling`), the REST forks and the plants together. A fork
    past the ceiling answers `503` `busy` before it takes a turn; both apps handle it. The place goes into the
    call's work beside its turns and is given back only when that work ends, so a fork whose caller hung up still
    counts while it runs on.
  - Every engine call takes a turn of its caller's share of the engine's threads (`sync_http::Allowance`, an account's
    `max(1, workers / 2)` turns and 16 exchanges), so one account holds at most half the turns across sync, REST and MCP
    together. The exchanges are the sync doors' for a REST call and the agents' own for an MCP one (§8.1). MCP reads take no engine turn. An MCP edit takes a turn and no
    place under a ceiling: it is one plan's admits, bounded by the 1 MiB body, and one account still
    holds at most half the turns. An account past its 16 exchanges answers `503` `busy`, and an MCP edit past the
    agents' 4 `busy`, "this send wrote nothing".
  - The internal account doors (put, erase) take a turn of the threads but no account's share: the platform calls
    them once per account event, never in a stream. Erasures run under a ceiling of their own (§8.5).
  - A call still holds its turn from its first admit to its last; giving it back between admits is a library change
    still to come.

### §8.4 Pages

`GET /t/{id}` serves the web's `index.html` with the roadmap's share meta (title, step count, reach,
and lineage: the fork count from `roadmap.forks`, and the source as `domain::Source` names it)
spliced between its markers. `og:image` is the site's card. `GET /gallery` is served as today
from `roadmap.listings`, each card showing the site's card. Both read the deployed web root, which is
mounted read-only. `GET /og/{id}.png` answers `302` to the site's card.

The pages read no credential: each answers what anyone with its link reads, the same for every asker. A page made
whole answers `Cache-Control: no-cache`, since its shell names the web's hashed assets, which the next deploy
deletes; a page that went out without its content, and a failure, answer `no-store`; the card's `302` alone may be
kept (`public, max-age=300`). Reach decides whether a roadmap has share meta at all: a tree closed to anyone with
the link, an absent one and an id that is no tree id are answered the shell as it is, `200`, alike, so the owner's
app still opens from it and nothing tells a crawler the roadmap is there. Every spliced value is escaped for where
it lands, text or a quoted attribute. The web root is `WINDMILL_WEB_ROOT`, read as each page is asked, since the
web deploys on its own; the service does not start unless both shells are there with their markers, and the web's
build checks the markers in the shells it ships. A share page is the app's front door, so it opens whenever its
shell can be read: a store that fails its read, or a shell deployed without its markers, is answered the shell as
read, `200` with nothing spliced in, and reported as a fault; so is a gallery shell deployed without its markers.
The gallery is no one's front door, and its empty wall would tell a failed read as nothing listed, so a store that
fails its read answers `503` with `Retry-After: 60` and a notice that the wall didn't load in the empty wall's
place (the shell as read, if it lost its markers too), reported as a fault. Only a shell that cannot be read
answers `500`.

### §8.5 Internal doors

Both services' internal listeners sit on the `internal-doors` network only, and each request carries
the shared secret of the service it calls. This service's is `ROADMAP_INTERNAL_SECRET`, which the C++ backend sends
as `Authorization: Bearer <ROADMAP_INTERNAL_SECRET>` to every door below but `/health`; the service compares it in
constant time, and answers a request without it, or with another, `401` before the door reads it, changing nothing; a path no door has is
behind it too. A body past 2 MiB is refused `413` `bad-body`.
Every failure of a door behind the secret, that `401` included, answers `{"code": "…", "error": "<a sentence>"}`
beside its status. The platform reads `code` only where one status holds several outcomes, the sign-up fork doors'
`409`; everywhere else it reads the status alone and ignores the body. The sentence is for a person reading the
platform's line: a refusal says what was refused, a `503` only that the service is busy and a `500` only that it
failed, never what failed, which the service reports itself.

The C++ backend calls these doors on the roadmap service:

| Door | Does |
|---|---|
| `PUT /internal/accounts/{id}` | `put_account`: the name on sign-up and on rename (sync-server.md §9.4) |
| `DELETE /internal/accounts/{id}` | `erase_account`, idempotent; called inside account deletion before the platform's own rows go |
| `GET /internal/accounts/{id}/footprint` | whether the account holds roadmap data, for the account's footprint |
| `POST /internal/accounts/{id}/fence` | the footprint, the account fenced at the link's order where it holds nothing, for a link that drops it (sync-server.md §9.4) |
| `DELETE /internal/accounts/{id}/fence` | lifts a fence of the link's order or an earlier one, idempotent |
| `POST /internal/signup-forks/describe` | the words the magic-link mail uses for a fork at sign-up |
| `POST /internal/signup-forks` | plants the fork in the account, keyed `signup-<source>`, idempotent |
| `POST /internal/credentials/{id}/revoke` | drops every cached answer naming the credential and, for a session, closes its sockets, then answers `204`; idempotent (§8.2) |

The roadmap service calls these doors on the C++ backend:

| Door | Does |
|---|---|
| `POST /internal/credentials/resolve` | what a token is for the audience that asks: a session, an MCP key or an OAuth token, or unknown (§8.2, below) |
| `PUT /internal/sessions/{sid}/replicas/roadmap` | records the session's roadmap replica (§8.2) |

**The resolve door's wire.** `cpp-doors` builds the C++ side from this text, and
`packages/service/crates/shell/src/credentials/platform.rs` is the services'.
- **Request.** `POST /internal/credentials/resolve` with `Authorization: Bearer <ROADMAP_PLATFORM_SECRET>` and
  `Content-Type: application/json`:

  ```json
  {"token": "<the token as the request carried it>", "audience": "app"}
  ```

  `audience` is `app` for the sync doors and the REST routes, `mcp` for `/roadmap/mcp`.
- **Answers.** `200` with one JSON object, whose `kind` names what the token is:

  | `kind` | Fields | Answered to |
  |---|---|---|
  | `session` | `id`, `account`, `expiresAt` | either audience |
  | `mcpKey` | `id`, `account`, `name`, `grants`, and `expiresAt` where the key expires | `mcp` alone |
  | `oauthToken` | `id`, `account`, `name`, `grants`, and `expiresAt` where the token expires | `mcp` alone |
  | `unknown` | none | either audience: no such token, or one revoked or expired, or an MCP credential asked about for `app` |

  - `id` is the credential's, as `POST /internal/credentials/{id}/revoke` later names it, unique across
    kinds: a session's `sessions.id`, an MCP key's `mcp_keys.id`.
  - An OAuth token's `id` is its grant's, `oauth_grants.id`, a `uuid` column `cpp-resolve` added to the table,
    which is keyed by `(user_id, client_id)`. A token no grant row stands behind, as one issued before grants
    were kept, has no such id and is unknown here, though it still serves C++'s `/mcp`. A token's rotation keeps its grant's row, so the id
    outlives the rotation and one revocation drops every token of the grant. The client's id is no grant's:
    every account that connected that client shares it.
  - An OAuth token is bound to `/roadmap/mcp` as the authorization server binds every audience (RFC 8707): its
    resource is `<WINDMILL_API_URL>/roadmap/mcp`, its scheme and host in any case and a trailing `/` dropped, or that
    URI's bare origin. A token bound to C++'s `/mcp` is unknown here.
  - `account` is the account's id, in engine.md §9.1's form.
  - `name` is what the agent is called: a key's `mcp_keys.name`, a token's client's `oauth_clients.client_name`. It
    is always there, a string, empty where no name was given: an answer for an agent without it is a fault. A tool
    gets it with its caller. A person typed it, so the service writes it in no line, span or report. A renamed key
    shows its old name for up to the 30 s its answer is kept.
  - `expiresAt` is epoch ms. A session always carries it; a key or a token without it does not expire.
  - `grants` lists those of `roadmap:read`, `roadmap:write` and `roadmap:delete` the credential holds (§7.2).
    An account-wide key lists all three. A grant the service does not know grants nothing here.
  - A field the service does not know is ignored, never refused, so the platform can add one first.

  ```json
  {"kind": "session", "id": "s-7f3a", "account": "u-42", "expiresAt": 1798761600000}
  {"kind": "mcpKey", "id": "k-91c0", "account": "u-42", "name": "Big laptop", "grants": ["roadmap:read", "roadmap:write", "roadmap:delete"]}
  {"kind": "oauthToken", "id": "g-1d2e", "account": "u-42", "name": "Claude", "grants": ["roadmap:read"], "expiresAt": 1798761600000}
  {"kind": "unknown"}
  ```
- **Status classes.**
  - `200` with an answer above.
  - Transient: `502`, `503` or `504`, no connection, a body broken off, or no whole answer within the
    deadline. The request answers `503`, nothing is cached, and the next request asks again.
  - A fault: any other status (`401` for a wrong secret, `400` for a malformed request), a `200` whose body is
    none of the answers above, or an MCP kind answered to `app`. The request answers `503` too, nothing is
    cached, and the fault is reported.
- **Deadline.** 2 s for the whole exchange, the body included.
- **A resolution is a use.** A session resolved for `app` rolls forward as the platform's own requests roll it, and
  a resolved key or OAuth grant stamps its last use under its 60 s throttle, so an account active in roadmap alone
  stays signed in, all within the deadline. A session asked about for `mcp` is only read: MCP refuses it.

**The session-replica door's wire.** `cpp-doors` builds the C++ side from this text, and
`packages/service/crates/shell/src/credentials/session_replicas.rs` is the services'.
- **Request.** `PUT /internal/sessions/{sid}/replicas/roadmap` with
  `Authorization: Bearer <ROADMAP_PLATFORM_SECRET>` and `Content-Type: application/json`:

  ```json
  {"replica": "rp_0123456789abcdef0123456789abcdef"}
  ```
- **Answers.** `204` when the replica is recorded, the same replica again included. `404` when the session is
  gone: there is nothing to record, and it is no fault. Anything else, no connection, or no answer within the
  deadline is reported and changes no answer of the push.
- **Deadline.** 2 s for the whole exchange.
- A platform URL that cannot name these doors under it stops the service at its start.

**The account doors' wire.** `cpp-doors` builds the C++ side from this text, and `internal/routes/` is the
service's.
- **Requests.** Each carries `Authorization: Bearer <ROADMAP_INTERNAL_SECRET>`. `{id}` is the account's id in
  engine.md §9.1's form, as resolution names it, percent-encoded as one path segment (`/` as `%2F`):
  - `PUT /internal/accounts/{id}` with `Content-Type: application/json`, on sign-up and on each rename. `order` is
    the name's ordering stamp: a positive integer of at most 2^53 - 1 the platform draws from its sequence
    `roadmap_name_orders` as it owes the name, and sends byte for byte on every attempt. A field the service does
    not know is ignored, so the platform can add one first:

    ```json
    {"name": "John Doe", "order": 7}
    ```
  - `DELETE /internal/accounts/{id}`, with no body, inside the account's deletion before the platform's own rows go.
  - `GET /internal/accounts/{id}/footprint`, for the account's `AccountFootprint::anyData`.
  - `POST /internal/accounts/{id}/fence` with `Content-Type: application/json`, inside the link's locked transaction
    (the link's race, below). `order` is the link's fence order: a positive integer of at most 2^53 - 1 the platform
    draws from its sequence `roadmap_fence_orders` as it owes the link's release, under the account's lock on that
    owing, so each link carries a greater one than every link before it and no two share one. The fence and its
    release carry it byte for byte; a field the service does not know is ignored:

    ```json
    {"order": 12}
    ```
  - `DELETE /internal/accounts/{id}/fence`, with the same body, owed by a link before it asks the fence.
- **Answers.** A success carries what follows; a failure's reason is in the service's line.
  - `PUT`: `204` once the name is kept, the same name again included, and `204` too for a name whose order is below
    the kept one's, which is dropped unwritten: the service keeps the name of the greatest order it was sent.
  - `DELETE`: `204` once no table the service owns, the engine's or roadmap's, holds a row of the account, and
    every live socket of the account is closed (sync-server.md §9.4). An account erased before, or never known,
    answers `204` too, and nothing is written. Another account's rows stay whole: Jane's fork of the account's
    roadmap is hers, and its `source` keeps naming the erased tree, so its lineage reads "from a removed roadmap".
  - `GET`: `200` with `{"holds": true}` while the engine holds anything of the account: a scope it owns, alive or
    dead (a roadmap of its own, or its overlay of another's), a replica or a request. These are what the C++
    backend's own footprint counts of `sync_scopes`, `sync_replicas` and `sync_requests` today, so an account that
    once held a roadmap and deleted it still holds data. `{"holds": false}` for an account only named, never known,
    or erased. A field of the answer the platform does not know is ignored.
  - `POST …/fence`: `200` with `{"holds": …}` as the `GET` answers it, decided in one write under the account's turn
    and key: `{"holds": false}` leaves the account fenced at the link's order, unless it is erased, and
    `{"holds": true}` leaves it open. `409` with `code` `fence-superseded` for an order at or below the one the service
    keeps for the account, whether that fence stands or was released: nothing is written, and the sentence names both
    orders.
  - `DELETE …/fence`: `204` once decided. A fence standing at the release's order or an earlier one is lifted; one
    standing at a later order, a later link's, is left as it stands; the greater order is kept as the account's
    high-water mark. `204` too when no fence stood or the account is erased.
- **Status classes.** These are all; any other status (a `404` of a service without these doors yet, a `405`, a
  `413`, a proxy's `502` or `504`) is a fault.
  - `204` or `200`: done, as above.
  - `400`: an `{id}` that is no account id, a body that is no object with a `name` string and an `order` integer (a
    `PUT`) or with an `order` integer (a fence or its release), an order of 0 or past 2^53 - 1, or a name no store
    keeps (one holding U+0000, or longer than 320 bytes). The platform's to mend: a retry answers the same.
  - `409` `fence-superseded`: a fence whose order a fence or a release of the account met already. The link it was
    asked for is overtaken; a retry of the same order answers the same.
  - `410`: a `PUT` of an erased account, which is named no more. Nothing to retry.
  - `401`: the secret is missing or wrong.
  - Transient: `503`, the store or the engine's threads busy or stopping, as many erasures running as their
    ceiling allows (below), a `PUT` of a fenced account, no connection, or no whole answer within the deadline.
  - A fault: `500`, a store failure a retry may not mend, or any status not named here. It is reported on both
    sides.
- **What the platform does with them.**
  - A `PUT` and a `DELETE` are owed: recorded durably in the transaction that makes them, and called again across
    restarts, from 1 s doubling to at most 5 min, until a `PUT` answers `204` or `410` and a `DELETE` answers `204`.
    A `400` stops the retries and is reported. A `DELETE` is called in a lane of its own, so no `PUT` and no
    revocation waits behind an erasure's 30 s.
  - An account has at most one owed `PUT`: a later name replaces one not yet acknowledged, and a claimed call keeps
    the later name off the wire until the earlier call's deadline plus 10 s. An account's owed `DELETE` replaces its
    owed `PUT`, so no row keeps the name of an erased account.
  - The name the service keeps is the latest the platform owed. The platform never has two names of one account on
    the wire at once, but the service runs a `PUT` to its end whatever its caller does, so an old name still queued
    there past the platform's deadline plus 10 s may land after the new one. Each name the platform owes carries a
    greater `order` than every name owed before it, the replaced one included, and under the account's key the
    service keeps a name only over one of a lower order: the late old name is answered `204` and dropped. A name
    kept before orders existed, or brought by the copy (§9), holds order 0, below every name the platform sends.
  - A sign-in that meets an account whose `DELETE` is owed is refused `503` with `Retry-After: 1` and spends nothing
    it came with: the account holds its address until the service erased it (backend/AUTH.md). So is one whose clock
    read the close as not yet final: a revive reads whether the `DELETE` is owed under the account's row, which every
    owing of one holds, so no account stands whose roadmaps the service was told to erase.
  - A footprint is asked inside the link door's request and never owed. Anything but a `200` fails the link:
    a footprint that did not answer is never read as `{"holds": false}`. A transient answer to a footprint or a fence
    (no answer, or the service's own `503`) answers the link a retryable `503`, its link unspent and nothing
    reported; any other is a failure, reported.
  - The platform owes nothing while `ROADMAP_INTERNAL_URL` and `ROADMAP_INTERNAL_SECRET` are unset: credentials go
    at once and no call is recorded (backend/RUNNING.md §4). Turned on at the cut-over, it covers what changes from
    then: an account named before it owes no `PUT`, so the copy (§9) carries every account's name.
- **The link's race.** A link reads the account it drops empty and then deletes it; with the service holding the
  account's roadmap data, the read and the delete are two services' acts. A push the service admits between them
  lands in an account the link then erases: the device saw it acknowledged, its sign-out resolves acknowledged
  entries (engine.md §7.10), and the creation is gone everywhere, against "sync never drops a person's own
  creation".
  - Both doors that drop an account, the email link (`POST /v1/auth/link`) and the Apple takeover, decide in one
    transaction holding both accounts' rows, the dropped one `FOR UPDATE` and the surviving one `FOR NO KEY UPDATE`:
    they ask the footprint there, and a `{"holds": true}` refuses the link `409`, while a commit moves the doors, ends
    the dropped account's credentials, owes its `DELETE` and drops its row. Two links of one account never
    interleave. Before that, each door may ask `GET …/footprint` unlocked, so a plain refusal keeps the link unspent;
    that pre-check is always a `GET`.
  - The locked ask is `POST /internal/accounts/{id}/fence`: it answers as `GET …/footprint` does and, when the
    account holds nothing, fences it in the same write under the account's gate and key, so a push admitted
    before it is found (`{"holds": true}`, the link refused) and one after it is refused, never both. While the
    fence stands every admission, hello and live upgrade of the account is refused as one being closed is: a push,
    a hello and an upgrade answer `401` with `as: null` and apply nothing, a call answers transient. The device
    keeps the creation unsent with its sender paused (engine.md §7.4) and offers it at sign-out (Keep).
  - The fence is asked once per link: the locked ask, never the unlocked pre-check, which would fence an account the
    link then refuses.
  - The release is owed before the fence is asked. A fence the deadline cut off may still have fenced, and a crash may
    fall between the fence and the link's commit, so a link owes `DELETE /internal/accounts/{id}/fence` (the owed kind
    `release-fence`, in the prompt lane) with the order it draws, due 30 s later, past the link's own deadline, in a
    transaction committed before it asks. The owed release holds the greatest order owed for the account. A release
    of another link held or on its way to the service does not stop the link: its order is lower, so it cannot lift
    this link's fence (ordering, below). Where the account's erasure is owed, no release is owed and no fence asked.
  - The link's commit owes the account's `DELETE`, which replaces its owed name, its plants and its release, and deletes
    the owed release at the version it owed it at: an erasure owed beside a release reopens the race when the release
    lands last. Every owing of an account's release or erasure takes the account's release lock first, so each reads
    what the one before it committed, and no release is ever owed beside an owed erasure. A link that finds the
    erasure owed as it owes its release answers by the rows it locks: the account gone (`401` to a link, `409` to a
    takeover) where an earlier link dropped it, else a retryable `503`, the account being erased.
  - Once the link holds the account's row it reads the release's row before it asks the fence, and again where the
    fence comes back `409` `fence-superseded` (a later link's fence or release reached the service first, so it never
    stood) and where the drop's delete finds it moved. The account's erasure owed in its place (a final close) means
    the account is being erased; a greater order, that a later link took it over; the same order at another version,
    that a sweep claimed it once its hold ran out and its call may have released the fence; the row gone, or made
    again by an earlier link's ending, that the service answered one at this link's order or a later one. Each way
    the link rolls back and answers a retryable `503` worded from how the row moved, naming no order, its link unspent
    (backend/AUTH.md); a link overtaken before it held the row asks the service nothing. A superseded fence over a row
    nobody moved means `roadmap_fence_orders` went back (below), a failure the link reports.
  - Every other ending owes the release again, due at once, as an upsert in a transaction of its own: a refusal, a
    fence that gave no answer, a failure, that busy rollback. The email link is spent in the fold's transaction, so
    each of these leaves it unspent. The device's next authentication resumes the push. A release that reaches the
    service after the erasure is harmless.
  - **Ordering is the guarantee.** Each link draws a greater order than every link before it, and the service keeps
    per account the greatest order a fence or a release brought (`sync.account_fences`), with whether that fence
    stands; both decide under the account's key, in the transaction that reads the order, in one service process or
    several. So whatever the deadline cuts and whatever lands late:
    - a release lifts only a fence of its own order or an earlier one: an earlier link's release that lands after a
      later link's fence leaves it standing, and no push lands before the later link's erasure;
    - a fence lands only above every order kept: one that lands after its own release, or behind a later link,
      fences nothing, so no fence stands with nothing owed to lift it;
    - a link's fence over one an earlier link left standing takes it over at the later order, which that link's
      release lifts.
    The account's erasure deletes the row: its mark refuses every write after it for good, whatever fence or release
    comes late. The platform's `roadmap_fence_orders` never goes back: a restore sets it past the service's
    `max(fence_order)` (backend/RUNNING.md), else every fence is refused `409` until it is.
- **Deadline.** 2 s for a `PUT`, a footprint, a fence or its release, each one row. 30 s for a `DELETE`, whose three
  acts take a transaction a tree. The service runs one erasure of an account at a time: a call the deadline cut off
  runs to its end, and the next call, given a place under the erasure ceiling (below), waits for it outside the
  engine's threads, then finds the account erased and answers `204` at once. No two calls ever hold two of the
  engine's threads for one account. Accounts share 64 such turns by a hash of their id, so a call may also wait out
  another account's erasure that shares its turn.
- **Erasure ceiling.** At most `max(1, workers / 4)` erasures run at once, whatever accounts they erase
  (`CallCeiling`, the type the forks' ceiling is). An erasure takes its place before it waits for its account's
  turn, and past the ceiling answers `503` `busy` at once, which the platform retries. The place is held by the
  erasure's work on the engine's threads, so an erasure the deadline cut off keeps it until it ends. With the
  fork ceiling, no path of the service's own holds every thread, whatever its callers do.

**The revoke door's wire.** `cpp-doors` builds the C++ side from this text, and
`internal/routes/revoke_credential.rs` is the service's.
- **Request.** `POST /internal/credentials/{id}/revoke` with `Authorization: Bearer <ROADMAP_INTERNAL_SECRET>` and
  no body. `{id}` is the credential's as resolution named it, a session's, an MCP key's or an OAuth grant's,
  percent-encoded as one path segment.
- **Answers.** `204` once no cached answer names the credential, so the next request asks the platform again,
  and every live socket a session of that id opened is closed (§8.2). An id that names nothing here answers `204`
  too, so a revocation retried after a lost answer is acknowledged.
- **Status classes.** These are all. `204` acknowledges the revocation, and the platform may then delete the
  credential. `401` is the secret. Any other status, no connection, or no answer within the deadline leaves it owed,
  called again across restarts, from 1 s doubling to at most 5 min, until a `204`.
- **Deadline.** 2 s: the door clears memory alone, waiting at most for a socket's one write already under way.

**The sign-up fork doors' wire.** `cpp-doors` builds the C++ side from this text, and
`internal/routes/signup_forks_describe.rs` and `internal/routes/signup_forks.rs` are the service's. Each failure's
`code` is named beside its status below.
- **Describe.** `POST /internal/signup-forks/describe` with `Authorization: Bearer <ROADMAP_INTERNAL_SECRET>`
  and `Content-Type: application/json`:

  ```json
  {"source": "t_0123456789abcdef"}
  ```

  - `200` with the words the magic-link mail shows, `meta` counting the root's present steps, `1 step` or
    `N steps`:

    ```json
    {"title": "Reading", "meta": "2 steps"}
    ```
  - `404` `no-source` when the source is no open root that stands: absent, private, dead, or a subtree.
  - `400` `invalid` for a body that is no such object or a source that is no tree id; `503` `busy` for a store
    busy for now; `500` `internal` for one that failed.
  - **What the platform does with them.** The C++ backend asks for the magic-link request on a worker of its own (4
    threads, 4 more waiting at most), never on an IO thread, and waits 2 s. Only a `200` with both strings describes the
    fork; `404`, `400`, `503`, `500`, any other status, no connection and no whole answer within the deadline each mean
    no description, logged in one line (`roadmap call=describe-signup-fork answer=<status or fault> outcome=none`), and
    the mail goes plain. Workers too full to take it, or stopping, mean no description at once, in one warning, and so
    does a stop for a request still waiting for a worker. It never fails the request and is never owed.
- **Plant.** `POST /internal/signup-forks` with the same headers:

  ```json
  {"source": "t_0123456789abcdef", "account": "u-42"}
  ```

  The fork is the account's call keyed `signup-<source>`, its copies' ids `sha256(account\nsignup-<source>\nsource)`
  (§5.4), so a plant that ended answers the same again and writes nothing, whatever became of the copy or the
  source since: its stored answer is replayed without reading either.
  - **How it lands.** The service reads the source once and plans the copy from that read. The call's first
    admit checks the read under its lock, stores the receipt with each source tree's head as read, and plants the
    copies' `tree` records; each later admit writes, under its own lock, what one copy still lacks, an intent of at
    most `PUSH_MAX_BYTES` at a time. The copies' content comes first, then the subtrees' metas deepest first, and
    the root's meta last. Until that last admit no copy is listed or opened anywhere, though the account holds the
    copies' `tree` records. The same plant sent again reads the source again: where every head is the one stored,
    it finishes from what landed; where any moved, it ends `source-moved` (below).
  - `200` with the root's copy:

    ```json
    {"tree": "t_014ad5469e7e3a35"}
    ```
  - Refused before anything is written: the account holds nothing of the fork.
    - `404` `no-source`: the account reads no such roadmap: absent, private, dead, or none at all. A root that turned
      unreadable under the first admit's lock is read again, so this too comes from a read.
    - `409` `not-a-root`, or `cap` where a copy would hold more steps, links or kinds than a roadmap may.
    - These are judged from the read and stored nowhere, so a plant again judges the source as it then is.
    - `409` `id-taken`, naming the copy whose id the account already holds, alive or deleted, and saying to send
      the fork under a new request id, since the plant derives it: stored, so the same plant again answers the same.
    - `409` `request-conflict`: `signup-<source>` was sent before with other arguments.
  - `409` `source-moved`: a plant cut short whose source changed before it was sent again. The resend killed every
    copy the plant had planted, so the account holds none; stored, so the same plant again answers the same. The
    sentence names the tree that moved.
  - `409` `copy-gone`: a plant cut short whose copy the account deleted before it was sent again. Nothing more of
    the fork lands; stored, so the same plant again answers the same. The sentence names the root's copy.
  - `409` `fork-failed`: the plant stored an answer that is no plant outcome, such as a later admit the rules
    refuse, whose root's meta never lands, so no copy stands. A bug of ours, reported once as an error naming the
    request and the code it stored, never its values; final, since a stored answer never changes.
  - A missing grant is impossible, since the plant always holds the write grant: it is `500` `internal`, reported.
  - The plant answers each failure by the classification the REST fork answers it by (§8.3), and draws on
    the same fork ceiling and the new account's share of the engine's turns; past the ceiling it answers `503` `busy`.
    The place and the turns are held by the call's work, not by the request, so a plant the deadline cut short
    still counts against the ceiling until its call ends.
  - `503` `busy`: the engine took no more work; the source moved under each of `ForkTree::ATTEMPTS` reads; or
    the same plant is still running, one the platform's deadline cut short among them. A later admit that fails
    leaves its request running until the request's lease passes, 60 s (`REQUEST_LEASE_MS`, engine.md §6.3), as
    does a plant whose service stopped under it. Until then the same plant sent again answers `503` `busy`; once
    the lease passes, it goes on from what landed or ends `source-moved`.
  - `400` `invalid` for a body that is no such object, a source that is no tree id, or an account id the engine
    takes none of. An account id the door took that the engine then refuses is `500` `internal`, reported.
  - `409` `too-large` should never be answered, since no admit outgrows `PUSH_MAX_BYTES`; it is typed all the
    same. `500` `internal` stays owed only for a failure that stores nothing, reported: a store fault, or a call
    the engine left unrecorded.
- **Status classes.** `200` (the receipt) and the refusals (`404`, `409`, `400`) end a plant. `503`, `500`, any
  status not named here, no connection and no whole answer within the deadline leave it owed.
- **What the platform does with them.** The platform owns the plant's retry, as it owns a `PUT`'s.
  - Owed in the transaction that hands a fork-carrying sign-in its session: the link's, the code's, or an Apple
    sign-in's that spends a code. A new account's or a standing one's, as the inline plant before the service planted
    for both. The row is `plant-signup-fork`, its target `<account>/<source>` and its body the request above, sent
    byte for byte on every attempt. One plant an account and source, so a resend or a second follow owes nothing new.
  - Owed held by its sign-in, for the plant's lease (its deadline plus 10 s). The sign-in's answer then makes the
    call once itself, as the sweep makes every attempt: claim, call, finish. A `200` ends the row and the answer names
    the copy (`forkedTree`, backend/AUTH.md). Anything else answers a plain sign-in, the row ended or left owed by the
    status classes above; a copy still owed arrives by sync once the plant lands.
  - A `409` ends the plant logged at its code's level: `fork-failed` as an error, a bug of ours; `source-moved` and
    `copy-gone` as warnings, since the person gets no copy; the rest as info.
  - No two callers make one plant at once, and each claim is what refuses the other. The sign-in claims in one write
    that lands only while the row is at version 0: every claim moves the version on, and owing the plant again leaves
    the row as it is. The sweep claims a row over the version it read, which any claim since has moved, and reads a
    row only once a claim's lease ends.
  - After that, called again across restarts, from 1 s doubling to at most 5 min, until it ends, in a lane of its own,
    so no `PUT`, revocation or erasure waits behind a plant's 5 s.
  - No order with the account's `PUT` is needed: the plant takes any account id and reads no name. The account's
    owed `DELETE` drops its owed plants in its own transaction, and a plant that lands after the erasure writes
    nothing, since every write of an erased account is refused (sync-server.md §9.4).
- **Deadline.** The sign-in's request waits on the plant 5 s at most, and no IO thread waits on it: the C++ backend
  makes it on a pool of its own (4 threads, 16 more waiting at most) and answers the sign-in when the attempt ends or
  the 5 s pass, whichever is first. A pool too full to take it answers a plain sign-in at once, the plant left to the
  sweep. A stop answers every sign-in still waiting plain, before the server stops its loops, and leaves its plant owed.
  A plant the deadline cut short runs on to its end on the engine's threads, holding its place under the fork ceiling;
  the same plant sent again answers `503` `busy` while it runs, then what it stored.
- **Rollback.** An image before this plant neither knows its kind nor drops owed plants at an erasure, and with the
  service configured it plants through its own `ForkSignup` into the store the service replaced, so the cut-over moves
  the deploy's image floor to the plant's merge (backend/RUNNING.md §4).

## §9 The copy

`tools/copy` moves roadmap's data from the C++ database into the service's, once, at the cut-over:
1. **Refuse** unless the target's `sync` schema holds no scope and roadmap's own tables no row, read in a snapshot
   that closes before the source is read.
2. **Read** the source in one `REPEATABLE READ` snapshot:
   - every roadmap scope (`acct:*/roadmap`, `tree:*` and the overlays of roadmap trees), with its stored digest,
     counters, `open` and death;
   - each type's rows from its typed table, rebuilt as the C++ `feed` returns them;
   - `sync_spent`, the step-note revisions, `tree_ops`;
   - the owners' names;
   - and, from a directory, the C++ server's answers its generator captured: each alive tree's `get_tree` pages
     and activity, each owner's `list_trees`, and the gallery as each account and nobody saw it.
3. **Prove the rebuild.** Each scope's digest, recomputed from the rebuilt rows, MUST equal the digest
   the C++ server stored, or the copy stops and names the scope.
4. **Map** each row into the rails registry: a field it retires dropped, any other field it does not declare
   refused, `seq`, `rc` and `ru` kept, the digest recomputed. Ids are kept, so links, MCP clients and notes still
   resolve. The C++ server kept no time of a replaced step note, so each revision counts as replaced at the copy's.
5. **Write** in one transaction, opened only now: the engine's part through `sync_postgres::import`
   (sync-server.md §9.6), which refuses a store it finds a scope in under its exclusive claim, under a fresh epoch;
   then the product's tables through `storage`'s repositories, as the imported roadmaps project them:
   - `tree_ops` become activity rows, read as leniently as the C++ server read them: a row it skipped (a colour or
     hue off the palette, in a batch's member too) is skipped and counted by reason, a missing label reads empty,
     a burned verb or an unset kind description tells nothing, an unknown verb stops the copy;
   - `roadmap.forks` is built from the metas, and each root the gallery lists gets its listing written, with no
     refresh queued.

   No replica, result or request is copied: the devices start new replicas.
6. **Verify,** in the same transaction, against the source and the C++ server's answers, never against what the
   copy made of them:
   - `sync-digest audit` is clean, its first findings named by scope, type, id and rule;
   - every head, row, spent id and revision equals the C++ server's: each row its rebuilt row less retired fields,
     each head the C++ columns (digest, counters, `open`, owner, seq, state and death), each count by type;
   - every account's name equals the source's;
   - roadmap's own tables equal an expectation built apart: activity from `tree_ops` through a verb table, forks
     from the metas, listings from the C++ `list_trees` and the forks, each dominant kind by the tie rule;
   - the service's own reads equal the C++ answers: `get_tree` page by page and `list_trees` through the read
     actions and the MCP tools, the gallery walked page by page through `ReadGallery`, and each tree's activity
     through `ReadActivity` as its owner reads it. The C++ feed still shows the verbs the service burned
     (`rerouted`, `tidied`, `reordered-kinds`) and the ` · cross-branch` suffix; those events are left out and the
     suffix cut before the feeds are compared. Where a C++ answer
     breaks the C++ server's own rule (its `list_trees` breaks a dominant-kind tie without the links), the
     departure is accepted only where its other answers show it, and the report names it. Each read needs an
     answer for every key it holds and none other (each alive tree, each owner of one, the gallery for nobody and
     for each owner), and a read that compared no answer stops the copy.
7. **Commit,** or roll back when rehearsing.

It runs as a CI workflow, the only route to production, and its report is encrypted to the ops key,
because the repository's logs are public.

## §10 Clients

Each app runs one replica for each product, with its own store, server base (`/roadmap`, `/gym`, `/journal`) and live
socket. All send the same session credential.
- **Sign-in is one act.** Every store says what signed-out work it holds, the person answers once, and only then does any
  store bind. A Cancel leaves all of them as they were. Sign-out and an account switch drive all of them.
- **Stores start empty.** The release that brings them carries nothing over from the store before it: it deletes that store
  and pulls everything from the services.
- **Android** is not built. Its code stays in the tree, to be rebuilt after the iPhone release.

## §11 The switch

Roadmap, [gym](gym-service.md) and [journal](journal-service.md) leave the C++ server together, in one downtime (the owner,
2026-12-23). No old app is served, and there is no way back: a fault is mended forward.

The branch `rust-services` holds the end state: the three services, a C++ backend that is the platform alone (accounts,
sign-in, OAuth, agent keys, events, mail), and the clients of §10. `main` serves production until the day.

1. **Sync the devices.** The owner opens every device, signed in, and lets it send. What stays unsent, or was written signed
   out, is lost.
2. **Stop** the C++ server and dump its database.
3. **Copy** the three products into their services' databases (§9 here and in the other two), from that dump and a scratch
   C++ server over it. Counts and digests are compared before anything is committed.
4. **Release.** Merge the branch: the backend, the services, their routes and the web go out, then the iPhone build. Agents
   connect again, at `/roadmap/mcp` and `/gym/mcp`.
5. **Check.** The owner opens roadmaps, workouts and pages on web and iPhone.
6. **After.** The old tables are dropped once the copy has been checked. The dump goes after a week, so that an account
   erased later does not live on in it.

## §12 Observability

- **Library telemetry.** `sync.*` spans and metrics, as sync-server.md §10.
- **Roadmap operations.** `roadmap.mcp.<tool>`, `roadmap.rest.<route>`, `roadmap.page.<page>` and
  `roadmap.internal.<door>`, each with its outcome code and duration.
- **Privacy.** No roadmap text, title, guide, note or Coach content is a field of any span, log or
  Sentry event. A test inserts synthetic identifying text and scans every captured line.

## §13 Testing

- **`domain`.** Unit tests, and the shared read vectors (`packages/api-contract/roadmap/domain`).
- **`binding`.** The rails corpus (§6.1) through `sync_conformance`, over both stores, and the
  differential fuzz against the JS reference's roadmap product.
- **`mcp`.** The protocol, and the error contract: every refusal's sentence is pinned once, by a step of the
  transcript or by a test beside the sentence.
- **`tests/api`.** One functional crate laid out as the routes are: sync through HTTP and the socket,
  each REST route, the pages and the internal doors, on a real PostgreSQL, happy paths only; and the MCP
  transcript, whole, on the memory store (§7.4).
- **The copy.** It runs against a dump of synthetic accounts taken from a C++ server seeded through
  its own doors, legacy `tree_ops` and the adopted demo included, beside that server's own answers to
  `get_tree`, `list_trees`, activity and the gallery (`tools/copy/fixture/generate.py`). Its tests stop it on an
  edited answer, a tampered row and a death the target re-dates, each leaving the target empty.

## §14 Rulings

- **R-1 Burn, don't port.** §2.1 lists what goes. Nothing on it comes back without a caller in a
  shipped app.
- **R-2 A rails registry continuing the numbering.** The rails registry starts at version 17, minimum
  17, and version 18 adds the server's `roadmap.createRoadmap`.
- **R-3 Projections over scans.** Gallery, fork counts and activity are tables written by admission.
- **R-4 Per-tree OG media burned.** No app uploads it. The share page uses the site's card.
- **R-5 Credentials resolved by the platform.** The service accepts the platform's own credentials and
  resolves them through the C++ backend, with a short cache that revocation clears. A session is
  deleted only after the service has acknowledged its revocation. Short-lived passes were rejected: a
  browser on the same origin sends its cookie anyway (engine.md §9.1), the shipped apps call the REST
  routes with their sessions, and a pass outlives a deletion unless the service keeps revocations of
  its own.
- **R-6 One switch for all three products,** with a downtime, and no old app served (the owner, 2026-12-23). It replaces the
  switch of roadmap alone.
- **R-7 An MCP endpoint for each service** until a gateway presents them as one server: `/roadmap/mcp` and `/gym/mcp`.
- **R-8 Data by copy, ids kept.** The copy keeps every id and every row's seq, so a C++ digest proves
  the rebuild before anything is written.
