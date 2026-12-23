# Windmill journal service — architecture

Journal's backend. Specification:
[journal-service.md](../../docs/foundation/journal-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

Two domain crates: `pages`, what a journal page is to the service, and `echoes`, which older passages a page echoes and
what is owed for it. Neither holds I/O, reads a clock, or knows JSON or an engine type. Two crates put journal on the sync
library: `binding` and `storage`. The models, the actions and the doors come later; until they do, no program runs any of
it, and nothing cuts a page into passages or judges one.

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
- **Batch** (`batch.rs`): all that one step stores, whole or not at all. `Reopening` is a change to more pages than a
  step loads: storage makes it in one statement, and `Reopening::apply` is the rule that statement has to follow.
- **Ports** (`ports.rs`): what the models and the storage will implement.

No type that holds a person's words, their hash, a vector, a pass or the name of a call prints it.

### `binding`

Journal on the library's ports, over journal's committed registry:

- **Rules** (`rules.rs`): a page's id is a day that exists. The registry states every other rule.
- **Binding** (`binding.rs`): the budget of older versions, and that journal has no command, no inverse and reads no other
  scope.
- **Page codec** (`page_codec.rs`): a page's row to its day and `Document`.
- **Projection** (`projection.rs`): what Echoes makes of an admission's pages, in the admission's own transaction.
  `PageSaves::follow` decides it. A page left without writing loses its passages, and later pages of the account are
  looked at again. A purge and an erasure take every echo page of the account.
- **Echo tables** (`echo_tables.rs`): what the projection asks of storage, and no more.

### `storage`

The schema `journal`, in `migrations/`: `echo_pages`, `spans` and `echoes`. A passage goes with its page's row and an echo
with either of its passages, by foreign keys, so no delete can forget one, and `echoes` needs no repository.

- **Echo pages** (`echo_pages.rs`): the rows are locked in the order of their days, and each save moves the version, so a
  worker's late write is refused. `reopen_later` is `Reopening::Later` in one statement.
- **Spans** (`spans.rs`): so far a day's passages are only cleared.

## Tests

Each rule is pinned beside its code. `echoes/tests/walk` runs two accounts through random saves, claims,
answers, lapses, restarts, new versions and a clock set back, over a small store that writes a batch as storage will. It
checks after each step that no page is forgotten, paid for twice or judged from a body it no longer has. Beside it, short
stories hold what a person would notice: a backlog, a writer who pauses, a new embedder, an edit of an old day, a page
that is never answered.

`storage/tests/rails` runs the binding over the memory store and over PostgreSQL: journal's corpus whole; and histories of
three devices that type on one page, which `fuzz.mjs` draws and the JS reference admits. `JOURNAL_FUZZ_SEED` and
`JOURNAL_FUZZ_HISTORIES` ask the memory store for others. On PostgreSQL alone, `reopen_later` is held to
`Reopening::apply` on pages of every state, and an erased page's words are looked for in every table of the database. After
an account's erasure, every table of the schema must be empty of it. The test asks PostgreSQL for the tables, and fails for
one it has not filled, so a new table cannot be forgotten.

The PostgreSQL tests are built where `JOURNAL_TEST_DATABASE_URL` names a server on which the role may create databases:

```sh
JOURNAL_TEST_DATABASE_URL='postgresql:///postgres?host=/tmp' cargo test
```

## Dependency rule

`check-dependencies.sh` holds the crate table of the specification: an edge it does not name fails. Beside the table,
`pages` and `echoes` may depend on `sha2` alone. It also holds `binding` and `storage`
to the library's rule for a product's SQL, which names no table of the engine's, and keeps every comment to one line.
