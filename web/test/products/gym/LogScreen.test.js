import test from 'node:test';
import assert from 'node:assert/strict';

import { UNDO_MS } from '../../../src/products/gym/fix.js';
import { browserWith, confirmed, elementsOf, findByClass, gymAccount, loadScreen, renderHook, roomLog, settle, textOf } from './harness.mjs';

const NOW = Date.UTC(2026, 9, 6, 12);

// One finished session holding one set, as the server confirmed it. Finished on the set's own
// instant, it is a session that closed on its own.
function sessionWithASet({ finishedAt = 1_755_003_600_000 } = {}) {
  return [
    confirmed('session', 'session0001', { startedAt: 1_755_000_000_000, finishedAt }),
    confirmed('set', 'set0000001', { sessionId: 'session0001', exerciseId: 'back-squat', setNumber: 1, weightKg: 100, reps: 5, note: '', completedAt: 1_755_000_600_000 }),
  ];
}

// The log and the room it lives in, rendered as one: the withheld window belongs to the room, so the log is drawn inside a
// room that holds it. `table()` is the table the log draws — its bands, its editor and its foot.
async function logInARoom(t, props = {}) {
  const { useTrainingLog } = await loadScreen('products/gym/useTrainingLog.js');
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const view = renderHook(t, () => {
    const log = useTrainingLog();
    const screen = LogList({ log, ...props });
    return { log, screen: screen.type(screen.props) };
  }, { live: true });
  await settle();
  const table = () => elementsOf(view.tree.screen).find((each) => each.type?.name === 'LogTable').props;
  const cellOf = (setId) => {
    for (const band of table().bands) for (const row of band.rows ?? []) {
      const cell = row.cells.find((each) => each.setId === setId);
      if (cell) return { band, row, cell };
    }
    return null;
  };
  return { view, log: () => view.tree.log, screen: () => view.tree.screen, table, cellOf, transient: () => view.tree.log.transient };
}

const removeTheFirstSet = (room) => {
  const { band, row, cell } = room.cellOf('set0000001');
  room.table().editor.remove(band, row, cell);
};

test('a fix under a barbell’s load floor keeps the stored load and names it, while a bodyweight load keeps its sign', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [...sessionWithASet(), confirmed('set', 'set0000002', { sessionId: 'session0001',
    exerciseId: 'back-extension', setNumber: 1, weightKg: 10, reps: 12, note: '', completedAt: 1_755_000_900_000 })]);
  const room = await logInARoom(t);
  const fix = (setId, changes) => { const { band, row, cell } = room.cellOf(setId); return room.table().editor.fix(band, row, cell, changes); };

  assert.deepEqual(await fix('set0000001', { weightKg: -10 }), { refusal: 'Enter 0 or more, or cancel to keep 100' });
  await settle();
  assert.deepEqual(gym.owed(), [], 'the refused load is never written');
  assert.equal(await fix('set0000002', { weightKg: -10 }), null);
  await settle();
  assert.deepEqual(gym.owed(), ['ready update set set0000002 weightKg']);
});

test('a fix that sends nothing writes nothing, and a fix sends load, reps and note alone so a stored rating stays', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [confirmed('session', 'session0001', { startedAt: 1_755_000_000_000, finishedAt: 1_755_003_600_000 }),
    confirmed('set', 'set0000001', { sessionId: 'session0001', exerciseId: 'back-squat', setNumber: 1, weightKg: 100, reps: 5, rpe: 8, note: '', completedAt: 1_755_000_600_000 })]);
  const room = await logInARoom(t);
  const { band, row, cell } = room.cellOf('set0000001');
  assert.equal(await room.table().editor.fix(band, row, cell, {}), null);
  await settle();
  assert.deepEqual(gym.owed(), []);
  assert.equal(await room.table().editor.fix(band, row, cell, { reps: 6, note: 'paused' }), null);
  await settle();
  assert.deepEqual(gym.owed(), ['ready update set set0000001 note reps']);
});

test('the log waits for the initial pull before claiming an empty or unmatched history', async (t) => {
  browserWith();
  const { engine } = await gymAccount(t, [confirmed('note', 'note000001', { title: 'Note', body: '', ord: 'a', updatedAt: 0 })]);
  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = false; }, ['self/gym']);
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const log = roomLog({ catalog: [{ id: 'chin', name: 'Chin-up' }] });
  const drawn = (props) => { const screen = LogList({ log, ...props }); return screen.type(screen.props); };
  const view = renderHook(t, () => ({
    empty: drawn({}),
    filtered: drawn({ hash: '#/gym/log?year=2024&exercise=chin' }),
    selected: drawn({ sessionId: 'sessionMissing' }),
  }), { live: true });
  await settle();
  const said = (tree) => findByClass(tree, 'gym-log-empty').map(textOf);
  const notice = (tree) => elementsOf(tree).find((each) => each.type?.name === 'LogTable').props.notice;
  assert.deepEqual([said(view.tree.empty), said(view.tree.filtered), said(view.tree.selected)], [[], [], []]);
  assert.deepEqual(findByClass(view.tree.empty, 'gym-first-pull').map(textOf), ['Getting your log…']);
  assert.equal(notice(view.tree.selected), null);

  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = true; }, ['self/gym']);
  await settle();
  assert.deepEqual(said(view.tree.empty), ['No workouts yet.Log one from Routines, or add a past one.']);
  assert.deepEqual(elementsOf(view.tree.empty).filter((each) => each.type?.name === 'Button').map((each) => [each.props.children, each.props.href]),
    [['Open Routines', '#/gym/routines']]);
  assert.deepEqual(said(view.tree.filtered), ['No Chin-up sessions in 2024.']);
  assert.equal(textOf(notice(view.tree.selected)), 'This session isn’t in your log.');
});

test('the log draws arrived sessions without claiming totals before the initial pull, and a log that holds every page simply ends', async (t) => {
  browserWith();
  const { engine } = await gymAccount(t, sessionWithASet());
  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = false; }, ['self/gym']);
  const room = await logInARoom(t);
  assert.deepEqual(room.table().bands.map((band) => band.sessionId), ['session0001']);
  assert.equal(room.table().foot.state, null);
  assert.deepEqual(findByClass(room.screen(), 'gym-log-count'), [], 'no totals over a history this browser does not hold yet');

  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'].booted = true; }, ['self/gym']);
  await settle();
  room.view.redraw();
  assert.equal(room.table().foot.state, null);
  assert.deepEqual(findByClass(room.screen(), 'gym-log-count').map(textOf), ['1 workout · 1 set · 5 reps · loads in kg']);
});

test('the log’s empty stance advances when the room reaches a session idle deadline', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  await gymAccount(t, [confirmed('session', 'session_open', { startedAt: NOW - 4 * 3600000 + 1000 })]);
  const room = await logInARoom(t);
  assert.deepEqual(findByClass(room.screen(), 'gym-log-empty-title').map(textOf), ['No workouts yet.']);
  t.mock.timers.tick(1000);
  await settle();
  assert.equal(room.log().session, null);
  assert.deepEqual(findByClass(room.screen(), 'gym-log-empty-title').map(textOf), [], 'the store holds a finished workout now');
});

test('a removed set stays in its row struck through while its window holds it, and goes when the clock runs out', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, sessionWithASet());
  const room = await logInARoom(t);
  removeTheFirstSet(room);
  await settle();
  room.view.redraw();
  assert.deepEqual(gym.owed(), ['held delete set set0000001'], 'held on the device at once, and not sent');
  assert.equal(room.transient().text, '100 × 5 is out of the log.');
  assert.equal(room.transient().action.label, 'Undo');
  assert.equal(room.table().editor.held('set0000001'), true);
  assert.deepEqual(room.cellOf('set0000001').cell, { setId: 'set0000001', weightKg: 100, reps: 5, hasNote: false, same: false });

  t.mock.timers.tick(UNDO_MS);
  await settle();
  room.view.redraw();
  assert.deepEqual(gym.owed(), ['ready delete set set0000001'], 'released for sending as the window closes');
  assert.equal(room.transient(), null);
  assert.equal(room.cellOf('set0000001'), null, 'the row closes up once the hold settles');
});

test('Undo inside the window takes the delete off the device, and the set is back as it was', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, sessionWithASet());
  const room = await logInARoom(t);
  removeTheFirstSet(room);
  await settle();
  room.transient().action.run();
  await settle();
  room.view.redraw();
  assert.equal(room.table().editor.held('set0000001'), false);
  assert.deepEqual(room.cellOf('set0000001').cell, { setId: 'set0000001', weightKg: 100, reps: 5, hasNote: false, same: false });
  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.deepEqual(gym.owed(), [], 'a delete taken back never happened');
});

test('a delete the browser cannot keep says the set is still in the log, and leaves the set as it was', async (t) => {
  browserWith();
  const gym = await gymAccount(t, sessionWithASet());
  const room = await logInARoom(t);
  gym.refuseWrites();
  removeTheFirstSet(room);
  await settle();
  room.view.redraw();
  assert.equal(room.transient().text, 'That set is still in the log — this device couldn’t store it.');
  assert.equal(room.transient().action, null, 'nothing is left to undo');
  assert.equal(room.table().editor.held('set0000001'), false);
  assert.deepEqual(gym.owed(), []);
});

test('a workout’s day menu offers its share only to an account the shell has settled, and its edits only to a replica that can send them', async (t) => {
  browserWith();
  await gymAccount(t, sessionWithASet());
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const menu = async (seat) => {
    const view = renderHook(t, () => { const screen = LogList({ log: roomLog(), ...seat }); return screen.type(screen.props); }, { live: true });
    await settle();
    const { bands, editor } = elementsOf(view.tree).find((each) => each.type?.name === 'LogTable').props;
    const day = editor.dayMenu(bands[0]);
    return { items: day.items.map((item) => item.id), share: day.share?.props.sessionId ?? null, editable: editor.editable(bands[0]) };
  };
  assert.deepEqual(await menu({}), { items: ['edit', 'review', 'discard'], share: null, editable: true });
  assert.deepEqual(await menu({ signedIn: true }), { items: ['edit', 'share', 'review', 'discard'], share: 'session0001', editable: true });
  assert.deepEqual(await menu({ anonymous: true }), { items: ['review', 'discard'], share: null, editable: false });
});

test('a workout’s rows say only added, beside a bodyweight movement, and a dumbbell’s load reads as itself', async (t) => {
  browserWith();
  await gymAccount(t, [
    confirmed('session', 'session0001', { startedAt: 1_755_000_000_000, finishedAt: 1_755_003_600_000 }),
    ...[['set0000001', 'dumbbell-bench-press', 16], ['set0000002', 'goblet-squat', 24], ['set0000003', 'pull-up', -10],
      ['set0000004', 'back-squat', 100], ['set0000005', 'leg-press', 140]].map(([id, exerciseId, weightKg], index) =>
      confirmed('set', id, { sessionId: 'session0001', exerciseId, setNumber: 1, weightKg, reps: 8, note: '', completedAt: 1_755_000_600_000 + index * 1000 })),
  ]);
  const room = await logInARoom(t);
  assert.deepEqual(room.table().bands[0].rows.map(({ name, basis }) => ({ name, basis })), [
    { name: 'Dumbbell Bench Press', basis: null }, { name: 'Goblet Squat', basis: null }, { name: 'Pull Up', basis: 'added' },
    { name: 'Back Squat', basis: null }, { name: 'Leg Press', basis: null }]);
  const { cellLoad } = await loadScreen('products/gym/logbook/LogTable.jsx');
  assert.deepEqual([cellLoad(16, null), cellLoad(-10, 'added'), cellLoad(10, 'added'), cellLoad(0, 'added'), cellLoad(100, null)], ['16', '−10', '+10', 'bw', '100']);
});

test('a set removed and then a set added to the same workout: Undo still brings the removed set back', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  const gym = await gymAccount(t, [...sessionWithASet({ finishedAt: 1_755_003_600_000 }),
    confirmed('set', 'set0000002', { sessionId: 'session0001', exerciseId: 'back-squat', setNumber: 2, weightKg: 100, reps: 5, note: '', completedAt: 1_755_000_700_000 })]);
  const room = await logInARoom(t);
  removeTheFirstSet(room);
  await settle();
  const { band, row } = room.cellOf('set0000002');
  const added = await room.table().editor.add(band, row, { weightKg: 105, reps: 3 });
  await settle();
  room.view.redraw();
  assert.equal(typeof added.setId, 'string');
  assert.equal(room.transient().action.label, 'Undo');
  room.transient().action.run();
  await settle();
  room.view.redraw();
  assert.deepEqual(room.cellOf('set0000001').cell, { setId: 'set0000001', weightKg: 100, reps: 5, hasNote: false, same: false });
  assert.deepEqual(room.cellOf(added.setId).cell, { setId: added.setId, weightKg: 105, reps: 3, hasNote: false, same: false });
  t.mock.timers.tick(UNDO_MS * 2);
  await settle();
  assert.equal(gym.owed().some((line) => line.includes('delete set set0000001')), false, 'the removed set was never deleted');
});

test('a workout’s correction saved while one of its sets is held keeps that set for its Undo', async (t) => {
  t.mock.timers.enable({ apis: ['Date', 'setTimeout'], now: NOW });
  browserWith();
  await gymAccount(t, [...sessionWithASet(), confirmed('set', 'set0000002', { sessionId: 'session0001', exerciseId: 'back-squat', setNumber: 2,
    weightKg: 110, reps: 3, note: '', completedAt: 1_755_000_700_000 })]);
  const room = await logInARoom(t);
  removeTheFirstSet(room);
  await settle();
  const { useGymApi } = await loadScreen('products/gym/gymRuntime.js');
  const api = renderHook(t, () => useGymApi()).tree;
  await api.correctSession('session0001', { requestId: 'fix_correction1', startedAt: 1_755_000_000_000, finishedAt: 1_755_003_600_000, routineName: 'Legs',
    sets: [{ id: 'set0000002', exerciseId: 'back-squat', setNumber: 1, weightKg: 112.5, reps: 3, note: '', completedAt: 1_755_000_700_000 }] });
  await settle();
  room.transient().action.run();
  await settle();
  room.view.redraw();
  assert.deepEqual(room.table().bands[0].rows[0].cells.map(({ setId, weightKg }) => ({ setId, weightKg })),
    [{ setId: 'set0000001', weightKg: 100 }, { setId: 'set0000002', weightKg: 112.5 }]);
});

test('a set added after a workout that closed on its last set lands after that set, whatever the ids', async (t) => {
  browserWith();
  await gymAccount(t, sessionWithASet({ finishedAt: 1_755_000_600_000 }));
  const room = await logInARoom(t);
  for (let added = 0; added < 6; added += 1) {
    const { band, row } = room.cellOf('set0000001');
    const answer = await room.table().editor.add(band, row, { weightKg: 100 + added, reps: 5 });
    assert.equal(typeof answer.setId, 'string', JSON.stringify(answer));
    await settle();
    room.view.redraw();
    assert.equal(room.table().bands[0].rows[0].cells.at(-1).setId, answer.setId, `added set ${added + 1} is the row's last`);
  }
  assert.deepEqual(room.table().bands[0].rows[0].cells.map((cell) => cell.weightKg), [100, 100, 101, 102, 103, 104, 105]);
});

test('Bodyweight under a month with no weigh-in counts none and says so, naming the month', async (t) => {
  browserWith();
  await gymAccount(t, [...sessionWithASet(), confirmed('weighin', '2025-08-08', { kg: 80, recordedAt: 1 })]);
  const { LogList } = await loadScreen('products/gym/Log.jsx');
  const view = renderHook(t, () => { const screen = LogList({ log: roomLog(), hash: '#/gym/log?year=2025&month=07&only=bodyweight' }); return screen.type(screen.props); }, { live: true });
  await settle();
  assert.deepEqual(findByClass(view.tree, 'gym-log-count').map(textOf), ['0 weigh-ins · weights in kg']);
  assert.deepEqual(findByClass(view.tree, 'gym-log-empty').map((block) => textOf(elementsOf(block).find((each) => each.type === 'p'))), ['No weigh-ins in July 2025.']);
});
