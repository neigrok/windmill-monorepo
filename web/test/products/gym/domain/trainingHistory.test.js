import assert from 'node:assert/strict';
import test from 'node:test';
import { Reader, Views } from '../../../../src/platform/domain-kit/reading.js';
import { FixedZone, Instant, Moment } from '../../../../src/platform/domain-kit/time.js';
import { registry } from '../../../../src/products/gym/registry.js';
import { Session } from '../../../../src/products/gym/domain/training.js';
import { TrainingHistory } from '../../../../src/products/gym/domain/trainingHistory.js';
import { confirmed } from '../confirmed.mjs';

function nextUp({ routines = [], sessions = [], firstPullComplete = true }) {
  const drawn = [...routines, ...sessions];
  const views = Views.ofRecords(registry, { drawn, stored: drawn, firstPullComplete });
  return new TrainingHistory(new Reader(views, Session.scope, new Moment(new Instant(9_000_000), new FixedZone(0)))).nextUp();
}

function routine(id, name, position, movements = ['back-squat']) {
  return confirmed('routine', id, { name, position, entries: movements.map((exerciseId) => ({ exerciseId })) });
}

function session(id, routineId, startedAt, { isRunning = false, name = null } = {}) {
  return confirmed('session', id, { startedAt, finishedAt: isRunning ? null : startedAt + 1000, routineId, displayName: name });
}

test('the routine trained longest ago comes next, by its latest workout, and one never trained waits behind those that were', () => {
  const routines = [routine('routineNew', 'New routine', 0), routine('routineLower', 'Lower A', 1), routine('routineUpper', 'Upper A', 2)];
  const sessions = [session('session1', 'routineLower', 1000), session('session2', 'routineUpper', 2000), session('session3', 'routineLower', 3000)];

  assert.deepEqual(nextUp({ routines, sessions }), { kind: 'routine', id: 'routineUpper', name: 'Upper A', lastTrainedAt: 2000 });
});

test('of two routines trained at one instant, and with none trained, the first listed comes next', () => {
  const routines = [routine('routineB', 'Second listed', 1), routine('routineA', 'First listed', 0)];
  const tied = [session('session1', 'routineB', 1000), session('session2', 'routineA', 1000)];

  assert.deepEqual([nextUp({ routines, sessions: tied }), nextUp({ routines })], [
    { kind: 'routine', id: 'routineA', name: 'First listed', lastTrainedAt: 1000 },
    { kind: 'routine', id: 'routineA', name: 'First listed', lastTrainedAt: null },
  ]);
});

test('a routine with no movement is never offered, trained or not', () => {
  const empty = routine('routineEmpty', 'Empty routine', 0, []);

  assert.deepEqual([
    nextUp({ routines: [empty], sessions: [session('session1', 'routineEmpty', 1000)] }),
    nextUp({ routines: [empty, routine('routineLower', 'Lower A', 1)], sessions: [session('session1', 'routineEmpty', 1000)] }),
  ], [
    { kind: 'none' },
    { kind: 'routine', id: 'routineLower', name: 'Lower A', lastTrainedAt: null },
  ]);
});

test('before the first pull a running workout is known and nothing else is', () => {
  const routines = [routine('routineLower', 'Lower A', 0)];
  const running = session('session1', 'routineLower', 8_999_000, { isRunning: true, name: 'Lower A' });

  assert.deepEqual([
    nextUp({ routines, sessions: [running], firstPullComplete: false }),
    nextUp({ routines, sessions: [session('session1', 'routineLower', 1000)], firstPullComplete: false }),
    nextUp({ firstPullComplete: false }),
  ], [{ kind: 'running', name: 'Lower A' }, { kind: 'unread' }, { kind: 'unread' }]);
});
