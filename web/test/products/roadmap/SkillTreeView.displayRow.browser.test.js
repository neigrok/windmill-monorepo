// The row from 744px with the Board narrowed by kind: chips take only the room the row leaves, the rest fold into +N.
import assert from 'node:assert/strict';
import { hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';

startRoadmapHost();

const KINDS = ['Safety', 'Navigation', 'Seamanship', 'Boat handling', 'Weather and tides', 'Racing tactics'];
const WIDTHS = [1440, 1280, 1000, 744];

// The row as a person sees it: what is whole and inside it, what the chips show and fold, and where the room leaves space.
const readRow = (page) => page.evaluate(() => {
  const row = document.querySelector('.st-roadmap-identity');
  const tools = row.querySelector('.st-roadmap-tools') ?? row;
  const rowStyle = getComputedStyle(row);
  const rowBox = row.getBoundingClientRect();
  const inner = { left: rowBox.left + parseFloat(rowStyle.paddingLeft), right: rowBox.right - parseFloat(rowStyle.paddingRight) };
  const near = (a, b) => Math.abs(a - b) < 0.75;
  const inside = (element) => {
    const box = element.getBoundingClientRect();
    return box.width > 0 && box.left >= inner.left - 0.5 && box.right <= inner.right + 0.5;
  };
  const cut = (element) => [element, ...element.querySelectorAll('*')]
    .some((part) => getComputedStyle(part).textOverflow === 'ellipsis' && part.scrollWidth > part.clientWidth);
  const gap = parseFloat(getComputedStyle(tools).columnGap);
  const list = tools.querySelector('.st-display-chips');
  const chips = list ? [...list.children] : [...tools.querySelectorAll('.st-display-chip')];
  const more = tools.querySelector(':scope > .st-display-more');
  const opener = tools.querySelector('.st-display-open');
  const context = row.querySelector('.st-roadmap-context');
  const chipCut = chips.some((chip) => {
    const box = chip.getBoundingClientRect();
    const room = (list ?? row).getBoundingClientRect();
    return box.left < room.left - 0.5 || box.right > room.right + 0.5 || !inside(chip);
  });
  const folded = more ? Number(more.textContent.replace('+', '')) : 0;
  const ruler = [...tools.querySelectorAll('.st-display-ruler > .st-display-chip')].map((chip) => chip.getBoundingClientRect().width);
  const find = (row.querySelector('.st-board-find, .st-board-find-toggle') ?? opener).getBoundingClientRect();
  const free = find.left - (tools === row ? row.querySelector('.st-view-switch').getBoundingClientRect().right + gap : tools.getBoundingClientRect().left);
  const next = ruler[chips.length];
  const moreWidth = more?.getBoundingClientRect().width ?? 0;
  const nothingFoldedFits = folded === 0 || (folded === 1 ? free + moreWidth < next : free < next + gap);
  const groupStart = (chips[0] ?? more ?? opener).getBoundingClientRect().left;
  return {
    title: inside(context) && !cut(context),
    display: inside(opener) && near(opener.getBoundingClientRect().right, inner.right),
    more: !more || inside(more),
    chipCut,
    counted: chips.length + folded,
    nothingFoldedFits,
    findBesideChips: near(find.right + gap, groupStart),
    shown: chips.length,
    folded,
  };
});

const sideways = (page) => page.evaluate(() => {
  const root = document.querySelector('.st-root');
  const menu = document.querySelector('[role="menu"]').getBoundingClientRect();
  return { root: root.scrollLeft, page: document.scrollingElement.scrollLeft, menuInside: menu.left >= 0 && menu.right <= innerWidth };
});

const settled = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

for (const role of ['owner', 'reader']) {
  hostTest(`Chromium: for ${role === 'owner' ? 'an owner' : 'a reader'} the title, Find and Display ⌄ hold the row with 0 to 6 kinds filtered at 744, 1000, 1280 and 1440; chips take what is left and fold into +N`, async () => {
    const { page, errors } = await openHost({ role, surface: 'board', width: 1440, height: 900, sixKinds: true });
    try {
      const display = page.locator('.st-display-open');
      const cells = [];
      const counts = [];
      for (let filtered = 0; filtered <= KINDS.length; filtered += 1) {
        if (filtered > 0) {
          await page.setViewportSize({ width: 1440, height: 900 });
          await display.click();
          await page.getByRole('menuitemcheckbox', { name: KINDS[filtered - 1], exact: true }).click();
          await page.keyboard.press('Escape');
        }
        for (const width of WIDTHS) {
          await page.setViewportSize({ width, height: 900 });
          await settled(page);
          const { shown, folded, ...row } = await readRow(page);
          counts.push({ width, filtered, shown, folded });
          await display.click();
          await page.getByRole('menu', { name: 'Display' }).waitFor();
          cells.push({ width, filtered, ...row, ...(await sideways(page)) });
          await page.keyboard.press('Escape');
        }
      }
      assert.deepEqual(cells, Array.from({ length: KINDS.length + 1 }, (_none, filtered) => filtered).flatMap((filtered) => WIDTHS.map((width) => ({
        width, filtered, title: true, display: true, more: true, chipCut: false, counted: filtered, nothingFoldedFits: true, findBesideChips: true,
        root: 0, page: 0, menuInside: true,
      }))));
      const at = (width, filtered) => counts.find((count) => count.width === width && count.filtered === filtered);
      assert.deepEqual([at(1440, 1), at(744, 6).shown < 6, at(744, 6).folded > 0, at(1440, 6).shown >= at(744, 6).shown],
        [{ width: 1440, filtered: 1, shown: 1, folded: 0 }, true, true, true]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: a title too long for the row ellipsizes only once every chip has folded, and +N names the kinds it holds and opens Display', async () => {
  const { page, errors } = await openHost({ surface: 'board', width: 744, height: 900, sixKinds: true, longTitle: true });
  try {
    const display = page.locator('.st-display-open');
    for (const kind of KINDS) {
      await display.click();
      await page.getByRole('menuitemcheckbox', { name: kind, exact: true }).click();
      await page.keyboard.press('Escape');
    }
    await settled(page);
    const { title, ...row } = await readRow(page);
    assert.deepEqual(row, {
      display: true, more: true, chipCut: false, counted: 6, nothingFoldedFits: true, findBesideChips: true, shown: 0, folded: 6,
    });
    assert.equal(title, false, 'the long title gives way once no chip is left to fold');
    const more = page.getByRole('button', { name: '6 kinds filtered', exact: true });
    assert.equal(await more.textContent(), '+6');
    await more.click();
    const menu = page.getByRole('menu', { name: 'Display' });
    await menu.waitFor();
    assert.deepEqual(await menu.getByRole('menuitemcheckbox', { checked: true }).allTextContents(), KINDS);
    await page.keyboard.press('Escape');
    assert.equal(await page.evaluate(() => document.activeElement.className), 'st-display-open');
    await page.setViewportSize({ width: 1440, height: 900 });
    await settled(page);
    const wide = await readRow(page);
    const name = await page.locator('.st-roadmap-tools > .st-display-more').getAttribute('aria-label');
    const titleWidth = await page.locator('.st-roadmap-context').evaluate((context) => context.getBoundingClientRect().width);
    assert.deepEqual([titleWidth, wide.shown > 0, name], [480, true, `${wide.folded} more ${wide.folded === 1 ? 'kind' : 'kinds'} filtered`],
      'at 1440 the title keeps the whole of its 480px and the chips take what is left');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: removing a chip hands focus to the chip that takes its place, then to +N, then to Display ⌄', async () => {
  const { page, errors } = await openHost({ surface: 'board', width: 1000, height: 900, sixKinds: true });
  try {
    const display = page.locator('.st-display-open');
    for (const kind of KINDS) {
      await display.click();
      await page.getByRole('menuitemcheckbox', { name: kind, exact: true }).click();
      await page.keyboard.press('Escape');
    }
    await settled(page);
    const focused = () => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent);
    const { shown } = await readRow(page);
    const last = page.locator('.st-display-chips > .st-display-chip').nth(shown - 1);
    const lastName = await last.getAttribute('aria-label');
    await last.focus();
    await page.keyboard.press('Enter');
    await settled(page);
    const after = await readRow(page);
    const taking = await page.locator('.st-display-chips > .st-display-chip').nth(shown - 1).getAttribute('aria-label').catch(() => null);
    assert.notEqual(await focused(), lastName);
    assert.equal(await focused(), after.shown >= shown ? taking : await page.locator('.st-roadmap-tools > .st-display-more').getAttribute('aria-label'));
    while (await page.locator('.st-display-chips > .st-display-chip').count() > 0) {
      await page.locator('.st-display-chips > .st-display-chip').first().focus();
      await page.keyboard.press('Enter');
      await settled(page);
    }
    assert.equal(await page.evaluate(() => document.activeElement.className), 'st-display-open');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: at 1440×900 the Board\'s Display holds Sort and all six kinds whole, with nothing to scroll', async () => {
  const { page, errors } = await openHost({ surface: 'board', width: 1440, height: 900, sixKinds: true });
  try {
    await page.locator('.st-display-open').click();
    assert.deepEqual(await page.getByRole('menu', { name: 'Display' }).evaluate((menu) => {
      const box = menu.getBoundingClientRect();
      const rows = [...menu.querySelectorAll('[role^="menuitem"]')];
      return {
        rows: rows.map((row) => row.querySelector('.st-room-menu-label').textContent),
        whole: rows.every((row) => row.getBoundingClientRect().bottom <= box.bottom),
        scrolls: menu.scrollHeight > menu.clientHeight, hides: menu.dataset.hides ?? null, inWindow: menu.parentElement.getBoundingClientRect().bottom <= innerHeight,
      };
    }), {
      rows: ['Roadmap order', 'Created · newest', 'Created · oldest', 'All', ...KINDS], whole: true, scrolls: false, hides: null, inWindow: true,
    });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
