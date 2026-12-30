// Roadmap's row on Home over the device's copy, in Chromium: it reads what to do next from the real browser engine, synced with
// the JavaScript reference server under roadmap's binding, while every `/v1/trees` route answers 410 as it does in
// production (§7).

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';
import { registry } from '../../../src/products/roadmap/registry.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { beacon } from './browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';
import { receivedText } from '../../receivedText.mjs';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const SAIL = 't_5a11000000000001';
const ROW = 't_5a11000000000002';

const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { registry } from '/src/products/roadmap/registry.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { signIn } from '/test/platform/sync/signIn.js';
import { HomeRow } from '/src/products/roadmap/HomeRow.jsx';
import '/src/styles/global.css';
const params = new URLSearchParams(location.search);
const account = params.get('account');
const boot = crypto.randomUUID();
const transport = new HttpTransport({ schema: registry.version, base: '/roadmap', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
  socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }),
  fetch: (url, options) => fetch(url, { ...options, headers: { ...options.headers, 'x-fixture-account': account ?? '' } }) });
const replicas = new SyncReplicas([new SyncSession({ product: 'roadmap', registry, storeName: new StoreName('roadmap'), base: '/roadmap' })]);
// The device's copy opened, with the person's roadmaps on it as the room makes them: the account's sent and taken by the
// server, the browser's own signed out kept unsent.
async function openCopy() {
  const engine = await replicas.seat.open({ transport, appVersion: '1',
    telemetry: { event() {}, failure() {} } });
  if (account && engine.device.activeReplica.meta.state !== 'bound') await signIn(engine, account);
  replicas.seat.publish({ signedIn: Boolean(account) });
  for (const [tree, title, steps, done] of JSON.parse(params.get('plant') ?? '[]')) {
    await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: tree }]);
    await engine.commit('tree/' + tree, [{ op: 'write', t: 'meta', id: 'meta', f: { title } },
      ...steps.map((label, index) => ({ op: 'create', t: 'node', id: 's' + index, f: { label, ord: 'a' + index } }))], { atomic: true });
    if (done) await engine.commit('self/overlay/' + tree, [{ op: 'write', t: 'progress', id: 's0', f: { mark: { status: 'complete', outOfOrder: false } } }]);
    for (let turn = 0; account && (engine.device.activeReplica.outbox.some((each) => each.state !== 'acked') || !engine.device.activeReplica.confirmedRows('tree/' + tree).length); turn++) {
      if (turn === 200) throw new Error('the roadmap never settled');
      await new Promise((settle) => setTimeout(settle, 50));
    }
    await new Promise((settle) => setTimeout(settle, 20));
  }
}
await openCopy();
createRoot(document.getElementById('root')).render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, React.createElement('ul', null, React.createElement(HomeRow))));
`;

const plugin = { name: 'roadmap-home-row-host', enforce: 'pre',
  resolveId(id, importer) {
    if (id === '/home-row-host-entry.js') return '\0home-row-entry';
    const file = id.startsWith('.') && importer && !importer.startsWith('\0') ? resolve(dirname(importer), id) : id;
    if (file.endsWith('/telemetry/beacon.js')) return '\0home-row-events';
    if (file.endsWith('/telemetry/sentry.js')) return '\0home-row-issues';
  },
  load(id) {
    if (id === '\0home-row-entry') return entry;
    if (id === '\0home-row-events') return beacon;
    if (id === '\0home-row-issues') return 'export function captureError(product, operation) { (window.issues ??= []).push(operation); }';
  },
};

const { output } = await build({ configFile: false, root, logLevel: 'silent', mode: 'development', plugins: [catalogImports(), plugin],
  build: { write: false, minify: false, sourcemap: false, cssCodeSplit: false, modulePreload: false, target: 'es2022',
    rollupOptions: { input: '/home-row-host-entry.js', output: { entryFileNames: 'host-entry.js' } } } });
const files = new Map(output.map((file) => ['/' + file.fileName, file.type === 'chunk' ? file.code : file.source]));
const stylesheet = [...files.keys()].find((path) => path.endsWith('.css'));

// The model server: roadmap's records as the engine's reference server keeps them, and every `/v1/trees` route answering
// 410, counted.
let state = null;
let refused = 0;
const product = new RoadmapProduct();
const http = createServer(async (request, response) => {
  const url = new URL(request.url, 'http://localhost');
  const json = (status, body) => { response.writeHead(status, { 'Content-Type': 'application/json' }); response.end(JSON.stringify(body)); };
  if (url.pathname.startsWith('/roadmap/v1/sync/')) {
    const account = request.headers['x-fixture-account'] || null;
    const endpoint = url.pathname.slice('/roadmap/v1/sync/'.length);
    const text = await receivedText(request);
    if (text === null) return;
    const serverNow = Date.now();
    if (endpoint === 'hello') {
      const answer = hello({ state, registry, account, serverTime: serverNow });
      return json(answer.status, answer.body);
    }
    const out = (endpoint === 'push' ? push : pull)({ state, registry, product, account, request: JSON.parse(text), serverNow });
    state = out.state;
    return json(out.response.status, out.response.body);
  }
  if (url.pathname.startsWith('/v1/trees')) {
    refused += 1;
    return json(410, { code: 'client-update-required' });
  }
  if (url.pathname.startsWith('/v1/')) return json(200, {});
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

// What the row says and where it goes, once it says `line`, in a fresh browser. `account` is who is signed in, `plant` the
// roadmaps the device's copy holds first.
async function offered({ account = null, plant = [], line }) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: 'reduce' });
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    const failures = [];
    page.on('pageerror', (error) => failures.push(error.message));
    const params = new URLSearchParams({ plant: JSON.stringify(plant) });
    if (account) params.set('account', account);
    await page.goto(`${origin}/host?${params}`);
    const door = page.getByRole('link', { name: line });
    await door.waitFor();
    return { door: [await door.innerText(), await door.getAttribute('href')], failures };
  } finally {
    await context.close();
  }
}

test('signed in, the row goes to the next step of the account’s roadmap that changed last, from the device’s copy with every list route refused', async () => {
  state = ServerState.empty({ epoch: 'ep-home', accounts: { u_owner: { name: 'Owner' } } });
  refused = 0;
  const row = await offered({ account: 'u_owner', line: 'Pull together',
    plant: [[SAIL, 'Learn to sail', ['Choose a course', 'Read the wind'], false], [ROW, 'Learn to row', ['Grip the oars', 'Pull together'], true]] });
  assert.deepEqual({ row, refused }, { row: { door: ['Pull together\nLearn to row · 1 of 2', `#/app/${ROW}?step=s1`], failures: [] }, refused: 0 });
});

test('signed out, the row reads the browser’s own roadmap and asks the server for no list, and starts one where there is none', async () => {
  state = ServerState.empty({ epoch: 'ep-home-anon', accounts: {} });
  refused = 0;
  const done = await offered({ line: '1 step done', plant: [[SAIL, 'Learn to swim', ['Float on your back'], true]] });
  const none = await offered({ line: 'Start your tree' });
  assert.deepEqual({ done, none, refused }, {
    done: { door: ['1 step done\nLearn to swim', `#/app/${SAIL}`], failures: [] },
    none: { door: ['Start your tree\nRoadmap', '#/app/start'], failures: [] },
    refused: 0,
  });
});
