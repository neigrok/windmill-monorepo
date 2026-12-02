// The settings page on each seat: signed out it opens on the browser's own copy, with the product sections that run on it in
// the page's order, and signed in it is the account's page it has always been. A lapsed session's page, signed out over the
// account's copy, holds a way to sign in alone.

import test from 'node:test';
import assert from 'node:assert/strict';

import { syncSession } from '../../../src/platform/sync/session.js';
import { gymRoutes } from '../../../src/products/gym/routes.js';
import { journalRoutes } from '../../../src/products/journal/routes.js';
import { roadmapRoutes } from '../../../src/products/roadmap/routes.js';
import { elementsOf, loadScreen, renderHook, textOf } from '../../products/gym/harness.mjs';
import { navigationBrowser } from '../navigationBrowser.mjs';

// The page as the reader meets it, top to bottom, inside the one toast host every section speaks through: the heading, each
// line and button, and each section by its name, a product's sections by the registration they come from. `replica` is the copy the tab draws: the anon one, an account's
// (`bound`), or none while the engine opens.
async function page(t, auth, replica = null) {
  navigationBrowser(t, { href: '/app/settings' });
  const engine = replica && { observeEngine: () => () => {}, getSnapshot: () => ({ binding: 'b', ...replica }) };
  t.mock.method(syncSession, 'getSnapshot', () => ({ engine, ready: true, signedIn: auth.status === 'signed-in', account: auth.user?.id ?? null,
    online: true, error: false }));
  const { SettingsPage } = await loadScreen('shell/settings/SettingsPage.jsx');
  const sectionNames = new Map([
    [gymRoutes.settingsSections.main[0], 'gym · Your training log'],
    [roadmapRoutes.settingsSections.main[0], 'roadmap · Reminder'],
    [roadmapRoutes.settingsSections.main[1], 'roadmap · Tending'],
    [roadmapRoutes.settingsSections.data[0], 'roadmap · Your roadmaps'],
    [journalRoutes.settingsSections.data[0], 'journal · Your journal'],
  ]);
  const opened = [];
  const view = renderHook(t, () => SettingsPage({ inShell: true }), { context: { ...auth, open: () => opened.push('door') } });
  assert.equal(view.tree.props.bare, true);
  const read = elementsOf(view.tree.props.children).flatMap((element) => {
    if (element.type === 'h1') return [`# ${textOf(element)}`];
    if (element.type === 'p') return [textOf(element)];
    if (element.props.variant) return [`[${textOf(element.props.children)}] ${element.props.variant} ${element.props.size}`];
    if (element.type?.name === 'ProductSections') {
      return elementsOf(element.type(element.props)).filter((group) => group.props['data-settings-product'])
        .flatMap((group) => group.props.children.map((section) => `${sectionNames.get(section.type) ?? 'an unnamed section'} (in ${group.props['data-settings-product']})`));
    }
    if (typeof element.type === 'function') return [element.type.name];
    return [];
  });
  const signIn = elementsOf(view.tree.props.children).find((element) => element.props.variant === 'primary');
  return { read, signIn: () => { signIn.props.onClick(); return opened; } };
}

test('signed out, the page opens on the browser\'s copy: a way to sign in, then training log, roadmaps and journal', async (t) => {
  const { read, signIn } = await page(t, { status: 'ghost', user: null }, { state: 'anon', account: null });
  assert.deepEqual(read, [
    'SettingsToasts',
    '# Settings',
    'Sign in for your profile, sessions and connected tools.',
    '[Sign in] primary sm',
    'gym · Your training log (in gym)',
    'roadmap · Your roadmaps (in roadmap)',
    'journal · Your journal (in journal)',
  ]);
  assert.deepEqual(signIn(), ['door']);
});

test('signed in, the page is the account\'s: its own sections around every product section, in their zones', async (t) => {
  const { read } = await page(t, { status: 'signed-in', user: { id: 'A', name: 'Ada', email: 'ada@example.com' } }, { state: 'bound', account: 'A' });
  assert.deepEqual(read, [
    'SettingsToasts',
    '# Account settings',
    'ProfileSection',
    'PlanSection',
    'AllowanceSection',
    'roadmap · Reminder (in roadmap)',
    'roadmap · Tending (in roadmap)',
    'gym · Your training log (in gym)',
    'ConnectedToolsSection',
    'ApiKeysSection',
    'SessionsSection',
    'FeedbackSection',
    'roadmap · Your roadmaps (in roadmap)',
    'journal · Your journal (in journal)',
    'CloseAccountSection',
  ]);
});

test('while the seat is unknown the page holds its title alone, the account\'s where this browser last held one', async (t) => {
  assert.deepEqual((await page(t, { status: 'loading', user: null })).read, ['SettingsToasts', '# Settings']);
  assert.deepEqual((await page(t, { status: 'loading', user: { id: 'A', email: 'ada@example.com' } })).read, ['SettingsToasts', '# Account settings']);
});

test('a lapsed session\'s page, signed out over the account\'s copy, holds a way to sign in and no product section', async (t) => {
  const signInAlone = ['SettingsToasts', '# Settings', 'Sign in for your profile, sessions and connected tools.', '[Sign in] primary sm'];
  assert.deepEqual((await page(t, { status: 'ghost', user: null }, { state: 'bound', account: 'A' })).read, signInAlone);
  assert.deepEqual((await page(t, { status: 'ghost', user: null })).read, signInAlone, 'nor while no copy is drawn');
});

// The page opened on a product's sections (`/app/settings#roadmap`) as the document draws them: `drawn` says which groups
// have drawn a section yet. It answers what the page scrolled, and what stopped it.
async function landing(t, { drawn = [], moved = false } = {}) {
  const { browser } = navigationBrowser(t, { href: '/app/settings#roadmap' });
  const scrolled = [];
  let observed = null;
  const group = (product, index) => ({ product, index, get offsetHeight() { return drawn.includes(`${product} ${index}`) ? 40 : 0; },
    scrollIntoView: (options) => scrolled.push([product, index, { ...options }]) });
  const groups = [group('roadmap', 0), group('roadmap', 1), group('gym', 0)];
  globalThis.CSS = { escape: (value) => value };
  globalThis.MutationObserver = class {
    constructor(callback) { observed = { callback, disconnected: false, target: null }; }
    observe(target) { observed.target = target; }
    disconnect() { observed.disconnected = true; }
  };
  const old = Object.getOwnPropertyDescriptor(globalThis, 'document');
  Object.defineProperty(globalThis, 'document', { configurable: true, value: { body: 'the body',
    querySelectorAll: (selector) => groups.filter(({ product }) => selector === `[data-settings-product="${product}"]`) } });
  t.after(() => { if (old) Object.defineProperty(globalThis, 'document', old); else delete globalThis.document; });
  t.mock.method(syncSession, 'getSnapshot', () => ({ engine: null, ready: true, signedIn: true, account: 'A', online: true, error: false }));
  const { SettingsPage } = await loadScreen('shell/settings/SettingsPage.jsx');
  renderHook(t, () => SettingsPage({ inShell: true }), { context: { status: 'signed-in', user: { id: 'A', email: 'ada@example.com' }, open() {} } });
  if (moved) browser.dispatchEvent({ type: 'wheel' });
  return { scrolled, observed, draw: (name) => { drawn.push(name); if (observed && !observed.disconnected) observed.callback(); } };
}

test('an address that names a product opens the page on that product\'s own first section once it has drawn', async (t) => {
  const { scrolled, observed } = await landing(t, { drawn: ['roadmap 0', 'roadmap 1'] });
  assert.deepEqual({ scrolled, observed }, { scrolled: [['roadmap', 0, { block: 'start' }]], observed: null });
});

test('a product\'s own section that draws after its later ones is waited for, landed on once, and a person who moved first is left where they are', async (t) => {
  const waiting = await landing(t, { drawn: ['roadmap 1'] });
  assert.deepEqual({ scrolled: waiting.scrolled, target: waiting.observed.target }, { scrolled: [], target: 'the body' }, 'its export drew first');
  waiting.draw('gym 0');
  assert.deepEqual(waiting.scrolled, [], 'another product\'s section is no landing');
  waiting.draw('roadmap 0');
  waiting.draw('roadmap 0');
  assert.deepEqual({ scrolled: waiting.scrolled, stopped: waiting.observed.disconnected }, { scrolled: [['roadmap', 0, { block: 'start' }]], stopped: true });

  const moved = await landing(t, { moved: true });
  assert.equal(moved.observed.disconnected, true);
  moved.draw('roadmap 0');
  assert.deepEqual(moved.scrolled, []);
});

test('where a product\'s own section never draws, the page lands on its first drawn one after two seconds, and stops', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const waiting = await landing(t, { drawn: ['roadmap 1'] });
  t.mock.timers.tick(1999);
  assert.deepEqual(waiting.scrolled, []);
  t.mock.timers.tick(1);
  assert.deepEqual({ scrolled: waiting.scrolled, stopped: waiting.observed.disconnected }, { scrolled: [['roadmap', 1, { block: 'start' }]], stopped: true });
});
