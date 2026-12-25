import test from 'node:test';
import assert from 'node:assert/strict';
import { useHistory, useHistoryDates } from '../../../../src/products/gym/logbook/useHistory.js';
import { gym as registry } from '../../../platform/sync/registries.js';
import { heldReplicas } from '../../../platform/sync/face.js';
import { provideReplicas, renderHook, settle } from '../harness.mjs';


test('history appends once and a changed filter never draws or appends an old scope', async (t) => {
  const reads = [];
  const api = { ready: true, history: (query) => new Promise((resolve, reject) => reads.push({ query, resolve, reject })) };
  let filters = {};
  const screen = renderHook(t, () => useHistory(filters, api));
  reads[0].resolve({ sessions: [{ id: 'latest' }], next: { before: 2, beforeId: 'latest' } });
  await settle();
  const first = screen.log.load();
  const duplicate = screen.log.load();
  assert.equal(reads.length, 2);
  assert.equal(await duplicate, undefined);
  reads[1].resolve({ sessions: [{ id: 'older' }], next: { before: 1, beforeId: 'older' } });
  await first;
  assert.deepEqual(screen.log.data.sessions, [{ id: 'latest' }, { id: 'older' }]);
  const stale = screen.log.load();
  filters = { exercise: 'squat' };
  screen.redraw();
  assert.deepEqual({ phase: screen.log.phase, data: screen.log.data }, { phase: 'loading', data: null });
  reads[2].resolve({ sessions: [{ id: 'stale' }], next: null });
  await stale;
  assert.equal(screen.log.data, null);
  reads[3].reject(new Error('offline'));
  await settle();
  assert.deepEqual({ phase: screen.log.phase, data: screen.log.data, failure: screen.log.failure }, { phase: 'failed', data: null, failure: true });
  screen.log.retry();
  reads[4].resolve({ sessions: [{ id: 'squat' }], next: null });
  await settle();
  assert.deepEqual(screen.log.data.sessions, [{ id: 'squat' }]);
});

test('date facets ignore date selection, track other filters and carry the local time zone', async (t) => {
  const reads = [];
  const api = { ready: true, history: (query) => new Promise((resolve) => reads.push({ query, resolve })) };
  let filters = { year: 2024, month: 3, exercise: 'bench' };
  const screen = renderHook(t, () => useHistoryDates(filters, api));
  assert.deepEqual(reads[0].query, { exercise: 'bench', timeZone: Intl.DateTimeFormat().resolvedOptions().timeZone, limit: 1 });
  reads[0].resolve({ months: [{ month: '2026-09', sessions: 3 }, { month: '2024-03', sessions: 2 }] });
  await settle();
  filters = { ...filters, year: 2026, month: 9 };
  screen.redraw();
  assert.equal(reads.length, 1);
  assert.deepEqual(screen.log.months, [{ month: '2026-09', sessions: 3 }, { month: '2024-03', sessions: 2 }]);
  filters = { ...filters, routine: 'pull' };
  screen.redraw();
  assert.deepEqual(screen.log.months, []);
  reads[1].resolve({ months: [{ month: '2026-09', sessions: 1 }] });
  await settle();
  assert.deepEqual(screen.log.months, [{ month: '2026-09', sessions: 1 }]);
});

test('local history reacts to sync while a token-scoped REST reader keeps its existing request', async (t) => {
  let records = { replica: null, drawn: [], stored: [], notices: [], firstPullComplete: true };
  const observation = { subscribe: () => () => {}, getSnapshot: () => records, release() {} };
  const replica = Object.freeze({ state: 'anon', account: null, binding: 'anon' });
  const engine = { registry, observe: () => observation, observeEngine: () => () => {}, getSnapshot: () => replica, activeBinding: () => replica.binding };
  provideReplicas(t, heldReplicas('gym', engine, { signedIn: false }));
  const calls = [];
  const api = { ready: true, live: true, history: async (query) => { calls.push(query); return { sessions: [{ id: String(calls.length) }], next: null }; } };
  let publicReads = 0;
  const rest = { ready: true, history: async () => { publicReads += 1; return { sessions: [], next: null }; } };
  const local = renderHook(t, () => useHistory({}, api));
  const shared = renderHook(t, () => useHistory({}, rest));
  await settle();
  assert.deepEqual(local.log.data.sessions, [{ id: '1' }]);
  records = { ...records, drawn: [{ id: 'phone-workout' }] };
  local.redraw(); shared.redraw();
  assert.deepEqual(local.log.data.sessions, [{ id: '1' }]);
  assert.equal(local.log.phase, 'ready');
  await settle();
  assert.deepEqual(local.log.data.sessions, [{ id: '2' }]);
  assert.equal(calls.length, 2);
  assert.equal(publicReads, 1);
});

test('a sync refresh preserves every loaded row past the projection page limit', async (t) => {
  let records = { replica: null, drawn: [], stored: [], notices: [], firstPullComplete: true };
  const observation = { subscribe: () => () => {}, getSnapshot: () => records, release() {} };
  const replica = Object.freeze({ state: 'anon', account: null, binding: 'anon' });
  const engine = { registry, observe: () => observation, observeEngine: () => () => {}, getSnapshot: () => replica, activeBinding: () => replica.binding };
  provideReplicas(t, heldReplicas('gym', engine, { signedIn: false }));
  let rows = Array.from({ length: 320 }, (_, index) => ({ id: `workout-${index}`, startedAt: 320 - index }));
  const calls = [];
  const api = { ready: true, live: true, history: async (query) => {
    calls.push(query);
    const available = rows.filter((row) => row.startedAt < (query.before ?? Infinity));
    const sessions = available.slice(0, Math.min(200, query.limit));
    const last = sessions.at(-1);
    return { sessions, next: available.length > sessions.length ? { before: last.startedAt, beforeId: last.id } : null };
  } };
  const screen = renderHook(t, () => useHistory({}, api));
  await settle();
  for (let page = 0; page < 4; page += 1) await screen.log.load();
  assert.equal(screen.log.data.sessions.length, 250);
  rows = [{ id: 'phone-workout', startedAt: 321 }, ...rows];
  records = { ...records, drawn: [{ id: 'phone-workout' }] };
  screen.redraw();
  await settle();
  assert.deepEqual(calls.slice(-2).map((query) => query.limit), [200, 50]);
  assert.deepEqual(screen.log.data.sessions, rows.slice(0, 250));
  assert.deepEqual(screen.log.data.next, { before: rows[249].startedAt, beforeId: rows[249].id });
});

test('a refresh whose continuation stalls fails while retaining the loaded history', async (t) => {
  let records = { replica: null, drawn: [], stored: [], notices: [], firstPullComplete: true };
  const observation = { subscribe: () => () => {}, getSnapshot: () => records, release() {} };
  const replica = Object.freeze({ state: 'anon', account: null, binding: 'anon' });
  const engine = { registry, observe: () => observation, observeEngine: () => () => {}, getSnapshot: () => replica, activeBinding: () => replica.binding };
  provideReplicas(t, heldReplicas('gym', engine, { signedIn: false }));
  const rows = Array.from({ length: 250 }, (_, index) => ({ id: String(index) }));
  let refresh = false;
  let calls = 0;
  const api = { ready: true, live: true, history: async (query) => {
    calls += 1;
    if (refresh) return { sessions: query.before ? [] : rows.slice(0, 200), next: { before: 1, beforeId: 'same' } };
    const start = query.before ?? 0;
    const sessions = rows.slice(start, start + query.limit);
    return { sessions, next: start + sessions.length < rows.length ? { before: start + sessions.length } : null };
  } };
  const screen = renderHook(t, () => useHistory({}, api));
  await settle();
  for (let page = 0; page < 4; page += 1) await screen.log.load();
  assert.deepEqual(screen.log.data.sessions, rows);
  refresh = true;
  records = { ...records, drawn: [{ id: 'phone' }] };
  screen.redraw();
  await settle();
  assert.equal(calls, 7);
  assert.equal(screen.log.phase, 'failed');
  assert.equal(screen.log.failure, true);
  assert.deepEqual(screen.log.data.sessions, rows);
});
