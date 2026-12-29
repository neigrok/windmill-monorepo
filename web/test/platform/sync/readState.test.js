import test from 'node:test';
import assert from 'node:assert/strict';

import { provideReplicas, renderHook } from '../../products/gym/harness.mjs';
import { openJournal } from '../../products/journal/harness.mjs';
import { readState, useReadState } from '../../../src/platform/sync/react.js';
import { SCOPE } from '../../../src/products/journal/pages.js';
import { heldReplicas } from './face.js';
import { until } from './fakes.js';

test('a journal on its way is not one out of reach: only a server that does not answer, or a session that is over, says so', async (t) => {
  const phone = await openJournal(t, { day: '2026-09-27' });
  const { engine, env } = phone;
  provideReplicas(t, heldReplicas('journal', engine, { signedIn: true }));
  const drawn = renderHook(t, () => useReadState('journal', SCOPE), { live: true });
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
