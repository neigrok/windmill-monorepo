# Browser sync engine

`BrowserSyncEngine.open()` opens IndexedDB and returns stable local snapshots without a network
request. A browser that offers no IndexedDB is not supported ([web-device-parity.md](../../../../docs/foundation/web-device-parity.md)
§7): the open fails. `start()` installs tab coordination
and lifecycle hooks, releases holds on the first tab, requests persistent storage and starts synchronization. Products and UI reach the engine through
the session of their replica (`session.js`); from this module they import only what a write throws, `CommitError` and
`ReplicaChanged`, and a declaration of rails the `StoreName` of `store.js`.

The device syncs one replica for each product, over rails of the product's own (engine.md §2.4 One registry a product). A
`SyncSession` is one of them. `SyncReplicas` holds the device's sessions in order and answers the session of a product
(`of(product)`), the bound ones (`bound()`) and the `seat`, the first, whose copy the shell reads. The app builds them once
at its entry; the auth provider opens every one, drives each through every account change, and provides them to the rooms
below (`SyncReplicasContext`). A product's code that is not a hook takes its session or engine as a collaborator. Every
replica sends the same cookie credential.

A product declares its rails in its own folder (`src/products/gym/rails.js`), beside the address its other requests go to,
and names them in its route table (`rails`). `src/shell/replicas.js` builds one session for each product, in the products'
order, roadmap's first, since it holds the seat; the shell names no product's address. Rails are:

| Field | What it holds |
|---|---|
| `registry` | The product's registry, whose name hello answers |
| `storeName` | The store's name (`StoreName`, below) |
| `base` | The address its transport and live socket reach, under which `/v1/sync` stands |
| `pushedReplicaKey` | The key under which `/v1/me` names the replica the account's session last pushed for there |

A store's name (`StoreName`) names its IndexedDB database and its lock and channel names, so two replicas never share one:
`wm-sync/gym`, `wm-tab-start/gym@1`, `wm-tab/gym@1` and `wm-sync/gym@1:<replica>` are gym's. Its telemetry names it too
(`rails`). What older bundles kept, the store all products shared (`wm-sync`) among it, `src/shell/oldStores.js` deletes
as a page starts.

A store says hello before anything else (engine.md §2.4), once it has a scope to pull: a signed-out browser that holds
no tree open asks the server nothing. Until a 200 hello names its registry, the store sends no pull, push or live
upgrade, and only its leader says that hello. A hello naming another registry, or none, stops the whole store in memory:
the snapshot's `registryStop` says why (`{ stopped, expected, served? }`), the leader posts it on the store's channel so
every tab's snapshot shows it, each tab files it once as `sync-registry`, and hello is said again on start, foreground
and reconnect at once, and otherwise after the sender's backoff (§7.4). A hello naming the registry clears the stop in
every tab and sends what waited. `RegistryGate` holds this wait and stop; every hello the engine says (`greet`, the
sender's, the sign-in question's) is heard in one place (`hearHello`): stopped, upgrade, named or unnamed.

Each product's `registry.js` holds what its store speaks, its product's own registry
(`packages/api-contract/<product>/sync/<product>.registry.json`), as the domain kit reads it; the session makes the
engine's own of the same document. The deterministic core and replica rules import
`packages/api-contract/sync/reference/core` and `client` directly. The shared modules use `TextEncoder`, canonical
base64url and vendored synchronous SHA-256, with no dependencies. They are this folder's alone: the kit and the products
compute their own values in `domain-kit/core/`, and this folder hands on one name of the reference, `CommitError`
(`test/domain-layering.test.js`). IndexedDB, transport, leadership, session, telemetry and React bindings stay here.
Reference server models and test oracles stay outside the shipping dependency graph.

```js
const engine = await BrowserSyncEngine.open({ registry, storeName: new StoreName('gym'), base: '/gym', endSession });
const records = engine.observe('self/gym');
// React: useSyncExternalStore(records.subscribe, records.getSnapshot).
await engine.start();
records.release(); // when the holder leaves the scope
```

`commit` accepts either changes/options or the reference's synchronous read-and-commit callback.
Its Promise resolves after the IndexedDB transaction commits; publication failures report separately and do not reject a durable save. The callback runs inside the
transaction and must not return a Promise; its views carry `drawn`, `stored`, `now`, `replica`, the replica's
`binding` (below), the product's `devices` rows and the scope's `firstPullComplete`. A rejection is one of §7.1's three failures, a
`CommitError` of kind `not-writable`, `malformed` or `store`, `ReplicaChanged` when its seat moved before it landed (below),
or the callback's own throw, passed through unchanged. `newGestureId()` mints the id a caller passes as `opts.gestureId` when it must know it
before the commit; the domain kit's runner (`src/platform/domain-kit/runner.js`) does.

`observe(scope)` answers a hold on the scope's observation, with `getSnapshot`, `subscribe` and `release`.
Every hold of a scope reads one observation; every publication refreshes it while any hold is unreleased,
and the last `release()` drops it, so a later `observe` folds the scope afresh from the published replica. A
released hold calls no listener again; `release` is idempotent, and a hold never released lasts the document. The
snapshot carries:

- `drawn` and `stored`: the scope's records, retaining confirmed `seq`, `rc` and `ru` envelope metadata;
- `pending`: the drawn records some queued outbox entry (held, ready, sent or acked) still changes, each
  the same object as in `drawn`, so `new Set(snapshot.pending).has(record)` asks it of a drawn record; a
  record leaves it once no queued entry changes it (the pull that covers its entries settled them, or they
  were undone, refused or discarded);
- `outbox`: `{held, ready, sent, acked}`, the counts of the queued entries that belong to the scope or draw
  in it;
- `loaded`: whether the device's stored rows of the scope are in the snapshot. Every publication reads every
  scope (below), so an engine snapshot is always loaded; only `useSyncRecords`' placeholder before the engine
  opens is not;
- `notices`, `undoOffers` (the scope's held gestures, each with its `id`, `releaseAt` and the records it
  changes) and `firstPullComplete`.

`observeNotices(product)` answers a hold of the same kind on one product's notices in every scope (engine.md §7.6):
its snapshot is `{replica, notices}`, each notice whole and none dismissed, a scope known gone's among them. The
engine publishes it again only when the product's notices change. `dismissNotices(ids)` hides the notices `ids` names in
one write (engine.md D-17) and resolves to true; one the active replica does not hold is left alone, and where it holds none
of them the write resolves to false and reports nothing. With `{ scope, when }` it hides them only while `when` holds of that
scope's `readMetadata` as the write reads it.

`observeEngine` and `getSnapshot` expose replica/auth/upgrade state, the active replica's `binding` and bound `account`
(null for the anon replica), `storeCleared` (below), `registryStop` (above, null while none stands) and `connection`: `offline` while the
browser reports no network, `unreachable` after a request to the server got no answer or a 5xx answer
and before one answers again, else `online`. The tab that makes a request tells the other tabs whether it
was answered. The session owner's own requests count: `answered(answered)` takes whether one reached the server, and the
shell tells it of each read of `/v1/me`, so a signed-out engine, which sends nothing of its own, learns when the server is
out of reach. `onEvent` delivers active replica changes after durable commits and persisted-page
suspension, restoration and restore failure.
`activeBinding()` answers an opaque string that a sign-in or a sign-out changes, the sign-in that binds the anon
replica in place included, and a re-identify does not (engine.md §7.12). `commit` lands only under the binding that stood
when it was called, and `commitAct(prepare, segment, {binding})` only under the one its caller planned the act under, or the
one standing when it was called where the caller names none: otherwise either throws `ReplicaChanged` in the write
transaction, before any callback runs, writes nothing, reports no failure and tells its `sync-commit` `not-writable`
(engine.md §7.1 Ordered local acts). So a write never lands in a seat a sign-in or a sign-out, another tab's included, put
in place of the one it was made under.
A pull's answer and its pages land the same way, only under the binding the pull was sent under, and a live frame only
under the binding its socket opened under: a change of binding, another tab's included, closes the socket. One that a
sign-in, a sign-out or a re-identify overtook applies nothing, pauses nothing and leaves the puller's backoff as it was
(engine.md §7.12).
`commitAct(segments, {undo})` journals an act opted into Undo after its hold (engine.md §7.3 Undo of an act);
`requestInverse(actId, slots?)` asks for its inverse in one transaction and answers an `InverseResult`,
`readInverseResult(requestId)` reads it from the published replica, and `releaseReversibleAct(actId)` drops a
journal record the product's stack no longer needs. The journal, inverse requests and cancellation receipts
are control records of the replica's store, beside its outbox. The first tab's engine start releases every
act no unsettled request reads, and reports how many requests are `waiting` and the oldest one's age; each
request that settles reports its applied and skipped counts.
Persisted restores reopen IndexedDB and coordination with the same observations and listeners;
the shell refreshes account state after restoration. While the page is in the back/forward cache the published views
and observations stand and the session stays `ready`, so no room unmounts; a write waits for the restore that follows and
lands in the reopened store, a commit only under the binding it was issued under, and fails as a `CommitError` of kind
`store` when that restore fails (which reported `storage`) or the engine closes for good. A failed restore takes the rooms
down (`ready: false, error: true`), and the engine gives up until the page is shown again: a write issued meanwhile fails at
once as a `CommitError` of kind `store` and reports `storage`, and the next `pageshow` restores again. Views and
transport are injectable and product-neutral.

HTTP goes to the `base` address the engine's owner passes (same-origin when none) and uses the session cookie. The anon
replica's hellos and pulls omit it; only the hello of `askSignIn` sends it while that replica is active.

The engine stores no token and sees no cookie. The shell owns the browser's session and tells each store which one the
browser holds, by its id, after every read of `/v1/me` (`fetchMe`; engine.md §9.1 The browser's session). The store keeps
it in `device.meta.session` as `{ id, account, pushedReplica, state }`, `state` one of `held`, `owed` and `ended`:

| Call | What it does |
|---|---|
| `knownSession()` | The id the store last heard, which the shell takes before it reads the account |
| `hearSession(read, since)` | Takes what that read found: `{ id, account, pushedReplica }`, `null` for no session, `undefined` when it could not tell. It keeps the session, and pauses or resumes the active replica by it. It answers `false`, changing nothing, where another tab overtook the read: the store no longer knows the session `since`, or still owes one its end |
| `askSignIn(session)` | What a sign-in by that session asks of the store, binding nothing: `{ due, joins, holdsRecords }`, the work the person answers for, the work that joins the account whatever they answer, and the products the account holds records of. It says hello only where the store holds signed-out work |
| `signInWork(holdsRecords)` | That work as it stands now, read again before the first bind |
| `signIn(session, answers)` | Binds the store, on the device alone, and empties the anon replica it leaves behind of the trees it read (engine.md §7.10); `superseded` where the browser no longer holds the session |
| `cancelSignIn(session)` | The store owes the session its end; `false` where it is bound or no longer holds it |
| `sessionAccount()` | The account of the session the browser still holds, or null |
| `endOwedSession()` | Ends it by the owner's `endSession(id)`, then unpauses the anon replica. The engine runs it as a sign-out finishes, at its start and on every reconnection |

A finished sign-out owes the session its end in the write that finishes it. While an end is owed the live socket stays
closed, since it would carry the cookie, and anonymous pulls go on. The transaction that pauses or unpauses the active
replica emits `sync-auth-paused` with `paused` or `released`, once.

A write that lets a replica id go, one a re-identify replaced or a removed replica's, records it in
`device.meta.formerReplicas`, which keeps the latest 32: a session names only an id its own pushes carried, and while it
is the browser's cookie the store lets that id go only by a re-identify, which its next push replays under the new id, so
with the ids its replicas hold the store knows every id a session can still name. A write that changes no id changes
nothing more. The session's `pushedReplica` is the replica it last pushed for to the store's rails, null before its first
accepted push there: `/v1/me` answers one for each product, under the key its rails name (`pushedReplicaKey`). A store
bound to the session's account which holds and let go of no such replica was cleared by the browser
([web-device-parity.md](../../../../docs/foundation/web-device-parity.md) §7 Cleared). The write that finds it, the bind of
a sign-in among them, before the bound replica's first push names one of the store's own ids, marks the store with that
account (`device.meta.storeCleared`, `{ account }`) and emits `sync-store-cleared`, once: a reload, another tab and the next
read find the mark, and a store is born after at most one clear. The snapshot's `storeCleared` says it to every tab of the
store while that account's seat is active, and not to the signed-out seat or another account's; no screen draws it yet.

Same-account refreshes preserve held work until its deadline or a lifecycle transition. `beginSignOut`, `finishSignOut` and `cancelSignOut` expose the
bounded flush and Keep/Discard session. `cancelSignOut()` resolves after the shared pause is durably
released. Before the sender numbers a push it asks a fresh hello and sends only when the account, schema floor and device still match; otherwise it backs off. The leader flushes; every numbering transaction checks the shared session, and a Web Lock
identifies its live owner. Cancel, finish and owner death release the pause. Pending product device
work uses `pendingDeviceWork`.
The shell passes `deviceCleanup: true` to `finishSignOut` when product residue must be erased. A completed
transition records the departing account and transition generation in `device.meta.deviceCleanup` in the
same transaction. The optional synchronous `beforeSignOutCommit` callback runs after the pure lifecycle
accepts completion on an isolated transaction device, before persistence or publication. It is a commit-attempt
boundary for fencing document data; counted mismatches and earlier failures never invoke it. A throwing or
asynchronous callback aborts the transaction. A later persistence failure does not reverse the caller's fence.
The callback cannot await or call the engine again. `cleanupOwed()` answers the marker as `{ account, token }`, and the shell
passes that answer to `clearDeviceCleanup(owed)` after product cleanup succeeds, and replays it after reload. `recordAccountClosure(account, sessionId)` keeps the
session owner's closure of the bound account through the sign-out that ends it and any reload, until
`clearAccountClosure(sessionId)`; `accountClosure()` answers it. `signOutHolder()` answers whose the open sign-out is: `here`,
`elsewhere` for another tab that lives, or null. `settledHolder()` answers whose the store is once none of these is under way:
`{ kind: 'account', id }`, `{ kind: 'anonymous' }`, or null until then. The shell reads and writes no engine state of its own:
these calls are its only door.

`IndexedDBStore` (`store.js`) keeps the engine's device durably for every tab of its version.
`transact(change, { readonly, initialize, scopes })` runs `change` synchronously on the device in one transaction and
answers `{ result, device, revision, changed, previous, active, measurement }`, a throw or a Promise from `change`
committing nothing; `read(scopes, { committed })` is a read-only one, and `cleanup(limit)`, which deletes the rows of
generations no pointer names and opens no transaction while there are none, `reopen()`, `close()` and `version`, the
IndexedDB version the tabs sharing the store lead and talk under (engine.md §7.8), complete it.

Each store mutation uses one strict-durability IndexedDB transaction. Indexed reads precede the
synchronous read-and-commit callback inside that same transaction; it cannot await. Writes hydrate
only their requested scopes or row keys and the governing record type. Control records, outboxes
and durable device work are separate from cached rows. Replica handles stay fixed across wire-ID
changes. Each cache has a generation pointer; completed boots transfer the staging pointer, and
forget/sign-out invalidate pointers atomically. Old generations are deleted in batches of 128.

A store keeps the control records it last committed or read, as JSON text, and uses them while the
head record's revision is unchanged; any other tab's write moves the revision and the next transaction
reads them again. It keeps each cache generation's rows it has read, frozen, while the generation's
version is unchanged, and reads a whole generation along the `[generation, id]` primary key, so
`open` takes the `IDBKeyRange` of the same IndexedDB implementation (`keyRange`, the global by
default). A write edits one working copy of each control record, kept while the record's text is
unchanged, so it parses only the records that changed since the last write; a record a write
changes, a value a caller handed in and an aborted write's edits never reach the next write. It
shares the rows and compares only rows whose identity changed; a read shares frozen values, so
unchanged state keeps its identity from one publication to the next. A row is a value: a change
replaces it and never edits it. The push request a write numbers leaves it as a copy.

The store's IndexedDB version is independent of the wire registry's. It is 1: control records in `records`, and cached rows
in `rows`, keyed `[generation, id]` and indexed by `type` alone, since a whole generation is read and cleaned along the
primary key and IndexedDB's commit pays for every index entry a row writes. Raising it shuts out every older bundle: its
open tab closes at the upgrade's `versionchange`, and its later open fails with `VersionError`, reported as
`sync-store-version`, leaving every record and row as they are, while the shell says the device's saved work could not open
and to reload. A version change that aborts closes its connection, reports `sync-store-upgrade`, leaves the store as it was
and is tried again at the next open. A blocked open rejects and abandons its request: a later upgrade aborts before it
changes anything, and a late successful connection closes. Open stores close on `versionchange`, and their engine steps aside
(engine.md §7.8): it releases its tab locks and channel, publishes `upgradeRequired` and `superseded` for the
shell's update prompt and reloads only when nothing on the screen would be lost. Lock and channel names carry the store version (and the store's name, above), so a tab of an older version, holding its
locks until its page closes, blocks no current tab.

Every publication, at open, after each write and whenever another tab's write moves the store, reads every
scope the active replica holds rows of. So a view or a kit read of any scope, held or not, answers the device's
rows, a scope another tab brought to the device after this tab opened included (engine.md §7.8). The store keeps
the rows of each generation it has read, and this tab's writes update them in place, so a publication reads rows
from IndexedDB only for a generation it does not hold whole, such as one another tab's write changed. A publication
after this tab's own write opens no transaction: `read(scopes, { committed })` answers from the controls and rows that
write committed, and reads IndexedDB instead once this tab has committed again or a scope is not held whole. It does
not see a write another tab committed after this tab's own, so it may trail that write until the other tab's `changed`
message arrives and this tab reads the store. A pull chunk opens one transaction, its write; the sender arms a round
only while the published replica has work to send, or while a sign-out's flush waits for the round that ends it.
A read places each scope's rows as a share of its generation's version: the plain frozen object of that
version, made when something first reads it, which still answers that version's rows after later writes; it keeps
only the rows each later write replaced, never another copy of the scope. The order of its keys is unspecified, as it
already differs between a tab that wrote the rows and one that read them from IndexedDB.
An observation (`observation.js`) keeps its scope's records between publications and folds again only
the records whose confirmed row changed identity or whose queued entries changed: when the read shares the
generation it read last, it takes only the rows written since, by key, and every row otherwise. Its `drawn`,
`stored` and `pending` lists change only where a fold changed them, and a list nothing changed stays the same
array, so a publication costs what its change wrote, not what the scope holds
(`scripts/benchmark-pull-chunks.mjs`). A record no held entry touches is one frozen object in both `drawn` and
`stored`. `stored` is `drawn`'s own array until a fold first sets the two apart, and an array of its own from
then on.
The default beacon adapter maps spec event labels to the intake's snake_case names.
Writer telemetry measures transaction enqueue to durable completion, with bounded numeric timings,
for the first ten writes of each minute that change the store, under an allowance failures and step
events never share.
The 25 ms writer slice is a latency target, not a hardware-independent correctness assertion.
Push results use separate transactions. A pull response applies in chunks sized by how long the last
four chunks of 64 rows or more held the writer, from 64 rows and never fewer, aiming at half of the 25 ms writer slice at
the dearest a row of those four held it, since an IndexedDB commit can wait on work the chunks before it left. The engine
keeps one such window, so it spans pulls and scopes, and a chunk of fewer rows, such as a small pull's, leaves it as it
was. One chunk may carry several of the response's pages, each checked in the chunk that applies it. A chunk's rows are
made as the store keeps them and hashed for the digest before the chunk asks for the writer. The engine keeps each hash
with the row object it hashed (`RowHashes`), so a chunk's write hashes a row it replaces only where the store holds that
row as an object the engine has not hashed: a row stored before the engine opened, or any row of a scope another tab
has written since, which the store reads again as new objects. Settling slices take 64 entries.
Web Locks serialize sender ownership and first-tab registration; BroadcastChannel delivers
invalidations, opened scopes, upgrade stops and replica changes. The leader reconciles durable control
state and outbox every second and on refresh; notifications are hints. Server retry floors survive
leader handoff. Auth generations and build/schema upgrade stops are durable; every HTTP request
checks the stop before using the network. CI uses `VITE_RELEASE` as the build identity. Live queues
bound active plus pending work to 64 frames and 1 MiB; overflow closes the socket and recovers through
pulls. A hidden leader yields to a visible peer. Unsupported coordination fails explicitly.

`npm run test:sync` claims every client/all corpus file and each product's `client.json`, and runs the
persisted runtime, fake IndexedDB and real Chromium tests. Playwright is dev-only. Test/build scripts
install Chromium automatically; Linux CI also installs its system dependencies. No browser test is
skipped when Chromium is unavailable. `fuzz/` runs 20×80 random persisted replay and a 20-seed persisted
fault campaign: every campaign seed exercises the 34-event
§11.3 fault inventory, with active-event, principal-isolation, restart, guard, terminal death,
convergence, counters/caps, digest, existence and outbox checks. The unit, property and replay tests of the shared
core and client are the reference's own (`packages/api-contract/sync`, `npm test`). `npm run build` also bundles
the browser engine separately and rejects Node builtins. The app shell caches the built room assets for offline reload; product adapters own their projections and migration.

`react.js` exports hooks that each name the product whose replica they read: `useSyncSession(product)` (the product's
session, to hand to what takes one, a closed one while no replicas are provided), `useSyncReplica(product)` (the open
engine's active replica as this tab draws it, `{ engine, state, account, binding }`, bound or anon, from the moment the
engine opens and whether or not the account has answered, the same object while its binding stands; null while the engine
is not open, and while the shell has settled an account, the session's `account`, that the replica is not bound to, as
when another tab moved the engine first), `useSeatReplica()` (the seat's replica, drawn the same way, for the shell),
`useSyncEngine(product)` (the engine of a bound replica whose account the shell has settled, or null during boot and
sign-out), `useSyncRecords(product, scope)` (the scope's snapshot of the replica this tab draws through
`useSyncExternalStore`, holding the scope for the document, and the placeholder while `useSyncReplica` draws none, so no
room draws another seat's records), `useSyncNotices(product)` (the product's notices the same way) and
`useReadState(product, scope)` (whether what the scope draws is the whole of it: loading, failed or ready). Records can observe
the anonymous replica; only the session owner opens and starts the engine. Each product's route table carries a `sync` group — `prepare(engine)`,
`onPushResult(answer)`, `pendingDeviceWork`, `adoptDeviceRows`, `rewriteDeviceValue`, `renameDeviceKey`, `mergeDeviceRow`, `liveHint(engine)`, `adoptionAnswer(engine, due)` for a
sign-in decision the product answers itself, what a sign-in question in the shell's words counts — `signInWork(engine,
due)`, its work kind by kind (`{ items: [{ label, detail? }], total, held, onStep }`), or `signedOutWork`, the record type
it counts with the product's own words for it (`counted(n)`, `many`), and `adoptionCount(engine)` —,
`signInWords(engine, due)` and `signOutWords(engine, question)` for a question the product words itself, and
`seatWillChange(engine)`, which the shell runs for every product before the first store of a change of the seat moves
(`web/CLAUDE.md`) — and the session owner composes every group into the engine options; `prepare` runs before the first
network request.

`countedWrites(localIds)` says what each entry a question counts writes, in the order the device committed them: its
gesture's id, its scopes and its records `{scope, t, id}`. `recordId(type, taken)` draws an id by the type's `mint`, again
while the caller has it.

`pendingDeviceWork(product, rows)` identifies durable work for both sign-in and sign-out decisions.
Sign-in adopts that work even without outbox entries, exposes its count as `due.pending`, and pins
each row's full bytes with its key so a stale Add or Discard is asked again.
`adoptDeviceRows(product, incomingRows, keptRows)` returns the merged product rows, or `undefined`
when unhandled. A differing pending-work collision without a merge fails the transaction and keeps
both replicas intact; ordinary device settings retain the destination value on a shared key.
A product reads its rows with `readDeviceRows(product)` (the active replica's, frozen) and drops one kind of them from
every replica, a dormant one's included, with `dropDeviceRows(product, row)`, the registry's device row matched by its
`keyPattern`. Inside the transaction that applies one push result, `onPushResult` gets a `PushAnswer`: the
`command` the result answers (null where it names none), the `result` and its `epoch`, `editDeviceRows(product, edit)`,
which hands `edit` a copy of the sending replica's rows of `product` that then stand in their place, and
`dismissNotices(matches)`. `rewriteDeviceValue(product, key, value, type, from, to)` is engine.md §7.7 write map step 1's
product hook: in the transaction that applies an `ok` result, for each id of `type` its write map moved `from` one `to`
another (a join, or a replay that resolved elsewhere), it answers the value of each row of the command's product, and of
each row its acts journal, with that id renamed, and the value unchanged where the row names none.
`renameDeviceKey(product, key, type, from, to)` follows it for a row keyed by the id: it answers the key the row is kept
under, its own to keep it, another to move it there, or null to drop it. Rows move in the order of their old keys; a row
that moves onto a key a row holds is merged into it by `mergeDeviceRow(product, key, kept, moved)`, which answers the row
the two become and by default keeps the one there. A row dropped or merged takes its journaled rows with it, and every
other journaled row follows its key. A key the product declares no row for fails the transaction as the hook's bug
(`DeviceHookError`). A throw from any of these hooks, or that answer, rolls back the transaction, so nothing of that answer is recorded; the push goes again after a backoff, and the engine reports `hook` (engine.md §7.4). A sweep after a sign-out reads `anonymousRecords()` (the anon replica's scopes
and the records its entries write) rather than the device's replicas (engine.md §2.5, §7.10).

Command predictions may include local deaths and serial values; only the command arguments go on
the wire.
## Server freshness

`freshness(scope)` returns `{syncLive,serverNow}`. It requires a live socket following that scope,
a completed pull, a clock sample from this boot without a later clock jump, and no auth or seat
transition. Disconnected or unsampled clocks return null time. The same value is available inside
transaction `readMetadata`, whose confirmed records carry both `rc` and server update time `ru`.
Consumers recheck freshness inside the commit that depends on server age.

`pulledSinceStart(scope)` answers whether a pull asked after this engine started has brought the scope to its head under
the binding now active: this tab's own pull, or one the leader tab posts as `pulled` once its writes are stored, counted
after the store is read again. It starts empty at every start and restore, so unlike `firstPullComplete` it proves the
copy current since the page loaded (engine.md §7.9).
