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
| `device_graph` | the Graph's geometry: where every step sits, the framing and the captions, bit for bit the web's |
| `device_journal` | the journal's room as a phone draws it: tonight's page, the earlier ones, the first open |
| `device_roadmap` | the roadmaps as a phone draws them: the person's list, and one roadmap's Board |
| `device_android` | the binding: typed values and calls that only delegate, out of which UniFFI makes the Kotlin |

## `device_app`

- **Entry** (`entry.rs`): `Entry::run` is the one way into the library. A panic inside it unwinds, and the call answers
  the `Report` of it (D-13). The panic hook keeps the file and the line and says no word, since a panic's words may
  quote a person's and Rust's own hook writes them to stderr, which a host may put into its log. Outside a call a
  phone's build is as silent; a debug build hands such a panic to the hook that stood before, so a failed test says why.
- **Report** (`report.rs`): the call's name and its `Cause`, and nothing else: a panic's place, or a failure's word, which
  we wrote, with SQLite's own code where it gave one.
- **Turn** (`turn.rs`): what came of a call. It holds what changed, for whoever shows it to read it again, and the reports
  of what failed; the orders and the lanes with more to do join it with the steps that make them.
- **Device** (`device.rs`): the stores, so far the journal's, opened as it is made, with the phone's clocks and its zone
  tables. A store that does not open is left as it is, and the making answers the `Report` of it. Zone tables that do not
  open keep nobody from their stores: `today` then answers none, and the report. No step of a store is built yet, so
  `step` finds nothing to do: that is the call whose cost is measured.
- **The journal's calls** (`journal.rs`): the room, a page saved, a page deleted. An act is done on the `HeldRoom` it was
  asked from, and a store that has gone to another person since does not take it. Its `JournalEnd` is what a person is
  told, and what we are told is in the turn.
- **A panic inside a store's turn** passes two crates and neither knows the other. The store's own lane
  (`sync_replica_sqlite`) rolls the turn back, opens the file again for the next one and stops at a second panic in a
  row; the entry above it answers the report. A test holds the two together.

## `device_kit`

A `ProductStore` (`store.rs`) is one product's store on this phone: its engine, started, by the registry's own text. A
`DataPlace` is the two folders the phone gives: the one its backup may copy, where the store lies, and the one no backup
holds, where the copy of the store's guard lies. So a restored store finds no copy, or another's, and takes a new name to
the server. A guard's copy that cannot be read is a failure and not a missing one, and one that is no text is another's.

A commit that fails may leave its write in the file, and then its engine takes no more calls. The call answers that this is
not known, and **the first call after it opens the file again and shows what stands**. No call is made twice: one that finds
its engine stopped was never begun. An opening that fails leaves the next call to try again. A second panic in a row and a
file that is damaged stay stopped until the process ends.

Each engine counts its turns from none, so a `Watch` (`watch.rs`) names the engine its count is of, and a write by another
outdates it whatever the counts say. No turn tells of a write whose end is not known: after one, everything shown is asked
again.

Of a `StoreError`, `told` is the word a report names it by, `write_end` is whether the write is not there or not known, and
`is_reported` is whether we hear of it: not of a full disk, nor of a call that a stopped store refused.

A `Draft` (`draft.rs`) is what one act writes, all of it or nothing: the `RecordWrite`s it makes and the gestures of
earlier acts it takes the place of, with the fields it is guarded by, what it ends of the queue, its rows on the phone
and whether it is held. It becomes the replica's gesture by the registry, so a field no registry declares
fails the turn.

A `LocalDay` is a day of the calendar that every client keeps, years 1 to 9999, held to the kit's shared cases. A `Zone`
says which one an instant falls on. **The host names the zone and the place of the zone tables; nothing is looked for.**
`jiff`, which reads them, would by itself open the copy in Android's system folder and not the part that is updated on its
own, `/apex/com.android.tzdata/etc/tz/tzdata`, and the two can differ: they do on the emulator of Android 11. So the
app names the file, and a Mac's folder of zones serves the tests.

`PhoneClock` (`clock.rs`) reads the two clocks that a write is stamped by: the one a person may set, and the one that goes
on while the phone sleeps, beside the phone's count of its own starts, which it begins anew with.

## `device_account`

- **PhoneFile** (`phone_file.rs`): `phone.db`, over the plain keyed table of `sync_replica_sqlite` (D-10). It lies beside
  the stores, in the folder the phone's backup may copy (D-17), and holds no secret. A caller meets typed values and
  never a key or bytes. A value this build does not know, as after a step back from a newer one, is read as if nothing
  had been chosen and stays in the file until a person chooses again. No call reaches it yet.
- **Shell** (`shell.rs`): whether the introduction was seen, the appearance and the last room, read in one reading, and
  out of them where the app opens. The rest of what D-10 puts here joins with the steps that write it.

## `device_journal`

What a page is and what it may hold are `product_journal`'s; here is where a phone keeps its pages and what the room shows
of those it is given.

- **Journal** (`journal.rs`): the journal's store, by the registry the contract keeps, which is built into the library. It
  answers the room and takes the acts.
- **PageEdit** (`edit.rs`): a page beside the one it was typed over: what a save writes, and what it retires of the first
  run. **HeldDay** (`held.rs`): the day as the store holds it in the write's own turn, which makes the draft. Signed out
  there is no server to join two edits, so the phone joins them and writes the day whole in the place of its earlier
  saves. Both answer the contract's `page-actions.json`.
- **PageAct** (`acts.rs`): a page saved or deleted, and its `JournalOutcome`.
- **DrawnRecord** (`drawn.rs`): a stored record read into the journal's values.
- **Room** (`room.rs`): `tonight` is the page of the day it is asked for, an empty one where there is none, and whether
  the placeholder and the first open's note belong beside it. `Reach` says whether all that the account has is on this
  phone: until it is, nothing is said of a first time. `HeldRoom` is a room with whose it is.
- **EarlierPages** (`earlier.rs`): the written pages before that day, oldest first, frozen and read in windows (D-8).

## `device_roadmap`

What a roadmap is, what stands, what a step follows and what is owed are `product_roadmap`'s; here is where a phone keeps
its roadmaps, what the Board shows of one, and what a person does to its steps. No screen reads it yet.

- **Roadmaps** (`roadmaps.rs`): roadmap's store, by the registry the contract keeps. It answers the list and one roadmap,
  and runs an act.
- **RoadmapReading** (`reading.rs`): the questions of one turn. One roadmap is read with those its steps open and those it
  stands under, by the server's own `Neighbourhood`. Signed in, a second question asks what the server received of each
  record, since a view keeps no receipt.
- **DrawnRecord** (`drawn.rs`): a stored record read into the product's values. **HeldRecords** (`held.rs`): the records
  of one roadmap, whether they are all of it, and its dates. Both answer the `roadmap` cases of `replica.json`.
- **RoadmapList** (`list.rs`): the person's own top-level roadmaps, the last changed first, by the `list` and `listing`
  cases.
- **OpenRoadmap** (`open.rs`): one roadmap at one moment, with a `BoardRow` for each step. **Board** (`board.rs`): what a
  `BoardQuery` keeps of it, in three columns that are frozen and read in windows (D-8), by `board.json`. A query asks
  nothing of the store, so the words being typed cost a fraction of a millisecond.
- **RoadmapAct** (`acts/act.rs`): what a person does, one file for each: `MarkStep`, `CreateStep`, `ChangeStep`, `MoveStep`
  and `DeleteStep`, by `progress-actions.json` and `steps-actions.json`. An act reads what it needs and decides in one
  turn; its `decision` is of values alone, which is what the cases ask. Only making a step reads the whole roadmap.
- **HeldStep** (`held_step.rs`): a step as an act finds it, drawn, deleted elsewhere or never known. **StepWords**
  (`words.rs`): what is said of a step, held to its bounds before the store is asked. **LandingNote** (`landing.rs`): the
  phone's own row of what it made and brought back in a roadmap. It lets go of nothing until something pulls.

**The Board of 5,000 steps** takes some 190 ms to read on an M-series Mac, in a release build, and nine tenths of it is
the library's view of the roadmap's 10,000 records. A mark reads them all again. Android.md §11.5 asks 300 ms and 50 ms
of a slow phone, so the view has to be made faster, or left standing while only marks change, before the Board's screen.

## `device_graph`

No call reaches it yet: it joins the app with the Graph's screen. A roadmap goes in and its seats come out, and with an
extent, a framing and the captions of it. The web's picture is the rule, so its files are the proof
([its README](../api-contract/roadmap/layout/README.md)), and a number that differs from one of them in the last bit is
at fault here.

Every caption is drawn in one text style, so `CaptionTexts` belongs to one: another font or size starts from an empty
value. A `Place` is only ever handed out, never taken, so none is read against another roadmap.

## `device_android`

It holds no decision: each call here is one call of `device_app`, and each value has a `From`. A type whose Rust name
ends in `Out` goes to Kotlin without it. `uniffi.toml` names the Kotlin package, `works.windmill.core`.

**Every exported function runs in the entry**, one that makes an object and one that only hands bytes over included.
UniFFI catches a panic too, but hands its words to Kotlin as an exception's text, and nothing after that can promise
where they end. What cannot answer a `Turn` answers a failure that holds the call's name and the place, and no word.
The texts of UniFFI's own exceptions are then about the wire, and quote nobody. Two things run outside a call's body, so
neither may hold anything that can fail: a conversion of ours for an argument, and what an object does as it is let go.

`FailedCall` is that failure, with the same `Report` a turn holds: `NotOpened` from `Device::new`, and `NotRead` from a
picture's parts, which `FailureOut::or_read` hands over. Two kinds of call go round the entry: `max_page_bytes`, which is a
constant, and the probe's that only hand values over.

A picture is an object that never changes: `HeldJournal` is the journal as it stood at one moment, and `HeldPages` its
earlier pages, read in windows. After a change another one is asked for.

| Feature | What it adds | Who turns it on |
|---|---|---|
| `bindgen` | the program `uniffi-bindgen`, which writes the Kotlin of a built library | the build of the app's `core` |
| `probe` | `Probe` (`probe.rs`): the shared cases of `product_vectors`, a frozen list read in windows, bytes there and back, a call that panics and one that aborts | the app's `probe` build; never a debug or a release |

**The probe goes when both phones have run it** (android.md §12, step 6): the feature, `probe.rs`, the app's `probe` build and its pages, `drive/probe.mjs`, and the lines of the checks that name it.
`packages/products/crates/vectors` stays, for its own tests are the products' proof.

## Dependency rule

| Crate | May depend on |
|---|---|
| `device_app` | `device_journal`, `device_kit`, `sync_replica`, `sync_replica_sqlite`, `product_journal` |
| `device_account` | `sync_replica_sqlite` |
| `device_graph` | nothing |
| `device_kit` | `sync_replica_sqlite`, `sync_replica`, `sync_core`; `jiff`, without the zones it can bundle; `rustix`, for the clock that counts sleep |
| `device_journal` | `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_journal` |
| `device_roadmap` | `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_roadmap`; its tests, `product_vectors` |
| `device_android` | `device_app`, `device_journal`, `device_kit`, `product_journal`, `sync_replica`; `uniffi`, pinned to one version; and by the feature `probe` alone `product_vectors` and `sync_core` |

`check-dependencies.sh` enforces the table over every feature, and that no other feature turns the probe on. It also
refuses a crate not named `device_` and a comment that breaks the library's one-line rule.

The lints are those of the other workspaces, and `panic!` and unchecked indexing are refused as well (D-13): the one
`panic!` is the probe's, which says so where it stands.

## Checks

Cargo runs inside this folder: its configuration takes SQLite's flags from `sync_replica_sqlite`, and a build without
them stops.

`cargo fmt --check`, `cargo clippy --all-targets --all-features --locked -- -D warnings`, `./check-dependencies.sh` and
`cargo test --all-features --locked`. What the Kotlin side proves of the binding is in
[apps/android](../../apps/android/README.md).
