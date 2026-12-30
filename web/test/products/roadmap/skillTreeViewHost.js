// The roadmap room's browser host: `SkillTreeView` on the device's copy, the real browser engine syncing with the
// JavaScript reference server under roadmap's binding, one server state a page. Learn to sail is planted as each page
// opens: by another device of the account where the room is its signed-in owner's, in the browser's own copy where it is
// a signed-out owner's, and by its owner's device for a reader or the demo. `openHost` answers that other device
// (`device`), whose commits are the changes made elsewhere; the page's engine is `window.engine`, the room's session
// `window.session`. HTTP but the engine's is answered by fixtures, the scene by a recording stand-in.

import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { isDeepStrictEqual } from 'node:util';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';
import { AsyncLocalStorage } from 'node:async_hooks';
import { createServer } from 'node:http';
import { randomUUID } from 'node:crypto';
import { existsSync, readFileSync, renameSync, statSync, writeFileSync } from 'node:fs';
import { dirname, extname, join, resolve } from 'node:path';
import { deserialize, serialize } from 'node:v8';
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { between } from '../../../../packages/api-contract/sync/reference/core/fracindex.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { ActionRunner, EngineReplica } from '../../../src/platform/domain-kit/runner.js';
import { FixedZone } from '../../../src/platform/domain-kit/time.js';
import { CreateSubtree } from '../../../src/products/roadmap/domain/roadmaps.js';
import { FakeLocks } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { roadmapRegistry } from './domain/vectors.js';
import { beacon } from './browserFixture.js';
import { BUILD_TARGET, catalogImports } from '../../../scripts/catalogs.js';
import { receivedText } from '../../receivedText.mjs';

const root = fileURLToPath(new URL('../../../', import.meta.url));

// Learn to sail, the roadmap every page opens, and the account's other roadmaps its lists show.
export const TREE = 't_5a11000000000001';
const ROOT = 't_5a11000000000000';
const OTHER = 't_0e5f000000000001';
const OWNER = 'u_fixture';
const ELSEWHERE = 'u_owner';
const treeData = {
  title: 'Learn to sail', kinds: [], nodes: [
    { id: 'course', label: 'Choose a course', color: 'terracotta', prerequisites: [], status: 'complete' },
    { id: 'wind', label: 'Read the wind', color: 'terracotta', prerequisites: ['course'] },
    { id: 'dock', label: 'Leave the dock', color: 'terracotta', prerequisites: ['wind'] },
  ],
};
const DOCK_DESCRIPTION = 'Cast off on an ebb tide after checking the fenders.';
const BROAD_NODES = [
  { id: 'knots', label: 'Tie the knots', color: 'terracotta', prerequisites: ['course'] },
  { id: 'charts', label: 'Read the charts', color: 'sky', prerequisites: ['course'] },
];
const COACHED_NODE = { id: 'rigging', label: 'Rig the boat yourself', color: 'terracotta', prerequisites: [] };
// A roadmap wearing all six hues, under the names a sailing roadmap gives them.
const SIX_KINDS = [
  { id: 'safety', hue: 'terracotta', label: 'Safety' },
  { id: 'navigation', hue: 'olive', label: 'Navigation' },
  { id: 'seamanship', hue: 'gold', label: 'Seamanship' },
  { id: 'handling', hue: 'sky', label: 'Boat handling' },
  { id: 'weather', hue: 'brick', label: 'Weather and tides' },
  { id: 'racing', hue: 'plum', label: 'Racing tactics' },
];
const SIX_KIND_NODES = SIX_KINDS.slice(1).map((kind) => ({ id: kind.id, label: `Practise ${kind.label.toLowerCase()}`, color: kind.hue, prerequisites: ['course'] }));

// Order keys in the order given, as a paste plants them.
function ordered(count) {
  const keys = [];
  while (keys.length < count) keys.push(between(keys.at(-1) ?? null, null));
  return keys;
}

// The engine's changes that plant a roadmap under `tree`, scope by scope: listed in the account, its record, kinds, steps
// and links, and its owner's marks of the steps done.
function planted(tree, { title, kinds = [], nodes, guide = '', visibility = 'public' }, { listed = true, root = true } = {}) {
  const kindKeys = ordered(kinds.length);
  const stepKeys = ordered(nodes.length);
  return [
    ...(listed ? [['self/roadmap', [{ op: 'create', t: 'tree', id: tree }]]] : []),
    [`tree/${tree}`, [
      { op: 'write', t: 'meta', id: 'meta', f: { title, ...(root ? { visibility } : {}), ...(guide ? { guide } : {}) } },
      ...kinds.map((kind, at) => ({ op: 'create', t: 'kind', id: kind.id, f: { hue: kind.hue, label: kind.label, ...(kind.description ? { description: kind.description } : {}), ord: kindKeys[at] } })),
      ...nodes.map((node, at) => ({ op: 'create', t: 'node', id: node.id, f: { label: node.label, color: node.color ?? 'terracotta', ord: stepKeys[at],
        ...(node.description ? { description: node.description } : {}), ...(node.status === 'complete' ? { status: 'complete' } : {}) } })),
      ...nodes.flatMap((node) => node.prerequisites.map((from) => ({ op: 'put', t: 'edge', id: [from, node.id] }))),
    ]],
    ...(nodes.some((node) => node.status === 'complete') ? [[`self/overlay/${tree}`, nodes.filter((node) => node.status === 'complete')
      .map((node) => ({ op: 'write', t: 'progress', id: node.id, f: { mark: { status: 'complete', outOfOrder: false } } }))]] : []),
  ];
}

// One page's server: the reference model server under roadmap's binding, holding nothing as the page opens.
class FixtureServer {
  constructor() {
    this.state = ServerState.empty({ epoch: 'ep-host', accounts: { [OWNER]: { name: 'Ada' }, [ELSEWHERE]: { name: 'Owner' } } });
    this.product = new RoadmapProduct();
  }

  answer(endpoint, request, account) {
    if (endpoint === 'hello') return hello({ state: this.state, registry: roadmapRegistry, account, serverTime: Date.now() });
    const out = (endpoint === 'push' ? push : pull)({ state: this.state, registry: roadmapRegistry, product: this.product, account, request, serverNow: Date.now(), limits: CONSTANTS });
    this.state = out.state;
    return out.response;
  }
}

// Another device of an account, with no screen: the browser engine on a store of its own over the page's server, and the
// domain's acts on it, as a room runs them.
class Device {
  static async open(server, account) {
    const transport = {
      request: async (endpoint, request) => ({ response: server.answer(endpoint, request, account), timing: { send: engine.reading(), recv: engine.reading() } }),
      openLive: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }),
    };
    const engine = await BrowserSyncEngine.open({ indexedDB: new IDBFactory(), keyRange: IDBKeyRange, storeName: new StoreName(`device-${randomUUID()}`), registry: roadmapRegistry,
      transport, timers: globalThis, now: Date.now, monotonic: () => Math.floor(performance.now()),
      navigator: { onLine: true, locks: new FakeLocks(), storage: { persist: async () => true } }, document: null, window: null,
      telemetry: { event() {}, failure(operation) { console.warn(`the other device's engine failed: ${operation}`); } } });
    await signIn(engine, account);
    await engine.start();
    return new Device(engine);
  }

  constructor(engine) {
    this.engine = engine;
    this.runner = new ActionRunner(new EngineReplica(engine), roadmapRegistry, new FixedZone(0));
  }

  // The engine's changes, scope by scope, sent.
  async commit(changes) {
    for (const [scope, ops] of changes) await this.engine.commit(scope, ops, { atomic: true });
    await this.sent();
  }

  // One of the domain's acts, which must commit, sent; its result.
  async run(act) {
    const outcome = await this.runner.runAct(act);
    if (outcome.kind !== 'committed') throw new Error(`the other device refused ${act.constructor.name}: ${JSON.stringify(outcome.refusal ?? outcome.kind)}`);
    // A deletion is held for its Undo; this device lets it go at once.
    for (const segment of outcome.receipt?.segments ?? []) for (const localId of segment.localIds ?? []) await this.engine.release(localId);
    await this.sent();
    return outcome.result;
  }

  // Every write of the device's reached the server.
  async sent() {
    for (let turn = 0; turn < 200 && this.engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked'); turn += 1) {
      this.engine.kick();
      await this.engine.send();
      await new Promise((settle) => setTimeout(settle, 10));
    }
    if (this.engine.device.activeReplica.outbox.some((entry) => entry.state !== 'acked')) throw new Error('the other device\'s writes never reached the server');
  }

  close() { this.engine.close(); }
}

const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { registry } from '/src/products/roadmap/registry.js';
import { HttpTransport } from '/src/platform/sync/transport.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { signIn } from '/test/platform/sync/signIn.js';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { LABELS } from '/src/products/roadmap/copy.js';
import { SkillTreeView } from '/src/products/roadmap/SkillTreeView.jsx';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { StepDraftProvider, StepDraftNotice } from '/src/products/roadmap/step/StepDraftProvider.jsx';
import { ProductSessions } from '/src/shell/ProductSessions.jsx';
import { PageFrame } from '/src/shell/PageFrame.jsx';
import { setAppearance } from '/src/shell/appearance.js';
import { DocumentDataScope } from '/src/shell/auth/documentDataScope.js';
import { stepDraftSession } from '/src/products/roadmap/step/StepDraftSession.js';
import { requestNavigation, navigate, readNavigation, subscribeNavigation } from '/src/shell/navigation.js';
import { ErrorBoundary } from '/src/design-system/feedback/ErrorBoundary.jsx';
import { getRoomStatus } from '/src/shell/roomStatus.js';
import '/src/styles/global.css';
const params = new URLSearchParams(location.search);
const { page, account, tree, deviceSeed } = window.hostFixture;
// The Board's query throws wherever it narrows: in the Board's render and in Display's on the row.
if (params.has('crashBoard') || params.has('runtimeBoardCrash')) {
  const among = BoardQuery.prototype.among;
  window.boardFailure = params.has('crashBoard');
  BoardQuery.prototype.among = function (...args) {
    if (window.boardFailure) throw new Error('Fixture Board failure');
    return among.apply(this, args);
  };
}
// Display throws as it draws, on reading the words its Sort heading takes, which nothing else reads.
if (params.has('displayCrash')) {
  Object.defineProperty(LABELS, 'sort', { get() { throw new Error('Fixture Display failure'); } });
}
Object.assign(window, { events: [], issues: [], syncFailures: [], ceremonies: [], revealed: [], revealFrames: [], cameraCalls: [], copied: [] });
Object.defineProperty(navigator, 'clipboard', { configurable: true, value: {
  writeText: async (text) => {
    if (params.has('clipboardRefused')) throw new DOMException('Fixture clipboard refusal', 'NotAllowedError');
    window.copied.push(text);
  },
} });
if (params.has('crash')) {
  const Observer = window.ResizeObserver;
  window.ResizeObserver = class extends Observer {
    observe(element, options) {
      if (element.classList.contains('st-roadmap-identity')) throw new Error('Fixture identity measurement failure');
      super.observe(element, options);
    }
  };
}
// The device's connection, cut at any moment by connect(false), as the browser tells it: the engine hears the browser go
// offline and stops its sync, and the transport answers nothing while it is cut.
let online = true;
Object.defineProperty(navigator, 'onLine', { configurable: true, get: () => online });
window.connect = (state) => {
  online = state;
  window.dispatchEvent(new Event(state ? 'online' : 'offline'));
};
window.roomStatus = getRoomStatus;
const boot = crypto.randomUUID();
const transport = new HttpTransport({ schema: registry.version, base: '/roadmap', reading: () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot }),
  socket: () => ({ readyState: 0, send() {}, close() { this.readyState = 3; } }),
  fetch: (url, options) => (online ? fetch(url, { ...options, headers: { ...options.headers, 'x-fixture-page': page, 'x-fixture-account': account ?? '' } })
    : Promise.reject(new TypeError('Failed to fetch'))) });
const replicas = new SyncReplicas([new SyncSession({ product: 'roadmap', registry, storeName: new StoreName('roadmap'), base: '/roadmap' })]);
const engine = await replicas.seat.open({ transport, appVersion: '1',
  telemetry: { event() {}, failure(operation) { window.syncFailures.push(operation); } } });
window.engine = engine;
if (account && engine.device.activeReplica.meta.state !== 'bound') await signIn(engine, account);
replicas.seat.publish({ signedIn: Boolean(account) });
for (const [scope, ops] of deviceSeed) await engine.commit(scope, ops, { atomic: true });
const props = { treeId: tree, demo: params.has('demo'), replica: true };
const content = params.has('shell')
  ? React.createElement(Shell, { location: { pathname: '/app', hash: location.hash, search: location.search }, neutral: { Component: SkillTreeView, props } })
  : React.createElement(SkillTreeView, props);
function DraftNavigationHost() {
  const location = React.useSyncExternalStore(subscribeNavigation, readNavigation);
  if (location.pathname === '/draft-destination') return React.createElement(PageFrame, null, React.createElement('main', null, React.createElement('h1', null, 'Destination')));
  return content;
}
const scope = new DocumentDataScope({ invalidate: () => stepDraftSession(document, { create: false })?.invalidate() });
scope.reconcile([engine]);
window.draftScope = scope;
window.draftStore = stepDraftSession(document);
window.fixtureNavigate = navigate;
window.fixtureTheme = setAppearance;
window.fixtureSignOut = () => requestNavigation({ key: 'fixture:signout', context: { kind: 'sign-out' }, run: () => { window.signOuts = (window.signOuts ?? 0) + 1; } });
const root = createRoot(document.getElementById('root'));
window.fixtureUnmount = () => root.unmount();
root.render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, React.createElement(ProductSessions, {
  dataScope: scope.read, products: [{ session: { Provider: StepDraftProvider, Notice: StepDraftNotice } }],
}, params.has('draftNavigation') ? React.createElement(DraftNavigationHost) : params.has('sceneFailure') ? React.createElement(ErrorBoundary, null, content) : content)));
`;
// The room's session, kept as `window.session` as the room stands it up.
const session = `
import { ReplicaSession as Session } from '${root}src/products/roadmap/room/ReplicaSession.js';
export * from '${root}src/products/roadmap/room/ReplicaSession.js';
export class ReplicaSession extends Session {
  constructor(...args) {
    super(...args);
    window.session = this;
  }
}
`;
export const scene = `
export class GraphUnavailable extends Error {}
export class SkillTreeScene {
  constructor(canvas, options) {
    window.sceneAttempts = (window.sceneAttempts ?? 0) + 1;
    if (new URLSearchParams(location.search).has('sceneFailure')) throw new Error('Fixture renderer construction failure');
    if (new URLSearchParams(location.search).has('noWebgl2')) throw new GraphUnavailable('WebGL2 is not available');
    this.options = options;
    this.nodesById = new Map();
    this.selectedIds = new Set();
    this.selectedEdge = null;
    this.getBounds = () => ({ minX: 0, minY: 0, maxX: 500, maxY: 500 });
    this.getViewpoint = () => ({ x: 0, y: 0, zoom: 1 });
    this.getViewport = this.getBounds;
    this.subscribeViewport = () => () => {};
    this.isPointerActive = () => false;
    this.applyModel = (model) => { this.nodesById = new Map(model.nodes.map((node) => [node.id, node])); };
    // Each first picture the room hands the scene: its steps, and whether the Board had painted a card by then. A full load
    // ends a standing preview, as the scene's does.
    this.setModel = (model) => {
      if (new URLSearchParams(location.search).has('pictureFailure')) throw new Error('Fixture picture failure');
      (window.pictures ??= []).push({ steps: model.nodes.length, boardPainted: document.querySelector('.st-board-card') !== null });
      this.preview = null;
      this.applyModel(model);
    };
    // Roadmap Coach's Preview, as the room asks it of the scene: each preview shown, by its marks and drawn links, and each
    // end; \`preview\` is the one standing.
    this.preview = null;
    this.showPreview = (preview) => {
      this.preview = preview;
      (window.previews ??= []).push({ marks: [...preview.marks], links: preview.links.map((link) => link.from + '→' + link.to + ' ' + link.mark) });
    };
    this.clearPreview = () => {
      this.preview = null;
      if (window.previews?.at(-1) !== 'cleared' && window.previews?.length) window.previews.push('cleared');
    };
    this.setViewportInsets = (insets) => { window.cameraInsets = insets; };
    this.revealNode = (id) => {
      window.revealed.push(id);
      window.revealFrames.push({ id, insets: window.cameraInsets, installed: this.nodesById.has(id) });
    };
    this.announceCeremony = (message, options) => { window.ceremonies.push({ message, action: options?.action?.label ?? null }); };
    // The step the room tells the scene it has selected, once that selection has landed.
    this.setSelection = (id) => { window.sceneSelection = id; };
    this.select = (id) => options.onNodePick(id);
    this.activate = (id) => { options.onNodePick(id); options.onNodeActivate?.(id); };
    this.setArrivalSummary = (summary) => { window.arrivalSummary = summary; };
    this.suppressArrival = () => { window.arrivalSuppressed = true; };
    this.projectToScreen = () => ({ x: 20, y: 300 });
    this.zoomBy = (factor) => window.cameraCalls.push(['zoomBy', factor]);
    this.focusWorking = (id, opts) => { if (!opts?.instant) window.cameraCalls.push(['focusWorking', id]); };
    this.fitToView = () => window.cameraCalls.push(['fitToView']);
    this.setLongPress = (handler) => { window.longPress = handler; };
    this.setEditTap = (handler) => { window.editTap = handler; };
    window.scene = new Proxy(this, { get(target, property) { return property in target ? target[property] : () => {}; } });
    return window.scene;
  }
}
`;
const auth = `
import { useSyncExternalStore } from 'react';
const params = new URLSearchParams(location.search);
const signedIn = params.get('auth') === 'signed-in' || (!params.has('auth') && params.get('role') === 'owner');
const account = { id: 'u_fixture' };
const user = { name: 'Ada' };
const refresh = async () => null;
// The seat as the shell tells it: \`lapsed\` where the session ended while the device still holds the account's copy.
let seat = { status: signedIn ? 'signed-in' : 'ghost', lapsed: false };
const listeners = new Set();
const subscribe = (handler) => { listeners.add(handler); return () => listeners.delete(handler); };
window.setFixtureAuth = (status, { lapsed = false } = {}) => { seat = { status, lapsed }; for (const listener of listeners) listener(); };
export const useAuth = () => {
  const { status, lapsed } = useSyncExternalStore(subscribe, () => seat);
  return { status, lapsed, user: status === 'signed-in' ? user : null, account: status === 'signed-in' ? account : null, confirmed: true, refresh };
};
`;
const HOST_PLUGIN = { name: 'roadmap-host-contract-test', enforce: 'pre',
  resolveId(id, importer) {
    if (id === '/roadmap-host-entry.js') return '\0host-entry';
    const file = id.startsWith('.') && importer ? resolve(dirname(importer), id) : id;
    if (file.endsWith('/scene/SkillTreeScene.js') && importer !== '\0host-scene') return '\0host-scene';
    if (file.endsWith('/shell/auth/AuthProvider.jsx')) return '\0host-auth';
    if (file.endsWith('/shell/auth/SignInDoor.jsx')) return '\0host-signin';
    if (file.endsWith('/telemetry/beacon.js')) return '\0host-events';
    if (file.endsWith('/telemetry/sentry.js')) return '\0host-issues';
    if (file.endsWith('/room/ReplicaSession.js') && importer !== '\0host-session') return '\0host-session';
  },
  load(id) {
    if (id === '\0host-entry') return entry;
    if (id === '\0host-scene') return scene;
    if (id === '\0host-session') return session;
    if (id === '\0host-auth') return auth;
    if (id === '\0host-signin') return 'const open = () => { window.signInOpened = (window.signInOpened ?? 0) + 1; }; export const useSignInDoor = () => open; export const useSignInDoorHost = () => () => {};';
    if (id === '\0host-events') return beacon;
    if (id === '\0host-issues') return 'export function captureError(product, operation, stack, route, tags) { window.issues.push({ operation, stack: !!stack, ...(tags ? { tags } : {}) }); }';
  },
};

// One development bundle served from memory: a fresh browser context has no cache, so a dev server would answer every
// module again for every page. A run shares each variant in WM_TEST_RUN_DIR, built once by each worker that starts together.
async function bundleHost(realScene) {
  const shared = process.env.WM_TEST_RUN_DIR && join(process.env.WM_TEST_RUN_DIR, realScene ? 'roadmap-host-scene' : 'roadmap-host-stub');
  if (shared && existsSync(shared)) return deserialize(readFileSync(shared));
  const plugin = { ...HOST_PLUGIN, load(id) {
    if (realScene && id === '\0host-scene') return `
      import { SkillTreeScene as Scene, GraphUnavailable } from '/src/products/roadmap/scene/SkillTreeScene.js';
      export { GraphUnavailable };
      export class SkillTreeScene extends Scene {
        constructor(...args) { super(...args); window.scene = this; }
      }
    `;
    return HOST_PLUGIN.load(id);
  } };
  const { output } = await build({
    configFile: false, root, logLevel: 'silent', mode: 'development', plugins: [catalogImports(), plugin],
    build: { target: BUILD_TARGET,
      write: false, minify: false, sourcemap: false, cssCodeSplit: false, modulePreload: false,
      rollupOptions: { input: '/roadmap-host-entry.js', output: { entryFileNames: 'host-entry.js' } },
    },
  });
  const files = new Map(output.map((file) => ['/' + file.fileName, file.type === 'chunk' ? file.code : file.source]));
  if (shared) {
    // Renamed into place, so a file that reads it never reads part of it.
    const partial = `${shared}.${process.pid}`;
    writeFileSync(partial, serialize(files));
    renameSync(partial, shared);
  }
  return files;
}

const CONTENT_TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.woff': 'font/woff', '.svg': 'image/svg+xml', '.png': 'image/png', '.webmanifest': 'application/manifest+json' };

function publicFile(pathname) {
  const path = join(root, 'public', pathname);
  return existsSync(path) && statSync(path).isFile() ? readFileSync(path) : null;
}

// The page a host opens: the view last chosen and the Graph's overlays a test turned on, on a device that keeps nothing else.
function hostPage(tree, view, overlays, stylesheet) {
  const shown = overlays.map((overlay) => 'localStorage.setItem("windmill:view:' + overlay + '",JSON.stringify({' + tree + ':true}));').join('');
  return '<!doctype html><meta name="viewport" content="width=device-width"><script>try{localStorage.clear();localStorage.setItem("windmill:view:last",JSON.stringify({' + tree + ':' + JSON.stringify(view) + '}));' + shown + '}catch{}</script>'
    + `<link rel="stylesheet" href="${stylesheet}"><div id="root" style="height:100vh"></div><script type="module" src="/host-entry.js"></script>`;
}

export let origin;
let server, ready;
const browsers = new Map();
const servers = new Map(); // page → its server
const devices = new Set(); // every other device a page opened, closed with the host
let firstPage = true;

export function startRoadmapHost({ browserTypes = { chromium }, realScene = false } = {}) {
  ready = (async () => {
    const files = await bundleHost(realScene);
    const stylesheet = [...files.keys()].find((path) => path.endsWith('.css'));
    server = createServer(async (request, response) => {
      const url = new URL(request.url, 'http://localhost');
      if (url.pathname.startsWith('/roadmap/v1/sync/')) {
        const text = await receivedText(request);
        if (text === null) return;
        const held = servers.get(request.headers['x-fixture-page']);
        if (!held) {
          response.statusCode = 404;
          response.end();
          return;
        }
        try {
          const answer = held.answer(url.pathname.slice('/roadmap/v1/sync/'.length), text ? JSON.parse(text) : null, request.headers['x-fixture-account'] || null);
          response.writeHead(answer.status, { 'Content-Type': 'application/json' });
          response.end(JSON.stringify(answer.body));
        } catch (error) {
          console.warn('the model server failed an answer', error);
          response.writeHead(500, { 'Content-Type': 'application/json' });
          response.end('{}');
        }
        return;
      }
      if (url.pathname === '/roadmap-host-test' || url.pathname.startsWith('/t/')) {
        response.setHeader('Content-Type', 'text/html');
        const overlays = (url.searchParams.get('overlays') ?? '').split(',').filter((overlay) => ['legend', 'minimap'].includes(overlay));
        response.end(hostPage(url.searchParams.get('tree') ?? TREE, url.searchParams.get('surface') ?? 'tree', overlays, stylesheet));
        return;
      }
      const file = files.get(url.pathname) ?? publicFile(url.pathname);
      if (!file) {
        response.statusCode = 404;
        response.end();
        return;
      }
      response.setHeader('Content-Type', CONTENT_TYPES[extname(url.pathname)] ?? 'application/octet-stream');
      response.end(file);
    });
    await new Promise((listening) => server.listen(0, '127.0.0.1', listening));
    origin = `http://127.0.0.1:${server.address().port}`;
    for (const [name, type] of Object.entries(browserTypes)) {
      const args = realScene && name === 'chromium' ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] : [];
      browsers.set(name, await type.launch({ headless: true, args }));
    }
  })();
  after(async () => {
    try { await ready; } finally {
      for (const browser of browsers.values()) await browser.close();
      for (const device of devices) device.close();
      server?.close();
    }
  });
}

const runningTest = new AsyncLocalStorage();
export function hostTest(name, run) {
  test(name, async () => {
    let fail;
    const failure = new Promise((_resolve, reject) => { fail = reject; });
    await runningTest.run({ fail }, () => Promise.race([run(), failure]));
  });
}

// Learn to sail as an option of `openHost` draws it.
function sailing({ milestone, single, large, empty, legend, described, allDone, broad, coached, sixKinds, longTitle }) {
  const data = structuredClone(treeData);
  if (longTitle) data.title = 'Learn to sail across the whole of the North Atlantic and back again';
  if (milestone) data.nodes[1].status = 'complete';
  if (single) data.nodes = [{ ...data.nodes[0], status: 'none' }];
  if (large) data.nodes.push(...Array.from({ length: 997 }, (_, index) => ({ id: 'extra-' + index, label: 'Practice ' + index, prerequisites: ['wind'], color: 'terracotta' })));
  if (empty) data.nodes = [];
  if (legend) {
    data.kinds = [{ id: 'build', hue: 'terracotta', label: 'Build' }, { id: 'learn', hue: 'olive', label: 'Learn' }];
    data.nodes[1].color = 'olive';
  }
  if (described) data.nodes[2].description = DOCK_DESCRIPTION;
  if (allDone) for (const node of data.nodes) node.status = 'complete';
  if (broad) data.nodes.push(...structuredClone(BROAD_NODES));
  if (coached) data.nodes.push(structuredClone(COACHED_NODE));
  if (sixKinds) {
    data.kinds = structuredClone(SIX_KINDS);
    data.nodes.push(...structuredClone(SIX_KIND_NODES));
  }
  return data;
}

// The account's other roadmaps, as its lists show them: Spanish basics, twelve of its forty steps done, and with
// `manyTrees` eleven chapters more.
function others(manyTrees) {
  const steps = (count, done, color) => Array.from({ length: count }, (_, index) => ({ id: `s${index}`, label: `Step ${index + 1}`, color,
    prerequisites: [], status: index < done ? 'complete' : 'none' }));
  return [
    [OTHER, { title: 'Spanish basics', nodes: steps(40, 12, 'sky') }],
    ...(manyTrees ? Array.from({ length: 11 }, (_, index) => [`t_0e5f00000000${String(index + 2).padStart(4, '0')}`, { title: `Spanish chapter ${index}`, nodes: steps(5, 0, 'olive') }]) : []),
  ];
}

export async function openHost({ browserName = 'chromium', width = 1440, height = 1000, role = 'owner', surface = 'tree', milestone = false, single = false, crash = false, crashBoard = false, runtimeBoardCrash = false, demo = false, clipboardRefused = false, draftNavigation = false, large = false, empty = false, shell = false, legend = false, fixedClock = false, described = false, allDone = false, broad = false, coached = false, manyTrees = false, touch = false, motion = false, appUrl = false, pathOnly = false, storageRefused = false, longTitle = false, noWebgl2 = false, born = false, sceneFailure = false, address = null, auth = null, loadFailure = false, workspace = null, visibility = 'public', emptyAccount = false, subtree = false, overlays = [], displayCrash = false, sixKinds = false, holdIdle = false, step = null, pictureFailure = false } = {}) {
  await ready;
  const page = await browsers.get(browserName).newPage({ viewport: { width, height }, reducedMotion: motion ? 'no-preference' : 'reduce', hasTouch: touch });
  page.setDefaultTimeout(firstPage ? 15000 : 10000);
  page.setDefaultNavigationTimeout(30000);
  firstPage = false;

  // Learn to sail, planted where whoever the page is would find it, on a server of the page's own.
  const pageId = randomUUID();
  const held = new FixtureServer();
  servers.set(pageId, held);
  page.on('close', () => servers.delete(pageId));
  const signedIn = auth === 'signed-in' || (!auth && role === 'owner');
  const account = signedIn ? OWNER : null;
  // `ghost` is the roadmap's owner with nobody signed in, whose roadmap lives in the browser's own copy.
  const owns = role !== 'reader' && !demo;
  const data = sailing({ milestone, single, large, empty, legend, described, allDone, broad, coached, sixKinds, longTitle });
  const sail = planted(TREE, { ...data, visibility });
  const elsewhere = owns && !emptyAccount ? others(manyTrees).flatMap(([id, roadmap]) => planted(id, roadmap)) : [];
  const theirs = [...(loadFailure ? [] : sail), ...elsewhere];
  let deviceSeed = [];
  const device = await Device.open(held, owns ? OWNER : ELSEWHERE);
  let tree = TREE;
  if (subtree) {
    // Learn to sail as the subtree the step Learn to sail of the owner's Sailing owns.
    await device.commit(planted(ROOT, { title: 'Sailing', nodes: [{ id: 'sail', label: 'Learn to sail', prerequisites: [] }] }));
    tree = (await device.run(new CreateSubtree(ROOT, 'sail'))).subtree;
    await device.commit(planted(tree, data, { listed: false, root: false }));
  } else if (owns && !signedIn) deviceSeed = theirs;
  else await device.commit(theirs);
  if (workspace && owns) deviceSeed = [...deviceSeed, ...workspaceChanges(workspace)];
  devices.add(device);
  await page.addInitScript((fixture) => { window.hostFixture = fixture; }, { page: pageId, account, tree, deviceSeed });

  const errors = [];
  const requests = [];
  page.on('request', (request) => { if (request.url().includes('/v1/') && !request.url().includes('/roadmap/v1/sync/')) requests.push(new URL(request.url()).pathname); });
  const { fail } = runningTest.getStore();
  const report = (message) => {
    if (sceneFailure && (message.includes('Fixture renderer construction failure') || message.includes('The above error occurred in the <SkillTreeView> component'))) return;
    if (crash && (message.includes('Fixture identity measurement failure') || message.includes('The above error occurred in the <RoadmapIdentity> component'))) return;
    if ((crashBoard || runtimeBoardCrash) && (message.includes('Fixture Board failure') || message.includes('The above error occurred in the <BoardView> component')
      || message.includes('The above error occurred in the <BoardDisplay> component'))) return;
    if (displayCrash && (message.includes('Fixture Display failure') || message.includes('The above error occurred in the <BoardDisplay> component'))) return;
    errors.push(message);
    fail(new Error(message));
    void page.close();
  };
  page.on('pageerror', (error) => report(error.stack ?? error.message));
  page.on('console', (message) => {
    if (message.type() === 'error') report(message.text());
  });
  if (storageRefused) {
    await page.addInitScript(() => {
      for (const name of ['localStorage', 'sessionStorage']) {
        Object.defineProperty(window, name, { configurable: true, get() { throw new DOMException('Access is denied for this document.', 'SecurityError'); } });
      }
    });
  }
  await page.route('**/v1/**', (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path.startsWith('/roadmap/v1/sync/')) return route.continue();
    let body = {};
    // What the room shows a reader of the owner's marks.
    if (path === `/v1/trees/${TREE}/progress`) body = { marks: data.nodes.filter((node) => node.status === 'complete').map((node) => ({ node: node.id, status: 'complete', at: '1700000000000:0:srv' })), subtrees: [] };
    if (path.endsWith('/activity')) body = { events: [] };
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
  });
  const params = new URLSearchParams({ role, surface, ...(tree === TREE ? {} : { tree }) });
  if (overlays.length > 0) params.set('overlays', overlays.join(','));
  if (auth) params.set('auth', auth);
  if (address === '?view') params.set('view', '1');
  if (role === 'reader' && !appUrl) params.set('view', '1');
  for (const [name, enabled] of Object.entries({ milestone, single, crash, crashBoard, runtimeBoardCrash, displayCrash, demo, clipboardRefused, draftNavigation, large, empty, shell, legend, described, allDone, broad, coached, longTitle, noWebgl2, born, sceneFailure, sixKinds, pictureFailure })) {
    if (enabled) params.set(name, '1');
  }
  if (born) await page.addInitScript((tree) => sessionStorage.setItem('windmill:born', tree), TREE);
  // The page's idle callbacks wait until the test runs them (`window.flushIdle()`).
  if (holdIdle) {
    await page.addInitScript(() => {
      const queued = new Map();
      let next = 1;
      window.requestIdleCallback = (callback) => { queued.set(next, callback); return next++; };
      window.cancelIdleCallback = (id) => { queued.delete(id); };
      window.flushIdle = () => {
        const callbacks = [...queued.values()];
        queued.clear();
        for (const callback of callbacks) callback({ didTimeout: false, timeRemaining: () => 50 });
        return callbacks.length;
      };
    });
  }
  if (noWebgl2) {
    await page.addInitScript(() => {
      window.graphIdentitySeen = false;
      const inspect = (node) => {
        if (!(node instanceof Element)) return;
        if (node.matches('.st-roadmap-identity[data-view="tree"]') || node.querySelector('.st-roadmap-identity[data-view="tree"]')) window.graphIdentitySeen = true;
      };
      new MutationObserver((records) => {
        for (const record of records) {
          inspect(record.target);
          for (const node of record.addedNodes) inspect(node);
          if (record.type === 'attributes' && record.attributeName === 'data-view' && record.oldValue === 'tree') window.graphIdentitySeen = true;
        }
      }).observe(document, { subtree: true, childList: true, attributes: true, attributeOldValue: true, attributeFilter: ['data-view'] });
    });
  }
  const path = address === '/t/' ? `/t/${tree}` : '/roadmap-host-test';
  const room = address === '#/t/' ? `#/t/${tree}` : address === '#/demo' ? '#/demo' : pathOnly || address === '/t/' || address === '?view' ? '' : `#/app/${tree}`;
  const hash = step === null ? room : `${room}?step=${step}`;
  await page.goto(`${origin}${path}?${params}${hash}`);
  if (sceneFailure) {
    await page.getByRole('button', { name: 'Reload', exact: true }).waitFor();
    return { page, errors, requests, device };
  }
  if (loadFailure) {
    await page.getByRole('button', { name: 'Try again', exact: true }).waitFor({ timeout: 30000 });
    // A browser that knows its account: the copy holds the account's other roadmaps before anything is asked of it.
    if (elsewhere.length > 0 && signedIn) {
      const ids = others(manyTrees).map(([id]) => id);
      await page.evaluate((trees) => Promise.all(trees.map((id) => window.engine.subscribe(`tree/${id}`))), ids);
      await pulled(page, (trees) => trees.every((id) => window.engine.device.activeReplica.confirmedRows(`tree/${id}`).length > 0), ids);
    }
    return { page, errors, requests, device };
  }
  await page.waitForFunction(() => Boolean(window.session?.treeData()) && window.engine.getSnapshot().connection === 'online', null, { timeout: 30000 });
  // The room holds its roadmap, the demo's too: the identity draws a roadmap's progress only once it does.
  if (!crash && step === null) await page.locator('.st-roadmap-progress').waitFor({ timeout: 30000 });
  // The account's copy has pulled each of its roadmaps, so nothing the test does meets a pull still arriving.
  if (owns && signedIn && !subtree) await pulled(page, (count) => window.session.roadmap().list('account').filter((row) => row.title).length === count, 1 + others(manyTrees).length * (emptyAccount ? 0 : 1));
  if (role === 'reader' && surface === 'board' && !crash) await page.getByRole('radio', { name: 'Board', exact: true }).click();
  if (fixedClock) {
    await page.clock.install({ time: new Date('2026-11-03T11:59:00Z') });
    await page.clock.pauseAt(new Date('2026-11-03T12:00:00Z'));
  }
  return { page, errors, requests, device };
}

// A workspace a test gives as `{ step: { subtasks: [{ label, done }], links: [{ url, title }], note } }`, as the owner's
// overlay holds it.
function workspaceChanges(byStep) {
  const ops = [];
  let minted = 0;
  const id = () => `fixture${String(minted += 1).padStart(4, '0')}`;
  for (const [step, { subtasks = [], links = [], note = '' }] of Object.entries(byStep)) {
    const subtaskKeys = ordered(subtasks.length);
    subtasks.forEach((subtask, at) => ops.push({ op: 'create', t: 'subtask', id: id(), f: { step, label: subtask.label, done: Boolean(subtask.done), ord: subtaskKeys[at] } }));
    const linkKeys = ordered(links.length);
    links.forEach((link, at) => ops.push({ op: 'create', t: 'stepLink', id: id(), f: { step, url: link.url, title: link.title ?? '', ord: linkKeys[at] } }));
    if (note) ops.push({ op: 'write', t: 'stepNote', id: step, x: { text: note } });
  }
  return [[`self/overlay/${TREE}`, ops]];
}

// What `read` answers in the page once the room's write has landed on the device's copy, a moment after the room
// shows it; asserted against `expected` within the bound.
export async function landed(page, read, expected, arg) {
  for (let turn = 0; ; turn += 1) {
    const value = await page.evaluate(read, arg);
    if (isDeepStrictEqual(value, expected) || turn === 60) {
      assert.deepEqual(value, expected);
      return;
    }
    await new Promise((settle) => setTimeout(settle, 50));
  }
}

// Until the page's engine has pulled what another device wrote and `seen` holds in the page, within the bound.
export async function pulled(page, seen, arg) {
  for (let turn = 0; turn < 100; turn += 1) {
    if (await page.evaluate(seen, arg)) return;
    await page.evaluate(() => { window.engine.kickPull(); });
    await new Promise((settle) => setTimeout(settle, 50));
  }
  throw new Error('the page never pulled what another device wrote');
}

// The Shell's head over the room, in a host opened with `shell`: a verb's own control where the head shows one, and the ⋯
// that holds the rest (every verb under 760px).
export const headControl = (page, name) => page.getByRole('banner').getByRole('button', { name, exact: true });
export const headMore = (page) => page.getByRole('banner').locator('[data-room-actions-more]:visible');
export async function chooseInHead(page, name, input = 'click') {
  await headMore(page)[input]();
  await page.getByRole('menu').getByRole('menuitem', { name, exact: true })[input]();
}

// Where a step stands on the canvas once the Graph would pick it there, and the middle of a link, or null where another lies over it.
export async function nodePosition(page, id) {
  await page.waitForFunction((id) => {
    const scene = window.scene;
    const node = scene?.nodesById.get(id);
    if (!node) return false;
    const point = scene.projectToScreen(node.x, node.y);
    return scene.pick(point.x, point.y, 'mouse') === id;
  }, id);
  return page.evaluate((id) => {
    const node = window.scene.nodesById.get(id);
    return window.scene.projectToScreen(node.x, node.y);
  }, id);
}

export const linkPosition = (page, from, to) => page.evaluate(([from, to]) => {
  const scene = window.scene;
  const start = scene.nodesById.get(from);
  const end = scene.nodesById.get(to);
  const point = scene.projectToScreen((start.x + end.x) / 2, (start.y + end.y) / 2);
  const link = scene.pickEdge(point.x, point.y);
  return link?.from === from && link?.to === to ? point : null;
}, [from, to]);
