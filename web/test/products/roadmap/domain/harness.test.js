// @ts-check

import test from 'node:test';
import assert from 'node:assert/strict';
import { CONSTANTS } from '../../../../../packages/api-contract/sync/reference/core/constants.js';
import { CreateRoadmap, CreateSubtree, DeleteRoadmap, Roadmap, RoadmapMeta, SetVisibility, redoCreateSubtree } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { ChangeKind, DeleteKind, RoadmapKind } from '../../../../src/products/roadmap/domain/kinds.js';
import { landingOf } from '../../../../src/products/roadmap/domain/landing.js';
import { ChangeStep, CreateStep, DeleteStep, RoadmapStep } from '../../../../src/products/roadmap/domain/steps.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { mergeDeviceRow, renameDeviceKey } from '../../../../src/products/roadmap/domain/records.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { roadmapRegistry, runAction } from './vectors.js';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';

/** @param {import('../../../../src/platform/domain-kit/acts.js').ActOutcome<any, any>} outcome */
function committed(outcome) {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return /** @type {{ result: any, receipt: import('../../../../src/platform/domain-kit/acts.js').ActReceipt }} */ (outcome);
}

/** @param {Harness} phone @param {string} tree */
const steps = (phone, tree) => phone.drawn(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => step.id.record);

test("a step's delete is held: Undo during the hold brings it back, and after the hold the delete stands", async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: null, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    assert.deepEqual(a.runner.read(RoadmapScopes.tree(tree), (read) => read.device(RoadmapScopes.landing(tree))), { nodes: [basics], edges: [], revived: [], names: [] });
    const held = committed(await a.runner.runAct(new DeleteStep(tree, basics))).receipt;
    assert.equal(held.releaseAt, a.world.now + CONSTANTS.HOLD_MS);
    assert.deepEqual(steps(a, tree), []);
    assert.deepEqual(a.stored(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => step.id.record), [basics]);
    assert.equal(await a.runner.cancelHeld(held.gestureId), true);
    assert.deepEqual(steps(a, tree), [basics]);
    const again = committed(await a.runner.runAct(new DeleteStep(tree, basics))).receipt;
    await a.advance(CONSTANTS.HOLD_MS);
    assert.equal(await a.runner.cancelHeld(again.gestureId), false);
    assert.deepEqual(steps(a, tree), []);
  } finally {
    a.close();
  }
});

test("a roadmap's delete is held nine seconds with Undo, and stands once the hold ends", async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: null, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const held = committed(await a.runner.runAct(new DeleteRoadmap(tree))).receipt;
    assert.equal(held.releaseAt, a.world.now + 9000);
    assert.deepEqual(a.drawn(Roadmap), []);
    assert.equal(await a.runner.cancelHeld(held.gestureId), true);
    assert.deepEqual(a.drawn(Roadmap).map((roadmap) => roadmap.id.record), [tree]);
    const again = committed(await a.runner.runAct(new DeleteRoadmap(tree))).receipt;
    await a.advance(9000);
    assert.equal(await a.runner.cancelHeld(again.gestureId), false);
    assert.deepEqual(a.drawn(Roadmap), []);
  } finally {
    a.close();
  }
});


test('a subtree is made with no connection: its record, meta, kinds and branch are drawn at once, and a visibility reaches it', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: null, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const subtree = committed(await a.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    assert.deepEqual(a.drawn(Roadmap).map((roadmap) => [roadmap.id.record, roadmap.parent]).sort(), [[subtree, { tree, step: basics }], [tree, null]].sort());
    assert.deepEqual(a.drawn(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => [step.id.record, step.branch]), [[basics, subtree]]);
    assert.deepEqual(a.drawn(RoadmapKind, RoadmapScopes.tree(subtree)).map((kind) => kind.id.record), ['build', 'learn', 'milestone']);
    const meta = () => a.drawn(RoadmapMeta, RoadmapScopes.tree(subtree)).map((value) => [value.root, value.depth, value.reach]);
    assert.deepEqual(meta(), [[tree, 1, 'private']]);
    committed(await a.runner.runAct(new SetVisibility(tree, 'public')));
    assert.deepEqual(meta(), [[tree, 1, 'public']]);
  } finally {
    a.close();
  }
});

// A model server with no roadmap binding: deltas admitted by the engine's own rules.
const unbound = { effects: () => ({ byScope: {} }) };

test('INV-1: a change to a step another device deleted is admitted, and the step is present on both devices', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    a.observe(RoadmapScopes.tree(tree));
    await a.sync();
    const b = await a.device();
    await a.sync();
    assert.deepEqual(steps(b, tree), [basics]);
    committed(await b.runner.runAct(new DeleteStep(tree, basics)));
    await a.advance(CONSTANTS.HOLD_MS);
    await b.senderStep();
    committed(await a.runner.runAct(new ChangeStep(tree, basics, { label: 'The basics' })));
    await a.sync();
    for (const phone of [a, b]) {
      assert.deepEqual(phone.drawn(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => [step.id.record, step.label]), [[basics, 'The basics']]);
    }
    assert.deepEqual(a.runner.read(RoadmapScopes.tree(tree), (read) => read.device(RoadmapScopes.landing(tree))), { nodes: [basics], edges: [], revived: [], names: [] });
  } finally {
    a.close();
  }
});

test('INV-1: a change made after the device heard of another device\'s delete brings the step back on both devices with every field the server kept, and the device notes it', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics', icon: 'book' }))).result;
    a.observe(RoadmapScopes.tree(tree));
    await a.sync();
    const b = await a.device();
    await a.sync();
    committed(await b.runner.runAct(new DeleteStep(tree, basics)));
    await a.advance(CONSTANTS.HOLD_MS);
    await a.sync();
    assert.deepEqual(steps(a, tree), []);
    committed(await a.runner.runAct(new ChangeStep(tree, basics, { label: 'The basics' })));
    assert.deepEqual(a.runner.read(RoadmapScopes.tree(tree), (read) => read.device(RoadmapScopes.landing(tree))), { nodes: [], edges: [], revived: [basics], names: [] },
      'the step its create noted had landed and said nothing, and the revival lets it go');
    await a.sync();
    for (const phone of [a, b]) {
      assert.deepEqual(phone.drawn(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => [step.id.record, step.label, step.icon]), [[basics, 'The basics', 'book']]);
    }
  } finally {
    a.close();
  }
});

test('INV-1: a step another device deleted is still linked from, and the line of a link the server took after the delete names the step as the device noted it', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const lifetimes = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Lifetimes' }, [basics]))).result;
    committed(await a.runner.runAct(new CreateStep(tree, { label: 'Traits' }, [lifetimes])));
    a.observe(RoadmapScopes.tree(tree));
    await a.sync();
    const b = await a.device();
    await a.sync();
    committed(await b.runner.runAct(new DeleteStep(tree, lifetimes)));
    await a.advance(CONSTANTS.HOLD_MS);
    await b.senderStep();
    const generics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Generics' }, [lifetimes]))).result;
    const lines = () => a.runner.read(RoadmapScopes.tree(tree), (read) => landingOf(tree, read).follows
      .map(({ node, removed, followed }) => [node, removed, followed.map(({ id, name }) => [id, name])]));
    assert.deepEqual(lines(), [], 'the device still holds the step, and its new link has not landed');
    await a.sync();
    assert.deepEqual(lines(), [[generics, [{ id: lifetimes, name: 'Lifetimes' }], [[basics, 'Basics']]]],
      'the link from the step to Traits landed before the delete and says nothing');
  } finally {
    a.close();
  }
});

test('§6 a link that landed before another device deleted its step tells nothing and goes with the next write of the note; a link made after the device heard of the delete waits until it lands', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const lifetimes = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Lifetimes' }, [basics]))).result;
    const traits = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Traits' }, [lifetimes]))).result;
    a.observe(RoadmapScopes.tree(tree));
    await a.sync();
    const note = () => a.runner.read(RoadmapScopes.tree(tree), (read) => read.device(RoadmapScopes.landing(tree)));
    const lines = () => a.runner.read(RoadmapScopes.tree(tree), (read) => landingOf(tree, read).follows
      .map(({ node, removed, followed }) => [node, removed, followed.map(({ id, name }) => [id, name])]));
    const b = await a.device();
    await a.sync();
    committed(await b.runner.runAct(new DeleteStep(tree, lifetimes)));
    await a.advance(CONSTANTS.HOLD_MS);
    await a.sync();
    assert.deepEqual(note(), { nodes: [basics, lifetimes, traits], edges: [[basics, lifetimes], [lifetimes, traits]], revived: [],
      names: [{ id: basics, name: 'Basics' }, { id: lifetimes, name: 'Lifetimes' }] }, 'no write of the note came between the landing and the delete');
    assert.deepEqual(lines(), [], 'the delete reached the device after the link from the step landed');
    const generics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Generics' }, [lifetimes]))).result;
    assert.deepEqual(note(), { nodes: [generics], edges: [[lifetimes, generics]], revived: [], names: [] },
      'the write lets go of the link that landed before the delete, and the device holds no name of the deleted step');
    assert.deepEqual(lines(), [], 'the new link has not landed');
    await a.sync();
    assert.deepEqual(lines(), [[generics, [{ id: lifetimes, name: null }], [[basics, 'Basics']]]], 'the server took the new link after the delete');
  } finally {
    a.close();
  }
});

test('INV-1: a change to a kind another device deleted brings it back with the words the server kept', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    a.observe(RoadmapScopes.tree(tree));
    await a.sync();
    const b = await a.device();
    await a.sync();
    committed(await b.runner.runAct(new DeleteKind(tree, 'learn')));
    await a.sync();
    const kinds = (/** @type {Harness} */ phone) => phone.drawn(RoadmapKind, RoadmapScopes.tree(tree)).map((kind) => [kind.id.record, kind.label, kind.description]).sort();
    assert.deepEqual(kinds(a).map(([id]) => id), ['build', 'milestone']);
    committed(await a.runner.runAct(new ChangeKind(tree, 'learn', { description: 'What you study' })));
    await a.sync();
    for (const phone of [a, b]) {
      assert.deepEqual(kinds(phone), [['build', 'Build', 'Things you make'], ['learn', 'Learn', 'What you study'], ['milestone', 'Milestone', 'Moments that matter']]);
    }
  } finally {
    a.close();
  }
});

// The model server with roadmap's binding (engine.md A.1): what the domain predicts is what the server writes.
test('a subtree made with no connection lands as the server plants it, and a visibility reaches it', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const subtree = committed(await a.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    const drawn = () => ({
      roadmaps: a.drawn(Roadmap).map((roadmap) => [roadmap.id.record, roadmap.parent]).sort(),
      branch: a.drawn(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => [step.id.record, step.branch]),
      meta: a.drawn(RoadmapMeta, RoadmapScopes.tree(subtree)).map((value) => [value.root, value.depth, value.reach]),
      kinds: a.drawn(RoadmapKind, RoadmapScopes.tree(subtree)).map((kind) => [kind.id.record, kind.hue, kind.label, kind.ord]),
    });
    const predicted = drawn();
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree), RoadmapScopes.tree(subtree)]) a.observe(scope);
    await a.sync();
    assert.deepEqual(drawn(), predicted);
    assert.equal(a.server.row(`tree:${subtree}`, 'meta', 'meta').f.depth[1].endsWith(':srv'), true);
    committed(await a.runner.runAct(new SetVisibility(tree, 'public')));
    await a.sync();
    assert.deepEqual(a.server.row(`tree:${subtree}`, 'meta', 'meta').f.reach[0], 'public');
    assert.deepEqual(drawn().meta, [[tree, 1, 'public']]);
  } finally {
    a.close();
  }
});

test('a subtree the server joins to the one another device planted under the step first takes the device\'s note of what it added there, and the device no longer says it made one', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account, deviceHooks: { renameDeviceKey, mergeDeviceRow } });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
    await a.sync();
    const b = await a.device();
    await b.sync();
    const planted = committed(await b.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    assert.equal(await b.senderStep(), true);

    const minted = committed(await a.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    const knots = committed(await a.runner.runAct(new CreateStep(minted, { label: 'Knots' }))).result;
    assert.notEqual(minted, planted);
    for (const scope of [RoadmapScopes.tree(planted), RoadmapScopes.overlay(planted)]) a.observe(scope);
    await a.sync();

    const rows = a.runner.read(RoadmapScopes.account, (read) => ({ ...read.devices('made:'), ...read.devices('landing:') }));
    assert.deepEqual(rows, { [RoadmapScopes.made(tree)]: {},
      [RoadmapScopes.landing(tree)]: { nodes: [basics], edges: [], revived: [], names: [] },
      [RoadmapScopes.landing(planted)]: { nodes: [knots], edges: [], revived: [], names: [] } });
    assert.deepEqual(steps(a, planted), [knots]);
  } finally {
    a.close();
  }
});

test('a subtree the server joins to one the device already holds a note of joins the two notes, so it still tells of the steps it added', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account, deviceHooks: { renameDeviceKey, mergeDeviceRow } });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
    await a.sync();
    const b = await a.device();
    await b.sync();
    const planted = committed(await b.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    assert.equal(await b.senderStep(), true);

    await a.engine.commit(RoadmapScopes.account, [], { local: { [RoadmapScopes.landing(planted)]: { nodes: ['earlier1'], edges: [], revived: ['back0001'], names: [] } } });
    const minted = committed(await a.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    const knots = committed(await a.runner.runAct(new CreateStep(minted, { label: 'Knots' }))).result;
    for (const scope of [RoadmapScopes.tree(planted), RoadmapScopes.overlay(planted)]) a.observe(scope);
    await a.sync();

    assert.deepEqual(a.runner.read(RoadmapScopes.account, (read) => ({ minted: read.device(RoadmapScopes.landing(minted)), planted: read.device(RoadmapScopes.landing(planted)) })),
      { minted: null, planted: { nodes: ['earlier1', knots], edges: [], revived: ['back0001'], names: [] } });
  } finally {
    a.close();
  }
});

test('a subtree\'s Undo keeps the note that the device made it, so it never reads unread while drawn, and its Redo under a fresh id notes the fresh one as it is asked, before the server plants it', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const created = committed(await a.runner.runAct(new CreateSubtree(tree, basics)));
    const made = () => Object.keys(a.runner.read(RoadmapScopes.account, (read) => read.devices('made:'))).map((key) => key.slice('made:'.length)).sort();
    const roadmaps = () => a.drawn(Roadmap).map((roadmap) => roadmap.id.record).sort();
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree), RoadmapScopes.tree(created.result.subtree)]) a.observe(scope);
    await a.sync();
    const undone = await a.runner.undo(/** @type {any} */ (created.receipt.undo));
    assert.equal(undone.kind, 'pending');
    const afterUndo = made();
    await a.sync();
    const fresh = String(a.runner.mint(Roadmap).record);
    const slots = redoCreateSubtree({ tree, step: basics, ...created.result }, fresh);
    const { result } = await a.runner.redo(/** @type {any} */ (undone).requestId, /** @type {any} */ (created.receipt.undo), slots);
    assert.equal(result.kind, 'pending');
    const afterRedo = made();
    for (const scope of [RoadmapScopes.tree(fresh), RoadmapScopes.overlay(fresh)]) a.observe(scope);
    await a.sync();
    assert.deepEqual({ afterUndo, afterRedo, planted: roadmaps(), made: made() },
      { afterUndo: [created.result.subtree, tree].sort(), afterRedo: [created.result.subtree, fresh, tree].sort(), planted: [fresh, tree].sort(),
        made: [created.result.subtree, fresh, tree].sort() });
  } finally {
    a.close();
  }
});

test('a step deleted on another device ends its subtree\'s standing, and a change made without knowing brings it back on both', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const subtree = committed(await a.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree), RoadmapScopes.tree(subtree)]) a.observe(scope);
    committed(await a.runner.runAct(new SetVisibility(tree, 'public')));
    await a.sync();
    const b = await a.device();
    await a.sync();
    const reach = (/** @type {Harness} */ phone) => phone.drawn(RoadmapMeta, RoadmapScopes.tree(subtree)).map((value) => value.reach);
    assert.deepEqual([reach(a), reach(b)], [['public'], ['public']]);
    committed(await b.runner.runAct(new DeleteStep(tree, basics)));
    await a.advance(CONSTANTS.HOLD_MS);
    await b.senderStep();
    assert.equal(a.server.row(`tree:${subtree}`, 'meta', 'meta').f.reach[0], 'private');
    committed(await a.runner.runAct(new ChangeStep(tree, basics, { label: 'The basics' })));
    await a.sync();
    assert.equal(a.server.row(`tree:${subtree}`, 'meta', 'meta').f.reach[0], 'public');
    assert.deepEqual([reach(a), reach(b)], [['public'], ['public']]);
    assert.deepEqual(b.drawn(RoadmapStep, RoadmapScopes.tree(tree)).map((step) => [step.id.record, step.label, step.branch]), [[basics, 'The basics', subtree]]);
  } finally {
    a.close();
  }
});

test('a stale public sent after a newer private loses on the server and on both devices, the branch staying private', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    const subtree = committed(await a.runner.runAct(new CreateSubtree(tree, basics))).result.subtree;
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree), RoadmapScopes.tree(subtree)]) a.observe(scope);
    committed(await a.runner.runAct(new SetVisibility(tree, 'public')));
    await a.sync();
    const b = await a.device();
    await a.sync();
    committed(await a.runner.runAct(new SetVisibility(tree, 'private')));
    committed(await a.runner.runAct(new SetVisibility(tree, 'public')));
    await a.advance(1000);
    committed(await b.runner.runAct(new SetVisibility(tree, 'private')));
    await b.senderStep();
    await a.sync();
    const meta = (/** @type {Harness} */ phone, /** @type {string} */ id) => phone.drawn(RoadmapMeta, RoadmapScopes.tree(id)).map((value) => [value.visibility, value.reach]);
    for (const phone of [a, b]) assert.deepEqual([meta(phone, tree), meta(phone, subtree)], [[['private', 'private']], [['private', 'private']]]);
    assert.deepEqual([a.server.row(`tree:${tree}`, 'meta', 'meta').f.reach[0], a.server.row(`tree:${subtree}`, 'meta', 'meta').f.reach[0]], ['private', 'private']);
  } finally {
    a.close();
  }
});

test("§6 a roadmap built step by step keeps a note of its newest step alone, and one built offline lets go of all it noted once it lands", async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const name = 'A step whose name is sixty characters long, as a long one is.';
    const note = (/** @type {string} */ tree) => /** @type {any} */ (a.runner.read(RoadmapScopes.tree(tree), (read) => read.device(RoadmapScopes.landing(tree))));
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    a.observe(RoadmapScopes.tree(tree));
    let previous = committed(await a.runner.runAct(new CreateStep(tree, { label: name }))).result;
    await a.sync();
    for (let made = 1; made < 100; made++) {
      const step = committed(await a.runner.runAct(new CreateStep(tree, { label: name }, [previous]))).result;
      await a.sync();
      assert.deepEqual(note(tree), { nodes: [step], edges: [[previous, step]], revived: [], names: [{ id: previous, name }] },
        `after step ${made} the note holds that step alone`);
      previous = step;
    }
    assert.ok(JSON.stringify(note(tree)).length < 300, 'the note of a roadmap of a hundred steps stays the size of one');

    /** @type {string[][]} */
    const offline = [];
    for (let made = 0; made < 30; made++) {
      const step = committed(await a.runner.runAct(new CreateStep(tree, { label: name }, [previous]))).result;
      offline.push([previous, step]);
      previous = step;
    }
    assert.deepEqual(note(tree)?.edges, offline, 'what has not landed stays noted, and the last step made online, which landed, is let go');
    await a.sync();
    const last = committed(await a.runner.runAct(new CreateStep(tree, { label: name }, [previous]))).result;
    assert.deepEqual(note(tree), { nodes: [last], edges: [[previous, last]], revived: [], names: [{ id: previous, name }] },
      'once all of it landed, the next write keeps only its own step');
  } finally {
    a.close();
  }
});

test('§6 deleting a roadmap lets go of the note of it at once', async () => {
  const a = await Harness.open({ registry: roadmapRegistry, product: unbound, scope: RoadmapScopes.account });
  try {
    const tree = committed(await a.runner.runAct(new CreateRoadmap('Learn Rust'))).result.tree;
    const basics = committed(await a.runner.runAct(new CreateStep(tree, { label: 'Basics' }))).result;
    committed(await a.runner.runAct(new CreateStep(tree, { label: 'Lifetimes' }, [basics])));
    a.observe(RoadmapScopes.tree(tree));
    await a.sync();
    assert.notEqual(a.runner.read(RoadmapScopes.account, (read) => read.device(RoadmapScopes.landing(tree))), null, 'the device notes its new steps');
    committed(await a.runner.runAct(new DeleteRoadmap(tree)));
    assert.equal(a.runner.read(RoadmapScopes.account, (read) => read.device(RoadmapScopes.landing(tree))), null, 'the note left with the deletion');
  } finally {
    a.close();
  }
});

// Two devices apart can each give a kind the same key, and the legend draws the older first.
test('a kind dropped past another of its key moves, and one dropped where the legend draws it writes nothing', () => {
  const kind = (/** @type {string} */ id, /** @type {string} */ born) => ({ t: 'kind', id, seq: 1, born, life: ['alive', born],
    f: { hue: ['olive', born], label: [id, born], ord: ['a1', born] } });
  const drawn = [kind('knots', '2000:0:r_aaaaaaaaaaaa'), kind('sailing', '1000:0:r_aaaaaaaaaaaa')];
  const drop = (/** @type {string} */ dropped, /** @type {string | null} */ below) => {
    const { decision } = /** @type {any} */ (runAction(/** @type {any} */ ({ name: 'a drop', input: { action: 'MoveKind',
      input: { tree: 't_0000000000000001', kind: dropped, below }, scopes: { 'tree/t_0000000000000001': { drawn } }, now: 1800000000000, offsetSeconds: 0 }, expect: {} })));
    return decision.unchanged ? 'nothing' : decision.write.segments[0].gesture.changes.map((/** @type {any} */ change) => `${change.id} ${change.f.ord}`).join();
  };

  assert.deepEqual({ sailingBelowKnots: drop('sailing', 'knots'), knotsOnTop: drop('knots', null), sailingOnTop: drop('sailing', null), knotsBelowSailing: drop('knots', 'sailing') },
    { sailingBelowKnots: 'sailing a2', knotsOnTop: 'knots a0', sailingOnTop: 'nothing', knotsBelowSailing: 'nothing' });
});
