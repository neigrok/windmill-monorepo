import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { test } from 'node:test';
import { withBrowserErrors } from '../roadmap/browserFixture.js';
import { browserWith, stamp, steps } from './workoutFixture.mjs';

// The log as a paper table (WL) in Chromium, over a browser copy an earlier visit seeded: a week of training, two
// weigh-ins, one of them on a rest day. `WM_LOG_SHOTS` names a folder for its screenshots at 1440 and 390.
const DAY = 86400000;

// `older` adds that many workouts before the week, a log long enough to scroll its days out of view.
function week(now = Date.now(), { older = 0 } = {}) {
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
  for (let index = 0; index < older; index += 1) workout(`ses_before_${index}`, 11 + index, 18, 'Upper A', [['bench-press', [[70, 8], [70, 8]]], ['barbell-row', [[60, 8]]]]);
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

// A set is added from its movement's row menu, and removed from the open cell's details.
async function addASet(row, movement) {
  await row.hover();
  await row.locator('.gym-menu-open').click();
  await row.getByRole('menuitem', { name: `Add a set to ${movement}`, exact: true }).click();
}
async function removeASet(page, cell, ordinal, movement) {
  await cell.locator('button').first().click();
  await page.getByRole('button', { name: `Details of set ${ordinal}, ${movement}`, exact: true }).click();
  await page.locator('.gym-set-details').getByRole('button', { name: 'Remove set', exact: true }).click();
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
    assert.deepEqual(await band.locator('.gym-move-name').evaluateAll((names) => names.map((name) => [name.querySelector('a').textContent, name.querySelector('small')?.textContent ?? null])), [
      ['Bench Press', null], ['Barbell Row', null], ['Overhead Press', null], ['Pull Up', 'added'], ['Incline Dumbbell Press', null], ['Face Pull', null],
    ], 'a bodyweight movement says added, and nothing else says a basis');
    assert.deepEqual(await band.locator('.gym-move').first().locator('.gym-cell').allTextContents(), ['80 × 5', '80 × 5', '80 × 5', '80 × 5', '80 × 4']);
    assert.deepEqual(await band.locator('.gym-move').first().locator('.gym-cell.is-ditto').count(), 3);
    assert.equal(await page.locator('.gym-day.is-weigh-in').count(), 1, 'the rest day’s weigh-in is a band of its own');
    assert.deepEqual(await page.locator('.wm-head-actions-wide button').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label') ?? button.textContent)),
      ['Share log', 'Weigh in', 'Add past workout']);
    assert.equal(await page.locator('.gym-log-foot').count(), 0, 'a log that holds every page simply ends');
  });
});

test('Chromium 1440: a cell edits in place, Escape cancels, a refused load stays open, a set is added after its movement and removed with Undo', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    const bench = page.locator('[data-session="ses_upper"] .gym-move').first();
    await bench.waitFor();
    await bench.locator('.gym-cell').first().locator('button').first().click();
    await page.getByLabel('Bench Press set 1 load in kg total', { exact: true }).fill('82.5');
    await shot(page, 'edit-1440');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => document.querySelector('[data-session="ses_upper"] .gym-move .gym-cell')?.textContent === '82.5 × 5');
    assert.deepEqual(await steps(page, 'gym_log_cell'), [{ action: 'commit', outcome: 'ok' }]);

    await bench.locator('.gym-cell').nth(1).locator('button').first().click();
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.gym-cell.is-open').count(), 0);
    await bench.locator('.gym-cell').nth(1).locator('button').first().click();
    await page.getByLabel('Bench Press set 2 load in kg total', { exact: true }).fill('lots');
    await page.keyboard.press('Enter');
    await page.getByRole('alert').waitFor();
    assert.equal(await page.locator('.gym-cell.is-open.is-refused').count(), 1, 'a refused load stays open and says why');
    await page.keyboard.press('Escape');
    assert.deepEqual(await steps(page, 'gym_log_cell'), [{ action: 'commit', outcome: 'ok' }, { action: 'cancel' }, { action: 'commit', outcome: 'refused', code: 'domain' },
      { action: 'cancel' }]);

    const row = page.locator('[data-session="ses_upper"] .gym-move').nth(1);
    await row.hover();
    assert.equal(await row.locator('.gym-cell').count(), 4, 'the row draws its sets and no add-cell');
    await addASet(row, 'Barbell Row');
    await page.getByLabel('Barbell Row set 5 reps', { exact: true }).waitFor();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('.gym-cell.is-open')
      && [...document.querySelectorAll('[data-session="ses_upper"] .gym-move')][1]?.querySelectorAll('.gym-cell').length === 5);
    assert.deepEqual(await row.locator('.gym-cell').allTextContents(), ['70 × 8', '70 × 8', '70 × 8', '70 × 7', '70 × 7']);
    assert.deepEqual(await steps(page, 'gym_log_set'), [{ action: 'add', outcome: 'ok' }]);

    const cell = row.locator('.gym-cell').nth(3);
    await cell.hover();
    assert.deepEqual(await cell.locator('button').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label'))),
      ['Set 4 of Barbell Row: 70 × 7'], 'a hovered cell offers its set and nothing to remove it with');
    await removeASet(page, cell, 4, 'Barbell Row');
    await page.getByRole('button', { name: 'Undo', exact: true }).waitFor();
    await page.waitForFunction(() => [...document.querySelectorAll('[data-session="ses_upper"] .gym-move')][1]?.querySelector('.gym-cell.is-held'));
    await page.waitForFunction(() => (window.events ?? []).filter((event) => event.name === 'gym_log_set').length === 2);
    assert.deepEqual(await steps(page, 'gym_log_set'), [{ action: 'add', outcome: 'ok' }, { action: 'remove', outcome: 'ok' }]);
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await page.waitForFunction(() => ![...document.querySelectorAll('[data-session="ses_upper"] .gym-move')][1]?.querySelector('.gym-cell.is-held'));
  });
});

test('Chromium 1440: the Movement head searches and folds each day into a row, Bodyweight lists the weigh-ins, and no name leaves the page', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_upper"]').waitFor();
    await page.getByRole('button', { name: 'Movement', exact: true }).click();
    await page.getByRole('searchbox', { name: 'Search movements' }).fill('bench');
    assert.deepEqual(await page.getByRole('option').allTextContents(), ['Bodyweight3', 'Bench Press2']);
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => window.location.hash === '#/gym/log?exercise=bench-press');
    await page.locator('.gym-best-by-reps').waitFor();
    await shot(page, 'movement-1440');
    assert.deepEqual(await page.locator('.gym-day.is-folded .gym-col-date').allTextContents(), [
      await page.evaluate(() => document.querySelector('[data-session="ses_upper"] .gym-col-date').textContent),
      await page.evaluate(() => document.querySelector('[data-session="ses_older"] .gym-col-date').textContent)]);
    assert.equal(await page.locator('.gym-day.is-weigh-in').count(), 0, 'a weigh-in has no movement');

    await page.getByRole('button', { name: 'Movement: Bench Press', exact: true }).click();
    await page.getByRole('option', { name: /Bodyweight/ }).click();
    await page.waitForFunction(() => window.location.hash === '#/gym/log?only=bodyweight');
    await page.locator('.gym-weight-chart').waitFor();
    await shot(page, 'bodyweight-1440');
    assert.deepEqual(await page.locator('.gym-weight-row .is-weight').allTextContents(), ['81.6', '81.4', '81.9']);
    assert.deepEqual(await page.locator('.gym-weight-row .is-change').allTextContents(), ['+0.2', '−0.5', '']);
    await page.getByRole('button', { name: 'Clear all', exact: true }).click();
    await page.waitForFunction(() => window.location.hash === '#/gym/log');
    assert.deepEqual(await steps(page, 'gym_log_filter'), [{ filter: 'movement', action: 'apply' }, { filter: 'movement', action: 'clear' },
      { filter: 'bodyweight', action: 'apply' }, { filter: 'bodyweight', action: 'clear' }], 'choosing Bodyweight drops the movement, and says so');

    assert.equal(await page.evaluate(async () => {
      const { logStep } = await import('/src/products/gym/gymRuntime.js');
      logStep('gym_log_filter', { filter: 'Bench Press', action: 'apply' });
      logStep('gym_log_cell', { action: 'commit', outcome: 'ok', movement: 'Bench Press' });
      logStep('gym_log_set', { action: 'add', outcome: 'ok', weightKg: 80 });
      return JSON.stringify(window.events ?? []);
    }).then((sent) => /bench|Bench|80|grip|Upper/.test(sent)), false, 'no movement, routine, load or note leaves in an event');
  });
});

test('Chromium 390: filters are chips, the shell bar keeps one ⋯, a tapped set opens Fix set, and Bodyweight is one line per weigh-in', async (t) => {
  const { tab } = await browserWith(t, { width: 390, height: 844, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_upper"]').waitFor();
    await shot(page, 'log-390');
    assert.deepEqual(await page.locator('.gym-log-chips .gym-filter-open').allTextContents(), ['Date', 'Routine', 'Movement']);
    assert.deepEqual(await page.locator('.gym-log-columns [role="row"]').evaluate((row) => [row.getBoundingClientRect().height, getComputedStyle(row).fontSize, getComputedStyle(row).fontWeight]),
      [23, '12px', '400'], 'the set ordinals: a 22px row of Caption over its hairline');
    await page.getByRole('button', { name: 'More actions', exact: true }).click();
    assert.deepEqual(await page.getByRole('menuitem').allTextContents(), ['Add past workout', 'Weigh in', 'Share log']);
    await page.keyboard.press('Escape');
    await page.locator('[data-session="ses_upper"] .gym-move').first().locator('.gym-cell button').last().click();
    await page.getByRole('dialog', { name: 'Fix set' }).waitFor();
    await shot(page, 'fix-390');
    await page.getByRole('button', { name: 'More reps', exact: true }).click();
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.waitForFunction(() => document.querySelectorAll('dialog[open]').length === 0
      && [...document.querySelector('[data-session="ses_upper"] .gym-move').querySelectorAll('.gym-cell')].map((cell) => cell.textContent).join() === '80 × 5,80 × 5,80 × 5,80 × 5,80 × 5');
    assert.deepEqual(await steps(page, 'gym_log_cell'), [{ action: 'commit', outcome: 'ok' }]);

    await page.evaluate(() => { window.location.hash = '#/gym/log?exercise=bench-press'; });
    await page.locator('.gym-day.is-folded').first().waitFor();
    await shot(page, 'movement-390');
    assert.deepEqual(await page.locator('.gym-log-chips .gym-filter-open').allTextContents(), ['Date', 'Routine', 'Bench Press']);

    await page.evaluate(() => { window.location.hash = '#/gym/bodyweight'; });
    await page.locator('.gym-weight-row').first().waitFor();
    await shot(page, 'bodyweight-390');
    assert.deepEqual(await page.locator('.gym-log-chips .gym-filter-open').allTextContents(), ['Date', 'Routine', 'Bodyweight']);
    assert.equal(await page.locator('.gym-weight-row .is-since').count(), 0, 'Since lives in each row’s name');
  });
});

test('Chromium: an old address of a workout lands on its day, outlined, and on its set', async (t) => {
  const { tab } = await browserWith(t, { width: 390, height: 844, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym/session/ses_lower');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_lower"].is-outlined').waitFor();
    await page.evaluate(() => { window.location.hash = '#/gym/session/ses_upper/set/set_ses_upper_2/edit'; });
    await page.getByRole('dialog', { name: 'Fix set' }).waitFor();
    assert.equal(await page.getByRole('dialog', { name: 'Fix set' }).getByText('Set 2 · Bench Press', { exact: false }).count(), 1);
    await page.getByRole('button', { name: 'Cancel', exact: true }).click();
    await page.evaluate(() => { window.location.hash = '#/gym/session/ses_upper/edit?from=%23%2Fgym%2Flog'; });
    await page.locator('.gym-workout-editor').waitFor();
  });
});

test('Chromium 1440: an old address of a set lands on its day with that set’s cell focused, and the weight history’s old address opens Bodyweight', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym/session/ses_upper/set/set_ses_upper_2/edit');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_upper"].is-outlined').waitFor();
    await page.waitForFunction(() => document.activeElement?.getAttribute('data-set') === 'set_ses_upper_2');
    await page.evaluate(() => { window.location.hash = '#/gym/bodyweight'; });
    await page.locator('.gym-weight-row').first().waitFor();
    assert.equal(await page.getByRole('button', { name: 'Movement: Bodyweight', exact: true }).count(), 1);
  });
});

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`Chromium ${width}: an empty log keeps its heads and one door`, async (t) => {
    const { tab } = await browserWith(t, { width, height, colorScheme: 'dark' });
    const page = await tab('#/gym');
    await withBrowserErrors(page, async () => {
      await page.getByText('No workouts yet.', { exact: true }).waitFor();
      await shot(page, `empty-${width}`);
      assert.equal(await page.getByRole('link', { name: 'Open Routines' }).getAttribute('href'), '#/gym/routines');
      assert.deepEqual(await page.locator('.gym-log-columns [role="columnheader"]').allTextContents(),
        width > 760 ? ['Date', 'Routine', 'Movement', '1', '2', '3', '4', '5'] : ['1', '2', '3', '4', '5']);
    });
  });
}

// What lands where as a person works the cells, read from the store itself.
const stored = (page, id) => page.evaluate((wanted) => {
  const record = window.drawnSets().find((each) => each.id === wanted);
  return record ? { weightKg: record.f.weightKg[0], reps: record.f.reps[0], note: record.f.note[0] } : null;
}, id);
const benchCell = (page, index) => page.locator('[data-session="ses_upper"] .gym-move').first().locator('.gym-cell').nth(index);

test('Chromium 1440: a note lands on Enter, a load and a note typed together land as the cell is left, and focus comes back to the cell', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await benchCell(page, 1).locator('button').first().click();
    await page.getByRole('button', { name: 'Details of set 2, Bench Press', exact: true }).click();
    await page.locator('.gym-set-details input').fill('felt easy');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => !document.querySelector('.gym-cell.is-open'));
    assert.deepEqual(await stored(page, 'set_ses_upper_2'), { weightKg: 80, reps: 5, note: 'felt easy' });
    await page.waitForFunction(() => document.activeElement?.getAttribute('data-set') === 'set_ses_upper_2', undefined, { timeout: 3000 });

    await benchCell(page, 2).locator('button').first().click();
    await page.getByLabel('Bench Press set 3 load in kg total', { exact: true }).fill('85');
    await page.getByRole('button', { name: 'Details of set 3, Bench Press', exact: true }).click();
    await page.locator('.gym-set-details input').fill('paused');
    await page.locator('.gym-log-caption').click();
    await page.waitForFunction(() => !document.querySelector('.gym-cell.is-open'));
    assert.deepEqual(await stored(page, 'set_ses_upper_3'), { weightKg: 85, reps: 5, note: 'paused' });

    await benchCell(page, 3).locator('button').first().click();
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.activeElement?.getAttribute('data-set') === 'set_ses_upper_4', undefined, { timeout: 3000 });
  });
});

test('Chromium 1440: clicking from an open cell onto another keeps the second open, and a new set nobody confirmed is not added', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await benchCell(page, 0).locator('button').first().click();
    await page.getByLabel('Bench Press set 1 load in kg total', { exact: true }).fill('81');
    await benchCell(page, 1).locator('button').first().click();
    await page.waitForFunction(() => document.querySelector('.gym-cell.is-open input')?.getAttribute('aria-label') === 'Bench Press set 2 load in kg total');
    await page.waitForTimeout(400);
    assert.equal(await page.getByLabel('Bench Press set 2 load in kg total', { exact: true }).count(), 1, 'the second cell stays open as the first saves');
    assert.deepEqual(await stored(page, 'set_ses_upper_1'), { weightKg: 81, reps: 5, note: '' });
    await page.keyboard.press('Escape');

    const row = page.locator('[data-session="ses_upper"] .gym-move').nth(1);
    const before = await page.evaluate(() => window.drawnSets().length);
    await addASet(row, 'Barbell Row');
    await page.getByLabel('Barbell Row set 5 reps', { exact: true }).waitFor();
    await page.locator('.gym-log-caption').click();
    await page.waitForFunction(() => !document.querySelector('.gym-cell.is-open'));
    await page.waitForTimeout(300);
    assert.equal(await page.evaluate(() => window.drawnSets().length), before, 'leaving a new set adds nothing');
    assert.equal(await page.evaluate(() => document.activeElement === document.body), true, 'focus stays where the person took it, on no set');
    assert.deepEqual(await steps(page, 'gym_log_cell'), [{ action: 'commit', outcome: 'ok' }, { action: 'cancel' }, { action: 'cancel' }]);
  });
});

test('Chromium 1440: Delete removes a focused set, the arrows step over a set its delete holds, and a removal is told once its hold lands', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await benchCell(page, 1).locator('button').first().focus();
    await page.keyboard.press('Delete');
    await page.getByRole('button', { name: 'Undo', exact: true }).waitFor();
    await page.waitForFunction(() => document.querySelector('[data-session="ses_upper"] .gym-move .gym-cell.is-held'));
    await page.waitForFunction(() => (window.events ?? []).filter((event) => event.name === 'gym_log_set').length === 1);
    assert.deepEqual(await steps(page, 'gym_log_set'), [{ action: 'remove', outcome: 'ok' }]);
    await benchCell(page, 2).locator('button').first().focus();
    await page.keyboard.press('ArrowLeft');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('data-set')), 'set_ses_upper_1');
    await page.keyboard.press('ArrowRight');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('data-set')), 'set_ses_upper_3');

    // A hold this device cannot store is told failed, and the set stays as it was.
    await page.evaluate(async () => {
      const { syncSession } = await import('/src/platform/sync/session.js');
      syncSession.engine.commit = async () => { throw new DOMException('storage refused', 'QuotaExceededError'); };
    });
    await removeASet(page, benchCell(page, 3), 4, 'Bench Press');
    await page.waitForFunction(() => (window.events ?? []).filter((event) => event.name === 'gym_log_set').length === 2);
    assert.deepEqual(await steps(page, 'gym_log_set'), [{ action: 'remove', outcome: 'ok' }, { action: 'remove', outcome: 'failed' }]);
  });
});

test('Chromium 1440: a weigh-in opened from the table and a refused weigh-in are told, and an old address of a set the workout lost says so', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('.gym-day.is-weigh-in .gym-fact.is-door').click();
    const popover = page.getByRole('dialog', { name: 'Fix weigh-in' });
    await popover.waitFor();
    await popover.getByRole('textbox').fill('1000');
    await popover.getByRole('button', { name: 'Save', exact: true }).click();
    await page.locator('.gym-weigh-refusal').waitFor();
    assert.deepEqual(await steps(page, 'gym_action'), [{ screen: 'log', action: 'fix', item: 'weigh_in' }, { operation: 'bodyweight-save', outcome: 'refused', code: 'domain' }]);
    await popover.getByRole('button', { name: 'Cancel', exact: true }).click();

    await page.evaluate(() => { window.location.hash = '#/gym/session/ses_upper/set/set_gone_0001/edit'; });
    await page.locator('.gym-log-notice').filter({ hasText: 'That set isn’t in this workout any more.' }).waitFor();
  });
});

test('Chromium 1440: coming back from a movement’s record keeps the person’s place in a long log', async (t) => {
  const many = [];
  const start = new Date(); start.setHours(17, 0, 0, 0);
  for (let day = 1; day <= 70; day += 1) {
    const startedAt = start.getTime() - day * 86400000;
    const row = (type, id, fields) => ({ t: type, id, born: stamp, life: ['alive', stamp], f: Object.fromEntries(Object.entries(fields).map(([name, value]) => [name, [value, stamp]])) });
    many.push(row('session', `ses_day_${day}`, { startedAt, finishedAt: startedAt + 3600000 }),
      row('set', `set_day_${day}`, { sessionId: `ses_day_${day}`, exerciseId: 'bench-press', weightKg: 60 + day / 2, reps: 5, note: '', completedAt: startedAt + 60000 }));
  }
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: many, colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_day_1"]').waitFor();
    await page.evaluate(() => document.querySelector('.gym-scroll').scrollTo(0, 1e7));
    await page.locator('[data-session="ses_day_55"]').waitFor();
    await page.locator('[data-session="ses_day_55"]').scrollIntoViewIfNeeded();
    const scroll = () => page.evaluate(() => document.querySelector('.gym-scroll').scrollTop);
    const left = await scroll();
    assert.ok(left > 2000, `deep in the log (${left})`);
    await page.locator('[data-session="ses_day_55"] .gym-move-name a').click();
    await page.waitForFunction(() => window.location.hash.startsWith('#/gym/movement/'));
    await page.goBack();
    await page.locator('[data-session="ses_day_55"]').waitFor();
    await page.waitForFunction((at) => Math.abs(document.querySelector('.gym-scroll').scrollTop - at) < 4, left, { timeout: 8000 });
  });
});

test('Chromium 1440: an add that breaks is reported once under its write and read in plain words, and the notice’s Clear filters tells what it clears', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    const row = page.locator('[data-session="ses_upper"] .gym-move').nth(1);
    await row.waitFor();
    await page.evaluate(async () => {
      const { syncSession } = await import('/src/platform/sync/session.js');
      const engine = syncSession.engine;
      for (const name of ['commit', 'commitAct']) {
        const original = engine[name];
        engine[name] = async () => { engine[name] = original; throw new Error('the store broke'); };
      }
    });
    await addASet(row, 'Barbell Row');
    await page.getByLabel('Barbell Row set 5 reps', { exact: true }).waitFor();
    await page.keyboard.press('Enter');
    await row.locator('.gym-move-refusal').filter({ hasText: 'That set wasn’t added.' }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.issues), ['gym-session-correct']);
    assert.deepEqual(await steps(page, 'gym_log_set'), [{ action: 'add', outcome: 'failed' }]);

    await page.evaluate((from) => { window.location.hash = `#/gym/session/ses_lower?from=${encodeURIComponent(from)}`; }, '#/gym/log?exercise=bench-press');
    const notice = page.locator('.gym-log-notice').filter({ hasText: 'This workout is outside these filters.' });
    await notice.waitFor();
    await notice.getByRole('button', { name: 'Clear filters', exact: true }).click();
    await page.locator('[data-session="ses_lower"]').waitFor();
    assert.deepEqual(await steps(page, 'gym_log_filter'), [{ filter: 'movement', action: 'clear' }]);
  });
});

test('Chromium 390: a movement line’s ⋯ adds a set in the sheet, prefilled from the last set, with no note and no Delete', async (t) => {
  const { tab } = await browserWith(t, { width: 390, height: 844, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    const row = page.locator('[data-session="ses_upper"] .gym-move').nth(1);
    await row.waitFor();
    await row.locator('.gym-menu-open').click();
    await row.getByRole('menuitem', { name: 'Add a set to Barbell Row', exact: true }).click();
    const sheet = page.getByRole('dialog', { name: 'Add a set' });
    await sheet.waitFor();
    await shot(page, 'add-390');
    assert.deepEqual({ load: await sheet.locator('input[name="weightKg"]').inputValue(), reps: await sheet.locator('input[name="reps"]').inputValue(),
      notes: await sheet.locator('input[name="note"]').count(), deletes: await sheet.getByRole('button', { name: 'Delete set' }).count(),
      named: await sheet.getByText('Set 5 · Barbell Row', { exact: false }).count() }, { load: '70', reps: '7', notes: 0, deletes: 0, named: 1 });
    await sheet.getByRole('button', { name: 'Save', exact: true }).click();
    await page.waitForFunction(() => document.querySelectorAll('dialog[open]').length === 0
      && [...document.querySelectorAll('[data-session="ses_upper"] .gym-move')][1]?.querySelectorAll('.gym-cell').length === 5);
    assert.deepEqual(await row.locator('.gym-cell').allTextContents(), ['70 × 8', '70 × 8', '70 × 8', '70 × 7', '70 × 7']);
    assert.deepEqual(await steps(page, 'gym_log_set'), [{ action: 'add', outcome: 'ok' }]);
  });
});

// Today, as the browser's own date field writes it, and a day some days from it.
const dayText = (days = 0) => { const day = new Date(Date.now() + days * DAY); return `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, '0')}-${String(day.getDate()).padStart(2, '0')}`; };
const todayText = () => dayText(0);
// A delete's hold is told after the row has gone; a test that counts the events waits for it.
const heldTold = (page) => page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'gym_action' && event.props.operation === 'delete' && event.props.outcome === 'held'));
// The day field behind Weigh in's words, set as the browser's picker sets it.
const pickDay = (page, value) => page.locator('.gym-weigh .gym-date-button-field').evaluate((input, day) => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, day);
  input.dispatchEvent(new Event('input', { bubbles: true }));
}, value);

test('Chromium 1440: Weigh in is a popover under the shell bar’s Weigh in, typed and saved into the table, then fixed from its band and deleted with Undo', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_upper"]').waitFor();
    const opener = page.locator('.wm-head-actions-wide').getByRole('button', { name: 'Weigh in', exact: true });
    await opener.click();
    const popover = page.getByRole('dialog', { name: 'Weigh in' });
    await popover.waitFor();
    await page.waitForFunction(() => document.activeElement?.classList.contains('gym-weigh-input'));
    const [box, at] = [await popover.boundingBox(), await opener.boundingBox()];
    assert.ok(Math.round(box.width) === 320 && box.y >= at.y + at.height && box.y <= at.y + at.height + 12 && box.x + box.width <= 1440 - 16, JSON.stringify({ box, at }));
    assert.equal(await popover.evaluate((dialog) => dialog.matches(':popover-open') && !dialog.matches(':modal')), true, 'a popover the page stays live under');
    assert.equal(await popover.locator('.gym-weigh-day button').getAttribute('aria-label'), 'Date: Today');
    assert.equal(await popover.evaluate((dialog) => dialog.parentElement === document.body && dialog.closest('.wm-room') === null), true,
      'drawn on the page itself, outside the room’s contained frame');
    await opener.click();
    await popover.waitFor({ state: 'detached' });
    await opener.click();
    await popover.waitFor();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.evaluate(() => document.activeElement?.blur());
    await page.keyboard.press('Escape');
    await popover.waitFor({ state: 'detached' });
    await opener.click();
    await popover.waitFor();
    await page.waitForFunction(() => document.activeElement?.classList.contains('gym-weigh-input'));
    await page.keyboard.type('80.9');
    assert.deepEqual(await popover.locator('.gym-weigh-input').evaluate((input) => [getComputedStyle(input).fontSize, getComputedStyle(input).fontWeight, getComputedStyle(input).borderBottomColor !== getComputedStyle(input).color]),
      ['32px', '400', true], 'Entry at 400, underlined');
    await shot(page, 'weigh-in-1440');
    await page.keyboard.press('Enter');
    await popover.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Weigh in', undefined, { timeout: 3000 });
    const band = page.locator(`.gym-day.is-weigh-in[data-day="${todayText()}"]`);
    await band.waitFor();
    assert.equal((await band.locator('.gym-fact').textContent()).trim(), '80.9');

    await band.locator('.gym-fact.is-door').click();
    const fix = page.getByRole('dialog', { name: 'Fix weigh-in' });
    await fix.waitFor();
    assert.equal(await band.evaluate((day) => day.classList.contains('is-weighing')), true, 'the band takes the brand edge while its weigh-in is open');
    assert.equal(await fix.getByRole('textbox').inputValue(), '80.9');
    assert.deepEqual(await fix.locator('.gym-weigh-foot').evaluate((foot) => [...foot.children].map((each) => each.textContent)), ['Delete weigh-in', 'Cancel', 'Save']);
    await shot(page, 'fix-weigh-in-1440');
    await page.keyboard.press('Escape');
    await fix.waitFor({ state: 'detached' });
    assert.equal(await band.evaluate((day) => day.classList.contains('is-weighing')), false);

    await band.locator('.gym-fact.is-door').click();
    await fix.getByRole('button', { name: 'Delete weigh-in', exact: true }).click();
    await page.getByRole('button', { name: 'Undo', exact: true }).waitFor();
    await band.waitFor({ state: 'detached' });
    await heldTold(page);
    // The opener pressed again while its weigh-in is open closes it, and is told opened once each time it opens one.
    assert.deepEqual(await steps(page, 'gym_action'), [
      { screen: 'log', action: 'open', item: 'weigh_in' }, { screen: 'log', action: 'open', item: 'weigh_in' }, { screen: 'log', action: 'open', item: 'weigh_in' },
      { operation: 'bodyweight-save', outcome: 'saved-local' },
      { screen: 'log', action: 'fix', item: 'weigh_in' }, { screen: 'log', action: 'fix', item: 'weigh_in' }, { operation: 'delete', outcome: 'held' }]);
  });
});

test('Chromium 1440: a weigh-in stays in view as the log scrolls, says why it refuses a day after today, keeps a cleared day, stands under its opener without the Popover API, and shows its field where no picker opens', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(Date.now(), { older: 20 }), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_upper"]').waitFor();
    // Opened from a band, then the log scrolls the band away: the popover stays in the view, open, and typing lands in it.
    const door = page.locator('.gym-day.is-weigh-in .gym-fact.is-door').first();
    await door.click();
    const fix = page.getByRole('dialog', { name: 'Fix weigh-in' });
    await fix.waitFor();
    await page.evaluate(() => document.querySelector('.gym-scroll').scrollBy(0, 2000));
    await page.waitForFunction(() => document.querySelector('.gym-scroll').scrollTop > 1000);
    // The scroll is told on the next frame; the popover follows it there.
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    assert.ok((await door.boundingBox()).y < 0, 'its band has scrolled out of view');
    const [box, view] = [await fix.boundingBox(), await page.locator('.gym-scroll').boundingBox()];
    assert.ok(box.y >= view.y && box.y + box.height <= view.y + view.height, `the popover stays in the scrolling view (${JSON.stringify({ box, view })})`);
    await shot(page, 'weigh-in-scrolled-1440');
    await fix.locator('.gym-weigh-input').fill('81.5');
    assert.equal(await page.evaluate(() => document.activeElement?.classList.contains('gym-weigh-input')), true);
    await page.keyboard.press('Escape');
    await fix.waitFor({ state: 'detached' });
    await page.evaluate(() => document.querySelector('.gym-scroll').scrollTo(0, 0));

    // A day after today is refused in the domain's words, and told, never stopped in silence by the field's bound.
    const opener = page.locator('.wm-head-actions-wide').getByRole('button', { name: 'Weigh in', exact: true });
    await opener.click();
    const popover = page.getByRole('dialog', { name: 'Weigh in' });
    await popover.waitFor();
    await popover.locator('.gym-weigh-input').fill('80');
    await pickDay(page, dayText(1));
    await popover.getByRole('button', { name: 'Save', exact: true }).click();
    await popover.locator('.gym-weigh-refusal').filter({ hasText: 'A weigh-in is not a forecast — today or earlier.' }).waitFor();
    // A field cleared to nothing keeps the day it held.
    await pickDay(page, dayText(-3));
    await pickDay(page, '');
    assert.equal(await popover.locator('.gym-weigh-day button').getAttribute('aria-label'), `Date: ${await page.evaluate((ms) => {
      const day = new Date(ms); return `${['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'][day.getDay()]} ${day.getDate()} ${['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][day.getMonth()]}`;
    }, Date.now() - 3 * DAY)}`);
    // Where no picker opens on request, the field takes the words' place, named and focused.
    await page.evaluate(() => { HTMLInputElement.prototype.showPicker = undefined; });
    await popover.locator('.gym-weigh-day button').click();
    const field = popover.getByLabel(/^Date: /);
    await field.waitFor();
    assert.deepEqual(await field.evaluate((input) => [input.tagName, input.type, document.activeElement === input, input.getAttribute('aria-hidden'), getComputedStyle(input).opacity]),
      ['INPUT', 'date', true, null, '1']);
    await page.keyboard.press('Escape');
    await popover.waitFor({ state: 'detached' });

    // A browser without the Popover API draws it under its opener all the same, on the page itself and unclipped.
    await page.evaluate(() => { delete HTMLElement.prototype.showPopover; delete HTMLElement.prototype.hidePopover; });
    await opener.click();
    await popover.waitFor();
    const [shown, at] = [await popover.boundingBox(), await opener.boundingBox()];
    assert.ok(Math.abs(shown.y - (at.y + at.height + 8)) <= 1, `under its opener (${JSON.stringify({ shown, at })})`);
    assert.equal(await popover.evaluate((dialog) => {
      const edge = dialog.getBoundingClientRect();
      return dialog.open && dialog.contains(document.elementFromPoint(edge.left + 8, edge.top + 4));
    }), true, 'its top edge is its own, nothing clips it');
    assert.deepEqual(await steps(page, 'gym_action'), [
      { screen: 'log', action: 'fix', item: 'weigh_in' }, { screen: 'log', action: 'open', item: 'weigh_in' },
      { operation: 'bodyweight-save', outcome: 'refused', code: 'domain' }, { screen: 'log', action: 'open', item: 'weigh_in' }]);
  });
});

test('Chromium 390: Weigh in is a short sheet with Cancel | Weigh in | Save in its head, and Fix weigh-in puts Delete weigh-in last', async (t) => {
  const { tab } = await browserWith(t, { width: 390, height: 844, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    await page.locator('[data-session="ses_upper"]').waitFor();
    await page.getByRole('button', { name: 'More actions', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Weigh in', exact: true }).click();
    const sheet = page.getByRole('dialog', { name: 'Weigh in' });
    await sheet.waitFor();
    await page.waitForFunction(() => document.activeElement?.classList.contains('gym-weigh-input'));
    assert.deepEqual(await sheet.locator('.gym-sheet-bar').evaluate((bar) => [...bar.children].map((each) => each.textContent)), ['Cancel', 'Weigh in', 'Save']);
    const box = await sheet.boundingBox();
    assert.ok(box.y > 844 / 2 && Math.round(box.y + box.height) === 844, `a short sheet, its head in the lower half (${JSON.stringify(box)})`);
    assert.equal(await sheet.locator('.gym-weigh-input').evaluate((input) => getComputedStyle(input).fontSize), '28px');
    await page.keyboard.type('81.2');
    await shot(page, 'weigh-in-390');
    await sheet.getByRole('button', { name: 'Save', exact: true }).click();
    await sheet.waitFor({ state: 'detached' });
    const band = page.locator(`.gym-day.is-weigh-in[data-day="${todayText()}"]`);
    await band.waitFor();

    await band.locator('.gym-fact.is-door').click();
    const fix = page.getByRole('dialog', { name: 'Fix weigh-in' });
    await fix.waitFor();
    assert.equal(await fix.locator('form > :last-child').textContent(), 'Delete weigh-in');
    await shot(page, 'fix-weigh-in-390');
    await fix.getByRole('button', { name: 'Delete weigh-in', exact: true }).click();
    await page.getByRole('button', { name: 'Undo', exact: true }).waitFor();
    await band.waitFor({ state: 'detached' });
    await heldTold(page);
    assert.deepEqual(await steps(page, 'gym_action'), [
      { screen: 'log', action: 'open', item: 'weigh_in' }, { operation: 'bodyweight-save', outcome: 'saved-local' },
      { screen: 'log', action: 'fix', item: 'weigh_in' }, { operation: 'delete', outcome: 'held' }]);
  });
});

for (const width of [1440, 1280]) {
  test(`Chromium ${width}: the Routine head opens its list whole on the page, each routine with its workouts, and a choice filters`, async (t) => {
    const midnight = new Date(); midnight.setHours(0, 0, 0, 0);
    const row = (type, id, fields) => ({ t: type, id, born: stamp, life: ['alive', stamp], f: Object.fromEntries(Object.entries(fields).map(([name, value]) => [name, [value, stamp]])) });
    const rows = [['ses_a1', 2, 'Full Body A', 'routineFullBodyA'], ['ses_b1', 4, 'Full Body B', 'routineFullBodyB'], ['ses_a2', 6, 'Full Body A', 'routineFullBodyA']]
      .flatMap(([id, daysAgo, name, routineId]) => {
        const startedAt = midnight.getTime() - daysAgo * DAY + 17 * 3600000;
        return [row('session', id, { startedAt, finishedAt: startedAt + 3600000, displayName: name, historyRoutineId: routineId }),
          row('set', `set_${id}`, { sessionId: id, exerciseId: 'back-squat', weightKg: 100, reps: 5, note: '', completedAt: startedAt + 600000 })];
      });
    const { tab } = await browserWith(t, { width, height: 900, rows, colorScheme: 'dark' });
    const page = await tab('#/gym');
    await withBrowserErrors(page, async () => {
      await page.locator('[data-session="ses_a1"]').waitFor();
      await page.getByRole('button', { name: 'Routine', exact: true }).click();
      const panel = page.getByRole('dialog', { name: 'Routine' });
      await panel.waitFor();
      await panel.evaluate((layer) => Promise.all(layer.getAnimations().map((animation) => animation.finished)));
      await shot(page, `routine-open-${width}`);
      const box = await panel.boundingBox();
      assert.ok(box.width >= 240 && box.height >= 100 && box.x >= 0 && box.x + box.width <= width && box.y + box.height <= 900, JSON.stringify(box));
      assert.deepEqual(await panel.evaluate((layer) => {
        const edge = layer.getBoundingClientRect();
        return [[edge.left + 6, edge.top + 6], [edge.right - 6, edge.top + 6], [edge.left + 6, edge.bottom - 6], [edge.right - 6, edge.bottom - 6]]
          .map(([x, y]) => layer.contains(document.elementFromPoint(x, y)));
      }), [true, true, true, true], 'every corner of the list is the list’s own, nothing clips it');
      assert.deepEqual(await panel.getByRole('option').evaluateAll((options) => options.map((option) =>
        [option.querySelector('.gym-filter-name').textContent, option.querySelector('.gym-filter-count')?.textContent ?? null])),
      [['All routines', '3'], ['Full Body A', '2'], ['Full Body B', '1']]);
      await panel.getByRole('option').filter({ hasText: 'Full Body B' }).click();
      await page.waitForFunction(() => document.querySelectorAll('.gym-day[data-session]').length === 1);
      assert.deepEqual(await page.locator('.gym-day[data-session]').evaluateAll((days) => days.map((day) => day.getAttribute('data-session'))), ['ses_b1']);
      assert.equal(await page.getByRole('button', { name: 'Routine: Full Body B', exact: true }).count(), 1);
    });
  });
}

test('Chromium 1440: each ⋯ of a day has a name of its own, and a keyboard reaches a row’s ⋯ from its last set and adds a set from it, under a filter too', async (t) => {
  const { tab } = await browserWith(t, { width: 1440, height: 900, rows: week(), colorScheme: 'dark' });
  const page = await tab('#/gym');
  await withBrowserErrors(page, async () => {
    const row = page.locator('[data-session="ses_upper"] .gym-move').nth(1);
    await row.waitFor();
    await page.mouse.move(5, 5);
    const day = await page.locator('[data-session="ses_upper"] .gym-day-band .gym-col-date').textContent();
    assert.deepEqual(await page.locator('[data-session="ses_upper"] .gym-menu-open').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label'))),
      [`Workout of ${day}`, ...['Bench Press', 'Barbell Row', 'Overhead Press', 'Pull Up', 'Incline Dumbbell Press', 'Face Pull'].map((movement) => `${movement}, ${day}`)]);

    await row.locator('.gym-cell').nth(3).locator('button').first().focus();
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), `Barbell Row, ${day}`);
    assert.equal(await row.locator('.gym-menu').evaluate((menu) => getComputedStyle(menu).opacity), '1', 'the focused ⋯ shows');
    await page.keyboard.press('Enter');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), 'Add a set to Barbell Row');
    await page.keyboard.press('Enter');
    await page.getByLabel('Barbell Row set 5 reps', { exact: true }).waitFor();
    await page.keyboard.press('Escape');

    await page.evaluate(() => { window.location.hash = '#/gym/log?exercise=bench-press'; });
    const folded = page.locator('[data-session="ses_upper"].is-folded .gym-move');
    await folded.waitFor();
    await page.mouse.move(5, 5);
    await folded.locator('.gym-cell').nth(4).locator('button').first().focus();
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('aria-label')), `Bench Press, ${day}`);
  });
});

for (const width of [1440, 800]) {
  test(`Chromium ${width}: a long routine set as the filter keeps to its head, and its name wraps in the list clear of its count`, async (t) => {
    const midnight = new Date(); midnight.setHours(0, 0, 0, 0);
    const row = (type, id, fields) => ({ t: type, id, born: stamp, life: ['alive', stamp], f: Object.fromEntries(Object.entries(fields).map(([name, value]) => [name, [value, stamp]])) });
    const rows = [['ses_long', 2, 'Full Body Strength and Conditioning Block Two', 'routineLong'], ['ses_upper', 4, 'Upper A', 'routineUpperA']]
      .flatMap(([id, daysAgo, name, routineId]) => {
        const startedAt = midnight.getTime() - daysAgo * DAY + 17 * 3600000;
        return [row('session', id, { startedAt, finishedAt: startedAt + 3600000, displayName: name, historyRoutineId: routineId }),
          row('set', `set_${id}`, { sessionId: id, exerciseId: 'back-squat', weightKg: 100, reps: 5, note: '', completedAt: startedAt + 600000 })];
      });
    const { tab } = await browserWith(t, { width, height: 900, rows, colorScheme: 'dark' });
    const page = await tab('#/gym/log?routine=routineLong');
    await withBrowserErrors(page, async () => {
      await page.locator('[data-session="ses_long"]').waitFor();
      const edges = await page.evaluate(() => ({ routine: document.querySelector('.gym-log-columns .gym-col-routine .gym-filter-open').getBoundingClientRect().right,
        movement: document.querySelector('.gym-log-columns .gym-col-movement').getBoundingClientRect().left }));
      assert.ok(edges.routine <= edges.movement, `the Routine head ends before the Movement head begins (${JSON.stringify(edges)})`);
      await page.getByRole('button', { name: 'Routine: Full Body Strength and Conditioning Block Two', exact: true }).click();
      const panel = page.getByRole('dialog', { name: 'Routine' });
      await panel.waitFor();
      await panel.evaluate((layer) => Promise.all(layer.getAnimations().map((animation) => animation.finished)));
      await shot(page, `routine-long-${width}`);
      assert.deepEqual(await panel.evaluate((layer) => {
        const edge = layer.getBoundingClientRect();
        return [[edge.left + 6, edge.top + 6], [edge.right - 6, edge.top + 6], [edge.left + 6, edge.bottom - 6], [edge.right - 6, edge.bottom - 6]]
          .map(([x, y]) => layer.contains(document.elementFromPoint(x, y)));
      }), [true, true, true, true], 'the list is whole');
      assert.deepEqual(await panel.getByRole('option').filter({ hasText: 'Full Body Strength' }).evaluate((option) => {
        const name = option.querySelector('.gym-filter-name');
        const box = name.getBoundingClientRect();
        const count = option.querySelector('.gym-filter-count').getBoundingClientRect();
        const list = option.closest('.gym-filter-layer').getBoundingClientRect();
        return { wraps: box.height > 30, fits: name.scrollWidth <= name.clientWidth, clearOfCount: box.right <= count.left, inList: count.right <= list.right };
      }), { wraps: true, fits: true, clearOfCount: true, inList: true });
    });
  });
}
