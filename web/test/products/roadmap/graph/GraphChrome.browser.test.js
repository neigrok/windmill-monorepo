import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { beacon, roomPage, withBrowserErrors } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';
import { GraphChrome } from '/src/products/roadmap/graph/GraphChrome.jsx';
import { Board } from '/src/products/roadmap/board/Board.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';

window.openCamera = (band, steps) => {
  const nodes = [
    { id: 'wind', label: 'Read the wind', color: 'sky', prerequisites: [] },
    { id: 'bowline', label: 'Tie a bowline', color: 'olive', prerequisites: [] },
    { id: 'dock', label: 'Leave the dock', color: 'terracotta', prerequisites: ['wind'] },
    ...Array.from({ length: steps }, (_, index) => ({ id: 'extra-' + index, label: 'Practice ' + index, color: 'gold', prerequisites: [] })),
  ];
  const upNext = new Board(new SkillTree({ id: 'sail', title: 'Learn to sail', nodes }), { completed: new Set() }).upNext;
  const next = { count: upNext.count, cards: upNext.cards, onOpen: (id) => { (window.opened ??= []).push([id, document.activeElement.getAttribute('aria-label')]); } };
  createRoot(document.getElementById('root')).render(React.createElement('div', { className: 'st-root', style: { position: 'relative', height: '100vh' } },
    React.createElement(GraphChrome, { band, next, onFocus: () => { window.focused = (window.focused ?? 0) + 1; }, onShowAll: () => {}, onZoomIn: () => {}, onZoomOut: () => {} })));
};
window.entryReady = true;
`;

let server, browser, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-graph-chrome-test`,
      plugins: [{ name: 'graph-chrome-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/graph-chrome-entry.js') return '\0graph-chrome-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0graph-chrome-beacon';
        },
        load(id) {
          if (id === '\0graph-chrome-entry') return entry;
          if (id === '\0graph-chrome-beacon') return beacon;
        },
        configureServer(vite) {
          vite.middlewares.use('/graph-chrome-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end(`<!doctype html><meta name="viewport" content="width=device-width"><title>Graph chrome test</title>${roomPage}<div id="root"></div><script type="module" src="/graph-chrome-entry.js"></script>`);
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client'] },
      server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
  })();
  return ready;
}
after(async () => {
  await ready?.catch(() => {});
  await browser?.close();
  await server?.close();
});

async function openCamera({ band, width, height = 900, steps = 0 }) {
  await start();
  const page = await browser.newPage({ viewport: { width, height } });
  await page.goto(`${origin}/graph-chrome-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate(([band, steps]) => openCamera(band, steps), [band, steps]);
  await page.locator('.st-graph-camera').waitFor();
  await page.evaluate(() => Promise.all(document.getAnimations().map((animation) => animation.finished)));
  return page;
}

const told = (page) => page.evaluate(() => (window.events ?? []).filter(({ name }) => name === 'roadmap_whats_next').map(({ props }) => props.step + ' ' + props.count + ' ' + props.band));
const more = (page) => page.getByRole('button', { name: 'Up next steps' });

test('Chromium: Focus ⌄ from 744px — Focus frames, ⌄ drops the up-next steps above the camera with their dots and reasons, a pick glides there and hands focus back to ⌄ (I.08)', async () => {
  const page = await openCamera({ band: 'desktop', width: 1440 });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Focus' }).click();
      await more(page).click();
      const menu = page.getByRole('menu', { name: 'Up next steps' });
      assert.deepEqual(await menu.evaluate((list) => ({
        heading: list.querySelector('.st-room-menu-heading').textContent,
        rows: [...list.querySelectorAll('[role="menuitem"]')].map((row) => [row.textContent, Boolean(row.querySelector('.st-room-menu-dot'))]),
        above: list.getBoundingClientRect().bottom <= document.querySelector('.st-graph-camera').getBoundingClientRect().top,
      })), { heading: '2 up next', rows: [['Read the windUnlocks Leave the dock', true], ['Tie a bowline', true]], above: true });
      await menu.getByRole('menuitem', { name: /Tie a bowline/ }).click();
      assert.deepEqual(await page.evaluate(() => [window.focused, window.opened]), [1, [['bowline', 'Up next steps']]]);
      await more(page).press('Enter');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Read the windUnlocks Leave the dock');
      await page.keyboard.press('Escape');
      assert.deepEqual([await menu.count(), await page.evaluate(() => document.activeElement.getAttribute('aria-label'))], [0, 'Up next steps']);
      assert.deepEqual(await told(page), ['open 2-5 desktop', 'pick 2-5 desktop', 'open 2-5 desktop', 'close 2-5 desktop']);
    });
  } finally { await page.close(); }
});

test('Chromium: a long up-next list scrolls inside its menu', async () => {
  const page = await openCamera({ band: 'desktop', width: 1440, steps: 28 });
  try {
    await withBrowserErrors(page, async () => {
      await more(page).click();
      assert.deepEqual(await page.getByRole('menu', { name: 'Up next steps' }).evaluate((list) => ({
        rows: list.querySelectorAll('[role="menuitem"]').length, scrolls: list.scrollHeight > list.clientHeight, inView: list.getBoundingClientRect().top >= 0,
      })), { rows: 30, scrolls: true, inView: true });
    });
  } finally { await page.close(); }
});

test('Chromium: on a phone the camera stands at the right thumb and Focus ⌄ opens the up-next steps as a sheet (I.10)', async () => {
  const page = await openCamera({ band: 'phone', width: 390, height: 844 });
  try {
    await withBrowserErrors(page, async () => {
      assert.deepEqual(await page.locator('.st-graph-camera').evaluate((camera) => {
        const box = camera.getBoundingClientRect();
        return { right: innerWidth - box.right, bottom: innerHeight - box.bottom, height: box.height,
          controls: [...camera.querySelectorAll('button')].map((button) => button.getAttribute('aria-label') ?? button.textContent) };
      }), { right: 16, bottom: 28, height: 46, controls: ['Focus', 'Up next steps', 'All steps'] });
      // Each control takes a finger anywhere across the pill's 44px and more, its 4px padding and its edge included.
      assert.deepEqual(await page.locator('.st-graph-camera').evaluate((camera) => {
        const pill = camera.getBoundingClientRect();
        const named = (x, y) => document.elementFromPoint(x, y)?.closest('button')?.getAttribute('aria-label') ?? document.elementFromPoint(x, y)?.closest('button')?.textContent ?? null;
        return [...camera.querySelectorAll('button')].map((button) => {
          const box = button.getBoundingClientRect();
          const x = box.left + box.width / 2;
          return [named(x, pill.top + 1), named(x, pill.bottom - 1)];
        }).concat([[named(pill.left + 2, pill.top + pill.height / 2), named(pill.right - 2, pill.top + pill.height / 2)]]);
      }), [['Focus', 'Focus'], ['Up next steps', 'Up next steps'], ['All steps', 'All steps'], ['Focus', 'All steps']]);
      await more(page).click();
      const sheet = page.getByRole('dialog', { name: '2 up next' });
      await sheet.getByRole('menuitem', { name: /Read the wind/ }).click();
      assert.deepEqual([await page.getByRole('dialog').count(), await page.evaluate(() => window.opened)], [0, [['wind', 'Up next steps']]]);
      await more(page).click();
      await page.keyboard.press('Escape');
      assert.deepEqual([await page.getByRole('dialog').count(), await page.evaluate(() => document.activeElement.getAttribute('aria-label'))], [0, 'Up next steps']);
      assert.deepEqual(await told(page), ['open 2-5 phone', 'pick 2-5 phone', 'open 2-5 phone', 'close 2-5 phone']);
    });
  } finally { await page.close(); }
});
