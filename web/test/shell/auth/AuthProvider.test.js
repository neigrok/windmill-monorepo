import test from 'node:test';
import assert from 'node:assert/strict';
import { registerNavigationGuard } from '../../../src/shell/navigation.js';
import { deviceReplicas } from '../../../src/shell/replicas.js';
import { roadmapRoutes } from '../../../src/products/roadmap/routes.js';
import { journalRoutes } from '../../../src/products/journal/routes.js';
import { gymRoutes } from '../../../src/products/gym/routes.js';
import { ANONYMOUS_OWNER, LAPSED_SESSION, SYNC_STATUS } from '../../../src/products/roadmap/copy.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { elementsOf, loadScreen, renderHook, textOf } from '../../products/gym/harness.mjs';
import { readClosure, readDevice } from '../../platform/sync/device.js';
import { openEngine, standIn } from '../../platform/sync/face.js';
import { environment, tick, until } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { isOutOfReach, productServices, saysHeld } from './productServices.js';

// Roadmap's sign-in and sign-out hooks load their module through Node's loader, which can take a hundred turns of the
// event loop or more, even once loaded: a wait for a question awaits each hook the shell has called before it counts.
const roadmapHooks = new Set();
for (const name of ['adoptionAnswer', 'signInWords', 'signInWork', 'signOutWords']) {
  const hook = roadmapRoutes.sync[name];
  roadmapRoutes.sync[name] = (...args) => {
    const answered = hook(...args);
    roadmapHooks.add(answered);
    answered.finally(() => roadmapHooks.delete(answered)).catch(() => {});
    return answered;
  };
}
async function questionAsked(question) {
  for (let i = 0; i < 100; i++) {
    if (question()) return;
    if (roadmapHooks.size) await Promise.allSettled([...roadmapHooks]);
    else await tick();
  }
  throw new Error('question not asked');
}

const reply = (status, body = {}) => ({ ok: status < 300, status, json: async () => body });

// The account's server as the page's requests reach it: the `user` signed in and the `session` the browser's cookie names,
// every request it was `asked`, and the `answers` a test gives instead of its own, by request. The products' `services` read the
// same cookie.
class AccountServer {
  constructor(services) {
    Object.assign(this, { services, user: null, session: null, begun: 0, asked: [], answers: {}, pushedReplicas: {} });
  }

  // The browser's cookie names a new session of `user`, or none.
  signsIn(user) {
    this.user = user;
    this.begun += 1;
    this.session = user && `ses_${this.begun}`;
    for (const service of Object.values(this.services)) service.account = user?.id ?? null;
  }

  async answer(url, init = {}) {
    const { method = 'GET' } = init;
    const request = `${method} ${new URL(url).pathname}`;
    this.asked.push(request);
    if (this.answers[request]) return this.answers[request](init);
    if (request === 'GET /v1/me') return this.user ? reply(200, { user: this.user, session: this.session, ...this.pushedReplicas }) : reply(401);

    if (request === `DELETE /v1/sessions/${this.session}`) this.signsIn(null);
    return reply(204);
  }

  // How many of the requests it was asked begin with `request`.
  count(request) {
    return this.asked.filter((asked) => asked.startsWith(request)).length;
  }
}

const roadmap = (id) => [{ op: 'create', t: 'tree', id }];
const weighIn = (day) => [{ op: 'put', t: 'weighin', id: day, f: { kg: 80, recordedAt: Date.UTC(2026, 0, 1, 8) } }];

// A page over the browser's three stores whose shell settled `me`, holding one roadmap it has not sent. With `asks`, a
// sign-in as A before it bound the roadmap store alone, and the page's stands at its question for the gym's signed-out work.
// `offline` is a page that opened its stores with no connection, whose sign-out waits for nothing to be sent.
async function account(t, { me = { id: 'A', name: 'Ada' }, asks = false, offline = false } = {}) {
  let view;
  t.after(() => view?.unmount());
  const env = environment();
  env.connect(!offline);
  const storage = new Map();
  const listeners = new Map();
  const broadcasts = [];
  const globals = {
    window: { location: new URL('https://windmill.works/app/roadmap#/app/t_pending'), setTimeout: () => 0,
      history: { state: null, replaceState(state) { this.state = state; } },
      addEventListener: (event, listener) => listeners.set(event, listener),
      removeEventListener: (event) => listeners.delete(event) },
    localStorage: { getItem: (key) => storage.get(key) ?? null, setItem: (key, value) => storage.set(key, value) },
    navigator: env.options.navigator,
    BroadcastChannel: class { constructor() { broadcasts.push(this); } postMessage() {} close() {} },
  };
  for (const [key, value] of Object.entries(globals)) {
    const previous = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
    t.after(() => {
      if (previous) Object.defineProperty(globalThis, key, previous);
      else delete globalThis[key];
    });
  }
  window.localStorage = localStorage;

  const services = productServices(() => env.timers.time);
  const server = new AccountServer(services);
  t.mock.method(globalThis, 'fetch', (url, init) => server.answer(url, init));
  const replicas = deviceReplicas();
  const opened = {};
  // `product`'s store as a tab of the browser opens it, whose `options` are the tab's.
  const openStore = (product, options = env.options) => openEngine({ ...options, registry: services[product].registry, storeName: replicas.of(product).storeName,
    transport: services[product], endSession: (id) => opened[product].endSession(id) });
  const openStores = async () => {
    for (const session of replicas.sessions) {
      const engine = standIn(await openStore(session.product), ['beginSignOut', 'finishSignOut', 'hearSession']);
      session.engine = engine;
      session.opening = Promise.resolve(engine);
      session.publish({ engine, ready: true });
    }
  };
  for (const session of replicas.sessions) t.mock.method(session, 'open', (options) => {
    opened[session.product] = options;
    return session.opening;
  });
  await openStores();
  t.after(() => { for (const { engine } of replicas.sessions) engine.close(); });

  const engine = (product) => replicas.of(product).engine;
  if (asks) {
    server.signsIn(me);
    assert.equal((await signIn(engine('roadmap'), me.id)).complete, true);
    await engine('gym').commit('self/gym', weighIn('2026-01-01'));
    saysHeld(services.gym);
  }
  server.signsIn(me);

  const forgotten = [];
  t.mock.method(roadmapRoutes, 'forgetDevice', (change) => forgotten.push(change));
  t.mock.timers.enable({ apis: ['setInterval'] });
  const { default: AuthProvider } = await loadScreen('shell/auth/AuthProvider.jsx');
  view = renderHook(t, () => AuthProvider({ replicas, children: null }), { live: true });

  const auth = () => view.tree.props.value;
  const decision = () => elementsOf(view.tree).find((node) => node.props.onDecision).props;
  if (asks) await questionAsked(() => decision().question);
  else await until(() => auth().status === (me ? 'signed-in' : 'ghost'));
  await engine('roadmap').commit('self/roadmap', roadmap('t_0000000000000001'));

  // What `product`'s store holds.
  const stored = (product) => ({ ...env.options, storeName: replicas.of(product).storeName });
  const device = (product) => readDevice(stored(product));
  const { activeReplica } = await device('roadmap');
  return {
    env, server, services, replicas, opened, auth, decision, forgotten, broadcasts, device,
    replica: activeReplica.id,
    entries: activeReplica.outbox,
    closure: (product) => readClosure(stored(product)),
    get view() { return view; },
    get engine() { return engine('roadmap'); },
    engineOf: engine,
    // Another tab's engine over the store of `product`.
    async otherTab(product) {
      const other = await openStore(product, env.tab({ newActor: () => 'r_bbbbbbbbbbbb' }).options);
      t.after(() => other.close());
      return other;
    },
    // Whose each store is and how much it has not sent, in the order the page takes them.
    held: () => replicas.sessions.map(({ product, engine }) => {
      const { state, account } = engine.getSnapshot();
      const hold = engine.observe(`self/${product}`);
      const { outbox } = hold.getSnapshot();
      hold.release();
      const unsent = Object.values(outbox).reduce((sum, count) => sum + count);
      return `${[state, account].filter(Boolean).join(' ')}, ${unsent} unsent`;
    }),
    // The sign-out under way stops waiting for every store's work to be sent.
    async flushEnds() {
      const flushEnd = env.timers.time + CONSTANTS.SIGNOUT_FLUSH_MS;
      await until(() => [...env.timers.tasks.values()].filter(({ at }) => at === flushEnd).length === replicas.sessions.length);
      env.timers.advance(CONSTANTS.SIGNOUT_FLUSH_MS);
    },
    alerts: () => elementsOf(view.tree).filter((node) => node.props.role === 'alert').map(textOf),
    async signsOut(choice) {
      const departure = auth().signOut();
      if (!offline) await this.flushEnds();
      await questionAsked(() => decision().question);
      await decision().onDecision(choice);
      return departure;
    },
    async reload() {
      view.unmount();
      for (const session of replicas.sessions) await session.engine.close();
      await openStores();
      delete window.wmDeviceConfirmation;
      view = renderHook(t, () => AuthProvider({ replicas, children: null }), { live: true });
    },
  };
}

// The account's session ends in another tab, and the page, signed out, makes a roadmap.
async function signedOutWithRoadmap(state) {
  state.server.signsIn(null);
  state.broadcasts[0].onmessage({ data: { type: 'signed-out' } });
  await until(() => state.auth().status === 'ghost');
  await state.engine.commit('self/roadmap', roadmap('t_0000000000000002'));
}

for (const trigger of ['refresh', 'poll']) {
  test(`${trigger}: a 401 retains pending work; the same account resumes its original replica`, async (t) => {
    const state = await account(t);
    const { auth, forgotten, replica, entries } = state;
    state.server.signsIn(null);
    if (trigger === 'refresh') await auth().refresh();
    else {
      t.mock.timers.tick(20000);
      await until(() => auth().status === 'ghost');
    }
    assert.deepEqual({ status: auth().status, account: auth().account, user: auth().user, lapsed: auth().lapsed },
      { status: 'ghost', account: null, user: null, lapsed: true });
    const lapsed = (await state.device('roadmap')).activeReplica;
    assert.deepEqual({ id: lapsed.id, state: lapsed.meta.state, account: lapsed.meta.account, authPaused: lapsed.meta.authPaused, outbox: lapsed.outbox },
      { id: replica, state: 'bound', account: 'A', authPaused: true, outbox: entries });
    assert.deepEqual(forgotten, []);
    assert.equal(window.location.hash, '#/app/t_pending');
    await auth().refresh();
    assert.deepEqual(forgotten, []);
    state.server.signsIn({ id: 'A', name: 'Ada' });
    const signingIn = auth().signIn({ id: 'A', name: 'Ada' });
    assert.equal(auth().roomChanging, false);
    await signingIn;
    assert.equal(auth().roomChanging, false);
    const resumed = (await state.device('roadmap')).activeReplica;
    assert.deepEqual({ status: auth().status, lapsed: auth().lapsed, id: resumed.id, authPaused: resumed.meta.authPaused, outbox: resumed.outbox },
      { status: 'signed-in', lapsed: false, id: replica, authPaused: false, outbox: entries });
    assert.deepEqual(forgotten, []);
    assert.deepEqual(state.env.failures, []);
  });
}

test('the read that lapses the seat clears the cookie no live session holds once a lapse, across reloads, and again after the next sign-in lapses, keeping the account\'s copy', async (t) => {
  const state = await account(t);
  const calls = () => globalThis.fetch.mock.calls.map((call) => new URL(String(call.arguments[0])).pathname);
  const logouts = () => calls().filter((path) => path === '/v1/auth/logout').length;
  const mark = () => JSON.parse(localStorage.getItem('windmill:auth-hint'));
  const before = calls().length;
  state.server.signsIn(null);
  await state.auth().refresh();
  const lapse = calls().slice(before);
  await state.auth().refresh();
  t.mock.timers.tick(20000);
  await state.auth().refresh();
  const lapsed = { logouts: logouts(), hint: mark(), status: state.auth().status, lapsed: state.auth().lapsed,
    replica: state.engine.getSnapshot().state, outbox: (await state.device('roadmap')).activeReplica.outbox, forgotten: state.forgotten };
  await state.reload();
  await until(() => state.auth().lapsed);
  await state.auth().refresh();
  const reloaded = { logouts: logouts(), hint: mark() };
  state.server.signsIn({ id: 'A', name: 'Ada' });
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  const signedIn = { logouts: logouts(), hint: mark() };
  state.server.signsIn(null);
  await state.auth().refresh();
  assert.deepEqual({ lapse, lapsed, reloaded, signedIn, again: { logouts: logouts(), hint: mark() }, failures: state.env.failures }, {
    lapse: ['/v1/me', '/v1/me', '/v1/auth/logout'],
    lapsed: { logouts: 1, hint: { status: 'ghost', cleared: 'A' }, status: 'ghost', lapsed: true, replica: 'bound',
      outbox: state.entries, forgotten: [] },
    reloaded: { logouts: 1, hint: { status: 'ghost', cleared: 'A' } },
    signedIn: { logouts: 1, hint: { status: 'signed-in', user: { id: 'A', name: 'Ada' } } },
    again: { logouts: 2, hint: { status: 'ghost', cleared: 'A' } },
    failures: [],
  });
});

test('a clear that failed notes nothing, so the next page tries again, and a browser that lapsed with no mark clears once', async (t) => {
  const state = await account(t);
  let logout = 503;
  state.server.signsIn(null);
  state.server.answers['POST /v1/auth/logout'] = () => reply(logout);
  const logouts = () => state.server.count('POST /v1/auth/logout');
  const mark = () => JSON.parse(localStorage.getItem('windmill:auth-hint'));
  await state.auth().refresh();
  await state.auth().refresh();
  const failed = { logouts: logouts(), hint: mark(), lapsed: state.auth().lapsed };
  logout = 204;
  await state.reload();
  await until(() => state.auth().lapsed);
  const retried = { logouts: logouts(), hint: mark() };
  localStorage.setItem('windmill:auth-hint', JSON.stringify({ status: 'ghost' }));
  await state.reload();
  await until(() => state.auth().lapsed);
  await state.reload();
  await until(() => state.auth().lapsed);
  assert.deepEqual({ failed, retried, unmarked: { logouts: logouts(), hint: mark() } }, {
    failed: { logouts: 1, hint: { status: 'ghost' }, lapsed: true },
    retried: { logouts: 2, hint: { status: 'ghost', cleared: 'A' } },
    unmarked: { logouts: 3, hint: { status: 'ghost', cleared: 'A' } },
  });
});

test('a sign-in that arrives while an earlier sign-out still owes its session\'s end keeps its own session', async (t) => {
  const state = await account(t, { offline: true });
  assert.equal(await state.signsOut('keep'), true);
  const owed = state.replicas.sessions.map(({ engine }) => engine.owedSession());

  state.server.signsIn({ id: 'A', name: 'Ada' });
  state.env.connect(true);
  await state.reload();
  await state.auth().refresh();

  assert.deepEqual({ owed, status: state.auth().status, session: state.server.session, ended: state.server.asked.filter((request) => request.startsWith('DELETE')) },
    { owed: ['ses_1', 'ses_1', 'ses_1'], status: 'signed-in', session: 'ses_2', ended: ['DELETE /v1/sessions/ses_1', 'DELETE /v1/sessions/ses_1', 'DELETE /v1/sessions/ses_1'] });
});

test('a browser signed out all along reads no session at every refresh and never logs out', async (t) => {
  const state = await account(t, { me: null });
  await state.auth().refresh();
  t.mock.timers.tick(20000);
  await state.auth().refresh();
  await state.reload();
  await until(() => state.auth().status === 'ghost');
  await state.auth().refresh();
  assert.deepEqual({ status: state.auth().status, lapsed: state.auth().lapsed, replica: state.engine.getSnapshot().state,
    logouts: state.server.count('POST /v1/auth/logout') },
  { status: 'ghost', lapsed: false, replica: 'anon', logouts: 0 });
});

test('an account the page starts on with no connection is the cached one until the server answers for it, and a later blip does not unsay the answer', async (t) => {
  const state = await account(t);
  assert.equal(state.auth().confirmed, true);
  const answer = globalThis.fetch;
  let connected = false;
  t.mock.method(globalThis, 'fetch', async (...request) => {
    if (!connected) throw new TypeError('offline');
    return answer(...request);
  });

  await state.reload();
  await until(() => state.auth().status === 'signed-in');
  assert.deepEqual({ status: state.auth().status, account: state.auth().account, confirmed: state.auth().confirmed },
    { status: 'signed-in', account: { id: 'A', name: 'Ada' }, confirmed: false });

  connected = true;
  await state.auth().refresh();
  assert.deepEqual({ status: state.auth().status, confirmed: state.auth().confirmed }, { status: 'signed-in', confirmed: true });

  connected = false;
  await state.auth().refresh();
  assert.deepEqual({ status: state.auth().status, confirmed: state.auth().confirmed }, { status: 'signed-in', confirmed: true });

  connected = true;
  state.server.signsIn(null);
  await state.auth().refresh();
  assert.deepEqual({ status: state.auth().status, account: state.auth().account, confirmed: state.auth().confirmed },
    { status: 'ghost', account: null, confirmed: false });
});

test('a seat bound by a sign-in its page did not live to settle is neither signed out nor another account while the account cannot be read, and is settled by the next read', async (t) => {
  const state = await account(t);
  const settled = () => ({ status: state.auth().status, account: state.auth().account, held: state.held()[0] });
  state.server.answers['GET /v1/me'] = () => reply(503);

  const unread = [];
  for (const hint of [null, { status: 'ghost' }, { status: 'signed-in', user: { id: 'B', name: 'Bea' } }]) {
    localStorage.setItem('windmill:auth-hint', JSON.stringify(hint));
    await state.reload();
    await state.auth().refresh();
    unread.push(settled());
  }
  delete state.server.answers['GET /v1/me'];
  await state.auth().refresh();

  const unsettled = { status: 'loading', account: null, held: 'bound A, 1 unsent' };
  assert.deepEqual({ unread, read: settled() }, {
    unread: [unsettled, unsettled, unsettled],
    read: { ...unsettled, status: 'signed-in', account: { id: 'A', name: 'Ada' } },
  });
});

test('the document\'s data is ready for whoever holds Roadmap\'s store, where another product\'s store is not bound yet', async (t) => {
  const state = await account(t);
  await state.engineOf('gym').finishSignOut({ choice: 'keep' });
  state.server.answers['GET /v1/me'] = () => reply(503);

  await state.reload();
  await state.auth().refresh();

  const { phase, owner } = state.auth().dataScope.getSnapshot();
  assert.deepEqual({ held: state.held(), phase, owner }, {
    held: ['bound A, 1 unsent', 'bound A, 0 unsent', 'anon, 0 unsent'], phase: 'ready', owner: { kind: 'account', id: 'A' },
  });
});

test('each read of the account tells the engine whether the server answered, so a page whose engine sends nothing knows when it is out of reach', async (t) => {
  const state = await account(t);
  state.server.signsIn(null);
  await state.auth().refresh();
  const answer = globalThis.fetch;
  let server = 'down';
  t.mock.method(globalThis, 'fetch', async (...request) => {
    if (server === 'down') throw new TypeError('Failed to fetch');
    if (server === 'failing') return { ok: false, status: 503, json: async () => ({}) };
    return answer(...request);
  });
  const told = [];
  for (const next of ['down', 'up', 'failing', 'up']) {
    server = next;
    await state.auth().refresh();
    told.push([next, state.engine.getSnapshot().connection, state.auth().status]);
  }
  assert.deepEqual(told, [['down', 'unreachable', 'ghost'], ['up', 'online', 'ghost'], ['failing', 'unreachable', 'ghost'], ['up', 'online', 'ghost']]);
  assert.equal(Object.values(state.services).flatMap(({ requests }) => requests).filter(({ endpoint }) => endpoint !== 'hello').length, 0, 'the paused replica sent nothing of its own');
});

test('each replica is told the replica its session last pushed for to its own service, and only a store that never held it was cleared, which it tells once', async (t) => {
  const state = await account(t);
  const activeReplicas = Object.fromEntries(state.replicas.sessions.map(({ pushedReplicaKey, engine }) => [pushedReplicaKey, engine.getSnapshot().replica]));
  const cleared = () => ({ stores: state.replicas.sessions.filter(({ engine }) => engine.getSnapshot().storeCleared).map(({ product }) => product),
    told: state.env.events.filter(({ name }) => name === 'sync-store-cleared').length });

  state.server.pushedReplicas = activeReplicas;
  await state.auth().refresh();
  const held = cleared();
  state.server.pushedReplicas = { ...activeReplicas, gymReplica: `rp_${'e'.repeat(32)}` };
  await state.auth().refresh();
  await state.auth().refresh();

  assert.deepEqual({ held, gymLost: cleared(), status: state.auth().status, failures: state.env.failures },
    { held: { stores: [], told: 0 }, gymLost: { stores: ['gym'], told: 1 }, status: 'signed-in', failures: [] });
});

test('the seat-change hook runs before a sign-out finishes and before a sign-in binds the device, never at a refresh of the bound account', async (t) => {
  const state = await account(t);
  const seen = [];
  t.mock.method(gymRoutes.sync, 'seatWillChange', async (engine) => {
    const { state, account } = engine.getSnapshot();
    seen.push({ state, account, signingOut: engine.signingOut });
  });
  const forgets = t.mock.method(gymRoutes.sync, 'signOutForgets', () => { seen.push('forgets'); return null; });
  await state.auth().refresh();
  assert.deepEqual(seen, []);
  const finished = state.auth().signOut();
  await state.flushEnds();
  await questionAsked(() => state.decision().question);
  assert.deepEqual(seen, [], 'the question comes first');
  await state.decision().onDecision('keep');
  assert.equal(await finished, true);
  state.server.signsIn({ id: 'A', name: 'Ada' });
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  assert.deepEqual({ seen, forgets: forgets.mock.callCount(), status: state.auth().status, replica: state.engine.getSnapshot().state },
    { seen: [{ state: 'bound', account: 'A', signingOut: true }, 'forgets', { state: 'anon', account: null, signingOut: false }],
      forgets: 1, status: 'signed-in', replica: 'bound' });
});

test('a sign-in, an account switch and a sign-out reach every replica of the device', async (t) => {
  const state = await account(t, { offline: true });
  const signedIn = state.held();

  state.server.signsIn({ id: 'B', name: 'Bea' });
  await state.auth().refresh();
  const switched = state.held();

  const finished = state.auth().signOut();
  await questionAsked(() => state.decision().question);
  const { parts, ...asked } = state.decision().question;
  await state.decision().onDecision('keep');

  assert.deepEqual({ signedIn, switched, asked, parts: parts.map(({ session }) => session.product), departed: await finished, signedOut: state.held(), status: state.auth().status }, {
    signedIn: ['bound A, 1 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'],
    switched: ['bound B, 0 unsent', 'bound B, 0 unsent', 'bound B, 0 unsent'],
    asked: { complete: false, unsent: 0, ready: 0, sent: 0, counted: [] },
    parts: ['roadmap', 'journal', 'gym'],
    departed: true,
    signedOut: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 0 unsent'],
    status: 'ghost',
  });
});

test('each store opens with its own product\'s hooks alone, and a hook\'s throw reaches its engine', async (t) => {
  const broken = new Error('product hook failed');
  gymRoutes.sync.rewriteDeviceValue = () => { throw broken; };
  t.after(() => { delete gymRoutes.sync.rewriteDeviceValue; });
  t.mock.method(gymRoutes.sync, 'onPushResult', () => { throw broken; });
  const { opened } = await account(t);

  assert.deepEqual({
    renamed: [
      opened.roadmap.renameDeviceKey('roadmap', 'made:t_00000000000000b2', 'tree', 't_00000000000000b2', 't_00000000000000c3'),
      opened.roadmap.renameDeviceKey('roadmap', 'landing:t_00000000000000b2', 'tree', 't_00000000000000b2', 't_00000000000000c3'),
      opened.gym.renameDeviceKey('gym', 'movementOrder:session2', 'session', 'session2', 'session1'),
    ],
    merged: opened.roadmap.mergeDeviceRow('roadmap', 'landing:t_00000000000000c3', { nodes: ['a'] }, { nodes: ['b'], revived: ['c'] }),
    own: Object.fromEntries(Object.entries(opened).map(([product, { rewriteDeviceValue, renameDeviceKey, mergeDeviceRow, adoptDeviceRows }]) =>
      [product, Object.entries({ rewriteDeviceValue, renameDeviceKey, mergeDeviceRow, adoptDeviceRows }).filter(([, hook]) => hook).map(([name]) => name)])),
  }, {
    renamed: [null, 'landing:t_00000000000000c3', 'movementOrder:session1'],
    merged: { nodes: ['a', 'b'], edges: [], revived: ['c'], names: [] },
    own: { roadmap: ['renameDeviceKey', 'mergeDeviceRow'], journal: [], gym: ['rewriteDeviceValue', 'renameDeviceKey', 'adoptDeviceRows'] },
  });
  assert.throws(() => opened.gym.rewriteDeviceValue('gym', 'movementOrder:session2', {}, 'session', 'session2', 'session1'), broken);
  assert.throws(() => opened.gym.onPushResult({}), broken);
});

test('a sign-in waits through a read of the account the server failed, though sync answers, and binds with the next one, its seat-change hook run before', async (t) => {
  const state = await account(t);
  await signedOutWithRoadmap(state);
  const seats = [];
  t.mock.method(gymRoutes.sync, 'seatWillChange', async (engine) => { seats.push(engine.getSnapshot().state); });
  state.server.signsIn({ id: 'A', name: 'Ada' });
  state.server.answers['GET /v1/me'] = () => reply(503);

  await state.reload();
  await state.auth().refresh();
  const waited = { status: state.auth().status, held: state.held(), seats: [...seats] };
  delete state.server.answers['GET /v1/me'];
  t.mock.timers.tick(20000);
  await until(() => state.auth().status === 'signed-in');

  assert.deepEqual({ waited, held: state.held(), seats }, {
    waited: { status: 'ghost', held: ['anon, 1 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], seats: [] },
    held: ['bound A, 2 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'],
    seats: ['anon'],
  });
});

test('a sign-in the engine has completed binds the browser\'s AI installation, once while the account stays: a bind that fails is asked again at the next sign-in, and a settled one is marked and asked no more', async (t) => {
  const state = await account(t);
  localStorage.setItem('windmill:ai-installation', 'A'.repeat(43));
  const seen = [];
  const binds = [reply(503, { error: 'Anonymous AI access could not be linked.', code: 'ai_accounting_unavailable' }), reply(200, { bound: true, allowance: {} })];
  state.server.answers['POST /v1/ai/installations/bind'] = ({ headers, credentials, body }) => {
    const answer = binds.shift();
    seen.push({ replica: state.engine.getSnapshot().state, credentials, headers, body, answered: answer.status });
    return answer;
  };

  const signedIn = [];
  for (const asked of [1, 2, 2]) {
    assert.equal(await state.signsOut('keep'), true);
    state.server.signsIn({ id: 'A', name: 'Ada' });
    await state.auth().signIn({ id: 'A', name: 'Ada' });
    await until(() => seen.length === asked);
    for (let read = 0; read < 2; read += 1) {
      t.mock.timers.tick(20000);
      await state.auth().refresh();
    }
    signedIn.push({ status: state.auth().status, replica: state.engine.getSnapshot().state, asked: seen.length });
  }

  const bind = (answered) => ({ replica: 'bound', credentials: 'include', headers: { 'Content-Type': 'application/json', 'X-Windmill-Installation': 'A'.repeat(43) }, body: '{}', answered });
  assert.deepEqual({ signedIn, seen, kept: localStorage.getItem('windmill:ai-installation'), settled: localStorage.getItem('windmill:ai-installation:settled') }, {
    signedIn: [{ status: 'signed-in', replica: 'bound', asked: 1 }, { status: 'signed-in', replica: 'bound', asked: 2 }, { status: 'signed-in', replica: 'bound', asked: 2 }],
    seen: [bind(503), bind(200)],
    kept: 'A'.repeat(43),
    settled: '1',
  });
});

// A sign-in whose question stands: a browser signed out with a roadmap, holding an installation, whose account holds
// roadmaps too, and every bind request it sends kept with the replica's state and whether the question stood when it left.
async function standingQuestion(t) {
  const state = await account(t);
  await signedOutWithRoadmap(state);
  saysHeld(state.services.roadmap);
  localStorage.setItem('windmill:ai-installation', 'B'.repeat(43));
  const binds = [];
  state.server.answers['POST /v1/ai/installations/bind'] = () => {
    binds.push({ replica: state.engine.getSnapshot().state, question: Boolean(state.decision().question) });
    return reply(200, { bound: true, allowance: {} });
  };

  state.server.signsIn({ id: 'A', name: 'Ada' });
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  assert.ok(state.decision().question, 'the sign-in question stands');
  for (let read = 0; read < 3; read += 1) {
    t.mock.timers.tick(20000);
    await state.auth().refresh();
  }
  return { state, binds };
}

test('while a sign-in question stands the installation is not bound, at the sign-in or at any read of the account; answering it binds once, the device the account\'s', async (t) => {
  const { state, binds } = await standingQuestion(t);
  const whileItStood = [...binds];
  await state.decision().onDecision('add');
  await until(() => binds.length === 1);
  for (let read = 0; read < 3; read += 1) {
    t.mock.timers.tick(20000);
    await state.auth().refresh();
  }
  assert.deepEqual({ whileItStood, binds, status: state.auth().status }, { whileItStood: [], binds: [{ replica: 'bound', question: false }], status: 'signed-in' });
});

test('a sign-in cancelled at its question binds nothing: the browser is signed out, its installation its own', async (t) => {
  const { state, binds } = await standingQuestion(t);
  await state.decision().onCancel();
  t.mock.timers.tick(20000);
  await state.auth().refresh();
  assert.deepEqual({ binds, status: state.auth().status, replica: state.engine.getSnapshot().state,
    kept: localStorage.getItem('windmill:ai-installation'), settled: localStorage.getItem('windmill:ai-installation:settled') },
  { binds: [], status: 'ghost', replica: 'anon', kept: 'B'.repeat(43), settled: null });
});

test('a page whose question stands, told another tab cancelled that sign-in, closes the question and is signed out, its work kept', async (t) => {
  const { state } = await standingQuestion(t);
  const others = await Promise.all(state.replicas.sessions.map(({ product }) => state.otherTab(product)));
  for (const other of others) await other.cancelSignIn(state.server.session);
  state.server.signsIn(null);

  state.broadcasts[0].onmessage({ data: { type: 'sign-in-cancelled' } });
  await until(() => !state.decision().question);
  await state.auth().refresh();

  assert.deepEqual({ status: state.auth().status, lapsed: state.auth().lapsed, held: state.held() },
    { status: 'ghost', lapsed: false, held: ['anon, 1 unsent', 'anon, 0 unsent', 'anon, 0 unsent'] });
});

test('a different account after a lapse keeps its own replica and invokes roadmap account cleanup once', async (t) => {
  const state = await account(t);
  state.server.signsIn(null);
  await state.auth().refresh();
  state.server.signsIn({ id: 'B', name: 'Bea' });
  await state.auth().signIn({ id: 'B', name: 'Bea' });
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: 'B' }]);
  const device = await state.device('roadmap');
  assert.deepEqual({ status: state.auth().status, lapsed: state.auth().lapsed,
    account: state.engine.getSnapshot().account, outbox: device.activeReplica.outbox },
  { status: 'signed-in', lapsed: false, account: 'B', outbox: [] });
  const retained = device.replicas.find((replica) => replica.id === state.replica);
  assert.equal(retained.meta.state, 'dormant');
  assert.deepEqual(retained.outbox, state.entries);
});

test('a confirmed replacement hides the room synchronously until its product cleanup finishes', async (t) => {
  const state = await account(t);
  state.server.signsIn(null);
  await state.auth().refresh();
  let release;
  const cleanup = new Promise((resolve) => { release = resolve; });
  roadmapRoutes.forgetDevice.mock.mockImplementation(async (change) => {
    state.forgotten.push(change);
    await cleanup;
  });
  const me = { id: 'B', name: 'Bea' };
  state.server.signsIn(me);
  const signingIn = state.auth().signIn(me);
  assert.equal(state.auth().roomChanging, true);
  await until(() => state.forgotten.length === 1);
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: 'B' }]);
  assert.equal(state.auth().roomChanging, true);
  release();
  await signingIn;
  assert.equal(state.auth().account.id, 'B');
  assert.equal(state.auth().roomChanging, false);
});

test('a refreshed replacement hides the room before waiting for engine restoration', async (t) => {
  const state = await account(t);
  let release;
  const restoring = new Promise((resolve) => { release = resolve; });
  const me = { id: 'B', name: 'Bea' };
  state.server.signsIn(me);
  state.server.answers['GET /v1/me'] = () => ({ ok: true, status: 200, json: async () => {
    Object.defineProperty(state.engine, 'restoring', { value: restoring });
    return { user: me, session: state.server.session };
  } });
  const refreshing = state.auth().refresh();
  await until(() => state.auth().roomChanging);
  assert.equal(state.engine.getSnapshot().account, 'A');
  assert.deepEqual(state.forgotten, []);
  release();
  await refreshing;
  assert.equal(state.auth().account.id, 'B');
  assert.equal(state.auth().roomChanging, false);
});

for (const returning of ['B', 'A']) {
  test(`an older queued account settlement cannot expose the room after ${returning === 'A' ? 'B then A are' : 'B is'} confirmed`, async (t) => {
    const state = await account(t);
    const { hearSession } = state.engine;
    let releaseOlder, olderSettling = false, releaseCleanup;
    const older = new Promise((resolve) => { releaseOlder = resolve; });
    const cleanup = new Promise((resolve) => { releaseCleanup = resolve; });
    t.mock.method(state.engine, 'hearSession', async (...read) => {
      const heard = await hearSession(...read);
      if (!olderSettling) { olderSettling = true; await older; }
      return heard;
    });
    roadmapRoutes.forgetDevice.mock.mockImplementation(async (change) => {
      state.forgotten.push(change);
      await cleanup;
    });
    const priorSignIn = state.auth().signIn({ id: 'A', name: 'Ada' });
    await until(() => olderSettling);
    const me = { id: 'B', name: 'Bea' };
    state.server.signsIn(me);
    const replacement = state.auth().signIn(me);
    const latest = returning === 'A' ? { id: 'A', name: 'Ada' } : me;
    state.server.signsIn(latest);
    const finalSignIn = returning === 'A' ? state.auth().signIn(latest) : replacement;
    assert.equal(state.auth().roomChanging, true);
    releaseOlder();
    await priorSignIn;
    assert.equal(state.auth().roomChanging, true);
    // The browser's last session is what binds, so where that is A's again nobody leaves.
    if (returning === 'B') await until(() => state.forgotten.length === 1);
    assert.equal(state.auth().roomChanging, true);
    releaseCleanup();
    await replacement;
    await finalSignIn;
    assert.deepEqual({ account: state.auth().account.id, forgotten: state.forgotten }, { account: returning, forgotten: returning === 'B' ? [{ previous: 'A', next: 'B' }] : [] });
    assert.equal(state.auth().roomChanging, false);
  });
}

test('a reload with cleanup owed starts with the room hidden and waits for the wipe', async (t) => {
  const state = await account(t);
  await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  let release;
  const cleanup = new Promise((resolve) => { release = resolve; });
  roadmapRoutes.forgetDevice.mock.mockImplementation(async (change) => {
    state.forgotten.push(change);
    await cleanup;
  });
  state.server.signsIn({ id: 'B', name: 'Bea' });
  await state.reload();
  assert.equal(state.auth().roomChanging, true);
  await until(() => state.forgotten.length === 1);
  assert.equal(state.auth().roomChanging, true);
  release();
  await until(() => state.auth().status === 'signed-in');
  assert.equal(state.auth().account.id, 'B');
  assert.equal(state.auth().roomChanging, false);
});

test('failed replacement cleanup keeps the room hidden until a successful retry', async (t) => {
  const state = await account(t);
  roadmapRoutes.forgetDevice.mock.mockImplementation(() => { throw new Error('device-cleanup-refused'); });
  const me = { id: 'B', name: 'Bea' };
  state.server.signsIn(me);
  await assert.rejects(state.auth().signIn(me), /device-cleanup-refused/);
  assert.equal(state.auth().roomChanging, true);
  assert.equal(state.engine.cleanupOwed().account, 'A');
  roadmapRoutes.forgetDevice.mock.mockImplementation((change) => state.forgotten.push(change));
  await state.auth().refresh();
  assert.equal(state.auth().account.id, 'B');
  assert.equal(state.auth().roomChanging, false);
});

test('an explicit sign-out broadcast still clears roadmap work instead of becoming a lapse', async (t) => {
  const state = await account(t);
  state.server.signsIn(null);
  state.broadcasts[0].onmessage({ data: { type: 'signed-out' } });
  await until(() => state.auth().status === 'ghost');
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: null }]);
  assert.equal(state.auth().lapsed, false);
  assert.equal(state.engine.getSnapshot().state, 'anon');
});

test('an account closed here leaves every store, tells each product its departure was a closure, and ends the session it was asked by', async (t) => {
  const state = await account(t);
  const journalForgot = [];
  t.mock.method(journalRoutes, 'forgetDevice', (change) => journalForgot.push(change));
  state.server.answers['DELETE /v1/me'] = () => reply(200, { closingOn: '2026-12-24', closesMs: 1 });

  const closing = state.auth().closeAccount('A');
  await state.flushEnds();
  await closing;

  const change = { previous: 'A', next: null, closed: true };
  assert.deepEqual({ forgotten: state.forgotten, journalForgot, held: state.held(), status: state.auth().status, session: state.server.session,
    closing: await Promise.all(state.replicas.sessions.map(({ product }) => state.closure(product))) }, {
    forgotten: [change], journalForgot: [change], held: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], status: 'ghost', session: null,
    closing: [null, null, null],
  });
});

test('a tab that missed another\'s sign-out signs its document out at its next read, though the account cannot be read and one cut short after the first store included, and each product forgets once', async (t) => {
  const outcomes = [];
  const whole = ['roadmap', 'journal', 'gym'];
  for (const { signedOut, unread } of [{ signedOut: whole }, { signedOut: ['roadmap'] }, { signedOut: whole, unread: true }, { signedOut: ['roadmap'], unread: true }]) await t.test(`${signedOut.join(', ')}${unread ? ', unread' : ''}`, async (each) => {
    const state = await account(each);
    if (unread) state.server.answers['GET /v1/me'] = () => reply(503);
    const journalForgot = [];
    each.mock.method(journalRoutes, 'forgetDevice', (change) => journalForgot.push(change));
    for (const product of signedOut) {
      await (await state.otherTab(product)).finishSignOut({ choice: 'keep' });
      await state.engineOf(product).refresh();
    }

    await state.auth().refresh();

    outcomes.push({ forgotten: state.forgotten, journalForgot, held: state.held(), status: state.auth().status, lapsed: state.auth().lapsed });
  });

  const signedOut = { forgotten: [{ previous: 'A', next: null }], journalForgot: [{ previous: 'A', next: null }],
    held: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], status: 'ghost', lapsed: false };
  assert.deepEqual(outcomes, [signedOut, signedOut, signedOut, signedOut]);
});

test('a page that settled as signed out says the session ended, not that it is signed out, once another tab bound the stores to an account whose session is over before this page read it', async (t) => {
  const state = await account(t, { me: null });
  const before = { status: state.auth().status, lapsed: state.auth().lapsed };
  state.server.signsIn({ id: 'B', name: 'Bea' });
  for (const { product } of state.replicas.sessions) assert.equal((await signIn(await state.otherTab(product), 'B')).complete, true);
  state.server.signsIn(null);

  await state.auth().refresh();

  assert.deepEqual({ before, status: state.auth().status, lapsed: state.auth().lapsed, held: state.held() },
    { before: { status: 'ghost', lapsed: false }, status: 'ghost', lapsed: true, held: ['bound B, 1 unsent', 'bound B, 0 unsent', 'bound B, 0 unsent'] });
});

test('a sign-out cut short after the seat\'s store is finished once its closed tab\'s sign-out goes from the others, though the account cannot be read, its session\'s end sent or still owed', async (t) => {
  const outcomes = [];
  for (const ends of [204, 503]) await t.test(`the end answers ${ends}`, async (each) => {
    const state = await account(each, { offline: true });
    const { session } = state.server;
    state.server.answers['GET /v1/me'] = () => reply(503);
    state.server.answers[`DELETE /v1/sessions/${session}`] = () => reply(ends);
    state.auth().signOut();
    await questionAsked(() => state.decision().question);
    await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });

    state.env.connect(true);
    await state.reload();
    for (const { engine } of state.replicas.sessions) await engine.start();
    await until(() => state.replicas.sessions.every(({ engine }) => engine.leader));
    await state.auth().refresh();
    const cut = { stands: state.replicas.sessions.map(({ engine }) => engine.signingOut), held: state.held() };
    state.env.timers.advance(1000);
    await until(() => state.auth().status === 'ghost');

    outcomes.push({ cut, held: state.held(), lapsed: state.auth().lapsed, forgotten: state.forgotten,
      owed: state.engineOf('journal').owedSession() === session });
  });

  const signedOut = { cut: { stands: [false, true, true], held: ['anon, 0 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'] },
    held: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], lapsed: false, forgotten: [{ previous: 'A', next: null }] };
  assert.deepEqual(outcomes, [{ ...signedOut, owed: false }, { ...signedOut, owed: true }]);
});

test('a page that signs in while another tab still ends the session of a sign-out cut short is signed in as soon as that end lands', async (t) => {
  const state = await account(t);
  const { session } = state.server;
  const gym = await state.otherTab('gym');
  for (const engine of [...state.replicas.sessions.map(({ engine }) => engine), gym]) await engine.start();
  await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });

  // While the page ends the journal's session the other tab signs the gym out, whose own end is on its way until it `lands`.
  let finished, lands;
  const landed = new Promise((resolve) => { lands = resolve; });
  state.server.answers[`DELETE /v1/sessions/${session}`] = async () => {
    if (finished) await landed;
    else {
      finished = gym.finishSignOut({ choice: 'keep', deviceCleanup: true });
      await until(() => gym.owedSession() === session);
    }
    return reply(204);
  };

  state.server.signsIn({ id: 'A', name: 'Ada' });
  const arrived = state.server.session;
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  const meanwhile = { status: state.auth().status, held: state.held() };

  lands();
  await finished;
  await until(() => state.auth().status === 'signed-in');

  assert.deepEqual({ meanwhile, held: state.held(), alerts: state.alerts(), session: state.server.session }, {
    meanwhile: { status: 'ghost', held: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 0 unsent'] },
    held: ['bound A, 1 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'], alerts: [], session: arrived,
  });
});

test('a page whose read of the account comes back to a sign-out another tab began meanwhile reads again as soon as that sign-out goes', async (t) => {
  const state = await account(t);
  let answers;
  const answered = new Promise((resolve) => { answers = resolve; });
  const { user, session } = state.server;
  state.server.answers['GET /v1/me'] = async () => {
    await answered;
    return reply(200, { user, session });
  };
  await state.reload();
  const gym = await state.otherTab('gym');
  for (const engine of [...state.replicas.sessions.map(({ engine }) => engine), gym]) await engine.start();

  const begun = gym.beginSignOut();
  const { timers } = state.env;
  const flushEnd = timers.time + CONSTANTS.SIGNOUT_FLUSH_MS;
  await until(() => [...timers.tasks.values()].some(({ at }) => at === flushEnd));
  timers.advance(CONSTANTS.SIGNOUT_FLUSH_MS);
  await begun;
  await until(() => state.engineOf('gym').signingOut);
  answers();
  for (let turn = 0; turn < 20; turn += 1) await tick();
  const meanwhile = state.auth().status;
  await gym.cancelSignOut();
  await until(() => state.auth().status === 'signed-in');

  assert.deepEqual({ meanwhile, held: state.held() }, { meanwhile: 'loading', held: ['bound A, 1 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'] });
});

test('the refused-device line stands in the shell until a surface that says it holds it, and comes back when that surface goes', async (t) => {
  const state = await account(t);
  state.replicas.seat.publish({ ready: false, error: true });
  const said = () => elementsOf(state.view.tree).filter((node) => node.props.role === 'alert').map(textOf);
  state.view.redraw();
  assert.deepEqual(said(), ['Couldn’t open this device’s saved work. Reload to try again.']);
  const release = state.auth().holdDeviceLine();
  assert.deepEqual(said(), []);
  release();
  assert.deepEqual(said(), ['Couldn’t open this device’s saved work. Reload to try again.']);
});

test('the global offline notice yields only to a published offline status, including an anonymous device owner', async (t) => {
  const state = await account(t);
  state.server.signsIn(null);
  await state.auth().refresh();
  state.replicas.seat.publish({ online: false });
  const notices = () => elementsOf(state.view.tree).filter((node) => node.props.role === 'status').map(textOf);
  const offlineNotice = ['Offline. Coach, echoes, voice and export need a connection.'];
  state.view.redraw();
  assert.deepEqual(notices(), offlineNotice);
  const { registerRoomStatus } = await loadScreen('shell/roomStatus.js');
  const room = registerRoomStatus();
  t.after(room.release);
  state.view.redraw();
  assert.deepEqual(notices(), offlineNotice);
  for (const status of [
    { line: ANONYMOUS_OWNER, narrow: 'device' },
    { line: LAPSED_SESSION, narrow: 'device' },
    { line: SYNC_STATUS.saving, narrow: 'announce' },
    { line: SYNC_STATUS.offline },
  ]) {
    room.publish(status);
    state.view.redraw();
    assert.deepEqual(notices(), offlineNotice);
  }
  room.publish({ line: SYNC_STATUS.offline, connectivity: 'offline' });
  state.view.redraw();
  assert.deepEqual(notices(), []);
  room.publish(null);
  state.view.redraw();
  assert.deepEqual(notices(), offlineNotice);
  room.release();
  state.view.redraw();
  assert.deepEqual(notices(), offlineNotice);
});

for (const returning of ['A', 'B']) {
  test(`a lapsed document reload restores the durable holder before ${returning} signs in`, async (t) => {
    const state = await account(t);
    state.server.signsIn(null);
    await state.auth().refresh();
    await state.reload();
    await until(() => state.auth().status === 'ghost');
    assert.equal(state.auth().lapsed, true);
    assert.deepEqual(state.forgotten, []);
    const user = { id: returning, name: returning };
    state.server.signsIn(user);
    await state.auth().signIn(user);
    assert.deepEqual(state.forgotten, returning === 'A' ? [] : [{ previous: 'A', next: 'B' }]);
    assert.equal(state.auth().status, 'signed-in');
    assert.equal(state.engine.getSnapshot().account, returning);
    assert.deepEqual((await state.device('roadmap')).activeReplica.outbox, returning === 'A' ? state.entries : []);
    assert.deepEqual(state.env.failures, []);
  });
}


for (const interruption of ['question', 'service out of reach']) {
  test(`an interrupted account replacement keeps cleanup owed through a ${interruption} and reload`, async (t) => {
    const state = await account(t);
    state.server.signsIn(null);
    await state.auth().refresh();
    for (const { engine } of state.replicas.sessions) await engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
    await state.engine.commit('self/roadmap', roadmap('t_0000000000000002'));
    state.server.signsIn({ id: 'B', name: 'Bea' });
    if (interruption === 'question') saysHeld(state.services.roadmap);
    else isOutOfReach(state.services.roadmap);

    const { complete, failed = false, due = [] } = await signIn(state.engine, 'B');
    assert.deepEqual({ complete, failed, asked: due.length, cleanup: state.engine.cleanupOwed(), forgotten: state.forgotten },
      { complete: false, failed: interruption !== 'question', asked: interruption === 'question' ? 1 : 0, cleanup: { account: 'A', token: '1' }, forgotten: [] });

    if (interruption !== 'question') state.services.roadmap.onEvery(null);
    await state.reload();
    if (interruption === 'question') {
      await questionAsked(() => state.decision().question);
      await state.decision().onDecision('add');
    }
    await until(() => state.auth().status === 'signed-in');
    assert.deepEqual({ forgotten: state.forgotten, held: state.held(), cleanup: state.engine.cleanupOwed() },
      { forgotten: [{ previous: 'A', next: null }], held: ['bound B, 1 unsent', 'bound B, 0 unsent', 'bound B, 0 unsent'], cleanup: null });
  });
}

test('an explicit sign-out interrupted before the product wipe resumes it while signed out after reload', async (t) => {
  const state = await account(t);
  await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  state.server.signsIn(null);
  assert.deepEqual(state.engine.cleanupOwed(), { account: 'A', token: '1' });
  assert.deepEqual(state.forgotten, []);
  await state.reload();
  await until(() => state.auth().status === 'ghost');
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: null }]);
  assert.equal(state.engine.cleanupOwed(), null);
  assert.equal(state.auth().lapsed, false);
});

test('a failed product wipe retains its durable intent until a later refresh succeeds', async (t) => {
  const state = await account(t);
  await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  state.server.signsIn(null);
  let attempts = 0;
  roadmapRoutes.forgetDevice.mock.mockImplementation((change) => {
    attempts++;
    if (attempts === 1) throw new Error('device-cleanup-refused');
    state.forgotten.push(change);
  });
  await state.reload();
  await until(() => elementsOf(state.view.tree).some((node) => node.props.role === 'alert'));
  assert.deepEqual(state.engine.cleanupOwed(), { account: 'A', token: '1' });
  assert.deepEqual(state.forgotten, []);
  await state.auth().refresh();
  assert.equal(attempts, 2);
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: null }]);
  assert.equal(state.engine.cleanupOwed(), null);
});

test('an incomplete discard decision does not owe product cleanup', async (t) => {
  const state = await account(t);
  const result = await state.engine.finishSignOut({ choice: 'discard', counted: [], deviceCleanup: true });
  assert.equal(result.complete, false);
  assert.equal(state.engine.getSnapshot().state, 'bound');
  assert.equal(state.engine.cleanupOwed(), null);
  assert.deepEqual(state.forgotten, []);
});


test('a failed explicit sign-out wipe retries in the same document after the replica is anonymous', async (t) => {
  const state = await account(t, { offline: true });
  state.server.signsIn(null);
  let attempts = 0;
  roadmapRoutes.forgetDevice.mock.mockImplementation((change) => {
    attempts++;
    if (attempts === 1) throw new Error('device-cleanup-refused');
    state.forgotten.push(change);
  });
  const finished = state.auth().signOut();
  await questionAsked(() => state.decision().question);
  await state.decision().onDecision('keep');
  assert.equal(state.engine.getSnapshot().state, 'anon');
  assert.equal(state.engine.cleanupOwed().account, 'A');
  assert.equal(state.decision().error, true);
  await state.decision().onDecision('keep');
  assert.equal(await finished, true);
  assert.equal(state.engine.cleanupOwed(), null);
  assert.deepEqual(state.forgotten.map(({ navigation, ...change }) => change), [{ previous: 'A', next: null }]);
  assert.equal(typeof state.forgotten[0].navigation.navigate, 'function');
  assert.deepEqual({ status: state.auth().status, lapsed: state.auth().lapsed }, { status: 'ghost', lapsed: false });
});

test('replaying stored cleanup confirms no arriving account', async (t) => {
  const state = await account(t);
  await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  state.server.signsIn(null);
  const { confirmDeviceOwner, deviceOwner } = await import('../../../src/products/roadmap/persistence/deviceOwner.js');
  roadmapRoutes.forgetDevice.mock.mockImplementation((change) => {
    state.forgotten.push(change);
    confirmDeviceOwner(change.next);
  });
  await state.reload();
  await until(() => state.auth().status === 'ghost');
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: null }]);
  assert.equal(deviceOwner(), null);
});


test('finishing an old cleanup cannot acknowledge a newer departure by the same account', async (t) => {
  const state = await account(t);
  await state.engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  state.server.signsIn(null);
  let started;
  let release;
  const began = new Promise((resolve) => { started = resolve; });
  const delayed = new Promise((resolve) => { release = resolve; });
  roadmapRoutes.forgetDevice.mock.mockImplementation(async () => { started(); await delayed; });
  const refresh = state.auth().refresh();
  await began;
  // Meanwhile another tab signs the same account in, and out again.
  const other = await state.otherTab('roadmap');
  state.server.signsIn({ id: 'A', name: 'Ada' });
  assert.equal((await signIn(other, 'A')).complete, true);
  await other.finishSignOut({ choice: 'keep', deviceCleanup: true });
  state.server.signsIn(null);
  const newer = other.cleanupOwed();
  release();
  await refresh;
  await state.engine.refresh();
  assert.deepEqual({ owed: state.engine.cleanupOwed(), account: newer.account }, { owed: newer, account: 'A' });
});

test('voluntary sign-out waits for admission before engine cleanup and cancellation leaves the account intact', async (t) => {
  const state = await account(t, { offline: true });
  const begin = t.mock.method(state.engine, 'beginSignOut');
  let notice;
  const release = registerNavigationGuard({ blocked: ({ kind }) => kind === 'sign-out', onBlocked: (value) => { notice = value; }, onUnrestorableNavigation() {} });
  t.after(release);
  const cancelled = state.auth().signOut();
  assert.deepEqual(notice.context, { kind: 'sign-out' });
  assert.equal(Object.isFrozen(notice.context), true);
  assert.equal(state.auth().signOut(), cancelled);
  assert.equal(begin.mock.callCount(), 0);
  assert.equal(state.auth().roomChanging, false);
  assert.equal(state.auth().status, 'signed-in');
  assert.deepEqual(state.forgotten, []);
  notice.cancel();
  notice.proceed();
  assert.equal(await cancelled, false);
  assert.equal(begin.mock.callCount(), 0);

  const allowed = state.auth().signOut();
  assert.equal(state.auth().signOut(), allowed);
  notice.proceed();
  notice.proceed();
  await questionAsked(() => state.decision().question);
  assert.equal(begin.mock.callCount(), 1);
  await state.decision().onCancel();
  assert.equal(await allowed, false);
  assert.equal(state.auth().status, 'signed-in');
  assert.deepEqual(state.forgotten, []);
});

test('an observed replacement account completes security cleanup without asking the voluntary guard', async (t) => {
  const state = await account(t);
  const release = registerNavigationGuard({ blocked: () => true,
    onBlocked() { assert.fail('account replacement is forced cleanup'); }, onUnrestorableNavigation() {} });
  t.after(release);
  state.server.signsIn({ id: 'B', name: 'Bea' });
  await state.auth().refresh();
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: 'B' }]);
  assert.equal(state.auth().account.id, 'B');
  assert.equal(state.auth().roomChanging, false);
});

test('document scope fences before replacement publication and reuses the ticket through cleanup', async (t) => {
  const state = await account(t);
  const scope = state.auth().dataScope;
  assert.deepEqual(scope.getSnapshot(), { epoch: 1, phase: 'ready', owner: { kind: 'account', id: 'A' } });
  const previous = scope.getSnapshot();
  const invalidations = [];
  t.mock.method(roadmapRoutes.session, 'invalidateAccount', () => invalidations.push(scope.getSnapshot()));
  let release;
  const cleanup = new Promise((resolve) => { release = resolve; });
  roadmapRoutes.forgetDevice.mock.mockImplementation(() => cleanup);
  state.server.signsIn({ id: 'B', name: 'Bea' });
  const signIn = state.auth().signIn({ id: 'B', name: 'Bea' });
  assert.deepEqual(scope.getSnapshot(), { epoch: previous.epoch + 1, phase: 'changing', owner: { kind: 'account', id: 'B' } });
  assert.equal(state.auth().account.id, 'A');
  await until(() => state.engine.cleanupOwed());
  assert.equal(invalidations.length, 1);
  release();
  await signIn;
  assert.deepEqual(scope.getSnapshot(), { epoch: previous.epoch + 1, phase: 'ready', owner: { kind: 'account', id: 'B' } });
});

test('cancelled sign-out preparation and pre-commit failure preserve scope, but attempted cleanup remains fenced', async (t) => {
  const state = await account(t, { offline: true });
  const before = state.auth().dataScope.getSnapshot();
  const pending = state.auth().signOut();
  await questionAsked(() => state.decision().question);
  assert.equal(state.auth().dataScope.getSnapshot(), before);
  await state.decision().onCancel();
  assert.equal(await pending, false);
  assert.equal(state.auth().dataScope.getSnapshot(), before);
  const again = state.auth().signOut();
  await questionAsked(() => state.decision().question);
  state.env.storage.on('readwrite', () => { throw new Error('pre-commit store failure'); });
  await state.decision().onDecision('keep');
  assert.equal(state.auth().dataScope.getSnapshot(), before);
  state.env.storage.on('readwrite', null);
  state.env.storage.on('commit', (transaction) => transaction.abort());
  await state.decision().onDecision('keep');
  const fenced = state.auth().dataScope.getSnapshot();
  assert.deepEqual(fenced, { epoch: before.epoch + 1, phase: 'changing', owner: { kind: 'anonymous' } });
  state.env.storage.on('commit', null);
  await state.decision().onCancel();
  assert.equal(await again, false);
  assert.equal(state.auth().dataScope.getSnapshot(), fenced);
});

test('lapse preserves scope and a missed completed sign-out fences the old owner on reconciliation', async (t) => {
  const state = await account(t);
  const scope = state.auth().dataScope;
  const before = scope.getSnapshot();
  state.server.signsIn(null);
  await state.auth().refresh();
  assert.equal(scope.getSnapshot(), before);
  await state.engine.finishSignOut({ choice: 'keep' });
  await state.auth().refresh();
  assert.deepEqual(scope.getSnapshot(), { epoch: before.epoch + 1, phase: 'ready', owner: { kind: 'anonymous' } });
});

test('a throwing product invalidator cannot stop the scope fence, later invalidators or cleanup', async (t) => {
  const state = await account(t);
  const { PRODUCTS } = await import('../../../src/shell/products.js');
  const afterRoadmap = PRODUCTS.find((product) => product.id !== 'roadmap');
  const previous = afterRoadmap.session;
  const observations = [];
  afterRoadmap.session = { invalidateAccount: () => observations.push(state.auth().dataScope.getSnapshot()) };
  t.after(() => { if (previous) afterRoadmap.session = previous; else delete afterRoadmap.session; });
  t.mock.method(roadmapRoutes.session, 'invalidateAccount', () => { throw new Error('Private draft value must not escape'); });
  const before = state.auth().dataScope.getSnapshot();
  state.server.signsIn({ id: 'B', name: 'Bea' });
  await state.auth().signIn({ id: 'B', name: 'Bea' });
  assert.deepEqual(observations, [{ epoch: before.epoch + 1, phase: 'changing', owner: { kind: 'account', id: 'B' } }]);
  assert.deepEqual(state.auth().dataScope.getSnapshot(), { epoch: before.epoch + 1, phase: 'ready', owner: { kind: 'account', id: 'B' } });
  assert.deepEqual(state.forgotten, [{ previous: 'A', next: 'B' }]);
});

test('the same sign-out callback is idempotent and an old callback cannot fence a newer account', async (t) => {
  const state = await account(t, { offline: true });
  const finish = state.engine.finishSignOut;
  const callbacks = [];
  const invalidations = [];
  t.mock.method(roadmapRoutes.session, 'invalidateAccount', () => invalidations.push(state.auth().dataScope.getSnapshot()));
  state.engine.finishSignOut = (options) => finish({ ...options, beforeSignOutCommit: () => {
    callbacks.push(options.beforeSignOutCommit);
    options.beforeSignOutCommit();
    options.beforeSignOutCommit();
  } });
  const departure = state.auth().signOut();
  await questionAsked(() => state.decision().question);
  await state.decision().onDecision('keep');
  assert.equal(await departure, true);
  assert.equal(invalidations.length, 1);
  state.server.signsIn({ id: 'B', name: 'Bea' });
  await state.auth().signIn({ id: 'B', name: 'Bea' });
  const current = state.auth().dataScope.getSnapshot();
  assert.equal(current.owner.id, 'B');
  assert.throws(callbacks[0], { message: 'stale document data transition' });
  assert.equal(state.auth().dataScope.getSnapshot(), current);
});


test('online sign-out completes its anonymous scope and accepts a new draft after a 401 refresh', async (t) => {
  const state = await account(t);
  const scope = state.auth().dataScope;
  const before = scope.getSnapshot();
  const transitions = [];
  t.after(scope.subscribe(() => transitions.push(scope.getSnapshot())));

  const departure = state.auth().signOut();
  await state.flushEnds();
  await questionAsked(() => state.decision().question);
  await state.decision().onDecision('keep');
  assert.equal(await departure, true);
  await state.auth().refresh();

  assert.deepEqual({ held: state.held(), cleanup: state.engine.cleanupOwed(), session: state.server.session, status: state.auth().status },
    { held: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], cleanup: null, session: null, status: 'ghost' });
  assert.deepEqual(transitions, [
    { epoch: before.epoch + 1, phase: 'changing', owner: { kind: 'anonymous' } },
    { epoch: before.epoch + 1, phase: 'ready', owner: { kind: 'anonymous' } },
  ]);
  const { StepDraftSession } = await import('../../../src/products/roadmap/step/StepDraftSession.js');
  const drafts = new StepDraftSession();
  drafts.bindScope(scope);
  assert.notEqual(drafts.start({ draft: { field: 'label' }, displayValue: 'Anonymous edit' }), null);
});

test('an account another tab signs in while a sign-out commits keeps its session, and the page settles it after its own sign-out', async (t) => {
  const state = await account(t);
  const scope = state.auth().dataScope;
  const { epoch } = scope.getSnapshot();
  const transitions = [];
  t.after(scope.subscribe(() => transitions.push(scope.getSnapshot())));
  const { finishSignOut } = state.engine;
  state.engine.finishSignOut = async (answer) => {
    state.server.signsIn({ id: 'B', name: 'Bea' });
    return finishSignOut(answer);
  };

  assert.equal(await state.signsOut('keep'), true);
  await state.auth().refresh();

  assert.deepEqual({ session: state.server.session, account: state.auth().account.id, held: state.held(), transitions }, {
    session: 'ses_2', account: 'B', held: ['bound B, 0 unsent', 'bound B, 0 unsent', 'bound B, 0 unsent'],
    transitions: [
      { epoch: epoch + 1, phase: 'changing', owner: { kind: 'anonymous' } },
      { epoch: epoch + 1, phase: 'ready', owner: { kind: 'anonymous' } },
      { epoch: epoch + 2, phase: 'changing', owner: { kind: 'account', id: 'B' } },
      { epoch: epoch + 2, phase: 'ready', owner: { kind: 'account', id: 'B' } },
    ],
  });
});

test('a paused anon replica waits on the shell\'s 20-second read of the account, which releases it once the browser holds no session, and nothing else asks the server', async (t) => {
  const state = await account(t);
  const { engine } = state;
  await engine.start();
  await until(() => engine.leader);
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  await state.auth().refresh();
  const told = () => state.env.events.filter(({ name }) => name === 'sync-auth-paused').map(({ props }) => props.outcome);
  const before = { reads: state.server.count('GET /v1/me'), requests: state.server.asked.length, told: told().length };

  // The browser takes A's cookie again, and a pull is answered as A.
  state.server.signsIn({ id: 'A', name: 'Ada' });
  await engine.subscribe('tree/t_00000000000000b1');
  await state.env.pass();
  state.server.signsIn(null);
  for (let i = 0; i < 20; i++) { state.env.timers.advance(15_000); await tick(); }
  t.mock.timers.tick(19_999);
  await tick();
  const { state: seat, authPaused } = engine.getSnapshot();
  const waited = { state: seat, authPaused, requests: state.server.asked.length - before.requests };
  t.mock.timers.tick(1);
  await until(() => !engine.getSnapshot().authPaused);

  assert.deepEqual({ waited, reads: state.server.count('GET /v1/me') - before.reads, requests: state.server.asked.length - before.requests,
    told: told().slice(before.told), status: state.auth().status, failures: state.env.failures }, {
    waited: { state: 'anon', authPaused: true, requests: 0 },
    reads: 1, requests: 1, told: ['paused', 'released'], status: 'ghost', failures: [],
  });
});

test('a sign-in whose signed-out work several products hold asks one question, in the shell\'s words around what each counts, before any store is bound, and its answer binds them all', async (t) => {
  const state = await account(t);
  await signedOutWithRoadmap(state);
  await state.engineOf('gym').commit('self/gym', weighIn('2026-01-01'));
  for (const product of ['roadmap', 'gym']) saysHeld(state.services[product]);

  state.server.signsIn({ id: 'A', name: 'Ada' });
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  const { words: { onStep, ...words }, parts } = state.decision().question;
  const waiting = state.held();
  await state.decision().onDecision('discard');

  assert.deepEqual({ words, parts: parts.map(({ question }) => question.product), waiting, held: state.held(), question: state.decision().question, status: state.auth().status }, {
    words: { title: 'Add to your account?', lead: 'This browser has 1 roadmap and 1 weigh-in from before you signed in. Your account already has work of its own.',
      items: [{ label: '1 roadmap', detail: 'Untitled roadmap' }, { label: '1 weigh-in', detail: '1 Jan' }], note: 'Add them, or discard them from this browser.',
      discard: { title: 'Discard 1 roadmap and 1 weigh-in?', body: 'They are deleted from this browser. You can’t undo this.' } },
    parts: ['roadmap', 'gym'],
    waiting: ['anon, 1 unsent', 'anon, 0 unsent', 'anon, 1 unsent'],
    held: ['bound A, 1 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'],
    question: null,
    status: 'signed-in',
  });
});

test('a sign-in question says what joins the account whatever the answer: work in a product the account holds none of, and work its product adds unasked', async (t) => {
  const asked = [];
  t.after(() => { delete gymRoutes.sync.adoptionAnswer; });
  for (const holds of [false, true]) await t.test(`the account ${holds ? 'holds training' : 'holds none'}`, async (each) => {
    const state = await account(each);
    await signedOutWithRoadmap(state);
    await state.engineOf('gym').commit('self/gym', weighIn('2026-01-01'));
    saysHeld(state.services.roadmap);
    if (holds) {
      saysHeld(state.services.gym);
      gymRoutes.sync.adoptionAnswer = () => 'add';
    }

    state.server.signsIn({ id: 'A', name: 'Ada' });
    await state.auth().signIn({ id: 'A', name: 'Ada' });
    const { words, parts } = state.decision().question;
    await state.decision().onDecision('discard');

    asked.push({ title: words.title, joins: words.joins, parts: parts.map(({ question }) => question.product), held: state.held() });
  });

  const question = { title: 'Add your roadmaps?', joins: 'Either way, 1 weigh-in will join your account.', parts: ['roadmap'],
    held: ['bound A, 1 unsent', 'bound A, 0 unsent', 'bound A, 1 unsent'] };
  assert.deepEqual(asked, [question, question]);
});

test('cancelling a sign-in its product words keeps the work from before in every store, unsent, and ends the browser\'s session', async (t) => {
  const { state } = await standingQuestion(t);
  const { title, items } = state.decision().question.words;
  const before = state.held();

  await state.decision().onCancel();

  const kept = (await state.device('roadmap')).replicas.map((replica) => [replica.meta.state, replica.entries().map((entry) => [entry.lineage, entry.scope])]);
  assert.deepEqual({ title, items, before, after: state.held(), kept, question: state.decision().question, status: state.auth().status, session: state.server.session,
    known: await Promise.all(state.replicas.sessions.map(async ({ product }) => (await state.device(product)).meta.session.state)) }, {
    title: 'Add your roadmaps?', items: ['Untitled roadmap'],
    before: ['anon, 1 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], after: before,
    kept: [['anon', [['anon', 'self/roadmap']]], ['dormant', [['A', 'self/roadmap']]]],
    question: null, status: 'ghost', session: null, known: ['ended', 'ended', 'ended'],
  });
});

test('a Cancel after another tab answered the same sign-in closes the question and settles the account that tab bound, its session kept', async (t) => {
  const { state } = await standingQuestion(t);
  const { session } = state.server;
  const { counted } = state.decision().question;
  const other = await state.otherTab('roadmap');
  const answered = await other.signIn(session, { holdsRecords: { roadmap: true }, decisions: { roadmap: 'add' }, counted: { roadmap: counted } });

  await state.decision().onCancel();
  await until(() => state.auth().status === 'signed-in');

  assert.deepEqual({ answered: answered.complete, question: state.decision().question, held: state.held(), session: state.server.session },
    { answered: true, question: null, held: ['bound A, 2 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'], session });
});

test('a Cancel beside a seat bound before its sign-in settles the seat as lapsed, its products forgetting nothing, and tells other tabs no sign-out', async (t) => {
  const state = await account(t, { asks: true });
  const told = t.mock.method(state.broadcasts[0], 'postMessage', () => {});
  const before = state.held();

  await state.decision().onCancel();

  assert.deepEqual({ before, after: state.held(), status: state.auth().status, lapsed: state.auth().lapsed, forgotten: state.forgotten,
    question: state.decision().question, told: told.mock.calls.map((call) => call.arguments[0]) }, {
    before: ['bound A, 1 unsent', 'anon, 0 unsent', 'anon, 1 unsent'], after: before, status: 'ghost', lapsed: true, forgotten: [], question: null,
    told: [{ type: 'sign-in-cancelled' }],
  });
});

test('a Cancel whose session\'s end is lost settles a seat bound before as lapsed at every read, until the end lands, and the read that lands it is the only one it brings', async (t) => {
  const state = await account(t, { asks: true });
  const { session } = state.server;
  const settled = () => ({ held: state.held(), owed: state.engineOf('gym').owedSession(), status: state.auth().status, lapsed: state.auth().lapsed, forgotten: state.forgotten });
  state.server.answers[`DELETE /v1/sessions/${session}`] = () => { throw new TypeError('Failed to fetch'); };

  await state.decision().onCancel();
  const cancelled = settled();
  await state.auth().refresh();
  const read = settled();
  delete state.server.answers[`DELETE /v1/sessions/${session}`];
  state.server.asked.length = 0;
  await state.auth().refresh();
  await state.auth().refresh();

  const lapsed = { held: ['bound A, 1 unsent', 'anon, 0 unsent', 'anon, 1 unsent'], owed: session, status: 'ghost', lapsed: true, forgotten: [] };
  assert.deepEqual([cancelled, read, settled(), state.server.session], [lapsed, lapsed, { ...lapsed, owed: null }, null]);
  assert.equal(state.server.asked.filter((request) => request === 'GET /v1/me').length, 2);
});

test('an Add that a newer sign-in in another tab overtakes binds nothing: the page reads the account again at once and asks for that sign-in, with no failure', async (t) => {
  const state = await account(t, { asks: true });
  const others = await Promise.all(state.replicas.sessions.map(({ product }) => state.otherTab(product)));
  const before = { held: state.held(), reads: state.server.count('GET /v1/me'), session: state.server.session };
  const hello = state.services.gym.hold('hello', 1);

  const answering = state.decision().onDecision('add');
  await until(() => hello.waiting === 1);
  state.server.signsIn({ id: 'A', name: 'Ada' });
  others.forEach((other) => other.hearSession({ id: state.server.session, account: 'A', pushedReplica: null }));
  hello.release();
  await answering;
  await questionAsked(() => state.decision().question?.sessionId === state.server.session);
  const asked = { held: state.held(), reads: state.server.count('GET /v1/me') - before.reads, alerts: state.alerts() };
  await state.decision().onDecision('add');

  assert.deepEqual({ asked, held: state.held(), status: state.auth().status, newer: state.server.session !== before.session },
    { asked: { held: before.held, reads: 1, alerts: [] }, held: ['bound A, 1 unsent', 'bound A, 0 unsent', 'bound A, 1 unsent'], status: 'signed-in', newer: true });
});

test('a read of the account under way as another tab cancels the sign-in binds nothing, closes the question and shows no failure, and the page reads again at once', async (t) => {
  const state = await account(t, { asks: true });
  const before = state.held();
  const { session } = state.server;
  const others = await Promise.all(['journal', 'gym'].map((product) => state.otherTab(product)));
  let answers;
  state.server.answers['GET /v1/me'] = () => new Promise((resolve) => { answers = resolve; });

  const reading = state.auth().refresh();
  await until(() => answers);
  for (const other of others) await other.cancelSignIn(session);
  delete state.server.answers['GET /v1/me'];
  state.server.signsIn(null);
  answers(reply(200, { user: { id: 'A', name: 'Ada' }, session }));
  await reading;
  const { question } = state.decision();
  await until(() => state.auth().lapsed);

  assert.deepEqual({ question, held: state.held(), status: state.auth().status, alerts: state.alerts() }, { question: null, held: before, status: 'ghost', alerts: [] });
});

test('a page whose every read another tab overtakes reads the account at once three times, and then as often as it polls', async (t) => {
  const state = await account(t, { asks: true });
  const others = await Promise.all(state.replicas.sessions.map(({ product }) => state.otherTab(product)));
  let overtaking = true;
  state.server.answers['GET /v1/me'] = async () => {
    const read = { user: { id: 'A', name: 'Ada' }, session: state.server.session };
    if (overtaking) {
      state.server.signsIn({ id: 'A', name: 'Ada' });
      for (const other of others) await other.hearSession({ id: state.server.session, account: 'A', pushedReplica: null });
    }
    return reply(200, read);
  };
  const before = state.server.count('GET /v1/me');
  const reads = () => state.server.count('GET /v1/me') - before;
  const quiet = async () => {
    for (let turn = 0; turn < 60; turn += 1) await tick();
    return reads();
  };

  await state.auth().refresh();
  const inARow = await quiet();
  t.mock.timers.tick(20000);
  const polled = await quiet();
  overtaking = false;
  await state.auth().refresh();
  const settled = await quiet();
  overtaking = true;
  await state.auth().refresh();

  assert.deepEqual({ inARow, polled, settled, again: await quiet() }, { inARow: 4, polled: 5, settled: 6, again: 10 });
});

test('before the page leaves for Google it ends the session another tab\'s store owes its end, and a store it cannot read holds nothing back', async (t) => {
  const state = await account(t, { asks: true });
  const { session } = state.server;
  const journal = await state.otherTab('journal');
  state.server.answers[`DELETE /v1/sessions/${session}`] = () => { throw new TypeError('Failed to fetch'); };
  await journal.cancelSignIn(session);
  delete state.server.answers[`DELETE /v1/sessions/${session}`];
  const gymStore = state.replicas.of('gym').storeName.database();
  state.env.storage.on('readonly', (store) => { if (store === gymStore) throw new Error('store closed'); });
  const owed = journal.owedSession();

  await state.auth().endOwedSessions();
  await journal.refresh();

  assert.deepEqual({ owed, after: journal.owedSession(), held: state.server.session }, { owed: session, after: null, held: null });
});

test('a page that finds a Cancel cut short ends it at its next read of the account: the question goes, and the session ends', async (t) => {
  const state = await account(t, { asks: true });
  const { session } = state.server;
  const before = state.held();
  const journal = await state.otherTab('journal');
  const settled = () => ({ held: state.held(), owed: state.engineOf('journal').owedSession(), question: state.decision().question, lapsed: state.auth().lapsed, session: state.server.session });
  state.server.answers[`DELETE /v1/sessions/${session}`] = () => { throw new TypeError('Failed to fetch'); };

  await journal.cancelSignIn(session);
  await state.engineOf('journal').refresh();
  await state.auth().refresh();
  const lost = settled();
  delete state.server.answers[`DELETE /v1/sessions/${session}`];
  await state.auth().refresh();

  const ended = { held: before, question: null, lapsed: true };
  assert.deepEqual({ lost, landed: settled() }, { lost: { ...ended, owed: session, session }, landed: { ...ended, owed: null, session: null } });
});

test('a tab told of a sign-in cancelled in another reads the account and leaves a store bound before it bound, while one told of a sign-out signs it out', async (t) => {
  const state = await account(t, { asks: true });
  state.server.signsIn(null);
  const read = async (type) => {
    state.broadcasts[0].onmessage({ data: { type } });
    await state.auth().refresh();
    return { held: state.held(), lapsed: state.auth().lapsed, forgotten: state.forgotten.length };
  };

  const cancelled = await read('sign-in-cancelled');
  const signedOut = await read('signed-out');

  assert.deepEqual({ cancelled, signedOut }, {
    cancelled: { held: ['bound A, 1 unsent', 'anon, 0 unsent', 'anon, 1 unsent'], lapsed: true, forgotten: 0 },
    signedOut: { held: ['anon, 0 unsent', 'anon, 0 unsent', 'anon, 1 unsent'], lapsed: false, forgotten: 1 },
  });
});

test('a sign-in one service out of reach holds back says so and binds nothing, and the next read of the account goes on with it', async (t) => {
  const state = await account(t);
  await signedOutWithRoadmap(state);
  isOutOfReach(state.services.roadmap);

  state.server.signsIn({ id: 'A', name: 'Ada' });
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  const failed = { held: state.held(), status: state.auth().status, alerts: state.alerts() };
  state.services.roadmap.onEvery(null);
  t.mock.timers.tick(20000);
  await until(() => state.auth().status === 'signed-in');

  assert.deepEqual({ failed, held: state.held(), alerts: state.alerts() }, {
    failed: { held: ['anon, 1 unsent', 'anon, 0 unsent', 'anon, 0 unsent'], status: 'ghost', alerts: ['Couldn’t finish updating your account on this device. Try again.'] },
    held: ['bound A, 2 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'], alerts: [],
  });
});

test('a product whose words, or whose words\' steps, throw cannot keep a person from signing out and in: the shell asks without them', async (t) => {
  const state = await account(t);
  const thrown = () => { throw new Error('the product chunk did not load'); };
  roadmapRoutes.signOutNotice = thrown;
  t.after(() => { delete roadmapRoutes.signOutNotice; });
  const { signInWords, signOutWords } = roadmapRoutes.sync;
  t.after(() => Object.assign(roadmapRoutes.sync, { signInWords, signOutWords }));
  Object.assign(roadmapRoutes.sync, { signOutWords: async () => thrown(), signInWords: async () => ({ title: 'Add your roadmaps?', items: [], onStep: thrown }) });

  const departure = state.auth().signOut();
  await state.flushEnds();
  await questionAsked(() => state.decision().question);
  const signOut = state.decision();
  await signOut.onDecision('keep');
  const departed = await departure;

  saysHeld(state.services.roadmap);
  await state.engine.commit('self/roadmap', roadmap('t_0000000000000002'));
  state.server.signsIn({ id: 'A', name: 'Ada' });
  await state.auth().signIn({ id: 'A', name: 'Ada' });
  const { question } = state.decision();
  for (const step of ['shown', 'add']) question.words.onStep(step);
  await state.decision().onDecision('add');

  assert.deepEqual({ departed, notices: signOut.notices, signOut: { unsent: signOut.question.unsent, words: signOut.question.words }, asked: question.words.title,
    status: state.auth().status, held: state.held(), question: state.decision().question }, {
    departed: true, notices: [], signOut: { unsent: 1, words: undefined }, asked: 'Add your roadmaps?',
    status: 'signed-in', held: ['bound A, 2 unsent', 'bound A, 0 unsent', 'bound A, 0 unsent'], question: null,
  });
});
