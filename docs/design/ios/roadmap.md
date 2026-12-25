# Roadmap — iOS

Status: 🔨 In dev. The lighter room, sections F and S on the page [Lighter
screens](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-34609), was approved whole by the owner on
2026-12-22 and says how the room, its Board, its Graph and its menus are drawn. Sections 00 to 14 below hold every
other flow, and stand where F and S draw nothing else. The owner approved those on 2026-11-21, the boards redrawn to
what the room reads on 2026-11-23, and section 14, a roadmap opened from many places, on 2026-12-12; 01.7, the quests,
is set aside ([Roadmap on iOS](../../foundation/roadmap-ios.md) R-13).

Built from F: the bar with the title menu and one button for the other view, the Board of two-line rows, Locked's five
nearest and Done on a list of its own, the foot, Find with its kinds, several steps selected, Roadmap Details, a
roadmap gone into, a reader's cover, deletes that ask once and are final, and Coach over the whole screen. Built from S: a
step's page with its words edited in place, its Details, and New Step.
[Roadmap on iOS](../../foundation/roadmap-ios.md) §13 lists the rest.
Sections 00 to 14 are on the Roadmap file's [Roadmap ·
iOS](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=648-2) page. Each board's caption names the SwiftUI
element of every part, and each section ends with a NOTE of its stock parts, its differences from the web and the
rules it keeps.

Roadmap is the third room of the Windmill app, beside Journal and Gym. The model is the web Board's
([proposal](../roadmap-board-proposal.md), [review](../roadmap-board-review.md)); this page translates
the whole web product to iOS under the [rendering contract](ios-redesign.md). How it is built is
[Roadmap on iOS](../../foundation/roadmap-ios.md); Coach's rules are [Roadmap Coach](../roadmap-coach.md).

| Section | Figma | Holds |
|---|---|---|
| F · The lighter room | [`2005:34609`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-34609) | The Board and the Graph, the foot, a completed row, a delete, the title menu, Roadmap Details, Find, selecting several, a roadmap gone into, a reader's cover, and Coach on a full screen; the notes *Where it went*, *What replaces Undo*, *How it holds* and *Motion* |
| S · One step, lighter | [`2005:34811`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=2005-34811) | A step's page at rest, bare, Locked, Done and just completed, its line open, its words edited in place, the … menu, Details, New Step, choosing steps, a note's delete |
| Start here · the Roadmap room | [`1435:6376`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1435-6376) | The four screens the room is made of: Board, Graph, step page, New step |
| 00 · Read me and map | [`1469:38785`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1469-38785) | How to read the page, the room in twelve lines, what was rejected before, the flow map |
| 01 · The room and its roadmaps | [`1447:8090`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1447-8090) | All Roadmaps, no roadmap yet, New Roadmap (blank, a copied plan, a file, a file that can't be read), the room before its first read and when that read fails, every step done, Activity |
| 02 · Board | [`1448:16119`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1448-16119) | Recolor, 5,000 steps, an empty roadmap, pasted steps |
| 03 · Step page | [`1447:9390`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1447-9390) | Up next, Locked, Done; the workspace; Complete and Reset in place; the … menu; Note; a link; History |
| 04 · Graph | [`1450:31039`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1450-31039) | The canvas, pinch, a step that opens a roadmap |
| 05 · Create and edit a step | [`1448:13505`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1448-13505) | The Form sheet, Kind, Requires, Opens, Discard draft?, refusals, the created step revealed, Edit, Coach filling the draft |
| 06 · Kinds | [`1450:28724`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1450-28724) | The kinds of a roadmap: add, rename, describe, recolor, remove |
| 07 · A step that opens a roadmap | [`1448:11955`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1448-11955) | The pill, the step page's Roadmap section, going in and back, attach, fork first, change and detach, the odd ends, subtrees |
| 08 · Guide | [`1450:33621`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1450-33621) | Reading, adding and editing a guide, its limit, guides from above |
| 09 · Sharing and links | [`1447:10486`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1447-10486) | Share, Export, a shared link's cover, Fork, links that cannot open; the public gallery's 09.12a and 09.12b are marked ❌ and not built on the iPhone (Roadmap on iOS R-16) |
| 10 · Offline, sync and the account | [`1450:35596`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1450-35596) | Offline, a step that landed in a changed roadmap, a step that came back, changes set aside, limits, the sign-in and sign-out questions, a load error |
| 11 · Coach in the room | [`1449:15828`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1449-15828) | A turn, direct writes, the conversation, History, proposals and their review, a photo, access states; the chat stands over the whole screen as section F draws it |
| 12 · Largest text, 320 pt and iOS 18 | [`1466:38026`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1466-38026) | The fallbacks, with one table of what differs on iOS 18 |
| 13 · Left out, and where it lives | [`1467:38794`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1467-38794) | What the room does not do, and why |
| 14 · A roadmap opened from many places | [`1893:39599`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1893-39599) | Attach a Roadmap as an outline with its loops, a subtree's pill and Roadmap row, the way back, completion elsewhere, the delete questions, Not found |
| 🧩 Components · Roadmap iOS · kit | [`1430:6179`](https://www.figma.com/design/HM4d8YWzJZg5clVRJKNuDr?node-id=1430-6179) | The room's parts, bound to its colour roles |

Boards are drawn at iPhone 17 size (402 × 874 pt): Dark on each section's top row, Light twins below for
the key screens. Fixture: *Learn to sail*, eight steps, three done; *Become a day skipper*, whose step
*Learn to sail* opens that roadmap; *Coastal navigation handbook*, 5,000 steps.

The system's own parts — menus, confirmation dialogs, alerts, sheets, swipe actions, a sheet's bar, the
title menu, search — are drawn from screenshots of a SwiftUI probe run on the iOS 26.5 simulator, not from
memory. Glass, blur and shadow are the system's and are not imitated: those grounds are opaque roles.

## The room

One `NavigationStack`, no `TabView`.

- **The bar.** The room's symbol (`RoomMenu`, `.topBarLeading`), whose menu holds the rooms and You; the roadmap's
  name as an inline `.navigationTitle` with `.navigationSubtitle` (*3 of 8 done*; *Offline* joins it) and
  `.toolbarTitleMenu`; and one trailing button for the other view, *Show Graph* on the Board and *Show Board* on the
  Graph, dimmed on a roadmap with no step. The title menu shows only on an inline title, so the room has no large
  title. The bar has one trailing button because the system folds bar buttons into an overflow before it truncates a
  title. A longer name truncates in the bar and is whole in the title menu and in All Roadmaps.
- **The title menu**, at most seven items (F.18): the two roadmaps opened last before this one and *All Roadmaps…*;
  *Find a Step* and *Select Steps*; *Share*; *Roadmap Details*. While changes are set aside, *N Set Aside* takes the
  place of the second recent roadmap. A new roadmap starts from All Roadmaps.
- **Roadmap Details** (F.20), a sheet: the name in its field, written as the field is left; *Guide*, *Kinds* and
  *Activity*, each a page of the sheet; *Order*, how Up next and Locked are listed; *Paste Steps* and *Export*; and
  *Delete Roadmap*, which asks once. Over a roadmap gone into it has no name and no delete.
- **The Board** (F.1): Up next stands whole on one card, Locked shows the five nearest and *Show All*, and Done is one
  line that opens its list, or its rows once every step is done, under *All 8 steps done* with *Share*. A row is two
  lines: the state's symbol and the name,
  over what finishing it unlocks. A Locked row is quiet, with *N to go* at its end.
- **Completing on the Board** (F.5, F.6): a tap on an Up next row's ring completes the step. For two seconds nothing on
  the Board moves, the row with its ring filled, and a second tap takes the mark back; then the Board moves it to Done.
  VoiceOver says the step is done and that *Reset* takes it back, the row offers *Reset* on each of its parts, and it
  stays until two seconds after VoiceOver has moved on.
- **Find**, from the title menu, and from the foot past thirty steps: a `.searchable` field, with the kinds the
  roadmap's steps wear listed before anything is typed. A kind chosen becomes a token in the field, and narrows only
  while Find is open. While the kinds are listed VoiceOver finds them alone, not the Board under them. *New Step “…”*
  stands where no step matches. The foot leaves while Find is up.
- **The foot**, one `.safeAreaBar(edge: .bottom)` of one row: *Ask Coach* as a capsule and, at its trailing end, a
  glass `+` — New Step, in thumb reach; a long press is *New Step*, *Paste Steps*. On the Graph a circle between them
  offers *Next* while no Up next step is in view, and *Fit* while part of the roadmap is out of it. A step selected on
  the Graph, or a line told once after a sync, takes the capsule, and Coach becomes a circle beside it. On an Up next
  step page the foot is its primary, *Complete*, or *Open Roadmap*, *Open Subtree* or *Choose Roadmap* on a step that
  opens a roadmap not already on the stack, with a Coach circle beside it. For two seconds after *Complete* the same
  place holds *Reset*; where nothing is left to complete, *Ask Coach* takes the row. Rows fade into the canvas as they
  pass under it: the bar's soft scroll edge, asked for by name, because iOS 27's automatic edge draws nothing under a bar
  of glass buttons. iOS 18 puts the bar material there.
- **Several steps selected** (F.29, F.31, F.32): *Select Steps* or a row's long press turns the rows into choices; the
  bar holds *Select All* and *Done*, and the foot *Recolor* and *Delete N Steps*.
- **A roadmap gone into** (F.35) is pushed on the same stack with the same bar: Back in the room symbol's place, its
  title and progress, a title menu of its own verbs with no other roadmap in it, and the button for the other view.
- **A reader's cover** (F.37, F.38) has *Close*, the same title menu with *Find a Step* and *Share*, the button for
  the other view, and *Fork Roadmap* as the foot.

`AppModel.Room` holds `.roadmap` (title *Roadmap*, symbol `map`). The Shell's *Where to start?* draws the Roadmap
window first of its three ([`617:15499`](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=617-15499)),
which opens the room.

## Coach is on the open screen

Coach is not a tab. *Ask Coach* is the foot of the Board, the Graph and a step's page, a circle beside the page's primary.
It opens a chat over the whole screen (F.11), a page pushed on the room's stack with `.navigationTransition(.zoom)`: it
grows out of the button and goes back into it by the back button, the edge swipe or a swipe down, and with Reduce Motion
the two fade into each other. The bar holds *Coach* over what the chat is about, *History* and *New Chat*; the field
names the step it is about, *Ask about Read the wind…*. While the person types, the words stand over the field's controls,
as in every room's chat (10q in [consistency](../consistency.md)), where F.11 draws one row.

- **There is one chat for each thing asked about**: the open roadmap, one step, a roadmap gone into, or every roadmap. Its
  conversation, its words and its photo wait for the next time it opens, and the words and the photo wait also while the app
  is closed and through a sign-in. *Ask Coach* opens it with the keyboard up. A question sent puts the keyboard away
  first, so it holds the keyboard's last correction.
- **A turn belongs to no screen.** Its chat closed, it runs on, and the foot's capsule, or the circle, says what Coach is
  doing (F.16). Once it has ended there it says *Answer ready*, or *Coach couldn’t finish* (F.17). Either opens that chat
  with the keyboard down, to be read, and the foot is *Ask Coach* again. How a turn ended belongs to its chat: of two not yet
  seen the foot says the latest, then the one before it.
- **A direct write is told by its receipt** in the conversation, and nothing takes it back but an ordinary edit. A receipt
  opens its step's page over the chat, and Back returns to the line it was read on (F.15). In a chat opened from that
  step's own page the receipt goes back to the page and the chat closes: a step never stands twice on one stack. What a turn
  adds to the Board comes into view once the chat closes.
- **History** is a page over the chat. A conversation picked there takes the chat's place, and *Delete* on its row asks
  once, naming the suggested changes that go with it (F.30). The conversation Coach is answering in offers no *Delete* until
  the turn ends.
- **The conversation** is drawn as 11T draws it, in the chat both rooms share (10q in [consistency](../consistency.md)).
- **A proposal's card** offers *Reject* and *Review*. *Review* opens the one large sheet over the chat, the changes on
  the Graph and *Changes* one segment away, and *Apply* exists only there. A change that removes a step says what goes
  with it, its note, its subtasks and its links.
- **An applied card opens its record** (F.33, F.34), the same sheet on *Changes* with nothing at its foot: what changed,
  and under *Before* the words each change replaced, each with *Copy*, over what stands *Now*. The phone that applied
  keeps those words, and lets go of them with the conversation, the roadmap or the account. On another device the record
  says *Now* alone.

## Rules of the room

- **Stock first.** Lists are `List`s; a form in a sheet commits from the bar, but New Step commits with *Create* at its
  foot, in the thumb's reach; questions are `.confirmationDialog`, which on iOS 26 is a small popover anchored
  to its source with no Cancel and no dimming; empty and unavailable states are `ContentUnavailableView`;
  sharing, export and paste are the system's share sheet, `.fileExporter` and `PasteButton`. The one custom part is the
  Graph's `Canvas`.
- **One filled control.** *Complete* on an Up next step page, *Open Roadmap* on a step that opens one, *Create* in New
  Step, the check while words are typed, and *Apply* in the review sheet. Every other button is glass on the canvas,
  `.bordered` on a card, or plain. Destructive is `role: .destructive` in the system red; kind colours sit on symbols and
  discs.
- **The Board shows what can be done now.** Up next is whole; Locked is its five nearest, with a step just made or
  landed listed after them; Done is one line. Nothing folds.
- **A step page** is what everyone reads of the step over one card of the person's own. The name is its first text (the
  bar carries no title until the page scrolls). Under it one line says the kind and what finishing the step unlocks, or
  what it waits for (*Sky · Unlocks Leave the dock*); it unfolds in place into *Requires* and *Opens*, and is folded on
  every visit. A Locked step keeps the steps it waits for in view. Then the description, the shared links and the roadmap
  the step opens. The card holds the note, the person's links, the subtasks and *New Subtask*, with no headers and no
  counts, and says *Only you* only while other people can see the roadmap. Whatever is done rarely, *Reset* and *History*
  among it, is in the … menu.
- **Text is edited where it stands.** A tap on the name, the description or the note puts the keyboard under it; over the
  keyboard stand a cross and a check, and between them, on a new line of the card, the symbols that make it a link or the
  note. Nothing is written before the check. The cross and Back ask *Discard Changes?* only where a description or a note
  would go.
- **Words not yet confirmed are kept on this phone**, on their step, through a call, a closed app and a sign-in, and come
  back in their fields. Where the step changed elsewhere, what was typed stays and the rest follows. Where it was deleted
  elsewhere, the open page stays and says so, and the check brings the step back with the words; words whose page was not
  open wait in *Set Aside*. A link typed in *Details* and left half written waits on the page, under its check.
- **New Step** is a name, a description and one line that says where the step will land. The line unfolds *Kind*,
  *Requires*, *Opens*, *Roadmap* and *Links*, the rows a step's *Details* has. In Details a pick is written at once, and
  each list its rows open stands at the whole height, so that its last row, a copied link's place among them, is in view.
- **Persistence.** Every change is written on the phone first. There is no *Saving…* and no conflict dialog; words the
  phone could not write stay in their field, and the line over the check says so. A change that met one made elsewhere
  is told once, at the foot, its step's row washed meanwhile, and in one footer. A change to a roadmap that was deleted
  elsewhere is set aside and listed in one place, with *Copy* and *Discard*. A limit is refused where the gesture is
  made, in a popover over the control, which stays in sight.
- **No Undo.** The delete of a step, a roadmap or a kind asks once, names what goes with it, says *You can’t undo
  this.* and is written at once. Where words of the step, or of any in the roadmap, were typed and not saved, the
  question says *Your unsaved words go too.* A note emptied and checked asks once too; a subtask or a link goes with its
  swipe, without a question. A completed step is reset, by the same ring or in *Complete*'s place for two seconds, and by *Reset* after
  that. Every other change is taken back by an ordinary edit.
- **Signed out is first class.** Everything works on the phone's copy with no banner. Where signed out and
  signed in differ — Share, Fork, the sign-in question — both are drawn. *Activity* and a step's
  *History* are read from the phone's copy, so they work signed out and with no connection.
- **Words.** iOS says *roadmap*, never *tree*, and *step*, never *node*. Section and field names are the
  web's: *Requires*, *Opens*, *Kind*, *Guide*, *Note*, *History*. Menu items and buttons are
  Title Case; spelling follows the web's strings (*Color*, *Recolor*).

## Colour roles

Roadmap's grounds and inks are the family palette the web names *Tuscany at midday* by day and the family
night after it, under roadmap's own role names. The accent is terracotta; the six kind hues are the web's
kind ramp. They bind to the Roadmap file's *iOS · Roadmap roles* collection in Dark and Light.

| Role | Dark | Light | Use |
|---|---|---|---|
| `roadmap/canvas` | `#0B0B0C` | `#F9F5EB` | screen ground, sheet ground, the Graph canvas |
| `roadmap/card` | `#171719` | `#FFFFFF` | list rows, cards |
| `roadmap/raised` | `#222224` | `#FDFBF6` | fields, the grounds of menus and dialogs, a selected row |
| `roadmap/sunken` | `#050506` | `#F2ECDD` | a well a control sits in, a bordered button on a card |
| `roadmap/line` | `#222224` | `#E5D9C0` | separators, card strokes |
| `roadmap/line-strong` | `#2E2E32` | `#D3C2A0` | a focused field's stroke |
| `roadmap/overlay` | `#030304` at 72 % | `#211B13` at 45 % | the dimming under a large sheet |
| `roadmap/overlay-soft` | `#030304` at 40 % | `#211B13` at 22 % | the dimming under an alert or a medium sheet |
| `roadmap/ink` | `#F2F0EB` | `#211B13` | primary text |
| `roadmap/ink-dim` | `#B4B2AC` | `#6F5F45` | reason lines, subtitles, a Locked step's title, every essential label that is not primary |
| `roadmap/ink-faint` | `#7E7C77` | `#92805F` | non-essential meta only: an unselected selection ring, placeholder text |
| `roadmap/accent` | `#D08A5E` | `#9D5330` | tint: links, selection, the primary fill |
| `roadmap/accent-soft` | `#D08A5E` at 20 % | `#9D5330` at 12 % | an arrived or new row's one-time wash, and the row of a step the foot tells of |
| `roadmap/on-accent` | `#1B1408` | `#FFFFFF` | text and symbols on the accent fill |
| `roadmap/act` | `#9D5330` | `#9D5330` | the Complete swipe action's fill |
| `roadmap/on-act` | `#FFFFFF` | `#FFFFFF` | the symbol on a swipe action |
| `roadmap/kind-build` | `#D98B5F` | `#BC6C42` | the Build kind (terracotta): row symbol, graph disc |
| `roadmap/kind-learn` | `#9DAF5C` | `#7D8C43` | the Learn kind (olive) |
| `roadmap/kind-milestone` | `#D9AE45` | `#A17822` | the Milestone kind (gold) |
| `roadmap/kind-brick` | `#C86B50` | `#A84E35` | the Brick hue |
| `roadmap/kind-sky` | `#7BA6B8` | `#5F8494` | the Sky hue |
| `roadmap/kind-plum` | `#B06FA6` | `#8D4F83` | the Plum hue |
| `roadmap/connector` | `#2E2E32` | `#D3C2A0` | a Graph connector from an unfinished step |
| `roadmap/connector-lit` | `#7E7C77` | `#9C6B44` | a Graph connector from a completed step |
| `roadmap/locked-build-fill` | `#3F2A1D` | `#ECD7C6` | a Locked Build disc on the Graph: its fill |
| `roadmap/locked-build-ring` | `#5F3B26` | `#DFBBA4` | a Locked Build disc on the Graph: its ring |
| `roadmap/locked-build-glyph` | `#74462C` | `#D7AA8E` | a Locked Build disc on the Graph: its dot |
| `roadmap/locked-learn-fill` | `#31311D` | `#DEDEC6` | a Locked Learn disc on the Graph: its fill |
| `roadmap/locked-learn-ring` | `#454827` | `#C5C9A4` | a Locked Learn disc on the Graph: its ring |
| `roadmap/locked-learn-glyph` | `#51572D` | `#B5BB8F` | a Locked Learn disc on the Graph: its dot |
| `roadmap/locked-milestone-fill` | `#413318` | `#EDE0C2` | a Locked Milestone disc on the Graph: its fill |
| `roadmap/locked-milestone-ring` | `#634D1E` | `#E3CE9C` | a Locked Milestone disc on the Graph: its ring |
| `roadmap/locked-milestone-glyph` | `#785D22` | `#DCC184` | a Locked Milestone disc on the Graph: its dot |
| `roadmap/locked-brick-fill` | `#3B231A` | `#E7D0C3` | a Locked Brick disc on the Graph: its fill |
| `roadmap/locked-brick-ring` | `#572E21` | `#D7AF9F` | a Locked Brick disc on the Graph: its ring |
| `roadmap/locked-brick-glyph` | `#693525` | `#CC9987` | a Locked Brick disc on the Graph: its dot |
| `roadmap/locked-sky-fill` | `#2B2F2F` | `#D7DCD8` | a Locked Sky disc on the Graph: its fill |
| `roadmap/locked-sky-ring` | `#384549` | `#B8C6C6` | a Locked Sky disc on the Graph: its ring |
| `roadmap/locked-sky-glyph` | `#41535A` | `#A4B7BB` | a Locked Sky disc on the Graph: its dot |
| `roadmap/locked-plum-fill` | `#35232B` | `#E1D0D4` | a Locked Plum disc on the Graph: its fill |
| `roadmap/locked-plum-ring` | `#4B2F41` | `#CCAFBF` | a Locked Plum disc on the Graph: its ring |
| `roadmap/locked-plum-glyph` | `#5A3650` | `#BE9AB2` | a Locked Plum disc on the Graph: its dot |

A Locked step's disc on the Graph takes its kind's locked tier — `roadmap/locked-<kind>-fill`, `-ring` and
`-glyph`, the eighteen roles above, whose values are the web's `locked/<hue>-*`. Destructive labels are the system
red (`#FF453A` dark, `#FF3B30` light), which the system supplies; brick is a kind, never a warning.

As text, the light accent `#9D5330` measures 5.19:1 on `roadmap/canvas`, 5.65:1 on `roadmap/card` and
5.47:1 on `roadmap/raised`; the dark `#D08A5E` measures 7.01:1, 6.38:1 and 5.66:1; `on-accent` on the
accent is 6.50:1 dark and 5.65:1 light, and white on `roadmap/act` is 5.65:1. Kind colours are never
text. As symbols they clear 3:1 on the card: light 3.68:1 (learn) to 5.87:1 (plum), dark 4.83:1 (plum)
to 8.60:1 (milestone). The light milestone is gold 600 (`#A17822`), not the web's 500, which measures
2.69:1 on white.

## Where iOS differs from the web

- **Groups are sections of one List**, Up next first, not one column at a time; Locked shows its five nearest, and
  Done is a list of its own, where the web shows twelve and *Show all N*.
- **The kind rail is the row's leading symbol**, tinted by kind: a ring for Up next, a lock for Locked, a
  check for Done.
- **Coach is the roadmap's AI**, and is asked from the foot of the open screen.
- **Renaming and deleting a roadmap, and managing kinds, are on the phone**; the web's phone has none of the three.
- **Nothing has *Undo*.** The web holds a step's delete for nine seconds and gives its other acts six; iOS asks before
  a delete and says it is final.
- **A step has no form.** Its words are edited on its page and its place in Details, where the web has one editor.
- **Kind is a menu** of the six hues, the named kinds first, with *Edit Kinds…* last, and Kinds is a page of Roadmap
  Details.
- **Pickers have no Apply**: a tap is the choice.
- **Sync speaks only when it must.** No *Saved on this device* line, no refusal card, no *Changed
  elsewhere*.
- **A shared link opens in a full-screen cover** with its own close button, on the Graph, so another
  person's roadmap never enters the room's own stack. The cover shows no guide.
- **The public gallery is the web's alone.** The room shows a person's own roadmaps and the links shared
  with them; All Roadmaps lists the person's own and nothing more. App Review asks an app that shows what
  people publish to offer report and block, which no surface has, so the owner kept the first release to
  these ([Roadmap on iOS](../../foundation/roadmap-ios.md) R-16, 2026-12-12). Share's *Public link* still
  makes a roadmap public, and it can appear in the web's gallery.
- **Reset, Detach and Fork ask nothing**; an ordinary act takes each back. Only a delete and words about to go ask.
- **The Graph** is for looking and choosing: a tap selects, the foot's bar opens the step. Structure is
  edited in a step's Details. At every size it draws the web's picture.
- **Left out**, each with its reason on the page's section 13: ceremonies, presence, editing on the
  canvas, keyboard shortcuts and iPad, widgets and App Intents, the weekly reminder switch and the
  all-roadmaps export (both in You), the web demo, a reader's Activity, an author's note on the cover,
  creating a subtree.

## Kept exactly

Derived groups, never dragged. *N to go*; *Unlocks X* only for steps that this completion alone opens. Roadmap Order
(fewest to go, then most unlocks) and Created newest or oldest; Done newest completed first. A full swipe never
commits. No Complete on a Locked step, and none on a step that opens a roadmap. Subtasks never complete a step. Kind
names travel with colour; a kind filter never moves progress. At most six kinds, one per hue; a worn hue cannot be
taken and a worn kind cannot be removed. A roadmap keeps one starting step. The nested rule lines, the guide's 5,000
characters with its counter from 4,500, and the fork sentence are the web's. The iPhone offers no quests (Roadmap on
iOS R-13). Owners land on the Board, readers on the Graph.
