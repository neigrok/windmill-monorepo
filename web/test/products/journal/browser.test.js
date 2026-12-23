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
        f: { mood: [null, '1:0:srv'], energy: [null, '1:0:srv'], source: ['typed', '1:0:srv'] },
        x: { body: { text, rev: 1, merged: false } } });
    }, ['self/journal']);
  }, { account, text, day });
}

// The page writes that wait to be sent, oldest first: the day, the words with the text they were typed over, and the answers.
function queued(page) {
  return page.evaluate(() => engine.device.activeReplica.entries('self/journal').flatMap(({ intent, baseTexts }) => intent.d
    .filter(({ t }) => t === 'page')
    .map(({ id, f = {}, x }) => ({ day: id, ...(x && { body: x.body.text, over: Object.values(baseTexts)[0] }),
      ...Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value])) }))));
}
const state = (page, expected) => page.waitForFunction((expected) => document.querySelector('main').dataset.saveState === expected, expected);
// How many saves have been answered, kept or not.
const saves = (page, count) => page.waitForFunction((count) => Number(document.querySelector('main').dataset.saveTick) === count, count);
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
// The next save reaches the store and is answered when the test says so (`releaseSave`).
const holdNextSave = (page) => page.evaluate(() => {
  const commit = engine.commit.bind(engine);
  engine.commit = async (...args) => {
    engine.commit = commit;
    const result = await commit(...args);
    return new Promise((resolve) => { window.releaseSave = () => resolve(result); });
  };
});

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
    await saves(first, 1);
    await body(second, 'tab one original');
    await second.getByRole('textbox', { name: 'Body' }).fill('tab two newer prose');
    await body(first, 'tab two newer prose');
    await first.getByRole('button', { name: 'Mood', exact: true }).click();
    await saves(first, 2);
    await body(second, 'tab two newer prose');
    assert.equal(await first.getByRole('textbox', { name: 'Body' }).inputValue(), 'tab two newer prose');
    await second.getByRole('textbox', { name: 'Body' }).fill('tab two newest prose');
    await body(first, 'tab two newest prose');
    await first.getByRole('button', { name: 'Energy', exact: true }).click();
    await saves(first, 3);
    await body(second, 'tab two newest prose');
    await second.waitForFunction(() => document.querySelector('output').textContent === '[4,7]');
    const day = await today(first);
    assert.deepEqual(await queued(first), [
      { day, body: 'tab one original', over: 'account text' },
      { day, body: 'tab two newer prose', over: 'tab one original' },
      { day, mood: 4 },
      { day, body: 'tab two newest prose', over: 'tab two newer prose' },
      { day, energy: 7 },
    ]);
  } finally { await context.close(); }
});

test('Chromium: a page too long to save stands on the screen alone, and a shorter one is saved over the page it was typed over', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-too-long');
    const pasted = 'é'.repeat(65537);
    await page.getByRole('textbox', { name: 'Body' }).fill(pasted);
    await state(page, 'tooLong');
    await body(page, pasted);
    assert.deepEqual(await queued(page), []);
    await page.getByRole('textbox', { name: 'Body' }).fill('shorter writing');
    await saves(page, 2);
    await state(page, 'offline');
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'shorter writing', over: 'account text' }]);
    await reopen(page, 'journal-too-long');
    await body(page, 'shorter writing');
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
    assert.equal(await page.getByRole('status', { name: 'Scores' }).textContent(), '[9,null]');

    await page.getByRole('textbox', { name: 'Body' }).fill('account text\n\nfewer words');
    await saves(page, 1);
    await state(page, 'offline');
    await body(page, 'account text\n\nfewer words');
    assert.deepEqual(await queued(page), [{ day, body: 'account text\n\nfewer words', over: 'account text', mood: 9 }]);
  } finally { await context.close(); }
});

test('Chromium: notice cleanup failure after a durable save does not carry the page across midnight', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-notice-cleanup-midnight', '2026-10-01T23:59:00Z');
    await page.evaluate(async () => {
      await engine.write(null, (device) => device.activeReplica.notices.push({ id: 'notice:refused/0', scope: 'self/journal', code: 'too-large', at: 0,
        content: { d: [{ t: 'page', id: '2026-10-01', f: { mood: [9, '2:0:a'] } }] } }), ['self/journal']);
      const transact = engine.store.transact.bind(engine.store);
      engine.store.transact = (change, options) => transact((device) => {
        const result = change(device);
        if (options?.readonly !== true && !window.noticeCleanupAborted && device.activeReplica.notices[0].dismissed) {
          window.noticeCleanupAborted = true;
          throw new DOMException('journal test abort during notice cleanup', 'AbortError');
        }
        return result;
      }, options);
    });
    await page.getByRole('textbox', { name: 'Body' }).fill('saved before midnight');
    await saves(page, 1);
    assert.equal(await page.evaluate(() => window.noticeCleanupAborted), true);

    await passMidnight(page);
    await page.waitForFunction(() => document.querySelector('main').dataset.day === '2026-10-02');
    await body(page, '');
    assert.deepEqual(await queued(page), [{ day: '2026-10-01', body: 'saved before midnight', over: 'account text', mood: 9 }]);
    const history = JSON.parse(await page.getByRole('status', { name: 'History' }).textContent());
    assert.deepEqual(history, [{ day: '2026-10-01', body: 'saved before midnight', mood: 9, energy: null, source: 'typed' }]);
  } finally { await context.close(); }
});

test('Chromium: a transaction abort after the save decision keeps the latest editor input for retry', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-save-abort');
    await page.evaluate(() => { window.abortJournalSave = true; });
    await page.getByRole('textbox', { name: 'Body' }).fill('latest words after an aborted transaction');
    await state(page, 'unsaved');
    await body(page, 'latest words after an aborted transaction');
    assert.deepEqual(await queued(page), []);
    await page.getByRole('button', { name: 'Mood', exact: true }).click();
    await saves(page, 2);
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'latest words after an aborted transaction', over: 'account text', mood: 4 }]);
    await reopen(page, 'journal-save-abort');
    await body(page, 'latest words after an aborted transaction');
    assert.equal(await page.getByRole('status', { name: 'Scores' }).textContent(), '[4,null]');
  } finally { await context.close(); }
});

// The editor's writing over a spoken page stays unsaved while another surface puts the page back to typed, as Talk's Undo
// does; the person's next typing says nothing of how the page came, so it stays typed.
test('Chromium: typing after the page is typed back elsewhere leaves it typed, though the editor wrote over it spoken', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-typed-back');
    const pull = (seq, text, source) => page.evaluate(async ({ seq, text, source }) => {
      const { localDay } = await import('/src/products/journal/localDay.js');
      await engine.write(null, (device) => device.activeReplica.putConfirmed('self/journal', {
        t: 'page', id: localDay(), seq, rc: 1, ru: seq,
        f: { mood: [0, `${seq}:0:srv`], energy: [null, `${seq}:0:srv`], source: [source, `${seq}:0:srv`] },
        x: { body: { text, rev: seq, merged: false } },
      }), ['self/journal']);
    }, { seq, text, source });
    await pull(2, 'account text\n\nspoken words', 'spoken');
    await body(page, 'account text\n\nspoken words');
    await page.evaluate(() => { window.abortJournalSave = true; });
    await page.getByRole('button', { name: 'Mood', exact: true }).click();
    await state(page, 'unsaved');
    await pull(3, 'account text', 'typed');
    await page.getByRole('textbox', { name: 'Body' }).fill('account text, typed');
    await saves(page, 2);
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'account text, typed', over: 'account text\n\nspoken words', mood: 4 }]);
  } finally { await context.close(); }
});

test('Chromium: midnight settles unsaved words on the day they were typed, then opens the next day\'s page', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-unsaved', '2026-10-01T23:59:00Z');
    await seat(page, { account: 'A', day: '2026-10-02', text: 'next day account prose' });
    await page.evaluate(() => { window.abortJournalSave = true; });
    await page.getByRole('textbox', { name: 'Body' }).fill('late unsaved writing');
    await state(page, 'unsaved');

    await passMidnight(page);
    await saves(page, 2);
    await body(page, 'next day account prose');
    assert.deepEqual(await queued(page), [{ day: '2026-10-01', body: 'late unsaved writing', over: 'account text' }]);
    const history = JSON.parse(await page.getByRole('status', { name: 'History' }).textContent());
    assert.deepEqual(history.map((entry) => [entry.day, entry.body]), [['2026-10-01', 'late unsaved writing']]);
  } finally { await context.close(); }
});

test('Chromium: a page too long at midnight stays on the screen on its own day until it is shorter', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-too-long', '2026-10-01T23:59:00Z');
    const pasted = 'x'.repeat(131073);
    await page.getByRole('textbox', { name: 'Body' }).fill(pasted);
    await state(page, 'tooLong');
    await passMidnight(page);
    await saves(page, 2);
    await body(page, pasted);
    assert.equal(await page.evaluate(() => document.querySelector('main').dataset.day), '2026-10-01');

    await page.getByRole('textbox', { name: 'Body' }).fill('shorter after midnight');
    await page.waitForFunction(() => document.querySelector('main').dataset.day === '2026-10-02');
    await body(page, '');
    assert.deepEqual(await queued(page), [{ day: '2026-10-01', body: 'shorter after midnight', over: 'account text' }]);
  } finally { await context.close(); }
});

test('Chromium: words typed on after midnight, their save before it still on its way, go to the day they began on, and then the new day opens', async () => {
  await ready;
  const context = await browser.newContext({ timezoneId: 'UTC' });
  try {
    const page = await open(context, 'journal-midnight-in-flight', '2026-10-01T23:59:00Z');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await seat(page, { account: 'A', day: '2026-10-02', text: 'today text' });
    await holdNextSave(page);
    await textbox.fill('Late words');
    await page.waitForFunction(() => typeof window.releaseSave === 'function');

    await passMidnight(page);
    await textbox.fill('Late words,');
    await textbox.fill('Late words, and more');
    await body(page, 'Late words, and more');
    await page.evaluate(() => window.releaseSave());
    await saves(page, 2);
    await body(page, 'today text');
    assert.deepEqual(await queued(page), [
      { day: '2026-10-01', body: 'Late words', over: 'account text' },
      { day: '2026-10-01', body: 'Late words, and more', over: 'Late words' },
    ]);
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
    assert.deepEqual({ tick: await page.evaluate(() => document.querySelector('main').dataset.saveTick), queued: await queued(page) },
      { tick: '1', queued: [{ day: '2026-10-01', body: 'staged late words', over: 'account text' }] });
  } finally { await context.close(); }
});

test('Chromium: a typed burst commits once, 600 ms after the last keystroke, with the final text', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-typing-paced');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await textbox.fill('');
    await textbox.pressSequentially('twelve keys.');
    assert.equal(await textbox.inputValue(), 'twelve keys.');
    await saves(page, 1);
    await page.waitForTimeout(800);
    await saves(page, 1);
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'twelve keys.', over: 'account text' }]);
  } finally { await context.close(); }
});

test('Chromium: a mood change sends the staged body at once, in one commit with the mood', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-mood-flushes');
    await page.getByRole('textbox', { name: 'Body' }).fill('staged words');
    await page.getByRole('button', { name: 'Mood', exact: true }).click();
    await saves(page, 1);
    await page.waitForTimeout(800);
    await saves(page, 1);
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'staged words', over: 'account text', mood: 4 }]);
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
      while (count() === 0 && performance.now() - start < 5000) await new Promise((resolve) => setTimeout(resolve, 5));
      return { before, elapsed: performance.now() - start };
    });
    assert.equal(hidden.before, 0);
    assert.ok(hidden.elapsed < 600, `flushed after ${hidden.elapsed} ms`);
    await saves(page, 1);
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'words before the tab hides', over: 'account text' }]);
  } finally { await context.close(); }
});

test('Chromium: unmounting the editor sends the staged body', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-unmount-flushes');
    await page.getByRole('textbox', { name: 'Body' }).fill('words before the editor leaves');
    await page.evaluate(async () => (await import('/journal-hook-fixture.js')).unmountEditor());
    await page.waitForFunction(() => engine.device.activeReplica.entries('self/journal').length === 1);
    await page.waitForTimeout(800);
    assert.deepEqual(await queued(page), [{ day: await today(page), body: 'words before the editor leaves', over: 'account text' }]);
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
    // Both tabs' clocks stand still, and a mood sends the other's words at once.
    await other.getByRole('textbox', { name: 'Body' }).fill('Early words');
    await other.getByRole('button', { name: 'Mood', exact: true }).click();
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
      { drawn: 'New words', queued: [{ day: await today(writing), body: 'Early words\n\nNew words and more', over: '', mood: 4 }] });
  } finally { await context.close(); }
});

// What the journal holds of today's words: the page on the screen, how it is saved, and the seat it stands under.
function shown(page) {
  return page.evaluate(() => {
    const { state, account } = engine.getSnapshot();
    return { typed: document.querySelector('textarea').value, saved: document.querySelector('main').dataset.saveState, state, account };
  });
}

test('Chromium: words a sign-in overtakes before their save, and those typed on meanwhile, are saved by themselves under the account, once', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-seat-overtakes', null, { signedOut: true });
    const textbox = page.getByRole('textbox', { name: 'Body' });
    const day = await today(page);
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
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'first words, and more!', saved: 'offline', state: 'bound', account: 'A',
      queued: [{ day, body: 'first words', over: '' }, { day, body: 'first words, and more!', over: 'first words' }] });

    await textbox.fill('first words, and more again');
    await page.evaluate(async () => { const { counted } = await engine.beginSignOut(); await engine.finishSignOut({ choice: 'keep', counted }); });
    await page.waitForFunction(() => engine.getSnapshot().state === 'anon' && document.querySelector('main').dataset.saveState === 'unsaved');
    await passStage(page);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'first words, and more again', saved: 'unsaved', state: 'anon', account: null, queued: [] });

    // Only what was unsaved joins the seat that stands; the words saved before it stay the account's alone.
    await textbox.fill('first words, and more again, by hand');
    await passStage(page);
    await body(page, 'more again, by hand');
    assert.deepEqual(await queued(page), [{ day, body: 'more again, by hand', over: '' }]);
  } finally { await context.close(); }
});

test('Chromium: a seat that changes in the page\'s own tab waits for what was typed a moment before, and saves it under the seat it was typed under', async () => {
  await ready;
  const context = await browser.newContext();
  try {
    const page = await open(context, 'journal-seat-own-tab');
    const textbox = page.getByRole('textbox', { name: 'Body' });
    await holdClock(page);
    await textbox.fill('Words of account A');
    await page.evaluate(async () => {
      const { journalRoutes } = await import('/src/products/journal/routes.js');
      await journalRoutes.sync.seatWillChange(engine);
    });

    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Words of account A', saved: 'offline', state: 'bound', account: 'A',
      queued: [{ day: await today(page), body: 'Words of account A', over: 'account text' }] });
  } finally { await context.close(); }
});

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
    await page.waitForFunction(() => engine.getSnapshot().account === 'B' && document.querySelector('main').dataset.saveState === 'unsaved');
    await passStage(page);
    await page.waitForTimeout(500);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Words of account A', saved: 'unsaved', state: 'bound', account: 'B', queued: [] });

    await textbox.fill('Words of account A, moved by hand');
    await passStage(page);
    await saves(page, 2);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Words of account A, moved by hand', saved: 'offline', state: 'bound', account: 'B',
      queued: [{ day, body: 'Words of account A, moved by hand', over: 'account text' }] });

    await other.evaluate(async () => { const { counted } = await engine.beginSignOut(); await engine.finishSignOut({ choice: 'keep', counted }); });
    await page.waitForFunction(() => engine.getSnapshot().state === 'anon');
    await textbox.fill('Early words');
    await seat(other, { account: 'C', text: 'account C text' });
    await saves(page, 3);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Early words', saved: 'offline', state: 'bound', account: 'C',
      queued: [{ day, body: 'Early words', over: '' }] });
  } finally { await context.close(); }
});

test('Chromium: words typed under one account wait past midnight on their own day until the person types on under another', async () => {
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
    await page.waitForTimeout(300);
    assert.deepEqual({ ...await shown(page), queued: await queued(page) }, { typed: 'Words of account A', saved: 'unsaved', state: 'bound', account: 'B', queued: [] });

    await textbox.fill('Words of account A, moved by hand');
    await passStage(page);
    await body(page, 'account B text');
    assert.deepEqual(await queued(page), [{ day: '2026-10-01', body: 'Words of account A, moved by hand', over: 'account text' }]);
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
