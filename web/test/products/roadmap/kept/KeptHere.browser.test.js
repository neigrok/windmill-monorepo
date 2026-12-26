// Kept on this browser in Chromium, over the browser engine on the page's own IndexedDB: each change that cannot land is
// told to the intake once, and each notice no rule lists is reported once, however often the engine republishes its
// notices, with storage refused (once a page load) and with storage kept (once on this browser, past two hundred
// notices); and a kept change's Discard asks first, takes that change alone, reports a failure once under the list's own
// name, and closes quietly on a notice the engine no longer holds.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { FakeTransport } from '../../../platform/sync/fakes.js';
import { roadmap as registry } from '../../../platform/sync/registries.js';
import { beacon } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { StoreName } from '/src/platform/sync/store.js';
import { freshDevice, seedDevice } from '/test/platform/sync/device.js';
import { heldReplicas } from '/test/platform/sync/face.js';
import { connect, openCopy } from '/test/platform/sync/page.js';
import { KeptHere } from '/src/products/roadmap/kept/KeptHere.jsx';
import { KeptList } from '/src/products/roadmap/kept/KeptList.jsx';
import { useOfferedAccountRows } from '/src/shell/ProductSessions.jsx';

const stamp = '1000:0:r_aaaaaaaaaaaa';
window.events = [];
window.issues = [];
let replicas;
// The account's copy in this browser, off line, with the \`notices\` an earlier visit left in it where this is its first page.
window.openKept = async (notices) => {
  const storeName = new StoreName('kept-test');
  if (notices) {
    const device = freshDevice('rp_' + '1'.repeat(32), { state: 'bound', account: 'A', serverEpoch: 'ep-1' });
    device.activeReplica.notices.push(...notices.map(([n, code]) => notice(n, code)));
    await seedDevice({ indexedDB, keyRange: IDBKeyRange, storeName }, device);
  }

  window.copy = await openCopy({ product: 'roadmap', storeName });
  window.engine = copy.engine;
  await engine.start();
  replicas = heldReplicas('roadmap', engine, { signedIn: true });
};
const provided = (element) => React.createElement(SyncReplicasContext.Provider, { value: replicas }, element);
const tree = 'tree/t_0000000000000001';
const words = (n) => ({ label: 'Step ' + n, description: 'Words of step ' + n });
const notice = (n, code = 'scope-dead') => ({ id: 'notice:g' + n + '/0', scope: tree, code, at: 1800000000000,
  content: { d: [{ t: 'node', id: 'n' + n, f: Object.fromEntries(Object.entries(words(n)).map(([name, value]) => [name, [value, stamp]])) }] } });
// One more change, which its roadmap's service refuses.
window.refused = async (n) => {
  await engine.commit(tree, [{ op: 'create', t: 'node', id: 'n' + n, f: words(n) }]);
  connect(true);
};
// A write that changes nothing roadmap's notices hold.
window.unrelated = (n) => engine.commit('self/roadmap', [],
  { local: { 'landing:t_0000000000000009': { nodes: ['u' + n], edges: [], revived: [], names: [] } } });
window.mountHere = () => createRoot(document.getElementById('fixture')).render(provided(React.createElement(KeptHere)));
// The list over the engine, its Discard answered by \`dismiss\`.
window.mountList = (dismiss) => {
  const notices = engine.observeNotices('roadmap').getSnapshot().notices;
  const door = { observe: (scope) => engine.observe(scope), dismissNotices: dismiss };
  createRoot(document.getElementById('fixture')).render(React.createElement(KeptList, { engine: door, notices, onClose: () => { window.closed = true; } }));
};
// Kept here with the account menu's rows it offers, each a button that opens what it offers.
function Menu() {
  return useOfferedAccountRows().map((row) => React.createElement('button', { key: row.label, className: 'menu-row', onClick: row.onSelect }, row.label));
}
window.mountMenu = () => createRoot(document.getElementById('fixture')).render(
  provided(React.createElement(React.Fragment, null, React.createElement(Menu), React.createElement(KeptHere))));
window.entryReady = true;
`;
const sentry = 'export function captureError(kind, operation, stack, route, tags = {}) { window.issues.push({ operation, tags }); }';

let server, browser, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-kept-test`, logLevel: 'error',
      plugins: [catalogImports(), { name: 'kept-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/kept-entry.js') return '\0kept-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0kept-beacon';
          if (id.endsWith('/telemetry/sentry.js')) return '\0kept-sentry';
        },
        load(id) {
          if (id === '\0kept-entry') return entry;
          if (id === '\0kept-beacon') return beacon;
          if (id === '\0kept-sentry') return sentry;
        },
        configureServer(vite) {
          vite.middlewares.use('/kept-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="fixture"></div><script type="module" src="/kept-entry.js"></script>');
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

// One browser context, its own IndexedDB and storage; `refused` makes every reach for localStorage throw.
async function withContext({ refused = false, width = 1280 }, run) {
  await start();
  const context = await browser.newContext({ viewport: { width, height: 800 }, reducedMotion: 'reduce' });
  if (refused) await context.addInitScript(() => Object.defineProperty(window, 'localStorage', { configurable: true, get() { throw new DOMException('denied', 'SecurityError'); } }));
  const backend = new FakeTransport({ registry, product: new RoadmapProduct(), now: () => Date.now() });
  backend.account = 'A';
  await context.exposeFunction('serve', (endpoint, request) => backend.serve(endpoint, request));

  const page = await context.newPage();
  const failures = [];
  page.on('pageerror', (error) => failures.push(error.message));
  try {
    await run(page);
    assert.deepEqual(failures, [], 'the page threw nothing');
  } finally {
    await context.close();
  }
}

// Opens the page over the browser's copy, which holds the notices `kept`, each a number and its code, where this is its first page.
async function open(page, kept = null) {
  await page.goto(`${origin}/kept-test`);
  await page.waitForFunction(() => window.entryReady, null, { timeout: 30_000 });
  await page.evaluate((kept) => window.openKept(kept), kept);
}

// What the page told: each change that cannot land told to the intake, and each failure reported, by its tags.
const said = (page) => page.evaluate(() => ({
  told: window.events.filter((event) => event.name === 'roadmap_write_cannot_land').length,
  reported: window.issues.map(({ operation, tags }) => [operation, tags.code ?? null]),
}));

// Unrelated engine writes, each published to the page, then two frames for React to commit what they changed.
async function unrelatedWrites(page, count) {
  await page.evaluate(async (count) => {
    for (let n = 0; n < count; n++) await window.unrelated(n);
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  }, count);
  await page.waitForTimeout(300);
}

test('with storage refused, each change that cannot land is told once a page load, however often the engine writes, and a new one once', async () => {
  await withContext({ refused: true }, async (page) => {
    await open(page, [[1], [2], [3], [4, 'invalid'], [5, 'Odd code!']]);
    await page.evaluate(() => window.mountHere());
    await page.waitForFunction(() => window.events.length === 3, null, { timeout: 10_000 });
    await unrelatedWrites(page, 10);
    assert.deepEqual(await said(page), { told: 3, reported: [['roadmap-kept-unexpected', 'invalid'], ['roadmap-kept-unexpected', 'other']] },
      'unrelated writes tell nothing again, and a code no refusal spells is reported as other');
    await page.evaluate(() => window.refused(6));
    await page.waitForFunction(() => window.events.length === 4, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    assert.deepEqual((await said(page)).told, 4, 'a new change is told once');

    await open(page);
    await page.evaluate(() => window.mountHere());
    await page.waitForFunction(() => window.events.length === 4, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    assert.deepEqual(await said(page), { told: 4, reported: [['roadmap-kept-unexpected', 'invalid'], ['roadmap-kept-unexpected', 'other']] },
      'a browser that keeps nothing tells each change again once on the next page load, and no more');
  });
});

test('with storage kept, more than two hundred changes are each told once on this browser: unrelated writes and reloads tell none', async () => {
  await withContext({}, async (page) => {
    await open(page, [...Array.from({ length: 250 }, (_, n) => [n + 1]), [900, 'invalid']]);
    await page.evaluate(() => window.mountHere());
    await page.waitForFunction(() => window.events.length === 250, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    assert.deepEqual({ said: await said(page), stored: await page.evaluate(() => JSON.parse(localStorage.getItem('windmill:roadmap:kept-told')).length) },
      { said: { told: 250, reported: [['roadmap-kept-unexpected', 'invalid']] }, stored: 251 }, 'each notice is told once and its id kept, past two hundred');

    await open(page);
    await page.evaluate(() => window.mountHere());
    await unrelatedWrites(page, 5);
    assert.deepEqual(await said(page), { told: 0, reported: [] }, 'a reload tells nothing again');
    await page.evaluate(() => window.refused(251));
    await page.waitForFunction(() => window.events.length === 1, null, { timeout: 10_000 });

    await open(page);
    await page.evaluate(() => window.mountHere());
    await unrelatedWrites(page, 5);
    assert.deepEqual({ said: await said(page), stored: await page.evaluate(() => JSON.parse(localStorage.getItem('windmill:roadmap:kept-told')).length) },
      { said: { told: 0, reported: [] }, stored: 252 }, 'the new change, told on the page before, is not told again');
  });
});

for (const [answer, reported, discarded] of [['not held', [], []], ['throws', [['roadmap-kept-discard', null]], []]]) {
  test(`a kept change's Discard the engine answers ${answer === 'not held' ? 'with a notice it no longer holds closes the change quietly' : 'by throwing reports once, under the list\'s own name, and keeps the change'}`, async () => {
    await withContext({ width: 390 }, async (page) => {
      await open(page, [[1]]);
      await page.evaluate((answer) => window.mountList(answer === 'not held' ? async () => false : async () => { throw new Error('the store did not commit'); }), answer);
      await page.locator('.st-kept-row').click();
      await page.getByRole('button', { name: 'Discard', exact: true }).click();
      await page.getByRole('alertdialog').getByRole('button', { name: 'Discard', exact: true }).click();
      if (answer === 'not held') await page.locator('.st-kept-count').waitFor({ timeout: 10_000 });
      else await page.locator('.st-kept-band .st-kept-discard').waitFor({ timeout: 10_000 });
      assert.deepEqual({
        reported: (await said(page)).reported,
        discarded: await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_kept' && event.props.step === 'discard')),
      }, { reported, discarded });
    });
  });
}

test('on a phone, Discard asks in a sheet and takes one change alone, and the last one closes the list and leaves the account menu', async () => {
  await withContext({ width: 390 }, async (page) => {
    await open(page, [[1], [2]]);
    await page.evaluate(() => window.mountMenu());
    await page.locator('.menu-row').click();
    await page.locator('.st-kept-row').filter({ hasText: 'Step 1' }).click();
    assert.deepEqual({
      title: await page.locator('.st-kept-page h2').textContent(),
      detail: await page.locator('.st-kept-detail').textContent(),
      words: await page.locator('.st-kept-words').textContent(),
      acts: await page.locator('.st-kept-band button').allTextContents(),
    }, { title: 'Step 1', detail: 'Roadmap deleted elsewhere.', words: 'Words of step 1', acts: ['Discard', 'Copy'] });

    await page.locator('.st-kept-band').getByRole('button', { name: 'Discard', exact: true }).click();
    const sheet = page.getByRole('alertdialog', { name: 'Discard this change?', exact: true });
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Keep', 'Keep takes focus');
    await sheet.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.locator('.st-kept-count').waitFor({ timeout: 10_000 });
    assert.deepEqual(await page.locator('.st-kept-row-title').allTextContents(), ['Step 2']);

    await page.locator('.st-kept-row').click();
    await page.locator('.st-kept-band').getByRole('button', { name: 'Discard', exact: true }).click();
    await sheet.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.locator('.st-kept-page').waitFor({ state: 'detached', timeout: 10_000 });
    await page.locator('.menu-row').waitFor({ state: 'detached', timeout: 10_000 });
    assert.deepEqual(await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_kept').map((event) => event.props)),
      [{ step: 'open', count: '2-5' }, { step: 'discard', reason: 'roadmapDeleted' }, { step: 'discard', reason: 'roadmapDeleted' }]);
  });
});

test('a Discard question whose change leaves the list meanwhile goes with it, and is never asked of the change that takes its place', async () => {
  await withContext({ width: 1440 }, async (page) => {
    await open(page, [[1], [2]]);
    await page.evaluate(() => window.mountMenu());
    await page.locator('.menu-row').click();
    await page.locator('.st-kept-actions').getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('alertdialog', { name: 'Discard this change?', exact: true }).waitFor();
    await page.evaluate(() => window.engine.dismissNotices(['notice:g1/0']));
    await page.waitForFunction(() => document.querySelectorAll('.st-kept-row').length === 1, null, { timeout: 10_000 });
    assert.deepEqual({
      selected: await page.locator('.st-kept-row[aria-current="true"] .st-kept-row-title').textContent(),
      asking: await page.getByRole('alertdialog').count(),
    }, { selected: 'Step 2', asking: 0 });
  });
});
