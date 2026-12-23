# Journal's rails corpus

The vectors of journal's sync rails ([journal-service.md](../../../../../docs/foundation/journal-service.md) §6.1), run
against `../journal.registry.json` as `../composition.json` composes it (version 17, minimum 17) and journal's binding.
`../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and they are never
edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and `--check` fails while they
differ from what the reference generates.

Their shapes, conventions, constants and journal's binding are the engine corpus's
([../../../sync/corpus/README.md](../../../sync/corpus/README.md), "The journal product"), but for `carry.json`:

| File | Role | What it holds |
|---|---|---|
| `admit.json` | server | Every case of `sync/corpus/journal/admit.json`, in its order and with its outcome, its saves naming the page that stands. Then the whole words, a save's order of refusals, the older versions of a day cleared before or after a claim of it, or before the server knew the rule, and what a clearing had seen (below). |
| `revisions.json` | server | The cases of `sync/corpus/journal/revisions.json`. |
| `claim-edit.json` | client | Every case of `sync/corpus/journal/claim-edit.json`, then two reconciliations that whole words decide. |
| `client.json`, `content-clock.json` | client | The cases of the shared files of those names. |
| `carry.json` | client | The carry from the shared store to journal's own, and the unsent pages it leaves (below). |

The registry differs from the shared one in the device row `unsentPage:<day>`, which is `localOnly` and never sent, in the
argument `over` of `journal.savePage` and in the field `clearedOver` of a page.

## Whole words

From version 17 a text is already part of another only where it stands there between whitespace or the other's edges
(engine.md A.3, `claimPage` step 2). Up to version 16 any run of letters is enough. In one case version 17 refuses
`too-large` a join that version 16 never makes.

## What a clearing had seen

From version 17 a save names in `over` the content stamp of the page it was written on, and a page a clearing left blank keeps
in `clearedOver` that of the page the clearing was made on (engine.md A.3, "What a clearing had seen"). The cases have a
clearing meet the page it was made on, another, and none; a waiting save above, at and below what the clearing had seen; the
waiting saves of two devices, in either order; each command sent again after the page came back; a second clearing, over that
page or over the blank one; and a page cleared up to version 16, which has no `clearedOver`.

Version 16 answers every case here as version 17 does, but for those that whole words decide, or what a clearing had seen, or
an `over` that is missing or no content stamp. `sync/reference/test/journal/rails.test.js` names them, and
`sync/reference/test/fuzz/journal-rails.test.js` finds no other difference over random histories.

## The carry

Each case of `carry.json` is a device with two stores and a server whose answers are written down
(engine.md §7.13 and A.3, "The unsent page"):

```
input: { shared, own: DeviceState,        // the two stores, in the engine corpus's shape
         replicaIds, gestures: int,       // how many replica ids and gesture ids were minted before
         steps: [Step] }
expect: { returns: [any], shared, own: DeviceState, ended: [Ended] }
```

`meta.carried` of a `DeviceState` is the store's record of the products that were carried. The nth replica id minted is
`rp_` and n in 32 digits, the nth gesture id `g<n>`, both counted on from `replicaIds` and `gestures` across both stores.
The actor is the engine corpus's, and every step's clock, wall and monotonic, reads its `at`.

A step runs in one store, `store`: `shared` or `own`. The version 17 build runs it, whose shared store speaks gym's rails
registry and whose own store speaks journal's; with `build: "older"` the version 16 build does, whose one store speaks the
shared composition. The own store sends nothing until journal lives in it.

| `op` | Fields | What it does | Return |
|---|---|---|---|
| `carry` | `commits` | The carry at an engine start, stopped after its first `commits` transactions (of copy or add, let go, record), as a process that dies or a transaction that fails leaves it. | `copy`, `add` or `nothing` |
| `restart` | | The process dies: both stores are read again, and a request in flight is forgotten. | `null` |
| `write` | `day`, `document`, `claimId`, `typedOver?`, `retirements?` | The person writes a day in the room: a claim signed out, and otherwise an edit of the day as it is drawn. `claimId` names the claim this may make. `typedOver` is the page an open editor showed, whole; left out, it is the one the day's draft names, else the day as it is drawn (engine.md A.3, "Words typed over a page"). The room reads the store journal lives in. | the commit's |
| `draft` | `day`, `document`, `typedOver?` | The room keeps the editor's draft of a day. In journal's own store `typedOver` is as for `write`. In the shared store the row is the older build's: it holds `typedOver` as given, null for the account's own page, or left out. | the commit's |
| `read` | | The pages the room draws, by day, each with `from`: `draft`, else `pendingClaim` where a claim of the day stands, else `refused`, `unsentPage` or `page`. | `[{day, from, body, mood, energy, source}]` |
| `commit` | `store`, `scope`, `changes` | A commit of another product. | the commit's |
| `push`, `pull` | `store` | The next request, `null` where there is nothing to send or the store is silent. A pull reconciles the subscription set first. | the request |
| `pushResponse`, `pullResponse` | `store`, `response` | The answer to that store's last request. | `null`; each page's outcome |
| `settle` | `store` | Reconciles each claim that can be, tried by key, then settles each unsent page, by day. | each unsent page's `{day, outcome}`; in the shared store `null` |
| `signIn` | `store`, `account`, `holdsRecords`, `decisions?` | §7.10 after a hello that states `holdsRecords`. | the sign-in's, `null` where the store is silent |
| `signOut` | `store`, `choice` | §7.10. Without a `choice` it only asks. | the sign-out's, `null` where the store is silent |

An unsent page's `outcome` is that of the line of A.3's table that decided, `saved`, `cleared`, `unseen`, `held` or `joined`,
or `already` where a `saved` page equals the one the service holds, or `too-long`.

The cases are the carry signed out, signed in, dormant and offline, cut short after each transaction, failed and tried
again, and run again over what an older build wrote since; words typed over a page the day moved on from, or one not yet
read, saved and deleted in a draft and in an open editor; every claim of a day, sent, edited and settled one after the
other, some answered by the old server; every line of the unsent page's settling; a day cleared here or elsewhere, in part
or whole, beside a claim that waits, is on its way or was answered; a delete made here over words another device wrote
since, beside saves that were sent and that were not, and words that waited here while another device deleted the day; and
signed-out work beside a signed-in seat, whichever run finds it. A device never sees the older versions its server keeps:
`admit.json` has those.

`sync/reference/test/fuzz/carry.test.js` plays the same steps at random, with drafts, an editor left open, clearings, two
accounts, another device, lost answers and a store that is lost. It holds that a word stands somewhere until something the
law names lets it go, that the screen shows what was written, that a word taken back does not return, that a cleared day
keeps no older version, that nobody reads another seat's words, and that nothing takes effect twice. Both devices delete,
online and off, and no delete of version 17 takes a word its device had not received, whether the word or the delete arrives
first.
