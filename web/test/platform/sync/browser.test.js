import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { once } from 'node:events';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { versionOneFixture } from './store-v1.js';
import { catalogImports } from '../../../scripts/catalogs.js';

let server, browser, origin;
const root = fileURLToPath(new URL('../../../', import.meta.url));
const referencePath = fileURLToPath(new URL('../../../../packages/api-contract/sync/reference/', import.meta.url));
const registryPath = fileURLToPath(new URL('../../../../packages/api-contract/sync/probe.registry.json', import.meta.url));
const testHtml = '<!doctype html><title>Sync engine test</title>';
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-sync-test`, plugins: [catalogImports(), { name: 'sync-test-page', configureServer(server) {
    server.middlewares.use('/sync-test', (_request, response) => { response.setHeader('Content-Type', 'text/html'); response.end(testHtml); });
  } }], server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../', import.meta.url))] } } });
  const listening = once(server.httpServer, 'listening');
  server.httpServer.listen(0, '127.0.0.1');
  await listening;
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ channel: 'chromium', headless: true, ignoreDefaultArgs: ['--disable-back-forward-cache'] });
})();
after(async () => { await ready; await browser?.close(); await server?.close(); });

async function freshContext() {
  await ready;
  return browser.newContext();
}

async function serving(path = '/sync-test') {
  const url = `${origin}${path}`;
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(5000) });
    assert.equal(response.status, 200);
    assert.equal(await response.text(), testHtml);
  } catch (error) {
    throw new Error(`Sync test dev server is not serving ${url} before browser navigation`, { cause: error });
  }
}

async function crashRenderer(page) {
  const cdp = await page.context().newCDPSession(page);
  let pid;
  try {
    const { frameTree } = await cdp.send('Page.getFrameTree');
    cdp.on('Tracing.dataCollected', ({ value }) => {
      for (const event of value) {
        if (event.name !== 'TracingStartedInBrowser') continue;
        const frame = event.args?.data?.frames?.find(({ frame }) => frame === frameTree.frame.id);
        if (frame) pid = frame.processId;
      }
    });
    await cdp.send('Tracing.start', { categories: 'disabled-by-default-devtools.timeline', transferMode: 'ReportEvents' });
    const complete = once(cdp, 'Tracing.tracingComplete');
    await cdp.send('Tracing.end');
    await complete;
  } finally { await cdp.detach(); }
  assert.ok(Number.isSafeInteger(pid) && pid > 0, 'CDP trace did not identify the target renderer PID');
  const system = await browser.newBrowserCDPSession();
  try {
    const { processInfo } = await system.send('SystemInfo.getProcessInfo');
    assert.ok(processInfo.some((process) => process.type === 'renderer' && process.id === pid), `Target PID ${pid} is not a live Chromium renderer`);
  } finally { await system.detach(); }
  const crash = page.waitForEvent('crash');
  crash.catch(() => {});
  process.kill(pid, 'SIGKILL');
  await crash;
}

// `newer` opens the device store one IndexedDB version up, as a build of the next store version does.
async function open(context, name, { newer = false } = {}) {
  await serving();
  const page = await context.newPage();
  await page.goto(`${origin}/sync-test`);
  await page.evaluate(async ({ name, newer, registryPath, referencePath }) => {
    const { BrowserSyncEngine } = await import('/src/platform/sync/engine.js');
    const { IndexedDBStore, STORE_VERSION, StoreName } = await import('/src/platform/sync/store.js');
    const { Registry } = await import(`/@fs${referencePath}core/registry.js`);
    const probe = await (await fetch(`/@fs${registryPath}`)).json();
    const storeName = new StoreName(name);
    window.requests = 0; window.failures = []; window.events = []; window.steps = [];
    const store = newer ? await IndexedDBStore.open({ name: storeName, version: STORE_VERSION + 1, newReplicaId: () => 'rp_00000000000000000000000000000001' }) : undefined;
    window.engine = await BrowserSyncEngine.open({ storeName, store, registry: new Registry(probe),
      transport: { request() { window.requests++; throw new Error('offline'); }, openLive() { throw new Error('offline'); } },
      telemetry: { failure: (name) => window.failures.push(name), event: (name, { outcome }) => window.steps.push(`${name}:${outcome}`) } });
    engine.onEvent((event) => events.push(event));
    window.observation = engine.observe('self/probe');
    await engine.start();
  }, { name, newer, registryPath, referencePath });
  return page;
}
async function leader(pages) {
  for (let i = 0; i < 100; i++) {
    const states = await Promise.all(pages.map((page) => page.evaluate(() => !!engine.leader)));
    if (states.filter(Boolean).length === 1) return states.indexOf(true);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  assert.fail('exactly one leader was not elected');
}

const gesture = (page, id) => page.evaluate((id) => engine.commit('self/probe', [{ op: 'create', t: 'card', id, f: { title: 'private' } }], { hold: true }), id);

for (const abort of [false, true]) test(`Chromium: every real v1 row survives ${abort ? 'an aborted upgrade and retry' : 'upgrade'} and reopen`, async () => {
  const context = await freshContext();
  try {
    const page = await context.newPage();
    await page.goto(`${origin}/sync-test`);
    const { records, expected } = versionOneFixture();
    const result = await page.evaluate(async ({ records, abort }) => {
      const { IndexedDBStore, StoreName } = await import('/src/platform/sync/store.js');
      const name = new StoreName('migration');
      const database = await new Promise((resolve, reject) => {
        const request = indexedDB.open(name.database(), 1);
        request.onupgradeneeded = () => request.result.createObjectStore('records', { keyPath: 'key' });
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
      await new Promise((resolve, reject) => {
        const transaction = database.transaction('records', 'readwrite');
        for (const record of records) transaction.objectStore('records').put(record);
        transaction.oncomplete = resolve;
        transaction.onabort = () => reject(transaction.error);
      });
      database.close();
      const newReplicaId = () => { throw new Error('existing device must survive'); };
      let aborted = null, migratedRows = 0, interrupted;
      if (abort) {
        const interrupt = { open(name, version) {
          const request = indexedDB.open(name, version);
          request.addEventListener('upgradeneeded', () => {
            interrupted = request.result;
            const transaction = request.transaction;
            const cursor = transaction.objectStore('records').openCursor();
            cursor.onsuccess = () => {
              const moved = transaction.objectStore('rows').count();
              moved.onsuccess = () => {
                migratedRows = moved.result;
                if (migratedRows) transaction.abort();
                else cursor.result?.continue();
              };
            };
          });
          return request;
        } };
        try { await IndexedDBStore.open({ indexedDB: interrupt, name, newReplicaId }); }
        catch (error) { aborted = `${error.operation}:${error.cause.name}`; }
        let closed;
        try { interrupted.transaction('records'); } catch (error) { closed = error.name; }
        if (closed !== 'InvalidStateError') throw new Error('an aborted upgrade left its connection open');
        const original = await new Promise((resolve, reject) => {
          const request = indexedDB.open(name.database(), 1);
          request.onsuccess = () => resolve(request.result);
          request.onerror = () => reject(request.error);
        });
        let retained;
        try {
          retained = await new Promise((resolve, reject) => {
            const transaction = original.transaction('records');
            const request = transaction.objectStore('records').getAll();
            transaction.oncomplete = () => resolve(request.result);
            transaction.onabort = () => reject(transaction.error);
          });
        } finally { original.close(); }
        if (!migratedRows) throw new Error('the upgrade must abort after migrating a row');
        if (JSON.stringify(retained.sort((a, b) => a.key.localeCompare(b.key))) !== JSON.stringify(records.toSorted((a, b) => a.key.localeCompare(b.key)))) throw new Error('an aborted upgrade lost v1 rows');
      }
      const snapshots = [];
      for (let opened = 0; opened < 2; opened++) {
        const store = await IndexedDBStore.open({ name, newReplicaId });
        try { snapshots.push({ version: store.database.version, device: (await store.read()).device.toJSON() }); }
        finally { store.close(); }
      }
      return { aborted, snapshots };
    }, { records, abort });
    assert.deepEqual(result, { aborted: abort ? 'store-upgrade:AbortError' : null, snapshots: [{ version: 4, device: expected }, { version: 4, device: expected }] });
  } finally { await context.close(); }
});

test('Chromium: a blocked open abandons its upgrade, preserves v1 rows and releases retry connections on versionchange', async () => {
  const context = await freshContext();
  try {
    const page = await context.newPage();
    await page.goto(`${origin}/sync-test`);
    const { records, expected } = versionOneFixture();
    const result = await page.evaluate(async ({ records }) => {
      const { IndexedDBStore, STORE_VERSION, StoreName } = await import('/src/platform/sync/store.js');
      const { BrowserSyncEngine } = await import('/src/platform/sync/engine.js');
      const name = new StoreName('blocked-migration');
      const database = await new Promise((resolve, reject) => {
        const request = indexedDB.open(name.database(), 1);
        request.onupgradeneeded = () => request.result.createObjectStore('records', { keyPath: 'key' });
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
      await new Promise((resolve, reject) => {
        const transaction = database.transaction('records', 'readwrite');
        for (const record of records) transaction.objectStore('records').put(record);
        transaction.oncomplete = resolve;
        transaction.onabort = () => reject(transaction.error);
      });
      const newReplicaId = () => { throw new Error('existing device must survive'); };
      const failures = [];
      let releaseInspection = false;
      const inspected = new Promise((resolve, reject) => {
        const transaction = database.transaction('records');
        const read = () => {
          const request = transaction.objectStore('records').count();
          request.onsuccess = () => { if (!releaseInspection) read(); };
        };
        read();
        transaction.oncomplete = resolve;
        transaction.onabort = () => reject(transaction.error);
      });
      database.close();
      let request, abandoned, blocked;
      try {
        await BrowserSyncEngine.open({ storeName: name, newReplicaId, telemetry: { failure: (operation) => failures.push(operation), event() {} },
          indexedDB: { open(name, version) {
            request = indexedDB.open(name, version);
            request.addEventListener('blocked', () => { releaseInspection = true; });
            request.addEventListener('upgradeneeded', () => { abandoned = request.result; });
            return request;
          } } });
      } catch (error) { blocked = error.message; }
      const finished = new Promise((resolve) => {
        request.addEventListener('success', () => resolve('success'));
        request.addEventListener('error', () => resolve(request.error.name));
      });
      const abandonedResult = await finished;
      await inspected;
      let closed;
      try { abandoned.transaction('records'); } catch (error) { closed = error.name; }
      const original = await new Promise((resolve, reject) => {
        const request = indexedDB.open(name.database(), 1);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
      let retained;
      try {
        retained = await new Promise((resolve, reject) => {
          const transaction = original.transaction('records');
          const request = transaction.objectStore('records').getAll();
          transaction.oncomplete = () => resolve(request.result);
          transaction.onabort = () => reject(transaction.error);
        });
      } finally { original.close(); }
      const stores = await Promise.all([1, 2].map(() => IndexedDBStore.open({ name, newReplicaId })));
      const snapshots = await Promise.all(stores.map(async (store) => (await store.read()).device.toJSON()));
      await new Promise((resolve, reject) => {
        const request = indexedDB.open(name.database(), STORE_VERSION + 1);
        request.onsuccess = () => { request.result.close(); resolve(); };
        request.onerror = () => reject(request.error);
        request.onblocked = () => reject(new Error('retry connections did not close on versionchange'));
      });
      return { blocked, failures, abandonedResult, closed, retained, snapshots, storesClosed: stores.map((store) => store.closed) };
    }, { records });
    assert.deepEqual(result, { blocked: 'sync storage blocked', failures: ['storage'], abandonedResult: 'AbortError',
      closed: 'InvalidStateError', retained: records.toSorted((a, b) => a.key < b.key ? -1 : a.key > b.key ? 1 : 0),
      snapshots: [expected, expected], storesClosed: [true, true] });
  } finally { await context.close(); }
});

// A tab of the version-three bundle holds the store as that bundle left it, both `rows` indexes and a card, when this
// bundle opens it; then a version-three bundle opens it again, as a stale page does.
test('Chromium: version 4 closes a version-three tab, drops the generation index keeping every row, and a version-three bundle then fails to open as store-version, saying so', async () => {
  const context = await freshContext();
  try {
    const page = await context.newPage();
    await page.goto(`${origin}/sync-test`);
    const result = await page.evaluate(async ({ registryPath, referencePath }) => {
      const { BrowserSyncEngine } = await import('/src/platform/sync/engine.js');
      const { SyncSession } = await import('/src/platform/sync/session.js');
      const { StoreName } = await import('/src/platform/sync/store.js');
      const { Registry } = await import(`/@fs${referencePath}core/registry.js`);
      const registry = new Registry(await (await fetch(`/@fs${registryPath}`)).json());
      const failures = [];
      const options = { registry, newReplicaId: () => 'rp_00000000000000000000000000000001',
        transport: { request() { throw new Error('offline'); }, openLive() { throw new Error('offline'); } },
        telemetry: { failure: (name) => failures.push(name), event: () => {} } };
      const opened = (name, version, upgrade) => new Promise((resolve, reject) => {
        const request = indexedDB.open(name, version);
        if (upgrade) request.onupgradeneeded = () => upgrade(request.result);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
      const contents = (database) => new Promise((resolve, reject) => {
        const transaction = database.transaction(['records', 'rows']);
        const records = transaction.objectStore('records').getAll(), rows = transaction.objectStore('rows').getAll();
        const indexes = [...transaction.objectStore('rows').indexNames];
        transaction.oncomplete = () => resolve({ version: database.version, indexes, records: records.result, rows: rows.result });
        transaction.onabort = () => reject(transaction.error);
      });

      const source = await BrowserSyncEngine.open({ ...options, storeName: new StoreName('source') });
      await source.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }]);
      const stored = await contents(source.store.database);
      const device = JSON.stringify((await source.store.read()).device.toJSON());
      source.close();
      const olderBundle = new StoreName('older-bundle');
      const older = await opened(olderBundle.database(), 3, (database) => {
        database.createObjectStore('records', { keyPath: 'key' });
        const rows = database.createObjectStore('rows', { keyPath: 'key' });
        rows.createIndex('generation', 'generation');
        rows.createIndex('type', 'type');
      });
      await new Promise((resolve, reject) => {
        const transaction = older.transaction(['records', 'rows'], 'readwrite');
        for (const record of stored.records) transaction.objectStore('records').put(record);
        for (const row of stored.rows) transaction.objectStore('rows').put(row);
        transaction.oncomplete = resolve;
        transaction.onabort = () => reject(transaction.error);
      });
      let olderClosed = false;
      older.onversionchange = () => { olderClosed = true; older.close(); };

      const engine = await BrowserSyncEngine.open({ ...options, storeName: olderBundle });
      const upgraded = await contents(engine.store.database);
      const sameDevice = JSON.stringify((await engine.store.read()).device.toJSON()) === device;
      engine.close();
      const stale = { open: (name) => indexedDB.open(name, 3) };
      const session = new SyncSession({ registry, storeName: olderBundle, base: '', products: ['probe'] });
      const refused = await session.open({ ...options, indexedDB: stale }).then(() => 'opened', (error) => error.operation);
      const kept = await opened(olderBundle.database());
      try {
        return { olderClosed, upgraded: { version: upgraded.version, indexes: upgraded.indexes,
          same: JSON.stringify([upgraded.records, upgraded.rows]) === JSON.stringify([stored.records, stored.rows]) }, sameDevice, refused, session: { error: session.getSnapshot().error, ready: session.getSnapshot().ready }, failures,
          kept: JSON.stringify(await contents(kept)) === JSON.stringify(upgraded) };
      } finally { kept.close(); }
    }, { registryPath, referencePath });
    assert.deepEqual(result, {
      olderClosed: true, upgraded: { version: 4, indexes: ['type'], same: true }, sameDevice: true, refused: 'store-version',
      session: { error: true, ready: false }, failures: ['store-version'], kept: true });
  } finally { await context.close(); }
});

async function accountTransport(page) {
  await page.evaluate(() => {
    engine.setOnline(false);
    window.sentRequests = [];
    window.retryAfterMs = 0;
    window.answer = (response) => {
      const wall = Date.now(), mono = Math.floor(performance.now());
      return { response, timing: { send: { wall, mono, boot: 'browser' }, recv: { wall, mono, boot: 'browser' } } };
    };
    window.hello = () => answer({ status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: Date.now(), schema: engine.registry.version,
      minSchema: engine.registry.minVersion, holdsRecords: { probe: false } } });
    engine.transport.request = async (endpoint, request) => {
      sentRequests.push({ endpoint, at: Date.now(), intents: request?.intents });
      if (endpoint === 'hello') return hello();
      if (endpoint === 'push') {
        if (retryAfterMs) return answer({ status: 503, body: { retryAfterMs } });
        return answer({ status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: Date.now(), lastN: request.intents.at(-1).n,
          results: request.intents.map((intent) => ({ n: intent.n, s: 'ok', seq: 1 })) } });
      }
      throw new Error('pull unavailable');
    };
  });
}

async function signedTabs(context, name) {
  const pages = await Promise.all([open(context, name), open(context, name)]);
  await Promise.all(pages.map(accountTransport));
  assert.equal((await pages[0].evaluate(() => engine.signIn('A'))).complete, true);
  await pages[1].waitForFunction(() => engine.getSnapshot().state === 'bound');
  await leader(pages);
  return pages;
}

test('Chromium: two real tabs elect one leader, fan out durable observations, hand off on close and renderer crash', async () => {
  const context = await freshContext();
  try {
    const pages = await Promise.all([open(context, 'tabs'), open(context, 'tabs')]);
    const first = await leader(pages), second = 1 - first;
    await gesture(pages[second], 'card0001');
    await pages[first].waitForFunction(() => observation.getSnapshot().drawn.length === 1);
    assert.equal(await pages[first].evaluate(() => engine.device.activeReplica.outbox[0].state), 'held');
    const held = await pages[first].evaluate(() => navigator.locks.query());
    assert.equal(held.held.filter((lock) => lock.name.startsWith('wm-sync/tabs@')).length, 1);
    await pages[first].close();
    await pages[second].waitForFunction(() => engine.leader);
    const replacement = await open(context, 'tabs');
    await replacement.waitForFunction(() => !engine.leader);
    await crashRenderer(pages[second]);
    await replacement.waitForFunction(() => engine.leader);
    assert.equal(await replacement.evaluate(() => observation.getSnapshot().drawn.length), 1);
    assert.equal(await replacement.evaluate(() => requests), 0);
    await pages[second].close();
  } finally { await context.close(); }
});

test('Chromium: killing a tab inside an IndexedDB commit preserves the previous pointer, rows, clock and outbox', async () => {
  const context = await freshContext();
  try {
    const writer = await open(context, 'atomic');
    await gesture(writer, 'card0001');
    const reader = await open(context, 'atomic');
    const before = await reader.evaluate(async () => (await engine.store.read()).device.toJSON());
    await writer.evaluate(() => {
      window.stalled = false;
      engine.store.transact((device) => {
        device.activeReplica.meta.hlc.ms = 999999;
        device.activeReplica.deviceRows('probe').rack = 'uncommitted';
        device.activeReplica.putConfirmed('self/probe', { t: 'card', id: 'card0002', seq: 1, rc: 1, ru: 1, born: '1:0:srv', life: ['alive', '1:0:srv'] });
        device.activeReplica.outbox = [];
      }, { beforeCommit: ({ transaction }) => {
        window.stalled = true;
        const table = transaction.objectStore('records');
        const keepAlive = () => { table.get('["head"]').onsuccess = keepAlive; };
        keepAlive();
      } }).catch(() => {});
    });
    await writer.waitForFunction(() => stalled);
    await crashRenderer(writer);
    assert.deepEqual(await reader.evaluate(async () => (await engine.store.read()).device.toJSON()), before);
    await writer.close();
    await reader.evaluate(() => engine.close());
    const reloaded = await open(context, 'atomic');
    assert.equal(await reloaded.evaluate(() => observation.getSnapshot().drawn.length), 1);
    assert.equal(await reloaded.evaluate(() => requests), 0);
  } finally { await context.close(); }
});

test('Chromium: scoped writer latency and pointer swaps stay independent of cached row count', async (t) => {
  const context = await freshContext();
  try {
    const page = await open(context, 'latency');
    const measurements = await page.evaluate(async () => {
      await engine.store.transact((device) => {
        for (let n = 0; n < 4096; n++) device.activeReplica.putConfirmed('tree/b_00000001', { t: 'tag', id: `tag${n}`, seq: 1 });
      });
      const store = await engine.store.reopen();
      const control = await store.transact((device) => { device.activeReplica.meta.authPaused = true; });
      const scoped = await store.transact((device) => { device.activeReplica.putConfirmed('tree/b_00000001', { t: 'tag', id: 'tag0', seq: 2 }); },
        { scopes: [{ scope: 'tree/b_00000001', keys: ['["tag","tag0"]'] }] });
      await store.transact((device) => { device.activeReplica.staging['tree/b_00000001'] = { digest: 'replacement', rows: { replacement: { t: 'tag', id: 'replacement', seq: 3 } } }; });
      const swap = await store.transact((device) => {
        device.activeReplica.confirmed['tree/b_00000001'] = device.activeReplica.staging['tree/b_00000001'].rows;
        delete device.activeReplica.staging['tree/b_00000001'];
      });
      const read = await store.read(['tree/b_00000001']);
      store.close();
      return { control: control.measurement, scoped: scoped.measurement, swap: swap.measurement, rows: read.device.activeReplica.confirmedRows('tree/b_00000001') };
    });
    assert.equal(measurements.control.rowReads, 0);
    assert.equal(measurements.control.rowWrites, 0);
    assert.equal(measurements.scoped.rowReads, 1);
    assert.equal(measurements.scoped.rowWrites, 1);
    assert.equal(measurements.swap.rowReads, 0);
    assert.equal(measurements.swap.rowWrites, 0);
    assert.deepEqual(measurements.rows, [{ t: 'tag', id: 'replacement', seq: 3 }]);
    for (const measurement of [measurements.control, measurements.scoped, measurements.swap]) assert.ok(Number.isFinite(measurement.writerMs));
    t.diagnostic(JSON.stringify({ cacheRows: 4096, ...measurements, rows: 1 }));
  } finally { await context.close(); }
});

test('Chromium: the engine reopens IndexedDB while the browser is offline without a network request', async () => {
  const context = await freshContext();
  try {
    const page = await open(context, 'offline-browser');
    await gesture(page, 'card0001');
    const before = await page.evaluate(() => observation.getSnapshot().drawn);
    await context.setOffline(true);
    const after = await page.evaluate(async () => {
      const Constructor = engine.constructor, registry = engine.registry, transport = engine.transport;
      engine.close();
      window.engine = await Constructor.open({ storeName: engine.store.name, registry, transport, telemetry: { event() {}, failure() {} } });
      window.observation = engine.observe('self/probe');
      await engine.start();
      return { rows: observation.getSnapshot().drawn, online: engine.online, requests };
    });
    assert.deepEqual(after.rows, before);
    assert.equal(after.online, false);
    assert.equal(after.requests, 0);
  } finally { await context.close(); }
});

test('Chromium: a real bfcache restore reopens the engine and keeps existing observations writable', async () => {
  const context = await freshContext();
  try {
    const page = await open(context, 'bfcache-restore');
    const cdp = await context.newCDPSession(page), reasons = [];
    await cdp.send('Page.enable');
    cdp.on('Page.backForwardCacheNotUsed', (event) => reasons.push(event));
    await gesture(page, 'card0001');
    await page.evaluate(() => {
      window.originalEngine = engine;
      window.originalObservation = observation;
      window.restoredFromCache = false;
      window.observed = [];
      observation.subscribe(() => observed.push(observation.getSnapshot().drawn.map((row) => row.id)));
      window.addEventListener('pageshow', (event) => { restoredFromCache = event.persisted; });
    });
    await serving('/sync-test/away');
    await page.goto(`${origin}/sync-test/away`, { waitUntil: 'domcontentloaded', timeout: 5000 });
    assert.deepEqual(await page.evaluate(() => ({ path: location.pathname, ready: document.readyState !== 'loading' })),
      { path: '/sync-test/away', ready: true });
    await serving();
    await page.goBack({ waitUntil: 'commit', timeout: 5000 });
    try { await page.waitForFunction(() => window.restoredFromCache && !engine.closed && events.some(({ event }) => event === 'restored'), null, { timeout: 6000 }); }
    catch (error) {
      assert.fail(JSON.stringify(reasons) + JSON.stringify(await page.evaluate(() => ({ persisted: window.restoredFromCache,
        closed: window.engine?.closed, events: window.events,
        reason: performance.getEntriesByType('navigation')[0]?.notRestoredReasons?.toJSON() }))) + ': ' + error.message);
    }
    assert.equal(await page.evaluate(() => engine === originalEngine && observation === originalObservation), true);
    assert.deepEqual(await page.evaluate(() => observation.getSnapshot().drawn.map((row) => row.id)), ['card0001']);
    const held = await page.evaluate(() => navigator.locks.query());
    assert.equal(held.held.filter((lock) => lock.name.startsWith('wm-sync/bfcache-restore@')).length, 1);
    await gesture(page, 'card0002');
    assert.deepEqual(await page.evaluate(() => observed.at(-1)), ['card0001', 'card0002']);
    assert.equal(await page.evaluate(() => engine.store.closed), false);
  } finally { await context.close(); }
});

test('Chromium: persisted lifecycle events close and reopen real Web Locks and IndexedDB', async () => {
  const context = await freshContext();
  try {
    const page = await open(context, 'persisted-lifecycle');
    await gesture(page, 'card0001');
    const result = await page.evaluate(async () => {
      const store = engine.store, coordination = engine.coordination;
      window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
      const stopped = engine.closed && store.closed && coordination.closed;
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      await engine.restoring;
      return { stopped, closed: engine.closed, storageOpen: !engine.store.closed,
        coordinationOpen: !engine.coordination.closed, rows: observation.getSnapshot().drawn.map((row) => row.id), events };
    });
    assert.deepEqual(result, { stopped: true, closed: false, storageOpen: true, coordinationOpen: true,
      rows: ['card0001'], events: [{ event: 'suspended' }, { event: 'restored' }] });
    await gesture(page, 'card0002');
    assert.equal(await page.evaluate(() => observation.getSnapshot().drawn.length), 2);
  } finally { await context.close(); }
});

test('Chromium: default telemetry beacons use intake-compatible names, bounded content-free properties and the writer sample', async () => {
  const context = await freshContext();
  try {
    const page = await open(context, 'beacon');
    let delivered;
    const delivery = new Promise((resolve) => { delivered = resolve; });
    await page.route('**/v1/events', async (route) => {
      delivered(route.request().postDataJSON());
      await route.fulfill({ status: 202, contentType: 'application/json', body: '{"accepted":20}' });
    });
    await page.evaluate(async () => {
      const { syncTelemetry } = await import('/src/platform/sync/telemetry.js');
      const telemetry = syncTelemetry();
      for (let i = 0; i < 12; i++) telemetry.event('sync-writer', { durationMs: 80000, queueMs: 1, body: 'private', account: 'private' });
      for (let i = 0; i < 10; i++) telemetry.event('sync-commit', { outcome: 'ok', scope: 'tree/private', body: 'private' });
    });
    const batch = await Promise.race([delivery, new Promise((_, reject) => setTimeout(() => reject(new Error('beacon delivery stalled')), 5000).unref())]);
    assert.deepEqual(batch.events.map(({ name, props }) => ({ name, props })), [
      ...Array.from({ length: 10 }, () => ({ name: 'sync_writer', props: { durationMs: 60000, queueMs: 1 } })),
      ...Array.from({ length: 10 }, () => ({ name: 'sync_commit', props: { outcome: 'ok' } })),
    ]);
  } finally { await context.close(); }
});

test('Chromium: a replica transition committed before a leader crash is announced once by the surviving tab', async () => {
  const context = await freshContext();
  try {
    const pages = await Promise.all([open(context, 'transition-crash'), open(context, 'transition-crash')]);
    const owner = await leader(pages), survivor = 1 - owner;
    const previous = await pages[survivor].evaluate(() => engine.activeReplica());
    const replica = 'rp_99999999999999999999999999999999';
    await pages[owner].evaluate((replica) => engine.store.transact((device) => { device.activeReplica.meta.replica = replica; }), replica);
    await crashRenderer(pages[owner]);
    await pages[survivor].waitForFunction((replica) => engine.leader && engine.activeReplica() === replica, replica);
    assert.deepEqual(await pages[survivor].evaluate(() => events), [{ event: 'activeReplicaChanged', previous, replica }]);
    assert.equal(await pages[survivor].evaluate(() => engine.getSnapshot().replica), replica);
    await pages[owner].close();
  } finally { await context.close(); }
});

test('Chromium: a delayed hello cannot reverse a completed sign-out in another tab', async () => {
  const context = await freshContext();
  try {
    const [delayed, owner] = await signedTabs(context, 'peer-auth-generation');
    await delayed.evaluate(() => {
      engine.transport.request = () => new Promise((resolve) => { window.resolveHello = resolve; });
      window.pendingSignIn = engine.signIn('A');
    });
    await delayed.waitForFunction(() => Boolean(window.resolveHello));
    const question = await owner.evaluate(() => engine.beginSignOut());
    assert.equal((await owner.evaluate((counted) => engine.finishSignOut({ choice: 'keep', counted }), question.counted)).complete, true);
    const result = await delayed.evaluate(async () => { resolveHello(hello()); return pendingSignIn; });
    assert.deepEqual(result, { complete: false, superseded: true });
    assert.equal(await delayed.evaluate(async () => (await engine.store.read()).device.activeReplica.meta.state), 'anon');
    await owner.evaluate(() => engine.close());
    const reloaded = await open(context, 'peer-auth-generation');
    assert.equal(await reloaded.evaluate(() => engine.getSnapshot().state), 'anon');
  } finally { await context.close(); }
});

test('Chromium: a follower sign-out pauses numbering across leader handoff, Cancel resumes and owner crash releases it', async () => {
  const context = await freshContext();
  try {
    const pages = await signedTabs(context, 'shared-signout');
    const first = await leader(pages), owner = 1 - first;
    await pages[owner].evaluate(() => engine.beginSignOut());
    await pages[first].waitForFunction(() => engine.signingOut);
    await pages[owner].evaluate(() => engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }]));
    await pages[first].evaluate(async () => { engine.setOnline(true); await engine.send(); });
    assert.equal(await pages[first].evaluate(() => sentRequests.filter((request) => request.endpoint === 'push').length), 0);
    await pages[first].close();
    await pages[owner].waitForFunction(() => engine.leader);
    await pages[owner].evaluate(async () => { engine.setOnline(true); await engine.send(); });
    assert.equal(await pages[owner].evaluate(() => sentRequests.filter((request) => request.endpoint === 'push').length), 0);
    assert.equal(await pages[owner].evaluate(() => engine.device.activeReplica.outbox[0].n), undefined);
    await pages[owner].evaluate(() => engine.cancelSignOut());
    await pages[owner].waitForFunction(() => sentRequests.some((request) => request.endpoint === 'push'));

    const follower = await open(context, 'shared-signout');
    await accountTransport(follower);
    await follower.waitForFunction(() => !engine.leader && engine.getSnapshot().state === 'bound');
    await follower.evaluate(() => engine.beginSignOut());
    await pages[owner].waitForFunction(() => engine.signingOut);
    await follower.evaluate(() => engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0002', f: { title: 'private' } }]));
    const before = await pages[owner].evaluate(() => sentRequests.filter((request) => request.endpoint === 'push').length);
    await crashRenderer(follower);
    await pages[owner].waitForFunction((before) => !engine.signingOut && sentRequests.filter((request) => request.endpoint === 'push').length > before, before);
    assert.equal(await pages[owner].evaluate(async () => (await engine.store.read()).device.meta.signOut), undefined);
    await follower.close();
  } finally { await context.close(); }
});

test('Chromium: an idle leader recovers a committed outbox after writer crash without broadcasts and respects retry floors', async () => {
  const context = await freshContext();
  try {
    const pages = await signedTabs(context, 'durable-outbox-reconcile');
    const first = await leader(pages), writer = 1 - first;
    await pages[first].evaluate(async () => { engine.setOnline(true); await engine.send(); });
    await pages[first].waitForFunction(() => !engine.sending);
    const floor = await pages[writer].evaluate(async () => {
      const floor = Date.now() + 2200;
      engine.coordination.post = () => {};
      await engine.write(null, (device) => { device.activeReplica.meta.pushRetryAt = floor; });
      await engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }]);
      return floor;
    });
    await crashRenderer(pages[writer]);
    await pages[first].waitForFunction(() => sentRequests.some((request) => request.endpoint === 'push'));
    const pushes = await pages[first].evaluate(() => sentRequests.filter((request) => request.endpoint === 'push'));
    assert.equal(pushes.length, 1);
    assert.ok(pushes[0].at >= floor, `push ${pushes[0].at} preceded retry floor ${floor}`);
    assert.equal(pushes[0].intents[0].d[0].id, 'card0001');
    await pages[writer].close();
  } finally { await context.close(); }
});

test('Chromium: a durable commit resolves when versionchange closes IndexedDB before publication', async () => {
  const context = await freshContext();
  try {
    const writer = await open(context, 'commit-versionchange');
    // The tab leads before the hook below: its lead reads the replica as the lock is granted, which the engine's start does
    // not wait for, and that read would take the hook and close the store under the lead.
    await writer.waitForFunction(() => engine.leader, null, { timeout: 10_000 });
    const reloaded = writer.waitForEvent('load', { timeout: 15_000 });
    // A step that fails before the reload closes the page under this wait, whose rejection must not stand in for that failure.
    reloaded.catch(() => {});
    const result = await writer.evaluate(async () => {
      const refresh = engine.refresh.bind(engine);
      engine.refresh = async (...args) => {
        engine.store.database.onversionchange();
        return refresh(...args);
      };
      return engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }], { hold: true });
    });
    assert.equal(result.localIds.length, 1);
    assert.deepEqual(await writer.evaluate(() => ({ failures, upgradeRequired: engine.getSnapshot().upgradeRequired })), { failures: [], upgradeRequired: true });
    await reloaded;
    const reader = await open(context, 'commit-versionchange');
    assert.equal(await reader.evaluate(() => observation.getSnapshot().drawn[0].id), 'card0001');
    assert.equal(await reader.evaluate(() => engine.device.activeReplica.outbox[0].localId), result.localIds[0]);
  } finally { await context.close(); }
});

// A build of a newer store version opens the device store under three tabs of this one: one holds a text field in focus,
// one tries a write after its store closed, and one was clicked after its last commit. Each lets go of its locks at once.
// The first reloads once its field is left; the others never reload by themselves, for what they hold may stand on the
// screen alone.
test('Chromium: a newer store version leads at once over older tabs, which reload once their screen loses nothing', async () => {
  const context = await freshContext();
  try {
    const focused = await open(context, 'superseded'), refused = await open(context, 'superseded'), touched = await open(context, 'superseded');
    const older = [focused, refused, touched];
    await leader(older);
    await gesture(refused, 'card0001');
    await focused.evaluate(() => { document.body.appendChild(document.createElement('textarea')).focus(); });
    await touched.mouse.click(10, 10);
    const loads = new Map(older.map((page) => [page, 0]));
    for (const page of older) page.on('load', () => loads.set(page, loads.get(page) + 1));
    const newer = await open(context, 'superseded', { newer: true });
    await newer.waitForFunction(() => engine.leader, null, { timeout: 10_000 });
    // The older tabs let go of their locks as their stores close, each in its own task: wait out that turn, not longer.
    const { store, replica, locks } = await newer.evaluate(async () => {
      const store = engine.store.version, replica = engine.activeReplica();
      const expected = [`wm-sync/superseded@${store}:${replica}`, `wm-tab/superseded@${store}`].join();
      const held = async () => (await navigator.locks.query()).held.map(({ name }) => name).filter((name) => name.startsWith('wm-')).sort();
      for (const deadline = performance.now() + 2000; (await held()).join() !== expected && performance.now() < deadline;) {
        await new Promise((resolve) => setTimeout(resolve, 25));
      }
      return { store, replica, locks: await held() };
    });
    assert.deepEqual(locks, [`wm-sync/superseded@${store}:${replica}`, `wm-tab/superseded@${store}`]);
    assert.deepEqual(await newer.evaluate(() => observation.getSnapshot().drawn.map(({ id }) => id)), ['card0001']);
    const stepped = await Promise.all(older.map((page) => page.evaluate(() => ({ closed: engine.closed,
      upgradeRequired: engine.getSnapshot().upgradeRequired, superseded: engine.getSnapshot().superseded,
      steps: steps.filter((step) => step === 'sync-upgrade:superseded').length,
      released: steps.filter((step) => step === 'sync-leader:released').length, failures }))));
    assert.deepEqual(stepped.map(({ released, ...rest }) => rest),
      older.map(() => ({ closed: true, upgradeRequired: true, superseded: true, steps: 1, failures: [] })));
    assert.deepEqual(stepped.map(({ released }) => released).sort(), [0, 0, 1]);
    assert.equal(await refused.evaluate(() => engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0002', f: { title: 'private' } }])
      .then(() => 'committed', (error) => error.kind)), 'store');
    await newer.waitForTimeout(6000);
    assert.deepEqual([...loads.values()], [0, 0, 0]);
    const left = focused.waitForEvent('load', { timeout: 10_000 });
    await focused.evaluate(() => document.activeElement.blur());
    await left;
    await newer.waitForTimeout(3000);
    assert.deepEqual([...loads.values()], [1, 0, 0]);
    for (const page of [refused, touched]) assert.equal(await page.evaluate(() => engine.getSnapshot().upgradeRequired), true);
    assert.equal((await gesture(newer, 'card0003')).localIds.length, 1);
  } finally { await context.close(); }
});

test('Chromium: a persisted 426 blocks hello after a missed broadcast and reload, and a new build may retry', async () => {
  const context = await freshContext();
  try {
    const [source, peer] = await Promise.all([open(context, 'persisted-upgrade'), open(context, 'persisted-upgrade')]);
    await Promise.all([accountTransport(source), accountTransport(peer)]);
    await source.evaluate(() => {
      engine.coordination.post = () => {};
      engine.transport.request = async () => answer({ status: 426 });
    });
    assert.deepEqual(await source.evaluate(() => engine.signIn('A')), { complete: false, upgradeRequired: true });
    const peerResult = await peer.evaluate(() => engine.signIn('A'));
    assert.deepEqual(peerResult, { complete: false, upgradeRequired: true });
    assert.equal(await peer.evaluate(() => sentRequests.length), 0);
    await peer.evaluate(() => engine.close());
    const reloaded = await open(context, 'persisted-upgrade');
    assert.equal(await reloaded.evaluate(() => engine.getSnapshot().upgradeRequired), true);
    await accountTransport(reloaded);
    assert.deepEqual(await reloaded.evaluate(() => engine.signIn('A')), { complete: false, upgradeRequired: true });
    assert.equal(await reloaded.evaluate(() => sentRequests.length), 0);
    const upgraded = await reloaded.evaluate(async () => {
      const Constructor = engine.constructor, registry = engine.registry, transport = engine.transport;
      engine.close();
      window.engine = await Constructor.open({ storeName: engine.store.name, appVersion: '2', registry, transport,
        telemetry: { event() {}, failure() {} } });
      return engine.signIn('A');
    });
    assert.equal(upgraded.complete, true);
    assert.equal(await reloaded.evaluate(() => sentRequests.filter((request) => request.endpoint === 'hello').length), 1);
  } finally { await context.close(); }
});

for (const order of ['pull-before-result', 'result-before-pull']) test(`Chromium: journal claim preserves the newer edit through ${order}`, async () => {
  const context = await freshContext();
  try {
    const name = `journal-claim-${order}`;
    const page = await open(context, name);
    await page.evaluate(async ({ name, order, referencePath }) => {
      const Constructor = engine.constructor;
      engine.close();
      const { registry } = await import('/src/platform/sync/schema.js');
      const { savePage, watchClaims, onSyncResult, pendingClaimWork } = await import('/src/products/journal/pages.js');
      const { localDay } = await import('/src/products/journal/localDay.js');
      const { nextPush } = await import(`/@fs${referencePath}client/sender.js`);
      const { Cursor } = await import(`/@fs${referencePath}core/wire.js`);
      const { scopeDigest } = await import(`/@fs${referencePath}core/digest.js`);
      const scope = 'self/journal', day = localDay();
      const doc = (body) => ({ day, body, mood: 0, energy: null, source: 'typed' });
      const timing = () => {
        const wall = Date.now(), mono = Math.floor(performance.now());
        return { send: { wall, mono, boot: 'journal-browser' }, recv: { wall, mono, boot: 'journal-browser' } };
      };
      window.sentSaves = [];
      const transport = { async request(endpoint, request) {
        if (endpoint === 'hello') return { response: { status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: Date.now(),
          schema: registry.version, minSchema: registry.version,
          holdsRecords: Object.fromEntries(Object.keys(registry.products).map((product) => [product, false])) } }, timing: timing() };
        if (endpoint === 'push') {
          sentSaves.push(...request.intents.filter((intent) => intent.cmd?.name === 'journal.savePage').map((intent) => intent.cmd.args));
          return { response: { status: 200, body: { as: 'A', epoch: 'ep-1', serverTime: Date.now(),
            lastN: request.intents.at(-1).n, results: request.intents.map((intent) => ({ n: intent.n, s: 'ok', seq: 2 })) } }, timing: timing() };
        }
        throw new Error('pull unavailable');
      }, openLive() { throw new Error('offline live'); } };
      const options = { name, registry, transport, pendingDeviceWork: pendingClaimWork, onPushResult: onSyncResult,
        telemetry: { failure: (name) => failures.push(name), event() {} } };
      window.engine = await Constructor.open(options);
      engine.setOnline(false);
      watchClaims(engine);
      await engine.start();
      await savePage(engine, doc('frozen contribution'));
      await engine.signIn('A');
      const request = await engine.write(null, (device, ctx) => nextPush(device.activeReplica, ctx));
      await savePage(engine, doc('newer edit'));
      const row = { t: 'page', id: day, seq: 1, rc: 1000, ru: 1000, f: {
        mood: [0, '1000:0:srv'], energy: [null, '1000:0:srv'], source: ['typed', '1000:0:srv'],
        documentStamp: [{ ms: 1000, counter: 0, actor: 'srv' }, '1000:0:srv'],
      }, x: { body: { text: 'frozen contribution', rev: 1, merged: false } } };
      const pull = () => engine.storePages(engine.device.activeReplica.storageHandle, [{ cursor: null, page: { scope, kind: 'rows', rows: [row],
        seq: 1, more: false, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), digest: scopeDigest([row]) } }]);
      const result = () => engine.pushResults(engine.device.activeReplica.storageHandle, request, { status: 200, body: { as: 'A',
        epoch: 'ep-1', serverTime: Date.now(), lastN: 1, results: [{ n: 1, s: 'ok', seq: 1 }] } }, timing());
      if (order === 'pull-before-result') {
        await pull();
        window.receiptBeforeResult = Object.values(engine.device.activeReplica.deviceRows('journal')).find((row) => row?.claimId).claimResult;
        await result();
      } else {
        await result();
        const pending = Object.values((await engine.store.read()).device.activeReplica.deviceRows('journal')).find((row) => row?.claimId);
        window.persistedReceipt = pending.claimResult;
        engine.close();
        window.engine = await Constructor.open(options);
        engine.setOnline(false);
        watchClaims(engine);
        await engine.start();
        await pull();
      }
    }, { name, order, referencePath });
    await page.waitForFunction(() => engine.device.activeReplica.entries('self/journal').some((entry) => entry.intent.cmd?.name === 'journal.savePage'));
    if (order === 'pull-before-result') assert.equal(await page.evaluate(() => receiptBeforeResult), null);
    else assert.deepEqual(await page.evaluate(() => persistedReceipt), { seq: 1, epoch: 'ep-1' });
    assert.equal(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').find((entry) => entry.intent.cmd?.name === 'journal.savePage').intent.cmd.args.body), 'newer edit');
    await page.waitForFunction(() => engine.leader);
    await page.evaluate(async () => { engine.setOnline(true); await engine.send(); });
    await page.waitForFunction(() => sentSaves.length > 0);
    assert.equal(await page.evaluate(() => sentSaves[0].body), 'newer edit');
    assert.equal(await page.evaluate(() => Object.values(engine.device.activeReplica.deviceRows('journal')).some((row) => row?.claimId)), false);
  } finally { await context.close(); }
});
