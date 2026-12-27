import test from 'node:test';
import assert from 'node:assert/strict';

import { UNDO_MS } from '../../../src/products/gym/fix.js';
import { WINDOW_CLOSED } from '../../../src/products/gym/withheld.js';
import { gymMoment } from '../../../src/products/gym/gymRuntime.js';
import {
  browserWith, confirmed, elementsOf, findByClass, gymAccount, loadScreen, renderHook, roomAndScreen, roomLog, settle,
  textOf,
} from './harness.mjs';

// One wall clock for every test that lets the engine release a hold: the room's window and the
// engine's hold are both armed off it, so one tick closes both.
const NOW = new Date(2026, 8, 24, 18, 5).getTime();

// The room, alone, in a signed-in account with nothing in it.
async function room(t) {
  await gymAccount(t);
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const view = renderHook(t, () => useTrainingLog(), { live: true });
  await settle();
  return view;
}

// The room with one screen inside it, rendered as one tree: the window belongs to the room, and a
// screen tested without one is a screen that cannot exist.
async function roomWith(t, module, render) {
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const screens = await loadScreen(module);
  const view = renderHook(t, () => {
    const log = useTrainingLog();
    return { log, screen: render(screens, log) };
  }, { live: true });
  await settle();
  return { view, log: () => view.tree.log, screen: () => view.tree.screen };
}

// The log drawn whole inside a room: its table's bands and editor, and a day's menu by its workout.
const theLog = ({ LogList }, log, props = {}) => { const screen = LogList({ log, ...props }); return screen.type(screen.props); };
const tableOf = (screen) => elementsOf(screen).find((each) => each.type?.name === 'LogTable').props;
const discardOf = (screen, id) => {
  const { bands, editor } = tableOf(screen);
  return editor.dayMenu(bands.find((band) => band.sessionId === id)).items.find((item) => item.id === 'discard');
};

test('the window holds more than one delete: each has its own clock, and a second settles nothing', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  const sent = [];
  const view = await room(t);

  view.log.withhold({ kind: 'set', id: 'set_1', line: 'one is out of the log.', send: async () => sent.push('set_1') });
  view.log.withhold({ kind: 'set', id: 'set_2', line: 'two is out of the log.', send: async () => sent.push('set_2') });

  assert.deepEqual(sent, [], 'withheld means not sent');
  assert.equal(view.log.held.length, 2);
  assert.equal(view.log.transient.text, '2 deleted.');
  assert.equal(view.log.transient.action.label, 'Undo');

  // The second delete did not shorten the first's clock: both close at their own nine seconds.
  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.deepEqual(sent, ['set_1', 'set_2']);
  assert.equal(view.log.held.length, 0);
  assert.equal(view.log.transient, null, 'the transient retires when the last clock closes');
});

test('Undo takes the newest first, and the transient re-reads for the rest', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  const sent = [];
  const view = await room(t);

  view.log.withhold({ kind: 'set', id: 'set_1', line: 'one is out of the log.', send: async () => sent.push('set_1') });
  view.log.withhold({ kind: 'routine', id: 'rt_1', line: 'Push A deleted.', send: async () => sent.push('rt_1') });
  assert.equal(view.log.transient.text, '2 deleted.');

  view.log.transient.action.run();
  assert.deepEqual(view.log.held.map((each) => each.id), ['set_1']);
  assert.equal(view.log.transient.text, 'one is out of the log.', 'the transient re-reads for what is left');

  view.log.transient.action.run();
  assert.equal(view.log.held.length, 0);
  assert.equal(view.log.transient, null);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(sent, [], 'two deletes taken back, and neither ever happened');
});

test('two deletes in one second both come back', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  const sent = [];
  const back = [];
  const view = await room(t);

  view.log.withhold({ kind: 'entry', id: 'drop_1', line: 'Back Squat is out of the routine.', undo: () => back.push('drop_1') });
  t.mock.timers.tick(500);
  view.log.withhold({ kind: 'entry', id: 'drop_2', line: 'Bench Press is out of the routine.', undo: () => back.push('drop_2') });

  view.log.transient.action.run();
  view.log.transient.action.run();
  assert.deepEqual(back, ['drop_2', 'drop_1']);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(sent, []);
  assert.equal(view.log.held.length, 0);
});

test('Undo pressed after the window has closed says so rather than answering nothing', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  let settled = false;
  const view = await room(t);

  view.log.withhold({ kind: 'set', id: 'set_1', line: 'one is out of the log.', send: async () => { settled = true; } });
  const undo = view.log.transient.action.run;

  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.equal(settled, true);
  assert.equal(view.log.transient, null, 'the way back is off the screen before it can be pressed');

  // Held from the render before the clock fired — the seam a real thumb can land in.
  undo();
  assert.equal(view.log.transient.text, WINDOW_CLOSED);
  assert.equal(view.log.transient.action, null);
});

test('while a send is in the air the way back is gone, and the row it hid is still hidden', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  let answer = null;
  const view = await room(t);

  view.log.withhold({
    kind: 'set',
    id: 'set_1',
    line: 'one is out of the log.',
    send: () => new Promise((resolve) => { answer = resolve; }),
  });
  t.mock.timers.tick(UNDO_MS);
  await settle();

  assert.equal(view.log.transient, null, 'the clock closed the way back before the store answered');
  assert.deepEqual([...view.log.hidden('set')], ['set_1'], 'and the row stays hidden meanwhile');

  answer();
  await settle();
  assert.equal(view.log.held.length, 0);
});

test('a refusal said while another window runs is read, because the transient is whichever spoke last', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  const view = await room(t);

  view.log.withhold({ kind: 'set', id: 'set_1', line: 'one is out of the log.', send: async () => {} });
  view.log.say('That set is still in the log — the log didn’t answer. Try again when you have signal.');
  assert.equal(view.log.transient.text, 'That set is still in the log — the log didn’t answer. Try again when you have signal.');
  assert.equal(view.log.transient.action, null);
  assert.equal(view.log.held.length, 1, 'the window is still open behind it');
});

test('the editor’s window closes with the draft it could put a line back into, and sends nothing', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  const back = [];
  const view = await room(t);

  view.log.withhold({ kind: 'entry', id: 'drop_1', line: 'Back Squat is out of the routine.', undo: () => back.push('drop_1') });
  view.log.withhold({ kind: 'set', id: 'set_1', line: 'one is out of the log.', send: async () => {} });

  view.log.dropWithheld('entry');
  assert.deepEqual(view.log.held.map((each) => each.kind), ['set'], 'only the draft’s own window closed');
  assert.deepEqual(back, [], 'a window closing is not an undo');
  t.mock.timers.tick(UNDO_MS);
  await settle();
});

// ── The three verbs, each proved at the screen that draws it ────────────────

// The account's one routine, as the server confirmed it.
const pushA = () => confirmed('routine', 'routinePushA', { name: 'Push A', position: 0, entries: [{ exerciseId: 'bench-press' }] });

const menuOf = (tree) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === 'Menu');
const routinesList = (t) => roomWith(t, 'products/gym/Routines.jsx', ({ RoutinesList }, log) => RoutinesList({ log }));

test('the routines list waits for the initial pull before claiming an empty program or an untrained routine', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [confirmed('note', 'note000001', { title: 'Note', body: '', ord: 'a', updatedAt: 0 })]);
  await gym.engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = false; }, ['self/gym']);
  const routines = await routinesList(t);
  assert.deepEqual(findByClass(routines.screen(), 'gym-plan-empty').map(textOf), []);

  await gym.land(pushA());
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), ['Push A']);
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-trained').map(textOf), [], 'no claim of when it was trained');
  assert.deepEqual(findByClass(routines.screen(), 'gym-plan-empty').map(textOf), []);

  await gym.engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = true; }, ['self/gym']);
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), ['Push A']);
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-trained').map(textOf), ['Never trained']);
});

test('a routine delete is in the row overflow, is held on the device until the window closes, and names the routine', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);

  assert.deepEqual(menuOf(routines.screen()).props.items.map((item) => item.label), ['Log past', 'Delete']);
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), ['Push A']);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), [], 'the row is off the list');
  await settle();
  assert.deepEqual(gym.owed(), ['held delete routine routinePushA'], 'held on the device, and nothing is owed to the store yet');
  // Deleting a routine cascades its proposals, so the transient says WHICH routine it was.
  assert.equal(routines.log().transient.text, 'Push A deleted.');
  assert.equal(routines.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS - 1);
  await settle();
  assert.deepEqual(gym.owed(), ['held delete routine routinePushA']);
  t.mock.timers.tick(1);
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA'], 'the window closing is the release');
  assert.equal(routines.log().transient, null);
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), [], 'and it stays gone');
});

test('a routine delete taken back is never sent, and the row is back on the list', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  routines.log().transient.action.run();
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), ['Push A']);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), []);
});

// `docs/design/guidelines/system-architecture.md` §3: a window decides which rows are drawn; it never decides what state a screen is in.
// The sharpest instance in the room, because this stance carries an ACT: every other one only says
// something that is wrong.
test('the routines list’s empty stance and its new routine action read the store: a held delete of the only routine offers no act, and the settled one does', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);
  const quiet = () => findByClass(routines.screen(), 'gym-plan-empty').map(textOf);
  const build = () => elementsOf(findByClass(routines.screen(), 'gym-plan-empty')[0])
    .filter((each) => typeof each.type === 'function' && each.type.name === 'Button' && textOf(each.props.children) === 'New routine');
  assert.deepEqual(quiet(), []);
  assert.deepEqual(build(), []);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), [], 'the row is off the list, which is all the window decides');
  assert.deepEqual(quiet(), [], 'the account still holds a routine, so nothing on this list says it holds none');
  assert.deepEqual(build(), [], 'least of all an act offered over a program that has one');
  assert.equal(routines.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS);
  await settle();
  // The stance becomes true only once the release takes the delete into the store the list reads.
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA']);
  assert.deepEqual(quiet(), ['No routines yet.Build one, or start lifting and keep the workout as a routine after.']);
  assert.equal(build().length, 1, 'the store took it, and only now is the offer honest');
});

test('a delete held when the room unmounts goes on the engine’s clock, and a room drawn after it went offers nothing back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), []);

  // Out of the gym and into another product, four seconds in. The delete is already on the device,
  // and the engine releases it at the end of its hold whether or not a room is drawn.
  t.mock.timers.tick(4000);
  routines.view.unmount();
  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA'], 'the hold ran out on the engine’s clock');

  // Back in, after the hold: the routine is gone, and nothing is offered back for a delete that went.
  const again = await routinesList(t);
  assert.deepEqual(findByClass(again.screen(), 'gym-routine-name').map(textOf), []);
  assert.equal(again.log().transient, null);
  assert.deepEqual(again.log().held, []);
});

// The room is torn down while the engine still holds the delete — a switch to the journal and back, inside
// the window. Engine §7.3: staying in the app keeps the hold, and the transient returns with the time it has left.
test('a delete held when the room unmounts is offered back on return, with the deadline it had and not a fresh window', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await settle();
  t.mock.timers.tick(4000);
  routines.view.unmount();
  t.mock.timers.tick(2000);
  await settle();

  const again = await routinesList(t);
  assert.deepEqual(findByClass(again.screen(), 'gym-routine-name').map(textOf), [], 'the row is still off');
  assert.deepEqual(again.log().held.map(({ key, kind, id, line, releaseAt, settling }) => ({ key, kind, id, line, releaseAt, settling })),
    [{ key: 'routine:routinePushA', kind: 'routine', id: 'routinePushA', line: 'Push A deleted.', releaseAt: NOW + UNDO_MS, settling: false }]);
  assert.deepEqual([again.log().transient.text, again.log().transient.action.label], ['Push A deleted.', 'Undo']);

  // Six seconds were spent before the room came back; the window closes three seconds after it did.
  t.mock.timers.tick(UNDO_MS - 6000 - 1);
  await settle();
  assert.deepEqual(gym.owed(), ['held delete routine routinePushA']);
  assert.equal(again.log().transient.action.label, 'Undo');
  t.mock.timers.tick(1);
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA']);
  assert.equal(again.log().transient, null);
  assert.deepEqual(again.log().held, []);
});

test('Undo in a room drawn again inside the window takes the delete off the device, and the row is back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await settle();
  t.mock.timers.tick(4000);
  routines.view.unmount();
  const again = await routinesList(t);

  again.log().transient.action.run();
  await settle();
  assert.deepEqual(gym.owed(), []);
  assert.deepEqual(findByClass(again.screen(), 'gym-routine-name').map(textOf), ['Push A']);
  assert.equal(again.log().transient, null);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), [], 'a delete taken back never happened');
});

test('a hidden tab ends the Undo when the engine leaves: the hold goes into the queue, the row stays off, and nothing is said', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  const browser = browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), []);

  // Another tab, four seconds in. Hidden is not yet leaving: the hold and its Undo stay the engine's.
  t.mock.timers.tick(4000);
  browser.hide();
  await settle();
  assert.equal(routines.log().transient.action.label, 'Undo');

  // No tab of the app visible past the engine's debounce: it leaves, and every hold goes into the queue.
  await gym.engine.leave();
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA'], 'the delete went into the queue');
  assert.deepEqual(routines.log().held, [], 'the window let go of everything the engine was holding');
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), [], 'the row stays off: the delete stands');
  assert.equal(routines.log().transient, null, 'and nothing is offered back or said');

  // Back to the tab: the routine is still gone, and still no sentence about it.
  browser.show();
  await settle();
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), []);
  assert.equal(routines.log().transient, null);
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA']);
});

test('a hidden tab puts a dropped editor line back in the draft, the one verb that owns its own way back', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const browser = browserWith();
  const back = [];
  const view = await room(t);

  view.log.withhold({ kind: 'entry', id: 'drop_1', line: 'Back Squat is out of the routine.', undo: () => back.push('drop_1') });
  browser.hide();
  await settle();

  assert.deepEqual(back, ['drop_1'], 'a draft line is hidden by nothing but its own removal, so it is put back');
  assert.deepEqual(view.log.held, []);
  assert.equal(view.log.transient, null);
});

test('a hidden tab abandons what is still open and leaves what is already settling, whose send is in the air', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const browser = browserWith();
  let answer = null;
  const sent = [];
  const view = await room(t);

  view.log.withhold({
    kind: 'routine',
    id: 'rt_push',
    line: 'Push A deleted.',
    send: () => new Promise((resolve) => { answer = resolve; }).then(() => sent.push('rt_push')),
  });
  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.deepEqual(view.log.held.map((each) => each.settling), [true], 'the first clock fired and its send went');

  // A second delete, taken while the first is still in the air: one window, two deletes, only one of
  // them still recallable.
  view.log.withhold({ kind: 'routine', id: 'rt_pull', line: 'Pull A deleted.', send: async () => sent.push('rt_pull') });
  browser.hide();
  await settle();

  assert.deepEqual(view.log.held.map((each) => each.id), ['rt_push'], 'a send cannot be taken back by leaving');
  assert.equal(view.log.hidden('routine').has('rt_push'), true, 'so the row it hid may not flash back');
  assert.equal(view.log.hidden('routine').has('rt_pull'), false, 'and the one still open is back on screen');
  assert.equal(view.log.transient, null, 'nothing is offered back and nothing is said');

  answer();
  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(sent, ['rt_push'], 'the abandoned delete never reached the store');
  assert.deepEqual(view.log.held, []);
  assert.equal(view.log.hidden('routine').has('rt_push'), true, 'and the store has confirmed the other gone');
});

// The routines list, torn down and built again while the room holds the window — the lifter walking off the
// routines tab and back inside the nine seconds.
const routinesAgainAndAgain = (t) => roomAndScreen(t, {
  module: 'products/gym/Routines.jsx',
  render: ({ RoutinesList }, log) => RoutinesList({ log }),
});
const namesOn = (routines) => findByClass(routines.screen(), 'gym-routine-name').map(textOf);

test('a delete settles into a screen that never armed it, and the row does not come back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesAgainAndAgain(t);

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  routines.redraw();
  assert.deepEqual(namesOn(routines), [], 'off the list for the length of the window');
  await settle();

  // Off the tab and back, four seconds in. The new screen reads a store that STILL HAS the routine,
  // because a held delete is not in the store — and it knows nothing about the delete the screen
  // before it armed.
  t.mock.timers.tick(4000);
  await routines.remount();
  assert.deepEqual(gym.owed(), ['held delete routine routinePushA'], 'the store the second screen reads still holds it');
  assert.deepEqual(namesOn(routines), [], 'still held, and the room is what hides it');

  // The clock closes into a screen that armed nothing.
  t.mock.timers.tick(UNDO_MS);
  await settle();
  routines.redraw();
  assert.deepEqual(gym.owed(), ['ready delete routine routinePushA']);
  assert.deepEqual(namesOn(routines), [], 'the delete landed, and the row it hid stayed gone');
  assert.equal(routines.log().transient, null, 'the window retired with its last clock');

  // And on every screen after that.
  await routines.remount();
  assert.deepEqual(namesOn(routines), []);
});

test('a refusal reaches the room even though the screen that armed it is gone, and the row is back', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesAgainAndAgain(t);
  gym.refuseWrites();

  // The screen is torn down in the same turn as the act, before the device has answered it.
  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await routines.remount();
  await settle();
  routines.redraw();
  assert.deepEqual(gym.owed(), []);
  // Nothing was taken, so nothing is hidden — and the sentence is still the one the screen wrote.
  assert.deepEqual(namesOn(routines), ['Push A'], 'the device kept it, so the list draws it');
  assert.equal(
    routines.log().transient.text,
    'Push A is still in your program — this device couldn’t store it.',
  );
});

test('a routine delete the device cannot keep says the routine is still in the program, and puts the row back', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const routines = await routinesList(t);
  gym.refuseWrites();

  menuOf(routines.screen()).props.items.find((item) => item.label === 'Delete').run();
  await settle();

  assert.deepEqual(gym.owed(), []);
  assert.equal(
    routines.log().transient.text,
    'Push A is still in your program — this device couldn’t store it.',
  );
  assert.deepEqual(findByClass(routines.screen(), 'gym-routine-name').map(textOf), ['Push A']);
});

test('the editor’s × drops the line from the draft and hands the way back to the room’s transient', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  const gym = await gymAccount(t, [confirmed('routine', 'routinePushA', {
    name: 'Push A', position: 0, entries: [{ exerciseId: 'bench-press' }, { exerciseId: 'dip' }],
  })]);
  const catalog = [{ id: 'bench-press', name: 'Bench Press' }, { id: 'dip', name: 'Dip' }];
  const editor = await roomWith(
    t,
    'products/gym/Routines.jsx',
    ({ RoutineEditor }, log) => RoutineEditor({ id: 'routinePushA', log: { ...log, catalog } }),
  );

  const entries = () => elementsOf(editor.screen())
    .find((each) => typeof each.type === 'function' && each.type.name === 'EntryList').props.entries;
  assert.deepEqual(entries().map((entry) => entry.exerciseId), ['bench-press', 'dip']);

  const list = () => elementsOf(editor.screen())
    .find((each) => typeof each.type === 'function' && each.type.name === 'EntryList');
  list().props.onRemove(0);
  assert.deepEqual(entries().map((entry) => entry.exerciseId), ['dip']);
  assert.equal(editor.log().transient.text, 'Bench Press is out of the routine.');
  assert.equal(editor.log().transient.action.label, 'Undo');

  // Back where it was, not appended to the end.
  editor.log().transient.action.run();
  assert.deepEqual(entries().map((entry) => entry.exerciseId), ['bench-press', 'dip']);
  assert.equal(editor.log().transient, null);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), [], 'a draft edit writes nothing');
});

test('the editor’s window closes when the editor does, because the draft it would restore into is gone', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  browserWith();
  await gymAccount(t, [confirmed('routine', 'routinePushA', { name: 'Push A', position: 0, entries: [{ exerciseId: 'dip' }] })]);
  const editor = await roomWith(
    t,
    'products/gym/Routines.jsx',
    ({ RoutineEditor }, log) => RoutineEditor({ id: 'routinePushA', log: { ...log, catalog: [{ id: 'dip', name: 'Dip' }] } }),
  );

  elementsOf(editor.screen())
    .find((each) => typeof each.type === 'function' && each.type.name === 'EntryList').props.onRemove(0);
  assert.equal(editor.log().held.length, 1);

  editor.view.unmount();
  assert.equal(editor.log().held.length, 0);
});

// A short finished workout: no sets, so its review offers Keep it or Discard.
const shortSession = () => confirmed('session', 'session0001', { startedAt: 1_755_000_000_000, finishedAt: 1_755_000_600_000 });

// A child component is not rendered by the harness, and the short-session block reads the account
// through hooks, so it is drawn inside the same render as the review that holds it.
const reviewWithShort = (review) => {
  const element = elementsOf(review).find((each) => typeof each.type === 'function' && each.type.name === 'ShortSession');
  return { review, short: element ? element.type(element.props) : null };
};

test('the finish screen waits for the initial pull before calling a workout the first session', async (t) => {
  browserWith();
  const { engine } = await gymAccount(t, [shortSession()]);
  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = false; }, ['self/gym']);
  const finish = await roomWith(t, 'products/gym/Finish.jsx', ({ FinishScreen }, log) => FinishScreen({ id: 'session0001', log }));
  assert.deepEqual(findByClass(finish.screen(), 'gym-finish-subtitle').map(textOf), ['Free session']);

  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = true; }, ['self/gym']);
  await settle();
  assert.deepEqual(findByClass(finish.screen(), 'gym-finish-subtitle').map(textOf), ['Your first session']);
});

test('the cached stored first-session stance advances when another session reaches its idle deadline', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  await gymAccount(t, [shortSession(), confirmed('session', 'session_open', { startedAt: NOW - 4 * 3600000 + 1000 })]);
  const finish = await roomWith(t, 'products/gym/Finish.jsx', ({ FinishScreen }, log) => FinishScreen({ id: 'session0001', log }));
  assert.deepEqual(findByClass(finish.screen(), 'gym-finish-subtitle').map(textOf), ['Your first session']);
  t.mock.timers.tick(1000);
  await settle();
  assert.equal(finish.log().session, null);
  assert.deepEqual(findByClass(finish.screen(), 'gym-finish-subtitle').map(textOf), ['Free session']);
});

test('Discard asks nothing, holds the session for the window, and only then lets it go to the store', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const finish = await roomWith(t, 'products/gym/Finish.jsx', ({ FinishScreen }, log) => reviewWithShort(FinishScreen({ id: 'session0001', log })));
  const short = () => finish.screen().short;
  const discard = findByClass(short(), 'gym-short-discard')[0];
  assert.equal(textOf(discard), 'Discard session');
  window.location.hash = '#/gym/finish/session0001';
  discard.props.onClick();

  // No confirmation stands between the press and the window; Law 2 refuses one on an undoable act.
  assert.equal(findByClass(short(), 'gym-confirm').length, 0);
  await settle();
  assert.deepEqual(gym.owed(), ['held delete session session0001']);
  assert.equal(finish.log().transient.text, '1 deleted.');
  assert.equal(finish.log().transient.action.label, 'Undo');
  assert.equal(window.location.hash, '#/gym', 'the lifter is back in the room, and the transient came with them');

  t.mock.timers.tick(UNDO_MS - 1);
  await settle();
  assert.deepEqual(gym.owed(), ['held delete session session0001']);
  t.mock.timers.tick(1);
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete session session0001']);
  assert.equal(finish.log().transient, null);
});

test('a discard taken back inside the window never reaches the store', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const finish = await roomWith(t, 'products/gym/Finish.jsx', ({ FinishScreen }, log) => reviewWithShort(FinishScreen({ id: 'session0001', log })));

  findByClass(finish.screen().short, 'gym-short-discard')[0].props.onClick();
  finish.log().transient.action.run();
  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), []);
});

test('a finished workout’s day menu discards it with no question, through the same window as every other delete', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const room = await roomWith(t, 'products/gym/Log.jsx', theLog);
  const discard = discardOf(room.screen(), 'session0001');
  assert.deepEqual({ label: discard.label, danger: discard.danger }, { label: 'Discard workout', danger: true });
  discard.run();
  assert.equal(room.log().hidden('session').has('session0001'), true);
  await settle();
  assert.deepEqual(gym.owed(), ['held delete session session0001']);
  assert.equal(room.log().transient.text, '1 deleted.');
  assert.equal(room.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS - 1);
  await settle();
  assert.deepEqual(gym.owed(), ['held delete session session0001']);
  t.mock.timers.tick(1);
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete session session0001']);
  assert.equal(room.log().transient, null);
});

test('a discard taken back never reaches the store', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const room = await roomWith(t, 'products/gym/Log.jsx', theLog);
  discardOf(room.screen(), 'session0001').run();
  room.log().transient.action.run();
  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), []);
});

test('a workout inside its discard window is off the log and reads as gone on its review, and Undo puts it back on both', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const screens = await loadScreen('products/gym/Log.jsx');
  const { FinishScreen } = await loadScreen('products/gym/Finish.jsx');
  const view = renderHook(t, () => {
    const log = useTrainingLog();
    return { log, screen: theLog(screens, log), review: reviewWithShort(FinishScreen({ id: 'session0001', log })) };
  }, { live: true });
  await settle();
  const days = () => tableOf(view.tree.screen).bands.map((band) => band.sessionId);
  assert.deepEqual(days(), ['session0001']);

  discardOf(view.tree.screen, 'session0001').run();
  await settle();
  assert.deepEqual(gym.owed(), ['held delete session session0001']);
  assert.deepEqual(days(), [], 'no second discard over a held one: the day is off the log');
  assert.deepEqual(findByClass(view.tree.review.review, 'gym-quiet').map(textOf), ['That session isn’t in your log.']);
  assert.equal(view.tree.review.short, null);

  view.tree.log.transient.action.run();
  await settle();
  assert.deepEqual(gym.owed(), []);
  assert.deepEqual(days(), ['session0001']);
  assert.notEqual(view.tree.review.short, null);
});

test('a routine reopened inside its delete window reads as gone in its editor, and Undo opens it again', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [pushA()]);
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const { RoutinesList, RoutineEditor } = await loadScreen('products/gym/Routines.jsx');
  const view = renderHook(t, () => {
    const log = useTrainingLog();
    return { log, routines: RoutinesList({ log }), editor: RoutineEditor({ id: 'routinePushA', log }) };
  }, { live: true });
  await settle();
  assert.equal(findByClass(view.tree.editor, 'gym-plan-name')[0].props.value, 'Push A');

  menuOf(view.tree.routines).props.items.find((item) => item.label === 'Delete').run();
  await settle();
  assert.deepEqual(gym.owed(), ['held delete routine routinePushA']);
  assert.deepEqual(findByClass(view.tree.editor, 'gym-quiet').map(textOf), ['This routine isn’t in your program.']);
  assert.equal(findByClass(view.tree.editor, 'gym-plan-name').length, 0, 'nothing to save over a held delete');

  view.tree.log.transient.action.run();
  await settle();
  assert.deepEqual(gym.owed(), []);
  assert.equal(findByClass(view.tree.editor, 'gym-plan-name')[0].props.value, 'Push A');
});

test('the count over the log follows its rows: a held session leaves it, and Undo puts it back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const workout = (id, daysAgo) => {
    const startedAt = NOW - daysAgo * 86_400_000;
    return [confirmed('session', id, { startedAt, finishedAt: startedAt + 3_600_000 }),
      confirmed('set', `${id}set`, { sessionId: id, exerciseId: 'bench-press', setNumber: 1, weightKg: 60, reps: 5, completedAt: startedAt + 600_000, note: '' })];
  };
  const gym = await gymAccount(t, [...workout('session0001', 2), ...workout('session0002', 1)]);
  const logScreen = await roomWith(t, 'products/gym/Log.jsx', theLog);
  const count = () => findByClass(logScreen.screen(), 'gym-log-count').map(textOf);
  assert.deepEqual(count(), ['2 workouts · 2 sets · 10 reps · loads in kg']);

  logScreen.log().holdDelete({ kind: 'session', id: 'session0002' });
  await settle();
  assert.deepEqual(gym.owed(), ['held delete session session0002']);
  assert.deepEqual(count(), ['1 workout · 1 set · 5 reps · loads in kg']);

  logScreen.log().transient.action.run();
  await settle();
  assert.deepEqual(count(), ['2 workouts · 2 sets · 10 reps · loads in kg']);
});

test('under a Movement filter the count is that movement’s, over every page of the scope, and a held session takes only its own from it', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const workout = (id, startedAt, routineId) => [
    confirmed('session', id, { startedAt, finishedAt: startedAt + 3_600_000, historyRoutineId: routineId }),
    confirmed('set', `${id}bench`, { sessionId: id, exerciseId: 'bench-press', setNumber: 1, weightKg: 60, reps: 5, completedAt: startedAt + 600_000, note: '' }),
    confirmed('set', `${id}squat`, { sessionId: id, exerciseId: 'back-squat', setNumber: 2, weightKg: 100, reps: 8, completedAt: startedAt + 1_200_000, note: '' }),
  ];
  const thisYear = Array.from({ length: 60 }, (_, index) => workout(`workout${String(index).padStart(4, '0')}`, NOW - (index + 1) * 86_400_000, 'routineEven'));
  const lastYear = workout('workoutOld1', new Date(2025, 5, 1, 18).getTime(), 'routineOther');
  await gymAccount(t, [...thisYear.flat(), ...lastYear]);
  let hash = '#/gym/log?exercise=bench-press';
  const logScreen = await roomWith(t, 'products/gym/Log.jsx', (screens, log) => theLog(screens, log, { hash }));
  const count = () => findByClass(logScreen.screen(), 'gym-log-count').map(textOf);
  const filteredTo = async (next) => { hash = next; logScreen.view.redraw(); await settle(); return count(); };

  assert.equal(tableOf(logScreen.screen()).bands.length, 50, 'the log holds one page of the 61');
  assert.deepEqual(count(), ['61 workouts · 61 sets · 305 reps · loads in kg']);
  assert.deepEqual(await filteredTo('#/gym/log?exercise=bench-press&year=2026'), ['60 workouts · 60 sets · 300 reps · loads in kg']);
  assert.deepEqual(await filteredTo('#/gym/log?exercise=bench-press&routine=routineOther'), ['1 workout · 1 set · 5 reps · loads in kg']);
  assert.deepEqual(await filteredTo('#/gym/log?routine=routineOther'), ['1 workout · 2 sets · 13 reps · loads in kg']);

  await filteredTo('#/gym/log?exercise=bench-press');
  logScreen.log().holdDelete({ kind: 'session', id: 'workout0000' });
  await settle();
  assert.deepEqual(count(), ['60 workouts · 60 sets · 300 reps · loads in kg']);
});

test('the live session’s sets follow the window: a held set leaves the mirror, and Undo puts it back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const set = (id, completedAt) => confirmed('set', id, { sessionId: 'sessionPhone', exerciseId: 'bench-press', setNumber: Number(id.at(-1)), weightKg: 60, reps: 5, completedAt, note: '' });
  const gym = await gymAccount(t, [confirmed('session', 'sessionPhone', { startedAt: NOW - 600_000 }), set('set0000001', NOW - 400_000), set('set0000002', NOW - 200_000)]);
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const view = renderHook(t, () => useTrainingLog(), { live: true });
  await settle();
  assert.deepEqual(view.log.sets.map((each) => each.id), ['set0000001', 'set0000002']);

  view.log.holdDelete({ kind: 'set', id: 'set0000002' });
  await settle();
  assert.deepEqual(gym.owed(), ['held delete set set0000002']);
  assert.deepEqual(view.log.sets.map((each) => each.id), ['set0000001']);

  view.log.transient.action.run();
  await settle();
  assert.deepEqual(view.log.sets.map((each) => each.id), ['set0000001', 'set0000002']);
});

test('a discard the device cannot keep says the workout was not discarded, and the log draws it', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const room = await roomWith(t, 'products/gym/Log.jsx', theLog);
  gym.refuseWrites();
  discardOf(room.screen(), 'session0001').run();
  await settle();
  assert.deepEqual(gym.owed(), []);
  assert.equal(room.log().transient.text, 'That session wasn’t discarded — this device couldn’t store it.');
  assert.equal(room.log().hidden('session').has('session0001'), false, 'the device kept it, so the log draws it');
});

test('the log hides a held workout at once and draws it again on Undo from the page it already read', async (t) => {
  browserWith();
  await gymAccount(t, [
    confirmed('session', 'session0001', { startedAt: 1_755_000_000_000, finishedAt: 1_755_003_600_000, displayName: 'Push A' }),
    confirmed('session', 'session0002', { startedAt: 1_754_900_000_000, finishedAt: 1_754_903_600_000, displayName: 'Pull A' }),
  ]);
  const screens = await loadScreen('products/gym/Log.jsx');
  let held = [{ key: 'session:session0001', kind: 'session', id: 'session0001', line: 'Session deleted.', at: 1, settling: false }];
  const screen = renderHook(t, () => theLog(screens, roomLog({ held })), { live: true });
  await settle();
  const days = () => tableOf(screen.tree).bands.map((band) => band.sessionId);
  assert.deepEqual(days(), ['session0002']);
  held = [];
  screen.redraw();
  assert.deepEqual(days(), ['session0001', 'session0002']);
});

test('the log’s empty stance reads the store: a held discard of the only workout invites nothing, and the settled one does', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [shortSession()]);
  const room = await roomWith(t, 'products/gym/Log.jsx', theLog);
  const empty = () => findByClass(room.screen(), 'gym-log-empty-title').map(textOf);
  const days = () => tableOf(room.screen()).bands.length;
  assert.equal(days(), 1);
  assert.deepEqual(empty(), []);

  discardOf(room.screen(), 'session0001').run();
  await settle();
  assert.equal(days(), 0, 'the day is off the log, which is all the window decides');
  assert.deepEqual(empty(), [], 'and the account still holds the workout, so nothing offers to log the first one');
  assert.equal(room.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.deepEqual(gym.owed(), ['ready delete session session0001']);
  assert.deepEqual(empty(), ['No workouts yet.']);
});

test('the cached stored past-workout spans advance when the room reaches a session idle deadline', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  await gymAccount(t, [confirmed('session', 'session_open', { startedAt: NOW - 4 * 3600000 + 1000 })]);
  const past = await roomWith(t, 'products/gym/backfill/Backfill.jsx', ({ Backfill }, log) => {
    const workout = Backfill({ target: 'free', log });
    return workout.type(workout.props);
  });
  findByClass(past.screen(), 'gym-past-link')[0].props.onClick();
  elementsOf(past.screen()).find((each) => each.props?.['aria-label'] === 'Start time').props.onChange({ target: { value: '15:30' } });
  assert.equal(findByClass(past.screen(), 'gym-past-refusal').length, 1);
  t.mock.timers.tick(1000);
  await settle();
  assert.equal(past.log().session, null);
  assert.deepEqual(findByClass(past.screen(), 'gym-past-refusal').map(textOf), []);
});

test('the past workout’s overlap refusal reads the account: it stands while the window holds the session it names, and falls away once the store has answered', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [confirmed('session', 'session0001', {
    startedAt: new Date(2026, 8, 24, 15).getTime(), finishedAt: new Date(2026, 8, 24, 16, 10).getTime(),
  })]);
  const past = await roomWith(t, 'products/gym/backfill/Backfill.jsx', ({ Backfill }, log) => {
    const workout = Backfill({ target: 'free', log });
    return workout.type(workout.props);
  });
  findByClass(past.screen(), 'gym-past-add')[0].props.onClick();
  past.view.redraw();
  elementsOf(past.screen()).find((each) => typeof each.type === 'function' && each.type.name === 'MovementPicker').props.onPick('bench-press');
  await settle();
  past.view.redraw();
  const cell = (field) => {
    const [movement] = elementsOf(past.screen()).filter((each) => typeof each.type === 'function' && each.type.name === 'Movement');
    return elementsOf(movement.type(movement.props))
      .find((each) => typeof each.type === 'function' && each.type.name === 'EditableNumber' && each.props.field === field);
  };
  cell('load').props.onCommit(60);
  past.view.redraw();
  cell('reps').props.onCommit(8);
  past.view.redraw();
  findByClass(past.screen(), 'gym-past-link')[0].props.onClick();
  past.view.redraw();
  elementsOf(past.screen()).find((each) => each.props?.['aria-label'] === 'Start time').props.onChange({ target: { value: '15:30' } });
  past.view.redraw();

  const refusal = () => findByClass(past.screen(), 'gym-past-refusal-body').map(textOf);
  const door = () => findByClass(past.screen(), 'gym-past-refusal-open').map((each) => each.props.href);
  assert.equal(refusal().length, 1, 'the account holds that session, so the workout that crosses it is refused');
  assert.deepEqual(door(), ['#/gym/session/session0001']);

  past.log().holdDelete({ kind: 'session', id: 'session0001' });
  await settle();
  past.view.redraw();
  assert.deepEqual(gym.owed(), ['held delete session session0001']);
  assert.equal(refusal().length, 1, 'a window decides which rows are drawn, and never whether a workout may be filed');
  assert.deepEqual(door(), ['#/gym/session/session0001'], 'and the door it offers still opens on a session that is there');

  t.mock.timers.tick(UNDO_MS);
  await settle();
  past.view.redraw();
  assert.deepEqual(gym.owed(), ['ready delete session session0001']);
  assert.deepEqual(refusal(), [], 'the store answered, so nothing is left to cross');
  assert.deepEqual(door(), [], 'and no door onto `This session isn’t in your log.`');
  findByClass(past.screen(), 'gym-save-do')[0].props.onClick();
  await settle();
  assert.deepEqual(gym.owed().map((line) => line.replace(/ses_[0-9a-f]{16}$/, 'ses_…')),
    ['ready delete session session0001', 'ready gym.importSession ses_…'], 'and the workout is filed');
});

// ── The two verbs that used to ask a question ───────────────────────────────
// A note and a weigh-in are deleted in one press, and every state a confirmation would carry is
// homed here: `are you sure` is the window, `this row is gone` is `log.hidden`, and a refusal is
// said by the room.

// The account's notes as the server confirmed them, in the store's order.
const storedNotes = (count) => Array.from({ length: count }, (_, at) =>
  confirmed('note', `note00000${at}`, { title: `Note ${at}`, body: '', ord: `a${at}`, updatedAt: 0 }));

const noteList = (tree) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === 'NoteList');
const noteEditor = (tree) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === 'NoteEditor');
const noteCount = (tree) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === 'CoachNavigation').props.noteCount;
const notesRoom = (t) => roomWith(t, 'products/gym/notes/Notes.jsx', ({ Notes }, log) => Notes({ log }));

test('a note delete is one press, leaves the editor in the same act, and is held on the device until the window closes', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, storedNotes(3));
  const notes = await notesRoom(t);

  const held = noteList(notes.screen()).props.notes[1];
  noteList(notes.screen()).props.onOpen(held);
  assert.notEqual(noteEditor(notes.screen()), undefined);
  noteEditor(notes.screen()).props.onDelete(held);
  await settle();

  assert.equal(noteEditor(notes.screen()), undefined, 'the editor is left in the same act');
  assert.deepEqual(noteList(notes.screen()).props.notes.map((note) => note.title), ['Note 0', 'Note 2']);
  assert.deepEqual(gym.owed(), ['held delete note note000001'], 'held on the device, and nothing is owed to the store yet');
  assert.equal(noteCount(notes.screen()), 3, 'the store still holds it');
  assert.equal(notes.log().transient.text, 'Note deleted.');
  assert.equal(notes.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS);
  await settle();
  // The release takes the note out of the store, so the list is read again and counts what it holds.
  assert.deepEqual(gym.owed(), ['ready delete note note000001']);
  assert.equal(noteCount(notes.screen()), 2, 'the list was read again from the store');
  assert.deepEqual(noteList(notes.screen()).props.notes.map((note) => note.title), ['Note 0', 'Note 2']);
});

test('the re-read after a note delete keeps the list drawn: the screen does not blank nine seconds after the act', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, storedNotes(3));
  const notes = await notesRoom(t);

  const held = noteList(notes.screen()).props.notes[1];
  noteList(notes.screen()).props.onOpen(held);
  noteEditor(notes.screen()).props.onDelete(held);
  await settle();

  // The release lands in the store; the re-read behind it is still in the air at that moment.
  const meanwhile = [];
  gym.engine.observe('self/gym').subscribe(() => meanwhile.push({
    titles: noteList(notes.screen())?.props.notes.map((note) => note.title),
    opening: findByClass(notes.screen(), 'gym-quiet').length,
  }));
  t.mock.timers.tick(UNDO_MS);
  await settle();

  assert.notEqual(meanwhile.length, 0, 'the store changed under the screen');
  for (const drawn of meanwhile) {
    assert.deepEqual(drawn, { titles: ['Note 0', 'Note 2'], opening: 0 }, 'the rows stand, never back to `Opening your notes…`');
  }
  assert.deepEqual(noteList(notes.screen()).props.notes.map((note) => note.title), ['Note 0', 'Note 2']);
});

test('a note delete taken back is never sent, and the row is back on the list', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, storedNotes(3));
  const notes = await notesRoom(t);

  const held = noteList(notes.screen()).props.notes[0];
  noteList(notes.screen()).props.onOpen(held);
  noteEditor(notes.screen()).props.onDelete(held);
  await settle();
  notes.log().transient.action.run();
  await settle();
  assert.deepEqual(noteList(notes.screen()).props.notes.map((note) => note.title), ['Note 0', 'Note 1', 'Note 2']);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), []);
});

test('the cap is the store’s count: a tenth note held for deletion still fills the account, so the cap line stands', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  await gymAccount(t, storedNotes(10));
  const notes = await notesRoom(t);
  assert.equal(textOf(findByClass(notes.screen(), 'gym-notes-full')[0]), '10 of 10 notes. Delete one to add another.');

  const held = noteList(notes.screen()).props.notes[9];
  noteList(notes.screen()).props.onOpen(held);
  noteEditor(notes.screen()).props.onDelete(held);
  await settle();

  assert.equal(noteList(notes.screen()).props.notes.length, 9, 'nine rows are drawn');
  assert.equal(textOf(findByClass(notes.screen(), 'gym-notes-full')[0]), '10 of 10 notes. Delete one to add another.');
  assert.equal(findByClass(notes.screen(), 'gym-notes-add').length, 0, 'and no door onto a mint the store would refuse');

  // Once the delete is released into the store, the account really has nine and the door comes back.
  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.equal(findByClass(notes.screen(), 'gym-notes-full').length, 0);
  assert.equal(textOf(findByClass(notes.screen(), 'gym-notes-add')[0]), 'Add a note');
});

test('a note delete the device cannot keep is said in the room’s words, and the row is back because nothing was taken', async (t) => {
  browserWith();
  const gym = await gymAccount(t, storedNotes(3));
  const notes = await notesRoom(t);
  // The browser's refusal carries no sentence, so what is read is the room's own.
  gym.refuseWrites();

  const held = noteList(notes.screen()).props.notes[1];
  noteList(notes.screen()).props.onOpen(held);
  noteEditor(notes.screen()).props.onDelete(held);
  await settle();

  assert.equal(notes.log().transient.text, 'That note wasn’t deleted — this device couldn’t store it.');
  assert.equal(notes.log().transient.action, null, 'a refusal carries no way back');
  assert.deepEqual(gym.owed(), []);
  // Nothing was taken, so the row is back — which is the state the sentence names, and the reason
  // it names the way out as trying again.
  assert.deepEqual(noteList(notes.screen()).props.notes.map((note) => note.title), ['Note 0', 'Note 1', 'Note 2']);
});

// Both screens that read the series, in one room: the chart owns one instance of `useBodyweight` and
// the log owns a second, and the hide is inside the hook precisely so the two never disagree.
async function weighInRoom(t, entries) {
  const gym = await gymAccount(t, entries.map(({ dateLocal, weightKg, recordedAt }) => confirmed('weighin', dateLocal, { kg: weightKg, recordedAt })));
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const screens = await loadScreen('products/gym/Log.jsx');
  const { getRoomActions } = await loadScreen('shell/roomActions.jsx');
  const named = (tree, name) => elementsOf(tree).find((each) => typeof each.type === 'function' && each.type.name === name);
  const view = renderHook(t, () => {
    const log = useTrainingLog();
    const screen = theLog(screens, log, { hash: '#/gym/log?only=bodyweight' });
    const chart = named(screen, 'BodyweightChart');
    return { log, screen, chart: chart.type(chart.props) };
  }, { live: true });
  await settle();
  // The weigh-ins the store holds, in the store's own words.
  const onTheLog = () => gym.engine.observe('self/gym').getSnapshot().stored
    .filter((row) => row.t === 'weighin' && row.life?.[0] !== 'dead')
    .map((row) => ({ dateLocal: row.id, weightKg: row.f.kg[0], recordedAt: row.f.recordedAt[0] }));
  // The newest weigh-in the log draws: the first of its rows.
  const latest = () => { const band = tableOf(view.tree.screen).bands.find((each) => each.kind === 'weigh-in'); return band ? { dateLocal: band.day, weightKg: band.weightKg } : null; };
  const chart = () => named(view.tree.chart, 'DotChart');
  const sheet = () => named(view.tree.screen, 'WeighIn');
  const weighIn = () => getRoomActions().find((action) => action.id === 'weigh-in').onSelect();
  // Every quiet line the log draws under its Bodyweight filter: its stance about the account and its chart's line.
  const quiet = () => [...findByClass(view.tree.chart, 'gym-quiet').map(textOf),
    ...findByClass(view.tree.screen, 'gym-log-empty').flatMap((block) => elementsOf(block).filter((each) => each.type === 'p').map(textOf))];
  return { owed: gym.owed, refuseWrites: gym.refuseWrites, onTheLog, log: () => view.tree.log, latest, chart, sheet, weighIn, logSheet: sheet, quiet };
}

test('a weigh-in delete is one press, closes the sheet over the transient, and drops the dot AND the log’s head reading together', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [
    { dateLocal: '2026-08-20', weightKg: 83.1, recordedAt: 1 },
    { dateLocal: today, weightKg: 82.4, recordedAt: 2 },
  ]);

  assert.equal(room.latest().dateLocal, today);
  assert.equal(room.chart().props.points.length, 2);

  room.chart().props.onPick(room.chart().props.points[1]);
  const sheet = room.sheet();
  assert.equal(sheet.props.fixedDate, today);
  sheet.props.onDelete(today);
  await settle();

  assert.equal(room.sheet(), undefined, 'a sheet over the room would hide the only Undo there is');
  assert.equal(room.chart().props.points.length, 1, 'the dot is gone');
  assert.equal(room.latest().dateLocal, '2026-08-20', 'and so is the head reading, from the same filter');
  assert.deepEqual(room.owed(), [`held delete weighin ${today}`]);
  assert.equal(room.log().transient.text, 'Weigh-in deleted.');
  assert.equal(room.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.deepEqual(room.owed(), [`ready delete weighin ${today}`]);
});

test('a weigh-in delete taken back puts the dot and the reading back, and never reaches the store', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [{ dateLocal: today, weightKg: 82.4, recordedAt: 2 }]);

  room.chart().props.onPick(room.chart().props.points[0]);
  room.sheet().props.onDelete(today);
  await settle();
  assert.equal(room.chart(), undefined, 'the only weigh-in there was: the chart draws no frame');
  assert.equal(room.latest(), null, 'and the head has no number to read');

  room.log().transient.action.run();
  await settle();
  assert.equal(room.chart().props.points.length, 1);
  assert.equal(room.latest().dateLocal, today);

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(room.owed(), []);
});

// `docs/design/guidelines/system-architecture.md` §3: a window decides which rows are drawn; it never decides what state a screen is in.
// The stance about the account reads the STORE, so the invitation to weigh in for the first time is
// never drawn over a number the transient is still offering back.
test('the chart’s empty stance reads the store, so a held delete of the only weigh-in draws no invitation and the settled one does', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [{ dateLocal: today, weightKg: 82.4, recordedAt: 2 }]);
  assert.deepEqual(room.quiet(), []);

  room.chart().props.onPick(room.chart().props.points[0]);
  room.sheet().props.onDelete(today);
  await settle();
  assert.equal(room.chart(), undefined, 'the dot is off the chart, which is the window’s whole business');
  assert.deepEqual(room.quiet(), [], 'and nothing offers to seed an account the store has not stopped holding');
  assert.equal(room.log().transient.action.label, 'Undo');

  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.deepEqual(room.onTheLog(), [], 'the store took it, and only now is the account empty');
  assert.deepEqual(room.quiet(), ['No weigh-ins yet.', 'Weigh in from the log and the number lands here.']);
});

test('a weigh-in delete the device cannot keep is said in the screen’s own words', async (t) => {
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [{ dateLocal: today, weightKg: 82.4, recordedAt: 2 }]);
  room.refuseWrites();

  room.chart().props.onPick(room.chart().props.points[0]);
  room.sheet().props.onDelete(today);
  await settle();

  assert.equal(room.log().transient.text, 'That weigh-in wasn’t deleted — this device couldn’t store it.');
  assert.equal(room.log().transient.action, null);
  assert.deepEqual(room.owed(), []);
  // The same rule on the other verb: nothing was taken, so the dot and the head reading are back.
  assert.equal(room.chart().props.points.length, 1);
  assert.equal(room.latest().dateLocal, today);
});

// The one id in this room a lifter can write again. Every other verb is keyed by a mint, so the
// window's two answers — the delete still standing, and the id recorded gone — can only ever be
// about the row that was there. A date can be written again, and then both answers are wrong.

test('a weigh-in written again on a day whose delete is still holding takes that delete back, and nothing is sent', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [{ dateLocal: today, weightKg: 82.4, recordedAt: 2 }]);

  room.chart().props.onPick(room.chart().props.points[0]);
  room.sheet().props.onDelete(today);
  await settle();
  assert.equal(room.log().transient.action.label, 'Undo');

  room.weighIn();
  await settle();
  assert.equal(await room.logSheet().props.onSave({ dateLocal: today, weightKg: 79.5, recordedAt: 3 }), null);
  await settle();
  assert.equal(room.log().held.length, 0, 'writing the day again IS the way back');
  assert.deepEqual(room.owed(), [`ready put weighin ${today} kg recordedAt`], 'the held delete is retired by the write');

  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(room.owed(), [`ready put weighin ${today} kg recordedAt`], 'no hold is left to destroy the new number');
  assert.deepEqual(room.onTheLog(), [{ dateLocal: today, weightKg: 79.5, recordedAt: NOW }]);
  assert.equal(room.latest().weightKg, 79.5);
});

test('a weigh-in written again on a day whose delete already settled is drawn: the dot and the head reading both come back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [{ dateLocal: today, weightKg: 82.4, recordedAt: 2 }]);

  room.chart().props.onPick(room.chart().props.points[0]);
  room.sheet().props.onDelete(today);
  await settle();
  t.mock.timers.tick(UNDO_MS);
  await settle();
  assert.deepEqual(room.onTheLog(), [], 'the store took it, and the room records the date gone');
  assert.equal(room.chart(), undefined);

  room.weighIn();
  await settle();
  assert.equal(await room.logSheet().props.onSave({ dateLocal: today, weightKg: 79.5, recordedAt: 3 }), null);
  await settle();

  assert.deepEqual(room.onTheLog(), [{ dateLocal: today, weightKg: 79.5, recordedAt: NOW + UNDO_MS }]);
  assert.equal(room.latest().weightKg, 79.5, 'a number on the log that the room draws nowhere would be the worse lie');
  // The dot the title names, and the stance beside it: the day is back in the account, so the chart
  // may not go on offering to seed an account that holds a number the head is reading out.
  assert.equal(room.chart().props.points.length, 1);
  assert.deepEqual(room.quiet(), []);
});

test('a weigh-in written again while the delete’s release is still landing is drawn: the room records nothing gone', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const today = gymMoment(Date.now()).today.text;
  const room = await weighInRoom(t, [{ dateLocal: today, weightKg: 82.4, recordedAt: 2 }]);

  room.chart().props.onPick(room.chart().props.points[0]);
  room.sheet().props.onDelete(today);
  await settle();

  // The seam the window has: the clock has fired, the engine is writing the release, and the day is
  // written again before that write has landed.
  t.mock.timers.tick(UNDO_MS);
  room.weighIn();
  const saved = room.logSheet().props.onSave({ dateLocal: today, weightKg: 79.5, recordedAt: 3 });
  assert.equal(await saved, null);
  await settle();

  assert.deepEqual(room.onTheLog(), [{ dateLocal: today, weightKg: 79.5, recordedAt: NOW + UNDO_MS }]);
  assert.equal(room.latest().weightKg, 79.5, 'the date was written again, so it is not a date the store answered for');
  // And the chart is reading the same account the head is: the day is a day the account holds.
  assert.equal(room.chart().props.points.length, 1);
  assert.deepEqual(room.quiet(), []);
});
