// Your roadmaps and the bare roadmap door on a device's copy that opens late, in Chromium: the copy opens past
// `FIRST_COPY_MS`, signed out with the browser's own roadmaps on it, and each door keeps its loading face until then and
// lists the person's roadmaps, or goes to the newest, once it opens.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { join, extname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';
import { beacon } from '../browserFixture.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const registryJson = readFileSync(new URL('../../../../../packages/api-contract/sync/roadmap.registry.json', import.meta.url), 'utf8');
const SAIL = 't_5a11000000000001';
const ROW = 't_5a11000000000002';
const LATE_MS = 11_000;

const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Registry } from '${root}../packages/api-contract/sync/reference/core/registry.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { SkillTreeApp } from '/src/products/roadmap/SkillTreeApp.jsx';
import { YourRoadmaps } from '/src/products/roadmap/identity/YourRoadmaps.jsx';
import '/src/styles/global.css';
const params = new URLSearchParams(location.search);
const boot = crypto.randomUUID();
const transport = new HttpTransport({ schema: 13, base: '', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
  socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }), fetch });
const registry = new Registry(${registryJson});
const replicas = new SyncReplicas([new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) })]);
// The device's copy, opened ${LATE_MS} ms after the door, signed out, with the browser's own roadmaps on it.
async function openCopy() {
  await new Promise((later) => setTimeout(later, ${LATE_MS}));
  const engine = await replicas.seat.open({ transport, appVersion: '1',
    credentials: { clear: async () => {} }, telemetry: { event() {}, failure() {} } });
  for (const [tree, title] of [['${SAIL}', 'Learn to sail'], ['${ROW}', 'Learn to row']]) {
    await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: tree }]);
    await engine.commit('tree/' + tree, [{ op: 'write', t: 'meta', id: 'meta', f: { title } },
      { op: 'create', t: 'node', id: 's0', f: { label: 'Begin', ord: 'a0' } }], { atomic: true });
    await new Promise((settle) => setTimeout(settle, 20));
  }
  window.copyOpened = true;
  replicas.seat.publish({ signedIn: false });
}
openCopy();
const door = params.get('door') === 'bare' ? React.createElement(SkillTreeApp, { replica: true }) : React.createElement(YourRoadmaps);
createRoot(document.getElementById('root')).render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, door));
`;

const plugin = { name: 'roadmap-doors-host', enforce: 'pre',
  resolveId(id) {
    if (id === '/doors-host-entry.js') return '\0doors-entry';
    if (id.endsWith('/telemetry/beacon.js')) return '\0doors-events';
    if (id.endsWith('/telemetry/sentry.js')) return '\0doors-issues';
  },
  load(id) {
    if (id === '\0doors-entry') return entry;
    if (id === '\0doors-events') return beacon;
    if (id === '\0doors-issues') return 'export function captureError(product, operation) { (window.issues ??= []).push(operation); }';
  },
};

const { output } = await build({ configFile: false, root, logLevel: 'silent', mode: 'development', plugins: [plugin],
  build: { write: false, minify: false, sourcemap: false, cssCodeSplit: false, modulePreload: false, target: 'es2022',
    rollupOptions: { input: '/doors-host-entry.js', output: { entryFileNames: 'host-entry.js', inlineDynamicImports: true } } } });
const files = new Map(output.map((file) => ['/' + file.fileName, file.type === 'chunk' ? file.code : file.source]));
const stylesheet = [...files.keys()].find((path) => path.endsWith('.css'));

const http = createServer((request, response) => {
  const url = new URL(request.url, 'http://localhost');
  if (url.pathname.startsWith('/v1/')) {
    response.writeHead(404, { 'Content-Type': 'application/json' });
    response.end('{}');
    return;
  }
  if (url.pathname === '/host') {
    response.writeHead(200, { 'Content-Type': 'text/html' });
    response.end(`<!doctype html><meta name="viewport" content="width=device-width"><link rel="stylesheet" href="${stylesheet}"><div id="root"></div><script type="module" src="/host-entry.js"></script>`);
    return;
  }
  const file = files.get(url.pathname) ?? (() => {
    const path = join(root, 'public', url.pathname);
    return existsSync(path) && statSync(path).isFile() ? readFileSync(path) : null;
  })();
  if (!file) { response.writeHead(404); response.end(); return; }
  response.writeHead(200, { 'Content-Type': { '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.svg': 'image/svg+xml' }[extname(url.pathname)] ?? 'application/octet-stream' });
  response.end(file);
});
await new Promise((listening) => http.listen(0, '127.0.0.1', listening));
const origin = `http://127.0.0.1:${http.address().port}`;
const browser = await chromium.launch({ headless: true });
after(async () => {
  await browser.close();
  http.close();
});

// A fresh browser on the door, `door` `bare` for `#/app` with no roadmap named, else Your roadmaps.
async function opened(door) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: 'reduce' });
  const page = await context.newPage();
  page.setDefaultTimeout(30_000);
  const failures = [];
  page.on('pageerror', (error) => failures.push(error.message));
  await page.goto(`${origin}/host?door=${door}#/app`);
  return { context, page, failures };
}

test('Your roadmaps keeps its title alone while the device’s copy has not opened past its bound, telling why, and lists the roadmaps once it opens', async () => {
  const { context, page, failures } = await opened('roadmaps');
  try {
    await page.waitForTimeout(10_500);
    const waiting = { opened: await page.evaluate(() => window.copyOpened === true), title: await page.locator('.st-roadmaps-title').innerText(),
      rows: await page.locator('.st-roadmaps-row').count() };
    await page.locator('.st-roadmaps-row').nth(1).waitFor();
    assert.deepEqual({ waiting, rows: await page.locator('.st-roadmaps-row-title').allInnerTexts(), failures,
      events: await page.evaluate(() => window.events.map(({ name, props }) => [name, props])) }, {
      waiting: { opened: false, title: 'Your roadmaps', rows: 0 },
      rows: ['Learn to row', 'Learn to sail'],
      failures: [],
      events: [['roadmap_load', { outcome: 'unopened' }], ['roadmap_your_roadmaps', { step: 'shown', count: '2-5' }]],
    });
  } finally {
    await context.close();
  }
});

test('the bare roadmap door stays while the device’s copy has not opened past its bound, telling why, and goes to the newest roadmap once it opens, in place of its own entry', async () => {
  const { context, page, failures } = await opened('bare');
  try {
    await page.waitForTimeout(10_500);
    const entries = await page.evaluate(() => history.length);
    const waiting = { opened: await page.evaluate(() => window.copyOpened === true), hash: new URL(page.url()).hash };
    await page.waitForURL((url) => url.hash !== '#/app');
    assert.deepEqual({ waiting, hash: new URL(page.url()).hash, added: await page.evaluate(() => history.length) - entries, failures,
      events: await page.evaluate(() => window.events.map(({ name, props }) => [name, props])) }, {
      waiting: { opened: false, hash: '#/app' },
      hash: `#/app/${ROW}`,
      added: 0,
      failures: [],
      events: [['roadmap_load', { outcome: 'unopened' }]],
    });
  } finally {
    await context.close();
  }
});
