// The web's own sync engine against the service on this machine (roadmap-service.md §6.1, the binding's done-when): a
// browser's engine, its transport base at the service's `/roadmap`, creates a roadmap and a step, is reloaded, and pulls
// them back; a second browser signed in to the same account pulls them too. The platform's resolve door is a stub served
// here, never by the service. The run makes its own database on the local PostgreSQL and drops it, and stops the
// service and the stub it started, whatever the outcome.
//
// From services/roadmap, after `cargo build -p server`, with web/node_modules installed:
//   node tools/web-sync.mjs <path to the windmill-roadmap binary>
// PG_URL names the maintenance database (default postgres:///postgres?host=/tmp).
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const repo = resolve(fileURLToPath(import.meta.url), '../../../..');
const web = resolve(repo, 'web');
const fromWeb = (path) => import(pathToFileURL(resolve(web, path)).href);
const binary = resolve(process.argv[2] ?? 'target/debug/windmill-roadmap');
const maintenance = process.env.PG_URL ?? 'postgres:///postgres?host=/tmp';
const database = `roadmap_pg_test_websync_${process.pid}`;
const databaseUrl = new URL(maintenance);
databaseUrl.pathname = `/${database}`;
const token = 's-websync';
const account = 'A';
const tree = 't_0000000000000001';

const { BrowserSyncEngine } = await fromWeb('src/platform/sync/engine.js');
const { StoreName } = await fromWeb('src/platform/sync/store.js');
const { FakeChannels, FakeLocks } = await fromWeb('test/platform/sync/fakes.js');
const { Registry } = await fromWeb('../packages/api-contract/sync/reference/core/registry.js');
const { composeRegistry } = await fromWeb('../packages/api-contract/sync/reference/core/composition.js');
const { IDBFactory, IDBKeyRange } = createRequire(resolve(web, 'package.json'))('fake-indexeddb');
const rails = (name) => createRequire(import.meta.url)(resolve(repo, 'packages/api-contract/roadmap/sync', name));
const registry = new Registry(composeRegistry(rails('composition.json'), { 'roadmap.registry.json': rails('roadmap.registry.json') }));

const deadline = async (condition, what, ms = 15_000) => {
  for (const started = Date.now(); Date.now() - started < ms; await new Promise((done) => setTimeout(done, 25))) {
    if (await condition()) return;
  }
  throw new Error(`${what}: not within ${ms} ms`);
};
const psql = (sql) => execFileSync('psql', [maintenance, '-Atqc', sql]);

// The browser's cookie: Node's fetch keeps no jar, so each credentialed request carries the session's cookie as a
// browser's would. Every exchange is printed, shortened to what it carried.
const browserFetch = globalThis.fetch;
globalThis.fetch = async (url, init) => {
  const headers = { ...init.headers, ...(init.credentials === 'omit' ? {} : { Cookie: `wm_session=${token}` }) };
  const response = await browserFetch(url, { ...init, headers });
  const text = await response.clone().text();
  console.log(`  ${init.method} ${new URL(url).pathname} -> ${response.status} ${exchanged(new URL(url).pathname, init.body, text)}`);
  return response;
};
function exchanged(path, sent, answered) {
  const body = answered ? JSON.parse(answered) : null;
  if (path.endsWith('/push')) {
    const intents = JSON.parse(sent).intents.map(({ n, scope, d }) => `#${n} ${scope} ${(d ?? []).map(({ t, id }) => `${t} ${id}`).join(', ')}`);
    const retry = body?.retry ? ` retry ${JSON.stringify(body.retry)}` : '';
    return `sent [${intents.join('; ')}] answered ${JSON.stringify(body?.results ?? body)}${retry}`;
  }
  if (path.endsWith('/pull')) {
    const rows = (body?.pages ?? []).flatMap(({ scope, rows }) => rows.map(({ t, id }) => `${scope} ${t} ${id}`));
    return `asked ${JSON.parse(sent).scopes.map(({ scope }) => scope).join(', ')} answered rows [${rows.join('; ')}]`;
  }
  return JSON.stringify(body);
}

// A browser: its own store, locks and tabs' channel, as a profile holds them.
const browser = () => ({ indexedDB: new IDBFactory(), locks: new FakeLocks(), channels: new FakeChannels() });
async function openPage({ indexedDB, locks, channels }, base) {
  const engine = await BrowserSyncEngine.open({ indexedDB, keyRange: IDBKeyRange, registry, storeName: new StoreName('roadmap'),
    base, navigator: { onLine: true, locks, storage: { persist: async () => true } }, document: null, window: null,
    leadership: { locks, channel: channels.open }, credentials: { clear: async () => true },
    telemetry: { event: () => {}, failure: () => {} } });
  await engine.start();
  await deadline(() => engine.leader, 'the page leads its store');
  return engine;
}
const stored = (engine, scope) => {
  const hold = engine.observe(scope);
  const rows = [...hold.getSnapshot().stored.values()].map(({ t, id, f, seq }) => ({ scope, t, id, f, seq }));
  hold.release();
  return rows;
};
const settled = (engine, scope) => {
  const hold = engine.observe(scope);
  const { held, ready, sent, acked } = hold.getSnapshot().outbox;
  hold.release();
  return held + ready + sent + acked === 0;
};

const started = [];
try {
  psql(`create database ${database}`);

  const platform = createServer((request, response) => {
    let body = '';
    request.on('data', (chunk) => { body += chunk; });
    request.on('end', () => {
      if (request.url === '/internal/credentials/resolve') {
        const known = JSON.parse(body).token === token;
        response.setHeader('content-type', 'application/json');
        response.end(JSON.stringify(known ? { kind: 'session', id: token, account, expiresAt: 4_102_444_800_000 } : { kind: 'unknown' }));
        return;
      }
      response.statusCode = request.method === 'PUT' && request.url.endsWith('/replicas/roadmap') ? 204 : 404;
      response.end();
    });
  });
  await new Promise((listening) => platform.listen(0, '127.0.0.1', listening));
  started.push({ stop: () => platform.close() });

  const ports = await Promise.all([0, 1].map(() => new Promise((found) => {
    const probe = createServer().listen(0, '127.0.0.1', () => { const { port } = probe.address(); probe.close(() => found(port)); });
  })));
  const service = spawn(binary, [], { stdio: ['ignore', 'ignore', 'inherit'], env: { ...process.env,
    ROADMAP_DATABASE_URL: databaseUrl.href, ROADMAP_PUBLIC_ADDRESS: `127.0.0.1:${ports[0]}`,
    ROADMAP_INTERNAL_ADDRESS: `127.0.0.1:${ports[1]}`, WINDMILL_APP_URL: 'https://windmill.works',
    WINDMILL_API_URL: 'https://api.windmill.works', WINDMILL_ALLOWED_ORIGINS: 'http://localhost:5173',
    ROADMAP_PLATFORM_URL: `http://127.0.0.1:${platform.address().port}`,
    ROADMAP_PLATFORM_SECRET: 'Big secret', ROADMAP_INTERNAL_SECRET: 'Big internal secret',
    WINDMILL_WEB_ROOT: resolve(repo, 'services/roadmap/tests/api/web') } });
  started.push({ stop: () => service.kill('SIGTERM') });
  let ended = null;
  service.on('error', (error) => { ended = error; });
  service.on('exit', (code) => { ended ??= new Error(`the service exited with ${code}`); });
  const base = `http://127.0.0.1:${ports[0]}/roadmap`;
  await deadline(async () => {
    if (ended) throw ended;
    return (await browserFetch(`${base}/v1/sync/hello`, { headers: { 'Sync-Schema': '17' } }).catch(() => null))?.ok;
  }, 'the service answers hello');
  console.log(`service pid ${service.pid} at ${base}, database ${database}`);

  console.log('1. a browser signs in and creates a roadmap and a step');
  const profile = browser();
  const page = await openPage(profile, base);
  const signedIn = await page.signIn(account);
  assert.equal(signedIn.complete, true);
  await page.commit('self/roadmap', [{ op: 'create', t: 'tree', id: tree }]);
  await page.commit(`tree/${tree}`, [{ op: 'create', t: 'node', id: 'big-task', f: { label: 'Big task' } }]);
  await deadline(() => settled(page, 'self/roadmap') && settled(page, `tree/${tree}`), 'the outbox drains');
  page.close();

  console.log('2. the page reloads: a new engine on the same store, which pulls both scopes to their heads');
  const reloaded = await openPage(profile, base);
  await deadline(() => reloaded.pulledSinceStart('self/roadmap') && reloaded.pulledSinceStart(`tree/${tree}`),
    'the reloaded page pulls its scopes');
  const afterReload = [...stored(reloaded, 'self/roadmap'), ...stored(reloaded, `tree/${tree}`)];
  reloaded.close();

  console.log('3. another browser signs in to the account and pulls them back');
  const other = await openPage(browser(), base);
  assert.equal((await other.signIn(account)).complete, true);
  await deadline(() => other.pulledSinceStart(`tree/${tree}`), 'the other browser pulls the step');
  const pulledBack = [...stored(other, 'self/roadmap'), ...stored(other, `tree/${tree}`)];
  other.close();

  const shown = (rows) => rows.map(({ scope, t, id, f, seq }) => `${scope} ${t} ${id} seq ${seq} ${JSON.stringify(f ?? {})}`);
  console.log(`after the reload:\n  ${shown(afterReload).join('\n  ')}`);
  console.log(`pulled back by another browser:\n  ${shown(pulledBack).join('\n  ')}`);
  const names = (rows) => rows.map(({ scope, t, id, f }) => [scope, t, id, f?.label?.[0] ?? null]);
  const expected = [['self/roadmap', 'tree', tree, null], [`tree/${tree}`, 'node', 'big-task', 'Big task']];
  assert.deepEqual(names(afterReload), expected);
  assert.deepEqual(names(pulledBack), expected);
  console.log('the web syncs a roadmap and its step through the service');
} finally {
  for (const { stop } of started.reverse()) stop();
  await new Promise((done) => setTimeout(done, 500));
  psql(`drop database if exists ${database} with (force)`);
}
