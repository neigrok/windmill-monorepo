import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { roomPage, withBrowserErrors } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));

// A roadmap at its cap of 10,000 steps: 4,000 Done, 2,000 Up next and 4,000 Locked waiting on the first Up next step.
// Every fifth step carries a long description, and every seventh one set in wide glyphs wraps a line past its estimate,
// so cards keep settling from their estimated heights as they render.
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

window.openCap = (breakpoint) => {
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
    window.find = (text) => setQuery((current) => current.searchingFor(text));
    return React.createElement('div', { className: 'st-view-layer--board is-active', style: { height: '100vh' } },
      React.createElement(BoardView, { tree, completed, completedAt, selectedId, onSelect: setSelectedId, onAnchor: setSelectedId,
        breakpoint, active: true, query, onQuery: setQuery }));
  }
  return new Promise((resolve) => {
    const started = performance.now();
    createRoot(document.getElementById('root')).render(React.createElement(Room));
    const painted = () => (document.querySelector('.st-board-card')
      ? requestAnimationFrame(() => resolve(Math.round(performance.now() - started)))
      : requestAnimationFrame(painted));
    requestAnimationFrame(painted);
  });
};

// Every element inside the Board that scrolls on its own, up and down. The filter row's kind swatches scroll sideways only,
// though a sideways scroller computes overflow-y auto too.
window.scrollers = () => [...document.querySelector('.st-board').querySelectorAll('*')]
  .filter((element) => !element.matches('.st-board-swatches') && ['auto', 'scroll'].includes(getComputedStyle(element).overflowY));

const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));

// Waits until the rendered cards hold still for eight frames, two seconds at most.
window.settle = async () => {
  let last = '';
  let still = 0;
  for (let count = 0; count < 120 && still < 8; count += 1) {
    await frame();
    const now = [...document.querySelectorAll('.st-board .st-board-card')].map((card) => card.dataset.stepId + ':' + Math.round(card.getBoundingClientRect().top)).join();
    still = now === last ? still + 1 : 0;
    last = now;
  }
};

window.rendered = () => Object.fromEntries([...document.querySelectorAll('.st-board [data-column]')]
  .map((column) => [column.dataset.column, column.querySelectorAll('.st-board-card').length]));

// Each card in the scroller's view, by step, at its top edge.
function inView(scroller) {
  const view = scroller.getBoundingClientRect();
  const cards = new Map();
  for (const card of scroller.querySelectorAll('.st-board-card')) {
    const box = card.getBoundingClientRect();
    if (box.height > 0 && box.bottom > view.top && box.top < view.bottom) cards.set(card.dataset.stepId, box.top);
  }
  return cards;
}

// Moves the scroller to top, then watches every frame for a second: the most any card in view moved between two frames,
// how often the rendered cards changed, which is the window settling, and how far each run then stood off its place.
window.holdStill = async (top) => {
  const scroller = window.scrollers()[0];
  scroller.scrollTop = top;
  await frame();
  const from = scroller.scrollTop;
  let last = inView(scroller);
  let worst = 0;
  let changes = 0;
  let renderedBefore = [...scroller.querySelectorAll('.st-board-card')].map((card) => card.dataset.stepId).join();
  for (let count = 0; count < 60; count += 1) {
    await frame();
    const now = inView(scroller);
    for (const [id, at] of now) if (last.has(id)) worst = Math.max(worst, Math.abs(at - last.get(id)));
    last = now;
    const rendered = [...scroller.querySelectorAll('.st-board-card')].map((card) => card.dataset.stepId).join();
    if (rendered !== renderedBefore) changes += 1;
    renderedBefore = rendered;
  }
  const shifts = [...scroller.querySelectorAll('.st-board-cards')].map((run) => Math.round(parseFloat(getComputedStyle(run).marginTop)));
  return { worst: Math.round(worst * 10) / 10, changes, scrolled: scroller.scrollTop - from, inView: last.size, shifts };
};

// Where each column's first card stands in the scroller's content, which is its own place while its run stands there.
window.firstCards = () => {
  const scroller = window.scrollers()[0];
  const view = scroller.getBoundingClientRect();
  return [...scroller.querySelectorAll('[data-column]'), ...(scroller.matches('[data-column]') ? [scroller] : [])]
    .filter((column) => column.querySelector('.st-board-card'))
    .map((column) => column.dataset.column + ' ' + Math.round(column.querySelector('.st-board-card').getBoundingClientRect().top - view.top + scroller.scrollTop));
};

// Climbs from where the scroller stands to its top in twenty steps, one a frame, as a fast scroll up does.
window.climb = async () => {
  const scroller = window.scrollers()[0];
  const from = scroller.scrollTop;
  for (let step = 19; step >= 0; step -= 1) {
    scroller.scrollTop = (from * step) / 20;
    await frame();
  }
  await window.settle();
};

// Scrolls from the top to the bottom, step px a frame, and times every frame.
window.scrollThrough = async (step) => {
  const scroller = window.scrollers()[0];
  scroller.scrollTop = 0;
  await window.settle();
  const longTasks = [];
  const watcher = new PerformanceObserver((list) => longTasks.push(...list.getEntries().map((entry) => entry.duration)));
  watcher.observe({ type: 'longtask' });
  const frames = [];
  let most = 0;
  let last = await frame();
  for (let count = 0; count < 4000 && scroller.scrollTop + scroller.clientHeight < scroller.scrollHeight - 1; count += 1) {
    scroller.scrollTop += step;
    const now = await frame();
    frames.push(now - last);
    last = now;
    most = Math.max(most, document.querySelectorAll('.st-board .st-board-card').length);
  }
  watcher.disconnect();
  frames.sort((a, b) => a - b);
  return {
    frames: frames.length, median: Math.round(frames[Math.floor(frames.length / 2)] * 10) / 10,
    p95: Math.round(frames[Math.floor(frames.length * 0.95)] * 10) / 10, most, longTasks: longTasks.length,
  };
};

// Where a focused card stands against the one scroller and its column's sticky heading.
window.focusedStanding = () => {
  const card = document.activeElement;
  const scroller = window.scrollers()[0];
  const view = scroller.getBoundingClientRect();
  const heading = card.closest('[data-column]').querySelector('.st-board-columns-heading, .st-board-phone-heading');
  const box = card.getBoundingClientRect();
  const sticky = heading && getComputedStyle(heading).position === 'sticky' ? heading.getBoundingClientRect().bottom : view.top;
  return { step: card.dataset.stepId, clearOfHeading: box.top >= sticky - 0.5, clearOfBottom: box.bottom <= view.bottom + 0.5 };
};

window.entryReady = true;
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-board-scroll-test`,
    plugins: [{ name: 'board-scroll-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/board-scroll-entry.js') return '\0board-scroll-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0board-scroll-beacon';
      },
      load(id) {
        if (id === '\0board-scroll-entry') return entry;
        if (id === '\0board-scroll-beacon') {
          return 'export function track(name, props) { (window.events ??= []).push(`${name} ${JSON.stringify(props)}`); }\n'
            + 'export function reportError() {}\nexport function routeFamily(route) { return route; }';
        }
      },
      configureServer(server) {
        server.middlewares.use('/board-scroll-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Board scroll test</title>' + roomPage + '<div id="root"></div><script type="module" src="/board-scroll-entry.js"></script>');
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

async function openCap(viewport, breakpoint) {
  const page = await browser.newPage({ viewport });
  await page.goto(`${origin}/board-scroll-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate(() => document.fonts.ready);
  const firstPaint = await page.evaluate((breakpoint) => openCap(breakpoint), breakpoint);
  return { page, firstPaint };
}

const scrollerOf = (page) => page.evaluate(() => window.scrollers().map((element) => `${element.classList[0]}${element.classList.contains('is-shown') ? ' is-shown' : ''}`));
const scrollTo = (page, where) => page.evaluate(async (where) => {
  const scroller = window.scrollers()[0];
  const bottom = scroller.scrollHeight - scroller.clientHeight;
  scroller.scrollTop = { top: 0, middle: bottom / 2, bottom }[where];
  await window.settle();
  scroller.scrollTop = { top: 0, middle: scroller.scrollTop, bottom: scroller.scrollHeight - scroller.clientHeight }[where];
  await window.settle();
  return window.rendered();
}, where);
const sum = (counts) => Object.values(counts).reduce((total, count) => total + count, 0);

// The moves the stillness check makes: a jump into the middle of the long columns, then steps up into cards never
// measured, each step settling cards above the view as they render.
async function holdsStill(page) {
  const middle = await page.evaluate(() => {
    const scroller = window.scrollers()[0];
    return Math.round((scroller.scrollHeight - scroller.clientHeight) * 0.37);
  });
  const watches = [await page.evaluate((top) => window.holdStill(top), middle)];
  for (let step = 1; step <= 4; step += 1) watches.push(await page.evaluate((top) => window.holdStill(top), middle - step * 700));
  return watches;
}

for (const { width, height, breakpoint } of [
  { width: 1440, height: 900, breakpoint: 'desktop' },
  { width: 1000, height: 900, breakpoint: 'tablet' },
]) {
  test(`Chromium ${width}: a 10,000-step Board scrolls as one, every column virtualized, nothing in view moving as cards settle`, async (t) => {
    await ready;
    const { page, firstPaint } = await openCap({ width, height }, breakpoint);
    try {
      await withBrowserErrors(page, async () => {
        if (breakpoint === 'tablet') await page.getByRole('button', { name: 'Show Done' }).click();
        await page.getByRole('button', { name: 'Show all 4,000' }).click();
        await page.evaluate(() => window.settle());

        assert.deepEqual(await scrollerOf(page), ['st-board-columns']);
        await scrollTo(page, 'top');
        const atRest = await page.evaluate(() => window.firstCards());

        const counts = { top: await scrollTo(page, 'top'), middle: await scrollTo(page, 'middle'), bottom: await scrollTo(page, 'bottom') };
        t.diagnostic(`${width}: card nodes at top ${sum(counts.top)} ${JSON.stringify(counts.top)}, middle ${sum(counts.middle)} ${JSON.stringify(counts.middle)}, bottom ${sum(counts.bottom)} ${JSON.stringify(counts.bottom)}`);
        for (const where of ['top', 'middle', 'bottom']) assert.ok(sum(counts[where]) <= 120, `${where}: ${JSON.stringify(counts[where])}`);

        await scrollTo(page, 'middle');
        const standing = await page.evaluate(() => {
          const scroller = window.scrollers()[0];
          const view = scroller.getBoundingClientRect();
          return {
            headings: [...scroller.querySelectorAll('.st-board-columns-column .st-board-columns-heading')]
              .map((heading) => `${heading.closest('[data-column]').dataset.column} ${Math.round(heading.getBoundingClientRect().top - view.top)}`),
            divided: [...scroller.querySelectorAll('.st-board-columns-column .st-board-columns-heading')].every((heading) => heading.classList.contains('is-scrolled')),
            rail: [...scroller.querySelectorAll('.st-board-columns-rail .st-board-columns-show')].map((show) => {
              const box = show.getBoundingClientRect();
              return `${show.closest('[data-column]').dataset.column} Show ${box.top >= view.top && box.bottom <= view.bottom ? 'in view' : 'out of view'}`;
            }),
            frames: [...scroller.querySelectorAll('[data-column]')].map((column) => Math.round(column.getBoundingClientRect().height)),
          };
        });
        assert.deepEqual(standing.headings, breakpoint === 'tablet' ? ['upNext 0', 'done 0'] : ['locked 0', 'upNext 0', 'done 0']);
        assert.equal(standing.divided, true);
        assert.deepEqual(standing.rail, breakpoint === 'tablet' ? ['locked Show in view'] : []);
        assert.equal(new Set(standing.frames).size, 1, `column frames ${standing.frames}`);

        const watches = await holdsStill(page);
        t.diagnostic(`${width}: stillness ${JSON.stringify(watches)}`);
        assert.deepEqual(watches.map(({ worst, scrolled }) => ({ worst: worst <= 1, scrolled })), watches.map(() => ({ worst: true, scrolled: 0 })));
        assert.ok(watches.slice(1).some(({ changes }) => changes > 0), 'stepping up rendered cards above the view');
        await page.evaluate(() => window.climb());
        assert.deepEqual(await page.evaluate(() => window.firstCards()), atRest);

        await holdsStill(page);
        await page.evaluate(() => window.find('399'));
        await page.evaluate(() => window.settle());
        assert.deepEqual({ rendered: await page.evaluate(() => window.rendered()), first: await page.evaluate(() => window.firstCards()) },
          { rendered: breakpoint === 'tablet' ? { locked: 0, upNext: 2, done: 14 } : { locked: 14, upNext: 2, done: 14 }, first: atRest });
        await page.evaluate(() => window.find(''));
        await page.evaluate(() => window.settle());

        await page.locator('[data-column="done"] .st-board-card').first().focus();
        await page.keyboard.press('End');
        await page.waitForFunction(() => document.activeElement.dataset.stepId === 'd0');
        await page.evaluate(() => window.settle());
        assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'd0', clearOfHeading: true, clearOfBottom: true });
        await page.keyboard.press('Home');
        await page.waitForFunction(() => document.activeElement.dataset.stepId === 'd3999');
        await page.evaluate(() => window.settle());
        assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'd3999', clearOfHeading: true, clearOfBottom: true });

        const run = await page.evaluate(() => window.scrollThrough(600));
        t.diagnostic(`${width}: first paint ${firstPaint} ms; top to bottom ${run.frames} frames at 600 px, median ${run.median} ms, p95 ${run.p95} ms, ${run.longTasks} long tasks, at most ${run.most} card nodes`);
        assert.ok(run.most <= 160, `${run.most} card nodes at once`);
      });
    } finally {
      await page.close();
    }
  });
}

test('Chromium 390: the shown column is the one scroll, virtualized the same way under a dock that stays put', async (t) => {
  await ready;
  const { page, firstPaint } = await openCap({ width: 390, height: 844 }, 'phone');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('tab', { name: 'Done, 4,000 steps' }).click();
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      await page.evaluate(() => window.settle());

      assert.deepEqual(await scrollerOf(page), ['st-board-phone-pane is-shown']);
      await scrollTo(page, 'top');
      const atRest = await page.evaluate(() => window.firstCards());
      const dock = () => page.locator('.st-board-phone-band').evaluate((band) => Math.round(band.getBoundingClientRect().top));
      const docked = await dock();

      const counts = { top: await scrollTo(page, 'top'), middle: await scrollTo(page, 'middle'), bottom: await scrollTo(page, 'bottom') };
      t.diagnostic(`390: card nodes at top ${sum(counts.top)} ${JSON.stringify(counts.top)}, middle ${sum(counts.middle)} ${JSON.stringify(counts.middle)}, bottom ${sum(counts.bottom)} ${JSON.stringify(counts.bottom)}`);
      for (const where of ['top', 'middle', 'bottom']) assert.ok(sum(counts[where]) <= 90, `${where}: ${JSON.stringify(counts[where])}`);
      assert.equal(await dock(), docked);

      const watches = await holdsStill(page);
      t.diagnostic(`390: stillness ${JSON.stringify(watches)}`);
      assert.deepEqual(watches.map(({ worst, scrolled }) => ({ worst: worst <= 1, scrolled })), watches.map(() => ({ worst: true, scrolled: 0 })));
      assert.ok(watches.slice(1).some(({ changes }) => changes > 0), 'stepping up rendered cards above the view');
      await page.evaluate(() => window.climb());
      assert.deepEqual(await page.evaluate(() => window.firstCards()), atRest);

      await page.locator('.st-board-phone-pane.is-shown .st-board-card').first().focus();
      await page.keyboard.press('End');
      await page.waitForFunction(() => document.activeElement.dataset.stepId === 'd0');
      await page.evaluate(() => window.settle());
      assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'd0', clearOfHeading: true, clearOfBottom: true });

      await page.getByRole('tab', { name: 'Up next, 2,000 steps' }).click();
      assert.deepEqual(await scrollerOf(page), ['st-board-phone-pane is-shown']);

      const run = await page.evaluate(() => window.scrollThrough(600));
      t.diagnostic(`390: first paint ${firstPaint} ms; Up next top to bottom ${run.frames} frames at 600 px, median ${run.median} ms, p95 ${run.p95} ms, ${run.longTasks} long tasks, at most ${run.most} card nodes`);
      assert.ok(run.most <= 90, `${run.most} card nodes at once`);
      assert.equal(await dock(), docked);
    });
  } finally {
    await page.close();
  }
});
