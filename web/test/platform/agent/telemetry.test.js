// What a product's telemetry adapter may say of an error a turn met: its kind from a closed list, and the frames of its
// stack alone.

import assert from 'node:assert/strict';
import test from 'node:test';
import { HostUnavailable, accessState } from '../../../src/platform/agent/turn.js';
import { CODES, frames, kindOf } from '../../../src/platform/agent/telemetry.js';

test('an error is named by a kind of the closed list, a store\'s failure by the name it carries, anything else as other', () => {
  class Private extends Error { constructor(message) { super(message); this.name = 'What the person asked'; } }
  class ReplicaChanged extends Error { constructor() { super('the seat moved'); this.name = 'ReplicaChanged'; } }
  const stores = ['QuotaExceededError', 'SecurityError', 'InvalidStateError', 'NotFoundError', 'TransactionInactiveError', 'ReadOnlyError', 'DataError', 'DataCloneError',
    'ConstraintError', 'VersionError', 'UnknownError', 'AbortError', 'TimeoutError'];
  assert.deepEqual({
    known: [kindOf(new TypeError('the question was: where do I start?')), kindOf(new HostUnavailable('seat')), kindOf(new ReplicaChanged())],
    stores: stores.map((name) => kindOf(new DOMException('the store said so', name))),
    other: [kindOf(new Private('x')), kindOf(new DOMException('made up', 'What the person asked')), kindOf(null), kindOf('text')],
  }, { known: ['TypeError', 'HostUnavailable', 'ReplicaChanged'], stores, other: ['other', 'other', 'other', 'other'] });
});

test('a turn\'s code is of the closed list, the installation\'s two among them, and each reads as the sign-in state', () => {
  assert.deepEqual({
    held: ['subject_exhausted', 'host-fault', 'installation_rate_limited', 'installation-unkeepable', 'where do I start'].map((code) => CODES.has(code)),
    states: ['installation_rate_limited', 'installation-unkeepable'].map((code) => accessState({ source: 'pass', code })),
  }, { held: [true, true, true, true, false], states: ['sign-in', 'sign-in'] });
});

test('only the frames of a stack leave: no word of its message, as it reads now or read when it was made, and no text of a thrown value that is no error', () => {
  const said = new TypeError('the question was: where do I start?');
  const mutated = new Error('where do I start, as it was made');
  mutated.message = 'changed since';
  const many = new Error('a first line\n    at the dock I asked (about:1:2)\nand a last line');
  const short = new Error('at');
  const places = (error) => error.stack.split('\n').filter((line) => /^\s+at\s.*:\d+:\d+\)?$/.test(line));
  assert.deepEqual({
    said: frames(said) === places(said).join('\n') && frames(said).includes('telemetry.test.js') && !frames(said).includes('where do I start'),
    mutated: frames(mutated) === places(mutated).join('\n') && !frames(mutated).includes('where do I start'),
    many: !/first line|the dock|last line/.test(frames(many)) && frames(many).includes('telemetry.test.js'),
    short: frames(short) === places(short).join('\n') && places(short).length > 0,
    noError: [frames(null), frames('where do I start'), frames({ stack: 7 }), frames({ name: 'x', message: 7, stack: 'where do I start\n    at run (https://windmill.works/assets/app.js:1:2)' }),
      frames({ stack: 'run@https://windmill.works/assets/app.js:1:2\nglobal code@https://windmill.works/assets/app.js:9:1' }), frames({ stack: 'no frame here' })],
  }, { said: true, mutated: true, many: true, short: true,
    noError: ['', '', '', '    at run (https://windmill.works/assets/app.js:1:2)', 'run@https://windmill.works/assets/app.js:1:2\nglobal code@https://windmill.works/assets/app.js:9:1', ''] });
});
