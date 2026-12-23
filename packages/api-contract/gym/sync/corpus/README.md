# Gym's rails corpus

The vectors of gym's sync rails ([gym-service.md](../../../../../docs/foundation/gym-service.md) §6.1), run against
`../gym.registry.json` as `../composition.json` composes it (version 17, minimum 17) and gym's binding.
`../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and they are
never edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and `--check` fails
while they differ from what the reference generates.

Their shapes, conventions, constants and gym's binding are the engine corpus's
([../../../sync/corpus/README.md](../../../sync/corpus/README.md), "The gym product"):

| File | Role | What it holds |
|---|---|---|
| `admit.json` | server | Every case of `sync/corpus/gym/admit.json`, in its order and with its outcome, then the cases below. |

Version 16 answers every case here but the last three as version 17 does, with the same result, rows and digest: the
shared composition still serves gym until its service does, and a store moves from one to the other as it stands.
`sync/reference/test/gym/rails.test.js` holds both to it, and `sync/reference/test/fuzz/gym.test.js` over random
histories.

## The conversation a proposal names

The registry differs from the shared one in one declaration: `threadId` on `proposal` and `workoutProposal` is a `ref`
to `thread`, so a server can find the proposals a conversation's death unlinks. It is no parent. A proposal minted in a
conversation the account never held, or has deleted, is admitted, applied, dismissed, superseded and relinked as any
other, and keeps the `threadId` it holds. Only its shape is checked: a value that could be no thread's id is `invalid`,
as is any `threadId` a replica writes, since the field is the server's.

## A seed's first name

An `exerciseName` that holds a loading and no `name` takes its first name as a change: a blank one is `invalid`.

## A create that lacks a register

From version 17 a create carries every register gym reads its record by (engine.md A.2, "Whole creates"), before any other
rule is asked: a set without `reps`, a movement without `pattern` and a routine without `name` are `invalid`. Version 16
admits the three. `sync/reference/gym/rails.js` holds the rule, over the version 16 binding of
`sync/reference/gym/product.js`.
