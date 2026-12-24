# Roadmap's sync corpus

The vectors of roadmap's sync, run against `../roadmap.registry.json` and roadmap's product binding (engine.md Appendix A.1).
`../../../sync/reference/generate.mjs` generates them from the JS reference, with the engine's corpus, and they are
never edited by hand: `node reference/generate.mjs` in `packages/api-contract/sync` writes them, and `--check` fails
while they differ from what the reference generates. Their conventions, constants and client-step language are the
engine corpus's ([../../../sync/corpus/README.md](../../../sync/corpus/README.md)).

## The binding

Roadmap keeps no command receipts in the server state's `product`: a command's replay is read from the records.

**Scopes.** An owner's `self/roadmap` (`acct:<A>/roadmap`) holds their `tree` records and Coach's records. A
`tree` record governs `tree:<T>`, whose `governedBy` is `acct:<A>/roadmap#tree#<T>`; an overlay's is
`tree:<T>`. A roadmap's *place* is its `tree.parent` `{tree, step}`, null or unset for a root. A *subtree* is a
roadmap with a place; *the subtrees under* a roadmap are those whose places lead up to it. A step is *present*
while its `node` is alive.

**A root's visibility** is the owner's client `lww` field `meta.visibility`, `private` or `public`, so the newest
gesture's choice stands; any other value, `unlisted` among them, is refused `invalid` (engine.md §6.1 step 2). Its change writes reach (check 4 below). Discovery declares `self/roadmap` and every alive subtree under
`T` for an intent of `tree/<T>` whose delta writes `meta.visibility`, or whose `roadmap.restoreTree` restores it.

**Commands:**

- `roadmap.createSubtree {tree, root, step, subtree}` (`self/roadmap`, replica and server origin;
  `scopedEffects`, predicts `tree`, `meta`, `node`, `kind`). Its four arguments are typed leaves (E-8): `tree`
  and `root` trees of `self/roadmap`, `step` a node of `tree/<tree>`, `subtree` a proposed tree (`role:
  creation`). Discovery declares `tree:<tree>`, `tree:<subtree>`, the owner's `overlay/<tree>` and every
  alive scope of the subtrees `step` owns and those under them.
  1. An alive `tree` record of the scope whose place is `{tree, step}` (the least id when several): `ok`; when
     the step is dead, it is revived (`life := alive` at the server stamp); write
     `[{t: "tree", id: O, born}]`, with `from: subtree` when `O ≠ subtree`. This is the replay rule (it skips
     the guards).
  2. No `node` `step` in `tree:<tree>`, alive or dead → `unknown-record`.
  3. An alive `pointer` `step` in the owner's overlay of `tree` whose `opens` is set → `step-opens-a-tree`.
  4. `tree`'s `meta.depth` (unset reads 0) + 1 > 8 (`MAX_DEPTH`) → `depth-limit`.
  5. `root` is not `tree`'s `meta.root` (unset reads `tree`) → `invalid`; `subtree`'s id state is not `none`
     → `id-taken`.
  6. Otherwise, at the server stamp: create `tree` `subtree` with `parent := {tree, step}` (which creates
     `tree:<subtree>`); write into it `meta` `{root, parent: {tree, step}, depth: tree's depth + 1, reach:
     tree's reach (unset reads private)}` and the genesis kinds `build` (`terracotta`, `Build`, `Things you
     make`, `a0`), `learn` (`olive`, `Learn`, `Things you figure out`, `a1`) and `milestone` (`gold`,
     `Milestone`, `Moments that matter`, `a2`) as `hue`, `label`, `description` and `ord`; write the step's
     `branch := subtree`, reviving it when dead. Write `[{t: "tree", id: subtree, born, f: {parent}}]`.
- `roadmap.recolourKind {kind: ref<kind>, hue}` (`tree/<T>`, replica and server origin; `scopedEffects`,
  predicts `kind`, `node`). No `kind` record → `unknown-record`. Its `hue` (unset reads `terracotta`) is
  `hue` → `ok`, no change. Otherwise, at the server stamp, the kind's `hue := hue`, reviving it when dead, and
  every `node` whose `color` (unset reads `terracotta`) is the kind's former hue, alive or dead, takes
  `color := hue`; a dead one keeps its stored life, so no step revives. Write `[]`.
- `roadmap.capture {}`, `roadmap.captureTree {}` (predicts `meta`), `roadmap.captureOverlay {}` (replica origin):
  `engine: "capture"`, as the probe's.
- `roadmap.restore {}` (`self/roadmap`, restores `coachThread`, `coachMessage`, `coachProposal`,
  `coachWriteFate`), `roadmap.restoreTree {}` (`tree/<T>`, restores `meta`, `node`, `edge`, `kind`) and
  `roadmap.restoreOverlay {}` (`self/overlay/<T>`, restores `progress`, `pointer`, `subtask`, `stepLink`,
  `stepNote`) (replica origin): `engine: "restore"`, as the probe's. A restore of a node's life is a change of
  that life for the consequences below.

**Product inverses** (replica origin; `scopedEffects`, `inverse: true`; wire arguments `{input, evidence}`).
Each answers `{inverse: {outcomes: [{index: 0, s}]}}` in the scoped detail's `command`. Evidence that does not
name what the command lists → `invalid`. Evidence that no longer holds (engine.md §6.4, a row of a scope that
is not alive or not declared reading absent) → `ok`, no change, write `[]`, `s: "skipped"` with its `code`.

- `roadmap.undoCreateRoadmap {input: {tree}}` (`self/roadmap`, predicts `tree`): evidence proves the created
  record `self/roadmap` `tree` `tree` and the created scope `tree/<tree>`. A place on it → `not-a-root`. The
  owner's overlay of `tree` at a seq above 0, or a step check 3 would kill for `tree`'s death → skipped
  `scope-changed`: an Undo never deletes a step elsewhere. Otherwise `tree` dies at the server stamp, with the
  consequences of a roadmap's death (check 3), which kill no step; `applied`.
- `roadmap.undoCreateSubtree {input: {tree, step, subtree}}` (`self/roadmap`, predicts `tree`, `node`;
  discovery declares the alive scopes of `tree` and `subtree`, and what check 3 declares for `subtree`'s death):
  evidence owns `tree/<tree>`'s `node` `step` `branch` and proves the created record `self/roadmap` `tree`
  `subtree` and the created scope `tree/<subtree>`. `subtree`'s place is not `{tree, step}` → `invalid`. The
  owner's overlay of `subtree` at a seq above 0, or a step check 3 would kill for `subtree`'s death, `step`
  itself read as owning no subtree, → skipped `scope-changed`. Otherwise, at the server stamp, `subtree` dies
  (killing its tree), with the consequences of a roadmap's death (check 3), which kill no step, and the step's
  `branch := null`, its stored life kept; `applied`.
- `roadmap.redoCreateSubtree {input: {tree, root, step, subtree}}` (`self/roadmap`, predicts `tree`, `meta`,
  `node`, `kind`; `subtree` a proposed tree; discovery as `createSubtree`'s, without the overlay): evidence
  owns `tree/<tree>`'s `node` `step` `branch`. Otherwise as `createSubtree` steps 5 and 6; `applied`.

**Checks** (§6.1 step 10, on the joined records, in this order):

1. **Types.** A replica-origin intent delta killing a `tree` record that has a place → `not-a-root`; an
   intent delta writing `meta.visibility` in a tree whose `tree` record has a place → `not-a-root`. A
   `pointer`, `subtask`, `stepLink` or `stepNote` in an overlay whose owner is not its tree's owner →
   `forbidden`. A `meta` whose `guide` register the intent changed, while its joined `guideInherited` is true
   and no intent delta writes `guideInherited`, takes `guideInherited := false`. A `coachThread` that dies
   kills its alive messages, each message's alive write fates, and its alive proposals; a `coachMessage` that
   dies kills its alive write fates; an alive `coachMessage` whose stored `state` is `completed`, `declined`,
   `failed` or `stopped`, written by an intent delta at `state`, `text`, `calls` or `receipts` →
   `turn-final`.
2. **Revival.** An intent's `revive` (§4.1) of a `node` or a `kind` whose record is still dead once joined (the
   delete is newer) appends `life := alive` at the next pass's server stamp. A `create` on a dead record is `ok`
   with no change.
3. **A roadmap's death** (in `self/roadmap`): each `tree` record whose joined life turns dead kills every alive
   subtree under it. Each such roadmap, and each subtree it kills, then kills every alive `coachThread` whose
   `treeId` names it, as that thread's own death does (check 1), and every alive `coachProposal` whose `treeId`
   names it; a `coachThread` whose `treeId` is null stays. A root's death and a subtree's alike then kill every
   alive `node` of the owner's roadmaps that stay alive, standing or not, whose alive `pointer` in the owner's
   overlay `opens` one of the roadmaps that die and whose `branch` is null: a step that owns a subtree stays, its
   pointer not being read. A step inside the dying branch dies with it. Discovery declares, for every alive `tree`
   record the intent kills (a delta's death, `undoCreateRoadmap`'s `tree`, `undoCreateSubtree`'s `subtree`) and
   the subtrees under it, the overlays and trees of those steps, and every alive scope of the subtrees they own by
   place and those under them.
4. **Visibility.** When the intent changes the value of its tree's `meta.visibility` (unset reads `private`),
   by a delta or a restore, the tree's `meta.reach` takes that value and *reach* runs over the subtrees under it.
   A restamp of the value it holds writes no reach.
5. **Reach.** For every `node` whose presence the intent changes (deltas, commands, restores and the checks
   above), *reach* over the subtrees it owns and those under them: in order of depth, each takes its place's
   roadmap's reach when it and its owning step are present, and `private` otherwise; a `meta.reach` that
   differs is written at the server stamp. Discovery declares `self/roadmap` and those subtrees' scopes for an
   intent of a tree scope that writes a node's life.

What the checks do not refuse: a cycle among links, two kinds of one hue, and every bound and cap the
registry states, which admission refuses `invalid` and `cap` as for any registry.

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
call cut short leaves nothing of it; no replica sends it.

1. `tree` not `none` → `id-taken`.
2. Create `tree` `tree`, alive and with no place, which creates its scope, its `folder := folder` where one is named;
   into its scope `meta` `{title}` and each of `kinds` `{id, hue, label, description, ord}`, alive. Write
   `[{t: tree, id: tree, born, f?: {folder}}]`.

As any filing, `folder` may name a dead or absent folder, which reads as none. Each kind's values are checked as any
delta of its type is, so a label past 24 characters or a hue outside the six is `invalid`, and a seventh kind is `cap`.

## `admit.json` (server) and `client.json` (client)

`admit.json` has the shape of `admit/*.json`, against roadmap's registry and binding; its states hold
the owner `A`'s and the reader `B`'s scopes. `client.json` is the client-step language with roadmap's
registry: a device commits `roadmap.createSubtree` offline with its predictions in every scope it changes,
and settles by the reference server's answer and pull, or by a write map that renames its proposed subtree to
the one the step owns, the work queued in it following.
