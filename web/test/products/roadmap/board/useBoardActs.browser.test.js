import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

const CLOCK_START = new Date('2026-11-02T12:00:00Z');

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { useRoadmapToast } from '/src/products/roadmap/room/useRoadmapToast.js';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { useBoardActs } from '/src/products/roadmap/board/useBoardActs.js';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { standingWithout } from '/src/products/roadmap/model/domainReads.js';
import '/src/styles/global.css';
const root = createRoot(document.getElementById('root'));
const initialTree = new SkillTree({ id: 'sail', title: 'Sail', nodes: [
  { id: 'course', label: 'Choose a course', prerequisites: [] },
  { id: 'wind', label: 'Read the wind', prerequisites: ['course'] },
  { id: 'dock', label: 'Leave the dock', prerequisites: ['wind'] },
] });
const progress = { completed: new Set(['course']), completedAt: { course: 1 } };
window.calls = [];
// The room's session as a held delete writes through it: the delete leaves the steps the hold left standing, as the
// domain reads a delete (D-5). The replica's own write of it is pinned in room/ReplicaSession.test.js.
const written = { tree: initialTree };
function Room() {
  const [active, setActive] = useState(true);
  const [owner, setOwner] = useState(true);
  const [treeId, setTreeId] = useState('sail');
  const [tree, setTree] = useState(initialTree);
  const [query, setQuery] = useState(() => new BoardQuery());
  const [quiet, setQuiet] = useState(0);
  const { toast, showToast, dismissToast, dismissToastIf, toastShown } = useRoadmapToast();
  window.writtenSteps = () => written.tree.nodes.map(({ id, prerequisites }) => ({ id, prerequisites }));
  const { held, acts } = useBoardActs({
    tree, treeId, active, owner, query, progress, now: Date.now,
    session: {
      ready: true,
      holdAct: () => {},
      endHeldAct: () => {},
      leavePage: () => {},
      dispatch: (gesture) => {
        window.calls.push(['dispatch', treeId, gesture]);
        written.tree = standingWithout(written.tree, gesture.nodeIds);
        setTree(written.tree);
        return {};
      },
    },
    showToast,
    clearBoardToast: () => dismissToastIf(() => true),
    emit: () => {},
    track: (name, props) => window.calls.push(['event', name, props]), report: (op) => window.calls.push(['report', op]),
    onQuiet: () => setQuiet((current) => current + 1), onReveal: () => {},
  });
  window.deleteStep = () => flushSync(() => acts.delete(['wind'], 'menu'));
  window.flush = () => flushSync(() => {});
  window.leave = (via) => flushSync(() => {
    if (via === 'view') setActive(false);
    if (via === 'owner') setOwner(false);
    if (via === 'roadmap') setTreeId('other');
    if (via === 'unmount') root.unmount();
    if (via === 'pagehide') window.dispatchEvent(new Event('pagehide'));
  });
  return React.createElement(React.Fragment, null,
    React.createElement('output', null, held ? 'held' : 'clear'),
    React.createElement(BoardView, {
      tree: held ? held.projected(tree) : tree, ...progress, query, onQuery: setQuery, quiet,
      active, breakpoint: 'desktop', onSelect: () => {},
      toast, onToastShown: (key) => { window.shownAt = Date.now(); toastShown(key); },
      onToastUndo: () => { toast.action.run(); dismissToast(); },
    }));
}
flushSync(() => root.render(React.createElement(Room)));
`;
let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-board-acts-test`,
    plugins: [catalogImports(), { name: 'board-acts-test',
      resolveId(id) { if (id === '/board-acts-entry.js') return '\0board-acts-entry'; },
      load(id) { if (id === '\0board-acts-entry') return entry; },
      configureServer(server) {
        server.middlewares.use('/board-acts-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><div id="root"></div><script type="module" src="/board-acts-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => { try { await ready; } finally { await browser?.close(); await server?.close(); } });

for (const trigger of ['view', 'owner', 'roadmap', 'unmount', 'pagehide']) {
  test(`Chromium: held delete releases exactly once on ${trigger}`, async () => {
    await ready;
    const page = await browser.newPage();

    try {
      await withBrowserErrors(page, async () => {
        await page.clock.install({ time: new Date(CLOCK_START.getTime() - 60000) });
        await page.clock.pauseAt(CLOCK_START);
        await page.goto(`${origin}/board-acts-test`);
        await page.waitForFunction(() => !!window.deleteStep);
        await page.evaluate(() => window.deleteStep());
        await page.waitForFunction(() => document.querySelector('output').textContent === 'held');
        assert.deepEqual(await page.evaluate(() => window.calls), [['event', 'roadmap_board_delete', { step: 'held', door: 'menu', view: 'board' }]]);
        await page.evaluate((via) => window.leave(via), trigger);
        await page.waitForFunction(() => window.calls.some(([kind]) => kind === 'dispatch'));
        await page.clock.fastForward(10000);
        assert.deepEqual(await page.evaluate(() => window.calls), [
          ['event', 'roadmap_board_delete', { step: 'held', door: 'menu', view: 'board' }],
          ['dispatch', 'sail', { kind: 'BulkDelete', nodeIds: ['wind'] }],
          ['event', 'roadmap_board_delete', { step: 'sent', via: 'left', view: 'board' }],
        ]);
        assert.deepEqual(await page.evaluate(() => window.writtenSteps()), [{ id: 'course', prerequisites: [] }, { id: 'dock', prerequisites: ['course'] }]);
      });
    } finally { await page.close(); }
  });
}

for (const undo of [false, true]) {
  test(`Chromium: real host toast holds nine seconds from BoardView entry${undo ? ' and Undo cancels send' : ''}`, async () => {
    await ready;
    const page = await browser.newPage({ reducedMotion: 'reduce' });

    try {
      await withBrowserErrors(page, async () => {
        await page.clock.install({ time: new Date(CLOCK_START.getTime() - 60000) });
        await page.clock.pauseAt(CLOCK_START);
        await page.goto(`${origin}/board-acts-test`);
        await page.waitForFunction(() => !!window.deleteStep);
        await page.evaluate(() => window.deleteStep());
        await page.waitForFunction(() => document.querySelector('output').textContent === 'held');
        assert.equal(await page.locator('.st-board-toast').count(), 0);
        await page.clock.runFor(150);
        await page.evaluate(() => window.flush());
        await page.waitForFunction(() => document.querySelector('[data-column="upNext"] .st-board-card-title')?.textContent === 'Leave the dock');
        await page.clock.runFor(120);
        await page.evaluate(() => window.flush());
        await page.locator('.st-board-toast').waitFor({ state: 'visible' });
        const shownAt = await page.evaluate(() => window.shownAt);
        assert.equal(shownAt, CLOCK_START.getTime() + 270);
        await page.clock.runFor(8999);
        assert.deepEqual(await page.evaluate(() => window.calls), [['event', 'roadmap_board_delete', { step: 'held', door: 'menu', view: 'board' }]]);
        if (undo) {
          await page.locator('.st-board-toast-undo').evaluate((button) => button.click());
          await page.waitForFunction(() => document.querySelector('output').textContent === 'clear');
        }
        await page.clock.runFor(1);
        const outcome = undo
          ? [['event', 'roadmap_board_undo', { act: 'delete' }]]
          : [['dispatch', 'sail', { kind: 'BulkDelete', nodeIds: ['wind'] }], ['event', 'roadmap_board_delete', { step: 'sent', via: 'timer', view: 'board' }]];
        assert.deepEqual(await page.evaluate(() => window.calls), [['event', 'roadmap_board_delete', { step: 'held', door: 'menu', view: 'board' }], ...outcome]);
        if (!undo) {
          await page.evaluate(() => window.leave('view'));
          assert.deepEqual(await page.evaluate(() => window.writtenSteps()), [{ id: 'course', prerequisites: [] }, { id: 'dock', prerequisites: ['course'] }]);
        }
      });
    } finally { await page.close(); }
  });
}
