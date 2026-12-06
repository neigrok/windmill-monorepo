import test from 'node:test';
import assert from 'node:assert/strict';
import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { isStaleTurn } from '../../../src/platform/agent/turn.js';
import { environment, tick, until } from './fakes.js';

test('two replicas with skewed clocks expose the same server age only on their actual live scope', async () => {
  const engines = [];
  try {
    for (const skew of [-900000, 900000]) {
      const env = environment();
      env.timers.time = 2_000_000;
      env.options.now = () => env.timers.time + skew;
      const request = env.transport.request.bind(env.transport);
      env.transport.request = async (...args) => {
        const value = await request(...args);
        for (const time of [value.timing.send, value.timing.recv]) time.wall += skew;
        return value;
      };
      const engine = await BrowserSyncEngine.open(env.options); engines.push(engine); engine.boot = 'test';
      engine.observe('self/probe'); await engine.start(); await until(() => engine.leader);
      env.transport.account = 'A'; await engine.signIn('A'); await until(() => engine.leader);
      await engine.pull();
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });
      engine.follow();
      const socket = env.sockets.at(-1);
      assert.ok(socket); socket.readyState = 1; socket.onopen();
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: true, serverNow: 2_000_000 });
      assert.equal(isStaleTurn({ state: 'running', serverUpdatedAt: 200000 }, engine.freshness('self/probe')), true);
      assert.equal(isStaleTurn({ state: 'running', serverUpdatedAt: 200001 }, engine.freshness('self/probe')), false);
      assert.deepEqual(engine.freshness('tree/unfollowed'), { syncLive: false, serverNow: null });
      engine.signOutOpening = true;
      assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });
      engine.signOutOpening = false;
      engine.setOnline(false);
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

test('reauthenticating the bound account fences freshness until its live scope reconnects', async () => {
  const env = environment();
  const engine = await BrowserSyncEngine.open(env.options);
  try {
    engine.boot = 'test'; engine.observe('self/probe'); await engine.start(); await until(() => engine.leader);
    env.transport.account = 'A'; await engine.signIn('A'); await until(() => engine.leader); await engine.pull(); engine.follow();
    const socket = env.sockets.at(-1); socket.readyState = 1; socket.onopen();
    assert.equal(engine.freshness('self/probe').syncLive, true);
    let release, reached;
    const entered = new Promise((resolve) => { reached = resolve; });
    const request = env.transport.request.bind(env.transport);
    env.transport.request = async (...args) => {
      if (args[0] === 'hello') { reached(); await new Promise((resolve) => { release = resolve; }); }
      return request(...args);
    };
    const reauthentication = engine.signIn('A');
    await entered;
    assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });
    release(); await reauthentication;
    assert.deepEqual(engine.freshness('self/probe'), { syncLive: false, serverNow: null });
  } finally { engine.close(); }
});

test('a scope is pulled since start only by a pull asked after the engine started, in its own tab or told by the leader', async () => {
  const env = environment();
  const engines = [];
  try {
    const a = await BrowserSyncEngine.open(env.options); engines.push(a); a.boot = 'test';
    a.observe('self/probe'); await a.start(); await until(() => a.leader);
    env.transport.account = 'A'; await a.signIn('A'); await until(() => a.leader);
    assert.equal(a.pulledSinceStart('self/probe'), false);
    await a.pull();
    assert.equal(a.pulledSinceStart('self/probe'), true);
    assert.equal(a.device.activeReplica.cursorOf('self/probe').booted, true);

    // A pull the leader asked before a second tab started proves nothing to that tab, though it lands after.
    let release;
    const request = env.transport.request.bind(env.transport);
    env.transport.request = async (...args) => {
      if (args[0] === 'pull' && release === undefined) await new Promise((resolve) => { release = resolve; });
      return request(...args);
    };
    a.kickPull(['self/probe']);
    const asked = a.pull();
    await until(() => release !== undefined);
    env.timers.time += 10;
    const b = await BrowserSyncEngine.open(env.options); engines.push(b); b.boot = 'test';
    b.observe('self/probe'); await b.start();
    let heard = 0;
    b.observeEngine(() => { heard += 1; });
    release(); await asked;
    for (let i = 0; i < 20; i++) await tick();
    assert.equal(Boolean(b.leader), false);
    assert.equal(b.pulledSinceStart('self/probe'), false);
    assert.equal(b.device.activeReplica.cursorOf('self/probe').booted, true);

    // The leader's next pull is told, once the second tab has read the store again, and its observers hear it.
    a.kickPull(['self/probe']);
    await a.pull();
    await until(() => b.pulledSinceStart('self/probe'));
    assert.ok(heard > 0);

    // A reload starts with nothing pulled, though its stored cursor says the scope was pulled once.
    a.close(); b.close();
    const c = await BrowserSyncEngine.open(env.options); engines.push(c); c.boot = 'test';
    c.observe('self/probe'); await c.start(); await until(() => c.leader);
    assert.equal(c.device.activeReplica.cursorOf('self/probe').booted, true);
    assert.equal(c.pulledSinceStart('self/probe'), false);
    await c.pull();
    assert.equal(c.pulledSinceStart('self/probe'), true);
  } finally { for (const engine of engines) engine.close(); }
});

// A tab's start is answered with one pull asked after it: the leader answers its hello, the tab posts its scopes to that answer, none
// among them, and the leader pulls every scope on a peer's scopes (engine.md §7.9).
test('a tab that starts beside an idle leader is pulled for once, and one left leader when the first closes pulls for itself', async () => {
  const env = environment();
  const engines = [];
  const pulls = () => env.requests.filter(({ endpoint }) => endpoint === 'pull').length;
  // Every step and timer due now runs, and the clock stands: a scope's later re-pulls are not due.
  const run = async () => { for (let i = 0; i < 400; i++) { env.timers.advance(0); await tick(); } };
  try {
    const a = await BrowserSyncEngine.open(env.options); engines.push(a); a.boot = 'test';
    a.observe('self/probe'); await a.start(); await until(() => a.leader);
    env.transport.account = 'A'; await a.signIn('A'); await until(() => a.leader); await a.pull(); a.follow();
    const socket = env.sockets.at(-1); socket.readyState = 1; socket.onopen();
    await run();

    // The leader is idle, followed live with no pull due, when a second tab opens the journal, which holds no tree open.
    const idle = pulls();
    await run();
    assert.equal(pulls(), idle);
    env.timers.time += 1;
    const b = await BrowserSyncEngine.open(env.options); engines.push(b); b.boot = 'test';
    b.observe('self/probe'); await b.start();
    await run();
    assert.deepEqual({ leads: Boolean(b.leader), pulls: pulls() - idle, pulled: b.pulledSinceStart('self/probe') },
      { leads: false, pulls: 1, pulled: true });

    // A third tab starts while the leader's pull for it hangs, and the leader closes before it answers: the tab left leader pulls.
    let release;
    const request = env.transport.request.bind(env.transport);
    env.transport.request = async (...args) => {
      if (args[0] === 'pull' && release === undefined) await new Promise((resolve) => { release = resolve; });
      return request(...args);
    };
    const c = await BrowserSyncEngine.open(env.options); engines.push(c); c.boot = 'test';
    c.observe('self/probe'); await c.start();
    await run();
    assert.equal(typeof release, 'function');
    a.close(); b.close();
    await until(() => c.leader);
    await run();
    assert.equal(c.pulledSinceStart('self/probe'), true);
    release();
  } finally { for (const engine of engines) engine.close(); }
});
