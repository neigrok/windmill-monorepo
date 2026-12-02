import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { roomPage, withBrowserErrors } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));

// The 10,000-step Board on a strained machine, apart from BoardView.scroll.test.js so each file keeps within the runner's
// budget. The roadmap is that file's: 4,000 Done, 2,000 Up next and 4,000 Locked waiting on the first Up next step, with
// long descriptions and wide glyphs on some cards.
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';

const LONG = 'Work out departure, arrival and the fallback harbour for each gate before you commit to the route, then walk the plan with the skipper and note what changes at each tide.';
const WIDE = 'MMMM WWWW MMMM WWWW MMMM WWWW MMMM WWWW MMMM WWWW';
const COLORS = ['terracotta', 'sky', 'olive', 'gold', 'plum'];

function step(id, label, index, prerequisites) {
  const description = index % 7 === 0 ? WIDE : index % 5 === 0 ? LONG : '';
  return { id, label: index % 3 === 0 ? label + ' and then the long way round the headland' : label, prerequisites, color: COLORS[index % COLORS.length], description };
}

window.openCap = () => {
  const nodes = [
    ...Array.from({ length: 4000 }, (_, index) => step('d' + index, 'Done ' + index, index, [])),
    ...Array.from({ length: 2000 }, (_, index) => step('u' + index, 'Up next ' + index, index, [])),
    ...Array.from({ length: 4000 }, (_, index) => step('l' + index, 'Locked ' + index, index, ['u0'])),
  ];
  const tree = new SkillTree({ id: 'cap', title: 'At the cap', nodes });
  const done = nodes.slice(0, 4000).map((node) => node.id);
  const completed = new Set(done);
  const completedAt = Object.fromEntries(done.map((id, index) => [id, index + 1]));
  function Room() {
    const [selectedId, setSelectedId] = useState(null);
    const [query, setQuery] = useState(() => new BoardQuery());
    return React.createElement('div', { className: 'st-view-layer--board is-active', style: { height: '100vh' } },
      React.createElement(BoardView, { tree, completed, completedAt, selectedId, onSelect: setSelectedId, onAnchor: setSelectedId,
        breakpoint: 'desktop', active: true, query, onQuery: setQuery }));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};

const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));

// Scrolls the one scroller 600 px a frame for 150 frames, then waits until the rendered cards hold still for eight frames,
// four seconds at most: whether it got deep, and the most card nodes on the page at once.
window.scrollFast = async () => {
  const scroller = document.querySelector('.st-board-columns');
  let most = 0;
  for (let count = 0; count < 150; count += 1) {
    scroller.scrollTop += 600;
    await frame();
    most = Math.max(most, document.querySelectorAll('.st-board .st-board-card').length);
  }
  let last = '';
  for (let still = 0, count = 0; still < 8 && count < 240; count += 1) {
    await frame();
    const now = [...document.querySelectorAll('.st-board .st-board-card')].map((card) => card.dataset.stepId + ':' + Math.round(card.getBoundingClientRect().top)).join();
    still = now === last ? still + 1 : 0;
    last = now;
  }
  return { scrolled: scroller.scrollTop > 60000, most };
};

window.entryReady = true;
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-board-scroll-strained-test`,
    plugins: [{ name: 'board-scroll-strained-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/board-scroll-strained-entry.js') return '\0board-scroll-strained-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0board-scroll-strained-beacon';
      },
      load(id) {
        if (id === '\0board-scroll-strained-entry') return entry;
        if (id === '\0board-scroll-strained-beacon') return 'export function track() {}\nexport function reportError() {}\nexport function routeFamily(route) { return route; }';
      },
      configureServer(server) {
        server.middlewares.use('/board-scroll-strained-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Board scroll strained test</title>' + roomPage + '<div id="root"></div><script type="module" src="/board-scroll-strained-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
  const httpReady = once(server.httpServer, 'listening');
  server.httpServer.listen(0, '127.0.0.1');
  await httpReady;
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  try { await ready; } finally { await browser?.close(); await server?.close(); }
});

// A slow runner: the CPU four times slower, and Inter late by 1.5 s with a wide face in its place, so every card's width and
// height shift as the Board mounts and scrolls.
test('Chromium 1440: a fast scroll on a strained machine lays the window out without an effect setting state frame after frame', async (t) => {
  await ready;
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  try {
    await page.route('**/*.woff2', async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 1500));
      await route.continue();
    });
    await page.addInitScript(() => document.addEventListener('DOMContentLoaded', () => {
      const wide = document.createElement('style');
      wide.textContent = ":root { --font-text: 'Inter Variable', Verdana, sans-serif !important; }";
      document.head.append(wide);
    }));
    await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: 4 });
    await page.goto(`${origin}/board-scroll-strained-test`);
    await page.waitForFunction(() => window.entryReady);
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => window.openCap());
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      const run = await page.evaluate(() => window.scrollFast());
      t.diagnostic(`strained 1440: at most ${run.most} card nodes over 150 frames at 600 px`);
      assert.deepEqual({ scrolled: run.scrolled, bounded: run.most <= 160 }, { scrolled: true, bounded: true });
    });
  } finally {
    await page.close();
  }
});
