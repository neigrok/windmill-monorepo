// A shell is promoted only after every required room asset, and the catalogs of the language its pages speak, are durable
// in the same generation.
// API calls keep their own network door. Cache refusal never fails a network reply.

const SHELL_CACHE = 'windmill-shell-v2';
const ASSET_CACHE = 'windmill-assets-v2';
const ICON_CACHE = 'windmill-icons-v2';
// Search by meaning's weights, kept after their first use and never staged with the shell. A model's weights live at
// fixed addresses, so new bytes at an address it already serves take a new name here, and activation drops the old one.
const MODEL_CACHE_PREFIX = 'windmill-models-';
const MODEL_CACHE = `${MODEL_CACHE_PREFIX}v1`;
// The copy the library kept for itself before this worker kept the weights.
const LIBRARY_MODEL_CACHE = 'transformers-cache';
const GENERATION_PREFIX = 'windmill-generation-';
const POINTER = '/offline-generation';
// The servers' API paths, the C++ backend's and each product's service (test/sw.test.mjs holds them to the registry's), which
// the worker never handles.
const API_PATHS = ['/v1/', '/roadmap/v1/', '/journal/v1/', '/gym/v1/'];
const ICON_PATHS = [
  '/brand-logo.svg', '/brand-mark.svg', '/brand-mark-night.svg', '/site.webmanifest', '/icon-192.png', '/icon-512.png',
  '/apple-touch-icon.png', '/favicon.ico', '/favicon.svg', '/favicon-32.png',
];
// The marks a page draws in its first paint are kept at activation, so a page offline after one visit still draws them.
const MARKS = ['/brand-mark.svg', '/brand-mark-night.svg'];
let priming;

// A request sent as the page hides cannot wait on the fetch handler: it would fall back to the network after the page is gone.
self.addEventListener('install', (event) => {
  self.skipWaiting();
  if (event.addRoutes) {
    const routes = API_PATHS.map((path) => ({ condition: { urlPattern: new URLPattern({ pathname: `${path}*` }) }, source: 'network' }));
    event.waitUntil(event.addRoutes(routes).catch(() => {}));
  }
});
self.addEventListener('activate', (event) => {
  event.waitUntil((async () => {
    const names = await caches.keys().catch(() => []);
    await Promise.all(names.filter((name) => name === LIBRARY_MODEL_CACHE || (name.startsWith(MODEL_CACHE_PREFIX) && name !== MODEL_CACHE))
      .map((name) => caches.delete(name).catch(() => {})));
    await primeShell().catch(() => {});
    await Promise.all(MARKS.map(async (url) => {
      if (await kept(ICON_CACHE, url)) return;
      const response = await network(url, 'reload', true).catch(() => null);
      if (response?.ok && !response.redirected) await keep(ICON_CACHE, url, response);
    }));
    await self.clients.claim();
  })());
});

// Whether the browser kept the response; a refusal never reaches the reply.
async function keep(cacheName, key, response) {
  const cache = await caches.open(cacheName).catch(() => null);
  return cache ? cache.put(key, response).then(() => true, () => false) : false;
}

async function kept(cacheName, key) {
  const cache = await caches.open(cacheName).catch(() => null);
  return cache ? await cache.match(key, { ignoreVary: true }).catch(() => null) : null;
}

async function generations() {
  return await kept(SHELL_CACHE, POINTER).then((response) => response?.json()).catch(() => null) ?? {};
}

async function shell() {
  const { current } = await generations();
  return current ? kept(current, '/') : kept(SHELL_CACHE, '/');
}

function localAsset(raw) {
  const url = new URL(raw, self.location.origin);
  return url.origin === self.location.origin && !API_PATHS.some((path) => url.pathname.startsWith(path))
    && !url.pathname.startsWith('/models/') ? url.pathname + url.search : null;
}

// The language the pages speak, as src/platform/i18n/index.js resolves it from this browser's languages: the first the
// manifest holds catalogs for, matched by language alone (`in` is Indonesian), else the first it names, the source
// language, whose catalogs are in the shell.
function pageLanguage(locales) {
  const languageOf = (tag) => {
    const language = String(tag).toLowerCase().replace(/_/g, '-').split('-')[0];
    return language === 'in' ? 'id' : language;
  };
  for (const tag of self.navigator?.languages ?? []) {
    const shipped = locales.find((locale) => languageOf(locale) === languageOf(tag));
    if (shipped) return shipped;
  }
  return locales[0];
}

function primeShell(urls = []) {
  if (priming) return priming;
  const stage = () => stageShell(urls);
  priming = (self.navigator?.locks ? self.navigator.locks.request('windmill-offline-shell', stage) : stage())
    .finally(() => { priming = null; });
  return priming;
}

async function stageShell(urls) {
  const response = await network('/', 'reload', true);
  if (!response.ok || response.redirected) throw new Error('offline-shell-response');
  const html = await response.clone().text();
  const development = html.includes('/@vite/client');
  const manifestResponse = development ? null : await network('/offline-assets.json', 'reload', true);
  if (manifestResponse && (!manifestResponse.ok || manifestResponse.redirected)) throw new Error('offline-shell-manifest');
  const manifest = development ? { shell: urls.map(localAsset).filter(Boolean), locales: {} } : await manifestResponse.json();
  const assets = (list) => Array.isArray(list) && list.every((url) => typeof url === 'string' && localAsset(url) === url);
  if (!assets(manifest?.shell) || manifest.shell.length === 0 || typeof manifest.locales !== 'object' || manifest.locales === null
    || !Object.values(manifest.locales).every(assets)) {
    throw new Error('offline-shell-manifest');
  }
  const locales = Object.keys(manifest.locales);
  const required = [...new Set([...manifest.shell, ...(locales.length ? manifest.locales[pageLanguage(locales)] : [])])];
  const references = [...html.matchAll(/(?:src|href)=["'](\/[^"']+)["']/g)].map((match) => match[1])
    .filter((url) => /^(\/assets\/|\/@|\/src\/)/.test(url));
  if (references.some((url) => !required.includes(url))) throw new Error('offline-shell-generation-mismatch');

  const previous = await generations();
  if (previous.current && await kept(previous.current, '/').then((cached) => cached?.text()) === html
    && (await Promise.all(required.map((url) => kept(previous.current, url)))).every((asset) => asset?.ok)) return true;

  const name = `${GENERATION_PREFIX}${Date.now()}-${Math.random().toString(36).slice(2)}`;
  try {
    const cache = await caches.open(name);
    const writes = await Promise.allSettled(required.map(async (url) => {
      const asset = await network(url, 'reload', true);
      if (!asset.ok || asset.redirected) throw new Error('offline-shell-asset');
      await cache.put(url, asset);
    }));
    if (writes.some((write) => write.status === 'rejected')) throw new Error('offline-shell-assets');
    const verified = await Promise.all(required.map((url) => cache.match(url, { ignoreVary: true })));
    if (verified.some((asset) => !asset?.ok)) throw new Error('offline-shell-incomplete');
    await cache.put('/', response);
    if (!(await cache.match('/'))?.ok) throw new Error('offline-shell-incomplete');
    const pointerCache = await caches.open(SHELL_CACHE);
    await pointerCache.put(POINTER, new Response(JSON.stringify({ current: name, previous: previous.current })));
    // Preserve the immediately previous complete generation for pages still using its chunks.
    const names = await caches.keys().catch(() => []);
    await Promise.all(names.filter((entry) => entry.startsWith('windmill-')
      && ![SHELL_CACHE, ASSET_CACHE, ICON_CACHE, MODEL_CACHE, name, previous.current].includes(entry))
      .map((entry) => caches.delete(entry).catch(() => {})));
    return true;
  } catch (error) {
    await caches.delete(name).catch(() => {});
    throw error;
  }
}

self.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin || API_PATHS.some((path) => url.pathname.startsWith(path))) return;
  // The way back from Apple into the Android app holds a code, and offline the shell would take it into the web app.
  if (url.pathname === '/signin/apple') return;
  if (url.pathname.startsWith('/models/')) {
    event.respondWith(modelFile(event));
    return;
  }
  if (request.mode === 'navigate') {
    event.respondWith(navigation(request));
    return;
  }
  if (url.pathname.startsWith('/assets/') || ['script', 'style', 'font', 'worker'].includes(request.destination)
    || url.pathname.startsWith('/src/') || url.pathname.startsWith('/@') || url.pathname.startsWith('/node_modules/')) {
    event.respondWith(scriptStyleOrFont(request));
    return;
  }
  if (ICON_PATHS.includes(url.pathname)) event.respondWith(icon(request));
});

async function navigation(request) {
  try { return await network(request, 'reload'); }
  catch (error) {
    const cached = await shell();
    if (cached) return cached;
    throw error;
  }
}

// A file a complete generation staged answers as staged. Past that, only a content-hashed name under /assets/ and a font
// keep their bytes for good: any other script or style (/appearance.js, /chrome.css) is asked of the network each time,
// revalidated past the HTTP cache, and answers from its last copy only with no connection.
async function scriptStyleOrFont(request) {
  const url = new URL(typeof request === 'string' ? request : request.url, self.location.origin);
  const development = /^\/(src|@|node_modules)\//.test(url.pathname);
  const fixed = url.pathname.startsWith('/assets/') || /\.woff2?$/.test(url.pathname);
  const { current, previous } = await generations();
  let cached = development ? await kept(ASSET_CACHE, request) : null;
  if (!cached && current) cached = await kept(current, request);
  if (!cached && previous) cached = await kept(previous, request);
  if (cached && !development) return cached;
  if (!cached) cached = await kept(ASSET_CACHE, request);
  if (cached && fixed) return cached;
  try {
    const response = await network(request, fixed || development ? undefined : 'no-cache');
    if (response.ok) await keep(ASSET_CACHE, request, response.clone());
    return response;
  } catch (error) {
    if (cached) return cached;
    throw error;
  }
}

// No deadline: weights are tens of megabytes, and the page waits on them only for search by meaning. A redirect is kept
// nowhere: what answered is not the address asked for. Weights the browser would not keep are told to the pages, whose
// search says so.
async function modelFile(event) {
  const cached = await kept(MODEL_CACHE, event.request);
  if (cached) return cached;
  const response = await fetch(event.request);
  if (response.ok && !response.redirected) {
    event.waitUntil(keep(MODEL_CACHE, event.request, response.clone()).then(async (stored) => {
      if (stored) return;
      const pages = await self.clients.matchAll({ type: 'window' }).catch(() => []);
      for (const page of pages) page.postMessage({ type: 'model-not-kept' });
    }));
  }
  return response;
}

async function icon(request) {
  const cached = await kept(ICON_CACHE, request);
  const refresh = network(request).then(async (response) => {
    if (response.ok) await keep(ICON_CACHE, request, response.clone());
    return response;
  });
  if (cached) { refresh.catch(() => {}); return cached; }
  return refresh;
}

self.addEventListener('message', (event) => {
  if (event.data?.type === 'refresh-shell') {
    event.waitUntil(primeShell().then(() => event.ports?.[0]?.postMessage({ ok: true }),
      () => event.ports?.[0]?.postMessage({ ok: false })));
    return;
  }
  if (event.data?.type !== 'warm' || !Array.isArray(event.data.urls)) return;
  event.waitUntil(Promise.all([primeShell(event.data.urls).catch(() => {}), ...event.data.urls.map(localAsset)
    .filter(Boolean).map((url) => scriptStyleOrFont(url).catch(() => {}))]));
});

async function network(request, cache, complete = false) {
  const controller = new AbortController();
  let timer;
  try {
    return await Promise.race([
      fetch(request, { signal: controller.signal, ...(cache ? { cache } : {}) }).then(async (response) => {
        if (complete) await response.clone().arrayBuffer();
        return response;
      }),
      new Promise((_, reject) => { timer = setTimeout(() => {
        controller.abort();
        reject(new Error('offline-shell-timeout'));
      }, 5000); }),
    ]);
  } finally { clearTimeout(timer); }
}
