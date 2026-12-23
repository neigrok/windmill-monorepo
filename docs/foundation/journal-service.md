# The journal service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`), changes asked of others (`L-n`, `E-n`, `C-n`) and rulings (`R-n`) are numbered so
reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Proposed and reviewed on 2026-12-22, and mended after that review. The owner ruled that day on what §14 marks
*ruled*; the rest stands as proposed unless they say otherwise. The library's change (§6.3) is being built. Journal runs inside the C++ backend
(`backend/products/journal`), on the shared sync engine. Its node is `move-journal` of the Rust engine tree
(`t_b367a955fc55bdce`). Building starts after roadmap's cut-over, but for the parts §16 names.

**Scope:** `services/journal` is a Rust service that owns everything journal keeps on a server:
- the scope `self/journal` and its sync, on rails of its own, through the sync-server library
  ([sync-server.md](sync-server.md));
- Echoes: the pipeline, its queue, its tables and its REST routes;
- the one-off copy of journal's data.

**Not here:**
- What a page means and how a device edits it: [engine.md A.3](engine.md#a3-journal). This document cites it and
  changes it only where §2 burns or adds something.
- What an echo is and how one is chosen: [ECHOES.md](../../backend/products/journal/ECHOES.md). The algorithms,
  prompts and thresholds move as they are. Their planned rework comes after the move (R-4).
- Talk, which runs between the device and the AI service, and touches no journal server
  ([journal-talk.md](journal-talk.md)).
- Search, threads and the week and year views, which are the device's own.

**The precedent** is [roadmap-service.md](roadmap-service.md). Where journal does the same thing, this document
names roadmap's section and says only what differs. **Gym moves with it, in the same window and the same app release:**
[gym-service.md](gym-service.md) §3 and §11 describe that one switch, and this document says what journal adds to it. The
two share the service shell, the owed calls for each service (C-1) and the tool that writes rows out of the C++ store
(gym-service.md §9).

## §1 Why, and what is not like roadmap

Each product gets a service of its own, and the C++ engine ends. Journal is small (two synced types, two commands),
and no server door writes a page.

Three things make its move harder than roadmap's:
1. **The writing cannot be made again.** Roadmap accepted losing the edits made around its cut-over. Journal
   accepts losing none (P-1).
2. **There may be other people's pages.** Roadmap's move could rely on the owner opening every device first. Journal's
   cannot, so the move has to work for a device nobody prepared: one that is offline, signed out or running an old app.
3. **Work runs beside the sync.** Echoes reads pages in the background, calls two other services, and spends money.

## §2 Principles

- **P-1 No writing is lost, and none disappears from a screen.** This binds the copy, the switch, old apps and
  signed-out devices alike. Where it costs time or code, it wins.
- **P-2 Parity is the wire the current apps speak** (roadmap-service.md P-1). The REST paths, their shapes and the two
  commands stay. What no shipped app calls goes.
- **P-3 Owed work is a row.** Whatever the service still has to do for a page is stored in the transaction that made
  it due. No queue, counter or debounce that matters lives in memory.
- **P-4 Nothing of a page leaves without the person's answer.** The platform keeps the answer about Echoes and is
  asked before every call. Without it no pass exists, so no call can be made.
- **P-5 A page's words stay in the page.** No text, mood, energy or passage reaches a log, a metric, an error report,
  a job's output or the copy's report.
- **P-6 The move derives nothing again.** No page is cut or judged a second time because the code moved
  (echoes-on-ai-service.md P-6).
- **P-7 The domain is pure.** Rules, joins, selection and the state of owed work are functions over records, tested
  without a database.

### §2.1 What burns

| C++ today | In the service |
|---|---|
| `GET /v1/journal/page/{date}`, `/pages`, `/export`, and the HLC `since` cursor | burned: no app calls them. Settings' *Export pages* builds its file on the device from its own copy (`journalExport.js`), so no promise on the support page depends on the server. Only test scripts read them (`web/scripts/e2e-journal.mjs`, `tools/talk-e2e` and three of `backend/test/e2e`); those that outlive the C++ journal move to a sync pull |
| `POST /v1/journal/transcribe`, answering 410 | burned, the 410 with it |
| `POST /v1/journal/echoes/{day}/offer/dismiss`, `journal_echo_offer_dismissal`, and the fields `entitled`, `offerRetired` and `withheldWords` | burned: neither app reads or calls them |
| Nudges: domain, sweep, API, repository, mail, webhook stream, `journal_nudge`, `journal_nudge_day`, the web's nudge panel | burned (R-3): off in production, where the repository sets no `JOURNAL_NUDGE_*` value, so the panel never shows |
| `EchoDerivations` (the in-memory queue), `PageWatcher`, `JournalFeed`, the six-hour repair pass, the catch-up queue and its 24-hour scan | one owed row a page, and one worker (§7) |
| `corpusStamp`, an md5 over the account's passages and body stamps | gone: a page is reopened by what changed (§7.2) |
| `POST /v1/admin/journal/echo/sweep` | gone: with owed rows there is nothing to sweep. A rejudge is a version change |
| `journal_page`'s stamp columns and `updated_at`, `journal_sync_state`, `journal_page_revision` | the library's own rows and revisions |
| `PgJournalState::load`, which reads every claim receipt of the account at each command | one read by key |

### §2.2 What is new

- **Rails of its own:** composition `journal`, version 17, which hello names (engine.md §2.4 Product rails).
- **Owed derivations** that outlive a restart (§7).
- **Carrying a product from one store of a device to another** (§10), by the build that brings version 17.
- **Whole words only:** where two texts of a day meet, one is already part of the other only in whole words (R-15, E-2).

### §2.3 Dirty shapes, and the cleaner ones chosen

Each row is a place where the quick way was open. The owner may take it back (§14).

| Dirty shape | What it costs | Chosen |
|---|---|---|
| Port the in-memory queue and the repair pass | A restart loses the queue; a second pass has to find what was lost; the daily limits reset | a row a page, written by the admission (§7) |
| Withhold or freeze journal at the switch, while old apps go on syncing | A withheld scope boots empty, so an old app's pages leave its screen. A frozen one refuses each save `forbidden`, and an iPhone then draws the older page and calls it backed up (`JournalRoom` reads no refused save) | old apps hear `426`: they keep every page and every unsent word until they are updated (§10.3) |
| Send an old phone's unsent page again under its first content stamp | Written on another device since, the page wins by its stamp and the phone's words are dropped without a word | the two texts are joined, unless the page already holds the phone's (§10.2) |
| Give journal the platform's pass-signing key, or one of its own | A second service could sign for any account, whatever the person answered | the platform signs one pass a call (§7.4) |
| Keep revisions in a journal table, pruned by its projection | Two stores of one fact, and the library's own table filling beside it | the library's retention learns a budget (L-1) |
| Rebuild rows from the typed tables in Rust | A second mapping of one store, and digests and seqs made up by hand | the C++ store writes its own rows, in the library's import form (§9) |
| One `domain` crate for pages and Echoes | Nothing stops the page rules from reaching into Echoes | two crates, and one direction between them (§4) |

## §3 Vocabulary

A.3's words stand: page, day, document, content stamp, claim, receipt, content clock, revision. This document adds:
- **Rails, projection, copy, credential resolution:** as roadmap-service.md §3.
- **Echo page:** a page as Echoes knows it: whether it holds writing, its source, the hash of its body, and what is owed
  for it.
- **Derivation:** making one page's echoes: cut, embed, retrieve, select, judge, store.
- **Owed:** stored as due, so a restart does not forget it.
- **Seat:** the account or the signed-out person a device's replica belongs to.
- **Carry:** taking a product from one store of a device to another (§10.2).

## §4 Structure

```text
services/journal/
  crates/
    pages/      the page's rules: day, document, content stamp, clock, claim and its join, receipts
    echoes/     passages, reconcile, retrieval, selection, verdicts, the echo page and what it owes
    binding/    the engine binding: registry, record codec, rules, commands, projection
    storage/    the `journal` schema, implementing the ports of `pages` and `echoes`
    models/     the edges Echoes calls: the embedder, the AI service, the platform's pass door
    actions/    one file per operation the doors and the worker call
    server/     the composition root: config, HTTP routes, internal doors, the derivation worker, telemetry
  migrations/   the `journal` schema (the `sync` schema is the library's own)
  tools/copy/   the copy from the C++ database (§9)
  tests/api/    functional tests, one crate, laid out as the routes are
  check-dependencies.sh  ARCHITECTURE.md  RUNBOOK.md  Dockerfile  rust-toolchain.toml
```

| Crate | May depend on |
|---|---|
| `pages` | nothing |
| `echoes` | `pages` |
| `binding` | `pages`, `echoes`, `sync_core`, `sync_server` |
| `storage` | `pages`, `echoes`, `binding`, `sync_server`, `sync_postgres` |
| `models` | `echoes` |
| `actions` | `pages`, `echoes`, `binding`, `sync_server` |
| `server` | every crate above, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |
| `tools/copy` | `pages`, `echoes`, `binding`, `storage`, `actions`, `sync_core`, `sync_server`, `sync_postgres` |

`check-dependencies.sh` enforces the table. Beside it, `pages` and `echoes` may use `sha2` alone, as roadmap's domain
does. `pages` does not know Echoes exists; only the binding's projection joins the two.

The credential, revocation, rate-limit and CORS code is not written here a second time. It comes from the shared
service shell taken out of `services/roadmap` (§16, `service-shell`), as telemetry comes from
`shared-telemetry-crate`.

## §5 Domain

### §5.1 Pages (`pages`)

Every type is built by `::new` from values that meet A.3, and a refused one names the bound that refused it. What a
page already holds is read as it is and not judged, since an adopted page may stand past a bound (engine.md D.2):
`HeldDocument` is such a document, and `Page::held` such a page.

| Type | Holds |
|---|---|
| `Day` | a day that exists in the Gregorian calendar, years 0001–9999 |
| `Body` | text of at most 131,072 UTF-8 bytes, kept byte for byte |
| `Rating` | an integer 0–10. No rating means unanswered, and zero is an answer |
| `Document` | body, mood, energy and source. A body with no writing makes the empty document: `""`, no ratings, typed |
| `HeldDocument` | a document as a page holds it, not judged: an adopted one may be longer than a `Body`, or blank with ratings. Only a `Document` can be saved |
| `ClockPair` | `{ms, counter}`: what a content clock keeps and a content stamp begins with |
| `DocumentStamp` | a `ClockPair` and its actor, `{ms, counter, actor}`, ordered as D-1. Never an envelope stamp |
| `ContentClock` | the server's own clock for stamps it mints: a `ClockPair`, actor `srv` |
| `Page` | a day, its `HeldDocument` and its stamp; and on a page a clearing left blank, the stamp of the page it was made on |
| `Claim` | what a signed-out device wrote on a day, and the claim's id. It names no day: the day is the page's it is laid on |
| `ClaimReceipt` | the proof that a claim reached the account: its id, the day and the minted stamp. The binding stores the arguments' digest beside it |

The operations are the two commands' steps, each a pure function:

```rust
impl Page {
    pub fn first(day: Day, document: Document, stamp: DocumentStamp, over: Option<DocumentStamp>) -> Page;
    pub fn save(self, document: Document, stamp: DocumentStamp, over: Option<&DocumentStamp>) -> SaveOutcome;
    pub fn claim(self, claim: &Claim, clock: ContentClock, now: EpochMillis) -> Result<ClaimOutcome, ClaimRefusal>;
}

pub enum SaveOutcome {
    Stands(Page),
    Replaced(Page),
}
```

- `save` answers `Stands` where the held stamp is equal or later, and nothing is written. So it does where a blank document
  is saved `over` another page than the one that holds the day's writing. A blank page stands against saved words only up to
  the stamp it was cleared over (A.3, "What a clearing had seen").
- `claim` joins the two bodies by A.3's four cases in one function, `Document::joined`, and mints a stamp strictly
  above the page's. The page's text is already part of the claim's only in whole words (E-2).
- A day without a page takes any valid stamp, the unset one `{0, 0, ""}` among them, so the binding tells "no page" from an
  empty page of that stamp: a day's first save is `Page::first`, and never `save`. A claim there meets `Page::empty`.
- "No writing" is one function over engine.md §6.11's whitespace set, and every reader uses it.
- `Debug` prints a body's length, and never a word or a rating (P-5).

### §5.2 Echoes (`echoes`)

The pipeline's parts move one to one, each a file under one name:

| File | From |
|---|---|
| `passages.rs`, `reconcile.rs` | `Passage`, `SpanReconcile`: atoms, units, and identities kept across an edit |
| `vocabulary.rs`, `retrieval.rs`, `selection.rs` | `EchoSelection`: anchors, refrains, bands, families, quotas, the page cap and the trace |
| `verdicts.rs` | the curator's relation and speaker, its floor of 0.6, and what a refused pairing takes away |
| `versions.rs` | the three versions, and `judge_version`, a digest of the curator and every selection knob |
| `rules.rs`, `prompts/` | every number of the selection, and the two prompts, since the versions digest them |
| `echo_page.rs`, `echo_account.rs` | new: what is owed (§7.1) |
| `answers.rs` | new: what each answer of a call does (§7.4) |
| `derivation.rs`, `work.rs`, `batch.rs` | new: the choice of a claim, what it is for, and what each step writes |
| `ids.rs`, `errors.rs` | as named |
| `ports.rs` | `Segmenter`, `Embedder`, `Curator`, `PassSigner` and the repositories |

- **INV-1 The versions stand.** For the same models, prompts and knobs, the service writes byte for byte the
  `segment_version`, `embed_version` and `judge_version` the C++ server wrote. A test pins the strings. This is what
  P-6 rests on.
- The numbers are ECHOES.md's (`SelectionRules`), and the service adds none.
- Case folding and word splitting MUST agree with C++ on the shared fixtures, Cyrillic and Bengali among them, since an
  anchor decides whether an echo exists.

## §6 The engine binding (`binding`)

### §6.1 Registry and composition

- `packages/api-contract/journal/sync/journal.registry.json` and `composition.json` (name `journal`), at version 17,
  minimum 17, beside roadmap's of the same shape. The types, fields, commands, device rows and the code `claim-conflict`
  are the shared registry's at version 16, unchanged, but for three additions: the device row `unsentPage:<day>` (§10.2),
  which is never sent; the argument `over` of `journal.savePage`; and the field `clearedOver` of a page. The last two say
  what a delete had seen (R-16, R-18).
- The shared composition drops journal in the same release (gym-service.md §3).
- `corpus/` holds journal's vectors: `admit.json` and `revisions.json`, claimed by the service through `sync_conformance`,
  and every case of both must run. The three client files (`claim-edit`, `client`, `content-clock`) are the apps'.

### §6.2 Rules and commands

- **Rules.** A page is written by its two commands alone; any other delta of type `page` is `invalid`, from either
  origin. `journalState` is client-written and ranked, so the library's own checks cover it.
- **`journal.savePage`** and **`journal.claimPage`** run A.3's steps over `pages`. Body is written as the library's
  `TextReplacement`: `HistoryWrite::ArchiveNonempty`, with the outgoing content stamp and the admission's time
  (`documentStamp`, `archivedAt`) as its archive metadata, as the reference has it. The budget reads the revision's own
  time (L-1), which is the same instant. A page left with no writing takes `HistoryWrite::Forget` instead (L-4).
- **What a clearing had seen.** The binding hands a save's `over` to `pages` as it came, null or a content stamp, and writes
  the page's `clearedOver` in the same row on every admission, null on a page with writing. A page copied without the field
  goes to `pages` as `None`. A save without the argument is `invalid`, as the engine refuses any missing one.
- **A claim's replay** is `Commands::find_replay`: the receipt is read by `(account, claim_id)`. The same arguments
  answer `ok` and write nothing; others are `claim-conflict`.
- **INV-2 A receipt from C++ is honoured.** The arguments' digest is computed as the C++ server computed it, so a claim
  it admitted, sent again to the service, writes nothing.
- The binding has no inverses and reads no other scope: `NoInverses`, and nothing `elsewhere`.

### §6.3 Revisions: the one change the library needs

A.3 keeps every replaced body within a budget: the newest 10 of a day, then across the account the newest 500, 8 MiB and
90 days. `RevisionsKept` (`packages/sync/crates/server/src/ports/product.rs`) says only `All` or `Latest(n)` a field, and
`sync.text_revisions` holds no date. So journal cannot state its rule, and `journal/revisions.json` cannot pass.

- **L-1.** `RevisionsKept` gains a third policy. It names no product:

  ```rust
  pub enum RevisionsKept {
      All,
      Latest(usize),
      Within(RevisionBudget),
  }

  pub struct RevisionBudget {
      latest_per_field: usize,
      latest_per_scope: usize,
      bytes_per_scope: u64,
      age: Duration,
  }
  ```

  A migration adds `archived_at` to `sync.text_revisions`, the admission's server time. An insertion prunes in the
  same statement that writes, in A.3's order; nothing else prunes.
- **L-2.** The import's `revision` entry carries `archived_at`, so a copied revision keeps its age.

Both are one pull request in `packages/sync`, where changes go one at a time (§16). L-3 (§9) is not needed: the census found no text past its length.

- **L-4.** A write can drop a record's revisions. A save or claim that leaves a page with no writing erases every revision
  of its day in the same batch and archives nothing (the owner, 2026-12-23). A budget cannot say this, and no binding can
  do it: `sync.*` is closed to a product's SQL. So the product says it in the write it returns, a replacement's
  `HistoryWrite::Forget`, which leaves every other day's revisions ([sync-server.md](sync-server.md) §6.4, Forgotten texts).

Without L-4 a deleted page's text would outlive the switch, so `revisions.json` and `admit.json` gate the binding.

No door reads a revision: it is the operator's way to give someone back a page that was overwritten.
R-9 offers a simpler rule.

### §6.4 Projection

`project` is pure. For each `page` row an admission changed, it writes that day's echo page in the same transaction:
whether it holds writing, its source, the hash of its body, and, where the body changed, that a derivation is owed
(§7.2). A save that changed the mood alone moves no body, so it owes nothing.

A save that leaves a page with no writing owes nothing either: the same transaction deletes the day's spans and every
echo from it or into it, whether Echoes is on or off, and settles the page. The pages that quoted it are looked at again
with the account's other later days (§7.2). No echo is served with either side on a page that holds no writing.

`scopes_purged` and `account_erased` delete the account's rows from every table below.

| Table of schema `journal` | One row for each | Replaces |
|---|---|---|
| `claim_receipts` | account and claim | `journal_claim_receipts` |
| `content_clocks` | account | `journal_content_clock` |
| `echo_accounts` | account | the live queue's counters, `turnedOnSince` |
| `echo_pages` | account and day | `journal_page_curation`, the live queue |
| `spans` | passage | `journal_span` |
| `echoes` | pair of passages | `journal_echo` |
| `echo_dismissals` | pair of text hashes | `journal_echo_dismissal` |
| `echo_signals` | answer to an echo | `journal_echo_signal` |

Eight tables stand where thirteen did. Product SQL names only this schema (sync-server.md §5.3).

## §7 Echoes at work

### §7.1 What is owed

```rust
pub struct EchoPage {
    account: AccountId,
    day: Day,
    content: PageContent,
    cut: Option<CutFrom>,
    derivation: Derivation,
    derived: Option<PipelineVersions>,
    judged: RecentJudgements<4>,
    attempts: u32,
    unanswered: u32,
    version: Version,
}

pub enum Derivation {
    Due { ready_at: EpochMillis, cause: DueCause },
    Claimed { until: EpochMillis, cause: DueCause, work: Work },
    Settled(Settlement),
    Resting,
}

pub enum DueCause {
    Saved { opened_bytes: usize },
    MatchChanged,
    HistoryChanged,
    VersionMoved,
}

pub enum Settlement {
    Derived,
    Declined,
}

pub enum Work {
    Derive,
    CutAlone,
    PlaceAlone,
}
```

`work` is what the claim was made for: cut where owed and judged; cut alone; or placed again by the embedder alone, which costs
nothing. The page's row keeps it, so a claim means the same after a restart.

`cut` names the body and the versions the page's stored passages were cut from. A page whose `cut` is not its content's is cut
before it is judged. `opened_bytes` is the body's size at the save that opened the wait. `judged` holds the times of the page's
last four judgements. `attempts` counts the tries that failed by the page's own fault, `unanswered` the calls in a row that
got no answer (§7.4).

`EchoAccount` holds the person's answer about Echoes with the time it was given, until when the account is held back,
what it spent in the last day, and how many pages of a backlog it cut this month. Both are versioned entities: a write names the version it loaded, and a lost race is an
`OptimisticLockingError` (as `roadmap`'s `ListingRefresh`).

### §7.2 What makes a page due

| What happened | Which pages | When |
|---|---|---|
| A save changed the body and left writing | that page | after a quiet that grows with the judgements the page has had in the last day: 8 s, then 1 min, 10 min and 1 h. Before the first, at once where the body has grown or shrunk by 400 bytes since the wait opened |
| A page's passages changed | the pages whose echoes point at it, the newest 20 | at once |
| A page's passages changed | the account's settled pages of later days | after 6 h of quiet, so a day of edits is one new look |
| A model, prompt or knob changed its version | the account's settled and resting pages, if it wrote in the last 24 h | when nothing else can be claimed, and after every other page |
| The person turned Echoes on | none is marked: they have been due since they were saved | now that the account may be served |

- **A save while Echoes is off still marks the page due**, unless it leaves no writing (§6.4). So turning Echoes on needs
  no scan and no catch-up queue.
- **Why the quiet grows.** A page has four judgements a day (§7.5), and a save meanwhile refuses the answer of the one under
  way (INV-3). At 8 s each time, somebody who pauses and types on would spend all four before they stopped, and see no echo
  until the next day. Growing, the last look comes after the writing.
- **A page due by its version is owed one look, not many.** It counts as not yet cut for the pages that wait in §7.3, and a
  passage changed on a page it points at does not bring its turn forward.
- **A passage placed by another embedder has changed,** though its words and its id stand. So a page judged on the day the
  embedder moved is looked at again once its neighbours are placed anew.
- **What this repairs.** Today any save, a mood alone included, reopens every other page of the account for a new and
  paid judgement (echoes-on-ai-service.md §12). An echo only reaches back, so a change on one day can add echoes to
  later days alone, and a mood changes no passage. Word counts and refrains drift slightly for older pages, and are
  right again when those are next judged.
- A `Declined` page reopens only on a new body or version, as today.

### §7.3 The worker

Each step is an action, and none holds a database connection while a model is asked:

1. **`ClaimDerivation`** picks the account served longest ago among those whose Echoes is on, that are not held back
   and have a page ready. Of its ready pages it takes (R-10):
   - one saved in the last day, or in the last two once a call for it has gone without an answer: its tries at 0, 6 and 30
     hours (§7.4) then all come before the backlog, so a page asked about in a day without answers takes none of the month's
     cuts. One that an outage of more than a day kept from being asked about waits for them with the backlog;
   - then, while cuts are left this month, the newest page not yet cut, to be cut alone, and after those the ones due by
     their version;
   - then the newest page that is cut and still to be judged, and last the ones due by their version. One due only because
     the account's history changed waits while any page that is ready is not cut.

   All cuts come before all judgements, or a page would be judged again after the cut of each page it echoes. A page that
   is put off holds up no other: once it is cut, the later pages are looked at again. With more than a month's cuts to
   make, no page due by its history is looked at until the last of those months. A page whose passages only need placing
   by a new embedder takes none of the month's cuts, and one without writing is never owed (§6.4).

   It claims the page with `echo_page.claim(now)`. **A claim is known by its end**, 60 minutes on: one that lapsed, or whose
   page's body was saved meanwhile, takes no answer, and a save that left no writing is such a save. A save of the source
   alone leaves the answer under way good.
2. **`CutPage`** loads the claimed page's body through the engine, cuts it, embeds what is new, and stores the passages and
   `cut` in one transaction. The cut is paid for, so a judgement that fails later does not buy it again, as today. Where
   only the embedder's version moved, the stored passages are embedded again and no cut is bought.
3. **`JudgePage`** loads the page's passages and the account's newest 20,000, retrieves, selects and asks the curator, and
   stores the echoes and the page's new state in one transaction. An echo that names a passage cleared meanwhile is left
   out: the echo page of each day it points at is locked first, in day order, its own included, and the span must still
   stand. The page is not looked at again for that alone.

If the page was saved meanwhile, its row has moved on, either write is refused, and the page is due already. So **INV-3: no
passage and no echo is stored from a body the page no longer has.**

- **Newest first, and each once.** A page draws on earlier pages alone, and needs them cut, not judged. So once a backlog is
  cut, its pages are judged from the newest back, each once. A page saved while the backlog is being cut is judged at once,
  and again when the cuts are done (§7.2). A backlog larger than a month's cuts is judged twice a page at most: once in the
  month the page is cut, and once when the whole of it is.
- At most 2 derivations run at once, one for each account. The passages of one take about 31 MB of vectors at worst
  (20,000 of 384 floats), and are dropped with it.
- A claim lasts 60 minutes, longer than two calls at their 660 s deadline each asked twice. One process owns the store
  (sync-server.md §9.2), so a start releases every claim an earlier one left.
- A call in flight when the process ends is lost, and its page asked again under a new `callId`, as today.

### §7.4 The calls and the person's answer

- **The platform signs each call.** Before every model call the service asks `POST /internal/ai-passes` (§8.4) for a pass
  for that account and `echoes`. The platform reads the person's answer there and signs, or refuses `feature_unasked` or
  `feature_off`. The signing key stays on the platform.
- **INV-4 No pass is kept.** Each is used for the call it was asked for, so a call that starts after the person turned
  Echoes off cannot be made. This is as strict as today, where the answer is read before every call.
- **The service's copy of the answer only schedules.** `echo_accounts` learns it from a door the platform calls (§8.4) and
  from a refused pass. A stale copy can delay work, and can never allow a call.
- The rest of the AI service's wire is echoes-on-ai-service.md §4's: label, class, effort, output cap, deadlines, and one
  repeat under the same `callId`.
- The embedder is Windmill's own container and gets no pass. The service reaches it at `JOURNAL_EMBEDDER_URL`.

What an answer does to the page is echoes-on-ai-service.md §5's table. Only *deferred* and *ends the pass* need new words,
since there are no passes:

| Answer | The page | Then |
|---|---|---|
| completed | settled, `Derived` | |
| declined | settled, `Declined`; its echoes go | |
| the page's own failure: cut short, rejected, too large, invalid, or an answer that cannot be read | due in 6 h, one attempt counted; at the sixth in a row it rests | told to Sentry |
| the provider failed (`provider_failed`), or the embedder did | due after the wait below, no attempt: an outage must not put good pages to rest, nor one bad page hold up the others | the worker pauses as below, and told to Sentry |
| `result_gone`, `call_unknown` | due after the wait below, no attempt; asked again under a new `callId`, and paid for again | |
| the account's own refusal | due, no attempt, and the judgement is given back | the account is held back: 6 h for `subject_exhausted`, 1 min for the others |
| the service's own refusal, or the service was not reached | due, no attempt, and the judgement is given back | the worker pauses 10 min, doubling to 6 h |
| the call was made and no answer came | due after the wait below, no attempt; the judgement counts, since it may be paid for | the same pause |
| `pass_expired` | the platform signs once more, and the call goes again under the same `callId` | a second one is a refused pass |
| a refused pass, or an answer no background call should get | due, no attempt, and the judgement is given back | the same pause, and told to Sentry |
| `feature_unasked`, `feature_off`, or `404` for an account that is gone | due, no attempt, and the judgement is given back | the account's Echoes is off until the platform says otherwise. Where the person has answered since the claim, their answer stands |

**A page that gets no answer waits longer each time:** 6 hours, then a day, then a week, and a week each time after, for a
cut as for a judgement. Otherwise one such page would take most of a month's cuts. It never rests, since the fault may not
be its own. Any answer starts the waits over, one that cannot be read included, and so does a save of its body. A refusal
before the call was made does not count, and a change on another page does not shorten the wait. The page's row keeps how
many calls in a row got no answer.

A resting page reopens on a new body or version. Today one that never settled is paid for on every pass; here it rests too.

### §7.5 Limits

| Limit | Value | Today |
|---|---|---|
| Judgements of one page in a day | 4 | the same, forgotten at a restart |
| Judgements of one account in a day | 160, of which 40 are kept for pages saved in the last day | 40 live, and up to 40 in each of four passes |
| Cuts of an account's backlog in a month | 100, a first guess: §15's measure MUST show that they cost no more than half of its $2, or the number falls | none: a cut is part of its derivation |
| Passages read for one page | the newest 20,000 | the same |
| Echoes on a page | 10, one for each past day | the same |

- A page or an account at its daily limit stays `Due`, ready when the oldest of those judgements is a day old. An account at
  its limit is not served at all, cuts included. Once 120 are spent, only pages saved in the last day are, so an edit of an
  old day cannot keep today's page waiting.
- **A judgement counts when it is claimed**, so a restart forgets none. It is given back only where no call was made (§7.4)
  and the page was not saved meanwhile.
- **Ten a page, one for each past day,** holds for one judgement, as today: echoes stored before it stand beside its own.
- **Why cuts have a limit of their own.** A cut and a judgement are one paid call each, from the same $2. Without it, a
  journal large enough would spend the month on cuts and show no echo at all. The pages past the limit are cut the next
  month, and reopen the later ones as any new passage does (§7.2).

The AI service's background budgets stay the true limit on money: $2 an account a month, $30 and $3 across accounts.

## §8 Doors

### §8.1 Sync

`/journal/v1/sync/hello`, `push`, `pull` and `live`, served by `sync_http`, so a client's base is `/journal`. Caddy sends
the service these paths, on both hosts, ahead of the backend:
- `/journal/v1/*`;
- `/v1/journal/*`;
- `/v1/admin/journal/*`.

`/journal` itself stays the static landing page. The service's layer in front (address, rate limit, CORS, `request_buffers`)
is roadmap-service.md §8.1's.

**Size.** Journal's rows are few and its pushes small, so it starts with half of roadmap's workers:
- connections: 4 for the engine, 3 for the doors and the worker, 1 for the claim. That makes 8, and 66 of PostgreSQL's 97
  in use with roadmap's 13;
- memory: 128 MiB for what the doors hold, 64 MiB for passages. The container's limit is measured on the deployed image
  before the window, on the real host beside roadmap's service, and not guessed here.

**Database.** A database `windmill_journal` and a role of its name in the one PostgreSQL container, made by the
provisioning script the subscription, AI and analytics services use.

**Backup.** The backup workflow (`gym-backup.yml`) names each database it dumps. `windmill_journal` joins it before the
window, and one of its dumps is restored and audited. From the switch, the platform's dump no longer holds new writing.
There is no way back (R-11), so this backup and the C++ tables, kept until §11.2, are what stands behind a fault.

### §8.2 Credentials

As roadmap-service.md §8.2, for `app` alone: journal has no MCP. It resolves tokens at the platform's door, caches an
answer for 30 s, drops it on revocation, and reports each session's replica. A session is deleted only once **every**
service has acknowledged (C-1).

### §8.3 REST

The routes, their status codes and their error sentences are
[the journal's ARCHITECTURE.md](../../backend/products/journal/ARCHITECTURE.md)'s.

| Route | Answers |
|---|---|
| `GET /v1/journal/echoes?from&to` | `{pages: [{day, matches: [{day, text, isSelf, source, useful, occurrenceHint?}]}], pagesWritten, floorWaived}`, newest first |
| `POST /v1/journal/echoes/{day}/dismiss` | `204`; retires each pairing on the page |
| `POST /v1/journal/echoes/{day}/{match}/dismiss`, `/useful`, `/opened` | `204`, also when repeated |
| `GET /v1/admin/journal/echo/explain/{day}` | why a page has the echoes it has; the admin token and the owner's session |

- The list reads the service's own tables, and the match pages' live bodies through the engine. `occurrenceHint` says which
  occurrence of the passage in that body is meant, and both apps mark the passage by it.
- `floorWaived` is true for the owner's accounts today, by email. The service never learns an email: resolution answers a new
  field, `owner` (C-3).
- `firstEchoEver`, which both apps can read, is sent by no server today and stays unsent.

### §8.4 Internal doors

Each direction has a secret of its own, `JOURNAL_INTERNAL_SECRET` toward the service and `JOURNAL_PLATFORM_SECRET` toward
the platform, never roadmap's: one leaked secret opens one service's doors. Status classes, deadlines, retries and the
erasure ceiling are roadmap-service.md §8.5's.

The platform calls, on the journal service:

| Door | Does |
|---|---|
| `PUT`, `DELETE /internal/accounts/{id}`, `GET …/footprint`, `POST`, `DELETE …/fence` | as roadmap's |
| `POST /internal/credentials/{id}/revoke` | as roadmap's |
| `PUT /internal/accounts/{id}/echoes` with `{"on": true, "answeredAt": 1798761600000}` | the person's answer. Owed until acknowledged. An answer not later than the one held changes nothing, so the platform MUST let `answeredAt` only rise for an account |

The journal service calls, on the platform:

| Door | Does |
|---|---|
| `POST /internal/credentials/resolve` | as roadmap's, with `owner` (C-3) |
| `PUT /internal/sessions/{sid}/replicas/journal` | as roadmap's |
| `POST /internal/ai-passes` with `{"account": "u-42", "feature": "echoes"}` | `200` `{"pass": "…", "expiresAt": …}`; `409` with `feature_unasked` or `feature_off`; `404` for an account that is gone |

**When the calls begin.** The platform starts to owe journal its calls at the stop, before the dump, and the service opens its
internal doors only after the import. So an answer about Echoes or an erasure given during the window reaches it, and none
lands in tables that must be empty for the copy.

**What the C++ platform gains.** The C++ server gets no fixes, only what the services need:
- **C-1** One owed-calls table and one client for each service, in place of `owed_roadmap_calls`. An account's or session's
  deletion completes only when every service has acknowledged.
- **C-2** The resolve and session-replica doors take the service that asks from its secret. Journal's replica gets a
  column of its own on `sessions`, as `roadmap_replica` is, and `/v1/me` answers it.
- **C-3** `owner` on a resolved session.
- **C-4** `POST /internal/ai-passes`, over `AiPasses::serverPass` and the consent it already reads.
- **C-5** `AnswerAiFeature` owes the answer about Echoes to the journal service, in its own transaction.
- **C-6** Stopping the engine: one setting, for both products (gym-service.md §11.2).

## §9 The copy

The data moves in the library's import form, a text with a checksum on every line (sync-server.md §9.6). A small C++
program, `windmill_sync_rows` (gym-service.md §9), writes it from the C++ store through each type's own `feed`, so no typed
table is mapped a second time. For journal it also carries a page's revisions, each with the time it was replaced.

`tools/copy` takes that file, and beside it the tables that are not the engine's. It uses roadmap's harness: prove, import,
verify, commit or roll back, run as a CI workflow with its report encrypted to the ops key (roadmap-service.md §9).

| Source | Becomes |
|---|---|
| `journal_page` | `page` rows, with `seq`, `rc`, `ru`, stamps and body revision kept; and echo pages |
| `journal_sync_state` | the `journalState` row |
| `journal_page_revision` | revisions, each with the time it was replaced |
| `journal_claim_receipts`, `journal_content_clock` | the same, whole |
| `journal_span` | the same, passage ids kept; and each page's `cut`, from the body digest and embedding version its passages carry and the curation's segment version |
| `journal_echo`, `journal_echo_dismissal`, `journal_echo_signal` | the same, without the echoes of a passage that is gone, which C++ hides by a join |
| `journal_page_curation` | the echo page's settlement, versions and attempts |
| `ai_consent`, the answer about Echoes | `echo_accounts` |
| accounts' names | accounts |
| `journal_nudge*`, `journal_echo_offer_dismissal`, replicas, results, requests | not copied |

**It proves itself,** and stops without writing where a proof fails:
1. Each scope's digest, recomputed from the exported rows, equals the one the C++ server stored.
2. After the import, `sync-digest audit` is clean, and every row, head, revision and count equals the source's, but for the
   blank pages added below, which the report names by day.
3. Every page's body hash, compared page by page, equals the source's. This repeats the digest on purpose: it is computed
   apart, from the source's own column.
4. Each account's echo list, read through the service's own action, equals the C++ server's answer to the same account. The
   answers are captured from a scratch server over the same dump, since the live one is stopped.
5. **Nothing is owed that was not.** The pages due after the copy are those due by body or version before it.

**What the import would refuse.** The census of 2026-12-22 found neither in production. The rehearsal counts both again, and
the copy stops at the first:
- **A body over 131,072 bytes,** which Appendix D lets stand. It is **never cut**. If one appears, the import first learns to
  take an adopted text past its length, named in the input (L-3), and the page stays readable and refuses a save that
  is still too long. L-3 covers revisions as well as pages: the import holds both to the length, and the save that
  shortened such a page left the long text as a revision.
- **A revision whose day has no page row,** which Appendix D.3 lets stand. The import places a revision after its row, so
  the copy gives such a day the blank page A.3 already keeps as an invisible marker, after proof 1, at the scope's next
  seq: body `""`, no ratings, `typed`, the stamp `{0, 0, ""}`, and `rc` and `ru` at the time its last revision was replaced. Its body's rev is that seq.
  The revisions stand under it.

**The report** holds counts, sizes, durations, and for a failed proof the scope, the day and the rule. Never a word, a
rating or a passage (P-5). A test plants synthetic text and searches the whole output for it.

## §10 Clients

There is one release for both products, version 17 (gym-service.md §10). It gives journal a store of its own on the web
and the iPhone. Android carries no journal.

### §10.1 What changes in the engine's law

- **E-1 Carrying a product between stores** (§7), as §10.2 says. It names no product. The law gains:
  - **a hook by which a product turns entries into device rows.** Journal's takes the `savePage` out of an entry. What else the
    entry holds, such as retiring an invitation, stays in it and is sent;
  - **what a replica takes across:** `hlc`, `hlcHigh`, `admittedHigh`, `serverEpoch` and its clock offsets. It takes a new
    replica id at the copy, since the shared store goes on using the old one;
  - **when a first pull is complete:** under the service's own epoch. The copied cursor calls itself complete for the C++
    server's;
  - **a store passes over an entry of a product its registry does not declare:** one whose scope, or a scope it predicts,
    belongs to none (a tree or an overlay, where no type governs trees). It is not held back, so nothing waits on it, though
    it be a command. It takes no number, and a `sent` one gives its own back, with every later one, as conformance does. It
    ends with no notice;
  - **a store leaves alone what belongs to such a product:** a sign-in, a sign-out or a Discard neither moves, counts nor
    deletes it. It stays in the replica it was written in, until a carry takes it. Otherwise a sign-in between a failed carry
    and the next would give signed-out pages to the account without asking.
- **The web's shared store goes to version 5** (R-13), as engine.md §7.8 asks of a bundle whose products change. An older tab
  then lets go of the store, and cannot hold up the carry by keeping the lead.
- **E-2 Whole words only** (R-15). In A.3's `claimPage` step 2, `here` contains the account's trimmed text only where that
  text starts and ends at whitespace (engine.md §6.11's set) or at an edge of `here`; any occurrence may be the one. The
  server's join and both apps' own (`claimBody`) take it at version 17. The C++ server and version 16 keep today's rule, any
  run of letters. The vectors gain the cases that tell the two apart, since today's hold none.
- **E-3 A delete erases only what its device had received** (R-16, R-18), whichever reaches the service first, the delete or
  the words. Every `savePage` names the page it was written on, and a cleared page keeps the stamp of the page its clearing
  was made on (A.3, "What a clearing had seen"). The C++ server and version 16 keep today's rule: a delete erases
  everything written before it (R-17).

Nothing else changes: hello, refusals and the rest of admission stay as they are.

### §10.2 The carry on a device

It runs at the first start of a version 17 build, before anything is sent. It needs no network and no word from the
server: from version 17 journal lives in its own store. It reads the shared store by the registry that declared journal.

1. **Copy.** One transaction of the new store takes everything the shared store holds of journal, for every replica on the
   device, signed-out and dormant ones included:
   - the confirmed rows, with their cursor and the epoch they were read under;
   - every entry no page has confirmed, in commit order, with its ids; but the page saves of a bound or dormant replica,
     which become unsent pages (below);
   - the notices, and every device row the registry declares: `pendingClaim:*` (the editor's draft among them), `carry:*`,
     `contentClock` and `talkTake`. A take that an earlier process left is recovered from `talkTake` as journal-talk.md
     §5.6 says.
2. **Let go.** One transaction of the shared store records that journal was carried and drops it. Only now does the room
   read the new store, and only now does that store speak to the service.
3. **Record.** One transaction of the new store writes the same record there. A shared store that is lost or made anew then
   cannot have a later run replace pages in use.

**A second run.** Until either store holds that record, a run replaces what an earlier, broken one left in the new store.
Once one does, a run only adds. An older iPhone build put back over the store can still write into the shared one. Each late
save joins its day's unsent page, which first takes in what the new store still has unsent for that day. Each late device
row and claim is added under its own key, and a key both hold, such as the editor's draft, is merged as at a sign-in
(engine.md §7.10). Nothing in the new store is removed, but for signed-out writing that an account took in the other store
meanwhile: it is that account's, and is no longer shown signed out (engine.md §7.13).

**A run that fails,** on a full disk or a record that does not decode, leaves journal where it was. The room reads and writes
the shared store through the registry that declared journal. Journal's store says no hello and takes no sign-in. The fault
is reported, and the next start tries again. Gym syncs either way, and a person can sign in: journal joins the account
once its carry is done. Until then the room draws the signed-out pages while they hold work, whoever is signed in, and
otherwise those of the seat.

What follows is what a client already does when a server's epoch changes (engine.md §7.5): the service answers a new
epoch, so the store takes a new replica id, sends its entries anew, and boots into staging while the rows it holds stay
drawn.

**Unsent pages.** A save sent again under its first content stamp loses to any later one, and its words go without a
trace. So from the copy or a sign-in until the service's first full pull is complete, and after it for as long as a day's
row stands or a claim of the day is on its way, a bound replica keeps every unsent save of a day in one device row,
`unsentPage:<day>` (`localOnly`), and commits no `savePage`. The copy makes the row for the saves it finds, a dormant
replica's too, and so does a sign-in. After it, every writer of a save makes or updates the row: the editor, Talk, and a
claim settled on the device. The row holds:
- `latest` and `stamp`: the document as last written, and its content stamp;
- `seen`: the content stamps of the pages whose writing it holds, which are the page last confirmed here and these saves;
- `over`: the texts it was written over, each by its rev or whole, and none for a day the device held nothing for. Signing
  out with Keep deletes the confirmed rows, and `over` still tells what this device had seen. It is not the `over` of a
  save, which is a content stamp.

Once that pull is complete, one local transaction settles the row against the page the service holds. The first line that
fits decides:

| The service's page | Then | Outcome |
|---|---|---|
| there is none, or its stamp is in `seen` | nobody else wrote: the document is saved, unless the page already equals it | `saved`, or `already` |
| it holds no text, and its `clearedOver` is the row's stamp; or it has none, its own stamp is above the row's, and `over` is not empty | the delete was made on this very writing, or up to version 16, where it erases all written before it on a page the device held: the day is blank, and nothing is sent | `cleared` |
| its text is one of `over` | only its scales changed since: the row's text is saved, with the scales of `claimPage` step 3 | `saved` |
| it holds text, and the row holds none | nobody deletes words they never saw (R-16): the page stands, and nothing is sent | `unseen` |
| its text already holds the whole of the row's, trimmed and in whole words, as `claimPage` step 2 asks (E-2) | the page's text stands (R-14), and the scales are settled by `claimPage` step 3 | `held` |
| it does not | **the texts are joined** by `claimPage` step 2, the account's first, and the scales by its step 3; the result is saved | `joined` |

The save takes a content stamp above both, as A.3's reconciliation of a claim does, its `over` is the stamp of the page
the row was settled over, and the row goes in that transaction. So writing that waited here while another device deleted
the day comes back (R-18), unless that delete was made on it. A delete of version 16 does not say what it was made on,
so it takes such writing too, but not words on a day this device held nothing for (R-16).
A joined page may repeat lines both texts hold, and a text cut mid-word shows twice. That is the price of losing none
(R-12, R-15).

- **A save once no row stands** names in `over` the page its text was written over: the one the room last took from the
  store, or the day's own save before it. A delete takes the place of the day's saves that have not been sent, and their
  first one's `over` with it. Sent after them it would name the edit, and the edit had already replaced words this device
  never received.
- **A page on the screen that is not the page in the store.** An editor may go on showing a page while a newer one is
  pulled, and a draft outlives the page it was typed over. Both remember that page, `typedOver`, and only it gives way (A.3,
  "Words typed over a page"). *A save* joins its words to the page that stands, and names that page in `over`, whose text it
  now holds. *A delete* takes the text of `typedOver` out of the day where the day still ends with it. Where it does not, the
  page stands, the room draws it, and nothing is sent: a delete naming `typedOver` would write nothing at the service, and
  until it was answered the screen would hide a page the person never saw. A day not yet read is the one a delete reaches by
  name: `typedOver` is then the `over` of its unsent page. So a draft that comes in at a sign-in or a second run still hides
  its day, and costs it nothing when it is saved or the day deleted.
- **Too long to join.** A result over 131,072 bytes is not saved. The row stays, both texts are kept, and the page shows as not
  backed up until it is shortened.
- **Every reader of a day reads the editor's draft of it first,** and otherwise the day's parts: the room, its write state,
  Talk, search and the export. The first part is the unsent page over the service's page, and it outranks an older refused
  save of its day. The unsent page and the draft count as pending work at sign-out, so Discard counts them.
- **A day may hold an unsent page and claims beside it.** Each holds what was written in it, and they are never merged on
  the device: the screen draws them as one text, and an edit goes to the part it was made in (A.3, "A day in parts"). They go
  to the service one after the other, in the order written. The service stamps a claim above every save it finds, so a
  claim sent first would win over an older delete and bring back what it deleted.
- **INV-5 A page is on the screen throughout,** online or off, and it takes writing throughout.
- **INV-6 A carry cut short is harmless.** Until the shared store lets go, the new store sends nothing, and the next start
  begins the copy afresh.
- **INV-7 Sending twice changes nothing.** A claim is decided by its receipt, an invitation only retires, and an unsent page
  knows its own saves. This is why the receipts and the content clock are copied whole.
- **A claim waiting for its proof** meets the new epoch as A.3 says: the same arguments go again under the same `claimId`.
- **Add or Discard waits for the carry.** Which to ask is read from journal's own hello, so the signed-out writing must be in
  journal's store by then.

### §10.3 What each app sees

| App | Before the switch | After it |
|---|---|---|
| Version 17 | does not sync yet; keeps everything | syncs |
| iPhone, older | syncs as today | hears `426`: shows its update notice, keeps every page and unsent word, and carries them once updated |
| Web tab on the old bundle | syncs as today | hears `426` and keeps its words. Once a version 17 tab opens the store, it keeps what it had saved, asks to be loaded again, and saves nothing typed after that (R-13) |

### §10.4 In each app

- **The iPhone's shell names roadmap's rails today.** Products come to declare their rails (name, base, registry), and the
  shells build their stores from that list (§16, `rails-declared`), as the web's does. Roadmap's build flag may stay as it is.
- **Web:** journal declares its rails (`products/journal/rails.js`). The nudge panel, its
  hook, its API calls and its strings in eight languages go. The first version 17 tab to open the store runs the carry
  under the store's start lock, before any engine starts, and tells the others over the store's channel.
- **iPhone:** a schema target for `journal`, its store and Keychain service. `AppRuntime` gives gym and journal one engine
  today; they part. It runs the carry before it builds its list of replicas, so journal's new store gets the account's
  token as every replica of the seat does.
- **iPhone, a fault found beside this:** a refused save leaves the page drawing the older text as backed up, where the web
  draws the refused words (`pages.js`). It is mended apart from the move, since any refusal can meet it.
- **Telemetry:** one event a carry, with its outcome, and how many entries, device rows and unsent pages it held; and one
  an unsent page settled: saved, already there, cleared since, over words never seen, held whole by the page, joined, or too
  long.

## §11 Cut-over

### §11.1 The window

It is gym's, one for both products: gym-service.md §11. Journal adds to it:
- the C++ Echoes stand still from the stop, since they write tables the copy reads;
- the check, before the window closes: an echo list through Caddy, a claim made on one device read back on another, and the
  owner's own journal on web and iPhone;
- the watch: carries that failed, pages joined, echo work owed.

While the engine is stopped, a person writes on, saved on the device and not yet backed up.

### §11.2 The end of the C++ journal

After a week without a fault that would call for its tables, the C++ journal goes with the C++ gym and the engine
(gym-service.md §11.3).

## §12 Observability

- **Library telemetry:** `sync.*`, as sync-server.md §10.
- **Journal's operations:** `journal.rest.<route>` and `journal.internal.<door>`, each with its outcome and duration;
  `journal.echo.derive`, one line a derivation, with its cause, outcome, counts and the code that stopped it.
- **Owed work is watched:** how many pages are due and ready, and the age of the oldest. An account with a page ready,
  neither held back nor off nor at a limit, for which nothing was derived in a day, is reported. Nothing did this before.
- **Sentry's names** stay `journal.echo.derive`, `.pass_refused` and `.unexpected_answer`, so its history goes on.
- **Privacy (P-5).** No body, passage, prompt, model answer, rating, pass or `callId` is a field of any span, log or Sentry
  event, and an error from a vendor or the database is reported by its class and never by its message. A test puts synthetic
  text and ratings through every door and every failure of §7.4, and searches every captured line.

## §13 Testing

- **`pages`:** unit tests of the join, the stamp order and the empty document, and the shared vectors
  (`packages/api-contract/journal/domain`).
- **`binding`:** journal's corpus over both stores, and the differential fuzz against the JS reference's journal.
- **`echoes`:** a differential against C++. The same synthetic pages and the same recorded model answers MUST give the same
  passages, identities, selection trace, echoes and versions. It is what allows P-6 to be claimed.
- **Owed work:** each row of §7.2 and §7.4, a save during a derivation, a restart with work claimed, and turning Echoes on
  and off between two calls.
- **`tests/api`:** one functional crate laid out as the routes are, on a real PostgreSQL, happy paths only.
- **The copy:** against a C++ server seeded through its own doors, with a signed-out claim, a blank page, revisions and
  echoes, and a page emptied before the rule of 2026-12-23 (§6.3, L-4), whose older versions go across untouched. A tampered
  row stops it with the target empty.
- **The carry,** in one shared vector file for web and iPhone: signed out, signed in, dormant, offline, cut short after each
  step, failed and tried again, run a second time over late saves, a claim in doubt, a draft, and signed-out work beside a
  signed-in seat. For an unsent page: untouched since, already admitted, written on another device since, held whole by the
  service's page, held there only inside a longer word, shortened, too long to join and then edited, first written after the
  copy, and one whose last confirmed stamp is not known.
- **Words typed over an earlier page,** in the same file: a draft's and an open editor's, saved and deleted, where the page
  stands, moved on, came with a sign-in, or is not yet read; and a draft through a carry, a second run and a sign-out with
  Keep. One test plays a day not yet read at version 16 and at 17, and finds the same page.
- **A day in parts,** in the same file: a claim beside an unsent page, and several claims of a day, each edited, sent and
  settled in turn, some already answered by the C++ server.
- **A clearing,** in the same file: here, elsewhere, before and after the unsent page was written, over words never seen,
  and beside a claim that waits, is on its way or was answered. `admit.json` has what the service keeps: a cleared day none
  of its older versions, whatever claim comes after; and a page or a waiting save the clearing had not seen, in either order,
  from one device and from two, with each sent again.
- **What no delete takes,** in random play: two devices write and delete, online and off. No word a deleting device had not
  received is gone from both the page and its older versions, whether the delete or the word arrives first, but where that
  device's own save, sent before the delete, had replaced the page it stood on.
- **A sign-in, a sign-out with Keep and one with Discard,** each between a failed carry and the next.
- **Old tabs,** in real browsers: an old tab open and visible while a version 17 tab opens the store.
- **`journal`** (the tree's node): a claim made on one device reads back on another, through Caddy.

## §14 Rulings

**Ruled** by the owner on 2026-12-22, and on another day where one is named:

| | Question | Ruling |
|---|---|---|
| R-1 | When does journal move? | With gym, in one window and one app release, after roadmap |
| R-2 | What of an app that has not updated? | It keeps working on the device and does not sync, from the switch until it is updated |
| R-3 | Nudges | Burned, as roadmap's reminders were |
| R-11 | A way back? | None. A fault after the switch is mended on the new service |
| R-12 | An unsent page meets a later one of the same day | The texts are joined |
| R-10 | Which page is derived first in a backlog? | The newest: every page is cut first, then judged from the newest back |
| R-13 | What of a web tab on the old bundle, once version 17 opens the store? | It is shut out: it keeps what it saved, and saves nothing typed after |
| R-14 | The service's page already holds the whole of an unsent text, as R-15 counts it | The page stands, and nothing is added |
| R-15 | When is a text already part of the other? | From version 17, in whole words only: where it starts and ends at whitespace or at an edge of the other. So "no" is part of "oh no", and not of "I know" or "no, thanks". The C++ server and version 16 keep today's rule, any run of letters. The cost: a text cut mid-word shows twice |
| R-16 | What does a delete erase? | Only what its device could see. Words of another device that it never received stay. It holds for every delete from version 17 on, whether it waits in an unsent page or goes at once (2026-12-23) |
| R-17 | Version 16 can lose such words, in a rare case. Is it mended there? | No. Version 17 mends it (2026-12-23) |
| R-18 | Words wait unsent on one device, and another device, which never saw them, deletes the day later | The words stay, and the day comes back whole when they arrive: with them, whatever deleted text that save still holds (2026-12-23) |
| R-19 | A draft hides its day. What do a save of it and a delete of the day replace? | Only the page the draft was typed over, which it names. What another device wrote, or a claim or a carry brought, stays. Decided by R-16 and R-18; the iPhone's version 16 keeps `typedOver` since commits `715d18ed7`, `a78329623`, `a7bd3be46` and `56c18eae0`, and version 17 says the same (2026-12-23) |

**Proposed.** Each stands as written unless the owner says otherwise:

| | Question | Proposed | Otherwise |
|---|---|---|---|
| R-4 | Echoes' planned rework | After the move. Here only the queue changes | Rework first, and port the result: the move waits for it |
| R-5 | The REST reads and the server's export | Burn them: no app calls them | Keep `/pages` and `/export` as an operator's door |
| R-6 | One PostgreSQL, or one for each service? | One container, a database and role for journal, as three services have | One each: stronger separation, more memory on a 3.8 GB host |
| R-7 | Who signs Echoes' passes? | The platform, one for each call (§7.4) | Journal, with a key of its own: one hop less, and a second place that can sign |
| R-9 | How long are overwritten pages kept? | A.3's rule, which needs L-1 | The newest 10 of each day, forever: no library change, but erased writing would stay past 90 days |

## §15 Facts to establish first

A read-only ops workflow (`ops-gym-journal-census.yml`) answered the counts on 2026-12-22. They stay with the owner, since
this repository is public; what they decide is below. The two costs are still to be measured.

| Question | Decides |
|---|---|
| How many accounts hold written pages, and how many wrote in the last 7, 30 and 90 days? | whom the switch meets, and whether R-11 still reads right: for the owner, before the window |
| Which iPhone builds still sync, by version? | how many people hear `426` at the switch: every phone that syncs, until it takes the version 17 app |
| How many bodies, and how many revisions, pass 131,072 bytes? | L-3: none, so it is not built |
| What do a cut and a judgement cost, on synthetic pages of ordinary length? Not a question for the census | §7.5, the cuts of a backlog |
| How many revisions stand on a day without a page? | how many blank pages §9 adds: none |
| How many accounts have Echoes on, and how many passages does the largest hold? | §7.5, the passages' memory: far under 20,000 |
| How much memory do PostgreSQL and roadmap's service take after its cut-over? | §8.1, R-6 |

## §16 Build order

One node a pull request, under `move-journal`. A node starts when all it needs is merged.

| Node | Needs | May start before roadmap's cut-over |
|---|---|---|
| `census`: §15's, one workflow with gym's | done on 2026-12-22 | yes |
| `journal-law`: E-1 and E-2 in engine.md, the rails registry and corpus | nothing | yes |
| `revision-budget`: L-1 and L-2 | `library-ready` | yes |
| `forget-replaced-texts`: L-4 | `revision-budget` | yes |
| `sync-rows`: `windmill_sync_rows`, one with gym's | L-2's form | yes |
| `pages` | nothing | yes |
| `binding` | `pages`, `journal-law`, `revision-budget`, `forget-replaced-texts` | yes |
| `echoes`: the pure pipeline and its differential | `pages`, for its values | yes, beside the two above |
| `service-shell`, `shared-telemetry-crate`, both shared with gym | roadmap's service deployed dark | yes |
| `platform-doors`: C-1 to C-6, shared with gym | nothing | yes |
| `rails-declared`: products declare their rails, in both shells | nothing for the web; the iPhone's redesign for the iPhone | yes |
| `storage`, `actions`, the worker, `server` | `binding`, `echoes`, `service-shell`, `platform-doors` | yes |
| `journal-replica-web`, `journal-replica-ios`: §10, in version 17 | `journal-law`, `rails-declared` | yes |
| `journal-copy`: §9, rehearsed | `server`, `sync-rows` | yes |
| `journal-deploy`: dark, measured beside gym's, and in the backup | `server`, and the host's memory measured with roadmap's service | yes |
| the switch, with gym and the owner | all of the above and all of gym-service.md §12 | no |

**The servers no longer wait for roadmap's switch** (the owner, 2026-12-23). A fault that roadmap's first days in production show
in the shared code is mended for all three. The switches keep their order: roadmap, then gym and journal.

Two things stay in one line across all products: changes to `packages/sync`, and changes to the C++ platform.
