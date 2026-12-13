import test from 'node:test';
import assert from 'node:assert/strict';
import { navigationBrowser } from '../../../shell/navigationBrowser.mjs';
import { browserWith, elementsOf, loadScreen, provideReplicas, renderHook, textOf } from '../../gym/harness.mjs';
import { registry } from '../../../../src/platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../../../../src/platform/sync/session.js';
import { StoreName } from '../../../../src/platform/sync/store.js';

// The birth door over a browser whose copy opened, or could not (`refused`).
function door(t, { status, refused }) {
  const priors = ['window', 'document', 'navigator', 'indexedDB', 'localStorage'].map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  t.after(() => {
    for (const [key, descriptor] of priors) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete globalThis[key];
    }
  });
  browserWith();
  const { localStorage } = window;
  const { browser } = navigationBrowser(t, { href: '/app/roadmap#/app/new', install: false });
  globalThis.window = Object.assign(browser, { localStorage });
  globalThis.window.innerWidth = 1440;
  globalThis.window.matchMedia = () => ({ matches: true, addEventListener() {}, removeEventListener() {} });
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, writable: true, value: globalThis.window.localStorage });

  const session = new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) });
  session.publish({ error: refused });
  provideReplicas(t, new SyncReplicas([session]));

  const holds = { current: 0 };
  return { status, holds, holdDeviceLine: () => { holds.current += 1; return () => { holds.current -= 1; }; } };
}

const said = (view) => elementsOf(view.tree).filter((node) => node.props.role === 'alert').map(textOf);
const fields = (view) => elementsOf(view.tree).filter((node) => node.type === 'input').length;

for (const status of ['ghost', 'signed-in']) {
  test(`${status}: a browser whose copy could not open is told before anyone types, and offers nowhere to type`, async (t) => {
    const context = door(t, { status, refused: true });
    const { NewTreeBirth } = await loadScreen('products/roadmap/paste/NewTreeBirth.jsx');
    const view = renderHook(t, () => NewTreeBirth(), { context });
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(said(view), ['Couldn’t open this device’s saved workReload to try again.']);
    assert.equal(fields(view), 0);
    assert.equal(context.holds.current, 1);
    view.unmount();
    assert.equal(context.holds.current, 0);
  });
}

test('a browser whose copy opened gets the field, signed in or out', async (t) => {
  for (const status of ['ghost', 'signed-in']) {
    const context = door(t, { status, refused: false });
    const { NewTreeBirth } = await loadScreen('products/roadmap/paste/NewTreeBirth.jsx');
    const view = renderHook(t, () => NewTreeBirth(), { context });
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.deepEqual([status, said(view), fields(view), context.holds.current], [status, [], 1, 0]);
    view.unmount();
  }
});
