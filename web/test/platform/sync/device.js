import { IndexedDBStore } from '../../../src/platform/sync/store.js';
import { Device, Replica } from '../../../../packages/api-contract/sync/reference/client/replica.js';

// The suite reads and seeds a store as the canonical device (packages/api-contract/sync/corpus/README.md, `DeviceJson`),
// through a connection of its own, so an assertion holds for whatever engine keeps that store. This file is all that names the
// store's own shape. It imports nothing of node, so a page can load it too.

// A device of one replica, `id`, for a test to write what it seeds into.
export function freshDevice(id, meta = {}) {
  const replica = Replica.fresh({ replica: id });
  Object.assign(replica.meta, meta);
  return new Device({ active: replica.id, replicas: [replica.toJSON()] });
}

// The device `options`' store holds, whether or not an engine has it open.
export async function readDevice(options) {
  const { device } = await stored(options, (store) => store.read());
  const { meta = {}, ...json } = device.toJSON();
  return new Device({ ...json, meta: lawRows(meta) });
}

// Makes `device` what `options`' store holds, before any engine opened it.
export async function seedDevice(options, device) {
  const { meta = {}, ...json } = device.toJSON();
  const seeded = new Device({ ...json, meta: storeRows(meta) });
  if (await opened(options)) throw new Error('a store is seeded before an engine opens it');

  const store = await openStore(options, () => json.active);
  try {
    await store.transact((fresh) => {
      fresh.meta = seeded.meta;
      fresh.replicas = seeded.replicas;
      fresh.activeReplica = seeded.activeReplica;
    });
  } finally { store.close(); }
}

// The closure of an account the store keeps a note of, or null. The law's `DeviceMeta` does not name it: the note is the shell's
// own once the engine runs the client library (docs/foundation/sync-client.md §11).
export async function readClosure(options) {
  const { device } = await stored(options, (store) => store.read([]));
  return device.meta.closingAccount ?? null;
}

// Every pulled row the store still holds, in a scope of the device or left over from one it let go.
export async function readRowsAtRest(options) {
  return stored(options, async ({ database }) => {
    const all = database.transaction('rows').objectStore('rows').getAll();
    await new Promise((resolve, reject) => Object.assign(all, { onsuccess: resolve, onerror: () => reject(all.error) }));
    return all.result.map(({ value }) => value);
  });
}

// What `ask` reads of the store an engine or a seed made; where there is none it makes none.
async function stored(options, ask) {
  if (!await opened(options)) throw new Error('no engine has opened this store');

  const store = await openStore(options);
  try { return await ask(store); } finally { store.close(); }
}

async function opened({ indexedDB, storeName }) {
  const databases = await indexedDB.databases();
  return databases.some(({ name }) => name === storeName.database());
}

function openStore({ indexedDB, keyRange, storeName, storeVersion }, newReplicaId) {
  return IndexedDBStore.open({ indexedDB, keyRange, name: storeName, version: storeVersion, newReplicaId });
}

// The device's own rows, whose shape is the web's until the engine runs the client library (docs/foundation/sync-client.md §12).
function lawRows({ signOut, upgradeStops, deviceCleanup, authGeneration, closingAccount, ...rows }) {
  const refused = Object.keys(upgradeStops ?? {}).at(-1)?.split(':');
  return { ...rows,
    ...(signOut ? { signOut: { holder: signOut.lock, phase: signOut.phase, ...(signOut.phase === 'flush' ? { deadline: signOut.deadline } : {}) } } : {}),
    ...(refused ? { upgradeStop: { appVersion: refused[0], schema: Number(refused[1]) } } : {}),
    ...(deviceCleanup ? { cleanupOwed: { account: deviceCleanup.previous, token: String(deviceCleanup.generation) } } : {}) };
}

function storeRows({ signOut, upgradeStop, cleanupOwed, ...rows }) {
  return { ...rows,
    ...(signOut ? { signOut: { lock: signOut.holder, phase: signOut.phase, deadline: signOut.deadline ?? 0 } } : {}),
    ...(upgradeStop ? { upgradeStops: { [`${upgradeStop.appVersion}:${upgradeStop.schema}`]: true } } : {}),
    ...(cleanupOwed ? { deviceCleanup: { previous: cleanupOwed.account, generation: Number(cleanupOwed.token) } } : {}) };
}
