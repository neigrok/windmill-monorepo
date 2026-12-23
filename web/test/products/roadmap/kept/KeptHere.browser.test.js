// Kept on this browser in Chromium, over the browser engine on the page's own IndexedDB: each change that cannot land is
// told to the intake once, and each notice no rule lists is reported once, however often the engine republishes its
// notices, with storage refused (once a page load) and with storage kept (once on this browser, past two hundred
// notices); a kept change's Discard reports a failure once under the list's own name, and closes quietly on a notice the
// engine no longer holds; and a refused carry's kept notice (flow 56) is told once by a toast, its sub-roadmap added back
// under its step or, its roadmap gone, added as a roadmap of its own, and one of its parts discarded leaving the rest.
// `WM_KEPT_SHOTS` names a folder for the screens flow 56 draws, at 1440 and 390, Day and Night.

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { beacon } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import { BrowserSyncEngine } from '/src/platform/sync/engine.js';
import { registry } from '/src/products/roadmap/registry.js';
import { SyncReplicasContext } from '/src/platform/sync/react.js';
import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
import { StoreName } from '/src/platform/sync/store.js';
import { signIn } from '/test/platform/sync/signIn.js';
import { KeptHere } from '/src/products/roadmap/kept/KeptHere.jsx';
import { KeptList } from '/src/products/roadmap/kept/KeptList.jsx';
import { useOfferedAccountRows } from '/src/shell/ProductSessions.jsx';
import { ActionRunner, EngineReplica } from '/src/platform/domain-kit/runner.js';
import { FixedZone } from '/src/platform/domain-kit/time.js';
import { CreateRoadmap } from '/src/products/roadmap/domain/roadmaps.js';

const stamp = '1000:0:r_aaaaaaaaaaaa';
const reading = () => ({ wall: Date.now(), mono: Math.floor(performance.now()), boot: 'kept' });
const hello = { status: 200, body: { serverTime: Date.now(), epoch: 'ep-1', as: 'A', composition: registry.name, schema: registry.version, minSchema: registry.minVersion,
  holdsRecords: { roadmap: false }, holdings: {} } };
const transport = {
  request: async (endpoint) => {
    if (endpoint !== 'hello') throw new Error('offline');
    return { response: hello, timing: { send: reading(), recv: reading() } };
  },
  openLive() { throw new Error('offline'); },
};
window.events = [];
window.issues = [];
// The account's engine, bound and never started, so nothing but the page writes to it, held by the page's one replica.
const replicas = new SyncReplicas([new SyncSession({ product: 'roadmap', registry, storeName: new StoreName('roadmap'), base: '' })]);
window.engineReady = (async () => {
  const engine = await BrowserSyncEngine.open({ storeName: new StoreName('kept-test'), registry, transport, telemetry: { event() {}, failure() {} } });
  if (engine.device.activeReplica.meta.state !== 'bound') await signIn(engine, 'A');
  replicas.seat.engine = engine;
  replicas.seat.publish({ engine, ready: true, signedIn: true });
  window.engine = engine;
})();
const provided = (element) => React.createElement(SyncReplicasContext.Provider, { value: replicas }, element);
window.notice = (n, code = 'scope-dead') => ({ id: 'notice:g' + n + '/0', scope: 'tree/t_0000000000000001', code,
  content: { d: [{ t: 'node', id: 'n' + n, f: { label: ['Step ' + n, stamp], description: ['Words of step ' + n, stamp] } }] }, at: 1800000000000 });
window.keep = (notices) => window.engine.write(null, (device) => { device.activeReplica.notices.push(...notices); });
// A write that changes nothing roadmap's notices hold.
window.unrelated = (n) => window.engine.write(null, (device) => {
  device.activeReplica.deviceRows('roadmap')['landing:t_0000000000000009'] = { nodes: ['u' + n], edges: [], revived: [], names: [] };
});
window.mountHere = () => createRoot(document.getElementById('fixture')).render(provided(React.createElement(KeptHere)));
// The list over the engine, its Discard answered by \`dismiss\`.
window.mountList = (dismiss) => {
  const engine = window.engine;
  const notices = engine.observeNotices('roadmap').getSnapshot().notices;
  const door = { registry: engine.registry, observe: (scope) => engine.observe(scope), dismissNotice: dismiss };
  createRoot(document.getElementById('fixture')).render(React.createElement(KeptList, { engine: door, notices, onClose: () => { window.closed = true; } }));
};
// The carry-over's ledger of one old roadmap, holding a change to a roadmap deleted since and a subtask past its bound.
window.carry = () => window.engine.write(null, (device) => {
  device.activeReplica.deviceRows('roadmap')['carry:t_0000000000000002'] = { to: null, frontier: {}, items: {}, marks: null, kept: [
    { id: 'k1', reason: 'roadmapDeleted', subject: { t: 'node', id: 'a' }, values: { label: 'Read the wind well' }, named: '' },
    { id: 'k2', reason: 'pastBound', subject: { t: 'subtask', id: 's1' }, values: { step: 'a', label: 'Reef '.repeat(50), done: false }, named: 'Read the wind' },
  ] };
});
window.ledger = () => window.engine.readMetadata('self/roadmap').devices['carry:t_0000000000000002'].kept.map((each) => each.id);
// A roadmap the account holds, Learn to sail, with its steps' ids.
window.learnToSail = async () => {
  const runner = new ActionRunner(new EngineReplica(window.engine), window.engine.registry, new FixedZone(0));
  return (await runner.runAct(new CreateRoadmap('Learn to sail', { steps: [
    { key: 'wind', label: 'Read the wind' }, { key: 'dock', label: 'Leave the dock' }, { key: 'night', label: 'Night sailing' }], links: [] }))).result;
};
// A refused carry's notice, kept by the ledger of the roadmap it was placed as, \`to\`.
window.keepCarry = (notice, to) => window.engine.write(null, (device) => {
  device.activeReplica.deviceRows('roadmap')['carry:t_00000000000000aa'] = { to, created: true, frontier: {}, items: {}, marks: null, kept: [],
    refusal: { notice: notice.id, settles: false, unapplied: ['edits'] } };
  device.activeReplica.notices.push(notice);
});
// A second refused carry's notice, kept by its own ledger, holding a sub-roadmap's making whose arguments are null: the
// engine decodes it (a command's arguments are any JSON), and no read of its parts can place it.
window.keepBroken = () => window.engine.write(null, (device) => {
  device.activeReplica.deviceRows('roadmap')['carry:t_00000000000000ab'] = { to: null, created: true, frontier: {}, items: {}, marks: null, kept: [],
    refusal: { notice: 'notice:g8/0', settles: false } };
  device.activeReplica.notices.push({ id: 'notice:g8/0', scope: 'self/roadmap', code: 'id-taken', at: 0,
    content: { d: [{ t: 'tree', id: 't_00000000000000ab', born: '900:0:r_bbbbbbbbbbbb', life: ['alive', '900:0:r_bbbbbbbbbbbb'], f: {} }],
      dependents: [{ cmd: { name: 'roadmap.createSubtree', args: null }, scope: 'self/roadmap' }] } });
});
window.carryLedger = () => window.engine.readMetadata('self/roadmap').devices['carry:t_00000000000000aa'].refusal;
window.roadmaps = () => window.engine.observe('self/roadmap').getSnapshot().drawn.filter((record) => record.t === 'tree' && record.life?.[0] === 'alive')
  .map((record) => ({ id: record.id, parent: record.f?.parent?.[0] ?? null }));
// Kept here with the account menu's rows it offers, each a button that opens what it offers.
function Menu() {
  return useOfferedAccountRows().map((row) => React.createElement('button', { key: row.label, className: 'menu-row', onClick: row.onSelect }, row.label));
}
window.mountMenu = () => createRoot(document.getElementById('fixture')).render(
  provided(React.createElement(React.Fragment, null, React.createElement(Menu), React.createElement(KeptHere))));
window.entryReady = true;
`;
const sentry = 'export function captureError(kind, operation, stack, route, tags = {}) { window.issues.push({ operation, tags }); }';

// A refused carry's notice of the roadmap Learn to sail (the server refused its creation as taken), holding what was
// made signed out: the sub-roadmap Night sailing under the step `steps.night`, its five steps; a Coach chat about
// Coastal cruising, a roadmap the account does not hold, ending in a proposal; and three edits the carry could not
// apply: a step renamed, a step made and a note.
function sailingNotice(steps) {
  const at = (n) => `${5000 + n}:0:r_bbbbbbbbbbbb`;
  const made = (n) => ({ born: at(n), life: ['alive', at(n)] });
  const genesis = [['build', 'terracotta', 'Build', 'a0'], ['learn', 'olive', 'Learn', 'a1'], ['milestone', 'gold', 'Milestone', 'a2']]
    .map(([id, hue, label, ord]) => ({ t: 'kind', id, ...made(0), f: { hue: [hue, at(0)], label: [label, at(0)], description: ['', at(0)], ord: [ord, at(0)] } }));
  const night = [['Read the night sky', 'Find the pole star and hold a bearing.'], ['Lights and signals', 'Know what each light on another boat means.'],
    ['Steer by the compass', 'Hold a course with no shore in sight.'], ['Reef before dark', 'Shorten sail while you can still see.'],
    ['First night sail', 'Sail one hour after sunset with a friend.']];
  const said = [['person', 'Should I learn tides before night sailing?'], ['coach', 'Yes. Add “Read a tide table” before your first night sail.'],
    ['person', 'Where does it go?'], ['coach', 'Here is where it fits.']];
  const parent = [{ tree: 't_00000000000000aa', step: steps.night }, at(0)];
  return { id: 'notice:g1/0', scope: 'self/roadmap', code: 'id-taken', at: 0, content: {
    d: [{ t: 'tree', id: 't_00000000000000aa', born: '900:0:r_bbbbbbbbbbbb', life: ['alive', '900:0:r_bbbbbbbbbbbb'], f: {} }],
    dependents: [
      { cmd: { name: 'roadmap.createSubtree', args: { tree: 't_00000000000000aa', root: 't_00000000000000aa', step: steps.night, subtree: 't_00000000000000ee' } },
        scope: 'self/roadmap', predictions: [
          { scope: 'self/roadmap', d: [{ t: 'tree', id: 't_00000000000000ee', ...made(0), f: { parent } }] },
          { scope: 'tree/t_00000000000000ee', d: [{ t: 'meta', id: 'meta', f: { title: ['Night sailing', at(0)], root: ['t_00000000000000aa', at(0)], parent, depth: [1, at(0)],
            reach: ['private', at(0)] } }, ...genesis] },
          { scope: 'tree/t_00000000000000aa', d: [{ t: 'node', id: steps.night, f: { branch: ['t_00000000000000ee', at(0)] } }] }] },
      { scope: 'tree/t_00000000000000ee', d: night.map(([label, description], n) => ({ t: 'node', id: `night${n}`, ...made(n + 1),
        f: { label: [label, at(n + 1)], icon: ['', at(n + 1)], color: ['olive', at(n + 1)], description: [description, at(n + 1)], links: [[], at(n + 1)], ord: [`a${n}`, at(n + 1)] } })) },
      { scope: 'tree/t_00000000000000dd', d: [{ t: 'meta', id: 'meta', f: { title: ['Coastal cruising', at(10)] } }] },
      { scope: 'self/roadmap', d: [
        { t: 'coachThread', id: 'thread0000000001', ...made(10), f: { treeId: ['t_00000000000000dd', at(10)], stepId: [null, at(10)], title: ['Tides before dark?', at(10)] } },
        ...said.map(([role, text], n) => ({ t: 'coachMessage', id: `message00000000${n}`, ...made(11 + n),
          f: { threadId: ['thread0000000001', at(11 + n)], role: [role, at(11 + n)], text: [text, at(11 + n)], at: [11 + n, at(11 + n)] } })),
        { t: 'coachProposal', id: 'proposal00000001', ...made(15), f: { treeId: ['t_00000000000000dd', at(15)], threadId: ['thread0000000001', at(15)],
          messageId: ['message000000003', at(15)], changes: [[{ op: 'addStep' }], at(15)], base: [[], at(15)], state: ['pending', at(15)] } }] },
      { scope: 'tree/t_00000000000000aa', d: [
        { t: 'node', id: steps.wind, f: { label: ['Read the gusts', at(20)] } },
        { t: 'node', id: 'reefstep00000001', ...made(21), f: { label: ['Reef the sail', at(21)], icon: ['', at(21)], color: ['olive', at(21)],
          description: ['Shorten sail before the wind builds.', at(21)], links: [[], at(21)], ord: ['a3', at(21)] } }] },
      { scope: 'self/overlay/t_00000000000000aa', d: [{ t: 'stepNote', id: steps.dock, f: {}, x: { text: { text: 'Check the forecast the night before.', base: { text: '' } } } }] },
    ] } };
}

let server, browser, origin, ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-kept-test`, logLevel: 'error',
      plugins: [catalogImports(), { name: 'kept-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/kept-entry.js') return '\0kept-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0kept-beacon';
          if (id.endsWith('/telemetry/sentry.js')) return '\0kept-sentry';
        },
        load(id) {
          if (id === '\0kept-entry') return entry;
          if (id === '\0kept-beacon') return beacon;
          if (id === '\0kept-sentry') return sentry;
        },
        configureServer(vite) {
          vite.middlewares.use('/kept-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="fixture"></div><script type="module" src="/kept-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
      server: { host: '127.0.0.1', port: 0 } });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
  })();
  return ready;
}
after(async () => { await browser?.close(); await server?.close(); });

// One browser context, its own IndexedDB and storage; `refused` makes every reach for localStorage throw.
async function withContext({ refused = false, width = 1280, height = 800, dark = false }, run) {
  await start();
  const context = await browser.newContext({ viewport: { width, height }, reducedMotion: 'reduce', colorScheme: dark ? 'dark' : 'light' });
  if (refused) await context.addInitScript(() => Object.defineProperty(window, 'localStorage', { configurable: true, get() { throw new DOMException('denied', 'SecurityError'); } }));
  const page = await context.newPage();
  const failures = [];
  page.on('pageerror', (error) => failures.push(error.message));
  try {
    await run(page);
    assert.deepEqual(failures, [], 'the page threw nothing');
  } finally {
    await context.close();
  }
}

async function open(page) {
  await page.goto(`${origin}/kept-test`);
  await page.waitForFunction(() => window.entryReady, null, { timeout: 30_000 });
  await page.evaluate(() => window.engineReady);
}

// What the page told: each change that cannot land told to the intake, and each failure reported, by its tags.
const said = (page) => page.evaluate(() => ({
  told: window.events.filter((event) => event.name === 'roadmap_write_cannot_land').length,
  reported: window.issues.map(({ operation, tags }) => [operation, tags.code ?? null]),
}));

// Unrelated engine writes, each published to the page, then two frames for React to commit what they changed.
async function unrelatedWrites(page, count) {
  await page.evaluate(async (count) => {
    for (let n = 0; n < count; n++) await window.unrelated(n);
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  }, count);
  await page.waitForTimeout(300);
}

test('with storage refused, each change that cannot land is told once a page load, however often the engine writes, and a new one once', async () => {
  await withContext({ refused: true }, async (page) => {
    await open(page);
    await page.evaluate(() => window.keep([1, 2, 3].map((n) => window.notice(n)).concat([window.notice(4, 'invalid'), window.notice(5, 'Odd code!')])));
    await page.evaluate(() => window.mountHere());
    await page.waitForFunction(() => window.events.length === 3, null, { timeout: 10_000 });
    await unrelatedWrites(page, 10);
    assert.deepEqual(await said(page), { told: 3, reported: [['roadmap-kept-unexpected', 'invalid'], ['roadmap-kept-unexpected', 'other']] },
      'unrelated writes tell nothing again, and a code no refusal spells is reported as other');
    await page.evaluate(() => window.keep([window.notice(6)]));
    await page.waitForFunction(() => window.events.length === 4, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    assert.deepEqual((await said(page)).told, 4, 'a new change is told once');

    await open(page);
    await page.evaluate(() => window.mountHere());
    await page.waitForFunction(() => window.events.length === 4, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    assert.deepEqual(await said(page), { told: 4, reported: [['roadmap-kept-unexpected', 'invalid'], ['roadmap-kept-unexpected', 'other']] },
      'a browser that keeps nothing tells each change again once on the next page load, and no more');
  });
});

test('with storage kept, more than two hundred changes are each told once on this browser: unrelated writes and reloads tell none', async () => {
  await withContext({}, async (page) => {
    await open(page);
    await page.evaluate(() => window.keep(Array.from({ length: 250 }, (_, n) => window.notice(n + 1)).concat([window.notice(900, 'invalid')])));
    await page.evaluate(() => window.mountHere());
    await page.waitForFunction(() => window.events.length === 250, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    assert.deepEqual({ said: await said(page), stored: await page.evaluate(() => JSON.parse(localStorage.getItem('windmill:roadmap:kept-told')).length) },
      { said: { told: 250, reported: [['roadmap-kept-unexpected', 'invalid']] }, stored: 251 }, 'each notice is told once and its id kept, past two hundred');

    await open(page);
    await page.evaluate(() => window.mountHere());
    await unrelatedWrites(page, 5);
    assert.deepEqual(await said(page), { told: 0, reported: [] }, 'a reload tells nothing again');
    await page.evaluate(() => window.keep([window.notice(251)]));
    await page.waitForFunction(() => window.events.length === 1, null, { timeout: 10_000 });

    await open(page);
    await page.evaluate(() => window.mountHere());
    await unrelatedWrites(page, 5);
    assert.deepEqual({ said: await said(page), stored: await page.evaluate(() => JSON.parse(localStorage.getItem('windmill:roadmap:kept-told')).length) },
      { said: { told: 0, reported: [] }, stored: 252 }, 'the new change, told on the page before, is not told again');
  });
});

for (const [answer, reported, discarded] of [['not held', [], []], ['throws', [['roadmap-kept-discard', null]], []]]) {
  test(`a kept change's Discard the engine answers ${answer === 'not held' ? 'with a notice it no longer holds closes the change quietly' : 'by throwing reports once, under the list\'s own name, and keeps the change'}`, async () => {
    await withContext({ width: 390 }, async (page) => {
      await open(page);
      await page.evaluate(() => window.keep([window.notice(1)]));
      await page.evaluate((answer) => window.mountList(answer === 'not held' ? async () => false : async () => { throw new Error('the store did not commit'); }), answer);
      await page.locator('.st-kept-row').click();
      await page.getByRole('button', { name: 'Discard', exact: true }).click();
      await page.getByRole('alertdialog').getByRole('button', { name: 'Discard', exact: true }).click();
      if (answer === 'not held') await page.locator('.st-kept-count').waitFor({ timeout: 10_000 });
      else await page.locator('.st-kept-band .st-kept-discard').waitFor({ timeout: 10_000 });
      assert.deepEqual({
        reported: (await said(page)).reported,
        discarded: await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_kept' && event.props.step === 'discard')),
      }, { reported, discarded });
    });
  });
}

test('a record the carry-over set aside is listed, and its Discard drops it from the ledger and closes the list it emptied', async () => {
  await withContext({ width: 390 }, async (page) => {
    await open(page);
    await page.evaluate(() => window.carry());
    await page.evaluate(() => window.mountMenu());
    await page.locator('.menu-row').click();
    assert.equal(await page.locator('.st-kept-row').count(), 1, 'only the change the boards give words to');
    await page.locator('.st-kept-row').click();
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Discard', exact: true }).click();
    await page.locator('.menu-row').waitFor({ state: 'detached', timeout: 10_000 });
    await page.locator('.st-kept-page').waitFor({ state: 'detached', timeout: 10_000 });
    assert.deepEqual({
      ledger: await page.evaluate(() => window.ledger()),
      discarded: await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_kept').map((event) => event.props)),
    }, { ledger: ['k2'], discarded: [{ step: 'open', count: '1' }, { step: 'discard', reason: 'roadmapDeleted' }] });
  });
});

// Kept on this browser over a refused carry's notice: the roadmap Learn to sail, its notice kept, the list mounted with
// the account menu's rows. `gone` keeps the notice about a roadmap the account no longer holds.
async function keptCarry(page, { gone = false, notes = false } = {}) {
  await open(page);
  const { tree, steps } = await page.evaluate(() => window.learnToSail());
  await page.evaluate(([notice, to]) => window.keepCarry(notice, to), [sailingNotice(steps), gone ? 't_00000000000000cc' : tree]);
  if (notes) await page.evaluate(() => window.keep([{ id: 'notice:g9/0', scope: 'tree/t_0000000000000005', code: 'forbidden', at: 1800000000000,
    content: { d: [{ t: 'node', id: 'sn', f: { label: ['Sailing notes', '1000:0:r_aaaaaaaaaaaa'] } }] } }]));
  await page.evaluate(() => window.mountMenu());
  await page.locator('.menu-row').waitFor({ timeout: 10_000 });
  return { tree, steps };
}

const kept = (page) => page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_kept').map((event) => event.props));

test('a sign-in that left work on this browser is told once by a toast whose View opens the list at it, and a reload tells it no more', async () => {
  await withContext({}, async (page) => {
    await keptCarry(page);
    const toast = page.getByRole('status').filter({ hasText: 'Some work stayed on this browser' });
    await toast.waitFor({ timeout: 10_000 });
    await toast.getByRole('button', { name: 'View', exact: true }).click();
    const list = page.getByRole('dialog', { name: 'Kept on this browser', exact: true });
    await list.waitFor({ timeout: 10_000 });
    assert.deepEqual({
      rows: await list.locator('.st-kept-row').evaluateAll((rows) => rows.map((row) => [row.querySelector('.st-kept-row-title').textContent, row.querySelector('.st-kept-row-summary').textContent])),
      count: await list.locator('.st-kept-count').textContent(),
      selected: await list.locator('.st-kept-row[aria-current="true"] .st-kept-row-title').textContent(),
      menu: await page.locator('.menu-row').textContent(),
      events: await kept(page),
    }, {
      rows: [['Night sailing', 'Sub-roadmap · 5 steps'], ['Tides before dark?', 'Coach chat · 4 messages'], ['Learn to sail', '3 edits couldn’t apply']],
      count: '3 kept', selected: 'Night sailing', menu: 'Kept on this browser',
      events: [{ step: 'told' }, { step: 'view' }, { step: 'open', count: '2-5' }],
    });

    await page.reload();
    await page.waitForFunction(() => window.entryReady, null, { timeout: 30_000 });
    await page.evaluate(() => window.engineReady);
    await page.evaluate(() => window.mountMenu());
    await page.locator('.menu-row').waitFor({ timeout: 10_000 });
    await unrelatedWrites(page, 3);
    assert.deepEqual({ toasts: await page.locator('.st-kept-toast').count(), events: await kept(page) }, { toasts: 0, events: [] }, 'told once on this browser');
  });
});

test('a kept sub-roadmap is added back under its step in one act: the toast says where and opens it, the row leaves, and the rest stay kept', async () => {
  await withContext({ width: 1440 }, async (page) => {
    const { tree, steps } = await keptCarry(page);
    await page.locator('.menu-row').click();
    const list = page.getByRole('dialog', { name: 'Kept on this browser', exact: true });
    assert.deepEqual({
      detail: await list.locator('.st-kept-detail').textContent(),
      words: await list.locator('.st-kept-word-name').allTextContents(),
    }, { detail: 'Made under Learn to sail while signed out.',
      words: ['Read the night sky', 'Lights and signals', 'Steer by the compass', 'Reef before dark', 'First night sail'] });
    await list.getByRole('button', { name: 'Add back', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Night sailing added to Learn to sail' }).waitFor({ timeout: 10_000 });
    await list.locator('.st-kept-row').nth(1).waitFor({ state: 'attached', timeout: 10_000 });
    await page.waitForFunction(() => document.querySelectorAll('.st-kept-row').length === 2, null, { timeout: 10_000 });
    const placed = (await page.evaluate(() => window.roadmaps())).filter((roadmap) => roadmap.id !== tree);
    assert.deepEqual({
      placed: placed.map((roadmap) => roadmap.parent),
      count: await list.locator('.st-kept-count').textContent(),
      selected: await list.locator('.st-kept-row[aria-current="true"] .st-kept-row-title').textContent(),
      cleared: await page.evaluate(() => window.carryLedger().cleared),
      events: (await kept(page)).filter((event) => event.step !== 'told'),
    }, {
      placed: [{ tree, step: steps.night }], count: '2 kept', selected: 'Tides before dark?',
      cleared: { t_00000000000000ee: placed[0].id },
      events: [{ step: 'open', count: '2-5' }, { step: 'addBack', reason: 'subtree', outcome: 'placed' }],
    });
    await page.getByRole('status').filter({ hasText: 'Night sailing added to Learn to sail' }).getByRole('button', { name: 'Open', exact: true }).click();
    await page.waitForFunction((id) => window.location.hash === `#/app/${id}`, placed[0].id, { timeout: 10_000 });
    assert.deepEqual({ toasts: await page.locator('.st-kept-toast').count(), lists: await page.locator('.st-kept').count(), opened: (await kept(page)).at(-1) },
      { toasts: 0, lists: 0, opened: { step: 'open-placed' } }, 'Open closes the list and takes the person to the sub-roadmap it placed');
  });
});

test('a kept sub-roadmap whose roadmap is gone says so, and is added as a roadmap of its own', async () => {
  await withContext({ width: 1440 }, async (page) => {
    const { tree } = await keptCarry(page, { gone: true });
    await page.locator('.menu-row').click();
    const list = page.getByRole('dialog', { name: 'Kept on this browser', exact: true });
    assert.equal(await list.locator('.st-kept-detail').textContent(), 'Its roadmap is no longer in your account.');
    await list.getByRole('button', { name: 'Add as roadmap', exact: true }).click();
    await page.getByRole('status').filter({ hasText: 'Night sailing added as a roadmap' }).waitFor({ timeout: 10_000 });
    const placed = (await page.evaluate(() => window.roadmaps())).filter((roadmap) => roadmap.id !== tree);
    assert.deepEqual({ placed: placed.map((roadmap) => roadmap.parent), events: (await kept(page)).filter((event) => event.step === 'addAsRoadmap') },
      { placed: [null], events: [{ step: 'addAsRoadmap', reason: 'subtree', outcome: 'placed' }] });
  });
});

test('on a phone, Discard of one kept part asks in a sheet, takes that part alone from this browser and leaves the rest', async () => {
  await withContext({ width: 390 }, async (page) => {
    await keptCarry(page);
    await page.locator('.menu-row').click();
    await page.locator('.st-kept-row').filter({ hasText: 'Tides before dark?' }).click();
    assert.deepEqual({
      title: await page.locator('.st-kept-page h2').textContent(),
      detail: await page.locator('.st-kept-detail').textContent(),
      words: await page.locator('.st-kept-word').evaluateAll((words) => words.map((word) => word.innerText)),
      acts: await page.locator('.st-kept-band button').allTextContents(),
    }, {
      title: 'Tides before dark?', detail: 'About Coastal cruising, which isn’t in your account.',
      words: ['You\nShould I learn tides before night sailing?', 'Coach\nYes. Add “Read a tide table” before your first night sail.', 'You\nWhere does it go?',
        'Coach\nHere is where it fits.', 'Coach\nProposal, not applied: 1 change'],
      acts: ['Discard', 'Copy'],
    });
    await page.locator('.st-kept-band').getByRole('button', { name: 'Discard', exact: true }).click();
    const sheet = page.getByRole('alertdialog', { name: 'Discard this Coach chat?', exact: true });
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Keep', 'Keep takes focus');
    await sheet.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.locator('.st-kept-count').waitFor({ timeout: 10_000 });
    await page.waitForFunction(() => document.querySelectorAll('.st-kept-row').length === 2, null, { timeout: 10_000 });
    assert.deepEqual({
      rows: await page.locator('.st-kept-row-title').allTextContents(),
      ledger: await page.evaluate(() => window.carryLedger()),
      notices: await page.evaluate(() => window.engine.device.activeReplica.notices.filter((notice) => notice.dismissed !== true).map((notice) => notice.id)),
      events: (await kept(page)).filter((event) => event.step === 'discard'),
    }, {
      rows: ['Night sailing', 'Learn to sail'],
      ledger: { notice: 'notice:g1/0', settles: false, cleared: { thread0000000001: null }, unapplied: ['edits'] },
      notices: ['notice:g1/0'],
      events: [{ step: 'discard', reason: 'coachOther' }],
    });
  });
});

test('once the last part of a kept notice is discarded, the engine lets the notice go, the list closes and the account menu offers nothing', async () => {
  await withContext({ width: 1440 }, async (page) => {
    await keptCarry(page);
    await page.locator('.menu-row').click();
    for (const left of [2, 1, 0]) {
      await page.locator('.st-kept-actions').getByRole('button', { name: 'Discard', exact: true }).click();
      await page.getByRole('alertdialog').getByRole('button', { name: 'Discard', exact: true }).click();
      await page.waitForFunction((left) => document.querySelectorAll('.st-kept-row').length === left, left, { timeout: 10_000 });
    }
    await page.locator('.st-kept').waitFor({ state: 'detached', timeout: 10_000 });
    await page.locator('.menu-row').waitFor({ state: 'detached', timeout: 10_000 });
    assert.deepEqual({
      ledger: await page.evaluate(() => window.carryLedger()),
      notices: await page.evaluate(() => window.engine.device.activeReplica.notices.filter((notice) => notice.dismissed !== true).map((notice) => notice.id)),
      discarded: (await kept(page)).filter((event) => event.step === 'discard').map((event) => event.reason),
    }, {
      ledger: { notice: 'notice:g1/0', settles: true, cleared: { t_00000000000000ee: null, thread0000000001: null, edits: null }, unapplied: ['edits'] },
      notices: [], discarded: ['subtree', 'coachOther', 'notApplied'],
    });
  });
});

test('a kept notice whose read throws is reported once and lists nothing, while every other notice still lists and flow 49 still tells', async () => {
  await withContext({ width: 1440 }, async (page) => {
    await keptCarry(page, { notes: true });
    await page.evaluate(() => window.keepBroken());
    await page.waitForFunction(() => window.issues.length === 1, null, { timeout: 10_000 });
    await unrelatedWrites(page, 5);
    await page.locator('.menu-row').click();
    assert.deepEqual({
      rows: await page.locator('.st-kept-row-title').allTextContents(),
      count: await page.locator('.st-kept-count').textContent(),
      told: (await said(page)).told,
      reported: await page.evaluate(() => window.issues.map(({ operation }) => operation)),
    }, { rows: ['Night sailing', 'Tides before dark?', 'Learn to sail', 'Sailing notes'], count: '4 kept', told: 1, reported: ['roadmap-kept-read'] });
  });
});

test('a Discard question whose item leaves the list meanwhile goes with it, and is never asked of the item that takes its place', async () => {
  await withContext({ width: 1440 }, async (page) => {
    await keptCarry(page, { notes: true });
    await page.locator('.menu-row').click();
    await page.locator('.st-kept-actions').getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('alertdialog', { name: 'Discard Night sailing?', exact: true }).waitFor();
    await page.evaluate(() => window.engine.write(null, (device) => {
      const row = device.activeReplica.deviceRows('roadmap')['carry:t_00000000000000aa'];
      row.refusal = { ...row.refusal, cleared: { t_00000000000000ee: null } };
    }));
    await page.waitForFunction(() => document.querySelectorAll('.st-kept-row').length === 3, null, { timeout: 10_000 });
    assert.deepEqual({
      selected: await page.locator('.st-kept-row[aria-current="true"] .st-kept-row-title').textContent(),
      asking: await page.getByRole('alertdialog').count(),
    }, { selected: 'Tides before dark?', asking: 0 });
  });
});

// The screens flow 56 draws, for comparing with its boards: each at 1440 and 390, in Day and Night.
test('the screens of flow 56, Day and Night, at 1440 and 390', { skip: !process.env.WM_KEPT_SHOTS }, async () => {
  const folder = process.env.WM_KEPT_SHOTS;
  for (const dark of [false, true]) {
    const theme = dark ? 'night' : 'day';
    await withContext({ width: 1440, height: 960, dark }, async (page) => {
      const shot = (name) => page.screenshot({ path: `${folder}/${name}-1440-${theme}.png`, animations: 'disabled' });
      await keptCarry(page, { notes: true });
      await page.locator('.st-kept-toast').waitFor({ timeout: 10_000 });
      await shot('56.05-told');
      await page.locator('.menu-row').click();
      await page.locator('.st-kept-dialog').waitFor();
      await shot('56.01-subroadmap');
      await page.locator('.st-kept-row').nth(1).click();
      await shot('56.02-chat');
      await page.locator('.st-kept-row').nth(2).click();
      await shot('56.03-edits');
      await page.locator('.st-kept-row').nth(0).click();
      await page.locator('.st-kept-actions').getByRole('button', { name: 'Discard', exact: true }).click();
      await shot('56.04-discard');
      await page.getByRole('alertdialog').getByRole('button', { name: 'Keep', exact: true }).click();
      await page.getByRole('button', { name: 'Add back', exact: true }).click();
      await page.locator('.st-kept-toast').waitFor({ timeout: 10_000 });
      await page.waitForFunction(() => document.querySelectorAll('.st-kept-row').length === 3, null, { timeout: 10_000 });
      await shot('56.14-added-back');
    });
    await withContext({ width: 1440, height: 960, dark }, async (page) => {
      await keptCarry(page, { gone: true, notes: true });
      await page.locator('.menu-row').click();
      await page.locator('.st-kept-dialog').waitFor();
      await page.screenshot({ path: `${folder}/56.16-gone-1440-${theme}.png`, animations: 'disabled' });
      await page.getByRole('button', { name: 'Add as roadmap', exact: true }).click();
      await page.locator('.st-kept-toast').waitFor({ timeout: 10_000 });
      await page.screenshot({ path: `${folder}/56.19-added-as-roadmap-1440-${theme}.png`, animations: 'disabled' });
    });
    for (const width of [1440, 390]) {
      await withContext({ width, height: width === 390 ? 844 : 960, dark }, async (page) => {
        await open(page);
        await page.evaluate(() => window.mountList(async () => false));
        await page.locator('.st-kept-empty').waitFor();
        await page.screenshot({ path: `${folder}/${width === 390 ? '56.13' : '56.06'}-nothing-${width}-${theme}.png`, animations: 'disabled' });
      });
    }
    await withContext({ width: 390, height: 844, dark }, async (page) => {
      const shot = (name) => page.screenshot({ path: `${folder}/${name}-390-${theme}.png`, animations: 'disabled' });
      await keptCarry(page, { notes: true });
      await page.locator('.st-kept-toast').waitFor({ timeout: 10_000 });
      await shot('56.12-told');
      await page.locator('.menu-row').click();
      await page.locator('.st-kept-page').waitFor();
      await shot('56.07-list');
      for (const [row, name] of [[0, '56.08-subroadmap'], [1, '56.09-chat'], [2, '56.10-edits']]) {
        await page.locator('.st-kept-row').nth(row).click();
        await page.locator('.st-kept-band').waitFor();
        await shot(name);
        await page.locator('.st-kept-back').click();
      }
      await page.locator('.st-kept-row').nth(0).click();
      await page.locator('.st-kept-band').getByRole('button', { name: 'Discard', exact: true }).click();
      await shot('56.11-discard');
      await page.getByRole('alertdialog').getByRole('button', { name: 'Keep', exact: true }).click();
      await page.getByRole('button', { name: 'Add back', exact: true }).click();
      await page.locator('.st-kept-toast').waitFor({ timeout: 10_000 });
      await page.locator('.st-kept-count').waitFor();
      await shot('56.15-added-back');
    });
    await withContext({ width: 390, height: 844, dark }, async (page) => {
      await keptCarry(page, { gone: true });
      await page.locator('.menu-row').click();
      await page.locator('.st-kept-row').nth(0).click();
      await page.locator('.st-kept-band').waitFor();
      await page.screenshot({ path: `${folder}/56.17-gone-390-${theme}.png`, animations: 'disabled' });
    });
  }
});
