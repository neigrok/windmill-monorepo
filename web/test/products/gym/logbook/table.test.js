import test from 'node:test';
import assert from 'node:assert/strict';
import { FixedZone } from '../../../../src/platform/domain-kit/time.js';
import { gymReadView } from '../../../../src/products/gym/gymRuntime.js';
import { historyQuery, historyScope } from '../../../../src/products/gym/logbook/history.js';
import { logTable } from '../../../../src/products/gym/logbook/table.js';
import { confirmed } from '../harness.mjs';

test('a workout is a band of movement rows in first-logged order, each set a cell in logged order and a repeat marked same', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (hour, minute) => Date.UTC(2026, 10, 28, hour, minute);
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(17, 0), finishedAt: at(18, 0), historyRoutineId: 'rt_upper', displayName: 'Upper A' }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, completedAt: at(17, 1) }),
    confirmed('set', 'set_2', { sessionId: 'ses_a', exerciseId: 'dumbbell-row', weightKg: 30, reps: 10, completedAt: at(17, 2) }),
    confirmed('set', 'set_3', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, rpe: 9, completedAt: at(17, 3) }),
    confirmed('set', 'set_4', { sessionId: 'ses_a', exerciseId: 'dumbbell-row', weightKg: 30, reps: 10, completedAt: at(17, 4) }),
    confirmed('set', 'set_5', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 4, completedAt: at(17, 5) }),
    confirmed('set', 'set_6', { sessionId: 'ses_a', exerciseId: 'pull-up', weightKg: 0, reps: 8, completedAt: at(17, 6) }),
    confirmed('set', 'set_7', { sessionId: 'ses_a', exerciseId: 'pull-up', weightKg: 10, reps: 6, note: 'wide grip', completedAt: at(17, 7) }),
    confirmed('set', 'set_8', { sessionId: 'ses_a', exerciseId: 'dumbbell-bench-press', weightKg: 26, reps: 10, completedAt: at(17, 8) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const page = history.history({});
  const notes = new Set(history.log.sets.filter((set) => set.note).map((set) => set.id.record));

  const bands = logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters: historyQuery('#/gym'), notes, zone, now });

  assert.deepEqual(bands, [{
    kind: 'workout', sessionId: 'ses_a', day: '2026-11-28', startedAt: at(17, 0), finishedAt: at(18, 0),
    routineId: 'rt_upper', routineName: 'Upper A', closedItself: false, workingSets: 8, tonnageKg: 1120 + 600 + 60 + 520, weighIn: null,
    rows: [
      { exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 14, tonnageKg: 1120, cells: [
        { setId: 'set_1', weightKg: 80, reps: 5, hasNote: false, same: false },
        { setId: 'set_3', weightKg: 80, reps: 5, hasNote: false, same: true },
        { setId: 'set_5', weightKg: 80, reps: 4, hasNote: false, same: false },
      ], e1rm: 80 * (1 + 5 / 30), best: true },
      { exerciseId: 'dumbbell-row', name: 'Dumbbell Row', basis: null, reps: 20, tonnageKg: 600, cells: [
        { setId: 'set_2', weightKg: 30, reps: 10, hasNote: false, same: false },
        { setId: 'set_4', weightKg: 30, reps: 10, hasNote: false, same: true },
      ], e1rm: 30 * (1 + 10 / 30), best: true },
      { exerciseId: 'pull-up', name: 'Pull Up', basis: 'added', reps: 14, tonnageKg: 60, cells: [
        { setId: 'set_6', weightKg: 0, reps: 8, hasNote: false, same: false },
        { setId: 'set_7', weightKg: 10, reps: 6, hasNote: true, same: false },
      ], e1rm: null, best: false },
      { exerciseId: 'dumbbell-bench-press', name: 'Dumbbell Bench Press', basis: 'each', reps: 10, tonnageKg: 520, cells: [
        { setId: 'set_8', weightKg: 26, reps: 10, hasNote: false, same: false },
      ], e1rm: 26 * (1 + 10 / 30), best: true },
    ],
  }]);
});

test('a movement neither the catalogue nor its sets name has no name, never its id', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (hour, minute) => Date.UTC(2026, 10, 28, hour, minute);
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(17, 0), finishedAt: at(18, 0) }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'ex_0123456789abcdef', weightKg: 40, reps: 10, completedAt: at(17, 1) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const page = history.history({});

  const bands = logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters: historyQuery('#/gym'), zone, now });

  assert.deepEqual(bands, [{
    kind: 'workout', sessionId: 'ses_a', day: '2026-11-28', startedAt: at(17, 0), finishedAt: at(18, 0), routineId: null, routineName: null,
    closedItself: false, workingSets: 1, tonnageKg: null, weighIn: null,
    rows: [{ exerciseId: 'ex_0123456789abcdef', name: null, basis: null, reps: 10, tonnageKg: null,
      cells: [{ setId: 'set_1', weightKg: 40, reps: 10, hasNote: false, same: false }], e1rm: null, best: false }],
  }]);
});

test('two workouts on one day: the later carries the day\'s weigh-in, and a rest day\'s weigh-in is a band of its own', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (day, hour, minute = 0) => Date.UTC(2026, 10, day, hour, minute);
  const rows = [
    confirmed('session', 'ses_am', { startedAt: at(26, 7), finishedAt: at(26, 8) }),
    confirmed('set', 'set_am', { sessionId: 'ses_am', exerciseId: 'back-squat', weightKg: 100, reps: 5, completedAt: at(26, 7, 10) }),
    confirmed('session', 'ses_pm', { startedAt: at(26, 18), finishedAt: at(26, 18, 20) }),
    confirmed('set', 'set_pm', { sessionId: 'ses_pm', exerciseId: 'bench-press', weightKg: 60, reps: 8, completedAt: at(26, 18, 20) }),
    confirmed('weighin', '2026-11-25', { kg: 81.9, recordedAt: at(25, 7) }),
    confirmed('weighin', '2026-11-26', { kg: 81.6, recordedAt: at(26, 7) }),
    confirmed('weighin', '2026-11-27', { kg: 81.4, recordedAt: at(27, 7) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const page = history.history({});

  const bands = logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters: historyQuery('#/gym'), zone, now });

  assert.deepEqual(bands, [
    { kind: 'weigh-in', day: '2026-11-27', weightKg: 81.4, changeKg: -0.2 },
    { kind: 'workout', sessionId: 'ses_pm', day: '2026-11-26', startedAt: at(26, 18), finishedAt: at(26, 18, 20), routineId: null,
      routineName: null, closedItself: true, workingSets: 1, tonnageKg: 480, weighIn: { day: '2026-11-26', weightKg: 81.6, changeKg: -0.3 },
      rows: [{ exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 8, tonnageKg: 480,
        cells: [{ setId: 'set_pm', weightKg: 60, reps: 8, hasNote: false, same: false }], e1rm: 60 * (1 + 8 / 30), best: true }] },
    { kind: 'workout', sessionId: 'ses_am', day: '2026-11-26', startedAt: at(26, 7), finishedAt: at(26, 8), routineId: null,
      routineName: null, closedItself: false, workingSets: 1, tonnageKg: 500, weighIn: null,
      rows: [{ exerciseId: 'back-squat', name: 'Back Squat', basis: null, reps: 5, tonnageKg: 500,
        cells: [{ setId: 'set_am', weightKg: 100, reps: 5, hasNote: false, same: false }], e1rm: 100 * (1 + 5 / 30), best: true }] },
    { kind: 'weigh-in', day: '2026-11-25', weightKg: 81.9, changeKg: null },
  ]);
});

test('a weigh-in is woven only down to the oldest loaded workout while older workouts wait unloaded, and all of them once none do', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (day, hour, minute = 0) => Date.UTC(2026, 10, day, hour, minute);
  const rows = [
    confirmed('session', 'ses_old', { startedAt: at(20, 17), finishedAt: at(20, 18) }),
    confirmed('set', 'set_old', { sessionId: 'ses_old', exerciseId: 'bench-press', weightKg: 100, reps: 5, completedAt: at(20, 17, 5) }),
    confirmed('session', 'ses_new', { startedAt: at(28, 17), finishedAt: at(28, 18) }),
    confirmed('set', 'set_new', { sessionId: 'ses_new', exerciseId: 'bench-press', weightKg: 90, reps: 5, completedAt: at(28, 17, 5) }),
    confirmed('weighin', '2026-11-15', { kg: 82, recordedAt: at(15, 7) }),
    confirmed('weighin', '2026-11-24', { kg: 81.5, recordedAt: at(24, 7) }),
    confirmed('weighin', '2026-11-29', { kg: 81, recordedAt: at(29, 7) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const first = history.history({ limit: 1 });
  const whole = history.history({});
  const newer = { kind: 'workout', sessionId: 'ses_new', day: '2026-11-28', startedAt: at(28, 17), finishedAt: at(28, 18), routineId: null,
    routineName: null, closedItself: false, workingSets: 1, tonnageKg: 450, weighIn: null,
    rows: [{ exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 5, tonnageKg: 450,
      cells: [{ setId: 'set_new', weightKg: 90, reps: 5, hasNote: false, same: false }], e1rm: 90 * (1 + 5 / 30), best: false }] };

  const paged = logTable({ sessions: first.sessions, next: first.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters: historyQuery('#/gym'), zone, now });
  const complete = logTable({ sessions: whole.sessions, next: whole.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters: historyQuery('#/gym'), zone, now });

  assert.deepEqual(first.next, { before: at(28, 17), beforeId: 'ses_new' });
  assert.deepEqual(paged, [{ kind: 'weigh-in', day: '2026-11-29', weightKg: 81, changeKg: -0.5 }, newer]);
  assert.deepEqual(complete, [
    { kind: 'weigh-in', day: '2026-11-29', weightKg: 81, changeKg: -0.5 },
    newer,
    { kind: 'weigh-in', day: '2026-11-24', weightKg: 81.5, changeKg: -0.5 },
    { kind: 'workout', sessionId: 'ses_old', day: '2026-11-20', startedAt: at(20, 17), finishedAt: at(20, 18), routineId: null,
      routineName: null, closedItself: false, workingSets: 1, tonnageKg: 500, weighIn: null,
      rows: [{ exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 5, tonnageKg: 500,
        cells: [{ setId: 'set_old', weightKg: 100, reps: 5, hasNote: false, same: false }], e1rm: 100 * (1 + 5 / 30), best: true }] },
    { kind: 'weigh-in', day: '2026-11-15', weightKg: 82, changeKg: null },
  ]);
});

test('a Movement filter keeps each workout\'s row of that movement and drops the weigh-in bands', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (day, hour, minute = 0) => Date.UTC(2026, 10, day, hour, minute);
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(28, 17), finishedAt: at(28, 18), historyRoutineId: 'rt_upper', displayName: 'Upper A' }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, completedAt: at(28, 17, 1) }),
    confirmed('set', 'set_2', { sessionId: 'ses_a', exerciseId: 'barbell-row', weightKg: 70, reps: 8, completedAt: at(28, 17, 2) }),
    confirmed('session', 'ses_b', { startedAt: at(26, 17), finishedAt: at(26, 18) }),
    confirmed('set', 'set_3', { sessionId: 'ses_b', exerciseId: 'back-squat', weightKg: 100, reps: 5, completedAt: at(26, 17, 1) }),
    confirmed('weighin', '2026-11-27', { kg: 81.4, recordedAt: at(27, 7) }),
    confirmed('weighin', '2026-11-28', { kg: 81.6, recordedAt: at(28, 7) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const filters = historyQuery('#/gym/log?exercise=bench-press');
  const page = history.history(historyScope(filters));

  const bands = logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters, zone, now });

  assert.deepEqual(bands, [{
    kind: 'workout', sessionId: 'ses_a', day: '2026-11-28', startedAt: at(28, 17), finishedAt: at(28, 18), routineId: 'rt_upper',
    routineName: 'Upper A', closedItself: false, workingSets: 2, tonnageKg: 960, weighIn: { day: '2026-11-28', weightKg: 81.6, changeKg: 0.2 },
    rows: [{ exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 5, tonnageKg: 400,
      cells: [{ setId: 'set_1', weightKg: 80, reps: 5, hasNote: false, same: false }], e1rm: 80 * (1 + 5 / 30), best: true }],
  }]);
});

test('a Routine filter keeps every row of its workouts and drops the weigh-in bands', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (day, hour, minute = 0) => Date.UTC(2026, 10, day, hour, minute);
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(28, 17), finishedAt: at(28, 18), historyRoutineId: 'rt_upper', displayName: 'Upper A' }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, completedAt: at(28, 17, 1) }),
    confirmed('set', 'set_2', { sessionId: 'ses_a', exerciseId: 'barbell-row', weightKg: 70, reps: 8, completedAt: at(28, 17, 2) }),
    confirmed('session', 'ses_b', { startedAt: at(26, 17), finishedAt: at(26, 18), historyRoutineId: 'rt_lower', displayName: 'Lower A' }),
    confirmed('set', 'set_3', { sessionId: 'ses_b', exerciseId: 'back-squat', weightKg: 100, reps: 5, completedAt: at(26, 17, 1) }),
    confirmed('weighin', '2026-11-27', { kg: 81.4, recordedAt: at(27, 7) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const filters = historyQuery('#/gym/log?routine=rt_upper');
  const page = history.history(historyScope(filters));

  const bands = logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters, zone, now });

  assert.deepEqual(bands, [{
    kind: 'workout', sessionId: 'ses_a', day: '2026-11-28', startedAt: at(28, 17), finishedAt: at(28, 18), routineId: 'rt_upper',
    routineName: 'Upper A', closedItself: false, workingSets: 2, tonnageKg: 960, weighIn: null,
    rows: [
      { exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 5, tonnageKg: 400,
        cells: [{ setId: 'set_1', weightKg: 80, reps: 5, hasNote: false, same: false }], e1rm: 80 * (1 + 5 / 30), best: true },
      { exerciseId: 'barbell-row', name: 'Barbell Row', basis: null, reps: 8, tonnageKg: 560,
        cells: [{ setId: 'set_2', weightKg: 70, reps: 8, hasNote: false, same: false }], e1rm: 70 * (1 + 8 / 30), best: true },
    ],
  }]);
});

test('the Bodyweight filter lists only weigh-ins, newest first, each with its change from the one before', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (day, hour, minute = 0) => Date.UTC(2026, 10, day, hour, minute);
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(28, 17), finishedAt: at(28, 18) }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, completedAt: at(28, 17, 1) }),
    confirmed('weighin', '2026-10-30', { kg: 82.1, recordedAt: Date.UTC(2026, 9, 30, 7) }),
    confirmed('weighin', '2026-11-02', { kg: 82.4, recordedAt: at(2, 7) }),
    confirmed('weighin', '2026-11-28', { kg: 81.6, recordedAt: at(28, 7) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const read = (filters) => {
    const page = history.history(historyScope(filters));
    return logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
      progress: history.log.progress, filters, zone, now });
  };

  assert.deepEqual(read(historyQuery('#/gym/log?only=bodyweight')), [
    { kind: 'weigh-in', day: '2026-11-28', weightKg: 81.6, changeKg: -0.8 },
    { kind: 'weigh-in', day: '2026-11-02', weightKg: 82.4, changeKg: 0.3 },
    { kind: 'weigh-in', day: '2026-10-30', weightKg: 82.1, changeKg: null },
  ]);
  assert.deepEqual(read(historyQuery('#/gym/log?year=2026&month=11&only=bodyweight')), [
    { kind: 'weigh-in', day: '2026-11-28', weightKg: 81.6, changeKg: -0.8 },
    { kind: 'weigh-in', day: '2026-11-02', weightKg: 82.4, changeKg: 0.3 },
  ]);
});

test('a Date filter weaves only the weigh-ins of its month', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const rows = [
    confirmed('session', 'ses_oct', { startedAt: Date.UTC(2026, 9, 20, 17), finishedAt: Date.UTC(2026, 9, 20, 18) }),
    confirmed('set', 'set_1', { sessionId: 'ses_oct', exerciseId: 'bench-press', weightKg: 80, reps: 5, completedAt: Date.UTC(2026, 9, 20, 17, 1) }),
    confirmed('weighin', '2026-10-02', { kg: 82.4, recordedAt: Date.UTC(2026, 9, 2, 7) }),
    confirmed('weighin', '2026-11-28', { kg: 81.6, recordedAt: Date.UTC(2026, 10, 28, 7) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const filters = historyQuery('#/gym/log?year=2026&month=10');
  const page = history.history(historyScope(filters));

  const bands = logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters, zone, now });

  assert.deepEqual(bands, [
    { kind: 'workout', sessionId: 'ses_oct', day: '2026-10-20', startedAt: Date.UTC(2026, 9, 20, 17), finishedAt: Date.UTC(2026, 9, 20, 18),
      routineId: null, routineName: null, closedItself: false, workingSets: 1, tonnageKg: 400, weighIn: null,
      rows: [{ exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 5, tonnageKg: 400,
        cells: [{ setId: 'set_1', weightKg: 80, reps: 5, hasNote: false, same: false }], e1rm: 80 * (1 + 5 / 30), best: true }] },
    { kind: 'weigh-in', day: '2026-10-02', weightKg: 82.4, changeKg: null },
  ]);
});

test('a workout still open heads the unfiltered log alone', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const openWorkout = { id: 'ses_open', startedAt: Date.UTC(2026, 10, 30, 11), routineName: 'Upper B' };
  const weighIns = [{ dateLocal: '2026-11-29', weightKg: 81, recordedAt: null }];

  const unfiltered = logTable({ sessions: [], next: null, weighIns, filters: historyQuery('#/gym'), openWorkout, zone, now });
  const dated = logTable({ sessions: [], next: null, weighIns, filters: historyQuery('#/gym/log?year=2026'), openWorkout, zone, now });
  const bodyweight = logTable({ sessions: [], next: null, weighIns, filters: historyQuery('#/gym/log?only=bodyweight'), openWorkout, zone, now });

  assert.deepEqual(unfiltered, [
    { kind: 'open', sessionId: 'ses_open', day: '2026-11-30', startedAt: Date.UTC(2026, 10, 30, 11), routineName: 'Upper B' },
    { kind: 'weigh-in', day: '2026-11-29', weightKg: 81, changeKg: null },
  ]);
  assert.deepEqual(dated, [{ kind: 'weigh-in', day: '2026-11-29', weightKg: 81, changeKg: null }]);
  assert.deepEqual(bodyweight, [{ kind: 'weigh-in', day: '2026-11-29', weightKg: 81, changeKg: null }]);
});

test('an empty history is an empty table, and weigh-ins alone are still listed', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const history = gymReadView({ drawn: [], stored: [], firstPullComplete: true }, { now, zone });
  const page = history.history({});

  assert.deepEqual(logTable({ sessions: page.sessions, next: page.next, weighIns: history.bodyweight().entries, catalog: history.exercises(),
    progress: history.log.progress, filters: historyQuery('#/gym'), zone, now }), []);
  assert.deepEqual(logTable({ sessions: [], next: null, weighIns: [{ dateLocal: '2026-11-29', weightKg: 81, recordedAt: null }],
    filters: historyQuery('#/gym'), zone, now }), [{ kind: 'weigh-in', day: '2026-11-29', weightKg: 81, changeKg: null }]);
});

test('the shared log\'s read, which carries no notes and no weigh-ins, marks no set as noted and lists no weigh-in', () => {
  const zone = new FixedZone(0);
  const now = Date.UTC(2026, 10, 30, 12);
  const at = (hour, minute) => Date.UTC(2026, 10, 28, hour, minute);
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(17, 0), finishedAt: at(18, 0) }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, note: 'left shoulder', completedAt: at(17, 1) }),
    confirmed('set', 'set_2', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, note: 'easy', completedAt: at(17, 2) }),
    confirmed('weighin', '2026-11-27', { kg: 81.4, recordedAt: at(7, 0) }),
    confirmed('weighin', '2026-11-28', { kg: 81.6, recordedAt: at(7, 0) }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now, zone });
  const page = history.history({ projection: 'progress' });

  const bands = logTable({ sessions: page.sessions, next: page.next, catalog: page.exercises, progress: page.progress,
    filters: historyQuery('#/gym'), zone, now });

  assert.deepEqual(bands, [{
    kind: 'workout', sessionId: 'ses_a', day: '2026-11-28', startedAt: at(17, 0), finishedAt: at(18, 0), routineId: null, routineName: null,
    closedItself: false, workingSets: 2, tonnageKg: 800, weighIn: null,
    rows: [{ exerciseId: 'bench-press', name: 'Bench Press', basis: null, reps: 10, tonnageKg: 800, cells: [
      { setId: 'set_1', weightKg: 80, reps: 5, hasNote: false, same: false },
      { setId: 'set_2', weightKg: 80, reps: 5, hasNote: false, same: true },
    ], e1rm: 80 * (1 + 5 / 30), best: true }],
  }]);
});
