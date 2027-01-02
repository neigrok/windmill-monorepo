# Sync server library — architecture

The server half of the sync engine as a Rust library. Its design is
[sync-server.md](../../docs/foundation/sync-server.md), its behaviour is
[engine.md](../../docs/foundation/engine.md), and the golden corpus
([`packages/api-contract/sync/corpus`](../api-contract/sync/corpus/README.md)) is its proof. Each product's
service links it (`services/roadmap`, `services/gym`). The client half grows beside it in `sync_replica`, and
`sync_replica_sqlite` hosts it over one SQLite file, as a phone does. Their design is
[sync-client.md](../../docs/foundation/sync-client.md), and no service links either.

## What exists

- **`sync_core`** holds the library's JSON and its constants:
  - `json`: the `Json` value and its strict parser. It refuses what engine.md §9.1 makes malformed: a
    number literal that is not a finite double, a nonzero literal that rounds to zero, a key repeated
    in one object, and nesting deeper than `JSON_MAX_DEPTH`. It also refuses a lone surrogate. The
    parser is iterative, with an explicit stack of at most `JSON_MAX_DEPTH` open containers, so depth
    is policy and stack use is constant. An object keeps its keys sorted by UTF-16 code units
    (`Object::compare_keys`), so encoding never sorts.
  - `number`: a finite `Number` that is never negative zero, its ECMAScript text through `ryu-js`, and
    the safe-integer check. A literal's errors (`LiteralError`) and a value's (`NumberError`) are
    apart. `Number::count` and `Number::integer` hold a whole number that needs no check.
  - `order_key`: `OrderKey`, a list's base-62 key (D-25), and the keys a list makes: `OrderKey::after`, the one that
    follows the last, which a product calls to put a new record last; `OrderKey::before`, the one that precedes the first;
    `OrderKey::between`, with either end open; and `OrderKey::dropped`, D-25's drop position over a list's members as
    `stored` and as `drawn` hold them, each its own type (`StoredList`, `DrawnList`, of `ListMember`s) so that no
    caller hands one for the other. The server never inserts between two; the last three are a client's, held here
    because the key is. The corpus files are a client's too, and the ledger claims both whole (`fracindex`). Below the
    smallest integer, which is no key, `before` answers a fraction of it. `OrderKey::placed` is the place a value of
    an order field takes, which a record's lattices and a client's queued delta both ask.
  - `codes`: engine.md §9.6's closed lists. `ErrorCode` with the `HttpStatus` it is answered with and the wait it names,
    and `RefusalCode` with a `ProductCode`, checked against the registry's product codes (`ProductCodeError`). The server
    writes them and a client matches on them, so a new code breaks both builds.
  - `jcs`: `Canonical`, the RFC 8785 text of a value, written into one caller-owned `String`. Only
    `Canonical::new`, `Canonical::parse`, `Canonical::proven`, which takes a stored text with the
    `RowHash` kept for it, and a top-level `ObjectWriter`'s `finish` make one. The writer
    takes typed values only (`json`, `canonical`, `count`, `str`, `bool`, `stamp`, and nested `object`
    and `array` writers, `members` of another object's text), and a nested container closes when its
    opener writes again or finishes. `Canonical::shrunk` gives back the writer's spare room, for a text
    that is held.
    `Canonical::compare_record_ids` is the bytewise order records take by their ids.
  - `limits`: every constant `constants.json` holds, with durations as `std::time::Duration`, sizes as
    `ByteCount` and counts as `usize`, and the library's own bounds. A duration drops the corpus
    name's `_MS` or `_DAYS`, since its type carries the unit. A bound of one rule lives on the type
    that keeps it instead, as an associated const (`Actor::MAX_BYTES`, `Pattern::MAX_STEPS`,
    `DeriveRule::BASE_MAX_CHARS`, `TypeId::MAX_COUNT`, `ReplicaId::LENGTH`). 2^53 - 1 is
    `Number::MAX_SAFE_INTEGER`, and as an unsigned count `Number::MAX_SAFE_COUNT`.
  - `stamp` and `clock`: a `Stamp` parses once from its wire text (D-1) and orders by ms, counter and
    the actor's bytes; its `Actor` is inline, 1 to 64 printable ASCII bytes. `Stamp::new` holds the
    one 2^53 rule. `Hlc` is a pure value holding the last stamp it issued or observed; `tick` takes the
    physical time as its argument (§10.3), builds the next stamp through `Stamp::new`, and on a refusal
    names the physical time or the clock that would pass 2^53 ms.
  - `id`: `RecordId`, a string or tuple id held as its JCS and ordered by those bytes; `RecordKey`,
    ordered by type and then id, which is a scope's row order; the principals and request ids of §9.1
    (`AccountId`, `ReplicaId`, `RequestId`) and the `GestureId` one gesture's intents share; `ScopeRef`
    and the `ScopeKey` it resolves to for the served account. A `ScopeKey` holds its text and the `ScopePlace` it names, orders by the text's
    bytes, and `ScopeKey::parse` reads a stored key back; `ScopeKey::access_scope` is the scope whose head
    says who reads it, an overlay's tree or the scope itself; D-26's `DeriveRule`, D-8's `SeededId` and
    `MintRecipe`; and the `TypeId`, `FieldId`, `CommandId` and `ProductId` a registry interns, each
    bounded by its `MAX_COUNT`.
  - `declarations`: the registry of §2.4. `Registry::load` reads a registry document strictly: an
    undeclared member, a name declared twice and every rule of the reference's `registry.js` and
    `references.js` refuse it with a `RegistryError` naming the declaration and the rule. Every object
    of declarations is read as a map in the bytewise order of its names, and products, types, fields
    and commands are interned by their rank in those maps, so an id's order is its name's; each
    declaration carries the id it got, and past an id's `MAX_COUNT` there are no names to load. A type
    holds its own fields, which take consecutive field ids, and its identity holds the ids it accepts.
    A registry is what the engine reads of its document, whichever load holds it: `RegistryFingerprint`
    is the first 128 bits of the SHA-256 of the canonical text of that reading, which leaves `$schema` out
    and keys products, types and commands by name, as ids are given; the registry, each `TypeDecl` and
    each `FieldDecl` carry the one their load computed. Every check of whether a declaration is a
    registry's own compares fingerprints and ids, so two loads of one document, or of one reordering its
    types or commands, are one registry, and two documents the engine reads apart never alias; any other
    array is fingerprinted in its order.
    The refusals are the reference's and the schema's, never more: every member is read for its shape,
    and one another identity or kind uses is otherwise ignored, as the reference ignores it. The
    commands each kind of scope runs before a pull are found once, at load.
    Its files: `reader` (the strict member reader), `names` (the name grammars and the interning of
    names to ids), `pattern` (§2.4's portable patterns, compiled once to a bounded Pike machine whose
    matcher steps in buffers it owns), `domain` (domains, bounds and quanta), `types` (types, their
    scopes, origins and dead rows), `identity` (D-8's identities, id rules and id spaces), `fields`
    (fields, their kinds and writers), `commands`, `products` (products, codes, devices and surfaces),
    `leaves` (E-8's typed references, compiled once: for a type its record's own id, what its key names, each
    `ref` field and each `refPaths` leaf; for a command each `ref<t>` argument and each `refPaths` leaf.
    Admission reads only the annotated ones, and a client's one traversal all of them. A leaf is made with its
    scope, and one that names its record by origin from a product's holder to a tree's or an overlay's type is
    refused at loading, a key part, a `ref` field and a `ref<t>` argument as a `refPaths` leaf: such a reference
    would name no scope) and `values` (ids, field
    values and arguments against the declarations; and the product of a scope, two ways: `scope_product`, of a
    scope the registry holds, which a gesture writes in, and `owning_product`, of a scope by its name alone,
    which reads what outlives its scope, a stored notice).
  - `seq`: `Seq`, a scope's sequence number, a row's seq and a text's rev, a safe integer from 0,
    `Serial`, a serial field's value, a safe integer from 1, and `IntentNumber`, a replica's `n`.
    `clock` holds `EpochMs`, a row's `rc` and `ru`.
  - `record`: engine.md §3's `Record` of one declaration: what joins (`Lattices`, built for one
    `Arc<TypeDecl>`: its life, its `Born` and its registers), its texts and its serial values, each in
    a sorted vector (`Fields`) keyed by the declaration's own fields. A record carries its declaration,
    so nothing pairs a record with a registry again: `Lattices::put_register` refuses a field of
    another type or of another registry, naming both fingerprints. A lookup reads a field of the record's
    type through any load of its registry, and finds nothing for another type's field, which the record
    lacks. A lookup by another registry's field is never answered: it stops at a `panic!`, worded from
    the type, the field and both fingerprints. Every meeting of two registries the engine sees is refused
    first: `Binding::new` a part (`ForeignPart`), `Engine::new` and `EngineActions::new` a store
    (`ForeignRegistry`), the read ports a declaration (`ForeignRead`), `EffectShape` an effect
    (`ForeignEffect`), and the stores and `MemoryStore::new` a row (`ForeignRow`). So the stop is a
    precondition: a part answering one registry and reading by another's field reaches it, as does a
    caller holding two registries, and admission catches it as a counted `Panicked` fault.
    `Record::opens(registry)` checks the registry's opener field the same way before it compares ids.
    `Record::decode` reads a row's JSON against its declaration through `ObjectMembers`, which refuses
    any member the shape does not name, and refuses what the field's kind refuses (a register that is
    not `[value, stamp]`, a ranked value without a rank, a field in the wrong part, a life on a
    lifeless type, a born on an unborn one, an empty part); the domain is admission's. Fields the type
    does not declare are kept as received. `Record::encode()` writes the record's parts, each a sorted
    list of `PartMember`s, straight into one `String`, so a record re-encodes to the bytes it was read
    from. `Record::holds_fields` says whether a dead record still keeps any value, and
    `Record::opens` whether it opens its tree through the registry's opener. `Record::peer_serials`
    is the one rule of a serial peer: an alive record's set serials, each a `PeerSerial` with its
    group's `serial_next`; `TypeDecl::serial_fields` names the fields step 11 numbers. `Record::refs` is the
    one rule of a read by ref: the id each findable ref (`FieldDecl::is_findable`: a declared ref on an lww,
    fww or const field, the kinds `FieldKind::holds_ids` names, but a parent) of an alive record names, by field;
    null names nothing, and a dead record names none.
    `LifeState::new` is the one alive rule: a record without a life is alive. `Record::is_visible` follows its
    type's `Visibility` (`TypeDecl::visibility`: always, while alive, while one of some fields is set, while it
    holds any register or text, declared or not), and `Record::undeclared_fields` names what it keeps of fields
    the type does not declare.
  - `versions`: E-7's versions of a record, one concept for a receipt, a restore and an inverse's
    evidence (engine.md §6.4). `Slot` is born, life, a field or a text by name, and its order is the one
    a row's slots are listed in; `SlotVersion` is a slot with the stamp or the text revision it holds,
    parsed with its slot so a revision never names a register; `Version` is that stamp or revision by
    itself, as a client's reference to an accepted version holds it (engine.md §2.5's
    `VersionReference`); `Footprint` is a row sequence with every version the row held then. `SlotVersion::held` lists a record's versions, the fields its
    declaration no longer names included, and `changed` is what one write moved.
  - `receipt`: engine.md §6.4's scoped effect receipt, one type for the server that writes it and a client
    that keeps it. `EffectReceipt` is one scope's seq before and after, none while no scope stood, with a
    `RowReceipt` for each row the admission changed: the row's seqs, and the `SlotVersion` of every slot it
    moved, read against the row as it was locked. `parse` reads the type strictly, beside `to_json`, which writes
    it: a member the law does not name makes it no receipt.
  - `delta`: D-12's `Delta`, a partial record of one declaration read through the same `Lattices`
    reader, with a text field's `TextWrite {text, base}`. A delta names only declared fields. `Lattices::places` is
    the place a record takes in each list of its type, an order field with the key it holds.
  - `row`: §9.1's `Row`, a record in its place (`id`, `seq`, `rc`, `ru`). `Row::decode` is the one
    place a registry meets a row, to find its declaration by `t`. Its `PageForm` is what a page
    carries, `Full` for an alive row and `Thin` for a dead one, and only a `Full` form has a hash.
    `Row::body` is the full form a dead row of a revivable type keeps, and none otherwise.
  - `join`: §3.2. Each lattice (`LwwLattice`, `FwwLattice`, `RankedLattice`, `LifeLattice`,
    `BornLattice`) is a total order whose maximum is its join, with absence as bottom;
    `RegisterLattice::new` chooses a field's by its kind. `Joined::new(before, delta)` is `joinRecord`:
    it refuses a delta of another registry, naming both fingerprints, or of another type, naming both
    types, walks the delta's registers and holds only the parts of the delta that win and change the
    record, so a delta that loses or ties allocates nothing but the walk of two different container
    values at a stamp tie. `after()` builds the joined record. `Canonical::compare` orders two values
    by their canonical bytes without writing either, walking containers in step on an explicit stack.
    `Canonical::write` and `Json`'s derived clone, equality and drop recurse on depth, which
    `JSON_MAX_DEPTH` bounds: a join of values that deep runs on a 2 MiB thread, as a test pins.
  - `text`: §6.11. `tokens` (ECMAScript `\s` runs, and a text's words with the whitespace around them),
    `script` (`EditScript` keeps the common ends, and `LeastScript` traces what is between them back from both,
    none past `MERGE_CHANGES`), `edit` (one side's edit: which words it kept, and its hunks), `diff3` (the places
    both edits' hunks contend for, the run that stands for both, and the result's words and whitespace) and
    `merge` (`MergedText`: the base, the merge and the merged flag; the cap, the store and the forgetting are
    admission's).
  - `digest`: §6.12. `RowHash` is the SHA-256 of a text a row stores, an alive row's page form among
    them, and `RowHash::sha256` that of any stored text; `Digest` is four `u64` limbs that
    `add_hash` and `sub_hash` modulo 2^256 and print as 64 lowercase hex characters. `PayloadDigest`
    is the SHA-256 of an intent's or a call's canonical text, which results and requests keep.
  - `cursor`: §9.4's `Cursor`. `Cursor::decode` refuses a text that is not unpadded base64url of one
    cursor or that does not re-encode to itself.
  - `errors`: every error the crate answers, one variant per decision, each worded from the values
    that decided it: `NumberError`, `LiteralError`, `JsonError` and `CanonicalError`; `StampError` and
    `IdError`; `PatternError`, `RegistryError` and `ValueError`; `RecordError` and
    `JoinError`; `MergeError`; `DigestError` and `CursorError`. They are plain data: the module imports no
    declaration or stamp, and a bound a refusal names travels in the refusal. An error's text reaches the log,
    so a fault holds the kind of a value it found and the bound that broke, and never the value: it may be a
    person's, number or text. A registry's own values print through `DeclaredValue`, whole where they are
    scalars. A name prints through `FoundName` and a stored record's id through
    `FoundId`: whole up to 40 bytes of JCS, past that by its kind. A stamp that does not read, and a member, a
    field, a property or an argument no declaration names, may hold a person's words, so only their place and
    what is wrong is told. A key an object repeats, and all a cursor holds, print by their place alone. Only a
    stored scope key that does not read back prints whole.
- **`sync_server`** holds the ports and the product binding (sync-server.md §6), admission, the live hub,
  and the actions built so far; the other doors' actions come with their nodes.
  - `ports::store`: `Store` names the registry its rows are read under, and opens a `WriteTransaction`, an
    account's proving the epoch it is given and a maintenance one proving none, or a `ReadTransaction`, each
    over one snapshot
    and each owned, borrowing nothing of the store, so an admission's future is `Send` and the
    engine's bounds name `S::ProductStorage` with no higher-ranked lifetime. A write transaction hands out one repository per table (scopes, rows, revisions, replicas,
    results, requests), each reading and locking only its own table and taking every key at once;
    its queries are verbs (`find`, `find_children`, `find_alive`, `find_by_ref`, `find_by_ref_in_overlays`,
    `find_by_type`, `find_in_overlays`, `find_holders`, `find_max_serials`, `lock`, `lock_ids`,
    `lock_governed`). It lends the product its `ProductStorage` (`product_storage()`), a type apart from the
    transaction that reaches none of those repositories, which `Store::ProductStorage` names for the engine's
    bounds. Rows read without a lock are `FoundRows`, with the heads of the scopes asked as of the same moment,
    and come out only through a `Reader`. A sweep's queries are
    `find_seen_before`, `find_started_before`, `find_dead_before`, `lock_all` and `lock_started`. Two writes happen ahead of the commit,
    insert-then-lock: `ScopeRepository::lock` inserts a `ScopeLocks` entry's head when its scope is
    absent and answers each `HeldScope` with its `LockMode` and whether it did, as
    `ReplicaRepository::bind` answers `Bound`, with the replica `seen` at the push's time: dated again once its date is a day old
    (`Replica::seen`), and only locked otherwise. Every other write goes into the `Batch` `commit`
    applies: one uniform write per table, a replica's results and their prune as one `ResultWrite`,
    the texts whose whole history goes (`forget_text`) and the one `RevisionPrune` its binding's policy asks
    for. `drop_replica` prunes the replica's results
    with it, and `purge` is the one way a scope loses its rows: it takes a `PurgedScope`, a head with how
    its purge ends, `PurgeEnd::Stays` as `ScopeState::Purged`, which only a dead scope's head makes, or
    `PurgeEnd::Goes`, deleted with its rows, which only an erasure makes of a scope no reader follows
    alive: `ScopeHead::erased` takes the `ClosedAccount` only act 1 makes. `put_account` and
    `erase_account` write the accounts; the latter deletes the account's row and keeps its
    erasure (`Batch::erasures`), which a store writes as its mark. `count_removals` counts what a batch's deletes and
    purges take (`Removals`); `apply` writes a batch ahead of its commit, as a sweep does, and both
    refuse a batch holding a row of another registry (`Batch::check_registry`, `FaultCause::ForeignRow`,
    naming the type and both fingerprints), so neither store keeps a row its reads would misplace, and
    PostgreSQL's ref entries fault on one before they ask whether a field is read owner-wide;
    `rollback` ends a write undone once the store has freed its locks, which every stopped admission
    attempt awaits before it answers or waits.
    A store opens a write as an account's, `write(&AccountId)`, refused `OpenError::Erased` once the
    account is erased, or as no account's, `maintain()`, for a sweep, an erasure, an import or a seed. An erasure's
    queries are `scopes.find_owned`, `scopes.lock_with_overlays`, `replicas.lock_owned`,
    `requests.lock_owned` and `accounts.lock`;
    a put's is `accounts.find`, the `Account` with the `NameOrder` it was named in.
    A read transaction answers the heads, the accounts a page header names, an account's `AccountState`
    (open or erased), the clock floor, the pages and totals of a pull from a `BootPosition` or a `FeedMark`, a hello's
    visible rows
    (`holds_visible` for any of a product's primary types, `tally_visible` for its headline type, as
    a `Tally` of count and greatest `ru`), decoded rows by type or id, an account whole: the asked types'
    rows of every alive scope he owns, as `OwnedRows` by scope and type, the same of the alive scopes asked
    (`find_rows_in_scopes`), and a field's rows naming some ids in all his overlays (`find_owned_by_ref`), whose
    field `OwnerWideRef::new` proves first: a `FindableRef` of an overlay type naming ids of global space, any
    other a fault before any read. Its data: `ScopeHead`
    (one constructor per kind; a tree keeps its governor's `RowAddress`, and every head the greatest
    ms of a `ServerStamp` it stores, as `clock_ms`, so no replica's stamp raises the clock floor),
    `StoredRow` (a row as stored: its declaration, its `wire`, and as `RowState` its hash, `rc` and
    `ru` while present, its body while dead and revivable, or nothing when spent, read back as stored
    with nothing decoded; it decodes back to a `Row` through its own declaration, so no registry
    meets a stored row), `RowWrite` (a row as a `Batch` writes it: the `StoredRow` of the `Row` its
    writer holds with what that record holds for the store's indexes, its `peer_serials`, whether
    it is `visible` (engine.md §7.6), the ids its `refs` name while it is alive, and the `parent` its
    parent field names where what it stores
    holds fields (present, or dead with a body), so a thin dead row names none, as a store rebuilt
    from its dump reads it; or a spent id's thin form holding none, not visible and naming no
    parent, so a
    row read back cannot be written back without its record; only the corpus dump decodes a row read
    back into one), `Revision` (a superseded text with `archived_at`, the server time
    of the admission that replaced it), `Replica`, `StoredResult`,
    `Request`, and `FeedPage`, the stored wire bytes of one page in feed order up to a byte budget,
    with the mark of its last row and the seq the scan stopped at. A store fills a `FeedPageBuilder`
    row by row and `finish`es it with the last row's key, so a page cannot exist without its mark.
    `Epoch::new` refuses what D-18 does not allow (`EpochError`), so a store reads an epoch past it as a
    fault; a client's claim of one is an `ExpectedEpoch`, any text but an empty one, compared with it.
  - `ports::product`: `Binding` composes a product's `Rules`, `Commands`, `Inverses`, `Elsewhere` and
    `Projection` with its registry. Each part answers the registry it resolved its declarations under
    (`ResolvedPart`, explicit per part, none for one holding no declaration), and `Binding::new` refuses
    one of another (`BindingError::ForeignPart`, naming the part and both fingerprints). Every read port,
    the product's and the store's `ReadTransaction` alike, takes the `TypeDecl` it reads by, never a bare
    `TypeId`, and `LockedView`, `PgRead` and `MemoryRead` fault on one of another registry
    (`FaultCause::ForeignRead`) before they read. Each product port is generic over the store's product
    storage `T`, which the product bounds by its own storage trait, so the library never names a product
    table and a product's writes land in admission's commit.
    `OwnScope<T>` is what step 7 gives a replay rule: the heads, rows,
    stored records and alive rows of the intent's own scope (`own_scope`), and `storage()`, the product storage, as
    every `Projection` method is handed it. `Locked<T>`, an `OwnScope<T>` with the other scopes admission cleared,
    is what it gives a rule, a command's answer or a builder: id states, and the scopes behind each other
    `ReadScope`, the proof only this crate can make, for one view alone, that its caller was let into the scope: a
    target step 8 cleared (`declared`), or a tree the intent names (`readable`, which answers a private, a dead and
    an absent one `not-found` alike). A read in the tree of an overlay answers so too once its owner has closed it.
    `find_rows` answers one type's rows of such a scope, dead ones included, and `find_by_ref` its alive rows of a
    field's type whose field, a ref on an lww, fww or const field but a parent, names one of some ids; asking by any
    other field is a fault raised before any read (`RefFieldError`'s `Foreign`, `Parent`, `Undeclared`, and `Kind`
    for a `ref` on a text, serial, ranked or time field, which holds no id), never an empty answer: both reads
    build sync_core's `FindableRef`, the rule's one proof, before they read.
    `Discovery<T>`, a `Locked<T>` with the caller's own scopes read unlocked, is what a `declare` alone is handed: a
    type's rows in his scope of its product or in every overlay he keeps of a tree of his own (`find_own_rows`, one
    statement), a tree type's rows by id in his alive trees (`find_own_tree_rows`, one statement;
    `TreeTypeDiscovered` for all of a tree type's rows and `TreelessTypeDiscovered` for a type no tree holds), an
    overlay type's alive rows by ref in his alive overlays of his trees among those named (`find_own_by_ref`, one
    statement, the field judged as `find_by_ref` judges it, and `OverlaylessTypeDiscovered` for a type no overlay
    holds), and his trees' heads (`find_own_trees`). A check, a replay found or answered, a run and an undo are bound by
    `OwnScope` or `Locked`: an impl of one that asks for a `Discovery` does not compile, as five `compile_fail`
    doctests beside the trait pin (`discovery_bounds.md`), and a replay rule that asks step 7 for a `Locked`, a
    tree, a declared scope or id states does not either, as four pin (`own_scope_bounds.md`).
    `storage()` reaches no engine row: a product written for a store's product storage finds no repository there,
    and one that bounds its storage by the store's `WriteTransaction` compiles alone but binds into no engine, as four
    `compile_fail` doctests beside `Projection` pin with a compiling twin (`product_storage_bounds.md`). Product
    SQL names only the product's own schema: on PostgreSQL the storage runs it in the admitting transaction, where no
    type can tell `sync.*` from its own.
    `Commands` finds a replay in the intent's own scope before the guards (`find_replay`, the product's `Replay`),
    asks every call's `declare`, and answers the replay under step 8's locks (`replay`), so `run` serves first
    calls alone. `CommandTable` resolves the
    registry's command ids of one port, the commands' or the inverses', into a product's `ProductCommand`
    enum once, so a dispatch is an exhaustive match. `TypeTable` does the same for the registry's types and
    fields and a product's `ProductType` enum, names the product where the two disagree, and gives an account's scope
    of the product. The data they exchange: `IntentView` (scope, caller,
    `Origin`, server time, epoch, the parsed `IntentDelta`s and `Guard`s, and the slots its restore may
    write, for a rule to declare their reach), `CommandCall` (its arguments clamped and as sent),
    `Declared` (its targets, and the trees it reaches only where they stand), `Effects` of a check's
    `ServerDelta`s or a command's `CommandDelta`s, `CommandOutcome` with its D-20 `WriteEntry` list,
    `Change`, `Committed` (a projection's input) and `IdState`. Every
    stamp a `ServerDelta` or a `WriteEntry` names is a `WriteStamp`, `Minted` at step 9 or `Carried` as
    stored, and a command replaces a text head with a `TextReplacement`, which archives the
    head it replaces. A rule's `check` runs after a
    restore or an inverse that skipped as after any command, so it follows the `Change`s it is given and
    nothing the intent asked for.
  - `ports::inverse`: a product's inverse commands. `Inverses` answers three questions: the scopes a
    call writes (`declare`), whether its `Evidence` names all it undoes (`proves`), and what it writes
    (`undo`), an `Undo::Applied` of effects or an `Undo::Skipped` for a condition of the product's own.
    The engine asks `undo` only while the evidence holds, and writes the outcome itself, so an inverse
    neither writes an engine row past broken evidence nor leaves its outcome unsaid. What it writes to the
    product's own tables through `OwnScope::storage()` is outside that, and commits beside a `skipped`
    outcome. The inverses are a part of the `Binding`, so a product that forgets them does not compile, and
    `NoInverses`, the part of a product that has none, is made only for a registry that declares none, as
    `NoCommands` is. `NothingElsewhere` is the part of a product that holds no global id outside its scopes.
  - `ports::call`: what a server-origin call admits. An `IntentBuilder` opens an intent or a scope with
    its trees (`Initial`) and, under their locks, builds what it writes there (`Built`). `CallAdmits`
    gives a call's first builder and each later one from the results so far, and the `CallNote` its
    commits hand to the product's projection unread. `FixedIntent` is the
    builder of an intent known whole, and `InOrder` the admits known before the call runs.
  - `ports::clock` (`Clock`, `Entropy`, and `ClockFloor`, which seeds a restarted engine's clock
    above every stored server stamp), `ports::publisher` (`Publisher` and the committed
    `Frame`: a scope's `Change`, a tree's `Birth` without a row, a scope's `Death`),
    `ports::principal` (`Principal`, every one of its `Sessions`, of one account, `Session` with its
    expiry, the secret `SessionToken`, the
    `Credentials` port with its own `CredentialsFault`, and `SessionReplicas`, where a service keeps the
    replica each session last pushed as, with its `SessionReplicaFault`), `ports::before_pull`
    (`BeforePull`, the seam a pull runs a scope's `beforePull` commands through, which `Engine`
    implements: a service hands the pull the engine's store and the engine itself).
  - `admission`: engine.md §6.1 in `admit`, its stages in the order it runs them, one module each, over
    the `Working` set one admission owns. `delta_shape` is the one rule of what a delta holds, which
    `shape` asks of an intent's deltas at step 2 and `generated` of a command's and a check's at step 8,
    with their declared scopes and the one `EFFECT_MAX_BYTES` budget both passes share. `command` is
    the one place that chooses who answers a call: an `IntentCall` is the product's, a capture, a restore
    or an inverse, and answers each step's question of it. `restore_shape` is what an engine restore asks
    for, typed at step 2: `Restore::parse` is its only constructor, so what engine.md §6.4 calls `invalid`
    is never built, and nothing after step 2 reads the JSON again. Each `Operation` names its record, and
    its `OperationKind` a slot's `ExpectedSlot` and `Preimage`, a created record's `Footprint`, or a
    create's `Values`. `restore` is the pure run of a restore over the records step 5 locked: each
    operation holds or skips by its own condition, in order, and those that hold make one delta a record.
    `evidence` holds an inverse's `Evidence` to the scopes and records it holds or has seen (`Proof`),
    where a scope that is dead, absent or not its caller's to read holds nothing. `scopes` is
    `KnownScopes`, the scopes the admission asked for, held still by a lock or only seen, by which alone
    access is judged: a tree its caller may not read is hidden there, so every answer, receipt and read is
    that of an absent one (INV-7(e)). `rows` is `KnownRows`, the one way to a scope's stored rows, for the
    admission and for `locked`'s view of it alike: locked in a held scope of the caller's, and in any other
    read with the scope's head, which judges them (engine.md §6.1 step 8). `moment` is `Moment`, the head
    each of a product's reads through `locked` first found beside such rows, or the one another's evidence
    was read beside before them, and a head a `head` or `readable` read alone judged by, found or absent,
    each of a scope another may move (`KnownScopes::another_may_move`: not his alive product scope, trees or
    overlay of his own tree, moved only under his account's lock, though the sweep purges a dead one under
    none): before the commit one
    `scopes().find` reads them all again, and where one moved, written, come, gone or dead since, the
    transaction is made again; it is made at most `ADMISSION_READS` times, then the intent is transient
    (`TransientCause::Moved`).
    Another's evidence is read in one statement, judged by the heads read beside it and held by the
    working set from then on, so it owes no closing read. So a tree is not locked for being named as an
    argument: step 8 locks one only as a target or as evidence.
    `Clearance` at step 3 and `Declarations` at step 8 judge the heads `scopes().find` read, make the
    `ScopePasses` to lock of what they cleared, and judge again what the locks hold. `Declarations` hold
    each declared scope by its `Reach`, a target or a tree only where it stands; `Declarations::settled`
    then makes the `Targets` the rest of the admission takes, a tree declared where it stands among them
    where its caller reads it, so no refusal and no receipt names one he does not. Every pass takes one
    order: every tree first, ascending, each once in its one mode, then the other scopes, ascending. Step
    3.5's trees are an overlay's tree, guarded, and its other scope is the intent's. At step 8 every tree is
    taken in the strongest mode its uses ask: a
    target overlay's tree `KeyShare`, a target `NoKeyUpdate`,
    kept evidence `Share`, and a tree an inverse's `Evidence` names as created and its caller may write
    `Update`, as its death would hold it; then the other scopes. The `Evidence`'s scopes take in
    the caller's overlay of each such tree, so the step holds it after the tree, and an inverse reads its head
    through `Locked::declared`.
    `gates` holds the owner gates in stripes, each account's by the `KeyHash` it is given, `RandomKeyHash` in a
    service; no scope has a gate of its own. `Attempts` is step 15's reruns, an admission's or an erasure's
    death of a tree: the owners each one learned, held from the next one's start, and their bound.
    `scoped_receipt` builds the receipt of a `scopedEffects` command, the core's `EffectReceipt`s origin
    first, from the rows as locked and as applied and holds it to its two bounds. `bounds` is the admission's four byte bounds, which a test
    can only shrink (`Engine::with_bounds`).
    A panic is caught around an intent's opening and around each transaction of its admission, and is a
    fault there like any other (`FaultCause::Panicked`), so it is counted under the gates and an intent that
    panics each time is refused and frees its replica's queue.
  - `envelope`: engine.md §9.1 before an endpoint's own work. `Received` is a request as its door read
    it (the `Sync-Schema` value, every header line with its value as bytes, the body);
    `Received::envelope` checks the version (`check_version`: a safe JSON integer, at or above
    `minSchema`), then resolves `SentCredentials` (one `Bearer` b64token and one `wm_session` cookie,
    a value that is not UTF-8 resolving to no one) through the `Credentials` port, and answers an
    `Envelope`, served or refused with the core's `ErrorCode`. `Answer` is an `HttpStatus` and a body written
    once in jcs order.
  - `access`: the one access rule. `Reader`, for any principal, anonymous included, the `Readership` it judges, which
    is what of a tree's head says who reads it, and the `Access` it
    answers: readable, `gone` to a dead tree's owner, or `not-found`. A pull answers an `Access` as a
    page kind, and admission through `Access::admitted` as a `Refusal` (`scope-dead`, `not-found`). It alone
    makes `Readable`, a tree the reader reads, and `Writable`, a scope he may write, and outside this crate a
    `ScopeLocks` entry is made of nothing else, so no admission locks a scope before it is judged. Two
    maintenances lock with nobody to judge: a sweep's `ScopeLocks::purge`, `pub(crate)`, a dead scope, and an
    erasure's `ScopeRepository::lock_with_overlays`, a scope of the erased account with every overlay of it.
  - `pages`: engine.md §6.7's decisions, pure: `PullRequest` (the body's shape and count), `Target`
    (the scope a reference names, the heads it loads and what its reader reads, for a pull and a live
    `sub` alike), `Resume` (a cursor
    read against the head, or the `ResetCause` that resets it) and `ScopePage` with its `RowsPage`
    (the next cursor and `more`, written once from stored wire).
  - `push`: engine.md §6.2's decisions, pure: `PushRequest` (the body's shape, then its count, its intents
    in ascending `n`), the `PushBatch` one push takes of it, ordinary intents or a lone scoped one, each `n`
    a `PushTurn` with its copies, and `PushAnswer`, which each turn's result or stop adds to: the results,
    the durable `last_n` and the `Retry` the replica goes on from, or the `409` the push ends in.
  - `hello`: engine.md §9.2's answer, pure: `HelloAnswer` written for an account from the `Holding` of each
    product the registry declares, taken by its `ProductId`, or for no one (`anonymous`), and
    `HelloAnswer::widest`, the longest a registry answers (§9.7).
  - `engine`: `Engine` joins a store, a binding and the runtime parts, and refuses a store and a binding
    over two registries (`BindingError::ForeignRegistry`, naming both fingerprints), whose records would
    join nothing, but takes two loads of one registry, and a registry whose widest hello passes
    `HELLO_RESPONSE_MAX_BYTES` (`BindingError::WideHello`).
    `Engine::new` takes a `ServedStore`, the store with the epoch its service read once it had the
    store's claim, and `Engine::write` opens every account's write under that epoch, which the store proves.
  - `admission`: sync-server.md §7's stages, one file each. `sender` holds who sends an intent, a
    replica under its `n` or a call's part, and both go through one path, `Engine::admit_built`.
    `requests` holds engine.md §6.3's decisions, pure: `CallRequest::look_up` over a request's locked
    row by the call's `Standing` with it (new, resumed or started), `CallPart::claim` over one part of
    it, and the `PartReceipt` that stores that part, or the part and the whole request at a fault.
  - `live`: sync-server.md §8.2's hub. `hub` is its one door: `LiveHub` publishes into the audiences,
    registers and revokes sockets and reports `LiveMetrics`, within `LiveLimits`, which a test shrinks;
    `Registered` is a socket whose credentials are yet to be proven again. `audience` (private) holds who
    follows a tree and its overlays, or a product scope, the seq and `Readership` of the tree's newest head, and
    every access decision over them; `roster` (private) the open sockets, by session each one whose connection may
    still be polled, the place each connection of a `Client` takes until it is gone, the closes by reason, and which
    socket is closed when they hold or follow more than they may together; `room` counts what waits: a `RoomShare`
    for a socket's requests and one for a `HeldFrame`, whoever waits to send it; `socket` (private) one socket's
    scopes and what they weigh, waiting requests, queue, silence, end and the one lock every poll of its connection
    takes. `inbox`, `subscriber` and `outbox` are a socket's three parts for its door: what its
    client sends, which never waits, what it asks, carried out in order, and what it is sent until a
    `CloseReason`. `Inbox::while_open` and `Outbox::while_open` run a read and a write of the connection under
    that lock for as long as the socket is open.
    `frame` writes and reads the texts: `LiveFrame`, whose change is shared by every socket that hears it,
    and `ClientFrame`, a `ping` or a `LiveRequest`.
  - `failure_window`: whether a failure that repeats while its cause lasts is told now, once a window.
  - `actions`: one file per endpoint, and `call` for the server's own writes (sync-server.md §9.1). `pull`
    reads the epoch in a snapshot of its own, checks the envelope, then per scope reads access in one
    snapshot, runs `beforePull` with none open, logging a refused or failed run, and reads the head and the
    page in a fresh one; `hello` reads one snapshot. Each loads through the read ports and hands what it read
    to `pages` or `hello`. `push` answers in the epoch its engine holds, binds the replica, hands each turn of
    its batch to `Engine::admit` and the outcome to its `PushAnswer`, reads the row a turn it left is measured
    against, and once that answers `200` prunes and records the session's replica; its `PushLimits` are the
    only bounds it reads. `open_live` registers a live socket between two proofs of its credentials, and
    answers its three parts or a refusal (`Upgrade`). `before_pull` is the engine's side of `BeforePull`: the
    command called as the scope owner's, with no request.
  - `client`: who the doors and the hub count a request or a socket as, `Client`: its account, or the
    `ClientAddress` of an anonymous one, an IPv4 address or an IPv6 /64.
  - `retention`: what expires and how it goes (sync-server.md §9.3). A `Retention` is one kind: its name,
    its retention and its batch, how to `find` keys, how to `lock` and read their entries, when an entry's
    time began (`kept_since`), and what goes with the expired ones (`remove`). `Horizon::expired` is the one
    rule of what is expired and the one maker of an `Expired` entry, so no kind removes an entry that was
    not read under its lock. `ReplicaRetention`, `RequestRetention` and `ScopeRetention` are G3, G4 and G5.
    `actions::sweep` runs them: a `Sweep` is one pass, and its `run` one turn of it, at most one batch of each
    kind in a transaction of its own under the store's one sweeper's place (`claim_sweep`). It answers
    `Swept`, each kind's `SweptBatch`: `Removed` with its `Removals` and whether there is more,
    `Elsewhere`, or `Failed`, with what it may have removed where its COMMIT was what failed. A `Pass` is
    one kind's part: its batches go on after the last key found (`Dated`), a failed one's among them, and
    it ends once a batch has no more behind it, failed before it found a key, or was the
    `SWEEP_FAILURES`th to fail. The service owns the timer.
  - `erasure`: what an account's erasure decides, pure (sync-server.md §9.4). `Erasure::close` is act 1's
    batch, the account's replicas, requests and row, with the `ClosedAccount` it makes; `kill` the heads of a
    tree and every overlay of it that die with it; `deaths` their frames, overlays first; and
    `ClosedAccount::purge` one scope's batch, a tree with every overlay of it, each `PurgeEnd::Goes`, which
    only the closed account's proof makes. `actions::erase_account` runs the three acts over it, each tree in
    a transaction of its own, act 2's under the gates of the owners whose overlays die, and
    `actions::put_account` names an account, keeping a name only over one named before it (`Named`).
  - `revisions`: what a scope keeps of its replaced texts, pure (sync-server.md §6.4). `RevisionBudget` is the
    policy a binding states in `RevisionsKept::Within`; `HistoryChange` is what an admission makes of one text's
    history, its replaced head archived or all of it forgotten; `RevisionsKept::prune` makes of the budget, and of
    the texts an admission archived, the `RevisionPrune` its batch carries; `WeighedRevision` is a kept text as a
    budget weighs it, whose order is the one order, newest first; and `BudgetPrune::find_past` says what goes,
    which the memory store runs and PostgreSQL's statement answers as.
  - `refusal`: `Refusal`, an intent's answer when a rule stops it: a `RefusalCode` of the core's closed list and its
    detail. The codes are the core's (`sync_core::codes`) and have that one path: the server gives none of them
    again. `errors`: `StoreFault` (transient or fault, each class of §6.6 with
    the adapter's `AdapterReport`), `Panic` (a caught panic, told as one and never by its message, and
    `Panic::catch`, the one place that catches one), `PositionError`, `BindingError`,
    `CredentialsFault`, `SessionReplicaFault`, `RuleError`, the pull's `PullRequestError`, the push's
    `PushRequestError`, the live socket's `ClientFrameError`, `ResetCause` and
    `ActionFault` (a store or the sessions failing an endpoint, which its door answers `503`), and why
    an admission or a call gave no answer, `AdmitError` for a replica's intent and `CallError` for a
    call.
- **`sync_memory`** is the store in memory. `tables` holds one type per table, each behind its own
  `Arc`, with the ordered maps and indexes its reads need: rows by scope, type and id, each kept as
  its `RowWrite` with the peer serials `find_max_serials` reads, each scope's live feed by seq, type
  and id, its boot feed of the rows a boot keeps, its visible rows per type with their `ru`, its
  child ids per type and the parent their writes named, its alive ids per type, field and the id their refs
  named, its alive rows, where each id is held, each tree's overlays,
  the clock floor, and the order a sweep finds its keys in: replicas by when they were seen, requests by when
  they started, and dead scopes by their death. A read walks only the rows it answers
  with, so dead and spent rows cost a boot and a hello nothing. The
  product's table is one more `Arc` of the product's own type, opaque to the store. `store` holds
  `CommittedTables`, the tables as last committed, which the store and each `MemoryWrite` share
  through an `Arc`, so a write transaction is owned. A write lends the product `MemoryProductStorage`, its
  copy-on-write `Arc` of the product's table with whether it was written, which the commit installs. A transaction's snapshot copies the pointers,
  and its lock passes' inserts stay its own, overlays indexed by tree as the store's are; a commit copies a table only while an open snapshot
  still shares it, and the first of two overlapping writers wins, the other failing transient
  (`Serialization`); a transaction that wrote nothing commits without moving the store on. The
  store names its registry and reads no row by it, and `MemoryStore::new` refuses tables holding a row of
  another (`FaultCause::ForeignRow`), as PostgreSQL reads every row under its own. `MemoryWrite::new`,
  `MemoryRead::new` and `CommittedTables::new` are `pub(crate)`, so no code outside the crate begins a
  transaction over tables no store checked, as three `compile_fail` doctests beside `MemoryStore` pin
  (`constructor_bounds.md`). `gates` holds `MemoryKeyHash`, which gives each owner
  its own number, so no two owners of a test share a stripe. `state` is the codec with the corpus's server
  state: `ServerState` seeds a store and the engine's clock from it and dumps them back,
  delegating the product section to the product's `ProductSection`, which reads the section, the
  registry and the state's rows as `Change`s, so a product projects its read models from them;
  `KeptSection` keeps a section
  as written. It refuses rows or spent ids of a scope with no head. `credentials` is the
  `Credentials` port in memory: a token's session while the clock stands before its expiry, and
  `session_replicas` the `SessionReplicas` port. Every
  future over the memory store and its credentials is ready when first polled, so `store::finished`
  takes its output, for the tests and the conformance runner.
- **`sync_postgres`** is the store on PostgreSQL, through `sqlx` with queries checked at run time.
  `store` holds `PgStore`, which builds its own lazy pool from the connect and pool options it is
  given, never pinging before use, with the registry; `PgWrite` (read committed, its lock and statement timeouts
  set with its BEGIN) and `PgRead` (one repeatable-read snapshot, lending no repository) each own a
  `Transaction<'static, Postgres>`. `PgWrite` holds its own in `PgProductStorage`, the product's storage, which
  lends the product its `connection()` alone and leaves the commit and the rollback to the write; each repository
  works on that connection too. Every repository's constructor, `PgWrite::new` and `PgRead::new` are `pub(crate)`,
  so no code outside the crate builds one on a connection it holds: it reaches the tables through the ports, a
  write's `meta()` and `erased_accounts()`, `PgStore::create()`, which draws a migrated store's epoch, or the
  tools, as two `compile_fail` doctests beside `PgProductStorage` pin (`constructor_bounds.md`). `PgClaims`
  stays public: it holds the store's advisory claim and reads no table, and two users outside the crate take it as
  a tool would, `tests/store/visibility.rs` and roadmap's `services/roadmap/tests/api/internal/health.rs`. `PgRead::connection()` lends a product its snapshot to read its own tables, and
  `PgWrite::connection()` the transaction to a tool, an import or a test. A product's repository runs on any
  `PgHandle`: its storage, a snapshot or a plain connection, and tells a value it does not read back as an
  `UnreadColumn`: by its length, or quoted where no person wrote it. One module
  per table (`meta`, `accounts`, `scopes`, `rows`, `revisions`, `replicas`, `results`, `requests`)
  holds that table's repository and its columns type, which pushes values into one array per column
  to bind and decodes a row read back: every port call is one statement taking all its keys as
  arrays, a keyed read answering each key once, and each table's part of a `Batch` is one `unnest`
  statement in the commit. A keyed statement takes each key's scope id by a scalar subquery of
  `sync.scopes`, never a join, so the planner probes each table by the whole key, and a row found or
  locked by its key is one ordered probe of the primary key. The rows statement
  also keeps `sync.row_serials`, each `RowWrite`'s peer serials under the sha256 of their
  `serialNext` JCS, in a data-modifying CTE, so `find_max_serials` is one probe of
  `row_serials_groups` per group, and writes each row's `parent` (the `RowWrite`'s), which
  `rows_children` holds per scope, type and parent so `find_children` is one probe per parent, and
  `rows_alive` holds a scope's present rows, which `find_alive` walks; it writes each alive row's `refs`
  (`RefColumns`: the JCS of `[scope key, type, field, id]` for each id the `RowWrite`'s refs name, and for an
  overlay row's ref that `OwnerWideRef::new` allows that of `[owner, "overlays", type, field, id]` besides, each
  row a slice of one bound array, so the commit sends no statement more), which the GIN index `rows_refs`
  holds, and the check `rows_refs_present` keeps to alive rows naming at least one id, so `find_by_ref`
  asks it alone and reads the rows that name its ids, whatever its scope holds, `find_by_ref_in_overlays`
  probes each overlay asked and its tree by key, then asks it for each overlay found with that overlay's own
  slice of the entries, so no plan walks `sync.rows` however many trees are named, and answers the heads of
  the overlays that hold a row it found alone, `find_owned_by_ref` probes the owner's entry of each id and
  keeps each row whose overlay stands and whose tree he owns, and the audit finds a
  `refs` its record would not write; it also writes
  its `boot` (`Feed::Boot.keeps`) and `visible` (the `RowWrite`'s) flags, which the partial indexes
  `rows_boot` and `rows_visible` hold: a boot's
  page and `count_boot_rows` walk `rows_boot`, `holds_visible` probes `rows_visible` once per type
  inside one `exists`, and `tally_visible` counts a type's entries and probes its greatest `ru`, so
  no read walks a dead or spent row it does not answer with; the revisions statement drops, puts, forgets and
  prunes at once, the prune over the histories as the rest leaves them: a forgotten text's range of the key goes
  whole, `PgRevisions::PAST_LATEST` reads each pruned field's range, `PAST_BUDGET` each pruned scope's, whose index
  carries the time and the length a budget weighs, so no kept text is read, and
  `RevisionColumns::write_statement` is the statement around either.
  `find_by_type` is a range of
  the primary key, and `find_in_overlays` finds an owner's overlays and their trees through
  `scopes_owned`, then reads one range of the primary key per overlay; `find_owned_rows` finds the alive scopes of
  that range, and `find_rows_in_scopes` the alive ones of the keys asked, each key probed in a fenced lateral of its
  own, then, each, `OWNED_SLICE_SCOPES` of them a statement, each scope probed by id so too and one range of the
  primary key per scope and asked type of its kind, decoding each row into `OwnedRows` as the statement's stream answers it. The two insert-then-lock
  writes and the walks one statement cannot make are PL/pgSQL functions of the migrations:
  `sync.lock_scopes` (keys in byte order, each absent head inserted, then locked in its mode, and
  answered with its insert's own `found`), `sync.bind_replica` (which dates a replica whose date is
  stale), `sync.lock_request` (an advisory lock on the key, then the row, key share)
  and `sync.read_feed` (a page's rows in feed order from the mark, in chunks of 256 so each scan is
  `rows_boot` for a boot or `rows_feed` for a live page, one query each, bounded by one row
  comparison and a limit the planner sees, fetched row by row to the first past the budget; the
  store decodes only the last row's key). Each text a row stores has its sha256 beside it, `hash` of the
  wire and `body_hash` of the body, and `RowColumns` proves each text it reads by it: another text is a
  `RowUnproven` fault naming the row and both hashes, to a page as to a lock. A revision's text,
  a result, and a request's result and parts are proven the same way (`Column::proven`), by the hashes their
  own statements write and read: another text is an `Unproven` fault naming the column and both hashes. A page reads the wire
  alone (`RowColumns::decode_wire`), so it costs no body. Digests are taken as stored, and a record id,
  which places a row, is proven canonical. A read
  decodes no record it doesn't answer, and whoever decodes one (`StoredRow::stored`) refuses a text that
  is no JSON, no record of its type, or another record than its address names. `find_rows`,
  `find_rows_by_ids` and `find_owned_rows` decode the rows they return, and the corpus dump's `find_all` decodes
  each row once, for its `RowWrite`'s peers, visibility and parent. `columns` reads one column into its domain type
  and names the column in its `ColumnError`; `errors` holds `store_fault`, the one SQLSTATE-to-class
  map product storage reuses, `lock_fault`, the same of a statement that only waits for locks, and
  `MigrateError`. `migrate` is a forward-only `Migrator` per schema
  under a session advisory lock with its ledger in `{schema}.migrations`, which takes the store whole for what
  is pending; `SYNC` carries
  `migrations/0001_sync.sql`, `0002_boot_and_visible.sql`, which adds the two flags without a
  default, so a store already holding rows refuses it, and gives `sync.read_feed` its two queries, and
  `0003_children.sql`, which adds `parent` and `rows_children` and refuses a store holding rows for
  the same reason, `0004_alive_rows.sql`, the index `rows_alive`, and `0005_proven_texts.sql`, which
  hashes the texts of the rows already stored and gives `sync.read_feed` each wire's hash, and
  `0006_retention.sql`, which gives a replica its `last_seen` (a stored one is seen at the migration's own
  time), a sweep the index of each kind's keys, a scope the state `purged`, and `row_serials` the index and
  the foreign key a purge's deletes read by, and `0007_proven_texts_and_visibility.sql`, which hashes the
  revisions, results and requests already stored and gives `sync.meta` the rules its flags follow.
  `0008_erased_accounts.sql` adds `sync.erased_accounts`, the mark each erased account keeps, which
  `PgErasedAccounts` writes,
  `sync.refuse_erased`, which a write's BEGIN called last until `0012` replaced it, and the indexes an erasure finds an account's
  scopes and replicas by. `0009_held_epoch.sql` adds `sync.refuse_other_epoch`, which a write's BEGIN calls
  once it shares the store, refusing a write whose engine holds another epoch than the store
  (sync-server.md §9.2). `0010_refs.sql` adds `refs` and `rows_refs`, and refuses a store holding alive rows,
  whose refs SQL cannot read out of a record; `0011_owned_refs.sql` adds no column but those owners' entries,
  and refuses a store whose overlays already hold rows with entries. `0012_account_fences.sql` adds
  `sync.accounts.name_order`, `sync.account_state`, which says whether an account's writes open, and
  `sync.refuse_closed`, raising `SYE01` for an erased account by it in place of `sync.refuse_erased`; its fences,
  which linking one account into another once needed, go with `0015_no_account_fences.sql`. `0013_revision_budget.sql` gives a kept text
  `archived_at`, when it was replaced (one stored before it at the migration's own time), and `text_bytes`, its
  length, which PostgreSQL keeps itself, and has the table's key carry both in its index. `0014_replaced_texts.sql`
  drops what a kept text held besides. An import refuses
  the line of an erased account (`PgRead::find_erased_accounts`).
  `PgStore::write(account, epoch)` and
  `maintain()` write the one BEGIN query, so its
  bounds live in one place; a write's then takes its account's key whole (`AccountMark::lock_key`), as its
  erasure's first statement does, so an account's writes take turns in the database as its admissions do at
  its gate. `PgWrite::claim_sweep` is a transaction advisory lock, under the maintenance's timeouts.
  `PgWrite::rollback` sends `ROLLBACK` and awaits it.

  The store's tools stand beside the store and reach its tables through the same repositories:
  - `claims` says who has the store (sync-server.md §9.2). `ServiceClaim` is a service's share of it, on a
    connection of its own: `new` checks the store's visibility rules against the registry's and records them,
    `confirm` asks whether the share still stands, and `release` gives it up, both within `LOCK_TIMEOUT`.
    `PgClaims` is the advisory lock under it, which a tool takes whole and every `PgStore::write` shares from
    its `BEGIN`.
  - `scope_sums` holds `ScopeSums`, what a scope's rows come to of all that its head keeps: the digest, the
    counters, `open` and the least clock. The import checks what it is told by it, and the audit what is stored.
  - `visibility` holds `VisibilityRules`, the rule of each type as `sync.meta.visibility` keeps it, and
    `StaleVisibility`, a held type whose rule on record is another than the registry's, or none.
  - `tools` has one file per tool: `RotateEpoch`, `DigestAudit`, whose every `next` is one slice of scopes with
    all their rows, and `RebuildVisibility`, whose `new` takes the store whole and whose `run` counts into a
    `RebuiltVisibility` its caller keeps. `rows.read_slice` walks every row by the primary key and takes no
    type, as a planner given some may look them up through the whole table for each slice. `database` reads
    `DATABASE_URL` and a registry's file for the binaries, `sync-epoch`, `sync-digest` and `sync-visibility`, each a
    thin `main` whose errors are `CommandError`s with their exit code. A fault that ends the audit or the rebuild
    is printed after what it found until then.
  - `import` fills an empty store (sync-server.md §9.6). `form` is the input: `ImportEntry` and its JSON,
    `ImportLines`, which reads a line and proves it, and `ImportWriter`, which an exporter written in Rust uses.
    `checks` reads the entries in their order and keeps every fault: `record_rules` holds what a record breaks
    by itself, `open_scope` what it breaks of its scope and the scope of its head, and `trees` what trees, their
    records and their overlays break of each other. `errors` holds `ImportRule`, a variant per check. None
    of them reads the store. `import_store` is the action: it claims the store, renews the epoch and writes what
    the checks let through, a slice at a time, in the caller's transaction.
- **`sync_replica`** is the client half ([sync-client.md](../../docs/foundation/sync-client.md)): what a device
  keeps (engine.md §2.5), the port it keeps it through, and so far four of the calls a host makes: `decide` with
  the requests `Request` lists (the proof's seed, a gesture's, a hold's, a notice's, a replica's life, the sender's and the puller's), `read` with
  the queries `Query` lists, `prepare` with what another tab posts and what the sender and the puller hear, and `mint`, with the
  door that carries all but `prepare` as bytes. It depends on `sync_core` alone.
  - Its folders stand in one direction, which `check-dependencies.sh` holds (`REPLICA_MODULE_EDGES`): `store`, and
    over it `model`, what is at rest; `instance`, which names nothing of the crate but may name `model`, and never a
    store; `queue` and `journal`, each a value read from what is at rest; `hooks`, what a product is asked of its
    device rows; `account_change`, over the model alone; `followed`, over the queue, what is held of the server and which entries that covers; `sender`, over
    `followed`, the queue and the journal, how a push is numbered and what an answer to one does; `lineage`, over the journal and the hooks, what an account change asks and moves; `views`, over those and the queue;
    `puller`, over the views and the sender's work, what an answer to a pull says and which scopes are followed;
    `gestures`, over the views; `heard`, over `instance`; `decisions`, over all of them, and `queries`, over all
    but `heard`, `gestures`, `hooks` and `journal`. `heard`, `decisions` and `queries` answer in `outcome`'s types. So what an instance holds is never read from a store, and no record knows of an
    instance.
  - `replica` holds `Replica`, one product's registry and nothing that changes while its store is open, with the
    calls as methods over the library's own types. `decide` takes a `Call` and the slice loaded for it, by value:
    it owns the slice for one evaluation, gives it back beside a `Lacks`, and spends it with the writes it held
    against it where it decides. `read` takes a `Query` and borrows its slice, since a read writes nothing. An
    evaluation that lacked anything is a `Lacks` whatever it went on to answer, so no decision is made over a body
    it did not load, and no reading answered over one: every query ends in the one place that says so. One that
    met a body that does not decode is `Corrupt` whatever it lacked, since no load mends it, or `Forgets` where the server gives that body again. `prepare` takes a
    `Heard` and the instance by value and answers a `Prepared`. It takes no slice, so it reads no store.
  - `call` holds what a host asks or tells: `Call`, a `Request` with the arguments its decision may take, `Query`,
    and `Heard`, each a closed list named as the corpus names its steps. A request or a query that reads the
    instance holds it, so one that reads none cannot be handed one. `Request::decode` and `Query::decode` make
    one by its name from the arguments of the corpus's step of that name, with the instance beside them: each
    request and each query reads its own arguments, strictly, and what it cannot read is a `FrameFault` of
    shape at its place (`args`, `args.scope`, `request`). The door and a host that hands over no frames read
    through these two, so a call's arguments are read in one place. `outcome` holds what it is answered:
    `Decision` (`Decided`, `Lacks` with the slice it read, `Refused`, `Forgets` with the scopes to let go of first, or `Corrupt` with the `BodyError` of a store
    no decision goes on past), `Lacks`, every selection of the level an evaluation reached or the one `Question` it asks a product, `Reading` (an `Answer`,
    a `Lacks`, or the same two), and `Prepared`. A `Decided` holds its writes, what its request answers
    whoever asked (`DecidedAnswer`, a closed list of its own), the instance to adopt where the request took one
    or, as a start, made the first, the `events` it emitted, of the closed list `Event`, whose one member is
    `activeReplicaChanged`, and `Next`, what the engine does now: so far `send`, of the closed list `Outbound`,
    whose one member is what a tab tells the other tabs it holds open, and `keep_guard`, the fork guard a start
    made the store's own, which its host keeps a copy of, `keyed_through`, where a start that keys its store again goes on, and of the sender `ask`, what it asks of the server and when (`ServerAsk`), `again`, that an answer has turns left, and `pull`, from when on the next pull is due. It holds a `StoreChange` too, where its writes moved
    anything the active replica shows: the records by their scopes, the device rows, the entries that stand, the
    entries that ended with how, and the scopes whose notices moved, by names alone, which is what a host tells
    its observers and its other tabs. What moves in another replica is not in it, and neither is the binding. Beside
    it stands `arrived`, the scopes of which it moved whether all is here, which a host of the crate tells likewise: the
    last of a pull may bring no record, and a scope may be learned to be gone. The door leaves it out, since the corpus
    lists none. What the steps of a `Work` moved is told in one place, `Work::decided`. A
    `Prepared` holds the instance and a `Next`. Only the library makes a `Decided`, a `Lacks` or a `Prepared`.
  - `given` holds `Given`, what a host gives a call beside its arguments: the instance of its tab, the clocks read
    once for the call, the gesture ids it minted for it, random bytes, and for a start the replica ids, the actor
    and the fork guard it minted. A request or a query takes from it what it reads, and what none took is a fault
    of the call, so nothing a host hands over is passed by unread.
  - `instance`: the engine instance's value, a file for each part (sync-client.md §4). `value` holds `Instance`,
    which a host holds whole between two calls and never reads; its one form is canonical JSON with no version,
    and `Instance::decode` answers none for anything this build did not write. `actor` holds `EngineActor`, the
    actor an instance bears, which is any actor but the server's: none is made of `srv`, so no instance bears it.
    `presence` holds `Presence`, what the host last reported of who is before the engine: whether anybody
    is. `open` holds `OpenScope`, a tree or an overlay, made from a scope in one
    place, so that nothing which takes one meets a product's scope; `TabId`; and `Open`, this tab's scopes in the
    order it opened them, each with the count of its holders, and what each other tab last said it holds. `sender`
    holds `Sender`, what sending knows between two calls: whether it awaits a hello, its `RequestWait`, the halved
    limit, a `RegistryStop` and `PushOut`, the push that is out and how far its answer is taken. `puller` holds
    `Puller`, what pulling knows: the scopes wanted and those that wait for their record's create, the set as last
    reconciled, its own `RequestWait`, `PullFaults`, and `PullOut`, the pull that is out, with the place its answer is
    taken to (`PullPlace`), what became of each page (`PageOutcome`), and the scopes read whole since the start. `request_wait` holds the wait both share. `live` holds `Live`, a socket
    that is closed or open under a binding, what it follows, and `LiveFrame`, what it is told; `doubts` holds `Doubts`,
    the scopes the server ended and the replica did not believe it of, each with its sleeps.
  - `heard`: what `prepare` takes, a file for each source. `peer` holds `PeerPost`, another tab's `hello`,
    `visible`, `scopes(open)` and `bye` (engine.md §7.8), with what the instance makes of each: this tab's own
    scopes told to a tab that is new or in front, and another tab's kept as it last said them until it leaves.
    `sender` holds what a sender hears that is no answer: a kick, and that a request has none; `puller` the same of a
    puller, whom a network and an account that changed wake. `live` holds `LiveWord`, the socket opened, ended or closed
    as its host was told, and `presence` `PresenceWord`, a person who came to the front or left.
  - `decisions`: one file for each request, which holds the request's own type and its decision over a
    `SliceReader` and a `Batch`. `seed_device` holds `SeedDevice`, the proof's way to a given state: it asks every
    table for its first record at once, is `Refused` with the first table that answered one, and otherwise puts the
    whole device. `subscribe` holds `Subscribe`, an `OpenScope` and the instance: it counts one more holder
    whatever the store holds, tells the other tabs, and then reads the replicas' metas and, by their keys, what the
    active replica knows of the scope and, for a tree of a bound one, of its overlay (engine.md §7.9). A scope
    known gone answers `gone` and writes nothing; each `not-found` among them is deleted in one write.
    `commit` holds `Commit`, a product's gesture (engine.md §7.1), and the commit's share of `Limits`. It is one pipeline over the slice: the gate of the binding it was planned under; the records it names,
    each once, with what its scope decides for it, the ids its creates left to a label or a mint (`TakenIds`), the
    places its anchors name (`ListDrop`) and the count of each capped type (`StoredCount`); the diff against what
    is drawn (`Diff`); the refusals in the law's order; one stamp; and the entries, the device rows and, for a
    gesture too large, the notice, in one batch. What the gesture retires and supersedes (engine.md §7.1 step 4)
    is planned before any of those readings, as `EndedGestures` and the `Ending` that starts from them, read
    level by level until the plan names nothing unread; every reading after it is through that ending, and what
    ended leaves the queue with the batch, the slots it held settled (`EndedSlots`). The record that governs the
    gesture's tree alone is read with the queue as it stands: the scope is judged before anything ends. `commit_act`
    holds `CommitAct`, several gestures committed as one (engine.md §7.1): each is a `Commit` written over the slice
    as those before it leave it, at its `SegmentPlace` among the act's entries, and nothing reaches the batch until all of
    them are staged. What is staged is what a query is read through too, by the same value with fewer gestures. A label asks for the rows, the spent ids and the queued writings
    that begin as every id it derives does, each beginning once however many labels share it. `holds` holds the
    four requests of a hold (engine.md §7.3), a file each. `release` ends the hold of one entry of the active
    replica and answers whether it found it held. `release_all` and `release_due` end holds in every replica of
    the store, the second those whose deadline has come by the clock its host read; an entry is released by itself
    (`OutboxEntry::released`), with its deadline. `undo` takes a gesture of the active replica back while every
    entry of it is held: it plans an `Ending` over the gesture's entries and reads the queue again by what the
    ending names until it names nothing unread, puts back each device row its act journaled that still reads as
    the act left it, and settles the slot of each inverse request an ended entry was (`EndedSlots`).
    `lifecycle` holds the requests of a replica's life, a file for each. `engine_start` holds `EngineStart`, the
    engine's first call in a process, which takes no instance and no clock: the host's copy of the fork guard
    (`BackupCopy`), whether anybody is present, and of what its host minted one actor, one guard and the replica
    ids it gives out. It reads the store's record and every replica's, then every hold and, of a store that
    forked, every sent entry; names what it lacks of its host's minting, each kind once for each id; and writes
    the store's record first, nobody's replica at a first launch, every hold released, and of a store that forked
    each replica under a new id with what it had sent ready again. It answers the first instance, and names the
    entries of the active replica among those in its change, as every decision names what it moves there.
    A store another registry keyed it keys again first (`keying`, `Keying`), a slice in each turn: every confirmed row
    with the counts of its cursor, every entry and every device row is put under the keys this registry gives it, and
    each turn but the last answers the key it came to in `Next`, with which the host asks again.
    `sign_in` holds `SignIn`, the account, the products it holds records in and the answers (`SignInAnswer`, a
    choice and the `Counted` work it was made for): it waits while a question is unanswered, and else binds the
    account's own replica, nobody's or a new one, with what was added under the account's lineage. `sign_out` holds
    `SignOut` and its choice, which leaves a dormant replica or none, and `discard_unsent` the giving up of a dormant
    one. `lineage` holds the values they are made of: `OfferedWork`, all that nobody's replica offers a sign-in once
    its holds end, with the questions it makes; `SignedOutWork`, what a sign-in asks of one product;
    `UnsentWork`, what a sign-out asks; `PendingWork`, the device rows a product says hold work, by the hash of each;
    `Counted`, the names a question counts and an answer pins; `KeptNotices`, every notice of a replica, those that do
    not decode with them; and `Adoption`, what an account's replica takes of nobody's `AddedWork`, its entries with it.
    `begin_sign_in`
    remembers whose sign-in begins, or ends the pause of the account signed in, and `ask_sign_in` answers what a
    sign-in would ask and binds nothing.
    `cancel_sign_in` ends the wait of an account's sign-in, or owes the end of the session it was by. A sign-in and its
    cancel are by an account or by a session (`SignInAs`). `begin_sign_out`, `flush_sign_out` and `cancel_sign_out` hold
    the phases of a sign-out that a store of several instances keeps (`OpenSignOut`), which `SignOut` finishes for the
    `HolderName` that began it, and `clear_cleanup` ends what a finish left its host to clear (`CleanupOwed`).
    `hear_session` and `end_session` hold what a browser's store knows of its `Session`. `DeviceMeta` holds the rules
    of all of them, as methods over its own record: which ids a store lets go of, and when it finds itself cleared. `reidentify` gives the active replica a new id and sends
    again what it had sent, and `epoch_change` does so for a server that was restored, with every entry no answer of
    its epoch covers, every cursor at its start and the journal without what another epoch proved.
    Both go through `renewal`, `Renewal`, which gives the new id and says which entries go again. `sender` holds the
    sender's three requests (sync-client.md §3.7), a file each: `push`, `push_response`, which takes a 200's results in
    turns and everything else in one, and `hello`.
    `dismiss` holds `Dismiss`, the ids of notices, each once: it reads the replicas' metas and then every notice it
    names by its key, puts each one the active replica holds as dismissed, one dismissed already and one that
    does not decode not at all, and answers for each whether the replica holds it (engine.md D-17). It reads no
    binding and tells no event, and its change names the scope of each notice a read showed before it. Its
    `Dismissal` is what does so, and a commit asks it for the notices its gesture lets go of (engine.md §7.1), so
    both leave a notice the same.
  - `account_change`: one account change over the several stores of a host (engine.md §7.10), beside the calls and not
    one of them: it reads no store. `standing` holds `StoreStanding`, where one store stands, which the query of that
    name answers; `change` holds `AccountChange`, what a host asks of all its stores, with how far its `Question` has
    come; `step` holds `AccountStep`, what the host does next; and `stores` holds `AccountStores`, the host's order
    (`RememberedBy`, the seat, those beside it) whose `next_step` is the whole of the function. `answered_sign_out` holds
    `AnsweredSignOut`, the answer to a sign-out as a host keeps it past its process, with the change to go on with.
  - `sender`: what the sender's decisions are made of (engine.md §7.4 to §7.6). `numbering` holds `Sendable`, the part of
    the queue a push is made of, read by its beginning, and `Numbered`, what goes, or who outgrew a push. `server_answer`
    holds `ServerAnswer`, a status, a body and its clock readings, with what each means: an epoch, results
    (`PushResults`), a wait, a stop. What it lacks of the law's form is an answer nobody can read. `work` holds `Work`, the
    device as an answer changes it: entries acked, refused, sent again and folded, with the notices, the cursors and what
    became known of scopes, and one batch and one change at its end. `write_map` holds `WriteMap`, what a result's
    restamps, joins and births do to every later entry; `receipt` a command's receipt over several scopes; 
    `accepted_versions` the versions an answer proves; and `product_rows` `ProductRows`, the device rows as the products
    change them while results are applied, which asks each hook and holds its answer to what it was asked of. `limits` holds `Limits`, the bounds a vector may shrink, a
    commit's and a push's.
  - `followed`: what a replica holds of its server (engine.md §7.5, §7.7). `scopes` holds `Followed`, the cursors, rows,
    spent ids and known ends as the steps of one decision leave them: it receives the rows of a page, sweeps those no
    view reads, forgets a scope and writes all of it into the batch. `covering` holds `Covering`, the one place an
    entry ends as the server took it: the entries a cursor covers, a few a turn, those whose scope ended, and the
    births a joined scope's rows give. `Work::end_scope` is where a scope the server holds no more ends, and where the
    journal drops what it holds of it (step 4's J).
  - `puller`: `pull_answer` holds `PullAnswer`, the bytes of an answer walked once by the core's `JsonWalk`: every row
    is read and let go of, and what stays is where each stands, so that a turn reads the few it takes. `reconciled`
    holds `Reconciled`, the subscription set with what the replica lets go of outside it. `server_frame` holds
    `ServerFrame`, one message of the live socket; `arrivals` holds `Arrivals`, what rows, a digest and an end do
    whichever way they came, for `pullResponse` and `frame` alike; `governed` holds `Governed`, a tree by the record whose
    life says whether the server holds it.
  - `queries`: `typed_query` holds `TypedQuery`, a query with the type of its own answer, which every query is and
    `Query`, the closed list a call names one of, is too. Then one file for each query, as `decisions` has one for each request, which holds the query's own
    type, its arguments' reader and its answer over a `SliceReader`: `device` (`DeviceQuery`, every table asked at
    once), `view` (`ViewQuery`, a scope and drawn or stored) and `subscriptions` (`SubscriptionsQuery`, the
    instance). `Replica::read` names each and says in one place what an evaluation that lacked anything answers.
    `basis` holds `Basis`, what an answer was made from, in the parts a `StoreChange` names (`BasisPart`): a scope, a
    type or records there, a product's rows, the queue, the notices, whose the active replica is (`Binding`), whether all
    of a scope is here (`Arrival`), or the whole store with what the instance holds.
    Every query answers its own, and `Basis::is_touched_by` says whether the answer may differ after what a decision
    `Moved`: that is a `Decided` by its names alone, which a host may keep for longer than the turn.
    `kept_view` holds `KeptView`, what is drawn of a scope's part, kept by a host between the turns of its store. `after`
    takes in the records a decision's change names, `unread` is the question of those alone, and `with_read` puts
    their answer in place (`View::with_read`). It ends with the replica it was read of, and where so much has moved
    that the whole is read sooner. The web's host keeps none yet.
    Step 5's readers are what a product's function reads through (sync-client.md §3.6), and `Replica::read_through` asks any query
    over what a `CommitAct` with the gestures so far would leave:
    `records` (`RecordsQuery`, a `ScopePart`: each of its records the scope draws, in its three forms),
    `spent` (`SpentQuery`, the spent ids among names), `deviceRows` (`DeviceRowsQuery`, a product's rows by
    their keys or by one kind, `DeviceRowsPart`) and `recordId` (`RecordIdQuery`, the first id a type's recipe
    mints of the host's draws that its function was not given, its scope did not spend and under which it
    draws no record, a dead one included; it asks for more bytes as a commit does), `referring` (`ReferringQuery`, the
    records of a type a view shows that name a record in a field: a parent's children by the key of their
    parent, the holders of another reference from the type's rows), `room` (`RoomQuery`, a capped type's count
    in what is stored beside its cap, answered as a `Room`, which stands in the query's file with its
    canonical form, as each answer that is a value of its own does) and `lastPlace` (`LastPlaceQuery`, the last member of a list in what is
    stored). `view` takes one `type` in place of names. `unsentWrites` (`UnsentWritesQuery`, a scope and names) and
    `queuedCommands` (`QueuedCommandsQuery`, a scope) read the queue for a product's function: the first answers
    an `UnsentWrites`, the gestures whose unsent entries write a record named, of a replica nobody signed in to;
    the second a `QueuedCommands`, each `QueuedCommand` the scope's entries carry. Each answer holds its rule
    over a `Queue`, so the query only loads. `pendingRecords` (`PendingRecordsQuery`, a scope) names the records the
    queue still draws there and reads no row: `ViewPart::pending`, which `NamedRecords` takes its own from. `notices` (`NoticesQuery`, a product) is a step of the
    corpus and a product's read alike (engine.md §7.6): every body the active replica keeps as a notice, by its
    key, each through `Notice::decoded`. Its answer is a `Notices`, which holds the rule of what a product is
    told: those shown, in the order of their positions, and how many do not decode. `arguments` holds what several queries are asked of,
    each read once for all of them: `ScopeType`, a type with the scope a call names it in, `ScopeNames`, a
    scope with the names of records there, which `records` and `spent` take, and `ScopePart`, what a view is
    asked of: a scope whole, a `ScopeType` or a `ScopeNames`. A reader is held to the registry where it is
    made, once: its constructor takes the names and answers the `FrameFault` that says which argument it was,
    and its `decode` reads the JSON and calls it. So a host in Rust that makes a query and a call that names
    one are told alike of a type its scope does not hold, a kind or a key its product does not declare, a type
    whose ids are not minted, a type the registry does not cap and a field that names no record or orders no
    list. A fault both a decoder and a constructor answer is one constant of its query. `Query::decode` takes
    the registry for it, as `Request::decode` does. `anchorPlace` (`AnchorPlaceQuery`) answers the key a
    commit would give a record dropped below another, and `pulled` (`PulledQuery`) a `PulledScope`, how far a scope was
    pulled. Three questions only a host in Rust asks. `received` (`ReceivedQuery`, a `ScopePart`) is what a server gave of
    its records and draws none, so an entry that is only sent or answered does not move it, and `whole` (`WholeQuery`, a
    scope) is whether all of it is here, which asks nothing of what governs it: each stands on less than a view.
    `keptWork` (`KeptWorkQuery`) is whether an account that signed out left changes here, those nobody answered and those
    that were refused and nobody dismissed; no scope names them, so it stands on the whole store.
    `undoOffers` (`UndoOffersQuery`) answers a scope's
    gestures that can still be taken back. Every reader asks all it can name in one round, so it lacks in a view's
    three rounds at most, and names by the thousand are one selection of keys.
  - `views`: what `read` answers of a scope (engine.md §7.6). `view` holds `View`, `ViewRecord`, `ViewKind`,
    drawn or stored, and what a scope's views are folded from, `ViewSource`: the scope's confirmed rows and every
    entry of the queue that writes in it, of every type or of one (`ViewTypes`). `View::new` is the law's fold of
    a source and reads no store: the confirmed rows, joined in commit order with what each entry pending for the
    view draws there (`OutboxEntry::drawn`), by the core's own join. A pending text stands in place of the
    confirmed one, and a command's predicted serials over the record's own. A pending delta draws only what the
    registry declares of it (`RecordDelta::declared`), and one of a type it does not declare draws nothing; a
    confirmed row of such a type is listed as it came and never shown. A record is joined with the deltas of its
    own name alone, so the fold of a source of one type is what the whole view holds of that type, and it leaves
    out a delta of another, whose confirmed row was not read. `ViewSource::read` is the reading from a slice, in
    three levels: the replicas' metas, which name the active replica; the scope's cursor and the queue's writings
    for the scope; the rows of the cursor's row set and each writing's standing. For one type the rows are one
    range of keys, `KeySet::typed_rows`, which ends with the type's name whole, and in a product's scope the
    writings are those that draw a record of the type; one tree of many is asked for its own. A store of no active replica
    views nothing. `canonical` is the corpus's form: every record, each text plain and nothing of its place, and
    the name of each one the view shows. `named_records` holds `NamedRecords`, what the `records` query answers
    and a host in Rust reads by its type: the two views of the names asked, folded from one source, beside its
    `ReceivedRecords` (`received_records`): each record's confirmed row (`row`, with the server's order and times of
    it and each text's rev) and whether an entry of the queue still draws it in the scope (`is_pending`): one that
    only guards it or refers to it leaves it not pending. Those are the rows by the name of their record, since no
    view keeps a row's place, and `Records`, which a gesture is diffed against, keeps none. The `canonical` of
    `NamedRecords` is the door's form and the proof's.
    `candidates` holds `Candidates`, the records of one type a reader folds without the type's other rows: the
    confirmed rows a key of the reader's met (`ConfirmedBy`: none, or the last places of a list), with the
    records of the type the queue draws in the scope. A view holds a record otherwise than its row confirmed it
    only where an entry draws it, and the queue's index names every record an entry draws, so these are all the
    reader's answer can hold. The queue is
    asked by one range of its index, `KeySet::drawing_type`, and the records are read off the search keys the
    walk met (`OutboxEntry::met_drawing`), each with the scope it lives in: their rows are asked in the same
    round as each entry's other half, so a reader over candidates keeps a view's three rounds.
    A parent's children are read another way (`Candidates::read_children`), since a queue that was never sent may
    draw years of their type: the confirmed rows that name the parent and the entries that touch it name the
    children, and the entries that draw each of those are asked by its name, one round more.
    `StoredCount::new` is the count a cap is held against as a value of what was read, which `room` and a commit
    both read over candidates. A commit asks `StoredCount::read`, for a `CappedType`: the search keys of the same
    range name every record of the type an entry draws, and where even all of them leave the gesture room under
    the cap no entry is read. Only near its cap is a type counted right.
    `subscription_set` holds `SubscriptionSet`, the scopes a replica is subscribed to (engine.md §7.9), each once,
    in the order the reference builds them. `SubscriptionSet::new` is the law's set and reads no store: the
    replica's meta, the two views of the product scope its governing type lives in, what it knows of scopes, its
    queue, and what the instance's tabs hold open. `SubscriptionSet::read` is its reading from a slice: the
    replicas' metas; then what the active replica knows of scopes and, for a bound one alone, what is queued for its
    governing records, one `ViewSource` of that product scope for the governing type alone, from which both views are
    folded, and the scopes the queue writes, off its search keys. The entries of a scope only a prediction follows are
    read last. The product scope and the queue may hold far more than that, and none of the rest is read. A signed-out replica's queue only grows and nothing of it is followed, so its set never loads it.
    Nothing keeps a set between two readings.
    A view holds a part of its scope, `ViewPart`: all of it, one type, the records whose ids begin with one of
    the texts said under their type's name, or the records named, so a scope of thousands is not loaded for a
    few. `Records` is what a gesture is diffed against, one reading of a scope three ways: as drawn, as stored
    and as its rows confirmed it. `list` holds `ListDrop`, a record dropped into a list of its scope below a
    record or at the top, whose neighbours are read from the store by their places and never the list.
    `count` holds `StoredCount`, how many records of a capped type a scope shows in what is stored: the cursor's
    count set right by what is queued. `undo_offers` holds `UndoOffers`, the gestures of a scope every entry of
    which is held, in commit order, each with the deadline of its first entry and the records it drew there.
  - `queue`: a replica's queue as a value. `value` holds `Queue`, the entries one decision or one reading loaded,
    in commit order: a view folds from it and not from the slice. `dependents` holds `Dependents`, what later
    entries are held to once entries go (engine.md §7.3): each record those created, each scope such a record
    governs and each life they wrote, as the search keys the entries that touch, write or draw it are found by. Its `Fold` says
    how: as what was taken back, or as what is replaced, where a later entry also loses its guards on records
    that went. `ending` holds `Ending`, what a decision ends of the queue, planned before anything is written and
    handed to every reading of the queue, `Queue::read` among them, which takes the ending of nothing where a
    decision ends none: the entries it ends itself, the silent fold of what depends on them, what is left
    changed, the records no longer drawn as they were and the inverse requests a slot of which ended. An entry is
    ended by itself, as the intent machine allows the event from its state (`OutboxEntry::ended`, an
    `EndedEntry`). `ended_gestures` holds `EndedGestures`, the gestures a commit ends itself: those its retire
    ends, each read whole before it is judged, and those its supersede names, each held to
    `OutboxEntry::is_unsent`.
  - `gestures`: a gesture before it is entries. `gesture` holds `Gesture`, the changes of one scope with its
    guards, device rows and options, first of `SaidChange`s as its request said them, read by the registry alone,
    then of `Change`s once its commit chose each id and place. `act` holds `Act`, the gestures of one act with its hold,
    its id and the ids its product was given. `ids` holds `TakenIds`, the ids a create may not
    take. `command` holds `Command`, what a gesture asks the server to run, with each `Prediction` the device draws until
    it is answered, those in other scopes grouped as `Projection`s. `diff` holds `Diff`, what the gesture writes at its stamp: one delta for each record, the guards, the
    text each edit was edited from, the growth of each capped type, and the law's grouping into intents.
  - `hooks`: `questions` holds what a decision asks a product of its device rows (sync-client.md §3.6): `Hook`, a
    closed list; `Hooks`, which products registered each and the kinds of row it reads, held by the `Replica`;
    `Question` and `HookAnswer`, by product; `HookAnswers`, those a call carries so far; and `AskedHooks`, through which
    a decision takes an answer or stops to ask. `answered_push` holds what a product hears of a push and says of it:
    `HeardResults` and `ResultEdits`, `RenamedRecord` and `KeptRow`, and `LandedRows`. `ProductHooks` is the trait of a host written in Rust. A decision never
    calls a product.
  - `journal`: `value` holds `Journal`, a replica's Undo records as one decision loaded them whole, the acts, the
    inverse requests and the cancellations, and what of them it keeps no longer once a request settled. It is
    what a product's stack still holds, so it is small, and it is read by a decision that settles a request, one
    that moves or discards a replica's work, and one that enters another epoch, and by no other. `ended_slots` holds `EndedSlots`, the slots of inverse requests that entries a decision ended
    were: each settles with its outcome, a request whose last slot settled closes, and only then is the journal
    read whole and what it keeps no longer deleted. An `undo` and a commit that ends entries write the same.
  - `identity` holds the ids a host has minted for it, a closed list in `IdKind`: a replica id, an actor, a fork
    guard and a gesture id. `IdKind::mint` makes one from random bytes and answers it as `Minted`, of its own
    type, an actor as the instance's `EngineActor`. A symbol takes a byte by rejection, so each is as likely as another and a byte below its alphabet's
    length is its own symbol, which is what the corpus's draws are. A record's id is none of these: its type says
    how it is minted.
  - `door` holds the calls as bytes, for a host in another language (sync-client.md §7.2). `Frames` is a list of
    byte strings in one: each frame behind its length, eight bytes, the greatest first; `frames` reads them and
    takes nothing by a number it read. `Door` is opened on a registry's bytes and keeps nothing between two calls:
    `decide` and `read` each take a call's frames and answer an outcome's, always, and so does `mint`, which asks
    for no door: the kind by its name and the random bytes as a frame. Frame 0 is JSON and names every
    other frame once by its index: a call's is read strictly, an outcome's is canonical. A key, a bound and a body
    are each a frame a host hands on unread, and a body is not decoded at the door. A `Lacks` gives each selection
    as the key set a store is asked for and as a frame only this library reads, which comes back with what the
    store found, so a host that drops an answer is asked for it again. Frames the door cannot read are answered
    `unreadable`, with the frame's index and the `FrameFault`'s word, and nothing is evaluated: a record that came
    back with a selection which could not have found it there among them, as `stray` at the frame of the key it
    was met at, which under a range of search keys is the search key each record found comes with.
    `Door::stores` answers what a host makes its stores from before its first call, the layout's version and each
    table's name, from `Replica::layout` and `Replica::tables`. `Frames` printed by `Debug` say how long each
    frame is and nothing a frame holds.
  - `store`: the port's own words. `key` holds `Handle`, the store's name for a replica, `Table`, named as the law
    names its records, `Key` and its `KeyPart`s, `RowSet`, one generation of a scope's confirmed rows, `SearchKey`,
    every way a body is looked for besides its key, and `Range`. An entry of the queue is looked for by each record it
    touches, by one of two: `SearchKey::drawn` where a delta of its own names the record, and `SearchKey::referred`
    where it only guards it, refers to it or binds it. A view asks the first alone; whoever must hold an entry to a
    record asks both (`KeySet::touching`). The word of a drawn record is `touched`, which once found both: an entry
    from then is met among those that draw a record it only refers to, and is passed over there. A key is its bytes (sync-client.md §6.1): `Key::bytes`
    and `Key::read`, `SearchKey::bytes`, which begins with its record's table, `SearchKey::read`, which takes back
    what a table's index hands over with a record it met and refuses another table's, and a range's `lower` and
    `upper`, between which its keys' bytes lie; the order of the bytes is the order of the parts. `Table::key_parts` says
    what stands in each place of a table's keys, a `PartKind`, in one exhaustive `match`, and `Key::judge` holds a
    key to it: each part of its kind, and none after the last. `body` holds `Body`, a key
    with the bytes stored under it, printed by `Debug` as its key and its size, which `canonical` judges where a
    reading keeps them as they are, and `Members`,
    which reads one strictly: a member its type does not name makes it a body that does not
    decode (engine.md §2.5). `Members::open` passes such a member over, for what engine.md §7.8's Downgrades let a
    newer build add to: a projection and the levels of an Undo record here, as `clock` reads a clock reading and
    an offset sample; the member is not kept, so it goes when its record is next put. `selection` holds `KeySet`, the records a decision names: keys,
    a range of keys or a range of search keys. Keys named are a `BTreeSet`, so none is named twice and asking after
    one costs the logarithm of their number. A delete takes a key set, whole. `Selection` is what a read asks: a
    key set walked in a `Direction` up to a limit, which a delete has no way to write: one that stopped at a limit
    would take another record once a batch dropped an earlier put. A limit counts what the walk meets: each record
    once, and under a range of search keys a record at each search key it holds there. `slice` holds what one transaction loaded (`Slice` of
    `Answered`, with each body it found by its key, to which `with` adds a round's answers; it keeps the answers of
    each key set and the answers of a range of keys by their table, so a selection or a key is asked of the answers
    that can tell and a run's cost does not grow with the square of what it loaded) and `SliceReader`,
    which tells a body from a key known absent from one not loaded, and keeps every selection a run lacked so that
    one load brings them all: `select_all` asks a whole level before it says that any of it is lacking, and the
    keys lacked by name leave as one selection, last, however many they are. An answer
    that stopped at its limit says nothing past its last body, and one with a limit of nothing says nothing.
    `Slice::after` is the slice as writes staged over it leave it: each answer keeps how far it reached, whatever the
    writes put into it or take from it, so a walk that lost records says it stopped where it stopped.
    An answer has two ways in, and each fails with `AnswerError` on a record its selection could not have found.
    `Answered::new` takes what keys named or a range of keys found, each record once: a key that `KeySet::holds`
    denies, under a range of keys a key that `Selection::walks` denies, since it does not follow the one before it
    in the walk's direction, a key a second time, or a record past the limit. `Answered::met` takes what a walk
    over a range of search keys met, a list of `Met`, each a body with the search key it stands at there, so a
    record of two search keys in the range is there twice and a limit counts both, as an index counts by itself
    (sync-client.md §6.1): an entry that `KeySet::meets` denies, since the range does not hold its search key or
    its record is another table's, one that `Selection::walks_at` denies, since it does not follow the entry
    before it by search key and then by key, or one past the limit. An answer keeps the bodies, one for each
    entry, and not the search keys, which nothing reads after they were held. So two answers that changed places,
    or a walk handed back against its direction, are no answer under any selection, for a host in Rust as at the
    door. A walk of one record answered from its range's other end is not told by a key: there a store's mistake
    can read as a row that is absent, and its port's proof holds a host to it (sync-client.md §9.6).
    `entity` holds what a store keeps of an entity and the one way back: `StoredRecord`, a body with its search
    keys; `Stored`, every record a store holds of an entity as it now is; and `Entity`, whose provided `read` takes
    the body under an entity's key with the others where it is stored under two, holds each key to its table,
    decodes, and holds the keys read against `keys`, the keys the decoded entity is written under, which costs no
    body its encoding. A `decode` takes a
    `Bodies`, which only `read` makes, so no entity is read from a body alone and a new one cannot be. A key its
    table does not write, or one that names another record than its body, is a `KeyError`, the one fault that
    ends a reading.
    `batch` holds `StoreWrite` and `Batch`, a decision's writes in the
    order they were made, each key put once where its last put stands: a put after a delete of its range stands
    after it. A batch has one way out, `into_writes`, which takes the slice the decision read and leaves out a put
    of a body the slice holds under the same key, unless a delete before it may take the record
    (`KeySet::may_find`). It takes the slice by value: a slice tells of the store before these writes, so it serves
    one batch. So no entity says that it need not be put, and a batch over no slice writes everything, which is how
    a store keyed for another registry is put again (sync-client.md §6.1). `Batch` is the crate's own: `decide` makes
    one and takes its way out, and a host is handed `StoreWrite`s. Only an entity makes a `StoredRecord`.
  - `model`: one file per record of engine.md §2.5, each with one codec, its getters, `impl Entity` and `impl Stored`:
    `device_meta` (whose body holds, beside the law's record, the registry version the store's keys were made for),
    `replica_meta` (with the replica machine of §8.2, matched over every event and state, and `ReplicaState`, which
    holds the account of a bound or a dormant replica in itself), `confirmed_row` (a row of
    a type the registry does not declare is kept and hashed as it came, shown by no view and found by no place),
    `cursor_rec` (with `Tally`, a row set's digest and capped counts, which one method moves), `scope_records`
    (`SpentId`, `KnownScope`), `outbox_entry` (`is_unsent` is the law's condition for what a supersede takes, held or ready
    under no number, asked by what reads the queue for one and by what replaces it; two bodies, its standing and its writing, both given to a batch
    always, the intent machine of §8.1, and `drawn`, what it draws in a scope while it is pending: with scoped
    predictions each projection no cursor covers yet, and before its own scope's what it wrote, at the versions
    its receipt accepted), `intent` (`Intent`, `RecordDelta`, `Guard`, `Cmd`, `ScopedPrediction`:
    each is read by the wire's shape and kept as it came, so a type, a field, a rank or a command that another
    registry wrote is pushed as it was committed (engine.md §7.6), and a delta and a command are decoded in their
    scope, so each knows the records it names or refers to, every one in the scope it lives in, as far as the
    registry declares them), `references` (E-8's one traversal over a holder as the wire carries it: a
    `Traversal` of a type's or a command's leaves answers each `Reference`, a record's name with its role and the
    scope D-10 gives it, and the holder as a `RecordMap` renames it, ids of global types first and then the ids one
    scope owns; `RecordName` stands here too), `notice` (the law's form beside the position its store keeps for it; a
    form its type does not read hides only itself, engine.md §7.6, so it is a notice still, kept as it came; its
    id is its form's, which its key is held to; a scope of no product the registry declares is such a form;
    `Notice::decoded` is what a read or a dismissal meets under a key, none where it is hidden or its bytes do
    not parse, `is_shown_to` and `dismissed` are a product's read of it and its dismissal, and
    `undismissed_content` is what folded into it since, by a count its store keeps beside the position. A
    `ReadNotice` is the notice as someone read it: a dismissal that names it so takes no more than was read) and
    `device_row` (a product's row under its key, with its kind: the name the registry declares its key's pattern
    under, which its search key is made of, `SearchKey::kind`, so the rows of one kind are one range,
    `KeySet::device_rows`; a row under a key no pattern takes carries none). An entry's local id is its intent's gesture id and an index (engine.md §2.5): one that names
    another gesture is an entry its type does not read in the law's form, and a key that does not name its body's
    record in a store.
    The Undo tables are `reversible_act` (an act, its source entries and their preimages, written values and
    attempts), `inverse_request` (a request, its slots with their `SlotRecipe` and `SlotOutcome`s, and its
    `InverseResult`, read as the engine API answers it) and `cancellation_receipt` (with its `RedoUnit`s). `undo`
    holds the shapes they share: `Target`, `RecordAddress`, `KeptRecord`, `Values`, `VersionReference`,
    `UndoRecipe` with its `RecipeTarget`s and `JournaledRow`; a source entry's `WrittenValue` stands beside the
    `Preimage` it answers. A level engine.md §7.8 lets a newer build add to is read open, and a shape the
    wire or the engine API carries strictly. Each is found by every gesture id it took, and an act by each record
    a preimage of it read, in that record's scope.
    `unread` holds `Unread`: a body its type does not read with the fault that says why, never guessed at,
    repaired or deleted alone (engine.md §2.5), which a put writes again as the bytes it was stored as. It is
    kept as canonical text, but a notice, which is kept whatever its bytes are: one whose bytes do not parse
    hides itself alone, so it ends no reading and has no place in the canonical device.
    `unread_scopes` holds `UnreadScopes`, the scopes of which a slice brought a body that does not read and the server
    gives again, with the tables they were met in: what `Forgets` says and `forget` lets go of.
    `replica_tables` holds `ReplicaTables`, one replica's records with its unread bodies in one list beside them,
    and `device` holds `Device`, a whole local database in the corpus's canonical form: it is read from that form,
    seeds a store through the batch of a `seedDevice` and is read back from its records, each through
    `Entity::read`, in one exhaustive `match` over the tables. `Device::entities` is all it holds, each as what
    stores it: `decode` holds that list to its keys, so two records under one key are `DeviceError::NamedTwice`
    whichever tables they are of, and a seed puts the same list, so none is put that was not held. Neither reading
    refuses a record its type does not read, which `Unread::kept` keeps; a key its table does not write, or one
    that names another record than its body, is the one fault that ends it.
    `unread_tables` names each such body's table as the law does: a row's is `Staging` where its scope's cursor
    record names its row set as a boot's staging (`CursorRec::rows_table`). The proof and a host's suite use
    `Device`; no person's path does.
    This `Intent` is not `sync_server`'s: the server's is one admission's input, checked and never stored, and the
    replica's is what a gesture wrote, kept under a local id until its answer as the bytes it was read from.
  - `clock`: the server offset's samples and a clock reading's jump (engine.md §10.4).
  - `rounds`: `Rounds`, which bounds the loop every host runs for a call (sync-client.md §3.5), over a selection in
    whichever form its host holds one: a `Lacks` that names nothing its transaction was not asked for before ends it
    as `NothingNew`, whether the replica asked again or the host loaded nothing, and so does one that names ids a
    second time. It counts the rounds besides.
  - `errors`: `KeyError`, `KeyBytesError`, `BodyError` with its `BodyFault`, `DeviceError`, `Refusal`, why a
    request is turned away with nothing written, `AnswerError`, the record a store handed back that its
    selection could not have found, `EntropyError`, random bytes that ran out before an id was whole,
    `NothingNew`, a `Lacks` that names nothing new, and the door's `RegistryBytesError` and `FrameError` with
    its `FrameFault`. Each prints for a host's log: a table, a place by its position and this library's words,
    and no text it was handed (sync-client.md §9.8). A `DeviceError` holds places only, so a device's own texts
    are not in it to print.
- **`sync_replica_sqlite`** hosts `sync_replica` over one SQLite file, for a phone, and keeps the phone's own entries
  in another. It names no product, decides nothing, reads no clock, and lets no type of `rusqlite` out:
  - `file`: `DatabaseFile` (its own), a file of ours by its path, and the ways to open it. `open_writer`, the
    first, makes it where it is not there or holds nothing, whole or not at all, and `reopen_writer` and
    `open_reader` never do. Whose a file is stands in its header, `application_id` and the layout in
    `user_version`, and is read before anything is set: a file of another program, kind or layout is left byte for
    byte as it was, and so is its log. Each connection leaves the log where it is as it closes, until a `Writer`
    takes that back. Each connection is set by one list of settings, each read back, since SQLite answers a word it
    does not take without an error. `FileKind` is what tells one kind from another: its letters, its layout and
    its tables. `StoreFile` is a product's store.
  - `connections`: `Writer`, the one connection that writes. It is there only once the log is known to be on the
    disk: `new` writes the log's bytes over themselves and syncs them, and from then on SQLite may move the log into
    the file, until a commit ends unsettled (sync-client.md §5.4). Its `turn` takes the store's one write as it begins
    and its `empty_log` moves the log into the file and leaves it empty, for a host that has just removed what
    must not stay; and `Reader`, one query over one state of the store, whatever is written meanwhile.
  - `turn`: `Turn`, one transaction and the replica asked inside it. `read` answers a query. Behind it stands one way
    for all queries, which a phone's library therefore holds once: `Question`, a query with its last answer, is all
    the way knows of any of them. `decide` ends the turn: it evaluates again over what each `Lacks` names, with the
    ids and the random bytes it asks for minted and drawn in the same turn, applies the writes, commits, and answers
    only then, so an instance is adopted by its host after the store holds what it stands for. A turn that ends any
    other way leaves the store as it found it, but for a commit that failed otherwise than for want of room, which
    says that it does not know. The `Rounds` are its host's, which can tell of a call that took too many.
  - `function`: what a product's code runs through. `ReadingFunction`, `WritingFunction` and `ActingFunction` are the kinds, each a
    named type of the product's. A `LentStore` answers either's questions and keeps the first that failed; a
    `WritingDesk` lends the second the head and ids beside it. `Drafted` is what a writing function made, `Written`
    what came of it, and a `WritePlan` the binding and the moment its gate and its commit are both held to.
    An `ActingFunction` writes several gestures as one act: its `ActingDesk` stages each, and the `LentStore` it lends
    answers through those staged (`ActSoFar`, which keeps the act, its bytes and what was loaded for it). `Acted` is what
    came of it, written or refused.
    `LentStore::drawn` answers what is drawn of a scope's part from the views the engine keeps, and `is_whole` and
    `has_caught_up` whether all of the scope is here, which its rows do not tell.
  - `kept_views` (its own): `KeptViews`, the four views an engine was asked for last, each at the turn of the file it
    stands at. A reading is handed one of its own turn alone, and a turn that is settled tells each what it moved; one
    that did not hear of the turn before is let go.
  - `lane` (its own): `Lane`, the one way to a file from any thread. A call that may write takes the one writer out of
    its lock and puts it back once it has ended, so turns come one at a time, and one that panics closes its
    connection as it unwinds and leaves the lock poisoned, which is how the next call knows. A reading takes a
    connection no other reading uses and waits for no turn. `Standing` is what one call leaves for the next: whether
    the last turn panicked, and what stopped the lane. A turn that stops it closes every connection before it answers,
    so the next opening reads the file as the first after a death would.
  - `engine`: `Engine`, the one engine that runs over a store: a lane to its file, the replica, and the instance,
    which only a turn changes, once it has committed. `new` runs the engine's start in the first of its turns. Its
    caller says whether anybody is present and hands it the fork guard's copy, and gets back, beside the engine,
    what the start decided, with the guard to keep a copy of.
  - `keyed_table`: `KeyedTable`, the entries of a phone that belong to no product, through a lane of their own. An
    `Entry` is a value under a key, both bytes. An `EntryWrite` puts one, adds one whose key must be free, or deletes.
  - `watch`: `Observed`, an answer with the `Watch` over it, a `Basis` and the `Revision` of the last turn it surely
    saw; and `Settled`, what a turn decided with the turn's own `Revision`. A host that keeps what each turn `Moved` tells
    from the two whether an answer is old, and `Engine::revision` how many turns there were.
  - `asked`: `AskedRequest` and `AskedQuery`, the requests and the queries a product makes, and `SaidWord`, what
    the host of the network says to `Engine::hear`, all without the instance, which is the engine's to give. `hear`
    reads no store and takes its turn in the lane like any other, since it changes the instance.
  - `entropy`: `Entropy`, where the random bytes of its ids come from, and `SystemEntropy`, the system's.
  - `port` (its own): `StorePort`, the store port over a transaction. A whole load reads a record its walks meet once,
    and every meeting shares its body. A body stands in `body` under the bytes of its
    key and a number, and `search` holds each of its search keys beside that number, so a key's index and a search
    key's entry hold no body. A range of search keys is walked by search key and then by key, over the keys alone,
    and each body the walk stops at is read after it: a photo that is not asked for is not read, not even to be
    sorted. A record written again changes the search keys that changed. `FileTurn` is how many turns have written to
    the file, which `body` holds under a byte no table is numbered by and the transaction of each turn raises.
  - `errors`: `FileFault`, `OpenError`, `TurnError` and `WriteError` say how a call ended, and `Ending` (its own) which
    of those ends stop the calls after it. `CallError` is what a caller hears: its file did not open; its call failed so
    and nothing was written; its commit is unsettled, so that only the file, opened again, tells whether it was
    written; or an earlier call met the `Stop`. Of SQLite's own report a fault keeps the code and none of the message,
    which may quote what it stumbled over.

  `sqlite.toml` holds the flags SQLite is compiled with, in one place: the cargo configuration of each workspace that
  builds the crate includes it, a build without them stops, and a test holds the options SQLite then says it was built
  with. Its unit tests put random writes of every record the corpus holds into a file and into the proof's
  `MemoryStore`, and compare random selections of both after each batch; point every page a photo spills into past the
  file's end, and find its neighbours; search the bytes of the file and of its log for words and a photo that were
  removed; end a turn on a full disk and in its commit; and kill a process at each statement of a turn and of a write
  of entries, which `killing` runs, and around each commit of a phone that sends (`cut_sending`) and of one that pulls (`cut_pulling`). They fail the calls that write the store, its log and the log's index and that
  sync the log, in processes that `failing` starts with `failing_calls.c` before the system's own calls, and hold what
  a call was told to what stands after a death and after a cut of the power. They hold a turn open beside readings,
  let turns and readings panic, and damage files; run an engine through a commit that fails and a corrupt store; and
  have two threads write beside one that reads, and two that append entries beside one that takes them. Its `corpus`
  tests hold `SqliteHost`, a host of the proof's runner over a file: every claimed step vector passes through it, and
  over every device of the three corpora each scope opened and each query answers as over the store in memory, in as
  many rounds. A store that an earlier build wrote lies in `tests/fixtures`, whose README says which and how; a test reads
  it and writes on, so that a change of SQLite's version or flags is held to what phones already have.
- **`sync_probe`** (test-only) binds the probe product: its registry, its `ProbeCommand`s, and its
  storage trait `ProbeTables` (`receipts`, `copies`, `branches`, `findings`) in `tables`, which `memory`
  implements for the memory store's `MemoryProductStorage` over `MemoryProbeTables`, the probe's part of the
  codec, its books named by `ProbeBook`, and `postgres` for `PgProductStorage` over `PgProbeTables`, in the
  `probe` schema its own `MIGRATOR` creates. `rules` and `projection` each hold one port's
  implementation, and `commands` one file per command behind `dispatch`'s `ProbeCommands`;
  `unbranch` is its one inverse, behind `ProbeInverses`: it asks its evidence for the board and the
  tree the branch made, skips while its caller's overlay of that tree has moved, and writes the parent's
  title back where the evidence still owns it. `projection`
  keeps the probe's one read model, the `Finding` a command finds an alive record by: an open run by
  when it started, a board by the step that owns it, a tag by its label. An admission's changes and a
  seeded state's rows project it alike, so the corpus's state JSON does not carry it, and its migration
  `0002_findings.sql` refuses a store that already holds rows.
  `binding`'s test runs an admission's port calls over the memory store in a future that must be
  `Send`.
- **`sync_conformance`** (test-only) holds the corpus ledger and its runners. The ledger gives every
  corpus file one standing (sync-server.md §12.1):
  - claimed by a runner of this crate, whatever the file's role: `fracindex/` is a client's, and the core holds its
    rule;
  - pending, for a client-role file no runner of this crate runs yet: `Ledger::pending` lists them with their
    vectors, and a test holds the figure, so a claim changes it in the same change (sync-client.md §9.1);
  - product, for a product's server rules, which that product's own server runs, never the library
    (S-2).

  `corpus` reads each file once into a `Document` (vectors, constants, or a `.jsonl` script).
  `names` holds `CorpusPath` and `EntryName`, the name of a file's entry: a vector, or a constant of
  `constants.json`. `probe` loads the probe registry the identity, join and digest vectors name.
  `roles` reads the README's role table. `runner` holds the runners and their runs,
  each of which judges its own answers: a `Runner` needs no store, a `StoreRunner` serves states held in
  one. `ledger` holds the standings, reconciles them with the files and roles, and serves over a store
  every file that holds server states. `findings` holds `Finding`, `families` holds one runner per claimed
  family, and `errors` holds `CorpusError`.

  `replica` holds the proof's side of the client half: `memory_store`'s `MemoryStore` is the store port in
  memory, which answers a range of search keys as an index does, each entry by search key and then key with a
  limit that counts entries, and applies a decision's writes in their order; `MemoryStore::holding` is a store
  as a test finds it, for a case that asks its keys and makes no decision. `memory_host`'s `MemoryHost` is the
  host: one store and the loop of sync-client.md §3.5 over the library's own calls. It evaluates a decision
  again over what each `Lacks` names and applies its writes whole or not at all, reads by the same loop, and
  keeps the most rounds each kind of request took. `byte_store`'s `ByteStore` is the store port as a host of the
  door keeps it: a table for each name, ordered by the bytes of its keys, which builds and reads no key, and
  whose `load` gives each `ByteMet`, a record with the bytes of the search key it was met at under a range of
  those. `door_host` holds the host of the door, as the web's will be: `DoorCall` packs a call and each round's
  answers, `DoorOutcome` reads frame 0 and nothing else, and `DoorHost` runs the same loop over a `ByteStore`.
  `probe_hooks` holds `ProbeHooks`, the probe's answers to a decision's questions, with which each host of the proof
  answers where its replica registered them, and `tabled_hooks` holds `TabledHooks`, which answers a push as the
  tables of a vector say.
  `several_stores` holds `SeveralStores`, a host of several stores for the proof of an account change: it takes the steps
  `AccountStores` names over a `StepHost` each, may die before any turn, keeps the note of a sign-out (`SignOutNote`) where its host does, and lets a gesture come between two. The vectors of
  `ACCOUNT_CHANGES`, beside the golden corpus, are the `account_change` family's and the client-step runner's.
  `client_steps` holds the frame of the client-step runner. `StepCall` is its table: one call by the name the
  replica knows it by, with the arguments of the corpus's step of that name and whether its host hands it the
  instance, written once for every host. Its port `StepHost` is two transports and knows no call by its name:
  `request`, decided in one transaction, and `query`, answered in one read transaction; and `changes`, what its
  decisions moved, in order. `MemoryHost` reads a call through `Request::decode` or
  `Query::decode` and hands it the instance as a value; `DoorHost` sends its name and arguments as frame 0 and
  the instance as the frame the door last answered. `StepHosts` opens a host for each vector, which `Replica`
  and `Door` implement here, and `StepRunner` seeds each vector's device and runs the steps built so far; a
  vector with another step waits by name in `waiting_steps.json`. It holds every step to its change: `shown`'s
  `Shown` is what the active replica shows whoever observes it, read through the queries before and after the
  step, and a record, a device row, an entry or a notice that moved unnamed fails the vector as
  `CorpusError::ChangeUnnamed`. The `replica` tests hold the other half, `bases`: every query is asked before each step
  and after it, and one whose answer moved must have been touched by the step. The entries a vector's steps ended are those its changes named ended. `Ledger::step` runs every claimed vector through the hosts it is
  handed and answers what each file's run found: a claim claims every kind of host, one of another crate's too,
  so a host with a store of its own is proven beside that store and no server's tests build it. The `replica` tests
  need no database: every device of the three corpora is seeded through `decide`, in one round, read back through
  `read` and compared with the corpus's form, every body is put again as the same bytes under the same search keys,
  a device read back and seeded into a second store leaves the same records, and each question of sync-client.md
  §6.1 is asked through the keys and by a walk of the raw device, which for the queue is the law's walk of an
  entry's deltas, predictions and bound targets. Through the door, every device leaves in a store of bytes the
  records the calls themselves leave and reads back the same; over the corpora's keys the order of the bytes is
  the order of the keys, and a range's bounds find what its parts find, where what a store of bytes met under a
  range of search keys is read as the door reads it and is the answer the store of parts gives; each of the 663 step vectors' devices is
  seeded and read back by a host of each kind; a call cut at any byte or with a bit flipped is answered; two
  answers that changed places between their selections, and a range handed back against its walk, are
  `unreadable` at the first key that strayed; a record under a key its table does not write is `corrupt`
  whatever its body says; and each body of the corpora's devices under the next key of its table is counted by
  table and outcome, `corrupt` wherever the body names its record. The ledger's `view` family runs
  `view/drawn.json` and `view/stored.json` through the calls, each vector's replica seeded as the one replica of
  a device, and counts a cap from the records the stored view shows; `views` then holds the door to the calls
  over every scope a device of the corpora names, drawn and stored, a store that does not decode included, and a
  view to its three rounds. `readers` holds step 5's readers to what the corpora's devices hold, through the calls
  and through the door, since no vector asks one: the records named and those of a type to the scope's whole
  views and the raw device's rows, the spent ids and the device rows, by key and by kind, to the active
  replica's own; and by hand each reader's rounds with what each loads, 5,000 names in the same three rounds, an
  id that is taken by each of the things that take one, and the arguments each refuses; and the records that
  name one, a type's room and a list's last member to what the whole views show, with the rounds of each, a
  parent's other children and a list's beginning left unloaded, and a list's end that the queue moved, deleted
  or took whole.
  Where the corpora are thin a case stands by itself: every pulled scope staged whole, for the counts a staging set
  keeps; every table walked to each limit from both ends, where a stored key the walk did not reach is not loaded
  and never absent; an entry that wrote two cards of one list, met at both places, where a limit of two is that
  entry twice and says that the list goes on; a command bound to another id than it was called with, found by both.
  The ledger's `references` family runs `refs/traversal.json` through the traversal and the map themselves, and
  `keys` holds an entry that writes each of its holders to exactly the law's references, scope, type and id.

  `scratch_folder` holds `ScratchFolder`, a folder of one test's files that goes when the test ends, and
  `scratch_database` holds `ScratchDatabase`, an empty database beside the one a variable names, for one test or
  one scenario: `lend` drops it once the test has passed or panicked. The library's are `sync_pg_test_*` beside
  `SYNC_TEST_DATABASE_URL`'s, `sync_postgres`'s own tests' among them; a product's tests name their own variable.

  `stores` holds the one seam between a family and a store, `CorpusStore`: seed a state whole, read back
  the state held, and say how many statements were sent. `InMemory` is the memory store; `postgres` holds
  `InPostgres`, one database emptied for each state, whose engine runs on one connection through a
  `relay` while the seeding and the dump go past it. It seeds each dump again and compares every column
  of every table its catalog names with what the engine left, but the times no state tells, a replica's
  `last_seen` and a revision's `archived_at`, and a scope's clock floor: it keeps the
  server stamps of rows overwritten since, which no dump holds, so it only has to stay at or above the
  server stamps the scope's rows hold. `Relay` reads the protocol between the two: it counts
  statements and trips, and breaks the k-th statement as told (`Break`), failing it with an SQLSTATE,
  ending its session, or running it and losing its answer. `budgets` reads and writes `budgets.json`.
  The corpus README's role table is input: client holds exactly the client-role files, and the other
  standings hold only all-role and server-role files. A family only answers; its run compares each
  answer with the file's `expect` by JCS. The test fails on a corpus file with no standing, a standing
  for a file that is gone, a file the role table gives no single role, a standing outside its file's
  role, and a claimed entry that is unanswered, answered twice or answered differently. Claimed:
  `constants.json`, `jcs/`, `stamp/`, `hlc/tick.json`, `hlc/observe.json`, `derive/`, `registry/`,
  `identity/seeded.json`, `join/`, `digest/`, `text/`, `envelope/`,
  `admit/`, `pull/serve.json` and `pull/hello.json` (the `pull`
  and `envelope` families run the actions over a store, a served account sent as a live
  session's bearer token and an unresolved credential as a token no session holds), `admit/requests.json` (the
  `requests` family runs each vector's calls over one store), `push/serve.json`, `live/`, and the server
  role of `protocol/`. `push`, `pull` and `protocol` send a `SentRequest` to one `ProbeServer`, an engine started over the state, whose every
  request finds what the last one left in the store; a script's lines are answered in order, every
  response, canonical as sent, and the state it ends in whole. The engine publishes into a live hub
  (`RecordedHub`), where a `LiveDevice` follows what a client would: a script's device every scope it pulls,
  each frame compared whole in its order, a frame lost on the way only where a later one of its scope
  comes, and none left over at the end; a `live/` vector the scope it names, through the tree's delete
  admitted over the state before it. A pull whose vector expects no state leaves
  the one it found. Where a vector or a line crashes, fails or faults a commit, a
  `CutStore` ends it there, and a push's work bound, which the corpus counts in admissions, is spent by the
  `CutStore` moving the clock the engine reads. Each family builds its engine as a `CorpusEngine` over the
  `CorpusStore` it is given. The `admit` family runs a vector's admissions, shrinks `Bounds` where the vector does, and
  adds the vector's `effectPlan` to the probe's own rules and commands (`effect_plan`). An inverse has no
  detail of its own to plan, so the vector that plans one without outcomes is answered by the fixture as
  the technical fault it is. Its tests also
  load each product's registry in `packages/api-contract` and measure its widest hello.
  The `state` family finds every server state the corpus writes (a vector's `input.state` and
  `expect.state`, a script's `server` and `state`), and the corpus test seeds each into either store and
  dumps it back, to equal it by JCS. It stands beside the ledger and changes no standing. A product's
  `PgSection` moves its own section into PostgreSQL and back.
  The `corpus` tests hold every file to its standing, serve the served ones over both stores, count what
  PostgreSQL is sent against `budgets.json`, break each statement of an admission and of a call in turn,
  and damage each text a row stores before every reader of it.
  `differential` runs the JS reference server and a `ProbeServer` side by side over the same steps. The
  reference runs as a Node process, `api-contract/sync/reference/server/oracle.js`, that reads one JSON
  line per request on stdin, `seed`, `push`, `call`, `pull`, `hello`, `dump` or `digests`, and answers each
  with one line on stdout, `{op, error}` where it fails. Both start under one `PUSH_RESPONSE_MAX_BYTES`,
  the oracle's argument and the Rust server's `Bounds`. `step` holds `Step`, a line of that protocol, and
  `Served`, who sends it and when; `server` holds `DifferentialServer`, which `ReferenceServer`
  (`reference`) and `RustServer` (`rust_server`, over a `CorpusStore`) answer through. `generator` draws a
  seed's steps from a SplitMix64 `Draws` over what the reference holds (`held`): three replicas of two
  accounts push creates, edits, kills, revivals, keyed puts, tree, overlay and text writes, guards,
  commands and run deaths, over ids both accounts share, with stamps stale, skewed or broken, values their
  domain refuses, gaps, forks, foreign replicas, mismatched accounts and unresolved credentials; the
  server calls with and without a request id; pulls start from a cursor, from none or from a broken one;
  hellos; and pushes and calls go again. An intent that may mint comes last in its push. `run`'s
  `Differential` sends each step to both, then a dump and the digests, and compares every answer by
  JCS, a dump's clock on its own. The two clocks are equal after every step: the oracle's state shares
  one clock across every copy an admission works on, so a refused admission's ticks stay in it as they
  stay in the Rust engine's. The first step answered otherwise ends the run as a `Disagreement`: the
  seed, the step, what was compared, every line sent up to it, each a line of the protocol, and both
  answers. The corpus test `differential` runs a fixed list of seeds over the memory store and over
  PostgreSQL, a few more under a push response of 260 bytes, where batches stop, resends replay to the
  stop and wide results are refused alone, and plants a clock one tick on to show it is caught.
  The `admission` tests run the engine over a store `Watch` sees every call of (`ProbeEngine`), in
  memory or in a migrated PostgreSQL database `InPostgres::fill` fills. `reads` asks for every kind of tree at
  every step a product may ask, with rules, commands and a builder of its own. `standing_trees` declares
  the trees an undo names only where they stand, on both stores, and races another's create, opening and
  death of such a tree against its read and its locks. `sweep_races` runs a sweep
  against a push, a replay, a restore, a pull and another sweeper, and cuts one at every store call;
  `sweep_failures` fails one kind at a time. `erasures` runs two erasures against an account's first push,
  call and its resumption, pull, another's overlay write and claim of its global id, and a sweep,
  cuts one at every store call, and holds an overlay owner's publication, and then her wait for
  the tree row, as the erasure's second act meets her gate; the corpus test `erasures` holds what
  is left on both stores, what is listed once the account is closed, and breaks each statement of
  an erasure. The corpus test `sweeps` holds each horizon and the batch's bound on both stores,
  and breaks each statement of a turn. `imports` fills a store with random admissions, exports
  it through `ImportWriter`, imports it beside, and compares the two, columns, pages and answers to more
  admissions alike. `tests/support/database.rs` gives each test binary its `sync_pg_test_*` database.
  The `live` tests race two threads at a live socket over an engine of either store (`LiveServer`), the
  second starting later each round (`Race`): a `sub` against its tree closing, dying and being created, a
  publication against a full queue and a revocation, two commits into one scope, and a read or a write against a
  revocation. `sync_postgres`'s `tests/support/measured.rs`
  counts a transaction's index entries for its own tests and these, and its tests count their round trips
  through the `Relay`. The checks that need an engine repository itself, which no code outside the crate can
  build, run inside it: the tools' slices in `rows`, and a write that waited for a rotation in `store`. They share
  its `tests/support/database.rs` (`with_store`, `wait_for_lock_waiters`) and `measured.rs` with the crate's
  integration tests, path-included under `#[cfg(test)]`, where `extern crate self as sync_postgres` lets the
  support name the crate as those tests do.
  `latency` holds sync-server.md §12.5's latency budgets, each a `Scenario`: one run of it timed alone, and
  what it made closed after. John Doe's `Phone` sends one intent of 16 deltas after another: `DecisionStages`
  admits them through the engine over the memory store, `PostgresPush` pushes them over PostgreSQL. `BootPage`
  pulls the first page of a vacuumed tree of 10 000 tags from no cursor, and `FanOut` publishes one change to a
  thousand `LiveDevice`s following a tree and takes it from every socket. The two over PostgreSQL each own a
  `ScratchDatabase` until the scenario closes. A `Contender` answers one round's p99: `Local` runs a scenario in this process, a `Worker`
  asks a build of `latencies` running it in another, started in a process group of its own so a Ctrl-C reaches
  only the driver, and closing its scenario when its stdin closes. The worker protocol is a contract with the
  builds of other commits: a worker's first line is `ready <protocol> <scenario>`, or `unknown <scenario>` where
  its build has no such scenario; a change to what the driver and its workers say changes `Worker::PROTOCOL`.
  A `Rival` is a build named beside the head, the base or the anchor (`Role`), with its commit and its `Entry`:
  a contender running the scenario, or the `Absence` that keeps it out, which `Role` allows a base and not the
  anchor. `Rounds` runs nine rounds, the head and every running rival back to back in each, each first in turn,
  and keeps the head's least p99 and a `Comparison` with each rival: its least p99 and the median of the rounds'
  ratios of the head's p99 to its own, or its absence. `check_rivals` fails the first comparison past 1.5 or
  with the anchor absent, and `check_budget`, the reference check, the head's least p99 past twice its budget.
  `Builds` runs each scenario as workers of this build and of each `Build` named beside it. The binary
  `latencies` is the load test of CI and of the reference machine, asked through an `Invocation`: to serve one
  scenario as a worker, to hold the budgets, or to compare with the builds named; `benches/latencies.rs` runs
  the same scenarios under `criterion`.

## Crates

| Crate | State |
|---|---|
| `sync_core` | built: `json`, `number`, `order_key`, `codes`, `jcs`, `limits`, `errors`, `stamp`, `clock`, `id`, `declarations`, `seq`, `record`, `versions`, `receipt`, `delta`, `row`, `join`, `text`, `digest`, `cursor` |
| `sync_server` | built: `ports` (`store`, `product`, `clock`, `publisher`, `principal`, `runtime`, `before_pull`, `call`, `inverse`), `admission`, `engine`, `runtimes`, `envelope`, `access`, `pages`, `push`, `hello`, `live`, `failure_window`, `retention`, `erasure`, `threads`, `revisions`, `actions` (`pull`, `push`, `hello`, `call`, `open_live`, `before_pull`, `sweep`, `erase_account`, `put_account`), `refusal`, `errors` |
| `sync_postgres` | built: `store`, `meta`, `accounts`, `erased_accounts`, `scopes`, `rows`, `revisions`, `replicas`, `results`, `requests`, `columns`, `errors`, `migrate`, `visibility`, `claims`, `import`, `tools` and the binaries `sync-epoch`, `sync-digest`, `sync-visibility` |
| `sync_http` | built: `doors`, `actions`, `head`, `exchange`, `allowance`, `answer`, `line`, `connections`, `deadline`, `written`, `routes` (`hello`, `push`, `pull`, `live`), `live` (`handshake`, `socket`, `sockets`), `errors` |
| `sync_memory` | built: `store`, `tables`, `state`, `gates`, `clock`, `publisher`, `credentials`, `errors` |
| `sync_replica` | at rest: `store` (`key`, `body`, `selection`, `slice`, `entity`, `batch`), `model` (the records of engine.md §2.5, `intent`, `unread`, `unread_scopes`, `replica_tables`, `device`), `clock`, `errors`. Of the calls: `replica` with `decide`, `read` and `prepare`, `call`, `outcome`; of `instance` `value` and `open`; of `heard` `peer`, `sender` and `puller`; of `decisions` `seed_device`, `subscribe`, `commit`, `dismiss`, `lifecycle`, `sender`, `puller`, `renewal` and the `holds` (`release`, `release_all`, `release_due`, `undo`); of `queries` a file for each, which `views` answers; `given`; `queue` (`value`, `dependents`, `ending`, `outbox`, `held_back`, `refused_fold`); `sender` (`numbering`, `server_answer`, `work`, `write_map`, `receipt`, `accepted_versions`); `followed` (`scopes`, `covering`); `puller` (`pull_answer`, `reconciled`); `limits`; `gestures` (`gesture`, `command`, `ids`, `diff`); `journal`; `account_change`; `identity` with `mint`; `door`, the byte form of all but `prepare` |
| `sync_replica_sqlite` | built: a file and the way to it, `file`, `connections`, `lane`, `errors`; the store and its one transaction, `turn`, `port`; the engine over them, `engine`, `asked`, `function`, `entropy`, `watch`, `kept_views`; the phone's own entries, `keyed_table` |
| `sync_probe` | built: `binding`, `tables`, `memory`, `postgres`, `rules`, `commands`, `projection`, `fields`, `errors` |
| `sync_conformance` | built: the ledger, the `constants`, `jcs`, `stamp`, `hlc`, `derive`, `registry`, `identity`, `join`, `digest`, `text`, `machine`, `envelope` and `fracindex` runners, the replica's `MemoryStore` and `MemoryHost`, the door's `ByteStore` and `DoorHost`, the client-step runner with the proof of each step's change, the `admit`, `requests`, `pull`, `push`, `live` and `protocol` runners over either store, the `state` round trip, `budgets.json`, the `differential` run against the reference, and the `latency` scenarios with their load test `latencies` and `criterion` suite |

## Dependency rule

sync-server.md §3's table. `check-dependencies.sh` reads `cargo metadata` and fails, naming the offence, on a
crate outside the table, an edge between the crates outside `ALLOWED_EDGES`, a normal dependency of `sync_core`
outside `CORE_ALLOWED_CRATES`, or one of another crate outside the workspace and `OUTSIDE_ALLOWED_EDGES` (`sqlx`
for `sync_postgres` and `sync_probe`, `tokio` for `sync_postgres`, whose binaries start a runtime, and
`futures-util`, whose stream an account read decodes row by row, `tokio` and `tracing` for `sync_server`, what
serves HTTP/1.1 and its WebSocket on tokio for `sync_http`, `sqlx` and `tokio` for the test-only
`sync_conformance`, whose relay stands between a store and its server, and `rusqlite` and `getrandom` for
`sync_replica_sqlite` alone). `sync_conformance` may not name `sync_replica_sqlite`: every service's tests link it,
so each would compile a phone's store. Nor does the lock file of a server name SQLite, but those `SQLITE_LOCKED_BY`
lists, where the macros of `sqlx` bring it and nothing compiles it. It reads each product crate's source in
`PRODUCT_SOURCES` too, today `crates/probe/src` alone and its migrations aside, whole, through
`check-product-source.pl`. That perl pass fails at the file and line that names a `sync.*` table in any case, an
advisory lock, or one of the engine modules of `sync_postgres` it lists, by a path or a `use`, across lines and
nested braces, a glob included. It also fails where a source is no directory, cannot be read whole or holds no
`.rs` file. A product crate outside the workspace, as roadmap's is, runs the same file from its service's script
(sync-server.md §5.3). Last, `check-comments.awk` fails at the file and line of a comment in `crates` that goes
past one line, a doc comment or a `§` cite; the roadmap service runs the same file. Inside `sync_replica` it
reads each folder `REPLICA_MODULE_EDGES` names and fails where one names a module of the crate, as
`crate::<module>`, that the list does not put under it. A file's unit tests may name what they need. In each
folder of `HOST_SOURCES` it fails where shipped code formats by `Debug`, which prints what a key or an entity
holds and so what a person wrote (sync-client.md §9.8).
Past the workspace, it asks cargo (`cargo metadata --locked`, offline unless `CARGO_NET_OFFLINE=false`) of every
workspace of the repository whose lock file names `sync_core`, the services' and `packages/service`'s, whether
that lock file still holds: a crate or an edge added here leaves each behind, and the script names the one to
renew.
Dev-dependencies count for none of them: `sync_postgres`'s tests run the memory store beside it, to
answer as it does, and count their trips through `sync_conformance`'s relay. `sync_server`'s own tests run over the memory store and the probe; the engine
over either store is `sync_conformance`'s to test, as it already depends on every store.

`sync_server`'s `live` tests hold a hub to a plain model of engine.md §6.8 (`model`) through a random script
of 150 000 steps (`script`), whose store and credentials stop wherever a commit may come between
(`world`).

`sync_http`'s own tests run its doors on a real port over actions that do what a request tells them: the
bodies, shares, deadlines, log lines and stop that no real engine would reach on time, and live sockets on
a hub of their own over the probe in memory: each refusal of an upgrade, the bounds of a client and of
anonymous ones, a full engine queue, a stop in the middle of a `sub`, hostile clients, after each of which
no socket or task is left, a socket kept open by protocol pings alone, a client that reads late and sends on
as it is revoked, which still reads every text and its close, and a panic in a socket, which ends it alone;
the hub's closes are read whole, under the names the socket's lines give. `sync_conformance`'s `doors` tests
serve the probe's engine through the same doors and hold them to the corpus over HTTP: the `envelope`
vectors, the credentials over HTTP/2 too, every `protocol` transcript, its frames sent over real live
sockets, and a hello beside an engine with no connection left. `live` records every byte a socket writes under hyper: after a revocation no byte of a text begins,
though the client's pings arrive while a text is stuck, and none at all follows one made from another thread
with a pong or a close reply owed or the stop's close under way, but an idle socket's own `1008`, and a
client with unread texts still gets its close.

The law tests (join, digest) run a thousand deterministic cases each, through
`TestRunner::new_with_rng(Config::with_cases(1_000), …)`. The join laws draw stamps from two
ms and two actors and leave an element absent one time in ten, so stamp ties and alive-dead meets
are a real share of the cases.

## Checks

From `packages/sync`, as `.github/workflows/sync.yml` runs them:

```sh
./check-dependencies.sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo run --release --locked -p sync_conformance --bin latencies -- \
  --base <commit> <its latencies> --anchor <commit> <its latencies>
```

The PostgreSQL tests (`sync_postgres`'s own, and `sync_conformance`'s corpus, budgets, statement faults,
races, live races, server calls, builders and doors over `PgStore`) build ignored unless `SYNC_TEST_DATABASE_URL` names a database at
build time; each creates a `sync_pg_test_*` database beside it and drops it after. Locally, for a
server on the `/tmp` socket:

```sh
SYNC_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' cargo test --locked
```

`crates/conformance/budgets.json` holds what every operation sends PostgreSQL. A test fails naming the
operation, its budget and its count; when a change of cost is meant, write the file anew and review its
diff:

```sh
SYNC_WRITE_BUDGETS=1 SYNC_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' \
  cargo test --locked -p sync_conformance --test corpus budget
```

The differential run needs `node` on the path, the version `.github/workflows/sync.yml` sets up.

The latency load test needs `SYNC_TEST_DATABASE_URL` as well. It holds each scenario in one of two ways, and
fails naming the scenario, the limit it passed and what passed it, or the anchor that ran none of it:
- **Against builds of other commits,** as CI runs it. `--base <commit> <latencies>` names the build of the tree
  this one merges into, and `--anchor <commit> <latencies>` the build of the commit
  `crates/conformance/latency-anchor` names; either, both or neither may be given. Each is run on the same machine
  in the same rounds, and the median ratio to its p99 is held to 1.5. A base may lack a scenario or speak another
  worker protocol and is then left out; an anchor may not. No absolute time is held: CI's runners differ too
  much.
- **Against the budgets,** with `--reference` on the reference machine, an Apple M-series Mac read quiet. The head
  runs alone, and each scenario's least p99 is held to twice its budget in sync-server.md §12.5.

CI builds the base and the anchor each in a target of its own, as here:

```sh
git worktree add --detach /tmp/sync-base main
cargo build --release --locked -p sync_conformance --bin latencies \
  --manifest-path /tmp/sync-base/packages/sync/Cargo.toml --target-dir /tmp/sync-base-target
cp /tmp/sync-base-target/release/latencies /tmp/latencies-base
anchor=$(sed -n 1p crates/conformance/latency-anchor)
git worktree add --detach /tmp/sync-anchor "$anchor"
cargo build --release --locked -p sync_conformance --bin latencies \
  --manifest-path /tmp/sync-anchor/packages/sync/Cargo.toml --target-dir /tmp/sync-anchor-target
cp /tmp/sync-anchor-target/release/latencies /tmp/latencies-anchor
cargo build --release --locked -p sync_conformance --bin latencies
SYNC_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' target/release/latencies \
  --base "$(git rev-parse --short main)" /tmp/latencies-base --anchor "${anchor:0:9}" /tmp/latencies-anchor
SYNC_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' target/release/latencies --reference
```

`crates/conformance/latency-anchor` holds the anchor's full SHA on its first line, and what that commit is on its
second. CI fails without the file, unless its first line is 40 lowercase hex characters, and unless GitHub finds
that commit on the head's history. To move the anchor, end the pull request with a commit that changes only that
file and names the commit before it; merges keep that commit on main. The pull request's CI then measures the
change against its base, and its body carries a `--reference` run of the new anchor; any budget in
sync-server.md §12.5 that run passes twice moves in the same review. The anchor moves after an improvement; with
a change that adds or renames a scenario or changes the worker protocol, which no earlier anchor would run; and
with a change meant to cost more than 1.5 times its base, which fails its base check in its own pull request: say
why there, and land it by review. No flag skips either check.

To read one scenario closely under `criterion`, or compare it between trees:

```sh
SYNC_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' \
  cargo bench -p sync_conformance --bench latencies -- --save-baseline main
```

Mutants of `sync_core` and of `sync_server`'s admission are not run in CI: there are over two thousand
and they take hours. The crates' tests read the probe registry from `../api-contract`, so the mutants' copies
go beside `packages/sync`, where that path still reaches it. Cargo names a workspace crate's build by its path
inside the workspace, so every copy builds to the same file: two jobs sharing a target directory test each
other's mutants. One job to a target directory, `sync_core`'s mutants judged by its own tests and admission's by
the corpus. cargo-mutants runs its baseline over the mutated crate's tests alone, where no `corpus` target is,
so admission's run skips it and states its timeout:

```sh
TMPDIR="$PWD/.." CARGO_TARGET_DIR=<a target directory of their own> \
  cargo mutants -j 1 -f 'crates/core/src/**'
TMPDIR="$PWD/.." CARGO_TARGET_DIR=<another> \
  cargo mutants -j 1 -f 'crates/server/src/admission/**' \
  --test-workspace=true --baseline=skip -t 300 -- --test corpus
```
