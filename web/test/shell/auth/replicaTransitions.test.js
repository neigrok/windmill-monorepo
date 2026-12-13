import test from 'node:test';
import assert from 'node:assert/strict';

import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { registry } from '../../../src/platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { ReplicaTransitions } from '../../../src/shell/auth/replicaTransitions.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { environment, until } from '../../platform/sync/fakes.js';
import { productScope, registryAt, row, serverState, st } from '../../platform/sync/oracle-adapters/fixtures.js';

// A started engine of the store `storeName` in `env`, its leader, its credential deletions recorded in `cleared`.
async function started(env, storeName, cleared = []) {
  const engine = await BrowserSyncEngine.open({ ...env.options, storeName, credentials: { clear: async (account) => { cleared.push(account); return true; } } });
  engine.observe('self/probe');
  await engine.start();
  await until(() => engine.leader);
  return engine;
}

// A page's replica of the store `storeName` its `engine` opened, serving `products`.
function opened(engine, storeName, products) {
  const session = new SyncSession({ registry: products.includes('probe') ? registryAt(17) : registry, storeName, base: '', products });
  session.engine = engine;
  return session;
}

// The order across `replicas`, its seat, product questions and room recording what each was asked, by store.
function ordered(replicas) {
  const asked = [];
  const named = (session) => session.storeName.database();
  const transitions = new ReplicaTransitions({
    replicas,
    seat: { willChange: async (session) => { asked.push(['willChange', named(session)]); } },
    questions: {
      adoptionAnswer: async () => null,
      signInWords: async () => null,
      signOutBegins: async (session) => { asked.push(['signOutBegins', named(session)]); },
      signOutForgets: async () => ({}),
      signOutWords: async (question) => question,
    },
    room: {
      signOutFence: () => () => {},
      cleanupDevice: async (session) => {
        const change = session.engine.device.meta.deviceCleanup;
        if (!change) return;
        asked.push(['cleanupDevice', named(session)]);
        await session.engine.clearDeviceCleanup(change);
      },
    },
  });
  return { transitions, asked };
}

const held = (engine) => [engine.device.activeReplica.meta.state, engine.device.activeReplica.meta.account ?? null];
const card = (id) => [{ op: 'create', t: 'card', id, f: { title: 'Big task' } }];

test('a Cancel after another tab answered the same sign-in changes nothing: the store stays bound to the account, and its credential stays', async () => {
  const env = environment();
  env.state = new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') },
    rows: { 'acct:A/probe': [row({ t: 'card', id: 'card0000', life: ['alive', st(1)], born: st(1), f: { title: ['Kept', st(1)] }, seq: 1 })] } }));
  const cleared = [];
  const tab = await started(env, StoreName.shared(), cleared);
  const other = await BrowserSyncEngine.open({ ...env.options, newActor: () => 'r_bbbbbbbbbbbb' });
  await other.start();
  await tab.commit('self/probe', card('card0001'));
  const { transitions } = ordered(new SyncReplicas([opened(tab, StoreName.shared(), ['journal'])]));

  env.transport.account = 'A';
  const asked = await transitions.signIn({ id: 'A', name: 'Ada' }, 1);
  const answered = await other.signIn('A', { decisions: { probe: 'add' }, counted: { probe: asked.question.counted } });
  const cancelled = await transitions.cancelSignIn();
  await tab.refresh();

  assert.deepEqual({ asked: asked.question.product, answered: answered.complete, cancelled, held: held(tab),
    pendingSignIn: tab.device.meta.pendingSignIn, clearCredential: tab.device.meta.clearCredential, cleared }, {
    asked: 'probe', answered: true, cancelled: false, held: ['bound', 'A'], pendingSignIn: undefined, clearCredential: undefined, cleared: [],
  });
  tab.close();
  other.close();
});

test('a Cancel gives up the sign-in the replica that asked still holds, and signs out with Keep the replica the sign-in bound before it asked, each store deleting the credential it owes', async () => {
  const shared = environment();
  const rails = environment();
  rails.state = new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') },
    rows: { 'acct:A/probe': [row({ t: 'card', id: 'card0000', life: ['alive', st(1)], born: st(1), f: { title: ['Kept', st(1)] }, seq: 1 })] } }));
  const cleared = [];
  const sharedEngine = await started(shared, StoreName.shared(), cleared);
  const railsEngine = await started(rails, new StoreName('probe'), cleared);
  await railsEngine.commit('self/probe', card('card0001'));
  const { transitions, asked } = ordered(new SyncReplicas([opened(sharedEngine, StoreName.shared(), ['journal']), opened(railsEngine, new StoreName('probe'), ['probe'])]));

  shared.transport.account = 'A';
  rails.transport.account = 'A';
  const question = await transitions.signIn({ id: 'A', name: 'Ada' }, 1);
  const bound = [held(sharedEngine), held(railsEngine)];
  const cancelled = await transitions.cancelSignIn();

  assert.deepEqual({ question: question.question.product, bound, cancelled, after: [held(sharedEngine), held(railsEngine)],
    pendingSignIn: railsEngine.device.meta.pendingSignIn, cleared, asked }, {
    question: 'probe',
    bound: [['bound', 'A'], ['anon', null]],
    cancelled: true,
    after: [['anon', null], ['anon', null]],
    pendingSignIn: undefined,
    cleared: ['A', 'A'],
    asked: [['willChange', 'wm-sync'], ['willChange', 'wm-sync/probe'], ['willChange', 'wm-sync'], ['cleanupDevice', 'wm-sync']],
  });
  sharedEngine.close();
  railsEngine.close();
});

test('a sign-out one replica cannot begin cancels the sign-outs it began beside it, and a Cancel after it leaves another tab\'s sign-out standing', async () => {
  const shared = environment();
  const rails = environment();
  shared.transport.account = 'A';
  rails.transport.account = 'A';
  const sharedEngine = await started(shared, StoreName.shared());
  const railsEngine = await started(rails, new StoreName('probe'));
  await sharedEngine.signIn('A');
  await railsEngine.signIn('A');
  const otherTab = await BrowserSyncEngine.open({ ...rails.options, storeName: new StoreName('probe'), newActor: () => 'r_bbbbbbbbbbbb' });
  await otherTab.start();
  for (const engine of [sharedEngine, railsEngine, otherTab]) engine.online = false;
  await otherTab.beginSignOut();
  const othersSignOut = structuredClone(otherTab.device.meta.signOut);
  const { transitions } = ordered(new SyncReplicas([opened(sharedEngine, StoreName.shared(), ['journal']), opened(railsEngine, new StoreName('probe'), ['probe'])]));

  const refused = await transitions.beginSignOut().catch((error) => error.message);
  await transitions.cancelSignOut();
  await railsEngine.refresh();
  const locks = (env) => env.locks.held.map(({ name }) => name.replace(/[0-9a-f-]{36}$/, '<uuid>'));

  assert.deepEqual({ refused, held: [held(sharedEngine), held(railsEngine)],
    signOut: [sharedEngine.device.meta.signOut, railsEngine.device.meta.signOut], sharedOpen: sharedEngine.releaseSignOut,
    locks: [locks(shared).filter((name) => name.startsWith('wm-signout')), locks(rails).filter((name) => name.startsWith('wm-signout'))] }, {
    refused: 'sign-out already in progress',
    held: [['bound', 'A'], ['bound', 'A']],
    signOut: [undefined, othersSignOut],
    sharedOpen: null,
    locks: [[], ['wm-signout:<uuid>']],
  });
  sharedEngine.close();
  railsEngine.close();
  otherTab.close();
});

test('a sign-out asks again before any replica signs out when a replica bound since was never asked, and then finishes exactly what it asked', async () => {
  const shared = environment();
  const rails = environment();
  shared.transport.account = 'A';
  const sharedEngine = await started(shared, StoreName.shared());
  const railsEngine = await started(rails, new StoreName('probe'));
  await sharedEngine.signIn('A');
  for (const engine of [sharedEngine, railsEngine]) engine.online = false;
  const { transitions } = ordered(new SyncReplicas([opened(sharedEngine, StoreName.shared(), ['journal']), opened(railsEngine, new StoreName('probe'), ['probe'])]));

  const first = await transitions.beginSignOut();
  rails.transport.account = 'A';
  railsEngine.online = true;
  await railsEngine.signIn('A');
  railsEngine.online = false;
  await railsEngine.commit('self/probe', card('card0001'));
  const second = await transitions.finishSignOut('discard', first);
  const between = [held(sharedEngine), held(railsEngine)];
  const finished = await transitions.finishSignOut('discard', second);

  assert.deepEqual({ first: first.parts.length, second: { unsent: second.unsent, parts: second.parts.length }, between, finished,
    after: [held(sharedEngine), held(railsEngine)], railsWork: railsEngine.device.replicas.map((replica) => [replica.meta.state, replica.entries().length]) }, {
    first: 1,
    second: { unsent: 1, parts: 2 },
    between: [['bound', 'A'], ['bound', 'A']],
    finished: { complete: true },
    after: [['anon', null], ['anon', null]],
    railsWork: [['anon', 0]],
  });
  sharedEngine.close();
  railsEngine.close();
});

test('a sign-out whose work changed in a later replica since its question asks again before an earlier replica signs out', async () => {
  const shared = environment();
  const rails = environment();
  shared.transport.account = 'A';
  rails.transport.account = 'A';
  const sharedEngine = await started(shared, StoreName.shared());
  const railsEngine = await started(rails, new StoreName('probe'));
  await sharedEngine.signIn('A');
  await railsEngine.signIn('A');
  for (const engine of [sharedEngine, railsEngine]) engine.online = false;
  await sharedEngine.commit('self/probe', card('card0001'));
  await railsEngine.commit('self/probe', card('card0002'));
  const { transitions } = ordered(new SyncReplicas([opened(sharedEngine, StoreName.shared(), ['journal']), opened(railsEngine, new StoreName('probe'), ['probe'])]));

  const first = await transitions.beginSignOut();
  await railsEngine.commit('self/probe', card('card0003'));
  const second = await transitions.finishSignOut('discard', first);
  const between = [held(sharedEngine), held(railsEngine)];
  const finished = await transitions.finishSignOut('discard', second);

  assert.deepEqual({ first: first.parts.map(({ question }) => question.unsent), second: second.parts.map(({ question }) => question.unsent),
    between, finished, after: [held(sharedEngine), held(railsEngine)] }, {
    first: [1, 1],
    second: [1, 2],
    between: [['bound', 'A'], ['bound', 'A']],
    finished: { complete: true },
    after: [['anon', null], ['anon', null]],
  });
  sharedEngine.close();
  railsEngine.close();
});

test('a finished sign-out gives up the sign-in a replica that never bound still holds of the account, so no start resumes it, and owes its credential\'s deletion', async () => {
  const shared = environment();
  const rails = environment();
  shared.transport.account = 'A';
  const cleared = [];
  const sharedEngine = await started(shared, StoreName.shared(), cleared);
  const railsEngine = await started(rails, new StoreName('probe'), cleared);
  await sharedEngine.signIn('A');
  const paused = await railsEngine.signIn('A');
  const holding = structuredClone(railsEngine.device.meta.pendingSignIn);
  sharedEngine.online = false;
  const { transitions } = ordered(new SyncReplicas([opened(sharedEngine, StoreName.shared(), ['journal']), opened(railsEngine, new StoreName('probe'), ['probe'])]));

  const question = await transitions.beginSignOut();
  const finished = await transitions.finishSignOut('keep', question);

  assert.deepEqual({ paused, holding, finished, after: [held(sharedEngine), held(railsEngine)], pendingSignIn: railsEngine.device.meta.pendingSignIn,
    owed: railsEngine.device.meta.clearCredential, cleared }, {
    paused: { complete: false, authPaused: true },
    holding: { account: 'A' },
    finished: { complete: true },
    after: [['anon', null], ['anon', null]],
    pendingSignIn: undefined,
    owed: 'A',
    cleared: [],
  });
  sharedEngine.close();
  railsEngine.close();
});
