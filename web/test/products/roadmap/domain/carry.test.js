import test from 'node:test';
import assert from 'node:assert/strict';
import { Id } from '../../../../src/platform/domain-kit/entities.js';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { isOrderKey } from '../../../../../packages/api-contract/sync/reference/core/fracindex.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { roadmapRegistry } from './vectors.js';
import { AddAsRoadmap, AddBack, CarriedConversations, CarriedIds, CarriedRoadmap, CarryConversations, CarryLedger, CarryMark, CarryRoadmap, CarryStepNote, DiscardKept, KeptNotice, RecordCarry, carriedOrds,
  carryLedgerOf, kept, withinBounds } from '../../../../src/products/roadmap/domain/carry.js';
import { CoachMessage, CoachProposal, CoachThread, EndTurn, OpenTurn } from '../../../../src/products/roadmap/domain/conversation.js';
import { RoadmapKind } from '../../../../src/products/roadmap/domain/kinds.js';
import { Complete, StepMark } from '../../../../src/products/roadmap/domain/progress.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { CreateRoadmap, CreateSubtree, Roadmap, RoadmapMeta } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { RoadmapLink, RoadmapStep } from '../../../../src/products/roadmap/domain/steps.js';
import { StepNote } from '../../../../src/products/roadmap/domain/workspace.js';

const OLD = 't_00000000000000aa';

// A roadmap as the old bundle kept it, in its own order: two genesis kinds and one of its own, three steps in a line.
const sailing = () => ({
  title: 'Learn to sail', guide: 'Slowly.',
  kinds: [
    { id: 'build', hue: 'terracotta', label: 'Build', description: 'Things you make' },
    { id: 'learn', hue: 'olive', label: 'Learn', description: 'Things you figure out' },
    { id: 'k_rope', hue: 'sky', label: 'Rope', description: '' },
  ],
  steps: [
    { id: 'wind', label: 'Read the wind', icon: 'sparkles', color: 'olive', description: '', links: [], order: '' },
    { id: 'dock', label: 'Leave the dock', icon: '', color: 'mauve', description: 'Quietly', links: [{ url: 'https://example.org', label: 'Tides' }, { url: '  ', label: 'nothing' }], order: 'a0' },
    { id: 'solo', label: 'Sail solo', icon: '', color: 'sky', description: '', links: [], order: 'a0' },
  ],
  links: [['wind', 'dock'], ['dock', 'solo'], ['dock', 'solo'], ['solo', 'solo']],
});

const committed = (outcome) => {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return outcome;
};

async function phone() {
  return Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
}

const records = (a, scope, type) => a.runner.read(scope, (read) => read.views.visible('drawn', type.type))
  .map((record) => ({ id: record.id, f: Object.fromEntries(Object.entries(record.f ?? {}).map(([name, [value]]) => [name, value])) }));

test('carried ids are derived from the old ones, the same every time and each of its type’s shape', () => {
  assert.equal(CarriedIds.roadmap(OLD), CarriedIds.roadmap(OLD));
  assert.notEqual(CarriedIds.roadmap(OLD), CarriedIds.roadmap('t_00000000000000ab'));
  assert.match(CarriedIds.roadmap(OLD), new RegExp(roadmapRegistry.type('tree').idPattern));
  const item = CarriedIds.item('subtask', OLD, 'wind', 'd7c5b1e2-0000-4000-8000-000000000001');
  assert.match(item, new RegExp(roadmapRegistry.type('subtask').idPattern));
  assert.notEqual(item, CarriedIds.item('stepLink', OLD, 'wind', 'd7c5b1e2-0000-4000-8000-000000000001'));
});

test('carried steps keep each old key that still sorts after the one before it, and take a key in place of every other', () => {
  const ords = carriedOrds(['', '', 'a0', 'a0', 'not a key', 'a3', 'a2']);
  assert.equal(ords.length, 7);
  assert.equal(ords[2], 'a0');
  assert.equal(ords[5], 'a3');
  assert.ok(ords.every(isOrderKey), JSON.stringify(ords));
  assert.deepEqual([...ords].sort(), ords, 'the keys ascend in the old order');
  assert.equal(new Set(ords).size, ords.length);
});

test('a carried roadmap reads colours and links as the old server did, and sets aside whole a step past its bound with every link touching it', async () => {
  const a = await phone();
  try {
    const roadmap = sailing();
    roadmap.steps.push({ id: 'long', label: 'x'.repeat(201), icon: '', color: 'gold', description: '', links: [], order: 'a5' });
    roadmap.links.push(['solo', 'long']);
    const carried = new CarriedRoadmap(OLD, roadmap, roadmapRegistry, a.runner.moment());
    assert.deepEqual(carried.kept, [kept(OLD, 'pastBound', { t: 'node', id: 'long' }, { label: 'x'.repeat(201), icon: '', color: 'gold', description: '', links: [] })]);
    assert.deepEqual(carried.units.map((unit) => ({ step: unit.step.value.id.record, color: unit.step.value.color, links: unit.step.value.links,
      into: unit.links.map((link) => [link.value.from, link.value.to]) })), [
      { step: 'wind', color: 'olive', links: [], into: [] },
      { step: 'dock', color: 'terracotta', links: [{ url: 'https://example.org', label: 'Tides' }], into: [['wind', 'dock']] },
      { step: 'solo', color: 'sky', links: [], into: [['dock', 'solo']] },
    ]);
    assert.deepEqual(carried.kinds.map((kind) => [kind.value.id.record, kind.value.ord]), [['build', 'a0'], ['learn', 'a1'], ['k_rope', 'a2']]);
  } finally {
    a.close();
  }
});

test('a carried roadmap’s kinds past the cap are set aside, each with its words', async () => {
  const a = await phone();
  try {
    const roadmap = sailing();
    roadmap.kinds = ['a', 'b', 'c', 'd', 'e', 'f', 'g'].map((id, index) => ({ id, hue: 'gold', label: `Kind ${index}`, description: '' }));
    const carried = new CarriedRoadmap(OLD, roadmap, roadmapRegistry, a.runner.moment());
    assert.deepEqual(carried.kinds.map((kind) => kind.value.id.record), ['a', 'b', 'c', 'd', 'e', 'f']);
    assert.deepEqual(carried.kept.map((each) => [each.reason, each.subject, each.values.label]), [['capFilled', { t: 'kind', id: 'g' }, 'Kind 6']]);
  } finally {
    a.close();
  }
});

test('a roadmap carried under its id is created with every id it held, reaches the server, and is not made twice', async () => {
  const a = await phone();
  try {
    const carried = new CarriedRoadmap(OLD, sailing(), roadmapRegistry, a.runner.moment());
    committed(await a.runner.runAct(new CarryRoadmap(OLD, carried)));
    for (const scope of [RoadmapScopes.tree(OLD), RoadmapScopes.overlay(OLD)]) a.observe(scope);
    await a.sync();
    assert.deepEqual(a.runner.read(RoadmapScopes.account, (read) => read.repository(Roadmap).all('drawn').map((roadmap) => roadmap.id.record)), [OLD]);
    const tree = RoadmapScopes.tree(OLD);
    assert.deepEqual(records(a, tree, RoadmapMeta), [{ id: 'meta', f: { title: 'Learn to sail', guide: 'Slowly.' } }]);
    assert.deepEqual(records(a, tree, RoadmapKind).map(({ id, f }) => [f.ord, id, f.hue, f.label]).sort(),
      [['a0', 'build', 'terracotta', 'Build'], ['a1', 'learn', 'olive', 'Learn'], ['a2', 'k_rope', 'sky', 'Rope']]);
    assert.deepEqual(records(a, tree, RoadmapStep).map(({ id, f }) => [id, f.label, f.color]).sort(),
      [['dock', 'Leave the dock', 'terracotta'], ['solo', 'Sail solo', 'sky'], ['wind', 'Read the wind', 'olive']]);
    assert.deepEqual(records(a, tree, RoadmapLink).map(({ id }) => id).sort(), [['dock', 'solo'], ['wind', 'dock']]);
    assert.equal((await a.runner.runAct(new CarryRoadmap(OLD, carried))).kind, 'unchanged');
  } finally {
    a.close();
  }
});

test('a mark found on a seed or left undrained stands only where the person holds no mark of the step', async () => {
  const a = await phone();
  try {
    committed(await a.runner.runAct(new CarryRoadmap(OLD, new CarriedRoadmap(OLD, sailing(), roadmapRegistry, a.runner.moment()))));
    committed(await a.runner.runAct(new CarryMark(OLD, 'wind')));
    committed(await a.runner.runAct(Complete(OLD, 'dock')));
    const reset = await a.runner.runAct(new CarryMark(OLD, 'wind'));
    assert.equal(reset.kind, 'unchanged');
    assert.equal((await a.runner.runAct(new CarryMark(OLD, 'dock'))).kind, 'unchanged');
    assert.deepEqual(records(a, RoadmapScopes.overlay(OLD), StepMark).map(({ id, f }) => [id, f.mark]).sort(),
      [['dock', { status: 'complete', outOfOrder: false }], ['wind', { status: 'complete', outOfOrder: false }]]);
    const gone = await a.runner.runAct(new CarryMark(OLD, 'never'));
    assert.deepEqual(gone.kind === 'refused' && gone.refusal.kind, 'gone');
  } finally {
    a.close();
  }
});

test('a note the device kept is written where the step holds none, after the one it holds where it holds another, and once', async () => {
  const a = await phone();
  try {
    committed(await a.runner.runAct(new CarryRoadmap(OLD, new CarriedRoadmap(OLD, sailing(), roadmapRegistry, a.runner.moment()))));
    const note = (step) => a.runner.read(RoadmapScopes.overlay(OLD), (read) => read.repository(StepNote).find(new Id(step, StepNote), 'drawn')?.text ?? null);
    committed(await a.runner.runAct(new CarryStepNote(OLD, 'wind', 'Watch the flags.')));
    assert.equal(note('wind'), 'Watch the flags.');
    assert.equal((await a.runner.runAct(new CarryStepNote(OLD, 'wind', 'Watch the flags.'))).kind, 'unchanged');
    committed(await a.runner.runAct(new CarryStepNote(OLD, 'wind', 'From the other browser.')));
    assert.equal(note('wind'), 'Watch the flags.\n\nFrom the other browser.');
    assert.equal((await a.runner.runAct(new CarryStepNote(OLD, 'wind', 'From the other browser.'))).kind, 'unchanged');
    assert.equal((await a.runner.runAct(new CarryStepNote(OLD, 'dock', ''))).kind, 'unchanged');
    const long = await a.runner.runAct(new CarryStepNote(OLD, 'dock', 'n'.repeat(16_001)));
    assert.deepEqual(long.kind === 'refused' && [long.refusal.kind, long.refusal.violation.rule], ['invalid', 'stepNote.text']);
    assert.equal(note('dock'), null);
  } finally {
    a.close();
  }
});

test('the ledger takes each carry’s entry: its roadmap and whether the carry-over made it, each writer’s newest stamp, its items and every record it kept, once, and Discard drops one it kept', async () => {
  const a = await phone();
  try {
    const first = new CarryLedger({ to: OLD, created: true, frontier: { r_one: '200:1:r_one' }, items: { a: 'x' }, kept: [kept(OLD, 'pastBound', { t: 'subtask', id: 's' }, { label: 'long' })] });
    committed(await a.runner.runAct(new RecordCarry(OLD, first)));
    assert.equal((await a.runner.runAct(new RecordCarry(OLD, first))).kind, 'unchanged');
    committed(await a.runner.runAct(new RecordCarry(OLD, new CarryLedger({ frontier: { r_one: '150:9:r_one', r_two: '300:0:r_two' }, items: { b: 'y' },
      marks: 'm', kept: first.kept }))));
    const ledger = a.runner.read(RoadmapScopes.account, (read) => carryLedgerOf(read, OLD));
    assert.deepEqual(ledger.json, { to: OLD, created: true, frontier: { r_one: '200:1:r_one', r_two: '300:0:r_two' }, items: { a: 'x', b: 'y' }, marks: 'm',
      kept: [{ id: first.kept[0].id, reason: 'pastBound', subject: { t: 'subtask', id: 's' }, values: { label: 'long' }, named: '' }] });
    assert.deepEqual(['200:1:r_one', '200:2:r_one', '1:0:r_three', '300:0:r_two'].map((stamp) => ledger.carried(stamp)), [true, false, false, true]);
    assert.equal(a.runner.read(RoadmapScopes.account, (read) => carryLedgerOf(read, 't_00000000000000ff')).to, null);
    const discarded = committed(await a.runner.runAct(new DiscardKept(OLD, first.kept[0].id)));
    assert.equal(discarded.result, true);
    assert.deepEqual(a.runner.read(RoadmapScopes.account, (read) => carryLedgerOf(read, OLD)).json, { ...ledger.json, kept: [] });
    const again = await a.runner.runAct(new DiscardKept(OLD, first.kept[0].id));
    assert.deepEqual([again.kind, again.result], ['unchanged', false]);
    committed(await a.runner.runAct(new RecordCarry(OLD, new CarryLedger({ to: OLD, created: false }))));
    assert.equal(a.runner.read(RoadmapScopes.account, (read) => carryLedgerOf(read, OLD)).created, false, 'an entry that names the roadmap says whether the carry-over made it');
  } finally {
    a.close();
  }
});

test('a workspace item stands within the bounds of its type’s fields, and one past any of them does not', () => {
  assert.deepEqual([
    withinBounds('subtask', { label: 'Check the forecast', done: true }),
    withinBounds('subtask', { label: 'x'.repeat(201), done: false }),
    withinBounds('subtask', { label: '   ', done: false }),
    withinBounds('stepLink', { url: 'https://example.org', title: 'Tides' }),
    withinBounds('stepLink', { url: '', title: 'Tides' }),
    withinBounds('stepLink', { url: 'https://example.org', title: 't'.repeat(201) }),
    withinBounds('stepNote', { text: 'n'.repeat(16000) }),
    withinBounds('stepNote', { text: 'n'.repeat(16001) }),
  ], [true, false, false, true, false, false, true, false]);
});

// Notice deltas as the engine folds them (engine §7.7): a record made, a change to some of its fields, and its removal,
// each at the stamp `at` names, of the harness's actor.
const at = (ms, counter = 0) => `${ms}:${counter}:r_000000000001`;
const registers = (f, stamp) => Object.fromEntries(Object.entries(f).map(([name, value]) => [name, [value, stamp]]));
const made = (t, id, f, stamp) => ({ t, id, born: stamp, life: ['alive', stamp], f: registers(f, stamp) });
const changed = (t, id, f, stamp) => ({ t, id, f: registers(f, stamp) });
const removed = (t, id, born, stamp) => ({ t, id, born, life: ['dead', stamp] });
const REPLICA = 'rp_0000000000000000000000000000000a';
const refusedOf = (from, dependents) => ({ id: 'notice:g1/0', scope: RoadmapScopes.account, code: 'id-taken', at: 6000, content: { d: [made('tree', from, {}, at(5000))], dependents } });

test('a refused creation’s notice is read for the Coach records about its roadmap, each by its newest life and newest register of each field, from deltas and predictions alike; the rest are its others', () => {
  const carried = CarriedConversations.of(refusedOf(OLD, [
    { scope: RoadmapScopes.tree(OLD), d: [made('node', 'wind', { label: 'Read the wind', ord: 'a0' }, at(5000))] },
    { d: [made('coachThread', 'thread0001', { treeId: OLD, stepId: null, title: 'Where do I start?' }, at(5001)),
      made('coachMessage', 'message0001', { threadId: 'thread0001', role: 'person', text: 'Where do I start?', at: 5001 }, at(5001)),
      made('coachMessage', 'message0002', { threadId: 'thread0001', role: 'coach', replica: REPLICA, at: 5001, text: '', state: 'running' }, at(5001))] },
    { d: [changed('coachMessage', 'message0002', { state: 'completed', text: 'Read the wind.' }, at(5003))] },
    { d: [changed('coachMessage', 'message0002', { text: 'An older word' }, at(5002))] },
    { d: [made('coachThread', 'thread0003', { treeId: OLD, stepId: null, title: 'Never mind' }, at(5004)), removed('coachThread', 'thread0003', at(5004), at(5005))] },
    { cmd: { name: 'roadmap.restore', args: {} }, predictions: [{ scope: RoadmapScopes.account, d: [
      made('coachProposal', 'proposal0001', { treeId: OLD, threadId: 'thread0000', messageId: 'message0000', changes: [{ op: 'add', label: 'Tie a bowline' }], base: [], state: 'pending' }, at(5006)),
      changed('coachMessage', 'message0000', { proposalId: 'proposal0001' }, at(5006))] }] },
    { d: [made('coachThread', 'thread0009', { treeId: 't_00000000000000bb', stepId: null, title: 'Elsewhere' }, at(5007))] },
  ]), OLD);
  const read = ({ type, id, made: making, life, registers: held }) => [type.type, id, making, life?.[0] ?? null, Object.fromEntries(Object.entries(held).map(([name, [value]]) => [name, value]))];
  assert.deepEqual({ records: carried.records.map(read), others: carried.others.map(read) }, {
    records: [
      ['coachThread', 'thread0001', true, 'alive', { treeId: OLD, stepId: null, title: 'Where do I start?' }],
      ['coachThread', 'thread0003', true, 'dead', { treeId: OLD, stepId: null, title: 'Never mind' }],
      ['coachMessage', 'message0000', false, null, { proposalId: 'proposal0001' }],
      ['coachMessage', 'message0001', true, 'alive', { threadId: 'thread0001', role: 'person', text: 'Where do I start?', at: 5001 }],
      ['coachMessage', 'message0002', true, 'alive', { threadId: 'thread0001', role: 'coach', replica: REPLICA, at: 5001, text: 'Read the wind.', state: 'completed' }],
      ['coachProposal', 'proposal0001', true, 'alive', { treeId: OLD, threadId: 'thread0000', messageId: 'message0000', changes: [{ op: 'add', label: 'Tie a bowline' }], base: [],
        state: 'pending' }],
    ],
    others: [['coachThread', 'thread0009', true, 'alive', { treeId: 't_00000000000000bb', stepId: null, title: 'Elsewhere' }]],
  });
});

// What a device draws of Coach's records: each record's fields, by id.
const coachRecords = (device) => Object.fromEntries([CoachThread, CoachMessage, CoachProposal].map((type) => [type.type,
  Object.fromEntries(records(device, RoadmapScopes.account, type).map(({ id, f }) => [id, f]))]));

test('a refused creation’s Coach records are written again where the roadmap is placed, register by register: a record the device lacks is made, a newer field the notice holds is written, a later write the device drew stands, a removal goes through, once; another device reads the same', async () => {
  const a = await phone();
  try {
    const placed = committed(await a.runner.runAct(new CreateRoadmap('Learn to sail'))).result.tree;
    a.observe(RoadmapScopes.tree(placed));
    const landed = committed(await a.runner.runAct(new OpenTurn({ about: { treeId: OLD }, question: 'Where do I start?' }))).result;
    const asLanded = a.runner.read(RoadmapScopes.account, (read) => [[CoachThread, landed.thread], [CoachMessage, landed.person], [CoachMessage, landed.coach]]
      .map(([type, id]) => structuredClone(read.repository(type).record(id, 'drawn'))));
    await a.advance(1000);
    committed(await a.runner.runAct(new EndTurn(new Id(landed.coach, CoachMessage), { state: 'completed', text: 'Read the wind.' })));
    const gone = committed(await a.runner.runAct(new OpenTurn({ about: { treeId: OLD }, question: 'Never mind' }))).result;
    const goneAsLanded = a.runner.read(RoadmapScopes.account, (read) => [[CoachThread, gone.thread], [CoachMessage, gone.person], [CoachMessage, gone.coach]]
      .map(([type, id]) => structuredClone(read.repository(type).record(id, 'drawn'))));
    const later = a.world.now + 1000;
    const carried = CarriedConversations.of(refusedOf(OLD, [
      { d: asLanded.map(({ t, id, born, life, f }) => ({ t, id, born, life, f })) },
      { d: [made('coachProposal', 'proposal0001', { treeId: OLD, threadId: landed.thread, messageId: landed.coach, changes: [{ op: 'add', label: 'Tie a bowline' }], base: [],
        state: 'pending', undone: false }, at(later)), changed('coachMessage', landed.coach, { proposalId: 'proposal0001' }, at(later))] },
      { d: [made('coachThread', 'thread0001', { treeId: OLD, stepId: null, title: 'Which knot first?' }, at(later)),
        made('coachMessage', 'message0001', { threadId: 'thread0001', role: 'person', text: 'Which knot first?', at: later }, at(later))] },
      { d: goneAsLanded.map(({ t, id, born, life, f }) => ({ t, id, born, life, f })) },
      { d: goneAsLanded.map(({ t, id, born }) => removed(t, id, born, at(later + 1))) },
    ]), OLD);
    const written = committed(await a.runner.runAct(new CarryConversations(carried, OLD, placed)));
    assert.deepEqual({ result: written.result, held: written.receipt.releaseAt !== null }, { result: 3, held: true }, 'a removal of Coach’s holds the act, as the carry-over’s does until it lets it go');
    for (const segment of written.receipt.segments) for (const localId of segment.localIds) await a.engine.release(localId);
    assert.deepEqual(await a.runner.runAct(new CarryConversations(carried, OLD, placed)), { kind: 'unchanged', result: 0 });
    await a.sync();
    const b = await a.device();
    await b.sync();
    const expected = {
      coachThread: {
        [landed.thread]: { treeId: placed, stepId: null, title: 'Where do I start?' },
        thread0001: { treeId: placed, stepId: null, title: 'Which knot first?' },
      },
      coachMessage: {
        [landed.person]: { threadId: landed.thread, role: 'person', at: a.world.now - 1000, text: 'Where do I start?' },
        [landed.coach]: { threadId: landed.thread, role: 'coach', at: a.world.now - 1000, text: 'Read the wind.', replica: asLanded[2].f.replica[0], state: 'completed',
          truncated: false, refusal: null, proposalId: 'proposal0001' },
        message0001: { threadId: 'thread0001', role: 'person', at: later, text: 'Which knot first?' },
      },
      coachProposal: { proposal0001: { treeId: placed, threadId: landed.thread, messageId: landed.coach, changes: [{ op: 'add', label: 'Tie a bowline' }], base: [],
        state: 'pending' } },
    };
    assert.deepEqual({ here: coachRecords(a), there: coachRecords(b) }, { here: expected, there: expected });
  } finally {
    a.close();
  }
});

// A notice that refused the creation of `REFUSED`, holding a sub-roadmap made signed out under its step `step`: its
// planting as `roadmap.createSubtree` predicts it, then its steps, its link, a mark, a note and a Coach chat about it.
const REFUSED = 't_00000000000000cc';
const keptSubroadmap = (step, subtree, { notice = 'notice:g1/0', from = 0 } = {}) => ({ ...refusedOf(REFUSED, [
  { cmd: { name: 'roadmap.createSubtree', args: { tree: REFUSED, root: REFUSED, step, subtree } }, scope: RoadmapScopes.account, predictions: [
    { scope: RoadmapScopes.account, d: [made('tree', subtree, { parent: { tree: REFUSED, step } }, at(5100 + from))] },
    { scope: RoadmapScopes.tree(subtree), d: [changed('meta', 'meta', { root: REFUSED, parent: { tree: REFUSED, step }, depth: 1, reach: 'private' }, at(5100 + from)),
      made('kind', 'build', { hue: 'terracotta', label: 'Build', description: 'Things you make', ord: 'a0' }, at(5100 + from)),
      made('kind', 'learn', { hue: 'olive', label: 'Learn', description: 'Things you figure out', ord: 'a1' }, at(5100 + from)),
      made('kind', 'milestone', { hue: 'gold', label: 'Milestone', description: 'Moments that matter', ord: 'a2' }, at(5100 + from))] },
    { scope: RoadmapScopes.tree(REFUSED), d: [changed('node', step, { branch: subtree }, at(5100 + from))] }] },
  { scope: RoadmapScopes.tree(subtree), d: [made('node', 'bowline', { label: 'Tie a bowline', ord: 'a0', color: 'olive' }, at(5200 + from)),
    made('node', 'cleat', { label: 'Tie a cleat hitch', ord: 'a1' }, at(5201 + from)), { t: 'edge', id: ['bowline', 'cleat'], life: ['alive', at(5202 + from)] },
    changed('kind', 'learn', { label: 'Knots' }, at(5203 + from))] },
  { scope: RoadmapScopes.overlay(subtree), d: [made('progress', 'bowline', { mark: { status: 'complete', outOfOrder: false } }, at(5300 + from)),
    { t: 'stepNote', id: 'cleat', f: {}, x: { text: 'Practise on the dock.' } }] },
  { scope: RoadmapScopes.account, d: [made('coachThread', `thread${subtree.slice(-4)}`, { treeId: subtree, stepId: null, title: 'Which knot first?' }, at(5400 + from))] },
]), id: notice });

test('an Add back that the server joins to the sub-roadmap another device planted under the step since lands whole in it, its renamed kind, mark and note with it, on both devices', async () => {
  const a = await phone();
  try {
    const { tree, steps } = committed(await a.runner.runAct(new CreateRoadmap('Learn to sail', { steps: [{ key: 'dock', label: 'Leave the dock' }], links: [] }))).result;
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
    committed(await a.runner.runAct(new RecordCarry(OLD, new CarryLedger({ to: tree, created: true, refusal: { notice: 'notice:g1/0', settles: false } }))));
    await a.sync();
    const b = await a.device();
    await b.sync();
    const planted = committed(await b.runner.runAct(new CreateSubtree(tree, steps.dock))).result.subtree;
    assert.equal(await b.senderStep(), true);

    const notice = keptSubroadmap(steps.dock, 't_00000000000000ee');
    const back = committed(await a.runner.runAct(new AddBack(notice, 't_00000000000000ee'))).result;
    assert.notEqual(back.tree, planted);
    for (const scope of [RoadmapScopes.tree(planted), RoadmapScopes.overlay(planted)]) a.observe(scope);
    await a.sync();

    const held = (device) => ({
      branch: records(device, RoadmapScopes.tree(tree), RoadmapStep).map(({ f }) => f.branch),
      steps: records(device, RoadmapScopes.tree(planted), RoadmapStep).map(({ id, f }) => [id, f.label]).sort(),
      kinds: records(device, RoadmapScopes.tree(planted), RoadmapKind).map(({ id, f }) => [id, f.label]).sort(),
      marks: records(device, RoadmapScopes.overlay(planted), StepMark).map(({ id }) => id),
      notes: device.runner.read(RoadmapScopes.overlay(planted), (read) => read.repository(StepNote).find(new Id('cleat', StepNote), 'drawn')?.text ?? null),
    });
    const expected = { branch: [planted], steps: [['bowline', 'Tie a bowline'], ['cleat', 'Tie a cleat hitch']],
      kinds: [['build', 'Build'], ['learn', 'Knots'], ['milestone', 'Milestone']], marks: ['bowline'], notes: 'Practise on the dock.' };
    assert.deepEqual({ here: held(a), there: held(b) }, { here: expected, there: expected });
    assert.deepEqual(a.engine.device.activeReplica.notices, [], 'nothing the Add back wrote is refused');
  } finally {
    a.close();
  }
});

test('a kept sub-roadmap goes back under its step in one act, its records with it; the notice’s ledger clears it, and a step that came to own a sub-roadmap since is taken, so the next one is added as a roadmap of its own', async () => {
  const a = await phone();
  try {
    const { tree, steps } = committed(await a.runner.runAct(new CreateRoadmap('Learn to sail', { steps: [{ key: 'dock', label: 'Leave the dock' }], links: [] }))).result;
    for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
    committed(await a.runner.runAct(new RecordCarry(OLD, new CarryLedger({ to: tree, created: true, refusal: { notice: 'notice:g1/0', settles: false } }))));
    const notice = keptSubroadmap(steps.dock, 't_00000000000000ee');
    const reading = { inScope: (scope, body) => a.runner.read(scope, body) };
    assert.deepEqual(KeptNotice.read(reading, notice).rows,
      [{ part: 'subroadmap', id: 't_00000000000000ee', title: 'Leave the dock', parent: 'Learn to sail', steps: 2, act: 'addBack', why: null }]);

    const back = committed(await a.runner.runAct(new AddBack(notice, 't_00000000000000ee'))).result;
    assert.equal(back.left, 0);
    for (const scope of [RoadmapScopes.tree(back.tree), RoadmapScopes.overlay(back.tree)]) a.observe(scope);
    await a.sync();
    const b = await a.device();
    for (const scope of [RoadmapScopes.tree(back.tree), RoadmapScopes.overlay(back.tree)]) b.observe(scope);
    await b.sync();
    const held = (device) => ({
      parent: device.runner.read(RoadmapScopes.account, (read) => read.repository(Roadmap).find(new Id(back.tree, Roadmap), 'drawn')?.parent ?? null),
      branch: records(device, RoadmapScopes.tree(tree), RoadmapStep).map(({ f }) => f.branch),
      steps: records(device, RoadmapScopes.tree(back.tree), RoadmapStep).map(({ id, f }) => [id, f.label, f.color]).sort(),
      links: records(device, RoadmapScopes.tree(back.tree), RoadmapLink).map(({ id }) => id),
      kinds: records(device, RoadmapScopes.tree(back.tree), RoadmapKind).map(({ id, f }) => [id, f.label]).sort(),
      marks: records(device, RoadmapScopes.overlay(back.tree), StepMark).map(({ id, f }) => [id, f.mark]),
      notes: device.runner.read(RoadmapScopes.overlay(back.tree), (read) => read.repository(StepNote).find(new Id('cleat', StepNote), 'drawn')?.text ?? null),
      chats: records(device, RoadmapScopes.account, CoachThread).map(({ id, f }) => [id, f.treeId]),
    });
    const expected = { parent: { tree, step: steps.dock }, branch: [back.tree], steps: [['bowline', 'Tie a bowline', 'olive'], ['cleat', 'Tie a cleat hitch', 'terracotta']],
      links: [['bowline', 'cleat']], kinds: [['build', 'Build'], ['learn', 'Knots'], ['milestone', 'Milestone']],
      marks: [['bowline', { status: 'complete', outOfOrder: false }]], notes: 'Practise on the dock.', chats: [['thread00ee', back.tree]] };
    assert.deepEqual({ here: held(a), there: held(b) }, { here: expected, there: expected });
    assert.equal(KeptNotice.read(reading, notice), null, 'with nothing left, the notice settles and is kept no more');
    assert.deepEqual(a.runner.read(RoadmapScopes.account, (read) => carryLedgerOf(read, OLD)).refusal,
      { notice: 'notice:g1/0', settles: true, cleared: { t_00000000000000ee: back.tree } });

    committed(await a.runner.runAct(new RecordCarry('t_00000000000000ab', new CarryLedger({ to: tree, created: true, refusal: { notice: 'notice:g2/0', settles: false } }))));
    const later = keptSubroadmap(steps.dock, 't_00000000000000ef', { notice: 'notice:g2/0', from: 1000 });
    assert.deepEqual(KeptNotice.read(reading, later).rows,
      [{ part: 'subroadmap', id: 't_00000000000000ef', title: 'Leave the dock', parent: 'Learn to sail', steps: 2, act: 'addAsRoadmap', why: 'stepTaken' }]);
    assert.deepEqual(await a.runner.runAct(new AddBack(later, 't_00000000000000ef')), { kind: 'unchanged', result: { tree: null, why: 'stepTaken' } });
    const own = committed(await a.runner.runAct(new AddAsRoadmap(later, 't_00000000000000ef'))).result;
    for (const scope of [RoadmapScopes.tree(own.tree), RoadmapScopes.overlay(own.tree)]) a.observe(scope);
    await a.sync();
    assert.deepEqual({ parent: held(a).parent === null, own: a.runner.read(RoadmapScopes.account, (read) => read.repository(Roadmap).find(new Id(own.tree, Roadmap), 'drawn')?.parent),
      title: records(a, RoadmapScopes.tree(own.tree), RoadmapMeta).map(({ f }) => f.title), steps: records(a, RoadmapScopes.tree(own.tree), RoadmapStep).length,
      marks: records(a, RoadmapScopes.overlay(own.tree), StepMark).map(({ id }) => id) },
    { parent: false, own: null, title: ['Leave the dock'], steps: 2, marks: ['bowline'] });
    assert.deepEqual(await a.runner.runAct(new AddAsRoadmap(later, 't_00000000000000ef')), { kind: 'unchanged', result: { tree: null, why: 'cleared' } });
  } finally {
    a.close();
  }
});

test('a carry’s entry of the same refusal keeps what the kept list cleared and every stage either names as unapplied, and settles the notice only while none of them is left uncleared', () => {
  const ledger = (refusal) => new CarryLedger({ to: OLD, created: true, refusal: { notice: 'notice:g1/0', ...refusal } });
  const merged = (held, given) => ledger(held).merging(ledger(given)).refusal;
  assert.deepEqual([
    merged({ settles: true, cleared: { t_00000000000000ee: 't_00000000000000f1' } }, { settles: false }),
    merged({ settles: false, unapplied: ['edits'] }, { settles: false, unapplied: ['coach'] }),
    merged({ settles: true, cleared: { edits: null } }, { settles: true, unapplied: ['edits', 'coach'] }),
    merged({ settles: false }, { settles: true }),
    ledger({ settles: false, unapplied: ['edits'] }).clearing('t_00000000000000ee', 't_00000000000000f1', 0).refusal,
    ledger({ settles: false, unapplied: ['edits'] }).clearing('edits', null, 0).refusal,
  ], [
    { notice: 'notice:g1/0', settles: true, cleared: { t_00000000000000ee: 't_00000000000000f1' } },
    { notice: 'notice:g1/0', settles: false, unapplied: ['edits', 'coach'] },
    { notice: 'notice:g1/0', settles: false, cleared: { edits: null }, unapplied: ['edits', 'coach'] },
    { notice: 'notice:g1/0', settles: true },
    { notice: 'notice:g1/0', settles: false, cleared: { t_00000000000000ee: 't_00000000000000f1' }, unapplied: ['edits'] },
    { notice: 'notice:g1/0', settles: true, cleared: { edits: null }, unapplied: ['edits'] },
  ]);
  assert.deepEqual(ledger({ settles: false }).merging(new CarryLedger({ to: OLD, created: true, refusal: { notice: 'notice:g2/0', settles: true } })).refusal,
    { notice: 'notice:g2/0', settles: true }, 'another notice’s refusal stands whole');
});
