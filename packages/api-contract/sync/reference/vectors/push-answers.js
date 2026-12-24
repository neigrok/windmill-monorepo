// write/push-answers.json (§7.4 Result batches, §2.5 `PushAnswer`): a product's hook reads each result inside the
// transaction that applies it, and what it answers lands with the result or not at all. The answers are written by hand,
// in the shapes the reference server gives them (§9.3).

import { freshMeta } from '../client/replica.js';
import { push as serve } from '../server/push.js';
import { ServerState } from '../server/state.js';
import { product, productScope, registry, row, serverState, st } from './fixtures.js';
import { runSteps, settle, stepsVector } from './steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';
const RUN = row({ t: 'run', id: 'run00001', life: ['alive', st(1300, 0, 'srv')], born: st(1300, 0, 'srv'), f: { startedAt: [1300, st(1300, 0, 'srv')] }, seq: 1 });
const NOTICE = { id: 'notice:g0/0', scope: 'self/probe', code: 'invalid', content: { cmd: { name: 'probe.end', args: { runId: 'run00001', endedAt: 4000 } } }, at: 4100 };

const bound = (extra = {}) => settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': [RUN] }, ...extra }] });
const lap = (k) => ({ op: 'commit', scope: 'self/probe', changes: [{ op: 'create', t: 'lap', id: `lap0000${k}`, f: { runId: 'run00001', weight: 10 * k } }], deviceNow: 5000 + k });
const end = { op: 'commit', scope: 'self/probe', changes: [], opts: { cmd: { name: 'probe.end', args: { runId: 'run00001', endedAt: 5100 } }, predict: [{ op: 'update', t: 'run', id: 'run00001', f: { endedAt: 5100 } }] }, deviceNow: 5100 };
const push = (deviceNow) => ({ op: 'push', deviceNow });
const ok = (n) => ({ n, s: 'ok', seq: n + 1 });
const answered = (epoch, results, deviceNow) => ({ op: 'pushResponse', deviceNow, response: { status: 200, body: { serverTime: deviceNow, epoch, as: 'A', lastN: results.at(-1).n, results } } });

// What the probe's hook answers: each plain result it hears leaves a device row named for its `n`, holding the answer's
// epoch; a refusal empties the rack; an ended run dismisses the notices of that command, or, in `broken`, writes a row
// under a key the product declares none for.
const heard = { command: null, s: 'ok', rows: [{ product: 'probe', key: 'picture:result-{n}', value: '{epoch}' }] };
const refused = { command: null, s: 'refused', rows: [{ product: 'probe', key: 'rack', value: null }] };
const ended = { command: 'probe.end', s: 'ok', dismiss: 'probe.end' };
const broken = { command: 'probe.end', s: 'ok', rows: [{ product: 'probe', key: 'result-{n}', value: '{epoch}' }] };

// A start that joins the open run, with a device row keyed by the called id, which the key table moves to a key the
// product declares no row for. The reference server answers the push with its join map.
function joinedUnderKeyTable(name) {
  const input = {
    device: bound({ device: { probe: { 'picture:run00009': { lap: 2 } } } }),
    renameDeviceKeys: [{ product: 'probe', type: 'run', key: 'picture:{from}', to: 'lap:{to}' }],
    steps: [lap(1), { op: 'commit', scope: 'self/probe', changes: [], deviceNow: 5002, opts: {
      cmd: { name: 'probe.start', args: { id: 'run00009', startedAt: 5002, join: true } },
      predict: [{ op: 'create', t: 'run', id: 'run00009', f: { startedAt: 5002 } }] } }, push(5010)],
  };
  const state = new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') }, rows: { 'acct:A/probe': [RUN] } }));
  const { response } = serve({ state, registry, product, account: 'A', request: runSteps(input).returns.at(-1), serverNow: 5020 });
  return stepsVector(name, { ...input, steps: [...input.steps, { op: 'pushResponse', deviceNow: 5030, tSend: 5010, tRecv: 5030, response }] });
}

export function files() {
  const hooked = (name, input) => stepsVector(name, { device: bound(), pushAnswers: [heard, refused, ended], ...input });
  const laps = [1, 2, 3, 4, 5, 6, 7, 8].map(lap);
  const recovery = { ids: ['rp_00000000000000000000000000000002'], actors: ['r_cccccccccccc'] };
  return {
    'write/push-answers.json': [
      hooked('a product\'s hook reads each result in the transaction that applies it, and the rows it answers land with the result', {
        steps: [lap(1), lap(2), push(5010), answered('ep-1', [ok(1), ok(2)], 5020)],
      }),
      hooked('a result that answers no sent entry asks no hook', {
        steps: [lap(1), push(5010), answered('ep-1', [ok(1), ok(2)], 5020)],
      }),
      hooked('a refusal asks the hook too: the row it drops goes with the refusal', {
        device: bound({ device: { probe: { rack: { plates: [20] } } } }),
        steps: [lap(1), push(5010), answered('ep-1', [{ n: 1, s: 'refused', code: 'invalid' }], 5020)],
      }),
      hooked('a hook dismisses the notices its result answers, and leaves the others', {
        device: bound({ notices: [NOTICE, { ...NOTICE, id: 'notice:g0/1', content: { cmd: { name: 'probe.start', args: { id: 'run00009', startedAt: 4000 } } } }] }),
        steps: [end, push(5110), answered('ep-1', [{ n: 1, s: 'ok', seq: 2, write: [] }], 5120)],
      }),
      hooked('under a changed epoch with no older acknowledgement, the hook is asked of every successful result in the one recovery transaction, each with the answer\'s epoch, before the epoch changes', {
        ...recovery,
        steps: [...laps, end, push(5110), answered('ep-2', [...[8, 3, 1, 2, 5, 4, 7, 6].map(ok), { n: 9, s: 'ok', seq: 10, write: [] }], 5120)],
      }),
      hooked('under a changed epoch with an older acknowledgement kept, the answer\'s results are discarded and no hook is asked', {
        ...recovery,
        steps: [lap(1), push(5010), answered('ep-1', [ok(1)], 5020), lap(2), lap(3), push(5030), answered('ep-2', [ok(2), ok(3)], 5040)],
      }),
      hooked('a hook\'s answer under a key the product declares no row for fails its batch alone: the answer\'s clock sample and the results before it stay recorded, its entry stays sent and ackThrough has not moved', {
        pushAnswers: [heard, broken],
        steps: [lap(1), lap(2), end, push(5110), answered('ep-1', [ok(1), ok(2), { n: 3, s: 'ok', seq: 4, write: [] }], 5120), push(5130)],
      }),
      hooked('under a changed epoch such an answer fails the whole recovery: no result is recorded and the epoch stands, and of the answer only its clock sample stays', {
        pushAnswers: [heard, broken],
        steps: [lap(1), lap(2), end, push(5110), answered('ep-2', [ok(1), ok(2), { n: 3, s: 'ok', seq: 4, write: [] }], 5120)],
      }),
      joinedUnderKeyTable('a write map\'s key hook that moves a row to a key the product declares none for fails its batch the same way: the answer\'s clock sample and the result before it stay'),
    ],
  };
}
