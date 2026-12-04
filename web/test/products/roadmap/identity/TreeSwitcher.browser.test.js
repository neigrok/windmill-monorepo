import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createTreeSwitcherHost, openMenu } from './treeSwitcherHost.js';

const { withSwitcher, close } = createTreeSwitcherHost('interactions');
after(close);

// The title menu read top to bottom as I.12 draws it: its rows and hairlines in order, the frame, a roadmap's row and the
// glyphs that lead New roadmap and Planted in public.
const titleMenu = (page) => page.getByRole('menu').evaluate((menu) => {
  const resolved = (token) => {
    const probe = document.createElement('span');
    probe.style.color = `var(${token})`;
    document.body.append(probe);
    const value = getComputedStyle(probe).color;
    probe.remove();
    return value;
  };
  const style = getComputedStyle(menu);
  const [current, other] = menu.querySelectorAll('.st-switcher-row');
  const [name, meta] = current.querySelectorAll('span > span');
  const font = (element) => `${getComputedStyle(element).fontWeight} ${getComputedStyle(element).fontSize}/${getComputedStyle(element).lineHeight}`;
  return {
    label: menu.firstElementChild.textContent,
    parts: [...menu.querySelectorAll('[role="menuitem"], [role="separator"]')].map((part) => (part.getAttribute('role') === 'separator'
      ? '—' : part.getAttribute('aria-label') ?? part.textContent)),
    frame: { width: menu.getBoundingClientRect().width, radius: style.borderRadius, padding: style.padding, edge: [style.borderTopWidth, style.borderTopColor === resolved('--border-default')] },
    row: { radius: getComputedStyle(current).borderRadius, name: font(name), meta: font(meta), height: current.getBoundingClientRect().height,
      current: getComputedStyle(current).backgroundColor === resolved('--surface-hover'), other: getComputedStyle(other).backgroundColor,
      check: getComputedStyle(current.querySelector('.lucide-check')).color === resolved('--color-brand') },
    glyphs: [...menu.querySelectorAll('button[role="menuitem"] > svg')].map((glyph) => glyph.getAttribute('class')),
  };
});

test('Chromium: the title menu reads as I.12 draws it, its guide last after a hairline, and choosing the guide closes the menu', async () => {
  const rows = [
    { id: 'sail', title: 'Learn to sail', origin: 'server', done: 16, total: 45 },
    { id: 'run', title: 'Run a 10k', origin: 'server', done: 2, total: 4 },
  ];
  const drawn = (parts) => ({
    label: 'YOURS', parts,
    frame: { width: 320, radius: '12px', padding: '6px', edge: ['1px', true] },
    row: { radius: '6px', name: '400 14px/20px', meta: '400 12px/16px', height: 48, current: true, other: 'rgba(0, 0, 0, 0)', check: true },
    glyphs: ['lucide lucide-plus', 'lucide lucide-globe'],
  });
  const roadmaps = ['Learn to sail16 of 45 · synced', 'Run a 10k2 of 4 · synced', '—', 'New roadmap', 'Browse trees planted in public'];
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    await page.getByRole('menuitem').filter({ hasText: 'Run a 10k' }).waitFor();
    assert.deepEqual(await titleMenu(page), drawn([...roadmaps, '—', 'Add guide']));
    await page.locator('#guide-row').click();
    await page.getByRole('menu').waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => [window.guideOpened, window.events]), [1, [{ name: 'roadmap_sheet', props: { step: 'open', door: 'switcher' } }]]);
  }, { guide: 'Add guide' });
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    await page.getByRole('menuitem').filter({ hasText: 'Run a 10k' }).waitFor();
    assert.deepEqual(await titleMenu(page), drawn(roadmaps));
  });
});

for (const engine of ['Chromium', 'WebKit']) {
  test(`${engine}: a long title menu ends 16px above the window's edge and scrolls to its last row`, async () => {
    const rows = Array.from({ length: 40 }, (_, index) => ({ id: `tree-${index}`, title: `Roadmap ${index + 1}`, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.getByRole('menuitem').filter({ hasText: 'Roadmap 40' }).waitFor();
      const fit = () => page.getByRole('menu').evaluate((menu) => {
        const box = menu.getBoundingClientRect();
        const visible = (element) => {
          const rect = element.getBoundingClientRect();
          return rect.top >= box.top && rect.bottom <= box.bottom && rect.bottom <= innerHeight;
        };
        return {
          gap: innerHeight - Math.round(box.bottom),
          scrolls: menu.scrollHeight > menu.clientHeight,
          atEnd: Math.ceil(menu.scrollTop + menu.clientHeight) >= menu.scrollHeight,
          heights: [...new Set([...menu.querySelectorAll('.st-switcher-row')].map((row) => row.getBoundingClientRect().height))],
          last: visible([...menu.querySelectorAll('.st-switcher-row')].at(-1)),
          guide: visible(menu.querySelector('#guide-row')),
        };
      });
      assert.deepEqual(await fit(), { gap: 16, scrolls: true, atEnd: false, heights: [48], last: false, guide: false });
      await page.getByRole('menu').hover();
      await page.mouse.wheel(0, 5000);
      await page.waitForFunction(() => {
        const menu = document.querySelector('[role="menu"]');
        return Math.ceil(menu.scrollTop + menu.clientHeight) >= menu.scrollHeight;
      });
      assert.deepEqual(await fit(), { gap: 16, scrolls: true, atEnd: true, heights: [48], last: true, guide: true });
      await page.setViewportSize({ width: 1440, height: 480 });
      await page.waitForFunction(() => innerHeight - Math.round(document.querySelector('[role="menu"]').getBoundingClientRect().bottom) === 16);
      assert.deepEqual((({ gap, scrolls, heights }) => ({ gap, scrolls, heights }))(await fit()), { gap: 16, scrolls: true, heights: [48] });
    }, { engine, height: 600, guide: 'Add guide' });
  });

  test(`${engine}: tablet touch exposes 44px switcher actions before hover`, async () => {
    await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
      await page.locator('#fixture [aria-haspopup="menu"]').tap();
      const rename = page.getByRole('button', { name: 'Rename Learn to sail' });
      await rename.waitFor();
      assert.deepEqual(await rename.evaluate((button) => ({
        coarse: matchMedia('(pointer: coarse)').matches,
        opacity: getComputedStyle(button.parentElement).opacity,
        pointerEvents: getComputedStyle(button).pointerEvents,
        width: button.getBoundingClientRect().width,
        height: button.getBoundingClientRect().height,
      })), { coarse: true, opacity: '1', pointerEvents: 'auto', width: 44, height: 44 });
    }, { engine, width: 744, touch: true });
  });

  test(`${engine}: keyboard focus reveals the switcher actions without hover`, async () => {
    await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
      await page.locator('#fixture [aria-haspopup="menu"]').focus();
      await page.keyboard.press('Enter');
      await page.getByRole('menuitem').first().waitFor();
      await page.keyboard.press(engine === 'WebKit' ? 'Alt+Tab' : 'Tab');
      await page.keyboard.press(engine === 'WebKit' ? 'Alt+Tab' : 'Tab');
      const rename = page.getByRole('button', { name: 'Rename Learn to sail' });
      await page.waitForFunction(() => getComputedStyle(document.activeElement.parentElement).opacity === '1');
      assert.deepEqual(await rename.evaluate((button) => ({
        focused: document.activeElement === button,
        opacity: getComputedStyle(button.parentElement).opacity,
        pointerEvents: getComputedStyle(button).pointerEvents,
        outline: getComputedStyle(button).outlineStyle,
      })), { focused: true, opacity: '1', pointerEvents: 'auto', outline: 'solid' });
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-keyboard-focus.png` });
    }, { engine, width: 744 });
  });

  test(`${engine}: tablet actions keep titles clear, hit their full targets, and respect row permissions`, async () => {
    const title = 'A very long roadmap title that must leave both row actions available';
    for (const width of [744, 834, 1023]) {
      await withSwitcher([
        { id: 'sail', title: 'Learn to sail', origin: 'server' },
        { id: 'long', title, origin: 'server' },
        { id: 'device', title: 'Device roadmap', origin: 'device', claimed: false },
        { id: 'claimed', title: 'Claimed roadmap', origin: 'device', claimed: true },
        { id: 'readonly', title: 'Read only roadmap' },
      ], async (page) => {
        await page.locator('#fixture [aria-haspopup="menu"]').tap();
        await page.getByRole('button', { name: `Rename ${title}` }).waitFor();
        assert.deepEqual(await page.locator('.st-switcher-actions button').evaluateAll((buttons) => buttons.map((button) => {
          const { x, y, width, height } = button.getBoundingClientRect();
          return {
            name: button.getAttribute('aria-label'), width, height,
            edges: [[2, height / 2], [width - 2, height / 2], [width / 2, 2], [width / 2, height - 2]]
              .every(([dx, dy]) => button.contains(document.elementFromPoint(x + dx, y + dy))),
          };
        })), ['Learn to sail', title, 'Device roadmap'].flatMap((name) => ['Rename', 'Delete'].map((action) => ({ name: `${action} ${name}`, width: 44, height: 44, edges: true }))));
        const longRow = page.getByRole('menuitem').filter({ hasText: title });
        assert.deepEqual(await longRow.evaluate((row) => {
          const name = row.querySelector('[title]');
          return { truncated: name.scrollWidth > name.clientWidth, clear: name.getBoundingClientRect().right < row.querySelector('button').getBoundingClientRect().left };
        }), { truncated: true, clear: true });
        if (process.env.WM_SWITCHER_SCREENSHOTS && width === 744) {
          await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-touch-light.png` });
          await page.evaluate(() => {
            document.documentElement.setAttribute('data-brand', 'roadmap');
            document.documentElement.setAttribute('data-theme', 'dark');
          });
          await page.waitForFunction(() => getComputedStyle(document.querySelector('[role="menu"]')).backgroundColor === 'rgb(23, 23, 25)');
          await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-touch-dark.png` });
        }
        assert.deepEqual(await page.evaluate(() => ({ renames: window.renames ?? [], deletes: window.deletes ?? [], hash: location.hash })), { renames: [], deletes: [], hash: '' });
      }, { engine, width, touch: true });
    }
  });

  test(`${engine}: rename and delete cancellation restore the row action before outer Escape closes`, async () => {
    await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
      const tab = engine === 'WebKit' ? 'Alt+Tab' : 'Tab';
      const trigger = page.locator('#fixture [aria-haspopup="menu"]');
      await trigger.focus();
      await page.keyboard.press('Enter');
      await page.getByRole('menuitem').first().waitFor();
      await page.keyboard.press(tab);
      await page.keyboard.press(tab);
      await page.keyboard.press('Enter');
      const input = page.getByRole('textbox', { name: 'Tree name' });
      await input.waitFor();
      assert.deepEqual(await input.evaluate((field) => ({ focused: document.activeElement === field, start: field.selectionStart, end: field.selectionEnd })), { focused: true, start: 0, end: 13 });
      await input.fill('Cancelled title');
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-rename.png` });
      await page.keyboard.press('Escape');
      assert.equal(await page.getByRole('button', { name: 'Rename Learn to sail' }).evaluate((button) => document.activeElement === button), true);
      await page.keyboard.press(tab);
      await page.keyboard.press('Enter');
      assert.equal(await page.getByRole('button', { name: 'Delete', exact: true }).evaluate((button) => document.activeElement === button), true);
      assert.deepEqual(await page.locator('.st-switcher-confirm-actions button').evaluateAll((buttons) => buttons.map((button) => ({ name: button.textContent, width: button.getBoundingClientRect().width, height: button.getBoundingClientRect().height }))), [{ name: 'Delete', width: 84, height: 44 }, { name: 'Keep', width: 84, height: 44 }]);
      assert.equal(await page.getByRole('menuitem').first().textContent(), 'Delete Learn to sail? This can’t be undoneDeleteKeep');
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-delete-confirmation.png` });
      await page.keyboard.press(tab);
      await page.keyboard.press('Enter');
      const del = page.getByRole('button', { name: 'Delete Learn to sail' });
      assert.equal(await del.evaluate((button) => document.activeElement === button), true);
      await page.keyboard.press('Enter');
      await page.getByRole('button', { name: 'Keep' }).waitFor();
      await page.keyboard.press('Escape');
      assert.equal(await del.evaluate((button) => document.activeElement === button), true);
      assert.deepEqual(await page.evaluate(() => ({ renames: window.renames ?? [], deletes: window.deletes ?? [], hash: location.hash, events: window.events })), {
        renames: [], deletes: [], hash: '', events: [{ name: 'roadmap_sheet', props: { step: 'open', door: 'switcher' } }],
      });
      await page.keyboard.press('Escape');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.equal(await trigger.evaluate((button) => document.activeElement === button), true);
    }, { engine, width: 834 });
  });

  test(`${engine}: fine pointer reveal and existing desktop and phone action sizes stay intact`, async () => {
    for (const width of [743, 744, 1024, 1440]) {
      await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
        await openMenu(page);
        const actions = page.locator('.st-switcher-actions');
        await actions.waitFor();
        assert.equal(await actions.evaluate((element) => getComputedStyle(element).opacity), '0');
        await page.getByRole('menuitem').first().hover();
        await page.waitForFunction(() => getComputedStyle(document.querySelector('.st-switcher-actions')).opacity === '1');
        assert.deepEqual(await page.getByRole('button', { name: 'Rename Learn to sail' }).evaluate((button) => ({ width: button.getBoundingClientRect().width, height: button.getBoundingClientRect().height })), { width: width === 744 ? 44 : 22, height: width === 744 ? 44 : 22 });
        await page.locator('#blank').hover();
        await page.waitForFunction(() => getComputedStyle(document.querySelector('.st-switcher-actions')).opacity === '0');
      }, { engine, width });
    }
  });

  test(`${engine}: row click and double click retain navigation and rename without an action activating the row`, async () => {
    await withSwitcher([{ id: 'other', title: 'Another roadmap', origin: 'server' }], async (page) => {
      await openMenu(page);
      const row = page.getByRole('menuitem').filter({ hasText: 'Another roadmap' });
      await row.locator('[title]').dblclick();
      await page.getByRole('textbox', { name: 'Tree name' }).waitFor();
      await page.waitForTimeout(250);
      assert.equal(await page.evaluate(() => location.hash), '');
      await page.keyboard.press('Escape');
      await row.locator('[title]').click();
      await page.getByRole('button', { name: 'Delete Another roadmap' }).click();
      await page.waitForTimeout(250);
      assert.equal(await page.getByRole('button', { name: 'Keep' }).count(), 1);
      assert.equal(await page.evaluate(() => location.hash), '');
      await page.getByRole('button', { name: 'Keep' }).click();
      await row.locator('[title]').click();
      await page.waitForFunction(() => location.hash === '#/app/other');
      assert.deepEqual(await page.evaluate(() => ({ renames: window.renames ?? [], deletes: window.deletes ?? [], events: window.events })), {
        renames: [], deletes: [], events: ['open', 'switch'].map((step) => ({ name: 'roadmap_sheet', props: { step, door: 'switcher' } })),
      });
    }, { engine, width: 834 });
  });
}

for (const via of ['blank', 'escape']) {
  test(`Chromium: the identity TreeSwitcher returns focus on ${via} dismissal`, async () => {
    await withSwitcher([], async (page) => {
      const trigger = page.locator('#fixture [aria-haspopup="menu"]');
      await openMenu(page);
      const open = await trigger.evaluate((button) => ({
        fill: getComputedStyle(button).backgroundColor,
        gap: document.querySelector('[role="menu"]').getBoundingClientRect().top - button.getBoundingClientRect().bottom,
        left: document.querySelector('[role="menu"]').getBoundingClientRect().left - button.getBoundingClientRect().left,
      }));
      await page.getByRole('menuitem').first().focus();
      if (via === 'blank') await page.locator('#blank').click();
      if (via === 'escape') await page.keyboard.press('Escape');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      // The title as I.01 and I.12 draw it: 20px semibold in a 32px pill with a 16px chevron, filled while its menu stands
      // 6px beneath it, flush with its left edge.
      assert.deepEqual(await trigger.evaluate((button, open) => {
        const style = getComputedStyle(button);
        const probe = document.createElement('i');
        probe.style.color = 'var(--surface-hover)';
        document.body.append(probe);
        const hover = getComputedStyle(probe).color;
        probe.remove();
        return {
          focused: document.activeElement === button,
          expanded: button.getAttribute('aria-expanded'),
          height: button.getBoundingClientRect().height,
          font: `${style.fontWeight} ${style.fontSize}/${style.lineHeight}`,
          radius: style.borderTopLeftRadius,
          resting: style.backgroundColor,
          open: { fill: open.fill === hover, gap: open.gap, left: open.left },
          caret: button.querySelector('svg').getBoundingClientRect().width,
        };
      }, open), { focused: true, expanded: 'false', height: 32, font: '600 20px/28px', radius: '999px', resting: 'rgba(0, 0, 0, 0)', open: { fill: true, gap: 6, left: 0 }, caret: 16 });
    });
  });
}
