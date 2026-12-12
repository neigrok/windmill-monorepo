# Roadmap domain corpus

Each JSON file holds `{name,input,expect}` cases, except `rules.json`, the pinned rule book. The web
corpus (`web/test/products/roadmap/domain/corpus.test.js`) claims every file by name and compares
complete outputs. The server's read domain (`backend/products/roadmap/domain/read/`) claims the reads
the table marks as the server's, by JCS, in `backend/test/products/roadmap/domain/read/ReadVectorsTest.cpp`,
which fails on a file it neither claims nor names as a device's. Swift's domain (`apps/ios/Domain/Sources/RoadmapDomain/`)
claims, by JCS, in `apps/ios/Domain/Tests/RoadmapDomainTests/`, the reads' files (`account`, `activity`, `board`, `diagnostics`, `effects`, `graph`,
`guides`, `landing`, `legend`, `pointers`, `progress`, `replica` and `search`), `rules.json`, `values.json`, and every
`*-actions.json` (`roadmaps`, `steps`, `kinds`, `progress`, `workspace`, `landing`, `conversation`, `turn-records` and `apply`), each action case with its records
reversed too, and the scenes of `undo.json` (`UndoTests.swift`). Its `CorpusTests.swift` fails on a file it does not claim.
It names `folders.json`, `folders-actions.json` and `folders-undo.json` and runs none of them while the iPhone does not read or
file folders (dogfood node `folders-on-iphone`); its rule book carries `folder`, `tree.folder` and `folder.name.taken`, so
`rules.json` and `values.json` hold, and it reads `folders-actions.json` only for that rule's violation case.
`carry-actions.json` is the web's alone: only a browser that ran roadmap's old bundle carries anything over
(roadmap-on-the-engine.md §8.2), so Swift and the server name it and run none of it.
The pure reads below take normalized domain records; the actions, `values.json`
and `rules.json` follow [the domain kit](../../../../docs/foundation/domain-kit.md) §15.3 over engine
rows and `../../sync/roadmap.registry.json` (see [Actions](#actions)). No operation reads storage,
time, randomness or localization.

## Pure reads

`RoadmapTree` constructs the supplied normalized tree, nodes and kinds. Trees retain `present`,
`read`, `own` (the tree is in the person's own list), `folder` (the folder a root's record is filed in, null for none),
`updatedAt` (when the server last received any
record of it, or null), `stampedAt` (the time of the newest engine stamp the device holds of it, or null),
immutable `parent`, metadata (`meta: null` where its tree scope holds no meta), every node record including absent ones, every edge's presence, marks and pointers. D-3: a root stands
once its tree scope holds its meta; a loaded root without it (a creation or a fork under way) is hidden,
with every subtree under it, so it has no title, count, list row or address and a pointer at it dangles.
An unread root keeps standing, as nothing is known of it. `born` is an engine stamp string or null; `rc`/`ru`, `recordedAt`/`deviceAt` are
millisecond instants or null. Optional `mark.stamp`, `pointer.setAt` and `node.branchStamp` are
full engine stamps, not instants. A mark is personal progress; authored node `status` never supplies it.

IDs compare as UTF-8 bytes through domain-kit `compareText`; stamps through `Stamp.compare`.
Authored and sibling order is `(ord, born, id)`, missing birth normalized to `Stamp.UNSET`
(zero). Empty order sorts first. Other ties keep authored order unless an operation specifies
ID byte order.

| Operation | Complete result | The server claims it |
| --- | --- | --- |
| `graph` | Present IDs and states in authored order; requested subjects with followed prerequisites, unmet IDs, owed IDs/count and completion-unlocks | yes |
| `account` | Trees by ID with standing, place/path/title, counts, completion and openings; pointer-loop components | yes |
| `progress` | Effective completed IDs and dates under openings, null for an unread/hidden tree | yes |
| `guides` | Nearest eight nonempty guides including own, displayed farthest first, ID byte ties; before them, outside the eight, the guide of the folder the roadmap is in, where it is not empty (`{folder, title, text, own: true}`, `title` its name) | yes |
| `folders` (`folders.json`) | The person's folders that are present and no younger twin, by `name` in byte order, then ID: `{id, name, guide, roadmaps}`, each under its own name and guide, `roadmaps` the roots of `list` in that folder or its twins, in its order. Twins are present folders whose names are one once trimmed as JavaScript trims and ASCII case-folded; the one born first (`born`, then ID) is read for all of them | yes |
| `folderOf` (`folders.json`) | The folder a roadmap that stands is in, null for none: its root's, a subtree's own `folder` never read, while the folder is present, read as the eldest of its twins; a root filed in a deleted folder or one the account does not hold is in none | yes |
| `twins` (`folders.json`) | Each listed folder that has twins, in the order `folders` lists them: `{folder, twins}`, `twins` the younger ones in the order they were born; empty with none | yes |
| `legend` | Authored kind IDs, hue owners and collisions, and the legend shown, which a paste reads over: each hue's owner in the kinds' order, then each hue a present step wears that no kind claims, in the palette's order, with a null id, each with the present steps that wear it (`steps`); the six hues a step may wear, the named kinds of the legend shown in its order, then each hue none of them has, in the palette's order, with a null id (`choices`); the hue a kind added takes, the first of the palette no entry has, null once all six are had (`free`); the entries present steps wear, none where they wear fewer than two hues (`filters`); and the present kinds whose hue no present step wears, which may be removed, in the kinds' order (`removable`) | yes |
| `search` | MCP node IDs, with independent kind/color filters and relevance order | yes |
| `board` | Overall progress, query facts, three columns, folding and structured card reasons; and, for the step a query reveals, each part of it that alone hides the step, as it reads cleared (`revealing`: `{kinds?: [], search?: "", branch?: null}`, null where it reveals none or the step is not present) | no |
| `diagnostics` | Bounded graph errors and warnings | yes |
| `pointers` | Shortest pointer-loop paths and known dangling targets, with omission counts | yes |
| `landing` | The device's own links (`edges`) whose current followed prerequisites bridge absence | no |
| `activity` | A roadmap's Activity, or one step's History: each present step's creation and completion the copy holds a time for, newest first; null for an unread/hidden tree | no |
| `effects` | What deleting `ids`, resetting one, attaching a roadmap to one or linking one would do: the roadmap's one starting step (`kept`, null unless it has exactly one), a starting step being a present step that follows nothing; the first of them in authored order, where a paste lands (`under`, null where none); for a `graft`, each step it brings in its order, `{key, state}`, in the state it lands in over the roadmap as the graft would leave it, each step no other step of the graft leads to following its `under`, the roadmap's own steps complete as the graph counts them and the graft's by its `done` (`pasted`, null with no `graft`); whether `ids` take every starting step of a roadmap that has any (`takesEveryStart`; false where every step is in a loop); whether `ids` may be deleted (`deletable`), not when empty, naming a step that is not present, or taking every starting step; the present steps outside `ids` that follow one of them, in authored order, a step never its own follower (`follow`); and, for one step: whether Complete and Reset write its mark, not on a step that owns a subtree or holds a pointer, whatever it opens (`marks`, null otherwise); those of them Up next, which a Reset returns to Locked, where the graph counts it complete by a mark its tree counts (none on a step that owns a subtree or opens a roadmap) (`relocks`); where it holds a complete mark the graph does not count, because it opens or owns a roadmap that is not complete, the steps it alone would open, which stand Locked while the mark is set aside (`setAside`, null otherwise); where `attach` names a roadmap attached to it and it holds a complete mark, what the attach returns from Up next to Locked: those of its followers Up next where the roadmap is not complete and the graph counts the step complete now, else none (`attachRelocks`, null otherwise); and the present steps a new link of it would close a loop with (`loops`, also for one step the roadmap does not hold yet where `links` are given, null otherwise): `requires`, the steps it may not come to follow, itself and every step reached onward from the steps it opens, and `opens`, the steps it may not come to lead to, itself and every step reached back from the steps it requires, each in authored order, over live links through absent steps and never through the step itself; the steps it requires and opens are `links`' where given, a draft's sides, else as stored; and, where `links` are given, where the one step lands once the draft is written (`lands`, `{column, unmet}`, null otherwise): `unmet` the steps of `links.requires` the graph does not count complete, in the order given, and `column` `done` where the step would stand complete: as the graph counts it where the draft leaves its roadmap as stored (`links.roadmap` left out), by its own complete mark where the draft opens none (`null`), and, where it opens the roadmap of an id, as the account reads the step once it points there (a pointer at a roadmap that stands, a root or a subtree, follows that roadmap, a loop never completes, and a pointer at a hidden roadmap dangles and leaves the step its mark), never over a standalone graph, which resolves no opening; else `locked` while `unmet` holds a step, else `upNext` | no |
| `roadmap` (`replica.json`) | One roadmap's records as a replica holds them, as the normalized tree; `read` says every scope's first pull has ended, `made` that the device holds its `made:<T>` row | no |
| `openings` (`replica.json`) | One tree's openings as `account` reads them, without reading every tree, with what a read elsewhere tells (`told`) | no |
| `progress` (`replica.json`) | `progress` with what a read elsewhere tells (`told`) | no |
| `list` (`replica.json`) | The person's own roots that stand, newest first by `updatedAt`, or by `stampedAt` where no server has received any record of the roadmap, one with neither last, ID byte ties | no |
| `listing` (`replica.json`) | One roadmap that stands, whoever owns it, as a list shows it, null for one that does not stand: `{id, title, counts, updatedAt, hue}`, `hue` the hue most of its present steps wear as the server's `GET /v1/trees` names it (`dominantKind`), a tie to the hue of the present step of the smallest id, null with no present step or while the device has not read it; `list` rows are the same | no |
| `openable` (`replica.json`) | What a step of the roadmap `tree` may be pointed at: the person's own roadmaps that stand, each root in `list` order followed by the roadmaps under it, depth first, a roadmap's subtrees in the authored order of the steps that own them, a hidden subtree no row; each `{id, title, parent: {tree, step} \| null, depth, counts, loops}`, `title` as `account` locates it, `counts` as `listing` gives them, and `loops` true where a pointer from a step of `tree` would close a loop: `tree` itself and every roadmap it is reached from, every roadmap above it and every roadmap that opens one of those | no |
| `openers` (`replica.json`) | What goes with the roadmap `tree` when it dies: for it and every present roadmap under it, the present steps of the person's other alive roadmaps outside that branch, standing or hidden, whose present pointer opens one of them, `[{tree, steps: [id]}]`, roadmaps in id byte order and steps in authored order; a step that opens a hidden roadmap of the branch counts, and a step that owns a subtree never does, its pointer not being read: exactly what the server deletes (sync corpus, a roadmap's death) | no |

`readRoadmap` (`roadmaps.js`) reads one roadmap from a device's replica: its tree scope's steps and links as
`readTree` reads them, absent ones kept, each step with its `rc`, `ru` and the stamp of the subtree it owns;
its meta with the server's `parent`, `depth`, `reach`, `guideInherited` and `forkedFrom` (the roadmap a fork was copied from, null for
one that is no fork), null where the scope holds none; its kinds; and, from its owner's
overlay, the marks and pointers (a roadmap someone else owns takes no overlay). Its record in the person's
list, where there is one, makes it `own`, says whether it is present, where it sits and the folder it is filed in;
without one the meta says where, and it is filed in none. A roadmap is read once the device holds the server's whole copy of it (`read`: the first pull of every
scope it is read through has ended), or where it holds records of its tree scope and the device made it: it holds the
`made:<T>` row (`made`), or the server has sent none of the records, nor of its overlay (none carries an `ru`). A
roadmap the device made so reads as read while its scopes boot, in whatever order; of any other, a pull under way leaves
it unread, whatever rows it has brought. A device lets every `made:<T>` row go at each account change (the web through its
engine's `dropDeviceRows`, the iPhone through `ForgetMade`), as the account's copy may then be pulled again whole. The Undo of a roadmap's or a subtree's creation keeps its row: the roadmap stays drawn until the server takes it away, and the row keeps it read while a pull under way brings it in. §5 Dates: the server has received a mark once no entry the device queues (held, ready, sent or
acked) still changes its record, and its `recordedAt` is that record's `ru`; a mark an entry still changes is the
device's, with no `recordedAt`. Every mark's `deviceAt` is its stamp's milliseconds. `updatedAt` is the newest `ru` among the
roadmap's record, its tree scope's records and its overlay's. `stampedAt` is the milliseconds of the newest engine stamp
(a record's birth, its life's or a field's) among the same records as the device holds them, null where it holds none.

`FollowGraph` reads every live incoming edge. A present predecessor is a boundary. Any other endpoint
is traversed, including an ID with no node record. Missing records remain diagnosed separately from
known absent nodes. An absent-only cycle adds no phantom prerequisite. An effective self-follow is a
real blocker and cycle. Repeated routes count once; `incoming` retains each immediate edge `[from,to]`
entering the subject that reaches that followed ID, in endpoint byte order. `throughAbsent` says at
least one such route passes a nonpresent endpoint. Lists of prerequisites and owed IDs use authored
order. Owed closure stops at completed prerequisites and excludes the subject, even when the subject
itself was completed out of order. Completion-unlocks excludes the subject and nodes already
complete. Cycles terminate; no graph projection cuts their edges.

Unknown tree IDs and unread trees stay unknown/unread: neither is an empty complete tree or a
known dangling pointer. A known absent/nonstanding target dangles. A pointer opens any roadmap of the account that
stands, a root or a subtree, and any number of steps, in one roadmap or several, may open one roadmap; a step's standing
subtree takes precedence. Unknown/unread branches retain precedence until resolved;
a known invalid/nonstanding branch falls back to the pointer, or to the ordinary mark when no
pointer remains. `pointers` diagnostics retain the stale branch independently of the effective
opening. Hidden subtrees have no address/count/title. A subtree's title is its owning
step's label. Completion is the least fixed point; empty/unread trees are incomplete. Valid and
unknown openings set personal marks aside; dangling pointers retain the mark's meaning.

`told`, which the `openings` and `progress` cases of `replica.json` give, is what a read elsewhere says roadmaps have come
to, `{tree, done, total}`, as a reader's progress answer names the subtrees a roadmap's steps own (`GET
/v1/trees/{id}/progress`, its `subtrees`). A roadmap the device holds no read copy of, unread or not held at all, and not
hidden, counts as it is told and completes once it has steps and every one is done; an opening of it keeps its `unread` or
`unknown` status and carries those counts, and a step it completes is dated by its own complete mark, stamped or not, as
that read dated it, else as any complete opening is. A roadmap the device has read counts from its copy whatever it is told.

`progress` dates an ordinary mark by when the person made it: its device time (`deviceAt`), falling back to the server's
receipt (`recordedAt`) where the mark holds no device time, none or one at the epoch.
A complete opening is dated so: a stored complete mark with a non-UNSET stamp
keeps its date; otherwise the later stamp of target completion and the pointer/branch register
supplies the date. The target's latest mark is selected by full stamp, carrying that mark's date by
the same rule; a pointer/branch stamp carries its own physical milliseconds. Unstamped evidence cannot
supply an effective opening date. With neither source known, the date is null. `account.graph(id)`
passes these effective dates into Board reads. A standalone graph has ordinary mark dates only
and treats supplied opening identities as unresolved, setting their marks aside. `account.graph(id)`
resolves valid and dangling openings.

`activity` is what Activity and a step's History show, read from the device's copy alone (the iPhone's
[Roadmap on iOS](../../../../docs/foundation/roadmap-ios.md) §3, R-11). It reads `account.graph(id)`, so a step that
opens or owns a roadmap is completed as the Board's Done has it. A row is `{kind, step, at}` and says when the person did
it: `created` at the step's `born` stamp's milliseconds, the time of its create on the device that made it, else at its
`rc`, the server's receipt of the create, where the birth holds no time (unset, or at the epoch); `completed` at the date
`progress` gives a completed step, its mark's device time first, none where it gives none. A time the copy does not hold
makes no row. Newest first; at one time a completion before a creation, then the steps in reverse authored order, the
last authored first. With `step` it is that step's rows alone, none for a step that is not present. What the copy does
not keep makes no row: a step's earlier name (a row names its step by id, which a reader shows by its label now), a
removed step and its mark, a mark that was reset, and a step unlocking (R-7).

MCP search uses ASCII case folding and does not trim. It ranks exact ID, ID prefix, label
substring, ID substring, description substring, and keeps authored order within each rank. Board
search trims and uses Unicode lowercase, matches only label or description, and never relevance-ranks.
Board kinds are hues (OR); MCP kind is a present legend ID
and intersects color. Board branch includes that present step, ancestors and descendants; a missing
branch does not filter. Board roadmap order is owed count ascending then unlock count descending;
newest/oldest use the step's creation time (`createdAt`: its `born` stamp's milliseconds, else its `rc`), unknown last.
Done sorts by its effective date (an ordinary mark uses its `deviceAt`, else its `recordedAt`), newest first, unknown
last, and folds above twelve unless expanded. Filters never change states or overall counts.

Legend hue ownership is earliest birth (missing is `Stamp.UNSET`), then ID bytes; display order
is independent.
Diagnostics keep the existing limits: fifty entries per error list, ten named nodes per counted
warning/cycle; pointer paths at most eight and pointer lists at most fifty. Missing raw endpoints,
absent-only cycles and effective cycles are separate facts. No cap is a truncation of the graph used
for state or completion. Diagnostic hue order is terracotta, olive, gold, brick, sky, plum;
warning thresholds remain 256 UTF-8 label bytes and more than four effective prerequisites.
Each landing fact retains its bridged immediate `incoming` edges and the `followed` entries they
reach. An absent root or absent-only cycle can leave that followed list empty; it still changes the
new link's meaning and produces a fact. An absent step may have no record at all, as a step deleted elsewhere has
none on a device (engine.md §7.5): it is read through by its links alone. Landing facts are values only; the device's
note, the names its lines take and its clearing are `landing-actions.json`'s.

Run from `web`: `node --test test/products/roadmap/domain/corpus.test.js`.

The harness inputs are `{operation, tree, subjects}` for `graph`, `{operation, trees}` for `account` and `list`,
`{operation, trees, tree: id}` for `guides`, `progress`, `pointers`, `openings`, `listing`, `openable` and `openers`,
`{operation, trees, folders}` for `folders` and `twins` and `{operation, trees, folders, tree: id}` for `folderOf` and
`guides`, with the person's folders each `{id, present, born?, name, guide}`, `present` false for a deleted one and `born`
the record's stamp, unset where absent,
`{operation, trees, tree: id, step?}` for `activity`,
`{operation, id, listed, tree, overlay: {drawn, queued} | null, read}` for `roadmap`, its records engine view records and
`queued` the overlay's records (`{t, id}`) a queued entry still changes, `{operation, tree, query}` for `board` and
`search`, or `{operation, trees, tree: id, query}` for `board` over the account's graph of that roadmap,
`{operation, tree}` for `legend` and `diagnostics`, `{operation, tree, ids, links?, attach?, graft?}` for `effects`, or
`{operation, trees, tree: id, ids, links?, attach?, graft?}` over the account's graph of that roadmap (`links`: `{requires: [id], opens: [id], roadmap?: id | null}`;
`attach`: `{complete}`; `graft`: `ImportSteps`' input without its `tree`, `{imported: {steps: [{key, label?, color?}], links: [[from, to]]}, under, done?}`), and
`{operation, tree, own: {nodes: [id], edges: [[from,to]]}}` for `landing`. `subjects` selects detailed graph reads only;
it never narrows states. `query` is Board's `{sort,kinds,search,branch,doneExpanded,reveal}` or MCP's `{query,color,kind}`.
Optional query fields have the defaults in `reads.js`.

The read modules are `records.js` (normalized values, authored ordering, the device's landing note, and each
tree's `TreeIndex`: its raw adjacency by slot and its own marks, derived once per tree), `graph.js` (iterative
strongly connected components and compact prerequisite/debt closure over a tree's index), `account.js`
(standing, least-fixed-point completion, effective dates, guides, one tree's openings, the person's list, what a step may be
pointed at and what goes with a deletion),
`reads.js` (Board, legend, search, landing facts, Activity and effects), `diagnostics.js` (bounded findings), and `readRoadmap` in
`roadmaps.js` (a replica's records as the normalized tree). Detailed followed provenance is enumerated on demand.
A step's state, unmet count and first, followed count and owed count are kept by slot. A step whose parents
are all present follows them directly; only an absent step, and a step behind one, takes a bitset row, so no
read allocates an object for each implied edge through an absent hub. The debt closure takes rows for the
unfinished and absent vertices alone. Disconnected absent records remain in RoadmapTree but do not allocate
graph reachability rows; only present IDs and live-edge endpoints do.

The independent traversal test covers 1,000 random graphs with cycles, missing steps and bitset word
boundaries. Size tests cover 10,000 nodes/20,000 edges, sixteen million implied pairs through one absent
hub, 500 trees at depth eight, and the existing Board median construction/search budget of 50 ms at 5,000
nodes/1,800 unfinished. The timed Board path includes a fresh FollowGraph, state/debt derivation, cards,
sort and search; only normalized record construction, its `TreeIndex` included, stays outside it, as the
legacy Board's `SkillTree` does. Other size timings are reported, not assigned new budgets. Run all with
`node --test --test-concurrency=1 test/products/roadmap/domain/*.test.js`, then `npm run check:domain`.

## Actions

Every gesture of the spec's §5 is an act on the kit (§9.5) in `web/src/products/roadmap/domain/`:
`roadmaps.js` (`tree`, `meta`), `steps.js` (`node`, `edge`, and the import), `kinds.js`, `progress.js`
(`progress`, `pointer`), `workspace.js` (`subtask`, `stepLink`, `stepNote`), `landing.js` (§6) and
`folders.js` (`folder`, and the folder a root is filed in), `conversation.js` (Roadmap Coach's `coachThread`, `coachMessage`,
`coachProposal` and `coachWriteFate`, roadmap-coach.md §9),
`turnRecords.js` (what a turn writes and reads of them beyond its opening, end and failure: a round, its text, its mark read back
and let go of, a turn nobody ends, a receipt's fate, a conversation's delete and History) and `apply.js` (a proposal the
person decides, roadmap-coach.md §7), with
`roadmapRules.js` (specs, limits, the genesis kinds, `RoadmapRefusals`) and `ruleBook.js` (the book over
the registry its caller composes). Files:

| File | Cases |
|---|---|
| `rules.json` | Entity facts and the rule book, compared by `RuleBookParity` |
| `values.json` | Every LOCAL spec, and each writable entity's check order |
| `carry-actions.json` | The carry-over's acts (`domain/carry.js`, §8.2): a roadmap the old bundle kept created under the id it takes, noted as made on the device, and not made again where the account's list holds it or knows it as spent; and the roadmap's own records a refused creation's notice holds written again where the roadmap is placed: a later register over the server's, a step and link made, a removal held, a note's text, a pointer that follows a moved roadmap, an ordered item below its step's, what the device holds dead or an orphan landed left, nothing of unsaid scope beside a subtree, and a scoped record beside a subtree where its scope is the roadmap's; and what such a notice keeps, read as the kept list's parts, and a kept sub-roadmap added back under its step or added as a roadmap of its own (flow 56): its records in one act, the part cleared in the carry ledger, and nothing written where its step is gone or taken, its roadmap gone, past the depth limit, or of a notice that does not say each record's scope; and one part of such a notice discarded: cleared in the carry ledger as discarded, nothing of it written, the notice settling once nothing is left |
| `folders-actions.json` | Create a folder, rename it and change its guide, a name another folder holds refused (`folder.name.taken`), file a root in a folder or take it out, delete a folder held with its twins and the roots read in it, ungroup a folder (its and its twins' deaths, held), settle twins (filings and a guide carried to the eldest, the younger ones' deaths held) |
| `roadmaps-actions.json` | Create a roadmap (genesis kinds or a legend of its own, first steps, chunks), delete a root held, title and guide, a root's visibility, a subtree made with no connection |
| `steps-actions.json` | Create a step with its links, change and reorder with the step's life, delete held, prerequisites added and retired through absent steps, loops, import in chunks |
| `kinds-actions.json` | Create, change, reorder, delete; a worn hue; the cap; `roadmap.recolourKind` and its predictions |
| `progress-actions.json` | Complete and Reset; a step that opens or owns a roadmap takes no mark; pointers |
| `workspace-actions.json` | Subtasks and links in their step's order; the note saved as text |
| `landing-actions.json` | The landing read and its clearing, by the server's order of a link and a delete; the one list of what cannot land |
| `conversation-actions.json` | A Coach turn's records: its opening with what the device keeps of a picture, its end, its failure where the record refused that end, and its withdrawal, a proposal minted, the read of one conversation with each proposal in the state the device shows it, and of a roadmap's pending proposal |
| `turn-records-actions.json` | The rest of a turn's records: a round, its text, the marks read back and let go of, a turn nobody ends, a receipt's fate, the end with its calls and receipts, a conversation's delete, and History with each proposal's changes counted as its review's rows. The web runs it in `turnRecords.test.js`, Swift in `TurnRecordsTests.swift` |
| `apply-actions.json` | A proposal the person decides: Apply as one act and the stale, replaced and settled states around it, its row settled, Reject, the mark of an Undo that took something back, and the review opening, which marks out of date a proposal whose changes no longer fold |
| `proposal-review.json` | A proposal's record reviewed over the copy as it stands (`{given, treeId, changes}`, the roadmaps given as an ability's case gives them): the union of the roadmap before and after with each step's and link's mark, the kinds changed, one row for each step or kind the changes touch with each removal's cost, and the counts after; or the refusal of the first change that no longer folds; `recorded`, the rows read from the record and what the copy holds of the roadmap, whole or not, without folding, which name what the changes name and state no cost, as a card reads an applied proposal or one about a roadmap still arriving; and `deleted`, the steps the changes name that the copy holds a record of but no longer shows (board 11.11c), none of a roadmap the copy cannot open. The web runs it in `corpus.test.js`, Swift in `ProposalReviewTests.swift` |
| `undo.json` | Each gesture's Undo and Redo on the kit's harness over the reference server with roadmap's binding (K-3) |
| `folders-undo.json` | A folder's delete and its ungroup, each cancelled by an Undo in its hold and standing once the hold ends; scenes as `undo.json`'s |

**Scenes.** An action case is, as the kit's act form reads it (`ProductCorpus.act`), `{action, input, scopes: {<scope>: {drawn, stored?, confirmed?, spent?}}, device?, ids?, now,
offsetSeconds}`: each scope's records are engine rows (`stored` defaults to `drawn`), `confirmed` the server's copy as
the device pulled it, each row keeping its `seq` (by default `stored`: a record of the device's own the server has not yet
taken is one `confirmed` leaves out), its `spent` ids (`{t, id, born, seq?}`, `seq` that of the dead row, the server's
order of the delete; none by default) are what the device keeps of a step or kind another device deleted, `device` holds
device rows by key, and `ids` are minted in order across scopes. A device keeps no record of a step or kind deleted
elsewhere (engine.md §7.5), so a case draws one as a spent id; a dead record in `drawn` is the device's own delete that
has not yet settled. Its `expect` is `{decision}`:
`{write: {segments: [{scope, gesture}], result}}` with each segment's gesture in the kit's form,
`{unchanged: {result}}` or `{refuse: <refusal>}`. A read case replaces `action` with `read`.
Scopes are `self/roadmap`, `tree/<T>` and `self/overlay/<T>`; the device rows are `made:<T>` (`{}`, the roadmap or
subtree was made on this device, or carried over into it by a creation) and `landing:<T>`, the note
`{nodes, edges, revived, names}` (`names`: `[{id, name}]`, the name of each step a noted link comes from, as it was when
the device made the link, kept only while that link is noted). A line is said (§6) of a noted link, or of a live link into
a noted step, that is read through an absent step whose spent id's `seq` is below the `seq` of the link's `confirmed`
row, the link having landed: its `drawn` record equals its `confirmed` one. A delete the server took after the link, and
one the device knows no `seq` of (a spent id that keeps none, or the device's own delete, dead in `drawn` alone), says
nothing; a link that has not landed says nothing yet. Every act that writes the note first lets go of each entry whose
write has landed and that says nothing: a step or link of the device's whose `drawn` record equals its `confirmed` one,
or that the device holds no record of, and through which no line is said, and a step brought back that is absent again.
Before the tree scope's first pull completes nothing has landed.

| Action | Input | Result |
|---|---|---|
| `CreateRoadmap` | `{title, steps?: {steps: [{key, label, icon?, color?, description?, links?}], links: [[fromKey, toKey]]}, kinds?: [{hue, label?, description?}]}` | `{tree, steps: {key: id}}`; the `tree` record, then its tree scope: the title, the genesis kinds at `a0`–`a2` or the legend `kinds` under minted ids at `a0`, `a1`, … in its order (a kind refused as one made is, or wearing a hue a kind before it wears, at `kinds.<n>`), and the steps, chunked; the device row `made:<tree>` in `self/roadmap` |
| `CarryRoadmap` | `{tree, roadmap: {title, guide, kinds: [{id, hue, label, description}], steps: [{id, label, icon, color, description, links, order}], links: [[from, to]]}}` | `{tree}`; the `tree` record and the device row `made:<tree>` in `self/roadmap`, then its tree scope with every id the roadmap held: the title (and the guide where it has one), its kinds, its steps and the links among them, chunked as an import's; `unchanged` where the person's list holds the id or knows it as spent |
| `CarryRefusedRoadmap` | `{notice, old, steps, to, opened?: {tree: tree}, landed?: [{t, id}]}` | the number of records written, `unchanged` `0` where none; the records of `old`'s tree scope and overlay the notice holds (a record of unsaid scope is the roadmap's by its type, an overlay record only where its step is one of `steps` or one the notice made, and none of unsaid scope where the notice holds `roadmap.createSubtree` of `old`), written at `to` after what the old stores wrote: each register the notice wrote later than the `confirmed` one, a record the notice made (or a link it holds alive) that the device holds in no way made, an ordered item inserted below the overlay's last in the order its `ord` held, one the notice ended later than the `confirmed` life removed (a held removal in a segment of its own), a note's text the notice's where `confirmed` holds no note or where it begins with the drawn one, and after the drawn one otherwise, unless that ends with it; a pointer's `opens` mapped through `opened` |
| `AddBack` | `{notice, subtree}` | `{tree, left}`, `tree` the sub-roadmap it became (minted) and `left` the parts its notice keeps after it; the kept sub-roadmap `subtree` of `notice` (a `roadmap.createSubtree` the notice holds, whose ledger `carry:<old>` names the notice and does not settle) planted as `CreateSubtree` plants one under its step, at the roadmap the step's roadmap became (the ledger's `to`, or the roadmap a sub-roadmap it was made under became), with no Undo; then the records the notice holds in the sub-roadmap's tree scope and overlay written there as `CarryRefusedRoadmap` writes them over what the planting leaves (its meta and genesis kinds), a pointer aimed at what each roadmap the carry ledgers name became; the Coach records about it written again about `tree` as `CarryConversations` writes them; and last the ledger with the part cleared as `tree`, settling once `left` is `0` and every stage the ledger names as unapplied is cleared. `unchanged` `{tree: null, why}`, nothing written, where `why` is `cleared` (no kept notice holds the part), `unscoped`, `parentKept` (it was made under a sub-roadmap the notice still keeps), `roadmapGone`, `stepGone` (the step not present), `stepTaken` (it owns a sub-roadmap or opens a roadmap) or `depthLimit` |
| `AddAsRoadmap` | `{notice, subtree}` | as `AddBack`, but the sub-roadmap becomes a roadmap of its own: the `tree` record and `made:<tree>` in `self/roadmap`, its meta titled as the kept list reads it and the genesis kinds, then its records, Coach records and ledger as `AddBack` writes them; `unchanged` only for `cleared`, `unscoped` and `parentKept` |
| `DiscardKeptPart` | `{notice, part}` | `{left}`, the parts its notice keeps after it; the part of `notice` whose `keptNotice` row's id is `part` (a sub-roadmap, a Coach conversation, or `edits` or `coach`) cleared in the ledger as discarded (`null`), nothing of it written anywhere, settling once `left` is `0` and every stage the ledger names as unapplied is cleared; no Undo. `unchanged` `{left: null, why: 'cleared'}`, nothing written, where no kept notice holds the part |
| `DeleteRoadmap` | `{tree}` | `null`; held; with the root's record, each `coachThread` and each `coachProposal` the device draws about the root or a subtree under it, in id order, conversations first (their messages and write fates are the server's consequence, engine A.1; a Coach record the device cannot decode, or one that names no roadmap, is left out and stops nothing), and the device's rows of the root and of every subtree under it (`landing:<T>`, then `made:<T>`, tree by tree) and the `picture:<id>` rows of the pictures those conversations' messages kept on the device removed in the same segment, unheld; a subtree's record refuses `notARoot` |
| `SetVisibility` | `{tree, visibility}` | `null`; a write of the root's `meta.visibility` under `roadmap.captureTree`, predicting the root's `reach` and the `reach` of every standing subtree of its branch (`scopedPredict`); the visibility the root holds writes nothing; a subtree refuses `notARoot` |
| `CreateSubtree` | `{tree, step}` | `{subtree}`; `roadmap.createSubtree` in `self/roadmap`, predicting the subtree's record, its `meta` (`root`, `parent`, `depth`, `reach`) and genesis kinds, and the step's `branch`, with the device row `made:<subtree>`; a step the device knows as deleted (dead in `drawn`, or a spent id) is revived in a segment before it and noted; a step that owns a subtree answers it unchanged; a pointer refuses `stepOpensARoadmap`, a depth past eight `depthLimit` |
| `WriteRoadmap` | `{tree, title?, guide?}` | `null`; the changed fields of `meta` |
| `CreateFolder` | `{name, guide?}` | the folder's id; a `folder` under a minted id, its name without the white space around it (a blank one refused `invalid`) and its guide, `""` where none is given; a name another folder the device draws holds, compared trimmed and ASCII case-folded, refuses `invalid` (`folder.name.taken`, `custom` `taken`), a deleted folder's name not |
| `ChangeFolder` | `{folder, name?, guide?}` | `null`; the changed fields, the folder and its twins changed as the one folder they read as: a name on each of them where it differs, the eldest first, and a guide on the eldest alone, whichever of them `folder` names; a folder the device does not draw is `gone`; a name another folder holds, the twins left out, refuses `folder.name.taken` as `CreateFolder`'s, while the folder's own name in other capitals or spacing is written |
| `FileRoadmap` | `{roadmap, folder}` | the folder the root was in as the account reads it, the eldest where it names a twin, null for none, its deleted or unknown folder included; a write of the root's `tree.folder`, `null` taking it out of its folder; the folder it is in writes nothing; a subtree refuses `notARoot`; a roadmap or a folder the device does not draw, deleted or never known, is `gone`, while one deleted elsewhere that the device still draws takes the root, which then reads as in none |
| `DeleteFolder` | `{folder}` | `null`; held; the folder's record and its twins', in ID order, and, for each root the list shows in it, read with its tree scope and overlay as `folders` reads them, in ID order, what `DeleteRoadmap` writes for that root, in one hold: its record, the conversations and proposals about it and every subtree under it, its device rows and the photos those conversations kept. A root the list does not show there stays, one that does not stand or one another device filed there that the device does not yet draw there, and reads as in no folder once the folder is gone. A folder the device no longer draws is `unchanged` |
| `UngroupFolder` | `{folder}` | `null`; held; the deaths of the folder and its twins, in ID order, and nothing else: its roots stay, naming a folder that is gone. A folder the device no longer draws is `unchanged` |
| `SettleFolderTwins` | `{}` | `null`; two segments of `self/roadmap`: the first, where there is anything to file or carry, each root (in ID order) filed in a younger twin filed into the eldest, then the eldest's `guide` where it is empty and a younger twin's is not, the first-born such; the second, held, each younger twin's death. No twins is `unchanged` |
| `CreateStep` | `{tree, step: {label, icon?, color?, description?, links?}, prerequisites, id?}` | the step's id: `id` where its surface minted one to show the step before its write lands, else minted here; the step after the steps its first prerequisite leads to (or after the first steps), one link from each prerequisite, a prerequisite deleted elsewhere included, and the landing note with the name of each prerequisite the device holds; an `id` the roadmap holds, a deleted step's included, refuses `taken`; a prerequisite the device never knew is `gone` |
| `ChangeStep` | `{tree, step, changes}` | `null`; a `revive` naming the changed fields; a step the device knows as deleted is noted `revived`, and one it knows only by its spent id is revived with every field the change names, its other fields the server's |
| `MoveStep` | `{tree, step, below, siblings}` | `null`; `siblings` are the trunk parent's steps the layout names; the key between `below` and the next sibling, as a `revive`; a drop in place writes nothing |
| `DeleteStep` | `{tree, step}` | `null`; held; the step's death alone |
| `ChangePrerequisites` | `{tree, step, add, remove}` | `null`; a removed prerequisite followed through an absent step retires each link the step reaches it by; an added link is noted with the name of the step it comes from |
| `ImportSteps` | `{tree, imported, under?, done?}` | `{key: id}`; under `under`, each step the import has no prerequisite for follows it; the landing note takes the name of each step a link comes from; each key of `done` takes the person's `mark`, complete, in a segment of the same act in their overlay |
| `CreateKind`, `ChangeKind`, `MoveKind`, `DeleteKind` | `{tree, kind: {hue, label?, description?}}`, `{tree, kind, changes}`, `{tree, kind, below}`, `{tree, kind}` | the kind's id, or `null`; a change writes the kind's words, `label` and `description`, and a hue it is given is a recolour's, no part of it |
| `RecolourKind` | `{tree, kind, hue}` | `null`; the command, predicting the kind's hue and every step the device holds wearing the old hue, present or not, by id; a kind the device knows as deleted is revived in a segment before it, and of one it knows only by its spent id it predicts the kind's hue alone, the server recolouring the steps |
| `Complete`, `Reset` | `{tree, step, outOfOrder?}`, `{tree, step}` | `null`; the step's `mark`; refused (`progress.opening`) on a step that owns a subtree or holds a pointer, whatever it opens, a mark it already holds keeping its meaning as it reads |
| `SetPointer`, `ClearPointer` | `{tree, step, opens}`, `{tree, step}` | `null` |
| `AddSubtask`, `ChangeSubtask`, `MoveSubtask`, `DeleteSubtask` | `{tree, step, label, id?, done?}`, `{tree, subtask, changes}`, `{tree, subtask, below}`, `{tree, subtask}` | the subtask's id, or `null`; one given its `id` is made once, nothing written where the overlay holds that id or knows it deleted; a move lands below another of its step's subtasks; a delete is held |
| `AddStepLink`, `ChangeStepLink`, `MoveStepLink`, `DeleteStepLink` | `{tree, step, link: {url, title?}, id?}`, `{tree, link, changes}`, `{tree, link, below}`, `{tree, link}` | as subtasks; a delete is held |
| `SaveStepNote` | `{tree, step, text}` | the draft save's `{values, exists}`, decided as `{write: {gesture, result}}`; the note opened from `drawn` or new |
| `ClearLanding` | `{tree, told: {nodes?, edges?, revived?}}` | `null`; written in `self/roadmap`: the note less what was told and less what has landed and says nothing, or no row; no row at all, nor `made:<tree>`, where the roadmap is gone from the person's list (its `tree` record dead or absent in `drawn` once `self/roadmap`'s first pull completes) |
| read `landing` | `{tree}` | `{follows, cameBack, note}`: `landing` facts over the links whose lines the note says, each with `removed` (`[{id, name}]`, the absent steps it is linked from) and each `followed` entry with its `name`; a step the device holds is named by its label, one deleted elsewhere by the note's name, and by `null` where the note holds none; and its revived steps now present |
| `OpenTurn` | `{thread?, about?: {treeId, stepId?}, question, pictures?: [{id, mediaType, localOnly?}]}` | `{thread, person, coach}`; in `self/roadmap`, a new `coachThread` where `about` names what it is about (`treeId` null for every roadmap), titled by the question or `Photo`, the person's `coachMessage` and Coach's running one with the replica, and the device row `runningTurn:<coach>` `{callId: null, bytesBefore: 0}`; a named conversation the device does not draw is `gone`; a `treeId` that is not a roadmap's id (`t_` and sixteen hex digits) is `coachThread.treeId`; a question past 8,000 UTF-8 bytes, or blank with no picture, is `coachMessage.question` |
| `EndTurn` | `{message, state, text?, truncated?, refusal?, calls?, receipts?}` | `null`; Coach's message takes `state`, `text` (its own where none is given), `truncated` and `refusal`, and `calls` and `receipts` where given (roadmap-coach.md §9), and its `runningTurn:<message>` row goes where the device holds one; a message its writer ended is `unchanged`; a person's or unknown message is `gone` |
| `FailTurn` | `{message}`, a turn whose end the record refused | `null`; Coach's message takes `failed` and nothing else, and its `runningTurn:<message>` row goes where the device holds one, as `EndTurn` lets it go; a message its writer ended is `unchanged`; a person's or unknown message is `gone` |
| `WithdrawTurn` | `{thread, person, coach}` | the ids of the pictures forgotten; held; the turn's two messages, its conversation where it held nothing else, the `picture:<id>` rows of their pictures kept on the device, and the turn's `runningTurn` row |
| `SweepPictures` | `{}` | the ids of the pictures whose `picture:<id>` rows no message the device stores names, in id order, each row removed; `unchanged []` where every row is named |
| `MintProposal` | `{proposal, treeId, thread, message, changes, base}` | the proposal's id; in `self/roadmap`, the `coachProposal` under the id the tool host drew, `pending`, with the conversation and Coach's message that minted it and the changes and base `propose_roadmap_change` answered (roadmap-coach.md §7), Coach's message naming it (`proposalId`), and every other proposal pending about `treeId` taking `replaced`, in id order; a message the device does not draw as Coach's in `thread` is `gone`, an id the device holds `taken` |
| `BeginRound` | `{message, callId, text}` | `null`; Coach's running message takes `text` and its `runningTurn:<message>` row `{callId, bytesBefore}`, `bytesBefore` the text's UTF-8 bytes, in one write, each where it differs; a message the device holds no mark of, another replica's, or one its writer ended refuses `turn-final` (a turn another device interrupted goes on while the mark names it); a person's or unknown message is `gone` |
| `StreamTurnText` | `{message, text}` | `null`; Coach's message takes `text` while its writer has not ended it (this replica's, running, or interrupted while the device marks it); otherwise, or where it holds `text` already, `unchanged`; a person's or unknown message is `gone`; past 131,072 bytes `coachMessage.text` |
| `RecoverMark` | `{}` | the marks the device holds, `[{message, callId, bytesBefore}]` in message id order; a `runningTurn:` row in any other shape (a call id not of 22 base64url characters, a negative or missing `bytesBefore`, another key, not an object) is cleared in the same write |
| `ForgetRunningTurn` | `{message}` | `null`; the message's `runningTurn` row goes; none held is `unchanged` |
| `InterruptStaleTurn` | `{message, serverNow}` | whether it ended the turn; Coach's running message takes `interrupted` alone where its `confirmed` row's `ru` is at least 1,800,000 ms before `serverNow`; one the device marks, one with no `ru`, an ended one or a person's is `unchanged` (`false`) |
| `RecordWriteFate` | `{message, receipt, fate, code?}` | the fate's id; a `coachWriteFate` under a minted id; a receipt that holds a fate already is `unchanged`, answering the fate kept (the lowest id); a receipt index the message's `receipts` do not hold or outside the registry's 0…5, or a message not Coach's, is `gone`; a receipt this build does not read keeps its place |
| `DeleteConversation` | `{thread}` | `null`; held; the `coachThread` and each `coachProposal` the device draws in it, in id order (its messages and write fates are the server's consequence, engine A.1), and the `picture:<id>` rows of the pictures its messages kept on the device, unheld; a conversation the device does not draw, its own delete still held included, is `gone` |
| read `history` | `{current}` | `{current, other}`: every conversation the device draws, those about the roadmap `current` names in `current` and the rest in `other`, each newest first by its latest message's `at`, then by id, one with no message last; each `{thread, treeId, stepId, title, at, form, proposal}`, `form` `newStep` where a turn of the conversation recorded the `draft` of the New step form it was told, `null` otherwise, `proposal` the latest born of the conversation's proposals as `{id, changes, state, undone}` (`changes` their count), `null` where it minted none |
| read `conversation` | `{thread}` | `{thread, messages, fates}`: the ids of the conversation's messages in the order they were said (by `at`, the person's before Coach's, then by id) and of each message's write fates, by `receipt` then id; `null` where the device does not draw the conversation, its own delete still held included, whatever messages and fates it still holds |
| read `pendingProposal` | `{treeId}` | the id of the roadmap's pending proposal: of the proposals the device draws about `treeId` in state `pending`, the latest born, by birth and then id; `null` where none is |
| `ApplyProposal` | `{proposal}` | the state the proposal stands in. Only a pending proposal moves: one the device does not draw, or that names no roadmap, is `gone`; one whose `applying:<proposal>` row the device holds answers `applied`, and one not pending its state, both `unchanged`; a pending one that is not its roadmap's pending one is written `replaced`. Over the proposal's roadmap and those its reading reaches, as the standing roadmap reads them (a roadmap the device does not hold whole refuses `other` `roadmap-unavailable`, one the person's whole list does not hold, or holds deleted, is `gone`): a base register whose stamp is not the copy's, or changes that no longer fold over it, write `stale` and nothing else, but changes that pass a cap only by the steps under a delete the person can still undo refuse `other` `roadmap-not-ready` and write nothing; otherwise the act, `applied`: the fold's reduction (`ProposalFold.reduced`), each recolour of a kind the copy holds a `roadmap.recolourKind` segment in the changes' order, predicting the steps that wear its hue as the copy and the recolours before it leave them, the first carrying the act's one Undo check of the legend as the whole Undo leaves it; the kinds, steps and links that end otherwise, chunked as an import's, a changed step or kind revived with the fields it writes; the removed steps' deaths, held; the marks in the overlay; and in `self/roadmap` the device row `applying:<proposal>` `{stamp: null}` and the landing note of the new steps and links; each segment with its Undo |
| `SettleApplying` | `{}` | the ids of the proposals whose `applying:` rows the device holds, in id order; each drawn proposal not `applied` written `applied`, and every row removed; `unchanged []` with no row |
| `RejectProposal` | `{proposal}` | the state the proposal stands in: as `ApplyProposal`'s first checks, then `rejected` |
| `ProposalUndone` | `{proposal, undo}` | what the Undo came to, `undo` its `InverseResult` without its ids: `undone` where it took something back (`cancelled` and `changed`, `pending` and `localChanged`, `settled` with `appliedCount` above 0), and the proposal, `applied` and not yet undone, written `undone: true`; else `skipped` or `unavailable`, `unchanged`; `gone` for a proposal the device does not draw |
| read `cannotLand` | `{notices}` | `{listed: [{id, gestureId, reason, made, subject, values}], unexpected: [{id, code}]}`; `reason` ∈ `roadmapDeleted` (`scope-dead`), `capFilled` (`cap`), `accessEnded` (`forbidden`, `not-found`), `noteTooLong` (`too-large` on a note); `made` where the refused content, or a dependent folded into it, creates its subject (its life made alive at its own `born`) |
| read `keptNotice` | `{notice}` | null where no carry ledger names `notice` as a refusal that does not settle; else `{rows, left}`, the parts it keeps less those its ledger cleared, `left` how many: each sub-roadmap made under the roadmap (`{part: 'subroadmap', id, title, parent, steps, act, why}`: `title` its meta's, else its step's label as the account or the notice holds it, `parent` the title of the roadmap it was made under, `steps` its present steps, `act` `addBack` where nothing takes its place, `addAsRoadmap` with `why` as `AddBack` answers it, and `null` with `unscoped` where some record of the notice names no scope, or with `parentKept` where it was made under a sub-roadmap the notice still keeps, whose title is then its `parent`), then each Coach conversation only the notice holds about a roadmap that is not one of them (`{part: 'coachChat', id, about, messages}`), then each stage of the carry's act its ledger names as unapplied, as the carry-over names each part of its act it left out (`{part: 'notApplied', id: 'edits' \| 'coach', count}`, `count` the records the person wrote) |

Limits refuse before anything is written, in this order where a case meets several: the bounds of
the values written, a prerequisite or step the roadmap never held (`gone`), a loop among what steps
follow (`edge.cycle`, `custom` `loop` or `self`; a loop of absent steps alone is admitted), a hue
another present kind wears (`kind.hue.worn`), then the caps by the growth rule. A step that owns a
subtree or holds a pointer, whatever it opens, refuses Complete and Reset (`progress.opening`). Imports chunk at 500 records and half
`PUSH_MAX_BYTES`, measured as each record's JCS bytes, a step with the links that lead to it.

**Refusal forms.** `{invalid: violation}`, `{gone | taken | tooLarge: {subject, path}}`,
`{full: {type, cap, path}}`, and `{roadmapGone | unreachable | notARoot | stepOpensARoadmap |
depthLimit | other: {code, subject, detail, path}}`.

The web runs every action case through the kit's `ProductCorpus.act`, each with its records reversed too.
`web/test/products/roadmap/domain/harness.test.js` runs the held deletes and their Undo, a subtree and a
visibility predicted across scopes, and changes against another device's delete (INV-1) over the real engine, made
before the delete arrived and after, when the device keeps only the step's or kind's spent id, a link from such a step
with its landing line named from the note, and a link that landed before another device's delete, which tells nothing
and goes with the next write of the note;
against roadmap's reference binding it lands a subtree and a visibility as the server writes them, keeps a newer
private over a stale public sent after it, and ends and restores a subtree's standing with its step.

## Undo (K-3)

Each segment of an action case's write that opts into Undo carries `undo`, its recipes as the engine journals them
(the kit's `translateUndo`): `fields` naming targets `{scope, t, id, slot}` and, for a field unset before the act, the
value equivalent to unset; `createdRecord`; or a product `command` with its evidence. What each gesture names:

| Gesture | Undo | Redo |
|---|---|---|
| A change of a step or a kind, a move of either | `roadmap.restoreTree` of each changed field, and of the life where the device held the record as deleted; of a record it knows only by its spent id, the life alone (`dead`), its earlier values being the server's | writes the change back |
| Create a step, a link, a kind; an import's steps and links | `createdRecord` of each, deleted again while its own writes are all that changed it, and of an import's marks `roadmap.restoreOverlay` of each `mark`, unset `{status: none, outOfOrder: false}`; one act, so one Undo takes every chunk and every mark | revives the step, link or kind |
| Delete a step or a kind; remove a link | the life (`roadmap.restoreTree`); a step's delete is held, and an Undo in its hold cancels it in place. A kind's Undo makes the kind again, so its plan names the check a kind made passes (`undoCheckedBy`): while another present kind wears its hue the Undo is refused before anything is written, `unavailable` (`refused`), and so is the Undo of its Redo | deletes it again |
| A roadmap's title, guide or visibility | the field (`meta`, unset `""` and `private`); the server writes the branch's reach back | writes the change back |
| Create a folder | `createdRecord` (`roadmap.restore`), deleted again while its own writes are all that changed it | none: the type is terminal, so the Redo of a creation brings nothing back |
| Rename a folder, change its guide | each field written, on each record it was written on (`roadmap.restore`, unset `""`) | writes the change back |
| File a root in a folder | none: the `tree` record governs its roadmap, so no restore reaches it. `FileRoadmap` answers the folder the root was in, and filing it back there is the Undo | — |
| Delete a folder | none after its hold; `cancelHeld` in the hold, which brings back the roots and the Coach conversations and proposals it took | — |
| Ungroup a folder | none after its hold; `cancelHeld` in the hold | — |
| Settle twins | none: it opts into no Undo, though its deaths hold the act nine seconds | — |
| Recolour a kind | the kind's `hue` and the `color` of each step that wore it; a revival before the command, its life; of a kind known only by its spent id, its life alone. Of a present kind, the Undo writes its earlier hue back, checked as a kind changed is: refused while another present kind wears that hue | writes them back |
| Complete, Reset | `roadmap.restoreOverlay` of the `mark`, unset `{status: none, outOfOrder: false}` | writes the mark back |
| Set or clear a pointer | `opens` and the life, or `createdRecord` of a pointer the overlay never held | writes it back |
| Add, change or move a subtask or a link | `createdRecord`, or the changed fields and `ord` | the change; a deleted subtask or link is terminal, so the Redo of an add brings nothing back |
| Delete a subtask or a link | none: the type is terminal. The delete is held nine seconds, and `cancelHeld` in the hold is its one Undo | — |
| Create a roadmap | `roadmap.undoCreateRoadmap {tree}` over the record and its tree scope, unchanged since: the roadmap dies while nothing changed in it, its owner's overlay included. Each tree segment is the Undo's evidence (`evidenceForUndo`, `undo: []`), journaled so its receipts prove the scope | none: a new roadmap is a new creation |
| Create a subtree | `roadmap.undoCreateSubtree {tree, step, subtree}` over the step's `branch`, the subtree's record and its tree scope; a step revived before it, its life | `redoCreateSubtree`: the product's slots (`redoCreateSubtree(creation, fresh)` in `roadmaps.js`) plant a new subtree under a fresh id while the `branch` is still the one the Undo cleared, and note `made:<fresh>` as the Redo is asked (R-8) |
| Delete a roadmap | none after its hold (R-7); `cancelHeld` in the hold, which brings back the Coach conversations and proposals it took | — |
| Save a step's note | the note's `text`, from the text the draft was saved from (`""` for a first note): `StepNote` saves reversibly, so each save is an act; it skips where a write the device had not seen changed the note | writes the saved text back |
| The landing note | none: device rows are the device's | — |
| Apply a proposal | each segment's: a recolour's as a kind's recolour, the act checked once, refused only while a kind outside it wears a hue a kind of it is given back; a new kind, step or link `createdRecord`, but a step the act makes and removes none; a changed kind or step its fields; a link made alive again or removed its life; a removed step its life; a mark `roadmap.restoreOverlay` of it. An Apply that removes a step is held, and an Undo in its hold cancels it in place | none: an undone proposal is not offered again |

**Scenes** (`undo.json`, `folders-undo.json`). `{steps}` → `{outcomes}`, run on the kit's harness over the reference server with roadmap's
binding, and in Swift over the model server with `RoadmapServerRules`; a scene with `signedOut: true` plays on phones that
are signed out, whose replica sends nothing. A step is `{run: <action>, input, as?, on?}`, `{save: "StepNote", input: {tree, step, text}, as?}`, `{sync: true}`, `{advance: ms}`, `{undo | redo | read | cancelHeld:
<role>}` (`subtree: true` gives a Redo the product's slots; an Undo or a Redo takes the Undo handle of its role's receipt, or of the
Redo before it), `{device: <name>}`, `{made: true}`, `{inspect: {scope, t, fields}}`, `{conversation: <thread>}`, `{propose: {treeId, changes},
thread, message, as?}`, a proposal minted as a turn mints one, `propose_roadmap_change` over the phone's copy with ids the runner
mints and then `MintProposal` in `thread` on Coach's `message`, its role's result `{proposal, changes}` (the record's changes,
each new step and kind under its id), or `{undoProposal: <role>}`, an applied proposal undone as a surface undoes it: the Undo
of its role's `ApplyProposal`, then `ProposalUndone` with what it came to. An
input names a role's result as `$role` or `$role.path`. Outcomes are a run's kind, a proposal minted's, a save's result kind, the `InverseResult` without its ids, an undone proposal's
`{inverse, outcome}`, the Undo's result without its ids and `ProposalUndone`'s answer,
`{cancelHeld}`, `{made}`, the roadmaps whose `made:<T>` row the phone holds, sorted, an inspection's visible records, and `{conversation}`: null where the read `conversation` draws none, else
`{messages, fates}`, how many of each it reads. In what a scene reads back, a minted id (`t_` or `f_` and sixteen hex
digits, or sixteen of `0-9a-z`) is named by the first role whose result holds it, `$role` or `$role.path`, and one no role
holds is `<new>`; every other string stands as it is. A product inverse (`undoCreateRoadmap`, `undoCreateSubtree`, `redoCreateSubtree`) draws nothing until the server
answers, so with no connection such an Undo waits and the roadmap or subtree stays drawn. Every restore draws at once:
fields and texts written back, a created record deleted, and a record revived with the fields it had (the Undo of a
delete, a pointer's clear among them, and the Redo of a creation or of an Undo that took a record away).

