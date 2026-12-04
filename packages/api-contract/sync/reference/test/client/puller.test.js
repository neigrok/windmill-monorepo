import assert from 'node:assert/strict';
import test from 'node:test';
import { PullFaults } from '../../client/puller.js';

test('§7.7 a scope whose pulls the server keeps failing is due for release once its failures have run JOINED_PULL_FAULT_MS', () => {
  const faults = new PullFaults({ JOINED_PULL_FAULT_MS: 300_000 });
  assert.deepEqual(faults.failed(['tree/S', 'self/roadmap'], 500, 1_000), []);
  assert.deepEqual(faults.failed(['tree/S', 'self/roadmap'], 503, 200_000), []);
  faults.answered('self/roadmap');
  assert.deepEqual(faults.failed(['tree/S', 'self/roadmap'], 500, 301_000), ['tree/S']);
  assert.deepEqual(faults.failed(['tree/S', 'self/roadmap'], 500, 400_000), []);
  assert.deepEqual(faults.failed(['tree/S', 'self/roadmap'], 500, 600_999), []);
  assert.deepEqual(faults.failed(['tree/S', 'self/roadmap'], 500, 601_000), ['self/roadmap']);
});

test('§7.7 a pause, a stop and a page of the scope are no faults: the run waits, or starts again', () => {
  const faults = new PullFaults({ JOINED_PULL_FAULT_MS: 300_000 });
  assert.deepEqual(faults.failed(['tree/S'], 500, 0), []);
  assert.deepEqual(faults.failed(['tree/S'], 401, 400_000), []);
  assert.deepEqual(faults.failed(['tree/S'], 426, 400_000), []);
  faults.answered('tree/S');
  assert.deepEqual(faults.failed(['tree/S'], 500, 400_000), []);
  faults.clear();
  assert.deepEqual(faults.failed(['tree/S'], 502, 700_000), []);
  assert.deepEqual(faults.failed(['tree/S'], 502, 1_000_000), ['tree/S']);
});
