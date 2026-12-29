import test from 'node:test';
import assert from 'node:assert/strict';
import { STORE_VERSION } from '../../../src/platform/sync/store.js';
import { PageEditor } from '../../../src/products/journal/editor.js';
import { emptyPage, pagesOf, savePage, SCOPE } from '../../../src/products/journal/pages.js';
import { PageDocument } from '../../../src/products/journal/domain/page.js';
import { readDevice } from '../../platform/sync/device.js';
import { standIn } from '../../platform/sync/face.js';
import { until } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { Refusal } from '../../../../packages/api-contract/sync/reference/server/admit.js';
import { accountPage, openJournal, queuedPages } from './harness.mjs';

// One tab's editor over the web's engine, whose saves reach no server, with no room open: `type` changes the page the tab's
// screen would draw, and `told` is each thing the editor said, as `words · phase · failure · landed`.
class Tab {
  static async opens(t, { account = null } = {}) {
    const tab = new Tab();
    tab.today = '2026-10-01';
    tab.phone = await openJournal(t, { day: tab.today, account });
    tab.env = tab.phone.env;
    tab.engine = standIn(tab.phone.engine, ['refresh']);
    tab.env.transport.on('push', () => null);

    tab.window = new EventTarget();
    tab.document = Object.assign(new EventTarget(), { visibilityState: 'visible' });
    tab.dayWatchers = new Set();
    const watchDay = (onDay) => { tab.dayWatchers.add(onDay); return () => tab.dayWatchers.delete(onDay); };
    tab.editor = new PageEditor(tab.engine, { timers: tab.env.timers, window: tab.window, document: tab.document, watchDay });

    tab.told = [];
    tab.editor.subscribe(() => tab.told.push(tab.says()));
    return tab;
  }

  says() {
    const { writing, failure, landed } = this.editor.getSnapshot();
    return [writing ? `${writing.document.body} · ${writing.phase}` : 'nothing', failure ?? '-', landed].join(' · ');
  }

  // The page the screen draws: what is unsaved, else the store's.
  drawn() {
    const { writing } = this.editor.getSnapshot();
    const day = writing?.day ?? this.today;
    return writing ?? pagesOf(this.engine).find((page) => page.day === day) ?? emptyPage(day);
  }

  type(body, drawn = this.drawn()) {
    this.editor.type(body, drawn, { binding: this.engine.activeBinding(), state: this.engine.getSnapshot().state });
  }

  async pause() { await this.env.pass(600); }

  // Until every save the store answers is answered.
  async rests() { await this.env.pass(); }

  async signsIn(account, decisions = {}) {
    this.phone.account = account;
    this.env.transport.account = account;
    assert.equal((await signIn(this.engine, account, { decisions })).complete, true);
  }

  // The tab has no connection as the person signs out, so nothing is waited for.
  async signsOut() {
    this.env.connect(false);
    await this.engine.finishSignOut({ choice: 'keep' });
    this.env.connect(true);
    await this.rests();
  }

  turnsDay(today) {
    this.today = today;
    for (const onDay of [...this.dayWatchers]) onDay(today);
  }

  // The store refuses every write as `name` until it keeps them again, or has kept one and holds its word back until
  // `release()`.
  storeRefuses(name) { this.env.storage.on('readwrite', () => { throw new DOMException('test store', name); }); }
  storeKeeps() { this.env.storage.on('readwrite', null); }
  storeHangs() { this.release = this.env.storage.hold('readwrite').release; }

  // Whether the browser asks before this page goes.
  asksToLeave() {
    return !this.window.dispatchEvent(new Event('beforeunload', { cancelable: true }));
  }
  hides() {
    this.document.visibilityState = 'hidden';
    this.document.dispatchEvent(new Event('visibilitychange'));
  }

  // The page writes that wait to be sent.
  async queued() { return queuedPages(await this.env.device()); }

  // The account's page of a day arrives, `seq` its order among the account's.
  async lands(seq, text, { day = this.today, ...fields } = {}) {
    await this.phone.land(accountPage(day, seq, text, fields));
  }
}

test('a burst of typing is one save once it pauses, and nothing is said of it before a slow store answers', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  await tab.lands(1, 'Account text.');
  tab.storeHangs();
  tab.type('Account text. F');
  tab.type('Account text. First');
  await tab.pause();
  assert.deepEqual({ told: tab.told, asks: tab.asksToLeave() }, {
    told: ['Account text. F · staged · - · 0', 'Account text. First · staged · - · 0', 'Account text. First · sent · - · 0'],
    asks: true,
  });

  tab.release();
  await tab.rests();
  await tab.pause();
  assert.deepEqual({ told: tab.told.slice(3), asks: tab.asksToLeave(), queued: await tab.queued() }, {
    told: ['nothing · - · 1'], asks: false, queued: [{ day: '2026-10-01', body: 'Account text. First', over: 'Account text.' }],
  });
});

test('words a full store refused are not saved while the person types on, until a save lands with all of them', async (t) => {
  const tab = await Tab.opens(t);
  tab.storeRefuses('QuotaExceededError');
  tab.type('One.');
  await tab.pause();
  tab.type('One. Two.');
  await tab.pause();
  assert.deepEqual({ told: tab.told, asks: tab.asksToLeave() }, {
    told: ['One. · staged · - · 0', 'One. · sent · - · 0', 'One. · failed · noRoom · 0',
      'One. Two. · staged · noRoom · 0', 'One. Two. · sent · noRoom · 0', 'One. Two. · failed · noRoom · 0'],
    asks: true,
  });

  tab.storeKeeps();
  tab.type('One. Two. Three.');
  await tab.pause();
  assert.deepEqual({ told: tab.told.slice(6), asks: tab.asksToLeave(), queued: await tab.queued() }, {
    told: ['One. Two. Three. · staged · noRoom · 0', 'One. Two. Three. · sent · noRoom · 0', 'nothing · - · 1'],
    asks: false, queued: [{ day: '2026-10-01', body: 'One. Two. Three.', over: '' }],
  });
});

test('a save that fails under words typed since says so of them, and they are saved over the page the first were typed over', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  await tab.lands(1, 'Account text.');
  tab.storeRefuses('QuotaExceededError');
  tab.type('Account text. Late');
  tab.env.timers.advance(600);
  tab.type('Account text. Late words');
  await tab.rests();
  assert.equal(tab.says(), 'Account text. Late words · staged · noRoom · 0');

  tab.storeKeeps();
  await tab.pause();
  assert.deepEqual({ says: tab.says(), queued: await tab.queued() },
    { says: 'nothing · - · 1', queued: [{ day: '2026-10-01', body: 'Account text. Late words', over: 'Account text.' }] });
});

test('a save that fails says why: the store broke, the page is too long, a newer version closed the store', async (t) => {
  const tab = await Tab.opens(t);
  tab.storeRefuses('AbortError');
  tab.type('Words.');
  await tab.pause();
  const broken = tab.says();

  tab.storeKeeps();
  tab.type('é'.repeat(65_537));
  await tab.pause();
  const tooLong = tab.editor.getSnapshot().failure;

  tab.type('Shorter.');
  await tab.pause();
  const shorter = tab.says();

  const { env } = tab;
  await new Promise((resolve, reject) => {
    const newer = env.indexedDB.open(env.options.storeName.database(), STORE_VERSION + 1);
    newer.onsuccess = () => { newer.result.close(); resolve(); };
    newer.onerror = () => reject(newer.error);
  });
  await until(() => tab.engine.closed);
  tab.type('Shorter. Later.');
  await tab.pause();
  const kept = await readDevice({ ...env.options, storeVersion: STORE_VERSION + 1 });
  assert.deepEqual({ broken, tooLong, shorter, closed: tab.says(), queued: queuedPages(kept) }, {
    broken: 'Words. · failed · unsaved · 0', tooLong: 'tooLong', shorter: 'nothing · - · 1',
    closed: 'Shorter. Later. · failed · updated · 1', queued: [{ day: '2026-10-01', body: 'Shorter.', over: '' }],
  });
});

test('words are saved as the page hides and for whoever stays when it would go', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  tab.type('One. Two.');
  tab.hides();
  await tab.rests();
  tab.type('One. Two. Three.');
  const asks = tab.asksToLeave();
  await tab.rests();
  assert.deepEqual({ asks, says: tab.says(), queued: await tab.queued() }, { asks: true, says: 'nothing · - · 2', queued: [
    { day: '2026-10-01', body: 'One. Two.', over: '' },
    { day: '2026-10-01', body: 'One. Two. Three.', over: 'One. Two.' },
  ] });
});

// The room draws neither, so nothing a person sees would tell of one lost.
test('typing over a page that holds a mood and an energy writes neither, and leaves both on the page', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  await tab.lands(1, 'Account text.', { mood: 7, energy: 0 });
  tab.type('Account text. More.');
  await tab.pause();
  assert.deepEqual({ drawn: tab.drawn().document.fields(), queued: await tab.queued() }, {
    drawn: { body: 'Account text. More.', mood: 7, energy: 0, source: 'typed' },
    queued: [{ day: '2026-10-01', body: 'Account text. More.', over: 'Account text.' }],
  });
});

test('a key that comes after a save joined another tab\'s page, and before the screen drew it, stays beside its words', async (t) => {
  const tab = await Tab.opens(t);
  tab.type('New words');
  await savePage(tab.engine, { ...emptyPage(tab.today), document: new PageDocument({ body: 'Early words' }) });
  const drawn = tab.drawn();
  await tab.pause();
  const landed = tab.says();

  tab.type('New words and more', drawn);
  await tab.pause();
  assert.deepEqual({ landed, queued: await tab.queued() },
    { landed: 'nothing · - · 1', queued: [{ day: '2026-10-01', body: 'Early words\n\nNew words and more', over: '' }] });
});

test('typing after the page is typed back elsewhere leaves it typed, though the editor wrote over it spoken', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  await tab.lands(1, 'Typed.\n\nSpoken.', { source: 'spoken' });
  tab.storeRefuses('AbortError');
  tab.type('Typed.\n\nSpoken. More.');
  await tab.pause();

  tab.storeKeeps();
  await tab.lands(2, 'Typed.');
  tab.type('Typed. More.');
  await tab.pause();
  assert.deepEqual(await tab.queued(), [{ day: '2026-10-01', body: 'Typed. More.', over: 'Typed.\n\nSpoken.' }]);
});

test('a save stands though the notice it answers could not be taken back, and the day it was typed on ends without it', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  await tab.lands(1, 'Account text.');
  const { transport, storage } = tab.env;
  transport.product.check = () => { throw new Refusal('too-large'); };
  transport.on('push', null);
  const page = tab.drawn();
  await savePage(tab.engine, { ...page, document: new PageDocument({ ...page.document.fields(), mood: 9 }) });
  await tab.phone.send();
  transport.on('push', () => null);

  let written = 0;
  storage.on('commit', () => {
    written += 1;
    if (written === 2) throw new DOMException('test store', 'AbortError');
  });
  tab.type('Account text. Late.');
  await tab.pause();
  tab.turnsDay('2026-10-02');
  await tab.rests();
  const speaking = tab.phone.published(SCOPE).notices.filter(({ dismissed }) => !dismissed).map(({ code }) => code);
  assert.deepEqual({ speaking, says: tab.says(), drawn: tab.drawn().document.body, queued: await tab.queued() }, { speaking: ['too-large'], says: 'nothing · - · 1', drawn: '',
    queued: [{ day: '2026-10-01', body: 'Account text. Late.', over: 'Account text.', mood: 9 }] });
});

test('a day that ends takes the words waiting on it, those whose save failed and those typed on while one was under way', async (t) => {
  const waiting = await Tab.opens(t);
  waiting.type('Waiting.');
  waiting.turnsDay('2026-10-02');
  await waiting.rests();

  const failed = await Tab.opens(t);
  failed.storeRefuses('QuotaExceededError');
  failed.type('Failed.');
  await failed.pause();
  failed.storeKeeps();
  failed.turnsDay('2026-10-02');
  await failed.rests();

  const underWay = await Tab.opens(t, { account: 'A' });
  underWay.storeHangs();
  underWay.type('Late');
  await underWay.pause();
  underWay.turnsDay('2026-10-02');
  underWay.type('Late words');
  underWay.release();
  await underWay.pause();

  assert.deepEqual(await Promise.all([waiting, failed, underWay].map(async (tab) => ({ drawn: tab.drawn().day, queued: await tab.queued() }))), [
    { drawn: '2026-10-02', queued: [{ day: '2026-10-01', body: 'Waiting.', over: '' }] },
    { drawn: '2026-10-02', queued: [{ day: '2026-10-01', body: 'Failed.', over: '' }] },
    { drawn: '2026-10-02', queued: [{ day: '2026-10-01', body: 'Late', over: '' }, { day: '2026-10-01', body: 'Late words', over: 'Late' }] },
  ]);
});

test('a page too long stands on its own day, tried once as the day ends, until it is shorter', async (t) => {
  const tab = await Tab.opens(t);
  tab.type('x'.repeat(131_073));
  await tab.pause();
  tab.turnsDay('2026-10-02');
  await tab.rests();
  tab.turnsDay('2026-10-02');
  await tab.rests();
  const { writing, failure } = tab.editor.getSnapshot();
  assert.deepEqual({ day: writing.day, phase: writing.phase, failure, saves: tab.told.filter((said) => said.includes('· sent ·')).length },
    { day: '2026-10-01', phase: 'failed', failure: 'tooLong', saves: 2 });

  tab.type('Shorter.');
  await tab.pause();
  assert.deepEqual({ drawn: tab.drawn().day, queued: await tab.queued() }, { drawn: '2026-10-02', queued: [{ day: '2026-10-01', body: 'Shorter.', over: '' }] });
});

test('words typed signed out go on to the account that signs in by themselves, once, with those typed as it did', async (t) => {
  const waiting = await Tab.opens(t);
  waiting.type('One.');
  await waiting.pause();
  waiting.type('One. Two.');
  await waiting.signsIn('A', { journal: 'add' });
  await waiting.rests();

  // The refused save waits as it reads where the seat went, and the person types on.
  const typedOn = await Tab.opens(t);
  typedOn.type('One.');
  const { refresh } = typedOn.engine;
  let answer;
  const answered = new Promise((resolve) => { answer = resolve; });
  typedOn.engine.refresh = async (options) => {
    if (!options) await answered;
    return refresh(options);
  };
  await typedOn.signsIn('A');
  await typedOn.rests();
  typedOn.type('One. Two.');
  answer();
  await typedOn.pause();

  assert.deepEqual(await Promise.all([waiting, typedOn].map(async (tab) => ({ says: tab.says(), called: tab.told.filter((said) => said.includes('accountChanged')), queued: await tab.queued() }))), [
    { says: 'nothing · - · 2', called: [], queued: [{ day: '2026-10-01', body: 'One.', over: '' }, { day: '2026-10-01', body: 'One. Two.', over: 'One.' }] },
    { says: 'nothing · - · 1', called: [], queued: [{ day: '2026-10-01', body: 'One. Two.', over: '' }] },
  ]);
});

test('words of one account land in no other by themselves, past midnight and a sign-out too, and go to the one that stands with the person\'s next change', async (t) => {
  const tab = await Tab.opens(t, { account: 'A' });
  tab.type('Saved under A.');
  await tab.pause();
  tab.type('Saved under A. Not saved.');
  await tab.signsOut();
  const signedOut = tab.says();

  tab.turnsDay('2026-10-02');
  await tab.signsIn('B');
  await tab.pause();
  const settled = await tab.editor.settle();
  assert.deepEqual({ signedOut, underB: tab.says(), settled, asks: tab.asksToLeave(), queued: await tab.queued() }, {
    signedOut: 'Saved under A. Not saved. · failed · accountChanged · 1', underB: 'Saved under A. Not saved. · failed · accountChanged · 1',
    settled: false, asks: true, queued: [],
  });

  tab.type('Saved under A. Not saved. By hand.');
  await tab.pause();
  assert.deepEqual({ says: tab.says(), queued: await tab.queued() },
    { says: 'nothing · - · 2', queued: [{ day: '2026-10-01', body: 'Saved under A. Not saved. By hand.', over: 'Saved under A.' }] });
});

test('settling saves the words waiting, tries a failed save once more, and says when a page is still not saved', async (t) => {
  const tab = await Tab.opens(t);
  const nothing = await tab.editor.settle();
  tab.type('One.');
  const waiting = await tab.editor.settle();

  tab.storeRefuses('QuotaExceededError');
  tab.type('One. Two.');
  const refused = await tab.editor.settle();
  tab.storeKeeps();
  const again = await tab.editor.settle();

  tab.type('x'.repeat(131_073));
  const tooLong = [await tab.editor.settle(), await tab.editor.settle()];
  assert.deepEqual({ nothing, waiting, refused, again, tooLong, queued: await tab.queued() },
    { nothing: true, waiting: true, refused: false, again: true, tooLong: [false, false], queued: [{ day: '2026-10-01', body: 'One. Two.', over: '' }] });
});
