// A browser of one account in Node: the web's sync engine and one product's domain over a store of its own, signed in with a
// session's token. It asks the product's service itself: `service` is the address its routes stand under. `product` is what
// the product's own code says of it: its `registry`, the `scope` its account's records stand in, and its `refusals`. The
// engine gets a registry of its own over the same document, as the site's session gives it.

import { createRequire } from 'node:module';
import { randomInt } from 'node:crypto';
import { BrowserSyncEngine } from '../../web/src/platform/sync/engine.js';
import { StoreName } from '../../web/src/platform/sync/store.js';
import { HttpTransport } from '../../web/src/platform/sync/transport.js';
import { ActionRunner, EngineReplica } from '../../web/src/platform/domain-kit/runner.js';
import { FixedZone } from '../../web/src/platform/domain-kit/time.js';
import { ActDecision } from '../../web/src/platform/domain-kit/acts.js';
import { Registry } from '../../packages/api-contract/sync/reference/core/registry.js';
import { FakeLocks, FakeTimers } from '../../web/test/platform/sync/fakes.js';
import { signIn } from '../../web/test/platform/sync/signIn.js';

const { IDBFactory, IDBKeyRange } = createRequire(new URL('../../web/package.json', import.meta.url))('fake-indexeddb');

export class ProductBrowser {
  static async open({ service, account, token, product }) {
    const { registry } = product;
    const timers = new FakeTimers();
    timers.time = Date.now();

    const transport = new HttpTransport({ schema: registry.version, base: service, timers: globalThis,
      reading: () => ({ wall: timers.time, mono: timers.time, boot: 'browser' }),
      scopedCommands: [...registry.commands.values()].filter((command) => command.scopedEffects).map((command) => command.name),
      socket: () => ({ readyState: 0, close() { this.readyState = 3; } }),
      fetch: (url, options) => fetch(url, { ...options, signal: AbortSignal.timeout(10_000),
        headers: { ...options.headers, Authorization: `Bearer ${token}` } }) });
    const engine = await BrowserSyncEngine.open({ indexedDB: new IDBFactory(), keyRange: IDBKeyRange,
      storeName: new StoreName('browser'), registry: new Registry(registry.document), transport, timers,
      draw: (bound) => randomInt(bound), now: () => timers.time, monotonic: () => timers.time,
      navigator: { onLine: true, locks: new FakeLocks() }, document: null, window: null,
      telemetry: { limit: 100, event() {}, failure() {} } });

    await signIn(engine, account);
    await engine.start();
    engine.observe(product.scope);
    return new ProductBrowser(engine, timers, product);
  }

  constructor(engine, timers, { registry, refusals }) {
    this.engine = engine;
    this.timers = timers;
    this.refusals = refusals;
    this.runner = new ActionRunner(new EngineReplica(engine), registry, new FixedZone(0));
  }

  // Sends what the browser wrote and pulls what the service holds, until neither has more to do. The engine asks nothing of a
  // service that has not greeted it, and its timers stand still here.
  async settle() {
    for (let turn = 0; turn < 40; turn++) {
      for (let wait = 0; !this.engine.leader && wait < 1000; wait++) await new Promise((done) => setImmediate(done));
      this.timers.time = Math.max(this.timers.time + 1, Date.now());
      if (this.engine.gate.holds()) await this.engine.greet();
      this.engine.kick();
      await this.engine.send();
      this.engine.kickPull();
      await this.engine.pull();
    }
  }

  // What the browser's copy holds, read as an act that writes nothing.
  async read(load) {
    const outcome = await this.runner.runAct({ refusals: this.refusals, load, decide: (found) => ActDecision.unchanged(found) });
    if (outcome.kind !== 'unchanged') throw new Error('the browser could not read its copy');
    return outcome.result;
  }

  // The writes the service has not taken yet.
  get unsent() {
    return this.engine.device.activeReplica.outbox.filter((entry) => ['ready', 'sent', 'held'].includes(entry.state)).length;
  }
}
