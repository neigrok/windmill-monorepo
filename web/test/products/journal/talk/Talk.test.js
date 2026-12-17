// The rail's Talk and the Talk line as the room draws them from what a played driver published, rendered through the gym harness's
// hooks: whose click a click is, and what an ending take holds.

import assert from 'node:assert/strict';
import test from 'node:test';
import { elementsOf, loadScreen, renderHook } from '../../gym/harness.mjs';

const { TalkTake, TalkTool, holdsOf } = await loadScreen('products/journal/talk/Talk.jsx');

// A driver that counts what the rail asks of it, over the snapshot a test hands it; and a window for the rail's blur.
function railed(t, snapshot) {
  const hadWindow = 'window' in globalThis;
  if (!hadWindow) globalThis.window = new EventTarget();
  const driver = { presses: [], ends: 0, asks: 0, touched: () => true, press(options) { this.presses.push(options ?? {}); },
    end() { this.ends += 1; }, pressed() {}, getSnapshot: () => snapshot, now: () => 0,
    askToTurnOn() {
      this.asks += 1;
      snapshot.asksToTurnOn = false;
      return Promise.resolve(true);
    } };
  const run = renderHook(t, () => TalkTool({ talk: { driver, snapshot, elsewhere: false, running: false, holdsRail: false } }));
  t.after(() => { if (!hadWindow) delete globalThis.window; });
  const button = () => elementsOf(run.tree).find((element) => element.type === 'button');
  const pointer = { button: 0, clientY: 400, pointerId: 1, currentTarget: { setPointerCapture() {} } };
  return { driver, button, pointer, run };
}

test('a pointer’s click after its own touch is the finger’s, and a key’s or a screen reader’s click after a touch the browser took presses', (t) => {
  const { driver, button, pointer } = railed(t, { phase: null, checking: false, waiting: false, asking: false, microphoneOpen: false });
  button().props.onPointerDown(pointer);
  button().props.onPointerUp();
  button().props.onClick({ detail: 1 });
  assert.deepEqual([driver.presses, driver.ends], [[{ touched: true }], 0]);

  button().props.onPointerDown(pointer);
  button().props.onPointerCancel();
  button().props.onClick({ detail: 0 });
  button().props.onPointerDown(pointer);
  button().props.onPointerUp();
  button().props.onClick({ detail: 0 });
  assert.deepEqual(driver.presses, [{ touched: true }, { touched: true }, {}, { touched: true }, {}]);
});

test('a press that found Talk off asks to turn it on once the pointer that pressed has lifted, and once', (t) => {
  const snapshot = { phase: null, checking: false, waiting: false, asking: false, microphoneOpen: false, asksToTurnOn: false };
  const { driver, button, pointer, run } = railed(t, snapshot);
  button().props.onPointerDown(pointer);
  snapshot.asksToTurnOn = true;
  run.redraw();
  const held = driver.asks;

  button().props.onPointerUp();
  assert.deepEqual({ held, lifted: driver.asks, presses: driver.presses }, { held: 0, lifted: 1, presses: [{ touched: true }] });
});

test('a quick take that ends while its check still runs holds the page, gives the rail back and its line finishes', (t) => {
  const snapshot = { phase: 'ending', checking: true, waiting: false, asking: false, microphoneOpen: false };
  assert.deepEqual(holdsOf(snapshot), { pressing: false, page: true, rail: false });
  assert.deepEqual(holdsOf({ ...snapshot, phase: 'connecting' }), { pressing: true, page: true, rail: true });
  const run = renderHook(t, () => TalkTake({ talk: { driver: { now: () => 0 }, snapshot, elsewhere: false } }));
  assert.equal(run.tree.props['aria-label'], 'Finishing');
});
