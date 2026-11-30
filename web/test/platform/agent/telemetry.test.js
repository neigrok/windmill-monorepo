// What a product's telemetry adapter may say of an error a turn met: its kind from a closed list, and its stack with the
// message struck wherever it stands.

import assert from 'node:assert/strict';
import test from 'node:test';
import { HostUnavailable } from '../../../src/platform/agent/turn.js';
import { CODES, frames, kindOf } from '../../../src/platform/agent/telemetry.js';

test('an error is named by a kind of the closed list, anything else as other, and its stack leaves without a word of its message', () => {
  class Private extends Error { constructor(message) { super(message); this.name = 'What the person asked'; } }
  const said = new TypeError('the question was: where do I start?');
  assert.deepEqual([kindOf(said), kindOf(new HostUnavailable('seat')), kindOf(new Private('x')), kindOf(null), kindOf('text')], ['TypeError', 'HostUnavailable', 'other', 'other', 'other']);
  const stack = frames(said);
  assert.ok(stack.includes('telemetry.test.js') && !stack.includes('where do I start'), stack);
  assert.deepEqual([frames(null), frames({ stack: 'at a (b.js:1:1)' })], ['', 'at a (b.js:1:1)']);
  assert.ok(CODES.has('subject_exhausted') && CODES.has('host-fault') && !CODES.has('where do I start'));
});
