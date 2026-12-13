// The home card on the device's copy, in Chromium: it reads the person's roadmaps from the real browser engine, synced with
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
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { beacon } from './browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const registryJson = readFileSync(new URL('../../../../packages/api-contract/sync/roadmap.registry.json', import.meta.url), 'utf8');
const registry = new Registry(JSON.parse(registryJson));
const SAIL = 't_5a11000000000001';
const ROW = 't_5a11000000000002';

const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Registry } from '${root}../packages/api-contract/sync/reference/core/registry.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { HomeCard } from '/src/products/roadmap/HomeCard.jsx';
import '/src/styles/global.css';
const params = new URLSearchParams(location.search);
const account = params.get('account');
const boot = crypto.randomUUID();
const transport = new HttpTransport({ schema: 13, base: '', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
  socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }),
  fetch: (url, options) => fetch(url, { ...options, headers: { ...options.headers, 'x-fixture-account': account ?? '' } }) });
const registry = new Registry(${registryJson});
const replicas = new SyncReplicas([new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) })]);
// The device's copy opened, with the person's roadmaps on it as the room makes them: the account's sent and taken by the
// server, the browser's own signed out kept unsent.
async function openCopy() {
  const engine = await replicas.seat.open({ transport, appVersion: '1',
    credentials: { clear: async () => {} }, telemetry: { event() {}, failure() {} } });
  if (account && engine.device.activeReplica.meta.state !== 'bound') await engine.signIn(account);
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
createRoot(document.getElementById('root')).render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, React.createElement(HomeCard)));
`;

const auth = `
const account = new URLSearchParams(location.search).get('account');
export const useAuth = () => ({ status: account ? 'signed-in' : 'ghost', user: account ? { name: 'Ada', email: 'ada@example.com' } : null,
  account: account ? { id: account } : null, confirmed: true, lapsed: false, refresh: async () => null, signOut: async () => {} });
`;

const plugin = { name: 'roadmap-resume-host', enforce: 'pre',
  resolveId(id, importer) {
    if (id === '/resume-host-entry.js') return '\0resume-entry';
    const file = id.startsWith('.') && importer && !importer.startsWith('\0') ? resolve(dirname(importer), id) : id;
    if (file.endsWith('/shell/auth/AuthProvider.jsx')) return '\0resume-auth';
    if (file.endsWith('/shell/auth/SignInDoor.jsx')) return '\0resume-signin';
    if (file.endsWith('/telemetry/beacon.js')) return '\0resume-events';
    if (file.endsWith('/telemetry/sentry.js')) return '\0resume-issues';
  },
  load(id) {
    if (id === '\0resume-entry') return entry;
    if (id === '\0resume-auth') return auth;
    if (id === '\0resume-signin') return 'export const useSignInDoor = () => () => {}; export const useSignInDoorHost = () => () => {};';
    if (id === '\0resume-events') return beacon;
    if (id === '\0resume-issues') return 'export function captureError(product, operation) { (window.issues ??= []).push(operation); }';
  },
};

const { output } = await build({ configFile: false, root, logLevel: 'silent', mode: 'development', plugins: [catalogImports(), plugin],
  build: { write: false, minify: false, sourcemap: false, cssCodeSplit: false, modulePreload: false, target: 'es2022',
    rollupOptions: { input: '/resume-host-entry.js', output: { entryFileNames: 'host-entry.js' } } } });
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
  if (url.pathname.startsWith('/v1/sync/')) {
    const account = request.headers['x-fixture-account'] || null;
    const endpoint = url.pathname.slice('/v1/sync/'.length);
    let text = '';
    for await (const chunk of request) text += chunk;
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

// What the home card says once its link reads `link`, in a fresh browser: the card's link and line, with how long ago a
// roadmap was tended said as `recently`. `account` is who is signed in, `plant` the roadmaps the device's copy holds first.
async function offered({ account = null, plant = [], link }) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, reducedMotion: 'reduce' });
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(15000);
    const failures = [];
    page.on('pageerror', (error) => failures.push(error.message));
    const params = new URLSearchParams({ plant: JSON.stringify(plant) });
    if (account) params.set('account', account);
    await page.goto(`${origin}/host?${params}`);
    const recently = (text) => text.replace(/just now|\d+ minutes? ago/, 'recently');
    const card = page.locator('.wm-rhc');
    await card.locator('.wm-rhc-link', { hasText: link }).waitFor();
    return {
      home: [await card.locator('.wm-rhc-link').innerText(), recently(await card.locator('.wm-rhc-body').innerText())],
      failures,
    };
  } finally {
    await context.close();
  }
}

test('signed in, the home card offers the newest of the account’s roadmaps from the device’s copy with every list route refused', async () => {
  state = ServerState.empty({ epoch: 'ep-resume', accounts: { u_owner: { name: 'Owner' } } });
  refused = 0;
  const copy = await offered({ account: 'u_owner', link: 'Resume Learn to row →',
    plant: [[SAIL, 'Learn to sail', ['Choose a course', 'Read the wind', 'Leave the dock'], true], [ROW, 'Learn to row', ['Grip the oars', 'Pull together'], false]] });
  assert.deepEqual({ copy, refused }, { refused: 0, copy: {
    home: ['Resume Learn to row →', 'Learn to row · 0/2 done · last tended recently'],
    failures: [],
  } });
});

test('signed out, the device’s copy offers back the browser’s own roadmap, and asks the server for no list', async () => {
  state = ServerState.empty({ epoch: 'ep-resume-anon', accounts: {} });
  refused = 0;
  const copy = await offered({ link: 'Resume Learn to swim →', plant: [[SAIL, 'Learn to swim', ['Float on your back'], false]] });
  assert.deepEqual({ copy, refused }, { copy: { home: ['Resume Learn to swim →', 'Learn to swim · 0/1 done'], failures: [] }, refused: 0 });
});
