import assert from 'node:assert/strict';
import { mkdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

// The signed-in settings page in Chromium, as the shell draws it: the real Shell, whose room contains its layout and paint, the
// real page and its own sections at their own address, every `/v1` request answered by the test. The account (`auth`), the
// sign-in door and the telemetry are stand-ins: events gather in `window.events` and Sentry reports, whole, in
// `window.issues`. The products' sections are one block as tall as theirs, so the page scrolls as production's does.
// `WM_SETTINGS_SHOTS` names a folder for screenshots of the confirms at 1440, 390 and 320, of the toast at 1440, light and
// dark, and of a session's row the server would not revoke.
const root = fileURLToPath(new URL('../../../', import.meta.url));
const repo = fileURLToPath(new URL('../../../../', import.meta.url));
const shellProducts = fileURLToPath(new URL('../../../src/shell/products.js', import.meta.url));
const shots = process.env.WM_SETTINGS_SHOTS ?? null;
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import EntitlementsProvider from '/src/shell/billing/EntitlementsProvider.jsx';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { SettingsPage } from '/src/shell/settings/SettingsPage.jsx';
import '/src/styles/global.css';
window.mount = () => createRoot(document.getElementById('root')).render(React.createElement(EntitlementsProvider, null,
  React.createElement(Shell, { location: { pathname: '/app/settings', hash: '', search: '' }, neutral: { Component: SettingsPage, props: { inShell: true } } })));
window.entryReady = true;
`;
const auth = `
const auth = {
  status: 'signed-in', user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, roomChanging: false,
  refresh: async () => {}, closeAccount: async () => {},
  signOut: async () => { (window.signOuts ??= []).push('this device'); return window.signOutAnswer; },
};
export function useAuth() { return auth; }
export default function AuthProvider({ children }) { return children; }
`;
const telemetry = `
export const SESSION_KEY_STORAGE = 'windmill:beacon:key';
export const DEV_OPT_IN_STORAGE = 'windmill:beacon:dev';
export function track(name, props) { (window.events ??= []).push({ name, props }); }
export function reportError(error) { (window.reportedErrors ??= []).push(String(error)); }
export function routeFamily({ pathname }) { return pathname; }
`;
const products = `
import React from 'react';
const ProductSections = () => React.createElement('section', { style: { height: 900 } });
export const PRODUCTS = [{ id: 'stand-in', label: 'Stand-in', settingsSections: { main: [ProductSections] } }];
export function joinLabels(labels) { return labels.join(' and '); }
export function activeProduct() { return PRODUCTS[0]; }
export function homeHash() { return '#/'; }
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-settings-page-test`, logLevel: 'silent',
    define: { 'import.meta.env.VITE_API_BASE_URL': JSON.stringify('') },
    plugins: [{ name: 'settings-page-test', enforce: 'pre',
      resolveId(id, importer) {
        if (id === '/settings-page-entry.js') return '\0settings-page-entry';
        if (id.endsWith('/auth/AuthProvider.jsx')) return '\0settings-page-auth';
        if (id.endsWith('/auth/SignInDoor.jsx')) return '\0settings-page-door';
        if (importer && resolve(dirname(importer), id) === shellProducts) return '\0settings-page-products';
        if (id.endsWith('/telemetry/beacon.js')) return '\0settings-page-events';
        if (id.endsWith('/telemetry/sentry.js')) return '\0settings-page-issues';
      },
      load(id) {
        if (id === '\0settings-page-entry') return entry;
        if (id === '\0settings-page-auth') return auth;
        if (id === '\0settings-page-door') {
          return 'export const useSignInDoor = () => () => (window.doors ??= []).push("door"); export const useSignInDoorHost = () => () => {};';
        }
        if (id === '\0settings-page-products') return products;
        if (id === '\0settings-page-events') return telemetry;
        if (id === '\0settings-page-issues') {
          return 'export function captureError(kind, message, stack, route, tags = {}) { (window.issues ??= []).push({ kind, message, stack, route, tags }); }';
        }
      },
      configureServer(vite) {
        vite.middlewares.use('/app/settings', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><title>Settings test</title><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/settings-page-entry.js"></script>');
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

const MINUTE = 60_000;
const FREE = { windmillOne: false, environment: 'production', allowlisted: false, plan: null, accessUntil: null, governing: null,
  others: [], manage: null, purchasable: [], offer: null };

// The account's server: two connected tools, two keys and three sessions, this one first. `fails` names the writes it
// answers 500 to and `refuses` those it answers 400; `lapsed` writes answer 401. `methods` is what `/v1/me` says of how the
// account signs in. Each write it takes is in `writes`.
function account({ fails = [], refuses = [], lapsed = [], methods = [{ kind: 'email', email: 'sam@example.com' }] } = {}) {
  const now = Date.now();
  const state = {
    writes: [],
    grants: [
      { clientId: 'client-cursor', name: 'Cursor', scope: '', grantedMs: now - 3 * MINUTE, lastUsedMs: now - 9 * MINUTE },
      { clientId: 'client-claude', name: 'Claude', scope: 'roadmap:read roadmap:write gym:read', grantedMs: now - 3 * MINUTE, lastUsedMs: now - 9 * MINUTE },
    ],
    keys: [
      { id: 'key-codex', name: 'Codex on my laptop', createdMs: now - 3 * MINUTE, lastUsedMs: now - 8 * MINUTE },
      { id: 'key-build', name: 'Build server', createdMs: now - 3 * MINUTE, lastUsedMs: null },
    ],
    sessions: [
      { id: 'session-here', userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36', lastSeenMs: now, createdMs: now, current: true },
      { id: 'session-phone', userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1', lastSeenMs: now - 120 * MINUTE, createdMs: now, current: false },
      { id: 'session-desk', userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0', lastSeenMs: now - 3 * 1440 * MINUTE, createdMs: now, current: false },
    ],
  };
  const answer = (route, status, body) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body ?? {}) });
  const write = (route, name, done) => {
    state.writes.push(name);
    if (fails.includes(name)) return answer(route, 500, { error: 'Request failed' });
    if (refuses.includes(name)) return answer(route, 400, { error: 'That name was not accepted' });
    if (lapsed.includes(name)) return answer(route, 401, {});
    return done();
  };
  const handle = (route) => {
    const request = route.request();
    const { pathname } = new URL(request.url());
    const read = `${request.method()} ${pathname}`;
    if (read === 'GET /v1/me') return answer(route, 200, { user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, signInMethods: methods, syncReplica: null });
    if (read === 'GET /v1/subscription') return answer(route, 200, FREE);
    if (read === 'GET /v1/ai/allowance') return answer(route, 503, { code: 'ai_allowance_disabled' });
    if (read === 'GET /v1/oauth/grants') return answer(route, 200, { grants: state.grants });
    if (read === 'GET /v1/mcp-keys') return answer(route, 200, { keys: state.keys });
    if (read === 'GET /v1/sessions') return answer(route, 200, { sessions: state.sessions });
    if (read === 'PATCH /v1/me') return write(route, 'profile', () => answer(route, 200, { user: { id: 'account-A', ...request.postDataJSON(), email: 'sam@example.com' } }));
    if (read === 'POST /v1/mcp-keys') return write(route, 'mint', () => answer(route, 201, { id: 'key-new', name: request.postDataJSON().name, token: 'wm_test_token', createdMs: Date.now() }));
    if (request.method() === 'DELETE' && pathname.startsWith('/v1/mcp-keys/')) return write(route, 'revoke', () => route.fulfill({ status: 204 }));
    if (request.method() === 'DELETE' && pathname.startsWith('/v1/oauth/grants/')) return write(route, 'disconnect', () => route.fulfill({ status: 204 }));
    if (request.method() === 'DELETE' && pathname.startsWith('/v1/sessions/')) return write(route, 'session', () => route.fulfill({ status: 204 }));
    if (read === 'DELETE /v1/sessions') return write(route, 'everywhere', () => route.fulfill({ status: 204 }));
    return answer(route, 404, { error: `the test serves no ${read}` });
  };
  return { state, handle };
}

// The page at `width`×`height` in the system's `colorScheme`, signed in over `server`, drawn to its sessions. `signOutAnswer`
// is what this device's sign-out resolves to.
async function settings(t, server, { width = 1440, height = 900, colorScheme = 'light', signOutAnswer = true } = {}) {
  await ready;
  const context = await browser.newContext({ viewport: { width, height }, colorScheme, reducedMotion: 'reduce' });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  await page.route('**/v1/**', server.handle);
  await page.goto(`${origin}/app/settings`);
  await page.waitForFunction(() => window.entryReady === true);
  await page.evaluate((answer) => { window.signOutAnswer = answer; window.mount(); }, signOutAnswer);
  await page.getByText('Firefox on Windows', { exact: true }).waitFor();
  // Plan tells what it read as it settles; the writes a test makes are told after.
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'plan_viewed'));
  await page.evaluate(() => { window.events = []; });
  return page;
}

const events = (page) => page.evaluate(() => window.events ?? []);
const rowOf = (page, name) => page.getByText(name, { exact: true }).locator('xpath=ancestor::div[contains(@style, "border-bottom")][1]');

// Where a toast stands in the viewport once it has arrived: its box, the viewport's, and its ground beside the settings
// card's.
async function toastPlace(page, words) {
  const toast = page.getByText(words, { exact: true }).locator('xpath=ancestor::div[contains(@style, "border-left")][1]');
  await toast.waitFor();
  return toast.evaluate(async (card) => {
    await Promise.all(card.getAnimations().map((animation) => animation.finished));
    const box = card.getBoundingClientRect();
    const settingsCard = document.querySelector('.wm-account-back').parentElement.parentElement;
    return { top: Math.round(box.top), bottom: Math.round(box.bottom), centre: Math.round(box.left + box.width / 2),
      viewport: { width: innerWidth, height: innerHeight },
      ground: { toast: getComputedStyle(card).backgroundColor, card: getComputedStyle(settingsCard).backgroundColor } };
  });
}

// A toast stands in view, centred, 24px above the screen's bottom, wherever the page is scrolled, on the page's own card ground.
function assertDocked(place) {
  assert.deepEqual({ inView: place.top >= 0 && place.bottom <= place.viewport.height, bottom: place.bottom, centre: place.centre, ground: place.ground.toast },
    { inView: true, bottom: place.viewport.height - 24, centre: place.viewport.width / 2, ground: place.ground.card });
}

for (const colorScheme of ['light', 'dark']) {
  test(`${colorScheme}: a revoked key's toast stands in view at the foot of the screen, though the page is scrolled to its section`, async (t) => {
    const server = account();
    const page = await settings(t, server, { colorScheme });
    const row = rowOf(page, 'Codex on my laptop');
    await row.scrollIntoViewIfNeeded();
    await row.getByRole('button', { name: 'Revoke' }).click();
    await row.getByRole('button', { name: 'Revoke' }).click();
    const place = await toastPlace(page, '"Codex on my laptop" revoked.');
    if (shots) {
      mkdirSync(shots, { recursive: true });
      await page.screenshot({ path: `${shots}/toast-after-revoke-1440-${colorScheme}.png` });
    }
    assertDocked(place);
    assert.equal(await page.evaluate(() => document.querySelector('.wm-room').scrollTop > 400), true, 'the page stands scrolled');
    assert.deepEqual(server.state.writes, ['revoke']);
  });
}

test('a disconnected tool\'s toast stands in view at the foot of the screen too', async (t) => {
  const page = await settings(t, account());
  const row = rowOf(page, 'Cursor');
  await row.scrollIntoViewIfNeeded();
  await row.getByRole('button', { name: 'Disconnect' }).click();
  await row.getByRole('button', { name: 'Disconnect' }).click();
  assertDocked(await toastPlace(page, 'Cursor disconnected.'));
});

// Each line of the element's text, as the browser laid it out.
const linesOf = (locator) => locator.evaluate((element) => {
  const range = document.createRange();
  range.selectNodeContents(element);
  return new Set([...range.getClientRects()].map((line) => Math.round(line.top))).size;
});

async function confirming(t, width, { name, act }) {
  const page = await settings(t, account(), { width, height: 844 });
  const row = rowOf(page, name);
  await row.scrollIntoViewIfNeeded();
  await row.getByRole('button', { name: act }).click();
  await row.getByRole('button', { name: 'Cancel' }).waitFor();
  await row.scrollIntoViewIfNeeded();
  const title = page.getByText(name, { exact: true });
  const shown = await title.evaluate((element) => ({ width: Math.round(element.getBoundingClientRect().width), whole: element.scrollWidth <= element.clientWidth }));
  const details = await Promise.all((await row.locator('div[style*="text-tertiary"]').all()).map(linesOf));
  return { page, row, shown, lines: await linesOf(title), details };
}

for (const width of [1440, 390, 320]) {
  test(`${width}px: asking to revoke a key keeps its name whole on one line and its details readable`, async (t) => {
    const { page, row, shown, lines, details } = await confirming(t, width, { name: 'Codex on my laptop', act: 'Revoke' });
    if (shots) await row.screenshot({ path: `${shots}/apikey-revoke-confirm-${width}.png` });
    assert.deepEqual({ whole: shown.whole, visible: shown.width > 100, lines, details: details.map((count) => count <= (width === 320 ? 2 : 1)) },
      { whole: true, visible: true, lines: 1, details: [true] });
    await row.getByRole('button', { name: 'Cancel' }).click();
    assert.equal(await page.getByText('This key will stop working now.').count(), 0);
  });

  test(`${width}px: asking to disconnect a tool keeps its name whole on one line and its details readable`, async (t) => {
    const { row, shown, lines, details } = await confirming(t, width, { name: 'Cursor', act: 'Disconnect' });
    if (shots) await row.screenshot({ path: `${shots}/tool-disconnect-confirm-${width}.png` });
    assert.deepEqual({ whole: shown.whole, visible: shown.width > 40, lines, details: details.map((count) => count <= (width === 320 ? 2 : 1)) },
      { whole: true, visible: true, lines: 1, details: [true, true] });
  });
}

// What Profile says under How you sign in.
async function signInLines(page) {
  const block = page.getByText('How you sign in', { exact: true }).locator('xpath=..');
  await block.getByText('Magic link to sam@example.com', { exact: true }).waitFor();
  return (await block.innerText()).split('\n').filter(Boolean);
}

test('Profile says how the account signs in as the server reports it: its email link alone, with nothing promised', async (t) => {
  const page = await settings(t, account());
  assert.deepEqual(await signInLines(page), ['HOW YOU SIGN IN', 'Magic link to sam@example.com']);
});

test('Profile lists every door the server reports the account holds: Google, and Apple by its relay or its address', async (t) => {
  const relayed = await settings(t, account({ methods: [{ kind: 'email', email: 'sam@example.com' },
    { kind: 'apple', email: 'x7@privaterelay.appleid.com', relay: true }, { kind: 'google', email: 'sam.tester@mail.example' }] }));
  await relayed.getByText('Google · sam.tester@mail.example', { exact: true }).waitFor();
  assert.deepEqual(await signInLines(relayed),
    ['HOW YOU SIGN IN', 'Magic link to sam@example.com', 'Apple · Hide My Email', 'Google · sam.tester@mail.example']);

  const addressed = await settings(t, account({ methods: [{ kind: 'email', email: 'sam@example.com' },
    { kind: 'apple', email: 'sam@icloud.example', relay: false }, { kind: 'passkey', email: '' }] }));
  await addressed.getByText('Apple · sam@icloud.example', { exact: true }).waitFor();
  assert.deepEqual(await signInLines(addressed), ['HOW YOU SIGN IN', 'Magic link to sam@example.com', 'Apple · sam@icloud.example']);
});

test('saving the name tells profile_save as saved, refused or failed, and nothing of the name', async (t) => {
  for (const [server, outcome, line] of [
    [account(), 'saved', 'Saved.'],
    [account({ refuses: ['profile'] }), 'refused', 'That name was not accepted.'],
    [account({ fails: ['profile'] }), 'failed', 'Couldn\'t save just now — try again.'],
  ]) {
    const page = await settings(t, server);
    await page.getByPlaceholder('Your name').fill('Sam Gold');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByText(line, { exact: true }).waitFor();
    assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['profile'], events: [{ name: 'profile_save', props: { outcome } }] });
  }
});

test('a key generated in Settings tells api_key_mint from settings, and a revoke tells api_key_revoke, neither naming the key', async (t) => {
  const server = account();
  const page = await settings(t, server);
  await page.getByRole('button', { name: '+ Create a key' }).click();
  await page.getByLabel('Name this key').fill('Laptop');
  await page.getByRole('button', { name: 'Generate key' }).click();
  await page.getByText('Authorization: Bearer wm_test_token', { exact: true }).waitFor();
  const row = rowOf(page, 'Build server');
  await row.getByRole('button', { name: 'Revoke' }).click();
  await row.getByRole('button', { name: 'Revoke' }).click();
  await page.getByText('"Build server" revoked.', { exact: true }).waitFor();
  assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['mint', 'revoke'], events: [
    { name: 'api_key_mint', props: { outcome: 'minted', door: 'settings' } },
    { name: 'api_key_revoke', props: { outcome: 'revoked' } },
  ] });
});

test('a mint or a revoke the server fails tells its failure', async (t) => {
  const server = account({ fails: ['mint', 'revoke'] });
  const page = await settings(t, server);
  await page.getByRole('button', { name: '+ Create a key' }).click();
  await page.getByRole('button', { name: 'Generate key' }).click();
  await page.getByText('Couldn\'t generate a key just now — try again.', { exact: true }).waitFor();
  const row = rowOf(page, 'Codex on my laptop');
  await row.getByRole('button', { name: 'Revoke' }).click();
  await row.getByRole('button', { name: 'Revoke' }).click();
  await page.getByText('Couldn\'t revoke "Codex on my laptop" just now.', { exact: true }).waitFor();
  assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['mint', 'revoke'], events: [
    { name: 'api_key_mint', props: { outcome: 'failed', door: 'settings' } },
    { name: 'api_key_revoke', props: { outcome: 'failed' } },
  ] });
});

test('a mint whose session has lapsed tells api_key_mint as lapsed, and reports nothing, before Settings reloads', async (t) => {
  const server = account({ lapsed: ['mint'] });
  const page = await settings(t, server);
  await page.getByRole('button', { name: '+ Create a key' }).click();
  await page.evaluate(() => addEventListener('pagehide', () => sessionStorage.setItem('told', JSON.stringify({ events: window.events ?? [], issues: window.issues ?? [] }))));
  const reloaded = page.waitForEvent('load');
  await page.getByRole('button', { name: 'Generate key' }).click();
  await reloaded;
  assert.deepEqual({ writes: server.state.writes, told: await page.evaluate(() => JSON.parse(sessionStorage.getItem('told'))) },
    { writes: ['mint'], told: { events: [{ name: 'api_key_mint', props: { outcome: 'lapsed', door: 'settings' } }], issues: [] } });
});

test('disconnecting a tool tells connected_tool_disconnect as disconnected or failed, never which tool', async (t) => {
  const page = await settings(t, account());
  for (const name of ['Cursor', 'Claude']) {
    const row = rowOf(page, name);
    await row.getByRole('button', { name: 'Disconnect' }).click();
    await row.getByRole('button', { name: 'Disconnect' }).click();
    await page.getByText(`${name} disconnected.`, { exact: true }).waitFor();
  }
  const failing = account({ fails: ['disconnect'] });
  const second = await settings(t, failing);
  const row = rowOf(second, 'Claude');
  await row.getByRole('button', { name: 'Disconnect' }).click();
  await row.getByRole('button', { name: 'Disconnect' }).click();
  await second.getByText('Couldn\'t disconnect Claude just now.', { exact: true }).waitFor();
  assert.deepEqual({ first: await events(page), second: await events(second) }, {
    first: [{ name: 'connected_tool_disconnect', props: { outcome: 'disconnected' } }, { name: 'connected_tool_disconnect', props: { outcome: 'disconnected' } }],
    second: [{ name: 'connected_tool_disconnect', props: { outcome: 'failed' } }],
  });
});

test('ending sessions tells session_revoke for another device and this one, and sign_out_everywhere, each by its outcome', async (t) => {
  const server = account({ fails: ['everywhere'] });
  const page = await settings(t, server, { signOutAnswer: false });
  await page.getByRole('button', { name: 'Revoke Safari on iOS' }).click();
  await page.getByText('Safari on iOS', { exact: true }).waitFor({ state: 'detached' });
  await page.getByRole('button', { name: 'Sign out everywhere' }).click();
  await page.waitForFunction(() => (window.events ?? []).length === 2);
  await page.getByRole('button', { name: 'Revoke Chrome on macOS' }).click();
  await page.waitForFunction(() => (window.events ?? []).length === 3);
  assert.deepEqual({ writes: server.state.writes, signOuts: await page.evaluate(() => window.signOuts), events: await events(page) }, {
    writes: ['session', 'everywhere'], signOuts: ['this device'], events: [
      { name: 'session_revoke', props: { session: 'other', outcome: 'revoked' } },
      { name: 'sign_out_everywhere', props: { outcome: 'failed' } },
      { name: 'session_revoke', props: { session: 'this_device', outcome: 'kept' } },
    ] });

  const failing = account({ fails: ['session'] });
  const second = await settings(t, failing, { signOutAnswer: true });
  await second.getByRole('button', { name: 'Revoke Firefox on Windows' }).click();
  await second.waitForFunction(() => (window.events ?? []).length === 1);
  await second.getByRole('button', { name: 'Sign out everywhere' }).click();
  await second.getByRole('button', { name: 'Sign out everywhere' }).waitFor({ state: 'detached' });
  await second.getByRole('button', { name: 'Revoke Chrome on macOS' }).click();
  await second.waitForFunction(() => (window.events ?? []).length === 3);
  assert.deepEqual({ writes: failing.state.writes, events: await events(second) }, {
    writes: ['session', 'everywhere'], events: [
      { name: 'session_revoke', props: { session: 'other', outcome: 'failed' } },
      { name: 'sign_out_everywhere', props: { outcome: 'signed_out' } },
      { name: 'session_revoke', props: { session: 'this_device', outcome: 'signed_out' } },
    ] });
});

test('a session the server would not revoke keeps its row and says so on it, until a try that lands takes it', async (t) => {
  const fails = ['session'];
  const server = account({ fails });
  const page = await settings(t, server);
  const row = rowOf(page, 'Firefox on Windows');
  await page.getByRole('button', { name: 'Revoke Firefox on Windows' }).click();
  await row.getByText('Couldn\'t sign this device out just now.', { exact: true }).waitFor();
  if (shots) {
    mkdirSync(shots, { recursive: true });
    await row.screenshot({ path: `${shots}/session-revoke-failed-1440.png` });
  }
  assert.deepEqual((await row.innerText()).split('\n'), ['Firefox on Windows', '3d ago', 'Couldn\'t sign this device out just now.', '×']);
  fails.pop();
  await page.getByRole('button', { name: 'Revoke Firefox on Windows' }).click();
  await page.getByText('Firefox on Windows', { exact: true }).waitFor({ state: 'detached' });
  assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['session', 'session'], events: [
    { name: 'session_revoke', props: { session: 'other', outcome: 'failed' } },
    { name: 'session_revoke', props: { session: 'other', outcome: 'revoked' } },
  ] });
});

// Each account write the page makes, once, as a person would; `told` is how many events the page has told once it is done.
async function writeEach(page) {
  await page.getByPlaceholder('Your name').fill('Sam Gold');
  await page.getByRole('button', { name: 'Save' }).click();
  await page.waitForFunction(() => (window.events ?? []).length === 1);
  await page.getByRole('button', { name: '+ Create a key' }).click();
  await page.getByLabel('Name this key').fill('Laptop');
  await page.getByRole('button', { name: 'Generate key' }).click();
  await page.waitForFunction(() => (window.events ?? []).length === 2);
  for (const [name, act, told] of [['Codex on my laptop', 'Revoke', 3], ['Claude', 'Disconnect', 4]]) {
    const row = rowOf(page, name);
    await row.getByRole('button', { name: act }).click();
    await row.getByRole('button', { name: act }).click();
    await page.waitForFunction((count) => (window.events ?? []).length === count, told);
  }
  await page.getByRole('button', { name: 'Revoke Safari on iOS' }).click();
  await page.waitForFunction(() => (window.events ?? []).length === 5);
  await page.getByRole('button', { name: 'Sign out everywhere' }).click();
  await page.waitForFunction(() => (window.events ?? []).length === 6);
}

test('each write the server fails reports once to Sentry, under its own static operation and with nothing a person wrote', async (t) => {
  const server = account({ fails: ['profile', 'mint', 'revoke', 'disconnect', 'session', 'everywhere'] });
  const page = await settings(t, server);
  await writeEach(page);
  const report = (operation) => ({ kind: 'account', message: operation, stack: '', route: '/app/settings', tags: { status: '500' } });
  assert.deepEqual({ writes: server.state.writes, issues: await page.evaluate(() => window.issues ?? []) }, {
    writes: ['profile', 'mint', 'revoke', 'disconnect', 'session', 'everywhere'],
    issues: ['account-profile-save', 'account-key-mint', 'account-key-revoke', 'account-tool-disconnect', 'account-session-revoke',
      'account-sign-out-everywhere'].map(report),
  });
});

// A key minted on a lapsed session reloads Settings, so the lapsed mint's own test holds that it reports nothing.
test('a refusal the person can act on reports nothing to Sentry: a name not taken, a session that has lapsed', async (t) => {
  const server = account({ refuses: ['profile'], lapsed: ['revoke', 'disconnect', 'session', 'everywhere'] });
  const page = await settings(t, server);
  await writeEach(page);
  assert.deepEqual({ outcomes: (await events(page)).map((event) => event.props.outcome), issues: await page.evaluate(() => window.issues ?? []) },
    { outcomes: ['refused', 'minted', 'failed', 'failed', 'failed', 'failed'], issues: [] });
});

test('one toast at a time: a disconnect inside a revoke\'s hold replaces its toast and stands its own whole hold', async (t) => {
  const page = await settings(t, account());
  await page.evaluate(() => {
    const shown = () => [...document.body.querySelectorAll(':scope > div:not(#root)')].map((dock) => dock.innerText);
    window.docks = [];
    window.shownToasts = shown;
    new MutationObserver(() => window.docks.push({ at: performance.now(), shown: shown() }))
      .observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  for (const [name, act, said] of [['Codex on my laptop', 'Revoke', '"Codex on my laptop" revoked.'], ['Cursor', 'Disconnect', 'Cursor disconnected.']]) {
    const row = rowOf(page, name);
    await row.getByRole('button', { name: act }).click();
    await row.getByRole('button', { name: act }).click();
    await page.getByText(said, { exact: true }).waitFor();
  }
  const together = await page.evaluate(() => window.shownToasts());
  await page.waitForFunction(() => window.shownToasts().length === 0, null, { timeout: 10000 });
  const docks = await page.evaluate(() => window.docks);
  const first = (words) => docks.find((dock) => dock.shown.includes(words)).at;
  const gone = docks.findLast((dock) => dock.shown.length > 0);
  const left = docks.find((dock) => dock.at > gone.at && dock.shown.length === 0).at;
  assert.deepEqual({ together, newerAfterOlder: first('Cursor disconnected.') > first('"Codex on my laptop" revoked.'),
    newerHeldWhole: left - first('Cursor disconnected.') >= 2500 },
  { together: ['Cursor disconnected.'], newerAfterOlder: true, newerHeldWhole: true });
});
