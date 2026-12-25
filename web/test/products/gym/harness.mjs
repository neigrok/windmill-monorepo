// Named `.mjs`: the runner takes any `.js` under test/ as a test file.

import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { register } from 'node:module';
import React from 'react';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { gym as registry } from '../../platform/sync/registries.js';
import { SyncReplicasContext } from '../../../src/platform/sync/react.js';
import { registry as domainRegistry } from '../../../src/products/gym/registry.js';
import { SeedExercises } from '../../../src/products/gym/domain/seedExercises.js';
import { createGymApi } from '../../../src/products/gym/gymRuntime.js';
import { gymRoutes } from '../../../src/products/gym/routes.js';
import { goneIds, hiddenIds } from '../../../src/products/gym/withheld.js';
import { Harness } from '../../platform/domain-kit/harness.js';
import { heldReplicas, openEngine, standIn } from '../../platform/sync/face.js';
import { environment, FakeTransport } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';

const { ReactCurrentDispatcher } = React.__SECRET_INTERNALS_DO_NOT_USE_OR_YOU_WILL_BE_FIRED;

// The replicas each test's renders reach their product's replica through, as the auth provider above the rooms provides.
const providedReplicas = new WeakMap();
export function provideReplicas(t, replicas) {
  providedReplicas.set(t, replicas);
}

// Teardown is registered at mount: a thrown assertion would otherwise leave intervals holding the event loop open.
// `context` answers any `useContext` whose provider is not mounted here, since no provider ever is; the replicas are the
// ones `provideReplicas` gave the test, or none.
// `useSyncExternalStore` reads the snapshot and, unless `live`, never subscribes: a store's change is a
// `redraw`. A `live` render subscribes the way React does, so a store that changes draws again.
export function renderHook(t, run, { context = null, live = false } = {}) {
  const cells = [];
  const queued = [];
  let cursor = 0;
  let rendering = false;
  let result = null;

  const same = (left, right) => Array.isArray(left) && Array.isArray(right)
    && left.length === right.length && left.every((each, index) => Object.is(each, right[index]));

  const dispatcher = {
    useState(initial) {
      const cell = cells[cursor] ?? (cells[cursor] = { value: typeof initial === 'function' ? initial() : initial });
      cursor += 1;
      return [cell.value, (next) => {
        const value = typeof next === 'function' ? next(cell.value) : next;
        if (Object.is(value, cell.value)) return;
        cell.value = value;
        if (!rendering) render();
      }];
    },
    useRef(initial) {
      const cell = cells[cursor] ?? (cells[cursor] = { current: initial });
      cursor += 1;
      return cell;
    },
    useMemo(factory, deps) {
      const cell = cells[cursor] ?? (cells[cursor] = {});
      cursor += 1;
      if (!('value' in cell) || !same(cell.deps, deps)) {
        cell.value = factory();
        cell.deps = deps;
      }
      return cell.value;
    },
    useCallback(fn, deps) { return dispatcher.useMemo(() => fn, deps); },
    // Stable per cell and per render, which is the whole contract a caller can rely on.
    useId() {
      const cell = cells[cursor] ?? (cells[cursor] = { value: `:r${cursor}:` });
      cursor += 1;
      return cell.value;
    },
    useEffect(effect, deps) {
      const cell = cells[cursor] ?? (cells[cursor] = {});
      cursor += 1;
      if ('deps' in cell && same(cell.deps, deps)) return;
      cell.deps = deps;
      queued.push(cell, effect);
    },
    useLayoutEffect(effect, deps) { dispatcher.useEffect(effect, deps); },
    useContext(ctx) {
      if (ctx === SyncReplicasContext) return providedReplicas.get(t) ?? null;
      return ctx._currentValue ?? context;
    },
    useSyncExternalStore(subscribe, getSnapshot) {
      if (!live) return getSnapshot();
      const cell = cells[cursor] ?? (cells[cursor] = {});
      cursor += 1;
      cell.getSnapshot = getSnapshot;
      cell.value = getSnapshot();
      if (cell.subscribe !== subscribe) {
        cell.unsubscribe?.();
        cell.subscribe = subscribe;
        cell.unsubscribe = subscribe(() => { if (!rendering && !Object.is(cell.getSnapshot(), cell.value)) render(); });
      }
      return cell.value;
    },
    useDebugValue() {},
  };

  function render() {
    rendering = true;
    cursor = 0;
    const outer = ReactCurrentDispatcher.current;
    ReactCurrentDispatcher.current = dispatcher;
    try {
      result = run();
    } finally {
      ReactCurrentDispatcher.current = outer;
      rendering = false;
    }
    while (queued.length > 0) {
      const cell = queued.shift();
      const effect = queued.shift();
      cell.cleanup?.();
      cell.cleanup = effect() ?? null;
    }
  }

  render();
  const unmount = () => {
    cells.forEach((cell) => {
      cell.cleanup?.(); cell.cleanup = null;
      cell.unsubscribe?.(); cell.unsubscribe = null;
    });
  };
  t.after(unmount);
  return {
    get log() { return result; },
    get tree() { return result; },
    // A navigation is the frame's business, and nothing here listens for one: a test that moves the
    // hash asks for the render the frame would have done.
    redraw: render,
    unmount,
  };
}

// The browser of every open account, so `settle` can wait for its store to be quiet.
const browsers = new Set();

export const settle = async (turns = 4) => {
  do {
    for (let turn = 0; turn < turns; turn += 1) await new Promise((resolve) => setImmediate(resolve));
  } while ([...browsers].some((env) => env.isBusy()));
};

export function browserWith() {
  const disk = new Map();
  const listeners = new Map();
  const bind = (type, fn) => listeners.set(type, [...(listeners.get(type) ?? []), fn]);
  const unbind = (type, fn) => listeners.set(type, (listeners.get(type) ?? []).filter((each) => each !== fn));
  globalThis.window = {
    localStorage: {
      getItem: (key) => (disk.has(key) ? disk.get(key) : null),
      setItem: (key, value) => disk.set(key, value),
      removeItem: (key) => disk.delete(key),
    },
    addEventListener: bind,
    removeEventListener: unbind,
    location: { hash: '#/gym', hostname: 'localhost' },
  };
  globalThis.document = { visibilityState: 'visible', addEventListener: bind, removeEventListener: unbind };
  globalThis.navigator = { onLine: true };
  return {
    hide: () => {
      globalThis.document.visibilityState = 'hidden';
      (listeners.get('visibilitychange') ?? []).forEach((fn) => fn());
    },
    show: () => {
      globalThis.document.visibilityState = 'visible';
      (listeners.get('visibilitychange') ?? []).forEach((fn) => fn());
    },
  };
}

// A signed-in account whose server-confirmed `records` sit in a real browser engine, so every screen reads and writes the
// replica production does. The page's engine keeps the page's clock and never networks: the browser's other tab talks to the
// server, when the test says so. With `arrived` the account's first pull is under way, so many of its records on the device;
// `kept` are the device rows an earlier visit left.
export async function gymAccount(t, records = [], { arrived = null, kept = {} } = {}) {
  const env = environment();
  Object.assign(env.options, { registry }, engineHooks());
  Object.assign(env.transport, { registry, product: new GymProduct(), account: 'A' });
  env.state.product.seeds = seededExercises();
  env.timers.time = Date.now();
  browsers.add(env);
  t.after(() => browsers.delete(env));

  const device = env.fresh({ state: 'bound', account: 'A', serverEpoch: env.state.epoch });
  Object.assign(device.activeReplica.deviceRows('gym'), kept);
  await env.seed(device);

  // Node's mocked `clearTimeout` throws on an id that was never set; a browser's ignores it.
  const timers = { setTimeout: (run, delay) => setTimeout(run, delay), clearTimeout: (id) => { if (id != null) clearTimeout(id); } };
  const opened = await openEngine({ ...env.options, timers, now: () => Date.now(), monotonic: () => Date.now() });
  t.after(() => opened.close());
  const engine = standIn(opened, ['commit', 'undo']);
  await signIn(engine, 'A');
  engine.observe('self/gym');

  const otherTab = env.tab();
  const otherEngine = await openEngine(otherTab.options);
  t.after(() => otherEngine.close());

  // The server takes `rows`, another device's, as the newest it holds.
  const serverTakes = (...rows) => env.transport.takes('A', 'gym', rows);

  // The other tab ends what it is at, and the page hears of it.
  const hear = async () => {
    await env.pass();
    await engine.refresh();
  };

  // What the account owes reaches the server and what the server holds reaches the replica, by the other tab, which reads what
  // the page wrote: a page that never networks tells no tab of it.
  const sync = async () => {
    env.timers.time = Date.now();
    env.connect(false);
    await env.pass();
    await otherEngine.refresh();
    env.connect(true);
    await hear();
  };

  // One more answer of a first pull under way, which brings one record.
  let coming = arrived === null ? null : env.transport.hold('pull');
  const arrive = async () => {
    const answer = coming;
    coming = env.transport.hold('pull');
    answer.release();
    await hear();
  };

  serverTakes(...records);
  if (arrived !== null) env.transport.limits = { ...CONSTANTS, PULL_PAGE_BYTES: 1 };
  await otherEngine.start();
  await hear();
  for (let record = 0; record < arrived; record += 1) await arrive();

  const replicas = heldReplicas('gym', engine, { signedIn: true, account: 'A' });
  provideReplicas(t, replicas);
  return {
    env,
    engine,
    replicas,
    serverTakes,
    hear,
    sync,
    arrive,
    // Another device's rows reach the replica, as the next pull brings them.
    land: (...rows) => {
      serverTakes(...rows);
      return sync();
    },
    // All that a first pull under way has still to bring.
    endFirstPull: async () => {
      coming.release();
      await hear();
    },
    // No tab of the app is seen past the engine's debounce, and the browser has no connection.
    leave: async () => {
      env.connect(false);
      otherTab.page.hide();
      await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);
      await engine.refresh();
    },
    // What the account still owes the server: one line per outbox entry, its state then its change.
    owed: async () => (await env.device()).activeReplica.entries().map(({ state, intent }) => {
      if (intent.cmd) return `${state} ${intent.cmd.name} ${intent.cmd.args.id ?? intent.cmd.args.sessionId ?? intent.cmd.args.proposalId}`;
      return `${state} ${intent.d.map((delta) => {
        if (delta.life?.[0] === 'dead') return `delete ${delta.t} ${delta.id}`;
        const verb = delta.born === undefined ? (delta.life ? 'put' : 'write') : delta.born === delta.life?.[1] ? 'create' : 'update';
        return [verb, delta.t, delta.id, ...Object.keys(delta.f ?? {}).sort()].join(' ');
      }).join(', ')}`;
    }),
    // The intents of those entries, whole.
    intents: async () => (await env.device()).activeReplica.entries().map(({ intent }) => intent),
    // The browser refuses every later write, the way a full or evicted IndexedDB does, until it is told to take them again.
    refuseWrites: (refused = true) => env.storage.on('commit', refused ? () => { throw new DOMException('storage refused', 'QuotaExceededError'); } : null),
  };
}

// A phone of account A, or with `anonymous` one signed out, and the room's API over it as the app composes it: `events` and
// `failures` are what the API told of its writes. `options` are the harness's own.
export class GymPhone {
  constructor(phone) {
    this.phone = phone;
    this.env = phone.env;
    this.events = [];
    this.failures = [];
    this.api = this.composed(phone.engine);
  }

  static async open(t, { product = new GymProduct(), ...options } = {}) {
    const phone = await Harness.open({ registry: domainRegistry, product, scope: 'self/gym', deviceHooks: engineHooks(), ...options });
    t.after(() => phone.close());
    phone.server.product.seeds = seededExercises();
    return new GymPhone(phone);
  }

  get engine() { return this.phone.engine; }

  // The room's API as a page over `engine` composes it.
  composed(engine) {
    return createGymApi(engine, {
      event: (operation, outcome) => this.events.push({ operation, outcome }),
      failure: (operation) => this.failures.push(operation),
      zone: this.phone.world.zone,
    });
  }

  async restart() {
    await this.phone.restart();
    this.api = this.composed(this.engine);
  }

  async switchAccount(account) {
    await this.phone.switchAccount(account);
    this.api = this.composed(this.engine);
  }

  pass(ms) { return this.phone.pass(ms); }
  send() { return this.phone.send(); }
  hear() { return this.phone.hear(); }
  sync() { return this.phone.sync(); }
  land(...rows) { return this.phone.land(...rows); }

  // The phone sends what it owes and the server takes it, but the write of its results, the answer's second after its offset
  // sample, fails with `error`. The server is silent from then on.
  async sendLosingResults(error) {
    const { storage, transport } = this.env;
    const answer = transport.hold('push');
    assert.equal(await this.send(), true);

    let writes = 0;
    storage.on('readwrite', () => { writes += 1; });
    storage.on('commit', () => { if (writes === 2) throw error; });
    transport.on('push', () => null);
    answer.release();
    await this.pass();
    storage.on('readwrite', null);
    storage.on('commit', null);
  }

  // What the replica in use still owes the server: its outbox entries, whole, and of those the commands alone.
  async entries() { return (await this.env.device()).activeReplica.entries(); }
  async commands() { return (await this.entries()).flatMap(({ intent }) => intent.cmd ?? []); }
}

// What gym's rails hand the engine whole, as the shell passes them on.
function engineHooks() {
  const { onPushResult, pendingDeviceWork, adoptDeviceRows, renameDeviceKey } = gymRoutes.sync;
  return { onPushResult, pendingDeviceWork, adoptDeviceRows, renameDeviceKey };
}

// The reference server gym syncs with, which knows the seed movements and serves A, whose `rows` it holds.
export function gymServer({ now = () => Date.now(), rows = [] } = {}) {
  const server = new FakeTransport({ registry, product: new GymProduct(), now });
  server.state.product.seeds = seededExercises();
  server.account = 'A';
  server.takes('A', 'gym', rows);
  return server;
}

function seededExercises() {
  return Object.fromEntries(SeedExercises.all.map((seed) => [String(seed.id.record), seed.fields()]));
}

// A record as the server confirmed it: `fields` are plain values, stamped in `f` except the serial
// fields, which the server numbers in `v`.
export function confirmed(t, id, fields, { rc = 1000 } = {}) {
  const stamp = '1:0:srv';
  const type = registry.type(t);
  const serial = Object.entries(fields).filter(([name]) => type.field(name).kind === 'serial');
  const stamped = Object.entries(fields).filter(([name]) => type.field(name).kind !== 'serial');
  return { t, id, ...(type.hasBorn ? { born: stamp } : {}), ...(type.life ? { life: ['alive', stamp] } : {}), rc, ru: rc,
    f: Object.fromEntries(stamped.map(([name, value]) => [name, [value, stamp]])),
    ...(serial.length ? { v: Object.fromEntries(serial) } : {}) };
}

// A real room, and a screen with a life of its own inside it. The two are rendered separately so the
// SCREEN can be torn down and built again while the room goes on holding its window — which is what
// walking off a tab and back really does, and the case where a screen keeping its own memory of a
// delete lets a settled delete reach nobody. `redraw` is the render the room's own publish would
// have caused; the harness has no tree to propagate through.
export async function roomAndScreen(t, { module, render }) {
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const screens = await loadScreen(module);
  const room = renderHook(t, () => useTrainingLog(), { live: true });
  await settle();
  let screen = null;
  const mount = async () => {
    screen = renderHook(t, () => render(screens, room.log), { live: true });
    await settle();
  };
  await mount();
  return {
    room,
    log: () => room.log,
    screen: () => screen.tree,
    redraw: () => screen.redraw(),
    remount: async () => { screen.unmount(); await mount(); },
  };
}

// What the room hands every screen. A screen reads the withheld window through `held`, asks `hidden`
// before it draws a deleted row and asks `gone` before it takes a stance about the account, so a
// fake that leaves any of them out is a fake of a room that cannot exist; this is the one place its
// shape is written down for the screens tested without a real `useTrainingLog`. `settled` seeds what
// the store has already answered for, and both questions are the room's own functions over it — a
// fake that answered either any other way could hide a defect the real room has.
export function roomLog({ settled = [], ...overrides } = {}) {
  const held = overrides.held ?? [];
  return {
    phase: 'ready',
    summaries: [],
    catalog: [],
    session: null,
    sets: [],
    held,
    hidden: (kind) => hiddenIds(held, settled, kind),
    gone: (kind) => goneIds(settled, kind),
    say: () => {},
    withhold: () => {},
    holdDelete: () => {},
    dropWithheld: () => {},
    createMovement: async () => null,
    ...overrides,
  };
}

let loaderRegistered = false;
export async function loadScreen(relativeToSrc) {
  if (!loaderRegistered) {
    register('../../jsxLoader.mjs', import.meta.url);
    loaderRegistered = true;
  }
  const src = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../src');
  return import(pathToFileURL(path.join(src, relativeToSrc)).href);
}

// Every element depth first; a child component is not rendered, so its props are what the parent handed it.
export function elementsOf(tree) {
  const found = [];
  const walk = (node) => {
    if (node == null || typeof node !== 'object') return;
    if (Array.isArray(node)) { node.forEach(walk); return; }
    if (!React.isValidElement(node)) return;
    found.push(node);
    Object.entries(node.props ?? {}).forEach(([key, value]) => {
      if (key === 'children') walk(value);
      else if (React.isValidElement(value) || Array.isArray(value)) walk(value);
    });
  };
  walk(tree);
  return found;
}

// The text under an element, joined; child components contribute nothing.
export function textOf(node) {
  if (node == null || typeof node === 'boolean') return '';
  if (typeof node === 'string' || typeof node === 'number') return String(node);
  if (Array.isArray(node)) return node.map(textOf).join('');
  if (React.isValidElement(node) && typeof node.type !== 'function') return textOf(node.props.children);
  return '';
}

export function findByClass(tree, className) {
  return elementsOf(tree).filter((each) => typeof each.props.className === 'string'
    && each.props.className.split(' ').includes(className));
}
