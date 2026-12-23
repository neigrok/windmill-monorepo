# Windmill journal service — architecture

Journal's backend. Specification:
[journal-service.md](../../docs/foundation/journal-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

Two domain crates: `pages`, what a journal page is to the service, and `echoes`, which older passages a page echoes and
what is owed for it. Neither holds I/O, reads a clock, or knows JSON or an engine type. Two crates put journal on the sync
library: `binding` and `storage`. Two more are Echoes at work: `models`, the services it asks, and `actions`, its worker's
steps and what the doors will call. The doors come later, and with them the program that runs any of it.

### `pages`

It depends on no crate.

- **Day** (`day.rs`): one that exists in the Gregorian calendar, from year 1 to 9999, and the month it is in.
- **Clock** (`clock.rs`): an instant the server's wall clock reads, and the month it falls in.
- **Document** (`document.rs`): a page's words and how they arrived, with the one test for writing, over ECMAScript's
  whitespace. `Debug` prints a body's length, and never a word.
- **Errors** (`errors.rs`): why a text names no day.

A page's text, its ratings and its older versions are the engine's.

### `echoes`

It depends on `pages` and `sha2`. Its first half makes a page's echoes, each file a step that takes the one before it:

- **Passages** (`passages.rs`): `Atoms`, the finest cut of a body, grouped into units at the starts a segmenter names.
  A passage is always the body's own bytes.
- **Reconcile** (`reconcile.rs`): a page's new passages with the ids and the vectors that its old ones already have,
  and which of the old ones are gone. A page that another embedder placed has changed, though its words stand.
- **Vocabulary, retrieval, selection** (`vocabulary.rs`, `retrieval.rs`, `selection.rs`): the words that may anchor an
  echo, the nearest passages of each age band, and the ones chosen of them, with a trace of why. Every number is in
  `rules.rs`.
- **Verdicts** (`verdicts.rs`): the question a curator is asked, and what its answer keeps and takes away.
- **Versions** (`versions.rs`): what made a stored cut or judgement. The strings are the C++ server's, byte for byte,
  and `prompts/` holds the two prompts they digest: an edit there cuts or judges every page again. The embedder names
  its own version, so a test reads that string from [embedder.js](../embedder/embedder.js).

Its second half decides what is owed, when, and for whom:

- **Work** (`work.rs`): what a claim is for, and the judgements of the last day, which bound a page as they do an
  account.
- **Echo page** (`echo_page.rs`): due, claimed, settled or resting. A claim is known by its end, so a page that was
  saved meanwhile takes no late answer. The quiet after a save grows with the day's judgements, so the last falls
  after the writing. The wait after a call without an answer grows too, from 6 hours to a week. A page without writing
  is owed nothing.
- **Echo account** (`echo_account.rs`): the person's answer, until when the account is held back, and what it has
  spent. A part of each day's judgements is kept for pages saved in it.
- **Answers** (`answers.rs`): every way a call can fail, whether it was paid for, and how long the worker pauses.
- **Derivation** (`derivation.rs`): `DueAccount` chooses the next claim, what was just saved first and every cut before
  a judgement, and `Claim` turns each step's outcome into a batch.
- **Page saves** (`page_saves.rs`): what an admission's pages are to Echoes. A deleted page loses its passages and the
  pairs waved apart on it, and the later days are looked at again. What was edited out goes at the next cut, or at once
  while Echoes is off.
- **Signals** (`signals.rs`): what the reader did with an echo. One waved away is a `Dismissal` of its two texts.
- **Batch** (`batch.rs`): all that one step or one admission stores, whole or not at all. `Sweep` is a change to more
  pages than it names: `EchoBatch::locks` says which pages the writer has to hold, and `saved_pages` what it saves of them.
- **Ports** (`ports.rs`): what the models and the storage implement. The tables are read by a port each and written by
  one, `BatchWriter`.

No type that holds a person's words, their hash, a vector, a pass or the name of a call prints it.

### `binding`

Journal on the library's ports, over journal's committed registry:

- **Rules** (`rules.rs`): a page's id is a day that exists. The registry states every other rule.
- **Binding** (`binding.rs`): the budget of older versions, and that journal has no command, no inverse and reads no other
  scope.
- **Page codec** (`page_codec.rs`): a page's row to its day and `Document`.
- **Stored pages** (`stored_pages.rs`): a page's `Document` as the engine holds it, for a step that comes after its save.
- **Projection** (`projection.rs`): an admission's changed pages and forgotten texts as `PageSaves`, whose batch is stored
  in the admission's own transaction. A purge and an erasure take every row of the account.

### `storage`

The schema `journal`, in `migrations/`, a file for each of its six tables. One type, `PgEchoTables`, stands behind every
port of them.

- **Echo tables** (`echo_tables.rs`): the one writer. It takes the account's row, then its pages in the order of their
  days, and refuses a batch whose row has moved. The passages of each page it saves without a cut go.
- **Echo accounts, echo pages** (`echo_accounts.rs`, `echo_pages.rs`): the two versioned rows. A save is one statement
  that matches the version it was decided on or changes nothing.
- **Spans, echoes** (`spans.rs`, `echoes.rs`): a passage goes with its page's row, and an echo with either of its passages,
  by foreign keys, so no delete can forget one.
- **Echo dismissals, echo signals** (`echo_dismissals.rs`, `echo_signals.rs`): what the reader said of an echo, each thing
  once, and nothing of one whose passage is gone.

### `models`

`EchoModels`, one HTTP client behind the four model ports. It holds no pass, retries nothing but one call that broke off,
and reads every answer by its code.

- **Platform** (`platform.rs`): a pass for one account and one call, or whether the person, the account or the platform is
  why there is none.
- **AI service** (`ai_service.rs`, `answer_stream.rs`): the segmenter's question and the curator's, on the text door. A
  call that broke off is asked again under its name within the same 660 seconds, and is charged once. `CallEnd` is what
  each word of the wire means to Echoes. One line a call: its step, code, asks and duration.
- **Embedder** (`embedder.rs`): its version, and vectors that have to be of that version.

### `actions`

Each loads what it decides on with the store's epoch, has `echoes` decide, and stores the batch under the account's own
write, which a push and an erasure wait for. A row that moved meanwhile has the action load and decide again, three times at
most; an account that was erased meanwhile ends it.

- **Derive echoes** (`derive_echoes.rs`): one pass of the worker, and how long to rest after it. It gives back the claims
  that a cut pass left, then has one page claimed, cut and judged, or refused. Its pause after a refusal is in memory.
- **Claim derivation, cut page, judge page, refuse call** (`claim_derivation.rs`, `cut_page.rs`, `judge_page.rs`,
  `refuse_call.rs`): the steps of one derivation. The call is made once, before the write that may have to be tried again.
- **Release claims, reopen outdated** (`release_claims.rs`, `reopen_outdated.rs`): what a pass does before and beside them.
- **Answer echoes, signal echoes** (`answer_echoes.rs`, `signal_echoes.rs`): the person's yes or no, and what they did with
  an echo. Either may be told twice.
- **Calls** (`calls.rs`): a paid call under a pass signed for it alone, signed once more where that expired.

## Tests

Each rule is pinned beside its code. `echoes/tests/walk` runs two accounts through random saves, claims,
answers, lapses, restarts, new versions and a clock set back, over a small store that writes a batch as storage will. It
checks after each step that no page is forgotten, paid for twice or judged from a body it no longer has. Beside it, short
stories hold what a person would notice: a backlog, a writer who pauses, a new embedder, an edit of an old day, a page
that is never answered.

`storage/tests/rails` runs the binding over the memory store and over PostgreSQL: journal's corpus whole; and histories of
three devices that type on one page, which `fuzz.mjs` draws and the JS reference admits. `JOURNAL_FUZZ_SEED` and
`JOURNAL_FUZZ_HISTORIES` ask the memory store for others. On PostgreSQL alone:

- `echo_pages.rs`, `echo_tables.rs`: each table read back as it was last saved; a sweep held to `Sweep::apply` on pages of
  every state; a write that names an old version refused; the rows the schema refuses.
- `forgetting.rs`: a deleted page's words are looked for in every table of the database, and after an account's erasure
  every table of the schema must be empty of it. The test asks PostgreSQL for the tables, and fails for one it has not
  filled, so a new table cannot be forgotten.
- `locks.rs`: a second connection finds which rows a writer holds while it waits. Every wait in it is bounded.

`models/tests/wire` asks played services over a loopback address, by the wire that `packages/api-contract/ai/wire` pins, and
looks for a person's words in every line that was logged. `actions/tests/postgres` runs the worker beside the engine on a
database of its own, with the platform, the AI service and the embedder played: a page pushed gets its echo, and whatever is
saved, deleted or erased while a call is out takes nothing from its answer.

The PostgreSQL tests are built where `JOURNAL_TEST_DATABASE_URL` names a server on which the role may create databases:

```sh
JOURNAL_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' cargo test
```

## Dependency rule

`check-dependencies.sh` holds the crate table of the specification: an edge it does not name fails. Beside the table,
`pages` and `echoes` may depend on `sha2` alone. It also holds `binding` and `storage`
to the library's rule for a product's SQL, which names no table of the engine's, and keeps every comment to one line.
