// The page of the person's roadmaps, grouped by folder, on a device's own copy, signed out with no server in reach, in Chromium: what a person
// does to a folder there lands on the copy, moves the page and is told as `roadmap_folder` steps.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { chromium } from 'playwright';
import { build } from 'vite';
import { beacon, withBrowserErrors } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));

const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { registry } from '/src/products/roadmap/registry.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { YourRoadmaps } from '/src/products/roadmap/identity/YourRoadmaps.jsx';
import '/src/styles/global.css';
const boot = crypto.randomUUID();
const transport = new HttpTransport({ schema: registry.version, base: '/roadmap', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
  socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }), fetch: () => new Promise(() => {}) });
const replicas = new SyncReplicas([new SyncSession({ product: 'roadmap', registry, storeName: new StoreName('roadmap'), base: '/roadmap' })]);
const engine = await replicas.seat.open({ transport, appVersion: '1', telemetry: { event() {}, failure() {} } });
const seeds = sessionStorage.getItem('seeded') ? [] : [['t_5a11000000000001', 'Learn to sail'], ['t_5a11000000000002', 'Learn to row']];
sessionStorage.setItem('seeded', 'yes');
for (const [tree, title] of seeds) {
  await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: tree }]);
  await engine.commit('tree/' + tree, [{ op: 'write', t: 'meta', id: 'meta', f: { title } }], { atomic: true });
  await new Promise((settle) => setTimeout(settle, 20));
}
replicas.seat.publish({ signedIn: false });
window.engine = engine;
createRoot(document.getElementById('root')).render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, React.createElement(YourRoadmaps)));
`;

const plugin = { name: 'your-roadmaps-host', enforce: 'pre',
  resolveId(id) {
    if (id === '/your-roadmaps-entry.js') return '\0your-roadmaps-entry';
    if (id.endsWith('/telemetry/beacon.js')) return '\0your-roadmaps-events';
    if (id.endsWith('/telemetry/sentry.js')) return '\0your-roadmaps-issues';
  },
  load(id) {
    if (id === '\0your-roadmaps-entry') return entry;
    if (id === '\0your-roadmaps-events') return beacon;
    if (id === '\0your-roadmaps-issues') return 'export function captureError(product, operation) { (window.issues ??= []).push(operation); }';
  },
};

const { output } = await build({ configFile: false, root, logLevel: 'silent', mode: 'development', plugins: [plugin],
  build: { write: false, minify: false, sourcemap: false, cssCodeSplit: false, modulePreload: false, target: 'es2022',
    rollupOptions: { input: '/your-roadmaps-entry.js', output: { entryFileNames: 'host-entry.js', inlineDynamicImports: true } } } });
const files = new Map(output.map((file) => ['/' + file.fileName, file.type === 'chunk' ? file.code : file.source]));
const stylesheet = [...files.keys()].find((path) => path.endsWith('.css'));

const http = createServer((request, response) => {
  const { pathname } = new URL(request.url, 'http://localhost');
  if (pathname === '/host') {
    response.writeHead(200, { 'Content-Type': 'text/html' });
    response.end(`<!doctype html><meta name="viewport" content="width=device-width"><link rel="icon" href="data:,"><link rel="stylesheet" href="${stylesheet}"><div id="root"></div><script type="module" src="/host-entry.js"></script>`);
    return;
  }
  const shipped = join(root, 'public', pathname);
  const file = files.get(pathname) ?? (existsSync(shipped) && statSync(shipped).isFile() ? readFileSync(shipped) : null);
  if (!file) { response.writeHead(404); response.end(); return; }
  response.writeHead(200, { 'Content-Type': { js: 'text/javascript', css: 'text/css' }[pathname.split('.').at(-1)] ?? 'application/octet-stream' });
  response.end(file);
});
await new Promise((listening) => http.listen(0, '127.0.0.1', listening));
const browser = await chromium.launch({ headless: true });
after(async () => {
  await browser.close();
  http.close();
});

async function opened({ width = 1440, height = 1000 } = {}) {
  const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(10_000);
  await page.goto(`http://127.0.0.1:${http.address().port}/host#/app/roadmaps`);
  await page.locator('.st-roadmaps-row').nth(1).waitFor();
  return page;
}

// The page as it reads, a line for each head and row, a head by its spoken name, once it reads as `expected`.
async function reads(page, expected) {
  const parts = '.st-folder-fold, .st-folder-none, .st-folder-empty, .st-roadmaps-row-title';
  const read = (selector) => [...document.querySelectorAll(selector)].map((part) => part.getAttribute('aria-label') ?? part.textContent);
  for (let turn = 0; turn < 100 && !isDeepStrictEqual(await page.evaluate(read, parts), expected); turn += 1) await page.waitForTimeout(50);
  assert.deepEqual(await page.evaluate(read, parts), expected);
}

const folderSteps = (page) => page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_folder').map(({ props }) => props));
// The steps told once there are `count` of them: an act is told a beat after the page shows it.
async function toldSteps(page, count) {
  await page.waitForFunction((least) => window.events.filter(({ name }) => name === 'roadmap_folder').length >= least, count);
  return folderSteps(page);
}
// Waits for the focus on the control of that name: an act gives it back once it has landed, a beat after the page shows it.
async function focuses(page, name) {
  const focused = () => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent);
  for (let turn = 0; turn < 100 && await focused() !== name; turn += 1) await page.waitForTimeout(50);
  assert.equal(await focused(), name);
}

test('a folder is made, filled from a row, renamed in place and deleted with its roadmap, and Undo brings both back', async () => {
  const page = await opened();
  try {
    await withBrowserErrors(page, async () => {
      await reads(page, ['Learn to row', 'Learn to sail']);

      await page.getByRole('button', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Water');
      await page.keyboard.press('Enter');
      await reads(page, ['Water, 0 roadmaps', 'Drag a roadmap here', 'No folder 2', 'Learn to row', 'Learn to sail']);

      await page.getByRole('button', { name: 'Move Learn to sail to a folder' }).click();
      await page.getByRole('menuitemradio', { name: 'Water' }).click();
      await reads(page, ['Water, 1 roadmap', 'Learn to sail', 'No folder 1', 'Learn to row']);
      await page.locator('.st-board-toast-message', { hasText: 'Moved to Water' }).waitFor();
      await focuses(page, 'Move Learn to sail to a folder');

      const more = page.locator('.st-folder-more');
      await more.click();
      await page.getByRole('menuitem', { name: 'Rename' }).click();
      await page.getByRole('textbox').fill('On the water');
      await page.keyboard.press('Enter');
      await reads(page, ['On the water, 1 roadmap', 'Learn to sail', 'No folder 1', 'Learn to row']);

      await more.click();
      await page.getByRole('menuitem', { name: /^Delete folder/ }).click();
      const question = page.getByRole('alertdialog', { name: 'Delete On the water and its roadmap?' });
      await question.waitFor();
      await focuses(page, 'Keep');
      await question.getByRole('button', { name: 'Delete 1 roadmap' }).click();
      await reads(page, ['Learn to row']);

      await page.getByRole('button', { name: 'Undo', exact: true }).click();
      await reads(page, ['On the water, 1 roadmap', 'Learn to sail', 'No folder 1', 'Learn to row']);
      assert.deepEqual({ steps: await toldSteps(page, 8), issues: await page.evaluate(() => window.issues ?? []) }, {
        steps: [
          { step: 'create', door: 'page', guide: 'none', place: 'device' },
          { step: 'move', door: 'row', to: 'folder', place: 'device' },
          { step: 'menu', door: 'page' },
          { step: 'rename', door: 'page' },
          { step: 'menu', door: 'page' },
          { step: 'delete_ask', roadmaps: '1', openers: 'none', place: 'device' },
          { step: 'delete', roadmaps: '1', openers: 'none', place: 'device' },
          { step: 'undo', roadmaps: '1', openers: 'none', place: 'device' },
        ],
        issues: [],
      });
    });
  } finally { await page.close(); }
});

test('a row is carried into a folder, a folded one too, and out to No folder, which stands for it where there was none', async () => {
  const page = await opened();
  const row = (title) => page.locator('.st-roadmaps-row', { hasText: title });
  const fold = page.locator('.st-folder-fold');
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Water');
      await page.keyboard.press('Enter');

      await row('Learn to sail').dragTo(page.getByText('Drag a roadmap here'));
      await reads(page, ['Water, 1 roadmap', 'Learn to sail', 'No folder 1', 'Learn to row']);

      await fold.click();
      await row('Learn to row').dragTo(fold);
      await reads(page, ['Water, 2 roadmaps', 'Learn to row', 'Learn to sail']);
      await fold.click();

      await row('Learn to row').hover();
      await page.mouse.down();
      await row('Learn to sail').hover();
      await page.getByText('Drag a roadmap here').hover();
      await page.mouse.up();
      await reads(page, ['Water, 1 roadmap', 'Learn to sail', 'No folder 1', 'Learn to row']);
      await page.locator('.st-board-toast-message', { hasText: 'Moved to No folder' }).waitFor();

      await page.getByRole('button', { name: 'Undo', exact: true }).click();
      await reads(page, ['Water, 2 roadmaps', 'Learn to row', 'Learn to sail']);
      assert.deepEqual((await toldSteps(page, 7)).filter(({ step }) => step.startsWith('move')), [
        { step: 'move', door: 'drag', to: 'folder', place: 'device' },
        { step: 'move', door: 'drag', to: 'folder', place: 'device' },
        { step: 'move', door: 'drag', to: 'none', place: 'device' },
        { step: 'move_undo', door: 'drag', to: 'folder', place: 'device' },
      ]);
      assert.equal(new URL(page.url()).hash, '#/app/roadmaps');
    });
  } finally { await page.close(); }
});

test('on a phone a taken name is refused as it is typed, a fold outlives the page, and Ungroup leaves the roadmaps with an Undo', async () => {
  const page = await opened({ width: 390, height: 844 });
  try {
    await withBrowserErrors(page, async () => {
      const newFolder = page.getByRole('button', { name: 'New folder' });
      await newFolder.click();
      const naming = page.getByRole('dialog', { name: 'New folder' });
      await naming.getByRole('textbox').fill('Water');
      await naming.getByRole('button', { name: 'Create folder' }).click();
      await naming.waitFor({ state: 'detached' });

      await newFolder.click();
      await naming.getByRole('textbox').fill(' water');
      await naming.getByRole('status').getByText('You already have a folder named Water.').waitFor({ state: 'attached' });
      assert.equal(await naming.getByRole('button', { name: 'Create folder' }).isDisabled(), true);
      await naming.getByRole('textbox').fill('');
      await naming.getByRole('button', { name: 'Cancel' }).click();

      await page.getByRole('button', { name: 'Move Learn to row to a folder' }).click();
      await page.getByRole('dialog', { name: 'Move to folder' }).getByRole('menuitemradio', { name: 'Water' }).click();
      await reads(page, ['Water, 1 roadmap', 'Learn to row', 'No folder 1', 'Learn to sail']);
      await page.locator('.st-folder-fold').click();
      assert.equal(await page.locator('.st-folder-fold').getAttribute('aria-expanded'), 'false');
      assert.equal(await page.evaluate(() => JSON.parse(localStorage.getItem('windmill:roadmap:folded')).length), 1);

      const targets = await page.locator('.st-folder-fold, .st-folder-more, .st-roadmaps-move, .st-roadmaps-new').evaluateAll((controls) => controls
        .filter((control) => control.checkVisibility({ visibilityProperty: true })).map((control) => [control.className.split(' ')[0], control.getBoundingClientRect().height >= 44]));
      assert.deepEqual(targets, [['st-folder-fold', true], ['st-folder-more', true], ['st-roadmaps-move', true], ['st-roadmaps-new', true]]);

      await page.locator('.st-folder-more').click();
      await page.getByRole('dialog').getByRole('menuitem', { name: /^Ungroup/ }).click();
      await reads(page, ['Learn to row', 'Learn to sail']);
      await page.locator('.st-board-toast-message', { hasText: 'Water ungrouped' }).waitFor();
      await page.getByRole('button', { name: 'Undo', exact: true }).click();
      await reads(page, ['Water, 1 roadmap', 'Learn to row', 'No folder 1', 'Learn to sail']);
    });
  } finally { await page.close(); }
});

test('a move within a delete’s hold leaves the delete its Undo, which brings the folder back', async () => {
  const page = await opened();
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Land');
      await page.keyboard.press('Enter');
      await page.getByRole('button', { name: 'Move Learn to sail to a folder' }).click();
      await page.getByRole('menuitem', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Water');
      await page.keyboard.press('Enter');
      await reads(page, ['Land, 0 roadmaps', 'Drag a roadmap here', 'Water, 1 roadmap', 'Learn to sail', 'No folder 1', 'Learn to row']);
      await focuses(page, 'Move Learn to sail to a folder');

      await page.locator('.st-folder-more').nth(1).click();
      await page.getByRole('menuitem', { name: /^Delete folder/ }).click();
      await page.getByRole('alertdialog').getByRole('button', { name: 'Delete 1 roadmap' }).click();
      const toast = page.locator('.st-board-toast-message');
      await toast.filter({ hasText: 'Water and its roadmap deleted' }).waitFor();
      await page.getByRole('button', { name: 'Move Learn to row to a folder' }).click();
      await page.getByRole('menuitemradio', { name: 'Land' }).click();
      await reads(page, ['Land, 1 roadmap', 'Learn to row']);
      assert.equal(await toast.textContent(), 'Water and its roadmap deleted');

      await page.getByRole('button', { name: 'Undo', exact: true }).click();
      await reads(page, ['Land, 1 roadmap', 'Learn to row', 'Water, 1 roadmap', 'Learn to sail']);
    });
  } finally { await page.close(); }
});

test('a page loaded again within a delete’s hold, which the engine ends then, offers no Undo', async () => {
  const page = await opened();
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Move Learn to sail to a folder' }).click();
      await page.getByRole('menuitem', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Water');
      await page.keyboard.press('Enter');
      await page.locator('.st-folder-more').click();
      await page.getByRole('menuitem', { name: /^Delete folder/ }).click();
      await page.getByRole('alertdialog').getByRole('button', { name: 'Delete 1 roadmap' }).click();
      await page.locator('.st-board-toast-message', { hasText: 'Water and its roadmap deleted' }).waitFor();

      await page.reload();
      await reads(page, ['Learn to row']);
      await page.waitForTimeout(500);
      assert.deepEqual({ toasts: await page.locator('.st-board-toast').count(), kept: await page.evaluate(() => JSON.stringify(history.state).includes('Water')) },
        { toasts: 0, kept: false });
    });
  } finally { await page.close(); }
});

test('a guide whose folder goes while it is written keeps its draft to copy, and a delete’s question closes with its folder', async () => {
  const page = await opened();
  const gone = (name) => page.evaluate((folder) => {
    const { id } = window.engine.observe('self/roadmap').getSnapshot().drawn.find((record) => record.t === 'folder' && record.f.name[0] === folder);
    return window.engine.commit('self/roadmap', [{ op: 'delete', t: 'folder', id }]);
  }, name);
  try {
    await withBrowserErrors(page, async () => {
      await page.getByRole('button', { name: 'Move Learn to sail to a folder' }).click();
      await page.getByRole('menuitem', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Water');
      await page.keyboard.press('Enter');
      await page.locator('.st-folder-more').click();
      await page.getByRole('menuitem', { name: 'Add guide' }).click();
      await page.getByRole('textbox').fill('Sail on Saturdays.');
      await gone('Water');
      await reads(page, ['Learn to sail', 'Learn to row']);
      const note = page.locator('.st-guide-paper');
      await note.getByRole('alert').getByText('That folder isn’t there any more. Copy your draft to keep it.').waitFor();
      assert.deepEqual({ draft: await note.getByRole('textbox').inputValue(), act: await note.locator('.st-guide-actions button').allTextContents() },
        { draft: 'Sail on Saturdays.', act: ['Cancel', 'Copy draft'] });
      await note.getByRole('button', { name: 'Cancel' }).click();
      await page.getByRole('button', { name: 'Discard' }).click();
      await note.waitFor({ state: 'detached' });

      await page.getByRole('button', { name: 'Move Learn to row to a folder' }).click();
      await page.getByRole('menuitem', { name: 'New folder' }).click();
      await page.getByRole('dialog', { name: 'New folder' }).getByRole('textbox').fill('Land');
      await page.keyboard.press('Enter');
      await page.locator('.st-folder-more').click();
      await page.getByRole('menuitem', { name: /^Delete folder/ }).click();
      await page.getByRole('alertdialog', { name: 'Delete Land and its roadmap?' }).waitFor();
      await gone('Land');
      await page.getByRole('alertdialog').waitFor({ state: 'detached' });
      await reads(page, ['Learn to row', 'Learn to sail']);
      await focuses(page, 'New folder');
    });
  } finally { await page.close(); }
});
