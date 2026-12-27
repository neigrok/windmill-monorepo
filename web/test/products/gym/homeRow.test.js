import test from 'node:test';
import assert from 'node:assert/strict';

import { confirmed, gymAccount, loadScreen, renderHook, settle, browserWith, textOf } from './harness.mjs';

// What gym's row on Home hands the shell to draw.
function shown({ type, props }) {
  const { href = null, line = null, meta = null, action = null } = props;
  return { row: type.name, href, line, meta: textOf(meta), action: action && [action.label, action.isPrimary ? 'primary' : 'secondary', action.href ?? 'acts'] };
}

test('gym’s row offers the routine trained longest ago, starts it where it stands and then carries the workout on', async (t) => {
  browserWith();
  const day = 86_400_000;
  const finished = (id, routineId, ago) => confirmed('session', id, { startedAt: Date.now() - ago * day, finishedAt: Date.now() - ago * day + 1000, routineId });
  await gymAccount(t, [
    confirmed('routine', 'routineLower', { name: 'Lower A', position: 0, entries: [{ exerciseId: 'back-squat' }] }),
    confirmed('routine', 'routineUpper', { name: 'Upper A', position: 1, entries: [{ exerciseId: 'bench-press' }] }),
    finished('session1', 'routineLower', 2),
    finished('session2', 'routineUpper', 5),
  ]);
  const { HomeRow } = await loadScreen('products/gym/HomeRow.jsx');
  const row = renderHook(t, () => HomeRow(), { live: true });

  assert.deepEqual(shown(row.tree), { row: 'RoomRow', href: '#/gym/routines/routineUpper', line: 'Upper A', meta: 'Trained 5 days ago', action: ['Start', 'secondary', 'acts'] });

  await row.tree.props.action.onClick();
  await settle();
  assert.equal(window.location.hash, '#/gym/workout');
  assert.deepEqual(shown(row.tree), { row: 'RoomRow', href: '#/gym/workout', line: 'Upper A', meta: 'In progress', action: ['Continue', 'primary', '#/gym/workout'] });
});

test('a start the browser would not store says so in the row, which stays as it was', async (t) => {
  browserWith();
  const { refuseWrites } = await gymAccount(t, [confirmed('routine', 'routineLower', { name: 'Lower A', position: 0, entries: [{ exerciseId: 'back-squat' }] })]);
  const { HomeRow } = await loadScreen('products/gym/HomeRow.jsx');
  const row = renderHook(t, () => HomeRow(), { live: true });
  assert.equal(shown(row.tree).meta, 'Never trained');

  refuseWrites();
  await row.tree.props.action.onClick();
  await settle();
  assert.deepEqual({ ...shown(row.tree), hash: window.location.hash }, { row: 'RoomRow', href: '#/gym/routines/routineLower', line: 'Lower A',
    meta: 'The workout didn’t start — this device couldn’t store it.', action: ['Start', 'secondary', 'acts'], hash: '#/gym' });
});

test('until the first pull ends gym’s row holds its place, and says the routines did not load once the server is out of reach', async (t) => {
  browserWith();
  const { engine } = await gymAccount(t, [confirmed('routine', 'routineLower', { name: 'Lower A', position: 0, entries: [{ exerciseId: 'back-squat' }] })]);
  await engine.write(null, (device) => { device.activeReplica.cursors['self/gym'] = { ...device.activeReplica.cursorOf('self/gym'), booted: false }; }, ['self/gym']);
  const { HomeRow } = await loadScreen('products/gym/HomeRow.jsx');
  const row = renderHook(t, () => HomeRow(), { live: true });
  const reads = [shown(row.tree)];

  engine.answered(false);
  row.redraw();
  reads.push(shown(row.tree));

  assert.deepEqual(reads, [
    { row: 'HeldRoomRow', href: null, line: null, meta: '', action: null },
    { row: 'UnreadRoomRow', href: null, line: 'The routines didn’t load.', meta: '', action: null },
  ]);
});
