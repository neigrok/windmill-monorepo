// The check a press of Talk runs (journal-talk.md §4) over played reads: the first row that holds, in order, and what is told and
// reported for it.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { runInNewContext } from 'node:vm';
import { TalkAccess, TalkRefusal, TalkTelemetry, readStanding } from '../../../../src/products/journal/talk/access.js';

const funded = { capabilities: { transcription: true }, code: 'ok', budgetResetsAt: null };

function checking({ session = { account: 'a', paused: false }, standing = { answer: { windmillOne: true } }, allowance = funded,
  microphone = 'granted', connected = true, timers = globalThis } = {}) {
  const events = [];
  const failures = [];
  const telemetry = new TalkTelemetry({ event: (name, properties) => events.push([name, properties]), report: (operation, tags) => failures.push([operation, tags]) });
  const client = { reads: 0, cleared: 0, forgot: 0, clearPass() { this.cleared += 1; }, forgetPass() { this.forgot += 1; },
    allowance() { this.reads += 1; return typeof allowance === 'function' ? allowance() : Promise.resolve(allowance); } };
  const access = new TalkAccess({ session: () => (typeof session === 'function' ? session() : session), client, telemetry,
    standing: async () => standing, microphone: async () => microphone, connected: () => connected, timers });
  return { access, client, events, failures };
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
    [{ standing: { failure: { kind: 'offline', status: null } } }, 'offline'],
    [{ allowance: { failure: { source: 'pass', code: 'client-update-required' } } }, 'updateRequired'],
    [{ standing: { failure: { kind: 'signedOut', status: 401 } } }, 'signedOut'],
    [{ standing: { answer: { windmillOne: false } } }, 'noWindmillOne'],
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
    { allowance: async () => ({ ...funded, capabilities: { transcription: false } }), standing: { failure: { kind: 'unreadable', status: 200 } } },
    { allowance: async () => ({ ...funded, capabilities: { transcription: false } }), standing: { failure: { kind: 'refused', status: 404 } } },
  ];
  for (const { allowance, standing = { answer: { windmillOne: true } } } of checks) {
    const access = new TalkAccess({ session: () => ({ account: 'a', paused: false }), client: { ...client, allowance }, telemetry,
      standing: async () => standing, microphone: async () => 'granted', connected: () => true });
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
  const answering = (response) => readStanding({ base: 'https://api', timers, fetch: async (url, init) => {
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
