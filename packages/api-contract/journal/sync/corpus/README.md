# Journal's sync corpus

The vectors of journal's sync, run against `../journal.registry.json` and journal's product binding (engine.md Appendix A.3).
`../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and they are
never edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and `--check` fails
while they differ from what the reference generates. Their conventions, constants and client-step language are the
engine corpus's ([../../../sync/corpus/README.md](../../../sync/corpus/README.md)).

## The binding

A page is `page` keyed by its day, and a write of it is an ordinary write: `body` is a text sent with the text it was
typed over as its base, `mood`, `energy` and `source` are registers. A delete writes the empty page. The
binding adds two rules: a page's day exists in the Gregorian calendar, from year 1 on, and a page's older versions are
kept within a budget, a day's newest ten, then the account's newest 500, its newest 8 388 608 bytes, and none older than
90 days. What two edits of one page leave, and what a blank page forgets, are the engine's (§6.11, `blankForgets`).

## The files

- `admit.json`: the engine's `admit/*.json` shape. Both orders of a delete and an edit made without seeing it, two
  edits of one day, a page that signed-out work joins, ratings as registers, the bound of a text, days that do not
  exist, and no page written by the server or a command.
- `client.json`: the client-step language, with journal's registry. Signed-out pages up to the account they join, edits
  typed over a page that moved, and a delete made offline.
- `hello.json`: the engine's `pull/hello.json` shape: which rows make an account hold journal records.
- `revisions.json`: the budget alone. `input.revisions` are `{day, rev, bytes, archivedAt}`, each a body of that many
  ASCII bytes; `input.replaced` are the days whose page a write replaced, and `serverNow` its instant. `expect.kept`
  names the revs that stay.
