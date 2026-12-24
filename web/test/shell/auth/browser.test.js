import { SYNC_STATUS, ANONYMOUS_OWNER, LAPSED_SESSION } from '../../../src/products/roadmap/copy.js';
import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { beacon, withBrowserErrors } from '../../products/roadmap/browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';

let server, browser, origin;
const root = fileURLToPath(new URL('../../../', import.meta.url));
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-auth-test`, plugins: [catalogImports(), {
    name: 'auth-upgrade-fixture', enforce: 'pre',
    configureServer(server) {
      server.middlewares.use('/auth-test', (_request, response) => {
        response.setHeader('Content-Type', 'text/html');
        response.end('<!doctype html><title>Account update test</title><div id="root"></div><script type="module" src="/auth-test-fixture.js"></script>');
      });
    },
    resolveId(id) {
      if (id === '/auth-test-fixture.js') return id;
      if (id.endsWith('/telemetry/beacon.js')) return '\0auth-events';
      if (id.endsWith('/telemetry/sentry.js')) return '\0auth-issues';
    },
    load(id) {
      if (id === '\0auth-events') return beacon;
      // Sentry reports gather, whole but for their stack, in window.issues.
      if (id === '\0auth-issues') return 'export function captureError(kind, message, stack, route, tags = {}) { (window.issues ??= []).push({ kind, message, route, tags }); }';
      if (id === '/auth-test-fixture.js') return `
        import React from 'react';
        import { createRoot } from 'react-dom/client';
        import AuthProvider, { useAuth } from '/src/shell/auth/AuthProvider.jsx';
        import { verifyToken } from '/src/shell/auth/AuthClient.js';
        import { DangerSection } from '/src/shell/settings/DangerSection.jsx';
        import { deviceReplicas } from '/src/shell/replicas.js';
        import { BrowserSyncEngine } from '/src/platform/sync/engine.js';
        import * as registries from '/test/platform/sync/registries.js';
        import { registerRoomStatus, useRoomStatus } from '/src/shell/roomStatus.js';
        import { Shell } from '/src/shell/chrome/Shell.jsx';
        import { SignInDoorProvider } from '/src/shell/auth/SignInDoor.jsx';
        import { useRoomSaving } from '/src/products/roadmap/room/useRoomSaving.js';
        import '/src/styles/global.css';
        const nothing = () => {};
        window.verifyToken = verifyToken;
        // A room's saving status as its reading reports it: live, nothing unsent, and online as the browser says.
        class LiveStatus {
          constructor() { this.treeId = 't_offline_transition'; this.handlers = new Set(); this.emit = () => this.handlers.forEach((handler) => handler(this.statusSnapshot())); }
          statusSnapshot() { return { phase: 'live', online: navigator.onLine, structurePending: 0, progressPending: 0, structureInFlight: 0, progressInFlight: 0 }; }
          subscribeStatus(handler) {
            this.handlers.add(handler);
            handler(this.statusSnapshot());
            window.addEventListener('online', this.emit);
            window.addEventListener('offline', this.emit);
            return () => { this.handlers.delete(handler); window.removeEventListener('online', this.emit); window.removeEventListener('offline', this.emit); };
          }
        }
        function LiveRoom() {
          const { status, lapsed } = useAuth();
          const [session] = React.useState(() => new LiveStatus());
          const { syncSnapshot } = useRoomSaving({ treeId: 't_offline_transition', syncSession: session,
            owner: true, status, lapsed, phone: false, openSignInDoor: nothing });
          return React.createElement('output', { id: 'live-room', 'data-phase': syncSnapshot?.phase,
            'data-online': String(syncSnapshot?.online) }, status);
        }
        function RoomPublication() {
          React.useLayoutEffect(() => {
            const room = registerRoomStatus();
            room.publish({ line: 'Room offline', connectivity: 'offline' });
            return () => room.release();
          }, []);
          return React.createElement('p', { id: 'room-state' }, 'Room offline');
        }
        function AuthView({ room }) {
          const auth = useAuth(); window.auth = auth;
          const publication = useRoomStatus();
          return React.createElement('div', null, room === true && React.createElement(RoomPublication),
            room === 'live' && React.createElement(SignInDoorProvider, null, React.createElement(Shell, {
              location: { pathname: '/app', hash: '', search: '' }, neutral: { Component: LiveRoom },
            })), React.createElement('p', { id: 'auth-state' }, auth.status),
            React.createElement('p', { id: 'room-publication' }, JSON.stringify(publication)),
            // This browser signs out as the account menu's Sign out does, and closes the account from Settings' Danger.
            auth.status === 'signed-in' && React.createElement(React.Fragment, null,
              React.createElement('button', { type: 'button', onClick: () => auth.signOut() }, 'Sign out'), React.createElement(DangerSection)));
        }
        // Mounts the provider over the browser's three stores, each product's engine started, \`engine\` being the seat's. Their
        // services answer 426 where they \`upgrade\`, else hello alone.
        window.mountAuth = async ({ upgrade = true, room = false } = {}) => {
          window.syncFailures = [];
          window.replicas = deviceReplicas();
          for (const session of replicas.sessions) {
            const { product, storeName } = session;
            const registry = registries[product];
            const hello = () => ({ status: 200, body: { serverTime: Date.now(), epoch: 'test', as: 'A', registry: registry.name,
              schema: registry.version, minSchema: registry.minVersion, holdsRecords: { [product]: false } } });
            const answer = (endpoint) => (upgrade ? { status: 426, body: {} } : endpoint === 'hello' ? hello() : { status: 503, body: {} });
            const options = { registry, limits: { SIGNOUT_FLUSH_MS: 30 },
              transport: { request: async (endpoint) => ({ response: answer(endpoint), timing: { send: session.engine.reading(), recv: session.engine.reading() } }),
                openLive() { throw new Error('offline'); } },
              telemetry: { failure(operation) { syncFailures.push(operation); }, event() {} } };
            if (room === 'live') await session.open(options);
            else {
              session.engine = await BrowserSyncEngine.open({ ...options, storeName });
              await session.engine.start();
            }
            session.opening = Promise.resolve(session.engine);
            session.open = ({ endSession }) => { session.engine.endSession = endSession; return session.opening; };
            session.publish({ engine: session.engine, ready: true, online: room !== true });
          }
          window.engine = replicas.seat.engine;
          window.app = createRoot(document.getElementById('root'));
          app.render(React.createElement(AuthProvider, { replicas }, React.createElement(AuthView, { room })));
        };
      `;
    },
  }], optimizeDeps: { include: ['react', 'react-dom/client'] },
  server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../', import.meta.url))] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => { await ready; await browser?.close(); await server?.close(); });

async function open(context) {
  await context.route('**/v1/**', (route) => route.fulfill({ status: 200, contentType: 'application/json', body: '{}' }));
  await context.route('**/v1/me', (route) => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ user: { id: 'A', name: 'Ada' }, session: 's1' }) }));
  const page = await context.newPage();
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/auth-test`);
    await page.waitForFunction(() => typeof mountAuth === 'function');
    await page.evaluate(() => mountAuth());
    await page.getByRole('alert').filter({ hasText: 'Update required.' }).waitFor();
    // A sign-in binds on the device alone, whatever the services answer, and may end after their first refusal is shown.
    await page.locator('#auth-state').filter({ hasText: 'signed-in' }).waitFor();
  });
  return page;
}

async function pending(page) {
  return page.evaluate(async () => {
    await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: 't_0000000000000001' }]);
    return { gestureId: engine.device.activeReplica.outbox[0].gestureId, device: (await engine.store.read()).device.toJSON() };
  });
}

test('Chromium: a 426 shows the update state; a verified latest-shell reload retains pending local work', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context);
    assert.equal(await page.getByText('Couldn’t finish updating your account on this device. Try again.').count(), 0);
    const before = await pending(page);
    await page.evaluate(() => {
      window.shellRequests = [];
      Object.defineProperty(navigator, 'serviceWorker', { configurable: true, value: {
        controller: { postMessage(message, ports) { shellRequests.push(message); window.replyToShell = ports[0]; } },
      } });
    });
    await page.getByRole('button', { name: 'Reload latest version' }).click();
    await page.getByRole('button', { name: 'Fetching update…' }).waitFor();
    assert.equal(page.url(), `${origin}/auth-test`);
    assert.deepEqual(await page.evaluate(() => shellRequests), [{ type: 'refresh-shell' }]);
    assert.deepEqual(await page.evaluate(async () => (await engine.store.read()).device.toJSON()), before.device);
    const navigation = page.waitForNavigation({ waitUntil: 'domcontentloaded' });
    await page.evaluate(() => replyToShell.postMessage({ ok: true }));
    await navigation;
    await page.waitForFunction(() => typeof mountAuth === 'function');
    await page.evaluate(() => mountAuth());
    await page.getByRole('alert').filter({ hasText: 'Update required.' }).waitFor();
    const retained = await page.evaluate(async () => (await engine.store.read()).device.toJSON());
    assert.deepEqual(retained, before.device);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.outbox[0].gestureId), before.gestureId);
  } finally { await context.close(); }
});

async function settings(context) {
  const state = { signedIn: true, userId: 'A', sessionId: 'this', requests: [], closures: [], closeStatus: 200 };
  await context.route('**/v1/me', async (route) => {
    const method = route.request().method();
    state.requests.push(`${method} /v1/me`);
    if (method === 'DELETE') {
      state.closures.push(route.request().postDataJSON());
      if (state.beforeClose) await state.beforeClose();
      if (state.closeStatus === 200) state.signedIn = false;
      if (state.closeResponseLost) return route.abort('failed');
      return route.fulfill({ status: state.closeStatus, contentType: 'application/json', body: '{}' });
    }
    return route.fulfill({ status: state.signedIn ? 200 : 401, contentType: 'application/json',
      body: JSON.stringify({ user: { id: state.userId, name: 'Ada', email: 'ada@example.test' }, session: state.sessionId }) });
  });
  await context.route('**/v1/sessions', (route) => route.fulfill({ status: 200, contentType: 'application/json',
    body: JSON.stringify({ sessions: state.sessionId ? [{ id: state.sessionId, current: true, userAgent: 'Firefox/120' }] : [] }) }));
  await context.route('**/v1/sessions/*', (route) => {
    const id = new URL(route.request().url()).pathname.split('/').at(-1);
    state.requests.push(`DELETE /v1/sessions/${id}`);
    if (id === state.sessionId) state.signedIn = false;
    return route.fulfill({ status: 204 });
  });
  const page = await context.newPage();
  await page.goto(`${origin}/auth-test#/settings`);
  await page.waitForFunction(() => typeof mountAuth === 'function');
  await page.evaluate(() => mountAuth({ upgrade: false }));
  await page.getByRole('button', { name: 'Sign out', exact: true }).waitFor();
  await pending(page);
  return { page, state };
}

test('Chromium: signing this browser out waits for Keep/Discard; Cancel and storage failure do not navigate', async () => {
  await ready;
  for (const choice of ['Keep', 'Discard']) {
    const context = await browser.newContext();
    try {
      const { page, state } = await settings(context);
      const replica = await page.evaluate(() => engine.device.activeReplica.id);
      await page.getByRole('button', { name: 'Sign out', exact: true }).click();
      const dialog = page.getByRole('dialog').filter({ hasText: 'Keep unsent changes?' });
      await dialog.waitFor();
      assert.equal(page.url(), `${origin}/auth-test#/settings`);
      assert.equal(await page.locator('#auth-state').textContent(), 'signed-in');
      assert.equal(state.signedIn, true);
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'hidden' });
      await page.evaluate(() => auth.refresh());
      assert.equal(page.url(), `${origin}/auth-test#/settings`);
      assert.equal(state.signedIn, true);
      assert.deepEqual(state.requests.filter((request) => !request.startsWith('GET')), []);
      await page.getByRole('button', { name: 'Sign out', exact: true }).click();
      await dialog.waitFor();
      await page.evaluate(() => {
        const transact = engine.store.transact.bind(engine.store);
        engine.store.transact = (...args) => window.refuseStorage
          ? Promise.reject(new DOMException('storage refused', 'QuotaExceededError')) : transact(...args);
        window.refuseStorage = true;
      });
      await dialog.getByRole('button', { name: choice, exact: true }).click();
      await dialog.getByRole('alert').waitFor();
      assert.equal(page.url(), `${origin}/auth-test#/settings`);
      assert.equal(state.signedIn, true);
      assert.equal(await page.evaluate(() => engine.device.activeReplica.id), replica);
      await page.evaluate(() => { window.refuseStorage = false; });
      await dialog.getByRole('button', { name: choice, exact: true }).click();
      await page.waitForFunction(() => document.getElementById('auth-state').textContent === 'ghost');
      assert.equal(page.url(), `${origin}/auth-test#/settings`);
      assert.equal(state.signedIn, false);
      assert.deepEqual(state.requests.filter((request) => !request.startsWith('GET')), ['DELETE /v1/sessions/this', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this']);
      assert.deepEqual(await page.evaluate((replica) => {
        const retained = engine.device.replicas.find((each) => each.id === replica);
        return retained ? { state: retained.meta.state, entries: retained.outbox.length } : null;
      }, replica), choice === 'Keep' ? { state: 'dormant', entries: 1 } : null);
    } finally { await context.close(); }
  }
});

// Two tabs of one browser signed in on session s1, which another device revokes. The context's routes play the server and
// the browser's one cookie jar the tabs share: a request carries the cookie the jar holds as it arrives, a verify sets s2,
// a logout ends the session its cookie names and empties the jar. Tab A's read of the account is held where `moment` says,
// its answer taken as it arrived, while tab B completes a magic-link sign-in.
for (const moment of ['before the clear reads again', 'while the clear holds the cookie']) {
  test(`Chromium: a tab clears the cookie of a revoked session once, and a sign-in another tab completes ${moment} stays signed in`, async () => {
    await ready;
    const context = await browser.newContext();
    try {
      const server = { cookie: 's1', sessions: new Set(['s1']), reads: [], logouts: [], hold: null };
      const pages = new Map();
      await context.route('**/v1/me', async (route) => {
        const { cookie } = server;
        const user = server.sessions.has(cookie) ? { id: 'A', name: 'Ada', email: 'ada@example.test' } : null;
        const tab = pages.get(route.request().frame().page());
        server.reads.push({ tab, cookie });
        if (server.hold?.tab === tab && server.reads.filter((read) => read.tab === tab).length === server.hold.read) {
          server.hold.reached();
          await server.hold.released;
        }
        return route.fulfill({ status: user ? 200 : 401, contentType: 'application/json', body: JSON.stringify(user ? { user, session: cookie } : {}) });
      });
      await context.route('**/v1/auth/verify', (route) => {
        server.cookie = 's2'; server.sessions.add('s2'); server.verified?.();
        return route.fulfill({ status: 200, contentType: 'application/json',
          body: JSON.stringify({ user: { id: 'A', name: 'Ada', email: 'ada@example.test' } }) });
      });
      await context.route('**/v1/sessions', (route) => route.fulfill({ status: 200, contentType: 'application/json', body: '{"sessions":[]}' }));
      await context.route('**/v1/auth/logout', (route) => {
        server.logouts.push({ tab: pages.get(route.request().frame().page()), cookie: server.cookie });
        server.sessions.delete(server.cookie); server.cookie = null;
        return route.fulfill({ status: 204 });
      });
      const errors = [];
      const open = async (tab) => {
        const page = await context.newPage();
        pages.set(page, tab);
        page.on('pageerror', (error) => errors.push(`${tab}: ${error.message}`));
        await page.goto(`${origin}/auth-test`);
        await page.waitForFunction(() => typeof mountAuth === 'function');
        await page.evaluate(() => mountAuth({ upgrade: false }));
        await page.waitForFunction(() => document.getElementById('auth-state')?.textContent === 'signed-in');
        return page;
      };
      const a = await open('A');
      const b = await open('B');
      server.sessions.delete('s1');
      const reached = new Promise((resolve) => {
        server.hold = { tab: 'A', read: server.reads.filter((read) => read.tab === 'A').length + (moment.startsWith('before') ? 1 : 2), reached: resolve };
      });
      let release;
      server.hold.released = new Promise((resolve) => { release = resolve; });
      await a.evaluate(() => { window.refreshing = auth.refresh(); });
      await reached;
      const signIn = () => b.evaluate(() => { window.signingIn = verifyToken('link').then(({ user }) => auth.signIn(user)); });
      if (moment.startsWith('before')) {
        await signIn();
        await b.evaluate(() => window.signingIn);
      } else {
        // B's verify either waits for the cookie, or reaches the server first and sets s2 before A's held read answers.
        const verified = new Promise((resolve) => { server.verified = resolve; });
        await signIn();
        const waiting = b.waitForFunction(() => {
          navigator.locks.query().then(({ pending }) => { window.waitsForCookie = pending.some((lock) => lock.name === 'windmill:auth-cookie'); });
          return window.waitsForCookie === true;
        });
        waiting.catch(() => {});
        await Promise.race([verified, waiting]);
      }
      release();
      await a.evaluate(() => window.refreshing);
      await b.evaluate(() => window.signingIn);
      await a.evaluate(async () => { await auth.refresh(); await new Promise(requestAnimationFrame); });
      assert.deepEqual({
        cookie: server.cookie, live: [...server.sessions], logouts: server.logouts, errors,
        a: await a.locator('#auth-state').textContent(), b: await b.locator('#auth-state').textContent(),
        told: { a: await a.evaluate(() => (window.events ?? []).filter((event) => event.name === 'auth_session_cleared')),
          b: await b.evaluate(() => (window.events ?? []).filter((event) => event.name === 'auth_session_cleared')) },
      }, {
        cookie: 's2', live: ['s2'], errors: [], a: 'signed-in', b: 'signed-in',
        logouts: moment.startsWith('before') ? [] : [{ tab: 'A', cookie: 's1' }],
        told: { a: [{ name: 'auth_session_cleared', props: { outcome: moment.startsWith('before') ? 'kept' : 'cleared' } }], b: [] },
      });
    } finally { await context.close(); }
  });
}

// The same played server and shared cookie jar: a lapse is cleared once, whichever tab or page reads it next, until a
// sign-in brings a cookie back.
test('Chromium: a lapsed session\'s cookie is cleared once a lapse: one logout and one event across a reload and a second tab, and one again after a sign-in lapses', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const server = { cookie: 's1', sessions: new Set(['s1']), logouts: [] };
    const pages = new Map();
    await context.route('**/v1/me', (route) => {
      const user = server.sessions.has(server.cookie) ? { id: 'A', name: 'Ada', email: 'ada@example.test' } : null;
      return route.fulfill({ status: user ? 200 : 401, contentType: 'application/json', body: JSON.stringify(user ? { user, session: server.cookie } : {}) });
    });
    await context.route('**/v1/auth/verify', (route) => {
      server.cookie = 's2'; server.sessions.add('s2');
      return route.fulfill({ status: 200, contentType: 'application/json',
        body: JSON.stringify({ user: { id: 'A', name: 'Ada', email: 'ada@example.test' } }) });
    });
    await context.route('**/v1/sessions', (route) => route.fulfill({ status: 200, contentType: 'application/json', body: '{"sessions":[]}' }));
    await context.route('**/v1/auth/logout', (route) => {
      server.logouts.push({ tab: pages.get(route.request().frame().page()), cookie: server.cookie });
      server.sessions.delete(server.cookie); server.cookie = null;
      return route.fulfill({ status: 204 });
    });
    const errors = [];
    const mount = async (page, state) => {
      await page.waitForFunction(() => typeof mountAuth === 'function');
      await page.evaluate(() => mountAuth({ upgrade: false }));
      await page.waitForFunction((wanted) => document.getElementById('auth-state')?.textContent === wanted, state);
      await page.evaluate(() => auth.refresh());
    };
    const open = async (tab, state) => {
      const page = await context.newPage();
      pages.set(page, tab);
      page.on('pageerror', (error) => errors.push(`${tab}: ${error.message}`));
      await page.goto(`${origin}/auth-test`);
      await mount(page, state);
      return page;
    };
    const told = (page) => page.evaluate(() => (window.events ?? []).filter((event) => event.name === 'auth_session_cleared')
      .map((event) => event.props.outcome));
    const a = await open('A', 'signed-in');
    server.sessions.delete('s1');
    await a.evaluate(() => auth.refresh());
    const lapse = await told(a);
    await a.reload();
    await mount(a, 'ghost');
    const reloaded = await told(a);
    const b = await open('B', 'ghost');
    const opened = await told(b);
    const cleared = [...server.logouts];
    await b.evaluate(async () => { const { user } = await verifyToken('link'); await auth.signIn(user); });
    await a.waitForFunction(() => document.getElementById('auth-state')?.textContent === 'signed-in');
    server.sessions.delete('s2');
    await b.evaluate(() => auth.refresh());
    await a.evaluate(() => auth.refresh());
    assert.deepEqual({ cleared, told: { lapse, reloaded, opened, again: await told(b), aAgain: await told(a) },
      logouts: server.logouts, cookie: server.cookie, errors }, {
      cleared: [{ tab: 'A', cookie: 's1' }],
      told: { lapse: ['cleared'], reloaded: [], opened: [], again: ['cleared'], aAgain: [] },
      logouts: [{ tab: 'A', cookie: 's1' }, { tab: 'B', cookie: 's2' }], cookie: null, errors: [],
    });
  } finally { await context.close(); }
});

// Another page of the origin holds the cookie lock and never lets it go, as a sign-in whose request hangs would.
test('Chromium: a lapse read while the cookie lock stays held lapses the seat anyway, tells failed once, marks nothing and waits no more at later reads', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const server = { cookie: 's1', sessions: new Set(['s1']), logouts: 0 };
    await context.route('**/v1/me', (route) => {
      const user = server.sessions.has(server.cookie) ? { id: 'A', name: 'Ada', email: 'ada@example.test' } : null;
      return route.fulfill({ status: user ? 200 : 401, contentType: 'application/json', body: JSON.stringify(user ? { user, session: server.cookie } : {}) });
    });
    await context.route('**/v1/sessions', (route) => route.fulfill({ status: 200, contentType: 'application/json', body: '{"sessions":[]}' }));
    await context.route('**/v1/auth/logout', (route) => { server.logouts += 1; return route.fulfill({ status: 204 }); });
    const page = await context.newPage();
    await page.goto(`${origin}/auth-test`);
    await page.waitForFunction(() => typeof mountAuth === 'function');
    await page.evaluate(() => mountAuth({ upgrade: false }));
    await page.waitForFunction(() => document.getElementById('auth-state')?.textContent === 'signed-in');
    const holder = await context.newPage();
    await holder.goto(`${origin}/auth-test`);
    await holder.evaluate(() => { navigator.locks.request('windmill:auth-cookie', () => new Promise(() => {})); });
    await holder.waitForFunction(() => {
      navigator.locks.query().then(({ held }) => { window.holding = held.some((lock) => lock.name === 'windmill:auth-cookie'); });
      return window.holding === true;
    });
    server.sessions.delete('s1');
    const seat = () => page.evaluate(async () => {
      await new Promise(requestAnimationFrame);
      return { state: document.getElementById('auth-state').textContent, lapsed: auth.lapsed, hint: JSON.parse(localStorage.getItem('windmill:auth-hint')),
        told: (window.events ?? []).filter((event) => event.name === 'auth_session_cleared').map((event) => event.props.outcome) };
    });
    await page.evaluate(() => auth.refresh());
    const lapsed = await seat();
    const started = Date.now();
    await page.evaluate(() => auth.refresh());
    await page.evaluate(() => auth.refresh());
    const waited = Date.now() - started;
    assert.deepEqual({ lapsed, later: await seat(), quick: waited < 5000, logouts: server.logouts }, {
      lapsed: { state: 'ghost', lapsed: true, hint: { status: 'ghost' }, told: ['failed'] },
      later: { state: 'ghost', lapsed: true, hint: { status: 'ghost' }, told: ['failed'] },
      quick: true, logouts: 0,
    });
  } finally { await context.close(); }
});

test('Chromium: a magic-link verify the server never answers gives up after its 10 seconds as unreachable and lets go of the cookie lock', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    await context.route('**/v1/auth/verify', () => {});
    const page = await context.newPage();
    await page.goto(`${origin}/auth-test`);
    await page.waitForFunction(() => typeof verifyToken === 'function');
    const outcome = await page.evaluate(() => Promise.race([verifyToken('link').then(() => 'verified', (error) => error.code),
      new Promise((resolve) => { setTimeout(() => resolve('still waiting'), 15000); })]));
    const held = await page.evaluate(async () => (await navigator.locks.query()).held.filter((lock) => lock.name === 'windmill:auth-cookie').length);
    assert.deepEqual({ outcome, held }, { outcome: 'unreachable', held: 0 });
  } finally { await context.close(); }
});

test('Chromium: a browser without Web Locks verifies a magic link, so the person is signed in, and clears a lapsed cookie without the lock', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    await context.addInitScript(() => { Object.defineProperty(Navigator.prototype, 'locks', { get: () => undefined, configurable: true }); });
    const server = { cookie: null, sessions: new Set(), logouts: [] };
    await context.route('**/v1/me', (route) => {
      const user = server.sessions.has(server.cookie) ? { id: 'A', name: 'Ada', email: 'ada@example.test' } : null;
      return route.fulfill({ status: user ? 200 : 401, contentType: 'application/json', body: JSON.stringify(user ? { user, session: server.cookie } : {}) });
    });
    await context.route('**/v1/auth/verify', (route) => {
      server.cookie = 's2'; server.sessions.add('s2');
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ user: { id: 'A', name: 'Ada', email: 'ada@example.test' } }) });
    });
    await context.route('**/v1/auth/logout', (route) => {
      server.logouts.push(server.cookie); server.sessions.delete(server.cookie); server.cookie = null;
      return route.fulfill({ status: 204 });
    });
    const page = await context.newPage();
    await page.goto(`${origin}/auth-test`);
    await page.waitForFunction(() => typeof verifyToken === 'function');
    const signedIn = await page.evaluate(async () => {
      const { fetchMe } = await import('/src/shell/auth/AuthClient.js');
      const { user } = await verifyToken('link');
      return { locks: typeof navigator.locks, verified: user.id, me: (await fetchMe()).user?.id ?? null };
    });
    server.sessions.delete('s2');
    const cleared = await page.evaluate(async () => {
      const { clearLapsedCookie, fetchMe } = await import('/src/shell/auth/AuthClient.js');
      let marked = false;
      const outcome = await clearLapsedCookie(() => fetchMe(), { cleared: () => false, record: () => { marked = true; } });
      return { outcome: outcome.outcome, marked };
    });
    assert.deepEqual({ signedIn, cleared, logouts: server.logouts }, {
      signedIn: { locks: 'undefined', verified: 'A', me: 'A' }, cleared: { outcome: 'cleared', marked: true }, logouts: ['s2'],
    });
  } finally { await context.close(); }
});

test('Chromium: account closure discards without asking; failed server and local cleanup remain retryable', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const { page, state } = await settings(context);
    const replica = await page.evaluate(() => engine.device.activeReplica.id);
    await page.getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByPlaceholder('ada@example.test').fill('ada@example.test');
    state.sessionId = null;
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
    assert.deepEqual(state.requests.filter((request) => request.startsWith('DELETE')), []);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.id), replica);
    state.sessionId = 'this';
    await page.evaluate(() => {
      window.failMarker = true;
      const transact = engine.store.transact.bind(engine.store);
      engine.store.transact = (change, options) => {
        if (window.storageBlocked) return Promise.reject(new DOMException('storage refused', 'QuotaExceededError'));
        return transact((device) => {
          const answer = change(device);
          if (window.failMarker && device.meta.closingAccount) {
            window.storageBlocked = true;
            throw new DOMException('storage refused', 'QuotaExceededError');
          }
          return answer;
        }, options);
      };
    });
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
    assert.equal(page.url(), `${origin}/auth-test#/settings`);
    assert.deepEqual(state.requests.filter((request) => request.startsWith('DELETE')), []);
    assert.equal(await page.evaluate(() => !!engine.releaseSignOut), true);
    await page.evaluate(() => { window.failMarker = false; window.storageBlocked = false; });
    state.closeStatus = 503;
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
    assert.equal(page.url(), `${origin}/auth-test#/settings`);
    assert.equal(state.signedIn, true);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.id), replica);
    assert.equal(await page.evaluate(() => engine.signingOut), false);
    state.closeStatus = 200;
    state.beforeClose = () => page.evaluate(async () => {
      await engine.commit('self/roadmap', [{ op: 'create', t: 'tree', id: 't_0000000000000002' }]);
      const transact = engine.store.transact.bind(engine.store);
      engine.store.transact = (...args) => window.refuseStorage
        ? Promise.reject(new DOMException('storage refused', 'QuotaExceededError')) : transact(...args);
      window.refuseStorage = true;
    });
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
    assert.equal(state.signedIn, false);
    assert.equal(page.url(), `${origin}/auth-test#/settings`);
    assert.equal(await page.getByRole('dialog').count(), 0);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.id), replica);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.outbox.length), 2);
    await page.evaluate(() => auth.refresh().catch(() => {}));
    assert.deepEqual(state.requests.filter((request) => request.startsWith('DELETE')), ['DELETE /v1/me', 'DELETE /v1/me']);
    await page.evaluate(() => { window.refuseStorage = false; });
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.waitForURL(`${origin}/auth-test#/`);
    assert.equal(await page.locator('#auth-state').textContent(), 'ghost');
    assert.equal(await page.getByRole('dialog').count(), 0);
    assert.equal(await page.evaluate((replica) => engine.device.replicas.some((each) => each.id === replica), replica), false);
    assert.deepEqual(state.requests.filter((request) => request.startsWith('DELETE')), ['DELETE /v1/me', 'DELETE /v1/me', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this']);
  } finally { await context.close(); }
});

test('Chromium: closure names the confirmed account and a mismatch keeps its pending work', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const { page, state } = await settings(context);
    await page.waitForFunction(() => engine.device.activeReplica.meta.pushRetryAt);
    const replica = await page.evaluate(() => engine.device.activeReplica.toJSON());
    state.closeStatus = 409;
    await page.getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByPlaceholder('ada@example.test').fill('ada@example.test');
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
    assert.deepEqual(state.closures, [{ account: 'A' }]);
    assert.equal(state.signedIn, true);
    assert.equal(page.url(), `${origin}/auth-test#/settings`);
    const retained = await page.evaluate(() => engine.device.activeReplica.toJSON());
    // A fresh hello samples the clock; the bounded flush can schedule another send.
    delete replica.meta.pushRetryAt; delete retained.meta.pushRetryAt;
    delete replica.meta.clockReading; delete retained.meta.clockReading;
    assert.ok(retained.meta.offsetSamples.every(({ offset, rtt }) => Number.isFinite(offset) && Number.isFinite(rtt)));
    assert.ok(Number.isFinite(retained.meta.serverOffsetMs));
    delete replica.meta.offsetSamples; delete retained.meta.offsetSamples;
    delete replica.meta.serverOffsetMs; delete retained.meta.serverOffsetMs;
    assert.deepEqual(retained, replica);
    assert.equal(await page.evaluate(() => engine.device.meta.closingAccount), undefined);
    assert.equal(await page.evaluate(() => engine.signingOut), false);
  } finally { await context.close(); }
});

test('Chromium: closing reports to Sentry only what the server failed, once: never a refusal, a lost answer or a lapsed session', async () => {
  await ready;
  const failed = 'Couldn’t finish closing your account on this device. Try again.';
  const closes = (page) => page.evaluate(() => (window.events ?? []).filter((event) => event.name === 'account_close').map((event) => event.props.outcome));
  const context = await browser.newContext();
  try {
    const { page, state } = await settings(context);
    await page.getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByPlaceholder('ada@example.test').fill('ada@example.test');
    const act = page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true });
    for (const status of [400, 503]) {
      state.closeStatus = status;
      await act.click();
      await page.getByText(failed).waitFor();
      await page.waitForFunction((count) => (window.events ?? []).filter((event) => event.name === 'account_close').length === count, status === 400 ? 1 : 2);
    }
    state.closeResponseLost = true;
    await act.click();
    await page.waitForFunction(() => (window.events ?? []).filter((event) => event.name === 'account_close').length === 3);
    assert.deepEqual({ outcomes: await closes(page), issues: await page.evaluate(() => window.issues ?? []) }, {
      outcomes: ['failed', 'failed', 'failed'],
      issues: [{ kind: 'auth', message: 'auth-session', route: '/auth', tags: { status: '503' } }],
    });
  } finally { await context.close(); }

  const lapsing = await browser.newContext();
  try {
    const { page } = await settings(lapsing);
    await page.getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByPlaceholder('ada@example.test').fill('ada@example.test');
    await lapsing.route('**/v1/me', (route) => route.fulfill({ status: 401, contentType: 'application/json', body: '{}' }));
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByRole('alertdialog').getByText('Your session has ended — sign in again to make this change.').waitFor();
    assert.deepEqual({ outcomes: await closes(page), issues: await page.evaluate(() => window.issues ?? []) }, { outcomes: ['lapsed'], issues: [] });
  } finally { await lapsing.close(); }
});

test('Chromium: closure survives reload after failed local discard or a lost response without closing a successor account', async () => {
  await ready;
  for (const failure of ['storage', 'lost-response-B', 'lost-response-A']) {
    const context = await browser.newContext();
    try {
      const { page, state } = await settings(context);
      const replica = await page.evaluate(() => engine.device.activeReplica.id);
      if (failure === 'storage') state.beforeClose = () => page.evaluate(() => {
        engine.store.transact = () => Promise.reject(new DOMException('storage refused', 'QuotaExceededError'));
      });
      else state.closeResponseLost = true;
      await page.getByRole('button', { name: 'Close account', exact: true }).click();
      await page.getByPlaceholder('ada@example.test').fill('ada@example.test');
      await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
      await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
      assert.equal(state.signedIn, false);
      assert.deepEqual(await page.evaluate(() => engine.device.meta.closingAccount), { account: 'A', sessionId: 'this' });
      assert.equal(await page.evaluate(() => engine.device.activeReplica.id), replica);
      if (failure !== 'storage') { state.userId = failure.endsWith('A') ? 'A' : 'B'; state.sessionId = 'fresh'; state.signedIn = true; }
      await page.reload();
      await page.waitForFunction(() => typeof mountAuth === 'function');
      await page.evaluate(() => mountAuth({ upgrade: false }));
      // Whoever the browser holds once the closure is finished: no one, or the account that signed in since.
      await page.waitForFunction((status) => document.getElementById('auth-state').textContent === status, failure === 'storage' ? 'ghost' : 'signed-in');
      assert.equal(await page.getByRole('dialog').count(), 0);
      assert.equal(await page.evaluate((replica) => engine.device.replicas.some((each) => each.id === replica), replica), false);
      assert.equal(await page.evaluate(() => engine.device.meta.closingAccount), undefined);
      assert.deepEqual(state.requests.filter((request) => request.startsWith('DELETE')), ['DELETE /v1/me', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this']);
      assert.equal(state.signedIn, failure !== 'storage');
    } finally { await context.close(); }
  }
});

test('Chromium: a freshly verified session undoes account closure while discarding the old local replica', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const { page, state } = await settings(context);
    const replica = await page.evaluate(() => engine.device.activeReplica.id);
    state.beforeClose = () => page.evaluate(() => {
      window.refuseStorage = true;
      const transact = engine.store.transact.bind(engine.store);
      engine.store.transact = (...args) => window.refuseStorage
        ? Promise.reject(new DOMException('storage refused', 'QuotaExceededError')) : transact(...args);
    });
    await page.getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByPlaceholder('ada@example.test').fill('ada@example.test');
    await page.getByRole('alertdialog').getByRole('button', { name: 'Close account', exact: true }).click();
    await page.getByText('Couldn’t finish closing your account on this device. Try again.').waitFor();
    state.signedIn = true; state.sessionId = 'fresh';
    await page.evaluate(async () => {
      window.refuseStorage = false;
      await auth.signIn({ id: 'A', name: 'Ada', email: 'ada@example.test' });
    });
    assert.equal(await page.locator('#auth-state').textContent(), 'signed-in');
    assert.equal(state.signedIn, true);
    assert.deepEqual(state.requests.filter((request) => !request.startsWith('GET')), ['DELETE /v1/me', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this', 'DELETE /v1/sessions/this']);
    assert.equal(await page.evaluate((replica) => engine.device.replicas.some((each) => each.id === replica), replica), false);
    assert.deepEqual(await page.evaluate(() => ({ account: engine.device.activeReplica.meta.account,
      entries: engine.device.activeReplica.outbox.length, closing: engine.device.meta.closingAccount,
      session: engine.device.meta.session.id })), { account: 'A', entries: 0, closing: undefined, session: 'fresh' });
  } finally { await context.close(); }
});

test('Chromium: refused, stalled and broken shell updates keep the room and durable work available for retry', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context);
    const before = await pending(page);
    await page.evaluate(() => {
      const originalTimeout = window.setTimeout;
      window.setTimeout = (run, ms, ...args) => originalTimeout(run, ms === 30000 ? 40 : ms, ...args);
      window.updateMode = 'refused';
      Object.defineProperty(navigator, 'serviceWorker', { configurable: true, value: {
        controller: { postMessage(_message, ports) {
          if (updateMode === 'refused') ports[0].postMessage({ ok: false });
          if (updateMode === 'broken') throw new Error('worker unavailable');
        } },
      } });
    });
    for (const mode of ['refused', 'stalled', 'broken']) {
      await page.evaluate((mode) => { updateMode = mode; }, mode);
      await page.getByRole('button', { name: 'Reload latest version' }).click();
      await page.getByText('Couldn’t fetch the update. Your work is still here. Try again when connected.').waitFor();
      assert.equal(await page.getByRole('button', { name: 'Reload latest version' }).isEnabled(), true);
      assert.equal(page.url(), `${origin}/auth-test`);
      assert.deepEqual(await page.evaluate(async () => (await engine.store.read()).device.toJSON()), before.device);
    }
    await context.route(`${origin}/`, (route) => route.fulfill({ status: 503, body: 'unavailable' }));
    await page.evaluate(() => { Object.defineProperty(navigator, 'serviceWorker', { configurable: true, value: undefined }); });
    await page.getByRole('button', { name: 'Reload latest version' }).click();
    await page.getByText('Couldn’t fetch the update. Your work is still here. Try again when connected.').waitFor();
    assert.equal(await page.getByRole('button', { name: 'Reload latest version' }).isEnabled(), true);
    assert.equal(page.url(), `${origin}/auth-test`);
    assert.deepEqual(await page.evaluate(async () => (await engine.store.read()).device.toJSON()), before.device);

    // The update is there, and the person stays on a page with words not saved.
    await context.unroute(`${origin}/`);
    const asked = page.waitForEvent('dialog');
    await page.evaluate(() => window.addEventListener('beforeunload', (event) => event.preventDefault()));
    await page.getByRole('button', { name: 'Reload latest version' }).click();
    await (await asked).dismiss();
    await page.getByRole('button', { name: 'Reload latest version' }).click({ trial: true });
    assert.equal(page.url(), `${origin}/auth-test`);
  } finally { await context.close(); }
});

test('Chromium: a persisted restore refreshes the account; focus and delayed auth replies never write to the suspended store', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context);
    const before = await pending(page);
    let refreshes = 0;
    let delayedRoute;
    await context.route('**/v1/me', (route) => {
      refreshes++;
      if (refreshes === 1) { delayedRoute = route; return; }
      return route.fulfill({ status: 401, body: '{}' });
    });
    const request = page.waitForRequest('**/v1/me');
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await request;
    await page.evaluate(() => {
      window.dispatchEvent(new PageTransitionEvent('pagehide', { persisted: true }));
      window.dispatchEvent(new Event('focus'));
    });
    await page.waitForFunction(() => engine.closed);
    await delayedRoute.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ user: { id: 'A', name: 'Ada' }, session: 's1' }) });
    await page.evaluate(async () => { await new Promise((resolve) => setTimeout(resolve, 50)); });
    assert.equal(refreshes, 1);
    assert.deepEqual(await page.evaluate(() => syncFailures), []);
    await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true })));
    await page.waitForFunction(() => !engine.closed && document.getElementById('auth-state').textContent === 'ghost');
    // The restored page's read finds the session gone, and the one under the cookie lock finds it still so: the seat lapses,
    // its replica paused with the work it holds.
    assert.equal(refreshes, 3);
    const retained = await page.evaluate(async () => (await engine.store.read()).device.toJSON());
    const paused = structuredClone(before.device);
    paused.replicas.find(({ meta }) => meta.state === 'bound').meta.authPaused = true;
    assert.deepEqual(retained, paused);
  } finally { await context.close(); }
});

test('Chromium: the global offline notice yields only while a room publishes offline connectivity', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context);
    await withBrowserErrors(page, async () => {
      const notice = page.getByText('Offline. Coach, echoes, voice and export need a connection.', { exact: true });
      await page.evaluate(async () => {
        window.replicas.seat.publish({ online: false });
      });
      await notice.waitFor();
      await page.evaluate(async () => {
        const { registerRoomStatus } = await import('/src/shell/roomStatus.js');
        window.firstRoom = registerRoomStatus();
      });
      await page.waitForFunction(() => document.getElementById('room-publication')?.textContent === JSON.stringify({ status: null }));
      await notice.waitFor();
      for (const status of [
        { line: ANONYMOUS_OWNER },
        { line: LAPSED_SESSION },
        { line: SYNC_STATUS.saving, narrow: 'announce' },
        { line: 'Offline without a connectivity claim' },
      ]) {
        await page.evaluate((status) => firstRoom.publish(status), status);
        await page.waitForFunction((status) => document.getElementById('room-publication')?.textContent === JSON.stringify({ status }), status);
        await notice.waitFor();
        assert.equal(await notice.count(), 1);
      }
      await page.evaluate(() => firstRoom.publish({ line: 'Room offline', connectivity: 'offline' }));
      await notice.waitFor({ state: 'detached' });
      await page.evaluate(async () => {
        const { registerRoomStatus } = await import('/src/shell/roomStatus.js');
        window.secondRoom = registerRoomStatus();
        secondRoom.publish({ line: 'Another room offline', connectivity: 'offline' });
        firstRoom.release();
      });
      await page.waitForFunction(() => document.getElementById('room-publication')?.textContent === JSON.stringify({
        status: { line: 'Another room offline', connectivity: 'offline' },
      }));
      assert.equal(await notice.count(), 0);
      await page.evaluate(() => secondRoom.publish(null));
      await notice.waitFor();
      assert.equal(await notice.count(), 1);
      await page.evaluate(() => secondRoom.publish({ line: 'Room offline', connectivity: 'offline' }));
      await notice.waitFor({ state: 'detached' });
      await page.evaluate(() => secondRoom.release());
      await notice.waitFor();
      await page.evaluate(async () => {
        window.replicas.seat.publish({ online: true });
        secondRoom.release();
      });
      await notice.waitFor({ state: 'detached' });
    });
  } finally {
    await context.close();
  }
});


test('Chromium: an offline room owns the notice before its first painted frame', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    await context.route('**/v1/me', (route) => route.fulfill({ status: 401, contentType: 'application/json', body: '{"error":"sign in"}' }));
    const page = await context.newPage();
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/auth-test`);
      await page.waitForFunction(() => typeof mountAuth === 'function');
      await page.evaluate(async () => {
        window.paintedNotices = [];
        const inspect = () => {
          if (document.getElementById('room-state')) {
            paintedNotices.push([...document.querySelectorAll('[role="status"]')].map((element) => element.textContent));
          }
          if (paintedNotices.length < 3) requestAnimationFrame(inspect);
        };
        requestAnimationFrame(inspect);
        await mountAuth({ upgrade: false, room: true });
      });
      await page.waitForFunction(() => paintedNotices.length === 3);
      assert.deepEqual(await page.evaluate(() => paintedNotices), [[], [], []]);
      assert.equal(await page.locator('#room-state').textContent(), 'Room offline');
    });
  } finally { await context.close(); }
});

test('Chromium: an anonymous owner keeps the global offline signal beside the device-only line', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    await context.route('**/v1/me', (route) => route.fulfill({ status: 401, contentType: 'application/json', body: '{"error":"sign in"}' }));
    const page = await context.newPage();
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/auth-test`);
      await page.waitForFunction(() => typeof mountAuth === 'function');
      await page.evaluate(() => mountAuth({ upgrade: false }));
      await page.waitForFunction(() => document.getElementById('auth-state')?.textContent === 'ghost');
      await page.evaluate(async (line) => {
        const { registerRoomStatus } = await import('/src/shell/roomStatus.js');
        window.anonymousRoom = registerRoomStatus();
        anonymousRoom.publish({ line, narrow: 'device' });
        window.replicas.seat.publish({ online: false });
      }, ANONYMOUS_OWNER);
      const notice = page.getByText('Offline. Coach, echoes, voice and export need a connection.', { exact: true });
      await notice.waitFor();
      assert.deepEqual(await page.evaluate(() => ({ user: auth.user, status: auth.status, lapsed: auth.lapsed })),
        { user: null, status: 'ghost', lapsed: false });
      assert.equal(await notice.count(), 1);
    });
  } finally { await context.close(); }
});


test('Chromium: a live signed-in room going offline never inserts or paints the global notice', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    await context.route('**/v1/**', (route) => {
      const path = new URL(route.request().url()).pathname;
      const body = path === '/v1/me' ? { user: { id: 'A', name: 'Ada', email: 'ada@example.test' }, session: 's1' }
        : path === '/v1/sessions' ? { sessions: [] } : {};
      return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) });
    });
    const page = await context.newPage();
    await withBrowserErrors(page, async () => {
      await page.goto(`${origin}/auth-test`);
      await page.waitForFunction(() => typeof mountAuth === 'function');
      await page.evaluate(() => mountAuth({ upgrade: false, room: 'live' }));
      await page.locator('#live-room[data-phase="live"][data-online="true"]').waitFor();
      await page.waitForFunction(() => document.getElementById('live-room')?.textContent === 'signed-in');
      await page.locator('.wm-room-status').waitFor({ state: 'attached' });
      await page.getByRole('button', { name: 'Close account', exact: true }).waitFor();
      await page.evaluate(() => {
        window.committedNotices = [];
        window.paintedNotices = [];
        const record = (node) => {
          if (node.nodeType !== Node.ELEMENT_NODE) return;
          const statuses = [...node.querySelectorAll('[role="status"]')];
          if (node.matches('[role="status"]')) statuses.unshift(node);
          for (const status of statuses) if (status.textContent) committedNotices.push(status.textContent);
        };
        window.noticeObserver = new MutationObserver((records) => {
          for (const mutation of records) {
            for (const node of mutation.addedNodes) record(node);
            const target = mutation.target.nodeType === Node.ELEMENT_NODE ? mutation.target : mutation.target.parentElement;
            const status = target?.closest('[role="status"]');
            if (status?.textContent) committedNotices.push(status.textContent);
          }
        });
        noticeObserver.observe(document.body, { childList: true, subtree: true, characterData: true });
        window.addEventListener('offline', () => {
          const inspect = () => {
            paintedNotices.push([...document.querySelectorAll('[role="status"]')]
              .map((element) => element.textContent).filter(Boolean));
            if (paintedNotices.length < 4) requestAnimationFrame(inspect);
          };
          requestAnimationFrame(inspect);
        }, { once: true });
      });
      await context.setOffline(true);
      await page.locator('#live-room[data-online="false"]').waitFor();
      await page.waitForFunction((line) => document.querySelector('.wm-room-status-announcement')?.textContent === line, SYNC_STATUS.offline);
      await page.waitForFunction(() => paintedNotices.length === 4);
      await page.evaluate(async () => {
        await new Promise(requestAnimationFrame);
        paintedNotices.push([...document.querySelectorAll('[role="status"]')]
          .map((element) => element.textContent).filter(Boolean));
      });
      const result = await page.evaluate(() => {
        noticeObserver.disconnect();
        return { committed: [...new Set(committedNotices)], painted: [...new Set(paintedNotices.flat())],
          current: [...document.querySelectorAll('[role="status"]')].map((element) => element.textContent).filter(Boolean) };
      });
      assert.deepEqual(result, { committed: [SYNC_STATUS.offline], painted: [SYNC_STATUS.offline], current: [SYNC_STATUS.offline] });
    });
  } finally { await context.close(); }
});
