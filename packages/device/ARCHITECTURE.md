# Device — architecture

A phone's app below its screens, in Rust: what a person does is decided and kept here, and a screen draws what a call
answers. Specified in [android.md](../../docs/foundation/android.md) §2 to §5. The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md).

No crate here names a screen, and none but the binding names a phone (D-5). Each is named `device_` and its folder.

| Crate | What it is |
|---|---|
| `device_app` | the composition root: the one `Device`, what a call answers, and the one entry every call passes |
| `device_kit` | what every product stands on: its store on this phone, and a person's local days, by the phone's own zone tables |
| `device_account` | what belongs to the phone and to no product, in a file of its own |
| `device_ai` | one call to the AI service: what is asked, when again and when no more, and the wire: the request, and its answer read as it comes; and the passes it goes under |
| `device_coach` | a Coach turn, for any product |
| `device_graph` | the Graph's geometry: where every step sits, the framing and the captions, bit for bit the web's |
| `device_journal` | the journal's room as a phone draws it: tonight's page, the earlier ones and their echoes, the first open; and the rules of Talk |
| `device_gym` | the gym's routines, movements, the workout under way, the log and the weigh-ins as a phone keeps them, and what its Coach may read and write of them |
| `device_roadmap` | the roadmaps as a phone draws them: the person's list, one roadmap's Board, and what is done to them there |
| `device_testing` | for tests alone: the three services in memory, by their own rules, and a phone whose clock, network and death a test decides |
| `device_android` | the binding: typed values and calls that only delegate, out of which UniFFI makes the Kotlin |

## `device_app`

- **Entry** (`entry.rs`): `Entry::run` is the one way into the library. A panic inside it unwinds, and the call answers
  the `Report` of it (D-13). The panic hook keeps the file and the line and says no word, since a panic's words may
  quote a person's and Rust's own hook writes them to stderr, which a host may put into its log. Outside a call a
  phone's build is as silent; a debug build hands such a panic to the hook that stood before, so a failed test says why.
- **Report** (`report.rs`): the call's name and its `Cause`, and nothing else: a panic's place, or a failure's word, which
  we wrote, with SQLite's own code where it gave one.
- **Turn** (`turn.rs`): what came of a call. It holds what changed, for whoever shows it to read it again, and the reports
  of what failed; the orders, each with the `Lane` it is for; and the lanes that have more to do, which whoever made the
  call steps once each. An act that wrote says so by both, and so does a reading before which something was finished.
- **Device** (`device.rs`): a door for each product, with the phone's clocks and its zone tables. Making it opens no store
  and cannot fail. Zone tables that do not open keep nobody from their stores: `today` then answers none, and the report.
  `hear` takes what came from outside to one lane, `step` does what a lane has to do next, and `moment` reads the two clocks
  for whoever sends a request.
- **PassStep** (`ai_passes.rs`): what a call to the AI service needs before it goes under a pass: the one that is held, an
  installation, a new pass, or nothing more, as that door is shut today. It holds no credential: the phone says whether
  it has an installation, and adds the credentials to the request. A change of account that comes to rest forgets the pass.
- **ServiceLine** (`service_line.rs`): between what is asked of the AI service and the bytes that go and come. It makes an ask
  into a request or the need of a pass, knows the pass a request went under, reads an answer's bytes with `CallAnswer`,
  and lets go of a pass whose allowance is spent. When to ask again is no matter of its own.
- **AiCall** (`ai_call.rs`): one question and its answer as a phone carries it. `next` says what to do now: find a pass, send
  a request, or wait; and it is told what came of that. `Asking` decides all of it, and drops an event that comes again
  or late after `?after=<id>`: only one with a higher number than the last is heard.
- **CoachTurn** (`coach_turn.rs`): a turn of a Coach as a phone carries it, in the same way, over the same line. `device_coach`
  decides, and `step` makes one call of the product, on the lane of its store. The words an answer brings are shown as they are heard,
  so `hear_bytes` may write too. Stop closes no connection: what was sent may have been taken, and its answer is read to
  its end. A call that the gym's service answers is given as `Asks`, and `hear_link` takes in what it said. `CoachProduct` is what a room brings beside its records and abilities: its lane, its reports, its figures, the conversation its question stands in, whether its store was written since it was last asked, and how often the words of its answer were. Words that grow are read again by their conversation alone: each act of a Coach says by `CHANGES` whether it changes them or the product.
- **CoachDesk** (`coach_turn.rs`): the one turn this phone runs. What an earlier process left is taken up once for each person, by
  whichever comes first, and before a new question; the pictures that nothing names are let go of right after. A turn whose end the store did not take is left in the same way. **A change of
  account ends the turn** inside its own step, before a store is asked anything (`AccountDesk::changes_hands`), so nobody
  can forget to, and a turn begins only for whoever the phone is used by. **PhoneConnection** is the network as the driver last said.
- **PhoneConsent** (`ai_call.rs`): the person's answer, read from `phone.db` before the first pass of a call and before each
  sending of words. It is no where the file does not say, or somebody else uses the phone by now. What was sent before
  is still read, since that sends nothing.
- **Door** (`door.rs`): the way to one product. Its store is opened by the first call that needs it, and where it does not
  open that call answers the report, under the name `journal.open`, `gym.open` or `roadmap.open`, and the next one tries again. **So a
  store that is shut shuts no other**, and nothing is done to its file but by its person's word: `try_again` alone says that
  a file is broken, and `set_aside` tries once more, moves its folder away and opens a new store (`store_on_phone.rs`). Whatever a product shows and whatever is done to it
  passes here, so what a person and we are told of an act that ended one way or another stands once.
- **Product** (`door.rs`): what a product has to be for that: how it opens, what it shows and its own words for a report.
  `Performs` is one act of it, what that act makes and what may refuse it, so roadmap's many acts, the gym's one enum and
  Coach's acts, which no rule refuses, pass the same door.
- **Synced** (`door.rs`): a product whose store asks its service by itself. A step of it that fails, or panics, orders to be
  woken after the longest wait between two tries, so no lane ever stops for good. An answer nobody can read is reported by
  nobody: a hotel's sign-in page is one.
- **The journal's calls** (`journal.rs`): the room, a page saved, a page deleted, and whether the note on how to begin
  comes with the room. It stands once on a phone, from the moment the app says that it was seen.
- **The gym's calls** (`gym.rs`): the picture of the gym at one moment, whole or the first of it, a routine saved or deleted,
  a movement saved by itself, and the ids an editor needs. A `TypedRoutine` says whether it is new, so an editor left open
  over a routine that is gone since does not make it again.
- **The workout's calls** (`workout.rs`): a start, the acts on a workout, and the receipt of one that is over. Each act names
  its workout, so one that was meant for a workout since ended changes nothing. The account deletes no open workout, so
  discarding one finishes it first, in two turns; a phone that dies between them is left with a finished one. `now` is the
  clock a workout's instants are measured by, and asks no store.
- **The calls on a workout the account has not taken** (`not_taken.rs`): sent once more, kept as finished, mended or given
  up. Sets that no time of their workout holds go apart from it in a second turn; a phone that dies between the two holds
  them where they were.
- **The log's calls** (`history.rs`): the `History` of a held gym in the zone the phone is in, and a day's weigh-in saved or
  deleted. It is made of what the picture already holds, so it stands on the same moment as the rack and asks the store
  nothing, and only when somebody opens the log. A set of a finished workout is fixed and deleted by the workout's own acts.
- **Coach's calls in the gym** (`gym_coach.rs`): the readings of its room, what is typed there, a conversation deleted, its
  first words answered and a proposal decided. What is typed is kept over the `ChatField` it was typed in, so it goes to
  nobody but the person whose field that was.
- **Coach's turns in the gym** (`gym_turn.rs`): `GymTurn` as a `CoachProduct`, and its two beginnings. `ask_gym_coach` sends
  what stands in a field, for the person the field was opened as, and `take_up_gym_coach` ends what an earlier process left.
- **CoachFigures** (`coach_figures.rs`): what a turn tells of itself as our two figures, once for both Coaches. Each product
  gives its own names (`coach_turn` and `coach_ability`, `roadmap_coach_turn` and `roadmap_coach_ability`) and its own lists:
  a name or a code outside them goes by one word for all, so nothing a model wrote is in a figure. `CoachTurn` keeps the
  events until `record_turn`.
- **The notes' calls** (`notes.rs`): the notes, and one saved, moved or deleted. A `TypedNote` is one text, which the
  products' `NoteText` takes apart, and says whether it is new, as a `TypedRoutine` does.
- **Coach's calls in the roadmaps** (`roadmap_coach.rs`): the same for its room there, and a proposal opened, applied and
  rejected. Opening and applying one finish first what earlier acts left to write, for a proposal is judged over all of its
  roadmap, and applying it writes the parts it leaves itself. Only the person's own press calls it, over the `OpenProposal`
  they read; what was opened before a sign-in decides nothing after it.
- **Coach's turns in the roadmaps** (`roadmap_turn.rs`): `RoadmapTurn` as a `CoachProduct`, and its two beginnings. What a
  question is about, and whether Coach may write there, is read of the store as it is asked: a roadmap that is not on the
  person's own list is only read.
- **Talk** (`talk/`): a press looked into, its take, the live connection, and the last words of a take that was cut off.
  - **TalkDesk** (`desk.rs`) takes one `TalkHeard` a call, whatever happened, and answers a `TalkTold`: `TalkOrder`s to be
    carried out in their order, what the room shows, and when it wants to be woken. It steps the journal's `Takes` and makes
    the saves they ask for. After a panic the next desk begins with everything let go of.
  - **TalkCheck** (`check.rs`): the two reads a press waits for, the plan at the account's service and what is left at the AI
    service, and after every one of them whether the microphone may be asked for.
  - **LiveDoor** (`door.rs`): one session. A sound is given out once the one before it has left the phone, so what still waits
    can be taken back. What a sound or a word is made of is never printed.
  - **Errands** (`errands.rs`) numbers each request, and an answer to a number that nobody waits for is not heard.
  - **TalkPhone** (`phone.rs`) is what the desk asks of the phone: its clocks, who is signed in, today's page, the mark of a
    take. `PhoneAtTalk` answers it from the stores. The lock on Talk is taken before those of the stores, after the account's.
  - `was_let_in`: whoever was let in at the last check is heard from the touch on, and nothing they say leaves the phone
    before the service listens. It is kept in `phone.db` and goes with its person.
- **PhoneHoldings** (`holdings.rs`): what a phone holds that nobody is signed in on, a count for each room, for You to tell,
  and whether an account that signed out left changes on it, for *Where to start?* to say that they come back. A store that
  does not say counts for nothing: what is told of here is told nowhere as a promise.
- **The roadmaps' calls** (`roadmap.rs`): the list, one roadmap, what a delete takes with it, and the acts. The ids of a new
  roadmap and a new step are handed out before the act that uses them, so what is asked twice under one id is made once,
  and the second time refused as taken. The roadmap last open is kept in `phone.db`, and is no roadmap's own. Both readings
  first write what an act left to write, so none finds a roadmap half made. Finishing is a call of its own: where the disk
  is full it is told, and the roadmaps are read all the same. Each reading comes with its `Watch`, and
  `is_roadmap_outdated` says whether it is to be read again.
- An act is done on what it was asked from, `Held` with whose it is, and a store that has gone to another person since does
  not take it. The `End` of its `Answer` (`turn.rs`) is what a person is told, and what we are told is in the turn.
- **A panic inside a store's turn** passes two crates and neither knows the other. The store's own lane
  (`sync_replica_sqlite`) rolls the turn back, opens the file again for the next one and stops at a second panic in a
  row; the entry above it answers the report. A test holds the two together.

## `device_kit`

A `ProductStore` (`store.rs`) is one product's store on this phone: its engine, started, by the registry's own text. A
`DataPlace` is the two folders the phone gives: the one its backup may copy, where the store lies, and the one no backup
holds, where the copy of the store's guard lies. So a restored store finds no copy, or another's, and takes a new name to
the server. A guard's copy that cannot be read is a failure and not a missing one, and one that is no text is another's.

A commit that fails may leave its write in the file, and then its engine takes no more calls. The call answers that this is
not known, and **the first call after it opens the file again and shows what stands**. No write is made twice: a call
that finds its engine stopped was never begun. An opening that fails leaves the next call to try again. A second panic in a row and a
file that is damaged stay stopped until the process ends.

**A torn body the service gives again costs nobody anything.** A call that meets one is answered `Forgets` and has written
nothing. `ProductStore::call`, which every reading, every write, every change of account and every step goes through, has
its scope let go of in a turn of its own and makes the call again. A scope is let go of once a call: one that is torn all
the same, or a disk that does not take the turn, fails the call, and a person hears that nothing was saved. A function a
product hands to its store is `Clone` for this, and one that carries a chosen picture shares its bytes (`PictureFiles`).
What was forgotten waits in `StoreSync` for the next step, which tells it: whoever shows the store reads it again, one
report names the table and nothing else, and the scope is pulled anew. What a person made and has not sent stays. A call
of theirs that forgot has a step follow it (`Product::has_forgotten`).

**Whoever holds a reading can ask whether it still stands.** `ProductStore::read` answers an `Observed` (`watch.rs`): the
answer with the `Watch` over it, which says what it was made from and the last turn it saw, taken as the reading began. The
`LoggedEngine` (`turn_log.rs`) is the only way to a store's engine and keeps the names of what its last 32 turns moved, in
memory. `ProductStore::outdates` asks whether any turn since touched what the reading was made from, and **every doubt says
that it did**: a turn that is not in the log any more or not yet, a store that was opened again, whose engine counts its
turns anew, or a write whose end is not known. So what it calls current is what would be read now, which a test holds over
some hundreds of turns of two phones (`kept_readings.rs`).

Of a `StoreError`, `told` is the word a report names it by, `write_end` is whether the write is not there or not known, and
`is_reported` is whether we hear of it: not of a full disk, nor of a call that a stopped store refused.

**What a phone keeps beside its queue** goes with a person too: a question that is typed and not sent, words on a page that
nobody saved. `OwnRows` (`own_rows.rs`) is what a product says of such rows, and `StoreHooks` asks it as the engine does,
inside the turn that changes whose the store is: which kinds count as work, which end with a sign-out, what two rows under
one key become, and where a row goes once the service has another name for its record. Two texts are never made one.

**What a store asks of its service** is in `syncing/`. The replica decides what is asked and when; `StoreSync`
(`store_sync.rs`) turns that into the few `Order`s (`orders.rs`) a host carries out without deciding anything: send this
request, give that one up, wake me after so long, rest, open a socket, say this over it, close it. It holds what no disk keeps: the requests that are out, by their
numbers, and the moments nobody waits for them any more. There are two ways, each an `Exchange` (`exchange.rs`) with one
request at a time: what is sent, a hello or a push, and what is pulled. Neither waits for the other.

- A step does one turn of the engine that writes at most, and says whether another is to follow. So a person's act waits
  for one turn and never for a whole answer.
- **An answer to a pull is taken in a few rows a turn,** each turn a transaction that is told of, so the room fills as
  it comes and a kill between two loses nothing: what is in stays, and the next pull asks from there. What is to be sent
  goes before the next of those turns.
- An answer is read outside every step (`ProductStore::receive`), since one to a pull may be megabytes long. A host reads
  it beside the store's lane, and then says to the lane what it read.
- **When to pull is the replica's**, as `next.pull` says after each turn. Woken, by an app that comes to the front, a
  network that is back or an account that changed, it pulls at once; in front with nothing to call it, every five
  minutes, beside the live connection too; behind, never.
- **One socket tells of a change as it is made** (`LiveSocket`, `live.rs`). The replica says whether one is kept
  (`next.live`); it is kept while the app is in front and has a network. A message is one turn, in the order they came,
  and what a person wrote goes before the next of them. Whatever an account change or a leaving closed says nothing
  more: every word of a socket is held to its number, and each message is taken in under the account it was opened as.
- **A socket has broken** where it ended of itself, did not open within 60 seconds, or said nothing for 10 seconds after
  a ping, which goes out after 25 seconds of silence. The store pulls once, and the next one opens after a random wait
  below a bound that doubles from a second to 30, and begins anew after one that stayed open for 30 seconds. Nothing
  shortens that wait. One that was closed because nobody wanted it opens at once when it is wanted again.
- **Messages that wait are bounded** at 256 and at a megabyte, and one at 128 KiB. Past that the socket is closed and the
  scopes are pulled, which brings the same rows.
- A refused session and an app too old need no rule here: the pull that follows the first broken socket hears it, and the
  replica wants no socket any more.
- **What is not here says why** (`Awaits`, `awaits.rs`): a pull may still bring it, there is no network, the person is not
  signed in any more, or the service has no more answers for this version of the app. The network is the host's word
  (`NetworkGone`, `NetworkBack`); the rest is the replica's. A step tells of a change when the reason changes, so a room
  that shows it is read again. Known: with a network and a service that does not answer, it is still *may come*.
- **The end of a first pull is told, though it brought nothing** (`Decided::arrived`): a new account is empty, and no
  record that moved would say that this is all of it. Whoever shows *still coming* reads again then. No later pull is told so.
- **What is held back says so** (`ProductStore::is_held_back`): something keeps what a person wrote from their account,
  be it one of those reasons or a service that took nothing the last time it was asked. What is merely on its way is not
  held back, so nothing flickers while a set is sent. Signed out there is no account to be missing from. A gym then marks
  the workouts of which the account lacks the workout itself or a set (`UnsentWorkouts`), and reads for it only then. It
  asks the queue what is pending, so beside 300 workouts one that waits costs under a millisecond on an M-series Mac.
  The sets of the workout under way are marked at every drawing of the gym, so for them (`UnsentSets`) it reads what waits
  of those sets and nothing else of the queue.
- **A scope that somebody else shows is asked for as long as it is open here** (`ProductStore::follow`, `let_go_of`). The
  replica follows all of the person's own by itself. It knows only its live subscriptions, so an engine that opened the
  store subscribes again to what is open, and once lets go of the rest: what a killed process had open, and what came
  with the copy of another phone.
- **Nobody may ask too** (`Speaker`): with an account the request goes with its credential, and signed out it goes
  with none, for what somebody shows and for nothing else. A phone where nobody is signed in and nothing of others is open asks for
  nothing. Such a request says the scope and its cursor, and names no replica. Its answers come by pulls alone, since a
  socket needs an account.
- **An answer to a request that is not out is let go of.** One that is out is given up once its time is over, once its
  store was opened again, and with every change of its account, also where the same person signs in again. That is this
  host's duty: the replica cannot tell an old credential from a new one. So what every answer is held to is one thing,
  the number of the request that is out: an answer to somebody who left writes nothing, a late *unauthenticated* does
  not end the session that came after it, and the end of a request that was given up is not the end of the next. An
  answer that is in and not taken yet goes with its account likewise. The replica has a check of its own besides: a
  push went for the replica that is active, and a hello was asked under the binding that stands.
- Every deadline is compared, at each step, with the clock that counts sleep: a timer that never fired while the process
  was frozen loses nothing.
- Behind, what is held is released and sent once, and no timer runs for a request that is still to be made. In front, a
  service that is down is asked again after waits that grow to five minutes, drawn at random below that: some 580 times in
  a day for what is sent and as many for what is pulled, and never while the app is behind.
- Of a process that dies nothing here is missed. What was sent and not answered is on the disk under its numbers, and
  goes again as it was.

A `ServiceCall` (`service_call.rs`) is one call to a door of our services beside the sync: its method, its path, its body.
Each product makes its own of them and reads their answers (`ServiceAnswer`), whose faults go by the same three words. The
phone adds the credential. What must reach no log is a `Secret`, whose text form is that word alone.

A `Draft` (`draft.rs`) is what one act writes, all of it or nothing: the `RecordWrite`s it makes and the gestures of
earlier acts it takes the place of, with the fields it is guarded by, what it ends of the queue, its rows on the phone
and whether it is held. A draft may be `calling` a command of the server's instead, `predicting` each write the phone
expects of it. It becomes the replica's gesture by the registry, so a field no registry declares
fails the turn. A draft of changes alone can wait in a row of the phone's, for an act that writes in more than one go.

**What the service refused stands in no record any more.** `Refusals` (`refusals.rs`) are what a product's account did not
take and nobody has let go of, read in the turn of whoever asks, so a room shows them beside what it draws. A `Refusal`
has a scope, the service's own code, and every record the change wrote with all that hung on it; what a person is told of
it is each product's. One that came back after it was let go of tells only what is new in it, since a room that carried
the rest on would say it twice. It is let go of in the write that carries it on (`Draft::letting_go`), so no instant holds
it twice or not at all, or by itself (`ProductStore::let_go`), where a person gives it up. A room hands it out with the
reading it was told by (`Refusal::as_read`), and both take that and never an id, so what came to it since is told on. A
draft that is held, or waits in a row, cannot let go.

`Held` (`acts.rs`) is what a store showed, with whose it is. An act on it ends as `Acted`, whose `Outcome` is the same four
for every product: done, refused by a rule of the product's, not taken by the phone's own replica, or over a record that
this build cannot read. Which rules those are, and what a record says, stay the product's. One that is done answers what
it made, a new step's id, and most acts make nothing.

A `LocalDay` is a day of the calendar that every client keeps, years 1 to 9999, held to the kit's shared cases. A `Zone`
says which one an instant falls on. **The host names the zone and the place of the zone tables; nothing is looked for.**
`jiff`, which reads them, would by itself open the copy in Android's system folder and not the part that is updated on its
own, `/apex/com.android.tzdata/etc/tz/tzdata`, and the two can differ: they do on the emulator of Android 11. So the
app names the file, and a Mac's folder of zones serves the tests.

`PhoneClock` (`clock.rs`) reads the two clocks that a write is stamped by: the one a person may set, and the one that goes
on while the phone sleeps, beside the phone's count of its own starts, which it begins anew with. It is a `Clock`, which a
turn of Coach's asks anew at each of its writes, and a test winds.

## `device_account`

- **PhoneFile** (`phone_file.rs`): `phone.db`, over the plain keyed table of `sync_replica_sqlite` (D-10). It lies beside
  the stores, in the folder the phone's backup may copy (D-17), and holds no secret. A caller meets typed values and
  never a key or bytes. A value this build does not know, as after a step back from a newer one, is read as if nothing
  had been chosen and stays in the file until a person chooses again.
- **Shell** (`shell.rs`): whether the introduction was seen, the appearance and the last room, read in one reading, and
  out of them where the app opens. The rest of what D-10 puts here joins with the steps that write it.
- **WorkoutNotice** (`workout_notice.rs`): whether a person was asked for the workout's notification, which happens in one
  workout alone, and the workout whose notification they swiped away.
- **Coach's setup** is a row for each seat, by the handle of its replica: that the person answered Coach's first words in an
  empty gym, or sent them away.
- **The journal's note** on how to begin is a row for the phone: that it was seen. It goes with a copy of the phone and stays
  when a person leaves, for it teaches the app and tells of nobody.
- **ShutDoor** (`shut_door.rs`): that signed-out AI was answered `anonymous_ai_unavailable`, by the day of UTC and the
  version it was answered to. While both are the same nobody asks again (D-21).
- **AiPhoneCopy** (`ai_answers.rs`): whether Coach, Talk and Echoes may use an AI service, by the rules and the shared cases
  of `packages/api-contract/ai-services`, all six files of them. Each feature holds one of three: what the account said,
  what was given signed out, or what waits for an account, so none is two at once. The answers outlive every sign-in and
  sign-out; what was mirrored from one account decides nothing for the next. Answers that cannot be read are none, so
  nothing is on and the person is asked. `AiAnswers::ask` is the question a use raises, `AiAsk::chosen` what a choice says.
  `AiStanding` says whose the answers are with them, so a page that waits for them decides by nothing else.
- **AiExchange** (`ai_exchange.rs`): what goes between those answers and the account's door, a request at a time: the
  account's are read first, then what waits is written. A door that fails is left alone until the person answers again,
  the account is at rest again or the network is back. A write that the door will not take, whatever comes, is not sent
  again in the same process and holds up no other. The person's answer stands on the phone all the same, and the page AI
  services names it (`refused_features`): Coach and Talk go by the phone's answer, and echoes are made by the account's.
  `Device` holds it in a lock through each change, and seats it in the
  same turn as the events, where a change of account comes to rest: whose the answers are is written with the answers.
- **AccountCall** (`account_call.rs`): the calls to the account's own doors, and what any of their answers may refuse alike.
  The report of an answer of Coach's goes through the same doors, with a session or without one.
- **SignInMethods** (`sign_in_methods.rs`): how the account is opened, read from its own answer, and what came of taking a
  provider away. One that is not there is gone, as was asked.
- **Plan** (`plan.rs`): what the account holds of Windmill One, from whichever shop, read from its service's one answer. It
  is held to every example of `packages/api-contract/subscriptions/subscription.json`, and is asked three things:
  - `has_windmill_one`: whether what Windmill One gives is on. Talk asks it anew at each press.
  - `standing`: what the person reads of it, at a moment that the caller passes. `others` says the same of each further
    purchase, `is_paid_twice` whether two of them take money, and `waits_for_payment` whether a period has begun that no
    shop has said is paid. AI then runs on the free allowance, where the AI service says so too.
  - `charge`: what becomes of the payments once the account is deleted: nothing, the shops that go on charging, or the one
    that charges no more since the person has cancelled.

  A shop or a state that this build does not know is no fault of the answer's. Whether Windmill One is on is known all the
  same, the standing is `NewerAppAlone`, and an unknown shop leaves the charge open, since it may charge too. An answer in
  a wrong form is no plan, and `AccountAnswer::needs_newer_app` tells it apart from one that may come yet.
- **GoogleDoor** (`google_door.rs`): the way through Google's door, a step at a time: a nonce of the account service's,
  Google's sheet with it, and the statement, which the service takes once. A nonce that has run out begins the way again,
  once. Whoever adds the door stays who they are: a session in place of `attached` is an answer nobody can read. Its calls
  meet the real service in `tests/accounts`, with Google's part played on the machine.
- **AppleWalk** (`apple_walk.rs`): the way through Apple's door, out of the app into a browser and back by a link. It orders
  one step at a time, and none before what it needs is on the disk: the attempt before the browser, the code before it is
  sent, the ticket before its question. The phone writes the attempt into its sealed file and gives it back to the next
  process (`resumed`), which goes on at the same step. Any app may open such a link: an `error` is a word to whoever waits,
  and a code the service does not take leaves the walk waiting for its own. Whether a code is late is the service's to
  say; the phone's clock only clears away what nobody came back for.
- **The restore key** (`restore_key.rs`) opens the account on its person's next phone (android.md §7.2). Google's services make
  it, hold one for the app and carry it over. What they are asked, in WebAuthn's words, and what is read of their answers is
  in this file alone, and nothing of it is ever said to the person.
  - **The note** (`KeyNote`) in `phone.db` says what of a key has been here: none; one that came along with a copy of the
    file, before any session has been here; a loose one, which no session here stands behind; one that is begun; one that is
    kept beside the session that is here. `KeyNote::duty` goes by that note, by who is named here and by whether they have a
    session, and is the one place that decides what is to be done: make a key, open the account by it, or let go of it.
  - **AccountDesk::key_task** says so wherever the account is at rest. The app has one task out at a time and asks again once
    it is over, where the account came to rest meanwhile. After a kill it answers from the same note.
  - **KeyMaking**: a key begins with its challenge in the note, in the place of whatever the note said before, since the
    phone loses its last key as it makes the next. Only the service's `204` to that very key makes it *kept*. So a phone that
    dies at any step makes another, and an answer that comes after the next sign-in, whose session keeps none, notes nothing.
  - **RestoreDoor**: the way in, a step at a time. The key first signs words of the phone's own, which says without any
    service whether one is here and whose. Only the key of the person who is named asks for a challenge and is shown to the
    service. A refused one becomes loose; after anything else that goes wrong the next start tries again. The session comes
    out of `end_restore` alone: to sign in by as any other, or to be ended where its person was quicker by hand.
  - **A phone comes in by a key once.** Every sign-in makes the note loose before a store hears of it. So a phone whose
    session is refused lets go of its key and asks no service. A session that was saved as the phone died is taken up at the
    next start, where the note still says *came along*. A copy of the file may come in only by a key that was kept, or that
    had come along and opened nothing yet.
- **AccountDesk** (`account_desk.rs`) is where the phone's one change of account at a time is made. The order of it over
  three stores is the replica's (`account_change`): the desk reads where each store stands, takes the next step, and reads
  again. So a process that died after any step goes on by the same steps, and the desk keeps nothing on the disk. What no
  store can give it stands still for (`Standstill`): the services' first hellos, a credential to delete, the person's word.
  One that stands still for nothing in a hundred steps goes round: it fails, is told, and waits for the next start.
  - Whoever comes back to a sign-in that was cut short is asked again. An answer lives as long as the process it was given
    in, and holds for the work that was counted when it was given: anything since is asked about with the rest.
  - A service that does not answer holds up a sign-in only where its store holds work, for that work may stand beside
    records the phone does not know of.
  - A sign-out first ends every hold and lets the services take what they still may, for `SIGNOUT_FLUSH` at most, which the
    phone times. Then it asks one question, also where nothing would be lost. An account whose credential fails leaves the
    same way, and is told what waits.
  - The answer to it is kept in `phone.db` before the first store leaves (sync-client.md §3.7), and from then on goes
    before anything else that is asked of the desk, in this process or the next. It is of the work that was counted. While
    the seat still holds the account, every store is looked at again before a Discard, and work that came since is asked
    about; once the seat has left, it stays under the account's name.
  - **Nothing is asked of a service** from the count on until the sign-out is done or the person stays, and as little while a
    refused sign-in is undone: nothing is sent, and nothing pulled. What is out is given up before the count, and an answer that still comes changes nothing. The
    service may have taken it all the same: a Discard is of what this phone holds, and no sentence may say more. The desk
    decides before every step whether the services may be asked. Whoever stays has all three stores go on by themselves.
  - A store that was left owes a clean-up. The phone takes down what it shows of that product outside the app, says so, and
    only then is the store's log emptied and the debt struck off. So a process that dies between them does it again.
  - A deletion goes before anything else likewise, and is told apart by what `phone.db` holds of it. *Asked*: its service may
    have closed the account and may not, so nothing of it is touched, nothing is asked for it but this, and `Resume` looks
    into it. *Closed*: the service said so, and the account leaves every store whole, whoever goes on with it and whatever
    else is wished. The files that were set aside go once every store is done, then the logs, and the note last.
- **Closing** (`closing.rs`): a deletion until its service answered, a call at a time, and what each answer proves. It
  closes the account by a `200` alone, and says what the person can do where there is none (`NotClosed`). Whoever's session
  has ended on the way counts as one whom a service refused (`AccountDesk::signed_in`), and signs in again.
- **PhoneStores** (`phone_stores.rs`): the three stores by the names of their products, the seat first, and what the desk
  asks of one. All three open before anything is changed; the app names the one that does not. `is_work_kept` asks each of
  them for changes that an account which signed out left here, those nobody answered and those that were refused.
- **SigningOut** (`signing_out.rs`): a sign-out until its answer is kept: what was counted in each store, and whether that
  is still all there is.
- **JoinQuestion** and **SignOutQuestion** (`questions.rs`): the one question of a sign-in, with what it is asked of and what
  joins either way, and that of a sign-out. The first counts records by type, the second changes that wait and changes that
  were refused. Both count typed texts one by one, each text that waits among them, by `ProductStore::drafts`.
  **DeletionQuestion** is what goes from this phone with an account that is deleted, by the same count, and whether a file
  was set aside here. Nothing is held still for it, so whoever shows it asks again. It also says whether what was typed is
  the account's address.
- **Welcome** (`welcome.rs`): what one service's hello says of an account that is not signed in here yet.

## `device_ai`

What a phone asks the AI service for one call, as [coach-engine.md](../../docs/foundation/coach-engine.md) §4.2 has it,
with no network in it: a caller carries out an `Ask` and gives back what came of it as a `ServiceHeard`.

- **Asking** (`asking.rs`): one call under one id, from its first sending to its last event: which refusals are waited
  out and for how long, which events were heard already, a pass renewed once, pictures sent once more, and how certain it
  is that the service took the call on. A moment is a number the caller passes; a timer may be early or late.
- **Uploading** (`uploading.rs`): pictures on their way, one after another.
- **TurnedOn** (`consent.rs`): a person's leave for one sending. It has no public constructor, only `asked`, and is used
  up by `leave`. An `Ask` with words or a picture in it can be made in this crate alone, and only after a `leave`, so a
  sending nobody was asked about does not compile.
- **Words and WordedJson** (`words.rs`): what a person or a model wrote. Printed, each says its size and no word. Ids
  that open an answer print their type's name.
- **CallRequest** (`wire/request.rs`): one request, made of a sending that was let go: its method, its path, its body.
  The pass is not in it; whoever carries it out adds that.
- **CallAnswer** (`wire/answer.rs`): the answer as it comes, its status first and then its bytes, cut anywhere. A body that
  stops without the event that ends a call is `Lost` however it stopped, and so is a refusal that is not the service's own;
  what breaks the wire's rules is `Unreadable`. What came before stands. One event holds 2,000,000 bytes at most and a
  refusal 64 KB, so a line that never ends is given up there. The shared cases are
  `packages/api-contract/ai/wire/fixtures.json`, and a test names each part of them that is not claimed.
- **Allowance** (`wire/allowance.rs`): what an answer or a refusal says is left, or the service's answer to whoever asks for
  that alone (`heard`): how much of how much, and whether Windmill One pays for it. An `Amount` counts in billionths of a
  dollar, as the wire writes it.
- **LiveMessage, LiveResult and LiveCode** (`live.rs`): what the live door says while it listens, what asking for the words of
  a call that was cut off is answered with, and why one ended. A code outside the list has no name here.
- **PassDesk** (`passes.rs`): the one pass the phone holds, in memory alone and for one `PassUse`: who asks, for which use, at
  which version. It serves while a minute of it is left, counted from before it was asked for. A pass has a number, so two
  calls whose pass expired name the same one and share the next. One that was on its way while the desk forgot goes to its
  own caller and is not kept. A pass states the plan of the moment it was signed, so what is left of a person's AI is
  asked for under a new one (`forget_pass`).
- **InstallationCredential and Binding** (`installation.rs`): what stands for the phone where nobody is signed in, and
  telling the backend whose it is. The phone keeps the credential for good: one that the backend knows no more is not
  replaced.
- **DoorAnswer and DoorFault** (`doors.rs`): what those three doors answer. A code counts with its own status alone, and an
  answer that is not the door's own is `Lost`, or `proxy-5xx` where something in front of it failed.

## `device_coach`

The Coach engine of [coach-engine.md](../../docs/foundation/coach-engine.md) §5 and §6 as a machine without I/O.

- **Turn** (`turn.rs`): `hear` takes in what happened, `next` says the one thing to do now, and `step` makes one call of
  the product, which is one commit (D-11). Between any two of them Stop, a new seat or a lost connection may be heard.
  An ask has a number: it is made once for each, an older one is dropped, and what an older one still says is not heard.
  A product that panics finds the turn already at its end, so no ability runs twice.
- **TurnRecords and Abilities** (`product.rs`): what a product implements. `TurnRecords` keeps the records, the mark and
  the text; `withdraw` is given the question and answers with the `DraftRow` it went back to. `Abilities` answers the
  gate's rules that only a product can, and runs a call: at once, or `Elsewhere`, with the result heard later.
- **ChatDraft and SentPicture** (`asked.rs`): what a person typed and has not sent, as a phone's row keeps it, and a picture as
  a message names it. Both rooms keep them, and show a draft as a `TypedQuestion`, with its picture beside it.
- **PictureRow** (`picture.rs`): the phone's row of a picture that goes with a question. It reads the bytes a model is sent
  strictly, and holds the crate's edge to `base64`. A row that does not decode is no picture. A `TypedPicture` stands beside
  a question as it is typed: the one that is kept, or a `ChosenPicture`, whose files go into that row.
- **AnswerReport** (`answer_report.rs`): what a person tells us of an answer that they report. It holds as much as our
  service takes, and of a longer one only the answer is cut, which it says.
- **AbilityRefusal** (`call.rs`): why a call has no result: a code of the profile's, and where the product's rule names them
  the id it is about and the place of the change at fault. The model reads all three, beside the profile's sentence.
- **InputSchema** (`schema.rs`): what an ability takes, read from its schema in a catalog. The engine never asks it: a room
  answers the rule of the shape with it. A schema with a word it does not know is none, so no rule of one is passed over.
- **PhoneCatalog** (`catalog.rs`): a product's shared catalog as the library carries it. `build.rs` of the gym and of the
  roadmap cuts the file with it: no ability the catalog withholds from Coach, and of the others only what a turn is built
  from. So a member a phone comes to read is named here first, and what the model is told stays the file's word for word.
- **Profile, Gate, Conversation**: the product's plain data, checked once; what a turn's calls have used up; and what the
  service is told, which lives in memory alone.
- **TurnOver, Access, Told**: how a turn ended and what is left of it, what a person can do about it, and what it tells
  us: codes of closed lists, the profile's own names, and counts.

After a kill a product finds its mark and makes the turn with `Turn::recovered`, which reads one answer at most. It runs
no ability. One whose commit was made and whose round was not is known by what it wrote: `run` is given the call it was
asked in, and with the ability's own id that names the run, so a product writes both into the same commit.

## `device_journal`

What a page is and what it may hold are `product_journal`'s; here is where a phone keeps its pages and what the room shows
of those it is given.

- **Journal** (`journal.rs`): the journal's store, by the registry the contract keeps, which is built into the library. It
  answers the room and takes the acts.
- **PageEdit** (`edit.rs`): a page beside the one it was typed over: what a save writes, and what it retires of the first
  run. **HeldDay** (`held.rs`): the day as the store holds it in the write's own turn, which makes the draft. Signed out
  there is no server to join two edits, so the phone joins them and writes the day whole in the place of its earlier
  saves. Both answer the contract's `page-actions.json`.
- **PageAct** (`acts.rs`): a page saved or deleted or spoken on, and its `JournalOutcome`.
- **RefusedSave** (`refused.rs`): a save that the account did not take, for one with another device's words in it was longer
  than a page may be. No record holds its words, so the room shows the page with them joined in, by the shared text merge and
  whatever its length, and says on which days it does (`Room::refused_days`). The next save of that day writes the page whole over
  what the account has, and lets go of the refusal in the same write (`HeldDay::draft`), so no word is lost and none said
  twice. A deletion lets go of them too, and so does a save that only takes the refused words out, which writes nothing else.
- **DrawnRecord** (`drawn.rs`): a stored record read into the journal's values.
- **Room** (`room.rs`): `tonight` is the page of the day it is asked for, an empty one where there is none, and whether
  the placeholder and the first open's note belong beside it. `Reach` says whether all that the account has is on this
  phone: until it is, nothing is said of a first time.
- **EarlierPages** (`earlier.rs`): the written pages before that day, oldest first, frozen and read in windows (D-8).
- **Echoes** (`echoes.rs`): what the journal service found in one account's journal, in memory alone: which passage of which
  earlier page each page echoes. They are made for the account of the room they are asked of, so signed out there are none
  and no call is made, and no room of another account shows them. `shown` answers those of one page. An echo is among them
  only while the room's own copy of the earlier page says its words, so one whose page is still on its way waits for it,
  and one whose words are gone goes with them. `after` makes the echoes anew from the service's answer to a call. An answer
  that did not do what was asked makes none, and what was known stands.
- **EchoCall** (`echo_call.rs`): the calls to that service: every page read or one, an echo followed or found useful, a page's
  echoes dismissed.

**Talk** (`talk/`) is [journal-talk.md](../../docs/foundation/journal-talk.md) §5 as rules without a microphone, a connection
or a store. They answer the contract's `journal/talk`, all of it: `pauses.json` beside `PauseRule`, `saves.json` beside
`HeldDay`, and every story in `tests/takes`.

- **Takes** (`takes.rs`): what the room has of Talk: the `Take` that a press began, the `TakeRecovery` of one that nobody
  waits on any more, and the Undo that an ended one leaves. Its `step` is the one way to any of them. It is given one
  `TakeInput`, its moment and the `HeldPage`, and answers a `TakeStep`: what to send, the `TakeOrder`s to carry out, the saves
  to make in their order, the page to show and when to wake. Whoever drives it decides nothing.
- **Take** (`take.rs`): one use of Talk from its press until its last words are saved, over its `Session`s (`session.rs`): a
  lost connection begins another one, and the frames captured meanwhile are kept for it. A phone that is left sends
  nothing more, not even what it had captured (INV-3), which a test holds at every step of every story.
- **PauseRule** (`pause_rule.rs`): after which frame the service is to settle what it heard.
- **Passage** (`passage.rs`): the words of a take on its page, after the text that was there before it: the page as it is
  saved, and the page as it is shown with the words that are not settled.
- **TakeMark** (`mark.rs`): the phone's own row beside the page: which calls the take made and how long the words of each are
  on it, so that a recovery puts a call's whole text in the place of what was heard of it.
- **SpokenSave** (`spoken_save.rs`): the one write of both, the page and the mark in one gesture. A recovery's and an Undo's
  are made only while the page is the one they were decided over.
- **StepDesk and SaveLedger** (`desk.rs`): what the parts share in one step. The ledger keeps what each save changed in what they
  believe, so where the store did not take one the next step gives it back (`TakeInput::Unsaved`).

## `device_gym`

What a routine and a movement are is `product_gym`'s, and so is the way an account's words lie over a seed. The room asks
it for its picture. The shared cases let a person put the routines in an order, and `GymAct` answers them; no phone has a way
to it on the screen, so the app has no call for it.

- **Gym** (`gym.rs`): the gym's store, with the movements every account has (`seeds.rs`), which are built into the library
  from the contract's list. It answers its picture and a receipt, takes the acts, and mints the ids an editor needs before
  it saves.
- **GymPicture** (`picture.rs`): the program and the open workout, read in one turn, so no screen shows two moments. Where a
  stored workout is not readable the program is there still, and the picture says that nobody knows of the workout.
  `Reading::First` reads the part that a person sees as the app opens: the routines, the movements, every workout by itself,
  the sets of the open one, and those of the newest workouts back to the last time of each movement in it. It is made by the
  same rules over fewer records, and what it cannot tell is `LogReach::NotReadYet`, never an empty log. Nobody sees less than
  the truth by it: where a movement was not met in the newest thirty, where a phone holds a refusal or may still undo
  something, or where a record is not readable, the whole is read at once.
- **Program** (`routines.rs`): the routines in the order they are stored, beside the catalogue of the same moment. A
  `ListedRoutine` is one as the list shows it, with when it was last trained: the one trained last comes first
  (`LastTrainings` of `product_gym`, which Coach's program is ordered by too). The list counts finished workouts by the link of
  the history, as the iPhone's does; Coach's program counts those started from the routine, as the abilities say everywhere.
  Until the whole log is here the routines stand as they are stored, so no row moves while the log comes in.
- **Catalogue** (`catalogue.rs`): every movement by its name, and the search. `FormerNames` is the phone's own row of the
  names movements went by, so an old name finds its movement before the account has answered the rename.
- **MovementEdit** (`movement_edit.rs`): a movement beside the one its form was opened over. `HeldMovements` is what the
  store holds of them in the write's own turn, and answers what is left to write.
- **RoutineSave** (`routine_save.rs`): a routine beside the one its editor was opened over, with the movements that wait for
  it: all of it is written at once. What the editor left alone is not judged again.
- **GymAct** (`acts.rs`): one act: the five on routines and movements, a workout's start, what is done in one (`WorkoutAct`),
  the usual rest, a note, and what a person says to a proposal.
- **Notes** (`notes.rs`): what a person wrote for Coach, in the order it weighs. `HeldNotes` puts one below another, and
  `NoteSave` is one beside the note its editor was opened over.
- **RestPreference** (`rest.rs`): how long a person rests where a movement has no rest of its own. Only what changed is
  written, and nothing guards it.

A deletion is asked about before it is made and has no Undo here, so none is held back: what is deleted is gone for the next
act too.

- **StoredRecord** (`records.rs`): a stored record read into the gym's values, and a routine's lines written back.
- **GymHolding** (`holding.rs`): what the gym holds in one count of one kind: its workouts, the one under way
  among them, and where there is none the first of its routines, weigh-ins, notes and own movements that there is.
- **WorkoutLink** (`workout_link.rs`): what anybody reads one workout by. The gym's service makes it and ends it, so here are
  the two calls and what the answers to them say. The phone keeps none: a workout has one at a time, and asked for again it
  is the same one.

An edit is guarded by the fields it changes. Loads mean what they say only while a movement is loaded as the form showed, so
an edit that sets them is guarded by the loading as well. The acts answer the contract's `routines-actions.json`,
`catalogue-actions.json`, `training-actions.json`, `workout-plan-actions.json` and `rest-settings-actions.json`, and the
reads what concerns a workout in `training-reads.json`; the tests name what they leave out of each, and why. The notes and
the proposals answer `notes-actions.json`, `proposals-actions.json` and `workout-proposals-actions.json`.

### `workout/`

A workout begins and ends by the server's own commands, `gym.start` and `gym.finish`, and shows what the phone expects of
them until the server answers. Its sets are plain records. Nothing here reads a clock: an act is at the moment of its write,
and a read is told its moment.

- **HeldLog** (`log.rs`): every workout and set, as they are drawn and as they stand without what may still be undone. It
  says which workout is open and closes one that nobody touched for four hours, by `product_gym`'s rule. That is told
  with each read and written by nobody, so a phone that slept, or died, shows the same.
- **HeldWorkout** (`held_workout.rs`): one workout with its sets, in the same two views. **An act is held to its own
  workout.** Of each set the phone has it reads which workout that belongs to, and the rest of its own sets alone. So an act
  still grows with the years, but slowly. With one, three and six years behind it (100, 300 and 600 workouts of 20 sets) a
  set took 0.5, 1.3 and 2.2 ms for somebody signed out, and 1.3, 4.1 and 8.6 while each act read the whole log: both timed in
  turns on one Mac on 2026-12-31, with other builds beside the last three of the seven turns. A start reads every workout,
  for the open one, and the sets of the unfinished alone. A rule that asks after the whole log takes a `HeldLog`: a set
  for a workout that is not drawn, what a person does about one that was not taken, a decision on a proposal, the receipt.
  So **a record that nobody can read stops only what looks at it**: a set without its reps keeps its own workout from
  being changed, and the log from being shown, and no one from logging into another workout. Whether an id is taken is
  asked by its key, whichever workout has it.
- **WorkoutStart** (`start.rs`) freezes the routine's plan into the workout. **WorkoutEnding** (`ending.rs`) finishes it or
  discards one that is over. One workout is open at a time.
- **SetBook** (`sets.rs`): a set logged, corrected or deleted. A set's id and its instant are made in the turn that writes
  it. A `NewSet` holds the `RackSet` (`rack_set.rs`) that was shown, with its number, and is refused where another one waits
  by now, **so a double tap logs one set**. Logged from the notification or the tile it moves the walk on, to the next
  movement that is not done; on the rack the person turns the page. A `SetFix` is over the set as its form was opened, and a load it leaves alone is not judged again.
- **PlanChange** (`plan.rs`): the plan of the workout under a person's edits, over the plan they saw; the edits' own rules
  are `product_gym`'s `PlanRevision`. **WorkoutEdit** (`edit.rs`) names them by their movement, over the line as the person saw
  it, and moves the walk in the same turn. A movement that is made for it is written by the same gesture: both are kept,
  or neither.
- **Walk** (`walk.rs`): the phone's own row of one workout: the order of its movements, the one the person is at, whether
  they have hidden the workout, the numbers they have dialled for the set that waits, and the plan it started with, kept from
  the first change. The dialled numbers are there so that the notification logs what the rack shows, and go with their set. Moving a movement changes the walk alone and never the plan. A walk
  that is missing or not readable leaves the plan's own order. The next start forgets it.
- **OpenWorkout** (`open.rs`): what the rack shows: the sets still to lift with what is aimed at, what the next one starts
  from, by the walk's dialled numbers or `product_gym`'s `Prefill`, whether a movement's line may still change, when the workout closes by itself, and for a person who is signed in which
  sets something still keeps on this phone.
- **WorkoutReceipt** (`receipt.rs`): what was lifted, beside the plan or the last time, the record, and what became of the
  plan. `PlanKeeping` saves that plan into the routine through `RoutineSave`, only while the routine stands as the workout
  started from it. Signed out no routine has a revision, so the phone compares it with the plan its walk kept.

### `not_taken/`

A workout the account refused stands in no record any more: the refusal is the only place that holds it, with every set.
What is read here is made of the refusals each time, so no second copy can differ from them.

- **WorkoutCopy** (`copy.rs`): all that the refusals hold of one workout, each set as it was written last. A refusal that
  cannot be read whole is left to `RefusedChange`, which tells it in one line.
- **NotTakenWorkout** (`workouts.rs`): that copy beside the log: its `Place`, `WhyNotTaken` and what a person does first
  about it (`Remedy`). What the phone sees for itself comes before the word of the account, which may have been true only
  then: a workout refused for an open one waits for nothing once that one is over.
- **WorkoutResend** (`resend.rs`): the same workout on its way once more. **Each draft lets go of the refusals in the write
  that carries them on**, so a phone that dies holds it in one place, and an answer that is lost is asked for again by the
  same call. A whole workout keeps its id and those of its sets, for a refusal spends none. Sets that missed their workout
  keep theirs: they go back into it, by `gym.correctSession` where it is finished, and those outside of its times or of a
  workout that was discarded into one with a new id.
- **NotTakenAct** (`acts.rs`): what a person does about it. A finished workout whose start was refused for an open one also
  goes by itself, as an import; only the refusal of a start sends one, so it goes so once. A set logged at the rack in the
  moment its workout is refused begins the workout again with it, in one write. `Device::gym_picture` sends those that go by
  themselves before anybody sees the gym: one after the other, each in a write of its own, and then reads the gym again. One
  that comes back refused as an import waits for its person, and nothing sends it by itself any more.
- **WorkoutFix** (`fix.rs`): what its form was left with. What the form leaves out is given up, and `trouble` says why it
  would be refused still, with the sets that lie outside.

`RefusedChange` skips every refusal that is told here, so nothing is said twice. A refusal that brought no set the log lacks
stays in its line, with its reason. Where nothing was refused, which is nearly always, none of this reads anything.

It answers what a refusal can say of `recovery-actions.json`; the test names what it leaves out, and why.

### `history/`

What the log shows, made of one held moment and never changed after. Its rules are `product_gym`'s (`MovementProgress`,
`ProgressRecords`, `Volume`); here is what only a phone needs of them. An instant is dated by the zone the phone is in as
the log is opened, and a workout begun ahead of that moment waits for its time.

- **Logbook** (`logbook.rs`): the workouts and weigh-ins that a picture found, kept as they are until somebody asks.
- **History** (`past.rs`): every finished workout as a `PastWorkout`, with its sets, by day.
- **LogPage** (`log_page.rs`): thirty workouts at a time, by days, with the weigh-ins and the **Moments** (`moments.rs`) that
  fall among them: a new best, at most one a week, and a month with a workout in every week of it.
- **FinishedWorkout** (`finished.rs`): one workout beside its plan, and how each set fell off it.
- **MovementRecord** (`record.rs`): a movement's headline, its estimates over a **ChartWindow**, and the sets that were best
  before. **Chart** (`chart.rs`) places dots, months and gaps from 0 to 1, so a screen only draws them.
- **Bodyweight** (`bodyweight.rs`) and **WeighIns** (`weigh_ins.rs`): a day has one weigh-in, and saving it again takes the
  first one's place.

They answer `MovementProgress` and `ProgressRecords` of `training-reads.json`, and `bodyweight-actions.json`.

The last time and the record are among all that was ever lifted, so a workout is read from every workout and set there is.
`HeldGym` (`records.rs`) takes what is drawn from the view the engine keeps between its turns, so a set costs what moved
and not all that waits to be sent. The first whole reading after a start goes through all of it, and so does the second view,
of what stands without what may still be undone, while there is such a thing. `WorkoutLog`
keeps each workout's sets beside it, so none is looked for among all. With 6,000 unsent sets of 300 workouts a set takes
3 ms to write on an M-series Mac, in a release build, and 7 ms to be read again; through the binding, from the tap to the
new snapshot, 11 ms. A test tells the first two, and no phone has. The
log of such a year takes 2 ms to make, a page of it a hundredth of one, a record 0.2 ms and a weigh-in 4.5 ms to write.

### `proposals/`

What Coach or a connected agent asked to change, and what a person said to it. An ability makes a proposal; only
`GymAct::DecideProposal`, which no ability can reach, applies one or turns it down.

- **HeldProposals** (`held.rs`): the proposals beside what they would change, of one reading, with the routines as the
  account last confirmed them. Without an account the stamps of the records tell which proposal a later one or a change
  overtook, as the account will at sign-in. When a proposal was made is the account's own time of taking it, so one that
  still waits to be sent has none.
- **StandingRoutineProposal**, **StandingWorkoutProposal** (`routine.rs`, `workout.rs`): one of them beside its routine or
  its workout. Each says whether it waits, was decided or is out of date, and drafts what a decision writes. What is out of
  date is refused with its reason, and nothing is written.
- **Decision** (`decision.rs`): the server's command with the settled proposal; an Apply predicts the routine or the plan too.
- **ProposedLines** (`lines.rs`): the lines of a change, the loads they may ask for, and the blocks a card lists, as typed
  values that the app words.
- **SentDecisions** (`sent.rs`): with an account, what became of each decision this phone sent. It waits for its answer
  (`Unanswered`), or came back `NotApplied` with why: out of the commands that wait and the refusals nobody has let go of.
- **ProposalBoard** (`board.rs`): the cards, the newest first, each with its standing, which is the records' own, and beside
  that what became of the decision that was sent. One that removes a routine
  says when that was last done, only where the whole log is here.

### `coach/`

What the model may read and write of the gym, and the turn that keeps it.

- **GymAbility** (`ability.rs`): the twenty that Coach has. The phone runs eighteen by itself, one file for each under
  `reads/` and `writes/`; the two proposals over a routine are one. Each is read from its call, a `CallInput` that holds the
  bounds a strict schema cannot state, and answered over a `StandingGym`: one reading of the store, of which a part is read
  only as a call asks for it.
- **LinkCall** (`link_call.rs`): the other two, which make and end the link to a workout. The gym's service answers them, by
  the calls of `WorkoutLink`. `GymTurn` holds the call that waits, and `RunCall` writes it down once it is answered.
- **CoachAnswer** (`answer.rs`): what the model reads, how much of the log it was handed, and a `Draft` that nobody has
  committed. A write whose id stands already is answered by what stands there, and writes nothing. What a call
  makes is named beside its draft; a change to a note or its deletion names nothing.
- **GymCoach** (`profile.rs`): the prompt, the tools, the limits and the first content, read from the contract's files, which
  are built into the library. `admit` holds a call to its name, its seat and its schema, in that order.
- **`documents/`**: the workouts, the program and the proposals in the words of the catalog.
- **Records** (`records/`): an act a file, over `coach_reading.rs`. Each is a `CoachAct`, whose rule is over plain values and
  answers a `Decision`: what it makes known, a refusal among that, and the `Draft`. `TurnMark` is the phone's two rows of the
  turn it runs. `RunCall` commits what a call makes with the call itself on Coach's message, so the message tells of what
  stands and of nothing else, and a call that runs again finds it. Its id is seeded from the message and the call's place; where
  something else has that id already, the call is refused and nothing is written over.
- **GymTurn** (`gym_turn.rs`): both traits of `device_coach` over the phone's store, for one turn. **TurnStore**
  (`turn_store.rs`) holds each write to the person whose turn it is, and keeps what went wrong as a `TurnFault`, which holds no
  word of theirs or of the model's. A write whose end is not known is asked again only where the act finds its own work. It runs
  a `CoachAct` alone, and to apply a proposal is none: that is the person's.
- **A question waits for the whole log.** Until the first pull of the gym has ended, `OpenTurn` refuses with `log-arriving`:
  nothing is written or sent, the question stays in its field, and the turn ends unrecorded with that code. No call asks
  again: the store never lets go of a log that came whole while a turn runs. A pull that begins anew is staged beside it, and
  a sign-in or a restored service, after which the phone's replica is another, ends the turn. Roadmap's Coach asks the store
  the same (`LentStore::is_whole`), but as a call reads: a roadmap comes in a scope of its own, so a question about one that
  is here need not wait for the others.

- **The room's reads** (`room/`): each is one reading of the store, a pure function over plain values, and answers codes that
  a screen words. `RoomRecords` is the gym beside a conversation, in which what a call read or made is looked up as it stands
  now. `RoomConversation` is one conversation in windows: an `AnswerStanding` for each answer, what it made that is still
  there, by `AnswerReading` its line and its steps, and `report` for whoever reports it. `ConversationList` is all of them, the last one spoken in first, each
  with what it `ComesTo`. `ChatField` is a chat's field and the `TypedQuestion` (`device_coach`) in it. A `ChatRow`
  (`device_coach`) holds what stands in the field and, behind it, what was typed on the phone's other seat. That comes into
  the field as it is opened free (`BringForward`), and never into an open one, where the next letter would take its place.
  `SetupPicture` tells a gym nobody has
  used; that the person answered Coach's first words there is a row of `PhoneFile`. A turn that an earlier process left still
  bears the phone's mark: the readings show its answer as one that is worked on, until `take_up_gym_coach` ends it.
  A conversation, the list of them, the proposals and the notes each say whether all is here (`is_whole`); until it is, no
  screen may say that there is none or that one is gone. The setup waits for more, that no later write is known to be missing.

On an M-series Mac in a release build, with 200 conversations of 2,390 messages, one of 400 messages is read in some 47 ms
the first time and 1.3 ms after a write, the list in 0.9 ms, and a window of twenty in 0.6 ms at most. No phone was measured.

They answer twenty of the files of `abilities-3` to the byte. A test names the others, which the catalog withholds from
Coach.

## `device_roadmap`

What a roadmap is, what stands, what a step follows and what is owed are `product_roadmap`'s; here is where a phone keeps
its roadmaps, what the Board shows of one, and what a person does to them there. The grammar of a written plan is the
product's too (`written_plan`).

- **Roadmaps** (`roadmaps.rs`): roadmap's store, by the registry the contract keeps. It answers the list and one roadmap,
  and runs an act.
- **RoadmapReading** (`reading.rs`): the questions of one turn. One roadmap is read with those its steps open and those it
  stands under, by the server's own `Neighbourhood`. Signed in, a second question asks what the server received of each
  record, since a view keeps no receipt. It asks of the whole scope, as the first does: by their names, hundreds of
  records take several times as long.
- **DrawnRecord** (`drawn.rs`): a stored record read into the product's values. **HeldRecords** (`held.rs`): the records
  of one roadmap, whether they are all of it, and its dates. Both answer the `roadmap` cases of `replica.json`.
- **RoadmapList** (`list.rs`): the person's own top-level roadmaps, the last changed first, by the `list` and `listing`
  cases, each with the folder it is read in, and their folders by name, each with how many of the listed roadmaps are in it.
- **OpenRoadmap** (`open.rs`): one roadmap at one moment, with a `BoardRow` for each step, and the steps it has that an
  earlier moment had not. **NewStepLanding**: where a step will stand. **Board** (`board.rs`): what a
  `BoardQuery` keeps of it, in three columns that are frozen and read in windows (D-8), by `board.json`. A query asks
  nothing of the store, so the words being typed cost a fraction of a millisecond. **FoundLine** (`found_line.rs`) is the
  part of a description that the words were found in. **ChosenSteps** (`chosen_steps.rs`) are those ticked on a Board, or
  all of its but them.
- **OpenedRoadmap** (`opened_roadmap.rs`): the roadmap a step stands for, by its pointer or since the step owns it: how far it
  is, whether it can be found, whether it leads back, and the roadmap it stands in where its title alone says too little
  (`roadmap_names.rs`). Every surface has it from the one reading, so none is a mark behind. **OpenableRoadmaps**
  (`openable.rs`) are all that a step may open, as an outline, those that lead back told apart by `product_roadmap`'s
  `BarredRoadmaps`. `PointStep` asks the same before it writes. Two devices may still close a ring between them: whoever walks
  the openings goes to each roadmap once, and a ring is never done.
- **RoadmapGraph** (`graph.rs`): the same moment as a map. It takes the picture of an earlier one of that roadmap while
  nothing but marks has changed, and is refused where the steps go round in a circle or `device_graph` cannot seat them.
- **StepPage** (`step/page.rs`): one step with all that is said of it: the steps on both of its sides, its links, and what the
  person keeps beside it (`step/workspace.rs`), with a note as it reads (`step/note_text.rs`). **StepChoices** are the steps
  it can be linked to, those that would close a loop apart. A **NewStep** (`step/new_step.rs`) is one still to be made with all
  its places, and has the same page and the same choices. `CreateStep` writes it with its links in one write; the pointer to the
  roadmap that it opens lies in another scope, and is left to the note that a pasted plan leaves its rest in.
- **RoadmapDetails** (`details.rs`): what a roadmap says of itself: its guide, the guides of the roadmaps above it, its
  kinds with how many steps wear each, and what one more kind would wear. **ExportedRoadmap** (`export.rs`) is all of it
  as the written plan that a new roadmap can be made of. A guide that changed meanwhile is joined, as a step's long texts
  are. The library takes no command that writes in its own scope (`roadmap.recolourKind`), so a recolored kind and the
  steps that wear it are plain writes of one gesture, and a step that the phone has not received keeps its hue.
- **Activity** (`activity.rs`): each step as it was added and as it was completed, as far as the phone holds a time for it,
  by `activity.json`. The rows of the Board are all it reads, so a step has one time on every page. It lays them out by the
  days of the phone's zone, and gives many steps that were added within a minute one row. A step's History is the same of
  that step alone.
- **RoadmapSharing** (`sharing.rs`): whether everybody who has its link can see a roadmap, and whether the account was heard
  to hold that already, which its `reach` says. One that a step opens is seen by whoever sees the roadmap of that step, so
  `SetVisibility` refuses it. A step's link is the roadmap's with the step in it (`product_roadmap`'s `AppOrigin`).
- **A roadmap that somebody else shows** is an `OpenRoadmap` too, for its readers (`for_readers`), once all of it came: the
  pages of the person's own show it, with nothing to change. Its address is read by `product_roadmap`'s `RoadmapAddress`. It
  is on no list, in no search and no count, nothing exports it, and Coach is not told of it among the person's own.
- **OwnersProgress** (`owners_progress.rs`): how far the owner of such a roadmap is. No record that its readers receive says
  so, so a door of the service tells it, by `answers.json`. Until it is heard the steps stand as they were planted.
- **ForkCall** (`fork_call.rs`) has the service copy it. The phone names the copy before it asks, and the request by it: so
  asked for once more after an answer was lost, it is made once, and the phone derives no id by the service's rules.
- **PersonBlock** (`blocked_people.rs`): the person who made a roadmap is blocked, or no longer. Nobody is told who that is,
  so the roadmap names them, and only a `BlockEnd::Done` changed anything. **BlockedPeople** are those of an account, by the
  roadmaps they were blocked by, so many at a time. The store holds none of it: what a blocked person shows is refused by the
  service, as something private is.
- **RoadmapReport** (`roadmap_report.rs`): what a person tells us of somebody else's roadmap, short enough in every script for
  the service to take it.
- **StepDrafts** (`step/draft.rs`): what was typed on the pages of a roadmap's steps and not saved, in the device row
  `stepDrafts:<roadmap>`. It lies there and not with Android's saved state, which has a limit, and not in `phone.db`, which
  another transaction writes: a save lets go of the words in the same gesture that writes them, and a delete can say that
  it takes some along. Each text is kept with the one it was typed over. A long text that changed meanwhile is joined with
  what is typed; a line has no room for both, so the save is refused and says what stands now. Lines that failed while the next was typed wait in the same row. A step's texts and its card
  are two scopes, so a save is two gestures, and each lets go of the words it wrote alone.
  **TypedStep** (`step/typed_step.rs`) is the form of a step that is still to be made. It lies in the same row, with what was
  chosen of it, and `BeginStep` gives it back for the next one that is begun, beside the steps that stand by then. The write
  that makes the step takes it out of the row.
- **RoadmapAct** (`acts/act.rs`): what a person does, one file for each: a roadmap made, renamed, shown to others and deleted; steps made,
  pasted, marked, changed, moved, recolored and deleted, by `progress-actions.json`, `steps-actions.json` and
  `roadmaps-actions.json`. An act reads what it needs and decides in one turn; its `decision` is of values alone, which is
  what the cases ask. The tests name what they leave out of each file, and why. Several steps are recolored or deleted in
  one gesture, and a delete that would leave a roadmap without a first step is refused.
  **Several records made in one gesture below the same one all get one place**, since the library reads each place from the
  store and not from the gesture, and it refuses to drop one below another that the same gesture makes. Their order is then
  left to their ids. An act that adds several gives each its own place after the last one's, as `AddedSubtasks`
  (`acts/added_subtasks.rs`) does; `ChangeBeside` adds one at a time.
- **The acts on folders** answer `folders-actions.json`. What a name, a place or an end may be is `product_roadmap::folders`',
  which the service asks too; **ListDraft** (`acts/list_draft.rs`) is what one of them writes. `DeleteFolder` takes the
  roadmaps a person was asked about and that are in the folder still, and waits on the phone as `DeleteRoadmap` does.
  **Two folders of one name are read as one, the eldest.** No reading makes them one: `SettleFolders` does, once the whole
  list is here. It first files what is in the younger ones, and asked again it ends them, since the one goes at once and the
  other waits, and one gesture is all held or all sent. `Device::settle_folders` asks it twice.
- **MadeNote** (`made_note.rs`): the phone's own row of a roadmap it made, or has not finished writing. A transaction of the
  library takes one scope's gesture, and a new roadmap is three scopes' and pasted steps two's, in chunks of 500 records.
  So such an act writes its first part with a note of the rest, and `WriteLeft` writes the next part and shortens the note
  in one turn. An app that dies in between goes on at its next reading. Once the library commits several scopes at once,
  only `Acting` and this note change. `Roadmaps::finish` gives every unfinished roadmap its turn, each up to the first part
  that is not taken: that one and those after it stay in the note, and the roadmap is told of once and tried again when its
  note says something else or the app starts anew. What is left of a roadmap that is gone goes with its note (`DropLeft`).
  Steps pasted into a roadmap with something left go behind it, and are not pasted where that is refused.
- **SetAside** (`set_aside/`): what a person wrote that no roadmap holds: a change the service refused, or a **LostDraft**, typed
  on the page of a step that is gone by now, or of one that was never made, since its roadmap went first. The list of roadmaps
  carries it, by roadmap and by why, as the `cannotLand` cases of `landing-actions.json` say it. Words are kept over the roadmap
  as it was opened, so they are its person's or nobody's. What a person deletes here takes its words along, late ones too.
  A change goes by the first of its records that has words, and Copy has the words of all.
  A refused mark or link between steps has none and is not listed, and a code that no person brings about is told to us, once.
  A roadmap that is gone is named by what the phone read of it since the app started (`KnownNames`), which nothing keeps.
  `DiscardSetAside` takes the changes as the list showed them, so what comes to one meanwhile stays.
- **StepLosses** and **Openers** (`losses.rs`): what goes with a delete, told before it is asked: the roadmaps the steps
  own, what the person keeps beside them, and the steps elsewhere that open what goes. Of the last nothing is said until
  every roadmap of the person's is on the phone. All of them are read only where a roadmap goes.
- **ReadPlan** and **PastedSteps** (`read_plan.rs`): a text read back before anything of it is written, each step in the
  column it will land in.
- **HeldStep** (`held_step.rs`): a step as an act finds it, drawn, deleted elsewhere or never known. **StepWords**
  (`words.rs`): what is said of a step, held to its bounds before the store is asked. **LandingNote** (`landing.rs`): the
  phone's own row of what it made and brought back in a roadmap. It lets go of nothing until something pulls.

**Coach** (`coach/`) is what the model may do and read here, and what a turn keeps ([roadmap-coach.md](../../docs/foundation/roadmap-coach.md)).

- **Abilities** (`ability.rs`, `reads/`, `writes/`): each a rule over `StandingRoadmaps`, which holds no store. A read answers
  a page. A write answers a `CoachWrite`, which only names the room's own act. `StandingReading` reads what one call needs:
  every roadmap for the list, and else one roadmap with what is around it.
- **Records** (`records/`): an act a file, over `coach_reading.rs`. `RunningMark` is the phone's row of a turn, with the
  writes that stand. `RunWrite` commits a write with that row, and `FinishWrite` adds the subtasks that a second scope takes.
- **Proposals** (`proposals/`): `ProposalFold` makes the changes over a copy, one by one, for a call, a review and an Apply
  alike. `ReducedProposal` is what they come to, in the parts an Apply writes. `ReplacedWords` is the phone's row of what an
  Apply took the place of. `OpenProposal` is one as a person reads it: its review while it waits, or the `ProposalRefusal`
  that an Apply would meet, and its record once it is applied. `ReviewRow` is all it does to one step or kind, and
  `RowHeadline` what is said of that first. **ReviewGraph** (`review_graph.rs`) is the same as a map: the roadmap with
  what the proposal adds seated in it and what it takes still there, each step and link with its `ReviewMark`. Where the
  links that go and those that come make a circle together, only the links that go and stand on that circle are left
  out, and the row names them. A circle that stands without them has no picture. One that is applied or cannot be applied
  is drawn over the roadmap as it stands.
- **RoadmapTurn** (`roadmap_turn.rs`): both traits of `device_coach` over the phone's store, for one turn. **TurnStore**
  (`turn_store.rs`) holds each write to the person whose turn it is, and keeps what went wrong as a `TurnFault`, which holds
  no word of theirs or of the model's. A write whose end is not known is asked again only where the act finds its own work.
  It runs a `TurnAct` alone, and the acts that apply, review or reject a proposal are none: those are the person's.
- **RoadmapCoach** (`profile.rs`): the prompt, the tools, the limits and the first content, read from the contract's files,
  which are built into the library.
- **The room's reads** (`room/`): as the gym's are, each one reading of the store that answers codes. `RoomNames` calls each
  roadmap and step as it is called now. `RoomConversation` is one conversation in windows, with what each answer read
  (`AnswerReading`), a `RoomReceipt` for each write that stood and a `ProposalCard` for each proposal, those of a turn that
  still runs among them. `ConversationList` is all of them, those about the open roadmap first, each with the last thing
  proposed in it. What the records of a turn say, whichever app made them, is read in one place (`records/recorded.rs`).

What Coach keeps goes with a roadmap that is deleted, and with its folder: its conversations, what it proposed in them, the
phone's rows of both, and the pictures that nothing else names.

Of a roadmap of 5,000 steps a read of Coach's takes some 10 to 15 ms once its view is kept, and some 140 ms the first time,
on an M-series Mac in a release build. `list_trees` keeps no view, as the list does not, so it takes some 150 ms each time.
A proposal of 100 changes takes some 0.2 s to make, as much to review and as much to apply.

**The Board of 5,000 steps** is read in some 10 ms after a mark, on an M-series Mac in a release build, and in some 130
ms the first time; android.md §11.5 asks 50 ms and 300 ms of a slow phone. The library keeps the last four views it drew
(`sync_replica_sqlite`), and a Board needs its roadmap's, its overlay's and the list's. **The list reads every
roadmap**, so with twenty of them it takes some 70 ms, and the Board's next reading takes some 13 ms, since the list is
read without the kept views. So after a change a screen asks which of its readings are outdated and reads those alone, and
the list only where a page shows it. A mark comes back in three turns, sent, taken and dated by the service, and only the
last outdates anything. A step's page
takes some 4 ms of such a roadmap, the steps it can be linked to 2 ms, a kept draft under 1 ms, and a save some 15 ms,
or 33 ms to the new rows. With fifty roadmaps inside, three deep, the first opening takes some 135 ms and a mark some 35
ms to the Board or the Graph: only the open roadmap is read from the views the store keeps, since four of them cannot
hold fifty more, and each of the others costs half a millisecond. Signed in, what the server received is read beside each
view and kept by nobody, so a roadmap of 5,000 steps takes some 47 ms after a mark, one of 250 some 3, and a list of
twenty of them, that large one among them, some 150, in ten folders or in none. A window of 50 rows takes microseconds, and a query a
fraction of a millisecond. The ignored tests of `device_roadmap`, `device_testing` and `device_android` tell these times.

## `device_graph`

A roadmap goes in and its seats come out, and with an extent, a framing and the captions of it. The web's picture is the rule, so its files are the proof
([its README](../api-contract/roadmap/layout/README.md)), and a number that differs from one of them in the last bit is
at fault here.

Every caption is drawn in one text style, so `CaptionTexts` belongs to one, whose line and widest line are its
`CaptionSize`: another font or size starts from an empty value. A name that has a mark before it, or a line of its own
under it, says so as an `Addition`, and room is kept for both. A `Place` is only ever handed out, never taken, so none is read against another roadmap.

**Seating is dear and a mark is not.** A `Picture` shares its shape, the seats and the links, with the one it was made
from by `with_done`, so a mark seats nothing anew. A new name or another kind does, since a seat is chosen by both. On a
Mac 5,000 steps are seated in some 70 ms, and after a mark the next picture is there in 4. The picture
of a proposal, `with_proposed`, is seated with what it adds in it, so a step that stands may have another seat there than
on the room's own Graph. Then each new step is set beside those it is linked to, and that moves no other.

## `device_testing`

The three services as a phone meets them (`service.rs`): each product's own rules on `sync_server`, over `sync_memory`. The
gym's has the tables its commands decide by (`gym_tables.rs`), or it would begin a workout beside one that is open.
`Line` (`line.rs`) is the way to one of them, on which a request is lost, or its answer, or comes late, or is answered by
something else than the service. `Phone` (`phone.rs`) is one store with a host that decides nothing, on a clock the test
moves, and its process may be killed between any two things it does. The tests are here too: `tests/syncing`, and
`tests/coaching`, where the shared stories of a turn are played over the wire's bytes and a turn is killed at each of its moments.
`examples/services_on_loopback.rs` puts the three behind a port of this machine for the driver's tests in Kotlin, and
signs their stores in first, which the app cannot do yet.

It is the one crate here that names a service or `sync_server`, and nothing the app is built from names it.

## `device_android`

It holds no decision: each call here is one call of `device_app`, and each value has a `From`. A type whose Rust name
ends in `Out` goes to Kotlin without it. `uniffi.toml` names the Kotlin package, `works.windmill.core`.

**Every exported function runs in the entry**, one that makes an object and one that only hands bytes over included.
UniFFI catches a panic too, but hands its words to Kotlin as an exception's text, and nothing after that can promise
where they end. What cannot answer a `Turn` answers a failure that holds the call's name and the place, and no word.
The texts of UniFFI's own exceptions are then about the wire, and quote nobody. Two things run outside a call's body, so
neither may hold anything that can fail: a conversion of ours for an argument, and what an object does as it is let go.

`FailedCall` is that failure, with the same `Report` a turn holds: a picture's parts throw it, which `FailureOut::or_read`
hands over. Two kinds of call go round the entry: `max_page_bytes`, `max_question_bytes` and `max_roadmap_question_bytes`,
which are constants, and the probe's that only hand values over.

**Whoever holds an object in Kotlin lets go of it last.** The generated Kotlin does not guard one that was let go of:
handing it over after its `destroy()` is a crash of the process and no exception, so `destroy()` stands in a `finally`
behind the last call that takes it.

A picture is an object that never changes: `HeldJournal` is the journal as it stood at one moment, and `HeldPages` its
earlier pages, read in windows. `HeldGym` is the gym's routines and movements and the workout under way; a receipt is a value,
for nothing is done over one. Of Coach's room `HeldGymConversation`, `HeldGymConversations` and `HeldGymProposals` are read in
windows, and `HeldGymQuestion`, `HeldGymSetup` and `HeldNotes` whole. Of the roadmaps' Coach they are `HeldRoadmapConversation`,
`HeldRoadmapConversations` and `HeldRoadmapQuestion`, and `HeldRoadmapProposal`, over which one is applied. UniFFI has no
generics, so the types of each bear its product's name, and only the pictures of a question are of both (`coach_pictures.rs`).
What one says is a code, and the app words it. `HeldRoadmaps` is the list, `HeldRoadmap` one roadmap whose steps stay in Rust, and
`HeldBoard` what a query sees of it, of which a screen takes the rows in view, as it does of `HeldChoices`, the steps that
one can be linked to. `HeldGraph` is it as a map: its seats are long and read whole, so they go over as
bytes, the least first, and once for as long as `is_seated_as` holds. Names go over once they are placed, and only those in view. `HeldPlan` and `HeldPaste` are texts read
back. After a change another one is asked for,
and an act is asked with the one its editor was opened over.

What a form hands back is typed here. An id or a number that cannot be is the app's own mistake, and the act answers
`NotWritten`: a form judges its numbers before it saves, and the rules that the store alone can judge come back as a
`GymRefusal`, by the line and the set, or as a `RoadmapRefusal`. The keys of a load's ladder are asked of the library as
the load changes (`load_steps`).

| Feature | What it adds | Who turns it on |
|---|---|---|
| `bindgen` | the program `uniffi-bindgen`, which writes the Kotlin of a built library | the build of the app's `core` |
| `probe` | `Probe` (`probe.rs`): the shared cases of `product_vectors`, a frozen list read in windows, bytes there and back, a call that panics and one that aborts. `ProbeCoach` (`probe_coach.rs`): the smallest product a turn can have, over a file of its own | the app's `probe` build; never a debug or a release |

**The probe goes when both phones have run it** (android.md §12, step 6): the feature, `probe.rs`, `probe_coach.rs`, the app's `probe` build and its pages, `drive/probe.mjs`, and the lines of the checks that name it.
`packages/products/crates/vectors` stays, for its own tests are the products' proof.

## Dependency rule

| Crate | May depend on |
|---|---|
| `device_app` | `device_account`, `device_ai`, `device_coach`, `device_graph`, `device_gym`, `device_journal`, `device_kit`, `device_roadmap`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_gym`, `product_journal`, `product_roadmap` |
| `device_account` | `device_kit`, `sync_replica_sqlite`, `sync_replica`, `sync_core`; `base64`, for the words of a restore key |
| `device_ai` | `sync_core` |
| `device_coach` | `device_ai`, `sync_core`; `base64`, for a picture's row |
| `device_graph` | nothing |
| `device_kit` | `sync_replica_sqlite`, `sync_replica`, `sync_core`; `jiff`, without the zones it can bundle; `rustix`, for the clock that counts sleep |
| `device_gym` | `device_ai`, `device_coach`, `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_gym` |
| `device_journal` | `device_ai`, `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_journal` |
| `device_roadmap` | `device_ai`, `device_coach`, `device_graph`, `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_roadmap`; its tests, `product_vectors` |
| `device_android` | `device_account`, `device_ai`, `device_app`, `device_coach`, `device_graph`, `device_gym`, `device_journal`, `device_kit`, `device_roadmap`, `product_gym`, `product_journal`, `product_roadmap`, `sync_core`, `sync_replica`; `uniffi`, pinned to one version; and by the feature `probe` alone `product_vectors`; its tests, `sync_replica_sqlite` |

| `device_testing` | anything here but `device_android`, and the services with what they stand on; no crate but its own tests may name it |

`check-dependencies.sh` enforces the table over every feature, that no other crate names a server's, its tests included, and that no other feature turns the probe on. It also
refuses a crate not named `device_` and a comment that breaks the library's one-line rule.

The lints are those of the other workspaces, and `panic!` and unchecked indexing are refused as well (D-13): the one
`panic!` is the probe's, which says so where it stands.

## Checks

Cargo runs inside this folder: its configuration takes SQLite's flags from `sync_replica_sqlite`, and a build without
them stops.

`cargo fmt --check`, `cargo clippy --all-targets --all-features --locked -- -D warnings`, `./check-dependencies.sh` and
`cargo test --all-features --locked`. What the Kotlin side proves of the binding is in
[apps/android](../../apps/android/README.md).
