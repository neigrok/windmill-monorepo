import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { catalogImports } from '../../../scripts/catalogs.js';

// The consent screen in Chromium, signed in, at the address the backend's authorize sends a tool's sign-in to: what it says
// the tool would reach at the server it names, and what it posts back. The account and the sign-in door are stand-ins; the
// test answers the client's read and the decision, whose redirect stays on the page. `WM_CONSENT_SHOTS` names a folder for
// screenshots.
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
      },
      load(id) {
        if (id === '\0oauth-consent-entry') return entry;
        if (id === '\0oauth-consent-auth') {
          return `const account = { status: 'signed-in', user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, signOut() {}, refresh() {} };
          export function useAuth() { return account; }`;
        }
        if (id === '\0oauth-consent-door') return 'const open = () => {}; export const useSignInDoor = () => open;';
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

// A tool's sign-in for `resource`, asking for `scope`, at the screen's Allow. Each decision posted is in `decisions`.
async function consent(t, { resource, scope, width = 1440, locale = 'en-US', colorScheme = 'light' }) {
  await ready;
  const context = await browser.newContext({ viewport: { width, height: 900 }, reducedMotion: 'reduce', locale, colorScheme });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  const decisions = [];
  await page.route('**/v1/oauth/**', (route) => {
    const deciding = route.request().method() === 'POST';
    if (deciding) decisions.push(route.request().postDataJSON());
    return route.fulfill({ status: 200, contentType: 'application/json',
      body: JSON.stringify(deciding ? { redirect: '#/returned' } : { redirect_uris: ['https://claude.ai/api/mcp/auth_callback'] }) });
  });
  const asked = new URLSearchParams({ client_id: 'client-claude', redirect_uri: 'https://claude.ai/api/mcp/auth_callback', code_challenge: 'a-challenge',
    code_challenge_method: 'S256', resource, scope, state: 'a-state' });
  await page.goto(`${origin}/consent#/oauth/authorize?${asked}`);
  await page.locator('.wm-oc-btn--allow').waitFor();
  if (process.env.WM_CONSENT_SHOTS) {
    const name = `${locale}-${width}-${colorScheme}-${resource ? resource.split('/')[3] || 'origin' : 'none'}-${scope.split(':')[0] || 'empty'}`;
    await page.screenshot({ path: `${process.env.WM_CONSENT_SHOTS}/consent-${name}.png` });
  }
  return { page, decisions };
}

// What the card says between the account and its buttons, a line of text a line.
const said = async (page) => (await page.locator('.wm-oc-card section, .wm-oc-card section ~ p, .wm-oc-card div > p:has(.wm-oc-dot), .wm-oc-card > p').allInnerTexts())
  .flatMap((text) => text.split('\n')).filter(Boolean);

test('the screen says what the tool would reach at the server it signs in to and only there: every level of an empty scope, a listed scope\'s levels of that product, both products by the bare origin, and nothing where that server gives it none', async (t) => {
  const roadmap = ['Your roadmaps', 'See your roadmaps', 'Add to and change your roadmaps', 'Delete from your roadmaps'];
  const gym = ['Your training log', 'See your training log', 'Add to and change your training log', 'Delete from your training log'];
  const nothing = ['Nothing — this grant reaches no product'];
  const canDelete = 'Deleting is permanent — this tool can remove things you made. It can’t see your chats or read anything you didn’t grant above.';
  const cannotDelete = 'It can only do what’s listed above. It can’t see your chats, and nothing else in your account is reachable.';

  const asked = [
    ['https://windmill.works/roadmap/mcp', '', [...roadmap, canDelete]],
    ['https://windmill.works/gym/mcp', '', [...gym, canDelete]],
    ['https://windmill.works/gym/mcp', 'roadmap:read roadmap:delete gym:read', ['Your training log', 'See your training log', cannotDelete]],
    ['https://windmill.works', '', [...roadmap, ...gym, canDelete]],
    ['https://windmill.works/roadmap/mcp', 'gym:read gym:delete', [...nothing, cannotDelete]],
    ['https://windmill.works/roadmap/mcp', 'nonsense', [...nothing, cannotDelete]],
    ['https://windmill.works/mcp', '', [...nothing, cannotDelete]],
    ['', '', [...nothing, cannotDelete]],
  ];
  const shown = [];
  for (const [resource, scope] of asked) {
    const { page } = await consent(t, { resource, scope });
    const lines = await said(page);
    assert.deepEqual([lines.shift(), lines.pop()], ['Review the access this tool is requesting.',
      'Allowing sends you back to claude.ai. Only grant access to tools you trust — revoke it anytime in Settings.']);
    shown.push([resource, scope, lines]);
  }
  assert.deepEqual(shown, asked);
});

test('Allow posts the sign-in back as it was asked, its resource and scope untouched', async (t) => {
  const { page, decisions } = await consent(t, { resource: 'HTTPS://Windmill.works/gym/mcp/', scope: 'roadmap:read  gym:read' });
  await page.getByRole('button', { name: 'Allow' }).click();
  await page.waitForFunction(() => window.location.hash === '#/returned');
  assert.deepEqual(decisions, [{ client_id: 'client-claude', redirect_uri: 'https://claude.ai/api/mcp/auth_callback', code_challenge: 'a-challenge',
    resource: 'HTTPS://Windmill.works/gym/mcp/', scope: 'roadmap:read  gym:read', state: 'a-state', approve: true }]);
});

test('390 px, both products, German in the light and Bengali in the dark: every line stands whole and nothing scrolls sideways', async (t) => {
  for (const [locale, colorScheme] of [['de-DE', 'light'], ['bn-BD', 'dark']]) {
    const { page } = await consent(t, { resource: 'https://windmill.works', scope: '', width: 390, locale, colorScheme });
    assert.deepEqual({ theme: await page.locator('[data-theme]').first().getAttribute('data-theme'), lines: await page.locator('.wm-oc-card li').count(), past: await page.evaluate(() => [...document.querySelectorAll('.wm-oc-shell, .wm-oc-shell *')]
      .filter((element) => element.getBoundingClientRect().right > innerWidth || (element.matches('.wm-oc-shell') && element.scrollWidth > element.clientWidth)).length) },
    { theme: colorScheme, lines: 6, past: 0 }, locale);
  }
});
