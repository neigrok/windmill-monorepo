import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { beacon, roomPage } from '../browserFixture.js';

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
    window.kind = (hue) => setQuery((current) => current.toggledKind(hue));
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

// One Vite server and one browser per engine for a test file, each page on them a Board at the cap.
export function createBoardScrollHost(name) {
  let server, browser, webkitBrowser, origin, cacheDir, ready;

  function start() {
    ready ??= (async () => {
      cacheDir = await mkdtemp(`${root}node_modules/.vite-board-scroll-${name}-`);
      server = await createServer({ configFile: false, root, cacheDir,
        plugins: [{ name: 'board-scroll-test', enforce: 'pre',
          resolveId(id) {
            if (id === '/board-scroll-entry.js') return '\0board-scroll-entry';
            if (id.endsWith('/telemetry/beacon.js')) return '\0board-scroll-beacon';
          },
          load(id) {
            if (id === '\0board-scroll-entry') return entry;
            if (id === '\0board-scroll-beacon') return beacon;
          },
          configureServer(vite) {
            vite.middlewares.use('/board-scroll-test', (_request, response) => {
              response.setHeader('Content-Type', 'text/html');
              response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Board scroll test</title>' + roomPage + '<div id="root"></div><script type="module" src="/board-scroll-entry.js"></script>');
            });
          },
        }], optimizeDeps: { include: ['react', 'react-dom/client'] },
        server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
      const listening = once(server.httpServer, 'listening');
      server.httpServer.listen(0, '127.0.0.1');
      await listening;
      origin = `http://127.0.0.1:${server.httpServer.address().port}`;
      browser = await chromium.launch({ headless: true });
    })();
    return ready;
  }

  // A new page with the Board at the cap painted at the breakpoint. `prepare` readies the page before it loads.
  async function openCap(viewport, breakpoint, { engine = 'chromium', prepare = async () => {} } = {}) {
    await start();
    const launched = engine === 'webkit' ? await (webkitBrowser ??= webkit.launch({ headless: true })) : browser;
    const page = await launched.newPage({ viewport });
    await prepare(page);
    await page.goto(`${origin}/board-scroll-test`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate(() => document.fonts.ready);
    const firstPaint = await page.evaluate((breakpoint) => openCap(breakpoint), breakpoint);
    return { page, firstPaint };
  }

  async function close() {
    try { await ready; } finally {
      try { await Promise.all([browser?.close(), (await webkitBrowser)?.close()]); } finally {
        try { await server?.close(); } finally {
          if (cacheDir) await rm(cacheDir, { recursive: true, force: true });
        }
      }
    }
  }

  return { openCap, close };
}

// Scrolls to the top, the middle or the bottom and settles there, twice since settling cards moves the end: the card nodes
// each column then renders.
export const scrollTo = (page, where) => page.evaluate(async (where) => {
  const scroller = window.scrollers()[0];
  const bottom = scroller.scrollHeight - scroller.clientHeight;
  scroller.scrollTop = { top: 0, middle: bottom / 2, bottom }[where];
  await window.settle();
  scroller.scrollTop = { top: 0, middle: scroller.scrollTop, bottom: scroller.scrollHeight - scroller.clientHeight }[where];
  await window.settle();
  return window.rendered();
}, where);

// The moves the stillness check makes: a jump into the middle of the long columns, then steps up into cards never
// measured, each step settling cards above the view as they render.
export async function holdsStill(page) {
  const middle = await page.evaluate(() => {
    const scroller = window.scrollers()[0];
    return Math.round((scroller.scrollHeight - scroller.clientHeight) * 0.37);
  });
  const watches = [await page.evaluate((top) => window.holdStill(top), middle)];
  for (let step = 1; step <= 4; step += 1) watches.push(await page.evaluate((top) => window.holdStill(top), middle - step * 700));
  return watches;
}
