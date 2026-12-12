// The pointer on Talk over a played driver and clock: when a touch presses, when it becomes a hold and a lock, what its lift ends,
// and what the browser taking it does.

import assert from 'node:assert/strict';
import test from 'node:test';
import { TalkFinger } from '../../../../src/products/journal/talk/finger.js';

function pointing({ startsWhileDown = true, asking = false } = {}) {
  const told = [];
  const timers = [];
  const clock = {
    setTimeout(callback, ms) { const timer = { callback, ms }; timers.push(timer); return timer; },
    clearTimeout(timer) { timers.splice(timers.indexOf(timer), 1); },
    elapse() { for (const timer of timers.splice(0)) timer.callback(); },
  };
  const driver = {
    touched: () => startsWhileDown,
    press: ({ touched = false } = {}) => told.push(touched ? 'press' : 'press untouched'),
    pressed: (as) => told.push(`pressed ${as}`),
    end: () => told.push('end'),
    getSnapshot: () => ({ asking }),
  };
  return { told, timers, clock, driver };
}

test('a touch presses as the pointer goes down, a lift before HOLD_MIN leaves the take running as a tap', () => {
  const { told, timers, clock, driver } = pointing();
  const finger = new TalkFinger({ driver, y: 500, clock });
  assert.deepEqual([told, timers.map((timer) => timer.ms)], [['press'], [500]]);
  finger.moved(400);
  finger.lifted();
  assert.deepEqual([told, finger.press, timers.length], [['press'], 'tap', 0]);
});

test('a touch still down at HOLD_MIN is a hold that its lift ends, and a rise of LOCK_TRAVEL locks it so the lift does not', () => {
  const held = pointing();
  let shown = 0;
  const hold = new TalkFinger({ driver: held.driver, y: 500, clock: held.clock, held: () => { shown += 1; } });
  held.clock.elapse();
  assert.deepEqual([held.told, hold.press, shown], [['press', 'pressed hold'], 'hold', 1]);
  assert.equal(hold.moved(520), false);
  assert.equal(hold.rise, 0);
  assert.equal(hold.moved(460), false);
  assert.equal(hold.rise, 40);
  hold.lifted();
  assert.deepEqual(held.told, ['press', 'pressed hold', 'end']);

  const locked = pointing();
  const lock = new TalkFinger({ driver: locked.driver, y: 500, clock: locked.clock });
  locked.clock.elapse();
  assert.equal(lock.moved(447), false);
  assert.equal(lock.moved(446), true);
  assert.deepEqual([lock.press, lock.rise, lock.moved(600), lock.press], ['lock', 54, false, 'lock']);
  lock.lifted();
  assert.deepEqual(locked.told, ['press', 'pressed hold', 'pressed lock']);
});

test('a browser that does not let audio start while the pointer is down presses at the lift as a tap, with no hold', () => {
  const { told, timers, clock, driver } = pointing({ startsWhileDown: false });
  const finger = new TalkFinger({ driver, y: 500, clock });
  assert.deepEqual([told, timers.length, finger.moved(400), finger.press], [[], 0, false, 'tap']);
  finger.lifted();
  assert.deepEqual(told, ['press']);

  const taken = pointing({ startsWhileDown: false });
  new TalkFinger({ driver: taken.driver, y: 500, clock: taken.clock }).taken();
  assert.deepEqual(taken.told, []);
});

test('a touch the browser takes ends a hold as a lift does, but while the browser asks for the microphone a hold taken or lifted goes on as a tap', () => {
  const lifted = pointing();
  const hold = new TalkFinger({ driver: lifted.driver, y: 500, clock: lifted.clock });
  lifted.clock.elapse();
  hold.taken();
  assert.deepEqual(lifted.told, ['press', 'pressed hold', 'end']);

  const asked = pointing({ asking: true });
  const asking = new TalkFinger({ driver: asked.driver, y: 500, clock: asked.clock });
  asked.clock.elapse();
  asking.taken();
  assert.deepEqual([asked.told, asked.timers.length], [['press', 'pressed hold', 'pressed tap'], 0]);

  const liftedAsking = pointing({ asking: true });
  const answering = new TalkFinger({ driver: liftedAsking.driver, y: 500, clock: liftedAsking.clock });
  liftedAsking.clock.elapse();
  answering.lifted();
  assert.deepEqual(liftedAsking.told, ['press', 'pressed hold', 'pressed tap']);

  const early = pointing({ asking: true });
  new TalkFinger({ driver: early.driver, y: 500, clock: early.clock }).taken();
  assert.deepEqual([early.told, early.timers.length], [['press'], 0]);
});
