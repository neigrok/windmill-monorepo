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
    confirmed('set', 'set_3', { sessionId: 'ses_a', exerciseId: 'pull-up', weightKg: 0, reps: 8, completedAt: at(2, 17) + 180000 }),
    confirmed('session', 'ses_b', { startedAt: at(5, 17), finishedAt: at(5, 17) + 60000 }),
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
      assert.equal(await page.locator('.gym-menu').count(), 0, 'no menu, so no set is added');
      assert.equal(await page.locator('.gym-cell-note').count(), 0, 'no set carries a note mark');
      assert.equal(await page.locator('[data-session="ses_b"] .gym-fact[title]').count(), 0, 'a workout that closed on its own is not marked for a stranger');
      assert.equal(await page.locator('.gym-day.is-weigh-in, .gym-weight-row').count(), 0, 'no weigh-in');
      assert.equal(await page.locator('.wm-head-actions').count(), 0, 'no verb in the shell bar');
      assert.deepEqual(await page.locator('.gym-log-columns [role="columnheader"]').allTextContents(),
        width > 760 ? ['Date', 'Routine', 'Movement', '1', '2', '3', '4', '5'] : ['1', '2', '3', '4', '5'], 'no estimate column');
      assert.equal(await page.locator('.gym-log-foot').count(), 0, 'a log that holds every page simply ends');
      assert.deepEqual(await page.locator('[data-session="ses_a"] .gym-move').first().locator('.gym-cell').allTextContents(), ['80 × 5', '80 × 5']);
      assert.equal(/left shoulder|easy|knees/.test(await page.locator('.gym-read-only-log').innerText()), false);
    });
  });
}

test('Chromium: a shared log that answers 500 or does not answer is reported under one name, and an expired link is not', async (t) => {
  const { context, tab } = await browserWith(t, { width: 1440, height: 900, colorScheme: 'dark' });
  let answer = 'error';
  await context.route('**/v1/gym/shared-logs/**', (route) => (answer === 'error' ? route.fulfill({ status: 500, contentType: 'application/json', body: '{}' })
    : answer === 'gone' ? route.fulfill({ status: 404, contentType: 'application/json', body: '{}' }) : route.abort()));
  const page = await tab('#/gym/shared-log/token_shared_0002');
  // The browser logs the failed loads to the console itself, so this page is read for its reports, not its console.
  {
    await page.locator('.gym-share-unavailable').waitFor();
    assert.deepEqual([...new Set(await page.evaluate(() => window.issues ?? []))], ['gym-shared-log']);
    answer = 'silent';
    await page.evaluate(() => { window.issues = []; });
    await page.getByRole('button', { name: 'Retry', exact: true }).click();
    await page.waitForFunction(() => (window.issues ?? []).length > 0);
    assert.deepEqual([...new Set(await page.evaluate(() => window.issues))], ['gym-shared-log'], 'no answer at all is reported too');
    answer = 'gone';
    await page.evaluate(() => { window.issues = []; });
    await page.getByRole('button', { name: 'Retry', exact: true }).click();
    await page.waitForTimeout(500);
    assert.deepEqual(await page.evaluate(() => window.issues ?? []), [], 'an expired or revoked link is no fault of ours');
  }
});

// Share log's own page, from setup to a link and its revoke, over a browser copy of three workouts; the server's links
// are the test's to answer. Its classes are its own: ShareWorkout's panel styles .gym-share-terms and .gym-share-revoke.
function threeWorkouts(now = Date.now()) {
  const midnight = new Date(now); midnight.setHours(0, 0, 0, 0);
  return [2, 9, 16].flatMap((daysAgo, index) => {
    const startedAt = midnight.getTime() - daysAgo * 86400000 + 17 * 3600000;
    return [confirmed('session', `ses_${index}`, { startedAt, finishedAt: startedAt + 3600000, displayName: 'Upper A', historyRoutineId: 'routineUpperA' }),
      confirmed('set', `set_${index}`, { sessionId: `ses_${index}`, exerciseId: 'bench-press', weightKg: 80, reps: 5, note: '', completedAt: startedAt + 300000 })];
  });
}

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`Chromium ${width}: Share log’s terms and its link page keep their own type, Revoke link in quiet alarm ink and the one commit a button of its own size`, async (t) => {
    const { context, tab } = await browserWith(t, { width, height, rows: threeWorkouts(), colorScheme: 'dark' });
    const now = Date.now();
    const share = { id: 'lsh_0001', token: 'tok_0001', url: 'https://example.test/gym#/gym/shared-log/tok_0001', scope: 'all', mode: 'snapshot', createdAt: now, expiresAt: now + 30 * 86400000 };
    await context.route('**/v1/gym/**', (route) => {
      const request = route.request();
      const path = new URL(request.url()).pathname;
      if (path === '/v1/gym/log-shares' && request.method() === 'GET') return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ shares: [] }) });
      if (path === '/v1/gym/log-shares' && request.method() === 'POST') return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(share) });
      if (path.startsWith('/v1/gym/log-shares/') && request.method() === 'DELETE') return route.fulfill({ status: 200, contentType: 'application/json', body: '{}' });
      if (path.startsWith('/v1/gym/shared-logs/')) {
        return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ sessions: [], summary: { sessions: 3, sets: 3, reps: 15, tonnageKg: 1200 }, months: [], exercises: [], routines: [], next: null }) });
      }
      return route.fallback();
    });
    const page = await tab('#/gym/share-log');
    await withBrowserErrors(page, async () => {
      const terms = page.locator('.gym-log-share-terms');
      await terms.waitFor();
      assert.deepEqual(await terms.evaluate((block) => [getComputedStyle(block).marginTop, getComputedStyle(block).rowGap, getComputedStyle(block.firstElementChild).fontSize]),
        ['0px', '2px', '13px'], 'the terms as the frame spaces them, two Small lines 2px apart');
      await page.getByRole('button', { name: 'Preview', exact: true }).click();
      await page.waitForFunction(() => !document.querySelector('.gym-share-preview-actions button')?.disabled, undefined, { timeout: 20000 });
      await page.getByRole('button', { name: 'Create link', exact: true }).click();
      await page.locator('.gym-share-link-card').waitFor();
      const folder = process.env.WM_LOG_SHOTS;
      if (folder) { mkdirSync(folder, { recursive: true }); await page.screenshot({ path: `${folder}/share-link-${width}.png` }); }
      const revoke = page.getByRole('button', { name: 'Revoke link', exact: true });
      const alarm = await page.evaluate(() => {
        const probe = document.createElement('span');
        probe.style.color = 'var(--alarm-ink)';
        document.querySelector('.gym-log-share').append(probe);
        const color = getComputedStyle(probe).color;
        probe.remove();
        return color;
      });
      assert.deepEqual(await revoke.evaluate((button) => { const style = getComputedStyle(button); return [button.className, style.fontSize, style.fontWeight, style.color, style.borderTopStyle]; }),
        ['gym-log-share-revoke', '14px', '400', alarm, 'none'], 'Revoke link: 14 at 400 in alarm ink, no border');
      const copy = page.getByRole('button', { name: 'Copy link', exact: true });
      const [box, column] = [await copy.boundingBox(), await page.locator('.gym-log-share').boundingBox()];
      assert.ok(box.width < 200 && box.width < column.width / 2, `Copy link is a button of its own size (${box.width} in ${column.width})`);
      if (width < 760) {
        assert.ok(Math.round(width - (box.x + box.width)) === 16, `pinned in the right thumb’s reach (${JSON.stringify(box)})`);
      }
      await revoke.click();
      const fresh = page.getByRole('button', { name: 'New link', exact: true });
      await fresh.waitFor();
      assert.ok((await fresh.boundingBox()).width < 200, 'New link too');
    });
  });
}
