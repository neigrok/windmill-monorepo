import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { beacon, withBrowserErrors, learnToSailNodes, boardEvents as events, focusedBoardStep as focused, boardColumns as columnsOf } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useLayoutEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { RoadmapIdentity } from '/src/products/roadmap/identity/RoadmapIdentity.jsx';
import { BoardDisplay, GraphDisplay } from '/src/products/roadmap/display/Display.jsx';
import { useGraphOverlays } from '/src/products/roadmap/graph/useGraphOverlays.js';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { kindOptions } from '/src/products/roadmap/model/Legend.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';

const legend = [
  { id: 'build', hue: 'terracotta', label: 'Build' },
  { id: 'learn', hue: 'olive', label: 'Learn' },
  { id: 'milestone', hue: 'gold', label: 'Milestone' },
];

// The room as SkillTreeView wires Display: the row's Display ⌄ over the Board, or over the Graph with its overlays.
window.openRoom = (nodes, completed, breakpoint, view) => {
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes });
  const completedAt = Object.fromEntries(completed.map((id, index) => [id, index + 1]));
  const worn = kindOptions(tree, legend);
  function Room() {
    const [query, setQuery] = useState(() => new BoardQuery());
    const [highlighted, setHighlighted] = useState(null);
    const [topInset, setTopInset] = useState(0);
    const [displayed, setDisplayed] = useState(true);
    const overlays = useGraphOverlays({ treeId: 'sail', band: breakpoint });
    window.setKinds = (kinds) => setQuery((current) => current.with({ kinds }));
    window.dropDisplay = () => setDisplayed(false);
    // A commit that outlasts the scheduler's 5ms slice, as on a busy device, leaves React's passive cleanup to a later task.
    useLayoutEffect(() => {
      const until = performance.now() + 20;
      while (!displayed && performance.now() < until);
    }, [displayed]);
    window.askedKinds = query.kinds;
    window.highlighted = highlighted;
    window.overlays = { legend: overlays.legend, minimap: overlays.minimap };
    const display = !displayed ? null : view === 'board'
      ? React.createElement(BoardDisplay, { query, worn, onQuery: setQuery })
      : React.createElement(GraphDisplay, { kinds: legend, highlighted, onHighlight: setHighlighted, overlays, band: breakpoint });
    return React.createElement('div', { style: { '--content-safe-area-top': '0px' } },
      React.createElement(RoadmapIdentity, { band: breakpoint, fullDesktop: window.innerWidth >= 1280, role: 'reader', view: view === 'board' ? 'board' : 'tree',
        title: tree.title, progress: { done: completed.length, total: tree.nodes.length }, onSwitchView: () => {},
        find: breakpoint === 'phone' ? null : { query, onQuery: setQuery }, display: breakpoint === 'phone' ? null : display, onBottom: setTopInset }),
      view === 'board' && React.createElement('div', { className: 'st-view-layer--board is-active', style: { height: '100vh' } },
        React.createElement(BoardView, { tree, completed: new Set(completed), completedAt, selectedId: null, onSelect: () => {}, onAnchor: () => {},
          breakpoint, active: true, topInset, query, onQuery: setQuery, legend, onNewStep: () => { window.created = (window.created ?? 0) + 1; } })),
      React.createElement('button', { type: 'button', style: { position: 'fixed', left: 0, bottom: 0 } }, 'Outside'));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.entryReady = true;
`;

let server, browser, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-display-test`,
      plugins: [{ name: 'display-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/display-entry.js') return '\0display-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0display-beacon';
        },
        load(id) {
          if (id === '\0display-entry') return entry;
          if (id === '\0display-beacon') return beacon;
        },
        configureServer(vite) {
          vite.middlewares.use('/display-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Display test</title><div id="root"></div><script type="module" src="/display-entry.js"></script>');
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

async function openRoom({ width = 1440, height = 900, breakpoint = 'desktop', view = 'board' } = {}) {
  await start();
  const page = await browser.newPage({ viewport: { width, height } });
  await page.goto(`${origin}/display-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate(() => document.fonts.ready);
  await page.evaluate(([nodes, breakpoint, view]) => openRoom(nodes, ['course', 'parts', 'rig'], breakpoint, view), [learnToSailNodes, breakpoint, view]);
  await page.locator('.st-roadmap-identity').waitFor();
  return page;
}

const display = (page) => page.getByRole('button', { name: 'Display', exact: true });
const menu = (page) => page.getByRole('menu', { name: 'Display' });
const rows = (page) => menu(page).locator('[role^="menuitem"]').evaluateAll((items) => items.map((item) =>
  `${item.textContent}${item.getAttribute('aria-checked') === 'true' ? ' ✓' : ''}`));
const headings = (page) => menu(page).locator('.st-room-menu-heading').allTextContents();
const chips = (page) => page.locator('.st-display-chips > .st-display-chip').evaluateAll((all) => all.map((chip) => chip.getAttribute('aria-label')));
const rowNames = (page) => page.locator('.st-roadmap-identity button').evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label') ?? button.textContent));

test('Chromium: on the Board, Display ⌄ after Find holds Sort and Filter by kind (I.03); a sort or a kind applies at once and the menu stays open', async () => {
  const page = await openRoom();
  try {
    await withBrowserErrors(page, async () => {
      assert.deepEqual(await rowNames(page), ['Board', 'Graph', 'Display']);
      await display(page).click();
      assert.deepEqual([await display(page).getAttribute('aria-expanded'), await headings(page), await rows(page)], ['true', ['Sort', 'Filter by kind'], [
        'Roadmap orderClosest to start, then most unlocks ✓', 'Created · newest', 'Created · oldest',
        'All ✓', 'Build', 'Learn', 'Milestone', 'Sky',
      ]]);
      await menu(page).getByRole('menuitemradio', { name: 'Created · newest' }).click();
      await menu(page).getByRole('menuitemcheckbox', { name: 'Sky' }).click();
      assert.deepEqual([await rows(page), await columnsOf(page)], [[
        'Roadmap orderClosest to start, then most unlocks', 'Created · newest ✓', 'Created · oldest',
        'All', 'Build', 'Learn', 'Milestone', 'Sky ✓',
      ], ['locked: “No steps match” · Clear filters', 'upNext: Read the wind', 'done: Name the boat parts']]);
      await menu(page).getByRole('menuitemcheckbox', { name: 'Milestone' }).click();
      await menu(page).getByRole('menuitemcheckbox', { name: 'All' }).click();
      await page.keyboard.press('Escape');
      assert.deepEqual([await menu(page).count(), await page.evaluate(() => document.activeElement.textContent), await chips(page)], [0, 'Display', []]);
      assert.deepEqual(await events(page), [
        'roadmap_board_menu {"menu":"sortFilter"}',
        'roadmap_board_sort {"sort":"newest"}',
        'roadmap_board_filter {"count":1}',
        'roadmap_board_filter {"count":2}',
        'roadmap_board_filter {"count":0}',
      ]);
    });
  } finally { await page.close(); }
});

test('Chromium: a kind filtered stands as one removable chip per kind between Find and Display (I.04); removing one hands focus on, and the last clears the filter', async () => {
  const page = await openRoom();
  try {
    await withBrowserErrors(page, async () => {
      await display(page).click();
      await menu(page).getByRole('menuitemcheckbox', { name: 'Milestone' }).click();
      await menu(page).getByRole('menuitemcheckbox', { name: 'Sky' }).click();
      await page.keyboard.press('Escape');
      assert.deepEqual([await chips(page), await rowNames(page)], [
        ['Remove filter: Milestone', 'Remove filter: Sky'],
        ['Board', 'Graph', 'Remove filter: Milestone', 'Remove filter: Sky', 'Display'],
      ]);
      const order = await page.evaluate(() => [...document.querySelectorAll('.st-board-find, .st-display-chips > .st-display-chip, .st-display-open')].map((element) => element.className.split(' ')[0]));
      assert.deepEqual(order, ['st-board-find', 'st-display-chip', 'st-display-chip', 'st-display-open']);
      assert.deepEqual(await page.locator('.st-display-chips > .st-display-chip').first().evaluate((chip) => ({ height: chip.getBoundingClientRect().height, text: chip.textContent })),
        { height: 28, text: 'Milestone' });
      await page.getByRole('button', { name: 'Remove filter: Milestone' }).click();
      assert.deepEqual([await chips(page), await page.evaluate(() => document.activeElement.getAttribute('aria-label')), (await columnsOf(page))[1]],
        [['Remove filter: Sky'], 'Remove filter: Sky', 'upNext: Read the wind']);
      await page.keyboard.press('Enter');
      assert.deepEqual([await chips(page), await page.evaluate(() => document.activeElement.textContent), await page.evaluate(() => window.askedKinds)],
        [[], 'Display', []]);
      assert.deepEqual((await events(page)).slice(-2), ['roadmap_board_filter {"count":1}', 'roadmap_board_filter {"count":0}']);
    });
  } finally { await page.close(); }
});

// On an update no click or key started, a slow commit yields before React's passive cleanup, so the row's observers still
// hear the chips leave after their refs have gone.
test('Chromium: the kind chips leaving the row on an update no person started leave no page error, and the row keeps the rest', async () => {
  const page = await openRoom();
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => setKinds(['gold', 'sky']));
      assert.deepEqual(await chips(page), ['Remove filter: Milestone', 'Remove filter: Sky']);
      await page.evaluate(() => dropDisplay());
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      assert.deepEqual([await chips(page), await page.locator('.st-display-ruler').count(), await rowNames(page)], [[], 0, ['Board', 'Graph']]);
    });
  } finally { await page.close(); }
});

test('Chromium: from 744px a sort other than Roadmap order leaves a dot on the closed Display, which names it', async () => {
  const page = await openRoom();
  try {
    await withBrowserErrors(page, async () => {
      const opener = () => page.locator('.st-display-open').evaluate((button) => [button.getAttribute('aria-label'), button.querySelectorAll('.st-display-dot').length]);
      assert.deepEqual(await opener(), [null, 0]);
      await display(page).click();
      await menu(page).getByRole('menuitemradio', { name: 'Created · oldest' }).click();
      await page.keyboard.press('Escape');
      assert.deepEqual(await opener(), ['Display, sorted oldest first', 1]);
      await page.getByRole('button', { name: 'Display, sorted oldest first', exact: true }).click();
      await menu(page).getByRole('menuitemradio', { name: 'Created · newest' }).click();
      assert.deepEqual(await opener(), ['Display, sorted newest first', 1]);
      await menu(page).getByRole('menuitemradio', { name: 'Roadmap order' }).click();
      await menu(page).getByRole('menuitemcheckbox', { name: 'Sky' }).click();
      await page.keyboard.press('Escape');
      assert.deepEqual(await opener(), [null, 0], 'a kind filtered shows as its chip');
    });
  } finally { await page.close(); }
});

test('Chromium: All also drops a kind no row offers, so it cannot come back on its own', async () => {
  const page = await openRoom();
  try {
    await withBrowserErrors(page, async () => {
      await page.evaluate(() => setKinds(['plum']));
      await display(page).click();
      assert.deepEqual((await rows(page)).slice(3), ['All ✓', 'Build', 'Learn', 'Milestone', 'Sky']);
      await menu(page).getByRole('menuitemcheckbox', { name: 'All' }).click();
      assert.deepEqual([await page.evaluate(() => window.askedKinds), await chips(page), await events(page)],
        [[], [], ['roadmap_board_menu {"menu":"sortFilter"}']]);
    });
  } finally { await page.close(); }
});

test('Chromium: at 1024 the row keeps Find folded and Display labelled, at 54px, with nothing spilling', async () => {
  const page = await openRoom({ width: 1024 });
  try {
    await withBrowserErrors(page, async () => {
      assert.deepEqual(await page.locator('.st-roadmap-identity').evaluate((row) => ({
        height: row.offsetHeight, fits: row.scrollWidth <= row.clientWidth,
        display: [row.querySelector('.st-display-open').textContent, row.querySelector('.st-display-open').getBoundingClientRect().height],
        find: row.querySelector('.st-board-find-toggle').getBoundingClientRect().height,
      })), { height: 54, fits: true, display: ['Display', 32], find: 32 });
    });
  } finally { await page.close(); }
});

test('Chromium: on the Graph, Display ⌄ highlights a kind and turns the legend and the minimap on with their keys named; both start off and stay as chosen (I.09)', async () => {
  const page = await openRoom({ view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      await display(page).click();
      assert.deepEqual([await headings(page), await rows(page)], [['Highlight', 'Show'], ['All ✓', 'Build', 'Learn', 'Milestone', 'LegendL', 'MinimapM']]);
      assert.deepEqual(await menu(page).getByRole('menuitemcheckbox').evaluateAll((items) => items.map((item) => [item.getAttribute('aria-keyshortcuts'), item.getAttribute('aria-checked')])),
        [['L', 'false'], ['M', 'false']]);
      await menu(page).getByRole('menuitemradio', { name: 'Learn' }).click();
      await menu(page).getByRole('menuitemcheckbox', { name: 'Legend' }).click();
      assert.deepEqual([await rows(page), await page.evaluate(() => [window.highlighted, window.overlays])], [
        ['All', 'Build', 'Learn ✓', 'Milestone', 'LegendL ✓', 'MinimapM'], ['learn', { legend: true, minimap: false }],
      ]);
      await menu(page).getByRole('menuitemradio', { name: 'All' }).click();
      await page.keyboard.press('Escape');
      assert.deepEqual(await page.evaluate(() => [window.highlighted, JSON.parse(localStorage.getItem('windmill:view:legend'))]), [null, { sail: true }]);
      assert.deepEqual(await events(page), [
        'roadmap_graph_display {"step":"open","band":"desktop"}',
        'roadmap_graph_display {"step":"legend","shown":true,"door":"menu"}',
      ]);
    });
  } finally { await page.close(); }
});

test('Chromium: on a tablet the Graph\'s Display offers the legend and not the minimap, which the tablet never draws', async () => {
  const page = await openRoom({ width: 800, breakpoint: 'tablet', view: 'tree' });
  try {
    await withBrowserErrors(page, async () => {
      await display(page).click();
      assert.deepEqual(await rows(page), ['All ✓', 'Build', 'Learn', 'Milestone', 'LegendL']);
    });
  } finally { await page.close(); }
});

test('Chromium: at 390 a chip removed over the panes hands focus to the chip that slides into its place, else to the dock\'s Display', async () => {
  const page = await openRoom({ width: 390, height: 844, breakpoint: 'phone' });
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Display', exact: true }).click();
      const sheet = page.getByRole('dialog', { name: 'Display' });
      await sheet.getByRole('menuitemradio', { name: 'Created · newest' }).click();
      await sheet.getByRole('menuitemcheckbox', { name: 'Milestone' }).click();
      await sheet.getByRole('menuitemcheckbox', { name: 'Sky' }).click();
      await page.keyboard.press('Escape');
      const phoneChips = () => page.locator('.st-board-chip').evaluateAll((all) => all.map((chip) => chip.getAttribute('aria-label')));
      const removing = async (name) => {
        await page.getByRole('button', { name, exact: true }).focus();
        await page.keyboard.press('Enter');
        return [await phoneChips(), await page.evaluate(() => document.activeElement.getAttribute('aria-label')
          ?? document.activeElement.querySelector('.st-board-card-title')?.textContent ?? document.activeElement.tagName)];
      };
      assert.deepEqual(await phoneChips(), ['Remove filter: Milestone', 'Remove filter: Sky', 'Remove Created · newest']);
      assert.deepEqual(await removing('Remove filter: Milestone'), [['Remove filter: Sky', 'Remove Created · newest'], 'Remove filter: Sky']);
      assert.deepEqual(await removing('Remove Created · newest'), [['Remove filter: Sky'], 'Display, filtered by kind']);
      assert.deepEqual(await removing('Remove filter: Sky'), [[], 'Display']);
    });
  } finally { await page.close(); }
});

test('Chromium: the phone dock\'s second row is Find a step, Display and a labelled, filled New step at the right thumb (I.02); Display opens Sort and Filter by kind in one sheet, a dot while it narrows', async () => {
  const page = await openRoom({ width: 390, height: 844, breakpoint: 'phone' });
  try {
    await withBrowserErrors(page, async () => {
      const tools = page.locator('.st-board-phone-tools');
      assert.deepEqual(await tools.evaluate((row) => {
        const boxes = [...row.children].map((child) => child.getBoundingClientRect());
        return {
          names: [...row.children].map((child) => child.getAttribute('aria-label') ?? child.querySelector('input')?.getAttribute('aria-label')),
          heights: boxes.map((box) => box.height), display: boxes[1].width,
          gaps: [boxes[1].left - boxes[0].right, boxes[2].left - boxes[1].right], left: boxes[0].left, right: boxes[2].right,
        };
      }), { names: ['Find a step', 'Display', 'New step'], heights: [44, 44, 44], display: 44, gaps: [8, 8], left: 16, right: 374 });
      assert.deepEqual(await page.getByRole('button', { name: 'New step', exact: true }).evaluate((button) => [button.textContent, getComputedStyle(button).backgroundColor !== 'rgba(0, 0, 0, 0)']), ['New step', true]);
      assert.equal(await page.locator('.st-board-phone-segments').evaluate((tabs) => tabs.parentElement.className), 'st-board-phone-band');
      // Each tab takes a finger across the whole 44px track, its padding and its border included.
      assert.deepEqual(await page.locator('.st-board-phone-segments').evaluate((track) => {
        const outer = track.getBoundingClientRect();
        const tab = (x, y) => document.elementFromPoint(x, y)?.closest('[role="tab"]')?.getAttribute('aria-label') ?? null;
        return {
          height: outer.height,
          rows: [...track.querySelectorAll('[role="tab"]')].map((each) => {
            const box = each.getBoundingClientRect();
            return [tab(box.left + box.width / 2, outer.top + 1), tab(box.left + box.width / 2, outer.bottom - 1)];
          }),
          ends: [tab(outer.left + 2, outer.top + outer.height / 2), tab(outer.right - 2, outer.top + outer.height / 2)],
        };
      }), { height: 44, rows: [['Locked, 3 steps', 'Locked, 3 steps'], ['Up next, 2 steps', 'Up next, 2 steps'], ['Done, 3 steps', 'Done, 3 steps']],
        ends: ['Locked, 3 steps', 'Done, 3 steps'] });
      const opener = page.getByRole('button', { name: 'Display', exact: true });
      await opener.click();
      const sheet = page.getByRole('dialog', { name: 'Display' });
      await sheet.getByRole('menuitemradio', { name: 'Created · newest' }).click();
      await sheet.getByRole('menuitemcheckbox', { name: 'Milestone' }).click();
      assert.deepEqual(await sheet.locator('[role^="menuitem"]').evaluateAll((items) => items.map((item) => `${item.textContent}${item.getAttribute('aria-checked') === 'true' ? ' ✓' : ''}`)), [
        'Roadmap orderClosest to start, then most unlocks', 'Created · newest ✓', 'Created · oldest', 'All', 'Build', 'Learn', 'Milestone ✓', 'Sky',
      ]);
      await page.keyboard.press('Escape');
      assert.deepEqual([await page.getByRole('dialog').count(), await page.evaluate(() => document.activeElement.getAttribute('aria-label')),
        await page.locator('.st-display-tool .st-display-tool-dot').count(),
        await page.locator('.st-board-chip').evaluateAll((all) => all.map((chip) => chip.getAttribute('aria-label')))],
      [0, 'Display, sorted newest first, filtered by kind', 1, ['Remove filter: Milestone', 'Remove Created · newest']]);
      await page.getByRole('button', { name: 'New step', exact: true }).click();
      assert.deepEqual([await page.evaluate(() => window.created), await events(page)], [1, [
        'roadmap_board_menu {"menu":"sortFilter"}',
        'roadmap_board_sort {"sort":"newest"}',
        'roadmap_board_filter {"count":1}',
      ]]);
      assert.equal(await focused(page), 'New step');
    });
  } finally { await page.close(); }
});
