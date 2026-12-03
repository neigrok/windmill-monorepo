import test from 'node:test';
import assert from 'node:assert/strict';
import { GENESIS_STAMP } from '../../../../../src/products/roadmap/model/Legend.js';
import { frameWrites, unconfirmedStamps, writeStamps } from '../../../../../src/products/roadmap/carry/oldFormat/pendingWrites.js';

const key = (section, id, field) => JSON.stringify([section, id, field]);
// What a stored record holds unsent, as the carry-over reads it: each register of `frame` the confirmed baseline does not
// cover, at the stamp the frame holds.
const unsent = (frame, confirmed) => {
  const unconfirmed = unconfirmedStamps(writeStamps(frame), writeStamps(confirmed));
  return frameWrites(frame, (at, stamp) => unconfirmed[at] === stamp);
};

test('each register is keyed by its record and field, and holds no user content', () => {
  const writes = {
    nodes: [{ id: 'new', createdAt: '5:0:tab', label: 'Private label', labelAt: '5:0:tab' }],
    edges: [{ from: 'root', to: 'new', addedAt: '5:0:tab' }],
  };
  assert.deepEqual(writeStamps(writes), {
    [key('nodes', 'new', 'createdAt')]: '5:0:tab',
    [key('nodes', 'new', 'labelAt')]: '5:0:tab',
    [key('edges', ['root', 'new'], 'addedAt')]: '5:0:tab',
  });
});

for (const [name, confirmed, expected] of [
  ['unconfirmed', {}, { nodes: [{ id: 'a', labelAt: '5:0:r', label: 'A' }] }],
  ['equal confirmation', { nodes: [{ id: 'a', labelAt: '5:0:r' }] }, { nodes: [] }],
  ['newer confirmation', { nodes: [{ id: 'a', labelAt: '6:0:r' }] }, { nodes: [] }],
  ['older confirmation', { nodes: [{ id: 'a', labelAt: '4:0:r' }] }, { nodes: [{ id: 'a', labelAt: '5:0:r', label: 'A' }] }],
  ['confirmation of another register', { nodes: [{ id: 'other', labelAt: '9:0:r' }] }, { nodes: [{ id: 'a', labelAt: '5:0:r', label: 'A' }] }],
]) {
  test(`a register is unsent exactly while no confirmation covers it: ${name}`, () => {
    assert.deepEqual(unsent({ nodes: [{ id: 'a', label: 'A', labelAt: '5:0:r' }] }, confirmed), expected);
  });
}

test('the title, each direction of an edge and each mark are registers of their own, even at one stamp', () => {
  const frame = {
    title: { v: 'Tree', at: '7:0:r' },
    edges: [{ from: 'a', to: 'b', addedAt: '7:0:r' }, { from: 'b', to: 'a', addedAt: '7:0:r' }],
    marks: [{ node: 'a', status: 'complete', at: '7:0:r', markedAt: 7 }],
  };
  assert.deepEqual(unsent(frame, { edges: [frame.edges[0]] }), { title: frame.title, edges: [frame.edges[1]], marks: frame.marks });
  assert.deepEqual(unsent(frame, frame), { edges: [], marks: [] });
});

test('an unconfirmed genesis register is unsent', () => {
  const frame = { nodes: [{ id: 'root', createdAt: GENESIS_STAMP }] };
  assert.deepEqual(unsent(frame, {}), frame);
  assert.deepEqual(writeStamps(unsent(frame, {})), unconfirmedStamps(writeStamps(frame), {}));
});

test('the guide is its own register, apart from a title written at the same stamp', () => {
  const frame = { title: { v: 'Sail', at: '7:0:r' }, guide: { v: 'One step a week.', at: '7:0:r' }, nodes: [] };
  assert.deepEqual(writeStamps(frame), { [key('title', '', 'at')]: '7:0:r', [key('guide', '', 'at')]: '7:0:r' });
  assert.deepEqual(unsent(frame, { title: frame.title }), { guide: frame.guide, nodes: [] });
});

test('the tree a node opens is a register like any other: unconfirmed it is unsent, confirmed it is not', () => {
  const held = { nodes: [{ id: 'sail', label: 'Learn to sail', labelAt: '5:0:tab', opens: 't_sail', opensAt: '9:0:tab' }] };
  const confirmedWithoutThePointer = { nodes: [{ id: 'sail', label: 'Learn to sail', labelAt: '5:0:tab' }] };
  assert.deepEqual(writeStamps(held), { [key('nodes', 'sail', 'labelAt')]: '5:0:tab', [key('nodes', 'sail', 'opensAt')]: '9:0:tab' });
  assert.deepEqual(unsent(held, confirmedWithoutThePointer), { nodes: [{ id: 'sail', opensAt: '9:0:tab', opens: 't_sail' }] });
  assert.deepEqual(unsent(held, held), { nodes: [] });
});
