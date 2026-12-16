import assert from 'node:assert/strict';
import test from 'node:test';
import { AiServices, HttpAccountDoor } from '../../../src/platform/ai-services/aiServices.js';

// A page's store over a played account door: the account's answers as the door keeps them, last writer wins, every request
// the door took, and a browser's storage, window and telemetry the test reads.
function page({ account = { coach: unasked(), talk: unasked(), echoes: unasked() }, kept = null, now = 1797000000000 } = {}) {
  const door = { stored: structuredClone(account), requests: [], reachable: true, status: 200 };
  const fetch = async (url, init) => {
    const path = new URL(url).pathname;
    door.requests.push({ method: init.method, path, credentials: init.credentials, body: init.body === undefined ? null : JSON.parse(init.body) });
    if (!door.reachable) throw new TypeError('Failed to fetch');
    if (door.status !== 200) return { status: door.status, json: async () => ({ code: 'unavailable' }) };

    if (init.method === 'PUT') {
      const feature = path.split('/').at(-1);
      const written = JSON.parse(init.body);
      const held = door.stored[feature];
      if (held.answer === 'unasked' || written.answeredAt > held.answeredAt) door.stored[feature] = written;
    }
    return { status: 200, json: async () => structuredClone(door.stored) };
  };

  const storage = new Map(kept === null ? [] : [['windmill:ai-services', JSON.stringify(kept)]]);
  const listeners = new Map();
  const events = [];
  const reports = [];
  const store = new AiServices({
    door: new HttpAccountDoor({ base: 'https://windmill.test', fetch }),
    storage: { getItem: (key) => storage.get(key) ?? null, setItem: (key, value) => storage.set(key, value) },
    events: { addEventListener: (type, listener) => listeners.set(type, listener) },
    clock: () => now,
    track: (name, props) => events.push({ name, props }),
    report: (operation, tags) => reports.push({ operation, tags }),
  });
  return {
    store,
    door,
    events,
    reports,
    kept: () => JSON.parse(storage.get('windmill:ai-services') ?? 'null'),
    window: (type, event = {}) => listeners.get(type)(event),
    // Every request the store queued has been answered, the writes a read queued among them.
    idle: async () => {
      for (let queue = null; queue !== store.queue;) {
        queue = store.queue;
        await queue;
        await new Promise((resolve) => setImmediate(resolve));
      }
    },
  };
}

const unasked = () => ({ answer: 'unasked', answeredAt: null });
const on = (answeredAt) => ({ answer: 'on', answeredAt });
const off = (answeredAt) => ({ answer: 'off', answeredAt });

test('signed out, Turn on keeps Coach on in this browser alone, and the send goes on with no second press', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const sent = browser.store.ask('send-to-coach');
  await browser.idle();
  assert.deepEqual(browser.store.getSnapshot().asking?.toJSON(), { feature: 'coach', kind: 'ask' });

  browser.store.answer('turn_on');

  assert.equal(await sent, true);
  assert.equal(browser.store.getSnapshot().asking, null);
  assert.deepEqual(browser.kept(), { answers: { coach: on(1797000000000), talk: unasked(), echoes: unasked() }, pending: null });
  assert.deepEqual(browser.door.requests, []);
  assert.deepEqual(browser.events, [
    { name: 'ai_consent_shown', props: { feature: 'coach' } },
    { name: 'ai_consent_answered', props: { feature: 'coach', answer: 'turn_on' } },
    { name: 'ai_consent_changed', props: { feature: 'coach', to: 'on', where: 'ask' } },
  ]);
});

test('Not now and a dismissed ask record nothing, and the next press asks again', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const first = browser.store.ask('press-talk');
  await browser.idle();
  browser.store.answer('not_now');
  const second = browser.store.ask('press-talk');
  await browser.idle();
  browser.store.answer('dismissed');

  assert.deepEqual([await first, await second], [false, false]);
  assert.equal(browser.kept(), null);
  assert.deepEqual(browser.events, [
    { name: 'ai_consent_shown', props: { feature: 'talk' } },
    { name: 'ai_consent_answered', props: { feature: 'talk', answer: 'not_now' } },
    { name: 'ai_consent_shown', props: { feature: 'talk' } },
    { name: 'ai_consent_answered', props: { feature: 'talk', answer: 'dismissed' } },
  ]);
});

test('at sign-in the account\'s answers stand, and what the account never answered is taken from this browser and written', async () => {
  const browser = page({
    account: { coach: off(1797000060000), talk: on(1797000060000), echoes: unasked() },
    kept: { answers: { coach: on(1797000120000), talk: unasked(), echoes: off(1797000000000) }, pending: null },
  });

  browser.store.signedInAs('account-A');
  await browser.idle();

  assert.deepEqual(browser.door.requests, [
    { method: 'GET', path: '/v1/me/ai-services', credentials: 'include', body: null },
    { method: 'PUT', path: '/v1/me/ai-services/echoes', credentials: 'include', body: off(1797000000000) },
  ]);
  assert.deepEqual(browser.kept(), { answers: { coach: off(1797000060000), talk: on(1797000060000), echoes: off(1797000000000) }, pending: null });
  assert.deepEqual(browser.store.getSnapshot().answers.switches(), [
    { feature: 'coach', on: false }, { feature: 'talk', on: true }, { feature: 'echoes', on: false },
  ]);
});

test('an answer that finds no connection waits in this browser until the tab\'s return writes it', async () => {
  const browser = page();
  browser.store.signedInAs('account-A');
  await browser.idle();

  browser.door.reachable = false;
  browser.store.set('talk', true);
  await browser.idle();

  assert.deepEqual(browser.kept(), { answers: { coach: unasked(), talk: on(1797000000000), echoes: unasked() }, pending: { account: 'account-A', features: ['talk'] } });

  browser.door.reachable = true;
  browser.window('focus');
  await browser.idle();

  assert.deepEqual(browser.door.requests.map((request) => `${request.method} ${request.path}`), [
    'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/talk', 'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/talk',
  ]);
  assert.deepEqual(browser.door.stored, { coach: unasked(), talk: on(1797000000000), echoes: unasked() });
  assert.deepEqual(browser.kept(), { answers: { coach: unasked(), talk: on(1797000000000), echoes: unasked() }, pending: null });
  assert.deepEqual(browser.reports, []);
});

test('the journal waits for the account\'s first read and does not ask where the account left echoes off elsewhere', async () => {
  const browser = page({ account: { coach: unasked(), talk: unasked(), echoes: off(1797000000000) } });

  const opened = browser.store.ask('open-journal');
  browser.store.signedInAs('account-A');

  assert.equal(await opened, true);
  assert.equal(browser.store.getSnapshot().asking, null);
  assert.deepEqual(browser.events, []);
});

test('a journal left before its ask is answered takes the ask down, answered nothing, and the next opening asks again', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const leaving = new AbortController();
  const opened = browser.store.ask('open-journal', { signal: leaving.signal });
  await browser.idle();
  const asked = browser.store.getSnapshot().asking?.toJSON();
  leaving.abort();
  assert.equal(await opened, false);
  assert.deepEqual({ asked, asking: browser.store.getSnapshot().asking, kept: browser.kept() },
    { asked: { feature: 'echoes', kind: 'blocking' }, asking: null, kept: null });

  const left = new AbortController();
  left.abort();
  assert.equal(await browser.store.ask('open-journal', { signal: left.signal }), false);
  assert.equal(browser.store.getSnapshot().asking, null);

  browser.store.ask('open-journal');
  await browser.idle();
  assert.deepEqual(browser.store.getSnapshot().asking?.toJSON(), { feature: 'echoes', kind: 'blocking' });
  assert.deepEqual(browser.events, [
    { name: 'ai_consent_shown', props: { feature: 'echoes' } },
    { name: 'ai_consent_shown', props: { feature: 'echoes' } },
  ]);
});

test('the answers stand through sign-out, and the next account that never answered takes them', async () => {
  const browser = page();
  browser.store.signedInAs('account-A');
  await browser.idle();
  browser.store.set('coach', true);
  await browser.idle();

  browser.store.signedInAs(null);
  assert.equal(browser.store.asksAt('send-to-coach'), null);

  browser.door.stored = { coach: unasked(), talk: unasked(), echoes: unasked() };
  browser.store.signedInAs('account-B');
  await browser.idle();

  assert.deepEqual(browser.door.requests.map((request) => `${request.method} ${request.path}`), [
    'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/coach', 'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/coach',
  ]);
  assert.deepEqual(browser.door.stored, { coach: on(1797000000000), talk: unasked(), echoes: unasked() });
});

test('a read the door refuses is reported, while a lost one and an ended session are quiet', async () => {
  const browser = page();

  browser.door.reachable = false;
  browser.store.signedInAs('account-A');
  await browser.idle();

  browser.door.reachable = true;
  browser.door.status = 401;
  browser.window('online');
  await browser.idle();

  browser.door.status = 503;
  browser.window('focus');
  await browser.idle();

  assert.deepEqual(browser.reports, [{ operation: 'ai-services-read', tags: { failure_kind: 'refused', status: '503' } }]);
});

test('an answer another tab gave is drawn here', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const another = { answers: { coach: unasked(), talk: unasked(), echoes: on(1797000000000) }, pending: null };
  browser.store.storage.setItem('windmill:ai-services', JSON.stringify(another));
  browser.window('storage', { key: 'windmill:ai-services' });

  assert.deepEqual(browser.store.getSnapshot().answers.switches(), [
    { feature: 'coach', on: false }, { feature: 'talk', on: false }, { feature: 'echoes', on: true },
  ]);
});
