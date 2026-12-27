import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { spellWeightsIn, weightUnit } from '../../../../src/products/gym/units.js';
import { gymApi } from '../../../../src/products/gym/gymApi.js';
import { browserWith, confirmed, elementsOf, findByClass, gymAccount, loadScreen, renderHook, settle, textOf } from '../harness.mjs';

function button(tree, label) {
  return elementsOf(tree).find((element) => (element.type === 'button' || element.type?.name === 'Button') && element.props.children === label);
}

test('setup previews without mutation, requires a successful read, and retries creation with the same identity', async (t) => {
  browserWith();
  await gymAccount(t);
  t.mock.method(gymApi, 'logShares', async () => []);
  const requests = [];
  t.mock.method(gymApi, 'createLogShare', async (body) => {
    requests.push(body);
    if (requests.length === 1) throw new Error('Connection lost');
    return { ...body, url: 'https://windmill.test/#/gym/shared-log/token', expiresAt: 1000 };
  });
  const { LogShareScreen } = await loadScreen('products/gym/share/LogShare.jsx');
  const screen = renderHook(t, () => LogShareScreen());
  await settle();
  assert.equal(findByClass(screen.tree, 'gym-share-active').length, 0);
  button(screen.tree, 'Preview').props.onClick();
  assert.deepEqual(requests, []);
  assert.equal(button(screen.tree, 'Create link').props.disabled, true);
  const reader = elementsOf(screen.tree).find((element) => element.type?.name === 'ReadOnlyLog');
  reader.props.onReady(true);
  await button(screen.tree, 'Create link').props.onClick();
  assert.equal(requests.length, 1);
  await button(screen.tree, 'Create link').props.onClick();
  assert.deepEqual(requests, [requests[0], requests[0]]);
  assert.equal(textOf(findByClass(screen.tree, 'gym-heading')[0]), 'Share log');
  assert.equal(textOf(findByClass(screen.tree, 'gym-share-subtitle')[0]), 'Link ready');
});

test('active links retain scope and expiry, copy exact URL, and revoke into a receipt', async (t) => {
  browserWith();
  const share = { id: 'link', mode: 'live', scope: 'all', url: 'https://windmill.test/#/gym/shared-log/token', expiresAt: 1000 };
  await gymAccount(t);
  t.mock.method(gymApi, 'logShares', async () => [share]);
  const revoke = t.mock.method(gymApi, 'revokeLogShare', async () => null);
  const copied = [];
  navigator.clipboard = { writeText: async (value) => copied.push(value) };
  const { LogShareScreen } = await loadScreen('products/gym/share/LogShare.jsx');
  const screen = renderHook(t, () => LogShareScreen()); await settle();
  findByClass(screen.tree, 'gym-share-active-row')[0].props.onClick();
  await button(screen.tree, 'Copy link').props.onClick();
  assert.deepEqual(copied, [share.url]);
  await button(screen.tree, 'Revoke link').props.onClick();
  assert.deepEqual(revoke.mock.calls[0].arguments, ['link']);
  assert.equal(textOf(findByClass(screen.tree, 'gym-share-subtitle')[0]), 'Link revoked');
  assert.equal(button(screen.tree, 'Copy link'), undefined);
});

const tableOf = (tree) => elementsOf(tree).find((element) => element.type?.name === 'LogTable').props;

test('a public deep link loads bounded pages until the workout it names, outlines it, and never calls an owner read', async (t) => {
  browserWith();
  // The viewer's own log holds a workout of its own, which a public link may never draw.
  await gymAccount(t, [confirmed('session', 'ownerWorkout', { startedAt: 30, finishedAt: 40 })]);
  const calls = [];
  t.mock.method(gymApi, 'sharedLog', async (token, query) => {
    calls.push({ token, query });
    const older = Boolean(query.before);
    return { sessions: [{ id: older ? 'older' : 'newer', startedAt: older ? 10 : 20, sets: [], movements: [] }], next: older ? null : { before: 20, beforeId: 'newer' }, summary: { sessions: 2, sets: 0, reps: 0, tonnageKg: 0 }, months: [], exercises: [], routines: [], share: { mode: 'snapshot', scope: 'all' } };
  });
  const { ReadOnlyLog } = await loadScreen('products/gym/share/LogShare.jsx');
  const screen = renderHook(t, () => ReadOnlyLog({ token: 'token', hash: '#/gym/shared-log/token?session=older' }));
  await settle(); await settle();
  const table = tableOf(screen.tree);
  assert.deepEqual(table.bands.map((band) => band.sessionId), ['newer', 'older'], 'every day is the shared log’s');
  assert.deepEqual({ highlight: table.highlight, editor: table.editor ?? null }, { highlight: 'older', editor: null });
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  assert.deepEqual(calls, [
    { token: 'token', query: { timeZone, limit: 1 } },
    { token: 'token', query: { timeZone, limit: 50 } },
    { token: 'token', query: { before: 20, beforeId: 'newer', timeZone, limit: 50 } },
  ]);
});

test('a shared log reads in kilograms without changing the owner’s pounds preference', async (t) => {
  browserWith();
  const originalUnit = weightUnit();
  spellWeightsIn('lb');
  t.after(() => spellWeightsIn(originalUnit));
  t.mock.method(gymApi, 'sharedLog', async () => ({ sessions: [{ id: 'workout', routineName: 'Push A', startedAt: 1000, finishedAt: 61000, workingSetCount: 2, reps: 16, tonnageKg: 960,
    movements: [{ exerciseId: 'bench', sets: 2, reps: 16, tonnageKg: 960 }],
    sets: [{ id: 'first', exerciseId: 'bench', exercise: 'Bench Press', reps: 8, weightKg: 60, completedAt: 2000 }, { id: 'second', exerciseId: 'bench', exercise: 'Bench Press', reps: 8, weightKg: 60, completedAt: 3000 }] }],
    summary: { sessions: 1, sets: 2, reps: 16, tonnageKg: 960 }, months: [], exercises: [{ id: 'bench', name: 'Bench Press', sessions: 1, equipment: 'barbell' }], routines: [], next: null }));
  const { ReadOnlyLog } = await loadScreen('products/gym/share/LogShare.jsx');
  const { cellLoad } = await loadScreen('products/gym/logbook/LogTable.jsx');
  const screen = renderHook(t, () => ReadOnlyLog({ token: 'token', hash: '#/gym/shared-log/token' }));
  await settle();
  const table = tableOf(screen.tree);
  assert.equal(table.unit, 'kg');
  assert.deepEqual(table.bands[0].rows[0].cells.map((cell) => `${cellLoad(cell.weightKg, null, table.unit)} × ${cell.reps}`), ['60 × 8', '60 × 8']);
  assert.deepEqual(findByClass(screen.tree, 'gym-log-count').map(textOf), ['1 workout · 2 sets · 16 reps · loads in kg']);
  assert.equal(weightUnit(), 'lb');
});

test('a shared log filtered to a movement counts that movement’s rows, and claims no count while older pages are unread', async (t) => {
  browserWith();
  const workout = (id, startedAt) => ({ id, startedAt, finishedAt: startedAt + 60000, workingSetCount: 3, reps: 24, tonnageKg: 1960, sets: [],
    movements: [{ exerciseId: 'bench', sets: 1, reps: 8, tonnageKg: 360 }, { exerciseId: 'squat', sets: 2, reps: 16, tonnageKg: 1600 }] });
  t.mock.method(gymApi, 'sharedLog', async (token, query) => ({
    sessions: query.limit === 1 || !query.before ? [workout('newer', 200000)] : [workout('older', 100000)],
    summary: { sessions: 2, sets: 6, reps: 48, tonnageKg: 3920 }, months: [], exercises: [{ id: 'bench', name: 'Bench Press', sessions: 2, equipment: 'barbell' }],
    routines: [], next: query.before ? null : { before: 200000, beforeId: 'newer' } }));
  const { ReadOnlyLog } = await loadScreen('products/gym/share/LogShare.jsx');
  const screen = renderHook(t, () => ReadOnlyLog({ token: 'token', hash: '#/gym/shared-log/token?exercise=bench' }));
  await settle();
  const count = () => findByClass(screen.tree, 'gym-log-count').map(textOf);
  assert.deepEqual(count(), ['Loads in kg']);

  await tableOf(screen.tree).foot.onLoad();
  await settle();
  assert.deepEqual(count(), ['2 workouts · 2 sets · 16 reps · loads in kg']);
});

test('a preview reads the owner’s log in the scope the link would carry, read-only, with its filters kept in the page', async (t) => {
  browserWith();
  await gymAccount(t, [confirmed('session', 'sessionLatest', { startedAt: 1000, finishedAt: 2000 })]);
  const { ReadOnlyLog } = await loadScreen('products/gym/share/LogShare.jsx');
  window.location.hash = '#/gym/share-log';
  const preview = { id: 'draft', mode: 'snapshot', scope: 'all' };
  const screen = renderHook(t, () => ReadOnlyLog({ preview }));
  await settle();
  assert.deepEqual(tableOf(screen.tree).bands.map((band) => band.sessionId), ['sessionLatest']);
  assert.equal(tableOf(screen.tree).editor ?? null, null);
  tableOf(screen.tree).heads.date.props.onClear();
  assert.equal(window.location.hash, '#/gym/share-log', 'a preview’s filter never moves the page');
});

test('public date controls stay mounted while a new year is loading', async (t) => {
  browserWith();
  let finish;
  const page = { sessions: [], summary: { sessions: 0, sets: 0, reps: 0, tonnageKg: 0 }, months: [{ month: '2024-01', sessions: 1 }], exercises: [], routines: [], next: null };
  t.mock.method(gymApi, 'sharedLog', async (token, query) => query.from ? new Promise((resolve) => { finish = resolve; }) : page);
  const { ReadOnlyLog } = await loadScreen('products/gym/share/LogShare.jsx');
  let hash = '#/gym/shared-log/token';
  const screen = renderHook(t, () => ReadOnlyLog({ token: 'token', hash }));
  await settle();
  hash += '?year=2024'; screen.redraw();
  assert.equal(tableOf(screen.tree).heads.date.props.value, '2024');
  assert.deepEqual(findByClass(screen.tree, 'gym-log-count').map(textOf), ['Opening the shared log…']);
  assert.equal(findByClass(screen.tree, 'gym-log-empty').length, 0);
  finish(page); await settle();
  assert.deepEqual(findByClass(screen.tree, 'gym-log-empty').map((block) => textOf(elementsOf(block).find((each) => each.type === 'p'))), ['No workouts match these filters.']);
});

test('a shared log outlines the workout its address names, and a new address moves the outline', async (t) => {
  browserWith();
  t.mock.method(gymApi, 'sharedLog', async () => ({ sessions: [{ id: 'june', startedAt: 20, sets: [], movements: [] }, { id: 'january', startedAt: 10, sets: [], movements: [] }], summary: { sessions: 2, sets: 0, reps: 0, tonnageKg: 0 }, months: [], exercises: [], routines: [], next: null }));
  const { ReadOnlyLog } = await loadScreen('products/gym/share/LogShare.jsx');
  let hash = '#/gym/shared-log/token?year=2024&session=june';
  const screen = renderHook(t, () => ReadOnlyLog({ token: 'token', hash }));
  await settle();
  assert.equal(tableOf(screen.tree).highlight, 'june');
  hash = '#/gym/shared-log/token?year=2024&session=january'; screen.redraw();
  assert.equal(tableOf(screen.tree).highlight, 'january');
});

test('Share log’s classes are its own: gym.css styles none of them for ShareWorkout’s panel', () => {
  const read = (file) => fs.readFileSync(new URL(`../../../../src/products/gym/${file}`, import.meta.url), 'utf8');
  const classes = [...new Set([...read('share/LogShare.jsx').matchAll(/className="([^"]+)"/g)].flatMap(([, names]) => names.split(' ')))]
    .filter((name) => /^gym-(log-)?share/.test(name));
  const sheet = read('gym.css');
  assert.ok(classes.length > 10);
  assert.deepEqual(classes.filter((name) => new RegExp(`\\.${name}(?![\\w-])`).test(sheet)), []);
});
