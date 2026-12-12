import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

import { TreeChoices, pastedTreeId } from '../../../../src/products/roadmap/step/TreeChoices.js';

const YEAR = 't_9ea7000000000001';
const SAIL = 't_5a11000000000002';
const RIG = 't_7166000000000003';
const COAST = 't_c0a5000000000004';
const HOLIDAYS = 't_401d000000000005';
const WORK = 't_3a2b000000000006';
const BUDGET = 't_b0d9000000000007';
const READ = 't_7ead000000000008';
const REEF = 't_7eef000000000009';
// The person's roadmaps as `account.openable` lists them for a step of one of them: each root, then the subtrees under
// it depth first; `loops` names the trees a pointer from that step would close a loop with.
const rows = (loops = [HOLIDAYS]) => [
  { id: YEAR, title: 'My year', parent: null, depth: 0, done: 1, total: 4 },
  { id: SAIL, title: 'Learn to sail', parent: { tree: YEAR, step: 's_sail' }, depth: 1, done: 3, total: 8 },
  { id: RIG, title: 'Rig the boat', parent: { tree: SAIL, step: 's_rig' }, depth: 2, done: 2, total: 5 },
  { id: COAST, title: 'Plan a coast trip', parent: { tree: YEAR, step: 's_coast' }, depth: 1, done: 0, total: 0 },
  { id: HOLIDAYS, title: 'Holidays', parent: null, depth: 0, done: 0, total: 3 },
  { id: WORK, title: 'Work', parent: null, depth: 0, done: 1, total: 5 },
  { id: BUDGET, title: 'Sail training budget', parent: { tree: WORK, step: 's_budget' }, depth: 1, done: 1, total: 3 },
  { id: READ, title: 'Reading list', parent: null, depth: 0, done: 12, total: 12 },
].map((row) => ({ ...row, loops: loops.includes(row.id) }));
const facts = (choices) => ({
  shown: choices.shown.map((row) => row.id), chosen: choices.chosen, attachable: choices.attachable, count: choices.count,
  searched: choices.searched, address: choices.address, unresolved: choices.unresolved, failed: choices.failed,
  blocked: choices.blocked?.id ?? null, outcome: choices.outcome,
});
const quiet = { searched: false, address: null, unresolved: false, failed: false, blocked: null, outcome: null };
const TOP = [YEAR, HOLIDAYS, WORK, READ];

const ORIGIN = 'https://windmill.works';

test('pastedTreeId — this app’s share and app addresses name their roadmap, with or without the scheme, a step or the space around them, and so does a bare tree id', () => {
  assert.deepEqual([
    'https://windmill.works/t/t_0123456789abcdef',
    'https://windmill.works/#/app/t_0123456789abcdef',
    'https://windmill.works/#/app/t_0123456789abcdef?step=rig',
    'https://windmill.works/t/t_0123456789abcdef#?step=rig',
    'windmill.works/t/t_0123456789abcdef',
    '  https://windmill.works/t/t_0123456789abcdef\n',
    't_0123456789abcdef',
    ' t_fedcba9876543210 ',
  ].map((text) => pastedTreeId(text, ORIGIN)), Array.from({ length: 8 }, (_, index) => (index === 7 ? 't_fedcba9876543210' : 't_0123456789abcdef')));
  assert.equal(pastedTreeId('http://localhost:5198/t/t_0123456789abcdef', 'http://localhost:5198'), 't_0123456789abcdef');
});

test('pastedTreeId names the roadmap of every address the backend builds for a roadmap or a step (packages/api-contract/roadmap-addresses.json)', () => {
  const { cases } = JSON.parse(readFileSync(new URL('../../../../../packages/api-contract/roadmap-addresses.json', import.meta.url), 'utf8'));
  assert.deepEqual(
    cases.map((one) => `${one.address} ${pastedTreeId(`${ORIGIN}${one.address}`, ORIGIN)}`),
    cases.map((one) => `${one.address} ${one.treeId}`),
  );
});

test('pastedTreeId — another site’s address, a path that only looks like one, an id of another form and an address still being typed name none', () => {
  assert.deepEqual([
    'https://example.com/t/my-secret-plan',
    'https://example.com/t/t_0123456789abcdef',
    'notes/t/dentist',
    'http://windmill.works/t/t_0123456789abcdef',
    'https://windmill.works.example.com/t/t_0123456789abcdef',
    'https://windmill.works/t/reefing-course',
    'https://windmill.works/t/t_0123456789ABCDEF',
    'https://windmill.works/t/t_0123456789abcde',
    'https://windmill.works/t/t_0123456789abcdef0',
    'https://windmill.works/#/app/new',
    '#/app/t_0123456789abcdef',
    'https://windmill.works/#/t/t_0123456789abcdef',
    'Learn to sail',
    't_0123',
    '',
    'see https://windmill.works/t/t_0123456789abcdef',
  ].map((text) => pastedTreeId(text, ORIGIN)), Array.from({ length: 16 }, () => null));
});

test('typing an address one key at a time names a roadmap only once it is whole', () => {
  const typed = 'windmill.works/t/t_1b9df66035a7c047';
  const named = new Set();
  let choices = new TreeChoices({ rows: [], origin: ORIGIN });
  for (let i = 1; i <= typed.length; i += 1) {
    choices = choices.search(typed.slice(0, i));
    if (choices.address) named.add(choices.address);
  }
  assert.deepEqual([...named], ['t_1b9df66035a7c047']);
  assert.deepEqual(new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).search('https://example.com/t/my-secret-plan').shown, [], 'text that is no address only filters');
});

test('the person’s trees open at the top level: each subtree folded under its tree, the tree the step stands in dimmed, and Attach waits for a choice', () => {
  const choices = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN });

  assert.deepEqual({ ...facts(choices), trees: choices.trees, others: choices.others, chosenRow: choices.chosenRow,
    loops: choices.rows.map((row) => choices.loop(row)), holds: choices.rows.map((row) => choices.holds(row)) }, {
    ...quiet, shown: TOP, chosen: '', attachable: false, count: 4, trees: 4, others: true, chosenRow: null,
    loops: [null, null, null, null, 'self', null, null, null], holds: [true, true, false, false, false, true, false, false] });
  assert.deepEqual(facts(choices.choose(READ)), { ...quiet, shown: TOP, chosen: READ, attachable: true, count: 4 });
  assert.equal(choices.choose(HOLIDAYS), choices, 'the tree the step stands in takes no choice');
  assert.equal(choices.choose('t_0000000000000000').chosen, '', 'a roadmap that is not a row is no choice');
  assert.equal(new TreeChoices({ rows: rows().filter((row) => row.id === HOLIDAYS), from: HOLIDAYS, origin: ORIGIN }).others, false,
    'the tree the step stands in alone is no other tree');
});

test('a chevron opens one level and closes it again, and Attach acts only while the chosen row is on screen', () => {
  const choices = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN });
  const year = choices.toggle(YEAR);
  const sail = year.toggle(SAIL);

  assert.deepEqual([year, sail, sail.toggle(YEAR), sail.toggle(YEAR).toggle(YEAR)].map((each) => each.shown.map((row) => row.id)), [
    [YEAR, SAIL, COAST, HOLIDAYS, WORK, READ],
    [YEAR, SAIL, RIG, COAST, HOLIDAYS, WORK, READ],
    TOP,
    [YEAR, SAIL, RIG, COAST, HOLIDAYS, WORK, READ],
  ], 'a tree closed keeps the subtrees under it as they were');
  assert.deepEqual([sail.choose(RIG), sail.choose(RIG).toggle(SAIL), sail.choose(COAST).toggle(YEAR)].map((each) => [each.chosen, each.attachable]),
    [[RIG, true], [RIG, false], [COAST, false]]);
});

test('Change tree: the tree the step opens arrives chosen with the trees above it open, and Attach waits for a different one', () => {
  const choices = new TreeChoices({ rows: rows(), from: HOLIDAYS, standing: RIG, origin: ORIGIN });

  assert.deepEqual(facts(choices), { ...quiet, shown: [YEAR, SAIL, RIG, COAST, HOLIDAYS, WORK, READ], chosen: RIG, attachable: false, count: 7 });
  assert.deepEqual([choices.choose(COAST), choices.choose(COAST).choose(RIG)].map((each) => [each.chosen, each.attachable]), [[COAST, true], [RIG, false]]);
  const gone = new TreeChoices({ rows: rows(), from: HOLIDAYS, standing: 't_0000000000000000', origin: ORIGIN });
  assert.deepEqual({ chosen: gone.chosen, attachable: gone.attachable, shown: gone.shown.length }, { chosen: '', attachable: false, shown: 4 });
});

test('Find a tree matches titles at every depth and shows each match under the trees above it, open, its own subtrees folded', () => {
  const choices = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).choose(READ);
  const sail = choices.search('  SAIL ');

  assert.deepEqual(facts(sail), { ...quiet, searched: true, shown: [YEAR, SAIL, WORK, BUDGET], chosen: READ, attachable: false, count: 2 });
  assert.deepEqual(sail.toggle(SAIL).shown.map((row) => row.id), [YEAR, SAIL, RIG, WORK, BUDGET], 'a match opens to its subtrees');
  assert.deepEqual(facts(choices.search('rig')), { ...quiet, searched: true, shown: [YEAR, SAIL, RIG], chosen: READ, attachable: false, count: 1 });
  assert.deepEqual(facts(choices.search('i')), { ...quiet, searched: true, shown: [YEAR, SAIL, RIG, COAST, HOLIDAYS, WORK, BUDGET, READ],
    chosen: READ, attachable: true, count: 6 });
  assert.deepEqual(facts(choices.search('bike')), { ...quiet, searched: true, shown: [], chosen: READ, attachable: false, count: 0 });
  assert.deepEqual(facts(choices.search('sail').search('')), { ...quiet, shown: TOP, chosen: READ, attachable: true, count: 4 }, 'a search over closes the list again');
});

test('a step in a subtree: every tree it is reached from is dimmed with how, takes no choice and keeps its subtrees choosable', () => {
  const choices = new TreeChoices({ rows: rows([YEAR, SAIL, HOLIDAYS, WORK]), from: SAIL, origin: ORIGIN });
  const open = choices.toggle(YEAR).toggle(SAIL);

  assert.deepEqual(choices.rows.map((row) => [row.title, choices.loop(row)]), [
    ['My year', 'holds'], ['Learn to sail', 'self'], ['Rig the boat', null], ['Plan a coast trip', null],
    ['Holidays', 'opens'], ['Work', 'opens'], ['Sail training budget', null], ['Reading list', null],
  ]);
  assert.deepEqual([YEAR, SAIL, WORK].map((id) => open.choose(id).chosen), ['', '', '']);
  assert.deepEqual([RIG, COAST, BUDGET].map((id) => [open.toggle(WORK).choose(id).chosen, open.toggle(WORK).choose(id).attachable]),
    [[RIG, true], [COAST, true], [BUDGET, true]]);
  const standing = new TreeChoices({ rows: rows([YEAR, SAIL]), from: SAIL, standing: YEAR, origin: ORIGIN });
  assert.equal(standing.attachable, false, 'a tree that would close a loop is never attached, though the step opens it now');
});

test('a pasted address of one of the person’s own roadmaps, a subtree included, selects its row under its trees, with no read', () => {
  const choices = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN });

  assert.deepEqual(facts(choices.search(`https://windmill.works/#/app/${READ}`)), { shown: [READ], chosen: READ, attachable: true, count: 1, searched: true,
    address: READ, unresolved: false, failed: false, blocked: null, outcome: 'own' });
  assert.deepEqual(facts(choices.search(`windmill.works/t/${RIG}`)), { shown: [YEAR, SAIL, RIG], chosen: RIG, attachable: true, count: 1, searched: true,
    address: RIG, unresolved: false, failed: false, blocked: null, outcome: 'own' });
  assert.deepEqual(facts(choices.search(READ).search('')), { ...quiet, shown: TOP, chosen: READ, attachable: true, count: 4 });
});

test('a pasted address of the person’s own roadmap that would close a loop chooses nothing: its row shows dimmed under its trees, open, and the choice before stands', () => {
  const choices = new TreeChoices({ rows: rows([YEAR, SAIL, HOLIDAYS, BUDGET]), from: SAIL, origin: ORIGIN }).choose(READ);
  const pasted = (id) => {
    const found = choices.search(`https://windmill.works/t/${id}`);
    return { ...facts(found), open: [...found.open], loop: found.loop(found.byId.get(id)) };
  };

  assert.deepEqual([pasted(YEAR), pasted(SAIL), pasted(BUDGET)], [
    { shown: [YEAR], chosen: READ, attachable: false, count: 1, searched: true, address: YEAR, unresolved: false, failed: false, blocked: null, outcome: 'own', open: [], loop: 'holds' },
    { shown: [YEAR, SAIL], chosen: READ, attachable: false, count: 1, searched: true, address: SAIL, unresolved: false, failed: false, blocked: null, outcome: 'own', open: [YEAR], loop: 'self' },
    { shown: [WORK, BUDGET], chosen: READ, attachable: false, count: 1, searched: true, address: BUDGET, unresolved: false, failed: false, blocked: null, outcome: 'own', open: [WORK], loop: 'opens' },
  ]);
  assert.deepEqual(facts(choices.search(BUDGET).search('')), { ...quiet, shown: TOP, chosen: READ, attachable: true, count: 4 });
  assert.equal(new TreeChoices({ rows: rows([YEAR, SAIL]), from: SAIL, origin: ORIGIN }).search(YEAR).chosen, '');
});

test('a row the person presses under a pasted address of their own is the choice, not the address’s', () => {
  const pasted = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).search(`windmill.works/t/${YEAR}`);
  const pressed = pasted.toggle(YEAR).choose(SAIL);

  assert.deepEqual({ before: pasted.chosen, after: facts(pressed) }, { before: YEAR, after: { shown: [YEAR, SAIL, COAST], chosen: SAIL, attachable: true, count: 1,
    searched: true, address: YEAR, unresolved: false, failed: false, blocked: null, outcome: 'own' } });
});

test('a pasted address of a roadmap the person can only read waits for its read, then is the one blocked row, with nothing to attach', () => {
  const pasted = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).choose(WORK).search(`windmill.works/t/${REEF}`);
  assert.deepEqual(facts(pasted), { shown: [], chosen: WORK, attachable: false, count: 0, searched: true,
    address: REEF, unresolved: true, failed: false, blocked: null, outcome: null });

  const card = { id: REEF, title: 'Reefing course', author: null, steps: 4, mine: false };
  const read = pasted.resolved({ id: REEF, card });
  assert.deepEqual(facts(read), { shown: [], chosen: WORK, attachable: false, count: 1, searched: true,
    address: REEF, unresolved: false, failed: false, blocked: REEF, outcome: 'readable' });
  assert.equal(read.blocked, card);
});

test('a pasted address that names no roadmap the person can read says so; one whose read failed keeps the reason, and neither arms Attach', () => {
  const pasted = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).choose(WORK).search('t_0000000000000009');

  assert.deepEqual(facts(pasted.resolved({ id: 't_0000000000000009', card: null })), { shown: [], chosen: WORK, attachable: false, count: 0, searched: true,
    address: 't_0000000000000009', unresolved: false, failed: false, blocked: null, outcome: 'unreadable' });
  const failed = pasted.resolved({ id: 't_0000000000000009', failed: true, reason: 'server' });
  assert.deepEqual(facts(failed), { shown: [], chosen: WORK, attachable: false, count: 0, searched: true,
    address: 't_0000000000000009', unresolved: false, failed: true, blocked: null, outcome: null });
  assert.equal(failed.pasted.reason, 'server');
  assert.deepEqual(facts(failed.search('')), { ...quiet, shown: TOP, chosen: WORK, attachable: true, count: 4 }, 'the list is as it was');
});

test('a pasted address of the person’s own roadmap that is not a row, as one that stands nowhere, is theirs and lists nothing', () => {
  const gone = 't_9ea70000000000ff';
  const read = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).search(gone)
    .resolved({ id: gone, card: { id: gone, title: 'Old year', author: null, steps: 6, mine: true } });

  assert.deepEqual(facts(read), { shown: [], chosen: '', attachable: false, count: 0, searched: true,
    address: gone, unresolved: false, failed: false, blocked: null, outcome: 'own' });
});

test('a read that answers for an address since replaced is dropped, and an address typed again keeps the one that still fits', () => {
  const card = { id: REEF, title: 'Reefing course', author: null, steps: 4, mine: false };
  const first = new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).search(`windmill.works/t/${REEF}`);
  const moved = first.search('windmill.works/t/t_0000000000000008').resolved({ id: REEF, card });

  assert.deepEqual({ blocked: moved.blocked, unresolved: moved.unresolved }, { blocked: null, unresolved: true });
  const kept = first.resolved({ id: REEF, card }).search(`https://windmill.works/t/${REEF}`);
  assert.deepEqual({ blocked: kept.blocked?.id, unresolved: kept.unresolved }, { blocked: REEF, unresolved: false });
  assert.equal(first.resolved({ id: REEF, card }).search('reef').blocked, null);
});

test('after a fork the list is read again: the copy is a row to choose, the search is over and nothing was chosen for the person', () => {
  const copy = 't_c09e00000000000a';
  const card = { id: REEF, title: 'Reefing course', author: null, steps: 4, mine: false };
  const blocked = new TreeChoices({ rows: rows(), from: HOLIDAYS, standing: SAIL, origin: ORIGIN }).search(`windmill.works/t/${REEF}`).resolved({ id: REEF, card });
  const listed = blocked.listed([{ id: copy, title: 'Reefing course', parent: null, depth: 0, done: 0, total: 4, loops: false }, ...rows()]);

  assert.deepEqual(facts(listed), { ...quiet, shown: [copy, YEAR, SAIL, COAST, HOLIDAYS, WORK, READ], chosen: SAIL, attachable: false, count: 7 });
  assert.equal(new TreeChoices({ rows: rows(), from: HOLIDAYS, origin: ORIGIN }).choose(WORK).listed(rows().slice(0, 4)).chosen, '',
    'a chosen row the new list lacks is no choice');
});
