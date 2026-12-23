import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';
import { catalogImports } from '../../../scripts/catalogs.js';

let server, browser, origin;
const root = fileURLToPath(new URL('../../../', import.meta.url));
const fixture = `
  import React from 'react';
  import { createRoot } from 'react-dom/client';
  import { BrowserSyncEngine } from '/src/platform/sync/engine.js';
  import { registry } from '/src/products/journal/registry.js';
  import { SyncReplicas, SyncSession } from '/src/platform/sync/session.js';
  import { SyncReplicasContext } from '/src/platform/sync/react.js';
  import { StoreName } from '/src/platform/sync/store.js';
  import { usePages } from '/src/products/journal/usePages.js';
  import { localDay } from '/src/products/journal/localDay.js';
  import { signIn } from '/test/platform/sync/signIn.js';
  window.signIn = signIn;
  let root, replicas;
  // The page's rooms, under the replicas, the journal's alone, the open store is held by.
  function draw(element) {
    root.render(React.createElement(SyncReplicasContext.Provider, { value: replicas }, element));
  }
  // Offline but for a sign-in's hello, which answers as the account the test names (window.helloAs), holding nothing.
  function hello(endpoint) {
    if (endpoint !== 'hello' || !window.helloAs) throw new Error('offline');
    const at = Date.now();
    return { response: { status: 200, body: { serverTime: at, epoch: 'ep-1', as: window.helloAs, schema: registry.version,
      minSchema: registry.minVersion, holdsRecords: { journal: false } } },
    timing: { send: { wall: at, mono: at, boot: 'test' }, recv: { wall: at, mono: at, boot: 'test' } } };
  }
  export async function open(name, { carry = false, legacy = null, unread = false } = {}) {
    const storeName = new StoreName(name);
    replicas = new SyncReplicas([new SyncSession({ product: 'journal', registry, storeName, base: '' })]);
    window.replicas = replicas;
    const options = { registry,
      transport: { request: hello, openLive() { throw new Error('offline'); } },
      telemetry: { failure() {}, event() {} } };
    if (carry) {
      if (legacy) localStorage.setItem('wm.journal.v2.pages.anon', JSON.stringify(legacy));
      window.engine = await replicas.seat.open({ ...options, prepare: async (opened) => {
        opened.setOnline(false);
        const { CarryOver } = await import('/src/products/journal/carry.js');
        await new CarryOver(opened).start();
      } });
    } else {
      window.engine = await BrowserSyncEngine.open({ ...options, storeName });
      engine.setOnline(false);
      await engine.start();
      await engine.write(null, (device) => {
        const replica = device.activeReplica;
        replica.meta.state = 'bound'; replica.meta.account = 'A'; replica.meta.serverEpoch = 'ep-1';
        if (unread) return;
        replica.cursorOf('self/journal').booted = true;
        if (!replica.confirmedRow('self/journal', 'page', localDay())) replica.putConfirmed('self/journal', {
          t: 'page', id: localDay(), seq: 1, rc: 1, ru: 1,
          f: { mood: [0, '1:0:srv'], energy: [null, '1:0:srv'], source: ['typed', '1:0:srv'],
            documentStamp: [{ ms: 1, counter: 0, actor: 'srv' }, '1:0:srv'] },
          x: { body: { text: 'account text', rev: 1, base: null } },
        });
      }, ['self/journal']);
      replicas.seat.engine = engine;
      replicas.seat.publish({ engine, ready: true, signedIn: true, online: false });
    }
    const transact = engine.store.transact.bind(engine.store);
    engine.store.transact = (body, options) => transact((device) => {
      const result = body(device);
      if (window.abortJournalSave && result?.value?.writing) {
        window.abortJournalSave = false;
        throw new DOMException('journal test abort after decision', 'AbortError');
      }
      return result;
    }, options);
    function Editor() {
      const page = usePages();
      return React.createElement('main', { 'data-save-tick': page.saveTick, 'data-save-state': page.saveState, 'data-day': page.today },
        React.createElement('textarea', { 'aria-label': 'Body', value: page.body, onChange: (event) => page.setBody(event.target.value) }),
        React.createElement('button', { onClick: () => page.setMood(4) }, 'Mood'),
        React.createElement('button', { onClick: () => page.setEnergy(7) }, 'Energy'),
        React.createElement('output', { 'aria-label': 'Scores' }, JSON.stringify([page.mood, page.energy])),
        React.createElement('output', { 'aria-label': 'History' }, JSON.stringify(page.history)));
    }
    root = createRoot(document.getElementById('editor'));
    draw(React.createElement(Editor));
  }
  export function unmountEditor() { root.unmount(); }
  // The Settings row, mounted afresh each time, as opening Settings mounts it.
  let shown = 0;
  export async function showUnclaimed(account) {
    const { UnclaimedPagesRow } = await import('/src/products/journal/settings/UnclaimedPagesRow.jsx');
    draw(React.createElement(UnclaimedPagesRow, { account, key: ++shown }));
  }
  export async function showCanvas() {
    const { Canvas } = await import('/src/products/journal/Canvas.jsx');
    draw(React.createElement(Canvas));
  }
  export async function showEchoCanvas() {
    const { Canvas } = await import('/src/products/journal/Canvas.jsx');
    const { useEchoes } = await import('/src/products/journal/echoes/useEchoes.js');
    function Journal() {
      const [flyTo, onFly] = React.useState(null);
      const echoes = useEchoes({ today: localDay(), account: 'A', onFly });
      window.echoes = echoes;
      return React.createElement(Canvas, { echoes, flyTo });
    }
    draw(React.createElement(Journal));
  }
`;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-journal-test`, plugins: [catalogImports(), {
    name: 'journal-hook-test',
    resolveId(id) { if (id === '/journal-hook-fixture.js') return '\0journal-hook-fixture'; },
    load(id) { if (id === '\0journal-hook-fixture') return fixture; },
    configureServer(server) {
      server.middlewares.use('/journal-hook-test', (_request, response) => {
        response.setHeader('Content-Type', 'text/html');
        response.end('<!doctype html><title>Journal hook test</title><div id="editor"></div>');
      });
    },
  }], optimizeDeps: { include: ['react', 'react-dom/client'] },
  server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../', import.meta.url))] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => { await ready; await browser?.close(); await server?.close(); });

async function open(context, name, now = null, options = {}) {
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  if (now) await page.clock.setFixedTime(new Date(now));
  await page.goto(`${origin}/journal-hook-test`);
  await page.evaluate(async ([name, options]) => { await (await import('/journal-hook-fixture.js')).open(name, options); }, [name, options]);
  await page.getByRole('textbox', { name: 'Body' }).waitFor();
  return page;
}
async function reopen(page, name, options = {}) {
  await page.reload();
  await page.evaluate(async ([name, options]) => { await (await import('/journal-hook-fixture.js')).open(name, options); }, [name, options]);
  await page.getByRole('textbox', { name: 'Body' }).waitFor();
}
async function body(page, expected) {
  await page.waitForFunction((expected) => document.querySelector('textarea').value === expected, expected);
}

// `account` seated in this browser's replica, and its page of `day`, today unless told, landed with it.
function seat(page, { account, text, day = null }) {
  return page.evaluate(async ({ account, text, day }) => {
    const { localDay } = await import('/src/products/journal/localDay.js');
    await engine.write(null, ({ activeReplica: replica }) => {
      Object.assign(replica.meta, { state: 'bound', account, serverEpoch: 'ep-1' });
      replica.cursorOf('self/journal').booted = true;
      replica.putConfirmed('self/journal', { t: 'page', id: day ?? localDay(), seq: 1, rc: 1, ru: 1,
        f: { mood: [null, '1:0:srv'], energy: [null, '1:0:srv'], source: ['typed', '1:0:srv'],
          documentStamp: [{ ms: 1, counter: 0, actor: 'srv' }, '1:0:srv'] },
        x: { body: { text, rev: 1, base: null } } });
    }, ['self/journal']);
  }, { account, text, day });
}

test('Chromium: an equivalent source edit keeps its echo and Read highlights the current source', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC', viewport: { width: 900, height: 700 } });
  try {
    const page = await open(context, 'journal-echo-nfc', '2026-10-01T12:00:00Z');
    const quote = 'I remembered the cafe\u0301 by the river.';
    const original = `e\u0301 before. ${quote} after.`;
    const sourceDay = '2026-05-29';
    const opened = [];
    await page.route('**/journal/v1/echoes**', async (route) => {
      if (route.request().method() === 'POST') {
        opened.push(new URL(route.request().url()).pathname);
        return route.fulfill({ status: 204 });
      }
      return route.fulfill({ status: 200, json: { floorWaived: true, pages: [{ day: '2026-10-01',
        matches: [{ day: sourceDay, text: quote, isSelf: true }] }] } });
    });
    const writeSource = (text, seq) => page.evaluate(async ({ sourceDay, text, seq }) => {
      await engine.write(null, (device) => device.activeReplica.putConfirmed('self/journal', {
        t: 'page', id: sourceDay, seq, rc: 1, ru: seq,
        f: { mood: [null, seq + ':0:srv'], energy: [null, seq + ':0:srv'], source: ['typed', seq + ':0:srv'],
          documentStamp: [{ ms: seq, counter: 0, actor: 'srv' }, seq + ':0:srv'] },
        x: { body: { text, rev: seq, base: null } },
      }), ['self/journal']);
    }, { sourceDay, text, seq });
    await writeSource(original, 2);
    await page.evaluate(async () => { await (await import('/journal-hook-fixture.js')).showEchoCanvas(); });
    await page.getByRole('button', { name: '1 passage you wrote before', exact: true }).click();
    await page.locator('.je-ink-open').waitFor();
    await writeSource(original.normalize('NFC'), 3);
    await page.waitForFunction(({ sourceDay, original }) => document.querySelector(`[data-date="${sourceDay}"] .journal-prose`).textContent === original,
      { sourceDay, original: original.normalize('NFC') });
    assert.equal(await page.locator('.je-ink-passage').textContent(), quote);
    await page.locator('.je-ink-open').click();
    await page.locator(`[data-date="${sourceDay}"] .journal-highlight`).waitFor();
    assert.equal(await page.locator('.journal-highlight').textContent(), quote.normalize('NFC'));
    assert.equal(new URL(page.url()).hash, `#/journal/${sourceDay}`);
    assert.deepEqual(await page.evaluate(() => window.echoes.hops), ['2026-10-01', sourceDay]);

    await page.evaluate(() => window.echoes.backToTonight());
    await page.getByRole('button', { name: '1 passage you wrote before', exact: true }).click();
    await writeSource('The quoted words are gone.', 4);
    await page.locator('.je-ink-open').click();
    await page.waitForFunction(() => !document.querySelector('.je-ink-open'));
    assert.equal(new URL(page.url()).hash, '#/journal');
    assert.deepEqual(await page.evaluate(() => window.echoes.hops), []);
    assert.deepEqual(opened, ['/journal/v1/echoes/2026-10-01/2026-05-29/opened']);
  } finally { await context.close(); }
});

test('Chromium: settled journal saves use remote body updates for later mood and energy edits in two tabs', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const first = await open(context, 'journal-two-tabs');
    const second = await open(context, 'journal-two-tabs');
    await first.getByRole('textbox', { name: 'Body' }).fill('tab one original');
    await first.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    await body(second, 'tab one original');
    await second.getByRole('textbox', { name: 'Body' }).fill('tab two newer prose');
    await body(first, 'tab two newer prose');
    await first.getByRole('button', { name: 'Mood', exact: true }).click();
    await first.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 2);
    await body(second, 'tab two newer prose');
    assert.equal(await first.getByRole('textbox', { name: 'Body' }).inputValue(), 'tab two newer prose');
    await second.getByRole('textbox', { name: 'Body' }).fill('tab two newest prose');
    await body(first, 'tab two newest prose');
    await first.getByRole('button', { name: 'Energy', exact: true }).click();
    await first.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 3);
    await body(second, 'tab two newest prose');
    await second.waitForFunction(() => document.querySelector('output').textContent === '[4,7]');
    assert.deepEqual(await first.evaluate(() => {
      const args = engine.device.activeReplica.entries('self/journal').at(-1).intent.cmd.args;
      return { body: args.body, mood: args.mood, energy: args.energy };
    }), { body: 'tab two newest prose', mood: 4, energy: 7 });
  } finally { await context.close(); }
});

test('Chromium: an oversized draft survives offline reload and a correction replaces it', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-oversized-draft');
    const draft = 'é'.repeat(65537);
    await page.getByRole('textbox', { name: 'Body' }).fill(draft);
    await page.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    assert.equal(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').length), 0);
    await reopen(page, 'journal-oversized-draft');
    await body(page, draft);
    await page.getByRole('textbox', { name: 'Body' }).fill('corrected writing');
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__'] ?? null), null);
    await reopen(page, 'journal-oversized-draft');
    await body(page, 'corrected writing');
  } finally { await context.close(); }
});

test('Chromium: an untouched recovered draft follows a peer correction before a scale edit', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const first = await open(context, 'w6-journal-recovered-peer-correction');
    const draft = 'X'.repeat(131073);
    await first.getByRole('textbox', { name: 'Body' }).fill(draft);
    await first.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    const second = await open(context, 'w6-journal-recovered-peer-correction');
    await body(second, draft);
    const corrected = 'corrected words in tab one';
    await first.getByRole('textbox', { name: 'Body' }).fill(corrected);
    await second.waitForFunction((corrected) => engine.device.activeReplica.entries('self/journal')
      .at(-1)?.intent.cmd.args.body === corrected, corrected);
    await second.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.equal((await second.getByRole('textbox', { name: 'Body' }).inputValue()).length, corrected.length);
    await body(second, corrected);
    await second.getByRole('button', { name: 'Mood', exact: true }).click();
    await second.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.deepEqual(await second.evaluate(() => {
      const args = engine.device.activeReplica.entries('self/journal').at(-1).intent.cmd.args;
      return { body: args.body, mood: args.mood, energy: args.energy };
    }), { body: corrected, mood: 4, energy: null });
    assert.equal(await second.evaluate(async (draft) => {
      const { EditorDraft } = await import('/src/products/journal/domain/writing.js');
      return Object.entries(engine.device.activeReplica.deviceRows('journal'))
        .some(([key, row]) => key.startsWith(EditorDraft.recoveryPrefix) && row.document.body === draft);
    }, draft), true);
    await reopen(second, 'w6-journal-recovered-peer-correction');
    await body(second, corrected);
  } finally { await context.close(); }
});

test('Chromium: recovered storage updates refresh untouched input while locally typed words survive a peer correction', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const name = 'w6-journal-recovered-peer-update';
    const first = await open(context, name);
    const initial = 'A'.repeat(131073);
    await first.getByRole('textbox', { name: 'Body' }).fill(initial);
    await first.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    const second = await open(context, name);
    await body(second, initial);
    const updated = 'B'.repeat(131074);
    await first.getByRole('textbox', { name: 'Body' }).fill(updated);
    await second.waitForFunction((updated) => engine.device.activeReplica.deviceRows('journal')
      ['pendingClaim:__editorDraft__']?.document.body === updated, updated);
    await second.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.equal((await second.getByRole('textbox', { name: 'Body' }).inputValue()).length, updated.length);
    await body(second, updated);
    const local = 'C'.repeat(131075);
    await second.getByRole('textbox', { name: 'Body' }).fill(local);
    await second.waitForFunction((local) => engine.device.activeReplica.deviceRows('journal')
      ['pendingClaim:__editorDraft__']?.document.body === local, local);
    await first.getByRole('textbox', { name: 'Body' }).fill('peer correction after local typing');
    await second.waitForFunction(() => engine.device.activeReplica.entries('self/journal')
      .at(-1)?.intent.cmd.args.body === 'peer correction after local typing');
    await body(second, local);
    assert.equal(await second.evaluate(async (local) => {
      const { EditorDraft } = await import('/src/products/journal/domain/writing.js');
      return Object.entries(engine.device.activeReplica.deviceRows('journal'))
        .some(([key, row]) => key.startsWith(EditorDraft.recoveryPrefix) && row.document.body === local);
    }, local), true);
    await second.getByRole('button', { name: 'Energy', exact: true }).click();
    await second.waitForFunction(() => engine.device.activeReplica.deviceRows('journal')
      ['pendingClaim:__editorDraft__']?.document.energy === 7);
    await reopen(second, name);
    await body(second, local);
    assert.equal(await second.getByRole('status', { name: 'Scores' }).textContent(), '[0,7]');
  } finally { await context.close(); }
});

test('Chromium: Canvas exposes the complete recovered draft beside the corrected page after peer correction and reload', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const name = 'w6-journal-recovery-canvas';
    const first = await open(context, name, '2026-10-01T12:00:00Z');
    const original = 'preserved writing '.repeat(8000);
    await first.getByRole('textbox', { name: 'Body' }).fill(original);
    await first.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    const second = await open(context, name, '2026-10-01T12:00:00Z');
    await body(second, original);
    await first.getByRole('textbox', { name: 'Body' }).fill('corrected page remains today');
    await body(second, 'corrected page remains today');
    for (const reload of [false, true]) {
      if (reload) await reopen(second, name);
      await second.evaluate(async () => (await import('/journal-hook-fixture.js')).showCanvas());
      const today = second.getByRole('textbox', { name: 'Write today', exact: true });
      await today.waitFor();
      assert.equal(await today.inputValue(), 'corrected page remains today');
      await second.getByText('Recovered drafts (1)', { exact: true }).click();
      await second.getByText('2026-10-01 · draft 1', { exact: true }).click();
      const recovered = second.getByRole('textbox', { name: 'Recovered draft 1 from 2026-10-01', exact: true });
      await recovered.waitFor({ state: 'visible' });
      assert.equal((await recovered.inputValue()).length, original.length);
      assert.equal(await recovered.inputValue(), original);
      assert.equal(await recovered.evaluate((field) => field.readOnly), true);
      assert.equal(await second.locator('.journal-recoveries details > p').textContent(), 'Mood: 0 · Energy: not answered · typed');
      assert.equal(await today.inputValue(), 'corrected page remains today');
    }
  } finally { await context.close(); }
});

test('Chromium: first offline open carries oversized writing from before the engine for correction and durable reload', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const name = 'w6-journal-legacy-offline-migration';
    const original = 'legacy writing '.repeat(10000);
    const legacy = Object.fromEntries([
      ['2026-10-01', original], ['2026-09-30', 'valid older page'],
    ].map(([day, body]) => [day, { page: { day, body, mood: 0, energy: null, source: 'spoken', stamp: '1:0:legacy' }, needsPush: true, read: false }]));
    const page = await open(context, name, '2026-10-01T12:00:00Z', { carry: true, legacy });
    await body(page, original);
    assert.deepEqual(await page.evaluate(async () => {
      const { ready, error } = window.replicas.seat.getSnapshot();
      return { ready, error, closed: engine.closed,
        legacy: localStorage.getItem('wm.journal.v2.pages.anon'),
        commands: engine.device.activeReplica.entries('self/journal').filter((entry) => entry.intent.cmd).map((entry) => entry.intent.cmd.args.body) };
    }), { ready: true, error: false, closed: false, legacy: null, commands: ['valid older page'] });
    assert.equal(await page.getByRole('status', { name: 'Scores' }).textContent(), '[0,null]');
    await page.getByRole('textbox', { name: 'Body' }).fill('corrected legacy writing');
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    await reopen(page, name, { carry: true });
    await body(page, 'corrected legacy writing');
    assert.deepEqual(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').filter((entry) => entry.intent.cmd).map((entry) => ({
      day: entry.intent.cmd.args.day, body: entry.intent.cmd.args.body,
    }))), [
      { day: '2026-09-30', body: 'valid older page' },
      { day: '2026-10-01', body: 'corrected legacy writing' },
    ]);
    assert.equal(await page.evaluate(async (original) => {
      const { EditorDraft } = await import('/src/products/journal/domain/writing.js');
      return Object.entries(engine.device.activeReplica.deviceRows('journal'))
        .some(([key, row]) => key.startsWith(EditorDraft.recoveryPrefix) && row.document.body === original);
    }, original), true);
  } finally { await context.close(); }
});

test('Chromium: a browser from before the engine carries each seat\'s owed pages as that seat becomes active, and restores and discards the unattributed signed in', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const name = 'w6-journal-carry-seats';
    const page = (day, body, { owed = true, read = false, mood = null, energy = null } = {}) =>
      ({ [day]: { page: { day, body, mood, energy, source: 'typed', stamp: '1:0:legacy' }, needsPush: owed, read } });
    const stores = {
      'wm.journal.v2.pages.anon': { ...page('2026-09-28', 'written signed out') },
      'wm.journal.v2.pages.u.A': { ...page('2026-09-29', 'owed to A', { read: true }), ...page('2026-09-20', 'A\'s copy of its page', { owed: false, read: true }) },
      'wm.journal.pages.u.B': { ...page('2026-09-30', 'owed to B', { mood: 3, energy: 2 }) },
      'wm.journal.v2.pages.unclaimed': { ...page('2026-09-15', 'nobody\'s to say') },
    };
    const first = await context.newPage();
    first.setDefaultTimeout(10000);
    await first.clock.setFixedTime(new Date('2026-10-01T12:00:00Z'));
    await first.goto(`${origin}/journal-hook-test`);
    await first.evaluate((stores) => { for (const [key, value] of Object.entries(stores)) localStorage.setItem(key, JSON.stringify(value)); }, stores);
    await first.evaluate(async (name) => { await (await import('/journal-hook-fixture.js')).open(name, { carry: true }); }, name);

    const seen = () => first.evaluate(() => ({
      stores: Object.keys(localStorage).filter((key) => key.startsWith('wm.journal.')).sort(),
      replica: engine.device.activeReplica.meta.state === 'bound' ? engine.device.activeReplica.meta.account : 'anon',
      claims: engine.device.activeReplica.entries('self/journal').filter((entry) => entry.intent.cmd)
        .map(({ intent: { cmd: { args } } }) => ({ day: args.day, body: args.body, mood: args.mood, energy: args.energy })),
      ledger: Object.keys(engine.readDeviceRows('journal')).filter((key) => key.startsWith('carry:')).length,
      meta: Object.keys(engine.device.meta).filter((key) => key.startsWith('journal')),
    }));
    const waitGone = (key) => first.waitForFunction((key) => localStorage.getItem(key) === null, key);
    await waitGone('wm.journal.v2.pages.anon');
    assert.deepEqual(await seen(), {
      stores: ['wm.journal.pages.u.B', 'wm.journal.v2.pages.u.A', 'wm.journal.v2.pages.unclaimed'], replica: 'anon',
      claims: [{ day: '2026-09-28', body: 'written signed out', mood: null, energy: null }], ledger: 1, meta: [],
    });

    await first.evaluate(async () => { window.helloAs = 'A'; await signIn(engine, 'A'); });
    await waitGone('wm.journal.v2.pages.u.A');
    assert.deepEqual(await seen(), {
      stores: ['wm.journal.pages.u.B', 'wm.journal.v2.pages.unclaimed'], replica: 'A',
      claims: [{ day: '2026-09-28', body: 'written signed out', mood: null, energy: null }, { day: '2026-09-29', body: 'owed to A', mood: null, energy: null }],
      ledger: 2, meta: [],
    });

    await first.evaluate(async () => { await (await import('/journal-hook-fixture.js')).showUnclaimed('A'); });
    await first.getByText('2026-09-15 · 3 words', { exact: true }).waitFor();
    await first.getByRole('button', { name: 'These are mine — restore them' }).click();
    await first.getByText('Restored 1 page into your journal.', { exact: true }).waitFor();
    assert.deepEqual((await seen()).claims.map(({ body }) => body), ['written signed out', 'owed to A', 'nobody\'s to say']);
    assert.equal(await first.evaluate(() => localStorage.getItem('wm.journal.v2.pages.unclaimed')), null);

    await first.evaluate(() => localStorage.setItem('wm.journal.pages.unclaimed', JSON.stringify({
      '2026-09-14': { page: { day: '2026-09-14', body: 'still unattributed', mood: 3, energy: 1, source: 'typed', stamp: '1:0:legacy' }, needsPush: true, read: false } })));
    await first.evaluate(async () => { await (await import('/journal-hook-fixture.js')).showUnclaimed('A'); });
    await first.getByText('2026-09-14 · 2 words', { exact: true }).waitFor();
    const revision = await first.evaluate(() => engine.revision);
    await first.getByRole('button', { name: 'Discard them' }).click();
    await first.getByText('Deleted from this browser.', { exact: true }).waitFor();
    assert.deepEqual(await first.evaluate(() => ({ store: localStorage.getItem('wm.journal.pages.unclaimed'), revision: engine.revision })), { store: null, revision });

    await first.evaluate(async () => { await engine.finishSignOut({ choice: 'keep' }); window.helloAs = 'B'; await signIn(engine, 'B'); });
    await waitGone('wm.journal.pages.u.B');
    assert.deepEqual(await seen(), { stores: [], replica: 'B', claims: [{ day: '2026-09-30', body: 'owed to B', mood: 5, energy: 5 }], ledger: 1, meta: [] });

    await first.reload();
    await first.evaluate(async (name) => { await (await import('/journal-hook-fixture.js')).open(name, { carry: true }); }, name);
    assert.deepEqual(await seen(), { stores: [], replica: 'B', claims: [{ day: '2026-09-30', body: 'owed to B', mood: 5, energy: 5 }], ledger: 1, meta: [] });
  } finally { await context.close(); }
});

test('Chromium: notice cleanup failure after a durable save does not carry the page across midnight', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'w6-journal-notice-cleanup-midnight', '2026-10-01T23:59:00Z');
    await page.evaluate(async () => {
      const scope = 'self/journal';
      await engine.write(null, (device) => device.activeReplica.notices.push({
        id: 'notice-cleanup-midnight', scope, code: 'too-large', dismissed: false,
        content: { cmd: { name: 'journal.savePage', args: {
          day: '2026-10-01', body: 'refused prior text', mood: 0, energy: null, source: 'typed',
          stamp: { ms: 2, counter: 0, actor: 'old' },
        } } },
      }), [scope]);
      const transact = engine.store.transact.bind(engine.store);
      engine.store.transact = (change, options) => transact((device) => {
        const durable = device.activeReplica.entries(scope).some((entry) => entry.intent.cmd?.args.body === 'saved before midnight');
        const dismissed = device.activeReplica.notices.find((notice) => notice.id === 'notice-cleanup-midnight')?.dismissed;
        const result = change(device);
        if (options?.readonly !== true && durable && !dismissed && !window.noticeCleanupAborted
          && device.activeReplica.notices.find((notice) => notice.id === 'notice-cleanup-midnight')?.dismissed) {
          window.noticeCleanupAborted = true;
          throw new DOMException('journal test abort during notice cleanup', 'AbortError');
        }
        return result;
      }, options);
    });
    await page.getByRole('textbox', { name: 'Body' }).fill('saved before midnight');
    await page.waitForFunction(() => window.noticeCleanupAborted || Number(document.querySelector('main').dataset.saveTick) > 0);
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    const before = await page.evaluate(() => ({
      tick: Number(document.querySelector('main').dataset.saveTick),
      commands: engine.device.activeReplica.entries('self/journal').map((entry) => ({
        day: entry.intent.cmd.args.day, body: entry.intent.cmd.args.body,
      })),
    }));
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => document.querySelector('main').dataset.day === '2026-10-02');
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.equal(before.tick, 1);
    assert.equal(await page.getByRole('textbox', { name: 'Body' }).inputValue(), '');
    assert.deepEqual(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').map((entry) => ({
      day: entry.intent.cmd.args.day, body: entry.intent.cmd.args.body,
    }))), before.commands);
    assert.deepEqual(before.commands, [{ day: '2026-10-01', body: 'saved before midnight' }]);
    const history = JSON.parse(await page.getByRole('status', { name: 'History' }).textContent());
    assert.deepEqual(history.map((entry) => ({ day: entry.day, body: entry.body })), before.commands);
  } finally { await context.close(); }
});

test('Chromium: a transaction abort after the save decision keeps the latest editor input for retry', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-save-abort');
    const before = await page.evaluate(() => ({ rows: engine.device.activeReplica.deviceRows('journal'), entries: engine.device.activeReplica.entries('self/journal') }));
    await page.evaluate(() => { window.abortJournalSave = true; });
    await page.getByRole('textbox', { name: 'Body' }).fill('latest words after an aborted transaction');
    await page.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    assert.equal(await page.getByRole('textbox', { name: 'Body' }).inputValue(), 'latest words after an aborted transaction');
    assert.deepEqual(await page.evaluate(() => ({ rows: engine.device.activeReplica.deviceRows('journal'), entries: engine.device.activeReplica.entries('self/journal') })), before);
    await page.getByRole('button', { name: 'Mood', exact: true }).click();
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    await reopen(page, 'journal-save-abort');
    await body(page, 'latest words after an aborted transaction');
    assert.equal(await page.getByRole('status', { name: 'Scores' }).textContent(), '[4,null]');
  } finally { await context.close(); }
});

// The editor's writing over a spoken page stays unsaved while another surface puts the page back to typed, as Talk's Undo
// does; the person's next typing saves the page typed.
test('Chromium: typing after the page is typed back elsewhere saves it typed, though the editor wrote over it spoken', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-typed-back');
    const pull = (seq, text, source) => page.evaluate(async ({ seq, text, source }) => {
      const { localDay } = await import('/src/products/journal/localDay.js');
      await engine.write(null, (device) => device.activeReplica.putConfirmed('self/journal', {
        t: 'page', id: localDay(), seq, rc: 1, ru: seq,
        f: { mood: [0, `${seq}:0:srv`], energy: [null, `${seq}:0:srv`], source: [source, `${seq}:0:srv`],
          documentStamp: [{ ms: seq, counter: 0, actor: 'srv' }, `${seq}:0:srv`] },
        x: { body: { text, rev: seq, base: null } },
      }), ['self/journal']);
    }, { seq, text, source });
    await pull(2, 'account text\n\nspoken words', 'spoken');
    await body(page, 'account text\n\nspoken words');
    await page.evaluate(() => { window.abortJournalSave = true; });
    await page.getByRole('button', { name: 'Mood', exact: true }).click();
    await page.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    await pull(3, 'account text', 'typed');
    await page.getByRole('textbox', { name: 'Body' }).fill('account text, typed');
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.deepEqual(await page.evaluate(() => {
      const { body, mood, energy, source } = engine.device.activeReplica.entries('self/journal').at(-1).intent.cmd.args;
      return { body, mood, energy, source };
    }), { body: 'account text, typed', mood: 4, energy: null, source: 'typed' });
  } finally { await context.close(); }
});

test('Chromium: midnight carries unsaved words once into today with explicit zero and null answers', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-draft', '2026-10-01T23:59:00Z');
    await page.evaluate(async () => {
      await engine.write(null, (device) => device.activeReplica.putConfirmed('self/journal', {
        t: 'page', id: '2026-10-02', seq: 2, rc: 1, ru: 1,
        f: { mood: [7, '2:0:srv'], energy: [8, '2:0:srv'], source: ['typed', '2:0:srv'],
          documentStamp: [{ ms: 2, counter: 0, actor: 'srv' }, '2:0:srv'] },
        x: { body: { text: 'next day account prose', rev: 1, base: null } },
      }), ['self/journal']);
      window.abortJournalSave = true;
    });
    await page.getByRole('textbox', { name: 'Body' }).fill('late unsaved writing');
    await page.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    const expected = 'next day account prose\n\nlate unsaved writing';
    await body(page, expected);
    assert.deepEqual(await page.evaluate(() => {
      const args = engine.device.activeReplica.entries('self/journal').at(-1).intent.cmd.args;
      return { day: args.day, body: args.body, mood: args.mood, energy: args.energy };
    }), { day: '2026-10-02', body: expected, mood: 0, energy: null });
    await reopen(page, 'journal-midnight-draft');
    await body(page, expected);
    assert.equal((await page.getByRole('textbox', { name: 'Body' }).inputValue()).split('late unsaved writing').length - 1, 1);
  } finally { await context.close(); }
});

test('Chromium: a failed midnight draft replacement retains the prior durable draft until correction', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-preserved', '2026-10-01T23:59:00Z');
    const draft = 'x'.repeat(131073);
    await page.getByRole('textbox', { name: 'Body' }).fill(draft);
    await page.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
    const prior = await page.evaluate(() => engine.device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__']);
    await page.evaluate(() => { window.abortJournalSave = true; });
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => window.abortJournalSave === false && document.querySelector('main').dataset.saveState === 'unsaved');
    assert.deepEqual(await page.evaluate(() => engine.device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__']), prior);
    await reopen(page, 'journal-midnight-preserved');
    await page.waitForFunction(() => engine.device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__']?.day === '2026-10-02');
    await body(page, `account text\n\n${draft}`);
    await page.getByRole('textbox', { name: 'Body' }).fill('corrected after midnight');
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.equal(await page.evaluate(() => engine.device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__'] ?? null), null);
    await reopen(page, 'journal-midnight-preserved');
    await body(page, 'corrected after midnight');
  } finally { await context.close(); }
});

test('Chromium: rapid rollover corrections retire the prior draft once and keep the latest editor input', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-rapid-correction', '2026-10-01T23:59:00Z');
    await page.evaluate(async () => {
      await engine.write(null, (device) => {
        device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__'] = {
          day: '2026-10-01', document: { body: 'retained late writing', mood: 0, energy: null, source: 'typed' },
        };
      }, ['self/journal']);
      const commit = engine.commit.bind(engine);
      engine.commit = (...args) => {
        engine.commit = commit;
        return new Promise((resolve, reject) => { window.releaseJournalSave = () => commit(...args).then(resolve, reject); });
      };
    });
    await body(page, 'retained late writing');
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => typeof window.releaseJournalSave === 'function');
    await page.getByRole('textbox', { name: 'Body' }).fill('newest rollover correction');
    await body(page, 'newest rollover correction');
    await page.evaluate(() => window.releaseJournalSave());
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 2);
    await body(page, 'newest rollover correction');
    assert.deepEqual(await page.evaluate(() => ({
      draft: engine.device.activeReplica.deviceRows('journal')['pendingClaim:__editorDraft__'] ?? null,
      bodies: engine.device.activeReplica.entries('self/journal').map((entry) => entry.intent.cmd.args.body),
      latest: Object.values(engine.device.activeReplica.deviceRows('journal')).filter((row) => row?.claimId).map((row) => row.latest.body),
    })), { draft: null, bodies: ['retained late writing'], latest: ['newest rollover correction'] });
    await reopen(page, 'journal-midnight-rapid-correction');
    await body(page, 'newest rollover correction');
  } finally { await context.close(); }
});

test('Chromium: a save completing after midnight cannot clear newer unsaved input', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-late-save', '2026-10-01T23:59:00Z');
    await page.evaluate(() => {
      const commit = engine.commit.bind(engine);
      engine.commit = async (...args) => {
        engine.commit = commit;
        const result = await commit(...args);
        return new Promise((resolve) => { window.releaseOldSaved = () => resolve(result); });
      };
    });
    await page.getByRole('textbox', { name: 'Body' }).fill('written before midnight');
    await page.waitForFunction(() => typeof window.releaseOldSaved === 'function');
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.getByRole('textbox', { name: 'Body' }).fill('newer words after midnight');
    await body(page, 'newer words after midnight');
    await page.evaluate(() => window.releaseOldSaved());
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 2);
    await body(page, 'newer words after midnight');
    assert.deepEqual(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').map((entry) => ({
      day: entry.intent.cmd.args.day, body: entry.intent.cmd.args.body,
    }))), [
      { day: '2026-10-01', body: 'written before midnight' },
      { day: '2026-10-02', body: 'newer words after midnight' },
    ]);
    await reopen(page, 'journal-midnight-late-save');
    await body(page, 'newer words after midnight');
  } finally { await context.close(); }
});

test('Chromium: words typed on after midnight, their save before it still on its way, join the page the new day already holds', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-in-flight', '2026-10-01T23:59:00Z');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await seat(page, { account: 'A', day: '2026-10-02', text: 'today text' });
    await page.evaluate(() => {
      const commit = engine.commit.bind(engine);
      engine.commit = async (...args) => {
        engine.commit = commit;
        const result = await commit(...args);
        return new Promise((resolve) => { window.releaseOldSaved = () => resolve(result); });
      };
    });
    await textbox.fill('Late words');
    await page.waitForFunction(() => typeof window.releaseOldSaved === 'function');

    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => document.querySelector('main').dataset.day === '2026-10-02');
    await textbox.fill('Late words,');
    await textbox.fill('Late words, and more');
    await page.evaluate(() => window.releaseOldSaved());
    await saves(page, 2);
    await body(page, 'today text\n\nLate words, and more');
    assert.deepEqual(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').map(({ intent }) => [intent.cmd.args.day, intent.cmd.args.body])), [
      ['2026-10-01', 'Late words'],
      ['2026-10-02', 'today text\n\nLate words, and more'],
    ]);
  } finally { await context.close(); }
});

async function settled(page, ms) {
  await page.evaluate((ms) => new Promise((resolve) => setTimeout(resolve, ms)), ms);
  return page.evaluate(() => ({
    tick: Number(document.querySelector('main').dataset.saveTick),
    commands: engine.device.activeReplica.entries('self/journal').map((entry) => {
      const args = entry.intent.cmd.args;
      return { body: args.body, mood: args.mood, energy: args.energy };
    }),
  }));
}

test('Chromium: a typed burst commits once, 600 ms after the last keystroke, with the final text', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-typing-paced');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await textbox.fill('');
    await textbox.pressSequentially('twelve keys.');
    assert.equal(await textbox.inputValue(), 'twelve keys.');
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.deepEqual(await settled(page, 800), { tick: 1, commands: [{ body: 'twelve keys.', mood: 0, energy: null }] });
  } finally { await context.close(); }
});

test('Chromium: a mood change sends the staged body at once, in one commit with the mood', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-mood-flushes');
    await page.getByRole('textbox', { name: 'Body' }).fill('staged words');
    await page.getByRole('button', { name: 'Mood', exact: true }).click();
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.deepEqual(await settled(page, 800), { tick: 1, commands: [{ body: 'staged words', mood: 4, energy: null }] });
  } finally { await context.close(); }
});

test('Chromium: hiding the page sends the staged body before the 600 ms elapse', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-hide-flushes');
    await page.getByRole('textbox', { name: 'Body' }).fill('words before the tab hides');
    const hidden = await page.evaluate(async () => {
      const count = () => engine.device.activeReplica.entries('self/journal').length;
      const before = count();
      const start = performance.now();
      Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
      document.dispatchEvent(new Event('visibilitychange'));
      while (count() === 0) await new Promise((resolve) => setTimeout(resolve, 5));
      return { before, elapsed: performance.now() - start };
    });
    assert.equal(hidden.before, 0);
    assert.ok(hidden.elapsed < 600, `flushed after ${hidden.elapsed} ms`);
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    assert.deepEqual(await settled(page, 800), { tick: 1, commands: [{ body: 'words before the tab hides', mood: 0, energy: null }] });
  } finally { await context.close(); }
});

test('Chromium: midnight carries a staged body into today and sends it at once', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-staged', '2026-10-01T23:59:00Z');
    await page.getByRole('textbox', { name: 'Body' }).fill('staged late words');
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => Number(document.querySelector('main').dataset.saveTick) === 1);
    await body(page, 'staged late words');
    await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 800)));
    assert.deepEqual(await page.evaluate(() => ({
      tick: Number(document.querySelector('main').dataset.saveTick),
      commands: engine.device.activeReplica.entries('self/journal').map((entry) => ({ day: entry.intent.cmd.args.day, body: entry.intent.cmd.args.body })),
    })), { tick: 1, commands: [{ day: '2026-10-02', body: 'staged late words' }] });
  } finally { await context.close(); }
});

test('Chromium: a key that comes after midnight joined the page and before it is drawn stays beside what the new day held', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-undrawn', '2026-10-01T23:59:00Z');
    await seat(page, { account: 'A', day: '2026-10-02', text: 'today text' });
    await page.evaluate(() => {
      const commit = engine.commit.bind(engine);
      engine.commit = (...args) => {
        engine.commit = commit;
        const editor = document.querySelector('textarea');
        window.drawnAtKey = editor.value;
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(editor, `${editor.value} and more`);
        editor.dispatchEvent(new Event('input', { bubbles: true }));
        return commit(...args);
      };
    });
    await page.getByRole('textbox', { name: 'Body' }).fill('Late words');
    await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await saves(page, 2);
    await body(page, 'today text\n\nLate words and more');
    assert.deepEqual(await page.evaluate(() => ({ drawn: window.drawnAtKey,
      sent: engine.device.activeReplica.entries('self/journal').map(({ intent }) => [intent.cmd.args.day, intent.cmd.args.body]) })), {
      drawn: 'Late words',
      sent: [['2026-10-02', 'today text\n\nLate words'], ['2026-10-02', 'today text\n\nLate words and more']],
    });
  } finally { await context.close(); }
});

// What the journal holds of today's words: the page on the screen, the pages drawn, and the commands and claims that carry them.
function journalHeld(page) {
  return page.evaluate(async () => {
    const { pagesOf } = await import('/src/products/journal/pages.js');
    const { state, account } = engine.getSnapshot();
    return { typed: document.querySelector('textarea').value, saved: document.querySelector('main').dataset.saveState, state, account,
      pages: pagesOf(engine).map(({ body }) => body),
      sent: engine.device.activeReplica.entries('self/journal').flatMap((entry) => entry.intent.cmd ? [[entry.intent.cmd.name, entry.intent.cmd.args.body]] : []),
      claims: Object.values(engine.readDeviceRows('journal')).filter((row) => row?.claimId).map((row) => row.latest.body) };
  });
}

test('Chromium: words a sign-in overtakes before their save, and those typed on meanwhile, are saved by themselves under the account, once', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-seat-overtakes', null, { carry: true });
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await textbox.fill('first words');
    await saves(page, 1);

    await holdClock(page);
    await textbox.fill('first words, and more');
    // The refused save waits as it reads where the seat went, and the person types on.
    await page.evaluate(async () => {
      const refresh = engine.refresh.bind(engine);
      const typedOn = new Promise((resolve) => { window.typedOn = resolve; });
      engine.refresh = async (options) => {
        const read = await refresh(options);
        if (!options) { window.settling = true; await typedOn; }
        return read;
      };
      window.helloAs = 'A';
      await signIn(engine, 'A');
    });
    await page.waitForFunction(() => window.settling && engine.getSnapshot().account === 'A');
    await textbox.press('End');
    await textbox.pressSequentially('!');
    await page.evaluate(() => window.typedOn());
    await passStage(page);
    await saves(page, 2);
    assert.deepEqual(await journalHeld(page), { typed: 'first words, and more!', saved: 'offline', state: 'bound', account: 'A',
      pages: ['first words, and more!'], sent: [['journal.claimPage', 'first words']], claims: ['first words, and more!'] });

    await textbox.fill('first words, and more again');
    await page.evaluate(async () => { const { counted } = await engine.beginSignOut(); await engine.finishSignOut({ choice: 'keep', counted }); });
    await page.waitForFunction(() => engine.getSnapshot().state === 'anon' && document.querySelector('main').dataset.saveState === 'unsaved');
    await passStage(page);
    assert.deepEqual(await journalHeld(page), { typed: 'first words, and more again', saved: 'unsaved', state: 'anon', account: null,
      pages: [], sent: [], claims: [] });
  } finally { await context.close(); }
});

test('Chromium: words typed under an account go to no other until the next key, and those typed signed out are saved into the account another tab signs in', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-seat-elsewhere');
    const other = await open(context, 'journal-seat-elsewhere');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await holdClock(page);
    await textbox.fill('Words of account A');
    await seat(other, { account: 'B', text: 'account B text' });
    await page.waitForFunction(() => engine.getSnapshot().account === 'B' && document.querySelector('main').dataset.saveState === 'unsaved');
    await passStage(page);
    await page.waitForTimeout(500);
    assert.deepEqual(await journalHeld(page), { typed: 'Words of account A', saved: 'unsaved', state: 'bound', account: 'B',
      pages: ['account B text'], sent: [], claims: [] });

    await textbox.fill('Words of account A, moved by hand');
    await passStage(page);
    await saves(page, 1);
    assert.deepEqual(await journalHeld(page), { typed: 'account B text\n\nWords of account A, moved by hand', saved: 'offline', state: 'bound', account: 'B',
      pages: ['account B text\n\nWords of account A, moved by hand'],
      sent: [['journal.savePage', 'account B text\n\nWords of account A, moved by hand']], claims: [] });

    await other.evaluate(async () => { const { counted } = await engine.beginSignOut(); await engine.finishSignOut({ choice: 'keep', counted }); });
    await page.waitForFunction(() => engine.getSnapshot().state === 'anon');
    await textbox.fill('Early words');
    await seat(other, { account: 'C', text: 'account C text' });
    await saves(page, 2);
    assert.deepEqual(await journalHeld(page), { typed: 'account C text\n\nEarly words', saved: 'offline', state: 'bound', account: 'C',
      pages: ['account C text\n\nEarly words'], sent: [['journal.savePage', 'account C text\n\nEarly words']], claims: [] });
  } finally { await context.close(); }
});

test('Chromium: words typed under one account and typed on under another after midnight join the page the new day already holds there', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-elsewhere', '2026-10-01T12:00:00Z');
    const other = await open(context, 'journal-midnight-elsewhere', '2026-10-01T12:00:00Z');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await page.clock.install({ time: new Date('2026-10-01T23:50:00Z') });
    await page.clock.pauseAt(new Date('2026-10-01T23:59:00Z'));
    await textbox.fill('Words of account A');
    await seat(other, { account: 'B', day: '2026-10-02', text: 'account B text' });
    await page.waitForFunction(() => engine.getSnapshot().account === 'B' && document.querySelector('main').dataset.saveState === 'unsaved');

    await page.clock.pauseAt(new Date('2026-10-02T00:01:00Z'));
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForFunction(() => document.querySelector('main').dataset.day === '2026-10-02');
    await textbox.fill('Words of account A, moved by hand');
    await passStage(page);
    await saves(page, 1);
    await body(page, 'account B text\n\nWords of account A, moved by hand');
    assert.deepEqual((await journalHeld(page)).sent, [['journal.savePage', 'account B text\n\nWords of account A, moved by hand']]);
  } finally { await context.close(); }
});

// The day's claim as the browser holds it, watched as the room's engine watches it, and the account's answer to it.
async function claimDay(page, latest) {
  await page.evaluate(async (latest) => {
    const { watchClaims } = await import('/src/products/journal/pages.js');
    const { localDay } = await import('/src/products/journal/localDay.js');
    const base = { body: latest, mood: null, energy: null, source: 'typed' };
    watchClaims(engine);
    await engine.write(null, (device) => {
      device.activeReplica.deviceRows('journal')['pendingClaim:early'] = { day: localDay(), claimId: 'early', base, latest: base,
        touched: [], retirements: {}, claimResult: null, refusal: null };
    }, ['self/journal']);
  }, latest);
  await body(page, latest);
}
async function refuseClaim(page) {
  await page.evaluate(() => engine.write(null, (device) => {
    device.activeReplica.deviceRows('journal')['pendingClaim:early'].refusal = 'too-large';
  }, ['self/journal']));
}
function claimedDay(page) {
  return page.evaluate(async () => {
    const { localDay } = await import('/src/products/journal/localDay.js');
    const replica = engine.device.activeReplica;
    return { shown: document.querySelector('textarea').value, claim: replica.deviceRows('journal')['pendingClaim:early']?.latest.body ?? null,
      account: replica.confirmedRow('self/journal', 'page', localDay()).x.body.text,
      sent: replica.entries('self/journal').flatMap((entry) => entry.intent.cmd?.args.body ?? []) };
  });
}
// Another tab, whose own editor holds nothing typed, refuses the claim and lets it leave.
async function claimLeft(page) {
  await page.evaluate(async () => {
    const { watchClaims } = await import('/src/products/journal/pages.js');
    watchClaims(engine);
  });
  await refuseClaim(page);
  await page.waitForFunction(() => engine.readDeviceRows('journal')['pendingClaim:early'] === undefined);
}
const saves = (page, count) => page.waitForFunction((count) => Number(document.querySelector('main').dataset.saveTick) === count, count);
// The page's clock stands still, so what is typed waits staged until the test lets the 600 ms pass. It stops further ahead
// than any wait of the page's lasts, since a clock can't be stopped at a time a slow page has already passed.
async function holdClock(page) {
  await page.clock.install();
  await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 10_000);
}
const passStage = (page) => page.clock.runFor(600);

test('Chromium: words typed on after a cleared claim stay in the claim the account then refuses, and a line break alone gives the day back', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-claim-typed-on');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await claimDay(page, 'Early words');
    await textbox.fill('');
    await saves(page, 1);

    await holdClock(page);
    await textbox.fill('New words');
    await refuseClaim(page);
    await page.waitForTimeout(300);
    await passStage(page);
    await saves(page, 2);
    await page.waitForTimeout(300);
    assert.deepEqual(await claimedDay(page), { shown: 'New words', claim: 'New words', account: 'account text', sent: [] });

    await textbox.fill('\n');
    await passStage(page);
    await body(page, 'account text');
    assert.deepEqual(await claimedDay(page), { shown: 'account text', claim: null, account: 'account text', sent: [] });
  } finally { await context.close(); }
});

test('Chromium: words typed over a claim another tab saw leave join the page the account holds once, however slowly they are saved', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const writing = await open(context, 'journal-claim-left-elsewhere');
    const other = await open(context, 'journal-claim-left-elsewhere');
    const textbox = writing.getByRole('textbox', { name: 'Body' });
    await claimDay(writing, 'Early words');
    await textbox.fill('');
    await saves(writing, 1);

    await holdClock(writing);
    await textbox.fill('New words');
    await claimLeft(other);
    await writing.evaluate(() => {
      const transact = engine.store.transact;
      const landing = new Promise((resolve) => { window.land = resolve; });
      engine.store.transact = async (body, options) => { await landing; return transact(body, options); };
    });
    await passStage(writing);
    await textbox.fill('New words and more');
    await writing.evaluate(() => window.land());
    await saves(writing, 2);
    assert.deepEqual(await claimedDay(writing), { shown: 'New words and more', claim: null, account: 'account text', sent: ['account text\n\nNew words'] });

    await passStage(writing);
    await saves(writing, 3);
    assert.deepEqual(await claimedDay(writing), { shown: 'account text\n\nNew words and more', claim: null, account: 'account text',
      sent: ['account text\n\nNew words', 'account text\n\nNew words and more'] });
  } finally { await context.close(); }
});

test('Chromium: words typed as a joining save lands, before the joined page is drawn, stay beside the account\'s', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const writing = await open(context, 'journal-claim-joined-undrawn');
    const other = await open(context, 'journal-claim-joined-undrawn');
    const textbox = writing.getByRole('textbox', { name: 'Body' });
    await claimDay(writing, 'Early words');
    await textbox.fill('');
    await saves(writing, 1);

    await holdClock(writing);
    await textbox.fill('New words');
    await claimLeft(other);
    // The next key arrives once the save has settled and before a task draws what it left. The store's other writes, such as
    // the one just before the save here, bring none.
    await writing.evaluate(() => {
      const transact = engine.store.transact;
      const type = async () => {
        for (let turn = 0; turn < 500; turn += 1) await null;
        const editor = document.querySelector('textarea');
        window.drawnAtKey = editor.value;
        Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(editor, `${editor.value} and more`);
        editor.dispatchEvent(new Event('input', { bubbles: true }));
      };
      engine.store.transact = async (body, options) => {
        let saved = false;
        const landed = await transact((device) => {
          const decided = body(device);
          saved = Boolean(decided?.value?.writing);
          return decided;
        }, options);
        if (saved && engine.store.transact !== transact) {
          engine.store.transact = transact;
          type();
        }
        return landed;
      };
    });
    await writing.evaluate(() => engine.write(null, () => {}, ['self/journal']));
    await passStage(writing);
    await writing.waitForFunction(() => window.drawnAtKey !== undefined);
    await passStage(writing);
    await saves(writing, 3);
    assert.deepEqual({ drawn: await writing.evaluate(() => window.drawnAtKey), ...await claimedDay(writing) }, { drawn: 'New words',
      shown: 'account text\n\nNew words and more', claim: null, account: 'account text',
      sent: ['account text\n\nNew words', 'account text\n\nNew words and more'] });
  } finally { await context.close(); }
});

for (const olderBuild of [false, true]) {
  test(`Chromium: words too long to save on a day not read yet join the account's page once shortened after a reload${olderBuild ? ', kept by an older build too' : ''}`, async () => {
    await ready;
    const context = await browser.newContext();
    try {
      const name = 'journal-unread-draft';
      const page = await open(context, name, null, { unread: true });
      const pasted = 'x'.repeat(131073);
      await page.getByRole('textbox', { name: 'Body' }).fill(pasted);
      await page.waitForFunction(() => document.querySelector('main').dataset.saveState === 'unsaved');
      if (olderBuild) await page.evaluate(() => engine.write(null, (device) => {
        const rows = device.activeReplica.deviceRows('journal');
        const { day, document: words } = rows['pendingClaim:__editorDraft__'];
        rows['pendingClaim:__editorDraft__'] = { day, document: words };
      }, ['self/journal']));

      await reopen(page, name);
      await body(page, pasted);
      await page.getByRole('textbox', { name: 'Body' }).fill('Shortened words');
      await saves(page, 1);
      await body(page, 'account text\n\nShortened words');

      await page.getByRole('textbox', { name: 'Body' }).fill('account text\n\nShortened words, and more');
      await saves(page, 2);
      assert.deepEqual(await claimedDay(page), { shown: 'account text\n\nShortened words, and more', claim: null, account: 'account text',
        sent: ['account text\n\nShortened words', 'account text\n\nShortened words, and more'] });
    } finally { await context.close(); }
  });
}

test('Chromium: unmounting the editor sends the staged body', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-unmount-flushes');
    await page.getByRole('textbox', { name: 'Body' }).fill('words before the editor leaves');
    await page.evaluate(async () => (await import('/journal-hook-fixture.js')).unmountEditor());
    await page.waitForFunction(() => engine.device.activeReplica.entries('self/journal').length === 1);
    await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 800)));
    assert.deepEqual(await page.evaluate(() => engine.device.activeReplica.entries('self/journal').map((entry) => {
      const args = entry.intent.cmd.args;
      return { body: args.body, mood: args.mood, energy: args.energy };
    })), [{ body: 'words before the editor leaves', mood: 0, energy: null }]);
  } finally { await context.close(); }
});
