// The replicas a build syncs on the rails its products declare, at each position of roadmap's (VITE_ROADMAP_RAILS), and the shared store across the cut-over.

import test from 'node:test';
import assert from 'node:assert/strict';
import { registry } from '../../src/platform/sync/schema.js';
import { StoreName } from '../../src/platform/sync/store.js';
import { roadmapRails } from '../../src/products/roadmap/rails.js';
import { API_BASE } from '../../src/shell/apiBase.js';
import { PRODUCTS } from '../../src/shell/products.js';
import { deviceReplicas } from '../../src/shell/replicas.js';
import { SHARED_RAILS } from '../../src/shell/sharedRails.js';
import { environment, tick, until } from '../platform/sync/fakes.js';
import { registryAt } from '../platform/sync/oracle-adapters/fixtures.js';
import { WithholdingServer } from '../platform/sync/withholdingServer.js';

// The products of a build whose roadmap syncs at `rails`, the C++ server answering at `api` and the roadmap service at `roadmapApi`.
function productsAt({ rails, api = SHARED_RAILS.base, roadmapApi }) {
  const shared = { ...SHARED_RAILS, base: api };
  return PRODUCTS.map((product) => {
    const declared = product.id === 'roadmap' ? roadmapRails({ position: rails, api: roadmapApi }) : product.rails;
    return { ...product, rails: declared === SHARED_RAILS ? shared : declared };
  });
}

test('roadmap shares the seat\'s store at shared, and at own syncs a store of its own on the roadmap service beside the shared store, which still speaks its whole composition', () => {
  const shared = deviceReplicas(productsAt({ rails: 'shared', api: 'https://cpp.test', roadmapApi: 'https://roadmap.test' }));
  const own = deviceReplicas(productsAt({ rails: 'own', api: 'https://cpp.test', roadmapApi: 'https://roadmap.test' }));

  const described = [shared, own].map((replicas) => replicas.sessions.map((session) => ({ composition: session.registry.name,
    version: session.registry.version, speaks: Object.keys(session.registry.products), serves: session.products,
    database: session.storeName.database(), base: session.base, seat: replicas.seat === session })));
  assert.deepEqual({ described, sharedRegistry: [shared.seat.registry, own.seat.registry].map((each) => each === registry) }, {
    described: [
      [{ composition: 'windmill', version: 16, speaks: ['gym', 'journal', 'roadmap'], serves: ['roadmap', 'journal', 'gym'], database: 'wm-sync',
        base: 'https://cpp.test', seat: true }],
      [{ composition: 'windmill', version: 16, speaks: ['gym', 'journal', 'roadmap'], serves: ['journal', 'gym'], database: 'wm-sync',
        base: 'https://cpp.test', seat: true },
      { composition: 'roadmap', version: 18, speaks: ['roadmap'], serves: ['roadmap'], database: 'wm-sync/roadmap',
        base: 'https://roadmap.test/roadmap', seat: false }],
    ],
    sharedRegistry: [true, true],
  });
});

test('a build that sets neither value syncs every product on the C++ server\'s one store', () => {
  const described = deviceReplicas().sessions.map((session) => ({ composition: session.registry.name, serves: session.products,
    database: session.storeName.database(), base: session.base, pushedReplicaKey: session.pushedReplicaKey }));

  assert.deepEqual(described, [{ composition: 'windmill', serves: ['roadmap', 'journal', 'gym'], database: 'wm-sync', base: API_BASE, pushedReplicaKey: 'syncReplica' }]);
});

test('a product that declares rails of its own syncs a store of its own on them, beside the shared store, which holds the seat wherever its products stand', () => {
  const probe = { id: 'probe', rails: { registry: registryAt(17), storeName: new StoreName('probe'), base: 'https://probe.test/probe', pushedReplicaKey: 'probeReplica' } };

  const replicas = deviceReplicas([probe, ...productsAt({ rails: 'own', api: 'https://cpp.test', roadmapApi: 'https://roadmap.test' })]);

  const described = replicas.sessions.map((session) => ({ composition: session.registry.name, serves: session.products,
    database: session.storeName.database(), base: session.base, pushedReplicaKey: session.pushedReplicaKey, seat: replicas.seat === session }));
  assert.deepEqual(described, [
    { composition: 'windmill', serves: ['journal', 'gym'], database: 'wm-sync', base: 'https://cpp.test', pushedReplicaKey: 'syncReplica', seat: true },
    { composition: 'probe', serves: ['probe'], database: 'wm-sync/probe', base: 'https://probe.test/probe', pushedReplicaKey: 'probeReplica', seat: false },
    { composition: 'roadmap', serves: ['roadmap'], database: 'wm-sync/roadmap', base: 'https://roadmap.test/roadmap', pushedReplicaKey: 'roadmapReplica', seat: false },
  ]);
  assert.throws(() => deviceReplicas([probe]), { message: 'no product declares the shared store, which holds the seat' });
});

// A server whose hello leaves roadmap out of what it holds, which no server that composes roadmap answers.
class RoadmapUnnamedServer extends WithholdingServer {
  hello(account, serverTime) {
    const response = super.hello(account, serverTime);
    const { roadmap, ...holdsRecords } = response.body.holdsRecords;
    return { ...response, body: { ...response.body, holdsRecords } };
  }
}

// One browser against `server`: its transport answers from the server and notes each push result as `<scope> <outcome>`.
function browserOf(server) {
  const env = environment();
  env.timers.time = Date.UTC(2026, 0, 2);
  const pushed = [];
  env.transport.response = async (endpoint, request) => {
    const answer = server.answer(endpoint, request, env.transport.account, env.timers.time);
    for (const { n, s, code } of endpoint === 'push' ? answer.response.body.results ?? [] : [])
      pushed.push(`${request.intents.find((intent) => intent.n === n).scope} ${code ?? s}`);
    return answer;
  };
  return { env, pushed };
}

// The seat's store as the auth provider opens it at `rails`, its failures heard with their tags.
async function openSeat(env, rails, failures = []) {
  const session = deviceReplicas(productsAt({ rails })).seat;
  const held = globalThis.window;
  globalThis.window = { addEventListener() {} };
  try {
    const engine = await session.open({ ...env.options, telemetry: { event() {}, failure: (operation, tags) => failures.push({ operation, tags }) } });
    await until(() => engine.leader);
    return engine;
  } finally {
    globalThis.window = held;
  }
}

// The fake clock fires no timer, so the store's network is driven by hand: what it holds is sent and what it follows pulled.
async function settle(engine) {
  for (let turn = 0; turn < 4; turn++) {
    engine.kick();
    await engine.send();
    engine.kickPull();
    await engine.pull();
    await tick();
  }
}

// A browser that synced at shared as A: a roadmap and a weigh-in the server holds, what `before` adds, and a weigh-in queued.
async function keptAtShared(server, before = async () => {}) {
  const browser = browserOf(server);
  const engine = await openSeat(browser.env, 'shared');
  browser.env.transport.account = 'A';
  await engine.signIn('A');

  await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: 't_0123456789abcdef' }]);
  await engine.commit('tree/t_0123456789abcdef', [{ op: 'write', t: 'meta', id: 'meta', f: { title: 'Learn to sail' } },
    { op: 'create', t: 'node', id: 'knots', f: { label: 'Knots', ord: 'a0' } }], { atomic: true });
  await engine.commit('self/gym', [{ op: 'put', t: 'weighin', id: '2026-01-01', f: { kg: 80, recordedAt: Date.UTC(2026, 0, 1, 8) } }]);
  await settle(engine);

  await before(engine);
  await engine.commit('self/gym', [{ op: 'put', t: 'weighin', id: '2026-01-02', f: { kg: 81, recordedAt: Date.UTC(2026, 0, 2) - 1000 } }]);
  engine.close();
  browser.pushed.length = 0;
  return browser;
}

// What the shared store did and holds once it opened at own and settled, roadmap's notices among it as its registry reads them.
async function openedAtOwn(browser) {
  const failures = [];
  const engine = await openSeat(browser.env, 'own', failures);
  await settle(engine);

  const replica = engine.device.activeReplica;
  const notices = engine.observeNotices('roadmap');
  const { upgradeRequired, compositionStop, storeCleared } = engine.getSnapshot();
  const opened = {
    speaks: Object.keys(engine.registry.products),
    failures,
    scopes: engine.scopes(),
    cursors: Object.keys(replica.cursors).sort(),
    gym: replica.confirmedRows('self/gym').map((row) => `${row.t}/${row.id}`),
    pushed: browser.pushed.splice(0),
    outbox: replica.entries().map(({ scope, state }) => `${scope} ${state}`),
    stopped: { upgradeRequired, compositionStop, storeCleared },
    roadmapNotices: notices.getSnapshot().notices.map(({ scope, code }) => `${scope} ${code}`),
    roadmapDeviceRows: Object.keys(replica.deviceRows('roadmap')).sort(),
  };
  notices.release();
  engine.close();
  return opened;
}

test('at own a shared store that held a roadmap sheds it, keeps gym and roadmap\'s device rows, sends its queued weigh-in, and opens clean on every load', async () => {
  const server = new WithholdingServer(registry, { A: { name: 'John Doe' } });
  const browser = await keptAtShared(server, (engine) => engine.commit('self/roadmap', [], { local: {
    'landing:t_0123456789abcdef': { nodes: ['knots'], edges: [], revived: [] }, 'runningTurn:turn-0001': { question: 'Big question' } } }));

  server.withhold('roadmap');
  const opened = await openedAtOwn(browser);
  const reopened = await openedAtOwn(browser);

  const clean = { speaks: ['gym', 'journal', 'roadmap'], failures: [], scopes: ['self/gym', 'self/journal'], cursors: ['self/gym', 'self/journal'],
    gym: ['weighin/2026-01-01', 'weighin/2026-01-02'], outbox: [], stopped: { upgradeRequired: false, compositionStop: null, storeCleared: false },
    roadmapNotices: [], roadmapDeviceRows: ['landing:t_0123456789abcdef', 'runningTurn:turn-0001'] };
  assert.deepEqual([opened, reopened], [{ ...clean, pushed: ['self/gym ok'] }, { ...clean, pushed: [] }]);
});

test('at own a roadmap step queued at shared is refused by the server that withholds roadmap, and its notice stays readable as roadmap\'s on every load', async () => {
  const server = new WithholdingServer(registry, { A: { name: 'John Doe' } });
  const browser = await keptAtShared(server, (engine) => engine.commit('tree/t_0123456789abcdef',
    [{ op: 'create', t: 'node', id: 'tides', f: { label: 'Tides', ord: 'a1' } }]));

  server.withhold('roadmap');
  const opened = await openedAtOwn(browser);
  const reopened = await openedAtOwn(browser);

  const kept = { speaks: ['gym', 'journal', 'roadmap'], failures: [], scopes: ['self/gym', 'self/journal'], cursors: ['self/gym', 'self/journal'],
    gym: ['weighin/2026-01-01', 'weighin/2026-01-02'], outbox: [], stopped: { upgradeRequired: false, compositionStop: null, storeCleared: false },
    roadmapNotices: ['tree/t_0123456789abcdef not-found'], roadmapDeviceRows: [] };
  assert.deepEqual([opened, reopened], [{ ...kept, pushed: ['tree/t_0123456789abcdef not-found', 'self/gym ok'] }, { ...kept, pushed: [] }]);
});

test('at own a roadmap refusal kept at shared stays in the shared store, readable as roadmap\'s, and no load reports it unread', async () => {
  const server = new WithholdingServer(registry, { A: { name: 'John Doe' } });
  const browser = await keptAtShared(server, async (engine) => {
    await engine.commit('tree/t_ffffffffffffffff', [{ op: 'create', t: 'node', id: 'lost', f: { label: 'Lost step', ord: 'a0' } }]);
    await settle(engine);
  });

  server.withhold('roadmap');
  const opened = await openedAtOwn(browser);
  const reopened = await openedAtOwn(browser);

  const kept = { speaks: ['gym', 'journal', 'roadmap'], failures: [], scopes: ['self/gym', 'self/journal'], cursors: ['self/gym', 'self/journal'],
    gym: ['weighin/2026-01-01', 'weighin/2026-01-02'], outbox: [], stopped: { upgradeRequired: false, compositionStop: null, storeCleared: false },
    roadmapNotices: ['tree/t_ffffffffffffffff not-found'], roadmapDeviceRows: [] };
  assert.deepEqual([opened, reopened], [{ ...kept, pushed: ['self/gym ok'] }, { ...kept, pushed: [] }]);
});

test('at own the shared store\'s sign-in asks of the products it serves alone, whatever the server holds of roadmap', async () => {
  const server = new WithholdingServer(registry, { A: { name: 'John Doe' } });
  await keptAtShared(server);

  const browser = browserOf(server);
  const signedOut = await openSeat(browser.env, 'shared');
  await signedOut.commit('self/roadmap', [{ op: 'create', t: 'tree', id: 't_00000000000000aa' }]);
  await signedOut.commit('self/gym', [{ op: 'put', t: 'weighin', id: '2026-01-02', f: { kg: 82, recordedAt: Date.UTC(2026, 0, 2) - 1000 } }]);
  signedOut.close();

  const engine = await openSeat(browser.env, 'own');
  browser.env.transport.account = 'A';
  const asked = await engine.signIn('A');
  engine.close();

  assert.deepEqual({ complete: asked.complete, due: asked.due.map(({ kind, product }) => `${kind} ${product}`) }, { complete: false, due: ['signed-out gym'] });
});

test('at own the shared store pauses a sign-in whose hello leaves out a product its composition declares, though it serves it not', async () => {
  const server = new RoadmapUnnamedServer(registry, { A: { name: 'John Doe' } });
  const browser = browserOf(server);
  const failures = [];
  const engine = await openSeat(browser.env, 'own', failures);

  browser.env.transport.account = 'A';
  const asked = await engine.signIn('A');
  engine.close();

  assert.deepEqual({ asked, failures: failures.map(({ operation }) => operation) }, { asked: { complete: false, authPaused: true }, failures: ['auth'] });
});
