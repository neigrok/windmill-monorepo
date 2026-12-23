import assert from 'node:assert/strict';
import test from 'node:test';
import { IDBFactory } from 'fake-indexeddb';
import { forgetOldStores } from '../../src/shell/oldStores.js';

// A browser's localStorage, which lists its keys as a browser's does.
function storageOf(entries) {
  const storage = { ...entries };
  Object.defineProperty(storage, 'removeItem', { value: (key) => { delete storage[key]; } });
  return storage;
}

function opened(indexedDB, name) {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(name, 1);
    request.onsuccess = () => { request.result.close(); resolve(); };
    request.onerror = () => reject(request.error);
  });
}

test('a page’s start drops what older bundles kept, the shared store, roadmap’s and journal’s own, and leaves each product’s store and every other key', async () => {
  const browser = { indexedDB: new IDBFactory(), localStorage: storageOf({ 'windmill:device-trees': '[]', 'windmill:roadmap:carry-notes': '{}',
    'windmill:workspace:t_0000000000000001': '{}', 'windmill:progress:t_0000000000000001': '{}', 'wm.journal.v2.pages.u.A': '{}', 'wm.journal.pages': '{}', 'windmill:appearance': 'night', 'windmill:view:last': '{}' }) };
  for (const name of ['wm-sync', 'windmill-sync', 'wm-sync/roadmap', 'wm-sync/gym', 'wm-sync/journal']) await opened(browser.indexedDB, name);
  const databases = async () => (await browser.indexedDB.databases()).map(({ name }) => name).sort();
  const reports = [];

  forgetOldStores({ browser, report: (...args) => reports.push(args) });
  for (let turn = 0; turn < 100 && (await databases()).length > 3; turn += 1) await new Promise((next) => setImmediate(next));

  assert.deepEqual({ databases: await databases(), keys: Object.keys(browser.localStorage), reports },
    { databases: ['wm-sync/gym', 'wm-sync/journal', 'wm-sync/roadmap'], keys: ['windmill:appearance', 'windmill:view:last'], reports: [] });
});

test('a browser that refuses its storage is told once, and the page starts', () => {
  const refused = new DOMException('storage refused', 'SecurityError');
  const reports = [];

  forgetOldStores({ browser: { get indexedDB() { throw refused; } }, report: (...args) => reports.push(args) });

  assert.deepEqual(reports, [['storage', 'old-stores', refused.stack, '/app']]);
});
