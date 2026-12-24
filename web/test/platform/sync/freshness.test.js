import test from 'node:test';
import assert from 'node:assert/strict';
import { isStaleTurn } from '../../../src/platform/agent/turn.js';
import { openEngine } from './face.js';
import { environment } from './fakes.js';
import { signIn } from './signIn.js';

test('two replicas with skewed clocks expose the same server age only on their actual live scope', async () => {
  const engines = [];
  try {
    for (const skew of [-900000, 900000]) {
      const env = environment();
      env.timers.time = 2_000_000;
      env.options.now = () => env.timers.time + skew;
      for (const endpoint of ['hello', 'pull', 'push']) env.transport.on(endpoint, async (serve) => {
        const answer = await serve();
        for (const time of [answer.timing.send, answer.timing.recv]) time.wall += skew;
        return answer;
      });

      const engine = await openEngine(env.options); engines.push(engine);
      engine.observe('self/probe');
      await engine.start();
      env.transport.account = 'A';
      await signIn(engine, 'A');
      await env.pass();
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });

      env.sockets.at(-1).opens();
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: true, serverNow: 2_000_000 });
      assert.equal(isStaleTurn({ state: 'running', serverUpdatedAt: 200000 }, engine.freshness('self/probe')), true);
      assert.equal(isStaleTurn({ state: 'running', serverUpdatedAt: 200001 }, engine.freshness('self/probe')), false);
      assert.deepEqual(engine.freshness('tree/unfollowed'), { syncLive: false, serverNow: null });

      const leaving = engine.beginSignOut();
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });
      await env.passUntil(leaving);
      await engine.cancelSignOut();
      await env.pass();
      env.sockets.at(-1).opens();
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: true, serverNow: env.timers.time });

      env.connect(false);
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });
    }
  } finally { for (const engine of engines) engine.close(); }
});

test('staleness never uses a local clock, missing server time, or a non-running state', () => {
  for (const freshness of [{ syncLive: false, serverNow: 9e12 }, { syncLive: true, serverNow: null }, { syncLive: false, serverNow: null }])
    assert.equal(isStaleTurn({ state: 'running', serverUpdatedAt: 0 }, freshness), false);
  assert.equal(isStaleTurn({ state: 'completed', serverUpdatedAt: 0 }, { syncLive: true, serverNow: 9e12 }), false);
  assert.equal(isStaleTurn({ state: 'running', serverUpdatedAt: null }, { syncLive: true, serverNow: 9e12 }), false);
});

test('a bound replica whose session lapsed is fresh again only once its live scope reconnects after the next session of its account', async () => {
  const env = environment();
  const engine = await openEngine(env.options);
  try {
    engine.observe('self/probe');
    await engine.start();
    env.transport.account = 'A';
    await signIn(engine, 'A');
    await env.pass();
    env.sockets.at(-1).opens();
    const live = engine.freshness('self/probe').syncLive;

    await engine.hearSession(null);
    const lapsed = engine.freshness('self/probe');
    await engine.hearSession({ id: 'ses_second', account: 'A', pushedReplica: null });
    const resumed = engine.freshness('self/probe');
    await env.pass();
    env.sockets.at(-1).opens();

    assert.deepEqual({ live, lapsed, resumed, reconnected: engine.freshness('self/probe').syncLive },
      { live: true, lapsed: { syncLive: false, serverNow: null }, resumed: { syncLive: false, serverNow: null }, reconnected: true });
  } finally { engine.close(); }
});

test('a scope is pulled since start only by a pull asked after the engine started, in its own tab or told by the leader', async () => {
  const env = environment();
  const engines = [];
  const booted = async () => (await env.device()).activeReplica.cursorOf('self/probe').booted;
  try {
    const a = await openEngine(env.options); engines.push(a);
    a.observe('self/probe');
    await a.start();
    env.transport.account = 'A';
    await signIn(a, 'A');
    assert.equal(a.pulledSinceStart('self/probe'), false);
    await env.pass();
    assert.equal(a.pulledSinceStart('self/probe'), true);
    assert.equal(await booted(), true);

    // A pull the leader asked before a second tab started proves nothing to that tab, though it lands after.
    const pulled = env.transport.hold('pull');
    env.page.show();
    await env.pass();
    assert.equal(pulled.waiting, 1);
    env.timers.time += 10;
    const b = await openEngine(env.tab().options); engines.push(b);
    b.observe('self/probe');
    await b.start();
    await env.pass();
    let heard = 0;
    b.observeEngine(() => { heard += 1; });
    let told;
    env.transport.on('pull', async (serve) => { told = [Boolean(b.leader), b.pulledSinceStart('self/probe'), await booted()]; return serve(); });
    pulled.release();
    await env.pass();
    assert.deepEqual(told, [false, false, true]);

    // The leader's next pull is told, once the second tab has read the store again, and its observers hear it.
    assert.equal(b.pulledSinceStart('self/probe'), true);
    assert.ok(heard > 0);

    // A reload starts with nothing pulled, though its stored cursor says the scope was pulled once.
    a.close(); b.close();
    const c = await openEngine(env.tab().options); engines.push(c);
    c.observe('self/probe');
    await c.start();
    assert.equal(await booted(), true);
    assert.equal(c.pulledSinceStart('self/probe'), false);
    await env.pass();
    assert.equal(c.pulledSinceStart('self/probe'), true);
  } finally { for (const engine of engines) engine.close(); }
});

// A tab's start is answered with one pull asked after it: the leader answers its hello, the tab posts its scopes to that answer, none
// among them, and the leader pulls every scope on a peer's scopes (engine.md §7.9).
test('a tab that starts beside an idle leader is pulled for once, and one left leader when the first closes pulls for itself', async () => {
  const env = environment();
  const engines = [];
  const pulls = () => env.requests.filter(({ endpoint }) => endpoint === 'pull').length;
  try {
    const a = await openEngine(env.options); engines.push(a);
    a.observe('self/probe');
    await a.start();
    env.transport.account = 'A';
    await signIn(a, 'A');
    await env.pass();
    env.sockets.at(-1).opens();
    await env.pass();

    // The leader is idle, followed live with no pull due, when a second tab opens the journal, which holds no tree open.
    const idle = pulls();
    await env.pass();
    assert.equal(pulls(), idle);
    env.timers.time += 1;
    const b = await openEngine(env.tab().options); engines.push(b);
    b.observe('self/probe');
    await b.start();
    await env.pass();
    assert.deepEqual({ leads: Boolean(b.leader), pulls: pulls() - idle, pulled: b.pulledSinceStart('self/probe') },
      { leads: false, pulls: 1, pulled: true });

    // A third tab starts while the leader's pull for it hangs, and the leader closes before it answers: the tab left leader pulls.
    const hanging = env.transport.hold('pull', 1);
    const c = await openEngine(env.tab().options); engines.push(c);
    c.observe('self/probe');
    await c.start();
    await env.pass();
    assert.equal(hanging.waiting, 1);
    a.close(); b.close();
    await env.pass();
    assert.equal(c.leader, true);
    assert.equal(c.pulledSinceStart('self/probe'), true);
    hanging.release();
  } finally { for (const engine of engines) engine.close(); }
});
