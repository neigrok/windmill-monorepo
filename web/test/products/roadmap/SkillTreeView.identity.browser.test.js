import assert from 'node:assert/strict';
import { chooseInHead, headMore, hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';
import { ROADMAP_VERBS, STEP_DETAIL } from '../../../src/products/roadmap/copy.js';

startRoadmapHost();

for (const [width, band] of [[390, 'phone'], [744, 'tablet'], [1024, 'desktop'], [1440, 'desktop']]) {
  for (const role of ['owner', 'reader']) {
    for (const surface of ['tree', 'board']) {
      hostTest(`Chromium: host identity contract ${width}px ${role} ${surface}`, async () => {
        const { page, errors } = await openHost({ width, role, surface });
        try {
          await page.waitForFunction((surface) => document.querySelector('.st-roadmap-identity')?.dataset.view === surface, surface);
          assert.deepEqual(await page.locator('.st-roadmap-identity').evaluate((row) => ({
            band: ['phone', 'tablet', 'desktop'].find((value) => row.classList.contains('st-roadmap-identity--' + value)),
            role: row.dataset.role, view: row.dataset.view,
            title: row.querySelector('.st-roadmap-context').textContent,
            progress: row.querySelector('.st-roadmap-progress').getAttribute('aria-label'),
            display: row.querySelector('.st-display-open') !== null,
            sheet: row.querySelector('.st-roadmap-title-button') !== null,
          })), {
            band, role, view: surface, title: 'Learn to sail', progress: '1 of 3 steps done',
            display: band !== 'phone',
            sheet: band === 'phone' && role === 'owner',
          });
          assert.equal(await page.locator('.st-roadmap-identity').count(), 1);
          assert.deepEqual(errors, []);
        } finally { await page.close(); }
      });
    }
  }
}

hostTest('Chromium: Focus ⌄ lists one unfinished step, and a completed roadmap\'s Focus stands alone', async () => {
  const { page, errors } = await openHost({ single: true });
  try {
    assert.equal(await page.getByRole('button', { name: 'Up next steps', exact: true }).count(), 1);
    await page.evaluate(() => window.scene.activate('course'));
    const step = page.getByRole('article', { name: 'Choose a course', exact: true });
    await page.getByRole('button', { name: 'Complete', exact: true }).click();
    await page.locator('.st-step-bar').getByRole('button', { name: STEP_DETAIL.close, exact: true }).click();
    await step.waitFor({ state: 'detached' });
    await page.locator('.st-roadmap-identity').waitFor();
    await page.waitForFunction(() => document.querySelector('.st-roadmap-progress')?.getAttribute('aria-label') === '1 of 1 step done');
    assert.equal(await page.getByRole('button', { name: 'Up next steps', exact: true }).count(), 0);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [744, 1024, 1440]) {
  hostTest(`Chromium: Board identity precedes cards and Tab leaves Display, the row's last control, for the Board at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board' });
    try {
      assert.equal(await page.evaluate(() => {
        const row = document.querySelector('.st-roadmap-identity');
        const board = document.querySelector('.st-board');
        return Boolean(row.compareDocumentPosition(board) & Node.DOCUMENT_POSITION_FOLLOWING);
      }), true);
      await page.keyboard.press('/');
      await page.waitForFunction(() => document.activeElement?.matches('.st-board-find-input'));
      await page.keyboard.press('Tab');
      await page.waitForFunction(() => document.activeElement?.matches('.st-display-open'));
      await page.keyboard.press('Tab');
      await page.waitForFunction(() => document.querySelector('.st-board')?.contains(document.activeElement));
      assert.equal(await page.evaluate(() => document.activeElement !== document.body && !document.activeElement.closest('[inert]')), true);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: the 744 Activity panel keeps its seat below the row on the Board, with Display ⌄ and the head\'s ⋯ over it', async () => {
  const { page, errors } = await openHost({ width: 744, surface: 'board', shell: true });
  try {
    await page.evaluate(() => document.fonts.ready);
    await page.keyboard.press('a');
    const panel = page.locator('.st-roadmap-activity-panel');
    await panel.waitFor();
    assert.deepEqual(await panel.evaluate((element) => {
      const row = document.querySelector('.st-roadmap-identity').getBoundingClientRect();
      return { panelTop: element.getBoundingClientRect().top, belowRow: element.getBoundingClientRect().top > row.bottom };
    }), { panelTop: 172, belowRow: true });
    await page.getByRole('button', { name: 'Display', exact: true }).click();
    const newest = page.getByRole('menuitemradio', { name: 'Created · newest' });
    assert.equal(await newest.evaluate((element) => {
      const box = element.getBoundingClientRect();
      return element.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2));
    }), true);
    await newest.click();
    await page.keyboard.press('Escape');
    await panel.waitFor();
    await chooseInHead(page, ROADMAP_VERBS.activity);
    await panel.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.matches('[data-room-actions-more]'));
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: the 744 Activity panel keeps its drawn height on the Graph and clears a refusal banner', async () => {
  const { page, errors } = await openHost({ width: 744, surface: 'tree', shell: true });
  try {
    await page.keyboard.press('a');
    const panel = page.locator('.st-roadmap-activity-panel');
    await panel.waitFor();
    assert.equal(await panel.evaluate((element) => element.getBoundingClientRect().top), 172);
    await page.evaluate(() => {
      const session = window.session;
      session.dispatch({ kind: 'RenameNode', id: 'wind', label: 'Read gusts' });
      session.inFlight.set('fixture-refused', session.lattice.toFrame());
      session.receiveReject({ frameId: 'fixture-refused', code: 'server-error' });
    });
    await page.getByRole('alert').waitFor();
    await page.waitForFunction(() => document.querySelector('.st-roadmap-activity-panel').getBoundingClientRect().top
      === document.querySelector('.st-graph-refusal').getBoundingClientRect().bottom + 12);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [390, 744]) {
  hostTest(`Chromium: touch Activity rows at ${width}px wear the drawn sunken avatar, inset badge and 11px kind dot`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board', shell: true });
    try {
      await page.locator('.st-board-card[data-step-id="wind"]').click();
      const step = page.getByRole('article', { name: 'Read the wind', exact: true });
      await page.getByRole('button', { name: 'Complete', exact: true }).click();
      await page.locator('.st-step-bar').getByRole('button', { name: STEP_DETAIL.close, exact: true }).click();
      await step.waitFor({ state: 'detached' });
      if (width === 744) await page.keyboard.press('a');
      else await chooseInHead(page, ROADMAP_VERBS.activity);
      const row = page.locator('.st-roadmap-activity-rows button.st-event', { has: page.locator('.st-event-badge') }).first();
      await row.waitFor();
      assert.deepEqual(await row.evaluate((element) => {
        const box = (part) => {
          const bounds = part.getBoundingClientRect();
          const origin = element.querySelector('.st-event-avatar').getBoundingClientRect();
          return [bounds.left - origin.left, bounds.top - origin.top, bounds.width, bounds.height];
        };
        const avatar = element.querySelector('.st-event-avatar > div');
        const badge = element.querySelector('.st-event-badge');
        const dot = element.querySelector('.st-event-obj i');
        const styles = getComputedStyle(avatar);
        const sunken = document.createElement('i');
        sunken.style.color = 'var(--surface-sunken)';
        document.body.append(sunken);
        const expected = getComputedStyle(sunken).color;
        sunken.remove();
        return {
          avatar: box(avatar), badge: box(badge), dot: [dot.offsetWidth, dot.offsetHeight],
          background: styles.backgroundColor === expected, shadow: styles.boxShadow, size: styles.fontSize, weight: styles.fontWeight,
          ring: getComputedStyle(badge).borderTopWidth,
        };
      }), {
        avatar: [0, 0, 22, 22], badge: [12, 12, 13, 13], dot: [11, 11],
        background: true, shadow: 'none', size: '10px', weight: '700', ring: '2px',
      });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const width of [744, 1024, 1440]) {
  hostTest(`Chromium: after a Graph document closes at ${width}px, the head's ⋯ and Focus ⌄ remain reachable`, async () => {
    const { page, errors } = await openHost({ width, surface: 'tree', shell: true });
    const onTop = (locator) => locator.evaluate((element) => {
      const box = element.getBoundingClientRect();
      return element.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2))
        && element.contains(document.elementFromPoint(box.right - 8, box.top + box.height / 2));
    });
    try {
      await page.evaluate(() => window.scene.activate('wind'));
      const step = page.getByRole('article', { name: 'Read the wind', exact: true });
      await step.waitFor();
      assert.equal(await step.getAttribute('aria-modal'), null);
      assert.equal(await page.locator('.st-product-canvas').evaluate((node) => node.inert), true);
      assert.equal(await page.locator('.st-roadmap-identity').isVisible(), false);
      assert.equal(await page.locator('.wm-head').evaluate((node) => !node.closest('[inert]')), true);
      assert.equal(await page.getByRole('button', { name: /^(Expand|Collapse) Coach$/ }).count(), 0);
      const close = page.locator('.st-step-bar').getByRole('button', { name: STEP_DETAIL.close, exact: true });
      assert.equal(await onTop(close), true);
      await close.click();
      await step.waitFor({ state: 'detached' });
      assert.equal(await page.locator('.st-product-canvas').evaluate((node) => node.inert), false);
      await headMore(page).click();
      assert.equal(await onTop(page.getByRole('menu').getByRole('menuitem').first()), true);
      await page.keyboard.press('Escape');
      await page.getByRole('button', { name: 'Up next steps', exact: true }).click();
      assert.equal(await onTop(page.getByRole('menu', { name: 'Up next steps' }).getByRole('menuitem').first()), true);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}
