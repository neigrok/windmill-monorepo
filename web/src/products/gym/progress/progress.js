import { compareText } from '../../../platform/domain-kit/core/jcs.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { Instant, LocalDay } from '../../../platform/domain-kit/time.js';
import { Exercise } from '../domain/catalogue.js';
import { GymEstimate, Session, TrainingSet } from '../domain/training.js';
import { EstimatedFact, MovementProgress, MovementSessionFact, PerformedFact, ProgressSession, StatsProgress } from '../domain/trainingReads.js';
import { GymUnits, WeightLadder } from '../domain/units.js';
import { deviceZone } from '../gymRuntime.js';
import { t } from '../i18n/index.js';
import { agoLabel, fmt, setLoadLabel, shortDayLabel } from '../log.js';
import { inDisplayUnit, LB, weightUnit } from '../units.js';
import { decimalText } from '../../../platform/i18n/index.js';

export const SESSION_GAP_DAYS = MovementProgress.gapDays;
export const SCRUB_HOLD_MS = 1500;
export const POINT_PITCH_PT = 24;

// Public log shares carry JSON facts; the signed-in room carries the same typed domain read.
export function progressSnapshot(snapshot, now) {
  if (snapshot instanceof StatsProgress) return snapshot;
  const sessions = (snapshot?.sessions ?? []).flatMap((session) => {
    const movements = session.movements.filter((movement) => movement.workingSetCount > 0).map((movement) => {
      const fact = (value) => ({ id: new Id(value.setId, TrainingSet), weightKg: value.weightKg, reps: value.reps });
      const bodyweight = movement.bodyweightReps ?? [movement.mostReps, movement.heaviest].find((value) => value?.weightKg === 0);
      return new MovementSessionFact(new Id(movement.exerciseId, Exercise), movement.workingSetCount,
        new PerformedFact(fact(movement.heaviest)), new PerformedFact(fact(movement.mostReps ?? movement.heaviest)),
        movement.estimate ? new EstimatedFact(fact(movement.estimate), movement.estimate.e1rm) : null,
        bodyweight ? new PerformedFact(fact(bodyweight)) : null, movement.estimatesComplete !== false && movement.estimate?.e1rm !== null);
    });
    return movements.length ? [new ProgressSession(new Id(session.sessionId, Session), new Instant(session.startedAt), movements)] : [];
  });
  return StatsProgress.fromSessions(sessions, new Instant(snapshot?.asOf ?? now), snapshot?.isComplete ?? true);
}

function movementRead(snapshot, exerciseId, equipment, now) {
  const read = progressSnapshot(snapshot, now).movement(new Id(exerciseId, Exercise));
  const estimatesAllowed = ['barbell', 'dumbbell', 'machine', 'cable', 'kettlebell', 'other'].includes(equipment);
  return new MovementProgress(read.exerciseId, read.sessions.filter((point) => point.startedAt.ms <= now).map((point) =>
    estimatesAllowed ? point : { ...point, fact: new MovementSessionFact(point.fact.exerciseId, point.fact.workingSetCount,
      point.fact.heaviest, point.fact.mostReps, null, point.fact.bodyweightReps) }), read.isComplete);
}

function sessionFact(point) {
  return point ? { ...point.fact.json, mostReps: point.fact.mostReps.json, at: point.startedAt.ms, sessionId: point.id.record } : null;
}

// An estimate's figure as the domain states it (to a tenth, on the ladder's grid) in the display unit; null where it states
// none.
export function estimateFigure(e1rm, unit = weightUnit()) {
  const stated = WeightLadder.round(GymEstimate.stated(unit === LB ? e1rm / GymUnits.kilogramsPerPound : e1rm));
  return Number.isFinite(stated) ? stated : null;
}

// An estimate as a lifter reads it, in the formatting locale's decimals.
export function estimateValue(e1rm, unit = weightUnit()) {
  const figure = estimateFigure(e1rm, unit);
  if (figure === null) return '—';
  return (figure < 0 ? '−' : '') + decimalText(Math.abs(figure));
}

export function progressDateLabel(at, withYear = false) {
  return `${shortDayLabel(at)}${withYear ? ` ${new Date(at).getFullYear()}` : ''}`;
}

export function consistencyLine(snapshot, now = Date.now()) {
  const count = progressSnapshot(snapshot, now).consistency(new Instant(now), deviceZone);
  return count === null ? null : t('gym.progress.consistency', { count });
}

export function movementProgress(snapshot, exerciseId, { window = '12', now = Date.now(), equipment, unit = weightUnit() } = {}) {
  const all = movementRead(snapshot, exerciseId, equipment, now);
  const read = window === 'all' ? all : all.chartWindow(new Instant(now), deviceZone);
  const visible = read.sessions.map(sessionFact);
  const latest = sessionFact(read.latest);
  const best = sessionFact(read.best);
  const heaviest = sessionFact(read.heaviest);
  const bodyweight = read.bodyweightReps;
  const assisted = equipment === 'bodyweight' || (!best && visible.some((row) => row.heaviest.weightKg <= 0));
  const showYears = new Date(visible[0]?.at ?? now).getFullYear() !== new Date(now).getFullYear();
  const dateLabel = (at) => progressDateLabel(at, showYears);
  const standing = all.best;
  const plotted = new MovementProgress(read.exerciseId,
    read.estimates.filter((point) => Number.isFinite(inDisplayUnit(point.fact.estimate.e1rm, unit))), read.isComplete);
  const gaps = new Map(plotted.gaps(deviceZone).map(({ before, after }) => [before.id.record, after.id.record]));
  const points = plotted.estimates.map((point) => ({
    key: point.id.record,
    at: point.startedAt.ms,
    value: inDisplayUnit(point.fact.estimate.e1rm, unit),
    color: standing && point.id.equals(standing.id) ? 'var(--pr-ink)' : 'var(--color-brand)',
    gapAfter: gaps.get(point.id.record) ?? null,
    label: t('gym.progress.pointLabel', {
      estimate: estimateValue(point.fact.estimate.e1rm, unit), unit, date: dateLabel(point.startedAt.ms), set: setLoadLabel(point.fact.estimate, unit),
    }),
  }));
  const count = visible.length;
  const windowLabel = t('gym.progress.window', { window, count: points.length });
  const sparseLine = count ? t('gym.progress.sessionsSince', { count, date: dateLabel(visible[0].at) }) : t('gym.log.sessionCount', { count });
  const start = LocalDay.in(new Instant(now), deviceZone).adding(-84);
  return {
    exerciseId, sessions: visible, points, latest, best, heaviest, windowLabel, sparseLine, assisted, showYears,
    estimateAbsenceKnown: read.isComplete && read.estimatesComplete && points.length === read.estimates.length,
    mostRepsLine: bodyweight ? t('gym.progress.mostReps', { reps: String(bodyweight.fact.bodyweightReps.reps), date: dateLabel(bodyweight.startedAt.ms) }) : null,
    signedLoadLine: heaviest && heaviest.heaviest.weightKg !== 0 ? t('gym.progress.heaviestSigned', {
      direction: heaviest.heaviest.weightKg > 0 ? 'added' : 'assisted', load: fmt(Math.abs(heaviest.heaviest.weightKg), unit), date: dateLabel(heaviest.at),
    }) : null,
    domain: { from: window === 'all' ? all.sessions[0]?.startedAt.ms ?? now : new Date(start.year, start.month - 1, start.day).getTime(), to: now },
    chartReady: plotted.hasChart(deviceZone),
    latestLine: latest ? t('gym.progress.latest', { estimate: estimateValue(latest.estimate.e1rm, unit), ago: agoLabel(latest.at, now) }) : null,
    bestLine: best ? t('gym.progress.best', { estimate: estimateValue(best.estimate.e1rm, unit), date: dateLabel(best.at) }) : null,
    sparseBest: best ? t('gym.progress.sparseBest', { estimate: estimateValue(best.estimate.e1rm, unit), set: setLoadLabel(best.estimate, unit), date: dateLabel(best.at) }) : null,
    heaviestLine: heaviest ? t('gym.progress.heaviest', { set: setLoadLabel(heaviest.heaviest, unit), date: dateLabel(heaviest.at) }) : null,
  };
}

export function progressCards(snapshot, catalog, now = Date.now(), unit = weightUnit()) {
  const progress = progressSnapshot(snapshot, now);
  const ids = new Set(progress.sessions.flatMap((session) => session.movements.map((movement) => movement.exerciseId.record)));
  const movements = new Map(catalog.map((movement) => [movement.id, movement]));
  return [...ids].map((id) => ({ ...movementProgress(progress, id, { now, equipment: movements.get(id)?.equipment, unit }), name: movements.get(id)?.name ?? id }))
    .filter((card) => card.sessions.length > 0)
    .sort((a, b) => Number(b.chartReady) - Number(a.chartReady) || b.sessions.at(-1).at - a.sessions.at(-1).at || Number(a.assisted) - Number(b.assisted) || compareText(a.exerciseId, b.exerciseId));
}

export function joinsSessions(from, to) {
  return from.gapAfter !== to.key;
}

export function sessionGapLabel(from, to, withYear = new Date(from.at).getFullYear() !== new Date(to.at).getFullYear()) {
  return t('gym.progress.gap', { from: progressDateLabel(from.at, withYear), to: progressDateLabel(to.at, withYear) });
}

export function recordProgress(snapshot, exerciseId, equipment) {
  const read = movementRead(snapshot, exerciseId, equipment, Date.now());
  const estimate = (point) => ({ ...point.fact.estimate.json, at: point.startedAt.ms });
  return {
    bestE1rm: read.best ? estimate(read.best) : undefined,
    heaviest: read.heaviest ? { ...read.heaviest.fact.heaviest.json, at: read.heaviest.startedAt.ms } : undefined,
    records: read.records.map(estimate).reverse(),
  };
}

// Best by reps: the heaviest load done for each rep count among the sets given, from `since` on, fewest reps first; a load
// matched again keeps its latest day. `sets` are `{ weightKg, reps, at }`, `at` the workout's start; no load is no record.
export function bestByReps(sets, since = 0) {
  const best = new Map();
  for (const set of sets) {
    if (set.at < since || set.weightKg <= 0) continue;
    const held = best.get(set.reps);
    if (!held || set.weightKg > held.weightKg || (set.weightKg === held.weightKg && set.at > held.at)) best.set(set.reps, set);
  }
  return [...best.values()].sort((a, b) => a.reps - b.reps).map(({ reps, weightKg, at }) => ({ reps, weightKg, at }));
}
