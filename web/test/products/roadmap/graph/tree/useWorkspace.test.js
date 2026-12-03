// The scene stand-in records every call by name, so a completion beat would show up beside the gauge.

import test from 'node:test';
import assert from 'node:assert/strict';

import { browserWith, renderHook } from '../../../gym/harness.mjs';

test('useWorkspace — a checklist all checked fills its step\'s gauge and never completes the step; one unchecked reopens only the gauge', async (t) => {
  browserWith();
  const { useWorkspace } = await import('../../../../../src/products/roadmap/graph/tree/useWorkspace.js');
  const calls = [];
  const sceneRef = { current: new Proxy({}, { get: (_, name) => (arcs) => calls.push([name, Object.fromEntries(arcs)]) }) };
  const hook = renderHook(t, () => useWorkspace({ sceneRef, treeRef: { current: null }, replicaRef: { current: null } }));
  const checklist = (mast, sails) => ({ rig: { subtasks: [{ id: 'mast', label: 'Raise the mast', done: mast }, { id: 'sails', label: 'Bend on the sails', done: sails }], note: '', links: [] } });

  for (const [mast, sails] of [[false, false], [true, false], [true, true], [true, false]]) {
    hook.tree.adoptWorkspaces(checklist(mast, sails));
    hook.tree.pushArcs();
  }

  assert.deepEqual(calls, [['setArcs', { rig: 0 }], ['setArcs', { rig: 0.5 }], ['setArcs', { rig: 1 }], ['setArcs', { rig: 0.5 }]]);
});

test('useWorkspace — a roadmap its read gives no workspaces is seated from this device\'s old store', async (t) => {
  browserWith();
  const { useWorkspace } = await import('../../../../../src/products/roadmap/graph/tree/useWorkspace.js');
  const { WorkspaceStore } = await import('../../../../../src/products/roadmap/persistence/WorkspaceStore.js');
  const kept = { dock: { subtasks: [{ id: 'bow', label: 'Cast off the bow line', done: false }], note: '', links: [] } };
  new WorkspaceStore().save('tree-kept', kept);
  const hook = renderHook(t, () => useWorkspace({ sceneRef: { current: null }, treeRef: { current: null }, replicaRef: { current: null } }));
  hook.tree.hydrateWorkspaces('tree-kept');
  assert.deepEqual(hook.tree.workspaceByNode, kept);
});

test('useWorkspace — a step that opens a tree gauges that tree in place of its subtasks, and draws no arc where nothing can be counted', async (t) => {
  browserWith();
  const { useWorkspace } = await import('../../../../../src/products/roadmap/graph/tree/useWorkspace.js');
  const { Opening } = await import('../../../../../src/products/roadmap/model/Opening.js');
  const calls = [];
  const sceneRef = { current: new Proxy({}, { get: (_, name) => (arcs) => calls.push([name, Object.fromEntries(arcs)]) }) };
  const opened = (done, total) => Opening.fromWire({ treeId: 't_opened', title: 'Opened', state: 'open', done, total, loop: false });
  const treeRef = { current: { nodes: [
    { id: 'plan' },
    { id: 'sail', opening: opened(3, 8) },
    { id: 'book', opening: opened(0, 0) },
    { id: 'bike', opening: Opening.fromWire({ treeId: 't_gone', missing: true }) },
    { id: 'late', opening: Opening.unread('t_late') },
  ] } };
  const hook = renderHook(t, () => useWorkspace({ sceneRef, treeRef, replicaRef: { current: null } }));
  const listed = (label) => ({ subtasks: [{ id: label, label, done: false }], note: '', links: [] });

  hook.tree.adoptWorkspaces({ plan: listed('Pick three things'), sail: listed('Join the club'), bike: listed('Order the chain') });
  hook.tree.pushArcs();

  assert.deepEqual(calls.at(-1), ['setArcs', { plan: 0, sail: 3 / 8, book: 0 }]);
});

test('useWorkspace — the room seats the replica’s workspaces and sends each edit through its workspace door, keeping none here', async (t) => {
  browserWith();
  const { useWorkspace } = await import('../../../../../src/products/roadmap/graph/tree/useWorkspace.js');
  const calls = [];
  const sceneRef = { current: new Proxy({}, { get: (_, name) => (arcs) => calls.push([name, Object.fromEntries(arcs)]) }) };
  const workspace = new Proxy({}, { get: (_, name) => (...args) => calls.push([name, ...args]) });
  const hook = renderHook(t, () => useWorkspace({ sceneRef, treeRef: { current: null }, replicaRef: { current: { writes: { workspace } } } }));
  const held = { rig: { subtasks: [{ id: 'mast', label: 'Raise the mast', done: true }], note: 'Calm day', links: [] } };
  hook.tree.adoptWorkspaces(held);
  hook.tree.pushArcs();
  hook.tree.onAddSubtask('rig', 'Bend on the sails');
  hook.tree.onToggleSubtask('rig', 'mast');
  hook.tree.onEditSubtask('rig', 'mast', 'Step the mast');
  hook.tree.onDeleteSubtask('rig', 'mast');
  hook.tree.onSetNote('rig', 'Rough day');
  hook.tree.onAddLink('rig', 'example.com');
  hook.tree.onDeleteLink('rig', 'chart');
  const reopened = renderHook(t, () => useWorkspace({ sceneRef, treeRef: { current: null }, replicaRef: { current: null } }));
  reopened.tree.hydrateWorkspaces('tree-replica');
  assert.deepEqual({ shown: hook.tree.workspaceByNode, calls, kept: reopened.tree.workspaceByNode }, {
    shown: held,
    calls: [
      ['setArcs', { rig: 1 }],
      ['addSubtask', 'rig', 'Bend on the sails'], ['setArcs', { rig: 1 }],
      ['toggleSubtask', 'rig', 'mast'], ['setArcs', { rig: 1 }],
      ['editSubtask', 'rig', 'mast', 'Step the mast'],
      ['deleteSubtask', 'rig', 'mast'], ['setArcs', { rig: 1 }],
      ['setNote', 'rig', 'Rough day'],
      ['addLink', 'rig', 'example.com'],
      ['deleteLink', 'rig', 'chart'],
    ],
    kept: {},
  });
});
