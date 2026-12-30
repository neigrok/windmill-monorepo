import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import { offlineShell, PRECACHE_BUDGET } from '../scripts/offlineShell.js';
import { resolveLocale } from '../src/platform/i18n/index.js';
import { PRODUCTS } from '../src/shell/products.js';

const SW = fs.readFileSync(new URL('../public/sw.js', import.meta.url), 'utf8');
const ORIGIN = 'https://windmill.works';
const SHELL_CACHE = 'windmill-shell-v2';
const ASSET_CACHE = 'windmill-assets-v2';
const ICON_CACHE = 'windmill-icons-v2';
const POINTER = '/offline-generation';

function reply(body, { ok = true, status = 200, redirected = false } = {}) {
  return { body, ok, status, redirected, text: async () => body, arrayBuffer: async () => Buffer.from(body), json: async () => JSON.parse(body),
    clone: () => reply(body, { ok, status, redirected }) };
}
function quota() { return Object.assign(new Error('quota'), { name: 'QuotaExceededError' }); }
function boot({ fetches, openFails = false, putFails = false, matchFails = false, cached = {}, timeout = 5000, languages } = {}) {
  const keyOf = (request) => new URL(typeof request === 'string' ? request : request.url, ORIGIN).pathname;
  const stores = new Map(Object.entries(cached).map(([name, entries]) => [name, new Map(Object.entries(entries))]));
  const fails = (option, name, key) => typeof option === 'function' ? option(name, key) : option;
  const cacheFor = (name) => {
    if (!stores.has(name)) stores.set(name, new Map());
    const store = stores.get(name);
    return {
      match: async (request) => { const key = keyOf(request); if (fails(matchFails, name, key)) throw quota(); return store.get(key); },
      put: async (request, value) => { const key = keyOf(request); if (fails(putFails, name, key)) throw quota(); store.set(key, value); },
    };
  };
  const caches = { open: async (name) => { if (fails(openFails, name)) throw quota(); return cacheFor(name); },
    keys: async () => [...stores.keys()], delete: async (name) => stores.delete(name) };
  const listeners = new Map(), network = [], claimed = { count: 0 }, skipped = { count: 0 }, told = [];
  // Two pages the worker controls; `told` holds what it posts them, by page, copied out of the worker's realm.
  const pages = [0, 1].map((page) => ({ postMessage: (message) => told.push({ page, message: JSON.parse(JSON.stringify(message)) }) }));
  const self = { addEventListener: (type, listener) => listeners.set(type, listener), skipWaiting: () => { skipped.count++; },
    clients: { claim: async () => { claimed.count++; }, matchAll: async ({ type }) => (type === 'window' ? pages : []) }, location: { origin: ORIGIN },
    ...(languages ? { navigator: { languages } } : {}) };
  const fetchImpl = async (request, options) => {
    const key = keyOf(request); network.push({ key, options });
    return fetches ? fetches(key, options) : reply(key === '/offline-assets.json' ? '{"shell":["/assets/app.js"],"locales":{"en":[]}}' : key);
  };
  vm.runInContext(SW, vm.createContext({ self, caches, fetch: fetchImpl, URL, AbortController, URLPattern: class { constructor(init) { this.init = init; } },
    Response: class { constructor(body) { return reply(body); } },
    setTimeout: (callback, ms) => setTimeout(callback, Math.min(ms, timeout)), clearTimeout }), { filename: 'sw.js' });
  return {
    network, claimed, skipped, stores, told,
    entries(name) { return [...(stores.get(name) ?? [])].map(([key, value]) => [key, value.body]); },
    async pointer() { return (await cacheFor(SHELL_CACHE).match(POINTER))?.json() ?? {}; },
    handle(url, { mode = 'no-cors', method = 'GET', destination = '' } = {}) {
      let answer = null;
      const waited = [];
      listeners.get('fetch')({ request: { url, method, mode, destination }, respondWith: (value) => { answer = Promise.resolve(value); },
        waitUntil: (value) => { waited.push(value); } });
      return answer && answer.then(async (response) => { await Promise.all(waited); return response; });
    },
    install(addRoutes) { let waited; listeners.get('install')({ addRoutes, waitUntil: (value) => { waited = value; } }); return waited; },
    activate() { let waited; listeners.get('activate')({ waitUntil: (value) => { waited = value; } }); return waited; },
    warm(urls = []) { let waited; listeners.get('message')({ data: { type: 'warm', urls }, waitUntil: (value) => { waited = value; } }); return waited; },
    async refresh() {
      let waited, answer;
      listeners.get('message')({ data: { type: 'refresh-shell' }, ports: [{ postMessage: (value) => { answer = value; } }], waitUntil: (value) => { waited = value; } });
      await waited;
      return JSON.parse(JSON.stringify(answer));
    },
  };
}
function deployment(version, failure) {
  return (url) => {
    if (url === '/') return reply(`<script src="/assets/${version}.js"></script>`);
    if (url === '/offline-assets.json') return reply(JSON.stringify({ shell: [`/assets/${version}.js`, `/assets/${version}.css`], locales: { en: [] } }));
    if (failure) return failure(url);
    return reply(`${version}:${url}`);
  };
}
function oldGeneration() {
  return { [SHELL_CACHE]: { [POINTER]: reply(JSON.stringify({ current: 'windmill-generation-old' })) },
    'windmill-generation-old': { '/': reply('OLD-SHELL'), '/assets/old.js': reply('OLD-ASSET') } };
}

test('the worker declines API, foreign-origin and non-GET requests', () => {
  const worker = boot();
  for (const url of ['/v1/me', '/v1/socket', '/roadmap/v1/sync/hello', '/gym/v1/sessions', '/journal/v1/echoes']) assert.equal(worker.handle(`${ORIGIN}${url}`), null);
  assert.equal(worker.handle(`${ORIGIN}/`, { mode: 'navigate', method: 'POST' }), null);
  assert.equal(worker.handle('https://windmill.works.evil.example/assets/app.js'), null);
  assert.equal(worker.handle('https://fonts.example/font.woff2'), null);
  assert.deepEqual(worker.network, []);
});

test('installation routes the APIs, /v1/ and each product\'s service, past the worker where the browser takes routes, and a refused route still installs it', async () => {
  const routed = boot(), refused = boot(), unrouted = boot();
  const rules = [];
  await routed.install(async (rule) => { rules.push(rule); });
  await refused.install(async () => { throw new TypeError('refused'); });
  assert.equal(unrouted.install(undefined), undefined);
  const services = PRODUCTS.map(({ rails }) => new URL(rails.base, ORIGIN).pathname);
  assert.deepEqual(JSON.parse(JSON.stringify(rules)), [['/v1/*', ...services.map((service) => `${service}/v1/*`)]
    .map((pathname) => ({ condition: { urlPattern: { init: { pathname } } }, source: 'network' }))]);
  assert.deepEqual([routed.skipped.count, refused.skipped.count, unrouted.skipped.count], [1, 1, 1]);
});

test('the way back from Apple is left to the browser, so its code reaches no page but its own', () => {
  const worker = boot();
  assert.equal(worker.handle(`${ORIGIN}/signin/apple?code=big-code`, { mode: 'navigate' }), null);
  assert.deepEqual(worker.network, []);
});

test('navigations return network responses without promoting unverified HTML', async () => {
  const worker = boot({ fetches: (url) => reply(`SERVER:${url}`), cached: oldGeneration() });
  for (const url of ['/t/tree', '/roadmap', '/app/gym', '/']) {
    assert.equal((await worker.handle(`${ORIGIN}${url}`, { mode: 'navigate' })).body, `SERVER:${url}`);
  }
  assert.deepEqual(await worker.pointer(), { current: 'windmill-generation-old' });
  assert.ok(worker.network.every(({ options }) => options.cache === 'reload'));
});

test('redirected and failed shell responses cannot be promoted', async () => {
  for (const options of [{ redirected: true, status: 301 }, { ok: false, status: 500 }]) {
    const worker = boot({ fetches: () => reply('FAILED', options), cached: oldGeneration() });
    assert.equal((await worker.handle(`${ORIGIN}/`, { mode: 'navigate' })).body, 'FAILED');
    assert.deepEqual(await worker.refresh(), { ok: false });
    assert.deepEqual(await worker.pointer(), { current: 'windmill-generation-old' });
  }
});

test('offline and stalled navigations use the current complete generation', async () => {
  for (const fetches of [() => { throw new TypeError('offline'); }, () => new Promise(() => {})]) {
    const worker = boot({ fetches, cached: oldGeneration(), timeout: 10 });
    assert.equal((await worker.handle(`${ORIGIN}/app/journal`, { mode: 'navigate' })).body, 'OLD-SHELL');
  }
});

test('legacy shell remains available when activation is offline', async () => {
  const worker = boot({ fetches: () => { throw new TypeError('offline'); }, cached: { [SHELL_CACHE]: { '/': reply('LEGACY') } } });
  await worker.activate();
  assert.equal((await worker.handle(`${ORIGIN}/`, { mode: 'navigate' })).body, 'LEGACY');
  assert.equal(worker.claimed.count, 1);
});

test('offline with no readable shell retains the network failure', async () => {
  for (const openFails of [false, true]) {
    const worker = boot({ fetches: () => { throw new TypeError('offline'); }, cached: oldGeneration(), openFails });
    if (openFails) await assert.rejects(worker.handle(`${ORIGIN}/`, { mode: 'navigate' }), { name: 'TypeError', message: 'offline' });
  }
  const empty = boot({ fetches: () => { throw new TypeError('offline'); } });
  await assert.rejects(empty.handle(`${ORIGIN}/`, { mode: 'navigate' }), { name: 'TypeError', message: 'offline' });
});

test('hashed assets use complete generations before touching the network', async () => {
  const worker = boot({ cached: oldGeneration() });
  assert.equal((await worker.handle(`${ORIGIN}/assets/old.js`)).body, 'OLD-ASSET');
  assert.deepEqual(worker.network, []);
  assert.equal((await worker.handle(`${ORIGIN}/assets/new.js`)).body, '/assets/new.js');
  assert.deepEqual(worker.entries(ASSET_CACHE), [['/assets/new.js', '/assets/new.js']]);
});

test('a script or style whose name carries no hash is asked of the network each time, and answers from its last copy with no connection', async () => {
  let online = true, version = 'OLD';
  const worker = boot({ cached: { ...oldGeneration(), [ASSET_CACHE]: { '/appearance.js': reply('KEPT-BEFORE'), '/assets/lazy.js': reply('KEPT-HASHED'),
    '/fonts/inter.woff2': reply('KEPT-FACE') } },
    fetches: (url) => { if (!online) throw new TypeError('offline'); return reply(`${version}:${url}`); } });
  assert.equal((await worker.handle(`${ORIGIN}/appearance.js`, { destination: 'script' })).body, 'OLD:/appearance.js');
  version = 'NEW';
  assert.equal((await worker.handle(`${ORIGIN}/appearance.js`, { destination: 'script' })).body, 'NEW:/appearance.js');
  assert.equal((await worker.handle(`${ORIGIN}/chrome.css`, { destination: 'style' })).body, 'NEW:/chrome.css');
  assert.deepEqual(worker.network.map(({ key, options }) => [key, options.cache]),
    [['/appearance.js', 'no-cache'], ['/appearance.js', 'no-cache'], ['/chrome.css', 'no-cache']]);
  assert.equal((await worker.handle(`${ORIGIN}/assets/lazy.js`, { destination: 'script' })).body, 'KEPT-HASHED');
  assert.equal((await worker.handle(`${ORIGIN}/fonts/inter.woff2`, { destination: 'font' })).body, 'KEPT-FACE');
  assert.equal((await worker.handle(`${ORIGIN}/assets/old.js`, { destination: 'script' })).body, 'OLD-ASSET');
  assert.equal(worker.network.length, 3);
  online = false;
  assert.equal((await worker.handle(`${ORIGIN}/appearance.js`, { destination: 'script' })).body, 'NEW:/appearance.js');
  assert.equal((await worker.handle(`${ORIGIN}/chrome.css`, { destination: 'style' })).body, 'NEW:/chrome.css');
  await assert.rejects(worker.handle(`${ORIGIN}/never-seen.js`, { destination: 'script' }), /offline/);
});

test('model weights are kept in their own cache after first use and answer from it with no connection', async () => {
  let online = true;
  const worker = boot({ fetches: (url) => {
    if (!online) throw new TypeError('offline');
    return url === '/models/missing.onnx' ? reply('missing', { ok: false, status: 404 }) : reply(`WEIGHTS:${url}`);
  } });
  const weights = `${ORIGIN}/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx`;
  assert.equal((await worker.handle(weights)).body, 'WEIGHTS:/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx');
  assert.equal((await worker.handle(`${ORIGIN}/models/missing.onnx`)).status, 404);
  assert.deepEqual(worker.entries('windmill-models-v1'),
    [['/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx', 'WEIGHTS:/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx']]);
  online = false;
  assert.equal((await worker.handle(weights)).body, 'WEIGHTS:/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx');
  assert.deepEqual(worker.network.map(({ key }) => key),
    ['/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx', '/models/missing.onnx']);
  await assert.rejects(worker.handle(`${ORIGIN}/models/missing.onnx`), { name: 'TypeError', message: 'offline' });
});

test('weights the browser will not keep are still served, and every page the worker controls is told', async () => {
  const weights = `${ORIGIN}/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx`;
  for (const refusal of [{ putFails: (name) => name === 'windmill-models-v1' }, { openFails: (name) => name === 'windmill-models-v1' }]) {
    const worker = boot({ ...refusal, fetches: (url) => reply(`WEIGHTS:${url}`) });
    assert.deepEqual({ served: (await worker.handle(weights)).body, kept: worker.entries('windmill-models-v1'), told: worker.told }, {
      served: 'WEIGHTS:/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx', kept: [],
      told: [{ page: 0, message: { type: 'model-not-kept' } }, { page: 1, message: { type: 'model-not-kept' } }],
    });
  }
  const keeping = boot({ fetches: (url) => reply(`WEIGHTS:${url}`) });
  await keeping.handle(weights);
  assert.deepEqual(keeping.told, []);
});

test('weights that answered from another address are served and kept nowhere', async () => {
  const worker = boot({ fetches: () => reply('<html>sign in</html>', { redirected: true }) });
  assert.equal((await worker.handle(`${ORIGIN}/models/Xenova/bge-small-en-v1.5/onnx/model_quantized.onnx`)).body, '<html>sign in</html>');
  assert.deepEqual({ kept: worker.entries('windmill-models-v1'), told: worker.told }, { kept: [], told: [] });
});

test('every activation drops an older model cache, whether or not a new shell stages', async () => {
  const worker = boot({ fetches: deployment('same') });
  await worker.activate();
  worker.stores.set('windmill-models-v0', new Map([['/models/model.onnx', reply('OLD-WEIGHTS')]]));
  worker.stores.set('windmill-models-v1', new Map([['/models/model.onnx', reply('WEIGHTS')]]));
  await worker.activate();
  assert.deepEqual({ old: worker.stores.has('windmill-models-v0'), current: worker.entries('windmill-models-v1') },
    { old: false, current: [['/models/model.onnx', 'WEIGHTS']] });
});

test('activation forgets the library\'s own copy of the weights and staging keeps the worker\'s', async () => {
  const kept = { '/models/model.onnx': reply('WEIGHTS') };
  const worker = boot({ fetches: deployment('new'), cached: { ...oldGeneration(), 'windmill-models-v1': kept, 'transformers-cache': kept } });
  await worker.activate();
  assert.deepEqual(worker.entries('windmill-models-v1'), [['/models/model.onnx', 'WEIGHTS']]);
  assert.equal(worker.stores.has('transformers-cache'), false);
});

test('icons use their cache while refreshing behind it', async () => {
  const worker = boot({ cached: { [ICON_CACHE]: { '/favicon.svg': reply('CACHED') } } });
  assert.equal((await worker.handle(`${ORIGIN}/favicon.svg`)).body, 'CACHED');
  assert.equal((await worker.handle(`${ORIGIN}/site.webmanifest`)).body, '/site.webmanifest');
  assert.deepEqual(worker.network.map(({ key }) => key), ['/favicon.svg', '/site.webmanifest']);
});

test('cache open, write and read failures never cost the network response', async () => {
  for (const failures of [{ openFails: true }, { putFails: true }, { matchFails: true }]) {
    const worker = boot({ ...failures, fetches: (url) => reply(`NETWORK:${url}`), cached: oldGeneration() });
    for (const [url, mode] of [['/', 'navigate'], ['/assets/new.js', 'no-cors'], ['/favicon.svg', 'no-cors']]) {
      assert.equal((await worker.handle(`${ORIGIN}${url}`, { mode })).body, `NETWORK:${url}`);
    }
  }
});

test('activation stages all required assets before publishing one atomic shell pointer', async () => {
  const worker = boot({ fetches: deployment('new'), cached: { ...oldGeneration(), 'unrelated-cache': { '/': reply('OTHER') } } });
  await worker.activate();
  const pointer = await worker.pointer();
  assert.deepEqual(pointer, { current: pointer.current, previous: 'windmill-generation-old' });
  assert.deepEqual(worker.entries(pointer.current).sort(), [
    ['/', '<script src="/assets/new.js"></script>'], ['/assets/new.css', 'new:/assets/new.css'], ['/assets/new.js', 'new:/assets/new.js'],
  ]);
  assert.deepEqual(worker.entries('windmill-generation-old'), [['/', 'OLD-SHELL'], ['/assets/old.js', 'OLD-ASSET']]);
  assert.deepEqual(worker.entries('unrelated-cache'), [['/', 'OTHER']]);
  assert.equal(worker.claimed.count, 1);
});

test('missing, crashed, stalled and refused asset writes retain the previous complete shell', async () => {
  for (const failure of [() => reply('missing', { ok: false, status: 404 }), () => { throw new TypeError('crash'); },
    () => new Promise(() => {}), () => ({ ...reply('stalled-body'), clone: () => ({ arrayBuffer: () => new Promise(() => {}) }) })]) {
    const worker = boot({ fetches: deployment('new', failure), cached: oldGeneration(), timeout: 10 });
    assert.deepEqual(await worker.refresh(), { ok: false });
    assert.deepEqual(await worker.pointer(), { current: 'windmill-generation-old' });
    assert.deepEqual([...worker.stores.keys()].filter((name) => name.startsWith('windmill-generation-')), ['windmill-generation-old']);
    assert.equal(worker.entries('windmill-generation-old')[0][1], 'OLD-SHELL');
  }
  for (const failures of [
    { putFails: (name) => name.startsWith('windmill-generation-') },
    { putFails: (_name, key) => key === POINTER },
    { matchFails: (name) => name.startsWith('windmill-generation-') && name !== 'windmill-generation-old' },
  ]) {
    const worker = boot({ ...failures, fetches: deployment('new'), cached: oldGeneration() });
    assert.deepEqual(await worker.refresh(), { ok: false });
    assert.deepEqual(await worker.pointer(), { current: 'windmill-generation-old' });
  }
});

test('an invalid manifest or a deploy mismatch cannot replace a complete shell', async () => {
  for (const body of ['broken-json', '["/assets/new.js", "/assets/new.css"]', '{"shell":[],"locales":{}}', '{"shell":["/assets/other.js"],"locales":{}}',
    '{"shell":["https://evil.example/asset.js"],"locales":{}}', '{"shell":[42],"locales":{}}', '{"shell":["/assets/new.js","/assets/new.css"]}',
    '{"shell":["/assets/new.js","/assets/new.css"],"locales":{"de":["https://evil.example/de.js"]}}']) {
    const worker = boot({ cached: oldGeneration(), fetches: (url) => url === '/offline-assets.json' ? reply(body) : deployment('new')(url) });
    assert.deepEqual(await worker.refresh(), { ok: false });
    assert.deepEqual(await worker.pointer(), { current: 'windmill-generation-old' });
  }
});

test('same-deploy warming verifies and reuses its complete generation', async () => {
  const worker = boot({ fetches: deployment('new') });
  await worker.activate();
  const pointer = await worker.pointer();
  worker.network.length = 0;
  await worker.warm();
  assert.deepEqual(await worker.pointer(), pointer);
  assert.deepEqual(worker.network.map(({ key }) => key), ['/', '/offline-assets.json']);
});

test('simultaneous warm and explicit refresh share one staged deployment', async () => {
  const worker = boot({ fetches: deployment('new') });
  const [_, answer] = await Promise.all([worker.warm(), worker.refresh()]);
  assert.deepEqual(answer, { ok: true });
  assert.equal(worker.network.filter(({ key }) => key === '/').length, 1);
  assert.equal(worker.stores.size, 2);
});

test('activation claims the page even when storage refuses staging', async () => {
  const worker = boot({ openFails: true, putFails: true });
  await worker.activate();
  assert.equal(worker.claimed.count, 1);
});

test('development modules refresh online and survive offline with the warmed shell', async () => {
  let online = true, moduleVersion = 'OLD';
  const worker = boot({ fetches: (url) => {
    if (!online) throw new TypeError('offline');
    return reply(url === '/' ? '<script src="/@vite/client"></script><script src="/src/main.jsx"></script>' : `${moduleVersion}:${url}`);
  } });
  await worker.warm(['/src/main.jsx', '/@vite/client', '/src/products/gym/GymApp.jsx']);
  moduleVersion = 'NEW';
  assert.equal((await worker.handle(`${ORIGIN}/src/main.jsx`)).body, 'NEW:/src/main.jsx');
  online = false;
  assert.equal((await worker.handle(`${ORIGIN}/src/main.jsx`)).body, 'NEW:/src/main.jsx');
  assert.match((await worker.handle(`${ORIGIN}/`, { mode: 'navigate' })).body, /\/src\/main.jsx/);
});

function chunk(modules, imports = [], dynamicImports = [], assets = [], css = []) {
  return { type: 'chunk', modules: Object.fromEntries(modules.map((name) => [name.startsWith('/') ? name : `/web/src/${name}`, {}])), code: 'code',
    imports, dynamicImports, viteMetadata: { importedAssets: new Set(assets), importedCss: new Set(css) } };
}
test('precache follows the shell and room graph, its face included, excluding neural runtime and unrelated assets, and names each language\'s catalogs apart', () => {
  const bundle = {
    'assets/main.js': { ...chunk(['main.jsx', 'shell/i18n/entry/en.json'], [], ['assets/gym.js', 'assets/journal.js', 'assets/showcase.js', 'assets/i18n-entry-de.js'], ['assets/inter.woff2']), isEntry: true },
    'assets/i18n-entry-de.js': chunk(['shell/i18n/entry/de.json', 'design-system/i18n/de.json']),
    'assets/inter.woff2': { type: 'asset', source: 'font', originalFileNames: ['node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2'] },
    'assets/gym.js': chunk(['products/gym/GymApp.jsx'], [], ['assets/i18n-gym-de.js', 'assets/i18n-gym-pt-BR.js'], [], ['assets/gym.css']),
    'assets/i18n-gym-de.js': chunk(['products/gym/i18n/de.json']),
    'assets/i18n-gym-pt-BR.js': chunk(['products/gym/i18n/pt-BR.json']),
    'assets/journal.js': chunk(['products/journal/JournalApp.jsx', 'products/journal/search/neural/neuralEmbedder.js'], [], ['assets/neural.js']),
    'assets/neural.js': chunk(['/web/node_modules/@huggingface/transformers/dist/transformers.web.js'], [], [], ['assets/worker.js']),
    'assets/showcase.js': chunk(['showcase/Showcase.jsx']),
    'assets/gym.css': { type: 'asset', source: 'style' }, 'assets/worker.js': { type: 'asset', source: 'runtime' },
    'assets/runtime.wasm': { type: 'asset', source: new Uint8Array(25 * 1024 * 1024) },
    'assets/unrelated.png': { type: 'asset', source: 'image' }, 'fonts.css': { type: 'asset', source: 'fonts' },
    'fonts/a.woff2': { type: 'asset', source: 'font' }, 'index.html': { type: 'asset', source: 'shell' },
  };
  let manifest;
  offlineShell().generateBundle.call({ emitFile: (file) => { manifest = JSON.parse(file.source); } }, {}, bundle);
  assert.deepEqual(manifest, {
    shell: ['/assets/gym.css', '/assets/gym.js', '/assets/inter.woff2', '/assets/journal.js', '/assets/main.js'],
    locales: { en: [], de: ['/assets/i18n-entry-de.js', '/assets/i18n-gym-de.js'], es: [], fr: [], 'pt-BR': ['/assets/i18n-gym-pt-BR.js'], ru: [], bn: [], id: [] },
  });
});

test('the build refuses a shell and room graph over the fixed precache budget, its largest language included', () => {
  const under = 'x'.repeat(PRECACHE_BUDGET - 1024 - 'shell'.length);
  const bundle = (catalogs) => ({
    'assets/main.js': { ...chunk(['main.jsx'], [], ['assets/i18n-entry-de.js', 'assets/i18n-entry-bn.js']), isEntry: true, code: under },
    'assets/i18n-entry-de.js': { ...chunk(['shell/i18n/entry/de.json']), code: 'x'.repeat(catalogs.de) },
    'assets/i18n-entry-bn.js': { ...chunk(['shell/i18n/entry/bn.json']), code: 'x'.repeat(catalogs.bn) },
    'index.html': { type: 'asset', source: 'shell' },
  });
  const emitted = [];
  offlineShell().generateBundle.call({ emitFile: (file) => emitted.push(file.fileName) }, {}, bundle({ de: 1000, bn: 1024 }));
  assert.deepEqual(emitted, ['offline-assets.json']);
  assert.throws(() => offlineShell().generateBundle.call({ emitFile() { assert.fail('must refuse oversized manifest'); } }, {}, bundle({ de: 1000, bn: 1025 })),
    /precache 4194305 bytes exceeds 4194304-byte budget/);
});

test('the worker stages the shell with the catalogs of the language its pages speak, as the pages resolve it', async () => {
  const locales = { en: [], de: ['/assets/i18n-de.js'], 'pt-BR': ['/assets/i18n-pt-BR.js'], id: ['/assets/i18n-id.js'] };
  const requests = [['de-AT', 'en'], ['pt-PT'], ['in'], ['en-GB', 'de'], ['ja'], undefined];
  const staged = [];
  for (const languages of requests) {
    const worker = boot({ languages, fetches: (url) => {
      if (url === '/') return reply('<script src="/assets/new.js"></script>');
      if (url === '/offline-assets.json') return reply(JSON.stringify({ shell: ['/assets/new.js'], locales }));
      return reply(`new:${url}`);
    } });
    assert.deepEqual(await worker.refresh(), { ok: true });
    staged.push(worker.entries((await worker.pointer()).current).map(([key]) => key).filter((key) => key.startsWith('/assets/')).sort());
  }
  assert.deepEqual(staged, [
    ['/assets/i18n-de.js', '/assets/new.js'], ['/assets/i18n-pt-BR.js', '/assets/new.js'], ['/assets/i18n-id.js', '/assets/new.js'],
    ['/assets/new.js'], ['/assets/new.js'], ['/assets/new.js'],
  ]);
  assert.deepEqual(requests.map((languages) => resolveLocale(languages ?? [], Object.keys(locales))), ['de', 'pt-BR', 'id', 'en', 'en', 'en']);
});
