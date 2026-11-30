import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { test } from 'node:test';
import { withBrowserErrors } from '../roadmap/browserFixture.js';
import { browserWith, stamp, steps } from './workoutFixture.mjs';

// The log as a paper table (WL) in Chromium, over a browser copy an earlier visit seeded: a week of training, two
// weigh-ins, one of them on a rest day. `WM_LOG_SHOTS` names a folder for its screenshots at 1440 and 390.
const DAY = 86400000;

function week(now = Date.now()) {
  const midnight = new Date(now); midnight.setHours(0, 0, 0, 0);
  const at = (daysAgo, hour, minute = 0) => midnight.getTime() - daysAgo * DAY + (hour * 60 + minute) * 60000;
  const dayText = (daysAgo) => { const day = new Date(at(daysAgo, 12)); return `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, '0')}-${String(day.getDate()).padStart(2, '0')}`; };
  const row = (t, id, fields) => ({ t, id, born: stamp, life: ['alive', stamp], f: Object.fromEntries(Object.entries(fields).map(([name, value]) => [name, [value, stamp]])) });
  const rows = [];
  let serial = 0;
  const workout = (id, daysAgo, startHour, routine, movements) => {
    const startedAt = at(daysAgo, startHour, 2);
    let minute = 5;
    const sets = movements.flatMap(([exerciseId, readings]) => readings.map(([weightKg, reps, note = '']) => {
      minute += 3;
      serial += 1;
      return row('set', `set_${id}_${serial}`, { sessionId: id, exerciseId, weightKg, reps, note, completedAt: startedAt + minute * 60000 });
    }));
    rows.push(row('session', id, { startedAt, finishedAt: startedAt + (minute + 10) * 60000, ...(routine ? { displayName: routine, historyRoutineId: 'routineUpperA' } : {}) }), ...sets);
  };
  workout('ses_upper', 2, 17, 'Upper A', [
    ['bench-press', [[80, 5], [80, 5], [80, 5], [80, 5], [80, 4]]],
    ['barbell-row', [[70, 8], [70, 8], [70, 8], [70, 7]]],
    ['overhead-press', [[50, 6], [50, 6], [47.5, 6]]],
    ['pull-up', [[10, 6], [10, 6], [10, 5], [0, 6, 'grip slipped']]],
    ['incline-dumbbell-press', [[26, 10], [26, 10], [26, 9]]],
    ['face-pull', [[20, 15], [20, 15], [20, 15]]],
  ]);
  workout('ses_lower', 4, 17, null, [
    ['back-squat', [[20, 10], [60, 5], [80, 3], [100, 5], [100, 5], [100, 5], [100, 5], [100, 5]]],
    ['romanian-deadlift', [[90, 8], [90, 8], [90, 8]]],
  ]);
  workout('ses_older', 9, 18, 'Upper A', [['bench-press', [[72.5, 8], [72.5, 8], [72.5, 7]]], ['barbell-row', [[65, 8], [65, 8]]]]);
  rows.push(row('weighin', dayText(2), { kg: 81.6, recordedAt: at(2, 7) }), row('weighin', dayText(3), { kg: 81.4, recordedAt: at(3, 7) }),
    row('weighin', dayText(9), { kg: 81.9, recordedAt: at(9, 7) }));
  return rows;
}

async function shot(page, name) {
  const folder = process.env.WM_LOG_SHOTS;
  if (!folder) return;
  mkdirSync(folder, { recursive: true });
  await page.screenshot({ path: `${folder}/${name}.png` });
}

test('Chromium 1440×900: the log is a paper table, a six-movement day whole under the shell bar, weigh-ins woven in', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    const band = page.locator('[data-session="ses_upper"]');
    await band.waitFor();
    await shot(page, 'log-1440');
    const head = await page.locator('.wm-head').boundingBox();
    const tabs = await page.locator('.gym-tabs').boundingBox();
    const box = await band.boundingBox();
    assert.ok(box.y >= head.y + head.height, `the day starts under the shell bar (${box.y} ≥ ${head.y + head.height})`);
    assert.ok(box.y + box.height <= tabs.y, `the six-movement day ends above the tab bar (${box.y + box.height} ≤ ${tabs.y})`);
    assert.equal(await band.locator('.gym-move').count(), 6);
    assert.deepEqual(await band.locator('.gym-move').first().locator('.gym-cell:not(.is-ghost)').allTextContents(), ['80 × 5', '80 × 5', '80 × 5', '80 × 5', '80 × 4']);
    assert.deepEqual(await band.locator('.gym-move').first().locator('.gym-cell.is-ditto').count(), 3);
    assert.equal(await page.locator('.gym-day.is-weigh-in').count(), 1, 'the rest day’s weigh-in is a band of its own');
    assert.deepEqual(await page.locator('.wm-head-actions-wide button').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label') ?? button.textContent)),
      ['Share log', 'Weigh in', 'Add past workout']);
  });
});
