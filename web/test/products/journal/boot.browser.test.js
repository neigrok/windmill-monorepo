import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { daysBefore, localDay } from '../../../src/platform/localDay.js';
import { beacon, withBrowserErrors } from '../roadmap/browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';
import { accountPage, journalServer } from './harness.mjs';

// The journal room as the app boots it: the real account provider, sign-in door and shell over the browser's own engine,
// its IndexedDB copy seeded by an earlier visit, and every `/v1` request the test's to answer or to hold.
const root = fileURLToPath(new URL('../../../', import.meta.url));
const repo = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import AuthProvider, { useAuth } from '/src/shell/auth/AuthProvider.jsx';
import { SignInDoorProvider } from '/src/shell/auth/SignInDoor.jsx';
import EntitlementsProvider from '/src/shell/billing/EntitlementsProvider.jsx';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { AiServiceAskHost } from '/src/shell/ai-services/AiServiceAskHost.jsx';
import { deviceReplicas } from '/src/shell/replicas.js';
import { localDay } from '/src/platform/localDay.js';
import { readDevice } from '/test/platform/sync/device.js';
import { deviceOnce } from '/test/platform/sync/page.js';
import { leaveVisit } from '/test/shell/visit.js';
import '/src/styles/global.css';

// The page's replicas, as the app's entry builds them; a test reaches the journal's through \`window.journalReplica\`.
const replicas = deviceReplicas();
const journalReplica = replicas.of('journal');
window.journalReplica = journalReplica;

// An earlier visit of this browser's, in this tab or another, that left \`account\`'s pages.
window.leaveVisit = (account) => leaveVisit(replicas, { account, product: 'journal' });
// The journal's device as this browser stores it, now or once it is as \`settled\` asks.
window.device = () => readDevice({ indexedDB, keyRange: IDBKeyRange, storeName: journalReplica.storeName });
window.deviceOnce = (settled) => deviceOnce(journalReplica.storeName, settled);

function Seat() {
  const { status } = useAuth();
  return React.createElement('output', { id: 'auth-state' }, status);
}

window.mount = () => {
  window.replica = () => journalReplica.engine?.getSnapshot() ?? null;
  window.room = createRoot(document.getElementById('root'));
  window.room.render(React.createElement(AuthProvider, { replicas },
    React.createElement(EntitlementsProvider, null, React.createElement(SignInDoorProvider, null, React.createElement(Seat),
      React.createElement(Shell, { location: { pathname: '/app/journal', hash: '#/journal', search: '' } })))));
  createRoot(document.getElementById('asks')).render(React.createElement(AiServiceAskHost));
};
// The person leaves the journal: its room goes, the shell's ask host stays.
window.leave = () => window.room.unmount();
window.entryReady = true;
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-journal-boot-test`,
    define: { 'import.meta.env.VITE_API_BASE_URL': JSON.stringify('') },
    plugins: [catalogImports(), { name: 'journal-boot-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/journal-boot-entry.js') return '\0journal-boot-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0journal-boot-events';
        if (id.endsWith('/telemetry/sentry.js')) return '\0journal-boot-issues';
      },
      load(id) {
        if (id === '\0journal-boot-entry') return entry;
        if (id === '\0journal-boot-events') return beacon;
        if (id === '\0journal-boot-issues') return 'export function captureError(product, operation) { (window.issues ??= []).push(operation); }';
      },
      configureServer(server) {
        server.middlewares.use('/journal-boot', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><title>Journal boot test</title><div id="root"></div><div id="asks"></div><script type="module" src="/journal-boot-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [repo] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  try { await ready; } finally { await browser?.close(); await server?.close(); }
});

const words = (account, day) => `${account} wrote on day ${day}. ${'The evening was long and quiet, and the words kept coming. '.repeat(8)}`;

// A visit of `account`'s that leaves its pages of the last twelve days in the browser's copy, from `page`, the tab under
// test or another.
function visit(page, backend, account) {
  backend.account = account;
  for (let daysAgo = 1; daysAgo <= 12; daysAgo += 1) {
    backend.takes(account, 'journal', [accountPage(daysBefore(localDay(), daysAgo), daysAgo, words(account, daysAgo))]);
  }
  return page.evaluate((account) => window.leaveVisit(account), account);
}

const unasked = { answer: 'unasked', answeredAt: null };

// One visit of account A's, then a fresh document whose `/v1/me` answers A, and whose read of A's AI services `readAiServices`
// answers, by default with echoes left off. The journal's service answers each tab's hello and pulls, as whichever tab leads the
// store pulls for them all. Every other `/v1` request is held.
async function boot(t, { height = 1000, readAiServices = (route) => route.fulfill({ status: 200, contentType: 'application/json',
  body: JSON.stringify({ coach: unasked, talk: unasked, echoes: { answer: 'off', answeredAt: 1797000000000 } }) }) } = {}) {
  await ready;
  const context = await browser.newContext({ viewport: { width: 1440, height } });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());

  const backend = journalServer();
  await context.exposeFunction('serve', (endpoint, request) => backend.serve(endpoint, request));

  await context.route('**/v1/**', async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === '/v1/me') return route.fulfill({ status: 200, contentType: 'application/json', body: '{"user":{"id":"A","name":"Ann"},"session":"s1"}' });
    if (path === '/v1/me/ai-services') return readAiServices(route);

    const [, endpoint] = /^\/journal\/v1\/sync\/(hello|pull)$/.exec(path) ?? [];
    if (!endpoint) return undefined;
    const { response } = await backend.serve(endpoint, route.request().postDataJSON());
    return route.fulfill({ status: response.status, contentType: 'application/json', body: JSON.stringify(response.body) });
  });
  const page = await context.newPage();
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/journal-boot#/journal`);
    await page.waitForFunction(() => window.entryReady);
    await visit(page, backend, 'A');
    await page.reload();
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate(() => window.mount());
    await page.waitForFunction(() => document.getElementById('auth-state').textContent === 'signed-in');
    await page.getByText('A wrote on day 1.').waitFor();
  });
  return { context, page, backend };
}

test('Chromium: another tab’s account is not drawn under this tab’s: the journal draws nothing of it while the shell catches up', async (t) => {
  const { context, page, backend } = await boot(t);
  await withBrowserErrors(page, async () => {
    await page.evaluate(() => {
      window.sawOther = false;
      const seen = () => { if (document.body.textContent.includes('B wrote') || document.querySelector('textarea')?.value.includes('B wrote')) window.sawOther = true; };
      new MutationObserver(seen).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
    });
    const other = await context.newPage();
    await other.goto(`${origin}/journal-boot#/journal`);
    await other.waitForFunction(() => window.entryReady);
    await visit(other, backend, 'B');
    // Well inside the shell's 20 s account poll, which would sign A back in.
    await page.getByText('A wrote on day 1.').waitFor({ state: 'detached', timeout: 5000 });
    await page.waitForTimeout(1000);
    assert.deepEqual(await page.evaluate(() => ({ seat: document.getElementById('auth-state').textContent, bound: window.replica().account,
      sawOther: window.sawOther, days: document.querySelectorAll('.journal-day:not(.journal-today)').length,
      today: document.querySelector('textarea.journal-input').value, issues: window.issues ?? [] })),
    { seat: 'signed-in', bound: 'B', sawOther: false, days: 0, today: '', issues: [] });
  });
});

test('Chromium: a journal opened while echoes is unasked takes no input until the account is read, then asks, blocking; leaving takes the ask down', async (t) => {
  let read;
  const reading = new Promise((resolve) => { read = resolve; });
  const { page } = await boot(t, { readAiServices: read });
  await withBrowserErrors(page, async () => {
    const route = await reading;
    const waiting = await page.evaluate(() => ({ inert: document.querySelector('.journal-root').inert, dialogs: document.querySelectorAll('dialog').length }));

    await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ coach: unasked, talk: unasked, echoes: unasked }) });
    const dialog = page.getByRole('dialog', { name: 'Turn on echoes?' });
    await dialog.waitFor();
    const asked = { inert: await page.evaluate(() => document.querySelector('.journal-root').inert), buttons: await dialog.getByRole('button').allInnerTexts() };

    await page.evaluate(() => window.leave());
    await dialog.waitFor({ state: 'detached' });

    assert.deepEqual({ waiting, asked, told: await page.evaluate(() => (window.events ?? []).filter((event) => event.name.startsWith('ai_consent'))),
      issues: await page.evaluate(() => window.issues ?? []) }, {
      waiting: { inert: true, dialogs: 0 },
      asked: { inert: true, buttons: ['Leave off', 'Turn on'] },
      told: [{ name: 'ai_consent_shown', props: { feature: 'echoes' } }],
      issues: [],
    });
  });
});

test('Chromium: a page restored from the back/forward cache keeps the canvas, what was typed and its scroll, and saves it once restored', async (t) => {
  const { page } = await boot(t, { height: 600 });
  await withBrowserErrors(page, async () => {
    const field = page.getByRole('textbox', { name: 'Write today' });
    await field.fill('Typed before the page was cached');
    const box = await page.locator('.journal-scroll').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, -1500);
    await page.waitForFunction(() => {
      const scroller = document.querySelector('.journal-scroll');
      return scroller.scrollTop > 0 && scroller.scrollTop < scroller.scrollHeight - scroller.clientHeight - 1000;
    });
    await page.evaluate(() => new Promise((settled) => setTimeout(settled, 300)));
    const before = await page.evaluate(() => {
      window.canvasBefore = document.querySelector('.journal-scroll');
      return window.canvasBefore.scrollTop;
    });
    const restored = await page.evaluate(async () => {
      const { engine } = window.journalReplica;
      window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
      // The typed burst's save comes due while the engine is suspended.
      await new Promise((resolve) => setTimeout(resolve, 800));
      const suspended = { closed: engine.closed, entries: (await window.device()).activeReplica.entries('self/journal').length,
        sameCanvas: document.querySelector('.journal-scroll') === window.canvasBefore };
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      await engine.restoring;
      await new Promise((frame) => requestAnimationFrame(() => setTimeout(frame, 50)));
      const scroller = document.querySelector('.journal-scroll');
      return { suspended, sameCanvas: scroller === window.canvasBefore, closed: engine.closed, scrollTop: scroller.scrollTop,
        typed: document.querySelector('textarea.journal-input').value };
    });
    assert.deepEqual(restored, { suspended: { closed: true, entries: 0, sameCanvas: true }, sameCanvas: true, closed: false,
      scrollTop: before, typed: 'Typed before the page was cached' });
    await page.evaluate(async () => {
      await window.deviceOnce(({ activeReplica }) => activeReplica.entries('self/journal')
        .some((entry) => entry.intent.d.some((change) => change.x?.body.text === 'Typed before the page was cached')));
    });
    assert.deepEqual(await page.evaluate(() => window.issues ?? []), []);
  });
});

test('Chromium: a save the back/forward cache held while another tab signed A out and B in lands in no seat, told and never reported', async (t) => {
  const { context, page, backend } = await boot(t);
  await withBrowserErrors(page, async () => {
    await page.getByRole('textbox', { name: 'Write today' }).fill('Typed under A before the page was cached');
    // The typed burst's save comes due while the engine is suspended.
    await page.evaluate(() => {
      window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
      return new Promise((resolve) => setTimeout(resolve, 800));
    });
    const other = await context.newPage();
    await other.goto(`${origin}/journal-boot#/journal`);
    await other.waitForFunction(() => window.entryReady);
    await visit(other, backend, 'B');
    await other.close();
    const restored = await page.evaluate(async () => {
      const { engine } = window.journalReplica;
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      await engine.restoring;
      await new Promise((resolve) => setTimeout(resolve, 300));
      const device = await window.device();
      return { landed: device.replicas.flatMap((replica) => replica.entries('self/journal'))
        .filter((entry) => JSON.stringify(entry.intent).includes('Typed under A')).length,
      commits: (window.events ?? []).filter((event) => event.name === 'sync_commit').map((event) => event.props.outcome),
      issues: window.issues ?? [] };
    });
    assert.deepEqual(restored, { landed: 0, commits: ['not-writable'], issues: [] });
  });
});
