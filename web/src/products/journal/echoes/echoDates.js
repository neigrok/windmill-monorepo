// The day stamps the journal draws, from ISO days only — the server sends nothing else. A distance is a
// bare span, always measured from the trigger page's day, never from today.

import { t } from '../i18n/index.js';
import { APP_LOCALE, FORMAT_LOCALE, dateParts } from '../../../platform/i18n/index.js';

// The stamps' names in capitals, as a date spells them in the formatting locale, and a month standing alone.
const caps = (text) => text.toLocaleUpperCase(APP_LOCALE);
const STAMP = { weekday: 'short', day: '2-digit', month: 'short' };
const MONTH = new Intl.DateTimeFormat(FORMAT_LOCALE, { month: 'short' });

export function shortMonth(month) {
  return caps(MONTH.format(new Date(2000, month - 1, 1)));
}

function named(year, month, day) {
  const spelled = dateParts(new Date(year, month - 1, day), STAMP);
  return { weekday: caps(spelled.weekday), day: spelled.day, month: caps(spelled.month) };
}

function parts(iso) {
  const [year, month, day] = iso.split('-').map(Number);
  return { year, month, day };
}

// FRI 29 AUG — the canvas day row, the margin's stamp naming the page the panel describes, and a search
// hit's date. They are the same glyph run on purpose: the reader matches the panel to the canvas by
// shape before reading either, so this format has one grammar. Today is not special here —
// the stamp is a COPY of the row it points at, never `TONIGHT`, which is a destination and not a mirror.
export function stampWeekday(iso) {
  const { year, month, day } = parts(iso);
  const spelled = named(year, month, day);
  return t('journal.date.stampWeekday', { weekday: spelled.weekday, day: spelled.day, month: spelled.month });
}

// "14 MAR" / "2026" — the two lines of the ink's margin column.
export function stampStacked(iso) {
  const { year, month, day } = parts(iso);
  const spelled = named(year, month, day);
  return { head: t('journal.date.stampDay', { day: spelled.day, month: spelled.month }), year: String(year) };
}

// 02 NOV 25 — the run of other dates, where the column is narrow.
export function stampCompact(iso) {
  const { year, month, day } = parts(iso);
  const spelled = named(year, month, day);
  return t('journal.date.stampCompact', { day: spelled.day, month: spelled.month, year: String(year).slice(-2) });
}

// 14 MAR 2026 — a trail chip.
export function stampPlain(iso) {
  const { year, month, day } = parts(iso);
  const spelled = named(year, month, day);
  return t('journal.date.stampPlain', { day: spelled.day, month: spelled.month, year });
}

// Months between two days, older first, to the nearest month. Rounding is on the calendar, not on an
// average month, and runs from zero, so a 30-day reach is one month rather than none.
export function monthsApart(olderIso, newerIso) {
  const older = parts(olderIso);
  const newer = parts(newerIso);
  const whole = (newer.year - older.year) * 12 + (newer.month - older.month) - (newer.day < older.day ? 1 : 0);
  if (whole < 0) return 0;
  const anchor = Date.UTC(older.year, older.month - 1 + whole, older.day);
  const nextAnchor = Date.UTC(older.year, older.month - 1 + whole + 1, older.day);
  const leftover = Date.UTC(newer.year, newer.month - 1, newer.day) - anchor;
  return whole + (leftover * 2 >= nextAnchor - anchor ? 1 : 0);
}

function weeksApart(olderIso, newerIso) {
  const older = parts(olderIso);
  const newer = parts(newerIso);
  const days = Math.round((Date.UTC(newer.year, newer.month - 1, newer.day)
    - Date.UTC(older.year, older.month - 1, older.day)) / 86400000);
  return Math.max(1, Math.round(days / 7));
}

// The third line of the ink's margin column: 5 MO, then 1 Y 2 once a year is in it. Nine characters max.
export function distanceStamp(matchDay, triggerDay) {
  const months = monthsApart(matchDay, triggerDay);
  if (!months) return t('journal.date.weeks', { weeks: weeksApart(matchDay, triggerDay) });
  if (months < 12) return t('journal.date.months', { months });
  const years = Math.floor(months / 12);
  const rest = months % 12;
  if (!rest) return t('journal.date.years', { years });
  return t('journal.date.yearsMonths', { years, months: rest });
}

// The connector between two chips in the trail; months however far the walk reaches.
export function distanceTrail(matchDay, triggerDay) {
  const months = monthsApart(matchDay, triggerDay);
  if (!months) return t('journal.date.weeks', { weeks: weeksApart(matchDay, triggerDay) });
  return t('journal.date.months', { months });
}

