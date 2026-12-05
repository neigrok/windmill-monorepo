import assert from 'node:assert/strict';
import { chooseInHead, headControl, headMore, hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';

startRoadmapHost();

hostTest('Chromium: Graph Find hands off without replacing the row or losing input focus; G keeps switch focus', async () => {
  const { page, errors } = await openHost();
  try {
    await page.evaluate(() => { window.originalRow = document.querySelector('.st-roadmap-identity'); });
    await page.keyboard.press('/');
    const find = page.getByRole('searchbox');
    await find.fill('wind');
    await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.view === 'board');
    assert.deepEqual(await find.evaluate((input) => [input.value, document.activeElement === input, window.originalRow === document.querySelector('.st-roadmap-identity')]), ['wind', true, true]);
    await find.press('Escape');
    await find.press('Escape');
    await page.locator('.st-view-switch-option[aria-checked="true"]').focus();
    await page.keyboard.press('g');
    await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.view === 'tree');
    assert.equal(await page.locator('.st-view-switch-option[aria-checked="true"]').evaluate((button) => document.activeElement === button), true);
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_graph_find')), [{ name: 'roadmap_graph_find', props: { step: 'handoff' } }]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: the head\'s Share and ⋯ return focus; Export downloads and Settings opens the page on the roadmap\'s section', async () => {
  const { page, errors } = await openHost({ shell: true });
  const focused = (name) => page.waitForFunction((name) => document.activeElement?.getAttribute('aria-label') === name, name);
  try {
    assert.equal(await page.locator('.st-roadmap-identity .st-roadmap-switcher [aria-haspopup="menu"]').count(), 1);
    await headControl(page, 'Share roadmap').click();
    await page.getByRole('dialog').filter({ hasText: 'Share roadmap' }).waitFor();
    await page.keyboard.press('Escape');
    await focused('Share roadmap');
    await chooseInHead(page, 'Keyboard shortcuts');
    await page.getByRole('dialog').filter({ hasText: 'Keyboard shortcuts' }).waitFor();
    await page.keyboard.press('Escape');
    await focused('More actions');
    const download = page.waitForEvent('download');
    await chooseInHead(page, 'Export');
    assert.equal((await download).suggestedFilename(), 'learn-to-sail-5a110000.md');
    await focused('More actions');
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_export')), [{ name: 'roadmap_export', props: { outcome: 'done', door: 'more' } }]);
    await chooseInHead(page, 'Settings');
    await page.waitForFunction(() => location.pathname === '/app/settings' && location.hash === '#roadmap');
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_verb')), [
      ['share', 'head'], ['more', 'head'], ['shortcuts', 'more'], ['more', 'head'], ['export', 'more'], ['more', 'head'], ['settings', 'more'],
    ].map(([verb, door]) => ({ name: 'roadmap_verb', props: { verb, door, view: 'graph', band: 'desktop' } })));
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const [label, expected] of [['Spanish basics', '#/app/t_0e5f000000000001'], ['New roadmap', '#/app/new'], ['Planted in public', '#/browse']]) {
  hostTest(`Chromium: real phone sheet navigates via ${label}`, async () => {
    const { page, errors } = await openHost({ width: 390 });
    try {
      await page.locator('.st-roadmap-title-button').click();
      const sheet = page.getByRole('dialog', { name: 'Roadmap', exact: true });
      await sheet.waitFor();
      assert.deepEqual(await sheet.locator('[aria-current="true"]').evaluate((row) => ({
        title: row.querySelector('.st-roadmap-sheet-tree-name').textContent,
        count: row.querySelector('.st-roadmap-sheet-count').textContent,
      })), { title: 'Learn to sail', count: '1/3' });
      await sheet.getByRole('button', { name: label, exact: label !== 'Spanish basics' }).click();
      await page.waitForFunction((hash) => location.hash === hash, expected);
      assert.equal(await page.getByRole('dialog', { name: 'Roadmap', exact: true }).count(), 0);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: ? opened from a Board card restores that card rather than a stale row trigger', async () => {
  const { page, errors } = await openHost({ surface: 'board', shell: true });
  try {
    await chooseInHead(page, 'Keyboard shortcuts');
    await page.getByRole('dialog').filter({ hasText: 'Keyboard shortcuts' }).waitFor();
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'More actions');
    const card = page.locator('.st-board-card[data-step-id="wind"]');
    await card.focus();
    await page.keyboard.press('?');
    await page.getByRole('dialog').filter({ hasText: 'Keyboard shortcuts' }).waitFor();
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.activeElement?.matches('.st-board-card[data-step-id="wind"]'));
    assert.equal(await card.evaluate((element) => document.activeElement === element), true);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: Graph document completion and Undo recover focus to their status', async () => {
  const { page, errors } = await openHost();
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await page.getByRole('button', { name: 'Complete', exact: true }).click();
    await page.waitForFunction(() => document.activeElement?.matches('.st-board-step-status'));
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await page.locator('.st-board-step-status--upNext').waitFor();
    await page.waitForFunction(() => document.activeElement?.matches('.st-board-step-status'));
    assert.equal(await page.locator('.st-board-step-status').textContent(), 'Up next');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: clipboard refusal emits no successful share beacon or link toast', async () => {
  const { page, errors } = await openHost({ role: 'reader', clipboardRefused: true, shell: true });
  try {
    const share = headControl(page, 'Share roadmap');
    await share.click();
    await page.waitForFunction(() => window.events.some(({ name, props }) => name === 'roadmap_graph_toast' && props.act === 'link' && props.outcome === 'failed'));
    assert.deepEqual(await page.evaluate(() => ({
      copies: window.copied,
      shares: window.events.filter(({ name }) => name === 'link_copy'),
      issues: window.issues,
      toasts: window.events.filter(({ name }) => name === 'roadmap_graph_toast'),
    })), { copies: [], shares: [], issues: [], toasts: [{ name: 'roadmap_graph_toast', props: { act: 'link', outcome: 'failed' } }] });
    assert.equal(await share.evaluate((element) => document.activeElement === element), true);
    assert.equal(await page.locator('.st-graph-toast').count(), 0);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: the demo Board slash shortcut focuses the displayed demo Find field', async () => {
  const { page, errors } = await openHost({ surface: 'board', demo: true });
  try {
    const find = page.locator('.st-roadmap-identity[data-role="demo"] .st-board-find-input');
    await find.waitFor();
    await page.locator('.st-board-card').first().focus();
    await page.keyboard.press('/');
    assert.equal(await find.evaluate((element) => document.activeElement === element), true);
    await find.fill('wind');
    assert.equal(await find.inputValue(), 'wind');
    assert.equal(await page.locator('.st-roadmap-identity[data-role="demo"]').count(), 1);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: the phone Fork pill restores focus to the pill after dismissal', async () => {
  const { page, errors } = await openHost({ width: 390, role: 'reader' });
  try {
    const fork = page.getByRole('button', { name: 'Fork this tree', exact: true });
    await fork.click();
    await page.getByRole('heading', { name: 'Make it yours' }).waitFor();
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.activeElement?.textContent?.trim() === 'Fork this tree');
    assert.equal(await fork.evaluate((element) => document.activeElement === element), true);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: phone roadmap sheet receives exact unfiltered state counts from the host', async () => {
  const { page, errors } = await openHost({ width: 390, large: true });
  try {
    await page.locator('.st-roadmap-title-button').click();
    const sheet = page.getByRole('dialog', { name: 'Roadmap', exact: true });
    await sheet.waitFor();
    assert.equal(await sheet.locator('.st-roadmap-sheet-progress').textContent(), '1 done · 1 up next · 998 locked');
    assert.equal(await sheet.locator('[aria-current="true"] .st-roadmap-sheet-count').textContent(), '1/1K');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: empty Board creation cancel returns to the empty-state New step trigger', async () => {
  const { page, errors } = await openHost({ surface: 'board', empty: true });
  try {
    const create = page.locator('.st-view-layer--board').getByRole('button', { name: 'New step', exact: true });
    await create.click();
    await page.getByRole('textbox', { name: 'Name', exact: true }).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('textbox', { name: 'Name', exact: true }).waitFor({ state: 'detached' });
    await create.evaluate((element) => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.equal(await create.evaluate((element) => document.activeElement === element), true);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: tablet Reset uses the canon focus ring after keyboard completion', async () => {
  const { page, errors } = await openHost({ width: 744 });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    const complete = page.getByRole('button', { name: 'Complete', exact: true });
    await complete.focus();
    await page.keyboard.press('Enter');
    const reset = page.getByRole('button', { name: 'Reset', exact: true });
    await reset.waitFor();
    await reset.focus();
    assert.deepEqual(await reset.evaluate((element) => {
      const style = getComputedStyle(element);
      const sample = document.createElement('span');
      sample.style.color = 'var(--color-brand)';
      element.append(sample);
      const brand = getComputedStyle(sample).color;
      sample.remove();
      return { focused: element.matches(':focus-visible'), width: style.outlineWidth, style: style.outlineStyle,
        offset: style.outlineOffset, brand: style.outlineColor === brand };
    }), { focused: true, width: '2px', style: 'solid', offset: '2px', brand: true });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [390, 744, 1024, 1440]) {
  hostTest(`Chromium: Fork uses approved presentation and returns to its opener at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, role: 'reader', shell: true });
    try {
      const label = width === 390 ? 'Fork this tree' : 'Fork';
      // The phone's Graph has its Fork pill, a wide head its labelled Fork, and between 744 and 760 the head's ⋯ holds it.
      const opener = width === 390 ? page.getByRole('button', { name: label, exact: true }) : width < 760 ? headMore(page) : headControl(page, label);
      if (width === 744) await chooseInHead(page, label);
      else await opener.click();
      await page.getByRole('dialog').filter({ has: page.getByRole('heading', { name: 'Make it yours' }) }).waitFor();
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => document.activeElement !== document.body);
      assert.equal(await opener.evaluate((element) => document.activeElement === element), true);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const width of [744, 1440]) {
  hostTest(`Chromium: Enter Escape G G keeps the hidden Graph dock out of Tab at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board' });
    try {
      await page.locator('.st-board-card[data-step-id="wind"]').focus();
      await page.keyboard.press('Enter');
      await page.locator('.st-board-step-layer article').waitFor();
      await page.keyboard.press('Escape');
      await page.locator('.st-board-step-layer').waitFor({ state: 'detached' });
      await page.keyboard.press('g');
      await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.view === 'tree');
      assert.equal(await page.locator('.st-view-layer--board').evaluate((layer) => layer.inert), true);
      await page.keyboard.press('g');
      await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.view === 'board');
      assert.deepEqual(await page.locator('.st-detail-panel').evaluateAll((layers) => layers.map((layer) => layer.inert)), [true]);
      assert.equal(await page.locator('.st-view-layer--board').evaluate((layer) => layer.inert), false);
      const card = page.locator('.st-board-card').last();
      await card.focus();
      for (let index = 0; index < 8; index += 1) {
        await page.keyboard.press('Tab');
        assert.equal(await page.evaluate(() => Boolean(document.activeElement?.closest('.st-detail-panel, [inert]'))), false);
      }
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}
