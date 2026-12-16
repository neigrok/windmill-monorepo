// The settings page on each seat: which sections it draws, in the rail's order, and what each section is handed. Signed in it
// is the account's page with every product's section, AI & connections and Danger; signed out over the browser's own copy it
// holds the way to sign in, the products' sections that run on that copy and the browser's AI services; a lapsed session's
// page holds the way to sign in alone; and while the seat is unknown, the title alone.

import test from 'node:test';
import assert from 'node:assert/strict';
import React from 'react';

import { PRODUCTS } from '../../../src/shell/products.js';
import { deviceReplicas } from '../../../src/shell/replicas.js';
import { elementsOf, loadScreen, provideReplicas, renderHook } from '../../products/gym/harness.mjs';
import { navigationBrowser } from '../navigationBrowser.mjs';

// What a column holds, its fragments opened: each child it draws, not what that child draws in turn.
function sectionsOf(children) {
  return React.Children.toArray(children).flatMap((child) => (child.type === React.Fragment ? sectionsOf(child.props.children) : [child]));
}

// The page drawn for `auth` over `replica` (the anon copy, an account's `bound` one, or none while the engine opens): the
// rail's sections, then the column's title and sections, each by what it is and what it was handed.
async function page(t, auth, replica = null) {
  // The page lets go of the window's and the document's listeners before either stand-in is taken away.
  let view = null;
  t.after(() => view?.unmount());
  navigationBrowser(t, { href: '/app/settings' });
  const old = Object.getOwnPropertyDescriptor(globalThis, 'document');
  Object.defineProperty(globalThis, 'document', { configurable: true, value: {
    getElementById: () => null, addEventListener() {}, removeEventListener() {}, body: {},
  } });
  globalThis.cancelAnimationFrame ??= () => {};
  const engine = replica && { observeEngine: () => () => {}, getSnapshot: () => ({ binding: 'b', ...replica }) };
  const replicas = deviceReplicas();
  replicas.seat.publish({ engine, ready: true, signedIn: auth.status === 'signed-in', account: auth.user?.id ?? null });
  provideReplicas(t, replicas);
  const { SettingsPage } = await loadScreen('shell/settings/SettingsPage.jsx');
  t.after(() => { if (old) Object.defineProperty(globalThis, 'document', old); else delete globalThis.document; });
  view = renderHook(t, () => SettingsPage(), { context: auth });
  const all = elementsOf(view.tree);
  const rail = all.find((element) => element.type?.name === 'SectionRail');
  const column = all.find((element) => element.props?.className === 'wm-settings-main');
  return {
    rail: rail ? rail.props.sections.map(({ id, label, danger }) => (danger ? `${id} (${label}, after a hairline)` : `${id} (${label})`)) : [],
    column: sectionsOf(column.props.children).map((element) => {
      if (element.type === 'h1') return `# ${element.props.children}`;
      if (element.type?.name === 'AccountSection') return `Account, ${element.props.seat}`;
      if (element.type === React.Suspense) {
        const section = element.props.children;
        const product = PRODUCTS.find((each) => each.settingsSections?.section === section.type);
        return `${product.id}'s section, as ${section.props.id} "${section.props.title}"`;
      }
      return element.type?.name ?? element.type;
    }),
  };
}

test('signed in, the page is the account\'s: Account, each product\'s one section, AI & connections, then Danger', async (t) => {
  const { rail, column } = await page(t, { status: 'signed-in', user: { id: 'A', name: 'Ada', email: 'ada@example.com' } }, { state: 'bound', account: 'A' });
  assert.deepEqual({ rail, column }, {
    rail: ['account (Account)', 'roadmap (Roadmap)', 'journal (Journal)', 'gym (Gym)', 'ai (AI & connections)', 'danger (Danger, after a hairline)'],
    column: [
      '# Settings',
      'Account, signed-in',
      'roadmap\'s section, as roadmap "Roadmap"',
      'journal\'s section, as journal "Journal"',
      'gym\'s section, as gym "Gym"',
      'AiSection',
      'DangerSection',
    ],
  });
});

test('signed out, the page opens on the browser\'s copy: the way to sign in, the sections that run on it, then its AI services', async (t) => {
  const { rail, column } = await page(t, { status: 'ghost', user: null }, { state: 'anon', account: null });
  assert.deepEqual({ rail, column }, {
    rail: ['account (Account)', 'roadmap (Roadmap)', 'journal (Journal)', 'gym (Gym)', 'ai (AI & connections)'],
    column: [
      '# Settings',
      'Account, browsers-own',
      'roadmap\'s section, as roadmap "Roadmap"',
      'journal\'s section, as journal "Journal"',
      'gym\'s section, as gym "Gym"',
      'SignedOutAiSection',
    ],
  });
});

test('a lapsed session\'s page, signed out over the account\'s copy, holds the way to sign in and no product section', async (t) => {
  assert.deepEqual(await page(t, { status: 'ghost', user: null }, { state: 'bound', account: 'A' }),
    { rail: ['account (Account)'], column: ['# Settings', 'Account, signed-out'] });
});

test('signed out while no copy is drawn yet, the page holds the way to sign in alone too', async (t) => {
  assert.deepEqual(await page(t, { status: 'ghost', user: null }),
    { rail: ['account (Account)'], column: ['# Settings', 'Account, signed-out'] });
});

test('while the seat is unknown the page holds its title alone, and no rail', async (t) => {
  assert.deepEqual(await page(t, { status: 'loading', user: null }), { rail: [], column: ['# Settings'] });
});

test('each product registers one section, its rail mark and whether it runs signed out; the deal names the two with an export', () => {
  assert.deepEqual(PRODUCTS.map(({ id, settingsSections: { icon, exports = false, signedOut } }) => ({ id, icon: icon.displayName, exports, signedOut })), [
    { id: 'roadmap', icon: 'Route', exports: true, signedOut: true },
    { id: 'journal', icon: 'BookOpen', exports: true, signedOut: true },
    { id: 'gym', icon: 'Dumbbell', exports: false, signedOut: true },
  ]);
});
