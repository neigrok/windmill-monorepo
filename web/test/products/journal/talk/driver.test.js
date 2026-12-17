// The browser's Talk driver over played parts: a page store, the AI client's live door, the microphone, the day's lock and the
// screen's wake, on a clock the test moves. The journal domain's own Talk decides; these hold what the driver carries out around it.

import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import test from 'node:test';
import { ReplicaChanged } from '../../../../src/platform/sync/engine.js';
import { PageDocument } from '../../../../src/products/journal/domain/page.js';
import { HeldPage } from '../../../../src/products/journal/domain/talkWriting.js';
import { TalkAccess, TalkRefusal, TalkTelemetry } from '../../../../src/products/journal/talk/access.js';
import { MicrophoneCapture } from '../../../../src/products/journal/talk/capture.js';
import { TabLock, TalkDriver } from '../../../../src/products/journal/talk/driver.js';
import { TalkStanding } from '../../../../src/products/journal/talk/standing.js';

const settled = async () => { for (let turn = 0; turn < 6; turn++) await new Promise((resolve) => setImmediate(resolve)); };

class PlayedClock {
  constructor() { this.at = 0; this.timers = []; }
  now() { return this.at; }
  setTimeout(callback, ms) { const timer = { due: this.at + ms, callback }; this.timers.push(timer); return timer; }
  clearTimeout(timer) { this.timers = this.timers.filter((other) => other !== timer); }
  async advance(ms) {
    const until = this.at + ms;
    for (let due = this.next(until); due; due = this.next(until)) {
      this.at = due.due;
      this.clearTimeout(due);
      due.callback();
      await settled();
    }
    this.at = until;
    await settled();
  }
  next(until) { return this.timers.filter((timer) => timer.due <= until).sort((a, b) => a.due - b.due)[0] ?? null; }
}

// Today's page and the mark as a store holds them, each save run as the journal's write would: a guard that no longer holds
// writes nothing.
class PageStore {
  constructor(clock, body) {
    this.clock = clock;
    this.page = new PageDocument({ body });
    this.mark = null;
    this.account = 'account-a';
    this.bound = 'binding-a';
    this.refusing = false;
    // Whether the journal's scope has been pulled whole since the page loaded.
    this.whole = true;
  }

  session() { return this.account === null ? null : { account: this.account, paused: false }; }
  binding() { return this.bound; }
  get text() { return this.page.body; }

  read(binding) {
    if (binding !== this.bound) throw new ReplicaChanged();
    return { at: Date.UTC(2026, 11, 6, 12) + Math.floor(this.clock.now()), held: new HeldPage(this.page, this.mark), whole: this.whole };
  }

  async run(save, binding) {
    if (binding !== this.bound) throw new ReplicaChanged();
    if (this.refusing) return { kind: 'refused', refusal: { kind: 'tooLarge' } };
    if (!save.admits(new HeldPage(this.page, null))) return { kind: 'unchanged' };
    if (save.body !== null) this.page = new PageDocument({ body: save.body, source: save.source });
    this.mark = save.mark;
    return { kind: 'committed' };
  }
}

class PlayedConnection {
  constructor() { this.sent = []; this.messages = []; this.waiting = null; this.closed = false; }
  send(bytes) { this.sent.push(bytes.length); }
  commit() { this.sent.push('commit'); }
  end() { this.sent.push('end'); }
  close() { this.closed = true; this.say({ type: 'lost', loss: 'cancelled' }); }
  say(message) {
    if (this.waiting === null) return this.messages.push(message);
    const waiting = this.waiting;
    this.waiting = null;
    return waiting(message);
  }
  next() {
    if (this.messages.length > 0) return Promise.resolve(this.messages.shift());
    return new Promise((resolve) => { this.waiting = resolve; });
  }
}

class PlayedClient {
  constructor() { this.doors = []; this.reads = []; this.cleared = 0; }
  openLive({ callId, use, version, label }) {
    return new Promise((answer) => this.doors.push({ callId, use: `${use}/${version}/${label}`, answer }));
  }
  liveResult({ callId }) { return new Promise((answer) => this.reads.push({ callId, answer })); }
  clearPass() { this.cleared += 1; }
  forgetPass() {}
  // The last door opened, answered as started, with its connection.
  start() {
    const connection = new PlayedConnection();
    this.doors.at(-1).answer({ kind: 'started', connection });
    return connection;
  }
}

class PlayedCapture {
  constructor() { this.answer = null; this.listener = null; this.prepared = 0; this.acquired = 0; this.released = 0; this.open = false; }
  prepare() { this.prepared += 1; }
  async acquire() { this.acquired += 1; this.open = this.answer === null; return this.answer; }
  listen(listener) { this.listener = listener; }
  release() { this.listener = null; this.released += 1; this.open = false; }
  frames(energy, count) { for (let frame = 0; frame < count; frame++) this.listener?.({ kind: 'frame', bytes: new Uint8Array(4_800), energy }); }
  stop(stop) { this.listener?.({ kind: 'stopped', stop }); }
}

// §4's check as played: the row it answers, or one a test answers when it likes; whether a press opens quick by this browser's
// standing; and the standings it kept.
class PlayedAccess {
  constructor(refusal = null, { quick = false } = {}) {
    this.refusal = refusal;
    this.quick = quick;
    this.checks = 0;
    this.kept = [];
    this.standing = { keep: (account, opensQuick) => this.kept.push([account, opensQuick]) };
  }
  opensQuick() { return this.quick; }
  check() {
    this.checks += 1;
    return typeof this.refusal === 'function' ? this.refusal() : Promise.resolve(this.refusal);
  }
}

// Whether Talk is on, as the page's answers hold it; the shell's ask turns it on.
class PlayedAnswers {
  constructor(talk) {
    this.talk = talk;
  }
  asksAt(use) { return use === 'press-talk' && this.talk !== 'on' ? { feature: 'talk', kind: 'ask' } : null; }
  async settled() {}
  async ask() {
    this.talk = 'on';
    return true;
  }
}

function talking({ body = 'Up early.', refusal = null, quick = false, talk = 'on' } = {}) {
  const clock = new PlayedClock();
  const store = new PageStore(clock, body);
  const client = new PlayedClient();
  const capture = new PlayedCapture();
  const events = [];
  const failures = [];
  const telemetry = new TalkTelemetry({ event: (name, properties) => events.push([name, properties]),
    report: (operation, tags) => failures.push([operation, tags]) });
  const tabs = { held: 0, released: 0, free: true, async hold() { this.held += 1; return this.free; }, release() { this.released += 1; } };
  const awake = { kept: [], keep(kept) { this.kept.push(kept); } };
  let minted = 0;
  const driver = new TalkDriver({ store, client, telemetry, capture, tabs, awake, clock,
    access: new PlayedAccess(refusal, { quick }), aiServices: new PlayedAnswers(talk), mint: () => `call-${++minted}-aaaaaaaaaaaaaaa`, offsetSeconds: () => 0 });
  const room = { settles: 0, began: 0, saved: true, async settle() { this.settles += 1; return this.saved; }, takeBegan() { this.began += 1; } };
  driver.attach(room);
  return { clock, store, client, capture, events, failures, tabs, awake, driver, room };
}

const named = (events, name) => events.filter(([event]) => event === name).map(([, properties]) => properties);

test('a press that finds Talk off opens no take and no microphone and asks to turn it on; after Turn on the next press is the first take', async () => {
  const { capture, client, driver, events, tabs } = talking({ talk: 'off' });
  driver.press();
  await settled();
  const off = driver.getSnapshot();
  const found = { asks: off.asksToTurnOn, phase: off.phase, refusal: off.refusal, band: off.band, checking: off.checking, acquired: capture.acquired,
    held: tabs.held, doors: client.doors.length, events: events.map(([name]) => name) };

  assert.equal(await driver.askToTurnOn(), true);
  const asked = driver.getSnapshot().asksToTurnOn;
  driver.press();
  await settled();
  assert.deepEqual({ found, asked, acquired: capture.acquired, phase: driver.getSnapshot().phase, doors: client.doors.map((door) => door.use) }, {
    found: { asks: true, phase: null, refusal: null, band: null, checking: false, acquired: 0, held: 0, doors: 0, events: [] },
    asked: false, acquired: 1, phase: 'connecting', doors: ['journal.talk/1/talk'],
  });
});

test('a press this browser would open quick opens nothing at the touch while Talk is unasked, and asks', async () => {
  const { capture, client, driver } = talking({ quick: true, talk: 'unasked' });

  driver.press({ touched: true });
  await settled();

  const pressed = driver.getSnapshot();
  assert.deepEqual({ asks: pressed.asksToTurnOn, phase: pressed.phase, microphoneOpen: pressed.microphoneOpen, acquired: capture.acquired,
    doors: client.doors.length }, { asks: true, phase: null, microphoneOpen: false, acquired: 0, doors: 0 });
});

test('a take writes what is said on today’s page as it settles, Stop ends it, and Undo takes it back', async () => {
  const { clock, store, client, capture, events, tabs, awake, driver, room } = talking();
  driver.press();
  await settled();
  assert.deepEqual([room.settles, capture.prepared, capture.acquired, tabs.held, room.began], [1, 1, 1, 1, 1]);
  assert.deepEqual(client.doors.map((door) => door.use), ['journal.talk/1/talk']);
  assert.equal(driver.getSnapshot().phase, 'connecting');

  await clock.advance(700);
  const connection = client.start();
  await settled();
  const listening = driver.getSnapshot();
  assert.deepEqual([listening.phase, listening.microphoneOpen, listening.listeningSince - Date.UTC(2026, 11, 6, 12), listening.trace],
    ['listening', true, 700, []]);
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  await settled();
  assert.deepEqual(connection.sent, [...Array(17).fill(4_800), 'commit']);
  assert.deepEqual(driver.getSnapshot().trace, [...Array(10).fill(1_000_000), ...Array(7).fill(0)]);

  connection.say({ type: 'text', turn: 1, delta: 'Walked to the river' });
  await settled();
  assert.deepEqual({ ...driver.getSnapshot().page }, { text: 'Up early.\n\nWalked to the river', unsettled: [[11, 30]], passage: [11, 30] });
  assert.equal(store.text, 'Up early.');
  connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  assert.equal(store.text, 'Up early.\n\nWalked to the river.');

  await clock.advance(1_000);
  driver.end();
  await settled();
  assert.equal(driver.getSnapshot().phase, 'ending');
  assert.deepEqual(connection.sent.slice(-2), ['commit', 'end']);
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  const ended = driver.getSnapshot();
  assert.deepEqual([ended.phase, ended.ended.end.cause, ended.ended.started, ended.offersUndo, ended.band, ended.microphoneOpen, ended.trace],
    ['ended', 'person', true, true, { day: '2026-12-06' }, false, []]);
  assert.deepEqual([awake.kept, tabs.released, capture.listener, store.mark], [[true, false], 1, null, null]);

  await driver.undo();
  await settled();
  assert.equal(store.text, 'Up early.');
  assert.deepEqual([driver.getSnapshot().undone, driver.getSnapshot().band], [true, null]);
  assert.deepEqual(events.map(([name]) => name), ['journal_talk_started', 'journal_talk_ended', 'journal_talk_undone']);
  assert.deepEqual(named(events, 'journal_talk_started'), [{ open: 'slow', wait: '0.5-1' }]);
  assert.deepEqual(named(events, 'journal_talk_ended'), [{ pressed: 'tap', open: 'slow', cause: 'person', bridges: '0', reads_failed: '0', turns: '1',
    commits: '1', seconds: '0-10' }]);
  assert.deepEqual(named(events, 'journal_talk_undone'), [{ outcome: 'removed' }]);
});

test('a take stamps its steps in whole milliseconds, however finely the browser’s clock divides them', async () => {
  const { clock, store, client, capture, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  await clock.advance(1_234.567);
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  await clock.advance(0.5);
  driver.end();
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  assert.deepEqual([store.text, driver.getSnapshot().phase], ['Up early.\n\nWalked to the river.', 'ended']);
});

test('a refusal of the check is published with its day and opens neither the microphone nor a door', async () => {
  const { capture, client, tabs, driver } = talking({ refusal: new TalkRefusal('noWindmillOne') });
  driver.press();
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.refusal.reason, snapshot.checking, snapshot.phase], ['noWindmillOne', false, null]);
  assert.match(snapshot.band.day, /^\d{4}-\d{2}-\d{2}$/);
  assert.deepEqual([capture.acquired, client.doors.length, tabs.held], [0, 0, 0]);
});

test('the browser’s answer on the microphone is the band’s row, told before the take, and the lock is never taken', async () => {
  for (const answer of ['microphone', 'noMicrophone', 'microphoneInUse', 'needsPress', 'unsupported']) {
    const { capture, client, tabs, events, driver } = talking();
    capture.answer = answer;
    driver.press();
    await settled();
    assert.equal(driver.getSnapshot().refusal.reason, answer);
    assert.deepEqual(named(events, 'journal_talk_refused'), [{ reason: answer, phase: 'before', open: 'slow' }]);
    assert.deepEqual([client.doors.length, tabs.held, capture.released > 0], [0, 0, true]);
  }
});

test('a press another tab’s take holds the day against is busy, and the tab lets go of nothing it did not take', async () => {
  const { tabs, client, driver } = talking();
  tabs.free = false;
  driver.press();
  await settled();
  assert.deepEqual([driver.getSnapshot().refusal.reason, client.doors.length, tabs.released], ['busy', 0, 0]);
});

test('a room whose typing did not save opens no take', async () => {
  const { room, client, capture, driver } = talking();
  room.saved = false;
  driver.press();
  await settled();
  assert.deepEqual([client.doors.length, capture.acquired, driver.getSnapshot().phase], [0, 0, null]);
});

test('a hidden tab ends the take, and no audio reaches the door after it', async () => {
  const { client, capture, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  capture.frames(1_000_000, 3);
  await settled();
  driver.background();
  await settled();
  const sent = connection.sent.length;
  capture.frames(1_000_000, 3);
  await settled();
  assert.equal(connection.sent.length, sent);
  assert.equal(driver.getSnapshot().phase, 'ending');
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: '', allowance: null } });
  await settled();
  assert.equal(driver.getSnapshot().ended.end.cause, 'background');
});

test('the microphone taken by something else ends the take with that cause, published with its stop', async () => {
  const { client, capture, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  capture.stop('gone');
  await settled();
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: '', allowance: null } });
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.ended.end.cause, snapshot.stop], ['microphone', 'gone']);
});

test('a session lost mid-take bridges to a new door that is sent what was kept, and the lost words are read', async () => {
  const { clock, store, client, capture, events, driver } = talking();
  driver.press();
  await settled();
  const first = client.start();
  await settled();
  capture.frames(1_000_000, 12);
  await settled();
  first.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  first.say({ type: 'lost', loss: 'transport' });
  await settled();
  assert.equal(driver.getSnapshot().phase, 'bridging');
  capture.frames(1_000_000, 5);
  await clock.advance(2_000);
  assert.deepEqual(client.doors.map((door) => door.callId), ['call-1-aaaaaaaaaaaaaaa', 'call-2-aaaaaaaaaaaaaaa']);
  assert.deepEqual(client.reads.map((read) => read.callId), ['call-1-aaaaaaaaaaaaaaa']);
  const second = client.start();
  await settled();
  assert.equal(driver.getSnapshot().phase, 'listening');
  assert.deepEqual(second.sent, Array(5).fill(4_800));
  client.reads[0].answer({ kind: 'answered', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  assert.equal(store.text, 'Up early.\n\nWalked to the river.');
  driver.end();
  await settled();
  second.say({ type: 'end', end: { stop: 'completed', code: null, text: '', allowance: null } });
  await settled();
  assert.deepEqual(named(events, 'journal_talk_ended').map(({ cause, bridge_1: bridge }) => [cause, bridge]), [['person', 'transport']]);
});

test('a recovery holds the day’s lock while it reads, and a tab whose day another tab holds reads nothing until it is let go', async () => {
  const first = talking();
  first.driver.press();
  await settled();
  first.client.start();
  await settled();
  first.capture.frames(1_000_000, 12);
  await settled();
  const client = new PlayedClient();
  const tabs = { held: 0, released: 0, free: false, async hold() { this.held += 1; return this.free; }, release() { this.released += 1; } };
  const other = new TalkDriver({ store: first.store, client, telemetry: new TalkTelemetry({ event() {}, report() {} }),
    capture: new PlayedCapture(), tabs, awake: { keep() {} }, clock: first.clock, access: new PlayedAccess(), aiServices: new PlayedAnswers('on'),
    mint: () => 'call-9-aaaaaaaaaaaaaaa', offsetSeconds: () => 0 });

  await other.recover();
  assert.deepEqual([tabs.held, client.reads.length, other.recovering], [1, 0, false]);

  tabs.free = true;
  await other.recover();
  await settled();
  assert.deepEqual([tabs.held, tabs.released, other.recovering, client.reads.map((read) => read.callId)],
    [2, 0, true, ['call-1-aaaaaaaaaaaaaaa']]);
  client.reads[0].answer({ kind: 'answered', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  assert.deepEqual([first.store.text, first.store.mark, other.recovering, tabs.released],
    ['Up early.\n\nWalked to the river.', null, false, 1]);
});

test('a door the service refuses as it opens ends the take as that row, told during the take', async () => {
  const { client, events, driver } = talking();
  driver.press();
  await settled();
  client.doors[0].answer({ kind: 'failed', end: { stop: 'failed', code: 'subject_exhausted', text: '', allowance: { budgetResetsAt: 1_801_440_000_000 } } });
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.ended.end.cause, snapshot.refusal.reason, snapshot.refusal.returnsAt], ['refused', 'allowanceUsed', 1_801_440_000_000]);
  assert.deepEqual(named(events, 'journal_talk_refused'), [{ reason: 'allowanceUsed', phase: 'during', code: 'subject_exhausted', open: 'slow' }]);
});

test('an Undo after the page changed elsewhere removes nothing and the offer goes', async () => {
  const { store, client, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  connection.say({ type: 'turn', turn: 1, text: 'Walked.' });
  await settled();
  driver.end();
  await settled();
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked.', allowance: null } });
  await settled();
  store.page = new PageDocument({ body: 'Up early.\n\nWalked. And typed on.' });
  await driver.undo();
  await settled();
  assert.equal(store.text, 'Up early.\n\nWalked. And typed on.');
  assert.deepEqual([driver.getSnapshot().undone, driver.getSnapshot().offersUndo], [false, false]);
});

test('a change of seat saves the running take’s end under the seat it began under and forgets it', async () => {
  const { store, client, events, awake, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  connection.say({ type: 'turn', turn: 1, text: 'Walked.' });
  await settled();
  await driver.seatWillChange();
  driver.seatSettled();
  store.bound = 'binding-b';
  assert.equal(store.text, 'Up early.\n\nWalked.');
  assert.deepEqual([driver.getSnapshot().phase, driver.running, connection.closed, awake.kept.at(-1), client.cleared], [null, false, true, false, 1]);
  assert.equal(named(events, 'journal_talk_ended')[0].cause, 'seat');
});

test('nothing the driver tells of a slow take or a quick one carries a word, a callId or the account', async () => {
  for (const quick of [false, true]) {
    const { client, capture, events, failures, driver } = talking({ quick });
    driver.press();
    await settled();
    capture.frames(1_000_000, 12);
    const connection = client.start();
    await settled();
    capture.frames(1_000_000, 12);
    connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
    await settled();
    driver.end();
    await settled();
    connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
    await settled();
    assert.deepEqual(named(events, 'journal_talk_ended').map(({ open }) => open), [quick ? 'quick' : 'slow']);
    const told = JSON.stringify([events, failures]);
    for (const secret of ['Walked', 'river', 'call-1', 'account-a']) assert.ok(!told.includes(secret), secret);
  }
});

test('a live door’s opening, its messages and a result read as Talk’s inputs', () => {
  const end = (stop, code) => ({ stop, code, text: 'words', allowance: null });
  assert.deepEqual([
    TalkDriver.openingInput({ kind: 'failed', end: end('failed', 'busy') }, 'c'),
    TalkDriver.openingInput({ kind: 'refused', failure: { code: null } }, 'c'),
    TalkDriver.openingInput({ kind: 'lost', loss: 'refused' }, 'c'),
    TalkDriver.openingInput({ kind: 'lost', loss: 'offline' }, 'c'),
    TalkDriver.openingInput({ kind: 'lost', loss: 'cancelled' }, 'c'),
    TalkDriver.openingInput({ kind: 'dropped', loss: 'wire' }, 'c'),
    TalkDriver.openingInput({ kind: 'dropped', loss: 'transport' }, 'c'),
  ], [
    { kind: 'heard', callId: 'c', message: { type: 'failed', code: 'busy', text: 'words' } },
    { kind: 'unopened', callId: 'c', code: 'offline' },
    { kind: 'unopened', callId: 'c', code: 'upgrade_refused' },
    { kind: 'unopened', callId: 'c', code: 'offline' },
    null,
    { kind: 'unreadable', callId: 'c' },
    { kind: 'lost', callId: 'c' },
  ]);
  assert.deepEqual([
    TalkDriver.messageInput({ type: 'end', end: end('completed', null) }, 'c'),
    TalkDriver.messageInput({ type: 'end', end: end('cut', 'idle') }, 'c'),
    TalkDriver.messageInput({ type: 'end', end: end('failed', 'provider_failed') }, 'c'),
    TalkDriver.messageInput({ type: 'lost', loss: 'backlog' }, 'c'),
  ], [
    { kind: 'heard', callId: 'c', message: { type: 'ended', code: null, text: 'words' } },
    { kind: 'heard', callId: 'c', message: { type: 'ended', code: 'idle', text: 'words' } },
    { kind: 'heard', callId: 'c', message: { type: 'failed', code: 'provider_failed', text: 'words' } },
    { kind: 'lost', callId: 'c' },
  ]);
  assert.deepEqual(['answered', 'open', 'gone', 'unknown', 'unread'].map((kind) => TalkDriver.resultAnswer({ kind, end: end('completed', null) })),
    [{ kind: 'message', text: 'words' }, { kind: 'conflict' }, { kind: 'resultGone' }, { kind: 'callUnknown' }, { kind: 'unread' }]);
});

test('the day’s lock is another tab’s while it holds it, and this tab’s own lock is not another’s', async () => {
  const held = new Set();
  const locks = {
    async request(name, options, body) {
      if (held.has(name)) return body(null);
      held.add(name);
      await body({ name });
      held.delete(name);
      return undefined;
    },
    async query() { return { held: [...held].map((name) => ({ name })) }; },
  };
  const timers = { setTimeout: (callback) => setImmediate(callback), setInterval: () => 1, clearInterval() {} };
  const mine = new TabLock({ locks, Channel: null, timers });
  const theirs = new TabLock({ locks, Channel: null, timers });
  const seen = [];
  theirs.watch('2026-12-06', (elsewhere) => seen.push(elsewhere));
  assert.equal(await mine.hold('2026-12-06'), true);
  assert.equal(await theirs.hold('2026-12-06'), false);
  await theirs.look();
  const own = [];
  mine.watch('2026-12-06', (elsewhere) => own.push(elsewhere));
  await settled();
  mine.release();
  await settled();
  await theirs.look();
  assert.deepEqual(seen, [false, true, false]);
  assert.deepEqual(own, [false]);
});

test('a press waits as connecting for the journal’s copy pulled since the page loaded, and reads the page’s head only after', async () => {
  const { store, client, capture, events, driver } = talking();
  store.whole = false;
  driver.press();
  await settled();
  const waiting = driver.getSnapshot();
  assert.deepEqual([waiting.waiting, waiting.checking, waiting.phase, driver.access.checks, capture.acquired, client.doors.length], [true, true, null, 0, 0, 0]);

  store.page = new PageDocument({ body: 'Morning written on the other device.' });
  store.whole = true;
  driver.published();
  await settled();
  assert.deepEqual([driver.getSnapshot().waiting, driver.access.checks, capture.acquired, client.doors.length], [false, 1, 1, 1]);
  const connection = client.start();
  await settled();
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  assert.equal(store.text, 'Morning written on the other device.\n\nWalked to the river.');
  assert.deepEqual(named(events, 'journal_talk_refused'), []);
});

test('a press waits for the copy no longer than OPEN_WAIT, and not at all without a connection, and Stop lets it go told', async () => {
  const late = talking();
  late.store.whole = false;
  late.driver.press();
  await settled();
  await late.clock.advance(14_999);
  assert.equal(late.driver.getSnapshot().waiting, true);
  await late.clock.advance(1);
  assert.deepEqual([late.driver.getSnapshot().refusal.reason, late.driver.getSnapshot().waiting, late.capture.acquired], ['offline', false, 0]);
  assert.deepEqual(named(late.events, 'journal_talk_refused'), [{ reason: 'offline', phase: 'before', open: 'slow' }]);

  const offline = talking();
  offline.store.whole = false;
  offline.driver.connected = () => false;
  offline.driver.press();
  await settled();
  assert.equal(offline.driver.getSnapshot().refusal.reason, 'offline');

  const stopped = talking();
  stopped.store.whole = false;
  stopped.driver.press();
  await settled();
  stopped.driver.end();
  stopped.store.whole = true;
  stopped.driver.published();
  await settled();
  assert.deepEqual([stopped.driver.getSnapshot().checking, stopped.driver.getSnapshot().refusal, stopped.capture.acquired], [false, null, 0]);
  assert.deepEqual(stopped.events, [['journal_talk_cancelled', { step: 'waiting' }]]);
});

test('signed in with no account bound yet, a press waits for it; only the shell’s signed out opens the door', async () => {
  const binding = talking();
  binding.store.account = null;
  binding.driver.shellSays('signedIn');
  binding.driver.press();
  await settled();
  assert.deepEqual([binding.driver.getSnapshot().waiting, binding.driver.getSnapshot().refusal], [true, null]);
  binding.store.account = 'account-a';
  binding.driver.published();
  await settled();
  assert.deepEqual([binding.client.doors.length, binding.driver.getSnapshot().phase], [1, 'connecting']);
  assert.deepEqual(named(binding.events, 'journal_talk_refused'), []);

  const out = talking();
  out.store.account = null;
  out.driver.press();
  await settled();
  assert.equal(out.driver.getSnapshot().refusal, null);
  out.driver.shellSays('signedOut');
  await settled();
  assert.deepEqual([out.driver.getSnapshot().refusal.reason, out.driver.getSnapshot().waiting], ['signedOut', false]);
  assert.deepEqual(named(out.events, 'journal_talk_refused'), [{ reason: 'signedOut', phase: 'before', open: 'slow' }]);
});

test('a press while the take’s own recovery reads keeps the microphone it asked for', async () => {
  const { store, client, capture, driver } = talking();
  driver.press();
  await settled();
  const first = client.start();
  await settled();
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  first.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  driver.end();
  await settled();
  first.say({ type: 'lost', loss: 'closed' });
  await settled();
  assert.deepEqual([driver.recovering, client.reads.length], [true, 1]);

  let grant;
  capture.acquire = () => new Promise((resolve) => { grant = () => { capture.open = true; resolve(null); }; });
  driver.press();
  await settled();
  let unblock;
  const blocked = new Promise((resolve) => { unblock = resolve; });
  const run = store.run.bind(store);
  store.run = async (save, binding) => { await blocked; store.run = run; return run(save, binding); };
  client.reads[0].answer({ kind: 'answered', end: { stop: 'completed', code: null, text: 'Walked to the river. Then home.', allowance: null } });
  await settled();
  grant();
  await settled();
  unblock();
  await settled();
  client.start();
  await settled();
  assert.deepEqual([driver.getSnapshot().phase, capture.open], ['listening', true]);
});

// Web Locks as one browser keeps them: a name held until its callback's promise settles, `ifAvailable` answered null while it is held,
// and a grant the test may hold back.
class PlayedLocks {
  constructor() { this.held = new Map(); this.granting = null; }
  request(name, options, callback) {
    const grant = () => {
      if (this.held.has(name)) return Promise.resolve(callback(null));
      const holding = Promise.resolve(callback({ name }));
      this.held.set(name, holding);
      return holding.then(() => { this.held.delete(name); });
    };
    if (this.granting === null) return grant();
    return new Promise((resolve) => { this.granting = () => resolve(grant()); });
  }
  async query() { return { held: [...this.held.keys()].map((name) => ({ name })) }; }
}

test('an Undo while another tab’s take holds today’s page is busy and writes nothing', async () => {
  const clock = new PlayedClock();
  const store = new PageStore(clock, 'Up early.');
  const locks = new PlayedLocks();
  const timers = { setTimeout: (callback) => setImmediate(callback), setInterval: () => 1, clearInterval() {} };
  const tab = (name) => {
    const client = new PlayedClient();
    const capture = new PlayedCapture();
    const events = [];
    let minted = 0;
    const driver = new TalkDriver({ store, client, capture, clock, telemetry: new TalkTelemetry({ event: (event, properties) => events.push([event, properties]), report() {} }),
      tabs: new TabLock({ locks, Channel: null, timers }), awake: { keep() {} }, access: new PlayedAccess(), aiServices: new PlayedAnswers('on'),
      mint: () => `${name}-call-${++minted}-aaaaaaaaaaaa`, offsetSeconds: () => 0, recoversEndedTakes: false });
    driver.attach({ async settle() { return true; }, takeBegan() {} });
    return { client, capture, events, driver };
  };
  const a = tab('a');
  const b = tab('b');
  a.driver.press();
  await settled();
  const spoken = a.client.start();
  await settled();
  spoken.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  a.driver.end();
  await settled();
  spoken.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  assert.deepEqual([a.driver.getSnapshot().offersUndo, locks.held.size], [true, 0]);

  b.driver.press();
  await settled();
  b.client.start();
  await settled();
  const mark = store.mark;
  assert.deepEqual([b.driver.getSnapshot().phase, locks.held.size, mark !== null], ['listening', 1, true]);

  await a.driver.undo();
  await settled();
  assert.deepEqual([store.text, store.mark], ['Up early.\n\nWalked to the river.', mark]);
  assert.deepEqual([a.driver.getSnapshot().refusal.reason, a.driver.getSnapshot().offersUndo], ['busy', true]);
  assert.deepEqual(named(a.events, 'journal_talk_undone'), [{ outcome: 'busy' }]);
});

test('a press let go while the day’s lock is granted lets the lock go and says nothing, and the next press takes it', async () => {
  const { events, driver } = talking();
  const locks = new PlayedLocks();
  driver.tabs = new TabLock({ locks, Channel: null, timers: { setTimeout: (callback) => setImmediate(callback) } });
  locks.granting = 'held back';
  driver.press();
  await settled();
  assert.equal(typeof locks.granting, 'function');
  driver.end();
  const granting = locks.granting;
  locks.granting = null;
  granting();
  await settled();
  assert.deepEqual([locks.held.size, driver.getSnapshot().refusal, named(events, 'journal_talk_refused')], [0, null, []]);
  driver.press();
  await settled();
  assert.deepEqual([locks.held.size, driver.getSnapshot().phase], [1, 'connecting']);
});

// The browser's microphone as a page meets it: each `getUserMedia` answered when the person allows it, with a live track.
function playedBrowser() {
  const tracks = [];
  const asked = [];
  class Context {
    constructor() { this.state = 'running'; this.sampleRate = 24_000; this.audioWorklet = { addModule: async () => {} }; }
    createMediaStreamSource() { return { connect() {} }; }
    close() { this.state = 'closed'; return Promise.resolve(); }
    resume() { return Promise.resolve(); }
  }
  Context.prototype.audioWorklet = {};
  globalThis.AudioWorkletNode = class { constructor() { this.port = { postMessage() {} }; } disconnect() {} };
  const media = {
    getUserMedia: () => new Promise((resolve) => asked.push(() => {
      const track = { readyState: 'live', stop() { this.readyState = 'ended'; }, onmute: null, onended: null };
      tracks.push(track);
      resolve({ getTracks: () => [track], getAudioTracks: () => [track] });
    })),
  };
  return { tracks, allow: () => asked.shift()(), media: () => media, AudioContext: Context };
}

test('Stop while the browser asks lets go of the microphone it hands over after, and the next press lets go of its own', async () => {
  const browser = playedBrowser();
  const { events, driver } = talking();
  driver.capture = new MicrophoneCapture({ media: browser.media, AudioContext: browser.AudioContext });
  driver.press();
  await settled();
  assert.equal(driver.getSnapshot().asking, true);
  driver.end();
  browser.allow();
  await settled();
  assert.deepEqual([browser.tracks.map((track) => track.readyState), driver.getSnapshot().asking, driver.getSnapshot().refusal], [['ended'], false, null]);
  assert.deepEqual(events, [['journal_talk_cancelled', { step: 'asking' }]]);

  driver.press();
  await settled();
  driver.background();
  browser.allow();
  await settled();
  assert.deepEqual(browser.tracks.map((track) => track.readyState), ['ended', 'ended']);
  assert.deepEqual(events.length, 1);
});

test('a step that throws is reported once and leaves no rejection unheard', async () => {
  const { client, capture, failures, driver } = talking();
  const unheard = [];
  const hear = (reason) => unheard.push(reason);
  process.on('unhandledRejection', hear);
  try {
    driver.press();
    await settled();
    client.start();
    await settled();
    const step = driver.talk.step.bind(driver.talk);
    driver.talk.step = () => { driver.talk.step = step; throw new Error('a step that fails'); };
    capture.frames(1_000_000, 1);
    await settled();
    await new Promise((resolve) => setTimeout(resolve, 10));
    assert.deepEqual([failures.map(([operation]) => operation), unheard.length], [['journal-talk-step'], 0]);
  } finally {
    process.off('unhandledRejection', hear);
  }
});

test('a change of seat ends the take after the step under way, and steps nothing fed after it', async () => {
  const { store, client, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  let unblock;
  const blocked = new Promise((resolve) => { unblock = resolve; });
  const run = store.run.bind(store);
  store.run = async (save, binding) => { await blocked; store.run = run; return run(save, binding); };
  connection.say({ type: 'turn', turn: 1, text: 'Walked.' });
  await settled();
  const changing = driver.seatWillChange();
  connection.say({ type: 'turn', turn: 2, text: 'Then home.' });
  await settled();
  unblock();
  await changing;
  await settled();
  assert.equal(store.text, 'Up early.\n\nWalked.');
  assert.deepEqual([driver.running, driver.getSnapshot().phase], [false, null]);
});

test('a live door whose upgrade is refused twice ends the take as busy, told with a code of its own', async () => {
  const { client, events, driver } = talking();
  driver.press();
  await settled();
  client.doors[0].answer({ kind: 'lost', loss: 'refused' });
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.ended.end.cause, snapshot.refusal.reason], ['refused', 'busy']);
  assert.deepEqual(named(events, 'journal_talk_refused'), [{ reason: 'busy', phase: 'during', code: 'upgrade_refused', open: 'slow' }]);
  assert.equal(named(events, 'journal_talk_ended')[0].code, 'upgrade_refused');
});

// A check that answers when the test says, as a slow network's would.
function answeredLater(access) {
  const answers = [];
  access.refusal = () => new Promise((answer) => answers.push(answer));
  return (refusal = null) => answers.shift()(refusal);
}

test('a quick open listens from the touch, keeps what it hears until the check has passed and the door has started, and sends it in order', async () => {
  const { clock, store, client, capture, events, driver, room } = talking({ quick: true });
  const answer = answeredLater(driver.access);
  driver.press();
  await settled();
  const touched = driver.getSnapshot();
  assert.deepEqual([capture.acquired, driver.access.checks, client.doors.length, room.settles, store.mark],
    [1, 1, 0, 1, null]);
  assert.deepEqual([touched.phase, touched.microphoneOpen, touched.checking, touched.listeningSince - Date.UTC(2026, 11, 6, 12)],
    ['connecting', true, true, 0]);
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  await settled();
  assert.deepEqual(driver.getSnapshot().trace, [...Array(10).fill(1_000_000), ...Array(7).fill(0)]);

  await clock.advance(400);
  answer();
  await settled();
  assert.deepEqual([client.doors.length, store.mark?.sessions.length, room.began, driver.getSnapshot().checking], [1, 1, 1, false]);
  await clock.advance(800);
  const connection = client.start();
  await settled();
  assert.deepEqual(connection.sent, [...Array(17).fill(4_800), 'commit']);
  connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  driver.end();
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  assert.equal(store.text, 'Up early.\n\nWalked to the river.');
  assert.deepEqual(named(events, 'journal_talk_started'), [{ open: 'quick', wait: '1-2' }]);
  assert.deepEqual(named(events, 'journal_talk_ended'), [{ pressed: 'tap', open: 'quick', cause: 'person', bridges: '0', reads_failed: '0',
    turns: '1', commits: '1', seconds: '0-10' }]);
});

test('a quick open the check refuses drops what it heard, lets the microphone go and says the row; the check tells its own refusal', async () => {
  const { client, capture, store, events, driver } = talking({ quick: true, refusal: new TalkRefusal('noWindmillOne') });
  driver.press();
  capture.frames(1_000_000, 10);
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.refusal.reason, snapshot.band, snapshot.checking, snapshot.microphoneOpen, snapshot.ended.started],
    ['noWindmillOne', { day: '2026-12-06' }, false, false, false]);
  assert.deepEqual([client.doors.length, capture.open, capture.listener, store.mark, store.text], [0, false, null, null, 'Up early.']);
  assert.deepEqual(named(events, 'journal_talk_refused'), []);
  assert.deepEqual(named(events, 'journal_talk_ended').map(({ pressed, open, cause }) => [pressed, open, cause]), [['tap', 'quick', 'refused']]);
});

test('a hold lifted while its quick take waits for the check ends it silently, and the late answer opens nothing', async () => {
  const { client, capture, store, events, driver } = talking({ quick: true });
  const answer = answeredLater(driver.access);
  driver.press();
  driver.pressed('hold');
  await settled();
  capture.frames(0, 5);
  driver.end();
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.phase, snapshot.checking, snapshot.band, snapshot.refusal, snapshot.ended.end.cause, snapshot.ended.started],
    ['ended', false, { day: '2026-12-06' }, null, 'person', false]);
  answer();
  await settled();
  assert.deepEqual([client.doors.length, capture.open, capture.listener, store.mark], [0, false, null, null]);
  assert.deepEqual(named(events, 'journal_talk_ended'), [{ pressed: 'hold', open: 'quick', cause: 'person', bridges: '0', reads_failed: '0',
    turns: '0', commits: '0', seconds: '0-10' }]);
  assert.deepEqual(named(events, 'journal_talk_cancelled'), []);
});

test('a quick open whose door has not started by BRIDGE_WAIT, its check still running, is refused before the take', async () => {
  const { clock, client, capture, events, driver } = talking({ quick: true });
  const answer = answeredLater(driver.access);
  driver.press();
  await settled();
  capture.frames(0, 40);
  await clock.advance(10_000);
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.phase, snapshot.refusal?.reason, snapshot.checking, capture.open, capture.listener], ['ended', 'busy', false, false, null]);
  answer();
  await settled();
  assert.equal(client.doors.length, 0);
  assert.deepEqual(named(events, 'journal_talk_refused'), [{ reason: 'busy', phase: 'before', open: 'quick' }]);
});

test('a quick open whose microphone does not open is refused as slow, then ends, reads no check and tells no length', async () => {
  const { client, capture, events, driver } = talking({ quick: true });
  capture.answer = 'microphoneInUse';
  driver.press();
  await settled();
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.phase, snapshot.refusal?.reason, snapshot.checking, driver.access.checks, client.doors.length],
    ['ended', 'microphoneInUse', false, 0, 0]);
  assert.deepEqual(events, [
    ['journal_talk_refused', { reason: 'microphoneInUse', phase: 'before', open: 'slow' }],
    ['journal_talk_ended', { pressed: 'tap', open: 'quick', cause: 'capture', bridges: '0', reads_failed: '0', turns: '0', commits: '0' }],
  ]);
});

test('a door that finds Talk unfunded or the allowance used keeps this browser’s standing for the account slow', async () => {
  for (const code of ['funding_required', 'subject_exhausted', 'busy']) {
    const { client, driver } = talking();
    driver.press();
    await settled();
    client.doors[0].answer({ kind: 'failed', end: { stop: 'failed', code, text: '', allowance: null } });
    await settled();
    assert.deepEqual(driver.access.kept, code === 'busy' ? [] : [['account-a', false]], code);
  }
});

test('a slow press let go during its check tells the step and shows no band, and a slow take let go before its microphone says nothing', async () => {
  const checking = talking();
  answeredLater(checking.driver.access);
  checking.driver.press();
  await settled();
  checking.driver.end();
  await settled();
  const cancelled = checking.driver.getSnapshot();
  assert.deepEqual([cancelled.checking, cancelled.band, cancelled.refusal], [false, null, null]);
  assert.deepEqual(checking.events, [['journal_talk_cancelled', { step: 'checking' }]]);

  const opening = talking();
  opening.driver.press();
  opening.driver.pressed('hold');
  await settled();
  opening.driver.end();
  await settled();
  const ended = opening.driver.getSnapshot();
  assert.deepEqual([ended.phase, ended.ended.end.cause, ended.ended.started, ended.offersUndo], ['ended', 'person', false, false]);
  assert.deepEqual(named(opening.events, 'journal_talk_ended'), [{ pressed: 'hold', open: 'slow', cause: 'person', bridges: '0',
    reads_failed: '0', turns: '0', commits: '0' }]);
});

test('a step of the take before lets a later press’s check run on: only the press that began a take ends with it', async () => {
  const { client, capture, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  driver.end();
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
  await settled();
  assert.equal(driver.getSnapshot().offersUndo, true);

  const answer = answeredLater(driver.access);
  driver.press();
  await settled();
  driver.timeChanged();
  await settled();
  assert.equal(driver.getSnapshot().checking, true);
  answer();
  await settled();
  assert.deepEqual([client.doors.length, driver.getSnapshot().phase], [2, 'connecting']);
});

test('a recovery’s write while a quick take waits for its check is the recovery’s, counted when it is told', async () => {
  const { store, client, capture, events, driver } = talking();
  driver.press();
  await settled();
  const first = client.start();
  await settled();
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  first.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  driver.end();
  await settled();
  first.say({ type: 'lost', loss: 'closed' });
  await settled();
  assert.deepEqual([driver.recovering, client.reads.length], [true, 1]);

  driver.access.quick = true;
  const answer = answeredLater(driver.access);
  driver.press();
  await settled();
  assert.deepEqual([driver.getSnapshot().phase, driver.getSnapshot().checking], ['connecting', true]);
  client.reads[0].answer({ kind: 'answered', end: { stop: 'completed', code: null, text: 'Walked to the river. Then home.', allowance: null } });
  await settled();
  assert.equal(store.text, 'Up early.\n\nWalked to the river. Then home.');
  assert.deepEqual(named(events, 'journal_talk_recovered'), [{ cause: 'recovered', sessions: '1', answered: '1', gone: '0', written: '1' }]);
  answer();
  await settled();
  assert.deepEqual([client.doors.length, driver.getSnapshot().phase], [2, 'connecting']);
});

// The real check of §4 over this browser's played storage, its standing for account-a quick or not, its subscription answered when a
// test likes.
function checkedFor(driver, store, client, { quick = true } = {}) {
  const kept = new Map([['journalTalkStanding', JSON.stringify({ account: 'account-a', quick })]]);
  const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) };
  const answers = [];
  client.allowance = async () => ({ capabilities: { transcription: true }, code: 'ok', budgetResetsAt: null });
  driver.access = new TalkAccess({ session: () => store.session(), client, telemetry: driver.telemetry,
    subscription: () => new Promise((answer) => answers.push(answer)), permission: { state: quick ? 'granted' : 'prompt', read: async () => 'granted' },
    standing: new TalkStanding({ storage: () => storage }), connected: () => true });
  return { kept, answer: (subscription) => answers.shift()(subscription), answers };
}

test('a check whose press was let go tells, keeps and reads nothing more: a hidden tab, a lifted hold, Stop and a change of seat', async () => {
  const hidden = talking({ quick: true });
  const hiddenCheck = checkedFor(hidden.driver, hidden.store, hidden.client);
  hidden.driver.press();
  await settled();
  hidden.capture.frames(1_000_000, 20);
  hidden.driver.background();
  await settled();
  hiddenCheck.answer({ answer: { windmillOne: false } });
  await settled();
  assert.deepEqual(hidden.events.map(([name, properties]) => [name, properties.cause ?? properties.reason]), [['journal_talk_ended', 'background']]);
  assert.deepEqual([hidden.driver.getSnapshot().refusal, hiddenCheck.kept.get('journalTalkStanding')],
    [null, JSON.stringify({ account: 'account-a', quick: true })]);

  const lifted = talking({ quick: true });
  const liftedCheck = checkedFor(lifted.driver, lifted.store, lifted.client);
  lifted.driver.press();
  lifted.driver.pressed('hold');
  await settled();
  lifted.driver.end();
  await settled();
  liftedCheck.answer({ answer: { windmillOne: false } });
  await settled();
  assert.deepEqual(lifted.events.map(([name]) => name), ['journal_talk_ended']);

  const stopped = talking();
  const stoppedCheck = checkedFor(stopped.driver, stopped.store, stopped.client, { quick: false });
  stopped.driver.press();
  await settled();
  stopped.driver.end();
  await settled();
  stoppedCheck.answer({ answer: { windmillOne: false } });
  await settled();
  assert.deepEqual(stopped.events, [['journal_talk_cancelled', { step: 'checking' }]]);

  const seated = talking();
  const seatedCheck = checkedFor(seated.driver, seated.store, seated.client, { quick: false });
  seated.driver.press();
  await settled();
  seated.store.account = 'account-b';
  await seated.driver.seatWillChange();
  seatedCheck.answer({ answer: { windmillOne: true } });
  await settled();
  assert.deepEqual([seated.events, seatedCheck.answers.length, seatedCheck.kept.get('journalTalkStanding')],
    [[], 0, JSON.stringify({ account: 'account-a', quick: false })]);
});

test('a quick take reads the page again once the room has saved its typing, and a pass the page cannot be read for is busy and writes nothing', async () => {
  const { store, client, capture, events, room, driver } = talking({ quick: true });
  const answer = answeredLater(driver.access);
  room.settle = async () => {
    store.page = new PageDocument({ body: 'Up early. Typed just now.' });
    return true;
  };
  driver.press();
  await settled();
  assert.equal(driver.getSnapshot().page.text, 'Up early. Typed just now.');
  capture.frames(1_000_000, 10);
  await settled();
  const read = store.read.bind(store);
  store.read = () => { throw new Error('unreadable'); };
  answer();
  await settled();
  store.read = read;
  const snapshot = driver.getSnapshot();
  assert.deepEqual([snapshot.phase, snapshot.refusal?.reason, client.doors.length, store.text, store.mark, capture.open],
    ['ended', 'busy', 0, 'Up early. Typed just now.', null, false]);
  assert.deepEqual(events.map(([name, properties]) => [name, properties.reason ?? properties.cause, properties.open]),
    [['journal_talk_refused', 'busy', 'quick'], ['journal_talk_ended', 'refused', 'quick']]);
});

test('a quick press let go before its touch is read ends its take as soon as it opens, and one let go while the room saves tells nothing', async () => {
  const waiting = talking({ quick: true });
  answeredLater(waiting.driver.access);
  let release;
  waiting.driver.queue = new Promise((resolve) => { release = resolve; });
  waiting.driver.press();
  waiting.driver.background();
  release();
  await settled();
  assert.deepEqual([waiting.driver.running, waiting.capture.open, waiting.capture.listener, waiting.client.doors.length],
    [false, false, null, 0]);
  assert.deepEqual(waiting.events.map(([name, properties]) => [name, properties.cause]), [['journal_talk_ended', 'background']]);

  const saving = talking({ quick: true });
  let saved;
  saving.room.settle = () => new Promise((resolve) => { saved = resolve; });
  saving.driver.press();
  await settled();
  saving.driver.end();
  await settled();
  saving.driver.access.quick = false;
  saving.room.settle = async () => true;
  answeredLater(saving.driver.access);
  saving.driver.press();
  await settled();
  saved(false);
  await settled();
  const snapshot = saving.driver.getSnapshot();
  assert.deepEqual([snapshot.refusal, snapshot.band, snapshot.checking, named(saving.events, 'journal_talk_refused')], [null, null, true, []]);
});

test('a recovery’s answer whose read fails while a quick take waits for its check writes nothing and is read again', async () => {
  const { clock, store, client, capture, driver } = talking();
  driver.press();
  await settled();
  const first = client.start();
  await settled();
  capture.frames(1_000_000, 10);
  capture.frames(0, 7);
  first.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  driver.end();
  await settled();
  first.say({ type: 'lost', loss: 'closed' });
  await settled();
  driver.access.quick = true;
  answeredLater(driver.access);
  driver.press();
  await settled();
  const before = store.text;
  const read = store.read.bind(store);
  store.read = () => { throw new Error('unreadable'); };
  client.reads[0].answer({ kind: 'answered', end: { stop: 'completed', code: null, text: 'Walked to the river. Then home.', allowance: null } });
  await settled();
  store.read = read;
  assert.deepEqual([store.text, driver.recovering, client.reads.length], [before, true, 1]);
  await clock.advance(5_000);
  assert.equal(client.reads.length, 2);
});

test('a take tells how it was pressed and how long from the touch it waited for its door, in every bucket', async () => {
  const locked = talking();
  locked.driver.press();
  locked.driver.pressed('hold');
  locked.driver.pressed('lock');
  await settled();
  const connection = locked.client.start();
  await settled();
  locked.driver.end();
  connection.say({ type: 'end', end: { stop: 'completed', code: null, text: '', allowance: null } });
  await settled();
  assert.equal(named(locked.events, 'journal_talk_ended')[0].pressed, 'lock');

  const waits = [];
  for (const [touchToPress, pressToStarted] of [[0, 300], [600, 300], [0, 1_500], [2_000, 1_000], [6_000, 500], [11_000, 0]]) {
    const { clock, client, events, driver } = talking();
    driver.touched();
    await clock.advance(touchToPress);
    driver.press({ touched: true });
    await settled();
    await clock.advance(pressToStarted);
    client.start();
    await settled();
    waits.push(named(events, 'journal_talk_started')[0].wait);
  }
  assert.deepEqual(waits, ['0-0.5', '0.5-1', '1-2', '2-5', '5-10', '10+']);

  const keyed = talking();
  keyed.driver.touched();
  await keyed.clock.advance(3_000);
  keyed.driver.press();
  await settled();
  keyed.client.start();
  await settled();
  assert.equal(named(keyed.events, 'journal_talk_started')[0].wait, '0-0.5');
});

test('frames waiting behind a step that has not ended keep their audio up to BRIDGE_WAIT, and past it the send finds them gone', async () => {
  const { store, client, capture, failures, driver } = talking();
  driver.press();
  await settled();
  const connection = client.start();
  await settled();
  capture.frames(1_000_000, 10);
  await settled();
  const sent = connection.sent.filter((each) => each === 4_800).length;
  let release;
  const run = store.run.bind(store);
  store.run = async (save, binding) => {
    await new Promise((resolve) => { release = resolve; });
    store.run = run;
    return run(save, binding);
  };
  connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
  await settled();
  capture.frames(1_000_000, 150);
  release();
  await settled();
  assert.deepEqual([connection.sent.filter((each) => each === 4_800).length - sent, failures.filter(([operation]) => operation === 'journal-talk-send')],
    [100, [['journal-talk-send', { room: 'journal', failure_kind: 'overflow' }]]]);
  assert.equal(driver.framesWaiting, 0);
});

test('the only thing Talk keeps in the browser’s storage is its standing, and only standing.js touches storage', async (t) => {
  const written = [];
  const kept = new Map();
  const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => { written.push(key); kept.set(key, value); },
    removeItem: (key) => { written.push(key); kept.delete(key); }, clear: () => { written.push('*'); kept.clear(); } };
  for (const name of ['localStorage', 'sessionStorage']) {
    const previous = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, value: storage });
    t.after(() => (previous ? Object.defineProperty(globalThis, name, previous) : delete globalThis[name]));
  }
  const { store, client, capture, driver } = talking();
  const allowance = { capabilities: { transcription: true }, code: 'ok', budgetResetsAt: null };
  client.allowance = async () => allowance;
  driver.access = new TalkAccess({ session: () => store.session(), client, telemetry: driver.telemetry,
    subscription: async () => ({ answer: { windmillOne: true } }), permission: { state: 'granted', read: async () => 'granted' },
    connected: () => true });
  for (const quick of [false, true]) {
    assert.equal(driver.access.opensQuick(), quick);
    driver.press();
    await settled();
    const connection = client.start();
    await settled();
    capture.frames(1_000_000, 10);
    connection.say({ type: 'turn', turn: 1, text: 'Walked to the river.' });
    await settled();
    driver.end();
    connection.say({ type: 'end', end: { stop: 'completed', code: null, text: 'Walked to the river.', allowance: null } });
    await settled();
  }
  assert.deepEqual([...new Set(written)], ['journalTalkStanding']);

  const folder = new URL('../../../../src/products/journal/talk/', import.meta.url);
  const touching = [];
  for (const file of await readdir(folder)) {
    if (/\b(localStorage|sessionStorage|indexedDB|caches|document\.cookie)\b/.test(await readFile(new URL(file, folder), 'utf8'))) touching.push(file);
  }
  assert.deepEqual(touching, ['standing.js']);
});
