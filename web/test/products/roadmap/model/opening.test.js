import test from 'node:test';
import assert from 'node:assert/strict';

import { Opening, Openings, TreePlace } from '../../../../src/products/roadmap/model/Opening.js';

const facts = (opening) => ({ ...opening, dangling: opening.dangling, leads: opening.leads, face: opening.face, gauge: opening.gauge });

test('an opening is built from each shape the server answers', () => {
  const read = {
    open: Opening.fromWire({ treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false }),
    complete: Opening.fromWire({ treeId: 't_read', title: 'Reading list', state: 'complete', done: 12, total: 12, loop: false }),
    loop: Opening.fromWire({ treeId: 't_loop', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: true }),
    empty: Opening.fromWire({ treeId: 't_book', title: 'Book draft', state: 'open', done: 0, total: 0, loop: false }),
    missing: Opening.fromWire({ treeId: 't_bike', missing: true }),
  };

  assert.deepEqual(Object.fromEntries(Object.entries(read).map(([name, opening]) => [name, facts(opening)])), {
    open: { treeId: 't_sail', read: true, valid: true, complete: false, title: 'Learn to sail', done: 3, total: 8, loop: false, owned: false, own: false, provisional: false, home: null, namesake: false, dangling: false, leads: true, face: 'open', gauge: 3 / 8 },
    complete: { treeId: 't_read', read: true, valid: true, complete: true, title: 'Reading list', done: 12, total: 12, loop: false, owned: false, own: false, provisional: false, home: null, namesake: false, dangling: false, leads: true, face: 'complete', gauge: 1 },
    loop: { treeId: 't_loop', read: true, valid: true, complete: false, title: 'Learn to sail', done: 3, total: 8, loop: true, owned: false, own: false, provisional: false, home: null, namesake: false, dangling: false, leads: true, face: 'loop', gauge: 3 / 8 },
    empty: { treeId: 't_book', read: true, valid: true, complete: false, title: 'Book draft', done: 0, total: 0, loop: false, owned: false, own: false, provisional: false, home: null, namesake: false, dangling: false, leads: true, face: 'empty', gauge: 0 },
    missing: { treeId: 't_bike', read: true, valid: false, complete: false, title: '', done: 0, total: 0, loop: false, owned: false, own: false, provisional: false, home: null, namesake: false, dangling: true, leads: false, face: 'missing', gauge: null },
  });
});

test('a pointer with no facts read is unread: it names its tree and claims nothing else', () => {
  assert.deepEqual(facts(Opening.unread('t_sail')), {
    treeId: 't_sail', read: false, valid: false, complete: false, title: '', done: 0, total: 0, loop: false, owned: false, own: false, provisional: false, home: null, namesake: false, dangling: false, leads: true, face: 'unread', gauge: null,
  });
});

test('the tree is named beside the step only where its title says more, and a subtree with its home where another tree shares its name', () => {
  const opening = Opening.fromWire({ treeId: 't_coast', title: 'Coast trip', state: 'open', done: 0, total: 5, loop: false });
  const subtree = (namesake) => new Opening({ treeId: 't_sail', read: true, valid: true, title: 'Learn to sail', done: 3, total: 8, home: 'My year', namesake });

  assert.deepEqual([
    opening.leadBeside({ label: 'Sail the coast' }),
    opening.leadBeside({ label: 'Coast trip' }),
    Opening.unread('t_coast').leadBeside({ label: 'Sail the coast' }),
    subtree(false).leadBeside({ label: 'Learn to sail' }),
    subtree(true).leadBeside({ label: 'Learn to sail' }),
    subtree(true).leadBeside({ label: 'Charter a boat' }),
  ], [
    { lead: 'Coast trip', home: null },
    { lead: null, home: null },
    { lead: null, home: null },
    { lead: null, home: null },
    { lead: 'Learn to sail', home: 'My year' },
    { lead: 'Learn to sail', home: 'My year' },
  ]);
});

test('once the projection holds what the server holds, it takes its openings by the pointer each step holds now', () => {
  const openings = Openings.fromWire({
    sail: { treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false },
    read: { treeId: 't_old', title: 'Old list', state: 'complete', done: 2, total: 2, loop: false },
    gone: { treeId: 't_gone', missing: true },
  });
  const projection = { id: 't_year', title: 'My year', nodes: [
    { id: 'plan', label: 'Plan the year', prerequisites: [] },
    { id: 'sail', label: 'Learn to sail', prerequisites: ['plan'], opens: 't_sail' },
    { id: 'read', label: 'Read more', prerequisites: ['plan'], opens: 't_new' },
    { id: 'gone', label: 'Fix the bike', prerequisites: ['plan'] },
    { id: 'late', label: 'Write the book', prerequisites: ['plan'], opens: 't_book' },
  ] };

  assert.deepEqual(openings.onto(projection, { joined: true }), { id: 't_year', title: 'My year', nodes: [
    { id: 'plan', label: 'Plan the year', prerequisites: [] },
    { id: 'sail', label: 'Learn to sail', prerequisites: ['plan'], opens: 't_sail', opening: openings.byStep.get('sail') },
    { id: 'read', label: 'Read more', prerequisites: ['plan'], opens: 't_new', opening: Opening.unread('t_new') },
    { id: 'gone', label: 'Fix the bike', prerequisites: ['plan'] },
    { id: 'late', label: 'Write the book', prerequisites: ['plan'], opens: 't_book', opening: Opening.unread('t_book') },
  ] });
});

test('an answer with no openings leaves a reader’s projection as it came', () => {
  const projection = { id: 't_year', title: 'My year', nodes: [{ id: 'sail', label: 'Learn to sail', prerequisites: [] }] };

  assert.deepEqual(Openings.fromWire(undefined).onto(projection, { joined: true }), projection);
  assert.deepEqual(Openings.fromWire(undefined).onto(projection, { joined: false }), projection);
});

test('until the session joins the server, the load’s word stands over the device’s older copy: a step it named opens that tree, one it did not opens none', () => {
  const openings = Openings.fromWire({
    sail: { treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false },
    read: { treeId: 't_new', title: 'Reading list', state: 'complete', done: 2, total: 2, loop: false },
  });
  const stored = { id: 't_year', title: 'My year', nodes: [
    { id: 'sail', label: 'Learn to sail', prerequisites: [] },
    { id: 'read', label: 'Read more', prerequisites: [], opens: 't_old' },
    { id: 'bike', label: 'Fix the bike', prerequisites: [], opens: 't_detached' },
  ] };

  assert.deepEqual(openings.onto(stored, { joined: false }).nodes, [
    { id: 'sail', label: 'Learn to sail', prerequisites: [], opening: openings.byStep.get('sail') },
    { id: 'read', label: 'Read more', prerequisites: [], opens: 't_old', opening: openings.byStep.get('read') },
    { id: 'bike', label: 'Fix the bike', prerequisites: [], opens: 't_detached' },
  ]);
  assert.deepEqual(openings.onto(stored, { joined: true }).nodes, [
    { id: 'sail', label: 'Learn to sail', prerequisites: [] },
    { id: 'read', label: 'Read more', prerequisites: [], opens: 't_old', opening: Opening.unread('t_old') },
    { id: 'bike', label: 'Fix the bike', prerequisites: [], opens: 't_detached', opening: Opening.unread('t_detached') },
  ]);
});

test('a load that read nothing of the trees leaves every pointer the device holds unread, joined or not', () => {
  const stored = { id: 't_year', title: 'My year', nodes: [
    { id: 'plan', label: 'Plan the year', prerequisites: [] },
    { id: 'sail', label: 'Learn to sail', prerequisites: ['plan'], opens: 't_sail' },
  ] };
  const stood = [
    { id: 'plan', label: 'Plan the year', prerequisites: [] },
    { id: 'sail', label: 'Learn to sail', prerequisites: ['plan'], opens: 't_sail', opening: Opening.unread('t_sail') },
  ];

  assert.deepEqual(new Openings().onto(stored, { joined: false }).nodes, stood);
  assert.deepEqual(new Openings().onto(stored, { joined: true }).nodes, stood);
});

test('a roadmap says what it knows of the trees its steps open in one word', () => {
  const read = Opening.fromWire({ treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false });
  const missing = Opening.fromWire({ treeId: 't_gone', missing: true });

  assert.equal(Openings.known([{ id: 'plan' }]), 'none');
  assert.equal(Openings.known([{ id: 'plan' }, { id: 'sail', opening: read }, { id: 'bike', opening: missing }]), 'read');
  assert.equal(Openings.known([{ id: 'sail', opening: read }, { id: 'late', opening: Opening.unread('t_book') }]), 'unread');
});

test('a step that opens the tree it stands in keeps its opening and has no door: found trees lead, a tree not found does not', () => {
  const openings = Openings.fromWire({
    again: { treeId: 't_year', title: 'My year', state: 'open', done: 1, total: 3, loop: true },
    sail: { treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false },
    bike: { treeId: 't_gone', missing: true },
  });
  const projection = { id: 't_year', title: 'My year', nodes: [
    { id: 'again', label: 'Do it all again', prerequisites: [], opens: 't_year' },
    { id: 'sail', label: 'Learn to sail', prerequisites: [], opens: 't_sail' },
    { id: 'bike', label: 'Fix the bike', prerequisites: [], opens: 't_gone' },
  ] };

  const stood = (joined) => openings.onto(projection, { joined }).nodes.map(({ id, opening }) => ({ id, face: opening.face, own: opening.own, leads: opening.leads }));
  const expected = [
    { id: 'again', face: 'loop', own: true, leads: false },
    { id: 'sail', face: 'open', own: false, leads: true },
    { id: 'bike', face: 'missing', own: false, leads: false },
  ];
  assert.deepEqual(stood(false), expected);
  assert.deepEqual(stood(true), expected);
  assert.deepEqual(new Openings().onto(projection, { joined: true }).nodes.map(({ opening }) => [opening.face, opening.leads]), [['unread', false], ['unread', true], ['unread', true]]);
});

test('before the session joins, a pointer this device wrote and the server has not confirmed stands over the load, attached or detached', () => {
  const load = Openings.fromWire({ read: { treeId: 't_reading', title: 'Reading list', state: 'complete', done: 12, total: 12 } });
  const lattice = { id: 't_year', title: 'My year', nodes: [
    { id: 'run', label: 'Run a 10K', prerequisites: [], opens: 't_coast' },
    { id: 'read', label: 'Read more', prerequisites: [] },
    { id: 'bike', label: 'Fix the bike', prerequisites: [], opens: 't_older' },
  ] };
  const shown = (own) => load.onto(lattice, { joined: false, own: new Set(own) }).nodes
    .map((step) => ({ id: step.id, opens: step.opens ?? '', opening: step.opening?.treeId ?? null }));

  assert.deepEqual(shown(['run', 'read']), [
    { id: 'run', opens: 't_coast', opening: 't_coast' },
    { id: 'read', opens: '', opening: null },
    { id: 'bike', opens: 't_older', opening: null },
  ]);
  assert.deepEqual(shown([]), [
    { id: 'run', opens: 't_coast', opening: null },
    { id: 'read', opens: '', opening: 't_reading' },
    { id: 'bike', opens: 't_older', opening: null },
  ], 'with nothing of its own unconfirmed, the load’s word stands as before');
});

test('a tree chosen here stands at once with what the picker knew of it, until the server’s facts for that pointer are read', () => {
  const lattice = { id: 't_year', title: 'My year', nodes: [
    { id: 'run', label: 'Run a 10K', prerequisites: [], opens: 't_coast' },
    { id: 'read', label: 'Read more', prerequisites: [], opens: 't_reading' },
  ] };
  const known = new Map([
    ['run>t_coast', Opening.chosen({ id: 't_coast', title: 'Coast trip', done: 0, total: 5 })],
    ['read>t_reading', Opening.chosen({ id: 't_reading', title: 'Reading list', done: 12, total: 12 })],
  ]);
  const read = Openings.fromWire({ read: { treeId: 't_reading', title: 'Reading list', state: 'complete', done: 12, total: 13, loop: false } });

  const stood = read.onto(lattice, { joined: true, known }).nodes.map(({ id, opening }) => ({ id, face: opening.face, provisional: opening.provisional, done: opening.done, total: opening.total }));
  assert.deepEqual(stood, [
    { id: 'run', face: 'open', provisional: true, done: 0, total: 5 },
    { id: 'read', face: 'complete', provisional: false, done: 12, total: 13 },
  ]);
  assert.deepEqual(new Openings().onto(lattice, { joined: true, known: new Map() }).nodes.map(({ opening }) => opening.face), ['unread', 'unread']);
});

test('what the picker knew of a tree: complete once every one of its steps is, and a tree with no steps is not', () => {
  assert.deepEqual([{ done: 12, total: 12 }, { done: 3, total: 8 }, { done: 0, total: 0 }]
    .map(({ done, total }) => Opening.chosen({ id: 't_x', title: 'X', done, total }))
    .map((opening) => ({ face: opening.face, read: opening.read, valid: opening.valid, provisional: opening.provisional, leads: opening.leads })), [
    { face: 'complete', read: true, valid: true, provisional: true, leads: true },
    { face: 'open', read: true, valid: true, provisional: true, leads: true },
    { face: 'empty', read: true, valid: true, provisional: true, leads: true },
  ]);
  assert.equal(Opening.fromWire({ treeId: 't_x', title: 'X', state: 'open', done: 1, total: 2 }).provisional, false);
});

test('the subtree a step owns is read from the node that owns it: how far it is, or nothing but its id where it was not followed', () => {
  const read = {
    open: Opening.owned({ id: 't_sail', done: 3, total: 8, state: 'open' }),
    complete: Opening.owned({ id: 't_rig', done: 1, total: 1, state: 'complete' }),
    empty: Opening.owned({ id: 't_wind', done: 0, total: 0, state: 'open' }),
    unread: Opening.owned({ id: 't_hoist' }),
  };

  assert.deepEqual(Object.fromEntries(Object.entries(read).map(([name, opening]) => [name, facts(opening)])), {
    open: { treeId: 't_sail', read: true, owned: true, own: false, provisional: false, valid: true, complete: false, title: '', done: 3, total: 8, loop: false, home: null, namesake: false, dangling: false, leads: true, face: 'open', gauge: 3 / 8 },
    complete: { treeId: 't_rig', read: true, owned: true, own: false, provisional: false, valid: true, complete: true, title: '', done: 1, total: 1, loop: false, home: null, namesake: false, dangling: false, leads: true, face: 'complete', gauge: 1 },
    empty: { treeId: 't_wind', read: true, owned: true, own: false, provisional: false, valid: true, complete: false, title: '', done: 0, total: 0, loop: false, home: null, namesake: false, dangling: false, leads: true, face: 'empty', gauge: 0 },
    unread: { treeId: 't_hoist', read: false, owned: true, own: false, provisional: false, valid: false, complete: false, title: '', done: 0, total: 0, loop: false, home: null, namesake: false, dangling: false, leads: true, face: 'unread', gauge: null },
  });
  assert.deepEqual(read.open.leadBeside({ label: 'Learn to sail' }), { lead: null, home: null });
});

test('a step that owns a subtree opens it whatever its pointer holds, and a reader’s room stands the subtrees and no pointer', () => {
  const openings = Openings.fromWire(
    { sail: { treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false },
      read: { treeId: 't_reading', title: 'Reading list', state: 'complete', done: 2, total: 2, loop: false } },
    [{ id: 'sail', subtree: { id: 't_sail', done: 3, total: 8, state: 'open' } }, { id: 'read' }, { id: 'coast', subtree: { id: 't_coast' } }],
  );
  const projection = { id: 't_year', title: 'My year', nodes: [
    { id: 'sail', label: 'Learn to sail', prerequisites: [], opens: 't_old' },
    { id: 'read', label: 'Read more', prerequisites: [], opens: 't_reading' },
    { id: 'coast', label: 'Sail the coast', prerequisites: ['sail'] },
  ] };
  const stood = (shown, joined) => shown.onto(projection, { joined }).nodes.map(({ id, opening }) => [id, opening && { treeId: opening.treeId, owned: opening.owned, face: opening.face }]);

  const owner = [
    ['sail', { treeId: 't_sail', owned: true, face: 'open' }],
    ['read', { treeId: 't_reading', owned: false, face: 'complete' }],
    ['coast', { treeId: 't_coast', owned: true, face: 'unread' }],
  ];
  assert.deepEqual(stood(openings, false), owner);
  assert.deepEqual(stood(openings, true), owner);
  const reader = [['sail', owner[0][1]], ['read', undefined], ['coast', owner[2][1]]];
  assert.deepEqual(stood(openings.subtreesAlone(), false), reader);
  assert.deepEqual(stood(openings.subtreesAlone(), true), reader);
});

test('a subtree the session is told of after the load stands on its step: a new one empty, any other the load did not read unread', () => {
  const openings = Openings.fromWire({}, [{ id: 'sail', subtree: { id: 't_sail', done: 3, total: 8, state: 'open' } }]);
  const projection = { id: 't_year', title: 'My year', nodes: [
    { id: 'sail', label: 'Learn to sail', prerequisites: [] },
    { id: 'wind', label: 'Read the wind', prerequisites: [] },
    { id: 'knot', label: 'Tie a bowline', prerequisites: [] },
  ] };
  const subtrees = new Map([
    ['sail', { id: 't_sail', depth: 1, fresh: false }],
    ['wind', { id: 't_wind', depth: 1, fresh: true }],
    ['knot', { id: 't_knot', depth: 1, fresh: false }],
  ]);

  assert.deepEqual(openings.onto(projection, { joined: true, subtrees }).nodes.map(({ id, opening }) => [id, opening]), [
    ['sail', openings.owned.get('sail')],
    ['wind', Opening.owned({ id: 't_wind', done: 0, total: 0, state: 'open' })],
    ['knot', Opening.owned({ id: 't_knot' })],
  ]);
});

test('a tree read says where the tree sits: a root has no way up, a subtree its parent, the step there that owns it and the parent’s name', () => {
  const root = TreePlace.fromWire({ root: 't_year', parent: null, path: [], depth: 0 });
  const grandchild = TreePlace.fromWire({
    root: 't_year', parent: { tree: 't_sail', step: 'rig' }, depth: 2,
    path: [{ tree: 't_year', step: 'sail', title: 'My year' }, { tree: 't_sail', step: 'rig', title: 'Learn to sail' }],
  });

  assert.deepEqual({ subtree: root.subtree, up: root.up }, { subtree: false, up: null });
  assert.deepEqual({ subtree: grandchild.subtree, up: grandchild.up, depth: grandchild.depth }, {
    subtree: true, up: { treeId: 't_sail', stepId: 'rig', title: 'Learn to sail' }, depth: 2,
  });
  assert.deepEqual([
    {},
    { root: 't_year', parent: null, path: [{ tree: 't_year', step: 'sail', title: 'My year' }], depth: 0 },
    { root: 't_year', parent: { tree: 't_sail', step: 'rig' }, path: [], depth: 1 },
    { root: 't_year', parent: { tree: 't_sail' }, path: [{ tree: 't_year', step: 'sail', title: 'My year' }], depth: 1 },
    { root: 't_year', parent: null, path: [], depth: '0' },
  ].map((answer) => TreePlace.fromWire(answer)), [null, null, null, null, null]);
});
