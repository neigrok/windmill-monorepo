# Roadmap Coach in the browser

How a Coach turn runs on the web's roadmap room and what the page's Coach offers a screen. The spec is
[Roadmap Coach](../../../../../docs/foundation/roadmap-coach.md); the engine a turn runs on is
[platform/agent](../../../platform/agent/README.md) and its AI client [platform/ai](../../../platform/ai/README.md).

Every room but the demo's has Coach, signed in and signed out: `SkillTreeView` composes it for an owner, and for a reader
with its reads alone.

| File | What it holds |
|---|---|
| `profile.js` | `RoadmapProfile`: catalog roadmap/1 and the contract's words as the engine's profile, by seat, scope and whether the person may write; the earlier conversation and the setting put into words |
| `roomStanding.js` | `roomStanding(reading, { held, heldIn, marks })`: the standing roadmap (D-2) from a reading of the device's copy |
| `toolHost.js` | `RoadmapToolHost`: one turn's abilities over the standing roadmap, its writes through the room's doors |
| `turnHost.js` | `RoadmapTurnHost`, the engine's host over roadmap's records; `SeatRecords`, the person's records under one seat; `CoachWrite`, one direct write with its Undo |
| `roadmapCoach.js` | `RoadmapCoach`, the page's one Coach, and `roadmapCoachOf(engine)` |
| `turnTelemetry.js` | `RoadmapTurnTelemetry`: the turn's events and failures ([observability](../../../../OBSERVABILITY.md)) |
| `receiptLine.js`, `changeLine.js` | a receipt's and a proposal's words, made from their facts, and what the room's band says of an Undo |
| `useRoomCoach.js`, `RoomCoach.jsx` | Coach in the room: the room handed to the page's Coach, its doors, the frame the window gives it (the docked panel, the bottom sheet, the phone's page) kept in step with the page's address, and the Undo of a turn's direct writes in the room's band; and the mount that draws it ([the room's architecture](../ARCHITECTURE.md#roadmap-coach-in-the-room)) |
| `Conversation.jsx`, `WhatCoachRead.jsx`, `History.jsx`, `coach.css` | the conversation with its composer and notices, each block of an answer a bubble in the roadmap's Markdown (`markdown/Markdown.jsx`), the line of what Coach read and its list, and History |
| `coachAddress.js` | the phone page's address on its room's: `#/app/<treeId>/coach` |
| `proposal/` | a proposal in the room: `useRoomProposals`, which fills the conversation's slot with the card, holds the review and runs the person's decisions as the domain's acts; and its parts, the card, the list of changes, Preview's review bar and the review sheet ([the room's architecture](../ARCHITECTURE.md#roadmap-coachs-proposals)) |

## The page's Coach

`roadmapCoachOf(engine)` answers the one `RoadmapCoach` of the page for the engine the page draws
(`useSyncReplica('roadmap').engine`, an account's or the browser's own signed out). It is bound to no screen: a turn goes on while
the person moves between the Board, the Graph, a step and the Coach page. Its AI transport is told the seat that asks,
the engine's `bound` or `anon`, so a signed-out page's pass request sends no cookie, and presents the page's one
installation credential (`installationOf(API_BASE)`, `platform/ai/installation.js`), which a signed-out seat asks its
pass on. Before it, a question asks the page's store of the AI services' answers (`pageAiServices(API_BASE)`,
[`platform/ai-services`](../../../platform/ai-services/README.md)) whether Coach is on: where it is not, once no refusal of
the question's own stands, the shell's ask opens, and nothing is kept or sent, the installation's issue included, until
the person turns Coach on, when the same question goes on. *Not now* returns null with the question still in the field. A
test gives `roadmapCoachOf(engine, { installation, aiServices })` others.

The room calls `coach.settleApplying()` as it mounts on a seat, which settles a row found `applying` (`SettleApplying`,
§7: its Apply landed in a tab that closed since). A screen subscribes with
`useSyncExternalStore(coach.listen, coach.getSnapshot)` and calls `coach.start()` once for each seat it sees
(`snapshot.seat`): start reads back or ends the turns a closed tab left, sweeps the pictures no message names from a copy
caught up with its log (`SweepPictures`) and reads
the allowance; each minute after it settles the turns a tab has left by closing since, and ends a turn no write has
reached for thirty minutes of server time.

### The room hands itself over

A turn about one roadmap reads and writes through the room open on it, so the room hands itself over while it is
mounted and takes itself back as it leaves or any of these changes:

```js
useEffect(() => coach.enterRoom({
  treeId,                                   // the roadmap the room shows
  owner,                                    // whether the person may write it here (SkillTreeView's `owner`)
  reading: room.replicaRef.current,         // the room's reading of the device's copy (`ReplicaReading`)
  session: () => room.sessionRef.current,   // the room's session, null until it can take a write
  held: () => boardHeld?.ids ?? [],         // the steps under the Board's held delete
  marks: () => (owner ? null : { completed, completedAt }),   // a reader's marks as the room shows them
  activity: emit,                           // the room's Activity (`useActivity().emit`)
}), [/* each value above */]);
```

`enterRoom` returns the function that takes the room back. A turn reads the room open on its roadmap at each call, its
reading, `session()`, `held()`, `marks()` and `owner` as they stand then, so the effect may run again mid-turn: a room
that takes itself back and hands itself over in the same task never left. `held` matters: the Board writes its delete
only when its nine-second hold ends, so until then the copy still draws the step, and Coach must not read it. A
conversation about all roadmaps leaves the held steps of the room open beneath it out too.

With no room open on a conversation's roadmap a question about it is refused (`fault: 'no-room'`). When the room open on
a running turn's roadmap leaves, the turn is stopped: it ends `stopped`, keeping its words so far, `stopping` is true
meanwhile, and a call the gate had already admitted is refused `roadmap-not-ready` and writes nothing. A conversation
about all roadmaps needs no room, reads the device's copy of every roadmap itself, and goes on when a room leaves. A
write's Undo stays offered (`snapshot.writes`) while the session that took the write is open, whatever room hands itself
over meanwhile, and goes once that session has closed.

### Methods

| Method | What it does |
|---|---|
| `start()` | Starts Coach for the seat in hand; a second call for the same seat does nothing |
| `settleApplying()` | Settles every row found `applying` under the seat in hand, its proposal `applied`; a failure the store reports `roadmap-coach-apply` |
| `marking()` | The mark the running turn writes now, the input of its `set_progress` call (`{ treeId, nodeId, status }`), else `null`: the room leaves that mark out of what it says of marks arriving |
| `send({ question, picture?, thread? \| about? })` | Asks. `thread` (an `Id` of `CoachThread`) continues a conversation; `about: { treeId, stepId? }` starts one, `treeId: null` for all roadmaps. Answers the turn `{ thread, person, coach }` (ids) once the engine holds it, or `null` with the reason in the snapshot and the question kept. The question is the seat's it was asked under: where that seat has left before the turn could open, nothing is opened or sent, and the snapshot of the seat that came says nothing of it |
| `stop()` | Stop: the turn ends `stopped` before its next round or call; the round in flight is read to its end |
| `setDraft(text)` | The field's words, which `snapshot.draft` holds and nothing else keeps |
| `undo(write)` | The room's Undo of one direct write: `undone`, `skipped` (a later write stood in its way) or `unavailable` (the session that took it no longer holds it); an `undone` write records its receipt's fate, so the receipt reads *Undone* on every device. Signed in it answers once the server has settled the Undo; signed out, where the copy sends nothing until a sign-in adds its work, as the device draws it, though the server may still skip it then. Asked while its turn still answers, the write is taken back at once and its fate is recorded as the turn ends, once the receipt is on its message; a turn that ends with no end written records none. A write the page offers no more, one already asked among them, answers `null` and asks nothing |
| `release(write)` | The band of a write left with its Undo unasked |
| `deleteConversation(thread)` | History's delete, held nine seconds: `{ kind: 'deleted', undo }` with `undo()` answering whether it brought the conversation back, `{ kind: 'answering' }` where a turn of this browser still writes it, on this page or in another tab, `{ kind: 'gone' }`. A delete the store fails reports `roadmap-coach-turn` and throws |
| `records()` | The person's records under the seat the page draws: `read(scope, body)`, `act(action)`, `undo(handle)`, `cancelHeld(gestureId)`. Every act lands only while that seat stands and throws `HostUnavailable` once it has changed |
| `drawn(body)` | `body` read over the person's account records as the device draws them now; `null` while the seat changes under the page, where `records().read` throws |
| `seatWillChange()` | Ends the turn running here `interrupted`; the shell's hooks call it |
| `prepareCoachPicture(file)` (module export) | A chosen file as `send`'s `picture`, `{ original, model }` within gym's bounds; throws `PictureRefused` for a file that is no picture the browser reads |

### The snapshot

| Field | Holds |
|---|---|
| `seat` | The engine's binding the page draws. When it changes, everything below is the new seat's and Coach wants `start()` again |
| `draft` | The field's words |
| `turn` | The turn running on this page, `{ thread, person, coach }`, or `null` |
| `stopping` | Stop was pressed, or the room open on the turn's roadmap left, and the round in flight is being read to its end |
| `calling` | The ability the running turn runs now, by its catalog name, from the moment a call begins until the turn's end; null before its first call. The field's step line reads it (`Conversation.jsx`) |
| `live` | `{ message, text }`: the running answer's words at every delta, ahead of its record, which takes them at most once a second |
| `refusal` | Why the last question could not go, a `TurnRefusal` (`platform/agent/access.js`): `{ state, period?, resetsAt? }` |
| `fault` | A fault of this browser's: see below |
| `withdrawn` | What a turn taken back before it began gives the field: `{ question, picture, thread, about }`, `thread` null where its new conversation went with it |
| `allowance` | The allowance as the AI service last answered it. Screens show its state, never an amount |
| `writes` | This page's direct writes whose Undo the room still holds, each a `CoachWrite`: `{ message, index, facts, receipt, tools }`. `facts` is the receipt as its message records it (`receiptLine(write.facts.json)` is its line) |

`refusal.state`, the words gym's Coach says with "log" read as "roadmap":

| State | Means |
|---|---|
| `offline` | No connection: nothing was opened, or the turn was taken back; the question is in the field |
| `busy` | A turn already answers on this page, or in this conversation in another tab; or the AI service is busy |
| `too-long` | The question passes 8,000 bytes |
| `allowance` | The AI allowance is used up; `resetsAt` is the day it returns |
| `capacity` | The shared free capacity is used up for the `period` (`day` or `month`); `resetsAt` where the service said |
| `sign-in` | The seat must sign in (a signed-out browser with no installation credential among the ways) |
| `update` | This build may no longer ask |
| `off` | This server has no Coach |
| `did-not-answer` | The service did not answer and the turn was taken back to the field. A turn that began and ended `failed` so leaves no refusal: its message says it |

`off`, `update` and `sign-in` are the seat's own and stand; the others answer one question and go with the next. A
standing refusal heals at the next question: `send` reads the allowance again first, and goes on where it now reads open.
An allowance read never replaces a refusal that answered one question: that one stays as shown until the next.

`fault`:

| Fault | Means |
|---|---|
| `no-room` | No room is open on the conversation's roadmap; bring that roadmap up, then ask |
| `gone` | The conversation is no longer on this device; start a new one |
| `unsaved` | The store did not take the question, or the domain refused it (blank with no picture, a text it cannot store) |
| `no-answer` | The turn's host failed; the engine reported it once as `agent-host` |

A question that could not be asked is told as `roadmap_coach_ask_refused`; the screens tell `roadmap_coach_opened` and the
picture events, and `proposal/useRoomProposals.jsx` the proposal's.

## Reading a conversation and History

Coach's records are the person's, in `self/roadmap`. A screen reads them from the device's copy and reads again when
the scope changes (`useSyncRecords(RoadmapScopes.account)`):

```js
const conversation = coach.drawn((read) => Conversation.read(read, thread));
const history = coach.drawn((read) => CoachHistory.read(read, treeId));
const answering = coach.drawn(turnsStillWritten);
```

- `Conversation.read` (`domain/conversation.js`) answers `null` for a conversation the device does not draw, else
  `{ thread, messages, fates, proposals }`: the messages in the order they were said; each Coach message's `state`
  (`running`, then `completed`, `declined`, `failed`, `stopped` or `interrupted`), `truncated`, `refusal`, `calls` and
  `receipts` (facts, null until its turn ended); each receipt's fate; each proposal in the state the device shows it in.
  A running message that `snapshot.turn` names draws `snapshot.live.text`.
- `CoachHistory.read` (`domain/turnRecords.js`) answers `{ current, other }`, the roadmap's conversations first.
- `turnsStillWritten` (`domain/turnRecords.js`) answers the turns this browser still writes; a conversation that holds
  one is answering, in every tab. A `running` message it does not hold is answering on another device.
- A message's picture is `CoachPictureRow.decode(id, read.device(CoachPicture.rowKey(id)))`, null on any device but the
  one that sent it; `pictureSource({ mediaType: row.mediaType, data: row.original })` (`platform/agent/pictures.js`)
  draws it.

A proposal's Apply, Reject and review, and the Undo of an Apply, are the domain's acts (`domain/apply.js`) run on
`coach.records()` by `proposal/useRoomProposals.jsx`: `records.act(new ApplyProposal(id))`, and
`records.undo(receipt.undo)` for the Undo of the act an Apply's receipt names. No tool and no turn applies or rejects a
proposal.

## What a turn does

`send` admits the question (a turn already running, a standing refusal, its bytes, the connection), then, under one
browser lock, opens its records in one act (`OpenTurn`, with the picture's row), refused `busy` while a turn this browser
still writes answers in the conversation. The engine then runs the turn through `RoadmapTurnHost`:

- **Open.** The setting is one line (`RoadmapToolHost.setting`): the roadmap the conversation is about, whether it is the
  person's, and the step it started from. Nothing else of a roadmap is told: the model reads what the question needs. The
  earlier conversation is its last 24 turns within 24,000 bytes; the picture's model copy is handed over.
- **The gate.** Shape is the ability's schema. Owner: in a conversation about a roadmap the person may not write, as
  the room open on it says at that call, an ability that writes or proposes is `not-owner`. Scope: a direct write naming
  another of the person's roadmaps is `out-of-scope`. A reader is offered the reads alone, a conversation about all
  roadmaps the reads, `list_trees` and the proposal, so the engine refuses anything else `not-offered` first. Every
  ability that is not a read counts toward the turn's six writes, the proposal among them.
- **A call** runs on the device's copy: a read answers from the standing roadmap, a direct write goes through the
  session of the room open on the roadmap then, as the person's own, and `propose_roadmap_change` mints a pending
  `coachProposal` naming the turn's message, once a roadmap in a turn. No ability calls the backend. Before a call's
  own task begins the turn must still be its writer's: one whose mark a sign-out begun in another tab has let go of
  ends there, writing nothing.
- **The record.** A round's mark and text are one act; the text is written at most once a second; the end writes the
  state, the text, the code and the facts of the turn's calls and receipts in one act that clears the mark. Every act
  runs under the seat the turn opened on. `calls` holds each call in order, one the gate refused among
  them with its code as `outcome`, and a read's `fresh`, the steps it answered that the turn had not read before; a call for an ability the conversation is not offered is recorded as `unoffered`,
  since the engine hands the host no such call. A receipt's `fields` are the fields whose value the write changed.

Before a seat changes, `sync.signOutBegins` and `sync.seatWillChange` (`routes.js`) end the running
turn `interrupted`, and `sync.signOutForgets` names the marks and the pictures a finished sign-out takes. Each first
reads only the keys of roadmap's device rows, and loads this folder's code only where a turn's mark or a picture stands
there, so a browser that never asked Coach loads none of it as its seat changes.

## Playing a turn in a test

No test calls the AI service. `web/test/platform/agent/playedAi.js` gives `playedAi(rounds, { result, allowance })`,
`ended(stop, parts)` and `okAllowance`. `test/products/roadmap/coach/coachRig.js` gives the rest, on a real browser engine
against roadmap's reference server (`Harness`): `sailing(t)` plants a synced roadmap, `openRoom(t, a, treeId)` opens the
room as it hands itself to Coach, `coachOver(a, ai, options)` builds the page's Coach with what it tells and reports
kept, and `browserLocks()` plays Web Locks across tabs (`tab(name)` is one tab's runtime, `kill(name)` that tab closing).
The tests beside it are the worked examples:

```js
const { a, tree, steps } = await sailing(t);
const ai = playedAi([
  async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]),
  async ({ onText }) => { await onText('Marked.'); return ended('completed', [{ text: 'Marked.' }]); },
]);
const { coach, told } = coachOver(a, ai);
coach.enterRoom(await openRoom(t, a, tree));
const turn = await coach.send({ question: 'Mark it done', about: { treeId: tree } });
await settle(coach);
```

Coach's opening lock must be a real one wherever a test calls `start()`: the rig's is, and a runtime that grants every
lock at once lets two passes read the same turn back.

A round is a function of the engine's request (`request.tools`, `request.messages`, `pictures`); the answer's text is
what `onText` streams, never the `ended` message's parts.

A browser test opens the room on `test/products/roadmap/coach/coachRoomHost.js`, whose Vite plugin swaps
`/platform/ai/client.js` for a played client. `room.ownersRoom(t, DESK)`
opens the owner's room on a fresh server, the roadmap planted, in a context of the test's (`DESK` and `PHONE` are its
windows); `play(page, ...rounds)` gives the played service its next rounds, `ask(page, question)` asks in Coach's field,
`log(page)` reads the conversation, `settled(page)` waits for the turn the page runs to end and `told(page, prefix)` reads
the events the page told.
