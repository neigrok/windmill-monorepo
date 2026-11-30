// What a page's Coach reads of the AI service's answers: a refusal in the access states of Coach engine §7, and the
// last failure the client answered, kept for the product beside the engine.

import assert from 'node:assert/strict';
import test from 'node:test';
import { refusalOf, Witnessed } from '../../../src/platform/agent/access.js';

test('a refusal reads as its access state, a used allowance with the day it returns and a spent capacity with its period', () => {
  const allowance = { resetsAt: 1_790_000_000_000, budgetResetsAt: 1_791_000_000_000 };
  assert.deepEqual([
    refusalOf({ code: 'subject_exhausted', allowance }),
    refusalOf({ code: 'subject_exhausted', allowance: null }),
    refusalOf({ code: 'free_day_exhausted', allowance }),
    refusalOf({ code: 'free_month_exhausted', allowance: null }),
    refusalOf({ code: 'busy' }),
    refusalOf({ code: 'device_bound' }),
    refusalOf({ code: 'client-update-required' }),
    refusalOf({ source: 'pass', code: null, status: 404 }),
    refusalOf({ source: 'transport', code: null }),
    refusalOf({ source: 'engine', code: 'model-call-limit' }),
  ], [
    { state: 'allowance', resetsAt: 1_790_000_000_000 },
    { state: 'allowance', resetsAt: null },
    { state: 'capacity', period: 'day', resetsAt: 1_791_000_000_000 },
    { state: 'capacity', period: 'month', resetsAt: null },
    { state: 'busy' },
    { state: 'sign-in' },
    { state: 'update' },
    { state: 'off' },
    { state: 'offline' },
    { state: 'did-not-answer' },
  ]);
});

test('the witnessed client hands every answer on as it came and remembers the last failure: a refusal, a failed event with its allowance, none after an answer', async () => {
  const refused = { failure: { source: 'text', code: 'busy', admission: 'none', allowance: null } };
  const failed = { event: 'failed', data: { code: 'provider_failed', allowance: { code: 'ok' } } };
  const answered = { event: 'ended', data: { stop: 'completed' } };
  const answers = [refused, failed, answered];
  const calls = [];
  const client = new Witnessed({ connected: () => true, clearPass: () => calls.push('clearPass'), allowance: async (options) => ({ asked: options }),
    text: async () => answers.shift(), result: async () => failed });
  const seen = [];
  for (let round = 0; round < 3; round += 1) seen.push([await client.text({}), client.failure]);
  assert.deepEqual(seen, [[refused, refused.failure], [failed, { source: 'text', code: 'provider_failed', admission: 'admitted', allowance: { code: 'ok' } }], [answered, null]]);
  assert.deepEqual([await client.result({}), client.failure.code, client.connected(), await client.allowance({ use: 'a' }), client.clearPass(), calls],
    [failed, 'provider_failed', true, { asked: { use: 'a' } }, undefined, ['clearPass']]);
});
