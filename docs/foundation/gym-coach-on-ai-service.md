# Gym Coach on the AI service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and roadmap nodes can cite
them.

## §0 Status and scope

**Status:** Specified, and approved by the owner on 2026-11-15. Of what it changes, the words of §3 and the `catalog/3` file are written, and the server is on `catalog/3` alone: MCP lists its schemas, and the server executor claims `abilities-3/`. The web's Coach records and replica executor (`web/src/products/gym/domain/coach/`) are written, and the web's room runs its turn in the browser on them (`web/src/products/gym/coach/`); the server's web Coach is no longer called from the web. Android's Coach runs on the device: its turn on the Kotlin engine with gym's host and profile (`apps/android/gym/.../coach/turn/`), its executor on `catalog/3` claiming `abilities-3/`. The iPhone's Coach runs on the device too: its turn on the Swift engine (`apps/ios/Agent`) with gym's host and profile (`apps/ios/App/Sources/Gym/Coach/Turn/`), its executor on `catalog/3` claiming `abilities-3/`. The server's Coach is closed and deleted (§8, §9): the web's server Coach, the phones' turn wire and
anonymous onboarding answer 410 `client-update-required`, and their code and tables are gone. The server keeps the
catalog, its executor for MCP, the records and the proposal doors (§7). This document says how gym Coach's turn moves
onto the device on all three surfaces, with each model round made by the
[AI service](ai-service.md). The build order lives in the Gym Coach roadmap tree, which the dogfood
tree (`t_9362d9bc883e0a1e`) opens from the node `gym-coach-on-ai-service`.

**Scope:** Gym's profile for the [Coach engine](coach-engine.md); what changes on the iPhone, on
Android and on the web; what the backend still does for Coach; the cutover; and what retires.

**Out of scope:** The engine, the AI client and the pass door, which the Coach engine document
holds. The screens: a screen is built only from a board the owner has marked ready, and the web's
Coach has no board for most of what §5 changes. Journal's AI (Talk, Echoes) and roadmap's, which
move apart. Funding a grant from a paid period (AI service I-7). The gym tools an outside assistant
reaches over MCP, which stay on the server.

**Depends on:** the Coach engine, and through it the AI service's text door.

## §1 What moves

| | Before | After |
|---|---|---|
| The loop, the gate, the prompt, the tool list | the server, for every surface | the device, on every surface |
| A model round | the backend's Anthropic client | one call to the AI service's text door |
| What a round may cost | the backend's ledger | the AI service's ledger |
| Abilities on a phone | the phone's replica | unchanged |
| Abilities on the web | the server, against Postgres | the browser's replica |
| The shares | the server, inside a turn | the device calls the door the Share sheet calls |
| Conversations on a phone | `thread` and `message` records | unchanged |
| Conversations on the web | the server's own tables | `thread` and `message` records |
| A picture on the web | uploaded and stored by the server | kept in the browser, as a phone keeps one |
| A picture on its way to the model | sent to the backend with the turn | uploaded once to the AI service, which holds it in memory for the turn |
| The catalog | `catalog/2` | `catalog/3`, written to the provider's strict mode, on every door |
| The words the model reads | files in the contract, which the backend embeds and Android and the web carry | the same files, which every app ships |

What does not move: what each ability does, the executors on the phones, proposals and their
Apply, the records and their merge rules, installation identity, and every board the phones are
built from.

## §2 Principles

These replace principles 3, 4 and 5 of [phone-hosted Coach abilities](mobile/gym_coach.md) §2. Its
principles 1, 2 and 6 stand.

- **P-1 Abilities run where the data is, on every surface.** A turn runs every ability on the
  device's replica. The server never reads or writes a log for a turn, the web's included.
- **P-2 The device runs the loop and keeps the words.** The device holds the prompt, the tool list,
  the limits and the model's side of the conversation
  ([Coach engine](coach-engine.md) P-1). The backend sees nothing of a turn but the pass it signs.
- **P-3 One loop and one gate in each language, held together by vectors.** The loop and the gate
  are the engine's, the same on every surface (Coach engine P-3).
- **P-4 A backend ability is an exception with a reason.** An ability calls the backend only for a
  record the server alone can make. There are two, the shares (§4.3).

## §3 Gym's profile

What gym gives the engine, for each seat. Its name is `gym.coach` and its version starts at 1.

| | `bound` | `anon` |
|---|---|---|
| Model class asked | `large` | `large`, which the AI service serves an installation as `medium` |
| Effort | `medium` | `low` |
| Output cap and floor | 8,000 and 1,024 tokens | 8,000 and 1,024 tokens, which the AI service holds to its ceiling of 2,000 for an installation |
| Label | `coach` | `coach` |
| Tools | every ability of the catalog whose `agent` is `runs` or `proposes` and which the server declares | the same, less those whose `seats` is `bound`; the iPhone offers `save_note`, `edit_note` and `delete_note` too ([gym Coach](mobile/gym_coach.md) Appendix C) |

- **The words** are files in `packages/api-contract/gym/coach/`, which every app ships:
  - `prompt.md`, the system prompt of every device's turn, with nothing put into it at run time;
  - the words of the first content: the line that marks the earlier conversation, the line that says
    which workout is open, the question that stands for a picture sent with none, and, for Android
    alone, the sentence that leads each read it sends (§4.1);
  - the sentence the model reads beside each refusal code of the gate, but `invalid-input`.
    `invalid-input` and the executor's own codes have no sentence in the words: they carry an empty
    one, as [`agent/turns/gate-shape.json`](../../packages/api-contract/agent/turns/gate-shape.json)
    says.

  Android, the web and the iPhone carry them. A person can read the words in the app; they hold no
  secret.
  (R-8)

  Every word is paid for in every question, the prompt's and the tools' descriptions'. A word stays
  when it tells the model when to call, what to send or how to read an answer, and is said once.
- **The catalog** is `catalog/3`, `packages/api-contract/gym/catalog-3.json` (below), with its
  corpora in `abilities-3/`. The model
  reads each ability's `description` from the copy the app ships, so each generated catalog carries
  it.
- **The limits** are those of [phone-hosted Coach abilities](mobile/gym_coach.md) Appendix A:
  `MAX_MODEL_CALLS` 8 and `MAX_ABILITY_CALLS` 12. The write cap is its `MAX_ADDS`, 6, and counts the
  abilities whose class is `add`.
- **The groups** the gate allows once in a turn (Coach engine §6): one routine proposal
  (`propose_routine_change` or `propose_routine_removal`) and one workout proposal
  (`propose_workout_change`), each refused as `one-proposal`; and one `save_note`, refused as
  `one-note`.

**The catalog and the provider's strict mode.** The AI service sends a tool to the provider in
strict mode unless the caller says it is not strict ([AI service §6.2](ai-service.md#62-the-wire));
the backend sends none so. `catalog/2` cannot be sent that way. Read on Anthropic's documentation (structured outputs, its JSON Schema
limitations and schema complexity limits) on 2026-11-15 and again on 2026-11-22: strict mode refuses
the bounds the catalog states on numbers, strings and lists (`minimum`, `maximum`, `multipleOf`,
`minLength`, `maxLength`, `maxItems`, `uniqueItems`, and `minItems` other than 0 or 1) and an object
whose `additionalProperties` is not `false`; it allows 20 strict tools in a request, 24 optional
parameters across them, where the tools of a `bound` turn have 31 in `catalog/2`, and 16 parameters
that take more than one type, a type list such as `["string", "null"]` included.

The catalog is therefore rewritten as `catalog/3`, for every door: Coach on each surface, the apps'
own executors and MCP. (R-11)

- Every input schema of `catalog/3` is one strict mode accepts. Within the published limits a
  request can still be refused whole: the provider refuses a set of tools whose schemas together
  pass a complexity limit no published number states, and advises declaring only the critical tools
  strict. By measurement on 2026-11-23 a seat's five big writes are accepted together, and adding one
  more tool to them is refused. So each ability of `catalog-3.json` says `strict`: `create_routine`,
  `create_exercise`, `propose_routine_change`, `propose_routine_removal` and
  `propose_workout_change` are declared strict, and the model's own adherence holds the rest, whose
  calls the executor checks against the schema as it checks every call. A device turn sends each
  tool's `strict` to the AI service. Declaring another tool strict is one word, since every input
  stays one strict mode accepts. `packages/api-contract/gym/strict.py` counts the published limits
  over a seat's strict tools in the Coach contracts workflow, refuses a keyword or shape strict mode
  refuses in any ability's input, strict or not, and checks every corpus input against its schema.
  It does not measure the complexity limit, so a seat's acceptance is proven only by the real round
  of §10.
- A bound strict mode cannot state moves into the ability's rule, which refuses a value outside it
  as `invalid-arguments` before any rule reads the store, and into the description of the
  parameter it bounds, which tells the model. What an ability does and returns is unchanged, but for
  `list_sessions`, whose row names the lift behind its numbers and holds no frozen plan.
- Fewer inputs may be left out. A parameter whose usual value the model can state is required:
  `limit`, `review`. One whose absence means something no value says (every routine, the first
  page, keep the name, no summary, the equipment's step) is required and takes `null`. A field of a
  routine's or a workout's line stays optional.
- The fields `list_routines` returns that no write takes (a line's `position`; a routine's `revision`,
  `lastTrainedAt` and `pendingProposal`) are not declared on `create_routine` and
  `propose_routine_change`, where they would spend strict mode's room on nothing. MCP, the one door
  the server hosts, refuses them as it refuses any key a schema does not declare, so a model that reads
  a day sends it back without them. A device turn declares both tools strict, so its model never
  sends them.
- A proposal's `entries` is the whole document, and a line it leaves out is one taken out. A model that sends the changed
  line alone would so propose to lose every other, and on 2026-12-29 one did. So `propose_routine_change` and
  `propose_workout_change` require `removes`, the movement of each line taken out, empty when none is. The executor refuses
  the call as `removes-differ` when those movements are not the ones its document takes out, before anything reaches the
  lifter, and the model reads why and sends the document again. The rule is the call's: the diff a proposal holds, and what
  a device syncs, are as they were.
- The corpora for `catalog/3` are `abilities-3/`, and every executor claims them: the server's, Swift's, Kotlin's
  and the web's. The withheld abilities whose bounds moved have a file of refusals there, for the server executor,
  the one that runs them.
- An outside assistant sees the new schemas over MCP. A build released before the move asked for
  `catalog/2` turns, and since the cutover it is told to update (§8).

## §4 The turn

A turn runs as [Coach engine](coach-engine.md) §5 says. This section says what gym's tool host
gives it.

### §4.1 Open

The host admits a send locally, as [phone-hosted Coach abilities](mobile/gym_coach.md) §4.1 step 1
says, and writes the records of its step 2. Then:

- **Nothing of the log.** Coach starts with the conversation and the question, and reads the log
  itself. `prompt.md` says what to read before what: `list_notes` before any advice, plan or change
  about the person's training, `list_exercises` only for an id no other read gave or an id that does
  not say the movement's name, `list_sessions` for as few workouts as answer the question, several
  reads in one round. A movement of the catalog has its name for an id (`bench-press`), one the
  lifter made has a minted id, and every other read answers the id alone. Every read is an ability
  the seat is offered, recorded as a call. What an earlier turn read is not in its history, so a
  turn reads again what matters to it.
- **The setting.** While a workout is open, one line says so and gives its id, since the model would
  not know to look. It reads the workout with `get_session`.
- **History.** The newest turns that ended, at most `CONTEXT_TURNS` and `CONTEXT_BYTES`: the question
  and whatever Coach answered, whether it finished, failed, was stopped or was interrupted. An answer
  that broke off says so, in the words of `earlierConversation.unfinished`, so the next question can
  go on from there. A declined turn is left out: a conversation that still holds one is usually
  declined again (Anthropic's documentation, *Refusal responses*, read 2026-12-30). (R-13)
- **Pictures.** The model copies of this message's pictures, then those of the last question the
  history tells, at most `CONTEXT_PICTURES`; so the picture of a declined question stays behind with
  it. The device uploads each to the AI service once, and every round of the
  turn names it (Coach engine §4.2). (R-12)

The first content is built word for word from the files of §3. Its
words name no device.

Android still reads for the model as a turn opens: the four list reads, and the open workout's
`get_session`, run through the executor and recorded as calls on the Coach message, within
`CONTEXT_READ_BYTES`. Each enters its first content as its lead sentence and its result in canonical
form, in place of the setting.

### §4.2 Ability calls

- The host runs a call through the replica executor, which commits the call's writes and records
  the call on the Coach message in one local write, as it does today.
- A result returns to the model as its canonical bytes (RFC 8785), within `TOOL_RESULT_BYTES`. A
  refusal returns as its code and sentence.
- **Ids.** The host mints every new record id as a seeded id from the `turnId` and a turn-wide
  ordinal ([phone-hosted Coach abilities](mobile/gym_coach.md) G-7), and replaces an id the model supplies.
- **A call** is the pair of the round that delivered it, by that round's `callId`, and the model's
  id for it; its record keeps both, as `round` and `callId`. The same model id in two rounds is two
  calls, with two records and two ordinals. A call run again under the same pair keeps its place and
  its ordinal. A record with no `round` is of a read the app made by itself as the turn opened, as
  Android does, under the `callId` `context-<ability>`, or of a call written before calls named their
  round. Every surface draws both as it draws any other call.
- The executor runs a call only on this replica's own Coach message, and only while its writer has
  not ended it. A message another device marked `interrupted` is still the writer's to answer
  (Coach engine §5).

### §4.3 The shares

`share_session` and `revoke_share` make and remove a record only the server can make: a link a
stranger can open. In a `bound` turn the host runs them by calling
`POST` and `DELETE /gym/v1/sessions/{id}/share`, the door the Share sheet calls. The first answers
what the ability's result states, and refuses an unknown workout. The second answers nothing, so its
result is built from the call, and it answers so whether the workout had a link or not. An `anon`
turn is offered neither.

### §4.4 Text, the mark and the end

- Text reaches the Coach message in coalesced writes at the pace each surface sets: every 250 ms
  on the iPhone, whose room draws the answer so far from the turn's host; every 5 s on Android, whose room draws the answer so far from the engine; every
  second on the web.
- The mark is two device rows: `runningTurn`, the Coach message's id, and beside it
  `runningRound`, `{message, callId, bytesBefore}`, the round in flight and the UTF-8 bytes of the
  message's text before it (Coach engine D-6). The registry declares `runningTurn` as the message's
  id alone, and a mark already on a device must still read, so the round takes a row of its own. A
  device row never syncs, and declaring one moves no schema version.
- The engine's `Mark` is the pair read together: `turnId` is `runningTurn`, and `callId` and
  `textBytesBeforeRound` are the round row's `callId` and `bytesBefore`.
- A `runningRound` counts only when its `message` equals `runningTurn`. A missing row, or one naming
  another message, means no round: D-6's null `callId`, with `bytesBefore` 0. A reader that finds
  such a stale row clears it. A sign-in that moves the signed-out replica's rows keeps the
  destination's row on a collision (engine §7.10), so it can leave a mismatched pair; this rule
  covers it.
- The engines check only a device row's key, never its value, so a reader checks the round row's
  shape before recovering from it, and treats a malformed row as no round.
- Every write that clears `runningTurn` clears `runningRound` in the same write: the end, the
  forget of a turn whose message is gone, the withdraw, the delete of a conversation, and the end a
  seat change writes.
- The end is one local write: the state, the whole text, `truncated`, the receipt derived from the
  calls, and the mark cleared.
- A turn never stays `running` because a write of its own records was refused. The text a message
  holds is the answer with every U+0000 removed, cut at the message's bound of 131,072 UTF-8 bytes
  between two characters, as it streams and at the end (`CoachRules.held`). The first write that
  holds a cut text writes `truncated: true` with it, and no end writes `false` over it: the turn
  ends `truncated` in the state it would have ended in. An end the record refuses for any other
  reason ends the turn `failed` (`FailTurn`), its state alone, with the mark cleared; where the
  record refuses that too, the host clears the mark and lets go of the turn, for another device's
  sweep to end. `coach_turn` tells the end the record took, with the bytes of the text it holds.
- A Coach message whose `calls` or `receipt` do not decode is drawn with its text and without its
  calls and receipt. History, the conversation, a question asked in it and every later question
  behave as if it held no calls. The surface reports it once a message in a process, as a decode
  failure of Coach's storage, with nothing of the message. A running turn's own message that does
  not decode takes no call, share or end over it: each is refused `coach-message-unreadable`, and
  the turn ends `failed` as above.
- No server ends a turn: a turn its device never ends is ended by another of the person's devices
  (Coach engine §5).

### §4.5 A proposal's conversation

A proposal's `threadId` is the server's field to write, and nothing sets it: a proposal the web's server Coach
minted may carry one. A proposal a phone mints has none. Every surface places a proposal
under the answer whose call created it, from the call's record, as the phones do today.

- **INV-1.** A write Coach makes is the write the lifter's own gesture makes: the same action,
  through the same replica, synced, held and claimed the same way. This is principle 6 of
  phone-hosted Coach abilities, now true of the web.
- **INV-2.** No ability applies or dismisses a proposal, on any surface. Apply and dismiss stay the
  lifter's gestures and the server's commands.
- **INV-3.** The server relies on nothing the device's gate checks. What it accepts of a device's
  writes it checks when it admits them: a proposal's diff, a note's bounds and count, a record's
  shape, and a Coach message's calls and receipt against every shape a client writes
  (`packages/api-contract/gym/domain/coach-message.schema.json`).

## §5 The web

The web's Coach is the Coach the phones have.

**Built beneath the room:**

- The web's domain kit has the catalog types, and `web/src/products/gym/domain/coach/` holds the
  replica executor: every ability the phones run, each over the reads and actions the web's gym
  domain already has. It claims every case of `packages/api-contract/gym/abilities-3/` and
  `rules/collation.json`, by the SHA-256 of canonical bytes, as the Swift and Kotlin executors do.
- The web's gym domain has the `thread` and `message` entities and the actions of a turn's
  records, and claims `gym/domain/coach-conversation-actions.json`.
- A picture is kept in the browser: its original and its model copy in the device row
  `picture:<id>`, which the registry already declares. It leaves the browser only as the model copy
  the AI service holds for a turn, and its `pictures` entry is `localOnly`.
- The browser's mark is one for a browser, so a browser runs one gym turn at a time across its
  tabs.
- Signing out removes what Coach kept in the browser: drafts, pictures and the mark. Where the
  person keeps their unsent work, a picture an unsent message names stays with it.

**What a person on the web gained, and lost, as the web's Coach moved onto the device:**

| | The server's web Coach, retired | Coach on the device |
|---|---|---|
| Conversations | the web's own; a phone's never appear | one History with the phones |
| A new routine | a draft in the answer, saved by **Save routine** | created at once, with its card, as on a phone (R-7) |
| Changing a movement | Coach may edit one | not offered: `update_exercise` is `withheld` (R-7) |
| How much one may ask | three questions back to back, refilling at ten a day, and the allowance | the allowance alone (R-7) |
| A question's length | 1,000 bytes | 8,000, as on a phone |
| Reloading or closing the tab mid-answer | the answer goes on and is there on return | an answer in its last round is recovered on return; a turn still calling abilities ends *Interrupted* (Coach engine R-4) |
| Stop | cuts the round short | takes effect after the round in flight, which is paid for |
| A picture | stored on the server, shown in every browser | held in the browser that sent it, gone when that browser clears its storage |
| Deleting a conversation | a request the room holds back for 9 s | a record's delete, held and undone as any record's is |
| A turn's records | written by the server | written by the browser; another tab or device shows it answering elsewhere |

- The server Coach's web conversations were not carried into the records: they are deleted with it, and so is a
  draft that waited for **Save routine**. (R-6)
- Coach on the web is open during a workout and proposes a change to it, which the person applies on
  its card, and a workout proposal a phone made takes the same card in the shared History; signed out,
  Coach's tab is a sign-in door. [The web as a device](web-device-parity.md) §3 and §4 rule both.
- The room, History, a created routine's card, the read receipt, a turn answering elsewhere, the
  ends of a turn, a picture held elsewhere, a phone's workout proposal and the access states of §6
  each need an approved board before they are built.

## §6 Identity, the pass and access

- **Identity is unchanged.** A phone holds an installation credential, issued and bound by the
  routes of [phone-hosted Coach abilities](mobile/gym_coach.md) §8, which go on answering as they
  do. A signed-in device asks the pass door with its session, and a phone sends its installation
  credential beside it, so the pass can name the installation it was. A signed-out phone asks with
  the installation credential alone.
- **The allowance** a device on the engine reads is the AI service's (`GET /v1/allowance`), never
  the one the installation routes answer.
- **Binding and the first account pass.** A phone binds its installation at sign-in. Until the
  backend holds that binding, an account's pass names no installation, and the device's spend of
  the month before sign-in is not yet counted in the account's month. The gap is bounded by one
  installation's lifetime allowance.
- **Access.** The states are those of [Coach engine](coach-engine.md) §7. Gym's words for them are
  the ones its boards hold. These codes of the turn wire and of the web's contract end with their
  routes and need no word: `debt_outstanding`, `coach-rate-limited`, `coach-busy`,
  `coach-vendor-error`, `coach-update-required`, `ask-daily-limit`, `ask-out-of-budget` and the
  other `ask-` and `coach-turn-` codes.
- **A cap closes the composer only while the allowance that named it stands.** On the iPhone and on
  the web, in Coach's room and over an open workout, a used allowance or shared pool that names the
  day it returns closes the composer until that day; one that names no day is said and closes
  nothing. The iPhone follows the subscription the app reads: once the account holds Windmill One,
  or its allowance is read at Windmill One's, the notice goes and the composer opens. A cap the
  service answers after that, before the purchase has reached it, is said and closes nothing, and a
  cap of Windmill One's own allowance stands until its day. The web's Coach reads no entitlement:
  while a cap stands it reads the service's allowance again as its room opens or its page takes the
  focus, and says what that answers. The service decides every send.
- **One call at a time.** A free account has one call in flight, so a person whose phone is
  answering is refused as busy in a browser until it has finished.
- A plan is not shown on a phone, and nothing in this move shows one.

## §7 What the backend still does

- Signs passes ([Coach engine](coach-engine.md) §4.1), issues and binds installations.
- Syncs the records, checks a proposal a replica mints, and runs Apply and dismiss as commands.
- Serves the Share door.
- Serves the gym tools over MCP from the server executor, under the same catalog and agent rules.

It holds no prompt, no loop, no gate for Coach and no turn.

## §8 Cutover

The move lands one surface at a time, and each landing is whole: a build runs Coach on the device or
on the server, never some of each.

1. The AI service serves the text door in production, and the backend's pass door is live.
2. Each surface ships a build whose Coach runs on the device. A build before it goes on calling the
   server's Coach.
3. On a day the owner sets, the server's Coach closes. Its routes stay as tombstones that answer
   410 `client-update-required`, as the backend's other retired routes do, which the released
   phones show as *Update*. A route that is simply gone answers 404, which every released build
   shows as a Windmill without Coach. (R-5)
4. The server's Coach, its tables and its tests are deleted (§9). The tombstones stay.

The server's Coach has passed steps 3 and 4 in all three forms, and the tombstones went with gym from the server, so each
route below answers `404`. The web's: `POST /v1/gym/ask` and its threads routes.
The phones' turn wire: `POST /v1/gym/coach/turns` with its resume, results and stop routes. Anonymous onboarding:
`POST /v1/gym/coach/onboarding` and its read. The code, the tables and the tests behind them are deleted.

The AI service's ledger alone meters Coach: no backend route runs a Coach round, and the backend keeps no ledger.
(R-5)

The devices' turns write the `thread` and `message` records; the server writes none.

Gym Coach's rounds, Talk's and Echoes' calls ([Echoes on the AI service](echoes-on-ai-service.md)) all go to the AI
service; the backend holds no ledger and no provider client.

## §9 What retires

Each of these is retired:

- **The turn wire:** `POST /v1/gym/coach/turns`, its resume, results and stop routes are gone (§8). The
  server's loop and gate, the tombstones of stopped turns, the sweep and
  the server-origin door `interrupt` are deleted, and so is `AbilityCatalog`. MCP lists catalog/3 through
  `GymToolCatalog`, and `CatalogContractTest` holds what it lists to `catalog-3.json`.
- **The web's server Coach:** `POST /v1/gym/ask` and the threads, attachments, stop and routine-confirm
  routes are gone (§8), and its code, its question ration, its tests and its tables with the conversations in
  them (R-6) are deleted. Nothing sets a proposal's `threadId`. The receipts of a saved note and of an edited movement
  stay: MCP writes them too.
- **Anonymous onboarding:** `POST /v1/gym/coach/onboarding` and its read are tombstones, and what it stored, the
  `gym_coach_onboarding` table, is dropped.
- **The words** the backend embedded, the turn wire's own sentences that named the phone, and the adapters that gave
  Coach a model, with the check of a picture sent to them.
- **The address limit on generations**, which is the pass door's: each signed-out pass takes a slot of its network's
  hour (`AI_INSTALLATION_GENERATIONS_PER_HOUR`).
- **The corpus** `packages/api-contract/gym/turns/`, the stories of a wire that is gone. Their
  stories are told again in the engine's vectors.
- **In each app:** the turn wire's client, and on the web `coach/stream.js`, the photo upload, the
  routine-draft review and the localStorage a request was kept in, which `coach/retiredCoach.js` clears.
- **`catalog/2`:** `packages/api-contract/gym/catalog.json` and `abilities/`.
- **Documents:** [phone-hosted Coach abilities](mobile/gym_coach.md) describes the catalog, the executors and the
  records every Coach surface shares, and the server contract that held anonymous onboarding is deleted.

What stays: the catalog at `catalog/3`, `catalog-3.json` with its `abilities-3/` and `rules/`, the server executor for MCP, the records, and
every proposal door.

## §10 Testing

- Each engine replays the engine's vectors; each executor claims `abilities-3/` and `rules/`, the
  web's included (§5).
- Every tool of the profile is sent to the provider in a real round, once by hand with the AI
  service's own key, on each seat, whole: the seat's every tool in one request, since the provider
  refuses on what the tools compile to together (§3). The provider counts tokens without compiling a
  schema, so a count proves nothing here, and neither does strict.py.
- Each surface drives a turn end to end against a local stack: the backend signing passes, the AI
  service, and a provider the test plays. The stories are a question answered, an ability that
  writes, a proposal applied, a share, a picture, Stop, an allowance used up, a connection lost
  mid-round and found again, and an app killed in its last round.
- One turn on each surface is driven by hand in production with a real provider before the cutover
  day, and its evidence names what it cost.

## §11 Observability

- Each surface emits `coach_turn` and `coach_ability`
  ([phone-hosted Coach abilities](mobile/gym_coach.md) §10.2) from the engine's telemetry port, and
  `gym_ask_started` and `gym_ask_outcome`.
- Failures report to Sentry under each surface's own turn operation and under `ai-call` and
  `ai-pass` ([Coach engine](coach-engine.md) §10).
- The accounts service's one line for Coach is the request for its pass.
- They are listed in each surface's observability notes.

## §12 What must be built beneath

`catalog/2`, which broke the provider's strict mode (§3), is deleted (§9). A web tab from before the move speaks
sync schema 13, under the server's minimum of 16. Signed in, its sync is refused `426 upgrade-required` and the tab
asks to be reloaded; signed out it never asks sync, so nothing tells it to reload.

The server admits `interrupted` written on a `running` Coach message by any of the account's
replicas, which a stale turn's end needs. It admits a writer's end from any of them too: a sign-in
that moves the signed-out replica's entries (engine §7.10), an epoch change and a re-identify
(§7.11) push the writer's own end under an id the message does not name, so the push's replica
cannot tell the writer, and another of the person's devices can end a running turn with its own
text. Both run in the sync corpus (`gym/admit.json`).

## §13 Rulings

| | Question | Ruling |
|---|---|---|
| R-1 | Where the turn runs | On the device, on every surface: the loop, the gate and the prompt. (2026-11-14) |
| R-2 | One Coach or one a product | One engine; gym keeps its own prompt, abilities and conversations. (2026-11-14) |
| R-3 | Where abilities run | On the device's copy by default, every change travelling by synchronization. An ability that calls the backend is a rare exception. (2026-11-14) |
| R-4 | Which Coach moves first | Both at once: gym's and roadmap's are built in parallel on the shared engine. Roadmap's goes live only after gym's cutover day (Roadmap Coach R-11). (2026-11-15) |
| R-5 | Builds released before the move | On a day the owner sets, the server's Coach closes and an old build asks for an update. Until then an old build is metered by the backend and a new one by the AI service, and Windmill's free pools stand twice. (2026-11-15) |
| R-6 | The web's existing conversations | Deleted with the server's Coach. Routines, notes and applied proposals they led to stay. (2026-11-15) |
| R-7 | Whether the web's Coach takes the phones' rules | Yes, as §5's table lists. A new routine is created at once, Coach edits no movement, and the question ration ends. (2026-11-15) |
| R-8 | Where the prompt lives | In each app's bundle, from shared files. A change to it reaches a phone with a release, and a person can read it. A build whose Coach is found broken is retired by its profile's version (Coach engine §4.1). (2026-11-15) |
| R-9 | Coach's shares | The two share abilities call the Share door, the one exception to R-3 gym has. (2026-11-15) |
| R-10 | Effort and output cap | As §3's table sets them. (2026-11-15) The cap was 2,000 until 2026-12-30: thinking and a proposal's whole document count toward it, and turns that worked had come within 220 tokens of it |
| R-11 | Tool schemas the provider's strict mode refuses | The catalog is rewritten as `catalog/3` to strict mode's limits, for every door, MCP included. The AI service sends a tool in strict mode unless the caller says otherwise, and each `catalog/3` ability says whether it is declared strict (2026-11-15; per-tool `strict` 2026-11-23) |
| R-12 | A picture in a turn of several rounds | The device uploads it once to the AI service, which holds it in memory for a short time; each round names it ([AI service §6.7](ai-service.md#67-pictures-a-caller-uploads)). It is not sent again with every round. (2026-11-15) |
| R-13 | Which turns the next question is told | Every turn that ended but a declined one, an answer that broke off saying so. Until 2026-12-30 only completed turns were told, so after a failed one Coach answered as if nothing had been asked. (2026-12-30) |
