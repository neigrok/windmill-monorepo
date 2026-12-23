import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { json } from 'node:stream/consumers';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { registry as gym } from '../../src/products/gym/registry.js';
import { registry as journal } from '../../src/products/journal/registry.js';
import { registry as roadmap } from '../../src/products/roadmap/registry.js';
import { productServices } from './auth/productServices.js';

// The app itself in Chromium, its three stores each syncing with its own service: the reference server of its product,
// behind the addresses and the one session cookie the browser reaches them with.

const root = fileURLToPath(new URL('../../', import.meta.url));
const registries = { roadmap, journal, gym };

// The backend one browser test reaches: its sessions, and what each product's service holds.
class Backend {
  constructor() {
    Object.assign(this, { services: productServices(), sessions: new Map(), begun: 0, reached: new Set() });
  }

  async answer(request, response) {
    const { pathname } = new URL(request.url, 'http://backend');
    const session = /wm_session=(\w+)/.exec(request.headers.cookie ?? '')?.[1];
    const account = this.sessions.get(session) ?? null;
    const reply = (status, body, headers = {}) => response.writeHead(status, { 'Content-Type': 'application/json', ...headers }).end(body && JSON.stringify(body));

    const [, product, endpoint] = /^\/(\w+)\/v1\/sync\/(\w+)$/.exec(pathname) ?? [];
    if (product) {
      this.reached.add(product);
      const body = request.method === 'POST' ? await json(request) : undefined;
      const answered = this.services[product].answer(endpoint, body, { registry: registries[product], account, now: Date.now() }).response;
      return reply(answered.status, answered.body);
    }

    if (pathname === '/v1/auth/verify') {
      const { token } = await json(request);
      this.begun += 1;
      this.sessions.set(`ses_${this.begun}`, token);
      return reply(200, { user: { id: token, name: 'John Doe' } }, { 'Set-Cookie': `wm_session=ses_${this.begun}; Path=/; HttpOnly; SameSite=Lax` });
    }

    if (pathname === '/v1/me') return account ? reply(200, { user: { id: account, name: 'John Doe' }, session }) : reply(401, { error: 'sign in' });
    if (pathname === '/v1/auth/logout') return reply(204, null, { 'Set-Cookie': 'wm_session=; Path=/; Max-Age=0' });

    const [, ended] = /^\/v1\/sessions\/(\w+)$/.exec(pathname) ?? [];
    if (ended) return reply(this.sessions.delete(ended) ? 204 : 404);

    return reply(pathname === '/v1/events' ? 202 : 404);
  }
}

let server, browser, origin, backend;
const ready = (async () => {
  server = await createServer({
    configFile: `${root}/vite.config.js`, root, cacheDir: `${root}/node_modules/.vite-three-stores-test`, logLevel: 'error',
    define: { 'import.meta.env.VITE_API_BASE_URL': JSON.stringify('') },
    plugins: [{ name: 'three-stores-backend', configureServer: (vite) => {
      vite.middlewares.use((request, response, next) => {
        if (!/^\/(\w+\/)?v1\//.test(request.url)) return next();
        return backend.answer(request, response).catch(next);
      });
    } }],
    server: { host: '127.0.0.1', port: 0 },
  });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  try { await ready; } finally {
    await browser?.close();
    await server?.close();
  }
});

// A person's browser, on the app's gym page once its three stores are open.
class Visitor {
  static async arrives(t) {
    const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, serviceWorkers: 'block' });
    context.setDefaultTimeout(30_000);
    t.after(() => context.close());
    await context.routeWebSocket(/\/v1\/sync\/live/, () => {});

    const visitor = new Visitor();
    visitor.page = await context.newPage();
    visitor.failures = [];
    visitor.page.on('pageerror', (error) => visitor.failures.push(error.message));
    await visitor.page.goto(`${origin}/app/gym`);
    await visitor.settled('anon');
    return visitor;
  }

  // Each store holds its account, or no one, as `state`, and has nothing left to send where `sent`.
  async settled(state, { sent = false } = {}) {
    await this.page.waitForFunction(({ state, sent }) => window.wmSyncReplicas?.sessions.every(({ engine }) => {
      const replica = engine?.device?.activeReplica;
      return replica?.meta.state === state && (!sent || replica.entries().every((entry) => entry.state === 'acked'));
    }), { state, sent });
  }

  // Every store holds its account's `records`, `{ [product]: { records } }`. A store has nothing left to send before the rows
  // its account answered with are pulled.
  async holds(account) {
    await this.page.waitForFunction((account) => window.wmSyncReplicas.sessions.every(({ product, engine }) => {
      const held = new Set(engine.device.activeReplica.confirmedRows(`self/${product}`).map(({ id }) => id));
      return account[product].records.every((id) => held.has(id));
    }), account);
  }

  commit(product, operations) {
    return this.page.evaluate(([product, operations]) => window.wmSyncReplicas.of(product).engine.commit(`self/${product}`, operations), [product, operations]);
  }

  async signsIn(account) {
    await this.page.evaluate((token) => { window.location.hash = `#/auth?token=${token}`; }, account);
  }

  async answers(name) {
    await this.page.getByRole('dialog').getByRole('button', { name, exact: true }).click();
    await this.page.getByRole('dialog').waitFor({ state: 'detached' });
  }

  // What each store holds: whose it is, what waits to be sent, and the records its account sent it.
  stores() {
    return this.page.evaluate(() => Object.fromEntries(window.wmSyncReplicas.sessions.map(({ product, engine }) => {
      const replica = engine.device.activeReplica;
      const { state, account } = replica.meta;
      const records = replica.confirmedRows(`self/${product}`).filter(({ t }) => ['tree', 'weighin', 'journalState'].includes(t));
      return [product, { held: account ? `${state} ${account}` : state, unsent: replica.outbox.filter((entry) => entry.state !== 'acked').length,
        records: records.map(({ id }) => id).sort() }];
    })));
  }
}

test('Chromium: one sign-in, its Cancel and a sign-out reach all three stores, each syncing with its own service', { timeout: 300_000 }, async (t) => {
  await ready;
  backend = new Backend();
  const weighIn = (day) => [{ op: 'put', t: 'weighin', id: day, f: { kg: 80, recordedAt: Date.UTC(2026, 0, 1, 8) } }];
  const tree = (id) => [{ op: 'create', t: 'tree', id }];
  const account = {
    roadmap: { held: 'bound A', unsent: 0, records: ['t_0000000000000001', 't_00000000000000aa'] },
    journal: { held: 'bound A', unsent: 0, records: ['journalState'] },
    gym: { held: 'bound A', unsent: 0, records: ['2026-01-01', '2026-01-02'] },
  };

  const elsewhere = await Visitor.arrives(t);
  await elsewhere.signsIn('A');
  await elsewhere.settled('bound');
  await elsewhere.commit('roadmap', tree('t_00000000000000aa'));
  await elsewhere.commit('gym', weighIn('2026-01-01'));
  await elsewhere.settled('bound', { sent: true });

  const visitor = await Visitor.arrives(t);
  await visitor.commit('roadmap', tree('t_0000000000000001'));
  await visitor.commit('journal', [{ op: 'write', t: 'journalState', id: 'journalState', f: { firstPage: 'retired' } }]);
  await visitor.commit('gym', weighIn('2026-01-02'));
  const before = await visitor.stores();

  await visitor.signsIn('A');
  await visitor.answers('Cancel sign-in');
  const cancelled = { stores: await visitor.stores(), sessions: [...backend.sessions.keys()] };

  await visitor.signsIn('A');
  await visitor.answers('Add');
  await visitor.settled('bound', { sent: true });
  await visitor.page.reload();
  await visitor.settled('bound', { sent: true });
  await visitor.holds(account);
  const added = await visitor.stores();

  await elsewhere.page.reload();
  await elsewhere.settled('bound');
  await elsewhere.holds(account);
  const synced = await elsewhere.stores();

  await visitor.page.getByRole('button', { name: 'Account — John Doe', exact: true }).click();
  await visitor.page.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
  await visitor.answers('Sign out');
  await visitor.settled('anon');
  const signedOut = { stores: await visitor.stores(), sessions: [...backend.sessions.keys()] };

  const nothing = { held: 'anon', unsent: 0, records: [] };
  assert.deepEqual({ before, cancelled, added, synced, signedOut, reached: [...backend.reached].sort(), failures: [...elsewhere.failures, ...visitor.failures] }, {
    before: { roadmap: { ...nothing, unsent: 1 }, journal: { ...nothing, unsent: 1 }, gym: { ...nothing, unsent: 1 } },
    cancelled: { stores: before, sessions: ['ses_1'] },
    added: account,
    synced: account,
    signedOut: { stores: { roadmap: nothing, journal: nothing, gym: nothing }, sessions: ['ses_1'] },
    reached: ['gym', 'journal', 'roadmap'],
    failures: [],
  });
});
