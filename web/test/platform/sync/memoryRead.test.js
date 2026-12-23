import assert from 'node:assert/strict';
import test from 'node:test';
import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { IndexedDBStore } from '../../../src/platform/sync/store.js';
import { environment, until, tick } from './fakes.js';
import { signIn } from './signIn.js';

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

for (const seed of [1, 2, 3, 4, 5, 6]) test(`a publication after the tab's own write is the device IndexedDB holds at its revision: seed ${seed}`, async () => {
  let state = seed;
  const draw = (bound) => { state = (state * 1103515245 + 12345) % 2147483648; return state % bound; };
  const env = environment();
  const engine = await BrowserSyncEngine.open(env.options);
  engine.observe('self/probe');
  await engine.start();
  await until(() => engine.leader);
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
