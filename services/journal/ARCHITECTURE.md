# Windmill journal service — architecture

Journal's backend, rewritten in Rust from the C++ `backend/products/journal`. Specification:
[journal-service.md](../../docs/foundation/journal-service.md). The repository's layout is in
[STRUCTURE.md](../../STRUCTURE.md); this file holds what of the service exists and its dependency rule.

## What exists

The workspace and its first crate, `pages`: what a journal page is, and how a save or a signed-out claim changes it.
It holds no I/O, reads no clock, knows no JSON and no engine type, and depends on no crate. The sync binding,
Echoes, storage, the actions and the doors come later; until they do, nothing calls it.

- **Day** (`day.rs`): one that exists in the Gregorian calendar, from year 1 to 9999.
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

## Tests

Each rule is pinned beside its code. `tests/vectors` claims the cases a page's rules decide in
[admit.json](../../packages/api-contract/journal/sync/corpus/admit.json), version 17's, and
[values.json](../../packages/api-contract/journal/domain/values.json), and names each case it leaves to the engine
or its binding.

## Dependency rule

`check-dependencies.sh` holds the crate table of the specification: an edge it does not name fails. Beside the table,
`pages` and `echoes` may depend on `sha2` alone. It also keeps every comment to one line.
