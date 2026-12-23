import { Device, Replica } from '../../../../packages/api-contract/sync/reference/client/replica.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { jcs } from '../../../../packages/api-contract/sync/reference/core/jcs.js';

const keyOf = (...parts) => jcs(parts);
const HEAD = keyOf('head');
const caches = ['confirmed', 'spentIds', 'staging'];
const json = (value) => ({ text: JSON.stringify(value), value });
const equal = (left, right) => left.text === right.text || (left.text.length === right.text.length && jcs(left.value) === jcs(right.value));

export function frozen(value) {
  if (value === null || typeof value !== 'object' || Object.isFrozen(value)) return value;
  Object.freeze(value);
  for (const item of Object.values(value)) frozen(item);
  return value;
}

// A sliced step's size, from how long the last four held the writer: the next takes what fits the aim, half of
// WRITER_SLICE_MS, at the dearest a row of those four held it, and at most twice the last size. An IndexedDB commit can
// wait on work the steps before it left, so one cheap step does not double the next. A transaction's own cost can pass
// the aim with a handful of rows, so a step never shrinks below the size it started at, and a step of fewer rows, such
// as a small pull's, tells it nothing.
export class WriterSlice {
  #perRow = [];

  constructor(size, sliceMs = CONSTANTS.WRITER_SLICE_MS) {
    this.start = this.size = size;
    this.aim = sliceMs / 2;
  }

  record(taken, heldMs) {
    if (taken < this.start) return;
    this.#perRow = [...this.#perRow.slice(-3), heldMs / taken];
    const dearest = Math.max(...this.#perRow);
    const fitting = dearest > 0 ? Math.floor(this.aim / dearest) : Infinity;
    this.size = Math.max(this.start, Math.min(2 * this.size, 4096, fitting));
  }
}

class ScopeDemand extends Error {
  constructor(scope) { super('scope hydration required'); this.scope = scope; }
}

// One control record as the store last committed or read it: its key's parts and its JSON text. Readers share
// it frozen; writes share one working copy, which a write may edit in place and keeps while the record's text
// holds, so a write parses only the records that changed since the last one.
class ControlRecord {
  constructor(text, parts) { Object.assign(this, { text, parts }); }
  get value() { return JSON.parse(this.text); }
  get shared() { return (this.frozen ??= frozen(this.value)); }
  get working() { return (this.copy ??= this.value); }
}

// One committed version of a generation's rows. Once a later commit lands, it keeps the rows that commit replaced, so
// a share of it still answers this version.
class GenerationVersion {
  constructor(version) {
    this.version = version;
    this.next = null;
    this.replaced = null;
  }
}

class Generation {
  constructor(version, complete) {
    this.complete = complete;
    this.rows = new Map();
    this.types = new Set();
    this.head = new GenerationVersion(version);
  }

  get version() { return this.head.version; }

  get shared() { return (this.frozen ??= Object.freeze(Object.fromEntries(this.rows))); }

  rowsOf(type) { return [...this.rows].filter(([, row]) => row.t === type); }

  // Rows a read brings into a generation not yet whole; they change no version.
  set(id, row) {
    this.frozen = undefined;
    if (row === undefined) this.rows.delete(id);
    else this.rows.set(id, row);
  }

  // A committed write moves the generation to `version`; the version before keeps the rows it replaced.
  commit(version, written) {
    const head = this.head;
    head.replaced = new Map([...written.keys()].map((id) => [id, this.rows.get(id)]));
    head.next = this.head = new GenerationVersion(version);
    for (const [id, row] of written) this.set(id, row);
  }

  share() {
    return new RowsShare(this, this.head);
  }
}

// A generation's rows as one version holds them, as a read shares them: whole, made only when first read, and by key.
// It answers that version after later commits too, its rows and values exactly; the order of its keys is unspecified,
// as it is between tabs, and one read after later writes may list a key those writes deleted and wrote again last.
export class RowsShare {
  constructor(generation, at) {
    this.generation = generation;
    this.at = at;
  }

  get whole() {
    if (this.frozen) return this.frozen;
    const later = [];
    for (let node = this.at; node.next !== null; node = node.next) later.push(node.replaced);
    if (!later.length) return (this.frozen = this.generation.shared);
    const rows = { ...this.generation.shared };
    for (const replaced of later.reverse()) for (const [id, row] of replaced) {
      if (row === undefined) delete rows[id];
      else rows[id] = row;
    }
    return (this.frozen = Object.freeze(rows));
  }

  row(id) {
    for (let node = this.at; node.next !== null; node = node.next) if (node.replaced.has(id)) return node.replaced.get(id);
    return this.generation.rows.get(id);
  }

  // The ids written after `earlier` up to this version, or null when `earlier` is not an earlier share of this generation.
  changedSince(earlier) {
    if (earlier?.generation !== this.generation) return null;
    const ids = new Set();
    for (let node = earlier.at; node !== this.at; node = node.next) {
      if (node.next === null) return null;
      for (const id of node.replaced.keys()) ids.add(id);
    }
    return ids;
  }
}

// A read's caches hold their rows through a share, read as a frozen object, made when first read; assigning one
// replaces it as a plain value, as before.
const shares = new WeakMap();

function shareRows(holder, name, share) {
  if (!shares.has(holder)) shares.set(holder, new Map());
  shares.get(holder).set(name, share);
  Object.defineProperty(holder, name, { configurable: true, enumerable: true, get: () => share.whole,
    set: (value) => {
      shares.get(holder).delete(name);
      Object.defineProperty(holder, name, { configurable: true, enumerable: true, writable: true, value });
    } });
}

// The share a read placed at `holder[name]`, or undefined where a read placed rows of its own.
export function sharedRows(holder, name) {
  return shares.get(holder)?.get(name);
}

// What `selections` ask of one replica's scope: null when nothing, else whether they ask it whole and which of its keys
// and types.
function selectionOf(selections, replica, scope) {
  const selected = selections === 'all' ? [scope] : selections.filter((item) => (typeof item === 'string' ? item === scope : item.scope === scope && (!item.handle || item.handle === replica.storageHandle)));
  if (!selected.length) return null;
  return { full: selected.some((item) => typeof item === 'string' || (!item.keys && !item.type)),
    keys: [...new Set(selected.flatMap((item) => item.keys ?? []))], types: [...new Set(selected.map((item) => item.type).filter(Boolean))] };
}

// A read places a scope's rows whole as a share of the generation's current version.
function shareWhole(replica, kind, scope, generation) {
  if (kind === 'staging') shareRows(replica.staging[scope], 'rows', generation.share());
  else shareRows(replica[kind], scope, generation.share());
}

function controlsOf(device, revision) {
  const records = new Map();
  for (const replica of device.replicas) replica.storageHandle ??= replica.id;
  records.set(HEAD, { active: device.activeReplica.storageHandle, meta: device.meta, revision });
  for (const replica of device.replicas) {
    const handle = replica.storageHandle;
    records.set(keyOf('replica', handle), replica.meta);
    for (const kind of ['cursors', 'known']) for (const [scope, value] of Object.entries(replica[kind])) records.set(keyOf(kind, handle, scope), value);
    for (const [product, rows] of Object.entries(replica.device)) for (const [key, value] of Object.entries(rows)) records.set(keyOf('device', handle, product, key), value);
    for (const entry of replica.outbox) records.set(keyOf('outbox', handle, entry.localId), entry);
    replica.notices.forEach((notice, index) => records.set(keyOf('notice', handle, index), notice));
    for (const act of replica.journal) records.set(keyOf('journal', handle, act.actId), act);
    for (const request of replica.inverses) records.set(keyOf('inverse', handle, request.requestId), request);
    for (const cancellation of replica.cancellations) records.set(keyOf('cancellation', handle, cancellation.inverseActId), cancellation);
  }
  return records;
}

function deviceOf(controls, { shared }) {
  const valueFrom = (record) => (shared ? record.shared : record.working);
  const head = controls.records.get(HEAD)?.value;
  if (!head) return null;
  const replicas = new Map();
  for (const record of controls.records.values()) {
    const [kind, handle] = record.parts;
    if (kind !== 'replica') continue;
    const replica = new Replica({ meta: valueFrom(record) });
    replica.storageHandle = handle;
    replica.cacheSizes = {};
    replica.cacheGenerations = {};
    replica.cachePointers = {};
    replica.loadedCaches = new Set();
    replicas.set(handle, replica);
  }
  for (const record of controls.records.values()) {
    const [kind, handle, scope, id] = record.parts;
    const replica = replicas.get(handle);
    if (!replica || kind === 'replica') continue;
    const value = valueFrom(record);
    if (kind === 'outbox') replica.outbox.push(value);
    else if (kind === 'notice') replica.notices[scope] = value;
    else if (kind === 'journal') replica.journal.push(value);
    else if (kind === 'inverse') replica.inverses.push(value);
    else if (kind === 'cancellation') replica.cancellations.push(value);
    else if (kind === 'cache') {
      replica[scope][id] = scope === 'staging' ? { digest: value.digest, rows: {} } : {};
      replica.cachePointers[`${scope}:${id}`] = value;
      replica.cacheGenerations[`${scope}:${id}`] = `${value.generation}:${value.version ?? 0}`;
      if (scope === 'confirmed') replica.cacheSizes[id] = value.count;
    } else if (kind === 'device') (replica.device[scope] ??= {})[id] = value;
    else if (kind === 'cursors' || kind === 'known') replica[kind][scope] = value;
  }
  for (const replica of replicas.values()) replica.outbox = replica.entries();
  const device = new Device({ replicas: [], active: null, meta: head.meta });
  device.replicas = [...replicas.values()];
  device.activeReplica = replicas.get(head.active);
  if (!device.activeReplica) throw new Error('invalid active replica');
  return { device, revision: head.revision };
}

// The device store's IndexedDB version. Raising it shuts out every older bundle: an older tab's connection closes at the
// upgrade and an older bundle's open fails, so two versions never hold the store open together (engine.md §7.8).
// Version 4 keeps cached rows under one index, `type`: generation ranges read the primary key `[generation, id]`, and
// IndexedDB's commit pays for every index entry a row writes.
export const STORE_VERSION = 4;

// What one store of the device is called: its IndexedDB database, and the locks and channel its tabs lead and talk under.
// The shared composition's store keeps the names every store had before the rails (`shared`); a rails' store carries its
// rails' name in each of them, so two stores never share a database, a lock or a channel.
export class StoreName {
  constructor(rails = null) {
    if (rails !== null && !/^[a-z][a-z0-9-]*$/.test(rails))
      throw new Error(`a store name is lowercase letters, digits and dashes: ${JSON.stringify(rails)}`);
    this.rails = rails;
  }

  static shared() {
    return new StoreName();
  }

  isShared() {
    return this.rails === null;
  }

  database() {
    return this.qualified('wm-sync');
  }

  // Every lock name carries the store's IndexedDB `version`. Two versions never hold the store open together, so a tab
  // under another version's names is one an upgrade cut off from the store: it may hold its lock forever, and no tab of
  // this version waits on it, counts it as a peer or hears it. The replica's lock names its channel too.
  locks(version) {
    return {
      start: `${this.qualified('wm-tab-start')}@${version}`,
      tab: `${this.qualified('wm-tab')}@${version}`,
      replica: (replica) => `${this.qualified('wm-sync')}@${version}:${replica}`,
    };
  }

  qualified(prefix) {
    return this.isShared() ? prefix : `${prefix}/${this.rails}`;
  }
}

// The device store did not open, for a reason its report names apart from a failing store: `store-version`, the store is
// of a newer bundle than this one; `store-upgrade`, this bundle's upgrade of an older store aborted and left it as it was.
export class StoreOpenFailure extends Error {
  constructor(operation, cause) {
    super(`sync ${operation}`, { cause });
    this.operation = operation;
  }
}

export class IndexedDBStore {
  constructor(database, keyRange, name) {
    this.database = database;
    // Its name and IndexedDB version, which the tabs sharing it lead and talk under (engine.md §7.8).
    this.name = name;
    this.version = database.version;
    this.generationRows = (generation) => keyRange.bound([generation], [generation, []]);
    this.closed = false;
    this.controls = null;
    this.generations = new Map();
    this.garbage = new Set();
    // Settles when a bundle of a newer store version opens the database: this connection closes so its upgrade runs.
    this.superseded = new Promise((resolve) => { database.onversionchange = () => { this.close(); resolve(); }; });
  }

  static async open({ indexedDB = globalThis.indexedDB, keyRange = globalThis.IDBKeyRange, name = StoreName.shared(), version = STORE_VERSION,
    newReplicaId }) {
    if (!indexedDB || !keyRange) throw new Error('sync storage unavailable');
    const database = await new Promise((resolve, reject) => {
      const request = indexedDB.open(name.database(), version);
      let abandoned = false, upgrading = false;
      request.onupgradeneeded = ({ oldVersion }) => {
        const database = request.result, transaction = request.transaction;
        transaction.onabort = () => database.close();
        if (abandoned) { transaction.abort(); return; }
        upgrading = true;
        if (oldVersion >= 2) {
          const rows = transaction.objectStore('rows');
          if (rows.indexNames.contains('generation')) rows.deleteIndex('generation');
          return;
        }
        const records = oldVersion === 0 ? database.createObjectStore('records', { keyPath: 'key' }) : transaction.objectStore('records');
        const rows = database.createObjectStore('rows', { keyPath: 'key' });
        rows.createIndex('type', 'type');
        if (oldVersion === 0) return;
        const pointers = new Map();
        const scan = records.openCursor();
        scan.onsuccess = () => {
          const cursor = scan.result;
          if (!cursor) { for (const [key, value] of pointers) records.put({ key, value }); return; }
          const [kind, handle, scope, id] = JSON.parse(cursor.key);
          if (['confirmed', 'spentIds', 'stagedRow'].includes(kind)) {
            const collection = kind === 'stagedRow' ? 'staging' : kind;
            const key = keyOf('cache', handle, collection, scope);
            const generation = keyOf(handle, collection, scope);
            const pointer = pointers.get(key) ?? { generation, count: 0 };
            pointer.count++;
            pointers.set(key, pointer);
            rows.put({ key: [generation, id], generation, type: [generation, cursor.value.value.t], value: cursor.value.value });
            cursor.delete();
          } else if (kind === 'staging') {
            const key = keyOf('cache', handle, 'staging', scope);
            const pointer = pointers.get(key) ?? { generation: keyOf(handle, 'staging', scope), count: 0 };
            pointer.digest = cursor.value.value;
            pointers.set(key, pointer);
            cursor.delete();
          }
          cursor.continue();
        };
      };
      request.onsuccess = () => {
        if (abandoned) { request.result.close(); return; }
        resolve(request.result);
      };
      request.onerror = () => {
        if (request.error?.name === 'VersionError') reject(new StoreOpenFailure('store-version', request.error));
        else if (upgrading) reject(new StoreOpenFailure('store-upgrade', request.error));
        else reject(request.error);
      };
      request.onblocked = () => { abandoned = true; reject(new Error('sync storage blocked')); };
    });
    const store = new IndexedDBStore(database, keyRange, name);
    store.reopen = () => IndexedDBStore.open({ indexedDB, keyRange, name, version, newReplicaId });
    try { await store.transact((device) => device, { initialize: newReplicaId }); return store; }
    catch (error) { store.close(); throw error; }
  }

  // A read answers every selected scope whole. Right after this store's own commit at `committed`, it answers from what
  // that commit left in memory, with no transaction, while no later commit has moved the store and memory holds each
  // selected scope whole at the version its pointer names; otherwise it reads IndexedDB.
  async read(scopes = 'all', { committed } = {}) {
    const stored = () => this.transact((device) => device, { readonly: true, scopes });
    if (this.closed || committed === undefined || this.controls?.revision !== committed) return stored();
    const { device } = deviceOf(this.controls, { shared: true });
    const selections = typeof scopes === 'function' ? scopes(device) : scopes;
    for (const replica of device.replicas) for (const kind of caches) for (const scope of Object.keys(replica[kind])) {
      const selection = selectionOf(selections, replica, scope);
      if (!selection) continue;
      const pointer = replica.cachePointers[`${kind}:${scope}`];
      const generation = this.generations.get(pointer.generation);
      if (!selection.full || !generation?.complete || generation.version !== (pointer.version ?? 0)) return stored();
      replica.loadedCaches.add(`${kind}:${scope}`);
      shareWhole(replica, kind, scope, generation);
    }
    const active = device.activeReplica.id;
    return { result: device, device, revision: committed, changed: false, previous: active, active };
  }

  generationOf(pointer) {
    const version = pointer.version ?? 0;
    const known = this.generations.get(pointer.generation);
    if (known?.version === version) return known;
    const fresh = new Generation(version, false);
    this.generations.set(pointer.generation, fresh);
    return fresh;
  }

  transact(change, { readonly = false, initialize, beforeCommit, scopes = [] } = {}) {
    if (this.closed) return Promise.reject(new Error('sync store closed'));
    const queued = performance.now();
    return new Promise((resolve, reject) => {
      const transaction = this.database.transaction(['records', 'rows'], readonly ? 'readonly' : 'readwrite', { durability: 'strict' });
      const table = transaction.objectStore('records'), rows = transaction.objectStore('rows');
      let failure, answer, started, committed = () => {}, rowReads = 0, rowWrites = 0, waiting = 0;
      const guarded = (step) => (...args) => {
        try { step(...args); } catch (error) { failure = error; transaction.abort(); }
      };
      const tracked = new WeakMap();
      let loaded, controls;

      const awaitRead = (request, accept) => {
        waiting++;
        request.onsuccess = guarded(() => {
          accept(request.result);
          if (--waiting === 0) run();
        });
      };
      const hydrate = (replica, kind, scope, { full, keys = [], types = [] }) => {
        const cache = replica[kind][scope];
        const map = kind === 'staging' ? cache.rows : cache;
        const pointer = replica.cachePointers[`${kind}:${scope}`];
        const generation = this.generationOf(pointer);
        const state = tracked.get(map);
        const place = (id, row) => { map[id] = row; state.base.set(id, row); };
        const remember = (records) => {
          for (const record of records) generation.set(record.key[1], frozen(record.value));
          rowReads += records.length;
        };
        const fill = () => {
          if (!readonly) { for (const [id, row] of generation.rows) place(id, row); return; }
          shareWhole(replica, kind, scope, generation);
        };
        if (full) {
          replica.loadedCaches.add(`${kind}:${scope}`);
          if (generation.complete) { fill(); return; }
          awaitRead(rows.getAll(this.generationRows(pointer.generation)), (records) => {
            for (const id of [...generation.rows.keys()]) generation.set(id, undefined);
            remember(records);
            generation.complete = true;
            fill();
          });
          return;
        }
        for (const type of types) {
          if (generation.complete || generation.types.has(type)) { for (const [id, row] of generation.rowsOf(type)) place(id, row); continue; }
          awaitRead(rows.index('type').getAll([pointer.generation, type]), (records) => {
            remember(records);
            generation.types.add(type);
            for (const [id, row] of generation.rowsOf(type)) place(id, row);
          });
        }
        for (const id of keys) {
          if (generation.rows.has(id)) { place(id, generation.rows.get(id)); continue; }
          if (generation.complete) continue;
          awaitRead(rows.get([pointer.generation, id]), (record) => {
            if (!record) return;
            remember([record]);
            place(id, record.value);
          });
        }
      };

      const begin = () => {
        loaded = deviceOf(controls, { shared: readonly });
        if (!loaded) {
          if (!initialize) throw new Error('sync store uninitialized');
          const replica = Replica.fresh({ replica: initialize() });
          replica.storageHandle = replica.id;
          loaded = { device: new Device({ active: replica.id, replicas: [replica.toJSON()] }), revision: 0 };
          loaded.device.activeReplica.storageHandle = replica.storageHandle;
          Object.assign(loaded.device.activeReplica, { cacheSizes: {}, cacheGenerations: {}, cachePointers: {}, loadedCaches: new Set() });
        }
        const selections = typeof scopes === 'function' ? scopes(loaded.device) : scopes;
        waiting = 1;
        for (const replica of loaded.device.replicas) for (const kind of caches) for (const [scope, cache] of Object.entries(replica[kind])) {
          const pointer = replica.cachePointers[`${kind}:${scope}`];
          tracked.set(kind === 'staging' ? cache.rows : cache, { ...pointer, base: new Map() });
          const selection = selectionOf(selections, replica, scope);
          if (selection) hydrate(replica, kind, scope, selection);
        }
        if (--waiting === 0) run();
      };

      const run = () => {
        try {
          const previous = loaded.device.activeReplica.id;
          const result = change(loaded.device, (scope) => {
            const replica = loaded.device.activeReplica;
            if (caches.some((kind) => Object.hasOwn(replica[kind], scope) && !replica.loadedCaches.has(`${kind}:${scope}`))) throw new ScopeDemand(scope);
          });
          if (result?.then) throw new Error('sync transaction callback must be synchronous');
          const persisted = readonly ? { changed: false, revision: loaded.revision } : persist();
          beforeCommit?.({ transaction, changed: persisted.changed, records: persisted.records ?? controlsOf(loaded.device, loaded.revision) });
          answer = { result, device: loaded.device, revision: persisted.revision, changed: persisted.changed, previous, active: loaded.device.activeReplica.id };
        } catch (error) {
          if (!(error instanceof ScopeDemand)) throw error;
          const replica = loaded.device.activeReplica;
          waiting = 1;
          for (const kind of caches) {
            if (Object.hasOwn(replica[kind], error.scope) && !replica.loadedCaches.has(`${kind}:${error.scope}`)) hydrate(replica, kind, error.scope, { full: true });
          }
          if (--waiting === 0) run();
        }
      };

      const persist = () => {
        const after = controlsOf(loaded.device, loaded.revision);
        const rowChanges = [];
        const alive = new Set();
        for (const replica of loaded.device.replicas) for (const kind of caches) for (const [scope, cache] of Object.entries(replica[kind])) {
          const map = kind === 'staging' ? cache.rows : cache;
          const state = tracked.get(map) ?? { generation: crypto.randomUUID(), count: 0, base: new Map(), created: true };
          const written = new Map();
          let count = state.count;
          for (const id of Object.keys(map)) {
            const old = state.base.get(id), row = map[id];
            if (old === row || (old !== undefined && equal(json(row), json(old)))) continue;
            written.set(id, frozen(row));
            count += Number(old === undefined);
          }
          for (const id of state.base.keys()) if (!Object.hasOwn(map, id)) { written.set(id, undefined); count--; }
          for (const [id, row] of written) {
            rowWrites++;
            if (row === undefined) rows.delete([state.generation, id]);
            else rows.put({ key: [state.generation, id], generation: state.generation, type: [state.generation, row.t], value: row });
          }
          const version = (state.version ?? 0) + Number(written.size > 0);
          rowChanges.push({ generation: state.generation, from: state.version ?? 0, version, created: state.created === true, written });
          alive.add(state.generation);
          after.set(keyOf('cache', replica.storageHandle, kind, scope), { generation: state.generation, count, version, ...(kind === 'staging' ? { digest: cache.digest } : {}) });
        }
        const records = new Map(), differing = [];
        for (const [key, value] of after) {
          const before = controls.records.get(key);
          const encoded = json(value);
          if (before && equal(encoded, before)) {
            if (before.copy !== value) before.copy = undefined;
            records.set(key, before);
            continue;
          }
          records.set(key, new ControlRecord(encoded.text, before?.parts ?? JSON.parse(key)));
          differing.push(key);
        }
        const removed = [...controls.records.keys()].filter((key) => !after.has(key));
        const dead = [...controls.records.values()].filter(({ parts: [kind] }) => kind === 'cache')
          .map((record) => record.shared.generation).filter((generation) => !alive.has(generation));
        const changed = rowWrites > 0 || removed.length > 0 || differing.length > 0;
        if (!changed) return { changed, revision: loaded.revision, records: after };
        const revision = loaded.revision + 1;
        after.get(HEAD).revision = revision;
        records.set(HEAD, new ControlRecord(JSON.stringify(after.get(HEAD)), JSON.parse(HEAD)));
        for (const key of removed) table.delete(key);
        for (const key of new Set([HEAD, ...differing])) table.put({ key, value: after.get(key) });
        for (const generation of dead) table.put({ key: keyOf('garbage', generation), value: generation });
        committed = () => {
          if ((this.controls?.revision ?? -1) <= revision) this.controls = { revision, records };
          for (const generation of dead) { this.generations.delete(generation); this.garbage.add(generation); }
          for (const { generation, from, version, created, written } of rowChanges) {
            const known = created ? new Generation(0, true) : this.generations.get(generation);
            if (!known || known.version !== from) {
              if (known?.version !== version) this.generations.delete(generation);
              continue;
            }
            known.commit(version, written);
            this.generations.set(generation, known);
          }
        };
        return { changed, revision, records: after };
      };

      const head = table.get(HEAD);
      head.onsuccess = guarded(() => {
        started = performance.now();
        const revision = head.result?.value.revision;
        if (head.result && this.controls?.revision === revision) { controls = this.controls; begin(); return; }
        const all = table.getAll();
        all.onsuccess = guarded(() => {
          const records = new Map(), outbox = [];
          for (const { key, value } of all.result) {
            const parts = JSON.parse(key);
            if (parts[0] === 'garbage') this.garbage.add(value);
            else if (parts[0] === 'outbox') outbox.push({ key, value, parts });
            else records.set(key, new ControlRecord(JSON.stringify(value), parts));
          }
          outbox.sort((a, b) => a.value.commitOrder - b.value.commitOrder);
          for (const { key, value, parts } of outbox) records.set(key, new ControlRecord(JSON.stringify(value), parts));
          controls = this.controls = { revision: records.get(HEAD)?.value.revision, records };
          const pointed = new Set([...records.values()].filter(({ parts: [kind] }) => kind === 'cache').map((record) => record.shared.generation));
          for (const generation of this.generations.keys()) if (!pointed.has(generation)) this.generations.delete(generation);
          begin();
        });
      });
      transaction.oncomplete = () => {
        committed();
        this.lastTransaction = { rowReads, rowWrites, queueMs: started - queued, writerMs: performance.now() - queued };
        resolve({ ...answer, measurement: this.lastTransaction });
      };
      transaction.onabort = () => {
        if (!readonly) for (const record of controls?.records.values() ?? []) record.copy = undefined;
        reject(failure ?? transaction.error ?? new Error('sync transaction aborted'));
      };
      transaction.onerror = () => { failure ??= transaction.error; };
    });
  }

  // Deletes the rows of generations no pointer names, at most `limit` of them; with none to delete it opens no transaction.
  cleanup(limit = 128) {
    if (this.closed) return Promise.reject(new Error('sync store closed'));
    if (!this.garbage.size) return Promise.resolve(0);
    return new Promise((resolve, reject) => {
      const transaction = this.database.transaction(['records', 'rows'], 'readwrite');
      const records = transaction.objectStore('records'), rows = transaction.objectStore('rows');
      const pending = [...this.garbage];
      const cleaned = [];
      let deleted = 0;
      const next = () => {
        const generation = pending.shift();
        if (generation === undefined || deleted >= limit) return;
        const remaining = limit - deleted;
        const clean = rows.getAllKeys(this.generationRows(generation), remaining);
        clean.onsuccess = () => {
          for (const key of clean.result) rows.delete(key);
          deleted += clean.result.length;
          if (clean.result.length < remaining) { records.delete(keyOf('garbage', generation)); cleaned.push(generation); }
          next();
        };
      };
      next();
      transaction.oncomplete = () => {
        for (const generation of cleaned) this.garbage.delete(generation);
        resolve(deleted);
      };
      transaction.onabort = () => reject(transaction.error ?? new Error('sync cleanup aborted'));
    });
  }

  close() { this.closed = true; this.database.close(); }
}
