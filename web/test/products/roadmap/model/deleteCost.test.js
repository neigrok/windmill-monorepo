import test from 'node:test';
import assert from 'node:assert/strict';

import { deleteCost } from '../../../../src/products/roadmap/model/deleteCost.js';

test('a tree no step elsewhere opens, and a device that cannot say, have nothing more to say', () => {
  assert.equal(deleteCost([], { untitled: 'Untitled roadmap' }), null);
  assert.equal(deleteCost(null, { untitled: 'Untitled roadmap' }), null);
});

test('each form of the line: one tree, with one step or several, two trees, and more than two, saying whether a step opens a subtree', () => {
  const opener = (treeId, title, steps, subtrees = false) => ({ treeId, title, steps, subtrees });
  const cost = (openers) => deleteCost(openers, { untitled: 'Untitled roadmap' });

  assert.deepEqual(cost([opener('t_year', 'My year', 1)]), { form: 'one', steps: 1, subtrees: false, tree: 'My year' });
  assert.deepEqual(cost([opener('t_summer', 'Summer plans', 2, true)]), { form: 'one', steps: 2, subtrees: true, tree: 'Summer plans' });
  assert.deepEqual(cost([opener('t_holidays', 'Holidays', 1), opener('t_work', 'Work', 2, true)]),
    { form: 'two', steps: 3, subtrees: true, first: 'Holidays', second: 'Work' });
  assert.deepEqual(cost([opener('t_life', 'My life', 3), opener('t_summer', 'Summer plans', 1), opener('t_coast', 'Coast trip', 2)]),
    { form: 'more', steps: 6, subtrees: false, first: 'My life', second: 'Summer plans', more: 1 });
});

test('the trees named are the first two in the order given, as the switcher’s menu lists them, then in the order read', () => {
  const openers = [{ treeId: 't_life', title: 'My life', steps: 1, subtrees: false }, { treeId: 't_year', title: 'My year', steps: 2, subtrees: false },
    { treeId: 't_coast', title: 'Coast trip', steps: 1, subtrees: false }];

  assert.deepEqual(deleteCost(openers, { untitled: 'Untitled roadmap', order: ['t_sail', 't_coast', 't_year', 't_life'] }),
    { form: 'more', steps: 4, subtrees: false, first: 'Coast trip', second: 'My year', more: 1 });
  assert.deepEqual(deleteCost(openers, { untitled: 'Untitled roadmap', order: ['t_year'] }),
    { form: 'more', steps: 4, subtrees: false, first: 'My year', second: 'My life', more: 1 });
});

test('a tree titled with nothing reads as the switcher names it, trimmed', () => {
  assert.deepEqual(deleteCost([{ treeId: 't_blank', title: '   ', steps: 1, subtrees: false }, { treeId: 't_year', title: '  My year ', steps: 1, subtrees: false }],
    { untitled: 'Untitled roadmap' }), { form: 'two', steps: 2, subtrees: false, first: 'Untitled roadmap', second: 'My year' });
});

test('a hidden tree, which has no title, is counted among the trees and never named', () => {
  const hidden = (treeId, steps) => ({ treeId, title: null, steps, subtrees: false });
  const named = (treeId, title) => ({ treeId, title, steps: 1, subtrees: false });
  const cost = (openers) => deleteCost(openers, { untitled: 'Untitled roadmap' });

  assert.deepEqual(cost([named('t_year', 'My year'), named('t_summer', 'Summer plans'), hidden('t_gone', 2)]),
    { form: 'more', steps: 4, subtrees: false, first: 'My year', second: 'Summer plans', more: 1 }, 'beyond the first two it is one of the more');
  assert.deepEqual(cost([hidden('t_gone', 1)]), { form: 'unnamed', steps: 1, subtrees: false, trees: 1 });
  assert.deepEqual(cost([named('t_year', 'My year'), hidden('t_gone', 2)]), { form: 'unnamed', steps: 3, subtrees: false, trees: 2 });
  assert.deepEqual(cost([named('t_year', 'My year'), hidden('t_gone', 1), hidden('t_lost', 1)]), { form: 'unnamed', steps: 3, subtrees: false, trees: 3 });
});
