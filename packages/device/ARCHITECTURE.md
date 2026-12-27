# Device — architecture

A phone's app below its screens, in Rust: what a person does is decided and kept here, and a screen draws what a call
answers. Specified in [android.md](../../docs/foundation/android.md) §2 to §5. The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md).

No crate here names a screen, and none but the binding names a phone (D-5). Each is named `device_` and its folder.

| Crate | What it is |
|---|---|
| `device_app` | the composition root: the one `Device`, what a call answers, and the one entry every call passes |
| `device_kit` | what every product stands on: its store on this phone, and a person's local days, by the phone's own zone tables |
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
- **Turn** (`turn.rs`): what came of a call. It holds the reports of what failed; what changed, the orders and the lanes
  with more to do join it with the steps that make them.
- **Device** (`device.rs`): the stores, so far the journal's, opened as it is made. One that does not open is left as it
  is, and the making answers the `Report` of it. No step of a store is built yet, so `step` finds nothing to do: that is
  the call whose cost is measured.
- **A panic inside a store's turn** passes two crates and neither knows the other. The store's own lane
  (`sync_replica_sqlite`) rolls the turn back, opens the file again for the next one and stops at a second panic in a
  row; the entry above it answers the report. A test holds the two together.

## `device_kit`

A `ProductStore` (`store.rs`) is one product's store on this phone: its engine, started, by the registry's own text. A
`DataPlace` is the two folders the phone gives: the one its backup may copy, where the store lies, and the one no backup
holds, where the copy of the store's guard lies. So a restored store finds no copy, or another's, and takes a new name to
the server. A guard's copy that cannot be read is a failure and not a missing one, and one that is no text is another's. `StoreError::told` gives each failure
the word a report names it by.

A `Draft` (`draft.rs`) is what one act writes, all of it or nothing: the `RecordWrite`s it makes and the gestures of
earlier acts it takes the place of. It becomes the replica's gesture by the registry, so a field no registry declares
fails the turn.

A `LocalDay` is a day of the calendar that every client keeps, years 1 to 9999, held to the kit's shared cases. A `Zone`
says which one an instant falls on. **The host names the zone and the place of the zone tables; nothing is looked for.**
`jiff`, which reads them, would by itself open the copy in Android's system folder and not the part that is updated on its
own, `/apex/com.android.tzdata/etc/tz/tzdata`, and the two can differ: they do on the emulator of Android 11. So the
binding names the file, and a Mac's folder of zones serves the tests.

## `device_journal`

What a page is and what it may hold are `product_journal`'s; here is where a phone keeps its pages and what the room shows
of those it is given. No screen reads them yet.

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
  phone: until it is, nothing is said of a first time.
- **EarlierPages** (`earlier.rs`): the written pages before that day, oldest first, frozen and read in windows (D-8).

## `device_roadmap`

What a roadmap is, what stands, what a step follows and what is owed are `product_roadmap`'s; here is where a phone keeps
its roadmaps and what the Board shows of one. No screen reads it yet, and nothing is written yet.

- **Roadmaps** (`roadmaps.rs`): roadmap's store, by the registry the contract keeps. It answers the list and one roadmap.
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

The rule binds from step 7 of android.md §12 on, whose calls are the first to hold a person's words. `Device::new` throws
`FailedCall`, with the same `Report` a turn holds. The probe's calls that only hand values over still go round the entry.

| Feature | What it adds | Who turns it on |
|---|---|---|
| `bindgen` | the program `uniffi-bindgen`, which writes the Kotlin of a built library | the build of the app's `core` |
| `probe` | `Probe` (`probe.rs`): the shared cases of `product_vectors`, a frozen list read in windows, bytes there and back, a call that panics and one that aborts; `ProbeJournal` (`probe_journal.rs`): a journal held in memory, for the page to be tried on before there is a store | the app's `probe` build; never a debug or a release |

**The probe goes when both phones have run it** (android.md §12, step 6), and `probe_journal.rs` once the page writes
through the store: the feature, `probe.rs`, the app's `probe`
build and its page, `drive/probe.mjs`, and the lines of the checks that name it.
`packages/products/crates/vectors` stays, for its own tests are the products' proof.

## Dependency rule

| Crate | May depend on |
|---|---|
| `device_app` | `device_journal`, `device_kit`, `sync_replica` |
| `device_graph` | nothing |
| `device_kit` | `sync_replica_sqlite`, `sync_replica`, `sync_core`; `jiff`, without the zones it can bundle |
| `device_journal` | `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_journal` |
| `device_roadmap` | `device_kit`, `sync_core`, `sync_replica`, `sync_replica_sqlite`, `product_roadmap`; its tests, `product_vectors` |
| `device_android` | `device_app`, `device_kit`, `sync_replica`; `uniffi`, pinned to one version; and by the feature `probe` alone `product_vectors`, `device_journal`, `product_journal` and `sync_core` |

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
