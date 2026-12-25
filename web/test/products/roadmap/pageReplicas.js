import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { registry } from '/src/products/roadmap/registry.js';
import { deviceOnce } from '/test/platform/sync/page.js';
import { signIn } from '/test/platform/sync/signIn.js';

const storeName = new StoreName('roadmap');

// The device's replicas as the app holds them in the browser this page runs in, roadmap's engine open and `account` signed in to
// it, or nobody. It syncs over the app's own transport with the test's server (`answerSync`), told by `headers` whose page asks.
// `window.connect` cuts the page's connection and gives it back, as the browser tells it: the engine hears the browser go off
// line and stops its sync, and nothing is answered while it is cut. The page's own files still load.
export async function openReplicas({ account, online = true, headers = {} }) {
  Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => online });
  window.connect = (state) => {
    online = state;
    window.dispatchEvent(new Event(state ? 'online' : 'offline'));
  };

  const boot = crypto.randomUUID();
  const transport = new HttpTransport({ schema: registry.version, base: '/roadmap', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
    socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }),
    fetch: (url, options) => (online ? fetch(url, { ...options, headers: { ...options.headers, 'x-fixture-account': account ?? '', ...headers } })
      : Promise.reject(new TypeError('Failed to fetch'))) });
  const replicas = new SyncReplicas([new SyncSession({ product: 'roadmap', registry, storeName, base: '/roadmap' })]);
  window.syncFailures = [];
  const engine = await replicas.seat.open({ transport, appVersion: '1',
    telemetry: { event() {}, failure(operation) { window.syncFailures.push(operation); } } });

  if (account && engine.getSnapshot().state !== 'bound') await signIn(engine, account);
  replicas.seat.publish({ signedIn: Boolean(account) });
  Object.assign(window, { engine, sent, hear });
  return replicas;
}

// The page is looked at again, and pulls what the server holds.
const hear = () => document.dispatchEvent(new Event('visibilitychange'));

// Once the server took every write of the page's, and all it holds of `scopes` has come.
export const sent = (...scopes) => deviceOnce(storeName, ({ activeReplica }) => activeReplica.outbox.every(({ state }) => state === 'acked')
  && scopes.every((scope) => activeReplica.confirmedRows(scope).length > 0));
