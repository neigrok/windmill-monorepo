import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { beacon } from './browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';
import { BrowsePage } from '/src/products/roadmap/browse/BrowsePage.jsx';
import { PasteComposer } from '/src/products/roadmap/paste/PasteComposer.jsx';
import { parsePlan } from '/src/products/roadmap/paste/planGrammar.js';
import { fetchTending, startTend, fetchRun } from '/src/products/roadmap/tending/tendingClient.js';
import { BoundaryFailure, reportRoadmapFailure, reportUnexpectedFailure } from '/src/products/roadmap/reportFailure.js';
import { ReplicaChanged } from '/src/platform/sync/engine.js';
const doors = {
  browse: () => React.createElement(BrowsePage),
  composer: () => React.createElement(PasteComposer, {
    append: true, text: '- Rig the boat', parse: parsePlan('- Rig the boat', []), kinds: [], planting: false,
    onTextChange() {}, onKindsChange() {}, onClose() {}, onPlant() {},
  }),
};
window.issues = [];
window.events = [];
window.mount = (door) => createRoot(document.getElementById('fixture')).render(doors[door]());
window.tend = { fetchTending, startTend, fetchRun };
window.reporting = { BoundaryFailure, ReplicaChanged, reportRoadmapFailure, reportUnexpectedFailure };
window.entryReady = true;
`;
const auth = `
const signedIn = { status: 'signed-in', user: { id: 'u_1', email: 'a@example.com' }, account: null, refresh: async () => {} };
export const useAuth = () => signedIn;
export const AuthProvider = ({ children }) => children;
`;
let server, browser, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-report-failure-test`,
      plugins: [catalogImports(), { name: 'report-failure-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/report-failure-entry.js') return '\0report-failure-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0report-failure-beacon';
          if (id.endsWith('/telemetry/sentry.js')) return '\0report-failure-sentry';
          if (id.endsWith('/auth/AuthProvider.jsx')) return '\0report-failure-auth';
        },
        load(id) {
          if (id === '\0report-failure-entry') return entry;
          if (id === '\0report-failure-beacon') return beacon;
          if (id === '\0report-failure-auth') return auth;
          if (id === '\0report-failure-sentry') return 'export function captureError(kind, operation, stack, route) { window.issues.push({ operation, route }); (window.stacks ??= []).push(stack); }';
        },
        configureServer(vite) {
          vite.middlewares.use('/report-failure-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="fixture"></div><script type="module" src="/report-failure-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
      server: { host: '127.0.0.1', port: 0 } });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
  })();
  return ready;
}
after(async () => { await browser?.close(); await server?.close(); });

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

// One fresh page holding `door`, with `answers` replying to each API path: { 'POST /v1/x': fulfil options, 'abort' or a function of the route }.
async function withDoor(door, answers, run) {
  await start();
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, reducedMotion: 'reduce' });
  const page = await context.newPage();
  const failures = [];
  page.on('pageerror', (error) => failures.push(error.message));
  await page.route(/\/v1\//, (route) => {
    const request = route.request();
    const answer = answers[`${request.method()} ${new URL(request.url()).pathname}`];
    if (answer === undefined) return route.fulfill(json({ error: 'unexpected' }, 404));
    if (answer === 'abort') return route.abort('failed');
    if (typeof answer === 'function') return answer(route);
    return route.fulfill(answer);
  });
  try {
    await page.goto(`${origin}/report-failure-test`);
    await page.waitForFunction(() => window.entryReady);
    if (door) await page.evaluate((name) => window.mount(name), door);
    await run(page);
    assert.deepEqual(failures, []);
  } finally {
    await context.close();
  }
}

const said = (page) => page.evaluate(() => ({ issues: window.issues, events: window.events }));

const GALLERY = json({ count: 1, entries: [{ id: 't_g', title: 'Learn to sail', done: 1, total: 3, dominantKind: 'sky', forks: 2, updatedAt: 1700000000000 }], nextCursor: '' });

for (const [answer, issues, outcome] of [
  [json({ error: 'boom' }, 500), [{ operation: 'roadmap-fork', route: '#/app' }], 'failed'],
  ['abort', [{ operation: 'roadmap-fork', route: '#/app' }], 'failed'],
  [json({ error: 'nope' }, 403), [], 'failed'],
  [json({ error: 'expired' }, 401), [], 'unauthenticated'],
]) {
  test(`a gallery Fork answered ${answer.status ?? answer} reports ${issues.length} and emits ${outcome}`, async () => {
    await withDoor('browse', { 'GET /v1/gallery': GALLERY, 'POST /v1/trees/t_g/fork': answer }, async (page) => {
      await page.getByRole('button', { name: /Fork/ }).first().click();
      await page.waitForFunction(() => window.events.some((event) => event.name === 'fork_attempt' && event.props?.outcome));
      assert.deepEqual(await said(page), {
        issues,
        events: [
          { name: 'roadmap_gallery', props: { step: 'load', outcome: 'available' } },
          { name: 'fork_attempt', props: { mode: 'browse' } },
          { name: 'fork_attempt', props: { mode: 'browse', outcome } },
        ],
      });
    });
  });
}

test("Add to tree wears Plant's style in a room with no birth page mounted", async () => {
  await withDoor('composer', {}, async (page) => {
    const plant = page.locator('.pc-plant');
    await plant.waitFor();
    assert.deepEqual(await plant.evaluate((button) => {
      const style = getComputedStyle(button);
      const brand = document.body.appendChild(Object.assign(document.createElement('i'), { style: 'background: var(--color-brand)' }));
      const wears = style.backgroundColor === getComputedStyle(brand).backgroundColor;
      brand.remove();
      return { padding: style.padding, radius: style.borderRadius !== '0px', font: style.fontWeight, border: style.borderStyle, brand: wears };
    }), { padding: '10px 20px', radius: true, font: '800', border: 'none', brand: true });
  });
});

test('Ask AI reports a failed or lost request and an unreadable answer under one name, never a refusal', async () => {
  const cases = [
    [json({ error: 'boom' }, 500), 1],
    ['abort', 1],
    [{ status: 200, contentType: 'text/html', body: '<!doctype html>' }, 1],
    [json({ error: 'slow down' }, 429), 0],
  ];
  for (const [answer, reported] of cases) {
    await withDoor(null, { 'POST /v1/trees/t_a/tend': answer }, async (page) => {
      assert.equal(await page.evaluate(() => window.tend.startTend('t_a', 'Add a step')), null);
      assert.deepEqual(await said(page), { issues: Array(reported).fill({ operation: 'roadmap-tend', route: '#/app' }), events: [] });
    });
  }
  await withDoor(null, { 'POST /v1/trees/t_a/tend': json({ runId: 'r_1' }, 202) }, async (page) => {
    assert.deepEqual(await page.evaluate(() => window.tend.startTend('t_a', 'Add a step')), { runId: 'r_1' });
    assert.deepEqual(await said(page), { issues: [], events: [] });
  });
});

test('a report carries no line of the message, even one written like a stack frame', async () => {
  await withDoor(null, {}, async (page) => {
    const stack = await page.evaluate(() => {
      window.reporting.reportRoadmapFailure('roadmap-load', new Error('CANARY\n    at CANARYFN (https://CANARYFILE/x.js:1:2)'));
      return window.stacks[0];
    });
    assert.equal(stack.includes('CANARY'), false);
    assert.match(stack, /^Error\n\s+at /);
  });
});

test('a lost request reports only while someone is watching; a refusal, a browser refusing storage, a judged failure and a write a seat change overtook never do', async () => {
  await withDoor(null, {}, async (page) => {
    const reported = await page.evaluate(() => {
      const { BoundaryFailure, ReplicaChanged, reportRoadmapFailure, reportUnexpectedFailure } = window.reporting;
      const lands = (failure, { hidden = false, offline = false } = {}) => {
        Object.defineProperty(document, 'visibilityState', { value: hidden ? 'hidden' : 'visible', configurable: true });
        Object.defineProperty(navigator, 'onLine', { value: !offline, configurable: true });
        window.issues.length = 0;
        reportUnexpectedFailure('roadmap-share', failure);
        return window.issues.length;
      };
      const judged = (failure) => {
        window.issues.length = 0;
        reportRoadmapFailure('roadmap-replica-write', failure);
        return window.issues.length;
      };
      return {
        serverFailure: lands({ status: 500 }),
        refusal: lands({ status: 403 }),
        lostWatched: lands({ status: 0 }),
        lostHidden: lands({ status: 0 }, { hidden: true }),
        lostOffline: lands({ status: 0 }, { offline: true }),
        anyOtherException: lands(new TypeError('boom')),
        storageSecurity: lands(new DOMException('no', 'SecurityError')),
        storageQuota: lands(new DOMException('no', 'QuotaExceededError')),
        judged: judged(new BoundaryFailure('read failed')),
        seatChanged: judged(new ReplicaChanged()),
        storeFailed: judged(new TypeError('the device store did not commit')),
      };
    });
    assert.deepEqual(reported, {
      serverFailure: 1, refusal: 0, lostWatched: 1, lostHidden: 0, lostOffline: 0, anyOtherException: 1, storageSecurity: 0, storageQuota: 0,
      judged: 0, seatChanged: 0, storeFailed: 1,
    });
  });
});
