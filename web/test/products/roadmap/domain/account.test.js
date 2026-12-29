import test from 'node:test';
import assert from 'node:assert/strict';
import { RoadmapTree } from '../../../../src/products/roadmap/domain/records.js';
import { RoadmapAccount } from '../../../../src/products/roadmap/domain/account.js';
import { BoardRead } from '../../../../src/products/roadmap/domain/reads.js';

test('Board uses effective opening dates and keeps unread account knowledge distinct', () => {
  const account = new RoadmapAccount([
    new RoadmapTree({ id: 'A', nodes: [{ id: 'opening' }, { id: 'ordinary' }], pointers: [{ node: 'opening', present: true, opens: 'B' }],
      marks: [{ node: 'opening', status: 'complete', outOfOrder: false, recordedAt: 9999, deviceAt: 9 },
        { node: 'ordinary', status: 'complete', outOfOrder: false, recordedAt: 1, deviceAt: 2 }] }),
    new RoadmapTree({ id: 'B', nodes: [{ id: 'b' }], marks: [{ node: 'b', status: 'complete', outOfOrder: false, recordedAt: 20, deviceAt: 10 }] }),
    new RoadmapTree({ id: 'unread', read: 'unread' }),
  ]);
  assert.deepEqual(new BoardRead(account.graph('A')).result(), {
    overall: { done: 2, total: 2 }, sort: 'roadmap', branch: null, recovery: null,
    columns: [
      { name: 'locked', count: 0, ids: [], shown: [], folded: false },
      { name: 'upNext', count: 0, ids: [], shown: [], folded: false },
      { name: 'done', count: 2, ids: ['ordinary', 'opening'], shown: ['ordinary', 'opening'], folded: false },
    ],
    cards: [
      { id: 'opening', column: 'done', needs: null, unlocks: null, unlockCount: 0 },
      { id: 'ordinary', column: 'done', needs: null, unlocks: null, unlockCount: 0 },
    ],
    revealing: null,
  });
  assert.equal(account.progress('unread'), null);
  assert.equal(account.graph('unread'), null);
  assert.equal(account.counts('unread'), null);
  assert.equal(account.graph('unknown'), null);
});

test('what to do next is the first step in Up next, as the Board orders it, on the roadmap that changed last', () => {
  const sailing = new RoadmapTree({ id: 'sailing', own: true, updatedAt: 200, meta: { title: 'Learn to sail' }, nodes: [{ id: 'knots', label: 'Tie a knot' }, { id: 'chart', label: 'Read a chart' }, { id: 'launch', label: 'Launch' }],
    edges: [{ from: 'chart', to: 'launch', present: true }], marks: [{ node: 'knots', status: 'complete', recordedAt: 1, deviceAt: 1 }] });
  const rowing = new RoadmapTree({ id: 'rowing', own: true, updatedAt: 100, meta: { title: 'Learn to row' }, nodes: [{ id: 'grip', label: 'Grip the oars' }, { id: 'pull', label: 'Pull' }, { id: 'race', label: 'Race' }],
    edges: [{ from: 'pull', to: 'race', present: true }] });

  assert.deepEqual(new RoadmapAccount([rowing, sailing]).nextUp(),
    { kind: 'step', tree: 'sailing', title: 'Learn to sail', counts: { done: 1, total: 3 }, step: { id: 'chart', label: 'Read a chart' } });
  assert.deepEqual(new RoadmapAccount([rowing]).nextUp(),
    { kind: 'step', tree: 'rowing', title: 'Learn to row', counts: { done: 0, total: 3 }, step: { id: 'pull', label: 'Pull' } });
});

test('of two roadmaps that changed at one instant the first by id goes on, and one the person only reads never does', () => {
  const tree = (id, own = true) => new RoadmapTree({ id, own, updatedAt: own ? 100 : 900, meta: { title: `Roadmap ${id}` }, nodes: [{ id: 'first', label: 'First step' }] });

  assert.equal(new RoadmapAccount([tree('b'), tree('a'), tree('shared', false)]).nextUp().tree, 'a');
  assert.deepEqual(new RoadmapAccount([tree('shared', false)]).nextUp(), { kind: 'none' });
});

test('a roadmap with every step done says so, one nobody has written is named, and one the device has not read claims nothing', () => {
  const older = new RoadmapTree({ id: 'older', own: true, updatedAt: 1, meta: { title: 'Learn to row' }, nodes: [{ id: 'grip', label: 'Grip the oars' }] });
  const newest = (input) => new RoadmapAccount([older, new RoadmapTree({ id: 'newest', own: true, updatedAt: 2, meta: { title: 'Learn to sail' }, ...input })]).nextUp();

  assert.deepEqual([
    newest({ nodes: [{ id: 'knots' }], marks: [{ node: 'knots', status: 'complete', recordedAt: 1, deviceAt: 1 }] }),
    newest({ nodes: [] }),
    newest({ read: 'unread' }),
  ], [
    { kind: 'complete', tree: 'newest', title: 'Learn to sail', counts: { done: 1, total: 1 } },
    { kind: 'stepless', tree: 'newest', title: 'Learn to sail', counts: { done: 0, total: 0 } },
    { kind: 'unread' },
  ]);
});
