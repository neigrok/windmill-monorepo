import assert from 'node:assert/strict';
import test from 'node:test';
import { LocalTreeRegistry } from '../../../../src/products/roadmap/persistence/LocalTreeRegistry.js';

test('an index the browser refuses reads as empty, and a stamp or a delete there keeps nothing', () => {
  const refusal = new DOMException('private storage detail', 'SecurityError');
  const registry = new LocalTreeRegistry({ getItem: () => { throw refusal; }, setItem: () => { throw refusal; } });
  assert.deepEqual(registry.entries(), {});
  assert.throws(() => registry.readRows(), (error) => error === refusal);
  registry.stampUnattributed('u_olya');
  assert.equal(registry.removeIfStill('t_sail', {}), false);
});

test('the device index reads row by row: a row that does not read is named, every other row read, and only an index that does not read throws', () => {
  const rows = { t_good: { title: 'Good', owner: null, claimed: false }, t_title: { title: 7 }, t_owner: { owner: 3 }, t_claimed: { claimed: 'yes' }, t_null: null, t_bare: { updatedAt: 1 } };
  assert.deepEqual(new LocalTreeRegistry({ getItem: () => JSON.stringify(rows) }).readRows(),
    { rows: { t_good: { title: 'Good', owner: null, claimed: false }, t_bare: { updatedAt: 1 } }, malformed: ['t_title', 't_owner', 't_claimed', 't_null'] });
  assert.deepEqual(new LocalTreeRegistry({ getItem: () => null }).readRows(), { rows: {}, malformed: [] });
  for (const value of ['{', 'null', '[]']) assert.throws(() => new LocalTreeRegistry({ getItem: () => value }).readRows());
});
