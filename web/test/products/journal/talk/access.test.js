// The check a press of Talk runs (journal-talk.md §4) over played reads: the first row that holds, in order, and what is told and
// reported for it.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { runInNewContext } from 'node:vm';
import { TalkAccess, TalkRefusal, TalkTelemetry, fetchSubscription } from '../../../../src/products/journal/talk/access.js';
import { TalkStanding } from '../../../../src/products/journal/talk/standing.js';

const funded = { capabilities: { transcription: true }, code: 'ok', budgetResetsAt: null };

// A browser's storage as a map, which a test reads whole.
class PlayedStorage {
  constructor() { this.kept = new Map(); }
  getItem(key) { return this.kept.get(key) ?? null; }
  setItem(key, value) { this.kept.set(key, String(value)); }
  removeItem(key) { this.kept.delete(key); }
}

function checking({ session = { account: 'a', paused: false }, subscription = { answer: { windmillOne: true } }, allowance = funded,
  microphone = 'granted', connected = true, timers = globalThis, storage = new PlayedStorage(), talk = 'on' } = {}) {
  const events = [];
  const failures = [];
  const telemetry = new TalkTelemetry({ event: (name, properties) => events.push([name, properties]), report: (operation, tags) => failures.push([operation, tags]) });
  const client = { reads: 0, cleared: 0, forgot: 0, clearPass() { this.cleared += 1; }, forgetPass() { this.forgot += 1; },
    allowance() { this.reads += 1; return typeof allowance === 'function' ? allowance() : Promise.resolve(allowance); } };
  const access = new TalkAccess({ session: () => (typeof session === 'function' ? session() : session), client, telemetry,
    aiServices: { asksAt: (use) => (talk === 'on' ? null : { use }) },
    subscription: async () => subscription, permission: { state: microphone, read: async () => microphone },
    standing: new TalkStanding({ storage: () => storage }), connected: () => connected, timers });
  return { access, client, events, failures, storage };
}

const reasonOf = (refusal) => refusal?.reason ?? null;

test('every check on the account passed answers no refusal and reads the allowance under a new pass', async () => {
  const { access, client, events } = checking();
  assert.equal(await access.check(), null);
  assert.deepEqual([client.reads, client.forgot, events], [1, 1, []]);
});

test('the rows of §4 hold in order, each told once as refused before the take', async () => {
  const rows = [
    [{ session: null }, 'signedOut'],
    [{ connected: false }, 'offline'],
    [{ subscription: { failure: { kind: 'offline', status: null } } }, 'offline'],
    [{ allowance: { failure: { source: 'pass', code: 'client-update-required' } } }, 'updateRequired'],
    [{ subscription: { failure: { kind: 'signedOut', status: 401 } } }, 'signedOut'],
    [{ subscription: { answer: { windmillOne: false } } }, 'noWindmillOne'],
    [{ allowance: { ...funded, capabilities: { transcription: false } } }, 'notFunded'],
    [{ allowance: { ...funded, code: 'subject_exhausted', budgetResetsAt: 1_801_440_000_000 } }, 'allowanceUsed'],
    [{ allowance: { ...funded, code: 'concurrency_exhausted' } }, 'anotherRequest'],
    [{ allowance: { failure: { source: 'transport', code: 'busy' } } }, 'busy'],
    [{ allowance: { failure: { source: 'pass', code: 'anonymous_ai_unavailable' } } }, 'off'],
    [{ microphone: 'denied' }, 'microphone'],
  ];
  for (const [given, reason] of rows) {
    const { access, events } = checking(given);
    assert.equal(reasonOf(await access.check()), reason, JSON.stringify(given));
    assert.equal(events.length, 1);
    assert.equal(events[0][0], 'journal_talk_refused');
    assert.equal(events[0][1].reason, reason);
    assert.equal(events[0][1].phase, 'before');
    assert.equal(events[0][1].open, 'slow');
  }
});

test('an allowance used carries the day its budget returns', async () => {
  const { access } = checking({ allowance: { ...funded, code: 'subject_exhausted', budgetResetsAt: 1_801_440_000_000 } });
  assert.equal((await access.check()).returnsAt, 1_801_440_000_000);
});

test('an allowance code no row names is a defect, reported once with its label and never the code itself', async () => {
  const { access, failures } = checking({ allowance: { ...funded, code: 'something_new' } });
  assert.equal(reasonOf(await access.check()), 'defect');
  assert.deepEqual(failures, [['journal-talk-access', { room: 'journal', failure_kind: 'refusal', door: 'allowance', code: 'other' }]]);
});

test('each door a check reports reaches Sentry named, through the reporter every page uses', async () => {
  const source = await readFile(new URL('../../../../src/telemetry/sentry.js', import.meta.url), 'utf8');
  const sent = [];
  const captureError = runInNewContext(`${source.replaceAll('import.meta.env', 'environment').replace('export function captureError', 'function captureError')}\ncaptureError`, {
    environment: { VITE_SENTRY_DSN: 'https://abc@errors.example/42', PROD: true },
    window: { location: { hostname: 'windmill.works' } },
    crypto: { randomUUID: () => '00000000-0000-0000-0000-000000000001' },
    fetch: (url, request) => { sent.push(JSON.parse(request.body.split('\n')[2])); return Promise.resolve(); },
  });
  const telemetry = new TalkTelemetry({ event: () => {}, report: (operation, tags) => captureError('journal', operation, '', '/journal', tags) });
  const client = { clearPass() {}, forgetPass() {}, allowance: async () => ({ failure: { source: 'pass', code: null } }) };
  const checks = [
    { allowance: async () => ({ ...funded, code: 'something_new' }) },
    { allowance: async () => ({ failure: { source: 'pass', code: null } }) },
    { allowance: async () => ({ ...funded, capabilities: { transcription: false } }), subscription: { failure: { kind: 'unreadable', status: 200 } } },
    { allowance: async () => ({ ...funded, capabilities: { transcription: false } }), subscription: { failure: { kind: 'refused', status: 404 } } },
  ];
  for (const { allowance, subscription = { answer: { windmillOne: true } } } of checks) {
    const access = new TalkAccess({ session: () => ({ account: 'a', paused: false }), client: { ...client, allowance }, telemetry,
      aiServices: { asksAt: () => null }, subscription: async () => subscription, permission: { state: 'granted', read: async () => 'granted' },
      standing: new TalkStanding({ storage: () => new PlayedStorage() }), connected: () => true });
    await access.check();
  }
  assert.deepEqual(sent.map(({ tags }) => tags), [
    { room: 'journal', failure_kind: 'refusal', door: 'allowance', code: 'other', kind: 'journal' },
    { room: 'journal', failure_kind: 'transport', door: 'pass', kind: 'journal' },
    { room: 'journal', failure_kind: 'decode', door: 'subscription', status: '200', kind: 'journal' },
    { room: 'journal', failure_kind: 'http', door: 'subscription', status: '404', kind: 'journal' },
  ]);
});

test('an allowance read that does not answer in time is busy', async () => {
  const timers = { setTimeout: (callback) => setImmediate(callback), clearTimeout() {} };
  const { access } = checking({ allowance: () => new Promise(() => {}), timers });
  assert.equal(reasonOf(await access.check()), 'busy');
});

test('presses made while a check runs share it, and an account that changed meanwhile is checked again under a new pass', async () => {
  let account = 'a';
  let release;
  const { access, client } = checking({ session: () => ({ account, paused: false }), allowance: () => new Promise((resolve) => { release = resolve; }) });
  const first = access.check();
  const second = access.check();
  assert.equal(first, second);
  await new Promise((resolve) => setImmediate(resolve));
  account = 'b';
  release(funded);
  await new Promise((resolve) => setImmediate(resolve));
  release(funded);
  assert.equal(await first, null);
  assert.deepEqual([client.reads, client.cleared], [2, 1]);
});

test('the subscription is read with the cookie, and each way it fails is named', async () => {
  const timers = { setTimeout: () => 0, clearTimeout() {} };
  const answering = (response) => fetchSubscription({ base: 'https://api', timers, fetch: async (url, init) => {
    assert.deepEqual([url, init.credentials, init.cache], ['https://api/v1/subscription', 'include', 'no-store']);
    if (response === null) throw new TypeError('offline');
    return response;
  } });
  const json = (status, body) => ({ status, ok: status < 300, json: async () => body });
  assert.deepEqual(await answering(null), { failure: { kind: 'offline', status: null } });
  assert.deepEqual(await answering(json(401, null)), { failure: { kind: 'signedOut', status: 401 } });
  assert.deepEqual(await answering(json(503, null)), { failure: { kind: 'refused', status: 503 } });
  assert.deepEqual(await answering(json(200, { windmillOne: true })), { failure: { kind: 'unreadable', status: 200 } });
});

test('a take’s end code reads as its row, and a cut Talk tells by its code reads as none', () => {
  const allowance = { budgetResetsAt: 1_801_440_000_000 };
  assert.deepEqual(['funding_required', 'subject_exhausted', 'busy', 'paused', 'client-update-required', 'offline', 'idle', 'unheard_of']
    .map((code) => TalkRefusal.endCode(code, allowance)?.reason ?? null),
  ['notFunded', 'allowanceUsed', 'busy', 'off', 'updateRequired', 'offline', null, null]);
  assert.equal(TalkRefusal.endCode('subject_exhausted', allowance).returnsAt, 1_801_440_000_000);
});

test('a press opens quick only with Talk turned on, signed in and online, the microphone granted, and this browser’s last check found Talk funded for the account', async () => {
  const { access, storage } = checking();
  assert.equal(access.opensQuick(), false);
  assert.equal(await access.check(), null);
  assert.deepEqual([...storage.kept], [['journalTalkStanding', JSON.stringify({ account: 'a', quick: true })]]);
  assert.equal(access.opensQuick(), true);
  const elsewhere = [
    { session: { account: 'b', paused: false } },
    { session: { account: 'a', paused: true } },
    { session: null },
    { connected: false },
    { microphone: 'prompt' },
    { microphone: null },
    { talk: 'unasked' },
  ];
  for (const given of elsewhere) {
    const other = checking({ ...given, storage });
    assert.equal(other.access.opensQuick(), false, JSON.stringify(given));
  }
});

test('a check that finds Talk unfunded, the allowance used, no Windmill One or the subscription unread keeps the account slow', async () => {
  const rows = [
    { allowance: { ...funded, capabilities: { transcription: false } } },
    { allowance: { ...funded, code: 'subject_exhausted', budgetResetsAt: null } },
    { subscription: { answer: { windmillOne: false } } },
    { subscription: { failure: { kind: 'refused', status: 503 } } },
    { allowance: { failure: { source: 'transport', code: 'busy' } } },
  ];
  for (const given of rows) {
    const storage = new PlayedStorage();
    storage.setItem('journalTalkStanding', JSON.stringify({ account: 'a', quick: true }));
    const { access } = checking({ ...given, storage });
    await access.check();
    assert.deepEqual([...storage.kept], [['journalTalkStanding', JSON.stringify({ account: 'a', quick: false })]], JSON.stringify(given));
  }
});

test('a check whose account changed under its reads keeps no standing for the account it began under', async () => {
  let account = 'a';
  const storage = new PlayedStorage();
  const { access } = checking({ storage, session: () => ({ account, paused: false }), allowance: () => {
    account = 'b';
    return Promise.resolve(funded);
  } });
  await access.check({ quick: true });
  assert.deepEqual([...storage.kept], [['journalTalkStanding', JSON.stringify({ account: 'b', quick: true })]]);
});

test('a check no press waits on any longer tells, keeps and reads nothing more, and one a later press joined goes on for it', async () => {
  let account = 'a';
  let release;
  const storage = new PlayedStorage();
  storage.setItem('journalTalkStanding', JSON.stringify({ account: 'a', quick: true }));
  const { access, client, events } = checking({ storage, session: () => ({ account, paused: false }),
    subscription: { answer: { windmillOne: false } }, allowance: () => new Promise((resolve) => { release = resolve; }) });
  let waits = true;
  const answer = access.check({ quick: true, current: () => waits });
  await new Promise((resolve) => setImmediate(resolve));
  waits = false;
  account = 'b';
  release(funded);
  assert.deepEqual([await answer, client.reads, events, [...storage.kept]],
    [null, 1, [], [['journalTalkStanding', JSON.stringify({ account: 'a', quick: true })]]]);

  account = 'a';
  let first = true;
  const shared = access.check({ current: () => first });
  const joined = access.check({ current: () => true });
  await new Promise((resolve) => setImmediate(resolve));
  first = false;
  release(funded);
  assert.deepEqual([shared, reasonOf(await joined), events.map(([, properties]) => properties.reason)], [joined, 'noWindmillOne', ['noWindmillOne']]);
});

test('a subscription read the server answers 401 keeps the standing it found', async () => {
  const storage = new PlayedStorage();
  storage.setItem('journalTalkStanding', JSON.stringify({ account: 'a', quick: true }));
  const { access } = checking({ storage, subscription: { failure: { kind: 'signedOut', status: 401 } } });
  assert.equal(reasonOf(await access.check()), 'signedOut');
  assert.deepEqual([...storage.kept], [['journalTalkStanding', JSON.stringify({ account: 'a', quick: true })]]);
});

test('a quick press’s refusal is told as quick', async () => {
  const { access, events } = checking({ subscription: { answer: { windmillOne: false } } });
  await access.check({ quick: true });
  assert.deepEqual(events, [['journal_talk_refused', { reason: 'noWindmillOne', phase: 'before', open: 'quick' }]]);
});
