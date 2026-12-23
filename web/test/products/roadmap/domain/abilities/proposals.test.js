// @ts-check
// A proposal's rules beyond the corpus's cases: the ops' rows and the Shape rule held to the catalog, a name of a ref's
// form, the caps too large to hold as a case: a roadmap's steps and links, and a base past its 262,144 bytes; and what a
// set reduces to for Apply, held to its fold.

import assert from 'node:assert/strict';
import test from 'node:test';
import { jcs, jcsBytes } from '../../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { Catalog, JsonSchema } from '../../../../../src/platform/domain-kit/abilities.js';
import { ProposalAbilities, ProposalFold, ProposalOps } from '../../../../../src/products/roadmap/domain/abilities/proposals.js';
import { RoadmapTree } from '../../../../../src/products/roadmap/domain/records.js';
import { TurnReads } from '../../../../../src/products/roadmap/domain/abilities/turnReads.js';
import { Contract } from '../../../../platform/domain-kit/vectors.js';

/** @typedef {import('../../../../../src/products/roadmap/domain/records.js').TreeInput} TreeInput */

const T = 't_0000000000000001';
const propose = ProposalAbilities.propose_roadmap_change;

// A roadmap of the person's own: `a` done, `b` available, `c` waiting on both.
/** @param {Partial<TreeInput>} [changes] @returns {any} */
function sailing(changes = {}) {
  return { trees: [{ id: T, own: true, meta: { title: 'Learn to sail' },
    nodes: [{ id: 'a', ord: 'a0', label: 'Leave the dock' }, { id: 'b', ord: 'a1', label: 'Tie a bowline' }, { id: 'c', ord: 'a2', label: 'Sail with an instructor' }],
    edges: [{ from: 'a', to: 'c', present: true }, { from: 'b', to: 'c', present: true }],
    kinds: [{ id: 'build', hue: 'terracotta', label: 'Build', ord: 'a0' }, { id: 'learn', hue: 'olive', label: 'Learn', ord: 'a1' }],
    marks: [{ node: 'a', status: 'complete', recordedAt: 1_800_000_000_000, deviceAt: 1_800_000_000_000 }], ...changes }] };
}

/** @param {any} standing @param {any[]} changes */
function proposing(standing, changes) {
  const minted = ['Pq7Rk2Xw9Lm4Nb6T', 'k1x9q2m7p4z8w3r5', 't6v2n8c4j1b9h7d3'];
  return propose(standing, { treeId: T, changes }, T, () => /** @type {string} */ (minted.shift()));
}

const catalog = new Catalog(Contract.json('roadmap/catalog.json'));
const ability = catalog.ability('propose_roadmap_change');

test('each op takes the fields the catalog\'s line of it names, required and optional', () => {
  const lines = Object.fromEntries(String(ability?.description).split('\n').flatMap((line) => {
    const row = /^(\w+): ([^.]+)\./.exec(line);
    if (row === null) return [];
    const fields = (row[2] ?? '').split(', ');
    return [[row[1], { required: fields.filter((field) => !field.endsWith('?')), optional: fields.filter((field) => field.endsWith('?')).map((field) => field.slice(0, -1)) }]];
  }));
  assert.deepEqual(JSON.parse(JSON.stringify(ProposalOps)), lines);
});

test('a change outside the catalog\'s schema is refused by the Shape rule at its index, as the gate refuses it', () => {
  const schema = new JsonSchema(/** @type {any} */ (ability?.input).properties.changes.items);
  const broken = [
    { op: 'rename_step', nodeId: 'b', label: 'Bowline' },
    { op: 'rename', nodeId: 7, label: 'Bowline' },
    { op: 'add_step', ref: 'hoist', label: 'Hoist the sail' },
    { op: 'add_step', ref: 'new:Hoist', label: 'Hoist the sail' },
    { op: 'describe', nodeId: 'b', links: [{ label: 'Knots' }] },
    { op: 'describe', nodeId: 'b', links: [{ url: 'https://example.org', title: 'Knots' }] },
    { op: 'add_kind', ref: 'new:sport', label: 'Sport', hue: 'teal' },
    { op: 'set_progress', nodeId: 'b', status: 'done' },
    { op: 'add_step', ref: 'new:hoist', label: 'Hoist the sail', prerequisites: ['a', 3] },
    { op: 'split', nodeId: 'b', parts: [{ ref: 'new:loop' }, { ref: 'new:end', label: 'Pass the end' }] },
    { op: 'split', nodeId: 'b', parts: [{ ref: 'loop', label: 'Make the loop' }, { ref: 'new:end', label: 'Pass the end' }] },
    { op: 'rename', nodeId: 'b', label: 'Bowline', color: 'sky' },
    { nodeId: 'b', label: 'Bowline' },
  ];
  for (const change of broken) {
    assert.notEqual(schema.fault(change), null, JSON.stringify(change));
    const subject = [change.nodeId, change.ref].find((name) => typeof name === 'string');
    assert.deepEqual(proposing(sailing(), [{ op: 'rename', nodeId: 'a', label: 'Cast off' }, change]),
      { refused: { code: 'invalid-input', ...(subject === undefined ? {} : { id: subject }), at: 1 } }, JSON.stringify(change));
  }
  assert.deepEqual(proposing(sailing(), [{ op: 'rename', nodeId: 'zz', label: 'Cast off' }, broken[0]]), { refused: { code: 'invalid-input', id: 'b', at: 1 } },
    'the Shape rule runs over every change before any folds');
  assert.deepEqual(propose(sailing(), { treeId: T, changes: [] }, T, () => ''), { refused: { code: 'invalid-input' } });
  assert.deepEqual(propose(sailing(), { treeId: 'Learn to sail', changes: [{ op: 'rename', nodeId: 'a', label: 'Cast off' }] }, T, () => ''), { refused: { code: 'invalid-input' } });
});

test('a name of a ref\'s form is a ref, never a step\'s id, and a ref the roadmap holds as an id is no new step', () => {
  const holding = sailing({ nodes: [...sailing().trees[0].nodes, { id: 'new:tack', ord: 'a3', label: 'Tack' }] });
  assert.deepEqual(proposing(holding, [{ op: 'connect', nodeId: 'c', prerequisiteId: 'new:tack' }]), { refused: { code: 'unknown-step', id: 'new:tack', at: 0 } });
  assert.deepEqual(proposing(holding, [{ op: 'add_step', ref: 'new:tack', label: 'Tack again' }]), { refused: { code: 'invalid-input', id: 'new:tack', at: 0 } });
});

test('a roadmap whose steps or links are at the sync registry\'s cap takes no change that adds one, naming the roadmap', () => {
  const steps = Array.from({ length: 10_000 }, (_, index) => ({ id: `s${index}`, ord: `a${String(index).padStart(5, '0')}`, label: `Step ${index}` }));
  const full = sailing({ nodes: steps, edges: [], marks: [] });
  assert.deepEqual(proposing(full, [{ op: 'rename', nodeId: 's0', label: 'First' }, { op: 'add_step', ref: 'new:more', label: 'One more' }]),
    { refused: { code: 'over-limit', id: T, at: 1 } });
  assert.ok('proposal' in proposing(sailing({ nodes: steps.slice(1), edges: [], marks: [] }), [{ op: 'add_step', ref: 'new:more', label: 'One more' }]),
    'the ten thousandth step');
  assert.ok('proposal' in proposing(full, [{ op: 'remove_step', nodeId: 's1' }, { op: 'add_step', ref: 'new:more', label: 'One more' }]),
    'a step the set removes makes room for one it adds');
  // Every link from a step to each step after it among 202, the first 20,000 of them: s200 to s201 is not among them.
  const ids = Array.from({ length: 202 }, (_, index) => `s${index}`);
  const woven = sailing({ nodes: ids.map((id, index) => ({ id, ord: `a${String(index).padStart(3, '0')}`, label: id })), marks: [],
    edges: ids.flatMap((from, index) => ids.slice(index + 1).map((to) => ({ from, to, present: true }))).slice(0, 20_000) });
  assert.deepEqual(proposing(woven, [{ op: 'connect', nodeId: 's201', prerequisiteId: 's200' }]), { refused: { code: 'over-limit', id: T, at: 0 } });
});

test('a base past the 262,144 bytes the sync registry caps it at refuses the whole set, though its changes are few', () => {
  // `n` and `r` each follow 2,500 steps of their own, so folding `r` into `n` retires 2,500 links and makes 2,500.
  const sources = Array.from({ length: 2_500 }, (_, index) => `s${String(index).padStart(4, '0')}`);
  const standing = sailing({
    nodes: [{ id: 'n', ord: 'b0', label: 'Knead the dough' }, { id: 'r', ord: 'b1', label: 'Work the dough' },
      ...sources.map((id, index) => ({ id, ord: `c${String(index).padStart(4, '0')}`, label: `Weigh ${index}` }))],
    edges: sources.map((from) => ({ from, to: 'r', present: true })),
  });
  const changes = [{ op: 'merge', nodeId: 'n', removeId: 'r' }];
  assert.ok(jcsBytes(changes).length < 65_536);
  assert.deepEqual(proposing(standing, changes), { refused: { code: 'over-limit' } });
  const smaller = sailing({ ...standing.trees[0], edges: sources.slice(0, 100).map((from) => ({ from, to: 'r', present: true })) });
  const minted = proposing(smaller, changes);
  assert.ok('proposal' in minted, JSON.stringify(minted).slice(0, 200));
  assert.equal(minted.proposal.base.length, 2 + 100 + 100);
});

// The records of a roadmap as its reading compares them: every step, a present one with its words, colour and order, the
// live links, the kinds and the marks. A removed step's words are read by nothing, and Apply writes none.
/** @param {RoadmapTree} tree */
function compared(tree) {
  return {
    nodes: tree.nodes.map(({ id, present, label, icon, color, description, links, ord }) => (present ? { id, present, label, icon, color, description, links, ord } : { id, present }))
      .sort((a, b) => (a.id < b.id ? -1 : 1)),
    links: tree.edges.filter((edge) => edge.present).map((edge) => jcs([edge.from, edge.to])).sort(),
    kinds: tree.kinds.map(({ id, present, hue, label, description, ord }) => ({ id, present, hue, label, description, ord })).sort((a, b) => (a.id < b.id ? -1 : 1)),
    marks: [...tree.marks.values()].filter((mark) => mark.status !== 'none' || mark.outOfOrder).map(({ node, status, outOfOrder }) => ({ node, status, outOfOrder }))
      .sort((a, b) => (a.node < b.node ? -1 : 1)),
  };
}

// The copy with a reduction written over it, as the engine would: the recolours repaint their wearers first, then each
// record takes the fields written, a new one made with them, a removed step dead.
/** @param {TreeInput} copy @param {import('../../../../../src/products/roadmap/domain/abilities/proposals.js').Reduced} reduced */
function writtenOver(copy, { recolours, kinds, nodes, links, marks }) {
  const steps = new Map((copy.nodes ?? []).map((node) => [node.id, { ...node }]));
  const legend = new Map((copy.kinds ?? []).map((kind) => [kind.id, { ...kind }]));
  const edges = new Map((copy.edges ?? []).map((edge) => [jcs([edge.from, edge.to]), { ...edge }]));
  const marked = new Map((copy.marks ?? []).map((mark) => [mark.node, { ...mark }]));
  for (const { kind, hue, wearers } of recolours) {
    legend.set(kind, { .../** @type {any} */ (legend.get(kind)), hue });
    for (const id of wearers) steps.set(id, { .../** @type {any} */ (steps.get(id)), color: hue });
  }
  for (const { id, removed, fields } of kinds) legend.set(id, /** @type {any} */ ({ ...(legend.get(id) ?? { id, born: null }), ...fields, present: !removed }));
  for (const { id, removed, fields } of nodes) steps.set(id, /** @type {any} */ ({ ...(steps.get(id) ?? { id, born: null }), ...fields, present: !removed }));
  for (const { from, to, alive } of links) edges.set(jcs([from, to]), { from, to, present: alive });
  for (const { node, mark } of marks) marked.set(node, { node, ...mark, recordedAt: null, deviceAt: null });
  return new RoadmapTree(/** @type {any} */ ({ ...copy, nodes: [...steps.values()], edges: [...edges.values()], kinds: [...legend.values()], marks: [...marked.values()] }));
}

test('what a set reduces to for Apply, written over the copy, leaves every register as the fold leaves it, for every accepted case', () => {
  /** @type {any[]} */
  const accepted = /** @type {any[]} */ (Contract.json('roadmap/abilities/propose_roadmap_change.json')).filter((each) => each.expect.proposal !== undefined);
  assert.ok(accepted.length > 10);
  for (const each of accepted) {
    const ids = [...(each.given.ids ?? [])];
    const minted = /** @type {any} */ (propose(each.given, each.call.input, each.about, () => /** @type {string} */ (ids.shift()), new TurnReads(each.given)));
    const folded = ProposalFold.over(each.given, each.call.input.treeId, minted.proposal.changes);
    assert.ok('fold' in folded, each.case);
    const { fold } = folded;
    const copy = /** @type {TreeInput} */ (each.given.trees.find((/** @type {TreeInput} */ tree) => tree.id === each.call.input.treeId));
    assert.deepEqual(compared(writtenOver(copy, fold.reduced)), compared(fold.tree), each.case);
  }
});

test('the recolours a set reduces to come first, each over the copy as the ones before it left it, and a new kind is written whole', () => {
  const standing = sailing({ nodes: [{ id: 'a', ord: 'a0', label: 'Leave the dock' }, { id: 'b', ord: 'a1', label: 'Tie a bowline', color: 'olive' },
    { id: 'c', ord: 'a2', label: 'Sail with an instructor', color: 'sky' }] });
  const folded = ProposalFold.over(standing, T, [
    { op: 'set_kind', nodeId: 'a', kind: 'learn' },
    { op: 'recolor_kind', kind: 'learn', hue: 'gold' },
    { op: 'recolor_kind', kind: 'build', hue: 'olive' },
    { op: 'add_kind', kind: 'k_sail', label: 'Sail', hue: 'terracotta' },
    { op: 'set_kind', nodeId: 'c', kind: 'k_sail' },
    { op: 'recolor_kind', kind: 'k_sail', hue: 'brick' },
  ]);
  assert.ok('fold' in folded);
  assert.deepEqual(folded.fold.reduced, {
    recolours: [{ kind: 'learn', hue: 'gold', wearers: ['b'] }, { kind: 'build', hue: 'olive', wearers: ['a'] }],
    kinds: [{ id: 'k_sail', created: true, removed: false, fields: { hue: 'brick', label: 'Sail', description: '', ord: 'a2' } }],
    nodes: [{ id: 'a', created: false, removed: false, fields: { color: 'gold' } }, { id: 'c', created: false, removed: false, fields: { color: 'brick' } }],
    links: [],
    marks: [],
  });
});
