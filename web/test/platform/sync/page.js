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

const tabs = new BroadcastChannel('connection');

// Takes the browser off line or back. Its tabs share one connection: a page that has called this hears whatever any of them says
// of it, as a browser tells its tabs, and reads it in `navigator.onLine`.
export function connect(onLine) {
  tabs.onmessage = ({ data }) => hear(data);
  hear(onLine);
  tabs.postMessage(onLine);
}

function hear(onLine) {
  Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => onLine && Reflect.get(Navigator.prototype, 'onLine', navigator) });
  window.dispatchEvent(new Event(onLine ? 'online' : 'offline'));
}

// `product`'s copy in the browser this page runs in, over the browser's own store `storeName`, opened as the app holds one:
// its `engine`, the `storage` under it and the `device` that store holds. It syncs with the reference server the test holds in
// its own process, which the test gives its pages as `window.serve` (`FakeTransport.serve`). The browser is off line as it opens,
// unless `online`, until `connect(true)`. `own` are engine options of the page's.
export async function openCopy({ product, storeName, online = false, ...own }) {
  connect(online);

  const storage = new FakeStorage(indexedDB);
  const engine = await openEngine({ registry: registries[product], storeName, indexedDB: storage,
    transport: { request: (endpoint, request) => window.serve(endpoint, request), openLive: () => ({ readyState: 0, send() {}, close() {} }) },
    endSession: async () => {}, telemetry: { failure() {}, event() {} }, ...own });
  return { engine, storage, device: () => readDevice({ indexedDB, keyRange: IDBKeyRange, storeName }) };
}

// The copy starts, and the browser is on line until all the server holds of `scope` has come.
export async function pulled({ engine }, scope) {
  connect(true);
  await engine.start();
  for (let turn = 0; !engine.pulledSinceStart(scope); turn += 1) {
    if (turn === 500) {
      const { state, account } = engine.getSnapshot();
      throw new Error(`the rows of ${scope} never came to a copy ${state === 'bound' ? `bound to ${account}` : state}, ${engine.leader ? 'leading' : 'following'} and ${engine.online ? 'on' : 'off'} line`);
    }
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
