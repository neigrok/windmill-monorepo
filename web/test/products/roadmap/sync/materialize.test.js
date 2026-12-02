import { test } from 'node:test';
import assert from 'node:assert/strict';
import { TreeLattice, HlcClock } from '../../../../src/products/roadmap/carry/oldFormat/lattice.js';
import { materialize } from '../../../../src/products/roadmap/sync/materialize.js';

function newTree() {
  const lattice = new TreeLattice('t_0000000000000000', 'Bulk');
  const clock = new HlcClock('tester');
  const play = (gesture) => lattice.join(materialize(gesture, lattice, clock));
  return { lattice, play };
}

function project(lattice) {
  return lattice.toTreeData().nodes
    .map((n) => ({ id: n.id, prerequisites: [...n.prerequisites].sort() }))
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

test('two leaf siblings: both tombstoned, no stray edges left behind', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'root', label: 'Root' });
  play({ kind: 'CreateNode', id: 'a', label: 'A', parentId: 'root' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'root' });

  play({ kind: 'BulkDelete', nodeIds: ['a', 'b'], edges: [] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'root', prerequisites: [] },
  ]);
});

test('middle node whose child keeps another live parent: child NOT spliced up', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'p1', label: 'P1' });
  play({ kind: 'CreateNode', id: 'p2', label: 'P2' });
  play({ kind: 'CreateNode', id: 'm', label: 'M', parentId: 'p1' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'm' });
  play({ kind: 'AddEdge', from: 'p2', to: 'c' });

  play({ kind: 'BulkDelete', nodeIds: ['m'], edges: [] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'c', prerequisites: ['p2'] },
    { id: 'p1', prerequisites: [] },
    { id: 'p2', prerequisites: [] },
  ]);
});

test('middle node whose child has only that parent: child re-tethered to the grandparent', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'gp', label: 'GP' });
  play({ kind: 'CreateNode', id: 'm', label: 'M', parentId: 'gp' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'm' });

  play({ kind: 'BulkDelete', nodeIds: ['m'], edges: [] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'c', prerequisites: ['gp'] },
    { id: 'gp', prerequisites: [] },
  ]);
});

test('chain a→b→c, both a and b doomed: c re-tethered TRANSITIVELY to a live grandparent, not to doomed b', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'R', label: 'R' });
  play({ kind: 'CreateNode', id: 'a', label: 'A', parentId: 'R' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'a' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'b' });

  play({ kind: 'BulkDelete', nodeIds: ['a', 'b'], edges: [] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'R', prerequisites: [] },
    { id: 'c', prerequisites: ['R'] },
  ]);
});

test('chain a→b→c where a was a root, both doomed: c becomes a root (no live ancestor to splice to)', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'a', label: 'A' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'a' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'b' });

  play({ kind: 'BulkDelete', nodeIds: ['a', 'b'], edges: [] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'c', prerequisites: [] },
  ]);
});

test('diamond: a child of two doomed nodes never re-tethers to a doomed node or to itself', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'R', label: 'R' });
  play({ kind: 'CreateNode', id: 'a', label: 'A', parentId: 'R' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'a' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'a' });
  play({ kind: 'AddEdge', from: 'b', to: 'c' });

  play({ kind: 'BulkDelete', nodeIds: ['a', 'b'], edges: [] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'R', prerequisites: [] },
    { id: 'c', prerequisites: ['R'] },
  ]);
  const c = lattice.toTreeData().nodes.find((n) => n.id === 'c');
  assert.deepStrictEqual([...c.prerequisites].filter((p) => ['a', 'b', 'c'].includes(p)), []);
});

test('one-element BulkDelete is byte-equivalent to DeleteNode on the projected tree', () => {
  const seed = (play) => {
    play({ kind: 'CreateNode', id: 'gp', label: 'GP' });
    play({ kind: 'CreateNode', id: 'm', label: 'M', parentId: 'gp' });
    play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'm' });
  };

  const single = newTree();
  seed(single.play);
  single.play({ kind: 'DeleteNode', id: 'm' });

  const bulk = newTree();
  seed(bulk.play);
  bulk.play({ kind: 'BulkDelete', nodeIds: ['m'], edges: [] });

  const expected = [
    { id: 'c', prerequisites: ['gp'] },
    { id: 'gp', prerequisites: [] },
  ];
  assert.deepStrictEqual(project(single.lattice), expected);
  assert.deepStrictEqual(project(bulk.lattice), expected);
  assert.deepStrictEqual(project(single.lattice), project(bulk.lattice));
});

test('BulkDelete edges: an edge between survivors is removed alongside the doomed nodes', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'root', label: 'Root' });
  play({ kind: 'CreateNode', id: 'a', label: 'A', parentId: 'root' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'root' });
  play({ kind: 'CreateNode', id: 'x', label: 'X', parentId: 'root' });
  play({ kind: 'AddEdge', from: 'a', to: 'b' });

  play({ kind: 'BulkDelete', nodeIds: ['x'], edges: [{ from: 'a', to: 'b' }] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'a', prerequisites: ['root'] },
    { id: 'b', prerequisites: ['root'] },
    { id: 'root', prerequisites: [] },
  ]);
});

test('BulkDelete edges: an explicitly listed incident edge retires with the doomed node', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'root', label: 'Root' });
  play({ kind: 'CreateNode', id: 'a', label: 'A', parentId: 'root' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'root' });
  play({ kind: 'AddEdge', from: 'a', to: 'b' });

  play({ kind: 'BulkDelete', nodeIds: ['a'], edges: [{ from: 'a', to: 'b' }] });

  assert.deepStrictEqual(project(lattice), [
    { id: 'b', prerequisites: ['root'] },
    { id: 'root', prerequisites: [] },
  ]);
});

function colors(lattice) {
  return lattice.toTreeData().nodes
    .map((n) => ({ id: n.id, color: n.color }))
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
}

test('BulkRecolor: three selected nodes all take the new hue', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'a', label: 'A' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'a' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'b' });

  play({ kind: 'BulkRecolor', nodeIds: ['a', 'b', 'c'], color: 'sky' });

  assert.deepStrictEqual(colors(lattice), [
    { id: 'a', color: 'sky' },
    { id: 'b', color: 'sky' },
    { id: 'c', color: 'sky' },
  ]);
});

test('BulkRecolor: a node outside the id list keeps its own hue', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'a', label: 'A', color: 'terracotta' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'a', color: 'gold' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', parentId: 'b', color: 'terracotta' });

  play({ kind: 'BulkRecolor', nodeIds: ['a', 'c'], color: 'plum' });

  assert.deepStrictEqual(colors(lattice), [
    { id: 'a', color: 'plum' },
    { id: 'b', color: 'gold' },
    { id: 'c', color: 'plum' },
  ]);
});

test('BulkRecolor: an id absent from the projection is skipped (no phantom node)', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'a', label: 'A' });

  play({ kind: 'BulkRecolor', nodeIds: ['a', 'ghost'], color: 'olive' });

  assert.deepStrictEqual(colors(lattice), [
    { id: 'a', color: 'olive' },
  ]);
});

test('one-element BulkRecolor is byte-equivalent to SetNodeColor on the projected tree', () => {
  const seed = (play) => {
    play({ kind: 'CreateNode', id: 'a', label: 'A' });
    play({ kind: 'CreateNode', id: 'b', label: 'B', parentId: 'a' });
  };

  const single = newTree();
  seed(single.play);
  single.play({ kind: 'SetNodeColor', id: 'a', color: 'brick' });

  const bulk = newTree();
  seed(bulk.play);
  bulk.play({ kind: 'BulkRecolor', nodeIds: ['a'], color: 'brick' });

  const expected = [
    { id: 'a', color: 'brick' },
    { id: 'b', color: 'terracotta' },
  ];
  assert.deepStrictEqual(colors(single.lattice), expected);
  assert.deepStrictEqual(colors(bulk.lattice), expected);
  assert.deepStrictEqual(colors(single.lattice), colors(bulk.lattice));
});

const orderOf = (lattice, id) => lattice.toTreeData().nodes.find((n) => n.id === id).order;

test('ImportSubgraph append: pasted children land after the graft parent existing child', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'root', label: 'Root' });
  play({ kind: 'CreateNode', id: 'existing', label: 'E', parentId: 'root' });

  play({ kind: 'ImportSubgraph', nodes: [{ id: 'p1', label: 'P1' }, { id: 'p2', label: 'P2' }], edges: [{ from: 'root', to: 'p1' }, { from: 'root', to: 'p2' }] });

  const e = orderOf(lattice, 'existing');
  const p1 = orderOf(lattice, 'p1');
  const p2 = orderOf(lattice, 'p2');
  assert.ok(e < p1 && p1 < p2, `expected existing(${e}) < p1(${p1}) < p2(${p2})`);
});

test('ImportSubgraph: a pasted node that already carries an order keeps it (doc round-trip)', () => {
  const { lattice, play } = newTree();
  play({ kind: 'ImportSubgraph', nodes: [{ id: 'x', label: 'X', order: 'Zz' }], edges: [] });
  assert.strictEqual(orderOf(lattice, 'x'), 'Zz');
});

test('ImportSubgraph: pasted roots get distinct ascending keys', () => {
  const { lattice, play } = newTree();
  play({ kind: 'ImportSubgraph', nodes: [{ id: 'r1', label: 'R1' }, { id: 'r2', label: 'R2' }, { id: 'r3', label: 'R3' }], edges: [] });
  const [r1, r2, r3] = ['r1', 'r2', 'r3'].map((id) => orderOf(lattice, id));
  assert.ok(r1 < r2 && r2 < r3, `expected ascending, got ${r1}, ${r2}, ${r3}`);
});

test('DescribeNode writes only the description register — no edges, no kinds, no other node fields', () => {
  const { lattice } = newTree();
  const clock = new HlcClock('tester');
  lattice.join(materialize({ kind: 'CreateNode', id: 'n1', label: 'Step' }, lattice, clock));

  const writes = materialize({ kind: 'DescribeNode', id: 'n1', description: 'A tidy summary' }, lattice, clock);

  assert.deepStrictEqual(writes.edges, []);
  assert.deepStrictEqual(writes.kinds, []);
  assert.strictEqual(writes.nodes.length, 1);
  const entry = writes.nodes[0];
  assert.deepStrictEqual(Object.keys(entry).sort(), ['description', 'descriptionAt', 'id']);
  assert.strictEqual(entry.id, 'n1');
  assert.strictEqual(entry.description, 'A tidy summary');
  assert.strictEqual(typeof entry.descriptionAt, 'string');
  assert.ok(entry.descriptionAt.length > 0);
});

test('DescribeNode projects onto the node and leaves label/color untouched; a later write wins', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'n1', label: 'Step', color: 'sky' });

  play({ kind: 'DescribeNode', id: 'n1', description: 'first' });
  const afterFirst = lattice.toTreeData().nodes.find((n) => n.id === 'n1');
  assert.strictEqual(afterFirst.description, 'first');
  assert.strictEqual(afterFirst.label, 'Step');
  assert.strictEqual(afterFirst.color, 'sky');

  play({ kind: 'DescribeNode', id: 'n1', description: 'second' });
  const afterSecond = lattice.toTreeData().nodes.find((n) => n.id === 'n1');
  assert.strictEqual(afterSecond.description, 'second');
  assert.strictEqual(afterSecond.label, 'Step');
  assert.strictEqual(afterSecond.color, 'sky');
});

test('DescribeNode clearing back to empty drops the description from the projection', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'n1', label: 'Step' });
  play({ kind: 'DescribeNode', id: 'n1', description: 'something' });
  assert.strictEqual(lattice.toTreeData().nodes.find((n) => n.id === 'n1').description, 'something');

  play({ kind: 'DescribeNode', id: 'n1', description: '' });
  assert.strictEqual(lattice.toTreeData().nodes.find((n) => n.id === 'n1').description, undefined);
});

// Created: when each step was added to this roadmap, read from the projection the Board sorts by.
function timedTree() {
  const lattice = new TreeLattice('t_0000000000000000', 'Sail');
  const hlc = new HlcClock('tester');
  const play = (wallMs, gesture) => lattice.join(materialize(gesture, lattice, { tick: () => hlc.tick(wallMs) }));
  const created = () => Object.fromEntries(lattice.toTreeData().nodes.map((n) => [n.id, n.createdMs]));
  return { play, created };
}

test('Created: a create stamps each step with the moment it is added', () => {
  const { play, created } = timedTree();
  play(Date.UTC(2026, 9, 21, 10), { kind: 'CreateNode', id: 'wind', label: 'Read the wind' });
  play(Date.UTC(2026, 9, 22, 10), { kind: 'CreateNode', id: 'bowline', label: 'Tie a bowline', parentId: 'wind' });

  assert.deepStrictEqual(created(), {
    wind: Date.UTC(2026, 9, 21, 10),
    bowline: Date.UTC(2026, 9, 22, 10),
  });
});

test('Created: an import gives every pasted step the one import time', () => {
  const { play, created } = timedTree();
  play(Date.UTC(2026, 9, 19, 9), { kind: 'CreateNode', id: 'root', label: 'Sail' });
  play(Date.UTC(2026, 9, 20, 9), {
    kind: 'ImportSubgraph',
    nodes: [{ id: 'knots', label: 'Knots' }, { id: 'bowline', label: 'Bowline' }],
    edges: [{ from: 'root', to: 'knots' }, { from: 'knots', to: 'bowline' }],
  });

  assert.deepStrictEqual(created(), {
    root: Date.UTC(2026, 9, 19, 9),
    knots: Date.UTC(2026, 9, 20, 9),
    bowline: Date.UTC(2026, 9, 20, 9),
  });
});

test('Created: renaming, describing, recolouring, reordering, rewiring and deleting a neighbour leave it alone', () => {
  const { play, created } = timedTree();
  play(Date.UTC(2026, 9, 20, 9), { kind: 'CreateNode', id: 'root', label: 'Sail' });
  play(Date.UTC(2026, 9, 21, 9), { kind: 'CreateNode', id: 'knots', label: 'Knots', parentId: 'root' });
  play(Date.UTC(2026, 9, 21, 9), { kind: 'CreateNode', id: 'spare', label: 'Spare', parentId: 'knots' });

  const later = Date.UTC(2026, 9, 30, 12);
  play(later, { kind: 'RenameNode', id: 'knots', label: 'Knots and hitches' });
  play(later, { kind: 'DescribeNode', id: 'knots', description: 'Six to start' });
  play(later, { kind: 'SetNodeColor', id: 'knots', color: 'olive' });
  play(later, { kind: 'SetNodeOrder', id: 'knots', order: 'a5' });
  play(later, { kind: 'RemoveEdge', from: 'root', to: 'knots' });
  play(later, { kind: 'AddEdge', from: 'root', to: 'knots' });
  play(later, { kind: 'BulkRecolor', nodeIds: ['root', 'knots'], color: 'gold' });
  play(later, { kind: 'DeleteNode', id: 'spare' });

  assert.deepStrictEqual(created(), {
    root: Date.UTC(2026, 9, 20, 9),
    knots: Date.UTC(2026, 9, 21, 9),
  });
});

test('CreateNode prerequisites are deduplicated and stamped with the node in one write', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'a' });
  play({ kind: 'CreateNode', id: 'b' });
  const at = { ms: 2000000000000, counter: 0, actor: 'fixed' };
  const stamp = '2000000000000:0:fixed';
  const writes = materialize({ kind: 'CreateNode', id: 'new', label: 'New', description: 'Description', color: 'sky', prerequisites: ['a', 'b', 'a'] }, lattice, { tick: () => at });
  assert.deepEqual(writes, {
    nodes: [{ id: 'new', createdAt: stamp, label: 'New', labelAt: stamp, icon: '', iconAt: stamp,
      color: 'sky', colorAt: stamp, order: 'a0', orderAt: stamp,
      description: 'Description', descriptionAt: stamp }],
    edges: [{ from: 'a', to: 'new', addedAt: stamp }, { from: 'b', to: 'new', addedAt: stamp }], kinds: [],
  });
  lattice.join(writes);
  assert.deepEqual(materialize({ kind: 'CreateNode', id: 'new', prerequisites: ['a', 'b'] }, lattice, { tick: () => at }), { nodes: [], edges: [], kinds: [] });
});

test('DeleteNode and BulkDelete stamp complete resplice and incident-edge retirement writes', () => {
  const { lattice, play } = newTree();
  play({ kind: 'ImportSubgraph', nodes: ['p', 'q', 'a', 'b', 'c', 'd'].map((id) => ({ id })), edges: [
    { from: 'p', to: 'a' }, { from: 'q', to: 'a' }, { from: 'a', to: 'b' },
    { from: 'a', to: 'c' }, { from: 'b', to: 'c' }, { from: 'b', to: 'd' }, { from: 'p', to: 'd' },
  ] });
  const clock = { tick: () => ({ ms: 2000000000000, counter: 0, actor: 'fixed' }) };
  const stamp = '2000000000000:0:fixed';
  assert.deepEqual(materialize({ kind: 'DeleteNode', id: 'a' }, lattice, clock), {
    nodes: [{ id: 'a', deletedAt: stamp }], edges: [
      { from: 'p', to: 'b', addedAt: stamp }, { from: 'q', to: 'b', addedAt: stamp },
      { from: 'p', to: 'a', removedAt: stamp }, { from: 'q', to: 'a', removedAt: stamp },
      { from: 'a', to: 'b', removedAt: stamp }, { from: 'a', to: 'c', removedAt: stamp },
    ], kinds: [],
  });
  assert.deepEqual(materialize({ kind: 'BulkDelete', nodeIds: ['a', 'b'], edges: [{ from: 'p', to: 'd' }] }, lattice, clock), {
    nodes: [{ id: 'a', deletedAt: stamp }, { id: 'b', deletedAt: stamp }], edges: [
      { from: 'p', to: 'c', addedAt: stamp }, { from: 'q', to: 'c', addedAt: stamp },
      { from: 'p', to: 'a', removedAt: stamp }, { from: 'q', to: 'a', removedAt: stamp },
      { from: 'a', to: 'b', removedAt: stamp }, { from: 'a', to: 'c', removedAt: stamp },
      { from: 'b', to: 'c', removedAt: stamp }, { from: 'b', to: 'd', removedAt: stamp },
      { from: 'p', to: 'd', removedAt: stamp },
    ], kinds: [],
  });
});

test('BulkDelete retires every present incident edge in the tombstone and resplice stamp', () => {
  const lattice = new TreeLattice('sail');
  lattice.join({ nodes: ['p', 'wind', 'dock', 'dead', 'spare'].map((id) => ({
    id, label: id, labelAt: '100:0:seed', createdAt: '100:0:seed',
    ...(id === 'dead' ? { deletedAt: '150:0:seed' } : {}),
  })), edges: [
    { from: 'p', to: 'wind', addedAt: '100:0:seed' },
    { from: 'wind', to: 'dock', addedAt: '100:0:seed' },
    { from: 'dead', to: 'wind', addedAt: '100:0:seed' },
    { from: 'wind', to: 'dead', addedAt: '100:0:seed' },
    { from: 'p', to: 'spare', addedAt: '100:0:seed' },
    { from: 'dead', to: 'spare', addedAt: '100:0:seed' },
    { from: 'wind', to: 'spare', addedAt: '100:0:seed', removedAt: '150:0:seed' },
  ] });
  const writes = materialize({ kind: 'BulkDelete', nodeIds: ['wind'] }, lattice,
    { tick: () => ({ ms: 200, counter: 0, actor: 'board' }) });
  assert.deepEqual(writes, {
    nodes: [{ id: 'wind', deletedAt: '200:0:board' }],
    edges: [
      { from: 'p', to: 'dock', addedAt: '200:0:board' },
      { from: 'p', to: 'wind', removedAt: '200:0:board' },
      { from: 'wind', to: 'dock', removedAt: '200:0:board' },
      { from: 'dead', to: 'wind', removedAt: '200:0:board' },
      { from: 'wind', to: 'dead', removedAt: '200:0:board' },
    ],
    kinds: [],
  });
  lattice.join(writes);
  const fresh = new TreeLattice('sail');
  fresh.join(lattice.toFrame());
  for (const replica of [lattice, fresh]) {
    assert.deepEqual(replica.presentEdges(), [
      { from: 'p', to: 'spare' }, { from: 'dead', to: 'spare' }, { from: 'p', to: 'dock' },
    ]);
    assert.deepEqual(project(replica), [
      { id: 'dock', prerequisites: ['p'] }, { id: 'p', prerequisites: [] }, { id: 'spare', prerequisites: ['p'] },
    ]);
    assert.deepEqual(replica.maskedWork(), [{ id: 'dead', label: 'dead', children: ['spare'] }]);
  }
});

for (const kind of ['DeleteNode', 'BulkDelete']) {
  test(`${kind} masks no ordinary child after reload, but a later peer edge remains recoverable`, () => {
    const lattice = new TreeLattice('sail');
    lattice.join({ nodes: ['p', 'wind', 'dock'].map((id) => ({ id, createdAt: '100:0:seed' })), edges: [
      { from: 'p', to: 'wind', addedAt: '100:0:seed' },
      { from: 'wind', to: 'dock', addedAt: '100:0:seed' },
    ] });
    const gesture = kind === 'DeleteNode' ? { kind, id: 'wind' } : { kind, nodeIds: ['wind'] };
    const writes = materialize(gesture, lattice, { tick: () => ({ ms: 200, counter: 0, actor: 'local' }) });
    lattice.join(writes);
    const reloaded = new TreeLattice('sail');
    reloaded.join(lattice.toFrame());
    for (const replica of [lattice, reloaded]) {
      assert.deepEqual(replica.maskedWork(), []);
      replica.join({ edges: [{ from: 'wind', to: 'dock', addedAt: '300:0:peer' }] });
      assert.deepEqual(replica.maskedWork(), [{ id: 'wind', label: '', children: ['dock'] }]);
    }
  });
}

test('EditNode writes changed registers and prerequisite edges in one stamp', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'wind', label: 'Wind' });
  play({ kind: 'CreateNode', id: 'rig', label: 'Rig' });
  play({ kind: 'CreateNode', id: 'dock', label: 'Dock', parentId: 'wind' });
  const stamp = '2000000000000:0:fixed';
  let ticks = 0;
  const writes = materialize({ kind: 'EditNode', id: 'dock', label: 'Leave', description: 'Practice', color: 'sky',
    addPrerequisites: ['rig'], removePrerequisites: ['wind'] }, lattice,
  { tick: () => { ticks += 1; return { ms: 2000000000000, counter: 0, actor: 'fixed' }; } });
  assert.equal(ticks, 1);
  assert.deepEqual(writes, {
    nodes: [{ id: 'dock', label: 'Leave', labelAt: stamp, color: 'sky', colorAt: stamp, description: 'Practice', descriptionAt: stamp }],
    edges: [{ from: 'rig', to: 'dock', addedAt: stamp }, { from: 'wind', to: 'dock', removedAt: stamp }], kinds: [],
  });
  lattice.join(writes);
  assert.deepEqual(project(lattice), [
    { id: 'dock', prerequisites: ['rig'] }, { id: 'rig', prerequisites: [] }, { id: 'wind', prerequisites: [] },
  ]);
});

test('EditNode supports clearing fields, edge-only edits and a missing target without phantom nodes', () => {
  const { lattice, play } = newTree();
  play({ kind: 'CreateNode', id: 'wind', label: 'Wind' });
  play({ kind: 'CreateNode', id: 'dock', label: 'Dock', description: 'Practice', parentId: 'wind' });
  const clock = { tick: () => ({ ms: 2000000000000, counter: 0, actor: 'fixed' }) };
  const stamp = '2000000000000:0:fixed';
  assert.deepEqual(materialize({ kind: 'EditNode', id: 'dock', description: '', addPrerequisites: [], removePrerequisites: [] }, lattice, clock), {
    nodes: [{ id: 'dock', description: '', descriptionAt: stamp }], edges: [], kinds: [],
  });
  assert.deepEqual(materialize({ kind: 'EditNode', id: 'dock', removePrerequisites: ['wind'] }, lattice, clock), {
    nodes: [], edges: [{ from: 'wind', to: 'dock', removedAt: stamp }], kinds: [],
  });
  assert.deepEqual(materialize({ kind: 'EditNode', id: 'missing', label: 'Missing', addPrerequisites: ['wind'] }, lattice, clock), {
    nodes: [], edges: [], kinds: [],
  });
});

test('SetNodeTree writes the tree a step opens under the gesture’s one stamp, and an empty id opens none', () => {
  const lattice = new TreeLattice('t_0000000000000000', 'My year');
  const clock = new HlcClock('tester');
  lattice.join(materialize({ kind: 'CreateNode', id: 'sail', label: 'Learn to sail' }, lattice, clock));

  const attached = materialize({ kind: 'SetNodeTree', id: 'sail', opens: 't_1111111111111111' }, lattice, clock);
  assert.deepStrictEqual(attached, { nodes: [{ id: 'sail', opens: 't_1111111111111111', opensAt: attached.nodes[0].opensAt }], edges: [], kinds: [] });
  assert.match(attached.nodes[0].opensAt, /^\d+:\d+:tester$/);
  lattice.join(attached);
  assert.equal(lattice.toTreeData().nodes[0].opens, 't_1111111111111111');

  const detached = materialize({ kind: 'SetNodeTree', id: 'sail', opens: '' }, lattice, clock);
  assert.deepStrictEqual(detached, { nodes: [{ id: 'sail', opens: '', opensAt: detached.nodes[0].opensAt }], edges: [], kinds: [] });
  lattice.join(detached);
  assert.equal(lattice.toTreeData().nodes[0].opens, undefined);
});

test('SetNodeTree writes nothing for the tree a step opens already, for none where it opens none, or for a step the tree does not hold', () => {
  const lattice = new TreeLattice('t_0000000000000000', 'My year');
  const clock = new HlcClock('tester');
  const nothing = { nodes: [], edges: [], kinds: [] };
  lattice.join(materialize({ kind: 'CreateNode', id: 'sail', label: 'Learn to sail' }, lattice, clock));

  assert.deepStrictEqual(materialize({ kind: 'SetNodeTree', id: 'sail', opens: '' }, lattice, clock), nothing);
  assert.deepStrictEqual(materialize({ kind: 'SetNodeTree', id: 'gone', opens: 't_1111111111111111' }, lattice, clock), nothing);
  lattice.join(materialize({ kind: 'SetNodeTree', id: 'sail', opens: 't_1111111111111111' }, lattice, clock));
  assert.deepStrictEqual(materialize({ kind: 'SetNodeTree', id: 'sail', opens: 't_1111111111111111' }, lattice, clock), nothing);
  lattice.join(materialize({ kind: 'DeleteNode', id: 'sail' }, lattice, clock));
  assert.deepStrictEqual(materialize({ kind: 'SetNodeTree', id: 'sail', opens: 't_2222222222222222' }, lattice, clock), nothing);
});

test('RecolorKind repaints the deleted nodes that held the kind\'s hue, they stay deleted, and one brought back is under the kind', () => {
  const { lattice, play } = newTree();
  play({ kind: 'AddKind', id: 'k', hue: 'sky' });
  play({ kind: 'AddKind', id: 'j', hue: 'gold' });
  play({ kind: 'CreateNode', id: 'a', label: 'A', color: 'sky' });
  play({ kind: 'CreateNode', id: 'b', label: 'B', color: 'sky' });
  play({ kind: 'CreateNode', id: 'c', label: 'C', color: 'gold' });
  play({ kind: 'BulkDelete', nodeIds: ['b', 'c'], edges: [] });
  lattice.join({ nodes: [{ id: 'ghost', color: 'sky', colorAt: '5:0:peer' }] });
  const clock = new HlcClock('tester');
  clock.observe({ ms: Date.now() + 1000, counter: 0, actor: 'tester' });

  const writes = materialize({ kind: 'RecolorKind', id: 'k', hue: 'plum' }, lattice, clock);
  const stamp = writes.kinds[0].hueAt;
  assert.deepEqual(writes, {
    nodes: [{ id: 'a', color: 'plum', colorAt: stamp }, { id: 'b', color: 'plum', colorAt: stamp }],
    edges: [],
    kinds: [{ id: 'k', hue: 'plum', hueAt: stamp }],
  });
  lattice.join(writes);
  assert.deepEqual(lattice.toTreeData().nodes.map(({ id, color }) => ({ id, color })), [{ id: 'a', color: 'plum' }]);
  assert.deepEqual(['b', 'c', 'ghost'].map((id) => lattice.nodes.get(id).color.v), ['plum', 'gold', 'sky']);

  lattice.join({ nodes: [{ id: 'b', createdAt: `${Date.now() + 5000}:0:srv` }] });
  assert.deepEqual(lattice.toTreeData().nodes.map(({ id, color }) => ({ id, color })).sort((x, y) => (x.id < y.id ? -1 : 1)),
    [{ id: 'a', color: 'plum' }, { id: 'b', color: 'plum' }]);
});
