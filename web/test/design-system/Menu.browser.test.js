import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../products/roadmap/browserFixture.js';

const root = fileURLToPath(new URL('../../', import.meta.url));
// A menu whose rows act as its callers' rows do: one opens a dialog, one does nothing that moves focus, one moves focus
// at once and one a frame later, and one takes the menu away; a hairline stands above the third, and a control stands
// on either side of the menu.
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Menu } from '/src/design-system/core/Menu.jsx';
import { Dialog } from '/src/design-system/feedback/Dialog.jsx';
import '/src/styles/global.css';
const e = React.createElement;
function Fixture() {
  const [dialog, setDialog] = useState(false);
  const [gone, setGone] = useState(false);
  const [place, setPlace] = useState('South');
  const field = () => document.getElementById('field');
  const items = [
    { id: 'dialog', label: 'Open a dialog', run: () => setDialog(true) },
    { id: 'stay', label: 'Change nothing', run: () => {} },
    { id: 'field', label: 'Focus the field', run: () => field().focus(), startsGroup: true },
    { id: 'later', label: 'Focus the field later', run: () => requestAnimationFrame(() => field().focus()) },
    { id: 'gone', label: 'Take the menu away', run: () => setGone(true) },
  ];
  return e(React.Fragment, null,
    e('button', { id: 'before', type: 'button' }, 'Before'),
    !gone && e(Menu, { label: 'More', items }),
    e('input', { id: 'field', 'aria-label': 'Field' }),
    e(Menu, { label: 'Where', items: [
      { id: 'first', label: 'First', run: () => {} },
      { id: 'place', label: 'Place', detail: place, page: ['North', 'South'].map((name) => ({ id: name, label: name, checked: name === place, run: () => setPlace(name) })) },
    ] }),
    e(Dialog, { open: dialog, onClose: () => setDialog(false), title: 'Opened from a row' }, e('button', null, 'Inside')));
}
createRoot(document.getElementById('root')).render(e(Fixture));
`;
let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-menu-test`,
    plugins: [{ name: 'menu-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/menu-entry.js') return '\0menu-entry';
      },
      load(id) {
        if (id === '\0menu-entry') return entry;
      },
      configureServer(vite) {
        vite.middlewares.use('/menu-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><div id="root"></div><script type="module" src="/menu-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] }, server: { host: '127.0.0.1', port: 0 } });
  const listening = once(server.httpServer, 'listening');
  server.httpServer.listen(0, '127.0.0.1');
  await listening;
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
ready.catch(() => {});
after(async () => { await browser?.close(); await server?.close(); });

async function choose(t, row, via, run) {
  await ready;
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/menu-test`);
    const opener = page.getByRole('button', { name: 'More', exact: true });
    await opener.click();
    const item = page.getByRole('menuitem', { name: row, exact: true });
    if (via === 'pointer') await item.click();
    else {
      await item.focus();
      await page.keyboard.press('Enter');
    }
    await page.getByRole('menu').waitFor({ state: 'detached' });
    await run(page);
  });
}
const focused = (page) => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent);

for (const via of ['pointer', 'keyboard']) {
  test(`Chromium: a dialog a row opens from the ${via} gives focus back to the menu's opener as it closes`, async (t) => {
    await choose(t, 'Open a dialog', via, async (page) => {
      const dialog = page.getByRole('dialog', { name: 'Opened from a row' });
      await dialog.waitFor();
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'detached' });
      assert.equal(await focused(page), 'More');
    });
  });

  test(`Chromium: a row from the ${via} that moves no focus leaves it on the opener, and one that moves it, now or a frame later, keeps it where it went`, async (t) => {
    await choose(t, 'Change nothing', via, async (page) => assert.equal(await focused(page), 'More'));
    await choose(t, 'Focus the field', via, async (page) => assert.equal(await focused(page), 'Field'));
    await choose(t, 'Focus the field later', via, async (page) => {
      await page.waitForFunction(() => document.activeElement.id === 'field');
      assert.equal(await focused(page), 'Field');
    });
  });
}

test('Chromium: a row that takes its menu away leaves the page without an error', async (t) => {
  await choose(t, 'Take the menu away', 'pointer', async (page) => {
    assert.deepEqual({ menu: await page.getByRole('button', { name: 'More', exact: true }).count(), focused: await page.evaluate(() => document.activeElement === document.body) },
      { menu: 0, focused: true });
  });
});

const rows = ['Open a dialog', 'Change nothing', 'Focus the field', 'Focus the field later', 'Take the menu away'];

test('Chromium: opened from the keyboard the menu starts on its first row, the arrows go round its rows past the hairline, and Home and End reach its ends', async (t) => {
  await ready;
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/menu-test`);
    const opener = page.getByRole('button', { name: 'More', exact: true });
    const walk = [];
    const at = () => focused(page);
    await opener.focus();
    await page.keyboard.press('Enter');
    walk.push(await at());
    for (const key of ['ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowUp', 'End', 'Home', 'ArrowUp']) {
      await page.keyboard.press(key);
      walk.push(`${key}: ${await at()}`);
    }
    await page.keyboard.press('Escape');
    await page.getByRole('menu').waitFor({ state: 'detached' });
    walk.push(`Escape: ${await at()}`);
    await page.keyboard.press('ArrowDown');
    walk.push(`ArrowDown on the opener: ${await at()}`);
    await page.keyboard.press('Escape');
    await page.keyboard.press('ArrowUp');
    walk.push(`ArrowUp on the opener: ${await at()}`);
    await page.keyboard.press('Escape');
    await opener.click();
    walk.push(`pointer: ${await at()}`);
    assert.deepEqual(walk, [
      rows[0], `ArrowDown: ${rows[1]}`, `ArrowDown: ${rows[2]}`, `ArrowDown: ${rows[3]}`, `ArrowDown: ${rows[4]}`, `ArrowDown: ${rows[0]}`,
      `ArrowUp: ${rows[4]}`, `End: ${rows[4]}`, `Home: ${rows[0]}`, `ArrowUp: ${rows[4]}`,
      'Escape: More', `ArrowDown on the opener: ${rows[0]}`, `ArrowUp on the opener: ${rows[4]}`, 'pointer: More',
    ]);
  });
});

for (const [key, lands] of [['Tab', 'Field'], ['Shift+Tab', 'Before']]) {
  test(`Chromium: ${key} from a row closes the menu and moves on from its opener`, async (t) => {
    await ready;
    const page = await browser.newPage({ reducedMotion: 'reduce' });
    t.after(() => page.close());
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/menu-test`);
      await page.getByRole('button', { name: 'More', exact: true }).focus();
      await page.keyboard.press('Enter');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press(key);
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.deepEqual({ focused: await focused(page), ran: await page.getByRole('dialog').count() }, { focused: lands, ran: 0 });
    });
  });
}

test('Chromium: a row with a page opens its choices in the list’s place on the one it holds, ← and Escape lead back to the row, and a choice closes the menu', async (t) => {
  await ready;
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/menu-test`);
    const list = () => page.getByRole('menu').evaluate((menu) => [menu.innerText.split('\n').filter(Boolean), document.activeElement.innerText.split('\n')[0]]);
    await page.getByRole('button', { name: 'Where', exact: true }).focus();
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('Enter');
    const opened = await list();
    await page.keyboard.press('ArrowLeft');
    const back = await list();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Escape');
    const escaped = await list();
    await page.keyboard.press('Enter');
    await page.getByRole('menuitemradio', { name: 'North' }).click();
    await page.getByRole('menu').waitFor({ state: 'detached' });
    const closed = await focused(page);
    await page.keyboard.press('ArrowDown');
    assert.deepEqual({ opened, back, escaped, closed, chosen: await list() }, {
      opened: [['Place', 'North', 'South'], 'South'],
      back: [['First', 'Place', 'South'], 'Place'],
      escaped: [['First', 'Place', 'South'], 'Place'],
      closed: 'Where',
      chosen: [['First', 'Place', 'North'], 'First'],
    });
  });
});
