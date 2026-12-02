import assert from 'node:assert/strict';
import { dirname, resolve } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

// The connect page's API key in Chromium, inside the real Shell at its own address: what generating one tells and reports.
// The account (`window.auth`), the sign-in door and the telemetry are stand-ins: events gather in `window.events` and Sentry
// reports, whole, in `window.issues`. The test answers the one `/v1` write the page makes.
const root = fileURLToPath(new URL('../../../', import.meta.url));
const repo = fileURLToPath(new URL('../../../../', import.meta.url));
const shellProducts = fileURLToPath(new URL('../../../src/shell/products.js', import.meta.url));
const telemetry = `
export const SESSION_KEY_STORAGE = 'windmill:beacon:key';
export const DEV_OPT_IN_STORAGE = 'windmill:beacon:dev';
export function track(name, props) { (window.events ??= []).push({ name, props }); }
export function reportError(error) { (window.reportedErrors ??= []).push(String(error)); }
export function routeFamily({ pathname }) { return pathname; }
`;
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { ConnectPage } from '/src/shell/connect/ConnectPage.jsx';
import '/src/styles/global.css';
window.mount = () => createRoot(document.getElementById('root')).render(
  React.createElement(Shell, { location: { pathname: '/app/connect', hash: '', search: '' }, neutral: { Component: ConnectPage, props: { inShell: true } } }));
window.entryReady = true;
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-connect-page-test`, logLevel: 'silent',
    define: { 'import.meta.env.VITE_API_BASE_URL': JSON.stringify('') },
    plugins: [{ name: 'connect-page-test', enforce: 'pre',
      resolveId(id, importer) {
        if (id === '/connect-page-entry.js') return '\0connect-page-entry';
        if (id.endsWith('/auth/AuthProvider.jsx')) return '\0connect-page-auth';
        if (id.endsWith('/auth/SignInDoor.jsx')) return '\0connect-page-door';
        if (importer && resolve(dirname(importer), id) === shellProducts) return '\0connect-page-products';
        if (id.endsWith('/telemetry/beacon.js')) return '\0connect-page-events';
        if (id.endsWith('/telemetry/sentry.js')) return '\0connect-page-issues';
      },
      load(id) {
        if (id === '\0connect-page-entry') return entry;
        if (id === '\0connect-page-auth') return 'export function useAuth() { return window.auth; } export default function AuthProvider({ children }) { return children; }';
        if (id === '\0connect-page-door') {
          return 'export const useSignInDoor = () => () => (window.doors ??= []).push("door"); export const useSignInDoorHost = () => () => {};';
        }
        if (id === '\0connect-page-products') {
          return 'export const PRODUCTS = []; export function joinLabels(labels) { return labels.join(" and "); } export function activeProduct() { return null; } export function homeHash() { return "#/"; }';
        }
        if (id === '\0connect-page-events') return telemetry;
        if (id === '\0connect-page-issues') {
          return 'export function captureError(kind, message, stack, route, tags = {}) { (window.issues ??= []).push({ kind, message, stack, route, tags }); }';
        }
      },
      configureServer(vite) {
        vite.middlewares.use('/app/connect', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><title>Connect test</title><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/connect-page-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [repo] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  try { await ready; } finally { await browser?.close(); await server?.close(); }
});

// The page with its API keys open, signed in or not; the key mint answers `status`. It answers what the page asks of
// `/v1` and counts the mints.
async function connect(t, { signedIn = true, status = 201 } = {}) {
  await ready;
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  const mints = [];
  await page.route('**/v1/**', (route) => {
    const request = route.request();
    if (request.method() !== 'POST' || new URL(request.url()).pathname !== '/v1/mcp-keys') {
      return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
    }
    mints.push(request.postDataJSON().name ?? null);
    return route.fulfill({ status, contentType: 'application/json',
      body: JSON.stringify(status === 201 ? { id: 'key-new', name: 'Laptop', token: 'wm_test_token', createdMs: Date.now() } : { error: 'Request failed' }) });
  });
  await page.goto(`${origin}/app/connect`);
  await page.waitForFunction(() => window.entryReady === true);
  await page.evaluate((signedIn) => {
    window.auth = signedIn
      ? { status: 'signed-in', user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, roomChanging: false, signOut: async () => false }
      : { status: 'ghost', user: null, roomChanging: false, signOut: async () => false };
    window.mount();
  }, signedIn);
  await page.getByRole('button', { name: /API keys/ }).click();
  return { page, mints };
}

const events = (page) => page.evaluate(() => window.events ?? []);
const issues = (page) => page.evaluate(() => window.issues ?? []);

test('API keys opens with the focus left on its disclosure, the form flush with the note above it, a failure scrolled into view and Done handing the focus to the name', async (t) => {
  const { page } = await connect(t, { status: 500 });
  const at = (selector) => page.locator(selector).first().evaluate((element) => Math.round(element.getBoundingClientRect().left));
  assert.deepEqual({ focus: await page.evaluate(() => document.activeElement.className), form: await at('.wm-key-form label') },
    { focus: 'wm-cn-summary', form: await at('.wm-cn-advanced .wm-cn-note') });
  await page.locator('.wm-cn-advanced').evaluate((keys) => keys.closest('.wm-room, .wm-page-content')?.scrollTo(0, 0));
  await page.getByRole('button', { name: 'Create key' }).click();
  const line = page.getByText('Couldn\'t create a key just now — try again.', { exact: true });
  await line.waitFor();
  assert.equal(await line.evaluate((element) => { const box = element.getBoundingClientRect(); return Math.round(box.top) >= 0 && Math.round(box.bottom) <= innerHeight; }), true);
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Create key', 'the focus stays on Create key');

  const minted = await connect(t);
  await minted.page.getByRole('button', { name: 'Create key' }).click();
  const once = minted.page.getByRole('region', { name: 'Copy your key now. It is shown once.' });
  await once.waitFor();
  assert.equal(await once.evaluate((region) => region === document.activeElement), true, 'the shown key takes the focus');
  await once.getByRole('button', { name: 'Done' }).click();
  assert.equal(await minted.page.getByLabel('Name it for where you will use it.').evaluate((field) => field === document.activeElement), true);
});

test('a key created on the connect page tells api_key_mint from connect, as minted or failed, never its name, and reports a failure once', async (t) => {
  const minted = await connect(t);
  await minted.page.getByLabel('Name it for where you will use it.').fill('Laptop');
  await minted.page.getByRole('button', { name: 'Create key' }).click();
  await minted.page.getByText('Authorization: Bearer wm_test_token', { exact: true }).waitFor();

  const failed = await connect(t, { status: 500 });
  await failed.page.getByRole('button', { name: 'Create key' }).click();
  await failed.page.getByText('Couldn\'t create a key just now — try again.', { exact: true }).waitFor();

  assert.deepEqual({ mints: [minted.mints, failed.mints], events: [await events(minted.page), await events(failed.page)],
    issues: [await issues(minted.page), await issues(failed.page)] }, {
    mints: [['Laptop'], [null]],
    events: [[{ name: 'api_key_mint', props: { outcome: 'minted', door: 'connect' } }], [{ name: 'api_key_mint', props: { outcome: 'failed', door: 'connect' } }]],
    issues: [[], [{ kind: 'account', message: 'account-key-mint', stack: '', route: '/app/connect', tags: { status: '500' } }]],
  });
});

test('a lapsed session on the connect page tells api_key_mint as lapsed, reports nothing and opens the sign-in door; signed out it only opens the door', async (t) => {
  const lapsed = await connect(t, { status: 401 });
  await lapsed.page.getByRole('button', { name: 'Create key' }).click();
  await lapsed.page.waitForFunction(() => (window.doors ?? []).length === 1);

  const signedOut = await connect(t, { signedIn: false });
  await signedOut.page.getByRole('button', { name: 'Create key' }).click();
  await signedOut.page.waitForFunction(() => (window.doors ?? []).length === 1);

  assert.deepEqual({ mints: [lapsed.mints, signedOut.mints], events: [await events(lapsed.page), await events(signedOut.page)],
    issues: [await issues(lapsed.page), await issues(signedOut.page)] }, {
    mints: [[null], []],
    events: [[{ name: 'api_key_mint', props: { outcome: 'lapsed', door: 'connect' } }], []],
    issues: [[], []],
  });
});
