import assert from 'node:assert/strict';
import { headMore, hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';
import { ROADMAP_VERBS, SORT_LABELS } from '../../../src/products/roadmap/copy.js';

// The room's two menus: Focus ⌄'s up-next steps on the Graph's camera and Display ⌄ on the Board's row.
const selectors = {
  next: { trigger: 'button[aria-label="Up next steps"]', popup: '[role="menu"][aria-label="Up next steps"]', item: '[role="menuitem"]' },
  display: { trigger: '.st-display-open', popup: '[role="menu"][aria-label="Display"]', item: '[role="menuitemradio"]' },
};

async function openMenu(page, kind, input = 'click') {
  const { trigger, popup } = selectors[kind];
  await page.locator(trigger)[input]();
  await page.locator(popup).waitFor();
}

async function returned(page, kind) {
  const { trigger, popup } = selectors[kind];
  await page.locator(popup).waitFor({ state: 'detached' });
  await page.waitForFunction((selector) => document.activeElement === document.querySelector(selector), trigger);
}

export function menuCases({ browserType, width }) {
  const browserName = browserType.name();
  startRoadmapHost({ browserTypes: { [browserName]: browserType } });

  for (const input of ['click', 'tap']) {
    const options = { browserName, width, touch: input === 'tap' };
    const label = `${browserName}: ${input} at ${width}px`;

    hostTest(`${label} activates every verb in the head's ⋯ and returns focus to it from each destination`, async () => {
      const { page, errors } = await openHost({ ...options, shell: true });
      const verbs = [];
      const backOnMore = () => page.waitForFunction(() => document.activeElement?.matches('[data-room-actions-more]'));
      const pick = async (verb, name) => {
        await headMore(page)[input]();
        await page.getByRole('menu').getByRole('menuitem', { name, exact: true })[input]();
        await page.getByRole('menu').waitFor({ state: 'detached' });
        verbs.push(verb);
      };
      // A touchscreen alone may have no keyboard: Keyboard shortcuts stands only where a fine pointer may be.
      const fine = input === 'click';
      try {
        await headMore(page)[input]();
        assert.deepEqual(await page.getByRole('menu').locator('[role="menuitem"], [role="separator"]').evaluateAll((rows) => rows.map((row) => (row.getAttribute('role') === 'separator' ? '—' : row.textContent))),
          width < 760
            ? ['New step', 'Coach', ROADMAP_VERBS.shareRoadmap, '—', ROADMAP_VERBS.activity, ROADMAP_VERBS.export, 'Move to folderNo folder', ROADMAP_VERBS.settings, ...(fine ? [ROADMAP_VERBS.keyboardShortcuts] : [])]
            : [`${ROADMAP_VERBS.activity}A`, ROADMAP_VERBS.export, 'Move to folderNo folder', ROADMAP_VERBS.settings, ...(fine ? [`${ROADMAP_VERBS.keyboardShortcuts}?`] : [])]);
        await page.keyboard.press('Escape');
        await page.getByRole('menu').waitFor({ state: 'detached' });
        if (width < 760) {
          await pick('share', ROADMAP_VERBS.shareRoadmap);
          const share = page.getByRole('dialog').filter({ hasText: ROADMAP_VERBS.shareRoadmap });
          await share.waitFor();
          await page.keyboard.press('Escape');
          await share.waitFor({ state: 'detached' });
          await backOnMore();
          // Coach tells its own opening, not a verb's.
          await headMore(page)[input]();
          await page.getByRole('menu').getByRole('menuitem', { name: 'Coach', exact: true })[input]();
          const coach = page.getByRole('dialog', { name: 'Coach', exact: true });
          await coach.waitFor();
          await page.keyboard.press('Escape');
          await coach.waitFor({ state: 'detached' });
          await backOnMore();
          assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_opened')), [
            { name: 'roadmap_coach_opened', props: { entry: 'more', frame: 'sheet' } },
          ]);
        }

        await pick('activity', ROADMAP_VERBS.activity);
        await page.locator(width === 744 ? '.st-roadmap-activity-panel' : '.st-activity').waitFor();
        await backOnMore();
        await pick('activity', ROADMAP_VERBS.activity);
        await page.locator(width === 744 ? '.st-roadmap-activity-panel' : '.st-activity').waitFor({ state: 'detached' });
        await backOnMore();

        if (fine) {
          await pick('shortcuts', ROADMAP_VERBS.keyboardShortcuts);
          const shortcuts = page.getByRole('dialog').filter({ hasText: ROADMAP_VERBS.keyboardShortcuts });
          await shortcuts.waitFor();
          await page.keyboard.press('Escape');
          await shortcuts.waitFor({ state: 'detached' });
          await backOnMore();
        }

        const download = page.waitForEvent('download');
        await pick('export', ROADMAP_VERBS.export);
        assert.equal((await download).suggestedFilename(), 'learn-to-sail-5a110000.md');
        await backOnMore();
        assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_export')), [
          { name: 'roadmap_export', props: { outcome: 'done', door: 'more' } },
        ]);

        await pick('settings', ROADMAP_VERBS.settings);
        await page.waitForFunction(() => location.pathname === '/app/settings' && location.hash === '#roadmap');
        assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_verb' && props.door === 'more')),
          verbs.map((verb) => ({ name: 'roadmap_verb', props: { verb, door: 'more', view: 'graph', band: width === 744 ? 'tablet' : 'desktop' } })));
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });

    hostTest(`${label} applies every Sort option in Display exactly once, staying open on each, and Escape restores its trigger`, async () => {
      const { page, errors } = await openHost({ ...options, surface: 'board' });
      try {
        await openMenu(page, 'display', input);
        for (const sort of ['newest', 'oldest', 'roadmap']) {
          const row = page.getByRole('menuitemradio', { name: SORT_LABELS[sort] });
          await row[input]();
          assert.deepEqual([await row.getAttribute('aria-checked'), await page.locator(selectors.display.trigger).getAttribute('aria-expanded')], ['true', 'true']);
        }
        await page.keyboard.press('Escape');
        await returned(page, 'display');
        assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_board_sort')), [
          { name: 'roadmap_board_sort', props: { sort: 'newest' } },
          { name: 'roadmap_board_sort', props: { sort: 'oldest' } },
          { name: 'roadmap_board_sort', props: { sort: 'roadmap' } },
        ]);
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });

    hostTest(`${label} picks from Focus ⌄ without reporting a dismissal`, async () => {
      const { page, errors } = await openHost(options);
      try {
        await openMenu(page, 'next', input);
        await page.locator(selectors.next.popup).locator(selectors.next.item).first()[input]();
        await returned(page, 'next');
        await page.waitForFunction(() => window.revealed.at(-1) === 'wind');
        const band = width < 1024 ? 'tablet' : 'desktop';
        assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_whats_next')), [
          { name: 'roadmap_whats_next', props: { step: 'open', count: '1', band } },
          { name: 'roadmap_whats_next', props: { step: 'pick', count: '1', band } },
        ]);
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });

    hostTest(`${label} dismisses the room's menus outside and keeps inside presses separate from later focus changes`, async () => {
      for (const kind of ['next', 'display']) {
        const { page, errors } = await openHost({ ...options, surface: kind === 'display' ? 'board' : 'tree' });
        const { popup, trigger } = selectors[kind];
        try {
          await openMenu(page, kind, input);
          const inside = page.locator(popup).locator('.st-room-menu-heading').first();
          await inside[input]();
          assert.equal(await page.locator(trigger).getAttribute('aria-expanded'), 'true');
          await page.keyboard.press('Escape');
          await returned(page, kind);

          await openMenu(page, kind, input);
          await inside[input]();
          await page.locator('.st-view-switch-option[aria-checked="true"]').focus();
          await page.locator(popup).waitFor({ state: 'detached' });
          assert.equal(await page.locator('.st-view-switch-option[aria-checked="true"]').evaluate((element) => document.activeElement === element), true);

          await openMenu(page, kind, input);
          await page.locator('.st-roadmap-progress')[input]();
          await page.locator(popup).waitFor({ state: 'detached' });
          assert.equal(await page.locator(trigger).getAttribute('aria-expanded'), 'false');
          if (kind === 'next') {
            const band = width < 1024 ? 'tablet' : 'desktop';
            assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_whats_next')),
              Array.from({ length: 3 }, () => [
                { name: 'roadmap_whats_next', props: { step: 'open', count: '1', band } },
                { name: 'roadmap_whats_next', props: { step: 'close', count: '1', band } },
              ]).flat());
          }
          assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_board_sort')), []);
          assert.deepEqual(errors, []);
        } finally { await page.close(); }
      }
    });
  }

  hostTest(`${browserName}: Tab and Shift+Tab leave each menu at ${width}px without stealing destination focus`, async () => {
    // Safari's Tab reaches only text fields; Option+Tab reaches every control, as Tab does in Chromium.
    const [forward, backward] = browserName === 'webkit' ? ['Alt+Tab', 'Alt+Shift+Tab'] : ['Tab', 'Shift+Tab'];
    for (const kind of ['next', 'display']) {
      for (const key of [forward, backward]) {
        const { page, errors } = await openHost({ browserName, width, surface: kind === 'display' ? 'board' : 'tree' });
        const { popup, item } = selectors[kind];
        try {
          await openMenu(page, kind);
          const items = page.locator(popup).locator(item);
          await (key === forward ? items.last() : items.first()).focus();
          await page.keyboard.press(key);
          if (key === backward) await page.keyboard.press(key);
          await page.locator(popup).waitFor({ state: 'detached' });
          assert.equal(await page.evaluate(() => document.activeElement !== document.body && document.activeElement.isConnected), true);
          assert.equal(await page.evaluate(() => document.activeElement.closest('[role="menu"]') === null), true);
          assert.deepEqual(errors, []);
        } finally { await page.close(); }
      }
    }
  });

  if (browserName === 'webkit') {
    hostTest(`webkit: plain Tab from each menu's last item closes it at ${width}px, wherever focus lands`, async () => {
      for (const kind of ['next', 'display']) {
        const { page, errors } = await openHost({ browserName, width, surface: kind === 'display' ? 'board' : 'tree' });
        const { popup, item } = selectors[kind];
        try {
          await openMenu(page, kind);
          await page.locator(popup).locator(item).last().focus();
          await page.keyboard.press('Tab');
          await page.locator(popup).waitFor({ state: 'detached' });
          assert.equal(await page.evaluate(() => document.activeElement.closest('[role="menu"]') === null), true);
          assert.deepEqual(errors, []);
        } finally { await page.close(); }
      }
    });
  }
}
