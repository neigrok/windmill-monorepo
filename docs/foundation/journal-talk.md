# Journal Talk

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
definitions (`D-n`), invariants (`INV-n`) and rulings (`R-n`) are numbered so reviews, code and
roadmap nodes can cite them.

## §0 Status and scope

**Status:** Specified, and approved by the owner on 2026-11-17. The journal's registry holds the mark's row (D-5);
the iPhone's `JournalDomain` holds the pause rule, the passage, the take's states and `SaveSpoken`, which run every
story of §9; `WindmillPlatform` holds a pass for a use, the live connection and the result and allowance reads; and
the iPhone app holds the microphone capture (§5.2), the microphone's permission text, the check of §4 and the driver
that runs a take over them (§5), with the probe app's pause recorder recording frame energies for the floor's revision
(§12). The journal room runs the driver and draws Talk from its design: the bar's Talk and Stop, the Talk line and the
band (§6), and recovers a mark a take left standing (§5.6) when the room opens or comes back, when the journal's scope
is pulled whole and when a take ends with its mark standing. The web runs Talk the same way (§7): its journal domain
runs every story of §9, the browser captures through an audio worklet, a driver runs a take in one tab, opening a press
quick where D-7 lets it, and the journal room draws the rail's Talk with its hold and lock, Stop, the Talk line and the
band from the web's design. The backend's
`POST /v1/journal/transcribe` is gone, and the backend holds no transcriber.
The owner revised the press on 2026-12-12: a tap, a hold and a lock (R-21), and the microphone
opening at the press (R-22). Both platforms' journal domains run their stories, and the iPhone and the web run both.
The build order lives in the Journal Talk
roadmap tree, which the dogfood tree (`t_9362d9bc883e0a1e`) opens from the node `journal-talk`.

**Scope:** Talk as live speech to text: a person speaks and the words appear on today's page while
they speak ([AI service](ai-service.md) I-5). The device's side of it on the iPhone and then on the
web: capture, pauses, the session with the AI service's live door, placing the words, and what a
person is told. Then the retirement of the backend's transcription route.

**Out of scope:** The live door itself and its metering (AI service §6.6, §5). The pass door
([Coach engine](coach-engine.md) §4.1). Buying Windmill One and the door a person without it meets
([subscriptions](subscriptions.md)). Echoes. Talk on Android ([android.md](android.md)).

**Depends on:**

- the pass door and the device AI clients of the Coach engine, merged and linked into the app, with
  the backend's signing key and the AI service's matching key set in production;
- `journal.talk` among the uses the backend signs for;
- the live door open in production, which needs the AI service's own provider key and its audio
  billing check (AI service §8.2);
- a paid period funding a grant in the AI service (AI service I-7), without which only an owner's
  account can talk.

## §1 Principles

- **P-1 Words appear as they are spoken.** The page fills while the person talks. Nothing waits for
  the end of a recording. (R-1)
- **P-2 The device runs Talk.** Capture, pause detection, the session and the placing of words are
  the device's. The backend signs a pass and does nothing else; the AI service transcribes and
  meters. No server of Windmill's holds a recording or a transcript (AI service INV-13).
- **P-3 Windmill keeps no audio.** A device holds audio in memory only, and only what §5.1 and §5.5
  name.
  It writes none to a file, a store, a log or a backup.
- **P-4 The page is the record.** Words Talk settles are journal text like typed words, saved as
  typing is saved. Talk adds no synced record of its own.
- **P-5 One behaviour, two languages.** Swift and JavaScript answer the same script with the same
  frames, the same page text and the same end. Shared stories hold them to it (§9).
- **P-6 Talk holds no money rule and shows no count of money or allowance.** The AI service decides
  whether a session is admitted and when the allowance ends it.

## §2 Vocabulary

*Pass*, *use* and `callId` mean what the [Coach engine](coach-engine.md) §2 and §4 define; *turn*,
`started`, `text`, `turn`, `ended` and `failed` are the live door's (AI service §6.6).

- **D-1 Take.** One use of Talk, from the person's press until it ends. It lasts at most `TAKE_MAX`.
- **D-2 Session.** One call to the live door, named by its `callId`. A take is one session, or
  several in order when a connection is bridged (§5.5).
- **D-3 Settled, unsettled.** A turn's words are *unsettled* while they arrive as `text` deltas and
  *settled* once its `turn` message has given its final text.
- **D-4 Passage.** The span of today's page a take writes: every session's part, in order.
- **D-5 Mark.** The device row `talkTake` of `device/journal`, which does not sync. It names the
  take in progress: its day; the UTF-8 byte length of the page's text before the passage, its
  trailing whitespace removed; a digest of the page's text as the take last saved it, the first 16
  hexadecimal characters of its SHA-256; and for each session in order its `callId`, the byte length
  of its part as last saved, and the device's time when it was last heard from. It is written at the
  press, with each save and at each bridge, and not for a `text` delta.
- **D-6 Tap, hold and lock.** A press begins when the finger touches Talk. Lifted within `HOLD_MIN`
  it is a *tap*, and its take runs until the person ends it. Still down at `HOLD_MIN` it is a *hold*,
  and its take ends when the finger lifts, unless the finger has first slid `LOCK_TRAVEL` upward to
  the lock: the take is then *locked* and runs as a tapped one. A screen reader's activation, a
  switch, voice control and a key each start a take as a tap does, and are offered no lock. (R-21)
- **D-7 Quick and slow open.** A press opens *quick* when the person has turned Talk on (its answer
  in AI services, [AI consent](../design/web/ai-consent.md)), the microphone is allowed already, the
  last read of §4 this device made for the account found Windmill One, `capabilities.transcription`
  true and the allowance not used, and the device has a connection. That read is kept on the device
  until the account changes; a take the live door ends with `funding_required` or
  `subject_exhausted` keeps what that code says instead. Any other press opens *slow*. A slow press
  made while Talk is not on runs §4's check and, once it passes, opens no take and no microphone: the
  ask to turn Talk on opens when the finger lifts, and after *Turn on* the next press is the first
  take. (R-22)

## §3 Where things live

| Part | iPhone | Web |
|---|---|---|
| The pause rule, the passage and the take's states: pure, no I/O | `JournalDomain` | `web/src/products/journal/domain/` |
| The save that writes spoken words and the mark together, `SaveSpoken` | `JournalDomain` | the same folder |
| Their stories | `packages/api-contract/journal/talk/` | the same files |
| A pass for a use, and the live connection | `WindmillPlatform`, beside the AI client | `web/src/platform/ai/` |
| Microphone capture and conversion | the app's journal room | `web/src/products/journal/talk/` |

- The journal's registry gains the device row `talkTake`, kept on the device only. The registry's
  version does not rise for it: a device row is never sent, so no server reads it.
- The AI client MUST offer a pass for a named use without a Coach profile, and the live connection
  MUST obey the client's rules for a pass: memory only, dropped when the seat changes
  (Coach engine INV-1).
- Talk's use is `journal.talk`, version 1.
- The live connection sends the pass as `Authorization: Bearer` on the iPhone and as the second
  offered subprotocol in a browser, beside `wm-live.v1`. It sends no installation credential, and
  no cookie where it can choose: a browser's upgrade carries the session cookie, as every
  same-origin WebSocket does, and the proxy removes it before the AI service (AI service §6.1).

## §4 Who may talk

Talk is part of Windmill One. When the button is pressed the device reads the backend's
`GET /v1/subscription` and the AI service's `GET /v1/allowance`. A slow open (D-7) reads them
before the microphone opens, so a person is told why before they speak; a quick open reads them
while the microphone keeps what it hears (§5.1). Signed out or offline it reads neither; otherwise
it starts both together and reads the rows once both have answered. It stops at the first row that holds:

| State | Read from | Talk does |
|---|---|---|
| Signed out | the shell, or a session the server has refused (the app's paused state) | The button is shown and opens the sign-in door. (R-4) |
| Offline | no connection, at the press or once both reads have answered; the journal's service not answering while the press waits for its pages (§5.1); the subscription read finding none, or not answered in time | Says Talk needs a connection, and typing goes on. |
| This build is retired | the pass door's `client-update-required`; the journal's service refusing this build while the press waits for its pages (§5.1) | Asks for an update. |
| Session refused | a 401 from the subscription route; the pass door's `unauthenticated` or `invalid_installation` | As signed out: opens the sign-in door. |
| No Windmill One | the subscription's `windmillOne` false | On the iPhone, where the account's subscription read lists `app_store` in `purchasable` and the build may sell to it ([subscriptions](subscriptions.md) INV-12), opens the store door, the Windmill One screen, in the band's place once the finger lifts. Otherwise says Talk is part of Windmill One, with no offer. (R-13) |
| Windmill One with no funded period | `windmillOne` true and the allowance's `capabilities.transcription` false, read under a pass fetched at the press; the live door's `funding_required` | Says Talk returns when the period is paid. |
| Standing unknown | the subscription not read (its 429 or 5xx, or an answer that is not a subscription) and no allowance read with `capabilities.transcription` true | The row of what failed: the AI read's own row below when it failed; otherwise Busy for a 429 or 5xx, and A defect for anything else. |
| Allowance used | `subject_exhausted`, returning at the allowance's `budgetResetsAt` | Says when it returns. |
| Another request running | `concurrency_exhausted` | Says so; nothing is recorded. |
| Busy | `busy`, `rate_limited`, `accounting_unavailable`, from either door; an AI read that found no connection, was not answered in time or could not be read, the pass door's 5xx that names no refusal among them, while the backend answered; the journal's pages not here in time though their service answers (§5.1) | Says to try again in a moment. |
| Talk is off | the pass door's 404 or `unavailable`; the live door's `provider_unavailable` or `paused` | Says Talk is not available now. |
| A defect | any other refusal of either door, among them `invalid_request`, `conflict`, `too_large`, `untrusted-origin` and every `pass_` code but one `pass_expired`; an allowance the AI client finds malformed; an allowance whose `code` no row names | Says Talk is not available now, and is reported. |
| Microphone not allowed | the system: refused or restricted already, or refused when asked the first time here, once every row above has passed (R-10) | Points to Settings. |

- A subscription read that failed in any way but Offline and Session refused, beside an allowance
  read with `capabilities.transcription` true, turns no one away: the allowance proves a funded
  period, the live door enforces it, and the check goes on from Allowance used.
- An account or seat that changes while the reads are in flight, or while the system asks for the
  microphone, makes the answers stale: the check starts over from the first row once, and a second
  time it is Busy.
- Presses made while a check runs share it: one set of reads, one question for the microphone, one
  answer.
- Signed in by the shell but with no account yet bound to the device's copy is no row: the press
  waits for it, as §5.1 step 1 says. Signed out is the shell's to say.
- The live door's codes in this table arrive once a take has opened, after the microphone's
  permission was given; they are the same rows, told during the take.
- On the iPhone a refused upgrade yields its status and no reason: a 401 fetches a new pass and
  tries once more, a second 401 is a defect, and no other status is tried again. A browser cannot
  read even that, so it fetches a new pass and tries once more for any failed upgrade.
- Talk says nothing on screen about the audio. The privacy policy says that Windmill keeps no audio,
  names the service that writes it down and says how long that service keeps what Talk sends it.
  The microphone permission text says only what Talk uses the microphone for. (R-18; AI service
  R-11) The AI service calls one provider and has no fallback, so the privacy policy has one
  provider to name.

## §5 The take

### §5.1 Open

1. The room saves the page first, so the take reads the page the person sees. The press then waits
   until the journal's scope has been pulled whole since the app or the page started, so a page
   another device wrote is the take's head; the head is read only after. While it waits, Talk shows
   what connecting shows on a slow open and listening on a quick one, and nothing new is drawn. Then
   the device checks §4's states.

   A wait with no connection is Offline at once. One in which the pages have not come within
   `OPEN_WAIT`, or on a quick open within `BRIDGE_WAIT`, is told by what the journal's sync heard
   last, and never by the time alone:
   - Offline where its last request got no answer. A page that a network puts in an answer's place, as
     one that asks for a sign-in does, is none.
   - Busy where its service answered, a 429 or a 5xx as well as pages of which more are still to come.

   An answer that ends the sync ends the wait with it: a refused session is Signed out, and a refused
   build This build is retired.

   Android does this. The iPhone and the web still say Offline of every wait that one of the two ends,
   until they follow.
2. It mints a `callId`, writes the mark, and opens the live door,
   `GET /v1/calls/{callId}/transcription?label=talk`. A mark still standing from an earlier take is
   replaced in that write and its recovery ends: the page keeps the words it has.
3. On a slow open, until `started` arrives Talk shows that it is connecting, and the microphone is
   closed, so nothing is recorded that cannot be written down. A first message `failed` ends the
   take with its code as §4 maps it, and clears the mark. So does a door that has not said `started`
   within `OPEN_WAIT`.
4. Talk sends no `context` frame and names no language.
5. A take is not opened within `END_WAIT` of its day's end (§5.4), nor while a take is running or
   still ending. A press that opens no take changes nothing: a mark still standing stays, and its
   recovery goes on.
6. A press that begins a take, which goes on to connect, lifts the journal's first-run notes as the
   first keystroke does: the ink notes go and `placeholder` retires. A press refused, or one the
   take ends at once, begins no take and retires no `placeholder`; a signed-out press opens the
   sign-in sheet, which lifts the ink notes as any sheet over the room does. (R-17)

**A quick open** (D-7) opens the microphone at the press, before step 1, and Talk shows that it
listens. Steps 1 to 5 run as written while the device keeps what it captures in memory, at most
`BRIDGE_WAIT` of it, and sends none of it until `started`. (R-22)

- At `started` the device sends what it kept, then the live audio, as §5.5 step 3 sends a bridge's.
  The service forwards no more audio than the time since `started` plus its `LIVE_BURST`, which is
  `BRIDGE_WAIT` ([AI service](ai-service.md)): kept audio any longer would stay unread for the whole
  take and back the session up until it is cut.
- A take the person ends before `started` is answered the same way: at `started` the kept audio is
  sent, then `end`. When the kept audio holds no speech frame (§5.2), no session is opened or the
  one opening is closed, and the take ends as one that wrote nothing.
- A row of §4 that holds, a first message `failed`, a first session lost, or no `started` within
  `BRIDGE_WAIT` of the press closes the microphone, drops what it kept unsent, and ends the take as
  step 3 ends a refused one, a take the person had already ended among them: its kept speech is
  dropped, so the drop, not the person's end, says why nothing was written. The day's end or a full
  page found at the check ends it the same way, as step 5 refuses a press. Leaving the foreground
  drops it too (INV-3, R-8).
- A microphone allowed but not opened at the press, none found or held by another app, ends the take
  as capture failing ends one (§5.4), before any check is read.
- Step 5's refusals, and that of a page with no room (§5.3), are made before the microphone opens.

The room keeps the screen awake while a take runs, so Auto-Lock does not end it. (R-11)

### §5.2 Audio and pauses

- The device captures with the system's voice processing, automatic gain, noise suppression and
  echo cancellation all off, and sends 16-bit little-endian PCM, mono, 24 kHz, in frames of `FRAME`
  (2,400 samples), as they are captured. With Bluetooth earbuds worn, the earbuds' microphone
  records (R-9): the system's processing is off, and an earbud's own processing is the earbud's.
- **The pause rule** works in whole numbers, so two implementations agree to the frame.
  - A frame's *energy* is the sum of its samples' squares divided by 2,400, rounded down.
  - Frames are counted from a session's first. Each ten in a row are a *block*, whose energy is the
    sum of its frames' energies divided by ten, rounded down.
  - The *floor* is the lowest energy among the last ten whole blocks. Before one whole block exists
    it is zero. A frame is judged against the blocks complete before it.
  - A frame is *speech* when its energy is at least ten times the floor and at least `SPEECH_MIN`.
  - The device sends `commit` after the frame that makes `PAUSE` of frames in a row that are not
    speech, once the speech frames since the last commit, in a row or not, number at least
    `MIN_TURN`. Both counts start again at a commit the device sends and at a new session; the
    blocks and the floor start again only at a new session.
- The service commits a turn itself at its `MAX_TURN`. A pause the rule misses delays when words
  settle and loses none of them.

### §5.3 Words

- A `text` delta appends to its turn's unsettled words. A `turn` message replaces that turn's words
  with its final text and settles them; a later delta for that turn is ignored.
- A turn is known by its session and its number: the service numbers each session's turns from 1.
  A message for a number not yet seen begins that turn, and numbers need not follow one another. A
  message after its session's `ended` or `failed`, or from a session that is not the current one,
  is ignored.
- **A session's part** is its turns that hold text, in turn order whatever order they settle in,
  joined by one space, until the session's `ended` or `failed` arrives; then it is that message's
  `text`, whole. A turn, a part and the passage hold text when they have a character that is not
  whitespace, as the journal decides that a page holds text; text that holds text is never trimmed.
- **The passage** is the sessions' parts that hold text, joined by one space. It follows the page's
  text, with its trailing whitespace removed, after a blank line, which is two line feeds; on an
  empty page it stands alone, and a page that holds no text is read as empty. While the passage
  holds no text the page is not saved: its text and
  its `source` stand, and only the mark is written. A passage that holds no text after a save
  returns the page to its text and `source` before the take, byte for byte.
- **Showing.** The device shows the whole passage as it changes. Unsettled words are shown only:
  they are never in the editor's document or its draft. On the iPhone, while the app is not active,
  under the App Switcher, Control Centre or an alert and on its way out of the foreground, the page
  draws the page as saved, byte for byte, at once and with no fade left running, and the rest return
  once it is active: the snapshot the system keeps of the app as it leaves holds no unsettled word.
  Settled words are in it, as typed words are, until the next snapshot replaces it.
- **Saving.** At each `turn`, and at each session's end, `SaveSpoken` saves the page with every
  settled turn in place, over the page as the take last saved it (INV-2), and writes the mark's
  lengths and digest in the same local write. It never carries a page into another day.
  When the store says a save did not commit, the saves of that step that left the store as it now
  holds stand, and what the others changed is taken back: the take shows the words the store lacks
  as unsettled, or not at all once it has ended, and its next save writes the whole passage again
  from the head it found; what another hand wrote meanwhile stays beside it. A take that has saved
  no page yet takes its head again from the page the store holds, as at its press.
- A page Talk has written into has `source` `spoken`. Typing keeps it, and so does a page written
  signed out that joins it at sign-in (engine A.3); only emptying the page, or Undo removing a take's
  passage (§5.4), makes it `typed` again.
- While a take runs, the page takes no typing on that device, and in a browser no other tab types
  on it.
- A take stops at the last whole turn that fits the page's size limit, and says the page is full: a
  save that would pass the limit is not made, the save before it stands, and the take ends. A
  session's last `text`, and later its result, replaces its part only when the page then fits. A
  take is not opened on a page with no room for the blank line and one byte.

### §5.4 End

A take ends when the person ends it, with Stop or by lifting a hold that is not locked (D-6); at
`TAKE_MAX`, whose last minute is counted down; `END_WAIT` before its day's end; when the app leaves
the foreground (R-5); when the journal room is left or covered (R-15); when the system takes the
microphone for a call, an alarm or its assistant, or the microphone's device goes; and when capture
fails.

1. The microphone closes at once. The device sends `end`. When the app leaves the foreground, the
   frames captured and not yet sent are dropped (INV-3): on the iPhone the capture's word that the
   app left and the app's own each end the take at once, whichever comes first, before a frame still
   waiting is read.
2. It waits `END_WAIT` for `ended`, places its `text` and saves. It clears the mark once every
   session has answered; while a lost session's result is still to come the mark stays, that
   session's words are saved as they arrived, and the device goes on reading as §5.6 does. On the
   iPhone it asks the system for that long when it has left the foreground, in the same call and
   before it sends `end`.
3. With no `ended` in that time, or at its day's end when that comes first, or when
   the connection is lost after `end` was sent, it saves the unsettled words as they arrived, and
   the mark stays for §5.6. The wait's end comes before an `ended` of the same instant.
4. On the web an ended take offers Undo once while the page differs from the page it found, which removes its
   passage in one save: the page's text and `source` are again what they were before the take, its
   ratings stand, and a mark still standing is cleared. It is offered only while the phone's day is
   the take's. Undo writes only while the page's text is as the take or its recovery last saved it, a
   recovery being the take's only while every session it reads is one of the take's, and it ends a
   recovery under way. An Undo the store did not take is offered again while the page is still that one.
   A press that begins another take ends the offer. The iPhone offers none (R-25): it lights the words an offer
   would remove, for as long as [Talk on the iPhone](../design/ios/journal-talk.md#the-take) says, and
   they stay on the page.

A session the service ends is read the same way: its `text` is placed and saved.

**The page given back.** On the iPhone the editor takes no typing from the press until the take has
ended and the room has read the page the take left, so that a failed read can never let typing save an
older page over the take's words. A read that fails keeps the page read-only, shows the room's usual
line for a failed read, and the room reads again at its poll's pace; Talk takes no press until a read
succeeds, since a take's words could reach no page a person can then write on. The read that succeeds
gives the editor the page. The store *stays unreadable* once three reads of that page in a row have
failed, the read as the take let go and the two after it, within a second: a failure that passes is
gone by then, and one that stays, as a record that will not decode, stays until a read succeeds or the
app is started again. Then the room says, in place of its usual line, which tells a person to try
again where nothing can be tried: *Your words are saved. To write, close Windmill and open it again.*
The band and the light on the take's words are not shown while the page is held. A room opened over a
store it still cannot
read takes no typing until a read succeeds, since it shows no page it has read. (R-23)

**Its day.** A take's own saves end at its day's end, `DAY_MARGIN` before the phone's midnight: a
timer orders its last save, and the margin covers a timer that comes late. An Undo and a recovery's
write are ordered by an input and commit at once, so they are bounded by the phone's day itself. Its
day is the local day of its press, as its mark keeps it; every step reads the phone's offset at that
step, and the take's day's end is that offset's midnight less `DAY_MARGIN`; a change of offset is
learnt at the next step, so a zone whose offset changes before midnight ends the take at that step.
A step at which the phone's local day is not the take's, because the zone moved either way or the
step came later than the margin covers, writes no page: a take running or ending ends there,
`dayEnd`, the microphone closes, `end` is sent to a session that has started and not had it, the
door closes, nothing is waited for, it shows the page the step is given, and its mark is cleared as
a recovery clears a mark whose day has passed. Words not yet saved at that step are lost. An Undo at
such a step writes nothing and ends the offer. On the iPhone the system's word that its zone or its
clock changed, which it also gives at midnight, is such a step at once, so the words' light ends then.

| The service says | The take |
|---|---|
| `ended` `cut` with `idle` | ends; the words stay. Talk says it stopped listening. |
| `ended` `cut` with a refusal of the next slice | ends; the words stay; §4 says why. |
| `ended` `cut` with `paused` or `restarting` | ends; the words stay; Talk says it is not available now. |
| `failed` `provider_failed` after `started` | is bridged (§5.5). After `end` was sent it is not bridged: it is the session's last message. |
| any other `failed` after `started` | ends; the words stay; §4 says why. |

### §5.5 A connection lost

A connection is lost when it closes or errors without `ended` or `failed`, and when the device's
own check says it is dead: audio waiting to be sent passes `LIVENESS`, or on the iPhone a ping goes
unanswered that long. A lost session, and one the table above names, is *bridged*. A first session
lost before its `started` is not: a slow open recorded nothing, a quick open drops what it kept, and
the take ends as §5.1 step 3 ends a refused one.

1. The microphone stays open. The device keeps what it captures in memory, at most `BRIDGE_WAIT` of
   it, and opens a new session under a new `callId`, added to the mark.
2. A new session refused `concurrency_exhausted` is tried again every `BRIDGE_RETRY` within
   `BRIDGE_WAIT`, under the same `callId`: the lost session holds its place until the service has
   cut it and settled it. A session that received audio is cut about `LIVE_QUIET` after the last
   frame it received; its tail then takes the forced commit, up to 1 s, the wait for the last words,
   up to the service's `LIVE_CLOSE_WAIT`, and the provider's close, up to 2 s. One that received no
   audio is cut only when its ping goes unanswered, the service's `HEARTBEAT` and `LIVE_PONG` after
   `started`.
3. When the new session answers `started`, the device sends what it kept, then the live audio. A
   take that ends meanwhile, by the person or any other cause, is answered the same way: the kept
   audio is sent, then `end`. Leaving the foreground is the exception (INV-3, R-8): the kept audio
   is dropped, the new session's opening is closed and the take ends with the words it has.
4. With no `started` within `BRIDGE_WAIT`, or on any other refusal, the take ends with its words.
   A new session lost before its `started` is bridged again within the same wait, whether or not
   the take has been ended meanwhile.
5. Every lost session is read, whether or not it said `started`: its `text` comes from
   `GET /v1/calls/{callId}/result`, every `RESULT_POLL` while the service answers that the session
   is still open, and replaces that session's part of the passage. An answer that the result is
   gone is read once more after `RESULT_POLL` before it stands, and a read that fails any other way
   is made again every `RESULT_POLL`. A session whose result is gone or unknown keeps the part it
   has, its unsettled words saved as they arrived.

- Audio sent into a failing connection and never transcribed is not sent again, so nothing is
  written twice. Words spoken in that moment can be missing.
- A take is bridged at most `MAX_BRIDGES` times; a loss after that ends the take with its words.
- Beside a quick open's (§5.1), this is the only audio a device holds: at most `BRIDGE_WAIT` of it,
  in memory, during a bridge.

### §5.6 Recovery

When the journal room opens or returns to the foreground with no take in memory, or a take ends
with its mark standing, and a mark exists, the device recovers it, once it has pulled the journal's
scope whole since the app or the page started: a copy stored before then may hold a page another
device has changed since. A recovery never starts while a take is in memory and has not ended, nor while one is under way, nor while
the phone's account is changing or the room is held for it, a discard of a closed account owed among them.

- A mark whose day is no longer today, by the phone's offset at that step, or that names no session,
  is cleared and nothing is written, at the recovery's start and at any answer after the day has
  ended. A mark is a row of the replica that ran its take, so a device reads only the mark of the
  seat it holds.
- Otherwise the device reads the result of each marked session heard from within `RECOVER_FOR`, as
  §5.5 step 5 reads one. A session that answers with its text has its part replaced by it; one
  whose result is gone or unknown keeps its part.
- It writes only while the page's text has the mark's digest; the mark's lengths then say where
  each part stands. Otherwise it changes nothing but the mark. A mark whose head, blank line and
  parts do not give that page back byte for byte is no take's: it is cleared and nothing is written.
- A take's words that have joined the account's page (engine A.3) stand in a page of another digest: what a take cut
  off then had saved stays, and the words still arriving are not recovered.
- A session's answer is stepped over the page as the editor has it saved (R-16): typing that waits
  unsaved is saved first, taking no hold and leaving the keyboard alone, so typing wins. Where that
  save does not commit, the answer is read again after `RESULT_POLL`. A write of the page is read
  into the editor at once, whatever its focus, the caret keeping its place in the text, on a
  character's edge.
- An answer whose step cannot read the store is a read that failed: it writes nothing, and the
  result is read again after `RESULT_POLL`. A wake whose read fails is stepped over the page last
  read, so a store unreadable until `RECOVER_FOR` has passed gives the session up as above.
- It clears the mark once every session has answered or `RECOVER_FOR` has passed for it.
- When the store says a write of its own or an Undo's did not commit, it is as it was before that
  write, and reads that session's result again. It reads only by the mark the store holds: when
  that mark names other sessions it starts again from it, reading again no session it already
  has a read in flight for, and with none it ends.
- It never opens a session and never records, and it writes nothing once a take has begun on the
  device.

- **INV-1.** A device writes no audio to storage and holds none in memory beyond §5.1's quick open
  and §5.5.
- **INV-2.** On the device that runs a take, nothing but the take changes the page's text while it
  runs, and only settled words are saved, but for the words §5.4 steps 2 and 3 and §5.5 step 5 save
  as they arrived. A change another device makes to the same page meanwhile meets the take's saves
  as it would meet typing: each save goes with the page it was spoken over, and both edits
  stay (engine §6.11).
- **INV-3.** A device sends audio only while a take is running and the app is in the foreground.
- **INV-4.** Nothing of a take is logged or reported: no audio, no level, no word, no `callId` and
  no pass.

## §6 What a person sees

What a person sees on the iPhone is built from [Journal Talk's design](../design/ios/journal-talk.md)
and its boards, marked ✅ Ready for dev. A refusal is said in the room's band, in one sentence, never
in a sheet or an alert. (R-12) While a take runs the Talk line holds no word; its state is given to
the screen reader and written nowhere on screen. (R-19) While the iPhone app is not active, today's
page shows a take's page as saved (§5.3).

The design MUST draw, for the iPhone and the web: a tap, a hold, its lock and its release; a quick
open listening from the press, and one refused after the microphone opened; a slow open's
connecting; listening with words arriving;
unsettled words told apart from settled ones; ending; the last minute; on the web, Undo of a take; a take that
ended by itself, for each cause §5.4 names; a bridge, which SHOULD be quiet; every state of §4; and
each at the largest text.

## §7 The web

The web's Talk behaves as the iPhone's (R-6), drawn from [its web design](../design/web/journal-talk.md).

- It captures with an audio worklet (`web/src/products/journal/talk/pcmFrames.worklet.js`), converts to the door's
  format in the browser, and runs the same domain code against the same stories
  (`web/test/products/journal/domain/talk.test.js`). On a slow open the microphone is asked for only
  once every check of §4 has passed; a quick open needs the browser's permission for the microphone
  to read `granted`
  already. The audio context is made in the press, the gesture a browser lets it start in. A browser
  that does not let audio start while a finger is still down takes a touch on Talk as a tap, with
  no hold.
- A take runs in one tab. The tab takes a Web Lock named for the day's page before it writes the mark, and holds it
  until the take has ended and its own recovery of the mark with it; a recovery and an Undo in a tab that runs no take
  hold it too. Another tab shows Talk as running elsewhere, takes no typing on that page while the lock is held, offers
  no Undo, recovers nothing, and recovers once the lock is let go. A press or an Undo in a tab that cannot take the lock
  is busy; the press lets the microphone go, and the Undo writes nothing.
- The journal's scope counts as pulled whole since the page loaded only by a pull asked after the page's sync engine
  started, its own or the leader tab's, which tells every tab (engine.md §7.8, §7.9); a cursor stored before it does
  not count.
- A browser cannot ping. It notices a live session that died silently by its backlog alone, a send still unsent after
  `LIVENESS`, until the live door sends a heartbeat (roadmap node `live-door-heartbeat-a-browser-can-read`).
- The screen is kept awake while a take runs, where the browser offers a wake lock. Escape stops a take from anywhere
  in the room; the tab hidden ends it (`background`).
- Words not yet settled are drawn on the page's paint layer and are not part of the field, so assistive technology
  reads the settled page; the Talk line says its state as a label.
- `POST /v1/journal/transcribe` answers `410` `client-update-required` before authentication, as gym's retired routes
  do. The backend holds no transcriber, voice ration or provider key (AI service I-8).

## §8 What the backend does

It signs a pass for `journal.talk` at the pass door, under the rules of every other use. It logs
one line for each, as the Coach engine §10 says. It holds no route of Talk's own.

## §9 Testing

- **Stories.** `packages/api-contract/journal/talk/pauses.json` gives frames of samples and their
  energies, and sequences of frame energies and the frames after which a commit is sent: made-up
  ones for each clause of the rule. Recorded ones from a quiet room, a car, a café, earbuds and a
  whisper join the file when the floor is revised (§12). `takes/` gives scripts: the person's acts,
  the service's messages and the connection's faults in, and out the frames sent, the page's text
  and the saved text after each step, the mark, and how the take ends. They cover every row of
  §5.4's table, each clause of §5.1's quick open, each step of §5.5 and §5.6, a turn that settles
  out of order, an empty turn and a take across the page's size limit. `saves.json` gives
  `SaveSpoken`'s decisions in the journal
  corpus's forms, and the journal corpus's `page-actions.json` holds typing that keeps `spoken`.
  Each language runs every file, and a story lands before the rule it pins.
- **The service played.** No test in CI calls the AI service or a provider. Tests play the live
  door from `packages/api-contract/ai`.
- **Through the real door.** Before a product screen depends on it, each surface drives a take
  through the pass door and the AI service on a local stack with a played provider: a take that
  ends, one cut by the allowance, one bridged, one whose connection dies silently, and one recovered
  after the process is killed. Each checks one settled charge a session and that no log holds a
  word.
- **On a device.** A take against the real provider on a physical iPhone is part of the AI
  service's billing check, with spending the owner authorises.

## §10 Observability

- Events, with no word of the person's:
  - `journal_talk_refused`, with the row of §4 that held, its code, whether it came `before` the
    take (no live door had opened, a quick open whose `BRIDGE_WAIT` ran out during its check among
    them) or `during` it, and `open`: `quick` where the microphone had opened at the press (D-7),
    `slow` where it had not;
  - `journal_talk_started`, with `open`, and `wait`, the time from the touch to `started`, the check
    included, as `0-0.5`, `0.5-1`, `1-2`, `2-5`, `5-10` or `10+` seconds;
  - `journal_talk_ended`, with `pressed` (`tap`, `hold` or `lock`, D-6; assistive tech's presses are
    taps), `open`, how it ended (or that a change of account forgot it), its code, its length in
    seconds as a bucket where the microphone ever opened, its turns, the commits it sent, its bridges
    and its failed reads of the page as counts, and what began each bridge. On Android a take that a
    change of account ends is told of once the change is made, and so as nobody's;
  - `journal_talk_undone`, on the web alone, with what the Undo did: took the take's words off the page, or not, and why,
    `busy` where another tab's take held today's page;
  - `journal_talk_cancelled`, for a press the person lets go before its take opens, with the step it was at: on the
    web, with Stop, Escape or the lift of a hold, waiting for the journal's copy, the check of the account, or the
    browser's question on the microphone; on the iPhone, with Stop or the lift of a hold, the check of the account. A
    press the app's or the tab's leaving, the room's leaving or a change of seat lets go tells nothing;
  - `journal_talk_band`, for the band's action: the iPhone's Update and Open Settings, the web's Reload and Start (the
    press a browser that wants one more asks for); a band dismissed tells nothing;
  - `journal_talk_recovered`, once the store has said whether it took the last step's saves, with how the recovery
    ended and, as counts, the mark's sessions, those whose words were stepped, those whose result was gone or unknown,
    and its writes of the page;
  - `journal_talk_recovery_waiting`, once a process a reason, while a mark stands, the device is signed in and no
    recovery has begun: the journal's scope not yet whole, or a session the server does not take.
- Sentry, under static names: `ai-pass`, `ai-call` and, for the live door, `ai-live`, as the AI
  client reports them, a live socket lost with no last message never among them: the take counts it as a bridge's
  cause; `subscription_read` for a subscription read that failed as no one expects;
  `journal-talk-access` for a defect at the press that its read has not already reported, and for
  an AI door the client could not read while the backend answered; `journal-talk-capture` for a
  microphone or conversion failure; `journal-talk-save` for a save of a take or a recovery refused or
  failed, `journal-talk-read` for a take's or a recovery's read of the page that failed, and
  `journal-talk-send` for audio a take could not send; `journal-talk-recover` for a result that could
  not be read as it should have been, among them a session that said `started` on this device whose
  result stands unknown or gone, and for typing that could not be saved before a recovery's answer. On
  the iPhone a refused upgrade of the live door that the client does not read as a defect is `api_request_failed` with
  its status on `/v1/calls`, and a 400, a redirect or a second 401 is an `ai-live` report. A browser cannot read an
  upgrade's status: the web's client tries a refused upgrade once more, reports a second as `ai-live` (`upgrade`), and
  reads it as a lost connection, which ends a take that never opened as busy, told with the code `upgrade_refused`. A
  guarded save that found the page changed
  is a refused save. A refusal a person can act on is an
  event and never an Issue.
- Each surface lists these in its observability document, and the iPhone's telemetry allowlist
  gains the AI service's routes.

## §11 Values

| Name | Value | Whose |
|---|---|---|
| `TAKE_MAX` | 10 min (R-2) | Talk's |
| `HOLD_MIN` | 0.5 s, the system's long press | Talk's |
| `LOCK_TRAVEL` | 64 pt on the iPhone; 54 px on the web, one step of its rail | Talk's |
| `FRAME` | 100 ms: 2,400 samples, 4,800 bytes | Talk's |
| `PAUSE` | 7 frames | the pause rule's |
| `MIN_TURN` | 10 speech frames, the service's 1 s | the pause rule's |
| `SPEECH_MIN` | an energy of 10,737, which is −50 dBFS | the pause rule's |
| `LIVENESS` | 2 s, under half the service's `LIVE_QUIET`: the phone gives a stalled session up, within twice `LIVENESS`, before the service cuts it | Talk's |
| `OPEN_WAIT` | 15 s, over the service's `LIVE_OPEN` | Talk's |
| `BRIDGE_WAIT` | 10 s, the service's `LIVE_BURST`; also the most audio a quick open keeps, and its wait for `started`, since the service reads no further ahead of `started` | Talk's |
| `MAX_BRIDGES` | 3 | Talk's |
| `BRIDGE_RETRY` | 2 s | Talk's |
| `END_WAIT` | 15 s, over the service's `LIVE_CLOSE_WAIT` | Talk's |
| `DAY_MARGIN` | 5 s: how long before the phone's midnight a take's day ends, so that a save ordered at its last deadline commits inside the day when its timer is late | Talk's |
| `RESULT_POLL` | 5 s | Talk's |
| `RECOVER_FOR` | 10 min from when a session was last heard, the service's `RESULT_LINGER` | Talk's |

## §12 Gaps this build closes

- The floor of §5.2 as written stops counting speech once no whole quiet second is in the last ten,
  so in long speech with only short pauses words settle at the service's `MAX_TURN`, and none is
  lost. The release keeps it as written (R-24). It is revised after the release from real takes
  (roadmap node `revise-the-pause-floor-after-the-release`).

## §13 Rulings

| | Question | Ruling |
|---|---|---|
| R-1 | Whether words appear while a person speaks | They do. The approved boards for a finished recording are replaced. (2026-11-17) |
| R-2 | How long one take may run | 10 minutes. (2026-11-17) |
| R-3 | What Talk says about the audio | Replaced by R-18. (2026-11-17, replaced 2026-12-05) |
| R-4 | Talk signed out | The button is shown and opens sign-in. Brand canon's rule that Windmill One is never shown signed out takes this exception. (2026-11-17) |
| R-5 | The app leaves the foreground during a take | The take ends and its words stay. Talk never records in the background. (2026-11-17) |
| R-6 | The web's Talk | The same behaviour through the AI service, built after the iPhone's and before the backend's transcription model shuts down on 2027-02-26. (2026-11-17) |
| R-7 | Which path the iPhone takes to the model | The AI service's live door, not the backend's route. (2026-11-17) |
| R-8 | Audio kept during a bridge when the app leaves the foreground | Dropped. R-5 reaches it: audio is sent only while the app is in the foreground, and up to ten seconds of words can be lost. (2026-11-28) |
| R-9 | Which microphone records when Bluetooth earbuds are worn | The earbuds'. (2026-11-28) |
| R-10 | When the microphone is asked for | Only after every other check has passed: sign-in, connection, Windmill One and the allowance. (2026-11-28) |
| R-11 | The screen during a take | Kept awake while a take runs. (2026-11-28) |
| R-12 | Where Talk says why it cannot start | In the room's band, in one sentence. No sheet, no alert. (2026-11-28) |
| R-13 | A person without Windmill One, where the phone cannot sell it to them | The band says "Talk is part of Windmill One." with the dismiss: no offer, no price. Where the account may buy Windmill One on the App Store (subscriptions INV-12), the press opens the store door, the Windmill One screen, and no band, as 03.26P draws it. (2026-11-29; the store door, 03.26P of 2026-11-28, once the iPhone had one) |
| R-14 | An Undo that could not write because the page changed elsewhere | The band says "Couldn’t undo. The page changed." and the words stay, no longer lit. The web's alone since R-25. (2026-11-29; the web alone 2026-12-24) |
| R-15 | The journal room is left, or a sheet covers it, during a take | The take ends as Stop ends it and its words stay; Talk listens only while its Stop is on screen or the finger holds Talk. (2026-11-30; the hold added 2026-12-12, R-21) |
| R-16 | A recovery's answer arrives while the page is being edited | Unsaved typing is saved first and wins; a recovery's write is read into the editor at once, the caret keeping its place in the text. (2026-11-30) |
| R-17 | A first press of Talk on a first run | A press that begins a take lifts the first-run notes, as the first keystroke does; one refused, or ended at once, retires nothing, and a sheet it opens lifts the ink notes as any sheet does. (2026-12-01) |
| R-18 | What Talk says about the audio | Nothing, on any surface: "Windmill keeps no audio. The service that writes it down keeps it for 30 days." leaves the product. The privacy policy says it and names the service. The microphone permission text says only what Talk uses the microphone for: "Talk uses the microphone to write what you say on today’s page." (2026-12-05) |
| R-19 | What the Talk line shows while a take runs | No word: the spinner while connecting and finishing, the level and the take's time while listening, dim while a connection is bridged. Its state is given to the screen reader, as the line's accessibility label, and never written on screen. A refusal, and a take that ended by itself, keep their one sentence in the band (R-12). (2026-12-05; held on 2026-12-12, when the line moved into the bar's row) |
| R-20 | The web's live Talk | Its boards, Journal · Web 03W, are approved, with "Talk is part of Windmill One." on the web as R-13 says it on the iPhone, the web's own wordings, Escape stopping a take, and a screen wake lock held while a take runs. (2026-12-05) |
| R-21 | How Talk is pressed | A tap starts a take that runs until Stop. A press held runs a take while the finger is down and ends it when the finger lifts; sliding the finger up to the lock while holding locks it, with a haptic and an animation, and the take then runs until Stop. (2026-12-12) |
| R-22 | When the microphone opens | At the press, when the person has turned Talk on, the microphone is allowed already, this device's last check found Windmill One with Talk funded, and the device has a connection: what it captures is kept in memory until `started` and sent ahead of the live audio, and the first words reach the page a little late. Otherwise after every check, at `started`; while Talk is not on, never: the press asks to turn it on, and the next press opens. R-10 still decides when the microphone is asked for. (2026-12-12; Talk turned on, 2026-12-16) |
| R-23 | The store stays unreadable after a take | The room stays read-only, with a true sentence of its own: "Your words are saved. To write, close Windmill and open it again." (2026-12-01; the sentence 2026-12-13) |
| R-24 | The pause floor for the release | §5.2's floor stands as written. No recordings were made: the owner closed their node after checking Talk on the iPhone (2026-12-12). A pause the rule misses delays when words settle and loses none of them. The floor is revised after the release from real takes. (2026-12-19) |
| R-25 | Undo of a take on the iPhone | None: no Undo in the bar or the band. The words a take added stay lit until the person goes on, and stay on the page. The web keeps its Undo. (2026-12-24) |
