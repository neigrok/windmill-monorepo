# Windmill for Android

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Decisions (`D-n`), rejected shapes (`X-n`) and
requests to the Rust client's design (`RC-n`) are numbered so reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** A design, being built since 2026-12-26 on the branch `android-app`. Nothing of it goes into `main` while
Apple reviews the iPhone's 1.0. Nothing old is kept: the first step (§12, step 1) has removed the first Android app and
everything that served it alone (Appendix A).

**Before any of it goes into `main`:** the iPhone App's own unit and UI tests (`App tests` in *iOS CI*) pass on the head
that goes there. The app reads `packages/api-contract`, which this branch changes, and a pull request into `android-app`
may merge without those tests when GitHub finds no Mac for them.

**Scope:** The whole app: what it is, its shape, where Kotlin ends and Rust begins, how the Rust client is hosted on a
phone, what stands around the app, how it is proven, how it reaches Google Play, and the order it is built in.

**Not here:**

- **What each screen is.** [The table of screens](../design/android/screens.md) has one row for every screen and
  state, with the iPhone's board and what becomes of it on Android. This document cites its rows (`SH-`, `RM-`, `GY-`,
  `JO-`).
- **How it looks.** The look is settled in Figma (D-15).
- **What a replica does.** That is [engine.md](engine.md), and how its client half is written once in Rust is
  [sync-client.md](sync-client.md). "Client 4" below means step 4 of that document's build order.
- **What a product's records and rules are.** Those are the products' own documents and vectors.

**How sure each thing is.** What is said of this repository was read in it. What is said of Android and Google Play
carries a mark like [S4] and stands in Appendix B with its date. *Assumed* marks what nobody has measured or tried
yet; the step that settles it is named.

## §1 What the app is

- **D-1 The iPhone's 1.0 is the model.** The three products, Roadmap, Gym and Journal; Coach in Roadmap and Gym; Talk
  and echoes in Journal; one account; every screen with a signed-out and a signed-in form. Structure, flows, content,
  words and calm are the iPhone's. What the system owns is Android's: Back, notifications, the ways in from outside
  the app, the share sheet, the photo picker, Google's sign-in sheet and Google Play's purchase sheet.
- **D-2 What only Android has, and why it earns its place.** The workout as an ongoing notification with *Log set* in
  it (GY-45 to GY-48) and a Quick Settings tile (GY-49), which are the iPhone's Live Activity and Control Center
  control in the system's own form; wide windows (SH-95, GY-85, JO-35) and a turned screen, drawn first for the
  workout (GY-44), because Android does not let an app refuse them on a large screen [S1]; and two things Google Play
  asks for: *Report this answer* (RM-114, GY-89) and a new phone that opens signed in (SH-96).
- **Not in the first version:** widgets, Health Connect, text shared into the app, two panes side by side. Each has
  its row marked *Later*, and nothing below is shaped by them.

## §2 The line between Kotlin and Rust

- **D-3 Everything with a rule in it is Rust. Kotlin draws, words, and talks to the system.**

The sync client is Rust by the owner's order. The question is whether the line stops there. Three places were weighed:

- **A** Rust holds the sync client only. Kotlin holds the store, the products' rules, Coach and Talk.
- **B** Rust holds the client, its store and the products' rules. Kotlin holds Coach's turn, Talk's take and the
  Graph's geometry.
- **C** Rust holds all of that. Kotlin holds screens, words, and what the system and the network give.

| | A | B | C |
|---|---|---|---|
| **What Kotlin must write a second time** | Everything below the screens but the client. In Swift today that is about 26,500 lines without generated code: the kit 3,100, gym 7,000, roadmap 11,400, journal 1,900, the Graph's layout 2,400, Coach's turn 600. | The Graph's layout, Coach's turn and Talk's take: more than 3,000 lines, and the hardest to get right. | Nothing. |
| **Where a rule lives** | In four places: JS, Swift, Rust on the servers, Kotlin. | In three. | In three, and in two on the day the iPhone moves here too. |
| **What crosses the boundary** | Stored rows as bytes, once for each round of each decision, and small calls for every stamp and key. | A person's act and what a screen shows. | The same, and what the network said. |
| **Size of the library in the app** | *Assumed* 2 to 3 MB for a phone's processor: the replica is estimated at 0.9 to 1.2 MB raw (sync-client.md §10), SQLite about as much. | *Assumed* 4 to 6 MB. | *Assumed* 5 to 7 MB. |
| **Start** | The library loads, three registries are read. | The same. | The same. |
| **Debugging** | Two languages meet in the middle of every write. | They meet at an act and a view. Below it, everything runs in a test on the Mac. | The same, and Coach's and Talk's faults are replayed there too. |
| **Crash reports** | Kotlin's, and Rust's for the client. | Kotlin's for screens, Rust's for the rest. Rust's need their symbols kept with each upload. | The same. |
| **Build** | A change of a rule builds Kotlin. | A change of a rule builds Rust for a processor and links it, then builds Kotlin. A change of a screen builds Kotlin only. | The same. |
| **What a newcomer must know** | Kotlin deeply, Rust at one door. | Rust for what the app does, Kotlin for how it looks. | The same, with no exception to remember. |
| **What the shared vectors prove** | That Kotlin's copy agrees with the others, every time a rule changes. | That Rust agrees with Swift and JS. Android has no copy to check. | The same, for Coach's turn stories, Talk's stories and the Graph's numbers too. |

**C is chosen.** Three facts decide it.

1. *The rules exist in Rust already.* The crates of `packages/products`, on which the products' services stand, hold the
   products' records, values, rules and reads with no I/O and no clock, and claim shared vectors. They were read, not tried on a phone. They do not cover everything a phone needs: the
   services judge a write and never compose one, so the kit's drafts and acts, the reads only a screen asks for, a
   pasted plan's reading, Coach's abilities on the device and the Graph's layout are new in Rust. That is a port held
   to vectors that exist, not an invention.
2. *The boundary gets smaller as Rust takes more.* A sentence such as "log this set" and a picture of a screen are
   small and typed. A decision's rows are neither. In A the loop of sync-client.md §3.5 crosses the boundary in both
   directions several times for one tap; in C it runs inside one SQLite transaction in one language, and a product's
   function reads through plain calls.
3. *What cannot be seen on a screen is what goes wrong.* Below the screens everything then runs natively on a Mac,
   with a process killed at every step, in seconds and without an emulator. On this project's hardware that decides
   whether it is run at all.

**What C costs, plainly.** The app is some megabytes larger. Two toolchains build it. A preview cannot call Rust, so
screens are drawn from values and never from the library (D-14). Android Studio's database view does not see the
stores. A person who knows only Kotlin can change how a screen looks and not what it does. And the servers and the
phone then share the code that decides, so a mistake in a shared rule is made by both, and agrees with itself. The
vectors guard against that only because Swift and JS stay independent of it: as long as one of them does, a rule has a
second opinion.

**What stays Kotlin, though it could be Rust.** The network, because the system's proxy, certificates and battery
rules are the system's; every sentence a person reads, because Android's resources handle eight languages, plurals and
text size; and the drawing.

## §3 Where things live

```text
packages/
  products/                    what each product is, for a service and a device alike: records, values, rules, reads
    crates/
      roadmap/  gym/  journal/ no I/O, no clock; moved out of services/ (D-4)
      vectors/                 the contract's shared cases put to them, on a server's processor and on a phone's
  sync/crates/
    replica/                   the client's decisions (sync-client.md)
    replica_sqlite/            sync_replica_sqlite: the replica over SQLite: its file, its loop, its readers (§5)
  device/                      a phone's app below its screens; names no phone and no screen
    ARCHITECTURE.md  check-dependencies.sh
    crates/
      kit/                     what every product writes through: drafts, acts, refusals, ids, local days
      account/                 whose the phone is: sign-in and sign-out over three stores, deletion, the answers about AI,
                               the plan, the queue of events, and phone.db
      ai/                      one call to the AI service: the pass, the wire, a stream read as it comes
      coach/                   a Coach turn, for any product (coach-engine.md)
      roadmap/                 the Board, a step, kinds, titles, links, pasted plans, Coach's abilities and proposals
      graph/                   the Graph's geometry; imports nothing
      gym/                     routines, the workout in flight, the log, records, weigh-ins, Coach's abilities
      journal/                 the page, its echoes, Talk's take
      app/                     the composition root: one Device, its orders and what it hears (§4)
      android/                 the binding: typed values and calls that only delegate (UniFFI)
      testing/                 a device against the real services' rules in one process, scenes for pictures
apps/android/
  README.md                    how to build, run, drive and release
  words.mjs  words.json        the iPhone's sentences in eight languages, and those that differ on purpose (D-23)
  conventions/                 what the modules' build files have in common
  app/                         one activity, the stack of pages, the driver, the receiver, the tile, the job; the
                               composition root
  core/                        the binding's generated Kotlin and the library; nothing written by hand but its loading
  system/                      what the system and the network give: HTTP, sockets, keys, Google, Play, microphone, photos
  design/                      theme, type, symbols, the stock controls dressed, the few controls of our own
  gallery/                     all of design/ on one page; in the probe and in no release
  pictures/                    takes a picture of what a module draws and holds it to the one kept; for tests alone
  eye/                         an app of its own that tells a drive what stands on the screen; in no build of the app
  shell/                       introduction, Where to start?, sign-in, the menu of the rooms, You, AI services, Windmill
                               One
  coach/                       a conversation on the screen: transcript, composer, photo
  roadmap/  gym/  journal/     the rooms' screens
  drive/                       the release drive (§11.3)
```

**One-way dependencies**, checked by a script beside each workspace and in CI:

```text
Rust    android -> app -> account, roadmap, gym, journal
        roadmap, gym -> coach -> ai      journal -> ai      roadmap -> graph
        account, roadmap, gym, journal -> kit -> sync_replica_sqlite -> sync_replica -> sync_core
        roadmap, gym, journal -> their own crate of packages/products
Kotlin  app -> every other module; only its probe -> gallery
        roadmap, gym -> coach      shell, coach, roadmap, gym, journal -> design, core      system -> nothing
        gallery -> design          the tests of a module that draws -> pictures
```

- A crate of `packages/device` is named `device_` and its folder, so none shares a name with a service's or a
  product's.
- No product's crate or module names another's. `design` names the rooms, for their colours, and nothing else of a
  product, and no `core` type.
- Of the app's builds only the probe holds `gallery`. When the probe goes, a debug build takes it over.
- A room never sees `system`: `app` gives it what it needs as a named interface, so a screen is tested without a
  phone.
- Only `packages/device/crates/android` may name `uniffi`; only `sync_replica_sqlite` may name `rusqlite`; only
  `packages/device/crates/testing` may depend on a service or on `sync_server`.

- **D-4 The products' rules have a home that is not a server's.** They are `product_gym`, `product_roadmap` and
  `product_journal` in `packages/products` ([ARCHITECTURE.md](../../packages/products/ARCHITECTURE.md)), and a service
  and the phone stand on them alike. A device that depended on a folder of a service would read as if the phone ran the
  server, and two crates named `domain` could not stand in one workspace.
- **D-5 `packages/device` names no phone.** Only its binding crate does. Nothing in this plan moves the iPhone there,
  and nothing waits for it; but a second home for these rules would be the wrong shape if the iPhone ever takes them.

## §4 The boundary

- **D-6 Rust never calls Kotlin.** Kotlin calls, and each call answers one value that holds what came of it, what it
  changed, and what the host has to do next. There is no callback interface, no runtime of threads in Rust and nothing
  to wait for: a call works and returns.

The door in Rust, as shape and not as final names:

```rust
pub struct Device {/* the account, the three rooms, the AI client */}

impl Device {
    pub fn new(place: &DataPlace, start: DeviceStart) -> Result<Device, OpenError>;
    pub fn hear(&self, lane: Lane, heard: Heard) -> Turn;
    pub fn step(&self, lane: Lane) -> Turn;
}

pub struct Turn {
    changed: Changed,
    orders: Vec<Order>,
    more: Vec<Lane>,
    reports: Vec<Report>,
}

pub struct GymAnswer {
    outcome: GymOutcome,
    turn: Turn,
}

pub enum GymOutcome {
    Done,
    Made(RecordId),
    Refused(GymRefusal),
    NotWritten,
}
```

There are three kinds of call.

- **An act** is something a person did, a method of its product: `start_workout`, `log_set`, `complete_step`,
  `save_page`. It answers the product's one answer type. A refusal is a code with its values, never a sentence: Kotlin
  has the words.
- **A read** answers what a screen shows, whole and ready to draw: a step's page, the workout, a proposal's review. It
  also answers what it was made from, so the host knows when to ask again.
- **What was heard** is everything from outside: an answer or a piece of a stream, a frame of the live connection, a
  timer that fired, a tenth of a second of sound for Talk, a link that opened the app, the app coming to the front or
  leaving it, the network coming or going, the clock or zone changing. It names the lane it is for (§5.2); what
  concerns every store is said to each.

**Orders** are a closed list, and the driver in `app/` carries each one out and decides nothing: send this request and
read its answer whole or as a stream; cancel it; open, feed or close a socket; arm or disarm a timer; keep or forget a
secret; show Google's sign-in sheet, or a page in the browser; make, use or forget the restore key; show Google Play's
purchase sheet, or ask what it holds. Every condition ("only in the front", "not before", "after this one") is decided
before the order is made (sync-client.md C-10).

- **D-7 A credential is named, not carried.** An order says *as the account*, *as this installation* or *with this
  pass*, and the driver adds the header from its vault. Rust never sees a session's token: Kotlin asks the server's
  own doors for it and hands it straight to the vault, as a type that has no text form. The installation's credential
  and a pass to the AI service it does read out of the doors' answers: the credential goes to the vault too and Rust
  keeps none of it, and the pass stays in memory. An account whose credential the vault does not hold hears a `401` at
  once, as its service would answer.
- **D-8 A list crosses as a frozen picture read in windows.** The Board of 5,000 steps, the log and a transcript are
  objects that never change: the list asks one for its count, for the keys and rows of the window it draws, and for
  the place of a row. A change makes a new object, and the old one is let go. So what crosses is what a screen shows,
  and a list never shows two moments at once.
- **D-9 One change is drawn in one frame.** When a call has changed something, the driver asks again every open read
  the change touches, and hands all the new values to the screens in one assignment. The Board, the title and the foot
  never disagree for a frame. (The iPhone paid for this lesson.)
- **One tap, whole.** *Log set* is tapped. The screen calls its action with what the rack shows. `app` puts
  `gym.log_set(…)` into gym's lane; the button rests until the answer, and nothing is drawn that is not written. In
  Rust, in one transaction: the workout is read, the rule judges the set, the kit makes the act, the replica decides,
  the batch is written, the transaction commits. The answer says *made*, with the set's id, what changed, and the
  orders: send this body, arm this timer. The driver reads the open screens again, draws them in one frame, changes
  the notification, and carries out the orders. A refusal, or *not written*, is drawn the same way: the rack as it is,
  with the reason.
- **The binding is UniFFI's**, pinned to an exact version. Its Kotlin bindings call through JNA today; a JNI form with
  less cost for each call is marked experimental [S2]. The app starts on the shipped one, for two reasons beside its
  age. The JNI form lets go of an object only when the collector finds it, and a frozen picture (D-8) holds its memory
  in Rust, where the collector does not see how large it is. And `core` would not be alone in noticing the change: the
  binding crate gets a build script, a runtime of its own and a reading of its sources. JNA's cost for a call is in the
  order of a microsecond on a desktop JVM [S3]; a screen makes a few calls, never one for each row. Step 3 measures it
  on a phone. The build of `core` runs Cargo for the phone and for the Mac and makes the Kotlin from the built library,
  so nothing generated is kept in the repository.

## §5 The client on a phone

`sync_replica_sqlite` is the host of which sync-client.md §6 speaks, written in Rust and naming no product. It opens
one SQLite file, runs the loop of sync-client.md §3.5 inside one transaction, lends a product's functions their
readers, and says what changed.

### §5.1 The store

- **D-10 One SQLite file for each product**, `roadmap.db`, `journal.db` and `gym.db`, as engine.md §2.4 has one registry
  and one store for each. A fourth, `phone.db`, holds what belongs to the phone and to no product: whether the
  introduction was seen, whether the first echoes were shown, the appearance, the last room, the roadmap that was open
  last and those that were left on their Graph, the signed-out answers about AI, a sign-out that was answered and has not
  ended, a deletion likewise, events not yet sent, a purchase not yet handed over, and the name and the address of whoever
  is signed in. It is a plain keyed table that `sync_replica_sqlite` opens and `account` owns.
- **Each lies in a folder of its own**, `stores/<name>`, with all that SQLite keeps beside it. A file that is *broken* is
  set aside by its person's word: only where another try has said so, and never for a full disk, a busy file or a newer
  app's. The store is closed, its guard is removed, and one rename takes the folder to `set_aside/<name>-<n>`, which no
  backup copies and no build looks into. So whoever dies on the way leaves the old file or none, and never a mixture. A new
  store stands in its place, and the account fills it. Nothing is deleted, and the sheet says the cost: work that was never
  sent stays in the old file. Where the *seat* was the broken one the phone is signed out, and the others leave with Keep.
  `phone.db` goes the same way without that sentence, and an answered sign-out may go with it: where the seat has left,
  the others leave with Keep, never with Discard. The name and the address of whoever is signed in go with it too, so
  You shows none until they sign in again. What was set aside goes when an account is deleted here (§7.3).
  Builds before this one laid the files beside `stores/`. One that lies there is not read, not moved and not deleted: the
  app starts with an empty store, which the account fills. Nobody but us had such a build, so nothing moves them.
- **The library brings its own SQLite** (`rusqlite` with SQLite compiled in). The system's differs from one Android to
  the next, 3.28 to 3.50 across the versions this app runs on [S4], and one of ours is the same in a test on the Mac.
  Its flags stand once, in `sqlite.toml` beside the crate, which the cargo configuration of `packages/sync` and of
  `packages/device` includes, and a build without them stops: so the SQLite the tests run over is the one that ships.
  They leave out what no store here asks for: full-text search, JSON, dates and their like. On a phone's processor it
  added 1.3 MB to a library built fast, and 1.9 MB as it comes; §11.5 has what it takes now.
- **Settings of every connection:** a write-ahead log, `synchronous=FULL`, foreign keys on, a busy timeout, what
  SQLite sorts kept in memory (`temp_store`), so that no text of a person's goes to a file of its own making, what it
  deletes written over (`secure_delete`), and the log cut back to 4 MiB once a large body has swelled it. Each is
  read back, since SQLite answers a word it does not take without an error. One connection writes, a few only read. A
  writer opens with `BEGIN IMMEDIATE`.
- **A file says whose it is and in which layout** (sync-client.md §5.4), and is asked before anything is set on it. One
  of a newer layout, as an older version of the app would find, is refused and stays as it was (SH-02).
- **What was removed is gone from the files.** After the turn that removes an account's rows, at a sign-out and at a
  deletion, `account` has the store's log emptied: until then the log still holds what earlier turns wrote. No screen
  may promise more than that. A phone's flash keeps old pages below the file system until it clears them, and there
  only the encryption of the phone's storage stands before them.
- **Two tables**, and the store knows nothing of what a key means (sync-client.md §6.1):

```sql
CREATE TABLE body (
    id INTEGER PRIMARY KEY,
    place BLOB NOT NULL UNIQUE,
    value BLOB NOT NULL
) STRICT;

CREATE TABLE search (
    place BLOB NOT NULL,
    body INTEGER NOT NULL REFERENCES body (id) ON DELETE CASCADE,
    PRIMARY KEY (place, body)
) STRICT, WITHOUT ROWID;

CREATE INDEX search_by_body ON search (body);
```

  `place` is the table's number and the key's parts as bytes whose order is the key's order (RC-2), so a range is two
  byte strings. A body can be several megabytes, a photo waiting for Coach. So `body` MUST NOT be `WITHOUT ROWID`: its
  key is found in an index that holds no value, and looking for a neighbour never reads a photo. (The iPhone's store
  had it the other way, and a key's lookup read the photo beside it.) `search` holds only small rows and may be; its
  second index is what a deleted or rewritten body finds its search keys by.
- **Records on the screen stay decoded.** A roadmap that is open, and the open workout, keep their drawn records in
  memory; a change names the records it moved, and only those are read again. This is a copy, so it is held to one
  property: after every step of the replay fuzz it equals a whole fresh read.

### §5.2 Threads

- **D-11 One call is one transaction, and the main thread never waits for one.**
- Each store has one writer connection behind a lock, which is what makes the loop right whatever Kotlin does. In
  Kotlin each store has one *lane*, a dispatcher that runs one call at a time, first come, first served.
  `Turn.more` names the lane that has a step to run, and the driver puts one `step` at the end of that lane for each:
  a step does one turn of the engine that writes at most, so a tap waits for the one before it and never for a pull,
  which is what sync-client.md §4 asks of a host's queue. An answer is read beside the lane, before it is said to it.
- **What is shown is read again after a store's own step** as after a person's write, by whoever keeps that room, and a
  room nobody has come to yet is not read. During a long first reading that is twice a second at most, and the last
  change is always shown. Roadmap's list reads every roadmap there is, so its keeper asks the store which of its readings
  the change has made old, and reads those alone: the open roadmap at once, and the list where a page shows it.
- **What is not all here is told from what is empty, gone or unreadable** in the domain, from what the replica has
  pulled, and never by a screen. Each such read says why the rest is not here: it is asked for, there is no network,
  the person is not signed in any more, or the service has no more answers for this version of the app. When the reason
  changes, what is shown is read again, though no record has changed.
- The receiver, the tile and the job run in the app's own process, so there is one instance of the engine and nothing
  to lead.
- Reads run beside the writer on the read connections, off the main thread.
- What two stores do together (a sign-in, a sign-out) takes the lanes one after another, in the order engine.md §7.10
  gives them: `account` holds where the change stands and names the next lane through `more`.
- Rust reads the clocks and the system's random source itself, the clocks in `packages/device`: the wall clock, and the
  clock that counts sleep. `sync_replica_sqlite` reads none and is handed each reading with its call. Kotlin
  gives what only Android's own interfaces know: the folders, the machine's boot count, the zone and each change of
  it. A local day is reckoned in Rust from the phone's own zone tables, which the `jiff` library can read on Android
  [S33]; *assumed* until step 8 does it.
- The first call builds the device off the main thread while the system's splash stands, and **each store is opened by
  the first call that needs it**. One that does not open shows SH-02 in its own room, keeps no other shut and is never
  deleted by itself; the next call for it tries again.
- **A store is opened by one request, `engineStart`** (sync-client.md §3.7). The host says whether anybody is present
  and hands it the fork guard's file: its text, or null where the file is missing, and never nothing, since a phone
  always keeps one. It hands no instance: the start answers the first, and the host keeps that one until the process
  ends. What the start lacks of the host's minting it names by kind, all at once: an actor, always; a replica id for
  a new store's first replica, or one for each replica of a restored store; a guard where the store takes one. The
  host mints them and makes the same call again, inside the same transaction.
- **A new store needs no call of its own.** The first start makes nobody's replica in its own transaction, so a new
  phone opens signed out and can write at once.
- **The guard's file is written from the answer, never from what was minted.** A start that made a guard the store's
  own names it in `next.keep_guard`. The host writes the file after the commit, and writes nothing where the start
  names none: a file that holds a guard the store did not take would make the next start treat the store as a copy. A
  process killed between the commit and the file re-identifies once more at its next start and loses nothing (RC-10).
- **What a start tells.** Of a store that was restored its answer says `reidentified`, and the active replica's new id
  is an event of the decision, `activeReplicaChanged`, which `sync_replica_sqlite` passes on with what changed. A
  sign-in that a process left incomplete comes back as `pendingSignIn`, for `account` to resume (§7.1).

### §5.3 Leaving, sleeping and dying

- **D-12 The app runs in front, and at most one short job runs behind it.** No foreground service, no push message, no
  exact alarm, no wake lock of ours. *(Corrected 2026-12-29 in two points, for a Coach turn.)* The job is asked for as
  its work begins, when a question is sent, and not at the moment of leaving. From then on it is under way: a process
  that is killed while the person still looks is started again as well, and nothing has to be asked for in the seconds
  in which Android freezes it. That costs nothing, since an expedited job spends no quota while the app is on top.
  From Android 16 on one that goes on after the app is left does. And it is `JobScheduler`'s own job, not WorkManager's:
  that is a library with a database of its own, which would hold the same work a second time, beside the store that
  already knows what is left to do. The job is one, by its number (`behind/WorkBehind`), and stays while a turn or a take
  needs it, each letting go of its own. It needs a network, is expedited from Android 12 on, and is a common one on
  Android 11 or where Android has no quota left for it. It is finished the moment its work is over, so that none hangs
  on. Where Android takes it back, the work stands where it is and the job is wanted again. No permission is asked for
  it: it does not outlive a restart of the phone, after which the next start of the app finds the work by its mark.

What Android does, and what the design makes of it:

| What happens | What is so | What the app does |
|---|---|---|
| The app leaves the front (`ON_STOP` of the process) | engine.md §7.3 releases what is held and flushes. | The driver says *behind*. What is ready is sent at once; the live connection closes; a take of Talk ends (journal-talk.md §5.4). |
| Ten seconds or so later | A process with nothing on the screen is frozen, and its TCP connections are ended [S5]. | Nothing may depend on finishing. A Coach turn goes on in the one job of D-12, in this process or in a new one. What a store still owes will join the same job, which then opens the stores with nobody present, sends, and ends when the replica says it owes nothing (RC-4). Until then the next opening of the app sends it. |
| Doze, or a bucket for apps seldom used | No network, and jobs wait for a window [S6] [S7]. | The job waits. The work is in the store, and opening the app sends it. No screen ever claims that something was synced when it was not. |
| The process is killed, at any instant | Whatever a call had answered is on the disk; whatever it had not is not. | The next start runs the engine's start (§5.2), which releases what was held, in every replica of the store, and takes a fresh actor. Requests in flight are lost and sent again under the same ids. A Coach turn or a take of Talk is found again by its mark (coach-engine.md D-6, journal-talk.md §5.6). |
| The app comes back after hours | Timers did not run while it was frozen. | Every timer is compared again with the clock that counts sleep (RC-6), the live connection opens anew, and what changed elsewhere is pulled. |

- **OkHttp stays inside `system`.** The driver speaks to `Network`, an interface of ours, and gives it the path, the
  headers, the credential and how long an answer may be. TLS alone is spoken; a redirect is not followed, since it
  would carry a credential to where nobody sent it; nothing is logged and nothing kept, neither a cookie nor an answer.
  It sets no time for an answer: the store that asked says when nobody waits any more, by the clock that counts sleep.
- **The app is in front** from its first activity on the screen until its last is left. The driver says so to every
  store, which opens all three; while it is in front it also says when a network is there again, and when there is none.
- **The live connection** is one socket for each product, open only while the app is in front, carried by OkHttp like
  every other request. When it opens, closes and is tried again is decided in `device_kit`'s `syncing`, since
  sync-client.md leaves that to the host and the driver decides nothing. A phone behind has none: what was held is
  released and pushed as the app is left, and the socket closes then. One that breaks is told to nobody, since phones do
  that all day; a message that cannot be read is told of by a word alone. What comes faster than a store takes it in
  waits in OkHttp's own thread, and with it the service; past 256 messages or a megabyte the socket is closed and the
  scopes are pulled. OkHttp itself bounds no message's length, so one that is too long is refused after it was read.
- **What a person typed and did not save outlives the process.** A form's words are kept in the activity's saved state
  while they are small. A form that can hold much (a step's text, a chat's draft, a pasted plan, a photo) keeps them
  as the product's own device row, as `stepDrafts` and `chatDrafts` already are in roadmap's registry. The stack of
  screens is saved state too, by ids and never by values. All of it is at most 256 KB, a quarter of what Android takes
  from an app at a time, for Android ends an app that hands over more than it takes. Past that nothing is handed over,
  and an app that was ended meanwhile begins in the last room, without those words. A routine of eight movements that
  is being changed takes 11 KB, a usual new step 2 KB, one with 16,000 letters twice 32 KB, since its field keeps them
  too. Only what is full to its limits goes past: 32 links as long as links may be in a new step are 150 KB more, and
  fifty movements of twenty sets 200 KB. A plan of more than 20,000 letters stays with the room's work, and goes with
  the process. A step still to be made is kept in the device row too, with all that was chosen of it: the next *New
  step* in its roadmap goes on with it, and it goes to *Set aside* once the roadmap is deleted elsewhere. One line is not
  kept yet: a link that is being typed or renamed in the *Links* of a step that stands goes with the step once that is
  deleted elsewhere. The iPhone keeps it.
- **What opens the app from outside acts once**: a link, the notification, the tile, a shortcut. An activity made anew
  is given the same intent again [S41], so one already followed is marked in the saved state. One that names another
  account, or a workout no longer open, opens the app and does no more.
- **A workout needs no running process.** The notification counts the time by itself, *Log set* starts the process
  through a receiver, and the set is written before the notification changes.

### §5.4 Failure

- **D-13 A panic is a failed turn, never a crash and never a quiet one.** The binding is built to unwind; UniFFI turns
  an unwinding panic into an exception, which a build that aborts cannot do [S8], but puts the panic's own words into
  it. So the one entry of the library catches it first, and its panic hook keeps the file and the line and writes no
  word: the transaction is gone with the connection that held it, that store is closed and opened again from its file,
  and the act answers `NotWritten`. The engine goes on from the instance it held before the call, which a panic cannot
  have touched: a call takes it by reference, and only a turn that committed adopts another (sync-client.md §8). The
  report holds the kind of the call and the file and line of the panic. It never holds the panic's text, which might
  quote a person's words. A second panic in a row, with no turn of that store ended between the two, stops its engine
  and shows its status; the next run of the process begins anew.
- `unwrap` and `expect` are refused by the workspace's lints, as they are in `packages/sync`; `packages/device`
  refuses `panic!` and unchecked indexing as well.
- A full disk, or a store another program damaged, is a failure with a screen (GY-43, JO-09, SH-02), not a panic.

## §6 The screens

- **D-14 A screen is a function of a value.** Jetpack Compose with Material 3's stock controls, one activity, and
  Navigation 3 for the stack of screens, whose stable line is current [S9]. A screen takes the record Rust answered
  and a set of named actions, and calls nothing itself. So a preview, a picture test and the app draw the same
  function, and none of the first two loads the library. The driver keeps the open reads and their last values and
  outlives the activity, so turning the phone reads nothing again; what a screen keeps for itself is only what is not
  yet an act: an open menu, typed words, the place in a list. No framework for injection: `app` builds the parts by
  hand in one file.
  What happens is no value: an answer, a refusal or an end is an object of its own, never compared by what it says, for one
  that comes back the same would look as if nothing had happened. A time that is meant for a person runs only while the
  page stands in front of them.
- **Back, and an app that Android has ended.** `app` holds one stack of pages, with a room at its foot, or the way in
  before one is chosen, and one part of `design` draws every stack: the system's Back takes the last page away, and its
  gesture shows the page beneath while the finger is still down. In the gym the log and Coach stand on the routines, so
  Back leads there first. From a room Back is the system's and leaves the app. What opens over a page closes at a whole
  tap beside it and not as the finger comes down, where Material's own menu closes: that finger may be the beginning of
  Back, which would then find no menu and take the page. The stack, and what a page keeps for itself, go into the state
  that Android holds for an app it has ended, so a person comes back to the same page with the same ones beneath. An
  update may no longer know a page it finds there; then the app opens as if nothing were kept. What must outlive a swipe
  out of the list of apps lies in `phone.db`: that the introduction was seen, the appearance, the last room, the roadmap
  that was open there, and whether each was left on its Graph or on its Board. The splash stands until the first three are
  read, so the first page is the right one and as light as it should be.
- **A room stands as it was left.** Whoever goes from Gym or Roadmap to another room, or is led there from outside, is
  asked nothing, for nothing is lost: they find the page, the place in it and the half-typed word again, at the first
  look. `RoomsAsLeft` in `app` holds of these two rooms what Android holds for an app it has ended, and beside it what
  their pages had read, so nothing has to load before it is seen. What was deleted meanwhile closes as it does after such
  an end, and a sign-out takes along what is held of every room. The journal is not held: it saves each word by itself
  and opens at tonight, as on the iPhone. A page keeps what it read for itself with `retain`, and what a person did or
  typed there with `rememberSaveable`.
- **Light, dark, or as the phone is.** A person's choice is told to the outermost theme, and every theme within follows
  it. Android is told too, for what it draws itself: the clock and the buttons over a page and, from Android 12 on, the
  splash of the next start. A change of it, or the phone's own at dusk, starts no page anew. The ground of the page goes
  on under a phone's three buttons, where Android would lay a veil.
- **D-15 The look.** Structure, flows, content, words and calm are the iPhone's. What the system owns is Android's,
  and wherever the iPhone uses a stock control the app uses Android's stock control. Glass is not imitated. The
  decisions themselves, colours, type, shapes, motion, the bars, live in Figma: the Design System file holds the
  style, and the Shell, Roadmap, Gym and Journal files hold the boards. `design/` is their one place in code. Rules
  that hold for every row stand at the head of [the table of screens](../design/android/screens.md).
- **One typeface**, the system's, Roboto, as [the brand's foundations](../design/brand-foundations.md) have it for
  every native surface, with Caveat for the journal's ink. Noto draws what Roboto has no letters for, as Bengali.
- **Back is the system's**, with the screen beneath shown as the gesture runs, which apps built for Android 16 and
  later get by default [S1]. Everything that opens is on one stack, so there is one answer to Back. Where Back would
  ask first, the gesture shows nothing beneath, since a preview promises a way out. A stock bottom sheet runs its
  preview by itself [S42], so one that asks, waits or steps down (RM-053, JO-16) is told so.
- **What a hand feels** has five words, `Touch` in `design/acts`: done, refused, one step further, due, and what rises
  over the page. One act is felt once, where its answer is taken, and Android's own setting for touches holds. Talk has
  six of its own.
- **Large windows** show one column of a readable width in the first version. Rotation, a folded phone and a window
  made smaller by hand never lose a word or a place.
- **Everything has a name for TalkBack**, every gesture has a twin in a menu, and every screen is drawn at 200 % text.
  - A row's own acts sit on the very element TalkBack stops at, the only one whose acts it offers, and the test looks
    for them there: the first app's tests looked at the row's parent and passed while nobody could reach the act.
  - A title over a part of a page is a heading. A line that comes by itself, as a failure over its button, is spoken
    once, except while Talk's microphone is open. Whatever is tapped is at least 48 dp each way [S43].

## §7 The account

### §7.1 Signing in

- **D-16 Three doors: Google's own sheet, Apple in the browser, and a code by email.** Signing in is never asked for
  before a person wants something that needs it. No account is locked out: whoever began on the iPhone or on the web
  finds the same door here.
- *Google.* The system's Credential Manager shows Google's sheet and answers a signed statement of who the person is,
  with a nonce of ours in it [S10]. The backend's two doors for a phone are Rust's alone (`services/accounts`), and
  production has them from the day that service takes the C++ server's place; until then Google *could not finish*.
  - `POST /v1/auth/google/nonce`, without a body, signed in or not: `201 {nonce, expiresAt}`, good for fifteen minutes.
    The nonce goes to Google exactly as it is.
  - `POST /v1/auth/google/native {identityToken}`. Signed out it answers `{user, session, created, privateEmail}`; with a
    credential it adds Google to that account and answers `{user, attached: true}`, also where Google opened it before.
    `410 google-nonce-expired` is a nonce that was spent, is too old or was never ours: the way begins again by itself,
    once. `401 google-failed` is about Google and `401 unauthenticated` about the session, so whoever adds Google signs
    in again first. `409 identity-taken` is SH-39.
  - `DELETE /v1/me/sign-in-methods/google`: `204`, and a `404` is gone too, as was asked.
  - Only `attached: true` has added Google. A session in its place is an answer that cannot be read: its token is not
    kept and nobody changes accounts by it.
  - `CredentialManagerSheet`, in `system`, shows the sheet over the activity that stands there and hands its answer on
    unread. Closed says nothing. Where the phone has no Google account or none of Google's services nothing went wrong,
    so a quiet sentence under the doors says what this one needs, and that email does not. Whatever else ends the sheet
    is SH-17, and we are told.
  - Google ends some of its own refusals as if the person had closed the sheet, among them that of an app whose
    certificate its console does not know [S48]. Only the text tells them apart. *Account reauth failed* is such a
    refusal: SH-17, and `google.sheet_refused` for us. *[16] Cancelled by user* is reported of both, so it counts as
    closed, and step 36 looks at it on a real phone.
  - Whoever leaves while the statement is on its way is signed in by nothing that comes after, and the session that it
    opened is ended. Once the account is open and the phone writes its session down there is nothing left to leave:
    that person is signed in, and is not counted as one who left. Apple's walk ends the same way. Google's stays in the
    app, so a process that dies on it leaves nothing to take up.
  - As an account leaves the phone, by a sign-out or by a sign-in turned away, the sheet forgets whom it knew
    (`clearCredentialState`), so that the next person is not taken for them.
  - `windmill.googleClient`, a property of the build, is the name that Google knows the accounts service by. It is no
    secret, but it is set only with the switch to the Rust accounts service, together with a client in Google's console
    for each certificate that signs the app: Google answers no app that it does not know by both. Empty, as in every
    build until then, offers nobody this door, and keeps Google's half of the sheet, with its activities, out of the
    app.
- *Email.* `POST /v1/auth/magic-link` with `door: "app"` and `POST /v1/auth/verify-code` with a bearer session, as the
  iPhone has it. No change on the server.
- *Apple* has no sheet on Android, only its page in a browser. This door is a walk out of the app and back, told whole
  below.
- What a sign-in does to work already on the phone is engine.md §7.10, with its two questions (SH-22, SH-23).
- The session's token, the AI installation's credential and an attempt at Apple's page lie in one file under a key of
  the Android Keystore, outside every backup. A key the system lost means signing in again, never a crash; one that is
  out of reach for a moment changes nothing. The token of an account that left stays in the file, owed, until the
  server has ended its session, so a sign-out without a network is made good later.

**The walk to Apple and back.**

1. Rust draws a random *verifier*, and the phone writes the *attempt* into the sealed file of its credentials: the
   verifier, the moment, who was signed in, and what the person wanted when the sheet opened. Only then does Rust order
   the browser. The verifier ends the walk, so it lies where a session's token lies and in no backup; a phone that lost
   the file's key has lost the attempt, and nothing else by it.
2. The browser opens `GET /v1/auth/apple/browser/start?challenge=` with the verifier's SHA-256 in 64 lowercase hex
   digits, and finds a `404` while the server has no identifier at Apple. The server keeps a row for
   fifteen minutes: that digest, a *state* and a *nonce* it drew. It redirects to Apple with both, and asks for the
   name and the address, which Apple then sends only as a form posted to a server [S34].
3. Apple posts its answer to `POST /v1/auth/apple/browser/return`. The server spends the state, once; redeems Apple's
   code; checks the statement as `/v1/auth/apple/native` does, its nonce among the rest; and keeps the identity in the
   row under a *return code* that opens once. It redirects to `https://windmill.works/signin/apple` with that code.
   The link holds no session, no name and no address. A walk the person cancelled, or that failed, ends at the same
   address with a word in place of the code: `?code=` and 43 characters, or `?error=cancelled`, `failed` or `expired`.
4. The link opens the app. Rust finds its attempt, has the code written into it, and only then sends
   `{returnCode, verifier}` to `POST /v1/auth/apple/browser`, as the account when one is signed in and only adds Apple.
   The answer is that of the other two Apple doors: a session, *attached*, or an Apple ticket with its questions
   (SH-26). The ticket is written into the attempt before the question is asked. As with Google, only `attached: true`
   has added Apple.
   `410 apple-return-expired` is a code that was spent, is too late or was never this walk's: the walk waits for its own
   again, and whoever adds Apple is first told by `/v1/me` whether the door is there. `401 unauthenticated` is about the
   session and spends nothing.

**The link is the app's alone, and worthless elsewhere.** Where the browser has an *Auth Tab*, it checks by the site's
own file that the address belongs to the app that opened it, and hands the link straight to that app; other browsers
open a *Custom Tab*, and the system opens the link in the app, whose address it is (D-19) [S35]. Where a phone has not
checked the address yet, a small page of ours stands there with one button that opens the app by its package name
(SH-97). Whoever else gets hold of the link can do nothing with it, because the code opens only with the verifier, and
that never left the phone. Any app can open such a link too, so an `error` in it is a word on the sheet of a walk that
waits and ends nothing, and a code that comes while another is on its way is tried after it. After eight codes that
the server did not take the walk ends and says so. The codes that wait go with the process, so whoever dies with a
stranger's code on its way presses once more. And a link that reaches a phone with no attempt of its own is
dropped, so nobody is led into an account that is not theirs.

One intent asks for either tab, since a browser without an Auth Tab reads it as a Custom Tab. So the app looks for no
browser and asks Android for no list of them. `BrowserTab`, in `system`, sends it over the activity that stands there and
is handed the answer, also through an activity made anew. A tab that was closed says nothing. Where the browser could
not check the address, or found this app missing from the site's file, it keeps the link to itself: the sheet says that
Apple could not finish, and we are told. Where the phone has no browser nothing went wrong, so a quiet sentence under the
doors says that this one needs a browser, and that email does not.

`windmill.offersApple`, a property of the build, says whether the app shows this door at all. It is off in every build
until the accounts service knows the door. The shrinker takes a door that is not shown out of the app. CI builds the
release as `gradle.properties` says and runs `check-app.sh` on it, so the request that turns the door on is the one that
has its code checked.

**The process dies while the browser is in front**, which on a small phone is the ordinary case.

| When it dies | What happens |
|---|---|
| While the person is at Apple | The attempt is on the disk. The link starts the app, or brings the tab's answer to an activity made anew [S36], and both are the same word to Rust: *a link opened the app*. The walk goes on at 4. |
| After the link was heard, before the answer | The return code was written into the attempt when it was heard, and the next start sends it again. If the server had spent it and only the answer was lost, it refuses, and the sheet says that Apple could not finish, over its doors; a door that was being added is found by asking the account. Nothing is made twice: Apple names the same person the second time. |
| While it is asked whose account it is | The ticket is in the attempt, and the question is asked again. |
| After the answer | The write that keeps the token forgets the attempt. The sign-in is the engine's (engine.md §7.10), and a cut-short one stands on You (SH-24). |

Where the token cannot be written nobody is signed in, the session is ended, and the attempt is forgotten too, since what
it holds is spent. Where the disk does not take that either, the next start asks with it once more and says that its time
ran out.

A link that starts the app is heard before anybody knows who is signed in. So it waits until the stores and the file of
the credentials have been read. The offer the walk began on rises again with it.

A file that the phone cannot open is no lost one. The rooms are there without it, and each time the app comes to the
front the account is looked at once more, with whatever waits for it. In between nobody asks.

Closing the tab leaves the sheet as it was. A new press replaces the attempt. It is forgotten
where another account is signed in than when it began, and where it stands more than fifteen minutes from the phone's
clock, before or after, since a person may set that clock. A code that has come is sent all the same: whether it is late
is the server's to say.

**What the server lacks for it.**

- *The three doors and the attempt's row.* `POST /v1/auth/apple`, which takes a code of Apple's, cannot serve: it was
  made for the code an iPhone's own sheet gives, so it speaks to Apple under the iPhone app's identifier and names no
  address to return to, and no page of the web uses it. Everything behind it does serve: the ticket and its questions,
  the attach, the sealed token. The state lies in the row and not in a cookie, as Google's redirect has it, because
  the browser sends no `SameSite=Lax` cookie with a form that Apple's page posts.
- *A second identifier at Apple*, a Services ID with the return address registered, in one group with the iPhone's
  app. Apple grants it beside an app that is in the App Store [S34], which 1.0 is. Apple names a person alike to all
  apps of one team [S34], so an account begun on the iPhone opens here; step 19c proves it with one.
- *Which identifier each kept token belongs to.* Apple revokes a token only under the identifier the person signed in
  with [S34]. So the door, the ticket and the owed revoke each keep that beside the sealed token, and the sweep that
  revokes speaks to Apple under it.

### §7.2 A new phone

- **D-17 A new phone set up from the old one opens signed in, with nothing lost.** From April 2027 Google Play
  requires the first half of every app with signing in, new or not, whether it is asked for or optional, through the
  Restore Credentials API; an app without it loses visibility and part of its right to publish [S11]. What the system
  carries to the new phone is a key; the server keeps its public half and accepts a signed challenge for a session.
  The backend needs three doors: keep a key, give a challenge, exchange a signature. Signing out removes the key, so a
  phone whose person was signed out opens signed out.
- **The stores go too,** so a signed-out person loses nothing either. All four files are in the device-to-device
  transfer and in the cloud copy, the cloud copy only where it is encrypted end to end, a flag Android has for this
  [S12]. The tokens, the installation's credential and the guards are in neither (`noBackupFilesDir`), so the copy knows
  that it is a copy. A file goes with its write-ahead log; Android closes the app while it copies [S12].
- **What goes is a list of what may, never of what may not:** the folder `stores/`, and nothing beside it. It is written
  twice, `res/xml/copied_to_a_new_phone.xml` for Android 12 and later and a second one for Android 11, and `check-app.sh`
  holds both in the built app, word for word. A new file of the app's or of a library's therefore stays on the old phone.
  So that nobody leaves one behind without knowing, `drive/new-phone.mjs` names every file the app keeps, and fails for
  one it does not know, in the release as in the probe.
- **Android copies the files of an app that is not running** (`PROPERTY_USE_RESTRICTED_BACKUP_MODE`, in the manifest).
  Up to Android 15 that is always so. From 16 on the system and whoever makes the copy decide unless the app asks for it,
  and may start `WindmillApplication` for the copying. It would open the stores and write to them, or empty a log, while
  Android reads one file after the other, and on the new phone it would make new stores before the old ones arrive. A
  copy could then hold a store and the log of another moment. If that line is ever found gone, put it back before
  anything else is looked for.
- **Each of the four files finds out for itself that it was copied**, by its guard: a random word that stands in the file
  and once more outside every copy. Where the second is missing or another's, a product's store takes a new replica id
  (engine.md §7.11), and `phone.db` drops what the old phone alone goes on with: its events, the ids they went under, what
  was said of its notifications and a door of the AI service that was shut to it. What a person chose or made stays.
- **Without the key a signed-in phone opens paused.** It has everything, under its person's name and address (SH-33), and
  what they write waits. It asks no service for anything before they sign in again (SH-25), and then sends what waited,
  also what the old phone has sent already: the services know it by its ids. This is what the first half looks like until
  the key exists, and afterwards wherever the key did not come over.
- **The name and the address stand in `phone.db`, and nowhere else.** The vault holds an account's id and its credential.
  A sign-in writes them before any store hears of it, so whoever a store names can be shown; a sign-in that is turned away
  takes them back. They go in one write with the rest that is the person's when the account leaves, by a sign-out or a
  deletion, and no event, report or log carries them.
- **What was under way on the old phone** is its own to end, and the new one goes by what it can know:

  | On the old phone | On the new one |
  |---|---|
  | work that no service has | it goes from both, and stands once |
  | a workout under way | it goes on. The notification is asked for anew |
  | a deletion asked for, whose answer nobody heard | it is asked for once in each start, without a session (§7.3) |
  | a deletion that was confirmed | it goes on to its end |
  | a sign-in cut short | it ends there, and the person signs in again. What was made stays |
  | an answer of Coach that is being written | signed in, the old phone ends it, and the new one looks on. Signed out nobody else ever would, so it is *interrupted* here |
  | a file that was set aside | it stays on the old phone |
  | a file of a newer version of the app | it does not open and is not touched, as in §5.1. The newer app finds a copy still |

- **A limit: words of a page join, and are never dropped.** What the copy had not sent of a page is sent again once its
  person signs in, though the old phone has sent it too. It stands once where the page still says it, or was only added to;
  it stands beside the page's words where the old phone wrote over it since; and it is back where the old phone erased it
  since, because nobody can tell it there from new writing (engine.md §6.11). Routines, steps and sets that were deleted
  stay deleted.
- **A copy from before the account was deleted** still names it. Once the account is erased nobody can sign in to it, and
  the same address makes another account. For this phone that is somebody else, so the old one is signed out first, with
  the question of every sign-out about what no service has, and the new account sees nothing of it.
- Android's cloud copy ends at 25 MB for an app [S12]. A phone whose files are larger has the direct transfer alone.
  This is a limit we state and do not work around.
- **The key: what the phone asks of the accounts service** [S11]. It is a WebAuthn key that Google's services on the
  phone make and carry, so the service speaks WebAuthn for it and for nothing else yet. Its `rp.id` is `windmill.works`.

  | When | What is asked | With a session |
  |---|---|---|
  | the first quiet moment after a sign-in, and in each start until it is done | to keep the key: its id and its public half, beside this session and never among the ways to sign in. The account's random id is its `user.id`; the name and the address stay out of it. Nobody checks who made a key, so the phone draws that challenge itself | yes |
  | each start of a phone set up from another, until a session has been there | a challenge, for nobody by name, where the key that is here is of the person whom `phone.db` names. The phone has it sign words of its own first, and so knows whose it is without asking | no |
  | then | a session for the signed challenge. The service finds the account by the key | no |
  | signing out | the key goes with the session, and the phone lets go of its own half | yes |

  The service takes signatures of our app alone: Google's services write into each the hash of the certificate that
  signed the app, so it holds the list of ours, as the site's file does. It asks for no finger and no face (`uv` is false
  and `signCount` stays 0). A challenge serves once and for minutes. Ending all other sessions and deleting the account
  end the account's keys too, and a key that nobody has used for long ends by itself, since an app that is taken off a
  phone tells nobody. The session of a new phone is a new one, and the phone then makes a key of its own: until that is
  kept, the old phone's sign-out would take the only one.
- **What `phone.db` notes of a key is struck out before the next one is made, and written only after the service's `204`.**
  Google's services hold one key for the app, so a new one takes the place of the last at once. A note that outlived its key
  would promise the next phone a way in that is gone. A phone that dies in between makes another key, which costs nothing.
- **A phone comes in by a key once: before any session has been there.** Say a new phone came in by the old one's key, never
  made its own, and was lost: its person ends its session from the old phone, whose key still opens the account. If a refused
  session were a reason to try the key, the lost phone would let itself in again. So it lets go of the key without asking
  anybody, and a copy that is made of it gets no way in either.
- **The app does one thing about the key at a time, and to its end** (`RestoreKeyKeeper`). Say a phone lets go of its key,
  and its person signs in again before Google's services are done: were the next key made meanwhile, the late clearing would
  take it away, and the note would call *kept* a key that is gone. The library cannot see that. So whatever the account
  comes to meanwhile is looked at once the task before is over, and never beside it.
- **Nobody waits for the key.** No start, no page, no sign-in and no sign-out is held up by Google's services or by the
  service's doors, and nobody is told that something failed there. On a phone without Google's services, or with old ones,
  the app is as it is without the key. A new phone shows at once what the copy brought. Until its key has answered, and for
  four seconds at most, nothing says there by itself that its person is to sign in again: neither the menu of the rooms nor
  Coach's page. *You* and whatever they press lead to the sign-in all the while. Whoever is quicker by hand stays, and the
  session that the key opens is ended.
- **A key that cannot answer yet is asked again.** Google's services of a phone that is minutes old may have yet to fetch the
  part that holds keys, and those minutes are just when the key is wanted. So for as long as no session has ever been there
  the app asks again each time that it comes to the front, and once by itself after a minute. The key then opens the account
  wherever its person is by then, and *Syncing paused* goes from the menu of the rooms. Nobody is led anywhere, as after a
  sign-in by hand on such a phone: the rooms hold what the copy brought. It never opens the account under a sheet or a page
  of the sign-in: whoever has begun goes on, and the key waits until they are through or have turned back.
- **A copy in Google's cloud, where Google can close it.** Google keeps a key there only for whoever has a backup and a
  lock on the phone, since that lock closes it. The app asks for it, and only where Google answers that this is missing
  does it ask once more, for a key that goes from phone to phone alone. Nothing of this is said to the person;
  `restore_key_kept` counts how often it is which. Whoever sets a lock later keeps the key without a copy until their next
  sign-in makes another. Letting go works without a network; the copy in the cloud goes as the phone is online again, or
  after 57 days [S50].
- **`windmill.restoreKey`, a property of the build, says whether the app keeps a key at all.** It is off until the accounts
  service has the three doors, and has them for the certificate that signs the app. The doors open first: while they answer
  `404` a phone would make a new key in each start and be turned away each time. Off, the app holds nothing of Google's for
  it. On, its manifest gains a service and four activities of the libraries `androidx.credentials` and Google's own, none
  of which another app can open, and no permission, no provider and no query. What it adds to the first start has yet to be
  measured, and stands here before the property is turned on.
- **Left out: a phone to which the key came and the stores did not.** That is rare, and to look for a key before the
  introduction would hold up everybody who starts anew. Its person signs in by hand.
- The privacy policy MUST say that a person's own Google backup can hold a copy, before the first version is public.

### §7.3 Leaving

Signing out, and deleting the account with its thirty days of grace, are the iPhone's flows (SH-40 to SH-42, SH-47 to
SH-52). Google Play asks for a way to delete in the app and one on the web [S13]; the web has it.

**One plain request deletes the account**, `DELETE /v1/me` with the account named, as the iPhone and the web send it. No
store is touched before the service has said `200` and `phone.db` holds that it did:

1. `phone.db` keeps that the deletion was asked for, and only then does the request go out. From its first step nothing
   else goes out or comes in for the account, so an answer to a write cannot cross the deletion.
2. `200` means closed, to the first request as to a repeated one. `phone.db` keeps it, with the day until which the
   account can be brought back. Everything after this line needs no service and is done by whatever process comes next.
3. The account leaves the first store and its credential goes, and then it leaves the other two. It goes whole, its
   unsent work, its drafts and its rows in `phone.db` with it. What the phone shows of a product outside the app is taken
   down, and the photos taken for Coach go.
4. The files that were set aside (§5.1) go last, all of them. One may hold work that somebody else here has not sent, and
   nobody can tell them apart, so the page says so before the person chooses, and only where such a file lies there.
5. The logs of the files are emptied, and the note goes. What another account keeps in the same stores is not changed.

**The page says what goes before anything goes:** how many changes no service has confirmed, and the file that was set
aside where there is one. It counts again for as long as it is shown, and nothing can be deleted before the first count.
The person types the account's address, and one question follows the red button. Nothing takes the request back, so the
page stays until it is known what came of it. Where nothing came of it, *Try again* asks nothing more, until another
address is typed or the page is opened anew.

**It also says who goes on charging,** since a shop charges until its own customer cancels there
([subscriptions.md](subscriptions.md) §6.4). The plan is read as the page opens, and again whenever its person comes back
to it, as from where they cancelled. Nothing can be deleted while the first reading is under way. Each shop that charges
has a sentence of its own, and a plan that was cancelled says that its shop charges no more. Whoever has no plan reads
nothing of one, and nothing moves on their page unless the answer takes longer than half a second.

**A plan that could not be read holds nobody up.** The person reads that any subscription goes on until they cancel, and
deletes their account all the same: a service that is down never keeps anybody from leaving.

*Manage subscription* comes with the sale (step 33, SH-88): before it no subscription is from Google Play, and nothing on
the phone changes one from elsewhere.

**The page after says until when signing in brings the account back,** and stands until its person has read it. It stands
from the moment that the phone knows the account is closed, so also where a step after the second fails: it then says that
the account's data is still here, and *Try again* clears the phone alone. Nobody stands in an account that is closed: Back
leaves the app there, no tile and no shortcut leads past it, and the next start of the app shows it again. Whatever is
written meanwhile would go with the rest.

**The answer may be lost on the way.** Nothing is deleted then. The phone looks into it at its next start and, where the
service said nothing or could not do it, also as the app comes to the front and as the network returns. `GET /v1/me` with
the same session says `200` while the account is open, and `401` once it is closed or the session ended for another
reason. Only after a `401` is the request sent again: a close ends the session that asked for it, and an account that is
closing is answered as the first time, whoever asks, with the same day. A first request that is still on its way as the
account is looked at may close it afterwards: the phone is then as if signed out elsewhere, and signing in brings the
account back.

| What the service says to the request | What the phone knows | What becomes of it |
|---|---|---|
| `200` | the account is closed | it leaves the phone |
| `401` | the account is not closing: it is open and its session has ended, or it has been erased | everything stays, and so does the note |
| anything else, or nothing | not whether it is closed | everything stays, and so does the note |

No other refusal proves anything: it may come from what stands before the service, after an answer that was lost. Only
the `200` of `GET /v1/me` proves that the account is open, and then the note goes. After a `401` to the request nobody
can say which of the two it is. The page then says that it is not confirmed, and that signing in shows it. Whoever signs in has the account, as always within the thirty days, and the note
goes: signing in brings a closed account back.

**A phone that has no session left asks once,** each time it starts: one that was set up from a phone on which the
deletion was under way (§7.2), or whose credentials were lost. It sends the request without a session, which closes
nothing: the service answers it for an account that is closing already, and with `401` for every other. After that `401`
the phone asks no more until its next start. No answer, or a `503`, is asked again as above.

**Signing in to the same account while the phone still removes it** lets the removal end first, on what the phone held
before, with no service asked meanwhile. The sign-in then goes on into empty stores, and the account fills them. Where
the process dies between the two, the next one ends the removal, and the person signs in again.

**The two states that prove that nothing closed (SH-52) do not exist here.** They belonged to a request with a receipt,
which carried the time it was made: a phone whose clock was wrong was refused for it, and one that came too late found no
receipt. The accounts service takes it no more. The plain request carries no time and leaves no receipt, so no clock can
refuse it, and it can be asked again for as long as the account is closing.

**The installation that Coach asks with stays**, and stays bound to the deleted account, also once that is erased
(`services/accounts/AUTH.md`). Signed out, Coach then asks for a sign-in, as after every sign-out; whoever signs in asks on their
own allowance. Letting it go would give a free allowance to whoever deletes an account.

## §8 Around the app

- **D-18 Notifications: one, and only because a person started a workout.** An ongoing notification with the movement,
  the set and its target, the time since the last set (before the first, since the start), *Log set* and *Open*.
  Android 16 may show it as a Live Update with a chip in the status bar: a workout the person started is one of the uses
  Google names, and a notification qualifies by its form (a standard style, a title, ongoing, no layout of ours) [S14].
  The right to notify is asked at the first Start (GY-47), and *No* costs only the notification. It goes by itself when
  the rule for a stale workout closes it. Nothing else notifies.
  - **It is silent**, when it comes and when a set changes it. Its channel has default importance, no sound and no
    vibration from the first version on: once a channel exists, only the person can change how it behaves [S44].
  - **On a locked phone set to hide sensitive content it shows the routine and the clock alone** (the owner's ruling).
    The set, its target and *Log set* appear once the phone is unlocked. A routine's name is not sensitive and may be
    shown.
  - **The tile keeps the same rule.** On such a phone, locked, it shows the routine alone, and *Log set* asks for
    unlocking first. Where the app cannot tell how the phone is set, it takes it for one that hides. What opens the app
    asks for unlocking on every locked phone.
  - On Android 17 a card shows the app's own icon unless it asks for the notification's small one [S45]. Ours asks, as
    its boards draw it.
  - Swiping the notification away only turns it off: the workout then says *Notification off*, with *Show* beside it.
  - **A workout that is hidden in the app keeps its notification and its tile.** *Hide workout* clears the app's own
    page, and a set is still logged from outside.
- **D-19 Links.** The app opens a shared roadmap's page, `/t/t_…`, and the way back from Apple, `/signin/apple`. A
  person's own address, `/app/roadmap#/app/…`, stays with the browser and is read in the app where it is pasted. What
  tells it from the rest of the web app stands after the `#`: no manifest can name that, and the site's own file, whose
  finer rules Android 15 and later read, can close what the manifest names and open nothing beyond it [S15]. So the
  manifest names the two, narrowly and nothing more. The owner allowed `/t/t_` on 2026-12-30, on `windmill.works` over
  https alone. An address that begins like a roadmap's and names none opens the app too, which says that this roadmap
  can't be opened, as the iPhone does.
  - The site's file names every certificate Google signs the app with, which is not ours (§10).
  - Its finer rules stand in this order: `/t/*` with `#/browse*` is excluded, then `/t/t_*` opens the app, then
    `/signin/apple` does. The last has to be among them, since where a file has rules an address that fits none of them
    stays with the browser.
- **Sharing out** is the system's sheet with a link or a file. Export writes the same Markdown file as the iPhone.
- **Photos** come from the system's picker and the system's camera, so the app asks for neither right. The microphone
  is asked for at the first press of Talk.
- **D-20 Windmill One is sold through Google Play from the first public version on, under the rules that stand.**
  Google Play lets an app sell a digital subscription only through its own billing and lets it lead nobody elsewhere
  to pay [S16]; there are programmes for some countries, which the first version leaves alone.
  - The subscription service gains a `play_store` adapter, which subscriptions.md §3.5 already describes: a purchase
    token and the chain of tokens behind it, the account's hint, Google's message as a hint and then a read of the
    state; its door `/v1/stores/play-store/notifications`; and a claim door,
    `POST /v1/subscription/play-store/claims`.
  - The phone claims a purchase through the backend and the service acknowledges it once it is bound: a purchase
    nobody acknowledges in three days is given back to the buyer [S17]. A purchase waiting for its payment entitles no
    one.
  - On each open the app asks Google Play what it holds, so there is no *Restore purchases*.
  - R-8 of subscriptions.md is settled and applies as it stands: no buy control while the account holds a live
    subscription from any store, and an account charged twice is told so and where to cancel.
  - Until the paid line is open for `play_store`, `purchasable` does not name it, and no screen offers, prices or
    mentions a purchase.
- **D-21 The AI service from an Android phone.**
  - A signed-in phone asks for passes as the account. A signed-out one as an installation: `POST /v1/ai/installations`
    issues it a credential, as on the iPhone. **The iPhone does not use App Attest** (gym_coach.md §8.2), so nothing
    has to stand in its place: what limits a signed-out person's cost is the allowance of each installation, the
    limits for each network address, and the service's own ceiling for everyone.
  - Google's counterpart is the Play Integrity API. It would tie the app to Play's services for a signed-out person's
    first question, has a default limit of 10,000 requests a day, and its memory of a device across a reinstall is a
    beta [S18]. It is not used. It is added at one door, where an installation is issued, if the ceiling for
    signed-out people is ever reached by installations that ask nothing else.
  - Nothing goes to a model before the person has turned that feature on (SH-53 to SH-59). Where no answer can be read,
    since none was given, or the file it is kept in was lost or does not open, the feature is off, and the person is
    asked before the first word is sent.
  - **A door that is shut is not knocked at all day.** A signed-out phone that is answered `503
    anonymous_ai_unavailable`, where an installation is issued or a pass is signed, keeps the day of UTC and the
    version of the app in `phone.db`. While both are the same it asks neither door and gives that refusal itself, so the
    question goes back to its field. Any other day opens it, an earlier one too, so a clock set wrong and then right
    costs one question at each change and never a wait. An account's phone does not read the note.
  - **An answer can be reported in the app** (RM-114, GY-89). Google Play requires it of every app that makes content
    with AI, without leaving the app, and expects the reports to be used [S19]. The report goes to `POST /v1/feedback`
    and carries the question, the answer and what the person adds, which is what the dialog says it sends. The Rust
    accounts service takes 32,768 bytes of a report (`context: coach-answer`) and 2,000 of anything else. Of a longer one
    the phone cuts the answer alone, between two letters, and the text says so; a photo is named and not sent. It goes
    with the session where there is one, and signed out as well. `Account doors CI` sends the longest one to the real
    service both ways.
  - **Echoes are read from the journal's service while the journal is in front**, and held in memory alone. Their whole list
    is read as the journal comes to the front, as the network is back, as somebody signs in and as they answer the
    question. After that only the page written last, on this phone or another, is asked for every 15 seconds, and only
    while something may come of it: the service leaves a page at rest for an hour at most after a save and then takes
    seconds to look at it ([journal-service.md](journal-service.md) §7.2), so the phone stops 70 minutes after the save. A
    service that does not answer is asked less and less often, down to every 4 minutes. With nothing written the phone is
    still. Where Echoes are off the list is still read, since what was found before stays, and nothing new is waited for.
    Signed out, or before the question is answered, nothing is asked. All of that is read from the answers alone, which say
    whose they are and whether the journal still has its question: those of whoever left decide nothing for whoever comes.
  - **The question about Echoes stands over the journal as it opens**, and nobody writes on the page until it is answered.
    A person may have answered it on another device, so it waits up to 3 seconds for the account's answers; those that come
    later take it away.
- **D-22 It tells us what fails, and never what a person wrote.** Sentry for Kotlin and for native code, with Rust's
  symbols and the shrinker's map kept with each upload; Android's own record of why the last process ended (a crash, a
  freeze, too much memory) read at the next start and reported once. A report carries no id of the installation and none
  of the device's state that Sentry's library adds by itself (battery, storage, boot time), as on the iPhone. Before it
  leaves it also loses its message, request, user, extras, every breadcrumb and the text of every exception, since each
  can hold a person's words; an exception's type and its stack stay. Screenshots, the view hierarchy, replay, logs and
  traces are off. A test reads a caught report for all of this, so the privacy page can say of Android what it says of
  iOS. **A report stays on the phone until an answer came for it.** It goes out once in every start, and leaves the
  phone when Sentry took it or refused it, or when a hundred newer ones lie there: no age ends it. Sentry's own library
  holds to that for a report of the running start alone and deletes an earlier one once it was sent, answered or not;
  `KeptReports` mends that. A report whose answer was lost therefore arrives twice, with one id and one moment. Sentry's
  list shows it once; the count of its issue may hold both. The rest is in
  [ANDROID_OBSERVABILITY.md](../ANDROID_OBSERVABILITY.md). Events go through `POST /v1/events` as `android`, with the
  iPhone's names and values, queued in `phone.db`. An event names a failure by a word we wrote, never by a class's name,
  which the shrinker changes. Rust's reports are a closed list of names, codes and counts. Every step of §12 ships with
  its events and its failures; there is no later step for telemetry.
  [ANDROID_OBSERVABILITY.md](../ANDROID_OBSERVABILITY.md), beside the iPhone's, lists them.
- **D-23 The words are the iPhone's, in eight languages from the first screen.** Each Kotlin module holds its own
  strings. A script fills them from the iPhone's catalog, and it stops at a sentence the iPhone does not say, unless
  `words.json` holds it with its reason: it names Google, a gesture, or *phone*. A language needs one too where the
  iPhone's names the iPhone itself, as German does in 49 sentences that say *this phone* in English. A string ships in
  all eight languages or not at all. Android's own page chooses the app's language, from Android 13 on [S20]. Numbers
  keep Latin digits, as on the iPhone: a sentence takes each as a text, since Android would write a number in the digits
  of the language. A time of day follows the phone's own 12- or 24-hour setting, which on Android is no part of the
  language [S46]; the zone, the clock and the language are read when the moment is drawn. In a typed number a comma and
  a dot are the same mark, since the keyboard's maker decides which of them it offers [S47].
- **No text says that the journal is private, unshared or never processed.** This holds for the store's listing too.

## §9 Which phones

- **D-24 Android 11 and later, 64-bit phones, built for the newest Android.** By Google's figures of 1 October 2026
  about 88 % of phones run Android 11 or later, and about 78 % run Android 12 or later [S21]. Several of the app's
  eight languages are spoken where older phones are common (*assumed*; the console shows it once people come), so the
  tenth part in between is worth the little it costs. Google Play takes a new app only if it targets at most one
  year's older Android, API 36 today [S22]; the app targets API 37 from its first day, so nothing has to be moved to
  it later.
- The library is built for `arm64-v8a`, and for `x86_64` in test builds only. It MUST be aligned for memory pages of
  16 KB, which Google Play asks of every app with native code [S23]; the pinned NDK does it, and a check on the built
  bundle holds it.

## §10 Release

- **D-25 Google Play is the only way out.** No file to download by hand.
- **The name.** `works.windmill.app`, the iPhone's. Files under that name were once given out by hand, signed with a
  key of ours. Google now registers each name to a verified developer and may ask for a proof with a key that already
  signed it [S24]. So that key is kept until the name is registered. Whoever has the old app removes it by hand first,
  since Android refuses an update signed by another key. If Google refuses the name, it becomes
  `works.windmill.android`: nothing else depends on it but Google's sign-in settings and the site's file for links.
  - *That key* is kept outside the repository. Its certificate's SHA-256 is
    `e911c90024117df99a2852a0d7820889e3d8a399506a8557148af7171c63e2bb`.
- **Signing.** Google holds the key that signs what phones receive, and may sign with more than one, for newer and
  older phones [S40]; we hold a key that signs what we upload. A lost upload key is replaced through the console; a
  leaked one signs nothing a phone accepts.
- **The way up.** One workflow, started by hand, `android-release.yml`: build the bundle, check it (§11.2), upload it
  to the internal test. The first bundle goes up by hand, since Google's interface for programs only changes an app
  that exists [S25]. From the internal test a version is promoted, never built again.
- **An update takes nothing away.** From the first upload on, whoever writes something the phone keeps in another form
  has the new version read the form before it as well, and every one since the first, because a phone may skip versions.
  That a person has to sign in again is a decision, and never what a change of form happened to do. It holds for the
  file of credentials and the rows of `phone.db` as for the stores, and for each name by which the phone knows a part of
  ours: the icon, the tile, the shortcuts, the notification's channel, the job, the key in the keystore. Tests hold the
  first version's forms and names as they were written then (*of the first version*, *in the first version*). One that
  turns red asks for a second form beside the first, and not for a new value in the test. The drive of §11.3 holds the
  rest, over the version before and a real key. Nothing older was ever given out, so no code reads it. What stood open is
  gone: Android ends an app's activities, and takes down its notifications, as it puts in a new version [S49].
- **What Google Play asks before the first public version:** the privacy policy's address; whether there are ads
  (none); an account the reviewer can use, which `tools/reviewer-account` makes with a code that does not change,
  since a reviewer gets no mail; the audience's age; the content rating; which data is collected and why; the health
  declaration, which every app must file and in which Gym is *Activity and Fitness* [S26]; a plain word of what the
  microphone and the camera are for, before the system asks, since a health app owes it [S37], which *Turn on Talk?*
  (SH-54) and the privacy policy give; the web address for deleting an account; pictures and texts for the listing in
  eight languages. The answers are drafted, form by form and each with the file it rests on, in
  [declarations.md](../marketing/play-store/declarations.md), which also says what is missing before they can be filed.
- **Thresholds that cost visibility:** 1.09 % of people meeting a crash in a day, 0.47 % meeting a freeze [S11]. Both
  are read with every upload.

### §10.1 The developer account

- **D-29 The account is a personal one to begin with, and the app is built to move to another.** Google's pages say
  this of a personal account, and this follows [S32] [S38]:

| What Google says | What follows |
|---|---|
| It is checked by an official identity document, and by a real Android phone, not rooted, with Android 10 or later, signed in to the Play Console's app. | Both stand ready at step 4. The phones of D-28 are there before it. |
| The app may become public only after a closed test: at least twelve people who stay in it for fourteen days in a row, then questions about what they did and what was changed for it, then a review. | Step 36 needs those people and that time. More than twelve are asked, since one who leaves and comes back begins again. They are people who would use the app, since Google asks whether they did. The test opens as soon as a stranger can live with the app, from step 24 on, and runs beside the building. |
| The listing shows the holder's legal name, the country and an address for mail. Once the account sells, it shows the full postal address. | **Before step 33 it MUST be decided under which account the sale opens:** this one, with that address shown, or an organization's, to which the app has moved by then. An organization's shows its own name, address, number and telephone. Step 33 begins with an account that can sell, so this is decided before its first line and not before its release. An organization is best chosen before the closed test opens (*When*, below). |
| An organization's account is a new account, with a D-U-N-S number that can take thirty days. No page says that a personal one can become it. An app can be transferred. | The way to an organization is a move of the app, below. The number is asked for early if that is the choice. |
| Health apps, "such as medical apps and human subjects research apps", need an organization's account. Fitness is not named among them, and the wording does not close the list. | The health declaration is filed as the first of the papers, before the closed test, so Google's answer comes while a move costs little. If Google asks for an organization, the app moves, and nothing in it changes. |

**What a move must not break.** Google takes along the people, the subscriptions, the reviews, the listing and the
declarations. It leaves behind the test groups, the orders made before, and every right and link to other services
[S39]. So nothing of ours may know the app by its developer account: no code, no setting, no address. It is known by
its name and its certificates, which stay.

- *Signing.* The key stays with Google and with the app. We ask for no new one at a move. The site's file and Google's
  sign-in settings hold a list of certificates, never one, so a key added later is a line added first.
- *Signing in.* Google's settings live in a cloud project of ours, to which the new account is added as an owner.
  Apple's know nothing of Google Play. The restore key hangs on our address on the web and on the app's certificate.
- *Links.* The site's file names the app and its certificates, and neither changes.
- *Purchases.* The `play_store` adapter speaks to Google as a service account of ours and names the app. At a move the
  new account gives that service account its rights and names the topic for messages again, before the old one's end.
  The change is finished within `RENEWAL_SLACK` (subscriptions.md), since a renewal nobody could read ends an
  account's plan after that. Orders made before can be given back only from the old account [S39], so that one stays
  open. Both accounts have the same currency, or Google takes the app down until it is published again [S39].
- *Releases.* `android-release.yml` signs in as a service account too, which gets its rights in the new account the
  same day.
- *When.* Before the closed test opens, or after the public version. During the test it would cost the test: its
  groups do not come along, and the fourteen days begin again.
- The list of these acts is kept in `apps/android/README.md`, *Moving the app*, and grows with each step that adds
  one.

## §11 How it is proven

- **D-26 Each layer is proven where it is cheapest, and the phone proves only what a phone alone can.**

### §11.1 The ladder

| Where it runs | What it proves |
|---|---|
| **Rust, on the Mac and in CI, with no Android** | Every shared vector of the kit, the three products, Coach's turns, Talk's stories, the Graph and the AI wire. The client's corpus and transcripts through SQLite, by the same runner the replica uses. The replay fuzz with a process killed at every step, over real files, from client 8 on; before it, a turn killed at each of its statements. A device and the real services' rules in one process: a tap, the server's admission, a second phone. |
| **Kotlin, on a JVM** | The theme: each colour, style of type and corner as Figma has it, and whatever may stand on a colour can be read there. The binding: every call once, against the library built for the Mac. The driver: each order carried out, with a played network. The words: complete in eight languages. A caught report: nothing in it that D-22 shuts out. |
| **Pictures, on a JVM** | Each part of `design`, in the gallery: light and dark, and at the largest text. Each screen from scenes that Rust made (`testing`), so a picture shows what the rules would answer: light and dark, 360 dp, the largest text, a long language, a wide window; and what TalkBack would read. Compared with the board once, by a person, and with itself after that. |
| **On a phone, by cable** | The release drive (§11.3), the flows only the system can show, and the budgets. |

- Pictures run on Robolectric, which draws Compose on a JVM with Android 17's own code, and Roborazzi takes and compares
  them. Every machine draws the same picture to the byte, so nothing is allowed to differ and no picture is taken for a
  machine of its own. Half-transparent layers are the exception: each rounds a colour once more, and another processor
  may round it one step of 255 otherwise. So a picture says how many of them lie on each other: a sheet over a page is
  one, a dialog over that sheet two. Each lets a pixel be one step off in every channel, and any other difference fails.
  Google's own tool for pictures is being moved into the Android build plugin, and the form that stands alone is no
  longer kept up [S27]; it is looked at again when it is stable.
- What the shared vectors prove on Android: that this Rust and the Swift and JS answer alike. There is no Kotlin
  column in any vector. Before each upload the vectors also run once on a phone's own processor, since that is where
  the library runs.

### §11.2 What is checked of every bundle

Its size against the budget; that it holds nothing of the probe, neither its page nor its calls nor a byte of the shared
cases; 16 KB alignment; the list of permissions, exactly (the network; its state, by which the driver
hears that there is one again and sends at once what waited; notifications and their promoted form; microphone;
billing); no cleartext traffic; that it speaks to the real services, which no other build may name (`check-address.sh`);
all eight languages; symbols kept; and that the library names no folder of the machine that built it. What the app cannot hold yet is checked from the step of §12 that brings
it, whose row says so.

- **A panic's words never leave, whatever they say.** No search through the library and no rule of wording can promise
  it: Rust's own panics quote, and one that cuts a text inside a character quotes the text. What is held is where the
  words can go. They end at two doors: the one entry every call runs in, whose hook and whose catch drop them (D-13);
  and the report, which carries no exception's text (D-22), for a panic UniFFI catches outside that entry, in a
  constructor or in a call that only hands bytes over. Each door has a test, and the drive sends a panic with planted
  words.
  What Android itself notes of a crash is no door of ours: the text of a failure nobody caught stands in the phone's log
  and in the record Android makes of it.

### §11.3 The release drive

- **D-27 No upload without the drive, from the first upload on.** The counterpart of `tools/release-e2e` for the
  iPhone: the build that ships, with its shrinking and its optimised library, on a real phone.
  1. Fill an account with a year of work on the local stack (`tools/release-e2e/grown.mjs`, which both phones share).
  2. Install the last upload's twin (below), sign in, wait until everything is there, write in each room.
  3. Install the new version's twin over it. Open it. Everything stands.
  4. Kill it from outside in the middle of a workout, a page and a Coach answer. Open it again. Everything stands.
  5. Turn the network off, write in each room, kill it, turn the network on, open it: it is on the server once.
  6. Sign out and in again.
- What it installs is the upload's *twin*: the same commit built the same way, but for its two addresses and a key of the
  Mac's own that signs it. The twin is kept with its upload, so the next drive has a version to update from.
  The phone reaches the Mac's stack through the cable (`adb reverse`), so no right to the local network is needed.
- **The twin is a build of its own**, `twin`, which starts from the release and shares its library. The probe cannot
  stand for it: it carries pages of its own and another library. `check-twin.mjs` holds the two against each other.
  Every file is the same to the byte but five: the code, its profile, the manifest, the resource table and the
  network's rules, which only the twin has. In those the two addresses and what plain HTTP needs may differ, and
  nothing else: a word, an instruction or an attribute more is named and fails the check. Two constructors take the
  address of the services and are written otherwise by the shrinker, so of those only the words are held, and whatever
  else they do otherwise is printed.
- **Two addresses, and the build decides both:** whom the app speaks to, and whom it tells what fails. They stand in one
  file, `Services.kt`, of which there are two. `src/release` has the real services, and tells Sentry's address that the
  release is built with. `src/cable` has the machine at the other end of the cable for both, with all that plain HTTP
  needs, and every build but the release is made with it. So no word on the command line gives a release another
  service, or lets the crash of a drive count as one that a person had.
- The drive exists before the first upload, when it only installs, opens, kills and opens again, and grows with each
  step of §12.
- **On an emulator first,** until a phone is on the cable and something was uploaded: `drive/grown.mjs`, which
  `.github/workflows/android-grown.yml` runs by hand, and for a request that changes the drive itself. It meets the
  services of `main` on throwaway databases. It does all six. The version before is the first commit whose sessions this
  version can open (#1259): one before it leaves everybody signed out. What was written on it with no network goes with it
  into the new version, which sends it. Coach's answer is held in its middle by the stack until the app is dead. After the
  six the same account is opened on another phone, one that never had the app.
- **What it costs** that drive tells at its end, and judges by nothing: from the icon to each room with what is kept
  there, and the memory after two and after ten passes through the rooms, each beside the same of an empty account, and
  the empty account beside the version before on the same emulator. An emulator says how two figures of its own stand to
  each other and never how fast a phone is, so the gym's first reading alone waits for a phone. The figures of two runs
  are never held against each other (§11.5). After each sign-in it says how long it took to the first room, and to all of them, by the app's own events:
  on the phone of a person with years behind them that is the first thing they wait for. The app itself tells Android when
  a room has its content and not its bar alone (`reportFullyDrawn`), and Android measures the start to there, for a drive
  as for Play's own figures.
- **Everything stands** means that the phone holds each record as its service does, to the byte, and has nothing unsent
  and nothing refused. `stored_records`, an example of `packages/device/crates/testing`, reads a copy of the stores for
  that, and stops where it cannot read one. A product of which no record was compared fails the drive.
- **Eight flows a phone alone can show**, driven there too: the first plain open; Google's sheet to a signed-in room;
  the walk to Apple and back with the app killed in the middle; a workout logged from the notification with the screen
  locked and the process dead; the tile; a link from another app; the microphone taken by a call during a take; the
  stores after a transfer. Everything else is proven below.
- **What stands on the screen** a drive asks a small app of its own beside ours, the eye (`eye/`), which stays while the
  drive goes on. Android's own `uiautomator dump` tells the same, but it begins anew each time and first waits for a second
  of quiet, and the drives look some 650 times in one run. The eye reads whatever is on a phone, so it is no part of the app:
  no module names it, `check-app.sh` looks for it in every built app, and a drive takes it off a phone that somebody
  carries. TalkBack runs on beside it.
- **What a locked phone shows** the emulator's drive (`drive/outside.mjs`) takes from Android's own record of the
  notification, which proves what Android was given and not what it draws: nobody has seen the locked screen itself yet,
  so the first real phone is looked at for it.
- **Whom Talk's microphone hears** no test can tell either, for each of these is one word to Android whose work only a
  phone does. On the first real phone: a take with Bluetooth earbuds and one with LE ones, spoken from another room, so
  that it is they who hear; one with a recorder running beside it, whose file must stay silent for as long as the take
  lasts; and one in a noisy room, whose words come as they were spoken, without what Android does to a voice for a call.
- **How a phone with an arm64 processor reads a crash of the library** nobody has seen either: the emulator that CI runs
  has an x86_64 one, for which the tables are not made smaller, and on arm64 only gdb has read them (§11.5). So `node
  drive/probe.mjs --abi arm64-v8a` runs on the first real phone, before the first upload. It lets the library crash on
  purpose in a call from Kotlin, and wants the whole way there by name, from Kotlin's bridge to the line. If a name is
  missing, the three flags are taken back.
- **A new phone** is played by the emulator's drive (`drive/new-phone.mjs`) through the transport that Android has for
  trials: straight from phone to phone, through an encrypted cloud copy and through one that is not. That of Android 11
  can only play the last, where nothing goes, so its list is proven for the other two by reading it alone. That nothing
  goes is told from a copy that failed by Android's own answer: it measures the app first, and the transport refuses a
  measure of nothing. A transfer between two real phones is among the eight flows above.
- **A round by ear** goes beside them: every room gone through on a real phone with TalkBack, listening and not looking,
  since a picture test reads the names and cannot tell what a person can reach. In the same round the workout's
  notification is opened with Live Updates switched off for the app, where it must be the ordinary one. The round is
  made before the closed test opens (step 35) and again before the public version (step 36).

### §11.4 The machines

- **D-28 Phones on a cable, not emulators on the Mac.** An emulator beside a build is more than the Mac holds. Two
  phones do the work: a cheap, slow one with the oldest Android we serve or near it, which carries the budgets, and
  one with the newest Android. Both are there before step 4, whose drive needs one and whose account is checked with
  one. A phone costs the Mac nothing while it runs.
- Emulators run on GitHub's Linux machines, which can accelerate them [S28], for a nightly pass over the eight flows
  on Android versions no phone of ours has. Nothing waits for them.
- Google's own farm of phones, Firebase Test Lab, is being shut down in 2027 [S29], so nothing is built on it.
- Rust's build for the Mac is shared by everything that tests; the build for a phone is made only for a phone.

### §11.5 Budgets

Aims we set, to be confirmed or corrected with figures at the step named. Measured on the slow phone, over the account
of §11.3, on the release build.

| What | Aim | First measured |
|---|---|---|
| The library for one processor, stripped, in the release | 7.75 MB; passing it stops the work for a look, and a step to come raises it by its own part, see below. 8.08 MB until its tables were made smaller, 7.4 MB before Roadmap's Coach, 4.0 MB for a phone at step 10, 3.0 MB before the gym | step 3 |
| A call that does nothing, there and back | 20 µs | step 3 |
| From a tap on the icon to the last room drawn | 1 s; the first reading of the gym alone may take 0.1 s of it, and 0.3 s signed out, see below | step 9 |
| From *Log set* to the set on the screen | 100 ms for nineteen in twenty | step 11 |
| The Board of 5,000 steps: first drawn, and after a mark | 300 ms, 50 ms | step 14 |
| The Graph of 5,000 steps: first seated, once each time it is opened | none yet; 73 ms on an M-series Mac, and 78 to 83 ms since the library is built small | step 20 |
| A call of Coach's over 5,000 steps: its list of roadmaps, and 100 changes proposed, reviewed or applied | 1 s each; 0.15 s and 0.2 s on an M-series Mac | step 28 |
| Frames late while scrolling the Board, the log or an answer that arrives | 1 in 100 | steps 13, 14, 27 |
| Memory after an hour of use | no growth between the second and the tenth pass through the rooms | step 20 |

Two open points, both *estimated* from an M-series Mac at eight times its time. That is what a cheap phone of the
Snapdragon 680 takes by published single-core figures (Geekbench 6: 416, against 3,125 for an M3 Pro). A phone has to
confirm them.

- **The first reading of the gym as the app starts.** A person sees the first of it, and its log is read right after.
  Beside three years, with 300 workouts of 20 sets in each, and beside six, the middle of seven openings on a busy
  M-series Mac on 2026-12-31 took:

  | | the first of it | the whole |
  |---|---|---|
  | signed in, 3 and 6 years | 10 and 20 ms | 86 and 182 ms |
  | signed out, 3 and 6 years | 38 and 92 ms | 257 and 618 ms |

  At eight times that a phone takes 0.08 and 0.16 s signed in, 0.3 and 0.7 s signed out. Signed out the most of it is
  what waits in the queue: every workout of the years, whole.
  Where the open workout has a movement that none of the newest thirty had, as one lifted for the first time, the whole is
  read at once and takes a fifth longer than it did.
- **A very long conversation with the gym's Coach.** While an answer grows, its conversation is kept and drawn once a
  second. The aim is that 2,000 messages cost at most twice what 200 do, and 16 ms at 200. Signed in, 200 messages take
  8 ms and 2,000 take 22 ms, measured on a busy Mac on 2026-12-30 and reckoned for the phone, not measured on one. No
  earlier message is read again, but all are gone through. Hardly anybody has such a conversation, and none of it is on
  the screen's thread, so it is left. `long_conversation.rs` in `packages/device/crates/testing` measures it.

**What an act costs as the work behind it grows,** measured on 2026-12-31 for somebody signed out, whose writes all wait.
The times are those of a release build on an M-series Mac, the middle of a hundred acts:

- **Journal.** A page is saved in 0.5 ms, however many others there are. The room that is read again after it read every
  page each time, 8 ms beside 1,000. It asks for the kept view now, as Gym and Roadmap do, so it reads the page that
  changed and takes 0.2 ms. The view holds 1.1 MB for 1,000 pages of 456 letters. The process takes 9.8 MB in place of
  16.6, since the whole readings are gone. A page that is torn on the disk under a running app is found when it is read by
  itself or as the app starts again, and no longer by a look at the room.
- **Gym.** An act read every set of every workout before it wrote, and the reading after it copied them all once more. An
  act reads its own workout now, and of every other set only which workout it belongs to
  ([HeldWorkout](../../packages/device/ARCHITECTURE.md)). The old code and the new were built on one Mac and timed there in
  turns. Each value is the middle of seven turns, and a turn is the middle of 40 sets. Other builds ran beside the last
  three turns, so the values are rather too high than too low. In ms, before → now, with 100 workouts of 20 sets a year:

  | behind it | a set | the gym read after it | a set, signed in | the gym read after it, signed in |
  |---|---|---|---|---|
  | 1 year | 1.3 → 0.5 | 1.5 → 1.1 | 1.1 → 0.6 | 1.9 → 1.6 |
  | 3 years | 4.1 → 1.3 | 5.3 → 5.0 | 2.7 → 1.2 | 4.5 → 3.4 |
  | 6 years | 8.6 → 2.2 | 11.4 → 9.7 | 5.6 → 1.9 | 9.3 → 6.3 |

  Both still grow with the years. What a person waits for longest is the reading, which draws the whole gym.
- **Roadmap is left as it is.** One mark more takes 1 ms beside 300 steps, whether each was marked once or 1,000 marks
  are spread over them. Only one single step that is marked again and again grows dearer, 1.5 ms after 100 marks, 6 after
  300 and 23 after 1,000, since each mark reads those of its step that wait. Nobody does that.

**A start is measured on one machine, or it says nothing.** Each run on GitHub gets a machine of its own, and they are
not alike. On 2026-12-31 the release drive opened the empty Journal in 592 to 633 ms on three of them, in 726 and 776 on
two more and in 943 on a sixth. It looked as if the app had become slower by a fifth, and then by as much again. It had
not:

- What no version of the app takes part in was slower on the same machines. The account was filled in 311 to 315 s, in
  336 and 354, and in 403. The eye answered in 37 to 38 ms, in 43 and 44, and in 58.
- Six versions, which hold every change between the drive that said 633 ms and the two after it, started in turn on one
  emulator within 19 ms of the first of them. The same app, built twice, started 10 ms apart there in one run and 20 in
  another.

So no two runs are held against each other. Whoever says that a start became slower or quicker shows it by
`.github/workflows/android-starts.yml`: it builds the commits it is given, puts them onto one emulator, and starts them
in turn (`drive/starts.mjs`). Below 30 ms it says nothing. The release drive tells a start as a share, of the version
before on the same emulator and of an empty account, and names the machine with a count that is timed on it. By such
shares a year of workouts added 47 to 54 % to an empty start of the gym until each row was read once (#1348), and 26 to
35 % since.

What the linker does for its size stands in `apps/android/core`. Each figure is of one build of the library as the app
builds it, 7,363,128 bytes before, on 2026-12-29:

- **UniFFI's descriptions and checksums stay here,** 155,008 bytes less. UniFFI describes each call and each type in the
  library, for the generator of the Kotlin alone, and exports a checksum of each call. `phone-linker.sh` exports neither,
  and `phone-library.ld` moves the descriptions to the symbols, which the app's build strips. The Kotlin compares no
  checksums on the phone. In their place the build writes the Kotlin of the phone's own library too, out of those
  descriptions, and stops where it is not the Kotlin the app is built with.
- **Functions with the same code are kept once** (`--icf=all`), 59,392 bytes less. Some 400 go, nearly all of them drops
  and collections the standard library wrote out for two types alike. The careful form, `--icf=safe`, saves nothing,
  since Rust does not say which addresses are compared. SQLite compares six functions' addresses, among them how a value
  is freed and whether text is compared as bytes: one of the same code does the same there. Rust promises no function an
  address of its own, and a future's waker is compared by its table, which is no function. What is lost is in a crash
  report: a function that stands for two is named by one of them, with that one's file and line, so a frame may name a
  type the crash had nothing to do with. The frames around it are right, a function that cleans up after a panic is
  never folded, and a panic's own report names its place by itself.
- **The reader of the zone tables is built smallest,** 16,768 bytes less, and a year of the gym takes 1.005 of the
  cycles it took.

The library is built small, and what a person waits for over 5,000 steps is built fast: `product_roadmap` and
`sync_core`, each named in `packages/device/Cargo.toml` with the figure it holds. The binding only hands over what the
others made, and is built smallest. `device_roadmap` was built fast until 2026-12-29. Small, it takes 0.23 MB less, and
the programs that measure the Board, the Graph and the calls over 5,000 steps take at most 1.01 of the instructions they
took; the Board asked for again takes 0.02 ms more on an M-series Mac. The slow phone has to confirm two figures first:
the Board after a mark, and the Graph as it is first seated.

**Rust's own library is built with ours,** since 2026-12-30: 831,616 bytes less, and 0.40 MB less of a download. As
Rust hands it out, it holds a large sort that is written out for each type that is sorted. Built with its own switch for
size, `optimize_for_size`, it holds a small one, and sorting falls from 0.73 MB to 0.07. For that it has to be built
here, out of the sources that come with the pinned compiler (`rust-src` in `packages/device/rust-toolchain.toml`).
rustup brings them with the first build; one that does not find them says how to. Only the phone's library is built so,
by `apps/android/core`. The tests, the services, the website and the iPhone keep what Rust hands out.

- **Two flags of it are promised by nobody,** `-Zbuild-std` and `-Zbuild-std-features`. A released compiler takes them
  only with `RUSTC_BOOTSTRAP=1`. That variable reaches the build scripts of all crates too, and two of them look for it:
  `anyhow`, which then lets an error carry the way it came, and `proc-macro2`, which tells macros more of where a word
  stands. Nothing of ours reads either.
- **The day the pin moves,** build the library once with these flags and once without, on the new compiler, compare the
  sizes and the table below, and only then raise the pin. If the flags are gone by then, the library is larger by as
  much as they save, and passes its budget.
- **Its `core` and `alloc` are built fast,** as Rust hands them out, since every loop runs through them. All of it built
  small takes 40 KB less, and a roadmap of 5,000 steps is read in 1.04 to 1.05 of the cycles.
- **Its `backtrace` is left out,** 104 KB. The report of a panic loses nothing by it: it names the call, the file and
  the line, which our own hook is told. A crash outside of Rust's care is unwound by Android from the library's tables,
  as before.
- **A long list that is nearly in order is walked, not sorted.** The large sort sees that a list is nearly in order, and
  does next to nothing; the small one begins from the front. Three places were changed for that: a roadmap's steps and
  links with those that were just written (`product_roadmap`), and the view that the store keeps of a roadmap
  (`View::with_read`). Whoever puts a few new ones into a long list does the same.

What it may cost: a part that is measured takes at most 1.05 of the processor's cycles it took. A part under 5 ms on an
M-series Mac, and not on the screen's thread, may take 1.25; below 0.1 ms for a whole act no line holds. Measured there
on 2026-12-30, one program at a time, against the same code with the library as Rust hands it out. The first figure is
by the fewest cycles of 4 to 16 runs, the second by the middle one, and all of it is over a roadmap of 5,000 steps:

| What | Takes | Cycles, before = 1 |
|---|---|---|
| **On the screen's thread, as a finger moves** | | |
| Fifty rows of the Board, handed over | 0.007 ms | 1.00, 1.00 |
| Fifty steps, handed to a screen reader on the map | 0.006 ms | 1.04, 1.05 |
| **On the store's lane, as a finger moves** | | |
| The names on the map placed anew, all of it in sight | 0.13 ms | 1.03, 1.06 |
| The same, zoomed in | 0.19 ms | 1.03, 1.02 |
| **Over the 1.05, and taken** | | |
| A roadmap opened, by the call the app makes | 12 ms | 1.06, 1.06 |
| A roadmap and its Board read, without that call around it | 9 ms | 1.06, 1.06 |
| What goes with a step that is to be deleted | 8 ms | 1.09, 1.11 |
| **Under 5 ms, on the lane** | | |
| The Graph again, in the same seats | 4 ms | 1.09, 1.08 |
| The page of a step | 3 ms | 1.10, 1.09 |
| The steps it may follow | 2 ms | 1.17, 1.18 |
| The Board after a mark | 0.4 ms | 1.07, 1.06 |

- **What is over the line** is taken for what the library saves. Each is one call for one thing a person does, on the
  lane and not on the screen's thread, in the largest roadmap there may be. The instructions rise by 1 to 2 %, and no
  single place was found that costs the rest.
- **Below 0.1 ms** the Board that is asked for from a roadmap already read takes twice its 0.07 ms, a routine's last
  workouts 1.8 of 0.007 ms, a page of the log 1.14 of 0.009 ms, and the list of routines 1.07 of 0.006 ms. Each is asked
  for once, as its page is drawn or has changed, and never for a row or a frame.
- **All else that was measured stays within 1.05:** a step made or saved, a list of fifty roadmaps, a year of the gym, a
  proposal of 100 changes, a push, a pull and sixty workouts, between 0.97 and 1.04. Coach's reads of one roadmap took
  1.08 to 1.12, until they no longer wrote when each record was written as text only to compare it. Now they take 0.87
  to 0.92.

**The tables that a panic unwinds by hold only what a call needs,** since 2026-12-31. Every function has a line in them,
which says how its frame lies in memory. A panic that passes through reads it, and so does Android where it writes down
a crash. They were 1.39 MB of the 8.01. Three flags beside the two for Rust's own library, in
`apps/android/core/build.gradle.kts`, make them smaller, each measured on top of the one before. A compiler that does
not know one of them stops the build.

| Flag | What it does | Less, bytes |
|---|---|---|
| `-Zuse-sync-unwind=yes` | Says how a frame lies as it stands at a call, and not after each step by which a function lets go of its frame. Promised by nobody, as the other two of `-Z` | 180,608 |
| `-Cllvm-args=-outliner-benefit-threshold=32` | LLVM lifts a piece of code that stands in several functions out into one of its own, where a crate is built at `z`. It did so for a gain of four bytes, and never counted that each piece takes 28 in the tables. Now a piece has to save 32. 1,503 of 5,467 are left, so there are fewer jumps too | 78,592 |
| `-fno-asynchronous-unwind-tables -funwind-tables` | The first, for SQLite, which is C. Each of its 1,606 functions keeps its line, so a panic could pass through it too. None does today: SQLite calls nothing of ours back but in tests | 31,616 |

- **What it costs** is in a crash of native code, and never in a panic, which passes through calls alone. A crash in the
  few steps in which a function takes its frame can show the function's caller twice. Once it has loaded back what its
  caller held, the caller is missing. The line itself and all above it stand in both. In the arm64 library less than 4 %
  of the instructions are such steps, and none of them is where a call comes back: the 15,408 functions of 17,871 that
  both builds lay out alike were compared, instruction by instruction.
- **They do something on arm64 alone.** For x86_64 LLVM writes the same with them and without, so the library in the
  emulator that CI runs is as large to the byte, and says nothing about them.
- **They were tried on arm64 on 2026-12-31,** in a Linux container on a Mac: the code that is built for a phone, linked
  with Android's own C library and unwinder into one program. 400 tests of `packages/device` pass there, those of a
  panic among them; two that load a library into the running program cannot run so. gdb stopped the program at 536
  places in the products' rules, without the flags and with them: at 535 the whole way there was the same, function by
  function, and at one the caller was missing. Of five crashes four read the same, and one, where the stack ran over as
  a function took its frame, showed the caller twice.
- **To do without it,** take the flag out of `smallTables` or `smallTablesOfSqlite` and raise the budget by what the
  table says.

With the small sort alone, on 2026-12-30, the library was 6,361,592 bytes, and 6,688,432 with Coach in the gym (step
27). On 2026-12-29 it was 7.0 MB: 5.3 MB of code, 1.1 MB of the tables a panic unwinds by, and 0.5 MB of constants. Of
the code SQLite was 0.7 MB, sorting 0.7 MB, the sync client 0.8 MB and the ordered maps 0.4 MB. What is added costs so
much:

- a call on `Device` 4 KB on average, for its export, its way through the door and its turn in the store with the most
  of what it decides. A call on a smaller object, as on a door of the account, takes 0.3 to 1.2 KB. The restore key (§7.2) has
  four of the one and six of the other, and took 30 KB with its rules, its tables and its names;
- a call that changes the account nothing beyond that. Until 2026-12-31 the whole change was written out for each of the
  twelve, since what is said to the desk was a type of its own. Now it goes on in a box (`Device::carry_change`), the
  questions of all the stores go one way as those of one store do, and the library holds 60 KB less;
- a call that fails nothing beyond a jump. Until 2026-12-31 the way from a panic to what Kotlin is told was written out
  for each of some two hundred calls, half of them parts of a picture (`FailureOut::or_read`). **A closure that stands in
  a generic function is written out for each type the function is called with, though it uses none of them;** a plain
  function in its place stands there once. Three such places became plain functions (`Watch::report` in `device_app`,
  `FailureOut::from` in the binding), and the library holds 24 KB less. The other way was tried too, one plain function
  that is handed each call's work as a `dyn FnMut`: it takes 4 KB more, since the work of each call becomes a function of
  its own, with its line in the tables above;
- a question asked of the store (a `TypedQuery`) 0.7 KB beside what its answer is made of. Until 2026-12-30 it was 3.8 KB,
  since the way under a question was written out for each of the twenty: what it reads through, what it lacks, and
  asking again. Now that way is there once and knows a question only by whether it is answered (`Question` in
  `replica_sqlite`), and the library holds 79 KB less;
- an act 2.4 KB in Roadmap and 2.8 KB in the gym's Coach, most of it what the act decides. Until 2026-12-31 it was
  3.0 and 3.4 KB, since the end of `Acting::run`, which turns what was decided into what the store writes, was written out
  for each of the 72. All that differs there is what the act made. Parted from it, the end stands once in each product
  (`Decision::drafted`), and the library holds 47 KB less. The same day the way around an act went the same path, and each
  is 0.5 to 0.7 KB smaller again. The store and all below it know an act only as something that drafts (`Drafting`), and
  what it answers stays with it (`Acting`): 21 KB less. What the door tells of an act was written out in each call's own
  work, and is a function beside it now (`Door::told`): 23 KB less;
- a type that is sorted, or collected into an ordered map or set, 0.6 KB on average. Before Rust's own library was built
  with ours it was 5.3 KB;
- a record of a product 1 to 13 KB, where it was 6 to 29 KB. Seven were counted: a step, a kind, a roadmap and a link,
  and in the gym a routine, a movement of a person's own and one they changed.

The last three are counted in the library's list of functions, before it is stripped (`llvm-nm -S --demangle`), each
address once: for a type all sorts written out for it, and for an act or a record all code whose name carries its type.
So a function that handles two records counts for both.

Where the library passes its budget again, there is a reserve, at a price. On 2026-12-28 all of it at `z`, but for the
two above and `device_roadmap`, and with SQLite and the Graph at `s`, took 0.58 MB less and 18 to 31 % more of the
processor's cycles on the Board, the Graph, a page typed and a year of the gym; a push and a pull were not measured. The
binding is a part of it that is spent.

Two ways were looked into on 2026-12-29 and left:

- **Pieces of code that stand in many functions, kept once.** The compiler can lift them out
  (`-enable-machine-outliner=always`), and each such piece costs a call. By how much a piece has to save before it is
  lifted, 100, 200 or 400 bytes, it takes 430, 360 or 274 KB less. The instructions rise by 1 to 4 %, and the processor's
  cycles by 3 to 15 %, since each call is one more jump to foresee: which is why cycles decide here, and not
  instructions. Now that a row is read quicker, 400 keeps every measured program within 1.05 of the cycles it took before
  that, the nearest being sixty workouts pushed at 1.050 (in time), Coach's reads at 1.049 and the Board at 1.041. That
  is no margin, since an M-series Mac foresees jumps better than a cheap phone does. So it is a reserve that is measured,
  and a phone has to confirm it. The figures are from before the tables got smaller.
- **One sort for all types,** over their places in place of the values, was written and took 0.18 MB less. The small sort
  of Rust's own library does nearly all of that by itself, so the products' rules keep the sort that comes with Rust.

A third is left since 2026-12-31: **the ordered maps in which `product_roadmap` gathers what is written**
(`RecordWrites`), eight of them, each written out for its own record and built fast. They hold about 47 KB, and the speed
of the sync is worth more.

Nor is there anything in Coach's own crates: `device_coach` and `device_ai` at `z` take 6,656 bytes less, with Gym's
Coach in the library (2026-12-29).

SQLite was built fast until 2026-12-28, and never measured small. Small, it takes 0.41 MB less of the library, and a
push, a pull of 20,000 rows and a year of the gym take 0.98 to 1.03 of the processor's cycles they took, and 1.05 at
worst by the fewest cycles of a run.

Since 2026-12-29 it is also built without what no store asks for: its JSON (45 KB), its dates (15 KB), a cache shared
between connections (10 KB), databases handed over as bytes (6 KB) and its outdated calls (2 KB), as SQLite compiled
alone for a phone tells it. One more reserve lies there, and one that was measured and refused:

- **Its virtual tables, 71 KB** by the same measure. A store reads its settings through them (`pragma_…`) as it opens,
  which plain `PRAGMA` calls can do, and a test finds a photo's pages by `dbstat`, which it would have to find in the
  file itself. SQLite warns that not every part can be left out of the source it hands out ready-made, since its parser
  is made beforehand. So this is trusted once the whole corpus and the tests of the killed process and the failing disk
  have run over it.
- **SQLite at `z` is refused.** It takes about 106 KB less of the whole library, and more than 1.05 of the processor's
  cycles in four of six programs: 1.10 for the Board of 5,000 steps, 1.07 for fifty roadmaps in one and for a proposal
  of 100 changes, 1.06 for Coach's reads. A year of the gym takes 1.02. A push and a pull were not measured.

The budget was 7 MB until step 18, whose driver brings the whole of the sync client into the app:

| The library with the driver, for one processor, stripped | Raw | gzip |
|---|---|---|
| All of it built fast, as before | 7.99 MB | 4.06 MB |
| Built small but for `device_roadmap`, `product_roadmap`, `sync_core` and SQLite | 6.96 MB | 3.57 MB |
| The same with pulling, the live connection and forgetting, *estimated* from what they add to the web's module | 7.3 MB | 3.7 MB |

So 7.4 MB leaves step 18 a tenth of a megabyte beyond the estimate and no more.

Roadmap's Coach (step 28) is why it went past that. Without it the library was 6.69 MB, and with it 7.64 MB, or 3.61 and 4.13 MB
with gzip. Of the 0.94 MB 0.75 MB is code, and the rest the constants and tables that go with it:

| What it is for | Code |
|---|---|
| The turn, and its records: kept so that a turn whose process has died goes on, and read as the iPhone and the web write them | 214 KB |
| A proposal: folded over the roadmap as it is, shown change by change, and written once it is applied | 183 KB |
| The abilities that read | 119 KB |
| Rules of `product_roadmap` that the screens have no use for | 116 KB |
| The room: a conversation, the list of them, what an answer read | 41 KB |
| The calls and their types for Kotlin | 40 KB |
| Rust's own collections of these types, and the like | 33 KB |

Nothing single in it can go. The largest function takes 20 KB, a fortieth of the code, and it is the one that folds a proposal. The
turn, the call to the service and the picture are shared with Gym's Coach already and cost nothing a second time. Whatever
else is left out is something that a person would miss, or that the iPhone has. `z` for `device_roadmap` stays refused, since
the Board is made there, and the pieces of code kept once stay the reserve until a phone has confirmed them.

By 2026-12-30 the folders (step 17b), the end of an account and Echoes' part below the screens had come beside it. The limit
is set for what is built and for what is being built:

| What the library holds | KB |
|---|---|
| All of the above, measured in one build | 7,791 |
| The page that deletes an account (step 22), measured on its own branch | 6 |
| Echoes on a page of the journal (step 29), 1 KB as measured on its own branch, and one small call and a record that are still to come: an estimate | 10 |
| The rest of Roadmap's Coach (step 28), its room and its review with the marks on the Graph: an estimate | 20 |
| Air, for mends | 50 |

Rounded up to the next 50 KB that is 7.9 MB. Activity (step 23) took 11 KB, Share (step 23) 11, somebody else's roadmap with its
fork (step 23) 24, the page that a link to one opens (step 23) 26, a workout's link (step 23) 6, Coach's two calls for
it (step 23) 9, a report and a block (step 23) 11, and the plan (step 31) 13 for its read and 2 for its page, by which it is raised.

The call of Talk (step 30) took 120 where 100 were put aside, by which it is raised again: its rules are 47 KB, the desk that
looks into a press and gives the orders 22, the calls and types for Kotlin 12.5, and all the rest 38, most of it unwind tables
and constants. That is a lot of small rules, each there once. Its room, which is nearly all Kotlin, took 3 more, and its
microphone is Kotlin alone.

The key that opens a person's next phone (step 21) took 30,464 bytes for its ten calls, 20,944 of them code and most of the
rest the tables a panic unwinds by. Its half on the phone is Kotlin, with one event more in the library.

The one way under a question then took 79 KB away (2026-12-30). By that day mends had eaten 39 of the 50 KB of air, so 25 go back
to it, and the limit falls by the other 54.

On 2026-12-31 the restore key was found to have taken 30 KB of that air without a word, since there was room for it. So the
limit is now what `android-app` weighs with the smaller tables, and 20 KB of air for small mends.

**A step that comes raises the limit by its own part, in the request that brings it, and says why where it takes more.** So
growth that nobody planned still stops the work. The `app` check says what the library weighs, what it weighed in the last green
run of `android-app`, and what is left. The parts, each by what a like step took:

| Still to come | KB | Like |
|---|---|---|
| The restore key's way through Google's services (§7.2) | 3 | its four events and calls, an estimate |
| The sale (step 33) | 30 | the end of an account below its page, 31 |

That is 33 KB. The folders and the end of an account were put at 130 KB together and took 157, so a fifth is added here: with
all of it in, the library is forecast at about 7.77 MB.

## §12 The build order

Each step is one pull request, or two where a server's half stands alone; whole, tested, small enough to review.
*Needs* names the steps before it, *client n* the step of `sync-client.md` that must have landed, and *boards* the
rows of the table of screens that must be drawn. A step waits for its own boards and for no others. Rows marked
*Later* or *Not at all* are never needed.

**The ground.** Nothing here waits for the Rust client.

| # | Step | What it proves | Needs | Boards |
|---|---|---|---|---|
| 1 | **The old app goes.** Everything of Appendix A, first and alone. Done. | Every other workflow is green; no document or test names what is gone, and of the pages only those Appendix A names. | — | — |
| 2 | **The products' rules get their home** (D-4). Done. | The services' own tests, their images, their dependency checks. No behaviour moves. | — | — |
| 3 | **The bridge.** `packages/device` with `app` and `android`, `apps/android` with `app` and `core`, the Kotlin made at build time, CI. One page: it runs the products' read vectors on the phone and shows size, start and the cost of a call. Sentry catches a Kotlin crash, a Rust panic and a native crash. | That the line of §2 holds at its price. The figures decide between JNA and JNI, and whether anything of §4 must change, while there is nothing to change yet. | 2 | — |
| 4 | **A place at Google Play.** The account, the app's entry and name, the keys, the site's file for links, `android-release.yml`, the first drive, the first upload to the internal test: the app as it stands by then. | The way from a commit to a phone, before anything depends on it. | 3; what D-29 names for the account; the two phones | — |
| 5 | **The look.** `design/`: theme, type, the stock controls dressed, our few own, held to a file that a script reads out of Figma; `gallery/`, a page that shows them all. | Pictures of each control, light and dark, at 200 % text. That no colour is copied wrong, and none stands where it cannot be read. | 3 | the style and the components in the Design System file |
| 6 | **The shell**, in three pull requests: the frame, which is the stack of pages and Back, the menu of the rooms, three empty rooms and the languages; the way in, which is the icon, the introduction and Where to start?; and You signed out, with the appearance. Each is drawn for wide windows too. You shows only what works, so a row of it comes with the step that gives it something to do. The probe stays until both phones have run it; a fourth pull request takes it away then. | The first thing that looks like Windmill, and on a phone as soon as step 4 has opened the internal test. From here the check of every bundle (§11.2) holds all eight languages, and its list of permissions grows with each step that asks for one. | 5 | SH-01, SH-03 to SH-12, SH-27, SH-31, SH-36, SH-43, SH-94, SH-95; SH-02 waits for `phone.db` |

**The store.**

| # | Step | What it proves | Needs | Boards |
|---|---|---|---|---|
| 7 | **`sync_replica_sqlite`.** The replica on SQLite: the store, the loop, the readers, what changed, the panic's path, `phone.db`. | The client's corpus through SQLite; a kill at every step over real files; a photo beside a key's neighbours; no `WITHOUT ROWID` under a value. Every exported function runs in the one entry ([the binding's rule](../../packages/device/ARCHITECTURE.md)), and a check says so: the entry alone can make what a call answers, and the library's own list of its functions holds none that answers anything else. | client 3c to begin, client 4 to end | — |
| 8 | **`kit`.** Drafts, acts, refusals and ids. Its local days and zones came before step 7, with the journal's reads: they need no store. | The kit's vectors. | 7; the readers of client 7b, which wait for nothing of client 5 to 7 | — |

**Signed out: each room whole on one phone.** The three strings, 9, 10 to 13 and 14 to 17, can go side by side after
step 8. Each needs client 5 as well: only its `engineStart` makes a store's first replica and first instance, and
until a store holds a replica every gesture is answered `not-writable`.

| # | Step | What it proves | Needs | Boards |
|---|---|---|---|---|
| 9 | **Journal: the page.** Tonight, writing, earlier pages, the menu, a page deleted. | **The first version worth keeping on a phone.** One person, one room, no account, and nothing written is lost when the phone kills the app. Every layer of §3 is used once. To settle with it: what an exception of Kotlin's own may quote of a page, as one does of a number it cannot read, since Android writes the text of a failure nobody caught into its own record (§11.2). And what Rust cannot hold: half of a surrogate pair, which a Kotlin text has where an emoji was cut or a keyboard is in the middle of one. A text a person typed is made well-formed before its call is packed, each half turned into U+FFFD, as on every client; ids and keys are never mended so, and no page is refused for it. To check there: UniFFI's own conversion throws at such a text as its template stands, which would close the app over a keystroke. | 6, 8, client 5 | JO-01 to JO-12, JO-35, JO-37 |
| 10 | **Gym: routines and movements.** | Forms, dragging, pickers; the catalogue; routine and movement vectors. | 6, 8, client 5 | GY-09 to GY-11, GY-13, GY-15 to GY-21, GY-23, GY-85 |
| 11 | **Gym: the workout.** | The rack, sets, rest, swaps, the receipt; killed in the middle and found again. | 10 | GY-12, GY-24 to GY-37, GY-39 to GY-44 |
| 12 | **Gym: outside the app.** The notification, the tile, the shortcuts of all rooms. | A set logged with the process dead: on a locked screen that shows everything, and after unlocking on one that hides it (D-18). | 11 | GY-45 to GY-49, SH-92 |
| 13 | **Gym: the log and the records.** | The reads: history, records, weigh-ins, over a year of work. | 11 | GY-50 to GY-55, GY-59 to GY-64 |
| 14 | **Roadmap: the Board.** Titles, lists, marks, swipes, several at once, New Step, a pasted plan, Set Aside. | The largest list there is, at 5,000 steps, against its budget. | 6, 8, client 5 | RM-001 to RM-014, RM-016, RM-025 to RM-029, RM-031 to RM-034, RM-053 to RM-056, RM-089 to RM-091 |
| 15 | **Roadmap: the step, kinds, the guide, Details, export.** | Editing text, notes, subtasks, links, requirements; the words of an unsaved step after a kill. | 14 | RM-039 to RM-043, RM-045 to RM-052, RM-058 to RM-062, RM-081 |
| 16 | **Roadmap: the Graph.** | The layout's vectors bit for bit in Rust; drawing 5,000 steps under a finger. | 14 | RM-020 to RM-024 |
| 17 | **Roadmap: roadmaps inside roadmaps.** | Openings, outlines, ways back, steps completed elsewhere. A roadmap is attached to a step and detached again. Making one under a step is left out, as on the iPhone (docs/design/ios/roadmap.md): no board has a door to it. A device could make one only once a `Draft` of the kit can call and predict in more than one scope; the client reads such commands already. | 15 | RM-063, RM-064, RM-066, RM-067, RM-070 to RM-074, RM-076 |
| 17b | **Roadmap: folders.** The list by folder; a folder made, renamed, ungrouped and deleted, its guide, a roadmap filed in one or made in one. | `folders-actions.json` and the two cases of `roadmaps-actions.json` that name a folder; tests of two phones for what `folders-undo.json` says of a delete that stood. | 17 | the iPhone's boards of folders, carried over |

**The account.** Needs the whole client.

| # | Step | What it proves | Needs | Boards |
|---|---|---|---|---|
| 18 | **The driver and the network.** Push, pull, the live connection, leaving, the job behind, against the local stack with a session given by the test. `android` joins the surfaces of roadmap's and journal's registries. The driver relies on the live cookie coming first in an answer, or that rule and its test go (Appendix A). | Two phones in one test; a kill between every order and its answer; no network, bad network, a frozen process. | client 8; one room of 9, 11, 14 | JO-10, RM-017, RM-018, RM-030 |
| 19a | **Signing in and out, by email.** The two questions, You and Account signed in, syncing paused, the update asked for. The probe and the debug builds, and so the emulators of CI, already have an address of their own for the services, and `check-address.sh` holds every built app to it. | The lineage rules over three stores, and every cut-short sign-in taken up again. That no build but the release names production. | 18 | SH-13 to SH-15, SH-18 to SH-25, SH-28 to SH-30, SH-32 to SH-37, SH-40 to SH-42, SH-44, SH-45, GY-14 |
| 19b | **The door with Google**, with its two doors on the backend. **Built:** the calls, the account's page with its providers (SH-38, SH-39), the words, Google's own sheet, the button in the sign-in sheet (SH-16, SH-17), and what a sign-out clears of it. **Left:** the client's name at Google and the switch of the accounts service; until then the app offers Google nowhere. | A nonce used twice; no Google account on the phone; a door added and removed. | 19a | SH-16, SH-17, SH-38, SH-39 |
| 19c | **The door with Apple**, with what the server lacks for it (§7.1). **Built:** the walk, its questions, the browser's tabs over the app and the way back. **Left:** the server's half in production and our identifier at Apple, the site's page and its file for links; until then no build shows the door. | An account begun on the iPhone opens here; the app killed at each point of the walk; the link in another app's hands; each browser with and without an Auth Tab; a token revoked under its own identifier. | 19a | SH-26, SH-97 |
| 20 | **The drive with a grown account** (§11.3), whole. | From here every upload carries a year of work over the version before it. | 19a | — |
| 21 | **A new phone.** The restore key and its three doors, what is copied and what is not. **Built:** what the first start on a copy does, and what Android copies, proven through its own copy (`drive/new-phone.mjs`); the library's half of the key (§7.2); the app's half, behind `windmill.restoreKey`. **Left:** the doors of the accounts service, which are written and wait for their release, and then the switch. | A phone set up from another opens signed in, as a new replica, signed-out work included. The rules copy `stores/` whole, and `set_aside/` and the guards never. | 19a | SH-96 |
| 22 | **Deleting the account,** by the plain request (§7.3). **Built.** *Manage subscription* on the page (SH-50) comes with step 33. | The answer lost on the way, and the phone that asks again; a process that dies between any two steps, over real files; another account's kept work beside it; what stays unconfirmed; every state of a plan, by the examples of the contract. | 19a | SH-47 to SH-52 |
| 23 | **Sharing and links.** Share, a reader's roadmap, a fork, a shared workout, links from other apps, Activity. **Built:** Activity, of a roadmap and of one step; Share; somebody else's roadmap by a link that is pasted where a step chooses its roadmap, or that is tapped in another app, and a copy of it; a workout's link, which Coach makes and ends too; a roadmap's report, and the block of whoever made one. | Addresses' vectors; a link on Android 14 and on 15. | 17, 19a | RM-036 to RM-038, RM-044, RM-068, RM-069, RM-077 to RM-080, RM-082 to RM-087, GY-56 to GY-58 |
| 24 | **Gym: workouts the account has not taken.** **Built.** | Each reason, fixed and tried again. | 13, 19a | GY-65 to GY-68 |

**What answers.**

| # | Step | What it proves | Needs | Boards |
|---|---|---|---|---|
| 25 | **The AI service from this phone.** The ask, AI services, the installation, the pass, one call. A door that answered `503 anonymous_ai_unavailable` is asked again on the next UTC day or by the next version of the app, and not before (D-21). You shows its row *AI services* to a person who is signed in: its switches are the account's and count at once. | The wire's fixtures; no word leaves before *Turn on*, nor once the file with the answer is lost or does not open. | 19a | SH-53 to SH-59 |
| 26 | **A Coach turn**, for no product. | Every turn story: the gate, a lost connection, a refused pass, a kill in each round. | 3 to begin, 8 to end | — |
| 27 | **Coach in Gym**, with its setup, notes, photos, proposals and the report of an answer. A call whose input holds U+0000, in a key or a value, is recorded without its input, since the commit refuses that character (engine.md §7.1). A withdrawn question goes back to the chat's draft in the withdrawal's own commit (coach-engine.md §5): the `localOnly` device row `chatDrafts` of gym's registry (engine.md A.2), which moves no version of it. Coach is not offered `share_session` and `revoke_share`, since only the account makes and ends a link, until this step or step 23, whichever comes later, adds the two. Signed out, You gets its row *AI services* here: until Coach can be asked there is nothing on this phone to switch. The import of a setup's drafts is not built: only the iPhone's kept answers call it, and in the service Coach makes a routine by `create_routine`, so the 23 cases of `ImportCoachRoutineBatch` in `coach-onboarding-actions.json` are of a retired route. Owed as soon as `rust-client` is joined: the signed-in side of the proposals over a synced store, by a test of that name: an Apply the account refuses leaves the routine as the account has it, and the card says why. What its screens still need from Rust is listed by board below the tables. | Gym's ability vectors; an answer that arrives without moving what is read. | 13, 25, 26 | GY-01 to GY-08, GY-22, GY-38, GY-69 to GY-81, GY-83, GY-89 |
| 28 | **Coach in Roadmap**, with its review. A kind that an applied proposal recolours is written by plain writes behind one seam, which moves to `roadmap.recolourKind` once `rust-client` is joined into `android-app`. As on the iPhone, there is no Undo of what Coach wrote; what was undone on the web reads *Undone*. | Roadmap's ability vectors; a proposal applied, undone by a newer one, too old. | 17, 25, 26 | RM-019, RM-092 to RM-110, RM-114 |
| 29 | **Echoes.** **Built:** the question as the journal opens, the count under a page, the sheet with *Useful* and *Not useful*, and the walk to an echo's page and back. `drive/echoes.mjs` goes that way on an emulator, through a sign-in and an end of the app. **Left:** a phone on the cable. | An echo opened on its day and back. | 9, 25 | JO-15 to JO-18 |
| 30 | **Talk.** **Built:** its rules, `device_journal::talk`, which answer every shared story. Its call: the check at a press, the live connection, the saves and the last words of a take that was cut off (`device_app::talk`, `app/talk/TalkKeeper`). Its room: the button, the line, the words and all that Talk says (`journal/talk`, `app/talk/JournalTalk`). Its microphone (`system/PhoneMicrophone`). `drive/talk.mjs` goes that way on an emulator. | Talk's stories; a take cut by a call, by leaving, by a dead connection. | 9, 25 | JO-20 to JO-34 |

**Windmill One, and the public.**

| # | Step | What it proves | Needs | Boards |
|---|---|---|---|---|
| 31 | **The plan, seen.** What the account holds, from whichever store. **Built:** the row in You and the page behind it, read anew by whoever comes to them. Nothing of it is on the disk, and nothing that the app lets a person do goes by it. Until something can be bought here (step 33), whoever has no Windmill One reads *Plan*, with nothing beside it that names what they could have. | Every state of the entitlement's fixtures, and those that no example shows: a renewal not yet confirmed, a pause, an end for want of a payment. A plan that this build cannot read is told apart from an answer that did not come. | 19a | SH-35, SH-82 to SH-86, SH-91 |
| 32 | **Google Play in the subscription service.** No app needed. **Built, and held** as a draft into `main` (#1285) until Apple's review of 1.0 is over: the adapter, its message door, the claim inside the service, the acknowledgement. **Left:** the public door `POST /v1/subscription/play-store/claims` of the accounts service, one small request over `main` after it; and what the owner sets up at Google, which the service's runbook lists (§8). | Its own tests with played messages: renewed, on hold, given back, bought again, bought twice; rights taken away and given back, as at a move. | — | — |
| 33 | **The sale,** and with it *Manage subscription*, on the plan's page and on the page that deletes the account, there also where the plan could not be read (SH-50). What tells a person where to cancel a plan that another shop bills is then read once more against Google's text of that day, all of it together: the App Store's line and the web's on the plan's page, and the two sentences about windmill.works on the page that deletes the account. | A purchase with a test card killed at every step and found again. | 4, 31, 32; **the choice of D-29: whose account sells** | SH-50, SH-72 to SH-79, SH-81, SH-87 to SH-90 |
| 34 | **Connected tools**, once the iPhone and the server have them. | — | 19a | SH-60 to SH-69 |
| 35 | **Google Play's papers and the listing.** The declarations first, the health one before all, since the closed test opens only with them; at the end the pictures from the final build and the texts of our own pages that speak of Android. | Every declaration of §10 filed; the reviewer's account tried by somebody else; the round by ear (§11.3) made before the closed test opens. | 24 for the declarations; all that ships for the rest | — |
| 36 | **The closed test, then the public version.** What Maven Central, its mirror and Google send is held to its SHA-256 already (`apps/android/README.md`, *Every file by its sum*). The first build for the store needs Google's door whole (§7.1): the accounts service in production, its client's name in `windmill.googleClient`, and a client in Google's console for our own certificate and for each that Google Play signs with. The request that sets that name is the first in which CI builds Google's half, so `check-app.sh` passes on its release before anything else is asked of it. The first thing tried on a real phone is that door, in a build that the console knows and in one that it does not, and closed by hand in both: how the sheet ends each time, and what *[16] Cancelled by user* stands for (§7.1). More than twelve people for fourteen days in a row, what they found mended, Google's questions answered; then a part of all phones, then all. | Crash and freeze figures below §10's thresholds with real people; the round by ear made again before the public version. | 17b and the declarations of 35 to open it, its rest to go public; the people of D-29 | — |

- **What can begin before the Rust client is done:** steps 1 to 6, step 16's layout, step 26's turn, step 32, the
  products' new reads and Coach's abilities as pure functions over given records, and every screen, drawn from scenes.
  What cannot: step 7's end, and everything that writes.
- **The large ones** are 7, 11, 14, 15, 19a, 27, 28 and 30. Where one grows past what a person can review, it splits
  by its rows, and each part is whole. The small ones are 5, 8, 19b, 20, 22, 24, 29 and 31.
- **What is paper and can begin at any time:** the account at Google Play (step 4), the people for the closed test
  (36), and a D-U-N-S number, if an organization is to sell (33). Each takes as long as others take.
- **Two strings a second pair of hands can take at any time:** the Graph (16), and the server's halves (Google's doors
  of 19b, Apple's of 19c, the restore key's of 21, the adapter and the claim of 32).

### Step 27: its screens

They come in three pull requests: a conversation read, with its photos, what it rests on and History; the proposals and
the notes; and the field, with its photo and the first chat. What every Coach has stands in the module `coach`: the
conversation, the field, History, what an answer rests on, the report. Its words are read into blocks in `coach/answer`,
by the app's own reader of Markdown, which the iPhone's cases hold. What only the gym has stands in `gym/coach`: the
proposals, the notes, what Coach made, the first words, and Coach over a workout.

**A product has one slot in a conversation.** What stands under an answer and only its product knows is an `AnswerPart`,
and the product draws it (`TalkPage`). What it says otherwise than another product is `CoachWords`, and its sentences
for a step, for what was read and for what a conversation came to are `Worded`.

**The acts are values.** To send, to stop, to sign in and to report come to the screens from outside, and one that is none has
no button.

**A proposal is answered on its card and on its page.** Gym's card offers *Reject* and *Apply*, as its boards draw it (GY-72,
GY-85; the owner, 2 January 2027). A tap on one of its changes opens the review, which lists them all over the same two
answers, and there too they are equally wide. What the buttons say while an answer is under way is one rule for both
(`ProposalAnswers`). A removal is asked about first from either: `OpenCoach` holds whose, and `OverCoach` asks. Roadmap's card
keeps its own rule: it never applies, and offers *Reject* and *Review* ([roadmap-coach.md](../design/roadmap-coach.md)).

**A decision is said once.** Where its card is in sight the card says it, and TalkBack is told; where it is not, a line at the
foot does (`PartsInSight`).

**A load stays with its unit.** No line's end comes between them: `Numbers.load(kg, unit)` joins the two, and `words.mjs`
does in every sentence that holds a load. Where a changed value does not fit on one line, what it becomes stands under
what it was.

**The field keeps each letter.** `TypedQuestion` holds what is typed and chosen in one field for as long as the app
lives, and writes it down as it changes, so what was on its way as a screen closed still comes to that field. A field
has a `FieldKey`, what its question is about: one conversation in the gym, a roadmap or a step of it in Roadmap. Whoever
signs in goes on typing where they were (`GymKeeper.followSignIn`): a field that was opened signed out is read again as
theirs, for the gym's file takes nothing more under the phone's name. Whoever signs out takes it along
(`GymKeeper.forgetQuestions`); what was kept stays in that person's store. What the network and an account give stands
in `CoachCalls`.

**A page can bring the words.** The receipt's *Coach* and the picker's *Build my routine* open a new chat with
`BroughtWords`. Into an empty field they go as a person would type them, and those that are asked are sent at once, only
once however often Android begins the app anew. Where something waits in the field they stand above it, and nothing is sent.

**The next question is typed while an answer comes.** *Return* begins a new line, in both rooms, and only the button sends.
While an answer is written in the conversation in sight *Stop* stands in that button's place, and the field takes words and a
photo as ever; they are sent once the answer has ended. The iPhone's Gym closes its field meanwhile.

**A conversation opens for what its person came for** (`Purpose`). *New chat* and *Ask Coach* are for writing and bring the
keyboard; History, *Answer ready* and *View chat* are for reading, and show the beginning of Coach's last answer, wherever
one was the last time. Where the answer is still awaited or has no words the conversation opens at its end. A purpose is
seen to once: what Android ends and begins anew stands as it was left. Whoever drags the conversation reads, and the
keyboard goes.

**Coach says who it is until something was asked.** That is read from History and kept nowhere: the greeting stands in a new
chat while there is no conversation, for whoever is not signed in or has no routine. On a phone that is still being given a
person's history nobody knows that yet, so nothing is said. Whoever deletes every conversation is greeted once more.

**From the tap to the end of the answer.** `CoachCallsKeeper`, one for each product, holds a question's way in the app,
and outlives the screen. It asks for the word about the AI service first, where the library wants one, and goes on by
itself once that is given; it hands the question to `CoachTurns`, which carries one turn at a time and says where its
question stands once the turn waits for something; and it keeps why the last one was not taken. `TypedQuestion` empties
its field once the question stands in a conversation, so one that could not go was never away, and reads its field again
where the library may have put something there: a question that came back, or what was typed about a step that is deleted,
which goes on in the chat about its roadmap. What is read never goes over letters that are not kept yet: it goes on after
them. How an answer ended is said in the conversation, and over the field stands
only what keeps the next question back too. An answer of an account that is paused does not go on until its person has
signed in again, so it is shown as interrupted.

**What holds the next question up is said before it is typed.** Whoever comes to a conversation has the AI service asked for
what is left, once Coach is turned on and while no answer is under way. `Access::ahead` names what the next question would
be refused with, by the rule that names a refusal that came. What an allowance says nothing of stays as it was said, such as
an update that is needed. A phone without a network asks for nothing and says that.

**An answer grows once a second, and its last words come too.** While Coach prepares a change it says nothing for long, and
what it said just before is all a person has to look at. So words that come within a second of the last ones that were
written wait for the end of it, and no longer: after each call `CoachTurn::shows_in` names the time that is left,
`CoachTurns` waits so long and calls `show_text`. Nothing waits where no words do, and a turn that ends in that second
writes them with its end.

**One line to Coach, and it says who holds it.** The phone runs one turn, whichever the product: the service lets a free
account in for one call at a time, so a second turn beside it would be refused in the middle of its answer. A question
asked while the other product's Coach answers stays in its field and says *Coach is still answering in Roadmap. Send
this once it's done.* That goes as the answer ends, and Send is never blocked beforehand.

**An answer that its phone left is ended by any other phone of the person's** ([coach-engine.md](coach-engine.md) §5, *A
turn nobody ends*). While the app is in front it looks each minute, in the gym and in the roadmaps, for answers that are
still being written and that no write has reached for half an hour, and calls them *interrupted*. The half hour is counted
by the server's clock, so a phone that no service tells of a change as it is made ends none. The one that this phone writes
itself is left alone, and a phone that comes back to its own goes on: its end stands over the other's word.

**TalkBack is given an answer once.** Its words come by pieces, and a live region would read each of them. So the room
says the whole answer, with how it ended, as it ends in sight.

`drive/coach.mjs` goes that way on an emulator: the first question and the word about the AI service, a process killed
under an answer, that answer reported, a change reviewed and applied, a reader who is not moved, what TalkBack is given,
German and the largest text.

**A photo is looked at closely** (`PhotoPage`), one that was sent and one that is still in the field: two fingers bring it up
to four times nearer, one looks around in it, and a double tap brings what was tapped to twice its size, and back. *Back*
closes it.

**A photo leaves its file behind.** It is drawn anew, upright, in the two sizes of the iPhone, from the phone's own picker,
camera or files, so neither the place it was taken at nor anything else its file said goes on. The camera writes to one
address in one folder of the cache (`TakenPhotoProvider`), lent for that one photo and to write alone; the file goes once
it is read, when the camera is left, at a sign-out and at the next start. The app does not declare `CAMERA`: once it did, Android would
refuse the phone's camera to it until a person allowed that.

### Step 28: its screens

What stands in `coach` is used as it is; what only Roadmap has stands in `roadmap/coach`, and its proposals in
`roadmap/coach/proposal`.

**The foot says what Coach does.** On the Board and the Graph the way to Coach is wide, *Ask Coach*, and beside the act of a
step it is round, with no words but TalkBack's. While an answer comes it shows the line of its conversation; once that has
ended with nobody looking it says *Answer ready*, or that Coach could not finish, and leads there until somebody has
looked. An answer that its person stopped is not announced. `RoadmapCoachKeeper` keeps those that nobody has seen, for as
long as the app lives.

**A chat is about a step, a roadmap, or all of them.** `ChatSubject` is read with the conversation, by the names of now,
and a new chat takes it from where Coach was asked. The words that wait belong to that, not to a conversation: whoever
begins a question about a step finds it there again, in a new chat and in an old one about the same step.

**A receipt is one line and leads to its step.** `Receipt` says what a call of Coach's has written, in the words of the
shared cases (`packages/api-contract/roadmap/coach/receipts.json`), which its test reads. A step that is gone keeps its
line and leads nowhere, and what was taken back on the web reads *Undone*. There is no Undo here, as on the iPhone.

**Names lead to steps.** Where an answer names a step of its roadmap, the name opens that step (`AnswerNames`), also
while the answer still grows. A name counts only where it stands by itself: *Sail* is not named in *Sailing*.

**History begins with this roadmap.** Its own conversations stand first and the others under *Other conversations*, and the
title's menu narrows it to one roadmap. A tag says what a conversation is about and what came of it.

**A proposal is applied only from its review.** Its card under the answer names the first three changes and has *Reject* and
*Review*. The review shows all of them, on the Graph or in words, and *Apply* stands under it. `ProposalWork` takes the
person's word and outlives the screen. One that is applied leaves the review, and whoever goes back to the roadmap finds
the first new step there. An end that nobody knows is not guessed: how the proposal stands is read again.

**The review's Graph is the room's own, with marks.** `MapGround` is what both share, the camera and the gestures. What comes
is dashed in the accent, what goes lies behind a veil until the proposal is applied, and the legend names only the marks
that are there. TalkBack hears the Graph as one thing, for the list beside it says more of each change.
Where the roadmap is not on the phone, deleted elsewhere or still on its way, there is no Graph and *Changes* stands alone.

**A record keeps the words that are gone.** An applied proposal opens on *Changes*, with each description, note, subtask and
link that it took the place of, to be read and copied. There is no Undo here, as on the iPhone; what was taken back on the
web reads *Undone*.

**Its words are the shared cases'** (`packages/api-contract/roadmap/coach/changes.json`), which its test reads, but for three
that it names: a delete is final at once on Android, so nothing waits for one, and a record's title says by itself that its
changes are applied.

`drive/roadmap-coach.mjs` goes that way on an emulator: a question from the foot of the Board, which says what goes on and
that the answer is ready, a proposal on the Graph and in words, applied, on the Board after the end of the app, where the
search finds it, and its record in German and in the largest text.

### Step 23: a roadmap that a link leads to

**An address of the person's own opens their room there,** with the roadmap or the step it names, on top of nothing. Whose it
is is known once the list has come; where that takes longer than ten seconds the roadmap is asked for as anybody's.

**Somebody else's is shown by the pages of the person's own,** with nothing to tick and nothing to write. It opens on the
Graph; a step's link opens the step. The one act is *Fork roadmap*. The copy takes its place once it is among the person's
roadmaps. How far its owner is comes from a door of the service's, asked once as the page opens and never told who asks.
Where it does not answer, the steps stand as they were planted. A mark that the owner makes meanwhile is seen the next time.

**Where a roadmap can't be opened the page does not say why,** since whoever has its address is not told that a private one is
there. Signed out it offers *Sign in*, for it may be their own. An app that is too old says that it has to be updated.
A fork of such a roadmap, asked for before the page has heard, says the same. The iPhone and the web still say *Couldn't fork
this roadmap. Try again.* there, which never helps, and can follow once 1.0 is out.

**Nobody is asked before a link is followed,** since nothing is lost by it: the page lies on those that were open, and what
was half written there is there after it. Back leads to the app that the link was tapped in; a link that was tapped in this
app leads back to its page. The page outlives its process.

**Which of the two it was the system says,** as it hands the link over (`Activity.getReferrer`), and a link without a sender
counts as another app's. Time does not tell it: a phone may stop an app ten seconds after it was left. An app that gives itself
out for this one only makes Back lead to a page of this one.

`drive/roadmap.mjs` goes both ways on an emulator, by links that another app hands over and by one in a step's note.

### Step 23: a report and a block

Google asks both of any app that shows what other people publish: a way to report it, and a way to block whoever made it.

**A report names the roadmap and nobody.** It goes to the door that Coach's reports go to, under a name of its own
(`roadmap-report`), without the session of whoever is signed in. What a person adds is theirs to leave out, and stays in its
field where the report did not get through.

**A person is blocked by a roadmap of theirs,** since the app is told nowhere who made one. The account keeps the block, so
it needs one, and it counts on every device and on the web. The question says what follows; once it is done the page leads
back to where the person came from, which may be another app, so a line of the system's says it (`Toast`). A copy that they
made stays. Wherever the service does not say *done*, all is as it was and the app says that it did not work.

**The link that somebody was blocked by leads to *Unblock*.** Another roadmap of theirs only *can't be opened*, as a private
one: that they made it is not told. The service is asked about a block only where a roadmap can't be opened and somebody is
signed in.

***Blocked people* in *You*** lists them by those roadmaps, each with *Unblock*, for as long as there is one. *You* shows what
was heard last while the app has run, and no fault; the page itself says that it could not load, and tries again.

**What may be the person's own has neither in its menu.** The two come once all of their roadmaps are known.

### Step 23: a workout's link

**It is made and ended by the gym's service at once,** and needs a connection and an account. The sheet starts anew each time
it is opened, so *Get a link* is how a person sees a link that is live already: a workout has one at a time. What was told
to one account is not shown to the next one on the phone, and a link that was asked for before the sheet was closed is told
to nobody.

**The address is a secret of its workout.** Whoever has it reads the workout, so it stands on the sheet and nowhere else: in
no report, no event and nothing that prints, and another app is given the link alone, without the workout's name.

**It opens in the browser.** The app takes no such address.

### Step 30: Talk

**Rust decides and Kotlin carries.** Whatever happens to Talk is one call, `hearTalk`, and its answer says what is to be done:
open the connection, send this sound, close the microphone. `TalkKeeper` carries that out in one loop that hears what
happened before it hears the next sound, so nothing is heard after an end that has already come.

**A sound leaves when the one before it has left.** OkHttp takes in whatever it is given, so `untilTaken` waits until it holds
nothing more, and only then is the next sound given out. What waits is in Rust, where an end takes it back. What the system's
own buffer of the connection holds cannot be taken back.

**The last words come while the app is behind.** At the lock, Home or a call the microphone closes and nothing more is sent
but the end, and the job of D-12 keeps the process for the fifteen seconds in which the service may still answer.

**The room draws what Rust shows.** `journal/talk` has the interface `Talk` and knows neither the call nor the microphone. While
a take runs the page is `SpokenPage`, the typed words and the spoken ones together, and nobody types: the field keeps what was
typed, so a take that comes to nothing changes nothing. A word that may still change is dim, and TalkBack is not given it. What
a take left is lit until it is touched.

**A press comes after what was typed.** `JournalTalk` hands on what a finger does in its order, and a press only once the typed
words are in the store and the page is today's. Where they cannot be kept the page says so, and no take opens over them.

**A finger that holds keeps its button.** `TalkFinger` says whether it taps, holds or has locked, and while it is down the
button stays under it: Stop comes in its place only as it lifts, and a question waits for that too. In large text a press is a
tap for everybody.

**The microphone hears a person and nobody else.** `PhoneMicrophone` records as for speech recognition, without what the system
adds for calls and videos, 24,000 samples a second. While it is open other apps are silent (`AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE`)
and none of them hears along (`setPrivacySensitive`). A call or an alarm that takes the sound ends the take, and so does an app
that takes the microphone. A call that rings without a sound, as on a phone set to silent, breaks nothing, since nobody has
spoken to anybody else yet; its answer does. Whoever puts earbuds on goes on by those; whoever loses what they spoke into is not
heard by another microphone. Earbuds that Android does not give after all, as where they are taken off at the press, leave their
person heard by the phone. Between two looks it holds no thread, so it closes as soon as nobody listens any more.

**Off is told from taken at the first sound.** Android opens a microphone that is off for every app, or that a call holds, and gives
silence. It says of each recording whether it is silenced, before a tenth of a second is over: so that is a microphone that did
not open, and no take is begun over it.

**The app asks for `RECORD_AUDIO` and nothing beside it.** It is asked for at a press, after every other check has passed. The
manifest says that no microphone is required, or Google Play would hide the app from a device without one.

**TalkBack does not speak into the microphone.** It says a new description or state of the element it stands on aloud, a state
even while the app records, and the time of a take is new each second. So while Talk listens, the line has its state and its
time as a text, which is read only to whoever touches it.

**A press that had to ask goes on, but for one.** After a sign-in it goes on by itself, once the account rests and its answers
about AI are read. The page makes that press as a finger would, and only once nothing stands over it, so the microphone is
never open with Stop out of sight. After *Turn on* the next press takes, since nobody is to be recorded by the answer to a
question.

What is otherwise than on the iPhone, and stands:

- **A press that is owed after a sign-in is lost** where its person leaves the app before it goes on, where Android ends the
  app on the way, or where Apple asks whose account it is. The next one takes. So nothing listens by itself once somebody
  comes back.
- **On Android 11 earbuds do not record,** though journal-talk.md has them record where they are worn (R-9): the phone's own
  microphone does. Android 11 opens theirs only to an app with a second permission, `MODIFY_AUDIO_SETTINGS`, which one old
  version is not worth.
- **OkHttp goes on asking whether the service is there after the end was sent,** since that cannot be turned off for an open
  connection. A service that is silent then for two seconds counts as gone, and the words are fetched by the call's id.
- **The answers about AI are the phone's copy** (`AiPhoneCopy`). The iPhone waits for a read of them that is on its way.
- **A read of the plan that takes more than ten seconds is let go of** and not told as `api_request_failed`. The press then
  says that there is no connection.

### Step 27: what its screens still need from Rust

The part of step 27 below the screens stands in `device_gym` (`packages/device/ARCHITECTURE.md`): the abilities, the turn
and its records, the proposals and the notes. Its calls stand in `device_app` and `device_android`, and in Kotlin behind
`GymCoachStore`, but for whatever starts or ends a turn, which is step 25's. *There* is written and tested; *to build* is not.

An open point, for the day somebody asks: the model does not read an ability's properties in the order of the shared
files. Both phones sort the members of every object by key as they read it, and the AI service sorts them once more
before it asks the provider. In 7 places of Gym's catalog and 17 of Roadmap's the file has another order, which would
reach the model only through a change on all three sides.

| Boards | There | To build |
|---|---|---|
| GY-01, the greeting | `KeepChatDraft` for what is typed or chosen; `Chat::New` for a conversation not begun; `Gym::setup`, whose `offers_setup` is the iPhone's `CoachSetupEligibility`; `PhoneFile::{is_coach_setup_answered, keep_coach_setup_answered}`, one row of `phone.db` for each seat, by the handle of its replica | Nothing. The shell adds that nothing else is open |
| GY-02, a photo | `KeepChatDraft` takes the picture as `ChosenPicture`, under an id of 22 to 64 letters that Kotlin makes (a random UUID), and lets go of the one it replaces; one picture a question; `Gym::typed` gives it back with its bytes, and `Gym::sent_picture` that of a message | Nothing. The ways to a photo, the two sizes and the id stand in `gym/coach/field` |
| A question while the log is still arriving | `OpenTurn` refuses it with `log-arriving`, before anything is written or sent, and it stays in its field; `is_whole` of a conversation, of the list, of the proposals and of the notes, without which no screen says that there is none | Nothing: the turn's end says `LogArriving`, and the field has its sentence |
| GY-03, GY-70, GY-71, GY-75, a conversation | `Gym::conversation` (`RoomConversation`): the messages in order and in windows, each answer with its `AnswerStanding`, what its calls made that still stands, its line, and whether a call needs an account | Nothing. The step's name is a code that Kotlin words |
| A conversation of somebody who is paused | A turn that a process left running is taken up only once its person has signed in again, so until then its answer still says *running* (`CoachTurns`) | Nothing. The room shows it as interrupted while the account is paused |
| GY-05, GY-06, routines saved | `RoomAnswer::made`; `GymAct::StartWorkout` | Nothing. GY-04 is not built (its row says why) |
| GY-07, GY-08, GY-76, GY-78, refused or used up | `EndCode` and `Access` of `device_coach`; `CallRefusal` of `device_ai`; a refused question is back in its field (`WithdrawTurn`) | Nothing below the screens: a turn's end says why in a `TurnRefusal`, with the time what is used up is there again |
| GY-09, GY-22, GY-72 to GY-74, proposals | `Gym::proposals` (`ProposalBoard`, `ProposalCard`, `ChangeBlock`, `ProposalStanding`), `waiting_on` for a routine's row, `GymAct::DecideProposal` | Nothing below the screens. A card's `SentDecision` says that the account has yet to answer, or why it did not apply it, and the card and the review say so |
| GY-05, a movement made (board 2510:82039) | `Made::OfMovement` with its name, its equipment and whether it is one of a pair | The step of its load. A movement on the phone holds none, so the card leaves out the board's third line |
| GY-38, Coach over the workout | The turn tells the model which workout is open; `StandingWorkoutProposal` | Nothing of its own: the same reads |
| GY-69, a new chat | `Chat::New`, `Chat::In`, `Gym::typed` | Nothing |
| GY-77, ended early | `MessageState`, `RecoverTurn` for the turn a process left, `InterruptStaleTurn` for another device's, which `Device::end_abandoned_turns` asks each minute | No act and no read: an answer that broke goes on from where it broke, which is `Turn`'s and step 25's client's. `take_up_gym_coach` runs it |
| GY-79, history | `DeleteConversation`; `Gym::conversations` (`ConversationList`): the newest first, in windows, each with the time it was last asked and what it came to (`ComesTo`), and what is typed for one not begun | Nothing |
| GY-80, what Coach read | `RoomConversation::steps`: for each call that ran its ability, and how many workouts over which weeks and days, or the names the records hold now | Nothing |
| GY-81, copying | `Message::text` | Nothing |
| GY-83, notes | `Gym::notes` (`Notes::has_room`), `Gym::mint_note_id`, `GymAct::{SaveNote, MoveNote, DeleteNote}`, with a delete taken back as every other; `NoteText` takes the one text apart as the iPhone does, `Note::text` gives it back, and `note_length` measures what is typed as a save will | Nothing |
| GY-89, a report | The question and the answer, both in `CoachMessage` | Nothing. `HeldGymConversation::report` makes the call (`AnswerReport`, `AccountCall::ReportAnswer`), and `AccountDoors` carries it |

**A note Coach changed or deleted.** `edit_note` and `delete_note` are written in `device_gym`, by the cases the iPhone
runs. As on the iPhone, both land at once with the call's own record: no Undo holds a deletion, and neither has a card
under the answer, so a person hears of them from Coach's words and from the step's name in What Coach read. Notes is
for everybody, signed in or not (the owner, 2026-12-22), so Coach has `save_note`, `edit_note` and `delete_note` signed
out too, as on the iPhone: `profile.rs` names the three, which the catalog keeps for an account.

Who runs a turn is open too: `GymTurn` and `device_coach`'s `Turn` do no I/O and own no thread, so step 25's client drives
them, and `device_app` keeps the one that runs. The room hears of each write as it does of any other. A person's stop, a
change of seat and a lost connection go to `Turn` as they happen, whichever screen is open. `SweepPictures` is called at a
quiet moment and lets go of the pictures nothing names.

**A link that Coach makes.** `share_session` makes a workout public, and `revoke_share` ends that. As on the iPhone both run at
once: nobody confirms them and no card stands under the answer, so a person hears of them from Coach's words and from the
step's name in What Coach read, and the prompt lets Coach call them only when the person asks. They go by the way of the
workout's own page (step 23): `LinkCall` is `WorkoutLink`'s call, `CoachTurn::next` gives it as `Asks`, Kotlin carries it under
the session of the turn's account, and `hear_link` writes the call down with what came of it. The service is asked only where
Coach's message has room for the call, and Stop waits for its answer. What Coach reads:

| What happened | `share_session` | `revoke_share` |
|---|---|---|
| It is done, or was already | the address and its last day | `revoked` |
| The workout is not with the account, as one that this phone has not sent yet | `refused` | `revoked` |
| No network, no answer in 15 seconds, no session, or an answer nobody can read | `refused` | `refused` |
| Nobody is signed in | not offered | not offered |

So Coach has an address only where the service gave one. Where an end is refused the link may still work, and the prompt has
Coach say so. A link whose answer was lost may stand too, and nobody has its address. The page of the workout does not show it
either, on this phone or on the iPhone: the service has no door that tells of a standing link, so *Get a link* finds it, and
*Revoke* ends it there. Words that Coach wrote before the call stand on the screen while the service takes its time, and its
answer is heard whether they were shown by then or not.

### Step 17b: folders of roadmaps

The website and the iPhone file roadmaps in folders. Until this step the phone reads them only so far as an answer or a page
would be wrong without them: the guide of a roadmap's folder stands before the roadmap's own, for Coach in `get_tree` and among the
guides above it on its details.

Everything else is this step's, in four requests:

1. *The rules and the acts*, with no screen. The rules moved to `product_roadmap::folders`, and the service and the phone
   both ask them. `device_roadmap` answers all 49 cases of `folders-actions.json` and the two of `roadmaps-actions.json` that
   name a folder. What a deleted roadmap leaves of Coach's conversations is not taken with it yet, alone or with its folder,
   and `cases.rs` leaves that part out by name. `folders-undo.json` is not claimed, since Android shows no Undo (as `undo.json`
   is not), and what it says of a delete whose time has passed is tested between two phones.
2. *The list by folder*, a folder's page, *Find*, a folder made and renamed, and a roadmap made in one. A page or a name
   that is open holds the folder as it was last seen, and the list answers which one that is now: the one of its id, or
   else the elder twin of its name. Once there is none, both close.
3. *Moving* a roadmap, from the list and from its details, and a new folder made around it. Folders of one name are settled
   by the keeper of the list, once the whole list is here: a reading only says that there are twins and never writes. A try
   that fails is not repeated while the app lives, and nobody is told, since the list shows them as one either way.
4. *Deleting* a folder, and its guide. What a person was asked about is what goes: a roadmap that came into the folder since
   then stays, and is in none. A folder that holds neither a roadmap nor a guide goes at once. A folder's guide is joined
   with what another device wrote meanwhile, as a roadmap's own is, and words over the guide of a folder that was deleted
   elsewhere can be copied until the person lets go of them.

Its boards are the iPhone's approved ones of folders (RM-115 on, in `docs/design/android/screens.md`), carried over to
Android's own parts, with pictures before the merge. It lands before the closed test (36): a person's folders would
otherwise be missing on this phone alone.

### Step 35: what our pages should say of a report

The live privacy page says more of Android than a failure report holds. Its sentences change with step 35, and the owner approves
them. By `SentReport` a report holds:

- **no id of the installation.** The page says that Sentry makes one and that a report carries it;
- **no language, no start time and no memory.** The page names all three for Android and iOS together.

**The connection's address.** The page says that an iPhone's report asks Sentry not to take one from the connection.
Android's asks nothing of the kind, and need not by Sentry's documentation (read on 2026-12-30): the address is read off
the connection only where the library is told to send what it knows of the user, and ours is not. The switch *Prevent
Storing of IP Addresses* in Sentry's project makes it certain, and whether it is on is the owner's to look up.

**A reported answer (D-21)** is to be named by the privacy page and by Google Play's form. By `AnswerReport` it holds the
person's question right before the answer, the answer and the words they add; the account's id where they are signed in;
and of a photo only that there was one. It holds no address and no id of the installation.
The accounts service keeps it for 365 days (`RetentionWindows::FEEDBACK_DAYS`), and an account's deletion deletes that
account's reports with it (`FeedbackRepository::forget`). One that was sent signed out names no account and no address, so
nobody's deletion can find it: it goes after the year.

## §13 What can go wrong

1. **The boundary is dearer than it looks on a cheap phone.** Drawing 5,000 steps, or an answer that arrives word by
   word, could spend its time copying values between two languages. *Noticed:* at step 3, before anything stands on it,
   and at step 14 by the Board's budget. *Then:* wider windows, flat arrays for the Graph, and only after them JNI in
   place of JNA, which costs more than a change of `core` (§4) and needs a frozen picture that can be let go at once.
   Moving rules back to Kotlin is not among the answers.
2. **The Rust client comes late, or comes shaped for a browser.** The web is its first host, and a phone's needs (§14)
   can be found out only by a phone's host. *Noticed:* at step 7, which runs the same corpus through SQLite the day
   client 4 lands, long before the client is whole. *Then:* the ground, the Graph's layout, Coach's turn and every
   screen drawn from scenes go on without it, and RC-1 to RC-10 are sent now.
3. **Google's gate.** A new account must be verified; the public version waits for twelve people and fourteen days;
   Google may ask for an organization because of Gym; the sale waits for a choice (D-29); and the rules for new apps
   change each year. These are other people's clocks. *Noticed:* at step 4, which is fourth so that every surprise is
   early, at the health declaration, filed before the closed test, and at each upload to the internal test. *Then:*
   the internal test carries the app to our own phones whatever the public version waits for, and the app can move to
   another account whole.
4. **What happens only in the shipped build on somebody else's phone.** Shrinking removes a class the binding reaches
   by its name; a maker's battery saver kills the process at once; a phone with little memory ends it in the middle;
   Android 17 limits an app's memory [S30]. *Noticed:* by the drive before each upload, on the slow phone; and after
   it by the reason Android gives for each ended process, which the next start reports (D-22).

## §14 What the Rust client's design still lacks for a phone

Requests to `sync-client.md`, each complete in itself; a section named inside one is that document's. This document
assumes them: where one is refused, its own section in brackets at the end changes.

- **RC-1 A host written in Rust.** §3 describes a host on the other side of a language boundary, and §5.1 foresees
  `sync_replica_ffi`. Please make the five calls public over the library's own types, in the shape of
  `Replica::decide(&self, call: &Call, slice: &Slice) -> Decision`, and likewise `prepare`, `read` and `mint`, with
  `door.rs` as the byte form of exactly these and of nothing more. A Rust host then packs no frame, `Lacks` never
  leaves the language, and a product's functions and hooks (§3.6) are functions of the host that read through `read`
  inside the same transaction. C-4 stands: the replica still calls nobody. Please put the crate `sync_replica_sqlite`
  (SQLite, the loop of §3.5, the readers, the change) into §5.1 in the place of `sync_replica_ffi`, allowed to depend
  on `sync_core`, `sync_replica`, `rusqlite` and a source of random bytes, and let `sync_conformance`'s client-step
  runner take a host as a parameter, so the corpus runs through memory and through SQLite alike. *(§3, §5)*
- **RC-2 One encoding of a key to bytes.** §6.1 says that a number orders before a text, a text by its UTF-8 bytes,
  and that a limited range must end at the same record in every host, and leaves the encoding to each host. Please
  define in `sync_core` one encoding of a key's parts to bytes whose bytewise order is that order (a part's kind, then
  a whole number at a fixed width or a text with an escaped end, and a key before every longer key it begins), with
  corpus vectors, and state a range as two such byte strings. SQLite compares a `BLOB` that way. IndexedDB does so for
  a binary key, which may also be the form step 9's store port is looking for. *(§5.1)*
- **RC-3 A panic that unwinds.** §8's row for a trap describes a module that is gone. Please add the row for a host in
  the same process: the library is built and tested under `panic = "unwind"` as well as `"abort"`; the host catches at
  its one entry; the transaction ends with its connection; `Replica`, being immutable, is still good; the host's
  `Instance` is dropped and a new one started by `engineStart`; what is reported is the call's kind and the panic's
  file and line, never its message, since C-8 cannot promise what a standard library's message quotes. *(§5.4)*
- **RC-4 Nobody present.** `presence` knows a tab that is visible, hidden or leaving. A phone also opens a store with
  no person in front of it: a job that sends what is left, a set logged from a notification. Please add that state as
  the host's word at `engineStart` and in `prepare`: in it the replica sends what is ready and takes the answers,
  opens no live connection, pulls nothing the answers do not owe, and arms no timer but the sender's. And please let
  every `next` say when nothing is left to do or to wait for, so that a job ends because the replica said so. *(§5.3)*
- **RC-5 What a store owes, without the writer.** When the app leaves the front the host must know whether to ask the
  system for that job. `due` answers the first hold, the sender's next entry and `pushRetryAt`. Please let it also
  answer the plain question: does anything stand held, ready, or sent without an answer, in the replica that may send
  now? *(§5.3)*
- **RC-6 Timers on a machine that sleeps.** §3.4 compares a wall-clock deadline again when its timer fires. A frozen
  process fires every timer late and several at once. Please say the same of every timer of the closed list, those on
  the monotonic clock included: it may be reported late by any time, and what hears it compares its deadline with
  `moment` again and arms it anew if it has not come; that `mono` on a phone is the clock that counts sleep; that
  `boot` may be any value that changes with each start of the machine, on Android the system's boot count; and that a
  host may report one `awake` in place of every timer that is due. *(§5.3)*
- **RC-7 Leaving, where there is one instance.** §3.7 has `leaving` and §3.4 `LEAVE_DEBOUNCE_MS` for tabs. Please say
  what a phone's *behind* runs, in order (`releaseAll`, the push of what is ready, the live connection's close), that
  `LEAVE_DEBOUNCE_MS` does not apply, and that coming back to the front, engine.md §7.9's re-pull and the live
  connection follow from that one word. *(§5.3)*
- **RC-8 Three stores and one account.** engine.md §7.10 orders one account change over the iPhone's three stores, and
  the web has an order of its own. The replica decides for one store. Please say which part of that order is the
  replica's and which is a host's, and give the host's part as one pure function in Rust: from where each store
  stands, which store takes which request next. With transcripts for a change cut short after each store. Without it
  each phone writes the hardest part of signing in again. *(§5.2, §7.1)*
- **RC-9 Large bodies.** A body can be a photo of several megabytes. Please let a selection carry a bound in bytes
  beside its count, let it ask for keys and lengths without bodies, and say that no decision but the photo's own asks
  for such a body. *(§5.1)*
- **RC-10 Two points where a phone can settle what is open.** *P-1:* please settle it as the leaning has it, the
  store's layout version refuses the older build. Google Play gives a phone no older version than it has, and Android
  does not restore a copy made by a newer version of an app unless the app asks for it [S31], so on Android the case
  is a developer's own. *The fork guard:* its second copy is a file outside the store and cannot commit with it.
  Please state the order, the store's transaction first and the file after it, and that a process killed between the
  two re-identifies once more at its next start and loses nothing. *(§7.2)*

## §15 Rejected shapes

- **X-1 The replica alone in Rust, its frames across the binding, the rules in Kotlin.** §2's A. It is the smallest
  change to `sync-client.md` and the largest amount of code: a fourth copy of every rule, and the busiest boundary of
  the three.
- **X-2 The store in Kotlin, over the system's SQLite or Room.** The loop would leave Rust for each load. The system's
  SQLite is another version on almost every Android [S4], and no test on the Mac would run the store that ships.
- **X-3 The network in Rust.** It would bring a runtime of threads, a second TLS and a second store of certificates,
  to replace what the system does with the phone's battery in mind. It holds no rule of ours (sync-client.md X-1 says
  the same).
- **X-4 Callbacks, or streams that push from Rust.** A second thread of control, with Kotlin run under a Rust frame.
  An answer that says what changed does the same work and can be read in a test.
- **X-5 The screens shared too** (Compose on both phones, or a web view). The iPhone's screens are native and done,
  and on Android the system's own controls are the point (D-15).
- **X-6 Kotlin Multiplatform for the rules.** It shares with the iPhone what Rust shares with the servers as well, and
  the client is Rust already.
- **X-7 A foreground service for a workout, or for Coach's answer.** It would keep a process alive to count seconds a
  notification counts by itself, and to hold a stream that is found again by its id. It costs battery, a right to
  explain and a declaration at Google Play.
- **X-8 The services' folders as a phone's dependency.** §3, D-4.
- **X-9 One database for the three products.** One slow pull of a roadmap would hold a set being logged, and engine.md
  has one registry and one epoch for each product.
- **X-10 Colours taken from the person's wallpaper.** Each room's colour says where one is.

## §16 What nobody knows yet

- The first picture of the gym for somebody signed out, beside three years of workouts: reckoned at 0.3 s from an M-series
  Mac (§12), not yet shown on a phone.
- The library's start and the cost of a call on a phone: step 3's drive, when a phone is on the cable. Its size is known
  so far without a store and without a room: 0.3 MB for the entry, UniFFI and what Rust itself brings; with the probe
  2.4 MB, of which the shared cases' own text is 1 MB. Of the products' rules the library holds only what it calls, so
  what only a server asks weighs nothing on a phone.
- How much of the services' rules serves a phone without change. They were read; no phone's act has been written over
  them: step 10 is the first to know.
- Whether Google asks for an organization's account because of Gym (D-29): the health declaration, in step 35.
- Whether Google asks for proof of the app's name (§10): step 4. And whether the name's registration goes along when
  the app moves: Google's page on moving does not say [S39].
- Whether an account shows its holder's postal address from the day it can sell, or only once an app of its is public.
  The pages say only *if you monetize* [S38]. D-29 is written for the first.
- What exactly Google counts as a sign-in restored, and which apps it excuses. It has promised details [S11]: step 21
  reads them again.
- Whether each browser on our two phones hands the link back as its maker says (§7.1): step 19c.

## Appendix A: What the first step removed, and what only looks like Android's

**Gone, with everything that served it alone.** `apps/android/`, its workflow `android.yml`, its tasks
(`androidgym_tasks/`), its observability document, its twelve engineering notes, `engineering.md` at the root, and
`apps/ios/App/PARITY.md`, which measured the iPhone against it. Its last release is at the tag `android-v0.23.0` and
its last code at the commit `5bc23ef0c`. One tool moved out: `web/scripts/combining_ranges.py` makes the table in
`web/src/platform/domain-kit/collation.js`.

**Where the new app writes its own lines.** What described the first app is out of these, and each waits for the step
that makes a new line true.

- `STRUCTURE.md`: the releases. Step 3 has written the tree, the native rule, the workflow and the map.
- `docs/index.md`, `docs/figma-organization.md` and `docs/design/consistency.md`.
- `packages/api-contract/`: the READMEs that say who reads a file and who claims a vector. Those of `domain-kit/`,
  `gym/domain/` and `sync/` name a runner in each language.
- `tools/coach-e2e/run.py`: the surfaces it can start.
- `services/analytics/ARCHITECTURE.md`: which client sends each counted event.
- `web/public/privacy.html`, `pricing.html` and `support.html`; on Gym's page *Where it runs*, with its
  `gym.landing.runs.paragraph`; and the front page's `shell.brandLanding.runs`. Step 35 writes them.

**Left without a user, and kept until its step.** Each is used in the step named, or goes in it.

- *Step 18.* The live cookie written first in an answer (engine.md §9.1): only the first app read an answer so. The
  accounts service still writes it first (`services/accounts/AUTH.md`).

**Still to go.** Gym's page (`gym.landing.runs.paragraph` and `gym.landing.runs.androidText`) and the front page
(`shell.brandLanding.runs`) speak in eight languages of phone apps in beta, Android's among them. The change that says
the iPhone's app is public rewrites those sentences, and lands on that day.

**Outside the repository**, each done by hand with the owner's word: the files published under `android-v…` releases;
the old app's project in Sentry and its secret in GitHub; its Figma pages, which the designers archive. The old
signing key is **kept** until the name is registered (§10).

**Looks like Android's and stays.**

- `packages/api-contract/gym-ladder.json` and everything in its `gym/`, `domain-kit/`, `agent/turns/`, `sync/corpus/`,
  `sync/reference/`: shared.
- The word `android` as a kind of client: in the registries' `surfaces` and their schema,
  `packages/sync/crates/core/src/declarations/products.rs`, `services/ai`, `packages/api-contract/ai/check.py`,
  `services/accounts` for its passes, the events' door and its Amplitude adapter. The new app is that client.
- The rules engine.md and `mobile/gym_coach.md` give for any client on Android: the fork guard's file outside every
  backup, when a sender may run, one account change over all stores.
- `web/src/shell/settings/format.js`, which names a browser on Android in the list of sessions.

## Appendix B: Sources

Read on 2026-12-24, S41 to S47 on 2026-12-26, S49 and S50 on 2026-12-31. A date in brackets is the page's own or its release's.

| | What it says | Where |
|---|---|---|
| S1 | Apps built for Android 16 draw to the edges, get Back's preview by default, and cannot fix orientation or size on screens of 600 dp or more; Android 17 takes the way out of the last away | developer.android.com/about/versions/16/behavior-changes-16, …/17/behavior-changes-17 |
| S2 | Kotlin bindings over JNA; `uniffi-bindgen-kotlin-jni`, "experimental … use at your own risk"; 0.33.0 [2026-11-20] | github.com/mozilla/uniffi-rs, CHANGELOG |
| S3 | JNA 0.7 to 1.3 µs for a call on a desktop JVM; not UniFFI's own figures, and not a phone's | github.com/zakgof/java-native-benchmark; mail.openjdk.org, panama-dev [2023] |
| S4 | The system's SQLite: 3.28 on API 30 to 3.50 on API 37 | developer.android.com/reference/android/database/sqlite/package-summary |
| S5 | A cached process is frozen after 10 seconds on Android 14 and later; its TCP connections are ended; a job, an intent or its return thaws it | source.android.com/docs/core/perf/cached-apps-freezer |
| S6 | Doze: no network, no jobs, no ordinary alarms until a window | developer.android.com/training/monitoring-device-state/doze-standby |
| S7 | How long jobs may run for each standby bucket, and Android 16's changes to it | developer.android.com/topic/performance/power/power-details |
| S8 | Calls are wrapped in `catch_unwind`; not possible where a panic aborts | mozilla.github.io/uniffi-rs, internals, rust_calls |
| S9 | Navigation 3 1.2.2 stable; Material 3 1.5.0 stable; Compose 1.13.1 stable [2026-12-16] | developer.android.com/jetpack/androidx/releases/navigation3, …/compose-material3, …/compose |
| S10 | Sign in with Google through Credential Manager, the nonce, the check on the server; `androidx.credentials` 1.6.0 stable [2026-04-08] | developer.android.com/identity/sign-in/credential-manager-siwg-implementation; …/releases/credentials |
| S11 | Google Play's technical requirements: restoring a sign-in without a tap from April 2027, for every app where people can sign in; what an app that fails it loses [2026-08-26]; thresholds for crashes and freezes, 64-bit, 16 KB | support.google.com/googleplay/android-developer/answer/17492799; android-developers.googleblog.com/2026/08/app-quality-memory-optimization-secure-onboarding.html; developer.android.com/identity/sign-in/restore-credentials |
| S12 | Auto Backup: 25 MB in the cloud, the rules for cloud and direct transfer, a cloud copy only where it is encrypted, `noBackupFilesDir` | developer.android.com/identity/data/autobackup |
| S13 | An account made in an app can be deleted in it and on the web | support.google.com/googleplay/android-developer/answer/13327111 |
| S14 | Live Updates: which notifications qualify, starting a workout among the examples, the status chip | developer.android.com/develop/ui/views/notifications/live-update |
| S15 | Finer link rules on Android 15 and later; they cannot widen the manifest | developer.android.com/training/app-links/configure-assetlinks |
| S16 | Digital subscriptions through Google Play's billing; no leading elsewhere outside its programmes | support.google.com/googleplay/android-developer/answer/9858738 |
| S17 | A new subscription not acknowledged in three days is refunded; grace, hold, pause; purchases asked for on open; Billing Library 9.2.1 [2026-12-08] | developer.android.com/google/play/billing/lifecycle/subscriptions, …/integrate, …/release-notes |
| S18 | Play Integrity: 10,000 requests a day by default; device recall is a beta with conditions | developer.android.com/google/play/integrity/overview, …/device-recall |
| S19 | AI-generated content: every app that makes it has a way to report an answer without leaving the app, and uses the reports | support.google.com/googleplay/android-developer/answer/13985936, …/14094294 |
| S20 | A language for each app in the system's settings from Android 13 | developer.android.com/guide/topics/resources/app-languages |
| S21 | Shares of Android versions on 1 October 2026, Google's figures as heise.de reports them; the sums are ours | heise.de [2026] |
| S22 | New apps target API 36 from 31 August 2026 | developer.android.com/google/play/requirements/target-sdk |
| S23 | 16 KB pages for every app with native code; updates without it are refused from 1 February 2027 | developer.android.com/guide/practices/page-sizes |
| S24 | Every app is registered to a verified developer; how a name already given out is proven | support.google.com/android-developer-console/answer/16640821; android-developers.googleblog.com [2026-06] |
| S25 | The publishing interface changes an app that exists; the first upload is by hand | developers.google.com/android-publisher/edits |
| S26 | Which apps need an organization's account; the health declaration for every app, and its list of features | support.google.com/googleplay/android-developer/answer/13634885, …/10788890, …/14738291 |
| S27 | The stand-alone plugin for picture tests is no longer kept up; test suites of the build plugin take its place | developer.android.com/studio/preview/compose-screenshot-testing |
| S28 | Hardware acceleration for Android emulators on GitHub's Linux machines [2024-04-02] | github.blog/changelog |
| S29 | Firebase Test Lab is deprecated and ends on 30 September 2027 | firebase.google.com/support/releases [2026-09-30] |
| S30 | Limits on an app's memory in Android 17, and how an ended process names its reason | developer.android.com/about/versions/17/behavior-changes-all |
| S31 | `restoreAnyVersion` is what lets an app take a copy a newer version made | developer.android.com/guide/topics/manifest/application-element |
| S32 | Personal accounts made after 13 November 2023: twelve testers, fourteen days in a row, before a public version; the internal test is open before that | support.google.com/googleplay/android-developer/answer/14151465 |
| S33 | `jiff` reads Android's own zone tables | docs.rs/jiff |
| S34 | Sign in with Apple outside Apple's systems: a Services ID beside an app in the App Store, the answer posted to a registered address, control given back by our server; one identifier of a person for all apps of a team; a token revoked under the identifier it was asked for | developer.apple.com/documentation/signinwithapple: incorporating-sign-in-with-apple-into-other-platforms, configuring-your-environment-for-sign-in-with-apple, transferring-your-apps-and-users-to-another-team; …/signinwithapplerestapi/revoke-tokens |
| S35 | Auth Tab, from Chrome 137: an `https` address checked by the site's file and handed back to the app that opened it; a Custom Tab elsewhere; `androidx.browser` 1.10.0 stable [2026-03-25] | developer.chrome.com/docs/android/custom-tabs/guide-auth-tab; developer.android.com/jetpack/androidx/releases/browser |
| S36 | A result may come back to a process and an activity made anew | developer.android.com/training/basics/intents/result |
| S37 | What counts as a health and fitness app; the microphone and the camera among the permissions such an app must explain | support.google.com/googleplay/android-developer/answer/13996367 |
| S38 | What a personal and an organization's account must give and what each shows in public; the check with a real phone | support.google.com/googleplay/android-developer/answer/13628312, …/13634081, …/10841920, …/14316361 |
| S39 | Moving an app to another account: what goes along and what does not | support.google.com/googleplay/android-developer/answer/6230247 |
| S40 | Play App Signing: the keys Google signs with, and where their certificates must be named | support.google.com/googleplay/android-developer/answer/9842756 |
| S41 | The intent that started an activity is still there, with its data, each time the activity is made anew | google-developer-training.github.io, Android Developer Fundamentals, practical 2.2; developer.android.com/reference/android/app/Activity, `getIntent` |
| S42 | `ModalBottomSheet` runs Back's preview by itself | developer.android.com/develop/ui/compose/system/predictive-back-setup |
| S43 | A row's own actions, headings and live regions; a target of at least 48 dp | developer.android.com/develop/ui/compose/accessibility/semantics, …/api-defaults |
| S44 | An app cannot change how a channel behaves once it exists, its importance among it; the person can | developer.android.com/develop/ui/views/notifications/channels |
| S45 | `EXTRA_PREFER_SMALL_ICON`, from API 37: the card shows the small icon instead of the app's own | developer.android.com/reference/android/app/Notification |
| S46 | A time is formatted by the language and by the person's own 12- or 24-hour choice | developer.android.com/reference/android/text/format/DateFormat |
| S47 | A keyboard for decimals has a point or a comma by the language, and no keyboard is bound to honour the kind asked for | developer.android.com/reference/kotlin/androidx/compose/ui/text/input/KeyboardType |
| S48 | How Credential Manager ends Google's sheet: a cancellation that may be a wrong configuration; *[16] Account reauth failed* where the console knows another certificate | developer.android.com/identity/sign-in/credential-manager-troubleshooting-guide; github.com/android/identity-samples/issues/90 |
| S49 | At an update Android ends the app's activities with whatever state they had kept, and takes down its notifications; a job that waits stays | github.com/aosp-mirror/platform_frameworks_base: PackageFreezer, ActivityManagerService, RootWindowContainer, NotificationManagerService, JobSchedulerService |
| S50 | A restore key: one for an app on a phone; in the cloud only with a backup and a lock, else from phone to phone alone; how it is let go of, and what stays for 57 days | developer.android.com/identity/sign-in/restore-credentials-implementation; …/reference/androidx/credentials/CreateRestoreCredentialRequest |
