# Blocks

What the roadmap service answers of an account's blocks ([roadmap-service.md](../../../../docs/foundation/roadmap-service.md)
§7.3). An account blocks whoever owns a roadmap by naming that roadmap, and is never told whose it is: nothing in an
answer, a refusal or a line names an owner. The service replays `doors.json` against its real doors
(`services/roadmap/tests/api/public/blocks.rs`), and a phone's played service answers from the same file.

## `doors.json`

- `world` is what stands before the first request: `now`, the clock in epoch milliseconds; `roadmaps`, each with its
  `owner`, its `title` and its `visibility`, of one step and no marks; and `blocksHeld`, how many blocks an account holds
  already, each of an owner of its own.
- `session` is one run of requests in order: a later case reads what an earlier one left. A case is `name`, the `caller`
  whose session its requests carry (none where it is left out), `turned`, the visibility a roadmap's owner gives it before
  the case, and `requests`.
- A request is its `method`, its `path`, what it `send`s as JSON where it has a body, and `at`, what the clock says from it
  on. Its answer is the `status` and the whole `body`; an answer without one has no body.

## What a client goes by

- `PUT` and `DELETE` carry no body and answer `204`, however often they are sent. A `404 no-such-tree` of a `PUT` is one's
  own roadmap, one the caller may not read, one nobody holds, or another roadmap of an owner he blocked already.
- `GET /v1/trees/{id}/block` answers `{"blocked": true}` only of the roadmap the block was pressed on. Of any other it
  answers `false`, also of one nobody holds and of one whose owner is blocked by another.
- `GET /v1/blocks` answers `limit` blocks (50, at most 100) past `offset`, newest first, and `count`, how many there are.
  `title` is there only while anybody at all may read the roadmap. A block is taken back by its `treeId` alone, also when
  its roadmap is private or gone.
- An account holds 1 000 blocks. The next press is `409 block-limit`.
- Once a block is made or taken back, the account's live sockets close with `1001` and its devices open them again. To the
  account every roadmap of the blocked owner is then as one nobody holds: a pull and a `sub` answer it `not-found`, and
  the gallery leaves it out, its count too. A copy the account made earlier is its own and stays.
