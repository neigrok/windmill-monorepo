import { t } from '../i18n/index.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';

export function logShareRequest(draft, id) {
  const common = { id, mode: draft.mode, scope: draft.scope };
  if (!['snapshot', 'live'].includes(draft.mode)) return { error: t('gym.share.chooseMode') };
  if (draft.scope === 'all') return { value: common };
  if (draft.scope !== 'range') return { error: t('gym.share.chooseHistory') };
  if (!/^\d{4}-\d{2}-\d{2}$/.test(draft.from) || !/^\d{4}-\d{2}-\d{2}$/.test(draft.until)) {
    return { error: t('gym.share.chooseDates') };
  }
  const from = new Date(`${draft.from}T00:00:00`);
  const until = new Date(`${draft.until}T00:00:00`);
  const dateOf = (date) => `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
  if (!Number.isFinite(from.getTime()) || !Number.isFinite(until.getTime()) || dateOf(from) !== draft.from || dateOf(until) !== draft.until || from > until) {
    return { error: t('gym.share.endBeforeStart') };
  }
  until.setDate(until.getDate() + 1);
  return { value: { ...common, from: from.getTime(), until: until.getTime() } };
}

export function shareHistoryScope(share, filters = {}) {
  const from = [share.from, filters.from].filter(Number.isFinite);
  const until = [share.until, filters.until].filter(Number.isFinite);
  return { ...filters, ...(from.length ? { from: Math.max(...from) } : {}), ...(until.length ? { until: Math.min(...until) } : {}) };
}

export function logShareDescription(share) {
  if (share.scope !== 'range') return t('gym.share.describeAll', { mode: share.mode });
  return t('gym.share.describeRange', { mode: share.mode, from: shareDateLabel(share.from), until: shareDateLabel(share.until - 1) });
}

const SHARE_DATE = new Intl.DateTimeFormat(FORMAT_LOCALE, { day: 'numeric', month: 'short', year: 'numeric' });

export function shareDateLabel(at) {
  return SHARE_DATE.format(at);
}

export function publicLogHref(token, filters = {}) {
  const query = new URLSearchParams();
  if (filters.year) query.set('year', String(filters.year));
  if (filters.year && filters.month) query.set('month', String(filters.month).padStart(2, '0'));
  if (filters.exercise) query.set('exercise', filters.exercise);
  if (filters.routine) query.set('routine', filters.routine);
  if (filters.density === 'compact') query.set('density', 'compact');
  if (filters.selected) query.set('session', filters.selected);
  return `#/gym/shared-log/${encodeURIComponent(token)}${query.size ? `?${query}` : ''}`;
}
