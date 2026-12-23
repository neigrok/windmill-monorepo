// Roadmap Coach D-2 from the room: the standing roadmap the abilities read is the device's copy as the room's reading
// holds it, less a step under a Board delete the person can still undo, with a reader's marks as the room shows them. On
// a real engine against roadmap's reference server, on the page Coach's rig (`coachRig.js`).

import test from 'node:test';
import assert from 'node:assert/strict';
import { until } from '../../../platform/sync/fakes.js';
import { roadmapRegistry } from '../domain/vectors.js';
import { openRoom, sailing } from './coachRig.js';
import { BoardQuery } from '../../../../src/products/roadmap/board/Board.js';
import { BoardActs } from '../../../../src/products/roadmap/board/useBoardActs.js';
import { roomStanding } from '../../../../src/products/roadmap/coach/roomStanding.js';
import { RoadmapToolHost } from '../../../../src/products/roadmap/coach/toolHost.js';
import { ReadAbilities } from '../../../../src/products/roadmap/domain/abilities/reads.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { Opening } from '../../../../src/products/roadmap/model/Opening.js';
import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { HeldRoadmap, ReplicaRoadmap } from '../../../../src/products/roadmap/room/ReplicaRoadmap.js';

// The steps a read of the roadmap tells of, by label, each with the labels of the steps it follows.
function told(standing, treeId) {
  const read = ReadAbilities.get_tree(standing, { treeId }, treeId);
  assert.ok('result' in read, JSON.stringify(read));
  const labels = new Map(read.result.steps.map((step) => [step.id, step.label]));
  return Object.fromEntries(read.result.steps.map((step) => [step.label, step.prerequisites.map((id) => labels.get(id))]));
}

test('a step under a Board delete the person can still undo is drawn by the copy and is not in the standing roadmap: no read tells of it, a write naming it waits, and Undo brings it back', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const room = await openRoom(t, a, tree);
  const { reading } = room;
  const session = room.session();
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
});

test('a roadmap the person only reads stands with the owner\'s marks as the room shows them, and what the server said each subtree has come to; their own roadmap reads its marks from the copy', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const hold = a.engine.observe(RoadmapScopes.tree(tree));
  const records = hold.getSnapshot().drawn;
  hold.release();
  const reader = (subtrees = new Map()) => ({ subtrees,
    roadmap: () => new ReplicaRoadmap(roadmapRegistry, tree, [new HeldRoadmap({ id: tree, record: null, tree: records })], { listRead: true }) });
  const marks = { completed: new Set([steps.dock]), completedAt: { [steps.dock]: 1_800_000_000_000 } };
  const progress = (standing) => ReadAbilities.get_progress(standing, { treeId: tree }, tree).result.completed;
  assert.deepEqual({ shown: progress(roomStanding(reader(), { marks })), unshown: progress(roomStanding(reader())), own: roomStanding(reader(), { marks }).trees[0].own },
    { shown: [{ id: steps.dock, at: 1_800_000_000_000 }], unshown: [], own: false });
  const subtrees = new Map([[steps.knot, Opening.owned({ id: 't_00000000000000aa', done: 1, total: 1, state: 'complete' })]]);
  assert.deepEqual(roomStanding(reader(subtrees), { marks }).trees[0].marks.map((mark) => mark.node), [steps.dock].sort(),
    'a subtree the server told of marks its step only where the step owns that subtree');

  const { reading } = await openRoom(t, a, tree);
  assert.deepEqual(progress(roomStanding(reading, { marks })), [], 'the person\'s own roadmap reads the copy\'s marks, whatever is handed in');
});
