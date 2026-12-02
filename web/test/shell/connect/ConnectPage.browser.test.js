import assert from 'node:assert/strict';
import { dirname, resolve } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

// The connect page in Chromium, inside the real Shell at its own address: the clients and their steps, what Copy puts on the
// clipboard, the install links, the key for a client without sign-in, and what each step tells and reports. The account
// (`auth`, which `window.setAuth` changes as a sign-in would), the sign-in door and the telemetry are stand-ins: events
// gather in `window.events` and Sentry reports, whole, in `window.issues`. The test answers the `/v1` reads and the one
// write the page makes.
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
const auth = `
import { useSyncExternalStore } from 'react';
const listeners = new Set();
window.setAuth = (next) => { window.auth = { ...next, signOut: async () => false }; listeners.forEach((listener) => listener()); };
const subscribe = (listener) => { listeners.add(listener); return () => listeners.delete(listener); };
export function useAuth() { return useSyncExternalStore(subscribe, () => window.auth); }
export default function AuthProvider({ children }) { return children; }
`;
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { ConnectPage } from '/src/shell/connect/ConnectPage.jsx';
import '/src/styles/global.css';
window.mount = () => createRoot(document.getElementById('root')).render(
  React.createElement(Shell, { location: { pathname: '/app/connect', hash: '', search: '' }, neutral: { Component: ConnectPage } }));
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
        if (id === '\0connect-page-auth') return auth;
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

const MINUTE = 60_000;
const SIGNED_IN = { status: 'signed-in', user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, roomChanging: false };
const SIGNED_OUT = { status: 'ghost', user: null, roomChanging: false };

// The page at `width`, signed in or not, opened at `hash`. The account's server holds two connected tools, Claude used two
// hours ago and Cursor three days ago, and answers the key mint with `status`; `refuses` makes the clipboard refuse. Each
// mint's name is in `mints`.
async function connect(t, { signedIn = true, status = 201, width = 1440, hash = '', refuses = false } = {}) {
  await ready;
  const context = await browser.newContext({ viewport: { width, height: 900 }, reducedMotion: 'reduce' });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  if (refuses) {
    await context.addInitScript(() => {
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: () => Promise.reject(new DOMException('Denied', 'NotAllowedError')) } });
      document.execCommand = () => false;
    });
  } else {
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin });
  }
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  const mints = [];
  const now = Date.now();
  await page.route('**/v1/**', (route) => {
    const request = route.request();
    const read = `${request.method()} ${new URL(request.url()).pathname}`;
    if (read === 'GET /v1/oauth/grants') {
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ grants: [
        { clientId: 'client-claude', name: 'Claude', scope: '', grantedMs: now - 3 * MINUTE, lastUsedMs: now - 120 * MINUTE },
        { clientId: 'client-cursor', name: 'Cursor', scope: 'roadmap:read', grantedMs: now - 3 * MINUTE, lastUsedMs: now - 3 * 1440 * MINUTE },
      ] }) });
    }
    if (read !== 'POST /v1/mcp-keys') return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
    mints.push(request.postDataJSON().name ?? null);
    return route.fulfill({ status, contentType: 'application/json',
      body: JSON.stringify(status === 201 ? { id: 'key-new', name: 'Laptop', token: 'wm_test_token', createdMs: Date.now() } : { error: 'Request failed' }) });
  });
  await page.goto(`${origin}/app/connect${hash}`);
  await page.waitForFunction(() => window.entryReady === true);
  await page.evaluate((account) => { window.setAuth(account); window.mount(); }, signedIn ? SIGNED_IN : SIGNED_OUT);
  await page.getByRole('heading', { name: 'Connect AI tools', level: 1 }).waitFor();
  if (signedIn) await page.getByText('Connected · used 2h ago').waitFor();
  return { page, mints };
}

const events = (page) => page.evaluate(() => window.events ?? []);
const issues = (page) => page.evaluate(() => window.issues ?? []);
const rowOf = (page, name) => page.locator('.wm-cn-client').filter({ has: page.locator('.wm-cn-name', { hasText: new RegExp(`^${name}$`) }) });
const clipboard = (page) => page.evaluate(() => navigator.clipboard.readText());
const lines = (text) => text.split('\n').filter(Boolean).join('\n');
const openKeys = (page) => page.getByRole('button', { name: /For clients without sign-in/ }).click();

test('the page reads as the boards draw it: the honest line, seven clients with what the account knows of each and one action each, then keys, trouble, prompts and the way to Settings', async (t) => {
  const { page } = await connect(t);
  assert.equal(await page.locator('.wm-cn-head p').innerText(),
    'Use Windmill from the AI tools you already use. They can read and change your roadmaps and training log, and you approve the changes in the tool.');
  assert.deepEqual((await page.locator('.wm-cn-client .wm-cn-row').allInnerTexts()).map(lines), [
    'Claude\nConnected · used 2h ago\nCopy URL', 'ChatGPT\nChat app · paste the URL\nCopy URL', 'Cursor\nConnected · used 3d ago\nInstall',
    'VS Code\nEditor · one click\nInstall', 'Claude Code\nTerminal · one command\nCopy command', 'Codex\nTerminal · one command\nCopy command',
    'Other\nAny MCP client with sign-in\nCopy URL',
  ]);
  assert.deepEqual((await page.locator('.wm-cn-disclosure > .wm-cn-row').allInnerTexts()).map(lines),
    ['For clients without sign-in\nUse an API key instead.\nShow', 'Trouble connecting\nShow']);
  assert.deepEqual(await page.locator('.wm-copy-card > p').allInnerTexts(),
    ['What should I work on next on my roadmap?', 'Log today: squats, 3 sets of 5 at 80 kg.', 'Plan four weeks of training around my goals.']);
  assert.deepEqual({ line: await page.locator('.wm-cn-cross').innerText(), href: await page.locator('.wm-cn-cross a').getAttribute('href') },
    { line: 'Connected tools and keys live in Settings › AI & connections', href: '/app/settings#ai' });
  assert.equal(await page.getByRole('note').count(), 0, 'signed in, nothing asks to sign in');
  assert.deepEqual(await events(page), []);
});

test('a row opens its steps in place and keeps the client in the address; closing it takes it out, and an address that names a client opens it', async (t) => {
  const { page } = await connect(t);
  const claude = page.getByRole('button', { name: 'Claude', exact: true });
  await rowOf(page, 'Claude').locator('.wm-cn-name').click({ force: true }); // the row's disclosure lies over its name
  assert.equal(await claude.getAttribute('aria-expanded'), 'true');
  assert.equal(new URL(page.url()).hash, '#claude');
  assert.deepEqual((await rowOf(page, 'Claude').locator('.wm-cn-steps > li').allInnerTexts()).map(lines), [
    'Open Customize › Connectors.\nIn Claude on the web or in the desktop app.',
    'Choose + Add › Add custom connector.\nFree plans allow one custom connector.',
    'Name it Windmill, paste the URL and choose Continue twice.',
    'Choose Sign in now and Register automatically, then Add.\nAllow in the browser. In a chat, turn Windmill on under + › Connectors.',
  ]);
  assert.equal(lines(await rowOf(page, 'Claude').locator('.wm-code').innerText()), 'Server URL\nCopy URL\nhttps://windmill.works/mcp');
  assert.equal(await rowOf(page, 'Claude').getByRole('link', { name: 'Claude setup guide' }).getAttribute('href'),
    'https://support.claude.com/en/articles/11175166-getting-started-with-custom-connectors-using-remote-mcp');

  await page.getByRole('button', { name: 'Other', exact: true }).click();
  assert.equal(new URL(page.url()).hash, '#other');
  assert.deepEqual((await rowOf(page, 'Other').locator('.wm-cn-body > *').allInnerTexts()).map(lines), [
    'Server URL\nCopy URL\nhttps://windmill.works/mcp', 'Streamable HTTP with OAuth 2.1 sign-in. A GET returns 405.',
    'mcpServers JSON\nCopy\n{ "mcpServers": { "windmill": { "url": "https://windmill.works/mcp" } } }',
  ]);
  await claude.click();
  assert.deepEqual({ claude: await claude.getAttribute('aria-expanded'), hash: new URL(page.url()).hash }, { claude: 'false', hash: '#other' });
  await page.getByRole('button', { name: 'Other', exact: true }).click();
  assert.equal(new URL(page.url()).hash, '');
  assert.deepEqual(await events(page), [
    { name: 'connect_client_opened', props: { client: 'claude' } }, { name: 'connect_client_opened', props: { client: 'other' } },
  ]);

  const landed = await connect(t, { hash: '#codex' });
  assert.equal(await landed.page.getByRole('button', { name: 'Codex', exact: true }).getAttribute('aria-expanded'), 'true');
  assert.deepEqual((await rowOf(landed.page, 'Codex').locator('.wm-cn-body > *').allInnerTexts()).map(lines), [
    'Terminal\nCopy\n❯\ncodex mcp add windmill --url https://windmill.works/mcp', 'Then run codex mcp login windmill and Allow in the browser.',
    'Or add it by hand', '~/.codex/config.toml\nCopy\n[mcp_servers.windmill]\nurl = "https://windmill.works/mcp"',
    'The ChatGPT desktop app, the Codex CLI and the IDE extension share this file.', 'Codex setup guide',
  ]);
  assert.deepEqual(await events(landed.page), [], 'an address that opens a client tells nothing');
});

test('Copy puts exactly the address, the command, the configuration or the prompt on the clipboard, signed out too, and tells what it copied', async (t) => {
  const { page } = await connect(t, { signedIn: false });
  await rowOf(page, 'Claude Code').getByRole('button', { name: 'Copy command' }).click();
  assert.equal(await clipboard(page), 'claude mcp add --transport http windmill https://windmill.works/mcp');
  await rowOf(page, 'ChatGPT').getByRole('button', { name: 'Copy URL' }).click();
  assert.equal(await clipboard(page), 'https://windmill.works/mcp');
  await page.getByRole('button', { name: 'Cursor', exact: true }).click();
  await rowOf(page, 'Cursor').locator('.wm-code').getByRole('button', { name: 'Copy' }).click();
  assert.equal(await clipboard(page), '{ "mcpServers": { "windmill": { "url": "https://windmill.works/mcp" } } }');
  await page.locator('.wm-copy-card').nth(1).getByRole('button', { name: 'Copy' }).click();
  assert.equal(await clipboard(page), 'Log today: squats, 3 sets of 5 at 80 kg.');
  assert.equal(await page.locator('.wm-copy-card').nth(1).getByRole('button').innerText(), 'Copied');
  assert.deepEqual({ events: await events(page), doors: await page.evaluate(() => window.doors ?? []) }, { events: [
    { name: 'connect_copied', props: { client: 'claude-code', what: 'command' } },
    { name: 'connect_copied', props: { client: 'chatgpt', what: 'url' } },
    { name: 'connect_client_opened', props: { client: 'cursor' } },
    { name: 'connect_copied', props: { client: 'cursor', what: 'config' } },
    { name: 'connect_copied', props: { what: 'prompt' } },
  ], doors: [] });
});

test('a clipboard that refuses opens the row\'s steps, leaves a block or a prompt selected and says so, and tells and reports nothing', async (t) => {
  const { page } = await connect(t, { refuses: true });
  await rowOf(page, 'Codex').getByRole('button', { name: 'Copy command' }).click();
  assert.equal(await page.getByRole('button', { name: 'Codex', exact: true }).getAttribute('aria-expanded'), 'true');
  await rowOf(page, 'Codex').locator('.wm-code').first().getByRole('button', { name: 'Copy' }).click();
  await rowOf(page, 'Codex').getByRole('alert').waitFor();
  assert.deepEqual({ alert: await rowOf(page, 'Codex').getByRole('alert').innerText(), selected: await page.evaluate(() => String(window.getSelection())) },
    { alert: 'Couldn’t copy here. The text is selected, so copy it yourself.', selected: 'codex mcp add windmill --url https://windmill.works/mcp' });
  await page.locator('.wm-copy-card').first().getByRole('button', { name: 'Copy' }).click();
  assert.equal(await page.evaluate(() => String(window.getSelection())), 'What should I work on next on my roadmap?');
  assert.deepEqual({ events: await events(page), issues: await issues(page) },
    { events: [{ name: 'connect_client_opened', props: { client: 'codex' } }], issues: [] });
});

test('Install is a link to the client\'s own install address, carrying the server address alone, in the row and in the steps', async (t) => {
  const { page } = await connect(t);
  const cursor = 'cursor://anysphere.cursor-deeplink/mcp/install?name=windmill&config=eyJ1cmwiOiJodHRwczovL3dpbmRtaWxsLndvcmtzL21jcCJ9';
  const vscode = 'vscode:mcp/install?%7B%22name%22%3A%22windmill%22%2C%22type%22%3A%22http%22%2C%22url%22%3A%22https%3A%2F%2Fwindmill.works%2Fmcp%22%7D';
  await page.getByRole('button', { name: 'VS Code', exact: true }).click();
  await page.getByRole('button', { name: 'Cursor', exact: true }).click();
  assert.deepEqual(await page.locator('.wm-cn-client a[href^="cursor:"], .wm-cn-client a[href^="vscode:"]').evaluateAll((links) => links.map((link) => [link.textContent, link.getAttribute('href')])), [
    ['Install', cursor], ['Install in Cursor', cursor], ['Install', vscode], ['Install in VS Code', vscode],
  ]);
  assert.deepEqual((await rowOf(page, 'VS Code').locator('.wm-cn-body > *').allInnerTexts()).map(lines), [
    'Install in VS Code\nReview it in VS Code and choose Install, then Allow in the browser.', 'Or add it by hand',
    '~/.copilot/mcp-config.json\nCopy\n{ "mcpServers": { "windmill": { "type": "http", "url": "https://windmill.works/mcp", "tools": ["*"] } } }',
    'VS Code setup guide',
  ]);
  // A press of a link the browser cannot open stays on the page; the event is told as it is followed.
  await page.locator('.wm-cn-client a[href^="cursor:"]').first().evaluate((link) => {
    link.addEventListener('click', (event) => event.preventDefault(), { once: true });
    link.click();
  });
  assert.deepEqual((await events(page)).at(-1), { name: 'connect_install_opened', props: { client: 'cursor' } });
});

test('signed out the page says to sign in first, keeps every row\'s steps, and a key asked for opens the door and is created once the person is in', async (t) => {
  const { page, mints } = await connect(t, { signedIn: false });
  assert.equal(lines(await page.getByRole('note').innerText()), 'Sign in first\nYour tool connects to your Windmill account.\nSign in');
  await page.getByRole('note').getByRole('button', { name: 'Sign in' }).click();
  assert.deepEqual((await page.locator('.wm-cn-client .wm-cn-facts').allInnerTexts()), ['Chat app · paste the URL', 'Chat app · paste the URL',
    'Editor · one click', 'Editor · one click', 'Terminal · one command', 'Terminal · one command', 'Any MCP client with sign-in']);
  await openKeys(page);
  assert.equal(await page.locator('.wm-key-create > .wm-key-line').innerText(),
    'A key reaches your roadmaps and training log through MCP, deleting included, until you revoke it. Use one only when your tool can’t sign in.');
  await page.getByLabel('Name it for where you will use it.').fill('Laptop');
  await page.getByRole('button', { name: 'Create key' }).click();
  assert.deepEqual({ doors: await page.evaluate(() => window.doors), mints }, { doors: ['door', 'door'], mints: [] });

  await page.evaluate((account) => window.setAuth(account), SIGNED_IN);
  await page.getByText('Authorization: Bearer wm_test_token', { exact: true }).waitFor();
  assert.deepEqual({ mints, events: await events(page), manage: await page.getByRole('link', { name: 'Manage keys in Settings' }).getAttribute('href') },
    { mints: ['Laptop'], events: [{ name: 'api_key_mint', props: { outcome: 'minted', door: 'connect' } }], manage: '/app/settings#ai' });
});

test('the key form keeps the focus where it was opened, scrolls a failure into view, and Done hands the focus to the name', async (t) => {
  const { page } = await connect(t, { status: 500 });
  await openKeys(page);
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute('aria-expanded')), 'true');
  await page.getByRole('button', { name: 'Create key' }).click();
  const line = page.getByText('Couldn\'t create a key just now — try again.', { exact: true });
  await line.waitFor();
  assert.equal(await line.evaluate((element) => { const box = element.getBoundingClientRect(); return Math.round(box.top) >= 0 && Math.round(box.bottom) <= innerHeight; }), true);
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Create key', 'the focus stays on Create key');

  const minted = await connect(t);
  await openKeys(minted.page);
  await minted.page.getByRole('button', { name: 'Create key' }).click();
  const once = minted.page.getByRole('region', { name: 'Copy your key now. It is shown once.' });
  await once.waitFor();
  assert.equal(await once.evaluate((region) => region === document.activeElement), true, 'the shown key takes the focus');
  await once.getByRole('button', { name: 'Done' }).click();
  assert.equal(await minted.page.getByLabel('Name it for where you will use it.').evaluate((field) => field === document.activeElement), true);
});

test('a key created on the connect page tells api_key_mint from connect, as minted, failed or lapsed, never its name, and reports a 5xx once', async (t) => {
  const outcomes = [];
  for (const status of [201, 500, 401]) {
    const { page, mints } = await connect(t, { status });
    await openKeys(page);
    await page.getByLabel('Name it for where you will use it.').fill('Laptop');
    await page.getByRole('button', { name: 'Create key' }).click();
    await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'api_key_mint'));
    outcomes.push({ mints, events: await events(page), issues: await issues(page), doors: await page.evaluate(() => window.doors ?? []) });
  }
  assert.deepEqual(outcomes, [
    { mints: ['Laptop'], events: [{ name: 'api_key_mint', props: { outcome: 'minted', door: 'connect' } }], issues: [], doors: [] },
    { mints: ['Laptop'], events: [{ name: 'api_key_mint', props: { outcome: 'failed', door: 'connect' } }],
      issues: [{ kind: 'account', message: 'account-key-mint', stack: '', route: '/app/connect', tags: { status: '500' } }], doors: [] },
    { mints: ['Laptop'], events: [{ name: 'api_key_mint', props: { outcome: 'lapsed', door: 'connect' } }], issues: [], doors: ['door'] },
  ]);
});

test('Trouble connecting opens the four real failures, each with its fix', async (t) => {
  const { page } = await connect(t);
  await page.getByRole('button', { name: /Trouble connecting/ }).click();
  assert.deepEqual((await page.locator('.wm-cn-disclosure ul.wm-cn-steps > li').allInnerTexts()).map(lines), [
    'Asked to sign in again?\nYour tool’s sign-in ran out or was revoked. Connect it again and allow.',
    'Use Streamable HTTP.\nWindmill does not serve SSE; a GET returns 405.',
    'Restart the tool after adding Windmill.',
    'On a work network?\nIt may block windmill.works. Ask whoever runs it.',
  ]);
  assert.equal(await page.getByRole('button', { name: /Trouble connecting/ }).innerText().then(lines), 'Trouble connecting\nHide');
});

test('390px: compact rows, a glyph Copy named for what it copies, Install keeping its word, every action 36px, steps indented 16 and the prompts stacked', async (t) => {
  const { page } = await connect(t, { width: 390 });
  const copy = rowOf(page, 'Claude').getByRole('button', { name: 'Copy URL' });
  const install = rowOf(page, 'Cursor').getByRole('link', { name: 'Install' });
  const box = async (locator) => locator.evaluate((element) => { const { width, height } = element.getBoundingClientRect(); return [Math.round(width), Math.round(height)]; });
  assert.deepEqual({ copy: await box(copy), text: await copy.innerText(), install: (await box(install))[1], toggle: await box(page.getByRole('button', { name: 'Claude', exact: true })) },
    { copy: [36, 36], text: '', install: 36, toggle: [32, 32] });
  await page.getByRole('button', { name: 'Cursor', exact: true }).click();
  assert.equal((await box(rowOf(page, 'Cursor').getByRole('link', { name: 'Install in Cursor' })))[1], 36);
  await copy.hover();
  await rowOf(page, 'Claude').getByText('Copy URL', { exact: true }).waitFor();
  await page.getByRole('button', { name: 'Claude', exact: true }).click();
  const indent = await rowOf(page, 'Claude').evaluate((row) => Math.round(row.querySelector('.wm-cn-steps').getBoundingClientRect().left - row.getBoundingClientRect().left));
  const prompts = await page.locator('.wm-copy-card').evaluateAll((cards) => cards.map((card) => Math.round(card.getBoundingClientRect().left)));
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  assert.deepEqual({ indent, stacked: new Set(prompts).size, overflow }, { indent: 16, stacked: 1, overflow: false });
});
