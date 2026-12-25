import test from 'node:test';
import assert from 'node:assert/strict';

import { provideReplicas, renderHook } from '../gym/harness.mjs';
import { readState, SCOPE } from '../../../src/products/journal/pages.js';
import { useReadState } from '../../../src/products/journal/usePages.js';
import { heldReplicas } from '../../platform/sync/face.js';
import { until } from '../../platform/sync/fakes.js';
import { openJournal } from './harness.mjs';

test('a journal on its way is not one out of reach: only a server that does not answer, or a session that is over, says so', async (t) => {
  const phone = await openJournal(t, { day: '2026-09-27' });
  const { engine, env } = phone;
  provideReplicas(t, heldReplicas('journal', engine, { signedIn: true }));
  const drawn = renderHook(t, () => useReadState(), { live: true });
  const reads = [drawn.tree];

  let fail = null;
  env.transport.on('pull', () => new Promise((_, reject) => { fail = reject; }));
  await phone.signIn('A');
  await until(() => {
    env.timers.advance(0);
    return fail !== null;
  }, 1000);
  reads.push(drawn.tree);

  fail(new TypeError('Failed to fetch'));
  await until(() => engine.getSnapshot().connection === 'unreachable');
  reads.push(drawn.tree);

  engine.answered(true);
  reads.push(drawn.tree);
  const paused = readState({ ...engine.getSnapshot(), authPaused: true }, phone.published(SCOPE));

  env.transport.on('pull', null);
  await phone.hear();
  reads.push(drawn.tree);

  assert.deepEqual({ reads, paused }, { reads: ['device', 'loading', 'failed', 'loading', 'ready'], paused: 'failed' });
});
