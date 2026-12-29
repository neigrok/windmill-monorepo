import { t } from '../i18n/index.js';
import { FORMAT_LOCALE, capitalized } from '../../../platform/i18n/index.js';
import { weightUnit } from '../units.js';
import { GymVolume, VolumePart } from '../domain/training.js';

// The `only` filter's one value: the log lists weigh-ins and nothing else.
export const BODYWEIGHT_ONLY = 'bodyweight';

// A month's names standing alone, as the formatting locale spells a month with no day: `Nov`, `November 2026`.
const MONTH = new Intl.DateTimeFormat(FORMAT_LOCALE, { month: 'short' });
const MONTH_YEAR = new Intl.DateTimeFormat(FORMAT_LOCALE, { month: 'long', year: 'numeric' });

export function monthShort(month) {
  return capitalized(MONTH.format(new Date(2000, month - 1, 1)));
}

// A month row's heading: `November 2026`, French `Novembre 2026`.
export function monthHeading(year, month) {
  return capitalized(monthLabel(year, month));
}

// A month's name wherever the log says one in full, in a sentence's lower case where the language has one.
export function monthLabel(year, month) {
  return MONTH_YEAR.format(new Date(year, month - 1, 1));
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

// The sets and reps a workout's rows show: under a Movement filter, that movement's alone.
function rowCounts(session, exercise) {
  if (!exercise) return { sets: session.workingSetCount, reps: session.reps };
  const movement = session.movements.find((entry) => entry.exerciseId === exercise);
  return { sets: movement?.sets ?? 0, reps: movement?.reps ?? 0 };
}

// The count over the rows follows the rows: a session a delete window hides leaves it, while the
// store goes on holding it until the window closes.
export function withoutRows(summary, sessions, exercise = '') {
  return sessions.reduce((left, session) => {
    const { sets, reps } = rowCounts(session, exercise);
    return { ...left, sessions: left.sessions - 1, sets: left.sets - sets, reps: left.reps - reps, tonnageKg: null };
  }, summary);
}

// A shared log's server counts each workout whole, so under a Movement filter its rows are added up here once the last page
// is read, and null stands until then.
export function sharedRowTotals({ summary, sessions, next }, exercise = '') {
  if (!exercise) return summary;
  if (next) return null;

  const counts = sessions.map((session) => rowCounts(session, exercise));
  return { sessions: summary.sessions, sets: counts.reduce((sum, count) => sum + count.sets, 0),
    reps: counts.reduce((sum, count) => sum + count.reps, 0) };
}

export function historyTotals(summary, unit = weightUnit()) {
  if (!summary) return null;
  return t('gym.logbook.totals', { sessions: summary.sessions, sets: summary.sets, reps: summary.reps, unit });
}

export function emptyHistoryLine(filters, exercises = [], routines = []) {
  const movement = exercises.find((entry) => entry.id === filters.exercise)?.name;
  const routine = routines.find((entry) => entry.id === filters.routine)?.name;
  const date = filters.year ? (filters.month ? monthLabel(filters.year, filters.month) : String(filters.year)) : null;
  if ((filters.exercise && !movement) || (filters.routine && !routine)) return t('gym.logbook.noMatches');
  return t('gym.logbook.emptyFiltered', {
    byMovement: movement ? 'yes' : 'no', movement: movement ?? '',
    byRoutine: routine ? 'yes' : 'no', routine: routine ?? '',
    byDate: date ? 'yes' : 'no', date: date ?? '',
  });
}

export function workoutTotals(sets, catalog) {
  const counts = new Map(catalog.map((exercise) => [exercise.id, exercise.loadCount ?? 1]));
  return { sets: sets.length, reps: sets.reduce((sum, set) => sum + set.reps, 0),
    tonnageKg: GymVolume.total(sets.map((set) => new VolumePart(set.id, set.weightKg, set.reps, counts.get(set.exerciseId) ?? null))) };
}
