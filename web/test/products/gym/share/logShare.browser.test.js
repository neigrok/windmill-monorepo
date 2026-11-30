import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { test } from 'node:test';
import { gymReadView } from '../../../../src/products/gym/gymRuntime.js';
import { withBrowserErrors } from '../../roadmap/browserFixture.js';
import { confirmed } from '../harness.mjs';
import { browserWith } from '../workoutFixture.mjs';

// The shared log (WL, read-only) in Chromium: the same table over the shared-log door, whose page is the safe history
// projection of a log that holds set notes and weigh-ins. Nothing in it opens, no verb stands in the shell bar, and no
// weigh-in or note reaches the page. `WM_LOG_SHOTS` names a folder for its screenshots.
function sharedPage(now = Date.now()) {
  const at = (daysAgo, hour) => now - daysAgo * 86400000 - (12 - hour) * 3600000;
  const rows = [
    confirmed('session', 'ses_a', { startedAt: at(2, 17), finishedAt: at(2, 18), historyRoutineId: 'rt_upper', displayName: 'Upper A' }),
    confirmed('set', 'set_1', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, note: 'left shoulder', completedAt: at(2, 17) + 60000 }),
    confirmed('set', 'set_2', { sessionId: 'ses_a', exerciseId: 'bench-press', weightKg: 80, reps: 5, note: 'easy', completedAt: at(2, 17) + 120000 }),
    confirmed('set', 'set_3', { sessionId: 'ses_a', exerciseId: 'pull-up', weightKg: 0, reps: 8, rpe: 9, completedAt: at(2, 17) + 180000 }),
    confirmed('session', 'ses_b', { startedAt: at(5, 17), finishedAt: at(5, 18) }),
    confirmed('set', 'set_4', { sessionId: 'ses_b', exerciseId: 'back-squat', weightKg: 100, reps: 5, note: 'knees', completedAt: at(5, 17) + 60000 }),
    confirmed('weighin', '2026-01-02', { kg: 81.6, recordedAt: 1 }),
  ];
  const history = gymReadView({ drawn: rows, stored: rows, firstPullComplete: true }, { now });
  const page = history.history({ projection: 'progress' });
  return { ...page, progress: history.progressIn({}).json, share: { mode: 'snapshot', scope: 'all', createdAt: now - 86400000, expiresAt: now + 29 * 86400000 } };
}

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`Chromium ${width}: the shared log reads as the table and opens nothing — no cell, no menu, no verb, no weigh-in, no note`, async (t) => {
    const { context, tab } = await browserWith(t, { width, height, colorScheme: 'dark' });
    const body = JSON.stringify(sharedPage());
    assert.equal(/left shoulder|easy|knees|weighin|81\.6/.test(body), false, 'the door’s page itself carries no note and no weigh-in');
    await context.route('**/v1/gym/shared-logs/**', (route) => route.fulfill({ status: 200, contentType: 'application/json', body }));
    const page = await tab('#/gym/shared-log/token_shared_0001');
    await withBrowserErrors(page, async () => {
      await page.locator('[data-session="ses_a"]').waitFor();
      const folder = process.env.WM_LOG_SHOTS;
      if (folder) { mkdirSync(folder, { recursive: true }); await page.screenshot({ path: `${folder}/shared-${width}.png` }); }
      assert.equal(await page.locator('[role="grid"]').getAttribute('aria-readonly'), 'true');
      assert.equal(await page.locator('[role="grid"] [role="gridcell"] button, [role="grid"] [role="gridcell"] input').count(), 0, 'no cell opens');
      assert.equal(await page.locator('.gym-menu, .gym-cell.is-ghost').count(), 0, 'no day menu and no added set');
      assert.equal(await page.locator('.gym-cell-note').count(), 0, 'no set carries a note mark');
      assert.equal(await page.locator('.gym-day.is-weigh-in, .gym-weight-row').count(), 0, 'no weigh-in');
      assert.equal(await page.locator('.wm-head-actions, .gym-own-actions').count(), 0, 'no verb in the shell bar');
      assert.deepEqual(await page.locator('[data-session="ses_a"] .gym-move').first().locator('.gym-cell').allTextContents(), ['80 × 5', '80 × 5']);
      assert.equal(/left shoulder|easy|knees|RPE|@9/.test(await page.locator('.gym-read-only-log').innerText()), false);
    });
  });
}
