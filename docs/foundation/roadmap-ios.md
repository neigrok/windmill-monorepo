# Roadmap on iOS

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite
them.

## §0 Status and scope

**Status:** Specified and in build; §13 lists what is not built yet, and the Roadmap on iOS
roadmap tree records each landing. The owner approved it on 2026-11-17; what it says of
plans, Export, Share and Activity follows the boards and has not been before
the owner. The iPhone app carries roadmap, journal and gym. Roadmap's design for it is
[Roadmap · iOS](../design/ios/roadmap.md), with its boards in the Roadmap Figma file, every one
approved by the owner on 2026-11-21 and 2026-11-23, but 01.7, set aside (R-13), and the lighter room's on 2026-12-22,
which are 🔨 In dev. The build order lives in the Roadmap on
iOS roadmap tree, which the dogfood tree (`t_9362d9bc883e0a1e`) opens from the node `roadmap-ios`.

**Scope:** How the Roadmap room is built in the iPhone app: where its code lives, what it reads and
writes, links that open it, the Graph, nested roadmaps and guides, starting a roadmap from a
plan, pasted steps, Export and Share, Activity, Coach in the room, and how it is tested.

**Out of scope:** What a person sees, which the design holds. Roadmap's records and rules, which
[Roadmap on the sync engine](roadmap-on-the-engine.md) holds. Coach's abilities, records and turn,
which [Roadmap Coach](roadmap-coach.md) holds. What the design leaves out, which its section 13
lists: ceremonies, presence, editing on the canvas, keyboard shortcuts and iPad, widgets and App
Intents, the reminder switch, the all-roadmaps export, a reader's
Activity and the web demo. The public gallery of other people's roadmaps, which stays on the web (R-16).

**Depends on:**

- [Roadmap on the sync engine](roadmap-on-the-engine.md): its registry and shared domain, and the
  server serving roadmap through the engine, as production's does;
- for Coach, the [Coach engine](coach-engine.md)'s Swift libraries, and gym's server Coach closed
  (Roadmap Coach R-11).

## §1 Principles

- **P-1 The room is a client of the sync engine and the roadmap domain.** It has no sync of its
  own and holds no rule of its own. (R-1)
- **P-2 The phone's copy is the roadmap.** Every read and every change of a person's own roadmap is
  local; the network never fails a save, and the room works with no connection. The server is
  for synchronization and for sharing: a public link, a shared roadmap's cover and Fork, whether a
  person shares or Coach does it for them (R-10).
- **P-3 One domain, held by vectors.** `RoadmapDomain` reproduces every shared vector the web's
  domain does. A rule changes as a vector first.
- **P-4 The Graph draws the web's picture.** The seats, the captions, the curves and the framing
  are the web's, ported and held to the web's own output, number for number.
- **P-5 Screens come from approved boards.** A board marked a proposal is not built.

## §2 Where things live

| Part | Where | May import |
|---|---|---|
| Entities, actions and reads; the plan grammar (§7.1) | `apps/ios/Domain/Sources/RoadmapDomain` | the domain kit and the sync engine's API, as gym's and journal's domains |
| The picture: layout, caption placement, edge curves, framing | `apps/ios/Domain/Sources/RoadmapLayout` | nothing |
| The schema | generated into `apps/ios/Sync/Sources/SyncSchema` from roadmap's registry | |
| The model server's roadmap rules | `apps/ios/Sync/Sources/SyncModelServer` | |
| The room, its screens, the Graph's canvas and the requests of INV-1 | `apps/ios/App/Sources/Roadmap/` | |
| Coach's executor on the phone's copy | `RoadmapDomain` | |

- `RoadmapDomain` is built on the kit's changes [Roadmap on the sync engine](roadmap-on-the-engine.md)
  §3 names: entities in a tree or an overlay scope, a gesture over several scopes, and Undo of an
  act.
- The ability and catalog types Coach's executor needs live in `DomainKit`, since one product's domain
  may not import another's.
- `RoadmapDomain` and `RoadmapLayout` join the layering tests' world and the domain kit's table of
  layers, and neither imports the app.
- The room joins the shell as its third room. The shell's sign-in and sign-out questions count
  roadmap's unsent work, and Coach's conversations with it, as they count gym's and journal's.
- Both of the app's entitlement files gain the associated domain (§4).
- The app's Info.plist gains the Markdown type (§7.3).

## §3 Reading and writing

- **A person's own roadmaps.** A signed-in phone holds every roadmap the person owns, with their
  marks and workspace. The room observes the engine's views of roadmap's types, and one read of the
  domain composes a roadmap from them. The list is the roots that stand; a subtree is reached
  through its step.
- **Someone else's roadmap** is subscribed when its link is opened, signed in or not, shown in a
  cover of its own, and dropped when the cover closes. It never enters the room's list and does not
  reopen with no connection. The cover shows the owner's progress, read from the backend, and
  offers no Complete, no workspace and no Coach (Roadmap Coach R-15). A reader who wants a roadmap of their own forks it.
- **Fork** is the server's, so it needs a connection and an account, and the copy arrives by sync.
- **The public gallery is the web's alone** (R-16). The iPhone shows a person's own roadmaps and
  the roadmaps whose links are shared with them, and no list of other people's public roadmaps; a
  gallery address opens in the browser (§4). A roadmap the person makes public in Share (§7.4) can appear
  in the web's gallery.
- **Writing.** Every gesture is an action of `RoadmapDomain`, run through the kit's runner into the
  engine. The room writes no record another way.
- **A delete is final** (R-17). The room asks once, naming what goes, then writes the delete and lets the engine send
  it at once: roadmap's runner holds no removal and the write door releases each act's receipt as it lands, as gym's
  and journal's do. As the engine starts it releases every delete still held, so none an earlier version left stays
  behind. The domain keeps its holds and its Undo for the web.
- **Words not confirmed** stay on the phone (R-18). What a person types of a step, on its page, in its Details or in New
  Step, is a draft of the domain's (`StepDraft`) that the phone keeps in a device row of the roadmap (`stepDrafts:<roadmap>`),
  which the engine never sends: one draft of each step at most, and one of a new step. The phone keeps it a second after
  the last key, as the app leaves the front, before an account change and as the page or the sheet goes, and opens the
  step on it again. The check or *Create* writes it and lets it go: a note first, by the kit's own save, which merges it
  with what another device wrote, then everything else as one gesture. The cross, *Discard*, and the delete of its step or
  its roadmap on this phone let it go too, and that delete's question names the words. A sign-in that takes the roadmap
  along takes its drafts; at a sign-out they count as unsaved work, and go with *Discard* and with the account's deletion.
  - The domain says what each act of the person's writes and what is left of the draft (`StepDraft.taking`). Return on a
    line and a pick in Details write their own part alone; everything else waits for the check, a link typed in Details and
    left unfinished among it.
  - The step changed elsewhere: what the person left alone follows it, a name or a description they typed is written over
    it, and a note merges.
  - The step was deleted elsewhere: its open page stays with the words and says so; the check alone writes, and brings the
    step back with them, its note last, and the cross lets both go. With no page open, or with the roadmap gone, alone or
    with the step that owned it, the words are listed in Set Aside, once the account's list has come whole. A roadmap the
    list holds and the phone has yet to read is not gone.
- **A limit** is checked where the gesture is made: a loop, a seventh kind, a hue already worn, a
  roadmap that is full. The gesture is refused there, and the design says how that shows.
- **A change that met one made elsewhere** is told once, at the foot and in the footer the design
  draws. What could not land at all is listed in one place (Roadmap on the sync engine §6). The
  room shows no save failure and no refused change otherwise.
- **Activity and History** are a read of the domain over the phone's copy (R-11): what the copy
  holds a time for, such as a step's creation and its completion, in order of time, a roadmap's
  Activity over all its steps and a step's History over that step. Each time is when the person
  did it, as the device that did it stamped it: a creation's birth and a completion's mark, the
  server's receipt only where the copy holds no such time. The Board's Done and its Newest and
  Oldest orders read the same times, on the iPhone as on the web (R-14). They make no request, and work
  with no connection and signed out. What the copy does not keep is not shown: an earlier name, a
  step that was removed, a mark that was reset. The read is shared with the web as cases under
  `packages/api-contract/roadmap/domain/`, which say exactly which rows it gives. A roadmap gone
  into has its own Activity. A reader has History and no Activity.

- **INV-1.** The room reads no roadmap from the backend and sends no change to it except through
  the sync engine. The exceptions are exactly the two requests below, both of them sharing, named as the backend's
  [REST](roadmap-service.md#83-rest) names them. Each carries the account's token
  where the phone is signed in. A plan, pasted steps and Export read and write the
  phone's copy alone, Activity and History read it alone, and Share's switch is a change through
  the engine (§7.1 to §7.4). Whether the two move into synchronization is decided when links and
  readers are built (R-12).

| Request | Serves | Needs | Without it |
|---|---|---|---|
| `GET /v1/trees/{id}/progress` | the owner's progress on a cover, and what each subtree there has come to | a connection | as the cover (§4) |
| `POST /v1/trees/{id}/fork` | Fork: on a cover, and before attaching a roadmap the person can only read (§6) | a connection and an account | with no connection it says so and forks nothing; signed out it opens sign-in, and the fork runs when that closes signed in |

- **What the room does not show.** Activity and History show no row for a step unlocking
  (R-7). Share has two states, public and private (R-9), and no roadmap holds `unlisted`.

## §4 Links

Both of a roadmap's addresses open the app (R-4). The app claims exactly these, and nothing else of
the site: the sign-in link, the web's other `#/app` pages, its gym and journal rooms and its public
gallery stay the browser's. iOS takes the first component an address matches, so the gallery opened
from a share page, whose address keeps the page's path (`/t/<id>#/browse`), is excluded before the
share address is claimed; the gallery's own address, `/#/browse`, matches no component (R-16). The
web moves the person's own roadmap's address in place to the Roadmap room's path,
`/app/roadmap#/app/<id>`, which is what the browser shows and a person copies, so that form is
claimed too; the room's other pages there, its list `#/app/roadmaps` among them, stay the browser's.

```json
{"applinks": {"details": [{"appIDs": ["<team>.works.windmill.app"], "components": [
  {"/": "/t/*", "#": "/browse*", "exclude": true},
  {"/": "/t/*"},
  {"/": "/", "#": "/app/t_*"},
  {"/": "/app/roadmap", "#": "/app/t_*"}
]}]}}
```

| Address | Opens |
|---|---|
| `/t/<id>`, `/#/app/<id>` or `/app/roadmap#/app/<id>`, the person's own roadmap | its Board, or the step named |
| either, anyone else's roadmap, or signed out | the cover, on the Graph |
| either, a roadmap the phone can neither read nor hold, with a connection | the cover says it cannot be opened; signed out, it offers sign-in |
| either, with no connection and not on the phone | the cover says it needs a connection |
| a claimed address that names no roadmap | the room's list |

- The web's build ships the association file at `/.well-known/apple-app-site-association`, served
  as JSON with no redirect, and the deploy's route test checks it.
- The app takes an address only on the origin of the site whose addresses Share hands out (the
  app's server), scheme, host and port; any other names no roadmap. It then parses the address by
  the shared address cases (`roadmap-addresses.json`), which Swift joins the web and the backend in
  running.
- The address Share hands out (§7.4) is the roadmap's share address of the same cases, `/t/<id>`
  on the site.
- A tapped address comes to the scene's `onOpenURL` as a URL (seen on the simulator against the
  site's file, 2026-12-16), and one handed over from Safari by Handoff as a browsing activity; both
  come to the one door a URL opens, as the Live Activity's `windmill://workout` does. Any other
  address of the app's own scheme opens nothing and is told.
- No link is dropped. A link waits while the shell cannot follow it, the account changing or a
  sign-in's arrival (02c) on screen, and is followed as soon as it can. In the room it waits until
  the person's list has arrived or no pull can bring it now.
- The latest door wins. Any door from outside the app overtakes what an earlier link left waiting,
  in the shell or in the room, and the person's own roadmap a link opened that the room has yet to
  show: another link, or the Live Activity's workout, a workout intent or a Home Screen quick
  action, which open at once as they always have, their rooms read-only while the account changes.
  An overtaken link is told so and never followed.
- An address in the person's own form, `#/app/<id>`, whose roadmap the phone's list does not hold
  yet, or whose step the roadmap does not, waits while the phone pulls (Windmill reachable, signed
  in with a session it can send, no upgrade or other composition holding it) for the pull under
  way to bring it, ten seconds at most, then is followed as the phone then holds it: a roadmap made
  or a step added elsewhere a moment ago opens as the person's own, not on a cover or on the Board.
  A phone that pulls nothing now, signed out among them, follows it at once.
- What stands in front gives way as its own Close or Cancel would close it, natively as a link
  the system hands an app does: Where to start?, the shell's sheet, the Windmill One sheet and the room the
  person was in; in the Roadmap room the cover, the stack back to the Board, a delete question and
  every sheet the room raised. What is being written of a step, on its page, in its Details or in New
  Step, is kept on the phone as it goes (§3). The Guide holding
  the person's words, in the room or in a roadmap gone into, asks *Discard draft?* as its Cancel
  does, once, and stays until they answer, and the link waits for the Guide to let the words go:
  followed once they discard, save or cancel, still waiting while they keep editing.
- The person's own roadmap opens and the link lands once the room shows it: on the page of the
  step it names, or on its Board where the roadmap holds no such step. Another door that takes
  the room first, a roadmap chosen, Coach's review bringing one up, a later link or a door onto
  another room, overtakes it.
- Apple's fetch of the file passes the site's edge: its CDN serves the site's file. The App ID
  carries Associated Domains, which the release's automatic signing turns on with no step in
  Apple's portal. Seen on the owner's phone and on the simulator: iOS hands a tapped link to the
  app (2026-12-16).

## §5 The Graph

- **Ported, pure:** the bubble layout with its fallback, the placement of captions at a zoom, the
  bow of each link, the framing of a roadmap and its floors, and the tiers a step is drawn in. Each
  is the web's rule, and the iPhone adds no level of detail of its own.
- **One arithmetic.** A last-place difference between two platforms' trigonometry can move a seat
  by more than a hundred units, because the layout rounds and compares. So the layout calls its own
  sine, cosine, arcsine, arctangent and hypotenuse, one implementation written the same in
  JavaScript and in Swift, on the web as on the iPhone, and never the platform's.
- **Input.** A step's id as its bytes, its label, its kind's hue, its `ord`, the stamp of its
  creation, which is the record's `born`, and the ids it follows
  ([Roadmap on the sync engine](roadmap-on-the-engine.md) D-5); for the tiers, the steps that stand
  complete. Ids and ties compare as the web compares them, by UTF-16 code unit, never by a rule that
  treats two spellings of a character as one. A label's length is counted in code points.
- **Fixtures.** `packages/api-contract/roadmap/layout/` holds roadmaps and what the web gives for
  each: seats, tiers, caption placements at fixed zooms and selections, link bows and framing; and
  the arithmetic's own values. Among them: the eight-step fixture, a wide one, a deep one, labels
  in several scripts, ids outside the basic plane and ids that differ only in spelling, one that
  spends the bubble layout's budget of work, two seated by the fallback, and 5,000 steps. Its
  [README](../../packages/api-contract/roadmap/layout/README.md) says how each number is derived
  and what a port must reproduce of JavaScript's arithmetic, ordering and text. The web generates
  them and checks them on every run; Swift reproduces every number exactly.
- The canvas draws with SwiftUI's `Canvas` and redraws only on change. It also draws a proposal as
  the changes it would make, for Coach's review. Structure is edited in the step form, never on the
  canvas.
- **Budget.** From the tap that opens a roadmap of 5,000 steps to the Board's first frame, and to
  the Graph's first frame with its layout, is under a second each; the Graph pans and zooms at 60
  frames a second. Both are measured on an iPhone XR, the slowest the app supports, by a benchmark
  kept beside the sync engine's. The canvas is tried at that size before the screens are built, and
  moves to Metal only if `Canvas` misses the budget there.

## §6 Nested roadmaps and guides

The iPhone does what the web does (R-3): a step that opens a roadmap or owns a subtree shows what
that roadmap comes to and lets a person go in and come back; an owner attaches a roadmap to a step,
changes it and detaches it, forking first a roadmap they can only read; a person reads a roadmap's
guide and the guides above it, and an owner edits their own.

- These are the domain's actions and reads, the web's own.
- A step's pointer may open any standing roadmap of the person's, a subtree included, and any number of steps may open
  one; a subtree gone into through a pointer goes back to the step gone through.
- Forking first needs a connection, as every fork does.
- Each state is built from its board in the design's sections 07, 08 and 14.

## §6.1 Folders

All Roadmaps lists the person's folders by name over the roadmaps in none, and a folder opens on a page of its own. A
folder groups top-level roadmaps and holds one guide, read first in each of them; only the person and their agents see
either.

- Creating, naming, filing, deleting and ungrouping are the domain's acts, and the shared vectors under
  `packages/api-contract/roadmap/domain/` pin them for the web and the iPhone.
- A folder deleted leaves its roadmaps in none or takes them with it: the one question asks which. It takes the roadmaps the
  question counted and no other: one that arrives while the question stands stays, in none. It has no Undo here.
- Two folders one person made under one name on two devices settle into the elder once the phone has read the whole list, and
  what is typed of either goes on with the elder.
- A folder deleted elsewhere under words typed of it says so: a rename ends, and a guide's words stay to be copied.
- With folders and no roadmap the empty room leads to All Roadmaps.

## §7 A roadmap and its kinds

A person renames and deletes a roadmap on the phone, and adds, renames, recolours and removes its
kinds (R-6), in Roadmap Details. These are the domain's actions, the web's own, and recolouring a kind is the server's
command. Each state is built from its board in the design's sections F and 06.

### §7.1 Starting a roadmap

New Roadmap makes a roadmap blank, from a plan on the clipboard, or from a plan in a `.md` or
`.txt` file (section 01's boards). Each is the domain's `CreateRoadmap` on the phone's copy. None
makes a request, and none needs a connection or an account. The iPhone offers no quest (R-13).

- **Blank** plants one starting step, named as the roadmap.
- **A plan** is text read by the web's plan grammar, ported to `RoadmapDomain`: the same text
  gives the same name, steps, links, kinds, done marks and counts on the iPhone as on the web.
  It is read on the phone, off the main actor, and reading cannot fail: a line the grammar cannot
  place is kept as a note on a step. The read-back shows the grammar's counts, and the plan's first
  steps in the states the domain's reads give them over the plan as over a roadmap. The name field
  starts from the plan's name where it is empty, and left so plants the plan under its own name,
  as the web does; a name typed names the roadmap and the step that stands for the plan's name.
  Create runs `CreateRoadmap` with the plan's steps, links and kinds, then `Complete` for each step
  the plan brings done. A file is decoded as the web decodes one, its bytes as UTF-8 with a
  leading byte order mark dropped; the phone reads one of up to 2,000,000 bytes.
- **The grammar's cases** live in `packages/api-contract/roadmap/plan/`: a text read to a plan,
  alone and into a roadmap that has kinds of its own; a plan to the input of `CreateRoadmap`, and
  to that of `ImportSteps` under a step (§7.2); a roadmap written to its Markdown (§7.3); and
  each written file read back. A case compares what the grammar derives and no sentence of a
  catalog. The web and Swift both run every case, and the grammar changes as a case first (P-3).

### §7.2 Pasted steps

Paste Steps reads the clipboard's text into the open roadmap by the same grammar, which there
binds a heading to a kind the roadmap has or adds one, and renames none (boards 02.16 to 02.18).

- The read-back shows the steps in the states they will land in, read by the domain over the
  roadmap as the paste would leave it. Nothing is written before Add.
- Add runs, as one act, the domain's `ImportSteps` under the roadmap's starting
  step, with the person's mark on each step the plan brings done (R-15), and `CreateKind` for each
  kind the plan adds. The starting step is the first, in authored order, of the steps that follow
  nothing; a roadmap with none takes the steps at its root.
- It needs neither a connection nor an account. An *Add* the domain refuses, a roadmap too full
  for the steps among them, leaves the read-back open and says why there (§3).
- The read-back reads the text over the roadmap's legend as the room shows it, the domain's
  (`LegendRead.shown`), which the web's room seeds its legend from too.

### §7.3 Export

Export writes one roadmap as one Markdown file and hands it to the system's exporter (board 09.3).
It reads the phone's copy, makes no request, and needs neither a connection nor an account.

- The text is the plan grammar's writing of a roadmap (§7.1), so New Roadmap reads the file back
  to the same steps. It holds the roadmap's name and guide, and each step with its kind, its
  description, its links' addresses, what it follows and whether the room shows it done.
- The file holds one roadmap: a step that owns or opens another is written as a step, and that
  roadmap is not.
- The SDK's own Markdown type is available from iOS 27 and the app runs from iOS 18. The app's
  Info.plist, which `apps/ios/App/project.yml` declares, names `net.daringfireball.markdown` as
  an imported type, and the exporter and New Roadmap's file importer name it by that identifier;
  the importer also takes plain text.

### §7.4 Share

Share is one switch on a root (boards 09.1a to 09.2b). A roadmap gone into has none.

- It reads the roadmap's `visibility` from the phone's copy and writes it by the domain's
  `SetVisibility`, `public` on and `private` off, through the sync engine like any change. The
  server writes the reach of the roadmap and of every subtree that stands under it.
- The switch needs an account and a connection, because a link opens for no one until the server
  holds the change. Signed out it is disabled and the sheet offers sign-in; with no connection it
  is disabled.
- While the roadmap is public the sheet hands out its share address (§4), to the system's share
  sheet and to the pasteboard, with a connection or without.
- The sentence under the switch names subtrees where a step of the roadmap owns one.

## §8 Coach

Coach is on the open screen, as the design rules: Ask Coach at the foot of the Board, the Graph and a step's page opens a
chat over the whole screen, a page on the room's stack. New Step has no Coach: help with a step starts in Ask Coach.

- It runs on the Coach engine's Swift libraries with roadmap's profile, and its abilities run on
  the phone's copy through `RoadmapDomain`.
- Its conversations, proposals and receipts are roadmap's synced records, so a conversation begun
  in a browser is the same one on the phone.
- Every build carries it, for a person signed in and signed out (R-2, Roadmap Coach R-11).
- Coach follows its own records through the engine's views (`ConversationRecords`), from the app's start: a chat, History, What
  Coach Read and a card are read from what it holds, and drawing one asks the store for nothing.
- Its cards, its review and its tools read one standing roadmap (Roadmap Coach D-2), made of what the room holds and kept until
  the room reads the person's roadmaps again (`CoachStanding.swift`). A direct write reads the roadmap it wrote from the store
  again, and no other, so the turn's next call finds what it wrote.
- [Roadmap Coach](roadmap-coach.md) specifies it for both surfaces.
- A chat and a turn belong to no screen: the seat holds one chat for each thing asked about, with its conversation, its
  draft and how its last turn ended, and a turn runs on while its chat is closed, the foot saying how it ended
  (`App/Sources/Roadmap/Coach/CoachChat.swift`).
- What a person types to Coach and has not sent, with its photo, is a draft of the domain's (`ChatDraft`) that the phone
  keeps in a device row (`chatDrafts:<roadmap>`, `chatDrafts:all`), one for each thing asked about, at the moments it keeps
  `stepDrafts`. A sign-in takes it along; at a sign-out it counts as unsaved work, and goes with *Discard* and with the
  account's deletion. Where the account already keeps a draft of the same chat, its words stand first, and its photo stays
  unless the chat holds one; if the app has not opened that chat since it started, the words typed signed out stay behind. A
  step deleted hands its words to the chat about its roadmap, a roadmap gone into that went hands its to the chat about the
  one outside, and a roadmap deleted takes its own along.
- Its composer, a turn on the engine, a direct write's receipt, the chat's page, New Chat, History, What
  Coach Read, Ask Coach from a Board row and a step's page, and the access states are built (`App/Sources/Roadmap/Coach/`);
  the proposal card, its review on the Graph and in a list, Apply as one act, and a photo are built too.
- An Apply keeps the words it replaces or removes in one row of this device's (`ReplacedWords`, `replaced:<proposal>`), since
  the phone has no Undo: the applied card's record shows them, and they go with the conversation or the roadmap, and as a
  sign-out finishes. One called off, or an account deletion that failed, takes none.

## §9 Forms, colour and words

- A form commits from the toolbar, with Cancel and Save, as every form in the app does (R-5). A step has no form: its
  words are confirmed by the check over the keyboard, where they stand, its Details write each pick at once, and New Step
  commits with *Create* at its foot (R-18).
- Roadmap's colour roles become the app's fourth palette, and the theme test that reads the role
  tables reads roadmap's.
- A sentence a rule produces, a reason line or a refusal, comes from the shared vectors. Every
  other string is in the app's catalog and is the board's.

## §10 Testing

- **The domain** runs every file under `packages/api-contract/roadmap/domain/` and the kit's
  harness, and the plan cases of §7.1. Coach's executor runs roadmap's ability vectors,
  and the Coach engine's turn stories with roadmap's profile.
- **The model server** runs the engine corpus's roadmap cases.
- **The picture** runs the fixtures of §5.
- **CI.** The iPhone's workflow runs when roadmap's contract, the address cases or the layout
  fixtures change. The room's UI tests join the lanes `apps/ios/App/Tools/ci_lanes.py` names: their smoke methods on a pull request and on main, every class nightly, where the cases that need the drive's stack skip.
- **The room** has unit tests on its models, and the opt-in captures every room has, compared with the boards.
- **End to end**, on the simulator against a local stack: a roadmap made signed out and joined at
  sign-in; one edited in a browser and on the phone at once; one edited offline against a delete
  made elsewhere; a delete that lands though the app leaves at once; a shared link opened signed
  out; a plan pasted into New Roadmap and planted; steps pasted into
  a roadmap and read in a browser; a roadmap made public on the phone and opened by its link in
  a browser signed out; a roadmap made public and exported on the phone, then forked by another
  account from its copied link in a step's Roadmap list, the copy attached to that account's step; Activity showing a
  change made in a browser once it has synced; Coach making a direct write a browser reads, applying a proposal
  offline, and a signed-out conversation joined at sign-in.
- **On a device**, links from Messages and Safari open the app, the budget of §5 is measured, and
  an exported file is read back by New Roadmap.

## §11 Observability

- **Events**, with no title or text of the person's and no id of a roadmap or a step: the room
  opened; a roadmap created, switched and deleted; a step created, edited, completed, reset and
  deleted, with editing begun, taken up again, let go and saved; kinds changed; several steps recoloured or deleted, with their count as a bucket; a workspace edited; the
  order, Find, its kinds and the lists of Locked and Done used; going into a nested roadmap and back;
  attach, change and detach; a guide read and edited; a folder made, named, opened and deleted, and a roadmap filed, with the folder's count as a bucket; a fork; a change that met one made elsewhere,
  and one that could not land, with its rule or code; the list of what could not land opened,
  copied from and discarded from; roadmap's answer to the sign-in and sign-out questions; a link
  opened, by kind of address and whether the roadmap was the person's, and for their own where it
  landed (its step, its Board for a step it does not hold, nowhere for a roadmap gone, or nowhere
  for a door that took the room first); the Graph opened, with the step count as a bucket.
- **Events of making, sharing and Activity**, under the same rule: New Roadmap opened; a creation
  by its door (blank, a copied plan, a file), with its step count as a bucket; a plan read back, by its source, and cleared; Paste Steps
  read back, added with the count as a bucket, and cancelled; Share opened, its switch
  turned on and off, the link shared and copied, and sign-in opened from it; a roadmap exported,
  and whether the file was saved; Activity opened, with what its read came to (loaded, empty), and
  a row opened.
- Coach's events are [Roadmap Coach](roadmap-coach.md) §13's, emitted on the iPhone as on the web.
- **Sentry**, under static names, at the room's boundaries: the owner's
  progress and a fork that failed for a reason other than no connection, and an
  answer of theirs the room cannot read; a shared roadmap that could not be subscribed for a
  reason other than access; a view the room depends on that failed to read; an action whose
  commit failed; a creation from a plan that failed where no limit refused it, and
  done steps that could not be marked after it; a chosen file that could not be opened; an export
  the system could not write; a layout that fell back; a canvas that missed its budget on a
  roadmap within the cap. A claimed address that names no roadmap is expected and reports nothing. No report carries an address,
  a plan's text, a file's name or a roadmap's title.
- The iPhone's observability document lists them, and its telemetry allowlist gains the labels.

## §12 What the build makes false

The lines that say the iPhone carries journal and gym only, that roadmap is on the web only, and that roadmap is not a
consumer of the domain kit: in
`AGENTS.md`, `STRUCTURE.md`, the app's README, parity table and onboarding, the domain kit's and
the sync engine's documents, and the documentation index. Each is corrected in the change that
makes it false.

## §13 Gaps this build closes

- The app's third room, in every build, shows a roadmap's
  Board, its Graph and a step's page from the phone's copy, makes a step in New Step, edits its words on its page and its
  place in its Details, completes, resets and deletes it, opens a roadmap from the title menu, renames and deletes
  it in Roadmap Details, and makes one from All Roadmaps in New Roadmap, which starts one blank, from a copied plan or
  from a `.md` or `.txt` file, each plan read back first (§7.1). The Board shows Up next whole, the five nearest
  Locked steps and Done on a list of its own; it finds steps by the domain's read, narrowed to the kinds a person
  picks while Find is open, orders them, and selects several steps to recolor or delete, each as one gesture; New Step
  at a roadmap's cap of steps is refused where it is tapped; and a roadmap's kinds are added, named, described,
  recolored and removed on Roadmap Details' Kinds page, and in a sheet over New Step or a step's Details from the Kind
  row's *Edit Kinds…*. Details set a step's name and kind, what it requires, what it opens, the roadmap it opens and
  the links it shares. A step's page holds the person's card of
  it, subtasks, a note and links read live from their overlay on the phone's copy, each written by an act of the
  domain, and its History, and its menu has *Copy Link* where other people can see the roadmap; words not yet confirmed
  come back after a closed app (§3); the note's
  field sets bold and italic alone, from the system's Format menu on iOS 26. A reader's cover shows what a step's
  subtree has come to and does not go into it. Roadmap Details' *Activity* and a step's
  *History* are the domain's read of the phone's copy (§3), and its *Guide* reads the roadmap's guide with the guides of
  the roadmaps above it, and writes the guide from one draft; the title menu's *Share* raises the Share sheet's one
  switch over a root, which hands out the share address while the roadmap is public (§7.4), and Roadmap Details'
  *Export*, in a roadmap gone into too, hands the system's exporter the roadmap as the plan grammar writes the phone's
  copy (`PlanFile(_:in:)`,
  §7.3). The foot's + held offers Paste Steps (§7.2). The shell's sign-in question names the roadmaps
  made signed out and its sign-out question counts roadmap's unconfirmed changes; neither names Coach's conversations.
  The bar's subtitle joins *Offline* to the progress while Windmill cannot be reached,
  the phone's network down or the server answering none of the engine's requests (`SyncStatus.reachable`), as a cover's
  *Needs a connection* reads it;
  a change of the person's that met one made elsewhere, a step that now follows something else or one brought back, is
  told once at the foot, where a tap opens the step's page, and on that page; and the changes that could not
  land are listed in *Set Aside*, from the title menu, with *Copy*, *Discard* and *Discard All*. The Graph draws the
  picture, pans and zooms it, selects a step and opens its page, goes to the first Up next step with *Next*, which
  lists them all on a long press, brings the one chosen there or by *Open in Graph* into view, and shows the whole
  roadmap with *Fit*; Find from it shows the Board. A proposal's review draws its changes over the same picture (§8);
  Coach is §8's. A roadmap's link opens the
  room: every build's entitlements claim the site's addresses. The introduction gives the room a page, and Where to start?'s
  Roadmap window opens it.
- `RoadmapDomain` holds the pure reads, the entities, the rule book, the replica read and every action of the
  room, of a roadmap, its steps, kinds, progress and workspace and of what a device tells once, plays every Undo scene,
  and holds the plan grammar's read, its planting and grafting and its writer (`RoadmapDomain/Plan/`), held to every
  case of `packages/api-contract/roadmap/plan/`, and Coach's executor, context and records (`RoadmapDomain/Coach/`).
- One SwiftUI `Canvas` in the room's Graph draws `RoadmapLayout`'s picture (`apps/ios/App/Sources/Roadmap/Graph/`).
  The budget of §5 is measured at 5,000 steps on a Mac's simulator alone, by `apps/ios/App/Tools/graph_bench.sh` on a
  Release-configuration build: the picture's time with its layout, the domain's read taken for it, the room's part of
  a frame at five cameras, the time from the switch to the first frame, and the frames a scripted pan and pinch are
  given with the main actor's work in each. On an M3 Pro the first frame takes about a fifth of its second, and a
  frame of the whole roadmap about three fifths of its sixtieth on the main actor, which is no margin for an iPhone
  XR. `apps/ios/GraphBench` draws the same picture on a device's own screen and measures the first frame and the
  frames of a scripted pan and pinch at five cameras. While a pinch moves more than 500 steps in view, the room's
  Graph holds its picture: the canvas draws at a few stops of the pinch and is scaled between them, and draws the
  picture anew once the pinch rests. Drawn anew at every camera, a pinch with the whole 5,000-step roadmap in view on
  an iPhone 13 mini comes late about one frame in seven, more than the budget's tenth; held, the Graph holds the budget
  there at every camera at 5,000 steps and at 1,000, the whole roadmap's pinch with no late frame, and the first frame
  takes about a sixth of its second. No older phone has measured the
  Graph, and a canvas that misses the budget on a phone reports it (§11).
- Roadmap's runner holds no removal (`AppRuntime.roadmapRunner`), and the room keeps no *Undo* of an act. It runs
  these acts through the runner: `MarkStep` (Complete and Reset), `DeleteStep` and `DeleteRoadmap`, and `DeleteStep`
  composed for several steps chosen on the Board; `KeepStepDraft`, which keeps a step's words or lets them go;
  `CreateStep`, `ChangeStep`, `ChangePrerequisites` and the acts of a line, composed into a step draft's one save, and `ChangeStep` composed for several steps recolored on the Board; `CreateRoadmap` for a
  blank roadmap or a plan, then `MarkStep` for the steps a plan brings done, and `WriteRoadmap` for a roadmap's name
  and for its guide; `ImportSteps`, with the marks the pasted steps bring, and `CreateKind` for each kind they add,
  composed into Paste Steps' *Add*; of a roadmap's kinds `CreateKind`, `ChangeKind`, `RecolourKind` and `DeleteKind`;
  of a step's workspace `ChangeSubtask`, `DeleteSubtask`, `DeleteStepLink`, `AddSubtask`, `AddStepLink`,
  `ChangeStepLink` and the note's draft save, `SaveStepNote`; `PointStep`, a roadmap attached to a step, changed and
  detached in its Details, or set as New Step creates it; and `SetVisibility`, Share's switch. Every other
  action of the domain has no door in the room: `MoveKind`, `MoveStep` and the moves of a subtask and a link among them.

## §14 Rulings

| | Question | Ruling |
|---|---|---|
| R-1 | What the room syncs through | The shared sync engine and the Swift domain kit, not a client of roadmap's former sync. (2026-11-17) |
| R-2 | Coach on the iPhone | In the first release, on the open screen as the design draws it. (2026-11-17) |
| R-3 | Nested roadmaps and guides | Full parity with the web in the first version. (2026-11-17) |
| R-4 | Which links open the app | Shared links and a person's own links. (2026-11-17) |
| R-5 | Where a form commits | In the toolbar, as every other form. (2026-11-17) |
| R-6 | Renaming and deleting a roadmap, and managing kinds, on the iPhone | All are in the first version: rename and delete a roadmap, and add, rename, recolour and remove a kind. Each is drawn as a proposal and approved first. (2026-11-17) |
| R-7 | Unlocked rows in Activity and History | Not shown in the first version; the boards are redrawn without them. (2026-11-21) |
| R-8 | The author on a gallery row | A row shows its roadmap's title and step count alone; no name of a person is made public. The iPhone carries no gallery (R-16). (2026-11-21) |
| R-9 | A roadmap whose visibility is `unlisted` | Every such roadmap is moved to private, and Share has two states, public and private. (2026-11-21) |
| R-10 | What the server is for | Synchronization and sharing, whether a person shares or Coach does it for them. Every read and change of a person's own roadmap, and every other ability of Coach, works on the device's copy. (2026-11-21) |
| R-11 | Where Activity and History come from | The device's copy, by a read of the domain; no request to the backend. (2026-11-21) |
| R-12 | Whether sharing's requests move into synchronization | Decided when links and readers are built; until then Fork and the owner's progress on a cover stay requests. (2026-11-21) |
| R-13 | Quests on the iPhone | Not offered: New Roadmap starts a roadmap blank, from a copied plan or from a file. Quests return with a design of their own. (2026-11-23) |
| R-14 | Which time Activity, History and the Board's Done order show | When the person did it: a step's birth and a mark's device time, the server's receipt only where the copy holds none, on the iPhone and on the web alike. (2026-11-23) |
| R-15 | Whether steps pasted into a roadmap carry the plan's done marks | They do: a step the plan marks done (`- [x]`) arrives done, as when a new roadmap is planted from the same plan, so the read-back's count of steps already done is true, and the web's Undo takes the paste back whole, marks included. On the web and the iPhone alike. (2026-11-24) |
| R-16 | Other people's roadmaps on the iPhone | The first release keeps to a person's own roadmaps and the links shared with them; the public gallery of other people's roadmaps stays on the web. App Review guideline 1.2 asks an app that shows content people publish to offer a way to report it, to block a person who abuses it and to act on reports, which no surface has; the app record's 9+ age rating rests on this. (owner, 2026-12-12) |
| R-17 | Undo on the iPhone | None. A delete asks once, names what goes and is final; a completed step is reset. The domain and the web keep Undo. (owner, 2026-12-22) |
| R-18 | Where a step's words are edited, and when they are written | Where they stand on the step's page, and nothing is written before the check. What is typed stays on the phone until it is confirmed or let go. (owner, 2026-12-22) |
