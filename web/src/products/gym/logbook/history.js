import { t } from '../i18n/index.js';
import { fmt } from '../log.js';
import { weightUnit } from '../units.js';
import { GymVolume, VolumePart } from '../domain/training.js';

// The `only` filter's one value: the log lists weigh-ins and nothing else.
export const BODYWEIGHT_ONLY = 'bodyweight';

export const MONTHS_SHORT = [
  t('gym.log.months.jan'), t('gym.log.months.feb'), t('gym.log.months.mar'), t('gym.log.months.apr'),
  t('gym.log.months.may'), t('gym.log.months.jun'), t('gym.log.months.jul'), t('gym.log.months.aug'),
  t('gym.log.months.sep'), t('gym.log.months.oct'), t('gym.log.months.nov'), t('gym.log.months.dec'),
];
const MONTH_WORDS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec'];

// `November 2026`: a month row's words, and a month's name wherever the log says one in full.
export function monthLabel(year, month) {
  return t('gym.logbook.monthYear', { month: MONTH_WORDS[month - 1], year: String(year) });
}

// `only=bodyweight` lists weigh-ins alone, so it reads no movement or routine.
export function historyQuery(hash) {
  const query = new URLSearchParams((hash ?? '').split('?')[1] ?? '');
  const year = /^\d{4}$/.test(query.get('year') ?? '') ? Number(query.get('year')) : null;
  const month = /^(0[1-9]|1[0-2])$/.test(query.get('month') ?? '') && year ? Number(query.get('month')) : null;
  const only = query.get('only') === BODYWEIGHT_ONLY ? BODYWEIGHT_ONLY : '';
  const exercise = only ? '' : query.get('exercise') || '';
  const routine = only ? '' : query.get('routine') || '';
  return { year, month, exercise, routine, only, density: query.get('density') === 'compact' ? 'compact' : 'comfortable', selected: query.get('session') || null };
}

// Bodyweight and a movement or routine exclude each other: setting one clears the other.
export function historyHref(filters, changes = {}) {
  const exclusive = changes.only ? { exercise: '', routine: '' } : changes.exercise || changes.routine ? { only: '' } : {};
  const value = { ...filters, ...changes, ...exclusive };
  const query = new URLSearchParams();
  if (value.year) query.set('year', String(value.year));
  if (value.year && value.month) query.set('month', String(value.month).padStart(2, '0'));
  if (value.exercise) query.set('exercise', value.exercise);
  if (value.routine) query.set('routine', value.routine);
  if (value.only === BODYWEIGHT_ONLY && !value.exercise && !value.routine) query.set('only', BODYWEIGHT_ONLY);
  if (value.density === 'compact') query.set('density', 'compact');
  if (value.selected) query.set('session', value.selected);
  return `#/gym/log${query.size ? `?${query}` : ''}`;
}

export function historyScope(filters) {
  return {
    ...(filters.year ? { from: new Date(filters.year, filters.month ? filters.month - 1 : 0, 1).getTime(), until: new Date(filters.month ? filters.year : filters.year + 1, filters.month ?? 0, 1).getTime() } : {}),
    ...(filters.exercise ? { exercise: filters.exercise } : {}),
    ...(filters.routine ? { routine: filters.routine } : {}),
  };
}

// The count over the rows follows the rows: a session a delete window hides leaves it, while the
// store goes on holding it until the window closes.
export function withoutRows(summary, sessions) {
  return sessions.reduce((left, session) => ({ ...left, sessions: left.sessions - 1, sets: left.sets - session.workingSetCount,
    reps: left.reps - session.reps, tonnageKg: null }), summary);
}

export function historyTotals(summary, unit = weightUnit()) {
  if (!summary) return null;
  return t('gym.logbook.totals', { sessions: summary.sessions, sets: summary.sets, reps: summary.reps, unit });
}

export function emptyHistoryLine(filters, exercises = [], routines = []) {
  const movement = exercises.find((entry) => entry.id === filters.exercise)?.name;
  const routine = routines.find((entry) => entry.id === filters.routine)?.name;
  const date = filters.year ? (filters.month ? new Date(filters.year, filters.month - 1, 1).toLocaleDateString('en', { month: 'long', year: 'numeric' }) : String(filters.year)) : null;
  if ((filters.exercise && !movement) || (filters.routine && !routine)) return t('gym.logbook.noMatches');
  return t('gym.logbook.emptyFiltered', {
    byMovement: movement ? 'yes' : 'no', movement: movement ?? '',
    byRoutine: routine ? 'yes' : 'no', routine: routine ?? '',
    byDate: date ? 'yes' : 'no', date: date ?? '',
  });
}

export function yearsOf(sessions, byMonth = false) {
  const years = new Map();
  for (const session of sessions) {
    const date = new Date(session.startedAt);
    const year = byMonth ? date.toLocaleDateString('en', { month: 'long', year: 'numeric' }) : date.getFullYear();
    if (!years.has(year)) years.set(year, []);
    years.get(year).push(session);
  }
  return [...years].map(([year, rows]) => ({ year, sessions: rows }));
}

export function collapsedScheme(sets) {
  if (sets.length < 2) return null;
  const first = sets[0];
  if (!sets.every((set) => set.weightKg === first.weightKg && set.reps === first.reps && set.rpe === first.rpe && !set.note)) return null;
  if (first.weightKg === 0) return t('gym.logbook.schemeBodyweight', { sets: sets.length, reps: first.reps });
  return t('gym.logbook.scheme', { sets: sets.length, reps: first.reps, load: fmt(first.weightKg) });
}

export function workoutTotals(sets, catalog) {
  const counts = new Map(catalog.map((exercise) => [exercise.id, exercise.loadCount ?? 1]));
  return { sets: sets.length, reps: sets.reduce((sum, set) => sum + set.reps, 0),
    tonnageKg: GymVolume.total(sets.map((set) => new VolumePart(set.id, set.weightKg, set.reps, counts.get(set.exerciseId) ?? null))) };
}
