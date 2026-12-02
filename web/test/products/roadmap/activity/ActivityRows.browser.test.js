import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../browserFixture.js';
import { ACTIVITY, LABELS } from '../../../../src/products/roadmap/copy.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';
import { ActivitySheet } from '/src/products/roadmap/activity/ActivityRows.jsx';
const root = createRoot(document.getElementById('root'));
window.mount = (options = {}) => {
  window.dismissed = [];
  window.opened = [];
  const groups = options.empty ? [] : [{ label: 'Today', events: [
    { id: 'completed', actor: 'You', verb: 'completed', nodeId: 'wind', label: 'Read the wind', kind: 'sky', at: 0 },
    { id: 'removed', actor: 'You', verb: 'removed', nodeId: 'removed', label: 'An old step', kind: 'sky', at: 0 },
  ] }];
  const nodesById = new Map([['wind', { id: 'wind', label: 'Read the wind', color: 'sky' }]]);
  function Room() {
    const [open, setOpen] = useState(false);
    const close = (via) => {
      window.dismissed.push(via);
      flushSync(() => setOpen(false));
      document.getElementById('more').focus();
    };
    return React.createElement(React.Fragment, null,
      React.createElement('button', { id: 'more', onClick: () => setOpen(true) }, 'More actions'),
      open && React.createElement(ActivitySheet, { groups, nodesById, onClose: close, onOpenStep: (id) => {
        window.opened.push(id);
        flushSync(() => setOpen(false));
      } }));
  }
  root.render(React.createElement(Room));
};
window.entryReady = true;
`;
let server, browser, origin;
let ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-activity-sheet-test`,
      plugins: [{ name: 'activity-sheet-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/activity-sheet-entry.js') return '\0activity-sheet-entry';
        },
        load(id) {
          if (id === '\0activity-sheet-entry') return entry;
        },
        configureServer(vite) {
          vite.middlewares.use('/activity-sheet-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Activity sheet test</title><div id="root"></div><script type="module" src="/activity-sheet-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
      server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
  })();
  return ready;
}
after(async () => {
  await browser?.close();
  await server?.close();
});

async function open(options = {}, width = 390, theme = 'light') {
  await start();
  const page = await browser.newPage({ viewport: { width, height: 844 } });
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/activity-sheet-test`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate(([options, theme]) => { document.documentElement.dataset.theme = theme; window.mount(options); }, [options, theme]);
    await page.locator('#more').click();
    await page.getByRole('dialog', { name: ACTIVITY.heading, exact: true }).waitFor();
  });
  return page;
}

for (const width of [320, 390]) {
  for (const theme of ['light', 'dark']) {
    for (const empty of [false, true]) {
      test(`Chromium: the phone's ${empty ? 'empty ' : ''}Activity ${width} ${theme} stands at the approved height and closes back to its opener`, async () => {
        const page = await open({ empty }, width, theme);
        try {
          await withBrowserErrors(page, async () => {
            const activity = page.getByRole('dialog', { name: ACTIVITY.heading, exact: true });
            assert.deepEqual(await activity.evaluate((dialog) => ({
              height: dialog.getBoundingClientRect().height,
              top: dialog.getBoundingClientRect().top,
              fits: dialog.scrollWidth <= dialog.clientWidth,
              modal: dialog.getAttribute('aria-modal'),
              focused: document.activeElement.getAttribute('aria-label'),
              scroller: getComputedStyle(dialog.querySelector('.st-activity-sheet-rows')).overflowY,
            })), { height: 611, top: 233, fits: true, modal: 'true', focused: LABELS.close, scroller: 'auto' });
            if (empty) assert.equal(await activity.getByText(ACTIVITY.empty, { exact: true }).count(), 1);
            else {
              assert.equal(await activity.getByRole('button').filter({ hasText: 'Read the wind' }).count(), 1);
              assert.equal(await activity.getByRole('button').filter({ hasText: 'An old step' }).count(), 0);
              assert.equal(await activity.getByText('An old step', { exact: true }).count(), 1);
            }
            await page.keyboard.press('Escape');
            await activity.waitFor({ state: 'detached' });
            await page.locator('#more').click();
            await page.locator('.st-board-sheet-scrim').click({ position: { x: 10, y: 10 } });
            await activity.waitFor({ state: 'detached' });
            await page.locator('#more').click();
            await activity.getByRole('button', { name: LABELS.close, exact: true }).click();
            await activity.waitFor({ state: 'detached' });
            assert.deepEqual(await page.evaluate(() => ({ dismissed: window.dismissed, opened: window.opened, focused: document.activeElement.id })),
              { dismissed: ['escape', 'scrim', 'close'], opened: [], focused: 'more' });
          });
        } finally { await page.close(); }
      });
    }
  }
}

test('Chromium: an Activity row hands its step on, and the sheet leaves with it', async () => {
  const page = await open();
  try {
    await withBrowserErrors(page, async () => {
      const activity = page.getByRole('dialog', { name: ACTIVITY.heading, exact: true });
      await activity.getByRole('button').filter({ hasText: 'Read the wind' }).click();
      await activity.waitFor({ state: 'detached' });
      assert.deepEqual(await page.evaluate(() => ({ dismissed: window.dismissed, opened: window.opened })), { dismissed: [], opened: ['wind'] });
    });
  } finally { await page.close(); }
});
