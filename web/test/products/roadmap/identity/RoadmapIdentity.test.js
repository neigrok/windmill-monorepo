import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { beacon, withBrowserErrors, learnToSailNodes, boardEvents as events, focusedBoardStep as focused, boardColumns as columnsOf } from '../browserFixture.js';

import { DEMO_BYLINE, LABELS, ROADMAP_VERBS } from '../../../../src/products/roadmap/copy.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useCallback, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import '/src/products/roadmap/board/board.css';
import { RoadmapIdentity } from '/src/products/roadmap/identity/RoadmapIdentity.jsx';
import { useViewMode } from '/src/products/roadmap/room/useViewMode.js';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { boardKey } from '/src/products/roadmap/shortcuts/shortcutMap.js';
import { Board, BoardQuery } from '/src/products/roadmap/board/Board.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { TreeSwitcher } from '/src/products/roadmap/identity/TreeSwitcher.jsx';
const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: [
  { id: 'wind', label: 'Read the wind', color: 'sky', prerequisites: [], description: 'An excerpt that stays off the compact row.' },
  { id: 'bowline', label: 'Tie a bowline', color: 'olive', prerequisites: [] },
  { id: 'dock', label: 'Leave the dock', color: 'terracotta', prerequisites: ['wind'] },
] });
const cards = new Board(tree, { completed: new Set() }).upNext.cards;
const record = (verb) => () => window.calls.push({ verb,
  popover: document.querySelectorAll('.st-roadmap-next').length,
  focused: document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent,
});
const listTrees = () => Promise.resolve([]);
const sheet = { current: { id: 'sail', title: 'Learn to sail', done: 3, total: 8, dominantKind: 'sky' }, listTrees,
  onPickTree: record('pick'), onNewRoadmap: record('new'), onBrowse: record('browse') };
const bottom = (value) => { window.bottom = value; };
// The host plays the room: the row is handed the reading of the width of the box it stands in, as the room hands it.
function Room({ initial }) {
  const frame = useRef(null);
  const { fullDesktop } = useViewMode(frame);
  const [options, setOptions] = useState(initial);
  const [query, setQuery] = useState(() => new BoardQuery());
  const [selectedId, setSelectedId] = useState(null);
  const [rowBottom, setRowBottom] = useState(0);
  const reportBottom = useCallback((value) => { bottom(value); setRowBottom(value); }, []);
  const [boardTree] = useState(() => initial.nodes ? new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: initial.nodes }) : tree);
  const [completed] = useState(() => new Set(initial.completed ?? []));
  const [completedAt] = useState(() => Object.fromEntries([...completed].map((id, index) => [id, index + 1])));
  window.clearQuery = () => setQuery((current) => current.without('search'));
  window.patch = (change) => setOptions((current) => ({ ...current, ...change }));
  const props = { band: 'desktop', fullDesktop, role: 'owner', view: 'board', title: 'Learn to sail', progress: { done: 3, total: 8 },
    onSwitchView: (view) => setOptions((current) => ({ ...current, view })),
    find: { query, onQuery: setQuery },
    sheet, next: options.view === 'tree' ? { count: cards.length, cards, onOpen: (id) => { window.picked = id; record('next')(); } } : null,
    onBottom: reportBottom, ...options };
  if (options.switcher) props.switcher = React.createElement(TreeSwitcher, { current: { ...sheet.current, title: props.title }, listTrees });
  if (options.guide) props.guide = React.createElement('button', { type: 'button', className: 'guide-stand-in' }, 'Guide');
  if (options.noFind) props.find = null;
  if (options.noNext) props.next = null;
  if (options.manyNext) props.next = { count: 30, cards: Array.from({ length: 30 }, (_, index) => ({ ...cards[0], id: 'step-' + index })), onOpen: record('next') };
  return React.createElement('div', { ref: frame, style: { position: 'relative', top: 50, height: 'calc(100vh - 50px)', '--content-safe-area-top': '0px' } },
    React.createElement(RoadmapIdentity, props),
    options.board && React.createElement('div', { className: 'st-view-layer--board is-active', style: { height: '100%' } },
      React.createElement(BoardView, { tree: options.boardLoading ? null : boardTree, loading: options.boardLoading, completed, completedAt, selectedId, onAnchor: setSelectedId,
        onSelect: setSelectedId, breakpoint: props.band, active: true, topInset: rowBottom, query, onQuery: setQuery })),
    React.createElement('button', { id: 'outside', style: { position: 'absolute', top: 500, left: 20 } }, 'Outside'));
}
window.addEventListener('keydown', (event) => {
  const field = document.activeElement;
  const typing = field && (field.tagName === 'INPUT' || field.tagName === 'TEXTAREA' || field.isContentEditable);
  const action = boardKey(event, { typing });
  if (action === 'find') {
    event.preventDefault();
    document.querySelector('.st-roadmap-identity .st-board-find-input')?.focus();
  }
  if (action === 'switch') (window.switches ??= []).push('tree');
});
window.openRow = (initial) => {
  window.events = [];
  window.calls = [];
  createRoot(document.getElementById('root')).render(React.createElement(Room, { initial }));
};
window.entryReady = true;
`;
let server, browser, origin;
let ready;
function start() {
  ready ??= (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-roadmap-identity-test`,
    plugins: [catalogImports(), { name: 'roadmap-identity-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/roadmap-identity-entry.js') return '\0roadmap-identity-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0roadmap-identity-beacon';
      },
      load(id) {
        if (id === '\0roadmap-identity-entry') return entry;
        if (id === '\0roadmap-identity-beacon') return beacon;
      },
      configureServer(server) {
        server.middlewares.use('/roadmap-identity-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Roadmap identity test</title><div id="root"></div><script type="module" src="/roadmap-identity-entry.js"></script>');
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

async function openRow(width, options = {}) {
  await start();
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/roadmap-identity-test`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate((initial) => window.openRow(initial), options);
    await page.locator('.st-roadmap-identity').waitFor();
  });
  return page;
}
const focus = (page) => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent);
const names = (page) => page.locator('.st-roadmap-identity button').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label') ?? button.textContent));

test('Chromium: tablet Board loading holds an inert name placeholder without guessing a title', async () => {
  for (const width of [744, 1023, 1024]) {
    const band = width < 1024 ? 'tablet' : 'desktop';
    const page = await openRow(width, { band, view: 'board', role: 'reader', loading: true, noFind: true });
    try {
      await page.evaluate(() => window.patch({ title: undefined, progress: null }));
      const placeholder = page.locator('.st-roadmap-title-skeleton');
      assert.equal(await placeholder.count(), band === 'tablet' ? 1 : 0);
      if (band === 'tablet') {
        assert.deepEqual(await placeholder.evaluate((node) => ({
          hidden: node.getAttribute('aria-hidden'),
          rect: [node.getBoundingClientRect().width, node.getBoundingClientRect().height],
          focusable: node.querySelectorAll('button, a, input, [tabindex]').length,
        })), { hidden: 'true', rect: [128, 24], focusable: 0 });
      }
      assert.equal(await page.locator('.st-roadmap-title').count(), 0);
      assert.equal(await page.getByRole('button', { name: 'Board' }).count(), 1);
      if (band === 'tablet') {
        assert.equal(await page.locator('.st-board-switch').evaluate((node) => node.getBoundingClientRect().left), 168);
        await page.evaluate(() => window.patch({ loading: false }));
        await page.waitForFunction(() => !document.querySelector('.st-roadmap-title-skeleton'));
        await page.evaluate(() => window.patch({ loading: true, title: 'Learn to sail' }));
        await page.waitForFunction(() => document.querySelector('.st-roadmap-title')?.textContent === 'Learn to sail');
        assert.equal(await page.locator('.st-roadmap-title-skeleton').count(), 0);
        await page.evaluate(() => window.patch({ title: undefined, loading: true, view: 'tree' }));
        await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.view === 'tree');
        assert.equal(await page.locator('.st-roadmap-title-skeleton').count(), 0);
      }
    } finally {
      await page.close();
    }
  }
});

test('Chromium: tablet identity, filter placeholders and loading rail align under the row', async () => {
  const page = await openRow(744, { band: 'tablet', view: 'board', role: 'reader', loading: true, board: true, boardLoading: true, noFind: true });
  try {
    await page.evaluate(() => window.patch({ title: undefined, progress: null }));
    await page.locator('.st-roadmap-title-skeleton').waitFor();
    assert.deepEqual(await page.evaluate(() => {
      const rect = (selector) => {
        const box = document.querySelector(selector).getBoundingClientRect();
        return [box.x, box.y, box.width, box.height].map(Math.round);
      };
      return {
        identity: rect('.st-roadmap-title-skeleton'),
        filter: rect('.st-board-skeleton-filter'),
        rail: rect('.st-board-columns-rail--done').slice(0, 3),
        deck: [...document.querySelectorAll('.st-board-columns-deck-card')].map((node) => Math.round(node.getBoundingClientRect().height)),
      };
    }), { identity: [24, 70, 128, 24], filter: [24, 118, 696, 36], rail: [584, 170, 136], deck: [48, 48, 52] });
  } finally {
    await page.close();
  }
});

for (const width of [1440, 1024, 744]) {
  for (const role of ['owner', 'reader']) {
    test(`Chromium: the ${width} ${role} row follows its approved variant`, async () => {
      const band = width === 744 ? 'tablet' : 'desktop';
      const page = await openRow(width, { role, band });
      try {
        await withBrowserErrors(page, async () => {
          const foldedFind = width < 1280 ? ['Find a step'] : [];
          assert.deepEqual(await names(page), ['Board', 'Graph', ...foldedFind], 'the room\'s verbs are the head\'s');
          assert.deepEqual(await page.locator('.st-board-switch-option').allTextContents(), ['Board', 'Graph'], 'each view names itself');
          assert.equal(await page.getByRole('searchbox', { name: 'Find a step' }).count(), width >= 1280 ? 1 : 0);
          assert.equal(await page.locator('.st-roadmap-progress').getAttribute('aria-label'), '3 of 8 steps done');
          assert.equal(await page.locator('.st-roadmap-progress').textContent(), '3/8');
          assert.equal(await page.locator('.st-roadmap-identity').evaluate((row) => row.scrollWidth <= row.clientWidth), true);
          assert.deepEqual(await page.evaluate(() => ({ reported: window.bottom, local: document.querySelector('.st-roadmap-identity').offsetHeight, viewport: document.querySelector('.st-roadmap-identity').getBoundingClientRect().bottom })), { reported: 64, local: 64, viewport: 114 });
        });
      } finally { await page.close(); }
    });
  }
}

test('Chromium: 1279 folds Find, 1280 exposes the field without remounting the row, and either names / in its tooltip', async () => {
  const page = await openRow(1279);
  const tooltip = () => page.locator('.st-roadmap-identity span[style*="position: absolute"]').evaluateAll((tips) => tips.map((tip) => ({ text: tip.textContent, key: tip.querySelector('kbd')?.textContent ?? null })));
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-find-toggle').hover();
      assert.deepEqual(await tooltip(), [{ text: 'Find a step/', key: '/' }]);
      assert.equal(await page.locator('.st-board-find-toggle').getAttribute('aria-keyshortcuts'), '/');
      await page.locator('.st-board-find-toggle').focus();
      await page.setViewportSize({ width: 1280, height: 900 });
      await page.getByRole('searchbox', { name: 'Find a step' }).waitFor();
      assert.deepEqual([await page.locator('.st-board-find-toggle').count(), await focus(page)], [0, 'Find a step']);
      await page.setViewportSize({ width: 1279, height: 900 });
      assert.deepEqual([await page.getByRole('searchbox').count(), await focus(page)], [1, 'Find a step']);
      await page.keyboard.press('Escape');
      await page.locator('.st-board-find-toggle').waitFor();
      await page.setViewportSize({ width: 1280, height: 900 });
      const field = page.getByRole('searchbox', { name: 'Find a step' });
      await field.waitFor();
      assert.equal(await page.locator('.st-board-find kbd').count(), 0, 'the field draws no key of its own');
      await page.getByRole('button', { name: 'Outside' }).click();
      await field.hover();
      assert.deepEqual(await tooltip(), [{ text: 'Find a step/', key: '/' }]);
      await field.focus();
      assert.deepEqual(await tooltip(), [], 'and steps aside while the field takes words');
    });
  } finally { await page.close(); }
});

test('Chromium: folded Find focuses, clears before folding, retains active search across a view change, and folds after empty blur', async () => {
  const page = await openRow(744, { band: 'tablet', view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      const input = page.getByRole('searchbox', { name: 'Find a step' });
      await page.getByRole('button', { name: 'Find a step' }).click();
      assert.equal(await focus(page), 'Find a step');
      await input.fill('wind');
      await page.evaluate(() => window.patch({ view: 'board' }));
      await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.view === 'board');
      assert.deepEqual([await input.inputValue(), await focus(page)], ['wind', 'Find a step']);
      await page.getByRole('button', { name: 'Outside' }).click();
      assert.equal(await input.inputValue(), 'wind');
      await input.focus();
      await page.keyboard.press('Escape');
      assert.deepEqual([await input.inputValue(), await focus(page)], ['', 'Find a step']);
      await page.keyboard.press('Escape');
      assert.deepEqual([await input.count(), await focus(page)], [0, 'Find a step']);
      await page.getByRole('button', { name: 'Find a step' }).click();
      await page.getByRole('button', { name: 'Outside' }).click();
      await page.locator('.st-board-find-toggle').waitFor();
      assert.equal(await input.count(), 0);
      assert.deepEqual(await page.evaluate(() => window.events), [
        { name: 'roadmap_verb', props: { verb: 'find', door: 'row', view: 'graph', band: 'tablet' } },
        { name: 'roadmap_board_search', props: undefined },
        { name: 'roadmap_board_clear', props: { what: 'search', from: 'field' } },
        { name: 'roadmap_verb', props: { verb: 'find', door: 'row', view: 'board', band: 'tablet' } },
      ]);
    });
  } finally { await page.close(); }
});

for (const width of [1440, 1024, 744]) {
  test(`Chromium: ${width} Board Find traverses to the displayed strip, and reverse Tab returns to it`, async () => {
    const page = await openRow(width, { band: width === 744 ? 'tablet' : 'desktop', board: true, switcher: true });
    try {
      await withBrowserErrors(page, async () => {
        await page.locator(width >= 1280 ? '.st-board-find-input' : '.st-board-find-toggle').focus();
        await page.keyboard.press('Tab');
        assert.equal(await focus(page), 'All');
        await page.keyboard.press('Shift+Tab');
        assert.equal(await focus(page), 'Find a step');
      });
    } finally { await page.close(); }
  });
}

test('Chromium: Next closes when focus leaves its anchor and retains its destination', async () => {
  const page = await openRow(1440, { view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Next · 2', exact: true }).click();
      await page.getByRole('button', { name: 'Outside', exact: true }).focus();
      assert.deepEqual([await page.locator('.st-roadmap-next').count(), await focus(page)], [0, 'Outside']);
      assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_whats_next')), [
        { name: 'roadmap_whats_next', props: { step: 'open', count: '2-5' } },
        { name: 'roadmap_whats_next', props: { step: 'close', count: '2-5' } },
      ]);
    });
  } finally { await page.close(); }
});

test('Chromium: Next uses Board reasons, closes on Tab out, restores focus on Escape/outside/pick, and scrolls all rows', async () => {
  const page = await openRow(1440, { view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      const next = page.getByRole('button', { name: 'Next · 2', exact: true });
      await next.click();
      assert.equal(await page.getByRole('dialog', { name: '2 up next' }).count(), 1);
      assert.deepEqual(await page.locator('.st-roadmap-next-card').allTextContents(), ['Read the windUnlocks Leave the dock', 'Tie a bowline']);
      await page.keyboard.press('Escape');
      assert.deepEqual([await page.getByRole('dialog').count(), await focus(page)], [0, 'Next · 2']);
      await next.click();
      await page.keyboard.press('Tab');
      await page.keyboard.press('Tab');
      assert.deepEqual([await page.getByRole('dialog').count(), await focus(page)], [0, 'Outside']);
      await next.click();
      await page.getByRole('button', { name: 'Outside' }).click();
      assert.deepEqual([await page.getByRole('dialog').count(), await focus(page)], [0, 'Next · 2']);
      await next.click();
      await page.locator('.st-roadmap-next-card').first().click();
      assert.deepEqual(await page.evaluate(() => ({ picked: window.picked, calls: window.calls })), { picked: 'wind', calls: [{ verb: 'next', popover: 0, focused: 'Next · 2' }] });
      assert.deepEqual(await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_whats_next')), ['open', 'close', 'open', 'close', 'open', 'close', 'open', 'pick'].map((step) => ({ name: 'roadmap_whats_next', props: { step, count: '2-5' } })));
      await page.evaluate(() => window.patch({ manyNext: true }));
      await page.getByRole('button', { name: 'Next · 30', exact: true }).click();
      assert.deepEqual(await page.locator('.st-roadmap-next-list').evaluate((list) => ({ count: list.children.length, scrolls: list.scrollHeight > list.clientHeight, tabIndex: list.tabIndex })), { count: 30, scrolls: true, tabIndex: -1 });
    });
  } finally { await page.close(); }
});

test('Chromium: Next is Graph-owner only, and absent title hides progress', async () => {
  const page = await openRow(744, { band: 'tablet', view: 'tree', noFind: true, noNext: true });
  try {
    await withBrowserErrors(page, async () => {
      assert.deepEqual(await names(page), ['Board', 'Graph']);
      await page.evaluate(() => window.patch({ noNext: false, next: { count: 0, cards: [] } }));
      assert.deepEqual(await names(page), ['Board', 'Graph']);
      await page.evaluate(() => window.patch({ next: { count: 2, cards: [] } }));
      const next = page.getByRole('button', { name: 'Next · 2', exact: true });
      await next.waitFor();
      assert.equal(await next.textContent(), '2');
      await page.evaluate(() => window.patch({ role: 'reader' }));
      await page.waitForFunction(() => document.querySelector('.st-roadmap-identity').dataset.role === 'reader');
      assert.deepEqual(await names(page), ['Board', 'Graph']);
      await page.evaluate(() => window.patch({ title: undefined, onSwitchView: null }));
      await page.waitForFunction(() => document.querySelectorAll('.st-roadmap-progress').length === 0);
      assert.deepEqual(await names(page), []);
      assert.equal(await page.getByRole('heading').count(), 0);
    });
  } finally { await page.close(); }
});

for (const role of ['owner', 'reader']) {
  test(`Chromium: the phone ${role} row has the full title, compact figure and only its view pair`, async () => {
    const page = await openRow(390, { band: 'phone', role, progress: { done: 3200, total: 5000 } });
    try {
      await withBrowserErrors(page, async () => {
        assert.deepEqual(await names(page), role === 'owner' ? ['Learn to sail', 'Board', 'Graph'] : ['Board', 'Graph']);
        assert.deepEqual(await page.locator('.st-roadmap-progress').evaluate((figure) => [figure.textContent, figure.getAttribute('aria-label')]), ['3.2K/5K', '3,200 of 5,000 steps done']);
        if (role === 'owner') {
          await page.getByRole('button', { name: 'Learn to sail' }).click();
          await page.getByRole('dialog', { name: 'Roadmap' }).waitFor();
          await page.evaluate(() => window.patch({ sheet: null }));
          await page.waitForFunction(() => document.querySelectorAll('[role="dialog"]').length === 0);
          assert.equal(await focus(page), 'Learn to sail');
          await page.evaluate(() => window.patch({ role: 'reader', onSwitchView: null }));
          await page.waitForFunction(() => document.querySelectorAll('[role="dialog"]').length === 0);
          assert.equal(await focus(page), 'Learn to sail');
        } else {
          assert.equal(await page.getByRole('heading', { name: 'Learn to sail' }).count(), 1);
        }
      });
    } finally { await page.close(); }
  });
}

test('Chromium: from 744px an owner\'s title and a reader\'s say the roadmap\'s name alike, 20px semibold from the row\'s 24px edge, the owner\'s in a pill 8px out', async () => {
  for (const width of [744, 1440]) {
    for (const role of ['owner', 'reader']) {
      const page = await openRow(width, { band: width < 1024 ? 'tablet' : 'desktop', role, switcher: role === 'owner' });
      try {
        await withBrowserErrors(page, async () => {
          assert.deepEqual(await page.locator('.st-roadmap-identity').evaluate((row) => {
            const edge = row.getBoundingClientRect().left;
            const pill = row.querySelector('.st-roadmap-switcher button');
            const words = pill ? pill.querySelector('span') : row.querySelector('h1');
            const style = getComputedStyle(words);
            return {
              words: words.getBoundingClientRect().left - edge,
              pill: pill && pill.getBoundingClientRect().left - edge,
              font: `${style.fontWeight} ${style.fontSize}/${style.lineHeight}`,
              tracking: style.letterSpacing,
            };
          }), { words: 24, pill: role === 'owner' ? 16 : null, font: '600 20px/28px', tracking: '-0.28px' }, `${role} at ${width}`);
        });
      } finally { await page.close(); }
    }
  }
});

test('Chromium: the existing TreeSwitcher truncates a long title while expanded Find and Next fit', async () => {
  const title = 'Coastal navigation handbook for every anchorage and harbor on the entire coastline';
  const page = await openRow(744, { band: 'tablet', view: 'tree', title, switcher: true, progress: { done: 3200, total: 5000 }, manyNext: true });
  try {
    await withBrowserErrors(page, async () => {
      const switcher = page.locator('.st-roadmap-switcher > div > button');
      assert.equal(await switcher.textContent(), title);
      await page.getByRole('button', { name: 'Find a step' }).click();
      const bounds = await page.locator('.st-roadmap-identity').evaluate((row) => ({
        fits: row.scrollWidth <= row.clientWidth,
        truncated: (() => {
          const text = row.querySelector('.st-roadmap-switcher button > span');
          return text.scrollWidth > text.clientWidth;
        })(),
        next: row.querySelector('.st-roadmap-chip').getBoundingClientRect().right <= row.getBoundingClientRect().right,
      }));
      assert.deepEqual(bounds, { fits: true, truncated: true, next: true });
    });
  } finally { await page.close(); }
});

test('Chromium: clearing a blurred folded Find from the Board folds the empty field', async () => {
  const page = await openRow(744, { band: 'tablet' });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Find a step' }).click();
      await page.getByRole('searchbox', { name: 'Find a step' }).fill('wind');
      await page.getByRole('button', { name: 'Outside' }).click();
      assert.equal(await page.getByRole('searchbox', { name: 'Find a step' }).inputValue(), 'wind');
      await page.evaluate(() => window.clearQuery());
      await page.locator('.st-board-find-toggle').waitFor();
      assert.deepEqual([await page.getByRole('searchbox').count(), await focus(page)], [0, 'Outside']);
    });
  } finally { await page.close(); }
});

test('Chromium: desktop trigger tooltips disappear while their overlays open without remounting the triggers', async () => {
  const page = await openRow(1440, { view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      for (const name of ['Next · 2']) {
        const trigger = page.getByRole('button', { name, exact: true });
        await trigger.hover();
        const tooltip = trigger.locator('..').locator(':scope > span');
        await tooltip.waitFor();
        assert.equal(await tooltip.textContent(), name);
        await trigger.evaluate((button) => { window.triggerBefore = button; });
        await trigger.click();
        assert.equal(await tooltip.count(), 0);
        assert.equal(await trigger.evaluate((button) => button === window.triggerBefore), true);
        await page.keyboard.press('Escape');
      }
    });
  } finally { await page.close(); }
});

test('Chromium: tablet row controls have no hover tooltips', async () => {
  const page = await openRow(744, { band: 'tablet', view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      for (const name of ['Board', 'Graph', 'Next · 2']) {
        const trigger = page.getByRole('button', { name, exact: true });
        await trigger.hover();
        assert.equal(await trigger.locator('..').locator(':scope > span').count(), 0);
      }
    });
  } finally { await page.close(); }
});

test('Chromium: a Next pick records one outcome with its opening count bucket', async () => {
  const page = await openRow(1440, { view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Next · 2', exact: true }).click();
      await page.evaluate(() => window.patch({ manyNext: true }));
      await page.getByRole('button', { name: 'Next · 30', exact: true }).waitFor();
      await page.locator('.st-roadmap-next-card').first().click();
      assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_whats_next')), [
        { name: 'roadmap_whats_next', props: { step: 'open', count: '2-5' } },
        { name: 'roadmap_whats_next', props: { step: 'pick', count: '2-5' } },
      ]);
    });
  } finally { await page.close(); }
});

test('Chromium: / focuses Find a step; a search narrows every column and emits once committed; Escape clears, then leaves', async () => {
  await start();
  const errors = [];
  const page = await openRow(1440, { role: 'reader', board: true, nodes: learnToSailNodes, completed: ['course', 'parts', 'rig'] });
  page.on('pageerror', (error) => errors.push(error.message));
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card').first().focus();
      await page.keyboard.press('/');
      await page.keyboard.type('wind g/');
      assert.deepEqual([await page.locator('.st-board-find-input').inputValue(), await page.evaluate(() => window.switches ?? [])], ['wind g/', []]);
      await page.keyboard.press('Backspace');
      await page.keyboard.press('Backspace');
      await page.keyboard.press('Backspace');
      await page.keyboard.press('Enter');
      await page.keyboard.press('Enter');
      assert.deepEqual(await columnsOf(page), ['locked: “No steps match “wind”” · Clear search', 'upNext: Read the wind', 'done: “No steps match “wind”” · Clear search']);

      await page.keyboard.press('Escape');
      assert.deepEqual([await page.locator('.st-board-find-input').inputValue(), await page.evaluate(() => document.activeElement.className)], ['', 'st-board-find-input']);
      await page.keyboard.press('Escape');
      assert.equal(await page.evaluate(() => document.activeElement === document.body), true);
      await page.keyboard.press('g');
      assert.deepEqual(await page.evaluate(() => window.switches ?? []), ['tree']);

      await page.keyboard.press('/');
      await page.keyboard.type('astronomy');
      assert.deepEqual(await columnsOf(page), ['locked: ', 'upNext: “No steps match “astronomy”” · Clear search', 'done: ']);
      await page.getByRole('button', { name: 'Clear search' }).last().click();
      assert.equal(await focused(page), 'Leave the dock');
      assert.deepEqual(await events(page), [
        'roadmap_board_search undefined',
        'roadmap_board_clear {"what":"search","from":"field"}',
        'roadmap_board_search undefined',
        'roadmap_board_clear {"what":"search","from":"empty"}',
      ]);
      assert.deepEqual(errors, []);
    });
  } finally {
    await page.close();
  }
});

for (const [width, band] of [[1440, 'desktop'], [1024, 'desktop'], [744, 'tablet'], [390, 'phone']]) {
  test(`Chromium: demo ${width} has one sample byline and reader controls`, async () => {
    const title = 'Coastal navigation handbook for every harbor and anchorage';
    const page = await openRow(width, { band, role: 'demo', view: 'tree', title });
    try {
      await withBrowserErrors(page, async () => {
        const row = page.locator('.st-roadmap-identity');
        const byline = width < 744 ? DEMO_BYLINE.phone : DEMO_BYLINE.wide;
        assert.deepEqual(await row.locator('.st-roadmap-sample').allTextContents(), [byline]);
        assert.equal(await row.getByRole('heading', { name: title, exact: true }).count(), 1);
        assert.deepEqual(await row.evaluate((element) => [...element.children].slice(0, 2).map((child) => child.className)),
          width < 744 ? ['st-roadmap-sample', 'st-roadmap-context'] : ['st-roadmap-context', 'st-roadmap-sample']);
        assert.equal(await row.locator('[aria-haspopup]').count(), 0);
        assert.equal(await row.locator('.st-roadmap-chip').filter({ hasText: 'Next' }).count(), 0);
        assert.equal(await row.getByRole('button', { name: ROADMAP_VERBS.shareRoadmap, exact: true }).count(), 0, 'Share and Fork are the head\'s');
        assert.equal(await row.getByRole('button', { name: ROADMAP_VERBS.fork, exact: true }).count(), 0);
        assert.equal(await row.evaluate((element) => element.scrollWidth <= element.clientWidth), true);
        if (width === 744 || width === 1024) {
          await row.getByRole('button', { name: LABELS.findStep, exact: true }).click();
          assert.equal(await row.getByRole('searchbox', { name: LABELS.findStep, exact: true }).count(), 1);
          assert.equal(await row.evaluate((element) => element.scrollWidth <= element.clientWidth), true);
        }
      });
    } finally { await page.close(); }
  });
}

for (const [width, band] of [[1440, 'desktop'], [744, 'tablet']]) {
  test(`Chromium: a visitor's guide stands beside the plain title, before progress, at ${width}`, async () => {
    const page = await openRow(width, { band, role: 'reader', guide: true });
    try {
      await withBrowserErrors(page, async () => {
        assert.deepEqual(await page.locator('.st-roadmap-identity').evaluate((row) => [...row.children].slice(0, 4).map((child) => child.className)),
          ['st-roadmap-context', 'guide-stand-in', 'st-roadmap-progress', 'st-board-switch st-board-switch--wide']);
        assert.equal(await page.getByRole('heading', { name: 'Learn to sail', exact: true }).count(), 1);
        await page.evaluate(() => window.patch({ title: undefined }));
        await page.waitForFunction(() => !document.querySelector('.guide-stand-in'));
      });
    } finally { await page.close(); }
  });
}

test('Chromium: the phone owner\'s title shows its ⌄ and opens the roadmap sheet, which holds no verbs', async () => {
  const page = await openRow(390, { band: 'phone', role: 'owner' });
  try {
    await withBrowserErrors(page, async () => {
      const title = page.getByRole('button', { name: 'Learn to sail', exact: true });
      assert.deepEqual(await title.evaluate((button) => ({ popup: button.getAttribute('aria-haspopup'), chevron: button.querySelectorAll('svg').length, text: button.textContent })),
        { popup: 'dialog', chevron: 1, text: 'Learn to sail' });
      await title.click();
      const sheet = page.getByRole('dialog', { name: 'Roadmap' });
      await sheet.waitFor();
      for (const verb of [ROADMAP_VERBS.askAI, ROADMAP_VERBS.shareRoadmap, ROADMAP_VERBS.export, ROADMAP_VERBS.roadmapSettings, ROADMAP_VERBS.activity]) {
        assert.equal(await sheet.getByRole('button', { name: verb }).count(), 0, `${verb} is the head's`);
      }
    });
  } finally { await page.close(); }
});
