// The old web client's sync database as the carry-over reads it (roadmap-on-the-engine.md §8.2): one record per tree, each
// lane's lattice beside its server-confirmed baseline and discard epoch. The carry-over lists the records, reads one, and
// deletes one once carried; nothing writes them any more.

// A device record that does not join as a lattice: its steps cannot be known.
export class CorruptDeviceRecord extends Error {
  constructor(cause) {
    super('Device record does not join', { cause });
    this.name = 'CorruptDeviceRecord';
  }
}

// The one bounded tag a device failure reports under: the browser's own name for what failed, `corrupt` for a record that
// does not join, `other` for anything else. Never a message.
const DEVICE_FAILURES = new Set(['QuotaExceededError', 'AbortError', 'UnknownError', 'ConstraintError', 'DataError', 'DataCloneError',
  'InvalidStateError', 'NotFoundError', 'ReadOnlyError', 'TransactionInactiveError', 'VersionError', 'SecurityError', 'TimeoutError']);
export function failureTags(error) {
  if (error instanceof CorruptDeviceRecord) return { name: 'corrupt' };
  return { name: error instanceof DOMException && DEVICE_FAILURES.has(error.name) ? error.name : 'other' };
}

const DB_NAME = 'windmill-sync';
const STORE = 'trees';

export class SyncStore {
  constructor() {
    this.dbPromise = null;
  }

  db() {
    if (this.dbPromise) return this.dbPromise;
    this.dbPromise = new Promise((resolve, reject) => {
      if (typeof indexedDB === 'undefined') { reject(new Error('no IndexedDB')); return; }
      const open = indexedDB.open(DB_NAME, 1);
      open.onupgradeneeded = () => { if (!open.result.objectStoreNames.contains(STORE)) open.result.createObjectStore(STORE); };
      open.onsuccess = () => {
        const forget = () => { this.dbPromise = null; };
        open.result.onversionchange = () => { open.result.close(); forget(); };
        open.result.onclose = forget;
        resolve(open.result);
      };
      open.onerror = () => reject(open.error);
    });
    return this.dbPromise;
  }

  // One transaction over a tree's record: `work` reads what is stored and may delete it. A failure rejects with what
  // failed: `work`'s own throw, else the failing request's error, which reaches the transaction before its own `error` is
  // set.
  async transact(treeId, mode, work) {
    const db = await this.db();
    return new Promise((resolve, reject) => {
      const txn = db.transaction(STORE, mode);
      const store = txn.objectStore(STORE);
      const get = store.get(treeId);
      let answer, failure;
      get.onsuccess = () => {
        try {
          answer = work(get.result, () => store.delete(treeId));
        } catch (error) {
          failure = error;
          txn.abort();
        }
      };
      const failed = (event) => reject(failure ?? event?.target?.error ?? txn.error ?? new DOMException('The record was not read', 'AbortError'));
      txn.oncomplete = () => resolve(answer);
      txn.onerror = failed;
      txn.onabort = failed;
    });
  }

  async treeIds() {
    const db = await this.db();
    return new Promise((resolve, reject) => {
      const request = db.transaction(STORE, 'readonly').objectStore(STORE).getAllKeys();
      request.onsuccess = () => resolve(request.result ?? []);
      request.onerror = () => reject(request.error);
    });
  }

  async load(treeId) {
    const stored = await this.transact(treeId, 'readonly', (row) => row);
    return stored ? normalizeRecord(stored) : null;
  }

  async clear(treeId) {
    await this.transact(treeId, 'readwrite', (stored, remove) => remove());
  }

  // The carry-over's delete: the tree's record goes only while it is still the record `seen`, as `load` read it, so what
  // an old tab wrote since stays for the next load to carry. Answers whether it went.
  clearIfStill(treeId, seen) {
    return this.transact(treeId, 'readwrite', (stored, remove) => {
      if (!stored || JSON.stringify(normalizeRecord(stored)) !== JSON.stringify(seen)) return false;
      remove();
      return true;
    });
  }
}

function normalizeRecord(value = {}) {
  return {
    frame: value.frame ?? { nodes: [], edges: [], kinds: [] },
    progress: value.progress ?? { marks: [] },
    lastSeq: value.lastSeq ?? 0,
    epochs: { structure: value.epochs?.structure ?? 0, progress: value.epochs?.progress ?? 0 },
    confirmed: { structure: value.confirmed?.structure ?? null, progress: value.confirmed?.progress ?? null },
    ...(value.gestures ? { gestures: structuredClone(value.gestures) } : {}),
  };
}

