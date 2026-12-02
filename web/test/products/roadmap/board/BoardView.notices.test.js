import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { beacon, boardEvents, learnToSailNodes, withBrowserErrors } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { default: BoardView } = await import('../../../../src/products/roadmap/board/BoardView.jsx');
const { SkillTree } = await import('../../../../src/products/roadmap/model/SkillTree.js');
const { ANONYMOUS_OWNER, createdToast } = await import('../../../../src/products/roadmap/copy.js');

for (const breakpoint of ['desktop', 'tablet', 'phone']) {
  test(`BoardView notices: ${breakpoint} keeps the device line and Fork offer on phones`, () => {
    const html = renderToStaticMarkup(React.createElement(BoardView, {
      tree: new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: learnToSailNodes }),
      completed: new Set(['course', 'parts', 'rig']), completedAt: {}, breakpoint,
      onSelect: () => {}, deviceLine: { text: ANONYMOUS_OWNER, onSignIn: () => {} }, onFork: () => {},
    }));
    assert.deepEqual({
      deviceLine: html.includes('board-device-line'),
      fork: html.includes('Fork this tree'),
      complete: html.includes('st-board-swipe-complete'),
      create: html.includes('New step'),
    }, { deviceLine: breakpoint === 'phone', fork: breakpoint === 'phone', complete: false, create: false });
  });
}

for (const breakpoint of ['desktop', 'phone']) {
  for (const state of ['empty', 'complete']) {
    test(`BoardView notices: ${breakpoint} reader ${state} state offers no New step`, () => {
      const nodes = state === 'empty' ? [] : learnToSailNodes;
      const html = renderToStaticMarkup(React.createElement(BoardView, {
        tree: new SkillTree({ id: 'sail', title: 'Learn to sail', nodes }),
        completed: new Set(nodes.map(({ id }) => id)), completedAt: {}, breakpoint, onSelect: () => {},
      }));
      assert.deepEqual({
        empty: html.includes('Your first step'),
        complete: html.includes('All 8 steps done'),
        create: html.includes('New step'),
      }, { empty: false, complete: state === 'complete', create: false });
    });
  }
}

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useCallback, useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { StepDetail } from '/src/products/roadmap/step/StepDetail.jsx';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { ANONYMOUS_OWNER } from '/src/products/roadmap/copy.js';

window.openRoom = (nodes, options = {}) => {
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes });
  const band = window.innerWidth < 744 ? 'phone' : window.innerWidth < 1280 ? 'tablet' : 'desktop';
  const completed = new Set(options.completed ?? ['course', 'parts', 'rig']);
  const completedAt = { course: 1, parts: 2, rig: 3 };
  const call = (name) => (window.calls ??= []).push(name);
  function Room() {
    const [query, setQuery] = useState(() => new BoardQuery());
    const [address, setAddress] = useState(null);
    const signIn = useCallback(() => call('sign_in'), []);
    const fork = useCallback(() => call('fork'), []);
    const close = useCallback(() => setAddress(null), []);
    const select = useCallback((id) => setAddress({ id, trail: [id], door: 'card' }), []);
    return React.createElement(React.Fragment, null,
      React.createElement('div', { className: 'st-view-layer--board is-active', style: { position: 'fixed', inset: 0 } },
        React.createElement(BoardView, {
          tree, completed, completedAt, active: true, breakpoint: band, topInset: 110,
          query, onQuery: setQuery, onSelect: select,
          toast: options.toast, onToastShown: () => call('toast_shown'),
          deviceLine: options.device ? { text: ANONYMOUS_OWNER, onSignIn: signIn } : null,
          onFork: options.reader && band === 'phone' ? fork : null,
        })),
      address && React.createElement(StepDetail, {
        tree, completed, completedAt, address, breakpoint: band, roadmapTitle: 'Learn to sail',
        editable: false, deletable: false, onBack: close, onClose: close, onOpenStep: select,
        stepLink: 'https://windmill.test/t/sail#?step=' + address.id,
        onOpenInGraph: () => call('graph'), onNotify: () => {},
      }));
  }
  createRoot(document.getElementById('root')).render(React.createElement(Room));
};
window.entryReady = true;
`;

let server, browser, origin, starting;
function ready() {
  starting ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-board-notices-test`,
      plugins: [catalogImports(), { name: 'board-notices-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/board-notices-entry.js') return '\0board-notices-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0board-notices-beacon';
        },
        load(id) {
          if (id === '\0board-notices-entry') return entry;
          if (id === '\0board-notices-beacon') return beacon;
        },
        configureServer(server) {
          server.middlewares.use('/board-notices-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/board-notices-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
      server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } },
    });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
  })();
  return starting;
}
after(async () => {
  try { await starting; } finally { await browser?.close(); await server?.close(); }
});

async function inRoom(width, options, run) {
  await ready();
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  try {
    await withBrowserErrors(page, async () => {
      await page.clock.install({ time: new Date('2026-11-03T11:59:00Z') });
      await page.clock.pauseAt(new Date('2026-11-03T12:00:00Z'));
      await page.goto(`${origin}/board-notices-test`);
      await page.waitForFunction(() => window.entryReady);
      await page.evaluate(([nodes, options]) => openRoom(nodes, options), [learnToSailNodes, options]);
      await page.locator('.st-board').waitFor();
      await page.evaluate(() => document.fonts.ready);
      await run(page);
    });
  } finally { await page.close(); }
}

for (const width of [390, 320]) {
  test(`Chromium reader Board: ${width}px Fork offer is before the band and emits its bounded event`, async () => {
    await inRoom(width, { reader: true }, async (page) => {
      const offer = page.getByRole('button', { name: 'Fork this tree', exact: true });
      assert.equal(await offer.evaluate((node) => {
        const band = document.querySelector('.st-board-phone-band');
        return Boolean(node.compareDocumentPosition(band) & Node.DOCUMENT_POSITION_FOLLOWING)
          && node.getBoundingClientRect().bottom <= band.getBoundingClientRect().top
          && node.getBoundingClientRect().width === document.querySelector('.st-board-phone').clientWidth;
      }), true);
      await offer.click();
      assert.deepEqual(await page.evaluate(() => window.calls), ['fork']);
      assert.deepEqual(await boardEvents(page), ['roadmap_verb {"verb":"fork","door":"offer","view":"board","band":"phone"}']);
    });
  });
}

for (const width of [1440, 390]) {
  test(`Chromium reader Board: ${width}px cards and real step detail expose no writes`, async () => {
    await inRoom(width, { reader: true }, async (page) => {
      assert.equal(await page.getByRole('button', { name: 'New step', exact: true }).count(), 0);
      assert.equal(await page.locator('.st-board-swipe, .st-board-swipe-complete').count(), 0);
      const card = page.locator('.st-board-card[data-step-id="wind"]');
      await card.focus();
      for (const key of ['c', 'Backspace', 'Delete']) await page.keyboard.press(key);
      assert.deepEqual(await page.evaluate(() => window.calls ?? []), []);
      assert.equal(await page.locator('.st-board-card[data-step-id="wind"]').count(), 1);
      await card.dispatchEvent('pointerdown', { pointerId: 1, pointerType: 'touch', isPrimary: true, clientX: 100, clientY: 200, button: 0 });
      await page.clock.runFor(1000);
      await card.dispatchEvent('pointerup', { pointerId: 1, pointerType: 'touch', isPrimary: true, clientX: 100, clientY: 200, button: 0 });
      await card.dispatchEvent('click');
      assert.equal(await page.locator('.st-board-bulk').count(), 0);
      assert.equal(await page.getByRole('article').count(), 0);
      await card.click();
      const step = page.getByRole('article', { name: 'Read the wind', exact: true });
      await step.waitFor();
      assert.equal(await step.getAttribute('aria-modal'), null);
      assert.equal(await page.getByRole('dialog').count(), 0);
      assert.equal(await step.getByRole('tablist').count(), 0);
      assert.equal(await page.locator('.st-step-private').count(), 0);
      assert.equal(await page.getByRole('button', { name: 'More', exact: true }).count(), 0);
      for (const name of ['Edit name', 'Complete', 'Reset', 'Delete step', 'Add subtask']) {
        assert.equal(await page.getByRole('button', { name, exact: true }).count(), 0);
      }
      assert.deepEqual(await step.locator('.st-step-relation-item').allTextContents(), ['Requires1', 'Opens1']);
      await step.getByRole('button', { name: /^Requires/ }).click();
      assert.equal(await step.getByRole('region', { name: 'Requires', exact: true }).count(), 1);
      assert.deepEqual(await page.evaluate(() => window.calls ?? []), []);
      assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_board_step_action')), [
        { name: 'roadmap_board_step_action', props: { surface: 'document', action: 'relation', relation: 'requires', door: 'line' } },
      ]);
    });
  });
}
