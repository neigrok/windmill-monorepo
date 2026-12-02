import test, { after } from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { build } from 'vite';
import { AsyncLocalStorage } from 'node:async_hooks';
import { createServer } from 'node:http';
import { existsSync, readFileSync, renameSync, statSync, writeFileSync } from 'node:fs';
import { dirname, extname, join, resolve } from 'node:path';
import { deserialize, serialize } from 'node:v8';
import { beacon } from './browserFixture.js';
import { BUILD_TARGET, catalogImports } from '../../../scripts/catalogs.js';

// The real identity row exercises the host contract; HTTP and the default scene are deterministic fakes.
const root = fileURLToPath(new URL('../../../', import.meta.url));
const treeData = {
  id: 't_sail', title: 'Learn to sail', author: 'Ada Lovelace', kinds: [], nodes: [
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
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { SyncSession } from '/src/products/roadmap/sync/SyncSession.js';
import { SyncStore } from '/src/products/roadmap/carry/oldFormat/SyncStore.js';
import { LocalTreeRegistry } from '/src/products/roadmap/persistence/LocalTreeRegistry.js';
import { BoardQuery } from '/src/products/roadmap/board/Board.js';
import { LABELS } from '/src/products/roadmap/copy.js';
import { SkillTreeView } from '/src/products/roadmap/SkillTreeView.jsx';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { StepDraftProvider, StepDraftNotice } from '/src/products/roadmap/step/StepDraftProvider.jsx';
import { ProductSessions } from '/src/shell/ProductSessions.jsx';
import { PageFrame } from '/src/shell/PageFrame.jsx';
import { setAppearance } from '/src/shell/appearance.js';
import { DocumentDataScope } from '/src/shell/auth/accountChange.js';
import { stepDraftSession } from '/src/products/roadmap/step/StepDraftSession.js';
import { requestNavigation, navigate, readNavigation, subscribeNavigation } from '/src/shell/navigation.js';
import { ErrorBoundary } from '/src/design-system/feedback/ErrorBoundary.jsx';
import { getRoomStatus } from '/src/shell/roomStatus.js';
import '/src/styles/global.css';
const params = new URLSearchParams(location.search);
window.fixture = ${JSON.stringify(treeData)};
if (params.has('born')) sessionStorage.setItem('windmill:born', 't_sail');
if (params.has('longTitle')) window.fixture.title = 'Learn to sail across the whole of the North Atlantic and back again';
if (params.has('milestone')) window.fixture.nodes[1].status = 'complete';
if (params.has('single')) window.fixture.nodes = [{ ...window.fixture.nodes[0], status: 'none' }];
if (params.has('large')) window.fixture.nodes.push(...Array.from({ length: 997 }, (_, index) => ({ id: 'extra-' + index, label: 'Practice ' + index, prerequisites: ['wind'], color: 'terracotta' })));
if (params.has('empty')) window.fixture.nodes = [];
if (params.has('legend')) {
  window.fixture.kinds = [{ id: 'build', hue: 'terracotta', label: 'Build' }, { id: 'learn', hue: 'olive', label: 'Learn' }];
  window.fixture.nodes[1].color = 'olive';
}
if (params.has('described')) window.fixture.nodes[2].description = ${JSON.stringify(DOCK_DESCRIPTION)};
if (params.has('allDone')) for (const node of window.fixture.nodes) node.status = 'complete';
if (params.has('broad')) window.fixture.nodes.push(...${JSON.stringify(BROAD_NODES)});
if (params.has('coached')) window.fixture.nodes.push(${JSON.stringify(COACHED_NODE)});
if (params.has('sixKinds')) {
  window.fixture.kinds = ${JSON.stringify(SIX_KINDS)};
  window.fixture.nodes.push(...${JSON.stringify(SIX_KIND_NODES)});
}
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
window.startActualSyncSession = SyncSession.prototype.start;
SyncSession.prototype.start = async function () {
  this.store = new SyncStore();
  this.scheduleReconnect = () => {};
  this.forceReconnect = () => { window.reconnects = (window.reconnects ?? 0) + 1; };
  this.registry = null;
  this.seed(window.fixture);
  const completed = window.fixture.nodes.filter((node) => node.status === 'complete').map((node) => node.id);
  if (completed.length) this.markProgress(completed, 'complete');
  this.phase = 'live';
  this.ackedServerVector = this.lattice.frontier();
  window.serverTree = this.lattice.toFrame();
  window.serverProgress = this.progress.toFrame();
  this.receiveState({ ...window.serverTree, seq: 1, reach: params.get('role') === 'owner' ? 'writer' : 'reader' });
  this.receiveProgressGraft(window.serverProgress);
  this.ready = false;
  await this.persistNow();
  this.ready = true;
  this.emitTree();
  this.emitStatus();
  window.session = this;
};
window.events = [];
window.issues = [];
window.ceremonies = [];
window.revealed = [];
window.revealFrames = [];
window.cameraCalls = [];
window.copied = [];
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
window.roomStatus = getRoomStatus;
const props = { treeId: 't_sail', demo: params.has('demo') };
const content = params.has('shell')
  ? React.createElement(Shell, { location: { pathname: '/app', hash: location.hash, search: location.search }, neutral: { Component: SkillTreeView, props } })
  : React.createElement(SkillTreeView, props);
function DraftNavigationHost() {
  const location = React.useSyncExternalStore(subscribeNavigation, readNavigation);
  if (location.pathname === '/draft-destination') return React.createElement(PageFrame, null, React.createElement('main', null, React.createElement('h1', null, 'Destination')));
  return content;
}
async function mount() {
  if (params.has('deviceTrees')) {
    const registry = new LocalTreeRegistry();
    registry.record('t_sail', 'Unread requested title', null);
    registry.record('t_local', 'Local practice', null);
    registry.record('t_private', 'Another account secret', 'u_other');
    if (params.get('auth') === 'signed-in' || (!params.has('auth') && params.get('role') === 'owner')) {
      registry.attribute(['t_sail', 't_local'], 'u_fixture');
    }
    const local = new SyncSession({ treeId: 't_local', title: 'Local practice', registry: null });
    local.seed({ id: 't_local', title: 'Local practice', kinds: [], nodes: [] });
    await local.persistNow();
    local.close();
  }
  const scope = new DocumentDataScope({ invalidate: () => stepDraftSession(document, { create: false })?.invalidate() });
  scope.reconcile({ device: { meta: {}, activeReplica: { meta: { state: 'bound', account: 'u_fixture' } } } });
  window.draftScope = scope;
  window.draftStore = stepDraftSession(document);
  window.fixtureRegistry = new LocalTreeRegistry();
  window.fixtureNavigate = navigate;
  window.fixtureTheme = setAppearance;
  window.fixtureSignOut = () => requestNavigation({ key: 'fixture:signout', context: { kind: 'sign-out' }, run: () => { window.signOuts = (window.signOuts ?? 0) + 1; } });
  createRoot(document.getElementById('root')).render(React.createElement(ProductSessions, {
    dataScope: scope.read, products: [{ session: { Provider: StepDraftProvider, Notice: StepDraftNotice } }],
  }, params.has('draftNavigation') ? React.createElement(DraftNavigationHost) : params.has('sceneFailure') ? React.createElement(ErrorBoundary, null, content) : content));
}
mount();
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
    this.setModel = (model) => { this.nodesById = new Map(model.nodes.map((node) => [node.id, node])); };
    this.applyModel = this.setModel;
    // Roadmap Coach's Preview, as the room asks it of the scene: each preview shown, by its marks and drawn links, and each end.
    this.showPreview = (preview) => { (window.previews ??= []).push({ marks: [...preview.marks], links: preview.links.map((link) => link.from + '→' + link.to + ' ' + link.mark) }); };
    this.clearPreview = () => { if (window.previews?.at(-1) !== 'cleared' && window.previews?.length) window.previews.push('cleared'); };
    this.setViewportInsets = (insets) => { window.cameraInsets = insets; };
    this.revealNode = (id) => {
      window.revealed.push(id);
      window.revealFrames.push({ id, insets: window.cameraInsets, installed: this.nodesById.has(id) });
    };
    this.announceCeremony = (message, options) => { window.ceremonies.push({ message, action: options?.action?.label ?? null }); };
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
let status = signedIn ? 'signed-in' : 'ghost';
const listeners = new Set();
const subscribe = (handler) => { listeners.add(handler); return () => listeners.delete(handler); };
window.setFixtureAuth = (next) => { status = next; for (const listener of listeners) listener(); };
export const useAuth = () => {
  const current = useSyncExternalStore(subscribe, () => status);
  return { status: current, user: current === 'signed-in' ? user : null, account: current === 'signed-in' ? account : null, confirmed: true, refresh };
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
  },
  load(id) {
    if (id === '\0host-entry') return entry;
    if (id === '\0host-scene') return scene;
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
function hostPage(view, overlays, stylesheet) {
  const shown = overlays.map((overlay) => 'localStorage.setItem("windmill:view:' + overlay + '",JSON.stringify({t_sail:true}));').join('');
  return '<!doctype html><meta name="viewport" content="width=device-width"><script>try{localStorage.clear();localStorage.setItem("windmill:view:last",JSON.stringify({t_sail:' + JSON.stringify(view) + '}));' + shown + 'if(window.workspaceFixture)localStorage.setItem("windmill:workspace:t_sail",JSON.stringify(window.workspaceFixture));}catch{}</script>'
    + `<link rel="stylesheet" href="${stylesheet}"><div id="root" style="height:100vh"></div><script type="module" src="/host-entry.js"></script>`;
}

export let origin;
let server, ready;
const browsers = new Map();
let firstPage = true;

export function startRoadmapHost({ browserTypes = { chromium }, realScene = false } = {}) {
  ready = (async () => {
    const files = await bundleHost(realScene);
    const stylesheet = [...files.keys()].find((path) => path.endsWith('.css'));
    server = createServer((request, response) => {
      const url = new URL(request.url, 'http://localhost');
      if (url.pathname === '/roadmap-host-test' || url.pathname === '/t/t_sail') {
        response.setHeader('Content-Type', 'text/html');
        const overlays = (url.searchParams.get('overlays') ?? '').split(',').filter((overlay) => ['legend', 'minimap'].includes(overlay));
        response.end(hostPage(url.searchParams.get('surface') ?? 'tree', overlays, stylesheet));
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

export async function openHost({ browserName = 'chromium', width = 1440, height = 1000, role = 'owner', surface = 'tree', milestone = false, single = false, crash = false, crashBoard = false, runtimeBoardCrash = false, demo = false, clipboardRefused = false, draftNavigation = false, large = false, empty = false, shell = false, legend = false, fixedClock = false, described = false, allDone = false, broad = false, coached = false, manyTrees = false, touch = false, motion = false, appUrl = false, pathOnly = false, storageRefused = false, longTitle = false, noWebgl2 = false, born = false, sceneFailure = false, address = null, auth = null, loadFailure = false, deviceTrees = false, workspace = null, subtree = false, overlays = [], displayCrash = false, sixKinds = false } = {}) {
  await ready;
  const page = await browsers.get(browserName).newPage({ viewport: { width, height }, reducedMotion: motion ? 'no-preference' : 'reduce', hasTouch: touch });
  page.setDefaultTimeout(firstPage ? 15000 : 5000);
  page.setDefaultNavigationTimeout(30000);
  firstPage = false;
  if (workspace) await page.addInitScript((value) => { window.workspaceFixture = value; }, workspace);

  const errors = [];
  const requests = [];
  page.on('request', (request) => { if (request.url().includes('/v1/')) requests.push(new URL(request.url()).pathname); });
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
    if (loadFailure && message.text().startsWith('Failed to load resource:') && message.location().url.includes('/v1/trees')) return;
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
    let body = {};
    if (path === '/v1/me') body = { user: (auth === 'signed-in' || (!auth && role === 'owner')) ? { id: 'u_fixture' } : null };
    if (path === '/v1/tending') body = { enabled: true, runs: [] };
    if (path === '/v1/trees/t_sail') {
      if (loadFailure) return route.fulfill({ status: 404, contentType: 'application/json', body: '{}' });
      const data = structuredClone(treeData);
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
      // A sub-roadmap is the one a step of its parent owns, the place its read answers naming that step.
      const place = subtree ? { root: 't_root', parent: { tree: 't_root', step: 'sail' }, path: [{ tree: 't_root', step: 'sail', title: 'Sailing' }], depth: 1 }
        : { root: 't_sail', parent: null, path: [], depth: 0 };
      body = { data, ...place, mine: role !== 'reader', visibility: 'public' };
    }
    if (path === '/v1/trees') {
      const others = manyTrees ? Array.from({ length: 11 }, (_, index) => ({ id: `t_many_${index}`, title: `Spanish chapter ${index}`, done: 0, total: 5, dominantKind: 'olive' })) : [];
      body = { trees: [{ id: 't_other', title: 'Spanish basics', done: 12, total: 40, dominantKind: 'sky' }, ...others] };
    }
    if (path.endsWith('/activity')) body = { events: [] };
    if (path.endsWith('/guides')) body = { guides: [] };
    return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
  });
  const params = new URLSearchParams({ role, surface });
  if (overlays.length > 0) params.set('overlays', overlays.join(','));
  if (auth) params.set('auth', auth);
  if (address === '?view') params.set('view', '1');
  if (role === 'reader' && !appUrl) params.set('view', '1');
  for (const [name, enabled] of Object.entries({ milestone, single, crash, crashBoard, runtimeBoardCrash, displayCrash, demo, clipboardRefused, draftNavigation, large, empty, shell, legend, described, allDone, broad, coached, longTitle, noWebgl2, born, sceneFailure, deviceTrees, sixKinds })) {
    if (enabled) params.set(name, '1');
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
  const path = address === '/t/' ? '/t/t_sail' : '/roadmap-host-test';
  const hash = address === '#/t/' ? '#/t/t_sail' : address === '#/demo' ? '#/demo' : pathOnly || address === '/t/' || address === '?view' ? '' : '#/app/t_sail';
  await page.goto(`${origin}${path}?${params}${hash}`);
  if (sceneFailure) {
    await page.getByRole('button', { name: 'Reload', exact: true }).waitFor();
    return { page, errors, requests };
  }
  if (loadFailure) {
    await page.getByRole('button', { name: 'Try again', exact: true }).waitFor();
    return { page, errors, requests };
  }
  await page.waitForFunction(() => !!window.session?.ready, null, { timeout: 30000 });
  if (!crash && !demo) await page.locator('.st-roadmap-progress').waitFor({ timeout: 30000 });
  if (role === 'reader' && surface === 'board' && !crash) await page.getByRole('radio', { name: 'Board', exact: true }).click();
  if (fixedClock) {
    await page.clock.install({ time: new Date('2026-11-03T11:59:00Z') });
    await page.clock.pauseAt(new Date('2026-11-03T12:00:00Z'));
  }
  return { page, errors, requests };
}

// The Shell's head over the room, in a host opened with `shell`: a verb's own control where the head shows one, and the ⋯
// that holds the rest (every verb under 760px).
export const headControl = (page, name) => page.getByRole('banner').getByRole('button', { name, exact: true });
export const headMore = (page) => page.getByRole('banner').locator('[data-room-actions-more]:visible');
export async function chooseInHead(page, name, input = 'click') {
  await headMore(page)[input]();
  await page.getByRole('menu').getByRole('menuitem', { name, exact: true })[input]();
}
