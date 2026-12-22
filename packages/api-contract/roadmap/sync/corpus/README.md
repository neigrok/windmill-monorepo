# Roadmap's rails corpus

The vectors of roadmap's sync rails ([roadmap-service.md](../../../../../docs/foundation/roadmap-service.md) §6.1),
run against `../roadmap.registry.json` as `../composition.json` composes it (version 18, minimum 17) and roadmap's
binding. `../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and
they are never edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and
`--check` fails while they differ from what the reference generates.

Their shapes, conventions, constants and roadmap's binding are the engine corpus's
([../../../sync/corpus/README.md](../../../sync/corpus/README.md), "The roadmap product"):

| File | Role | What it holds |
|---|---|---|
| `admit.json` | server | Every case of `sync/corpus/roadmap/admit.json`, in its order and with its outcome, then the folder's cases and `roadmap.createRoadmap`'s. |
| `client.json` | client | The cases of `sync/corpus/roadmap/client.json`, under this registry. |

## Folders

A `folder` record lives in the owner's `self/roadmap`; a roadmap's `tree.folder` names one or is null. The registry
states the rest: a folder's death is final (it is not revivable, so its dead row keeps no field and a revival is refused
`id-spent`), at most 200 alive folders a scope, a name of 1 to 200 characters, a guide of at most 5 000, and
`roadmap.restore` writes back a folder's fields or kills a folder its act created. The binding adds one check to the
roadmap product's checks:

- An intent delta writing a `tree.folder` other than null on a `tree` record that has a place → `not-a-root`,
  whatever the origin.

Nothing else refuses a folder. Admission admits a folder whose name collides with another's, and a `tree.folder`
naming a dead or absent folder. A folder's death kills no roadmap and clears no `tree.folder`: a delete names the
roadmaps it deletes in the same intent, and an ungroup leaves its roadmaps naming the dead folder, which reads as none.

## A root made whole

`roadmap.createRoadmap {tree, title, folder?, kinds}` in `self/roadmap`, server origin only (a replica's → `forbidden`),
`scopedEffects`, predicts `tree`, `meta`, `kind`. It is how a server door makes a top-level roadmap in one intent, so a
call cut short leaves nothing of it; no replica sends it, which is why version 18 keeps minimum 17.

1. `tree` not `none` → `id-taken`.
2. Create `tree` `tree`, alive and with no place, which creates its scope, its `folder := folder` where one is named;
   into its scope `meta` `{title}` and each of `kinds` `{id, hue, label, description, ord}`, alive. Write
   `[{t: tree, id: tree, born, f?: {folder}}]`.

As any filing, `folder` may name a dead or absent folder, which reads as none. Each kind's values are checked as any
delta of its type is, so a label past 24 characters or a hue outside the six is `invalid`, and a seventh kind is `cap`.
