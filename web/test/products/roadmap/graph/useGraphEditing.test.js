import test from 'node:test';
import assert from 'node:assert/strict';
import { isDeepStrictEqual } from 'node:util';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { until } from '../../../platform/sync/fakes.js';
import { roadmapRegistry } from '../domain/vectors.js';
import { CreateRoadmap } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { ReplicaReading } from '../../../../src/products/roadmap/room/ReplicaReading.js';
import { useGraphEditing } from '../../../../src/products/roadmap/graph/useGraphEditing.js';
import { useTabletEditing } from '../../../../src/products/roadmap/graph/tablet/useTabletEditing.js';
import { useRoomTend } from '../../../../src/products/roadmap/tending/useTend.js';
import { parsePlan } from '../../../../src/products/roadmap/paste/planGrammar.js';
import { edgeKey } from '../../../../src/products/roadmap/scene/edgeKey.js';
import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { renderHook } from '../../gym/harness.mjs';
import { standingWithout } from '../../../../src/products/roadmap/model/domainReads.js';

// The Graph's editing hooks over a room on the device's copy of one roadmap: Choose a course, then Read the wind and Tie
// the knots after it, then Leave the dock after Read the wind. `ids` names each step by its key.
async function room(t) {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  t.after(() => a.close());
  const created = await a.runner.runAct(new CreateRoadmap('Sail', { steps: [
    { key: 'course', label: 'Choose a course', icon: '', color: 'terracotta' },
    { key: 'wind', label: 'Read the wind', icon: '', color: 'terracotta' },
    { key: 'dock', label: 'Leave the dock', icon: '', color: 'terracotta' },
    { key: 'knots', label: 'Tie the knots', icon: '', color: 'terracotta' },
  ], links: [['course', 'wind'], ['wind', 'dock'], ['course', 'knots']] }));
  assert.equal(created.kind, 'committed', JSON.stringify(created));
  const { tree: treeId, steps: ids } = created.result;
  for (const scope of [RoadmapScopes.tree(treeId), RoadmapScopes.overlay(treeId)]) a.observe(scope);
  await a.sync();
  const projectionRef = { current: null };
  const sessionRef = { current: null };
  const snapshot = { engine: a.engine, ready: true, online: true, error: false };
  const reading = new ReplicaReading({ treeId, room: { sessionRef }, say: () => {}, timers: a.env.timers,
    session: { getSnapshot: () => snapshot, subscribe: () => () => {} },
    repository: { loadProgress: async () => assert.fail('an owner reads their own marks'), loadActivity: async () => [] } });
  assert.notEqual(await reading.read({ signal: new AbortController().signal }), null);
  reading.follow({ onTree: (data) => { projectionRef.current = data; }, onProgress() {}, onWorkspace() {}, onGuides() {}, onLanding() {}, onActivity() {} });
  t.after(() => reading.close());
  const session = sessionRef.current;
  projectionRef.current = session.treeData();
  const treeRef = { current: null };
  const standingTreeRef = { current: null };
  const toasts = [];
  const selectedIdRef = { current: null };
  const scene = {
    nodesById: new Map(projectionRef.current.nodes.map((node) => [node.id, node])),
    select() {}, pulseNode() {}, setLongPress() {}, setFaded() {}, clearFaded() {}, pickEdge: () => null,
    setEditTap(handler) { this.tap = handler; },
  };
  const selection = {
    selectedIdRef, selectedIdsRef: { current: new Set() }, selectedEdgesRef: { current: new Set() },
    setSelectedId: (id) => { selectedIdRef.current = id; }, leaveMulti() {}, enterMulti() {}, toggleMember() {}, multiMode: false,
  };
  const editing = renderHook(t, () => useGraphEditing({
    room: { sessionRef, projectionRef, sceneRef: { current: scene }, treeRef, standingTreeRef },
    legendRef: { current: [] }, desktopEditorRef: { current: true }, selection, emit() {},
    showToast: (message, options) => toasts.push({ message, ...options }),
  }));
  const tablet = renderHook(t, () => useTabletEditing({
    tabletEditor: true, scene, tree: new SkillTree(projectionRef.current),
    nodesById: new Map(projectionRef.current.nodes.map((node) => [node.id, node])), selectedNode: null, projectionRef, selection, editing: editing.tree,
  }));
  return { session, sessionRef, ids, editing, tablet, scene, selection, toasts, treeRef, standingTreeRef };
}

// Each step as the device's copy holds it now, by id.
const steps = ({ session }) => Object.fromEntries(session.treeData().nodes.map(({ id, label, color, prerequisites }) => [id, { label, color, prerequisites: [...prerequisites].sort() }]));
// Waits for the device's copy to hold `expected`, then says whether it does.
const holds = async (fixture, expected) => {
  await until(() => isDeepStrictEqual(steps(fixture), expected), 1000).catch(() => {});
  assert.deepEqual(steps(fixture), expected);
};
const changed = async (fixture, before) => until(() => !isDeepStrictEqual(steps(fixture), before), 1000);
const LATER_RENAME = 'Tie better knots';
const later = async ({ session, ids }) => {
  const receipt = session.dispatch({ kind: 'RenameNode', id: ids.knots, label: LATER_RENAME });
  await receipt.landed;
};
const withLater = ({ ids }, expected) => ({ ...expected, [ids.knots]: { ...expected[ids.knots], label: LATER_RENAME } });

const ACTS = [
  ['Graph delete', 'delete', 'Step deleted', ({ editing, ids }) => editing.tree.deleteNodeAt(ids.dock)],
  ['Graph bulk delete', 'delete', '1 step and 1 link deleted', ({ editing, selection, ids }) => {
    selection.selectedIdsRef.current = new Set([ids.dock]);
    selection.selectedEdgesRef.current = new Set([edgeKey(ids.course, ids.knots)]);
    editing.tree.bulkDelete();
  }],
  ['Graph bulk recolor', 'recolor', '2 steps recolored', ({ editing, selection, ids }) => {
    selection.selectedIdsRef.current = new Set([ids.wind, ids.dock]);
    editing.tree.bulkRecolor('gold');
  }],
  ['paste graft', 'graft', 'Added 2 steps under “Choose a course”', ({ editing }) => {
    editing.tree.graftImported(parsePlan('- Rent a boat\n- Find a crew', [], { bindOnly: true }), 'graph');
  }],
  ['tablet rename', 'rename', 'Renamed', ({ tablet, ids }) => tablet.tree.renameStep(ids.wind, 'Read the sky')],
  ['tablet recolor', 'recolor', 'Recolored', ({ tablet, ids }) => tablet.tree.recolorStep(ids.wind, 'gold')],
  ['tablet add step', 'add', 'Step added', ({ tablet, ids }) => tablet.tree.addStepUnder(ids.course)],
  ['tablet link removal', 'link_remove', 'Link removed', ({ tablet, ids }) => {
    tablet.tree.setRemoving({ from: ids.wind, to: ids.dock });
    tablet.tree.removeLink();
  }],
  ['tablet link', 'link_add', 'Linked', ({ tablet, scene, ids }) => {
    tablet.tree.enterAim(ids.knots);
    scene.tap(0, 0, ids.dock);
  }],
];

test('a plan pasted on the Board puts its toast and Undo on the Board, and the Undo takes back only the graft', async (t) => {
  const fixture = await room(t);
  const { editing, toasts } = fixture;
  const before = steps(fixture);
  editing.tree.graftImported(parsePlan('- Rent a boat\n- Find a crew', [], { bindOnly: true }), 'board');
  await until(() => toasts.length === 1, 1000);
  assert.notDeepEqual(steps(fixture), before);
  const { action, ...options } = toasts[0];
  assert.deepEqual(options, { message: 'Added 2 steps under “Choose a course”', surface: 'board', act: 'graft' });
  action.run();
  await holds(fixture, before);
});

test('the Graph refuses a delete that takes the last root a hold leaves standing, from either door', async (t) => {
  const fixture = await room(t);
  const { session, editing, toasts, standingTreeRef, ids } = fixture;
  await session.dispatch({ kind: 'CreateNode', id: session.mintStepId(), label: 'Sail solo', icon: 'sparkles', color: 'gold' }).landed;
  const tree = new SkillTree(session.treeData());
  const solo = tree.nodes.find((step) => step.label === 'Sail solo').id;
  assert.deepEqual(tree.roots().map((root) => root.id).sort(), [ids.course, solo].sort());
  const before = steps(fixture);
  standingTreeRef.current = standingWithout(tree, [solo]);
  editing.tree.deleteNodeAt(ids.course);
  assert.deepEqual(session.undoStack.length, 1, 'nothing was written');
  assert.deepEqual(toasts, []);
  standingTreeRef.current = tree;
  editing.tree.deleteNodeAt(ids.course);
  await changed(fixture, before);
});

test('select-all then Delete on a many-rooted roadmap is refused like the sole root', async (t) => {
  const fixture = await room(t);
  const { session, editing, selection, toasts, standingTreeRef } = fixture;
  await session.dispatch({ kind: 'CreateNode', id: session.mintStepId(), label: 'Sail solo', icon: 'sparkles', color: 'gold' }).landed;
  standingTreeRef.current = new SkillTree(session.treeData());
  const before = steps(fixture);
  selection.selectedIdsRef.current = new Set(Object.keys(before));
  editing.tree.bulkDelete();
  assert.deepEqual([session.undoStack.length, steps(fixture), toasts], [1, before, []]);
});

for (const [name, act, message, perform] of ACTS) {
  test(`${name}: its toast Undo after a later gesture reverts only its own act`, async (t) => {
    const fixture = await room(t);
    const { session, toasts } = fixture;
    const before = steps(fixture);
    perform(fixture);
    await until(() => toasts.length === 1, 1000);
    assert.notDeepEqual(steps(fixture), before);
    const { action, ...options } = toasts[0];
    assert.deepEqual(options, { message, surface: 'graph', act });
    assert.deepEqual({ label: action.label, receipt: action.receipt }, { label: 'Undo', receipt: true });
    await later(fixture);
    action.run();
    await holds(fixture, withLater(fixture, before));
    action.run();
    await holds(fixture, withLater(fixture, before));
    session.undo();
    await holds(fixture, before);
  });

  test(`${name}: an act the global stack already took back leaves its toast Undo with nothing to do`, async (t) => {
    const fixture = await room(t);
    const { session, toasts } = fixture;
    const before = steps(fixture);
    perform(fixture);
    await until(() => toasts.length === 1, 1000);
    session.undo();
    await holds(fixture, before);
    await later(fixture);
    toasts[0].action.run();
    await holds(fixture, withLater(fixture, before));
  });

  test(`${name}: a session that takes nothing says nothing`, async (t) => {
    const fixture = await room(t);
    const taking = fixture.session;
    fixture.sessionRef.current = Object.assign(Object.create(taking), { dispatch: () => null });
    perform(fixture);
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.deepEqual(fixture.toasts, []);
  });
}

test('Undo of an added step clears the selection it took, and a later naming goes with it', async (t) => {
  const fixture = await room(t);
  const { session, selection, toasts, tablet, ids } = fixture;
  const before = steps(fixture);
  tablet.tree.addStepUnder(ids.course);
  const added = selection.selectedIdRef.current;
  assert.ok(added);
  await until(() => toasts.length === 1, 1000);
  await session.dispatch({ kind: 'RenameNode', id: added, label: 'Named after planting' }).landed;
  toasts[0].action.run();
  await holds(fixture, before);
  assert.equal(selection.selectedIdRef.current, null);
});

test('naming a new step is part of adding it and asks for no toast; renaming a named one does', async (t) => {
  const fixture = await room(t);
  const { session, toasts, tablet, ids } = fixture;
  const bud = session.mintStepId();
  await session.dispatch({ kind: 'CreateNode', id: bud, label: '', parentId: ids.course }).landed;
  tablet.tree.renameStep(bud, 'Named');
  await until(() => steps(fixture)[bud]?.label === 'Named', 1000);
  assert.deepEqual(toasts, []);
  tablet.tree.renameStep(bud, 'Renamed');
  await until(() => toasts.length === 1, 1000);
});

test('an unchanged rename writes nothing and asks for no toast', async (t) => {
  const fixture = await room(t);
  const stack = fixture.session.undoStack.length;
  fixture.tablet.tree.renameStep(fixture.ids.wind, 'Read the wind');
  assert.deepEqual([fixture.session.undoStack.length, fixture.toasts], [stack, []]);
});

test('Ask AI: its Undo deletes exactly what the run planted, keeps a later gesture, and says so', async (t) => {
  const fixture = await room(t);
  const { session, ids } = fixture;
  const planted = session.mintStepId();
  await session.dispatch({ kind: 'CreateNode', id: planted, label: 'From the run', parentId: ids.course, color: 'terracotta' }).landed;
  const before = steps(fixture);
  const toasts = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (url) => ({
    ok: true,
    json: async () => (String(url).endsWith('/tend')
      ? { status: 'done', summary: 'Added 1 step', edits: 1, created: [planted], detail: 'One step fits here.' }
      : { enabled: true }),
  });
  t.after(() => { globalThis.fetch = realFetch; });
  const tend = renderHook(t, () => useRoomTend({
    treeId: 'sail', treeMine: true, status: 'signed-in', shared: false, demo: false,
    room: { sessionRef: { current: session }, sceneRef: { current: null } }, showToast: (message, options) => toasts.push({ message, ...options }),
  }));
  await tend.tree.submitTend('Add a step');
  const { action, ...receipt } = toasts[0];
  assert.deepEqual(receipt, { message: 'Added 1 step', surface: 'tend', holdMs: 6000, detail: 'One step fits here.' });
  assert.equal(action.label, 'Undo');
  await later(fixture);
  action.run();
  const { [planted]: ran, ...rest } = before;
  assert.ok(ran);
  await holds(fixture, withLater(fixture, rest));
  await until(() => toasts.length === 2, 1000);
  assert.deepEqual(toasts.slice(1), [{ message: 'AI changes reverted', surface: 'tend' }]);
});

test('Ask AI: an Undo the session cannot take claims nothing', async (t) => {
  const toasts = [];
  const realFetch = globalThis.fetch;
  globalThis.fetch = async (url) => ({
    ok: true,
    json: async () => (String(url).endsWith('/tend') ? { status: 'done', summary: 'Added 1 step', edits: 1, created: ['ai-1'] } : { enabled: true }),
  });
  t.after(() => { globalThis.fetch = realFetch; });
  const tend = renderHook(t, () => useRoomTend({
    treeId: 'sail', treeMine: true, status: 'signed-in', shared: false, demo: false,
    room: { sessionRef: { current: { dispatch: () => null } }, sceneRef: { current: null } }, showToast: (message, options) => toasts.push({ message, ...options }),
  }));
  await tend.tree.submitTend('Add a step');
  toasts[0].action.run();
  assert.equal(toasts.length, 1);
});

test('the Graph\'s writes keep the sole root: a step alone, or anywhere in a selection, and what is left stays standing', async (t) => {
  const fixture = await room(t);
  const { session, editing, selection, toasts, standingTreeRef, ids } = fixture;
  standingTreeRef.current = new SkillTree(session.treeData());
  const before = steps(fixture);
  editing.tree.deleteNodeAt(ids.course);
  selection.selectedIdsRef.current = new Set([ids.course, ids.wind]);
  selection.selectedEdgesRef.current = new Set([edgeKey(ids.course, ids.knots)]);
  editing.tree.bulkDelete();
  assert.deepEqual([session.undoStack.length, steps(fixture), toasts], [0, before, []]);

  selection.selectedIdsRef.current = new Set([ids.knots]);
  selection.selectedEdgesRef.current = new Set();
  editing.tree.bulkDelete();
  await until(() => Object.keys(steps(fixture)).length === 3, 1000);
  assert.deepEqual(Object.keys(steps(fixture)).sort(), [ids.course, ids.dock, ids.wind].sort());
});
