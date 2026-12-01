import test from 'node:test';
import assert from 'node:assert/strict';
import { GUIDE, guideRow, hostGuideSurfaces, open } from './guideSurfacesHost.js';

hostGuideSurfaces({ cache: 'guide-entry-appearance-test' });

const PARENTS = [{ treeId: 'life', title: 'My life', text: 'Life guide' }, { treeId: 'year', title: 'My year', text: 'Year guide' }];

test('the owner\'s guide row at the foot of the title menu says each state as I.12 draws it at every wide band and theme', async () => {
  for (const width of [744, 1024, 1440]) for (const theme of ['light', 'dark']) {
    for (const [state, options, expected] of [
      ['own', { guide: GUIDE }, { label: 'Guide: One step a week.', title: 'Guide', detail: 'One step a week.', height: 48 }],
      ['parents', { above: PARENTS }, { label: 'Guide · 2 guides from above', title: 'Guide', detail: '2 guides from above', height: 48 }],
      ['both', { guide: GUIDE, above: PARENTS }, { label: 'Guide: One step a week. · 2 guides from above', title: 'Guide', detail: '+2 above · One step a week.', height: 48 }],
      ['unknown', { aboveUnread: true }, { label: 'Guide · parent status unknown', title: 'Guide', detail: null, height: 36 }],
      ['own-unknown', { guide: GUIDE, aboveUnread: true }, { label: 'Guide · parent status unknown', title: 'Guide', detail: '? · One step a week.', height: 48 }],
      ['empty', {}, { label: 'Add guide', title: 'Add guide', detail: null, height: 36 }],
    ]) {
      const page = await open({ ...options, band: width < 1024 ? 'tablet' : 'desktop' }, { width, height: 960, reducedMotion: 'reduce' });
      try {
        await page.evaluate((value) => { document.documentElement.setAttribute('data-brand', 'roadmap'); document.documentElement.setAttribute('data-theme', value); }, theme);
        await page.evaluate(() => document.fonts.ready);
        const row = await guideRow(page);
        const actual = await row.evaluate((button) => {
          const menu = button.closest('[role="menu"]').getBoundingClientRect();
          const box = button.getBoundingClientRect();
          const icon = button.querySelector('svg');
          const detail = button.querySelector('.st-guide-menu-row-detail');
          return {
            label: button.getAttribute('aria-label'),
            role: button.getAttribute('role'),
            title: button.querySelector('.st-guide-menu-row-title').textContent,
            detail: detail?.textContent ?? null,
            height: box.height,
            inset: [box.left - menu.left, menu.right - box.right, menu.bottom - box.bottom],
            radius: getComputedStyle(button).borderRadius,
            icon: [icon.getAttribute('class'), icon.getBoundingClientRect().width],
            fonts: [`${getComputedStyle(button.querySelector('.st-guide-menu-row-title')).fontWeight} ${getComputedStyle(button.querySelector('.st-guide-menu-row-title')).fontSize}`,
              detail && getComputedStyle(detail).fontSize],
          };
        });
        assert.deepEqual(actual, {
          label: expected.label, role: 'menuitem', title: expected.title, detail: expected.detail, height: expected.height,
          inset: [7, 7, 7], radius: '6px', icon: ['lucide lucide-book-open', 16], fonts: ['400 14px', expected.detail ? '12px' : null],
        }, `${width} ${theme} ${state}`);
        if (process.env.GUIDE_ARTIFACT_DIR && width === 1440 && ['own', 'empty'].includes(state)) {
          const menu = await page.getByRole('menu').boundingBox();
          await page.screenshot({ path: `${process.env.GUIDE_ARTIFACT_DIR}/title-menu-${state === 'own' ? 'guide-written' : 'add-guide'}-${theme}.png`,
            clip: { x: 0, y: 0, width: menu.x + menu.width + 40, height: menu.y + menu.height + 40 } });
        }
      } finally { await page.close(); }
    }
  }
});

test('a reader\'s Guide icon stands after the title from 744px as I.11 draws it, and not at all without a written guide', async () => {
  for (const width of [744, 1024, 1440]) for (const theme of ['light', 'dark']) {
    for (const written of [true, false]) {
      const page = await open({ guide: written ? GUIDE : '', role: 'reader', band: width < 1024 ? 'tablet' : 'desktop' }, { width, height: 960, reducedMotion: 'reduce' });
      try {
        await page.evaluate((value) => { document.documentElement.setAttribute('data-brand', 'roadmap'); document.documentElement.setAttribute('data-theme', value); }, theme);
        const icon = page.locator('.st-guide-icon');
        if (!written) {
          assert.equal(await icon.count(), 0, `${width} ${theme}`);
          continue;
        }
        assert.deepEqual(await icon.evaluate((button) => {
          const box = button.getBoundingClientRect();
          const row = button.closest('.st-roadmap-identity').getBoundingClientRect();
          const glyph = button.querySelector('svg');
          return { label: button.getAttribute('aria-label'), size: [box.width, box.height], radius: getComputedStyle(button).borderRadius,
            insideRow: box.top >= row.top && box.bottom <= row.bottom, glyph: [glyph.getAttribute('class'), glyph.getBoundingClientRect().width] };
        }), { label: 'Guide', size: [32, 32], radius: '999px', insideRow: true, glyph: ['lucide lucide-book-open', 16] }, `${width} ${theme}`);
        if (process.env.GUIDE_ARTIFACT_DIR && width === 1440) {
          await icon.hover();
          await page.getByRole('tooltip').waitFor();
          const box = await icon.boundingBox();
          await page.screenshot({ path: `${process.env.GUIDE_ARTIFACT_DIR}/visitor-guide-icon-${theme}.png`, clip: { x: 0, y: 0, width: box.x + 240, height: box.y + box.height + 60 } });
        }
      } finally { await page.close(); }
    }
  }
});
