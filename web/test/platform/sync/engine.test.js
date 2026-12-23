import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { BrowserSyncEngine, ReplicaChanged } from '../../../src/platform/sync/engine.js';
import { CommitError } from '../../../../packages/api-contract/sync/reference/client/commit.js';
import { releaseDue } from '../../../../packages/api-contract/sync/reference/client/hold.js';
import { reidentify } from '../../../../packages/api-contract/sync/reference/client/lifecycle.js';
import { nextPush } from '../../../../packages/api-contract/sync/reference/client/sender.js';
import { Cursor, bodyBytes } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { scopeDigest } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { hashText } from '../../../src/platform/sync/core/encoding.js';
import { IndexedDBStore, STORE_VERSION } from '../../../src/platform/sync/store.js';
import { jcs, sameJson } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { environment, leading, until, tick } from './fakes.js';
import { signIn } from './signIn.js';
import { OTHER, overlayScope, product, productScope, registry, row, serverState, st, treeScope } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { Device, Replica } from '../../../../packages/api-contract/sync/reference/client/replica.js';

const card = (id = 'card0001') => [{ op: 'create', t: 'card', id, f: { title: 'secret' } }];
const readyHello = (env) => {
  const now = env.timers.time;
  const reading = { wall: now, mono: now, boot: 'test' };
  return { response: { status: 200, body: { as: env.transport.account, epoch: 'ep-1', serverTime: now,
    registry: env.options.registry.name, schema: env.options.registry.version, minSchema: env.options.registry.minVersion } }, timing: { send: reading, recv: reading } };
};
const peer = async (env) => { const engine = await BrowserSyncEngine.open(env.options); await engine.start(); return engine; };
// The reference server's hello, naming the registry `served()` serves.
const helloNaming = (env, served) => {
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, body) => {
    if (endpoint !== 'hello') return request(endpoint, body);
    env.requests.push({ endpoint, request: body });
    const now = env.timers.time;
    const reading = { wall: now, mono: now, boot: 'test' };
    const { status, body: answer } = hello({ state: env.state, registry: env.options.registry, account: env.transport.account, serverTime: now });
    return { response: { status, body: { ...answer, registry: served() } }, timing: { send: reading, recv: reading } };
  };
};
// The engine leads and has asked the server nothing: the hello its start owes is still to be said.
const openUngreeted = async (env) => {
  const engine = await BrowserSyncEngine.open(env.options);
  engine.observe('self/probe');
  await engine.start();
  await until(() => engine.leader);
  return engine;
};
// The engine leads and the server has named its registry, so whatever the test asks next goes at once.
const open = async (env) => {
  const engine = await openUngreeted(env);
  await leading(engine);
  env.requests.length = 0;
  return engine;
};

test('source10 retains exact ready work against server8 and delivers once after a fresh10 hello', async () => {
  const env = environment();
  const spec = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/sync/probe.registry.json', import.meta.url), 'utf8'));
  env.options.registry = new Registry({ ...spec, version: 10, minVersion: 10 });
  let advertised = 8;
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, ...args) => {
    const result = await request(endpoint, ...args);
    if (endpoint === 'hello') Object.assign(result.response.body, { schema: advertised, minSchema: 4 });
    return result;
  };
  const engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const before = structuredClone(engine.device.activeReplica.entries());
  const next = engine.device.activeReplica.meta.nextN;
  await engine.send();
  assert.deepEqual(engine.device.activeReplica.entries(), before);
  assert.equal(engine.device.activeReplica.meta.nextN, next);
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  advertised = 10;
  for (let attempt = 0; attempt < 3 && !env.requests.some(({ endpoint }) => endpoint === 'push'); attempt++) {
    env.timers.advance(60_000);
    await engine.send(); await until(() => !engine.sending);
  }
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 1);
  assert.equal(engine.device.activeReplica.entries()[0].state, 'acked');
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
  let minimum = null;
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, ...args) => {
    const result = await request(endpoint, ...args);
    if (endpoint === 'hello' && minimum !== null) result.response.body.minSchema = minimum;
    return result;
  };
  const older = await open(env);
  env.transport.account = 'A'; await signIn(older, 'A'); await until(() => older.leader);
  await older.pull();
  minimum = current.version;
  await older.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0000', f: { title: 'New', mood: 'glad' } }]);
  await older.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'Kept', mood: 'calm' } }]);
  await older.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0001', f: { mood: 'glad' } }]);
  await older.send(); await until(() => !older.sending);
  assert.equal(older.upgradeRequired, true);
  assert.deepEqual(env.requests.filter(({ endpoint }) => endpoint === 'push'), []);
  older.close();

  env.options.registry = current;
  const engine = await open(env);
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
  env.state = new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') },
    rows: { 'acct:A/probe': [row({ t: 'card', id: 'card0000', life: ['alive', st(1)], born: st(1), f: { title: ['Old', st(1)] }, seq: 1 })] } }));
  env.transport.response = (endpoint, request) => {
    const now = env.timers.time, account = env.transport.account, reading = { wall: now, mono: now, boot: 'test' };
    if (endpoint === 'hello') return { response: hello({ state: env.state, registry: newer, account, serverTime: now }), timing: { send: reading, recv: reading } };
    const out = (endpoint === 'push' ? push : pull)({ state: env.state, registry: newer, product, account, request, serverNow: now });
    env.state = out.state;
    return { response: out.response, timing: { send: reading, recv: reading } };
  };
  const leader = await open(env);
  env.transport.account = 'A'; await signIn(leader, 'A'); await until(() => leader.leader);
  await leader.pull();
  const newerTab = await BrowserSyncEngine.open({ ...env.options, registry: newer });
  try {
    await newerTab.start();
    assert.deepEqual([leader.leader, newerTab.leader === true], [true, false]);
    await newerTab.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'Kept', aside: 'calm' } }]);
    await newerTab.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0000', f: { aside: 'glad' } }]);
    await leader.send(); await until(() => !leader.sending);
    const pushed = env.requests.filter(({ endpoint }) => endpoint === 'push').flatMap(({ request }) => request.intents);
    const values = (f) => Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value]));
    assert.deepEqual(pushed.map(({ d }) => d.map(({ id, f }) => [id, values(f)])), [[['card0001', { title: 'Kept', aside: 'calm' }]], [['card0000', { aside: 'glad' }]]]);
    const cards = env.state.toJSON().rows['acct:A/probe'].filter(({ t }) => t === 'card').map(({ id, f }) => [id, f.aside?.[0]]);
    assert.deepEqual(cards, [['card0000', 'glad'], ['card0001', 'calm']]);
    assert.deepEqual(env.failures, []);
  } finally { newerTab.close(); leader.close(); }
});

test('only a 200 hello says the app is too old by its minSchema', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, ...args) => {
    const result = await request(endpoint, ...args);
    if (endpoint === 'hello') result.response = { status: 503, body: { minSchema: 99 } };
    return result;
  };
  await engine.send(); await until(() => !engine.sending);
  assert.equal(engine.upgradeRequired, false);
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  env.transport.request = async (endpoint, ...args) => {
    const result = await request(endpoint, ...args);
    if (endpoint === 'hello') result.response.body.minSchema = 99;
    return result;
  };
  env.timers.advance(60_000);
  await engine.send(); await until(() => !engine.sending);
  assert.equal(engine.upgradeRequired, true);
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  engine.close();
});

test('a started engine says only hello until one names its registry; one naming another stops the whole store, filed once, until a retry names it', async () => {
  const env = environment();
  env.transport.account = 'A';
  let served = 'probe';
  helloNaming(env, () => served);
  const signedIn = await open(env);
  await signIn(signedIn, 'A');
  signedIn.close();

  served = 'windmill';
  const engine = await BrowserSyncEngine.open(env.options);
  engine.observe('self/probe');
  await engine.commit('self/probe', card());
  env.requests.length = 0;
  await engine.start();
  await until(() => engine.leader);
  const said = [];
  env.timers.advance(0);
  await until(() => engine.getSnapshot().registryStop !== null);
  said.push(env.requests.map(({ endpoint }) => endpoint));

  // A hello the backoff let through would be reading the store by now.
  env.timers.advance(400);
  await until(() => !engine.gate.greeting);
  said.push(env.requests.map(({ endpoint }) => endpoint));

  env.timers.advance(100);
  await until(() => env.requests.length === 2 && !engine.gate.greeting);
  said.push(env.requests.map(({ endpoint }) => endpoint));

  engine.setOnline(false);
  engine.setOnline(true);
  env.timers.advance(0);
  await until(() => env.requests.length === 3 && !engine.gate.greeting);
  said.push(env.requests.map(({ endpoint }) => endpoint));

  engine.setVisible(false);
  engine.setVisible(true);
  env.timers.advance(0);
  await until(() => env.requests.length === 4 && !engine.gate.greeting);
  said.push(env.requests.map(({ endpoint }) => endpoint));

  assert.deepEqual({ said, stop: engine.getSnapshot().registryStop, filed: env.failures }, {
    said: [['hello'], ['hello'], ['hello', 'hello'], ['hello', 'hello', 'hello'], ['hello', 'hello', 'hello', 'hello']],
    stop: { stopped: 'registry-mismatch', expected: 'probe', served: 'windmill' },
    filed: ['registry'],
  });

  served = 'probe';
  env.timers.advance(60_000);
  await until(() => engine.getSnapshot().registryStop === null);
  await until(() => {
    env.timers.advance(0);
    return env.requests.some(({ endpoint }) => endpoint === 'push') && !engine.sending;
  });
  const pushed = env.requests.filter(({ endpoint }) => endpoint === 'push').flatMap(({ request }) => request.intents).map(({ d }) => d.map(({ id }) => id));

  assert.deepEqual({ stop: engine.getSnapshot().registryStop, pushed, filed: env.failures },
    { stop: null, pushed: [['card0001']], filed: ['registry'] });
  engine.close();
});

test('a signed-out store that holds no tree open asks the server nothing, and says its hello as it opens one', async () => {
  const env = environment();
  helloNaming(env, () => 'probe');
  const engine = await openUngreeted(env);
  const said = () => env.requests.map(({ endpoint }) => endpoint);

  await engine.commit('self/probe', card());
  engine.setOnline(false);
  engine.setOnline(true);
  engine.setVisible(false);
  engine.setVisible(true);
  env.timers.advance(60_000);
  await engine.write(null, () => {});
  const alone = said();

  await engine.subscribe('tree/b_00000001');
  await until(() => { env.timers.advance(0); return said().includes('pull') && !engine.pulling; });
  assert.deepEqual({ alone, opened: said(), filed: env.failures }, { alone: [], opened: ['hello', 'pull'], filed: [] });
  engine.close();
});

test('a cookie no live session holds costs a signed-out store nothing: its hello and its pull go without it, and only a sign-in\'s question sends it', async () => {
  const env = environment();
  helloNaming(env, () => 'probe');
  const served = env.transport.request;
  const answers = [];
  env.transport.request = async (endpoint, request, options) => {
    const answer = await served(endpoint, request, options);
    if (!options.anonymous) answer.response = { status: 401, body: { error: 'unauthenticated', as: null } };
    answers.push(`${endpoint} ${options.anonymous ? 'alone' : 'with the cookie'} ${answer.response.status}`);
    return answer;
  };
  const engine = await openUngreeted(env);

  await engine.subscribe('tree/b_00000001');
  await until(() => { env.timers.advance(0); return answers.some((answer) => answer.startsWith('pull')) && !engine.pulling; });
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });
  await engine.commit('self/probe', card());
  const asked = await engine.askSignIn('ses_first');

  assert.deepEqual({ answers, asked, filed: env.failures },
    { answers: ['hello alone 200', 'pull alone 200', 'hello with the cookie 401'], asked: { failed: true }, filed: ['auth'] });
  engine.close();
});

test('the hello the sender says before a push stops the whole store as the gate\'s own does', async () => {
  const env = environment();
  env.transport.account = 'A';
  let served = 'probe';
  helloNaming(env, () => served);
  const engine = await open(env);
  await signIn(engine, 'A');
  await until(() => { env.timers.advance(0); return !engine.gate.holds(); });

  served = 'windmill';
  await engine.commit('self/probe', card());
  env.requests.length = 0;
  await engine.send();
  await until(() => !engine.sending);

  assert.deepEqual({ sent: env.requests.map(({ endpoint }) => endpoint).filter((endpoint) => endpoint !== 'pull'), stop: engine.getSnapshot().registryStop, filed: env.failures }, {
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
  const leader = await openUngreeted(env);
  await leader.subscribe('tree/b_00000001');
  env.timers.advance(0);
  await until(() => leader.getSnapshot().registryStop !== null);
  const follower = await BrowserSyncEngine.open({ ...env.options, newActor: () => 'r_bbbbbbbbbbbb' });
  await follower.start();

  env.timers.advance(60_000);
  await until(() => follower.getSnapshot().registryStop !== null);
  env.timers.advance(60_000);
  await until(() => env.requests.length === 3 && !leader.gate.greeting);
  const stopped = [leader, follower].map((engine) => engine.getSnapshot().registryStop);
  const filed = [...env.failures];

  served = 'probe';
  env.timers.advance(60_000);
  await until(() => follower.getSnapshot().registryStop === null);

  const hellos = env.requests.filter(({ endpoint }) => endpoint === 'hello').length;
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
  const newer = engine.store.database.version + 1;
  await new Promise((resolve, reject) => {
    const request = env.indexedDB.open(env.options.storeName.database(), newer);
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

test('a delayed hello cannot number work after the account credential generation changes', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const before = structuredClone(engine.device.activeReplica.entries());
  let complete;
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, ...args) => {
    const result = await request(endpoint, ...args);
    if (endpoint === 'hello') return new Promise((resolve) => { complete = () => resolve(result); });
    return result;
  };
  const sending = engine.send();
  await until(() => complete);
  await engine.write(null, (device) => { device.meta.authGeneration = (device.meta.authGeneration ?? 0) + 1; });
  complete(); await sending;
  assert.deepEqual(engine.device.activeReplica.entries(), before);
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  engine.close();
});

test('a delayed hello cannot number work after the local server epoch changes', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A');
  await engine.commit('self/probe', card());
  const before = structuredClone(engine.device.activeReplica.entries());
  const next = engine.device.activeReplica.meta.nextN;
  let complete;
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, ...args) => {
    const result = await request(endpoint, ...args);
    if (endpoint === 'hello') return new Promise((resolve) => { complete = () => resolve(result); });
    return result;
  };
  const sending = engine.send();
  await until(() => complete);
  await engine.write(null, (device) => { device.activeReplica.meta.serverEpoch = 'ep-2'; });
  complete(); await sending;
  assert.deepEqual(engine.device.activeReplica.entries(), before);
  assert.equal(engine.device.activeReplica.meta.nextN, next);
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  env.transport.request = request;
  await engine.send();
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 1);
  engine.close();
});

test('offline reload boots confirmed views and held work entirely from IndexedDB without network', async () => {
  const env = environment();
  let engine = await BrowserSyncEngine.open(env.options);
  const result = await engine.commit('self/probe', card(), { hold: true });
  const expected = engine.observe('self/probe').getSnapshot();
  engine.close();
  env.options.navigator.onLine = false;
  env.transport.request = () => assert.fail('offline boot used network');
  engine = await BrowserSyncEngine.open(env.options);
  assert.deepEqual(engine.observe('self/probe').getSnapshot(), expected);
  assert.equal(engine.device.activeReplica.entry(result.localIds[0]).state, 'held');
  await engine.start();
  assert.equal(engine.device.activeReplica.entry(result.localIds[0]).state, 'ready');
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
  let engine = await BrowserSyncEngine.open(env.options);
  await engine.store.transact((device) => { device.activeReplica.notices.push(...structuredClone(stored)); });
  engine.close();

  engine = await BrowserSyncEngine.open(env.options);
  try {
    const notices = engine.observeNotices('probe');
    const tree = engine.observe('tree/b_00000001');
    assert.deepEqual({ product: notices.getSnapshot().notices, tree: tree.getSnapshot().notices, reports },
      { product: [kept], tree: [kept], reports: [] });
    await engine.commit('self/probe', card());
    await engine.commit('self/probe', card('card0002'));
    assert.equal(await engine.dismissNotice('notice:g2/0'), false);
    const { device } = await engine.store.read([]);
    assert.deepEqual({ stored: device.activeReplica.notices, reports }, { stored, reports: [['storage', { reads_failed: '3', rails: 'test' }]] });
  } finally { engine.close(); }
});

test('an outgrown orphan whose origin notice is gone ends with a notice of its own holding its held-back edit, and the sender goes on to push the work behind it', async () => {
  const env = environment();
  env.options.limits = { PUSH_MAX_BYTES: 1500 };
  const engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const created = { t: 'card', id: 'card0009', born: st(900), life: ['alive', st(900)], f: { body: ['x'.repeat(2000), st(900)], title: ['Nine', st(900)] } };
  const edited = { t: 'card', id: 'card0009', born: st(900), f: { title: ['Ninth', st(901)] } };
  await engine.write(null, (device) => {
    const replica = device.activeReplica;
    const entry = (k, d, extra) => ({ localId: `g${k}/0`, gestureId: `g${k}`, lineage: replica.meta.lineage, scope: 'self/probe',
      state: 'ready', commitOrder: k, releaseAt: 0, stamp: st(892 + k), intent: { scope: 'self/probe', d, gestureId: `g${k}` }, ...extra });
    replica.outbox.push(entry(8, [created], { orphanOf: 'g7/0' }), entry(9, [edited]));
  });
  await engine.commit('self/probe', card('card0005'));
  const pushes = () => env.requests.filter(({ endpoint }) => endpoint === 'push');
  for (let round = 0; round < 3 && pushes().length === 0; round++) {
    env.timers.advance(300_000);
    await until(() => !engine.sending);
    await engine.send(); await until(() => !engine.sending);
  }
  const { device } = await engine.store.read([]);
  const replica = device.activeReplica;
  assert.deepEqual({
    failures: env.failures,
    pushed: pushes().map(({ request }) => request.intents.flatMap(({ d }) => d.map(({ id }) => id))),
    notices: replica.notices.map(({ id, code, content }) => ({ id, code, content: sameJson(content, { d: [created], dependents: [{ d: [edited], scope: 'self/probe' }] }) })),
    outbox: replica.outbox.map(({ state }) => state),
  }, {
    failures: ['orphan-origin-gone'],
    pushed: [['card0005']],
    notices: [{ id: 'notice:g8/0', code: 'too-large', content: true }],
    outbox: ['acked'],
  });
  engine.close();
});

test('durable commits publish stable React snapshots; exceptions publish no partial view', async () => {
  const env = environment(), engine = await BrowserSyncEngine.open(env.options);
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
  const env = environment(), engine = await BrowserSyncEngine.open(env.options);
  const refusal = new Error('the product refuses this');
  await assert.rejects(engine.commit('self/probe', () => { throw refusal; }), (error) => error === refusal);
  await assert.rejects(engine.commit('self/probe', [{ op: 'nope', t: 'card', id: 'card0002' }]),
    (error) => error instanceof CommitError && error.kind === 'malformed');
  const bug = new TypeError('a step broke');
  await assert.rejects(engine.write(null, () => { throw bug; }), (error) => error === bug);
  assert.deepEqual(env.failures, []);
  const quota = new DOMException('quota', 'QuotaExceededError');
  engine.store.transact = () => Promise.reject(quota);
  await assert.rejects(engine.commit('self/probe', card('card0003')),
    (error) => error instanceof CommitError && error.kind === 'store' && error.cause === quota);
  assert.deepEqual(env.failures, ['storage']);
  engine.close();
});

test('the engine’s own release, which no caller hears, reports its broken step as storage, and a store failure once', async () => {
  const env = environment(), engine = await open(env);
  const entries = Replica.prototype.entries;
  const releaseDue = async (failures) => {
    env.timers.tasks.get(engine.holdTimer).callback();
    await until(() => env.failures.length === failures);
    for (let turn = 0; turn < 20; turn++) await tick();
  };
  try {
    await engine.commit('self/probe', card('card0001'), { hold: true });
    Replica.prototype.entries = function () { throw new TypeError('a release broke'); };
    await releaseDue(1);
    Replica.prototype.entries = entries;
    assert.deepEqual(env.failures, ['storage']);
    await engine.commit('self/probe', card('card0002'), { hold: true });
    const quota = new DOMException('quota', 'QuotaExceededError');
    engine.store.transact = () => Promise.reject(quota);
    await releaseDue(2);
    assert.deepEqual(env.failures, ['storage', 'storage']);
  } finally { Replica.prototype.entries = entries; engine.close(); }
});

// A bundle of the version before meets the store this one upgraded; this bundle's own upgrade of a store aborts. Each
// open fails reporting its own operation once, and the store keeps what it held.
test('an aborted upgrade reports store-upgrade and a bundle older than the store store-version, each once, and the store keeps its work', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card('card0001'));
  const expected = (await engine.store.read()).device.toJSON();
  engine.close();

  const aborted = { open(name) {
    const request = env.indexedDB.open(name, STORE_VERSION + 1);
    request.addEventListener('upgradeneeded', () => { request.transaction.abort(); });
    return request;
  } };
  await assert.rejects(BrowserSyncEngine.open({ ...env.options, indexedDB: aborted }), (error) => error.operation === 'store-upgrade');
  assert.deepEqual(env.failures, ['store-upgrade']);

  await new Promise((resolve, reject) => {
    const request = env.indexedDB.open(env.options.storeName.database(), STORE_VERSION + 1);
    request.onsuccess = () => { request.result.close(); resolve(); };
    request.onerror = () => reject(request.error);
  });
  await assert.rejects(BrowserSyncEngine.open(env.options), (error) => error.operation === 'store-version');
  assert.deepEqual(env.failures, ['store-upgrade', 'store-version']);

  const kept = await IndexedDBStore.open({ indexedDB: env.indexedDB, keyRange: env.options.keyRange, name: env.options.storeName,
    version: STORE_VERSION + 1, newReplicaId: env.options.newReplicaId });
  assert.deepEqual((await kept.read()).device.toJSON(), expected);
  kept.close();
});

test('dismissing a notice the active replica does not hold answers false, changes nothing and reports nothing', async () => {
  const env = environment(), engine = await open(env);
  const before = (await engine.store.read()).device.toJSON();
  const revision = engine.revision;
  assert.equal(await engine.dismissNotice('notice:gone/0'), false);
  assert.deepEqual({ device: (await engine.store.read()).device.toJSON(), revision: engine.revision, failures: env.failures },
    { device: before, revision, failures: [] });
  engine.close();
});

test('a store failure while sending or pulling reports storage once and never as transport', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const transact = engine.store.transact.bind(engine.store), quota = new DOMException('quota', 'QuotaExceededError');
  engine.store.transact = (change, options) => (options?.readonly ? transact(change, options) : Promise.reject(quota));
  await engine.send();
  engine.kickPull(); await engine.pull();
  assert.deepEqual(env.failures, ['storage', 'storage']);
  engine.close();
});

test('a product hook that throws while a push result applies reports hook, never transport, and the push goes again', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  engine.onPushResult = () => { throw new Error('a product bug'); };
  await engine.send(); await until(() => !engine.sending);
  assert.deepEqual({ failures: env.failures, states: engine.device.activeReplica.entries().map(({ state }) => state) },
    { failures: ['hook'], states: ['sent'] });
  engine.onPushResult = () => {};
  const sent = () => engine.device.activeReplica.entries().filter(({ state }) => state === 'sent').length;
  for (let attempt = 0; attempt < 3 && sent() > 0; attempt++) {
    env.timers.advance(300_000);
    await until(() => !engine.sending);
    await engine.send(); await until(() => !engine.sending);
  }
  assert.deepEqual({ failures: env.failures, sent: sent(), pushes: env.requests.filter(({ endpoint }) => endpoint === 'push').length },
    { failures: ['hook'], sent: 0, pushes: 2 });
  engine.close();
});

// engine.md §7.7: an acknowledged command whose write map joined board b_00000001 to b_00000002 predicted a tag in the
// joined board's tree that no receipt stamped, so it waits for that tree's pull.
const joinedTree = 'tree/b_00000002';
async function waitingOnAJoin(env) {
  const engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.write(null, (device) => {
    const replica = device.activeReplica;
    replica.meta.serverEpoch = 'ep-1';
    replica.outbox.push({ localId: 'g9/0', gestureId: 'g9', lineage: replica.meta.lineage, scope: 'self/probe', state: 'acked',
      commitOrder: 1, releaseAt: 0, stamp: st(100), n: 1, resultEpoch: 'ep-1',
      intent: { scope: 'self/probe', cmd: { name: 'probe.plant', args: {} }, d: [], gestureId: 'g9' },
      writeTargets: [{ t: 'board', from: 'b_00000001', id: 'b_00000002' }],
      predictions: [{ scope: joinedTree, resultSeq: 4, d: [{ t: 'tag', id: 'tag00001', born: st(100), life: ['alive', st(100)], f: {} }] }] });
  });
  return engine;
}

test('a joined scope pulled alone that the server keeps failing while it answers the rest is released at JOINED_PULL_FAULT_MS, reported as joined once', async () => {
  const env = environment(), engine = await waitingOnAJoin(env);
  const serve = env.transport.request;
  env.transport.request = async (endpoint, request) => endpoint === 'pull' && request.scopes.some(({ scope }) => scope === joinedTree)
    ? (env.requests.push({ endpoint, request }), { response: { status: 500, body: { error: 'internal' } }, timing: {} })
    : serve.call(env.transport, endpoint, request);
  // The joined scope takes turns with the rest, so a pull of `target` may take a round more.
  const pullOf = async (target) => {
    for (let round = 0; round < 5; round++) {
      await until(() => !engine.pulling); engine.kickPull([target]); await engine.pull(); await until(() => !engine.pulling);
      if (env.requests.at(-1).request.scopes.some(({ scope }) => scope === target)) return;
    }
    throw new Error(`${target} was never pulled`);
  };
  const outbox = () => engine.device.activeReplica.entries().map(({ localId }) => localId);
  await pullOf(joinedTree);
  await pullOf('self/probe');
  env.timers.advance(299_999);
  await pullOf(joinedTree);
  assert.deepEqual({ failures: env.failures, outbox: outbox() }, { failures: [], outbox: ['g9/0'] });
  env.timers.advance(1);
  await pullOf(joinedTree);
  assert.deepEqual({ failures: env.failures, outbox: outbox() }, { failures: ['joined'], outbox: [] });
  const named = env.requests.filter(({ endpoint, request }) => endpoint === 'pull' && request.scopes.some(({ scope }) => scope === joinedTree));
  assert.deepEqual([...new Set(named.map(({ request }) => request.scopes.length))], [1], 'the joined scope is pulled alone');
  engine.close();
});

test('a joined scope whose pulls fail while the whole server answers 503 is never released', async () => {
  const env = environment(), engine = await waitingOnAJoin(env);
  env.transport.response = async () => ({ response: { status: 503, body: { error: 'unavailable', retryAfterMs: 0 } }, timing: {} });
  for (let minute = 0; minute <= 10; minute++) {
    await until(() => !engine.pulling);
    engine.kickPull([joinedTree]); await engine.pull();
    env.timers.advance(60_000);
  }
  await until(() => !engine.pulling);
  assert.ok(env.requests.some(({ endpoint, request }) => endpoint === 'pull' && request.scopes.length === 1 && request.scopes[0].scope === joinedTree),
    'the joined scope takes its turn beside the failing rest');
  assert.deepEqual({ failures: env.failures, outbox: engine.device.activeReplica.entries().map(({ localId }) => localId) },
    { failures: [], outbox: ['g9/0'] });
  engine.close();
});

test('a burst of writes in one minute never starves the transport failure that follows it', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  for (let n = 0; n < 40; n++) await engine.commit('self/probe', [{ op: 'put', t: 'day', id: `2026-10-${String(n % 28 + 1).padStart(2, '0')}`, present: true, f: { score: n % 11 } }]);
  assert.ok(env.events.filter(({ name }) => name === 'sync-writer').length > 0);
  env.transport.request = async () => { throw new Error('offline'); };
  await engine.send();
  assert.deepEqual(env.failures, ['transport']);
  engine.close();
});

test('an observation lives while a hold is unreleased: a released hold hears nothing more, and the last release drops the scope', async () => {
  const env = environment(), engine = await open(env), tree = 'tree/b_00000001';
  const tag = (id, seq) => row({ t: 'tag', id, life: ['alive', st(seq)], born: st(seq), seq });
  const store = (id, seq) => engine.write(null, (device) => device.activeReplica.putConfirmed(tree, tag(id, seq)), [tree]);
  try {
    const first = engine.observe(tree), second = engine.observe(tree);
    const heard = [0, 0];
    first.subscribe(() => heard[0]++);
    second.subscribe(() => heard[1]++);
    await store('oak', 1);
    assert.ok(heard[0] > 0 && heard[1] > 0);
    first.release(); first.release();
    const [before, other] = heard;
    await store('ash', 2);
    assert.equal(heard[0], before);
    assert.ok(heard[1] > other);
    assert.deepEqual(second.getSnapshot().drawn.map(({ id }) => id), ['ash', 'oak']);
    assert.equal(engine.views.has(tree), true);
    second.release();
    assert.equal(engine.views.has(tree), false);
    const silent = [...heard];
    await store('elm', 3);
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
  const engine = await open(env);
  try {
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    for (let round = 0; round < 3; round++) { engine.kickPull(); await engine.pull(); }
    assert.equal(engine.views.has(tree), false);
    const view = engine.observe(tree).getSnapshot();
    assert.deepEqual({ loaded: view.loaded, drawn: view.drawn.map(({ id }) => id) }, { loaded: true, drawn: ['ash', 'elm', 'oak'] });
  } finally { engine.close(); }
});

test('the engine snapshot says the connection: offline from the browser, unreachable after a request failed, online once one answers, in every tab', async () => {
  const env = environment(), engine = await open(env), other = await peer(env);
  try {
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    const told = [];
    engine.observeEngine(() => told.push(engine.getSnapshot().connection));
    assert.equal(engine.getSnapshot().connection, 'online');
    const request = env.transport.request.bind(env.transport);
    env.transport.request = async () => { throw new Error('offline'); };
    engine.kickPull(); await engine.pull();
    assert.equal(engine.getSnapshot().connection, 'unreachable');
    await until(() => other.getSnapshot().connection === 'unreachable');
    env.transport.request = async (endpoint, body) => (endpoint === 'pull' ? { response: { status: 503, body: { retryAfterMs: 0 } }, timing: {} } : request(endpoint, body));
    engine.pullWait.until = 0; engine.kickPull(); await engine.pull();
    assert.equal(engine.getSnapshot().connection, 'unreachable');
    env.transport.request = request;
    engine.pullWait.until = 0; engine.kickPull(); await engine.pull();
    assert.equal(engine.getSnapshot().connection, 'online');
    await until(() => other.getSnapshot().connection === 'online');
    engine.setOnline(false);
    assert.equal(engine.getSnapshot().connection, 'offline');
    engine.setOnline(true);
    assert.equal(engine.getSnapshot().connection, 'online');
    assert.deepEqual(told.filter((state, index) => state !== told[index - 1]), ['unreachable', 'online', 'offline', 'online']);
  } finally { other.close(); engine.close(); }
});

test('an observation names the drawn records an outbox entry still changes and counts its scope\'s entries by state', async () => {
  const env = environment(), engine = await open(env);
  try {
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    const view = engine.observe('self/probe');
    await engine.commit('self/probe', card('card0001'), { hold: true });
    await engine.commit('self/probe', card('card0002'));
    let snapshot = view.getSnapshot();
    assert.deepEqual(snapshot.pending.map(({ id }) => id), ['card0001', 'card0002']);
    assert.ok(snapshot.pending.every((record, index) => record === snapshot.drawn[index]));
    assert.deepEqual(snapshot.outbox, { held: 1, ready: 1, sent: 0, acked: 0 });
    await engine.release(engine.device.activeReplica.entries().find((entry) => entry.state === 'held').localId);
    await engine.send(); await until(() => !engine.sending);
    assert.deepEqual(view.getSnapshot().outbox, { held: 0, ready: 0, sent: 0, acked: 2 });
    engine.kickPull(); await engine.pull();
    snapshot = view.getSnapshot();
    assert.deepEqual(snapshot.pending, []);
    assert.deepEqual(snapshot.outbox, { held: 0, ready: 0, sent: 0, acked: 0 });
    assert.deepEqual(snapshot.drawn.map(({ id, seq }) => [id, typeof seq]), [['card0001', 'number'], ['card0002', 'number']]);
  } finally { engine.close(); }
});

test('undo offers are the held gestures, each with its own deadline and records, until undone or released', async () => {
  const env = environment(), engine = await BrowserSyncEngine.open(env.options);
  const observation = engine.observe('self/probe');
  const first = await engine.commit('self/probe', card('card0001'), { hold: true });
  env.timers.advance(4000);
  const second = await engine.commit('self/probe', card('card0002'), { hold: true });
  await engine.commit('self/probe', card('card0003'));
  const gesture = (result) => engine.device.activeReplica.entry(result.localIds[0]).gestureId;
  assert.deepEqual(observation.getSnapshot().undoOffers, [
    { id: gesture(first), releaseAt: 1000 + 9000, records: [{ t: 'card', id: 'card0001' }] },
    { id: gesture(second), releaseAt: 5000 + 9000, records: [{ t: 'card', id: 'card0002' }] },
  ]);
  assert.equal(await engine.undo(gesture(second)), true);
  assert.deepEqual(observation.getSnapshot().undoOffers.map((offer) => offer.id), [gesture(first)]);
  await engine.write('sync-release', (device, ctx) => releaseDue(device.activeReplica, engine.registry, ctx.ended, 1000 + 9000));
  assert.deepEqual(observation.getSnapshot().undoOffers, []);
  engine.close();
});

test('the first tab releases held work; a second tab preserves the current Undo window', async () => {
  const env = environment(), a = await open(env);
  const result = await a.commit('self/probe', card(), { hold: true });
  const b = await BrowserSyncEngine.open(env.options);
  await b.start();
  await tick();
  assert.equal(b.device.activeReplica.entry(result.localIds[0]).state, 'held');
  assert.equal(await b.undo(a.device.activeReplica.entry(result.localIds[0]).gestureId), true);
  await until(() => a.device.activeReplica.outbox.length === 0);
  a.close(); await until(() => b.leader); b.close();
});

test('same-account refreshes preserve holds until Undo or their original deadline', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const first = await engine.commit('self/probe', card(), { hold: true });
  const held = engine.device.activeReplica.entry(first.localIds[0]);
  const deadline = held.releaseAt;
  for (let n = 0; n < 3; n++) {
    assert.equal((await signIn(engine, 'A')).complete, true);
    await engine.send();
    assert.equal(engine.device.activeReplica.entry(first.localIds[0]).state, 'held');
    assert.equal(engine.device.activeReplica.entry(first.localIds[0]).releaseAt, deadline);
  }
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  assert.equal(await engine.undo(held.gestureId), true);
  const second = await engine.commit('self/probe', card('card0002'), { hold: true });
  env.timers.advance(engine.device.activeReplica.entry(second.localIds[0]).releaseAt - env.timers.time - 1);
  await signIn(engine, 'A'); await engine.send();
  assert.equal(engine.device.activeReplica.entry(second.localIds[0]).state, 'held');
  env.timers.advance(1);
  await until(() => engine.device.activeReplica.entry(second.localIds[0]).state === 'ready');
  await engine.send();
  assert.equal(engine.device.activeReplica.entry(second.localIds[0]).state, 'acked');
  engine.close();
});

function lifecycle(env) {
  env.options.window = new EventTarget();
  env.options.document = Object.assign(new EventTarget(), { visibilityState: 'visible' });
  return (type) => env.options.window.dispatchEvent(Object.assign(new Event(type), { persisted: true }));
}

test('persisted restore reopens storage and coordination and retains observations and listeners', async () => {
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  const observation = engine.observe('self/probe'), events = [], seen = [];
  observation.subscribe(() => seen.push(observation.getSnapshot()));
  engine.onEvent((event) => events.push(event.event));
  const oldStore = engine.store, oldCoordination = engine.coordination;
  dispatch('pagehide');
  assert.equal(engine.closed, true);
  assert.equal(oldStore.closed, true);
  assert.equal(oldCoordination.closed, true);
  const writer = await BrowserSyncEngine.open({ ...env.options, window: null, document: null });
  await writer.start();
  await writer.commit('self/probe', card());
  env.options.navigator.onLine = false;
  dispatch('pageshow'); await engine.restoring;
  assert.equal(engine.closed, false);
  assert.equal(engine.online, false);
  assert.equal(engine.observe('self/probe').getSnapshot(), observation.getSnapshot());
  assert.equal(observation.getSnapshot().drawn[0].id, 'card0001');
  assert.equal(seen.at(-1), observation.getSnapshot());
  assert.deepEqual(events, ['suspended', 'restored']);
  writer.close(); await until(() => engine.leader);
  await engine.commit('self/probe', card('card0002'));
  assert.equal(observation.getSnapshot().drawn.length, 2);
  engine.close();
});

test('a tab opened behind another with no connection hears both change while its store opens: it leads, and ends the session it owes', async () => {
  const env = environment();
  lifecycle(env);
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); };
  const before = await open(env);
  env.transport.account = 'A';
  await signIn(before, 'A');
  const { id } = before.device.meta.session;
  before.setOnline(false);
  await before.finishSignOut({ choice: 'keep' });
  before.close();

  env.options.document.visibilityState = 'hidden';
  env.options.navigator.onLine = false;
  const engine = await BrowserSyncEngine.open(env.options);
  const opened = { visible: engine.visible, connection: engine.getSnapshot().connection };
  env.options.document.visibilityState = 'visible';
  env.options.navigator.onLine = true;
  await engine.start();
  await until(() => engine.leader && engine.owedSession() === null);

  assert.deepEqual({ opened, visible: engine.visible, connection: engine.getSnapshot().connection, ended: [...new Set(ended)] }, {
    opened: { visible: false, connection: 'offline' },
    visible: true, connection: 'online', ended: [id],
  });
  engine.close();
});

test('failed restore reports storage failure, retains local work and permits a later restore', async () => {
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  await engine.commit('self/probe', card());
  const events = []; engine.onEvent((event) => events.push(event.event));
  dispatch('pagehide');
  const reopen = engine.store.reopen;
  engine.store.reopen = async () => { throw new Error('storage blocked'); };
  dispatch('pageshow'); await assert.rejects(engine.restoring, /storage blocked/);
  assert.equal(engine.closed, true);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.length, 1);
  assert.ok(events.includes('restoreFailed'));
  assert.ok(env.failures.includes('storage'));
  engine.store.reopen = reopen;
  dispatch('pageshow'); await engine.restoring;
  assert.equal(engine.closed, false);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.length, 1);
  engine.close();
});

test('a write while the page is suspended waits for the restore and lands in the reopened store, the views standing meanwhile', async () => {
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  await engine.commit('self/probe', card());
  const observation = engine.observe('self/probe');
  const held = observation.getSnapshot();
  dispatch('pagehide');
  let landed = false;
  const writing = engine.commit('self/probe', card('card0002')).then((outcome) => { landed = true; return outcome; });
  for (let turn = 0; turn < 20; turn++) await tick();
  assert.deepEqual({ landed, closed: engine.closed, snapshot: observation.getSnapshot() === held,
    drawn: observation.getSnapshot().drawn.map((record) => record.id) }, { landed: false, closed: true, snapshot: true, drawn: ['card0001'] });
  dispatch('pageshow'); await engine.restoring;
  const outcome = await writing;
  assert.deepEqual({ localIds: outcome.localIds.length, drawn: observation.getSnapshot().drawn.map((record) => record.id).sort(),
    stored: (await engine.store.read()).device.activeReplica.entries().length, failures: env.failures },
  { localIds: 1, drawn: ['card0001', 'card0002'], stored: 2, failures: [] });
  engine.close();
});

test('a write waiting on a restore that fails fails as the store; one issued after it fails at once, reported, and the next restore takes the writes after it', async () => {
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  dispatch('pagehide');
  const waiting = engine.commit('self/probe', card());
  const reopen = engine.store.reopen;
  engine.store.reopen = async () => { throw new Error('storage blocked'); };
  dispatch('pageshow');
  await assert.rejects(engine.restoring, /storage blocked/);
  await assert.rejects(waiting, (error) => error instanceof CommitError && error.kind === 'store');
  assert.deepEqual(env.failures, ['storage']);
  const settled = (promise) => promise.then(() => 'landed', (error) => `${error.constructor.name}:${error.kind}`);
  const given = [settled(engine.commit('self/probe', card('card0002'))), settled(signIn(engine, 'A'))];
  let answers = null;
  Promise.all(given).then((each) => { answers = each; });
  for (let turn = 0; turn < 5; turn++) await tick();
  assert.deepEqual({ answers, failures: env.failures }, { answers: ['CommitError:store', 'CommitError:store'], failures: ['storage', 'storage', 'storage'] });
  engine.store.reopen = reopen;
  dispatch('pageshow');
  const later = engine.commit('self/probe', card('card0003'));
  await engine.restoring;
  assert.equal((await later).localIds.length, 1);
  assert.deepEqual(engine.device.activeReplica.entries().map((entry) => entry.intent.d[0].id), ['card0003']);
  engine.close();
});

test('a write waiting on a suspended page fails as the store when the engine closes for good', async () => {
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  dispatch('pagehide');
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
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  await seat(engine, env);
  const replica = engine.activeReplica();
  dispatch('pagehide');
  const held = [engine.commit('self/probe', card('card0101')), engine.commitAct([{ scope: 'self/probe', changes: card('card0102') }])];
  const other = await BrowserSyncEngine.open({ ...env.options, window: null, document: null });
  await other.start();
  await move(other, env);
  other.close();
  const told = { events: env.events.length, failures: env.failures.length };
  dispatch('pageshow'); await engine.restoring;
  const outcomes = await Promise.all(held.map((write) => write.then(() => 'landed', (error) => error.constructor.name)));
  const landed = (await engine.store.read()).device.replicas
    .flatMap((each) => each.entries().map((entry) => entry.intent.d[0].id)).filter((id) => ['card0101', 'card0102'].includes(id));
  assert.deepEqual({ outcomes, landed, account: engine.getSnapshot().account, sameReplica: engine.activeReplica() === replica,
    commits: env.events.slice(told.events).filter((event) => event.name === 'sync-commit'), failures: env.failures.slice(told.failures) },
  { outcomes: ['ReplicaChanged', 'ReplicaChanged'], landed: [], account: 'B', sameReplica: name.includes('in place'),
    commits: [{ name: 'sync-commit', props: { outcome: 'not-writable' } }, { name: 'sync-commit', props: { outcome: 'not-writable' } }], failures: [] });
  engine.close();
});

test('an explicit close during a stalled restore cannot resurrect coordination or storage', async () => {
  const env = environment(), dispatch = lifecycle(env), engine = await open(env);
  dispatch('pagehide');
  const reopened = await engine.store.reopen();
  let resolve;
  engine.store.reopen = () => new Promise((done) => { resolve = done; });
  dispatch('pageshow'); const restoring = engine.restoring;
  engine.close(); resolve(reopened); await restoring;
  assert.equal(engine.closed, true);
  assert.equal(reopened.closed, true);
  assert.equal(engine.coordination.closed, true);
});

test('hello, push and pull converge the persisted browser views with the reference server', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  await until(() => engine.leader);
  await engine.send();
  assert.equal(engine.device.activeReplica.outbox[0].state, 'acked');
  await engine.pull();
  assert.deepEqual(engine.device.activeReplica.outbox, []);
  assert.equal(engine.device.activeReplica.confirmedRows('self/probe')[0].f.title[0], 'secret');
  assert.equal(engine.observe('self/probe').getSnapshot().firstPullComplete, true);
  assert.deepEqual(env.requests.map(({ endpoint }) => endpoint), ['hello', 'hello', 'push', 'pull']);
  assert.ok(env.persisted >= 1);
  engine.close();
});

test('auth loss or a foreign principal pauses sync and changes no pulled data', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A');
  await until(() => engine.leader);
  await engine.commit('self/probe', card()); await engine.send(); await engine.pull();
  const before = structuredClone(engine.device.activeReplica.confirmed);
  env.transport.account = 'B';
  engine.kickPull(); await engine.pull();
  assert.equal(engine.device.activeReplica.meta.authPaused, true);
  assert.deepEqual(engine.device.activeReplica.confirmed, before);
  env.transport.account = 'A'; await signIn(engine, 'A');
  assert.equal(engine.device.activeReplica.meta.authPaused, false);
  assert.equal(engine.live.k, 0);
  engine.close();
});

test('426 broadcasts an upgrade stop to every tab and still permits offline local commits', async () => {
  const env = environment(), a = await open(env), b = await BrowserSyncEngine.open(env.options);
  await b.start();
  await a.commit('self/probe', card());
  env.transport.response = async () => ({ response: { status: 426 }, timing: {} });
  await signIn(a, 'A');
  await until(() => b.upgradeRequired);
  assert.equal(a.getSnapshot().upgradeRequired, true);
  assert.equal(b.getSnapshot().upgradeRequired, true);
  await b.commit('self/probe', card('card0002'));
  assert.equal(b.device.activeReplica.outbox.length, 2);
  a.close(); b.close();
});

test('sign-in pins Add/Discard decisions and sign-out Keep isolates dormant accounts', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  env.transport.account = 'A';
  const response = { status: 200, body: { as: 'A', holdsRecords: { probe: true }, epoch: 'ep-1', serverTime: 1000, registry: 'probe', schema: 1, minSchema: 1 } };
  env.transport.response = async () => ({ response, timing: { send: { wall: 1000, mono: 1000, boot: 'test' }, recv: { wall: 1000, mono: 1000, boot: 'test' } } });
  let result = await signIn(engine, 'A');
  assert.equal(result.complete, false);
  assert.equal(engine.device.activeReplica.meta.state, 'anon');
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, 0);
  const old = result.due[0].counted;
  await engine.commit('self/probe', card('card0002'));
  result = await signIn(engine, 'A', { decisions: { probe: 'add' }, counted: { probe: old } });
  assert.equal(result.complete, false);
  result = await signIn(engine, 'A', { decisions: { probe: 'add' }, counted: { probe: result.due[0].counted } });
  assert.equal(result.complete, true);
  await engine.finishSignOut({ choice: 'keep' });
  assert.equal(engine.device.dormantOf('A').outbox.length, 2);
  assert.equal(engine.device.activeReplica.meta.state, 'anon');
  assert.deepEqual(engine.device.dormantOf('A').confirmed, {});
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
  const planned = { replica: engine.activeReplica(), binding: engine.activeBinding() };
  assert.equal((await change(engine)).complete, true);
  assert.deepEqual({ sameReplica: engine.activeReplica() === planned.replica, sameBinding: engine.activeBinding() === planned.binding },
    { sameReplica: keepsReplica, sameBinding: false });
  const stored = (await engine.store.read()).device.toJSON();
  const told = { events: env.events.length, failures: env.failures.length };
  let prepared = 0;
  await assert.rejects(engine.commitAct(() => { prepared++; return { request: { scopes: ['self/probe'], hold: false }, value: card() }; },
    (changes) => ({ changes }), { binding: planned.binding }), ReplicaChanged);
  assert.deepEqual({ prepared, device: (await engine.store.read()).device.toJSON(), events: env.events.slice(told.events), failures: env.failures.slice(told.failures) },
    { prepared: 0, device: stored, events: [{ name: 'sync-commit', props: { outcome: 'not-writable' } }], failures: [] });
  const queued = engine.device.activeReplica.entries().map((entry) => entry.localId);
  const { outcome } = await engine.commitAct([{ scope: 'self/probe', changes: card() }], {}, { binding: engine.activeBinding() });
  assert.deepEqual(engine.device.activeReplica.entries().map((entry) => entry.localId), [...queued, ...outcome.segments[0].localIds]);
  engine.close();
});

for (const [name, { before, change, keepsReplica }] of Object.entries(bindingChanges)) for (const ending of keepsReplica ? ['answered'] : ['answered', 'aborted'])
  test(`a pull ${ending} after ${name}, and the frame deferred behind it, apply nothing, pause nothing and count as no failure`, async () => {
    const env = environment(), engine = await open(env), tree = 'tree/b_00000001';
    env.transport.account = 'A';
    await before(engine);
    await engine.subscribe(tree);
    const transport = env.transport.request.bind(env.transport);
    let answer;
    env.transport.request = async (endpoint, body, options) => {
      const reply = await transport(endpoint, body, options);
      if (endpoint !== 'pull') return reply;
      return new Promise((resolve, reject) => {
        answer = () => resolve(reply);
        if (ending === 'aborted') options.signal.addEventListener('abort', () => reject(new DOMException('aborted', 'AbortError')), { once: true });
      });
    };
    const pulling = engine.pull();
    await until(() => answer);
    env.transport.request = transport;
    await engine.receiveFrame({ op: 'not-found', scope: tree, as: engine.device.activeReplica.meta.account ?? null });
    assert.equal(engine.deferredFrames.has(tree), true);
    const told = env.failures.length;
    assert.equal((await change(engine)).complete, true);
    const stored = (await engine.store.read()).device.toJSON();
    answer(); await pulling;
    assert.deepEqual({ device: (await engine.store.read()).device.toJSON(), failures: env.failures.slice(told), backoff: engine.pullWait.k, due: engine.pullWait.due(env.timers.time) },
      { device: stored, failures: [], backoff: 0, due: true });
    engine.close();
  });

for (const [name, { before, change }] of Object.entries(bindingChanges)) test(`a frame that lands after ${name} applies nothing and pauses nothing`, async () => {
  const env = environment(), engine = await open(env), tree = 'tree/b_00000001';
  env.transport.account = 'A';
  await before(engine);
  await engine.subscribe(tree);
  const write = engine.write.bind(engine);
  let landing;
  engine.write = (operation, ...rest) => {
    const written = write(operation, ...rest);
    if (['sync-signin', 'sync-signout'].includes(operation))
      landing ??= engine.receiveFrame({ op: 'not-found', scope: tree, as: engine.device.activeReplica.meta.account ?? null });
    return written;
  };
  assert.equal((await change(engine)).complete, true);
  await landing;
  assert.deepEqual({ authPaused: engine.device.activeReplica.meta.authPaused, known: engine.device.activeReplica.known, failures: env.failures },
    { authPaused: false, known: {}, failures: [] });
  engine.close();
});

test('a sign-in another tab completes in place stops the leader\'s socket, so a frame that socket carried lands nowhere', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
  const leader = await open(env), tab = await peer(env);
  await leader.subscribe(tree);
  await leader.pull();
  const socket = env.sockets.at(-1);
  socket.readyState = 1; socket.onopen();
  const deliver = socket.onmessage;
  await tab.commit('self/probe', card('card0009'));
  env.transport.account = 'B';
  assert.equal((await signIn(tab, 'B')).complete, true);
  await until(() => leader.device.activeReplica.meta.state === 'bound');
  deliver({ data: JSON.stringify({ op: 'not-found', scope: tree, as: null }) });
  await until(() => !leader.live.draining);
  assert.deepEqual({ sameReplica: leader.activeReplica() === tab.activeReplica(), followedBy: leader.live.socket === socket ? 'the old socket' : 'another',
    oldSocket: socket.readyState, authPaused: leader.device.activeReplica.meta.authPaused, known: leader.device.activeReplica.known },
  { sameReplica: true, followedBy: 'another', oldSocket: 3, authPaused: false, known: {} });
  tab.close(); leader.close();
});

test('an act planned before a re-identify of the active replica commits: the binding outlives the replica\'s id', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const planned = { replica: engine.activeReplica(), binding: engine.activeBinding() };
  await engine.write(null, (device, ctx) => reidentify(device.activeReplica, ctx));
  assert.deepEqual({ sameReplica: engine.activeReplica() === planned.replica, sameBinding: engine.activeBinding() === planned.binding },
    { sameReplica: false, sameBinding: true });
  const { outcome } = await engine.commitAct([{ scope: 'self/probe', changes: card() }], {}, { binding: planned.binding });
  assert.deepEqual(engine.device.activeReplica.entries().map((entry) => entry.localId), outcome.segments[0].localIds);
  engine.close();
});

test('sign-in carries a device-only draft into an empty account and reopening retains it once', async () => {
  const env = environment();
  const options = { ...env.options, pendingDeviceWork: deviceDraftWork };
  const engine = await BrowserSyncEngine.open(options);
  const draft = { day: '2026-10-07', document: { body: 'anonymous writing', mood: null, energy: null, source: 'typed' } };
  await engine.commit('self/probe', [], { local: { rack: draft } });
  assert.deepEqual(engine.device.activeReplica.entries(), []);
  env.transport.account = 'A';
  assert.deepEqual(await signIn(engine, 'A'), { complete: true, due: [] });
  const stored = (await engine.store.read()).device;
  assert.deepEqual(stored.activeReplica.deviceRows('probe'), { rack: draft });
  assert.equal(stored.replicas.filter((replica) => replica.device.probe?.rack).length, 1);
  engine.close();
  const reopened = await BrowserSyncEngine.open(options);
  assert.deepEqual(reopened.device.activeReplica.deviceRows('probe'), { rack: draft });
  reopened.close();
});

test('sign-in lets the product retain both device-only drafts when a dormant account owns the same key', async () => {
  const env = environment();
  const calls = [];
  const options = { ...env.options, pendingDeviceWork: deviceDraftWork,
    adoptDeviceRows: (product, incoming, kept) => {
      calls.push({ product, incoming: structuredClone(incoming), kept: structuredClone(kept) });
      return { ...incoming, ...kept, 'picture:incoming': incoming.rack };
    } };
  const engine = await BrowserSyncEngine.open(options);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const own = { day: '2026-10-07', document: { body: 'account writing', mood: 0, energy: null, source: 'typed' } };
  const incoming = { day: '2026-10-07', document: { body: 'anonymous writing', mood: null, energy: 0, source: 'typed' } };
  await engine.commit('self/probe', [], { local: { rack: own } });
  await engine.finishSignOut({ choice: 'keep' });
  await engine.commit('self/probe', [], { local: { rack: incoming } });
  assert.deepEqual(engine.device.activeReplica.entries(), []);
  const before = (await engine.store.read()).device.toJSON();
  const transact = engine.store.transact.bind(engine.store);
  let aborted = 0;
  engine.store.transact = (change, options) => {
    let adopting = false;
    return transact((device) => {
      const prior = device.activeReplica.meta.state;
      const value = change(device);
      adopting = prior === 'anon' && device.activeReplica.meta.state === 'bound';
      return value;
    }, { ...options, beforeCommit: ({ transaction }) => {
      if (adopting) { aborted++; engine.store.transact = transact; transaction.abort(); }
    } });
  };
  await assert.rejects(signIn(engine, 'A'), (error) => error instanceof CommitError && error.kind === 'store');
  assert.equal(aborted, 1);
  const interrupted = await BrowserSyncEngine.open(options);
  const retained = (await interrupted.store.read()).device.toJSON();
  assert.deepEqual({ active: retained.active, replicas: retained.replicas }, { active: before.active, replicas: before.replicas });
  interrupted.close();
  calls.length = 0;
  assert.deepEqual(await signIn(engine, 'A'), { complete: true, due: [] });
  assert.deepEqual(calls, [{ product: 'probe', incoming: { rack: incoming }, kept: { rack: own } }]);
  const stored = (await engine.store.read()).device;
  assert.deepEqual(stored.activeReplica.deviceRows('probe'), { rack: own, 'picture:incoming': incoming });
  assert.equal(stored.replicas.length, 1);
  engine.close();
  const reopened = await BrowserSyncEngine.open(options);
  assert.deepEqual(reopened.device.activeReplica.deviceRows('probe'), { rack: own, 'picture:incoming': incoming });
  reopened.close();
});

test('sign-in refuses a differing pending draft collision without its product merge hook', async () => {
  const env = environment();
  const engine = await BrowserSyncEngine.open({ ...env.options, pendingDeviceWork: deviceDraftWork });
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', [], { local: { rack: { body: 'account writing' } } });
  await engine.finishSignOut({ choice: 'keep' });
  await engine.commit('self/probe', [], { local: { rack: { body: 'anonymous writing' } } });
  const before = (await engine.store.read()).device.toJSON();
  await assert.rejects(signIn(engine, 'A'), /device-work-adoption-conflict/);
  const after = (await engine.store.read()).device.toJSON();
  assert.deepEqual({ active: after.active, replicas: after.replicas }, { active: before.active, replicas: before.replicas });
  assert.equal(engine.device.activeReplica.meta.state, 'anon');
  engine.close();
});

for (const choice of ['add', 'discard']) test(`sign-in byte-pins a device-only draft and asks again before a stale ${choice}`, async () => {
  const env = environment();
  const engine = await BrowserSyncEngine.open({ ...env.options, pendingDeviceWork: deviceDraftWork });
  const draft = { body: 'first draft' }, changed = { body: 'newer draft' };
  await engine.commit('self/probe', [], { local: { rack: draft } });
  const response = { status: 200, body: { as: 'A', holdsRecords: { probe: true }, epoch: 'ep-1', serverTime: 1000, registry: 'probe', schema: 1, minSchema: 1 } };
  env.transport.response = async () => ({ response, timing: { send: { wall: 1000, mono: 1000, boot: 'test' }, recv: { wall: 1000, mono: 1000, boot: 'test' } } });
  const expected = (value) => ({ complete: false, due: [{ kind: 'signed-out', product: 'probe', count: {},
    counted: [`device:probe:rack:${hashText(jcs(value))}`], pending: 1 }] });
  const question = await signIn(engine, 'A');
  assert.deepEqual(question, expected(draft));
  assert.equal(engine.device.activeReplica.meta.state, 'anon');
  assert.equal(env.requests.some(({ endpoint }) => endpoint === 'push'), false);
  await engine.commit('self/probe', [], { local: { rack: changed } });
  const stale = await signIn(engine, 'A', { decisions: { probe: choice }, counted: { probe: question.due[0].counted } });
  assert.deepEqual(stale, expected(changed));
  assert.deepEqual(engine.device.activeReplica.deviceRows('probe'), { rack: changed });
  const completed = await signIn(engine, 'A', { decisions: { probe: choice }, counted: { probe: stale.due[0].counted } });
  assert.deepEqual(completed, { complete: true, due: stale.due });
  assert.deepEqual(engine.device.activeReplica.deviceRows('probe'), choice === 'add' ? { rack: changed } : {});
  assert.equal(engine.device.replicas.some((replica) => replica.meta.state === 'anon' && replica.device.probe?.rack), false);
  engine.close();
});

// engine.md §7.4: the leave's push fits KEEPALIVE_BYTES, so its answer may carry one result while the server holds three.
test('a leave\'s push that carries one of three landed writes acknowledges that one alone, so the others survive another lost answer', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const serve = env.transport.request.bind(env.transport);
  let answersArrive = false;
  env.transport.request = async (endpoint, ...args) => {
    const answer = await serve(endpoint, ...args);
    if (endpoint === 'push' && !answersArrive) throw new Error('lost reply');
    return answer;
  };
  const sent = async (options) => {
    engine.kick();
    await engine.send(options);
    const [request] = env.requests.filter(({ endpoint }) => endpoint === 'push').slice(-1).map(({ request }) => request);
    return { ackThrough: request.ackThrough, intents: request.intents.map(({ n }) => n) };
  };
  for (const id of ['card0001', 'card0002', 'card0003']) await engine.commit('self/probe', card(id));
  const replica = engine.activeReplica();
  const pushes = [await sent()];

  answersArrive = true;
  const [first] = engine.device.activeReplica.entries();
  engine.limits = { ...engine.limits, KEEPALIVE_BYTES: bodyBytes({ replica, account: 'A', ackThrough: 0, intents: [first.intent] }) };
  pushes.push(await sent({ leave: true }));

  answersArrive = false;
  pushes.push(await sent());
  answersArrive = true;
  pushes.push(await sent());

  assert.deepEqual({ pushes, replica: engine.activeReplica() === replica, states: engine.device.activeReplica.entries().map(({ state }) => state), ackThrough: engine.device.activeReplica.meta.ackThrough }, {
    pushes: [{ ackThrough: 0, intents: [1, 2, 3] }, { ackThrough: 0, intents: [1] }, { ackThrough: 1, intents: [2, 3] }, { ackThrough: 1, intents: [2, 3] }],
    replica: true, states: ['acked', 'acked', 'acked'], ackThrough: 3,
  });
  engine.close();
});

test('process death between push result transactions keeps ackThrough unmoved and resend recovers', async () => {
  const env = environment(); let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card('card0001'));
  await engine.commit('self/probe', card('card0002'));
  const original = engine.write.bind(engine); let recorded = 0;
  engine.write = async (...args) => {
    const result = await original(...args);
    if (engine.device.activeReplica.outbox.some((entry) => entry.state === 'acked') && ++recorded === 1) engine.close();
    return result;
  };
  await engine.send();
  engine = await open(env);
  assert.equal(engine.device.activeReplica.meta.ackThrough, 0);
  assert.deepEqual(engine.device.activeReplica.entries().map((entry) => entry.state), ['acked', 'sent']);
  await engine.send(); await engine.pull();
  assert.deepEqual(engine.device.activeReplica.outbox, []);
  assert.equal(engine.device.activeReplica.meta.ackThrough, 2);
  engine.close();
});

test('process death between IndexedDB page chunks leaves the cursor unmoved and reboots into staging', async () => {
  const env = environment(); let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const handle = engine.device.activeReplica.storageHandle;
  const rows = Array.from({ length: 130 }, (_, index) => ({ t: 'day', id: `2026-01-${String(index).padStart(2, '0')}`,
    seq: 1, rc: 1, ru: 1, life: ['alive', '1:0:srv'], f: { score: [1, '1:0:srv'] } }));
  const page = { scope: 'self/probe', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }),
    more: false, seq: 1, digest: scopeDigest(rows) };
  const original = engine.write.bind(engine);
  engine.write = async (...args) => { const result = await original(...args); engine.close(); return result; };
  await assert.rejects(engine.storePages(handle, [{ cursor: null, page }]));
  engine = await open(env);
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').cursor, null);
  assert.equal(engine.device.activeReplica.confirmedRows('self/probe').length, 64);
  await engine.storePages(handle, [{ cursor: null, page }]);
  assert.equal(engine.device.activeReplica.confirmedRows('self/probe').length, 130);
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').digest, page.digest);
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').booted, true);
  engine.close();
});

test('a pull chunk hashes the rows it brings before it takes the writer, and in the writer only a replaced row this engine has not hashed', async () => {
  const env = environment(); let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const handle = engine.device.activeReplica.storageHandle;
  const day = (index, seq) => ({ t: 'day', id: `2026-01-${String(index).padStart(2, '0')}`, seq, rc: 1, ru: seq,
    life: ['alive', '1:0:srv'], f: { score: [seq, `${seq}:0:srv`] } });
  const page = (rows, seq, held) => ({ scope: 'self/probe', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: seq }),
    more: false, seq, digest: scopeDigest(held) });
  const hashing = (engine) => {
    const hashed = new WeakSet(), counts = { before: 0, holding: 0 };
    let holding = false;
    const of = engine.rowHashes.of.bind(engine.rowHashes);
    engine.rowHashes.of = (row) => {
      if (row !== undefined && !hashed.has(row)) { hashed.add(row); counts[holding ? 'holding' : 'before'] += 1; }
      return of(row);
    };
    const write = engine.write.bind(engine);
    engine.write = (operation, change, ...rest) => write(operation, (device, ctx) => {
      holding = true;
      try { return change(device, ctx); } finally { holding = false; }
    }, ...rest);
    engine.pullChunk.size = 8;
    engine.pullChunk.record = () => {};
    return counts;
  };
  const first = Array.from({ length: 24 }, (_, index) => day(index, 1));
  const second = [...first.slice(0, 8).map((_, index) => day(index, 2)), ...first.slice(8)];
  const third = [...first.slice(0, 8).map((_, index) => day(index, 3)), ...first.slice(8)];

  let counts = hashing(engine);
  assert.deepEqual(await engine.storePages(handle, [{ cursor: null, page: page(first, 1, first) }]), ['applied']);
  assert.deepEqual(counts, { before: 24, holding: 0 });
  assert.deepEqual(await engine.storePages(handle, [{ cursor: engine.device.activeReplica.cursorOf('self/probe').cursor, page: page(second.slice(0, 8), 2, second) }]), ['applied']);
  assert.deepEqual(counts, { before: 32, holding: 0 });
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').digest, scopeDigest(second));
  engine.close();

  engine = await open(env);
  counts = hashing(engine);
  assert.deepEqual(await engine.storePages(handle, [{ cursor: engine.device.activeReplica.cursorOf('self/probe').cursor, page: page(third.slice(0, 8), 3, third) }]), ['applied']);
  assert.deepEqual(counts, { before: 8, holding: 8 });
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').digest, scopeDigest(third));
  assert.equal(engine.device.activeReplica.cursorOf('self/probe').mismatchReset, undefined);
  engine.close();
});

test('a pull chunk sizes the next from its own write\'s hold, though another write commits while the chunk publishes', async () => {
  const env = environment(), engine = await open(env);
  try {
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    let heldMs = 5;
    const transact = engine.store.transact.bind(engine.store);
    engine.store.transact = async (...args) => {
      const answer = await transact(...args);
      return { ...answer, measurement: { ...answer.measurement, queueMs: 1, writerMs: heldMs } };
    };
    let publishing = false;
    const refresh = engine.refresh.bind(engine);
    engine.refresh = async (...args) => {
      if (publishing) { publishing = false; heldMs = 900; await engine.write(null, () => null); }
      return refresh(...args);
    };
    const recorded = [];
    engine.pullChunk.record = (taken, held) => recorded.push({ taken, held });
    const rows = Array.from({ length: 3 }, (_, index) => ({ t: 'day', id: `2026-01-0${index + 1}`, seq: 1, rc: 1, ru: 1,
      life: ['alive', '1:0:srv'], f: { score: [1, '1:0:srv'] } }));
    const page = { scope: 'self/probe', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), more: false, seq: 1,
      digest: scopeDigest(rows) };
    publishing = true;
    assert.deepEqual(await engine.storePages(engine.device.activeReplica.storageHandle, [{ cursor: null, page }]), ['applied']);
    assert.deepEqual({ recorded, publishing }, { recorded: [{ taken: 3, held: 4 }], publishing: false });
  } finally { engine.close(); }
});

test('server retry floors and clock-skew backoff survive kicks; sender resends ambiguous work', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  env.transport.response = async (endpoint) => endpoint === 'hello' ? readyHello(env) : ({ response: { status: 503, body: { retryAfterMs: 5000 } }, timing: {} });
  await engine.send();
  assert.equal(engine.device.activeReplica.outbox[0].state, 'sent');
  const requests = env.requests.length;
  engine.kick(); await engine.send();
  assert.equal(env.requests.length, requests);
  engine.wait.afterSkew = true; engine.wait.until = 8000;
  engine.kick(); assert.equal(engine.wait.until, 8000);
  engine.close();
});

test('active-replica changes are delivered once to each tab after durable storage changes', async () => {
  const env = environment(), a = await open(env), b = await BrowserSyncEngine.open(env.options);
  await b.start();
  const eventsA = [], eventsB = [];
  a.onEvent((event) => eventsA.push(event)); b.onEvent((event) => eventsB.push(event));
  const previous = a.activeReplica();
  env.transport.account = 'A'; await signIn(a, 'A');
  await until(() => eventsB.length === 1 && b.activeReplica() === a.activeReplica());
  const expected = { event: 'activeReplicaChanged', previous, replica: a.activeReplica() };
  assert.deepEqual(eventsA, [expected]); assert.deepEqual(eventsB, [expected]);
  assert.equal((await b.store.read()).device.activeReplica.id, expected.replica);
  a.close(); b.close();
});

test('a sign-in whose hello is delayed binds nothing once another account\'s session follows it', async () => {
  const env = environment(), engine = await open(env);
  await engine.commit('self/probe', card());
  let answerFirst, answerSecond;
  env.transport.response = () => new Promise((resolve) => {
    if (!answerFirst) answerFirst = resolve;
    else answerSecond = resolve;
  });
  const first = signIn(engine, 'A');
  await until(() => Boolean(answerFirst));
  const second = signIn(engine, 'B');
  await until(() => Boolean(answerSecond));
  const response = (as) => ({ response: { status: 200, body: { as, epoch: 'ep-1', serverTime: 1000,
    registry: 'probe', schema: 1, minSchema: 1, holdsRecords: { probe: false } } },
    timing: { send: { wall: 1000, mono: 1000, boot: 'test' }, recv: { wall: 1000, mono: 1000, boot: 'test' } } });
  answerSecond(response('B')); assert.equal((await second).complete, true);
  answerFirst(response('A')); assert.deepEqual(await first, { complete: false, superseded: true });
  assert.equal(engine.device.activeReplica.meta.account, 'B');
  engine.close();
});

test('a delayed push result for an old wire replica cannot acknowledge a renumbered entry', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const handle = engine.device.activeReplica.storageHandle;
  const request = await engine.write(null, (device, ctx) => nextPush(device.activeReplica, ctx));
  await engine.write(null, (device, ctx) => reidentify(device.activeReplica, ctx));
  await until(() => engine.leader);
  await engine.write(null, (device, ctx) => nextPush(device.activeReplica, ctx));
  const before = engine.device.toJSON();
  await engine.pushResults(handle, request, { status: 200, body: { as: 'A', epoch: 'ep-1',
    serverTime: 1000, lastN: 1, results: [{ n: 1, s: 'ok', seq: 1 }] } }, {});
  assert.deepEqual(engine.device.toJSON(), before);
  engine.close();
});

for (const first of ['gap', 'success']) test(`a restore learned from ${first} durably replays an acknowledged create before its offline delete`, async () => {
  const env = environment();
  let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  await engine.send();
  assert.deepEqual(engine.device.activeReplica.entries().map(({ state }) => state), ['acked']);
  await engine.commit('self/probe', [{ op: 'delete', t: 'card', id: 'card0001' }]);
  env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  if (first === 'success') {
    await engine.write(null, (device, ctx) => reidentify(device.activeReplica, ctx));
    await until(() => engine.leader);
  }
  const previous = engine.activeReplica();
  let results = 0;
  engine.onPushResult = () => results++;
  await engine.send();
  assert.equal(results, 0, 'results wait for earlier acknowledgements to replay');
  assert.notEqual(engine.activeReplica(), previous);
  assert.equal(engine.device.activeReplica.meta.serverEpoch, 'ep-2');
  assert.deepEqual(engine.device.activeReplica.entries().map(({ state, commitOrder }) => [state, commitOrder]), [['ready', 1], ['ready', 2]]);
  engine.close();
  engine = await open(env);
  await engine.send();
  assert.deepEqual(env.requests.filter(({ endpoint }) => endpoint === 'push').at(-1).request.intents.map(({ d }) => d[0].life[0]), ['alive', 'dead']);
  await engine.pull();
  assert.deepEqual(engine.device.activeReplica.entries(), []);
  assert.deepEqual(engine.device.activeReplica.notices, []);
  assert.deepEqual(engine.device.activeReplica.confirmedRows('self/probe'), []);
  assert.deepEqual(engine.observe('self/probe').getSnapshot().drawn, []);
  assert.deepEqual(env.failures, []);
  engine.close();
});

test('a malformed authenticated gap backs off as a transport failure without altering persisted work', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  await engine.send();
  await engine.commit('self/probe', [{ op: 'delete', t: 'card', id: 'card0001' }]);
  await engine.write(null, (device, ctx) => nextPush(device.activeReplica, ctx));
  const before = engine.device.toJSON();
  const expected = new Device(before);
  const hello = readyHello(env);
  expected.activeReplica.takeOffsetSample(hello.response.body.serverTime, hello.timing);
  env.transport.response = (endpoint) => endpoint === 'hello' ? hello : ({ response: { status: 409, body: { as: 'A', serverTime: 1000, error: 'gap' } }, timing: {} });
  await engine.send();
  assert.deepEqual(engine.device.toJSON(), expected.toJSON());
  assert.deepEqual((await engine.store.read()).device.toJSON(), expected.toJSON());
  assert.deepEqual(env.failures, ['transport']);
  assert.equal(engine.wait.due(env.timers.time), false);
  engine.close();
});

test('a join renames the id it mapped in the product\'s device rows and in the rows an act journals, through the product\'s hook, and nowhere it is not named', async () => {
  const env = environment();
  const rewriteDeviceValue = (product, key, value, type, from, to) => (product === 'probe' && type === 'run' && value?.run === from ? { ...value, run: to } : value);
  env.options.rewriteDeviceValue = rewriteDeviceValue;
  const engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const start = (id) => ({ cmd: { name: 'probe.start', args: { id, startedAt: env.timers.time, join: true } },
    predict: [{ op: 'create', t: 'run', id, f: { startedAt: env.timers.time } }] });
  await engine.commit('self/probe', card(), start('run00001'));
  await engine.send();
  await engine.commitAct([
    { scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }], opts: { local: { rack: { run: 'run00002' }, 'picture:other0001': { run: 'run00009' } } } },
    { scope: 'self/probe', changes: [], opts: start('run00002') },
  ], { undo: { version: 1, local: ['rack'], segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore',
    targets: [{ target: { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } } }] }] }] } });
  await engine.send();
  await engine.send();

  const replica = engine.device.activeReplica;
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
  const engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  const start = (id) => ({ cmd: { name: 'probe.start', args: { id, startedAt: env.timers.time, join: true } },
    predict: [{ op: 'create', t: 'run', id, f: { startedAt: env.timers.time } }] });
  await engine.commit('self/probe', card(), start('run00001'));
  await engine.send();
  await engine.commitAct([
    { scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }],
      opts: { local: { 'picture:run00002': { lap: 2 }, 'picture:run00002-copy': { lap: 2 }, 'picture:other0001': { lap: 9 } } } },
    { scope: 'self/probe', changes: [], opts: start('run00002') },
  ], { undo: { version: 1, local: ['picture:run00002', 'picture:run00002-copy'], segments: [{ index: 0, recipes: [{ kind: 'fields',
    restoreCommand: 'probe.restore', targets: [{ target: { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } } }] }] }] } });
  await engine.send();
  await engine.send();

  const replica = engine.device.activeReplica;
  assert.equal(replica.entries().find((entry) => entry.intent.cmd?.args.id === 'run00002').writeTargets[0].id, 'run00001',
    'the server joined the second start to the first run');
  assert.deepEqual({ rows: replica.deviceRows('probe'), journaled: replica.journal.flatMap((act) => act.local ?? []) }, {
    rows: { 'picture:run00001': { lap: 2 }, 'picture:other0001': { lap: 9 } },
    journaled: [{ product: 'probe', key: 'picture:run00001', before: null, written: { lap: 2 } }],
  });
  assert.deepEqual((await engine.store.read()).device.activeReplica.deviceRows('probe'), replica.deviceRows('probe'));
  engine.close();
});

test('a join merges a row moved onto a key a row holds through the product\'s merge hook, keeps the row there without one, and reports a key the product declares no row for as the hook\'s failure', async () => {
  const run = async (hooks) => {
    const env = environment();
    Object.assign(env.options, hooks);
    const engine = await open(env);
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    const start = (id, local) => ({ cmd: { name: 'probe.start', args: { id, startedAt: env.timers.time, join: true } },
      predict: [{ op: 'create', t: 'run', id, f: { startedAt: env.timers.time } }], local });
    await engine.commit('self/probe', card(), start('run00001', { 'picture:run00001': { lap: 1 } }));
    await engine.send();
    await engine.commit('self/probe', [], start('run00002', { 'picture:run00002': { lap: 2 } }));
    await engine.send();
    await engine.send();
    return { engine, env };
  };
  const follow = (product, key, type, from, to) => (key === `picture:${from}` ? `picture:${to}` : key);
  const kept = await run({ renameDeviceKey: follow });
  assert.deepEqual(kept.engine.device.activeReplica.deviceRows('probe'), { 'picture:run00001': { lap: 1 } });
  kept.engine.close();

  const merged = await run({ renameDeviceKey: follow, mergeDeviceRow: (product, key, held, moved) => ({ laps: [held.lap, moved.lap] }) });
  assert.deepEqual(merged.engine.device.activeReplica.deviceRows('probe'), { 'picture:run00001': { laps: [1, 2] } });
  merged.engine.close();

  const undeclared = await run({ renameDeviceKey: (product, key, type, from) => (key === `picture:${from}` ? `nowhere:${from}` : key) });
  const second = undeclared.engine.device.activeReplica.entries().find((entry) => entry.intent.cmd?.args.id === 'run00002');
  assert.deepEqual({ state: second.state, rows: undeclared.engine.device.activeReplica.deviceRows('probe'), failures: undeclared.env.failures },
    { state: 'sent', rows: { 'picture:run00001': { lap: 1 }, 'picture:run00002': { lap: 2 } }, failures: ['hook'] });
  undeclared.engine.close();
});

test('changed-epoch successes and product receipts commit together, survive reload, and discard only untrusted refusals', async () => {
  const env = environment();
  let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.write(null, (device) => { device.activeReplica.meta.serverEpoch = 'ep-1'; });
  for (const id of ['card0001', 'card0002', 'card0003']) await engine.commit('self/probe', card(id));
  const request = await engine.write(null, (device, ctx) => nextPush(device.activeReplica, ctx));
  const handle = engine.device.activeReplica.storageHandle;
  const response = { status: 200, body: { as: 'A', epoch: 'ep-2', serverTime: 1000, lastN: 3, results: [
    { n: 1, s: 'ok', seq: 1 }, { n: 2, s: 'refused', code: 'unknown-record' }, { n: 3, s: 'ok', seq: 2 },
  ] } };
  const before = engine.device.activeReplica.toJSON();
  const timing = { send: { wall: 1000, mono: 1000, boot: 'test' }, recv: { wall: 1000, mono: 1000, boot: 'test' } };
  const receipt = (answer) => answer.editDeviceRows('probe', (rows) => {
    rows[`receipt${answer.result.n}`] = { state: answer.result.s, epoch: answer.epoch, command: answer.command };
  });
  const crash = new Error('recovery transaction failed');
  engine.onPushResult = (answer) => {
    receipt(answer);
    if (answer.result.n === 3) throw crash;
  };
  await assert.rejects(engine.pushResults(handle, request, response, timing), (error) => error.cause === crash);
  const rolledBack = (await engine.store.read()).device.activeReplica.toJSON();
  assert.deepEqual(rolledBack.outbox, before.outbox, 'no success escapes the aborted recovery');
  assert.deepEqual(rolledBack.device, before.device, 'no product receipt escapes the aborted recovery');
  assert.equal(rolledBack.meta.replica, before.meta.replica);
  assert.equal(rolledBack.meta.serverEpoch, 'ep-1');
  engine.close();
  engine = await open(env);
  engine.onPushResult = receipt;
  await engine.pushResults(handle, request, response, timing);
  const recovered = engine.device.toJSON();
  assert.deepEqual(engine.device.activeReplica.entries().map(({ state, resultEpoch }) => [state, resultEpoch]),
    [['acked', 'ep-2'], ['ready', undefined], ['acked', 'ep-2']]);
  assert.deepEqual(engine.device.activeReplica.deviceRows('probe'), {
    receipt1: { state: 'ok', epoch: 'ep-2', command: null }, receipt3: { state: 'ok', epoch: 'ep-2', command: null },
  });
  assert.equal(engine.device.activeReplica.meta.ackThrough, 0);
  assert.equal(engine.device.activeReplica.meta.nextN, 1);
  assert.deepEqual(engine.device.activeReplica.notices, []);
  assert.deepEqual(env.events.filter(({ name }) => name === 'sync-refused'), []);
  engine.close();
  engine = await BrowserSyncEngine.open(env.options);
  assert.deepEqual(engine.device.toJSON(), recovered);
  assert.deepEqual(env.failures, [], 'the receipt callback’s own throw is its caller’s to report');
  engine.close();
});

test('a pull adopting the first epoch between push transactions cannot leave an acknowledgement in another epoch', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const request = await engine.write(null, (device, ctx) => nextPush(device.activeReplica, ctx));
  const handle = engine.device.activeReplica.storageHandle;
  assert.equal(engine.device.activeReplica.meta.serverEpoch, null);
  const write = engine.write.bind(engine);
  let transactions = 0;
  engine.write = async (...args) => {
    if (++transactions === 2) await write(null, (device) => { device.activeReplica.meta.serverEpoch = 'ep-2'; });
    return write(...args);
  };
  let results = 0;
  engine.onPushResult = () => results++;
  await engine.pushResults(handle, request, { status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: 1000,
    lastN: 1, results: [{ n: 1, s: 'ok', seq: 1 }] } }, {
    send: { wall: 1000, mono: 1000, boot: 'test' }, recv: { wall: 1000, mono: 1000, boot: 'test' },
  });
  assert.equal(results, 1);
  assert.deepEqual(engine.device.activeReplica.entries().map(({ state, resultEpoch }) => [state, resultEpoch]), [['acked', 'ep-1']]);
  assert.equal(engine.device.activeReplica.meta.ackThrough, 0);
  assert.notEqual(engine.activeReplica(), request.replica);
  env.state = ServerState.empty({ epoch: 'ep-2', accounts: { A: { name: 'A' } } });
  await until(() => engine.leader);
  engine.kickPull();
  await engine.pull();
  assert.deepEqual(engine.device.activeReplica.entries().map(({ state }) => state), ['ready']);
  engine.close();
});

test('anonymous replicas reject authenticated scope answers without caching existence or rows', async () => {
  const env = environment(), engine = await open(env);
  await engine.subscribe('tree/b_00000001');
  env.transport.account = 'A';
  await engine.pull();
  assert.equal(engine.device.activeReplica.meta.authPaused, true);
  assert.deepEqual(engine.device.activeReplica.known, {});
  assert.deepEqual(engine.device.activeReplica.confirmedRows('tree/b_00000001'), []);
  engine.close();
});

test('an anon replica answered as an account stays paused through the sign-in, and the sign-out that ends it pulls its open tree, after a reload too', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 }),
        row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 2 })] },
  }));
  const reading = (engine) => ({ state: engine.device.activeReplica.meta.state, authPaused: engine.device.activeReplica.meta.authPaused,
    firstPullComplete: engine.readMetadata(tree).firstPullComplete, rows: engine.device.activeReplica.confirmedRows(tree).map(({ id }) => id) });
  let engine = await open(env);
  await engine.subscribe(tree);
  env.transport.account = 'A';
  await engine.pull();
  assert.deepEqual(reading(engine), { state: 'anon', authPaused: true, firstPullComplete: false, rows: [] });
  assert.equal((await signIn(engine, 'A')).complete, true);
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  env.transport.account = null;
  engine.close();
  engine = await open(env);
  await engine.subscribe(tree);
  await engine.pull();
  assert.deepEqual(reading(engine), { state: 'anon', authPaused: false, firstPullComplete: true, rows: ['meta', 'oak'] });
  engine.close();
});

test('an anon replica a live frame served as an account paused resumes once the session a Cancel owes has ended, and pauses again where another account\'s session serves it', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); };
  const engine = await open(env);
  const reading = () => ({ authPaused: engine.device.activeReplica.meta.authPaused, canSync: engine.canSync() });
  await engine.commit('self/probe', card());
  await engine.subscribe(tree);
  await engine.pull();
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, false);
  const session = engine.device.meta.session.id;

  await engine.receiveFrame({ op: 'change', scope: tree, as: 'A' });
  const served = reading();
  await engine.cancelSignIn(session);
  await engine.endOwedSession();
  const resumed = reading();
  await engine.receiveFrame({ op: 'change', scope: tree, as: 'B' });

  assert.deepEqual({ ended: ended.map((id) => id === session), served, resumed, servedAgain: reading(), state: engine.device.meta.session.state },
    { ended: [true], served: { authPaused: true, canSync: false }, resumed: { authPaused: false, canSync: true }, servedAgain: { authPaused: true, canSync: false }, state: 'ended' });
  engine.close();
});

test('a Cancel owes the session its end in one write, leaving the anon replica active with its work, and the end is sent by the session\'s id; a store already bound changes nothing', async () => {
  const env = environment();
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); };
  const engine = await open(env);
  await engine.commit('self/probe', card());
  const replica = engine.activeReplica();
  const entries = structuredClone(engine.device.activeReplica.entries());
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });
  const writes = [];
  const write = engine.write.bind(engine);
  engine.write = (...args) => { writes.push(args[0]); return write(...args); };

  assert.equal(await engine.cancelSignIn('ses_first'), true);
  assert.deepEqual({ writes, session: engine.device.meta.session, ended, replica: engine.activeReplica(), state: engine.device.activeReplica.meta.state,
    entries: engine.device.activeReplica.entries() },
  { writes: [null], session: { id: 'ses_first', account: 'A', pushedReplica: null, state: 'owed' }, ended: [], replica, state: 'anon', entries });

  await engine.endOwedSession();
  assert.deepEqual({ ended, state: engine.device.meta.session.state, again: await engine.cancelSignIn('ses_first') }, { ended: ['ses_first'], state: 'ended', again: false });

  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  const bound = structuredClone(engine.device.meta);
  assert.equal(await engine.cancelSignIn(bound.session.id), false);
  assert.deepEqual({ meta: engine.device.meta, state: engine.device.activeReplica.meta.state }, { meta: bound, state: 'bound' });
  engine.close();
});

test('a read made before a Cancel brings the session back in no tab, after a reload neither, and binds nothing; the next session does', async () => {
  const env = environment();
  env.options.endSession = async () => {};
  env.transport.account = 'A';
  const engine = await open(env);
  const other = await BrowserSyncEngine.open({ ...env.options, newActor: () => 'r_bbbbbbbbbbbb' });
  const read = { id: 'ses_first', account: 'A', pushedReplica: null };
  await engine.hearSession(read);
  const asked = await other.refresh().then(() => other.askSignIn('ses_first'));
  await engine.cancelSignIn('ses_first');
  await engine.endOwedSession();

  await other.hearSession(read);
  const late = await other.signIn('ses_first', asked);
  other.close();
  engine.close();
  const reloaded = await open(env);
  await reloaded.hearSession(read);
  const reloadedLate = await reloaded.signIn('ses_first', asked);
  const stands = { state: reloaded.device.activeReplica.meta.state, session: reloaded.device.meta.session.state };
  const next = await signIn(reloaded, 'A');

  assert.deepEqual({ late, reloadedLate, stands, next }, { late: { complete: false, superseded: true }, reloadedLate: { complete: false, superseded: true },
    stands: { state: 'anon', session: 'ended' }, next: { complete: true, due: [] } });
  reloaded.close();
});

test('a read of the account another tab overtook changes nothing: the session heard since it was asked stands, and so does an end still owed', async () => {
  const engine = await open(environment());
  const first = { id: 'ses_first', account: 'A', pushedReplica: null };
  const second = { id: 'ses_second', account: 'B', pushedReplica: null };
  await engine.hearSession(first);

  const asked = engine.knownSession();
  await engine.hearSession(second);
  const stale = await engine.hearSession(first, asked);
  const nobody = await engine.hearSession(null, asked);
  const stands = structuredClone(engine.device.meta.session);

  await engine.cancelSignIn('ses_second');
  const third = await engine.hearSession({ id: 'ses_third', account: 'A', pushedReplica: null });

  assert.deepEqual({ stale, nobody, stands, third, session: engine.device.meta.session }, { stale: false, nobody: false, stands: { ...second, state: 'held' },
    third: false, session: { ...second, state: 'owed' } });
  engine.close();
});

test('a hello refused because another tab\'s Cancel ended the session is overtaken, while one refused or stopped with nothing changed is a failure', async () => {
  const env = environment();
  const engine = await open(env);
  const other = await BrowserSyncEngine.open({ ...env.options, newActor: () => 'r_bbbbbbbbbbbb' });
  await engine.commit('self/probe', card());

  const refused = await signIn(engine, 'A');
  const { request } = env.transport;
  env.transport.request = async () => { throw new DOMException('stopped', 'AbortError'); };
  const stopped = await signIn(engine, 'A');
  const failures = env.failures.splice(0);
  env.transport.request = async (...args) => {
    await other.refresh();
    await other.cancelSignIn(other.device.meta.session.id);
    return request.apply(env.transport, args);
  };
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
    bound: engine.device.activeReplica.entries().map((entry) => entry.intent.d[0].id) }, {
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
  assert.deepEqual(engine.device.meta.closingAccount, { account: 'A', sessionId: 'session-1' });
  await engine.clearAccountClosure('session-0');
  assert.deepEqual(engine.device.meta.closingAccount, { account: 'A', sessionId: 'session-1' });
  await engine.clearAccountClosure('session-1');
  assert.equal(engine.device.meta.closingAccount, undefined);
  await engine.finishSignOut({ choice: 'keep', deviceCleanup: true });
  const owed = structuredClone(engine.device.meta.deviceCleanup);
  await engine.clearDeviceCleanup({ ...owed, generation: owed.generation - 1 });
  assert.deepEqual(engine.device.meta.deviceCleanup, owed);
  await engine.clearDeviceCleanup(owed);
  assert.deepEqual({ previous: owed.previous, left: engine.device.meta.deviceCleanup }, { previous: 'A', left: undefined });
  engine.close();
});

test('a bound replica pauses while the browser holds another account\'s session, or none, and resumes with one of its own; an unknown answer changes nothing', async () => {
  const env = environment();
  const engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const { session } = engine.device.meta;
  const reads = [undefined, session, null, { id: 'ses_second', account: 'A', pushedReplica: null }, { id: 'ses_third', account: 'B', pushedReplica: null }];

  const paused = [];
  for (const read of reads) {
    await engine.hearSession(read);
    paused.push(engine.device.activeReplica.meta.authPaused);
  }

  assert.deepEqual({ paused, told: env.events.filter(({ name }) => name === 'sync-auth-paused').map(({ props }) => props.outcome) },
    { paused: [false, false, true, false, true], told: ['paused', 'released', 'paused'] });
  engine.close();
});

test('the store remembers the replica ids it lets go, one a re-identify replaced and a discarded replica\'s, through a reload', async () => {
  const env = environment();
  let engine = await open(env);
  const anon = engine.activeReplica();
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const bound = engine.activeReplica();
  await engine.write(null, (device, ctx) => reidentify(device.activeReplica, ctx));
  const reidentified = engine.activeReplica();
  assert.equal((await engine.finishSignOut({ choice: 'discard', counted: [] })).complete, true);
  engine.close();
  engine = await BrowserSyncEngine.open(env.options);
  assert.deepEqual({ replicas: engine.device.replicas.map(({ id }) => id), former: engine.device.meta.formerReplicas },
    { replicas: [anon], former: [bound, reidentified] });
  engine.close();
});

test('a store the browser cleared is told once, by one of two tabs, and a reload and the next read find its mark', async () => {
  const env = environment();
  const cleared = () => env.events.filter(({ name }) => name === 'sync-store-cleared');
  let a = await open(env);
  env.transport.account = 'A';
  await signIn(a, 'A'); await until(() => a.leader);
  await a.commit('self/probe', card());
  await a.send();
  const pushedFor = a.activeReplica();
  a.close();
  await new Promise((resolve, reject) => Object.assign(env.indexedDB.deleteDatabase(env.options.storeName.database()), { onsuccess: resolve, onerror: reject }));
  a = await open(env);
  const b = await peer(env);
  await signIn(a, 'A');
  await until(() => b.activeReplica() === a.activeReplica());
  assert.deepEqual({ a: a.getSnapshot().storeCleared, b: b.getSnapshot().storeCleared, told: cleared() }, { a: false, b: false, told: [] });
  const read = { ...a.device.meta.session, pushedReplica: pushedFor };
  await Promise.all([a.hearSession(read), b.hearSession(read)]);
  await until(() => b.getSnapshot().storeCleared);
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
  const env = environment();
  const engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const letGo = [];
  for (let turn = 0; turn < 40; turn++) {
    letGo.push(engine.activeReplica());
    await engine.write(null, (device, ctx) => reidentify(device.activeReplica, ctx));
  }
  assert.deepEqual(engine.device.meta.formerReplicas, letGo.slice(-32));
  engine.close();
});

// The browser cleared the store under a session that had pushed for the account's replica; the store's fresh anon replica
// holds work, so the account's first read finds the seat signed out and the sign-in asks its question.
async function clearedWithSignedOutWork(env) {
  let engine = await open(env);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', card('card0001'));
  await engine.send();
  const pushedFor = engine.activeReplica();
  engine.close();
  await new Promise((resolve, reject) => Object.assign(env.indexedDB.deleteDatabase(env.options.storeName.database()), { onsuccess: resolve, onerror: reject }));
  engine = await open(env);
  env.transport.account = null;
  await engine.commit('self/probe', card('card0002'));
  env.transport.account = 'A';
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
  assert.deepEqual({ storeCleared: engine.getSnapshot().storeCleared, mark: engine.device.meta.storeCleared, told: told() },
    { storeCleared: true, mark: { account: 'A' }, told: [{ name: 'sync-store-cleared', props: {} }] });
  await until(() => engine.leader);
  await engine.send();
  await engine.hearSession({ ...engine.device.meta.session, pushedReplica: engine.activeReplica() });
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
  assert.deepEqual({ seats, mark: engine.device.meta.storeCleared, told: env.events.filter(({ name }) => name === 'sync-store-cleared').length },
    { seats: [{ account: 'A', storeCleared: true }, { account: null, storeCleared: false }, { account: 'B', storeCleared: false },
      { account: 'A', storeCleared: true }], mark: { account: 'A' }, told: 1 });
  engine.close();
});

const unknownReplica = `rp_${'f'.repeat(32)}`;
const noClear = {
  'the id a re-identify replaced, answered before the new one\'s first push': async (env) => {
    const engine = await open(env);
    env.transport.account = 'A'; await signIn(engine, 'A');
    const old = engine.activeReplica();
    await engine.write(null, (device, ctx) => reidentify(device.activeReplica, ctx));
    return { engine, account: 'A', pushedReplica: old };
  },
  'a new sign-in, whose session has pushed for no replica': async (env) => {
    const engine = await open(env);
    env.transport.account = 'A'; await signIn(engine, 'A');
    return { engine, account: 'A', pushedReplica: null };
  },
  'an answer for another account than the one the replica is bound to': async (env) => {
    const engine = await open(env);
    env.transport.account = 'A'; await signIn(engine, 'A');
    return { engine, account: 'B', pushedReplica: unknownReplica };
  },
  'a signed-out replica': async (env) => ({ engine: await open(env), account: 'A', pushedReplica: unknownReplica }),
  'the bound replica\'s own id, which its pushes carry': async (env) => {
    const engine = await open(env);
    env.transport.account = 'A'; await signIn(engine, 'A');
    return { engine, account: 'A', pushedReplica: engine.activeReplica() };
  },
};
for (const [name, arrange] of Object.entries(noClear)) test(`no cleared store is told for ${name}`, async () => {
  const env = environment();
  const { engine, account, pushedReplica } = await arrange(env);
  await engine.hearSession({ id: 'ses_read', account, pushedReplica });
  assert.deepEqual({ storeCleared: engine.getSnapshot().storeCleared, marked: engine.device.meta.storeCleared,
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
    const engine = await BrowserSyncEngine.open(env.options);
    await engine.start();
    await until(() => engine.leader);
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
  const reopen = async (declared) => {
    env.options.registry = new Registry(declared);
    const engine = await BrowserSyncEngine.open(env.options);
    await engine.start();
    await until(() => engine.leader);
    return engine;
  };

  const current = await reopen(spec);
  env.transport.response = async (endpoint) => {
    if (endpoint !== 'hello') return { response: { status: 503, body: { retryAfterMs: 5000 } }, timing: {} };
    const ready = readyHello(env);
    ready.response.body.holdsRecords = { gym: false, journal: false, roadmap: false };
    return ready;
  };
  env.transport.account = 'A'; await signIn(current, 'A'); await until(() => current.leader);
  await current.greet();
  await current.commit('self/journal', [{ op: 'write', t: 'journalState', id: 'journalState', f: { placeholder: 'retired' } }],
    { local: { talkTake: mark } });
  await current.send();
  const pushes = env.requests.filter(({ endpoint }) => endpoint === 'push').map(({ request }) => request);
  const written = current.readDeviceRows('journal');
  current.close();

  const old = await reopen(older);
  const carried = old.readDeviceRows('journal');
  await assert.rejects(old.commit('self/journal', [], { local: { talkTake: null } }), /device row talkTake matches no row of journal/);
  old.close();

  const again = await reopen(spec);
  assert.deepEqual({
    written, carried, after: again.readDeviceRows('journal'),
    pushed: pushes.map((request) => request.intents.map((intent) => intent.d.map((delta) => [delta.t, Object.keys(delta.f ?? {})]))),
    pushedTheMark: pushes.some((request) => /talkTake|pageDigest|talkSessionOne/.test(jcs(request))),
  }, {
    written: { talkTake: mark }, carried: { talkTake: mark }, after: { talkTake: mark },
    pushed: [[[['journalState', ['placeholder']]]]],
    pushedTheMark: false,
  });
  again.close();
});

test('a product drops one kind of its device rows from every replica in one write, and reads its rows, the anon replica\'s records and whether an account\'s replica stays only through the engine', async () => {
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
    anonymous: engine.anonymousRecords(), keepsA: engine.hasReplicaOf('A'), keepsB: engine.hasReplicaOf('B') };
  const writes = [];
  const write = engine.write.bind(engine);
  engine.write = (...args) => { writes.push(args[0]); return write(...args); };
  await engine.dropDeviceRows('probe', 'picture');
  await assert.rejects(engine.dropDeviceRows('probe', 'landing'), /probe declares no device row landing/);
  const replicas = (await engine.store.read()).device.replicas.map((replica) => [replica.meta.state, replica.device.probe]);
  assert.deepEqual({ ...read, writes, replicas }, {
    rows: { 'picture:anon0001': picture, rack: { body: 'anon' } }, frozen: true, same: true, other: {},
    anonymous: { scopes: ['self/probe'], records: [{ scope: 'self/probe', t: 'card', id: 'card0001' }] }, keepsA: true, keepsB: false,
    writes: [null],
    replicas: [['anon', { rack: { body: 'anon' } }], ['dormant', { rack: { body: 'account' } }]],
  });
  engine.close();
});

test('a sign-out finished offline durably owes its session\'s end; a restart retries one that failed, by the same id though the browser signed in since', async () => {
  const env = environment();
  const ended = [];
  env.options.endSession = async (session) => { ended.push(session); throw new Error('network unavailable'); };
  let engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A');
  const { id } = engine.device.meta.session;
  engine.setOnline(false);
  await engine.commit('self/probe', card());
  const question = await engine.beginSignOut();
  assert.equal(question.unsent, 1);
  await engine.finishSignOut({ choice: 'keep', counted: question.counted });
  const offline = { ended: [...ended], owed: engine.owedSession() === id };
  engine.close();

  env.options.navigator.onLine = true;
  engine = await open(env);
  const restarted = { ended: ended.map((session) => session === id), owed: engine.owedSession() === id, state: engine.device.activeReplica.meta.state };
  engine.endSession = async (session) => { ended.push(session); };
  await engine.endOwedSession();
  const settled = { ended: ended.map((session) => session === id), session: engine.device.meta.session.state };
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

// A browser's anonymous pull carries no cookie, and its live socket carries whichever cookie the browser holds as it opens,
// which the server serves every frame on that socket as.
function cookieBrowser(env) {
  const request = env.transport.request.bind(env.transport);
  env.transport.request = async (endpoint, body, options = {}) => {
    if (!options.anonymous) return request(endpoint, body, options);
    const held = env.transport.account;
    env.transport.account = null;
    try { return await request(endpoint, body, options); } finally { env.transport.account = held; }
  };
  const openLive = env.transport.openLive.bind(env.transport);
  env.transport.openLive = () => Object.assign(openLive(), { servedAs: env.transport.account });
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
}

test('a sign-out made offline ends the session it owes before the live socket reopens, so the reopened socket serves the anon replica as nobody and it stays unpaused and pulling', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  cookieBrowser(env);
  env.options.endSession = async () => { env.transport.account = null; };
  const engine = await open(env);
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  engine.setOnline(false);
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  assert.notEqual(engine.owedSession(), null);
  await engine.subscribe(tree);
  const sockets = env.sockets.length;
  engine.setOnline(true);
  await until(() => engine.owedSession() === null);
  await engine.pull();
  engine.follow();
  const socket = env.sockets.at(-1);
  socket.readyState = 1;
  socket.onopen();
  socket.onmessage({ data: JSON.stringify({ op: 'change', scope: tree, as: socket.servedAs }) });
  await until(() => !engine.live.draining);
  const pulls = env.requests.filter(({ endpoint }) => endpoint === 'pull').length;
  await engine.pull();
  assert.deepEqual({ reopened: env.sockets.length > sockets, servedAs: socket.servedAs, state: engine.device.activeReplica.meta.state,
    authPaused: engine.device.activeReplica.meta.authPaused, canSync: engine.canSync(),
    pulled: env.requests.filter(({ endpoint }) => endpoint === 'pull').length > pulls },
  { reopened: true, servedAs: null, state: 'anon', authPaused: false, canSync: true, pulled: true });
  engine.close();
});

test('while a session\'s end is owed and cannot be sent, the anon replica pulls but opens no live socket, and closes one it held', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  cookieBrowser(env);
  env.options.endSession = async () => { throw new Error('network unavailable'); };
  const engine = await open(env);
  await engine.subscribe(tree);
  await engine.pull();
  engine.follow();
  const held = env.sockets.at(-1);
  await engine.hearSession({ id: 'ses_first', account: 'A', pushedReplica: null });
  await engine.cancelSignIn('ses_first');
  await engine.endOwedSession();
  const sockets = env.sockets.length;
  const pulls = env.requests.filter(({ endpoint }) => endpoint === 'pull').length;
  engine.kickPull([tree]);
  await engine.pull();
  engine.follow();
  assert.deepEqual({ owed: engine.owedSession(), held: held.readyState, opened: env.sockets.length - sockets, live: engine.live.running,
    pulled: env.requests.filter(({ endpoint }) => endpoint === 'pull').length > pulls, authPaused: engine.device.activeReplica.meta.authPaused },
  { owed: 'ses_first', held: 3, opened: 0, live: false, pulled: true, authPaused: false });
  engine.close();
});

test('an anon replica a frame paused stays paused on its own, whatever time passes, until the session owner reads that the browser holds no credential; each turn is told once', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  cookieBrowser(env);
  env.options.endSession = async () => {};
  const engine = await open(env);
  const told = () => env.events.filter(({ name }) => name === 'sync-auth-paused').map(({ props }) => props.outcome);
  try {
    env.transport.account = 'A';
    assert.equal((await signIn(engine, 'A')).complete, true);
    await engine.subscribe(tree);
    assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
    const before = told().length;
    await engine.receiveFrame({ op: 'change', scope: tree, as: 'A' });
    await engine.refresh();
    const requests = env.requests.length;
    for (let i = 0; i < 20; i++) { env.timers.advance(15_000); await tick(); }
    const waited = { authPaused: engine.device.activeReplica.meta.authPaused, requests: env.requests.length - requests };
    await engine.hearSession(undefined);
    await engine.hearSession({ id: 'ses_other', account: 'A', pushedReplica: null });
    const unknownOrHeld = engine.device.activeReplica.meta.authPaused;
    env.transport.account = null;
    await engine.hearSession(null);
    await engine.pull();
    assert.deepEqual({ waited, unknownOrHeld, authPaused: engine.device.activeReplica.meta.authPaused, canSync: engine.canSync(),
      told: told().slice(before), pulled: env.requests.slice(requests).some(({ endpoint }) => endpoint === 'pull') }, {
      waited: { authPaused: true, requests: 0 },
      unknownOrHeld: true,
      authPaused: false, canSync: true,
      told: ['paused', 'released'], pulled: true,
    });
  } finally { engine.close(); }
});

test('changed sign-out work re-pins Discard; Cancel resumes the account', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); engine.setOnline(false);
  await engine.commit('self/probe', card());
  const question = await engine.beginSignOut();
  await engine.commit('self/probe', card('card0002'));
  const result = await engine.finishSignOut({ choice: 'discard', counted: question.counted });
  assert.equal(result.complete, false);
  assert.equal(result.unsent, 2);
  assert.equal(engine.device.activeReplica.meta.state, 'bound');
  await engine.cancelSignOut();
  assert.equal(engine.signingOut, false);
  engine.close();
});


test('another tab\'s Cancel durably supersedes a sign-in whose hello is delayed, even after a reload', async () => {
  const env = environment(), a = await open(env);
  await a.commit('self/probe', card());
  const b = await peer(env);
  let reply;
  env.transport.response = () => new Promise((resolve) => { reply = resolve; });
  const delayed = signIn(a, 'A'); await until(() => !!reply);
  await b.refresh();
  assert.equal(await b.cancelSignIn(b.device.meta.session.id), true);
  reply({ response: { status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: 1000, registry: 'probe', schema: 1, minSchema: 1, holdsRecords: { probe: false } } }, timing: {} });
  assert.deepEqual(await delayed, { complete: false, superseded: true });
  await a.refresh(); assert.equal(a.device.activeReplica.meta.state, 'anon');
  a.close(); b.close();
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.equal(reopened.device.activeReplica.meta.state, 'anon'); reopened.close();
});

test('shared sign-out pauses numbering across leadership handoff; Cancel and owner death resume', async () => {
  const env = environment(), leader = await open(env);
  env.transport.account = 'A'; await signIn(leader, 'A'); await until(() => leader.leader);
  const owner = await peer(env); owner.setOnline(false);
  const question = await owner.beginSignOut();
  await owner.commit('self/probe', card());
  await until(() => leader.signingOut);
  await leader.send();
  assert.equal((await leader.store.read()).device.activeReplica.outbox[0].n, undefined);
  await owner.cancelSignOut(); await until(() => !leader.signingOut);
  await leader.send(); assert.equal(leader.device.activeReplica.outbox[0].state, 'acked');
  await owner.beginSignOut(); leader.close(); await until(() => owner.leader);
  const survivor = await peer(env); owner.close(); await until(() => survivor.leader);
  env.timers.advance(1000); await until(() => !survivor.device.meta.signOut);
  assert.equal(survivor.device.activeReplica.meta.state, 'bound');
  assert.equal(question.complete, false); survivor.close();
});

test('follower bounded flush runs via leader; stalled request is abandoned at the shared deadline', async () => {
  const env = environment(), leader = await open(env);
  env.transport.account = 'A'; await signIn(leader, 'A'); await until(() => leader.leader);
  const owner = await peer(env);
  await owner.commit('self/probe', card());
  let request;
  env.transport.response = (endpoint) => endpoint === 'hello' ? Promise.resolve(readyHello(env)) : endpoint === 'push' ? new Promise((resolve) => { request = resolve; }) : Promise.resolve({ response: { status: 503 }, timing: {} });
  const decision = owner.beginSignOut();
  await until(() => leader.device.meta.signOut?.phase === 'flush');
  env.timers.advance(0); await until(() => !!request);
  env.timers.advance(owner.limits.SIGNOUT_FLUSH_MS);
  const question = await decision;
  assert.equal(question.unsent, 1);
  assert.equal((await owner.store.read()).device.meta.signOut.phase, 'decision');
  await owner.finishSignOut({ choice: 'keep', counted: question.counted });
  request({ response: { status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: 6000, lastN: 1, results: [{ n: 1, s: 'ok', seq: 1 }] } }, timing: {} });
  await until(() => !leader.sending);
  assert.equal((await owner.store.read()).device.activeReplica.meta.state, 'anon');
  leader.close(); owner.close();
});

test('idle leader reconciles a committed outbox without a channel hint and honors durable retry floors', async () => {
  const env = environment(), leader = await open(env);
  env.transport.account = 'A'; await signIn(leader, 'A'); await until(() => leader.leader);
  await leader.send();
  const writer = await peer(env); writer.coordination.post = () => {};
  await writer.commit('self/probe', card()); writer.close();
  env.timers.advance(1000); await until(() => leader.device.activeReplica.outbox.length === 1);
  env.transport.response = async (endpoint) => endpoint === 'hello' ? readyHello(env) : ({ response: { status: 503, body: { retryAfterMs: 5000 } }, timing: {} });
  env.timers.advance(0); await until(() => !leader.sending && leader.device.activeReplica.meta.pushRetryAt === 7000);
  const pushes = env.requests.filter(({ endpoint }) => endpoint === 'push').length;
  env.timers.advance(1000); await tick(); await tick();
  env.timers.advance(0); await tick();
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, pushes);
  const successor = await peer(env); leader.close(); await leading(successor);
  env.timers.advance(0); await tick();
  assert.equal(env.requests.filter(({ endpoint }) => endpoint === 'push').length, pushes);
  env.timers.advance(4000); await until(() => env.requests.filter(({ endpoint }) => endpoint === 'push').length > pushes);
  successor.close();
});

test('a tab publishes its own write from what it committed, and the other tab reads the store for it', async () => {
  const env = environment();
  env.options.navigator.onLine = false;
  const a = await open(env), b = await peer(env);
  const seenByB = b.observe('self/probe'), seenByA = a.observe('self/probe');
  for (let settled = 0; settled < 20; settled++) await tick();
  const opened = (engine) => {
    const modes = [];
    const transaction = engine.store.database.transaction.bind(engine.store.database);
    engine.store.database.transaction = (stores, mode, options) => { modes.push(mode); return transaction(stores, mode, options); };
    return modes;
  };
  const [byA, byB] = [opened(a), opened(b)];
  const titles = (hold) => hold.getSnapshot().drawn.map((record) => [record.id, record.f.title[0]]);
  await a.commit('self/probe', card('card0001'), { hold: true });
  await until(() => titles(seenByB).length === 1);
  assert.deepEqual([titles(seenByA), titles(seenByB)], [[['card0001', 'secret']], [['card0001', 'secret']]]);
  assert.deepEqual([byA, byB], [['readwrite'], ['readonly']]);
  await b.commit('self/probe', card('card0002'), { hold: true });
  await until(() => titles(seenByA).length === 2);
  assert.deepEqual(titles(seenByA), titles(seenByB));
  assert.deepEqual([byA, byB], [['readwrite', 'readonly'], ['readonly', 'readwrite']]);
  assert.equal(a.snapshot.revision, b.snapshot.revision);
  a.close(); b.close();
});

test('durable commit returns its IDs when publication fails, and an offline reopen recovers it', async () => {
  const env = environment(), engine = await open(env);
  const read = engine.store.read;
  engine.store.read = () => Promise.reject(new Error('versionchange'));
  const result = await engine.commit('self/probe', card(), { hold: true });
  assert.equal(result.localIds.length, 1);
  engine.store.read = read; engine.close();
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.equal(reopened.device.activeReplica.entry(result.localIds[0]).state, 'held');
  assert.equal(reopened.observe('self/probe').getSnapshot().drawn[0].f.title[0], 'secret');
  assert.ok(env.failures.includes('storage')); reopened.close();
});

test('closing during publication retains the committed work without reporting the closed store as a failure', async () => {
  const env = environment(), engine = await open(env);
  const read = engine.store.read.bind(engine.store);
  let finish;
  engine.store.read = async (...args) => {
    await read(...args);
    return new Promise((_resolve, reject) => { finish = reject; });
  };
  const committing = engine.commit('self/probe', card(), { hold: true });
  await until(() => !!finish);
  engine.close();
  finish(new DOMException('connection closed', 'InvalidStateError'));
  const result = await committing;
  assert.deepEqual(env.failures, []);
  env.options.navigator.onLine = false;
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.equal(reopened.device.activeReplica.entry(result.localIds[0]).state, 'held');
  assert.equal(reopened.observe('self/probe').getSnapshot().drawn[0].f.title[0], 'secret');
  reopened.close();
});

test('426 is durable without channel delivery; all requests including hello stop until build changes', async () => {
  const env = environment(), a = await open(env), b = await peer(env);
  a.coordination.post = () => {};
  await a.commit('self/probe', card());
  env.transport.response = async () => ({ response: { status: 426 }, timing: {} });
  await signIn(a, 'A'); const count = env.requests.length;
  await b.refresh();
  assert.deepEqual(await signIn(b, 'A'), { complete: false, upgradeRequired: true });
  assert.equal(env.requests.length, count);
  a.close(); b.close();
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.equal(reopened.upgradeRequired, true);
  await signIn(reopened, 'A'); assert.equal(env.requests.length, count); reopened.close();
  const upgraded = await BrowserSyncEngine.open({ ...env.options, appVersion: '2' });
  assert.equal(upgraded.upgradeRequired, false);
  await signIn(upgraded, 'A'); assert.equal(env.requests.length, count + 1); upgraded.close();
});

test('sign-out owner death resumes pulls when the outbox is empty; overlapping begins hold one owner lock', async () => {
  const env = environment(), leader = await open(env);
  env.transport.account = 'A'; await signIn(leader, 'A'); await until(() => leader.leader);
  const owner = await peer(env); owner.setOnline(false);
  const begin = owner.beginSignOut();
  await assert.rejects(owner.beginSignOut(), /already in progress/);
  await begin;
  assert.equal((await env.locks.query()).held.filter(({ name }) => name.startsWith('wm-signout:')).length, 1);
  await until(() => leader.signingOut);
  const pulls = env.requests.filter(({ endpoint }) => endpoint === 'pull').length;
  owner.close(); env.timers.advance(1000); await until(() => !leader.device.meta.signOut);
  env.timers.advance(0); await until(() => env.requests.filter(({ endpoint }) => endpoint === 'pull').length > pulls);
  assert.equal((await env.locks.query()).held.filter(({ name }) => name.startsWith('wm-signout:')).length, 0);
  leader.close();
});

for (const endpoint of ['push', 'pull']) test(`a ${endpoint} paused on its writer cannot start networking after going offline`, async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  const count = env.requests.filter((request) => request.endpoint === endpoint).length;
  const write = engine.write.bind(engine);
  let release, paused = false, writes = 0;
  const gate = new Promise((resolve) => { release = resolve; });
  engine.write = async (...args) => {
    const result = await write(...args);
    if (++writes === (endpoint === 'push' ? 2 : 1)) { paused = true; await gate; }
    return result;
  };
  const attempt = endpoint === 'push' ? engine.send() : engine.pull();
  await until(() => paused);
  engine.setOnline(false);
  release();
  await attempt;
  assert.equal(env.requests.filter((request) => request.endpoint === endpoint).length, count);
  assert.deepEqual(env.failures, []);
  if (endpoint === 'push') assert.deepEqual(engine.device.activeReplica.entries().map(({ state }) => state), ['sent']);
  engine.close();
});

for (const stop of ['close', 'handoff']) test(`a request stalled on storage does not start networking after ${stop}`, async () => {
  const env = environment(), engine = await open(env);
  const snapshot = await engine.store.read([]);
  let releaseRead;
  engine.store.read = () => new Promise((resolve) => { releaseRead = () => resolve(snapshot); });
  const request = engine.request('push', {});
  await until(() => !!releaseRead);
  if (stop === 'close') engine.close();
  else engine.coordination.release();
  releaseRead();
  await assert.rejects(request, { name: 'AbortError' });
  assert.deepEqual(env.requests, []);
  engine.close();
});

for (const stop of ['response', 'page']) test(`a pull whose ${stop} lands as the engine closes stores nothing and reports no storage failure`, async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  await engine.commit('self/probe', card());
  await engine.send();
  const request = env.transport.request.bind(env.transport), storePages = engine.storePages.bind(engine);
  if (stop === 'response') env.transport.request = async (...args) => { const answer = await request(...args); engine.close(); return answer; };
  else engine.storePages = async (...args) => { engine.close(); return storePages(...args); };
  await engine.pull();
  await assert.rejects(engine.write(null, () => {}), (error) => error instanceof CommitError && error.kind === 'store');
  assert.deepEqual(env.failures, []);
  env.options.navigator.onLine = false;
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.equal(reopened.device.activeReplica.cursorOf('self/probe').cursor, null);
  assert.deepEqual(reopened.device.activeReplica.entries().map(({ state }) => state), ['acked']);
  reopened.close();
});

test('stale sign-out cannot finish against another account after a missed invalidation', async () => {
  const env = environment(), stale = await open(env);
  env.transport.account = 'A'; await signIn(stale, 'A'); await until(() => stale.leader);
  const peerEngine = await peer(env);
  const oldView = stale.device;
  stale.coordination.channel.onmessage = null;
  peerEngine.coordination.post = () => {};
  await peerEngine.finishSignOut({ choice: 'keep' });
  env.transport.account = 'B'; await signIn(peerEngine, 'B');
  stale.device = oldView;
  assert.equal(stale.device.activeReplica.meta.account, 'A');
  await assert.rejects(stale.finishSignOut({ choice: 'keep' }), /account changed during sign-out/);
  const { device } = await peerEngine.store.read();
  assert.deepEqual({ account: device.activeReplica.meta.account, session: device.meta.session.state }, { account: 'B', session: 'held' });
  stale.close(); peerEngine.close();
});

test('a bound reader opening a foreign tree follows its own overlay and schedules both first pulls', async () => {
  const env = environment(), engine = await open(env);
  try {
    env.transport.account = 'B';
    await signIn(engine, 'B');
    await until(() => engine.leader);
    await engine.subscribe('tree/b_00000001');
    assert.deepEqual(engine.scopes(), ['self/probe', 'tree/b_00000001', 'self/overlay/b_00000001']);
    assert.equal(engine.pullDirty.has('self/overlay/b_00000001'), true);
    assert.equal(engine.readMetadata('self/overlay/b_00000001').firstPullComplete, false);
  } finally { engine.close(); }
});

test('pages that share a chunk see a board the same answer killed: its tree page applies nothing', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  const board = (life, seq) => row({ t: 'board', id: 'b_00000001', life, born: st(1), seq });
  const oak = row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 1 });
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [board(['alive', st(1)], 1)], 'tree:b_00000001': [oak] },
  }));
  const engine = await open(env);
  try {
    env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
    for (let round = 0; round < 3; round++) { engine.kickPull(); await engine.pull(); }
    assert.deepEqual(engine.device.activeReplica.confirmedRows(tree).map(({ id }) => id), ['oak']);
    const replica = engine.device.activeReplica;
    const live = (seq) => Cursor.encode({ e: 'ep-1', m: 'live', s: seq });
    const dead = board(['dead', st(2)], 2), ash = row({ t: 'tag', id: 'ash', life: ['alive', st(2)], born: st(2), seq: 2 });
    const rowWrites = [];
    const transact = engine.store.transact.bind(engine.store);
    engine.store.transact = async (...args) => {
      const answer = await transact(...args);
      rowWrites.push(answer.measurement.rowWrites);
      return answer;
    };
    const outcomes = await engine.storePages(replica.storageHandle, [
      { cursor: replica.cursorOf('self/probe').cursor, page: { scope: 'self/probe', kind: 'rows', rows: [dead], more: false, seq: 2, cursor: live(2), digest: scopeDigest([]) } },
      { cursor: replica.cursorOf(tree).cursor, page: { scope: tree, kind: 'rows', rows: [ash], more: false, seq: 2, cursor: live(2), digest: scopeDigest([oak, ash]) } },
    ]);
    assert.deepEqual(outcomes, ['applied', 'outside']);
    assert.deepEqual(rowWrites, [1]);
    assert.deepEqual(engine.device.activeReplica.known, { [tree]: 'gone', 'self/overlay/b_00000001': 'gone' });
    assert.deepEqual(engine.device.activeReplica.confirmedRows(tree).map(({ id }) => id), ['oak']);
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
    env.transport.account = 'B'; await signIn(engine, 'B'); await until(() => engine.leader);
    await engine.subscribe(tree); await engine.pull();
    const view = engine.observe(overlay);
    assert.deepEqual(view.getSnapshot().drawn, []);
    assert.equal(engine.readMetadata(overlay).firstPullComplete, true);
    await engine.commit(overlay, [{ op: 'write', t: 'mark', id: 'oak', f: { done: false } }]);
    await engine.send(); await until(() => !engine.sending);
    assert.deepEqual(engine.device.activeReplica.entries().map(({ state }) => state), ['acked']);
    const ownMark = view.getSnapshot().drawn.map((record) => ({ ...record, seq: 1, rc: env.timers.time, ru: env.timers.time }));
    engine.kickPull(); await engine.pull();
    assert.deepEqual(engine.device.activeReplica.entries(), []);
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    assert.deepEqual(env.state.toJSON().rows['acct:A/overlay/b_00000001'], [ownerMark]);
    other = await peer(env); await other.subscribe(tree);
    await until(() => [...engine.peerScopes.values()].some((scopes) => scopes.has(tree)));
    await engine.unsubscribe(tree);
    assert.deepEqual(engine.scopes(), ['self/probe', tree, overlay]);
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    await until(() => [...other.peerScopes.values()].every((scopes) => !scopes.has(tree)));
    if (denial === 'page') await other.unsubscribe(tree);
    else {
      engine.setOnline(false);
      other.close(); other = null;
    }
    await until(() => engine.scopes().length === 1);
    await engine.refresh();
    assert.deepEqual(view.getSnapshot().drawn, []);
    other?.close(); other = null;
    engine.setOnline(true);
    await engine.subscribe(tree); await engine.pull();
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    if (denial === 'frame') await engine.receiveFrame({ op: 'not-found', scope: tree, as: 'B' });
    else await engine.storePages(engine.device.activeReplica.storageHandle, [{ cursor: engine.device.activeReplica.cursorOf(tree).cursor, page: { scope: tree, kind: 'not-found' } }]);
    assert.deepEqual(engine.device.activeReplica.known, { [tree]: 'not-found', [overlay]: 'not-found' });
    assert.deepEqual(engine.scopes(), ['self/probe']);
    assert.deepEqual(view.getSnapshot().drawn, []);
    await engine.subscribe(tree);
    assert.deepEqual(engine.device.activeReplica.known, {});
    assert.deepEqual(engine.scopes(), ['self/probe', tree, overlay]);
    assert.equal(engine.readMetadata(overlay).firstPullComplete, false);
    await engine.pull();
    assert.deepEqual(view.getSnapshot().drawn, ownMark);
    assert.deepEqual(env.failures, []);
  } finally { other?.close(); engine.close(); }
});

test('an open anonymous tree resolves its overlay separately for each bound account', async () => {
  const env = environment(), engine = await open(env);
  const tree = 'tree/b_00000001', overlay = 'self/overlay/b_00000001';
  try {
    await engine.subscribe(tree);
    assert.deepEqual(engine.scopes(), [tree]);
    await assert.rejects(engine.subscribe(overlay), /tree/);
    env.transport.account = 'B'; await signIn(engine, 'B');
    assert.deepEqual(engine.scopes(), ['self/probe', tree, overlay]);
    engine.setOnline(false);
    await engine.beginSignOut(); await engine.finishSignOut({ choice: 'keep' });
    assert.deepEqual(engine.scopes(), [tree]);
    assert.deepEqual(engine.observe(overlay).getSnapshot().drawn, []);
    env.transport.account = 'A'; engine.setOnline(true); await signIn(engine, 'A');
    assert.deepEqual(engine.scopes(), ['self/probe', tree, overlay]);
    assert.deepEqual(engine.observe(overlay).getSnapshot().drawn, []);
  } finally { engine.close(); }
});

test('a tree unsubscribed before its subscribe resolves stays closed, neither pulled nor followed, and opens with the next subscribe', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
  const engine = await open(env);
  const pulled = () => env.requests.filter(({ endpoint, request }) => endpoint === 'pull' && request.scopes.some(({ scope }) => scope === tree)).length;
  const reading = () => ({ open: engine.openScopes.has(tree), scopes: engine.scopes(), pulled: pulled(), sockets: env.sockets.length });
  try {
    await Promise.all([engine.subscribe(tree), engine.unsubscribe(tree)]);
    await engine.pull();
    const closed = reading();
    await engine.subscribe(tree);
    await engine.pull();
    assert.deepEqual({ closed, reopened: reading() },
      { closed: { open: false, scopes: [], pulled: 0, sockets: 0 }, reopened: { open: true, scopes: [tree], pulled: 1, sockets: 1 } });
  } finally { engine.close(); }
});

test('a tree two products hold open stays pulled until the last of them lets it go, and an unsubscribe before its subscribe resolves closes that holder alone', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
  const engine = await open(env);
  const reading = () => ({ open: engine.openScopes.has(tree), scopes: engine.scopes() });
  try {
    await Promise.all([engine.subscribe(tree), engine.subscribe(tree)]);
    await engine.unsubscribe(tree);
    const afterFirst = reading();
    await Promise.all([engine.subscribe(tree), engine.unsubscribe(tree)]);
    const afterRaced = reading();
    await engine.unsubscribe(tree);
    const afterLast = reading();
    await engine.unsubscribe(tree);
    const afterUnpaired = reading();
    await engine.subscribe(tree);
    assert.deepEqual({ afterFirst, afterRaced, afterLast, afterUnpaired, reopened: reading() }, {
      afterFirst: { open: true, scopes: [tree] }, afterRaced: { open: true, scopes: [tree] }, afterLast: { open: false, scopes: [] },
      afterUnpaired: { open: false, scopes: [] }, reopened: { open: true, scopes: [tree] },
    });
  } finally { engine.close(); }
});

test('an anon replica whose last tree is unsubscribed has nothing to pull, and its puller run still ends following it on the live socket', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
  const engine = await open(env);
  try {
    await engine.subscribe(tree);
    await engine.pull();
    const socket = env.sockets.at(-1);
    socket.readyState = 1;
    socket.onopen();
    const followed = [...engine.live.following];
    const pulls = env.requests.filter(({ endpoint }) => endpoint === 'pull').length;
    await engine.unsubscribe(tree);
    env.timers.advance(0);
    await until(() => socket.readyState === 3);
    assert.deepEqual({ followed, following: [...engine.live.following], sent: socket.sent, running: engine.live.running,
      pulls: env.requests.filter(({ endpoint }) => endpoint === 'pull').length - pulls },
    { followed: [tree], following: [], sent: [{ op: 'sub', scopes: [tree] }, { op: 'unsub', scopes: [tree] }], running: false, pulls: 0 });
  } finally { engine.close(); }
});

test('a public tree read signed out goes from the device at a sign-in that leaves the anon replica behind a new one: none of its rows stays at rest', async () => {
  const env = environment(), tree = 'tree/b_00000001';
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })] },
  }));
  const engine = await open(env);
  const atRest = () => new Promise((resolve, reject) => {
    const request = engine.store.database.transaction('rows').objectStore('rows').getAll();
    request.onsuccess = () => resolve(request.result.map(({ value }) => value.t).sort());
    request.onerror = () => reject(request.error);
  });
  try {
    await engine.subscribe(tree);
    await engine.pull();
    const anon = engine.activeReplica();
    const read = { scopes: Object.keys(engine.device.activeReplica.confirmed), rows: await atRest() };
    env.transport.account = 'B';
    assert.equal((await signIn(engine, 'B')).complete, true);
    await engine.unsubscribe(tree);
    env.timers.advance(0);
    await until(() => engine.store.garbage.size === 0);
    const stored = (await engine.store.read()).device.replicas.map((replica) => ({ anon: replica.id === anon, state: replica.meta.state,
      scopes: Object.keys(replica.confirmed), cursors: Object.keys(replica.cursors), known: replica.known }));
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
  const stored = async () => (await engine.store.read()).device.activeReplica.known;
  try {
    await engine.subscribe(denied);
    await engine.subscribe(written);
    await engine.commit(written, [{ op: 'create', t: 'tag', id: 'oak', f: { label: 'Oak' } }]);
    await engine.pull();
    const open = await stored();
    await engine.pull();
    const pulledAgain = await stored();
    await engine.unsubscribe(denied);
    await engine.unsubscribe(written);
    await engine.pull();
    assert.deepEqual({ open, pulledAgain, closed: await stored(), entries: engine.device.activeReplica.entries().map(({ scope }) => scope) }, {
      open: { [denied]: 'not-found', [written]: 'not-found' },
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
  const stored = async () => (await engine.store.read()).device.activeReplica.known;
  try {
    env.transport.account = 'B';
    assert.equal((await signIn(engine, 'B')).complete, true);
    await engine.subscribe(denied);
    await engine.subscribe(dead);
    await engine.pull();
    const open = await stored();
    await engine.unsubscribe(denied);
    await engine.unsubscribe(dead);
    await engine.pull();
    assert.deepEqual({ open, closed: await stored(), reopened: await engine.subscribe(dead) }, {
      open: { [denied]: 'not-found', 'self/overlay/b_00000001': 'not-found', [dead]: 'gone', 'self/overlay/b_00000003': 'gone' },
      closed: { [dead]: 'gone', 'self/overlay/b_00000003': 'gone' },
      reopened: 'gone',
    });
  } finally { engine.close(); }
});

test('an opted act journals in IndexedDB, and its Undo survives a reopen, reports its wait and settles through the reference server', async () => {
  const env = environment(), engine = await open(env);
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  await until(() => engine.leader);
  await engine.commit('self/probe', card());
  await engine.send(); await engine.pull();
  const title = { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } };
  const { outcome: act } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'renamed' } }] }],
    { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: title }] }] }] } });
  await engine.send(); await engine.pull();
  assert.equal(engine.device.activeReplica.journal[0].sourceEntries[0].attempts[0].outcome, 'ok');
  env.transport.response = () => new Promise(() => {});
  const requested = await engine.requestInverse(act.gestureId);
  assert.deepEqual([requested.kind, requested.localChanged], ['pending', true]);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.find((record) => record.t === 'card').f.title[0], 'secret');
  engine.close();
  env.transport.response = null;
  const reopened = await open(env);
  assert.deepEqual(reopened.readInverseResult(requested.requestId), requested);
  await reopened.send(); await reopened.pull();
  assert.deepEqual(reopened.readInverseResult(requested.requestId), { kind: 'settled', requestId: requested.requestId,
    inverseActId: requested.inverseActId, changed: true, appliedCount: 1, skippedCount: 0 });
  assert.equal(reopened.device.activeReplica.confirmedRows('self/probe')[0].f.title[0], 'secret');
  const inverse = env.events.filter(({ name }) => name === 'sync-inverse').map(({ props }) => props);
  assert.equal(inverse.length, 3);
  assert.deepEqual(inverse[0], { outcome: 'pending' });
  assert.deepEqual(Object.keys(inverse[1]).sort(), ['ageMs', 'outcome', 'waiting']);
  assert.deepEqual([inverse[1].outcome, inverse[1].waiting], ['pending', 1]);
  assert.ok(Number.isSafeInteger(inverse[1].ageMs) && inverse[1].ageMs >= 0);
  assert.deepEqual(inverse[2], { outcome: 'settled', applied: 1, skipped: 0 });
  assert.deepEqual(reopened.device.activeReplica.journal, []);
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
  const engine = await open(env);
  env.transport.account = 'A'; await signIn(engine, 'A'); await until(() => engine.leader);
  for (let round = 0; round < 3; round++) { engine.kickPull(); await engine.pull(); }
  env.state = push({ state: env.state, registry, product, account: 'A', serverNow: env.timers.time, request: { replica: 'rp_0000000000000000000000000000000b',
    account: 'A', ackThrough: 0, intents: [{ n: 1, scope: tree, d: [{ ...oak, life: ['dead', st(2, 0, OTHER)] }] }] } }).state;
  engine.kickPull(); await engine.pull();
  const deathSeq = serverOak().seq;
  assert.deepEqual(engine.device.activeReplica.confirmedRows(tree), []);
  engine.close();

  const reopened = await open(env);
  const life = { scope: tree, t: 'tag', id: 'oak', slot: { kind: 'life' } };
  const label = { scope: tree, t: 'tag', id: 'oak', slot: { kind: 'field', name: 'label' } };
  const { outcome: act } = await reopened.commitAct([{ scope: tree, changes: [{ op: 'revive', t: 'tag', id: 'oak', f: { label: 'Next' } }] }],
    { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restoreTree',
      targets: [{ target: life, defaultValue: 'dead' }, { target: label, defaultValue: 'Oak' }] }] }] } });
  assert.deepEqual(reopened.device.activeReplica.journal[0].sourceEntries[0].preimages.map(({ rowSeq }) => rowSeq), [deathSeq, deathSeq]);
  await reopened.send(); await reopened.pull();
  assert.deepEqual([serverOak().life[0], serverOak().f.label[0]], ['alive', 'Next']);
  const requested = await reopened.requestInverse(act.gestureId);
  await reopened.send(); await reopened.pull();
  assert.deepEqual(reopened.readInverseResult(requested.requestId), { kind: 'settled', requestId: requested.requestId,
    inverseActId: requested.inverseActId, changed: true, appliedCount: 2, skippedCount: 0 });
  assert.deepEqual([serverOak().life[0], serverOak().f.label[0]], ['dead', 'Oak']);
  assert.deepEqual(reopened.device.activeReplica.confirmedRows(tree), []);
  assert.deepEqual(env.failures, []);
  reopened.close();
});

test('a Redo asked signed out on a fresh browser draws the day and waits for an epoch, and goes up once the first pull gives the replica one', async () => {
  const env = environment(), engine = await open(env);
  const day = { scope: 'self/probe', t: 'day', id: '2026-11-24' };
  const score = { ...day, slot: { kind: 'field', name: 'score' } };
  const { outcome: act } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'put', t: 'day', id: day.id, f: { score: 5 } }], opts: { hold: true } }],
    { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: score, defaultValue: 0 }] }] }] } });
  const cancelled = await engine.requestInverse(act.gestureId);
  const redo = await engine.requestInverse(cancelled.inverseActId);
  assert.deepEqual([cancelled.kind, redo.kind, redo.localChanged], ['cancelled', 'pending', true]);
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  await until(() => engine.leader);
  await engine.send();
  assert.deepEqual([engine.device.activeReplica.meta.serverEpoch, env.requests.filter(({ endpoint }) => endpoint === 'push').length], [null, 0]);
  assert.equal(engine.observe('self/probe').getSnapshot().drawn.find((record) => record.t === 'day').f.score[0], 5);
  engine.kickPull();
  await engine.pull();
  assert.equal(engine.device.activeReplica.meta.serverEpoch, 'ep-1');
  env.timers.advance(0);
  await until(() => engine.readInverseResult(redo.requestId).kind === 'settled');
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
    signedOut: async (engine) => {
      const day = { scope: 'self/probe', t: 'day', id: '2026-11-24' };
      const { outcome: act } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'put', t: 'day', id: day.id, f: { score: 5 } }], opts: { hold: true } }],
        { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore',
          targets: [{ target: { ...day, slot: { kind: 'field', name: 'score' } }, defaultValue: 0 }] }] }] } });
      return engine.requestInverse((await engine.requestInverse(act.gestureId)).inverseActId);
    },
    whilePulling: { hellos: 0, pushes: 0, epoch: null },
    afterPull: { hellos: 1, pushes: 1, epoch: 'ep-1' },
  },
  'an entry held back behind a held put asks nothing during the hold, and both go up once it ends': {
    signedIn: async (engine) => {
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
  const pulls = [];
  let pullsFlow = false;
  const request = env.transport.request.bind(env.transport);
  env.transport.request = (endpoint, body, options) => (endpoint === 'pull' && !pullsFlow
    ? new Promise((resolve) => pulls.push(() => resolve(request(endpoint, body, options)))) : request(endpoint, body, options));
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);
  await until(() => engine.leader);
  await signedIn?.(engine);
  const run = async (ms) => {
    for (let at = 0; at < ms; at += 100) {
      env.timers.advance(100);
      for (let k = 0; k < 40; k++) await tick();
    }
  };
  const sent = () => ({ hellos: env.requests.filter(({ endpoint }) => endpoint === 'hello').length - hellosAtSignIn,
    pushes: env.requests.filter(({ endpoint }) => endpoint === 'push').length, epoch: engine.device.activeReplica.meta.serverEpoch });
  const hellosAtSignIn = env.requests.filter(({ endpoint }) => endpoint === 'hello').length;
  await run(20_000);
  assert.deepEqual(sent(), whilePulling);
  pullsFlow = true;
  for (const answer of pulls) answer();
  await run(5_000);
  assert.deepEqual(sent(), afterPull);
  if (redo) assert.deepEqual(engine.readInverseResult(redo.requestId), { kind: 'settled', requestId: redo.requestId,
    inverseActId: redo.inverseActId, changed: true, appliedCount: 1, skippedCount: 0 });
  engine.close();
});

// engine.md §7.10: an online sign-out flushes what the sender can send, and the leader's sender round that finds
// nothing ends the flush at once, whichever tab began it and whether the outbox is empty or holds entries the sender
// cannot send yet. Every pull hangs, as the first after sign-in may, so a Redo waiting for an epoch stays at its barrier.
const flushes = {
  'begun by the leader with nothing in the outbox': { signedOut: async () => {}, signsOut: (leader) => leader },
  'begun by another tab while the outbox holds a Redo the sender cannot send until an epoch': {
    signedOut: async (engine) => {
      const day = { scope: 'self/probe', t: 'day', id: '2026-11-24' };
      const { outcome: act } = await engine.commitAct([{ scope: 'self/probe', changes: [{ op: 'put', t: 'day', id: day.id, f: { score: 5 } }], opts: { hold: true } }],
        { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore',
          targets: [{ target: { ...day, slot: { kind: 'field', name: 'score' } }, defaultValue: 0 }] }] }] } });
      await engine.requestInverse((await engine.requestInverse(act.gestureId)).inverseActId);
    },
    signsOut: (_leader, other) => other,
  },
};
for (const [name, { signedOut, signsOut }] of Object.entries(flushes)) test(`an online sign-out ends its flush at once, ${name}`, async () => {
  const env = environment(), leader = await open(env);
  await signedOut(leader);
  const request = env.transport.request.bind(env.transport);
  env.transport.request = (endpoint, body, options) => (endpoint === 'pull' ? new Promise(() => {}) : request(endpoint, body, options));
  env.transport.account = 'A';
  assert.equal((await signIn(leader, 'A')).complete, true);
  await until(() => leader.leader);
  const other = await peer(env);
  for (let k = 0; k < 20; k++) { env.timers.advance(0); await tick(); }
  const unsent = leader.device.activeReplica.entries().filter(({ state }) => state === 'ready').length;
  const begun = env.timers.time;
  let asked = false;
  const question = signsOut(leader, other).beginSignOut().then((answer) => { asked = true; return answer; });
  while (!asked && env.timers.time - begun < 2 * leader.limits.SIGNOUT_FLUSH_MS) {
    env.timers.advance(20);
    for (let k = 0; k < 5; k++) await tick();
  }
  await question;
  assert.ok(env.timers.time - begun <= 200, `the flush ended after ${env.timers.time - begun} ms`);
  assert.deepEqual([leader.device.activeReplica.entries().filter(({ state }) => state === 'ready').length,
    env.requests.filter(({ endpoint }) => endpoint === 'push').length], [unsent, 0]);
  leader.close(); other.close();
});
