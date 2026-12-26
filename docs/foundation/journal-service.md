# The journal service

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. Sections, principles (`P-n`),
invariants (`INV-n`), changes asked of others (`E-n`, `C-n`) and rulings (`R-n`) are numbered so
reviews, code and roadmap nodes can cite them.

## §0 Status and scope

**Status:** Designed on 2026-12-22; the switch was made simpler on 2026-12-23 (§9 to §11). The service, its deployment and
the copy (§9) are built. Until the switch journal runs inside the C++ backend on `main`.
The work is the node `journal-server` of the Rust engine tree (`t_b367a955fc55bdce`) and those around it.

**Scope:** `services/journal` is a Rust service that owns everything journal keeps on a server:
- the scope `self/journal` and its sync, on rails of its own, through the sync-server library
  ([sync-server.md](sync-server.md));
- Echoes: the pipeline, its queue, its tables and its REST routes;
- the one-off copy of journal's data.

**Not here:**
- What a page means and how a device edits it: [engine.md A.3](engine.md#a3-journal). This document cites it and
  changes it only where §2 burns or adds something.
- What an echo is and how one is chosen: [ECHOES.md](https://github.com/neigrok/windmill-monorepo/blob/1780c92501de2a3894fee2aed021d0cc191c5d23/backend/products/journal/ECHOES.md). The algorithms,
  prompts and thresholds move as they are. Their planned rework comes after the move (R-4).
- Talk, which runs between the device and the AI service, and touches no journal server
  ([journal-talk.md](journal-talk.md)).
- Search, threads and the week and year views, which are the device's own.

**The precedent** is [roadmap-service.md](roadmap-service.md). Where journal does the same thing, this document
names roadmap's section and says only what differs. The three products leave the C++ server in one switch
(roadmap-service.md §11), and share the service shell (`packages/service`) and the owed calls for each service (C-1).

## §1 Why, and what is not like roadmap

Each product gets a service of its own, and the C++ engine ends. Journal is small (two synced types),
and no server door writes a page.

Two things set it apart from roadmap:
1. **The writing cannot be made again,** so a page is never dropped in silence (P-1).
2. **Work runs beside the sync.** Echoes reads pages in the background, calls two other services, and spends money.

## §2 Principles

- **P-1 No writing is lost in silence.** Two devices' words both stay on a page, and what a person deleted stays deleted.
- **P-2 What no app calls goes.**
- **P-3 Owed work is a row.** Whatever the service still has to do for a page is stored in the transaction that made
  it due. No queue, counter or debounce that matters lives in memory.
- **P-4 Nothing of a page leaves without the person's answer.** The platform keeps the answer about Echoes and is
  asked before every call. Without it no pass exists, so no call can be made.
- **P-5 A page's words stay in the page.** No text, mood, energy or passage reaches a log, a metric, an error report,
  a job's output or the copy's report.
- **P-6 The domain is pure.** Rules, joins, selection and the state of owed work are functions over records, tested
  without a database.

### §2.1 What burns

| C++ today | In the service |
|---|---|
| `GET /v1/journal/page/{date}`, `/pages`, `/export`, and the HLC `since` cursor | burned: no app calls them. Settings' *Export pages* builds its file on the device from its own copy (`journalExport.js`), so no promise on the support page depends on the server. Only test scripts read them (`tools/talk-e2e` and three of `backend/test/e2e`); those that outlive the C++ journal move to a sync pull |
| `POST /v1/journal/transcribe`, answering 410 | burned, the 410 with it |
| `POST /v1/journal/echoes/{day}/offer/dismiss`, `journal_echo_offer_dismissal`, and the fields `entitled`, `offerRetired` and `withheldWords` | burned: neither app reads or calls them |
| Nudges: domain, sweep, API, repository, mail, webhook stream, `journal_nudge`, `journal_nudge_day`, the web's nudge panel | burned (R-3): off in production, where the repository sets no `JOURNAL_NUDGE_*` value, so the panel never shows |
| `EchoDerivations` (the in-memory queue), `PageWatcher`, `JournalFeed`, the six-hour repair pass, the catch-up queue and its 24-hour scan | one owed row a page, and one worker (§7) |
| `corpusStamp`, an md5 over the account's passages and body stamps | gone: a page is reopened by what changed (§7.2) |
| `POST /v1/admin/journal/echo/sweep` | gone: with owed rows there is nothing to sweep. A rejudge is a version change |
| `journal_page`'s stamp columns and `updated_at`, `journal_sync_state`, `journal_page_revision` | the library's own rows and revisions |
| `journal.savePage`, `journal.claimPage`, claim receipts, content stamps and the content clock | gone: a page is written as any record is (engine.md A.3) |

### §2.2 What is new

- **A registry of its own,** `journal`, which hello names (engine.md §2.4).
- **Owed derivations** that outlive a restart (§7).
- **A page's text is an ordinary text of the engine,** merged as every other (engine.md §6.11).

### §2.3 Dirty shapes, and the cleaner ones chosen

Each row is a place where the quick way was open. The owner may take it back (§14).

| Dirty shape | What it costs | Chosen |
|---|---|---|
| Port the in-memory queue and the repair pass | A restart loses the queue; a second pass has to find what was lost; the daily limits reset | a row a page, written by the admission (§7) |
| Give journal the platform's pass-signing key, or one of its own | A second service could sign for any account, whatever the person answered | the platform signs one pass a call (§7.4) |
| Keep revisions in a journal table, pruned by its projection | Two stores of one fact, and the library's own table filling beside it | the library's retention has a budget (§6.3) |
| One crate for pages and Echoes | Nothing stops the page rules from reaching into Echoes, and a phone that needs the page is given Echoes too | two crates, and one direction between them (§4) |

## §3 Vocabulary

A.3's words stand: page, day, rating, delete, older version. This document adds:
- **Rails, projection, copy, credential resolution:** as roadmap-service.md §3.
- **Echo page:** a page as Echoes knows it: whether it holds writing, its source, the hash of its body, and what is owed
  for it.
- **Derivation:** making one page's echoes: cut, embed, retrieve, select, judge, store.
- **Owed:** stored as due, so a restart does not forget it.
- **Seat:** the account or the signed-out person a device's replica belongs to.

## §4 Structure

```text
services/journal/
  crates/
    echoes/     passages, reconcile, retrieval, selection, verdicts, the echo page and what it owes
    binding/    the engine binding: registry, record codec, rules, projection
    storage/    the `journal` schema, implementing the ports of `echoes`
    models/     the edges Echoes calls: the embedder, the AI service, the platform's pass door
    actions/    one file per operation the doors and the worker call
    server/     the composition root: config, HTTP routes, internal doors, the derivation worker, telemetry
  migrations/   the `journal` schema (the `sync` schema is the library's own)
  tools/copy/   the copy from the C++ database (§9)
  tests/api/    functional tests, one crate, laid out as the routes are
  check-dependencies.sh  ARCHITECTURE.md  RUNBOOK.md  Dockerfile  rust-toolchain.toml
packages/products/crates/journal/   what a page is, whoever keeps it: its day, its words, and whether they are writing
```

| Crate | May depend on |
|---|---|
| `product_journal` | nothing |
| `echoes` | `product_journal` |
| `binding` | `product_journal`, `echoes`, `sync_core`, `sync_server` |
| `storage` | `product_journal`, `echoes`, `binding`, `sync_server`, `sync_postgres` |
| `models` | `echoes` |
| `actions` | `product_journal`, `echoes`, `binding`, `sync_server` |
| `server` | every crate above, `service_process`, `service_shell`, `sync_core`, `sync_server`, `sync_postgres`, `sync_http` |
| `tools/copy` | `product_journal`, `echoes`, `binding`, `storage`, `sync_core`, `sync_server`, `sync_postgres` |

`check-dependencies.sh` enforces the table. Beside it, `echoes` may use `sha2` alone, as roadmap's domain does.
`product_journal` stands apart from the service, because the phone's app is built from it as well
([android.md](android.md) D-4). It does not know Echoes exists; only the binding's projection joins the two.

The credential, revocation, internal-door, rate-limit, CORS, settings and telemetry code is not written here a second time.
It comes from `service_shell` and `service_process` in `packages/service`
([ARCHITECTURE.md](../../packages/service/ARCHITECTURE.md) says what a product writes to be served), which serves a product
with no MCP as journal is.

## §5 Domain

### §5.1 Pages (`product_journal`)

The library writes a page: its text, its ratings and its older versions (§6). This crate holds what the service itself has
to know of one.

| Type | Holds |
|---|---|
| `Day` | a day that exists in the Gregorian calendar, years 0001–9999 |
| `Month` | the month a day is in |
| `Document` | a page's words and how they arrived, typed or spoken |

- "No writing" is one function, `Document::has_writing`, over engine.md §6.11's whitespace set, and every reader uses it.
- `Debug` prints a body's length, and never a word (P-5).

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
| `page_saves.rs` | new: what a save or a delete does to the pages of its days (§6.4) |
| `derivation.rs`, `work.rs`, `batch.rs` | new: the choice of a claim, what it is for, and what each step or admission writes |
| `signals.rs` | what the reader did with an echo, and which of it is a dismissal |
| `ids.rs`, `errors.rs` | as named |
| `ports.rs` | `Segmenter`, `Embedder`, `Curator`, `PassSigner` and the repositories |

- **INV-1 The versions stand.** For the same models, prompts and knobs, the service writes byte for byte the
  `segment_version`, `embed_version` and `judge_version` the C++ server wrote. A test pins the strings.
- The numbers are ECHOES.md's (`SelectionRules`), and the service adds none.
- Case folding and word splitting MUST agree with C++ on the shared fixtures, Cyrillic and Bengali among them, since an
  anchor decides whether an echo exists.

## §6 The engine binding (`binding`)

### §6.1 Registry

`packages/api-contract/journal/sync` holds journal's registry and the corpus of its rules, which the binding's tests run
whole.

### §6.2 Rules

A.3 is the law, and the registry states most of it: what a page holds, its bounds, that two edits of its text merge, and
that a blank text forgets the older ones. The binding adds two things: a page's day exists in the Gregorian calendar, or
the write is refused `invalid`; and the budget of older versions (§6.3). It has no commands and no inverses, and reads no
other scope.

### §6.3 Older versions

The library keeps every text a write replaces, with the time of the admission that replaced it, and prunes in the statement
that keeps one; nothing else prunes ([sync-server.md](sync-server.md) §6.4). Journal's policy is
`RevisionsKept::Within`: the newest 10 of a day, then across the account the newest 500, 8 MiB and 90 days. A page left
blank forgets its own at once, by `blankForgets`, and no other day's.

No door reads an older version: it is the operator's way to give someone back a page that was overwritten. R-9 offers a
simpler rule.

### §6.4 Projection

`project` is pure. For each `page` row an admission changed, it writes that day's echo page in the same transaction:
whether it holds writing, its source, the hash of its body, and, where the body changed, that a derivation is owed
(§7.2). A save that changed the mood alone moves no body, so it owes nothing.

A save that leaves a page with no writing owes nothing either, and is a delete: the same transaction takes the day's spans,
every echo from it or into it, and every dismissal with a text of that day, whether Echoes is on or off, and settles the
page. The pages that quoted it are looked at again with the account's other later days (§7.2). No echo is served with
either side on a page that holds no writing.

**A delete that met another device's words is one too,** though the page keeps those words (R-16). The library names each
text whose older versions an admission forgot, of a page it left as it was as well. On such a day the spans that were not
cut from the page's own body go in the same way, for they may say what was deleted.

A save that is no delete leaves the older spans until the page's next call, so that its echoes do not vanish while a person
types. **That call ends them, whatever it answers:** its cut takes their place, and a refusal takes them away, so a page that
is declined or comes to rest keeps no copy of what was edited out. A page that waits for its call keeps them as long, which
is until next month where the month's cuts are spent (§7.5).

With Echoes off nothing comes to cut a page, so there the save itself takes them, and turning Echoes off takes those of every
page that was edited since its cut. Both hold the pages before the answer is read or swept by, so neither misses the other.
A page that is at work when its person says no gets nothing either: what its call brings is refused (§7.3).

`PageSaves::follow` decides all of this, and gives the `EchoBatch` that a step of the worker gives. One writer stores either:
it names the version each row was decided on, and is refused where a row has moved. It holds the pages it saves, and where
later days are looked at again those as well, in one pass in the order of their days, so that no two writers wait for each
other.

`scopes_purged` and `account_erased` delete the account's rows from every table below, the pages held in that order first. A
span goes with its echo page, and an echo with either of its spans, by foreign keys.

| Table of schema `journal` | One row for each | Replaces |
|---|---|---|
| `echo_accounts` | account | the live queue's counters, `turnedOnSince` |
| `echo_pages` | account and day | `journal_page_curation`, the live queue |
| `spans` | passage | `journal_span` |
| `echoes` | pair of passages | `journal_echo` |
| `echo_dismissals` | pair of text hashes | `journal_echo_dismissal` |
| `echo_signals` | answer to an echo | `journal_echo_signal` |

Six tables stand where thirteen did. Product SQL names only this schema (sync-server.md §5.3).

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
    unanswered: UnansweredCalls,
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
last four judgements. `attempts` counts the tries that failed by the page's own fault. `unanswered` holds how many calls in a
row got no answer (§7.4), and since when the page waits for one.

`EchoAccount` holds the person's answer about Echoes with the time it was given, until when the account is held back,
when a paid call for it was last answered, what it spent in the last day, and how many pages of a backlog it cut this month. Both are versioned entities: a write names the version it loaded, and a lost race is an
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

The worker takes one page a pass. Each step is an action, none holds a database connection while a model is asked, and a
pass may be cut anywhere:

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
   `cut` in one transaction. A body of one passage at most is its own cut, and asks no segmenter. Any other cut is paid
   for, so a judgement that fails later does not buy it again, as today. Where the
   embedder fails after the segmenter has answered, that cut is bought again: a passage is stored with its vector or not at
   all. Where only the embedder's version moved, the stored passages are embedded again and no cut is bought. Where a delete
   took stored passages meanwhile (§6.4), the page's row has moved, and the cut is reconciled with those that are left.
3. **`JudgePage`** loads the page's passages and the account's newest 20,000, retrieves, selects and asks the curator, and
   stores the echoes and the page's new state in one transaction. An echo that names a passage cleared meanwhile is left
   out. The page is not looked at again for that alone. The choice among the passages is work for a processor, so it leaves
   the threads that serve the doors, and one page is compared at a time.

Each of these writes holds its account whole, as a push does, so no save comes between what it checks and what it stores.

If the page was saved meanwhile, its row has moved on, either write is refused, and the page is due already. So **INV-3: no
passage and no echo is stored from a body the page no longer has.** Either is refused too where the account's Echoes is off
by then, and the write names the account's row, so that a no told between the load and the write refuses it as well. So
**INV-5: no passage and no echo is stored after a no,** whichever service the answer came from.

- **Newest first, and each once.** A page draws on earlier pages alone, and needs them cut, not judged. So once a backlog is
  cut, its pages are judged from the newest back, each once. A page saved while the backlog is being cut is judged at once,
  and again when the cuts are done (§7.2). A backlog larger than a month's cuts is judged twice a page at most: once in the
  month the page is cut, and once when the whole of it is.
- One derivation runs at a time. Its passages take about 31 MB of vectors at worst (20,000 of 384 floats), and are dropped
  with it.
- A claim lasts 60 minutes, longer than two calls at their 660 s deadline each asked twice. One process owns the store
  (sync-server.md §9.2) and one worker claims, so a claim that stands when a pass begins was lost with the pass that made
  it. It is given back there **as a call that got no answer,** since it may have been paid for: the page is asked about again
  at once the first time, under a new `callId`, and after the waits of §7.4 from then on. So a page that ends the process
  each time does not take a call at each start.
- **A service told to stop begins no other step.** Between a cut and its judgement it gives the claim back itself, as a call
  that was never made, and nothing is counted. A call under way has the 5 s that a stop gives, and is lost after them.
- While the embedder is away, or still loads its weights, nothing is claimed, and it is asked again after a minute. One that
  names another version than the pass before, twice in a row, is waited for as long: under each version all is placed anew.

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
| the call was made and no answer came, or its process ended | due after the wait below, no attempt; the judgement counts, since it may be paid for | the same pause, unless the process ended |
| `pass_expired` | the platform signs once more, and the call goes again under the same `callId` | a second one is a refused pass |
| a refused pass, or an answer no background call should get | due, no attempt, and the judgement is given back | the same pause, and told to Sentry |
| `feature_unasked` or `feature_off` | due, no attempt, and the judgement is given back | the account's Echoes is off until the platform says otherwise. Where the person has answered since the claim, their answer stands |
| `404`: no account stands by that id now, which a closed one in its grace gets too | due, no attempt, and the judgement is given back | the stored answer is left alone, and the account is held back 6 h: it may be revived, and the platform owes no answer for that. If it really ends, its `DELETE` settles it |

**After a call that broke off, the repeat says whether it was paid for.** `rate_limited`, `busy`, `accounting_unavailable` and
`pass_expired` are said before the call is looked up, so after such a break they tell nothing, and count as no answer.
`paused`, `concurrency_exhausted`, `subject_exhausted` and the rest are the call's own refusal.

**Who is asked.** Each of the three services has a client of its own, which alone holds its address and its secret. None
follows a redirect or takes a proxy from the environment, since a request holds a person's words, and none holds an answer
larger than its service gives. A pass that no header can hold is a refused pass, and no call is made with it. A code that the
wire does not know is logged as `unknown`, for it may be anything.

**A page that gets no answer waits longer each time:** 6 hours, then a day, then a week, and a week each time after, for a
cut as for a judgement. One lost with its process is asked about at once the first time, and waits the same after that.
Otherwise one such page would take most of a month's cuts. It never rests, since the fault may not be its own. Any answer
starts the waits over, one that cannot be read included, and so does a save of its body. A refusal before the call was made
does not count, and a change on another page does not shorten the wait. The page's row keeps how many calls in a row got no
answer.

A resting page reopens on a new body or version. Today one that never settled is paid for on every pass; here it rests too.

### §7.5 Limits

| Limit | Value | Today |
|---|---|---|
| Judgements of one page in a day | 4 | the same, forgotten at a restart |
| Judgements of one account in a day | 160, of which 40 are kept for pages saved in the last day | 40 live, and up to 40 in each of four passes |
| Cuts of an account's backlog in a month | 100, a first guess: they must cost no more than half of its $2, or the number falls | none: a cut is part of its derivation |
| Passages read for one page | the newest 20,000 | the same |
| Echoes on a page | 10, one for each past day | the same |

- A page or an account at its daily limit stays `Due`, ready when the oldest of those judgements is a day old. An account at
  its limit is not served at all, cuts included. Once 120 are spent, only pages saved in the last day are, so an edit of an
  old day cannot keep today's page waiting.
- **A judgement counts when it is claimed**, so a restart forgets none. It is given back only where no call was made, by a
  refusal (§7.4) or because there was nobody to ask, as for a page of one sentence that comes near no other, and the page
  was not saved meanwhile. A cut of the backlog counts the same way, and one that asked no segmenter is given back as well.
- **The worker's pause** begins before the refusal that caused it is stored, so a store that takes nothing does not have the
  next call made at once. Only the answer to a paid call ends it early.
- **Ten a page, one for each past day,** holds for one judgement, as today: echoes stored before it stand beside its own.
- **Why cuts have a limit of their own.** A cut and a judgement are one paid call each, from the same $2. Without it, a
  journal large enough would spend the month on cuts and show no echo at all. The pages past the limit are cut the next
  month, and reopen the later ones as any new passage does (§7.2).

The AI service's background budgets stay the true limit on money: $2 an account a month, $30 and $3 across accounts.

## §8 Doors

### §8.1 Sync

`/journal/v1/sync/hello`, `push`, `pull` and `live`, served by `sync_http`, so a client's base is `/journal`. Caddy sends
the service `/journal/v1/*` on both hosts, ahead of the backend.

`/journal` itself stays the static landing page. The service's layer in front (address, rate limit, CORS, `request_buffers`)
is roadmap-service.md §8.1's.

**Size.** Journal's rows are few and its pushes small, so it starts with half of roadmap's workers:
- connections: 2 for the engine, 3 for the doors and the worker, 1 for the claim. That makes 6, and with roadmap's 9,
  gym's 7 and the other services' 45, 67 of the 97 PostgreSQL gives;
- memory: 128 MiB for what the doors hold, all of it theirs, 70 MiB for the page that Echoes compares, 23 MiB for the list
  of echoes that is read and 12 MiB for the lists that are sent (§8.3). The container's limit, 512 MiB, holds the sum of the
  most it can take, 504 ([the runbook](../../services/journal/RUNBOOK.md#memory)), and is measured again on the deployed
  image on the real host beside the other two.

**Database.** A database `windmill_journal` and a role of its name in the one PostgreSQL container, made by the
provisioning script the subscription, AI and analytics services use.

**Backup.** `windmill_journal` joins the backup workflow (`gym-backup.yml`) with the switch, and one of its dumps is restored and
audited.

### §8.2 Credentials

As roadmap-service.md §8.2, for `app` alone: journal has no MCP. It resolves tokens at the platform's door, caches an
answer for 30 s, drops it on revocation, and reports each session's replica. A session is deleted only once **every**
service has acknowledged (C-1).

### §8.3 REST

The routes, their status codes and their error sentences are
[the journal's ARCHITECTURE.md](https://github.com/neigrok/windmill-monorepo/blob/1780c92501de2a3894fee2aed021d0cc191c5d23/backend/products/journal/ARCHITECTURE.md)'s.

| Route | Answers |
|---|---|
| `GET /journal/v1/echoes?from&to` | `{pages: [{day, matches: [{day, text, isSelf, source, useful, occurrenceHint?}]}], pagesWritten, floorWaived}`, newest first |
| `POST /journal/v1/echoes/{day}/dismiss` | `204`; retires each pairing on the page |
| `POST /journal/v1/echoes/{day}/{match}/dismiss`, `/useful`, `/opened` | `204`, also when repeated |
| `GET /journal/v1/admin/echoes/explain/{day}` | why a page has the echoes it has, by what is stored now; the admin token in `x-admin-token`, and the owner's session. It asks no model and writes nothing, and `404` is a day Echoes knows no page of |

- The list reads the service's own tables, and the match pages' live bodies through the engine. `occurrenceHint` says which
  occurrence of the passage in that body is meant, and both apps mark the passage by it. A quote that an edit moved has no
  hint until its page is cut again, and one that the older page no longer says is not listed.
- **One list is read at a time,** whoever asks, since each holds one of the three connections that hello, the person's
  answer, `/health` and the workers need too, and may be of a whole journal. The next waits its turn 10 s at most, without a
  connection. What is sent is held in a room of its own until its last byte has left: 12 MiB, of which an account has 3 MiB
  and 4 lists at once. Without a place or room the answer is `503`.
- A list holds at most 5 000 echoes, those of the newest pages, so what it takes has a bound. The older ones are asked for by
  `to`.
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
| `POST /internal/ai-passes` with `{"account": "u-42", "feature": "echoes"}` | `200` `{"pass": "…", "expiresAt": …}`; `409` with `feature_unasked` or `feature_off`; `404` for an account that is gone, or closed and in its grace |

**What the C++ platform gains.** The C++ server gets no fixes, only what the services need:
- **C-1** One owed-calls table and one client for each service, in place of `owed_roadmap_calls`. An account's or session's
  deletion completes only when every service has acknowledged.
- **C-2** The resolve and session-replica doors take the service that asks from its secret. Journal's replica gets a
  column of its own on `sessions`, as `roadmap_replica` is, and `/v1/me` answers it.
- **C-3** `owner` on a resolved session.
- **C-4** `POST /internal/ai-passes`, over `AiPasses::serverPass` and the consent it already reads.
- **C-5** `AnswerAiFeature` owes the answer about Echoes to the journal service, in its own transaction.

## §9 The copy

`tools/copy` fills a new database once, on the day of the switch, as gym's does (gym-service.md §9): `pull.py` asks a
scratch C++ server over the restore, and the Rust program `journal-copy` does the rest in one transaction of the target.

1. **Read** each account's journal scope through that server's own sync address. By SQL the program reads what a pull does
   not say: the accounts' names, and each person's answer about Echoes, one who has written nothing included.
2. **Prove** the pull: the rows sum to the digest the server told and still keeps, at the same `seq`. A pull hides a page
   the engine never took and a value without a stamp, so every page and invitation is also held to its C++ row: the words
   by their hash, the ratings and the source as they are. No type of journal's has a life, so a spent id in that server's
   tables stops the copy.
3. **Map** to this service's registry. Version 17 lacks one field of version 16, a page's `documentStamp`. It is taken out
   by that name, and the digest is worked out again. Any other field it does not declare, or a value off its field's rule,
   stops the copy, named by day and field and never by the value. The text needs no mapping: both keep it as the engine's.
4. **Write** the records through the library's import, then the answers and the pages as Echoes knows them.
5. **Verify** what was written, read back: each head and row against the pull without that field, which the library's
   digest audit alone would not show; each account and answer against the source; what Echoes knows of each page against
   the pull. Then commit.

**A page comes to Echoes as saved when it was last saved,** not at the copy. So it is owed, and waits with the backlog: the
newest day first, 100 cuts a month and 120 judgements a day at the most (§7.5). Were it saved at the copy, every page would
count as one saved today: 160 a day, each with a cut outside the month's 100. Without writing it is owed nothing, and with
Echoes off it waits for a yes.

**Not copied** (the owner, 2026-12-23): older versions of a page, passages, echoes, and what a person said to an echo.

The report holds counts, sizes and digests, and for a failed check the scope, the day and the rule. Never a word or a rating
(P-5).

## §10 Clients

The web and the iPhone keep journal in a store of its own, which starts empty and pulls everything (roadmap-service.md §10).
- **The editor writes a page's text over the text it was typed on** (`typedOver`), so two devices' words both stay.
- **Mood and energy** are values of their own. **A delete is a blank page.**
- **Signed-out pages** join the account at sign-in as every other record does, once the person says Add.
- **On the web** the nudge panel, its hook, its API calls and its strings in eight languages are gone.

## §11 The switch

roadmap-service.md §11. Journal adds two checks: a page written on one device reads back on another, and Echoes lists an echo
once the first pages have been judged.

## §12 Observability

- **Library telemetry:** `sync.*`, as sync-server.md §10.
- **Journal's operations:** `journal.rest.<route>` and `journal.internal.<door>`, each with its outcome and duration;
  `journal.echo.derive`, one line a derivation, with its cause, its work, its outcome, counts and the code that stopped it,
  and one a pass that claims nothing for want of an embedder (`no_embedder`, `embedder_moving`);
  `journal.echo.call`, one line a paid call, with its step, the code it ended with, how often it was asked and its duration.
- **Owed work is watched,** by `journal.echo.owed` every hour: how many pages are due and ready, the age of the oldest, and
  for how long a page has waited for an answer that no paid call got. An account that is neither held back nor off nor at a
  limit, and for which nothing was derived in a day, is reported within an hour of that day:
  - a page that was ready all that time while none of the account's was taken up;
  - a page whose call got no answer (`service_unavailable`, `no_answer`, `result_gone`), while nobody's paid call got one
    since. The page and the account keep these times in their rows, so neither a restart nor a save begins the day anew,
    and a page that is deleted or turned off waits for nothing. A limit that such calls reached excuses nothing.

  Nothing did this before.
- **Sentry's names** stay `journal.echo.derive`, `.pass_refused` and `.unexpected_answer`, so its history goes on.
- **Privacy (P-5).** No body, passage, prompt, model answer, rating, pass or `callId` is a field of any span, log or Sentry
  event, and an error from a vendor or the database is reported by its class and never by its message. A test puts synthetic
  text and ratings through every door and every failure of §7.4, searches every captured line, and holds the list of the
  fields a line may have.

## §13 Testing

- **`product_journal`:** unit tests of the calendar and of what counts as writing.
- **`binding`:** journal's corpus over both stores, and the differential fuzz against the JS reference's journal.
- **`echoes`:** the recorded answers its crate already replays against C++'s.
- **Owed work:** each row of §7.2 and §7.4, a save during a derivation, a restart with work claimed, and turning Echoes on
  and off between two calls.
- **`tests/api`:** one functional crate laid out as the routes are, on a real PostgreSQL, happy paths only.
- **The copy:** against a C++ server seeded through its own doors. A tampered row stops it with the target empty.
- **On the switch day:** a page written on one device reads back on another, through Caddy.

## §14 Rulings

By the owner, on 2026-12-22 and 2026-12-23:

| | Question | Ruling |
|---|---|---|
| R-1 | When does journal move? | With roadmap and gym, in one switch with a downtime, and no old app served |
| R-2 | What of work a device has not synced? | It may be lost at the switch: new stores start empty |
| R-3 | Nudges | Burned, as roadmap's reminders were |
| R-10 | Which page is derived first in a backlog? | The newest: every page is cut first, then judged from the newest back |
| R-11 | A way back? | None. A fault after the switch is mended on the new service |
| R-12 | Two devices edit one page | Both edits stay, by the engine's text merge |
| R-16 | A delete meets words it never saw | Those words stay, alone. The deleted text does not come back, whichever arrived first |
| R-17 | What does a delete erase? | The page and its older versions, at once |

By design:

| | Question | Chosen |
|---|---|---|
| R-4 | Echoes' planned rework | After the switch. Here only the queue changes |
| R-5 | The REST reads and the server's export | Burned: no app calls them |
| R-6 | One PostgreSQL, or one for each service? | One container, a database and role for journal |
| R-7 | Who signs Echoes' passes? | The platform, one for each call (§7.4) |
| R-9 | How long are overwritten pages kept? | A.3's budget, which the library keeps (§6.3) |
