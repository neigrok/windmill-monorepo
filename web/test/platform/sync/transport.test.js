import assert from 'node:assert/strict';
import test from 'node:test';
import { HttpTransport, LiveChannel } from '../../../src/platform/sync/transport.js';
import { FakeTimers, tick } from './fakes.js';

test('HTTP carriers use schema v4, credentials, canonical JSON and bounded timeout', async () => {
  const timers = new FakeTimers(), requests = [];
  const transport = new HttpTransport({ schema: 4, base: 'https://example.test', timers,
    reading: () => ({ wall: timers.time, mono: timers.time, boot: '1' }),
    fetch: async (url, options) => { requests.push({ url, options }); return new Response('{"serverTime":1000,"epoch":"e","as":null}', { status: 200 }); } });
  const out = await transport.request('pull', { z: 1, a: 'secret' });
  assert.equal(requests[0].url, 'https://example.test/v1/sync/pull');
  assert.equal(requests[0].options.headers['Sync-Schema'], '4');
  assert.equal(requests[0].options.body, '{"a":"secret","z":1}');
  assert.equal(requests[0].options.credentials, 'include');
  assert.equal(out.response.status, 200);
  assert.deepEqual(out.timing, { send: { wall: 1000, mono: 1000, boot: '1' }, recv: { wall: 1000, mono: 1000, boot: '1' } });
  assert.equal(timers.tasks.size, 0);
});

test('timeout and leadership cancellation abort HTTP; raw error messages never reach telemetry', async () => {
  const timers = new FakeTimers(); let aborted = 0;
  const transport = new HttpTransport({ schema: 4, timers, reading: () => ({ wall: 0, mono: 0, boot: '1' }),
    fetch: (_url, { signal }) => new Promise((resolve, reject) => signal.addEventListener('abort', () => {
      aborted++; reject(new DOMException('secret token', 'AbortError'));
    })) });
  const request = transport.request('hello');
  timers.advance(60_000);
  await assert.rejects(request, { name: 'AbortError' });
  const controller = new AbortController();
  const second = transport.request('hello', undefined, { signal: controller.signal });
  controller.abort();
  await assert.rejects(second, { name: 'AbortError' });
  assert.equal(aborted, 2);
  assert.equal(timers.tasks.size, 0);
});

test('live schema query, subscription deltas, ping/pong timeout and reopen use a separate backoff', async () => {
  const timers = new FakeTimers(), sockets = [], urls = [], frames = [], failures = [];
  const transport = new HttpTransport({ schema: 4, base: '', origin: 'https://example.test',
    socket: (url) => {
      urls.push(url);
      const socket = { readyState: 0, sent: [], send(data) { this.sent.push(JSON.parse(data)); }, close() { this.readyState = 3; } };
      sockets.push(socket); return socket;
    } });
  let reconnects = 0;
  const live = new LiveChannel({ transport, timers, now: () => timers.time, draw: () => 100,
    onFrame: (frame) => frames.push(frame), onReconnect: () => reconnects++, onFailure: (failure) => failures.push(failure) });
  live.setScopes(['self/journal']); live.start();
  assert.equal(urls[0], 'wss://example.test/v1/sync/live?schema=4');
  sockets[0].readyState = 1; sockets[0].onopen();
  assert.deepEqual(sockets[0].sent, [{ op: 'sub', scopes: ['self/journal'] }]);
  live.setScopes(['self/gym']);
  assert.deepEqual(sockets[0].sent.slice(-2), [{ op: 'unsub', scopes: ['self/journal'] }, { op: 'sub', scopes: ['self/gym'] }]);
  sockets[0].onmessage({ data: '{"op":"change","scope":"self/gym"}' });
  await tick();
  assert.equal(frames.length, 1);
  timers.advance(25_000);
  assert.deepEqual(sockets[0].sent.at(-1), { op: 'ping' });
  timers.advance(10_000);
  assert.equal(reconnects, 1); assert.deepEqual(failures, ['live']);
  timers.advance(100);
  assert.equal(sockets.length, 2);
  live.stop();
  assert.equal(timers.tasks.size, 0);
});

for (const bound of ['count', 'bytes']) test(`live ${bound} overflow closes immediately while frame handling is stalled and bounds reconnects`, async () => {
  const timers = new FakeTimers(), sockets = [], failures = [];
  let finish, received = 0, pulls = 0;
  const blocked = new Promise((resolve) => { finish = resolve; });
  const live = new LiveChannel({ timers, now: () => timers.time, draw: () => 100,
    transport: { openLive() {
      const socket = { readyState: 1, send() {}, close() { this.readyState = 3; } };
      sockets.push(socket); return socket;
    } }, onFrame: async () => { received++; await blocked; },
    onReconnect: () => pulls++, onFailure: (failure) => failures.push(failure) });
  live.start(); sockets[0].onopen();
  const data = JSON.stringify({ op: 'change', padding: bound === 'bytes' ? 'é'.repeat(30_000) : '' });
  const accepted = bound === 'count' ? 64 : Math.floor(1_048_576 / new TextEncoder().encode(data).length);
  for (let i = 0; i < accepted; i++) sockets[0].onmessage({ data });
  assert.equal(received, 1);
  assert.equal(live.frames.length, accepted - 1);
  assert.ok(live.queuedBytes + live.activeBytes <= 1_048_576);
  sockets[0].onmessage({ data });
  assert.equal(sockets[0].readyState, 3);
  assert.equal(live.frames.length, 0);
  assert.equal(live.queuedBytes, 0);
  assert.equal(pulls, 1);
  assert.deepEqual(failures, ['live']);
  timers.advance(100); sockets[1].onopen();
  for (let i = 0; i < accepted; i++) sockets[1].onmessage({ data });
  assert.equal(sockets[1].readyState, 3);
  assert.equal(received, 1);
  assert.equal(pulls, 2);
  live.stop(); finish(); await tick();
  assert.equal(live.frames.length, 0);
  assert.equal(live.activeBytes, 0);
  assert.equal(timers.tasks.size, 0);
});

for (const data of [new Uint8Array([1]), 'é'.repeat(70_000), '{'])
  test('invalid or oversized live frames close before reaching the consumer', async () => {
    const timers = new FakeTimers(); let received = 0, recoveries = 0;
    const socket = { readyState: 1, send() {}, close() { this.readyState = 3; } };
    const live = new LiveChannel({ timers, transport: { openLive: () => socket },
      onFrame: () => received++, onReconnect: () => recoveries++, onFailure() {} });
    live.start(); socket.onopen(); socket.onmessage({ data }); await tick();
    assert.equal(received, 0);
    assert.equal(socket.readyState, 3);
    assert.equal(recoveries, 1);
    assert.equal(live.frames.length, 0);
    assert.equal(live.queuedBytes, 0);
    live.stop(); assert.equal(timers.tasks.size, 0);
  });

test('a live frame carries the binding its socket opened under, not the one standing when it arrives', async () => {
  const timers = new FakeTimers(), sockets = [], received = [];
  let binding = 'signed out';
  const live = new LiveChannel({ timers, now: () => timers.time, draw: () => 100, binding: () => binding,
    transport: { openLive: () => { const socket = { readyState: 0, send() {}, close() { this.readyState = 3; } }; sockets.push(socket); return socket; } },
    onFrame: (frame, opened) => received.push([frame.scope, opened]), onReconnect() {}, onFailure() {} });
  live.start(); sockets[0].readyState = 1; sockets[0].onopen();
  binding = 'signed in';
  sockets[0].onmessage({ data: '{"op":"change","scope":"tree/a"}' }); await tick();
  live.stop({ reset: true }); live.start(); sockets[1].readyState = 1; sockets[1].onopen();
  sockets[1].onmessage({ data: '{"op":"change","scope":"tree/b"}' }); await tick();
  assert.deepEqual(received, [['tree/a', 'signed out'], ['tree/b', 'signed in']]);
  live.stop(); assert.equal(timers.tasks.size, 0);
});

test('the default browser fetch preserves its global receiver', async () => {
  const original = globalThis.fetch;
  globalThis.fetch = async function () {
    assert.equal(this, globalThis);
    return new Response('{"serverTime":1000,"epoch":"e","as":null}');
  };
  try {
    const transport = new HttpTransport({ schema: 4, reading: () => ({ wall: 1000, mono: 1000, boot: 'test' }) });
    assert.equal((await transport.request('hello')).response.status, 200);
  } finally { globalThis.fetch = original; }
});

test('a captured browser fetch preserves its global receiver', async () => {
  const transport = new HttpTransport({ schema: 4, reading: () => ({ wall: 1000, mono: 1000, boot: 'test' }),
    fetch: async function () {
      assert.equal(this, globalThis);
      return new Response('{"serverTime":1000,"epoch":"e","as":null}');
    } });
  assert.equal((await transport.request('hello')).response.status, 200);
});

test('scoped push and saved-result replay select the bounded UTF-8 response allowance from registry command names', async () => {
  const text = '{"value":"界"}';
  assert.equal(new TextEncoder().encode(text).length, 15);
  const timers = new FakeTimers();
  const transport = new HttpTransport({ schema: 3, timers, scopedCommands: ['probe.capture'],
    limits: { REQUEST_TIMEOUT_MS: 1000, PULL_PAGE_BYTES: 7, PULL_MAX_SCOPES: 1, SCOPED_RESPONSE_MAX_BYTES: 15 },
    reading: () => ({ wall: 1, mono: 1, boot: 'test' }), fetch: async () => new Response(text) });
  for (const ackThrough of [0, 8]) {
    const { response } = await transport.request('push', { ackThrough, intents: [{ n: 9, cmd: { name: 'probe.capture', args: {} } }] });
    assert.deepEqual(response.body, { value: '界' });
  }
  transport.limits.SCOPED_RESPONSE_MAX_BYTES = 14;
  await assert.rejects(transport.request('push', { intents: [{ cmd: { name: 'probe.capture' } }] }), { message: 'sync response too large' });
  assert.equal(timers.tasks.size, 0);
});

test('an ordinary push answer at PUSH_RESPONSE_MAX_BYTES is read and one byte over it fails as transport, as a test may only shrink it', async () => {
  const answer = '{"as":"John Doe","epoch":"e","lastN":1,"results":[{"n":1,"s":"ok","seq":10}],"serverTime":1000}';
  const bytes = new TextEncoder().encode(answer).length;
  let text = answer;
  const transport = new HttpTransport({ schema: 4, timers: new FakeTimers(), scopedCommands: ['probe.capture'],
    limits: { REQUEST_TIMEOUT_MS: 1000, PULL_PAGE_BYTES: 1, PULL_MAX_SCOPES: 1, PUSH_RESPONSE_MAX_BYTES: bytes },
    reading: () => ({ wall: 1, mono: 1, boot: 'test' }), fetch: async () => new Response(text) });
  const push = { ackThrough: 0, intents: [{ n: 1, cmd: { name: 'probe.sprout', args: {} } }] };

  const { response } = await transport.request('push', push);
  assert.equal(response.body.lastN, 1);

  text = `${answer} `;
  await assert.rejects(transport.request('push', push), { message: 'sync response too large' });
  await assert.rejects(transport.request('push', { ackThrough: 0, intents: [] }), { message: 'sync response too large' });

  transport.limits.PUSH_RESPONSE_MAX_BYTES = 128 * 1024 * 1024;
  assert.equal(transport.responseMaxBytes('push', push), 4_194_304);
});

test('a hello answer at HELLO_RESPONSE_MAX_BYTES is read and one byte over it fails as transport', async () => {
  const answer = '{"as":"John Doe","epoch":"e","minSchema":2,"schema":6,"serverTime":1000}';
  const padded = `${answer}${' '.repeat(65_536 - new TextEncoder().encode(answer).length)}`;
  let text = padded;
  const transport = new HttpTransport({ schema: 6, timers: new FakeTimers(), limits: { REQUEST_TIMEOUT_MS: 1000, PULL_PAGE_BYTES: 1, PULL_MAX_SCOPES: 1 },
    reading: () => ({ wall: 1, mono: 1, boot: 'test' }), fetch: async () => new Response(text) });

  const { response } = await transport.request('hello');
  assert.deepEqual(response.body, { as: 'John Doe', epoch: 'e', minSchema: 2, schema: 6, serverTime: 1000 });

  text = `${padded} `;
  await assert.rejects(transport.request('hello'), { message: 'sync response too large' });

  transport.limits.HELLO_RESPONSE_MAX_BYTES = 128 * 1024 * 1024;
  assert.equal(transport.responseMaxBytes('hello'), 65_536);
});
