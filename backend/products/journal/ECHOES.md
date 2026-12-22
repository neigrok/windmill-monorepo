# Echoes

An echo pairs a saved journal page with older passages from the same writer. It shows the original
text and the time between the two pages. Echoes are found for a signed-in writer whose account has
turned Echoes on ([AUTH.md](../../AUTH.md), AI services); for an account whose Echoes is unasked or
off, nothing of a page reaches the AI service and no echo is found. Their two model calls go to the
[AI service](../../../docs/foundation/ai-service.md) as the writer's background work, paid from
Windmill's own background budgets and never from the writer's AI allowance
([Echoes on the AI service](../../../docs/foundation/echoes-on-ai-service.md)).

## Product contract

- Matches reach backward: `match_day < trigger_day`.
- Both passages must share a low-frequency lexical anchor. Similar vectors alone are insufficient.
- Do not infer resolutions, life events or patterns from absent entries. A total is valid only when
  every item it counts is visible and reachable. A named page may say that it has no echo.
- Re-locate every quote in the live page before rendering it, comparing text in NFC
  (`packages/api-contract/journal/domain/echo-quotes.json`). Do not render a quote that no longer
  exists; compute the visible count after this check.
- A page carries at most ten cards, with at most one card per past day. Echoes remain attached to
  their pages, including when the reader reaches a page through another echo.

## Pipeline

`EchoSweep::derive` performs these steps:

1. Segment a changed body into idea units.
2. Reconcile units against stored passages to retain their `span_id` identities.
3. Embed passages without a reusable vector.
4. Retrieve older candidates across age bands.
5. Select candidates using deterministic rules, dismissals and page limits.
6. Ask the curator whether each pair relates and whether it concerns the writer.
7. Persist spans, verdicts and the versions actually stored.

The ports are `Segmenter`, `Embedder`, `Curator` and `EchoRepository`. The domain owns passage
boundaries, identity reconciliation and selection. Adapters own vendor calls and Postgres.

`AiServiceSegmenter` and `AiServiceCurator` ask the AI service's text door through
`platform/ai_service/AiServiceClient`, under a pass the backend signs for the writer's account: the class `medium` at effort `low`, up to 16,000 output tokens,
uncached, for the feature `echoes`, which is also the call's label (`adapters/llm/EchoModel.h`). Each
step sends its prompt as the system text and the page as the one user message, and reads its answer
against the step's JSON schema. Without the pass signer
(`AI_PASS_PRIVATE_SEED`, `AI_PASS_KID`) or `AI_SERVICE_URL`, the root supplies `RuleSegmenter` and an
unconfigured curator; no echo pass runs. The embedder is the self-hosted multilingual sidecar described in
[its runbook](../../../services/embedder/README.md). Browser search maintains a separate index.
All three ports must be configured for a pass to run.

### The writer's answer

The account's answer for `echoes` (`GET`/`PUT /v1/me/ai-services`, [AUTH.md](../../AUTH.md)) decides
whether Echoes does any work for it. Two points hold it:

- **Where an account's work becomes due.** `EchoSweep` reads the answer before it takes any page of
  an account: the saved page the live queue hands it, and each account the repair pass, the
  operator's sweep and rejudge and the catch-up below take. An account whose Echoes is unasked or off
  is given no work at all: no cut, no embedding, no span, no curation row. Its pages stay due, and
  the report counts it in `accountsWithheld` (the saved page also in `pagesWithheld`).
- **The client.** `AiServiceClient` reads the answer for the question's feature before every call
  and asks nothing when it is not on, ending the question `feature_unasked` or `feature_off`. Every
  path to the AI service passes it, the explain door included, which reports the word as its
  `error` or `curationFailure`. A sweep that meets it, because the account turned Echoes off while
  its pass ran, withholds the page: no curation row, no attempt counted, the page stays due, and the
  account's part of the pass ends.

Turning Echoes on (`AnswerAiFeature`, which tells `EchoSweep::turnedOn`) queues the account's own pass
onto the repair heartbeat's loop, its newest due pages first, up to 40, and their inbound pages; it
runs once the passes queued before it have, and an account already waiting is not queued twice. The
queue is in memory, so the repair pass is what makes the catch-up certain: it scans every account that
turned Echoes on in the last 24 hours beside the accounts that wrote (`ai_consent.stored_at_ms`). A
catch-up the AI service stops, at the live derivation's call in flight (`concurrency_exhausted`) or a
spent budget, ends there, and one a restart drops never runs; either way its pages stay due for that
pass. Turning Echoes off stops every
question asked after it; a call already with the service finishes and its page lands as usual. Echoes
found before stay stored and are read as before, except those of a page since emptied
([Persistence](#persistence)), which go whatever the answer is.

### Segmentation and identity

`atomsOf` cuts deterministic byte spans. The model returns only atom start indices, such as
`{"starts":[1,3,4]}`; passage text always comes from the original body. The grammar handles line
breaks, terminators, semicolons, colons, spaced dashes, inline list markers and commas in long atoms.
Change `kAtomGrammarVersion` when that grammar changes.

`unitsFrom` repairs duplicate, unordered and out-of-range starts. An empty start list for a page
with multiple atoms is a failure, so that page remains due. `unitsDiscarded` reports unusable
indices. Empty pages and a single short atom require no vendor call.

Segmentation is reused when the stored raw-body digest and segmenter version match. A missing
digest is unknown and requires a new cut. A page with no stored spans is revisited, but an empty
body needs no vendor call. Spoken and typed pages use the same segmentation path.

`SpanReconcile` matches whitespace-normalized text, preserving `span_id` for surviving passages;
duplicates match in document order. `(day, ord)` is only a coordinate. Vector reuse additionally
requires byte-identical passage text and the current embedding version. Dismissals use the content
hashes of both passages, so they survive re-segmentation.

### Retrieval and selection

`SelectionRules` in `domain/EchoSelection.h` is the source of defaults. `selectForPage` is shared by
the sweep and the explain endpoint.

1. Retrieve the best `perBand` candidates at least `minDayGap` days older, separately from the
   7–30 day, 1–3 month, 3–12 month, 1–3 year and 3+ year bands.
2. Suppress a refrain when its neighbor count reaches
   `max(refrainCrowd, ceil(refrainShare * historySize))`.
3. Drop identical normalized text and pairs above the restatement threshold.
4. Require a shared uncommon word. Tokenization uses Unicode code points and case folding;
   `AnchorVocabulary` counts document frequency in the writer's passages. Below `vocabularyFloor`,
   only the built-in English common-word list applies.
5. Collapse similar candidates into families, represented by their oldest member; apply recency
   and calendar-month quotas, while guaranteeing the oldest qualifying candidate a slot.
6. Apply dismissals, keep the highest-scoring pairings per past day, then apply the page cap.

The trace records each candidate's fate: selected, not retrieved, restatement, no anchor, family
member, recency quota, month quota, outranked, dismissed, same day or page cap.

The curator sees candidates chronologically without their cosine scores. It returns a relation
score and `speaker: self | other`, never display copy. Its floor is 0.6: shared themes or generic
states alone do not qualify. Model, effort, prompt digest and relation floor are part of its version.
The model is the one the AI service serves `medium` from, `claude-sonnet-5`, named by hand in
`EchoModel.h`; both steps' versions are pinned by their tests.

### Re-derivation and deletion

`replaceEchoes` removes pairings with missing spans and pairings actively rejected by the curator,
`no_anchor` or `restatement`. Losing a quota, family selection or page cap does not retract a
previously accepted echo. A declined call clears all echoes for that trigger page.

The repair pass follows inbound references when a matched page changes, bounded by
`SweepBudget::inboundPerPage`. A fingerprint of the writer's span corpus also reopens stale pages
when passages change or disappear. A page with unchanged body bytes reuses its units and vectors.

`journal_page_curation` stores three versions:

| Version | Invalidates |
|---|---|
| `segment_version` | passage boundaries |
| `embed_version` | vectors |
| `judge_version` | curator verdicts and `SelectionRules` |

`judgeVersion` includes every selection knob. Add a new knob to its digest. For an algorithm change
not represented by those values, the admin sweep accepts `rejudge=1`. Rejudging reuses stored cuts
and matching vectors; changed bodies or absent spans still require segmentation.

Only `ok`, `empty_ok` and `refused` settle a page and advance its derivation stamps. A step that
fails lands the page where `EchoSweep::fateOf` puts the word it failed with
([Echoes on the AI service §5](../../../docs/foundation/echoes-on-ai-service.md#5-what-an-answer-does-to-the-work)):

| The AI service says | The page | The pass | Told to Sentry |
|---|---|---|---|
| `ended` `declined` | `refused`, settled | goes on | |
| `ended` `truncated` | `truncated`, an attempt counted | goes on | `journal.echo.derive` |
| `failed` `provider_failed` or `provider_rejected`; `invalid_request`, `too_large`, `conflict` | `transport`, an attempt counted | goes on | `journal.echo.derive` |
| an answer that cannot be read, or `ended` `tool_calls` | `schema_invalid`, an attempt counted | goes on | `journal.echo.derive` |
| `result_gone` or `call_unknown` when a broken stream is asked again | `budget_limited`: deferred, no attempt counted; the next pass asks under a new `callId` | goes on | |
| `subject_exhausted`, `concurrency_exhausted`, `rate_limited`: the account's own | `budget_limited`: deferred, no attempt counted | the account's part ends | |
| `background_exhausted`, `busy`, `paused`, `accounting_unavailable`, `provider_unavailable`: the service's own; no answer at all | `budget_limited`: deferred, no attempt counted | ends | |
| a `pass_` code (a `pass_expired` the client met twice) | `budget_limited`: deferred, no attempt counted | ends | `journal.echo.pass_refused` |
| `free_month_exhausted`, `free_day_exhausted`, or any other code | `budget_limited`: deferred, no attempt counted | ends | `journal.echo.unexpected_answer` |
| nothing: `AiServiceClient` answers `feature_unasked` or `feature_off` for an account whose Echoes is not on | withheld: nothing recorded, no attempt counted, stays due | the account's part ends | |

"The pass" is the repair pass: a page a stopped pass did not ask stays due with no attempt counted, and
a live derivation, one saved page, stops nothing past itself. The repair pass is one request, so
Sentry hears at most its first told page; so is one account's catch-up when it turns Echoes on
(`journal.echo.catch_up`), and each live derivation is a request of its own. A withheld page tells
Sentry nothing. Calls the AI service has given no answer to for 15 minutes are reported as
`ai_service.unreachable`.

A refusal reopens only on a body edit or pipeline version change, not corpus movement. Version claims
are recorded after the corresponding spans are stored. `attempts` counts unsettled passes in a row,
and a deferral counts none. Six of them stop only a page whose stamps and versions already matched; a
page that never settled, or that a save, a moved corpus or a changed version reopened, stays due
however many it has.

## Scheduling and limits

`JournalFeed` notifies `EchoDerivations`, the `PageWatcher`, after each committed page change. The
watcher queues work under a short mutex; derivation runs on its own thread, round-robin across
accounts. The queue drains every second. `LiveDerivationRules` defaults are:

| Limit | Default |
|---|---|
| Quiet time after save | 8 seconds |
| New text that bypasses quiet time | 400 bytes |
| Derivations per page per rolling day | 4 |
| Derivations per account per rolling day | 40 |
| Pending pages per account | 5 |

Deferred, withheld and unqueued pages remain due. A six-hour repair heartbeat scans the accounts that
wrote or turned Echoes on in the last 24 hours, with 40 pages per account, 20 inbound pages per
changed page and ten echoes per page. Turning Echoes on queues the same pass for that one account,
newest pages first, onto the heartbeat's loop (`journal.echo.catch_up`, a request of its own).

The AI service admits each call as background work: it draws on the account's background month and
the shared background month and day, under an hourly ceiling, with one call in flight an account and
nothing from the writer's allowance ([AI service §3](../../../docs/foundation/ai-service.md#3-tiers)).
A spent budget, a second call in flight or the service being down defers the page with no attempt
counted, and nothing is shown to the writer. The AI service's call rows under the label `echoes` hold
what Echoes costs.

`WarmEchoRepository` caches a corpus per account and embedding version for 15 minutes, and serves it
only while storage's corpus fingerprint is the one it was taken at, so passages deleted since are not
served. A span write is spliced into a copy that stood at the fingerprint storage had before the write;
any other copy, or one of another embedding version, is dropped. The repository returns at most the
newest 20,000 passages. Older passages remain stored but cannot be retrieved by this projection.

## Persistence

[The schema](../../db/schema.sql) defines the tables and constraints:

| Table | Purpose |
|---|---|
| `journal_span` | stable passage IDs, offsets, text/body digests, vectors and embedding version |
| `journal_echo` | accepted span pairs, relation, cosine, speaker and curator version |
| `journal_echo_dismissal` | retired pairs keyed by both content hashes |
| `journal_echo_signal` | opened/useful/not-useful feedback with the judged model version |
| `journal_echo_offer_dismissal` | a page's retired offer |
| `journal_page_curation` | body/corpus stamps, pipeline versions, outcome and attempts |

An accepted save that leaves a page with no writing deletes the day's passages with their vectors, and
every echo from that day or into it, in the transaction that stores the page (`PgPageEchoes`).
It calls no model and does not read the account's answer. The pages that quoted it are looked at again by
the repair pass, since the corpus moved. The read never serves an echo with either side on a page that
holds no writing.

A pass that comes late brings nothing back. Passages are stored only while the page holds the text they
were cut from, and an echo only while both its passages stand. Both writes take the page's row before
their own, as the save does, so a save and a pass wait for each other and do not deadlock.

Vectors are little-endian float32 `bytea`. There is no thread table or inferred lifecycle. Relations
are recomputed from the passages.

## API

| Route | Purpose |
|---|---|
| `GET /v1/journal/echoes?from=&to=` | owner-only page echoes |
| `POST /v1/journal/echoes/{triggerDay}/offer/dismiss` | retire the offer |
| `POST /v1/journal/echoes/{triggerDay}/dismiss` | retire every pairing on a page |
| `POST /v1/journal/echoes/{triggerDay}/{matchDay}/dismiss` | retire a past-day pairing |
| `POST /v1/journal/echoes/{triggerDay}/{matchDay}/useful` | positive feedback |
| `POST /v1/journal/echoes/{triggerDay}/{matchDay}/opened` | record opening the older page |
| `POST /v1/admin/journal/echo/sweep` | repair pass; admin token required; accepts `sinceMs` and `rejudge` |
| `GET /v1/admin/journal/echo/explain/{day}` | read-only explanation; admin token and owner session required |

Register `offer/dismiss` before `{matchDay}/dismiss`, or Drogon binds `offer` as a date. Pair and
page dismissal routes write content-hash dismissals and `not_useful` signals and return 204 on retry.

The read returns `{pages, pagesWritten, floorWaived}`. Pages carry `day`, `entitled`, `offerRetired`
and `matches`; matches carry `day`, `isSelf`, `source`, `useful`, `text`, `withheldWords` and optional
`occurrenceHint`. Full text is served to all signed-in writers; compatibility fields remain
`entitled: true` and `withheldWords: 0`. The occurrence hint is subordinate to the exact-text check
and is absent when the body changed under the stored span.

The explain endpoint writes nothing. It always embeds the page's passages, calls the curator only
with `curate=1`, and re-segments with `recut=1`. Query parameters include every selection knob,
`echoesPerPage` and `nearest`; malformed values fall back to defaults. The response reports the
actual rules, due state, pipeline versions, corpus size and selection trace.

## Client contract

Render newest matches first, calculate distance from the ISO days, and suppress marks below the
corpus floor unless `floorWaived` is true. Label non-self and spoken passages separately. Marks
appear in page focus, not canvas zoom. Avoid revisiting a day already in the current echo chain,
show depth and provide a route home. There is no pending-state endpoint or progress spinner.

## Known limits and evaluation

- Reusing an unchanged vector also preserves a malformed but well-shaped result. Re-embedding it
  requires an embedding version change; there is no per-passage repair command.
- The corpus fingerprint includes body stamps, so a mood-only save can reopen other pages for
  curation even when their candidates did not change. Candidate-set comparison is not implemented.
- A page emptied in the moment between a span write and the fingerprint read after it stays in the warm
  corpus until the corpus next moves, 15 minutes at most.
- Atom boundaries cannot split short unpunctuated thoughts. Browser search still uses an English
  embedding model even when the archive contains another language.
- Human quality evaluation is pending: retrieval recall@40 on at least 100 labeled pairs should
  reach 0.90 for pairs older than three months and 0.60 for different-word pairs; kept-echo precision
  should reach 0.85. `journal_echo_signal` records feedback with the curator version.
