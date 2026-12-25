import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { catalogImports } from '../../../scripts/catalogs.js';

// The consent screen in Chromium, signed in, at the address the backend's authorize sends a tool's sign-in to: the products
// it offers, what it says allowing does, and what it posts back. The account (whose refresh finds the session gone, and which
// `window.signIn()` signs in again), the sign-in door and the telemetry are stand-ins: events gather in `window.events` and
// Sentry reports in `window.issues`. The test answers the client's read and the decision, whose redirect stays on the page.
// `WM_CONSENT_SHOTS` names a folder for screenshots of every state the last tests lay out.
const root = fileURLToPath(new URL('../../../', import.meta.url));
const repo = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { PageFrame } from '/src/shell/PageFrame.jsx';
import { OAuthConsent } from '/src/shell/auth/OAuthConsent.jsx';
import '/src/styles/global.css';
createRoot(document.getElementById('root')).render(React.createElement(PageFrame, null, React.createElement(OAuthConsent)));
`;

let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-oauth-consent-test`, logLevel: 'silent',
    define: { 'import.meta.env.VITE_API_BASE_URL': JSON.stringify('') },
    plugins: [catalogImports(), { name: 'oauth-consent-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/oauth-consent-entry.js') return '\0oauth-consent-entry';
        if (id.endsWith('/AuthProvider.jsx')) return '\0oauth-consent-auth';
        if (id.endsWith('/SignInDoor.jsx')) return '\0oauth-consent-door';
        if (id.endsWith('/telemetry/beacon.js')) return '\0oauth-consent-events';
        if (id.endsWith('/telemetry/sentry.js')) return '\0oauth-consent-issues';
      },
      load(id) {
        if (id === '\0oauth-consent-entry') return entry;
        if (id === '\0oauth-consent-auth') {
          return `import { useSyncExternalStore } from 'react';
          const signedIn = { status: 'signed-in', user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, signOut() {}, refresh };
          let account = signedIn;
          let told = () => {};
          function refresh() { account = { ...signedIn, status: 'ghost', user: null }; told(); }
          window.signIn = () => { account = signedIn; told(); };
          export function useAuth() { return useSyncExternalStore((listener) => { told = listener; return () => {}; }, () => account); }`;
        }
        if (id === '\0oauth-consent-door') return 'const open = () => {}; export const useSignInDoor = () => open;';
        if (id === '\0oauth-consent-events') {
          return `export function track(name, props) { (window.events ??= []).push({ name, ...props }); }
          export function reportError(error) { throw error; }
          export function routeFamily() { return '/oauth/authorize'; }`;
        }
        if (id === '\0oauth-consent-issues') {
          return 'export function captureError(kind, message, stack, route, tags = {}) { (window.issues ??= []).push({ kind, message, stack, route, tags }); }';
        }
      },
      configureServer(vite) {
        vite.middlewares.use('/consent', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><title>Consent test</title><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/oauth-consent-entry.js"></script>');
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

const signIn = (scope = '') => new URLSearchParams({ client_id: 'client-claude', redirect_uri: 'https://claude.ai/api/mcp/auth_callback', code_challenge: 'a-challenge',
  code_challenge_method: 'S256', resource: 'https://windmill.works/mcp', scope, state: 'a-state' });

// A tool's sign-in asking for `scope`, or the address `asked`, at the screen's Allow or where else it opens. Each decision posted is in `decisions` and
// answered the next of `answers`, 200 once they are through; `reads` holds each client read.
async function consent(t, { scope = '', asked = null, answers = [], opensAt = '.wm-oc-btn--allow', width = 1440, locale = 'en-US', colorScheme = 'light' } = {}) {
  await ready;
  const context = await browser.newContext({ viewport: { width, height: 900 }, reducedMotion: 'reduce', locale, colorScheme });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  const decisions = [];
  const reads = [];
  await page.route('**/v1/oauth/**', (route) => {
    const deciding = route.request().method() === 'POST';
    if (deciding) decisions.push(route.request().postDataJSON());
    else reads.push(route.request().url());
    const status = (deciding && answers.shift()) || 200;
    return route.fulfill({ status, contentType: 'application/json',
      body: JSON.stringify(status !== 200 ? { error: 'Request failed' } : deciding ? { redirect: '#/returned' } : { redirect_uris: ['https://claude.ai/api/mcp/auth_callback'] }) });
  });
  await page.goto(`${origin}/consent#/oauth/authorize?${asked ?? signIn(scope)}`);
  await page.locator(opensAt).waitFor();
  return { page, decisions, reads };
}

const effect = (page) => page.locator('#consent-effect').innerText();
const turn = (page, product) => page.getByRole('listitem').filter({ has: page.getByRole('switch', { name: product }) }).locator('label').click();
const returned = (page) => page.waitForFunction(() => window.location.hash === '#/returned');

test('a sign-in that names no scope offers Roadmap and Gym, both on; each switch rewrites what allowing does, and with none on Allow cannot be pressed and the page says why', async (t) => {
  const { page } = await consent(t);
  assert.equal(await page.locator('.wm-oc-card').ariaSnapshot(), `- text: Windmill
- heading "Connect Claude" [level=1]
- text: ST sam@example.com
- button "Not you?"
- paragraph: Choose what it can access.
- list:
  - listitem:
    - text: Roadmap Roadmaps, steps and progress
    - switch "Roadmap" [checked]
  - listitem:
    - text: Gym Workouts, routines, notes and body weight
    - switch "Gym" [checked]
- status: It can read, change and delete what you have in Roadmap and Gym. What it deletes is gone for good.
- button "Cancel"
- button "Allow"
- paragraph: Allowing sends you back to claude.ai. Only grant access to tools you trust — revoke it anytime in Settings.`);

  const said = [];
  for (const product of ['Gym', 'Roadmap', 'Gym']) {
    await turn(page, product);
    said.push([await effect(page), await page.getByRole('button', { name: 'Allow' }).isEnabled()]);
  }
  assert.deepEqual(said, [
    ['It can read, change and delete what you have in Roadmap. What it deletes is gone for good.', true],
    ['Turn on at least one to allow access.', false],
    ['It can read, change and delete what you have in Gym. What it deletes is gone for good.', true],
  ]);
});

test('Allow posts the sign-in back untouched but for its scope, which is written out: the words asked for of the products left on, or every word of them where none was asked for', async (t) => {
  const asked = [['', []], ['', ['Roadmap']], ['gym:read  roadmap:delete roadmap:read', []], ['gym:read  roadmap:delete roadmap:read', ['Gym']], ['openid gym:read gym:write offline_access', []]];
  const allowed = [];
  for (const [scope, off] of asked) {
    const { page, decisions } = await consent(t, { scope });
    for (const product of off) await turn(page, product);
    const said = await effect(page);
    await page.getByRole('button', { name: 'Allow' }).click();
    await returned(page);
    const [{ scope: written, ...rest }] = decisions;
    assert.deepEqual([decisions.length, rest], [1, { client_id: 'client-claude', redirect_uri: 'https://claude.ai/api/mcp/auth_callback', code_challenge: 'a-challenge',
      resource: 'https://windmill.works/mcp', state: 'a-state', approve: true }]);
    allowed.push([said, written, await page.evaluate(() => window.events)]);
  }
  const told = (products) => [{ name: 'tool_consent_answered', answer: 'allow', products, outcome: 'sent' }];
  assert.deepEqual(allowed, [
    ['It can read, change and delete what you have in Roadmap and Gym. What it deletes is gone for good.', 'roadmap:read roadmap:write roadmap:delete gym:read gym:write gym:delete', told('both')],
    ['It can read, change and delete what you have in Gym. What it deletes is gone for good.', 'gym:read gym:write gym:delete', told('gym')],
    ['It can read and delete what you have in Roadmap. It can read what you have in Gym. What it deletes is gone for good.', 'roadmap:read roadmap:delete gym:read', told('both')],
    ['It can read and delete what you have in Roadmap. What it deletes is gone for good.', 'roadmap:read roadmap:delete', told('roadmap')],
    ['It can read and change what you have in Gym.', 'gym:read gym:write', told('gym')],
  ]);
});

test('an address that asks for no product an agent can be given is a request that is not whole, and nothing is asked of the person or the server', async (t) => {
  const { page, decisions } = await consent(t, { scope: 'openid offline_access', opensAt: '.wm-oc-card h1' });
  assert.equal(await page.locator('.wm-oc-card').ariaSnapshot(), `- text: Windmill
- heading "This request is incomplete" [level=1]
- paragraph: The authorization link is missing something. Start again from your MCP client — it will send you back here with a fresh one.
- link "Back to Windmill":
  - /url: "#/"`);
  assert.deepEqual([decisions, await page.evaluate(() => window.events ?? [])], [[], []]);
});

test('a sign-in the account server refused is told on a card with one way on, whatever else its address holds, and nothing is asked of the person or the server', async (t) => {
  const card = (heading, body) => `- text: Windmill
- heading "${heading}" [level=1]
- paragraph: ${body}
- link "Back to Windmill":
  - /url: "#/"`;
  const unknownApp = card('We don’t recognize this app', 'This link is for an application Windmill hasn’t seen register. Start again from your MCP client.');
  const otherReturn = card('This link doesn’t add up', 'Where it wants to send you back doesn’t match what this app registered. For your safety, we won’t continue — start again from your MCP client.');

  for (const [asked, told] of [
    ['error=invalid_client', unknownApp],
    ['error=invalid_redirect_uri', otherReturn],
    [`${signIn()}&error=invalid_redirect_uri`, otherReturn],
  ]) {
    const { page, decisions, reads } = await consent(t, { asked, opensAt: '.wm-oc-card h1' });
    assert.equal(await page.locator('.wm-oc-card').ariaSnapshot(), told);
    assert.deepEqual([decisions, reads, await page.evaluate(() => window.events ?? [])], [[], [], []]);
  }
});

test('a session that lapsed under Allow is signed in again and the same choice goes out; a failed answer reports once, says so, and leaves the switches as they were', async (t) => {
  const { page, decisions } = await consent(t, { answers: [401, 500] });
  await turn(page, 'Gym');
  await page.getByRole('button', { name: 'Allow' }).click();
  await page.getByRole('button', { name: 'Sign in' }).waitFor();
  await page.evaluate(() => window.signIn());
  await page.getByRole('button', { name: 'Try again' }).click();
  assert.equal(await page.getByRole('switch', { name: 'Gym' }).isChecked(), false);
  await page.getByRole('button', { name: 'Allow' }).click();
  await returned(page);

  const allowed = { approve: true, scope: 'roadmap:read roadmap:write roadmap:delete' };
  const told = (outcome) => ({ name: 'tool_consent_answered', answer: 'allow', products: 'roadmap', outcome });
  assert.deepEqual({ decisions: decisions.map(({ approve, scope }) => ({ approve, scope })), ...await page.evaluate(() => ({ events: window.events, issues: window.issues })) }, {
    decisions: [allowed, allowed, allowed],
    events: [told('lapsed'), told('failed'), told('sent')],
    issues: [{ kind: 'account', message: 'account-tool-consent', stack: '', route: '/oauth/authorize', tags: { status: '500' } }],
  });
});

test('by the keyboard: the switches stand between Not you? and Cancel, each named by its product, and the space bar turns one', async (t) => {
  const { page } = await consent(t);
  const stops = [];
  for (let stop = 0; stop < 5; stop += 1) {
    await page.keyboard.press('Tab');
    if (stop === 2) await page.keyboard.press('Space');
    stops.push(await page.evaluate(() => document.getElementById(document.activeElement.getAttribute('aria-labelledby'))?.innerText ?? document.activeElement.innerText));
  }
  assert.deepEqual([stops, await effect(page)], [['Not you?', 'Roadmap', 'Gym', 'Cancel', 'Allow'],
    'It can read, change and delete what you have in Roadmap. What it deletes is gone for good.']);
});

for (const locale of ['en-US', 'de-DE', 'bn-BD']) {
  test(`${locale}, 390 and 1440 px, light and dark, both on, one on and none on: every line stands whole and nothing scrolls sideways`, async (t) => {
    const past = [];
    for (const [width, colorScheme] of [[390, 'light'], [390, 'dark'], [1440, 'light'], [1440, 'dark']]) {
      const { page } = await consent(t, { width, locale, colorScheme });
      for (const state of ['both', 'one', 'none']) {
        if (state !== 'both') await page.locator('.wm-oc-card li label').nth(state === 'one' ? 1 : 0).click();
        if (process.env.WM_CONSENT_SHOTS) await page.screenshot({ path: `${process.env.WM_CONSENT_SHOTS}/consent-${locale}-${width}-${colorScheme}-${state}.png` });
        past.push(await page.evaluate(() => [...document.querySelectorAll('.wm-oc-shell, .wm-oc-shell *')]
          .filter((element) => element.getBoundingClientRect().right > innerWidth || (element.matches('.wm-oc-shell') && element.scrollWidth > element.clientWidth)).length));
      }
    }
    assert.deepEqual(past, Array(12).fill(0));
  });
}
