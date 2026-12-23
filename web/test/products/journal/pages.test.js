import test from 'node:test';
import assert from 'node:assert/strict';

import { SyncSession } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { corpus } from '../../../src/products/journal/pages.js';
import { registry } from '../../../src/products/journal/registry.js';
import { heldReplicas } from '../../platform/sync/fakes.js';

// The corpus is the replica's written pages, oldest first, read on the device: no request, and only for the account it holds.
test('the corpus reads the replica for its own account, and makes no REST request', (t) => {
  const snapshot = { drawn: [
    { t: 'page', id: '2026-08-04', x: { body: 'better' }, f: { mood: [0], energy: [null], source: ['typed'] } },
    { t: 'page', id: '2026-08-05', x: { body: '' }, f: { mood: [6], energy: [null], source: ['typed'] } },
    { t: 'page', id: '2026-08-02', x: { body: 'slept badly' }, f: { energy: [1], source: ['spoken'] } },
  ], notices: [], loaded: true, firstPullComplete: true };
  snapshot.stored = snapshot.drawn;
  const engine = { registry, now: () => Date.parse('2026-08-05T12:00:00Z'), activeReplica: () => 'replica', activeBinding: () => 'binding',
    readMetadata: () => ({ devices: {}, confirmed: new Map(), firstPullComplete: snapshot.firstPullComplete,
      commands: [], actor: 'writer', isAnonymous: false, checkpoint: { epoch: null, cleanSeq: null } }),
    observe: () => ({ getSnapshot: () => snapshot, release() {} }), device: { activeReplica: {
    meta: { state: 'bound', account: 'A', serverOffsetMs: 0 }, confirmedRow: () => null,
  } } };
  const journal = heldReplicas(engine).of('journal');
  t.mock.method(globalThis, 'fetch', () => assert.fail('local pages used REST'));

  assert.deepEqual(corpus(journal, { account: 'A' }), { source: 'account', pages: [
    { day: '2026-08-02', body: 'slept badly', mood: null, energy: 1, source: 'spoken' },
    { day: '2026-08-04', body: 'better', mood: 0, energy: null, source: 'typed' },
  ] });
  assert.deepEqual(corpus(journal, { account: 'B' }), { pages: [], source: 'failed' }, 'another account’s pages are not this one’s');

  snapshot.firstPullComplete = false;
  assert.equal(corpus(journal, { account: 'A' }).source, 'failed', 'an account not yet read says so');
});

test('the corpus is empty and failed before the engine is ready', () => {
  const journal = new SyncSession({ product: 'journal', registry, storeName: new StoreName('journal'), base: '' });

  assert.deepEqual(corpus(journal, { account: 'A' }), { pages: [], source: 'failed' });
});
