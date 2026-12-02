# Roadmap web architecture

Roadmap is one DAG of steps shown two ways. The **Board** is DOM: three columns of cards for doing. The
**Graph** is a hand-rolled WebGL2 canvas for seeing shape and distance. React owns UI and lifecycle; pure
models own graph rules and layout. Tree writes are owner-only; another account can read a shared roadmap and
fork it. The shell mounts the product through `routes.js` and its registry; `showcase.js` is the only entry
point for the component showcase.

## Package map

| Area | Responsibility |
|---|---|
| `SkillTreeView.jsx` | The room's composition: it wires the hooks in `room/` and mounts every surface below |
| `i18n/`, `copy.js`, `resume.js`, `reportFailure.js` | The catalogs every visible string reads from; the words and count sentences several surfaces read; the newest roadmap as the home card and the landing offer it back, and the person's roadmaps it is read from; the static-name Sentry report |
| `OpeningMarks.jsx` | The marks of a step that opens a tree, its subtree or the tree its pointer names: one glyph and one bar for the Board, the step, the Graph's chrome and a node's centre |
| `markdown/` | The roadmap's Markdown (the step page's P.10): `markdown.js` reads a description, a note or a Coach answer into a tree of allowlisted blocks and inlines, into plain words (`markdownText`) and into its source cut at its marks (`sourceSegments`, for an editor that inks them lighter), and holds the rule a link's address opens by (`opensApart`); `Markdown.jsx` draws the tree with React elements only, in one root (`Markdown`) or a block in a frame of the host's (`MarkdownBlock`, read through `useMarkdownBlocks`), a web link opening apart where its address passes `opensApart` and parses, a `?step=` link through the host's `step` adapter, and reads the plain words for the Board card's excerpt and the Graph's About (`useMarkdownText`); a reading that throws shows the text as written and reports `roadmap-markdown-parse`. `md.css` gives the structure in em, the host its size. The rules and the cases every surface reproduces are `packages/api-contract/roadmap/markdown/` |
| `room/` | What the room holds: the load and its two readings of a roadmap (roadmap's own sync with the switch off, and the device's copy with it on, with a roadmap's birth there) and where the tree sits, the view, progress, the scene, the open step, the tree a step opens and the way back, the row's reads and the verbs it publishes in the Shell's head, the band, who holds the roadmap and the lines that tell its owner a change of theirs landed |
| `model/` | Graph validation, trunk selection, unlock rules, what a step's tree has come to and where a tree sits among the trees, the rule the device judges its own trees by, and what attaching one sets aside, legend, workspace and spatial queries, and the domain's read of what a delete or a Reset would do (`effects.js`). Independent of React and WebGL |
| `identity/` | The row above both views: title, roadmap sheet and switcher, progress, view switch, Find and the slot Display stands in |
| `display/`, `RoomMenu.jsx` | Display ⌄, how the room shows its roadmap: the Board's Sort and Filter by kind with its chips, the Graph's highlight, legend and minimap, and the phone dock's Display sheet; the room's menus that Display and Focus ⌄ open |
| `guide/` | The tree's guide: its draft and bound, who sees it and where a save goes, the guides of the holder's trees above it, its entry on the tree (in an owner's title menu from 744px, in the owner’s Roadmap sheet on phones, beside a visitor's title from 744px, below the head for phone readers) and the note it opens |
| `board/` | Query and columns, regroup, held actions, the shared toast, card gestures and selection |
| `step/` | The step page, its fields in place, the owner's private layer and the relation line, the composer and its picker, the tree picker and its choices, and the step's address |
| `graph/`, `graph/tree/`, `graph/tablet/` | Canvas chrome, docks, writes, selection and what a changed lattice does to the picture; the desktop step panel; the tablet's panel |
| `layout/` | Deterministic layout engines behind `index.js`, and the arithmetic the Graph's picture is computed with |
| `scene/` | WebGL batches, camera and its framing rules, DOM overlays, picking and pointer tools |
| `sync/` | Roadmap's own sync, the room with the switch off: its session and socket, gesture materialization, the claim of device trees and what signing out takes from the device. The lattice's read side and the old stores' format are `carry/oldFormat/`; the owner's marks as the progress route answers them, and the stamps they carry, are `model/ProgressMarks.js` |
| `persistence/` | HTTP repository, account tree registry and device preferences and ledgers |
| `shortcuts/`, `input/` | The room's keys and the pure hold recognizer |
| `activity/`, `ceremony/`, `presence/` | Activity presentation, animation sequencing and remote cursors |
| `paste/`, `quests/`, `demo/` | Import grammar and composition, the starter quests' shelf, read from the shared roster (`packages/api-contract/roadmap/quests/`), and the playable demo |
| `share/`, `browse/` | Publishing, Fork, portraits and the public gallery |
| `kept/` | The one list of what cannot land (§6, flow 49), where the room reads the device's copy: roadmap's notices in every scope read by the domain, but the refusals the carry-over settles (`CarriedRefusals`), and the records the carry-over set aside, each a kept change in the list's words, offered from the shell's account menu and shown as a dialog or as pages; `RoadmapSession.jsx` mounts it beside every room |
| `carry/` | The carry-over (§8.2), where the room reads the device's copy: what the old bundle's stores hold (`OldStores.js`, the stores read through their own classes and the old format, `oldFormat/`, what each roadmap's entries come to as the domain's acts, and `CarryNotes`, what the carry-over remembers in this browser from load to load), and the run (`CarryOver.js`) that moves each roadmap only into the replica it started on and that the roadmap belongs to, under a browser lock with its ledger, and deletes each entry once carried and, for a roadmap it created, once the server took it. A roadmap whose creation the server refused is placed again in the account that added it once that refusal has settled, as changes where the account's list holds its id and under a fresh id otherwise, in an act that also writes, over its old stores, the roadmap's own records its notice holds, the edits made to it signed out among them (`domain/carry.js`'s `RefusedRoadmap` and `CarryRefusedRoadmap`), and what the device lost of the Coach records the notice holds about it (`CarriedConversations` and `CarryConversations`, over the notice's fold `NoticeRecords`), and the notice goes once they all are; `RoadmapSession.jsx` starts it on every load, again as another replica becomes active or the active one is bound to another account, and again as the connection returns to a run that left a roadmap waiting. An account's sign-out Discard takes the old roadmaps its question named (`carry/accountChange.js`) |
| `tending/`, `reminders/`, `settings/` | Ask AI, reminder preferences and account data export |
| `marketing/` | Product landing, metadata and self-playing scenes |

Every string a person sees is a `roadmap.*` message: in `i18n/entry/en.json` when a file the brand root loads shows
it (the route table, the landing head, the brand root's picture and `resume.js`, which the
home card and the landing share), in `i18n/app/en.json` when the home card shows it, in `i18n/settings/en.json`
when a settings section or a module it imports shows it, in `i18n/landing/en.json` when the landing page shows it,
and in `i18n/en.json` otherwise. A surface's own copy is a `t()` call at
its site; a word or a count sentence several surfaces read is a `copy.js` export. A count, a date or a clock is spelled
by `Intl` in the formatting locale (`FORMAT_LOCALE`; counts through `copy.js`'s `formatCount`). Step titles, kind labels,
server lines, the demo tree and the starter quests' content are data and stay as they arrive.

## Bands, roles and views

The room lays out for its own width, not the window's: the width of its root, `.st-root`, which is the window's while
nothing stands beside the room and what a docked Coach leaves it otherwise. `room/useViewMode.js` is the one place
that says how wide the room is. Its hook observes the root's box and hands the room its band and `fullDesktop`, the
row's fold at 1280px, drawing a band a new width brings in the same frame; `roomWidth()` answers the width itself to a
part that asks it once (the reason an unavailable Graph gives, the demo's chip).
The root is also the container `st-room` (`skilltree.css`), and every style rule that follows the room's width is a
container query on it. Every width in this document is the room's unless it says the window's.

| Band | Room's width | Board | Graph chrome |
|---|---|---|---|
| Phone | below 744px | One column at a time behind tabs in a bottom band | Direct node activation; camera at the right thumb |
| Tablet | 744–1023px | One side column folds to a rail | Step page; retained naming/tools panel; camera pill at the bottom right |
| Desktop | 1024px and up | Three columns | Step page and selection bar; camera pill |

What leaves the room's box follows the window: the layers on the document's body (the step composer and its picker,
the guide's note, the phone's roadmap sheet, a draft's recovery and its discard question, Kept here), the draft notice
in the Shell's notice slot, the pages that are not the room (Your roadmaps, the birth page, the quest shelf, Browse),
and Coach's docking, which asks whether the window leaves the room 744px. A phone card's swipe reads the window's edge.
The editor follows the window's band too (`editorOf`): a desktop window keeps the desktop editor (⌘A, ⌘Z and ⇧⌘Z,
Delete, the Graph's letters, the selection bar, legend editing) while a docked Coach lays the room out as a tablet, and
the owner's touch editing is a tablet window's; the room never offers both.
A room in its phone band is as wide as its window, since Coach docks only where the room keeps a tablet's width.

| Role | Who | Can |
|---|---|---|
| `owner` | The account that owns the roadmap, on an app address | Everything |
| `reader` | Anyone on a shared address, anyone an app address loaded someone else's roadmap for, or a demoted owner | Read both views and the step page; Share copies the link; Fork |
| `demo` | The sample roadmap at `#/demo` | The reader's verbs, the sample byline and a coached completion |

`initialView` in `persistence/ViewPrefs.js` chooses the view and returns `{ view, door }`, so the opening
event uses the same branch that chose it:

0. Without WebGL2 every visit opens on the Board. Its door is `no_graph` when the rules below would choose
   the Graph, otherwise the door those rules choose. The saved view choice is preserved.
1. An owner's empty roadmap opens on the Board.
2. A non-empty just-planted roadmap opens on the Graph.
3. A tree gone into through a step opens in the view the person was in, and the roadmap they come back to opens in
   the view they left (doors `tree` and `back`). This holds once, for the room's holder: a reload or a Forward of the
   same entry, and anyone else at it, falls to the rules below.
4. A step link opens on the Board.
5. Non-demo readers of a not-owned or ownership-demoted roadmap open on the Graph, whatever they last chose.
6. Otherwise the saved choice stands, with owners defaulting to the Board and everyone else to the Graph. The
   demo and an owned roadmap opened through a shared address keep their saved choice. A saved `list` reads as
   `board`; `setLastView` never writes it.

Loading does not infer ownership. Until the roadmap arrives the Board stands wherever it would open. The
selected step carries across views. The Board layer stays mounted across switches, so the Board keeps its
scroll, and on phones each column its own; crossing 744px rebuilds the columns.

Share links and the demo mount inside the roadmap room's Shell (`inRoom` on the route's answer), keeping their
URLs; the Shell is their way home and their Sign in. Every room shares one 52px head: the brand mark at the left, the
room tabs as 30px pills at its centre from 744px (they give way toward the mark where the head's end is wider than
its half), and at its end the room's status, the verbs the room publishes and the account seat. Roadmap registers
`signInSeat`: signed out, its seat is a ghost-pill *Sign in*, as a room's with a status is; other rooms keep the
avatar with its Appearance and Settings popover. On a phone the status or the Sign in pill takes the mark's room, and
tabs that do not fit beside the head's ends scroll, the current room's in view.

**The head's verbs.** `room/useHeadVerbs.js` publishes the room's verbs through the Shell's room-actions lease
(`shell/roomActions.jsx`) once the room stands on a roadmap it has read, and releases the lease as the room leaves. An
owner gets Share (an icon), ✦ (an icon, Coach where its switch has it, else Ask AI, its tooltip naming ⌘K) and the
labelled New step, with Activity (A), Export, Settings and Keyboard shortcuts behind the head's ⋯, Keyboard
shortcuts only while a fine pointer may be present. A visitor gets Share and the labelled Fork, after Coach's ✦ where
its switch has Coach. Under 760px the head's ⋯ holds them all. An owner's Share hangs `ShareDialog` from the icon that chose it; from a row of the ⋯, which is gone
as it runs, it stands as the dialog. A visitor's Share copies the link and says so. Settings opens the settings
page on the roadmap's section (`/app/settings#roadmap`). New step's composer, Ask AI and Coach return focus to the
head's control that opened them, or the ⋯ that held it; Activity closes back to the ⋯ (`focusRoomAction`). Share says it
opens a dialog, and Share, ✦ and Activity say whether what they opened stands open (the lease's `popup` and
`expanded`): Share and ✦ are pressed while theirs stands, and the ⋯ while Activity, which it holds, is open.

While the Board is shown, `coverBeneath` in `composerFocus.js` makes everything stacked under its layer inert,
the Graph's overlays and legend included. The identity sits above that layer and stays operable; step detail,
composer and sheet layers cover it. Covered elements stay inert until the last covering layer closes.
The same coverage owner keeps a hidden Board and every closed Graph dock inert. The Graph selection bar
mounts only while the Graph is shown, so none of these hidden controls enter the tab order.

A render failure in the Board reports `roadmap-board` and shows the Graph with focus on the row's chosen
view; choosing Board tries again. Without WebGL2 it shows the design-system crash screen with Reload. A failure
in the row reports `roadmap-identity` and leaves `ViewSwitch` at
the row's position with focus on it: the Shell carries the way home, the camera group is separate, and the
fallback's measured bottom feeds the same insets. Display ⌄ on the row has a boundary of its own: its failure reports
`roadmap-display`, draws no Display and leaves the row, and the view's next showing draws it again. The step and the
composer close on their own failures.
[`OBSERVABILITY.md`](../../../OBSERVABILITY.md) tables every event and failure.

## Loading a roadmap

`room/useRoomLoad.js` loads a tree through its reading, constructs `SkillTree`, reads its steps' states from the domain
(`model/domainReads.js`),
runs layout and installs the render model in `SkillTreeScene` when one is available, then has the reading follow each
change. Without WebGL2 it installs the tree and model with null scene bounds, seeds activity and starts following without
any scene or camera calls. Layout is synchronous and cached by graph structure, effective engine and, for caption-aware
engines, labels. The reading is `room/LatticeReading.js` (`HttpTreeRepository` or the account's device fallback, then
`SyncSession`) everywhere a build does not turn the replica on; where it does, it is `room/ReplicaReading.js` (Reading
the device's copy, below).

The repository judges its own reads, and `BoundaryFailure` says so to any catch above it. A tree whose pointers the server
could not follow (`503 opens-unavailable`) reports `roadmap-opens-load` and falls to the device's copy like any failed read. A server tree whose marks can't be
read reports `roadmap-progress-load` and stops the load, so the room shows the load error and Try again rather than a false
count. A failed activity read reports `roadmap-activity-load` and costs only the feed. A device copy's activity read reports
nothing, as the tree's own read has already told what the server is doing, and its marks are those of the record its
session restores (`loadDeviceMarks`: the private lane's where it holds any, else the steps' seeds), so the room opens on
the marks it keeps and announces none of them as new.

A failed Board load at 744–1023px offers `RecoveryTreeSwitcher` to authenticated account-root navigation,
independently of the failed tree's ownership. Shared routes never offer this door. A signed-out device route
must first establish its unclaimed index row through `LocalTreeRegistry.readList`; a failed read grants no
capability. Where the room reads the device's copy, that row is the anon replica's list holding the roadmap, and the
switcher lists the person's roadmaps as the replica keeps them, the account's and the browser's alike (`listHeld`, the room's
`heldTrees`); before the copy opens it cannot say which are the person's, so the list fails as an account list does, with
Retry list, and reports nothing the copy's own failure has told. Recovery has no current tree, counts, checkmark or edit actions. Account lists use
`listServerTrees` and preserve authoritative empty versus failed responses, without adding device rows.
Device lists strictly read the anonymous index and readable local records. Index, storage and corrupt-record
failures retain Retry list. The existing array-only registry reads retain their contracts.

Opening recovery reads its list with a 15-second account request limit; Retry list repeats that read, while the central Try again repeats only the
requested roadmap load. Search matches available rows, and expand controls appear only for relationships
established by returned openers. A child shown beneath an expanded row is omitted from the flat peers; a child
shared by several expanded rows remains under each proven relationship. Moving an expanded child into the
one-level nested display closes its own expansion, leaving its children available through other expanded rows
or the flat list. Collapse restores flat peers, and search always shows flat matching rows. Rows navigate only
returned IDs. The popover focuses Search, its first action
or Retry list after the read; Escape restores the trigger, outside dismissal preserves the clicked focus,
and late replies cannot reopen it. Browser history supplies Back. New roadmap and the gallery use their existing
navigation callbacks.

After a load through `LatticeReading`, `SyncSession` owns the durable lattice. Local gestures and remote frames both
produce a projection through `graph/useGraphStructure.js` and `scene.applyModel`, and the room's `projectionRef` holds that
projection.

A saved camera is scoped to its layout engine and format. Without one, an owner opens at working zoom over the
frontier and a visitor receives the whole-tree fit and arrival ceremony. The owner's first view reframes as
chrome measurements arrive until the reader moves the camera. A plant from paste or a quest fits the whole tree,
cascades and ends on its one line. A fork opens on its Board and says what happened, counting its own steps. The
scene stays silent unless it is told what to say. Without WebGL2, the planted summary and welcome-back recap
have no Board presentation and are absent; their undrawn states are in the
[consistency ledger](../../../../docs/design/consistency.md).

### Reading the device's copy

[Roadmap on the sync engine](../../../../docs/foundation/roadmap-on-the-engine.md) §8.4 moves the room onto the replica.
A build that sets `VITE_ROADMAP_REPLICA_ROOM=on`, read in one place (`replicaRoom.js`), has the route table hand the room
`replica`, and Settings' export reads the device's copy too (`settings/RoadmapSettingsSection.jsx`). Only roadmap's cutover
and Web Deploy set it: Web Deploy builds the room on exactly when the running server serves roadmap's scopes, as
production's does, so production's room reads the device's copy (`test/products/roadmap/routes.test.js` holds every
other workflow to building it off). Built off, the room and export read as above.
With the switch on, every room reads through `ReplicaReading`, the demo's among them:

- **Scopes.** It subscribes the roadmap's `tree/T` as the room opens (the engine subscribes the account's overlay with
  it, E-3), observes the account's list `self/roadmap` and every scope the domain reads the roadmap through: every roadmap
  of the account where the open one is in the list, else the open one and each roadmap above it (by its `meta.parent`),
  each subscribed as it comes to be read, and read only once the engine has taken that subscription (it reads a scope it
  does not pull as pulled and empty, which would hide a subtree whose roadmap above it is not subscribed yet). It keeps one hold on each scope it observes. The room drops every scope it
  subscribed, once each, and releases every hold, when it leaves; the engine counts a tree's holders, so another reading
  that holds the same roadmap keeps it followed. It reads the engine only through its public API
  (`test/products/roadmap/room/engineBoundary.test.js` holds every `room/` file to that).
- **Opening.** It reads nothing, and tells nothing, until the engine stands for the person whose device it is: an
  engine that holds the browser's anonymous replica stands once the shell has said whether someone is signed in (the
  session's `signedIn`, null until then), as a signed-in person's first visit holds that replica until the engine
  binds their account; where the shell has not said within `FIRST_COPY_MS` (its account read failing, or a sign-in
  question standing), the engine stands as it is, so a device's own copy opens without the network. It opens from what
  the device holds, asking nothing of the network first, once the scopes' stored rows are `loaded`, but only from a
  whole copy: the server's, the first pull of the roadmap's tree scope and, for the person's own, of their overlay of
  it having ended (`firstPullComplete`), or one the device made: it holds the `made:<tree>` row its create wrote, which
  every account change lets go (`forgetReplicaRoom`) (`HeldRoadmap.made`), or the server has sent nothing of it (the domain's `readRoadmap`; signed out, or made offline),
  so a roadmap made here stays read while its scopes boot in any order. Until then the room shows its loading skeleton, so its first view, its
  counts and its Board are decided on the whole roadmap, never on the rows a pull under way has brought. The person's
  own roadmap also waits, while the server answers, for every roadmap its counts read through
  (`ReplicaRoadmap.countsRead`: each its steps open, and theirs); one still unread when the server goes quiet or out
  of reach stands unread on its step. Where the engine cannot reach the server (its `connection` is not `online`, or
  it is paused for auth or an upgrade) and the device holds no whole copy, or the server goes ten seconds without an
  answer (`FIRST_COPY_MS`, from one answer to the next, so a long pull that keeps answering is waited for), the room
  shows its load error and Try again, as a failed read does. A roadmap the server does not serve, one the device holds
  nothing of, a hidden subtree (§5) and a root whose meta has not arrived (D-3) are in no address once the server has
  answered for it: the same load error.
- **Shapes.** `room/ReplicaRoadmap.js` is the room's edge: each roadmap's records (`HeldRoadmap`: its tree scope as
  drawn and as stored, which keeps a step under a delete the person can still undo, and `HeldRoadmap.copy` the readers
  the domain takes them through) are read by the domain's `readRoadmap` into a `RoadmapTree` (its steps, links, meta and
  kinds, and the owner's marks and pointers, a mark dated by the server once no queued entry still changes its record,
  the snapshot's `pending`), the domain's `RoadmapAccount` reads them, and the open roadmap comes out as the tree data
  `LatticeReading` hands on: present steps in authored order, each following what `FollowGraph` reads it follows through
  absent steps (D-5), a step's `opening` from the account's `openingsOf`, the kinds that own their hue (`LegendRead`),
  its name and `TreePlace` from where the account locates it, the owner's marks with the dates `RoadmapAccount.progress`
  reads, the owner's workspace from the overlay, the guides above from `RoadmapAccount.guides` (`useRoomGuide` asks the
  server nothing), and the switcher's and the sheet's list in the order of `RoadmapAccount.list`. A reader's roadmap is
  read without its overlay: the room shows a reader the owner's marks. It decides nothing: a rule it would need belongs
  in `domain/`.
- **Following.** Each publication of an observed scope is read once it has reached every observation; a roadmap whose
  records did not change answers the reading it answered before. A changed one stands through the room's `onTreeChanged`;
  the owner's marks go to `RoomProgress.adoptRemote`, as another device's do, and the workspace and guides are seated
  again. A roadmap that stops standing while the room is open keeps its last picture; the next load says it is not there.
  The room's activity feed is the server's (`GET /v1/trees/{id}/activity`), asked only where the server holds the
  roadmap (`served`): a reader's, or one of the account's, whose failed read reports once a visit
  (`roadmap-activity-load`). A browser's own roadmap signed out, which the server never held, asks nothing and shows no
  feed.
- **Landing.** On the person's own roadmap the reading reads what the device tells of their changes that met another
  device's (§6), the domain's `landingOf`, as the room opens and after each change; `ReplicaReading.landing` puts each in
  the room's names, a line a step: the step their edit brought back, or the step they made or linked that now follows
  past a step deleted elsewhere before their link landed. The device keeps nothing of a step deleted elsewhere
  (engine.md §7.5), so a deleted step is named from the note, which took its name when the person made the step or link. `room/useRoomLanding.js` holds each line for the rest of the visit and shows it
  (flow 48, `copy.js` `landingNote`) under the step's card on the Board (`ColumnCards`, counted in the card's slot of the
  run) and under the step page's toolbar. The first time either shows it, half of it in view on a Board no step page or
  composer covers, or the page open on its step, the reading's `tell` writes the domain's `ClearLanding` out of the Undo
  stack and the room emits `roadmap_landing`; a later opening is quiet. A line no approved words say, a step that
  follows nothing past the deleted one or past one the note holds no name of, stays in the note untold. A read
  that throws reports `roadmap-replica-landing` once and tells nothing that visit; the room reads on. Every write of the
  note lets go of what has landed and says nothing (`readNote`), `DeleteRoadmap` takes the notes of the roadmap and its
  subtrees, and a room that finds its roadmap gone as it opens, or sees the person's own roadmap leave their list,
  writes `ClearLanding`, which lets the whole note go where the domain reads the roadmap gone from the list.
- **Status.** The Saving, Saved and Offline line is the room's own (`room/useRoomSaving.js`), read from the engine:
  `ReplicaReading` answers `subscribeStatus` and `statusSnapshot` in the shape `SyncSession` does, from the engine's
  `connection` and its auth and upgrade stops (Offline while the browser reports no network, and after the grace while
  the server goes unanswered), and the `outbox` counts of `tree/T` and its overlay the server has not taken, ready or
  sent, those a command predicts into them included. It never says refused: what cannot land waits in Kept here.
- **Kept here.** Roadmap's session (`RoadmapSession.jsx`, the route table's `session` where the switch is on) mounts
  `kept/KeptHere.jsx` beside the step draft's provider, above every room. It reads roadmap's notices in every scope through
  the engine (`useSyncNotices`), a forgotten roadmap's `scope-dead` among them, and `kept/KeptChanges.js` reads each through
  the domain's `cannotLand` into a kept change: its reason, its title (its own words, else the name the device last read
  of it in its roadmap) and every word it holds. After them come the records the carry-over set aside in the active
  replica's ledger rows (the domain's `carriedKept`), each named by its own words or by the step or roadmap it belonged to. While the list shows a change, the session offers the shell's account
  menu `Kept here · N` (flow 49.06, `useAccountRowOffer`), N the list's count. Choosing it opens `kept/KeptList.jsx`, on the document's body: in a window of
  1024px and wider a dialog, the list beside the change it selected with Copy (49.01); below, a page of the list with its count
  and Close (49.02), a page of a change with Copy, Copied, or Copy failed and Select text, and Discard (49.03, 49.05,
  49.08), and Discard's one question on a page of its own (49.04). Discard dismisses the notice, or lets the ledger go of
  a carried record (`DiscardKept`); the list closes when it holds nothing. The boards do not draw, so the list does not build: a layout for 744–1023px (the pages show there),
  Discard and a copy's outcome in a window from 1024px, the empty list, a change with no words of its own (a mark, a pointer, a link
  between steps) and a record the carry-over kept whole past its bound (`pastBound`, §8.2); the last two are neither
  listed nor counted. Each change that cannot land is told once (`roadmap_write_cannot_land`), and a notice no rule lists reports
  `roadmap-kept-unexpected` once, `kept/toldNotices.js` keeping the told ids for the page load and, where the browser
  keeps storage, the ids of the told notices and carried records the engine still holds. A Discard the engine answers `false`, the notice no
  longer held, closes the change quietly.
- **Sign-in and sign-out (flow 50).** The engine's lineage rule adds the roadmaps made signed out to an account that
  holds none without asking. Where it holds some, the shell asks *Add your roadmaps?* in roadmap's words
  (`carry/accountChange.js`, through the route table's `sync` group): every roadmap the signed-out work changes, as its
  Discard takes all of it, in the order the browser first changed them, a subtree's work its root's: the browser's own by
  name, and another's, such as one whose step the person marked as a reader, as "{roadmap} · N changes", named as the
  anon replica holds it and never from another replica. A roadmap made and deleted signed out goes unnamed; work that
  changes no roadmap of the browser's own is added without asking, its Coach conversations with it. Coach's conversations
  and proposals are records of the same work, in the anon replica's `self/roadmap`, so one answer takes them with the
  roadmaps they name, whose ids they keep. Where the work holds conversations the question is *Add to your account?*
  (Roadmap Coach 10.4) instead, one sentence counting the browser's own roadmaps, its conversations that still stand and
  the changes to another's roadmaps, which its Discard asks again in the same count. At sign-out, where every unsent change is roadmap's,
  the shell asks *Keep unsent changes?* with each roadmap they change and how many, and with the account's roadmaps the
  old stores still hold (§8.2) and their changes, asked where only those wait; any other sign-out keeps the shell's words.
  A change is one act of the person's, the engine's entries of one gesture: making a roadmap, which writes its record and
  its first words, is one change, and so is a gesture composed over several scopes; an old roadmap no server holds yet is
  one change, and each of its marks and workspace items another. Escape
  cancels either: a cancelled sign-in signs the account out and leaves the work on the browser, unsent. Each step is
  told (`roadmap_signin`, `roadmap_signout`). `claimLocalTrees` claims nothing here. A sign-in's Discard is noted in
  `CarryNotes` as the person answers, before the sign-in starts, by roadmap ids and digests alone; once the sign-in
  completes bound to that account it takes the legend, the ledgers and the last place of each roadmap that work wrote and
  no replica holds any more, and the old stores of each roadmap the carry-over carried into that work whose ledger the
  account's replica does not hold, while they hold what they held as the question was asked (`finishSignInDiscard`): the
  page does it once the sign-in is answered (`forgetDiscarded`), and the next load's carry-over where the tab closed
  first, each under the carry-over's lock, so the take is told once. Add and a cancel let the note go and take none.
- **Sign-out.** Roadmap's `forgetDevice` runs the same module's sweep after the engine's sign-out, Keep or Discard, an
  account replacement or a closure, and again at the next start where one was cut short: it takes every `landing:*`
  device row from each replica the device holds (Keep leaves the account's dormant replica with its device rows), the
  told notice ids, and the legend, the return and milestone ledgers, the last place and the share residue of every
  roadmap but the anonymous ones (the anon replica's and those it reads, and the old index's rows that name nobody,
  `persistence/deviceResidue.js`). It leaves the stores roadmap's own sync wrote to the carry-over (INV-4), but where the
  account's replica went with a Discard: then it takes the old roadmaps that sign-out's question named, while they hold
  what it counted (`CarryNotes.counted`, noted as the person answers Discard), or for a closure every one whose index
  row names the account. What Keep holds for the next sign-in, unsent work, kept notices and the carry-over's ledger, the
  engine keeps; Discard takes the ledger with its replica.
- **Readers.** A roadmap not in the account's list is someone else's: the room reads it as a reader, with its owner's
  marks from `GET /v1/trees/{id}/progress` (§7, a read that stays) or the steps' seeds where that read fails, the failure
  reported once a visit (`roadmap-progress-load`, through a repository that knows the server keeps the roadmap, `served`,
  as the activity read's does, Following above). The replica holds none of
  the owner's marks of a subtree, so a step that owns one stands on what that read's `subtrees` says the subtree has come
  to (`HttpTreeRepository.loadProgress`, then `ReplicaRoadmap.seedOf`), the pill and its words as the room with the switch off
  shows them, through every change the room follows until its next load; one the read says nothing of, or whose read fails,
  stands `unread`. No subtree is subscribed for it. A link to a readable roadmap opens it this way signed in or not (the
  anon replica pulls the readable trees it opens), its tree scope and each roadmap's above it subscribed as the room opens
  and dropped as it leaves; a subtree's door is a new room, so the subtree is subscribed as the person goes in. A
  signed-in reader's own overlay of the roadmap comes with its tree scope (E-3), where their own marks live; the room
  shows the owner's, and offers a reader no mark. A roadmap the person may not read, a private one a stranger opens among
  them, is in no address: the load error.
- **The demo.** The sample at `#/demo` is a public roadmap of the house account (§7, §8.1), and its room opens as a
  reader's does, whoever's list holds it: its tree scope subscribed as the room opens and dropped as it leaves, each
  subtree its steps own standing on what `GET /v1/trees/{id}/progress` says, and the server's activity feed. Its marks
  are the demo's stage (`stagedMarks` in `demo/demoStage.js`) in place of its owner's, as with the switch off, so its
  coach finds Rig the boat yourself the one step up next, and a visitor's marks live in the room alone. It asks nothing
  of a route §7 retires.
- **When it cannot be shown.** The room shows its load error, and the reading tells why (`roadmap_load`, `UNSHOWN`), once
  a visit: the readings a sign-in or Try again runs share the room's note that it told. The copy could not open
  (`unkept`), did not open within `FIRST_COPY_MS` (`unopened`), holds no roadmap the person may read here (`missing`), or
  no answer came before the device held a whole copy (`unanswered`). A room that leaves while the engine takes a subscription drops it as it leaves, and the
  engine keeps the roadmap closed when it answers. A browser that keeps nothing (no IndexedDB) has no copy to open and is
  not supported ([the web as a device](../../../../docs/foundation/web-device-parity.md) §7): a reader there is shown the
  load error, in the words the approved room boards give a roadmap that cannot be loaded.
- **Births.** A roadmap is born through the domain on the replica the engine holds active (`room/ReplicaBirth.js`): the
  blank birth and a pasted plan (`paste/NewTreeBirth.jsx`) and a quest (`quests/QuestShelf.jsx`) are `CreateRoadmap`, with
  a plan's legend of its own in place of the genesis kinds and the steps it brings done then marked, signed out in the
  browser's anon replica (§5 Signed out) and signed in in the account's, which the engine sends; nothing goes to
  `POST /v1/trees` or the old stores. A birth answers its roadmap once the creation commits, and whether it was born in
  the anon replica as the engine stood before it: marking the done steps is a second commit, and a refusal or failure
  there reports `marks` and costs the marks alone, so a retry never makes a second roadmap. A birth that plants nothing
  throws a `BirthFailure` with a bounded reason, `unkept`, `unopened` or `refused`, which the door's
  `roadmap_board_create` carries; only `unopened` and `marks` report. A browser whose copy could not open is told before
  anyone types, signed in or not, as the room with the switch off tells a browser that will not keep a plan. `#/app` with no roadmap named goes to
  the newest of the person's list as the replica keeps it (`ReplicaReading.followRoadmaps`), or to the quests, once the
  device can say what each roadmap is. Where the copy does not open within `FIRST_COPY_MS` the reading tells why
  (`roadmap_load`) and the door waits, going once the copy opens, however late; where the copy cannot open at all it
  cannot say which, so it stays.
- **The person's roadmaps outside the room.** The home card and the landing offer the newest of the person's roadmaps
  back through `useYourRoadmaps` (`resume.js`), which reads the copy's list (`ReplicaReading.followRoadmaps`, a reading
  of no roadmap) once the device can say what each roadmap is, and again as it changes: the account's signed in and the
  browser's own signed out, where with the switch off they read `GET /v1/trees` signed in alone. It loads the reading with its
  first use, so neither surface carries the room's modules where the switch is off; the landing's cache of the list
  still stands for the first paint of a person signed in. A list the copy has not read is unread, not empty: the home
  card and the landing keep what they held, so the cache stands and nothing overwrites it, and the landing's chrome
  waits on the copy as it waits on the server's list with the switch off, signed out too, until the copy lists the roadmaps, does not open within
  `FIRST_COPY_MS`, or cannot open at all; a copy that opens after its bound is listed then. The demo's coach reads the
  copy's list to know whether a person signed in owns a roadmap. Each row carries the hue most of its roadmap's steps
  wear as `dominantKind` (the domain's `listing`, as `GET /v1/trees` names it), none while the device has not read it.
  The rows run newest first by the server's last receipt of each roadmap or, of one the server has received nothing of,
  as every one signed out, by the newest stamp the browser holds of it (`stampedAt`).
- **Writes.** `ReplicaReading` is the room's write door: the kit's `ActionRunner` over the engine, and
  `room/ReplicaSession.js` over it, which on the person's own roadmap stands in `sessionRef` where roadmap's own session
  stands and takes the slice of its calls the room's write paths make. The owner's screens and events are those of the room with the
  switch off (`SkillTreeView.replica.browser.test.js`), but for a roadmap's own deletion, held (The switcher's delete, below).
  - *Out of the Undo stack, as with the switch off:* the owner's marks are each step's `Complete` or `Reset` (whether a step's pointer
    opens a standing roadmap read from the account, as the domain asks); a roadmap's name, from the room or a switcher's
    row, is `WriteRoadmap`, and a subtree's is its owning step's label (`ChangeStep`); the guide is `WriteRoadmap`, the
    share dialog's visibility `SetVisibility`; the workspace's edits go through `ReplicaWorkspace`, subtasks and links by
    the domain's workspace actions and the note through the kit's one draft of it, saved in place. Each such act is
    released at once, so the engine keeps no Undo of it.
  - *Gestures:* `dispatch(gesture)` as with the switch off, each one or more of the domain's acts. They are decided first over what
    the replica holds (`ReplicaSession.decide`, the kit runner's `decideAct` and gone check, each act on its own, before
    anything is written): a gesture the domain refuses is null, so the room shows what it shows with the switch off for
    that gesture's failure, and its refusal is said in that room's words where there are some. Then they are written as one
    composed act (`runner.runComposed`, domain-kit.md §9.7), each part reading what the parts before it plan; a part
    refused there writes nothing of the gesture. The receipt's `landed` answers the parts' results once the act was
    taken, and the room says a gesture's success (its toast, its `saved` event, its activity line) only then (`onceLanded` in
    `board/acts.js`, at once on roadmap's own session). A paste's steps are pulsed and told under the ids the domain
    gave them, from the import's result. A new step is `CreateStep` under the id the room minted for it, so the room
    selects and reveals it as with the switch off; a change of its words, kind or web links `ChangeStep`, a reorder `MoveStep` below the sibling
    the drop names, a delete `DeleteStep`, links `ChangePrerequisites` on the step they lead to, a paste `ImportSteps`
    under the step it lands beneath and its new kinds `CreateKind` after; an edit of a step's words and prerequisites, a
    link moved to another step and a gesture on several steps are each act in turn, parts of the one act. The legend's kinds are
    `CreateKind`, `ChangeKind`, `RecolourKind` and `DeleteKind`; the tree a step opens `SetPointer` or `ClearPointer`,
    its picker listing the person's roadmaps as the replica keeps them and reading an address there too: one of theirs
    from the room's reading, and any other by a reading of its own (`ReplicaReading.readCard`), which subscribes the
    roadmap while it reads it, as a reader's room does, where the picker with the switch off asks `GET /v1/trees/{id}` (§7 retires it);
    reads of one address while its reading is out share that reading (`heldTrees.read` in `room/useRoomLoad.js`).
    The copy names no author, so a roadmap the person can only read is said as readable, without whose.
  - *Undo:* a receipt, on the stack or kept out of it, holds a gesture's one act and that act's Undo handle, and its Undo
    (`revert`) is that act's Undo, every part of it; ⌘Z and ⇧⌘Z walk the session's stack of receipts over `runner.undo`
    and `runner.redo`, each by the Undo handle its receipt or its Redo carries, so every Undo is asked with the checks its
    act named (a kind brought back onto a hue another kind wears is refused), bumping `receiptVersion` as roadmap's own
    session does. A
    step's held delete stays the room's own hold until it is released, and an act the engine still holds is cancelled in
    place. Each act leaves the engine's journal (`runner.release`) as its receipt leaves the stacks. A toast's Undo
    (`revert`) answers what it came to once the engine has settled it, and keeps the Undo's own act until then, since
    the engine forgets an Undo whose act it let go of. The signed-out browser's own copy sends nothing, so no server
    settles its Undos (the session's `settles`): there an Undo is final as the device draws it, and its act is kept
    until the room closes. What each Undo and Redo came to (`inverseOutcome`: `applied`,
    `skipped`, `unavailable`) is emitted as `roadmap_undo` once the engine knows: from the moment it is asked, the
    reading's every change asks the session to follow the ones the server still settles (`followInverses`).
  - *Refusals and failures:* a write the domain refuses is said in the words of the room with the switch off where there are some (a roadmap at its
    cap, a link that would close a loop) and emits `roadmap_write_refused`; a mark it refuses marks nothing. One the
    store does not take reports `roadmap-replica-write`, its one report: the doors above it (the switcher's rename and
    delete, the share dialog's visibility) hear a `BoundaryFailure` and say their own failure without reporting it. One a
    sign-in or a sign-out overtook, as one the back/forward cache held while another tab moved the seat, lands nothing
    (the engine's `ReplicaChanged`) and `reportRoadmapFailure` reports it at no door.
  - *Roadmap Coach:* its tool host (`coach/toolHost.js`, Roadmap Coach §6) writes through these doors and no other: a
    direct write's structure act as the room's gesture (`CreateNode`, `EditNode`, which carries a step's web links and
    the labels of items it adds to the end of the step's checklist, `AddSubtask` parts of the same act, or `AddEdge`),
    its receipt on the session's stack. A write of the person's own overlay alone keeps its receipt out of the stack, as
    the room's own marks and workspace edits are, so ⌘Z never reaches it, until it is reverted or the room closes: a
    mark through `markUndoably`, which decides and writes it as the owner's marks, and items added to a checklist with no
    change of the step through `keepUndoably`, which writes the gesture as `dispatch` does.
    A new step's id is drawn by `mintStepId`. A write the door refused, or wrote nothing of, is no success: the host
    answers `roadmap-not-ready` or `no-change` and lets its receipt go (`forget`), so the person's next ⌘Z reaches their own
    act. The Undo of either kind is `revert` of its receipt, which spares a later write of the same field, and a mark the
    person set since. A write that landed tells the room's Activity, which the host takes as a collaborator, the row the
    Board tells of the same change, silently: a new name alone, as the room tells none of a step's words, a new step, a
    link or a subtask, and a mark's rows come as the room adopts the copy's marks. It emits none of the room's gesture
    events. The page's Coach (`coach/roadmapCoach.js`) builds one host for each turn it runs, over the room that handed
    itself to it (`enterRoom`): the room's reading, the steps under its Board's held delete, which the copy still draws
    until the hold ends, and a reader's marks make the standing roadmap the host reads (`coach/roomStanding.js`), and its
    session takes the writes. `coach/README.md` says how a turn runs and what the page's Coach offers a screen. Coach
    stands behind `COACH_ON` (`coach/coachSwitch.js`), where the room draws it ([Roadmap Coach in the room](#roadmap-coach-in-the-room)).
  - Such a room draws no presence and hands its session neither to a reconnect nor to a claim of the device's trees: the
    engine reconnects, and its lineage rule takes what the device holds at sign-in.
- **Export.** The head's Export writes the room's picture (below), here `ReplicaRoadmap.seed` and the owner's marks.
  Settings' export (`readReplicaRoadmaps` in `settings/exportArchive.js`) opens a reading of no roadmap, which subscribes and
  holds what it reads as any reading does and lets go when the export ends, and asks nothing of the server itself:
  `readEveryRoadmap` waits until the device has read the person's list and every roadmap in it, or, where the engine
  cannot reach the server, until the device's stored rows are loaded, while the server answers within `FIRST_COPY_MS` of
  its last answer. Each root of the list is
  then a file from `ReplicaRoadmap.seedOf` and `marksOf`, the reads the room opens a roadmap from; one the device has not
  read stays out, and a copy that does not open is the export's error. For the same records the file is the one the
  export with the switch off makes, but where the replica reads them otherwise: steps in their authored order (`ord`, born, id) where the
  rooms' routes send them in id order, so siblings and a step's first prerequisite follow the roadmap's order; a step that
  followed a step deleted elsewhere follows what that step followed (D-5) where the rooms' routes drop the link; and a step
  is done by the owner's mark alone, as the room shows it, where that export falls back to the steps' seed `status`
  for a roadmap the owner never marked.

## A step that opens a tree

A step opens a tree two ways: it owns a subtree (below), or it points at another tree of its owner's. The pointer is the
node register `opens`; what either comes to is an `Opening` (`model/Opening.js`): the opened tree's title, whether it is
complete, done of total and whether it leads back, or that nothing of the owner's stands at the other end. A step that
owns a subtree opens it whatever its pointer holds (`Opening.owned`, `owned: true`). `GET /v1/trees/{id}` answers the openings to the owner, the
repository builds them, and `LatticeReading` stands them on every projection it hands on (`Openings.onto`), so each such
step carries its `opening` through every tree built from it. Only the owner's room stands pointers: a reader, a shared
address and the demo see a step that points at a tree as an ordinary one. A tree that lives only on this device is answered by the device instead (below). Until the session has joined the server's state the load is the newer word: a step it
named opens that tree and a step it did not opens none, whatever an older copy on the device holds. From then on the
projection's pointer decides, and one the load read nothing of is `unread`. A pointer this device wrote and the server
has not confirmed (`SyncSession.ownPointers`) stands over the load before the join too, as any own write does. A tree
chosen in the picker stands at once as the picker knew it (`Opening.chosen`, `provisional`, held by the room per step
and tree) until the server's read replaces it. Nothing pushes an opening. A pointer the room has no read facts of is
read once the server has confirmed it, on the session's confirmation (`onConfirmed`: this device's ack, a peer's frame,
a graft), after 600 ms and within ten seconds; a read that fails, or still says nothing of it, waits for the next
confirmation or reconnect, and the same round asks nothing twice. A load that read none at all (the device's own copy,
a `503`) leaves every pointer `unread` and asks nothing more.

The device's copy of a server roadmap holds its pointers, the ids of the trees its steps open, in the stored lattice,
and nothing else of those trees. Where the room reads roadmap's own sync, it goes when the account that held the device signs
out or another signs in (`forgetDeviceTrees`), and a lapsed session keeps it.

**On the device.** A tree that lives only on this device (`LocalTreeRegistry.onDevice`: a row its holder sees that no
account has claimed) opens trees on this device. `model/OpenedTrees.js` holds the server's rule (`OpenedTrees` in
`backend/products/roadmap/domain`, whose cases its tests run): a step that opens one of these trees is complete exactly
when that tree is, its mark set aside, and any other step, one whose pointer names a tree not among them included,
follows its mark; a tree is complete when it holds a step and every step is, the least the rule allows, so a loop never
completes. The rule is the same; what it reads as marks differs. `readDeviceTrees` (`sync/localTrees.js`) reads every
such tree from the device store with the marks its room shows: the private lane's where it holds any, else its steps'
seeds, which the server never counts. A claim sends what the device showed (`SyncSession.adoptSeeds`): a step done by
its seed goes up as the person's mark, stamped as any mark made here, so the account's count is the device's. The room
works out its openings from them as it opens and whenever a pointer of its own changes, with its own steps as they
stand; a loop is a tree that leads back to this one. Its projection is the device's own word, so its pointers always
decide. A pointer at a tree the device does not hold this way, a server tree, someone else's or a removed one, is not
found. A record that does not join stands `unread` and degrades only itself: it is reported once as
`roadmap-device-opens-read` (`name: corrupt`), a pointer at it is unread, it is never complete, it opens nothing and the
picker leaves it out, while the rest are read. A device that cannot read its trees at all (its database will not open,
or a record cannot be read) reports the same under the name of what failed and leaves every pointer `unread` until a
pointer changes or the room loads again. Once a claim takes the tree to the account, in this tab or another (the claims
channel, `onTreeClaimed`), the room stops reading the device, and the facts it holds stand until the server's replace
them.

The domain's `completedOf` (`domain/account.js`, which `model/domainReads.js` reads the room's tree through) is the one
rule: a step that opens a tree is complete exactly when that tree is, whatever its mark and its prerequisites, and one
whose pointer leads nowhere follows its mark. No hand marks a step that opens or owns a tree, its pointer leading
nowhere or its subtree gone or not, as the domain writes no mark on one (`takesMark`, `model/domainReads.js`, the domain's
`EffectsRead.marks`, over the room's records, which carry the subtree a step owns as `owns`): no door
offers Complete or Reset on it, `markDoneTargets` leaves it out, and `RoomProgress.mark` changes and sends nothing for
one. A mark that such a step already holds, made before the pointer arrived, is set aside
(`SyncSession.owedFrames`): it stays on the device as it is, and while the lattice record holds a pointer it is not sent
and not counted as unsent, in the outbox, in the status the room shows or in what keeps a refusal standing. Nothing
else changes for it: no reconnect, no rebaseline, and Discard and Undo are what they are without it. When the pointer
goes, or once the room has found that it leads to no tree (`SyncSession.pointersLeadNowhere`, told on every projection
it stands: the device's rule on a device tree, the server's facts on any other, and at a claim what the device found),
the mark is an ordinary unsent one again and goes with the next flush, as the server records a mark on a step whose
pointer is not valid. A pointer nothing was read of keeps its mark aside. The return ledger and the milestones read
the same completed set. A roadmap with an `unread` opening does not know that set, so it recomputes nothing: it adds
the person's own marks to what the ledger holds, and a load in that state leaves the ledger as it was.

| Surface | What it shows of the tree |
|---|---|
| Card | A pill between the reason and the excerpt: done of total with a bar, *No steps*, *Loops back* or *Not found*, led by the tree's title where it differs from the step's. A press on it goes in. On phones an Up next card's swipe reveals Open in place of Complete |
| C on a card | Completes nothing: a toast says what completes the step, with Open tree where the tree can be gone into. A tree that is not found has the toast without the action, and an `unread` one has no toast |
| Step page | The meta line's count says how far the tree is (or that it loops back, or that nothing is at the other end); the step's verb is Open tree, ink while going in is the next thing to do, and no Complete or Reset |
| Graph node | The tree's mark at its centre (a loop's, or an alert where nothing is found) and done of total on the sub-task arc |
| Blank-step naming panel | Done of total, and Open tree in place of Complete |

An `unread` opening shows the mark and Open tree and says nothing else: no pill, no row, no words. `Opening.leads`
says whether a door can lead there. A dangling one (`Not found`) and a step that opens the tree it stands in have no
door on any surface: the pill has no chevron and opens the step, and no Open tree, swipe or toast action is offered. Such a step keeps its tree's mark and its loop's words.

Roadmap reads only the shell's accepted location. Step addresses, same-URL selection entries and tree
visits share its index; native Back/Forward targets do not reach room subscribers before acceptance.
Step opening/closing, view switches, tree doors, sheet destinations and current-tree deletion enter
through one shell navigation request before changing local state, history metadata or events. Nested
adapters receive that request's transaction. Tree entry writes the old entry's metadata, the destination
and its arrival metadata before publishing. Stale-step removal and a transferred local tree's identity
remap are system replacements. The product currently registers no navigation guard.

`room/useTreeVisit.js` goes in and comes back. Going in pushes `#/app/<treeId>`, or the share's `#/t/<treeId>` for a
subtree gone into from a share; the entry of the tree gone into names the roadmap the person came from, and the entry
they left keeps the step they went through, and whether that step owns the tree (a subtree's visit, above). Both are history state, never
tree data, so a direct link has no way back, a chain pops one tree per press and the browser's Back reads what the chip
reads. A history entry outlives a sign-out, so it holds ids and a view and no title. The room acts on it only for its
holder (`useRoomHolder` in `room/useRoomAuthority.js`, the one answer to who holds the room, `{ place }`): on a tree
that lives only on this device, whoever is at the device, signed in or not (`place: 'device'`), until a claim takes the
tree to the account and the hook asks again; on any other, the account that holds the room as its owner, once the server
has answered for it in this document (`confirmed` in the shell's auth context; a page that starts with no connection
stands on the cached account, which is not one) (`place: 'account'`). Where the room reads the device's copy, the
engine's binding answers instead (whether the active replica is bound): the owner's roadmap in the browser's anon replica is whoever's at the
device (`place: 'device'`) until a sign-in's lineage rule takes it to an account, and one in a replica bound to the
account is the account's, with no connection and through a lapse too, as its copy is; no index is read. The way back
shows where this device's index keeps the roadmap it leads to for that holder, under the title the index keeps: as that
account's (`LocalTreeRegistry.owned`), or as a tree that lives only here (`onDevice`); `open` writes that row for the
roadmap it leaves before it navigates, as its session may not have stored anything yet. Where the room reads the
device's copy the title is the holder's list there (`heldCard`, the reading's `card`) and `open` writes nothing, as the
old index is the carry-over's alone (§8.2). Without a holder there is no way back, no carried view or step, no door
into a tree by a pointer and no event; a subtree's are anyone's who reads it (A subtree, below). So on a tree the server
keeps, a lapsed session, its copy on a device with nobody signed in and a start with no connection, and anywhere a reader,
keep a pointer's tree mark and go nowhere; on a tree that lives only on
this device the person at it holds it through a lapse. An arrival is settled as the room
opens: the step and the view leave the entry, which keeps the roadmap it was reached from, so a reload shows the way
back and is otherwise an ordinary visit. The identity row shows the way back as a chip in its first slot from 744px, and
as a chevron with the roadmap's title over the tree's on phones. Coming back mounts the roadmap again, so it loads
again; the step gone through is selected and brought into view, and on the Board its card wakes. A step that was open
on the entry come back to opens as one reached by going back. Surfaces that render a step reach `open` through the
`TreeDoor` context (`useTreeDoor`); the toast a C raises takes it from the Board's acts. Each names its door from
`TREE_DOORS`, and `open` refuses any other. Every event of a visit says where its holder acts (`place`).

One door leads up. The guide's note names the trees whose guides stand above this one, and a press on a name goes into
that tree by the door `guide`. No step here opens it, so `open` is given the tree and the entry left names no step:
the tree gone into shows the way back, and coming back restores the view, selects nothing and is said once, as any
return is.

### A subtree

A subtree is a tree one step of another tree owns (`backend/SPEC.md`, Model, Subtrees). Where a tree sits is a `TreePlace`
(`model/Opening.js`) the tree read answers anyone who may read it: its root, its parent and the step there that owns it,
the path of steps from its root down, each with its tree's name, and its depth. `HttpTreeRepository.loadTree` refuses a
read that does not say it, as a read that is not a tree (`roadmap-tree-load`); a copy from the device says nothing of it,
so the room takes such a tree for a root. `useRoomLoad` hands it on as `treePlace`.

The subtree a step owns stands on the step for every role, owner, reader, shared address and demotion alike: the node
read's `subtree: {id, done, total, state}` (`Openings.fromWire`), or `{id}` alone where the owner's trees could not be
followed, which stands unread. A room that is not its owner's takes the subtrees and no pointer (`subtreesAlone`). The
session adds what it is told since the load (`SyncSession.subtrees()`, step → `{id, depth, fresh}`): a `subtree` frame
says a step has just come to own a new, so empty, subtree, and each subscribe answer's `subtrees` is the server's word on
which steps own one. A subtree the load did not read stands unread until the room reads the tree again, as for a
pointer, which only a room the server answers as the tree's writer does: what a reader is told of a subtree waits on the
owner's trees being followed, so a reader's room waits for its next load. Such a step completes with its subtree, takes
no hand mark and wears the tree's marks on every surface the pointer's opening does, with the subtree's own words where
the board draws them: Open subtree for Open tree, and on the step page how far it is in the meta line (*No steps yet*,
*1 of 1 done*) with Open subtree as its verb. A reader gets that verb too. Its ⋯ holds no tree verbs: its pointer takes
no write, so nothing is attached, changed or detached there.

The doors lead into a subtree for anyone who reads the roadmap, holder or not (`useTreeVisit` with `visitor`: a room that
reads a tree that is not its own, demo aside): on the app's address for the app's rooms, on the share's (`#/t/<id>`)
for a share's. The entries record that the step owns the tree gone into (`subtree`), and the subtree's way back is where
it sits: the chip names its parent (`TreePlace.up`), and its press goes back through the history where the person came
down that step, else up to the parent with that step open, arrived at as a return through it is. So a link to a
subtree leads up to its owning step. Going in emits `roadmap_subtree_open` and coming back up `roadmap_subtree_back`,
each with `role`.

Inside a subtree the room offers no switcher, no roadmap sheet, no Share and no Fork, and a milestone offers no share:
a subtree is shared and forked as its root is. Its name is its owning step's label, which only the parent's room writes:
its session never stamps the title register (`renameTree` answers false), so a rename takes `PATCH /v1/trees/{id}`,
and it keeps no row of the device's index, which lists roots. The share dialog of a root whose steps own subtrees says in
each of its sentences that whoever reads the root reads them too.

### Attaching, changing and detaching

The person who holds the tree makes the pointer through the step page's ⋯: the same holder a tree visit
acts for, where the roadmap's session can take a write (loaded, and not rebaselining). The room hands the step
`treeActs` (`{ view, trees, set, lapsed }`) for that person and null for anyone else, so a reader, and on a tree the
server keeps its copy with nobody signed in and a lapsed session, see no control. `trees` reads the trees where the holder's lives (`place`). With it ⋯ offers Attach a tree on a
step that opens no tree, and Change tree and Detach tree on one that does, `unread` included.

Attach a tree and Change tree open `TreePicker`: a nested dialog over the step page from 744px and a full-screen page over the Shell
on phones, with the field and the commit in the reach band. `TreeChoices` is its model: the person's roadmaps on the
server but the one they are in (`listServerTrees`, the switcher's order; where the room reads the device's copy, the
replica's, in the same order), one choice, the tree the step opens
arriving chosen, and Find a tree narrowing by title as the prerequisites picker does. On a tree that lives only on this
device the rows are this device's trees but the one they are in, newest first, done of total worked out on the device
(`listDeviceTrees`), each tagged *on this device* as the switcher tags them; the context says how many trees are on this
device, and with nobody signed in the closing line says what signing in adds where the fork line stands, with no line
for a signed-in person on such a tree until its claim lands. There an address names a roadmap only where it is one of
this device's (`readDeviceTreeCard`, no request made), and any other reads as one the picker cannot read; nothing is
blocked or forked. A device read that fails is a list that could not be read, *Couldn’t load your trees* with Try again,
reported once as `roadmap-device-opens-read` and not again by the picker. Attach acts only on a chosen row
on screen. Only this app's address (`pastedTreeId`: `<origin>/t/<id>` or `<origin>/#/app/<id>`, the scheme and a step
optional) or a bare tree id (`t_` and sixteen lowercase hex characters, the id the server mints) names a roadmap; any
other text only filters and sends nothing. One of theirs selects its row. Any other is read once it was pasted or the
field has been still for 300 ms, and once per id (`readTreeCard`; where the room reads the device's copy, from the copy, Reading the
device's copy): a read that answered stands for its id, and where the room reads the device's copy, an id asked again
before its read answers shares that one reading. A roadmap they can only read is the one blocked row
and Fork tree is the only commit, and one they cannot read says so. Fork runs `ForkDoor`, which hands the copy back
instead of opening it; the list is read again and the copy is a row to choose, so attaching stays its own act. A list
that cannot be read says *Couldn’t load your trees* with Try again; an address whose read failed says *Couldn’t load
this roadmap* with Try again in its place, the rest of the picker standing. Each reports `roadmap-tree-picker-load`
with its read and reason. A 401 on either read is the room's lapse (`treeActs.lapsed`, the path a refused write takes),
with no Try again.

One line under the rows says what happens to a hand's mark. The domain's `EffectsRead.attachRelocks` answers it
(`readEffects` with the attach), over the tree and the marks the Board reads: null where the step holds no mark, else
the steps up next that lock again once the step is done no longer, none where the tree chosen is complete or the step
stands done no longer already.

Attach and Detach act at once. `BoardActs.setTree` dispatches `SetNodeTree` over either view and raises one toast in
the room's seat (*Tree attached*, *Tree detached · your mark is back*, or *Tree detached* where the step held no
mark) whose Undo reverts the gesture's receipt; the status row adds nothing. A step that already opens the tree chosen,
as when a peer set it while the picker stood open, closes the picker with nothing written or said; a write the session
refuses keeps the picker and says *Couldn’t change the tree. Try again.* The mark is not written: it stays on the
device, set aside while the pointer stands and owed again once it goes. The row stands at once from what the picker
knew, and the server's facts replace it once the room has read the confirmed pointer. The second press of a double
press on Attach lands where Attach was, on the step beneath, and the step takes no click with a count above one for
half a second after Attach. Escape leaves the picker, the menu or the sheet
before the step, and focus returns to ⋯.

## The identity row

The host mounts one `RoadmapIdentity` above both layers for every role and band, passing `demo` for the
sample. It persists across switches and precedes the Board in DOM and tab order. While the Board awaits its
roadmap the row names no title or progress; after a failed load it offers no switch. The row holds the title, a
visitor's guide beside it from 744px, or an owner's inside a sub-roadmap, progress (*16 / 45* in tabular figures, the done
count a step brighter), the view switch, and from 744px its tools at the end: *Find a step*, the Board's kind chips and
Display ⌄. The tools take only the room the title, the progress and the view switch leave and never less than Find, a +N
and Display ⌄, so none of those leaves the row and the title gives way only once every chip has folded; the room's verbs
are the head's. The
row is 54px as I.01 and I.02 draw it. The view switch is a radiogroup named View: from 744px a 34px track of two 28px
radios, each view's glyph (lucide kanban, the room's branching tree) beside its name, and on a phone a 42px track of
40 × 36 glyphs; the view shown is its one tab stop, the arrow keys move between the views and show the one they reach, and
`CHOSEN_VIEW` in `room/useRoomView.js` names it for whatever hands focus back to the row. `room/useRowVerbs.js` owns the query
handoff, the read models, the switcher, the sheet and the up-next steps Focus ⌄ lists. From 744px the title is the
roadmap's name at 20px semibold from the row's edge; an owner's is the title menu's trigger, a 32px pill with a chevron
that stands 8px out into the row's margin and fills while its menu, 6px beneath it, stands open.

| Room's width | Row |
|---|---|
| 1280px and up | *Find a step* in full, a 32px pill, its tooltip naming / |
| 744–1279px | Find folds to a 32px icon |
| Below 744px | Owners open the roadmap sheet from the title ⌄; Find and Display stand in the Board's dock |

A folded *Find a step* closes once the press that took its focus has landed, so closing never moves a control out from under that press.

Without WebGL2, Graph stays in the radiogroup, reached by the arrow keys and named, at 45% opacity with
`aria-disabled="true"`, never checked and described by *Graph needs WebGL2, which this browser doesn’t support.* From 744px, hover, focus or a press
opens the product-local tooltip; Escape, blur, mouse-leave or an outside press closes it. On phones a press
uses the room's toast slot with no action, unless a held delete owns the slot. That press preserves the
held-delete toast and its deadline; the reason remains in the option's accessible description. The description
remains available to assistive technology while closed. Presses emit `roadmap_graph_unavailable`; hover and focus stay silent.

**Keys.** From 744px `/` focuses *Find a step* on either view, and G switches Board and Graph for owners and
readers when the Graph is available. On the Graph, L and M turn the legend and the minimap on or off where the room's
width shows them, as Display's switches do. Without WebGL2, G does nothing and its Board / Graph help row is absent.
A non-empty Graph search hands off to the Board with its query and field focus kept. ⌘K is Ask AI, or Coach where its
switch has it. A opens
Activity from 744px when its destination is available; on phones it does nothing. `boardKey` in `shortcuts/shortcutMap.js` owns the
Board's keys and their shared typing and covered-layer refusal: a step open over either view, a dialog or the
composer prevents them acting. C completes a focused Up next card, or says what completes one that opens a tree; Backspace and Delete start a nine-second
held delete on a deletable owner card, with no confirm. Graph selection shortcuts do not act on the Board. The
host (`useRoadmapKeys`) lets no key reach the room while a layer covers it, the composer's picker and the guide's
note being written included: paste, Undo and Redo, shortcut help, and the Graph's select all, delete, camera and overlay
keys wait wherever focus stands in the cover, and ⌘K with them, while Escape still closes Ask AI. In a text field ⌘Z and
⇧⌘Z belong to the field.

**Focus.** Each surface restores its own opener: Dialog and the Ask AI and Fork sheets share `useDialogFocus`;
the composer uses `useComposerFocus`. `design-system/feedback/dialogFocus.js` owns focusable elements and Tab
wrapping for Dialog and Board layers. Restores leave an intentional focus target outside the surface alone.
The roadmap sheet closes and focuses the title before invoking a destination, and the head's ⋯ closes and focuses
itself before its verb runs, so what the verb opens returns focus there. The step page's and the tree picker's menus share
keyboard navigation through `BoardControls`. Display ⌄ and Focus ⌄ are `RoomMenu`s, with the design system's Menu's
keyboard: a choice or a switch keeps the menu open on what it changed, an act closes it to its opener before it runs, a
press inside moves no focus in any browser, a press or focus landing outside closes it where it landed, Escape returns to
the opener and Tab moves on from it. A popover grows to the window's edge; a list taller than that scrolls, fades at each
edge it hides rows behind and keeps the keyboard's row clear of the fade. `popoverDismissal.js` owns outside-pointer, outside-focus and Escape dismissal for
the row's other popovers.

**The guide.** A tree carries one guide, plain text its owner writes on what the tree is and how to work it, which agents
receive through MCP; people see the same text. `GuideDraft` counts it in code points as the server does: the counter speaks
from 4,500, and past 5,000 nothing is cut and Save waits. Save writes the text as it shows: a NUL a paste carried goes and a
lone surrogate becomes the replacement glyph drawn for it, so no door sends text the server refuses, and `admitsGuide`,
the server's admission, guards the session's and the device's doors. `useRoomGuide` decides who sees it (the owner always, a reader on
the app route when it holds words, nobody in the shared-reader mode or the demo), holds whether its note stands open and routes a
save: `SyncSession.setGuide` when the session can take the write, else the device store for a tree that lives only here
(`setLocalGuide`, which refuses a tree whose record is gone), else `PATCH /v1/trees/{id}`. A save answers null once a door
took the guide and otherwise why none did, which `saveFailureReason` reads from the error, the door and what
`navigator.onLine` reports: `offline` for a request that never arrived while the browser reports no connection,
`refused` for a 4xx that trying again cannot change or text a door would not admit, `server` (a 408, a 429 and a
request lost while online among them), or `device`.

Guides add downward: an agent working a tree is given the guides of its owner's trees above it, farthest first, and
then the tree's own, and the note shows its holder the same stack. `useRoomGuide` reads them once each time the room
opens a tree the server keeps for its holder, the account the tree visit acts for (`GET /v1/trees/{id}/guides`,
`readGuides`; a room on the device's copy asks nothing, its guides above coming with its roadmap), and hands them on as `above`, each `{ treeId, title, text }` (`guidesAbove` in `guide/GuidesAbove.js`):
the reply without the tree's own entry, since the room holds that guide and a save shows at once. A reader, the
shared-reader mode, the demo, a device with nobody signed in, a tree that lives only on this device and a lapsed session
make no read and are shown nothing from above. The guides from above live in memory alone. Leaving the tree aborts the
read and drops what it brought, as the holder going does, so a return reads again and nothing read earlier stands in
the meantime. A pending or failed read keeps parent status unknown; the entry and viewer say so while retaining
the tree's own guide and any usable inherited context. A failed read reports once as
`roadmap-guides-load` under one tag, `reason`: `unavailable` where the server could not read the trees above, `server`
for any other 5xx, `network` for a request lost while visible and online, and `shape` for a 200 that is not the
contract's, one that is not JSON among them (`readFailureReason`; `guidesAbove` says whether an answer is shaped). What is well formed in such an
answer still shows. A tree answered twice stands once, where it stood farthest, a guide a fork brought with it stands
among the others, and a tree with no title takes *Untitled roadmap*. The open event says what the entry knew at the
press: `none`, `some`, or `unread` while the read has not answered or after it failed, by its status or its shape.

The guide is a note on the tree, and `GuideEntry` is its door, which `door` names, on Board and Graph alike. From 744px
an owner's is `menu`: the last row of the title menu, after a hairline (`TreeSwitcher`'s `guide`), a 16px book beside
Guide, or Add guide when the guide is confirmed empty, over a detail line: the first nonblank line, “2 guides from
above” for known inherited-only guides, “+2 above ·” before its own first line, or “? ·” before it while the parents'
read is pending or failed. Its accessible name keeps the own excerpt and the confirmed parent count, or says “Guide ·
parent status unknown”. Choosing it closes the menu; Add guide opens writing directly and the rest open reading. A
visitor's is `icon`: from 744px a 32px book icon whose name and tooltip are Guide, standing only once the author wrote
one, so a reader never gets Add. Inside a sub-roadmap, which has no title menu, an owner's is `icon` too, and stands
always: a plus named Add guide while the guide is confirmed empty, which opens writing directly, else the book. On phones an owner opens Guide from the Roadmap sheet (`sheet`): a single 48px row
says Add guide when confirmed empty, Guide for own text, Guide · +N from above for confirmed inheritance, or Guide · ?
for unknown parent status. A reader's `icon` on a phone is the Author’s note row below the head, and the note a
read-only bottom sheet.
`GuideNote` opens a modal window 24px inside the viewport from 744px. The owner phone page fills the screen below
the 52px Shell, with a 72px heading, flexible body and keyboard-aware actions. Its Roadmap sheet stays mounted,
hidden and inert beneath it. Close returns focus to that sheet’s Guide row. If a band, view or role change removes
the sheet, the connected door, the roadmap title or the title menu's trigger takes focus instead. The wide viewer
keeps “Parent Guide status has not been confirmed.” visible while parent status is unknown, below the own text when
present; on the owner phone it precedes the text. Without own text an owner may Add guide beneath the notice. Unknown
parent status always opens reading first, with no count or retry action. A reader cannot add or edit.
Both reading and writing hold the window and make the room beneath inert. The guides from above stand first in it,
farthest first, each under its tree's name and in the
secondary ink, then this tree's own under its name, and the whole stack scrolls inside the note. They are plain text
with no caret and no tint; a tree with no guide of its own has Add guide as its block. On an owner phone with confirmed inherited guides,
the header pencil also opens the current tree’s blank editor; unknown parent status has no pencil without own text. This tree's text
is one mounted element with or without guides above it, so guides that answer while it is read move nothing: the
line read stays where it was, with its selection. The note's focus rests on this tree's text; under guides from above
that start that text below the fold it rests on the stack, ringed when a key brought it, which scrolls from the
keyboard, does nothing on Enter and leads by Tab to each name and then the text. A press on the text under a stack
writes from where it landed with the caret's line in view, the field scrolled as far as the text itself was, and
leaving the draft returns the stack to where it was read, this tree's guide in view. While the guide is
written from 744px the guides from above stay over the field, dimmed, scrolling by themselves, and their names do not
act. They take what the window leaves once the field has its height, and where that holds less than one name and one
line of text they are not drawn; on phones the editor holds this tree's guide alone. The draft, its count and
its save never hold them. The owner presses the prose, the hint beside this tree's name or the pencil, or Enter, and
writes in the same frame from where the press landed
(`caretPositionFromPoint`, or Safari's `caretRangeFromPoint`); a press outside asks to leave. The desktop field fills
the modal's body and gives inherited guides their room while keeping the draft visible where it fits; on owner phones the
field fills the available body and the footer rides the keyboard. Save waits for a change and a draft that fits, ⌘↩ saves, and an empty Save removes
the guide, which closes the note unless guides from above remain to read or parent status remains unknown. While a save is in flight the frame holds:
the field is read-only and nothing leaves until it settles. A save by someone who is no longer the owner writes through
no door and answers `not-owner`. While the note holds
the window, Escape, ⌘↩ and Tab work wherever focus stands; ⌘↩ presses Save or Try again and no other act, and a held
key is one press. The note keeps its draft, and the focus a stop held, across a change of band, and closes
when the tree changes or the route excludes Guide. A role change retains the active draft and its recovery state;
a save after ownership is lost is refused. Leaving a draft returns to where writing began (the note read, or the
entry for a guide begun from confirmed-empty Add guide), at once when nothing changed and through Discard draft?
when something did. A first Save from direct Add returns to the entry too. Closing hands focus back to the entry, or,
for the title menu's row, which closed with its menu, to the menu's trigger.
A remote clear while parent status is unknown moves focus from removed prose to Add guide for the owner or Close
for a reader. Escape dismisses a shown entry tooltip before the room handles another Escape. The
status line above the field on desktop and in the footer on phones: a guide changed elsewhere mid-edit says so and
offers Load latest, which replaces the draft, so Cancel then leaves at once; on phones the line also says what Save
replaces, and it waits while a save is in flight. A save no door took keeps the draft and leaves one line
(`role="alert"`) where the footer says who reads the guide, and its act takes Save's place: Try again for `offline`,
`server` and `device`, which runs the same save, and Copy draft for `refused` or `not-owner`. The local owner guard says
“You can’t save this guide.” on a neutral surface; server refusal keeps its server wording. Copy draft copies the
current whole draft; a failure says “Couldn’t copy your draft.” with Copy draft, and success says Draft copied with
Done. Both preserve the original refusal, which Done restores without closing the draft. Changed drafts leave only
through Cancel and Discard draft?. Every failed copy announces again. Clipboard results after editing, Load latest,
leaving or a newer copy attempt leave the UI unchanged; every attempt still emits its bounded outcome. The
line moves no focus: after ⌘↩ focus stays in the field, where typing goes on and clears the line, and after a press on
the footer's button the button keeps it, with a ring on phones when a key put it there, and a phone's keyboard goes
down. From 744px the line and the actions share one tinted block and the field rests on its plain edge; on phones the
line is a block above the actions. A sheet too short for what it holds lets the field give up height first, the
caret's line kept in view, and then scrolls under Cancel and the footer's button, which stay at its foot. Editing the
draft or Load latest clears the line and brings Save back. A guide set elsewhere replaces the entry's line and the read note's text with one
crossfade (`useArrivalFade`), and the Guide icon, or the title menu's row while the menu stands open, wears the 700ms
inset gold arrival ring; neither animates under
reduced motion. The note dissolves in and out over 160ms. `useGraphGeometry` clears the measured identity row,
refusal banner, dock, legend and camera controls; the Guide adds no canvas reservation. Opening its modal leaves
that framing unchanged.

**The roadmap sheet.** `RoadmapSheet` holds the roadmap's name and progress, its guide, Your roadmaps, New roadmap and
Planted in public; the room's verbs are the head's ⋯. It owns title search above eight roadmaps and the keyboard-aware
search and New roadmap footer; `roadmapSearch.js` owns the threshold, trimmed title match and highlight offsets in the
original text after Unicode lowercasing. Its current row comes from the host projection, with up next and
locked counts from the same unfiltered Board model as Focus ⌄'s up-next steps. At 1,000 or more total steps it uses
`exactProgress` when both state counts are supplied, otherwise the truthful done/total `progressLabel`. Other
roadmaps come from `listAllTrees`, or where the room reads the device's copy from the copy's list. Readers never receive the owner sheet. `TreeSwitcher` is the row's
equivalent from 744px and owns rename and delete: the title menu I.12 draws, a 320px surface of 36px rows under Yours,
then New roadmap and Planted in public, and the guide's row last after a hairline. Its row actions appear on hover or while the row contains
keyboard focus, and stay visible on coarse-pointer tablets at 744–1023px, with 44px targets. Rename commits on
Enter or blur; Escape cancels and returns focus to Rename. Keep or Escape in a delete confirmation returns focus
to Delete; the next Escape closes the menu and returns focus to its trigger. Removing another tree moves focus
to a surviving row if focus is still in the removed row. Removing the current tree closes the same menu and follows
the existing route resolver only while the person has stayed in that menu and route. Mutation callbacks recheck
the current row's origin and claim state, so a device claim during an edit or confirmation cannot turn a device
operation into a server operation. Delete completions remove from the current registry, preserving later claims,
titles and deletions. Each tree permits one pending delete; a held Enter cannot confirm or repeat it, and a fresh
activation can retry a failed request.

**The switcher's delete.** A row's trash turns the row into its confirmation: the question (*Delete Learn to sail?
This can’t be undone*), then Delete and Keep. A server that removes, with a tree, the steps in the person's other
trees that open it sends `openers` on every row of `GET /v1/trees`: one `{ treeId, steps }` per such tree, `[]` where
there are none. `listAllTrees` keeps it on a server row as sent; a device row never has it. Where the confirming row's
`openers` holds an entry, one line stands between the question and the buttons and says what goes with the tree
(`deleteCost` in `identity/deleteCost.js`): the steps summed, the first two of those trees by title in the menu's own
order and how many more; an opener the menu does not hold counts among the trees and is never named. The row then
aligns to its top, the ring on the question's first line, and Delete is described by the line. A row without the
field, or with `[]`, asks the question alone, centred. Nothing in the row is cut: the question and the line wrap. The
numbers are those the list read when the menu opened, and no request is made for the line; a delete in the open menu
takes the tree's row and its place among the other rows' openers, as its steps went with it. A tree that lives only on
this device has its openers counted on the device over the other trees here (`withDeviceOpeners`,
`OpenedTrees.openersOf`), read as the menu opens, so its row says the same line in the same sentence; a device read that
fails leaves the row asking its question alone. Deleting such a tree (`deleteDeviceTree`) reads the device's trees first:
a device that cannot read them refuses the delete with nothing removed, by the switcher's failed-delete path, and
deleting again tries again, so the person is never told less than the delete does. Then the tree goes and, after it, the
steps of the other trees here that open it, as the server's removal does (`PruneNodes`): each tombstoned with every edge
touching it, nothing respliced, and the person's mark on it cleared, each tree its own write. A tree whose record does not
join was not counted and is not taken from. The tree this tab has open takes it through its session
(`SyncSession.removeSteps`), as a local write outside the undo journal saved once, so its card goes at once; every other
tree takes it through its stored record, as any device edit, so another tab with that tree open shows it on its next
load. A write that fails reports `roadmap-device-cascade` once, under the name of what failed, and its tree keeps its
steps on disk: the open tab's own steps vanish from its screen and come back after a reload, each opening a tree that is
not found and following its mark, to detach or delete by hand. Nothing on the server is touched.

**A held deletion on the device's copy.** Where the room reads the device's copy, the confirmed delete is the domain's
`DeleteRoadmap` (`ReplicaSession.deleteRoadmap`), held nine seconds and permanent once the hold ends (R-7): the roadmap
and its branch leave every list at once, and no request is made. The deletion answers itself as a `HeldDeletion`
(`identity/HeldDeletion.js`). A row that is not the open roadmap goes as with the switch off. The open roadmap's lands the person on
their roadmaps (`#/app/roadmaps`, `identity/YourRoadmaps.jsx`, flow 51), the deletion in that history entry: the page
lists the person's roots as the replica keeps them (`ReplicaReading.followRoadmaps`, once the device can say what each
is, however late its copy opens; the title alone until then), one row each leading into it (a chevron from 744px), and while the
hold stands says *Roadmap deleted* with Undo in the room's toast, for what is left of the hold, with no countdown, its
280 ms fade and a polite word that moves no focus. Undo is the engine's `cancelHeld` (`undeleteRoadmap`), true only
while every entry of the deletion is still held; it returns the person to the roadmap, whose room says *Deletion undone*
once its view stands. A page reached after the hold, or reloaded, offers no Undo. A build without the switch has no such
page: its route table serves `#/app/roadmaps` as any roadmap address.

**Export** builds one Markdown file through `buildRoadmapExport` in `exportArchive.js`, in the plan grammar's second
edition (`<!-- windmill:roadmap 2 -->`, `packages/api-contract/roadmap/plan/README.md`): its title is metadata, its guide a
quote between `<!-- windmill:guide -->` lines that a replant reads past, and every step, including each root, is a list
item with its own completion mark, its description a quote and its links' addresses in angle brackets, so the file reads
back to the same steps. Kind changes are inline comments, keeping the nested list uninterrupted in Markdown viewers.
Indentation preserves primary prerequisites; additional prerequisites become a `needs also` line of the description, and
a step no first step reaches, as on a loop, is written after the rest. Kind descriptions, link labels and the workspace
are outside the paste format. The head's Export writes the room's
picture of the open roadmap, a subtree included, with a step whose delete is held left out. Settings exports every roadmap
of the person's list as a zip (`buildExportArchive`), a subtree being no row of it: from the server and this device's store
(`readAccountRoadmaps`), or where the room reads the device's copy, from there (`readReplicaRoadmaps`, Reading the device's
copy, above). A roadmap it can't read stays out, marks included, and the line says *Exported 1 of 2 roadmaps.*; with none
read nothing downloads and the line is the export's error.

**The device line.** The host derives an anonymous or lapsed line: the Shell carries it from 744px, and both
phone views receive the tappable `DeviceLine`. A restored paused account keeps `lapsed` true after reload;
the line reads `LAPSED_SESSION` and `roadmap_device_line` reports `line: 'lapsed'`.

**Activity.** Owners open it from the head's ⋯, and from 744px by A, on either view. The feed never opens
itself and carries no unread signal. On desktop, opening it from the Board switches to the Graph dock, so
without WebGL2 neither the head nor A offers it. The tablet panel and the phone's sheet remain available. At
744–1023px a separate panel keeps the current view usable; its rows open step details, and X, Escape or the
callback closes it and returns focus to the head's ⋯. It stands at 172px
from the page top, or 12px below the measured row, the Board's branch strip or the Graph refusal banner when those
reach lower. The room mounts it in whichever layer the view shows, so it paints beneath the row's Display ⌄. A phone owner's Activity is a sheet of its own (`ActivitySheet`), 611px tall and capped by the viewport,
opened from the head's ⋯; Escape, the scrim and Close return focus to that ⋯, and a row closes the sheet before
opening its step. `activity/ActivityRows.jsx` owns the shared rows, the tablet panel, the phone's sheet, the
removed-step treatment and the empty state.

**Ask AI** uses an overlay from 744px and a modal dock on phones, with examples above its field. The dock
reuses composer viewport tracking to clear the keyboard. Escape and the scrim dismiss it. Submitting closes
either presentation while the room retains the sentence. A failed answer reopens Ask AI with the sentence;
an explicit dismissal during the run keeps it closed and restores the sentence on the next opening. The
unchanged failure copy is also announced inside the active dialog while the room's toast is covered.

## The Board

### Query

The room owns the Board's query (`BoardQuery` in `board/Board.js`): sort, kinds on, search text and
branch in scope. It lasts the visit: leaving the roadmap or reloading starts it over, and nothing is stored.
`viewBranch` scopes the Board to a step, every ancestor and every descendant; availability and progress still
read the whole roadmap.

Kinds narrow only among the kinds a roadmap wears (`kindOptions` in `model/Legend.js`, the domain's `LegendRead.filters`), so a roadmap wearing
one kind shows no filter. All also drops a kind no row offers any more, so it cannot come back on its own.
The order is Roadmap order, or Created newest or oldest, for Locked and Up next; Done keeps its newest
completions.

Display ⌄ (`display/Display.jsx`) sorts and filters the Board for every role, as I.03 and I.04 draw it: from 744px the
row's menu holds Sort (Roadmap order, Created · newest, Created · oldest) and Filter by kind (All, then each kind worn
with its dot), each change applying at once with the menu left open. Each kind filtered stands as one removable chip
(*Remove filter: Safety*) between *Find a step* and Display while the row has room for it, and the kinds that find none
fold into a final +N chip (*2 more kinds filtered*) that opens Display: the chips take only what the row's tools leave,
measured against an unseen ruler of every chip at its own width. Removing a chip hands focus to what takes its place:
the next chip, else +N, else Display. On phones the dock's second row holds *Find a step*, Display and an owner's
labelled New step at the right thumb (I.02): Display opens the same rows in a sheet and wears a dot while the Board is
narrowed or sorted, and the branch scope and a removable chip per kind on and for a non-default order sit over the
panes, where a chip removed hands focus to the next, else to the dock's Display. From 744px a strip over the columns holds the branch scope while one is in scope. A branch scope opens its
step's column, and its title selects that step and brings its card into view without opening it.

A column the query emptied names its way out: *Clear search*, *Clear filters* (the kinds; the branch clears
only on its own) or *Clear both*. From 744px, when every column is empty, only Up next says so. A control the
query took away hands focus to the columns' tab stop.

### Columns

From 1024px Locked, Up next and Done stand side by side in one scroller below the identity row and the filter
row, which stay put; the identity row's measured bottom feeds the Board's top inset on every band. The columns
scroll together, every column running to the tallest column's length and every heading sticking to the
scroller's top. From 744px to 1023px one side column folds to a rail whose heading, deck and Show stay in view
as the others scroll, Done first; Show swaps which one, a rail offers Show only while its column holds a card, and Up next never folds (`columnStage` in
`BoardColumns.jsx`). Phones show one column at a time behind Locked · Up next · Done tabs, the shown column's
pane the one scroll (`PhoneSegments.jsx`). Shown with a step selected, the Board opens that step's column (its tab, past the Done
fold, or out of the rail) and scrolls its card into view.

Each column renders only the cards within a view's height of the scroller's view on either side, never less than
600px, so a fast notch of the wheel lands among cards already drawn (`ColumnCards.jsx`), estimating
an unmeasured card's height from its text and the column's width, measuring each card as it renders and
standing a spacer in for every stretch it skips. It lays a scroll out before the frame that shows it paints, so that frame
shows cards however far the scroll moved. As cards above the view settle, it keeps the first card in view
(the first clear of the sticky heading, where the scroller's scroll padding ends) still by standing its own run off by as much, counted net of any scroll the browser has not yet announced (WebKit
renders a settle before its scroll event), never by moving the scroll the columns share, in place of the
browser's scroll anchoring, which the Board turns off and WebKit lacks; as the view rises toward the run's top
the run eases back into place in step with the scroll. Only a card in view anchors: with none in view, nothing a
person sees needs holding. After each commit and each measurement a run holds the height it has as its least, so it
never stands short mid-commit while React replaces a spacer (browsers lay out then when they blur a removed focused
card, and a short run would pull back the shared scroll); a run that really shrinks lets go once React is done. The roving stop and the selected step always render, so focus and a reveal reach
them anywhere, and so do the card held still and the view's worth of cards after it while the column holds the same cards, so
a change of width that re-estimates every card above the view never leaves the view empty while the window is laid out again; a card moving between columns stays rendered out of view only while it travels. Above twelve, Done folds to its twelve newest
completions and Show all (`Board.shownCards`).

### Keyboard traversal

The columns are one tab stop with roving focus (`traversal.js`). A stop is a card, Show all or a
rail's Show. Tab enters on the stop last focused while it still stands, else the stop a column last held (Up
next's before the others'), else the first Up next card, else the first stop of any column. Up and Down move
within a column, Home and End to its ends, and Left and Right to the neighbouring column's stop at the nearest
height, skipping an empty column; a rail offers only its Show. Enter is the stop's own button, so a card opens
its step. On phones each pane has a roving card stop with the same Up, Down, Home and End; an empty pane
itself takes focus, and the tabs keep their own arrow keys.

Focus the person did not steer never moves the Board. A focused stop that unmounts (C, Delete, a sync, its
column folding to the rail) hands focus to the stop already in the scroller's view nearest where it stood: in its
own column while that stands, else in Up next, else in any column (`stopInView`); with none in view it rests on
the phone's column tab, else on the columns' scroller, never on a stop out of view, so a key such as C then has no
card to act on. C completes the card into Done
and leaves focus in Up next on the card that takes its place; a refused action moves no focus. A swiped card
hands focus the same way once it reaches Done. After Try again focus rests on the skeleton until the roadmap
loads. `boardFocusTarget` owns fallback targets on the displayed Board, never a card out of view: the card asked
for while it is in view, the roving stop while it is, else the stop in view nearest where the card asked for or
let go of stood, else the phone's column tab or the columns' scroller, excluding covered, hidden and leaving
elements.

### Regroup

`regroup` in `Board.js` derives departures, moves and arrivals. One `useRegroup` in `BoardView` coordinates
displayed cards and counts across columns. Query and other changes with no movement render at once; only a
moving regroup holds the previous Board.

| Beat | Desktop | Phone |
|---|---|---|
| Departing card | Fades after 150ms | Gap closes over 280ms |
| Gap | Closes over 280ms | |
| Newly Up next cards | Travel for 320ms | Wake over 480ms |
| Counts | Update on arrival | Update on arrival |
| Toast | Follows the last beat by 120ms | Follows the last beat by 120ms |

Any pointer, wheel or key fast-forwards within 150ms; reduced motion uses opacity without travel or scale.
The Board keeps its scroll, and travelling and pending cards stay rendered through virtualization. Undo, including
inline Undo of Reset, dims in place for 280ms without a wake. User focus or pointer interaction ends a card's
wake; programmatic reveal focus preserves it. Equivalent rerenders preserve the running quiet phase. Regroup
delays only a new toast's entry: a visible toast and its Undo stay available during later motion.

### Phone gestures and selection

`gestures.js` owns the phone card's reveal-only swipe. Only Up next cards offer it, and a card that opens a tree
reveals Open in the same slot. The card preserves
vertical scrolling, leaves the OS edge alone, claims a horizontal drag after 10px within 30 degrees, tracks to
96px and resists beyond it. Release settles open or closed and never completes. A real Complete button follows
the card in DOM order; Tab reveals it, and Escape or leaving focus closes it. Crossing the threshold offers
one 8ms haptic where supported.

On an active owner phone Board, a 500ms touch hold within 10px starts pane-scoped selection. Board and Graph
share the pure `input/HoldGesture.js` recognizer; their adapters own timers and keep their movement boundaries
(Board cancels at 10px, Graph above 10px). `HoldGesture` and `SwipeGesture` cancel each other on claim; scroll
and pointer cancellation stop the hold, and its release never opens a step.

`BoardView` mounts `useStepSelection`, which owns selection, history and focus transitions separately from the
Graph's multi-select. Its immutable `StepSelection` reads the filtered pane and permanently drops choices that
leave it. `deletable` in `acts.js` is the one sole-root rule for selection, keyboard deletion and the step
menu. The host owns whether Board selection is open: phone, active Board and owner. A deletable step's page
menu offers Select under that rule. `useStepPage` closes the visit, selects the step, clears only query dimensions
that hide it through `BoardQuery.revealing` (the domain's `BoardRead.revealing`) and records a request, keeping sort. After the step leaves the URL,
`BoardView` stands its column past any Done fold and consumes the request once through the hold's same `start`.
Successful start acknowledges its key to the host, which clears that request; a Board crash also clears any
pending request. Request keys increase independently of the pending request. The selected card receives focus,
including when the visit began on another card.

Selection replaces the phone band with `BulkBar`, a region named Selection: a non-focusable `h2` count and
Done, optional six named kind radios, then equal-width Recolor and Delete. The owner's phone Board keeps one
polite live region mounted and initially empty. Start announces *Selecting. 1 selected.*; later count changes
announce *N selected*, and ending clears it. Selected cards are `aria-pressed` toggles operated by tap, Space
or Enter. With no phone notices, Tab from a card reaches Done. `KindChoice follow={false}` moves focus with arrows and applies only on
activation. Re-picking the shared kind closes only the kinds row, keeps the selection and writes nothing.
Selection owns same-URL history entries, separate from step visits; Back and Escape close the kinds before
ending selection. Ending waits for its history entries to close, then restores the last toggled card, whether
toggled on or off, only if it belongs to the filtered, displayed pane and is not leaving; otherwise focus returns
to the pane's tab, or the
state action or loading stop if the pane was replaced. Selection also ends on an act, an empty prune, leaving
the Board, losing ownership or changing roadmaps. Recolor dispatches one `BulkRecolor` and keeps the selection
if refused. Bulk Delete creates one held projection and releases one `BulkDelete` after nine seconds, with no
confirmation. Neither act clears the query. The starter and the last toggled card stay rendered through
virtualization while selecting so focus can reach them.

### Step detail

Cards, explicit Graph node clicks or taps, Graph Enter, related steps, activity and deep links reach one shared
`StepDetail` page, drawn from the approved step page boards
([1801:11072](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1801-11072)). Selection alone, a pick from
Focus ⌄, camera reveals, hydration and structural gestures do not activate it. The origin product canvas stays mounted,
hidden and inert, retaining Board scroll or Graph camera and selection; the Graph render loop stops while covered. The
Shell stays reachable. The page has no modal role, scrim, Tab trap or document-wide Escape listener. Escape inside it
closes the whole visit unless a field, menu, picker or nested editor handles it first. Those nested controls isolate the
surrounding page and Shell, restore their prior inertness, and return focus to their opener.

The open step rides the hash as `?step=<id>` (`stepAddress.js`). Each activation and related step is a history entry;
Back leaves one step, Close leaves the visit, and a direct link uses replace-removal. Unrelated hash fields and
history state survive. A route drops a missing step only after its own tree loads. Undo of a deleted step never
reopens it. Close restores the originating Board card while it stands in view; once it has left its place there (completed or deleted from the page), the stop in view nearest where it stood, else the shown scroller; the Graph has a stable focusable
canvas. A later deliberate focus move is respected.

The page scrolls as one under the Shell's head. A step bar sticks at its top, its hairline drawn only once the page
has scrolled: Back at the left ("← <roadmap>", or the previous step after a related one), and at the window's corner
Open in Graph (its one place), ⋯ for the owner or Copy link for a reader, and ×. One reading column, 36rem wide, stands
centred in the room, so beside a docked Coach it centres in the width left: the title, renamed in place; a meta line of
the state in ink, the kind's dot and name (the owner's opens the roadmap's kinds as a menu) and a count (what a locked
step still owes, which opens Requires; how far the tree a step opens is; the owner's subtasks to go); the step's one verb
at the meta row's end (Complete, Reset with its preview tooltip, or Open tree / Open subtree); the description; the
shared links; the owner's private layer; and the relation line. Below 744px the column has 16px gutters and the verb is
pinned in a reach band at the bottom (with Coach's ✦ beside it while Coach is on), which a locked step and a reader
without a verb do not have and which gives way while a field of the page is being written in. The description and the
note read as the roadmap's Markdown (`<Markdown>`, P.10), up to 16,000 code points (`node.description` in
`domain/roadmapRules.js`), at 17/28, 16/26 on a phone with a text heading at 18/26. A `?step=` link in them opens its
step as a link does (`door: link`), and a press on a link or a button in them never starts editing. The step's shared
links remain plain links.

The relation line follows the text: Requires n · Opens n · Branch · History n, each a disclosure that opens in place
beneath it, several at once; one with nothing to show is absent, but an owner's Requires stays, as it holds Edit
requirements, today's prerequisite picker. Rows are links to their steps. Opens adds what completing the step would
make Up next where it would; Branch (owner, not on a locked step) counts the steps that lead here and follow, with Show
on Board scoping the Board to the branch; History groups alike deeds in a row and shows ten rows before Show all. Ask
Coach ends the line while Coach is on, and Coach docks beside the room only while open; the page draws no Coach slot of
its own.

`StepFacts` derives status, relationships, the branch and completion outcomes from the whole tree. Complete and Reset
change the step in place, keep focus on its state, and say what moved in the room's toast with a six-second Undo. The
page's toasts stand over a refusal, which the page shows at its top, and what the page scrolls into view stays clear of
a standing toast. Undo
restores the mark without ceremony or activity; the progress lattice dates the new mark. Subtasks never complete a step:
with all of them checked, the meta line says so and Complete is the one they offer. Demotion removes write controls and
private editing state without clearing stored workspace. Retained progress callbacks check current authority before
writing or emitting an Undo event. ⋯ holds, by role and width, Add step and Connect (744–1023px), Copy link, Select (a
phone where Board selection is open), Attach a tree or Change tree and Detach tree, and Delete step; on a phone it is a
bottom sheet. Newly created blank Graph nodes keep their naming handoff; bulk, aim, edge removal, paste and Activity
retain their own surfaces.

Copy link is available for public, non-demo step addresses. A failed clipboard write opens the
nonmodal recovery from approved [37](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1116-74911) under the
bar's corner: retry the current address, reveal its full read-only value, or select it for manual copying. A pending
native write disables Copy until it settles; changing the step or its address invalidates that attempt's UI result.
Dismissal returns focus to the original control or More. A late refusal preserves a newer interaction and
inherits nested modal isolation. Expected browser permission refusals emit a failed outcome; unexpected failures report
the static `roadmap-step-copy` operation.

The owner's name, description, kind and prerequisite membership each open one inline shared-field editor in place.
The name is a field at the title's size: Enter or leaving it saves, Escape restores. The description is its source in
place (`SourceField`): a native field whose own glyphs are clear over the same words drawn behind it as one run of text,
their Markdown markers (`sourceSegments`) inked secondary through the `st-source-marker` highlight, so the two shape alike
and caret, selection, IME and ⌘Z stay the browser's; a browser without highlights shows the words in one ink. The field
holds its own value (React is given neither its value nor its default, either of which it writes on each render and
which cut the browser's undo runs), and only a value from outside it is written in: the one it opens on, or Load
latest's. Done, a press away, leaving it by the keyboard, Escape and ⌘↵ all save. A choice from the kinds menu saves. A field left by a press elsewhere leaves focus where that press put it; a layer
that asks first, such as the draft's leave question, is not leaving. `InlineStepDraft` and `SaveFieldRequest` carry an
immutable baseline, authored value and revision; only the active field reaches `BoardActs.edit` as a sparse
`EditNode`. The final synchronous write boundary reads current session authority and tree state, refuses removed or
unavailable steps and renews consent if the shown current value changed. Other peer fields update live. Load latest
replaces only the active field; unchanged saves send no write. While the field's value has changed elsewhere, no way
out replaces it: Done, ⌘↵, Escape, a press away, the name's Enter and a kind chosen keep the field open on its draft
and bring focus to the notice, whose Save anyway is the one way to replace the latest value and whose Load latest takes
it.

The owner's private layer (`StepWorkspace`) sits under one Only you mark after the shared text: the subtasks as a
checklist whose whole row checks, Add subtask in place, the note read as Markdown and edited in place as its source like
the description, and personal links with Add link (address and text) in place; with nothing
private it is three quiet Add rows. The note saves when its source closes, the page closing with it open included, and
only when it changed from what it was as it opened. A written note still open is held with the draft provider
(`holdDraft`): as the app navigates away it is asked about as a shared field's draft is, Keep editing returning to it and
Discard dropping it, and as the document leaves the browser asks its own question. It syncs across the owner's devices as private records, and lives
in this browser alone while the replica switch is off; authorized readers receive shared text, relationships and
history. Completion snapshots name no actor; locally authored and server-authored events retain their known
attribution. A phone's check of a subtask is said in the room's toast with a six-second Undo.

### Held delete

Delete first confirms in an anchored desktop popover or a phone sheet, with a cost line counting the steps that follow
it, the domain's `EffectsRead.follow` (`readEffects`, `model/domainReads.js`). Confirm closes the detail and creates a
`HeldDelete`, with no structural write yet. For its nine-second Undo window every Board surface reads the held
projection: cards, counts, identity, topbar, detail and composer. A delete from the Graph's step page uses the same hold
and projects it into the Graph. The projection is the domain's reading of the delete (`standingWithout`): the held
steps are absent, so a step that followed one follows what it followed (D-5). Where the room reads the device's copy,
that is how the delete reads once it is written. Where it reads roadmap's own sync (the switch off), the commit
(`BulkDelete` in `sync/materialize.js`) re-links a step only where every step it followed goes, so a step that also
followed another stands on it alone once the hold ends; that reading goes with roadmap's own sync.

`useBoardActs` injects session, progress, query, clock, toast and boundary collaborators. It owns one held
delete, which releases once on toast expiry or replacement, view exit, roadmap change, owner loss, unmount or
pagehide. The toast's Undo and ⌘Z cancel it without sending.

A release while the roadmap changes reaches the server first: a closing session's socket waits for the sends already
on their way. A release as the page goes turns the session synchronous first (`SyncSession.leavePage`): the session
sends without its epoch read, and the store puts the whole record from the last one it saw and calls `commit()`, because
no read or callback will run again. Only a hold does this. The record is read afresh when a hold starts, so what its put can
overwrite is another tab's save made during those nine seconds, which that tab's next save restores unless it has closed.

An already-absent step is a quiet no-op. A session not ready at the start says *Couldn't delete Rig the boat* with Retry
at once and holds nothing, which logs a line and files no Issue. A release that fails on its timer brings the step back and
says the same; an unexpected error also reports `roadmap-board-delete`. Retry runs the delete again, hold included. A
release that fails as its toast is replaced or left emits the event and says nothing over what took its place.

### States

`BoardStates.jsx` draws them. While the roadmap loads, still skeleton cards hold the columns under the identity row
and band, with no counts, no spinner and no motion. A failed load says *Couldn't load this roadmap* with Try again, which
reruns the load. An owner's empty roadmap shows *Your first step* and New step on every band. An empty reader
roadmap without WebGL2 keeps its identity and zero-step count without the owner title, body or New step offer.
Once every step
is done, Up next rests on Roadmap complete: the owner gets its body line, Share it and New step; a reader gets
the title alone.

## Creating and editing steps

New step in the head, on the phone band, in the empty state or in the complete state opens the creation-only `StepComposer`.
`StepDraft` owns its validation, dirty comparison and stable identity; where it lands is the domain's (`EffectsRead.lands`, read by `StepDraft.placement`). The picker changes draft
prerequisites until Create; a view change or owner loss removes this composer. The host dispatches one
`CreateNode` with all prerequisite edges stamped together. Failure retains the exact request for Retry. A
successful create reveals the step in its derived column, clears only hiding query dimensions and offers targeted
Undo. On the Graph it selects and reveals without changing Board filters.

Existing steps use the four field controls in `InlineStepEditor`. Prerequisite equality is order-insensitive;
self and descendant choices are excluded. A selected deleted or newly blocked prerequisite leaves the selection
with explicit review feedback. Save validates a trimmed nonempty name and dispatches only one field. Name
activity reads the unchanged kind from the current step. Save and Cancel return focus to that field's trigger.
Permission or deletion loss keeps authored content selectable and copyable, with no Save or protected refetch.
The New step composer and private Workspace keep their separate draft lifetimes.

`StepDraftProvider` lives above keyed routes, registered through `roadmapRoutes.session`. Its lazy Document-keyed
`StepDraftSession` holds exactly one active or retained slot, bound to Auth's read-only scope identity, owner and
epoch. It stores no persistent data. Dirty navigation uses the shell coordinator's one captured destination:
Keep editing, Escape and backdrop retain caret; Discard admits that action once. Native unknown departure
synchronously retains before route publication. A normal-flow, content-free 64px notice opens copyable recovery.
Close preserves it; another field cannot replace it. Return navigates normally and clears recovery only after
matching-token editor adoption, with current authority and conflict checks. Failed return retains the slot.
Retained-only voluntary sign-out offers Keep draft or Discard; forced account cleanup synchronously fences and
invalidates the slot. Stale clipboard, return and focus callbacks cannot affect a newer scope or draft.

The composer sits inside its error boundary and portals to `document.body`, covering the viewport
independently of the shell's containing blocks. In a window of 1440px and wider the picker is anchored beside the form;
below that it replaces the form, as a page in the 600px dialog from 744px and a full-screen page on phones.
`StepComposer` owns picker selection and query, so resizing keeps them. With zero candidates the Prerequisites
row stays focusable but cannot open the picker. The draft starts in Sky; Graph roots start in the first legend
kind. `composerFocus.js` owns shared layer focus, viewport hooks and `coverBeneath`. The shared `KindChoice`
lives in `BoardControls.jsx`, and every surface fills it from `kindChoices` in `model/Legend.js` (the domain's `LegendRead.choices`), so the composer, the
bulk bars, the Graph's dock and its tablet panel show one order and a choice never reorders the row. The dock and the
tablet panel use it with `follow={false}`: arrow keys only move focus, a press saves at once and the kind in force writes
nothing. The dock previews a hovered kind on the node and adds Manage kinds beside the heading, which turns the legend on.

## The Graph

From 744px the camera is I.08's bottom-right pill, zoom out and in, Focus ⌄ and All steps, whose viewport block clears the
dock or tablet panel; on a phone it is I.10's pill of Focus ⌄ and All steps at the right thumb, above a reader's Fork pill,
and what the phone's Graph holds at its foot (`phoneChromeHeight` in `GraphChrome.jsx`) is the camera's bottom inset and
what its toasts and refusal card clear. The blank-step naming dock and tablet tools sit beneath the
measured identity and any refusal banner. Ordinary node activation opens the step page. The tablet Graph
keeps aim, link removal and multi-select surfaces; the page's ⋯ provides Add step and Connect.

A roadmap keeps a root, by one rule for every door: the domain's `EffectsRead` (`takesEveryStart`, and `deletable` in
`board/acts.js`, which reads it), asked through `readEffects` of the tree a held delete leaves standing. A sole
root, the last root under a hold and a select-all on a many-rooted roadmap all read the same. The desktop dock, the
tablet panel, the selection bars and the phone Board's bulk bar stop offering Delete while they hold such a selection,
the Graph's writes refuse it, and a Delete key on it does nothing.

Focus ⌄ is a split control for every role: Focus frames the frontier (F), and ⌄ lists the unfiltered `Board.upNext` in
Roadmap order, each step with its kind dot and reason, including a one-step roadmap; from 744px a `RoomMenu` over the
camera and on a phone a sheet. ⌄ hides at zero. Picking a row returns focus to ⌄, then selects and reveals that canvas
step.

**Display on the Graph.** From 744px Display ⌄ highlights one kind in use, as a legend row does, and turns the overlays on
or off (I.09): the legend (L) from 744px and the minimap (M) from 1024px, the widths that draw them. Both are off until
the person turns one on, remembered per roadmap on this device in `ViewPrefs` (`graph/useGraphOverlays.js`). The legend
card, while shown, keeps its highlight and the desktop editor's rename, describe, recolour, add and remove; its Hide
legend turns it off. It takes the bottom-left corner, over the minimap's seat while that is shown, and each is a viewport
block only while it stands.

The phone reader's Fork pill remains on the Graph. Explicit node activation opens the step page directly;
there is no intermediate selected-step bar. From 744px Fork opens the centred dialog; phones open the sheet.

Graph toasts keep their intrinsic width and clear the camera, minimap, active naming or tool panel and legend.
Phone toasts clear any refusal card. Room toasts remain outside the hidden product canvas so the step page's outcomes,
Copy link's and an attachment's included, stand above its reach band. Created nodes reveal only after their
model reaches the scene. The demo coach chip mounts once the room holds its roadmap, so its arrival settle counts from
the roadmap's arrival and it stands beside its step however long the open took; it hides with the origin while a
document is open.

## Toasts and Undo

`useRoadmapToast` is the room's one toast slot, with one hold that starts when a toast is first shown; a newer toast
replaces the older, with no coalescing. The unavailable Graph reason is suppressed while a held delete stands,
so that press cannot replace its Undo or release the delete early; other Undo toasts follow the replacement rule.
`toastSeat` says where a toast stands: a Board toast inside `BoardView`,
where it waits out the regroup; a Graph toast over the canvas, leaving with it; anything else over whatever is
showing. `BoardToast` renders them all but Ask AI's answers, which keep `tending/TendToast.jsx` and its Why?. A plan pasted with
⌘V announces on whichever view took it, so its toast and Undo stand there, and the composer's count is what the graft adds.
Complete, Create, Recolor and a tree attached or detached hold six seconds and Delete nine. Remote completions keep their announcements.

Complete toast text reveals the single newly Up next step, or the completed step when zero or several unlock;
Create reveals the new step. Reveal clears only query dimensions that hide its target and preserves sort.
Delete toast text is not tappable. Board completion keeps activity emits and skips the Graph ceremony and
milestone offer. A Graph completion without a milestone offer has a six-second toast; a milestone offer keeps
its canvas ceremony. A reader's copied link uses the same slot without Undo. Graph-toast Undo tries focus on
the action's captured control when it stays connected and uncovered, then falls back to the pressed view
switch.

**Toast Undo is targeted; ⌘Z is global.** A toast's Undo reverts its own act and later unrelated gestures stand.
Complete restores that step's progress and a held delete cancels. Every other write holds its session receipt:
`SyncSession.dispatch(gesture)` returns an opaque receipt or null when nothing applies, and `receiptUndo` calls
`revert(receipt)`, which restamps that captured inverse once, leaving alone any field written since the receipt by this
person or a peer, and removes it from the stack. A write the session refused says nothing happened. A room on the
device's copy holds `ReplicaSession`'s receipts instead, each act's Undo the kit's (Reading the device's copy, above). Ask
AI wrote on the server, so its Undo deletes exactly what the run says it planted.

⌘Z and ⇧⌘Z walk the session's global structural stack across both views, refused under a covering layer and in a text
field. A held delete is the last act though it is not on the stack: ⌘Z during a hold cancels it as the toast's Undo does,
and touches nothing on the stack (`SyncSession.holdAct`). ⌘Z and ⇧⌘Z bump the session's `receiptVersion`, so a toast
backed by a receipt leaves: no Undo offer stands once there may be nothing to undo. A later write with no toast of its own
takes an earlier receipt's toast with it when ⌘Z undoes that write. A successful discard invalidates session Undo and Redo
and captured receipts, and dismisses only toasts backed by those receipts.

## Roadmap Coach in the room

Where `COACH_ON` (`coach/coachSwitch.js`), `SkillTreeView` gives the room a Coach through one hook and one mount, and
tending stands down: Ask AI, its bar and its toast are not drawn, and Settings
keeps tending's section. The demo has no Coach. `coach/useRoomCoach.js` hands the room to the page's Coach while it
stands on a roadmap it has read (`enterRoom`, the Board's held delete and a reader's marks read as a turn needs them),
holds which conversation shows, keeps the frame and the address in step, and offers a turn's direct writes their Undo in
the room's band. `coach/RoomCoach.jsx` draws it.
`coach/README.md` says what the page's Coach offers a screen.

| Window | Frame |
|---|---|
| 1160px and up (`DOCKS_FROM`) | The 416px panel, docked in the room's Shell beside its head and the room, which lay out in the width left; it closes with panel-right-close (*Close Coach*), so the window keeps one ×, a step page's. The room keeps 744px or more and wears the band of that width: its tablet layout in a window under 1440px, its folded desktop from there to 1695px, its full desktop from 1696px |
| 744–1159px | A bottom sheet inside the room, over a scrim |
| below 744px | A page inside the room at `#/app/<treeId>/coach` (`coach/coachAddress.js`), `?step=<id>` on it naming the step the conversation is about |

**Doors.** An owner's ✦ in the Shell's head stands in Ask AI's place after Share, and a reader's before Share and Fork,
its tooltip naming ⌘K; under 760px it is a row
of the head's ⋯. ⌘K opens it, or returns to its field, over a step as over the Board, and waits under a dialog; a press
of ⌘K before the room has read its roadmap is kept and answered once it has, and the head offers no ✦ until then. A
step's page asks about that step, from Ask Coach at its relation line's end and on a phone the ✦ in its reach band. Each tells
`roadmap_coach_opened` with its entry (`head`, `more`, `key`, `step`), and so does an opening that comes by the page's
address: `link` for a link to it, `traverse` for the browser's Back or Forward onto it. Opening shows a fresh chat,
about the roadmap or the step, unless the conversation the room holds still has its turn running on this page or a
proposal waiting. Esc, Close and the page's Back close it, and focus returns to what opened it, or, where that is gone,
to the head's ✦ or the ⋯ that holds it, else the phone's title. The return waits for the room to have measured itself
again, as a panel that leaves gives the room its width back. Focus goes into History
and What Coach Read as each takes the conversation's place, and stays in History's list as a row is deleted, so Esc
closes Coach from there too.

**The page's address.** The route table and the room's step address read `…/coach` as the room beneath it
(`roomHashOf`), whatever the switch says, so the room stays mounted under the page and reads no step from the page's
address; with Coach off the address opens the room. The page is pushed with `roadmapCoach: { pushed: true }` in its
history state, and Back traverses to the entry that opened it; a page reached by a link replaces its address with the
room's, keeping `?step`. A `?step` that names no step of the room asks about the roadmap. A share opened by its path
has no hash to stand on, and its page is held in the room's state.

A page stands on its address, and a panel and a sheet on none (`useRoomCoach`). A window narrowed under an open panel or
sheet pushes the page's address; a window widened over a page, or a link to the page opened in a wide window, holds
Coach open and leaves the address for the room's; and where the address leaves a page, by the browser's Back as by a
step's link, the page closes. A step opened from the page says so in its history state (`boardStep.fromPage`): its Back
reads *Coach* and returns to the page, and closing it returns there with the page's own `?step` as it was.

**Covering.** The sheet and the page are drawn inside `.st-root`, under the room's toast seat, and make every other
layer of the room inert while they stand. The room's keys stand down (`useRoadmapKeys`) and its toast takes the room's
seat, so a receipt's Undo is in reach over them: Tab goes round the frame and the band (`wrapTab` on the room's root), as
it goes round the room's other sheets, and reaches nothing of the room or its Shell. A step an answer names closes the
sheet or leaves the page and opens in the room; beside the docked panel it opens in place.

**The conversation** (`coach/Conversation.jsx`) is `<ol role="log" aria-live="polite">`, busy while its turn runs on
the page, so an answer is announced once it has ended: the person's messages; each
answer in the roadmap's Markdown, each block of it a bubble and a rule a hairline between them (`MarkdownBlock` in
`markdown/Markdown.jsx`), a heading drawn as one, a link to `?step=<id>` a button in the brand ink where the room holds the
step, words where it does not or its id does not decode, and any other address a link where `opensApart` allows it; each
receipt from `receiptLine`, *Undone*
by its fate; how a turn ended where it did not complete; the line of what Coach read, which opens What Coach Read
(`coach/WhatCoachRead.jsx`), both made from the calls the message records; and
`proposals({ proposals, titleOf })`, the slot a message's proposals stand in after its answer, which
`useRoomProposals` fills with their cards ([Roadmap Coach's proposals](#roadmap-coachs-proposals)). While this
conversation's turn runs on the page the field reads its step line, what Coach is doing by the ability it runs now
(`snapshot.calling`) in fixed words, *Reading your roadmap…* before its first call, a reader's naming *this roadmap*,
and Send is Stop. A reader's fresh chat about a step offers no question that asks for a change. A notice appears inside
a status that stands empty before it, so it is announced. The composer keeps its draft in the page's Coach and attaches
one picture, chosen through one control; the Enter that commits an input method's composition asks nothing. History
(`coach/History.jsx`) is one list, the room's roadmap first, filtered by roadmap from its head, and says so where a
filter leaves it empty; a row's delete is held, with its Undo in the band. A conversation a turn of this browser still
writes is refused its delete in every tab (`RoadmapCoach.deleteConversation`), and a delete the store failed says so.

**The band.** The direct writes a turn lands are one line in the room's one toast slot with Undo, over whatever
shows: one write's receipt, or their count, *2 changes made*, its six seconds starting again as each lands. Undo takes
back every one of them, the latest first, and the line then says *Undone*, *Couldn't undo* or how many of them were
undone; as the line leaves, the page's Coach lets the Undos go. An Apply's line, *Applied · 3 changes*, stands in the
same slot with its Undo. Coach's lines wait (`useRoadmapToast`, `waits`): they never take the slot from a band that
holds a delete, a step's or a conversation's (`holdsDelete`), and stand for their own six seconds once it has left. A
band of the person's own act takes the slot from Coach's, as from any other. A mark Coach makes is said by its band alone:
while this page's Coach marks a step (`coach.marking()`), the room says nothing of the progress it adopts, whose line
would take the slot from the band.

## Roadmap Coach's proposals

`coach/proposal/` holds a proposal in the room, drawn on the Roadmap Coach page's boards 07, 08 and 10. Its parts each
take plain props and callbacks and call no store. `useRoomProposals`, the one hook the room calls beside
`useRoomCoach`, puts them to work: it fills the conversation's slot with each message's cards, holds the one review
that is open and runs the person's decisions as the domain's acts (`domain/apply.js`) on the page's Coach's records.

A card reads its proposal over the roadmap as the room shows it (`roomStanding`): the review where its changes fold,
else the record's own rows, the steps deleted since and the roadmap unmarked. Review on a card opens the review over
the proposal's roadmap. A card about another roadmap first brings that roadmap up: Coach pushes its address with the
conversation and the proposal in the entry's state, and the room that mounts there opens Coach on that conversation and
the review. Opening runs `ReviewProposal`, which marks out of date a proposal that no longer folds, and runs again where
the copy changes under an open review. Beside a docked Coach the review is Preview: the hook hands the Board
`preview.board` and the scene `preview.scene`, in whichever view shows and across a switch of views, with `ReviewBar`
seated at the room's foot; a step open over the room closes first. In a room narrower than 1024px, as a panel docked
in a window under 1440px leaves it, the bar sits above the Graph's camera controls, and a change in the Board's railed
column shows once its Show stands the column up. While it stands, `previewing` makes the room's keys
that open or change a step (Enter, Delete, ⌘Z, ⌘A, a pasted plan) and New step do nothing. Below the docking width the
review is `ReviewSheet`. A proposal that does not fold draws nothing on the room. Esc, the bar's exit and the card's
pressed Reviewing end a preview, and so does Coach closing.

Apply runs `ApplyProposal`: the act lands whole, the room's band says how many changes and offers Undo for six
seconds, and `SettleApplying` then settles the device's row; a row a closed tab left is settled as the room mounts on
a seat. A second tab's Apply finds the proposal decided and writes nothing. Undo, once an Apply, is the kit's Undo of the
act and then, where it took the roadmap back, `SettleApplying` and `ProposalUndone`, so an Undo pressed before the
Apply's settle still leaves the card reading Undone on every device; the band says *Couldn’t undo* where nothing was
taken back. A proposal whose picture cannot be built shows its recorded changes, as one that no longer folds. Reject runs `RejectProposal`, from the card or the review. A
refusal a moment may lift stays in the review with Apply on, and a roadmap gone turns Apply off. On a roadmap the
person only reads, a card stands with no button.

`ProposalPreview` is the picture a review draws. From a `ProposalReview` and the room's tree it builds the union of the
roadmap as it stands and as the proposal would leave it, as a `SkillTree`, and seats it with the room's layout engine:
every link stays in the layout, so a step moves only as the layout moves it for what the proposal adds, and a removed
step or link stays where it stood. Where a removed link would close a loop with a new one, the layout reads the links
the proposal leaves. It hands out three readings: `scene`, the Graph's; `board`, the Board's tree, done steps and
marks; and `picture`, the diff drawing's. With no review, where the changes no longer fold, it is the roadmap unmarked.

`SkillTreeScene.showPreview(preview.scene)` draws a proposal on the Graph and `clearPreview()` ends it. The scene takes
the union as its model with the links that stay; `ProposalMarks`, an overlay of the scene's own in world units moved by
the live camera, draws the rest: a dashed link and a dashed disc with a plus for what is added, a dotted link with a
minus for a link removed, a pencil badge on a changed step. A removed step is faded, and the captions name an added step
in the accent and strike a removed one. A marked step that would stand within two discs of the view's edge fits the
whole picture. Under a preview the tool is `PreviewTool`: the picture pans, zooms and names the step under the pointer,
and takes no pick, edit, long press or activation. What the room hands the scene meanwhile (`applyModel`,
`applyStates`) is kept, and `clearPreview` restores that model, those states, the tools and the view; a full load
(`setModel`) ends a preview.

`BoardView` takes `preview`, each marked step's mark, with `preview.board`'s tree and done steps. A step the proposal
adds is a dashed ghost card in its column, last in it; one it removes is struck where it stood; one it changes, or whose
links change, wears a dot; each says its mark under its title. While `preview` stands every card is `aria-disabled` and
no card opens, completes, deletes or starts a selection.

`DiffDrawing` is the same picture as plain SVG over `ProposalMarks`' shapes: a card's thumbnail, framed on the steps the
proposal touches, and the review sheet's Graph, the whole roadmap with every step named, scrolled to those steps.
`ProposalCard` is the card in a conversation: it never applies, offers Reject and Review while pending, and once decided
says its outcome under its changes. `ReviewBar`, Preview's bar under the drawn diff, and `ReviewSheet`, the bottom sheet
below the docked width, hold the only Apply; both say why where nothing can be applied, and the bar ends the preview on
Escape from anywhere outside a dialog. Every word is `coach/changeLine.js`'s or a `roadmap.coach.proposal.*` message.

## Domain and shared geometry

`SkillTree` validates the DAG, builds indexes and derives render nodes. `renderableGraph.js` supplies a
best-effort projection when replicated state contains cycles. `TrunkTree` chooses one primary parent per node
for layout: same-kind parents first, then depth and id; siblings keep their fractional order and
creation-stamp order.

The domain's graph (`domainReading` in `model/domainReads.js`, one `FollowGraph` for each tree and set of marks) is the
authority for locked, available and complete, and for what a step still owes (`owed`, and `owedIndex` for every step in
one pass) and what completing it opens (`unlocks`); the Board is the domain's `BoardRead`. An edge inherits its source
node's state. Legend order lives in the lattice and is written by
`ReorderKinds`; `Legend`'s array operations also serve import drafts. Genesis kinds and stamps come from
`packages/api-contract/genesis.js`, checked by `vite.config.js`.

`theme.js` supplies WebGL's resolved light and dark palettes, shared geometry and the DOM kind-hue fallback.
Kind chooses hue; progress chooses tier; structural form distinguishes linked, unnamed and unlinked nodes; a node that
opens a tree draws that tree's mark as its glyph, by the names `TREE_GLYPHS` gives a render node's `icon`.
Node bodies, root and selection scale, zoom floors and caption dimensions must agree across shaders, overlays
and layout. `model/footprint.js` estimates disc-plus-caption bounds from label length, without DOM
measurement.

`copy.js` holds words and count sentences several surfaces read, and ceremony structure and timing read none of it.

## Layout

`layout/LayoutEngine.js` defines the layout contract and each engine's caption and reorder capabilities.
`pageLayoutEngine()` and `layoutTree()` serve the canvas, quest thumbnails and paste ghosts. `?layout=`
accepts `bubble`, `radial`, `rings` or `mindmap`; unknown names use bubble. Radial is the synchronous fallback
for an alternative import or layout failure; failure of the fallback itself propagates. The returned effective
engine controls reorder gestures and saved-camera identity.

| Engine | Geometry | Reorder |
|---|---|---|
| Bubble, default | Child fans, footprint-aware subtree tucking and packed root islands | Parent arc |
| Radial, fallback | Trunk-depth rings and subtree-sized angular wedges | Ring |
| Rings | Caption-aware contour packing on depth rings, with separate root islands | None |
| Mindmap | Tidy branches distributed across twelve directions | None |

The picture — the bubble layout and its radial fallback, caption placement, each link's bow, the framing
(`scene/framing.js`) and the tiers — takes sin, cos, asin, atan2, hypot and π from `layout/arithmetic.js`, written
from exact operations only, and never from the platform: a last-place difference between engines can move a
seat. `packages/api-contract/roadmap/layout/` holds roadmaps and the picture drawn of each, which the iPhone's port
reproduces; `npm run generate:roadmap-layout` rewrites them, `test/products/roadmap/layout/fixtures.test.js` fails
when they are stale, and `arithmetic.test.js` names the picture's files and what they may take from `Math`.

Engines are synchronous, stateless and deterministic. `readsCaptions` declares whether renaming requires
layout. Bubble's tuck has a deterministic work ceiling; an unfinished move is discarded, leaving the remaining
subtrees in their enclosing-circle positions. This ceiling covers the tuck, not every phase or wall-clock
latency. Marketing scenes use hand-placed coordinates.

## Renderer

`SkillTreeScene` exports `GraphUnavailable`, thrown only when `getContext('webgl2')` returns null.
`useRoomScene` owns `graphAvailability` for the room's life: `pending`, `available` or `unavailable`. It catches
that typed answer before paint, never retries it and emits `webgl_init_fail { band }` once per visit. Absence reports no Sentry Issue, starts no frame loop and
keeps Graph chrome, Graph loading, canvas-only demo coaching and Graph toasts out of the painted view. The
renderer emits no availability telemetry. Minimap mounts only while the canvas view is active and Display shows it. Other
constructor errors propagate unchanged to the render boundary.

Scene construction runs in a layout effect. On WebGL2-capable devices, GL setup and shader compilation block
the first paint. A changed write handler reconstructs the scene in that effect and incurs the same synchronous
setup and compilation cost before the next paint.

`SkillTreeScene` owns `Camera2D`, `NodeBatch`, `ConnectorBatch`, overlays, `CeremonyDirector` and input tools.
React supplies models, progress, selection and viewport insets. The continuous frame loop advances camera and
motion, repositions overlays and draws one node batch and one connector batch, and stops while the Board is
shown. Theme changes update GPU and DOM colours together.

Captions are keyed by node id. `captionLayout.js` prioritizes selection, hover, family, landmarks and
available steps, avoiding chrome, labels, discs and ribbons. Selected and hovered labels stay visible when
collision-free space runs out. Distant glyphs use `IconAtlas`; close glyphs use a 64-slot DOM pool.
`edgeCurve.js` supplies connector and caption-collision geometry.

Picking accepts the drawn disc; pointer and touch hit floors stop halfway to the nearest neighbour. A crowded
hit zooms into the group. `graph/viewport.js` supplies the camera and captions with both edge insets and corner
obstacles; content-sized chrome measures itself.

Keep these rules when changing the renderer:

- Place overlays from the live camera and do not transition their per-frame CSS transforms.
- Keep `NodeBatch` glyph colour math aligned with `NodeOverlay`'s `glyphCssColor`.
- Caption visibility is `st-label--shown` and computed opacity and visibility, not `display` alone.
- Use `CeremonyDirector.busy()` for ceremony state: pausing rendering does not cancel its timers.
- GPU selection comes from `setSelectedSet(selectedIds)`. Mixed node and edge selections cannot be represented
  by the single-node projection; reconciliation uses `projectEdge`, not a pick action.

Settles update affected GPU ranges once per frame. Reduced motion freezes pulses and snaps growth. Spatial
queries scan stored nodes when traversing grid cells would cost more. These bounds do not establish a
frame-rate guarantee. The [capture rig](../../../scripts/roadmap-rig/APPARATUS.md) checks settled pixels and
DOM geometry; `scripts/benchmark-board.mjs` measures the Board under CPU throttling; hardware-backed timing
needs a separate run.

## Synchronization and storage

This section is roadmap's own sync, which the room reads with the switch off; production's room reads the device's
copy (Reading the device's copy, above), and this sync goes with the Roadmap on the engine tree's node
`m5-delete-roadmaps-own-sync`. The [graph synchronization contract](../../../../docs/GRAPH_SYNC_DESIGN.md) defines
the wire format, coverage, acknowledgements and durability limits.

**Registers.** A node's last-writer-wins registers are one list (`NODE_REGISTERS` in `carry/oldFormat/lattice.js`) that the join's
clock, the frontier, the frame and Undo all read. `opens`, the tree a step opens, is one of them: joined by its stamp,
stored, owed to the server until confirmed and restored by Undo like the rest. A step that owns a subtree takes none: the
session takes a pointer out of any write on it before the write is made, Undo and Redo included
(`withoutPointersOf`), and never owes its mark. A pointer it holds above what the server confirmed, unsent, or one an
ack says the server refused (`subgraphAck.refused`, `owns-a-subtree`), goes back to that confirmed value, the one register
a lattice steps back (`TreeLattice.restorePointer`), and leaves the act that wrote it. One still in flight when the step
comes to own a subtree waits for its ack, as the server may have stored it before the subtree came. Saves join, so the
device's record can keep the refused stamp; the next subscribe answer puts it back before anything is sent. The server
hides the pointer from a caller who cannot write the tree, so only a writer's answer speaks for pointers: `SyncSession.reach` is the subscribe
answer's `reach`, and a `sign-in-required` or `no-such-tree` refusal turns it to `reader`. A writer's full graft is the
server's word on pointers, an older or empty one included. A reader's, or an answer with no `reach`, leaves confirmed the
pointers the server confirmed before (`TreeLattice.pointers` carries them across the rebuilt baseline); while the session
reads as a reader no pointer write leaves the device, and one it wrote stays owed until a writer answers. An answer that
turns from reader to writer subscribes again from an empty vector, so a pointer changed meanwhile arrives.

**Gestures.** Shared structure and private progress use one socket and HLC clock but separate frames. Pending
writes are derived from lattice state. `materialize.js` turns each local gesture into stamped field writes;
refusal handling uses machine codes rather than error sentences. `EditNode` stamps the changed name,
description, kind and prerequisite edge additions and removals together. `SetNodeTree` stamps the tree a step opens,
`''` for none, and writes nothing for the tree it opens already. A local write that takes a pointer away releases
the mark set aside on its step, as a peer's frame does. `DeleteNode` and `BulkDelete` retire
all present incident edges of their deleted steps in the same stamped gesture as their tombstones and
respliced edges, so those edges cannot raise the masked-work Restore offer after a reload. Undo restores the
captured node lives and edges; concurrent peer edges stamped after that gesture stay recoverable through
masked work.

**Device storage.** The stores in `persistence/` keep what never syncs: the last place, the view and the Graph's overlays,
the legend, workspaces and the ledgers. Each reaches the browser's storage through `browserStorage.js`, so a browser that refuses storage leaves a room
that opens and remembers nothing, with nothing reported.

**A write acknowledged is a write kept or a write that says so.** A browser that refuses the sync database leaves the same
records in the document's memory (`SyncStore`, one console warning, no Issue). The epoch check, saves and Discard run as ever,
a signed-in owner's writes reach the server, an unsent write survives a roadmap switch in that document, and only offline
durability is gone. A database that opens later in the document takes those records back. A read that fails on a database that
opened means the send cannot be made: the bank stays, `roadmap-sync-send` reports, and the lane stands the existing refused card
with Retry and Discard. A signed-out plant has nowhere else to stand: `bearLocalTree` and `bearImportedTree` throw a `SecurityError`
unless the device index takes a write and the database opens, and a save that fails takes its index row back.
The new-roadmap door asks `deviceKeepsTrees` first: short of a signed-in account, a browser that will not keep a plan says
*Couldn't open this device's saved work* and offers no field, and holds that line from the shell's own alert so it is said once.

**Local failures.** Every local structural apply, including dispatch, targeted revert, global Undo and Redo,
tree rename and guide write, contains notification, persistence and transport failures after the lattice join. Applied
dispatches keep their receipt, and persistence or transport failures mark durability at risk. Pre-apply
failures still throw. A progress mark's save reports the same way. The receive path stores the lattice and its
separate confirmed baseline. Socket send failures preserve pending writes and reconnect for a fresh graft.
A server frame whose notification fails reports `roadmap-sync-notify`; one that cannot be parsed or joined reports
`roadmap-sync-frame` once per session, a subscribe answer whose `subtrees` holds an entry with no step or id among them,
and so does a `subtree` frame that names no step or subtree, or a step the tree has never held, which takes its seq and
keeps nothing; a stored lane that cannot be read reports `roadmap-sync-restore` once, and the graft fills it. Invalid
progress rows are skipped individually and report `roadmap-sync-progress-mark` with only the
progress lane tag; valid marks in the same server frame, stored record or legacy drain still join. A socket with no inbound frame for ten seconds, online and in view, reports `roadmap-sync-socket` once; any frame
clears the count, including a refusal, so a signed-out device tree stays quiet.

**Status.** `SyncSession.subscribeStatus` delivers immutable snapshots of both lanes' unconfirmed user writes,
pending gestures, unconfirmed in-flight frames, socket phase, browser connectivity and the current refusal.
`carry/oldFormat/pendingWrites.js` owns unconfirmed-register comparisons and pending-gesture accounting for the session,
stored lanes and device-tree renames and guides. Status and transport share the per-register outbox rule against confirmed baselines, independently of
the subscription's actor coverage; transport excludes identical stamps already in flight. A full structure graft
replaces its confirmed baseline; a lower room sequence triggers an empty-vector resubscribe for that full state.
Partial grafts join structure confirmation, and every complete progress graft replaces its confirmed overlay.
Lost server writes then become pending and replay; write replies and heartbeat pongs settle unanswered frames.
Each local gesture contributes one HLC stamp, or one per frame when it is too large for one (`sync/frames.js`), and its written register references under its first. Pending gestures persist with each lane, survive retries and reload, and clear on confirmation of
their fields or discard. A partial acknowledgement or a newer unrelated write cannot confirm the rest of a
gesture. Legacy records recover distinct surviving stamps; overwritten gestures cannot be reconstructed. A stored
gesture's reference to a register its lane's lattice does not hold — a node position a stored record still names,
or a mark whose stamp no mark can carry — is dropped on load and save (`retainedGestures`), so it is never owed.

The session keeps one refusal per lane; ownership and authentication refusals keep their existing host path.
Reading the snapshot does not mutate those facts, and status emission does no work without subscribers. The
drain path clears refusals whose lane has no pending writes. `subscribeRefusals` delivers refusal records
independently of status snapshots; the host attaches one reporting callback per session, deduplicating bounded
codes without React state updates.

`room/useRoomSaving.js` derives Offline after a three-second socket grace (immediately when the browser is offline),
Saving after 300ms pending, and Saved for two seconds after a live drain. Refusals suppress Saving and Saved.
Discard rebaselines do not count as user writes or produce a Saved announcement, and an online rebaseline does
not claim Offline. The host supplies the clock and publishes through the product-neutral
`shell/roomStatus.js`. Sync status belongs to signed-in owners; readers and the demo publish none, and a
device line takes precedence.

**The Shell's slot.** The room-status service separates its registration lease from the current payload. An
eligible owner keeps that lease while idle; releasing it removes the Shell slot, and a superseded lease can
neither publish nor release the next room. The Shell mounts an empty polite live region before its first text
and keeps the node across idle, Saving, Saved and Offline. From 1280px the line is visible; narrower, the short
form where supplied. On a phone an idle status, Saving and Saved draw nothing in the head and take no room there, so
all four room tabs stand whole beside the room's ⋯ and the seat from 320px, after the mark from 360px. Only Offline
draws its slot, taking the mark's room while it stands; beside it the tabs stand whole from 390px and narrower scroll
with the current one in view. From 744px status hugs its words, 16px before what follows it; the room
tabs stay fixed as the status changes wherever the head's end leaves them its centre, and the seat's target ends 16px
from the viewport edge.
Phone device-only rooms keep an empty publication for the Sign in seat, with their device text below the identity row. Readers
and the demo publish nothing: roadmap's `signInSeat` alone gives them the Sign in seat, with no slot, and the global
offline notice stays theirs. The device lines' short forms are *On this device* and *Signed out*, so the line and the
room's verbs fit beside the centred tabs. The global offline notice yields only while a room publishes
`connectivity: 'offline'`, before first paint; a registration or device-only line does not replace it.
An eligible signed-in room subscribes to the platform sync session and publishes Offline inside the same
publish that turns it offline, so React renders both together and never commits the global notice; its
ordinary sync reading then keeps that publication.
Below 744px Saving and Saved are announced only, and below 360px Offline uses a named icon button
whose controlled Tooltip opens below the slot for four seconds, until another tap, an outside tap or Escape.

**Refusals.** The host passes refusal code, refused-lane gesture count and stable Retry and Discard actions to
the shared `RefusedSync` on both views and the owner's step page. While a step is open, only the page mounts
the notice, at the top of its column above the title; a phone's page uses the stacked notice. The notice owns capacity-specific Retry suppression and uses the
refused-lane count for its message and Discard label. The Graph measures its notice into the camera's usable
viewport and clears an active naming dock or tablet tool from 744px; on the phone Graph the refusal card clears the
reader's Fork pill. Retry clears the refusal and reconnects through the existing
graft and flush path. Phone toasts wait while a refusal stands so Retry and Discard stay reachable, except a held delete and
its failure: a hold must run and its Undo stay reachable, so that toast stands above the refused card, as the bar's stacking in
03.13 does, with no overlap at 390 or 320.
The step page retains the notice with disabled actions while its existing Discard callback settles, then follows
the published refusal state. A failed replacement keeps its actions available. When an activated notice leaves,
focus returns to the step's state in its meta line, respecting a later focus move and nested dialogs.
The creation composer and TreePicker keep unresolved notices beneath their modal isolation. Inline shared-field
edits keep the notice visible and retain their draft, caret and focus; while the room rebaselines their save waits and the field stays open. Recovery never clears private Workspace. This follows approved
[flow 43](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1211-104922).
Progress-based completion Undo stays available during a structure-only replacement and rebaseline, its durable
save waiting for the replacement's new epoch. Structure edits stay blocked during rebaselining, a
progress-lane replacement blocks progress editing, and the composer keeps its draft with saving disabled. An
unsent held delete stays available.

**Tree registers.** The title and the guide are the tree's own registers beside its graph and legend. A rename or a guide
write stamps one register outside the undo journal and saves with the structure lane; a flush sends its writes in stamp order,
each register in a frame of its own, so a refused register strands no step edit; a device tree's stamped guide reaches the
server through the claim's first flush, once the tree exists there, since a planted document never sets one.

**Created time.** Each projected step carries `createdMs`, the wall time of its add stamp: when it joined this
tree. Create stamps it, an import stamps it on a step the tree did not hold, a fork re-adds every step at the
fork, and edits never touch it, an import's re-send of a step the tree holds included. A genesis
seed reads `null`, unknown. A restore re-adds the step with a fresh stamp, so its `createdMs` becomes the time
of the restore.

**The store.** `SyncStore` keeps projected `frame` and `progress` lanes, `lastSeq`, per-lane `epochs`, and
separate server-confirmed baselines in one IndexedDB record. Baselines join server grafts and live writes, or
the exact retained sent writes after their acknowledgement; local pending writes never enter them early. A
legacy record starts at epoch zero with unknown confirmed baselines.

Every save carries the epochs its writer loaded. Its transaction joins only matching lanes and returns a typed
stale result for any older epoch; an unaffected lane can still save. Discard atomically takes the registers its tab
showed out of the refused lane, over the confirmed baseline, and increments only that lane's epoch; another writer's unsent
registers stay in the record, and the discarding tab flushes them with its next graft. The current session projects the
confirmed lane immediately, without waiting for storage or a server reply; a failed replacement restores the pending
projection. The Board skips regroup animation for the replacement. An offline reload opens the stored
confirmed roadmap. Discard prevents stale saves and re-sends after the atomic epoch bump; it cannot retract
frames already sent before that commit or undo writes the server has accepted.

Epoch notifications tell live tabs to adopt the stored lane and reconnect. An adopting tab keeps the writes its own
replica stamped and the server does not hold, stores them and sends them after its graft, so a discard elsewhere takes only what
that tab showed; it blocks new edits until the graft, as the discarding tab does. Every structure or progress write
send checks its epoch inside an IndexedDB read transaction, and a read failure keeps the pending bank; a
delayed epoch notification cannot bypass the check. A closing session's socket waits for sends that have begun. Epoch subscriptions close with the session. Renaming a
device tree or writing its guide carries the loaded epochs and retries a stale result; moving one keeps its source if the
destination rejects an epoch. Saves are serialized, expose their transaction result to the caller, and keep
the queue usable after failure. An in-memory edit alone is not confirmed durable.

A closed socket clears both lanes' in-flight bookkeeping without dropping their pending lattice writes.
Progress rejections also clear their in-flight entry. Events from superseded sockets do nothing, reconnect
timers are deduplicated, and closing a session sets its phase offline.

**A retired build.** The server retires this build with one exact answer, `410` with the body code `client-update-required`,
from a roadmap write route (`TreeRegistry`'s create, patch and delete) or from the socket's path; any other answer is not
retirement. A browser cannot read why an upgrade failed, so a socket that never opened is followed by one plain `GET` of its
path, never offline and at most once a minute for the page (`sync/retirement.js`). From then on, one fact for the page
(`buildRetirement`), every session lets its socket go and never reconnects, keeps every unsent write in its store and saves
each new one there, and stands offline; every write door fails as a request that never arrived, so a plant falls back to a
device roadmap, a claim stops, and no Issue reports it. The next build carries the store over. The page reloads for it
while a roadmap session is enlisted, once a window (ten minutes, a `sessionStorage` mark), when nothing a reload would lose
is open — no step draft, active or retained, no text field in focus, no dialog, no held delete or Discard, no surface's
hold (the new-roadmap page holds while it keeps a typed name or plan) — and the person is between gestures or the page is
hidden. It first saves every session, and stays offline unless each save succeeded in a store kept on the device. A page
that comes back to the same retired build stays offline until its window ends, then tries once more; a page that cannot
keep the mark stays offline.

**Device trees.** `LocalTreeRegistry` associates device trees with accounts, and device reads require a server
answer or the shell's restored active bound replica. A remembered face does not authorize a store read. On a
cold 401 or offline read, the registry bounds its wait for the engine's holder answer to two seconds, so a
stuck engine cannot indefinitely hold public links, the demo or the roadmap list. The shell's owner rule
refuses restoration during sign-out or pending cleanup. A session lapse keeps the device owner and pending
work without granting session authority; the room shows the lapsed device line. The same account's sign-in
resumes synchronization without remounting the room. When the server confirms a different account, the shell
synchronously unmounts the previous holder's room and shows its loading state through device cleanup and
account binding. Pending cleanup also blocks the room on reload; a failed cleanup keeps it blocked for retry.
A fresh sign-in can retry an unavailable read; ordinary signed-in cold loads compare against
the owner the read actually used and do not reread when the shell settles. Explicit sign-out and account
replacement atomically record pending device cleanup with the replica transition. The shell replays it before
engine networking on reload and clears it only after product cleanup finishes; roadmap blob deletions must
commit before their index stamps are removed. A failed cleanup retains the marker for retry. The marker grants
no session or device-read authority. `ProgressStore.drainInto` migrates
older local marks into the private lane. Through this sync (`LatticeReading`), displayed completion dates use the
server's `markedAt`; local completion clocks support only incomplete local history. The room that reads the device's
copy dates them by the person's own time (Reading the device's copy, above).

**Sharing.** `ShareDialog` waits for successful publication before copying a public `/t/:id` link. The owner
sees that anyone can view or fork it and that it may appear in the gallery. Clipboard failure leaves the URL
selectable; owners can make a tree private again. Chosen from a control (`anchor`, the head's Share icon), it is a
popover 6px under that control and flush with its right edge (I.07): a modal dialog named by its title that starts on
its first button, keeps Tab inside, holds the room's keys, and closes on Escape, its ×, a press outside it or the
control pressed again, handing focus back to the control unless the press took it elsewhere. While a visibility write
is on its way it holds against all four, as the dialog does, so a refusal is said in it. It closes when its control
stops being drawn, as a head narrowing past 760px folds the icon into its ⋯, which then takes focus; held for a write
it stands at the window's top right instead, and the next fold after the write answers closes it. Chosen from a menu
row, which hands no control, it is a dialog.

## Open work

- A WebGL2-capable device whose renderer fails to build still crashes the room through the existing render
  boundary; shader and program errors are not treated as WebGL2 absence.
- Context loss after a successful construction is unhandled.
- Desktop Activity has no destination without the Graph; its row offer and shortcut stay absent pending a
  design in the [consistency ledger](../../../../docs/design/consistency.md).
- Icon slots are reassigned by distance rank each frame; stable node ownership could remove unnecessary
  sorting and slot swaps.
- Remote structural deletion prunes scene selection without pruning React's selection sets, so the
  multi-select count can go stale.
- Undo does not reconcile the append-only activity log; rows for removed nodes render muted.
- Layout runs on the main thread, under the Board too. Large trees and repeated live edits need an interactive
  latency budget beyond the tuck ceiling.
- The unlinked-node reconnect tag, activity burst coalescing and narrow activity-dock collapse are not built.
  Design gaps belong in the [consistency ledger](../../../../docs/design/consistency.md).
