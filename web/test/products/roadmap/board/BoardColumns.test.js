import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { BoardColumns, columnStage, swapRail, railToReveal } = await import('../../../../src/products/roadmap/board/BoardColumns.jsx');
const { SkillTree } = await import('../../../../src/products/roadmap/model/SkillTree.js');
const { Board } = await import('../../../../src/products/roadmap/board/Board.js');

function learnToSail({ extraDone = 0 } = {}) {
  const knots = Array.from({ length: extraDone }, (_, index) => ({
    id: `knot${index + 1}`, label: `Knot ${index + 1}`, prerequisites: [], color: 'plum', description: '',
  }));
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: [
    { id: 'course', label: 'Choose a sailing course', prerequisites: [], color: 'terracotta', description: '' },
    { id: 'parts', label: 'Name the boat parts', prerequisites: ['course'], color: 'sky', description: '' },
    { id: 'rig', label: 'Rig the boat', prerequisites: ['parts'], color: 'terracotta', description: '' },
    { id: 'bowline', label: 'Tie a bowline', prerequisites: ['parts'], color: 'olive', description: '' },
    { id: 'wind', label: 'Read the wind', prerequisites: ['parts'], color: 'sky', description: '' },
    { id: 'dock', label: 'Leave the dock', prerequisites: ['rig', 'wind'], color: 'terracotta', description: '' },
    { id: 'triangle', label: 'Sail a triangle', prerequisites: ['dock'], color: 'olive', description: '' },
    { id: 'solo', label: 'Sail solo', prerequisites: ['triangle', 'bowline'], color: 'gold', description: '' },
    ...knots,
  ] });
  const completed = new Set(['course', 'parts', 'rig', ...knots.map((knot) => knot.id)]);
  const completedAt = { course: 100, parts: 200, rig: 300, ...Object.fromEntries(knots.map((knot, index) => [knot.id, 400 + index])) };
  return new Board(tree, { completed, completedAt });
}

// One line per landmark the reader meets, in document order.
function outline(props) {
  const html = renderToStaticMarkup(React.createElement(BoardColumns, { selectedId: null, onSelect: () => {}, doneExpanded: false, onExpandDone: () => {}, ...props }));
  const landmarks = /<section class="st-board-columns-(column|rail) st-board-columns-\w+--(\w+)"|<h2 [^>]*aria-label="([^"]+)"|st-board-card-title">([^<]+)|st-board-columns-deck-layer--behind-(\d)"><span class="st-board-columns-deck-card">|st-board-columns-deck-title">([^<]+)|st-board-show-all">([^<]+)|st-board-spoken">([^<]+)<\/span><\/button>/g;
  return [...html.matchAll(landmarks)].map(([, shape, column, heading, card, behind, front, showAll, show]) => {
    if (shape) return `${shape} ${column}`;
    if (heading) return `  heading ${heading}`;
    if (card) return `  card ${card}`;
    if (behind) return `  deck ${behind} behind`;
    if (front) return `    front ${front}`;
    if (showAll) return `  ${showAll}`;
    return `  button ${show}`;
  });
}

test('columnStage — from 1024px every column stands; below it Done folds to a rail and Up next never does', () => {
  assert.deepEqual(columnStage({ band: 'desktop', railed: 'locked' }), { locked: 'full', upNext: 'full', done: 'full' });
  assert.deepEqual(columnStage({ band: 'tablet' }), { locked: 'full', upNext: 'full', done: 'rail' });
  assert.deepEqual(columnStage({ band: 'tablet', railed: 'locked' }), { locked: 'rail', upNext: 'full', done: 'full' });
});

test('swapRail — Show on a rail stands that column and folds the other side column instead', () => {
  assert.equal(swapRail('done'), 'locked');
  assert.equal(swapRail('locked'), 'done');
});

test('railToReveal — a step in the rail stands its column; a step in a standing column leaves the rail where it is', () => {
  assert.equal(railToReveal('done', 'done'), 'locked');
  assert.equal(railToReveal('locked', 'locked'), 'done');
  assert.equal(railToReveal('done', 'locked'), 'done');
  assert.equal(railToReveal('done', 'upNext'), 'done');
});

test('BoardColumns — at 1024px and up Locked, Up next and Done stand in flow order, each heading naming its count', () => {
  assert.deepEqual(outline({ board: learnToSail(), band: 'desktop' }), [
    'column locked',
    '  heading Locked, 3 steps',
    '  card Leave the dock',
    '  card Sail a triangle',
    '  card Sail solo',
    'column upNext',
    '  heading Up next, 2 steps',
    '  card Read the wind',
    '  card Tie a bowline',
    'column done',
    '  heading Done, 3 steps',
    '  card Rig the boat',
    '  card Name the boat parts',
    '  card Choose a sailing course',
  ]);
});

test('BoardColumns — on a tablet Done is a rail: its count, the newest completion in front of the next two, and Show', () => {
  assert.deepEqual(outline({ board: learnToSail(), band: 'tablet' }), [
    'column locked',
    '  heading Locked, 3 steps',
    '  card Leave the dock',
    '  card Sail a triangle',
    '  card Sail solo',
    'column upNext',
    '  heading Up next, 2 steps',
    '  card Read the wind',
    '  card Tie a bowline',
    'rail done',
    '  heading Done, 3 steps',
    '  deck 2 behind',
    '  deck 1 behind',
    '  deck 0 behind',
    '    front Rig the boat',
    '  button Show Done',
  ]);
});

test('BoardColumns — the Up next weighting: an accent dot and a filled count only on its heading, a tinted ground by class', () => {
  const html = renderToStaticMarkup(React.createElement(BoardColumns, { board: learnToSail(), band: 'desktop', onSelect: () => {}, onExpandDone: () => {} }));
  const headings = [...html.matchAll(/<h2 class="([^"]+)" aria-label="[^"]+">(.*?)<\/h2>/g)].map(([, className, inner]) => `${className.trim()} · ${inner}`);
  assert.deepEqual(headings, [
    'st-board-columns-heading st-board-columns-heading--locked · <span class="st-board-columns-title">Locked</span><span class="st-board-columns-count">3</span>',
    'st-board-columns-heading st-board-columns-heading--upNext · <span class="st-board-columns-accent" aria-hidden="true"></span><span class="st-board-columns-title">Up next</span><span class="st-board-columns-count">2</span>',
    'st-board-columns-heading st-board-columns-heading--done · <span class="st-board-columns-title">Done</span><span class="st-board-columns-count">3</span>',
  ]);
});

test('BoardColumns — a Done column past twelve shows its twelve newest and a Show all row until expanded', () => {
  const board = learnToSail({ extraDone: 10 });
  const doneLines = (doneExpanded) => {
    const lines = outline({ board, band: 'desktop', doneExpanded });
    return lines.slice(lines.indexOf('column done'));
  };
  const newestTwelve = [10, 9, 8, 7, 6, 5, 4, 3, 2, 1].map((n) => `  card Knot ${n}`).concat(['  card Rig the boat', '  card Name the boat parts']);
  assert.deepEqual(doneLines(false), ['column done', '  heading Done, 13 steps', ...newestTwelve, '  Show all 13']);
  assert.deepEqual(doneLines(true), ['column done', '  heading Done, 13 steps', ...newestTwelve, '  card Choose a sailing course']);
});

test('BoardColumns — a rail over fewer than three cards stacks only what it has', () => {
  const board = learnToSail();
  board.done.cards = board.done.cards.slice(0, 1);
  const lines = outline({ board, band: 'tablet' });
  assert.deepEqual(lines.slice(lines.indexOf('rail done')), ['rail done', '  heading Done, 1 step', '  deck 0 behind', '    front Rig the boat', '  button Show Done']);
});

test('BoardColumns — the rail heading counts compactly from 1,000 and keeps the whole number in its spoken name', () => {
  const board = learnToSail({ extraDone: 1200 });
  const html = renderToStaticMarkup(React.createElement(BoardColumns, { board, band: 'tablet', onSelect: () => {}, onExpandDone: () => {} }));
  assert.deepEqual(/<section class="st-board-columns-rail[^"]*" aria-labelledby="[^"]+" data-column="done"><div class="st-board-columns-rail-face"><h2 [^>]*aria-label="([^"]+)">.*?columns-count">([^<]+)</.exec(html).slice(1), ['Done, 1,203 steps', '1.2K']);
});

test('BoardColumns — the columns are one tab stop: the first Up next card, with the rail’s Show and every other card out of the tab order', () => {
  const html = renderToStaticMarkup(React.createElement(BoardColumns, { board: learnToSail(), band: 'tablet', onSelect: () => {}, onExpandDone: () => {} }));
  assert.deepEqual([...html.matchAll(/<button [^>]*?(?:data-step-id="(\w+)" )?tabindex="(-?\d)"[^>]*>/g)].map(([element, id, tabIndex]) => `${id ?? /class="([\w-]+)"/.exec(element)[1]} ${tabIndex}`), [
    'dock -1', 'triangle -1', 'solo -1', 'wind 0', 'bowline -1', 'st-board-columns-show -1',
  ]);
});

test('BoardColumns — a rail with nothing in it keeps its heading and offers no Show', () => {
  const board = learnToSail();
  board.done.cards = [];
  const lines = outline({ board, band: 'tablet' });
  assert.deepEqual(lines.slice(lines.indexOf('rail done')), ['rail done', '  heading Done, 0 steps']);
});

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useEffect, useMemo, useState, useRef } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import '/src/products/roadmap/board/board.css';
import { BoardColumns, DEFAULT_RAIL, swapRail } from '/src/products/roadmap/board/BoardColumns.jsx';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { Board, BoardQuery } from '/src/products/roadmap/board/Board.js';
import { useRegroup } from '/src/products/roadmap/board/ColumnCards.jsx';
import { useBoardActs } from '/src/products/roadmap/board/useBoardActs.js';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';

window.openBoard = (nodes, initiallyCompleted, band) => {
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes });
  function Room() {
    const [completed, setCompleted] = useState(initiallyCompleted);
    const [selectedId, setSelectedId] = useState(null);
    const [railed, setRailed] = useState(DEFAULT_RAIL);
    const [doneExpanded, setDoneExpanded] = useState(false);
    window.complete = (id) => {
      if (window.refuseCompletion || completed.includes(id)) return false;
      setCompleted((current) => [...current, id]);
      return true;
    };
    window.selectElsewhere = setSelectedId;
    window.selected = selectedId;
    const board = useMemo(() => new Board(tree, { completed: new Set(completed),
      completedAt: Object.fromEntries(completed.map((id, index) => [id, index + 1])) }), [completed]);
    const rootRef = useRef(null);
    const motion = useRegroup(board, { root: rootRef });
    const edge = (label, side) => React.createElement('button', { type: 'button', style: { position: 'fixed', [side]: 0, left: 0, zIndex: 2 } }, label);
    return React.createElement(React.Fragment, null,
      edge('Before the Board', 'top'),
      React.createElement('div', { ref: rootRef, className: 'st-board st-board--columns', style: { height: '100vh' } },
        React.createElement(BoardColumns, { board: motion.board, counts: motion.counts, arrived: motion.arrived, leaving: motion.leaving, pinned: motion.pinned, settle: motion.settle, onComplete: window.complete, band, railed, onShowRail: () => setRailed(swapRail), selectedId, onSelect: setSelectedId,
          doneExpanded, onExpandDone: () => setDoneExpanded(true) })),
      edge('After the Board', 'bottom'));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.openLoadingBoard = (nodes) => {
  const tree = new SkillTree({ id: 'loading', title: 'Loading', nodes });
  function Room() {
    const [loading, setLoading] = useState(true);
    window.finishLoading = () => setLoading(false);
    return React.createElement(BoardView, { tree: loading ? null : tree, loading, completed: new Set(), completedAt: {}, breakpoint: 'desktop', active: true, onSelect: () => {}, onQuery: () => {} });
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.openFirstCreate = () => {
  function Room() {
    const [nodes, setNodes] = useState([]);
    const tree = useMemo(() => new SkillTree({ id: 'first', title: 'First', nodes }), [nodes]);
    window.createFirstStep = () => setNodes([{ id: 'one', label: 'First step', prerequisites: [] }]);
    return React.createElement(BoardView, { tree, completed: new Set(), completedAt: {}, breakpoint: 'desktop', active: true, onSelect: () => {}, onQuery: () => {}, onNewStep: () => {} });
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.openDeleteBoard = (owner = true) => {
  const tree = new SkillTree({ id: 'sail', title: 'Sail', nodes: [
    { id: 'course', label: 'Choose a course', prerequisites: [] },
    { id: 'wind', label: 'Read the wind', prerequisites: ['course'] },
    { id: 'dock', label: 'Leave the dock', prerequisites: ['wind'] },
  ] });
  const progress = { completed: new Set(['course']), completedAt: { course: 1 } };
  const query = new BoardQuery();
  window.deleteCalls = [];
  function Room() {
    const [toast, setToast] = useState(null);
    const [quiet, setQuiet] = useState(0);
    const [covered, setCovered] = useState(false);
    const { held, acts } = useBoardActs({
      tree, treeId: 'sail', active: true, owner, query, progress, now: Date.now,
      session: { ready: true, holdAct: () => {}, endHeldAct: () => {}, dispatch: (gesture, options) => { window.deleteCalls.push(['dispatch', gesture, options]); return {}; } },
      showToast: (message, options) => setToast({ message, ...options }),
      track: (name, properties) => window.deleteCalls.push(['event', name, properties]),
      report: (operation) => window.deleteCalls.push(['report', operation]),
      onQuiet: () => setQuiet((value) => value + 1), onReveal: () => {},
      emit: () => {},
    });
    useEffect(() => {
      if (!toast) return undefined;
      const timer = setTimeout(() => toast.onLeave('timer'), toast.holdMs);
      return () => clearTimeout(timer);
    }, [toast]);
    const projected = useMemo(() => held ? held.projected(tree) : tree, [held]);
    const board = useMemo(() => new Board(projected, progress, query), [projected]);
    const rootRef = useRef(null);
    const motion = useRegroup(board, { root: rootRef, quiet });
    window.coverDeleteBoard = setCovered;
    window.inspectDeleteBoard = () => ({
      held: held?.ids ?? [],
      nodes: projected.nodes.map(({ id, prerequisites }) => ({ id, prerequisites })),
      calls: window.deleteCalls,
      toast: toast ? { message: toast.message, holdMs: toast.holdMs } : null,
    });
    return React.createElement(React.Fragment, null,
      React.createElement('input', { 'aria-label': 'Step note', defaultValue: 'Draft' }),
      covered && React.createElement('div', { role: 'dialog', 'aria-modal': true }, 'Covering dialog'),
      React.createElement('output', { 'data-held': held ? 'yes' : 'no' }, toast?.message ?? ''),
      toast && React.createElement('button', { type: 'button', onClick: () => { toast.action.run(); setToast(null); } }, 'Undo'),
      React.createElement('div', { ref: rootRef, className: 'st-board st-board--columns', style: { height: '90vh' } },
        React.createElement(BoardColumns, {
          board: motion.board, focusBoard: board, counts: motion.counts, arrived: motion.arrived,
          leaving: motion.leaving, pinned: motion.pinned, settle: motion.settle, band: 'desktop',
          onDelete: owner ? (ids, door) => acts.delete(ids, door) : undefined,
          onSelect: () => {}, doneExpanded: false, onExpandDone: () => {},
        })));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.entryReady = true;
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-board-columns-test`,
    plugins: [catalogImports(), { name: 'board-columns-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/board-columns-entry.js') return '\0board-columns-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0board-columns-beacon';
      },
      load(id) {
        if (id === '\0board-columns-entry') return entry;
        if (id === '\0board-columns-beacon') {
          return 'export function track(name, props) { (window.events ??= []).push(`${name} ${JSON.stringify(props)}`); }\n'
            + 'export function reportError() {}\nexport function routeFamily(route) { return route; }';
        }
      },
      configureServer(server) {
        server.middlewares.use('/board-columns-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Board columns test</title><div id="root"></div><script type="module" src="/board-columns-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  try { await ready; } finally { await browser?.close(); await server?.close(); }
});

const learnToSailNodes = [
  { id: 'course', label: 'Choose a sailing course', prerequisites: [], color: 'terracotta' },
  { id: 'parts', label: 'Name the boat parts', prerequisites: ['course'], color: 'sky' },
  { id: 'rig', label: 'Rig the boat', prerequisites: ['parts'], color: 'terracotta' },
  { id: 'bowline', label: 'Tie a bowline', prerequisites: ['parts'], color: 'olive' },
  { id: 'wind', label: 'Read the wind', prerequisites: ['parts'], color: 'sky' },
  { id: 'dock', label: 'Leave the dock', prerequisites: ['rig', 'wind'], color: 'terracotta' },
  { id: 'triangle', label: 'Sail a triangle', prerequisites: ['dock'], color: 'olive' },
  { id: 'solo', label: 'Sail solo', prerequisites: ['triangle', 'bowline'], color: 'gold' },
];

// The 5,000-step fixture: 3,200 Done, 30 Up next, 1,770 Locked waiting on the first Up next step, each card with an excerpt.
function coastalNodes() {
  const described = (node) => ({ ...node, description: 'Work out departure, arrival and the fallback harbour for each gate before you commit to the route.' });
  return [
    ...Array.from({ length: 3200 }, (_, index) => described({ id: `d${index}`, label: `Done ${index}`, prerequisites: [] })),
    ...Array.from({ length: 30 }, (_, index) => described({ id: `u${index}`, label: `Up next ${index}`, prerequisites: [] })),
    ...Array.from({ length: 1770 }, (_, index) => described({ id: `l${index}`, label: `Locked ${index}`, prerequisites: ['u0'] })),
  ];
}

async function openBoardPage({ viewport, band, nodes = learnToSailNodes, completed = ['course', 'parts', 'rig'], reducedMotion = 'no-preference' }) {
  const page = await browser.newPage({ viewport, reducedMotion });
  await page.goto(`${origin}/board-columns-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate(([nodes, completed, band]) => openBoard(nodes, completed, band), [nodes, completed, band]);
  await page.locator('.st-board-card').first().waitFor();
  await page.evaluate(() => document.fonts.ready);
  return page;
}

const focused = (page) => page.evaluate(() => {
  const element = document.activeElement;
  return element.querySelector('.st-board-card-title')?.textContent ?? element.getAttribute('aria-label') ?? element.textContent;
});
const events = (page) => page.evaluate(() => window.events ?? []);

test('Chromium: Tab enters the columns from either side on one step, its card and then its ring: the first in Up next, then the step last focused', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Before the Board' }).focus();
      await page.keyboard.press('Tab');
      assert.equal(await focused(page), 'Read the wind');
      await page.keyboard.press('Tab');
      assert.equal(await focused(page), 'Complete Read the wind');
      await page.keyboard.press('Tab');
      assert.equal(await focused(page), 'After the Board');
      await page.keyboard.press('Shift+Tab');
      assert.equal(await focused(page), 'Complete Read the wind');

      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('Shift+Tab');
      await page.keyboard.press('Tab');
      assert.equal(await focused(page), 'Name the boat parts');
    });
  } finally {
    await page.close();
  }
});

test('Chromium: with the Board scrolling, Tab and Shift+Tab each cross it at one step, stopping at its card and its ring', async () => {
  await ready;
  const nodes = coastalNodes();
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop', nodes, completed: nodes.slice(0, 3200).map((node) => node.id) });
  try {
    await withBrowserErrors(page, async () => {
      assert.equal(await page.locator('.st-board-columns').evaluate((scroller) => scroller.scrollHeight > scroller.clientHeight), true);
      const walk = async (from, key) => {
        await page.getByRole('button', { name: from }).focus();
        const stops = [];
        for (let step = 0; step < 6; step += 1) {
          await page.keyboard.press(key);
          const name = await focused(page);
          stops.push(name);
          if (name === 'Before the Board' || name === 'After the Board') break;
        }
        return stops;
      };
      assert.deepEqual(await walk('Before the Board', 'Tab'), ['Up next 0', 'Complete Up next 0', 'After the Board']);
      assert.deepEqual(await walk('After the Board', 'Shift+Tab'), ['Complete Up next 0', 'Up next 0', 'Before the Board']);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: on the desktop the arrow keys rove every card, Locked included, across columns at the nearest height; Enter selects', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card[tabindex="0"]').focus();
      const visits = [];
      for (const key of ['ArrowDown', 'ArrowLeft', 'ArrowDown', 'End', 'Home', 'ArrowLeft', 'ArrowRight', 'ArrowRight', 'ArrowRight', 'End', 'ArrowUp']) {
        await page.keyboard.press(key);
        visits.push(`${key} → ${await focused(page)}`);
      }
      assert.deepEqual(visits, [
        'ArrowDown → Tie a bowline',
        'ArrowLeft → Sail solo',
        'ArrowDown → Sail solo',
        'End → Sail solo',
        'Home → Leave the dock',
        'ArrowLeft → Leave the dock',
        'ArrowRight → Read the wind',
        'ArrowRight → Rig the boat',
        'ArrowRight → Rig the boat',
        'End → Choose a sailing course',
        'ArrowUp → Name the boat parts',
      ]);
      await page.keyboard.press('Enter');
      assert.equal(await page.evaluate(() => window.selected), 'parts');
      assert.equal(await page.locator('.st-board-card[aria-current="true"]').getAttribute('tabindex'), '0');
    });
  } finally {
    await page.close();
  }
});

test('Chromium: the arrow keys skip an empty rail, and its Show returns with the first completed step', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 900, height: 960 }, band: 'tablet', completed: [] });
  try {
    await withBrowserErrors(page, async () => {
      assert.equal(await page.locator('.st-board-columns-show').count(), 0);
      await page.locator('.st-board-card[tabindex="0"]').focus();
      const visits = [];
      for (const key of ['ArrowRight', 'ArrowLeft']) {
        await page.keyboard.press(key);
        visits.push(`${key} → ${await focused(page)}`);
      }
      assert.deepEqual(visits, ['ArrowRight → Choose a sailing course', 'ArrowLeft → Name the boat parts']);
      await page.evaluate(() => window.complete('course'));
      await page.getByRole('button', { name: 'Show Done' }).waitFor();
      assert.equal(await page.locator('.st-board-columns-rail--done .st-board-columns-count').textContent(), '1');
    });
  } finally {
    await page.close();
  }
});

test('Chromium: on a tablet the arrow keys cross into the rail’s Show and back out, and Show hands focus to the new rail', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 900, height: 960 }, band: 'tablet' });
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card[tabindex="0"]').focus();
      const visits = [];
      for (const key of ['ArrowRight', 'ArrowDown', 'ArrowLeft', 'Enter', 'ArrowRight', 'ArrowRight', 'ArrowLeft', 'ArrowLeft']) {
        await page.keyboard.press(key);
        visits.push(`${key} → ${await focused(page)}`);
      }
      assert.deepEqual(visits, [
        'ArrowRight → ShowShow Done',
        'ArrowDown → ShowShow Done',
        'ArrowLeft → Tie a bowline',
        'Enter → Tie a bowline',
        'ArrowRight → ShowShow Done',
        'ArrowRight → ShowShow Done',
        'ArrowLeft → Tie a bowline',
        'ArrowLeft → Sail solo',
      ]);
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('Enter');
      assert.equal(await focused(page), 'ShowShow Locked');
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('ArrowRight');
      assert.equal(await focused(page), 'Choose a sailing course');
      assert.deepEqual(await page.locator('[tabindex="0"]').evaluateAll((elements) => elements.map((element) => element.dataset.stepId)), ['course']);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: at 744 the rail stacks its heading, so Locked stands whole over its compact count', async () => {
  await ready;
  const nodes = coastalNodes();
  const page = await openBoardPage({ viewport: { width: 744, height: 960 }, band: 'tablet', nodes, completed: nodes.slice(0, 3200).map((node) => node.id) });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show Done' }).click();
      const heading = await page.locator('.st-board-columns-rail').evaluate((rail) => {
        const title = rail.querySelector('.st-board-columns-title');
        const count = rail.querySelector('.st-board-columns-count');
        const titleBox = title.getBoundingClientRect();
        const countBox = count.getBoundingClientRect();
        const show = rail.querySelector('.st-board-columns-show').getBoundingClientRect();
        const fill = (element) => getComputedStyle(element).backgroundColor;
        return {
          rail: Math.round(rail.getBoundingClientRect().width),
          title: `${title.textContent} · ${title.scrollWidth <= title.clientWidth ? 'whole' : 'clipped'} · ${Math.round(titleBox.height)}px row`,
          count: `${count.textContent} · ${countBox.top >= titleBox.bottom - 0.5 ? 'under the title' : 'beside it'} · ${fill(count) === 'rgba(0, 0, 0, 0)' ? 'no fill' : 'filled'}`,
          show: `${Math.round(show.height)}px · ${Math.round(show.width) === Math.round(rail.clientWidth - 8) ? 'full width' : 'narrower'}`,
        };
      });
      assert.deepEqual(heading, { rail: 136, title: 'Locked · whole · 20px row', count: '1.8K · under the title · no fill', show: '44px · full width' });
    });
  } finally {
    await page.close();
  }
});

test('Chromium: a step that just became up next wakes and settles; the Board’s first paint wakes nothing', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      assert.equal(await page.locator('.st-board-card.is-arrived').count(), 0);
      await page.evaluate(() => complete('wind'));
      await page.locator('.st-board-columns-column--upNext .st-board-card.is-arrived').waitFor();
      assert.deepEqual(await page.locator('.st-board-card.is-arrived').evaluateAll((cards) => cards.map((card) => [
        card.querySelector('.st-board-card-title').textContent, getComputedStyle(card).animationName,
      ])), [['Leave the dock', 'st-board-card-wake, st-board-card-settle']]);
      await page.waitForFunction(() => document.querySelectorAll('.st-board-card.is-arrived').length === 0, null, { timeout: 4000 });
    });
  } finally {
    await page.close();
  }
});

test('Chromium: focus landing on an arriving step ends its wake for good, so leaving it never replays the wake', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => complete('wind'));
      await page.locator('.st-board-card.is-arrived').focus();
      const dock = page.locator('.st-board-card[data-step-id="dock"]');
      assert.deepEqual(await dock.evaluate((card) => [card.className, getComputedStyle(card).animationName]), ['st-board-card st-board-card--upNext', 'none']);
      await page.getByRole('button', { name: 'After the Board' }).focus();
      assert.deepEqual(await dock.evaluate((card) => [card.className, getComputedStyle(card).opacity]), ['st-board-card st-board-card--upNext', '1']);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: a focused card whose step moves to another column hands focus to the new tab stop instead of the page', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card[tabindex="0"]').focus();
      assert.equal(await focused(page), 'Read the wind');
      await page.evaluate(() => complete('wind'));
      await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'dock');
      assert.deepEqual([await focused(page), await page.evaluate(() => document.activeElement.tabIndex)], ['Leave the dock', 0]);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: as cards above the view settle to their measured heights, what is in view stays where it was', async () => {
  await ready;
  // Every third excerpt is set in the widest glyphs, so its estimate falls a line short until the card is measured.
  const words = 'Work out departure arrival and the fallback harbour for each gate before you commit to the route plan a coastal passage'.split(' ');
  const text = (seed, count) => Array.from({ length: count }, (_, index) => words[(seed * 7 + index) % words.length]).join(' ');
  const nodes = Array.from({ length: 1500 }, (_, index) => ({
    id: `d${index}`, label: text(index, 1 + (index % 9)), prerequisites: [],
    description: index % 3 === 0 ? 'MMMM WWWW MMMM WWWW MMMM WWWW MMMM WWWW MMMM WWWW' : text(index + 2, 2 + ((index * 7) % 26)),
  }));
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop', nodes, completed: nodes.map((node) => node.id) });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Show all 1,500' }).click();
      const scroller = page.locator('.st-board-columns');
      await scroller.evaluate((scroller) => { scroller.scrollTop = 80000; });
      const anchor = await page.waitForFunction((scroller) => [...scroller.querySelectorAll('.st-board-columns-column--done .st-board-card')]
        .find((card) => card.getBoundingClientRect().top >= scroller.getBoundingClientRect().top + 60) ?? false, await scroller.elementHandle());
      const top = () => anchor.evaluate((card) => card.getBoundingClientRect().top);
      const before = await top();
      // The wheel scrolls as a person does: the Board hears of each scroll in the frame it lands, before its next work.
      const box = await scroller.boundingBox();
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      for (let step = 0; step < 4; step += 1) {
        const from = await top();
        await page.mouse.wheel(0, -150);
        await page.waitForFunction(([card, from]) => card.getBoundingClientRect().top !== from, [anchor, from]);
        await page.evaluate(async () => { for (let frame = 0; frame < 3; frame += 1) await new Promise((resolve) => requestAnimationFrame(resolve)); });
      }
      assert.deepEqual({ connected: await anchor.evaluate((card) => card.isConnected), drift: Math.round(await top() - before - 600) }, { connected: true, drift: 0 });
    });
  } finally {
    await page.close();
  }
});

test('Chromium: a later change that brings no arrival leaves the wake on its first clock', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => complete('wind'));
      await page.locator('.st-board-card.is-arrived').waitFor();
      const woke = Date.now();
      await page.waitForTimeout(1600);
      await page.evaluate(() => complete('bowline'));
      await page.waitForFunction(() => document.querySelectorAll('.st-board-card.is-arrived').length === 0, null, { timeout: 2000 });
      assert.ok(Date.now() - woke < 3000, `the wake settled ${Date.now() - woke} ms after it began`);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: with reduced motion an arriving step only fades in', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop', reducedMotion: 'reduce' });
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => complete('wind'));
      await page.locator('.st-board-card.is-arrived').waitFor();
      assert.equal(await page.locator('.st-board-card.is-arrived').evaluate((card) => getComputedStyle(card).animationName), 'st-board-card-fade');
    });
  } finally {
    await page.close();
  }
});

test('Chromium: 5,000 steps render a window per column; End and Home rove past unrendered cards, and a selected card always renders', async () => {
  await ready;
  const nodes = coastalNodes();
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop', nodes, completed: nodes.slice(0, 3200).map((node) => node.id) });
  try {
    await withBrowserErrors(page, async () => {
      const rendered = () => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('[data-column]')]
        .map((column) => [column.dataset.column, column.querySelectorAll('.st-board-card').length])));
      assert.deepEqual(await rendered(), { locked: 49, upNext: 19, done: 12 });

      await page.getByRole('button', { name: 'Show all 3,200' }).click();
      assert.equal(await focused(page), 'Done 3187');
      await page.keyboard.press('End');
      await page.waitForFunction(() => document.activeElement.textContent.startsWith('Done 0'));
      const done = await page.locator('.st-board-columns').evaluate((scroller) => {
        const view = scroller.getBoundingClientRect();
        const card = document.activeElement.getBoundingClientRect();
        return { inView: card.top >= view.top && card.bottom <= view.bottom, rendered: scroller.querySelectorAll('.st-board-columns-column--done .st-board-card').length };
      });
      assert.equal(done.inView, true);
      assert.ok(done.rendered <= 80, `${done.rendered} Done cards rendered`);
      await page.keyboard.press('Home');
      assert.equal(await focused(page), 'Done 3199');

      await page.evaluate(() => selectElsewhere('l1500'));
      assert.equal(await page.locator('.st-board-card[aria-current="true"] .st-board-card-title').textContent(), 'Locked 1500');
      assert.deepEqual(await events(page), ['roadmap_board_done_expand {"band":"desktop"}']);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: scrolling the Board end to end through a 1,770-card column keeps its window small and its heading sticky', async (t) => {
  await ready;
  const nodes = coastalNodes();
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop', nodes, completed: nodes.slice(0, 3200).map((node) => node.id) });
  try {
    await withBrowserErrors(page, async () => {
      const run = await page.locator('.st-board-columns').evaluate(async (scroller) => {
        const column = scroller.querySelector('.st-board-columns-column--locked');
        const longTasks = [];
        new PerformanceObserver((list) => longTasks.push(...list.getEntries().map((entry) => entry.duration))).observe({ type: 'longtask' });
        const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
        let most = 0;
        const started = performance.now();
        for (let top = 0; top < scroller.scrollHeight; top += 1000) {
          scroller.scrollTop = top;
          await frame();
          await frame();
          most = Math.max(most, column.querySelectorAll('.st-board-card').length);
        }
        const heading = column.querySelector('.st-board-columns-heading').getBoundingClientRect().top - scroller.getBoundingClientRect().top;
        const last = column.querySelector('.st-board-item:last-of-type .st-board-card-title')?.textContent;
        return { most, heading, last, frames: Math.ceil(scroller.scrollHeight / 1000), ms: Math.round(performance.now() - started), longTasks };
      });
      t.diagnostic(`1,770-card Locked: ${run.frames} scroll steps in ${run.ms} ms, at most ${run.most} cards rendered, ${run.longTasks.length} long tasks (${run.longTasks.map(Math.round).join(', ') || 'none'} ms)`);
      assert.ok(run.most <= 80, `${run.most} cards rendered at once`);
      assert.deepEqual([run.heading, run.last], [0, 'Locked 1769']);
    });
  } finally {
    await page.close();
  }
});


test('Chromium: C completes only a focused Up next card and leaves focus in Up next on the card that takes its place', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card[data-step-id="dock"]').focus();
      await page.keyboard.press('c');
      assert.equal(await page.locator('[data-column="locked"] .st-board-card[data-step-id="dock"]').count(), 1);
      await page.locator('.st-board-card[data-step-id="wind"]').focus();
      await page.keyboard.press('c');
      await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'dock');
      assert.deepEqual(await page.evaluate(() => ({
        focused: [document.activeElement.closest('[data-column]').dataset.column, document.activeElement.dataset.stepId, document.activeElement.tabIndex],
        upNext: [...document.querySelectorAll('[data-column="upNext"] .st-board-card')].map((card) => card.dataset.stepId),
        done: [...document.querySelectorAll('[data-column="done"] .st-board-card')].map((card) => card.dataset.stepId),
      })), { focused: ['upNext', 'dock', 0], upNext: ['dock', 'bowline'], done: ['wind', 'rig', 'parts', 'course'] });
      await page.locator('[data-column="done"] .st-board-card[data-step-id="wind"]').focus();
      await page.keyboard.press('c');
      assert.equal(await page.locator('[data-column="done"] .st-board-card[data-step-id="wind"]').count(), 1);
    });
  } finally { await page.close(); }
});


test('Chromium: pressing a ring completes its step without opening it, and focus goes to the card that takes its place', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Complete Read the wind' }).click();
      await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'dock');
      assert.deepEqual(await page.evaluate(() => ({
        opened: window.selected,
        focused: document.activeElement.closest('[data-column]').dataset.column,
        done: [...document.querySelectorAll('[data-column="done"] .st-board-card')].map((card) => card.dataset.stepId),
      })), { opened: null, focused: 'upNext', done: ['wind', 'rig', 'parts', 'course'] });
    });
  } finally { await page.close(); }
});

test('Chromium: pointing at a step lights only the steps around it, moves nothing, and a touch lights nothing', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      const boxes = () => page.locator('.st-board-item').evaluateAll((items) => items.map((item) => JSON.stringify(item.getBoundingClientRect())));
      const resting = await boxes();
      await page.evaluate(() => {
        window.redrawn = new Set();
        new MutationObserver((changes) => changes.forEach((change) => window.redrawn.add(change.target.closest('.st-board-item').dataset.stepId)))
          .observe(document.querySelector('.st-board-columns'), { subtree: true, childList: true, attributes: true, attributeFilter: ['data-light'] });
      });

      await page.locator('.st-board-card[data-step-id="triangle"]').hover();
      await page.locator('.st-board-step[data-light="needed"]').waitFor();
      assert.deepEqual(await page.locator('.st-board-step[data-light]').evaluateAll((steps) => steps.map((step) => (
        `${step.parentElement.dataset.stepId} ${step.dataset.light} ${step.querySelector('.st-board-around')?.textContent ?? ''}`))), [
        'dock needed Needed first · 1 to go', 'triangle here ', 'solo after Comes after · 4 to go',
      ]);
      assert.deepEqual(await page.evaluate(() => [...window.redrawn].sort()), ['dock', 'solo', 'triangle']);
      assert.deepEqual(await boxes(), resting);

      await page.mouse.move(1, 899);
      await page.waitForFunction(() => document.querySelector('.st-board-step[data-light]') === null);
      await page.locator('.st-board-card[data-step-id="triangle"]').dispatchEvent('pointermove', { pointerType: 'touch' });
      assert.equal(await page.locator('.st-board-step[data-light]').count(), 0);
    });
  } finally { await page.close(); }
});

test('Chromium: the ring holds 3:1 on its card, at rest and under the pointer, in every kind by day and by night', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop', completed: [],
    nodes: ['terracotta', 'olive', 'gold', 'sky', 'brick', 'plum'].map((color) => ({ id: color, label: color, prerequisites: [], color })) });
  try {
    await withBrowserErrors(page, async () => {
      const low = await page.evaluate(() => ['light', 'dark'].flatMap((theme) => {
        document.documentElement.dataset.theme = theme;
        const probe = document.querySelector('.st-board').appendChild(document.createElement('i'));
        const luminance = (colour) => {
          probe.style.color = colour;
          return getComputedStyle(probe).color.match(/[\d.]+/g).slice(0, 3).map((channel) => channel / 255)
            .map((channel) => (channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4))
            .reduce((sum, channel, index) => sum + channel * [0.2126, 0.7152, 0.0722][index], 0);
        };
        return [...document.querySelectorAll('.st-board-ring')].flatMap((ring) => ['--surface-card', '--surface-hover', '--surface-sunken'].flatMap((ground) => {
          const pair = [luminance(getComputedStyle(ring, '::before').borderTopColor), luminance(`var(${ground})`)].sort((a, b) => b - a);
          const ratio = (pair[0] + 0.05) / (pair[1] + 0.05);
          return ratio >= 3 ? [] : [`${theme} ${ring.getAttribute('aria-label')} on ${ground} ${ratio.toFixed(2)}`];
        }));
      }));
      assert.deepEqual(low, []);
      assert.equal(await page.locator('.st-board-ring').count(), 6);
    });
  } finally { await page.close(); }
});

test('Chromium: a loading Board can mount its columns without a stale null displayed board', async () => {
  await ready;
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  try {
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/board-columns-test`);
      await page.waitForFunction(() => window.entryReady);
      await page.evaluate(() => openLoadingBoard([{ id: 'one', label: 'First step', prerequisites: [] }]));
      await page.waitForFunction(() => window.finishLoading);
      await page.evaluate(() => finishLoading());
      await page.locator('.st-board-card[data-step-id="one"]').waitFor();
    });
  } finally { await page.close(); }
});


test('Chromium: first creation never shows a completed empty roadmap during regroup', async () => {
  await ready;
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  try {
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/board-columns-test`);
      await page.waitForFunction(() => window.entryReady);
      await page.evaluate(() => openFirstCreate());
      await page.waitForFunction(() => window.createFirstStep);
      await page.evaluate(() => {
        window.completedEmpty = false;
        const observer = new MutationObserver(() => { window.completedEmpty ||= document.body.textContent.includes('All 0 steps done'); });
        observer.observe(document.getElementById('root'), { subtree: true, childList: true });
        createFirstStep();
      });
      await page.locator('.st-board-card[data-step-id="one"]').waitFor();
      assert.equal(await page.evaluate(() => window.completedEmpty), false);
    });
  } finally { await page.close(); }
});


test('Chromium: refused C keeps focus recovery available for a later remote completion', async () => {
  await ready;
  const page = await openBoardPage({ viewport: { width: 1440, height: 900 }, band: 'desktop' });
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card[data-step-id="wind"]').focus();
      await page.evaluate(() => { window.refuseCompletion = true; });
      await page.keyboard.press('c');
      assert.equal(await focused(page), 'Read the wind');
      await page.evaluate(() => { window.refuseCompletion = false; complete('wind'); });
      await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'dock');
      assert.deepEqual([await focused(page), await page.evaluate(() => document.activeElement.tabIndex)], ['Leave the dock', 0]);
    });
  } finally { await page.close(); }
});

const DELETE_CLOCK = new Date('2026-11-02T12:00:00Z');

async function openDeletePage(owner) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' });
  await page.clock.install({ time: new Date(DELETE_CLOCK.getTime() - 60000) });
  await page.clock.pauseAt(DELETE_CLOCK);
  await page.goto(`${origin}/board-columns-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate((editable) => window.openDeleteBoard(editable), owner);
  await page.locator('.st-board-card[data-step-id="wind"]').waitFor();
  return page;
}

for (const key of ['Backspace', 'Delete']) {
  test(`Chromium: focused owner ${key} holds one delete, projects every column and recovers focus before Undo`, async () => {
    await ready;
      const page = await openDeletePage(true);
    try {
      await withBrowserErrors(page, async () => {
        await page.locator('.st-board-card[data-step-id="wind"]').focus();
        await page.keyboard.press(key);
        await page.locator('output[data-held="yes"]').waitFor();
        await page.clock.runFor(150);
        await page.waitForFunction(() => document.activeElement?.dataset.stepId === 'dock');
        assert.deepEqual(await page.evaluate(() => window.inspectDeleteBoard()), {
          held: ['wind'],
          nodes: [{ id: 'course', prerequisites: [] }, { id: 'dock', prerequisites: ['course'] }],
          calls: [['event', 'roadmap_board_delete', { step: 'held', door: 'key', view: 'board' }]],
          toast: { message: 'Read the wind deleted', holdMs: 9000 },
        });
        assert.deepEqual(await page.locator('[data-column]').evaluateAll((columns) => columns.map((column) => ({
          column: column.dataset.column,
          cards: [...column.querySelectorAll('.st-board-card')].map((card) => card.dataset.stepId),
        }))), [
          { column: 'locked', cards: [] }, { column: 'upNext', cards: ['dock'] }, { column: 'done', cards: ['course'] },
        ]);
        assert.deepEqual(await page.evaluate(() => ({ id: document.activeElement.dataset.stepId, tabIndex: document.activeElement.tabIndex })), {
          id: 'dock', tabIndex: 0,
        });
        await page.clock.runFor(8849);
        assert.deepEqual(await page.evaluate(() => window.deleteCalls), [['event', 'roadmap_board_delete', { step: 'held', door: 'key', view: 'board' }]]);
        await page.getByRole('button', { name: 'Undo', exact: true }).evaluate((button) => button.click());
        await page.locator('output[data-held="no"]').waitFor({ state: 'attached' });
        await page.clock.runFor(10000);
        await page.locator('.st-board-card[data-step-id="wind"]').waitFor();
        assert.deepEqual(await page.evaluate(() => window.inspectDeleteBoard()), {
          held: [],
          nodes: [
            { id: 'course', prerequisites: [] }, { id: 'wind', prerequisites: ['course'] }, { id: 'dock', prerequisites: ['wind'] },
          ],
          calls: [
            ['event', 'roadmap_board_delete', { step: 'held', door: 'key', view: 'board' }],
            ['event', 'roadmap_board_undo', { act: 'delete' }],
          ],
          toast: null,
        });
      });
    } finally { await page.close(); }
  });
}

for (const refusal of ['sole root', 'reader', 'typing', 'covered']) {
  test(`Chromium: ${refusal} refuses Board keyboard deletion without a hold, write or event`, async () => {
    await ready;
      const page = await openDeletePage(refusal !== 'reader');
    try {
      await withBrowserErrors(page, async () => {
        if (refusal === 'covered') {
          await page.evaluate(() => window.coverDeleteBoard(true));
          await page.getByRole('dialog').waitFor();
        }
        if (refusal === 'typing') {
          await page.getByRole('textbox', { name: 'Step note' }).focus();
          await page.keyboard.press('End');
        } else {
          const id = refusal === 'sole root' ? 'course' : 'wind';
          await page.locator(`.st-board-card[data-step-id="${id}"]`).focus();
        }
        await page.keyboard.press('Backspace');
        await page.keyboard.press('Delete');
        await page.clock.runFor(10000);
        assert.deepEqual(await page.evaluate(() => window.inspectDeleteBoard()), {
          held: [],
          nodes: [
            { id: 'course', prerequisites: [] }, { id: 'wind', prerequisites: ['course'] }, { id: 'dock', prerequisites: ['wind'] },
          ],
          calls: [],
          toast: null,
        });
        assert.equal(await page.locator('.st-board-card').count(), 3);
        if (refusal === 'typing') assert.equal(await page.getByRole('textbox', { name: 'Step note' }).inputValue(), 'Draf');
      });
    } finally { await page.close(); }
  });
}
