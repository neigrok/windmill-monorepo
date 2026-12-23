import assert from 'node:assert/strict';
import test from 'node:test';
import { ReaderPlace } from '../../../src/platform/agent/followEnd.js';

const at = (scrollTop, scrollHeight) => ({ scrollTop, scrollHeight, clientHeight: 500 });

test('a reader who scrolls back is left there while the answer grows, and follows again back at its end', () => {
  const reader = new ReaderPlace();
  const follows = [at(1000, 1500), at(980, 1500), at(980, 1700), at(700, 1700), at(1100, 1700), at(1190, 1700)].map((scroller) => {
    reader.scrolled(scroller);
    return reader.follows;
  });

  assert.deepEqual(follows, [true, false, false, false, false, true]);
});

test('text that arrives under a reader at the end does not leave them behind', () => {
  const reader = new ReaderPlace();
  reader.scrolled(at(1000, 1500));
  reader.scrolled(at(1000, 1900));

  assert.equal(reader.follows, true);
});
