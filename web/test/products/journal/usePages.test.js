import test from 'node:test';
import assert from 'node:assert/strict';

import { provideReplicas, renderHook } from '../gym/harness.mjs';
import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { readState, SCOPE } from '../../../src/products/journal/pages.js';
import { journal as registry } from '../../platform/sync/registries.js';
import { useReadState } from '../../../src/products/journal/usePages.js';
import { environment, heldReplicas, leading, until } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { JournalProduct } from '../../../../packages/api-contract/sync/reference/journal/product.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';

test('a journal on its way is not one out of reach: only a server that does not answer, or a session that is over, says so', async (t) => {
  const env = environment();
  const state = ServerState.empty({ epoch: 'ep-1', accounts: { A: {} } });
  const timing = { send: { wall: 0, mono: 0, boot: 'test' }, recv: { wall: 0, mono: 0, boot: 'test' } };
  let answerPull = null;
  env.options.registry = registry;
  env.transport.request = async (endpoint, request) => {
    if (endpoint === 'hello') return { response: hello({ state, registry, account: 'A', serverTime: 0 }), timing };
    await new Promise((resolve, reject) => { answerPull = { resolve, reject }; });
    return { response: pull({ state, registry, product: new JournalProduct(), account: 'A', request, serverNow: 0 }).response, timing };
  };
  const engine = await BrowserSyncEngine.open(env.options);
  t.after(() => engine.close());
  engine.observe(SCOPE);
  await engine.start();
  await leading(engine);
  provideReplicas(t, heldReplicas(engine, { signedIn: true }));
  const drawn = renderHook(t, () => useReadState(), { live: true });
  const reads = [drawn.tree];

  env.transport.account = 'A';
  await signIn(engine, 'A');
  await leading(engine);
  engine.pull().catch(() => {});
  await until(() => answerPull !== null);
  reads.push(drawn.tree);

  const unanswered = answerPull;
  answerPull = null;
  unanswered.reject(new TypeError('Failed to fetch'));
  await until(() => engine.getSnapshot().connection === 'unreachable');
  reads.push(drawn.tree);

  engine.answered(true);
  reads.push(drawn.tree);
  const paused = readState({ ...engine.getSnapshot(), authPaused: true }, engine.observe(SCOPE).getSnapshot());

  engine.pull().catch(() => {});
  await until(() => answerPull !== null);
  answerPull.resolve();
  await until(() => engine.observe(SCOPE).getSnapshot().firstPullComplete);
  reads.push(drawn.tree);

  assert.deepEqual({ reads, paused }, { reads: ['device', 'loading', 'failed', 'loading', 'ready'], paused: 'failed' });
});
