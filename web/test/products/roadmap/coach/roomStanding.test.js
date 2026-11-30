// Roadmap Coach D-2 from the room: the standing roadmap the abilities read is the device's copy as the room's reading
// holds it, less a step under a Board delete the person can still undo, with a reader's marks as the room shows them. On
// a real engine against roadmap's reference server.

import test from 'node:test';
import assert from 'node:assert/strict';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { until } from '../../../platform/sync/fakes.js';
import { roadmapRegistry } from '../domain/vectors.js';
import { BoardQuery } from '../../../../src/products/roadmap/board/Board.js';
import { BoardActs } from '../../../../src/products/roadmap/board/useBoardActs.js';
import { roomStanding } from '../../../../src/products/roadmap/coach/roomStanding.js';
import { RoadmapToolHost } from '../../../../src/products/roadmap/coach/toolHost.js';
import { readContext } from '../../../../src/products/roadmap/domain/abilities/context.js';
import { CreateRoadmap } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { Opening } from '../../../../src/products/roadmap/model/Opening.js';
import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { HeldRoadmap, ReplicaRoadmap } from '../../../../src/products/roadmap/room/ReplicaRoadmap.js';
import { ReplicaReading } from '../../../../src/products/roadmap/room/ReplicaReading.js';

const committed = (outcome) => {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return outcome.result;
};

// The person's roadmap, synced: `dock` and `knot` lead to `sail`.
async function sailing() {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  const { tree, steps } = committed(await a.runner.runAct(new CreateRoadmap('Learn to sail', { steps: [
    { key: 'dock', label: 'Leave the dock' }, { key: 'knot', label: 'Tie a bowline' }, { key: 'sail', label: 'Sail with an instructor' },
  ], links: [['dock', 'sail'], ['knot', 'sail']] })));
  for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
  await a.sync();
  return { a, tree, steps };
}

// The room's reading of the device's copy of `treeId`, with its session where the room's writes reach for it.
async function openRoom(a, treeId) {
  const room = { sessionRef: { current: null } };
  const snapshot = { engine: a.engine, ready: true, online: true, error: false };
  const reading = new ReplicaReading({ treeId, room, say() {}, timers: a.env.timers, session: { getSnapshot: () => snapshot, subscribe: () => () => {} },
    repository: { loadProgress: async () => assert.fail('an owner reads their own marks'), loadActivity: async () => [] } });
  assert.notEqual(await reading.read({ signal: new AbortController().signal }), null);
  reading.follow({ onTree() {}, onProgress() {}, onWorkspace() {}, onGuides() {}, onLanding() {}, onActivity() {} });
  return { reading, session: room.sessionRef.current };
}

// The steps the context tells of, by label, each with the labels of the steps it follows.
function told(standing, about) {
  const context = readContext(standing, { about });
  assert.ok('result' in context, JSON.stringify(context));
  const labels = new Map(context.result.steps.map((step) => [step.id, step.label]));
  return Object.fromEntries(context.result.steps.map((step) => [step.label, step.prerequisites.map((id) => labels.get(id))]));
}

test('a step under a Board delete the person can still undo is drawn by the copy and is not in the standing roadmap: no read tells of it, a write naming it waits, and Undo brings it back', async () => {
  const { a, tree, steps } = await sailing();
  try {
    const { reading, session } = await openRoom(a, tree);
    let held = null;
    const acts = new BoardActs({ tree: new SkillTree(reading.roadmap().seed), treeId: tree, active: true, owner: true, progress: { completed: new Set(), completedAt: {} },
      query: new BoardQuery(), now: () => 17, session, showToast() {}, setQuery() {}, onReveal() {}, onQuiet() {}, onHeld: (hold) => { held = hold; }, track() {},
      report: (operation, error) => assert.fail(`${operation}: ${error}`), emit() {} });
    const whole = { 'Leave the dock': [], 'Tie a bowline': [], 'Sail with an instructor': ['Leave the dock', 'Tie a bowline'] };
    assert.deepEqual(told(roomStanding(reading), tree), whole);

    assert.equal(acts.delete([steps.knot]), true);
    assert.deepEqual({ held: [...held.ids], drawn: reading.roadmap().seed.nodes.map((step) => step.label).sort(), copy: roomStanding(reading).held },
      { held: [steps.knot], drawn: ['Leave the dock', 'Sail with an instructor', 'Tie a bowline'], copy: [] },
      'the Board writes its delete when its hold ends, so the copy still draws the step');
    const standing = () => roomStanding(reading, { held: held?.ids ?? [] });
    assert.deepEqual({ told: told(standing(), tree), held: standing().held },
      { told: { 'Leave the dock': [], 'Sail with an instructor': ['Leave the dock'] }, held: [{ tree, step: steps.knot }] });
    const tools = new RoadmapToolHost({ session: () => session, standing, about: tree, activity() {}, track() {}, mintProposalIds: (type) => `${type}0001` });
    assert.deepEqual([
      (await tools.run('get_nodes', { treeId: tree, nodeIds: [steps.knot] })).answer,
      (await tools.run('update_node', { treeId: tree, nodeId: steps.knot, label: 'Tie a cleat hitch' })).answer,
      (await tools.run('get_tree', { treeId: tree, fields: ['label'] })).answer.result.steps.map((step) => step.label),
    ], [{ refused: { code: 'unknown-step', id: steps.knot } }, { refused: { code: 'roadmap-not-ready', id: steps.knot } }, ['Leave the dock', 'Sail with an instructor']]);

    acts.cancelHold(held, false);
    assert.deepEqual({ held, told: told(standing(), tree) }, { held: null, told: whole }, 'Undo brings the step back');

    assert.equal(acts.delete([steps.knot]), true);
    acts.release('timer');
    await until(() => reading.roadmap().seed.nodes.length === 2, 1000);
    assert.deepEqual({ held, told: told(roomStanding(reading), tree), copy: roomStanding(reading).held },
      { held: null, told: { 'Leave the dock': [], 'Sail with an instructor': ['Leave the dock'] }, copy: [{ tree, step: steps.knot }] },
      'once the Board writes it, the copy holds the delete itself');
    reading.close();
  } finally {
    a.close();
  }
});

test('a roadmap the person only reads stands with the owner\'s marks as the room shows them, and what the server said each subtree has come to; their own roadmap reads its marks from the copy', async () => {
  const { a, tree, steps } = await sailing();
  try {
    const hold = a.engine.observe(RoadmapScopes.tree(tree));
    const records = hold.getSnapshot().drawn;
    hold.release();
    const reader = (subtrees = new Map()) => ({ subtrees,
      roadmap: () => new ReplicaRoadmap(roadmapRegistry, tree, [new HeldRoadmap({ id: tree, record: null, tree: records })], { listRead: true }) });
    const marks = { completed: new Set([steps.dock]), completedAt: { [steps.dock]: 1_800_000_000_000 } };
    const progress = (standing) => readContext(standing, { about: tree }).result.completed;
    assert.deepEqual({ shown: progress(roomStanding(reader(), { marks })), unshown: progress(roomStanding(reader())), own: roomStanding(reader(), { marks }).trees[0].own },
      { shown: [{ id: steps.dock, at: 1_800_000_000_000 }], unshown: [], own: false });
    const subtrees = new Map([[steps.knot, Opening.owned({ id: 't_00000000000000aa', done: 1, total: 1, state: 'complete' })]]);
    assert.deepEqual(roomStanding(reader(subtrees), { marks }).trees[0].marks.map((mark) => mark.node), [steps.dock].sort(),
      'a subtree the server told of marks its step only where the step owns that subtree');

    const { reading } = await openRoom(a, tree);
    assert.deepEqual(progress(roomStanding(reading, { marks })), [], 'the person\'s own roadmap reads the copy\'s marks, whatever is handed in');
    reading.close();
  } finally {
    a.close();
  }
});
