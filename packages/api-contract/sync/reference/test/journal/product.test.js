// What stands on a page, written by hand beside the generated vectors.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { isCalendarDay } from '../../journal/product.js';

const load = (file) => JSON.parse(readFileSync(new URL(`../../../../journal/sync/corpus/${file}`, import.meta.url), 'utf8'));
const DAY = '2026-10-01';

test('a day is one the Gregorian calendar has', () => {
  const pad = (number, digits) => String(number).padStart(digits, '0');
  const days = [1, 1900, 2000, 2024, 2026].flatMap((year) => Array.from({ length: 13 * 32 }, (_, k) => [year, k >> 5, k % 32]));

  for (const [year, month, date] of days) {
    const day = `${pad(year, 4)}-${pad(month, 2)}-${pad(date, 2)}`;
    const parsed = new Date(`${day}T00:00:00Z`);
    const exists = !Number.isNaN(parsed.getTime()) && parsed.toISOString().startsWith(day);
    assert.equal(isCalendarDay(day), exists, day);
  }
  assert.equal(isCalendarDay('0000-01-01'), false);
});

test('two edits both stay, and a delete leaves only the words it never saw', () => {
  const standing = load('admit.json').map(({ name, expect }) => {
    const page = expect.state.rows?.['acct:A/journal']?.find((row) => row.id === DAY);
    const older = (expect.state.revisions?.['acct:A/journal'] ?? []).filter((revision) => revision.id === DAY).map((revision) => revision.text);
    return [name, expect.result.code ?? expect.result.s, page?.x?.body.text, page?.f?.mood?.[0], older];
  });

  assert.deepEqual(standing.slice(5, 13), [
    ['an edit over the page as it stands keeps the page it replaces', 'ok', 'Had tea. Read a book.', 6, ['Had tea.', 'Had tea. Read.']],
    ['two edits of one day made apart both stay', 'ok', 'Walked home. Had tea. Read.', 6, ['Had tea.', 'Had tea. Read.']],
    ['a delete forgets the day\'s older versions and no other day\'s', 'ok', '', null, []],
    ['a delete made without seeing the last edit leaves that edit\'s words alone', 'ok', 'Read.', null, []],
    ['an edit made without seeing the delete names a version that is gone', 'base-unknown', '', null, []],
    ['sent again over its text, that edit leaves its own words alone', 'ok', 'Read.', null, ['']],
    ['a page signed-out work joins has the account\'s words first, and its answers where that work gave none', 'ok', 'Had tea. Read.\n\nWalked home.', 6, ['Had tea.', 'Had tea. Read.']],
    ['signed-out words that hold the account\'s page say it once', 'ok', 'Walked home. Had tea.', 6, ['Had tea.', 'Had tea.']],
  ]);
});

test('a device ends with the page its account holds', () => {
  const shown = load('client.json').map(({ expect }) => {
    const { records } = expect.returns.at(-1);
    const page = records.find((record) => record.id === DAY);
    return [page.x.body, page.f?.mood?.[0], page.f?.energy?.[0]];
  });

  assert.deepEqual(shown, [
    ['Walked home. Read.', undefined, 8],
    ['Had tea.\n\nWalked home. Read.', 6, 8],
    ['Had tea. Walked home.\n\nRead.', 6, 3],
    ['Walked home. Had tea. Read a book.', 6, 3],
    ['Walked home.', null, null],
    ['Read.', null, null],
  ]);
});

test('the budget keeps ten of a day, then 500, 8 MiB and 90 days of the account', () => {
  const kept = load('revisions.json').map(({ input, expect }) => [input.revisions.length, expect.kept.length]);

  assert.deepEqual(kept, [[12, 10], [12, 12], [502, 500], [65, 64], [2, 1], [502, 502]]);
});
