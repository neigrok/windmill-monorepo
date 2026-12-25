import { setImmediate } from 'node:timers/promises';
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { registry, product } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { replaceRow } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { SyncReplicas, SyncSession } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { freshDevice, readClosure, readDevice, readRowsAtRest, seedDevice } from './device.js';
import { FakeStorage, Hold } from './storage.js';

export const tick = () => setImmediate();
export async function until(condition, limit = 100) {
  for (let i = 0; i < limit; i++) { if (await condition()) return; await tick(); }
  throw new Error('condition not reached');
}

// `engine` leads its store and the server has named its registry, as the start's own hello, due at once, asks it: what a
// test asks next goes at once.
export async function leading(engine) {
  await until(() => engine.leader);
  await engine.greet();
}

export class FakeLocks {
  constructor() { this.held = []; this.queue = []; }
  async query() { return { held: this.held.map(({ name, mode }) => ({ name, mode })), pending: this.queue.map(({ name, mode }) => ({ name, mode })) }; }
  request(name, options, callback) {
    if (typeof options === 'function') { callback = options; options = {}; }
    const { signal, mode = 'exclusive' } = options;
    return new Promise((resolve, reject) => {
      const item = { name, mode, callback, resolve, reject, signal };
      const abort = () => {
        if (!this.queue.includes(item)) return;
        this.queue.splice(this.queue.indexOf(item), 1);
        reject(new DOMException('aborted', 'AbortError'));
      };
      item.abort = abort;
      if (signal?.aborted) { reject(new DOMException('aborted', 'AbortError')); return; }
      signal?.addEventListener('abort', abort, { once: true });
      this.queue.push(item);
      this.drain();
    });
  }
  drain() {
    for (const item of [...this.queue]) {
      if (this.held.some((held) => held.name === item.name && (held.mode === 'exclusive' || item.mode === 'exclusive'))) continue;
      this.queue.splice(this.queue.indexOf(item), 1);
      item.signal?.removeEventListener('abort', item.abort);
      this.held.push(item);
      Promise.resolve().then(() => item.callback({ name: item.name, mode: item.mode })).then(item.resolve, item.reject).finally(() => {
        this.held.splice(this.held.indexOf(item), 1);
        this.drain();
      });
    }
  }
}

export class FakeChannels {
  constructor() { this.channels = new Set(); this.messages = []; }
  open = (name) => {
    const channel = { name, onmessage: null, closed: false,
      postMessage: (data) => {
        this.messages.push({ name, data: structuredClone(data) });
        for (const peer of this.channels) if (peer !== channel && peer.name === name) {
          queueMicrotask(() => { if (!peer.closed) peer.onmessage?.({ data: structuredClone(data) }); });
        }
      },
      close: () => { channel.closed = true; this.channels.delete(channel); },
    };
    this.channels.add(channel);
    return channel;
  };
}

export class FakeTimers {
  constructor() { this.time = 1000; this.next = 0; this.tasks = new Map(); }
  setTimeout = (callback, delay) => {
    const id = ++this.next;
    this.tasks.set(id, { at: this.time + Math.max(0, delay), callback });
    return id;
  };
  clearTimeout = (id) => this.tasks.delete(id);
  due() { return [...this.tasks].filter(([, task]) => task.at <= this.time).sort((a, b) => a[1].at - b[1].at); }
  advance(ms) {
    this.time += ms;
    for (const [id, task] of this.due()) if (this.tasks.delete(id)) task.callback();
  }
}

// The way to the reference server, which holds `state` and serves `account` its `product` under `registry` and `limits`; a push
// breaks at an intent `faultOf` names a fault for. `on` gives an endpoint's answers to a step, which may ask the server itself (`serve`),
// change what it said, throw, or answer null, which leaves the request unanswered until its tab aborts it; `hold` keeps each
// answer the server gave on its way.
export class FakeTransport {
  #now;
  #steps = new Map();
  #holds = new Map();

  constructor({ registry, product, now }) {
    this.#now = now;
    this.state = ServerState.empty({ epoch: 'ep-1', accounts: { A: { name: 'A' }, B: { name: 'B' } } });
    this.registry = registry;
    this.product = product;
    this.account = null;
    this.limits = CONSTANTS;
    this.faultOf = () => null;
    this.response = null;
    this.requests = [];
    this.sockets = [];
    this.busy = 0;
    // An own property: the suites outside this folder put one of their own in its place.
    this.request = (endpoint, request, options) => this.#answer(endpoint, request, options);
  }

  async serve(endpoint, request) {
    if (this.response) return this.response(endpoint, request);
    const { state, registry, product, account, limits, faultOf } = this;
    const serverNow = this.#now();
    const reading = { wall: serverNow, mono: serverNow, boot: 'test' };
    const timing = { send: reading, recv: { ...reading } };
    if (endpoint === 'hello') return { response: hello({ state, registry, account, serverTime: serverNow }), timing };

    const served = (endpoint === 'push' ? push : pull)({ state, registry, product, account, request, serverNow, limits, faultOf });
    this.state = served.state;
    return { response: served.response, timing };
  }

  // The server takes `rows`, another device's, as the newest `account`'s scope of `product` holds.
  takes(account, product, rows) {
    const key = `acct:${account}/${product}`;
    const scope = this.state.scope(key) ?? this.state.insertScope(key, { kind: 'product', owner: account });
    for (const row of rows) {
      const landed = { ...row, seq: row.seq ?? scope.seq + 1 };
      scope.digest = replaceRow(scope.digest, this.state.row(key, row.t, row.id), landed);
      scope.seq = landed.seq;
      this.state.putRow(key, landed);
    }
  }

  openLive() {
    const socket = new FakeSocket(this.account);
    this.sockets.push(socket);
    return socket;
  }

  on(endpoint, step) {
    if (step === null) this.#steps.delete(endpoint);
    else this.#steps.set(endpoint, step);
  }

  hold(endpoint, next) {
    const hold = new Hold(next);
    this.#holds.set(endpoint, hold);
    return hold;
  }

  async #answer(endpoint, request, options) {
    const serve = () => this.serve(endpoint, request);
    const step = this.#steps.get(endpoint);
    this.requests.push({ endpoint, request });
    let answer;
    this.busy += 1;
    try { answer = await (step ? step(serve, request, options) : serve()); } finally { this.busy -= 1; }
    if (answer === null) return new Promise((_, reject) => {
      options.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')));
    });
    await this.#holds.get(endpoint)?.wait();
    return answer;
  }
}

// The live socket a tab opened, served as the account whose cookie the browser held then: the test opens it, speaks for the
// server and hears what the tab `sent`.
class FakeSocket {
  constructor(servedAs) {
    this.servedAs = servedAs;
    this.readyState = 0;
    this.sent = [];
  }

  send(data) { this.sent.push(JSON.parse(data)); }
  close() { this.readyState = 3; }

  opens() {
    this.readyState = 1;
    this.onopen();
  }

  falls() {
    this.readyState = 3;
    this.onclose();
  }

  says(frame) { this.onmessage?.({ data: JSON.stringify(frame) }); }
}

// One tab's page, as its person and its browser move it.
export class FakePage {
  constructor() {
    this.reloads = 0;
    this.dialog = null;
    this.window = Object.assign(new EventTarget(), { location: { reload: () => { this.reloads += 1; } } });
    this.document = Object.assign(new EventTarget(), { visibilityState: 'visible', activeElement: null, querySelector: () => this.dialog });
  }

  show(visible = true) {
    this.document.visibilityState = visible ? 'visible' : 'hidden';
    this.document.dispatchEvent(new Event('visibilitychange'));
  }

  hide() { this.show(false); }
  suspend() { this.window.dispatchEvent(Object.assign(new Event('pagehide'), { persisted: true })); }
  restore() { this.window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true })); }
  leave() { this.window.dispatchEvent(Object.assign(new Event('pagehide'), { persisted: false })); }
}

// A browser with one tab, `page` and `storage` its own, and the server it talks to: its own, or the one behind another
// browser's `transport`. `tab` opens one more.
export function environment({ transport } = {}) {
  const indexedDB = new IDBFactory();
  const locks = new FakeLocks();
  const channels = new FakeChannels();
  const timers = new FakeTimers();
  let ids = 0;
  const newReplicaId = () => `rp_${String(++ids).padStart(32, '0')}`;
  const events = [], failures = [];
  let persisted = 0;
  transport ??= new FakeTransport({ registry, product, now: () => timers.time });

  const tabs = [];
  const newTab = () => {
    const tab = { page: new FakePage(), storage: new FakeStorage(indexedDB) };
    tabs.push(tab);
    return tab;
  };
  const { page, storage } = newTab();
  const navigator = { onLine: true, locks, storage: { persist: () => { persisted++; return Promise.resolve(true); } } };
  const options = { indexedDB: storage, keyRange: IDBKeyRange, storeName: new StoreName('test'), registry, timers, now: () => timers.time, monotonic: () => timers.time,
    navigator, window: page.window, document: page.document, leadership: { locks, channel: channels.open }, transport, newReplicaId,
    newActor: () => 'r_aaaaaaaaaaaa', draw: (bound) => Math.max(1, Math.floor(bound / 2)), boot: 'test', endSession: async () => {},
    // The store's name, which every event of one environment carries, is left out: telemetry.test.js pins it.
    telemetry: { event: (name, { rails, ...props }) => events.push({ name, props }), failure: (name) => failures.push(name) } };

  // One more tab of the same browser, over the one store: what it holds of its own is its page, its storage and its `options`.
  const tab = (own = {}) => {
    const { page, storage } = newTab();
    return { page, storage, options: { ...options, indexedDB: storage, window: page.window, document: page.document, ...own } };
  };

  const connect = (onLine) => {
    navigator.onLine = onLine;
    for (const { page } of tabs) page.window.dispatchEvent(new Event(onLine ? 'online' : 'offline'));
  };

  // Time passes by `ms` and what is due goes. It answers once nothing is due, no tab's storage is at work and the server has
  // answered, but for what the test holds back.
  const isBusy = () => transport.busy > 0 || tabs.some(({ storage }) => storage.busy > 0);
  const pass = async (ms = 0) => {
    timers.advance(ms);
    for (let turn = 0; turn < 50_000; turn++) {
      await tick();
      if (isBusy()) continue;
      if (timers.due().length === 0) return;
      timers.advance(0);
    }
    throw new Error('the tabs never came to rest');
  };

  // Does `work` with the end of each write of the first tab held back in turn, up to the one that leaves the store as
  // `reached` says: the store has committed it, and the tab has not heard so until `committed` is released.
  const heldAt = async (reached, work = () => {}) => {
    let committed = storage.hold('readwrite');
    const working = work();
    for (;;) {
      await pass();
      if (committed.waiting === 0) throw new Error('the store never came to it');
      if (reached(await readDevice(stored()))) return { working, committed };
      const heard = committed;
      committed = storage.hold('readwrite');
      heard.release();
    }
  };

  // The browser clears the store, which no tab holds open.
  const clear = () => new Promise((resolve, reject) => {
    Object.assign(indexedDB.deleteDatabase(options.storeName.database()), { onsuccess: resolve, onerror: reject, onblocked: () => reject(new Error('a tab holds the store open')) });
  });

  // Time passes from one due thing to the next until `work` is done, and answers what it answered.
  const passUntil = async (work) => {
    let done = false;
    const ended = () => { done = true; };
    work.then(ended, ended);
    for (let turn = 0; turn < 1000; turn++) {
      await pass();
      if (done) return work;

      const next = [...timers.tasks.values()].map(({ at }) => at);
      if (next.length === 0) throw new Error('nothing is due, and the work is not done');
      timers.advance(Math.min(...next) - timers.time);
    }
    throw new Error('the work was never done');
  };

  const fresh = (meta) => freshDevice(options.newReplicaId(), meta);
  const stored = () => ({ ...options, indexedDB });
  return { options, page, storage, tab, connect, isBusy, pass, passUntil, heldAt, clear, indexedDB, locks, channels, timers, transport, events, failures,
    requests: transport.requests, sockets: transport.sockets,
    fresh, device: () => readDevice(stored()), closure: () => readClosure(stored()), rowsAtRest: () => readRowsAtRest(stored()), seed: (device) => seedDevice(stored(), device),
    get persisted() { return persisted; }, get state() { return transport.state; }, set state(value) { transport.state = value; } };
}

// The device's replicas as an opened page holds them, for what reaches a product's replica through them: the one session of
// `engine`'s product, published as `snapshot` says over a ready one.
export function heldReplicas(engine, snapshot = {}) {
  const [product] = Object.keys(engine.registry.products);
  const session = new SyncSession({ product, registry: engine.registry, storeName: new StoreName(product), base: '' });
  session.engine = engine;
  session.publish({ engine, ready: true, ...snapshot });
  return new SyncReplicas([session]);
}
