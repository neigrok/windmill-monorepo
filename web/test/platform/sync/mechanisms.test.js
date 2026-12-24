import assert from 'node:assert/strict';
import test from 'node:test';
import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { IndexedDBStore, RowsShare } from '../../../src/platform/sync/store.js';
import { Replica } from '../../../../packages/api-contract/sync/reference/client/replica.js';
import { Cursor } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { scopeDigest } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { overlayScope, productScope, Rng, row, serverState, st, treeScope } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { environment, leading, tick, until } from './fakes.js';
import { signIn } from './signIn.js';

// Mechanisms of today's engine that leave with it when the web runs the client library (docs/foundation/sync-client.md
// §9.7): rows shared by generation, a publication answered from memory, a pull chunk's hashes and its size, an engine's own
// step that breaks in a class it shares. These tests alone open an engine without its face, and go in step 12 with what
// they pin.
const open = async (env) => {
  const engine = await BrowserSyncEngine.open(env.options);
  engine.observe('self/probe');
  await engine.start();
  await leading(engine);
  return engine;
};

// Every publication a tab answers from what its own write committed must be the device a fresh connection reads from
// IndexedDB at that revision: its meta, every replica's controls (outbox, journal, inverse requests, cancellations,
// notices, device rows, cursors) and every scope's rows. A seeded walk of commits, acts with Undo, Undo and Redo of
// them, held work released, pushes answered and pulls checks each such publication against a fresh read.
const scopesOf = (device) => {
  const replica = device.activeReplica;
  return [...new Set([...Object.keys(replica.confirmed), ...Object.keys(replica.spentIds)])].map((scope) => ({ handle: replica.storageHandle, scope }));
};
const whole = ({ device, revision }) => {
  const caches = (replica) => Object.fromEntries(['confirmed', 'spentIds'].flatMap((kind) => Object.keys(replica[kind]).sort()
    .map((scope) => [`${kind}:${scope}`, Object.fromEntries(Object.entries(replica[kind][scope]).sort())])));
  return JSON.parse(JSON.stringify({ revision, device: device.toJSON(), caches: device.replicas.map(caches) }));
};

for (const seed of [1, 2, 3]) test(`a publication after the tab's own write is the device IndexedDB holds at its revision: seed ${seed}`, async () => {
  let state = seed;
  const draw = (bound) => { state = (state * 1103515245 + 12345) % 2147483648; return state % bound; };
  const env = environment();
  const engine = await BrowserSyncEngine.open(env.options);
  engine.observe('self/probe');
  await engine.start();
  await leading(engine);
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  const opened = { count: 0 };
  const transaction = engine.store.database.transaction.bind(engine.store.database);
  engine.store.database.transaction = (stores, mode, options) => { opened.count++; return transaction(stores, mode, options); };
  const compared = [];
  const read = engine.store.read.bind(engine.store);
  engine.store.read = async (scopes, options = {}) => {
    const before = opened.count;
    const answer = await read(scopes, options);
    if (options.committed === undefined || opened.count !== before) return answer;
    const fresh = await IndexedDBStore.open({ indexedDB: env.indexedDB, keyRange: env.options.keyRange, name: env.options.storeName, newReplicaId: () => assert.fail('initialized') });
    try {
      const stored = await fresh.read(scopesOf);
      if (stored.revision === answer.revision) compared.push([whole(answer), whole(stored)]);
    } finally { fresh.close(); }
    return answer;
  };
  const acts = [];
  const day = () => `2026-11-${String(10 + draw(4)).padStart(2, '0')}`;
  const steps = [
    async () => { await engine.commit('self/probe', [{ op: 'put', t: 'day', id: day(), f: { score: draw(9) } }], { hold: draw(2) === 0 }); },
    async () => {
      const id = day();
      const { outcome } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'put', t: 'day', id, f: { score: draw(9) } }], opts: { hold: draw(2) === 0 } }],
        { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore',
          targets: [{ target: { scope: 'self/probe', t: 'day', id, slot: { kind: 'field', name: 'score' } }, defaultValue: 0 }] }] }] } });
      if (outcome?.gestureId) acts.push(outcome.gestureId);
    },
    async () => {
      if (!acts.length) return;
      const answer = await engine.requestInverse(acts[draw(acts.length)]).catch(() => null);
      if (answer?.inverseActId) acts.push(answer.inverseActId);
    },
    async () => { engine.kick(); for (let k = 0; k < 30; k++) { env.timers.advance(100); await tick(); } },
    async () => { env.timers.advance(1000 + draw(5000)); for (let k = 0; k < 10; k++) await tick(); },
  ];
  for (let step = 0; step < 80; step++) await steps[draw(steps.length)]();
  for (let k = 0; k < 20; k++) { env.timers.advance(0); await tick(); }
  assert.ok(compared.length >= 20, `only ${compared.length} publications compared`);
  for (const [memory, stored] of compared) assert.deepEqual(memory, stored);
  engine.close();
});

// Of the first twenty seeds, 1, 9, 13, 16 and 19 alone tell later commits undone in the wrong order.
for (const seed of [1, 9, 13, 16]) test(`a read of the store first read after later commits answers the version it was read at: seed ${seed}`, async () => {
  const env = environment(), peer = environment(), rng = new Rng(seed);
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001'), 'acct:A/overlay/b_00000001': overlayScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })] },
  }));
  peer.transport.request = (endpoint, request) => env.transport.request(endpoint, request);
  env.transport.account = 'A';
  const tree = 'tree/b_00000001', overlay = 'self/overlay/b_00000001';
  const names = ['oak', 'ash', 'elm', 'yew', 'fir', 'a-b', 'a', 'ab', 'z9'];
  const openBoth = async (options) => {
    const engine = await BrowserSyncEngine.open(options);
    for (const scope of [tree, overlay]) engine.observe(scope);
    await engine.start(); await leading(engine);
    return engine;
  };
  const sync = async (engine) => { engine.kick(); await engine.send(); engine.kickPull(); await engine.pull(); };
  let engine = await openBoth(env.options);
  const writer = await openBoth(peer.options);
  const reads = [];
  const scopesOf = (device) => {
    const replica = device.activeReplica;
    return [...new Set([...Object.keys(replica.confirmed), ...Object.keys(replica.spentIds)])].map((scope) => ({ handle: replica.storageHandle, scope }));
  };
  const rowsOf = (replica) => JSON.parse(JSON.stringify({ confirmed: replica.confirmed, spentIds: replica.spentIds }));
  const check = async (step) => {
    const read = (await engine.store.read(scopesOf)).device.activeReplica;
    reads.push({ step, late: (await engine.store.read(scopesOf)).device.activeReplica, rows: rowsOf(read) });
  };
  try {
    await signIn(engine, 'A'); await signIn(writer, 'A');
    await sync(engine); await sync(writer);
    const alive = (source) => source.observe(tree).getSnapshot().drawn.filter((record) => record.t === 'tag' && record.life?.[0] === 'alive').map((record) => record.id);
    const pick = (list) => list[rng.int(list.length)];
    for (let step = 0; step < 60; step++) {
      env.timers.time += 1000; peer.timers.time += 1000;
      const tags = alive(engine);
      const kind = rng.int(10);
      if (kind === 0 || tags.length < 2) await engine.commit(tree, [{ op: 'create', t: 'tag', id: pick(names), f: { label: `L${step}` } }], { hold: rng.int(3) === 0 });
      else if (kind === 1) await engine.commit(tree, [{ op: 'update', t: 'tag', id: pick(tags), f: { label: `U${step}` } }], { hold: rng.int(3) === 0 });
      else if (kind === 2) await engine.commit(tree, [{ op: 'delete', t: 'tag', id: pick(tags) }], { hold: rng.int(2) === 0 });
      else if (kind === 3) await engine.commit(tree, [{ op: 'put', t: 'link', id: [pick(tags), pick(tags)], present: rng.int(4) > 0, f: { strength: rng.int(10) } }]);
      else if (kind === 4 && rng.int(2)) await engine.commit(overlay, [{ op: 'write', t: 'mark', id: pick(tags), x: { memo: `m${step}` }, f: { done: rng.int(2) === 0 } }], { hold: rng.int(3) === 0 });
      else if (kind === 4) await engine.commit('self/probe', [], { hold: rng.int(2) === 0,
        cmd: { name: 'probe.branch', args: { parent: 'b_00000001', child: 'b_00000002', title: `B${step}` } },
        scopedPredict: [{ scope: tree, changes: [{ op: 'write', t: 'meta', id: 'meta', f: { title: `B${step}` } }] }] });
      else if (kind === 5) {
        const offers = engine.observe(tree).getSnapshot().undoOffers;
        if (offers.length) await engine.undo(offers.at(-1).id);
      } else if (kind === 6) {
        const held = engine.device.activeReplica.entries().find((entry) => entry.state === 'held');
        if (held) await engine.release(held.localId);
        await sync(engine);
      } else if (kind === 7) {
        const theirs = alive(writer);
        await writer.commit(tree, theirs.length && rng.int(2) ? [{ op: 'update', t: 'tag', id: pick(theirs), f: { label: `P${step}` } }]
          : [{ op: 'create', t: 'tag', id: pick(names), f: { label: `P${step}` } }]);
        await sync(writer); await sync(engine);
      } else if (kind === 8) { engine.close(); engine = await openBoth(env.options); }
      else { await sync(writer); await sync(engine); }
      await check(step);
      if (step % 7 === 0) for (const { step: at, late, rows } of reads.splice(0)) assert.deepEqual(rowsOf(late), rows, `step ${at}'s read, first read at step ${step}`);
    }
    assert.deepEqual(env.failures, []);
  } finally { engine.close(); writer.close(); }
});

test('a pull chunk\'s publication reads only the rows that chunk wrote, the first the scope whole, and its lists keep the records it left alone', async (t) => {
  const env = environment();
  const engine = await BrowserSyncEngine.open(env.options);
  await engine.start();
  await leading(engine);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  env.transport.response = () => new Promise(() => {});
  await engine.subscribe('tree/b1');
  const hold = engine.observe('tree/b1');
  const rows = Array.from({ length: 40 }, (_, index) => ({ t: 'tag', id: `t${String(39 - index).padStart(3, '0')}`, seq: 1, rc: 1, ru: 1,
    life: ['alive', '1:0:srv'], f: { label: [`label ${index}`, '1:0:srv'] } }));
  const page = { scope: 'tree/b1', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), more: false, seq: 1, digest: scopeDigest(rows) };
  engine.pullChunk.size = 8;
  engine.pullChunk.record = () => {};
  const read = t.mock.method(RowsShare.prototype, 'row');
  const whole = t.mock.getter(RowsShare.prototype, 'whole');
  const published = [];
  const write = engine.write.bind(engine);
  engine.write = async (...args) => {
    const before = read.mock.callCount();
    const answer = await write(...args);
    published.push({ rows: read.mock.callCount() - before, snapshot: hold.getSnapshot() });
    return answer;
  };
  await engine.storePages(engine.device.activeReplica.storageHandle, [{ cursor: null, page }]);
  assert.deepEqual(published.map(({ rows }) => rows), [0, 8, 8, 8, 8]);
  assert.equal(whole.mock.callCount(), 1);
  const ids = (records) => records.map(({ id }) => id);
  const last = published.at(-1).snapshot;
  assert.deepEqual(ids(last.drawn), rows.map(({ id }) => id).sort());
  assert.equal(last.stored, last.drawn);
  const [third, fourth] = [published[3].snapshot, published[4].snapshot];
  assert.deepEqual(ids(fourth.drawn), [...ids(third.drawn), ...rows.slice(32, 40).map(({ id }) => id)].sort());
  for (const record of third.drawn) assert.equal(fourth.drawn.find(({ id }) => id === record.id), record);
  hold.release();
  engine.close();
});

test('a pull chunk hashes the rows it brings before it takes the writer, and in the writer only a replaced row this engine has not hashed', async () => {
  const env = environment(); let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const handle = engine.device.activeReplica.storageHandle;
  const day = (index, seq) => ({ t: 'day', id: `2026-01-${String(index).padStart(2, '0')}`, seq, rc: 1, ru: seq,
    life: ['alive', '1:0:srv'], f: { score: [seq, `${seq}:0:srv`] } });
  const page = (rows, seq, held) => ({ scope: 'self/probe', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: seq }),
    more: false, seq, digest: scopeDigest(held) });
  const hashing = (engine) => {
    const hashed = new WeakSet(), counts = { before: 0, holding: 0 };
    let holding = false;
    const of = engine.rowHashes.of.bind(engine.rowHashes);
    engine.rowHashes.of = (row) => {
      if (row !== undefined && !hashed.has(row)) { hashed.add(row); counts[holding ? 'holding' : 'before'] += 1; }
      return of(row);
    };
    const write = engine.write.bind(engine);
    engine.write = (operation, change, ...rest) => write(operation, (device, ctx) => {
      holding = true;
      try { return change(device, ctx); } finally { holding = false; }
    }, ...rest);
    engine.pullChunk.size = 8;
    engine.pullChunk.record = () => {};
    return counts;
  };
  const first = Array.from({ length: 24 }, (_, index) => day(index, 1));
  const second = [...first.slice(0, 8).map((_, index) => day(index, 2)), ...first.slice(8)];
  const third = [...first.slice(0, 8).map((_, index) => day(index, 3)), ...first.slice(8)];

  let counts = hashing(engine);
  assert.deepEqual(await engine.storePages(handle, [{ cursor: null, page: page(first, 1, first) }]), ['applied']);
  assert.deepEqual(counts, { before: 24, holding: 0 });
  assert.deepEqual(await engine.storePages(handle, [{ cursor: engine.device.activeReplica.cursorOf('self/probe').cursor, page: page(second.slice(0, 8), 2, second) }]), ['applied']);
  assert.deepEqual(counts, { before: 32, holding: 0 });
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').digest, scopeDigest(second));
  engine.close();

  engine = await open(env);
  counts = hashing(engine);
  assert.deepEqual(await engine.storePages(handle, [{ cursor: engine.device.activeReplica.cursorOf('self/probe').cursor, page: page(third.slice(0, 8), 3, third) }]), ['applied']);
  assert.deepEqual(counts, { before: 8, holding: 8 });
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').digest, scopeDigest(third));
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').mismatchReset, undefined);
  engine.close();
});

test('a pull chunk sizes the next from its own write\'s hold, though another write commits while the chunk publishes', async () => {
  const env = environment(), engine = await open(env);
  try {
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    let heldMs = 5;
    const transact = engine.store.transact.bind(engine.store);
    engine.store.transact = async (...args) => {
      const answer = await transact(...args);
      return { ...answer, measurement: { ...answer.measurement, queueMs: 1, writerMs: heldMs } };
    };
    let publishing = false;
    const refresh = engine.refresh.bind(engine);
    engine.refresh = async (...args) => {
      if (publishing) { publishing = false; heldMs = 900; await engine.write(null, () => null); }
      return refresh(...args);
    };
    const recorded = [];
    engine.pullChunk.record = (taken, held) => recorded.push({ taken, held });
    const rows = Array.from({ length: 3 }, (_, index) => ({ t: 'day', id: `2026-01-0${index + 1}`, seq: 1, rc: 1, ru: 1,
      life: ['alive', '1:0:srv'], f: { score: [1, '1:0:srv'] } }));
    const page = { scope: 'self/probe', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), more: false, seq: 1,
      digest: scopeDigest(rows) };
    publishing = true;
    assert.deepEqual(await engine.storePages(engine.device.activeReplica.storageHandle, [{ cursor: null, page }]), ['applied']);
    assert.deepEqual({ recorded, publishing }, { recorded: [{ taken: 3, held: 4 }], publishing: false });
  } finally { engine.close(); }
});

test('the engine’s own release, which no caller hears, reports its broken step as storage, and a store failure once', async () => {
  const env = environment(), engine = await open(env);
  const entries = Replica.prototype.entries;
  const releaseDue = async (failures) => {
    env.timers.tasks.get(engine.holdTimer).callback();
    await until(() => env.failures.length === failures);
    for (let turn = 0; turn < 20; turn++) await tick();
  };
  try {
    await engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'secret' } }], { hold: true });
    Replica.prototype.entries = function () { throw new TypeError('a release broke'); };
    await releaseDue(1);
    Replica.prototype.entries = entries;
    assert.deepEqual(env.failures, ['storage']);
    await engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0002', f: { title: 'secret' } }], { hold: true });
    const quota = new DOMException('quota', 'QuotaExceededError');
    engine.store.transact = () => Promise.reject(quota);
    await releaseDue(2);
    assert.deepEqual(env.failures, ['storage', 'storage']);
  } finally { Replica.prototype.entries = entries; engine.close(); }
});

// The law keeps this read (sync-client.md §3.7) for a product's sweep after a sign-out, and no client asks it.
test('an account\'s replica stays on the device through a Keep, and none is there of an account that never signed in', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.finishSignOut({ choice: 'keep' });
  assert.deepEqual({ A: engine.hasReplicaOf('A'), B: engine.hasReplicaOf('B') }, { A: true, B: false });
  engine.close();
});
