// The order a sign-out takes across the device's replicas, over two stores that hold the probe product's records.

import test from 'node:test';
import assert from 'node:assert/strict';

import { SyncReplicas, SyncSession } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { ReplicaTransitions } from '../../../src/shell/auth/replicaTransitions.js';
import { readDevice } from '../../platform/sync/device.js';
import { openEngine, standIn } from '../../platform/sync/face.js';
import { environment, until } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';

// A started engine of `product`'s store in the browser `env`, its leader, bound to account A unless `anon`.
async function started(env, product, { anon = false } = {}) {
  env.transport.account = 'A';
  const engine = await openEngine({ ...env.options, storeName: new StoreName(product) });
  engine.observe('self/probe');
  await engine.start();
  await until(() => engine.leader);
  if (!anon) assert.equal((await signIn(engine, 'A')).complete, true);
  return engine;
}

// The transitions of a page whose replicas `engines` opened, by product, the first of them the seat's.
function transitionsOver(engines) {
  const sessions = Object.entries(engines).map(([product, engine]) => {
    const session = new SyncSession({ product, storeName: new StoreName(product), base: '' });
    session.engine = engine;
    return session;
  });

  return new ReplicaTransitions({
    replicas: new SyncReplicas(sessions),
    seat: { willChange: async () => {} },
    questions: { signOutBegins: async () => {}, signOutForgets: async () => ({}), signOutWords: async (question) => question },
    room: { signOutFence: () => () => {}, cleanupDevice: async () => {} },
  });
}

const held = (engine) => [engine.getSnapshot().state, engine.getSnapshot().account];
const device = (env, product) => readDevice({ ...env.options, storeName: new StoreName(product) });
const card = (id) => [{ op: 'create', t: 'card', id, f: { title: 'Big task' } }];

test('a Keep that fails leaves its replica bound and fails the account change, while one another tab signed out first is done', async () => {
  const env = environment();
  const engine = standIn(await started(env, 'roadmap'), ['finishSignOut']);
  const other = await openEngine({ ...env.tab().options, storeName: new StoreName('roadmap'), newActor: () => 'r_bbbbbbbbbbbb' });
  const transitions = transitionsOver({ roadmap: engine });
  const { finishSignOut } = engine;

  engine.finishSignOut = async () => { throw new Error('the write failed'); };
  await assert.rejects(transitions.keepAndSignOut(transitions.replicas.sessions), /the write failed/);
  const failed = held(engine);

  engine.finishSignOut = async (answer) => {
    await other.finishSignOut({ choice: 'keep' });
    return finishSignOut(answer);
  };
  await transitions.keepAndSignOut(transitions.replicas.sessions);

  assert.deepEqual({ failed, done: held(engine) }, { failed: ['bound', 'A'], done: ['anon', null] });
  engine.close();
  other.close();
});

test('every product hears that the seat changes before the first store leaves, and what it saves then is asked about', async () => {
  const env = environment();
  const roadmap = await started(env, 'roadmap');
  const gym = await started(env, 'gym');
  env.connect(false);
  const transitions = transitionsOver({ roadmap, gym });
  const heard = [];
  let saves = () => gym.commit('self/probe', card('card00000001'));
  transitions.seat.willChange = async (session) => {
    heard.push([session.product, held(roadmap), held(gym)]);
    if (session.product === 'gym') { await saves(); saves = async () => {}; }
  };

  const question = await transitions.beginSignOut();
  const asked = await transitions.finishSignOut('discard', question);
  const left = [held(roadmap), held(gym)];
  const finished = await transitions.finishSignOut('discard', asked);

  assert.deepEqual({ counted: [question.counted.length, asked.counted.length], left, finished, heard, gone: [held(roadmap), held(gym)] }, {
    counted: [0, 1],
    left: [['bound', 'A'], ['bound', 'A']],
    finished: { complete: true },
    heard: [['roadmap', ['bound', 'A'], ['bound', 'A']], ['gym', ['bound', 'A'], ['bound', 'A']],
      ['roadmap', ['bound', 'A'], ['bound', 'A']], ['gym', ['bound', 'A'], ['bound', 'A']]],
    gone: [['anon', null], ['anon', null]],
  });
  roadmap.close();
  gym.close();
});

test('a sign-out one replica cannot begin cancels the sign-outs it began beside it, and a Cancel after it leaves another tab\'s sign-out standing', async () => {
  const env = environment();
  const roadmap = await started(env, 'roadmap');
  const gym = await started(env, 'gym');
  const otherTab = await openEngine({ ...env.tab().options, storeName: new StoreName('gym'), newActor: () => 'r_bbbbbbbbbbbb' });
  await otherTab.start();
  env.connect(false);
  await otherTab.beginSignOut();
  const { signOut } = (await device(env, 'gym')).meta;
  const transitions = transitionsOver({ roadmap, gym });

  const refused = await transitions.beginSignOut().catch((error) => error.message);
  await transitions.cancelSignOut();
  await gym.refresh();

  const devices = { roadmap: await device(env, 'roadmap'), gym: await device(env, 'gym') };
  assert.deepEqual({ refused, held: [roadmap, gym].map(held), signOut: [devices.roadmap.meta.signOut, devices.gym.meta.signOut],
    phase: signOut.phase,
    locks: env.locks.held.map(({ name }) => name).filter((name) => name.startsWith('wm-signout')) }, {
    refused: 'sign-out already in progress',
    held: [['bound', 'A'], ['bound', 'A']],
    signOut: [undefined, signOut],
    phase: 'decision',
    locks: [signOut.holder],
  });
  for (const engine of [roadmap, gym, otherTab]) engine.close();
});

test('a sign-out asks again before any replica signs out when a replica bound since was never asked, and then finishes exactly what it asked', async () => {
  const env = environment();
  const roadmap = await started(env, 'roadmap');
  const gym = await started(env, 'gym', { anon: true });
  env.connect(false);
  const transitions = transitionsOver({ roadmap, gym });

  const first = await transitions.beginSignOut();
  await signIn(gym, 'A');
  await gym.commit('self/probe', card('card0001'));
  const second = await transitions.finishSignOut('discard', first);
  const between = [roadmap, gym].map(held);
  const finished = await transitions.finishSignOut('discard', second);

  const { replicas } = await device(env, 'gym');
  assert.deepEqual({ first: first.parts.length, second: { unsent: second.unsent, parts: second.parts.length }, between, finished,
    after: [roadmap, gym].map(held), gymWork: replicas.map((replica) => [replica.meta.state, replica.entries().length]) }, {
    first: 1,
    second: { unsent: 1, parts: 2 },
    between: [['bound', 'A'], ['bound', 'A']],
    finished: { complete: true },
    after: [['anon', null], ['anon', null]],
    gymWork: [['anon', 0]],
  });
  for (const engine of [roadmap, gym]) engine.close();
});

test('a sign-out whose work changed in a later replica since its question asks again before an earlier replica signs out', async () => {
  const env = environment();
  const roadmap = await started(env, 'roadmap');
  const gym = await started(env, 'gym');
  env.connect(false);
  await roadmap.commit('self/probe', card('card0001'));
  await gym.commit('self/probe', card('card0002'));
  const transitions = transitionsOver({ roadmap, gym });

  const first = await transitions.beginSignOut();
  await gym.commit('self/probe', card('card0003'));
  const second = await transitions.finishSignOut('discard', first);
  const between = [roadmap, gym].map(held);
  const finished = await transitions.finishSignOut('discard', second);

  assert.deepEqual({ first: first.parts.map(({ question }) => question.unsent), second: second.parts.map(({ question }) => question.unsent),
    between, finished, after: [roadmap, gym].map(held) }, {
    first: [1, 1],
    second: [1, 2],
    between: [['bound', 'A'], ['bound', 'A']],
    finished: { complete: true },
    after: [['anon', null], ['anon', null]],
  });
  for (const engine of [roadmap, gym]) engine.close();
});
