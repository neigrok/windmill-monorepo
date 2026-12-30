import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { CommitError, ReplicaChanged } from '../../../src/platform/sync/engine.js';
import { hashText } from '../../../../packages/api-contract/sync/reference/core/encoding.js';
import { STORE_VERSION } from '../../../src/platform/sync/store.js';
import { Cursor, bodyBytes } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { scopeDigest } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { jcs, sameJson } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { frameFor, liveFrameOf } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { OTHER, overlayScope, product, productScope, registry, row, serverState, st, treeScope } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { readDevice } from './device.js';
import { openEngine } from './face.js';
import { environment, until } from './fakes.js';
import { signIn } from './signIn.js';

const card = (id = 'card0001') => [{ op: 'create', t: 'card', id, f: { title: 'secret' } }];

// The tab leads its store, its page open on the probe, and what its start asked is answered and forgotten.
const open = async (env) => {
  const engine = await openEngine(env.options);
  engine.observe('self/probe');
  await engine.start();
  await env.pass();
  env.requests.length = 0;
  return engine;
};

// The same tab once A signed in and it pulled what the server holds of A.
const openAsA = async (env) => {
  const engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await env.pass();
  env.requests.length = 0;
  return engine;
};

const said = (env) => env.requests.map(({ endpoint }) => endpoint);
const pushes = (env) => env.requests.filter(({ endpoint }) => endpoint === 'push').map(({ request }) => request);
const entries = async (env) => (await env.device()).activeReplica.entries();
const states = async (env) => (await entries(env)).map(({ state }) => state);
const drawnIds = (engine, scope = 'self/probe') => engine.observe(scope).getSnapshot().drawn.map(({ id }) => id);
const mismatches = (env) => env.events.filter(({ name }) => name === 'sync-digest-mismatch').length;

// The scopes the tab pulls as its page is shown again: all it holds open, and none where it asks nothing.
const pulling = async (env) => {
  env.requests.length = 0;
  env.page.show();
  await env.pass();
  const pulls = env.requests.filter(({ endpoint }) => endpoint === 'pull').map(({ request }) => request);
  return [...new Set(pulls.flatMap(({ scopes }) => scopes.map(({ scope }) => scope)))];
};

// Another device of A's makes the card `id`, stamped `stamp`, which the server takes. It answers the frame that tells of it.
const cardElsewhere = (env, id, stamp = st(1)) => {
  const key = 'acct:A/probe';
  env.transport.takes('A', 'probe', [{ t: 'card', id, born: stamp, life: ['alive', stamp], f: { title: ['theirs', stamp] }, rc: 1, ru: 1 }]);
  return frameFor(env.state, { key, frame: liveFrameOf(env.state, key, [env.state.row(key, 'card', id)]) }, 'A');
};

// The server holds a tree of A's that anyone may read.
const servePublicTree = (env) => {
  env.state = new ServerState(serverState({ scopes: { 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] } }));
};

test('source10 retains exact ready work against server8 and delivers once after a fresh10 hello', async () => {
  const env = environment();
  const spec = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/sync/probe.registry.json', import.meta.url), 'utf8'));
  env.options.registry = new Registry({ ...spec, version: 10, minVersion: 10 });
  let advertised = 8;
  env.transport.on('hello', async (serve) => {
    const answer = await serve();
    Object.assign(answer.response.body, { schema: advertised, minSchema: 4 });
    return answer;
  });
  env.transport.on('pull', () => null);

  const engine = await openAsA(env);
  await engine.commit('self/probe', card());
  const before = (await env.device()).activeReplica;
  await env.pass();
  const { activeReplica } = await env.device();
  assert.deepEqual(activeReplica.entries(), before.entries());
  assert.equal(activeReplica.meta.nextN, before.meta.nextN);
  assert.equal(pushes(env).length, 0);

  advertised = 10;
  await env.pass(60_000);
  assert.equal(pushes(env).length, 1);
  assert.equal((await entries(env))[0].state, 'acked');
  engine.close();
});

// engine.md §7.6: a tab of an older bundle, whose registry still declared a card's `mood`, queued writes into the shared
// store. The current bundle's registry declares no `mood`, so it draws the writes without it, and the confirmed `mood`
// the older pull left stays where the view never meets it.
test('a write an older bundle queued is drawn with only the fields the registry declares', async () => {
  const env = environment();
  const current = env.options.registry;
  const spec = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/sync/probe.registry.json', import.meta.url), 'utf8'));
  spec.version -= 1;
  const card = spec.types.find(({ type }) => type === 'card');
  delete card.retired;
  card.fields.mood = { kind: 'lww', writer: 'client', domain: { type: 'string' } };
  env.options.registry = new Registry(spec);
  env.state = new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') },
    rows: { 'acct:A/probe': [row({ t: 'card', id: 'card0000', life: ['alive', st(1)], born: st(1), f: { title: ['Old', st(1)], mood: ['tense', st(1)] }, seq: 1 })] } }));

  const older = await openAsA(env);
  env.transport.on('hello', async (serve) => {
    const answer = await serve();
    answer.response.body.minSchema = current.version;
    return answer;
  });
  await older.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0000', f: { title: 'New', mood: 'glad' } }]);
  await older.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'Kept', mood: 'calm' } }]);
  await older.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0001', f: { mood: 'glad' } }]);
  await env.pass();
  assert.equal(older.getSnapshot().upgradeRequired, true);
  assert.deepEqual(pushes(env), []);
  older.close();

  env.options.registry = current;
  const engine = await openEngine(env.options);
  try {
    const drawn = Object.fromEntries(engine.observe('self/probe').getSnapshot().drawn.map(({ id, f }) => [id, f]));
    assert.deepEqual(drawn, { card0000: { title: ['New', drawn.card0000.title[1]], mood: ['tense', st(1)] }, card0001: { title: ['Kept', drawn.card0001.title[1]] } });
    assert.deepEqual(env.failures, []);
  } finally { engine.close(); }
});

// engine.md §7.4, §7.8: two bundles of one store version share one leader. An older bundle's tab leads while a newer
// bundle's tab, whose registry adds a card's `aside` (additive, so the minimum stays), writes it. The leader pushes the
// writes as they were committed, a name its own registry does not know included, and the server, serving the newer
// registry, keeps `aside`.
test('an older leader pushes a newer tab\'s write with the field its own registry does not know', async () => {
  const spec = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/sync/probe.registry.json', import.meta.url), 'utf8'));
  spec.version += 1;
  spec.types.find(({ type }) => type === 'card').fields.aside = { kind: 'lww', writer: 'client', domain: { type: 'string' } };
  const newer = new Registry(spec);
  const env = environment();
  env.transport.registry = newer;
  env.state = new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') },
    rows: { 'acct:A/probe': [row({ t: 'card', id: 'card0000', life: ['alive', st(1)], born: st(1), f: { title: ['Old', st(1)] }, seq: 1 })] } }));

  const leader = await openAsA(env);
  const newerTab = await openEngine(env.tab({ registry: newer }).options);
  try {
    await newerTab.start();
    await env.pass();
    assert.deepEqual([leader.leader, newerTab.leader === true], [true, false]);

    await newerTab.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'Kept', aside: 'calm' } }]);
    await newerTab.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0000', f: { aside: 'glad' } }]);
    await env.pass();

    const values = (f) => Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value]));
    assert.deepEqual(pushes(env).flatMap(({ intents }) => intents).map(({ d }) => d.map(({ id, f }) => [id, values(f)])),
      [[['card0001', { title: 'Kept', aside: 'calm' }]], [['card0000', { aside: 'glad' }]]]);
    const cards = env.state.toJSON().rows['acct:A/probe'].filter(({ t }) => t === 'card').map(({ id, f }) => [id, f.aside?.[0]]);
    assert.deepEqual(cards, [['card0000', 'glad'], ['card0001', 'calm']]);
    assert.deepEqual(env.failures, []);
  } finally { newerTab.close(); leader.close(); }
});

test('only a 200 hello says the app is too old by its minSchema', async () => {
  const env = environment(), engine = await openAsA(env);
  await engine.commit('self/probe', card());
  env.transport.on('hello', async (serve) => ({ ...await serve(), response: { status: 503, body: { minSchema: 99 } } }));
  await env.pass();
  assert.equal(said(env).includes('hello'), true);
  assert.equal(engine.getSnapshot().upgradeRequired, false);
  assert.equal(pushes(env).length, 0);

  env.transport.on('hello', async (serve) => {
    const answer = await serve();
    answer.response.body.minSchema = 99;
    return answer;
  });
  await env.pass(60_000);
  assert.equal(engine.getSnapshot().upgradeRequired, true);
  assert.equal(pushes(env).length, 0);
  engine.close();
});

// The server's hello names the registry `named()` answers.
const helloNaming = (env, named) => env.transport.on('hello', async (serve) => {
  const answer = await serve();
  answer.response.body.registry = named();
  return answer;
});

test('a started engine says only hello until one names its registry; one naming another stops the whole store, filed once, until a retry names it', async () => {
  const env = environment();
  let served = 'probe';
  helloNaming(env, () => served);
  const signedIn = await openAsA(env);
  signedIn.close();

  served = 'windmill';
  const engine = await openEngine(env.options);
  engine.observe('self/probe');
  await engine.commit('self/probe', card());
  env.requests.length = 0;
  await engine.start();
  const heard = [];
  await env.pass();
  heard.push(said(env));

  await env.pass(400);
  heard.push(said(env));

  await env.pass(100);
  heard.push(said(env));

  env.connect(false);
  env.connect(true);
  await env.pass();
  heard.push(said(env));

  env.page.hide();
  env.page.show();
  await env.pass();
  heard.push(said(env));

  assert.deepEqual({ heard, stop: engine.getSnapshot().registryStop, filed: env.failures }, {
    heard: [['hello'], ['hello'], ['hello', 'hello'], ['hello', 'hello', 'hello'], ['hello', 'hello', 'hello', 'hello']],
    stop: { stopped: 'registry-mismatch', expected: 'probe', served: 'windmill' },
    filed: ['registry'],
  });

  served = 'probe';
  await env.pass(60_000);
  const pushed = pushes(env).flatMap(({ intents }) => intents).map(({ d }) => d.map(({ id }) => id));
  assert.deepEqual({ stop: engine.getSnapshot().registryStop, pushed, filed: env.failures },
    { stop: null, pushed: [['card0001']], filed: ['registry'] });
  engine.close();
});

test('a signed-out store that holds no tree open asks the server nothing, and says its hello as it opens one', async () => {
  const env = environment();
  const engine = await openEngine(env.options);
  engine.observe('self/probe');
  await engine.start();
  await env.pass();

  await engine.commit('self/probe', card());
  env.connect(false);
  env.connect(true);
  env.page.hide();
  env.page.show();
  await env.pass(60_000);
  const alone = said(env);

  await engine.subscribe('tree/b_00000001');
  await env.pass();
  assert.deepEqual({ alone, opened: said(env), filed: env.failures }, { alone: [], opened: ['hello', 'pull'], filed: [] });
  engine.close();
});

test('a cookie no live session holds costs a signed-out store nothing: its hello and its pull go without it, and only a sign-in\'s question sends it', async () => {
  const env = environment();
  const answers = [];
  for (const endpoint of ['hello', 'pull', 'push']) env.transport.on(endpoint, async (serve, request, { anonymous }) => {
    const answer = await serve();
    if (!anonymous) answer.response = { status: 401, body: { error: 'unauthenticated', as: null } };
    answers.push(`${endpoint} ${anonymous ? 'alone' : 'with the cookie'} ${answer.response.status}`);
    return answer;
  });
  const engine = await openEngine(env.options);
  engine.observe('self/probe');
  await engine.start();

  await engine.subscribe('tree/b_00000001');
  await env.pass();
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });
  await engine.commit('self/probe', card());
  const asked = await engine.askSignIn('ses_first');

  assert.deepEqual({ answers, asked, filed: env.failures },
    { answers: ['hello alone 200', 'pull alone 200', 'hello with the cookie 401'], asked: { failed: true }, filed: ['auth'] });
  engine.close();
});

test('the hello the sender says before a push stops the whole store as the gate\'s own does', async () => {
  const env = environment();
  let served = 'probe';
  helloNaming(env, () => served);
  const engine = await openAsA(env);

  served = 'windmill';
  await engine.commit('self/probe', card());
  await env.pass();

  assert.deepEqual({ sent: said(env).filter((endpoint) => endpoint !== 'pull'), stop: engine.getSnapshot().registryStop, filed: env.failures }, {
    sent: ['hello'],
    stop: { stopped: 'registry-mismatch', expected: 'probe', served: 'windmill' },
    filed: ['registry'],
  });
  engine.close();
});

test('every tab of a store hears the stop its leader\'s hello heard, and its clear, and each files the stop once', async () => {
  const env = environment();
  env.transport.account = 'A';
  let served = 'windmill';
  helloNaming(env, () => served);
  const leader = await openEngine(env.options);
  await leader.start();
  await leader.subscribe('tree/b_00000001');
  await env.pass();
  const follower = await openEngine(env.tab({ newActor: () => 'r_bbbbbbbbbbbb' }).options);
  await follower.start();

  await env.pass(60_000);
  await env.pass(60_000);
  assert.deepEqual(said(env), ['hello', 'hello', 'hello']);
  const stopped = [leader, follower].map((engine) => engine.getSnapshot().registryStop);
  const filed = [...env.failures];

  served = 'probe';
  await env.pass(60_000);
  const hellos = said(env).filter((endpoint) => endpoint === 'hello').length;
  assert.deepEqual({ leaders: [leader.leader, Boolean(follower.leader)], stopped, filed, hellos,
    cleared: [leader, follower].map((engine) => engine.getSnapshot().registryStop) }, {
    leaders: [true, false],
    stopped: [{ stopped: 'registry-mismatch', expected: 'probe', served: 'windmill' }, { stopped: 'registry-mismatch', expected: 'probe', served: 'windmill' }],
    filed: ['registry', 'registry'],
    hellos: 4,
    cleared: [null, null],
  });
  leader.close();
  follower.close();
});

// A bundle of a newer store version opening the device store closes it under this tab, which can keep nothing more.
test('a newer store version opening the device store makes the engine let go of its locks and stop', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  await new Promise((resolve, reject) => {
    const request = env.indexedDB.open(env.options.storeName.database(), STORE_VERSION + 1);
    request.onsuccess = () => { request.result.close(); resolve(); };
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error('the older tab kept the store open'));
  });
  await until(() => engine.closed);
  assert.deepEqual((await env.locks.query()).held, []);
  assert.deepEqual([engine.getSnapshot().upgradeRequired, engine.getSnapshot().superseded], [true, true]);
  assert.deepEqual(env.events.filter(({ name }) => ['sync-upgrade', 'sync-leader'].includes(name)).map(({ name, props }) => `${name}:${props.outcome}`),
    ['sync-leader:acquired', 'sync-upgrade:superseded', 'sync-leader:released']);
  assert.equal(env.channels.messages.at(-1).data.type, 'bye');
  await assert.rejects(engine.commit('self/probe', card('card0002')), (error) => error instanceof CommitError && error.kind === 'store');
  assert.deepEqual(env.failures, []);
});

// engine.md §7.10: a Cancel leaves the replica, its account and its epoch as they were, so a hello asked before it says the truth.
test('work whose hello is answered after a sign-out was begun and cancelled goes to the server once, and once only', async () => {
  const env = environment(), engine = await openAsA(env);
  await engine.commit('self/probe', card());
  const late = env.transport.hold('hello', 1);
  await env.pass();
  assert.equal(late.waiting, 1);

  const cancelled = assert.rejects(engine.beginSignOut(), /sign-out cancelled/);
  await env.pass();
  await engine.cancelSignOut();
  await env.passUntil(cancelled);
  assert.equal(pushes(env).length, 0);
  late.release();
  await env.pass(60_000);

  assert.deepEqual({ pushed: pushes(env).map(({ intents }) => intents.map(({ d }) => d.map(({ id }) => id))), entries: await entries(env),
    stored: Object.keys(env.state.rows['acct:A/probe']) }, { pushed: [[['card0001']]], entries: [], stored: ['["card","card0001"]'] });
  engine.close();
});

test('a hello answered after a sign-out finished with Keep numbers nothing: the account\'s work and the signed-out work stand as they were, and nothing is pushed', async () => {
  const env = environment(), engine = await openAsA(env);
  await engine.commit('self/probe', card());
  const before = await entries(env);
  const late = env.transport.hold('hello', 1);
  await env.pass();
  assert.equal(late.waiting, 1);

  const { counted } = await env.passUntil(engine.beginSignOut());
  assert.equal((await engine.finishSignOut({ choice: 'keep', counted })).complete, true);
  await engine.commit('self/probe', card('card0002'));
  const left = await env.device();
  assert.deepEqual(left.dormantOf('A').entries(), before);
  late.release();
  await env.pass(60_000);

  assert.deepEqual({ device: (await env.device()).toJSON(), pushes: pushes(env).length }, { device: left.toJSON(), pushes: 0 });
  engine.close();
});

test('a delayed hello cannot number work after the local server epoch changes', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const firstPull = env.transport.hold('pull', 1);
  await env.pass();
  await engine.commit('self/probe', card());
  const before = (await env.device()).activeReplica;
  const late = env.transport.hold('hello', 1);
  await env.pass();
  assert.deepEqual({ epoch: before.meta.serverEpoch, waiting: [firstPull.waiting, late.waiting] }, { epoch: null, waiting: [1, 1] });

  firstPull.release();
  await env.pass();
  const next = env.transport.hold('hello');
  late.release();
  await env.pass();
  const { activeReplica } = await env.device();
  assert.equal(activeReplica.meta.serverEpoch, 'ep-1');
  assert.deepEqual(activeReplica.entries(), before.entries());
  assert.equal(activeReplica.meta.nextN, before.meta.nextN);
  assert.equal(pushes(env).length, 0);

  next.release();
  await env.pass();
  assert.equal(pushes(env).length, 1);
  engine.close();
});

test('offline reload boots confirmed views and held work entirely from IndexedDB without network', async () => {
  const env = environment();
  let engine = await openEngine(env.options);
  const result = await engine.commit('self/probe', card(), { hold: true });
  const expected = engine.observe('self/probe').getSnapshot();
  engine.close();

  env.connect(false);
  engine = await openEngine(env.options);
  assert.deepEqual(engine.observe('self/probe').getSnapshot(), expected);
  assert.equal((await env.device()).activeReplica.entry(result.localIds[0]).state, 'held');
  await engine.start();
  await env.pass();
  assert.equal((await env.device()).activeReplica.entry(result.localIds[0]).state, 'ready');
  assert.equal(env.requests.length, 0);
  engine.close();
});

// engine.md §7.6: stored notices come from older builds and other devices. One the engine cannot decode hides only itself:
// the product's notices and a scope's observation read the rest, and the store keeps it as stored. Storage reports the count
// once it changes to a new non-zero value, with nothing of the notices' content; a report that did not go out is tried again.
test('a stored notice that does not decode hides only itself, stays as stored and reports storage once with its count', async () => {
  const env = environment();
  const reports = [];
  let refused = 1;
  env.options.telemetry = { ...env.options.telemetry, failure: (operation, tags) => {
    if (refused-- > 0) throw new Error('sink down');
    reports.push([operation, tags]);
  } };
  const tag = { t: 'tag', id: 'oak', born: st(5000), life: ['alive', st(5000)], f: { label: ['Oak', st(5000)] } };
  const kept = { id: 'notice:g1/0', scope: 'tree/b_00000001', code: 'scope-dead', content: { d: [tag] }, at: 5001 };
  const stored = [kept, { ...kept, id: 'notice:g2/0', content: { d: [tag], dependents: 5 } }, null, '{"id":"notice:g3/0"'];
  const device = env.fresh();
  device.activeReplica.notices.push(...structuredClone(stored));
  await env.seed(device);

  const engine = await openEngine(env.options);
  try {
    const notices = engine.observeNotices('probe');
    const tree = engine.observe('tree/b_00000001');
    assert.deepEqual({ product: notices.getSnapshot().notices, tree: tree.getSnapshot().notices, reports },
      { product: [kept], tree: [kept], reports: [] });
    await engine.commit('self/probe', card());
    await engine.commit('self/probe', card('card0002'));
    assert.equal(await engine.dismissNotices(['notice:g2/0']), false);
    assert.deepEqual({ stored: (await env.device()).activeReplica.notices, reports },
      { stored, reports: [['storage', { reads_failed: '3', rails: 'test' }]] });
  } finally { engine.close(); }
});

test('an outgrown orphan whose origin notice is gone ends with a notice of its own holding its held-back edit, and the sender goes on to push the work behind it', async () => {
  const env = environment();
  env.options.limits = { PUSH_MAX_BYTES: 1500 };
  const created = { t: 'card', id: 'card0009', born: st(900), life: ['alive', st(900)], f: { body: ['x'.repeat(2000), st(900)], title: ['Nine', st(900)] } };
  const edited = { t: 'card', id: 'card0009', born: st(900), f: { title: ['Ninth', st(901)] } };
  const device = env.fresh({ state: 'bound', account: 'A' });
  const entry = (k, d, extra) => ({ localId: `g${k}/0`, gestureId: `g${k}`, lineage: device.activeReplica.meta.lineage, scope: 'self/probe',
    state: 'ready', commitOrder: k, releaseAt: 0, stamp: st(892 + k), intent: { scope: 'self/probe', d, gestureId: `g${k}` }, ...extra });
  device.activeReplica.outbox.push(entry(8, [created], { orphanOf: 'g7/0' }), entry(9, [edited]));
  await env.seed(device);

  env.transport.account = 'A';
  env.transport.on('pull', () => null);
  const engine = await openEngine(env.options);
  await engine.commit('self/probe', card('card0005'));
  await engine.start();
  await env.pass();

  const { notices, outbox } = (await env.device()).activeReplica;
  assert.deepEqual({
    failures: env.failures,
    pushed: pushes(env).map(({ intents }) => intents.flatMap(({ d }) => d.map(({ id }) => id))),
    notices: notices.map(({ id, code, content }) => ({ id, code, content: sameJson(content, { d: [created], dependents: [{ d: [edited], scope: 'self/probe' }] }) })),
    outbox: outbox.map(({ state }) => state),
  }, {
    failures: ['orphan-origin-gone'],
    pushed: [['card0005']],
    notices: [{ id: 'notice:g8/0', code: 'too-large', content: true }],
    outbox: ['acked'],
  });
  engine.close();
});

test('durable commits publish stable React snapshots; exceptions publish no partial view', async () => {
  const env = environment(), engine = await openEngine(env.options);
  const observation = engine.observe('self/probe');
  assert.equal(observation.getSnapshot(), observation.getSnapshot());
  const snapshots = [];
  const unsubscribe = observation.subscribe(() => snapshots.push(observation.getSnapshot()));
  await engine.commit('self/probe', card(), { hold: true });
  assert.equal(snapshots.length, 1);
  assert.equal(snapshots[0].drawn[0].f.title[0], 'secret');
  assert.deepEqual(snapshots[0].stored, []);
  assert.equal(Object.isFrozen(snapshots[0].drawn), true);
  const before = observation.getSnapshot();
  await assert.rejects(engine.commit('self/probe', () => { throw new Error('private content'); }));
  assert.equal(observation.getSnapshot(), before);
  assert.equal(snapshots.length, 1);
  unsubscribe(); engine.close();
});

test('a store that cannot commit is a store failure reported as storage; a transaction body’s own throw passes to its caller unreported', async () => {
  const env = environment(), engine = await openEngine(env.options);
  const refusal = new Error('the product refuses this');
  await assert.rejects(engine.commit('self/probe', () => { throw refusal; }), (error) => error === refusal);
  await assert.rejects(engine.commit('self/probe', [{ op: 'nope', t: 'card', id: 'card0002' }]),
    (error) => error instanceof CommitError && error.kind === 'malformed');
  const bug = new TypeError('a step broke');
  await assert.rejects(engine.commit('self/probe', () => { throw bug; }), (error) => error === bug);
  assert.deepEqual(env.failures, []);

  const quota = new DOMException('quota', 'QuotaExceededError');
  env.storage.on('commit', () => { throw quota; });
  await assert.rejects(engine.commit('self/probe', card('card0003')),
    (error) => error instanceof CommitError && error.kind === 'store' && error.cause === quota);
  assert.deepEqual(env.failures, ['storage']);
  engine.close();
});

// A bundle of the version before meets the store this one upgraded; this bundle's own upgrade of a store aborts. Each
// open fails reporting its own operation once, and the store keeps what it held.
test('an aborted upgrade reports store-upgrade and a bundle older than the store store-version, each once, and the store keeps its work', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card('card0001'));
  const expected = (await env.device()).toJSON();
  engine.close();

  const aborted = { open(name) {
    const request = env.indexedDB.open(name, STORE_VERSION + 1);
    request.addEventListener('upgradeneeded', () => { request.transaction.abort(); });
    return request;
  } };
  await assert.rejects(openEngine({ ...env.options, indexedDB: aborted }), (error) => error.operation === 'store-upgrade');
  assert.deepEqual(env.failures, ['store-upgrade']);

  await new Promise((resolve, reject) => {
    const request = env.indexedDB.open(env.options.storeName.database(), STORE_VERSION + 1);
    request.onsuccess = () => { request.result.close(); resolve(); };
    request.onerror = () => reject(request.error);
  });
  await assert.rejects(openEngine(env.options), (error) => error.operation === 'store-version');
  assert.deepEqual(env.failures, ['store-upgrade', 'store-version']);

  const kept = await readDevice({ ...env.options, storeVersion: STORE_VERSION + 1 });
  assert.deepEqual(kept.toJSON(), expected);
});

test('an upgrade an older tab held up, which the newer bundle gave up on, changes nothing once that tab lets go: the store keeps its version and its work', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  const expected = (await env.device()).toJSON();
  engine.close();

  const older = await new Promise((resolve, reject) => {
    const request = env.indexedDB.open(env.options.storeName.database(), STORE_VERSION);
    Object.assign(request, { onsuccess: () => resolve(request.result), onerror: () => reject(request.error) });
  });
  let upgrade;
  const newer = { open: (name) => (upgrade = env.indexedDB.open(name, STORE_VERSION + 1)) };
  await assert.rejects(openEngine({ ...env.options, indexedDB: newer }), { message: 'sync storage blocked' });

  const ended = new Promise((resolve) => { for (const end of ['success', 'error']) upgrade.addEventListener(end, resolve); });
  older.close();
  await ended;
  const again = await openEngine(env.options);
  assert.deepEqual({ kept: (await env.device()).toJSON(), drawn: drawnIds(again), failures: env.failures },
    { kept: expected, drawn: ['card0001'], failures: ['storage'] });
  again.close();
});

test('dismissing a notice the active replica does not hold answers false, changes nothing and reports nothing', async () => {
  const env = environment(), engine = await open(env);
  const before = (await env.device()).toJSON();
  const { revision } = engine.getSnapshot();
  assert.equal(await engine.dismissNotices(['notice:gone/0']), false);
  assert.deepEqual({ device: (await env.device()).toJSON(), revision: engine.getSnapshot().revision, failures: env.failures },
    { device: before, revision, failures: [] });
  engine.close();
});

test('a store failure while sending or pulling reports storage once and never as transport', async () => {
  const env = environment(), engine = await openAsA(env);
  await engine.commit('self/probe', card());
  env.storage.on('readwrite', () => { throw new DOMException('quota', 'QuotaExceededError'); });
  await env.pass();
  assert.deepEqual(said(env), ['hello']);
  assert.deepEqual(env.failures, ['storage', 'storage']);
  engine.close();
});

test('a product hook that throws while a push result applies reports hook, never transport, and the push goes again', async () => {
  const env = environment();
  let broken = true;
  env.options.onPushResult = () => { if (broken) throw new Error('a product bug'); };
  const engine = await openAsA(env);
  env.transport.on('pull', () => null);
  await engine.commit('self/probe', card());
  await env.pass();
  assert.deepEqual({ failures: env.failures, states: await states(env) }, { failures: ['hook'], states: ['sent'] });

  broken = false;
  await env.pass(300_000);
  const sent = (await states(env)).filter((state) => state === 'sent').length;
  assert.deepEqual({ failures: env.failures, sent, pushes: pushes(env).length }, { failures: ['hook'], sent: 0, pushes: 2 });
  engine.close();
});

// engine.md §7.7: an acknowledged command whose write map joined board b_00000001 to b_00000002 predicted a tag in the
// joined board's tree that no receipt stamped, so it waits for that tree's pull.
const joinedTree = 'tree/b_00000002';
async function waitingOnAJoin(env) {
  const device = env.fresh({ state: 'bound', account: 'A', serverEpoch: 'ep-1' });
  device.activeReplica.outbox.push({ localId: 'g9/0', gestureId: 'g9', lineage: device.activeReplica.meta.lineage, scope: 'self/probe', state: 'acked',
    commitOrder: 1, releaseAt: 0, stamp: st(100), n: 1, resultEpoch: 'ep-1',
    intent: { scope: 'self/probe', cmd: { name: 'probe.plant', args: {} }, d: [], gestureId: 'g9' },
    writeTargets: [{ t: 'board', from: 'b_00000001', id: 'b_00000002' }],
    predictions: [{ scope: joinedTree, resultSeq: 4, d: [{ t: 'tag', id: 'tag00001', born: st(100), life: ['alive', st(100)], f: {} }] }] });
  await env.seed(device);

  env.transport.account = 'A';
  const engine = await openEngine(env.options);
  await engine.start();
  return engine;
}
const joinedPulls = (env) => env.requests.filter(({ endpoint, request }) => endpoint === 'pull' && request.scopes.some(({ scope }) => scope === joinedTree));

test('a joined scope pulled alone that the server keeps failing while it answers the rest is released at JOINED_PULL_FAULT_MS, reported as joined once', async () => {
  const env = environment(), engine = await waitingOnAJoin(env);
  env.transport.on('pull', (serve, request) => (request.scopes.some(({ scope }) => scope === joinedTree)
    ? { response: { status: 500, body: { error: 'internal' } }, timing: {} } : serve()));
  const outbox = async () => (await entries(env)).map(({ localId }) => localId);

  await env.pass();
  assert.equal(joinedPulls(env).length, 1);
  await env.pass(299_999);
  assert.equal(joinedPulls(env).length, 2);
  assert.deepEqual({ failures: env.failures, outbox: await outbox() }, { failures: [], outbox: ['g9/0'] });

  env.page.show();
  await env.pass(1);
  assert.deepEqual({ failures: env.failures, outbox: await outbox() }, { failures: ['joined'], outbox: [] });
  assert.deepEqual([...new Set(joinedPulls(env).map(({ request }) => request.scopes.length))], [1], 'the joined scope is pulled alone');
  engine.close();
});

test('a joined scope whose pulls fail while the whole server answers 503 is never released', async () => {
  const env = environment(), engine = await waitingOnAJoin(env);
  env.transport.on('pull', () => ({ response: { status: 503, body: { error: 'unavailable', retryAfterMs: 0 } }, timing: {} }));
  for (let minute = 0; minute <= 10; minute++) {
    env.page.show();
    await env.pass(60_000);
  }

  assert.ok(joinedPulls(env).length > 0, 'the joined scope takes its turn beside the failing rest');
  assert.deepEqual([...new Set(joinedPulls(env).map(({ request }) => request.scopes.length))], [1]);
  assert.deepEqual({ failures: env.failures, outbox: (await entries(env)).map(({ localId }) => localId) },
    { failures: [], outbox: ['g9/0'] });
  engine.close();
});

test('a burst of writes in one minute never starves the transport failure that follows it', async () => {
  const env = environment(), engine = await openAsA(env);
  for (let n = 0; n < 40; n++) await engine.commit('self/probe', [{ op: 'put', t: 'day', id: `2026-10-${String(n % 28 + 1).padStart(2, '0')}`, present: true, f: { score: n % 11 } }]);
  assert.ok(env.events.filter(({ name }) => name === 'sync-writer').length > 0);
  env.transport.on('pull', () => null);
  env.transport.on('hello', () => { throw new Error('offline'); });
  await env.pass();
  assert.deepEqual(env.failures, ['transport']);
  engine.close();
});

test('an observation lives while a hold is unreleased: a released hold hears nothing more, and the last release drops the scope', async () => {
  const env = environment(), engine = await open(env), tree = 'tree/b_00000001';
  const write = (id) => engine.commit(tree, [{ op: 'create', t: 'tag', id, f: { label: id } }]);
  try {
    const first = engine.observe(tree), second = engine.observe(tree);
    const heard = [0, 0];
    first.subscribe(() => heard[0]++);
    second.subscribe(() => heard[1]++);
    await write('oak');
    assert.ok(heard[0] > 0 && heard[1] > 0);

    first.release(); first.release();
    const [before, other] = heard;
    await write('ash');
    assert.equal(heard[0], before);
    assert.ok(heard[1] > other);
    const shared = second.getSnapshot();
    assert.deepEqual(shared.drawn.map(({ id }) => id), ['ash', 'oak']);

    // Whoever observes the scope while it is held shares its snapshot; the last release drops it, so the next begins anew.
    const joining = engine.observe(tree);
    assert.equal(joining.getSnapshot(), shared);
    joining.release();
    second.release();
    const silent = [...heard];
    const anew = engine.observe(tree);
    assert.notEqual(anew.getSnapshot(), shared);
    anew.release();

    await write('elm');
    assert.deepEqual(heard, silent);
    const third = engine.observe(tree);
    assert.deepEqual(third.getSnapshot().drawn.map(({ id }) => id), ['ash', 'elm', 'oak']);
    third.release();
  } finally { engine.close(); }
});

test('every publication reads every scope the replica holds: a tree pulled unobserved is whole at its first observation', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  const tags = ['ash', 'elm', 'oak'].map((id, index) => row({ t: 'tag', id, life: ['alive', st(1)], born: st(1), seq: index + 2 }));
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })], 'tree:b_00000001': tags },
  }));
  const engine = await openAsA(env);
  try {
    // The first pull brought the board, and the next brings its tree.
    env.page.show();
    await env.pass();
    const view = engine.observe(tree).getSnapshot();
    assert.deepEqual({ loaded: view.loaded, drawn: view.drawn.map(({ id }) => id) }, { loaded: true, drawn: ['ash', 'elm', 'oak'] });
  } finally { engine.close(); }
});

test('the engine snapshot says the connection: offline from the browser, unreachable after a request failed, online once one answers, in every tab', async () => {
  const env = environment(), engine = await openAsA(env), other = await openEngine(env.tab().options);
  try {
    await other.start();
    await env.pass();
    const told = [];
    engine.observeEngine(() => told.push(engine.getSnapshot().connection));
    const connections = () => [engine, other].map((each) => each.getSnapshot().connection);
    const pull = async () => { env.page.show(); await env.pass(); };
    assert.deepEqual(connections(), ['online', 'online']);

    env.transport.on('pull', () => { throw new Error('offline'); });
    await pull();
    assert.deepEqual(connections(), ['unreachable', 'unreachable']);

    env.transport.on('pull', () => ({ response: { status: 503, body: { retryAfterMs: 0 } }, timing: {} }));
    await pull();
    assert.deepEqual(connections(), ['unreachable', 'unreachable']);

    env.transport.on('pull', null);
    await pull();
    assert.deepEqual(connections(), ['online', 'online']);

    env.connect(false);
    assert.equal(engine.getSnapshot().connection, 'offline');
    env.connect(true);
    assert.equal(engine.getSnapshot().connection, 'online');
    assert.deepEqual(told.filter((state, index) => state !== told[index - 1]), ['unreachable', 'online', 'offline', 'online']);
  } finally { other.close(); engine.close(); }
});

test('an observation names the drawn records an outbox entry still changes and counts its scope\'s entries by state', async () => {
  const env = environment(), engine = await openAsA(env);
  try {
    const view = engine.observe('self/probe');
    await engine.commit('self/probe', card('card0001'), { hold: true });
    await engine.commit('self/probe', card('card0002'));
    let snapshot = view.getSnapshot();
    assert.deepEqual(snapshot.pending.map(({ id }) => id), ['card0001', 'card0002']);
    assert.ok(snapshot.pending.every((record, index) => record === snapshot.drawn[index]));
    assert.deepEqual(snapshot.outbox, { held: 1, ready: 1, sent: 0, acked: 0 });

    const pulled = env.transport.hold('pull');
    await env.pass(CONSTANTS.HOLD_MS);
    assert.deepEqual(view.getSnapshot().outbox, { held: 0, ready: 0, sent: 0, acked: 2 });

    pulled.release();
    await env.pass();
    snapshot = view.getSnapshot();
    assert.deepEqual(snapshot.pending, []);
    assert.deepEqual(snapshot.outbox, { held: 0, ready: 0, sent: 0, acked: 0 });
    assert.deepEqual(snapshot.drawn.map(({ id, seq }) => [id, typeof seq]), [['card0001', 'number'], ['card0002', 'number']]);
  } finally { engine.close(); }
});

test('undo offers are the held gestures, each with its own deadline and records, until undone or released', async () => {
  const env = environment(), engine = await openEngine(env.options);
  const observation = engine.observe('self/probe');
  const first = await engine.commit('self/probe', card('card0001'), { hold: true });
  await env.pass(4000);
  const second = await engine.commit('self/probe', card('card0002'), { hold: true });
  const third = await engine.commit('self/probe', card('card0003'));
  assert.deepEqual([first, second, third].map(({ releaseAt }) => releaseAt), [1000 + 9000, 5000 + 9000, null]);
  const { activeReplica } = await env.device();
  const gesture = (result) => activeReplica.entry(result.localIds[0]).gestureId;
  assert.deepEqual(observation.getSnapshot().undoOffers, [
    { id: gesture(first), releaseAt: 1000 + 9000, records: [{ t: 'card', id: 'card0001' }] },
    { id: gesture(second), releaseAt: 5000 + 9000, records: [{ t: 'card', id: 'card0002' }] },
  ]);
  assert.equal(await engine.undo(gesture(second)), true);
  assert.deepEqual(observation.getSnapshot().undoOffers.map((offer) => offer.id), [gesture(first)]);
  await env.pass(1000 + 9000 - env.timers.time);
  assert.deepEqual(observation.getSnapshot().undoOffers, []);
  engine.close();
});

test('an Undo asked after its window takes back nothing, neither a gesture kept signed out nor one already pushed', async () => {
  const env = environment(), engine = await open(env);
  const undoneLate = async (id) => {
    await engine.commit('self/probe', card(id), { hold: true });
    await env.pass(CONSTANTS.HOLD_MS);
    const before = await states(env);
    const { gestureId } = (await entries(env)).at(-1);
    return { before, undone: await engine.undo(gestureId), after: await states(env), drawn: drawnIds(engine) };
  };
  const signedOut = await undoneLate('card0001');

  env.transport.account = 'A';
  await signIn(engine, 'A');
  await env.pass();
  env.transport.on('push', async (serve) => {
    await serve();
    throw new Error('lost reply');
  });
  const pushed = await undoneLate('card0002');

  assert.deepEqual({ signedOut, pushed }, {
    signedOut: { before: ['ready'], undone: false, after: ['ready'], drawn: ['card0001'] },
    pushed: { before: ['sent'], undone: false, after: ['sent'], drawn: ['card0001', 'card0002'] },
  });
  engine.close();
});

test('the first tab releases held work; a second tab preserves the current Undo window', async () => {
  const env = environment(), a = await open(env);
  const { localIds: [localId] } = await a.commit('self/probe', card(), { hold: true });
  const b = await openEngine(env.tab().options);
  await b.start();
  await env.pass();
  const held = (await env.device()).activeReplica.entry(localId);
  assert.equal(held.state, 'held');
  assert.equal(await b.undo(held.gestureId), true);
  await env.pass();
  assert.deepEqual((await env.device()).activeReplica.outbox, []);
  assert.deepEqual(a.observe('self/probe').getSnapshot().undoOffers, []);

  a.close();
  await env.pass();
  assert.equal(b.leader, true);
  b.close();
});

test('same-account refreshes preserve holds until Undo or their original deadline', async () => {
  const env = environment(), engine = await openAsA(env);
  env.transport.on('pull', () => null);
  const heldAs = async ({ localIds }) => (await env.device()).activeReplica.entry(localIds[0]);
  const first = await engine.commit('self/probe', card(), { hold: true });
  const { gestureId, releaseAt } = await heldAs(first);
  for (let n = 0; n < 3; n++) {
    assert.equal((await signIn(engine, 'A')).complete, true);
    await env.pass();
    const held = await heldAs(first);
    assert.deepEqual([held.state, held.releaseAt], ['held', releaseAt]);
  }
  assert.equal(pushes(env).length, 0);
  assert.equal(await engine.undo(gestureId), true);

  const second = await engine.commit('self/probe', card('card0002'), { hold: true });
  await env.pass((await heldAs(second)).releaseAt - env.timers.time - 1);
  await signIn(engine, 'A');
  await env.pass();
  assert.equal((await heldAs(second)).state, 'held');
  assert.equal(pushes(env).length, 0);
  await env.pass(1);
  assert.equal((await heldAs(second)).state, 'acked');
  engine.close();
});

test('each held gesture goes up at its own deadline, whatever is held after it', async () => {
  const env = environment(), engine = await openAsA(env);
  for (const id of ['card0001', 'card0002', 'card0003']) {
    await engine.commit('self/probe', card(id), { hold: true });
    await env.pass(1000);
  }

  const sent = [];
  for (const ms of [CONSTANTS.HOLD_MS - 3001, 1, 999, 1, 999, 1]) {
    await env.pass(ms);
    sent.push(pushes(env).flatMap(({ intents }) => intents.map(({ d: [{ id }] }) => id)));
  }
  assert.deepEqual(sent, [[], ['card0001'], ['card0001'], ['card0001', 'card0002'], ['card0001', 'card0002'], ['card0001', 'card0002', 'card0003']]);
  engine.close();
});

test('a device whose clock is an hour ahead stamps a write by the server\'s time, and ends its hold by its own, a window after it began', async () => {
  const env = environment(), ahead = 3_600_000;
  env.options.now = () => env.timers.time + ahead;
  env.transport.onEvery(async (serve) => {
    const answer = await serve();
    for (const reading of [answer.timing.send, answer.timing.recv]) reading.wall += ahead;
    return answer;
  });
  const engine = await openAsA(env);

  const { stamp, releaseAt } = await engine.commit('self/probe', card(), { hold: true });
  const written = { stamped: Number(stamp.split(':')[0]) - env.timers.time, now: engine.physNow() - env.timers.time, heldFor: releaseAt - env.options.now() };
  await env.pass(CONSTANTS.HOLD_MS - 1);
  const lastMoment = await states(env);
  await env.pass(1);
  assert.deepEqual({ written, lastMoment, pushes: pushes(env).length, waiting: await states(env) },
    { written: { stamped: 0, now: 0, heldFor: CONSTANTS.HOLD_MS }, lastMoment: ['held'], pushes: 1, waiting: [] });
  engine.close();
});

test('a write over one the tab pulled stands over it, though the device that wrote that one has its clock a minute ahead', async () => {
  const env = environment(), engine = await openAsA(env);
  cardElsewhere(env, 'card0001', st(env.timers.time + 60_000));
  env.page.show();
  await env.pass();

  const title = () => engine.observe('self/probe').getSnapshot().drawn[0].f.title[0];
  const pulled = title();
  await engine.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'mine' } }]);
  const committed = title();
  await env.pass();
  assert.deepEqual({ pulled, committed, answered: title(), served: env.state.row('acct:A/probe', 'card', 'card0001').f.title[0] },
    { pulled: 'theirs', committed: 'mine', answered: 'mine', served: 'mine' });
  engine.close();
});

test('each tab stamps under an actor of its own, and the one that re-identifies the replica takes a new one', async () => {
  const env = environment();
  let minted = 0;
  env.options.newActor = () => `r_${String(++minted).padStart(12, '0')}`;
  const tabs = [await openAsA(env)];
  while (tabs.length < 3) {
    const tab = await openEngine(env.tab().options);
    await tab.start();
    tabs.push(tab);
  }
  await env.pass();

  const actors = async (change) => {
    const written = [];
    for (const [index, tab] of tabs.entries()) written.push(await tab.commit('self/probe', change(`card000${index}`)));
    return written.map(({ stamp }) => stamp.split(':')[2]);
  };
  const before = await actors((id) => card(id));
  env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  env.page.show();
  await env.pass();
  const [renewed, ...others] = await actors((id) => [{ op: 'update', t: 'card', id, f: { title: 'renamed' } }]);

  assert.deepEqual({ apart: new Set([...before, renewed]).size, others }, { apart: 4, others: before.slice(1) });
  for (const tab of tabs) tab.close();
});

test('a page left for good sends what it holds at once; one left for a moment, or beside another in view, keeps it held', async () => {
  const env = environment(), engine = await openAsA(env);
  const beside = env.tab(), other = await openEngine(beside.options);
  await other.start();
  await env.pass();
  const outliveThePage = [];
  env.transport.on('push', (serve, request, { keepalive }) => {
    outliveThePage.push(keepalive);
    return serve();
  });
  await engine.commit('self/probe', card(), { hold: true });

  env.page.hide();
  await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);
  assert.deepEqual(await states(env), ['held']);

  beside.page.hide();
  await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS - 1);
  beside.page.show();
  await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);
  assert.deepEqual(await states(env), ['held']);
  assert.deepEqual(pushes(env), []);

  beside.page.hide();
  await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);
  assert.deepEqual(pushes(env).map(({ intents }) => intents.map(({ d: [{ id }] }) => id)), [['card0001']]);
  assert.deepEqual(outliveThePage, [true]);
  engine.close(); other.close();
});

// What a tab holds of the browser besides its page: its open stores, the store's locks and its channels.
const holds = async (env) => {
  const { held, pending } = await env.locks.query();
  return { stores: env.storage.connections.size, locks: held.length + pending.length, channels: env.channels.channels.size };
};

test('persisted restore reopens storage and coordination and retains observations and listeners', async () => {
  const env = environment(), engine = await open(env);
  const observation = engine.observe('self/probe'), events = [], seen = [];
  observation.subscribe(() => seen.push(observation.getSnapshot()));
  engine.onEvent((event) => events.push(event.event));
  env.page.suspend();
  assert.equal(engine.closed, true);
  await env.pass();
  assert.deepEqual(await holds(env), { stores: 0, locks: 0, channels: 0 });

  const writer = await openEngine(env.tab().options);
  await writer.start();
  await writer.commit('self/probe', card());
  env.connect(false);
  env.page.restore();
  await env.pass();
  assert.equal(engine.closed, false);
  assert.equal(engine.online, false);
  assert.equal(engine.observe('self/probe').getSnapshot(), observation.getSnapshot());
  assert.equal(observation.getSnapshot().drawn[0].id, 'card0001');
  assert.equal(seen.at(-1), observation.getSnapshot());
  assert.deepEqual(events, ['suspended', 'restored']);

  writer.close();
  await env.pass();
  assert.equal(engine.leader, true);
  await engine.commit('self/probe', card('card0002'));
  assert.equal(observation.getSnapshot().drawn.length, 2);
  engine.close();
});

test('a tab opened behind another with no connection hears both change while its store opens: it leads, and ends the session it owes', async () => {
  const env = environment();
  servePublicTree(env);
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); };
  const before = await openAsA(env);
  const session = before.knownSession();
  env.connect(false);
  await before.finishSignOut({ choice: 'keep' });
  before.close();
  env.transport.account = null;

  env.page.hide();
  const engine = await openEngine(env.options);
  const opened = { connection: engine.getSnapshot().connection, owed: engine.owedSession() };
  env.page.show();
  env.connect(true);
  await engine.start();
  // Only a tab that is shown opens a live socket.
  const sockets = env.sockets.length;
  await engine.subscribe('tree/b_00000001');
  await env.pass();

  assert.deepEqual({ opened, connection: engine.getSnapshot().connection, sockets: env.sockets.length - sockets, owed: engine.owedSession(), leads: engine.leader, ended: [...new Set(ended)] }, {
    opened: { connection: 'offline', owed: session },
    connection: 'online', sockets: 1, owed: null, leads: true, ended: [session],
  });
  engine.close();
});

test('failed restore reports storage failure, retains local work and permits a later restore', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  const events = []; engine.onEvent((event) => events.push(event.event));
  env.page.suspend();
  env.storage.on('open', () => { throw new Error('storage blocked'); });
  env.page.restore(); await assert.rejects(engine.restoring, /storage blocked/);
  assert.equal(engine.closed, true);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.length, 1);
  assert.ok(events.includes('restoreFailed'));
  assert.ok(env.failures.includes('storage'));

  env.storage.on('open', null);
  env.page.restore();
  await env.pass();
  assert.equal(engine.closed, false);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.length, 1);
  engine.close();
});

test('a write while the page is suspended waits for the restore and lands in the reopened store, the views standing meanwhile', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  const observation = engine.observe('self/probe');
  const held = observation.getSnapshot();
  env.page.suspend();
  let landed = false;
  const writing = engine.commit('self/probe', card('card0002')).then((outcome) => { landed = true; return outcome; });
  await env.pass();
  assert.deepEqual({ landed, closed: engine.closed, snapshot: observation.getSnapshot() === held,
    drawn: observation.getSnapshot().drawn.map((record) => record.id) }, { landed: false, closed: true, snapshot: true, drawn: ['card0001'] });

  env.page.restore();
  const outcome = await writing;
  assert.deepEqual({ localIds: outcome.localIds.length, drawn: observation.getSnapshot().drawn.map((record) => record.id).sort(),
    stored: (await entries(env)).length, failures: env.failures },
  { localIds: 1, drawn: ['card0001', 'card0002'], stored: 2, failures: [] });
  engine.close();
});

test('a write waiting on a restore that fails fails as the store; one issued after it fails at once, reported, and the next restore takes the writes after it', async () => {
  const env = environment(), engine = await open(env);
  env.page.suspend();
  const waiting = engine.commit('self/probe', card());
  env.storage.on('open', () => { throw new Error('storage blocked'); });
  env.page.restore();
  await assert.rejects(engine.restoring, /storage blocked/);
  await assert.rejects(waiting, (error) => error instanceof CommitError && error.kind === 'store');
  assert.deepEqual(env.failures, ['storage']);

  const settled = (promise) => promise.then(() => 'landed', (error) => `${error.constructor.name}:${error.kind}`);
  const given = [settled(engine.commit('self/probe', card('card0002'))), settled(signIn(engine, 'A'))];
  let answers = null;
  Promise.all(given).then((each) => { answers = each; });
  await env.pass();
  assert.deepEqual({ answers, failures: env.failures }, { answers: ['CommitError:store', 'CommitError:store'], failures: ['storage', 'storage', 'storage'] });

  env.storage.on('open', null);
  env.page.restore();
  const later = await engine.commit('self/probe', card('card0003'));
  assert.equal(later.localIds.length, 1);
  assert.deepEqual((await entries(env)).map((entry) => entry.intent.d[0].id), ['card0003']);
  engine.close();
});

test('a write waiting on a suspended page fails as the store when the engine closes for good', async () => {
  const env = environment(), engine = await open(env);
  env.page.suspend();
  const waiting = engine.commit('self/probe', card());
  engine.close();
  await assert.rejects(waiting, (error) => error instanceof CommitError && error.kind === 'store');
  assert.deepEqual(env.failures, []);
});

const seatMoves = {
  'signs A out and B in': { seat: async (engine, env) => { env.transport.account = 'A'; await signIn(engine, 'A'); },
    move: async (other, env) => { await other.finishSignOut({ choice: 'keep' }); env.transport.account = 'B'; await signIn(other, 'B'); } },
  'binds the anon replica in place to B': { seat: (engine) => engine.commit('self/probe', card('card0009')),
    move: async (other, env) => { env.transport.account = 'B'; assert.equal((await signIn(other, 'B')).complete, true); } },
};
for (const [name, { seat, move }] of Object.entries(seatMoves)) test(`a commit and an act the back/forward cache held while another tab ${name} land in no seat, tell not-writable and report nothing`, async () => {
  const env = environment(), engine = await open(env);
  await seat(engine, env);
  const { replica } = engine.getSnapshot();
  env.page.suspend();
  const held = [engine.commit('self/probe', card('card0101')), engine.commitAct([{ scope: 'self/probe', changes: card('card0102') }])];
  const other = await openEngine(env.tab().options);
  await other.start();
  await move(other, env);
  other.close();
  const told = { events: env.events.length, failures: env.failures.length };
  env.page.restore();

  const outcomes = await Promise.all(held.map((write) => write.then(() => 'landed', (error) => error.constructor.name)));
  const landed = (await env.device()).replicas
    .flatMap((each) => each.entries().map((entry) => entry.intent.d[0].id)).filter((id) => ['card0101', 'card0102'].includes(id));
  assert.deepEqual({ outcomes, landed, account: engine.getSnapshot().account, sameReplica: engine.getSnapshot().replica === replica,
    commits: env.events.slice(told.events).filter((event) => event.name === 'sync-commit'), failures: env.failures.slice(told.failures) },
  { outcomes: ['ReplicaChanged', 'ReplicaChanged'], landed: [], account: 'B', sameReplica: name.includes('in place'),
    commits: [{ name: 'sync-commit', props: { outcome: 'not-writable' } }, { name: 'sync-commit', props: { outcome: 'not-writable' } }], failures: [] });
  engine.close();
});

test('an explicit close during a stalled restore cannot resurrect coordination or storage', async () => {
  const env = environment(), engine = await open(env);
  env.page.suspend();
  const reopened = env.storage.hold('open');
  env.page.restore();
  await env.pass();
  assert.deepEqual([reopened.waiting, env.storage.connections.size], [1, 1]);
  engine.close();
  reopened.release();
  await env.pass();
  assert.equal(engine.closed, true);
  assert.deepEqual(await holds(env), { stores: 0, locks: 0, channels: 0 });
});

test('hello, push and pull converge the persisted browser views with the reference server', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  const pulled = env.transport.hold('pull');
  await env.pass();
  assert.deepEqual(await states(env), ['acked']);

  pulled.release();
  await env.pass();
  const { activeReplica } = await env.device();
  assert.deepEqual(activeReplica.outbox, []);
  assert.equal(activeReplica.confirmedRows('self/probe')[0].f.title[0], 'secret');
  assert.equal(engine.observe('self/probe').getSnapshot().firstPullComplete, true);
  // The pull asked as the sign-in binds left before the push; the one after it brings what the push wrote.
  assert.deepEqual(said(env), ['hello', 'pull', 'hello', 'push', 'pull']);
  assert.ok(env.persisted >= 1);
  engine.close();
});

test('auth loss or a foreign principal pauses sync and changes no pulled data', async () => {
  const env = environment(), engine = await openAsA(env);
  await engine.commit('self/probe', card());
  await env.pass();
  for (let fallen = 0; fallen < 2; fallen++) {
    env.sockets.at(-1).falls();
    await env.pass(60_000);
  }
  const { confirmed } = (await env.device()).activeReplica;
  assert.equal(confirmed['self/probe']['["card","card0001"]'].f.title[0], 'secret');

  env.transport.account = 'B';
  env.page.show();
  await env.pass();
  const paused = (await env.device()).activeReplica;
  assert.equal(paused.meta.authPaused, true);
  assert.deepEqual(paused.confirmed, confirmed);

  env.transport.account = 'A';
  await signIn(engine, 'A');
  assert.equal((await env.device()).activeReplica.meta.authPaused, false);
  await env.pass();
  // The sockets that fell before the pause cost the next one nothing: it opens again after the first backoff.
  const sockets = env.sockets.length;
  env.sockets.at(-1).falls();
  await env.pass(CONSTANTS.BACKOFF_BASE_MS);
  assert.equal(env.sockets.length, sockets + 1);
  engine.close();
});

test('426 broadcasts an upgrade stop to every tab and still permits offline local commits', async () => {
  const env = environment(), a = await open(env), b = await openEngine(env.tab().options);
  await b.start();
  await a.commit('self/probe', card());
  env.transport.onEvery(() => ({ response: { status: 426 }, timing: {} }));
  await signIn(a, 'A');
  await env.pass();
  assert.equal(a.getSnapshot().upgradeRequired, true);
  assert.equal(b.getSnapshot().upgradeRequired, true);
  await b.commit('self/probe', card('card0002'));
  assert.equal((await env.device()).activeReplica.outbox.length, 2);
  a.close(); b.close();
});

// The server says A's account holds records of the probe, so a sign-in asks about the signed-out ones.
const holdingRecords = (env) => env.transport.on('hello', async (serve) => {
  const answer = await serve();
  answer.response.body.holdsRecords = { probe: true };
  return answer;
});

test('sign-in pins Add/Discard decisions and sign-out Keep isolates dormant accounts', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  env.transport.account = 'A';
  holdingRecords(env);
  let result = await signIn(engine, 'A');
  assert.equal(result.complete, false);
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');
  assert.equal(pushes(env).length, 0);

  const old = result.due[0].counted;
  await engine.commit('self/probe', card('card0002'));
  result = await signIn(engine, 'A', { decisions: { probe: 'add' }, counted: { probe: old } });
  assert.equal(result.complete, false);
  result = await signIn(engine, 'A', { decisions: { probe: 'add' }, counted: { probe: result.due[0].counted } });
  assert.equal(result.complete, true);

  await engine.finishSignOut({ choice: 'keep' });
  const device = await env.device();
  assert.equal(device.dormantOf('A').outbox.length, 2);
  assert.equal(device.activeReplica.meta.state, 'anon');
  assert.deepEqual(device.dormantOf('A').confirmed, {});
  engine.close();
});

for (const choice of ['keep', 'discard']) test(`a sign-out finished with ${choice} leaves no pulled row of the account on the device, and ${choice}s its unsent work`, async () => {
  const env = environment(), engine = await openAsA(env);
  cardElsewhere(env, 'card0001');
  env.page.show();
  await env.pass();
  env.connect(false);
  await engine.commit('self/probe', card('card0002'));
  const signedIn = { drawn: drawnIds(engine), atRest: (await env.rowsAtRest()).map(({ id }) => id) };

  const counted = (await entries(env)).map(({ localId }) => localId);
  assert.equal((await engine.finishSignOut({ choice, counted })).complete, true);
  await env.pass();

  const { replicas } = await env.device();
  const left = replicas.map(({ meta: { state }, confirmed, cursors, outbox }) => ({ state, confirmed, cursors, unsent: outbox.length }));
  const anon = { state: 'anon', confirmed: {}, cursors: {}, unsent: 0 }, dormant = { state: 'dormant', confirmed: {}, cursors: {}, unsent: 1 };
  assert.deepEqual({ signedIn, signedOut: { drawn: drawnIds(engine), atRest: await env.rowsAtRest() }, left }, {
    signedIn: { drawn: ['card0001', 'card0002'], atRest: ['card0001'] },
    signedOut: { drawn: [], atRest: [] },
    left: choice === 'keep' ? [anon, dormant] : [anon],
  });
  engine.close();
});

const deviceDraftWork = (product, rows) => product === 'probe' ? Object.keys(rows).filter((key) => key === 'rack' || key.startsWith('picture:')) : [];

const bindingChanges = {
  'a sign-in to a new replica': { before: async () => {}, change: (engine) => signIn(engine, 'A'), keepsReplica: false },
  'a sign-in that binds the anon replica in place': { before: (engine) => engine.commit('self/probe', card('card0009')),
    change: (engine) => signIn(engine, 'A'), keepsReplica: true },
  'a sign-out': { before: (engine) => signIn(engine, 'A'), change: (engine) => engine.finishSignOut({ choice: 'keep' }), keepsReplica: false },
};
for (const [name, { before, change, keepsReplica }] of Object.entries(bindingChanges)) test(`an act planned before ${name} throws ReplicaChanged, writes nothing, reports no failure and tells its commit not-writable, and one planned after it commits`, async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A';
  await before(engine);
  const planned = engine.getSnapshot();
  assert.equal((await change(engine)).complete, true);
  assert.deepEqual({ sameReplica: engine.getSnapshot().replica === planned.replica, sameBinding: engine.activeBinding() === planned.binding },
    { sameReplica: keepsReplica, sameBinding: false });

  const stored = (await env.device()).toJSON();
  const told = { events: env.events.length, failures: env.failures.length };
  let prepared = 0;
  await assert.rejects(engine.commitAct(() => { prepared++; return { request: { scopes: ['self/probe'], hold: false }, value: card() }; },
    (changes) => ({ changes }), { binding: planned.binding }), ReplicaChanged);
  assert.deepEqual({ prepared, device: (await env.device()).toJSON(), events: env.events.slice(told.events), failures: env.failures.slice(told.failures) },
    { prepared: 0, device: stored, events: [{ name: 'sync-commit', props: { outcome: 'not-writable' } }], failures: [] });

  const queued = (await entries(env)).map((entry) => entry.localId);
  const { outcome } = await engine.commitAct([{ scope: 'self/probe', changes: card() }], {}, { binding: engine.activeBinding() });
  assert.deepEqual((await entries(env)).map((entry) => entry.localId), [...queued, ...outcome.segments[0].localIds]);
  engine.close();
});

// `engine` holds the public tree open and follows it on the socket answered.
const followPublicTree = async (env, engine) => {
  await engine.subscribe('tree/b_00000001');
  await env.pass();
  const socket = env.sockets.at(-1);
  socket.opens();
  assert.equal(socket.sent.some(({ op, scopes }) => op === 'sub' && scopes.includes('tree/b_00000001')), true);
  return socket;
};

for (const [name, { before, change, keepsReplica }] of Object.entries(bindingChanges)) for (const ending of keepsReplica ? ['answered'] : ['answered', 'aborted'])
  test(`a pull ${ending} after ${name}, and the frame deferred behind it, apply nothing, pause nothing and count as no failure`, async () => {
    const env = environment(), engine = await open(env), tree = 'tree/b_00000001';
    servePublicTree(env);
    env.transport.account = 'A';
    await before(engine);
    env.transport.account = engine.getSnapshot().account;
    const socket = await followPublicTree(env, engine);

    const answered = ending === 'answered' ? env.transport.hold('pull', 1) : null;
    if (ending === 'aborted') env.transport.on('pull', () => null);
    env.page.show();
    await env.pass();
    const inFlight = await env.device();
    socket.says({ op: 'not-found', scope: tree, as: engine.getSnapshot().account });
    await env.pass();
    assert.deepEqual((await env.device()).toJSON(), inFlight.toJSON());

    const told = env.failures.length;
    env.transport.account = 'A';
    assert.equal((await change(engine)).complete, true);
    const stored = (await env.device()).toJSON();
    env.requests.length = 0;
    for (const endpoint of ['hello', 'pull']) env.transport.on(endpoint, () => null);
    answered?.release();
    await env.pass();
    assert.deepEqual({ device: (await env.device()).toJSON(), failures: env.failures.slice(told), pullsAgain: said(env).includes('pull') },
      { device: stored, failures: [], pullsAgain: true });
    engine.close();
  });

for (const [name, { before, change }] of Object.entries(bindingChanges)) test(`a frame that lands after ${name} applies nothing and pauses nothing`, async () => {
  const env = environment(), engine = await open(env), tree = 'tree/b_00000001';
  servePublicTree(env);
  env.transport.account = 'A';
  await before(engine);
  env.transport.account = engine.getSnapshot().account;
  const socket = await followPublicTree(env, engine);
  const { known } = (await env.device()).activeReplica;

  env.transport.account = 'A';
  const { activeReplica: standing } = await env.device();
  const moved = ({ activeReplica: { id, meta } }) => id !== standing.id || meta.account !== standing.meta.account;
  const { working: changing, committed } = await env.heldAt(moved, () => change(engine));
  socket.says({ op: 'not-found', scope: tree, as: engine.getSnapshot().account });
  for (const endpoint of ['hello', 'pull']) env.transport.on(endpoint, () => null);
  committed.release();
  assert.equal((await changing).complete, true);
  await env.pass();

  // The session's end after a sign-out would lift a pause again, so a pause that came and went counts too.
  const pauses = env.events.filter(({ name }) => name === 'sync-auth-paused');
  const { activeReplica } = await env.device();
  assert.deepEqual({ authPaused: activeReplica.meta.authPaused, pauses, known: activeReplica.known, failures: env.failures },
    { authPaused: false, pauses: [], known, failures: [] });
  engine.close();
});

test('a sign-in another tab completes in place stops the leader\'s socket, so a frame that socket carried lands nowhere', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servePublicTree(env);
  const leader = await open(env), tab = await openEngine(env.tab().options);
  await tab.start();
  await env.pass();
  const socket = await followPublicTree(env, leader);
  const deliver = socket.onmessage;
  await tab.commit('self/probe', card('card0009'));
  env.transport.account = 'B';
  assert.equal((await signIn(tab, 'B')).complete, true);
  await env.pass();
  assert.equal(leader.getSnapshot().state, 'bound');

  const { known } = (await env.device()).activeReplica;
  deliver({ data: JSON.stringify({ op: 'not-found', scope: tree, as: null }) });
  await env.pass();
  const { activeReplica } = await env.device();
  assert.deepEqual({ sameReplica: leader.getSnapshot().replica === tab.getSnapshot().replica, followedBy: env.sockets.at(-1) === socket ? 'the old socket' : 'another',
    oldSocket: socket.readyState, authPaused: activeReplica.meta.authPaused, known: activeReplica.known },
  { sameReplica: true, followedBy: 'another', oldSocket: 3, authPaused: false, known });
  tab.close(); leader.close();
});

test('an act planned before a re-identify of the active replica commits: the binding outlives the replica\'s id', async () => {
  const env = environment(), engine = await openAsA(env);
  const planned = engine.getSnapshot();
  // A server restored from an older copy answers under an epoch of its own, which re-identifies the replica.
  env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  env.page.show();
  await env.pass();
  assert.deepEqual({ sameReplica: engine.getSnapshot().replica === planned.replica, sameBinding: engine.activeBinding() === planned.binding },
    { sameReplica: false, sameBinding: true });

  const { outcome } = await engine.commitAct([{ scope: 'self/probe', changes: card() }], {}, { binding: planned.binding });
  assert.deepEqual((await entries(env)).map((entry) => entry.localId), outcome.segments[0].localIds);
  engine.close();
});

test('sign-in carries a device-only draft into an empty account and reopening retains it once', async () => {
  const env = environment();
  env.options.pendingDeviceWork = deviceDraftWork;
  const engine = await openEngine(env.options);
  const draft = { day: '2026-10-07', document: { body: 'anonymous writing', mood: null, energy: null, source: 'typed' } };
  await engine.commit('self/probe', [], { local: { rack: draft } });
  assert.deepEqual(await entries(env), []);
  env.transport.account = 'A';
  assert.deepEqual(await signIn(engine, 'A'), { complete: true, due: [] });
  const stored = await env.device();
  assert.deepEqual(stored.activeReplica.deviceRows('probe'), { rack: draft });
  assert.equal(stored.replicas.filter((replica) => replica.device.probe?.rack).length, 1);
  engine.close();

  const reopened = await openEngine(env.options);
  assert.deepEqual(reopened.readDeviceRows('probe'), { rack: draft });
  reopened.close();
});

test('sign-in lets the product retain both device-only drafts when a dormant account owns the same key', async () => {
  const env = environment();
  const calls = [];
  Object.assign(env.options, { pendingDeviceWork: deviceDraftWork,
    adoptDeviceRows: (product, incoming, kept) => {
      calls.push({ product, incoming: structuredClone(incoming), kept: structuredClone(kept) });
      return { ...incoming, ...kept, 'picture:incoming': incoming.rack };
    } });
  const engine = await openEngine(env.options);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const own = { day: '2026-10-07', document: { body: 'account writing', mood: 0, energy: null, source: 'typed' } };
  const incoming = { day: '2026-10-07', document: { body: 'anonymous writing', mood: null, energy: 0, source: 'typed' } };
  await engine.commit('self/probe', [], { local: { rack: own } });
  await engine.finishSignOut({ choice: 'keep' });
  await engine.commit('self/probe', [], { local: { rack: incoming } });
  assert.deepEqual(await entries(env), []);
  const before = (await env.device()).toJSON();

  await engine.hearSession({ id: 'ses_second', account: 'A', pushedReplica: null });
  const { holdsRecords } = await engine.askSignIn('ses_second');
  let aborted = 0;
  env.storage.on('commit', () => { aborted += 1; throw new Error('storage blocked'); });
  await assert.rejects(engine.signIn('ses_second', { holdsRecords }), (error) => error instanceof CommitError && error.kind === 'store');
  assert.equal(aborted, 1);
  const retained = (await env.device()).toJSON();
  assert.deepEqual({ active: retained.active, replicas: retained.replicas }, { active: before.active, replicas: before.replicas });

  env.storage.on('commit', null);
  calls.length = 0;
  assert.deepEqual(await signIn(engine, 'A'), { complete: true, due: [] });
  assert.deepEqual(calls, [{ product: 'probe', incoming: { rack: incoming }, kept: { rack: own } }]);
  const stored = await env.device();
  assert.deepEqual(stored.activeReplica.deviceRows('probe'), { rack: own, 'picture:incoming': incoming });
  assert.equal(stored.replicas.length, 1);
  engine.close();

  const reopened = await openEngine(env.options);
  assert.deepEqual(reopened.readDeviceRows('probe'), { rack: own, 'picture:incoming': incoming });
  reopened.close();
});

test('sign-in refuses a differing pending draft collision without its product merge hook', async () => {
  const env = environment();
  env.options.pendingDeviceWork = deviceDraftWork;
  const engine = await openEngine(env.options);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', [], { local: { rack: { body: 'account writing' } } });
  await engine.finishSignOut({ choice: 'keep' });
  await engine.commit('self/probe', [], { local: { rack: { body: 'anonymous writing' } } });
  const before = (await env.device()).toJSON();
  await assert.rejects(signIn(engine, 'A'), /device-work-adoption-conflict/);
  const after = await env.device();
  assert.deepEqual({ active: after.toJSON().active, replicas: after.toJSON().replicas }, { active: before.active, replicas: before.replicas });
  assert.equal(after.activeReplica.meta.state, 'anon');
  engine.close();
});

for (const choice of ['add', 'discard']) test(`sign-in byte-pins a device-only draft and asks again before a stale ${choice}`, async () => {
  const env = environment();
  env.options.pendingDeviceWork = deviceDraftWork;
  const engine = await openEngine(env.options);
  const draft = { body: 'first draft' }, changed = { body: 'newer draft' };
  await engine.commit('self/probe', [], { local: { rack: draft } });
  env.transport.account = 'A';
  holdingRecords(env);
  const expected = (value) => ({ complete: false, due: [{ kind: 'signed-out', product: 'probe', count: {},
    counted: [`device:probe:rack:${hashText(jcs(value))}`], pending: 1 }] });
  const question = await signIn(engine, 'A');
  assert.deepEqual(question, expected(draft));
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');
  assert.equal(said(env).includes('push'), false);

  await engine.commit('self/probe', [], { local: { rack: changed } });
  const stale = await signIn(engine, 'A', { decisions: { probe: choice }, counted: { probe: question.due[0].counted } });
  assert.deepEqual(stale, expected(changed));
  assert.deepEqual(engine.readDeviceRows('probe'), { rack: changed });

  const completed = await signIn(engine, 'A', { decisions: { probe: choice }, counted: { probe: stale.due[0].counted } });
  assert.deepEqual(completed, { complete: true, due: stale.due });
  assert.deepEqual(engine.readDeviceRows('probe'), choice === 'add' ? { rack: changed } : {});
  assert.equal((await env.device()).replicas.some((replica) => replica.meta.state === 'anon' && replica.device.probe?.rack), false);
  engine.close();
});

// engine.md §7.4: the leave's push fits KEEPALIVE_BYTES, so its answer may carry one result while the server holds three.
test('a leave\'s push that carries one of three landed writes acknowledges that one alone, so the others survive another lost answer', async () => {
  const env = environment();
  let engine = await openAsA(env);
  for (const id of ['card0001', 'card0002', 'card0003']) await engine.commit('self/probe', card(id));
  const { replica } = engine.getSnapshot();
  const [first] = await entries(env);
  engine.close();

  env.options.limits = { KEEPALIVE_BYTES: bodyBytes({ replica, account: 'A', ackThrough: 0, intents: [{ ...first.intent, n: 1 }] }) };
  // A backoff longer than the leave's debounce, so the leave pushes between two rounds of the sender.
  env.options.draw = (bound) => bound;
  let answersArrive = false;
  env.transport.on('pull', () => null);
  env.transport.on('push', async (serve) => {
    const answer = await serve();
    if (!answersArrive) throw new Error('lost reply');
    return answer;
  });
  engine = await openEngine(env.options);
  await engine.start();
  await env.pass();

  answersArrive = true;
  env.page.hide();
  await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);

  answersArrive = false;
  await env.pass(CONSTANTS.BACKOFF_BASE_MS - CONSTANTS.LEAVE_DEBOUNCE_MS);
  answersArrive = true;
  await env.pass(CONSTANTS.BACKOFF_BASE_MS);

  const sent = pushes(env).map(({ ackThrough, intents }) => ({ ackThrough, intents: intents.map(({ n }) => n) }));
  const { activeReplica } = await env.device();
  assert.deepEqual({ pushes: sent, replica: engine.getSnapshot().replica === replica, states: await states(env), ackThrough: activeReplica.meta.ackThrough }, {
    pushes: [{ ackThrough: 0, intents: [1, 2, 3] }, { ackThrough: 0, intents: [1] }, { ackThrough: 1, intents: [2, 3] }, { ackThrough: 1, intents: [2, 3] }],
    replica: true, states: ['acked', 'acked', 'acked'], ackThrough: 3,
  });
  engine.close();
});

test('a leave during the server\'s wait pushes nothing, and what it released goes up once the wait is over', async () => {
  const env = environment(), engine = await openAsA(env), wait = 60_000;
  env.transport.on('push', () => ({ response: { status: 503, body: { error: 'unavailable', retryAfterMs: wait } }, timing: {} }));
  await engine.commit('self/probe', card('card0001'));
  await env.pass();
  env.transport.on('push', null);

  await engine.commit('self/probe', card('card0002'), { hold: true });
  env.page.hide();
  await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS);
  const leaving = { states: await states(env), pushes: pushes(env).length };
  await env.pass(wait - CONSTANTS.LEAVE_DEBOUNCE_MS - 1);
  const waited = pushes(env).length;
  await env.pass(1);
  assert.deepEqual({ leaving, waited, after: pushes(env).length }, { leaving: { states: ['sent', 'ready'], pushes: 1 }, waited: 1, after: 2 });
  engine.close();
});

test('process death between push result transactions keeps ackThrough unmoved and resend recovers', async () => {
  const env = environment();
  let engine = await openAsA(env);
  await engine.commit('self/probe', card('card0001'));
  await engine.commit('self/probe', card('card0002'));
  const { committed } = await env.heldAt(({ activeReplica }) => activeReplica.outbox.some(({ state }) => state === 'acked'));
  engine.close();
  committed.release();

  const died = (await env.device()).activeReplica;
  assert.equal(died.meta.ackThrough, 0);
  assert.deepEqual(died.entries().map((entry) => entry.state), ['acked', 'sent']);

  engine = await openEngine(env.options);
  await engine.start();
  await env.pass();
  const recovered = (await env.device()).activeReplica;
  assert.deepEqual(recovered.outbox, []);
  assert.equal(recovered.meta.ackThrough, 2);
  engine.close();
});

test('process death between IndexedDB page chunks leaves the cursor unmoved and reboots into staging', async () => {
  const env = environment();
  let engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const rows = Array.from({ length: 130 }, (_, index) => ({ t: 'day', id: `2026-01-${String(index).padStart(2, '0')}`,
    seq: 1, rc: 1, ru: 1, life: ['alive', '1:0:srv'], f: { score: [1, '1:0:srv'] } }));
  const page = { scope: 'self/probe', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }),
    more: false, seq: 1, digest: scopeDigest(rows) };
  env.transport.on('pull', async (serve) => {
    const answer = await serve();
    answer.response.body.pages = [page];
    return answer;
  });
  const { committed } = await env.heldAt(({ activeReplica }) => activeReplica.confirmedRows('self/probe').length > 0);
  engine.close();
  committed.release();

  const died = (await env.device()).activeReplica;
  assert.equal(died.cursorOf('self/probe').cursor, null);
  assert.equal(died.confirmedRows('self/probe').length, 64);

  engine = await openEngine(env.options);
  await engine.start();
  await env.pass();
  const pulled = (await env.device()).activeReplica;
  assert.equal(pulled.confirmedRows('self/probe').length, 130);
  assert.equal(pulled.cursorOf('self/probe').digest, page.digest);
  assert.equal(pulled.cursorOf('self/probe').booted, true);
  engine.close();
});

test('a scope longer than one page is pulled page after page to its end, on one asking', async () => {
  const env = environment(), engine = await openAsA(env);
  const ids = Array.from({ length: 12 }, (_, index) => `card00${10 + index}`);
  for (const id of ids) cardElsewhere(env, id);
  env.transport.limits = { ...CONSTANTS, PULL_PAGE_BYTES: 600 };
  env.page.show();
  await env.pass();
  const paged = said(env).filter((endpoint) => endpoint === 'pull').length > 1;
  assert.deepEqual({ paged, drawn: drawnIds(engine), mismatches: mismatches(env) }, { paged: true, drawn: ids, mismatches: 0 });
  engine.close();
});

test('a page asked for before its tree was closed and opened again stores nothing: the tree is pulled whole', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servePublicTree(env);
  const engine = await open(env);
  await engine.subscribe(tree);
  await env.pass();
  env.requests.length = 0;

  const onItsWay = env.transport.hold('pull', 1);
  env.page.show();
  await env.pass();
  assert.equal(onItsWay.waiting, 1);
  await engine.unsubscribe(tree);
  await engine.subscribe(tree);
  onItsWay.release();
  await env.pass();

  const asked = env.requests.filter(({ endpoint }) => endpoint === 'pull').map(({ request }) => (request.scopes[0].cursor === null ? 'whole' : 'since'));
  assert.deepEqual({ asked, drawn: drawnIds(engine, tree), mismatches: mismatches(env) }, { asked: ['since', 'whole'], drawn: ['meta'], mismatches: 0 });
  engine.close();
});

test('a frame next in turn is drawn with no pull; one past a frame the tab missed draws nothing, and the pull it asks for brings both', async () => {
  const env = environment(), engine = await openAsA(env), socket = env.sockets.at(-1);
  cardElsewhere(env, 'card0001');
  socket.opens();
  env.page.show();
  await env.pass();
  env.requests.length = 0;

  socket.says(cardElsewhere(env, 'card0002'));
  await env.pass();
  const next = { drawn: drawnIds(engine), asked: said(env) };

  cardElsewhere(env, 'card0003');
  const onItsWay = env.transport.hold('pull', 1);
  socket.says(cardElsewhere(env, 'card0004'));
  await env.pass();
  const past = { drawn: drawnIds(engine), asked: said(env) };
  onItsWay.release();
  await env.pass();

  assert.deepEqual({ next, past, pulled: drawnIds(engine), mismatches: mismatches(env) }, {
    next: { drawn: ['card0001', 'card0002'], asked: [] },
    past: { drawn: ['card0001', 'card0002'], asked: ['pull'] },
    pulled: ['card0001', 'card0002', 'card0003', 'card0004'], mismatches: 0,
  });
  engine.close();
});

// The server tells the tab of a change and leaves its row out, in a pull's answer or in a frame.
const rowLeftOut = {
  page: (env) => {
    env.transport.on('pull', async (serve) => {
      env.transport.on('pull', null);
      const answer = await serve();
      answer.response.body.pages[0].rows = [];
      return answer;
    });
    env.page.show();
  },
  frame: (env, frame) => env.sockets.at(-1).says({ ...frame, rows: [] }),
};

for (const [way, tell] of Object.entries(rowLeftOut)) test(`a ${way} that leaves a row out is known by its digest and told once, and the next pull brings the scope whole`, async () => {
  const env = environment(), engine = await openAsA(env);
  cardElsewhere(env, 'card0001');
  env.sockets.at(-1).opens();
  env.page.show();
  await env.pass();

  tell(env, cardElsewhere(env, 'card0002'));
  await env.pass();
  const known = { drawn: drawnIds(engine), mismatches: mismatches(env) };
  env.page.show();
  await env.pass();
  assert.deepEqual({ known, pulled: { drawn: drawnIds(engine), mismatches: mismatches(env) } },
    { known: { drawn: ['card0001'], mismatches: 1 }, pulled: { drawn: ['card0001', 'card0002'], mismatches: 1 } });
  engine.close();
});

test('server retry floors and clock-skew backoff survive kicks; sender resends ambiguous work', async () => {
  const env = environment(), engine = await openAsA(env);
  env.transport.on('pull', () => null);
  await engine.commit('self/probe', card());
  env.transport.on('push', () => ({ response: { status: 503, body: { retryAfterMs: 5000 } }, timing: {} }));
  await env.pass();
  assert.deepEqual(await states(env), ['sent']);
  const asked = env.requests.length;
  env.page.show();
  await env.pass();
  assert.equal(env.requests.length, asked);

  env.transport.on('push', () => {
    const now = { wall: env.timers.time, mono: env.timers.time, boot: 'test' };
    return { timing: { send: now, recv: now }, response: { status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: now.wall, lastN: 0,
      results: [{ n: 1, s: 'refused', code: 'clock-skew' }] } } };
  });
  await env.pass(5000);
  assert.deepEqual([pushes(env).length, await states(env)], [2, ['ready']]);
  const skewed = env.requests.length;
  env.page.show();
  await env.pass();
  assert.equal(env.requests.length, skewed);

  env.transport.on('push', null);
  await env.pass(CONSTANTS.BACKOFF_BASE_MS);
  assert.deepEqual([pushes(env).length, await states(env)], [3, ['acked']]);
  engine.close();
});

test('active-replica changes are delivered once to each tab after durable storage changes', async () => {
  const env = environment(), a = await open(env), b = await openEngine(env.tab().options);
  await b.start();
  const eventsA = [], eventsB = [];
  a.onEvent((event) => eventsA.push(event)); b.onEvent((event) => eventsB.push(event));
  const previous = a.getSnapshot().replica;
  env.transport.account = 'A';
  await signIn(a, 'A');
  await env.pass();
  const expected = { event: 'activeReplicaChanged', previous, replica: a.getSnapshot().replica };
  assert.deepEqual(eventsA, [expected]); assert.deepEqual(eventsB, [expected]);
  assert.equal(b.getSnapshot().replica, expected.replica);
  assert.equal((await env.device()).activeReplica.id, expected.replica);
  a.close(); b.close();
});

test('a sign-in whose hello is delayed binds nothing once another account\'s session follows it', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  const late = env.transport.hold('hello', 1);
  env.transport.account = 'A';
  const first = signIn(engine, 'A');
  await until(() => late.waiting === 1);
  env.transport.account = 'B';
  assert.equal((await signIn(engine, 'B')).complete, true);

  late.release();
  assert.deepEqual(await first, { complete: false, superseded: true });
  assert.equal((await env.device()).activeReplica.meta.account, 'B');
  engine.close();
});

test('a delayed push result for an old wire replica cannot acknowledge a renumbered entry', async () => {
  const env = environment(), engine = await openAsA(env), other = env.tab({ newActor: () => 'r_bbbbbbbbbbbb' });
  const next = await openEngine(other.options);
  await next.start();
  await env.pass();
  await engine.commit('self/probe', card());
  const late = env.transport.hold('push', 1);
  await env.pass();
  const [old] = pushes(env);

  // The first tab loses the lead with its push on the way, and the server is restored from an older copy, so the tab that
  // leads now numbers the entry again for another wire replica and pushes it.
  env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  env.transport.on('push', () => null);
  env.page.hide();
  await env.pass();
  const [, renumbered] = pushes(env);
  assert.deepEqual([engine.leader, next.leader, renumbered.replica === old.replica, old.intents[0].n, renumbered.intents[0].n], [false, true, false, 1, 1]);
  const before = (await env.device()).toJSON();

  late.release();
  await env.pass();
  assert.deepEqual((await env.device()).toJSON(), before);
  assert.deepEqual(await states(env), ['sent']);
  next.close();
  engine.close();
});

for (const first of ['gap', 'success']) test(`a restore learned from ${first} durably replays an acknowledged create before its offline delete`, async () => {
  const env = environment();
  let results = 0, previous;
  env.options.onPushResult = () => results++;
  let engine = await openAsA(env);
  env.transport.on('pull', () => null);
  await engine.commit('self/probe', card());
  await env.pass();
  assert.deepEqual(await states(env), ['acked']);

  await engine.commit('self/probe', [{ op: 'delete', t: 'card', id: 'card0001' }]);
  const restored = (serve) => {
    env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
    env.transport.on('hello', () => null);
    previous = engine.getSnapshot().replica;
    results = 0;
    return serve();
  };
  // A gap answered in the same epoch re-identifies the replica, so the restored server takes the next push for a new one's.
  const gapInEpoch = async (serve) => {
    env.transport.on('push', restored);
    const answer = await serve();
    answer.response = { status: 409, body: { as: 'A', epoch: 'ep-1', serverTime: env.timers.time, error: 'gap' } };
    return answer;
  };
  env.transport.on('push', first === 'success' ? gapInEpoch : restored);
  await env.pass();
  const learned = (await env.device()).activeReplica;
  assert.equal(results, 0, 'results wait for earlier acknowledgements to replay');
  assert.notEqual(learned.id, previous);
  assert.equal(learned.meta.serverEpoch, 'ep-2');
  assert.deepEqual(learned.entries().map(({ state, commitOrder }) => [state, commitOrder]), [['ready', 1], ['ready', 2]]);
  engine.close();

  env.transport.onEvery(null);
  engine = await openEngine(env.options);
  await engine.start();
  await env.pass();
  assert.deepEqual(pushes(env).at(-1).intents.map(({ d }) => d[0].life[0]), ['alive', 'dead']);
  const { activeReplica } = await env.device();
  assert.deepEqual(activeReplica.entries(), []);
  assert.deepEqual(activeReplica.notices, []);
  assert.deepEqual(activeReplica.confirmedRows('self/probe'), []);
  assert.deepEqual(engine.observe('self/probe').getSnapshot().drawn, []);
  assert.deepEqual(env.failures, []);
  engine.close();
});

test('a malformed authenticated gap backs off as a transport failure without altering persisted work', async () => {
  const env = environment(), engine = await openAsA(env);
  env.transport.on('pull', () => null);
  await engine.commit('self/probe', card());
  await env.pass();
  await engine.commit('self/probe', [{ op: 'delete', t: 'card', id: 'card0001' }]);
  let before;
  env.transport.on('push', async () => {
    before = (await env.device()).toJSON();
    return { response: { status: 409, body: { as: 'A', serverTime: 1000, error: 'gap' } }, timing: {} };
  });
  await env.pass();
  assert.deepEqual((await env.device()).toJSON(), before);
  assert.deepEqual(await states(env), ['acked', 'sent']);
  assert.deepEqual(env.failures, ['transport']);
  assert.equal(pushes(env).length, 2);

  await env.pass(CONSTANTS.BACKOFF_BASE_MS);
  assert.equal(pushes(env).length, 3);
  engine.close();
});

test('a join renames the id it mapped in the product\'s device rows and in the rows an act journals, through the product\'s hook, and nowhere it is not named', async () => {
  const env = environment();
  env.options.rewriteDeviceValue = (product, key, value, type, from, to) => (product === 'probe' && type === 'run' && value?.run === from ? { ...value, run: to } : value);
  const engine = await openAsA(env);
  env.transport.on('pull', () => null);
  const start = (id) => ({ cmd: { name: 'probe.start', args: { id, startedAt: env.timers.time, join: true } },
    predict: [{ op: 'create', t: 'run', id, f: { startedAt: env.timers.time } }] });
  await engine.commit('self/probe', card(), start('run00001'));
  await env.pass();
  await engine.commitAct([
    { scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }], opts: { local: { rack: { run: 'run00002' }, 'picture:other0001': { run: 'run00009' } } } },
    { scope: 'self/probe', changes: [], opts: start('run00002') },
  ], { undo: { version: 1, local: ['rack'], segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore',
    targets: [{ target: { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } } }] }] }] } });
  await env.pass();

  const replica = (await env.device()).activeReplica;
  assert.deepEqual(replica.entries().find((entry) => entry.intent.cmd?.args.id === 'run00002').writeTargets,
    [{ t: 'run', from: 'run00002', id: 'run00001', born: replica.entries()[0].writeTargets[0].born }], 'the server joined the second start to the first run');
  assert.deepEqual({ rows: replica.deviceRows('probe'), journaled: replica.journal.flatMap((act) => act.local ?? []) }, {
    rows: { rack: { run: 'run00001' }, 'picture:other0001': { run: 'run00009' } },
    journaled: [{ product: 'probe', key: 'rack', before: null, written: { run: 'run00001' } }],
  });
  engine.close();
});

test('a join moves the rows keyed by the id it mapped, and the rows an act journals, to the key the product\'s hook answers', async () => {
  const env = environment();
  env.options.renameDeviceKey = (product, key, type, from, to) => {
    if (product !== 'probe' || type !== 'run') return key;
    if (key === `picture:${from}`) return `picture:${to}`;
    return key === `picture:${from}-copy` ? null : key;
  };
  const engine = await openAsA(env);
  env.transport.on('pull', () => null);
  const start = (id) => ({ cmd: { name: 'probe.start', args: { id, startedAt: env.timers.time, join: true } },
    predict: [{ op: 'create', t: 'run', id, f: { startedAt: env.timers.time } }] });
  await engine.commit('self/probe', card(), start('run00001'));
  await env.pass();
  await engine.commitAct([
    { scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }],
      opts: { local: { 'picture:run00002': { lap: 2 }, 'picture:run00002-copy': { lap: 2 }, 'picture:other0001': { lap: 9 } } } },
    { scope: 'self/probe', changes: [], opts: start('run00002') },
  ], { undo: { version: 1, local: ['picture:run00002', 'picture:run00002-copy'], segments: [{ index: 0, recipes: [{ kind: 'fields',
    restoreCommand: 'probe.restore', targets: [{ target: { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } } }] }] }] } });
  await env.pass();

  const replica = (await env.device()).activeReplica;
  assert.equal(replica.entries().find((entry) => entry.intent.cmd?.args.id === 'run00002').writeTargets[0].id, 'run00001',
    'the server joined the second start to the first run');
  assert.deepEqual({ rows: replica.deviceRows('probe'), journaled: replica.journal.flatMap((act) => act.local ?? []) }, {
    rows: { 'picture:run00001': { lap: 2 }, 'picture:other0001': { lap: 9 } },
    journaled: [{ product: 'probe', key: 'picture:run00001', before: null, written: { lap: 2 } }],
  });
  assert.deepEqual(engine.readDeviceRows('probe'), replica.deviceRows('probe'));
  engine.close();
});

test('a join merges a row moved onto a key a row holds through the product\'s merge hook, keeps the row there without one, and reports a key the product declares no row for as the hook\'s failure', async () => {
  const run = async (hooks) => {
    const env = environment();
    Object.assign(env.options, hooks);
    const engine = await openAsA(env);
    env.transport.on('pull', () => null);
    const start = (id, local) => ({ cmd: { name: 'probe.start', args: { id, startedAt: env.timers.time, join: true } },
      predict: [{ op: 'create', t: 'run', id, f: { startedAt: env.timers.time } }], local });
    await engine.commit('self/probe', card(), start('run00001', { 'picture:run00001': { lap: 1 } }));
    await env.pass();
    await engine.commit('self/probe', [], start('run00002', { 'picture:run00002': { lap: 2 } }));
    await env.pass();
    engine.close();
    return { replica: (await env.device()).activeReplica, failures: env.failures };
  };
  const follow = (product, key, type, from, to) => (key === `picture:${from}` ? `picture:${to}` : key);
  const kept = await run({ renameDeviceKey: follow });
  assert.deepEqual(kept.replica.deviceRows('probe'), { 'picture:run00001': { lap: 1 } });

  const merged = await run({ renameDeviceKey: follow, mergeDeviceRow: (product, key, held, moved) => ({ laps: [held.lap, moved.lap] }) });
  assert.deepEqual(merged.replica.deviceRows('probe'), { 'picture:run00001': { laps: [1, 2] } });

  const undeclared = await run({ renameDeviceKey: (product, key, type, from) => (key === `picture:${from}` ? `nowhere:${from}` : key) });
  const second = undeclared.replica.entries().find((entry) => entry.intent.cmd?.args.id === 'run00002');
  assert.deepEqual({ state: second.state, rows: undeclared.replica.deviceRows('probe'), failures: undeclared.failures },
    { state: 'sent', rows: { 'picture:run00001': { lap: 1 }, 'picture:run00002': { lap: 2 } }, failures: ['hook'] });
});

test('changed-epoch successes and product receipts commit together, survive reload, and discard only untrusted refusals', async () => {
  const env = environment();
  let broken = true;
  env.options.onPushResult = (answer) => {
    answer.editDeviceRows('probe', (rows) => {
      rows[`receipt${answer.result.n}`] = { state: answer.result.s, epoch: answer.epoch, command: answer.command };
    });
    if (broken && answer.result.n === 3) throw new Error('recovery transaction failed');
  };
  let engine = await openAsA(env);
  env.transport.on('pull', () => null);
  for (const id of ['card0001', 'card0002', 'card0003']) await engine.commit('self/probe', card(id));
  const timing = { send: { wall: 1000, mono: 1000, boot: 'test' }, recv: { wall: 1000, mono: 1000, boot: 'test' } };
  let before;
  env.transport.on('push', async () => {
    before = (await env.device()).activeReplica.toJSON();
    env.transport.on('hello', () => null);
    return { timing, response: { status: 200, body: { as: 'A', epoch: 'ep-2', serverTime: 1000, lastN: 3, results: [
      { n: 1, s: 'ok', seq: 1 }, { n: 2, s: 'refused', code: 'unknown-record' }, { n: 3, s: 'ok', seq: 2 },
    ] } } };
  });
  await env.pass();
  const rolledBack = (await env.device()).activeReplica.toJSON();
  assert.deepEqual(rolledBack.outbox, before.outbox, 'no success escapes the aborted recovery');
  assert.deepEqual(rolledBack.device, before.device, 'no product receipt escapes the aborted recovery');
  assert.equal(rolledBack.meta.replica, before.meta.replica);
  assert.equal(rolledBack.meta.serverEpoch, 'ep-1');
  assert.deepEqual(env.failures, ['hook'], 'the receipt callback’s own throw is reported as the product\'s');
  engine.close();

  broken = false;
  env.transport.on('hello', null);
  engine = await openEngine(env.options);
  await engine.start();
  await env.pass();
  const recovered = await env.device();
  assert.deepEqual(recovered.activeReplica.entries().map(({ state, resultEpoch }) => [state, resultEpoch]),
    [['acked', 'ep-2'], ['ready', undefined], ['acked', 'ep-2']]);
  assert.deepEqual(recovered.activeReplica.deviceRows('probe'), {
    receipt1: { state: 'ok', epoch: 'ep-2', command: null }, receipt3: { state: 'ok', epoch: 'ep-2', command: null },
  });
  assert.equal(recovered.activeReplica.meta.ackThrough, 0);
  assert.equal(recovered.activeReplica.meta.nextN, 1);
  assert.deepEqual(recovered.activeReplica.notices, []);
  assert.deepEqual(env.events.filter(({ name }) => name === 'sync-refused'), []);
  engine.close();

  engine = await openEngine(env.options);
  assert.deepEqual((await env.device()).toJSON(), recovered.toJSON());
  assert.deepEqual(engine.readDeviceRows('probe'), recovered.activeReplica.deviceRows('probe'));
  assert.deepEqual(env.failures, ['hook']);
  engine.close();
});

test('a pull adopting the first epoch between push transactions cannot leave an acknowledgement in another epoch', async () => {
  const env = environment();
  let results = 0;
  env.options.onPushResult = () => results++;
  const engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', card());
  // The server is restored from an older copy: the pull on its way is answered under the new epoch, the push under the old.
  const restored = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  env.transport.on('pull', async (serve) => {
    const old = env.state;
    env.state = restored;
    const answer = await serve();
    env.state = old;
    return answer;
  });
  const pulled = env.transport.hold('pull', 1), pushed = env.transport.hold('push', 1);
  await env.pass();
  const { meta } = (await env.device()).activeReplica;
  assert.deepEqual([meta.serverEpoch, pulled.waiting, pushed.waiting], [null, 1, 1]);
  for (const endpoint of ['hello', 'pull']) env.transport.on(endpoint, () => null);

  const samples = meta.offsetSamples.length;
  const { committed } = await env.heldAt(({ activeReplica }) => activeReplica.meta.offsetSamples.length > samples, () => pushed.release());
  pulled.release();
  await env.pass();
  assert.equal((await env.device()).activeReplica.meta.serverEpoch, 'ep-2');
  committed.release();
  await env.pass();

  const mixed = (await env.device()).activeReplica;
  assert.equal(results, 1);
  assert.deepEqual(mixed.entries().map(({ state, resultEpoch }) => [state, resultEpoch]), [['acked', 'ep-1']]);
  assert.equal(mixed.meta.ackThrough, 0);
  assert.notEqual(mixed.id, pushes(env)[0].replica);

  env.state = restored;
  env.transport.on('pull', null);
  env.connect(false);
  await env.pass();
  env.connect(true);
  await env.pass();
  assert.deepEqual(await states(env), ['ready']);
  engine.close();
});

// The server holds A's board, and its tree, which anyone may read: its `meta` and the rows a test adds to it.
const serveBoard = (env, tags = []) => {
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 }), ...tags] },
  }));
};

test('anonymous replicas reject authenticated scope answers without caching existence or rows', async () => {
  const env = environment(), engine = await open(env);
  env.transport.on('pull', (serve) => {
    env.transport.account = 'A';
    return serve();
  });
  await engine.subscribe('tree/b_00000001');
  await env.pass();
  const { activeReplica } = await env.device();
  assert.equal(activeReplica.meta.authPaused, true);
  assert.deepEqual(activeReplica.known, {});
  assert.deepEqual(activeReplica.confirmedRows('tree/b_00000001'), []);
  engine.close();
});

test('an anon replica answered as an account stays paused through the sign-in, and the sign-out that ends it pulls its open tree, after a reload too', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  serveBoard(env, [row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 2 })]);
  const reading = async (engine) => {
    const { activeReplica } = await env.device();
    return { state: activeReplica.meta.state, authPaused: activeReplica.meta.authPaused,
      firstPullComplete: engine.readMetadata(tree).firstPullComplete, rows: activeReplica.confirmedRows(tree).map(({ id }) => id) };
  };
  let engine = await open(env);
  env.transport.on('pull', (serve) => {
    env.transport.account = 'A';
    return serve();
  });
  await engine.subscribe(tree);
  await env.pass();
  assert.deepEqual(await reading(engine), { state: 'anon', authPaused: true, firstPullComplete: false, rows: [] });

  assert.equal((await signIn(engine, 'A')).complete, true);
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  env.transport.account = null;
  engine.close();

  env.transport.on('pull', null);
  engine = await open(env);
  await engine.subscribe(tree);
  await env.pass();
  assert.deepEqual(await reading(engine), { state: 'anon', authPaused: false, firstPullComplete: true, rows: ['meta', 'oak'] });
  engine.close();
});

test('an anon replica a live frame served as an account paused resumes once the session a Cancel owes has ended, and pauses again where another account\'s session serves it', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  serveBoard(env);
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); };
  const engine = await open(env);
  await engine.commit('self/probe', card());
  await engine.subscribe(tree);
  await env.pass();
  env.sockets.at(-1).opens();
  // Whether the tab asks the server anything, as a page shown again would.
  const reading = async () => {
    env.requests.length = 0;
    env.page.show();
    await env.pass();
    return { authPaused: engine.getSnapshot().authPaused, asks: said(env).length > 0 };
  };
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, false);
  env.transport.account = null;
  const session = engine.knownSession();

  env.sockets.at(-1).says({ op: 'change', scope: tree, as: 'A' });
  await env.pass();
  const served = await reading();
  await engine.cancelSignIn(session);
  await engine.endOwedSession();
  const resumed = await reading();
  env.sockets.at(-1).opens();
  env.sockets.at(-1).says({ op: 'change', scope: tree, as: 'B' });
  await env.pass();
  const servedAgain = await reading();

  assert.deepEqual({ ended: ended.map((id) => id === session), served, resumed, servedAgain, state: (await env.device()).meta.session.state },
    { ended: [true], served: { authPaused: true, asks: false }, resumed: { authPaused: false, asks: true }, servedAgain: { authPaused: true, asks: false }, state: 'ended' });
  engine.close();
});

test('a Cancel owes the session its end in one write, leaving the anon replica active with its work, and the end is sent by the session\'s id; a store already bound changes nothing', async () => {
  const env = environment();
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); };
  const engine = await open(env);
  await engine.commit('self/probe', card());
  const before = (await env.device()).activeReplica;
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });

  env.storage.transactions.length = 0;
  assert.equal(await engine.cancelSignIn('ses_first'), true);
  const writes = env.storage.transactions.filter((mode) => mode === 'readwrite').length;
  const owed = await env.device();
  assert.deepEqual({ writes, session: owed.meta.session, ended, replica: engine.getSnapshot().replica, state: owed.activeReplica.meta.state, entries: owed.activeReplica.entries() },
    { writes: 1, session: { id: 'ses_first', account: 'A', pushedReplica: null, state: 'owed' }, ended: [], replica: before.id, state: 'anon', entries: before.entries() });

  await engine.endOwedSession();
  assert.deepEqual({ ended, state: (await env.device()).meta.session.state, again: await engine.cancelSignIn('ses_first') }, { ended: ['ses_first'], state: 'ended', again: false });

  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  const bound = await env.device();
  assert.equal(await engine.cancelSignIn(bound.meta.session.id), false);
  const after = await env.device();
  assert.deepEqual({ meta: after.meta, state: after.activeReplica.meta.state }, { meta: bound.meta, state: 'bound' });
  engine.close();
});

test('a read made before a Cancel brings the session back in no tab, after a reload neither, and binds nothing; the next session does', async () => {
  const env = environment();
  env.transport.account = 'A';
  const engine = await open(env);
  const other = await openEngine(env.tab({ newActor: () => 'r_bbbbbbbbbbbb' }).options);
  const read = { id: 'ses_first', account: 'A', pushedReplica: null };
  await engine.hearSession(read);
  await other.refresh();
  const asked = await other.askSignIn('ses_first');
  await engine.cancelSignIn('ses_first');
  await engine.endOwedSession();

  await other.hearSession(read);
  const late = await other.signIn('ses_first', asked);
  other.close();
  engine.close();
  const reloaded = await open(env);
  await reloaded.hearSession(read);
  const reloadedLate = await reloaded.signIn('ses_first', asked);
  const device = await env.device();
  const stands = { state: device.activeReplica.meta.state, session: device.meta.session.state };
  const next = await signIn(reloaded, 'A');

  assert.deepEqual({ late, reloadedLate, stands, next }, { late: { complete: false, superseded: true }, reloadedLate: { complete: false, superseded: true },
    stands: { state: 'anon', session: 'ended' }, next: { complete: true, due: [] } });
  reloaded.close();
});

test('a read of the account another tab overtook changes nothing: the session heard since it was asked stands, and so does an end still owed', async () => {
  const env = environment(), engine = await open(env);
  const first = { id: 'ses_first', account: 'A', pushedReplica: null };
  const second = { id: 'ses_second', account: 'B', pushedReplica: null };
  await engine.hearSession(first);

  const asked = engine.knownSession();
  await engine.hearSession(second);
  const stale = await engine.hearSession(first, asked);
  const nobody = await engine.hearSession(null, asked);
  const stands = (await env.device()).meta.session;

  await engine.cancelSignIn('ses_second');
  const third = await engine.hearSession({ id: 'ses_third', account: 'A', pushedReplica: null });

  assert.deepEqual({ stale, nobody, stands, third, session: (await env.device()).meta.session }, { stale: false, nobody: false, stands: { ...second, state: 'held' },
    third: false, session: { ...second, state: 'owed' } });
  engine.close();
});

test('a hello refused because another tab\'s Cancel ended the session is overtaken, while one refused or stopped with nothing changed is a failure', async () => {
  const env = environment();
  const engine = await open(env);
  const other = await openEngine(env.tab({ newActor: () => 'r_bbbbbbbbbbbb' }).options);
  await engine.commit('self/probe', card());

  const refused = await signIn(engine, 'A');
  env.transport.on('hello', () => { throw new DOMException('stopped', 'AbortError'); });
  const stopped = await signIn(engine, 'A');
  const failures = env.failures.splice(0);
  env.transport.on('hello', async (serve) => {
    await other.refresh();
    await other.cancelSignIn(other.knownSession());
    return serve();
  });
  const overtaken = await signIn(engine, 'A');

  assert.deepEqual({ refused, stopped, failures, overtaken, since: env.failures }, { refused: { complete: false, failed: true }, stopped: { complete: false, failed: true },
    failures: ['auth', 'auth'], overtaken: { complete: false, superseded: true }, since: [] });
  engine.close();
  other.close();
});

test('a sign-in with no signed-out work says no hello, and work that comes before its bind is asked about; one that asks nothing more binds what came with it', async () => {
  const env = environment();
  env.transport.account = 'A';
  const engine = await open(env);
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });

  const asked = await engine.askSignIn('ses_first');
  const hellos = env.requests.length;
  await engine.commit('self/probe', card());
  const late = await engine.signIn('ses_first', asked);
  await engine.commit('self/probe', card('card0002'));
  const discarded = { decisions: { probe: 'discard' }, counted: { probe: late.due[0].counted } };
  const joined = await engine.signIn('ses_first', { ...asked, ...discarded, asks: false });

  assert.deepEqual({ asked, hellos, late: { complete: late.complete, due: late.due.map(({ product, count }) => ({ product, count })) }, joined: joined.complete,
    bound: (await entries(env)).map((entry) => entry.intent.d[0].id) }, {
    asked: { due: [], joins: [], holdsRecords: { probe: true } }, hellos: 0, late: { complete: false, due: [{ product: 'probe', count: { card: 1 } }] }, joined: true,
    bound: ['card0001', 'card0002'],
  });
  engine.close();
});

test('the session owner\'s records ride the engine\'s calls: a device cleanup clears only the marker it finished, and an account closure is recorded only for the account bound', async () => {
  const env = environment();
  const engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await assert.rejects(engine.recordAccountClosure('B', 'session-1'), /account changed during closure/);
  await engine.recordAccountClosure('A', 'session-1');
  assert.deepEqual(await env.closure(), { account: 'A', sessionId: 'session-1' });
  await engine.clearAccountClosure('session-0');
  assert.deepEqual(await env.closure(), { account: 'A', sessionId: 'session-1' });
  await engine.clearAccountClosure('session-1');
  assert.equal(await env.closure(), null);

  await engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  const { cleanupOwed: owed } = (await env.device()).meta;
  await engine.clearDeviceCleanup({ account: owed.account, token: String(Number(owed.token) - 1) });
  assert.deepEqual((await env.device()).meta.cleanupOwed, owed);
  await engine.clearDeviceCleanup(owed);
  assert.deepEqual({ account: owed.account, left: (await env.device()).meta.cleanupOwed }, { account: 'A', left: undefined });
  engine.close();
});

test('a store names its holder while no account change is under way in it, and nobody while a closure, a sign-out, its cleanup or a session\'s end stands, or once it is closed', async () => {
  const env = environment();
  const engine = await open(env);
  const holders = { fresh: engine.settledHolder() };
  env.transport.account = 'A';
  await signIn(engine, 'A');
  holders.signedIn = engine.settledHolder();
  assert.equal(engine.sessionAccount(), 'A');
  await engine.hearSession(null);
  assert.equal(engine.getSnapshot().authPaused, true);
  holders.lapsed = engine.settledHolder();

  await engine.recordAccountClosure('A', 'session-1');
  holders.closing = engine.settledHolder();
  assert.deepEqual(engine.accountClosure(), { account: 'A', sessionId: 'session-1' });
  await engine.clearAccountClosure('session-1');

  await env.passUntil(engine.beginSignOut());
  holders.asked = engine.settledHolder();
  await engine.cancelSignOut();
  holders.cancelled = engine.settledHolder();

  await engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  await engine.endOwedSession();
  holders.uncleaned = engine.settledHolder();
  await engine.clearDeviceCleanup(engine.cleanupOwed());
  holders.signedOut = engine.settledHolder();

  await engine.hearSession({ id: 'ses_second', account: 'B', pushedReplica: null });
  await engine.cancelSignIn('ses_second');
  holders.endOwed = engine.settledHolder();
  await engine.endOwedSession();
  holders.ended = engine.settledHolder();
  engine.close();
  holders.closed = engine.settledHolder();

  assert.deepEqual(holders, {
    fresh: { kind: 'anonymous' }, signedIn: { kind: 'account', id: 'A' }, lapsed: { kind: 'account', id: 'A' }, closing: null, asked: null,
    cancelled: { kind: 'account', id: 'A' }, uncleaned: null, signedOut: { kind: 'anonymous' }, endOwed: null, ended: { kind: 'anonymous' }, closed: null,
  });
  assert.deepEqual([engine.sessionAccount(), engine.accountClosure(), engine.cleanupOwed()], [null, null, null]);
});

test('a sign-out that stands is held here in the tab that began it and elsewhere in another, and by nobody once it is cancelled or its tab is gone', async () => {
  const env = environment();
  const owner = await openAsA(env);
  const other = await openEngine(env.tab().options);
  await other.start();
  await env.pass();
  const holders = async () => [await owner.signOutHolder(), await other.signOutHolder()];
  assert.deepEqual(await holders(), [null, null]);

  await env.passUntil(owner.beginSignOut());
  await env.pass();
  assert.deepEqual(await holders(), ['here', 'elsewhere']);

  await owner.cancelSignOut();
  await env.pass();
  assert.deepEqual(await holders(), [null, null]);

  await env.passUntil(owner.beginSignOut());
  await env.pass();
  owner.close();
  await env.pass();
  assert.equal(await other.signOutHolder(), null);
  other.close();
});

test('a bound replica pauses while the browser holds another account\'s session, or none, and resumes with one of its own; an unknown answer changes nothing', async () => {
  const env = environment();
  const engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const { session } = (await env.device()).meta;
  const reads = [undefined, session, null, { id: 'ses_second', account: 'A', pushedReplica: null }, { id: 'ses_third', account: 'B', pushedReplica: null }];

  const paused = [];
  for (const read of reads) {
    await engine.hearSession(read);
    paused.push((await env.device()).activeReplica.meta.authPaused);
  }

  assert.deepEqual({ paused, told: env.events.filter(({ name }) => name === 'sync-auth-paused').map(({ props }) => props.outcome) },
    { paused: [false, false, true, false, true], told: ['paused', 'released', 'paused'] });
  engine.close();
});

test('the store remembers the replica ids it lets go, one a re-identify replaced and a discarded replica\'s, through a reload', async () => {
  const env = environment();
  let engine = await open(env);
  const anon = engine.getSnapshot().replica;
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await env.pass();
  const bound = engine.getSnapshot().replica;
  env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  env.page.show();
  await env.pass();
  const reidentified = engine.getSnapshot().replica;
  assert.equal((await engine.finishSignOut({ choice: 'discard', counted: [] })).complete, true);
  engine.close();

  engine = await openEngine(env.options);
  const device = await env.device();
  assert.deepEqual({ replicas: device.replicas.map(({ id }) => id), former: device.meta.formerReplicas },
    { replicas: [anon], former: [bound, reidentified] });
  engine.close();
});

test('a store the browser cleared is told once, by one of two tabs, and a reload and the next read find its mark', async () => {
  const env = environment();
  const cleared = () => env.events.filter(({ name }) => name === 'sync-store-cleared');
  let a = await openAsA(env);
  await a.commit('self/probe', card());
  await env.pass();
  const pushedFor = a.getSnapshot().replica;
  assert.equal(pushes(env)[0].replica, pushedFor);
  a.close();
  await env.clear();

  a = await open(env);
  const b = await openEngine(env.tab().options);
  await b.start();
  await signIn(a, 'A');
  await env.pass();
  assert.equal(b.getSnapshot().replica, a.getSnapshot().replica);
  assert.deepEqual({ a: a.getSnapshot().storeCleared, b: b.getSnapshot().storeCleared, told: cleared() }, { a: false, b: false, told: [] });

  const read = { ...(await env.device()).meta.session, pushedReplica: pushedFor };
  await Promise.all([a.hearSession(read), b.hearSession(read)]);
  await env.pass();
  assert.equal(b.getSnapshot().storeCleared, true);
  await a.hearSession(read);
  assert.deepEqual({ a: a.getSnapshot().storeCleared, told: cleared() }, { a: true, told: [{ name: 'sync-store-cleared', props: {} }] });
  a.close(); b.close();

  a = await open(env);
  await a.hearSession(read);
  assert.deepEqual({ storeCleared: a.getSnapshot().storeCleared, told: cleared().length, ids: JSON.stringify(env.events).includes('rp_'), failures: env.failures },
    { storeCleared: true, told: 1, ids: false, failures: [] });
  a.close();
});

test('the store keeps the latest 32 replica ids it let go, in the order it let them go', async () => {
  const env = environment(), engine = await openAsA(env);
  const letGo = [];
  for (let turn = 0; turn < 40; turn++) {
    letGo.push(engine.getSnapshot().replica);
    env.state = ServerState.empty({ epoch: `ep-${turn + 2}`, accounts: { A: { name: 'A' } } });
    env.page.show();
    await env.pass();
  }
  assert.equal(new Set(letGo).size, 40);
  assert.deepEqual((await env.device()).meta.formerReplicas, letGo.slice(-32));
  engine.close();
});

// The browser cleared the store under a session that had pushed for the account's replica; the store's fresh anon replica
// holds work, so the account's first read finds the seat signed out and the sign-in asks its question.
async function clearedWithSignedOutWork(env) {
  let engine = await openAsA(env);
  await engine.commit('self/probe', card('card0001'));
  await env.pass();
  const [{ replica: pushedFor }] = pushes(env);
  engine.close();
  await env.clear();
  engine = await open(env);
  await engine.commit('self/probe', card('card0002'));
  return { engine, pushedFor };
}

test('a cleared store read while the sign-in question stands is told as the answer binds the seat, before its first push names a replica the store holds', async () => {
  const env = environment();
  const { engine, pushedFor } = await clearedWithSignedOutWork(env);
  const told = () => env.events.filter(({ name }) => name === 'sync-store-cleared');
  const asked = await signIn(engine, 'A', { pushedReplica: pushedFor });
  assert.deepEqual({ complete: asked.complete, state: engine.getSnapshot().state, storeCleared: engine.getSnapshot().storeCleared, told: told() },
    { complete: false, state: 'anon', storeCleared: false, told: [] });
  const [due] = asked.due;
  assert.equal((await signIn(engine, 'A', { decisions: { [due.product]: 'add' }, counted: { [due.product]: due.counted }, pushedReplica: pushedFor })).complete, true);
  assert.deepEqual({ storeCleared: engine.getSnapshot().storeCleared, mark: (await env.device()).meta.storeCleared, told: told() },
    { storeCleared: true, mark: { account: 'A' }, told: [{ name: 'sync-store-cleared', props: {} }] });

  env.requests.length = 0;
  await env.pass();
  const { replica } = engine.getSnapshot();
  assert.deepEqual(pushes(env).map((request) => request.replica), [replica]);
  await engine.hearSession({ ...(await env.device()).meta.session, pushedReplica: replica });
  assert.deepEqual({ storeCleared: engine.getSnapshot().storeCleared, told: told().length, failures: env.failures }, { storeCleared: true, told: 1, failures: [] });
  engine.close();
});

test('the clear mark is its account\'s: a Discard sign-out and another account\'s seat read no clear and tell none, and the account\'s own seat reads it again', async () => {
  const env = environment();
  const { engine, pushedFor } = await clearedWithSignedOutWork(env);
  const [due] = (await signIn(engine, 'A')).due;
  await signIn(engine, 'A', { decisions: { [due.product]: 'add' }, counted: { [due.product]: due.counted }, pushedReplica: pushedFor });
  const seen = () => ({ account: engine.getSnapshot().account, storeCleared: engine.getSnapshot().storeCleared });
  const seats = [seen()];
  const asked = await engine.finishSignOut({ choice: 'discard', counted: [] });
  assert.equal((await engine.finishSignOut({ choice: 'discard', counted: asked.counted })).complete, true);
  seats.push(seen());
  env.transport.account = 'B';
  await signIn(engine, 'B');
  seats.push(seen());
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  seats.push(seen());
  assert.deepEqual({ seats, mark: (await env.device()).meta.storeCleared, told: env.events.filter(({ name }) => name === 'sync-store-cleared').length },
    { seats: [{ account: 'A', storeCleared: true }, { account: null, storeCleared: false }, { account: 'B', storeCleared: false },
      { account: 'A', storeCleared: true }], mark: { account: 'A' }, told: 1 });
  engine.close();
});

const unknownReplica = `rp_${'f'.repeat(32)}`;
const noClear = {
  'the id a re-identify replaced, answered before the new one\'s first push': async (env) => {
    const engine = await openAsA(env);
    const old = engine.getSnapshot().replica;
    env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
    env.page.show();
    await env.pass();
    assert.notEqual(engine.getSnapshot().replica, old);
    return { engine, account: 'A', pushedReplica: old };
  },
  'a new sign-in, whose session has pushed for no replica': async (env) => ({ engine: await openAsA(env), account: 'A', pushedReplica: null }),
  'an answer for another account than the one the replica is bound to': async (env) => ({ engine: await openAsA(env), account: 'B', pushedReplica: unknownReplica }),
  'a signed-out replica': async (env) => ({ engine: await open(env), account: 'A', pushedReplica: unknownReplica }),
  'the bound replica\'s own id, which its pushes carry': async (env) => {
    const engine = await openAsA(env);
    return { engine, account: 'A', pushedReplica: engine.getSnapshot().replica };
  },
};
for (const [name, arrange] of Object.entries(noClear)) test(`no cleared store is told for ${name}`, async () => {
  const env = environment();
  const { engine, account, pushedReplica } = await arrange(env);
  await engine.hearSession({ id: 'ses_read', account, pushedReplica });
  assert.deepEqual({ storeCleared: engine.getSnapshot().storeCleared, marked: (await env.device()).meta.storeCleared,
    told: env.events.filter(({ name }) => name === 'sync-store-cleared'), failures: env.failures },
  { storeCleared: false, marked: undefined, told: [], failures: [] });
  engine.close();
});

test('a gym Coach round sits beside runningTurn, and a build whose registry knows no runningRound still reads and clears runningTurn over it', async () => {
  const spec = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/gym/sync/gym.registry.json', import.meta.url), 'utf8'));
  const older = structuredClone(spec);
  delete older.products.gym.device.runningRound;
  const round = { message: 'coach0000000001', callId: 'AAAAAAAAAAAAAAAAAAAAAA', bytesBefore: 17 };
  const env = environment();
  const reopen = async (declared) => {
    env.options.registry = new Registry(declared);
    const engine = await openEngine(env.options);
    await engine.start();
    await env.pass();
    return engine;
  };

  const current = await reopen(spec);
  await current.commit('self/gym', [], { local: { runningTurn: 'coach0000000001', runningRound: round } });
  const written = current.readDeviceRows('gym');
  current.close();

  const old = await reopen(older);
  const carried = old.readDeviceRows('gym');
  await assert.rejects(old.commit('self/gym', [], { local: { runningRound: null } }), /device row runningRound matches no row of gym/);
  await old.commit('self/gym', [], { local: { runningTurn: null } });
  old.close();

  const again = await reopen(spec);
  assert.deepEqual({ written, carried, after: again.readDeviceRows('gym') }, {
    written: { runningTurn: 'coach0000000001', runningRound: round },
    carried: { runningTurn: 'coach0000000001', runningRound: round },
    after: { runningRound: round },
  });
  again.close();
});

// Talk's mark (Journal Talk D-5) is the journal's device row talkTake. It rides in the gesture of the save beside it and
// never in a push, and a build whose registry declares no talkTake opens the store, carries the mark untouched and
// cannot write it.
test('Talk\'s mark stays in device/journal: the save beside it pushes without it, and a build that knows no talkTake carries it', async () => {
  const spec = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/journal/sync/journal.registry.json', import.meta.url), 'utf8'));
  const older = structuredClone(spec);
  delete older.products.journal.device.talkTake;
  const mark = { day: '2026-11-28', bytesBefore: 120, pageDigest: '9dd9da01856b9b41',
    sessions: [{ callId: 'talkSessionOne-0000001', bytesSaved: 48, heardAt: 1795824000000 }] };
  const env = environment();
  env.transport.registry = new Registry(spec);
  for (const endpoint of ['push', 'pull']) env.transport.on(endpoint, () => ({ response: { status: 503, body: { retryAfterMs: 5000 } }, timing: {} }));
  const reopen = async (declared) => {
    env.options.registry = new Registry(declared);
    const engine = await openEngine(env.options);
    await engine.start();
    await env.pass();
    return engine;
  };

  const current = await reopen(spec);
  env.transport.account = 'A';
  await signIn(current, 'A');
  await env.pass();
  await current.commit('self/journal', [{ op: 'write', t: 'journalState', id: 'journalState', f: { placeholder: 'retired' } }],
    { local: { talkTake: mark } });
  await env.pass();
  const pushed = pushes(env);
  const written = current.readDeviceRows('journal');
  current.close();

  const old = await reopen(older);
  const carried = old.readDeviceRows('journal');
  await assert.rejects(old.commit('self/journal', [], { local: { talkTake: null } }), /device row talkTake matches no row of journal/);
  old.close();

  const again = await reopen(spec);
  assert.deepEqual({
    written, carried, after: again.readDeviceRows('journal'),
    pushed: pushed.map((request) => request.intents.map((intent) => intent.d.map((delta) => [delta.t, Object.keys(delta.f ?? {})]))),
    pushedTheMark: pushed.some((request) => /talkTake|pageDigest|talkSessionOne/.test(jcs(request))),
  }, {
    written: { talkTake: mark }, carried: { talkTake: mark }, after: { talkTake: mark },
    pushed: [[[['journalState', ['placeholder']]]]],
    pushedTheMark: false,
  });
  again.close();
});

test('a product drops one kind of its device rows from every replica in one write, and reads its rows and the anon replica\'s records only through the engine', async () => {
  const env = environment();
  const engine = await open(env);
  const picture = { at: 1 };
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', [], { local: { 'picture:account01': picture, rack: { body: 'account' } } });
  await engine.finishSignOut({ choice: 'keep' });
  await engine.commit('self/probe', card(), { local: { 'picture:anon0001': picture, rack: { body: 'anon' } } });
  const rows = engine.readDeviceRows('probe');
  const read = { rows, frozen: Object.isFrozen(rows), same: engine.readDeviceRows('probe') === rows, other: engine.readDeviceRows('gym'),
    anonymous: engine.anonymousRecords() };

  env.storage.transactions.length = 0;
  await engine.dropDeviceRows('probe', 'picture');
  const writes = env.storage.transactions.filter((mode) => mode === 'readwrite').length;
  await assert.rejects(engine.dropDeviceRows('probe', 'landing'), /probe declares no device row landing/);
  const replicas = (await env.device()).replicas.map((replica) => [replica.meta.state, replica.device.probe]);
  assert.deepEqual({ ...read, writes, replicas }, {
    rows: { 'picture:anon0001': picture, rack: { body: 'anon' } }, frozen: true, same: true, other: {},
    anonymous: { scopes: ['self/probe'], records: [{ scope: 'self/probe', t: 'card', id: 'card0001' }] },
    writes: 1,
    replicas: [['anon', { rack: { body: 'anon' } }], ['dormant', { rack: { body: 'account' } }]],
  });
  engine.close();
});

test('a question\'s counted entries say, in the order they were committed, what each writes: its gesture, its scopes and its records', async () => {
  const env = environment();
  const engine = await open(env);
  const tree = 'tree/b_00000001';
  const made = await engine.commit('self/probe', card());
  const branched = await engine.commit('self/probe', [], { cmd: { name: 'probe.branch', args: { parent: 'b_00000001', child: 'b_00000002', title: 'New' } },
    scopedPredict: [
      { scope: 'self/probe', changes: [{ op: 'create', t: 'board', id: 'b_00000001', f: {} }] },
      { scope: tree, changes: [{ op: 'write', t: 'meta', id: 'meta', f: { title: 'New' } }] },
    ] });
  const renamed = await engine.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }]);
  const [first] = made.localIds;
  const [second] = branched.localIds;

  assert.deepEqual({
    counted: engine.countedWrites([second, first, 'an entry it no longer holds']).map(({ scopes, records }) => ({ scopes, records })),
    gestures: new Set([...engine.countedWrites([first, second]), ...engine.countedWrites(renamed.localIds)].map(({ gestureId }) => gestureId)).size,
    none: engine.countedWrites([]),
  }, {
    counted: [
      { scopes: ['self/probe'], records: [{ scope: 'self/probe', t: 'card', id: 'card0001' }] },
      { scopes: ['self/probe', tree], records: [{ scope: 'self/probe', t: 'board', id: 'b_00000001' }, { scope: tree, t: 'meta', id: 'meta' }] },
    ],
    gestures: 3, none: [],
  });
  engine.close();
});

test('an id is drawn by its type\'s mint, and drawn again while the caller has it; a type that mints none is refused', async () => {
  const env = environment();
  const draws = [...'aaaaaaaabbbbbbbb'].map((digit) => '0123456789abcdef'.indexOf(digit));
  env.options.draw = () => draws.shift();
  const engine = await openEngine(env.options);

  assert.equal(engine.recordId('board', new Set(['b_aaaaaaaa', 'b_cccccccc'])), 'b_bbbbbbbb');
  assert.throws(() => engine.recordId('day', new Set()), /day mints no ids/);
  engine.close();
});

test('a sign-out finished offline durably owes its session\'s end; a restart retries one that failed, by the same id though the browser signed in since', async () => {
  const env = environment();
  const ended = [];
  let reachable = false;
  env.options.endSession = async (session) => {
    ended.push(session);
    if (!reachable) throw new Error('network unavailable');
  };
  let engine = await openAsA(env);
  const id = engine.knownSession();
  env.connect(false);
  await engine.commit('self/probe', card());
  const question = await engine.beginSignOut();
  assert.equal(question.unsent, 1);
  await engine.finishSignOut({ choice: 'keep', counted: question.counted });
  const offline = { ended: [...ended], owed: engine.owedSession() === id };
  engine.close();

  env.connect(true);
  engine = await open(env);
  const restarted = { ended: ended.map((session) => session === id), owed: engine.owedSession() === id, state: engine.getSnapshot().state };
  reachable = true;
  await engine.endOwedSession();
  const settled = { ended: ended.map((session) => session === id), session: (await env.device()).meta.session.state };
  await engine.hearSession({ id: 'ses_second', account: 'B', pushedReplica: null });
  await engine.endOwedSession();

  assert.deepEqual({ offline, restarted, settled, since: { ended: ended.length, held: engine.holdsSession('ses_second') } }, {
    offline: { ended: [], owed: true },
    restarted: { ended: [true], owed: true, state: 'anon' },
    settled: { ended: [true, true], session: 'ended' },
    since: { ended: 2, held: true },
  });
  engine.close();
});

// A browser's anonymous request carries no cookie, and its live socket carries whichever cookie the browser holds as it
// opens, which the server serves every frame on that socket as.
const servingCookies = (env) => {
  env.transport.onEvery((serve, request, { anonymous }) => {
    const held = env.transport.account;
    if (anonymous) env.transport.account = null;
    const answer = serve();
    env.transport.account = held;
    return answer;
  });
};

test('a sign-out made offline ends the session it owes before the live socket reopens, so the reopened socket serves the anon replica as nobody and it stays unpaused and pulling', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servingCookies(env);
  serveBoard(env);
  env.options.endSession = async () => { env.transport.account = null; };
  const engine = await openAsA(env);
  env.connect(false);
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  assert.notEqual(engine.owedSession(), null);
  await engine.subscribe(tree);
  await env.pass();
  const sockets = env.sockets.length;

  env.connect(true);
  await env.pass();
  const socket = env.sockets.at(-1);
  assert.deepEqual({ reopened: env.sockets.length > sockets, servedAs: socket.servedAs, owed: engine.owedSession() }, { reopened: true, servedAs: null, owed: null });
  socket.opens();
  socket.says({ op: 'change', scope: tree, as: socket.servedAs });
  await env.pass();
  const { state, authPaused } = (await env.device()).activeReplica.meta;
  assert.deepEqual({ state, authPaused, pulls: await pulling(env) }, { state: 'anon', authPaused: false, pulls: [tree] });
  engine.close();
});

test('while a session\'s end is owed and cannot be sent, the anon replica pulls but opens no live socket, and closes one it held', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servingCookies(env);
  serveBoard(env);
  env.options.endSession = async () => { throw new Error('network unavailable'); };
  const engine = await open(env);
  await engine.subscribe(tree);
  await env.pass();
  const held = env.sockets.at(-1);
  held.opens();
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });
  await engine.cancelSignIn('ses_first');
  await engine.endOwedSession();
  const sockets = env.sockets.length;
  const pulled = await pulling(env);
  await env.pass(CONSTANTS.BACKOFF_LIVE_CEILING_MS);
  assert.deepEqual({ owed: engine.owedSession(), held: held.readyState, opened: env.sockets.length - sockets, pulled, authPaused: engine.getSnapshot().authPaused },
    { owed: 'ses_first', held: 3, opened: 0, pulled: [tree], authPaused: false });
  engine.close();
});

test('an anon replica a frame paused stays paused on its own, whatever time passes, until the session owner reads that the browser holds no credential; each turn is told once', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servingCookies(env);
  serveBoard(env);
  const engine = await openAsA(env);
  const told = () => env.events.filter(({ name }) => name === 'sync-auth-paused').map(({ props }) => props.outcome);
  try {
    await engine.subscribe(tree);
    assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
    await env.pass();
    const before = told().length;
    const socket = env.sockets.at(-1);
    socket.opens();
    socket.says({ op: 'change', scope: tree, as: socket.servedAs });
    await env.pass();

    env.requests.length = 0;
    for (let i = 0; i < 20; i++) await env.pass(15_000);
    const waited = { servedAs: socket.servedAs, authPaused: engine.getSnapshot().authPaused, requests: env.requests.length };
    await engine.hearSession(undefined);
    await engine.hearSession({ id: 'ses_other', account: 'A', pushedReplica: null });
    const unknownOrHeld = engine.getSnapshot().authPaused;
    env.transport.account = null;
    await engine.hearSession(null);
    await env.pass();
    assert.deepEqual({ waited, unknownOrHeld, authPaused: engine.getSnapshot().authPaused, told: told().slice(before), pulled: said(env).includes('pull') }, {
      waited: { servedAs: 'A', authPaused: true, requests: 0 },
      unknownOrHeld: true,
      authPaused: false,
      told: ['paused', 'released'], pulled: true,
    });
  } finally { engine.close(); }
});

test('changed sign-out work re-pins Discard; Cancel resumes the account', async () => {
  const env = environment(), engine = await openAsA(env);
  env.connect(false);
  await engine.commit('self/probe', card());
  const question = await engine.beginSignOut();
  await engine.commit('self/probe', card('card0002'));
  const result = await engine.finishSignOut({ choice: 'discard', counted: question.counted });
  assert.equal(result.complete, false);
  assert.equal(result.unsent, 2);
  assert.equal((await env.device()).activeReplica.meta.state, 'bound');
  await engine.cancelSignOut();
  assert.equal(engine.signingOut, false);
  engine.close();
});

test('another tab\'s Cancel durably supersedes a sign-in whose hello is delayed, even after a reload', async () => {
  const env = environment(), a = await open(env);
  await a.commit('self/probe', card());
  const b = await openEngine(env.tab().options);
  await b.start();
  env.transport.account = 'A';
  const late = env.transport.hold('hello', 1);
  const delayed = signIn(a, 'A');
  await until(() => late.waiting === 1);
  await b.refresh();
  assert.equal(await b.cancelSignIn(b.knownSession()), true);
  late.release();
  assert.deepEqual(await delayed, { complete: false, superseded: true });
  await a.refresh();
  assert.equal(a.getSnapshot().state, 'anon');
  a.close(); b.close();

  const reopened = await openEngine(env.options);
  assert.equal(reopened.getSnapshot().state, 'anon');
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');
  reopened.close();
});

test('shared sign-out pauses numbering across leadership handoff; Cancel and owner death resume', async () => {
  const env = environment(), leader = await openAsA(env);
  const owner = await openEngine(env.tab().options);
  await owner.start();
  const question = await env.passUntil(owner.beginSignOut());
  await owner.commit('self/probe', card());
  await env.pass();
  assert.equal(leader.signingOut, true);
  assert.equal((await env.device()).activeReplica.outbox[0].n, undefined);
  env.transport.on('pull', () => null);
  await owner.cancelSignOut();
  await env.pass();
  assert.equal(leader.signingOut, false);
  assert.deepEqual(await states(env), ['acked']);

  await env.passUntil(owner.beginSignOut());
  leader.close();
  await env.pass();
  assert.equal(owner.leader, true);
  const survivor = await openEngine(env.tab().options);
  await survivor.start();
  owner.close();
  await env.pass();
  assert.equal(survivor.leader, true);
  await env.pass(1000);
  const { meta, activeReplica } = await env.device();
  assert.equal(meta.signOut, undefined);
  assert.equal(activeReplica.meta.state, 'bound');
  assert.equal(question.complete, false);
  survivor.close();
});

test('follower bounded flush runs via leader; stalled request is abandoned at the shared deadline', async () => {
  const env = environment(), leader = await openAsA(env);
  const owner = await openEngine(env.tab().options);
  await owner.start();
  await env.pass();
  env.transport.on('pull', () => null);
  const stalled = env.transport.hold('push', 1);
  await owner.commit('self/probe', card());
  const decision = owner.beginSignOut();
  await env.pass();
  assert.deepEqual([leader.leader, stalled.waiting, (await env.device()).meta.signOut.phase], [true, 1, 'flush']);

  await env.pass(CONSTANTS.SIGNOUT_FLUSH_MS);
  const question = await decision;
  assert.equal(question.unsent, 1);
  assert.equal((await env.device()).meta.signOut.phase, 'decision');
  await owner.finishSignOut({ choice: 'keep', counted: question.counted });
  stalled.release();
  await env.pass();
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');
  leader.close(); owner.close();
});

// A tab whose messages reach no other, and that hears none.
const unheard = { postMessage() {}, close() {} };

test('a page left open pulls again after every fallback, not the first alone', async () => {
  const env = environment(), engine = await openAsA(env);
  await pulling(env);

  const pulls = [];
  for (let round = 0; round < 3; round++) {
    env.requests.length = 0;
    await env.pass(CONSTANTS.PULL_FALLBACK_MS - 1);
    const early = said(env);
    await env.pass(1);
    pulls.push([early, said(env)]);
  }
  assert.deepEqual(pulls, [[[], ['pull']], [[], ['pull']], [[], ['pull']]]);
  engine.close();
});

test('idle leader reconciles a committed outbox without a channel hint and honors durable retry floors', async () => {
  const env = environment(), leader = await openAsA(env);
  env.transport.on('push', () => ({ response: { status: 503, body: { retryAfterMs: 5000 } }, timing: {} }));
  const writer = await openEngine(env.tab({ leadership: { locks: env.locks, channel: () => ({ ...unheard }) } }).options);
  await writer.start();
  await writer.commit('self/probe', card());
  writer.close();
  await env.pass();
  assert.deepEqual([pushes(env).length, (await entries(env)).length], [0, 1]);

  await env.pass(1000);
  assert.deepEqual([pushes(env).length, (await env.device()).activeReplica.meta.pushRetryAt], [1, 7000]);
  await env.pass(1000);
  assert.equal(pushes(env).length, 1);

  const successor = await openEngine(env.tab().options);
  await successor.start();
  leader.close();
  await env.pass();
  assert.deepEqual([successor.leader, pushes(env).length], [true, 1]);
  await env.pass(4000);
  assert.equal(pushes(env).length, 2);
  successor.close();
});

test('a tab publishes its own write from what it committed, and the other tab reads the store for it', async () => {
  const env = environment(), second = env.tab();
  env.connect(false);
  const a = await open(env), b = await openEngine(second.options);
  await b.start();
  const seenByB = b.observe('self/probe'), seenByA = a.observe('self/probe');
  await env.pass();
  const byA = env.storage.transactions, byB = second.storage.transactions;
  byA.length = 0;
  byB.length = 0;
  const titles = (hold) => hold.getSnapshot().drawn.map((record) => [record.id, record.f.title[0]]);
  await a.commit('self/probe', card('card0001'), { hold: true });
  await until(() => titles(seenByB).length === 1);
  assert.deepEqual([titles(seenByA), titles(seenByB)], [[['card0001', 'secret']], [['card0001', 'secret']]]);
  assert.deepEqual([byA, byB], [['readwrite'], ['readonly']]);
  await b.commit('self/probe', card('card0002'), { hold: true });
  await until(() => titles(seenByA).length === 2);
  assert.deepEqual(titles(seenByA), titles(seenByB));
  assert.deepEqual([byA, byB], [['readwrite', 'readonly'], ['readonly', 'readwrite']]);
  assert.equal(a.getSnapshot().revision, b.getSnapshot().revision);
  a.close(); b.close();
});

test('durable commit returns its IDs when publication fails, and an offline reopen recovers it', async () => {
  const env = environment(), tree = 'tree/b_00000001', second = env.tab();
  const oak = row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 2 });
  serveBoard(env, [oak]);
  const puller = await openAsA(env);
  assert.deepEqual(await pulling(env), ['self/probe', tree, 'self/overlay/b_00000001']);
  const engine = await openEngine(second.options);

  // The other tab pulls a row this one can no longer read, so what this one publishes after its own commit needs that read.
  second.storage.on('readonly', () => { throw new Error('versionchange'); });
  serveBoard(env, [oak, row({ t: 'tag', id: 'ash', life: ['alive', st(2)], born: st(2), f: { label: ['Ash', st(2)] }, seq: 3 })]);
  await pulling(env);
  env.failures.length = 0;
  const result = await engine.commit('self/probe', card(), { hold: true });
  assert.equal(result.localIds.length, 1);
  assert.deepEqual(engine.observe('self/probe').getSnapshot().undoOffers, []);
  assert.deepEqual([...new Set(env.failures)], ['storage']);
  puller.close();
  engine.close();

  env.connect(false);
  const reopened = await openEngine(env.options);
  assert.equal((await env.device()).activeReplica.entry(result.localIds[0]).state, 'held');
  assert.equal(reopened.observe('self/probe').getSnapshot().drawn.find(({ t }) => t === 'card').f.title[0], 'secret');
  reopened.close();
});

test('closing during publication retains the committed work without reporting the closed store as a failure', async () => {
  const env = environment(), engine = await open(env);
  const committed = env.storage.hold('readwrite', 1);
  const committing = engine.commit('self/probe', card(), { hold: true });
  await until(() => committed.waiting === 1);
  engine.close();
  committed.release();
  const result = await committing;
  assert.deepEqual(env.failures, []);

  env.connect(false);
  const reopened = await openEngine(env.options);
  assert.equal((await env.device()).activeReplica.entry(result.localIds[0]).state, 'held');
  assert.equal(reopened.observe('self/probe').getSnapshot().drawn[0].f.title[0], 'secret');
  reopened.close();
});

test('426 is durable without channel delivery; all requests including hello stop until build changes', async () => {
  const env = environment();
  const a = await openEngine(env.tab({ leadership: { locks: env.locks, channel: () => ({ ...unheard }) } }).options), b = await openEngine(env.options);
  await a.start();
  await b.start();
  await a.commit('self/probe', card());
  env.transport.onEvery(() => ({ response: { status: 426 }, timing: {} }));
  await signIn(a, 'A');
  const count = env.requests.length;
  await b.refresh();
  assert.deepEqual(await signIn(b, 'A'), { complete: false, upgradeRequired: true });
  assert.deepEqual([count, env.requests.length], [1, 1]);
  a.close(); b.close();

  const reopened = await openEngine(env.options);
  assert.equal(reopened.getSnapshot().upgradeRequired, true);
  await signIn(reopened, 'A');
  assert.equal(env.requests.length, count);
  reopened.close();

  const upgraded = await openEngine({ ...env.options, appVersion: '2' });
  assert.equal(upgraded.getSnapshot().upgradeRequired, false);
  await signIn(upgraded, 'A');
  assert.equal(env.requests.length, count + 1);
  upgraded.close();
});

test('sign-out owner death resumes pulls when the outbox is empty; overlapping begins hold one owner lock', async () => {
  const env = environment(), leader = await openAsA(env);
  const owner = await openEngine(env.tab().options);
  await owner.start();
  const owners = async () => (await env.locks.query()).held.filter(({ name }) => name.startsWith('wm-signout:')).length;
  const begin = owner.beginSignOut();
  await assert.rejects(owner.beginSignOut(), /already in progress/);
  await env.passUntil(begin);
  assert.equal(await owners(), 1);
  assert.equal(leader.signingOut, true);

  assert.deepEqual(await pulling(env), []);
  owner.close();
  await env.pass(1000);
  assert.equal((await env.device()).meta.signOut, undefined);
  assert.equal(said(env).includes('pull'), true);
  assert.equal(await owners(), 0);
  leader.close();
});

test('a push paused on its writer cannot start networking after going offline', async () => {
  const env = environment(), engine = await openAsA(env);
  env.transport.on('pull', () => null);
  await engine.commit('self/probe', card());
  const { committed: numbered } = await env.heldAt(({ activeReplica }) => activeReplica.outbox[0].state === 'sent');
  env.connect(false);
  numbered.release();
  await env.pass();
  assert.equal(pushes(env).length, 0);
  assert.deepEqual(env.failures, []);
  assert.deepEqual(await states(env), ['sent']);
  engine.close();
});

test('a pull paused on its writer cannot start networking after going offline', async () => {
  const env = environment(), engine = await openAsA(env);
  const reconciled = env.storage.hold('readwrite', 1);
  env.page.show();
  await env.pass();
  assert.equal(reconciled.waiting, 1);
  env.connect(false);
  reconciled.release();
  await env.pass();
  assert.deepEqual(said(env), []);
  assert.deepEqual(env.failures, []);
  engine.close();
});

for (const stop of ['close', 'handoff']) test(`a request stalled on storage does not start networking after ${stop}`, async () => {
  const env = environment(), engine = await openAsA(env);
  // Another tab, whose own requests go elsewhere, takes the lead as this one hides.
  const other = await openEngine(env.tab({ transport: environment().transport }).options);
  await other.start();
  await env.pass();
  env.requests.length = 0;
  const read = env.storage.hold('readonly', 1);
  env.page.show();
  await env.pass();
  assert.equal(read.waiting, 1);

  if (stop === 'close') engine.close();
  else env.page.hide();
  await env.pass();
  assert.equal(other.leader, true);
  read.release();
  await env.pass();
  assert.deepEqual(env.requests, []);
  assert.deepEqual(env.failures, []);
  other.close();
  engine.close();
});

for (const stop of ['response', 'page']) test(`a pull whose ${stop} lands as the engine closes stores nothing and reports no storage failure`, async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', card());
  const pulled = env.transport.hold('pull', 1);
  await env.pass();
  assert.deepEqual([pulled.waiting, await states(env)], [1, ['acked']]);

  if (stop === 'response') {
    engine.close();
    pulled.release();
  } else {
    // The answer's own write takes a sample of the server's clock; its page is stored after it.
    const samples = (await env.device()).activeReplica.meta.offsetSamples.length;
    const { committed } = await env.heldAt(({ activeReplica }) => activeReplica.meta.offsetSamples.length > samples, () => pulled.release());
    engine.close();
    committed.release();
  }
  await env.pass();
  await assert.rejects(engine.commit('self/probe', card('card0002')), (error) => error instanceof CommitError && error.kind === 'store');
  assert.deepEqual(env.failures, []);

  env.connect(false);
  const reopened = await openEngine(env.options);
  const { activeReplica } = await env.device();
  assert.equal(activeReplica.cursorOf('self/probe').cursor, null);
  assert.deepEqual(activeReplica.entries().map(({ state }) => state), ['acked']);
  assert.deepEqual(activeReplica.confirmedRows('self/probe'), []);
  reopened.close();
});

test('stale sign-out cannot finish against another account after a missed invalidation', async () => {
  const env = environment();
  const stale = await openEngine(env.tab({ leadership: { locks: env.locks, channel: () => ({ ...unheard }) } }).options);
  await stale.start();
  env.transport.account = 'A';
  await signIn(stale, 'A');
  const other = await openEngine(env.options);
  await other.start();
  await other.finishSignOut({ choice: 'keep' });
  env.transport.account = 'B';
  await signIn(other, 'B');
  assert.equal(stale.getSnapshot().account, 'A');
  await assert.rejects(stale.finishSignOut({ choice: 'keep' }), /account changed during sign-out/);
  const device = await env.device();
  assert.deepEqual({ account: device.activeReplica.meta.account, session: device.meta.session.state }, { account: 'B', session: 'held' });
  stale.close(); other.close();
});

test('a sign-out is finished by the tab that began it: another, which has not heard of it, is refused and changes nothing', async () => {
  const env = environment(), owner = await openAsA(env);
  const deaf = await openEngine(env.tab({ leadership: { locks: env.locks, channel: () => ({ ...unheard }) } }).options);
  await deaf.start();
  await env.passUntil(owner.beginSignOut());
  const begun = (await env.device()).toJSON();

  await assert.rejects(deaf.finishSignOut({ choice: 'keep' }), /sign-out/);
  assert.deepEqual((await env.device()).toJSON(), begun);
  assert.equal((await owner.finishSignOut({ choice: 'keep' })).complete, true);
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');
  owner.close(); deaf.close();
});

test('a bound reader opening a foreign tree follows its own overlay and schedules both first pulls', async () => {
  const env = environment(), engine = await open(env);
  try {
    env.transport.account = 'B';
    await signIn(engine, 'B');
    await engine.subscribe('tree/b_00000001');
    assert.equal(engine.readMetadata('self/overlay/b_00000001').firstPullComplete, false);
    env.requests.length = 0;
    await env.pass();
    const [{ request }] = env.requests.filter(({ endpoint }) => endpoint === 'pull');
    assert.deepEqual(request.scopes.map(({ scope }) => scope), ['self/probe', 'tree/b_00000001', 'self/overlay/b_00000001']);
  } finally { engine.close(); }
});

test('pages that share a chunk see a board the same answer killed: its tree page applies nothing', async () => {
  const env = environment(), tree = 'tree/b_00000001', overlay = 'self/overlay/b_00000001';
  const board = (life, seq) => row({ t: 'board', id: 'b_00000001', life, born: st(1), seq });
  const oak = row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 1 });
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [board(['alive', st(1)], 1)], 'tree:b_00000001': [oak] },
  }));
  const engine = await openAsA(env);
  try {
    assert.deepEqual(await pulling(env), ['self/probe', tree, overlay]);
    const oaks = async () => (await env.device()).activeReplica.confirmedRows(tree).map(({ id }) => id);
    assert.deepEqual(await oaks(), ['oak']);

    const live = (seq) => Cursor.encode({ e: 'ep-1', m: 'live', s: seq });
    const dead = board(['dead', st(2)], 2), ash = row({ t: 'tag', id: 'ash', life: ['alive', st(2)], born: st(2), seq: 2 });
    env.transport.on('pull', async (serve) => {
      env.transport.on('pull', () => null);
      const answer = await serve();
      answer.response.body.pages = answer.response.body.pages.map((page) => ({
        'self/probe': { scope: 'self/probe', kind: 'rows', rows: [dead], more: false, seq: 2, cursor: live(2), digest: scopeDigest([]) },
        [tree]: { scope: tree, kind: 'rows', rows: [ash], more: false, seq: 2, cursor: live(2), digest: scopeDigest([oak, ash]) },
      }[page.scope] ?? page));
      env.storage.transactions.length = 0;
      return answer;
    });
    await pulling(env);
    // The answer's own write, and one for its three pages.
    assert.deepEqual(env.storage.transactions, ['readwrite', 'readwrite']);
    assert.deepEqual((await env.device()).activeReplica.known, { [tree]: 'gone', [overlay]: 'gone' });
    assert.deepEqual(await oaks(), ['oak']);
    assert.deepEqual((await env.rowsAtRest()).map(({ id }) => id), ['oak']);
  } finally { engine.close(); }
});

for (const denial of ['page', 'frame']) test(`a reader overlay survives ack and pull, leaves with the last tab, and clears on a ${denial} denial`, async () => {
  const env = environment(), tree = 'tree/b_00000001', overlay = 'self/overlay/b_00000001';
  const ownerMark = row({ t: 'mark', id: 'oak', f: { done: [true, st(1)] }, seq: 1 });
  env.state = new ServerState(serverState({ scopes: {
    'acct:A/probe': productScope('A'), 'acct:B/probe': productScope('B'),
    'tree:b_00000001': treeScope('A', 'b_00000001'),
    'acct:A/overlay/b_00000001': overlayScope('A', 'b_00000001'),
  }, rows: {
    'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
    'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 }),
      row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 2 })],
    'acct:A/overlay/b_00000001': [ownerMark],
  } }));
  const engine = await open(env);
  let other;
  try {
    env.transport.account = 'B';
    await signIn(engine, 'B');
    await engine.subscribe(tree);
    await env.pass();
    const view = engine.observe(overlay);
    assert.deepEqual(view.getSnapshot().drawn, []);
    assert.equal(engine.readMetadata(overlay).firstPullComplete, true);

    await engine.commit(overlay, [{ op: 'write', t: 'mark', id: 'oak', f: { done: false } }]);
    const pulled = env.transport.hold('pull');
    await env.pass();
    assert.deepEqual(await states(env), ['acked']);
    const ownMark = view.getSnapshot().drawn.map((record) => ({ ...record, seq: 1, rc: env.timers.time, ru: env.timers.time }));
    pulled.release();
    await env.pass();
    assert.deepEqual(await entries(env), []);
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    assert.deepEqual(env.state.toJSON().rows['acct:A/overlay/b_00000001'], [ownerMark]);

    other = await openEngine(env.tab().options);
    await other.start();
    await other.subscribe(tree);
    await env.pass();
    await engine.unsubscribe(tree);
    await env.pass();
    assert.deepEqual(await pulling(env), ['self/probe', tree, overlay]);
    assert.deepEqual(view.getSnapshot().drawn, ownMark);

    if (denial === 'page') await other.unsubscribe(tree);
    else {
      env.connect(false);
      other.close(); other = null;
    }
    await env.pass();
    assert.deepEqual(view.getSnapshot().drawn, []);
    other?.close(); other = null;
    env.connect(true);
    assert.deepEqual(await pulling(env), ['self/probe']);

    await engine.subscribe(tree);
    await env.pass();
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    if (denial === 'frame') {
      env.sockets.at(-1).opens();
      env.sockets.at(-1).says({ op: 'not-found', scope: tree, as: 'B' });
      await env.pass();
    } else {
      env.transport.on('pull', async (serve) => {
        env.transport.on('pull', null);
        const answer = await serve();
        answer.response.body.pages = answer.response.body.pages.map((page) => (page.scope === tree ? { scope: tree, kind: 'not-found' } : page));
        return answer;
      });
      await pulling(env);
    }
    assert.deepEqual((await env.device()).activeReplica.known, { [tree]: 'not-found', [overlay]: 'not-found' });
    assert.deepEqual(await pulling(env), ['self/probe']);
    assert.deepEqual(view.getSnapshot().drawn, []);

    await engine.subscribe(tree);
    assert.deepEqual((await env.device()).activeReplica.known, {});
    assert.equal(engine.readMetadata(overlay).firstPullComplete, false);
    await env.pass();
    assert.deepEqual(await pulling(env), ['self/probe', tree, overlay]);
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    assert.deepEqual(env.failures, []);
  } finally { other?.close(); engine.close(); }
});

test('an open anonymous tree resolves its overlay separately for each bound account', async () => {
  const env = environment(), tree = 'tree/b_00000001', overlay = 'self/overlay/b_00000001';
  servePublicTree(env);
  const engine = await open(env);
  try {
    await engine.subscribe(tree);
    await env.pass();
    assert.deepEqual(await pulling(env), [tree]);
    await assert.rejects(engine.subscribe(overlay), /tree/);

    env.transport.account = 'B';
    await signIn(engine, 'B');
    await env.pass();
    assert.deepEqual(await pulling(env), ['self/probe', tree, overlay]);

    env.connect(false);
    await engine.beginSignOut();
    await engine.finishSignOut({ choice: 'keep' });
    assert.deepEqual(engine.observe(overlay).getSnapshot().drawn, []);
    env.connect(true);
    assert.deepEqual(await pulling(env), [tree]);

    env.transport.account = 'A';
    await signIn(engine, 'A');
    await env.pass();
    assert.deepEqual(engine.observe(overlay).getSnapshot().drawn, []);
    assert.deepEqual(await pulling(env), ['self/probe', tree, overlay]);
  } finally { engine.close(); }
});

test('a tree unsubscribed before its subscribe resolves stays closed, neither pulled nor followed, and opens with the next subscribe', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servePublicTree(env);
  const engine = await open(env);
  const pulls = () => env.requests.filter(({ endpoint, request }) => endpoint === 'pull' && request.scopes.some(({ scope }) => scope === tree)).length;
  try {
    await Promise.all([engine.subscribe(tree), engine.unsubscribe(tree)]);
    await env.pass();
    const closed = { pulls: pulls(), sockets: env.sockets.length, scopes: await pulling(env) };
    env.requests.length = 0;
    await engine.subscribe(tree);
    await env.pass();
    const reopened = { pulls: pulls(), sockets: env.sockets.length, scopes: await pulling(env) };
    assert.deepEqual({ closed, reopened }, { closed: { pulls: 0, sockets: 0, scopes: [] }, reopened: { pulls: 1, sockets: 1, scopes: [tree] } });
  } finally { engine.close(); }
});

test('a tree two products hold open stays pulled until the last of them lets it go, and an unsubscribe before its subscribe resolves closes that holder alone', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servePublicTree(env);
  const engine = await open(env);
  try {
    await Promise.all([engine.subscribe(tree), engine.subscribe(tree)]);
    await engine.unsubscribe(tree);
    const afterFirst = await pulling(env);
    await Promise.all([engine.subscribe(tree), engine.unsubscribe(tree)]);
    const afterRaced = await pulling(env);
    await engine.unsubscribe(tree);
    const afterLast = await pulling(env);
    await engine.unsubscribe(tree);
    const afterUnpaired = await pulling(env);
    await engine.subscribe(tree);
    assert.deepEqual({ afterFirst, afterRaced, afterLast, afterUnpaired, reopened: await pulling(env) },
      { afterFirst: [tree], afterRaced: [tree], afterLast: [], afterUnpaired: [], reopened: [tree] });
  } finally { engine.close(); }
});

test('an anon replica whose last tree is unsubscribed has nothing to pull, and its puller run still ends following it on the live socket', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servePublicTree(env);
  const engine = await open(env);
  try {
    await engine.subscribe(tree);
    await env.pass();
    const socket = env.sockets.at(-1);
    socket.opens();
    const followed = [...socket.sent];

    env.requests.length = 0;
    await engine.unsubscribe(tree);
    await env.pass();
    const sockets = env.sockets.length;
    await env.pass(CONSTANTS.BACKOFF_LIVE_CEILING_MS);
    assert.deepEqual({ followed, sent: socket.sent, held: socket.readyState, opened: env.sockets.length - sockets, asked: said(env).filter((endpoint) => endpoint === 'pull') },
      { followed: [{ op: 'sub', scopes: [tree] }], sent: [{ op: 'sub', scopes: [tree] }, { op: 'unsub', scopes: [tree] }], held: 3, opened: 0, asked: [] });
  } finally { engine.close(); }
});

test('a public tree read signed out goes from the device at a sign-in that leaves the anon replica behind a new one: none of its rows stays at rest', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  servePublicTree(env);
  const engine = await open(env);
  const atRest = async () => (await env.rowsAtRest()).map(({ t }) => t).sort();
  try {
    await engine.subscribe(tree);
    await env.pass();
    const anon = engine.getSnapshot().replica;
    const read = { scopes: Object.keys((await env.device()).activeReplica.confirmed), rows: await atRest() };

    env.transport.account = 'B';
    assert.equal((await signIn(engine, 'B')).complete, true);
    await engine.unsubscribe(tree);
    await env.pass();
    const stored = (await env.device()).replicas.map((replica) => ({ anon: replica.id === anon, state: replica.meta.state,
      scopes: Object.keys(replica.confirmed).filter((scope) => scope === tree), cursors: Object.keys(replica.cursors).filter((scope) => scope === tree), known: replica.known }));
    assert.deepEqual({ read, stored, rows: await atRest() }, {
      read: { scopes: [tree], rows: ['meta'] },
      stored: [{ anon: true, state: 'anon', scopes: [], cursors: [], known: {} }, { anon: false, state: 'bound', scopes: [], cursors: [], known: {} }],
      rows: [],
    });
  } finally { engine.close(); }
});

test('an anon replica forgets the not-found of a tree it may not read once no product holds it open, and keeps one an entry still writes', async () => {
  const env = environment(), denied = 'tree/b_00000001', written = 'tree/b_00000002';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001'), 'tree:b_00000002': treeScope('A', 'b_00000002') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 }),
      row({ t: 'board', id: 'b_00000002', life: ['alive', st(1)], born: st(1), seq: 2 })] },
  }));
  const engine = await open(env);
  const known = async () => (await env.device()).activeReplica.known;
  try {
    await engine.subscribe(denied);
    await engine.subscribe(written);
    await engine.commit(written, [{ op: 'create', t: 'tag', id: 'oak', f: { label: 'Oak' } }]);
    await env.pass();
    const opened = await known();
    env.page.show();
    await env.pass();
    const pulledAgain = await known();
    await engine.unsubscribe(denied);
    await engine.unsubscribe(written);
    await env.pass();
    assert.deepEqual({ opened, pulledAgain, closed: await known(), entries: (await entries(env)).map(({ scope }) => scope) }, {
      opened: { [denied]: 'not-found', [written]: 'not-found' },
      pulledAgain: { [denied]: 'not-found', [written]: 'not-found' },
      closed: { [written]: 'not-found' },
      entries: [written],
    });
  } finally { engine.close(); }
});

test('a bound replica forgets the not-found of another account\'s tree it may not read once it is closed, and keeps the gone of its own dead tree', async () => {
  const env = environment(), denied = 'tree/b_00000001', dead = 'tree/b_00000003';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'acct:B/probe': productScope('B'),
      'tree:b_00000001': treeScope('A', 'b_00000001'), 'tree:b_00000003': treeScope('B', 'b_00000003', { state: 'dead' }) },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })] },
  }));
  const engine = await open(env);
  const known = async () => (await env.device()).activeReplica.known;
  try {
    env.transport.account = 'B';
    assert.equal((await signIn(engine, 'B')).complete, true);
    await engine.subscribe(denied);
    await engine.subscribe(dead);
    await env.pass();
    const opened = await known();
    await engine.unsubscribe(denied);
    await engine.unsubscribe(dead);
    await env.pass();
    assert.deepEqual({ opened, closed: await known(), reopened: await engine.subscribe(dead) }, {
      opened: { [denied]: 'not-found', 'self/overlay/b_00000001': 'not-found', [dead]: 'gone', 'self/overlay/b_00000003': 'gone' },
      closed: { [dead]: 'gone', 'self/overlay/b_00000003': 'gone' },
      reopened: 'gone',
    });
  } finally { engine.close(); }
});

test('an opted act journals in IndexedDB, and its Undo survives a reopen, reports its wait and settles through the reference server', async () => {
  const env = environment(), engine = await openAsA(env);
  const journal = async () => (await env.device()).activeReplica.journal;
  await engine.commit('self/probe', card());
  await env.pass();
  const title = { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } };
  const { outcome: act } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }] }],
    { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: title }] }] }] } });
  await env.pass();
  assert.equal((await journal())[0].sourceEntries[0].attempts[0].outcome, 'ok');

  env.connect(false);
  const requested = await engine.requestInverse(act.gestureId);
  assert.deepEqual([requested.kind, requested.localChanged], ['pending', true]);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.find((record) => record.t === 'card').f.title[0], 'secret');
  engine.close();

  const reopened = await openEngine(env.options);
  await reopened.start();
  await env.pass();
  assert.deepEqual(reopened.readInverseResult(requested.requestId), requested);
  env.connect(true);
  await env.pass();
  assert.deepEqual(reopened.readInverseResult(requested.requestId), { kind: 'settled', requestId: requested.requestId,
    inverseActId: requested.inverseActId, changed: true, appliedCount: 1, skippedCount: 0 });
  assert.equal((await env.device()).activeReplica.confirmedRows('self/probe')[0].f.title[0], 'secret');
  const inverse = env.events.filter(({ name }) => name === 'sync-inverse').map(({ props }) => props);
  assert.equal(inverse.length, 3);
  assert.deepEqual(inverse[0], { outcome: 'pending' });
  assert.deepEqual(Object.keys(inverse[1]).sort(), ['ageMs', 'outcome', 'waiting']);
  assert.deepEqual([inverse[1].outcome, inverse[1].waiting], ['pending', 1]);
  assert.ok(Number.isSafeInteger(inverse[1].ageMs) && inverse[1].ageMs >= 0);
  assert.deepEqual(inverse[2], { outcome: 'settled', applied: 1, skipped: 0 });
  assert.deepEqual(await journal(), []);
  assert.equal(await reopened.releaseReversibleAct(act.gestureId), false);
  reopened.close();
});

test('a tag deleted on another device keeps its dead row\'s seq in IndexedDB, so the Undo of its revival after a reopen applies', async () => {
  const env = environment(), tree = 'tree/b_00000001', oak = { t: 'tag', id: 'oak', born: st(1) };
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ ...oak, life: ['alive', st(1)], f: { label: ['Oak', st(1)] }, seq: 1 })] },
  }));
  const serverOak = () => env.state.rows['tree:b_00000001'][JSON.stringify(['tag', 'oak'])];
  const engine = await openAsA(env);
  await pulling(env);
  assert.deepEqual((await env.device()).activeReplica.confirmedRows(tree).map(({ id }) => id), ['oak']);
  env.state = push({ state: env.state, registry, product, account: 'A', serverNow: env.timers.time, request: { replica: 'rp_0000000000000000000000000000000b',
    account: 'A', ackThrough: 0, intents: [{ n: 1, scope: tree, d: [{ ...oak, life: ['dead', st(2, 0, OTHER)] }] }] } }).state;
  await pulling(env);
  const deathSeq = serverOak().seq;
  assert.deepEqual((await env.device()).activeReplica.confirmedRows(tree), []);
  engine.close();

  const reopened = await open(env);
  const life = { scope: tree, t: 'tag', id: 'oak', slot: { kind: 'life' } };
  const label = { scope: tree, t: 'tag', id: 'oak', slot: { kind: 'field', name: 'label' } };
  const { outcome: act } = await reopened.commitAct([{ scope: tree, changes: [{ op: 'revive', t: 'tag', id: 'oak', f: { label: 'Next' } }] }],
    { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restoreTree',
      targets: [{ target: life, defaultValue: 'dead' }, { target: label, defaultValue: 'Oak' }] }] }] } });
  const [{ sourceEntries: [{ preimages }] }] = (await env.device()).activeReplica.journal;
  assert.deepEqual(preimages.map(({ rowSeq }) => rowSeq), [deathSeq, deathSeq]);
  await env.pass();
  assert.deepEqual([serverOak().life[0], serverOak().f.label[0]], ['alive', 'Next']);

  const requested = await reopened.requestInverse(act.gestureId);
  await env.pass();
  assert.deepEqual(reopened.readInverseResult(requested.requestId), { kind: 'settled', requestId: requested.requestId,
    inverseActId: requested.inverseActId, changed: true, appliedCount: 2, skippedCount: 0 });
  assert.deepEqual([serverOak().life[0], serverOak().f.label[0]], ['dead', 'Oak']);
  assert.deepEqual((await env.device()).activeReplica.confirmedRows(tree), []);
  assert.deepEqual(env.failures, []);
  reopened.close();
});

// The day written and held, its write undone before it went, and that Undo undone: a Redo on a replica that knows no epoch.
async function redoDay(engine) {
  const day = { scope: 'self/probe', t: 'day', id: '2026-11-24' };
  const score = { ...day, slot: { kind: 'field', name: 'score' } };
  const { outcome: act } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'put', t: 'day', id: day.id, f: { score: 5 } }], opts: { hold: true } }],
    { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: score, defaultValue: 0 }] }] }] } });
  const cancelled = await engine.requestInverse(act.gestureId);
  const redo = await engine.requestInverse(cancelled.inverseActId);
  return { day, cancelled, redo };
}

test('a Redo asked signed out on a fresh browser draws the day and waits for an epoch, and goes up once the first pull gives the replica one', async () => {
  const env = environment(), engine = await open(env);
  const { day, cancelled, redo } = await redoDay(engine);
  assert.deepEqual([cancelled.kind, redo.kind, redo.localChanged], ['cancelled', 'pending', true]);

  const pulled = env.transport.hold('pull');
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  await env.pass();
  assert.deepEqual([(await env.device()).activeReplica.meta.serverEpoch, pushes(env).length], [null, 0]);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.find((record) => record.t === 'day').f.score[0], 5);

  pulled.release();
  await env.pass();
  assert.equal((await env.device()).activeReplica.meta.serverEpoch, 'ep-1');
  assert.deepEqual(engine.readInverseResult(redo.requestId), { kind: 'settled', requestId: redo.requestId,
    inverseActId: redo.inverseActId, changed: true, appliedCount: 1, skippedCount: 0 });
  const stored = env.state.rows['acct:A/probe'][JSON.stringify(['day', day.id])];
  assert.deepEqual([stored.life[0], stored.f.score[0]], ['alive', 5]);
  engine.close();
});

// engine.md §7.4: a sender round with nothing to push asks the server nothing and waits for a kick. Every pull hangs
// until released, as the first pull after sign-in may, while the fake clock runs 20 s in rounds of 100 ms.
const senderRounds = {
  'a Redo waiting for an epoch asks nothing, and goes up once the first pull gives the replica one': {
    signedOut: async (engine) => (await redoDay(engine)).redo,
    whilePulling: { hellos: 0, pushes: 0, epoch: null },
    afterPull: { hellos: 1, pushes: 1, epoch: 'ep-1' },
  },
  'an entry held back behind a held put asks nothing during the hold, and both go up once it ends': {
    signedIn: async (engine, env) => {
      // The hello a store says of itself, before its first pull, goes first.
      await env.pass();
      await engine.commit('self/probe', [{ op: 'put', t: 'day', id: '2026-11-24', f: { score: 5 } }], { hold: true });
      await engine.commit('self/probe', [{ op: 'put', t: 'day', id: '2026-11-24', f: { score: 6 } }]);
    },
    whilePulling: { hellos: 1, pushes: 1, epoch: 'ep-1' },
    afterPull: { hellos: 1, pushes: 1, epoch: 'ep-1' },
  },
  'a plain commit goes up once': {
    signedOut: async (engine) => { await engine.commit('self/probe', [{ op: 'put', t: 'day', id: '2026-11-24', f: { score: 5 } }]); },
    whilePulling: { hellos: 1, pushes: 1, epoch: 'ep-1' },
    afterPull: { hellos: 1, pushes: 1, epoch: 'ep-1' },
  },
};
for (const [name, { signedOut, signedIn, whilePulling, afterPull }] of Object.entries(senderRounds)) test(`the sender: ${name}`, async () => {
  const env = environment(), engine = await open(env);
  const redo = await signedOut?.(engine);
  const pulled = env.transport.hold('pull');
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  await signedIn?.(engine, env);
  const hellosAtSignIn = said(env).filter((endpoint) => endpoint === 'hello').length;
  const sent = async () => ({ hellos: said(env).filter((endpoint) => endpoint === 'hello').length - hellosAtSignIn,
    pushes: pushes(env).length, epoch: (await env.device()).activeReplica.meta.serverEpoch });

  for (let at = 0; at < 20_000; at += 100) await env.pass(100);
  assert.deepEqual(await sent(), whilePulling);
  pulled.release();
  for (let at = 0; at < 5_000; at += 100) await env.pass(100);
  assert.deepEqual(await sent(), afterPull);
  if (redo) assert.deepEqual(engine.readInverseResult(redo.requestId), { kind: 'settled', requestId: redo.requestId,
    inverseActId: redo.inverseActId, changed: true, appliedCount: 1, skippedCount: 0 });
  engine.close();
});

// engine.md §7.10: an online sign-out flushes what the sender can send, and the leader's sender round that finds
// nothing ends the flush at once, whichever tab began it and whether the outbox is empty or holds entries the sender
// cannot send yet. Every pull hangs, as the first after sign-in may, so a Redo waiting for an epoch stays at its barrier.
const flushes = {
  'begun by the leader with nothing in the outbox': { signedOut: async () => {}, signsOut: (leader) => leader },
  'begun by another tab while the outbox holds a Redo the sender cannot send until an epoch': { signedOut: redoDay, signsOut: (_leader, other) => other },
};
for (const [name, { signedOut, signsOut }] of Object.entries(flushes)) test(`an online sign-out ends its flush at once, ${name}`, async () => {
  const env = environment(), leader = await open(env);
  await signedOut(leader);
  env.transport.on('pull', () => null);
  env.transport.account = 'A';
  assert.equal((await signIn(leader, 'A')).complete, true);
  const other = await openEngine(env.tab().options);
  await other.start();
  await env.pass();
  const unsent = (await states(env)).filter((state) => state === 'ready').length;

  const begun = env.timers.time;
  const asked = { answered: false };
  const question = signsOut(leader, other).beginSignOut().then(() => { asked.answered = true; });
  while (!asked.answered && env.timers.time - begun < 2 * CONSTANTS.SIGNOUT_FLUSH_MS) await env.pass(20);
  await question;
  assert.ok(env.timers.time - begun <= 200, `the flush ended after ${env.timers.time - begun} ms`);
  assert.deepEqual([(await states(env)).filter((state) => state === 'ready').length, pushes(env).length], [unsent, 0]);
  leader.close(); other.close();
});
