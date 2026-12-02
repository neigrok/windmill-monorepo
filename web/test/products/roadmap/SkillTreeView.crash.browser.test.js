import assert from 'node:assert/strict';
import { hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';

startRoadmapHost();

const everyWidth = [390, 744, 1440];

function pressedOption(page, container) {
  return page.locator(`${container} .st-view-switch-option[aria-checked="true"]`);
}

for (const width of everyWidth) {
  for (const role of ['owner', 'reader']) {
    hostTest(`Chromium: a thrown row leaves its switch at the row's position with focus on it at ${width}px for ${role}`, async () => {
      const { page, errors } = await openHost({ width, role, crash: true });
      try {
        const fallback = page.locator('.st-roadmap-identity-fallback');
        await fallback.waitFor();
        assert.equal(await fallback.locator('.st-view-switch-option').count(), 2);
        await page.waitForFunction(() => document.activeElement?.matches('.st-roadmap-identity-fallback [aria-checked="true"]'));
        assert.equal(await page.locator('.st-roadmap-identity').count(), 0);
        assert.deepEqual(await page.evaluate(() => window.issues.filter(({ operation }) => operation === 'roadmap-identity')),
          [{ operation: 'roadmap-identity', stack: true }]);
        await fallback.getByRole('radio', { name: 'Board', exact: true }).click();
        await page.locator('.st-view-layer--board.is-active .st-board').waitFor();
        await page.waitForFunction(() => document.activeElement?.matches('.st-roadmap-identity-fallback [aria-checked="true"]'));
        await fallback.getByRole('radio', { name: 'Graph', exact: true }).click();
        await page.getByRole('group', { name: 'Camera', exact: true }).waitFor();
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });
  }

  hostTest(`Chromium: a thrown row keeps the Board beneath its switch at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, crash: true, surface: 'board' });
    try {
      const fallback = page.locator('.st-roadmap-identity-fallback');
      await fallback.waitFor();
      await page.locator('.st-view-layer--board.is-active .st-board').waitFor();
      assert.equal(await pressedOption(page, '.st-roadmap-identity-fallback').getAttribute('aria-label'), 'Board');
      await page.waitForFunction(() => {
        const row = document.querySelector('.st-roadmap-identity-fallback').getBoundingClientRect();
        const board = document.querySelector('.st-board');
        return Number.parseFloat(getComputedStyle(board).paddingTop) >= row.bottom;
      });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`Chromium: a thrown Board shows the Graph with the switch reachable and focus on it at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board', crashBoard: true });
    try {
      const row = page.locator('.st-roadmap-identity');
      await page.waitForFunction(() => document.querySelector('.st-roadmap-identity')?.dataset.view === 'tree');
      await page.getByRole('group', { name: 'Camera', exact: true }).waitFor();
      assert.equal(await page.locator('.st-view-layer--board').count(), 0);
      await page.waitForFunction(() => document.activeElement?.matches('.st-roadmap-identity [aria-checked="true"]'));
      assert.equal(await activeLabel(page), 'Graph');
      assert.deepEqual(await page.evaluate(() => window.issues.filter(({ operation }) => operation === 'roadmap-board')),
        [{ operation: 'roadmap-board', stack: true }]);
      assert.equal(await row.getByRole('radio', { name: 'Board', exact: true }).count(), 1);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: asking for a thrown Board again retries it, and a second throw lands back on the Graph', async () => {
  const { page, errors } = await openHost({ width: 1440, surface: 'board', crashBoard: true });
  try {
    const row = page.locator('.st-roadmap-identity');
    await page.waitForFunction(() => document.querySelector('.st-roadmap-identity')?.dataset.view === 'tree');
    await row.getByRole('radio', { name: 'Board', exact: true }).click();
    await page.waitForFunction(() => window.issues.filter(({ operation }) => operation === 'roadmap-board').length === 2);
    await page.waitForFunction(() => document.querySelector('.st-roadmap-identity')?.dataset.view === 'tree');
    await page.waitForFunction(() => document.activeElement?.matches('.st-roadmap-identity [aria-checked="true"]'));
    assert.equal(await activeLabel(page), 'Graph');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [1440, 744]) {
  hostTest(`Chromium: a thrown Display leaves the row, its title and the Board standing at ${width}px, and reports once`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board', displayCrash: true, legend: true });
    try {
      const row = page.locator('.st-roadmap-identity');
      await page.locator('.st-view-layer--board.is-active .st-board-card[data-step-id="wind"]').waitFor();
      assert.deepEqual(await row.evaluate((element) => ({
        view: element.dataset.view, title: element.querySelector('.st-roadmap-context').textContent,
        views: element.querySelectorAll('[role="radio"]').length, display: element.querySelectorAll('.st-display-open').length,
      })), { view: 'board', title: 'Learn to sail', views: 2, display: 0 });
      await page.locator('.st-view-layer--board.is-active .st-board-card[data-step-id="wind"]').click();
      await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
      assert.deepEqual(await page.evaluate(() => window.issues), [{ operation: 'roadmap-display', stack: true }]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: a Board query that fails while the Board stands at 1440px takes the Board and Display down, each reporting its own, and leaves the row with its title on the Graph', async () => {
  const { page, errors } = await openHost({ width: 1440, surface: 'board', runtimeBoardCrash: true, legend: true });
  try {
    await page.locator('.st-roadmap-identity .st-display-open').waitFor();
    await page.evaluate(() => { window.boardFailure = true; });
    await page.getByRole('searchbox', { name: 'Find a step' }).fill('wind');
    await page.waitForFunction(() => document.querySelector('.st-roadmap-identity')?.dataset.view === 'tree');
    await page.waitForFunction(() => window.issues.length === 2);
    assert.deepEqual({
      issues: await page.evaluate(() => window.issues.map(({ operation }) => operation).sort()),
      row: await page.locator('.st-roadmap-identity').evaluate((row) => [row.querySelector('.st-roadmap-context').textContent,
        row.querySelectorAll('.st-roadmap-progress').length, row.querySelectorAll('.st-display-open').length]),
    }, { issues: ['roadmap-board', 'roadmap-display'], row: ['Learn to sail', 1, 1] });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

function activeLabel(page) {
  return page.evaluate(() => document.activeElement?.getAttribute('aria-label'));
}

for (const [name, options] of [['an owner', {}], ['a reader', { role: 'reader' }], ['the demo', { role: 'reader', demo: true }]]) {
  hostTest(`Chromium: where the browser refuses storage the room still opens for ${name}`, async () => {
    const { page, errors } = await openHost({ ...options, storageRefused: true });
    try {
      await page.locator('.st-roadmap-identity').waitFor();
      await page.getByRole('radio', { name: 'Board', exact: true }).click();
      await page.locator('.st-view-layer--board.is-active .st-board-card[data-step-id="wind"]').waitFor();
      await page.getByRole('radio', { name: 'Graph', exact: true }).click();
      await page.locator('.st-roadmap-identity[data-view="tree"]').waitFor();
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}
