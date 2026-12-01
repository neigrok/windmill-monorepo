import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../products/roadmap/browserFixture.js';

const root = fileURLToPath(new URL('../../', import.meta.url));
// A menu whose rows act as its callers' rows do: one opens a dialog, one does nothing that moves focus, one moves focus
// at once and one a frame later, and one takes the menu away.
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
  const field = () => document.getElementById('field');
  const items = [
    { id: 'dialog', label: 'Open a dialog', run: () => setDialog(true) },
    { id: 'stay', label: 'Change nothing', run: () => {} },
    { id: 'field', label: 'Focus the field', run: () => field().focus() },
    { id: 'later', label: 'Focus the field later', run: () => requestAnimationFrame(() => field().focus()) },
    { id: 'gone', label: 'Take the menu away', run: () => setGone(true) },
  ];
  return e(React.Fragment, null,
    !gone && e(Menu, { label: 'More', items }),
    e('input', { id: 'field', 'aria-label': 'Field' }),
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
