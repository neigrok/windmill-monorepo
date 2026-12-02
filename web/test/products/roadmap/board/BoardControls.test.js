import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { register } from 'node:module';
import { beacon, withBrowserErrors, learnToSailNodes, boardEvents as events, focusedBoardStep as focused, boardColumns as columnsOf } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { NewStep, BulkBar } = await import('../../../../src/products/roadmap/board/BoardControls.jsx');

test('NewStep — the primary and the dock\'s share one named, labelled creation button', () => {
  const button = (props) => renderToStaticMarkup(React.createElement(NewStep, props)).replace(/<svg[^>]*>.*?<\/svg>/g, '<svg/>');
  assert.deepEqual([button({}), button({ variant: 'dock' })], [
    '<button type="button" class="st-board-new-step st-board-new-step--primary" aria-label="New step"><svg/><span>New step</span></button>',
    '<button type="button" class="st-board-new-step st-board-new-step--dock" aria-label="New step"><svg/><span>New step</span></button>',
  ]);
});

test('BulkBar — the entire bar is a named region with a count heading and ordered controls', async () => {
  const { BULK, COMPOSER, selectedCount, deleteStepsAction } = await import('../../../../src/products/roadmap/copy.js');
  const html = renderToStaticMarkup(React.createElement(BulkBar, { count: 2, kinds: [], sharedKind: null, onDelete: () => {} }))
    .replace(/<svg[^>]*>.*?<\/svg>/g, '<svg/>');
  assert.equal(html, `<div role="region" aria-label="${BULK.region}" class="st-board-bulk"><div class="st-board-bulk-summary"><h2 class="st-board-bulk-heading">${selectedCount({ count: 2 })}</h2></div><button class="st-board-bulk-done" type="button">${BULK.done}</button><div class="st-board-bulk-kinds" inert="" aria-hidden="true"><div role="radiogroup" aria-label="${COMPOSER.kind}"></div></div><div class="st-board-bulk-actions"><button type="button" class="st-board-bulk-recolor" aria-expanded="false"><span>${BULK.recolor}</span></button><button type="button" class="st-board-bulk-delete"><svg/><span>${deleteStepsAction({ count: 2 })}</span></button></div></div>`);
});

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { RoadmapIdentity } from '/src/products/roadmap/identity/RoadmapIdentity.jsx';
import { coverBeneath } from '/src/products/roadmap/step/composerFocus.js';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { boardKey } from '/src/products/roadmap/shortcuts/shortcutMap.js';
import { KindChoice } from '/src/products/roadmap/board/BoardControls.jsx';

const legend = [
  { id: 'build', hue: 'terracotta', label: 'Build' },
  { id: 'learn', hue: 'olive', label: 'Learn' },
  { id: 'milestone', hue: 'gold', label: 'Milestone' },
];

// The host's glue for the Board's own keys, as SkillTreeView wires them: / focuses Find a step, G switches.
window.addEventListener('keydown', (event) => {
  const field = document.activeElement;
  const typing = field && (field.tagName === 'INPUT' || field.tagName === 'TEXTAREA' || field.isContentEditable);
  const action = boardKey(event, { typing });
  if (action === 'find') {
    event.preventDefault();
    document.querySelector('.st-board-find-input')?.focus();
  }
  if (action === 'switch') (window.switches ??= []).push('tree');
});

window.openBoard = (nodes, completed, breakpoint) => {
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes });
  const completedAt = Object.fromEntries(completed.map((id, index) => [id, index + 1]));
  function Room() {
    const [selectedId, setSelectedId] = useState(null);
    const [active, setActive] = useState(true);
    const [topInset, setTopInset] = useState(0);
    const [query, setQuery] = useState(() => new BoardQuery());
    window.setActive = setActive;
    window.selectElsewhere = setSelectedId;
    window.viewBranch = (id) => setQuery((current) => current.inBranch(id));
    window.setKinds = (kinds) => setQuery((current) => current.with({ kinds }));
    window.setSort = (sort) => setQuery((current) => current.sortedBy(sort));
    window.askedKinds = query.kinds;
    const edge = (label, side) => React.createElement('button', { type: 'button', style: { position: 'fixed', [side]: 0, left: 0 } }, label);
    return React.createElement(React.Fragment, null,
      edge('Before the Board', 'top'),
      React.createElement(RoadmapIdentity, { band: breakpoint, fullDesktop: window.innerWidth >= 1280, role: 'reader', view: 'board', title: tree.title,
        progress: { done: completed.length, total: tree.nodes.length }, onSwitchView: () => {},
        find: breakpoint === 'phone' ? null : { query, onQuery: setQuery }, onBottom: setTopInset }),
      React.createElement('div', { className: 'st-view-layer--board' + (active ? ' is-active' : ''), style: { height: '100vh' } },
        React.createElement(BoardView, { tree, completed: new Set(completed), completedAt, selectedId,
          onSelect: (id) => { (window.opened ??= []).push(id); setSelectedId(id); }, onAnchor: setSelectedId,
          breakpoint, active, topInset, query, onQuery: setQuery, legend })),
      edge('After the Board', 'bottom'));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.openKindChoice = () => {
  function Kinds() {
    const [value, setValue] = useState(null);
    return React.createElement(React.Fragment, null,
      React.createElement('button', { type: 'button' }, 'Before kinds'),
      React.createElement('div', { className: 'st-board-draft-kind' },
        React.createElement(KindChoice, { kinds: legend, value, label: 'Kind', follow: false,
          onChoose: (hue) => { (window.chosen ??= []).push(hue); setValue(hue); } })));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Kinds));
};
window.entryReady = true;
`;

let server, browser, origin;
let ready;
function start() {
  ready ??= (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-board-controls-test`,
    plugins: [catalogImports(), { name: 'board-controls-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/board-controls-entry.js') return '\0board-controls-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0board-controls-beacon';
      },
      load(id) {
        if (id === '\0board-controls-entry') return entry;
        if (id === '\0board-controls-beacon') return beacon;
      },
      configureServer(server) {
        server.middlewares.use('/board-controls-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Board controls test</title><div id="root"></div><script type="module" src="/board-controls-entry.js"></script>');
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

async function openBoardPage(viewport, breakpoint, errors) {
  const page = await browser.newPage({ viewport });
  await withBrowserErrors(page, async () => {
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(`${origin}/board-controls-test`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate(([nodes, breakpoint]) => openBoard(nodes, ['course', 'parts', 'rig'], breakpoint), [learnToSailNodes, breakpoint]);
    await page.locator('.st-board-card:visible').first().waitFor();
  });
  return page;
}

const stripOf = (page) => page.evaluate(() => [...document.querySelectorAll('.st-board-strip button')].map((button) => button.getAttribute('aria-label') ?? button.textContent));

test('Chromium: an emptied column names its way out, and clearing the kinds hands focus to the card that leads Up next', async () => {
  await start();
  const errors = [];
  const page = await openBoardPage({ width: 1440, height: 900 }, 'desktop', errors);
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => setKinds(['gold']));
      assert.deepEqual(await columnsOf(page), ['locked: Sail solo', 'upNext: “No steps match” · Clear filters', 'done: “No steps match” · Clear filters']);
      await page.locator('[data-column="upNext"]').getByRole('button', { name: 'Clear filters' }).click();
      assert.deepEqual([await columnsOf(page), await focused(page)], [[
        'locked: Leave the dock, Sail a triangle, Sail solo',
        'upNext: Read the wind, Tie a bowline',
        'done: Rig the boat, Name the boat parts, Choose a sailing course',
      ], 'Read the wind']);
      await page.evaluate(() => setSort('newest'));
      // The Board regroups a render after the order changes: wait for Up next to stand in the new order.
      await page.waitForFunction(() => [...document.querySelectorAll('[data-column="upNext"] .st-board-card-title')].map((title) => title.textContent).join() === 'Tie a bowline,Read the wind');
      assert.deepEqual(await columnsOf(page), [
        'locked: Leave the dock, Sail a triangle, Sail solo',
        'upNext: Tie a bowline, Read the wind',
        'done: Rig the boat, Name the boat parts, Choose a sailing course',
      ], 'Created orders Locked and Up next and leaves Done newest completed');
      assert.deepEqual(await events(page), ['roadmap_board_clear {"what":"kinds","from":"empty"}']);
      assert.deepEqual(errors, []);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: a focused or selected card the query hides leaves focus whole; Tab comes back on the stop still standing', async () => {
  await start();
  const errors = [];
  const page = await openBoardPage({ width: 1440, height: 900 }, 'desktop', errors);
  try {
    await withBrowserErrors(page, async () => {
      await page.locator('.st-board-card[data-step-id="wind"]').click();
      await page.keyboard.press('ArrowDown');
      assert.equal(await focused(page), 'Tie a bowline');
      await page.locator('.st-board-find-input').focus();
      await page.evaluate(() => setKinds(['gold']));
      await page.waitForFunction(() => document.querySelectorAll('.st-board-card[aria-current="true"]').length === 0, null, { timeout: 5000 });
      assert.deepEqual([await page.locator('.st-board-card[aria-current="true"]').count(), await page.locator('.st-board-card[tabindex="0"]').count()], [0, 1]);
      await page.keyboard.press('Tab');
      assert.equal(await focused(page), 'Sail solo');
      await page.keyboard.press('ArrowRight');
      assert.equal(await focused(page), 'Sail solo');

      await page.evaluate(() => setKinds([]));
      await page.waitForFunction(() => ![...document.querySelectorAll('button')].some((button) => button.textContent === 'Clear filters'), null, { timeout: 5000 });
      await page.getByRole('button', { name: 'After the Board' }).focus();
      await page.keyboard.press('Shift+Tab');
      assert.deepEqual([await focused(page), await page.locator('.st-board-card[aria-current="true"] .st-board-card-title').textContent()], ['Sail solo', 'Read the wind']);
      assert.deepEqual(errors, []);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: View branch scopes the Board to the step, its ancestors and descendants; its title returns to the step, × clears only the scope', async () => {
  await start();
  const errors = [];
  const page = await openBoardPage({ width: 1440, height: 900 }, 'desktop', errors);
  try {
    await withBrowserErrors(page, async () => {
      assert.deepEqual(await stripOf(page), [], 'the strip stands only while a branch is in scope');
      await page.evaluate(() => viewBranch('wind'));
      await page.evaluate(() => setKinds(['sky']));
      assert.deepEqual([await stripOf(page), await columnsOf(page)], [
        ['Branch · Read the wind', 'Clear branch'],
        ['locked: “No steps match” · Clear filters', 'upNext: Read the wind', 'done: Name the boat parts'],
      ]);
      await page.getByRole('button', { name: 'Clear filters' }).click();
      assert.deepEqual(await columnsOf(page), [
        'locked: Leave the dock, Sail a triangle, Sail solo',
        'upNext: Read the wind',
        'done: Name the boat parts, Choose a sailing course',
      ]);
      await page.getByRole('button', { name: 'Branch · Read the wind' }).click();
      assert.deepEqual([await page.locator('.st-board-card[aria-current="true"] .st-board-card-title').textContent(), await page.evaluate(() => window.opened ?? [])],
        ['Read the wind', []]);
      await page.getByRole('button', { name: 'Clear branch' }).click();
      assert.deepEqual([await stripOf(page), (await columnsOf(page))[1], await focused(page)],
        [[], 'upNext: Read the wind, Tie a bowline', 'Read the wind']);
      assert.deepEqual(await events(page), [
        'roadmap_board_clear {"what":"kinds","from":"empty"}',
        'roadmap_board_branch {"action":"anchor"}',
        'roadmap_board_branch {"action":"clear"}',
      ]);
      assert.deepEqual(errors, []);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: on the phone what narrows shows as removable chips over the panes; a chip removes its part, and an emptied pane clears the kinds', async () => {
  await start();
  const errors = [];
  const page = await openBoardPage({ width: 390, height: 844 }, 'phone', errors);
  try {
    await withBrowserErrors(page, async () => {
      const chips = () => page.locator('.st-board-chip').evaluateAll((all) => all.map((chip) => chip.getAttribute('aria-label')));
      assert.deepEqual(await chips(), []);
      await page.evaluate(() => { setSort('newest'); setKinds(['gold']); });
      assert.deepEqual(await chips(), ['Remove filter: Milestone', 'Remove Created · newest']);
      assert.deepEqual(await page.locator('.st-board-phone-pane.is-shown').evaluate((pane) => [pane.querySelector('.st-board-pane-empty').textContent,
        getComputedStyle(pane.querySelector('.st-board-phone-heading')).display]), ['No steps matchClear filters', 'none']);
      await page.getByRole('button', { name: 'Remove Created · newest' }).click();
      await page.locator('.st-board-phone-pane.is-shown').getByRole('button', { name: 'Clear filters' }).click();
      assert.deepEqual(await chips(), []);
      assert.deepEqual(await events(page), [
        'roadmap_board_sort {"sort":"roadmap"}',
        'roadmap_board_clear {"what":"kinds","from":"empty"}',
      ]);
      assert.deepEqual(errors, []);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: on the phone a branch scope opens on its step’s column, and its title returns there without opening the step', async () => {
  await start();
  const errors = [];
  const page = await openBoardPage({ width: 390, height: 844 }, 'phone', errors);
  try {
    await withBrowserErrors(page, async () => {
      const shownTab = () => page.evaluate(() => document.querySelector('[role="tab"][aria-selected="true"]').getAttribute('aria-label'));
      await page.evaluate(() => viewBranch('dock'));
      assert.equal(await shownTab(), 'Locked, 3 steps');
      await page.getByRole('tab', { name: /^Done/ }).click();
      await page.getByRole('button', { name: 'Branch · Leave the dock' }).click();
      assert.deepEqual([await shownTab(), await page.evaluate(() => window.opened ?? [])], ['Locked, 3 steps', []]);
      assert.deepEqual(errors, []);
    });
  } finally {
    await page.close();
  }
});

test('Chromium: KindChoice with no shared value tabs into the first kind and chooses only on activation', async () => {
  await start();
  const page = await browser.newPage();
  try {
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/board-controls-test`);
      await page.waitForFunction(() => window.entryReady);
      await page.evaluate(() => openKindChoice());
      const radios = page.getByRole('radio');
      const state = () => radios.evaluateAll((elements) => elements.map((element) => ({
        label: element.textContent,
        checked: element.getAttribute('aria-checked'),
        focused: element === document.activeElement,
      })));
      await page.getByRole('button', { name: 'Before kinds' }).focus();
      await page.keyboard.press('Tab');
      assert.deepEqual(await state(), [
        { label: 'Build', checked: 'false', focused: true },
        { label: 'Learn', checked: 'false', focused: false },
        { label: 'Milestone', checked: 'false', focused: false },
      ]);
      await page.keyboard.press('ArrowLeft');
      assert.deepEqual(await state(), [
        { label: 'Build', checked: 'false', focused: false },
        { label: 'Learn', checked: 'false', focused: false },
        { label: 'Milestone', checked: 'false', focused: true },
      ]);
      assert.deepEqual(await page.evaluate(() => window.chosen ?? []), []);
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => document.querySelector('[aria-checked="true"]')?.textContent === 'Milestone');
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('Space');
      await page.waitForFunction(() => document.querySelector('[aria-checked="true"]')?.textContent === 'Build');
      await page.getByRole('radio', { name: 'Learn', exact: true }).click();
      await page.waitForFunction(() => document.querySelector('[aria-checked="true"]')?.textContent === 'Learn');
      assert.deepEqual(await state(), [
        { label: 'Build', checked: 'false', focused: false },
        { label: 'Learn', checked: 'true', focused: true },
        { label: 'Milestone', checked: 'false', focused: false },
      ]);
      assert.deepEqual(await page.evaluate(() => window.chosen), ['gold', 'terracotta', 'olive']);
    });
  } finally {
    await page.close();
  }
});
