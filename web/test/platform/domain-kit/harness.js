// @ts-check

import assert from 'node:assert/strict';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { ActionRunner, EngineReplica } from '../../../src/platform/domain-kit/runner.js';
import { DomainNotice } from '../../../src/platform/domain-kit/refusals.js';
import { FixedZone } from '../../../src/platform/domain-kit/time.js';
import { openEngine } from '../sync/face.js';
import { environment } from '../sync/fakes.js';
import { signIn } from '../sync/signIn.js';
import { DEFAULT_NOW } from './vectors.js';

/** @typedef {{ registry: import('../../../src/platform/domain-kit/core/registry.js').Registry, scope: string, scopes: Set<string>, phones: Harness[], zone: import('../../../src/platform/domain-kit/time.js').Zone, engineOptions: Record<string, any> }} World */

// Phones, each a browser of its own over one server: one person's, but for those a test gives to another account. Nothing
// leaves a phone, and it hears nothing, until the test says so (`send`, `hear`, `sync`). Time passes by `advance`, with no
// connection, so what is held is released and none of it sent; a phone's next `send` pulls first, as a page does whose
// connection came back.
export class Harness {
  /** @param {World} world @param {ReturnType<typeof environment>} env @param {any} engine @param {string | null} account */
  constructor(world, env, engine, account) {
    this.world = world;
    this.env = env;
    this.engine = engine;
    this.account = account;
    this.runner = new ActionRunner(new EngineReplica(engine), world.registry, world.zone);
    world.phones.push(this);
  }

  // A phone of account A, or with `anonymous` one signed out, whose replica sends nothing. `deviceHooks` are the products'
  // write map hooks every phone's engine takes, by their engine option names (`rewriteDeviceValue`, `renameDeviceKey`,
  // `mergeDeviceRow`, engine.md §7.7).
  /** @param {{ registry: import('../../../src/platform/domain-kit/core/registry.js').Registry, product: any, scope: string, start?: number, zone?: import('../../../src/platform/domain-kit/time.js').Zone, anonymous?: boolean, deviceHooks?: Record<string, (...args: any[]) => any> }} options */
  static async open({ registry, product, scope, start = DEFAULT_NOW, zone = new FixedZone(0), anonymous = false, deviceHooks = {} }) {
    const engineRegistry = new Registry(registry.document);
    let seed = 1, actors = 0, replicas = 0;
    // §14.2's seeded ids: a fixed linear congruential sequence, so a second mint of a type draws another id.
    const draw = (/** @type {number} */ bound) => {
      seed = (Math.imul(seed, 1103515245) + 12345) >>> 0;
      return (seed >>> 8) % bound;
    };
    const engineOptions = { registry: engineRegistry, draw, newActor: () => `r_${String(++actors).padStart(12, '0')}`,
      newReplicaId: () => `rp_${String(++replicas).padStart(32, '0')}`, ...deviceHooks };

    const env = environment();
    env.timers.time = start;
    Object.assign(env.transport, { registry: engineRegistry, product,
      state: ServerState.empty({ epoch: 'ep-domain', accounts: { A: { name: 'A' }, B: { name: 'B' } } }) });
    return Harness.phone({ registry, scope, scopes: new Set([scope]), phones: [], zone, engineOptions }, env, anonymous ? null : 'A');
  }

  /** @param {World} world @param {ReturnType<typeof environment>} env @param {string | null} account */
  static async phone(world, env, account) {
    Object.assign(env.options, world.engineOptions);
    env.transport.account = account;
    const phone = new Harness(world, env, await Harness.page(world, env), account);
    if (account !== null) await phone.signIn(account);
    return phone;
  }

  // One more phone at the same moment, the person's own or `account`'s.
  async device(account = this.account) {
    const env = environment({ transport: this.env.transport });
    env.timers.time = this.now;
    return Harness.phone(this.world, env, account);
  }

  // An engine as a page of the app opens and starts it, drawing every scope a test names.
  /** @param {World} world @param {ReturnType<typeof environment>} env */
  static async page(world, env) {
    const engine = await openEngine(env.options);
    for (const scope of world.scopes) engine.observe(scope);
    await engine.start();
    return engine;
  }

  // The page is closed and opened again over the same store.
  async restart() {
    this.engine.close();
    this.engine = await Harness.page(this.world, this.env);
    this.runner = new ActionRunner(new EngineReplica(this.engine), this.world.registry, this.world.zone);
  }

  get now() { return this.env.timers.time; }
  get server() { return this.env.transport.state; }

  // Every phone draws each scope a test names, whether or not it was opened with it.
  /** @param {string} scope */
  observe(scope) {
    this.world.scopes.add(scope);
    for (const phone of this.world.phones) phone.engine.observe(scope);
  }

  // Time passes for this phone, whose requests carry its own account's session.
  async pass(ms = 0) {
    this.env.transport.account = this.account;
    await this.env.pass(ms);
  }

  // What the phone has goes to the server; whether anything did.
  async send() {
    const { requests } = this.env.transport;
    const said = requests.length;
    await this.pass();
    return requests.slice(said).some((/** @type {any} */ { endpoint }) => endpoint === 'push');
  }

  // The page is looked at again, and pulls what the server holds; the scopes it asked for.
  async hear() {
    const { requests } = this.env.transport;
    const said = requests.length;
    this.env.page.show();
    await this.pass();
    const pulls = requests.slice(said).filter((/** @type {any} */ { endpoint }) => endpoint === 'pull');
    return [...new Set(pulls.flatMap((/** @type {any} */ { request }) => request.scopes.map((/** @type {any} */ { scope }) => scope)))];
  }

  async sync() {
    for (let round = 0; round < 100; round += 1) {
      for (const phone of this.world.phones) await phone.send();
      for (const phone of this.world.phones) await phone.hear();
      const devices = await Promise.all(this.world.phones.map((phone) => phone.env.device()));
      if (devices.every((device) => device.activeReplica.entries().every((/** @type {any} */ entry) => entry.state === 'held'))) return;
    }
    assert.fail('sync never became quiescent');
  }

  /** @param {number} ms */
  async advance(ms) {
    for (const phone of this.world.phones) {
      phone.env.connect(false);
      await phone.pass(ms);
      phone.env.connect(true);
    }
  }

  // The phone's live socket opens, over a connection that has just come back, and follows the scopes it draws.
  async live() {
    this.env.connect(false);
    this.env.connect(true);
    await this.pass();
    this.env.sockets.at(-1).opens();
  }

  // Another device's rows of the harness's scope reach the server, and this phone hears of them.
  /** @param {any[]} rows */
  async land(...rows) {
    this.env.transport.takes(this.account, this.world.scope.split('/')[1], rows);
    await this.hear();
  }

  // `account` signs in on this phone, whose requests carry its session from here on.
  /** @param {string} account */
  async signIn(account) {
    this.account = account;
    this.env.transport.account = account;
    assert.equal((await signIn(this.engine, account)).complete, true);
  }

  // The person signs out, keeping on this phone what it has not sent or, by `choice`, discarding all, and `account` signs in.
  /** @param {string} account @param {{ choice?: 'keep' | 'discard' }} [options] */
  async switchAccount(account, { choice = 'keep' } = {}) {
    this.env.connect(false);
    await this.engine.beginSignOut();
    assert.equal((await this.engine.finishSignOut({ choice })).complete, true);
    this.env.connect(true);
    await this.signIn(account);
  }

  // The person leaves the page, which lets go of what it held, and comes back to it.
  async leave() {
    this.env.connect(false);
    this.env.page.hide();
    await this.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);
    this.env.page.show();
    this.env.connect(true);
  }

  failNextCommit() {
    const { storage } = this.env;
    storage.on('commit', () => {
      storage.on('commit', null);
      throw new DOMException('the disk is full', 'QuotaExceededError');
    });
  }

  /** @template E @param {import('../../../src/platform/domain-kit/entities.js').EntityType<E>} type @param {string} [scope] */
  drawn(type, scope = type.boundScope()) { return this.runner.read(type.boundScope(scope), (read) => read.repository(type).all('drawn')); }
  /** @template E @param {import('../../../src/platform/domain-kit/entities.js').EntityType<E>} type @param {string} [scope] */
  stored(type, scope = type.boundScope()) { return this.runner.read(type.boundScope(scope), (read) => read.repository(type).all('stored')); }
  /** @template R @param {import('../../../src/platform/domain-kit/refusals.js').Refusals<R>} refusals @param {string} [scope] */
  notices(refusals, scope = this.world.scope) {
    return this.published(scope).notices.map((/** @type {any} */ notice) => new DomainNotice(notice, this.world.registry, refusals));
  }

  undoOffers() { return this.published(this.world.scope).undoOffers; }

  // What the phone's screens are told of `scope` now.
  /** @param {string} scope */
  published(scope) {
    const hold = this.engine.observe(scope);
    try { return hold.getSnapshot(); }
    finally { hold.release(); }
  }

  close() { for (const phone of this.world.phones) phone.engine.close(); }
}
