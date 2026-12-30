import test from 'node:test';
import assert from 'node:assert/strict';
import { openEngine } from './face.js';
import { environment } from './fakes.js';
import { signIn } from './signIn.js';

test('pending sign-out refuses sign-in without an auth failure or hello request', async (t) => {
  const env = environment();
  const engine = await openEngine(env.options);
  t.after(() => engine.close());
  await engine.start();
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await env.pass();
  env.connect(false);
  await engine.beginSignOut();
  const before = structuredClone(env.requests);
  await assert.rejects(signIn(engine, 'A'), /finish or cancel sign-out before signing in/);
  await env.pass();
  assert.deepEqual(env.requests, before);
  assert.deepEqual(env.failures, []);
});

test('sign-out without a fence preserves completion behavior', async (t) => {
  const env = environment();
  const engine = await openEngine(env.options);
  t.after(() => engine.close());
  env.transport.account = 'A';
  await signIn(engine, 'A');
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  assert.equal(engine.getSnapshot().state, 'anon');
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');
});

test('counted mismatch and store refusal before the callback never fence', async (t) => {
  const env = environment();
  const engine = await openEngine(env.options);
  t.after(() => engine.close());
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }]);
  const calls = [];
  const result = await engine.finishSignOut({ choice: 'discard', counted: [], beforeSignOutCommit: () => calls.push('fence') });
  assert.equal(result.complete, false);
  assert.equal(engine.getSnapshot().account, 'A');

  env.storage.on('readwrite', () => { throw new Error('pre-transaction failure'); });
  await assert.rejects(engine.finishSignOut({ choice: 'keep', beforeSignOutCommit: () => calls.push('fence') }));
  assert.deepEqual(calls, []);
  assert.equal((await env.device()).activeReplica.meta.account, 'A');
});

test('fence sees the published bound holder while the isolated transaction has selected anonymous; persistence failure stays fenced', async (t) => {
  const env = environment();
  const engine = await openEngine(env.options);
  t.after(() => engine.close());
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const before = { published: engine.getSnapshot(), stored: (await env.device()).toJSON() };

  const calls = [];
  env.storage.on('commit', () => {
    calls.push(['persistence', engine.getSnapshot().account]);
    throw new Error('persistence failure');
  });
  await assert.rejects(engine.finishSignOut({ choice: 'keep', beforeSignOutCommit: () => {
    assert.equal(engine.getSnapshot(), before.published);
    calls.push(['fence', engine.getSnapshot().account]);
  } }));

  assert.deepEqual(calls, [['fence', 'A'], ['persistence', 'A']]);
  assert.equal(engine.getSnapshot(), before.published);
  assert.deepEqual((await env.device()).toJSON(), before.stored);
});

test('throwing or asynchronous fences abort before persistence and publication', async (t) => {
  const env = environment();
  const engine = await openEngine(env.options);
  t.after(() => engine.close());
  env.transport.account = 'A';
  await signIn(engine, 'A');
  const before = (await env.device()).toJSON();

  for (const callback of [() => { throw new Error('fence failed'); }, () => Promise.resolve()]) {
    await assert.rejects(engine.finishSignOut({ choice: 'keep', beforeSignOutCommit: callback }));
    assert.equal(engine.getSnapshot().account, 'A');
    assert.deepEqual((await env.device()).toJSON(), before);
  }
  assert.deepEqual(env.failures, [], 'a fence that throws or awaits is the shell’s to report, at its own boundary');
});

test('fence precedes persistence and stays visible while committed publication is suspended', async (t) => {
  const env = environment();
  const engine = await openEngine(env.options);
  t.after(() => engine.close());
  env.transport.account = 'A';
  await signIn(engine, 'A');

  const sequence = [];
  env.storage.on('commit', () => sequence.push('persist'));
  const publication = env.storage.hold('readwrite');
  const departure = engine.finishSignOut({ choice: 'keep', beforeSignOutCommit: () => sequence.push('fence') });
  await env.pass();
  assert.equal(publication.waiting, 1);
  assert.deepEqual(sequence, ['fence', 'persist']);
  assert.equal(engine.getSnapshot().account, 'A');
  assert.equal((await env.device()).activeReplica.meta.state, 'anon');

  publication.release();
  assert.equal((await departure).complete, true);
  assert.equal(engine.getSnapshot().state, 'anon');
});
