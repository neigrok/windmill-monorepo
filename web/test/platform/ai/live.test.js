import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { AiClient } from '../../../src/platform/ai/client.js';
import { AiLiveConnection, LiveEnd } from '../../../src/platform/ai/live.js';
import { HttpAiTransport, TransportFailure } from '../../../src/platform/ai/wire.js';

const fixtures = JSON.parse(readFileSync(new URL('../../../../packages/api-contract/ai/wire/fixtures.json', import.meta.url)));
const callId = 'abcdefghijklmnopqrstuv';

// A socket as the browser gives one: what the page sent, how much of it the network has not taken yet, and the door's messages and close.
class PlayedSocket {
  constructor() {
    this.sent = [];
    this.bufferedAmount = 0;
    this.closes = 0;
  }
  send(data) {
    this.sent.push(data);
    this.bufferedAmount += typeof data === 'string' ? data.length : data.byteLength;
  }
  close() { this.closes += 1; }
  says(value) { this.onmessage?.({ data: typeof value === 'string' ? value : JSON.stringify(value) }); }
  drops({ error = false } = {}) {
    if (error) this.onerror?.();
    this.onclose?.({ wasClean: !error });
  }
}

// A clock and its timers the test moves by hand.
class PlayedClock {
  constructor() {
    this.at = 0;
    this.waits = new Set();
  }
  now = () => this.at;
  timers = {
    setTimeout: (callback, ms) => { const wait = { callback, due: this.at + ms }; this.waits.add(wait); return wait; },
    clearTimeout: (wait) => { this.waits.delete(wait); },
  };
  pass(ms) {
    this.at += ms;
    for (const wait of [...this.waits].filter((wait) => wait.due <= this.at)) {
      this.waits.delete(wait);
      wait.callback();
    }
  }
}

function opened({ socket = new PlayedSocket(), clock = new PlayedClock(), reports = [] } = {}) {
  const connection = new AiLiveConnection({ socket, callId, liveness: 2_000, now: clock.now, timers: clock.timers, report: (kind) => reports.push(kind) });
  return { connection, socket, clock, reports };
}

test('every live event, terminal and first failure fixture reads whole', async () => {
  const { connection, socket, reports } = opened();
  socket.says(fixtures.liveEvents[0]);
  assert.deepEqual(await connection.opening, { kind: 'started', connection });
  assert.equal(connection.remainingSeconds, 24_705);
  for (const event of fixtures.liveEvents.slice(1, 3)) socket.says(event);
  assert.deepEqual(await connection.next(), { type: 'text', turn: 1, delta: 'Hello' });
  assert.deepEqual(await connection.next(), { type: 'turn', turn: 1, text: 'Hello' });
  for (const terminal of [...Object.values(fixtures.liveTerminals), ...Object.values(fixtures.liveDispatchFailures)]) {
    const end = new LiveEnd(terminal);
    assert.deepEqual({ ...end }, { stop: terminal.type === 'ended' ? terminal.stop : 'failed', code: terminal.code, text: terminal.text,
      seconds: terminal.seconds, charged: terminal.charged, allowance: terminal.allowance });
  }
  for (const first of Object.values(fixtures.liveFirstFailures)) assert.equal(new LiveEnd(first, { opening: true }).code, first.code);
  assert.deepEqual(reports, []);
});

test('a first failure ends the opening with its code, and says whether the callId is free', async () => {
  for (const [code, first] of Object.entries(fixtures.liveFirstFailures)) {
    const { connection, socket, reports } = opened();
    socket.says(first);
    const opening = await connection.opening;
    assert.equal(opening.kind, 'failed');
    assert.equal(opening.end.code, code);
    assert.equal(opening.callIdFree, ['concurrency_exhausted', 'subject_exhausted', 'funding_required', 'paused'].includes(code));
    assert.deepEqual(reports, ['invalid_request', 'conflict'].includes(code) ? ['refusal'] : []);
    assert.equal(socket.closes, 1);
  }
});

test('a first message that is not this session\'s started, or that charged something, is unreadable', async () => {
  for (const first of [{ ...fixtures.liveEvents[0], callId: 'zzzzzzzzzzzzzzzzzzzzzz' }, fixtures.liveEvents[1], 'not json',
    { ...fixtures.liveFirstFailures.busy, seconds: 1 }, { ...fixtures.liveTerminals.completed }]) {
    const { connection, socket, reports } = opened();
    socket.says(first);
    assert.deepEqual(await connection.opening, { kind: 'dropped', loss: 'wire' });
    assert.deepEqual(reports, ['wire']);
    assert.deepEqual(await connection.next(), { type: 'lost', loss: 'wire' });
  }
});

// A browser cannot tell a dropped network from another socket error, so a socket lost with no last message is a loss its caller
// counts, never a report: the iPhone reports none of a dropped network either.
test('a connection lost before its first message is dropped, and one after is lost to every reader, and neither is reported', async () => {
  const before = opened();
  before.socket.drops();
  assert.deepEqual(await before.connection.opening, { kind: 'dropped', loss: 'closed' });
  const after = opened();
  after.socket.says(fixtures.liveEvents[0]);
  await after.connection.opening;
  const reading = after.connection.next();
  after.socket.drops({ error: true });
  assert.deepEqual(await reading, { type: 'lost', loss: 'transport' });
  assert.deepEqual(await after.connection.next(), { type: 'lost', loss: 'transport' });
  assert.deepEqual([before.reports, after.reports], [[], []]);
});

test('the last message ends the connection: an unknown code and a defect are reported, a second started reaches the reader', async () => {
  const { connection, socket, reports } = opened();
  socket.says(fixtures.liveEvents[0]);
  await connection.opening;
  socket.says(fixtures.liveEvents[0]);
  assert.deepEqual(await connection.next(), { type: 'started', callId, remainingSeconds: 24_705 });
  socket.says({ ...fixtures.liveTerminals.idle, code: 'new_cut' });
  const last = await connection.next();
  assert.equal(last.type, 'end');
  assert.equal(last.end.code, 'new_cut');
  assert.deepEqual(reports, ['wire', 'code']);
  socket.says(fixtures.liveEvents[1]);
  assert.deepEqual(await connection.next(), last);
});

test('audio is sent as given, controls as JSON, and nothing after end', async () => {
  const { connection, socket } = opened();
  socket.says(fixtures.liveEvents[0]);
  await connection.opening;
  const audio = new Uint8Array(4_800);
  connection.send(audio);
  connection.commit();
  connection.end();
  connection.send(audio);
  connection.commit();
  assert.deepEqual(socket.sent, [audio, '{"type":"commit"}', '{"type":"end"}']);
  for (const malformed of [new Uint8Array(0), new Uint8Array(3), new Uint8Array(65_538), [0, 0]]) {
    assert.throws(() => connection.send(malformed), (error) => error instanceof TransportFailure && error.code === 'invalid_request');
  }
});

test('audio held in the socket past LIVENESS loses the connection, and audio that left in time does not', async () => {
  const { connection, socket, clock } = opened();
  socket.says(fixtures.liveEvents[0]);
  await connection.opening;
  connection.send(new Uint8Array(4_800));
  socket.bufferedAmount = 0;
  clock.pass(100);
  connection.send(new Uint8Array(4_800));
  clock.pass(1_999);
  assert.equal(connection.finished, false);
  clock.pass(1);
  assert.deepEqual(await connection.next(), { type: 'lost', loss: 'backlog' });
  assert.equal(clock.waits.size, 0);
});

function played({ opens, reports = [], passes = [] }) {
  const sockets = [];
  const transport = {
    pass: async () => { passes.push('pass'); return { status: 200, body: { pass: `pass-${passes.length}`, expiresIn: 600_000 } }; },
    live: async (path, pass) => {
      const answer = opens.shift();
      if (answer instanceof TransportFailure) throw answer;
      const socket = new PlayedSocket();
      sockets.push({ path, pass, socket });
      setTimeout(() => socket.says(answer), 0);
      return socket;
    },
  };
  const client = new AiClient({ transport, telemetry: { failure: (operation, _error, kind) => reports.push(`${operation}:${kind}`) } });
  return { client, sockets, reports, passes };
}

test('a failed upgrade is tried once more under a new pass, and a second is refused with no status and reported', async () => {
  const again = played({ opens: [new TransportFailure('refused'), fixtures.liveEvents[0]] });
  const opening = await again.client.openLive({ callId, use: 'journal.talk', version: 1, label: 'talk', liveness: 2_000 });
  assert.equal(opening.kind, 'started');
  assert.deepEqual(again.sockets.map(({ path, pass }) => [path, pass]), [[`/v1/calls/${callId}/transcription?label=talk`, 'pass-2']]);
  assert.deepEqual(again.passes, ['pass', 'pass']);
  const twice = played({ opens: [new TransportFailure('refused'), new TransportFailure('refused')] });
  assert.deepEqual(await twice.client.openLive({ callId, use: 'journal.talk', version: 1, label: 'talk', liveness: 2_000 }), { kind: 'lost', loss: 'refused' });
  const offline = played({ opens: [new TransportFailure('offline')] });
  assert.deepEqual(await offline.client.openLive({ callId, use: 'journal.talk', version: 1, label: 'talk', liveness: 2_000 }), { kind: 'lost', loss: 'offline' });
  assert.deepEqual([again.reports, twice.reports, offline.reports], [[], ['ai-live:upgrade'], []]);
});

test('a callId of the wrong form is the caller\'s defect, and a seat change closes the session it opened', async () => {
  const wrong = played({ opens: [] });
  assert.deepEqual(await wrong.client.openLive({ callId: 'short', use: 'journal.talk', version: 1, label: 'talk', liveness: 2_000 }),
    { kind: 'refused', failure: { source: 'wire', code: 'invalid_request', admission: 'none', allowance: null } });
  assert.deepEqual(wrong.reports, ['ai-live:wire']);
  const seat = played({ opens: [fixtures.liveEvents[0]] });
  const opening = await seat.client.openLive({ callId, use: 'journal.talk', version: 1, label: 'talk', liveness: 2_000 });
  seat.client.clearPass();
  assert.deepEqual(await opening.connection.next(), { type: 'lost', loss: 'cancelled' });
  assert.equal(seat.sockets[0].socket.closes, 1);
});

test('a result is read as JSON: its last message, or what the door says of the session', async () => {
  const answers = [
    { status: 200, body: fixtures.liveTerminals.completed },
    { status: 409, body: { code: 'conflict', allowance: null } },
    { status: 410, body: { code: 'result_gone', allowance: null } },
    { status: 404, body: { code: 'call_unknown', allowance: null } },
    { status: 401, body: { code: 'pass_expired', allowance: null } },
    { status: 200, body: { ...fixtures.liveTerminals.completed, text: 3 } },
    { status: 502, body: null },
  ];
  const requests = [];
  const reports = [];
  const client = new AiClient({ telemetry: { failure: (operation, _error, kind) => reports.push(`${operation}:${kind}`) }, transport: {
    pass: async () => ({ status: 200, body: { pass: 'private', expiresIn: 600_000 } }),
    request: async (request) => { requests.push(request); return answers.shift(); },
  } });
  const read = () => client.liveResult({ callId, use: 'journal.talk', version: 1 });
  assert.equal((await read()).end.text, 'Hello');
  assert.deepEqual(await read(), { kind: 'open' });
  assert.deepEqual(await read(), { kind: 'gone' });
  assert.deepEqual(await read(), { kind: 'unknown' });
  assert.deepEqual(await read(), { kind: 'unread' });
  assert.deepEqual(await read(), { kind: 'unread' });
  assert.deepEqual(requests.map(({ method, path, events }) => [method, path, events]), Array(7).fill(['GET', `/v1/calls/${callId}/result`, undefined]));
  assert.deepEqual(reports, ['ai-call:wire']);
});

test('the transport offers the pass as the second subprotocol, opens nothing without wm-live.v1 and tells a closed upgrade as refused', async () => {
  const made = [];
  class Socket {
    constructor(url, protocols) { made.push({ url, protocols }); this.protocol = made.length === 1 ? 'wm-live.v1' : ''; this.closes = 0; queueMicrotask(() => made.length === 3 ? this.onclose?.({}) : this.onopen?.()); }
    close() { this.closes += 1; }
  }
  const transport = new HttpAiTransport({ base: 'https://windmill.example', WebSocket: Socket });
  const socket = await transport.live(`/v1/calls/${callId}/transcription?label=talk`, 'wm-pass.v1.kid.payload.signature');
  assert.equal(socket.binaryType, 'arraybuffer');
  await assert.rejects(transport.live('/v1/calls/x/transcription', 'p'), (error) => error.code === 'invalid-answer');
  await assert.rejects(transport.live('/v1/calls/x/transcription', 'p'), (error) => error.code === 'refused');
  assert.deepEqual(made[0], { url: `wss://windmill.example/v1/calls/${callId}/transcription?label=talk`, protocols: ['wm-live.v1', 'wm-pass.v1.kid.payload.signature'] });
});
