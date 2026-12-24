import { frozen, sharedRows } from './store.js';
import { compareBytes } from '../../../../packages/api-contract/sync/reference/core/encoding.js';
import { jcsBytes } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { recordKey } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { undoOffers } from '../../../../packages/api-contract/sync/reference/client/hold.js';
import { effectsOf } from '../../../../packages/api-contract/sync/reference/client/projections.js';
import { noticesInScope, noticesOfProduct } from '../../../../packages/api-contract/sync/reference/client/refusal.js';
import { foldDelta, viewRecord } from '../../../../packages/api-contract/sync/reference/client/views.js';

const QUEUED = ['held', 'ready', 'sent', 'acked'];
const ENVELOPE = ['seq', 'rc', 'ru'];

// A queued entry as the observation folded it: its state, whether it belongs to or draws in the scope, the
// deltas its active effects draw there, in order, and the record keys they name.
class FoldedEntry {
  constructor(entry, scope) {
    const effects = effectsOf(entry, { active: true }).filter((effect) => effect.scope === scope);
    this.source = entry;
    this.state = entry.state;
    this.order = entry.commitOrder;
    this.held = entry.state === 'held';
    this.counted = entry.scope === scope || effects.length > 0;
    this.deltas = effects.flatMap(({ d }) => d);
    this.keys = this.deltas.map((delta) => recordKey(delta.t, delta.id));
  }

  get signature() {
    return (this.encoded ??= JSON.stringify([this.state, this.order, this.counted, this.deltas]));
  }
}

// One holder's use of an observation: its snapshot and the listeners it registered, until it releases them.
class ObservationHold {
  constructor(observation) {
    this.observation = observation;
    this.registered = new Set();
    this.released = false;
  }

  getSnapshot = () => this.observation.snapshot;

  subscribe = (listener) => {
    if (this.released) return () => {};
    const registered = (value) => listener(value);
    this.registered.add(registered);
    this.observation.listeners.add(registered);
    return () => {
      this.registered.delete(registered);
      this.observation.listeners.delete(registered);
    };
  };

  release() {
    if (this.released) return;
    this.released = true;
    for (const registered of this.registered) this.observation.listeners.delete(registered);
    this.registered.clear();
    this.observation.letGo();
  }
}

// The compareRecords order of the scope's records, each id's JCS bytes encoded once, from when a record is first
// known until it leaves the scope, and the key of each record a fold made.
class RecordOrder {
  constructor() {
    this.sortKeys = new Map();
    this.known = new WeakMap();
  }

  compare = (left, right) => {
    if (left.t !== right.t) return left.t < right.t ? -1 : 1;
    return compareBytes(left.id, right.id);
  };

  know(key, record) {
    if (!this.sortKeys.has(key)) this.sortKeys.set(key, { key, t: record.t, id: jcsBytes(record.id) });
    this.known.set(record, this.sortKeys.get(key));
  }

  knows(key) { return this.sortKeys.has(key); }

  forget(key) { this.sortKeys.delete(key); }

  // Where the record of `key` stands among `records`, which are in this order: its index, or the index it would take.
  place(records, key) {
    const sought = this.sortKeys.get(key);
    let low = 0, high = records.length;
    while (low < high) {
      const middle = (low + high) >>> 1;
      if (this.compare(this.known.get(records[middle]), sought) < 0) low = middle + 1;
      else high = middle;
    }
    return low;
  }

  keyOf(record) { return this.known.get(record)?.key; }
}

// One published list of the scope's records in record order. A fold finds the places of the records it changed and
// copies the rest between them, so the list costs what the fold changed, and a list the fold left alone is the same
// frozen array. An array is never changed once made, so `stored` holds `drawn`'s until a fold first sets them apart.
class OrderedRecords {
  constructor(order) {
    this.order = order;
    this.records = Object.freeze([]);
  }

  // `changes` maps each key the fold changed to its record in this list, or to undefined where it has none.
  apply(changes) {
    const edits = [];
    for (const [key, record] of changes) {
      if (!this.order.knows(key)) continue;
      const at = this.order.place(this.records, key);
      if (this.order.keyOf(this.records[at]) === key) edits.push({ at, key, record, replaces: true });
      else if (record) edits.push({ at, key, record, replaces: false });
    }
    if (!edits.length) return;
    const { sortKeys } = this.order;
    edits.sort((a, b) => a.at - b.at || Number(a.replaces) - Number(b.replaces) || this.order.compare(sortKeys.get(a.key), sortKeys.get(b.key)));
    const grown = edits.filter(({ replaces }) => !replaces).length - edits.filter(({ record, replaces }) => replaces && !record).length;
    const records = new Array(this.records.length + grown);
    let from = 0, to = 0;
    const copy = (until) => {
      for (; from < until; from++, to++) records[to] = this.records[from];
    };
    for (const { at, record, replaces } of edits) {
      copy(at);
      if (replaces) from++;
      if (record) records[to++] = record;
    }
    copy(this.records.length);
    this.records = Object.freeze(records);
  }

  share(other) {
    this.records = other.records;
  }
}

// What the engine publishes to its holders: a snapshot each replica publication refreshes, which lives while a hold
// is unreleased.
class Observation {
  constructor({ notify, idle }) {
    Object.assign(this, { notify, idle });
    this.holders = 0;
    this.listeners = new Set();
  }

  hold() {
    this.holders += 1;
    return new ObservationHold(this);
  }

  letGo() {
    this.holders -= 1;
    if (this.holders === 0) this.idle();
  }

  publish(snapshot) {
    this.snapshot = frozen(snapshot);
    this.notify(this.listeners);
  }
}

// One scope's drawn and stored records, kept between publications: a publication folds again only the records
// whose confirmed row changed identity or whose queued entries changed. The confirmed rows it reads are those the store
// wrote since the version it last read, when the read shares the same generation, and every row otherwise.
export class ScopeObservation extends Observation {
  constructor(scope, registry, { firstPullComplete, notify, idle }) {
    super({ notify, idle });
    Object.assign(this, { scope, registry, firstPullComplete });
    this.replicaId = null;
  }

  refresh(replica) {
    if (replica.id !== this.replicaId) {
      this.replicaId = replica.id;
      this.confirmed = new Map();
      this.share = undefined;
      this.entries = new Map();
      this.ordered = [];
      this.order = new RecordOrder();
      this.lists = { drawn: new OrderedRecords(this.order), stored: new OrderedRecords(this.order), pending: new OrderedRecords(this.order) };
      this.lists.stored.share(this.lists.drawn);
    }
    const changed = new Set();
    this.readConfirmed(replica, changed);
    this.readEntries(replica, changed);
    this.fold(changed);
    const outbox = Object.fromEntries(QUEUED.map((state) => [state, 0]));
    for (const entry of this.entries.values()) if (entry.counted) outbox[entry.state] += 1;
    this.publish({ replica: replica.id, drawn: this.lists.drawn.records, stored: this.lists.stored.records,
      pending: this.lists.pending.records, outbox,
      loaded: !Object.hasOwn(replica.confirmed, this.scope) || replica.loadedCaches?.has(`confirmed:${this.scope}`) === true,
      notices: structuredClone(noticesInScope(replica, this.registry, this.scope)),
      undoOffers: undoOffers(replica, this.scope),
      firstPullComplete: this.firstPullComplete(replica) });
  }

  readConfirmed(replica, changed) {
    const share = sharedRows(replica.confirmed, this.scope);
    const written = share?.changedSince(this.share) ?? null;
    this.share = share;
    const take = (key, row) => {
      if (this.confirmed.get(key) === row) return;
      changed.add(key);
      if (row === undefined) this.confirmed.delete(key);
      else this.confirmed.set(key, row);
    };
    if (written) {
      for (const key of written) take(key, share.row(key));
      return;
    }
    const current = replica.confirmed[this.scope] ?? {};
    for (const key of Object.keys(current)) take(key, current[key]);
    for (const key of [...this.confirmed.keys()]) if (!Object.hasOwn(current, key)) take(key, undefined);
  }

  readEntries(replica, changed) {
    const entries = new Map();
    let moved = false;
    for (const entry of replica.outbox) {
      if (!QUEUED.includes(entry.state)) continue;
      const previous = this.entries.get(entry.localId);
      if (previous?.source === entry) { entries.set(entry.localId, previous); continue; }
      const folded = new FoldedEntry(entry, this.scope);
      if (previous?.signature === folded.signature) {
        previous.source = entry;
        entries.set(entry.localId, previous);
        continue;
      }
      for (const key of [...folded.keys, ...previous?.keys ?? []]) changed.add(key);
      entries.set(entry.localId, folded);
      moved = true;
    }
    for (const [localId, previous] of this.entries) {
      if (entries.has(localId)) continue;
      for (const key of previous.keys) changed.add(key);
      moved = true;
    }
    this.entries = entries;
    if (moved) this.ordered = [...entries.values()].sort((a, b) => a.order - b.order);
  }

  fold(changed) {
    if (!changed.size) return;
    const drawn = new Map(), stored = new Map(), held = new Set(), touched = new Set();
    for (const key of changed) {
      const row = this.confirmed.get(key);
      if (!row) continue;
      const record = viewRecord(row);
      drawn.set(key, record);
      stored.set(key, record);
    }
    for (const entry of this.ordered) entry.keys.forEach((key, index) => {
      if (!changed.has(key)) return;
      touched.add(key);
      foldDelta(drawn, this.registry, entry.deltas[index]);
      if (entry.held) held.add(key);
      else foldDelta(stored, this.registry, entry.deltas[index]);
    });
    const changes = { drawn: new Map(), stored: new Map(), pending: new Map() };
    for (const key of changed) {
      const row = this.confirmed.get(key);
      const envelope = Object.fromEntries(ENVELOPE.filter((name) => row?.[name] !== undefined).map((name) => [name, row[name]]));
      const shown = (record) => record && frozen({ ...record, ...envelope });
      const drawnRecord = shown(drawn.get(key));
      const storedRecord = held.has(key) ? shown(stored.get(key)) : drawnRecord;
      for (const record of [drawnRecord, storedRecord]) if (record) this.order.know(key, record);
      changes.drawn.set(key, drawnRecord);
      changes.stored.set(key, storedRecord);
      changes.pending.set(key, touched.has(key) ? drawnRecord : undefined);
    }
    const { drawn: drawnList, stored: storedList, pending: pendingList } = this.lists;
    const alike = storedList.records === drawnList.records && [...changes.drawn].every(([key, record]) => changes.stored.get(key) === record);
    drawnList.apply(changes.drawn);
    if (alike) storedList.share(drawnList);
    else storedList.apply(changes.stored);
    pendingList.apply(changes.pending);
    for (const [key, record] of changes.drawn) if (!record && !changes.stored.get(key)) this.order.forget(key);
  }
}

// One product's notices in every scope (engine.md §7.6), each the durable notice whole: a publication keeps the snapshot
// while the replica is the same and holds the same notices, which a store read shares unchanged from one to the next.
export class ProductNotices extends Observation {
  constructor(product, registry, { notify, idle }) {
    super({ notify, idle });
    Object.assign(this, { product, registry });
    this.read = null;
  }

  refresh(replica) {
    const notices = noticesOfProduct(replica, this.registry, this.product);
    const read = this.read;
    if (read?.replica === replica.id && read.notices.length === notices.length && read.notices.every((notice, index) => notice === notices[index])) return;
    this.read = { replica: replica.id, notices };
    this.publish({ replica: replica.id, notices: structuredClone(notices) });
  }
}
