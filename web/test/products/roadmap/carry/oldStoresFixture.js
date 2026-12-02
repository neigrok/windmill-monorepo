// What the last old bundle left in a browser, as fixtures/oldStores.json holds it: captured once from that bundle's own
// code, each scene a snapshot of its sync database's records and of localStorage.

import { readFileSync } from 'node:fs';

const { fixtures } = JSON.parse(readFileSync(new URL('./fixtures/oldStores.json', import.meta.url), 'utf8'));

// The snapshot `name`, each id `as` names written as the id it maps to: `{ id, records, storage }`.
export function oldStoresOf(name, as = {}) {
  if (!Object.hasOwn(fixtures, name)) throw new Error(`no old-store fixture ${name}`);
  let text = JSON.stringify(fixtures[name]);
  for (const [from, to] of Object.entries(as)) text = text.replaceAll(from, to);
  return JSON.parse(text);
}

// Plants the snapshot `name` in this page's IndexedDB and localStorage, as the old bundle wrote it there, and answers its
// roadmap's id. Its records replace those under the same ids, and its roadmaps' workspaces and undrained marks are exactly
// its own; the device index's rows join those already there. `only: 'records'` plants the sync database's records alone,
// as an old tab saving again does.
export async function plantOldStores(name, { as = {}, only = null } = {}) {
  const { id, records, storage } = oldStoresOf(name, as);
  const database = await new Promise((done, fail) => {
    const request = globalThis.indexedDB.open('windmill-sync', 1);
    request.onupgradeneeded = () => { if (!request.result.objectStoreNames.contains('trees')) request.result.createObjectStore('trees'); };
    request.onsuccess = () => done(request.result);
    request.onerror = () => fail(request.error);
  });
  await new Promise((done, fail) => {
    const transaction = database.transaction('trees', 'readwrite');
    for (const [key, value] of records) transaction.objectStore('trees').put(value, key);
    transaction.oncomplete = () => done();
    transaction.onerror = () => fail(transaction.error);
  });
  database.close();
  if (only === 'records') return id;
  const local = globalThis.window.localStorage;
  for (const [tree] of records) {
    for (const key of [`windmill:workspace:${tree}`, `windmill:progress:${tree}`]) if (!Object.hasOwn(storage, key)) local.removeItem(key);
  }
  for (const [key, value] of Object.entries(storage)) {
    if (key !== 'windmill:device-trees') local.setItem(key, value);
    else local.setItem(key, JSON.stringify({ ...JSON.parse(local.getItem(key) ?? '{}'), ...JSON.parse(value) }));
  }
  return id;
}
