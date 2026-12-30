import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from './browserFixture.js';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import { MenuList, RoomMenu } from '/src/products/roadmap/RoomMenu.jsx';

function Host() {
  const [sort, setSort] = useState('roadmap');
  const [kinds, setKinds] = useState([]);
  const toggle = (kind) => setKinds((on) => on.includes(kind) ? on.filter((other) => other !== kind) : [...on, kind]);
  const sections = [
    { id: 'sort', heading: 'Sort', rows: ['roadmap', 'newest'].map((value) => ({
      id: value, role: 'menuitemradio', label: value === 'roadmap' ? 'Roadmap order' : 'Created · newest',
      detail: value === 'roadmap' ? 'Closest to start' : null, checked: sort === value, run: () => setSort(value),
    })) },
    { id: 'kinds', heading: 'Filter by kind', rows: [
      { id: 'build', role: 'menuitemcheckbox', label: 'Build', hue: 'terracotta', checked: kinds.includes('build'), run: () => toggle('build') },
      { id: 'legend', role: 'menuitemcheckbox', label: 'Legend', mark: 'switch', keys: 'L', checked: kinds.includes('legend'), run: () => toggle('legend') },
    ] },
    { id: 'acts', rows: [{ id: 'reset', role: 'menuitem', label: 'Reset', run: () => { window.acted = document.activeElement.textContent; } }] },
  ];
  return React.createElement(React.Fragment, null,
    React.createElement(RoomMenu, { label: 'Display', sections, onOpen: () => { window.opened = (window.opened ?? 0) + 1; },
      opener: (wiring) => React.createElement('button', { type: 'button', ...wiring }, 'Display') }),
    React.createElement('button', { type: 'button' }, 'After'),
    React.createElement('div', { style: { marginTop: 400 } }, React.createElement(MenuList, { label: 'In a sheet', sections })));
}
createRoot(document.getElementById('root')).render(React.createElement(Host));
window.entryReady = true;
`;

let server, browser, safari, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-room-menu-test`,
      plugins: [{ name: 'room-menu-test', enforce: 'pre',
        resolveId(id) { if (id === '/room-menu-entry.js') return '\0room-menu-entry'; },
        load(id) { if (id === '\0room-menu-entry') return entry; },
        configureServer(vite) {
          vite.middlewares.use('/room-menu-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Room menu test</title><div id="root" style="padding: 40px"></div><script type="module" src="/room-menu-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client'] },
      server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../', import.meta.url))] } } });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
    safari = await webkit.launch({ headless: true });
  })();
  return ready;
}
after(async () => {
  await ready?.catch(() => {});
  await browser?.close();
  await safari?.close();
  await server?.close();
});

async function openPage(engine = 'chromium') {
  await start();
  const page = await (engine === 'webkit' ? safari : browser).newPage({ viewport: { width: 800, height: 900 } });
  await page.goto(`${origin}/room-menu-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.getByRole('button', { name: 'Display' }).waitFor();
  // The font that comes late makes the opener a pixel taller, and an open menu that has measured its room moves with it.
  await page.evaluate(() => document.fonts.ready);
  return page;
}

const focused = (page) => page.evaluate(() => document.activeElement.textContent);
const opener = (page) => page.getByRole('button', { name: 'Display' });
const popover = (page) => page.getByRole('menu', { name: 'Display' });
const rows = (menu) => menu.locator('[role^="menuitem"]').evaluateAll((items) => items.map((item) =>
  `${item.getAttribute('role')} ${item.textContent}${item.getAttribute('aria-checked') === 'true' ? ' ✓' : ''}`));

test('Chromium: the room\'s menu reads as named groups of radios, checkboxes and acts, each check said by aria-checked, keys by aria-keyshortcuts', async () => {
  const page = await openPage();
  try {
    await withBrowserErrors(page, async () => {
      assert.deepEqual([await opener(page).getAttribute('aria-haspopup'), await opener(page).getAttribute('aria-expanded')], ['menu', 'false']);
      await opener(page).click();
      const menu = popover(page);
      assert.deepEqual(await rows(menu), [
        'menuitemradio Roadmap orderClosest to start ✓', 'menuitemradio Created · newest',
        'menuitemcheckbox Build', 'menuitemcheckbox LegendL', 'menuitem Reset',
      ]);
      assert.deepEqual(await menu.getByRole('group').evaluateAll((groups) => groups.map((group) => document.getElementById(group.getAttribute('aria-labelledby'))?.textContent ?? null)),
        ['Sort', 'Filter by kind', null]);
      assert.equal(await menu.ariaSnapshot(), [
        '- menu "Display":',
        '  - group "Sort":',
        '    - menuitemradio "Roadmap order Closest to start" [checked]',
        '    - menuitemradio "Created · newest"',
        '  - separator',
        '  - group "Filter by kind":',
        '    - menuitemcheckbox "Build"',
        '    - menuitemcheckbox "Legend"',
        '  - separator',
        '  - group:',
        '    - menuitem "Reset"',
      ].join('\n'), 'each heading names its group once');
      assert.deepEqual([await menu.getByRole('separator').count(), await menu.getByRole('menuitemcheckbox', { name: 'Legend' }).getAttribute('aria-keyshortcuts'),
        await opener(page).getAttribute('aria-expanded'), await focused(page), await page.evaluate(() => window.opened)], [2, 'L', 'true', 'Display', 1]);
    });
  } finally { await page.close(); }
});

test('Chromium: from the keyboard the room\'s menu opens on its first row or its last, the arrows go round, Home and End reach the ends, a choice stays open and an act closes back to the opener', async () => {
  const page = await openPage();
  try {
    await withBrowserErrors(page, async () => {
      await opener(page).focus();
      await page.keyboard.press('Enter');
      assert.equal(await focused(page), 'Roadmap orderClosest to start');
      await page.keyboard.press('ArrowUp');
      assert.equal(await focused(page), 'Reset');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('Enter');
      assert.deepEqual([await rows(popover(page)), await focused(page)], [[
        'menuitemradio Roadmap orderClosest to start', 'menuitemradio Created · newest ✓',
        'menuitemcheckbox Build', 'menuitemcheckbox LegendL', 'menuitem Reset',
      ], 'Created · newest']);
      await page.keyboard.press('End');
      await page.keyboard.press('ArrowUp');
      await page.keyboard.press(' ');
      await page.keyboard.press('Home');
      assert.deepEqual([await popover(page).getByRole('menuitemcheckbox', { name: 'Legend' }).getAttribute('aria-checked'), await focused(page)], ['true', 'Roadmap orderClosest to start']);
      await page.keyboard.press('Escape');
      assert.deepEqual([await popover(page).count(), await focused(page)], [0, 'Display']);
      await page.keyboard.press('ArrowUp');
      assert.equal(await focused(page), 'Reset');
      await page.keyboard.press('Enter');
      assert.deepEqual([await popover(page).count(), await page.evaluate(() => window.acted), await focused(page)], [0, 'Display', 'Display']);
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('Tab');
      assert.deepEqual([await popover(page).count(), await focused(page), await page.evaluate(() => window.opened)], [0, 'After', 3]);
    });
  } finally { await page.close(); }
});

for (const engine of ['chromium', 'webkit']) {
  test(`${engine}: a pointer's opening leaves focus on the opener, so ArrowDown enters the open menu`, async () => {
    const page = await openPage(engine);
    try {
      await withBrowserErrors(page, async () => {
        await opener(page).click();
        await popover(page).waitFor();
        assert.equal(await focused(page), 'Display');
        await page.keyboard.press('ArrowDown');
        assert.equal(await focused(page), 'Roadmap orderClosest to start');
      });
    } finally { await page.close(); }
  });
}

test('Chromium: a press outside closes the room\'s menu where it lands; its rows walk with the arrows inside a sheet as well', async () => {
  const page = await openPage();
  try {
    await withBrowserErrors(page, async () => {
      await opener(page).click();
      await page.getByRole('menuitemcheckbox', { name: 'Build' }).first().click();
      assert.equal(await popover(page).getByRole('menuitemcheckbox', { name: 'Build' }).getAttribute('aria-checked'), 'true');
      await page.mouse.click(700, 200);
      assert.equal(await popover(page).count(), 0);
      const sheet = page.getByRole('menu', { name: 'In a sheet' });
      await sheet.getByRole('menuitemcheckbox', { name: 'Build' }).focus();
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('ArrowDown');
      assert.equal(await focused(page), 'Roadmap orderClosest to start');
    });
  } finally { await page.close(); }
});

test('Chromium: the popover reaches the window\'s edge; a list taller than that scrolls with a faded edge where rows hide, and the keyboard\'s row stays clear of the fade', async () => {
  const page = await openPage();
  try {
    await withBrowserErrors(page, async () => {
      const list = () => popover(page).evaluate(async (menu) => {
        await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        const box = menu.getBoundingClientRect();
        const row = document.activeElement.getBoundingClientRect();
        const fade = parseFloat(getComputedStyle(menu).scrollPaddingTop);
        return {
          scrolls: menu.scrollHeight > menu.clientHeight, hides: menu.dataset.hides ?? null, bottom: Math.round(menu.parentElement.getBoundingClientRect().bottom),
          rowClear: row.top >= box.top + fade - 0.5 || menu.scrollTop === 0 ? row.bottom <= box.bottom - (menu.scrollTop + menu.clientHeight >= menu.scrollHeight - 1 ? 0 : fade) + 0.5 : false,
        };
      });
      await opener(page).focus();
      await page.keyboard.press('Enter');
      const { bottom: _whole, ...roomy } = await list();
      assert.deepEqual(roomy, { scrolls: false, hides: null, rowClear: true });
      await page.keyboard.press('Escape');
      await page.setViewportSize({ width: 800, height: 240 });
      await page.keyboard.press('Enter');
      const tight = await list();
      assert.deepEqual(tight, { scrolls: true, hides: 'below', bottom: 240 - 12, rowClear: true });
      await page.keyboard.press('End');
      assert.deepEqual([await focused(page), await list()], ['Reset', { scrolls: true, hides: 'above', bottom: 228, rowClear: true }]);
      await page.keyboard.press('ArrowUp');
      await page.keyboard.press('ArrowUp');
      assert.deepEqual([await focused(page), (await list()).rowClear], ['Build', true]);
      await page.keyboard.press('Home');
      assert.deepEqual([await focused(page), await list()], ['Roadmap orderClosest to start', { scrolls: true, hides: 'below', bottom: 228, rowClear: true }]);
    });
  } finally { await page.close(); }
});
