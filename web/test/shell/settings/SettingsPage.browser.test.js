import assert from 'node:assert/strict';
import { mkdirSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';

// The signed-in settings page in Chromium, as the shell draws it: the real Shell, whose room contains its layout and paint
// and scrolls, the real page and its own sections, every `/v1` request answered by the test. The account (`auth`), the
// sign-in door and the telemetry are stand-ins: events gather in `window.events` and Sentry reports, whole, in
// `window.issues`. The products are one stand-in section as tall as theirs, so the page scrolls as production's does.
// `WM_SETTINGS_SHOTS` names a folder for screenshots of the confirms, the shown-once key and the jump menu.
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
  React.createElement(Shell, { location: { pathname: '/app/settings', hash: '', search: '' }, neutral: { Component: SettingsPage } })));
window.entryReady = true;
`;
const auth = `
import { pageAiServices } from '/src/platform/ai-services/aiServices.js';
import { API_BASE } from '/src/shell/apiBase.js';
// The account as the provider settles it, which the page's answers to the AI services follow.
pageAiServices(API_BASE).signedInAs('account-A');
const auth = {
  status: 'signed-in', user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, roomChanging: false,
  refresh: async () => {},
  // A close fails as the provider's does when the test sets window.closeStatus: with that status on the error it throws.
  closeAccount: async () => {
    if (window.closeStatus) throw Object.assign(new Error('Request failed'), { status: window.closeStatus });
    (window.closes ??= []).push('closed');
  },
  signOut: async () => true,
};
export function useAuth() { return auth; }
export default function AuthProvider({ children }) { return children; }
`;
const telemetry = `
export const SESSION_KEY_STORAGE = 'windmill:beacon:key';
export const DEV_OPT_IN_STORAGE = 'windmill:beacon:dev';
export function track(name, props) { (window.events ??= []).push(props === undefined ? { name } : { name, props }); }
export function reportError(error) { (window.reportedErrors ??= []).push(String(error)); }
export function routeFamily({ pathname }) { return pathname; }
`;
const products = `
import React from 'react';
import { Route } from 'lucide-react';
import { Group, Row, Section } from '/src/shell/settings/Section.jsx';
const rows = Array.from({ length: 14 }, (_, index) => React.createElement(Row, { key: index, label: 'Stand-in row ' + index }));
const StandIn = ({ id, title }) => React.createElement(Section, { id, title, purpose: 'A product stand-in.' }, React.createElement(Group, null, rows));
export const PRODUCTS = [{ id: 'stand-in', label: 'Stand-in', settingsSections: { section: StandIn, icon: Route, exports: true, signedOut: true } }];
export const ALLOWANCE_USE = { name: 'gym.coach', version: 1 };
export function productName(id) { return { roadmap: 'Roadmap', gym: 'Gym' }[id]; }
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
const FREE = { windmillOne: false, environment: 'production', allowlisted: true, plan: null, accessUntil: null, governing: null,
  others: [], manage: null, purchasable: [], offer: null };

// The account's server: two connected tools, two keys and three sessions, this one first, and behind the pass door the AI
// service's allowance of $0.32 left of $0.50. `fails` names the writes it answers 500 to and `refuses` those it answers
// 400; `lapsed` writes answer 401. `unread` names the lists it answers 500 to until the test takes them out (`keys`).
// `slow` holds every account read that many milliseconds, so the sections draw late. `methods` is what `/v1/me` says of
// how the account signs in, and `subscription` what `/v1/subscription` answers. Each write it takes is in `writes`, and each
// request of the allowance's doors in `ai`. `answers` is what the account answered to Coach, Talk and Echoes using an AI
// service: Coach on, Talk off, Echoes never asked.
function account({ fails = [], refuses = [], lapsed = [], unread = [], slow = 0, methods = [{ kind: 'email', email: 'sam@example.com' }], subscription = FREE } = {}) {
  const now = Date.now();
  const state = {
    writes: [],
    ai: [],
    answers: { coach: { answer: 'on', answeredAt: 1797000000000 }, talk: { answer: 'off', answeredAt: 1797000000000 },
      echoes: { answer: 'unasked', answeredAt: null } },
    grants: [
      { clientId: 'client-claude', name: 'Claude', scope: 'roadmap:read roadmap:write gym:read', products: ['roadmap', 'gym'], grantedMs: now - 3 * MINUTE,
        lastUsedMs: now - 120 * MINUTE },
      { clientId: 'client-cursor', name: 'Cursor', scope: '', products: ['roadmap'], grantedMs: now - 3 * MINUTE, lastUsedMs: now - 3 * 1440 * MINUTE },
    ],
    keys: [
      { id: 'key-codex', name: 'Codex on my laptop', createdMs: now - 3 * 1440 * MINUTE, lastUsedMs: now - 60 * MINUTE },
      { id: 'key-build', name: 'Build server', createdMs: now - 5 * 1440 * MINUTE, lastUsedMs: null },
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
  const handle = async (route) => {
    const request = route.request();
    const { pathname } = new URL(request.url());
    const read = `${request.method()} ${pathname}`;
    if (slow && request.method() === 'GET' && pathname !== '/v1/me') await new Promise((done) => setTimeout(done, slow));
    if (read === 'GET /v1/me') return answer(route, 200, { user: { id: 'account-A', name: 'Sam Tester', email: 'sam@example.com' }, session: 's1', signInMethods: methods });
    if (read === 'GET /v1/subscription') return answer(route, 200, subscription);
    if (read === 'POST /v1/ai/passes') {
      state.ai.push({ read, use: request.postDataJSON() });
      return answer(route, 200, { pass: 'played-pass', expiresIn: 600_000 });
    }
    if (read === 'GET /v1/allowance') {
      state.ai.push({ read, authorization: request.headers().authorization });
      return answer(route, 200, { tier: 'free', period: 'calendar_month_utc', limit: '0.5', used: '0.18', reserved: '0', remaining: '0.32',
        resetsAt: Date.UTC(2027, 0, 1), budgetResetsAt: null, code: 'ok',
        capabilities: { text: { large: 'large', medium: 'medium', small: 'small' }, transcription: false } });
    }
    if (read === 'GET /v1/me/ai-services') return answer(route, 200, state.answers);
    if (request.method() === 'PUT' && pathname.startsWith('/v1/me/ai-services/')) {
      return write(route, 'ai-services', () => {
        state.answers = { ...state.answers, [pathname.split('/').at(-1)]: request.postDataJSON() };
        return answer(route, 200, state.answers);
      });
    }
    if (read === 'GET /v1/oauth/grants') return answer(route, 200, { grants: state.grants });
    if (read === 'GET /v1/mcp-keys') return unread.includes('keys') ? answer(route, 500, { error: 'Request failed' }) : answer(route, 200, { keys: state.keys });
    if (read === 'GET /v1/sessions') return answer(route, 200, { sessions: state.sessions });
    if (read === 'PATCH /v1/me') return write(route, 'profile', () => answer(route, 200, { user: { id: 'account-A', ...request.postDataJSON(), email: 'sam@example.com' } }));
    if (read === 'POST /v1/mcp-keys') {
      return write(route, 'mint', () => {
        const key = { id: 'key-new', name: request.postDataJSON().name, createdMs: Date.now(), lastUsedMs: null };
        state.keys = [key, ...state.keys];
        return answer(route, 201, { ...key, token: 'wm_test_token' });
      });
    }
    if (request.method() === 'DELETE' && pathname.startsWith('/v1/mcp-keys/')) return write(route, 'revoke', () => route.fulfill({ status: 204 }));
    if (request.method() === 'DELETE' && pathname.startsWith('/v1/oauth/grants/')) return write(route, 'disconnect', () => route.fulfill({ status: 204 }));
    if (request.method() === 'DELETE' && pathname.startsWith('/v1/sessions/')) return write(route, 'session', () => route.fulfill({ status: 204 }));
    if (read === 'DELETE /v1/sessions') return write(route, 'everywhere', () => route.fulfill({ status: 204 }));
    return answer(route, 404, { error: `the test serves no ${read}` });
  };
  return { state, handle, unread };
}

// The page at `width`×`height` in the system's `colorScheme`, signed in over `server`, opened at `hash`, drawn to its keys;
// `settled` false hands it back as soon as the rail stands, with the account's lists still on their way.
async function settings(t, server, { width = 1440, height = 900, colorScheme = 'light', hash = '', settled = true } = {}) {
  await ready;
  const context = await browser.newContext({ viewport: { width, height }, colorScheme, reducedMotion: 'reduce' });
  context.setDefaultTimeout(20000);
  t.after(() => context.close());
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  await page.route('**/v1/**', server.handle);
  await page.goto(`${origin}/app/settings${hash}`);
  await page.waitForFunction(() => window.entryReady === true);
  await page.evaluate(() => window.mount());
  if (!settled) {
    await page.locator('.wm-settings-rail a[href="#danger"]').waitFor();
    return page;
  }
  await page.getByText('Build server', { exact: true }).waitFor();
  // Plan tells what it read as it settles; the steps a test takes are told after.
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'plan_viewed'));
  await page.evaluate(() => { window.events = []; });
  return page;
}

const events = (page) => page.evaluate(() => window.events ?? []);
const rowOf = (page, name) => page.locator('.wm-settings-row').filter({ has: page.getByText(name, { exact: true }) });
const confirmOf = (page, title) => page.getByRole('alertdialog', { name: title });
// Laid-out text, one line per line, the blank lines between blocks left out.
const lines = (text) => text.split('\n').filter(Boolean).join('\n');
const scrolled = (page) => page.evaluate(() => Math.round(document.querySelector('.wm-room').scrollTop));
// The focused element: its accessible name or text, and whether it stands in an open confirm.
const focused = (page) => page.evaluate(() => {
  const active = document.activeElement;
  return { name: (active.getAttribute('aria-label') || active.innerText).replace(/\s+/g, ' ').trim(), inConfirm: Boolean(active.closest('[role="alertdialog"]')) };
});
const marked = (page) => page.locator('.wm-settings-rail [aria-current="true"]').innerText();
// A confirm's box against the screen's width: whether its left and right edges and its act stand on the screen.
const onScreen = (dialog) => dialog.evaluate((card) => {
  const box = card.getBoundingClientRect();
  const act = [...card.querySelectorAll('button')].at(-1).getBoundingClientRect();
  const width = document.documentElement.clientWidth;
  return { left: box.left >= 0, right: box.right <= width, act: act.left >= 0 && act.right <= width };
});

test('the page reads top to bottom as the boards draw it: the rail\'s sections in order, each with its title and purpose', async (t) => {
  const server = account();
  const page = await settings(t, server);
  const rail = page.getByRole('navigation', { name: 'Settings sections' });
  assert.deepEqual(await rail.getByRole('link').allInnerTexts(), ['Back\nEsc', 'Account', 'Stand-in', 'AI & connections', 'Danger']);
  assert.deepEqual((await page.locator('.wm-settings-section-head').allInnerTexts()).map(lines), [
    'Account\nWho you are here and how you sign in.',
    'Stand-in\nA product stand-in.',
    'AI & connections\nYour AI allowance, the AI services Coach, Talk and Echoes use, and the tools that reach your account.',
    'Danger\nClosing your account. Export what you want first.',
  ]);
  assert.deepEqual(await page.locator('#account .wm-settings-row').allInnerTexts(), [
    'Name\nSave', 'Email\nsam@example.com', 'Sign in with\nEmail link', 'Appearance\nLight\nDark\nSystem', 'Plan\nFree',
    'Sessions\nThis browser and 2 others',
  ]);
  assert.equal(await page.getByRole('meter', { name: 'AI allowance' }).getAttribute('aria-valuetext'), '$0.32 left of $0.50');
  assert.equal(await page.locator('.wm-settings-meter-note').innerText(), 'Resets '
    + await page.evaluate(() => new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short' }).format(Date.UTC(2027, 0, 1)))
    + '. Hand editing and on-device search never spend it.');
  // The meter reads the AI service's answer under a pass the pass door issues for gym Coach's use.
  assert.deepEqual(server.state.ai.slice(0, 2), [
    { read: 'POST /v1/ai/passes', use: { client: 'web', use: 'gym.coach', version: 1 } },
    { read: 'GET /v1/allowance', authorization: 'Bearer played-pass' },
  ]);
  assert.deepEqual(await page.locator('#ai h3').allInnerTexts(), ['AI services', 'Connected tools\n2', 'API keys\n2']);
  await page.getByRole('switch', { name: 'Coach', exact: true }).and(page.locator(':checked')).waitFor({ state: 'attached' });
  assert.deepEqual(await page.locator('#ai li:has([role="switch"])').evaluateAll((rows) => rows.map((row) => `${row.innerText} · ${row.querySelector('[role="switch"]').checked ? 'on' : 'off'}`)), [
    'Coach\nChats and photos, with the roadmap, log or notes they’re about · on',
    'Talk\nYour voice, as you speak · off',
    'Echoes\nJournal pages, after you save · off',
  ]);
  assert.deepEqual(await rowOf(page, 'Claude').innerText(), 'Claude\nroadmaps: read, write · training log: read · Used 2h ago\nRevoke');
  assert.deepEqual(await rowOf(page, 'Build server').locator('.wm-settings-description').innerText(), 'Roadmaps and training log, through MCP · Created '
    + await page.evaluate(() => new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short' }).format(Date.now() - 5 * 86400000)) + ' · Never used');
  assert.equal(await page.locator('[role="status"]:has-text("revoked")').count(), 0, 'no toast');
});

test('the rail marks the section in view as the person scrolls, and a pressed section scrolls to it and says so', async (t) => {
  const page = await settings(t, account());
  const current = () => page.locator('.wm-settings-rail [aria-current="true"]').innerText();
  assert.equal(await current(), 'Account');
  await page.getByRole('link', { name: 'AI & connections' }).click();
  await page.waitForFunction(() => document.querySelector('.wm-settings-rail [aria-current="true"]')?.textContent === 'AI & connections');
  assert.deepEqual({ top: await page.locator('#ai').evaluate((section) => Math.round(section.getBoundingClientRect().top)), address: new URL(page.url()).hash },
    { top: 24 + await page.locator('.wm-room').evaluate((room) => Math.round(room.getBoundingClientRect().top)), address: '' });
  await page.locator('.wm-room').hover();
  await page.mouse.wheel(0, 20000);
  await page.waitForFunction(() => document.querySelector('.wm-settings-rail [aria-current="true"]')?.textContent === 'Danger');
  await page.mouse.wheel(0, -20000);
  await page.waitForFunction(() => document.querySelector('.wm-settings-rail [aria-current="true"]')?.textContent === 'Account');
  assert.deepEqual(await events(page), [{ name: 'settings_jump', props: { section: 'ai', door: 'rail' } }]);
});

test('a section chosen from the rail stays marked though the page cannot bring it to the top, until the person scrolls by hand', async (t) => {
  const page = await settings(t, account(), { width: 1920, height: 1600 });
  await page.getByRole('link', { name: 'AI & connections' }).click();
  await page.waitForFunction(() => { const room = document.querySelector('.wm-room'); return room.scrollTop + room.clientHeight >= room.scrollHeight - 2; });
  await page.waitForTimeout(300);
  const top = await page.locator('#ai').evaluate((section) => Math.round(section.getBoundingClientRect().top - section.closest('.wm-room').getBoundingClientRect().top));
  assert.ok(top > 24, `the page cannot bring AI & connections to the top: ${top}`);
  assert.equal(await marked(page), 'AI & connections');
  await page.locator('.wm-room').hover();
  await page.mouse.wheel(0, -1);
  await page.mouse.wheel(0, 1);
  await page.waitForFunction(() => document.querySelector('.wm-settings-rail [aria-current="true"]')?.textContent === 'Danger');
});

test('a rail press while the page lands on its address takes over: the landing does not pull the page back', async (t) => {
  const page = await settings(t, account({ slow: 600 }), { hash: '#stand-in', settled: false });
  await page.getByRole('link', { name: 'Danger' }).click();
  await page.waitForTimeout(2600);
  const top = await page.locator('#danger').evaluate((section) => Math.round(section.getBoundingClientRect().top - section.closest('.wm-room').getBoundingClientRect().top));
  const end = await page.locator('.wm-room').evaluate((room) => room.scrollTop + room.clientHeight >= room.scrollHeight - 2);
  assert.ok(top === 24 || (end && top > 24), `Danger stands at the top of the room, or the room is scrolled to its end: ${top}`);
  assert.equal(await marked(page), 'Danger');
});

for (const hash of ['#stand-in', '#ai', '#danger']) {
  test(`opened at ${hash}, the page lands on that section once it has drawn, and stays there`, async (t) => {
    const page = await settings(t, account(), { hash });
    const id = hash.slice(1);
    await page.waitForFunction((id) => document.querySelector('.wm-settings-rail [aria-current="true"]')?.getAttribute('href') === `#${id}`, id);
    const top = await page.locator(`#${id}`).evaluate((section) => Math.round(section.getBoundingClientRect().top - section.closest('.wm-room').getBoundingClientRect().top));
    const end = await page.locator('.wm-room').evaluate((room) => room.scrollTop + room.clientHeight >= room.scrollHeight - 2);
    assert.ok(top === 24 || (end && top > 24), `${hash} stands at the top of the room, or the room is scrolled to its end: ${top}`);
  });
}

test('Escape goes back from the page, but not from a field nor from an open confirm', async (t) => {
  const page = await settings(t, account());
  await page.getByPlaceholder('Your name').press('Escape');
  assert.equal(new URL(page.url()).pathname, '/app/settings');
  await rowOf(page, 'Build server').getByRole('button').click();
  await confirmOf(page, 'Revoke Build server?').waitFor();
  await page.keyboard.press('Escape');
  await confirmOf(page, 'Revoke Build server?').waitFor({ state: 'detached' });
  assert.equal(new URL(page.url()).pathname, '/app/settings');
  await page.locator('body').press('Escape');
  await page.waitForFunction(() => location.pathname === '/app');
});

test('saving the name says Saved in its row, or why not, and tells profile_save, never the name', async (t) => {
  for (const [server, outcome, line] of [
    [account(), 'saved', 'Saved'],
    [account({ refuses: ['profile'] }), 'refused', 'That name was not accepted.'],
    [account({ lapsed: ['profile'] }), 'lapsed', 'Your session has ended — sign in again to make this change.'],
    [account({ fails: ['profile'] }), 'failed', 'Couldn\'t save just now — try again.'],
  ]) {
    const page = await settings(t, server);
    await page.getByPlaceholder('Your name').fill('Sam Gold');
    await page.getByRole('button', { name: 'Save' }).click();
    await rowOf(page, 'Name').getByText(line, { exact: true }).waitFor();
    assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['profile'], events: [{ name: 'profile_save', props: { outcome } }] });
  }
});

test('a switch in AI services turns its feature on for the account at once and tells it, never what the feature holds', async (t) => {
  const server = account();
  const page = await settings(t, server);
  const talk = page.getByRole('switch', { name: 'Talk', exact: true });
  await page.getByRole('switch', { name: 'Coach', exact: true }).and(page.locator(':checked')).waitFor({ state: 'attached' });

  const written = page.waitForResponse((response) => new URL(response.url()).pathname === '/v1/me/ai-services/talk');
  await talk.locator('xpath=..').click();
  await written;
  assert.deepEqual({ checked: await talk.isChecked(), writes: server.state.writes, talk: server.state.answers.talk.answer, events: await events(page) }, {
    checked: true, writes: ['ai-services'], talk: 'on', events: [{ name: 'ai_consent_changed', props: { feature: 'talk', to: 'on', where: 'settings' } }],
  });
});

test('Appearance sets the device\'s look from its row, the account menu\'s store, and tells which', async (t) => {
  const page = await settings(t, account());
  await rowOf(page, 'Appearance').getByRole('radio', { name: 'Dark' }).click();
  assert.deepEqual({ theme: await page.evaluate(() => document.documentElement.dataset.theme), stored: await page.evaluate(() => localStorage.getItem('windmill:appearance')),
    events: await events(page) }, { theme: 'dark', stored: 'dark', events: [{ name: 'settings_appearance', props: { choice: 'dark' } }] });
});

// Each segment's icon at its drawn 14 px and its word whole, the card on the chosen one, the bar inside the row's padding,
// and the label on one line: beside the bar while the two share a line, as the boards draw it at 1440 and 390, under it
// at 320.
test('Appearance keeps its icons at their drawn size and its words whole from 1440 down to 320, under its label where the two cannot share a line', async (t) => {
  const page = await settings(t, account());
  const appearance = rowOf(page, 'Appearance');
  const drawn = async (width) => {
    await page.setViewportSize({ width, height: 844 });
    await appearance.scrollIntoViewIfNeeded();
    if (shots) {
      mkdirSync(shots, { recursive: true });
      for (const colorScheme of ['dark', 'light']) {
        await page.emulateMedia({ colorScheme });
        await page.screenshot({ path: `${shots}/appearance-${width}-${colorScheme}.png` });
      }
    }
    return appearance.evaluate((row) => {
      const box = (element) => element.getBoundingClientRect();
      const label = row.querySelector('.wm-settings-label');
      const bar = row.querySelector('[role="radiogroup"]');
      const thumb = bar.querySelector('.wm-segmented-thumb');
      const checked = bar.querySelector('[aria-checked="true"]');
      const segments = [...bar.querySelectorAll('[role="radio"]')].map((segment) => {
        const icon = box(segment.querySelector('svg'));
        const text = [...segment.querySelectorAll('*'), segment].flatMap((element) => [...element.childNodes]).find((node) => node.nodeType === Node.TEXT_NODE);
        const range = document.createRange();
        range.selectNodeContents(text);
        const words = range.getBoundingClientRect();
        const holder = box(text.parentElement);
        const whole = words.left >= holder.left - 0.5 && words.right <= holder.right + 0.5;
        return `${text.textContent} ${Math.round(icon.width)}x${Math.round(icon.height)} ${whole ? 'whole' : 'clipped'}`;
      });
      const padding = parseFloat(getComputedStyle(row).paddingLeft);
      return {
        label: Math.round(box(label).height / parseFloat(getComputedStyle(label).lineHeight)),
        place: box(bar).top >= box(label).bottom ? 'under' : 'beside',
        inside: box(bar).left >= box(row).left + padding - 0.5 && box(bar).right <= box(row).right - padding + 0.5,
        card: Math.abs(box(thumb).left - box(checked).left) < 1 && Math.abs(box(thumb).width - box(checked).width) < 1,
        segments,
      };
    });
  };

  const segments = ['Light 14x14 whole', 'Dark 14x14 whole', 'System 14x14 whole'];
  assert.deepEqual({ 1440: await drawn(1440), 390: await drawn(390), 320: await drawn(320) }, {
    1440: { label: 1, place: 'beside', inside: true, card: true, segments },
    390: { label: 1, place: 'beside', inside: true, card: true, segments },
    320: { label: 1, place: 'under', inside: true, card: true, segments },
  });
});

test('Account lists every door the server reports the account holds, by its name alone', async (t) => {
  const page = await settings(t, account({ methods: [{ kind: 'email', email: 'sam@example.com' },
    { kind: 'apple', email: 'x7@privaterelay.appleid.com', relay: true }, { kind: 'google', email: 'sam.tester@mail.example' }, { kind: 'passkey', email: '' }] }));
  await rowOf(page, 'Sign in with').getByText('Email link · Apple · Google', { exact: true }).waitFor();
});

test('a key is created in place and shown once above the keys, the new one listed first, and Done clears it and hands the focus back', async (t) => {
  const server = account();
  const page = await settings(t, server);
  await page.getByRole('button', { name: 'Create a key' }).click();
  const name = page.getByLabel('Name it for where you will use it.');
  assert.equal(await name.evaluate((field) => field === document.activeElement), true, 'the name takes the focus');
  await page.getByText('A key reaches your roadmaps and training log through MCP, deleting included, until you revoke it.', { exact: true }).waitFor();
  await name.fill('Home server');
  await page.getByRole('button', { name: 'Create key' }).click();
  const once = page.getByRole('region', { name: 'Copy your key now. It is shown once.' });
  await once.waitFor();
  assert.equal(await once.evaluate((region) => region === document.activeElement), true, 'the shown key takes the focus from the form');
  assert.deepEqual(await once.locator('figure').innerText(), 'Authorization header · Home server\nCopy\nAuthorization: Bearer wm_test_token');
  assert.deepEqual(await page.locator('#ai .wm-settings-group').last().locator('.wm-settings-row .wm-settings-label').allInnerTexts(),
    ['Home server', 'Codex on my laptop', 'Build server']);
  assert.equal(await rowOf(page, 'Home server').locator('.wm-settings-description').innerText(), 'Roadmaps and training log, through MCP · Created just now · Never used');
  if (shots) { mkdirSync(shots, { recursive: true }); await page.locator('#ai').screenshot({ path: `${shots}/key-shown-once-1440.png` }); }
  await once.getByRole('button', { name: 'Done' }).click();
  await once.waitFor({ state: 'detached' });
  assert.equal(await page.getByText('wm_test_token').count(), 0, 'the token leaves the page');
  await page.getByRole('button', { name: 'Create a key' }).waitFor();
  assert.deepEqual(await focused(page), { name: 'Create a key', inConfirm: false });
  await page.getByRole('button', { name: 'Create a key' }).click();
  await page.getByRole('button', { name: 'Cancel' }).click();
  assert.deepEqual(await focused(page), { name: 'Create a key', inConfirm: false });
  assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['mint'], events: [
    { name: 'settings_opened', props: { what: 'key_form' } },
    { name: 'api_key_mint', props: { outcome: 'minted', door: 'settings' } },
    { name: 'settings_opened', props: { what: 'key_form' } },
  ] });
});

test('a key created after the list failed to load reads the list again, so every key shows with the new one', async (t) => {
  const server = account({ unread: ['keys'] });
  const page = await settings(t, server, { settled: false });
  await page.locator('#ai').getByText('Couldn\'t load your API keys just now.').first().waitFor();
  server.unread.length = 0;
  await page.getByRole('button', { name: 'Create a key' }).click();
  await page.getByLabel('Name it for where you will use it.').fill('After the failure');
  await page.getByRole('button', { name: 'Create key' }).click();
  await page.getByRole('region', { name: 'Copy your key now. It is shown once.' }).getByRole('button', { name: 'Done' }).click();
  await page.getByText('Build server', { exact: true }).waitFor();
  assert.deepEqual({ count: await page.locator('#ai h3').last().innerText(),
    keys: await page.locator('#ai .wm-settings-group').last().locator('.wm-settings-row .wm-settings-label').allInnerTexts() },
  { count: 'API keys\n3', keys: ['After the failure', 'Codex on my laptop', 'Build server'] });
});

test('a key the server will not create says so under the form, the focus staying on Create key, and a session that lapsed reloads the page', async (t) => {
  const failing = await settings(t, account({ fails: ['mint'] }));
  await failing.getByRole('button', { name: 'Create a key' }).click();
  await failing.getByRole('button', { name: 'Create key' }).click();
  await failing.getByText('Couldn\'t create a key just now — try again.', { exact: true }).waitFor();
  assert.deepEqual(await focused(failing), { name: 'Create key', inConfirm: false });
  assert.deepEqual((await events(failing)).at(-1), { name: 'api_key_mint', props: { outcome: 'failed', door: 'settings' } });

  const lapsed = await settings(t, account({ lapsed: ['mint'] }));
  await lapsed.getByRole('button', { name: 'Create a key' }).click();
  await lapsed.evaluate(() => addEventListener('pagehide', () => sessionStorage.setItem('told', JSON.stringify({ events: window.events ?? [], issues: window.issues ?? [] }))));
  const reloaded = lapsed.waitForEvent('load');
  await lapsed.getByRole('button', { name: 'Create key' }).click();
  await reloaded;
  assert.deepEqual(await lapsed.evaluate(() => JSON.parse(sessionStorage.getItem('told'))), { events: [
    { name: 'settings_opened', props: { what: 'key_form' } }, { name: 'api_key_mint', props: { outcome: 'lapsed', door: 'settings' } },
  ], issues: [] });
});

for (const width of [1440, 390, 320]) {
  test(`${width}px: Revoke asks in one alertdialog on the screen, Cancel first; a failure keeps it open with the reason and the focus, a retry that lands takes the key and hands the focus to the next`, async (t) => {
    const fails = ['revoke'];
    const server = account({ fails });
    const page = await settings(t, server, { width, height: 844 });
    const row = rowOf(page, 'Codex on my laptop');
    await row.scrollIntoViewIfNeeded();
    const before = await scrolled(page);
    await row.getByRole('button', { name: 'Revoke Codex on my laptop' }).click();
    const dialog = confirmOf(page, 'Revoke Codex on my laptop?');
    await dialog.waitFor();
    assert.deepEqual({ focus: await page.evaluate(() => document.activeElement.textContent), scrolled: await scrolled(page),
      inView: await dialog.evaluate((card) => { const box = card.getBoundingClientRect(); return box.top >= 0 && box.bottom <= innerHeight; }),
      across: await onScreen(dialog), text: lines(await dialog.innerText()) },
    { focus: 'Cancel', scrolled: before, inView: true, across: { left: true, right: true, act: true },
      text: 'Revoke Codex on my laptop?\nAnything using this key stops working now. This can’t be undone.\nCancel\nRevoke key' });
    if (shots) { mkdirSync(shots, { recursive: true }); await page.screenshot({ path: `${shots}/revoke-confirm-${width}.png` }); }
    await dialog.getByRole('button', { name: 'Revoke key' }).focus();
    await page.keyboard.press('Enter');
    await dialog.getByText('Couldn\'t revoke Codex on my laptop just now. Try again.', { exact: true }).waitFor();
    const afterFailure = await focused(page);
    await page.keyboard.press('Tab');
    assert.deepEqual({ afterFailure, tabbed: await focused(page) },
      { afterFailure: { name: 'Revoke key', inConfirm: true }, tabbed: { name: 'Cancel', inConfirm: true } });
    fails.pop();
    await dialog.getByRole('button', { name: 'Revoke key' }).click();
    await dialog.waitFor({ state: 'detached' });
    await row.waitFor({ state: 'detached' });
    assert.deepEqual(await focused(page), { name: 'Revoke Build server', inConfirm: false });
    assert.deepEqual({ writes: server.state.writes, count: await page.locator('#ai h3').last().innerText(), events: await events(page),
      issues: await page.evaluate(() => (window.issues ?? []).map((issue) => issue.message)) }, {
      writes: ['revoke', 'revoke'], count: 'API keys\n1', issues: ['account-key-revoke'], events: [
        { name: 'settings_confirm', props: { act: 'key_revoke', step: 'opened' } },
        { name: 'api_key_revoke', props: { outcome: 'failed' } },
        { name: 'api_key_revoke', props: { outcome: 'revoked' } },
      ] });
  });
}

test('a tool is revoked behind the same confirm, which Cancel closes and says so, and Connect a tool goes to /app/connect', async (t) => {
  const server = account();
  const page = await settings(t, server);
  await rowOf(page, 'Cursor').getByRole('button', { name: 'Revoke Cursor' }).click();
  await confirmOf(page, 'Revoke Cursor?').getByText('Cursor loses access now. Connect it again any time.', { exact: true }).waitFor();
  await confirmOf(page, 'Revoke Cursor?').getByRole('button', { name: 'Cancel' }).click();
  await rowOf(page, 'Claude').getByRole('button', { name: 'Revoke Claude' }).click();
  await confirmOf(page, 'Revoke Claude?').getByRole('button', { name: 'Revoke', exact: true }).click();
  await rowOf(page, 'Claude').waitFor({ state: 'detached' });
  assert.deepEqual(await focused(page), { name: 'Revoke Cursor', inConfirm: false });
  assert.equal(await page.getByRole('link', { name: 'Connect a tool' }).getAttribute('href'), '/app/connect');
  assert.deepEqual({ writes: server.state.writes, events: await events(page) }, { writes: ['disconnect'], events: [
    { name: 'settings_confirm', props: { act: 'tool_revoke', step: 'opened' } },
    { name: 'settings_confirm', props: { act: 'tool_revoke', step: 'cancelled' } },
    { name: 'settings_confirm', props: { act: 'tool_revoke', step: 'opened' } },
    { name: 'connected_tool_disconnect', props: { outcome: 'disconnected' } },
  ] });
});

test('a tool connected to both products stands twice, each row and its confirm naming the product; one signed in to neither any more says it reaches nothing', async (t) => {
  const server = account();
  const connected = { scope: '', grantedMs: Date.now(), lastUsedMs: null };
  server.state.grants = [
    { ...connected, clientId: 'client-claude-one', name: 'Claude', products: ['roadmap'] },
    { ...connected, clientId: 'client-claude-two', name: 'Claude', products: ['gym'] },
    { ...connected, clientId: 'client-codex', name: 'Codex', products: ['gym'] },
    { ...connected, clientId: 'client-codex-old', name: 'Codex', products: [] },
    { ...connected, clientId: 'client-cursor-laptop', name: 'Cursor', products: ['gym'] },
    { ...connected, clientId: 'client-cursor-desk', name: 'Cursor', products: ['gym'] },
    { ...connected, clientId: 'client-vscode', name: 'Visual Studio Code', products: ['roadmap', 'gym'] },
  ];
  const page = await settings(t, server);
  const tools = page.locator('.wm-settings-row').filter({ has: page.getByRole('button', { name: /^Revoke (?!Codex on|Build)/ }) });
  assert.deepEqual((await tools.allInnerTexts()).map((text) => lines(text).split('\n').slice(0, 2)), [
    ['Claude (Roadmap)', 'roadmaps: read, write, delete · Not used yet'],
    ['Claude (Gym)', 'training log: read, write, delete · Not used yet'],
    ['Codex (Gym)', 'training log: read, write, delete · Not used yet'],
    ['Codex', 'Nothing — this grant reaches no product · Not used yet'],
    ['Cursor', 'training log: read, write, delete · Not used yet'],
    ['Cursor', 'training log: read, write, delete · Not used yet'],
    ['Visual Studio Code', 'roadmaps: read, write, delete · training log: read, write, delete · Not used yet'],
  ]);

  await page.getByRole('button', { name: 'Revoke Claude (Gym)' }).click();
  const confirm = confirmOf(page, 'Revoke Claude (Gym)?');
  await confirm.getByText('Claude (Gym) loses access now. Connect it again any time.', { exact: true }).waitFor();
  await confirm.getByRole('button', { name: 'Revoke', exact: true }).click();
  await page.getByRole('button', { name: 'Revoke Claude', exact: true }).waitFor();
  assert.deepEqual({ claude: await page.getByRole('button', { name: /^Revoke Claude/ }).count(), writes: server.state.writes }, { claude: 1, writes: ['disconnect'] });
});

test('Sessions open in place: this browser first, then the others, each signed out on its own or all together, every one asked first', async (t) => {
  const fails = ['session'];
  const server = account({ fails });
  const page = await settings(t, server);
  await page.getByRole('button', { name: 'Sessions This browser and 2 others' }).click();
  assert.deepEqual(await page.locator('#account .wm-settings-group > *').allInnerTexts().then((rows) => rows.slice(5)), [
    'Sessions\nThis browser and 2 others',
    'Chrome on macOS\nActive now\nThis browser',
    'Other sessions\n2\nSign out everywhere',
    'Safari on iOS\n2h ago\nSign out',
    'Firefox on Windows\n3d ago\nSign out',
  ]);
  if (shots) { mkdirSync(shots, { recursive: true }); await page.locator('#account').screenshot({ path: `${shots}/sessions-open-1440.png` }); }
  await page.getByRole('button', { name: 'Sign out Safari on iOS' }).click();
  const one = confirmOf(page, 'Sign out Safari on iOS?');
  assert.equal(await one.locator('p').first().innerText(), 'That browser signs out now. Anything it hasn’t sent stays on it until you sign in there again.');
  await one.getByRole('button', { name: 'Sign out', exact: true }).click();
  await one.getByText('Couldn\'t sign this device out just now.', { exact: true }).waitFor();
  await one.getByRole('button', { name: 'Cancel' }).click();
  await rowOf(page, 'Safari on iOS').getByText('Couldn\'t sign this device out just now.', { exact: true }).waitFor();
  fails.pop();
  await page.getByRole('button', { name: 'Sign out everywhere' }).click();
  const all = confirmOf(page, 'Sign out 2 other sessions?');
  assert.equal(await all.locator('p').first().innerText(), 'Safari on iOS and Firefox on Windows sign out now. This browser stays signed in.');
  await all.getByRole('button', { name: 'Sign out 2' }).click();
  await all.waitFor({ state: 'detached' });
  await page.getByText('Firefox on Windows', { exact: true }).waitFor({ state: 'detached' });
  assert.deepEqual(await focused(page), { name: 'Sessions This browser', inConfirm: false });
  assert.deepEqual({ writes: server.state.writes, summary: await rowOf(page, 'Sessions').innerText(), events: await events(page) }, {
    writes: ['session', 'everywhere'], summary: 'Sessions\nThis browser', events: [
      { name: 'settings_opened', props: { what: 'sessions' } },
      { name: 'settings_confirm', props: { act: 'session_sign_out', step: 'opened' } },
      { name: 'session_revoke', props: { session: 'other', outcome: 'failed' } },
      { name: 'settings_confirm', props: { act: 'session_sign_out', step: 'cancelled' } },
      { name: 'settings_confirm', props: { act: 'sign_out_everywhere', step: 'opened' } },
      { name: 'sign_out_everywhere', props: { outcome: 'signed_out' } },
    ] });
});

test('Close account asks in a dialog that names what happens and arms only on the account\'s own email', async (t) => {
  const page = await settings(t, account());
  await page.getByRole('button', { name: 'Close account' }).click();
  const dialog = confirmOf(page, 'Close your account?');
  assert.deepEqual(lines(await dialog.locator('.wm-confirm-body').innerText()), [
    'On the server',
    'Every session ends, and every connected tool and API key stops working, now.',
    'Stand-in close together.',
    'Kept for 30 days: signing in within them brings back your roadmaps, journal and training log, and your tools and keys need connecting again. Then deleted for good.',
    'On your devices',
    'This browser removes the account’s copy, changes not yet sent included.',
    'Every other device signs out now.',
    'Export first: Stand-in has an export above.',
    'Type sam@example.com to confirm',
  ].join('\n'));
  if (shots) { mkdirSync(shots, { recursive: true }); await page.screenshot({ path: `${shots}/close-account-1440.png` }); }
  const act = dialog.getByRole('button', { name: 'Close account' });
  assert.equal(await act.isDisabled(), true);
  await dialog.getByLabel('Type sam@example.com to confirm').fill('someone@example.com');
  assert.equal(await act.isDisabled(), true);
  await dialog.getByLabel('Type sam@example.com to confirm').fill('Sam@Example.com');
  for (const [status, line] of [[500, 'Couldn’t finish closing your account on this device. Try again.'],
    [401, 'Your session has ended — sign in again to make this change.']]) {
    await page.evaluate((status) => { window.closeStatus = status; }, status);
    await act.click();
    await dialog.getByText(line, { exact: true }).waitFor();
    assert.deepEqual(await focused(page), { name: 'Close account', inConfirm: true });
  }
  await page.evaluate(() => { window.closeStatus = 0; });
  await act.click();
  await page.waitForFunction(() => (window.closes ?? []).length === 1 && location.hash === '#/');
  assert.deepEqual({ events: await events(page), issues: await page.evaluate(() => window.issues ?? []) }, { events: [
    { name: 'settings_confirm', props: { act: 'close_account', step: 'opened' } },
    { name: 'account_close', props: { outcome: 'failed' } },
    { name: 'account_close', props: { outcome: 'lapsed' } },
    { name: 'account_close', props: { outcome: 'closed' } },
  ], issues: [] });
});

// Close account's field sits in its 13/18 caption, Name's and a new key's in a row: each is 44 px with 16/24 text, the
// type its own whatever the type around it.
test('Close account\'s confirm field is 44 px with 16/24 text inside its caption, as Name\'s and a new key\'s are, at 1440 and 390', async (t) => {
  const page = await settings(t, account());
  await page.getByRole('button', { name: 'Create a key' }).click();
  await page.getByRole('button', { name: 'Close account' }).click();
  const dialog = confirmOf(page, 'Close your account?');
  await dialog.waitFor();
  const field = (input) => input.evaluate((element) => {
    const style = getComputedStyle(element);
    return `${element.parentElement.getBoundingClientRect().height} ${style.fontSize}/${style.lineHeight} ${style.fontWeight}`;
  });
  const drawn = async (width) => {
    await page.setViewportSize({ width, height: 844 });
    return {
      confirm: await field(dialog.locator('input')),
      name: await field(rowOf(page, 'Name').locator('input')),
      key: await field(page.locator('.wm-key-form-field input')),
    };
  };

  const fields = { confirm: '44 16px/24px 400', name: '44 16px/24px 400', key: '44 16px/24px 400' };
  assert.deepEqual({ 1440: await drawn(1440), 390: await drawn(390) }, { 1440: fields, 390: fields });
});

for (const width of [1440, 390]) {
  test(`${width}px: Close account says first what the store goes on charging and where to cancel, then what happens on the server`, async (t) => {
    const active = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/subscriptions/subscription.json', import.meta.url), 'utf8'))
      .examples.find((example) => example.name === 'active').body;
    const subscription = { ...active, governing: { ...active.governing, nextChargeAt: Date.now() + 30 * 86_400_000 } };
    const page = await settings(t, account({ subscription }), { width, height: 900 });
    await page.getByRole('button', { name: 'Close account' }).click();
    const dialog = confirmOf(page, 'Close your account?');
    const charged = await page.evaluate((at) => new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short' }).format(at), subscription.governing.nextChargeAt);
    assert.deepEqual(lines(await dialog.locator('.wm-confirm-body').innerText()).split('\n').slice(0, 4), [
      `Closing your account doesn’t cancel Windmill One. Apple charges $12.00 on ${charged} and keeps renewing until you cancel with Apple.`,
      'Cancel with Apple',
      'On the server',
      'Every session ends, and every connected tool and API key stops working, now.',
    ]);
    assert.equal(await dialog.getByRole('link', { name: 'Cancel with Apple' }).getAttribute('href'), 'https://apps.apple.com/account/subscriptions');
    assert.deepEqual(await onScreen(dialog), { left: true, right: true, act: true });
    assert.deepEqual(await events(page), [
      { name: 'settings_confirm', props: { act: 'close_account', step: 'opened' } },
      { name: 'account_close_store_link_shown', props: { store: 'app_store' } },
    ]);
    if (shots) { mkdirSync(shots, { recursive: true }); await page.screenshot({ path: `${shots}/close-account-charging-${width}.png` }); }
  });
}

for (const width of [390, 320]) {
  test(`${width}px: Close account's dialog stands on the screen, its edges and its act in view`, async (t) => {
    const page = await settings(t, account(), { width, height: 844 });
    await page.getByRole('button', { name: 'Close account' }).click();
    const dialog = confirmOf(page, 'Close your account?');
    await dialog.waitFor();
    assert.deepEqual(await onScreen(dialog), { left: true, right: true, act: true });
    if (shots) { mkdirSync(shots, { recursive: true }); await page.screenshot({ path: `${shots}/close-account-${width}.png` }); }
  });
}

test('390px: Plan\'s sentence takes the row\'s full width under its label, tag and value', async (t) => {
  const subscription = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/subscriptions/subscription.json', import.meta.url), 'utf8'))
    .examples.find((example) => example.name === 'cancelled_access_continues').body;
  const page = await settings(t, account({ subscription }), { width: 390, height: 844 });
  const ends = await page.evaluate((at) => new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short' }).format(at), subscription.governing.currentPeriod.end);

  const plan = rowOf(page, 'Plan');
  await plan.scrollIntoViewIfNeeded();
  const drawn = await plan.evaluate((row) => {
    const box = (part) => row.querySelector(`.wm-settings-${part}`).getBoundingClientRect();
    const label = box('label');
    const sentence = box('description');
    const control = box('control');
    return { sentence: row.querySelector('.wm-settings-description').innerText, fromLabel: Math.round(sentence.left - label.left),
      toControl: Math.round(control.right - sentence.right), underTopLine: sentence.top >= Math.max(label.bottom, control.bottom) };
  });
  assert.deepEqual(drawn, { sentence: `Renewal off · ends ${ends}. Apple won’t charge again.`, fromLabel: 0, toControl: 0, underTopLine: true });
  if (shots) { mkdirSync(shots, { recursive: true }); await plan.screenshot({ path: `${shots}/plan-sentence-390.png` }); }
});

test('Send feedback is the page\'s verb in the head: its dialog stands in view over a scrolled page and asks for no email', async (t) => {
  const page = await settings(t, account());
  await page.getByRole('link', { name: 'Danger' }).click();
  await page.waitForFunction(() => document.querySelector('.wm-room').scrollTop > 400);
  const before = await scrolled(page);
  await page.getByRole('button', { name: 'Send feedback' }).click();
  const dialog = page.getByRole('dialog', { name: 'Send feedback' });
  await dialog.waitFor();
  assert.deepEqual({ scrolled: await scrolled(page), fields: await dialog.locator('input, textarea').count(),
    pressed: await page.getByRole('button', { name: 'Send feedback' }).getAttribute('aria-expanded') },
  { scrolled: before, fields: 1, pressed: 'true' });
  assert.deepEqual((await events(page)).at(-1), { name: 'settings_opened', props: { what: 'feedback' } });
});

test('390px: the jump menu names the section in view at the thumb, opens upward on it, and moves to what it is told', async (t) => {
  const page = await settings(t, account(), { width: 390, height: 844 });
  const dock = page.locator('.wm-settings-jump > button');
  assert.deepEqual({ rail: await page.locator('.wm-settings-rail').isVisible(), label: await dock.innerText(),
    box: await dock.evaluate((button) => { const box = button.getBoundingClientRect(); return { right: innerWidth - Math.round(box.right), bottom: innerHeight - Math.round(box.bottom), height: Math.round(box.height) }; }) },
  { rail: false, label: 'Account', box: { right: 16, bottom: 24, height: 44 } });
  await dock.click();
  const menu = page.getByRole('menu', { name: 'Settings sections' });
  assert.deepEqual({ rows: await menu.getByRole('menuitem').allInnerTexts(), current: await menu.locator('[aria-current="true"]').innerText(),
    focus: await page.evaluate(() => document.activeElement.textContent) },
  { rows: ['Back\nEsc', 'Account', 'Stand-in', 'AI & connections', 'Danger'], current: 'Account', focus: 'Account' });
  if (shots) { mkdirSync(shots, { recursive: true }); await page.screenshot({ path: `${shots}/jump-menu-open-390.png` }); }
  await page.keyboard.press('Escape');
  await menu.waitFor({ state: 'detached' });
  assert.equal(new URL(page.url()).pathname, '/app/settings', 'Escape closes the menu, not the page');
  await dock.click();
  await menu.getByRole('menuitem', { name: 'AI & connections' }).click();
  await page.waitForFunction(() => document.querySelector('.wm-settings-jump > button').textContent === 'AI & connections');
  assert.deepEqual(await events(page), [{ name: 'settings_jump', props: { section: 'ai', door: 'menu' } }]);
});

// Each account write the page makes, once, as a person would: the name, a key, a key's and a tool's revoke, a session's
// sign-out and Sign out everywhere, each asked and answered.
async function writeEach(page) {
  const confirm = async (open, title, act) => {
    await open.click();
    const dialog = confirmOf(page, title);
    await dialog.getByRole('button', { name: act, exact: true }).click();
    await dialog.locator('.wm-confirm-failed').or(dialog).last().waitFor();
    if (await dialog.count()) await dialog.getByRole('button', { name: 'Cancel' }).click();
  };
  await page.getByPlaceholder('Your name').fill('Sam Gold');
  await page.getByRole('button', { name: 'Save' }).click();
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'profile_save'));
  await page.getByRole('button', { name: 'Create a key' }).click();
  await page.getByRole('button', { name: 'Create key' }).click();
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'api_key_mint'));
  await confirm(page.getByRole('button', { name: 'Revoke Codex on my laptop' }), 'Revoke Codex on my laptop?', 'Revoke key');
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'api_key_revoke'));
  await confirm(page.getByRole('button', { name: 'Revoke Claude' }), 'Revoke Claude?', 'Revoke');
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'connected_tool_disconnect'));
  await page.getByRole('button', { name: 'Sessions This browser and 2 others' }).click();
  await confirm(page.getByRole('button', { name: 'Sign out Safari on iOS' }), 'Sign out Safari on iOS?', 'Sign out');
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'session_revoke'));
  const others = await page.locator('#account h3').innerText();
  await confirm(page.getByRole('button', { name: 'Sign out everywhere' }), others.endsWith('2') ? 'Sign out 2 other sessions?' : 'Sign out 1 other session?',
    others.endsWith('2') ? 'Sign out 2' : 'Sign out 1');
  await page.waitForFunction(() => (window.events ?? []).some((event) => event.name === 'sign_out_everywhere'));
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

test('a refusal the person can act on reports nothing to Sentry: a name not taken, a session that has lapsed, which each act tells and says as one', async (t) => {
  const server = account({ refuses: ['profile'], lapsed: ['revoke', 'disconnect', 'session', 'everywhere'] });
  const page = await settings(t, server);
  await page.evaluate(() => {
    window.said = [];
    new MutationObserver(() => {
      for (const line of document.querySelectorAll('.wm-confirm-failed')) if (!window.said.includes(line.textContent)) window.said.push(line.textContent);
    }).observe(document.body, { childList: true, subtree: true });
  });
  await writeEach(page);
  const told = (await events(page)).filter((event) => !event.name.startsWith('settings_'));
  assert.deepEqual({ outcomes: told.map((event) => event.props.outcome), said: await page.evaluate(() => window.said),
    issues: await page.evaluate(() => window.issues ?? []) },
  { outcomes: ['refused', 'minted', 'lapsed', 'lapsed', 'lapsed', 'lapsed'], said: ['Your session has ended — sign in again to make this change.'], issues: [] });
});
