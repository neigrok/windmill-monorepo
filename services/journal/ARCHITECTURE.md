# Windmill journal service — architecture

Journal's backend, rewritten in Rust from the C++ `backend/products/journal`. Specification:
[journal-service.md](../../docs/foundation/journal-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and its two domain crates: `pages`, what a journal page is and how a save or a signed-out claim changes
it, and `echoes`, which older passages a page echoes and what is owed for it. Neither holds I/O, reads a clock, or knows
JSON or an engine type. The sync binding, storage, the models, the actions and the doors come later; until they do,
nothing calls either.

### `pages`

It depends on no crate.

- **Day** (`day.rs`): one that exists in the Gregorian calendar, from year 1 to 9999, and the month it is in.
- **Document** (`document.rs`): a page's words, its two ratings and how the words arrived. `Document` is what a write
  may leave: its `Body` within the bound, and empty where it holds no writing. `HeldDocument` is what a page holds,
  not judged, since a page from before the bounds may be longer than a write may be, or rated without a word. It has
  the one test for writing, over ECMAScript's whitespace. `Document::joined` makes one document of a day written in
  two places; a text already part of the other, in whole words, is not added again. Neither rule knows of claims.
  `Debug` prints a body's length, and never a word or a rating.
- **Clock** (`clock.rs`): `DocumentStamp`, by which the later of two documents stands, and `ContentClock`, the
  server's own clock for the stamps it mints. Both are apart from the engine's stamps and clock.
- **Claim** (`claim.rs`): what a signed-out device wrote on a day, and the receipt that it reached the account.
- **Page** (`page.rs`): `held`, a page as its row holds it; `first`, a day's first save; `save` and `claim`, each a
  pure step from the page that stands to what is to be stored. A write is stored only through the last three.
  `save` takes the stamp of the page the save was written on. So a clearing empties that page and no other, and the
  blank page keeps that stamp in `cleared_over`: up to it, and no further, it stands against saved words.
- **Errors** (`errors.rs`): a value outside its bound, a body too long, a clock at its end, and why a claim is
  refused. No message repeats a person's words or ratings.

The binding keeps what is the engine's: the codes a refusal answers on the wire, the refusal of U+0000, and the
digest of a claim's raw arguments, by which it tells a retry from another claim under the same id.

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

## Tests

Each rule is pinned beside its code. `pages/tests/vectors` claims the cases a page's rules decide in
[admit.json](../../packages/api-contract/journal/sync/corpus/admit.json), version 17's, and
[values.json](../../packages/api-contract/journal/domain/values.json), and names each case it leaves to the engine
or its binding. `echoes/tests/walk` runs two accounts through random saves, claims, answers, lapses, restarts, new
versions and a clock set back, over a small store that writes a batch as storage will. It checks after each step that no
page is forgotten, paid for twice or judged from a body it no longer has. Beside it, short stories hold what a person
would notice: a backlog, a writer who pauses, a new embedder, an edit of an old day, a page that is never answered.

## Dependency rule

`check-dependencies.sh` holds the crate table of the specification: an edge it does not name fails. Beside the table,
`pages` and `echoes` may depend on `sha2` alone. It also keeps every comment to one line.
