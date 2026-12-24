// push/serve.json: §6.2 push and §6.6 faults against a canonical server state, with the live events
// each request emits (§6.8). `faults` names the n's whose admission faults; `limits` shrinks a limit.

import { CONSTANTS } from '../core/constants.js';
import assert from 'node:assert/strict';
import { push } from '../server/push.js';
import { ServerState } from '../server/state.js';
import { aloneResponseBytes, intentDigest, pushResponseBytes } from '../core/wire.js';
import { overlayScope, product, productScope, registry, row, serverState, st, treeScope, vector } from './fixtures.js';

const NOW = 1_000_000;
const REPLICA = 'rp_0000000000000000000000000000000a';
const PROBE_A = 'acct:A/probe';
const BOARD = 'b_00000001';

function pushed(name, { state, account = 'A', credential, request, serverNow = NOW, budget, faults, limits }) {
  const input = { state, account, request, serverNow };
  if (credential) input.credential = credential;
  if (budget !== undefined) input.budget = budget;
  if (faults) input.faults = faults;
  if (limits) input.limits = limits;
  const faultOf = (replica, n) => faults?.find((fault) => fault.n === n)?.kind ?? null;
  const out = push({
    state: new ServerState(state), registry, product, account, credential, request, serverNow,
    budget: budget ?? Infinity, faultOf, limits: { ...CONSTANTS, ...(limits ?? {}) },
  });
  return vector(name, input, { response: out.response, state: out.state.toJSON(), frames: out.live });
}

const cardCreate = (n, id, ms) => ({
  n,
  scope: 'self/probe',
  d: [{ t: 'card', id, born: st(ms), life: ['alive', st(ms)], f: { title: [`Card ${n}`, st(ms)] } }],
  gestureId: `g${n}`,
});

const request = (intents, ackThrough = 0, replica = REPLICA, account = 'A') => ({ replica, account, ackThrough, intents });

function base() {
  return serverState({
    scopes: { [PROBE_A]: productScope('A') },
    rows: { [PROBE_A]: [row({ t: 'card', id: 'card0001', life: ['alive', st(1000)], born: st(1000), f: { title: ['One', st(1000)] }, seq: 1 })] },
  });
}

// The state after the replica pushed intents 1 and 2.
function afterTwo() {
  const out = push({ state: new ServerState(base()), registry, product, account: 'A', request: request([cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001)]), serverNow: NOW });
  return out.state.toJSON();
}

function withReplica(state, binding, results = []) {
  const json = structuredClone(state);
  json.replicas = { [REPLICA]: binding };
  if (results.length) json.results = { [REPLICA]: results };
  return json;
}

// A public board whose tree B also overlays: its delete kills the tree and both overlays.
function boardState() {
  return serverState({
    scopes: {
      [PROBE_A]: productScope('A'),
      [`tree:${BOARD}`]: treeScope('A', BOARD),
      [`acct:A/overlay/${BOARD}`]: overlayScope('A', BOARD),
      [`acct:B/overlay/${BOARD}`]: overlayScope('B', BOARD),
    },
    rows: {
      [PROBE_A]: [row({ t: 'board', id: BOARD, life: ['alive', st(2000)], born: st(2000), seq: 1 })],
      [`tree:${BOARD}`]: [row({ t: 'meta', id: 'meta', f: { title: ['Open', st(2000)], visibility: ['public', `2500:0:srv`] }, seq: 1 })],
      [`acct:B/overlay/${BOARD}`]: [row({ t: 'mark', id: 'oak', f: { done: [true, st(2600, 0, 'r_bbbbbbbbbbbb')] }, seq: 1 })],
    },
  });
}

function serve() {
  const two = afterTwo();
  const pruned = push({ state: new ServerState(two), registry, product, account: 'A', request: request([], 2), serverNow: NOW }).state.toJSON();
  const first = cardCreate(1, 'card0002', 2000);
  const poisonedTwice = withReplica(base(), { account: 'A', lastN: 0 }, [{ n: 1, digest: intentDigest(first), result: null, faults: 2 }]);
  const noted = (n, name, text, base, { f, id = 'oak' } = {}) => ({
    n, scope: `self/overlay/${BOARD}`, gestureId: `g${n}`, d: [{ t: 'mark', id, ...(f ? { f } : {}), x: { [name]: { text, base } } }],
  });
  const overtaken = [noted(1, 'memo', 'red blue', { rev: 9 }), noted(2, 'memo', 'red', { text: 'red blue' }), noted(3, 'memo', 'red green', { text: 'red' }), noted(4, 'diary', 'Had tea.', { text: '' }), noted(5, 'memo', 'gold', { text: '' }, { id: 'elm' })];
  const heldBack = pushed('a write of a text comes again with the one before it that is base-unknown, and every other text\'s lands', {
    state: boardState(), request: request(overtaken),
  });
  const boardDelete = { n: 1, scope: 'self/probe', d: [{ t: 'board', id: BOARD, born: st(2000), life: ['dead', st(9000)] }], gestureId: 'g1' };
  return [
    pushed('a fresh replica is bound and its intents are admitted in order, each with a change frame', {
      state: base(), request: request([cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001)]),
    }),
    pushed('an intent\'s change frame lists the rows it wrote by type, then id, whatever order its deltas take', {
      state: base(),
      request: request([{ n: 1, scope: 'self/probe', d: [
        { t: 'fact', id: '2027-01-02', life: ['alive', st(2000)], f: { at: [600, st(2000)], value: [2, st(2000)] } },
        { t: 'card', id: 'card0002', born: st(2000), life: ['alive', st(2000)], f: { title: ['Two', st(2000)] } },
        { t: 'fact', id: '2027-01-01', life: ['alive', st(2000)], f: { at: [600, st(2000)], value: [1, st(2000)] } },
      ], gestureId: 'g1' }]),
    }),
    pushed('a resend of admitted n\'s is answered from sync_results and changes nothing', {
      state: two, request: request([cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001)]),
    }),
    pushed('ackThrough prunes the stored results at or below it', { state: two, request: request([], 2) }),
    pushed('a resend of an n whose result was pruned answers replica-forked', { state: pruned, request: request([cardCreate(1, 'card0002', 2000)], 2) }),
    pushed('a stored n resent with another digest answers replica-forked', { state: two, request: request([cardCreate(1, 'card0009', 2000)]) }),
    pushed('an n past lastN + 1 answers gap and leaves no binding behind', { state: base(), request: request([cardCreate(2, 'card0002', 2000)]) }),
    pushed('a replica bound to another account answers replica-foreign', {
      state: withReplica(base(), { account: 'B', lastN: 3 }), request: request([cardCreate(4, 'card0002', 2000)]),
    }),
    pushed('a fresh replica\'s push naming A under B\'s credential answers account-mismatch: nothing lands in B, and the replica stays unbound', {
      state: base(), account: 'B', request: request([cardCreate(1, 'card0002', 2000)]),
    }),
    pushed('a bound replica\'s push naming A under B\'s credential answers account-mismatch before its binding is read', {
      state: withReplica(base(), { account: 'A', lastN: 0 }), account: 'B', request: request([cardCreate(1, 'card0002', 2000)]),
    }),
    pushed('no principal answers 401', { state: base(), account: null, request: request([cardCreate(1, 'card0002', 2000)]) }),
    pushed('a losing delete that carries a field register is refused invalid, so the newer whole save after it keeps every value', {
      state: serverState({
        scopes: { [PROBE_A]: productScope('A') },
        rows: { [PROBE_A]: [row({ t: 'fact', id: '2027-01-15', life: ['alive', st(5000)], f: { at: [5000, st(5000)], value: [80, st(5000)] }, seq: 1 })] },
      }),
      request: request([
        { n: 1, scope: 'self/probe', d: [{ t: 'fact', id: '2027-01-15', life: ['dead', st(4000)], f: { value: [99, st(6000)] } }], gestureId: 'g1' },
        { n: 2, scope: 'self/probe', d: [{ t: 'fact', id: '2027-01-15', life: ['alive', st(5500)], f: { at: [5500, st(5500)], value: [81, st(5500)] } }], gestureId: 'g2' },
      ]),
    }),
    pushed('a credential that resolves to an account id over ACCOUNT_ID_BYTES answers 401, so every account a push names fits the widest body', {
      state: base(), account: 'a'.repeat(65), request: request([cardCreate(1, 'card0002', 2000)], 0, REPLICA, 'a'.repeat(65)),
    }),
    pushed('a sent credential that resolves to no account answers 401', { state: base(), account: null, credential: 'unresolved', request: request([cardCreate(1, 'card0002', 2000)]) }),
    pushed('the admission budget answers retry naming the first unprocessed n', {
      state: base(), budget: 1, request: request([cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001)]),
    }),
    pushed('a transient fault records nothing and answers retry with a wait', {
      state: base(), faults: [{ n: 1, kind: 'transient' }], request: request([cardCreate(1, 'card0002', 2000)]),
    }),
    pushed('a deterministic fault is counted and answers retry', {
      state: base(), faults: [{ n: 1, kind: 'fault' }], request: request([first]),
    }),
    pushed('the K_POISON-th fault stores internal, advances lastN, and the next intent proceeds', {
      state: poisonedTwice, faults: [{ n: 1, kind: 'fault' }], request: request([first, cardCreate(2, 'card0003', 2001)]),
    }),
    pushed('a body without ackThrough is 400 malformed', { state: base(), request: { replica: REPLICA, account: 'A', intents: [first] } }),
    pushed('a body without account is 400 malformed', { state: base(), request: { replica: REPLICA, ackThrough: 0, intents: [first] } }),
    pushed('an account that is not a string is 400 malformed', { state: base(), request: request([first], 0, REPLICA, null) }),
    pushed('an intent without an integer n is 400 malformed', { state: base(), request: request([{ ...first, n: '1' }]) }),
    pushed('more intents than PUSH_MAX_INTENTS is 413', {
      state: base(), limits: { PUSH_MAX_INTENTS: 1 }, request: request([cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001)]),
    }),
    pushed('a request over PUSH_MAX_BYTES is 413', { state: base(), limits: { PUSH_MAX_BYTES: 64 }, request: request([first]) }),
    pushed('a board delete emits its change frame, then a death event per killed scope', { state: boardState(), request: request([boardDelete]) }),
    pushed('a replica id other than rp_ and 32 lowercase hex is 400 malformed', { state: base(), request: request([first], 0, 'rp_0000000000000000000000000000000A') }),
    pushed('a body with a key beyond replica, account, ackThrough and intents is 400 malformed', { state: base(), request: { ...request([first]), device: 'phone' } }),
    pushed('a 409 prunes nothing: results at or below ackThrough stay', { state: two, request: request([cardCreate(4, 'card0005', 2003)], 2) }),
    pushed('an answer replayed from sync_results spends no admission budget', {
      state: two, budget: 1, request: request([cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001), cardCreate(3, 'card0004', 2002), cardCreate(4, 'card0005', 2003)]),
    }),
    pushed('a malformed body over PUSH_MAX_BYTES is 413: the size is checked before the shape', {
      state: base(), limits: { PUSH_MAX_BYTES: 64 }, request: { replica: REPLICA, intents: [first] },
    }),
    pushed('a malformed body with more intents than PUSH_MAX_INTENTS is 400: the count is checked after the shape', {
      state: base(), limits: { PUSH_MAX_INTENTS: 1 }, request: request([first, { ...cardCreate(2, 'card0003', 2001), n: 'two' }]),
    }),
    pushed('an intent n beyond the safe integers is 400 malformed', { state: base(), request: request([{ ...first, n: 2 ** 53 }]) }),
    pushed('an ackThrough beyond the safe integers is 400 malformed', { state: base(), request: request([first], 2 ** 53) }),
    heldBack,
    pushed('a write of a text comes again with the one before it that is clock-skew', {
      state: boardState(), request: request([noted(1, 'memo', 'red blue', { text: '' }, { f: { done: [true, st(NOW + 600_000)] } }), noted(2, 'memo', 'red', { text: 'red blue' })]),
    }),
    pushed('a write of a text comes again with the one before it whose stored answer is base-unknown', {
      state: heldBack.expect.state, request: request([...overtaken, noted(6, 'memo', 'red green blue', { text: 'red green' })]),
    }),
    pushed('a write of a text whose earlier write is refused for good is judged on its own', {
      state: boardState(), request: request([noted(1, 'memo', 'red'.repeat(20), { text: '' }), noted(2, 'memo', 'red', { text: 'red'.repeat(20) })]),
    }),
    pushed('ackThrough above lastN prunes nothing above lastN: the next n keeps its fault count', {
      state: withReplica(base(), { account: 'A', lastN: 0 }, [{ n: 1, digest: intentDigest(first), result: null, faults: 1 }]), request: request([], 5),
    }),
  ];
}

export function scopedBatches() {
  const first = cardCreate(1, 'card0002', 2000);
  const second = { ...cardCreate(2, 'card0003', 2001), cmd: { name: 'probe.capture', args: {} } };
  const third = { n: 3, scope: 'self/probe', cmd: { name: 'probe.capture', args: {} }, gestureId: 'g3' };
  const a = pushed('ordinary results continue before an opted command without admitting it', { state: base(), request: request([first, second, third]) });
  assert.deepEqual(a.expect.response.body.results.map(({ n }) => n), [1]);
  assert.deepEqual(a.expect.response.body.retry, { n: 2, retryAfterMs: 0 });
  assert.equal(a.expect.state.replicas[REPLICA].lastN, 1);
  const b = pushed('an opted command occupies one response and continues before the next command', { state: a.expect.state, request: request([second, third]) });
  assert.deepEqual(b.expect.response.body.results.map(({ n }) => n), [2]);
  assert.deepEqual(b.expect.response.body.retry, { n: 3, retryAfterMs: 0 });
  const c = pushed('the next opted command makes progress at its unchanged watermark', { state: b.expect.state, request: request([third]) });
  assert.equal(c.expect.response.body.results[0].detail.windmillKit.effects[0].seq, 3);
  const legacy = pushed('mixed replay returns ordinary results before the saved scoped receipt', { state: c.expect.state, request: request([first, second, third]) });
  assert.equal(legacy.expect.response.body.lastN, 3);
  assert.deepEqual(legacy.expect.response.body.results.map(({ n }) => n), [1]);
  assert.equal(legacy.expect.response.body.retry.n, 2);
  const captured = pushed('saved scoped receipts replay exclusively with durable lastN beyond the returned result', { state: c.expect.state, request: request([second, third], 1) });
  assert.equal(captured.expect.response.body.lastN, 3);
  assert.deepEqual(captured.expect.response.body.results, b.expect.response.body.results);
  assert.equal(captured.expect.response.body.retry.n, 3);
  const replayed = pushed('the unreturned saved receipt remains fetchable after the previous receipt is acknowledged', { state: captured.expect.state, request: request([third], 2) });
  assert.deepEqual(replayed.expect.response.body.results, c.expect.response.body.results);
  const duplicate = pushed('duplicate opted intent numbers neither repeat the result nor stall continuation', { state: c.expect.state, request: request([second, second, third], 1) });
  assert.deepEqual(duplicate.expect.response.body.results, b.expect.response.body.results);
  assert.equal(duplicate.expect.response.body.retry.n, 3);
  const malformed = pushed('scoped response classification leaves malformed command bodies to ordinary admission refusal', {
    state: base(), request: request([{ n: 1, scope: 'self/probe', cmd: 'not-a-command' }]),
  });
  assert.deepEqual(malformed.expect.response.body.results, [{ n: 1, s: 'refused', code: 'invalid' }]);
  return [a, b, c, legacy, captured, replayed, duplicate, malformed];
}

// push/response-bound.json: ordinary results under a shrunk PUSH_RESPONSE_MAX_BYTES (§6.2 step 5, §6.1 step 16),
// each bound worked out from the answers the same pushes give under the law's.
export function responseBound() {
  const cards = [cardCreate(1, 'card0002', 2000), cardCreate(2, 'card0003', 2001), cardCreate(3, 'card0004', 2002)];
  const start = (n) => ({ n, scope: 'self/probe', cmd: { name: 'probe.start', args: { id: 'run00001', startedAt: 3000, join: false } }, gestureId: `g${n}` });
  const unbounded = (state, intents) => push({ state: new ServerState(state), registry, product, account: 'A', request: request(intents), serverNow: NOW }).response.body;
  const epoch = base().epoch;

  const three = unbounded(base(), cards).results;
  const twoBytes = pushResponseBytes(three.slice(0, 2), epoch, 'A');
  const stopped = pushed('a batch stops before the result that would carry the answer past PUSH_RESPONSE_MAX_BYTES, its intent admitted and named by retry', {
    state: base(), limits: { PUSH_RESPONSE_MAX_BYTES: twoBytes }, request: request(cards),
  });
  assert.deepEqual(stopped.expect.response.body.results, three.slice(0, 2));
  assert.deepEqual(stopped.expect.response.body.retry, { n: 3, retryAfterMs: 0 });
  assert.equal(stopped.expect.response.body.lastN, 3);
  const replayed = pushed('a resend replays the stored results and stops at the same place', {
    state: stopped.expect.state, limits: { PUSH_RESPONSE_MAX_BYTES: twoBytes }, request: request(cards),
  });
  assert.deepEqual(replayed.expect.response.body, stopped.expect.response.body);
  const resumed = pushed('the replica goes on from the n retry named, answered from its stored result', {
    state: stopped.expect.state, limits: { PUSH_RESPONSE_MAX_BYTES: twoBytes }, request: request(cards.slice(2), 2),
  });
  assert.deepEqual(resumed.expect.response.body.results, three.slice(2));

  const started = push({ state: new ServerState(base()), registry, product, account: 'A', request: request([start(1)]), serverNow: NOW }).state.toJSON();
  const startAnswer = unbounded(started, [start(1), cards[1]]);
  const cardAlone = aloneResponseBytes({ s: 'ok', seq: startAnswer.results[1].seq }, epoch, 'A');
  assert.ok(pushResponseBytes(startAnswer.results.slice(0, 1), epoch, 'A') > cardAlone);
  const first = pushed('the first result of a batch goes whatever its size, and the next fresh result that would pass the bound waits', {
    state: started, limits: { PUSH_RESPONSE_MAX_BYTES: cardAlone }, request: request([start(1), cards[1]]),
  });
  assert.deepEqual(first.expect.response.body.results, startAnswer.results.slice(0, 1));
  assert.deepEqual(first.expect.response.body.retry, { n: 2, retryAfterMs: 0 });
  assert.equal(first.expect.response.body.lastN, 2);

  const cardResult = three[0];
  const refused = pushed('an ordinary result that alone would pass PUSH_RESPONSE_MAX_BYTES is refused too-large and writes nothing', {
    state: base(), limits: { PUSH_RESPONSE_MAX_BYTES: aloneResponseBytes({ s: cardResult.s, seq: cardResult.seq }, epoch, 'A') - 1 }, request: request(cards.slice(0, 1)),
  });
  assert.deepEqual(refused.expect.response.body.results, [{ n: 1, s: 'refused', code: 'too-large' }]);
  assert.deepEqual(refused.expect.state.rows, base().rows);
  return [stopped, replayed, resumed, first, refused];
}

export function files() {
  return { 'push/serve.json': [...serve(), ...scopedBatches()], 'push/response-bound.json': responseBound() };
}
