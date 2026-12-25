// One sign-in across a browser's three stores, and what its Cancel leaves in them, in every order its tabs, their reloads and
// the server's answers can come. Each store syncs with a reference server of its product; the tabs share one cookie.

import test from 'node:test';
import assert from 'node:assert/strict';
import { setImmediate as turn } from 'node:timers/promises';
import { DeviceSeat } from '../../../src/shell/auth/deviceSeat.js';
import { ReplicaTransitions } from '../../../src/shell/auth/replicaTransitions.js';
import { deviceReplicas } from '../../../src/shell/replicas.js';
import { readDevice } from '../../platform/sync/device.js';
import { openEngine, standIn } from '../../platform/sync/face.js';
import { environment, until } from '../../platform/sync/fakes.js';
import { comesBack, isOutOfReach, productServices } from './productServices.js';

const roadmap = (id) => [{ op: 'create', t: 'tree', id }];
const firstPage = () => [{ op: 'write', t: 'journalState', id: 'journalState', f: { firstPage: 'retired' } }];
const weighIn = (day) => [{ op: 'put', t: 'weighin', id: day, f: { kg: 80, recordedAt: Date.UTC(2026, 0, 1, 8) } }];

// One tab over the browser's stores. Each write that lands is named in `steps`, with the sessions it ends among them, and it
// dies once it took `lives` of them. It hears nothing of what other tabs write to the stores of the products it is `deaf` to.
class Tab {
  constructor(browser) {
    Object.assign(this, { browser, steps: [], lives: Infinity, deaf: [], replicas: deviceReplicas(), ...browser.env.tab() });
    this.storage.on('commit', ({ db }) => {
      this.alive();
      this.steps.push(this.replicas.sessions.find(({ storeName }) => storeName.database() === db.name).product);
    });
    this.seat = new DeviceSeat([], this.replicas);
    this.transitions = new ReplicaTransitions({
      replicas: this.replicas,
      seat: this.seat,
      questions: { adoptionAnswer: async () => null, signInWords: async () => null, signOutBegins: async () => {}, signOutForgets: async () => ({}),
        signOutWords: async (question) => question },
      room: {
        signOutFence: () => () => {},
        cleanupDevice: async ({ engine }) => {
          if (engine.cleanupOwed()) await engine.clearDeviceCleanup(engine.cleanupOwed());
        },
      },
    });
  }

  alive() {
    if (this.steps.length >= this.lives) throw new Error('the tab died');
  }

  async open(session) {
    const { leadership } = this.options;
    session.engine = await openEngine({ ...this.options, registry: this.browser.services[session.product].registry, storeName: session.storeName,
      leadership: { ...leadership, channel: (name) => this.listens(session, leadership.channel(name)) },
      transport: this.browser.transport(this, session),
      endSession: async (id) => {
        this.alive();
        await this.browser.endSession(id);
        this.steps.push(`end ${id}`);
      } });
    await session.engine.start();
  }

  listens({ product }, channel) {
    const isDeaf = () => this.deaf.includes(product);
    return {
      postMessage: channel.postMessage,
      close: channel.close,
      set onmessage(hear) { channel.onmessage = (message) => { if (!isDeaf()) hear(message); }; },
    };
  }

  // What the page does once its stores are open, as another tab tells it to and every 20 seconds: it ends the session it
  // owes an end, finishes a sign-out cut short, reads whose session the browser holds, and goes on with that account's
  // sign-in (`AuthProvider`).
  async readsAccount() {
    const engines = this.replicas.sessions.map(({ engine }) => engine);
    for (const engine of engines) await engine.endOwedSession();
    await this.transitions.finishCutSignOut();
    if (engines.some((engine) => engine.owedSession() !== null)) {
      this.transitions.forgetSignIn();
      return { signedOut: true };
    }

    const known = this.seat.knownSessions();
    return this.takes(await this.browser.readAccount(), known);
  }

  async takes(read, known) {
    const { heard, overtaken } = await this.seat.tellSession(read, known);
    if (overtaken) return { complete: false, superseded: true };
    if (read.user) return this.transitions.signIn({ user: read.user, sessionId: read.session, heard }, 1);

    if (!this.replicas.seat.bound()) await this.transitions.keepAndSignOut(this.replicas.bound());
    this.transitions.forgetSignIn();
    return { signedOut: true };
  }

  // The page's answer to a read or a sign-in another tab overtook: it reads the account again at once, `rereads` times until one stands.
  async goesOn(outcome) {
    this.rereads = 0;
    let settled = await outcome;
    while (settled.superseded) {
      this.rereads += 1;
      settled = await this.readsAccount();
    }
    return settled;
  }

  // The person signs in here as `account`.
  signsIn(account) {
    this.browser.signsIn(account);
    return this.readsAccount();
  }

  engineOf(product) {
    return this.replicas.of(product).engine;
  }

  // What the store of each product holds, by product.
  async devices() {
    const devices = await Promise.all(this.replicas.sessions.map(async ({ product, storeName }) => [product, await readDevice({ ...this.options, storeName })]));
    return Object.fromEntries(devices);
  }

  // Whose each store is and what it has not sent.
  async stores() {
    return Object.fromEntries(Object.entries(await this.devices()).map(([product, { activeReplica: { meta: { state, account }, outbox } }]) =>
      [product, { held: account ? `${state} ${account}` : state, unsent: outbox.map((entry) => entry.scope) }]));
  }

  // What each store records of the browser's session.
  async sessions() {
    return Object.values(await this.devices()).map(({ meta }) => meta.session?.state ?? null);
  }

  close() {
    for (const { engine } of this.replicas.sessions) engine.close();
  }
}

// One browser: its stores, the session its tabs' shared cookie names, and the services, each `oneWay` turns away, which lose
// the end of a session while `endsLost`.
class Browser {
  constructor(services = null) {
    Object.assign(this, { cookie: null, live: new Map(), begun: 0, oneWay: 0, endsLost: false, tabs: [], env: environment() });
    this.env.timers.time = Date.UTC(2026, 0, 2);
    this.services = services ?? productServices(() => this.env.timers.time);
  }

  async crossing() {
    for (let turns = this.oneWay; turns > 0; turns -= 1) await turn();
  }

  // The server signs `account` in, and the browser's cookie names the new session.
  signsIn(account) {
    this.begun += 1;
    this.cookie = `ses_${this.begun}`;
    this.live.set(this.cookie, account);
  }

  // Whose session the server reads in the cookie the request carries as it arrives.
  async readAccount() {
    await this.crossing();
    const session = this.live.has(this.cookie) ? this.cookie : null;
    const read = { user: session && { id: this.live.get(session) }, session,
      pushedReplicas: { roadmapReplica: null, journalReplica: null, gymReplica: null } };
    await this.crossing();
    return read;
  }

  async endSession(id) {
    await this.crossing();
    if (this.endsLost) throw new Error('the request was lost');
    this.live.delete(id);
    await this.crossing();
  }

  transport(tab, { product }) {
    const service = this.services[product];
    return { openLive: () => service.openLive(), request: async (endpoint, request, options) => {
      tab.alive();
      await this.crossing();
      service.account = this.live.get(this.cookie) ?? null;
      const answer = await service.request(endpoint, request, options);
      await this.crossing();
      return answer;
    } };
  }

  async open() {
    const tab = new Tab(this);
    for (const session of tab.replicas.sessions) await tab.open(session);
    this.tabs.push(tab);
    return tab;
  }

  // The browser has its connection, and its tabs give way to one new page.
  async reload() {
    this.close();
    this.env.connect(true);
    return this.open();
  }

  close() {
    for (const tab of this.tabs.splice(0)) tab.close();
  }
}

// A browser whose account A already holds, from another device, a record in each of the products `holds`.
async function browserWhereAHolds(holds) {
  const elsewhere = new Browser();
  const tab = await elsewhere.open();
  await tab.signsIn('A');
  if (holds.includes('roadmap')) await tab.engineOf('roadmap').commit('self/roadmap', roadmap('t_00000000000000aa'));
  if (holds.includes('gym')) await tab.engineOf('gym').commit('self/gym', weighIn('2026-01-01'));
  await until(async () => {
    elsewhere.env.timers.advance(0);
    const devices = await tab.devices();
    return Object.values(devices).every(({ activeReplica }) => activeReplica.outbox.every(({ state }) => state === 'acked'));
  }, 1000);
  elsewhere.close();
  return new Browser(elsewhere.services);
}

// A browser holding signed-out work in each of the products `worked`, and a tab over it, before A signs in.
async function signedOut({ holds, worked }) {
  const browser = await browserWhereAHolds(holds);
  const tab = await browser.open();
  if (worked.includes('roadmap')) await tab.engineOf('roadmap').commit('self/roadmap', roadmap('t_0000000000000001'));
  if (worked.includes('journal')) await tab.engineOf('journal').commit('self/journal', firstPage());
  if (worked.includes('gym')) await tab.engineOf('gym').commit('self/gym', weighIn('2026-01-02'));
  return { browser, tab };
}

// The sign-ins a Cancel is judged on: which products of the account hold records, and where the signed-out work is.
const STORIES = {
  'the first store asks': { holds: ['roadmap'], worked: ['roadmap'] },
  'the last store asks and the first would not': { holds: ['gym'], worked: ['roadmap', 'gym'] },
  'two stores ask': { holds: ['roadmap', 'gym'], worked: ['roadmap', 'journal', 'gym'] },
};

const asks = (outcome) => outcome.question?.parts.map(({ question }) => question.product) ?? [];

// `run` begins once `turns` turns of the event loop have passed.
async function after(turns, run) {
  for (let passed = 0; passed < turns; passed += 1) await turn();
  return run();
}

test('a sign-in puts one question for the signed-out work of every product before any store is bound, and its answer binds them all: Add keeps all of it, Discard takes what the question counted alone', async () => {
  const outcomes = {};
  for (const choice of ['add', 'discard']) {
    const { browser, tab } = await signedOut(STORIES['two stores ask']);

    const asked = await tab.signsIn('A');
    const waiting = await tab.stores();
    const answered = await tab.transitions.answerSignIn(asked.question, choice);

    outcomes[choice] = { asked: asks(asked), waiting: Object.values(waiting).map(({ held }) => held), complete: answered.complete, stores: await tab.stores() };
    browser.close();
  }

  const asked = { asked: ['roadmap', 'gym'], waiting: ['anon', 'anon', 'anon'], complete: true };
  assert.deepEqual(outcomes, {
    add: { ...asked, stores: { roadmap: { held: 'bound A', unsent: ['self/roadmap'] }, journal: { held: 'bound A', unsent: ['self/journal'] },
      gym: { held: 'bound A', unsent: ['self/gym'] } } },
    discard: { ...asked, stores: { roadmap: { held: 'bound A', unsent: [] }, journal: { held: 'bound A', unsent: ['self/journal'] },
      gym: { held: 'bound A', unsent: [] } } },
  });
});

test('a Cancel leaves every store as it was before the sign-in began, in the document that began it, after a reload and from a second tab', async () => {
  for (const [name, story] of Object.entries(STORIES)) for (const from of ['the same document', 'a reload', 'a second tab']) {
    const { browser, tab } = await signedOut(story);
    const before = await tab.stores();
    const asked = await tab.signsIn('A');

    const cancelling = from === 'the same document' ? tab : from === 'a reload' ? await browser.reload() : await browser.open();
    const again = cancelling === tab ? asked : await cancelling.readsAccount();
    const cancelled = await cancelling.transitions.cancelSignIn(again.question);
    const stores = await cancelling.stores();
    const next = await cancelling.readsAccount();

    assert.deepEqual({ asked: asks(again), cancelled, stores, live: [...browser.live.values()], next, settled: await cancelling.stores() },
      { asked: asks(asked), cancelled: true, stores: before, live: [], next: { signedOut: true }, settled: before }, `${name}, from ${from}`);
    browser.close();
  }
});

// The steps `run` takes in a tab over the stores of `story`.
async function stepsOf(story, run) {
  const { browser, tab } = await signedOut(story);
  tab.steps.length = 0;
  await run(tab);
  browser.close();
  return tab.steps;
}

test('a tab that dies after any write of a sign-in, before its question, leaves one the next page asks about, whose Cancel leaves every store as it was', async () => {
  for (const [name, story] of Object.entries(STORIES)) {
    const written = await stepsOf(story, (tab) => tab.signsIn('A'));
    assert.deepEqual(written, ['roadmap', 'journal', 'gym'], name);

    for (let lives = 0; lives <= written.length; lives += 1) {
      const { browser, tab } = await signedOut(story);
      const before = await tab.stores();
      Object.assign(tab, { steps: [], lives });
      await tab.signsIn('A').catch(() => {});

      const next = await browser.reload();
      const asked = await next.readsAccount();
      const cancelled = await next.transitions.cancelSignIn(asked.question);

      assert.deepEqual({ asked: asks(asked).length > 0, cancelled, stores: await next.stores(), live: browser.live.size },
        { asked: true, cancelled: true, stores: before, live: 0 }, `${name}, dead after ${lives} writes`);
      browser.close();
    }
  }
});

test('a tab that dies between the binds of an answer loses nothing: the next page asks about the stores left, and its Add binds them too', async () => {
  const story = STORIES['two stores ask'];
  const binds = await stepsOf(story, async (tab) => {
    const { question } = await tab.signsIn('A');
    tab.steps = [];
    await tab.transitions.answerSignIn(question, 'add');
  });

  const left = [];
  for (let lives = 0; lives <= binds.length; lives += 1) {
    const { browser, tab } = await signedOut(story);
    const { question } = await tab.signsIn('A');
    Object.assign(tab, { steps: [], lives });
    await tab.transitions.answerSignIn(question, 'add').catch(() => {});

    const next = await browser.reload();
    const asked = await next.readsAccount();
    if (asked.question) await next.transitions.answerSignIn(asked.question, 'add');

    left.push({ asked: asks(asked), stores: Object.entries(await next.stores()).map(([product, { held, unsent }]) => [product, held, ...unsent].join(' ')) });
    browser.close();
  }

  const stores = ['roadmap bound A self/roadmap', 'journal bound A self/journal', 'gym bound A self/gym'];
  assert.deepEqual({ binds, left }, { binds: ['roadmap', 'journal', 'gym'],
    left: [{ asked: ['roadmap', 'gym'], stores }, { asked: ['gym'], stores }, { asked: ['gym'], stores }, { asked: [], stores }] });
});

test('a Cancel cut short after any of its steps is ended the same by the next page, which asks nothing; one cut before its first leaves the question', async () => {
  const asked = {};
  for (const [name, story] of Object.entries(STORIES)) {
    const cancel = await stepsOf(story, async (tab) => {
      const { question } = await tab.signsIn('A');
      tab.steps = [];
      await tab.transitions.cancelSignIn(question);
    });

    for (let lives = 0; lives <= cancel.length; lives += 1) {
      const { browser, tab } = await signedOut(story);
      const before = await tab.stores();
      const { question } = await tab.signsIn('A');
      Object.assign(tab, { steps: [], lives });
      await tab.transitions.cancelSignIn(question).catch(() => {});

      const next = await browser.reload();
      const read = await next.readsAccount();
      if (read.question) await next.transitions.cancelSignIn(read.question);

      assert.deepEqual({ stores: await next.stores(), live: browser.live.size }, { stores: before, live: 0 }, `${name}, cut after ${lives} of ${cancel.join(', ')}`);
      if (read.question) (asked[name] ??= []).push(lives);
      browser.close();
    }
  }

  assert.deepEqual(asked, { 'the first store asks': [0], 'the last store asks and the first would not': [0], 'two stores ask': [0] });
});

test('a Cancel whose session the server could not end yet shows the browser signed out, binds nothing, and the next read of the account ends it', async () => {
  const { browser, tab } = await signedOut(STORIES['two stores ask']);
  const before = await tab.stores();
  const { question } = await tab.signsIn('A');
  browser.endsLost = true;

  const cancelled = await tab.transitions.cancelSignIn(question);
  const offline = { read: await tab.readsAccount(), stores: await tab.stores(), sessions: await tab.sessions(), live: browser.live.size };
  browser.endsLost = false;
  const online = { read: await tab.readsAccount(), stores: await tab.stores(), sessions: await tab.sessions(), live: browser.live.size };

  assert.deepEqual({ cancelled, offline, online }, {
    cancelled: true,
    offline: { read: { signedOut: true }, stores: before, sessions: ['owed', 'owed', 'owed'], live: 1 },
    online: { read: { signedOut: true }, stores: before, sessions: ['ended', 'ended', 'ended'], live: 0 },
  });
  browser.close();
});

test('a sign-in on a navigation while an earlier sign-out still owes its end keeps its own session: the owed end names the one it ends', async () => {
  const { browser, tab } = await signedOut({ holds: [], worked: [] });
  await tab.signsIn('A');
  browser.env.connect(false);
  await tab.transitions.finishSignOut('keep', await tab.transitions.beginSignOut());
  const owed = await tab.sessions();

  browser.signsIn('B');
  const next = await browser.reload();
  const read = await next.readsAccount();

  assert.deepEqual({ owed, complete: read.complete, live: [...browser.live], cookie: browser.cookie, held: Object.values(await next.stores()).map(({ held }) => held) },
    { owed: ['owed', 'owed', 'owed'], complete: true, live: [['ses_2', 'B']], cookie: 'ses_2', held: ['bound B', 'bound B', 'bound B'] });
  browser.close();
});

test('a read that found a later sign-in never overwrites the end a store still owes: the sign-out beside it ends its own session first', async () => {
  const { browser, tab } = await signedOut({ holds: [], worked: [] });
  await tab.signsIn('A');
  const other = await browser.open();
  const known = other.seat.knownSessions();
  browser.signsIn('B');
  const read = await browser.readAccount();
  browser.env.connect(false);
  await tab.transitions.finishSignOut('keep', await tab.transitions.beginSignOut());

  const late = await other.takes(read, known);
  const owed = await other.sessions();
  browser.env.connect(true);
  const again = await other.goesOn(late);

  assert.deepEqual({ late, owed, complete: again.complete, live: [...browser.live] },
    { late: { complete: false, superseded: true }, owed: ['owed', 'owed', 'owed'], complete: true, live: [['ses_2', 'B']] });
  browser.close();
});

test('a read of the account that begins at any moment around a Cancel, in a tab that hears of it from no one, binds nothing and fails nothing', async () => {
  const oneWay = 6;
  for (const name of ['the first store asks', 'two stores ask']) {
    const left = [];
    for (let offset = -3 * oneWay; offset <= 2 * oneWay; offset += 3) {
      const { browser, tab } = await signedOut(STORIES[name]);
      const before = await tab.stores();
      const { question } = await tab.signsIn('A');
      const other = await browser.open();
      other.deaf = ['roadmap', 'journal', 'gym'];
      browser.oneWay = oneWay;

      const [cancelled, read] = await Promise.all([after(Math.max(0, -offset), () => tab.transitions.cancelSignIn(question)),
        after(Math.max(0, offset), () => other.goesOn(other.readsAccount()))]);
      browser.oneWay = 0;
      const next = await other.readsAccount();

      const stores = await other.stores();
      if (!cancelled || read.failed || !next.signedOut || browser.live.size || JSON.stringify(stores) !== JSON.stringify(before)) left.push({ offset, cancelled, read, next, stores });
      browser.close();
    }
    assert.deepEqual(left, [], name);
  }
});

test('a read of A from before its Cancel signs no one out once B is signed in, and the tab that made it reads again', async () => {
  for (const [name, story] of Object.entries(STORIES)) {
    const { browser, tab } = await signedOut(story);
    const other = await browser.open();
    other.deaf = ['roadmap', 'journal', 'gym'];
    const known = other.seat.knownSessions();
    const { question } = await tab.signsIn('A');
    const read = await browser.readAccount();
    await tab.transitions.cancelSignIn(question);
    const asked = await tab.signsIn('B');
    if (asked.question) await tab.transitions.answerSignIn(asked.question, 'add');
    const before = await tab.stores();

    const late = await other.takes(read, known);
    const stores = await tab.stores();
    const again = await other.goesOn(late);

    assert.deepEqual({ late, held: Object.values(before).map(({ held }) => held), stores, again: again.complete, rereads: other.rereads },
      { late: { complete: false, superseded: true }, held: ['bound B', 'bound B', 'bound B'], stores: before, again: true, rereads: 1 }, name);
    browser.close();
  }
});

test('an answer and a Cancel in two tabs, at any distance, settle in the first store alone: the one that comes second changes nothing, and says so', async () => {
  const settled = new Set();
  for (const choice of ['add', 'discard']) for (let offset = -80; offset <= 8; offset += 4) {
    const { browser, tab } = await signedOut(STORIES['two stores ask']);
    const before = await tab.stores();
    const { question } = await tab.signsIn('A');
    const other = await browser.open();
    const asked = await other.readsAccount();

    const [cancelled, answered] = await Promise.all([after(Math.max(0, -offset), () => tab.transitions.cancelSignIn(question)),
      after(Math.max(0, offset), () => other.transitions.answerSignIn(asked.question, choice))]);

    const stores = await other.stores();
    const held = [...new Set(Object.values(stores).map((store) => store.held))];
    if (cancelled) assert.deepEqual({ answered, stores, live: browser.live.size }, { answered: { complete: false, superseded: true }, stores: before, live: 0 }, `${choice}, ${offset}`);
    else assert.deepEqual({ complete: answered.complete, held, live: browser.live.size }, { complete: true, held: ['bound A'], live: 1 }, `${choice}, ${offset}`);
    settled.add(cancelled ? 'cancelled' : 'answered');
    browser.close();
  }

  assert.deepEqual([...settled].sort(), ['answered', 'cancelled']);
});

test('a Cancel in a tab that has yet to hear another tab answered the question changes nothing: every store stays bound, and the session stays', async () => {
  const { browser, tab } = await signedOut(STORIES['two stores ask']);
  const { question } = await tab.signsIn('A');
  const other = await browser.open();
  const asked = await other.readsAccount();
  tab.deaf = ['roadmap', 'journal', 'gym'];
  await other.transitions.answerSignIn(asked.question, 'add');

  const cancelled = await tab.transitions.cancelSignIn(question);

  assert.deepEqual({ cancelled, live: [...browser.live.values()], held: Object.values(await tab.stores()).map(({ held }) => held) },
    { cancelled: false, live: ['A'], held: ['bound A', 'bound A', 'bound A'] });
  browser.close();
});

test('two tabs that answer one question alike, at any distance, both end signed in, and neither reads the account more than twice again', async () => {
  const left = [];
  for (const oneWay of [0, 3]) for (let offset = 0; offset <= 24; offset += 2) {
    const { browser, tab } = await signedOut(STORIES['two stores ask']);
    const first = await tab.signsIn('A');
    const other = await browser.open();
    const second = await other.readsAccount();
    browser.oneWay = oneWay;

    const outcomes = await Promise.all([tab.goesOn(tab.transitions.answerSignIn(first.question, 'add')),
      after(offset, () => other.goesOn(other.transitions.answerSignIn(second.question, 'add')))]);

    const stores = Object.values(await tab.stores());
    if (!outcomes.every(({ complete }) => complete) || tab.rereads > 2 || other.rereads > 2 || !stores.every(({ held, unsent }) => held === 'bound A' && unsent.length === 1))
      left.push({ oneWay, offset, outcomes, stores });
    browser.close();
  }
  assert.deepEqual(left, []);
});

test('an answer given before a Cancel is not taken for a sign-in made after it: the tab that gave it asks again', async () => {
  const { browser, tab } = await signedOut(STORIES['two stores ask']);
  const { question } = await tab.signsIn('A');
  const other = await browser.open();
  const asked = await other.readsAccount();
  await tab.transitions.cancelSignIn(question);
  const again = await tab.signsIn('A');

  const stale = await other.transitions.answerSignIn(asked.question, 'discard');
  const read = await other.goesOn(stale);

  assert.deepEqual({ stale, asked: [asks(again), asks(read)], unsent: Object.values(await other.stores()).map(({ unsent }) => unsent.length) },
    { stale: { complete: false, superseded: true }, asked: [['roadmap', 'gym'], ['roadmap', 'gym']], unsent: [1, 1, 1] });
  browser.close();
});

test('work that comes between the question and the first bind is asked about while nothing is bound, and a Cancel there still leaves everything as it was', async () => {
  for (const comes of ['before the answer', 'once every store was asked again']) {
    const { browser, tab } = await signedOut(STORIES['two stores ask']);
    const first = await tab.signsIn('A');
    const writes = () => tab.engineOf('gym').commit('self/gym', weighIn('2026-01-03'));
    let written = comes === 'before the answer' ? writes() : null;
    await written;
    tab.transitions.questions.adoptionAnswer = async () => {
      written ??= writes();
      await written;
      return null;
    };

    const second = await tab.transitions.answerSignIn(first.question, 'discard');
    const waiting = await tab.stores();
    const cancelled = await tab.transitions.cancelSignIn(second.question);

    assert.deepEqual({ asked: [asks(first), asks(second)], waiting, cancelled, stores: await tab.stores() }, { asked: [['roadmap', 'gym'], ['gym']],
      waiting: { roadmap: { held: 'anon', unsent: ['self/roadmap'] }, journal: { held: 'anon', unsent: ['self/journal'] }, gym: { held: 'anon', unsent: ['self/gym', 'self/gym'] } },
      cancelled: true, stores: waiting }, comes);
    browser.close();
  }
});

test('work that comes to a store once another is bound joins the account whole: nothing more is asked, and nothing is dropped', async () => {
  const { browser, tab } = await signedOut(STORIES['two stores ask']);
  const { question } = await tab.signsIn('A');
  const first = standIn(tab.engineOf('roadmap'), ['signIn']);
  tab.replicas.of('roadmap').engine = first;
  const { signIn } = first;
  first.signIn = async (...args) => {
    const result = await signIn(...args);
    await tab.engineOf('gym').commit('self/gym', weighIn('2026-01-03'));
    return result;
  };

  const answered = await tab.transitions.answerSignIn(question, 'discard');

  assert.deepEqual({ complete: answered.complete, stores: await tab.stores() }, { complete: true, stores: {
    roadmap: { held: 'bound A', unsent: [] }, journal: { held: 'bound A', unsent: ['self/journal'] }, gym: { held: 'bound A', unsent: ['self/gym', 'self/gym'] },
  } });
  browser.close();
});

test('a service out of reach holds back only a sign-in whose question needs it: with no signed-out work in its store the account signs in, and with some the sign-in fails and binds nothing', async () => {
  const outcomes = {};
  for (const [name, worked] of [['its store holds no work', ['roadmap']], ['its store holds work', ['roadmap', 'gym']]]) {
    const { browser, tab } = await signedOut({ holds: ['roadmap', 'gym'], worked });
    isOutOfReach(browser.services.gym);

    const signedIn = await tab.signsIn('A');
    if (signedIn.question) await tab.transitions.answerSignIn(signedIn.question, 'add');
    outcomes[name] = { asked: asks(signedIn), failed: signedIn.failed, held: Object.values(await tab.stores()).map(({ held }) => held) };

    comesBack(browser.services.gym);
    outcomes[name].later = asks(await tab.readsAccount());
    browser.close();
  }

  assert.deepEqual(outcomes, {
    'its store holds no work': { asked: ['roadmap'], failed: false, held: ['bound A', 'bound A', 'bound A'], later: [] },
    'its store holds work': { asked: [], failed: true, held: ['anon', 'anon', 'anon'], later: ['roadmap', 'gym'] },
  });
});

test('a store that cannot take note of the session fails the sign-in, binding nothing, and is asked again by the next read alone', async () => {
  const { browser, tab } = await signedOut(STORIES['the first store asks']);
  const before = await tab.stores();
  const gym = standIn(tab.engineOf('gym'), ['hearSession']);
  tab.replicas.of('gym').engine = gym;
  const { hearSession } = gym;
  gym.hearSession = async () => { throw new Error('the write failed'); };

  const unheard = await tab.signsIn('A');
  const stores = await tab.stores();
  gym.hearSession = hearSession;
  const next = await tab.readsAccount();

  assert.deepEqual({ unheard, stores, next: asks(next) }, { unheard: { complete: false, question: null, failed: true }, stores: before, next: ['roadmap'] });
  browser.close();
});

test('a sign-out cut short after any of its steps is finished by the next page, each store\'s unsent work kept with its account', async () => {
  const story = { holds: [], worked: ['roadmap', 'journal', 'gym'] };
  const signsOut = async (tab) => {
    tab.browser.env.connect(false);
    const question = await tab.transitions.beginSignOut();
    tab.steps = [];
    return tab.transitions.finishSignOut('keep', question);
  };
  const steps = await stepsOf(story, async (tab) => {
    await tab.signsIn('A');
    await signsOut(tab);
  });

  const left = [];
  for (let lives = 1; lives <= steps.length; lives += 1) {
    const { browser, tab } = await signedOut(story);
    await tab.signsIn('A');
    const finish = tab.transitions.finishSignOut.bind(tab.transitions);
    tab.transitions.finishSignOut = (...args) => { tab.lives = lives; return finish(...args); };
    await signsOut(tab).catch(() => {});

    const next = await browser.reload();
    const read = await next.readsAccount();
    const stores = await next.stores();
    const dormant = Object.values(await next.devices()).flatMap(({ replicas }) => replicas).filter(({ meta }) => meta.state === 'dormant');
    const kept = dormant.flatMap(({ outbox }) => outbox.map(({ scope }) => scope));

    if (!read.signedOut || browser.live.size || Object.values(stores).some(({ held }) => held !== 'anon') || kept.length !== 3) left.push({ lives, step: steps[lives - 1], read, stores, kept });
    browser.close();
  }
  assert.deepEqual(left, []);
});

// A browser whose sign-out of A was cut short once it took the seat's store: its stores hold no work, and its page is gone.
async function cutSignOut(browser) {
  const tab = await browser.open();
  await tab.signsIn('A');
  const [seat] = tab.replicas.sessions;
  await tab.transitions.finish(seat, 'keep', undefined);
  browser.close();
}

test('a page that looks for a sign-out cut short at any moment of another tab\'s sign-in ends no session and signs no store out, whether that tab signs in from nothing, as the account the cut sign-out was of, or as another', async () => {
  const begins = {
    'from nothing': async () => {},
    'as the account of the cut sign-out': cutSignOut,
    'as another account': async (browser) => {
      const tab = await browser.open();
      await tab.signsIn('B');
      browser.close();
    },
  };

  const left = [];
  for (const [story, begin] of Object.entries(begins)) for (let offset = 0; offset <= 120; offset += 2) {
    const browser = new Browser();
    await begin(browser);
    const [tab, looking] = [await browser.open(), await browser.open()];

    const [read] = await Promise.all([tab.goesOn(tab.signsIn('A')), after(offset, () => looking.transitions.finishCutSignOut())]);
    // A page that reads while the other tab still ends the session of the cut sign-out is signed out until its next read.
    const outcome = read.signedOut ? await tab.readsAccount() : read;

    const held = Object.values(await tab.stores()).map((store) => store.held);
    const sessions = await tab.sessions();
    if (!outcome.complete || ![...browser.live.values()].includes('A') || held.some((each) => each !== 'bound A') || sessions.some((state) => state !== 'held'))
      left.push({ story, offset, outcome, held, sessions, live: [...browser.live.values()] });
    browser.close();
  }
  assert.deepEqual(left, []);
});

test('a page that heard of a sign-in after a sign-out from every store but the seat\'s takes it for no sign-out cut short', async () => {
  const browser = new Browser();
  const first = await browser.open();
  await first.signsIn('A');
  await first.transitions.keepAndSignOut(first.replicas.sessions);

  const page = await browser.reload();
  page.deaf = ['roadmap'];
  const other = await browser.open();
  await other.signsIn('A');
  for (const product of ['journal', 'gym']) await page.engineOf(product).refresh();
  const heard = page.replicas.sessions.map((session) => session.boundAccount());
  page.deaf = [];
  await page.transitions.finishCutSignOut();

  assert.deepEqual({ heard, held: Object.values(await other.stores()).map(({ held }) => held), sessions: await other.sessions(), live: [...browser.live] },
    { heard: [null, 'A', 'A'], held: ['bound A', 'bound A', 'bound A'], sessions: ['held', 'held', 'held'], live: [['ses_2', 'A']] });
  browser.close();
});

test('a sign-out cut short ends no later session of its account: neither one the stores have heard of and not bound to yet, nor one signed in while the page that finishes it waits', async () => {
  const told = new Browser();
  await cutSignOut(told);
  const [signing, looking] = [await told.open(), await told.open()];
  told.signsIn('A');
  await signing.seat.tellSession(await told.readAccount(), signing.seat.knownSessions());
  await looking.transitions.finishCutSignOut();
  const heard = { held: Object.values(await looking.stores()).map(({ held }) => held), live: [...told.live] };
  told.close();

  const signedIn = new Browser();
  await cutSignOut(signedIn);
  const [other, waiting] = [await signedIn.open(), await signedIn.open()];
  let signingIn = null;
  waiting.seat.willChange = () => (signingIn ??= other.signsIn('A'));
  await waiting.transitions.finishCutSignOut();
  const waited = { held: Object.values(await other.stores()).map(({ held }) => held), live: [...signedIn.live] };
  signedIn.close();

  assert.deepEqual({ heard, waited }, {
    heard: { held: ['anon', 'bound A', 'bound A'], live: [['ses_2', 'A']] },
    waited: { held: ['bound A', 'bound A', 'bound A'], live: [['ses_2', 'A']] },
  });
});

test('a change to another account cut short after any of its steps leaves no store with the account that left, though the next page cannot read the account', async () => {
  const browserOfB = async () => {
    const browser = new Browser();
    await (await browser.open()).signsIn('B');
    return { browser, tab: await browser.reload() };
  };
  const { browser: measured, tab: whole } = await browserOfB();
  await whole.signsIn('A');
  const { steps } = whole;
  measured.close();

  const left = [];
  for (let lives = 1; lives <= steps.length; lives += 1) {
    const { browser, tab } = await browserOfB();
    tab.lives = lives;
    await tab.signsIn('A').catch(() => {});

    const next = await browser.reload();
    await next.transitions.finishCutSignOut();
    const held = Object.values(await next.stores()).map((store) => store.held);
    const unmixed = held[0] === 'bound B' ? held.every((each) => each === 'bound B') : !held.includes('bound B');
    if (!unmixed || ![...browser.live.values()].includes('A')) left.push({ lives, step: steps[lives - 1], held, live: [...browser.live.values()] });
    browser.close();
  }
  assert.deepEqual(left, []);
});
