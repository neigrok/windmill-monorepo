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
| `i18n/`, `copy.js`, `reportFailure.js` | The catalogs every visible string reads from; the words and count sentences several surfaces read; the static-name Sentry report |
| `registry.js`, `rails.js` | Roadmap's registry, and its rails: that registry, the store `wm-sync/roadmap`, the address `/roadmap` its replica syncs under, and the key `/v1/me` names its replica by |
| `accountAnswers.js` | Roadmap's part in a sign-in, a sign-out and an account closure: the words its question asks, what it counts, and what the browser forgets |
| `OpeningMarks.jsx` | The marks of a step that opens a tree, its subtree or the tree its pointer names: one glyph and one bar for the Board, the step, the Graph's chrome and a node's centre |
| `markdown/` | The roadmap's Markdown (the step page's P.10): `markdown.js` reads a description, a note or a Coach answer into a tree of allowlisted blocks and inlines, into plain words (`markdownText`) and into its source cut at its marks (`sourceSegments`, for an editor that inks them lighter), and holds the rule a link's address opens by (`opensApart`); `Markdown.jsx` draws the tree with React elements only, in one root (`Markdown`) or a block in a frame of the host's (`MarkdownBlock`, read through `useMarkdownBlocks`), a web link opening apart where its address passes `opensApart` and parses, a `?step=` link through the host's `step` adapter, and reads the plain words for the Board card's excerpt and the Graph's About (`useMarkdownText`); a reading that throws shows the text as written and reports `roadmap-markdown-parse`. `md.css` gives the structure in em, the host its size. The rules and the cases every surface reproduces are `packages/api-contract/roadmap/markdown/` |
| `room/` | What the room holds: the load and its reading of a roadmap on the device's copy, with a roadmap's birth there, and where the tree sits, the view, progress, the scene, the open step, the tree a step opens and the way back, the row's reads and the verbs it publishes in the Shell's head, the band, who holds the roadmap and the lines that tell its owner a change of theirs landed |
| `model/` | Graph validation, trunk selection, unlock rules, what a step's tree has come to and where a tree sits among the trees, what attaching one sets aside, the owner's marks as the progress route answers them (`ProgressMarks.js`), legend, workspace and spatial queries, and the domain's read of what a delete or a Reset would do (`effects.js`). Independent of React and WebGL |
| `identity/` | The row above both views: title, roadmap sheet and switcher, progress, view switch, Find and the slot Display stands in |
| `folders/` | The person's folders of roadmaps: the page's folder sections, their ⋯, name, guide and delete question, the one picker a roadmap moves by, what each act says and tells (`FolderActs.js`), and what this browser keeps of a fold |
| `display/`, `RoomMenu.jsx` | Display ⌄, how the room shows its roadmap: the Board's Sort and Filter by kind with its chips, the Graph's highlight, legend and minimap, and the phone dock's Display sheet; the room's menus that Display and Focus ⌄ open |
| `guide/` | The tree's guide: its draft and bound, who sees it and where a save goes, the guides of the holder's trees above it, its entry on the tree (in an owner's title menu from 744px, in the owner’s Roadmap sheet on phones, beside a visitor's title from 744px, below the head for phone readers) and the note it opens |
| `board/` | Query and columns, regroup, held actions, the shared toast, card gestures and selection |
| `step/` | The step page, its fields in place, the owner's private layer and the relation line, the composer and its picker, the tree picker and its choices, and the step's address |
| `graph/`, `graph/tree/`, `graph/tablet/` | Canvas chrome, docks, writes, selection and what a changed roadmap does to the picture; the desktop step panel; the tablet's panel |
| `layout/` | Deterministic layout engines behind `index.js`, and the arithmetic the Graph's picture is computed with |
| `scene/` | WebGL batches, camera and its framing rules, DOM overlays, picking and pointer tools |
| `persistence/` | The HTTP repository of what the server alone holds of a tree, device preferences and ledgers |
| `shortcuts/`, `input/` | The room's keys and the pure hold recognizer |
| `activity/`, `ceremony/` | Activity presentation and animation sequencing |
| `paste/`, `quests/`, `demo/` | Import grammar and composition, the starter quests' shelf, read from the shared roster (`packages/api-contract/roadmap/quests/`), and the playable demo |
| `share/`, `browse/` | Publishing, Fork (`share/forkTree.js`), portraits and the public gallery |
| `kept/` | Kept on this browser, the one list of what cannot land (§6, flow 49): roadmap's notices in every scope read by the domain, each in the list's words, offered from the shell's account menu and shown as a dialog or as pages, with Copy and Discard; `RoadmapSession.jsx` mounts it beside every room |
| `settings/` | Roadmap's section of Settings: the export of every roadmap the room reads |
| `marketing/` | Product landing, metadata and self-playing scenes |

Every string a person sees is a `roadmap.*` message: in `i18n/entry/en.json` when a file the brand root loads shows
it (the route table, the landing head and the brand root's picture) or when Home's row and the room share it, in
`i18n/app/en.json` when only Home's row shows it, in `i18n/settings/en.json`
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
the guide's note, the phone's roadmap sheet, a draft's recovery and its discard question, Kept on this browser), the draft notice
in the Shell's notice slot, the pages that are not the room (Your roadmaps, the birth page, the quest shelf, Browse),
and Coach's docking, which asks whether the window leaves the room 744px. A phone card's swipe reads the window's edge.
The editor follows the window's band too (`editorOf`): a desktop window keeps the desktop editor (⌘A, ⌘Z and ⇧⌘Z,
Delete, the Graph's letters, the selection bar, legend editing) while a docked Coach lays the room out as a tablet, and
the owner's touch editing is a tablet window's; the room never offers both.
A room in its phone band is as wide as its window, since Coach docks only where the room keeps a tablet's width.

| Role | Who | Can |
|---|---|---|
| `owner` | The account that owns the roadmap, on an app address | Everything |
| `reader` | Anyone on a shared address, or anyone an app address loaded someone else's roadmap for | Read both views and the step page; Share copies the link; Fork |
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
5. Non-demo readers of a roadmap that is not theirs open on the Graph, whatever they last chose.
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
owner gets Share (an icon), Coach's ✦ (an icon, its tooltip naming ⌘K) and the
labelled New step, with Activity (A), Export, Settings and Keyboard shortcuts behind the head's ⋯, Keyboard
shortcuts only while a fine pointer may be present. A visitor gets Share and the labelled Fork, after Coach's ✦, which
the demo has none of. Under 760px the head's ⋯ holds them all. An owner's Share hangs `ShareDialog` from the icon that chose it; from a row of the ⋯, which is gone
as it runs, it stands as the dialog. A visitor's Share copies the link and says so. Settings opens the settings
page on the roadmap's section (`/app/settings#roadmap`). New step's composer and Coach return focus to the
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
change. A room that opens on the Board (`useRoomView`'s `opensOn`, the view decision the tree's arrival will take) holds
the Graph's first picture (`useGraphStructure`'s `holdPicture`) and draws it from the tree as it then stands once the
page is idle after the Board's paint and at most two seconds after the Board first asked, at once, before the Graph
shows, where the person switches to it first, and as the room leaves where it leaves first. Drawn late, it hands the scene
again the states, arcs, selection and a Coach preview (the scene's `preview`) the room told it meanwhile, and keeps the
step the person has open as the place's; no camera is kept for the roadmap until it is drawn, and a draw that throws
reports `roadmap-load` and stands as a failed load. The kept place is read under the layout the draw used. Without WebGL2 it installs the tree and model with null scene bounds, seeds activity and
starts following without any scene or camera calls. Layout is synchronous and cached by graph structure, effective
engine and, for caption-aware engines, labels. The reading is `room/ReplicaReading.js` (Reading the device's copy, below).

The repository judges its own reads, and `BoundaryFailure` says so to any catch above it. A failed activity read reports
`roadmap-activity-load` and costs only the feed.

A failed Board load at 744–1023px offers `RecoveryTreeSwitcher` to authenticated account-root navigation,
independently of the failed tree's ownership. Shared routes never offer this door. A signed-out route offers it where
the anon replica's list holds the roadmap. The switcher lists the person's roadmaps as the replica keeps them, the
account's and the browser's alike (`listHeld`, the room's `heldTrees`); before the copy opens it cannot say which are the
person's, so the list fails, with Retry list, and reports nothing the copy's own failure has told. Recovery has no current
tree, counts, checkmark or edit actions.

Retry list reads the list again, while the central Try again repeats only the requested roadmap load. Search matches available rows, and expand controls appear only for relationships
established by returned openers. A child shown beneath an expanded row is omitted from the flat peers; a child
shared by several expanded rows remains under each proven relationship. Moving an expanded child into the
one-level nested display closes its own expansion, leaving its children available through other expanded rows
or the flat list. Collapse restores flat peers, and search always shows flat matching rows. Rows navigate only
returned IDs. The popover focuses Search, its first action
or Retry list after the read; Escape restores the trigger, outside dismissal preserves the clicked focus,
and late replies cannot reopen it. Browser history supplies Back. New roadmap and the gallery use their existing
navigation callbacks.

Once loaded, the reading follows the device's copy: local gestures and remote changes both produce a projection through
`graph/useGraphStructure.js` and `scene.applyModel`, and the room's `projectionRef` holds that projection.

A saved camera is scoped to its layout engine and format. Without one, an owner opens at working zoom over the
frontier and a visitor receives the whole-tree fit and arrival ceremony. The owner's first view reframes as
chrome measurements arrive until the reader moves the camera. A plant from paste or a quest fits the whole tree,
cascades and ends on its one line. A fork opens on its Board and says what happened, counting its own steps. The
scene stays silent unless it is told what to say. Without WebGL2, the planted summary and welcome-back recap
have no Board presentation and are absent; their undrawn states are in the
[consistency ledger](../../../../docs/design/consistency.md).

### Reading the device's copy

[Roadmap on the sync engine](../../../../docs/foundation/roadmap-on-the-engine.md) §8.4 puts the room on the replica,
which only a server that serves roadmap's scopes answers; Web Deploy holds a release where the running server does not.
Settings' export reads the device's copy too (`settings/RoadmapSettingsSection.jsx`). Every room reads through
`ReplicaReading`, the demo's among them:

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
  the creation's Undo keeps, so a roadmap an Undo has not yet taken away never reads unread (`HeldRoadmap.made`), or the
  server has sent nothing of it (the domain's `roadmapIsRead`; signed out, or made offline), so a roadmap made here
  stays read while its scopes boot in any order. Every account change lets the `made:` rows go (`forgetReplicaRoom`).
  A subtree the server joins to the one another device planted under the same step first loses its `made:` row, and
  its landing note moves to the joined subtree, joining any note already there (`renameDeviceKey` and `mergeDeviceRow`,
  roadmap's write map hooks in `domain/records.js`). Until then the room shows its loading skeleton, so its first view, its
  counts and its Board are decided on the whole roadmap, never on the rows a pull under way has brought. While it waits, each publication
  asks only whether the roadmap is read (`HeldRoadmap.readable`): `ReplicaRoadmap` reads the account on first asking, and the domain reads
  each roadmap once while its records stay the same (`HeldRoadmap.tree`). The person's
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
  the snapshot's `pending`), the domain's `RoadmapAccount` reads them, and the open roadmap comes out as the room's tree data: present steps in authored order, each following what `FollowGraph` reads it follows through
  absent steps (D-5), a step's `opening` from the account's `openingsOf`, the kinds that own their hue (`LegendRead`),
  its name and `TreePlace` from where the account locates it, the owner's marks with the dates `RoadmapAccount.progress`
  reads, the owner's workspace from the overlay, the guides above from `RoadmapAccount.guides`, the roadmaps' alone
  (`useRoomGuide` asks the server nothing), and the switcher's and the sheet's list in the order of `RoadmapAccount.list`;
  `groupedList` gives the same rows in the person's folders and those in none, and `ReplicaRoadmap.filed` the folders an
  owner's open root can move between and the one it is in. A reader's roadmap is
  read without its overlay: the room shows a reader the owner's marks. It decides nothing: a rule it would need belongs
  in `domain/`.
- **Following.** Each publication of an observed scope is read once it has reached every observation; a roadmap whose
  records did not change answers the reading it answered before. A changed one stands through the room's `onTreeChanged`;
  the owner's marks go to `RoomProgress.adoptRemote`, as another device's do, with the marks still being written laid
  over them, and the workspace and guides are seated again. A roadmap that stops standing while the room is open keeps its last picture; the next load says it is not there.
  The room's activity feed is the server's (`GET /v1/trees/{id}/activity`), asked only where the server holds the
  roadmap as the room opens (`served`): a reader's, or one of the account's whose row in the list it has received, whose
  failed read reports once a visit (`roadmap-activity-load`). A roadmap the server has not received, the browser's own
  signed out or one whose first push has not landed, asks nothing and shows the visit's own changes alone.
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
  `ReplicaReading` answers `subscribeStatus` and `statusSnapshot` from the engine's
  `connection` and its auth and upgrade stops (Offline while the browser reports no network, and after the grace while
  the server goes unanswered), and the `outbox` counts of `tree/T` and its overlay the server has not taken, ready or
  sent, those a command predicts into them included. It never says refused: what cannot land waits in Kept on this browser.
- **Kept on this browser.** Roadmap's session (`RoadmapSession.jsx`, the route table's `session`) mounts
  `kept/KeptHere.jsx` beside the step draft's provider, above every room. It reads roadmap's notices in every scope through
  the engine (`useSyncNotices`), a forgotten roadmap's `scope-dead` among them, and `kept/KeptChanges.js` reads each through
  the domain's `cannotLand` into a kept change (flow 49): its reason, its title (its own words, else the name the device last
  read of it in its roadmap) and every word it holds. While the list shows
  anything, the session offers the shell's account menu `Kept on this browser · N` (`useAccountRowOffer`), N the
  list's count. Choosing it opens `kept/KeptList.jsx` on the document's body, in the Instrument look the boards draw: in a
  window of 1024px and wider a dialog below the room's head, the list beside the change it selected, Discard
  asking in a popover anchored to it; below, a page under the shell head with the step page's bar, the list with
  its count, a page of a change with its acts in a reach band, and Discard asking in a bottom sheet.
  Discard dismisses the change's notice; its question goes with a change that leaves the list meanwhile. The list closes
  when its last change goes; opened with nothing in it, it says *Nothing is kept on this browser.* The boards do not draw,
  so the list does not build: a layout for 744–1023px (the pages show there) and a change with no words of its own (a mark,
  a pointer, a link between steps), which is neither listed nor counted. Each change that cannot land is told once
  (`roadmap_write_cannot_land`), and a notice no rule lists reports `roadmap-kept-unexpected` once, `kept/toldNotices.js`
  keeping the told ids for the page load and, where the browser keeps storage, the ids of the told notices the engine
  still holds. A Discard the engine answers `false`, the notice no longer held, closes the change quietly.
- **Sign-in and sign-out (flow 50).** The engine's lineage rule adds the roadmaps made signed out to an account that
  holds none without asking. Where it holds some, the shell asks *Add your roadmaps?* in roadmap's words
  (`accountAnswers.js`, through the route table's `sync` group): every roadmap the signed-out work changes, as its
  Discard takes all of it, in the order the browser first changed them, a subtree's work its root's: the browser's own by
  name, and another's, such as one whose step the person marked as a reader, as "{roadmap} · N changes", named as the
  anon replica holds it and never from another replica. A roadmap made and deleted signed out goes unnamed; work that
  changes no roadmap of the browser's own is added without asking, its Coach conversations with it. Coach's conversations
  and proposals are records of the same work, in the anon replica's `self/roadmap`, so one answer takes them with the
  roadmaps they name, whose ids they keep. Where the work holds conversations the question is *Add to your account?*
  (Roadmap Coach 10.4) instead, one sentence counting the browser's own roadmaps, its conversations that still stand and
  the changes to another's roadmaps, which its Discard asks again in the same count. At sign-out, where every unsent change is roadmap's,
  the shell asks *Keep unsent changes?* with each roadmap they change and how many; any other sign-out keeps the shell's
  words.
  A change is one act of the person's, the engine's entries of one gesture: making a roadmap, which writes its record and
  its first words, is one change, and so is a gesture composed over several scopes. Escape
  cancels either: a cancelled sign-in signs the account out and leaves the work on the browser, unsent. Each step is
  told (`roadmap_signin`, `roadmap_signout`). A sign-in's Discard also takes what the browser kept beside the roadmaps the
  work wrote (`forgetTreeResidue`): the legend, the ledgers and the last place of each that no replica holds any more, once
  the sign-in is answered. A tab that closes before then leaves them for the next sign-out's sweep.
- **Sign-out.** Roadmap's `forgetDevice` runs the same module's sweep after the engine's sign-out, Keep or Discard, an
  account replacement or a closure, and again at the next start where one was cut short: it takes every `landing:*`
  device row from each replica the device holds (Keep leaves the account's dormant replica with its device rows), the
  told notice ids, and the legend, the return and milestone ledgers, the last place and the share residue of every
  roadmap but the anonymous ones (the anon replica's and those it reads, `persistence/deviceResidue.js`). What Keep holds
  for the next sign-in, unsent work and kept notices, the engine keeps.
- **Readers.** A roadmap not in the account's list is someone else's: the room reads it as a reader, with its owner's
  marks from `GET /v1/trees/{id}/progress` (§7, a read that stays) or the steps' seeds where that read fails, the failure
  reported once a visit (`roadmap-progress-load`, as the activity read's is, Following above). The replica holds none of
  the owner's marks of a subtree, so a step that owns one stands on what that read's `subtrees` says the subtree has come
  to (`HttpTreeRepository.loadProgress`, then `ReplicaRoadmap.seedOf`), through every change the room follows until its next load; one the read says nothing of, or whose read fails,
  stands `unread`. No subtree is subscribed for it. A link to a readable roadmap opens it this way signed in or not (the
  anon replica pulls the readable trees it opens), its tree scope and each roadmap's above it subscribed as the room opens
  and dropped as it leaves; a subtree's door is a new room, so the subtree is subscribed as the person goes in. A
  signed-in reader's own overlay of the roadmap comes with its tree scope (E-3), where their own marks live; the room
  shows the owner's, and offers a reader no mark. A roadmap the person may not read, a private one a stranger opens among
  them, is in no address: the load error.
- **The demo.** The sample at `#/demo` is a public roadmap of the house account (§7, §8.1), and its room opens as a
  reader's does, whoever's list holds it: its tree scope subscribed as the room opens and dropped as it leaves, each
  subtree its steps own standing on what `GET /v1/trees/{id}/progress` says, and the server's activity feed. Its marks
  are the demo's stage (`stagedMarks` in `demo/demoStage.js`) in place of its owner's, so its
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
  browser's anon replica (§5 Signed out) and signed in in the account's, which the engine sends. A birth answers its roadmap once the creation commits, and whether it was born in
  the anon replica as the engine stood before it: marking the done steps is a second commit, and a refusal or failure
  there reports `marks` and costs the marks alone, so a retry never makes a second roadmap. A birth that plants nothing
  throws a `BirthFailure` with a bounded reason, `unkept`, `unopened` or `refused`, which the door's
  `roadmap_board_create` carries; only `unopened` and `marks` report. A browser whose copy could not open is told before
  anyone types, signed in or not. `#/app` with no roadmap named goes to
  the newest of the person's list as the replica keeps it (`ReplicaReading.followRoadmaps`), or to the quests, once the
  device can say what each roadmap is. Where the copy does not open within `FIRST_COPY_MS` the reading tells why
  (`roadmap_load`) and the door waits, going once the copy opens, however late; where the copy cannot open at all it
  cannot say which, so it stays.
- **What to do next, outside the room.** Home's row (`HomeRow.jsx`) names the first step in Up next, in the Board's
  order, on the person's own roadmap that changed last: the domain's answer (`RoadmapAccount.nextUp`), read through
  `ReplicaReading.nextUp` once the device can say what each roadmap is and again as it changes, the account's signed in
  and the browser's own signed out. With every step done it says how many, on a roadmap nobody has written it names the
  roadmap, and with none it goes to the quests; a roadmap the person only reads is never named. The row loads the reading
  with its first use, so Home carries none of the room's modules. It holds its place until the copy answers; a copy that
  cannot is unread, not empty, and the row says so with Retry, which pulls and reads again. The demo's coach reads the
  copy's list to know whether a person signed in owns a roadmap. Each row carries the hue most of its roadmap's steps
  wear as `dominantKind` (the domain's `listing`), none while the device has not read it.
  The rows run newest first by the server's last receipt of each roadmap or, of one the server has received nothing of,
  as every one signed out, by the newest stamp the browser holds of it (`stampedAt`).
- **Writes.** `ReplicaReading` is the room's write door: the kit's `ActionRunner` over the engine, and
  `room/ReplicaSession.js` over it, which on the person's own roadmap stands in `sessionRef` and takes the room's write
  paths' calls (`SkillTreeView.replica.browser.test.js`); a roadmap's own deletion is held (The switcher's delete, below).
  - *Out of the Undo stack:* the owner's marks are each step's `Complete` or `Reset` (whether a step's pointer
    opens a standing roadmap read from the account, as the domain asks); a roadmap's name, from the room or a switcher's
    row, is `WriteRoadmap`, and a subtree's is its owning step's label (`ChangeStep`); the guide is `WriteRoadmap`, the
    share dialog's visibility `SetVisibility`; the workspace's edits go through `ReplicaWorkspace`, subtasks and links by
    the domain's workspace actions and the note through a draft of it, opened on the note its field opened on and saved
    in place. Each such act is
    released at once, so the engine keeps no Undo of it.
  - *Folders:* `session.folders` (`room/ReplicaFolders.js`) writes the person's folders from any surface that lists their
    roadmaps, out of the Undo stack. Making, changing and filing answer the surface what the act answered or the domain's
    refusal, which the surface says beside its field; a delete and an ungroup are held nine seconds, and `restore` within
    the hold takes one back whole. `followRoadmaps` settles twins, the folders two devices made under one name, once the
    device has read the whole list and again as it changes: silently, one settle at a time, and none after one the store
    or the domain did not take.
  - *Gestures:* `dispatch(gesture)`, each one or more of the domain's acts. They are decided first over what
    the replica holds (`ReplicaSession.decide`, the kit runner's `decideAct` and gone check, each act on its own, before
    anything is written): a gesture the domain refuses is null, so the room shows that gesture's failure, and its refusal
    is said in the room's words where there are some. Then they are written as one
    composed act (`runner.runComposed`, domain-kit.md §9.7), each part reading what the parts before it plan; a part
    refused there writes nothing of the gesture. The receipt's `landed` answers the parts' results once the act was
    taken, and the room says a gesture's success (its toast, its `saved` event, its activity line) only then (`onceLanded` in
    `board/acts.js`). A paste's steps are pulsed and told under the ids the domain
    gave them, from the import's result. A new step is `CreateStep` under the id the room minted for it, so the room
    selects and reveals it; a change of its words, kind or web links `ChangeStep`, a reorder `MoveStep` below the sibling
    the drop names, a delete `DeleteStep`, links `ChangePrerequisites` on the step they lead to, a paste `ImportSteps`
    under the step it lands beneath and its new kinds `CreateKind` after; an edit of a step's words and prerequisites, a
    link moved to another step and a gesture on several steps are each act in turn, parts of the one act. The legend's kinds are
    `CreateKind`, `ChangeKind`, `RecolourKind` and `DeleteKind`; the tree a step opens `SetPointer` or `ClearPointer`,
    its picker listing the person's roadmaps as the replica keeps them and reading an address there too: one of theirs
    from the room's reading, and any other by a reading of its own (`ReplicaReading.readCard`), which subscribes the
    roadmap while it reads it, as a reader's room does;
    reads of one address while its reading is out share that reading (`heldTrees.read` in `room/useRoomLoad.js`).
    The copy names no author, so a roadmap the person can only read is said as readable, without whose.
  - *Undo:* a receipt, on the stack or kept out of it, holds a gesture's one act and that act's Undo handle, and its Undo
    (`revert`) is that act's Undo, every part of it; ⌘Z and ⇧⌘Z walk the session's stack of receipts over `runner.undo`
    and `runner.redo`, each by the Undo handle its receipt or its Redo carries, so every Undo is asked with the checks its
    act named (a kind brought back onto a hue another kind wears is refused), bumping `receiptVersion`. A step's held
    delete stays the room's own hold until it is released, and an act the engine still holds is cancelled in
    place. Each act leaves the engine's journal (`runner.release`) as its receipt leaves the stacks. A toast's Undo
    (`revert`) answers what it came to once the engine has settled it, and keeps the Undo's own act until then, since
    the engine forgets an Undo whose act it let go of. The signed-out browser's own copy sends nothing until a sign-in
    adds its work (the session's `settles`): there an Undo is told as the device draws it, which the engine has already
    held to the server's rule (engine §7.3 Reserve), though the server may still skip it then for a write another device
    made, and its act is kept until the room closes. What each Undo and Redo came to (`inverseOutcome`: `applied`,
    `skipped`, `unavailable`) is emitted as `roadmap_undo` once the engine knows: from the moment it is asked, the
    reading's every change asks the session to follow the ones the server still settles (`followInverses`).
  - *Refusals and failures:* a write the domain refuses is said in the room's words where there are some (a roadmap at
    its cap, a link that would close a loop) and emits `roadmap_write_refused`; a mark it refuses marks nothing. One the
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
    session takes the writes. `coach/README.md` says how a turn runs and what the page's Coach offers a screen, and
    [Roadmap Coach in the room](#roadmap-coach-in-the-room) how the room draws it.
  - The room draws no presence: the engine reconnects, and its lineage rule takes what the device holds at sign-in.
- **Export.** The head's Export writes the room's picture (below), here `ReplicaRoadmap.seed` and the owner's marks.
  Settings' export (`readReplicaRoadmaps` in `settings/exportArchive.js`) opens a reading of no roadmap, which subscribes and
  holds what it reads as any reading does and lets go when the export ends, and asks nothing of the server itself:
  `readEveryRoadmap` waits until the device has read the person's list and every roadmap in it, or, where the engine
  cannot reach the server, until the device's stored rows are loaded, while the server answers within `FIRST_COPY_MS` of
  its last answer. Each root of the list is
  then a file from `ReplicaRoadmap.seedOf` and `marksOf`, the reads the room opens a roadmap from; one the device has not
  read stays out, and a copy that does not open is the export's error. Steps stand in their authored order (`ord`, born,
  id), so siblings and a step's first prerequisite follow the roadmap's order; a step that followed a step deleted
  elsewhere follows what that step followed (D-5); and a step is done by the owner's mark alone, as the room shows it.

## A step that opens a tree

A step opens a tree two ways: it owns a subtree (below), or it points at another tree of its owner's. The pointer is the
node register `opens`; what either comes to is an `Opening` (`model/Opening.js`): the opened tree's title, whether it is
complete, done of total and whether it leads back, or that nothing of the owner's stands at the other end. A step that
owns a subtree opens it whatever its pointer holds (`Opening.owned`, `owned: true`). The reading stands each step's
`opening` from the account's `openingsOf` (Shapes, above), so each such step carries its `opening` through every tree
built from it. Only the owner's room stands pointers: a reader, a shared address and the demo see a step that points at a
tree as an ordinary one. A pointer at a tree the account's copy does not hold, someone else's or a removed one, is not
found.

The domain's `completedOf` (`domain/account.js`, which `model/domainReads.js` reads the room's tree through) is the one
rule: a step that opens a tree is complete exactly when that tree is, whatever its mark and its prerequisites, and one
whose pointer leads nowhere follows its mark. No hand marks a step that opens or owns a tree, its pointer leading
nowhere or its subtree gone or not, as the domain writes no mark on one (`takesMark`, `model/domainReads.js`, the domain's
`EffectsRead.marks`, over the room's records, which carry the subtree a step owns as `owns`): no door
offers Complete or Reset on it, `markDoneTargets` leaves it out, and `RoomProgress.mark` changes and sends nothing for
one. A mark that such a step already holds, made before the pointer arrived, stays in the person's overlay and counts
for nothing while the pointer leads to a standing roadmap; once the pointer goes, or leads nowhere, the step follows its
mark again. The return ledger and the milestones read
the same completed set. A roadmap with an `unread` opening does not know that set, so it recomputes nothing: it adds
the person's own marks to what the ledger holds, and a load in that state leaves the ledger as it was.

| Surface | What it shows of the tree |
|---|---|
| Up next card | A pill between the reason and the excerpt: done of total with a bar, *No steps*, *Loops back* or *Not found*, led by the tree's title where it differs from the step's. A press on it goes in. The kind's dot stands where the ring would, and on phones the swipe reveals Open in place of Complete. A Locked or Done row shows nothing of the tree |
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
holder (`useRoomHolder` in `room/useRoomAuthority.js`, the one answer to who holds the room, `{ place }`), which the
engine's binding answers (whether the active replica is bound): the owner's roadmap in the browser's anon replica is
whoever's at the device (`place: 'device'`) until a sign-in's lineage rule takes it to an account, and one in a replica
bound to the account is the account's (`place: 'account'`), with no connection and through a lapse too, as its copy is.
The way back shows where the device's copy holds the holder's roadmap it leads to, a top-level one or a subtree, under
its title there (`heldCard`, the reading's `card`), or as an untitled roadmap where it has none. Without a holder, anywhere a reader, there is no way back, no carried view or step,
no door into a tree by a pointer and no event; a subtree's are anyone's who reads it (A subtree, below). An arrival is settled as the room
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

A subtree is a tree one step of another tree owns. Where a tree sits is a `TreePlace`
(`model/Opening.js`), from where the account locates it (Shapes, above): its root, its parent and the step there that owns
it, the path of steps from its root down, each with its tree's name, and its depth. `useRoomLoad` hands it on as
`treePlace`.

The subtree a step owns stands on the step for every role, owner, reader and shared address alike: from the account's
copy for its owner, and for anyone else from what the owner's marks' read says each subtree has come to (Readers,
above); one that read says nothing of stands unread. Such a step completes with its subtree, takes
no hand mark and wears the tree's marks on every surface the pointer's opening does, with the subtree's own words where
the board draws them: Open subtree for Open tree, and on the step page how far it is in the meta line (*No steps yet*,
*1 of 1 done*) with Open subtree as its verb. A reader gets that verb too. Its ⋯ holds no tree verbs: its pointer takes
no write, so nothing is attached, changed or detached there.

The doors lead into a subtree for anyone who reads the roadmap, holder or not (`useTreeVisit` with `visitor`: a room that
reads a tree that is not its own, demo aside): on the app's address for the app's rooms, on the share's (`#/t/<id>`)
for a share's. The entries record that the step owns the tree gone into (`subtree`). The way back is the way the person
came, as the step gone through decides: a subtree its holder went into by a pointer or by the guide note's door goes back
through the history to the step or the tree gone in from, as any tree those doors open does, never up to its home.
Reached any other way, its way back is where
it sits: the chip names its parent (`TreePlace.up`), and its press goes back through the history where the person came
down that step, else up to the parent with that step open, arrived at as a return through it is. So a link to a
subtree leads up to its owning step. Going in by its owning step emits `roadmap_subtree_open` and coming back up
`roadmap_subtree_back`, each with `role`; a pointer's or the guide's way in and back are `roadmap_tree_open` and `roadmap_tree_back`.

Any number of the person's steps, in any of their roadmaps, may point at a subtree of theirs, as at any roadmap they
hold (Attaching, below); each is done exactly when the subtree is. Such a step names the subtree by its owning step's
label, and its page says where the subtree stands, in the meta line (*My year › Learn to sail · 3 of 8 done*,
`Opening.home`); its card's pill says so only where another of the person's roadmaps carries the same name (`namesake`,
*My year › Learn to sail · 3 of 8*), and else reads as any pointer's. Deleting the step that owns the subtree takes the
subtree, and the step page's question says so every time (*Removes this step and its subtree*); where steps elsewhere
open it (`openersOf` on the device's copy, read as the switcher's delete reads it), a neutral line says they will show
*Not found*, as they stay, opening a roadmap that no longer stands.

Inside a subtree the room offers no switcher, no roadmap sheet, no Share and no Fork, and a milestone offers no share:
a subtree is shared and forked as its root is. Its name is its owning step's label, which only the parent's room writes:
a rename in its own room writes that step's label (`ChangeStep`). The share dialog of a root whose steps own subtrees says in
each of its sentences that whoever reads the root reads them too.

### Attaching, changing and detaching

The person who holds the tree makes the pointer through the step page's ⋯: the same holder a tree visit
acts for, where the roadmap's session can take a write. The room hands the step `treeActs` (`{ view, trees, set }`)
for that person and null for anyone else, so a reader sees no control. `trees` reads the holder's trees on the device's
copy (`place`). With it ⋯ offers Attach a tree on a
step that opens no tree, and Change tree and Detach tree on one that does, `unread` included.

Attach a tree and Change tree open `TreePicker`: a 560px dialog over the step page from 744px, anchored at its top so an
opened tree grows it downward, and a full-screen page over the Shell
on phones, with the field and the commit in the reach band. `TreeChoices` is its model, over what the account reads that
a step of the roadmap may open (`RoadmapAccount.openable`, the room's `heldTrees.openable`): each of the person's
top-level roadmaps in the switcher's order, the subtrees under it depth first. A row's name chooses and a separate
leading chevron opens it one level (→ and ← from the keyboard); a subtree carries the tree mark and indents a level. A
roadmap a pointer from here would close a loop with stands dimmed with how, *This tree*, *Holds this tree* (one this
roadmap stands under) or *Opens this tree*, takes focus and no choice, and keeps its chevron. One choice, the tree the
step opens arriving chosen with the trees above it open and the rest closed; the context line counts the top-level
trees. Find a tree matches titles at every depth and shows each match under the trees above it, open; on the browser's
anon replica each row is tagged *on this device* as the switcher tags them, and with nobody signed in the closing line says what signing in adds where the fork
line stands. Attach acts only on a chosen row
on screen. Only this app's address (`pastedTreeId`: `<origin>/t/<id>` or `<origin>/#/app/<id>`, the scheme and a step
optional) or a bare tree id (`t_` and sixteen lowercase hex characters, the id the server mints) names a roadmap; any
other text only filters and sends nothing. One of theirs selects its row, as a press on it would: one that would close a
loop selects nothing, and its dimmed row, under the trees above it, open, takes focus with its reason. Any other is read once it was pasted or the
field has been still for 300 ms, and once per id, from the copy (Reading the device's copy): a read that answered stands
for its id, and an id asked again before its read answers shares that one reading. A roadmap they can only read is the one blocked row
and Fork tree is the only commit, and one they cannot read says so. Fork runs `ForkDoor`, which hands the copy back
instead of opening it; the list is read again and the copy is a row to choose, so attaching stays its own act. A list
that cannot be read says *Couldn’t load your trees* with Try again; an address whose read failed says *Couldn’t load
this roadmap* with Try again in its place, the rest of the picker standing. Each reports `roadmap-tree-picker-load`
with its read and `reason: network`.

One line under the rows says what happens to a hand's mark. The domain's `EffectsRead.attachRelocks` answers it
(`readEffects` with the attach), over the tree and the marks the Board reads: null where the step holds no mark, else
the steps up next that lock again once the step is done no longer, none where the tree chosen is complete or the step
stands done no longer already.

Attach and Detach act at once. `BoardActs.setTree` dispatches `SetNodeTree` over either view and raises one toast in
the room's seat (*Tree attached*, *Tree detached · your mark is back*, or *Tree detached* where the step held no
mark) whose Undo reverts the gesture's receipt; the status row adds nothing. A step that already opens the tree chosen,
as when a peer set it while the picker stood open, closes the picker with nothing written or said; a write the session
refuses keeps the picker and says *Couldn’t change the tree. Try again.* The mark is not written: it stays in the
person's overlay, counting for nothing while the pointer stands. The second press of a double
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
A non-empty Graph search hands off to the Board with its query and field focus kept. ⌘K opens Coach in every room
but the demo's, where it does nothing. A opens
Activity from 744px when its destination is available; on phones it does nothing. `boardKey` in `shortcuts/shortcutMap.js` owns the
Board's keys and their shared typing and covered-layer refusal: a step open over either view, a dialog or the
composer prevents them acting. C completes a focused Up next card, or says what completes one that opens a tree; Backspace and Delete start a nine-second
held delete on a deletable owner card, with no confirm. Graph selection shortcuts do not act on the Board. The
host (`useRoadmapKeys`) lets no key reach the room while a layer covers it, the composer's picker and the guide's
note being written included: paste, Undo and Redo, shortcut help, and the Graph's select all, delete, camera and overlay
keys wait wherever focus stands in the cover, and ⌘K with them. In a text field ⌘Z and
⇧⌘Z belong to the field.

**Focus.** Each surface restores its own opener: Dialog and the Fork sheet share `useDialogFocus`;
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
the server's admission, guards the session's door. `useRoomGuide` decides who sees it (the owner always, a reader on
the app route when it holds words, nobody in the shared-reader mode or the demo), holds whether its note stands open and routes a
save through the room's session (`setGuide`). A save answers null once the session took the guide and otherwise why it
did not: `refused` for text the guide does not admit (`InadmissibleGuide`), or `device` for a
session that could not take it.

Guides add downward: an agent working a tree is given the guide of the folder its root is filed in, then those of its
owner's trees above it, farthest first, and then the tree's own, and the note shows its holder the same stack. They come with the roadmap from the device's copy
(`RoadmapAccount.guides`), and `useRoomGuide` hands them on as `above`, each `{ treeId, title, text }`, a folder's naming
its `folder` in the tree's place (`guidesAbove` in `guide/GuidesAbove.js`): the stack without the tree's own entry, since the room holds that guide and a save shows at once.
Anyone but the holder is shown nothing from above. A tree answered twice stands once, where it stood farthest, a guide a fork brought with it stands
among the others, and a tree with no title takes *Untitled roadmap*. The open event says what the entry knew at the
press: `none` or `some`, and whether a folder's guide was among them. A folder's block wears the folder glyph and *Windmill ·
folder*, counts in *+N above*, and its name leads to the folder on the page of roadmaps, where its ⋯ edits it: one note,
`GuideNote`, writes a tree's guide and a folder's (`FolderGuide`).

The guide is a note on the tree, and `GuideEntry` is its door, which `door` names, on Board and Graph alike. From 744px
an owner's is `menu`: the last row of the title menu, after a hairline (`TreeSwitcher`'s `guide`), a 16px book beside
Guide, or Add guide when the guide is confirmed empty, over a detail line: the first nonblank line, “2 guides from
above” for inherited-only guides, or “+2 above ·” before its own first line. Its accessible name keeps the own excerpt
and the parent count. Choosing it closes the menu; Add guide opens writing directly and the rest open reading. A
visitor's is `icon`: from 744px a 32px book icon whose name and tooltip are Guide, standing only once the author wrote
one, so a reader never gets Add. Inside a sub-roadmap, which has no title menu, an owner's is `icon` too, and stands
always: a plus named Add guide while the guide is confirmed empty, which opens writing directly, else the book. On phones an owner opens Guide from the Roadmap sheet (`sheet`): a single 48px row
says Add guide when confirmed empty, Guide for own text, or Guide · +N from above for inherited guides. A reader's `icon` on a phone is the Author’s note row below the head, and the note a
read-only bottom sheet.
`GuideNote` opens a modal window 24px inside the viewport from 744px. The owner phone page fills the screen below
the 52px Shell, with a 72px heading, flexible body and keyboard-aware actions. Its Roadmap sheet stays mounted,
hidden and inert beneath it. Close returns focus to that sheet’s Guide row. If a band, view or role change removes
the sheet, the connected door, the roadmap title or the title menu's trigger takes focus instead. A reader cannot add
or edit.
Both reading and writing hold the window and make the room beneath inert. The guides from above stand first in it,
farthest first, each under its tree's name and in the
secondary ink, then this tree's own under its name, and the whole stack scrolls inside the note. They are plain text
with no caret and no tint; a tree with no guide of its own has Add guide as its block. On an owner phone with confirmed inherited guides,
the header pencil also opens the current tree’s blank editor. This tree's text
is one mounted element with or without guides above it, so guides that arrive while it is read move nothing: the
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
the guide, which closes the note unless guides from above remain to read. While a save is in flight the frame holds:
the field is read-only and nothing leaves until it settles. A save by someone who is no longer the owner writes through
no door and answers `not-owner`. While the note holds
the window, Escape, ⌘↩ and Tab work wherever focus stands; ⌘↩ presses Save or Try again and no other act, and a held
key is one press. The note keeps its draft, and the focus a stop held, across a change of band, and closes
when the tree changes or the route excludes Guide. A role change retains the active draft and its recovery state;
a save after ownership is lost is refused. Leaving a draft returns to where writing began (the note read, or the
entry for a guide begun from confirmed-empty Add guide), at once when nothing changed and through Discard draft?
when something did. A first Save from direct Add returns to the entry too. Closing hands focus back to the entry, or,
for the title menu's row, which closed with its menu, to the menu's trigger.
Escape dismisses a shown entry tooltip before the room handles another Escape. The
status line above the field on desktop and in the footer on phones: a guide changed elsewhere mid-edit says so and
offers Load latest, which replaces the draft, so Cancel then leaves at once; on phones the line also says what Save
replaces, and it waits while a save is in flight. A save the session did not take keeps the draft and leaves one line
(`role="alert"`) where the footer says who reads the guide, and its act takes Save's place: Try again for `device`,
which runs the same save, and Copy draft for `refused` or `not-owner`. The local owner guard says
“You can’t save this guide.” on a neutral surface. Copy draft copies the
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
reduced motion. The note dissolves in and out over 160ms. `useGraphGeometry` clears the measured identity row, dock,
legend and camera controls; the Guide adds no canvas reservation. Opening its modal leaves
that framing unchanged.

**The roadmap sheet.** `RoadmapSheet` holds the roadmap's name and progress, its guide, Your roadmaps, New roadmap and
Planted in public; the room's verbs are the head's ⋯. It owns title search above eight roadmaps and the keyboard-aware
search and New roadmap footer; `roadmapSearch.js` owns the threshold, trimmed title match and highlight offsets in the
original text after Unicode lowercasing. Its current row comes from the host projection, with up next and
locked counts from the same unfiltered Board model as Focus ⌄'s up-next steps. At 1,000 or more total steps it uses
`exactProgress` when both state counts are supplied, otherwise the truthful done/total `progressLabel`. Other
roadmaps come from the device's copy's list. Readers never receive the owner sheet. `TreeSwitcher` is the row's
equivalent from 744px and owns rename and delete: the title menu I.12 draws, named Roadmaps, a 320px surface whose heading
stands above the roadmap rows, the open roadmap's first, and whose New roadmap, Planted in public and, after a hairline,
the guide's row stand below them. At eight roadmaps or fewer the heading is Yours. Above `SEARCH_THRESHOLD` a Find a
roadmap field, the Board's Find a step pill at the menu's width, stands over a heading that counts them (*Your roadmaps ·
74*), empty at every opening; once shown it stands for the rest of that opening, though a delete or the list's late
answer leaves eight or fewer. It takes focus as it shows unless the person has already moved focus into the menu. While
something is typed the heading reads *4 of 74 roadmaps* and the menu lists the rows `roadmapSearch.js` matches, their
matched letters a `<mark>` in brand ink and each such row named by its plain title; the first row that matches wears the
row tint and a ↵ that the row's actions take the place of on hover or focus. Typing puts away a delete's question and a
row's hover. With no match a line names the query (*No roadmaps match “kayak”*), wrapping inside the menu, above a Clear
search row that empties the field and returns focus to it. The menu ends 16px above the window's bottom edge, measured as
it opens and on resize; the field, heading and foot stand while only the rows scroll, never shorter than one row, and the
menu shrinks to what a search lists. Enter in the field opens the highlighted row: the first match, or with nothing typed
the open roadmap, which closes the menu onto its trigger; an Enter or Escape an input method composes with stays its own.
↓ from the field reaches the rows, ↑ and ↓ walk them, ↑ on the first returns to the field, and a character typed on a row
goes to the field. Its row actions appear on hover or while the row contains keyboard focus, and stay visible on
coarse-pointer tablets at 744–1023px, with 44px targets. Rename commits on Enter or blur; Escape cancels and returns focus
to Rename; a renamed row stays listed and counted until the query changes, though it no longer matches. Keep or Escape in
a delete confirmation returns focus to Delete; the next Escape clears what is typed and returns focus to the field, and
the one after closes the menu and returns focus to its trigger. Removing another tree moves focus, if it is still in the
removed row, to the next row the menu lists (the one before, after the last), or to the field when it lists none.
Removing the current tree closes the same menu and follows the existing route resolver only while the person has stayed
in that menu and route. Delete completions remove from the current list, preserving later titles and deletions. Each tree
permits one pending delete; a held Enter cannot confirm or repeat it, and a fresh activation can retry a failed request.

**The switcher's delete.** A row's trash turns the row into its confirmation: the question (*Delete Learn to sail?
This can’t be undone*), then Delete and Keep. What goes with the tree is read from the device's copy as the row asks
(`openersOf`, the account's `openersOf`): one `{ treeId, title, steps, subtrees }` per roadmap of the person's whose
steps open the tree or a subtree under it, a hidden one with no title. Where it holds an entry, one line stands between
the question and the buttons and says what goes with the tree (`deleteCost` in `model/deleteCost.js`): the steps summed,
the first two of those trees by title in the menu's own order and how many more, a hidden tree counted among the trees
and never named, and where a counted step opens a subtree, that the steps open it or its subtrees. The row then aligns
to its top, the ring on the question's first line, and Delete is described by the line. A tree nothing opens, or one the
copy cannot say of yet, asks the question alone, centred: the copy says what goes only once it has read the person's list
and every roadmap of theirs that is alive, as a step that opens the tree may stand in any of them. Nothing in the row is cut: the question and the line wrap.

**A held deletion on the device's copy.** The confirmed delete is the domain's
`DeleteRoadmap` (`ReplicaSession.deleteRoadmap`), held nine seconds and permanent once the hold ends (R-7): the roadmap
and its branch leave every list at once, and no request is made. The deletion answers itself as a `HeldDeletion`
(`identity/heldActs.js`). A row that is not the open roadmap leaves the menu. The open roadmap's lands the person on
their roadmaps (`#/app/roadmaps`, `identity/YourRoadmaps.jsx`, flow 51), the deletion kept in `heldActs`: the page
lists the person's roots as the replica keeps them (`ReplicaReading.followRoadmaps`, once the device can say what each
is, however late its copy opens; the title alone until then), one row each leading into it (a chevron from 744px), and while the
hold stands says *Roadmap deleted* with Undo in the room's toast, with no countdown, its 280 ms fade and a polite word
that moves no focus. Undo is the engine's `cancelHeld` (`undeleteRoadmap`), true only
while every entry of the deletion is still held; it returns the person to the roadmap, whose room says *Deletion undone*
once its view stands.

**The Undo of a held act.** A roadmap's deletion and a folder's Delete and Ungroup are offered one way (`useHeldUndo`). The
engine alone says which stand: `ReplicaReading.undoOffers` reads the act ids its observation of the person's list still
holds, and the toast stands exactly while its act is among them, on no timer of its own. The engine ends a hold after nine
seconds, and sooner as the last tab goes out of sight or the first one starts, so a page hidden or loaded again offers
nothing it could not take back. Of several held at once the newest shows, and the one before it once that one is undone or
permanent; every other toast of the page waits (`waits`) until none is held. An Undo that comes too late says the act is
permanent. `heldActs` keeps them for this document alone, across the rooms it opens and never in the history, so no
folder's name stays there, and a sign-out forgets them.

**Folders.** Your roadmaps groups the person's roots by folder (Figma F.01–F.07): folders by name, roadmaps in each in the
list's order, then those in none under *No folder*, a label that stands only beside a folder. `RoadmapFolders` draws
`ReplicaReading.groupedList`; a head folds its rows, which this browser keeps (`FoldedFolders`, forgotten with the room's
copy). A folder has a name and a guide: New folder asks the name alone, a name another folder holds is refused as it is typed
(`Folders.takenBy`), Rename stands in the head's place from 744px and in a sheet on a phone, and the guide is reached from the ⋯.
Ungroup and Delete are held nine seconds by the domain, and their Undo outlives leaving the page and coming back within the
hold; an empty folder goes with no question, and a full one's question names its roadmaps and the steps elsewhere that go
with them. The question is one value (`FolderActs.question`), so its Delete takes the roadmaps it names and no other: one that
another device moves in meanwhile stays, in no folder, and an empty folder takes none. What stands open for a folder follows it (`useOpenedFolder`): to the folder a twin is read as; a guide whose
folder goes keeps its draft to copy; the question is asked again where the folder holds other roadmaps now, and closes where
it is gone or empty. `AdaptiveDialog` draws the question and the name form, a dialog from 744px and a sheet on a phone, and
owns their focus. `useLanding` brings what an act changed into view, marks it and rests the
focus on it.

A roadmap moves by one picker, `moveSections`: a row's Move to folder, a page of the head's ⋯ from 744px and a phone's
Folder row in the Roadmap sheet, which closes for it. The picker's New folder makes the folder and files the roadmap in one
save. Only an open root of the person's has it (`RoomFolders.jsx`). `FolderActs` is where every surface's act is written, told
as `roadmap_folder` and said in the toast, with the Undo a move, an ungroup and a delete have; the Undo of a roadmap filed in a new folder
moves it back and keeps the folder. The title menu and the Roadmap sheet list the same groups, the open roadmap's first
(`roadmapGroups`), and a search lists them flat in the list's own order, each row saying its folder.

From 744px a row is also carried to a folder by the pointer, on the page and in the title menu (`useFolderDrag`, the browser's
own drag): a list names each folder's group `data-folder`, the one under the pointer is washed and takes the drop, a folded
one too, and *No folder* stands for as long as a filed roadmap is carried where the list had none. A phone keeps the picker,
which is also the way with a keyboard. The title menu's New folder becomes the name's field where it stands
(`FolderNameField`), and the menu lists the folders with no roadmap in them; what it reads and does is the room's `shelf`
(`useRoomFolders`).

**Export** builds one Markdown file through `buildRoadmapExport` in `exportArchive.js`, in the plan grammar's second
edition (`<!-- windmill:roadmap 2 -->`, `packages/api-contract/roadmap/plan/README.md`): its title is metadata, its guide a
quote between `<!-- windmill:guide -->` lines that a replant reads past, and every step, including each root, is a list
item with its own completion mark, its description a quote and its links' addresses in angle brackets, so the file reads
back to the same steps. Kind changes are inline comments, keeping the nested list uninterrupted in Markdown viewers.
Indentation preserves primary prerequisites; additional prerequisites become a `needs also` line of the description, and
a step no first step reaches, as on a loop, is written after the rest. Kind descriptions, link labels and the workspace
are outside the paste format. The head's Export writes the room's
picture of the open roadmap, a subtree included, with a step whose delete is held left out. Settings exports every roadmap
of the person's list as a zip (`buildExportArchive`), a subtree being no row of it, from the device's copy
(`readReplicaRoadmaps`, Reading the device's copy, above). A roadmap it can't read stays out, marks included, and the line says *Exported 1 of 2 roadmaps.*; with none
read nothing downloads and the line is the export's error.

**The device line.** The host derives an anonymous or lapsed line: the Shell carries it from 744px, and both
phone views receive the tappable `DeviceLine`. A restored paused account keeps `lapsed` true after reload;
the line reads `LAPSED_SESSION` and `roadmap_device_line` reports `line: 'lapsed'`.

**Activity.** Owners open it from the head's ⋯, and from 744px by A, on either view. The feed never opens
itself and carries no unread signal. On desktop, opening it from the Board switches to the Graph dock, so
without WebGL2 neither the head nor A offers it. The tablet panel and the phone's sheet remain available. At
744–1023px a separate panel keeps the current view usable; its rows open step details, and X, Escape or the
callback closes it and returns focus to the head's ⋯. It stands at 172px
from the page top, or 12px below the measured row or the Board's branch strip when those reach lower. The room mounts it in whichever layer the view shows, so it paints beneath the row's Display ⌄. A phone owner's Activity is a sheet of its own (`ActivitySheet`), 611px tall and capped by the viewport,
opened from the head's ⋯; Escape, the scrim and Close return focus to that ⋯, and a row closes the sheet before
opening its step. `activity/ActivityRows.jsx` owns the shared rows, the tablet panel, the phone's sheet, the
removed-step treatment and the empty state.

An `ActivityEvent` is what one act did: its `changes`, one for each verb, each with how many steps, links or kinds and
the first of them by name. The room's own events do one thing to one step. `EventSentence` in `activity/grammar.jsx` words
an act in the reader's language: one change is a sentence with its actor; several stand one after another behind the
actor's name, each by its thing or its number, and a step changed in several ways is said once with what changed. What an
edit made in an app can say has a plain form too, with no actor. A row takes the lines it needs. Only the dock's History
keeps one change to one line, since nothing there may move as a name is saved, and shortens the names instead. A step's
History holds every act that names the step, told of that step alone (`aboutStep`); the service names at most 50 of one
kind of change, and the History of a step past them misses it. `test/products/roadmap/activity/sentences/` holds every
sentence in each language as read and accepted; `sentences.mjs` writes one of them.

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

Up next is the wider column where all three stand and the only one of cards; Locked and Done are lists of rows
(`StepCard.jsx` draws both). A step is one `<li>` holding its own button and, on an Up next card, the ring beside it that
completes the step (`BoardActs.complete`, door `ring`): the same act, regroup and toast as C and the swipe. The ring
stands only where a press on it completes; for a reader, a step that opens a tree, a selection and a Preview the kind's
dot takes its place. A row's state and what it needs are in its button's name, unseen.

The step a pointer or the keyboard stands on lights the steps around it from 744px (`lighting.js`): `Board.around` names
its unfinished prerequisites and its direct dependents, and `Lighting` holds the lights outside React's tree, so each card
reads only its own and a move from step to step draws again only the cards whose light changed. The words stand over the
row out of the flow, so nothing moves. The latest of pointer and keyboard wins; a touch lights nothing, nor does a card
a scroll brings under a still pointer, and a step that leaves its column goes dark.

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

The columns are entered at one stop with roving focus (`traversal.js`). A stop is a step, Show all or a
rail's Show; an Up next step's stop is its card and then its ring, where every key acts as it does on the card. Tab enters on the stop last focused while it still stands, else the stop a column last held (Up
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
and leaves focus in Up next on the card that takes its place; a refused action moves no focus. A card completed by its
ring or its swipe hands focus the same way once it reaches Done. After Try again focus rests on the skeleton until the roadmap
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
96px and resists beyond it. Release settles open or closed and never completes. The ring moves with its card. Complete
repeats the ring, so while the swipe is closed it is out of the tab order and unheard; Open, which nothing repeats, is
revealed by Tab. Escape or leaving focus closes the swipe. Crossing the threshold offers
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
pinned in a reach band at the bottom (with Coach's ✦ beside it where the room has Coach), which a locked step and a reader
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
Coach ends the line where the room has Coach, and Coach docks beside the room only while open; the page draws no Coach slot of
its own.

`StepFacts` derives status, relationships, the branch and completion outcomes from the whole tree. Complete and Reset
change the step in place, keep focus on its state, and say what moved in the room's toast with a six-second Undo. What
the page scrolls into view stays clear of a standing toast. Undo restores the mark without ceremony or activity, dated as
it is made. Subtasks never complete a step: with all of them checked, the meta line says so and Complete is the one they
offer. Retained progress callbacks check current authority before writing or emitting an Undo event. ⋯ holds, by role and width, Add step and Connect (744–1023px), Copy link, Select (a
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
only when it changed from what it was as it opened. The save names that opening note as its base, here and in the Graph's
dock alike (`step/useNoteField.js`), so words another device wrote meanwhile are merged in and never read as deleted. A written note still open is held with the draft provider
(`holdDraft`): as the app navigates away it is asked about as a shared field's draft is, Keep editing returning to it and
Discard dropping it, and as the document leaves the browser asks its own question. It syncs across the owner's devices as private records; authorized readers receive shared text, relationships and
history. Completion snapshots name no actor; locally authored and server-authored events retain their known
attribution. A phone's check of a subtask is said in the room's toast with a six-second Undo.

### Held delete

Delete first confirms in an anchored desktop popover or a phone sheet, with a cost line counting the steps that follow
it, the domain's `EffectsRead.follow` (`readEffects`, `model/domainReads.js`). Confirm closes the detail and creates a
`HeldDelete`, with no structural write yet. For its nine-second Undo window every Board surface reads the held
projection: cards, counts, identity, topbar, detail and composer. A delete from the Graph's step page uses the same hold
and projects it into the Graph. The projection is the domain's reading of the delete (`standingWithout`): the held
steps are absent, so a step that followed one follows what it followed (D-5), as the delete reads once it is written.

`useBoardActs` injects session, progress, query, clock, toast and boundary collaborators. It owns one held
delete, which releases once on toast expiry or replacement, view exit, roadmap change, owner loss, unmount or
pagehide. The toast's Undo and ⌘Z cancel it without sending.

A release writes the delete on the device's copy, which the engine keeps in the device's store; nothing waits on the
page to flush (`leavePage` does nothing).

An already-absent step is a quiet no-op. A session not ready at the start says *Couldn't delete Rig the boat* with Retry
at once and holds nothing, which logs a line and files no Issue. A release that fails on its timer brings the step back and
says the same; an unexpected error also reports `roadmap-board-delete`. Retry runs the delete again, hold included. A
release that fails as its toast is replaced or left emits the event and says nothing over what took its place.

### States

`BoardStates.jsx` draws them. While the roadmap loads, still skeletons, cards in Up next and rows beside it, hold the columns under the identity row
and band, with no counts, no spinner and no motion. A failed load says *Couldn't load this roadmap* with Try again, which
reruns the load. An owner's empty roadmap shows *Your first step* and New step on every band. An empty reader
roadmap without WebGL2 keeps its identity and zero-step count without the owner title, body or New step offer.
Once every step
is done, Up next rests on Roadmap complete: the owner gets its body line, Share it and New step; a reader gets
the title alone.

## Creating and editing steps

New step in the head, on the phone band, in the empty state or in the complete state opens the creation-only `StepComposer`.
It shows the name, the description and the line that says where the step lands; the kind and the prerequisites open behind that line, whose
glyph and words read them back closed. `StepDraft` owns its validation, dirty comparison and stable identity; where it lands is the domain's (`EffectsRead.lands`, read by `StepDraft.placement`, which counts the steps to go as a Locked step does). The picker changes draft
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
`StepComposer` owns picker selection and query, so resizing keeps them. With zero candidates Add
stays focusable but cannot open the picker. The draft starts in Sky; Graph roots start in the first legend
kind. `composerFocus.js` owns shared layer focus, viewport hooks and `coverBeneath`. The shared `KindChoice`
lives in `BoardControls.jsx`, and every surface fills it from `kindChoices` in `model/Legend.js` (the domain's `LegendRead.choices`), as New step fills its list, so the composer, the
bulk bars, the Graph's dock and its tablet panel show one order and a choice never reorders the row. The dock and the
tablet panel use it with `follow={false}`: arrow keys only move focus, a press saves at once and the kind in force writes
nothing. The dock previews a hovered kind on the node and adds Manage kinds beside the heading, which turns the legend on.

## The Graph

From 744px the camera is I.08's bottom-right pill, zoom out and in, Focus ⌄ and All steps, whose viewport block clears the
dock or tablet panel; on a phone it is I.10's pill of Focus ⌄ and All steps at the right thumb, above a reader's Fork pill,
and what the phone's Graph holds at its foot (`phoneChromeHeight` in `GraphChrome.jsx`) is the camera's bottom inset and
what its toasts clear. The blank-step naming dock and tablet tools sit beneath the measured identity. Ordinary node activation opens the step page. The tablet Graph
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
Room toasts remain outside the hidden product canvas so the step page's outcomes,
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
showing. `BoardToast` renders them all. A plan pasted with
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
`ReplicaSession.dispatch(gesture)` returns an opaque receipt or null when nothing applies, and `receiptUndo` calls
`revert(receipt)`, the act's Undo, which leaves alone any field written since the receipt by this person or a peer, and
removes it from the stack (Reading the device's copy, above). A write the session refused says nothing happened.

⌘Z and ⇧⌘Z walk the session's global structural stack across both views, refused under a covering layer and in a text
field. A held delete is the last act though it is not on the stack: ⌘Z during a hold cancels it as the toast's Undo does,
and touches nothing on the stack (`ReplicaSession.holdAct`). ⌘Z and ⇧⌘Z bump the session's `receiptVersion`, so a toast
backed by a receipt leaves: no Undo offer stands once there may be nothing to undo. A later write with no toast of its own
takes an earlier receipt's toast with it when ⌘Z undoes that write.

## Roadmap Coach in the room

`SkillTreeView` gives every room a Coach through one hook and one mount, signed in and signed out, but the demo, which
has none. `coach/useRoomCoach.js` hands the room to the page's Coach while it
stands on a roadmap it has read (`enterRoom`, the Board's held delete and a reader's marks read as a turn needs them),
holds which conversation shows, keeps the frame and the address in step, and offers a turn's direct writes their Undo in
the room's band. `coach/RoomCoach.jsx` draws it.
`coach/README.md` says what the page's Coach offers a screen.

| Window | Frame |
|---|---|
| 1160px and up (`DOCKS_FROM`) | The 416px panel, docked in the room's Shell beside its head and the room, which lay out in the width left; it closes with panel-right-close (*Close Coach*), so the window keeps one ×, a step page's. The room keeps 744px or more and wears the band of that width: its tablet layout in a window under 1440px, its folded desktop from there to 1695px, its full desktop from 1696px |
| 744–1159px | A bottom sheet inside the room, over a scrim |
| below 744px | A page inside the room at `#/app/<treeId>/coach` (`coach/coachAddress.js`), `?step=<id>` on it naming the step the conversation is about |

**Doors.** An owner's ✦ in the Shell's head stands after Share, and a reader's before Share and Fork,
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
(`roomHashOf`), so the room stays mounted under the page and reads no step from the page's address; in the demo, which
has no Coach, the address opens the room. The page is pushed with `roadmapCoach: { pushed: true }` in its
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
(`snapshot.calling`) in fixed words, *Coach is thinking…* before its first call, a reader's naming *this roadmap*,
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
adds is a dashed ghost in its column, last in it; one it removes is struck where it stood; one it changes, or whose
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
node's state. Legend order is each kind's `ord` (`domain/kinds.js`), which the room never reorders; `model/Legend.js`'s array operations serve the room's legend and import drafts. `model/Legend.js` takes the genesis
kinds and stamp from `packages/api-contract/genesis.js`; the domain's `GENESIS_KINDS` (`domain/roadmapRules.js`) is a
copy that `rules.test.js` pins to it.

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

The room reads and writes the device's copy through the sync engine (Reading the device's copy, above); the engine owns
the wire, its durability and its refusals ([engine](../../../../docs/foundation/engine.md)).

**Device storage.** The stores in `persistence/` keep what never syncs: the last place, the view and the Graph's overlays,
the legend and the ledgers. Each reaches the browser's storage through `browserStorage.js`, so a browser that refuses storage leaves a room
that opens and remembers nothing, with nothing reported.

**Status.** The reading's `subscribeStatus` delivers snapshots of the roadmap's unsent writes, waiting or on their way, in
its tree scope and the person's overlay, the engine's connection and the browser's connectivity.
`room/useRoomSaving.js` derives Offline after a three-second grace (immediately when the browser is offline), Saving after
300ms pending, and Saved for two seconds after a live drain. The host supplies the clock and publishes through the
product-neutral `shell/roomStatus.js`. Sync status belongs to signed-in owners; readers and the demo publish none, and a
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

**Created time.** Each step carries `createdMs`, the wall time it joined this tree (`ReplicaRoadmap`, from the step's
`born`). A genesis seed reads `null`, unknown.

**The owner's marks over HTTP.** A reader's room reads the owner's marks from `GET /v1/trees/{id}/progress`
(`persistence/HttpTreeRepository.js`), which answers them as stamped registers (a mark it derives, on a step opening a
completed roadmap, at the unset stamp `0:0:`); `model/ProgressMarks.js` joins them by the shared stamp rule, and a row
that does not read is skipped and reports `roadmap-sync-progress-mark`, the valid ones standing.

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
