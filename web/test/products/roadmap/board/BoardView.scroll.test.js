import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { roomPage, withBrowserErrors } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));

// A roadmap at its cap of 10,000 steps: 4,000 Done, 2,000 Up next and 4,000 Locked waiting on the first Up next step.
// Every fifth step carries a long description, and every seventh one set in wide glyphs wraps a line past its estimate,
// so cards keep settling from their estimated heights as they render.
const entry = `
import React, { useMemo, useState } from 'react';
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
  function Room() {
    const [selectedId, setSelectedId] = useState(null);
    const [query, setQuery] = useState(() => new BoardQuery());
    const [band, setBand] = useState(breakpoint);
    const [done, setDone] = useState(() => nodes.slice(0, 4000).map((node) => node.id));
    const [deleted, setDeleted] = useState(() => new Set());
    const tree = useMemo(() => new SkillTree({ id: 'cap', title: 'At the cap', nodes: nodes.filter((node) => !deleted.has(node.id)) }), [deleted]);
    const completed = useMemo(() => new Set(done), [done]);
    const completedAt = useMemo(() => Object.fromEntries(done.map((id, index) => [id, index + 1])), [done]);
    window.find = (text) => setQuery((current) => current.searchingFor(text));
    window.setBand = setBand;
    window.completeStep = (id) => setDone((current) => [...current, id]);
    return React.createElement('div', { className: 'st-view-layer--board is-active', style: { height: '100vh' } },
      React.createElement(BoardView, { tree, completed, completedAt, selectedId, onSelect: setSelectedId, onAnchor: setSelectedId,
        breakpoint: band, active: true, query, onQuery: setQuery, editable: true,
        onComplete: (id) => { setDone((current) => [...current, id]); return true; },
        onDelete: (ids) => setDeleted((current) => new Set([...current, ...ids])) }));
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

// Watches every frame until stopped: how far any card in view moved beyond the scroll since the frame before.
window.watchSlip = () => {
  const scroller = window.scrollers()[0];
  let last = inView(scroller);
  let lastTop = scroller.scrollTop;
  let worst = 0;
  let over = 0;
  let stopped = false;
  const watch = () => {
    if (stopped) return;
    const top = scroller.scrollTop;
    const now = inView(scroller);
    let slip = 0;
    for (const [id, at] of now) if (last.has(id)) slip = Math.max(slip, Math.abs(at - last.get(id) + top - lastTop));
    worst = Math.max(worst, slip);
    if (slip > 20) over += 1;
    last = now;
    lastTop = top;
    requestAnimationFrame(watch);
  };
  requestAnimationFrame(watch);
  window.stopSlip = () => {
    stopped = true;
    return { worst: Math.round(worst), over20: over };
  };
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

// The Board's scroll, the focused card and its column, and where it stands in the view.
window.standing = () => {
  const scroller = window.scrollers()[0];
  const card = document.activeElement;
  return { scrollTop: Math.round(scroller.scrollTop), step: card.dataset.stepId ?? card.className, column: card.closest('[data-column]')?.dataset.column ?? null,
    top: Math.round(card.getBoundingClientRect().top - scroller.getBoundingClientRect().top) };
};

// The Up next card standing nearest the middle of the view, and the card after it.
window.upNextAtMiddle = () => {
  const scroller = window.scrollers()[0];
  const view = scroller.getBoundingClientRect();
  const cards = [...scroller.querySelectorAll('[data-column="upNext"] .st-board-card')];
  const middle = (card) => (card.getBoundingClientRect().top + card.getBoundingClientRect().bottom) / 2;
  const at = cards.reduce((best, card) => (Math.abs(middle(card) - (view.top + view.bottom) / 2) < Math.abs(middle(best) - (view.top + view.bottom) / 2) ? card : best));
  return { id: at.dataset.stepId, after: cards.slice(cards.indexOf(at) + 1, cards.indexOf(at) + 3).map((card) => card.dataset.stepId) };
};

// Whether any card of a column stands in the view below the sticky heading.
window.columnInView = (column) => {
  const scroller = window.scrollers()[0];
  const view = scroller.getBoundingClientRect();
  return [...scroller.querySelectorAll('.st-board-columns-column[data-column="' + column + '"] .st-board-card')]
    .some((card) => (card.getBoundingClientRect().top + card.getBoundingClientRect().bottom) / 2 > view.top + 52 && card.getBoundingClientRect().bottom < view.bottom);
};

window.entryReady = true;
`;

let server, browser, webkitBrowser, origin;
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
  try { await ready; } finally { await browser?.close(); await (await webkitBrowser)?.close(); await server?.close(); }
});

// `strained` stands in for a slow runner: the CPU four times slower, and Inter late by 1.5 s with a wide face in its place, so
// every card's width and height shift as the Board mounts and scrolls.
async function openCap(viewport, breakpoint, engine = 'chromium', { strained = false } = {}) {
  const launched = engine === 'webkit' ? await (webkitBrowser ??= webkit.launch({ headless: true })) : browser;
  const page = await launched.newPage({ viewport });
  if (strained) {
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
  }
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
        if (breakpoint === 'desktop') {
          await page.evaluate(() => {
            const view = window.scrollers()[0].getBoundingClientRect();
            [...document.querySelectorAll('[data-column="locked"] .st-board-card')].find((card) => card.getBoundingClientRect().top > view.top + 100).focus();
          });
          await page.keyboard.press('End');
          await page.waitForFunction(() => document.activeElement.dataset.stepId === 'l3999');
          await page.evaluate(() => window.settle());
          assert.deepEqual(await page.evaluate(() => window.focusedStanding()), { step: 'l3999', clearOfHeading: true, clearOfBottom: true });
        }
        await page.evaluate(() => window.climb());
        assert.deepEqual(await page.evaluate(() => window.firstCards()), atRest);

        await holdsStill(page);
        await page.evaluate(() => window.find('399'));
        await page.evaluate(() => window.settle());
        await page.evaluate(() => window.climb());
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

// A hand-off the person did not steer lands on a stop already in view and never moves the Board.
const deepUpNext = async (page, key) => {
  await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
  const card = await page.evaluate(() => window.upNextAtMiddle());
  await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
  const before = await page.evaluate(() => window.standing());
  await page.keyboard.press(key);
  await page.waitForFunction((id) => document.activeElement.dataset.stepId === id, card.after[0]);
  await page.evaluate(() => window.settle());
  return { card, before };
};

test('Chromium 1440: C deep in Up next leaves the Board where it stands, focus on the card that takes the completed card’s place', async () => {
  await ready;
  const { page } = await openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      const { card, before } = await deepUpNext(page, 'c');
      assert.deepEqual({ standing: await page.evaluate(() => window.standing()), done: await page.locator('[data-column="done"] .st-board-columns-heading').getAttribute('aria-label') },
        { standing: { scrollTop: before.scrollTop, step: card.after[0], column: 'upNext', top: before.top }, done: 'Done, 4,001 steps' });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 1440: Delete deep in Up next hands focus to the card that takes the deleted card’s place, and ArrowDown moves only to the next', async () => {
  await ready;
  const { page } = await openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      const { card, before } = await deepUpNext(page, 'Delete');
      const deleted = await page.evaluate(() => window.standing());
      await page.keyboard.press('ArrowDown');
      await page.evaluate(() => window.settle());
      assert.deepEqual({ deleted, arrow: await page.evaluate(() => window.standing()), count: await page.locator('[data-column="upNext"] .st-board-columns-heading').getAttribute('aria-label') }, {
        deleted: { scrollTop: before.scrollTop, step: card.after[0], column: 'upNext', top: before.top },
        arrow: { scrollTop: before.scrollTop, step: card.after[1], column: 'upNext', top: (await page.evaluate(() => window.standing())).top },
        count: 'Up next, 1,999 steps',
      });
    });
  } finally {
    await page.close();
  }
});

test('Chromium: folding the focused Done column to the tablet rail hands focus to a card in view and leaves the Board where it stands', async () => {
  await ready;
  const { page } = await openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 60000; await window.settle(); });
      await page.evaluate(() => {
        const view = window.scrollers()[0].getBoundingClientRect();
        [...document.querySelectorAll('[data-column="done"] .st-board-card')].find((card) => card.getBoundingClientRect().top > view.top + 200).focus();
      });
      const before = await page.evaluate(() => window.standing());
      await page.setViewportSize({ width: 1000, height: 900 });
      await page.evaluate(() => window.setBand('tablet'));
      await page.waitForFunction(() => document.activeElement.closest('[data-column]') && document.activeElement.closest('[data-column]').dataset.column !== 'done');
      await page.evaluate(() => window.settle());
      const after = await page.evaluate(() => window.standing());
      const expected = await page.evaluate(() => (window.columnInView('upNext') ? 'upNext' : 'locked'));
      assert.deepEqual({ before: before.column, scrollTop: after.scrollTop, column: after.column, inView: after.top > 52 && after.top < 900 },
        { before: 'done', scrollTop: before.scrollTop, column: expected, inView: true });
    });
  } finally {
    await page.close();
  }
});

// WebKit drops the scroll when a swap shrinks the Board, from deep inside to 3864 and from the bottom to 0.
for (const engine of ['chromium', 'webkit']) {
  test(`${engine} 1000: Show on the rail keeps the Board where it stood, or at its new end when the swap shortens it past there`, async () => {
    await ready;
    const { page } = await openCap({ width: 1000, height: 900 }, 'tablet', engine);
    try {
      await withBrowserErrors(page, async () => {
        const show = async (name, top) => {
          await page.evaluate(async (top) => {
            const scroller = window.scrollers()[0];
            scroller.scrollTop = top ?? scroller.scrollHeight;
            await window.settle();
          }, top);
          const before = await page.evaluate(() => window.scrollers()[0].scrollTop);
          await page.getByRole('button', { name: `Show ${name}` }).click();
          await page.waitForFunction((name) => document.activeElement.textContent.includes(`Show ${name === 'Done' ? 'Locked' : 'Done'}`), name);
          await page.evaluate(() => window.settle());
          return page.evaluate((before) => {
            const scroller = window.scrollers()[0];
            return { before: Math.round(before), after: Math.round(scroller.scrollTop), end: Math.round(scroller.scrollHeight - scroller.clientHeight), rail: document.querySelector('.st-board-columns-rail').dataset.column };
          }, before);
        };
        const fromBottom = await show('Done', null);
        const back = await show('Locked', fromBottom.after);
        const deep = await show('Done', fromBottom.end - 4000);
        assert.deepEqual({ fromBottom, back, deep }, {
          fromBottom: { before: fromBottom.before, after: fromBottom.end, end: fromBottom.end, rail: 'locked' },
          back: { before: fromBottom.end, after: fromBottom.end, end: back.end, rail: 'done' },
          deep: { before: fromBottom.end - 4000, after: fromBottom.end - 4000, end: deep.end, rail: 'locked' },
        });
      });
    } finally {
      await page.close();
    }
  });
}

// WebKit renders a settle before it announces the wheel's scroll; the run still takes it up. What is left is the run easing
// back into place as the view rises, a few px a notch.
for (const engine of ['chromium', 'webkit']) {
  test(`${engine} 1440: a slow wheel up from deep among unmeasured cards moves no card in view beyond the scroll but for the ease-back`, async (t) => {
    await ready;
    const { page } = await openCap({ width: 1440, height: 900 }, 'desktop', engine);
    try {
      await withBrowserErrors(page, async () => {
        await page.getByRole('button', { name: 'Show all 4,000' }).click();
        const box = await page.evaluate(async () => {
          const scroller = window.scrollers()[0];
          scroller.scrollTop = (scroller.scrollHeight - scroller.clientHeight) / 2;
          await window.settle();
          const view = scroller.getBoundingClientRect();
          return [view.left + view.width / 2, view.top + view.height / 2];
        });
        await page.mouse.move(box[0], box[1]);
        await page.evaluate(() => window.watchSlip());
        for (let notch = 0; notch < 30; notch += 1) {
          await page.mouse.wheel(0, -350);
          await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)));
        }
        await page.evaluate(() => window.settle());
        const slip = await page.evaluate(() => window.stopSlip());
        t.diagnostic(`${engine} 1440 slow wheel up: worst slip ${slip.worst} px, ${slip.over20} frames over 20 px`);
        assert.deepEqual({ over20: slip.over20, easeBackOnly: slip.worst <= 10 }, { over20: 0, easeBackOnly: true });
      });
    } finally {
      await page.close();
    }
  });
}

test('Chromium 1440: with no card in view to take it, a hand-off rests focus on the Board’s scroller, so C completes nothing out of view', async () => {
  await ready;
  const { page } = await openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
      const card = await page.evaluate(() => window.upNextAtMiddle());
      await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
      await page.evaluate((id) => {
        for (const other of document.querySelectorAll('.st-board-card')) if (other !== document.activeElement) other.disabled = true;
        window.completeStep(id);
      }, card.id);
      await page.waitForFunction(() => document.activeElement.matches('[data-board-scroller]'));
      await page.evaluate(async () => {
        for (const other of document.querySelectorAll('.st-board-card')) other.disabled = false;
        await window.settle();
      });
      await page.keyboard.press('c');
      await page.evaluate(() => window.settle());
      assert.deepEqual(await page.evaluate(() => ({ focused: document.activeElement.className, scrollTop: window.scrollers()[0].scrollTop,
        done: document.querySelector('[data-column="done"] .st-board-columns-heading').getAttribute('aria-label') })),
      { focused: 'st-board-columns', scrollTop: 30000, done: 'Done, 4,001 steps' });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 1440: a completion that unlocks 4,000 steps renders only the cards near the view once their wake is over, the Board where it stood', async (t) => {
  await ready;
  const { page } = await openCap({ width: 1440, height: 900 }, 'desktop');
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
      await page.evaluate(() => window.completeStep('u0'));
      await page.waitForFunction(() => document.querySelector('[data-column="upNext"] .st-board-columns-heading').getAttribute('aria-label') === 'Up next, 5,999 steps');
      const during = await page.evaluate(() => document.querySelectorAll('.st-board .st-board-card').length);
      await page.waitForFunction(() => document.querySelectorAll('.st-board-card.is-arrived').length === 0, null, { timeout: 10000 });
      await page.evaluate(() => window.settle());
      const after = await page.evaluate(() => ({ nodes: window.rendered(), scrollTop: window.scrollers()[0].scrollTop }));
      t.diagnostic(`4,000 arrivals: ${during} card nodes as they landed, ${JSON.stringify(after.nodes)} once the wake was over`);
      assert.deepEqual({ bounded: Object.values(after.nodes).reduce((sum, count) => sum + count, 0) <= 120, scrollTop: after.scrollTop, locked: after.nodes.locked },
        { bounded: true, scrollTop: 30000, locked: 0 });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 390: Complete swiped open on a card deep in Up next hands focus to the card that takes its place, the pane where it stood', async () => {
  await ready;
  const { page } = await openCap({ width: 390, height: 844 }, 'phone');
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(async () => { window.scrollers()[0].scrollTop = 30000; await window.settle(); });
      const card = await page.evaluate(() => window.upNextAtMiddle());
      await page.locator(`.st-board-card[data-step-id="${card.id}"]`).focus();
      const before = await page.evaluate(() => window.standing());
      await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(() => document.activeElement.matches('.st-board-swipe-complete')), true);
      await page.keyboard.press('Enter');
      await page.waitForFunction((id) => document.activeElement.dataset.stepId === id, card.after[0]);
      await page.evaluate(() => window.settle());
      assert.deepEqual(await page.evaluate(() => window.standing()), { scrollTop: before.scrollTop, step: card.after[0], column: 'upNext', top: before.top });
    });
  } finally {
    await page.close();
  }
});

test('Chromium 1440: a fast scroll on a strained machine lays the window out without an effect setting state frame after frame', async (t) => {
  await ready;
  const { page } = await openCap({ width: 1440, height: 900 }, 'desktop', 'chromium', { strained: true });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 4,000' }).click();
      const run = await page.evaluate(async () => {
        const scroller = window.scrollers()[0];
        let most = 0;
        for (let frame = 0; frame < 150; frame += 1) {
          scroller.scrollTop += 600;
          await new Promise((resolve) => requestAnimationFrame(resolve));
          most = Math.max(most, document.querySelectorAll('.st-board .st-board-card').length);
        }
        await window.settle();
        return { scrolled: scroller.scrollTop > 60000, most };
      });
      t.diagnostic(`strained 1440: at most ${run.most} card nodes over 150 frames at 600 px`);
      assert.deepEqual({ scrolled: run.scrolled, bounded: run.most <= 160 }, { scrolled: true, bounded: true });
    });
  } finally {
    await page.close();
  }
});
