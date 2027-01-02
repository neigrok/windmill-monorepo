# Products — architecture

What each of our products is, whoever runs it: a crate for each, with its records, values, rules and reads. A product's
service stands on its crate, and so will the phone's app ([android.md](../../docs/foundation/android.md)), so a rule is
written once and both keep it. The repository's layout is in [STRUCTURE.md](../../STRUCTURE.md).

A crate here holds no I/O, reads no clock, zone or random source and knows no engine type: it is given what it needs as a
value. What puts a product on the sync engine, on PostgreSQL or on a screen belongs to who runs it.

| Crate | Its product | Who stands on it |
|---|---|---|
| `product_roadmap` | roadmaps, their steps, what opens and completes them, and every edit of them | [roadmap's service](../../services/roadmap/ARCHITECTURE.md) |
| `product_gym` | routines, movements, workouts, proposals, and what a log says | [gym's service](../../services/gym/ARCHITECTURE.md) |
| `product_journal` | a journal's day, its page and the first run | [journal's service](../../services/journal/ARCHITECTURE.md) |

Beside them stands `product_vectors`, which is no product: it puts the contract's shared cases to them ([below](#product_vectors)).

## `product_roadmap`

Specified in [roadmap-service.md](../../docs/foundation/roadmap-service.md) §5, whose sections this part cites. It runs no
future: its repository ports return the standard library's futures, which the service's `storage` implements.
Outside its tests it depends only on `sha2`, a pure hash with no I/O.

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
  `KindLabel`, `KindDescription`, `TreeTitle`, `GuideText` (blank reads as cleared), `AgentLabel`, and `Links`, which also
  says which urls a person is shown and how added links join the held ones.
- **Addresses** (`addresses.rs`): `AppOrigin`, the app's origin and the addresses on it that
  `packages/api-contract/roadmap-addresses.json` holds: a tree and a step, the owner's in the app and anyone else's
  on its share page, encoded as the web's router decodes them; `product_vectors` claims the file. MCP's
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
- **Folders** (`folders.rs`): `Folder`; `FolderName`, the name as written with its `NameKey` (`values.rs`: trimmed of
  JavaScript's blanks, ASCII case folded, and what an agent's kinds are matched by too); `SentFolderName`, a sent name
  trimmed and bounded, the only name a plan takes, which refuses itself when it collides with another folder; and
  `Folders`, every folder held with each alive twin read as the first born, its `group` (the eldest and its twins),
  its count against `MAX_FOLDERS`, and `with_writes`, the folders after a gesture, twinned again only when the gesture
  writes a folder.
- **Coach** (`coach.rs`): `CoachThread`, `CoachMessage`, `CoachProposal` and `CoachWriteFate`, and `Coach`, which
  groups them once by what names them: a conversation's messages and proposals, a message's write fates, and the
  conversations and proposals about a roadmap.
- **Roadmap** (`roadmap.rs`): one tree's records, knowing its tree, with steps and kinds in authored order
  (`ord`, birth, id), and its capacities. `with_changes` answers the roadmap with the changes said of it applied,
  so a rule that runs later in a commit reads what earlier ones appended; `with_writes` answers it with the
  writes said of it landed, touching only the records written. Its `Steps` (`steps.rs`) keep the order and each
  step's place in it, and a step that is written takes its place without the others being sorted again.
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
  feed's `since` and `limit`, and `ActivityEvent`, a row told to a `Reader` by the roadmap as it stands now: each deed in its
  own sentence, several of one verb counted and one step changed in several ways named once, and the agent that did it named to the row's actor alone), `guides`, `legend` (with the hue a roadmap wears most), `search` (by a `LetterFolding`: the server's folds ASCII
  letters, Coach's on a device every letter) and
  `diagnostics` (a roadmap's `GraphFaults`, the cycles and broken edges a write can bring in, inside its
  `Diagnostics`, and its pointers'). Their results, caps and orders are those
  roadmap had in C++; each cap is a constant of the type whose rule it bounds. `head`'s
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
  none where that reader may not read it or it does not stand. `effects` tells before an act what it would do: whether
  steps are all that a roadmap starts with, what follows them, what a new step waits for, and where steps brought in land.
- **Written plans** (`written_plan/`): a copied text or a file read as steps by the grammar every client keeps, which
  cannot fail: `WrittenPlan` is the reading, `Planting` a roadmap of its own, `Graft` the steps as they go into one that
  stands, and `Placement` the order they are written in. The device's crates ask it; no service does.
- **Agents** (`agents/`): who asks an account for steps, what of its work they could start on, and who took what
  ([roadmap-agents.md](../../docs/foundation/roadmap-agents.md)).
  `agent.rs` holds `ServedKinds`, one folder and the 1 to 6 kinds served in it by name; `SentAgent`, an agent as its runner
  sends it; `Agent`, the versioned entity: that, since when it runs and until when its lease lasts; and `AccountAgents`,
  which takes one request against all of an account's agents: an `AskedAgent`, made or renewed, with the longest silent it
  replaces where 50 stand, or an `AgentRefusal`. `AskedAgent::may_take_over` says from whom it may take a step still held:
  one it replaces, or one whose lease has ended, once it has itself asked for 5 minutes. `standings.rs` holds
  `StepStandings`, which reads the graph and the legend of every standing roadmap once, answers a step's `StepStanding`
  to an agent, the first of its six that holds, and lists the `workable` steps of the folder in order. It knows no agent
  and no hold.
  `assignments.rs` holds `Assignment`, that an agent took a step, which never changes, and `AccountAssignments`, which
  answers the agent that asked: the `AgentSteps` it holds, a first free one among them where it is ready and has none to
  work, and the `VersionedBatch` that saves it all.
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
  `Caller` (account, grants and the agent that calls for it, if one does) and the parsed arguments to a `Planned`: the `Writes` by scope and the tool's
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
  records it touched, and the `ActivityRow` a later intent of the same gesture and the same agent folds into. A row is told by its first
  deed, so a changed title, guide or description comes before all others.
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
- **Commit** (`commit.rs`): `Commit`, one admission as the read models read it, built whole: its actor, the agent
  they worked through, gesture and time, the tree records it touched, each `TouchedRoadmap` (meta, steps, kinds and edges, at the latest seq it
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
  marks. `VersionedBatch` adds the agents a request saves or replaces, the assignments it makes or ends, and the refreshes
  a worker saves or deletes, each at the version it was loaded at.
- **Repositories** (`repositories.rs`): the ports of the product's own tables, one per table, each generic over the handle it
  reads through (the admitting transaction's storage or a snapshot), and `BatchWriter`: `write` takes a `Batch`
  and fails only by a fault, `save` takes a `VersionedBatch` and refuses it whole with an `OptimisticLockingError`
  when an agent, an assignment or a refresh moved since it was loaded, a step was taken meanwhile, or no place is left
  for a new agent.
- **Reachability** (`reachability.rs`): the bit sets, strongly connected components and reachability the
  graph and the account's loops read through.
- **Errors** (`errors.rs`): every refusal of the crate (`IdError`, `RoadmapError`, `AccountError`,
  `FolderError`, `CoachError`, `ActivityError`, `TextError`, `LinksError`, and `PlanError`, what a plan refuses),
  and `Refusal`, one variant per decision a rule answers, each
  with its product code, worded from the values that decided it.

## `product_gym`

Specified in [gym-service.md](../../docs/foundation/gym-service.md) §5. It names no register stamp. Outside its tests it depends only on `unicode-normalization`, by which a name or a note is
composed before it is kept, as every client composes it, and by which names are put in order.

- **Records** (`workout.rs`, `routine.rs`, `movement.rs`, `proposal.rs`, `note.rs`, `body.rs`, `coach.rs`,
  `plan.rs`): each with private fields, getters, and `with_*` methods for what may change. `LoggedWorkout` is a
  workout with every set logged into it, and the one place its last activity, a stale close and "over" are decided,
  so a pull and a read answer the same. Its sets stand in the order they were done, those of one instant by their
  ids, and every read takes them so. A `LoggedSet` is a set as the log counts it and has no note to ask for. What was
  noted beside it is a `NotedSet`, which whoever logs a set sends and whoever is shown one reads, and a `NotedWorkout`
  is a workout with those. `Span` is the time a workout took and holds the overlap rule. `Diff` is what a
  proposal changes line by line, built from two documents, and the one place its document and change count are read
  back. `Proposal<I>` is what a routine's proposal and a workout's share: its diff, its source, the revision it was
  made over and its state, with the one ladder from pending to applied, dismissed or superseded.
- **The plan of an open workout** (`plan_edit.rs`): `PlanRevision` takes a lifter's `PlanEdit`s one after another and
  answers the plan they make, or the first rule one breaks. A line no edit touched stands as it was frozen.
  `PlanEdit::retargeted` is what leads a line from what it asks to what a form was left asking, its rest included.
- **Values** (`values.rs`, `ids.rs`, `time.rs`): built only within their bounds, each bound a constant of its type.
  A load is the exception: a record may hold one from before today's bounds, so records carry `HeldLoad`, and only
  `HeldLoad::entered` makes the `Load` a write is judged by. `Held` does the same for a message's calls and receipt.
- **The order of names** (`collation.rs`): `CollationKey` puts names in the order every client lists them, by their letters,
  then their accents, then small letters before capitals. A test holds the Unicode version it was checked with.
- **The ladder of a load** (`ladder.rs`): `LoadLadder` is the four steps beside a load on the rack, two down and two up.
- **Movements** (`movement.rs`): `Seeds` comes in as a value; `Movements` resolves an id to a `Movement`, a seed or
  the account's own with its override laid over it.
- **Intent** (`intent.rs`): one intent as the rules read it. `Write<R>` is a record created, changed or ended;
  `Written` names the record beside what its rule asks and the two rows cannot say (who made it, whether a guard
  held, whether its name was written). `Named<R>` is what stands under an id a command names, whoever holds it.
- **Rows** (`rows.rs`): the alive records an intent's rules may read, each found by its id, its parent or a
  reference to it.
- **Rules** (`rules/`): one file for each record. A rule is a function of the rows it judges and answers `Changes` or
  a `Refusal`. `consequences.rs` runs them over an intent: each record in its order, each read as the ones before
  left it. `entered_lines.rs` judges the lines a routine or a plan did not hold before.
- **Commands** (`commands/`): one file for each. A command takes what it names as `Named` and answers `Changes`;
  a start answers which workout it began or joined as well. Those a tool's write makes (`create_routine`, `save_note`,
  `propose_routine`, `propose_workout`, `log_sets` and their like) answer the record to create, or that it stands already.
- **Changes** (`changes.rs`): what a rule or a command decided, in order. Outcomes merge in that order, and the
  binding turns each change into the registers its name says.
- **Refusals** (`errors.rs`): one variant for each decision, worded from the values that made it; `code` is the word
  the wire answers.
- **Reads** (`reads/`): what a person or an agent is told of the log, each from the workouts it is given: the last
  time, a movement's record and progress, a workout's review, the statistics, the log's rows, the history with its
  totals and facets, and the receipt of what a read covered. `Standing` holds the bests of every movement up to a
  point in the log and takes the next workout, so a page of the log is one walk whatever its length. `Prefill` is what the
  next set of a movement starts from, and `PlanChanges` what a workout changed in its plan and whether its routine may
  take it; a phone reads both. `Conversation` is what a question carries of what was said before it.
- **A turn's calls** (`coach_calls.rs`): `TurnCalls` is what Coach did in one turn. It gives a call its place, which its
  record's id is seeded from, records a call within the room of its message, and makes the receipt of them all.

## `product_journal`

Specified in [journal-service.md](../../docs/foundation/journal-service.md) §5.1. Outside its tests it depends only on
`unicode-normalization`.

- **Day** (`day.rs`): one that exists in the Gregorian calendar, from year 1 to 9999, and the month it is in.
- **Clock** (`clock.rs`): an instant the server's wall clock reads, and the month it falls in.
- **Document** (`document.rs`): a page's words and how they arrived, with the one test for writing, over ECMAScript's
  whitespace. `Debug` prints a body's length, and never a word.
- **Page** (`page.rs`): a day with its document and the person's answers on the two scales, where zero is an answer.
  `Page::new` takes the fields as a store holds them and refuses the first that breaks its rule.
- **Quote** (`quote.rs`): words taken from a page, which it finds there again, or says that they are gone. A letter is the
  same however either side composes it, and a quote begins and ends with a whole one. A letter is here a character with the
  accents on it. The iPhone and the web count whole graphemes, which would need tables of their own, so a quote that ended
  before a vowel sign of Bengali or inside a joined emoji would be found here and not there. The service cuts a quote where a
  word ends.
- **First run** (`first_run.rs`): what a journal shows only at its beginning, each `Invitation` pending or retired.
- **Errors** (`errors.rs`): why a text names no day, and the `Violation` of a refused value: its field and the bound that
  refused it, and never the value.

A phone stands on the page, the quote and the first run. The service judges none of them: there a page's text, its ratings
and its older versions are the engine's, and what a page echoes is the service's own.

## `product_vectors`

The shared vectors that a product's rules in Rust answer, as a library, so they run wherever the rules do: in this
workspace's tests, and on a phone's own processor before an upload ([android.md](../../docs/foundation/android.md) §11.1).

- **File** (`file.rs`): `VectorFile`, each file of the contract that a product answers a case of, with its text built in.
  `VectorFile::answer_cases` puts its cases to the product.
- **Verdict** (`verdict.rs`): how many cases of a file were claimed, and each answer that differs. Numbers are compared by
  their value and everything else whole.
- **Gym, journal, roadmap** (`gym/`, `journal/`, `roadmap/`): a file's cases as they are written, the records built from them, and an answer in
  the case's own shape. A case that is not shaped as read, or a read that nobody is named for, is a `CaseError` and never
  a pass.

It is data that no app ships. A service never depends on it, a product cannot (its types would exist twice), and of
`packages/device` only the binding does, behind the feature `probe`.

## Tests

Each rule, command and plan is pinned beside its code. `crates/vectors/tests/claims` holds every answer against its file,
with the number of cases claimed of each, and names every other file of roadmap's corpus a device's, so a case that
nobody claims fails.

- **Roadmap:** every case of the files the
  [corpus README](../api-contract/roadmap/domain/README.md) marks as the server's, each compared whole; the step cases of
  `sync/corpus/derive/slug.json` through `Roadmap::derived_step_id`; every case of `roadmap-link-urls.json` through
  `Links::shown_url` and of `roadmap-addresses.json` through `AppOrigin`; and `BornLegend::genesis` against the
  `DEFAULT_KINDS` of `genesis.js`.
  Beside them, of the devices' files: `effects.json`, and the plans of `api-contract/roadmap/plan` that are read, where
  each test names what it leaves out.
- **Journal:** the 42 cases of [values.json](../api-contract/journal/domain/values.json) on a page and the first run, and
  the 17 of [echo-quotes.json](../api-contract/journal/domain/echo-quotes.json) on a quote. The other 29 values are of
  Talk's mark, a row of a device's store that the engine judges, and the corpus's other files wait by name.
- **Gym:** the server's cases of [training-reads.json](../api-contract/gym/domain/training-reads.json), the ladder of
  [units.json](../api-contract/gym/domain/units.json), and Coach's types against `coach-message.schema.json`. Loads are compared exactly, so a decoder must read a JSON number to the nearest
  `f64`: `serde_json` does so only with its `float_roundtrip` feature. That a door answers the same shape is proven at
  the door.

A product's test depends on no other crate of the repository either: what a service sends of a read is the service's to
prove.

## Dependency rule

| Crate | May depend on |
|---|---|
| `product_roadmap` | `sha2` |
| `product_gym` | `unicode-normalization` |
| `product_journal` | `unicode-normalization` |
| `product_vectors` | any product, `serde`, `serde_json` |

No product names another. `check-dependencies.sh` enforces the table, and fails at a crate it does not name, at any other
dependency on a crate of the repository, a test's included, at a line of `src` that reaches the environment, a
file, a socket, a thread, a process or a clock, and at a comment that breaks the library's one-line rule.

## Checks

`cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, `./check-dependencies.sh` and
`cargo test --locked`, which `.github/workflows/products.yml` runs. A change here also changes what the services are built
from, so their workflows run as well, and Backend CI publishes an image only once all of them pass.
