# Windmill sync engine

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, steps, definitions
(`D-n`) and invariants (`INV-n`) are numbered so reviews and code can cite them.

## §0 Status and scope

**Status:** The C++ server (`backend/platform/**/sync*`) carries the engine, with clients in JS
(`packages/api-contract/sync/reference/core` and `client`, shared with the JS reference, with browser
I/O in `web/src/platform/sync`), Swift (`apps/ios/Sync`) and Kotlin (`apps/android/sync-*`).
`windmill_server` serves gym, journal
and roadmap on `/v1/sync`, and the engine is the only writer of their records: web (gym, journal, roadmap), iOS
(journal, gym, roadmap) and Android (gym) write through replicas, every surface's Coach among them, and MCP, gym's import door
and roadmap's doors (A.1) admit as the server (A.2). Production's gym and journal rows were adopted in place
(Appendices C and D), and its roadmaps by [Roadmap on the sync engine](roadmap-on-the-engine.md) §8.1.
`windmill_server_probe` carries the test-only contract. Roadmap's rules (A.1) are carried by the JS reference model
server and the C++ binding.

**Registry contract:** The composed source registry is version 16 with minimum version 16. Roadmap's rails compose
their own registry at version 18, minimum 17, and gym's and journal's theirs at version 17, minimum 17
(§2.4 Product rails). Gym's finite normalized loads carry no registry bound; gym's binding holds every load a write sets within ±2,000 kg
(A.2, Load bound), and a load stored past it stands. Exact zero is a load and an absent target remains
last time. Derived volume and estimates are explicit null when unavailable. Older clients must
upgrade. The explicit `other` equipment value remains supported. All legacy
equipment values and load counts remain stored without migration. `other` counts one external load,
and signed set values remain unchanged. Gym also retains the additive `thread` and `message`
records and `runningTurn` and `picture:<id>` device rows. `composition.json` composes gym, journal and
roadmap, whose versions rise together (§2.4); journal's field shape is unchanged. A keyed record's revival
carries its values only to a server that advertises version 14 (§2.4, §6.4). The [coordinated release runbook](../../backend/deploy/README.md#coordinated-client-cutoff)
records what production's hello advertises, with its receipts. Every other product starts from empty stores.

**Retired REST writes:** gym's former REST write paths answer `410`
`{"error":"This version of the app can no longer save; update it.","code":"client-update-required"}`
before authentication, parsing or data access, and [gym ARCHITECTURE](../../backend/products/gym/ARCHITECTURE.md)
lists them. Journal has no REST page writer. Reads, shares, exports, the import door, echoes and nudges stay
REST. `/v1/sync` has its own `426 upgrade-required` minimum-schema refusal
(§9.1).

**In the engine:**
- record identity, deletion and spent ids;
- stamps, the HLC and the merge;
- per-intent admission, results and commands;
- per-scope sequencing and digests, paged pull and the live channel;
- the client replica: confirmed cache, durable outbox, undo holds, the journal of reversible acts and the
  device scope;
- the replica lifecycle (claim, sign-out) and conformance.

**Outside the engine** (none of these is a synced record):
- The global gym exercise seed catalog.
- Gym session shares and log shares; the roadmap share page, images and gallery; the roadmap
  home-list done/total read.
- Journal echoes, spans, nudges, voice and curation.
- Auth, billing, entitlements and reminders.
- Account deletion and export, which remove every scope an account owns.

---

## §1 Definitions

**D-1 Stamp.** A triple `(ms, counter, actor)`:
- `ms`: an unsigned integer below 2^53;
- `counter`: an unsigned 32-bit integer;
- `actor`: 1–64 bytes of printable ASCII (0x20–0x7E, space included).

It is encoded as the text `ms:counter:actor`, in decimal without leading zeros. The *unset stamp*
`0:0:` has an empty actor and is below every set stamp. Order is defined in §3.1.

**D-2 HLC and actor.** A client replica has one clock state `(ms, counter)`, persisted in
`ReplicaMeta.hlc` and shared by every engine instance (process or browser tab) that uses it. Each
instance has its own actor, minted fresh at every process launch. At a re-identify (§7.11) only the
re-identifying instance takes a new actor; other instances take one at their next launch. The
server has one clock. Actors are:
- a client instance: `r_` plus 12 random `[a-z0-9]`;
- the server: `srv`.

**D-3 Replica.** One device's durable local store for one account binding. Its id is `rp_` plus 32
lowercase hex characters. One device database holds any number of replicas, one of them *active*
(§7.12).

| State | Meaning |
|---|---|
| `anon` | No account. It never pushes. |
| `bound(A)` | Signed in as A. It pushes and pulls. |
| `dormant(A)` | A signed out. The confirmed cache is purged; the outbox is kept, not shown and not sent. |

**D-4 Scope.** The unit of sequencing, authorization, bootstrap and live delivery.

| Kind | Server key | Wire reference | Read | Write |
|---|---|---|---|---|
| product | `acct:<A>/<product>`, a product the registry declares | `self/<product>` | A | A |
| tree | `tree:<T>` | `tree/<T>` | owner; anyone while its `opens` field holds an opening value (§2.4) | owner |
| overlay | `acct:<A>/overlay/<T>` | `self/overlay/<T>` | A, while A can read `tree:<T>` | A, while A can read `tree:<T>` |
| device | client only | `device/<product>` | the replica | the replica |

`self` resolves to the authenticated account. A device scope is never sent and never merged. The
products are those the registries declare (D-7); the `probe` product exists only in test and dev
builds.

`<T>` is non-empty and holds neither `/` nor U+0000. A reference that breaks this names no scope and
reaches no store: a pull or a `sub` answers it `not-found`, and an intent naming it is `invalid`
(§6.1 step 2).

**D-5 Scope state.** A server scope is `absent`, `alive` or `dead`.
- `tree:<T>` is created by, and dies with, its governing record `T`: a record, in its owner's
  product scope, of the type whose `governs` is `tree` (§2.4).
- Every `acct:*/overlay/<T>` dies in the same transaction as `tree:<T>`.
- Product scopes are alive for the account's lifetime.
- A dead scope never becomes alive (INV-13).

**D-6 Record.** `(scope, type, id)` with:
- an optional life `[alive|dead, stamp]`;
- an optional `born` stamp (the stamp of its create);
- named fields;
- the server-assigned `seq` (the scope seq of its last change);
- `rc` and `ru`: server receipt ms of the create and of the last change.

**D-7 Registry.** A registry file (`*.registry.json`) declares products, types, fields and commands,
in the format of `packages/api-contract/sync/registry.schema.json` (§2.4). It is code-generated into
all four implementations.

**D-8 Identity class.** Each type has one:

| Class | Id | Presence |
|---|---|---|
| `minted` | CSPRNG, or seeded; in the type's pattern | life; death is terminal unless the type is `revivable` |
| `derived` | a CSPRNG id or `derive(label)` (D-26) | as minted; spent ids also reach clients (§6.7) |
| `keyed` | a natural key: a date, an id, or an array of ids | optional life, re-creatable by a newer stamp |
| `singleton` | a fixed name | none; it always exists |

A minted or derived type has an id space: `scope` or `global` (unique across all scopes of the type).
A **seeded** id is `<seed>-<n>`: a CSPRNG-minted id of the same scope, `-`, and a decimal ordinal
`n ≥ 1`. It is unique and unpredictable as its seed is, and a retried multi-write that repeats its
seed and ordinals produces the same ids. A type whose ids may be seeded declares `seeded`: the
seed's maximum length and the largest ordinal, so that `<seed>-<n>` fits its id pattern; seeds are
minted within that bound. A type's `mint` declares how a CSPRNG id is minted: prefix, alphabet and
length (§2.4). A client draws a minted id again while it is taken (§4.4).

**D-9 Field kinds.**

| Kind | Meaning |
|---|---|
| `lww` | last writer wins (§3.2) |
| `ranked` | the value of higher rank wins, then the later stamp (§3.2); the registry ranks the values |
| `fww` | first writer wins (§3.2) |
| `const` | joins as `fww`; a client writes it only in the create |
| `time` | a device-reported instant, an integer epoch ms; joins as `const`; clamped at admission (§10.4) |
| `serial` | an integer assigned by the server at admission; command predictions may overlay it locally, never write it |
| `text` | a string merged by the server, or replaced by a command (§6.11); clients never join it |

Every field also has:
- a **writer**: `client`, or `server` (only the server writes it);
- bounds, with a stated **unit**: `chars` (Unicode code points) or `bytes` (UTF-8), plus a
  `domain` (which carries any `quantum`) where the field has one. A bound on a value that is not a
  string measures the value's `jcs` encoding.

`lww`, `ranked`, `fww`, `const` and `time` fields, life and born are **lattice fields**. `text` and
`serial` are **server-sequenced**.

**D-10 Reference.** A record identity a registry declares inside a value: a key part of a keyed type, a
field or command argument typed `ref<type>`, or a typed leaf that a `refPaths` entry names (§2.4
References). It holds an id of its type, or null where it is nullable, and names the record
`(scope, t, id)` in the scope it declares. It drives dependent folding and the write map (§7.7). Beyond
the `parent` rule (§6.1 step 10), a reference requires no record to exist; it grants no access and adds
no scope to admission's locks or effects.

**D-11 Spent id.** An id whose record is dead, for a type whose death is terminal. A spent id is
never alive again (INV-2).

**D-12 Delta.** A partial record state: `(type, id)` plus any of life, born and fields with stamps.
A text field carries `{text, base}` (§6.11). A minted or derived delta always carries `born`.

**D-13 Intent.** The unit of admission: deltas for records of one scope, an optional guard list
(D-19), an optional command (D-20) and an optional `gestureId`. It is admitted atomically.

**D-14 Gesture.** One user act. `commit` (§7.1) turns it into one intent (atomic) or one intent per
record. The intents of one gesture share one stamp and one `gestureId`.

**D-15 Intent states and outcomes.** States: `held`, `ready`, `sent`, `acked`. Terminal outcomes:
- `undone`: Undo or retire while held, an anonymous gesture superseded before binding (§7.1
  step 4), and every dependent entry that their silent fold empties (§7.3);
- `resolved`: `ok`, and the scope's cursor covers it;
- `refused`: a notice holds it;
- `discarded`: the person discarded it (sign-out Discard, a lineage decision, or an explicit
  discard of a dormant replica, §7.10).

Transitions are in §8.1.

**D-16 Result.** The server's one final answer per intent (§9.3):
- `ok`: with the scope seq after admission, a command's write map, and a detail;
- `refused`: with a code.

**D-17 Notice.** The durable, per-product client record of a refused intent, holding the code, the
intent's content and the content of the dependents folded into it (§7.7). A product MAY dismiss a
notice, which hides it; content that later folds into a dismissed notice shows it again. A dismissal
answers true when the active replica holds the notice, dismissed already or not, and leaves it
dismissed. A notice the active replica does not hold (another replica's, once the active replica
changed, or an id no notice has) is left alone: its dismissal answers false, as a release does for an
entry no longer held, changes nothing and is no failure, neither throwing nor reporting. A notice that
an outbox entry's `orphanOf` names is never deleted.

**D-18 Seq, epoch, cursor.**
- `seq`: a per-scope counter, incremented once per committed intent that changes the scope.
- `epoch`: one random string for the whole server database, of 1 to 64 bytes that `jcs` prints
  unescaped, regenerated when the database is restored from a backup. An authenticated push response
  carries it on conflicts as well as successes; clients coordinate a changed epoch with successful
  results before retrying (§7.4).
- A cursor is `(epoch, mode ∈ {boot, live}, seq, key?, asOf?)`, encoded as §9.4 states; clients
  decode it.
- The *scope digest*: a per-scope sum of the hashes of the scope's alive rows (§6.12).

**D-19 Guard.** `(type, id, field, stamp | null)`. It holds iff the stored register's stamp equals
`stamp`, or the register is unset and `stamp` is null.

**D-20 Command and write map.** A command is a named server function (§6.4, Appendix A) that runs
inside admission and produces server-stamped deltas. Its `ok` result always carries a **write map**,
possibly empty: one entry `{t, id, from?, born?, f?}` per record it wrote or resolved to, giving the
id it mapped `from`, the record's `born`, and the stamp of every field it wrote (§7.7).

**D-21 Hold.** A `releaseAt` on the intents of a destructive gesture. They are `held` (not sent)
until released (§7.3).

**D-22 Views.** `confirmed` is the cache of server rows. `drawn` and `stored` are the predictive
views (§7.6).

**D-23 Origin.**
- `replica(R, n)`: a client push.
- `server(A, requestId?)`: MCP, REST API, or a server-internal command.

**D-24 Cap.** A per-type ceiling on alive records in a scope, enforced by the growth rule (§6.5).

**D-25 Fractional key.** The jitterless base-62 order key of the reference model
(`packages/api-contract/sync/reference/core/fracindex.js`).
- Keys compare bytewise, and a list sorts by `(key, id)`.
- `between(a, b)` returns a key strictly between `a` and `b`.
- When two neighbours hold equal keys, a key inserted after the first of them is
  `between(a, the next greater key)`.
- **List.** The list of an order field, in a view, is every visible record (§7.6) of its type in the
  scope that holds the field. A list per parent needs a split the registry declares, and the registry
  format declares none.
- **Drop position.** A member placed into a list, by a move or an anchored create (§7.1 step 4),
  takes a key between the *anchor*, the row immediately above the drop point, and the first
  `stored` row whose key is greater than the anchor's, the placed member excluded. At the top it
  goes before the first `stored` row; with no such `stored` row, after the anchor. The anchor is
  looked up in `drawn`, then in `stored`: it may be a row only `drawn` holds, or a member inside a
  delete window (§7.3), which only `stored` holds. A member inside a delete window so also keeps
  its stored place. A member moved below itself is its own anchor: it takes a key between its
  drawn key and the first greater `stored` key, and keeps its place.

**D-26 Derived id.** `derive(label, fallback, taken, maxChars?)`:

```
base := ""
for each byte c of UTF-8(label):
  if |base| = 40: stop
  if c ∈ [A-Za-z0-9]: append lowercase(c)
  else if base ≠ "" and last(base) ≠ '-': append '-'
remove trailing '-' from base
if base = "": base := fallback
if maxChars is present:
  base := first maxChars Unicode scalars of base, with trailing '-' removed
  if base = "": fail
id := base; k := 2
while id ∈ taken:
  suffix := "-" + decimal(k); k := k + 1
  stem := base
  if maxChars is present:
    room := maxChars - |suffix|
    if room < 1: fail
    stem := first room Unicode scalars of base, with trailing '-' removed
    if stem = "": fail
  id := stem + suffix
return id
```

`maxChars` is the type's `idDomain.max` when it declares an ID domain, and absent for a pattern.
A bounded derivation keeps the spelling of every retained Unicode scalar; it never normalizes.
A bound with no room for a nonempty stem and a collision suffix fails as a malformed commit, before
anything is saved.

`taken` is every alive, spent and pending id of the type in the scope, plus ids already chosen in
the same gesture.

**D-27 Lineage.** The account an outbox entry was committed under: an account id, or `anon` when it
was committed signed out. It is set at commit, and changes only when the lineage rule adds the
entry to an account (§7.10). So every entry of a `bound(A)` or `dormant(A)` replica has lineage A,
and every entry of the `anon` replica has lineage `anon`.

---

## §2 State

### §2.1 Server: generic platform tables

```sql
sync_meta    (epoch text not null)                           -- one row
sync_scopes  (key text primary key, kind text, owner uuid, governed_by text null, -- '<scope>#<type>#<id>'
              state text, seq bigint not null, counters jsonb not null,
              digest bytea not null, dead_at timestamptz null)  -- digest: the scope digest (§6.12)
sync_replicas(replica text primary key, account uuid not null, last_n bigint not null, last_seen timestamptz)
sync_results (replica text, n bigint, digest bytea not null, result jsonb null, faults int not null,
              primary key (replica, n))
sync_spent   (scope text, type text, id text, born text null, life_stamp text not null, seq bigint not null,
              primary key (scope, type, id))            -- born null for a keyed type; indexes (scope, seq), (type, id)
sync_requests(account uuid, request_id text, digest bytea not null, state text,   -- running | done
              result jsonb null, started_at timestamptz, primary key (account, request_id))
```

### §2.2 The envelope on typed product tables

Each table storing a synced type holds its typed columns as the truth, and:

| Column | On |
|---|---|
| `scope_key`, `seq`, index `(scope_key, seq)` | every synced table |
| `rc`, `ru` | every synced table |
| `<field>_stamp` | every lattice field |
| `born`, `life_stamp` | every type with life |
| `life` | types whose table keeps dead rows (`deadRows: keep`) |
| `<field>_rev`, `<field>_merged` | every `text` field |

- With `deadRows: spent`, the typed row is deleted at death and `sync_spent` holds
  `(id, born, life_stamp, seq)`.
- One table MAY host several types, each with its own envelope columns.
- Superseded text heads are kept in the product's revision table, keyed by `rev`.
- A foreign key between synced tables has no `ON DELETE` action, but for a table holding one
  record's register, whose rows go with that record's row. Nor does a synced table's foreign key to
  any other table, but for its account's row: account deletion purges every scope the account owns
  (§2.3 `purge`). Every referential consequence of a delete is a write by admission, in the same seq
  (Appendix A lists them). `apply` writes the consequences before it removes the parent's typed row,
  children first.
- A table adopted in place (Appendices C and D) MAY take its scope from an existing column in place of
  `scope_key`, with the index `(<that column>, seq)`.

### §2.3 The `SyncType` port

Platform code owns admission, identity, guards, counters, seq, results and spent ids. Each product
implements one port per type in its own adapter.

```cpp
struct Row    { Type t; Id id; std::optional<Life> life; std::optional<Stamp> born;
                std::map<Field, Reg> f;                 // lattice fields: [value, stamp]
                std::map<Field, TextVal> x;             // text: {text, rev, merged}
                std::map<Field, Json> v;                // serial values
                Seq seq; Ms rc, ru; };
enum class IdState { none, foreign, alive, dead };
struct Locked { IdState state; std::optional<Row> row; };
struct Change { Locked before; Row after; };
class SyncType {
 public:
  virtual const TypeDef& def() const = 0;
  virtual std::map<Id, Row> lock(Txn&, const ScopeKey&, std::span<const Id>) = 0;    // this scope's typed rows, FOR UPDATE
  virtual std::set<Id> elsewhere(Txn&, const ScopeKey&, std::span<const Id>) = 0;    // global ids held outside this scope (§4.2)
  virtual Verdict check(Txn&, const AdmitCtx&, std::vector<Change>&) = 0;             // product rules on joined records
  virtual void apply(Txn&, const ScopeKey&, Seq, const std::vector<Change>&) = 0;     // typed rows, revisions, projections
  virtual std::vector<Row> feed(Txn&, const ScopeKey&, const FeedQuery&) = 0;         // keyset (seq, type, id)
  virtual std::uint64_t count(Txn&, const ScopeKey&, const FeedQuery&) = 0;           // a boot's total (§6.7)
  virtual std::optional<std::int64_t> maxSerial(Txn&, const ScopeKey&, Field, const std::map<Field, Json>& match) = 0;
  virtual std::optional<std::string> revisionText(Txn&, const ScopeKey&, const Id&, Field, Seq rev) = 0;
  virtual void purge(Txn&, const ScopeKey&) = 0;                                      // G5 and account deletion
  virtual void sweep(Txn&, Ms now) = 0;                                               // G6
};
```

The engine composes each id's state (§4.2) from `lock`, `elsewhere` and its own tables; a product
adapter never reads a `sync_*` table. `maxSerial` serves §6.1 step 11.

Rules return `Effects {byScope: Map<ScopeKey, Delta[]>}` with an explicit origin key; the local
`check` adapter wraps its deltas at that key. `discoverEffectScopes(ctx)` is a pure, default-empty
hook over the raw intent and stable owner reads: the caller's own alive scopes, which only his writes change, each
under his account's lock (§6.1 step 3.2), which his admission holds from before its discovery to its commit; a sweep
changes only dead ones, whose rows discovery never reads and whose heads it answers only as not alive. It declares the complete consequence scope closure before
commands or joined checks run. Command discovery includes the closure of checks triggered by its generated deltas.
The engine invokes each touched rules object once on the complete joined changes; it neither reruns discovery nor
computes a recursive fixed point.
The default local adapter derives its relevant scopes from changes to types bound to that rules
object, including incoming no-op touches. A sole relevant scope rebinds the adapter's context and
reader there while preserving the full changes, original intent and caller. More than one relevant
scope is a technical contract failure unless the rules object supplies scoped effects. A scoped
effects override retains the explicit origin context.

### §2.4 The registry

The registry's format is `packages/api-contract/sync/registry.schema.json`, and that schema is
authoritative. A registry declares its `version` and `minVersion` (§9.2), its `products` (each with
its `surfaces`, its device rows and its refusal `codes`), its `types` and its `commands`. Every
product-specific behaviour the engine applies is registry data or a product binding (Appendix A); the
engine body names no product. Each product ships a registry of its own
(`packages/api-contract/sync/<product>.registry.json`). A deployment composes the registries its
composition names into one: the shared composition `windmill` is `packages/api-contract/sync/composition.json`,
and a product on rails of its own has its own (**Product rails**, below). The composed registries declare one
`version` and one `minVersion`, and no product, type or command name twice. The deployment binds every type and
command they declare, so it never admits a type it cannot store, and its clients compose exactly
those registries: server and client speak one registry, named by its composition and version. A product joins the
composition, and a type its product's registry, in the change that binds it on the server, and the
composition's `version` rises with it (§9.1). `minVersion` MUST rise above every incompatible
version when the envelope shape changes, a declared product or type is dropped, or a rule enforced
by clients changes. Additive products, types and fields do not raise `minVersion`: clients retain
and hash unknown fields and types harmlessly (§7.6). A write a client queued under an older registry is sent
without the names its registry now retires (`retired`, below; §7.4).
The correction arguments (v6) and the
`exerciseName` equipment and load-count registers (v7) are additive; clients use each only when the server advertises the version that
declares it. The v7 registers are optional LWW fields: a writer leaves an unset register absent, and
a null register is refused `invalid`. v7 keeps minimum v4, and the base `exercise.equipment` stays const.
The gym Coach's `thread` and `message` types and the `runningTurn` and `picture:<id>` device rows (v8) are
additive too. The explicit `other` equipment value extends a client-enforced enum, so version 9
requires minimum 9. Unbounded finite normalized gym loads and nullable derived metrics require
version 10 / minimum 10. Sets without a `kind` field require version 11 / minimum 11. Existing
equipment rows and overrides are not migrated. The open workout's editable plan is version 12, minimum 11
(A.2): `session.plan` turns from a const server register into a guarded client `lww` register, which a
client of version 11 never writes and reads as before, and the session's `planRevision` and
`routineRevision`, the `workoutProposal` type, its two commands and the `plan-logged` code are additive.
Roadmap's registry joins the composition at version 13, minimum 11 (A.1): its product, types and commands are
additive, and gym's and journal's registries carry version 13 with it, since the composed registries declare one
version. Version 14, minimum 11, declares `values` on a restore that brings a keyed record back alive (§6.4): a
client sends them only while the replica's latest hello served as its account advertised schema 14 or later, and
otherwise the life alone, which every server admits. Version 15 narrows roadmap's `meta.visibility` and `meta.reach` to
private and public, and `reach` opens at public alone (A.1): a rule enforced by clients changes, so version 15 requires
minimum 15. Sets without an `rpe` field require version 16 / minimum 16. Version 17 opens product rails: from it
hello names the composition (**Product rails**, below), an envelope change, so a composition reaches version 17 at
minimum 17. Roadmap's rails start there, at version 17, minimum 17; the shared composition stays at 16. An
engine-wide threshold is a version no composition has reached when it is introduced.

- **Types:** `scope` (`product:<name>`, `tree` or `overlay`; a registry whose `product:<name>` names no product it
  declares is refused as it loads), `identity`, `idSpace`, `idPattern` or `idDomain`,
  `key` (a keyed type's natural key: an id of another type, or a tuple of such ids, whose types, and
  the types their own keys name in turn, never lead back to the keyed type), `singletonId`,
  `derive.fallback` (D-26), `seeded` and `mint` (D-8), `life`, `wholePut`, `revivable`, `deadRows`,
  `governs`, `origins`, `fields`, `retired`, `cap`, `visibleWhen`, `primary` and `headline`.
- **Fields:** `kind` (D-9), `writer`, `ref`, `parent`, `unit`, `min`, `max`, `domain`, `default`,
  `serialNext`, `rank`, `opens` and `refPaths`.
- **Domains** are structured: `string` (`enum`, `pattern`, `unit`, `min`, `max`), `number`
  (`integer`, `min`, `max`, `quantum`), `boolean`, `fracKey` (D-25), `stamp`, `id`, `json`, `array`
  (`items`, `maxItems`) and `object` (`properties`, `required`, `retired`), each `nullable` or not. Nested bounds
  are domain bounds, checked at §6.1 step 2. A string domain's `min` or `max` states its `unit`, as a
  field's bound does (D-9).
- **IDs:** a scalar type declares exactly one `idPattern` or `idDomain`; a ref or tuple key
  declares `key` instead and inherits every referenced type's ID validation. A singleton keeps
  `singletonId` and its `idPattern`. Only a scope-local `derived` or `keyed` type MAY use
  `idDomain: {type: "string", unit: "chars", min: 1, max: N}`, with no other domain members and
  positive safe-integer `N`. It admits valid Unicode without NUL, counted in Unicode scalar values
  (code points), including one for a non-BMP character. Empty ids, unpaired surrogates, malformed
  UTF-8 and values above the bound are refused. Identity preserves the UTF-8 bytes without
  normalization: composed and decomposed spellings remain distinct. The mint's prefix and every
  scalar it draws from its alphabet MUST produce ids within the domain; `derive.fallback` MUST
  satisfy it too. Minted and global ids, including every governing tree id, retain their patterns.
- **Patterns** (`idPattern`, a string domain's `pattern`, a device row's `keyPattern`) are printable
  ASCII, in a portable subset of ECMAScript regular expressions. A value matches a pattern iff the
  pattern matches the whole value. A pattern is `^`, a body, then `$`. The body holds only literal
  characters other than `^$\.*+?()[]{}|`; `\` before one of `^$\.*+?()[]{}|/`; bracket classes of
  literal characters, those escapes, `\-` and ascending ranges, not beginning with `:`, with no `[`,
  `&`, `~` or `--` inside, and a bare `-` only first or last; groups `(…)` and `(?:…)`, the only place
  a `|` may stand; and the quantifiers `?`, `*`, `+`, `{n}`, `{n,}` and `{n,m}`, each after an atom,
  with `n` and `m` at most 65 535. Anything else (`.`, class escapes such as `\d`, `\s`, `\w` and `\b`,
  negated classes, backreferences, lookaround, lazy quantifiers, flags) makes the registry invalid.
  Each atom so matches one ASCII character, whether bytes or code points are counted. These semantics
  define a match, not any named regex engine: an implementation matches by them, with an engine that
  honours them for the subset or with a matcher of its own, and never by a search, which in some
  dialects lets `$` match before a final line terminator.
- **Commands:** `name`, `scope` (as a type's), `origins`, `serverInternal`, `beforePull`, `args` (each of type
  `json`, `time`, `instant` or `ref<t>`, `optional` or not, with a `domain`), `predicts`, optional
  `scopedEffects: true`, optional `engine: "capture" | "restore"`, optional `inverse: true` and optional
  `refPaths`. The engine tag requires `scopedEffects` and empty `args`; the platform binds the command. Capture
  runs the ordinary intent deltas, checks and consequences without a product command mutation. Restore
  writes back earlier values under conditions (K-3, §6.4): its `predicts` names the types it restores,
  each of its own scope kind and none governing a tree, and it declares no `refPaths`, its arguments being
  §6.4's fixed shape. `inverse: true` marks a product command an Undo or Redo recipe runs: it requires
  `scopedEffects` and no engine tag, and declares exactly one required `json` argument, `input`; its wire
  arguments are `{input, evidence}`, the engine building `evidence` (§6.4). An opted command may predict
  registered types outside its origin scope; whole-put types remain excluded. A registry author opts a
  command by the size of its `ok`: one whose result can pass `PUSH_RESPONSE_MAX_BYTES` alone, in the
  widest push response (§9.3), declares `scopedEffects`, which gives it `SCOPED_RESPONSE_MAX_BYTES` and a
  batch of its own (§6.2 step 5); an ordinary command's result that passes it is refused `too-large`
  (§6.1 step 16).
- **References** (E-8). A field of kind `lww`, `fww` or `const` without a scalar `ref`, and a command,
  MAY declare `refPaths`: typed leaves `{path, type, scope, nullable?, role?}`. `path` is literal object
  property names, relative to the field's value or to the command's `args`, whose first name is a `json`
  argument; it holds no array index, wildcard or expression. A declared leaf holds a string id of
  `type`, a type whose ids are not tuples, or null when `nullable: true`. `scope` names where the
  identity lives:
  - `{kind: "origin"}`: where its type lives, seen from the holder's scope: its product scope, or the
    tree or overlay of the holder's own tree; a holder in a product scope names no tree or overlay type
    so. Every key part, `ref` field and `ref<t>` argument names its record so, and a client compiles
    each as a leaf of this kind, beside one for the record's own id (none for a singleton), which holds
    that id in whatever shape it takes, a tuple included;
  - `{kind: "fixed", value: "self/<product>"}`: that declared product's scope, which holds `type`;
  - `{kind: "treeFrom", path}`: `tree/<id>`, or the caller's `self/overlay/<id>` for an overlay type,
    where `<id>` is what the leaf at `path` holds: an ordinary leaf of the same declaration (a
    `ref<t>` argument included) whose type governs trees. `type` lives in a tree or an overlay.

  `role: "creation"`, on a command's leaf only, proposes the id of a record the command creates, of a
  minted or derived type it predicts. It is admitted as the command's own create, names no existing
  record, is never a dependency and is renamed by no map but its own command's retained target (§7.7
  step 0). A leaf is declared once and never inside another leaf, a scalar `ref` argument and a path to
  the same name included. A path through an `object` domain names declared properties and ends at a
  `string`, `id` or `json` domain; a `json` domain leaves the rest open. A registry that breaks any of
  these is refused as it loads.

  Admission checks the declared leaves at §6.1 step 2, and a record's id, key parts, `ref` fields and
  `ref<t>` arguments there as values, by their patterns and domains. A client compiles every leaf of a
  registry once, those included, and that one traversal serves the commit's checks (§7.1 step 4),
  dependents (§7.7 step 3) and every id map (§7.7 write map). A leaf is found by walking its path from the
  holder's value: absent, null under a null object on the way (which names nothing), null, a value, or
  malformed where something other than an object stands where the path continues. Unannotated JSON and
  text are never read.

The engine applies:
- `parent: true` marks the one `ref` field whose target must be alive (§6.1 step 10).
- A `fracKey` field, an order field (D-25), belongs to a minted or derived type.
- `rank` gives each value of a `ranked` field an integer rank; its keys are the field's domain.
- A type's `origins` always include `replica`: a replica MAY create a record of any type, by a
  delta or through a command as its binding allows, and the product's `check` re-checks it (§6.1
  step 10).
- `primary` marks the types whose records make an account hold records in the product (§9.2).
- `headline` marks at most one primary type of a product scope per product: the type hello's
  `holdings` tallies (§9.2). A registry that marks a type of a tree or overlay scope, a type that is
  not primary, or two types of one product is refused.
- `visibleWhen` lists fields: a record of a type without life is visible iff one of them holds a
  value other than null or `""`; a text field must contain a non-whitespace code point under §6.11's
  ECMAScript whitespace set. Without it, the record is visible iff it holds any lattice register
  or text, whatever the value; serial values do not count.
- `governs: tree`: each record of the type governs `tree:<id>` (D-5). A governing type is minted,
  in the `global` id space, and not revivable.
- `revivable` marks a minted or derived type whose death is not terminal (D-8): its dead rows keep their
  fields (§6.10 G1). A keyed type is never revivable, since a put brings it back (§4.3) and its dead rows
  keep no field. A registry that marks any other type revivable is refused.
- `opens`: on a `server`-written field of a `tree`-scoped singleton, the values that open the tree
  to every reader (D-4).
- `beforePull`: a server-internal command that runs before every pull of its scope, unless the scope
  is absent, in its own admission with the scope owner's server origin (§6.7).
- A `time` argument is device-produced, like a `time` field. An `instant` argument is chosen by the
  user.
- `quantum`, on a number domain at any depth (a field's, an item's, a property's, an argument's): a
  positive integer, or `1/k` for an integer `k` (so `1 / quantum`, in IEEE-754 doubles, is an
  integer: 0.5 and 0.01, never 0.3 or 2.5). The server admits only numbers on it (§6.1 step 2), and
  a client rounds every number of a change's field values and of a command's arguments to it (§7.1
  step 4).
- `wholePut`, on a keyed type with life, no text field and only `lww` client-written fields: each
  record is one fact, whose newest save wins whole. Every put that leaves the record present writes
  every client-written lattice field and asserts presence with a fresh life, all at one stamp (§7.1
  step 4). So the newest save wins every field, and a save newer than a delete, held or not, makes the
  record alive again (INV-2). Admission refuses any other delta of the type (§6.1 step 2). Such a
  record is written only by deltas: no command writes one and no product check appends one, and the
  registry refuses a command whose `predicts` names the type.
- `default`, on a lattice field: the value a reader takes while the register is unset. It is on the
  field's domain, and the engine never stores or sends it.
- `codes`: the refusal codes a product's `check` and commands answer beyond the engine's (§9.6). No
  code is an engine code, and no two products declare one.
- `retired`, on a type or an object domain: the field and text names the type, or the property names the
  domain, once declared and declares no longer. A name is declared or retired, never both: a registry that
  does both is refused as it loads. Admission ignores the list, and refuses a name the registry does not
  declare `invalid` as before (§6.1 step 2). A client's sender drops a retired name from a write queued
  under a registry that declared it (§7.4); a name the registry neither declares nor retires stays, since a
  newer registry may declare it.

#### Product rails

A product's **rails** are a deployment that serves one composition: its own service, store and process, its
door base and its live socket. The C++ server serves the shared composition `windmill`, version 16, which composes
gym, journal and roadmap. Roadmap's rails serve the composition `roadmap`
(`packages/api-contract/roadmap/sync/composition.json`, version 18, minimum 17) from a service of its own
([roadmap-service.md](roadmap-service.md)). Gym's rails serve the composition `gym`
(`packages/api-contract/gym/sync/composition.json`, version 17, minimum 17) from the service
[gym-service.md](gym-service.md) specifies, and journal's the composition `journal`
(`packages/api-contract/journal/sync/composition.json`, version 17, minimum 17) from the service
[journal-service.md](journal-service.md) specifies. A client keeps one store for each rails it syncs with, with its own
replicas, door base and live socket, and each store speaks its rails' composition alone.

- **Composition in hello.** From composition version `HELLO_COMPOSITION_SCHEMA` (17), every `200` hello MUST
  answer `composition` (§9.2), the name its composition manifest gives (`composition`). A registry served without
  a manifest, such as the corpus's probe, is named by its `registry`. No other status carries it; a `composition`
  that is not a string is none. Below `HELLO_COMPOSITION_SCHEMA` a hello answers none and a replica reads none, so
  the C++ server and its clients stay as they are. The field is an envelope change gated by version, as §9.1
  requires of every envelope change: a composition reaches `HELLO_COMPOSITION_SCHEMA` at minimum
  `HELLO_COMPOSITION_SCHEMA` (above). Every implementation names the threshold as one constant, as it names the
  version that declares a keyed revival's values.
- **Hello first.** A replica whose composition's `version` is `HELLO_COMPOSITION_SCHEMA` or more sends no pull,
  push or live upgrade after an engine start until a `200` hello names its composition. A `200` hello that names
  none, or another, MUST stop it: the replica applies nothing of that hello, not its offset sample (§10.4), its
  `schema` (§9.2) or its `as` (§9.1), and reports why, `composition-missing`, or `composition-mismatch` with the
  name served.
- **The stop.** A stop holds the whole store, every replica of it, as `upgradeRequired` does (§7.4): it is kept
  in memory, published in `SyncStatus` as `compositionStop` with its reason, and filed once as a telemetry issue.
  While it holds, the store sends no pull, push or live upgrade, and commits queue as they do offline. Hello is
  retried on §7.5's start, foreground and reconnect triggers, backing off as the sender does (§7.4). A `200` hello
  that names the composition clears the stop; a hello of any other status leaves it.
- **Credentials.** Every rails service accepts exactly §9.1's credentials, under §9.1's rules, and resolves each
  through the platform that owns sessions. A rails service MUST NOT mint, set or clear a credential: sign-in,
  sign-out and the session cookie's scopes stay the platform's, so one session serves every rails a client
  syncs with.
- **Revocation.** A session's deletion (§6.8) MUST complete only once every rails service has acknowledged its
  revocation. In the transaction that makes the credential unusable, so its resolution answers unknown at once,
  the platform records durably the revocation it owes each rails service, and it answers the deleting request
  then. It asks each rails service to drop what it holds of the credential and to close the session's live
  sockets before answering, retries each owed revocation across restarts until that service acknowledges it, and
  deletes the session after the last acknowledgement. So §6.8's bound holds on every rails: no frame follows the
  deletion. Resolution answers the session's expiry with its account, and a rails service's cache never serves a
  credential past that expiry.
- **Moving a product.** While a product moves to rails of its own, the shared composition keeps composing and
  binding it and withholds it (§9.2), which changes no version, so no client of the shared composition has to
  upgrade. Dropping the product from the shared composition is a later, normal release: a dropped product
  raises `minVersion` (above). A device whose shared store holds the product's rows and unsent work carries them to
  the store of the product's own rails (§7.13).

### §2.5 Client: the local store

The store MUST provide atomic, durable transactions spanning every table below.

```ts
type DeviceMeta  = { forkGuard?: string, pendingSignIn?: { account: string }, carried?: string[] }  // one per local database
type ReplicaMeta = { replica: string, state: 'anon'|'bound'|'dormant', account?: string,
                     nextN: number, hlc: {ms: number, counter: number}, hlcHigh: Stamp, admittedHigh: Stamp,
                     serverOffsetMs: number, offsetSamples: {offset: number, rtt: number}[],
                     clockReading?: {wall: number, mono: number, boot: string},
                     serverEpoch: string | null, ackThrough: number, authPaused: boolean,
                     serverSchema?: number }  // the schema the latest hello served as `account` advertised (§9.2)
type ConfirmedRow = Row                                  // keyed (replica, scope, type, id); replaced, never joined
type SpentId = { replica, scope, type, id, born, seq? }  // derived types only
type CursorRec = { replica, scope, cursor: string | null, digest: string, booted: boolean,
                   behind?: true, mismatchReset?: true, digestStop?: string }
type KnownScope = { replica, scope, kind: 'gone' | 'not-found' }
type OutboxEntry = { localId, replica, gestureId, lineage: string /* account id | 'anon' */, scope,
                     state: 'held'|'ready'|'sent'|'acked', stamp: Stamp,
                     commitOrder: number, releaseAt: number, n?, digest?, intent: Intent,
                     predict?: Delta[], predictions?: ScopedPrediction[], acceptedEffects?: EffectReceipt[],
                     baseTexts?: Record<string, string>,   // (t, id, field) → text edited from
                     resultSeq?: number, resultEpoch?: string, orphanOf?: string,
                     writeTargets?: {t, from: Id, id: Id, born?: Stamp}[] }
type ScopedPrediction = { scope: ScopeRef, d: Delta[], resultSeq?: number, covered?: true }
type NoticeContent = { scope?: ScopeRef /* a dependent's: the scope its entry was committed in */, d?: Delta[],
                       cmd?: Cmd, predictions?: ScopedPrediction[], dependents?: NoticeContent[] }
type Notice = { id, replica, scope, code: RefusalCode, detail?, content: NoticeContent, at,
                dismissed?: true }
type DeviceRow = { replica, product, key, value: Json }  // device/<product>
type JournaledRow = { product, key, before: Json | null, written: Json | null }   // §7.3 Device rows
type ReversibleAct = { version: 1, replica, actId: string /* its gesture id */, retained: boolean, local?: JournaledRow[],
                       sourceEntries: { localId, originScope: ScopeRef, recipes: UndoRecipe[],
                                        preimages: { target: Target, value: Json, rowSeq: number | null,
                                                     epoch: string | null, record?: { born?, f?, x? } }[],
                                        written: { target: Target, value: Json }[],
                                        attempts: { epoch, n, outcome: 'ok' | 'refused',
                                                    acceptedEffects?: EffectReceipt[] }[],
                                        unavailable?: true }[] }
type InverseRequest = { version: 1, replica, requestId, sourceActId, inverseActId,
                        state: 'waiting' | 'materialized' | 'settled', requestedAt: number,
                        localChanged?: boolean,
                        slots: { localId, commitOrder, originScope: ScopeRef, recipe: SlotRecipe,
                                 state: 'waiting' | 'materialized' | 'settled', skipped?: { code }[],
                                 outcomes?: { index, s: 'applied' | 'skipped', code? }[], changed?: boolean }[],
                        result?: InverseResult }
type SlotRecipe = { kind: 'restore', command, operations: (
                      | { kind: 'field', target: Target, before: Json, reference?: VersionReference,
                          record?: { born?, f?, x? } }
                      | { kind: 'createdRecord', record: RecordAddress }
                      | { kind: 'createRecord', record: RecordAddress, values: { f?, x? },
                          reference: { kind: 'recordAbsent', epoch: string | null } })[] }
                | { kind: 'command', command, input: Json, evidence: EvidenceSelection }
                | { kind: 'withdrawn', command }
type CancellationReceipt = { version: 1, replica, inverseActId, cancelledActId, retained?: false, local?: JournaledRow[],
  sourceEntries: { localId, originScope: ScopeRef, command?: true }[], units: (
  | { kind: 'field', ownerLocalId, target: Target, redoValue: Json, restored: VersionReference,
      restoredValue?: Json }
  | { kind: 'createdRecord', ownerLocalId, record: RecordAddress, redoValues: { f?, x? },
      restored: { kind: 'recordAbsent', epoch: string | null } })[] }
type VersionReference = { kind: 'accepted', epoch: string | null, version: E7Version }
                      | { kind: 'pending', localId, target: Target }
                      | { kind: 'unbound' }
                      | { kind: 'fieldAbsent', epoch: string | null, recordBirth: VersionReference | null }
```

- `replica`, in every record above but `ReplicaMeta`, names the replica by the store's handle, which
  a re-identify leaves alone; its id is `ReplicaMeta.replica`, and nowhere else (§7.11).
- `hlcHigh`: the greatest stamp this replica minted or observed.
- `admittedHigh`: the greatest stamp in any row the server sent (pull, live) or in an acked entry.
- `CursorRec.digest`: the scope digest (§6.12) of the replica's confirmed rows of the scope. A boot
  into staging keeps its own digest until the swap (§7.5).
- `CursorRec.booted`: the scope's first pull is complete, a boot having finished with the cursor
  live (§7.5). It is deleted with the scope's cursor.
- `CursorRec.behind`: the scope's rows may not be the server's at the cursor's seq: the last page
  applied to the scope ended short of its head (`more`), or a chunk of a page committed and the
  page's last did not (§7.5 step 2). No `change` frame applies inline while it is set (§7.5 step 3).
- `CursorRec.mismatchReset`: a digest mismatch reset the scope, and no check has matched since
  (§7.5).
- `CursorRec.digestStop`: the app version at which digest checks of the scope stopped (§7.5).
- `SpentId.seq`: the `seq` of the dead row the spent id came from (§7.5), which a preimage of the record
  reads as its `rowSeq` (§7.3). A spent id that keeps no `seq` gives a preimage none.
- `KnownScope`: a tree or overlay scope known gone or not-found (§7.5), which §7.1 step 2 refuses.
- `Notice.dismissed`: the product dismissed the notice, and no content has folded into it since
  (D-17).
- `OutboxEntry.stamp`: the gesture's stamp (§7.1 step 3), which only `clock-skew` recovery moves
  (§7.7). `localId` is `<gestureId>/<k>`, the gesture's k-th intent from 0; gesture ids, and so local
  ids, are unique on the device.
- `OutboxEntry.writeTargets`: a command's retained source-to-resolved identities (§7.7). They
  survive epoch recovery and an empty replay map; they are local metadata, never sent as intent data.
- `DeviceMeta.forkGuard`: a random token for the whole local database, kept both in it and in
  storage excluded from device backups (iOS `isExcludedFromBackup`, Android `noBackupFilesDir`). Web
  runs no fork guard.
- The browser engine's `DeviceMeta` also keeps `formerReplicas`, the latest 32 replica ids its store let go (one a
  re-identify replaced, a removed replica's), which with its replicas' ids are every id a session can still name, and
  `storeCleared`, its mark of a clear the backend reported, naming the account it was told for ([the web as a
  device](web-device-parity.md) §7 Cleared).
- `DeviceMeta.pendingSignIn`: an incomplete sign-in, resumed at the next engine start (§7.10).
- `DeviceMeta.carried`: the products carried out of this store, or into it (§7.13).
- `DeviceRow`: a product's own device work, which only its product reads and writes. The browser
  engine answers the active replica's rows of a product (`readDeviceRows(product)`, frozen, the same
  object while they stand), and drops one kind of them, the registry's device row `row` matched by
  its `keyPattern`, from every replica, a dormant one's included, in one transaction
  (`dropDeviceRows(product, row)`). Inside the transaction that applies a push result, a product's
  `onPushResult` gets that result's `PushAnswer`, whose `editDeviceRows(product, edit)` changes the
  sending replica's rows of the product. A product reaches its rows through these, never into a replica.
- `liveHint` (§7.4) is not stored: the product's view rule computes it when the sender backs off
  (Appendix A).
- `ReversibleAct`: the journal of an act opted into Undo (§7.3 Undo of an act), in its replica's
  namespace, never shared across replicas. Its preimages and written values are local user data and its
  ids private sync data: neither enters telemetry, logs or reports. A preimage's `rowSeq` is the row it was
  read over, the confirmed row or else the dead row the record's `SpentId` keeps (null where neither holds
  one), moved past each earlier write of the record in its replica whose receipt continues it (§7.3),
  counted in `epoch`; an inverse act's is the row its restore wrote over. A life's preimage keeps the
  record it read (`record`), which a revival draws. `written` is the value the act left in each target, which
  a Redo writes back. A source with no recipes was named for
  evidence only. `unavailable`
  marks a source whose history is lost: an epoch change took it, its `ok` came without a readable receipt,
  or its scope ended, which also empties its recipes, preimages and written values. `InverseRequest`: one
  Undo or Redo of an act; its slots are outbox entries (`OutboxEntry.inverseOf` names the request) whose
  recipes hold the same private values until the slot settles, when its recipe becomes `withdrawn`.
  `skipped` lists the codes of the operations a slot skipped before sending. A `CancellationReceipt`'s
  `sourceEntries` are the cancelled entries, `command` marking one that ran a product command.

**The writer.** The store runs one writing transaction at a time. A commit (§7.1) waits for the
writer, and the person waits for the commit, so the engine's other transactions are short. This is a
latency intent, not a conformance item (§11):
- Each of them SHOULD hold the writer at most `WRITER_SLICE_MS` as the M11 benches measure it, on an
  M3 Pro Mac and the iOS 26.3 simulator (the oldest supported iPhone is estimated 3–4× slower), and
  a commit waiting for the writer SHOULD take it before the engine's next transaction. On Android the
  runtime holds the engine lock, which every write takes, for the whole of a pull response, so a commit
  there waits for all of the response's chunks.
- Three steps may take several transactions for this: a pull page applies in chunks, the entries its
  cursor covers settle in slices (§7.5 step 2), and a push answer's results apply in batches (§7.4).
  A batch's hold follows what its results name, never what the outbox or the journal holds besides:
  a result reads its own entry, the queued entries whose deltas, predictions or guards name a record
  its receipt names, and the preimages of those records. The Swift store reads and rewrites a queued
  entry its receipt's versions move at those records alone: it finds their deltas and guards in the
  stored entry and replaces them where they stand, with SQLite's JSON functions, never decoding or
  encoding the rest, so the stored entry stays whole for every build that reads it (§7.8). It patches in
  place only on a SQLite at least the version its byte-fidelity tests have passed on (3.51.0), read at the
  open, and on any older one reads and writes such an entry whole. What such a
  result still pays grows with that entry's bytes, which `PUSH_MAX_BYTES` bounds: each of 5,000 entries
  of one birth beside a Delete of all 5,000 holds the writer at most about 20 ms on the M3 Pro Mac, and
  beside an unsent Delete of 2 MB, the bound, about 27 ms a result, past the slice. One
  entry's own ACK is never split: its result is one transaction, whose hold grows linearly with that
  entry's own deltas and MAY pass `WRITER_SLICE_MS`: one entry of 5,000 opted births holds it about
  0.8 s on the M3 Pro Mac, and of 1,000 about 0.17 s.
  The Swift store's settling slice holds the writer for the entries it settles: it reads those
  entries, one more, and for a joined projection the queued entries it rebases, never the journal or
  the entries the journal's acts name, since resolving an entry changes neither. A slice resolves one
  entry at least, whose own read grows with its deltas: in the pull after 5,000 entries of one birth and a Delete of all 5,000,
  each slice of the births holds the writer at most about 18 ms on the M3 Pro Mac, and the slice that
  resolves the Delete about 50 ms. The Swift store's page chunk and live frame read the journal only
  where they may end a scope (a gone or not-found page, or a dead governing row among their rows), which
  takes that scope's values out of it; any other reads its rows and entries alone, so beside the
  Delete of 5,000 journaled the chunk of that pull holds the writer about 13 ms on the M3 Pro Mac.
  Each engine hashes a pull chunk's rows for the digest (§6.12) before the chunk's transaction, so the
  transaction hashes only the stored rows they replace; on the web and in Swift that is before the chunk
  takes the writer. The web keeps each hash with the row object it hashed and hashes no object twice, but its
  store reads a scope's rows again as new objects once another tab has written to the scope, and a chunk
  that replaces one of those hashes it again. With IndexedDB on disk, on the M3 Pro
  Mac with 8 of its 11 cores held by other work, a first pull of 13,386 rows held the writer p50 11 ms and
  p90 13 ms a chunk, none past the slice at 1× and 2 of 620 with the page's CPU 4× slower. A chunk's hold
  there is IndexedDB's commit and the write's own JavaScript: the commit was about four fifths of it at 1×,
  and at 4× the JavaScript was the larger part in 5 of 6 such pulls, a stalled commit in the sixth. The browser's
  storage, outside the page, can still stall a commit whatever its rows: in 4 of 36 such first pulls one
  commit waited 0.6–1.3 s, and where IndexedDB lives in memory, as in an ephemeral profile, commits of 64
  rows waited past the slice often enough that 13 % of a first pull's chunks passed it at 1×.
  Every other step stays one transaction, an epoch change (§7.5 step 1), a staging swap and the
  transactions of §7.10 and §7.11 among them. The rule bounds a transaction's time, not its rows: how
  many rows a chunk takes, or entries a slice or batch, is the implementation's.
- Rows that a transaction takes out of every view MAY be deleted from storage afterwards, in
  transactions of their own:
  a dropped staging, the confirmed rows a staging swap replaces, a forgotten scope's rows (§7.5 step 2,
  §7.9) and a signed-out replica's (§7.10). From the transaction that takes them out, no view, digest,
  count or rule reads them. So no single transaction's work grows with the rows it takes out; a staging
  swap SHOULD NOT grow with the rows it brings in either (it can switch which stored rows are the
  scope's confirmed rows).

---

## §3 Merge

### §3.1 Stamp order

`a < b` iff `(a.ms, a.counter) < (b.ms, b.counter)` numerically, or both are equal and `a.actor` is
bytewise less than `b.actor`.

### §3.2 Lattice joins

`jcs(v)` is the RFC 8785 encoding of the JSON value `v`. JSON numbers are IEEE-754 doubles, and
integers stay below 2^53. An absent register is the bottom element.

```
joinLww(a, b):  a absent → b; b absent → a; stamps differ → the greater stamp; else the bytewise-greater jcs(value)
joinRanked(a, b): a absent → b; b absent → a; ranks differ → the higher rank; else joinLww(a, b)
joinFww(a, b):  a absent → b; b absent → a; stamps differ → the smaller stamp; else the bytewise-smaller jcs(value)
joinLife(a, b): a absent → b; b absent → a; stamps differ → the greater stamp; else the alive one
joinBorn(a, b): the smaller stamp (absent contributes nothing)
joinRecord(A, B) = { life: joinLife, born: joinBorn, f[k]: (lww ? joinLww : ranked ? joinRanked : joinFww)(A.f[k], B.f[k]) }
```

- `fww`, `const` and `time` join by `joinFww`.
- `joinRanked` takes the maximum by `(rank(value), stamp, jcs(value))`, so a value never reverts to
  a lower rank, whatever the stamps.

### §3.3 Laws

Each register join takes the maximum of a total order (for `ranked`, the order of
`(rank, stamp, jcs)`). The maximum of a total order is idempotent, commutative and associative,
with the absent register as identity, and `joinRecord` is their pointwise product. The lattice
fields of any set of applied deltas are therefore independent of admission order.

Text and serial fields are outside these laws. They are sequenced by the server's single admission
order (§6.1).

### §3.4 What clients join

A client never joins confirmed state. A server row replaces the confirmed row when its `seq` is
greater than or equal to the stored row's `seq`. Clients join only in the overlay views (§7.6).

---

## §4 Identity rules

### §4.1 Shape and op

| Class | δ carries | Op |
|---|---|---|
| minted, derived | `life = [alive, born]` | `create` |
| | `life = [alive, s]`, `s ≠ born` | `revive` |
| | `life = [dead, s]` | `delete` |
| | no life | `update` |
| keyed with life | `life` | `put` (every write) |
| keyed without life, singleton | fields | `write` |

Any other shape is refused `invalid`.

### §4.2 Id state

The engine composes the id state from `lock`, `elsewhere` and its own tables (§2.3):
- `none`: no row and no `sync_spent` row for the id in the scope. For `idSpace: global`, none in any
  scope. For a governing type, no `sync_scopes` row for the governed scope.
- `foreign`: `idSpace: global` and the id exists or is spent in another scope, or the product holds
  it outside every scope (gym's seed exercises, A.2); or, for a governing type, the governed scope
  exists and is not governed by this `(scope, type, id)`.
- `alive(b)`, `dead(b)`: alive or dead in this scope, with born `b` (a keyed type's spent row has
  no born).

Admission locks a global id, by `(type, id)`, only where the scope it is asked in does not hold it, and a
target's governing id only where no tree exists under it (§6.1 step 8). It reads that scope's rows and spent ids
first, locks what they lack in one ascending statement, and looks elsewhere in a later one, spent ids never
before live rows. Two scopes that claim one fresh id both lack it, so the second
waits, then sees what the first committed. A held id needs no lock: its scope's row lock orders its writers,
and it stays held for the scope's lifetime (D-8, G2), so every lookup finds it. An id that only a command's
arguments or `check` reveal goes the same way.

### §4.3 Decision table (minted and derived)

`=` means `b = δ.born` and `≠` means `b ≠ δ.born`. "ok" means `ok` with no change.

| Op | `none` | `foreign` | `alive =` | `alive ≠` | `dead =` | `dead ≠` |
|---|---|---|---|---|---|---|
| `create` | apply | `id-taken` | apply (join) | `id-taken` | ok | `id-spent` |
| `update` | `unknown-record` | `unknown-record` | apply | `unknown-record` | `record-dead` | `unknown-record` |
| `delete` | apply death | ok | apply | `unknown-record` | apply (join) | ok |
| `revive` | `unknown-record` | `unknown-record` | apply | `unknown-record` | revivable: apply; else `id-spent` | `unknown-record` |

- A governing `create` that applies creates the governed scope. A governing `delete` that applies
  kills it (§6.1 step 15).
- A delete of an absent record stores its death and `born`, including its spent id when death is
  terminal. A create retained on another replica may arrive after this delete during restore
  recovery; it must not bring the record back. A delete of a live record with another `born` is
  refused with its content retained, rather than silently settling against the wrong incarnation.
- Keyed with life: `put` applies on every state (a join on `alive` and `dead`).
- Keyed without life, and singleton: `write` applies (an implicit create on `none`).

### §4.4 Rules for every class

- **Client-origin deltas.** A delta that writes a `serial` field, or a `server` field, is refused
  `invalid`. So is a delta that writes a `const` or `time` field already set under a different
  stamp to a different value; an equal stamp is the same write and a no-op. Commands and
  server-origin writes MAY write any field.
- **Spent ids.** No client mints an id that is alive, spent or pending in its views (§7.1). A
  minted id taken there, a row or a `SpentId` the server reported included, is drawn again. The
  server's own derived minting uses `taken` = the scope's alive and spent ids.

---

## §5 Invariants

**INV-1 Causal dominance.** A stamp minted by a replica, or by the server, after it observed a
server-sent stamp `s` is greater than `s`.

*Proof.* `observe(s)` raises the clock to at least `(s.ms, s.counter)`, and `tick` returns a
strictly greater pair (§10.2). Clients observe every row the server sends them, `hlcHigh` in every
commit, and a write map's stamps before they restamp the later entries that write the same registers
(§7.7). `clock-skew` recovery lowers the clock only to the pair maximum of `(physNow(), 0)` and
`admittedHigh`, which is at least every server-sent stamp. The server observes, under the row lock,
every register it overwrites (§10.3).

**INV-2 No accidental resurrection.** A record that an admitted delete made dead is alive again only
through:
- an admitted `revive` of a revivable type; or
- for a keyed type, an admitted `put` whose life stamp exceeds the delete's.

*Proof.*
- **Minted and derived.** §4.3 answers a create onto `dead` with a no-op or `id-spent`. An update
  carries no life. Only `revive` sets alive.
- **Keyed.** A replayed put carries its original life stamp. The deleting replica had observed the
  record it deleted, so by INV-1 the delete out-stamps that put. A put that does not change presence
  carries the drawn life register unchanged (§7.1 step 4), and a restamp moves such a carried
  register only with its source, or lowers it when no unacked entry is its source (§7.7 step 1.5),
  which never lets it out-stamp a delete. A put of a `wholePut` type asserts presence at its own
  stamp: it makes the record alive again only when its stamp follows the delete's, the newer save the
  statement admits; a replay keeps its stamp, and a delete that out-stamps it stands. Stamp order, not
  wall-clock order, decides: a clock-skew recovery restamps a whole put to the recovery moment
  (§7.7), so a skewed save made before a delete in real time recovers after it and keeps the record.
- **Dead state is retained.** Dead rows and `sync_spent` rows are kept for the scope's lifetime
  (§6.10). The `born` and `life_stamp` columns (§2.2) make every comparison exact.
- **Clients** push only intents (§7.4), replace rather than join confirmed rows (§3.4), and never
  mint a spent id (§4.4, §6.7).
- **Scope death** refuses every write (INV-13).

**INV-3 No silent loss.** While the replica's local store survives, every committed intent still
owed in its outbox ends in exactly one outcome of D-15, including across a server restore. An intent
that ends `refused` has a notice holding its content, written in the same local transaction; an
orphan's content is in its origin's notice, or, when that notice is gone or does not decode, in its own (§7.7).

Storage loss is outside this invariant: uninstall, cleared site data, private windows, and Safari's
deletion of script-writable storage after 7 days without interaction.
Server writes already settled before a restore and absent from its backup cannot be reconstructed
from an empty outbox; they are outside this invariant.
- Web engines MUST call `navigator.storage.persist()`.
- Signed-out product copy on web MUST NOT promise durability.

*Proof.*
- Entries leave the outbox only by §8.1.
- The sender retries each numbered intent until it has a result. Transport errors, 401, 503 and
  `retry` never end an intent (§7.4).
- The server stores one result per `(replica, n)`, in the transaction that sets `last_n` (§6.2).
  Poison ends in a stored `internal` result (§6.6).
- After a restore, older acked entries return to `ready` (§7.5): a replica with an acked entry holds
  an epoch (§7.4), so the restore's epoch changes it. A push processes that change atomically with
  safe successes before retrying; old acknowledgements and remaining sent work replay in commit order.
- An acked entry resolves once its scope's stored cursor covers it. A death between settling slices
  leaves it covered, and the scope's next stored cursor settles it (§7.5 step 2).
- A refusal folds its dependents into the same notice: the removed content of held and ready
  entries, and the whole content of orphans, the sent entries with a dependent part. An orphan's
  refusal folds its own dependents into it too (§7.7).
- `clock-skew` recovery moves borns and guards in every later unacked entry, sent ones included, so
  a refused batch recovers as a whole (§7.7).

**INV-4 At most once.** An intent from a replica, or a server-origin write that carries a
`requestId`, takes effect at most once.

*Proof.*
- `last_n`, the result and the effects commit in one transaction, which locks the replica row and
  re-checks `last_n` (§6.1 step 3); step R and a fault path re-check it too, under the caller's owner
  gate (§6.1, §6.6). A resend with `n ≤ last_n` returns the stored result. A missing or different digest
  for such an `n` answers `replica-forked` (§6.2).
- `sync_requests` is looked up under a lock before the intent is built (§6.3).

**INV-5 Feed completeness.** A replica that pulls a scope from cursor `c` until `more = false`
receives every record changed at a seq above `c`, in its state at that seq or later; or it receives
`reset`.

*Proof.*
- Seq is taken under the scope row lock, which is held to commit, so seq order is commit order
  (§6.1 steps 3 and 13).
- Pages are keyset scans over `(seq, type, id)`.
- A boot fixes `asOf`, and rows changed during the boot move above it and arrive in the live phase.
- A cursor of another epoch, or ahead of the scope's seq, gets `reset`.

**INV-6 Convergence.** Assume no new intents, every outbox empty, and every replica pulled to the
current seq. Then, for every scope a replica reads, its `drawn` view equals the server rows over
every lattice field, and its text and serial values equal the server's.

*Proof.*
- An empty outbox makes `drawn = confirmed` (§7.6).
- By INV-5 and replace semantics (§3.4), `confirmed` holds the server rows it was sent.
- Lattice fields are order-independent (§3.3). Text and serial have one authority.

**INV-7 No cross-account leakage.**
- (a) Rows reach only principals holding read access when each page or frame is sent (§6.7, §6.8).
- (b) Every write requires write access (§6.1 step 3).
- (c) A replica pushes only under its bound account: a push names its account and is refused
  `account-mismatch` unless served as it, before anything is bound or admitted, and a replica id
  bound elsewhere is refused `replica-foreign` (§6.2).
- (d) An entry of another account's lineage is never adopted, and sign-out purges the confirmed
  cache (§7.10).
- (e) Existence: for a principal without read access, an absent, private or dead scope answers
  `not-found` identically, and as soon, on push, pull, live and every command that reads another scope,
  an inverse reads each as an absent one, whose evidence no longer holds (§6.4), and a `foreign` id
  answers `id-taken` without its state. (A governing record's global id reveals that it is in use: to whoever
  creates one under it, and to whoever targets its tree or declares it where it stands, since an absent tree
  costs its id's lock and a second read, which a private or dead one does not, §6.1 step 8. Their answers
  stay alike, targeted or declared where they stand, but for a `scopedEffects` command's target: an absent one
  is named with null seqs where a private or dead one is `not-found`, so its answer tells which it is (§6.1
  step 8). Either way they tell only whether the id is in use, which `id-taken` tells whoever creates under it.)
- (f) A tree opens to other readers only through its `opens` field, which is `server`-written
  (§2.4, §4.4).

*Proof.* Each clause is enforced at its cited step. No other path emits rows or accepts writes. For (e),
no lock is asked for on a scope before its access is judged (§6.1 step 3), since a wait would tell what
the answer does not, and the rows of a tree that no lock holds still are read with its head as of one
moment, by which access is judged (step 8).

**INV-8 Caps.** No admitted intent raises a type's alive count above its cap. A write that does not
raise the count is never refused by the cap. A client never composes an add that the server would
refuse only because a delete is held.

*Proof.* Counters of capped types live on the scope row and are updated under the scope lock, with
the growth rule (§6.5). The client applies the same rule to `stored`, which counts held deletes
(§7.1 step 8, §7.6).

**INV-9 Bounded poison.** An intent whose admission faults deterministically is attempted at most
`K_POISON` times, and the replica's later intents then proceed.

*Proof.* Faults are counted per `(replica, n, digest)` in a separate transaction, and at `K_POISON`
the result `internal` is stored and `last_n` advances (§6.6).

**INV-10 Hold durability.** A held gesture is sent iff neither Undo nor a retire (§7.1 step 4)
removes it before release, no anonymous replacement supersedes it before binding (§7.1 step 4),
the person does not discard it (§7.10), and it is not folded with a
record it depends on (§7.3, §7.7).
Process death and in-app navigation, including an activity or scene recreation, never abandon it.
The early releases, which end Undo, are leaving the app, sign-in and sign-out (§7.3, §7.10). After
process death, the next engine start releases it.

*Proof.*
- Held entries are durable rows. They leave `held` only by `release`, `undo`, a retire, a supersede, a discard
  or a fold (§7.1 step 4, §7.3, §7.7, §7.10).
- `undo` succeeds, and a retire acts, only while every entry of the gesture is held. A retire acts
  in the retiring commit's own transaction, on command-free gestures that only remove records the
  commit names (§7.1 step 4).
- Supersede is confined to complete unnumbered anonymous gestures. An anonymous replica has
  never been bound or sent a product intent, and binding ends its eligibility; no transport
  rewind can make sent work eligible. The replacement and removal commit together.
- Release runs in every replica state: at `releaseAt` by an in-process timer, on leaving the app, at
  engine start, and at sign-in and sign-out.

**INV-11 Product invariants.** Every invariant stated in Appendix A holds in every committed state.

*Proof.* Product checks and commands run inside the scope-locked admitting transaction (§6.1), and
database constraints back them up.

**INV-12 Merge keeps text.** The result of a text merge contains:
- every non-whitespace token that `head` or `mine` inserted or changed relative to the base;
- every non-whitespace base token that neither side deleted.

Containment is per token occurrence of the edit scripts (§6.11), not a count of equal tokens
(§11.2 property 7). A result over the field's cap is refused `too-large`, and the notice holds
`mine`.

*Proof.* Every diff3 region (§6.11) is stable, a one-sided change, a region where a side changes
only whitespace, which emits the other side (head's when both do), or a conflict that emits both
changed sides. Over `MERGE_WORK_CELLS` the whole text is one conflict region, which emits both sides
whole.

**INV-13 Scope death is final.**

*Proof.* A governing type is minted and not revivable (§2.4, §4.3). Overlays die in the same
transaction as their tree (D-5), and an overlay's admission holds its tree's row shared, so no
overlay is created or written past its tree's death (§6.1 step 3). Every write to a dead scope is
refused, and every read answers `gone` or `not-found`.

**INV-14 Bounded stamps.** The server never stores a stamp whose `ms` exceeds the server time at
which it is stored plus `MAX_SKEW_MS`, on any path. So a replica that observes stored stamps with a
correct offset never mints a stamp that §6.1 step 2 refuses, and `clock-skew` recovery terminates.

*Proof.*
- Client stamps are refused beyond the bound (§6.1 step 2), against a `serverNow` read before they
  are stored.
- Server stamps are minted once per pass of §6.1 step 9, each one tick after observing stored
  stamps, the stamps of the intent's client deltas and an earlier pass's stamps, all bounded, by
  induction from empty stores (§10.3), or from an adopted scope, whose every envelope stamp is
  its adoption's `M:0:srv` (Appendices C.7 and D.7). A product value representing a content clock is
  not an envelope stamp and is never observed into the engine clock.
- Recovery terminates. The `serverNow` of §6.1 step 2 never steps back within a server process
  (§10.2), so a stamp that passed the skew check once passes it again there. A step back of δ
  across a restart, or between server processes, costs a bounded number of extra refusals, one per
  backoff (§7.4) or leave flush (§7.3), until the wall clock regains δ.
  - Recovery (§7.7 step 1) ticks every register a held or ready entry wrote from the pair maximum
    of `(physNow(), 0)` and `admittedHigh`. With a correct offset `physNow()` passes, and
    `admittedHigh` is a stamp that passed.
  - Every other stamp an unacked entry carries is a born or a carried life register. Its source is
    an earlier unacked entry, whose restamp moves it (§7.7 restamp rule); a command's prediction,
    which the write map moves before any entry behind the command is numbered (§7.4, §7.7); or an
    admitted stamp. A predicted register the map gives no stamp belongs to no unacked entry once its
    command has its result: a stamp it leaves above `admittedHigh` in a later entry is unsourced,
    and that entry's recovery lowers it to the recovered clock's reading, which passes (§7.7
    step 1.5).
  - No source leaves the outbox unadmitted with a dependent behind it. An undo, retire and supersede fold
    their dependents silently (§7.3), none of which is numbered while its source is held (§7.4).
    A refusal folds the queued dependents and orphans the sent ones. An orphan's whole content is a
    source whose dependents are held back until its result: its `ok` admits their source, and its
    refusal, which recovers nothing, folds them (§7.4, §7.7). A discard ends every entry of its
    product (§7.10).
  - So a recovered entry's resend passes the check.

**INV-15 Verified replica.** When a page or frame leaves a scope's cursor live at the page's or
frame's seq N, without a key, the replica holds exactly the server's alive rows (§6.12) of the scope
at N, or the digest check of that transaction detects that it does not (§7.5 step 4). A scope whose
checks stopped runs none until the app version changes.

*Proof.*
- The server's scope digest at every committed seq is the sum over the scope's alive rows at that
  seq. It starts at 0, or, in an adopted scope, at the sum over the rows it adopted
  (Appendices C.7 and D.7), and the transaction that changes a row changes it (§6.12).
- A pull page reads its rows and its `(seq, digest)` in one snapshot (§6.7), and a live frame
  carries the digest committed with its seq, so a received `(N, d)` is the server's state at N.
- The client changes its digest in every transaction that changes its confirmed rows, each chunk of
  a page included (§7.5 step 2), hashing each row as received, so its digest is the sum over the rows
  it holds.
- Such a page or frame triggers a check in its own transaction (§7.5 step 4), so every pull that
  reaches the head checks. Equal row sets give equal sums. Unequal sets give equal sums only if the
  hashes of their difference sum to 0 mod 2^256, with probability about 2^−256 for a difference not
  chosen to collide. The digest is a correctness check, not a security boundary: a replica checks its
  own cache against rows it may read.
- A detected mismatch resets the scope, and by INV-5 the boot delivers every alive row at its
  `asOf`. A mismatch right after such a reset is reported and not reset again (§7.5).

**INV-16 Bounded following.** While the app is in the foreground and its live socket is open, every
scope of the subscription set is followed, waits for its governing record's create, or is in doubt
with a re-pull scheduled or in flight, a request being in flight for at most `REQUEST_TIMEOUT_MS`
(§7.9). Whatever the server answers, a scope in doubt is
re-pulled at most once per backoff draw, and subscribed again only after a rows page of it is applied.

*Proof.*
- **No quiet scope.** A scope stops being followed only by an `unsub` (it left the set), by the
  socket's close, or by a frame's end. An end the client applies records the scope known, which takes
  it out of the set (§7.5 step 2). An end it ignores puts the scope in doubt, and the doubt's start
  schedules a re-pull. A re-pull that ends with the scope still in doubt schedules the next, whether it
  was answered by another ignored end or not answered: a request lasts at most `REQUEST_TIMEOUT_MS`,
  after which it is a transport error. A rows page ends the doubt, and a scope of the set that is
  neither in doubt nor followed is subscribed at once. A scope waiting for its governing create starts
  on the create's result (§7.9).
- **No fast `sub`.** `sub` goes only to a scope of the set not in doubt. A frame's end leaves the
  scope known, out of the set until a subscribe or an alive governing row clears the record (§7.9), or
  in doubt, which only an applied rows page ends. So between two ends of a scope's following stands a
  person's subscribe, a governing row the server committed, or a pull of the scope that brought rows.
- **No fast pull.** Re-pulls come one at a time, each `random(0, min(30 s, 1 s · 2^k))` after its
  cause, `k` rising by one each; `k` returns to 0 only after the scope stayed followed, not in
  doubt, for 30 s in one stretch, when it leaves the set, or at a sign-in, a sign-out or a
  re-identify of the active replica. Every other pull has a cause the server's answers
  do not drive: a person's act (foreground, a subscribe), a launch, a socket reopen, which backs off
  on its own (§7.5), the fallback interval, a change the server committed (a live gap), a
  re-authentication, or a sign-in, a sign-out or a re-identify. A stale page and a page short of its
  head (`more`) pull again only after a cursor moved, and a scope has one pull in flight at a time
  (§7.5).
- So a loop of answers — a `sub` or a pull answered `not-found` while the client holds the governing
  record alive — turns at most once per re-pull draw, whose bound doubles to 30 s, never at the
  socket's round-trip speed. It lasts while the contradiction does: a rows page ends it, and so does
  the client's ceasing to hold the governing record alive, after which the end is applied.

---

## §6 Server algorithms

Push, pull and server-origin admission MUST run on a worker pool that does not serve socket
or HTTP IO loops.

### §6.1 `admit(origin, intent) → Result`

These steps are an ordered, fail-fast pipeline. A refusal at any step goes to step R. A
server-origin intent carries null stamps, which step 9 mints (§10.3).

1. **Scope.** Map the reference to its key (`self` is the origin's account).
2. **Shape.**
   - Registered types for the scope kind; registered fields and command; a command's arguments, each
     present unless `optional`.
   - At least one delta or a command, and at most one delta per `(type, id)`.
   - `idPattern`, bounds, units, domains and quanta (a number off its quantum, §7.1 step 4), and
     every integer a safe integer (§9.1), a text base's `rev` included. A scalar `ref` value and a
     `ref<t>` argument hold an id of their target type, its pattern or domain and so E-2's bounds
     included. A text field's `max` applies to its merge result (§6.11 step 3).
   - §4.1, and §4.4's serial and server-field rules.
   - A delta of a `wholePut` type carries a life. An alive one carries every client-written lattice
     field of its type, every register at the life's stamp; a dead one carries no field register, so
     a losing delete plants nothing (§2.4).
   - The `<T>` of a `tree/<T>` or `self/overlay/<T>` reference matches the governing type's
     `idPattern`.
   - Every typed leaf a `refPaths` entry declares on a field value or on a command's arguments (§2.4
     References) that is present holds an id of its type, its pattern or domain and so E-2's bounds
     included; it is null only where `nullable`, and lies under objects all the way down. A present
     `treeFrom` leaf's source is present and not null.
   - No string of the intent, a key or a value at any depth, holds U+0000.

   Failure → `invalid`. Then a stamp with `ms > serverNow + MAX_SKEW_MS` in any delta's life, born
   or fields (not in a guard) → `clock-skew`. A `time` field or `time` argument beyond
   `serverNow + MAX_SKEW_MS` is clamped to `serverNow`. An `instant` argument beyond it → `invalid`.
   In a push, this `serverNow` is read once per request, and every intent of the request is checked
   and clamped against it.
3. **Access and locks.** Nobody asks for a lock on a scope he may not write, or on a tree he may not
   read: access is judged on a read that waits for nothing (3.4; step 8 for its targets), and again
   under the locks (3.7).
   Locks are taken in the order below, the owner gates first and the intent's scope rows (3.5); then the
   rows (step 5), the global ids the scope does not hold (3.6), step 8's, and the scopes a governing record
   creates or kills (step 15). Every pass on scope rows, 3.5's, step 8's and a death's, takes them in one
   order: every tree first, ascending, each once in its one mode, the strongest its uses ask, then the other
   scopes, ascending. A tree is not locked for being named as a command's argument: step 8 reads it beside
   its head, and locks it only as a target or as evidence.
   Only a scope row or an id locked after 3.5's pass can close a cycle, which is retried as transient
   (§6.6): step 15 never waits for an owner gate; an overlay's hold on its tree conflicts only with a
   death, or with an Undo's hold on a tree it may kill, as that death's; a record's row is locked only
   under its scope's own lock. No overlay outlives its tree.
   Past the gates (3.1), a stranger holds an owner off in two ways. His overlay call holds off her death
   of the tree. And his call that claims a global id holds off her creation of the same one until it ends:
   a tree or record it creates, a tree it targets that does not exist, an absent id its command reads
   (step 5). A keyed id is claimed only within his own scope, so it never reaches her; a global one he can
   name before it exists only by guessing it, as gym's ids are 16 random base62 characters and roadmap's
   trees 64 random bits. His command that copies her open tree holds off none of her writes: it reads the
   tree as of one moment (step 8).
   An owner holds a stranger off in two ways. Her Undo of a tree's creation holds the tree `FOR UPDATE`
   from step 8 until it commits, even when it skips, so his overlay call there waits for it. And his
   command that names her tree, and his built call, read without holding them (step 8, §6.3) what they
   name: the command her tree, the built call her tree, the trees its steps open and theirs in turn,
   every tree above one of those, her overlay of each, and her account scope, which holds her roadmaps and
   her Coach threads and so changes whenever a tree or subtree of hers is made or deleted, a step goes or
   comes back with its subtree, a fork lands, or a Coach message of hers is saved. While one of her writes
   to any of those lands under each of his reads, his call answers transient (§6.6) and is sent again. A
   write of hers that changes none of them never holds him off.
   1. Every admission door takes, in one ascending pass, the catalog's owner admission gates of the
      caller and of every owner an earlier attempt of this admission learned at step 15, each with
      timeout `LOCK_TIMEOUT_MS`. Step 15 tries the gate of each other owner whose overlay dies without
      waiting; when one is held, the attempt rolls back, releases every gate, waits for that gate while
      holding nothing, releases it, and reruns the admission with the owners it learned. Those only
      grow, and the attempts are bounded; past the bound the intent is transient (§6.6).
      No scope has a lock of its own in the process. An admission writes rows only in its caller's scopes
      (3.7, step 8), under her gate, and a death of another owner's overlay holds that owner's gate too:
      step 15's as above, and an erasure's alike (G2). So every frame of a scope leaves in seq order, and
      its death after every change of it that committed first.
      This contract has one active admitting process; `ChangeFeed` is the boundary for a future
      multi-process relay.
   2. `BEGIN`; `SET LOCAL lock_timeout`; the caller's account lock, `pg_advisory_xact_lock` on a key of
      the account, held to the end. Every write of the account takes it there, and its erasure first, so
      across processes an account's writes take turns as its admissions do at its gate.
   3. A replica origin locks its `sync_replicas` row, inserting it with `last_n = 0` when absent,
      and re-checks, in this order, that the row is bound to the origin's account, else the push
      stops with `409 replica-foreign`, and that `n = last_n + 1`, else the intent is answered as
      §6.2 step 4 answers it.
      A server origin with a `requestId` takes `pg_advisory_xact_lock(A, requestId)` here, and
      step 4 runs the lookup under it.
   4. One read that waits for nothing finds the heads of the intent's scope, its `tree:<T>` and, for
      each command argument typed `ref<t>` where `t` governs `tree`, `tree:<value>`; a product scope needs
      none, its key names its owner. An argument tree the origin cannot read is an absent one to
      the admission's end; one he reads is read as of one moment by step 8, which locks it only as a
      target or as evidence.
   5. An overlay intent locks `tree:<T>` `FOR KEY SHARE`; its death takes `FOR UPDATE`. Its owner may
      still write to it and close it, so its rows are read as step 8 reads evidence. Then every
      intent locks its scope row `FOR NO KEY UPDATE`: the one order, the tree first, then the other
      scope. An absent product or overlay scope is inserted `alive`, with seq 0 and digest 0
      (`INSERT … ON CONFLICT DO NOTHING`). A typed leaf of `refPaths` locks nothing (D-10).
   6. A global id the scope does not hold is locked once step 5 has read the scope's rows, just before
      its lookup (§4.2).
   7. Refuse:
      - `not-found`: absent; or the origin cannot read the scope; or dead and the origin is not its
        owner. An overlay answers as its tree does: `scope-dead` only to the tree's owner,
        `not-found` to everyone else.
      - `scope-dead`: dead and the origin is its owner.
      - `forbidden`: readable but not writable, or a type's `origins` excludes the origin (for
        deltas outside a command), or a server-internal command from a replica.
4. **Server origin.** With a `requestId`, run §6.3's lookup, then build the deltas.
5. **Rows.** Call `lock` for every `(type, id)` that the deltas, guards and a restore's operations touch,
   then lock and look up the global ids it did not find (3.6). A command calls `lock` itself as it runs
   (step 8), for each record it reads or writes, a `ref<t>` argument among them where it reads or writes
   that record: an id a call only names is locked by nobody, so no other account's creation of it waits
   for that call.
6. **Identity.** Apply §4.3 to each delta, and §4.4's const and time rule against the locked
   row.
7. **Guards.** A command's replay is determined first, by its replay rule (Appendix A), from the
   intent's own scope alone: its locked rows, and its stored arguments where the product keeps its
   receipts. No other scope is read here, so the rule decides and never refuses. A replay skips the
   guards, and an `inverse` has no replay rule (§6.4). Otherwise each guard (D-19) must
   hold, else `stale` with detail `{t, id, field, current}`. A guard also holds when the stored
   register already carries the stamp this intent writes to it (a replay, for example after
   re-identify). A replay is answered at step 8 as a first call runs, reading what a run may: the targets
   step 8 settles its call's declaration into, such as the tree of a step it revives, under their locks, and
   a tree the intent names beside its head. A tree declared only where it stands is among them only where its
   caller reads it. So a replay is never refused for a guard its first call passed, a target
   refuses it as it refuses a first call, and a call that is no replay meets its guards first.
8. **Effect discovery and command.** Union the scopes declared by the incoming deltas' rules and command
   discovery, a replay's as a first call's, with those an `inverse`'s evidence names (§6.4). One read that waits for nothing finds the
   heads of their trees that 3.4 did not. The governing id of a target tree that does not exist is
   locked and the tree read again, so it cannot race another owner's governing create. A stored target
   answers as the caller's intent in it would at 3.7, and an overlay, stored or not, as its tree. Then
   the scopes are locked in step 3's one order: every tree first, ascending, each in its one mode, the
   strongest its uses ask: a target overlay's tree `FOR KEY SHARE`, a target `FOR NO KEY UPDATE`, a tree of
   the evidence that the caller may write `FOR SHARE`, and one the evidence names as created that the
   caller may write `FOR UPDATE`, as its death would. Then the other scopes are locked, ascending, in the
   same modes, and all are judged again. An
   overlay write holds its tree shared, so it lands before the inverse reads the owner's overlay, or waits for
   the inverse to commit. An absent target
   is allowed only when that tree has a governing create in this intent; otherwise the whole intent is
   `not-found`, after step 14. A `scopedEffects` command may also declare an absent target it leaves as
   it is, which its receipt records as `beforeSeq: null, seq: null, rows: []` (§6.4), while any delta
   there still needs that governing create. Until then an absent target tree is told from one the caller
   cannot read, as its global id may tell (INV-7(e)); to an `inverse` both are absent. Discovery, which reads
   no other owner's scope, may instead declare a tree only where it stands. It is read with the targets, and
   where it is absent its governing id is locked and it is read again. Where its caller reads it, it is a
   target, judged and locked as one, so another's open tree is `forbidden` at the first judgement, on the read
   before any lock. Absent under its governing id, dead, or hidden from him at its read, it is no target:
   nothing locks it, nothing is refused for it and no receipt names it. That answer holds to the commit: an
   absent tree's create waits for its governing id, his own tree's death for his gate, a dead scope is never
   recreated, and a tree hidden from him at its read stays hidden to the admission's end.
   Evidence in any other scope is read without a lock, and the inverse, which writes nothing there, stands
   on what it read. Its rows are read with its head as of one moment, and access is judged by that head:
   what is told stood there while the tree was open, whatever its owner does before or after. A dead scope
   is never recreated.
   Run the command once, a replay's answer or a first call's, normalize its local deltas and `into` into
   `Effects`, and load target records only after these locks. A scope the command reads that no lock holds, an argument tree among
   them, is read beside its head, and the answer stands only while one closing read finds every head read,
   alone or beside rows, where it stood: present or absent alike, at the same `seq`, and alive or dead alike,
   since a death changes no `seq`. A head read alone or beside rows of a scope only his own writes move, which
   wait for his gate, holds without it: his alive product scope, tree and overlay of his own tree. The sweep
   purges a dead one under no gate, so a dead one is read again. Where one moved, the admission is made again whole from a new transaction, as
   a command runs once in its transaction; it is made at most three times, past which the intent is
   transient (§6.6). So a copy holds its tree as it was or as it is, never some of each: a tree that dies
   before the copy's end lands no copy of it, and one made before its end is copied, as the copy made
   again finds each. Generated deltas pass target registration, domain, writer, identity and life rules,
   then steps 5, 6 and 9. Generated text and text bases reject NUL.
   All generated `{scope, delta}` JCS bytes, with internal replacements normalized (§6.4), share
   `EFFECT_MAX_BYTES` (§9.7), independent of the input's `PUSH_MAX_BYTES`; maximal Unicode ids can make a bulk
   effect larger than its command. Tests may shrink this budget. Dividing effects among targets
   never increases it. An effect outside the declared set is a technical contract failure (§6.6), not a new lock pass or a user refusal.
9. **Join.**
   - The server stamps of the deltas this pass joins are minted (§10.3). A later pass, for deltas
     step 10 appends, observes their registers and ticks again; the write map carries the first
     pass's stamp.
   - `after = joinRecord(before, δ)` for each delta, in order.
   - Text fields are merged or replaced by a command's internal replacement (§6.11).
   - Each row the intent changes, in any target scope, is measured as step 13 would
     store it, before step 11 gives a new alive record its serial: an encoding over `MAX_RECORD_BYTES` →
     `too-large`. Text bases do not count, and a row the intent leaves unchanged is not measured.
10. **Product check.** Each touched rules object runs once on all joined records, including the
    declared targets. Scoped reads and staged changes remain available inside these locked scopes.
    - A create from a replica is re-checked like any write: `check` re-computes and validates every
      value the product's rules derive (Appendix A).
    - Appendix A rules may refuse with their codes, or append server deltas, which pass steps 5, 6
      and 9. `check` runs once: the deltas it appends are not checked again.
    - Then every create or update of the intent, a command's or an appended one's included, whose
      `parent` reference is absent or not alive among the joined records → `parent-dead`. A parent created in
      the same intent counts as alive. The reference is read from the join, before G1 (§6.10)
      drops a dead record's fields.
11. **Serial.** A new alive record without a serial value gets 1 plus the maximum over alive records
    sharing its `serialNext` fields, or 1 if there are none, in admission order (a command: in
    argument order). A value a command supplies is kept.
12. **Caps.** In each scope, for each capped type, `after = counters[type] + net alive change`. Refuse `cap`
    (detail `{type, cap}`) iff `after > cap ∧ after > counters[type]`.
13. **Apply.** If any row changed:
    1. `seq := ++scope.seq`.
    2. Update the counters.
    3. `apply(seq, changes)`.
    4. `sync_spent` gains a row per record that newly died under `deadRows: spent`, and loses the
       row of a keyed record that became alive.
    5. `rc := serverNow` on rows that did not exist; `ru := serverNow` on every changed row.
    6. The scope digest takes every changed row (§6.12).
14. **Effect scopes.** Apply the remaining targets in key order, coalescing every contribution to a
    scope into one advance and one frame. Each uses its own counters, seq, text revision and digest;
    no-op and replayed effects advance none. A governing create first inserts
    `sync_scopes(tree:<id>, alive, seq 0, digest 0)`; its effects follow, before lifecycle deaths. A copied
    minted or derived record takes its alive source's life, and `born :=` that life's stamp (a
    create, §4.1), so a revived source's copy keeps its life.
15. **Lifecycle deaths.**
    - A governing death marks `tree:<id>` and every `acct:*/overlay/<id>` dead, with `dead_at`.
    - An overlay row stores `governed_by = tree:<id>`. An intent's deaths lock their scope rows in one order,
      whatever order its deltas and the deaths the rules append name them in: every dying `tree:<id>` in
      ascending key order, then every overlay of all of them in ascending key order; then the gate of each
      other owner of a dying overlay is tried (3.1), then the kills.
    - No death depends on another: each marks only its tree and the overlays that name it, and a tree's
      `governed_by` names its governing record, never another tree.
16. **Result.** `ok {seq: scope.seq, write?, detail?}`. A command's result always carries `write`,
    its write map, possibly empty. A `scopedEffects` command also captures the committed version
    footprint and watermarks (§6.4), after every scope's seq, row seq, text revision and stamp is
    assigned. Check both receipt and complete response bounds (§9.7) before storing the result;
    exceeding either refuses `too-large` and rolls back every scope and product mutation. Any other
    `ok` is measured alone, under the widest `n`, in the widest push response (§9.3): past
    `PUSH_RESPONSE_MAX_BYTES` it is refused `too-large` and rolls back the same way.
    - Replica origin: upsert `sync_results(replica, n, digest, result)` and set `last_n := n`.
    - Server origin with a `requestId`: store the result as the call's part `requestId#k` (§6.3).
17. **`COMMIT`.** All scopes, product receipts and the result commit in one transaction. Publish
    the origin's frame first, other changed scopes in key order, then lifecycle deaths (§6.8), and
    release the owner gates. Any refusal or technical failure before commit
    rolls back every effect and product receipt. Scope and lifecycle row locks can still deadlock in
    the database, never through a gate (3.1); Postgres deadlock, serialization and
    lock timeout failures remain transient (§6.6).

**Step R.**
1. `ROLLBACK`.
2. In a new transaction, write the result as step 16 does. A replica origin first locks its replica
   row and re-checks it as step 3.3 does; a server origin with a `requestId` first takes its request
   lock and reads the row again as §6.3 does.

The owner gates are held until step R's transaction, or a fault path's (§6.6), ends.

**Exceptions**, in steps 1–17 and in step R's transaction alike, are classified by §6.6.

### §6.2 Push

`POST /v1/sync/push` (§9.3):

1. **Envelope,** in §9.1's order: no credential, or one that does not resolve → `401`; a body over
   `PUSH_MAX_BYTES` → `413`; a body other than exactly `{replica, account, ackThrough, intents}`, a
   `replica` not of D-3's form, an `account` that is not a string, an `ackThrough` that is not a
   safe integer ≥ 0, or an intent without a safe integer `n ≥ 1` → `400 malformed`; more than
   `PUSH_MAX_INTENTS` intents → `413`.
2. **Epoch.** The response carries the epoch the server holds. A server may hold the epoch it read once for
   as long as every write an answer reports proves that the store still holds it, under a lock that keeps
   the epoch from changing until that write ends; a write that answers no client, a sweep's or an
   erasure's, names no epoch and proves none. A write that finds another epoch is refused as transient. So
   no write lands in an epoch other than the one its answer names, and a push whose intents cross a change
   stops at the first one after it.
3. **Bind.** A push names the account its replica is bound to, or is binding to. One whose `account`
   is not the account it is served as → `409 account-mismatch`, before the binding is read: nothing
   is bound or admitted. Otherwise a replica bound to another account → `409 replica-foreign`. An
   absent `sync_replicas[replica]` is inserted, bound to the account the push names, with
   `last_n = 0`. A push that inserted the binding and answers `409` deletes it, under the replica
   row lock, while its `last_n` is still 0 and the replica holds no `sync_results` row; an admission
   that finds its binding gone inserts it again (§6.1 step 3.3).
4. **Take intents in ascending `n`,** each compared with `last_n` as read under the replica row lock
   (§6.1 step 3.3), never with a value read earlier in the request, so an intent that an overlapping
   push of the same replica admitted meanwhile is answered from its stored result, never as a gap:
   - `n ≤ last_n`: no stored row, or a digest ≠ `digest(intent)` → `409 replica-forked` (stop).
     Otherwise answer the stored result.
   - `n > last_n + 1` → `409 gap` (stop).
   - Otherwise `admit`.
5. **Bound the work.** Once the request has admitted an intent and `PUSH_WORK_MS` have passed, stop
   and return `retry {n, retryAfterMs: 0}` naming the first unprocessed intent. An answer from
   `sync_results` is not an admission. An opted command result occupies an exclusive response
   batch: stop before it when ordinary results already occupy the batch, and after it before the
   next distinct intent. Return `retry` naming that next intent. Ordinary results fill a batch while
   the response stays within `PUSH_RESPONSE_MAX_BYTES` (§9.3): stop before an `n` whose results, one
   for each copy of it the request carries, would pass it, and return `retry {n, retryAfterMs: 0}`
   naming that `n`, whose result is stored. The first `n` of a batch always goes, with every copy of
   it. Apply these rules equally to stored result replay; duplicate copies of the returned opted `n`
   verify its digest without repeating its result. `lastN` still reports durable `last_n`, even beyond
   the returned batch.
6. **Prune.** In a request answered `200`, delete this replica's `sync_results` rows with
   `n ≤ min(ackThrough, last_n)`.
7. **The session's replica.** In a request answered `200`, the session the push was served through
   records its `replica`, which `GET /v1/me` answers ([the web as a device](web-device-parity.md)
   §7, Cleared). A failure to record it is reported and changes no answer.

`digest(intent) = sha256(jcs(intent))`. A client never resends an `n` whose result it recorded, so
a missing row for `n ≤ last_n` means the store was forked or restored.

### §6.3 Server-origin writes

MCP tools, REST writes and server-internal commands call
`admit(server(A, requestId?), intent)`.

- **With a `requestId`,** dedupe is per tool call, with `digest = sha256(jcs({tool, args}))`. A
  `requestId` is a non-empty string of at most `REQUEST_ID_MAX_BYTES` bytes of UTF-8 holding neither
  `#` nor U+0000; any other → `invalid` before any lock or statement, and nothing is stored.
  1. Every admit the call runs takes `pg_advisory_xact_lock(A, requestId)` (§6.1 step 3.3) and sets
     `started_at := now`. Before its first intent the call looks up `sync_requests(A, requestId)`
     under that lock, in the transaction of the first admit it runs, or of its final write (step 3)
     when it runs none: a final result with the same digest → return it; a different digest →
     `request-conflict`; `running` younger than `REQUEST_LEASE_MS` → `request-running` (retry
     later); `running` older than that → the call takes the lease over (`started_at := now`) and
     resumes from its stored parts (step 2). The takeover so rolls back with a transient failure of
     that admit. The first admit's transaction stores the row as `running`.
  2. The call's k-th admit stores its result as the part `requestId#k` in its own transaction,
     including every output a later admit needs (such as a minted id). A part already stored is
     replayed: the call runs no admit for it and writes nothing, and rebuilds later admits from its
     outputs.
     Every later admit reads the row again under its lock, so a caller that sleeps past its lease and
     wakes after another took it over runs no part twice: it replays the parts the other stored and
     goes on from the first part nobody has. A call that has stored a part goes on under any lease;
     one that has only replayed parts minds it as step 1 does. A row it then finds `done` answers its
     result. A row that is no longer the call's own, gone (retention, an erased account) or holding
     another digest, answers `internal`; `request-conflict` is only for a call that has had no part of
     its row. In each the call runs and writes nothing more. `started_at` only moves forward.
  3. After its last part the call writes its result into the row, `done`, in a transaction of its
     own. Its parts are stored by then, so it answers that result even when the write fails, or finds
     the row `done`, gone, of another digest or under another call's lease and writes nothing. A crash before that write leaves
     the row `running`, and a retry after the lease replays every stored part, then writes the result.
     An admit that faults (§6.6) ends the call `refused internal`: its part and the row store that
     result, `done`, in one transaction, which reads the row again as every admit does.
  4. Every intent of one call carries the same `gestureId`: the `requestId`, or a server-minted id.
- **Without a `requestId`:** no deduplication.
- A call's admits run in order and stop at the first refusal, which is the call's result; otherwise
  its result is its last admit's. A resumed call stops alike at a replayed part that is a refusal
  (step 2). A refusal that ends a call denies none of its earlier parts: what they wrote stands.
- A transient failure (§6.6) of the call's first admit leaves no row: the transaction that would
  store it rolls back. A transient failure of a later admit leaves the row `running`, so a retry
  within `REQUEST_LEASE_MS` answers `request-running`.
- **Builders** that read records (sibling order, derived ids, whole-graph edits) read under the
  scope lock, from rows or from a cache whose seq equals `scope.seq`, in product, tree or overlay
  scopes. A builder reads only the scopes its intent and its answer rest on, in one of two shapes. A
  locked builder holds the admission's transaction and reads what the intent's locks hold, which nothing
  moves before commit, and beyond them only what admission checks again under its own locks (an id taken
  elsewhere, §4.2, step 3.6), so it runs once; it may reserve spent ids. A reading builder holds no
  transaction: it reads scopes the locks do not hold with their heads, as an inverse's evidence is read
  (§6.1 step 8). Its build stands only while no head it read has moved by its end, and is otherwise made
  again, a bounded number of times, past which the intent is transient (§6.6). So it may run more than
  once in one admit; each run builds from what it reads, rebuilds whatever it captured in an earlier
  run, and leaves only the intent it returns and one step its admit runs once before commit, those of
  the run admitted. What a run throws stands only where no head it read moved. Either shape may leave
  one such step. Admission checks the origin's access and the call's replay before invoking the builder;
  a server origin gains no access beyond its account. `self/overlay/<T>` always names that account's
  own overlay of a readable tree. The built intent MUST resolve to the initial intent's scope,
  otherwise `invalid`. Any tree named by a built command's governing-type argument MUST be one the
  initial intent's arguments named, absent or not, or its own tree scope (§6.1 step 3.4), otherwise
  `invalid`; a builder cannot add tree locks after 3.5's pass. The built intent passes shape, origin and
  admission checks in the same transaction. A builder that finds nothing to write advances neither seq nor
  digest, publishes nothing, and its call answers from what it read.
- **Server-built bulk writes** classify each incoming id as create, update or spent before building
  deltas, and report spent ids to the caller.

### §6.4 Commands

`handler(txn, ctx, args) → {deltas, into, write, detail} | refuse(code)`:
- It is deterministic given the locked rows, `args` and `serverNow`.
- It MAY lock more rows through the ports, and MAY write any field.
- `into` names another declared, live scope owned by the caller, or an exact tree a governing
  record creates in this intent. Discovery runs before the handler and declares every target of
  both the command and its consequences. The handler runs once in its transaction, with all declared scope
  locks held; a scope it reads beside its head that moves under it makes the admission again (§6.1 step 8).
- It resolves its own replays (Appendix A), comparing the raw arguments, or their digest, stored with
  its receipt: it finds one in the intent's own scope alone before the guards are checked (§6.1 step 7),
  and answers it as a first call runs, under the locks of the targets its declaration settles into (step 8).
- A command not in the registry is refused `invalid`.
- A command MAY replace a text head: its internal text write is `{text, replace: true,
  archiveNonempty: boolean, archive: metadata}`. This is a handler output, never an intent's wire
  delta; a wire text write has only `text` and `base`, and any other member is refused `invalid`.
  Omitted metadata normalizes to `archiveNonempty: false` and `archive: {}` before byte accounting.
  Replacement passes the field and
  record bounds, writes `merged = false` and a new head rev at the admitting seq, and keeps the
  previous head when that head has a rev, except an empty head when `archiveNonempty` is true.
  `archive` holds the binding's revision metadata, which cannot replace its type, id, field, rev or
  text. A replacement MUST accompany a
  changed register or changed text, so it cannot mint a rev without a changed row. A binding MAY
  retain revision metadata and prune revisions in the admitting transaction, as Appendix A states.


**Scoped effect receipts.** Only a command with `scopedEffects: true` wraps its successful detail:

```ts
type EffectSlot = { slot: {kind: 'born'} | {kind: 'life'} | {kind: 'field'|'text', name: string},
                    version: {kind: 'stamp', stamp: Stamp} | {kind: 'text', revision: number} }
type EffectReceipt = { scope: ScopeRef, beforeSeq: number | null, seq: number | null,
  rows: {t: string, id: Id, beforeRowSeq: number | null, rowSeq: number, slots: EffectSlot[]}[] }
type ScopedDetail = { windmillKit: {v: 1, effects: EffectReceipt[]}, command?: Json }
```

`command` preserves the handler's original detail when present. Top-level `seq` and `write` keep
D-20's meanings. The receipt records all caller-owned committed effects of the intent, including its
ordinary `d`, checks and consequences, plus every declared target. It includes caller-owned created
scopes and lifecycle deaths, even with no changed rows. Platform deaths of another reader's overlay
are omitted: a caller's `self/overlay` never names that reader's data or discloses its existence.

Scopes appear origin first, then by UTF-8 ScopeRef order; rows sort by type and the UTF-8 bytes of
the ID's JCS. Slots appear born, life, sorted field names, sorted text names. Only changed rows
appear. A newly created row has `beforeRowSeq: null` and its complete versioned footprint; an updated
row lists only changed slot versions. A serial-only change still advances `rowSeq` and has `slots: []`.
A changed text owns its actual committed revision after merge; unchanged text owns no slot.

Watermarks are captured before and after this admission, with no artificial sequence advance.
The origin always exists. An existing or killed scope has its actual final seq; a new empty scope
has `beforeSeq: null, seq: 0`. An opted command may declare an absent no-op target, represented by
`beforeSeq: null, seq: null, rows: []`; any actual delta there still requires the exact governing
create and every admission check. A tree declared only where it stands is named only where its caller
reads it (§6.1 step 8). Legacy commands retain their missing-target rule.

The exact receipt is stored with the idempotency result and replayed, never reconstructed from later
rows. It omits field and text values, but IDs may derive from user text: the entire receipt is private
sync data and MUST NOT enter telemetry or log properties. The outbox's copy goes with its entry; a
source entry of a reversible act keeps its own copy in the journal (§7.3 Undo of an act).

**Restore and inverse commands** (K-3). An `engine: "restore"` command, bound by the platform, has these
fixed arguments; the bound scope supplies the scope, operations name none, and the client sends no stamp:

```ts
type RestoreArgs = { expectedEpoch: string, operations: (
  | { kind: 'field', t, id, slot, expected: E7Version | { kind: 'absent', born: Stamp | null }, before: Json, values?: Values }
  | { kind: 'createdRecord', t, id, rowSeq: number, footprint: { slot, version: E7Version }[] }
  | { kind: 'createRecord', t, id, values: Values })[] }
type Values = { f?: Record<string, Json>, x?: Record<string, string> }
type InverseDetail = { inverse: { outcomes: { index, s: 'applied' | 'skipped', code? }[] } }
```

- Every operation names a type the command `predicts`, one slot at most once. A `field` slot is a client
  `lww` field, a client text or the life of a keyed type with life or a revivable type, and `before` is on
  its domain (a life is `alive` or `dead`, a text within its bound). `absent` names no life, and its `born`
  is the record's birth, or null for a type without one. A `field` carries `values` only on the life of a
  keyed type it brings back alive; version 14 declares them (§2.4). A `createdRecord` or `createRecord` type
  has life, governs no tree and is not whole-put; a footprint lists born, life, fields and texts in that
  order; a create's values, and a revival's, are objects of client `lww`, `fww`, `const` or `time` fields
  (`f`) and client texts (`x`), on their domains. A `time` among them is clamped as an intent's own is
  (§6.1 step 2).
  Anything else, an empty list included, is `invalid` at §6.1 step 2.
- At step 8 each operation, in order, holds or skips by its own condition, read from the scope as stored:
  what an earlier operation writes neither breaks nor meets a later one's, except that a `createRecord`
  finds present a record an earlier operation writes. Another `expectedEpoch` skips every one
  `epoch-changed`. A `field` holds while the slot's version is `expected` (a stamp, or a text's revision),
  or, for `absent`, while the record of that birth exists with the slot unset; otherwise `version-changed`.
  A non-life slot of a dead record of a type neither keyed nor revivable skips `record-dead`. A
  `createdRecord` holds while the record is alive at `rowSeq` with exactly `footprint`; otherwise
  `record-changed`. A `createRecord` holds while the id is wholly absent, no spent id among it; otherwise
  `record-present`.
- What holds becomes one server delta a record, in the order their first operations stand, a later write of
  a register standing over an earlier one's: a `field` writes `before` (a text by a replacement that
  archives the head, §6.4 above), and a keyed record's revival its `values` with its life where the stored
  record is dead, since its death kept no field (§6.10 G1), while a record found alive keeps its own; a
  `createdRecord` writes the record's death, a `createRecord` the
  record with its values, all under the server stamp step 9 mints, newer than every register it joins. The
  delta carries the record's born, and its stored life where a keyed type or a dead record needs one. Checks
  and consequences run as for any command. The detail is `InverseDetail`, one outcome an operation, inside
  the scoped detail's `command`.

An `inverse: true` command's wire arguments are `{input, evidence}`. `input` passes the declared argument's
domain and typed leaves; `evidence` is the engine's, and its shape is checked at §6.1 step 2:

```ts
type Evidence = { expectedEpoch: string,
  ownedFields: { target: Target, version: E7Version }[],
  unchangedCreatedRecords: { record: RecordAddress, rowSeq: number, footprint: { slot, version }[] }[],
  unchangedCreatedScopes: { scope: ScopeRef /* tree or overlay */, seq: number }[] }
```

The product decides which evidence it needs and refuses `invalid` without it; its handler answers the same
`InverseDetail` with one outcome, since its effect is all or nothing. A handler whose detail reports no such
outcome is a technical contract fault, and the admission commits nothing. The evidence holds while the epoch
is the server's, every owned field is still at its version, every created record alive at its row sequence
with its footprint, and every created scope at its seq; otherwise the command skips `epoch-changed`,
`version-changed`, `record-changed` or `scope-changed`, the first of them in that order, and writes nothing.

The platform finds the scopes the evidence names itself and reads them as the caller may, each with the lock,
or with none, that §6.1 step 8 gives it: a scope that is absent, dead, or not the caller's to read holds no
row and no seq, so evidence there no longer holds, and the answer never tells which it was (INV-7(e)). A scope
only the evidence names is read, not written: no write access is asked of it and the receipt does not name it.
A target tree the caller cannot read is likewise an absent one for the whole admission: the receipt records it
`beforeSeq: null, seq: null, rows: []`, and a delta there is `not-found`, as in any absent target. One declared only
where it stands is no target at all, and the receipt does not name it.

An inverse has no replay rule (§6.1 step 7). A push or call delivered again is answered from its stored
result (§6.2, §6.3); the same inverse called anew meets what its first call changed, and refuses or skips.
The probe's `probe.unbranch` undoes `probe.branch`.

### §6.5 Caps

`sync_scopes.counters[type]` equals the number of alive records of the type in the scope, and is
kept for capped types only. A new scope's counters are 0, an absent key reading 0; an adopted gym
scope's started at C.6's counts. Only step 13 changes them. The cap check reads the counter and never counts rows.
`holdsRecords` (§9.2) needs no counter: it is an existence query over visible rows of primary types.
`holdings` (§9.2) tallies the visible rows of one headline type where they are stored, in one snapshot, never a counter.

### §6.6 Faults and poison

- **Transient:** connection failure, pool exhaustion, a database out of a resource all its sessions
  share (SQLSTATE class 53: its lock table, memory, disk or connections), an owner gate's or
  `lock_timeout` timeout, a statement that only waits for locks, on ids (§4.2) or on scopes it names
  (§6.1), past `statement_timeout`, serialization failure, deadlock, contention past `ADMISSION_ATTEMPTS`
  (§6.1 step 3.1), scopes a build, an inverse's evidence or a command read beside their heads that moved
  under each of its bounded reads (§6.1 step 8, §6.3), or shutdown.
  Roll back, record nothing, stop the request, and return the results so far with
  `retry {n, retryAfterMs: 1000}`. A transient failure before the push takes its first intent, in
  the bind (§6.2 step 3) included, answers `503 unavailable` with `retryAfterMs: 1000` instead. A fault
  there answers the same, since no intent has been taken to count it for.
- **Fault:** any other exception, including any other statement past `statement_timeout`.
  1. Roll back.
  2. In a new transaction that locks the replica row and re-checks it as §6.1 step 3.3 does, upsert
     `sync_results(replica, n, digest, null, faults + 1)`.
  3. At `faults ≥ K_POISON`, store `refused internal` and set `last_n := n`.
  4. Otherwise stop the request with `retry {n, retryAfterMs: 0}`.
- A server-origin admit that faults answers its caller `refused internal` (§6.3), final at its first
  fault: its caller holds no queue to retry it. Where storing that answer fails too, nothing recorded
  the fault, so the call answers as after a transient failure. Only a replica's intent is attempted up
  to `K_POISON` times.

### §6.7 Pull

`POST /v1/sync/pull` (§9.4). A pull whose credential does not resolve answers `401` before anything
else, and runs no `beforePull` (§9.1). A request names at most `PULL_MAX_SCOPES` scopes; more → `400
malformed`, and a body over `PULL_MAX_BYTES` → `413` (§9.1). Each requested scope is served from one
read-only `REPEATABLE READ` transaction, so its access check, its rows (`feed` and `sync_spent`
alike), its `seq` and its scope digest all come from one snapshot:

1. **Access**, as §6.1 step 3's refusals, read in the snapshot without row locks and without
   creating a scope:
   - `not-found`: absent; or no read access; or dead, to a non-owner.
   - `gone`: dead, to its owner. An overlay answers as its tree does: `gone` only to the tree's
     owner.
2. **Reset.** An undecodable cursor (§9.4), one whose key names a type the registry does not declare,
   `cursor.epoch ≠ epoch` or `cursor.seq > scope.seq` → `reset`, an absent scope's seq being 0. Then an
   absent product scope, or an absent overlay of a readable alive tree, answers an empty live page at
   seq 0 with digest 0, whatever the cursor.
   `cursor = null` → boot with `asOf := scope.seq`.
3. **Boot page.**
   - Rows with `seq ≤ asOf` and `(seq, type, id) > (cursor.seq, cursor.key)`, in that order, from
     every type's `feed` merged with `sync_spent`, both read in the snapshot.
   - Keep a row iff it has no life, it is alive, or its type is `derived`. A dead derived row is
     sent thin: `{t, id, life, born, seq}`.
   - Up to `PULL_PAGE_BYTES`, with at least one row. When the scan is exhausted the cursor becomes
     `{live, seq: asOf}`.
   - The page carries `total`: the rows with `seq ≤ asOf` that the boot keeps, counted in the
     snapshot, for progress. It can fall between pages, as rows move above `asOf`.
4. **Live page.**
   - Every row with `(seq, type, id) > (cursor.seq, cursor.key)`. Dead rows are thin (`{t, id,
     life, born?, seq}`; a keyed type's has no born).
   - The cursor becomes `{live, last seq}`, plus the last key when the page ends inside a seq. A
     page with no rows keeps the cursor's seq and drops its key.
   - `more` is false iff the cursor after the page is live, carries no key and is at the scope's
     seq.
5. **Head.** A rows page carries the scope's `seq` and scope digest (§6.12) as the snapshot holds
   them, so they describe exactly the state its rows come from.
6. **Header.** A `tree:<T>` page carries `header = {owner: {name}}`.

Before a scope is pulled, each `beforePull` command of its scope (§2.4) runs in its own admission,
with the server origin of the scope's owner (`server(owner)`), and commits before the pull's
snapshot is taken. An absent scope, or one its principal cannot read, runs none. A run's answer does not
change the pull: whatever it answers, the scope's page is read after it, from a fresh snapshot.

### §6.8 Live push

At step 17, after the commit and before the owner gates are released, the server publishes
`{op: change, scope, epoch, seq, digest, rows}` at once, with no debounce, to every socket
subscribed to the scope that still holds read access; an erasure publishes each tree's deaths so too (G2).
Frames of one scope so leave in seq order.
`digest` is the scope digest committed with `seq`.
- One intent's origin frame comes first, then the other changed scopes in key order. Its lifecycle
  death frames follow; a terminal `gone` can never be followed by a valid live frame for that scope.
  When the same intent changes and kills a scope, its authoritative owner receives the final change
  before `gone`. Former readers receive only `not-found`, including when the final change makes
  the tree private. This exception never admits a delayed change from another intent.
- `rows` holds each row the intent wrote in the scope, as stored, ordered by type name, then by the `jcs`
  bytes of its id, as a pull page orders rows of one seq (§6.7); never in the order the intent wrote them,
  nor in any order a registry's numbering of types gives.
- `rows` is omitted when the `jcs` of the rows array exceeds `LIVE_INLINE_BYTES`.
- A scope that dies sends each subscriber the page kind a pull of it would answer (§6.7 step 1):
  `gone` to the tree's owner, for the tree and for that owner's overlay, and `not-found` to
  everyone else. An overlay never written was never created (§6.1 step 3.5), so a tree's death
  sends no frame for it.
- An upgrade whose credential does not resolve answers `401` (§9.1). A socket keeps the principal
  its upgrade was served as, and every frame it sends carries it as `as` (§9.5).
- The server answers every `ping` with `pong` at once, and keeps an idle socket open at least
  `LIVE_PING_MS + LIVE_PONG_MS`; a deployment's edge keeps the same bound.
- A `sub` to a scope its principal cannot read is answered at once with the `gone` or `not-found`
  a pull would give, and is not kept.
- A visibility change that removes a subscriber's access sends `not-found` and ends that
  subscription.
- The per-socket access check MUST use in-memory state, invalidated by every write to an `opens`
  field, by scope death, and by the revocation of the socket's credential. A socket whose credential
  is revoked or expires is closed before it sends another frame or answers another `sub`: it never
  goes on as anonymous. Every deletion of a session (sign-out, revocation, account deletion, an
  expiry sweep) goes through the one revocation path that closes its sockets, so the bound is that
  close: no frame follows a deletion. A deletion that bypasses the path is a defect, never a delay
  the engine allows for.
- A deployment with several server processes MUST relay committed changes to every process holding
  subscribers.

### §6.9 Projections and read caches

`apply` MAY write derived rows, and derived columns beside a typed row's registers, in the admitting
transaction; neither is part of a row `feed` returns (§6.12). Appendix A lists them. A read cache
MUST be keyed by `(scope, seq)` and MUST NOT answer an admission.

### §6.10 Retention and GC

- **G1.** A non-revivable record that dies loses its fields: lattice, text and serial values alike.
  Its row is deleted (`deadRows: spent`, with `sync_spent` keeping it) or thinned (`deadRows:
  keep`). Revivable dead rows keep their fields.
- **G2.** Dead rows and `sync_spent` rows are kept for the scope's lifetime. What ends it, G5 or an
  account's erasure, locks the scope's row in the transaction that frees its ids, so it waits for every
  admission that writes there (§4.2). An erased account is written no more: a push, a call, a bind or a
  `beforePull` of it that comes late, however long it waited, finds the erasure and writes nothing.
  Before its scopes go, each alive tree of the account dies with every overlay of it, a tree a transaction,
  under the gates of the account and of each other owner whose overlay dies, taken as step 15 takes them
  (§6.1 step 3.1), with its bound and its transient answer.
- **G3.** `sync_results` rows are deleted at `ackThrough` (§6.2). A replica unseen for `REPLICA_GC`
  is deleted with its results.
- **G4.** `sync_requests` rows whose `started_at` is older than `REQUEST_RETENTION` are deleted.
- **G5.** A scope dead for `SCOPE_HORIZON` loses its typed rows and `sync_spent` rows. Its
  `sync_scopes` row stays, with digest 0.
- **G6.** Text revisions follow Appendix A.

### §6.11 Text merge

A command's internal replacement (§6.4) bypasses base resolution and diff3. It stores the exact
replacement text with `merged = false` and a head rev equal to the admitting seq; its binding
decides whether to archive the outgoing head, including when the text is equal. Step 3's text bound
and §6.1 step 9's record bound still apply. All other text writes follow the algorithm below.

A text delta is `{text, base}`, where `base` is `{rev}` (a head revision of the field) or `{text}`.
Let `head` be the stored text. A head this admission wrote has no rev until §6.1 step 13 numbers
it, so no base names it and nothing archives it. The head it replaced, if committed, is the one
archived, at step 13, so until then its rev names nothing either.

1. **Base.**
   - `{rev}` equal to the field's rev → `head`.
   - Otherwise `revisionText(rev)`; if absent → `base-unknown`.
   - `{text}` → that text. An empty base text becomes `head` when `mine` extends `head`, and
     `mine` when `head` extends `mine` (`x` extends `y` when `y`'s tokens are a prefix of `x`'s).
2. **Merge.**
   - `mine = head` → `head`.
   - Else `base = head` → `mine`.
   - Else `base = mine` → `head`.
   - Else → `diff3(base, head, mine)`. Each of its edit scripts, base → head and base → mine,
     takes `(base tokens + 1) × (side tokens + 1)` cells. When either would take more than
     `MERGE_WORK_CELLS`, no script is computed: the whole text is one conflict region, emitting
     `rtrim(head) + "\n\n" + ltrim(mine)`, so `merged` becomes true. Step 3 applies to it as to
     any result.
3. **Cap.** A result over the field's `max` → `too-large`. A text field's bound applies to this
   result only, so a text over it is never `invalid` (§6.1 step 2).
4. **Store.** A result whose text and `merged` both equal the stored ones changes nothing. Otherwise
   the previous head goes to the revision table under its rev, and the new rev is this intent's seq.
   `merged := conflict ∨ (merged ∧ baseText ≠ headText)`, where `conflict` means a region emitted
   both sides. A change of `merged` alone is a change.

`diff3(base, head, mine)`:
- **Tokens:** maximal runs of whitespace (ECMAScript `\s`) and of non-whitespace.
- **Scripts:** `base→head` and `base→mine` are each the lexicographically least shortest edit script
  under keep < delete < insert: equal tokens are kept as early as possible, and a deletion precedes
  an insertion.
- **Hunks:** each script's maximal runs of deletions and insertions, as base ranges with their
  replacement tokens. A hunk is *whitespace-only* when every token it deletes or inserts is
  whitespace.
- **Regions:** hunks chain into one region when their base ranges overlap or touch. Base tokens
  outside every region are emitted once. With `H` and `M` the region's text after head's and mine's
  hunks, a region emits:
  - the changed side's text, when only one side has hunks in it;
  - `H`, when `H = M`;
  - `H`, when every hunk of both sides is whitespace-only;
  - the other side's text, when every hunk of one side is whitespace-only;
  - the other side's text, when `H` or `M` is empty;
  - otherwise a conflict: `rtrim(H) + "\n\n" + ltrim(M)`.

  A whitespace-only hunk so never conflicts, and edits to neighbouring words, which a whitespace
  token separates, merge without one.

### §6.12 Scope digest

A row is **alive** here when its life is absent or alive. An alive row `r` hashes to
`h(r) = sha256(utf8(jcs(r)))`, read as an unsigned 256-bit big-endian integer. `r` is the §9.1
`Row` exactly as a page carries it:
- `t`, `id`, `seq`, `rc` and `ru`, always;
- `life` and `born`, iff the record has them;
- `f` iff the record has a lattice register, holding each as `[value, stamp]`;
- `x` iff it has a text value, holding each as `{text, rev, merged}` with the whole text;
- `v` iff it has a serial value.

A client stores and hashes the fields and types it does not know (§7.6). Dead rows, a page's
`header`, text bases and revisions, and `SpentId` rows are outside the digest. A client missing a
spent id is answered `id-spent` if it mints that id (§4.3).

The **scope digest** is `Σ h(r) mod 2^256` over the scope's alive rows. An empty or absent scope
has digest 0. The server stores it as 32 big-endian bytes; the wire carries it as 64 lowercase
hexadecimal characters. Every alive row counts, since a client holds each scope it subscribes in
full (§7.9).

**Server.** In the transaction that changes the rows, under the scope lock, each changed row applies
`digest := digest − h(before) + h(after) mod 2^256`, with `h = 0` for an absent or non-alive row and
`after` taken once its seq, `rc` and `ru` are set (§6.1 step 13). `feed` MUST return every row
exactly as `apply` stored its `after`, so the server hashes the form a page carries. Every row
change is such a transaction: replica and server-origin admission, every command (`beforePull`
commands included), and a command's writes into a scope it creates (§6.1 step 14). An adopted
scope's digest started from the sum its adoption stored, which C.8's supplement moved in the
transactions that wrote it (Appendices C.6, C.8 and D.6). Every referential consequence (§2.2) is a change of step 13, and a derived row that `apply` writes (§6.9) is never a
`feed` row. A governing create starts its scope at digest 0. Scope death changes no row, and a dead
scope's digest is never sent; G5 sets it to 0. A restore brings it back with its rows. A pull reads
the stored digest and never sums rows.

**Client.** The client keeps the same sum over its confirmed rows, hashing each row as received,
and checks it against the server's (§7.5). It MAY store each row's hash beside the row. Pending
entries and predictions never enter it.

---

## §7 Client algorithms

### §7.1 `commit(scope, changes, opts) → {localIds, retired, superseded?, stamp} | Refused | none`

`opts = {atomic, hold, guard, retire, supersede, cmd, predict, scopedPredict, local, gestureId}`. `commit` is a synchronous
call on the local store. It MUST NOT be launched from a cancellable UI scope, and never awaits the
network. It throws only before its local transaction commits, and every client API declares exactly
three failures, told apart by where they arise (every engine's `commit` and `commitAct` add
`ReplicaChanged`, a write whose binding changed before it landed, Ordered local acts below):
- *not writable*: step 1, the replica's state forbids writes;
- *malformed*, a programming error: every throw of steps 2 to 10, the checks before step 2 included
  (a type outside the commit's scope, an `opts.gestureId` that an outbox entry or a notice of any
  replica on the device already carries), and every misuse of what the read-and-commit function is
  given: a reference that is not this commit's scope, a view read or an id minted after the function
  returned, or an id minted for a type that mints none;
- *store failure*: anything else. The transaction could not commit, and nothing is written.

An error the read-and-commit function itself throws is none of the three: `commit` writes nothing
and rethrows it unchanged.

A `Refused` is a result, not a failure. Once the transaction has committed, `commit` MUST return its
result: a failure in the steps after the commit (below) is the engine's to log and retry, and never
reaches the caller.

In the **read-and-commit** form, `changes` is a function of the views: `commit` calls it after step 1
and before step 2, with `drawn` and `stored` read inside the same transaction, the scope's spent
ids (`SpentId`, each `{t, id, born, seq?}`, `seq` where the spent id keeps one), the commit's
`physNow()` reading (step 4) and the id of the replica the commit writes to, the active one (§7.12),
so a read and the writes it decides are one transaction. The function
returns the gesture (its changes and `opts`) or none, and MAY return a value of its own, which
`commit` returns beside its result. With none, `commit` writes nothing, ticks no clock and returns
none. A gesture whose diff is empty still runs steps 2–11. One local transaction:

1. **Writable replica.** The replica is `anon` or `bound`; otherwise throw (not writable).
2. **Scope check.** For `tree/<T>` and `self/overlay/<T>`: if the governing record `T` is dead in
   `stored`, or the scope is known `gone` or `not-found` (`KnownScope`, §7.5), return
   `Refused(scope-dead)` and write nothing. A death that only a boot reveals is not known, since a
   boot sends no dead minted rows: the write is committed, and the server refuses it `scope-dead`
   with a notice.
3. **Stamp.** Read `meta.hlc`, `observe(hlcHigh)` and `s := tick()`. `s` is the gesture's stamp;
   each entry keeps it as `stamp`, and `commit` returns it as `stamp`. The clock is written back
   only when the commit is accepted (step 11); a refused commit writes no clock.
4. **Supersede, retire, then deltas.** `supersede` lists distinct gesture ids whose complete effects the
   new gesture replaces. It is allowed only in an anonymous replica, whose entries have never
   been sent (§7.10). Each named gesture MUST exist in this replica and scope, and all of its
   entries MUST be held or ready with `n` absent; otherwise throw before changing anything.
   Remove those whole gestures and fold their dependents silently (§7.3), as for an undo. Unlike an
   undo, a later entry also loses its guards on the records they or their dependents created: the
   replacement is numbered after that entry, so no stamp of such a record can stand when it arrives,
   and what the entry read lives on in the replacement.
   Return their ids as `superseded`, in commit order, when any were named. The replacement MUST
   carry every effect the product keeps, including monotone state writes: superseding does not
   copy old deltas into the replacement. A refusal or failure of this commit supersedes nothing.
   Then the retire: `retire` lists records `(t, id)`, and every held
   gesture of the scope that carries no command, and whose every delta removes (`life → dead`) one
   of them, ends `undone`, as `undo` ends it, its dependents folded silently (§7.3). `commit` returns
   their gesture ids as `retired`, in commit order; a commit refused at step 8 retires nothing. A
   retired removal never happened, so the record keeps its untouched fields, and a minted or derived
   record is back in `drawn`: the gesture writes it by an update. A commit that names both `supersede`
   and `retire` folds the dependents of both in one pass, as a replacement: a later entry's guard on a
   record the retired gestures' dependents created goes with them too. From here on `drawn` and `stored`
   hold neither the retired entries nor the parts their fold removes. Then diff `changes` against
   `drawn`, emitting only changed fields, stamped `s`:
   - A minted or derived delta carries the record's `born`. A create gets `born = s` and
     `life = [alive, s]`.
   - A create of an id already in `drawn` is dropped, after its anchor, if any, is checked.
   - A keyed-with-life put's life:
     - `[alive, s]` when the gesture makes the record present, and for a `wholePut` type whenever
       the put leaves it present;
     - `[dead, s]` when it removes it;
     - otherwise the drawn life register, unchanged.
   - A put that makes a keyed record present diffs against no record: it writes every field the change
     names, changed or not, stamped `s`. A keyed type is never revivable (§2.4), so the server keeps no
     field of a dead keyed record (§6.10 G1), and a value its dead row in `drawn` still shows is not one
     the server holds.
   - A put that leaves a `wholePut` record present writes every client-written lattice field of its
     type, changed or not, stamped `s`; a change that leaves one out throws. A change that removes a
     `wholePut` record carries its life alone (§6.1 step 2 refuses a dead whole delta with a field
     register); one that names a field value throws.
   - A text edit of a field that is not a text field of the record's type throws. A `wholePut` type
     has none (§2.4), so any text edit of one throws.
   - A revive takes `born` from `drawn` or from `SpentId`.
   - An update or delete of a record absent from `drawn` throws.
   - A create or a move MAY carry an *anchor* `{field, below}`: an order field (D-25), and the
     record above the drop point or none for the top. An anchored create and a move take D-25's
     drop position, with `below` looked up in `drawn`, then in `stored`. A move writes only `field`,
     by an update; a move and an update of one record in one gesture fold into that one update, and
     the update writing `field` throws. An anchor absent from both views throws, and so does a value
     for `field` beside an anchor.
   - A created record's client-written `time` fields that the change leaves unset take `physNow()`.
     A commit reads `physNow()` once: the read-and-commit function, step 3's `tick` and these fields
     all take that one reading. A field that records each save's own moment is an `lww` field, not
     a `time` one (which joins as `const` and keeps its first value): the product writes it from the
     `now` the read-and-commit function receives.
   - A number, at any depth of a field value or of a command argument, is rounded to its domain's
     `quantum` `q`, in IEEE-754 doubles, with
     `roundHalfAway(y) = sign(y) × round(|y|)`: `roundHalfAway(x / q) × q` for an integer `q`, and
     otherwise `roundHalfAway(x × k) / k` with `k = round(1 / q)`. For a reciprocal quantum whose
     actual scale is exactly `10^d`, `0 ≤ d ≤ 22`, a canonical JCS decimal with at most `d`
     fractional places is preserved before rounding. If reciprocal scaling overflows, the finite
     input is preserved because representable spacing exceeds the quantum. Ordinary finite
     nondecimal rounding is unchanged. Every result must be finite and negative zero becomes
     positive zero. A number is on its quantum iff normalization leaves it unchanged; the server
     admits only such numbers (§6.1 step 2).
   - A text change names the text it was edited from. The entry keeps that text in `baseTexts`.
     The delta's base is `{rev}` when that text is the confirmed text at that rev; otherwise
     `{text}`.
   - A typed leaf (§2.4 References) of a field value the gesture writes or predicts, or of its
     command's arguments, that breaks §6.1 step 2's leaf rule throws: dependents and id maps read
     every leaf of a queued entry. A scalar `ref` and a `ref<t>` argument are left for admission.
   - A command prediction MAY include server-written lattice fields, text and serial values.
     Predicted serials name declared serial fields and MUST be positive safe integers; otherwise
     the commit throws. Predictions fold locally, never entering wire deltas or the digest.
     The command's confirmed row supplies its actual text, rev and serials through result and pull.
   - An opted command accepts `scopedPredict: [{scope, changes}]`. Nonempty `predict` and
     `scopedPredict` cannot coexist; an opted command's legacy `predict` becomes its origin
     projection. Group scopes uniquely, origin first then UTF-8 order, always retaining an empty
     origin marker. Persist `predictions`; legacy entries retain `predict` and omit `predictions`.
     The canonical grouped prediction bytes are bounded by `EFFECT_MAX_BYTES` (§9.7); exceeding it
     refuses `too-large` atomically, leaving no entry, clock change or partial notice. Ordinary
     `intent.d` stays in the origin and is active only while its origin marker is uncovered.
5. **Ids.** Minted ids come from a CSPRNG by the type's `mint`, or are seeded (D-8). Label-based
   derived ids come from `derive` (D-26).
6. **Guards.** `guard` lists registers `(t, id, field)`, and guards exactly those: each becomes
   `(t, id, field, its stamp in stored)`, null when unset (D-19). Each listed field MUST be a
   lattice field of a type the commit's scope holds; any other throws: `life`, a text field, an
   undeclared field, or a field of a type another scope holds. A text field is never guarded: it
   has no stamp; direct text edits merge instead (§6.11), and a command resolves its own condition.
7. **Group.** `atomic`, `hold` or `cmd` → one intent; otherwise one intent per record. An intent
   changes a record at most once: changes that give one record two deltas, other than the move and
   update step 4 folds, throw. Each guard goes with the intent that writes its record; a guard on a
   record no delta writes goes with the first intent. The gesture id is `opts.gestureId`, or one
   `commit` mints with at least 122 bits from a CSPRNG, unique on the device without a check. The
   k-th intent's entry has `localId = <gestureId>/<k>`. An intent exists only if it carries a delta
   or a command: guards are dropped when the gesture has neither, and a gesture with nothing to send
   enqueues nothing (held or not), so no retire can match it. A string of the intents (their scope,
   deltas, guards, command and gesture id), a key or a value at any depth, that holds U+0000 throws,
   as §6.1 step 2 refuses it. On Android a value nested so deep that its stored entry or notice would
   pass the parser's 128 levels throws too, malformed `too-deep`: opening the store parses them all.
8. **Caps and size.**
   - A gesture whose deltas, applied to `stored`, raise a capped type's visible count above its cap
     by the growth rule (§6.1 step 12) returns `Refused(cap)` with detail `{type, cap}`, as §6.1
     step 12 gives it, and writes nothing. The gesture's command prediction is not counted. Held
     deletes still occupy their slots (§7.6).
   - If any intent, pushed alone, would make a request body over `PUSH_MAX_BYTES`, the whole gesture
     is refused: nothing is enqueued and no clock is written, a notice `notice:<gestureId>/0` holds
     the gesture's content, and `commit` returns `Refused(too-large)`. The body is measured as the
     sender encodes it (§7.4), `jcs({replica, account, ackThrough, intents: [intent]})`, with `n`
     and `ackThrough` at their widest, 2^53 − 1, and `account` the replica's, or, in the `anon`
     replica, a string of `ACCOUNT_ID_BYTES` bytes that `jcs` prints unescaped. An entry as
     committed so always fits a request alone; §7.4 refuses one that grew past it.
9. **Enqueue.** Each entry takes lineage A in a `bound(A)` replica, and `anon` in the `anon` replica
   (D-27).
   - `hold` → `held` with `releaseAt = deviceNow + HOLD_MS`. On Android the gesture carries its own hold
     length, `Gesture.holdMs` (`HOLD_MS` unless set), and `releaseAt = deviceNow + holdMs`; a negative
     length throws malformed `hold-length`. The Android store never asks for less than nine seconds
     (`Withheld.windowMs`); its weigh-in Undo lasts the system's accessibility timeout.
   - Otherwise `ready`.
10. **Device rows.** Write `opts.local` rows into `device/<product>`. A commit with only local rows
    is legal. A key that matches no device row of the product's registry (`keyPattern`) throws.
11. **Clock.** Write `meta.hlc` back, and `hlcHigh := s`.

After the commit: notify tabs (§7.8), kick the sender, and schedule release timers.

#### Ordered local acts

`commitAct` commits ordered scope segments in one durable local transaction. Its prepare callback
receives an initial-snapshot `ActContext` and returns `(ActRequest?, value)`. `ActRequest` names the
ordered scopes, a hold flag and an optional gesture ID; repeated scopes are allowed. A nil request
decides no write. The segment callback receives that value, the segment index and a `CommitContext`
over the tentative projection through all earlier segments. It validates and produces that segment's
gesture before the engine stages it. `ActContext.inScope` lends a reader of the immutable initial
snapshot only during load. `finishLoad()` closes that phase and rethrows its first scope or read
failure, including a failure the callback caught. It is idempotent; both identity methods call it
before drawing randomness. Raw prepare callbacks call it before their pure decision, and the kit
runner does so automatically. All reader loans expire when their bodies return.

Browser storage may replay pure deterministic load after a missing-scope demand, under the same
writer transaction and snapshot. After successful load, a prepared raw commit body and each prepared
act segment are retained until commit: discovering a prediction target hydrates its scope without
replaying decisions, identity draws or the segment callback. No decision, identity draw or device write precedes successful
`finishLoad`. Native prepare loads once. Existing scopes used for minting must be borrowed during
load; an unborrowed new tree or overlay requires no initial cache, cursor, known state, pending
entry or governing record, and an earlier segment must create its governor before those IDs are used.

A composed act (domain kit §9.7) decides in parts, each through what the parts before it plan.
`ActContext.stage(scope, segment)` ends the current load, calls `segment` with a `CommitContext` over
the act's tentative copy through every segment staged so far, commits its gesture to that copy as an
act segment, and answers its local refusal `{refused, detail?}`, or nothing. `beginPart()` ends the
current part and opens the next part's load: its `inScope` reads, and its identities are drawn,
through the staged segments, so a part sees an earlier part's writes.
Staging writes nothing durable: the tentative copy is thrown away, and the request's segments commit
afresh in the segment phase, under the act's one hold. A storage replay re-runs prepare from the
initial snapshot, staging included.

All actual entries share one gesture ID and globally flat local IDs `<gestureId>/<ordinal>`, with
consecutive commit order. Every segment uses the captured physical time; real segment stamps increase
strictly. A segment with no write need not have a stamp. When any segment is held, every actual entry
is held until the same deadline from the captured device time. One Undo covers every still-held entry.

The transaction publishes only after all segments succeed. Any local refusal or thrown failure rolls
back all segments, device rows, clocks, identity reservations, retirements and supersessions. A local
too-large refusal leaves no partial notice. `ActReceipt` contains the shared gesture ID, ordered
segment receipts `(scope, stamp, localIds, ids)`, flat `retired` and `superseded` lists, and `releaseAt`.
`CommitReceipt` is unchanged. There is no generic record-count or half-request-size act limit.

An act is local atomicity, not server atomicity. Its intents remain separately numbered and admitted
in order, with the existing dependent-scope rejection rules. A later remote refusal does not reverse
an earlier admitted intent.

A write takes the `activeBinding()` (§7.12) its caller planned it under, outside the transaction and
across awaits, as a product's multi-step write does: the browser engine's `commitAct(prepare, segment,
{binding})`, and the native `Replica` port's: Swift's `commit(_:planned:_:)` and `commitAct(planned:_:segment:)`,
Kotlin's `commit(scope, planned, body)` and `commitAct(prepare, segment, planned)`. Without one, the
browser engine takes the binding standing when the call is made, for `commitAct` and every `commit`, so a
write the page's back/forward cache held while another tab moved the seat is guarded too; a native write
without one is not guarded, since it plans and commits under the one lock. Holding the writer, before any
callback runs, a binding that no longer stands throws `ReplicaChanged`, exported beside the engine (on
native, beside the port: Swift's SyncAPI, Kotlin's sync-api), and
the write lands nothing: a sign-in or a sign-out in between, in this tab or another, the sign-in that binds
the anon replica in place included. The caller handles it, and the engine reports it as no failure and
tells its commit's step `not-writable`.

### §7.2 Send order

Every committed gesture is sent as its own entries, in commit order: `commit` enqueues one entry per
intent (§7.1 step 7), and the sender numbers ready entries in commit order, passing over held and
held-back entries (§7.4). An epoch change preserves those positions: old acknowledgements return
ahead of later dependent edits and deletes, including entries already numbered before the change.
Before its result, an entry changes only by a fold (§7.3, §7.7 step 3), a
restamp or a write map (§7.7), conformance as it is sent (§7.4), or, while held or ready, by the capture
command a later act's preimage joins to it (§7.3 Undo of an act, Capture), or ends before binding by a
supersede (§7.1 step 4).

### §7.3 Hold, release, undo

An act whose request is held gives every actual entry the same release deadline, computed from its
captured device time. One gesture ID names the whole hold. Undo eligibility examines every entry
of that gesture across scopes; a released entry removes the offer in every scope. No-op segments
create neither entries nor a hold of their own.

```
release(entry): tx: if entry.state = held → state := ready; kick the sender
undo(gestureId): tx: if every entry of the gesture is held → delete them, fold their dependents
                 silently (below), put back the device rows its act journaled (Undo of an act,
                 Device rows), return true; else return false
```

**Silent fold.** An undo, retire and supersede (§7.1 step 4) fold the dependents (§7.7 step 3) of the entries
they end silently, in the same local transaction, with no notice: in every later held or ready entry,
the dependent deltas are removed, with the guards on their records, and a dependent command with its
prediction. An entry left empty ends `undone`. A dependent of a held entry is never numbered (§7.4),
so a silent fold never meets a sent entry. A supersede's source and its dependents are anonymous,
and likewise have never been sent.

- Release runs in every replica state.
- **Triggers:**
  - an in-process timer at `releaseAt`, owned by the app or process (on web, a timer in every tab);
  - **leaving the app** releases every held entry into the durable queue at once, and the sender
    attempts one best-effort push at once, whatever backoff is running, unless a server-requested
    wait is running (§7.4); that push neither resets k nor ends the backoff. Leaving is the process-
    or scene-level signal: Android `ProcessLifecycleOwner` `ON_STOP`, iOS scene `.background` of the
    last foreground scene, and on web no tab of the app visible, debounced, or the last tab's
    `pagehide`. A tab that becomes hidden decides after `LEAVE_DEBOUNCE_MS`, and leaves only if no
    tab has announced it is visible by then (§7.8). A page suspended before `LEAVE_DEBOUNCE_MS`
    elapses releases on its next resume or `pagehide`; the hold is durable either way. The push of
    the last tab's `pagehide` SHOULD number the ready entries and send them with `fetch(keepalive)`,
    up to `KEEPALIVE_BYTES`. A reload is a `pagehide`;
  - engine start releases every held entry, with no Undo shown: on iOS and Android the process's
    start, on web the first tab's (§7.8);
  - sign-in and sign-out release every held entry into the durable queue (§7.10).
- Undo is offered from held entries with `releaseAt > deviceNow` while the app stays in the
  foreground. It is not offered again after leaving. An activity or scene recreation inside the app
  (a dark-mode switch, a rotation) is not leaving: the Undo transient is redrawn with its remaining
  time.
- No background timer, job or task keeps a hold. A released entry is sent like any ready entry, by
  the flush or by a later sender run.

#### Undo of an act (K-3)

`undo(gestureId)` above stays the held-only Undo. An act MAY also opt into Undo after its hold, by its
`ActRequest.undo = {version: 1, segments: [{index, recipes}], local?}`: each named segment's recipes, a closed union
over `Target = {scope, t, id, slot}` (`slot` in §6.4's encoding) and `RecordAddress = {scope, t, id}`:

```ts
type UndoRecipe =
  | { kind: 'fields', restoreCommand, targets: { target: Target, defaultValue?: Json }[] }
  | { kind: 'createdRecord', restoreCommand, record: RecordAddress }
  | { kind: 'command', command, input: Json,
      evidence: { ownedFields: Target[], unchangedCreatedRecords: RecordAddress[], unchangedCreatedScopes: ScopeRef[] } }
```

- A `fields` or `createdRecord` recipe names its segment scope's `engine: "restore"` command, and its targets
  and record live in the segment's scope, of types that command restores. A field target's slot is a client
  `lww` field, a client text, or the life of a keyed type with life or a revivable type; never born. A
  created record's type has life, governs no tree and is not whole-put, and the record is absent from
  `drawn` before the act. A `command` recipe names an `inverse: true` command of the segment's scope kind;
  its evidence may name any scope. A segment named with no recipes (`recipes: []`) is named for evidence
  only: it is journaled like any other, so its receipts join the act's history and can prove what another
  segment's `command` recipe names, a scope the act created and this segment wrote among them. An act names at
  least one recipe. Anything else throws malformed before the act changes anything.
- **Capture.** Before any segment changes a projection, the act reads each field target's value in
  `drawn`: its *first local preimage*, with the sequence of the row it was read over and the epoch that
  sequence counts in: the confirmed row's, or, where no row of the record is confirmed, the dead row's its
  `SpentId` keeps (§7.5), so the Undo of a revival from a spent id walks from the death the device pulled;
  null where neither holds one. `drawn` also reads over the entries committed before the act in its replica,
  and an entry committed before an act's own is one its `drawn` read: an Add (§7.10) first makes each act it
  adopts give up every target the adopting replica holds a write of, a write that act never read.
  Each one whose stored effects (§7.7) write the record, acknowledged in the preimage's epoch, moves the
  sequence to its receipt row's `rowSeq` where that row starts at the sequence (its `beforeRowSeq`): in
  commit order at the capture for an entry already acknowledged, and in the entry's ACK transaction (§7.4)
  for one acknowledged later, while the act's source entry is still in the outbox. A preimage taken before
  the replica held an epoch takes the receipt's. So the Undo of a removal walks from a birth the device made,
  though the act that made it keeps no journal. An ordinary entry's answer carries no receipt, so the act's
  transaction gives each entry a journaled preimage read over that is still held or ready and carries no
  command its scope kind's one `engine: "capture"` command (none, or several, throws malformed): its ACK then
  carries the receipt the walk steps over, signed in or signed out. An entry already sent keeps its intent
  (§7.2), and so does one the command would carry past `PUSH_MAX_BYTES` alone (§7.4), since a person's own write
  always lands: its answer moves nothing, and a row it wrote breaks the walk (Materialize). A life's preimage also keeps
  the record as read (`record`: its birth, field registers and texts), which a revival draws. An unset slot takes the target's
  `defaultValue`, the product's value equivalent to unset (`null` is a value); without one the act throws
  malformed. A named segment runs as one
  scoped intent: a segment with its own command needs `scopedEffects`, and any other gets its scope kind's
  one `engine: "capture"` command when it writes a delta (none, or several, throws malformed). A capture
  command does not stop a retire (§7.1 step 4) from matching its removal, and an entry left with no delta and
  only a capture command is empty: the fold that left it so ends it (Silent fold, §7.7 step 3).
- **Record.** The act's transaction writes its `ReversibleAct` (§2.5), `actId` its gesture id: one source
  entry per named segment that left an entry, with its recipes, its preimages and the value the act left in
  each target (`written`). A segment that writes nothing leaves none, and an act left with none records
  nothing.
- **Device rows.** `local`, a list of device row keys, names rows the act writes (§7.1 step 10) that its Undo
  takes back; a key the act does not write throws malformed before the act changes anything. The act's record
  journals each in `local` as `{product, key, before, written}`: the row as it read before the act (null where
  absent) and as the act left it. An Undo puts each row back to `before` in its transaction, but only where the row
  still reads `written`: a row changed since keeps the change, as a field a later edit masks does. Every Undo does: a
  Reserve, a Held cancel, and `undo(gestureId)` of an act still wholly held. Where a write map's join renames an id in
  a device row's value through the product's hook (§7.7 write map, step 1), the journaled `before` and `written` of
  that product's rows are renamed alike, so the row still reads what the act left and its Undo puts it back. The
  inverse act journals each row it put back with `before` and `written`
  exchanged, and a cancellation's receipt keeps them alike, so a Redo writes the act's rows again, under the same
  condition. A request answered `unavailable` writes no row. Rows move at the request, with the optimistic
  projection, and stay where a slot later skips: they are the device's notes, which no server checks, and one
  that waited for the slot's result would leave the device without them until the server answered, a roadmap a
  Redo plants reading as unread while its scopes boot.
- **Retention.** A source entry's `ok` stores `{epoch, n, outcome: 'ok', acceptedEffects}`, its receipt
  after the result's maps, and a terminal refusal `{epoch, n, outcome: 'refused'}`, in the result's
  transaction (§7.4), before the entry can settle or be collected. One attempt an epoch: a replayed answer
  replaces it. A death before that transaction leaves the entry `sent`, and its resend's stored result is
  retained. An `ok` whose receipt the replica cannot read (§7.4) retains none, and the source's history is
  `unavailable`.
- **Epochs.** An epoch change (§7.5 step 1) drops every attempt of another epoch. A source still in the
  outbox replays and earns its own; a collected one has none, and an inverse never reconstructs it. A
  changed-epoch answer that records its results before the change keeps those, which are the new epoch's.
  Adopting a first epoch drops nothing.
- **Maps.** A write map's logical map (§7.7) renames the journal's scopes, targets, records, typed inputs and
  receipts with the queue, and so the scopes, targets, records, references and typed inputs of its inverse
  requests and cancellation receipts: an Undo requested, or a held act cancelled, in a tree whose governor
  the server redirects follows it into the redirected tree. A command input is renamed in the scope its
  holder had, before that scope moves. A value recorded for a field (a preimage, a written value, a default,
  an operation's earlier value, a redo value, a revival's registers) is renamed as that record's field
  would be, so a typed reference it holds follows the map: an Undo of a `ref<tree>` field whose tree the
  server redirects restores the redirected id.
- **Release.** `releaseReversibleAct(actId)` says the product's stack no longer needs the act: its record and
  values go, once no unsettled inverse request reads it, with a settled request whose inverse act it is. No
  product stack outlives its process: engine start releases every act and cancellation that no unsettled
  request reads.
- **Scope end.** A scope that ends (§7.5 step 2, or a dead governing row) keeps none of its values in the
  journal, in the same transaction: its sources lose their recipes, preimages and written values and become
  `unavailable`, a cancellation's units there go, and a slot still waiting there vacates, skipped
  `scope-gone`. A release (§7.9) is no end: the values stay the person's.

`requestInverse(sourceActId, inverseSlots?)` asks for the inverse of a journaled act, in one transaction.
`inverseSlots`, a complete `[{index, recipes, local?}]` by source ordinal, replaces the stored recipes (a product's
Redo); there are no callbacks. A slot's `local` holds device rows `{key: value}`, as `commit`'s `opts.local` takes
them, each a row of its source scope's product (§7.1 step 10): given `inverseSlots`, they are written in the
request's transaction in place of the journaled rows, and the inverse act journals each with `before` the value it
read, so the Undo of that Redo takes them back. Each recipe is checked as at the act, and a field target must be one the act
journaled a preimage of; anything else throws malformed. A cancellation journals none, so its replacement
holds no field recipe. Asking again for the same act answers its existing request.
1. **Held cancel.** An act every entry of which is still held is cancelled at once, as `undo` cancels it,
   its dependents folded silently. The request settles `cancelled`, whether anything drawn changed, and the
   act leaves the journal. In the same transaction a `CancellationReceipt` lists the cancelled entries and
   keeps what the act's ordinary deltas actually took out of `drawn` (a product command's effects are its
   own, and have no generic Redo): each register the act wrote that now reads otherwise, with the value the
   act wrote, the value it reads now and the version it reads now (a pending entry's write, the confirmed
   row's accepted version, or unset in the record's birth), and each record it created that is now absent,
   with the act's own creation values. A later local edit that masks the act's write took nothing out and is
   no unit. A reference taken before the replica held an epoch belongs to the epoch it then takes.
2. **Reserve.** Otherwise the request takes an inverse act id and a request id, and one stamp. Walking the
   act's sources backwards, each source's generic recipes become one restore slot in its origin scope, each
   target in one slot only, restored to its first preimage; each `command` recipe becomes a slot of its own.
   Each slot is an outbox entry at the next commit position, `ready`, its command's arguments still unbound,
   carrying the optimistic projection of its restore (each value at the request's stamp, a created record
   dead) as its origin prediction. A revived life draws its record even where `drawn` no longer holds it (its
   death already pulled): with the values its preimage's `record` kept, so an Undo of a delete, or a Redo of a
   creation or of an Undo that took a record away, draws at once and offline. On an anonymous replica no
   server settles the request until a sign-in adds its work (§7.5), so what it draws is all the person sees
   till then: before it projects, each operation of an act's Undo or Redo is held to the restore's condition
   (§6.4) over `drawn`, the act's own writes read from its entries, which no server has reclocked. A `field`
   whose last own write no longer stands as the server would hold it skips `version-changed`: a record
   that died since and cannot be revived, keyed or not, keeps no field or text there (§6.10 G1), though
   its dead row in `drawn` still shows them. A `createdRecord` that is not alive, or any of whose slots
   another write changed, skips `record-changed`; one on a target the act never wrote is dropped. A skipped
   operation leaves the slot, counted with the slot's own skips (step 5), so the projection, the inverse
   act's journal and the restore sent after sign-in hold only what stays, and the Undo never takes back a
   write made since it. A Redo of a cancellation binds by its references, which the server checks. The
   inverse act journals each restore slot as a source whose recipes
   put back the values the act wrote (`written`), never a later local edit's, and a life the slot takes
   away, a created record's among them, only where a write can bring it back, with the record as `drawn`
   held it. Its preimages are read at the
   row each restore writes over, which the restore's ACK names.
3. **Barrier.** The sender stops at a slot still waiting (§7.4); later entries keep their positions, and a
   restart changes nothing.
4. **Materialize.** Once every source of the act is authoritative (ended, or `acked` with this epoch's
   attempt), in the request transaction or the numbering transaction. An Undo never erases a write the device
   had not seen when it acted: each `field` operation takes the latest version the act's current-epoch
   receipts own of its target only if nothing but this device's own receipted writes came between the row its
   preimage was read over and the act's last write of the record. From the preimage's `rowSeq`, each next row
   of the record the journal's receipts hold starts where the last ended (`beforeRowSeq` the previous
   `rowSeq`), until the act's last; a write the device had not seen breaks the chain, and the operation skips
   `history-changed`. The check is per row: an unseen write of another field of the record breaks it too. A
   life operation that brings a keyed record back alive carries the client values of its preimage's
   `record` (`values`, §6.4) while the replica's `serverSchema` is 14 or later (§2.4), so the server writes
   the record as its projection draws it, though the death kept no field (§6.10 G1); to an older server it
   carries the life alone. A preimage of another epoch skips `epoch-changed`. An operation on a target no source owns is dropped, as
   there is nothing to take back (a refused source owns nothing), unless a source's history is
   `unavailable`, when it skips `history-changed`. A `createdRecord` is proven by its own receipts alone: its
   creation (`beforeRowSeq: null`) and each later own write continuing it; a gap, or `unavailable` history,
   skips it `history-changed`. A `command` slot gets its evidence: the latest owned version of each selected
   field that has one, each created record proven so, and each created scope proven by its own receipts
   (`beforeSeq: null`, then each next `beforeSeq` the previous `seq`); a created record or scope it cannot
   prove skips the whole slot `history-changed`. `expectedEpoch` is the replica's epoch. The arguments bind
   atomically; a skipped or dropped operation's projection is withdrawn; a slot left with nothing to send
   ends `resolved` unnumbered. Numbered arguments never change: an epoch change replays the entry as it is,
   and the server skips it. A restore names only what the replica's registry declares, whatever registry its
   act, request or cancellation was kept under (§7.4): a `field` operation on a field or text its type does
   not declare is dropped, at Reserve and again here, as one on a target no source owns is; a created
   record's and a revival's `values` hold only declared fields and texts; and a product slot's evidence names
   only declared owned fields. A restore an older build already bound, materialized whether sent or not, is
   sent as it was bound, its arguments being an engine command's (§7.4): where admission refuses it `invalid`
   for a field the registry no longer declares, its slot settles skipped `invalid` (step 5). No gym or journal
   type has an engine restore command.
5. **Results.** A slot's `ok` records its outcomes, withdraws a skipped operation's projection and notes
   whether its receipt changed a row; an `ok` whose outcomes the replica cannot read (§7.4), a refusal, or an
   entry that ends without a result, settles it skipped by `invalid` or that code. The request settles with
   its last slot: `changed` from accepted effects, `appliedCount` and `skippedCount` over every operation,
   those skipped before sending included, an atomic product slot counting one. A settled slot keeps no values.
   The restore's ACK reclocks every later queued write of a register it restored, so an edit queued after the
   Undo stays the newest.

A Redo of a cancellation is `requestInverse(inverseActId)` too, and reserves ordinary restore slots at once,
one a scope: each field unit restores the value the act wrote expecting the version its reference binds to,
an accepted version of this epoch, or an absence in that birth (`expected: {kind: 'absent', born}`); each
created record is created again (`createRecord`) only while wholly absent. A pending reference binds in its
entry's ACK transaction to the version that entry wrote: from its receipt, or an ordinary entry's own delta
stamp, which the restore's condition checks; a text without a receipt binds nothing (`unbound`). The slots
wait while the replica holds no epoch, in which their references bind, so a Redo asked signed out draws its
record at once and goes up once the replica holds an epoch: at sign-in, the account's dormant replica's, or
the first a fresh replica's pull takes (§7.5 step 1); and they wait while an entry a reference names is queued. A reference left unbound, or whose entry ended without an
ACK, skips its operation `reference-unbound`, never substituting what is visible now. A cancellation of an
act that ran a product command has no generic Redo: without `inverseSlots` it answers `{kind:
'unavailable', requestId: null, reason: 'product-redo-required'}`. The receipt, and the acts whose sources
its references wait on, stay until the Redo settles or the product releases it.

`readInverseResult(requestId)` answers `{kind: 'cancelled', requestId, inverseActId, changed}`,
`{kind: 'pending', requestId, inverseActId, localChanged}`, `{kind: 'settled', requestId, inverseActId,
changed, appliedCount, skippedCount}`, or `{kind: 'unavailable', requestId, reason}`. A transport failure
stays pending. A Redo is `requestInverse(inverseActId)`: it writes back the values the act wrote, and only
where the Undo applied, since it owns nothing else. Sign-in's Discard of a product settles that product's
waiting slots skipped `discarded`, and takes that product's source entries, cancellation units and requests
with its work; an Add carries them. Slots stay counted as unsent work until then.

### §7.4 Sender (one per replica: the web leader tab, or an app-scoped worker)

```
loop while state = bound ∧ ¬authPaused ∧ online:
  tx: number ready entries in commitOrder, up to PUSH_MAX_INTENTS, and while the request body stays
      within PUSH_MAX_BYTES (the first entry of a request always goes), passing over held-back
      entries, those of an undeclared product and those that wait their turn (below), and stopping
      after the first command entry, at a held-back command entry, or at an inverse slot still
      waiting once it is offered materialization (§7.3 Undo of an act):
      first conform every sent entry, then each ready entry as it comes to be numbered (Conformance,
          below): a changed entry is stored conformed, and an emptied one ends undone
      n := nextN++, digest, state := sent
          (no entry is numbered while a command entry is `sent`)
      an entry whose one-intent body, at that n and the current ackThrough, exceeds PUSH_MAX_BYTES
          is not numbered: it grew after commit (a restamp adds digits, a write map lengthens an
          id), so it ends `refused` `too-large` by §7.7, with its notice (an orphan with none of
          its own while its origin's notice decodes), and its dependents fold
  POST push jcs({ replica, account, ackThrough, intents: sent entries by n })
      // the body is its jcs
  network error, or no answer by REQUEST_TIMEOUT_MS → backoff
  503 {retryAfterMs}            → sleep max(retryAfterMs, the backoff draw)
  retry {n, retryAfterMs}       → entries from n stay sent (unless §7.7 step 1.3 returned them to
                                  ready: it takes precedence); wait, then continue
  401, account-mismatch, or a 200 or 409 served as another principal (§9.1)
                                → authPaused := true (no retry consumed), nothing applied
  426 upgrade-required          → stop until upgraded
  400 or 413, several intents   → halve the batch: resend its first ⌈count/2⌉ entries by n
  400 or 413, one intent        → nextN := its n, every later sent entry returns to ready, and the
                                  entry is refused by §7.7 (400: invalid, 413: too-large) with its
                                  notice; an orphan ends without its own (its content rides its
                                  origin's notice, while that decodes), and dependents fold transitively
  every 400                     → also emit the telemetry event sync-push-malformed, with no intent
                                  content
  authenticated 200, or 409 replica-forked | replica-foreign | gap:
    validate the response envelope (below)
    if response epoch ≠ non-null serverEpoch → epoch recovery (below); retry
  replica-forked | replica-foreign | gap → take the epoch if serverEpoch is null; re-identify (§7.11)
  in the first batch, before its first result: if serverEpoch is null → serverEpoch := the response
      epoch (an answer with no result takes it in the transaction that sets ackThrough)
  each result, in ascending n, in batches (below):
    ok      → acked, resultSeq := seq, resultEpoch := the response epoch; apply the write map (§7.7)
    refused → §7.7; after a `clock-skew` recovery, back off before the next push
  in the last batch, once every returned result is recorded:
    ackThrough := retry ? min(lastN, retry.n - 1) : lastN
backoff: sleep random(0, min(ceiling, 1 s · 2^k)), then k += 1; ceiling = liveHint ? 30 s : 300 s; k resets
         on a response with results, unless one of them is `clock-skew`
         (liveHint: computed now by the product's view rule, Appendix A)
kick (wake now, k := 0): commit, release, undo, connectivity change, foreground, auth refresh, a
         pull's epoch the replica did not hold (§7.5 step 1); a kick
         never cuts short, or resets k during, the backoff after a clock-skew recovery
server-requested wait: a 503's or a retry's retryAfterMs, from the response's receipt; no push
         starts before it ends: a kick wakes the sender no earlier, and a leave (§7.3) attempts no
         push during it
```

**Undeclared products.** A store may hold entries of a product its registry does not declare: one its composition
dropped, until the carry takes them (§7.13). An entry is such a one when its scope, or a scope it predicts, belongs to
no product the registry declares; a tree or an overlay belongs to none where no type governs trees. The sender passes
over it, a command too, and nothing waits behind it: it takes no number, counts as no work to send, and stays as it is,
with no notice. In the numbering transaction a `sent` one first gives its `n` back, as an emptied entry does
(Conformance, below).

**Its turn.** A product whose service answers otherwise in another order of commands may hold an entry back with the hook
`waitsItsTurn(product, entry, holding)`. `holding` is what the replica keeps of the product: `{entries, rows, confirmed,
notices, epoch}`, its device rows as `rows`. The sender asks it of each `ready` entry in the numbering transaction, and
passes over one that waits as over an undeclared product's; a `sent` entry never waits. Journal's hook is A.3's.

**Conformance.** A push carries no name the replica's registry retires (§2.4). A write queued under an older
registry, by a build since updated or by an older bundle's tab sharing the store (§7.8), may hold a field or
property the registry has since retired, which admission refuses `invalid`; the person's write lands without
it. A name the registry neither declares nor retires stays: a newer bundle's tab sharing the store may have
written one its newer registry declares, and an older leader sends it as committed. In the numbering
transaction the sender conforms every sent entry, and each ready entry as it comes to be numbered, by
`conform(intent, registry)`, a pure and idempotent function:
- a delta loses the fields and texts its type retires, and goes once it holds neither a life nor a field or
  text;
- a guard on a field its type retires goes;
- inside a `json` command argument, at any depth through `items` and nested objects, an object loses the
  properties its domain retires;
- everything else stays as committed, for admission: a name the registry does not know, a type or command
  it does not declare, and an engine command's fixed arguments (§6.4).

A changed entry is stored conformed in that transaction, and a sent one takes its new intent's digest. An
entry left with no delta and no command of its own ends `undone` with no notice, as a silent fold ends one
(§7.3): what conformance drops creates no record and writes no life, so nothing depends on it. A sent one
first gives its `n` back: `nextN :=` its `n`, and it and every later sent entry return to `ready`, the later
ones numbered again in commit order. An intent a server admitted before its answer was lost, sent again
conformed, no longer matches the digest the server stored: the server answers `replica-forked`, and the
replica re-identifies with nothing lost (§7.11). Each entry of a gesture conforms on its own, and an emptied
one ends alone. A held entry is conformed only once released and numbered, so Undo, offered only while every
entry of its gesture is held, removes the entries as they were committed; an Undo or Redo after the hold
restores only what the registry declares (§7.3 Undo of an act, Materialize). Confirmed rows keep what the
registry does not declare (§7.6). An acknowledged entry is sent again only after an epoch change returns it
to `ready`, and is then conformed as it is numbered. Views draw only a pending delta's declared fields and
texts (§7.6).

A round with nothing to push, no sent entry and no ready entry the sender would number before a held-back
command entry or an inverse slot that cannot bind yet, asks the server nothing, not even a hello, and waits
for a kick: a held entry's release, a commit, an undo, a pull's new epoch and a sign-in each are one.

**What holds work back.** The Swift and Kotlin engines publish it as `SyncStatus`: `online`,
`authPaused`, `upgradeRequired`, `compositionStop` (§2.4 Product rails) and `failedPushes`, the
records of the unsent entries of each scope whose last push failed with anything but a `400`, `409`
or `413`, until a push of that scope is
answered `200` or one of those three (a `400` or `413` changes the next push, a `409` re-identifies or
pauses). An opted command's records are listed under every scope it predicts, as its origin's push
ended. A malformed recovery `409` (below) is a failure. A product shows an unconfirmed record as
unsent while any of the five holds it back; Kotlin's `SyncStatus.Snapshot.holdsBack(scope, key)`
applies that rule, and holds nothing back signed out. `unansweredPushes` names the scopes of
`failedPushes` whose last push got no answer the engine could read — no network, a refused connection,
the request deadline, or a `200` whose body is not a push response (Kotlin also counts a reply over
its size cap, and a `200` whose continuation metadata or scoped size the replica cannot accept) — so a product can tell a server
it never reached from one that answered with a failure.
Kotlin's `unavailablePushes` names the scopes of `failedPushes` whose last push the server answered
with a `5xx`, so a product can tell the log's outage from a refusal.

The principal check precedes epoch handling. A `409` used for recovery MUST carry a nonempty string
`epoch`, a nonnegative safe-integer `serverTime`, and one of the three conflict codes above;
a malformed envelope is a transport failure, leaving the replica, cursors and entries unchanged.
An authenticated `200` validates every scoped receipt, and every inverse slot's outcomes, before any
ACK-side mutation, including offset sampling, each against the sent entry at its result's `n`: an entry
acknowledged under an earlier replica id keeps its old `n` until it settles, and no result answers it.
Require the origin and every predicted scope after global-ID remaps; reject duplicate,
unknown or invalid scopes, malformed slots, rows of a type outside their declared scope, and missing
required markers. Additional well-formed discovered scopes are accepted and persisted as receipt-only
empty-d markers. A response over `SCOPED_RESPONSE_MAX_BYTES` that answers a scoped entry is a transport
failure. A rejected receipt never stops sync: its `ok` is *unreadable*, and still acknowledges its entry,
since the server holds the write. The entry records no receipt, every projection of it ends at once (the
pull brings its rows) but a joined one (§7.7 **Joined predictions**), which the next pull of its scope
covers, its source's Undo history is `unavailable`, an inverse slot settles skipped
`invalid`, and the response emits `sync-push-malformed`, with no receipt content. A continuation has positive safe-integer `n ≤ lastN + 1`, strictly after every
returned result, and nonnegative safe-integer `retryAfterMs`; malformed metadata is a static transport
failure with no ACK mutation. An authenticated changed-epoch `200` triggers atomic recovery before ordinary result batches.
If the replica has no retained acknowledgement from an older epoch, record its successful results
and their product receipts in that same transaction before the epoch change; these acknowledgements
belong to the response epoch and are not requeued. No already accepted removal is reported as a
failure merely because its reply first revealed the restore. Otherwise, earlier acknowledged
intents must replay first, so discard the response's results. In either case discard `lastN` and
re-identify; remaining sent entries and old acknowledgements replay in commit order. Commands whose
successful effects can delete their own replay evidence MUST retain a durable server receipt (A.2).
An unchanged epoch keeps ordinary conflict recovery and result batching. A null epoch is adopted
without an epoch reset; a success adopts it in the first result batch as below.

A ready entry is *held back* while it depends (§7.7 step 3) on a held or held-back entry or on an
orphan awaiting its result (sent, or returned to ready), carries as a born or a life the born of a
joined prediction (§7.7 **Joined predictions**), or touches, by a delta, a guard or a prediction, a
record that an earlier held-back entry touches. Every other ready entry is numbered past held and
held-back entries.

**Result batches.** A batch is one local transaction holding one result or several, the next in `n`
order, sized by §2.5's writer rule; a commit may take the writer between two batches. A reader
between batches sees every result up to some `n` recorded and none after it. A process death between
batches keeps the batches recorded and loses the rest: their entries stay `sent`, `ackThrough` has
not moved, and the next push resends them. The server answers them from its stored results (§6.2
step 4), or `replica-forked` for an entry an earlier batch's `clock-skew` recovery rewrote, which
re-identifies with nothing lost (§7.7). A product's push-result hook that throws (`onPushResult`, or
`rewriteDeviceValue`, `renameDeviceKey` or `mergeDeviceRow` in the write map, §7.7 step 1), or whose answer the engine
cannot apply (a key the product declares no row for), rolls back its batch the same way: the batches before
it stay recorded, its entries stay `sent`, and the push goes again after a backoff, which the server
answers from its stored results. The engine reports the failure under its own static operation, never as
a transport failure, so a broken hook shows as itself. The Swift engine's hooks cannot throw; an answer it cannot apply
fails the batch as malformed, reported as an unexpected admission.

An opted result applies global-ID remaps first, then stores scope-qualified `acceptedEffects` and
projection watermarks in one receipt-application step within its ACK transaction, before settlement
or garbage collection. In that step the journal retains a source entry's receipt, and a terminal
refusal its refusal, and each preimage a later act read over the entry's write moves to the row the
receipt shows it left (§7.3 Undo of an act, Capture). A null scope seq immediately covers its uncreated target. Receipt-only
markers are covered by the same rule as predicted ones.

A null `serverEpoch` takes the answer's epoch in the first batch, so no entry is ever acked while
`serverEpoch` is null. Were it taken later, a death before the take would leave entries acked in an
epoch the replica never held. A null `serverEpoch` takes any answer's epoch silently, with no epoch
change (§7.5 step 1), so after a restore those entries would neither resolve (their `resultEpoch` is
not `serverEpoch`) nor return to `ready`.

### §7.5 Puller, reset and epoch change

The puller runs on start, foreground, reconnect, a live gap, a subscribe (§7.9), a re-pull of a
scope in doubt (§7.9), a re-authentication that clears `authPaused` (§8.2), a sign-in, a sign-out or
a re-identify of the active replica (§7.12), and every `PULL_FALLBACK_MS` in the foreground (§7.9
**Timers**). Each run pulls the scopes of its trigger, each until `more = false`: a live gap its
scope, a subscribe its resolved scopes (§7.9), a re-pull its scope, and every other trigger every
subscribed scope, those in doubt included. A scope with a pull in flight is not pulled again by a
trigger; the trigger marks it, and the answer's handling pulls it once more if it is marked or
`more`. A request names at most `PULL_MAX_SCOPES` scopes; a run over more sends several, and a run
left with no scope to pull (every one waiting for its governing record's create, §7.9) sends none. A replica at
`HELLO_COMPOSITION_SCHEMA` or above says hello first: after an engine start it pulls only once a `200` hello has
named its composition, and while a stop holds it sends only hello, on start, foreground and reconnect (§2.4
Product rails).
Each run first reconciles the subscription set (§7.9). A pull answered `401`, or served as another
principal (§9.1), sets `authPaused` and applies nothing (§9.6).

**Live socket.** A replica that pulls keeps one live socket, which follows (`sub`) the scopes it
pulls as §7.9 states. An open that fails, and a socket that ends or fails (the server or the network
closes it, or a `ping` goes unanswered for `LIVE_PONG_MS`), count as a reconnect: the puller runs at
once. The client sends `ping` after `LIVE_PING_MS` with no frame or `pong` received. A close the
client makes (leaving the foreground, going offline, a sign-in, a sign-out or a re-identify) pulls
nothing and raises no `k`, though the sign-in, sign-out or re-identify runs the puller itself
(§7.12); while the socket is still wanted (a re-identify, a completed sign-in), the next one opens at
once. Opening again after a reconnect backs off as the sender does (§7.4), with its own `k` and the
30 s ceiling: `k` rises with every failed open or ended socket, and resets once a socket has stayed
open 30 s. None of the sender's kicks cuts that wait short, and neither does the pull a reconnect
runs or a frame, so a server refusing the socket sees a handful of opens a minute, never one per
pull. A refused upgrade's `retryAfterMs` is not read, since a browser and URLSession cannot read the
upgrade's body; the pull the failed open runs hears the server's wait. A socket that was not wanted
(the app away or offline, no account, a pause) opens at once when it is wanted again, keeping `k`.
The first open after a failed open or an ended socket (`k > 0`) pulls every subscribed scope once its
`sub` frames are sent, for what changed while no socket followed them. A `401` at the upgrade, where the
client can read it, sets `authPaused` too; a browser, which cannot, learns it from its next pull or
push. A frame served as another principal (§9.1) sets `authPaused`, applies nothing, and the client
closes the socket. A re-authentication that clears `authPaused` opens the socket again at once, with
`k := 0`. The server's `426 upgrade-required` from any request stops sync until the app is upgraded
(§9.6), on every tab (§7.8). The Swift and Kotlin engines read that cause from the body
(`HTTPFailure.requiresUpgrade`, `SyncResponse.requiresUpgrade`): a bare `426`, a proxy's or a captive
portal's, is a failure like any other, and a `426` at the socket's upgrade proves nothing on its own: it
opens again after the backoff while the pull the failed open runs hears the server's verdict. The web
engine stops on any `426`.

1. Update the offset (§10.4) before observing any stamp. A null `serverEpoch` takes the response
   epoch, with no epoch change: a replica holds no acked entry while its `serverEpoch` is null (§7.4),
   so none is passed over. A response epoch ≠ a non-null `serverEpoch` triggers an **epoch change**
   first. In one transaction:
   1. `serverEpoch := epoch`.
   2. Every cursor becomes `null`, and every staging is dropped.
   3. Every `acked` entry with `resultEpoch ≠ epoch` returns to `ready` at its commit position.
      Steps 2 and 3 pass over what belongs to a product the registry does not declare (§7.4): its rows came from another
      server, whose epoch its cursor names.
   4. Re-identify (§7.11).

   A pull that gives the replica an epoch it did not hold, its first or a changed one, kicks the sender
   (§7.4), so an inverse slot that waited for an epoch (§7.3) and an entry the change returned to `ready`
   go without another trigger.

   The epoch change is never split (§2.5). Split, a process death between its parts could leave
   acked entries of the old epoch that no rule returns to ready or resolves (INV-3), or ready entries
   numbered under the old replica id. Its work grows with the replica's scopes and its acked and sent
   entries, never with its rows: a re-identify touches no row (§7.11), and a staging it drops is
   deleted afterwards (§2.5).

   The sender coordinates this transaction with changed-epoch success results before retrying
   (§7.4). Before requeueing an older command without `writeTargets`, recover a
   target only when its type has exactly one command reference and exactly one predicted record;
   retain that reference's id, the prediction's current id and born. Never guess between outputs.
   Replayed commands keep their predictions and resolved identities and apply their new write maps
   before dependent entries are numbered; a recreated record's new `born` propagates to those
   entries by §7.7 even without a prediction. An ambiguous legacy target is retained in a notice
   rather than guessed (§7.7). A dependent operation that cannot replay is retained in a
   refusal notice, including its folded dependents. Already-settled writes newer than the backup
   have no retained entry to replay and can be lost; a notice may describe a record that a forked
   store later re-creates.
2. **Pages.** A `reset`, `gone` or `not-found` page applies in one local transaction. A rows page
   applies in one local transaction, or in several, its *chunks*, sized by §2.5's writer rule: each
   chunk takes the next rows of the page, whole and in the page's order. A page's chunks apply one
   after another, with no other page or frame of the scope between them, and each first checks that
   the page is not stale, that its scope is in the subscription set and that its replica is still
   active (§7.12); a chunk that fails a check applies nothing, and neither does the rest of the page.
   A page in one transaction is its own first and last chunk. Whole pages after a page's last chunk MAY
   share its transaction within §2.5's writer rule; each makes these checks there, against the
   subscription set as the transaction read it, and one whose writes may move that set, or that leaves
   covered entries to settle, is the last its transaction applies.
   - **Stale page.** A page requested with a cursor other than the scope's stored cursor is dropped,
     and the scope is pulled again, so a cursor never moves backwards.
   - **Scope outside the set.** A page for a scope outside the subscription set (§7.9), whatever
     cursor it was requested with, applies nothing and pulls nothing again: a forgotten scope holds no
     cursor, so a page requested with `null` would otherwise pass the stale check and land rows and a
     cursor the next reconcile deletes. A stale page of such a scope is not pulled again either. A
     known scope is outside the set, one an earlier page of the same answer made known included (a
     dead governing row): its own `gone` page applies nothing, and the next reconcile forgets it.
   - **`reset`:** the cursor becomes `null`, and any staging is dropped.
   - **Boot rows** go to staging when the boot starts from a `null` cursor while confirmed rows
     exist, otherwise straight in; the first chunk of the page requested with the `null` cursor
     decides, and starts that staging afresh; a later boot page's chunks join it. A thin dead derived
     row adds a `SpentId` with the row's `born` and `seq`. On the last chunk of the page that ends the
     boot's scan (its cursor turns live):
     - staging replaces the scope's confirmed rows, and its digest replaces theirs;
     - `booted := true`;
     - the cursor it stores, live at `asOf`, covers the acked entries of the scope with
       `resultSeq ≤ asOf`, which settle (**Settling**, below).
   - **Live rows** replace confirmed rows by §3.4; a dead row deletes it, a dead derived row also
     adds a `SpentId` with its `born` and `seq`, and a dead row of a governing type records its
     `tree/<id>` and `self/overlay/<id>` as known `gone` (`KnownScope`).
   - **`gone` or `not-found`**, except two the client ignores, forgetting and recording nothing:
     - Any for a product scope. The server answers one only to a request served as anonymous, which
       the client has already handled as a `401` (§9.1), so no described path reaches this ignore
       for a bound replica: it is defence in depth, and stays. It hides no genuine end, since a
       product scope never dies: a deleted account's credential stops resolving (`401`); a product
       scope the server does not hold answers `reset` to a cursor past seq 0 and then an empty live
       page, so the client boots it empty (§6.7 step 2); and a product the registry drops is a
       version change (`426`, §2.4).
     - A `not-found` for a tree or overlay scope waiting for its governing record's create, or
       whose governing record is alive in `drawn` or in `stored`, a held delete's window included
       (§7.9).

     Otherwise, apply the following to the scope and, for a bound replica's tree, to its own overlay
     in the same transaction (§7.9):
     - delete the scope's confirmed rows, `SpentId` rows and cursor, record the scope as known with
       that kind, and unsubscribe;
     - acked entries of the scope resolve;
     - pending entries stay, and the server refuses them.
   - A subscribe and an alive governing row (§7.9) clear a `not-found` `KnownScope` record, and so does
     a reconcile once no product holds the tree open (§7.9); nothing clears a `gone` one.
   - Every change to the scope's confirmed rows changes `CursorRec.digest`, and every change to its
     staging changes the staging digest (§6.12), in the chunk that makes the change.
   - Every chunk observes the stamps of its rows and updates `admittedHigh`. The last chunk stores
     the cursor.
   - Every chunk before the last sets `CursorRec.behind`. The last sets it when the page's `more` is
     true, and clears it otherwise.
   - The last chunk settles the acked entries its cursor covers (**Settling**, below), and then runs
     the digest check (step 4).

   **Between chunks.** Only a page's last chunk does what its cursor decides: it stores the cursor,
   ends a boot (the swap and `booted`), settles the entries the cursor covers, and runs the digest
   check (step 4). So a reader between two chunks sees what it would see had the server ended the page
   at the last row applied, except that none of those has happened; no record is torn, since chunks
   take whole rows. A process death between chunks keeps the chunks committed and loses the rest, and
   the scope's next pull, under the unmoved cursor, asks for the page again:
   - Applying it again changes nothing the chunks got right: each row it brings has a `seq` at least
     that of the row a chunk applied, and replaces it (§3.4). The chunks' rows changed at seqs above
     the cursor, so the pull, continued to its head, brings each in its state there (INV-5), and the
     check at the head compares like with like (INV-15).
   - A boot from a `null` cursor whose chunks went straight in finds their rows, so it goes into
     staging, whose swap replaces them; one whose chunks went into staging starts it afresh.
   - No frame applies inline over the chunks' rows, whichever socket brings it: the scope is
     `behind` until a page brings its cursor to the head (step 3).

   A chunk fails its check only after a transaction outside the page moved the scope's cursor (an
   epoch change leaves it `null`), took the scope out of the subscription set, or changed the active
   replica. It leaves the same state as a death, with the process alive.

   A straight-in boot's chunks are visible before `booted`, in the page's `(seq, type, id)` order, so
   a record can arrive before one it references (a roadmap `edge` before its `node`). The pages of a
   multi-page boot show the same, at a coarser grain. A product that must not draw a partly booted
   scope waits for `firstPullComplete` (§7.9; the domain kit's ER-3).

   **Settling.** A scope's stored cursor *covers* an acked entry of the scope whose `resultEpoch` is
   `serverEpoch` and whose `resultSeq ≤ cleanSeq`:
   - live cursor: `cleanSeq = cursor.seq`, or `cursor.seq − 1` while the cursor carries a key;
   - booting, or no cursor: `cleanSeq = −∞`.

   For an opted entry, test each marker against its own scope cursor and shared `resultEpoch`.
   A joined projection (§7.7 **Joined predictions**) the cursor covers first rebases, in the same
   transaction, what later entries carry of it. Cover and deactivate that marker independently; retain the acked entry until every marker is
   covered. A terminal scope end covers only that scope's marker. Ordinary reset preserves coverage;
   epoch recovery deliberately clears it for replay. A covered target's text and serial predictions
   cannot overlay newer confirmed values while another target still waits. Retained acked entries
   are never resent in the same epoch.

   A covered entry resolves. The transaction that stores a cursor (a page's last chunk, a frame
   applied inline) settles the entries it covers: it resolves them all, or a first part in commit
   order and leaves the rest to *settling slices*, transactions of their own that follow it, sized by
   §2.5's writer rule. Slices resolve the rest in commit order, each only entries the scope's stored
   cursor covers when the slice runs: after a digest mismatch, a reset or an epoch change, a slice
   resolves nothing more. An `ok` whose `resultSeq` the stored cursor already covers resolves in its
   result's batch (§7.4): its own entry, and no other.
   - **Readers.** Between two slices, a reader sees the covered entries not yet resolved still
     pending, as before their cursor covered them: their deltas and predictions fold into `drawn` and
     `stored` (§7.6) over the newer confirmed rows. A lattice register reads the confirmed value, of
     which the entry's write is already part; a text field reads the newest pending text, which may
     be the entry's; a record the page deleted reads as the entry wrote it.
   - **Death.** A process death between slices keeps the resolutions committed, and the entries left
     stay `acked`, covered and pending. The next transaction that stores the scope's cursor settles
     them: the scope's next pull, which a launch makes, stores a cursor at least as far on. A result
     settles no entry but its own. A reconcile that finds the scope outside the set (§7.9), a `gone`
     or `not-found` applied to it, and a sign-out (§7.10) resolve them as they resolve every acked
     entry, and an epoch change returns them to `ready` as it returns every acked entry of another
     epoch.
   - **What a slice leaves alone.** A slice changes no row, digest, cursor, stamp or `behind`. The
     digest check (step 4) runs in the transaction that stores the cursor, and INV-15 speaks of that
     transaction, so neither depends on how far settling got.
3. **Live frames.** A frame applies in one local transaction, and its settling may go on in slices
   (step 2). A `change` frame is applied as a live page iff the cursor is live without a key, the
   scope is not `behind`, `epoch` matches, `seq = cursor.seq + 1`, and `rows` is present. Otherwise
   pull. A `gone` or `not-found` frame is handled as that page kind (step 2: applied, ignored, or
   outside the set). A scope `behind`
   may hold a row older than its state at the cursor's seq (changed below the cursor and again above
   it, so a page short of the head skipped it), or rows past the cursor (chunks a death cut short). A
   `change` frame, which may arrive late on any socket, would then check its digest against rows that
   are not the server's at its seq.
4. **Digest check.** When, after a page's last chunk or a frame is applied, the cursor is live,
   carries no key and its seq equals the page's or frame's `seq`, and no staging is pending, the
   client compares its digest with the received one, in that transaction. This covers a live page
   that reaches the head, a frame applied inline, and a boot whose `asOf` scan has ended and caught up
   to the head. On a mismatch:
   1. emit the telemetry event `sync-digest-mismatch`, with the scope kind and seq and no row
      content;
   2. reset the scope: the cursor becomes `null`, `mismatchReset := true`, and the next pull boots
      it into staging (step 2). The outbox is untouched.

   A matching check clears `mismatchReset`. When a check mismatches while `mismatchReset` is set,
   the client emits the event once more, clears `mismatchReset`, and stops checking that scope,
   recording the app version in `CursorRec.digestStop`; checks resume when the app version changes.
   A stopped scope is still pulled and followed like any other: only its check is skipped. So a
   replica whose every scope stopped, with nothing to push, still hears the server's
   `426 upgrade-required` from its next pull.

### §7.6 Views

```
pending(scope, withHeld) = active effects in scope from entries in {ready, sent, acked}
                          ∪ (withHeld ? {held} : {}), in commitOrder
drawn(t, id)  = fold(joinRecord, confirmed[t, id], [e.delta[t, id] ∪ e.predict[t, id] for e in pending(scope, true)])
stored(t, id) = the same fold over pending(scope, false)
text fields: the newest pending text replaces the confirmed text
visible(r) = singleton ∨ (life ? r.life = alive : visibleWhen (§2.4))
capCount(t) = |{ id : visible(stored(t, id)) }|
```

- `drawn` decides what is drawn.
- `stored` decides caps, guards and write positions (D-25's drop position), so a held delete still
  occupies its slot.
- A scoped entry contributes only its uncovered projection for this scope, plus ordinary `d` while
  its origin marker is uncovered. Once its receipt is applied, ordinary `d` draws each register the
  origin receipt versions at that accepted version, so a guard read after the ACK holds what the
  server stored. Stored all-scope effects remain available for dependencies, adoption, identity
  recovery and retained notices after a projection deactivates.
- Serial values start from confirmed rows; command predictions overlay their serial keys in commit
  order. Entries without serials preserve them, and `stored` excludes held predictions.
- Unknown fields, and rows of unknown types, are preserved and ignored: a row of an unknown type is
  never visible, and a record of a type with life is visible only while alive.
- A pending delta draws only the fields and texts its type declares: one it does not declare, which a write
  queued under another registry may hold, is never drawn, so it never meets the one a confirmed row keeps.
- Appendix A may add a product view rule (A.2).

**A product's notices.** A client reads one product's notices (D-17), observable and published again whenever a
notice is written, dismissed or folded into (§7.7): every notice whose scope is one of the product's (a product
scope, and for the product whose type governs trees, its tree and overlay scopes), whole, as copy and discard read
them, but a dismissed one. It reads no scope's rows, so a notice outlives its scope: a tree known gone (§7.5), whose
rows the device has forgotten and which nothing the device holds still names, keeps its `scope-dead` notice
readable. The JS reference reads it as `noticesOfProduct`, the browser engine as `observeNotices`, Swift as
`NoticesView` and Kotlin as `notices(product)`. A browser scope observation also carries the notices whose content
draws in its scope, projected to it (§7.7), dismissed ones marked. Stored notices come from older builds and other
devices. A notice decodes when each part is of its §9.1 wire type (scope refs, record ids, stamps, registers, lives,
text writes, a command's `name` and `args`, an integer `at`) and its scope is a scope of a product the registry
declares. One that does not decode (bytes that do not parse among them) hides only itself: every read and dismissal
passes over it, its id still carries its gesture (§2.5), nothing rewrites or deletes it, a sign-in moves it with the
anon replica's other notices as stored (§7.10), and the engine reports how many it holds, the count alone, as a
storage read that did not decode, once each time that count changes to a new non-zero value. An orphan whose origin
notice is gone or does not decode is refused as an entry of its own (§7.7 step 3), and the origin's stays as stored.

### §7.7 Refusal, rebase, recovery and maps

On `refused(code)` for entry `e`, in one local transaction (an orphan's refusal ends it without a
notice of its own, as step 3 states):

1. **Automatic recovery,** which writes no notice. `e` returns to `ready` at its commit position:
   - `clock-skew`:
     1. Update the offset.
     2. `hlc :=` the pair maximum of `(physNow(), 0)` and `admittedHigh`.
     3. Every later `sent` entry with `n` above the response's `lastN` returns to `ready`, and
        `nextN := lastN + 1` (the server never processed those numbers).
     4. Restamp `e`, and every held and ready entry, in commit order, by the restamp rule below.
        Predictions are not restamped.
     5. Every *unsourced* stamp of a held or ready entry takes the lesser of itself and the
        recovered clock's reading: step 2's pair with the recovering instance's actor. A stamp is
        unsourced when it is a born, or a life register the entry carries unchanged, that exceeds
        `admittedHigh` and that no held, ready or sent entry wrote, by a delta or a prediction, all
        as they stood before step 4. Its source is a command's prediction whose `ok` gave that
        register no stamp (the write map, below): no server checked it, and no restamp moves it.
        Lowered, it passes §6.1 step 2, and a carried life register out-stamps nothing it did not
        out-stamp before.
     6. `meta.hlc` and `hlcHigh` become `max(admittedHigh, the new stamps)`, shared by every tab.
   - `base-unknown`: every text delta of `e` switches to `base: {text: baseTexts[…]}`.
2. **Remove `e`.**
3. **Fold dependents.** A *dependent* is a delta or command of a later entry that touches, or whose
   ordinary references (D-10) name, a record created in `e` (by a delta or by `predict`), that carries
   unchanged a life register `e` wrote (a keyed put or a command's prediction, §7.1 step 4), or that
   targets a scope whose governing record `e` creates. A reference names `(scope, t, id)` in the scope
   it declares (§2.4 References): a step `treeFrom` its tree argument names a record of that tree, and
   the same id in another tree is another record. A proposed creation names none. Folding is
   transitive: a record a dependent creates, and a life register it writes, make their own dependents,
   the rest of the dependent's own entry among them. A guard makes nothing dependent, so a fold keeps a
   guard on a record `e` creates in an entry with no dependent delta on that record. After this refusal
   the server refuses that entry `stale` (§6.1 step 7), the register it names never having been
   written. A guard on a register of a record a held entry creates names no stamp, unless a held-back
   entry wrote that register first: guards read `stored` (§7.1 step 6), which holds held-back entries
   and no held ones. After an undo or a retire (§7.3) the guard holds in the first case, and in the
   second the fold empties that writer and the server refuses the guarding entry `stale`. A supersede
   removes such a guard (§7.1 step 4).
   - In a held or ready entry, the dependent deltas are removed, with the guards on their records,
     and a dependent command with its prediction. An entry left empty ends `refused`, in this
     notice.
   - A `sent` entry with a dependent part is an *orphan*: it is marked `orphanOf = e`. Its `ok`
     makes it `acked` like any `ok`, and does not withdraw its content from the notice; its refusal
     ends it `refused`, with no notice of its own. An orphan's whole content is a source: every
     record it creates and every life register it writes make their own dependents. They are held
     back (§7.4) until its result: on `ok` they are numbered as usual; on a refusal they fold by this
     step into `e`'s notice, and a sent one becomes an orphan of `e`.
   - An orphan whose origin notice the replica no longer holds, or holds in a shape that does not decode
     (§7.6), is refused as an entry of its own, by these steps: it loses `orphanOf`, its held-back
     dependents fold into it, and step 4 writes its notice under its own code (the server's, or
     `too-large` when it outgrew a request). No read reaches its content in that origin, so its own
     notice is where the person finds it, and no push, pull or commit fails for want of the origin.
     The code is the orphan's because a notice that does not decode is never read, in part or whole,
     and a gone one has nothing to read. A gone origin is reported once per orphan, as a technical
     failure with no content (the surfaces' observability docs name it), since no notice an orphan
     names is ever deleted; one that does not decode is already counted by the reads (§7.6). The
     undecodable origin keeps the orphan's content as stored, so a build that can read it shows that
     work twice: shown twice is accepted over lost.
4. **Notice.** Write the notice `notice:<localId of e>` with `e`'s content, and in `dependents` each
   dependent entry's removed or orphaned content (INV-3), each naming in `scope` the scope its entry was
   committed in. A notice's content is a snapshot: no later recovery, restamp or write map changes it.
5. **Redraw.** Recompute the touched views. This is the whole rebase; clients re-execute no
   business logic.

**Write map.** An `ok` result's write map applies in the result's batch (§7.4). Let `s` be the
command entry's stamp, which every register it predicted carries. Steps 0–2 run for each map
entry `w`, then step 3 once for the map. The `target-merged` refusals of every entry are read first,
from the queue as it stood. The renames of steps 0 and 1 are then one logical map, applied to each
entry at once through its compiled leaves (§2.4 References): no mapping feeds another. A mapping of a
global type renames its id in every scope; a mapping of a scope-local type renames it only in the
command's scope, keyed by that scope as the map's governor mappings leave it, so an overlay's key
names the record of its own tree and the same id in a sibling tree stays. Each entry takes two passes,
each reading every leaf before writing one: the global leaves and governed ScopeRefs, then the
scope-local leaves resolved again, so a `treeFrom` scope follows its renamed tree. The entry's
`baseTexts` keys follow their records, so a `base-unknown` recovery finds the text a renamed record's
write was edited from. A creation leaf moves only with its own command's retained target.
0. The stable source is `(w.t, w.from ?? w.id)`. If `writeTargets` already records this source,
   first move its previous resolved id to `w.id` in the command's prediction and its later held or
   ready dependents, including deletes, references, key parts and guards, and in device rows through
   the product hook. This follows the same logical record through replay; it is not an initial join
   and does not refuse `target-merged`.
   A later retained command that resolved its own source to this same target must also move that
   source argument to `w.id`, using its retained source-to-target mapping. Its next replay then
   addresses the recovered record instead of recreating another alias. Do this even when the
   resolved id did not change; the server may have restored the record without that later command's
   receipt. Update the later command's retained source together with its argument.
   Its old born follows `w.born`, including a dependent of a command with no prediction. An older
   command whose target cannot be recovered unambiguously retains affected work in a notice rather
   than silently acknowledging a delete of the wrong target. Record or update the source's current
   id and born atomically with the result; preserve sources absent from this map, including an empty
   map. A rewrite of a queued command's references also rewrites the corresponding retained source
   and resolved ids, so a preceding command's mapping cannot detach this provenance.
1. If this source had no retained target, apply its initial join: `w.from` is present only when the
   resolved id differs from the id the command was called with,
   which means the record existed before the command (a join). It is replaced by `w.id` in every
   held and ready entry (delta ids and every reference to the record), in `predict`, and
   in device rows of the command's product and in the rows its acts and cancellations journal, through the product's
   device hooks, which each client takes once (`DeviceHooks` on Swift and Kotlin; the reference and web engine's in the
   write's context). First `rewriteDeviceValue(product, key, value, type, from, to)` answers each row's value with the
   id renamed. Then `renameDeviceKey(product, key, type, from, to)` answers the key each row is kept under: its own key
   keeps it, another moves it there, none (null) drops it. Rows move in the order of their old keys. A row that moves
   onto a key a row holds, whether that row stood there or moved there first, is merged into it by
   `mergeDeviceRow(product, key, kept, moved)`, which answers the row the two become and by default keeps the one there.
   A row dropped or merged takes its journaled rows with it, and every other journaled row follows its key. A key that
   matches none of the product's device rows is the hook's own bug: the result's batch rolls back as for a hook that
   throws. Gym moves the rows a device keeps for its open workout to the session a start joined; roadmap moves its
   landing note to the subtree a `roadmap.createSubtree` joined, joining it to a note already there, and drops its row
   saying it made the minted one. The exception is an entry whose delta
   deletes `(w.t, w.from)`:
   it is not rewritten, and is refused `target-merged` by steps 2–4 above.
2. The command's own `predict` is restamped by the restamp rule, with `n` given by the map:
   `w.f[f]` for each field, and `w.born` for the life of a record it created or resolved to. Later
   borns and guards naming the stamps its predicted registers carry follow. A predicted register
   the map gives no stamp keeps its predicted one: the command wrote nothing for it, as a replay by
   receipt of a record that is gone writes nothing (A.2). A later entry that carries it as a born or
   a life is lowered by step 1.5 if the server refuses it `clock-skew`. The predict stays drawn
   until its entry resolves, once the cursor covers `resultSeq` (§7.5 step 2).
3. The client observes every stamp in the map and raises `admittedHigh` to them. Then it restamps,
   by the restamp rule with fresh ticks, the registers the map names (a field in `w.f`, or the life
   of a `w` with `born`) in every held or ready entry that writes them. A later local write
   therefore follows the command it came after (INV-1).

For scoped entries, every record and slot mapping is keyed by `(scope, t, id, slot)`. Apply global-ID
remaps, including governed ScopeRefs, before scoped accepted slot versions. Observe all accepted
stamps and reclock later queued owned writes; numbered immutable intents are never rewritten by a
scoped ACK. A predicted register moves to its accepted version. Where an accepted version differs
from the stamp the command wrote (a consequence rewrote an ordinary register) or from the previous
receipt's (a replay), later queued guards, borns and carried lives holding the old stamp follow it,
for ordinary `d` and predictions alike. Repeated singleton IDs in two trees never share a slot map.
The stored effects drive record, reference, born, life and governor dependencies, including a target
update with no life register. Held-back numbering, refusal folding and unsourced-clock recovery use
these scoped keys. Target read projections expose that scope's pending records, Undo offers and
failed deltas. Command read lists remain owned by the origin. A projected notice preserves its
identity and origin, while the durable notice retains all scoped content for global copy and
discard; origin command arguments never infer a target singleton's failed record.

No entry is `sent` behind a command (§7.4), so every queued reference, born and guard is rewritable.

**Joined predictions.** When an `ok`'s write map joins a governing record to another (a retained
target of a governing type whose `id` differs from its `from`), the queued work in the scopes it
governs follows into the joined record's scopes by the steps above. The records the command
predicted creating in those scopes (a subtree's genesis kinds) are not created by the server, and
the receipt stamps none of them, so their predicted borns name no incarnation the server holds.
While the command is acked and that projection uncovered, every held or ready entry that carries
such a born, as a `born` or a life, is held back (§7.4), and so are the entries that depend on it,
the marks of its steps among them. When the scope's cursor covers the projection (§7.5 step 2), in
the transaction that covers it, a push result's included when the device pulled the scope first,
each such record takes, in the entries after the command that carry its predicted born, the born
the scope gives it: its confirmed row's, alive, or its spent id's, dead (the write then meets
`record-dead`, as any write to a record deleted elsewhere). With neither, the first carrying delta
becomes the record's create at its entry's stamp, the predicted values under its own, and the
later ones carry that born. Nothing else ends the wait than what ends the projection or the
command's acknowledgement: the scope covered; the scope known gone or no longer observed (§7.9),
which releases the entries unchanged, and a server refusal then keeps them in a notice; the scope's
pulls failing for `JOINED_PULL_FAULT_MS` while the server answers, which releases them the same way; a sign-out,
whose finish resolves acked entries (§7.10); an epoch change, which returns the command to replay
(§7.4), after which a join waits again for the new answer's projection. An unreadable receipt
(§7.4) leaves the projection for the next pull of its scope to cover. No projection is covered
without its rebase. A held-back command still stops numbering (§7.4), so while one waits on a joined
scope the entries after it wait too: the wait lasts until a pull of that scope reaches its head, on
the connection the push uses, or until one of the ends above. The puller bounds it. A scope that holds
joined predictions is pulled in a request of its own, taking turns with the batch of the other scopes,
so a failure of its pull is its own: a batch's failure may be any scope's, and the server answers a
whole request `503` when one scope throws or its workers are busy. Only such a pull answered `5xx`
extends the scope's run of failures; a `4xx` (a `429` and a `409` among them) is no fault of the scope,
and a pull with no answer neither extends nor ends the run. A page of the scope ends the run, and so
does a gap of `JOINED_PULL_GAP_MS` with no such failure (the pull backoff's ceiling and a margin), so
a blip before the device sleeps and one failure after it count for nothing. A failure that finds the
run `JOINED_PULL_FAULT_MS` old, on the engine instance's monotonic clock, releases the scope only if
some hello, push or pull was answered `200` since the run began: the server is up and failing that
scope, not down, and an outage releases nothing. The release is one transaction: each projection into
the scope that holds joined predictions is covered unchanged, as an unobserved scope's is, and the
command resolves once every projection is. Gym and journal entries queued behind it then go, and the
carried entries meet the server's refusal and stay in a notice, never dropped. A release that commits
ends the run and reports one technical failure under its own static operation (the surfaces'
observability docs name it), with no content; one that does not commit keeps the run, so the next
failure tries again. The runs live in memory and are cleared with the doubts (§7.9) at a sign-in, a
sign-out or a re-identify of the active replica; a new process starts them afresh, so a process that
restarts more often than the bound never releases. A time, not a count: the puller runs at every
failed socket open, so a short outage fails many pulls within seconds. A carried create whose derived id
the joined scope already holds under another born is refused `id-taken` with its notice, as in any
one scope.

**Restamp rule.** Used by `clock-skew` recovery and by the write map (steps 2 and 3). It moves only
registers an entry wrote, which carry a stamp at or after the entry's `stamp`. A register an entry
carries unchanged (a keyed put's drawn life, §7.1 step 4) moves only with its source, or, unsourced,
by recovery's lowering (step 1.5). The registers
each entry wrote are determined for every entry before any register moves in a pass. Each restamped
entry takes one new stamp `n`: a fresh tick of the recovering instance's clock, in commit order, or
the stamp a write map gives. In `clock-skew` recovery `n` becomes the entry's `stamp`; a write-map
restamp leaves the entry's `stamp` unchanged. A register belongs to the scope its delta writes: an
opted entry's projection is its own scope's, and steps 2–4 look in that scope, whatever the entry's
origin. For each register that moves from `o` to `n`:
1. the register takes `n`;
2. if it is a create's life, the entry's `born` also becomes `n`, and every later held, ready or
   sent delta on the same `(t, id)` carrying `born = o` takes `n`;
3. every later held, ready or sent delta on the same `(t, id)` carrying that life register
   unchanged at `o` takes `n`;
4. every later held, ready or sent guard on that register naming `o` takes `n`.

A later `sent` entry so recovers from its own `clock-skew` refusal with borns and guards that match.
A process death between two result batches of one response can leave such an entry rewritten
before its own result is recorded; its resend then carries another digest, the server answers
`replica-forked`, and the replica re-identifies (§7.11), with nothing lost.

### §7.8 Multi-tab (web)

- The leader holds `navigator.locks` lock `wm-sync@<store>:<replica>` and runs the sender, the
  puller and the live socket. `<store>` is the IndexedDB version of the device store (§2.5).
- A tab requests the lock when it becomes visible. A hidden tab releases it once a peer announces
  it is visible.
- Tabs post `hello {visible}`, `visible`, `hidden`, `bye`, `changed(scope, ids)`, `upgrade` and
  `activeReplicaChanged(previous, replica)` on `BroadcastChannel('wm-sync@<store>:<replica>')`, and a tab
  answers a peer's `hello` with its own. A tab posts `scopes(open)`, the trees it holds open, none among them, on every
  open and close of one and in answer to a peer's `hello` or `visible`; the leader reconciles its set and pulls every scope on each,
  so a tab that starts beside an idle leader is answered with a pull asked after its start (§7.9). A tab that knows no other live tab is the last tab. A tab
  that receives a `426` posts `upgrade`, and every tab then stops sync until the app is upgraded
  (§7.5). A tab whose transaction changes `activeReplica()` posts `activeReplicaChanged` on the
  channel of the replica it replaced, and every tab delivers the event (§7.12). The leader posts
  `pulled(binding, scopes, asked)` once a pull asked at `asked` has brought `scopes` to their head, after the writes that
  stored it; a tab reads the store again before it counts them (§7.9). A tab compares
  `activeReplica()` with its channel's id on every `hello`, `visible` and lock acquisition, and
  rekeys its channel and lock.
- Every tab holds the lock `wm-tab@<store>` in shared mode while it lives. A tab that finds it unheld
  (`navigator.locks.query()`) when it starts is the first tab.
- **Store names.** A store of a composition's own rails (§2.4 Product rails) carries its name after a slash in its
  database, lock and channel names (`wm-sync/<rails>`, `wm-tab/<rails>@<store>`, `wm-sync/<rails>@<store>:<replica>`),
  and the shared store keeps the names above.
- **Store versions.** Every lock and channel name carries the device store's IndexedDB version, and
  the registry version keys none: two bundles of one store version share the store, so they share one
  leader. Raising the store version shuts out every older bundle. The upgrade closes an older tab's
  connection, and an older bundle's open fails, so two versions never hold the store open together. A
  tab under an older version's names therefore holds no lock a current tab waits on. No current tab
  counts it as a peer or hears it. A leader pulls only its own registry's scopes, so a bundle whose
  registry adds a product raises the store version. An older bundle whose open fails changes nothing
  in the store and tells the person that the device's saved work could not open and to reload.
  The store is at version 4: control records, and cached rows keyed `[generation, id]` with one index,
  `type` (the web sync README lists each version's layout).
- A tab whose connection an upgrade closes (`versionchange`) can keep nothing more. It releases its
  locks and its channel at once, and stops sync as a `426` does (§7.5). It reloads only when that
  loses nothing on its screen: the person has given no input (a key, a pointer, a touch or a wheel)
  since the tab's last commit, no write has failed since the close, no text field holds the focus
  and no dialog is open; it then waits until the page is hidden or has had no input for 3 s. Until
  then it shows the update prompt, which says that work saved before the update stays and that
  anything typed since will not save. Once input or a failed write stands, the prompt stands until
  the person reloads.
  A bundle released before these names (store version 2) keeps its unversioned locks and its
  channel until its page closes, reading and writing nothing.
- Every tab reads views from its device store and commits through §7.1. Each publication of a tab's views, at open
  and after every change to the store, its own or a peer's, reads every scope of the active replica whole,
  whether or not anything in the tab observes it, so a read of a scope answers the rows the device stored for
  it: a scope a peer changed is read again, and one a peer brought to the device after the tab opened is read
  the first time. No read answers a scope whose stored rows the tab has not read. What is whole is the answer:
  a tab holding a scope's rows from its last publication may take only the rows the store wrote since, so a
  publication costs what its change wrote, not what the scope holds. A publication after the tab's own write answers
  what that write committed from what the tab holds, and reads the store only for a scope whose rows it does not
  hold whole; one after a peer's change reads the store.

#### Downgrades

A native build can run over a store a newer build wrote, as a build rolled back on TestFlight does.

- The record that a product was carried (§7.13) is kept in both stores, apart from every record an older build writes
  whole: such a build over the shared store neither reads it nor removes it.
- A record that never leaves the device is read from the store by every native engine with unknown keys ignored, so an
  older build reads what a newer build wrote as it would without the keys it does not know. These are the journal's
  records (§7.3 Undo of an act: a reversible act and its source entries, preimages, attempts, written values and device
  rows; an inverse request and its slots; a cancellation receipt and its entries), an opted entry's projections, and the
  replica's clock reading and offset samples. The Swift engine's corpus runner and test harness read the same records strictly.
- A newer build adds to such a record only a key an older build may ignore. A key that changes what the record means is
  never added beside the keys it has: the record's `version` rises instead, and an older build refuses that version. A
  projection, a clock reading and an offset sample carry no version, so they only ever gain keys an older build can
  ignore.
- A shape such a record carries that the engine API or the wire also carries (a target, a record address, an Undo
  recipe, a slot or its version, a delta, a receipt) is read as the wire reads it.
- Wire records stay strict: a scoped receipt (§7.4) carrying a key its version does not name is refused.
- `JournalTests` holds the rule on Swift and on Kotlin: a journaled act and a cancellation receipt carrying an unknown
  key decode as they do without it, one of another version is refused, and a scoped receipt carrying an unknown key is
  refused. The golden corpus holds no vector for it.
- The schema too: an older build opens a store a newer build migrated, since GRDB passes over a migration it does not
  know, and reads and writes the tables it knows. So a newer Swift schema keeps every table an older released one
  reads, and takes in at each open what an older build wrote there. The Swift store's v7 keeps acts apart from their
  preimages (`reversible_act`, `act_preimage`) and the records an entry's guards name (`outbox_guard`); `journal_act`,
  which v6 reads and writes, stays and holds nothing v7 wrote. A build of v6 over it reads no act a newer build
  journaled, so its Undo of such an act is unavailable, never a restore from an act it misreads; the acts it journals
  itself go to `journal_act` whole, and the entries it writes, which hold no guard rows, are marked by triggers on the
  outbox, whose marks outlive the entries. Every build writes an entry by an upsert, and SQLite runs a trigger's insert
  under the upsert's conflict policy, so since v8 a trigger marks an entry only while it holds no mark: such a build
  writes an entry again, as its numbering and its ACK do, without meeting the mark its first write left. The next
  open of v7 or later, in one transaction after its migrations, first marks
  unavailable each source of an act of v7 that such a build answered or removed with no attempt in its replica's
  epoch, since v6 records none for an act it cannot read, so that act's Undo skips the target `history-changed` and
  restores nothing it cannot prove (§7.3); then it splits each act v6 journaled into its head and preimages, writes
  each marked entry's guard rows, and reads every replica's journal flag again, which v6 computes without
  `reversible_act`. A record that open cannot decode is left as it stands and counted, the rest is taken in, the
  store opens, and the engine reports the count (`storage_read`, `decode`). A build of v6 is played by its own entry
  statements (`BuildOfV6`). `MigrationTests` holds a store of v7 opening at v8 and a build of v6 writing an entry twice
  over it, and the round trip where v6 does not push: every act, preimage and guard reads whole, and each act's Undo answers as on a phone that never
  left v7; `DowngradeTests` holds the one where v6 pushes and pulls the act's source: its Undo settles with that target
  skipped, where a phone that never left v7 restores it. Kotlin's store keeps an act as one record, and changes no
  schema here.

### §7.9 Subscriptions

A bound replica subscribes the product scopes of the products its surface carries (the registry's
`surfaces`), and no scope of another product. A build may carry fewer products than its surface lists:
it names the products it carries (Swift `EngineConfig.carried`, Kotlin `products`), and subscribes only
those. It also subscribes the tree and overlay scopes its
product binding lists (A.1): the set holds a tree and its overlay per governing record alive in
`drawn` or in `stored`, so a held create's tree is in it, and so is a tree inside its governing
record's delete window, so an undo finds its rows. The engine also exposes `subscribe(scope)` and
`unsubscribe(scope)`, which a product calls when it opens and closes a tree. An explicit `tree/<T>`
subscription on a bound replica adds both the tree and that replica's own `self/overlay/<T>`, even
when another account owns the readable tree. It never adds the owner's overlay. An anonymous
replica adds only the tree. The same resolved set drives pulls, live subscriptions, readers'
`firstPullComplete`, peers and account changes; a tree subscribe schedules both bound scopes' first
pulls. Web accepts only tree scopes at this public entry, and counts them per tab: each `subscribe` of a
tree adds a holder and each `unsubscribe` removes one, so a tree that two products, or two readings of
one product, hold open stays in the set, pulled and followed, until the last of them lets it go; an
`unsubscribe` with no holder left changes nothing. A tree's holders share one opening, which ends with
its last holder: where every holder leaves before a `subscribe` of the tree resolves, the tree stays out
of the set, neither pulled nor followed, until the next `subscribe`. Native clients hold one entry per
explicitly subscribed scope, which one `unsubscribe` releases, and also retain their explicit overlay
subscription entry.

The last explicit tree release (across web tabs) releases its paired overlay too, unless the tree's
alive governing record or a separate explicit native overlay subscription still supplies it. A tree
access denial differs from a voluntary release: an applied `gone` or `not-found` for a bound
replica's tree atomically forgets and records that end for its own overlay as well, even if the
overlay was explicitly opened. A prior `gone` remains final. Both scopes' acknowledged entries
resolve; unconfirmed work remains under the ordinary scope-end rules (§7.5). Ignored ends change
neither scope.

A tree subscribe deletes `not-found` `KnownScope` records for the tree and, on a bound replica,
its own overlay; neither has a cursor, so each first pull boots it. A `gone` record stays, since a
scope's death is final (INV-13): a subscribe to a gone tree answers `gone`, clears neither record,
and pulls nothing. An alive row of the governing type, arriving in any page or frame,
deletes a `not-found` record of its `tree/<id>` and `self/overlay/<id>` alike: the tree the record
denies exists, so the answer that wrote it is stale (a restore, then a create re-sent after it). The
scopes rejoin the subscription set, so the next puller run pulls them (§7.5). An `anon` replica
pulls only readable trees it opens. Every scope a replica pulls is held in full: a boot sends every
alive row (§6.7).

Reconciling the set (below) first deletes the `not-found` records of every tree that no product holds
open (`subscribe`; on web, in any tab) and no entry writes, either of them in the tree or its overlay. A
`not-found` is all a tree the person may not read leaves (§6.7), and once the tree is closed nothing
needs its id on the device: opened again, it is pulled again and answered as before. A `gone` stays,
since only a tree's owner hears one (§6.7) and it refuses a write into the account's own dead tree
(§7.1 step 2).

Uncovered scoped prediction and receipt-only targets join a bound replica's subscription set, so the
puller proactively obtains their watermarks even when no product screen has opened them.

A tree or overlay scope whose governing record's create is still in the outbox, held, ready or sent
(by a delta or a prediction), stays in the subscription set but is neither pulled nor subscribed
(`sub`) on the live socket: the server holds no such scope yet. Both start once that entry has its
result, the `sub` of a scope in doubt once that pull has brought rows (below). A `not-found` page or
frame is ignored, and writes no `KnownScope`, for such a scope and for any tree or overlay scope whose governing record the replica holds alive, in `drawn` or in `stored`
(§7.6): its create acked but not yet confirmed, the record confirmed, or a held delete of it
waiting, which leaves it alive in `stored` only. Such an answer is stale: the server wrote it before
it held the scope, as when a pull that left before the create was committed, or a `sub` answered
before it, lands after the create's `ok`. A `gone` needs no exception, since a tree that exists only
in the outbox cannot have died.

**Following.** While the live socket is open it *follows* the scopes it has sent `sub` for, less
those it has sent `unsub` for and those a `gone` or `not-found` frame named, applied or ignored: the
server keeps no subscription for them (§6.8). A socket that opens follows none. The socket keeps
this set in step with the subscription set: it sends `sub` for each scope of the subscription set it
does not follow, unless the scope waits for its governing record's create (above) or is in doubt
(below), and `unsub` for each scope it follows that left the subscription set.

**Doubt.** An ignored end, a `gone` or `not-found` page or frame that §7.5 step 2 ignores, puts its
scope *in doubt*, unless it is already. A rows page of the scope, applied, ends the doubt and drops its
scheduled re-pull. While a scope is in doubt:
- the socket does not `sub` it. A scope the doubt began with an ignored frame is so not followed until
  the doubt ends; one it began with an ignored page stays followed if it was;
- one re-pull of it is always scheduled or in flight. The doubt's start schedules the first, and a
  re-pull that ends with the scope still in doubt, answered by another ignored end or not answered
  within `REQUEST_TIMEOUT_MS` (a transport error), schedules the next. Each is scheduled `random(0, min(30 s, 1 s · 2^k))` after its cause, then
  `k += 1`, with the scope's own `k` (Appendix B's re-pull backoff). A re-pull pulls its scope alone.
  While the governing create is still in the outbox it waits for the create's result, which pulls
  the scope (above);
- the pulls of every other trigger (§7.5) take the scope as they take any subscribed scope, and leave
  its re-pull and its `k` as they are.

The scope's `k` returns to 0 once the scope has been followed, and not in doubt, for 30 s in one
unbroken *stretch*. A stretch begins at the later of the `sub` that began the current following and
the end of the scope's last doubt. It ends when the following ends (an `unsub`, the socket's close,
a `gone` or `not-found` frame as it arrives) or when a doubt starts. The reset is checked when a
stretch ends, however it ends, and again at the ignored end that starts a doubt, before its first
draw: a stretch that lasted 30 s or more returns `k` to 0. Stretches are measured on the monotonic
clock, as the puller's timers are; a device clock jump neither lengthens nor cuts one. So a stretch
of 30 s since the last doubt counts even when a close ended it before the next doubt; time in doubt
or unfollowed never counts. A scope that leaves the subscription set loses its doubt and its `k`, and
a sign-in, a sign-out or a re-identify of the active replica (§7.12) ends every doubt and returns
every `k` to 0, whether or not its id changed. Doubts and `k`s are not stored: a process starts with none. INV-16 bounds what they
cost.

**Timers.** The puller's timers, `PULL_FALLBACK_MS` and every scheduled re-pull, run only while the
app is in the foreground (§7.3 defines leaving). A re-pull whose time comes in the background is due:
a puller run in the background for another trigger takes it with its own scopes. Returning to the
foreground pulls every subscribed scope (§7.5). `k` keeps its value across the background.

Reconciling the subscription set unsubscribes each scope that left it, and resolves the acked
entries of every scope outside it. It leaves alone the scopes and entries of a product the registry does not declare
(§7.4). It runs at the start of every puller run (§7.5); a push result
resolves no entry of a scope outside the set. The engine exposes `firstPullComplete(scope)`:
`CursorRec.booted` for a scope the replica pulls, and true for a scope it does not pull (an `anon`
replica pulls no product scope). It also exposes `pulledSinceStart(scope)`: true once a pull asked
after this engine started has brought the scope to its head under the binding now active, on the web
the tab's own pull or one its leader posted as `pulled`. It begins empty at every start, a restore's
included, so it proves a copy current since the app or the page started, which `firstPullComplete`
and a clean checkpoint, both read from stored cursors, do not. On iOS a change of seat and every
call of `foreground()` begin it again too: the app's return to the foreground, whatever the
engine's foreground flag says (a process launched into the background holds it from birth), and
`GymModel.flush()`'s leave-and-return pair among them. A pull counts only if it was asked since the
last beginning, so one in flight across a sign-out and sign-in or a stay in the background counts
for nothing, and its scope is pulled again; iOS answers from memory, never reading the store. A page
whose digest check reset the cursor counts on the web, while iOS counts the scope only once the pull
it goes again with reaches the head. Observers hear of a scope the first time it gets there.

### §7.10 Replica lifecycle

A store leaves alone what belongs to a product its registry does not declare (§7.4). No sign-in, sign-out or Discard
below moves, counts, sends or deletes it, or asks about it: it stays in the replica it was written in until a carry
takes it (§7.13). A sign-in that would rebind an `anon` replica holding such work makes a new `bound(A)` replica
instead, and a Discard keeps a replica that still holds some, `dormant` and emptied of the declared products'. Otherwise a
sign-in between a failed carry and the next would give signed-out work to the account without asking.

**Sign-in as A** follows the lineage rule (D-27), per product. It runs after a hello served as A
(`as`, §9.1), which states the products in which A holds records (§9.2). An entry's product is its
origin scope's; a tree or overlay origin's product is its governing type's. One Add/Discard choice
owns the whole entry and every projection, including projections into another product. Its count
uses distinct `(scope, type, id)` across those effects; an entry is never split between product
choices. It first releases every held
entry into the durable queue (Undo does not survive sign-in), before the decisions. While it is
incomplete, `DeviceMeta.pendingSignIn` holds A.
- Entries of lineage A, a `dormant(A)` replica's included, are sent without asking.
- Entries and pending product device work of the `anon` replica are added to A without asking for
  each product in which A holds no records.
- For each product in which A holds records and the `anon` replica has entries or pending product
  device work, a **signed-out decision** is due: an explicit add or discard of that work, of every type, with no
  default and no "later". The engine exposes `anonCount(product)` per decision: the count, by type,
  of the distinct records `(scope, type, id)` its entries create or change. Pending device work is
  counted separately, one item per product-identified row. Kotlin's `anonDrawn(product)` is the same count of the
  records still drawn, for a question that names only what the person would see. A decision covers exactly the work it
  counted: the engine pins entry local ids and each pending device row's key and full value bytes.
  When the entries or device work differ at the answer (a commit, edit, undo or result in between), the decision is due again with the new
  count. How the decisions are presented is product canon. Until every due decision is made the
  sign-in is not complete: the
  `anon` replica stays active, no replica changes and nothing is sent. Leaving an incomplete
  sign-in changes nothing more; it resumes, with a new hello and every decision still due, at the
  next engine start. Cancelling it as A (the JS reference's `cancelSignIn(device, A)`; the browser
  engine's `cancelSignIn(A)`, which records the credential's deletion in the same transaction; Swift
  `SyncEngine.cancelSignIn(account: A)`, and `cancelSignIn()` for the pending account, store transaction
  `signInCancel`; Kotlin `Engine.cancelSignIn(A)`, and `SyncRuntime.abandonSignIn`, which runs the same
  `dropPendingSignIn(A)` in its own transaction for the attempt whose credential is still A's) clears `pendingSignIn` when it names A, leaves another account's as it was, and deletes A's
  credential: the `anon` replica stays active and nothing resumes. Once a sign-in completed, there is
  none to cancel, and a cancel refuses.
- **Adoption boundary:** entries of another account's lineage are never adopted. A `dormant(B)`
  replica stays dormant.

Then, in one local transaction:
1. **Discard.** For each decision answered discard, the entries it covers end `discarded`, deletes
   released at the start among them, and the product's device rows in the `anon` replica are
   deleted, with the journal's whole source entries of that product and their preimages, its
   cancellations' units and its inverse requests (§7.3 Undo of an act). An act or cancellation left with
   no entry of its own goes.
2. **Bind.** A `dormant(A)` replica becomes `bound(A)`, with every cursor `null`. Otherwise the
   `anon` replica, when entries or pending product device work remain, is rebound (`state := bound`, `account := A`).
   Otherwise a new `bound(A)` replica is created.
3. **Add.** When `bound(A)` is not the rebound `anon` replica and entries or pending product device
   work remain in the `anon` replica, they move, with its device rows, notices, journal, cancellations and
   inverse requests, into `bound(A)`, preserving local ids,
   gesture ids and stamps, after `bound(A)`'s own entries in their commit order. An act adopted so
   never read `bound(A)`'s own writes, which reach the server before its own: each adopted act, an inverse
   act among them, gives up every field target whose record `bound(A)` holds a write of, that is an entry
   of its outbox whose stored effects (§7.7) write the record, unsent or acknowledged and not yet pulled,
   or a receipt row of the record its journal keeps. Giving up a target removes it from the act's recipes
   (a recipe left with none goes), with its preimage and its written value, so an entry committed before an
   act's own in `bound(A)` is one its `drawn` read (§7.3 Undo of an act, Capture), and no walk passes over a
   write the act never read. A waiting inverse request withdraws its operation on such a target, with its
   projection, and counts it skipped `history-changed`; an Undo asked later plans nothing for it. A created
   record and a `command` recipe stay: the act's own receipts alone prove them. The `anon` replica
   is then deleted. Products merge writing-bearing device-row collisions without dropping either
   document; the destination's current draft stays current and incoming writing remains available
   for recovery. If a differing pending-work collision cannot be merged, the local transaction fails
   and retains the source replica and both documents. Other device-row collisions retain the
   destination value. Web and the JS reference accept an optional
   `adoptDeviceRows(product, incomingRows, keptRows)` hook returning the merged product rows, or
   `undefined` when the product is unhandled. Then the hook `entriesToRows` (§7.13), where the product gives it, runs over
   `bound(A)`: work queued before a sign-out with Keep may meet what other devices wrote since.
4. Every entry added to A, rebound or moved, takes lineage A, and `bound(A)` observes its stamps
   into `hlc` and `hlcHigh`. `authPaused := false`, and `pendingSignIn` is cleared.

**Other transitions:**
- **Sign-out of A** is a session that ends only by the person's finish or Cancel, even with nothing
  left to send:
  1. Every held entry is released into the durable queue (Undo does not survive sign-out), and the
     sender flushes the outbox for at most `SIGNOUT_FLUSH_MS`, then stops for this replica. A
     request still in flight is abandoned: results that arrive are recorded in the dormant replica,
     or dropped with a deleted one.
  2. The product's sign-out confirmation MUST state the count of ready and sent entries plus durable
     pending work held in product device rows, and offer
     Keep or Discard when any remain, and a plain confirm, which is Keep, when none do. The engine
     exposes the ready, sent and pending counts: a sent entry may already have landed. A product
     hook identifies its pending device-row keys; each such row counts as one additional work item.
     Keep covers every entry and device row, counted or not. A Discard covers exactly the work it
     counted: the engine pins entry local ids and pending device-row keys with their full-value JCS
     SHA-256 digests, and when they differ at the answer (a result or another edit), it asks again
     with the new count.
  3. The finish, in one local transaction. Acked entries resolve: the server holds them. On Keep:
     delete A's confirmed rows, `SpentId` rows, cursors, `KnownScope` rows and staging, preserve its
     durable product device rows, and set `state := dormant`; remaining entries and pending work
     resume on the next sign-in as A. On Discard:
     delete the replica with its device rows, and its entries end `discarded`. Discard removes them from this device; it
     cannot recall a sent entry the server may already have admitted.
  4. The `anon` replica, created if absent, becomes the active one, unpaused (§9.1), and A's
     credential is deleted.

  Cancel ends the session with A signed in: the sender resumes, and the released holds stay
  released. A sign-out is not durable: a process death before the finish leaves A signed in, as
  Cancel does, and nothing resumes it.
- **Credentials.** The engine keeps an account's credential only while the account is bound or its
  sign-in is pending (`pendingSignIn`). Engine start deletes every other stored credential, so a
  deletion a finished sign-out did not reach (a process death after its transaction) is retried
  there. In a browser, a reconnection retries it too, before the live socket opens again, and while a
  deletion is owed no live socket stays open (§9.1). A deletion that leaves no credential unpauses
  the active `anon` replica (§9.1): the session owner's port answers whether it did. A browser
  sign-in drops a deletion owed for an earlier session: the credential the browser holds is the one
  signing in.
- **Discard unsent** (explicit, for `dormant`): delete the replica. Its entries end `discarded`.
- **Account change:** signing in as another account while A is `authPaused` is a sign-out of A,
  then a sign-in.

The transaction that completes a sign-in also empties the `anon` replica it leaves beside the bound
one of every tree and overlay scope: their confirmed rows, `SpentId` rows, cursors, `KnownScope` rows
and staging. They are the readable trees a person opened signed out (§7.9), which nothing reconciles
while the replica is not active, so they would otherwise stay with whoever is at the device next.

The browser engine adds two reads for a product's sweep after a sign-out: `hasReplicaOf(account)`,
whether a bound or dormant replica of the account remains (a Discard deleted it), and
`anonymousRecords()`, the scopes the `anon` replica holds rows of or its entries write, and the
records `{scope, t, id}` those entries write: what stays with whoever is at the browser next.

### §7.11 Fork guard and re-identify

At engine start (iOS and Android), a `DeviceMeta.forkGuard` that differs from its backup-excluded
copy, or a missing copy, triggers **re-identify** of every replica in the local database, and a new
`forkGuard`. A local database with no `forkGuard` (a first launch) mints its first guard, kept in
both places, without re-identifying. A re-identify changes `ReplicaMeta.replica` and nothing keyed
by it: a store keys rows, entries, cursors, notices and device rows by a handle of the replica that a
re-identify leaves alone, and the id lives in `ReplicaMeta` alone. Its work grows with the replica's
`sent` entries, never with its rows. Re-identify, in one local transaction per replica:
1. Mint a new replica id. The re-identifying engine instance takes a new actor; other instances
   take one at their next launch (D-2).
2. `nextN := 1`, and `ackThrough := 0`.
3. Every `sent` entry returns to `ready`. The sender numbers them again in commit order, with new
   digests.

### §7.12 The active replica

One replica of the device is **active**: the one `commit` (§7.1), the views (§7.6), the sender
(§7.4), the puller and the live socket (§7.5) act on. It is the `bound` replica while an account is
signed in, and otherwise the `anon` replica, which stays active through an incomplete sign-in
(§7.10). A re-identify changes the active replica's id, not which replica is active. A page or frame
that arrives for a replica no longer active applies nothing; push results still in flight are
recorded in the replica that sent them (§7.10).

The engine exposes:
- `activeReplica()`: the active replica's id (D-3).
- The event `activeReplicaChanged(previous, replica)`: `activeReplica()` answers `replica` where it
  answered `previous`. It follows every transaction that changes that answer, and no other:
  - a re-identify of the active replica (§7.11): at engine start by the fork guard, after a push
    answered `replica-forked`, `replica-foreign` or `gap` (§7.4), and in an epoch change (§7.5
    step 1);
  - a completed sign-in (§7.10) whose `bound(A)` replica is a `dormant(A)` replica bound again, or a
    new replica. One that rebinds the `anon` replica keeps its id and fires none;
  - a finished sign-out (§7.10), which makes the `anon` replica active.

  A re-identify of a replica that is not active, such as a dormant one whose in-flight push is
  answered `replica-forked`, fires none.
- The id of the replica a commit writes to, given to its read-and-commit function (§7.1), so a
  record that names its writer, such as the gym Coach's `message.replica` (gym Coach §9.1), names it
  exactly.

The event is delivered after its transaction commits, once per change, in the order of the changes.
It is not durable: a change whose process dies before delivering it is announced by no later event,
so whoever holds an id reads `activeReplica()` again at engine start, or keeps a durable mark of
its own, such as the gym Coach's `runningTurn` device row (gym Coach §4.5). On web every tab delivers
it (§7.8).

Every engine exposes `activeBinding()`: an opaque value that changes whenever the active replica or the
account it is bound to changes, so a switch to another replica, a sign-in (the one that binds the anon
replica in place, whose id stands, included) and a sign-out each change it, and a re-identify does not. The
browser's is a string, null before the engine's first publication, read from the store, so it holds across
tabs. A native binding is good only to the engine instance that answered it, which it names: Swift's counts
each change of the store's active replica row or its account in that instance, since the store gives a
deleted replica's row to the next one; Kotlin's names an in-memory seat key per replica, which the instance
moves with a re-identified id, and the account. A commit made or an act planned under it lands
only while it stands (§7.1 Ordered local acts). In the browser, a pull's answer and its pages land only under the binding the pull was sent
under, and the answer only under the replica id it was sent under as well; a frame lands only under the
binding its live socket opened under, and a change of binding, another tab's included, closes that
socket and ends every doubt (§7.9), so the socket opens again under the new one. An answer or frame
these rules turn away applies nothing and pauses nothing, and the puller does not back off for it: it
pulls the answer's scopes again for the replica now active.

The Kotlin engine adds two reads of this state. `activeReplicaRebinds()` announces each completed sign-in
that rebinds the active `anon` replica, whose id stands and whose seat does not (gym Coach D-10), with the
event's delivery. `activeReplica()` answers from what the last durable transaction published, so no
transaction holds its caller up.

A sign-in, a sign-out or a re-identify of the active replica runs the puller (§7.5) and ends every
doubt (§7.9), whether or not its id changed.

### §7.13 Carrying a product to a store of its own

A product that moves to rails of its own (§2.4) leaves a device's **shared store** for its **own store**. The **carry**
takes the product's **share** of every replica of the shared store, the `anon` and `dormant` ones included: the confirmed
rows, `SpentId` rows and cursor of its scope, its entries, its notices and its device rows. The registry that declared the
product in the shared store says what is its. A product whose entries predict into another product's scopes, or that
keeps an undo journal (§7.3), is not carried so.

The carry runs at each engine start of a build whose shared composition no longer declares the product, before the own
store says anything. It needs no network. It is three transactions, in this order:

1. **Copy**, in the own store: its replicas become what the shared store holds of the product, with the shared store's
   active seat and its `pendingSignIn`, whatever an earlier run left there.
2. **Let go**, in the shared store: record that the product was carried, and drop its share. A `sent` entry among it first
   gives its `n` back, as §7.4 has it. A `dormant` replica left with nothing is deleted.
3. **Record**, in the own store: that the product was carried.

The product **lives in** its own store once either store holds that record. Until then its room reads and writes the
shared store through the registry that declared it, and its own store says no hello and takes no sign-in.

**A run that is cut short or fails** leaves the product where the records say it is, and the next start runs the carry
again. The other products sync meanwhile, and the shared store leaves the product's share alone (§7.4, §7.10). The room
draws the `anon` replica while it holds work of the product, whoever is signed in, and otherwise the active one. Work is an
entry, or a device row §7.10 counts as pending.

**A second run.** Once either store holds the record, step 1 **adds** instead: it takes what an older build, put back over
the shared store, wrote there since. Nothing in the own store is removed. Two records are needed for this: with the
shared store's alone, a shared store that was lost or made anew would have the next run replace a store in use. For each
replica of the shared store that holds anything of the product:
- it goes to the own store's `anon` replica, or to the replica of its account, made `dormant` where there is none;
- an entry or a notice that replica already holds, by its local id or its id, is passed over;
- the rest is added as a sign-in adds work (§7.10 step 3), its device rows merged by the same hook;
- in a `bound` replica, the confirmed rows of a scope take the place of the own store's when their cursor is whole and of
  the epoch the own store's replica holds, or that one holds none yet. The run before left the shared store none, so they
  are the later.

*Work an account took.* A sign-in between two runs gives an account what then still stands signed out in the other store.
The account keeps it, and the signed-out replica gives it up, whichever store that is in, so nobody signed out reads what
the account wrote in it since. An entry is known by its local id. A device row under a minted id is known by its key: the
hook `mintedRows(product, holding)` names each such row, with the local id of the entry that sends it or null, and that
entry goes with it.

**Signed-out work beside a signed-in seat**, as a sign-in between two runs may leave it, asks its own Add or Discard,
after a copy and after a second run alike: the `anon` replica becomes the active one, the account's waits `dormant`,
without the rows it pulled, and `pendingSignIn` names the account (§7.10). A second run moves no other seat: where an
older build signed in or out over the shared store, the app does the same in the own one.

A run that finds both records and none of the product in the shared store commits nothing.

**What a replica takes across.** Its share, `state` and `account`; `hlc`, `hlcHigh`, `admittedHigh`, its clock offsets
and reading; and as `serverEpoch` the epoch its cursor names, since the shared store may have met another epoch after a
failed run. Held entries are released first. It takes a new replica id, `nextN := 1` and `ackThrough := 0`, since the shared
store goes on using the old id, and every `sent` or `acked` entry returns to `ready` in its commit order: no answer of the
server it leaves holds at the one it goes to. Staging is not taken. A `dormant` replica takes no confirmed rows.

**The first pull.** The copied cursor was brought to its head by another server, so it does not count: `booted` is cleared,
and `firstPullComplete` (§7.9) is false until a pull under the own service's epoch is whole. The rows stay drawn meanwhile.
That service answers a new epoch, which the store meets as §7.5 has it.

**Entries into device rows.** Where sending an entry again could lose its writing, the product gives the hook
`entriesToRows(product, {entries, rows, confirmed, meeting})`. It returns the product's device rows and, by local id, what
is left of the intent of each entry it took from. The engine runs it over each `bound` or `dormant` replica at either kind
of run, over `bound(A)` at every sign-in (§7.10 step 3), and in a second run also over the replica of the own store that
late work goes to, with `meeting`, the late rows: the hook then takes only the entries whose writing meets one of them. An
entry left with neither a delta nor a command ends with no notice. One that keeps something stays at its commit position
without its prediction, `ready`. Journal's hook is A.3's.

`packages/api-contract/journal/sync/corpus/carry.json` plays the carry over two stores and a scripted server.

---

## §8 State machines

### §8.1 Intent

| From | Event | To |
|---|---|---|
| — | `commit` with hold / without hold | `held` / `ready` |
| — | `commit` over `PUSH_MAX_BYTES` / over a cap (§7.1 step 8) | not enqueued (a notice / none) |
| `held` | release (§7.3): `releaseAt` reached, leaving the app, engine start, sign-in or sign-out | `ready` |
| `held` | `undo` | `undone` |
| `held` | retired by a commit (§7.1 step 4): no command, and every delta removes a record the commit names | `undone` |
| `ready` | numbered | `sent` |
| `ready` | at numbering, its one-intent body over `PUSH_MAX_BYTES` (grown since commit, §7.4) | `refused` (`too-large`, a notice, or none for an orphan whose origin's notice decodes) |
| `held`, `ready` | anonymous gesture superseded (§7.1 step 4), or emptied by the silent fold of an undo, retire or supersede (§7.3), or a `ready` entry emptied by conformance as it is numbered (§7.4) | `undone` (no notice) |
| `held`, `ready` | folded as a dependent (§7.7) | `refused` (in the dependency's notice) |
| `ready` | an inverse slot materialized with nothing left to restore (§7.3 Undo of an act) | `resolved` (vacated, never numbered) |
| `held`, `ready` | a write map merges its delete target into an existing record (§7.7) | `refused` (`target-merged`, a notice, or none for an orphan whose origin's notice decodes) |
| `sent` | `ok` | `acked` |
| `sent` | `clock-skew`, `base-unknown` | `ready` (recovered, same position) |
| `sent` | another refusal; a 400 or 413 on a one-intent request (§7.4) | `refused` (a notice, or none for an orphan whose origin's notice decodes) |
| `sent` | transport error, 401, 503, `retry`; a 400 or 413 on a several-intent request (halved, §7.4) | `sent` |
| `sent` | re-identify (fork guard, `replica-forked`, `replica-foreign`, `gap`, epoch change) | `ready` |
| `sent`, unprocessed | an earlier entry's `clock-skew` recovery (§7.7 step 1); a 400 or 413 on a one-intent request at a lower `n` (§7.4) | `ready` (restamped after a skew) |
| `sent` | conformance empties it, or an earlier sent entry, as it is sent again (§7.4) | `ready`, its `n` given back; the emptied one then `undone` (no notice) |
| `acked` | its scope's stored cursor covers it (`cleanSeq ≥ resultSeq` in the same epoch; a boot's end at `asOf`), settled by the transaction that stores the cursor, a settling slice after it, or the `ok` itself (§7.5 step 2); scope `gone` or `not-found`; the scope leaves the subscription set (§7.9); sign-out (§7.10) | `resolved` |
| `acked` | epoch change, when `resultEpoch ≠ epoch` | `ready` |
| any non-terminal | discarded by the person (§7.10) | `discarded` |

### §8.2 Replica

| From | Event | To |
|---|---|---|
| — | first launch | `anon` |
| — | sign-in as A, no `dormant(A)` and no rebound `anon` replica | `bound(A)` (new) |
| `dormant(A)` | sign-in as A | `bound(A)` |
| `dormant(B)` | sign-in as A | `dormant(B)` |
| `anon`, entries left after discards (§7.10) | sign-in as A, no `dormant(A)` | `bound(A)` (rebound) |
| `anon`, entries left after discards | sign-in as A with a `dormant(A)` | deleted (entries moved to `bound(A)`) |
| `anon`, no entries left | sign-in | `anon` |
| `anon` | sign-in as A with a decision still due, or cancelled | unchanged; nothing sent (§7.10) |
| `bound(A)` | sign-out, empty outbox or Keep | `dormant(A)` |
| `bound(A)` | sign-out, Discard | deleted |
| `bound(A)` | 401, `account-mismatch`, an answer served as another principal, or (browser) the session owner finding the browser holds no credential of A (§9.1) / re-authentication as A | `authPaused` set / cleared |
| `anon` (browser) | an answer or frame served as an account (§9.1) / a finished sign-out, a deletion that leaves no credential, or the session owner finding the browser holds none | `authPaused` set / cleared |
| `dormant` | explicit discard | deleted |
| any, at `HELLO_COMPOSITION_SCHEMA` or above | a `200` hello naming another composition or none / a `200` hello naming its own (§2.4 Product rails) | the whole store stopped / cleared |
| any | fork guard, `replica-forked`, `replica-foreign`, `gap`, epoch change | same state, new replica id |

### §8.3 Scope

| From | Event | To |
|---|---|---|
| `absent` | first write (product scope; overlay of a readable alive tree) | `alive` |
| `absent` | governing create | `alive` |
| `alive` | governing delete | `dead` (tree scope and every overlay of it) |
| `dead` | `SCOPE_HORIZON` elapsed | `dead`, rows removed |

Client cursor: none → boot (subscribe, `reset`, or a digest mismatch, §7.5) → live (last boot
page) → none (`gone` or `not-found`).

---

## §9 Wire protocol

### §9.1 Encodings

JSON over HTTPS and WebSocket. Every response carries `serverTime` and `epoch`, except a transport's own
`400`, `413`, `414`, `431` or `501` (below). Every request carries the registry version, on every surface: hello, push
and pull in the header `Sync-Schema`, and the live socket's upgrade request, to which a browser
`WebSocket` cannot add headers, in the query parameter `schema` (`/v1/sync/live?schema=<version>`).
The server reads each request's version from that carrier only, as its HTTP framework presents it. A
missing value, or one that is not a JSON integer (`-?(0|[1-9][0-9]*)`) within the safe-integer range,
→ `400 malformed`, so `06` and `+6` are malformed; a version below the server's `minSchema`, a negative
one such as `-6` included, → `426 upgrade-required` (`envelope/versions`, §11.1). A change to any
request or response envelope shape raises registry `version`, and `minVersion` with it (§2.4), so a
client that speaks the older shape is answered `426` at the version check, never `400` at the shape
check. A browser cannot read the status of a
refused upgrade, so a web client learns a `426` from its hello, push or pull (§7.5). Keyed ids
declared as arrays (`edge: [from, to]`) have their `jcs` as identity.

**Credentials.** The origin MUST consider every occurrence of `Authorization`, and of the session
cookie `wm_session` in every `Cookie` field line, as received; header names compare in ASCII case
only. Any edge in front of it (a reverse proxy) MUST forward these fields without removing, merging
away or reordering occurrences, and MUST NOT rewrite them. Every `Authorization` header and every
session cookie is a credential sent, whatever its shape. A cookie's token is its value with only
space and tab trimmed around it (RFC 6265): no quote is stripped and nothing is unescaped. An
`Authorization` value, with space and tab trimmed around it, is of its form when it is the scheme
`Bearer` in any ASCII case (RFC 7235), one space, and an RFC 6750 `b64token` (`[A-Za-z0-9-._~+/]+=*`);
anything else is a malformed credential. The credentials resolve, making the request their account's,
only when the request sends at most one `Authorization` header and at most one session cookie, each of
its form (`Authorization: Bearer <token>`, `wm_session=<token>`) and each token held by a live session, and a
cookie and a header sent together name one account. For every other request that sends a credential,
the server MUST answer `401 unauthenticated`, on hello, push, pull and the live upgrade alike: two
`Authorization` headers; a scheme other than `Bearer`; two session cookies, in one `Cookie` field
line or across several; a bare or malformed session cookie (a `wm_session` with no `=`, or an empty
value); a cookie and a header naming different accounts; a token revoked, expired or unknown. It
MUST NOT serve such a request as anonymous, or under any single one of its credentials. A request
that sends no credential is anonymous: its push answers `401`, its hello carries no `holdsRecords`
(§9.2), its pull answers `not-found` for every `self/…` scope (§6.7), and its live socket serves
only the trees it can read (§6.8). A conforming deployment passes these cases
(`envelope/credentials`, §11.1) both against the origin directly and through its edge, over every
version of HTTP each of them speaks.

**Session cookie scopes.** The deployment keeps the list of every scope it has set the session
cookie in: host-only, and each `Domain` it has configured, the current one and every earlier one. A
response that sets the session cookie writes the live cookie in the current scope first, then
expires it in every other scope on that list; a response that clears it expires it in every scope on
the list. The live cookie comes first because a client that takes the first `wm_session` of a
response, as the Android app does, then gets the live one. A stray variant left by a change of
`Domain`, which a browser would send beside the live one, never outlives the next sign-in or
sign-out. A deployment whose configured `Domain` differs from the host that answers sign-in and
sign-out never writes the same cookie twice in one response. One whose `Domain` equals that host
(the only `Domain` a site served at its registrable domain can set) relies on its clients: a store
that takes a host-only cookie and a `Domain=<host>` one as the same cookie (RFC 6265 §5.3) would
lose the live cookie to the expiry that follows it. So every client of such a deployment MUST keep
the two apart, as Chrome does for a host under a registrable domain, read the first `wm_session` of
a response, as the Android app does, or keep no cookie, as the iOS engine's transport does, which
sends its token as `Authorization: Bearer`. At `localhost` Chrome files `Domain=localhost` as
host-only, so the expiry that follows the live cookie removes it: a deployment served at a host with
no registrable domain (`localhost`, an IP address, any single-label name) configures no `Domain`. The
server refuses to start with a `Domain`, current or earlier, that is an IP address (an IPv6 literal,
or a name whose last label is a decimal or `0x` number), a single label, a name whose last label is
`localhost`, or not a host name of letters, digits, `-` and `.` with at most one leading dot; it names
each scope once, whatever its case or leading dot (RFC 6265 §5.2.3), so no response writes the same
cookie twice. A `Domain` that is a public suffix is the browser's refusal, not the server's: it
ignores the cookie at every host but the suffix itself (RFC 6265 §5.3).

**Principal.** Every response from authentication (step 2 below) on carries `as`, the account it was
served as: the id its credential resolves to, or `null` for a request that carries none and for
every `401`. Every `change`, `gone` and `not-found` frame carries its socket's `as` (§9.5). A
`self/…` reference names the served principal's own scopes, so an answer served as anyone else
describes what that principal sees, not the replica's account. A replica of account A handles a
`200` or `409`, and a frame, whose `as` is not A (`null`, another account, or absent) as a `401`
(§9.6): `authPaused`, nothing applied and nothing forgotten. These are the answers whose handling
depends on the principal; a `400`, `413`, `426` or `503` is handled by its status alone. The browser
engine's `anon` replica handles a `200`, and a frame, whose `as` is an account the same way: its
requests carry no credential, but its live socket carries whatever cookie the browser holds, such as
one a sign-in set before it completed. No re-authentication ends that pause, since the replica has no
account: the credential going does. So while a credential's deletion is owed (§7.10 **Credentials**)
the browser engine keeps its live socket closed, and its anonymous pulls go on; a reconnection runs the
deletion before the socket opens again. A finished sign-out makes the `anon` replica active unpaused, and
a deletion that leaves the browser no credential (§7.10 **Credentials**) unpauses the active `anon`
replica; one that leaves another account's cookie in place does not. The session owner learns whose
credential the browser holds outside the sync endpoints too, and tells the browser engine
(`credentialHeld(account)`, `null` for none): a bound replica whose account's credential the browser
no longer holds is `authPaused` as a `401` would pause it, and a paused `anon` replica unpauses once
the browser holds none. The session owner tells it what its reads of the account find, and that is
what ends a paused `anon` replica's pause while no deletion is owed and no sign-in is pending: the
web shell reads `/v1/me` once the engine opens or is restored, on focus, on reconnection and every
20 s, outside a sign-out or an account closure. The engine asks no one itself. Each of those reads also tells the browser
engine whether the server answered (an answer under 500), as its own requests do, so a signed-out engine, which sends
nothing of its own, knows when the server is out of reach while the browser reports itself online. A frame's `as` never
deletes a credential: it may name a cookie a sign-in set before the sign-in recorded `pendingSignIn`.

An HTTP request is checked in this order, and the first failing check answers:
1. the registry version (above);
2. authentication: a credential that does not resolve → `401 unauthenticated`, on every endpoint,
   and a push without one → `401 unauthenticated`;
3. a push body over `PUSH_MAX_BYTES`, or a pull body over `PULL_MAX_BYTES`, measured as received,
   before it is parsed → `413 request-too-large`;
4. a body that is not JSON, or not of the endpoint's shape (§6.2 step 1, §9.4) → `400 malformed`;
5. more intents than `PUSH_MAX_INTENTS` → `413 request-too-large`; more scopes than
   `PULL_MAX_SCOPES` → `400 malformed`.

The HTTP transport MAY answer a body over its own limit, which is above every endpoint's bound, with a
bare `413` before these checks. A client never sends such a body.
It MAY refuse a head past a bound of its own the same way: a bare `414` for the request line, a bare
`431` or `400` for the header lines. That bound is never under 64 KiB of text nor under 1 024 lines. A
client never sends such a head. One whose edge added to it backs off from a `414` or a `431`, as from any
status §9.6 does not list, but takes a `400` as `malformed` and gives up a push of one intent (§7.4), so
an origin SHOULD answer `431`.
The transport and the edge MAY refuse a request that is not valid HTTP before these checks. Over
HTTP/1.1 (RFC 9112 §5, §6.1, §6.3) that is a field name that is not a token or is followed by
whitespace, a field line with no colon, a folded line, a bare CR or LF, `Content-Length` sent twice or
beside `Transfer-Encoding`, or a `Transfer-Encoding` other than `chunked` alone, answered with a bare
`400`, or a bare `501` for a transfer coding it does not implement (RFC 9112 §6.1). Over HTTP/2 (RFC
9113 §8.2) it is those, an uppercase letter or a byte outside 0x21–0x7e in a field name, a field value
that starts or ends with space or tab, or a connection-specific field, answered by resetting the stream,
with or without a `400` first. A request is refused for its syntax, never for what it carries: a
`Cookie` or `Authorization` line of any value, sent any number of times, is valid HTTP and reaches the
checks. A client never sends such a request.

**Keys and nesting.** A body with a key repeated in one object, or with arrays and objects nested
deeper than 1000, is malformed.

**Numbers.** A number literal whose value is not a finite double (such as `1e400`), or a nonzero
literal that rounds to zero (such as `1e-400`), makes a body malformed. A client sends numbers as
`jcs` prints them, which never produces either.

**Strings.** A string, a key or a value, holding an escaped surrogate that pairs with none (`"\ud800"`)
makes a body malformed: no UTF-8 text holds one, so `jcs` never prints one.

**Integers.** Every integer on the wire is a JSON safe integer, at most 2^53 − 1 in magnitude: `n`,
`ackThrough`, `lastN`, `seq`, `rev`, `total`, `retryAfterMs`, a cursor's `s` and `a`, a `time`,
`instant` or `serial` value, and a number of a domain declared `integer`. Beyond it, a push's `n` or
`ackThrough` makes the body malformed (§6.2 step 1), a value in an intent is `invalid` (§6.1 step 2),
and a cursor is undecodable (§9.4).

An account id is a string of at most `ACCOUNT_ID_BYTES` bytes of UTF-8 holding no character `jcs`
escapes (a control character, `"` or `\`) and no `/`, since a scope key's `/` ends its account:
`acct:<A>/<product>` and `acct:<A>/overlay/<T>` never spell one key. The account service issues
only such ids, and a credential whose account id is any other does not resolve (`401`), so every
account a push names fits §7.1 step 8's widest body. Record ids and their key parts, account ids,
scope keys and references, replica ids, gesture ids, `requestId`s, and type, field and command names
compare byte for byte, in UTF-8. Every implementation MUST compare them so: no canonical
equivalence, case folding or other normalization.

```ts
type Life = ['alive'|'dead', Stamp]
type Reg = [Json, Stamp]
type Row = { t, id, life?: Life, born?: Stamp, f?: Record<string, Reg>,
             x?: Record<string, {text: string, rev: number, merged: boolean}>, v?: Record<string, Json>,
             seq: number, rc: number, ru: number }
type Delta = { t, id, life?: Life, born?: Stamp, f?: Record<string, Reg>,
               x?: Record<string, {text: string, base: {rev: number} | {text: string}}> }
type Guard = { t, id, field: string, stamp: Stamp | null }
type Cmd = { name: string, args: Json }
type Intent = { n: number, scope: ScopeRef, d?: Delta[], guard?: Guard[], cmd?: Cmd,
                gestureId?: string }
```

A thin dead row is `{t, id, life, born?, seq}`.

### §9.2 Hello: `GET /v1/sync/hello`

```ts
→ { serverTime, epoch, as: string | null, schema: number, minSchema: number,
    composition?: string,                       // from HELLO_COMPOSITION_SCHEMA (§2.4 Product rails)
    holdsRecords?: Record<product, boolean>,   // authenticated callers; every product the registry declares
    holdings?: Record<product, { count: number, lastWrittenAt: number | null }> }
                                                // authenticated callers; every product with a headline type
```

A client reads `minSchema` from a `200` hello only: one above its registry `version` stops sync as
the server's `426 upgrade-required` does (§9.6). Another status carrying a `minSchema` is no verdict. A replica at
`HELLO_COMPOSITION_SCHEMA` or above reads `composition` before anything else of a `200` hello, and stops on one
that names another composition or none (§2.4 Product rails).
A `200` hello served as a bound replica's account records its `schema` in the replica's `serverSchema`, which
outlasts a restart; a hello handled as a `401` (§9.1) clears it. A client uses what a version declares only
while `serverSchema` reaches that version (§2.4).
`holdsRecords` is present iff `as` is an account A; a hello whose credential does not resolve
answers `401` (§9.1). `holdsRecords[p]` is true
iff `acct:A/<p>` holds a row that `visible` (§7.6) accepts, of a `primary` type (§2.4): an existence
query over visible rows (§6.5). A row of a `visibleWhen` type counts only while one of its fields
holds a value, so an account whose rows are all empty holds none. A sign-in's lineage rule uses the
hello that precedes it (§7.10).

A deployment MAY compose and bind a product it withholds: it holds nothing of it. Its `holdsRecords` is false and
its `holdings` count 0; a pull answers its product scope as an absent one (§6.7 step 2) and its trees and overlays
`not-found`, as does a `sub` to them; and admission refuses an intent in its product scope `forbidden` and in its
trees and overlays `not-found`, before step 3 takes any lock or inserts a scope.

`holdings` is present iff `holdsRecords` is, from the same snapshot. `holdings[p]` is present iff `p`
declares a `headline` type (§2.4): `count` is the number of rows of that type in `acct:A/<p>` that
`visible` accepts, and `lastWrittenAt` is the greatest `ru` among them (the server's receipt of the
last change to any of them, D-6), or `null` when `count` is 0. A client restoring onto an empty
replica reads them to say what is arriving and to open first the product the person last wrote to; a
client that does not know the field ignores it.

A hello response is bounded by `HELLO_RESPONSE_MAX_BYTES` (§9.7) of actual UTF-8 bytes, and one over it is a
transport failure.

A hello writes nothing, so Kotlin's transport lets OkHttp send it again on a fresh connection, and a
socket the server closed while idle never reads as offline; it sends a push or a pull once, for §7.4
and §7.5 to retry.

### §9.3 Push: `POST /v1/sync/push`

```ts
type PushRequest = { replica: string, account: string, ackThrough: number, intents: Intent[] }
                                                  // account: the replica's (§6.2 step 3)
type Result = { n, s: 'ok', seq: number, write?: {t, id: Id, from?: Id, born?: Stamp, f?: Record<string, Stamp>}[],
                detail?: Json }                                   // write: present, possibly [], iff a command
            | { n, s: 'refused', code: RefusalCode, detail?: Json }
type PushResponse = { serverTime, epoch, as: string, lastN: number, results: Result[],
                      retry?: {n: number, retryAfterMs: number} }
```

An opted push response is bounded by `SCOPED_RESPONSE_MAX_BYTES` (§9.7), including its complete
result, write map, original command detail and envelope. Admission checks the full canonical UTF-8
response with widest safe-integer envelope fields before commit; the metadata also has its separate
receipt bound. Transports select the allowance from registry-declared scoped command names in the
request, including saved-result replay, and measure actual UTF-8 response bytes. Hello, conflicts and
empty pushes return no saved successful result.

Any other push response is bounded by `PUSH_RESPONSE_MAX_BYTES` (§9.7), measured the same way: the
full canonical UTF-8 response, `serverTime`, `lastN`, `retry.n` and `retry.retryAfterMs` at
2^53 − 1, beside its results under their `n`. Admission measures a result alone under the widest `n`
(§6.1 step 16); a push fills its batch with results under their own (§6.2 step 5). The one exception
is the copies of a batch's first `n`, which go together whatever their size: that response holds one
result per copy, each within the bound alone, and only a client that does not conform sends copies.
A response over `PUSH_RESPONSE_MAX_BYTES` of actual UTF-8 bytes to a push that names no scoped command
is a transport failure.

### §9.4 Pull: `POST /v1/sync/pull`

```ts
type PullRequest = { scopes: {scope: ScopeRef, cursor: string | null}[] }
type PullPage = { scope, kind: 'rows', rows: Row[], cursor: string, more: boolean, seq: number, digest: string,
                  total?: number, header?: {owner: {name: string}} }
              | { scope, kind: 'reset' | 'gone' | 'not-found' }
type PullResponse = { serverTime, epoch, as: string | null, pages: PullPage[] }
```

`seq` is the scope's seq and `digest` its scope digest, both in the page's snapshot (§6.7, §6.12).
A boot page carries `total` (§6.7 step 3). `more` is §6.7 step 4's.

A cursor is the unpadded base64url of `jcs({e, m, s, k?, a?})`:
- `e`: the epoch;
- `m`: `boot` or `live`;
- `s`: a seq, at least 0;
- `k`: the `[type, id]` of the last row sent, when a boot page or a page ending inside a seq
  continues after it. `id` is any record id: a string, or a tuple key's nonempty array whose parts are
  record ids in turn, so it nests where a key names a keyed type (§2.4 Types `key`). A cursor without
  `k` stands after every row of its seq;
- `a`: the boot's `asOf`, present iff `m = boot`, with `a ≥ s`.

Clients decode cursors (§7.5). Decoding is strict: a text that is not unpadded base64url of a cursor
of this shape, whose JSON a body holding it would make malformed (§9.1 Keys and nesting, Numbers,
Strings), or that does not re-encode to itself, is undecodable, and the server answers `reset`
(§6.7 step 2).

### §9.5 Live: WebSocket `/v1/sync/live`

The upgrade request is `GET /v1/sync/live?schema=<version>`; §9.1 checks the version.

```ts
C→S: { op: 'sub' | 'unsub', scopes: ScopeRef[] } | { op: 'ping' }
S→C: { op: 'change', as, scope, epoch, seq, digest: string, rows?: Row[] }
   | { op: 'gone' | 'not-found', as, scope }
   | { op: 'pong' }
```

`as` is the principal the socket's upgrade was served as (§9.1), the same on every frame of the
socket.

The engine ignores any other `op` value.
Frames are at most `LIVE_FRAME_BYTES`.

### §9.6 Codes: the closed list

| HTTP | `error` | Client action |
|---|---|---|
| 400 | `malformed` | §7.4 |
| 401 | `unauthenticated` | pause (§7.4) |
| 409 | `replica-foreign`, `replica-forked`, `gap` | validate and process the epoch, then re-identify once (§7.4) |
| 409 | `account-mismatch` | pause (§7.4) |
| 413 | `request-too-large` | §7.4 |
| 426 | `upgrade-required` | stop until upgraded |
| 503 | `unavailable` (`retryAfterMs`) | back off |

A client records every failed request as a metric. A status the server answers on purpose — `400`,
`401`, `403`, `404`, `409`, `410`, `422`, `426`, `429` — is never a crash-reporter issue: Swift's
`ExpectedStatuses.all` serves the engine, the app's sign-in and its REST clients, and Kotlin's
transport counts the same set as refusals. Both engines also expect a push's `413`, which §7.4 halves
or refuses `too-large` (`ExpectedStatuses.push` in each). Every route backs off from a `503`, but only
the server's own is answered on purpose: its `unavailable` in the sync envelope (`error`, `serverTime`
and `epoch`), which the Swift and Kotlin engines read from the body as they read a `426`
(`HTTPFailure.isUnavailable`, `SyncResponse.unavailable`). It is never an issue: the server reports
its own saturation and transient failures, once a window (`worker_pool.saturated`,
`sync.push.bind_unavailable`). A bare or foreign `503` — an edge with no upstream, a maintenance page
— is an outage the server may never see, and files its issue once per outage like any other failure.
A `503` at the live socket's upgrade, whose body neither engine reads, is a refusal
(`ExpectedStatuses.liveUpgrade`): the pull the failed open runs hears the server. The web engine files
no issue for an answered status whose body it can parse, a bare `503` included; an HTML `503`, whose
body is not JSON, fails as an unreadable answer and files its `sync-transport` issue, and every ended
or refused live socket files a `sync-live` issue, its status unreadable to a browser, both within the
engine's telemetry budget of 30 a minute.

| Refusal code | Source |
|---|---|
| `not-found` | §6.1 step 3; commands (Appendix A) |
| `scope-dead` | §6.1 step 3; §7.1 step 2 (local) |
| `forbidden` | §6.1 step 3 |
| `invalid` | §6.1 step 2; §4; §6.4; product checks and commands |
| `too-large` | §6.1 steps 9 and 16; §6.11; §7.1 step 8 (local) |
| `clock-skew` | §6.1 step 2 (recovered, §7.7) |
| `id-taken` | §4.3; commands |
| `id-spent` | §4.3 |
| `unknown-record` | §4.3; commands |
| `record-dead` | §4.3; commands |
| `parent-dead` | §6.1 step 10 |
| `stale` | §6.1 step 7; product checks and commands |
| `cap` | §6.1 step 12; §7.1 step 8 (local) |
| `base-unknown` | §6.11 (recovered, §7.7) |
| `request-conflict` | §6.3 |
| `request-running` | §6.3 (server origin; retry later) |
| `internal` | §6.3; §6.6 |
| `target-merged` | §7.7 write map (local) |

The closed list of refusal codes is this table and the `codes` each product's registry declares
(§2.4), which Appendix A lists. A client that meets a code its registry does not declare (a product
code newer than its version) treats it as any refusal: its notice holds the code and the content, and
product copy shows its generic refusal line.

### §9.7 Limits

| Limit | Value |
|---|---|
| `MAX_RECORD_BYTES` | 1 048 576, a joined row (admits a 131 072-byte body at worst-case JSON escaping). It is measured before step 11's serial (§6.1 step 9), so a stored row may exceed it by that register. |
| `PUSH_MAX_INTENTS` / `PUSH_MAX_BYTES` | 64 / 2 097 152 (admits a text intent with its inline base) |
| `EFFECT_MAX_BYTES` | 67 108 864 bytes (64 MiB), summed JCS `{scope, delta}` bytes of generated command and check effects across all scopes, independent of the input body; supports bulk changes carrying maximal Unicode ids. Local scoped predictions use the same bound on their canonical grouped deltas. Tests may shrink it. |
| `RECEIPT_MAX_BYTES` | 67 108 864 UTF-8 bytes (64 MiB) of canonical `windmillKit` metadata. Positive test overrides may only shrink it. |
| `SCOPED_RESPONSE_MAX_BYTES` | 71 303 168 UTF-8 bytes (68 MiB), one complete opted result plus its push envelope. Positive test overrides may only shrink it. |
| `PUSH_RESPONSE_MAX_BYTES` | 4 194 304 UTF-8 bytes (4 MiB), a complete push response of ordinary results with its envelope (§9.3): a batch stops before a result that would pass it (§6.2 step 5), and an ordinary result that would pass it alone is refused (§6.1 step 16). The copies of a batch's first `n` go together whatever their size. Positive test overrides may only shrink it. |
| `HELLO_RESPONSE_MAX_BYTES` | 65 536 UTF-8 bytes (64 KiB), a complete hello response (§9.2). A registry's widest has `serverTime` and each holding's `count` and `lastWrittenAt` at 2^53 − 1, `as` at `ACCOUNT_ID_BYTES`, the epoch at its 64 bytes (D-18) and each `holdsRecords` false. Each product adds at most twice its name's bytes and 72 to it, and `composition`, from `HELLO_COMPOSITION_SCHEMA` on, 17 bytes and the registry's name. A server serves no registry whose widest hello passes it, so it answers none longer. |
| `PUSH_WORK_MS` | 50 |
| `PULL_PAGE_BYTES` | 1 048 576 (at least one row) |
| `PULL_MAX_SCOPES` / `PULL_MAX_BYTES` | 64 / 65 536 (admits `PULL_MAX_SCOPES` scopes with their cursors) |
| `LIVE_FRAME_BYTES` / `LIVE_INLINE_BYTES` | 131 072 / 65 536 |
| `KEEPALIVE_BYTES` | 65 536 |
| `ACCOUNT_ID_BYTES` | 64, an account id's UTF-8 bytes (§9.1) |
| `REQUEST_ID_MAX_BYTES` | 1 024, a `requestId`'s UTF-8 bytes (§6.3). With its part's longest `#k` it fits every key and index that holds it, far within PostgreSQL's 2 704-byte index entry. |
| `MERGE_WORK_CELLS` | 4 194 304 (a `diff3` edit script; above it, one whole-text conflict, §6.11 step 2) |

---

## §10 Clocks

### §10.1 Encoding

D-1 gives the encoding. A parser reads `ms` and `counter` up to the first two colons; the remainder
is the actor.

### §10.2 HLC

```
physNow():  client = deviceWallMs() + serverOffsetMs
            server = max(wallMs(), the greatest value it has returned in this process)
tick():     p := physNow(); if p > ms: (ms, counter) := (p, 0)
            else counter += 1; if counter = 2^32: (ms, counter) := (ms + 1, 0)
            return (ms, counter, actor)
observe(s): if (s.ms, s.counter) > (ms, counter): (ms, counter) := (s.ms, s.counter)
```

Clients observe `hlcHigh` at engine start and in every commit, and every stamp of every row the
server sends. The server's `serverNow` (§6.1) is its `physNow()`, so it never steps back within a
process.

### §10.3 Server stamps

For a server delta, the server:
1. observes the stamp of every register it writes, as stored in the locked rows and as a client
   delta of the same intent writes it;
2. ticks once per pass of §6.1 step 9 that joins server deltas;
3. stamps those registers with the result.

It observes no other client stamp. A server delta and a client delta on one register in one intent
so join to the server's.

Server stamps need not be unique across scopes, and a refused intent need not advance the clock.
Every join, guard and restamp compares stamps of one register, and one scope's admissions are
serialized (§6.1 step 3), each observing the stored registers it writes.

### §10.4 Skew, offset and time fields

- **Skew bound.** Admission refuses a stamp beyond `serverNow + MAX_SKEW_MS`, and the server never
  restamps. A `time` value beyond the same bound is clamped to `serverNow` (§6.1 step 2).
- **Offset.** Each response yields `offset = serverTime − floor((tSend + tRecv) / 2)`, from the
  integer device wall ms at send and at receive, and `rtt`, the integer monotonic ms between them.
  `serverOffsetMs` is the offset of the lowest-RTT sample among the last `OFFSET_SAMPLES` (on equal
  RTTs, the latest), and it is persisted. A clock reading is wall ms, monotonic ms and a boot
  identifier. Two readings straddle a **jump** when their `boot` differs, or when the wall clock
  moved more than `CLOCK_JUMP_MS` away from the monotonic clock between them. A response whose send
  and receive readings straddle a jump yields no sample. Each sample stores its receive reading in
  `clockReading`. At the next sample, a reading that straddles a jump with the stored one discards
  the earlier samples; `serverOffsetMs` is kept until then.
- **Time fields.** A `time` field is a device-reported instant, stored as given after the bound.
  The server's own record times are `rc` and `ru`. How a product displays time is the product's
  rule.

---

## §11 Conformance

An implementation **implements the engine** iff it passes, in CI, every item below for its role:
server (C++), or client (JS, Swift, Kotlin).

### §11.1 Golden corpus: `packages/api-contract/sync/corpus/`

The corpus runs against the probe product (`packages/api-contract/sync/probe.registry.json`), but
for its `gym/` and `journal/` files, which run against their product registries and bindings (A.2,
A.3). Its `README.md` states its conventions, and `constants.json` holds the constants its
vectors assume.

| Role | Files |
|---|---|
| all | `constants.json`, `stamp/{order,codec}`, `hlc/{tick,observe}`, `jcs/values`, `join/{lww,ranked,fww,life,born,record}`, `derive/slug`, `identity/seeded`, `digest/{row,scope}`, `protocol/*.jsonl` (hello, push, pull, live, join, skew and whole transcripts) |
| server | `identity/table` (every §4.3 cell), `admit/*`, `text/{tokens,script,diff3,merge}`, `envelope/{credentials,bodies,versions}`, `push/serve`, `pull/{serve,hello}`, `live/death`, `machine/scope`, `gym/admit`, `journal/admit`, `journal/revisions` |
| client | `hlc/{offset,jump}`, `fracindex/{between,drop}`, `view/{drawn,stored}`, `commit/*`, `hold/{release,undo}`, `refusal/{fold,restamp,base-unknown,transport}`, `write/map`, `lineage/{signin,signout,start}`, `pull/pages`, `push/conform`, `machine/{intent,replica}`, `journal/client`, `journal/content-clock`, `undo/*` |

Runners assert exact equality, comparing values by `jcs`.

### §11.2 Property tests

Each property keeps its number wherever it is cited.
- **1.** The §3.3 laws for the lattice fields, `ranked` included, with equal stamps, equal ranks and
  absent registers.
- **3.** For intents that each change one record and carry no guard and no command, admitted by the
  reference server, the client's `drawn` view after each result and pull equals the server rows
  (INV-6).
- **4.** Admitting any permutation of a set of such intents, none of them refused, yields equal
  lattice fields.
- **5.** `between(a, b)` lies strictly between `a` and `b`.
- **6.** A scope digest maintained incrementally over any sequence of row inserts, replacements and
  deletions equals the digest recomputed from the resulting rows (§6.12).
- **7.** A text merge keeps text (INV-12), checked per token occurrence of the edit scripts, not by
  counts of equal tokens.
- **8.** Client: `clock-skew` recovery terminates (INV-14) under 409 and epoch returns, holds, undo,
  retire, keyed carriers, orphans and later gestures on the same records: with the server clock
  held still, every entry is acked or ends, and none requires a second `clock-skew` recovery.
  Results discarded at an epoch change (§7.4) have not run recovery.

### §11.3 Replay fuzz

A deterministic simulator drives the real engines against the reference server model on every CI
run, and against the real server and Postgres nightly.

**Faults:**
- drop, duplicate, delay and reorder;
- lost replies;
- process death between local transactions, two chunks of a pull page and two of its settling slices
  (§7.5 step 2) and two batches of a push answer's results (§7.4) among them;
- pull pages that end short of the head (`more`), with frames arriving between them;
- clock error of ±10 min, and device clock jumps;
- holds, undo, retire, supersede, leaving the app, and activity or scene recreation;
- multiple tabs;
- sign-in under each lineage outcome (silent add; signed-out decision, add or discard), an
  incomplete sign-in, and sign-out;
- a credential that expires (`401`); one lost on the way, so a request is served as anonymous;
  and another account's, so a request is served as it and a push answers `account-mismatch`
  (§9.1, §6.2);
- poison;
- epoch change;
- a store restored from a snapshot, or cloned.

**It checks at every answer and frame** that one served as anyone but the replica's account changes
nothing the replica pulled (§9.1), **at every step** that each change of a device's active replica
id was announced by one `activeReplicaChanged` naming the id it replaced (§7.12), and **at every push**
that no intent a device sends names a proposal its retained write targets say was redirected, by the
proposal's own id or by any typed reference (§2.4 References), but the command that proposed it and an
id another retained command resolved to.

**It checks after quiescence:**
- INV-2: no resurrection without a revive or a newer keyed put.
- INV-3: every gesture visible, superseded, undone or in a notice.
- INV-4, INV-6 and INV-8.
- INV-7: no row of scope S reaches a principal without read access; existence answers are
  identical.
- INV-10.
- INV-15: every digest check matches.
- No bound replica holds a `not-found` record for a scope of an alive tree its account owns (§7.9).
- Every outbox is empty.

**Coverage floor.** Each simulator counts the events of its coverage list, which names at least one
event for each fault above that it injects, and a fuzz (one run of the simulator over its seeds) fails
when a listed event never occurred in it. Each event is listed with a fuzz size, seeds × steps, at
which ten or more of its seeds, on average, produce the event, and no first seed misses it. The corpus
README states the rule and the reference's sizes.

---

## Appendix A: Product bindings

Registry entries. "g" marks `idSpace: global`. `chars` and `bytes` are units (D-9): a length such
as ≤200 chars is a bound in that unit, the field's, or its domain's when nested (§2.4). A count,
`maxItems n of`, is an array domain's `maxItems`, never a length.

### A.1 Roadmap

**Scopes:** `self/roadmap` (the person's roadmaps and Roadmap Coach's records), `tree/<T>` (one roadmap) and
`self/overlay/<T>` (a person's marks; the owner's pointers and workspace). **Device scope** `device/roadmap`,
with rows `landing:<T>` (`{nodes, edges, revived, names?}`: the device's own new steps and links, the steps its
own changes revived, and the name of each step it linked from, until the person has been told,
[Roadmap on the sync engine](roadmap-on-the-engine.md) §6), `carry:<T>` (the carry-over's ledger of what it carried of
the old bundle's roadmap `T` and the words of each record it set aside, Roadmap on the sync engine §8.2), `made:<T>`
(`{}`: this device made the roadmap `T`, which reads as read while its scopes boot; an account change lets it go, and a
subtree the server joins to another loses it, §7.7 step 1), `runningTurn:<turnId>`, `applying:<proposalId>` (`{stamp}`) and `picture:<id>` (`localOnly`), as
[Roadmap Coach](roadmap-coach.md) §7–§9 use them.
**Surfaces:** web, iOS. Roadmap's server-origin doors (MCP, the fork) are Roadmap on the sync engine
§7's. **Subscriptions** (§7.9): a tree and its overlay for each `tree` record the replica holds; a reader's
roadmap and its subtrees are subscribed explicitly as the person opens them (Roadmap on the sync engine §5).
**Adoption:** the cutover of Roadmap on the sync engine §8.1. **Binding:** the JS reference model server
(`packages/api-contract/sync/reference/roadmap/`) and the C++ server's (`backend/products/roadmap/sync/`).

`tree` mints `t_` and 16 of `0-9a-f`. `node` and `kind` take ids by `idDomain`, 1–128 chars (§2.4), mint 16 of `0-9a-z` and derive with the fallbacks `step` and `kind` (D-26). `subtask` and
`stepLink` mint 16 base-62 characters in their overlay's id space, matching `^[A-Za-z0-9_-]{8,64}$`; Coach's
four types mint the same, globally, seeded (D-8: a seed of at most 58 characters, `n ≤ 99 999`). A
roadmap's *place* is its `tree.parent`; a *subtree* has one and a *root* does not; *the subtrees under* a
roadmap are those whose places lead up to it. A step is *present* while its `node` is alive. **Primary
type** (§9.2): `tree`. No type is the headline.

| Type | Scope | Identity | Life | Fields | Rules |
|---|---|---|---|---|---|
| `tree` | self/roadmap | minted g, governs `tree:<id>` | terminal, keep | const server: `parent` `{tree, step}` or null (default null), whose `tree` is a tree of self/roadmap and `step` a node of `tree/<tree>` (E-8) | A replica-origin delete of a subtree's record → `not-a-root`. Its death, a root's or a subtree's, kills every subtree under it, the Coach conversations and proposals about each, and each step of the owner's roadmaps that stay alive whose alive pointer opens one of them and that owns no subtree. |
| `meta` | tree | singleton | — | lww: `title` ≤200 chars, `guide` ≤5 000 chars, `visibility` ∈ {private, public} (private); lww server: `guideInherited` (false), `reach` ∈ {private, public}, which `opens` at {public} (private); const server: `root` `ref<tree>`, unset on a root, which reads its own id; `parent` as `tree.parent`; `depth` 0–8 (0); `forkedFrom` a tree id | A delta writing `visibility` on a subtree's `meta` → `not-a-root`. A changed `guide` register clears `guideInherited` unless the intent writes it. `reach` is the root's `visibility` while the subtree stands, and `private` otherwise; a root's is its `visibility`. |
| `node` | tree | derived, by domain | revivable, keep | lww: `label` ≤200 chars, `icon` ≤64 chars, `color` a hue (terracotta), `ord`, `status` null or ∈ {none, complete} (null), `description` ≤16 000 chars, `links` (`maxItems` 32 of {`url` ≤2 048 chars, `label` ≤200 chars}); lww server: `branch` `ref<tree>` or null (null) | Cap 10 000. A `revive` (§4.1) that joins dead is revived. A change of its presence writes the reach of the subtrees it owns. |
| `edge` | tree | keyed `[from, to]`, `ref<node>` each | yes, keep | — | Cap 20 000. A loop is admitted. |
| `kind` | tree | derived, by domain | revivable, keep | lww: `hue` a hue (terracotta), `label` ≤24 chars, `description` ≤80 chars, `ord` | Cap 6. Two kinds of one hue are admitted. A `revive` (§4.1) that joins dead is revived. |
| `progress` | overlay | keyed `ref<node>` | none | lww: `mark` {`status` ∈ {complete, none}, `outOfOrder`} ({none, false}) | A reader's own marks. |
| `pointer` | overlay | keyed `ref<node>` | yes, keep | lww: `opens` `ref<tree>` | The owner's only (below). |
| `subtask` | overlay | minted | terminal, spent | const: `step` `ref<node>`; lww: `label` ≤200 chars, `done` (false), `ord` | Cap 20 000. The owner's only. Replica origin. |
| `stepLink` | overlay | minted | terminal, spent | const: `step` `ref<node>`; lww: `url` ≤2 048 chars, `title` ≤200 chars, `ord` | Cap 20 000. The owner's only. Replica origin. |
| `stepNote` | overlay | keyed `ref<node>` | none; `visibleWhen [text]` | text: `text` ≤16 000 chars | The owner's only. Replica origin. |
| `coachThread` | self/roadmap | minted g | terminal, spent | lww: `treeId` `ref<tree>` or null (all roadmaps); const: `stepId` ≤128 chars or null, `title` 1–8 000 bytes | Its death kills its messages, their write fates, and its proposals. The death of the roadmap it names kills it. Replica origin; not a primary type. |
| `coachMessage` | self/roadmap | minted g | terminal, spent | const: `threadId` `ref<coachThread>` parent, `role` ∈ {person, coach}, `replica`, `pictures` (`maxItems` 1), `at`; lww: `text` ≤131 072 bytes, `truncated` (false), `refusal` a code or null, `calls` ≤32 768 bytes, `receipts` ≤16 384 bytes, `proposalId` `ref<coachProposal>` or null; ranked `state` (running 0; interrupted 1; completed, declined, failed, stopped 2) | Once the stored `state` is completed, declined, failed or stopped, a delta writing `state`, `text`, `calls` or `receipts` → `turn-final`. Its death kills its write fates. |
| `coachProposal` | self/roadmap | minted g | terminal, spent | lww: `treeId` `ref<tree>`; const: `threadId` `ref<coachThread>`, `messageId` `ref<coachMessage>`, `base` ≤262 144 bytes of JSON, `changes` (`maxItems` 100 of JSON, ≤65 536 bytes); ranked `state` (pending 0; rejected, stale, replaced 1; applied 2); fww `undone` (false) | Roadmap Coach §7. The death of the roadmap it names kills it. |
| `coachWriteFate` | self/roadmap | minted g | terminal, spent | const: `messageId` `ref<coachMessage>` parent, `receipt` 0–5, `fate` ∈ {undone, refused}, `code` or null | Roadmap Coach §9. |

**The owner's records.** A `pointer`, `subtask`, `stepLink` or `stepNote` in an overlay whose owner is not
its tree's owner → `forbidden`, so a reader's overlay holds their marks alone (R-3).

**Revival.** An intent's `revive` (§4.1) of a `node` or a `kind` whose record is still dead once joined (the
delete is newer) takes `life := alive` at the server stamp of step 9's next pass. So a step or kind a person
changed is present, whichever of the change and the delete came first. A `create` sent again after the delete
leaves the record dead (§4.3, INV-2).

**Visibility.** A root's `visibility` is the owner's field, written under the gesture's stamp, so the newest
choice stands whenever it arrives. When an intent changes its value, by a delta or a restore, the root's `reach`
takes it and every subtree under the root takes *reach* as below; a restamp of the same value writes no reach.
Discovery declares `self/roadmap` and those subtrees' scopes for any intent of a tree scope that writes or
restores `visibility`.

**Reach.** For every `node` whose presence an intent changes, whatever changes it, each subtree the step owns,
and each under those, in order of depth, takes its place's roadmap's `reach` while it and its owning step are
present, and `private` otherwise; a `meta.reach` that differs is written at the server stamp. Discovery
declares `self/roadmap` and those subtrees' scopes for any intent of a tree scope that writes a node's life.

**A roadmap's death** (in `self/roadmap`) kills every alive subtree under it. The roadmap and each subtree it
kills take every alive `coachThread` whose `treeId` names them, as that conversation's own death would, and every
alive `coachProposal` whose `treeId` names them, whatever made the death: a device's delete, a server door's or an
Undo's; a conversation about all roadmaps stays (Roadmap Coach §9). A root's death and a subtree's alike also kill
every alive step of the owner's roadmaps that stay alive, standing or not, whose alive `pointer` in the owner's
overlay `opens` one of the roadmaps that die and whose `branch` is null: a step that owns a subtree stays, its
pointer not being read. A step inside the dying branch dies with it. Discovery, for every roadmap the intent would
kill (a delete, a server door's, `undoCreateRoadmap`, `undoCreateSubtree`) and the subtrees under it, reads the
pointers in the owner's overlays that open them and the steps they sit on, and declares those that hold such a step,
with their trees, and the subtrees the steps own; an Undo of a creation reads them to skip while any stands, so only
a delete and a server door's kill such steps.

**Commands.** None names a stamp; each writes at the server stamp.

- **`roadmap.createSubtree {tree, root, step, subtree}`** in `self/roadmap`, replica and server origin,
  `scopedEffects`, predicts `tree`, `meta`, `node`, `kind`. Its arguments are typed leaves (E-8): `tree` and
  `root` trees of `self/roadmap`, `step` a node of `tree/<tree>`, `subtree` a proposed tree.
  1. An alive `tree` of the scope placed at `{tree, step}` (the least id when several) answers: ok, the step
     revived when dead, write `[{t: tree, id, from?: subtree, born}]`. This is the replay rule.
  2. No `node` `step` in `tree/<tree>`, alive or dead → `unknown-record`.
  3. An alive owner's `pointer` on the step with `opens` set → `step-opens-a-tree`.
  4. `tree`'s `depth` (0 unset) + 1 > `MAX_DEPTH` (8) → `depth-limit`.
  5. `root` not `tree`'s `root` (its id unset) → `invalid`; `subtree` not `none` → `id-taken`.
  6. Create `tree` `subtree` placed at `{tree, step}`, which creates its scope; into it `meta` `{root, parent,
     depth: tree's depth + 1, reach: tree's reach}` and the genesis kinds `build` (terracotta, `Build`,
     `Things you make`, `a0`), `learn` (olive, `Learn`, `Things you figure out`, `a1`) and `milestone` (gold,
     `Milestone`, `Moments that matter`, `a2`); the step's `branch := subtree`, reviving it when dead. Write
     `[{t: tree, id: subtree, born, f: {parent}}]`.
- **`roadmap.recolourKind {kind: ref<kind>, hue}`** in `tree/<T>`, replica and server origin, `scopedEffects`,
  predicts `kind`, `node`. No such kind → `unknown-record`; its hue (terracotta unset) → ok, no change.
  Otherwise the kind's `hue := hue`, reviving it when dead, and every `node`, alive or dead, whose `color`
  (terracotta unset) was the kind's hue takes `color := hue` with its stored life: no step revives. Write `[]`.
- **Capture and restore** (replica origin, §6.4): `roadmap.capture`, `roadmap.captureTree` (predicts `meta`,
  so a visibility's write predicts the branch's reach), `roadmap.captureOverlay`; `roadmap.restore` (restores `coachThread`, `coachMessage`, `coachProposal`,
  `coachWriteFate`), `roadmap.restoreTree` (`meta`, `node`, `edge`, `kind`) and `roadmap.restoreOverlay`
  (`progress`, `pointer`, `subtask`, `stepLink`, `stepNote`). A restored node life counts for *reach*, and a
  restored `visibility` for *Visibility*: Undo of a visibility is this generic restore.
- **Product inverses** (replica origin, `scopedEffects`, `inverse: true`, §6.4). Evidence that does not name
  what each lists → `invalid`; evidence that no longer holds, as the platform reads it (§6.4), skips whole. Past
  its own refusal, an Undo of a creation skips `scope-changed` while the owner's overlay of the roadmap it kills
  is past seq 0, read once step 8 holds that roadmap to die, or a step its death would kill stands.
  - `roadmap.undoCreateRoadmap {input: {tree}}` (`self/roadmap`, predicts `tree`): evidence proves the created
    record `tree` and the created scope `tree/<tree>`. A place → `not-a-root`. Then `tree` dies, as a root dies.
  - `roadmap.undoCreateSubtree {input: {tree, step, subtree}}` (`self/roadmap`, predicts `tree`, `node`):
    declares `tree` and `subtree` only where they stand (§6.1 step 8), so a reader's Undo is `forbidden` and
    an absent subtree is named nowhere. Evidence owns the step's `branch` and proves the created record
    `subtree` and its scope. `subtree` not placed at `{tree, step}` → `invalid`; its death's steps are read with
    `step` owning none. Then `subtree` dies, as any roadmap dies, and the step's `branch := null`, together
    (R-8).
  - `roadmap.redoCreateSubtree {input: {tree, root, step, subtree}}` (`self/roadmap`, predicts `tree`, `meta`,
    `node`, `kind`; `subtree` proposed): declares `tree` only where it stands, and `subtree`. Evidence owns the
    step's `branch` the Undo wrote. Then as `createSubtree` steps 5 and 6.

**What admission does not refuse:** a loop among links, two kinds of one hue, a pointer on a step that owns
a subtree (reading prefers the subtree). A device checks each before the gesture
(Roadmap on the sync engine §5).

**Gestures:** **Held** (9 s): delete a step, delete a roadmap, and remove a Coach record (`coachThread`,
`coachMessage`, `coachProposal`, `coachWriteFate`); a roadmap's delete removes, in its own hold, the conversations and
proposals about it and about every subtree under it, which the server's consequence then finds dead; a roadmap's
deletion is not undone once its hold ends. A reorder writes the moved step's or kind's `ord`, a key the product computes among one trunk
parent's steps or one roadmap's kinds.

**Codes** (§9.6), the registry's `codes`: `step-opens-a-tree` and `depth-limit` (`roadmap.createSubtree`),
`not-a-root` (a `visibility` written on a subtree, `roadmap.undoCreateRoadmap`, a person's delete of a
subtree's record), `turn-final` (a write of a Coach message the writer has ended).

### A.2 Gym

**Scope:** `self/gym`. **Device scope** `device/gym`, with rows keyed per session:
`movementOrder:<session>` (the live movement order, exercise ids), `movement:<session>` (the chosen
movement), `offer:<session>` (a pre-minted offer id) and `rack:<session>` (rack state); and the gym
Coach's `runningTurn` (the id of the Coach message whose turn this device is running, gym Coach §4.5),
`runningRound` (`{message, callId, bytesBefore}`: that turn's round in flight and the UTF-8 bytes of its
text before the round, Coach engine D-6) and `picture:<id>` (a `localOnly` picture held on this phone, gym Coach §9.3).
**Surfaces:** web, iOS, Android. Coach writes through its device's replica on each. MCP and the import door write
as the server (below).
**Adoption:** production tables are adopted in place (Appendix C).

Every minted type mints 16 base-62 characters and is seeded (D-8): a seed of at most 58 characters,
and `n ≤ 99 999`. Minted ids match `^[A-Za-z0-9_-]{8,64}$`, except `exercise` ids, which match
`^[A-Za-z0-9_-]{1,64}$`: seed exercise slugs such as `dip` are shorter. The seed exercises are a
catalog outside every scope (§0): each seed id is `foreign` to every account, as the binding's
`elsewhere` reports it (§2.3). **Primary types** (§9.2): `routine`, `session`, `set`, `note`,
`weighin`, `exercise`.

| Type | Identity | Life | Fields | Rules |
|---|---|---|---|---|
| `routine` | minted g | terminal, spent | lww: `name` 1–240 bytes, `position` an integer 0–2 147 483 647 (default 0), `entries` (`maxItems` 50 of {`exerciseId` (the only required key), `restSeconds` 15–900, `sets` (`maxItems` 20 of {`reps` 1–100, `weightKg` finite quantum 0.01})}); lww server: `revision` 1–2 147 483 647; const server: `createdDoor` ∈ {mcp, ask}, `createdEntries` 0–2 147 483 647 | `entries` holds one entry or more, and an entry's `sets`, when present, one set or more (`invalid`), and its targets meet the load bound and the load floor: an absent `sets` is the open line, a set's absent `reps` is max and its absent `weightKg` last time's, and an absent `restSeconds` the lifter's rest target. Editor save guards the fields it writes. Changing `name` or `entries` supersedes its pending proposals, every door's, with no `supersededBy`. Delete kills its proposals and writes `routineId = null` on its sessions. `createdDoor` is the agent door that created it, unset for the lifter's hand. R118: server-authored revision and original entry count; an ask create also writes the independent `routineCreation` snapshot below. |
| `routineCreation` | keyed string, same id pattern as routine; no ref | none | const server: `snapshot` JSON | R118: exact immutable Coach creation receipt, in `gym_routine_creations`; survives routine/conversation deletion, purged only with its account. Not a primary type. No public writer. |
| `exercise` | minted g | terminal, spent | lww: `name` 1–240 bytes; const: `pattern` ∈ {squat, hinge, press, pull, carry, core, isolation}, `equipment` ∈ {barbell, dumbbell, machine, cable, bodyweight, kettlebell, other}, `stepKg` 0.01–99.99 quantum 0.01; lww server: `aliases` (`maxItems` 5 of 1–240 bytes) | Never deleted (a delete is `invalid`). A create carries `stepKg` (`invalid` otherwise). A change of `name` writes `aliases :=` the name it replaced, then the aliases less that name and the new one, the first 5: newest first, so the name it holds is never an alias. |
| `exerciseName` | keyed (`ref<exercise>`: a seed, or a custom movement of the account) | none | lww, each optional: `name` 1–240 bytes, `equipment` (the `exercise.equipment` enum), `loadCount` integer 1–2; lww server: `aliases` as an exercise's | The account's name and loading for a movement. Keyed by a seed: `name` unset reads as the seed's own name, a seed renamed back to it holds it, and a change of the displayed name writes `aliases` as an exercise's rename does. Keyed by a custom movement alive in the joined rows, stored or created in the same intent: only `equipment` and `loadCount`; a `name` → `invalid`, since a custom movement's name and aliases live on its `exercise`. Keyed by any other id → `invalid`. A null register → `invalid`. `loadCount` counts only for `dumbbell` equipment. |
| `session` | minted g | terminal, spent | lww: `plan` {`routine` ≤240 bytes, `entries` as a routine's `entries`} or null; lww server: `routineId` `ref<routine>` or null, `startedAt` an epoch ms, `finishedAt` an epoch ms, `closedBy` ∈ {finish, stale}, `displayName` ≤240 bytes or null, `planRevision` 1–2 147 483 647 (unset reads 1); const server: `historyRoutineId` (the routine it started from, kept after that routine's death), `routineRevision` (that routine's `revision` when the start took its plan) | Created only by commands. At most one session with `finishedAt` unset per account. `closedBy` is unset while `finishedAt` is, and on a session finished before gym recorded who closed it (Appendix C), which every rule reads as `finish`. A delete of a session whose `finishedAt` is unset is refused `session-open`, unless its last activity is 4 h or more before `serverNow`. Delete kills its sets and its workout proposals. `plan` is the workout's plan: the routine's name and entries as the start took them, then as the lifter and applied workout proposals revise it (plan rules below). Editor save guards it. |
| `set` | minted g | terminal, spent | `sessionId` const `ref<session>` parent; `exerciseId` const `ref<exercise>`; `setNumber` serial 1–2 147 483 647, next `[sessionId, exerciseId]`; lww: `weightKg` finite quantum 0.01, `reps` 1–500, `note` ≤4000 bytes, never null, `completedAt` an epoch ms | Set rules below. |
| `note` | minted g | terminal, spent | lww: `title` 1–60 chars, `body` ≤500 bytes, `ord` (D-25); lww server: `updatedAt` epoch ms ≥0 | Cap 10. Editor save guards the fields it writes. Client-derived `position` is the dense rank from 0 of `(ord, id)` among alive notes. R118 `updatedAt` is its content admission time; reorder leaves it alone. |
| `weighin` | keyed (local date `YYYY-MM-DD`) | yes, spent; `wholePut` | lww: `kg` 20–400 quantum 0.01, `recordedAt` an epoch ms | `check` refuses an alive put of a day later than the day after `serverNow`'s UTC date with `bad-instant`. A weigh-in is one fact (§2.4): each put writes `kg`, `recordedAt` and presence at one stamp, so the newest stamp wins whole, and a newer put than a delete, held or not, keeps the weigh-in. A replica writes `recordedAt` from the read-and-commit function's `now`. No server-origin door writes a weigh-in. |
| `prefs` | singleton | — | lww, with registry `default`s (§2.4): `units` ∈ {kg, lb} (kg), `restSeconds` 15–900 or null (null), `restSound` (true), `confirmHaptic` (true), `confirmSound` (false) | Phones edit `units`, `confirmHaptic`, `confirmSound`; the web edits those it draws, `units`, and `restSeconds` and `restSound` (WD10). |
| `proposal` | minted g | terminal, spent | const: `routineId` `ref<routine>`, not a parent; `intent` ∈ {revise, remove}; `proposedName` ≤240 bytes; `summary` ≤400 bytes; `changes` (`maxItems` 100 of {`kind` ∈ {kept, added, removed, retargeted}, `exerciseId`, `before`, `after`}, each side {`sets`, `restSeconds`} as a routine entry's); `door` ∈ {ask, mcp}; `connection` ≤128 bytes; `agent` ≤64 chars; const server: `baseRevision` 1–2 147 483 647, `baseName` ≤240 bytes, `changeCount` 0–2 147 483 647; lww server: `threadId` `ref<thread>`, not a parent, or null, `state` ranked (pending 0; applied, dismissed, superseded 1; unset reads `pending`), `supersededBy` (the proposal that replaced it), `settledAt` an epoch ms | Rules: [gym Coach](mobile/gym_coach.md) §9.2, §11. `changes` lists the lines the routine takes on, in order, then the lines it drops; `before` is on kept, removed and retargeted lines, `after` on kept, added and retargeted ones. A replica's create requires `door = ask`, and `connection` and `agent` empty or unset (`invalid`), and carries a guard (D-19) on every routine register its content is based on, `entries` and `name`, at the stamps it read; a moved stamp → `stale`. For a replica create, `check` requires both guards to match the joined routine registers (`invalid` otherwise). For every create, it matches each proposed line to the first unmatched base line of the same exercise; equal sides are `kept`, unequal sides `retargeted`, unmatched proposed lines `added`, then unmatched base lines `removed` in base order. The supplied changes must equal this diff. A revision leaves 1–50 entries, a name that is not blank (below) and no empty set scheme, and meets the load bound and the load floor; a removal leaves no proposed entries. A create whose `routineId` is absent, `foreign` or dead → `unknown-record`. A create supersedes the pending proposal of the same `(routine, door, connection)`: `state = superseded`, `supersededBy :=` the create's id, `settledAt := serverNow`, written before the new proposal is inserted; at most one is pending per `(routine, door, connection)`. R118 freezes `baseRevision`, `baseName` and `changeCount` at creation from the joined routine; later settlement never rewrites them. |
| `workoutProposal` | minted g | terminal, spent | const: `sessionId` `ref<session>`, not a parent; `summary` ≤400 bytes; `changes` as a proposal's; `door` ∈ {ask, mcp}; `connection` ≤128 bytes; `agent` ≤64 chars; const server: `baseRevision` 1–2 147 483 647 (the plan revision it was based on), `changeCount` 0–2 147 483 647; lww server: `threadId` `ref<thread>`, not a parent, or null, `state` ranked as a proposal's, `supersededBy`, `settledAt` an epoch ms | A change to an open workout's plan Coach proposes ([gym Coach](mobile/gym_coach.md) §5 G-4): the whole plan, as a diff against the plan as it stands. No MCP tool proposes one, so no writer sends `door = mcp` (gym Coach §0). A replica's create requires `door = ask`, and `connection` and `agent` empty or unset, and carries a guard (D-19) on its session's `plan` at the stamp it read (`invalid` otherwise; a moved stamp → `stale`). For every create, `changes` must equal the proposal diff against the session's `plan.entries` (`invalid`), and the document it proposes, every line but the removed ones, meets the plan rules a plan write does, the load bound and the load floor. A create whose session is absent, `foreign` or dead → `unknown-record`; whose session has no plan → `invalid`; whose session is finished or 4 h past its last activity → `session-finished`. A create freezes `baseRevision := planRevision` and `changeCount` (R118's count of the diff, with no name term), and supersedes the pending workout proposal of the same `(session, door, connection)`: `state = superseded`, `supersededBy :=` the create's id, `settledAt := serverNow`. A net change of its session's `plan` supersedes every pending workout proposal of that session, every door's, with no `supersededBy`. Its session's death kills it. |
| `thread` | minted g | terminal, spent | const: `title` 1–8 000 bytes | A Coach conversation ([gym Coach](mobile/gym_coach.md) §9.1): `title` is the first text message verbatim, or `Photo`. A create carries `title` (`invalid` otherwise). Delete kills its messages and writes `threadId = null` on every `proposal` and `workoutProposal` naming it. Not a primary type. |
| `message` | minted g | terminal, spent | const: `threadId` `ref<thread>` parent; `role` ∈ {lifter, coach}; `replica` (the writer's replica id, D-3); `pictures` (`maxItems` 1 of {`id`, `mediaType` 1–255 bytes, `localOnly`}); `at` an epoch ms. lww: `text` ≤131 072 bytes; `truncated`; `receipt` ≤16 384 bytes of JCS; `calls` ≤32 768 bytes of JCS. `state` ranked (running 0; interrupted 1; completed, declined, failed, stopped 2; unset reads `running`) | One message of a conversation (gym Coach §9.1): the id of a Coach message is its turn id. A create carries `role` and `at` (`invalid` otherwise). A lifter message carries `threadId`, `role`, `text`, `pictures` and `at` only: a delta writing `replica`, `state`, `truncated`, `receipt` or `calls` on it → `invalid`, and its `text` is at most 8 000 bytes (`MAX_QUESTION_BYTES`; `invalid`). A Coach message's create carries `replica` (`invalid` otherwise). The `calls` and `receipt` a delta writes take the shapes of `packages/api-contract/gym/domain/coach-message.schema.json` (`invalid` otherwise), checked before finality. A writer's terminal state beats `interrupted` whatever the stamps (`joinRanked`). Once the stored `state` is a writer's terminal state, a delta writing `state`, `text`, `receipt` or `calls` → `message-final`; `truncated` and a delete stay admitted. |

**R118 — metadata and REST parity.** Today's behaviour and design canon bind gym's registry.
The adopted columns already hold the facts below; the wire carries them as ordinary stamped
fields in `f`, using existing `lww` and `const` joins (§3.2). There is no new projection wire or
field kind. All seven additions are **(b) registry fields**, server-authored and read-only to
clients. A public replica delta writing one is `invalid`; a server-origin door MUST NOT supply
one either. The binding computes them in `check`, in the admitting transaction, before hashing
the final rows. An independent `routineCreation` has no life or reference to a live routine;
the binding refuses every public delta of that type, including an empty delta. Its absent
`primary` declaration means it does not change `holdsRecords`.

| Fact | Wire field / merge | Authority and writes |
|---|---|---|
| Routine concurrency revision | `routine.revision`, integer 1–2 147 483 647, server `lww` | Create sets 1. One admitted net change of `name` and/or `entries` adds 1 exactly once, including `gym.applyProposal` revise. Position-only writes, equal-value restamps, losing writes, refused intents and receipt replays add nothing. At the integer ceiling a document change is `invalid`; never wrap. Project every joined routine's final revision before freezing any same-intent proposal. |
| Original line count | `routine.createdEntries`, integer 0–2 147 483 647, server `const` | Every successful routine create, through any door, sets the joined creation `entries.length`. Edits, apply, reorder and retries leave it alone. Historical SQL NULL leaves the register absent, with no default; REST omits `history.created.movements` in that case. |
| Original Coach routine | `routineCreation.snapshot`, JSON, server `const` | An ask routine create writes this independent keyed record in the same intent and seq. Historical and new snapshots share one shape: the exact REST `toJson(Routine)` response at creation, with id, name, position (default 0), revision 1 and entries numbered from 1. No command sets it; `gym.applyProposal` edits/deletes an existing routine. Manual/MCP creates have no snapshot. Edits and routine/conversation death preserve it; account purge removes it. It is the engine view of the existing `gym_routine_creations.routine`, not a duplicate receipt table. |
| Frozen base revision | `proposal.baseRevision`, integer 1–2 147 483 647, server `const` | Every proposal create freezes the joined routine's final revision after all same-intent routine changes. `gym.applyProposal`, `gym.dismissProposal`, supersession and receipt replay leave it alone. |
| Frozen base name | `proposal.baseName`, string ≤240 UTF-8 bytes, server `const` | The same create freezes the joined routine's name. Empty historical values remain readable; no default or substitution of today's name. Settlement never writes it. |
| Apply count | `proposal.changeCount`, integer 0–2 147 483 647, server `const` | The same create freezes the store's count against that joined base. Count every non-`kept` diff row, add one when `baseName ≠ proposedName`, and add one for each `kept` row that moved: visit kept/retargeted rows in proposed order, matching each to the first unmatched base entry of the same exercise. A row at the same place in the base and the proposal never moved; a row that crosses one of those moved; of the rest the longest run in base order stands, the one whose places come first of equal runs, and every other row moved. Added and removed rows take no part in the order, though the places count them. It is the number a card, a sheet and a receipt say. Settlement and replay preserve the count. |
| Note content time | `note.updatedAt`, integer epoch ms ≥0, server `lww` | A note create or an admitted net title/body value change writes `serverNow`, including Coach's appended note. Ord-only reorder, equal content, losing writes and retries preserve it. No gym command sets it. Its stamp is the ordinary §10.3 server stamp, not the time value; `ru` still describes every envelope change. |

**(a) Exact client derivations.** Note position is the zero-based index after sorting alive notes
by `(ord, id)` in byte order; no position field is added. Routine creation chronology and
proposal `createdAt` use their confirmed `rc`, which adoption retains from `created_at`.
The movement count on an immutable Coach creation receipt is `snapshot.entries.length`; this
does not supply an unknown routine-history count. The six scalar facts above cannot be derived
from today's wire: a pull seq or register stamp is not a routine revision or a frozen base;
current entries/name are not their original values; the diff omits the frozen base ordering
needed to count a move; and reorder changes `ru` while preserving note content time.
No missing fact uses **(c) a separate server-derived read projection**: server computation is
carried by these existing field primitives, so pulls, command results, live reads and caches
share the same authoritative values and digest.

Clients render these fields from confirmed records, retain them through storage/restart and
display missing historical values as absent. They MUST NOT invent metadata in predictions,
restamp server fields or use a creation snapshot's administrative `rc` as a historical creation
date. Public write maps do not claim the binding's metadata fields. The scalar names match
`web/src/products/gym/domain/trainingHistory.js`; creation receipts read the independent record by the
routine id, including when that routine is spent.

**Evidence:** [gym architecture §§3.7–3.9](../../backend/products/gym/ARCHITECTURE.md),
[stored columns](../../backend/db/schema.sql) (`gym_routines`, `gym_proposals`, `gym_notes`,
`gym_routine_creations`),
[TypeStore reads/writes](../../backend/products/gym/sync/PgGym.cpp),
[count and revision rules](../../backend/products/gym/sync/GymRules.cpp),
and [nullable history count and creation replay](../../backend/products/gym/adapters/postgres/PgProgramRepository.cpp).
`packages/api-contract/gym/domain/training-reads.json` includes the 36 captured read cases; the
web, Swift and Kotlin domain suites claim them alongside training-rule regressions.

**Coach conversations** (gym Coach §9.1) are the engine records `thread` and `message` above, bound
by the gym binding (§2.4) and stored in `gym_threads` and `gym_messages`. The server Coach's conversations were not
adopted, and are deleted with it. The `threadId` of a
proposal or a workout proposal is a `ref` from version 17, a plain string of the same shape at 16, and no parent, so a
proposal may name a conversation that no longer exists, as one minted before the server Coach closed does. A `thread`
death admits `threadId = null` on every proposal and workout proposal that names it, by consequence.

**Cross-record checks** read stored records with the intent’s joined records and earlier staged
consequences over them. Consequences run in intent order. A routine’s death clears `routineId` on
sessions created by the same intent, retaining their `plan` and `historyRoutineId`. For
same-key proposal creates, each supersedes stored and earlier created pending proposals; the last
create is pending.

**Whole creates** (`check`, from version 17). A create carries every register gym reads its record by: a routine's
`name` and `entries`; an exercise's `name`, `pattern`, `equipment` and `stepKg`; a session's `startedAt`; a set's
`sessionId`, `exerciseId`, `weightKg`, `reps` and `completedAt`; a note's `title`; a proposal's `routineId`, `intent`,
`door` and `changes`; a workout proposal's `sessionId`, `door` and `changes`; a thread's `title`; a message's
`threadId`, `role` and `at`. One that lacks any is `invalid`, a set that lacks its `exerciseId` but not its `sessionId`
`unknown-exercise`, record by record in intent order and before every other rule of `check`. Version 16 asks only for
those the table names.

**Display names.** `routine.name`, `exercise.name`, `exerciseName.name`, `note.title` and a revision's
`proposedName` are blank when they hold nothing but whitespace, the set §6.11 tokenises on. A create
or a write setting a blank name register is `invalid`, including a newer stamp carrying the same
blank value, whoever writes it. Clients trim before they write; admission keeps a name as it arrives.
A historical blank name stays readable and permits writes to other fields. A revision proposal
may replace it with a valid name, and a removal proposal may retain it. Neither proposal validates
the historical `baseName` as a new name.

**Plan rules** (`check`). A delta writing a session's `plan`, from either origin:
- from a replica, carries a guard (D-19) on that `plan` at the stamp it read → otherwise `invalid`;
  a moved stamp → `stale`;
- writes a plan over a stored plan, keeping its `routine` → a null on either side, or another
  `routine`, → `invalid`;
- writes an open session that is not 4 h or more past its last activity → otherwise
  `session-finished`;
- leaves no entry with an empty `sets` (`invalid`), names only seeds and the owner's movements
  (`unknown-exercise`), and adds no second entry of a movement the stored plan held once or not at
  all (`invalid`): a plan the routine froze keeps its repeated entries.

A net change of `plan`, whatever wrote it (a delta or `gym.applyWorkoutProposal`), keeps, for every
movement with an alive set in the session among the joined records, the entries naming it, in their
order, equal (JCS) to the stored plan's; otherwise → `plan-logged` with detail `{exerciseId}`, the
first such movement in the order the stored plan, then the new one, name movements. A movement with
a logged set keeps its plan; its entries may move. So an apply whose intent also logs a set on a
movement the proposal changes is `plan-logged`.

A net change of `plan` (a delta's or `gym.applyWorkoutProposal`'s) writes `planRevision :=` the stored
revision, 1 when unset, plus 1, and supersedes the session's pending workout proposals. An equal-value
restamp, a losing write and a replayed apply add nothing. At the integer ceiling a plan change is
`invalid`. A start freezes no revision: a session's `planRevision` stays unset until its plan first
changes.

**Load floor** (`check`). A barbell, or dumbbells counted as a pair, takes no target below 0 kg; every
other loading keeps its sign, an assisted machine's included. A movement's loading is read from the
joined records: `equipment` is its `exerciseName`'s, else its `exercise`'s, else its seed's; it counts
as a pair unless its `exerciseName.loadCount`, else its seed's, is 1. A write of targets meets the
floor on every entry whose `sets` (absent reads null) no entry of the same movement held before it:
an entry whose set has `weightKg < 0` on a floored movement → `invalid`. So a scheme the write leaves
as it stood keeps what it held. It applies to a routine create (nothing held before) and a change of
its `entries` (the stored entries held before), `gym.applyProposal`'s write included; to a proposal or
workout proposal create, its document against its base; and to `gym.applyWorkoutProposal`, its
document against the session's plan. A lifter's own plan write is not floored.

**Load bound** (`check`). Every load a write sets lies within −2000…2000 kg; past it → `invalid`. A set meets
it when created or when the write changes its `weightKg`, a set `gym.importSession` or `gym.correctSession`
writes included, whatever the import's origin; a set whose load the write leaves alone keeps it. A write of
targets meets it as it meets the floor, on every entry whose `sets` no entry of the same movement held before
it, so an entry the write leaves as it stood keeps what it held: a routine create or `entries` change,
`gym.applyProposal`'s write included; a proposal or workout proposal create, its document against its base;
`gym.applyWorkoutProposal`, its document against the session's plan; and a lifter's own plan write, its plan
against the stored one. `gym.start` freezes a routine's entries as they stand. The registry states no bound,
so a load stored past it reads as it stands.

**Set rules** (`check`):
- A supplied or automatically assigned `setNumber` outside 1–2 147 483 647 → `invalid`. The
  automatic next number uses stored alive sets and earlier numbered new sets, including a stored
  set deleted by this intent. A next number above the maximum is refused before storage.
- A set create that is not a command's (`gym.importSession` and `gym.correctSession` create sets in
  finished sessions):
  - an open session admits it;
  - a session with `finishedAt` set and `closedBy` other than `stale`, unset included →
    `session-finished`;
  - a session closed as `stale` admits it iff `completedAt ≤ finishedAt + 4 h`, and then sets
    `finishedAt := max(finishedAt, completedAt)`. Otherwise → `session-finished`.
- A set update or delete is admitted whatever its session's state, and moves no `finishedAt`: a
  lifter fixes and deletes sets of a finished workout.
- Only a command moves a standing set's `completedAt`: a delta that writes it → `invalid`.
- Every exercise reference (a set's `exerciseId`, a routine or plan entry's `exerciseId`, a command's set)
  must be a seed or the owner's; otherwise `unknown-exercise`.

**Commands.** `gym.closeStale` (`beforePull`, §2.4) runs first inside `gym.start` and
`gym.importSession`, before every pull of an existing `self/gym`, and, when the open session has gone
stale, before the server reads that settle staleness ([gym ARCHITECTURE](../../backend/products/gym/ARCHITECTURE.md)
§4.2 lists them); a read with nothing stale admits nothing.
It is the only writer of `closedBy = stale`.

- **`gym.start {id: ref<session>, routineId?: ref<routine>, startedAt: time, joinOpenSession}`.**
  A client sends `joinOpenSession: false`, and refuses its own start while a session it draws is open over the sets it
  stores, a set held for deletion included (the gym domain's `StartSession`), so a start that loses a race with another
  device's is refused `session-open`, the sets logged under it folded into that notice. The server's own doors join by default ([gym ARCHITECTURE](../../backend/products/gym/ARCHITECTURE.md) §3.2).
  1. A start receipt for `id` (the session it created or joined) names a session; with none, the
     caller's own session under `id`, alive or dead, does → ok. While that session is alive, the
     write map carries it with its `born`, and `from: id` if it is a different session.
  2. An open session `o` exists: with `joinOpenSession` → ok, a receipt, and the write map
     `{session, o.id, from: id, born: o.born}`; otherwise → `session-open`.
  3. Otherwise create the session with a receipt, taking `plan` from the routine's `name` and
     `entries` and writing `historyRoutineId := routineId` and `routineRevision :=` the routine's
     `revision` when it has one. A routine the owner cannot read gives `plan = null` and
     `routineId = null`.

  Predicts the session `{id, born, startedAt, routineId}`, with `plan` composed from the drawn
  routine. A replay whose receipt names a dead session writes nothing; the predicted session stays
  drawn until its entry resolves (§7.5 step 2).
- **`gym.importSession {id: ref<session>, routineId?, startedAt: instant, finishedAt: instant, sets}`.**
  Creates a finished session (`closedBy = finish`) and its sets, with no join. `sets` holds at most
  200 sets, each `{id, exerciseId, weightKg, reps, note?, completedAt}`, with a set's
  bounds and quanta. A set's `completedAt` is an integer epoch ms inside a `json` argument, not an
  `instant`, so §6.1 step 2 does not bound it: the command's check does (`bad-instant`).
  - An import receipt for `id`: equal raw arguments → ok, its session alive or dead; different →
    `payload-conflict`. The caller's own session under `id` that no import created →
    `payload-conflict`.
  - `foreign` → `id-taken`.
  - Two sets with one id → `invalid`.
  - `finishedAt < startedAt`, `finishedAt > serverNow`, or a set outside `[startedAt, finishedAt]`
    → `bad-instant`.
  - The interval crosses another finished session → `session-overlap`, with detail `{sessionId}`
    naming the earliest it crosses, a span being `[startedAt, max(finishedAt, startedAt + 1))`.
  - The routine's plan, `historyRoutineId` and `routineRevision` as a start takes them; a routine the
    owner cannot read → `plan = null` and `routineId = null`.

  Sets are numbered in argument order. Predicts the session and its sets.
- **`gym.correctSession {sessionId: ref<session>, requestId, startedAt: instant, finishedAt: instant, routineName, sets, preserveOtherSets?}`.**
  Each set is `{id, exerciseId, setNumber, weightKg, reps, note?, completedAt}`, with a set's
  bounds and quanta, its `completedAt` bounded by the command's check as `gym.importSession`'s is. `requestId` matches the gym id pattern, and `routineName` is ≤240 bytes or
  null. It corrects a finished workout; `preserveOtherSets` is an optional boolean, default false:
  - The session is alive and the owner's; otherwise `unknown-record` or `record-dead`.
  - The `requestId` was applied to it with equal arguments → ok; otherwise → `payload-conflict`.
  - Its `finishedAt` is unset → `session-open`.
  - 1–200 sets with unique ids; set numbers 1–2 147 483 647 and unique per movement; every instant within
    `[startedAt, finishedAt]` and not in the future → otherwise `bad-instant` or `invalid`.
  - Crossing another finished session → `session-overlap`.
  - An existing set whose `exerciseId` changes → `invalid`. Set numbers are taken as given, and a
    kept set takes its `completedAt`. An omitted `note`
    keeps its value. Unnamed prior sets die unless `preserveOtherSets` is true, which
    leaves those rows unchanged. Their numbers must not collide with named sets, and their times
    must remain within the interval; the 200-set limit applies only to the argument. A reused or spent set id → `id-taken` or
    `id-spent`.
  - `startedAt`, `finishedAt`, `closedBy := finish`, and `displayName := routineName`.

  Predicts the session and its sets.
- **`gym.finish {sessionId: ref<session>, finishedAt: time}`.**
  - Absent or `foreign` → `unknown-record`; dead → `record-dead`.
  - The finish lands at `l = max(finishedAt, a)`, `a` the session's last alive set's `completedAt`
    (its `startedAt` when it has none): a `finishedAt` the clamp brought down to `serverNow` (§6.1)
    never lands before a set a clock ahead of the server stamped, or before a start one named.
  - `l` zero or before `startedAt` → `bad-instant`.
  - Unfinished → `finishedAt := l`, and `closedBy = finish`.
  - Closed `stale` at `f` → `closedBy = finish`, and `finishedAt := f` if `l > f + 4 h`,
    else `max(f, l)`.
  - Closed `finish`, or finished with `closedBy` unset → ok.

  Predicts `finishedAt` and `closedBy`.
- **`gym.applyProposal {proposalId: ref<proposal>}`.**
  - A durable receipt for this account and proposal → ok, with no new writes and an empty write
    map, before identity or guard checks. Every successful apply stores that receipt in the same
    transaction as its effects. It survives proposal/routine death, replica changes and restores;
    only account deletion removes it. An accepted removal must never become a refusal on replay.
  - Without a receipt: absent or `foreign` → `unknown-record`; dead → `record-dead`.
    `applied` → record the receipt and answer ok.
  - `dismissed` → `proposal-settled` with detail `{state}`; `superseded` → `proposal-superseded`
    with detail `{reason}`; pending while `routine.revision ≠ baseRevision` →
    `proposal-superseded` with detail `{reason: routine-changed}`. The refusal changes no state;
    the proposal remains pending and `settledAt` is unchanged.
  - Otherwise `state = applied` and `settledAt := serverNow`, and the routine takes the proposal's
    document: `name := proposedName` and `entries :=` its changes but the removed ones, in order,
    each `{exerciseId, …after}`; a removal kills the routine.
  - `reason`: `replaced` when `supersededBy` is set; otherwise `routine-changed` when
    `routine.revision ≠ baseRevision`; otherwise `superseded`, a proposal superseded before gym
    recorded why (Appendix C).

  Predicts both.
- **`gym.dismissProposal {proposalId}`.** Absent or `foreign` → `unknown-record`; dead →
  `record-dead`. `dismissed` → ok; `applied` → `proposal-settled` `{state}`; `superseded` →
  `proposal-superseded` `{reason}`; otherwise `state = dismissed` and `settledAt := serverNow`, with
  no revision check. Predicts `state`.
- **`gym.applyWorkoutProposal {proposalId: ref<workoutProposal>}`.**
  - A durable receipt for this account and workout proposal → ok, with no new writes and an empty
    write map. Every successful apply stores that receipt in the same transaction as its effects.
  - Without a receipt: absent or `foreign` → `unknown-record`; dead → `record-dead`. `applied` →
    record the receipt and answer ok. `dismissed` → `proposal-settled` with detail `{state}`.
  - Otherwise, the first `reason` that holds → `proposal-superseded` with detail `{reason}`, changing
    no state: `replaced` when `supersededBy` is set; `workout-finished` when its session is finished
    or 4 h past its last activity; `workout-changed` when it is superseded, or its session's
    `planRevision` (1 when unset) ≠ `baseRevision`; `workout-moved` when the plan it proposes changes
    the entries of a movement logged since (the plan rules' logged-movement test).
  - Otherwise `state = applied` and `settledAt := serverNow`, and the session takes the proposal's
    document: `plan := {routine: plan.routine, entries:` its changes but the removed ones, in order,
    each `{exerciseId, …after}}`. The plan change moves `planRevision` and supersedes the session's
    other pending workout proposals (plan rules). The document meets the load bound and the load floor
    against the plan (`invalid`). The routine is never written.

  Predicts both.
- **`gym.dismissWorkoutProposal {proposalId}`.** Absent or `foreign` → `unknown-record`; dead →
  `record-dead`. `dismissed` → ok; `applied` → `proposal-settled` `{state}`; `superseded` →
  `proposal-superseded` `{reason}`, its reason as an apply's; otherwise `state = dismissed` and
  `settledAt := serverNow`, with no workout check. Predicts `state`.
- **`gym.closeStale`** (server-internal). An open session whose last activity (its last set's
  `completedAt`, else `startedAt`) is at least 4 h before `serverNow` gets
  `finishedAt := last activity` and `closedBy = stale`.

**Client stale rule.** In `drawn`, an unfinished session whose last activity is at least 4 h before
`physNow()` is drawn closed. `liveHint` is true while `drawn` holds an unfinished session that is not
stale. Logging after a stale close issues a new `gym.start`.

**Gestures:**
- **Held:** delete set, delete routine, discard session, delete note, delete weigh-in.
- **A reorder** writes the moved note's `ord`, or a routine's `position`.

**Projections outside synced fields:** note `position` is client-derived (R118 above); set revisions
(what a correction or a delete replaced). A session's death also deletes its workout share, which is outside the engine (§0).

**Server-origin doors.** MCP and the import door (`POST /v1/gym/sessions/import`) admit as
server origins (§6.3, D-23). [Gym ARCHITECTURE](../../backend/products/gym/ARCHITECTURE.md)
states how each builds its intents, what its builders read under the scope lock and answer without
admitting (a start whose clock is ahead, a start under a discarded session's id, a discard of an
unfinished session, a replayed create, a Coach note save the notes already hold), and how it
presents replies and translates refusals.

**Codes** (§9.6), the registry's `codes`: `payload-conflict` (`gym.importSession`,
`gym.correctSession`), `session-finished` (the set rules, the plan rules, a workout proposal), `session-open` (`gym.start`,
`gym.correctSession`, a delete of an unfinished session), `session-overlap` (`gym.importSession`,
`gym.correctSession`), `unknown-exercise` (the set and plan rules), `bad-instant` (the commands; a weigh-in's
future day), `proposal-settled` and `proposal-superseded` (`gym.applyProposal`,
`gym.dismissProposal`, `gym.applyWorkoutProposal`, `gym.dismissWorkoutProposal`), `message-final` (a
write of a Coach message's `state`, `text`, `receipt` or `calls` after its writer ended the turn),
`plan-logged` (a plan write or a workout proposal that changes a logged movement's entries).

### A.3 Journal

**Scope:** `self/journal`. **Surfaces:** web, iOS.
**Adoption:** the existing page and revision tables, in place (Appendix D).
**Primary types** (§9.2): `page`. `journalState` never makes an account hold pages.

| Type | Identity | Life | Fields and rules |
|---|---|---|---|
| `page` | keyed (writer's local Gregorian day `YYYY-MM-DD`, years 0001–9999) | none; `visibleWhen: [body]` | server-written: `body` text ≤131 072 UTF-8 bytes; lww `mood`, `energy` integers 0–10 or null, `source` ∈ {typed, spoken}, `documentStamp` `{ms, counter, actor}` below, and from version 17 `clearedOver`, such a stamp or null (**What a clearing had seen**, below). Written only by the two commands. A persisted blank row is an invisible ordering marker retained in sync and HLC delta feeds; ordinary page reads and exports omit it. There is no page delete command: a page is deleted by saving it emptied (Deletion below). |
| `journalState` | singleton `journalState` | none | client-written ranked `placeholder`, `privacyLine`, `firstPage`, `scales`, each pending (rank 0) or retired (rank 1), default pending. They only retire; a lower-ranked write cannot bring an invitation back. Not primary. |

**Page checks.** `check` refuses a page write not generated by its commands with `invalid`, from
either origin. A day must actually exist in the Gregorian calendar, including century leap rules;
shape alone is insufficient. Body bytes are verbatim: no trim, NFC, title or markdown conversion.
U+0000 follows the engine's intent rule. Null means unanswered; zero is an answer. Engine arguments
are strict.

**Content stamp.** `documentStamp` is the full journal HLC as product data: unsigned safe `ms`,
unsigned 32-bit `counter` and 1–64 printable ASCII bytes of `actor`, with `{ms: 0, counter: 0,
actor: ""}` also allowed. Actors may contain `:`. Compare it lexicographically by ms, counter,
then actor, exactly as D-1; it is never an envelope stamp. Future content stamps are allowed. No
engine HLC, `hlcHigh`, `admittedHigh`, recovery or digest clock observes this value. The
native journal keeps a separate durable content clock, shared by its writers: observe the current
page's content stamp, take the maximum of it, that clock and the commit's `now`, and tick with the
writer's actor. Carry a counter overflow into ms; exhaustion of safe ms is a local save failure
that keeps the writing. Persist its new clock only with the successful local commit. Its content
stamp stays unchanged through transport retries, re-identification and envelope restamping.
The clock's pair is the registry's `device/journal` row `contentClock`, `localOnly`, committed
with the command. Its replica lifecycle is §7.10; it is distinct from the install's ink preference.

**`journal.savePage`** (`day`, `body`, `mood`, `energy`, `source`, `stamp`, and from version 17 `over`), both origins:
1. Validate in this order, the first that fails deciding: a day that does not exist → `invalid`; a raw body over the
   text cap → `too-large`; an invalid content stamp → `invalid`; an `over` that is neither null nor a valid content stamp →
   `invalid`. An over-long body with an invalid stamp is `too-large`, and so is one whose stamp would lose.
2. If a standing page has a content stamp ≥ `stamp`, answer `ok` with no writes: the whole stored
   page wins, including on a tie. No revision, receipt time or watcher changes. From version 17 a clearing also writes
   nothing over a page it was not made on, and a cleared page stands only against what its clearing had seen (below).
3. For a blank body under §6.11's whitespace set, use body `""`, null scales and source `typed`.
   Otherwise preserve all document bytes. Write all four document fields and `documentStamp` together. The lattice fields take
   one fresh server envelope stamp, and body is an internal replacement (§6.4), never diff3, with
   `archiveNonempty = true`. Even a scale-only save over nonempty body
   archives that body's head and gives the replacement a new rev. The replacement uses
   `archiveNonempty = true` and metadata holding the outgoing content stamp and `superseded_at`.
   A save that leaves the page with no writing keeps no revision of its day (**Revisions**, below).
   The write map names the new
   lattice stamps. `apply` sets the legacy stamp columns to the content stamp and `updated_at` to
   server time, in the same transaction as the row and digest; those columns are projections, not
   additional lattice truth. After commit, notify the existing page watcher with the winning page
   exactly once per accepted save; a no-op announces nothing.

**What a clearing had seen.** A clearing is a save with a blank body. From version 17 it erases only what its device had
received, whichever reaches the server first, the clearing or the words. For this every save names in `over` the content
stamp of the page it was written on, null where its device held none.
- *The words first.* A clearing empties a page that holds text only where that page's content stamp is `over`. Otherwise it
  answers `ok` with no writes, as a save that lost does: the page and its revisions stay, nobody is told, and the pull brings
  the page back.
- *The clearing first.* The blank page keeps in `clearedOver` the content stamp of the page it was made on. On a day without a
  page that is `over`, or the unset stamp `{0, 0, ""}` for null. Step 2 then holds a save with writing against `clearedOver`,
  not against the blank page's own stamp. A save at or below it loses, as it would have lost to that page. One above it was
  not seen, so it is written, and the day comes back whole, with whatever deleted text that save still holds.
- *The page that comes back* carries the save's own content stamp, though the clearing's is higher. So the day ends with one
  page in either order. The clearing sent again names another page, and the save sent again ties: neither writes. A third
  device's waiting save meets that save alone, and the later of the two stands. The next delete is made on this page, names
  its stamp and erases it.
- A clearing over a blank page has seen no more than a blank page: it moves the marker and leaves `clearedOver` as it was, and
  so does a claim that leaves the page blank. A page with writing holds null.
- A blank page without one was cleared up to version 16, on the server or before the move. It says nothing of what it had seen,
  so it stands against every save written before it, as it did there; a later clearing puts its stamp in `clearedOver`.
- Between saves with writing nothing changes: the later content stamp stands, whatever `over` says. So a save still takes the
  place of a page its device had not received, and that page's words are then older versions of the new one, which a delete of
  it erases with the rest. That is the one way left in which a delete takes words its device never received.

**`journal.claimPage`** (`day`, `body`, `mood`, `energy`, `source`, `claimId`), both origins:
1. Validate as for a save, with a nonempty `claimId` of at most 128 bytes. Its durable receipt is
   keyed `(scope, claimId)` and holds the raw arguments' digest and day. An equal call → `ok`, no
   writes; a different call under that id → `claim-conflict`. Receipts live for the scope's lifetime
   and are written in the admitting transaction, not a read cache.
2. Read the account's day under the scope lock. Let `account` be its body or `""`, `here` the
   anonymous body. If `account.trim()` is empty use `here`; else if `here.trim()` is empty use
   `account`; else if `here` holds `account` use `here`; else use
   `rtrim(account) + "\n\n" + ltrim(here)`. Here trim uses §6.11's ECMAScript whitespace set.
   This joins account prose first, then the device's, and avoids the contained-body duplicate.
   **Whole words.** A text holds another where the other, trimmed, stands in it with whitespace of that set, or the
   text's edge, on both sides. Any occurrence may be the one, an overlapping one too. Punctuation is no boundary, so
   "a walk, and lunch" does not hold "a walk". This is the rule from composition version 17. Up to version 16 a text holds
   any run of letters that stands in it: "I know" holds "no", and the "no" is not added.
3. A blank incoming body retains the account's scales and source. For written input, an incoming
   null scale keeps the account's value, or null when absent; zero replaces it, and source is
   `spoken` when the incoming source is `spoken` or the account's page is `spoken` and its body
   holds text by step 2's whitespace test, otherwise `typed`, so a page with no text, emptied or
   adopted blank (Appendix D), lends nothing. If the joined body exceeds the cap → `too-large`, with
   no receipt or partial state write. Mint a content stamp strictly above the account's stamp by the content
   clock rule, with actor `srv`; exhaustion → `invalid`. Replace and archive as save step 3, and
   store the receipt atomically. A retry after another device's edit never appends the claim twice.

**Anonymous writing and claim.** Anonymous autosaves queue full `claimPage` snapshots, one current
snapshot per day, with a CSPRNG `claimId` (at least 122 bits). The next autosave uses `supersede`
(§7.1) for the day's prior anonymous gestures, and carries the full current document and every
first-run retirement it keeps. Failed commits leave the prior snapshot queued. These commands do
not leave the device before binding. Clients normalize a blank draft to an empty document before
validation. A blank draft creates no page command where the device holds no writing for the day, its page
absent or blank, with no claim pending and no command queued, since that save would only write over words
of another device not yet pulled; erasing anonymous writing cancels its claim and preserves the
cumulative invitation retirements. Sign-in follows §7.10: an account
with no primary pages takes Add automatically. The journal product also answers Add automatically
when the device has no written page, editor draft or recoverable writing, retaining state-only work
without a personal-data question. Its displayed page count includes written days only, while the
engine's counted tokens stay unchanged. Otherwise the product asks Add or Discard. State-only
entries do not make the account occupied. An Add sends the retained claim commands, which join on the server; a Discard
discards their onboarding deltas too. Bound autosaves use `savePage` once that day's claim has been
reconciled; they do not supersede sent work. Binding alone MUST NOT switch a pending claimed day
to an ordinary stamped save: a save stamped at T+4 loses to a claim admitted at T+100, even when
both answer `ok`. Its empty write map preserves neither the newer text nor a revision.

The journal adapter commits a `localOnly` `device/journal` record keyed `pendingClaim:<claimId>`
with each anonymous claim. Its CSPRNG identity avoids collisions when §7.10 moves device rows;
anonymous supersession replaces that record atomically with the claim. It retains the frozen
claimed document, latest full editor document, touched fields and cumulative first-run retirements.
While that day's claim is pending, every edit durably updates this record before saying saved here;
it creates no `savePage` yet. The editor draws the latest retained document over the claim prediction,
including after restart. Pulls, an `ok`, sign-in and an in-memory dirty flag cannot erase it.
Sign-out Keep preserves pending claims, edits and retirements with that account's dormant work;
they resume only when the same account signs in. Discard deletes them. The journal's pending-work
hook counts each pending claim with touched fields or retained retirements as one additional
unsaved work item, including an invitation-only edit or a claim whose outbox entry already resolved.
Record the claim's successful result `(epoch, seq)` in the same local result transaction, before
the generic engine can resolve/remove its entry. Retain refused claims and edits with an unsaved
notice; never replace a pending claim with another claim that appends its text again.
Recoverable `clock-skew` and `base-unknown` refusals do not mark the pending record terminal;
their retries may still produce the successful result needed for reconciliation.

Reconcile only when that result and a complete, digest-checked joined page in the same epoch are
both durable: a live cursor without a partial-row key covers the result seq, with no boot staging,
behind flag or digest failure. Either arrival order is legal. Typing no save has taken yet, in an open editor or kept as
the day's draft, is saved into the pending record first, and the reconciliation waits for it. In one local read-and-commit:

- Preserve the confirmed account prose and replace the frozen anonymous contribution with the
  latest edited contribution. If joined body equals the frozen body, use the latest body. Otherwise,
  when it ends with `"\n\n" + ltrim(frozenBody)` and that body is nonblank, retain the preceding
  account prefix and join the latest body using `claimPage` step 2. An emptied contribution keeps
  the account prefix. If a concurrent rewrite prevents identifying that suffix, join the complete
  confirmed body with the latest body by step 2, retaining both rather than guessing a deletion.
- Untouched scales use the confirmed values; touched scales use the latest values, including an
  explicit null that clears a scale. The source is `spoken` when the confirmed page is `spoken` or
  the latest source is touched and `spoken`, otherwise `typed`. A device cannot tell a confirmed
  `spoken` that its own claim lent from one the account lent, so a claim whose own page was spoken
  reconciles `spoken` also after its words are taken back; nothing writes `spoken` signed out
  ([Journal Talk](journal-talk.md) R-4), so only Talk on a day not yet read makes such a claim. A reconciled body that holds
  no text saves the emptied page of save step 3: body `""`, null scales and source `typed`. Retained
  first-run retirements accompany the save.
- Observe the confirmed `documentStamp` and durable content clock and mint a content stamp
  **strictly greater** than both using the commit's `now`. Enqueue the reconciled full `savePage`,
  persist the new clock, and remove the pending record in that same transaction. Its durable outbox
  now retains the edits. A failed commit or exhausted content clock leaves the pending record intact.

An epoch change invalidates the covering proof, not the retained writing. If the engine has already resolved the claim
entry, requeue its exact frozen arguments under the **same** claimId/receipt and clear the old result atomically (beside
another claim of its day it stays until the new one: *Order*, below); otherwise let its existing entry recover through
§7.5/§7.11. Wait for the new result and covering pull before reconciliation. Receipt replay appends nothing.

**A day in parts.** From version 17, in a store of journal's own, a day's writing on the device stands in parts, and each
holds only what was written in it: first the page, or the unsent page over it (below), and then every claim of the day, in
the order they were written. Several claims of one day come of writing from several seats, as when a person signs out with
Keep, writes the day again and signs in. They are never merged on the device, and a claim takes in neither the page nor an
unsent page. In a shared store, up to version 16, a day is drawn from one claim, the first by key that no refusal ended, and
only without one from its page.
- *Order.* First the claims this epoch answered, by the `seq` of the answer; then those an earlier epoch answered, by its;
  then the others, in commit order. So a claim asked again after an epoch change, where another claim of its day stands,
  keeps its old answer in the record until the new one replaces it: a claim written after it does not pass it.
- *Drawing.* The screen draws all the parts that hold text, a blank line between them. Scales and source follow `claimPage`
  step 3 in the same order, with each claim's touched ones over its frozen ones. A claim whose frozen text ends the page, as
  reconciling finds it below, has **landed**: the page is drawn without that text, the last claim tried first.
- *Editing.* An edit goes to the part it was made in. The parts at the front and at the back that the new text still begins
  and ends with stay as they are. What lies between them goes to the first part that changed, and the other parts that
  changed are emptied. The scales and the source, where the edit changed them, go to the last claim.
- *Sending.* The service stamps a claim above every save it finds, so a claim that passes an older save wins over it, and
  what the save deleted comes back. A day's writing therefore goes to the service one piece at a time, in the order it was
  written. A claim waits (`waitsItsTurn`, §7.4) while the day has an unsent page or an unanswered `savePage`, and while a
  claim stands before it that no refusal ended.
- *Settling.* A claim is reconciled over the page without the claims that landed after it. An unsent page of the day
  settles first, in the same transaction and the same save. An answer settles nothing while the claim's entry is still to
  be sent. Every save of the day holds the claims that have landed after its first part. A result over the text cap is not
  saved: the claim stays, takes the edits, and is reconciled once it fits.

A repeated line is the price of claims that are not merged: where another device rewrote the page in between, or a server
that lost a receipt takes the claim again.

With no intervening page edits, confirmation removes the pending record and displays the joined
row, committing any retained first-run retirements as a state delta in that same transaction.
With page edits, backed up requires the reconciled save's result and covering pull; the claim's
confirmation alone is insufficient. `journal/claim-edit.json` includes the T+4/T+100 loss as a
negative control and the required delayed-admission, restart and reordered-response outcomes.

**The unsent page.** A save sent again under its first content stamp loses to any later one, and its words go without a
trace. So a store of journal's own rails keeps the unsent writing of a bound replica's first part in one device row a day,
`unsentPage:<day>` (`localOnly`): from the bind or the carry (§7.13) until the first pull is complete (§7.9), and after that
while the row stands or a claim of the day is on its way, from its numbering until it is reconciled. The row holds:
- `latest`, the document as last written, and `stamp`, the content stamp minted for it;
- `seen`, the content stamps of the pages whose writing it holds: the confirmed one it was written over, and its own saves,
  any of which a server may have admitted;
- `over`, the texts it was written over, each as a prediction keeps its base: `{rev}`, or `{text}` whole. It is empty where
  the device held no page of the day and the screen showed none.

*Who writes it.*
- The hook `entriesToRows` (§7.13) takes the `savePage` out of every queued entry, in commit order; what else the entry
  holds is still sent. The latest save gives `latest`, without the claims it was sent with, and `stamp`. The stamp of
  every save is in `seen`, and so is the stamp the first of them names in `over`. A save of version 16 names none: there
  the confirmed page's stamp is in `seen` where that page holds the save's base and the save is the later. The row's
  `over` is the base the first save was predicted over, or its own text where it left the text alone, and none for a day
  the device held nothing for, whose base is blank. A base outlives a sign-out with Keep, which deletes the rows, and
  the move to the own service, which keeps each body's rev.
- Every writer of a save then updates the row and commits no `savePage`: the editor, Talk and a claim reconciled here.
- Where two rows of a day meet, at a second run, the one that knows every stamp of the other stands: it was written with the
  other's writing before it. Where neither does, the two are joined by `claimPage` steps 2 and 3, the one here first, and
  `seen` and `over` are both rows'. So a blank row takes no writing it had not seen. The joined row keeps the stamp of the
  row whose text it holds, the later one's where both do. A text that is neither's was never sent, so it takes the content
  stamp next after the later one's, which the content clock observes.

*Settling.* Once the first pull is complete, one local transaction for each day settles the row over the page the replica
holds, without the claims that landed in it, and deletes it. A day with a claim on its way settles with that claim. The
first line that fits decides:

| The page | Then | Outcome |
|---|---|---|
| there is none, or its stamp is in `seen` | nobody else wrote: `latest` is saved | `saved` |
| holds no text, and its `clearedOver` is the row's stamp; or it has none, its own stamp is above the row's, and `over` is not empty | the clearing was made on this very writing, or up to version 16, which erases all written before it on a page the device held: the day is blank | `cleared` |
| its text is one of `over` | only its scales changed since: the text of `latest` is saved, with the scales and source of `claimPage` step 3 | `saved` |
| holds text, and `latest` holds none | nobody deletes words they never saw: the page stands | `unseen` |
| holds `latest` in whole words (`claimPage` step 2) | the page's text and source stand, with the scales of `claimPage` step 3 | `held` |
| does not hold it | the two are joined by `claimPage` steps 2 and 3, the page as the account's | `joined` |

A result that equals the page is not saved again. A save is an ordinary `savePage`, under a content stamp minted above
the page's and the content clock, and its `over` is the stamp of the page the row was settled over. The second line
takes only writing the clearing had seen: where `clearedOver` is any other stamp, a later page's among them, the device
cannot tell whether that page took this writing in, so the writing stands. So do words on a day this device held nothing
for, where the clearing names nothing: whoever made it cannot have seen them, unless a save of them had landed and its
answer was lost, which the device cannot tell either. The fourth line sends no clearing over words this device has only
now learned of. The service cannot hold it back for the device, since that clearing would name the very page it empties.
- **Too long to join.** A result over the text cap is not saved. The row stays with its `latest`, takes the day's writing
  on, and is settled again at each change, until it fits.

**The editor's draft** is writing the device's own rules refused to save, in a device row of its own:
`pendingClaim:__editorDraft__`, with `day`, `document` and `typedOver`, the page it was typed over (**Words typed over a
page**, below). It is no claim: its key alone tells it from one, and nothing sends, orders or settles it. There is one. A
write of its day clears it, and a draft of another day takes its place. Either way the old draft, where its words are not
the ones just written, goes on under `pendingClaim:__editorRecovery__<hash>`, the SHA-256 of the JCS of its `day` and
`document`. Where two drafts meet, at a sign-in or a second run, the one here stays, and the incoming one goes on as a
recovery unless its `day` and `document` are the same. A row keeps its `typedOver` through all of this, and through a
sign-out with Keep. A day's draft kept anew goes on naming the page the first was typed over.

**Reading and pending work.** Every reader of a day takes the first of these: the editor's draft of the day; the day's
parts, whose first part is a refused save newer than the day's queued saves, unsent page and confirmed page, else the
unsent page settled over the page, else the page. So an unsent page hides an older refused save, and not a newer one. A
day whose parts hold no text is not drawn. In §7.10's pending work each unsent page, each draft and each recovery counts
as one item, beside the claims counted above.

**Words typed over a page.** Words are saved as edits of the page the person saw, which is not always the page that stands.
The editor remembers the page its words were typed over, `typedOver`, and a draft keeps it in its row, so what a relaunch
finds is saved no differently. A take's words are spoken over its own page as it last saved it. So words join a page they
were not typed over, the standing page first, and words that joined it already replace themselves. Where that leaves the
page as it is, nothing is sent. This holds at every version:
- *The page is the one they were typed over.* The words take its place.
- *It is another: it moved on, or came with a pull, a sign-in or a carry.* If its text ends with that of `typedOver`, whole or
  after `\n\n`, that much gives way. The words join the rest by `claimPage` step 2, and none add nothing: a day emptied in
  an editor that shows an earlier page keeps what the editor never showed. Mood and energy are the words' where they differ
  from those of `typedOver`, else the page's.
- *It is not yet read:* the first pull of a bound replica's scope is not complete (`CursorRec.booted`, §7.9), and the device
  holds nothing for the day, no save of its own on the way included. The words wait, and join the page the pull brings. None
  typed over none send nothing.

What differs is where the words wait, and what `typedOver` may be:

| | Up to version 16 | From version 17, in journal's own store |
|---|---|---|
| Words on a day not yet read | wait as a claim, as signed out | wait as the day's unsent page. A page the screen showed is its `over`, so a delete of it is a delete once the pull brings that page |
| `typedOver` left out | the page held no writing, or an older build kept the draft: the words join | the same |
| `typedOver` null | the account's own page, whichever stands at the save: the words take its place | never written. A carry puts the page the device then holds in its place, whole |
| Mood and energy where the day is emptied over a page that moved on | taken off the page that stays, where `typedOver` had them | stay with it, as on the settling table's `unseen` line |
| `DeletePage`, which deletes a day whole | empties the page the device holds, whatever the editor shows | is a day emptied in the editor, as above |

The two end a day not yet read with the same page, but for what version 17 changed in a join: words the page already holds are
not added again (`held`), where version 16's claim adds them a second time.

**First run.** The UI follows Journal's first-run principle in
[brand foundations](../design/brand-foundations.md) and the first-run boards on
[Shell · iOS](https://www.figma.com/design/tkI7GnS6TcZvQSDi9lwrBf?node-id=1-5). Mood and energy are visible on first open,
unasked. The privacy fact is "Only you. No prompts, no fields, nothing to fill in — write a line or
a page." Web draws it; the iPhone draws no privacy line and one ink note. The editor writes today's page only, on every
surface; an earlier page can be deleted.
A first keystroke retires `placeholder`, and on the iPhone so does the first press of Talk that begins a take
([Journal Talk](journal-talk.md) R-17); the first successful durable written-page commit retires
`privacyLine` and `firstPage`, atomically with the page command. `scales` retires on the first
answer or dismissal of its invitation, not just because the page was kept. The scale invitation
appears after `firstPage` is retired; the controls are available from first open. A saved zero
counts as an answer. The quiet Keep invitation
appears only after the scale invitation is answered or dismissed, one invitation at a time.
Both invitations require a written day; erasing the last day hides them without resetting retirement state.
Signed-in pages never show Keep. State comes from the active replica's drawn row; a signed-in install
waits for the account's first complete pull before concluding that it has no pages or retired
copy. Appendix D retires all four first-run fields for accounts with written pages, so existing
writers see no re-onboarding. A failed read is never an empty account. Ink notes use an install
preference outside the engine, surviving sign-in and sign-out; they show once per install, when
the absence of written pages is known, and nothing shows them again. Geometry, keyboard, motion
and invitation timing are canon, not registry fields.

A page is written and visible only when its body contains a non-whitespace code point under
§6.11's ECMAScript whitespace set. Mood and energy alone never make a day. Written days sort
oldest first, with today at the bottom and unwritten gaps absent. Clearing a page keeps an invisible
sync ordering marker, so that no older offline save revives it, but from version 17 for one the
clearing had not seen. Such a marker neither appears in the canvas or ordinary REST reads and exports
nor makes the account occupied. Local durability means saved here; backed up requires confirmation of the current page
command and its server row. Pending or offline writing must never be labelled backed up. Failed
or refused saves keep their text and state what is unsaved.

**Deletion.** A person can delete today's page or an earlier day's, whole; a later day is refused. The delete is a
`journal.savePage` of the emptied page, minted past every page the device has observed, so it gives way to words another device
writes after it. Up to version 16 a delete made offline removes everything that stood before it; from version 17 only what its
device had received (**What a clearing had seen**, above). Its `over` is then the page the device holds, or its own save that
the page was last written by. A day deleted there in an editor or a draft that shows an earlier page keeps what that page
did not hold (**Words typed over a page**, above). Saves of the day that have not been sent never go before a delete: it
takes their place, with the `over` of the first of them, since that is the last page the service gave this device to write
on. What else their entries hold is still sent. Signed out, a page is withdrawn with its claim, and
nothing is sent. Signed in, a page whose claim the account has not answered keeps its pending record, emptied, even where the
claim has yet to be sent: the next push still carries the deleted words, and reconciliation then removes this device's words
from the account and no others. A refused claim whose page holds no text, deleted or typed away before the refusal or after
it, leaves with its record once nothing typed over it is unsaved, and the account's own page shows again, in an open editor
too. Deleting is not an undoable act: the emptied page is an
invisible ordering marker, an echo quoting the page retracts with its passage, and the server keeps no earlier version of
the page (**Revisions**, below).

**Revisions.** Keep every outgoing nonempty body, including duplicate text at different head revs.
The revision table retains its outgoing content stamp and `superseded_at` as projection metadata.
Only an insertion prunes, in that same admission: first to the newest 10 for the changed day,
then to the newest prefix of at most 500 rows and 8 388 608 body bytes across the account, and
remove rows older than 90 days (`superseded_at < serverNow − 90 days`). Equal times order by the
stable retention ordinal of D.3, newest first. Saves over empty bodies, stale saves and pulls do
not prune. No sweep changes this table. Revision bytes exclude metadata; revisions never enter
the scope digest.

One save keeps nothing. An accepted save or claim that leaves a page with no writing erases every
revision of its day in that same admission, and the outgoing body is not kept either. A person's
delete and a page cleared by typing are this one save. Other days keep theirs, and the bounds do not
run for it. A stale or refused save erases nothing. No later save needs an erased text: page bodies
are replaced, never merged (step 3), so an edit older than the clearing writes nothing, and a newer
one, or from version 17 one the clearing had not seen, stands whole. Up to version 16 a clearing
newer than words its device had not yet pulled replaces them too, like any newer save, and nothing
of them is kept. From version 17 it writes nothing there, and erases nothing.

**Writers and reads.** Pages are written only through replicas; no server-origin door writes one.
The REST reads in [journal ARCHITECTURE](../../backend/products/journal/ARCHITECTURE.md) (a page,
a range, all pages, the HLC `since` cursor and export) read the same rows; that cursor is a REST
cursor, not an engine seq cursor. The revision table, legacy stamp/time projections and watcher are
written by `apply`, never by a second SQL page writer. A watcher failure cannot roll back an
admitted page; the repair sweep supplies the derived work. Sign-in asks Add/Discard before adding
signed-out written pages to an account that already holds pages; an empty account adopts silently
(§7.10). Device work with no writing uses the journal's automatic Add rule above.

**Deferred features.** Echo spans, embeddings, pairs, curation, feedback and all their computation
stay in today's tables and REST; no first-run iOS screen consumes them. Page admission still
announces accepted page changes to their existing watcher. Nudge settings, delivery ledger and
mail sweeps stay on REST; the adaptive rhythm is a device computation, and native first run has
no nudge surface. Talk transcribes through the AI service's live door, not the backend, and its
words save as page writes with `source = spoken`, without audio in the engine
([Journal Talk](journal-talk.md)). Search and threads are device computations;
week/year/zoom are read models over pages; export stays its current REST door. None needs an
extra synced type for first run, and native exposes no placeholder control for a deferred feature.

**The web's carry.** A browser that ran the journal's bundle before the engine carries what that
bundle kept into the replica each page's seat belongs to ([the web as a device](web-device-parity.md)
§5), its owed pages as claims under ids their day and words derive, and records them in the device
row `carry:<seat>` (`localOnly`, `json`: the digest of every page of each act, whether the act wrote it or found
it held) in the act that carries them. No phone writes or reads the row.

**Talk's mark.** A take in progress keeps the device row `talkTake` (`localOnly`, [Journal Talk](journal-talk.md) D-5):
`day`, the page's day in its id pattern; `bytesBefore`, the UTF-8 byte length of the page's text before the passage,
its trailing whitespace removed, 0–131 072; `pageDigest`, the first 16 lowercase hex characters of the SHA-256 of the
UTF-8 bytes of the page's text as the take last saved it, or as it stood at the press before any save; and `sessions`,
at most four, in the order they were opened, each `{callId, bytesSaved, heardAt}`: its 22 base64url characters, the
UTF-8 byte length of its part as last saved (0–131 072), and the device's epoch ms when it was last heard from. Every
member is required. An array domain states no minimum length, so the row's domain admits a mark with no session. The
row is never sent, so it moves no registry version.

**Codes:** `claim-conflict` (a different claim under the same receipt id); all other refusals use
the engine's codes.

---

## Appendix B: Constants

| Name | Value |
|---|---|
| `HOLD_MS` | 9000 |
| `LEAVE_DEBOUNCE_MS` | 500 |
| `SIGNOUT_FLUSH_MS` | 5000 |
| `MAX_SKEW_MS` | 300 000 |
| `K_POISON` | 3 |
| `LOCK_TIMEOUT_MS` | 2000 |
| `PULL_FALLBACK_MS` | 300 000 |
| `JOINED_PULL_FAULT_MS` | 300 000: how long a joined scope's pulls fail before what waits on it is released (§7.7) |
| `JOINED_PULL_GAP_MS` | 330 000: the longest gap between two failed pulls of a joined scope in one run, `BACKOFF_CEILING_MS` and 30 s (§7.7) |
| Backoff | base 1000 ms; ceiling 300 000 ms, or 30 000 ms while `liveHint`; full jitter |
| Live reopen backoff | base 1000 ms; ceiling 30 000 ms; full jitter; `k` resets after 30 000 ms open |
| `LIVE_PING_MS` | 25 000: the client sends `ping` after this long with no frame or `pong` received |
| `LIVE_PONG_MS` | 10 000: a `ping` unanswered for this long fails the socket (§7.5) |
| `REQUEST_TIMEOUT_MS` | 60 000: a pull or push with no answer by then is a transport error |
| Re-pull backoff (§7.9) | base 1000 ms; ceiling 30 000 ms; full jitter; per scope; `k` resets after one unbroken stretch of 30 000 ms (on the monotonic clock) followed and not in doubt, checked when the stretch ends and at the ignored end that starts a doubt, when the scope leaves the subscription set, and at a sign-in, a sign-out or a re-identify of the active replica |
| `WRITER_SLICE_MS` | 25: how long, at most, an engine transaction other than a commit should hold the store's writer (§2.5, a latency intent) |
| `OFFSET_SAMPLES` | 8 |
| `CLOCK_JUMP_MS` | 1000 |
| `SCOPE_HORIZON` / `REPLICA_GC` / `REQUEST_RETENTION` | 30 / 365 / 90 days |
| `REQUEST_LEASE_MS` | 60 000 |
| Gym stale window | 4 h |

---

## Appendix C: Gym's adopted base

Gym's production rows were adopted in place: every account that held gym rows on 2026-10-04 has a
scope whose base the adoption wrote without admission, and every row change since is an admission.
C.1–C.6 define that base, C.7 the invariants that start from it, and C.8 the R118 metadata added to
it. No tool adopts a database again, so production is never restored from a backup taken before
the adoption. Journal's adopted base is Appendix D; every other product starts from empty stores.

**C.1 Adopted tables.**
- Each account that held a gym row, or an id C.3 spends, has one scope, `acct:<A>/gym`, alive.
  The seed catalog, the `gym_exercises` rows whose `created_by` is null, is in no scope (A.2).
- The adopted tables:

  | Type | Rows |
  |---|---|
  | `routine` | `gym_routines`, its `entries` register held by `gym_routine_entries` and `gym_routine_entry_sets` |
  | `exercise` | `gym_exercises` the account created, its `aliases` in `gym_exercise_aliases` |
  | `exerciseName` | `gym_exercise_names`, a seed's `aliases` in `gym_exercise_aliases` |
  | `session` | `gym_sessions` |
  | `set` | `gym_sets` |
  | `note` | `gym_notes` |
  | `weighin` | `gym_bodyweight` |
  | `prefs` | `gym_preferences` |
  | `proposal` | `gym_proposals`, its `changes` register held by `gym_proposal_changes` |

- Every other gym table is outside the engine and keeps its writers: the receipts
  (`gym_write_receipts`, `gym_correction_receipts`, `gym_proposal_applies`, `gym_note_saves`), the projection
  `gym_set_revisions` and the shares (`gym_session_shares`, `gym_log_shares`, `gym_log_share_sessions`).
  `gym_routine_creations` holds the read-only
  `routineCreation` records (C.8).
- Each adopted table carries the envelope of §2.2: `seq`, `rc`, `ru`, a stamp column per lattice
  field, and `born` and `life_stamp` where its type has life. Its scope is its `user_id`'s
  (`created_by`'s for `gym_exercises`), indexed by that column and `seq`. A register a type keeps in
  tables of its own (a routine's `entries`, a proposal's `changes`) keeps its one stamp on the
  record's row.
- No `ON DELETE` action writes a synced row: none links two adopted tables, or an adopted table's
  key to a table outside the engine, and admission writes each consequence (A.2). Actions that write
  only tables outside the engine (a session's shares and set revisions), or the rows of a dead
  record's own register, remain; so does `user_id`'s, since account deletion purges every scope the
  account owns (§2.3 `purge`).
- No trigger writes a synced column: the commands that create a session write `historyRoutineId`
  (A.2).

**C.2 Stamps and registers.**
- The adoption read the server clock once, as it started: `M`. Every born, life and field register
  it wrote carries the stamp `M:0:srv` until an admission replaces it.
- A record's registers are its non-null columns, as the fields A.2 names them (`date_local` is a
  weigh-in's id, `set_number` a set's serial value), instants as epoch ms and `numeric` values as
  numbers. The R118 metadata is C.8's, not the base's. Beyond the columns of the same name:
  - a routine's `entries`: its lines in `position` order, each `{exerciseId, restSeconds?, sets?}`,
    with `sets` from its set rows in `set_index` order when it has any, each `{reps?, weightKg?}`;
  - a proposal's `changes`: its rows in `position` order, each `{kind, exerciseId, before?,
    after?}` (A.2), a side `{sets?, restSeconds?}` of its non-null columns;
  - `aliases`: the account's alias names of the movement, newest first (`created_at` descending,
    then name);
  - an `exerciseName` for every seed the account renamed or holds aliases of: `name` from its
    `gym_exercise_names` row when it has one, and its aliases.
- A minted record is alive with `born = life = M:0:srv`; a weigh-in is alive at that stamp.
- A value outside its field's domain (a row older than a bound) stands as it was adopted: domains
  bind at admission (§6.1 step 2), and a later write of the record meets them.

**C.3 Spent ids.** `sync_spent` holds, with born and life stamp `M:0:srv`, each of these ids that no
standing row of its type held at adoption:
- a set's, from a `gym_set_revisions` row marked deleted or a set receipt of `gym_write_receipts`;
- a session's, from a session receipt of `gym_write_receipts`;
- a routine's, from `gym_routine_creations`;
- a note's, from `gym_note_saves`.

**C.4 Order.** The adopted notes, in `(position, id)` order, hold the `ord` keys `between(null,
null)`, then each `between(previous, null)` (D-25), so a note's dense rank was its `position`.
Routines keep theirs.

**C.5 Receipts and projections.**
- The command receipts are gym's own tables. A session receipt of `gym_write_receipts` names the
  session created under its id: it is `gym.start`'s receipt `id → session_id`, and, when an import
  created the session, `gym.importSession`'s. The rows of `gym_correction_receipts` are
  `gym.correctSession`'s. A receipt holds a request hash, and a replay compares its call by that
  hash, the digest of the raw arguments gym computes (§6.4).
- `gym_proposal_applies` retains the account and proposal id of each successful `gym.applyProposal`,
  including removals, independently of the proposal and routine's lifetimes (A.2).
- Stored metadata keeps its columns, and C.8 binds the R118 registers to them: a routine's
  `revision`, `created_entries` and `created_at`, `gym_routine_creations`, a proposal's
  `base_revision`, `base_name`, `changes` and `created_at`, a note's `position` and `updated_at`,
  and `gym_set_revisions`.

**C.6 Seq, receipt times, counters and digest.**
- `seq`: the base runs 1, 2, … in one pass over the scope's records and spent ids, in the
  registry's type order, which places each type after the types its references name, then by id;
  its `scope.seq` was the last.
- An adopted row's `rc` is its `created_at`, else its `updated_at`, else `M`; its `ru` is its
  `updated_at`, else `M`, until an admission changes the row.
- `counters.note` started as the count of the adopted notes.
- The base digest is the sum over the adopted alive rows as `feed` returns them (§6.12).

**C.7 Invariants of an adopted scope.** §5's proofs start from empty stores. For an adopted scope
the base case is the state the adoption left, and the inductive steps are unchanged: every row
change since is an admission, except C.8's supplement.
- **INV-14.** Base: every stamp the adoption stored is `M:0:srv`, `M` being the server clock's
  reading as it started. That clock never steps back within a process (§10.2), so each stamp was
  stored when `serverNow ≥ M`, inside the bound. Step: admission stores a client stamp only within
  the bound (§6.1 step 2), and mints a server stamp one tick after observing the stored stamps it
  overwrites (§10.3), which the base and the earlier steps bound. No replica predates the adoption,
  so recovery terminates as from empty stores.
- **INV-15.** Base: the adoption set each scope's digest to the sum over its alive rows as `feed`
  returns them, in the transaction that wrote them, while no other writer ran. Step: every later row
  change is an admission, which moves the digest (§6.12). So the digest at every committed seq is
  the sum over the scope's alive rows, and the rest of the proof holds as written.
- **INV-2.** The adoption made nothing dead but C.3's spent ids, which stay spent. A record deleted
  before the adoption that C.3 does not name was never made dead by an admitted delete, so INV-2
  does not speak of it: a create may bring its id back.
- **INV-3, INV-6, INV-10 and INV-16.** No replica predates the adoption, so each holds from a
  replica's first pull, as from empty stores.
- **INV-5.** The adoption assigned seqs in one ascending pass, and admission takes the next from
  `scope.seq` (§6.1 step 13).
- **INV-8.** The note counter started as the alive count, and no account held more than ten notes:
  a note's `position` was 0–9 and unique per account.
- **INV-11.** Partial unique indexes held A.2's invariants before the adoption (one open session per
  account; one pending proposal per routine, door and connection), and the adoption changed
  neither.

**C.8 R118 metadata.** A.2's six scalar registers and the `routineCreation` records were added to
the adopted rows by one supplement, which replayed no write. It read the server clock once as
`M118`. A scope born by admission after the adoption took the same supplement.

| Register | Source, copied verbatim |
|---|---|
| `routine.revision` | `gym_routines.revision` |
| `routine.createdEntries` | `gym_routines.created_entries`; SQL NULL stays absent |
| `proposal.baseRevision`, `baseName`, `changeCount` | `gym_proposals.base_revision`, `base_name`, integer `changes`; never recomputed from the current routine or diff rows |
| `note.updatedAt` | `gym_notes.updated_at` as epoch ms |
| `routineCreation.snapshot` | the decoded `gym_routine_creations.routine` JSON, owned by `user_id`, keyed by `routine_id`, including deleted routines |

- A missing original count or snapshot stays missing: no creation count comes from live entries, no
  frozen base from the current routine, no historical JSON is normalized and no note content time
  is migration time. Historical out-of-domain values stand as C.2 says.
- Every new present register carries `M118:0:srv`; an absent count has no stamp. Every older
  register, born, life, `rc`, `ru`, spent row, receipt, set revision, note position and `ord`, and
  counter kept its value. `changeCount` maps to the integer `changes` column, and the `changes`
  lattice to `gym_proposal_changes` with its own `changes_stamp`. `routineCreation` binds
  `gym_routine_creations` directly, with `seq`, `rc`, `ru`, `snapshot_stamp` and the index
  `(user_id, seq)`; its value stays in `routine`, with no born, life or routine foreign key.
- A snapshot row's `rc = ru = M118` is administrative and MUST NOT be rendered as a historical
  creation date (A.2).
- Each changed routine, snapshot, note and proposal took one fresh seq above its scope's high seq,
  in v5 registry type order, then id byte order, and the scope's digest and high seq moved in the
  same transaction; the adopted prefix keeps its seqs. A live cursor received the supplement through
  ordinary pulls, with no epoch change.

---

## Appendix D: Journal's adopted base

Journal's production tables were adopted in place: every account kept its pages, legacy content
stamps, server receipt times and retained invisible revisions, and no page was copied to an engine
shadow table. This is the journal exception to the empty-stores premise, beside gym's Appendix C.
D.1–D.6 define the base, and D.7 the invariants that start from it.

**D.1 Adoption and envelope.**
- Each account that held `journal_page` or `journal_page_revision` rows has one alive scope,
  `acct:<A>/journal`. Any other account gets its scope at its first admission.
- `page` is `journal_page`, keyed by its `(user_id, day)`. It carries `seq`, `rc`, `ru`,
  `mood_stamp`, `energy_stamp`, `source_stamp`, `document_stamp_stamp`, `body_rev` and
  `body_merged`; the scope is taken from `user_id`, with index `(user_id, seq)` (§2.2). There is no
  born, life or spent-id column. `body`, mood, energy and source remain the typed truth. The value
  of `documentStamp` is the three HLC columns, not their envelope stamp.
- `journalState` uses one companion table `journal_sync_state`, keyed by `user_id`, with its four
  ranked values and their stamps, `seq`, `rc`, `ru`, and index `(user_id, seq)`. It is not a second
  page store and exposes no REST resource.
- `journal_page_revision` is the revision table. Every row holds `engine_rev`; uniqueness is
  `(user_id, engine_rev)`. Body, outgoing HLC and `superseded_at` are kept; no revision becomes a
  visible record or enters the digest.
- The native claim receipt table `journal_claim_receipts` holds `(user_id, claim_id,
  arguments_digest, day)` for A.3's `claimPage` and lives for the scope's lifetime, outside `feed`.
- Account deletion purges every account scope, revisions, state and claim receipts (§2.3). There is
  no page-to-page foreign-key consequence or trigger. A schema statement, trigger or repair job
  MUST NOT write a page's value or envelope outside admission. Echo and nudge tables keep their own
  writers.

**D.2 Stamps, values and receipt times.**
- The adoption read the server clock once, as it started: `M`. Every envelope register of every
  adopted page and derived state row carries `M:0:srv` until an admission replaces it. No legacy
  content HLC was observed into the server clock: a page carrying
  a future `stamp_ms`, or `0:0:`, keeps that value without weakening INV-14.
- Body is unchanged UTF-8 text. Mood and energy took the read normalization: null or outside 0–10
  reads null; source reads spoken only when stored spoken, otherwise typed. A historical body
  beyond the admission cap stands as it was adopted; the next save is checked by A.3.
- An adopted page's `rc = ru = updated_at` as integer epoch ms, since this table has no creation
  time, and its legacy `updated_at` keeps its database precision for REST's epoch projection. A
  derived state row has `rc = ru = M`. No stamp is derived from those receipt times.

**D.3 Adopted revisions and the engine text field.**
- Revisions 1, 2, … are reserved for the retained audit rows, in their original tuple order
  across the account, including duplicate bodies. Each maps to `(page, day, body, engine_rev,
  text)` and retains its outgoing content stamp and archive time. These are synthetic engine
  revisions, not content stamps. `engine_rev` keeps that tie-break across days as well as within
  a day.
- After that reserved prefix, the adopted pages are numbered in ascending day order; each body's
  head has `rev = page.seq` and `merged = false`, and is exactly the body it had, including empty
  text. A derived `journalState` row is numbered last. Every historical rev is below every adopted
  head, and no later head can collide with a historical rev. A revisions-only account keeps the
  reserved high seq even if no visible row stands there.
- A.3's revision pruning orders equal `superseded_at` by rev descending, which keeps the original
  tuple order; new head revs exceed the entire reserved prefix. Nothing relies on physical `ctid`.
- Admission writes body heads and audit revisions in this same table, keeping the old HLC and time
  metadata beside the unique engine rev.

**D.4 First-run state derivation.** `firstRunPolicy = retire-existing`: an account that had at least
one written page (body not `""`, or a non-null normalized scale) has `journalState` with
`placeholder`, `privacyLine`, `firstPage` and `scales` retired, so a person with written pages sees no
re-onboarding. Retirement is not an inference of whether an
invitation was answered. An account with only blank resources or only revisions has no state row;
all defaults read pending. An install's ink-notes flag is outside the account data.

**D.5 Outside the engine.** Every `journal_span`, `journal_echo`, dismissal, offer dismissal, signal
and `journal_page_curation` row; every nudge setting, delivery decision, mail secret and
provider-suppression value; and their REST routes stay outside the engine. The legacy body, stamp
and updated-at projections keep their meaning for echo repair, search invalidation and the device's
nudge rhythm. Transcription persists no page or audio. The archive times and legacy metadata are
projections, not engine records.

**D.6 Scope, seq and digest.**
- An adopted `scope.seq` started as the last seq D.3 allocated, including its reserved historical
  revision prefix. No primary record exists for an account with only revisions. Counters and
  `sync_spent` stay empty: journal has no cap or life.
- The base digest is the sum over the exact `feed` rows, including `journalState` when derived
  (§6.12). Historic revisions, claim receipts and REST-only projections are outside it.

**D.7 Invariants of an adopted journal scope.**
- **INV-14.** Base: every envelope stamp is `M:0:srv`, stored when the monotone process clock was at
  least M. Historic HLCs remain content values, never inputs to the engine HLC. Step: every admitted
  envelope stamp follows §6.1/§10.3. No replica predates the adoption, so clock-skew recovery
  terminates as in §5.
- **INV-15.** Base: D.6's digest was stored in the adopting transaction, while no other writer ran.
  Revisions and REST projections are outside the sum. Step: every later change of a page or state
  row is an admission and moves that sum in the same transaction. Deferred workers change no feed
  row; a watcher announces only after commit.
- **INV-2.** Journal pages and state have no life and no delete, so the adoption created no death or
  spent id and terminality is vacuous. Account deletion purges the whole scope. A body cleared by a
  newer save remains a resource; it never becomes an admitted death.
- **INV-5.** Historical revs reserve a prefix, then rows took one increasing pass. Admission
  allocates above the high seq and cannot reuse an old rev. A revisions-only scope has a seq gap,
  but its null-cursor boot still reaches the head with the empty-row digest.
- **INV-8/INV-11.** There is no journal counter; the unique `(user_id, day)` constraint keeps one
  page per day. A claim's unique receipt and raw-arguments digest prevent duplicate additions.
- **INV-3/6/10/16.** No engine replica predates the adoption. Each starts from its first complete
  pull, while the ranked state joins monotonically and the anonymous claim follows the lineage
  decision and durable outbox rules.
