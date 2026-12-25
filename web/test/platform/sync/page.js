import { readDevice } from './device.js';
import { openEngine } from './face.js';
import * as registries from './registries.js';
import { FakeStorage } from './storage.js';

// The browser's own time, as engine options: it goes on where a test holds the page's (`page.clock`).
const elapsed = performance.now.bind(performance);
export const browserTime = {
  timers: { setTimeout: window.setTimeout.bind(window), clearTimeout: window.clearTimeout.bind(window) },
  monotonic: () => Math.floor(elapsed()),
};
const rest = (ms) => new Promise((resolve) => browserTime.timers.setTimeout(resolve, ms));

// `product`'s copy in the browser this page runs in, over the browser's own store `storeName`, opened as the app holds one:
// its `engine`, the `storage` under it and the `device` that store holds. It syncs with the reference server the test holds in
// its own process, which the test gives its pages as `window.serve` (`FakeTransport.serve`), and is off line, unless opened
// `online`, until `connect(true)`. `own` are engine options of the page's.
export async function openCopy({ product, storeName, online = false, ...own }) {
  const storage = new FakeStorage(indexedDB);
  const connect = (onLine) => {
    online = onLine;
    window.dispatchEvent(new Event(onLine ? 'online' : 'offline'));
  };

  const engine = await openEngine({ registry: registries[product], storeName, indexedDB: storage,
    transport: { request: (endpoint, request) => window.serve(endpoint, request), openLive: () => ({ readyState: 0, send() {}, close() {} }) },
    navigator: { get onLine() { return online && navigator.onLine; }, locks: navigator.locks, storage: navigator.storage },
    endSession: async () => {}, telemetry: { failure() {}, event() {} }, ...own });
  return { engine, storage, connect, device: () => readDevice({ indexedDB, keyRange: IDBKeyRange, storeName }) };
}

// The copy starts, and is on line until all the server holds of `scope` has come.
export async function pulled({ engine, connect }, scope) {
  connect(true);
  await engine.start();
  for (let turn = 0; !engine.pulledSinceStart(scope); turn += 1) {
    if (turn === 500) throw new Error(`the rows of ${scope} never came`);
    await rest(10);
  }
  connect(false);
}

// The device the browser's store `storeName` holds, once it is as `settled` asks.
export async function deviceOnce(storeName, settled) {
  for (let turn = 0; turn < 500; turn += 1) {
    const device = await readDevice({ indexedDB, keyRange: IDBKeyRange, storeName });
    if (settled(device)) return device;
    await rest(20);
  }
  throw new Error('the store never came to it');
}
