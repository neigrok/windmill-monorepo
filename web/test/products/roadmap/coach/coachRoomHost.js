// The host of Roadmap Coach's screens for their browser tests: the roadmap room on the device's copy, reached through
// roadmap's own route table inside the Shell's frame, the real browser engine syncing with the JavaScript reference
// server under roadmap's binding, and a played AI service. The roadmap is the boards' fixture, Learn to sail: eight
// steps, three of them done.
//   /room?account=u_owner|u_reader   who is signed in; none is the signed-out browser
//   &seed       plants Learn to sail in the engine's replica as the page opens (an account's syncs before the room mounts)
//   &theme=dark|light  &offline
//   &coach=unasked  leaves Coach as a browser that never answered its ask holds it; else Coach is on, as this browser's
//               answer, and the shell's ask stands over the page when a question raises it
// A played turn about a roadmap first reads it whole, as the model does, then plays the test's rounds; a turn whose first
// round is the service's failure reads nothing. A test plays the AI service through `window.aiRounds`: each round `{ text }` or `{ chunks }` streams an answer;
// `{ calls: [{ name, input }] }` asks for abilities; `{ failure }` answers the service's failure. `pause` holds a round
// until `window.aiResume()`, an answer after its first chunk and a round of calls before it answers.
// `window.aiAllowance` is what the allowance read answers. A proposal's picture (`ProposalPreview`) throws as it is built
// while `window.previewThrows` is set.

import { createServer } from 'node:http';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';
import { CONSTANTS } from '../../../../../packages/api-contract/sync/reference/core/constants.js';
import { Registry } from '../../../../../packages/api-contract/sync/reference/core/registry.js';
import { ServerState } from '../../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../../packages/api-contract/sync/reference/server/push.js';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { ended, okAllowance } from '../../../platform/agent/playedAi.js';
import { beacon, learnToSailNodes } from '../browserFixture.js';
import { scene } from '../skillTreeViewHost.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const registryJson = readFileSync(new URL('../../../../../packages/api-contract/sync/roadmap.registry.json', import.meta.url), 'utf8');
const registry = new Registry(JSON.parse(registryJson));

export const TREE = 't_5a11000000000001';
export const DONE = ['course', 'parts', 'rig'];
const KINDS = [['build', 'terracotta', 'Build', 'Things you make', 'a0'], ['learn', 'olive', 'Learn', 'Things you figure out', 'a1'],
  ['milestone', 'gold', 'Milestone', 'Moments that matter', 'a2'], ['explore', 'sky', 'Sky', 'Things you watch', 'a3']];
const DESCRIPTIONS = { course: 'Book a beginner course with time on the water.', parts: 'Identify the mast, boom, hull and rudder.',
  rig: 'Set the sails and check the boat before launch.', bowline: 'Tie a secure loop that is easy to undo.', wind: 'Learn to spot shifts in wind direction.',
  dock: 'Cast off safely and steer clear of the dock.', triangle: 'Practise reaching, tacking and returning to start.', solo: 'Plan and sail a short route on your own.' };

const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Registry } from '${root}../packages/api-contract/sync/reference/core/registry.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { roadmapRoutes } from '/src/products/roadmap/routes.js';
import { roadmapCoachOf } from '/src/products/roadmap/coach/roadmapCoach.js';
import { pageAiServices, StoredCopyOut } from '/src/platform/ai-services/aiServices.js';
import { DeviceCopy } from '/src/platform/ai-services/answers.js';
import { API_BASE } from '/src/shell/apiBase.js';
import { AiServiceAskHost } from '/src/shell/ai-services/AiServiceAskHost.jsx';
import { readNavigation, subscribeNavigation } from '/src/shell/navigation.js';
import { RoomActions, useRoomActions } from '/src/shell/roomActions.jsx';
import { ProductSessions } from '/src/shell/ProductSessions.jsx';
import { StepDraftProvider, StepDraftNotice } from '/src/products/roadmap/step/StepDraftProvider.jsx';
import { DocumentDataScope } from '/src/shell/auth/accountChange.js';
import { stepDraftSession } from '/src/products/roadmap/step/StepDraftSession.js';
import '/src/styles/global.css';
import '/src/shell/page-frame.css';
import '/src/shell/chrome/chrome.css';
const params = new URLSearchParams(location.search);
const account = params.get('account');
const theme = params.get('theme') ?? 'dark';
// The app's boot stamps the theme on the document, which a sheet hosted on its body wears.
document.documentElement.dataset.theme = theme;
document.documentElement.dataset.brand = 'roadmap';
const tree = ${JSON.stringify(TREE)};
Object.assign(window, { events: [], issues: [], syncFailures: [], signIns: 0, aiRounds: [], aiAsked: [] });
let online = !params.has('offline');
Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => online });
window.connect = (state) => {
  online = state;
  window.dispatchEvent(new Event(state ? 'online' : 'offline'));
};
// The page's answers are this browser's: no account is signed in to them, so a question asks or goes on at once.
if (params.get('coach') !== 'unasked') {
  const { copy } = DeviceCopy.empty().answered('coach', 'on', Date.now(), null);
  localStorage.setItem('windmill:ai-services', JSON.stringify(new StoredCopyOut(copy)));
}
pageAiServices(API_BASE).signedInAs(null);
const boot = crypto.randomUUID();
const transport = new HttpTransport({ schema: 13, base: '', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
  socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }),
  fetch: (url, options) => (online ? fetch(url, { ...options, headers: { ...options.headers, 'x-fixture-account': account ?? '' } })
    : Promise.reject(new TypeError('Failed to fetch'))) });
const registry = new Registry(${registryJson});
const replicas = new SyncReplicas([new SyncSession({ registry, storeName: StoreName.shared(), base: '', products: Object.keys(registry.products) })]);
const engine = await replicas.seat.open({ transport, appVersion: '1',
  credentials: { clear: async () => {} }, telemetry: { event() {}, failure(operation) { window.syncFailures.push(operation); } } });
window.engine = engine;
// The page's Coach, for a test to ask of it what no screen starts and to put it in a state no played round reaches.
window.pageCoach = () => roadmapCoachOf(engine);
if (account && engine.device.activeReplica.meta.state !== 'bound') await engine.signIn(account);
replicas.seat.publish({ signedIn: Boolean(account) });
if (params.has('seed')) {
  const steps = ${JSON.stringify(learnToSailNodes.map((step, at) => ({ ...step, description: DESCRIPTIONS[step.id], ord: `a${at}` })))};
  await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: tree }]);
  await engine.commit('tree/' + tree, [
    { op: 'write', t: 'meta', id: 'meta', f: { title: 'Learn to sail', visibility: 'public' } },
    ...${JSON.stringify(KINDS)}.map(([id, hue, label, description, ord]) => ({ op: 'create', t: 'kind', id, f: { hue, label, description, ord } })),
    ...steps.map(({ id, label, color, description, ord }) => ({ op: 'create', t: 'node', id, f: { label, color, description, ord } })),
    ...steps.flatMap(({ id, prerequisites }) => prerequisites.map((from) => ({ op: 'put', t: 'edge', id: [from, id] }))),
  ], { atomic: true });
  await engine.commit('self/overlay/' + tree, ${JSON.stringify(DONE)}.map((id) => ({ op: 'write', t: 'progress', id, f: { mark: { status: 'complete', outOfOrder: false } } })));
  for (let turn = 0; account && (engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked') || !engine.device.activeReplica.confirmedRows('tree/' + tree).length); turn++) {
    if (turn === 400) throw new Error('the seed never settled');
    await new Promise((settle) => setTimeout(settle, 50));
  }
}
const scope = new DocumentDataScope({ invalidate: () => stepDraftSession(document, { create: false })?.invalidate() });
scope.reconcile([engine]);
// The Shell's head as far as Coach meets it: the room's verbs, its ✦ among them, published through the head's lease.
function Head() {
  const actions = useRoomActions();
  return React.createElement('header', { className: 'wm-head' + (actions.length ? ' wm-head--actions' : '') },
    React.createElement('span', null), React.createElement('span', null),
    React.createElement('div', { className: 'wm-head-end' }, actions.length > 0 && React.createElement(RoomActions, { actions })));
}
function Room() {
  const [location, setLocation] = React.useState(readNavigation);
  React.useEffect(() => subscribeNavigation(() => setLocation(readNavigation())), []);
  const route = roadmapRoutes.render(location);
  return React.createElement(React.Suspense, { fallback: null }, React.createElement(route.Component, route.props));
}
createRoot(document.getElementById('root')).render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, React.createElement(ProductSessions, {
  dataScope: scope.read, products: [{ session: { Provider: StepDraftProvider, Notice: StepDraftNotice } }],
}, React.createElement('div', { className: 'wm-page-frame wm-shell', 'data-brand': 'roadmap', 'data-theme': theme },
  React.createElement(Head),
  React.createElement('div', { className: 'wm-page-content wm-room' }, React.createElement('main', { className: 'wm-room-content' }, React.createElement(Room))),
  React.createElement(AiServiceAskHost)))));
window.mounted = true;
`;

const auth = `
const account = new URLSearchParams(location.search).get('account');
export const useAuth = () => ({ status: account ? 'signed-in' : 'ghost', user: account ? { name: 'Ada' } : null,
  account: account ? { id: account } : null, confirmed: true, lapsed: false, refresh: async () => null });
`;

// The AI client a page's Coach asks, played: it keeps the transport it was built on, so a test reads the seat and the
// installation the page gave it, and what each round was offered.
const playedAi = `
const ended = ${ended};
let calls = 0;
export class AiClient {
  constructor({ transport }) { this.transport = transport; window.aiClient = this; }
  connected() { return true; }
  clearPass() {}
  async allowance() { return window.aiAllowance ?? ${JSON.stringify(okAllowance)}; }
  async text({ onText, request, pictures }) {
    const about = request.messages.length === 1 && request.messages[0].parts.map(({ text }) => /^This conversation is about: (.*)$/.exec(text ?? '')).find(Boolean);
    if (about && !window.aiRounds[0]?.failure) {
      return ended('tool_calls', [{ toolCall: { id: 'toolu_' + (calls += 1), name: 'get_tree', input: { treeId: JSON.parse(about[1]).roadmap.id } } }]);
    }
    window.aiAsked.push({ tools: request.tools.map((tool) => tool.name), pictures: pictures?.length ?? 0 });
    const round = window.aiRounds.shift();
    if (!round) throw new Error('no round left to play');
    if (round.failure) return { failure: round.failure };
    const paused = () => new Promise((resume) => { window.aiResume = resume; });
    if (round.calls) {
      if (round.pause) await paused();
      return ended('tool_calls', round.calls.map((call) => ({ toolCall: { id: 'toolu_' + (calls += 1), name: call.name, input: call.input } })));
    }
    const chunks = round.chunks ?? [round.text];
    for (const [at, chunk] of chunks.entries()) {
      await onText?.(chunk);
      if (round.pause && at === 0) await paused();
    }
    return ended('completed', [{ text: chunks.join('') }]);
  }
  async result() { throw new Error('no result to play'); }
}
`;

// What a test does on a page of the host: it plays the AI service's next rounds, asks in Coach's field, reads the
// conversation's log, and waits for the turn the page runs to end.
export const play = (page, ...rounds) => page.evaluate((played) => { window.aiRounds.push(...played); }, rounds);
export const ask = async (page, question) => {
  await page.locator('.st-coach-input').fill(question);
  await page.keyboard.press('Enter');
};
export const log = (page) => page.locator('.st-coach-log > li').evaluateAll((messages) => messages.map((message) => message.innerText.replace(/\n+/g, ' | ')));
export const settled = (page) => page.waitForFunction(() => window.pageCoach().getSnapshot().turn === null);
// The events a page told whose names start with `prefix`, each with its properties.
export const told = (page, prefix) => page.evaluate((start) => window.events.filter(({ name }) => name.startsWith(start))
  .map(({ name, props }) => (props ? `${name} ${JSON.stringify(props)}` : name)), prefix);

export const DESK = { viewport: { width: 1440, height: 960 }, reducedMotion: 'reduce', timezoneId: 'UTC' };
export const PHONE = { viewport: { width: 390, height: 844 }, reducedMotion: 'reduce', hasTouch: true, timezoneId: 'UTC' };

const preview = `
import { ProposalPreview as Built } from '${root}src/products/roadmap/coach/proposal/ProposalPreview.js';
export class ProposalPreview extends Built {
  constructor(given) {
    if (window.previewThrows) throw new Error('the layout threw');
    super(given);
  }
}
`;

// `realScene` keeps the room's own WebGL scene in place of the recording stand-in.
const pluginFor = (realScene) => ({ name: 'roadmap-coach-room-host', enforce: 'pre',
  resolveId(id, importer) {
    if (id === '/coach-room-entry.js') return '\0coach-room-entry';
    if (id.endsWith('/ProposalPreview.js') && importer?.endsWith('/useRoomProposals.jsx')) return '\0coach-room-preview';
    if (!realScene && id.endsWith('/scene/SkillTreeScene.js')) return '\0coach-room-scene';
    if (id.endsWith('/shell/auth/AuthProvider.jsx')) return '\0coach-room-auth';
    if (id.endsWith('/shell/auth/SignInDoor.jsx')) return '\0coach-room-signin';
    if (id.endsWith('/telemetry/beacon.js')) return '\0coach-room-events';
    if (id.endsWith('/telemetry/sentry.js')) return '\0coach-room-issues';
    if (id.endsWith('/platform/ai/client.js')) return '\0coach-room-ai';
  },
  load(id) {
    if (id === '\0coach-room-entry') return entry;
    if (id === '\0coach-room-scene') return scene;
    if (id === '\0coach-room-preview') return preview;
    if (id === '\0coach-room-auth') return auth;
    if (id === '\0coach-room-signin') return 'export const useSignInDoor = () => () => { window.signIns += 1; }; export const useSignInDoorHost = () => () => {};';
    if (id === '\0coach-room-events') return beacon;
    if (id === '\0coach-room-issues') return 'export function captureError(product, operation) { window.issues.push(operation); }';
    if (id === '\0coach-room-ai') return playedAi;
  },
});

// One build of the host, the model server over it and one headless Chromium; `stop()` ends them. With `realScene` the
// Graph is the room's own, drawn by SwiftShader where headless Chromium has no GPU.
export async function startCoachRoom({ realScene = false } = {}) {
  const { output } = await build({ configFile: false, root, logLevel: 'silent', mode: 'development', plugins: [catalogImports(), pluginFor(realScene)],
    build: { write: false, minify: false, sourcemap: false, cssCodeSplit: false, modulePreload: false, target: 'es2022',
      rollupOptions: { input: '/coach-room-entry.js', output: { entryFileNames: 'host-entry.js' } } } });
  const files = new Map(output.map((file) => ['/' + file.fileName, file.type === 'chunk' ? file.code : file.source]));
  const stylesheet = [...files.keys()].find((path) => path.endsWith('.css'));
  const product = new RoadmapProduct();
  const host = { state: null, aiDoors: [] };
  const rows = (part) => Object.entries(host.state.rows).filter(([key]) => key.includes(part)).flatMap(([, held]) => Object.values(held));
  const http = createServer(async (request, response) => {
    const url = new URL(request.url, 'http://localhost');
    const json = (status, body) => { response.writeHead(status, { 'Content-Type': 'application/json' }); response.end(JSON.stringify(body)); };
    if (url.pathname.startsWith('/v1/sync/')) {
      const account = request.headers['x-fixture-account'] || null;
      const endpoint = url.pathname.slice('/v1/sync/'.length);
      let text = '';
      for await (const chunk of request) text += chunk;
      if (endpoint === 'hello') {
        const answer = hello({ state: host.state, registry, account, serverTime: Date.now() });
        return json(answer.status, answer.body);
      }
      const out = (endpoint === 'push' ? push : pull)({ state: host.state, registry, product, account, request: JSON.parse(text), serverNow: Date.now(), limits: CONSTANTS });
      host.state = out.state;
      return json(out.response.status, out.response.body);
    }
    // No page of the host asks the AI service or the pass door: the service is played.
    if (url.pathname.startsWith('/v1/ai/')) {
      host.aiDoors.push(url.pathname);
      return json(503, { code: 'unavailable' });
    }
    // What the room shows a reader of the owner's marks.
    if (url.pathname === `/v1/trees/${TREE}/progress`) return json(200, { marks: DONE.map((node) => ({ node, status: 'complete', at: `${Date.now()}:0:srv` })), subtrees: [] });
    if (url.pathname.endsWith('/activity')) return json(200, { events: [] });
    if (url.pathname.endsWith('/guides')) return json(200, { guides: [] });
    if (url.pathname.startsWith('/v1/')) return json(200, {});
    if (url.pathname === '/room') {
      response.writeHead(200, { 'Content-Type': 'text/html' });
      response.end(`<!doctype html><title>Windmill</title><meta name="viewport" content="width=device-width, initial-scale=1"><link rel="stylesheet" href="${stylesheet}"><div id="root"></div><script type="module" src="/host-entry.js"></script>`);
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
  const browser = await chromium.launch({ headless: true, args: realScene ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] : [] });
  const room = {
    origin, browser, host,
    serverRows: (part) => rows(part),
    // A server that holds nothing, as each test begins.
    reset() {
      host.state = ServerState.empty({ epoch: 'ep-coach', accounts: { u_owner: { name: 'Owner' }, u_reader: { name: 'Reader' } } });
      host.aiDoors = [];
    },
    // A context of the test's on a server that holds nothing, with the owner's room open in it, the roadmap planted.
    async ownersRoom(t, options = DESK, open = {}) {
      room.reset();
      const context = await browser.newContext(options);
      t.after(() => context.close());
      return room.open(context, { account: 'u_owner', seed: true, ...open });
    },
    // The room in a context of its own, once its roadmap shows; every page error and console error is kept in `failures`.
    async open(context, { account = '', address = `#/app/${TREE}`, seed = false, theme = 'dark', offline = false, coach = 'on' } = {}) {
      const page = await context.newPage();
      page.setDefaultTimeout(30000);
      page.failures = [];
      page.on('pageerror', (error) => page.failures.push(error.message));
      page.on('console', (message) => { if (message.type() === 'error') page.failures.push(message.text()); });
      const params = new URLSearchParams({ theme });
      if (account) params.set('account', account);
      if (seed) params.set('seed', '1');
      if (offline) params.set('offline', '1');
      if (coach === 'unasked') params.set('coach', 'unasked');
      await page.goto(`${origin}/room?${params}${address}`);
      await page.locator('.st-roadmap-progress').waitFor({ timeout: 60000 });
      await page.evaluate(async () => { await document.fonts.ready; });
      return page;
    },
    async stop() {
      await browser.close();
      await new Promise((closed) => http.close(closed));
    },
  };
  return room;
}
