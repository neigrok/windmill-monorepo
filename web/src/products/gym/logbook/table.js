import { compareText } from '../../../platform/domain-kit/entities.js';
import { Instant, LocalDay } from '../../../platform/domain-kit/time.js';
import { roundToQuantum } from '../../../../../packages/api-contract/sync/reference/core/values.js';
import { Bodyweight, WeighInRules } from '../domain/bodyweight.js';
import { closedOnItsOwn, groupByExercise, sameSet } from '../log.js';
import { movementRead, progressSnapshot } from '../progress/progress.js';
import { BODYWEIGHT_ONLY } from './history.js';

// The log as a paper table, newest first: a band per finished workout holding one row per movement with its sets across,
// and a band per weigh-in on a day with no workout; under the Bodyweight filter, every weigh-in with the routine trained
// that day and a gap row where more than a week passed without one. `sessions` and `next` are a history
// page, `weighIns` the bodyweight entries, `catalog` the movements, `progress` the progress read, `filters` the history
// query, `notes` the ids of sets holding a note and `marksClosed` whether a workout that closed on its own is marked — the
// owner's log asks both, a shared log neither — and `zone` the zone that makes a day local.
export function logTable({ sessions, next = null, weighIns = [], catalog = [], progress = null, filters = {}, notes = new Set(),
  marksClosed = false, zone, now = Date.now() }) {
  const days = weighInDays(weighIns, filters);
  if (filters.only === BODYWEIGHT_ONLY) {
    const trained = new Map();
    for (const session of sessions) {
      const day = LocalDay.in(new Instant(session.startedAt), zone).text;
      if (!trained.has(day)) trained.set(day, session.routineName || null);
    }
    return days.flatMap((entry) => {
      const band = { kind: 'weigh-in', ...entry, routineName: trained.get(entry.day) ?? null };
      if (entry.sinceDays === null || entry.sinceDays <= Bodyweight.gapDays) return [band];
      return [band, { kind: 'gap', from: LocalDay.parse(entry.day).adding(-entry.sinceDays).text, to: entry.day }];
    });
  }

  const estimates = movementEstimates(progress, catalog, now);
  const weighed = new Map(days.map((entry) => [entry.day, entry]));
  const workouts = sessions.map((session) => {
    const day = LocalDay.in(new Instant(session.startedAt), zone).text;
    // Two workouts on one day: the later, listed first, carries the day's weigh-in.
    const weighIn = weighed.get(day) ?? null;
    weighed.delete(day);
    return {
      kind: 'workout', sessionId: session.id, day, startedAt: session.startedAt, finishedAt: session.finishedAt,
      routineId: session.routineId ?? null, routineName: session.routineName || null, closedItself: marksClosed && closedOnItsOwn(session, session.sets),
      workingSets: session.workingSetCount, tonnageKg: session.tonnageKg, weighIn,
      rows: groupByExercise(session.sets).filter(([exerciseId]) => !filters.exercise || exerciseId === filters.exercise)
        .map(([exerciseId, sets]) => {
          const movement = catalog.find((entry) => entry.id === exerciseId);
          const totals = session.movements.find((entry) => entry.exerciseId === exerciseId);
          const estimate = estimates.of(exerciseId, session.id);
          return {
            // Null when neither the catalogue nor the set names the movement: the table never shows an id.
            exerciseId, name: movement?.name || sets[0].exercise || null, basis: basisOf(movement),
            // A row whose sets a delete's window holds has left the page's totals; its own reps stand in.
            reps: totals?.reps ?? sets.reduce((sum, set) => sum + set.reps, 0), tonnageKg: totals?.tonnageKg ?? null,
            cells: sets.map((set, index) => ({ setId: set.id, weightKg: set.weightKg, reps: set.reps, hasNote: notes.has(set.id),
              same: index > 0 && sameSet(set, sets[index - 1]) })),
            e1rm: estimate.e1rm, best: estimate.best,
          };
        }),
    };
  });
  // A weigh-in has no movement and no routine.
  if (filters.exercise || filters.routine) return workouts;

  // While a next page holds older workouts, a weigh-in below the oldest loaded one would sit above that gap.
  const oldest = workouts.at(-1)?.day ?? null;
  const restDays = [...weighed.values()].filter((entry) => !next || (oldest !== null && entry.day >= oldest))
    .map((entry) => ({ kind: 'weigh-in', ...entry }));
  return [...workouts, ...restDays].sort((a, b) => compareText(b.day, a.day));
}

// Every weigh-in in the Date filter's year or month, newest first, with its change from the weigh-in before it and the days
// between the two.
function weighInDays(weighIns, filters) {
  const month = filters.month ? `-${String(filters.month).padStart(2, '0')}` : '';
  const scope = filters.year ? `${filters.year}${month}` : '';
  const ascending = [...weighIns].sort((a, b) => compareText(a.dateLocal, b.dateLocal));
  return ascending.map((entry, index) => {
    const before = ascending[index - 1];
    return { day: entry.dateLocal, weightKg: entry.weightKg,
      changeKg: before ? roundToQuantum(entry.weightKg - before.weightKg, WeighInRules.kg.quantum) : null,
      sinceDays: before ? LocalDay.parse(before.dateLocal).daysUntil(LocalDay.parse(entry.dateLocal)) : null };
  }).filter((entry) => entry.day.startsWith(scope)).reverse();
}

// A barbell's load is the whole bar and says nothing; a pair of dumbbells reads each, a bodyweight movement what is added.
function basisOf(movement) {
  if (movement?.equipment === 'dumbbell' && movement.loadCount !== 1) return 'each';
  if (movement?.equipment === 'bodyweight') return 'added';
  return null;
}

// Each movement's estimate per workout as its progress reads it, and whether that workout holds the movement's best.
function movementEstimates(progress, catalog, now) {
  const standing = progressSnapshot(progress, now);
  const movements = new Map();
  return {
    of(exerciseId, sessionId) {
      if (!movements.has(exerciseId)) {
        const read = movementRead(standing, exerciseId, catalog.find((entry) => entry.id === exerciseId)?.equipment, now);
        movements.set(exerciseId, { bySession: new Map(read.estimates.map((point) => [point.id.record, point.fact.estimate.e1rm])),
          best: read.best?.id.record ?? null });
      }
      const movement = movements.get(exerciseId);
      const e1rm = movement.bySession.get(sessionId) ?? null;
      return { e1rm, best: e1rm !== null && movement.best === sessionId };
    },
  };
}
