import assert from 'node:assert/strict';
import test from 'node:test';
import { PullFaults } from '../../client/puller.js';

// The shared cases are refusal/pull-faults.json; these are the traces that found the batch and 4xx faults.
test('§7.7 a poison neighbour in a failed batch, and a 429 then a 400, never make a scope due', () => {
  const batched = new PullFaults();
  batched.served(1);
  assert.equal(batched.failed(['tree/S', 'tree/X'], 503, 0), null);
  assert.equal(batched.failed(['tree/S', 'tree/X'], 503, 300_000), null);
  const refused = new PullFaults();
  refused.served(1);
  assert.equal(refused.failed(['tree/S'], 429, 0), null);
  assert.equal(refused.failed(['tree/S'], 400, 300_000), null);
});
