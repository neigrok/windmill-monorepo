import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { once } from 'node:events';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { catalogImports } from '../../../scripts/catalogs.js';
import { scopeDigest } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { Cursor } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { row, st } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';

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

// Opens a page on the store `name`, with an engine in it as the app holds one. The page moves it by its ports: `connect` takes
// the tab off line and back, `account` is whom the browser's cookie names, which `serve` answers as, `muted` keeps what the
// tab tells the others, `storage` holds or refuses its IndexedDB, and `ahead` moves its wall clock. `newer` opens the
// store, which this version made, one IndexedDB version up, as a build of the next store version does; `seeded` is what the
// store's one replica says of itself before any engine opens it.
async function open(context, name, { newer = false, seeded, account = null } = {}) {
  await serving();
  const page = await context.newPage();
  await page.goto(`${origin}/sync-test`);
  await page.evaluate(async ({ name, newer, seeded, account, registryPath, referencePath }) => {
    const { IndexedDBStore, STORE_VERSION, StoreName } = await import('/src/platform/sync/store.js');
    const { Registry } = await import(`/@fs${referencePath}core/registry.js`);
    const { Device, Replica } = await import(`/@fs${referencePath}client/replica.js`);
    const { readDevice, seedDevice } = await import('/test/platform/sync/device.js');
    const { openEngine } = await import('/test/platform/sync/face.js');
    const { signIn } = await import('/test/platform/sync/signIn.js');
    const { FakeStorage } = await import('/test/platform/sync/storage.js');
    const registry = new Registry(await (await fetch(`/@fs${registryPath}`)).json());
    const storeName = new StoreName(name), storeVersion = STORE_VERSION + Number(newer);
    const stored = { indexedDB, keyRange: IDBKeyRange, storeName, storeVersion };

    const now = () => Date.now() + window.ahead;
    const answer = (status, body) => {
      const reading = { wall: now(), mono: Math.floor(performance.now()), boot: 'browser' };
      return { response: { status, body }, timing: { send: reading, recv: reading } };
    };
    const serve = (endpoint, request) => {
      if (window.account === null || endpoint === 'pull') throw new Error('offline');
      const head = { as: window.account, epoch: 'ep-1', serverTime: Date.now() };
      if (endpoint === 'hello') return answer(200, { ...head, registry: registry.name, schema: registry.version, minSchema: registry.minVersion, holdsRecords: { probe: false } });
      return answer(200, { ...head, lastN: request.intents.at(-1).n, results: request.intents.map(({ n }) => ({ n, s: 'ok', seq: 1 })) });
    };
    const channel = (name) => {
      const opened = new BroadcastChannel(name), post = opened.postMessage.bind(opened);
      opened.postMessage = (message) => { if (!window.muted) post(message); };
      return opened;
    };
    const connect = (onLine) => {
      window.connected = onLine;
      window.dispatchEvent(new Event(onLine ? 'online' : 'offline'));
    };
    Object.assign(window, { requests: [], failures: [], events: [], steps: [], account, muted: false, connected: true, ahead: 0, storage: new FakeStorage(indexedDB),
      serve, answer, connect, openEngine, signIn, device: () => readDevice(stored) });

    if (seeded) {
      const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001' });
      Object.assign(replica.meta, seeded);
      await seedDevice(stored, new Device({ active: replica.id, replicas: [replica.toJSON()] }));
    }
    if (newer) await new Promise((resolve, reject) => {
      const request = indexedDB.open(storeName.database(), storeVersion);
      request.onsuccess = () => { request.result.close(); resolve(); };
      request.onerror = () => reject(request.error);
    });
    window.options = { storeName, registry, indexedDB: storage, leadership: { channel }, now,
      store: newer ? await IndexedDBStore.open({ name: storeName, version: storeVersion, newReplicaId: () => 'rp_00000000000000000000000000000001' }) : undefined,
      navigator: { get onLine() { return window.connected && navigator.onLine; }, locks: navigator.locks, storage: navigator.storage },
      transport: {
        async request(endpoint, request) {
          requests.push({ endpoint, at: now(), intents: request?.intents });
          return window.serve(endpoint, request);
        },
        openLive() { throw new Error('offline'); },
      },
      telemetry: { failure: (name) => failures.push(name), event: (name, { outcome }) => steps.push(`${name}:${outcome}`) } };
    window.engine = await openEngine(options);
    engine.onEvent((event) => events.push(event));
    window.observation = engine.observe('self/probe');
    await engine.start();
  }, { name, newer, seeded, account, registryPath, referencePath });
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

// How many pushes the page's tab has sent.
const pushes = (page) => page.evaluate(() => requests.filter(({ endpoint }) => endpoint === 'push').length);
const gesture = (page, id) => page.evaluate((id) => engine.commit('self/probe', [{ op: 'create', t: 'card', id, f: { title: 'private' } }], { hold: true }), id);

// A build of the next store version opens the device store; then a page of this one opens it again, as a stale page does.
test('Chromium: a page older than the store fails to open as store-version, saying so, and the store keeps its work', async () => {
  const context = await freshContext();
  try {
    await gesture(await open(context, 'stale-page'), 'card0001');
    const newer = await open(context, 'stale-page', { newer: true });
    const page = await context.newPage();
    await page.goto(`${origin}/sync-test`);

    const result = await page.evaluate(async ({ registryPath, referencePath }) => {
      const { SyncSession } = await import('/src/platform/sync/session.js');
      const { StoreName } = await import('/src/platform/sync/store.js');
      const { Registry } = await import(`/@fs${referencePath}core/registry.js`);
      const registry = new Registry(await (await fetch(`/@fs${registryPath}`)).json());
      const failures = [];
      const session = new SyncSession({ product: 'probe', registry, storeName: new StoreName('stale-page'), base: '' });
      const refused = await session.open({ telemetry: { failure: (name) => failures.push(name), event() {} } }).then(() => 'opened', (error) => error.operation);
      const { error, ready } = session.getSnapshot();
      return { refused, error, ready, failures };
    }, { registryPath, referencePath });

    const kept = await newer.evaluate(async () => (await device()).activeReplica.entries().map((entry) => entry.intent.d[0].id));
    assert.deepEqual({ ...result, kept }, { refused: 'store-version', error: true, ready: false, failures: ['store-version'], kept: ['card0001'] });
  } finally { await context.close(); }
});

// Two tabs of a browser signed in to A, both off line.
async function signedTabs(context, name) {
  const pages = await Promise.all([open(context, name, { account: 'A' }), open(context, name, { account: 'A' })]);
  await Promise.all(pages.map((page) => page.evaluate(() => connect(false))));
  assert.equal((await pages[0].evaluate(() => signIn(engine, 'A'))).complete, true);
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
    assert.equal(await pages[first].evaluate(async () => (await device()).activeReplica.outbox[0].state), 'held');
    const held = await pages[first].evaluate(() => navigator.locks.query());
    assert.equal(held.held.filter((lock) => lock.name.startsWith('wm-sync/tabs@')).length, 1);
    await pages[first].close();
    await pages[second].waitForFunction(() => engine.leader);
    const replacement = await open(context, 'tabs');
    await replacement.waitForFunction(() => !engine.leader);
    await crashRenderer(pages[second]);
    await replacement.waitForFunction(() => engine.leader);
    assert.equal(await replacement.evaluate(() => observation.getSnapshot().drawn.length), 1);
    assert.deepEqual(await replacement.evaluate(() => requests), []);
    await pages[second].close();
  } finally { await context.close(); }
});

// A write of the page's tab that leaves something in the store's `table` stands open, all it writes placed and nothing
// committed, once `stalled`.
const stallWriting = (page, table) => page.evaluate((table) => {
  window.stalled = false;
  storage.on('commit', (transaction) => {
    const written = transaction.objectStore(table);
    const keepOpen = () => { written.count().onsuccess = keepOpen; };
    written.count().onsuccess = ({ target }) => {
      if (target.result === 0) return;
      window.stalled = true;
      keepOpen();
    };
  });
}, table);

test('Chromium: killing a tab inside an IndexedDB commit preserves the previous pointer, rows, clock and outbox', async () => {
  const context = await freshContext();
  try {
    const writer = await open(context, 'atomic');
    await writer.evaluate(() => engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }]));
    const reader = await open(context, 'atomic');
    const before = await reader.evaluate(async () => (await device()).toJSON());

    // A gesture's write: its entry, its device row and the clock.
    await stallWriting(writer, 'records');
    await writer.evaluate(() => {
      engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0002', f: { title: 'private' } }], { local: { rack: 'uncommitted' } }).catch(() => {});
    });
    await writer.waitForFunction(() => stalled);
    await crashRenderer(writer);
    assert.deepEqual(await reader.evaluate(async () => (await device()).toJSON()), before);
    await writer.close();

    // A pulled page's write: its rows and the cursor that points past them.
    const rows = [row({ t: 'meta', id: 'meta', f: { visibility: ['public', st(1)] }, seq: 1 })];
    const page = { scope: 'tree/b_00000001', kind: 'rows', rows, more: false, seq: 1, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), digest: scopeDigest(rows) };
    await reader.waitForFunction(() => engine.leader);
    await stallWriting(reader, 'rows');
    await reader.evaluate((page) => {
      const { registry } = options;
      serve = (endpoint) => answer(200, { as: null, epoch: 'ep-1', serverTime: Date.now(),
        ...(endpoint === 'hello' ? { registry: registry.name, schema: registry.version, minSchema: registry.minVersion } : { pages: [page] }) });
      engine.subscribe('tree/b_00000001');
    }, page);
    await reader.waitForFunction(() => stalled);
    await crashRenderer(reader);
    const reloaded = await open(context, 'atomic');
    // The answer's own write, which holds the server's clock and epoch in the replica's meta, came before the page's.
    const [{ meta: _heard, ...left }] = (await reloaded.evaluate(async () => (await device()).toJSON())).replicas;
    const [{ meta: _stood, ...stood }] = before.replicas;
    assert.deepEqual(left, stood);
    await reader.close();
    assert.equal(await reloaded.evaluate(() => observation.getSnapshot().drawn.length), 1);
    assert.deepEqual(await reloaded.evaluate(() => requests), []);
  } finally { await context.close(); }
});

test('Chromium: scoped writer latency and pointer swaps stay independent of cached row count', async (t) => {
  const context = await freshContext();
  try {
    await serving();
    const page = await context.newPage();
    await page.goto(`${origin}/sync-test`);
    const measurements = await page.evaluate(async () => {
      const { IndexedDBStore, StoreName } = await import('/src/platform/sync/store.js');
      const first = await IndexedDBStore.open({ name: new StoreName('latency'), newReplicaId: () => 'rp_00000000000000000000000000000001' });
      await first.transact((device) => {
        for (let n = 0; n < 4096; n++) device.activeReplica.putConfirmed('tree/b_00000001', { t: 'tag', id: `tag${n}`, seq: 1 });
      });
      const store = await first.reopen();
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
      engine.close();
      window.engine = await openEngine(options);
      window.observation = engine.observe('self/probe');
      await engine.start();
      return { rows: observation.getSnapshot().drawn, online: engine.online, requests };
    });
    assert.deepEqual(after.rows, before);
    assert.equal(after.online, false);
    assert.deepEqual(after.requests, []);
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
    assert.equal(await page.evaluate(() => engine.closed), false);
  } finally { await context.close(); }
});

test('Chromium: persisted lifecycle events close and reopen real Web Locks and IndexedDB', async () => {
  const context = await freshContext();
  try {
    const page = await open(context, 'persisted-lifecycle');
    await gesture(page, 'card0001');
    // What the tab holds of its browser: its open stores, and the locks it takes under the store's name.
    const holds = () => page.evaluate(async () => {
      const { held } = await navigator.locks.query();
      return { closed: engine.closed, stores: storage.connections.size, locks: held.filter(({ name }) => name.includes('/persisted-lifecycle@')).length };
    });
    const opened = await holds();
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true })));
    await page.waitForFunction(async () => (await navigator.locks.query()).held.length === 0, null, { timeout: 5000 });
    const suspended = await holds();
    await page.evaluate(async () => {
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      await engine.restoring;
    });
    await page.waitForFunction(() => engine.leader, null, { timeout: 5000 });
    const restored = await holds();
    assert.deepEqual({ opened, suspended, restored, ...await page.evaluate(() => ({ rows: observation.getSnapshot().drawn.map((row) => row.id), events })) }, {
      opened: { closed: false, stores: 1, locks: 2 }, suspended: { closed: true, stores: 0, locks: 0 }, restored: { closed: false, stores: 1, locks: 2 },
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
    await pages[owner].evaluate(async () => {
      connect(false);
      window.account = 'A';
      await signIn(engine, 'A');
    });
    await pages[survivor].waitForFunction(() => engine.getSnapshot().state === 'bound');
    const previous = await pages[survivor].evaluate(() => { events.length = 0; return engine.getSnapshot().replica; });
    const replica = await pages[owner].evaluate(async () => {
      window.muted = true;
      await engine.finishSignOut({ choice: 'keep' });
      return engine.getSnapshot().replica;
    });
    assert.notEqual(replica, previous);
    await crashRenderer(pages[owner]);
    await pages[survivor].waitForFunction((replica) => engine.leader && engine.getSnapshot().replica === replica, replica);
    assert.deepEqual(await pages[survivor].evaluate(() => events), [{ event: 'activeReplicaChanged', previous, replica }]);
    await pages[owner].close();
  } finally { await context.close(); }
});

test('Chromium: a delayed hello cannot reverse another tab\'s Cancel of the sign-in', async () => {
  const context = await freshContext();
  try {
    const [delayed, owner] = await Promise.all([open(context, 'peer-cancel', { account: 'A' }), open(context, 'peer-cancel', { account: 'A' })]);
    await Promise.all([delayed, owner].map((page) => page.evaluate(() => connect(false))));
    await gesture(delayed, 'card0001');
    await delayed.evaluate(() => {
      const answers = serve;
      serve = (endpoint) => new Promise((resolve) => { window.resolveHello = () => resolve(answers(endpoint)); });
      window.pendingSignIn = signIn(engine, 'A');
    });
    await delayed.waitForFunction(() => Boolean(window.resolveHello));
    assert.equal(await owner.evaluate(async () => { await engine.refresh(); return engine.cancelSignIn(engine.knownSession()); }), true);
    const result = await delayed.evaluate(async () => { resolveHello(); return pendingSignIn; });
    assert.deepEqual(result, { complete: false, superseded: true });
    assert.equal(await delayed.evaluate(async () => (await device()).activeReplica.meta.state), 'anon');
    await owner.evaluate(() => engine.close());
    const reloaded = await open(context, 'peer-cancel');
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
    // The leader back on line says its hello, and sends nothing after it.
    await pages[first].evaluate(() => connect(true));
    await pages[first].waitForFunction(() => requests.some(({ endpoint }) => endpoint === 'hello'));
    assert.equal(await pushes(pages[first]), 0);
    await pages[first].close();
    await pages[owner].waitForFunction(() => engine.leader);
    await pages[owner].evaluate(() => connect(true));
    await pages[owner].waitForFunction(() => requests.some(({ endpoint }) => endpoint === 'hello'));
    assert.equal(await pushes(pages[owner]), 0);
    assert.equal(await pages[owner].evaluate(async () => (await device()).activeReplica.outbox[0].n), undefined);
    await pages[owner].evaluate(() => engine.cancelSignOut());
    await pages[owner].waitForFunction(() => requests.some(({ endpoint }) => endpoint === 'push'));

    const follower = await open(context, 'shared-signout', { account: 'A' });
    await follower.evaluate(() => connect(false));
    await follower.waitForFunction(() => !engine.leader && engine.getSnapshot().state === 'bound');
    await follower.evaluate(() => engine.beginSignOut());
    await pages[owner].waitForFunction(() => engine.signingOut);
    await follower.evaluate(() => engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0002', f: { title: 'private' } }]));
    const before = await pushes(pages[owner]);
    await crashRenderer(follower);
    await pages[owner].waitForFunction((before) => !engine.signingOut && requests.filter(({ endpoint }) => endpoint === 'push').length > before, before);
    assert.equal(await pages[owner].evaluate(async () => (await device()).meta.signOut), undefined);
    await follower.close();
  } finally { await context.close(); }
});

test('Chromium: an idle leader recovers a committed outbox after writer crash without broadcasts and respects retry floors', async () => {
  const context = await freshContext();
  try {
    const hour = 3_600_000, floor = Date.now() + hour;
    const seeded = { state: 'bound', account: 'A', serverEpoch: 'ep-1', pushRetryAt: floor };
    const idle = await open(context, 'durable-outbox-reconcile', { account: 'A', seeded });
    await idle.waitForFunction(() => engine.leader);
    const writer = await open(context, 'durable-outbox-reconcile', { account: 'A' });
    await writer.evaluate(() => {
      window.muted = true;
      return engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }]);
    });
    await crashRenderer(writer);

    // A wait that ends in vain says what the leader knew.
    const reaches = (condition, arg) => idle.waitForFunction(condition, arg).catch(async (error) => {
      const known = await idle.evaluate(() => ({ leader: engine.leader, outbox: observation.getSnapshot().outbox, requests: requests.map(({ endpoint }) => endpoint),
        reads: storage.transactions.length, busy: storage.busy, visibility: document.visibilityState, steps, failures }));
      throw new Error(`the idle leader never came to it: ${JSON.stringify(known)}`, { cause: error });
    });

    // The leader finds the work by itself, and looks at the store once more without a push.
    await reaches(() => observation.getSnapshot().outbox.ready === 1);
    const looked = await idle.evaluate(() => storage.transactions.length);
    await reaches((looked) => storage.transactions.length > looked, looked);
    assert.equal(await pushes(idle), 0);

    await idle.evaluate((hour) => { window.ahead = hour; }, hour);
    await reaches(() => requests.some(({ endpoint }) => endpoint === 'push'));
    const sent = await idle.evaluate(() => requests.filter(({ endpoint }) => endpoint === 'push'));
    assert.equal(sent.length, 1);
    assert.ok(sent[0].at >= floor, `push ${sent[0].at} preceded retry floor ${floor}`);
    assert.equal(sent[0].intents[0].d[0].id, 'card0001');
    await writer.close();
  } finally { await context.close(); }
});

test('Chromium: a durable commit resolves when versionchange closes IndexedDB before publication', async () => {
  const context = await freshContext();
  try {
    const writer = await open(context, 'commit-versionchange');
    await writer.waitForFunction(() => engine.leader, null, { timeout: 10_000 });
    const reloaded = writer.waitForEvent('load', { timeout: 15_000 });
    // A step that fails before the reload closes the page under this wait, whose rejection must not stand in for that failure.
    reloaded.catch(() => {});
    await writer.evaluate(() => {
      window.committed = storage.hold('readwrite', 1);
      window.committing = engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'private' } }], { hold: true });
    });
    await writer.waitForFunction(() => committed.waiting === 1);
    const reader = await open(context, 'commit-versionchange', { newer: true });
    const result = await writer.evaluate(() => { committed.release(); return committing; });
    assert.equal(result.localIds.length, 1);
    assert.deepEqual(await writer.evaluate(() => ({ failures, upgradeRequired: engine.getSnapshot().upgradeRequired })), { failures: [], upgradeRequired: true });
    await reloaded;
    assert.equal(await reader.evaluate(() => observation.getSnapshot().drawn[0].id), 'card0001');
    assert.equal(await reader.evaluate(async () => (await device()).activeReplica.outbox[0].localId), result.localIds[0]);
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
      const store = options.store.version, { replica } = engine.getSnapshot();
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
    const [source, peer] = await Promise.all([open(context, 'persisted-upgrade', { account: 'A' }), open(context, 'persisted-upgrade', { account: 'A' })]);
    await gesture(source, 'card0001');
    await Promise.all([source, peer].map((page) => page.evaluate(() => connect(false))));
    await source.evaluate(() => {
      window.muted = true;
      serve = () => answer(426);
    });
    assert.deepEqual(await source.evaluate(() => signIn(engine, 'A')), { complete: false, upgradeRequired: true });
    const peerResult = await peer.evaluate(() => signIn(engine, 'A'));
    assert.deepEqual(peerResult, { complete: false, upgradeRequired: true });
    assert.deepEqual(await peer.evaluate(() => requests), []);
    await peer.evaluate(() => engine.close());
    const reloaded = await open(context, 'persisted-upgrade', { account: 'A' });
    assert.equal(await reloaded.evaluate(() => engine.getSnapshot().upgradeRequired), true);
    assert.deepEqual(await reloaded.evaluate(() => signIn(engine, 'A')), { complete: false, upgradeRequired: true });
    assert.deepEqual(await reloaded.evaluate(() => requests), []);
    const upgraded = await reloaded.evaluate(async () => {
      engine.close();
      window.engine = await openEngine({ ...options, appVersion: '2' });
      return signIn(engine, 'A');
    });
    assert.equal(upgraded.complete, true);
    assert.equal(await reloaded.evaluate(() => requests.filter(({ endpoint }) => endpoint === 'hello').length), 1);
  } finally { await context.close(); }
});
