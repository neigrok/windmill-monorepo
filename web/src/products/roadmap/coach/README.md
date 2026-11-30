# Roadmap Coach in the browser

How a Coach turn runs on the web's roadmap room and what the page's Coach offers a screen. The spec is
[Roadmap Coach](../../../../../docs/foundation/roadmap-coach.md); the engine a turn runs on is
[platform/agent](../../../platform/agent/README.md) and its AI client [platform/ai](../../../platform/ai/README.md).

Coach stands behind `COACH_ON` (`coachSwitch.js`): the room reads the device's copy (`replicaRoom.js`) and either the
build sets `VITE_ROADMAP_COACH=on` or this browser's `localStorage['windmill:roadmap-coach']` is `on`. Everything of
Coach a person could see or reach branches on it where the room is composed. A browser test pins the module in its Vite
plugin, as tests pin `replicaRoom.js`.

| File | What it holds |
|---|---|
| `coachSwitch.js` | `COACH_ON` |
| `profile.js` | `RoadmapProfile`: catalog roadmap/1 and the contract's words as the engine's profile, by seat, scope and whether the person may write; the earlier conversation and the context put into words |
| `roomStanding.js` | `roomStanding(reading, { held, heldIn, marks })`: the standing roadmap (D-2) from a reading of the device's copy |
| `toolHost.js` | `RoadmapToolHost`: one turn's abilities over the standing roadmap, its writes through the room's doors |
| `turnHost.js` | `RoadmapTurnHost`, the engine's host over roadmap's records; `SeatRecords`, the person's records under one seat; `CoachWrite`, one direct write with its Undo |
| `roadmapCoach.js` | `RoadmapCoach`, the page's one Coach, and `roadmapCoachOf(engine)` |
| `turnTelemetry.js` | `RoadmapTurnTelemetry`: the turn's events and failures ([observability](../../../../OBSERVABILITY.md)) |
| `receiptLine.js`, `changeLine.js` | a receipt's and a proposal's words, made from their facts |
| `useRoomCoach.js`, `RoomCoach.jsx` | Coach in the room: the room handed to the page's Coach, its doors, the frame the window gives it (the docked panel, the bottom sheet, the phone's page) and a direct write's Undo in the room's band; and the mount that draws it ([the room's architecture](../ARCHITECTURE.md#roadmap-coach-in-the-room)) |
| `Conversation.jsx`, `Answer.jsx`, `WhatCoachRead.jsx`, `History.jsx`, `coach.css` | the conversation with its composer and notices, an answer's Markdown, the line of what Coach read and its list, and History |
| `coachAddress.js` | the phone page's address on its room's: `#/app/<treeId>/coach` |
| `proposal/` | a proposal's card, its list of changes, Preview's review bar and the review sheet, as parts |

## The page's Coach

`roadmapCoachOf(engine)` answers the one `RoadmapCoach` of the page for the shell's sync engine
(`useSyncEngine()`). It is bound to no screen: a turn goes on while the person moves between the Board, the Graph, a step
and the Coach page. Its AI transport is told the seat that asks, the engine's `bound` or `anon`, so a signed-out page's
pass request sends no cookie. `roadmapCoachOf(engine, { installation })` takes the browser's installation credential,
which a signed-out seat asks its pass on; with none, a signed-out turn ends in the `sign-in` state.

A screen subscribes with `useSyncExternalStore(coach.listen, coach.getSnapshot)` and calls `coach.start()` once for each
seat it sees (`snapshot.seat`): start reads back or ends the turns a closed tab left, sweeps the pictures no message
names, reads the allowance, and each minute ends a turn no write has reached for thirty minutes of server time.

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

`enterRoom` returns the function that takes the room back. `session`, `held` and `marks` are read as a turn needs them.
With no room open on a conversation's roadmap a question about it is refused (`fault: 'no-room'`); a conversation about
all roadmaps needs no room and reads the device's copy of every roadmap itself. `held` matters: the Board writes its
delete only when its nine-second hold ends, so until then the copy still draws the step, and Coach must not read it. A
conversation about all roadmaps leaves the held steps of the room open beneath it out too.

### Methods

| Method | What it does |
|---|---|
| `start()` | Starts Coach for the seat in hand; a second call for the same seat does nothing |
| `send({ question, picture?, thread? \| about? })` | Asks. `thread` (an `Id` of `CoachThread`) continues a conversation; `about: { treeId, stepId? }` starts one, `treeId: null` for all roadmaps. Answers the turn `{ thread, person, coach }` (ids) once the engine holds it, or `null` with the reason in the snapshot and the question kept |
| `stop()` | Stop: the turn ends `stopped` before its next round or call; the round in flight is read to its end |
| `draft()`, `setDraft(text)` | The field's words, kept in memory by seat and nowhere else |
| `forget(kind)` | Clears `refusal`, `fault` or `withdrawn` once the screen has shown it |
| `undo(write)` | The room's Undo of one direct write: `undone`, `skipped` (a later write stood in its way) or `unavailable` (the room no longer holds it); an `undone` write records its receipt's fate, so the receipt reads *Undone* on every device. A write the page offers no more, one already asked among them, answers `null` and asks nothing |
| `release(write)` | The band of a write left with its Undo unasked |
| `deleteConversation(thread)` | History's delete, held nine seconds: `{ kind: 'deleted', undo }` with `undo()` answering whether it brought the conversation back, `{ kind: 'answering' }` where its turn runs on this page, `{ kind: 'gone' }` |
| `records()` | The person's records under the seat the page draws: `read(scope, body)`, `act(action)`, `undo(handle)`, `cancelHeld(gestureId)`. Every act lands only while that seat stands and throws `HostUnavailable` once it has changed |
| `seatWillChange()` | Ends the turn running here `interrupted`; the shell's hooks call it |
| `prepareCoachPicture(file)` (module export) | A chosen file as `send`'s `picture`, `{ original, model }` within gym's bounds; throws `PictureRefused` for a file that is no picture the browser reads |

### The snapshot

| Field | Holds |
|---|---|
| `seat` | The engine's binding the page draws. When it changes, everything below is the new seat's and Coach wants `start()` again |
| `draft` | The field's words |
| `turn` | The turn running on this page, `{ thread, person, coach }`, or `null` |
| `stopping` | Stop was pressed and the round in flight is being read to its end |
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

`off`, `update` and `sign-in` stand until the seat changes; the others answer one question and go with the next.

`fault`:

| Fault | Means |
|---|---|
| `no-room` | No room is open on the conversation's roadmap; bring that roadmap up, then ask |
| `gone` | The conversation is no longer on this device; start a new one |
| `unsaved` | The store did not take the question, or the domain refused it (blank with no picture, a text it cannot store) |
| `account-changing` | The seat changed as the question was opened |
| `no-answer` | The turn's host failed; the engine reported it once as `agent-host` |

A question that could not be asked is told as `roadmap_coach_ask_refused`; the screens tell `roadmap_coach_opened`, the
picture events and the proposal events themselves.

## Reading a conversation and History

Coach's records are the person's, in `self/roadmap`. A screen reads them from the device's copy and reads again when
the scope changes (`useSyncRecords(RoadmapScopes.account)`):

```js
const records = coach.records();
const conversation = records.read(RoadmapScopes.account, (read) => Conversation.read(read, thread));
const history = records.read(RoadmapScopes.account, (read) => CoachHistory.read(read, treeId));
const answering = records.read(RoadmapScopes.account, turnsStillWritten);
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
`coach.records()`: `records.act(new ApplyProposal(id))`, and `records.undo(receipt.undo)` for the Undo of the act an
Apply's receipt names. No tool and no turn applies or rejects a proposal.

## What a turn does

`send` admits the question (a turn already running, a standing refusal, its bytes, the connection), then, under one
browser lock, opens its records in one act (`OpenTurn`, with the picture's row), refused `busy` while a turn this browser
still writes answers in the conversation. The engine then runs the turn through `RoadmapTurnHost`:

- **Open.** The context is read over the standing roadmap (`RoadmapToolHost.context`) and recorded as the turn's first
  call; the earlier conversation is its last 24 turns within 24,000 bytes; the picture's model copy is handed over.
- **The gate.** Shape is the ability's schema. Owner: in a conversation about a roadmap the person may not write, an
  ability that writes or proposes is `not-owner`. Scope: a direct write naming another of the person's roadmaps is
  `out-of-scope`. A reader is offered the reads alone, a conversation about all roadmaps the reads, `list_trees` and the
  proposal, so the engine refuses anything else `not-offered` first.
- **A call** runs on the device's copy: a read answers from the standing roadmap, a direct write goes through the
  room's session as the person's own, and `propose_roadmap_change` mints a pending `coachProposal` naming the turn's
  message, once a roadmap in a turn. No ability calls the backend.
- **The record.** A round's mark and text are one act; the text is written at most once a second; the end writes the
  state, the text, the code and the facts of the turn's calls and receipts in one act that clears the mark. Every act
  runs under the seat the turn opened on.

Before a seat changes, `sync.signOutBegins` and `sync.seatWillChange` (`routes.js`, where `COACH_ON`) end the running
turn `interrupted`, and `sync.signOutForgets` names the marks and the pictures a finished sign-out takes.

## Playing a turn in a test

No test calls the AI service. `web/test/platform/agent/playedAi.js` gives `playedAi(rounds, { result, allowance })`,
`ended(stop, parts)`, `okAllowance` and `runtime()`; `test/products/roadmap/coach/roadmapCoach.test.js` is the worked
example, on a real browser engine against roadmap's reference server (`Harness`):

```js
const ai = playedAi([
  async () => ended('tool_calls', [{ toolCall: { id: 'c1', name: 'set_progress', input: { treeId, nodeId, status: 'complete' } } }]),
  async ({ onText }) => { await onText('Marked.'); return ended('completed', [{ text: 'Marked.' }]); },
]);
const coach = new RoadmapCoach({ engine, ai, runtime: runtime(), profile, telemetry, online: () => true, now: () => 0, textEvery: 0, timers });
coach.enterRoom({ treeId, owner: true, reading, session: () => session, held: () => [], marks: () => null, activity });
const turn = await coach.send({ question: 'Mark it done', about: { treeId } });
while (coach.running) await coach.running.done;
```

A round is a function of the engine's request (`request.tools`, `request.messages`, `pictures`); the answer's text is
what `onText` streams, never the `ended` message's parts. In a browser test, swap `/platform/ai/client.js` for a played
client in the Vite plugin, as `test/products/gym/coach/coachDuringWorkout.browser.test.js` does, and pin `coachSwitch.js`.
