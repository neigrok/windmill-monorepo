// A browser of one account in Node: the web's sync engine and one product's domain over a store of its own, signed in with a
// session's token. It asks the product's service itself: `service` is the address its routes stand under. `product` is what
// the product's own code says of it: its `registry`, the `scope` its account's records stand in, and its `refusals`. The
// engine gets a registry of its own over the same document, as the site's session gives it, and is held as the app holds it.

import { createRequire } from 'node:module';
import { randomInt } from 'node:crypto';
import { StoreName } from '../../web/src/platform/sync/store.js';
import { HttpTransport } from '../../web/src/platform/sync/transport.js';
import { ActionRunner, EngineReplica } from '../../web/src/platform/domain-kit/runner.js';
import { FixedZone } from '../../web/src/platform/domain-kit/time.js';
import { ActDecision } from '../../web/src/platform/domain-kit/acts.js';
import { CONSTANTS } from '../../packages/api-contract/sync/reference/core/constants.js';
import { Registry } from '../../packages/api-contract/sync/reference/core/registry.js';
import { readDevice } from '../../web/test/platform/sync/device.js';
import { openEngine } from '../../web/test/platform/sync/face.js';
import { FakeLocks, FakePage, FakeTimers } from '../../web/test/platform/sync/fakes.js';
import { signIn } from '../../web/test/platform/sync/signIn.js';
import { FakeStorage } from '../../web/test/platform/sync/storage.js';

const { IDBFactory, IDBKeyRange } = createRequire(new URL('../../web/package.json', import.meta.url))('fake-indexeddb');

// The way to the service, `busy` with the requests it has not answered.
class ServiceTransport {
  constructor(http) {
    this.http = http;
    this.busy = 0;
  }

  async request(...asked) {
    this.busy += 1;
    try { return await this.http.request(...asked); } finally { this.busy -= 1; }
  }

  openLive() {
    return { readyState: 0, close() { this.readyState = 3; } };
  }
}

// The databases that stand in for a browser's keep every transaction for good, with all that it wrote over. A year of work
// takes gigabytes that way, so those that have ended are let go of as the next one writes.
function leanStorage() {
  const storage = new FakeStorage(new IDBFactory());
  storage.on('readwrite', () => {
    for (const { _rawDatabase: database } of storage.connections) {
      database.transactions = database.transactions.filter((transaction) => transaction._state !== 'finished');
    }
  });

  return storage;
}

export class ProductBrowser {
  static async open({ service, account, token, product }) {
    const { registry } = product;
    const timers = new FakeTimers();
    timers.time = Date.now();

    const page = new FakePage();
    const store = { indexedDB: leanStorage(), keyRange: IDBKeyRange, storeName: new StoreName('browser') };
    const transport = new ServiceTransport(new HttpTransport({ schema: registry.version, base: service, timers: globalThis,
      reading: () => ({ wall: timers.time, mono: timers.time, boot: 'browser' }),
      scopedCommands: [...registry.commands.values()].filter((command) => command.scopedEffects).map((command) => command.name),
      fetch: (url, options) => fetch(url, { ...options, signal: AbortSignal.timeout(10_000),
        headers: { ...options.headers, Authorization: `Bearer ${token}` } }) }));

    const engine = await openEngine({ ...store, registry: new Registry(registry.document), transport, timers,
      draw: (bound) => randomInt(bound), now: () => timers.time, monotonic: () => timers.time,
      navigator: { onLine: true, locks: new FakeLocks() }, document: page.document, window: page.window,
      telemetry: { event() {}, failure() {} } });
    await signIn(engine, account);
    await engine.start();
    engine.observe(product.scope);
    return new ProductBrowser(engine, { page, timers, store, transport }, product);
  }

  constructor(engine, { page, timers, store, transport }, { registry, refusals }) {
    Object.assign(this, { page, timers, store, transport, refusals, unsent: 0 });
    this.runner = new ActionRunner(new EngineReplica(engine), registry, new FixedZone(0));
  }

  // The person looks at the page until a look brings nothing new. Each sends what the browser wrote and pulls what the service
  // holds, a roadmap's own scopes after the account's, which names them. `unsent` is how many writes the service has not taken.
  async settle() {
    let before, pulled;
    do {
      before = pulled;
      this.page.show();
      await this.rests();

      const { activeReplica } = await readDevice(this.store);
      pulled = JSON.stringify(activeReplica.cursors);
      this.unsent = activeReplica.outbox.filter((entry) => ['ready', 'sent', 'held'].includes(entry.state)).length;
    } while (pulled !== before);
  }

  // The person leaves the page, and what an Undo window still held goes. They come back to it after.
  async leaves() {
    this.page.hide();
    await new Promise((done) => setTimeout(done, CONSTANTS.LEAVE_DEBOUNCE_MS));
    await this.rests();
    this.page.show();
  }

  // Time goes on until the engine has no more to do now: nothing is due, its store is at rest and the service has answered.
  async rests() {
    const { timers, transport, store } = this;
    for (const end = Date.now() + 60_000; Date.now() < end;) {
      timers.advance(Math.max(1, Date.now() - timers.time));
      await new Promise((done) => setTimeout(done, 1));
      if (transport.busy === 0 && store.indexedDB.busy === 0 && timers.due().length === 0) return;
    }
    throw new Error('the browser had not come to rest within a minute');
  }

  // What the browser's copy holds, read as an act that writes nothing.
  async read(load) {
    const outcome = await this.runner.runAct({ refusals: this.refusals, load, decide: (found) => ActDecision.unchanged(found) });
    if (outcome.kind !== 'unchanged') throw new Error('the browser could not read its copy');
    return outcome.result;
  }
}
