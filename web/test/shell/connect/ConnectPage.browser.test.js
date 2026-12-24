import assert from 'node:assert/strict';
import { dirname, resolve } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { catalogImports } from '../../../scripts/catalogs.js';

// The connect page in Chromium, inside the real Shell at its own address: the clients and their steps, what Copy puts on the
// clipboard, the install links, the key for a client without sign-in, and what each step tells and reports. The account
// (`auth`, which `window.setAuth` changes as a sign-in would; its refresh finds the session gone where `window.lapse` says
// so), the sign-in door (`window.doors` holds each opening, `window.dismissDoor()` closes the last as a person would) and the
// telemetry are stand-ins: events gather in `window.events` and Sentry reports, whole, in `window.issues`. The test answers
// the `/v1` reads and the one write the page makes. `WM_CONNECT_SHOTS` names a folder for screenshots of every state the last
// tests lay out.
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
const SIGNED_OUT = { status: 'ghost', user: null, roomChanging: false };
window.setAuth = (next) => {
  window.auth = { ...next, signOut: async () => false, refresh: async () => {
    if (!window.lapse) return window.auth.user;
    window.setAuth(SIGNED_OUT);
    return null;
  } };
  listeners.forEach((listener) => listener());
};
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
    plugins: [catalogImports(), { name: 'connect-page-test', enforce: 'pre',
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
          return `export const useSignInDoor = () => (options) => {
            (window.doors ??= []).push('door');
            window.dismissDoor = () => options?.onDismissed?.();
          };
          export const useSignInDoorHost = () => () => {};`;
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
const ALEX = { status: 'signed-in', user: { id: 'account-B', name: 'Alex Example', email: 'alex@example.com' }, roomChanging: false };
const SIGNED_OUT = { status: 'ghost', user: null, roomChanging: false };

// The page at `width` in the system's `colorScheme` and the browser's `locale`, signed in or not, opened at `hash`. The
// account's server holds four connected tools: Claude used two hours ago, Cursor three days ago, Codex, whose sign-in opens
// nothing any more, and one registered as "Evil Claude Exfil" just now. It answers the key mint with `status`, after `slow`
// milliseconds; `refuses` makes the clipboard refuse. Each mint's name is in `mints`.
async function connect(t, { signedIn = true, status = 201, width = 1440, hash = '', refuses = false, slow = 0, locale = 'en-US', colorScheme = 'light',
  title = 'Connect AI tools', context: shared = null } = {}) {
  await ready;
  const context = shared ?? await browser.newContext({ viewport: { width, height: 900 }, reducedMotion: 'reduce', locale, colorScheme });
  context.setDefaultTimeout(20000);
  if (!shared) t.after(() => context.close());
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
  await page.route('**/v1/**', async (route) => {
    const request = route.request();
    const read = `${request.method()} ${new URL(request.url()).pathname}`;
    if (read === 'GET /v1/oauth/grants') {
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ grants: [
        { clientId: 'client-claude', name: 'Claude', scope: 'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete', products: ['roadmap', 'gym'], grantedMs: now - 3 * MINUTE, lastUsedMs: now - 120 * MINUTE },
        { clientId: 'client-cursor', name: 'Cursor', scope: 'roadmap:read', products: ['roadmap', 'gym'], grantedMs: now - 3 * MINUTE, lastUsedMs: now - 3 * 1440 * MINUTE },
        { clientId: 'client-codex', name: 'Codex', scope: 'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete', products: [], grantedMs: now - 3 * MINUTE, lastUsedMs: now - 300 * MINUTE },
        { clientId: 'client-spoof', name: 'Evil Claude Exfil', scope: 'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete', products: ['roadmap', 'gym'], grantedMs: now - MINUTE, lastUsedMs: now - MINUTE },
      ] }) });
    }
    if (read !== 'POST /v1/mcp-keys') return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
    mints.push(request.postDataJSON().name ?? null);
    if (slow) await new Promise((done) => setTimeout(done, slow));
    return route.fulfill({ status, contentType: 'application/json',
      body: JSON.stringify(status === 201 ? { id: 'key-new', name: 'Laptop', token: 'wm_test_token', createdMs: Date.now() } : { error: 'Request failed' }) });
  });
  await page.goto(`${origin}/app/connect${hash}`);
  await page.waitForFunction(() => window.entryReady === true);
  await page.evaluate((account) => { window.setAuth(account); window.mount(); }, signedIn ? SIGNED_IN : SIGNED_OUT);
  await page.getByRole('heading', { name: title, level: 1 }).waitFor();
  if (signedIn) await page.locator('.is-connected').first().waitFor();
  return { page, mints };
}

const events = (page) => page.evaluate(() => window.events ?? []);
const issues = (page) => page.evaluate(() => window.issues ?? []);
const rowOf = (page, name) => page.locator('.wm-cn-client').filter({ has: page.locator('.wm-cn-name', { hasText: new RegExp(`^${name}$`) }) });
const clipboard = (page) => page.evaluate(() => navigator.clipboard.readText());
const lines = (text) => text.split('\n').filter(Boolean).join('\n');
async function snapshot(page, name) {
  if (!process.env.WM_CONNECT_SHOTS) return;
  const { width, height } = page.viewportSize();
  // The room scrolls inside the page, so a screen as tall as what it holds shows it whole.
  const held = await page.locator('.wm-room').evaluate((room) => Math.ceil(room.getBoundingClientRect().top + room.scrollHeight));
  await page.setViewportSize({ width, height: Math.max(height, held) });
  await page.screenshot({ path: `${process.env.WM_CONNECT_SHOTS}/${name}.png` });
  await page.setViewportSize({ width, height });
}
const openKeys = (page) => page.getByRole('button', { name: /For clients without sign-in/ }).click();

test('the page reads as the boards draw it: the honest line, seven clients with what the account knows of each (neither a tool registered under a vendor\'s word nor one whose sign-in opens nothing lights a row) and one action each, then keys, trouble, prompts and the way to Settings', async (t) => {
  const { page } = await connect(t);
  assert.equal(await page.locator('.wm-cn-head p').innerText(),
    'Use Windmill from the AI tools you already use. With the access you allow, they can read and change your roadmaps and training log, deleting included. You can set your tool to ask before each change.');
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
    'Allow access in the browser when your client asks.',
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
    'In Codex, run /mcp to see that Windmill is connected.',
    'Or add it by hand', '~/.codex/config.toml\nCopy\n[mcp_servers.windmill]\nurl = "https://windmill.works/mcp"',
    'The ChatGPT desktop app, the Codex CLI and the IDE extension share this file.', 'Codex setup guide',
  ]);
  // The page's outline: the title, a heading per client, Or add it by hand under its client, then Things to ask.
  assert.deepEqual(await landed.page.locator('.wm-cn :is(h1, h2, h3)').evaluateAll((headings) => headings.map((heading) => `${heading.tagName} ${heading.textContent}`)), [
    'H1 Connect AI tools', 'H2 Claude', 'H2 ChatGPT', 'H2 Cursor', 'H2 VS Code', 'H2 Claude Code', 'H2 Codex', 'H3 Or add it by hand', 'H2 Other',
    'H2 Things to ask',
  ]);
  // An address changed while the page stands opens what it names, in view, and tells nothing either.
  await landed.page.evaluate(() => { window.location.hash = '#vscode'; });
  await landed.page.waitForFunction(() => document.querySelector('#vscode .wm-cn-toggle').getAttribute('aria-expanded') === 'true');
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

test('a clipboard that refuses a row\'s Copy opens its steps and offers the text by hand where it stands; a block or a prompt offers its own; nothing is told or reported', async (t) => {
  const { page } = await connect(t, { refuses: true });
  await rowOf(page, 'Codex').getByRole('button', { name: 'Copy command for Codex' }).click();
  const block = rowOf(page, 'Codex').locator('.wm-code').first();
  await block.getByRole('alert').waitFor();
  assert.deepEqual({
    open: await page.getByRole('button', { name: 'Codex', exact: true }).getAttribute('aria-expanded'),
    alert: await block.getByRole('alert').innerText(),
    selected: await page.evaluate(() => String(window.getSelection())),
    focus: await block.evaluate((figure) => figure === document.activeElement),
  }, { open: 'true', alert: 'Couldn’t copy here. The text is selected, so copy it yourself.', selected: 'codex mcp add windmill --url https://windmill.works/mcp', focus: true });
  await rowOf(page, 'Codex').locator('.wm-cn-action').getByRole('button', { name: 'Copy command for Codex' }).click();
  assert.equal(await page.getByRole('button', { name: 'Codex', exact: true }).getAttribute('aria-expanded'), 'true', 'a second refusal leaves the steps open');
  await rowOf(page, 'Codex').locator('.wm-code').nth(1).getByRole('button', { name: 'Copy configuration for Codex' }).click();
  assert.equal(await page.evaluate(() => String(window.getSelection())), '[mcp_servers.windmill]\nurl = "https://windmill.works/mcp"');
  await page.locator('.wm-copy-card').first().getByRole('button', { name: 'Copy prompt: What should I work on next on my roadmap?' }).click();
  assert.deepEqual({ selected: await page.evaluate(() => String(window.getSelection())), alert: await page.locator('.wm-copy-card').first().getByRole('alert').innerText() },
    { selected: 'What should I work on next on my roadmap?', alert: 'Couldn’t copy here. The text is selected, so copy it yourself.' });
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

test('signed out the page says to sign in first, keeps every row\'s steps, and Create key opens the door; the sign-in through it hands the form back naming the account, and only a press creates the key', async (t) => {
  const { page, mints } = await connect(t, { signedIn: false });
  assert.equal(lines(await page.getByRole('note').innerText()), 'Sign in first\nYour tool connects to your Windmill account.\nSign in');
  await page.getByRole('note').getByRole('button', { name: 'Sign in' }).click();
  assert.deepEqual((await page.locator('.wm-cn-client .wm-cn-facts').allInnerTexts()), ['Chat app · paste the URL', 'Chat app · paste the URL',
    'Editor · one click', 'Editor · one click', 'Terminal · one command', 'Terminal · one command', 'Any MCP client with sign-in']);
  await openKeys(page);
  assert.equal(await page.locator('.wm-key-create > .wm-key-line').innerText(), 'A key reaches your roadmaps and training log through MCP, deleting '
    + 'included, until you revoke it. Keep it private, like a password. Use one only when your tool can’t sign in.');
  await page.getByLabel('Name it for where you will use it.').fill('Laptop');
  await page.getByRole('button', { name: 'Create key' }).click();
  assert.deepEqual({ doors: await page.evaluate(() => window.doors), mints }, { doors: ['door', 'door'], mints: [] });

  await page.evaluate((account) => window.setAuth(account), SIGNED_IN);
  const button = page.getByRole('button', { name: 'Create key for sam@example.com' });
  await button.waitFor();
  await page.waitForTimeout(300);
  assert.deepEqual({ mints, focus: await button.evaluate((element) => element === document.activeElement),
    name: await page.getByLabel('Name it for where you will use it.').inputValue() }, { mints: [], focus: true, name: 'Laptop' });
  await page.keyboard.press('Enter');
  await page.getByText('Authorization: Bearer wm_test_token', { exact: true }).waitFor();
  assert.deepEqual({ mints, events: await events(page), manage: await page.getByRole('link', { name: 'Manage keys in Settings' }).getAttribute('href') },
    { mints: ['Laptop'], events: [{ name: 'api_key_mint', props: { outcome: 'minted', door: 'connect' } }], manage: '/app/settings#ai' });
});

test('no key is made without a press: not after the door was closed, not for another account, not in a second tab', async (t) => {
  const press = async (page, name) => {
    await openKeys(page);
    await page.getByLabel('Name it for where you will use it.').fill(name);
    await page.getByRole('button', { name: 'Create key' }).click();
  };
  // The door closed without a sign-in; a sign-in made elsewhere later moves nothing.
  const closed = await connect(t, { signedIn: false });
  await press(closed.page, 'Cancelled');
  await closed.page.evaluate(() => window.dismissDoor());
  await closed.page.getByRole('button', { name: /For clients without sign-in/ }).focus();
  await closed.page.evaluate((account) => window.setAuth(account), SIGNED_IN);
  await closed.page.getByRole('button', { name: 'Create key for sam@example.com' }).waitFor();
  await closed.page.waitForTimeout(300);
  assert.deepEqual({ mints: closed.mints, focus: await closed.page.evaluate(() => document.activeElement.getAttribute('aria-expanded')) },
    { mints: [], focus: 'true' }, 'the focus stays where the person left it');

  // Another account signs in: the button names it, and nothing is made until it is pressed.
  const other = await connect(t, { signedIn: false });
  await press(other.page, 'Meant for Sam');
  await other.page.evaluate((account) => window.setAuth(account), ALEX);
  await other.page.getByRole('button', { name: 'Create key for alex@example.com' }).waitFor();
  await other.page.waitForTimeout(300);
  assert.deepEqual(other.mints, []);

  // Two tabs of one browser, each pressed signed out, then one sign-in both hear.
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' });
  t.after(() => context.close());
  const tabs = [await connect(t, { signedIn: false, context }), await connect(t, { signedIn: false, context })];
  await press(tabs[0].page, 'Tab one');
  await press(tabs[1].page, 'Tab two');
  for (const tab of tabs) await tab.page.evaluate((account) => window.setAuth(account), SIGNED_IN);
  for (const tab of tabs) await tab.page.getByRole('button', { name: 'Create key for sam@example.com' }).waitFor();
  await tabs[1].page.waitForTimeout(300);
  assert.deepEqual(tabs.map((tab) => tab.mints), [[], []]);
});

test('a session that lapsed under the form reads the account again and opens the door, and the sign-in waits for a press; one that still answers says the create failed', async (t) => {
  const lapsed = await connect(t, { status: 401 });
  await lapsed.page.evaluate(() => { window.lapse = true; });
  await openKeys(lapsed.page);
  await lapsed.page.getByLabel('Name it for where you will use it.').fill('Laptop');
  await lapsed.page.getByRole('button', { name: 'Create key for sam@example.com' }).click();
  await lapsed.page.getByRole('note').waitFor();
  assert.deepEqual({ doors: await lapsed.page.evaluate(() => window.doors), mints: lapsed.mints }, { doors: ['door'], mints: ['Laptop'] });
  await lapsed.page.evaluate((account) => { window.lapse = false; window.setAuth(account); }, SIGNED_IN);
  const button = lapsed.page.getByRole('button', { name: 'Create key for sam@example.com' });
  await button.waitFor();
  await lapsed.page.waitForTimeout(300);
  assert.deepEqual({ focus: await button.evaluate((element) => element === document.activeElement), mints: lapsed.mints },
    { focus: true, mints: ['Laptop'] }, 'the 401 was the only mint asked for');

  const answers = await connect(t, { status: 401 });
  await openKeys(answers.page);
  await answers.page.getByRole('button', { name: 'Create key for sam@example.com' }).click();
  await answers.page.getByText('Couldn\'t create a key just now — try again.', { exact: true }).waitFor();
  assert.deepEqual({ doors: await answers.page.evaluate(() => window.doors ?? []), note: await answers.page.getByRole('note').count() },
    { doors: [], note: 0 }, 'no door opens over a session that still answers');
});

test('a key stands shown until Done, whatever Hide does: hidden and shown again it is there, and one made while the area was hidden opens it', async (t) => {
  const { page } = await connect(t);
  const keys = page.getByRole('button', { name: /For clients without sign-in/ });
  await openKeys(page);
  await page.getByRole('button', { name: 'Create key for sam@example.com' }).click();
  await page.getByText('Authorization: Bearer wm_test_token', { exact: true }).waitFor();
  await keys.click();
  await keys.click();
  assert.equal(await page.getByText('Authorization: Bearer wm_test_token', { exact: true }).isVisible(), true);

  const slow = await connect(t, { slow: 800 });
  const area = slow.page.getByRole('button', { name: /For clients without sign-in/ });
  await openKeys(slow.page);
  await slow.page.getByRole('button', { name: 'Create key for sam@example.com' }).click();
  await area.click();
  assert.equal(await area.getAttribute('aria-expanded'), 'false');
  await slow.page.getByText('Authorization: Bearer wm_test_token', { exact: true }).waitFor({ state: 'visible' });
  assert.equal(await area.getAttribute('aria-expanded'), 'true');
});

test('the key form keeps the focus where it was opened, scrolls a failure into view, and Done hands the focus to the name', async (t) => {
  const { page } = await connect(t, { status: 500 });
  await openKeys(page);
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute('aria-expanded')), 'true');
  await page.getByRole('button', { name: 'Create key' }).click();
  const line = page.getByText('Couldn\'t create a key just now — try again.', { exact: true });
  await line.waitFor();
  assert.equal(await line.evaluate((element) => { const box = element.getBoundingClientRect(); return Math.round(box.top) >= 0 && Math.round(box.bottom) <= innerHeight; }), true);
  assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Create key for sam@example.com', 'the focus stays on Create key');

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
    await page.evaluate((lapse) => { window.lapse = lapse; }, status === 401);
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

test('390px: compact rows, a glyph Copy named for what it copies, Install keeping its word, every action 36px, steps indented 16, a command\'s flag never broken and the prompts stacked', async (t) => {
  const { page } = await connect(t, { width: 390 });
  const copy = rowOf(page, 'Claude').getByRole('button', { name: 'Copy URL for Claude' });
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
  await page.getByRole('button', { name: 'Codex', exact: true }).click();
  const flagLines = await rowOf(page, 'Codex').locator('.wm-code code').first().evaluate((code) => {
    const texts = document.createTreeWalker(code, NodeFilter.SHOW_TEXT);
    while (!texts.nextNode().data.includes('--url'));
    const flag = document.createRange();
    flag.setStart(texts.currentNode, texts.currentNode.data.indexOf('--url'));
    flag.setEnd(texts.currentNode, texts.currentNode.data.indexOf('--url') + '--url'.length);
    return new Set([...flag.getClientRects()].map((rect) => Math.round(rect.top))).size;
  });
  const prompts = await page.locator('.wm-copy-card').evaluateAll((cards) => cards.map((card) => Math.round(card.getBoundingClientRect().left)));
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  assert.deepEqual({ indent, flagLines, stacked: new Set(prompts).size, overflow }, { indent: 16, flagLines: 1, stacked: 1, overflow: false });
});

// Every step, the key and the trouble open, in both themes: nothing reaches past the screen.
for (const [locale, title] of [['en-US', 'Connect AI tools'], ['de-DE', 'KI-Tools verbinden'], ['bn-BD', 'AI টুল কানেক্ট করো']]) {
  test(`${locale}, 390 and 1440 px, light and dark, everything open: nothing scrolls sideways`, async (t) => {
    const sideways = [];
    for (const [width, colorScheme] of [[390, 'light'], [390, 'dark'], [1440, 'light'], [1440, 'dark']]) {
      const { page } = await connect(t, { locale, title, width, colorScheme });
      await snapshot(page, `${locale}-${width}-${colorScheme}`);
      for (const closed = page.locator('.wm-cn [aria-expanded="false"]'); await closed.count() > 0;) await closed.first().click();
      await snapshot(page, `${locale}-${width}-${colorScheme}-open`);
      sideways.push(await page.evaluate(() => [document.documentElement, document.querySelector('.wm-room')].some((scroller) => scroller.scrollWidth > scroller.clientWidth)));
    }
    assert.deepEqual(sideways, [false, false, false, false]);
  });
}
