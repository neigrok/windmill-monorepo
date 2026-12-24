import test from 'node:test';
import assert from 'node:assert/strict';
import React from 'react';
import { SyncReplicas, SyncSession } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { SyncReplicasContext, useSyncNotices, useSyncRecords } from '../../../src/platform/sync/react.js';
import { registry } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';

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

// `product`'s replica, its engine open and the shell settled on account A.
function settledOnA(product, engine) {
  const session = new SyncSession({ product, registry, storeName: new StoreName(product), base: '' });
  session.publish({ engine, ready: true, signedIn: true, account: 'A' });
  return session;
}

test('a room draws the records and notices of the replica the shell settled, and nothing of another account\'s while the shell catches up', () => {
  const own = boundEngine('A', 'self/journal', 'A wrote this');
  const replicas = new SyncReplicas([settledOnA('journal', own.engine)]);

  assert.deepEqual({
    records: drawn(replicas, () => useSyncRecords('journal', 'self/journal')),
    notices: drawn(replicas, () => useSyncNotices('journal')),
  }, { records: own.records, notices: own.notices });

  const another = boundEngine('B', 'self/journal', 'B wrote this');
  const caughtUp = new SyncReplicas([settledOnA('journal', another.engine)]);

  assert.deepEqual({
    records: drawn(caughtUp, () => useSyncRecords('journal', 'self/journal')),
    notices: drawn(caughtUp, () => useSyncNotices('journal')),
  }, {
    records: { replica: null, drawn: [], stored: [], pending: [], outbox: { held: 0, ready: 0, sent: 0, acked: 0 }, loaded: false,
      notices: [], undoOffers: [], firstPullComplete: false },
    notices: { replica: null, notices: [] },
  });
});

test('each product draws from its own replica, and a room with no replicas above it draws nothing', () => {
  const journal = boundEngine('A', 'self/journal', 'Journal page');
  const probe = boundEngine('A', 'self/probe', 'Probe page');
  const replicas = new SyncReplicas([settledOnA('journal', journal.engine), settledOnA('probe', probe.engine)]);

  const bodies = [
    drawn(replicas, () => useSyncRecords('journal', 'self/journal')),
    drawn(replicas, () => useSyncRecords('probe', 'self/probe')),
    drawn(null, () => useSyncRecords('journal', 'self/journal')),
  ].map((records) => records.drawn.map((row) => row.f.body));

  assert.deepEqual(bodies, [['Journal page'], ['Probe page'], []]);
  assert.throws(() => replicas.of('gym'), { message: 'gym has no replica' });
});
