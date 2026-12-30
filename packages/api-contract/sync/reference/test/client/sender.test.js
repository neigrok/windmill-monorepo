import assert from 'node:assert/strict';
import test from 'node:test';
import { hasWorkToSend, onPushResponse, ResponseError, SenderWait } from '../../client/sender.js';
import { Replica } from '../../client/replica.js';
import { keepWait } from '../../client/shared-store.js';
import { registry } from '../../vectors/fixtures.js';

test('a malformed authenticated success cannot reset an epoch or mutate the replica', () => {
  for (const invalid of [{ epoch: 2 }, { epoch: '' }, { epoch: undefined }, { serverTime: -1 },
    { serverTime: undefined }, { lastN: -1 }, { results: null }]) {
    const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001', state: 'bound', account: 'A' });
    replica.meta.serverEpoch = 'ep-1';
    const before = replica.toJSON();
    const body = { as: 'A', epoch: 'ep-2', serverTime: 1000, lastN: 0, results: [], ...invalid };
    assert.throws(() => onPushResponse(replica, {}, { account: 'A', intents: [] }, { status: 200, body }, {}), ResponseError);
    assert.deepEqual(replica.toJSON(), before);
  }
});

// A draw that answers its bound, the longest sleep a backoff can take.
const longest = (bound) => bound;

test('§7.4: a clock-skew recovery backs off, and neither a kick nor the next skew cuts that short or resets k', () => {
  const wait = new SenderWait();
  wait.results(['clock-skew'], 0, longest);
  assert.deepEqual([wait.k, wait.until, wait.due(999)], [1, 1000, false]);
  wait.kick(500);
  assert.deepEqual([wait.k, wait.until, wait.due(999)], [1, 1000, false]);
  wait.results(['clock-skew'], 1000, longest);
  assert.deepEqual([wait.k, wait.until], [2, 3000]);
  wait.results(['ok'], 3000, longest);
  assert.equal(wait.k, 0);
});

test('§7.4: a kick wakes the sender at once from any other backoff and resets k', () => {
  const wait = new SenderWait();
  wait.backoff(0, longest);
  wait.backoff(1000, longest);
  assert.deepEqual([wait.k, wait.until], [2, 3000]);
  wait.kick(1500);
  assert.deepEqual([wait.k, wait.until, wait.due(1500)], [0, 1500, true]);
});

test('§7.4: a 503 sleeps at least its retryAfterMs; a kick wakes the sender no earlier, and past it at once', () => {
  const wait = new SenderWait();
  wait.unavailable(0, 5000, longest);
  assert.deepEqual([wait.k, wait.until, wait.floor], [1, 5000, 5000]);
  wait.kick(2000);
  assert.deepEqual([wait.k, wait.until, wait.due(4999), wait.due(5000)], [0, 5000, false, true]);
  wait.backoff(6000, longest);
  wait.unavailable(7000, 500, longest);
  assert.deepEqual([wait.k, wait.until, wait.floor], [2, 9000, 7500]);
  wait.kick(8000);
  assert.deepEqual([wait.k, wait.until, wait.due(8000)], [0, 8000, true]);
});

test('§7.4: each lone entry refused in a row waits longer, past every kick and in the store, until a push is taken', () => {
  const wait = new SenderWait();
  const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001', state: 'bound', account: 'A' });
  const refuse = () => {
    const now = wait.until;
    keepWait(replica, { deviceNow: 100_000 + now }, wait.refusedAlone(now, longest));
    wait.kick(now);
    assert.equal(replica.meta.pushRetryAt, 100_000 + wait.until);
    return wait.until - now;
  };
  assert.deepEqual(Array.from({ length: 11 }, refuse),
    [1000, 2000, 4000, 8000, 16_000, 32_000, 64_000, 128_000, 256_000, 300_000, 300_000]);

  assert.equal(wait.leaveMayPush(wait.until - 1), false);
  wait.backoff(wait.until, longest);
  assert.equal(refuse(), 300_000);
  wait.results(['ok'], wait.until, longest);
  assert.equal(refuse(), 1000);
});

test('§7.3 and §7.4: a leave pushes during any backoff, a clock-skew one included, but not during a server-requested wait', () => {
  const wait = new SenderWait();
  wait.results(['clock-skew'], 0, longest);
  assert.deepEqual([wait.due(500), wait.leaveMayPush(500)], [false, true]);
  wait.retry(1000, 1000);
  assert.deepEqual([wait.k, wait.until, wait.leaveMayPush(1999), wait.leaveMayPush(2000)], [1, 2000, false, true]);
  wait.unavailable(3000, 4000, () => 0);
  assert.deepEqual([wait.until, wait.leaveMayPush(6999), wait.leaveMayPush(7000)], [7000, false, true]);
});

test('§7.4: the sender has work while a ready entry it would number stands before the queue ends or a held-back command', () => {
  const stamp = '1000:0:r_aaaaaaaaaaaa';
  const born = (id) => ({ t: 'run', id, born: stamp, life: ['alive', stamp] });
  const labelled = (id) => ({ t: 'run', id, born: stamp, f: { label: ['Edited', stamp] } });
  const queue = (...entries) => {
    const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001', state: 'bound', account: 'A' });
    replica.outbox = entries.map(([state, d, cmd], index) => ({ localId: `g${index}/0`, gestureId: `g${index}`, lineage: 'A',
      scope: 'self/probe', state, commitOrder: index + 1, releaseAt: 0, stamp,
      intent: { scope: 'self/probe', d, gestureId: `g${index}`, ...(cmd && { cmd }) } }));
    return replica;
  };
  const end = { name: 'probe.end', args: { runId: 'run00001', endedAt: 2000 } };
  assert.deepEqual([
    hasWorkToSend(queue(['ready', [born('run00001')]], ['ready', [labelled('run00001')]]), registry),
    hasWorkToSend(queue(['held', [born('run00001')]], ['ready', [labelled('run00001')]], ['ready', [born('run00002')]]), registry),
    hasWorkToSend(queue(['held', [born('run00001')]], ['ready', [labelled('run00001')]]), registry),
    hasWorkToSend(queue(['held', [born('run00001')]], ['ready', [labelled('run00001'), labelled('run00002')]], ['ready', [labelled('run00002')]]), registry),
    hasWorkToSend(queue(['held', [born('run00001')]], ['ready', [], end], ['ready', [born('run00002')]]), registry),
    hasWorkToSend(queue(['held', [born('run00001')]], ['sent', [born('run00002')]]), registry),
  ], [true, true, false, false, false, true]);
});
