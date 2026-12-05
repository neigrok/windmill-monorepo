// write/map.json (§7.7 write map): a command's ok result carries the server's map; the client rewrites a
// joined id in its queued entries, restamps the command's prediction to the map, observes the map, and
// gives later queued writes of the named registers fresh stamps. Responses come from the reference server.

import { freshMeta } from '../client/replica.js';
import { widestAloneBytes } from '../core/wire.js';
import { push } from '../server/push.js';
import { ServerState } from '../server/state.js';
import { OTHER, product, productScope, registry, row, serverState, st, withOrigin } from './fixtures.js';
import { runSteps, settle, stepsVector } from './steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';

// Client steps interleaved with the reference server: `respond` answers the last push step's request.
class ServerScript {
  constructor({ device, server }) {
    this.input = { device, ids: [], steps: [] };
    this.server = new ServerState(server);
  }

  add(...steps) {
    this.input.steps.push(...steps);
    return this;
  }

  push(deviceNow) {
    return this.add({ op: 'push', deviceNow });
  }

  // Answers the last push; `actor` names the engine instance that receives the response.
  respond({ serverNow, tRecv = serverNow, actor }) {
    const out = runSteps(this.input);
    const index = this.input.steps.map((step) => step.op).lastIndexOf('push');
    const pushed = push({ state: this.server, registry, product, account: 'A', request: out.returns[index], serverNow });
    this.server = pushed.state;
    return this.add({ op: 'pushResponse', response: pushed.response, deviceNow: tRecv, tSend: this.input.steps[index].deviceNow, tRecv, ...(actor ? { actor } : {}) });
  }

  limit(limits) {
    this.input.limits = limits;
    return this;
  }

  // The table the write map's key hook answers from (corpus/README.md, `renameDeviceKeys`).
  renaming(table) {
    this.input.renameDeviceKeys = table;
    return this;
  }

  vector(name) {
    return stepsVector(name, this.input);
  }
}

const OPEN_RUN = row({ t: 'run', id: 'run00001', life: ['alive', st(1300, 0, 'srv')], born: st(1300, 0, 'srv'), f: { label: ['Early', st(1300, 0, 'srv')], startedAt: [1300, st(1300, 0, 'srv')] }, seq: 1 });

function server(rows, productState) {
  return serverState({ scopes: { 'acct:A/probe': productScope('A') }, rows: { 'acct:A/probe': rows }, productState });
}

function device(confirmed) {
  return settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': confirmed } }] });
}

const commitStep = (changes, opts, deviceNow) => ({ op: 'commit', scope: 'self/probe', changes, ...(opts ? { opts } : {}), deviceNow });

const start = (id, label) => ({
  cmd: { name: 'probe.start', args: { id, ...(label ? { label } : {}), startedAt: 5000, join: true } },
  predict: [{ op: 'create', t: 'run', id, f: { ...(label ? { label } : {}), startedAt: 5000 } }],
});

const end = (runId, endedAt) => ({
  cmd: { name: 'probe.end', args: { runId, endedAt } },
  predict: [{ op: 'update', t: 'run', id: runId, f: { endedAt } }],
});

// A lap under a start that joins an open run whose id is 56 characters longer than the called one: the
// map lengthens the lap's runId past a request alone, with PUSH_MAX_BYTES at the lap's widest
// one-intent body as committed.
function outgrown() {
  const longRun = row({ t: 'run', id: `run${'0'.repeat(60)}1`, life: ['alive', st(1300, 0, 'srv')], born: st(1300, 0, 'srv'), f: { startedAt: [1300, st(1300, 0, 'srv')] }, seq: 1 });
  const lap = commitStep([{ op: 'create', t: 'lap', id: 'lap00001', f: { runId: 'run00009', weight: 40 } }], undefined, 5001);
  const committed = runSteps({ device: device([longRun]), steps: [commitStep([], start('run00009'), 5000), lap] });
  const entry = committed.device.replicas[0].outbox.find((candidate) => candidate.localId === 'g2/0');
  const limit = widestAloneBytes({ replica: REPLICA, account: 'A' }, entry.intent);
  return new ServerScript({ device: device([longRun]), server: server([longRun]) })
    .limit({ PUSH_MAX_BYTES: limit })
    .add(commitStep([], start('run00009'), 5000))
    .push(5000)
    .add(lap)
    .respond({ serverNow: 5010, tRecv: 5011 })
    .push(5012);
}

// A start that joins the open run, with later queued entries of the called id, the last a delete of it, `held` or not.
function joined(held = true) {
  return new ServerScript({ device: device([OPEN_RUN]), server: server([OPEN_RUN]) })
    .add(commitStep([], start('run00009'), 5000))
    .push(5000)
    .add(commitStep([{ op: 'create', t: 'lap', id: 'lap00001', f: { runId: 'run00009', weight: 40 } }], undefined, 5001))
    .add(commitStep([{ op: 'update', t: 'run', id: 'run00009', f: { label: 'Mine' } }], { guard: [{ t: 'run', id: 'run00009', field: 'label' }] }, 5002))
    .add(commitStep([], end('run00009', 5003), 5003))
    .add(commitStep([{ op: 'delete', t: 'run', id: 'run00009' }], held ? { hold: true } : undefined, 5004))
    .respond({ serverNow: 5010, tRecv: 5011 });
}

// The join map refusing its delete g5/0 target-merged, g5/0 a ready orphan of an earlier entry g0/0 refused invalid,
// whose notice holds g5/0's content as `origin` leaves it: the steps up to the map run first, and the map from the device
// they leave.
function mergedOrphan(name, origin) {
  const script = joined(false);
  const at = script.input.steps.length - 1;
  const { device: orphaned } = runSteps({ ...script.input, steps: script.input.steps.slice(0, at) });
  const replica = orphaned.replicas[0];
  const orphan = replica.outbox.find((entry) => entry.localId === 'g5/0');
  orphan.orphanOf = 'g0/0';
  const lap = { t: 'lap', id: 'lap00000', born: st(4999), life: ['alive', st(4999)], f: { runId: ['run00001', st(4999)], weight: [30, st(4999)] } };
  replica.notices = [{ id: 'notice:g0/0', scope: 'self/probe', code: 'invalid', content: { d: [lap], dependents: [{ d: structuredClone(orphan.intent.d), scope: orphan.scope }] }, at: 4999 }];
  withOrigin(replica, 'g0/0', origin);
  return stepsVector(name, { ...script.input, device: orphaned, steps: script.input.steps.slice(at) });
}

// A start that joins the open run, after an act that wrote device rows keyed by the called id and journaled them for its
// Undo, under the key table `renames`: a row the run already keys stands before the act.
function keyedRows(renames) {
  const title = { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } };
  const keyed = { 'picture:run00009': { lap: 2 }, 'picture:run00009-a': { lap: 3 }, 'picture:run00009-b': { lap: 4 }, 'picture:run00009-c': { lap: 5 } };
  return new ServerScript({ device: device([OPEN_RUN]), server: server([OPEN_RUN]) })
    .renaming(renames)
    .add(commitStep([{ op: 'create', t: 'card', id: 'card0001', f: { title: 'Plan' } }], { local: { 'picture:run00001-c': { lap: 1 } } }, 4999))
    .add({ op: 'commitAct', deviceNow: 5000, segments: [
      { scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'Race' } }], opts: { local: { ...keyed, 'picture:other0001': { lap: 9 } } } },
      { scope: 'self/probe', changes: [], opts: start('run00009') },
    ], opts: { undo: { version: 1, local: Object.keys(keyed), segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: title }] }] }] } } })
    .push(5000)
    .respond({ serverNow: 5010, tRecv: 5011 })
    .push(5012)
    .respond({ serverNow: 5020, tRecv: 5021 })
    .push(5022)
    .respond({ serverNow: 5030, tRecv: 5031 });
}

const rename = (key, to) => ({ product: 'probe', type: 'run', key, to });

export function files() {
  const created = new ServerScript({ device: device([]), server: server([]) })
    .add(commitStep([], start('run00009', 'Go'), 5000))
    .push(5000)
    .add(commitStep([{ op: 'create', t: 'lap', id: 'lap00001', f: { runId: 'run00009', weight: 40 } }], undefined, 5001))
    .add(commitStep([{ op: 'update', t: 'run', id: 'run00009', f: { label: 'Late' } }], undefined, 5002))
    .add(commitStep([{ op: 'delete', t: 'run', id: 'run00009' }], { hold: true }, 5003))
    .respond({ serverNow: 5010, tRecv: 5011 });

  const replayed = new ServerScript({
    device: device([]),
    server: server([row({ t: 'run', id: 'run00009', life: ['alive', st(4000, 0, 'srv')], born: st(4000, 0, 'srv'), f: { startedAt: [4000, st(4000, 0, 'srv')] }, seq: 1 })], { receipts: { 'acct:A/probe': { run00009: 'run00009' } } }),
  })
    .add(commitStep([], start('run00009'), 5000))
    .push(5000)
    .respond({ serverNow: 5010, tRecv: 5011 });

  const ended = new ServerScript({ device: device([OPEN_RUN]), server: server([OPEN_RUN]) })
    .add(commitStep([], end('run00001', 4000), 5000))
    .push(5000)
    .add(commitStep([{ op: 'update', t: 'run', id: 'run00001', f: { label: 'Renamed' } }], undefined, 5001))
    .respond({ serverNow: 5010, tRecv: 5011 });

  const restamped = new ServerScript({ device: device([]), server: server([]) })
    .add(commitStep([], start('run00009', 'Go'), 5000))
    .push(5000)
    .add(commitStep([{ op: 'update', t: 'run', id: 'run00009', f: { label: 'Mine' } }], undefined, 5001))
    .respond({ serverNow: 5010, tRecv: 5011, actor: OTHER })
    .push(5012);

  const guarded = new ServerScript({ device: device([]), server: server([]) })
    .add(commitStep([], start('run00009', 'Go'), 5000))
    .push(5000)
    .add(commitStep([{ op: 'update', t: 'run', id: 'run00009', f: { label: 'Later' } }], { guard: [{ t: 'run', id: 'run00009', field: 'label' }] }, 5001))
    .respond({ serverNow: 5010, tRecv: 5011 });

  return {
    'write/map.json': [
      created.vector('a create map restamps the prediction to the server born and stamps, and later writes of its registers tick after them'),
      joined().vector('a join map rewrites the called id in queued deltas, refs, guards, command args and predictions, and refuses a queued delete of it'),
      replayed.vector('a replayed start maps to its run without from; only the life and born move'),
      ended.vector('an end map restamps the predicted endedAt and leaves other registers alone'),
      guarded.vector('a later guard naming the predicted stamp follows the map to the server stamp, and its write ticks after it'),
      restamped.vector('a map restamps a queued write of a register it names with a fresh tick of the instance that receives the result, in its actor, though another instance committed the write'),
      keyedRows([rename('picture:{from}', 'picture:{to}'), rename('picture:{from}-a', 'picture:{to}'), rename('picture:{from}-b', null),
        rename('picture:{from}-c', 'picture:{to}-c')])
        .vector('a join moves the device rows keyed by the called id where the key table says, the first by key taking a key two rows move to, drops a row it says to drop, keeps a row already under the key one moves to, and the journal follows each row and loses the rows that went'),
      keyedRows([rename('picture:{from}', 'nowhere:{from}')])
        .vector('a join whose key table moves a row to a key the product declares no row for throws, and the result changes nothing'),
      outgrown().vector('an entry a join map lengthens past a request alone is refused too-large at numbering, with its notice, and never sent'),
      mergedOrphan('a ready orphan a join map refuses target-merged ends with no notice of its own, its content already in the origin\'s notice', 'stored'),
      mergedOrphan('a ready orphan a join map refuses target-merged whose origin notice is gone ends with a notice of its own, its code target-merged, holding its content', 'gone'),
      mergedOrphan('a ready orphan a join map refuses target-merged whose origin notice does not decode ends with a notice of its own and leaves the origin\'s as stored', 'undecodable'),
    ],
  };
}
