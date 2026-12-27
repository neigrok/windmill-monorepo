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
      minSchema: registry.minVersion, registry: registry.name, holdsRecords: { journal: false } } },
    timing: { send: { wall: at, mono: at, boot: 'test' }, recv: { wall: at, mono: at, boot: 'test' } } };
  }
  export async function open(name, { signedOut = false } = {}) {
    const storeName = new StoreName(name);
    replicas = new SyncReplicas([new SyncSession({ product: 'journal', registry, storeName, base: '' })]);
    window.replicas = replicas;
    const options = { registry,
      transport: { request: hello, openLive() { throw new Error('offline'); } },
      telemetry: { failure() {}, event() {} } };
    if (signedOut) {
      window.engine = await replicas.seat.open(options);
      engine.setOnline(false);
      replicas.seat.publish({ online: false });
    } else {
      window.engine = await BrowserSyncEngine.open({ ...options, storeName });
      await engine.start();
      engine.setOnline(false);
      await engine.write(null, (device) => {
        const replica = device.activeReplica;
        replica.meta.state = 'bound'; replica.meta.account = 'A'; replica.meta.serverEpoch = 'ep-1';
        replica.cursorOf('self/journal').booted = true;
        if (!replica.confirmedRow('self/journal', 'page', localDay())) replica.putConfirmed('self/journal', {
          t: 'page', id: localDay(), seq: 1, rc: 1, ru: 1,
          f: { mood: [0, '1:0:srv'], energy: [null, '1:0:srv'], source: ['typed', '1:0:srv'] },
          x: { body: { text: 'account text', rev: 1, merged: false } },
        });
      }, ['self/journal']);
      replicas.seat.engine = engine;
      replicas.seat.publish({ engine, ready: true, signedIn: true, online: false });
    }
    const transact = engine.store.transact.bind(engine.store);
    engine.store.transact = (body, options) => transact((device) => {
      const result = body(device);
      if (window.saveRefusal && result?.value?.writing) throw new DOMException('test store', window.saveRefusal);
      return result;
    }, options);
    root = createRoot(document.getElementById('editor'));
    showJournal();
  }
  function Editor() {
    const page = usePages();
    return React.createElement('main', { 'data-landed': page.landed, 'data-save-state': page.saveState, 'data-day': page.today },
      React.createElement('textarea', { 'aria-label': 'Body', value: page.body, onChange: (event) => page.setBody(event.target.value) }));
  }
  export function showJournal() { draw(React.createElement(Editor)); }
  export function showAnotherRoom() { draw(React.createElement('h1', null, 'Another room')); }
  export async function showEchoCanvas() {
    const { Canvas } = await import('/src/products/journal/Canvas.jsx');
    const { useEchoes } = await import('/src/products/journal/echoes/useEchoes.js');
    await import('/src/styles/global.css');
    await import('/src/products/journal/journal.css');
    function Journal() {
      const [flyTo, onFly] = React.useState(null);
      const echoes = useEchoes({ today: localDay(), account: 'A', onFly });
      window.echoes = echoes;
      return React.createElement('section', { className: 'journal-root' + (echoes.marginOpen ? ' has-margin' : ''), 'data-theme': 'dark' },
        React.createElement(Canvas, { echoes, flyTo }));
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

// `account` seated in this browser's replica, and its page of today landed with it.
function seat(page, { account, text }) {
  return page.evaluate(async ({ account, text }) => {
    const { localDay } = await import('/src/products/journal/localDay.js');
    await engine.write(null, ({ activeReplica: replica }) => {
      Object.assign(replica.meta, { state: 'bound', account, serverEpoch: 'ep-1' });
      replica.cursorOf('self/journal').booted = true;
      replica.putConfirmed('self/journal', { t: 'page', id: localDay(), seq: 1, rc: 1, ru: 1,
        f: { mood: [null, '1:0:srv'], energy: [null, '1:0:srv'], source: ['typed', '1:0:srv'] },
        x: { body: { text, rev: 1, merged: false } } });
    }, ['self/journal']);
  }, { account, text });
}

// The page writes that wait to be sent, oldest first: the day, the words with the text they were typed over, and the fields beside them.
function queued(page) {
  return page.evaluate(() => engine.device.activeReplica.entries('self/journal').flatMap(({ intent, baseTexts }) => intent.d
    .filter(({ t }) => t === 'page')
    .map(({ id, f = {}, x }) => ({ day: id, ...(x && { body: x.body.text, over: Object.values(baseTexts)[0] }),
      ...Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value])) }))));
}
const state = (page, expected) => page.waitForFunction((expected) => document.querySelector('main').dataset.saveState === expected, expected);
// How many of the page's saves have landed.
const saves = (page, count) => page.waitForFunction((count) => Number(document.querySelector('main').dataset.landed) === count, count);
const today = (page) => page.evaluate(async () => (await import('/src/products/journal/localDay.js')).localDay());
// The page's clock stands still, so what is typed waits staged until the test lets the 600 ms pass. It stops further ahead
// than any wait of the page's lasts, since a clock can't be stopped at a time a slow page has already passed.
async function holdClock(page) {
  await page.clock.install();
  await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 10_000);
}
const passStage = (page) => page.clock.runFor(600);
// The day turns under the open page, which hears it as the window takes focus.
async function passMidnight(page) {
  await page.clock.setFixedTime(new Date('2026-10-02T00:01:00Z'));
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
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
        f: { mood: [null, seq + ':0:srv'], energy: [null, seq + ':0:srv'], source: ['typed', seq + ':0:srv'] },
        x: { body: { text, rev: seq, merged: false } },
      }), ['self/journal']);
    }, { sourceDay, text, seq });
    await writeSource(original, 2);
    await page.evaluate(async () => { await (await import('/journal-hook-fixture.js')).showEchoCanvas(); });
    await page.getByRole('button', { name: '1 passage you wrote before', exact: true }).click();
    await page.locator('.je-ink').waitFor();
    await writeSource(original.normalize('NFC'), 3);
    await page.waitForFunction(({ sourceDay, original }) => document.querySelector(`[data-date="${sourceDay}"] .journal-prose`).textContent === original,
      { sourceDay, original: original.normalize('NFC') });
    assert.equal(await page.locator('.je-passage-text').textContent(), quote);
    await page.locator('.je-passage-open').click();
    await page.locator(`[data-date="${sourceDay}"] .journal-highlight`).waitFor();
    assert.equal(await page.locator('.journal-highlight').textContent(), quote.normalize('NFC'));
    assert.equal(new URL(page.url()).hash, `#/journal/${sourceDay}`);
    assert.deepEqual(await page.evaluate(() => window.echoes.hops), ['2026-10-01', sourceDay]);

    await page.evaluate(() => window.echoes.backToTonight());
    await page.getByRole('button', { name: '1 passage you wrote before', exact: true }).click();
    await writeSource('The quoted words are gone.', 4);
    await page.waitForFunction(() => !document.querySelector('.je-ink, .je-count'));
    assert.equal(new URL(page.url()).hash, '#/journal');
    assert.deepEqual(await page.evaluate(() => window.echoes.hops), []);
    assert.deepEqual(opened, ['/journal/v1/echoes/2026-10-01/2026-05-29/opened']);
  } finally { await context.close(); }
});

test('Chromium: beside its page a note at rest ends before the next date, and opening it moves no writing', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC', viewport: { width: 1280, height: 800 } });
  try {
    const page = await open(context, 'journal-echo-note', '2026-10-01T12:00:00Z');
    const pages = [
      ['2026-05-29', 'Older words that go on for long enough to fill more lines than any page beside them has. '.repeat(4).trim()],
      ['2026-06-01', 'Second words.'],
      ['2026-06-02', 'Third words.'],
      ['2026-09-29', 'A short page.'],
      ['2026-09-30', 'Another short page.'],
    ];
    const matches = pages.slice(0, 3).map(([day, text]) => ({ day, text, isSelf: true }));
    await page.route('**/journal/v1/echoes**', (route) => route.fulfill({ status: 200, json: {
      floorWaived: true, pages: [{ day: '2026-09-29', matches }, { day: '2026-09-30', matches: matches.slice(0, 1) }],
    } }));
    await page.evaluate(async (pages) => {
      await engine.write(null, (device) => pages.forEach(([id, text]) => device.activeReplica.putConfirmed('self/journal', {
        t: 'page', id, seq: 2, rc: 1, ru: 2,
        f: { mood: [null, '2:0:srv'], energy: [null, '2:0:srv'], source: ['typed', '2:0:srv'] },
        x: { body: { text, rev: 2, merged: false } },
      })), ['self/journal']);
      await (await import('/journal-hook-fixture.js')).showEchoCanvas();
    }, pages);
    const note = page.locator('[data-date="2026-09-29"] .je-note');
    const below = page.locator('[data-date="2026-09-30"]');
    await note.waitFor();

    const rested = await note.boundingBox();
    const nextDate = await below.boundingBox();
    assert.ok(rested.y + rested.height <= nextDate.y, `${rested.y + rested.height} reaches past ${nextDate.y}`);
    assert.deepEqual(await note.locator('.je-passage-date').allTextContents(), ['29 MAY · 4 MO2 more']);

    await note.hover();
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-date="2026-09-30"] .je-note')).opacity === '0');
    assert.deepEqual(await note.locator('.je-passage-text').allTextContents(), [pages[0][1], 'Second words.']);
    assert.deepEqual(await note.locator('.je-day').allTextContents(), ['02 JUN']);
    assert.deepEqual(await below.boundingBox(), nextDate);

    await page.mouse.move(100, 700);
    await page.waitForFunction(() => !document.querySelector('.je-note.is-open'));
    await note.locator('.je-passage-open').focus();
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => window.location.hash === '#/journal/2026-05-29');
  } finally { await context.close(); }
});

test('Chromium: two tabs each type over the other\'s latest words, and the page\'s stored mood stays', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const first = await open(context, 'journal-two-tabs');
    const second = await open(context, 'journal-two-tabs');
    await first.getByRole('textbox', { name: 'Body' }).fill('tab one original');
    await saves(first, 1);
    await body(second, 'tab one original');
    await second.getByRole('textbox', { name: 'Body' }).fill('tab two newer prose');
    await body(first, 'tab two newer prose');
    await first.getByRole('textbox', { name: 'Body' }).fill('tab one last prose');
    await body(second, 'tab one last prose');
    const day = await today(first);
    const drawn = await second.evaluate(async () => {
      const { pagesOf } = await import('/src/products/journal/pages.js');
      return pagesOf(engine).map((page) => page.document.fields());
    });
    assert.deepEqual({ drawn, queued: await queued(first) }, {
      drawn: [{ body: 'tab one last prose', mood: 0, energy: null, source: 'typed' }],
      queued: [
        { day, body: 'tab one original', over: 'account text' },
        { day, body: 'tab two newer prose', over: 'tab one original' },
        { day, body: 'tab one last prose', over: 'tab two newer prose' },
      ],
    });
  } finally { await context.close(); }
});

test('Chromium: a refused save\'s words stand in the editor, and the next save carries them, then takes the notice back', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-refused-save');
    const day = await today(page);
    await page.evaluate((day) => engine.write(null, (device) => device.activeReplica.notices.push({ id: 'notice:refused/0', scope: 'self/journal', code: 'too-large', at: 0,
      content: { d: [{ t: 'page', id: day, f: { mood: [9, '2:0:a'] }, x: { body: { text: 'account text\n\nrefused words', base: { rev: 1 } } } }] } }), ['self/journal']), day);
    await body(page, 'account text\n\nrefused words');
    await state(page, 'refused');

    await page.getByRole('textbox', { name: 'Body' }).fill('account text\n\nfewer words');
    await saves(page, 1);
    await state(page, 'offline');
    await body(page, 'account text\n\nfewer words');
    assert.deepEqual(await queued(page), [{ day, body: 'account text\n\nfewer words', over: 'account text', mood: 9 }]);
  } finally { await context.close(); }
});

test('Chromium: midnight sends a staged body at once, on the day it was typed', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-staged', '2026-10-01T23:59:00Z');
    await page.getByRole('textbox', { name: 'Body' }).fill('staged late words');
    await passMidnight(page);
    await saves(page, 1);
    await body(page, '');
    await page.waitForTimeout(800);
    assert.deepEqual({ landed: await page.evaluate(() => document.querySelector('main').dataset.landed), queued: await queued(page) },
      { landed: '1', queued: [{ day: '2026-10-01', body: 'staged late words', over: 'account text' }] });
  } finally { await context.close(); }
});

test('Chromium: signed out, a key that comes after a save joined another tab\'s page and before it is drawn stays beside its words', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const writing = await open(context, 'journal-joined-undrawn', null, { signedOut: true });
    const other = await open(context, 'journal-joined-undrawn', null, { signedOut: true });
    await holdClock(writing);
    await writing.getByRole('textbox', { name: 'Body' }).fill('New words');
    // Both tabs' clocks stand still, and the other's words are saved as it hides.
    await other.getByRole('textbox', { name: 'Body' }).fill('Early words');
    await other.evaluate(() => {
      Object.defineProperty(document, 'visibilityState', { value: 'hidden' });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await saves(other, 1);
    await writing.waitForFunction(() => engine.device.activeReplica.entries('self/journal').length === 1);
    // The next key arrives as the store lands the save, before a task draws what it left.
    await writing.evaluate(() => {
      const transact = engine.store.transact;
      engine.store.transact = async (change, options) => {
        const landed = await transact(change, options);
        if (options?.readonly === true || window.drawnAtKey !== undefined) return landed;
        const editor = document.querySelector('textarea');
        window.drawnAtKey = editor.value;
        queueMicrotask(() => {
          Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(editor, `${editor.value} and more`);
          editor.dispatchEvent(new Event('input', { bubbles: true }));
        });
        return landed;
      };
    });
    await passStage(writing);
    await writing.waitForFunction(() => window.drawnAtKey !== undefined);
    await passStage(writing);
    await body(writing, 'Early words\n\nNew words and more');
    assert.deepEqual({ drawn: await writing.evaluate(() => window.drawnAtKey), queued: await queued(writing) },
      { drawn: 'New words', queued: [{ day: await today(writing), body: 'Early words\n\nNew words and more', over: '' }] });
  } finally { await context.close(); }
});

// What the journal holds of today's words: the page on the screen, how it is saved, and the seat it stands under.
function shown(page) {
  return page.evaluate(() => {
    const { state, account } = engine.getSnapshot();
    return { typed: document.querySelector('textarea').value, saved: document.querySelector('main').dataset.saveState, state, account };
  });
}

test('Chromium: words typed under an account go to no other until the next key, and those typed signed out are saved into the account another tab signs in', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-seat-elsewhere');
    const other = await open(context, 'journal-seat-elsewhere');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    const day = await today(page);
    await holdClock(page);
    await textbox.fill('Words of account A');
    await seat(other, { account: 'B', text: 'account B text' });
    await page.waitForFunction(() => engine.getSnapshot().account === 'B' && document.querySelector('main').dataset.saveState === 'accountChanged');
    await passStage(page);
    await page.waitForTimeout(500);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Words of account A', saved: 'accountChanged', state: 'bound', account: 'B', queued: [] });

    await textbox.fill('Words of account A, moved by hand');
    await passStage(page);
    await saves(page, 1);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Words of account A, moved by hand', saved: 'offline', state: 'bound', account: 'B',
      queued: [{ day, body: 'Words of account A, moved by hand', over: 'account text' }] });

    await other.evaluate(async () => { const { counted } = await engine.beginSignOut(); await engine.finishSignOut({ choice: 'keep', counted }); });
    await page.waitForFunction(() => engine.getSnapshot().state === 'anon');
    await textbox.fill('Early words');
    await seat(other, { account: 'C', text: 'account C text' });
    await saves(page, 2);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Early words', saved: 'offline', state: 'bound', account: 'C',
      queued: [{ day, body: 'Early words', over: '' }] });
  } finally { await context.close(); }
});

test('Chromium: a page left with words not saved yet asks first, saves them for whoever stays, and then lets go unasked', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-left-typing');
    const asked = [];
    page.on('dialog', async (dialog) => {
      asked.push(dialog.type());
      await dialog.dismiss();
    });
    const textbox = page.getByRole('textbox', { name: 'Body' });

    await textbox.fill('Words typed last');
    await page.close({ runBeforeUnload: true });
    await saves(page, 1);
    assert.deepEqual({ asked, typed: await textbox.inputValue() }, { asked: ['beforeunload'], typed: 'Words typed last' });

    await reopen(page, 'journal-left-typing');
    assert.deepEqual({ asked, typed: await textbox.inputValue() }, { asked: ['beforeunload'], typed: 'Words typed last' });
  } finally { await context.close(); }
});

test('Chromium: words the store refused outlive the room: the browser asks from another one, they come back with the journal, and a sign-out or a sign-in in any room saves them', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-room-left');
    const room = (name) => page.evaluate(async (name) => (await import('/journal-hook-fixture.js'))[name](), name);
    const asked = [];
    page.on('dialog', async (dialog) => {
      asked.push(dialog.type());
      await dialog.dismiss();
    });
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await holdClock(page);
    await page.evaluate(() => { window.saveRefusal = 'QuotaExceededError'; });
    await textbox.fill('Words kept in the tab');
    await passStage(page);
    await state(page, 'noRoom');

    await room('showAnotherRoom');
    await page.getByRole('heading', { name: 'Another room' }).waitFor();
    await page.close({ runBeforeUnload: true });
    await room('showJournal');
    await body(page, 'Words kept in the tab');
    assert.deepEqual({ asked, ...await shown(page), queued: await queued(page) },
      { asked: ['beforeunload'], typed: 'Words kept in the tab', saved: 'noRoom', state: 'bound', account: 'A', queued: [] });

    await room('showAnotherRoom');
    await page.evaluate(async () => {
      window.saveRefusal = null;
      const { journalRoutes } = await import('/src/products/journal/routes.js');
      await journalRoutes.sync.signOutBegins(engine);
    });
    const signedOut = await queued(page);

    // A seat that changes waits for what was typed a moment before.
    await room('showJournal');
    await textbox.fill('Words kept in the tab, and more');
    await room('showAnotherRoom');
    await page.evaluate(async () => {
      const { journalRoutes } = await import('/src/products/journal/routes.js');
      await journalRoutes.sync.seatWillChange(engine);
    });
    const day = await today(page);
    assert.deepEqual([signedOut, await queued(page)], [
      [{ day, body: 'Words kept in the tab', over: 'account text' }],
      [{ day, body: 'Words kept in the tab', over: 'account text' }, { day, body: 'Words kept in the tab, and more', over: 'Words kept in the tab' }],
    ]);
  } finally { await context.close(); }
});

test('Chromium: the line beside the day says why words are not saved, also as the person types on, nothing of words on their way, and a refusal at once', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-line');
    await page.route('**/journal/v1/echoes**', (route) => route.fulfill({ status: 200, json: { floorWaived: true, pages: [] } }));
    await page.evaluate(async () => { await (await import('/journal-hook-fixture.js')).showEchoCanvas(); });
    const line = page.locator('.journal-saved');
    const lit = (text) => page.waitForFunction((text) => (document.querySelector('.journal-saved.is-on')?.textContent ?? null) === text, text);
    const editor = page.locator('.journal-composer textarea');
    await editor.waitFor();
    assert.equal(await line.getAttribute('aria-hidden'), 'true');

    // The page's clock stands still, so words wait staged until the test lets the pause pass.
    await holdClock(page);
    await page.evaluate(() => { window.saveRefusal = 'QuotaExceededError'; });
    await editor.press('End');
    await editor.pressSequentially(' One');
    const onTheirWay = await line.getAttribute('aria-hidden');
    await passStage(page);
    await lit(' · not saved — no room on this device');
    await editor.pressSequentially(' two');
    const typedOn = await line.evaluate((note) => [note.textContent, note.getAttribute('aria-hidden')]);
    assert.deepEqual({ onTheirWay, typedOn }, { onTheirWay: 'true', typedOn: [' · not saved — no room on this device', 'false'] });

    await page.evaluate(() => { window.saveRefusal = null; });
    await passStage(page);
    await lit(' · offline · saved here');
    await editor.pressSequentially(' three');
    await lit(null);
    await passStage(page);
    await lit(' · offline · saved here');
    await page.clock.runFor(2200);
    await lit(null);

    await page.evaluate(() => engine.write(null, (device) => device.activeReplica.notices.push({ id: 'notice:refused/0', scope: 'self/journal', code: 'too-large', at: 0,
      content: { d: [] } }), ['self/journal']));
    await reopen(page, 'journal-line');
    await page.evaluate(async () => { await (await import('/journal-hook-fixture.js')).showEchoCanvas(); });
    await lit(' · kept here · not synced');
  } finally { await context.close(); }
});
