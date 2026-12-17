import assert from 'node:assert/strict';
import test from 'node:test';
import { HttpAccountDoor } from '../../../src/platform/ai-services/accountDoor.js';
import { AiServices } from '../../../src/platform/ai-services/aiServices.js';

// A page's store over a played account door: the account's answers as the door keeps them, last writer wins, every request
// the door took, and a browser's storage, window and telemetry the test reads.
function page({ account = { coach: unasked(), talk: unasked(), echoes: unasked() }, kept = null, now = 1797000000000 } = {}) {
  const door = { stored: structuredClone(account), requests: [], reachable: true, refusal: null };
  const fetch = async (url, init) => {
    const path = new URL(url).pathname;
    door.requests.push({ method: init.method, path, credentials: init.credentials, body: init.body === undefined ? null : JSON.parse(init.body) });
    if (!door.reachable) throw new TypeError('Failed to fetch');
    if (door.refusal !== null) return { status: door.refusal.status, json: async () => ({ code: door.refusal.code }) };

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
    storage,
    kept: () => JSON.parse(storage.get('windmill:ai-services') ?? 'null'),
    asking: () => {
      const ask = store.getSnapshot().asking;
      return ask === null ? null : { feature: ask.feature, kind: ask.kind };
    },
    window: (type, event = {}) => listeners.get(type)(event),
    idle: async () => {
      await store.idle();
      await new Promise((resolve) => setImmediate(resolve));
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
  assert.deepEqual(browser.asking(), { feature: 'coach', kind: 'ask' });

  browser.store.answer('turn_on');

  assert.equal(await sent, true);
  assert.equal(browser.asking(), null);
  assert.deepEqual(browser.kept(), {
    answers: { coach: on(1797000000000), talk: unasked(), echoes: unasked() }, givenSignedOut: ['coach'], pending: null, mirrorsSession: false,
  });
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

test('an ask raised while another feature\'s stands waits its turn, and one withdrawn before its turn is never shown', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const sent = browser.store.ask('send-to-coach');
  const pressed = browser.store.ask('press-talk', { signal: AbortSignal.abort() });
  const leaving = new AbortController();
  const pressedAgain = browser.store.ask('press-talk', { signal: leaving.signal });
  const opened = browser.store.ask('open-journal');
  await browser.idle();
  assert.deepEqual(browser.asking(), { feature: 'coach', kind: 'ask' });

  leaving.abort();
  browser.store.answer('not_now');
  assert.deepEqual(browser.asking(), { feature: 'echoes', kind: 'blocking' });

  browser.store.answer('leave_off');

  assert.deepEqual([await sent, await pressed, await pressedAgain, await opened], [false, false, false, false]);
  assert.equal(browser.asking(), null);
  assert.deepEqual(browser.events, [
    { name: 'ai_consent_shown', props: { feature: 'coach' } },
    { name: 'ai_consent_answered', props: { feature: 'coach', answer: 'not_now' } },
    { name: 'ai_consent_shown', props: { feature: 'echoes' } },
    { name: 'ai_consent_answered', props: { feature: 'echoes', answer: 'leave_off' } },
    { name: 'ai_consent_changed', props: { feature: 'echoes', to: 'off', where: 'ask' } },
  ]);
});

test('at sign-in the account\'s answers stand, and what it never answered takes only what this browser was told signed out', async () => {
  const browser = page({
    account: { coach: off(1797000060000), talk: unasked(), echoes: unasked() },
    kept: {
      answers: { coach: on(1797000120000), talk: on(1797000000000), echoes: off(1797000000000) },
      givenSignedOut: ['coach', 'echoes'],
      pending: null,
    },
  });

  browser.store.signedInAs('account-A');
  await browser.idle();

  assert.deepEqual(browser.door.requests, [
    { method: 'GET', path: '/v1/me/ai-services', credentials: 'include', body: null },
    { method: 'PUT', path: '/v1/me/ai-services/echoes', credentials: 'include', body: off(1797000000000) },
  ]);
  assert.deepEqual(browser.kept(), {
    answers: { coach: off(1797000060000), talk: unasked(), echoes: off(1797000000000) }, givenSignedOut: [], pending: null, mirrorsSession: true,
  });
});

test('an account\'s answers stand through sign-out, and the next account that never answered is asked, not handed them', async () => {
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
    'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/coach', 'GET /v1/me/ai-services',
  ]);
  assert.deepEqual(browser.door.stored, { coach: unasked(), talk: unasked(), echoes: unasked() });
  assert.deepEqual(browser.kept(), { answers: { coach: unasked(), talk: unasked(), echoes: unasked() }, givenSignedOut: [], pending: null, mirrorsSession: true });

  const ask = browser.store.asksAt('send-to-coach');
  assert.deepEqual({ feature: ask.feature, kind: ask.kind }, { feature: 'coach', kind: 'ask' });
});

test('a read that fails after sign-in leaves the answers the browser kept from another account unused, and the use asks', async () => {
  const browser = page({
    kept: { answers: { coach: on(1797000000000), talk: on(1797000000000), echoes: off(1797000000000) }, givenSignedOut: ['talk'], pending: null },
  });

  browser.door.reachable = false;
  browser.store.signedInAs('account-B');
  const sent = browser.store.ask('send-to-coach');
  await browser.idle();

  assert.deepEqual({ asking: browser.asking(), talk: browser.store.asksAt('press-talk'), kept: browser.kept(), reports: browser.reports }, {
    asking: { feature: 'coach', kind: 'ask' },
    talk: null,
    kept: { answers: { coach: unasked(), talk: on(1797000000000), echoes: unasked() }, givenSignedOut: ['talk'], pending: null, mirrorsSession: false },
    reports: [],
  });

  browser.store.answer('not_now');
  assert.equal(await sent, false);
});

test('an offline reload of a signed-in page keeps the answers the account\'s last read left, and nothing asks', async () => {
  const before = page({ account: { coach: on(1797000000000), talk: unasked(), echoes: off(1797000000000) } });
  before.store.signedInAs('account-A');
  await before.idle();

  const reloaded = page({ kept: before.kept() });
  reloaded.door.reachable = false;
  reloaded.store.signedInAs('account-A');
  const opened = reloaded.store.ask('open-journal');
  await reloaded.idle();

  assert.deepEqual({ opened: await opened, coach: reloaded.store.asksAt('send-to-coach'), kept: reloaded.kept(), events: reloaded.events }, {
    opened: true,
    coach: null,
    kept: { answers: { coach: on(1797000000000), talk: unasked(), echoes: off(1797000000000) }, givenSignedOut: [], pending: null, mirrorsSession: true },
    events: [],
  });
});

test('a page that opens signed in after the browser was seen signed out or began a sign-in, as Google\'s return does, asks before the read lands', async () => {
  const before = page({ account: { coach: on(1797000000000), talk: unasked(), echoes: off(1797000000000) } });
  before.store.signedInAs('account-A');
  await before.idle();
  before.store.signedInAs(null);

  const returned = page({ kept: before.kept() });
  returned.door.reachable = false;
  returned.store.signedInAs('account-B');
  const coachAfterSignOut = returned.store.asksAt('send-to-coach');

  const started = page({ account: { coach: on(1797000000000), talk: unasked(), echoes: off(1797000000000) } });
  started.store.signedInAs('account-A');
  await started.idle();
  started.store.signInStarts();

  const startedReturn = page({ kept: started.kept() });
  startedReturn.door.reachable = false;
  startedReturn.store.signedInAs('account-B');
  const coachAfterStart = startedReturn.store.asksAt('send-to-coach');

  assert.deepEqual({
    afterSignOut: { feature: coachAfterSignOut.feature, kept: returned.kept() },
    afterStart: { feature: coachAfterStart.feature, kept: startedReturn.kept() },
  }, {
    afterSignOut: { feature: 'coach', kept: { answers: { coach: unasked(), talk: unasked(), echoes: unasked() }, givenSignedOut: [], pending: null, mirrorsSession: false } },
    afterStart: { feature: 'coach', kept: { answers: { coach: unasked(), talk: unasked(), echoes: unasked() }, givenSignedOut: [], pending: null, mirrorsSession: false } },
  });
});

test('an answer that finds no connection waits in this browser and is written once when the tab returns online', async () => {
  const browser = page();
  browser.store.signedInAs('account-A');
  await browser.idle();

  browser.door.reachable = false;
  browser.store.set('talk', true);
  await browser.idle();
  assert.deepEqual(browser.kept(), {
    answers: { coach: unasked(), talk: on(1797000000000), echoes: unasked() }, givenSignedOut: [], pending: { account: 'account-A', features: ['talk'] }, mirrorsSession: true,
  });

  browser.door.reachable = true;
  browser.window('online');
  browser.window('focus');
  await browser.idle();

  assert.deepEqual(browser.door.requests.map((request) => `${request.method} ${request.path}`), [
    'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/talk', 'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/talk',
  ]);
  assert.deepEqual(browser.door.stored, { coach: unasked(), talk: on(1797000000000), echoes: unasked() });
  assert.deepEqual(browser.kept(), {
    answers: { coach: unasked(), talk: on(1797000000000), echoes: unasked() }, givenSignedOut: [], pending: null, mirrorsSession: true,
  });
  assert.deepEqual(browser.reports, []);
});

test('an answer still waiting for one account when another signs in is dropped and told, never written into the other', async () => {
  const browser = page();
  browser.store.signedInAs('account-A');
  await browser.idle();

  browser.door.reachable = false;
  browser.store.set('coach', true);
  await browser.idle();

  browser.door.reachable = true;
  browser.store.signedInAs('account-B');
  await browser.idle();

  assert.deepEqual(browser.door.requests.map((request) => `${request.method} ${request.path}`), [
    'GET /v1/me/ai-services', 'PUT /v1/me/ai-services/coach', 'GET /v1/me/ai-services',
  ]);
  assert.deepEqual(browser.kept(), { answers: { coach: unasked(), talk: unasked(), echoes: unasked() }, givenSignedOut: [], pending: null, mirrorsSession: true });
  assert.deepEqual(browser.events.at(-1), { name: 'ai_consent_dropped', props: { feature: 'coach' } });
});

test('the journal waits for the account\'s first read and does not ask where the account left echoes off elsewhere', async () => {
  const browser = page({ account: { coach: unasked(), talk: unasked(), echoes: off(1797000000000) } });

  const opened = browser.store.ask('open-journal');
  browser.store.signedInAs('account-A');

  assert.equal(await opened, true);
  assert.equal(browser.asking(), null);
  assert.deepEqual(browser.events, []);
});

test('a journal left before its ask is answered takes the ask down, answered nothing, and the next opening asks again', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const leaving = new AbortController();
  const opened = browser.store.ask('open-journal', { signal: leaving.signal });
  await browser.idle();
  const asked = browser.asking();
  leaving.abort();
  assert.equal(await opened, false);
  assert.deepEqual({ asked, asking: browser.asking(), kept: browser.kept() },
    { asked: { feature: 'echoes', kind: 'blocking' }, asking: null, kept: null });

  assert.equal(await browser.store.ask('open-journal', { signal: AbortSignal.abort() }), false);
  assert.equal(browser.asking(), null);

  browser.store.ask('open-journal');
  await browser.idle();
  assert.deepEqual(browser.asking(), { feature: 'echoes', kind: 'blocking' });
  assert.deepEqual(browser.events, [
    { name: 'ai_consent_shown', props: { feature: 'echoes' } },
    { name: 'ai_consent_shown', props: { feature: 'echoes' } },
  ]);
});

test('a read the door refuses is reported, while a lost one, an ended session and a door not yet there are quiet', async () => {
  const browser = page();

  browser.door.reachable = false;
  browser.store.signedInAs('account-A');
  await browser.idle();

  browser.door.reachable = true;
  browser.door.refusal = { status: 401, code: 'unauthenticated' };
  browser.window('online');
  await browser.idle();

  browser.door.refusal = { status: 404, code: undefined };
  browser.window('focus');
  await browser.idle();

  browser.door.refusal = { status: 404, code: 'unknown-feature' };
  browser.window('focus');
  await browser.idle();

  browser.door.refusal = { status: 503, code: 'unavailable' };
  browser.window('focus');
  await browser.idle();

  assert.deepEqual(browser.reports, [
    { operation: 'ai-services-read', tags: { failure_kind: 'refused', status: '404' } },
    { operation: 'ai-services-read', tags: { failure_kind: 'refused', status: '503' } },
  ]);
});

test('an answer another tab gave is drawn here', async () => {
  const browser = page();
  browser.store.signedInAs(null);

  const another = { answers: { coach: unasked(), talk: unasked(), echoes: on(1797000000000) }, givenSignedOut: ['echoes'], pending: null };
  browser.storage.set('windmill:ai-services', JSON.stringify(another));
  browser.window('storage', { key: 'windmill:ai-services' });

  assert.deepEqual(browser.store.getSnapshot().answers.switches(), [
    { feature: 'coach', on: false }, { feature: 'talk', on: false }, { feature: 'echoes', on: true },
  ]);
});
