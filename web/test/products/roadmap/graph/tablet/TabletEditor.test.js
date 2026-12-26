import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { beacon, withBrowserErrors } from '../../browserFixture.js';
import { catalogImports } from '../../../../../scripts/catalogs.js';
import { AVAILABLE_LOCALES } from '../../../../../src/platform/i18n/index.js';

const root = fileURLToPath(new URL('../../../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';
import { GraphDock } from '/src/products/roadmap/graph/GraphChrome.jsx';
import { TabletEditor } from '/src/products/roadmap/graph/tablet/TabletEditor.jsx';
import { TabletPanel } from '/src/products/roadmap/graph/tablet/TabletPanel.jsx';
import { useTabletEditing } from '/src/products/roadmap/graph/tablet/useTabletEditing.js';
import { useGraphSelection } from '/src/products/roadmap/graph/useGraphSelection.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
const noop = () => {};
function Room({ facts }) {
  const [state, setState] = useState('available');
  return React.createElement(GraphDock, { open: true, top: 0, tablet: true, tenant: 'wind' }, React.createElement(TabletEditor, {
    node: { id: 'wind', label: 'Read the wind', color: 'sky' }, state,
    onMarkDone: (id) => { window.calls.push(['complete', id]); setState('complete'); },
    onUnmarkDone: (id) => { window.calls.push(['reset', id]); setState('available'); },
    legend: [{ id: 'build', hue: 'terracotta', label: 'Build' }, { id: 'learn', hue: 'olive', label: 'Learn' }, { id: 'milestone', hue: 'gold', label: 'Milestone' }],
    onRename: noop, onLeave: noop, onAddStep: noop, onConnect: noop, onDelete: noop,
    onSetKind: (id, hue) => window.calls.push(['kind', id, hue]),
    ...facts,
  }));
}
// The tablet's Graph without its canvas: the panel with whichever tool stands, and the taps and holds the scene passes on.
// Each drawing takes 10 ms, as on a slow machine. React works 5 ms at a stretch, so what it does after a drawing comes a turn later.
const sail = new SkillTree({ id: 'sail', nodes: [['course', 'Choose a course'], ['wind', 'Read the wind', 'course'], ['dock', 'Leave the dock', 'wind']]
  .map(([id, label, ...prerequisites]) => ({ id, label, color: 'terracotta', prerequisites })) });
const sceneRef = { current: { setEditTap: (tap) => { window.tap = tap; }, setLongPress: (hold) => { window.hold = hold; }, setFaded: noop, clearFaded: noop,
  setSelection: noop, setSelectedSet: noop, setSelectedEdges: noop, projectEdge: noop } };
const editing = { announce: noop, handleConnect: (from, to) => { window.calls.push(['connect', from, to]); } };
const open = (id) => { window.calls.push(['open', id]); };
function Tools() {
  for (const drawn = performance.now() + 10; performance.now() < drawn;);
  const selection = useGraphSelection(sceneRef);
  const selectedNode = sail.nodesById.get(selection.selectedId) ?? null;
  const tablet = useTabletEditing({ tabletEditor: true, scene: sceneRef.current, tree: sail, nodesById: sail.nodesById, selectedNode, selection, editing, onActivate: open });
  window.aim = tablet.enterAim;
  return React.createElement(TabletPanel, { tablet, open: tablet.surface !== 'empty', top: 0, selectedNode, selectedState: 'available', nodesById: sail.nodesById,
    prerequisites: [], unlocks: [], legend: [], selectedCount: selection.selectedIds.size, bulkChoice: { kinds: [], shared: null } });
}
window.openTools = () => {
  window.calls = [];
  createRoot(document.getElementById('root')).render(React.createElement(Tools));
};
window.openSheet = (facts = {}) => {
  window.calls = [];
  createRoot(document.getElementById('root')).render(React.createElement(Room, { facts }));
};
window.entryReady = true;
`;
let server, browsers, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({
      configFile: false, root, cacheDir: `${root}/node_modules/.vite-mobile-editor-focus-test`,
      plugins: [catalogImports(), { name: 'mobile-editor-focus-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/mobile-editor-entry.js') return '\0mobile-editor-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0mobile-editor-beacon';
        },
        load(id) {
          if (id === '\0mobile-editor-entry') return entry;
          if (id === '\0mobile-editor-beacon') return beacon;
        },
        configureServer(server) {
          server.middlewares.use('/mobile-editor-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Editor focus test</title><div id="root"></div><script type="module" src="/mobile-editor-entry.js"></script>');
          });
        },
      }],
      optimizeDeps: { include: ['react', 'react-dom/client'] },
      server: { host: '127.0.0.1', port: 0 },
    });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browsers = { chromium: await chromium.launch({ headless: true }), webkit: await webkit.launch({ headless: true }) };
  })();
  return ready;
}
after(async () => {
  await ready?.catch(() => {});
  await browsers?.chromium.close();
  await browsers?.webkit.close();
  await server?.close();
});

// The ink of a control's words and the ink of its check, in each theme.
const inks = (control) => control.evaluate((element) => Object.fromEntries(['light', 'dark'].map((theme) => {
  document.documentElement.dataset.theme = theme;
  return [theme, { words: getComputedStyle(element).color, check: getComputedStyle(element.querySelector('svg')).stroke }];
})));

for (const engine of ['chromium', 'webkit']) {
  test(`${engine}: completion and reset preserve the focused editor action node, and Mark done and the Done chip draw their check in their words' ink`, async () => {
    await start();
    const page = await browsers[engine].newPage({ viewport: { width: 744, height: 900 } });
    try {
      await withBrowserErrors(page, async () => {
        await page.goto(`${origin}/mobile-editor-test`);
        await page.waitForFunction(() => window.entryReady);
        await page.evaluate(() => window.openSheet());
        const complete = page.getByRole('button', { name: 'Mark done', exact: true });
        await complete.waitFor();
        const markDone = await inks(complete);
        await complete.focus();
        await page.evaluate(() => { window.originalAction = document.activeElement; });
        await page.keyboard.press('Enter');
        await page.getByRole('button', { name: 'Mark not done', exact: true }).waitFor();
        assert.deepEqual({ markDone, doneChip: await inks(page.getByText('Done', { exact: true })) }, {
          markDone: { light: { words: 'rgb(255, 255, 255)', check: 'rgb(255, 255, 255)' }, dark: { words: 'rgb(27, 20, 8)', check: 'rgb(27, 20, 8)' } },
          doneChip: { light: { words: 'rgb(255, 255, 255)', check: 'rgb(255, 255, 255)' }, dark: { words: 'rgb(27, 20, 8)', check: 'rgb(27, 20, 8)' } },
        });
        assert.deepEqual(await page.evaluate(() => ({
          same: document.activeElement === window.originalAction,
          text: document.activeElement.textContent,
          calls: window.calls,
        })), { same: true, text: 'Mark not done', calls: [['complete', 'wind']] });
        await page.keyboard.press('Enter');
        await complete.waitFor();
        assert.deepEqual(await page.evaluate(() => ({
          same: document.activeElement === window.originalAction,
          text: document.activeElement.textContent,
          calls: window.calls,
        })), { same: true, text: 'Mark done', calls: [['complete', 'wind'], ['reset', 'wind']] });
      });
    } finally {
      await page.close();
    }
  });
}

test('Chromium: the tablet panel offers the six choices with no link; arrow keys move focus and only a press saves', async () => {
  await start();
  const page = await browsers.chromium.newPage({ viewport: { width: 744, height: 900 } });
  try {
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/mobile-editor-test`);
      await page.waitForFunction(() => window.entryReady);
      await page.evaluate(() => window.openSheet());
      const group = page.getByRole('radiogroup', { name: 'Kind', exact: true });
      await group.waitFor();
      const radios = group.getByRole('radio');
      assert.deepEqual(await radios.evaluateAll((elements) => elements.map((element) => [element.textContent, element.getAttribute('aria-checked'), element.tabIndex])), [
        ['Build', 'false', -1], ['Learn', 'false', -1], ['Milestone', 'false', -1], ['Brick', 'false', -1], ['Sky', 'true', 0], ['Plum', 'false', -1],
      ]);
      assert.equal(await page.getByRole('button', { name: 'Manage kinds', exact: true }).count(), 0);
      await group.getByRole('radio', { name: 'Sky', exact: true }).focus();
      await page.keyboard.press('ArrowRight');
      assert.deepEqual(await page.evaluate(() => [document.activeElement.textContent, window.calls]), ['Plum', []]);
      await page.keyboard.press('ArrowLeft');
      await page.keyboard.press('Enter');
      assert.deepEqual(await page.evaluate(() => window.calls), []);
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('Enter');
      assert.deepEqual(await page.evaluate(() => window.calls), [['kind', 'wind', 'plum']]);
    });
  } finally {
    await page.close();
  }
});

for (const engine of ['chromium', 'webkit']) {
  test(`${engine}: in every language each label of the tablet panel stands on one line inside its card, the step not done and done`, async () => {
    await start();
    const misplaced = {};
    for (const locale of AVAILABLE_LOCALES) {
      const page = await browsers[engine].newPage({ locale, viewport: { width: 744, height: 900 } });
      try {
        await withBrowserErrors(page, async () => {
          await page.goto(`${origin}/mobile-editor-test`);
          await page.waitForFunction(() => window.entryReady);
          await page.evaluate(() => window.openSheet());
          const mark = page.getByRole('button').first();
          await mark.waitFor();

          const labelsMisplaced = () => page.evaluate(() => {
            const content = document.querySelector('.st-step-panel > div > div');
            const labels = document.createTreeWalker(content, NodeFilter.SHOW_TEXT, (text) => (text.parentElement.closest('textarea') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT));
            const misplaced = [];
            while (labels.nextNode()) {
              const words = document.createRange();
              words.selectNodeContents(labels.currentNode);
              const control = labels.currentNode.parentElement.closest('button') ?? labels.currentNode.parentElement;
              const past = control.getBoundingClientRect().right - content.getBoundingClientRect().right >= 1;
              if (past || new Set([...words.getClientRects()].map(({ top }) => top)).size > 1) misplaced.push(labels.currentNode.data);
            }
            return misplaced;
          });
          const notDone = await labelsMisplaced();
          await mark.click();
          await page.waitForFunction(() => window.calls.length === 1);
          const prompt = await page.locator('textarea').getAttribute('placeholder');
          misplaced[prompt] = { notDone, done: await labelsMisplaced() };
        });
      } finally {
        await page.close();
      }
    }
    assert.deepEqual(misplaced, {
      'Name this step': { notDone: [], done: [] },
      'Wie heißt der Schritt?': { notDone: [], done: [] },
      'Ponle nombre a este paso': { notDone: [], done: [] },
      'Donne un nom à l’étape': { notDone: [], done: [] },
      'Dá um nome pra esse passo': { notDone: [], done: [] },
      'Назови этот шаг': { notDone: [], done: [] },
      'ধাপটার নাম দাও': { notDone: [], done: [] },
      'Kasih nama langkah ini': { notDone: [], done: [] },
    });
  });
}

test('Chromium: the delete button is named for its act, and what the delete takes or changes besides the step stands under it and describes it', async () => {
  await start();
  const told = {};
  const steps = {
    alone: {},
    followed: { unlocks: [{ id: 'dock', label: 'Leave the dock', complete: false }] },
    'opens a subtree': { node: { id: 'wind', label: 'Read the wind', color: 'sky', opening: { owned: true, treeId: 't_7eef000000000001', face: 'open', read: true, done: 0, total: 2 } } },
  };
  for (const [step, facts] of Object.entries(steps)) {
    const page = await browsers.chromium.newPage({ viewport: { width: 744, height: 900 } });
    try {
      await withBrowserErrors(page, async () => {
        await page.goto(`${origin}/mobile-editor-test`);
        await page.waitForFunction(() => window.entryReady);
        await page.evaluate((shown) => window.openSheet(shown), facts);
        told[step] = await page.getByRole('button', { name: 'Delete step', exact: true }).evaluate((button) => ({
          described: document.getElementById(button.getAttribute('aria-describedby'))?.textContent ?? null, below: button.nextElementSibling?.textContent ?? null,
        }));
      });
    } finally {
      await page.close();
    }
  }
  assert.deepEqual(told, {
    alone: { described: null, below: null },
    followed: { described: 'Removes this step · 1 branch resplices', below: 'Removes this step · 1 branch resplices' },
    'opens a subtree': { described: 'Removes this step and its subtree', below: 'Removes this step and its subtree' },
  });
});

for (const engine of ['chromium', 'webkit']) {
  test(`${engine}: the frame round a name being typed stands clear of the ring beside it, and the name keeps its place as it is saved`, async () => {
    await start();
    const page = await browsers[engine].newPage({ viewport: { width: 744, height: 900 }, reducedMotion: 'reduce' });
    try {
      await withBrowserErrors(page, async () => {
        await page.goto(`${origin}/mobile-editor-test`);
        await page.waitForFunction(() => window.entryReady);
        await page.evaluate(() => window.openSheet({ node: { id: 'wind', label: '', color: 'sky' } }));
        const name = page.getByPlaceholder('Name this step', { exact: true });
        const seat = () => name.evaluate((field) => {
          const { left, top, width, height } = field.getBoundingClientRect();
          return { left, top, width, height, borderWidth: getComputedStyle(field).borderLeftWidth, padding: getComputedStyle(field).padding };
        });
        await page.keyboard.type('Splice an eye into the old mooring line before the first tide');
        const typed = await seat();
        const softEdge = 3;
        const clear = await name.evaluate((field) => field.getBoundingClientRect().left - field.closest('label').previousElementSibling.getBoundingClientRect().right) - softEdge;
        assert.equal(clear, 5);

        await page.keyboard.press('Enter');
        assert.deepEqual({ focused: await name.evaluate((field) => field === document.activeElement), ...await seat() }, { focused: false, ...typed });
      });
    } finally {
      await page.close();
    }
  });
}

for (const engine of ['chromium', 'webkit']) {
  test(`${engine}: a tap on the Graph goes by the tool the tablet's panel shows, from the moment the panel shows it`, async () => {
    await start();
    const page = await browsers[engine].newPage({ viewport: { width: 744, height: 900 } });
    // `act` in the page, and a tap on the step in the very moment the panel shows `sight`, before anything else runs.
    const tapAtSight = (act, sight, step) => page.evaluate(([act, id, sight, step]) => new Promise((tapped) => {
      new MutationObserver((_changes, observer) => {
        if (!document.querySelector('.st-detail-panel--open')?.textContent.includes(sight)) return;
        observer.disconnect();
        window.tap(0, 0, step);
        tapped();
      }).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
      if (act === 'tap') window.tap(0, 0, id);
      else window[act](id);
    }), [...act, sight, step]);
    try {
      await withBrowserErrors(page, async () => {
        await page.goto(`${origin}/mobile-editor-test`);
        await page.waitForFunction(() => window.entryReady);
        await page.evaluate(() => window.openTools());
        await page.waitForFunction(() => window.tap && window.hold);

        await tapAtSight(['aim', 'course'], 'Choose a course unlocks', 'dock');
        await page.getByRole('button', { name: 'Mark done', exact: true }).waitFor();
        assert.deepEqual(await page.evaluate(() => window.calls), [['connect', 'course', 'dock']]);

        await page.evaluate(() => window.aim('course'));
        await page.getByText('Choose a course unlocks', { exact: false }).waitFor();
        await tapAtSight(['tap', 'dock'], 'Mark done', 'wind');
        assert.deepEqual(await page.evaluate(() => window.calls), [['connect', 'course', 'dock'], ['connect', 'course', 'dock'], ['open', 'wind']]);

        await tapAtSight(['hold', 'dock'], '1 selected', 'wind');
        await page.getByRole('group', { name: '2 selected', exact: true }).waitFor();
      });
    } finally { await page.close(); }
  });
}

for (const [state, verb] of [['available', 'complete'], ['complete', 'uncomplete'], ['locked', null]]) {
  test(`progressVerb — ${state} offers ${verb}`, async () => {
    const { register } = await import('node:module');
    register('../../../../jsxLoader.mjs', import.meta.url);
    const { progressVerb } = await import('../../../../../src/products/roadmap/graph/tablet/TabletEditor.jsx');
    assert.equal(progressVerb(state), verb);
  });
}
