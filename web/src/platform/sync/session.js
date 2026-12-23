import { BrowserSyncEngine } from './engine.js';

// A session's snapshot before its owner opens it: no engine, and no account the shell has settled. `signedIn` stays null
// until the shell's account answer says whether someone is signed in on this document, and `account` is the id of the
// account it settled, null while there is none.
export const UNOPENED_SESSION = Object.freeze({ engine: null, ready: false, signedIn: null, account: null, online: true, error: false });

// One replica of the device, for the `products` it serves. The rest is its rails, as a product declares them: the
// composition's `registry`, the `storeName` of its store, the `base` it syncs under, and the `pushedReplicaKey` under which
// `/v1/me` names the replica the account's session last pushed for there. Its owner, the shell's auth provider, opens it
// with what it supplies: cookie cleanup, and the products' preparation before networking starts.
export class SyncSession {
  constructor({ registry, storeName, base, pushedReplicaKey, products }) {
    const strangers = products.filter((product) => !registry.products[product]);
    if (strangers.length) throw new Error(`the composition ${registry.name} has no product ${strangers.join(', ')}`);
    Object.assign(this, { registry, storeName, base, pushedReplicaKey, products });
    this.listeners = new Set();
    this.snapshot = UNOPENED_SESSION;
  }

  serves(product) {
    return this.products.includes(product);
  }

  // The account whose replica the open store holds active, or null while it holds the anon replica or is not open.
  boundAccount() {
    const meta = this.engine?.device.activeReplica.meta;
    return meta?.state === 'bound' ? meta.account : null;
  }

  bound() {
    return this.boundAccount() !== null;
  }

  subscribe = (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  getSnapshot = () => this.snapshot;
  publish(change) {
    this.snapshot = { ...this.snapshot, ...change };
    for (const listener of this.listeners) listener();
  }

  open(options) {
    if (this.opening) return this.opening;
    this.opening = (async () => {
      const engine = await BrowserSyncEngine.open({ ...options, registry: this.registry, products: this.products, storeName: this.storeName,
        base: this.base });
      this.engine = engine;
      // A page in the back/forward cache stays ready: its rooms keep the replica and its observations as they stand, and
      // the engine holds their writes until it is restored. Only a restore that fails takes the rooms down.
      engine.onEvent(({ event }) => {
        if (event === 'restored') this.publish({ ready: true, error: false, online: engine.online });
        if (event === 'restoreFailed') this.publish({ ready: false, error: true });
      });
      try {
        await options.prepare?.(engine);
        await engine.start();
        this.publish({ engine, ready: true, online: engine.online });
        this.connectivity = () => this.publish({ online: navigator.onLine !== false });
        window.addEventListener('online', this.connectivity);
        window.addEventListener('offline', this.connectivity);
        return engine;
      } catch (error) {
        engine.close();
        throw error;
      }
    })().catch((error) => {
      this.publish({ error: true });
      throw error;
    });
    return this.opening;
  }
}

// The device's replicas, one per composition it syncs, each product served by exactly one of them. Every account change
// reaches each of them, in order; the first, the `seat`, is the one the shell reads whose copy the browser shows.
export class SyncReplicas {
  constructor(sessions) {
    const products = sessions.flatMap((session) => session.products);
    const twice = products.filter((product, index) => products.indexOf(product) !== index);
    if (twice.length) throw new Error(`a product is served by one replica alone: ${[...new Set(twice)].join(', ')} by two`);
    const databases = sessions.map((session) => session.storeName.database());
    const shared = databases.filter((database, index) => databases.indexOf(database) !== index);
    if (shared.length) throw new Error(`a store holds one replica alone: ${[...new Set(shared)].join(', ')} by two`);
    this.sessions = sessions;
    this.seat = sessions[0];
    this.listeners = new Set();
    this.snapshots = Object.freeze(sessions.map((session) => session.getSnapshot()));
    for (const session of sessions) session.subscribe(() => this.republish());
  }

  of(product) {
    const session = this.sessions.find((candidate) => candidate.serves(product));
    if (!session) throw new Error(`no replica serves ${product}`);
    return session;
  }

  // The replicas whose open store holds an account's replica active, in order.
  bound() {
    return this.sessions.filter((session) => session.bound());
  }

  // What the shell settled for every replica alike: whether someone is signed in, and whose account.
  publish(change) {
    for (const session of this.sessions) session.publish(change);
  }

  // Every replica's session snapshot, in order: the same array while none changed.
  subscribe = (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  getSnapshot = () => this.snapshots;
  republish() {
    this.snapshots = Object.freeze(this.sessions.map((session) => session.getSnapshot()));
    for (const listener of this.listeners) listener();
  }
}
