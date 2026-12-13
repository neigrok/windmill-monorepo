import assert from 'node:assert/strict';
import test from 'node:test';
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import v8 from 'node:v8';
import vm from 'node:vm';
import { IndexedDBStore, STORE_VERSION, StoreName, StoreOpenFailure, WriterSlice, sharedRows } from '../../../src/platform/sync/store.js';
import { commit } from '../../../../packages/api-contract/sync/reference/client/commit.js';
import { reidentify } from '../../../../packages/api-contract/sync/reference/client/lifecycle.js';
import { registry } from './oracle-adapters/fixtures.js';
import { versionOneFixture } from './store-v1.js';

const id = 'rp_00000000000000000000000000000001';
const context = (device) => ({ registry, device, actor: 'r_aaaaaaaaaaaa', deviceNow: 100,
  nextGestureId: () => 'gesture', ended: [], events: [], newReplicaId: () => 'rp_00000000000000000000000000000002' });
const gesture = (device) => commit(device.activeReplica, context(device), 'self/probe',
  [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private words' } }], { hold: true });

test('the shared replica keeps today\'s database and lock names, and a replica of other rails shares none of them', async () => {
  const names = [StoreName.shared(), new StoreName('probe')].map((name) => {
    const locks = name.locks(4);
    return { database: name.database(), start: locks.start, tab: locks.tab, replica: locks.replica('rp_1') };
  });

  assert.deepEqual(names, [
    { database: 'wm-sync', start: 'wm-tab-start@4', tab: 'wm-tab@4', replica: 'wm-sync@4:rp_1' },
    { database: 'wm-sync/probe', start: 'wm-tab-start/probe@4', tab: 'wm-tab/probe@4', replica: 'wm-sync/probe@4:rp_1' },
  ]);

  const indexedDB = new IDBFactory();
  const shared = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => 'rp_shared' });
  const probe = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('probe'), newReplicaId: () => 'rp_probe' });
  const held = await Promise.all([shared, probe].map(async (store) => (await store.read()).device.activeReplica.id));
  const databases = (await indexedDB.databases()).map((database) => database.name).sort();

  assert.deepEqual({ held, databases }, { held: ['rp_shared', 'rp_probe'], databases: ['wm-sync', 'wm-sync/probe'] });
  assert.throws(() => new StoreName('Probe Rails'), { message: 'a store name is lowercase letters, digits and dashes: "Probe Rails"' });
  [shared, probe].forEach((store) => store.close());
});

test('concurrent read-and-commit transactions cannot overwrite each other', async () => {
  const first = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const stores = [first, await first.reopen()];
  await Promise.all(stores.map((store, index) => store.transact((device) => {
    const rows = device.activeReplica.deviceRows('probe');
    rows.rack = (rows.rack ?? 0) + 1;
    commit(device.activeReplica, { ...context(device), nextGestureId: () => `g${index}` }, 'self/probe',
      [{ op: 'create', t: 'card', id: `card000${index}`, f: { title: 'private words' } }]);
  })));
  const { device } = await stores[0].read();
  assert.equal(device.activeReplica.deviceRows('probe').rack, 2);
  assert.deepEqual(device.activeReplica.entries().map((entry) => entry.commitOrder), [1, 2]);
  stores.forEach((store) => store.close());
});

test('a write edits only copies the store owns: a value handed in, an aborted edit or a swapped object never reaches the next write', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const held = { label: 'kept' };
  await store.transact((device) => {
    gesture(device);
    device.activeReplica.deviceRows('probe').rack = held;
  });
  held.label = 'edited after the commit';
  const rack = (device) => device.activeReplica.deviceRows('probe').rack;
  assert.deepEqual(await store.transact((device) => structuredClone(rack(device))).then(({ result }) => result), { label: 'kept' });
  await assert.rejects(store.transact((device) => {
    device.activeReplica.outbox[0].state = 'ready';
    rack(device).label = 'aborted';
    throw new Error('abort');
  }));
  await store.transact((device) => {
    const [entry] = device.activeReplica.outbox;
    const original = structuredClone(entry);
    entry.releaseAt = -1;
    device.activeReplica.outbox = [original];
  });
  const { result } = await store.transact((device) => structuredClone({ rack: rack(device), entry: device.activeReplica.outbox[0] }));
  assert.deepEqual(result.rack, { label: 'kept' });
  assert.equal(result.entry.state, 'held');
  assert.notEqual(result.entry.releaseAt, -1);
  store.close();
  const reopened = await store.reopen();
  const { device } = await reopened.read();
  assert.deepEqual([rack(device), device.activeReplica.outbox[0].state, device.activeReplica.outbox[0].releaseAt], [{ label: 'kept' }, 'held', result.entry.releaseAt]);
  reopened.close();
});

test('re-identify keeps the replica\'s handle and its confirmed rows, through a reopen', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  await store.transact((device) => device.activeReplica.putConfirmed('self/probe',
    { t: 'card', id: 'card0001', seq: 1, rc: 1, ru: 1, life: ['alive', '1:0:srv'], born: '1:0:srv' }));
  const before = await store.read();
  await store.transact((device) => reidentify(device.activeReplica, context(device)));
  store.close();
  const after = await (await store.reopen()).read();
  assert.deepEqual([after.device.activeReplica.storageHandle, after.device.activeReplica.id], [id, 'rp_00000000000000000000000000000002']);
  assert.deepEqual(after.device.activeReplica.confirmed, before.device.activeReplica.confirmed);
});

test('throwing or asynchronous transaction callbacks persist nothing', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const before = (await store.read()).device.toJSON();
  await assert.rejects(store.transact((device) => { gesture(device); throw new Error('abort'); }));
  await assert.rejects(store.transact(async (device) => { gesture(device); }));
  assert.deepEqual((await store.read()).device.toJSON(), before);
  store.close();
});

test('reads share frozen rows, and a write that leaves a scope alone keeps its rows\' identity', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  await store.transact((device) => device.activeReplica.putConfirmed('self/probe', { t: 'card', id: 'card0001', seq: 1 }));
  const rows = (await store.read()).device.activeReplica.confirmed['self/probe'];
  assert.equal(Object.isFrozen(rows) && Object.values(rows).every(Object.isFrozen), true);
  const write = await store.transact((device) => device.activeReplica.putConfirmed('tree/b_00000001', { t: 'tag', id: 'tag00001', seq: 1 }));
  assert.equal(write.changed, true);
  assert.equal((await store.read()).device.activeReplica.confirmed['self/probe'], rows);
  const quiet = await store.transact((device) => device.activeReplica.confirmedRows('self/probe'));
  assert.deepEqual([quiet.changed, quiet.revision], [false, write.revision]);
  store.close();
});

test('a read\'s rows read as a plain frozen copy of their version, keys, values, JSON and clones, after later writes too, in no promised order', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const tag = (n, label) => ({ t: 'tag', id: `tag0000${n}`, seq: n, f: { label: [label, `${n}:0:srv`] } });
  const scope = 'tree/b_00000001';
  const write = (change) => store.transact(change, { scopes: 'all' });
  await write((device) => {
    for (const n of [1, 2, 3]) device.activeReplica.putConfirmed(scope, tag(n, 'first'));
    device.activeReplica.putConfirmed('self/probe', { t: 'card', id: 'card0001', seq: 1 });
    device.activeReplica.addSpent(scope, { t: 'tag', id: 'tag00009', born: 1, seq: 4 });
  });
  const shape = (replica) => ({
    scopes: Object.keys(replica.confirmed), spentScopes: Object.keys(replica.spentIds),
    keys: Object.keys(replica.confirmed[scope]).sort(), values: Object.values(replica.confirmed[scope]).sort((a, b) => a.id.localeCompare(b.id)),
    frozen: [replica.confirmed[scope], replica.spentIds[scope], ...Object.values(replica.confirmed[scope])].every(Object.isFrozen),
    json: JSON.parse(JSON.stringify({ confirmed: replica.confirmed, spentIds: replica.spentIds })),
    clone: structuredClone({ ...replica.confirmed, ...replica.spentIds }),
  });
  const expected = (rows) => ({
    scopes: [scope, 'self/probe'].sort(), spentScopes: [scope],
    keys: rows.map((row) => JSON.stringify([row.t, row.id])).sort(), values: [...rows].sort((a, b) => a.id.localeCompare(b.id)),
    frozen: true,
    json: { confirmed: { [scope]: Object.fromEntries(rows.map((row) => [JSON.stringify([row.t, row.id]), row])),
      'self/probe': { '["card","card0001"]': { t: 'card', id: 'card0001', seq: 1 } } },
    spentIds: { [scope]: { '["tag","tag00009"]': { t: 'tag', id: 'tag00009', born: 1, seq: 4 } } } },
    clone: { [scope]: { '["tag","tag00009"]': { t: 'tag', id: 'tag00009', born: 1, seq: 4 } },
      'self/probe': { '["card","card0001"]': { t: 'card', id: 'card0001', seq: 1 } } },
  });
  const sorted = (value) => ({ ...value, scopes: [...value.scopes].sort() });
  const first = (await store.read()).device.activeReplica;
  const changed = (await store.read()).device.activeReplica;
  await write((device) => device.activeReplica.putConfirmed(scope, tag(2, 'second')));
  const second = (await store.read()).device.activeReplica;
  await write((device) => {
    device.activeReplica.deleteConfirmed(scope, 'tag', 'tag00001');
    device.activeReplica.putConfirmed(scope, tag(4, 'third'));
  });
  const third = (await store.read()).device.activeReplica;
  await write((device) => device.activeReplica.putConfirmed(scope, tag(1, 'fourth')));
  assert.deepEqual(sorted(shape(third)), expected([tag(2, 'second'), tag(3, 'first'), tag(4, 'third')]));
  assert.deepEqual(sorted(shape(second)), expected([tag(1, 'first'), tag(2, 'second'), tag(3, 'first')]));
  assert.deepEqual(sorted(shape(first)), expected([tag(1, 'first'), tag(2, 'first'), tag(3, 'first')]));
  assert.deepEqual(sorted(shape((await store.read()).device.activeReplica)), expected([tag(2, 'second'), tag(3, 'first'), tag(4, 'third'), tag(1, 'fourth')]));
  changed.confirmed[scope] = { plain: true };
  assert.deepEqual([changed.confirmed[scope], Object.keys(changed.confirmed).includes(scope)], [{ plain: true }, true]);
  store.close();
});

test('a replica held across many writes keeps only the rows those writes replaced, never a copy of the scope per write', async () => {
  v8.setFlagsFromString('--expose-gc');
  const gc = vm.runInNewContext('gc');
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const scope = 'tree/b_00000001', rows = 4000, writes = 400;
  const tag = (n, label) => ({ t: 'tag', id: `tag${String(n).padStart(6, '0')}`, seq: n + 1, f: { label: [label, `${n + 1}:0:srv`] } });
  const write = (change) => store.transact(change, { scopes: 'all' });
  await write((device) => { for (let n = 0; n < rows; n++) device.activeReplica.putConfirmed(scope, tag(n, 'first')); });
  const held = (await store.read()).device.activeReplica;
  const settled = () => {
    store.database._rawDatabase.transactions.length = 0;
    gc();
    return process.memoryUsage().heapUsed;
  };
  const before = settled();
  for (let n = 0; n < writes; n++) {
    await write((device) => {
      if (n % 4 === 0) device.activeReplica.deleteConfirmed(scope, 'tag', tag(n).id);
      else device.activeReplica.putConfirmed(scope, tag(n, `write ${n}`));
    });
    await store.read();
    store.database._rawDatabase.transactions.length = 0;
  }
  const retained = settled() - before;
  const versions = [];
  for (let node = sharedRows(held.confirmed, scope).at; node.next !== null; node = node.next) versions.push(node.replaced.size);
  assert.deepEqual([versions.length, versions.every((size) => size === 1)], [writes, true]);
  assert.ok(retained < 4e6, `a held replica retained ${Math.round(retained / 1e6)} MB over ${writes} writes`);
  assert.deepEqual([Object.keys(held.confirmed[scope]).length, held.confirmed[scope][JSON.stringify(['tag', tag(1).id])].f.label[0]], [rows, 'first']);
  store.close();
});

test('an aborted IndexedDB commit restores every row, clock, outbox and device change after reopen', async () => {
  const indexedDB = new IDBFactory();
  let store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id });
  const before = (await store.read()).device.toJSON();
  await assert.rejects(store.transact((device) => {
    gesture(device);
    device.activeReplica.deviceRows('probe').rack = { secret: 'private words' };
  }, { beforeCommit: ({ transaction }) => transaction.abort() }));
  store.close();
  store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => assert.fail('already initialized') });
  assert.deepEqual((await store.read()).device.toJSON(), before);
  await store.transact(gesture);
  const committed = (await store.read()).device.toJSON();
  store.close();
  store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => assert.fail('already initialized') });
  assert.deepEqual((await store.read()).device.toJSON(), committed);
  assert.equal(committed.replicas[0].outbox[0].state, 'held');
  store.close();
});

test('an IndexedDB write the browser aborts after its callback succeeded, as a full disk does, leaves the next write none of its edits', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const rack = (device) => device.activeReplica.deviceRows('probe').rack;
  await store.transact((device) => {
    gesture(device);
    device.activeReplica.deviceRows('probe').rack = { label: 'kept' };
  });
  await assert.rejects(store.transact((device) => {
    device.activeReplica.outbox[0].state = 'ready';
    rack(device).label = 'aborted';
  }, { beforeCommit: ({ transaction }) => transaction.abort() }));
  const { result } = await store.transact((device) => structuredClone({ rack: rack(device), state: device.activeReplica.outbox[0].state }));
  assert.deepEqual(result, { rack: { label: 'kept' }, state: 'held' });
  store.close();
});

test('a store forgets the rows it held of a generation another tab let go', async () => {
  const indexedDB = new IDBFactory();
  const [kept, other] = await Promise.all([1, 2].map(() => IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id })));
  await kept.transact((device) => device.activeReplica.putConfirmed('self/probe', { t: 'card', id: 'card0001', seq: 1 }));
  const [generation] = kept.generations.keys();
  assert.equal((await kept.read(['self/probe'])).device.activeReplica.confirmedRows('self/probe').length, 1);
  await other.transact((device) => device.activeReplica.forgetScope('self/probe'));
  assert.deepEqual((await kept.read(['self/probe'])).device.activeReplica.confirmedRows('self/probe'), []);
  assert.equal(kept.generations.has(generation), false);
  [kept, other].forEach((store) => store.close());
});

test('a read right after the store\'s own commit answers what that commit wrote with no transaction, and reads IndexedDB once a later commit or another tab\'s scope leaves memory short', async () => {
  const indexedDB = new IDBFactory();
  const [store, other] = await Promise.all([1, 2].map(() => IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id })));
  const opened = [];
  const transaction = store.database.transaction.bind(store.database);
  store.database.transaction = (stores, mode, options) => { opened.push(mode); return transaction(stores, mode, options); };
  const card = (n) => ({ t: 'card', id: `card000${n}`, seq: 1 });
  const ids = ({ device }, scope) => device.activeReplica.confirmedRows(scope).map((row) => row.id).sort();
  const first = await store.transact((device) => device.activeReplica.putConfirmed('self/probe', card(1)));
  const remembered = await store.read('all', { committed: first.revision });
  assert.deepEqual([ids(remembered, 'self/probe'), remembered.revision, opened], [['card0001'], first.revision, ['readwrite']]);
  await store.transact((device) => device.activeReplica.putConfirmed('self/probe', card(2)));
  assert.deepEqual(ids(await store.read('all', { committed: first.revision }), 'self/probe'), ['card0001', 'card0002']);
  assert.deepEqual(opened, ['readwrite', 'readwrite', 'readonly']);
  await other.transact((device) => device.activeReplica.putConfirmed('tree/b_00000001', card(3)));
  const last = await store.transact((device) => device.activeReplica.putConfirmed('self/probe', card(4)));
  const read = await store.read('all', { committed: last.revision });
  assert.deepEqual([ids(read, 'self/probe'), ids(read, 'tree/b_00000001')], [['card0001', 'card0002', 'card0004'], ['card0003']]);
  assert.deepEqual(opened, ['readwrite', 'readwrite', 'readonly', 'readwrite', 'readonly']);
  [store, other].forEach((each) => each.close());
});

test('a cleanup with no generation to delete opens no transaction', async () => {
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: new IDBFactory(), newReplicaId: () => id });
  const opened = [];
  const transaction = store.database.transaction.bind(store.database);
  store.database.transaction = (stores, mode, options) => { opened.push(mode); return transaction(stores, mode, options); };
  assert.equal(await store.cleanup(), 0);
  await store.transact((device) => device.activeReplica.putConfirmed('self/probe', { t: 'card', id: 'card0001', seq: 1 }));
  await store.transact((device) => device.activeReplica.forgetScope('self/probe'));
  assert.equal(await store.cleanup(), 1);
  assert.equal(await store.cleanup(), 0);
  assert.deepEqual(opened, ['readwrite', 'readwrite', 'readwrite']);
  store.close();
});

test('offline storage denial fails explicitly and never replaces durable work with an empty store', async () => {
  await assert.rejects(IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: null, newReplicaId: () => id }), /unavailable/);
  await assert.rejects(IndexedDBStore.open({ indexedDB: new IDBFactory(), newReplicaId: () => id }), /unavailable/);
});

test('scoped writers read only selected rows; generation swaps and forgets do not rewrite a large cache', async (t) => {
  const indexedDB = new IDBFactory();
  const writer = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id });
  const row = (n) => ({ t: 'card', id: `card${String(n).padStart(5, '0')}`, seq: 1, rc: 1, ru: 1, born: '1:0:srv', life: ['alive', '1:0:srv'] });
  await writer.transact((device) => {
    for (let n = 0; n < 1024; n++) device.activeReplica.putConfirmed('self/probe', row(n));
    device.activeReplica.putConfirmed('tree/b_00000001', row(0));
  });
  writer.close();
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => assert.fail('already initialized') });
  const result = await store.transact((device) => {
    assert.equal(device.activeReplica.confirmedRows('self/probe').length, 1);
    assert.equal(device.activeReplica.confirmedRows('tree/b_00000001').length, 0);
    device.activeReplica.putConfirmed('self/probe', { ...row(0), seq: 2 });
  }, { scopes: [{ scope: 'self/probe', keys: ['["card","card00000"]'] }] });
  assert.equal(result.measurement.rowReads, 1);
  assert.equal(result.measurement.rowWrites, 1);
  const again = await store.transact((device) => {
    assert.deepEqual(device.activeReplica.confirmedRows('self/probe'), [{ ...row(0), seq: 2 }]);
  }, { scopes: [{ scope: 'self/probe', keys: ['["card","card00000"]'] }] });
  assert.equal(again.measurement.rowReads, 0);
  assert.equal(again.measurement.rowWrites, 0);
  await store.transact((device) => { device.activeReplica.staging['self/probe'] = { digest: 'replacement', rows: { 'card/card09999': row(9999) } }; });
  const swap = await store.transact((device) => {
    const replica = device.activeReplica;
    replica.confirmed['self/probe'] = replica.staging['self/probe'].rows;
    delete replica.staging['self/probe'];
  });
  assert.equal(swap.measurement.rowReads, 0);
  assert.equal(swap.measurement.rowWrites, 0);
  assert.deepEqual((await store.read(['self/probe'])).device.activeReplica.confirmedRows('self/probe'), [row(9999)]);
  const forgotten = await store.transact((device) => device.activeReplica.forgetScope('self/probe'));
  assert.equal(forgotten.measurement.rowReads, 0);
  assert.equal(forgotten.measurement.rowWrites, 0);
  assert.deepEqual((await store.read()).device.activeReplica.confirmedRows('self/probe'), []);
  assert.equal(await store.cleanup(128), 128);
  assert.equal((await store.read(['tree/b_00000001'])).device.activeReplica.confirmedRows('tree/b_00000001').length, 1);
  let removed = 128;
  for (let batch; (batch = await store.cleanup(128));) { assert.ok(batch <= 128); removed += batch; }
  assert.equal(removed, 1025);
  t.diagnostic(JSON.stringify({ scoped: result.measurement, swap: swap.measurement, forget: forgotten.measurement, cleanupRows: removed }));
  store.close();
});

test('an aborted staging pointer swap leaves both generations usable after reopening', async () => {
  const indexedDB = new IDBFactory();
  let store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id });
  await store.transact((device) => {
    device.activeReplica.confirmed['self/probe'] = { old: { t: 'card', id: 'old', seq: 1 } };
    device.activeReplica.staging['self/probe'] = { digest: 'new', rows: { replacement: { t: 'card', id: 'replacement', seq: 2 } } };
  });
  const before = (await store.read()).device.toJSON();
  await assert.rejects(store.transact((device) => {
    device.activeReplica.confirmed['self/probe'] = device.activeReplica.staging['self/probe'].rows;
    delete device.activeReplica.staging['self/probe'];
  }, { beforeCommit: ({ transaction }) => transaction.abort() }));
  store.close(); store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => assert.fail() });
  assert.deepEqual((await store.read()).device.toJSON(), before);
  assert.equal(await store.cleanup(), 0);
  store.close();
});

test('governing-type index reads omit unrelated product rows and preserve them on commit', async () => {
  const indexedDB = new IDBFactory();
  const writer = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id });
  await writer.transact((device) => {
    for (let n = 0; n < 100; n++) device.activeReplica.putConfirmed('self/probe', { t: 'card', id: `c${n}`, seq: 1 });
    device.activeReplica.putConfirmed('self/probe', { t: 'board', id: 'b_00000001', seq: 1 });
  });
  writer.close();
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => assert.fail('already initialized') });
  const answer = await store.transact((device) => {
    assert.deepEqual(device.activeReplica.confirmedRows('self/probe'), [{ t: 'board', id: 'b_00000001', seq: 1 }]);
    device.activeReplica.meta.authPaused = true;
  }, { scopes: [{ scope: 'self/probe', type: 'board' }] });
  assert.equal(answer.measurement.rowReads, 1);
  assert.equal(answer.measurement.rowWrites, 0);
  assert.equal((await store.read(['self/probe'])).device.activeReplica.confirmedRows('self/probe').length, 101);
  store.close();
});

for (const blocked of [false, true]) test(`every version-one row survives ${blocked ? 'an abandoned blocked open, retry' : 'migration'} and a second open`, async () => {
  const indexedDB = new IDBFactory();
  const { records, expected } = versionOneFixture();
  const database = await new Promise((resolve, reject) => {
    const request = indexedDB.open(new StoreName('migration').database(), 1);
    request.onupgradeneeded = () => request.result.createObjectStore('records', { keyPath: 'key' });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  await new Promise((resolve, reject) => {
    const transaction = database.transaction('records', 'readwrite');
    for (const record of records) transaction.objectStore('records').put(record);
    transaction.oncomplete = resolve;
    transaction.onabort = () => reject(transaction.error);
  });
  if (blocked) {
    let request, abandoned;
    const opening = IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: { open(name, version) {
      request = indexedDB.open(name, version);
      request.addEventListener('upgradeneeded', () => { abandoned = request.result; });
      return request;
    } }, name: new StoreName('migration'), newReplicaId: () => assert.fail('existing device must survive') });
    try {
      await assert.rejects(opening, /sync storage blocked/);
      const finished = new Promise((resolve) => {
        request.addEventListener('success', () => resolve('success'));
        request.addEventListener('error', () => resolve(request.error.name));
      });
      database.close();
      assert.equal(await finished, 'AbortError');
      assert.throws(() => abandoned.transaction('records'), { name: 'InvalidStateError' });
      const original = await new Promise((resolve, reject) => {
        const read = indexedDB.open(new StoreName('migration').database(), 1);
        read.onsuccess = () => resolve(read.result);
        read.onerror = () => reject(read.error);
      });
      try {
        const retained = await new Promise((resolve, reject) => {
          const transaction = original.transaction('records');
          const read = transaction.objectStore('records').getAll();
          transaction.oncomplete = () => resolve(read.result);
          transaction.onabort = () => reject(transaction.error);
        });
        assert.deepEqual(retained, records.toSorted((a, b) => a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
      } finally { original.close(); }
    } finally { database.close(); abandoned?.close(); }
  } else database.close();
  for (let opened = 0; opened < 2; opened++) {
    const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('migration'), newReplicaId: () => assert.fail('existing device must survive') });
    try {
      assert.equal(store.database.version, 4);
      assert.deepEqual([...store.database.transaction('rows').objectStore('rows').indexNames], ['type']);
      assert.equal((await store.read([{ scope: 'self/probe', type: 'card' }])).measurement.rowReads, 12);
      assert.deepEqual((await store.read()).device.toJSON(), expected);
    } finally { store.close(); }
  }
});

test('a rejected open closes a late successful connection without initializing it', async () => {
  const indexedDB = new IDBFactory();
  const database = await new Promise((resolve, reject) => {
    const request = indexedDB.open(new StoreName('late-success').database(), 2);
    request.onupgradeneeded = () => request.result.createObjectStore('records');
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  const request = { result: database };
  try {
    const opening = IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: { open: () => request }, name: new StoreName('late-success'),
      newReplicaId: () => assert.fail('a rejected open must not initialize storage') });
    request.onblocked();
    await assert.rejects(opening, /sync storage blocked/);
    request.onsuccess();
    assert.throws(() => database.transaction('records'), { name: 'InvalidStateError' });
  } finally { database.close(); }
});

test('versionchange releases every open store so a later upgrade can complete', async () => {
  const indexedDB = new IDBFactory();
  const stores = await Promise.all([1, 2].map(() => IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, newReplicaId: () => id })));
  let upgraded;
  try {
    upgraded = await new Promise((resolve, reject) => {
      const request = indexedDB.open('wm-sync', STORE_VERSION + 1);
      request.onsuccess = () => { request.result.close(); resolve(request.result); };
      request.onerror = () => reject(request.error);
      request.onblocked = () => reject(new Error('open stores did not release their connections'));
    });
    assert.equal(upgraded.version, STORE_VERSION + 1);
    assert.deepEqual(stores.map((store) => store.closed), [true, true]);
    for (const store of stores) await assert.rejects(store.read(), /sync store closed/);
  } finally { stores.forEach((store) => store.close()); }
});

// A store of version 2 or 3 as their bundles left it: their layout, both `rows` indexes, and the records and rows this
// version writes for one gesture, which carry the same fields.
async function olderStore(older, indexes = ['generation', 'type']) {
  const indexedDB = new IDBFactory();
  const all = (database, name) => new Promise((resolve, reject) => {
    const transaction = database.transaction(name);
    const read = transaction.objectStore(name).getAll();
    transaction.oncomplete = () => resolve(read.result);
    transaction.onabort = () => reject(transaction.error);
  });
  const source = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('source'), newReplicaId: () => id });
  await source.transact(gesture);
  const expected = (await source.read()).device.toJSON();
  const stored = { records: await all(source.database, 'records'), rows: await all(source.database, 'rows') };
  source.close();
  const database = await new Promise((resolve, reject) => {
    const request = indexedDB.open(new StoreName('upgrade').database(), older);
    request.onupgradeneeded = () => {
      request.result.createObjectStore('records', { keyPath: 'key' });
      const rows = request.result.createObjectStore('rows', { keyPath: 'key' });
      for (const index of indexes) rows.createIndex(index, index);
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  await new Promise((resolve, reject) => {
    const transaction = database.transaction(['records', 'rows'], 'readwrite');
    for (const record of stored.records) transaction.objectStore('records').put(record);
    for (const row of stored.rows) transaction.objectStore('rows').put(row);
    transaction.oncomplete = resolve;
    transaction.onabort = () => reject(transaction.error);
  });
  const contents = async (connection) => ({ version: connection.version,
    indexes: [...connection.transaction('rows').objectStore('rows').indexNames], records: await all(connection, 'records'), rows: await all(connection, 'rows') });
  return { indexedDB, database, expected, stored, contents };
}

for (const older of [2, 3]) test(`a version-${older} store upgrades to four by dropping the generation index, every record and row kept; its open tab closes, and its bundle's open is refused`, async () => {
  const { indexedDB, database, expected, stored, contents } = await olderStore(older);
  let olderClosed = false;
  database.onversionchange = () => { olderClosed = true; database.close(); };
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('upgrade'), newReplicaId: () => assert.fail('existing device must survive') });
  try {
    assert.equal(olderClosed, true);
    assert.deepEqual(await contents(store.database), { version: 4, indexes: ['type'], ...stored });
    assert.deepEqual((await store.read()).device.toJSON(), expected);
    await assert.rejects(IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('upgrade'), version: older, newReplicaId: () => assert.fail('a refused open must not initialize storage') }),
      (error) => error instanceof StoreOpenFailure && error.operation === 'store-version' && error.cause.name === 'VersionError');
    assert.deepEqual(await contents(store.database), { version: 4, indexes: ['type'], ...stored });
  } finally { store.close(); }
});

test('a version-3 store already without the generation index upgrades to four, every record and row kept', async () => {
  const { indexedDB, database, expected, stored, contents } = await olderStore(3, ['type']);
  database.close();
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('upgrade'), newReplicaId: () => assert.fail('existing device must survive') });
  try {
    assert.deepEqual(await contents(store.database), { version: 4, indexes: ['type'], ...stored });
    assert.deepEqual((await store.read()).device.toJSON(), expected);
  } finally { store.close(); }
});

test('an aborted upgrade fails as store-upgrade and leaves the older store whole, and the next open upgrades it', async () => {
  const { indexedDB, database, expected, stored, contents } = await olderStore(3);
  database.close();
  const interrupted = { open(name, version) {
    const request = indexedDB.open(name, version);
    request.addEventListener('upgradeneeded', () => {
      const transaction = request.transaction;
      transaction.objectStore('records').count().onsuccess = () => transaction.abort();
    });
    return request;
  } };
  await assert.rejects(IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB: interrupted, name: new StoreName('upgrade'), newReplicaId: () => assert.fail('existing device must survive') }),
    (error) => error instanceof StoreOpenFailure && error.operation === 'store-upgrade' && error.cause.name === 'AbortError');
  const retained = await new Promise((resolve, reject) => {
    const request = indexedDB.open(new StoreName('upgrade').database());
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try { assert.deepEqual(await contents(retained), { version: 3, indexes: ['generation', 'type'], ...stored }); }
  finally { retained.close(); }
  const store = await IndexedDBStore.open({ keyRange: IDBKeyRange, indexedDB, name: new StoreName('upgrade'), newReplicaId: () => assert.fail('existing device must survive') });
  try {
    assert.deepEqual(await contents(store.database), { version: 4, indexes: ['type'], ...stored });
    assert.deepEqual((await store.read()).device.toJSON(), expected);
  } finally { store.close(); }
});

test('a writer slice takes what fits half the slice at the dearest row of its last four steps, at most twice its last size and never below its start', () => {
  const slice = new WriterSlice(64);
  const steps = [[64, 2], [128, 0], [256, 6.25], [400, 50], [100, 5], [100, 5], [100, 5], [100, 5], [64, 400], [0, 400]];
  const sizes = steps.map(([taken, heldMs]) => {
    slice.record(taken, heldMs);
    return slice.size;
  });
  assert.deepEqual(sizes, [128, 256, 400, 100, 100, 100, 100, 200, 64, 64]);
  const cheap = Array.from({ length: 10 }, () => {
    slice.record(slice.size, 1);
    return slice.size;
  });
  assert.deepEqual(cheap, [64, 64, 64, 128, 256, 512, 800, 1600, 3200, 4096]);
});

test('a writer slice learns nothing from a step of fewer rows than its start, such as a small pull between two large ones', () => {
  const slice = new WriterSlice(64);
  const steps = [[64, 0.5], [128, 1], [256, 2], [3, 8], [512, 4], [1024, 8]];
  const sizes = steps.map(([taken, heldMs]) => {
    slice.record(taken, heldMs);
    return slice.size;
  });
  assert.deepEqual(sizes, [128, 256, 512, 512, 1024, 1600]);
});
