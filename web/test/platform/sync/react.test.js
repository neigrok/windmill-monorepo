import test from 'node:test';
import assert from 'node:assert/strict';
import React from 'react';
import { SyncReplicas, SyncSession } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { SyncReplicasContext, useSyncNotices, useSyncRecords } from '../../../src/platform/sync/react.js';
import { registry } from '../../../src/platform/sync/schema.js';
import { registryAt } from './oracle-adapters/fixtures.js';

const { ReactCurrentDispatcher } = React.__SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED;

// One render of `hook` below `replicas` as React draws it: a store's current snapshot, a memo computed afresh.
function drawn(replicas, hook) {
  const outer = ReactCurrentDispatcher.current;
  ReactCurrentDispatcher.current = {
    useContext: (context) => (context === SyncReplicasContext ? replicas : null),
    useSyncExternalStore: (subscribe, getSnapshot) => getSnapshot(),
    useMemo: (factory) => factory(),
  };
  try { return hook(); } finally { ReactCurrentDispatcher.current = outer; }
}

// An open engine whose replica is bound to `bound`, holding one row `body` under `scope` and one notice.
function boundEngine(bound, scope, body) {
  const held = (snapshot) => ({ subscribe: () => () => {}, getSnapshot: () => snapshot, release() {} });
  const replica = Object.freeze({ state: 'bound', account: bound, binding: `["store","${bound}"]` });
  const records = Object.freeze({ replica: `rp_${bound}`, drawn: [{ t: 'page', id: '2026-11-24', f: { body } }],
    stored: [], pending: [], outbox: { held: 0, ready: 0, sent: 0, acked: 0 }, loaded: true, notices: [], undoOffers: [], firstPullComplete: true });
  const notices = Object.freeze({ replica: `rp_${bound}`, notices: [{ id: `notice:${bound}`, code: 'cap' }] });
  const engine = {
    observeEngine: () => () => {},
    getSnapshot: () => replica,
    observe: (wanted) => held(wanted === scope ? records : null),
    observeNotices: () => held(notices),
  };
  return { engine, records, notices };
}

// A replica of `registry` serving `products`, its engine open and the shell settled on account A.
function settledOnA(registry, storeName, products, engine) {
  const session = new SyncSession({ registry, storeName, base: '', products });
  session.publish({ engine, ready: true, signedIn: true, account: 'A' });
  return session;
}

test('a room draws the records and notices of the replica the shell settled, and nothing of another account\'s while the shell catches up', () => {
  const own = boundEngine('A', 'self/journal', 'A wrote this');
  const replicas = new SyncReplicas([settledOnA(registry, StoreName.shared(), ['gym', 'journal', 'roadmap'], own.engine)]);

  assert.deepEqual({
    records: drawn(replicas, () => useSyncRecords('journal', 'self/journal')),
    notices: drawn(replicas, () => useSyncNotices('journal')),
  }, { records: own.records, notices: own.notices });

  const another = boundEngine('B', 'self/journal', 'B wrote this');
  const caughtUp = new SyncReplicas([settledOnA(registry, StoreName.shared(), ['gym', 'journal', 'roadmap'], another.engine)]);

  assert.deepEqual({
    records: drawn(caughtUp, () => useSyncRecords('journal', 'self/journal')),
    notices: drawn(caughtUp, () => useSyncNotices('journal')),
  }, {
    records: { replica: null, drawn: [], stored: [], pending: [], outbox: { held: 0, ready: 0, sent: 0, acked: 0 }, loaded: false,
      notices: [], undoOffers: [], firstPullComplete: false },
    notices: { replica: null, notices: [] },
  });
});

test('each product draws from the replica that serves it, and a room with no replicas above it draws nothing', () => {
  const shared = boundEngine('A', 'self/journal', 'Shared journal page');
  const rails = boundEngine('A', 'self/probe', 'Probe rails page');
  const replicas = new SyncReplicas([
    settledOnA(registry, StoreName.shared(), ['gym', 'journal', 'roadmap'], shared.engine),
    settledOnA(registryAt(17), new StoreName('probe'), ['probe'], rails.engine),
  ]);

  const bodies = [
    drawn(replicas, () => useSyncRecords('journal', 'self/journal')),
    drawn(replicas, () => useSyncRecords('probe', 'self/probe')),
    drawn(null, () => useSyncRecords('journal', 'self/journal')),
  ].map((records) => records.drawn.map((row) => row.f.body));

  assert.deepEqual(bodies, [['Shared journal page'], ['Probe rails page'], []]);
});

test('a product is served by one replica alone, a store holds one replica alone, and a replica serves only the products its composition holds', () => {
  const shared = () => new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: ['gym', 'journal', 'roadmap'] });
  const journal = () => new SyncSession({ registry, storeName: new StoreName('journal'), base: '', products: ['journal'] });

  assert.throws(() => new SyncReplicas([shared(), journal()]), { message: 'a product is served by one replica alone: journal by two' });
  assert.throws(() => new SyncSession({ registry: registryAt(17), storeName: new StoreName('probe'), base: '', products: ['probe', 'gym'] }),
    { message: 'the composition probe has no product gym' });
  assert.throws(() => new SyncReplicas([shared()]).of('probe'), { message: 'no replica serves probe' });
  assert.throws(() => new SyncReplicas([new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: ['journal'] }),
    new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: ['gym'] })]),
  { message: 'a store holds one replica alone: wm-sync by two' });
});
