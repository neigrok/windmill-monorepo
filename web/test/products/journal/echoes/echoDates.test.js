import test from 'node:test';
import assert from 'node:assert/strict';

import {
  distanceStamp,
  distanceTrail,
  monthsApart,
  stampBeside,
  stampDay,
  stampPlain,
} from '../../../../src/products/journal/echoes/echoDates.js';

test('a passage is stamped by its day, a run of others by the year only where it is not the page’s, a trail chip whole', () => {
  assert.equal(stampDay('2026-03-14'), '14 MAR');
  assert.equal(stampBeside('2026-03-14', '2026-08-04'), '14 MAR');
  assert.equal(stampBeside('2025-11-02', '2026-08-04'), '02 NOV 25');
  assert.equal(stampPlain('2026-03-14'), '14 MAR 2026');
});

test('monthsApart — the design reads 14 March → 4 August as five months, not four', () => {
  assert.equal(monthsApart('2026-03-14', '2026-08-04'), 5);
  assert.equal(monthsApart('2026-03-14', '2026-07-20'), 4);   // most of a fifth, and not yet five
});

test('monthsApart — a sub-calendar-month reach rounds, and is never zero on the far side', () => {
  assert.equal(monthsApart('2026-07-05', '2026-07-20'), 0);   // 15 days, under the midpoint
  assert.equal(monthsApart('2026-07-05', '2026-07-21'), 1);   // 16 days, over it
  assert.equal(monthsApart('2026-07-05', '2026-08-04'), 1);   // 30 days — a month, not zero months
});

test('monthsApart — whole years, and a backwards pair the CHECK makes unrepresentable', () => {
  assert.equal(monthsApart('2025-03-05', '2026-03-05'), 12);
  assert.equal(monthsApart('2024-01-01', '2026-03-01'), 26);
  assert.equal(monthsApart('2026-08-04', '2026-07-05'), 0);
  assert.equal(monthsApart('2026-07-05', '2026-07-05'), 0);
});

test('distanceStamp — nine characters: weeks below half a month, then months, then a lettered year', () => {
  assert.equal(distanceStamp('2026-07-05', '2026-07-12'), '1 WK');
  assert.equal(distanceStamp('2026-07-05', '2026-07-20'), '2 WK');
  assert.equal(distanceStamp('2026-07-05', '2026-08-04'), '1 MO');
  assert.equal(distanceStamp('2026-03-14', '2026-08-04'), '5 MO');
  assert.equal(distanceStamp('2025-01-05', '2026-03-05'), '1 Y 2');
  assert.equal(distanceStamp('2024-03-05', '2026-03-05'), '2 Y');
});

test('distanceTrail — one hop stays in one unit however far it reaches', () => {
  assert.equal(distanceTrail('2026-07-05', '2026-07-20'), '2 WK');
  assert.equal(distanceTrail('2026-03-14', '2026-08-04'), '5 MO');
  assert.equal(distanceTrail('2025-01-05', '2026-03-05'), '14 MO');
  assert.equal(distanceTrail('2024-03-05', '2026-03-05'), '24 MO');
});
