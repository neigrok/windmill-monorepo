// push/conform.json: §7.4 pending writes conform to the registry. The steps run under the probe registry, which
// retires a card's `mood` and the unbranch input's `colour`. Writes an older registry queued, which declared both, are
// pushed without them, views draw only declared fields, and an Undo or Redo the device kept from then restores only
// declared fields (§7.3 Materialize). Writes a newer registry queued, which adds a card's `aside`, are pushed as they
// were committed: an older bundle leading a shared store never strips a name it does not know (§7.8).

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { freshMeta } from '../client/replica.js';
import { Registry } from '../core/registry.js';
import { intentDigest } from '../core/wire.js';
import { push } from '../server/push.js';
import { ServerState } from '../server/state.js';
import { product, productScope, registry, row, serverState, st, treeScope } from './fixtures.js';
import { Session, runSteps, settle, stepsVector } from './steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';
const BOARD = 'b_00000001';
const CHILD = 'b_00000002';
const CARD = 'cardAAAA0001';
const RETIRED = ['mood', 'colour'];
const probeJson = () => JSON.parse(readFileSync(new URL('../../probe.registry.json', import.meta.url), 'utf8'));
const card = (json) => json.types.find(({ type }) => type === 'card');

// The probe registry as an older build declared it: a card's `mood`, and a `colour` in the unbranch input.
const OLDER = (() => {
  const json = probeJson();
  json.version -= 1;
  delete card(json).retired;
  card(json).fields.mood = { kind: 'lww', writer: 'client', domain: { type: 'string' } };
  const input = json.commands.find(({ name }) => name === 'probe.unbranch').args.input.domain;
  delete input.retired;
  input.properties.colour = { type: 'string' };
  return new Registry(json);
})();

// The probe registry as a newer bundle declares it: a card's `aside` besides, additive, so the minimum stays.
const NEWER = (() => {
  const json = probeJson();
  json.version += 1;
  card(json).fields.aside = { kind: 'lww', writer: 'client', domain: { type: 'string' } };
  return new Registry(json);
})();

const cardRow = row({ t: 'card', id: CARD, born: st(1100), life: ['alive', st(1100)], f: { title: ['Old', st(1100)], mood: ['tense', st(1100)] }, seq: 2 });
const boardRow = (id, seq) => row({ t: 'board', id, born: st(1000), life: ['alive', st(1000)], seq });
const target = (name) => ({ scope: 'self/probe', t: 'card', id: CARD, slot: { kind: 'field', name } });
const update = (f, ms) => ({ t: 'card', id: CARD, born: st(1100), f: Object.fromEntries(Object.entries(f).map(([name, value]) => [name, [value, st(ms)]])) });

// A bound replica holding the card as the older build pulled it, `mood` and all, and the given outbox.
function seeded(outbox, nextN) {
  const meta = { ...freshMeta(REPLICA, 'bound', 'A'), nextN, hlc: { ms: 5000, counter: 0 }, hlcHigh: st(5000) };
  return settle({ active: REPLICA, replicas: [{ meta, confirmed: { 'self/probe': [boardRow(BOARD, 1), cardRow] }, outbox }] });
}

// The k-th gesture's one entry in `self/probe`, committed at `ms`; `n` numbers it, as the older build's push did
// before the server answered it 426.
function entry(k, state, ms, intent, { n, releaseAt = 0 } = {}) {
  const queued = { localId: `g${k}/0`, gestureId: `g${k}`, lineage: 'A', scope: 'self/probe', state, commitOrder: k, releaseAt, stamp: st(ms),
    intent: { scope: 'self/probe', ...intent, gestureId: `g${k}` } };
  if (n === undefined) return queued;
  queued.intent.n = n;
  return { ...queued, n, digest: intentDigest(queued.intent) };
}

// The server as it stands, holding what the outbox names: the card, and a board a branch created with its tree,
// which the unbranch's evidence proves unchanged.
function server() {
  const branched = { born: '1500:0:srv', life: ['alive', '1500:0:srv'] };
  return new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), [`tree:${BOARD}`]: treeScope('A', BOARD), [`tree:${CHILD}`]: treeScope('A', CHILD) },
    rows: {
      'acct:A/probe': [boardRow(BOARD, 1), row({ ...cardRow, f: { title: cardRow.f.title } }), row({ t: 'board', id: CHILD, ...branched, seq: 3 })],
      [`tree:${BOARD}`]: [row({ t: 'meta', id: 'meta', f: { title: ['Branch', '1500:0:srv'] }, seq: 1 })],
      [`tree:${CHILD}`]: [row({ t: 'meta', id: 'meta', f: { title: ['Branch', '1500:0:srv'] }, seq: 1 })],
    },
  }));
}

// What a server under `serving` answers each of `intents`, pushed alone in order, and the cards it then holds.
function admitted(intents, serving = registry) {
  let state = server();
  const results = intents.map((intent, k) => {
    const request = { replica: REPLICA, account: 'A', ackThrough: 0, intents: [{ ...intent, n: k + 1 }] };
    const pushed = push({ state, registry: serving, product, account: 'A', request, serverNow: 9000 + k });
    state = pushed.state;
    return pushed.response.body.results[0];
  });
  results.cards = state.toJSON().rows['acct:A/probe'].filter(({ t }) => t === 'card');
  return results;
}

const holdsRetired = (value) => RETIRED.some((name) => JSON.stringify(value).includes(`"${name}"`));

function outboxes() {
  const queued = [
    entry(1, 'sent', 2000, { d: [{ t: 'card', id: 'cardAAAA0002', born: st(2000), life: ['alive', st(2000)], f: { title: ['Two', st(2000)], mood: ['calm', st(2000)] } }] }, { n: 1 }),
    entry(2, 'ready', 3000, { d: [update({ mood: 'glad' }, 3000)] }),
    entry(3, 'ready', 4000, { d: [update({ title: 'New' }, 4000)], guard: [{ t: 'card', id: CARD, field: 'mood', stamp: st(1100) }, { t: 'card', id: CARD, field: 'title', stamp: st(1100) }] }),
    entry(4, 'held', 4500, { d: [update({ title: 'Held', mood: 'calm' }, 4500)] }, { releaseAt: 9500 }),
    entry(5, 'ready', 5000, { cmd: { name: 'probe.unbranch', args: {
      input: { parent: BOARD, child: CHILD, title: 'Root', colour: 'red' },
      evidence: { expectedEpoch: 'ep-1', ownedFields: [],
        unchangedCreatedRecords: [{ record: { scope: 'self/probe', t: 'board', id: CHILD }, rowSeq: 3,
          footprint: [{ slot: { kind: 'born' }, version: { kind: 'stamp', stamp: '1500:0:srv' } }, { slot: { kind: 'life' }, version: { kind: 'stamp', stamp: '1500:0:srv' } }] }],
        unchangedCreatedScopes: [{ scope: `tree/${CHILD}`, seq: 1 }] } } } }),
  ];
  const queuedBefore = stepsVector('a view draws only what the registry declares, a push carries no name it retires, and an entry left with nothing ends silently',
    { device: seeded(queued, 2), steps: [{ op: 'view', scope: 'self/probe', withHeld: true, deviceNow: 6000 }, { op: 'push', deviceNow: 6000 }] });
  const [drawn, request] = queuedBefore.expect.returns;
  assert.deepEqual(drawn.records.find(({ id }) => id === CARD).f, { title: ['Held', st(4500)], mood: ['tense', st(1100)] });
  assert.deepEqual(request.intents.map(({ gestureId, n }) => [gestureId, n]), [['g1', 1], ['g3', 2], ['g5', 3]]);
  assert.ok(!holdsRetired(request));
  assert.deepEqual(queuedBefore.expect.ended, [{ localId: 'g2/0', outcome: 'undone', event: 'silent-fold' }]);
  const held = queuedBefore.expect.device.replicas[0].outbox.find(({ localId }) => localId === 'g4/0');
  assert.deepEqual([held.state, held.intent], ['held', queued[3].intent]);
  assert.ok(admitted([0, 2, 4].map((k) => queued[k].intent)).every(({ code }) => code === 'invalid'));
  assert.ok(admitted(request.intents).every(({ code }) => code !== 'invalid'));

  const sentEmptied = [
    entry(1, 'sent', 3000, { d: [update({ mood: 'glad' }, 3000)] }, { n: 1 }),
    entry(2, 'sent', 4000, { d: [update({ title: 'New', mood: 'calm' }, 4000)] }, { n: 2 }),
  ];
  const givenBack = stepsVector('a sent entry left with nothing gives its n back: it ends silently, and every later sent entry is numbered again',
    { device: seeded(sentEmptied, 3), steps: [{ op: 'push', deviceNow: 6000 }] });
  const [renumbered] = givenBack.expect.returns;
  assert.deepEqual(renumbered.intents.map(({ gestureId, n }) => [gestureId, n]), [['g2', 1]]);
  assert.equal(givenBack.expect.device.replicas[0].meta.nextN, 2);
  assert.notEqual(givenBack.expect.device.replicas[0].outbox[0].digest, sentEmptied[1].digest);
  assert.ok(admitted(renumbered.intents).every(({ s }) => s === 'ok'));

  // Holding entries back numbers them out of commit order: here the last one committed took n 1. A store that writes
  // the renumbered entries one row at a time must never let two sent rows share an n between its statements.
  const numberedOutOfOrder = [
    entry(1, 'sent', 2000, { d: [update({ title: 'One' }, 2000)] }, { n: 4 }),
    entry(2, 'sent', 3000, { d: [update({ title: 'Two' }, 3000)] }, { n: 3 }),
    entry(3, 'sent', 4000, { d: [update({ title: 'Three' }, 4000)] }, { n: 2 }),
    entry(4, 'sent', 5000, { d: [update({ mood: 'glad' }, 5000)] }, { n: 1 }),
  ];
  const outOfOrder = stepsVector('sent entries numbered out of commit order, the first by n left with nothing: the others are numbered again in commit order',
    { device: seeded(numberedOutOfOrder, 5), steps: [{ op: 'push', deviceNow: 6000 }] });
  const [inCommitOrder] = outOfOrder.expect.returns;
  assert.deepEqual(inCommitOrder.intents.map(({ gestureId, n }) => [gestureId, n]), [['g1', 1], ['g2', 2], ['g3', 3]]);
  assert.deepEqual(outOfOrder.expect.ended, [{ localId: 'g4/0', outcome: 'undone', event: 'silent-fold' }]);
  const [renumberedReplica] = outOfOrder.expect.device.replicas;
  assert.equal(renumberedReplica.meta.nextN, 4);
  assert.deepEqual(renumberedReplica.outbox.map(({ localId, state, n, intent, digest }) => [localId, state, n, intent, digest]),
    inCommitOrder.intents.map((intent) => [`${intent.gestureId}/0`, 'sent', intent.n, intent, intentDigest(intent)]));
  assert.ok(admitted(inCommitOrder.intents).every(({ s }) => s === 'ok'));

  const newerQueued = runSteps({ device: seeded([], 1), steps: [
    { op: 'commit', scope: 'self/probe', changes: [{ op: 'create', t: 'card', id: 'cardAAAA0002', f: { title: 'Two', aside: 'kept' } }], deviceNow: 5000 },
    { op: 'commit', scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: CARD, f: { aside: 'too' } }], opts: { guard: [{ t: 'card', id: CARD, field: 'aside' }] }, deviceNow: 5001 },
  ] }, NEWER).device;
  const olderLeader = stepsVector('an older leader pushes what a newer tab queued as it was committed: a name its registry does not know stays',
    { device: newerQueued, steps: [{ op: 'push', deviceNow: 6000 }] });
  const [carried] = olderLeader.expect.returns;
  const queuedByNewer = newerQueued.replicas[0].outbox.map(({ intent }) => intent);
  assert.deepEqual(carried.intents.map(({ n, ...intent }) => intent), queuedByNewer);
  assert.deepEqual(olderLeader.expect.ended, []);
  const landed = admitted(carried.intents, NEWER);
  assert.ok(landed.every(({ s }) => s === 'ok'));
  assert.deepEqual(landed.cards.map(({ id, f }) => [id, f.aside[0]]), [[CARD, 'too'], ['cardAAAA0002', 'kept']]);
  return [queuedBefore, givenBack, outOfOrder, olderLeader];
}

// The device an older build left: its steps run under the older registry against a server of the same, each push
// answered there.
function keptByOlderBuild(...steps) {
  const rows = [boardRow(BOARD, 1), cardRow];
  const world = {
    device: settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': rows } }] }),
    state: new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') }, rows: { 'acct:A/probe': rows } })),
  };
  const session = new Session(world, {}, OLDER).local(...steps);
  session.flush();
  return session.run().device;
}

// An act over the card's title and mood, opted into Undo of both; held, it also creates a card and can undo that.
function act({ hold = false, gestureId } = {}) {
  const created = { scope: 'self/probe', t: 'card', id: 'cardAAAA0003' };
  return { op: 'commitAct', deviceNow: 5000,
    segments: [{ scope: 'self/probe', opts: { hold }, changes: [{ op: 'update', t: 'card', id: CARD, f: { title: 'New', mood: 'calm' } },
      ...(hold ? [{ op: 'create', t: 'card', id: created.id, f: { title: 'Three', mood: 'glad' } }] : [])] }],
    opts: { ...(gestureId ? { gestureId } : {}), undo: { version: 1, segments: [{ index: 0, recipes: [
      { kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: target('title') }, { target: target('mood') }] },
      ...(hold ? [{ kind: 'createdRecord', restoreCommand: 'probe.restore', record: created }] : [])] }] } } };
}

function restores() {
  const journaled = keptByOlderBuild(act());
  const [source] = journaled.replicas[0].journal[0].sourceEntries;
  assert.deepEqual(source.attempts[0].acceptedEffects[0].rows[0].slots.map(({ slot }) => slot.name), ['mood', 'title']);
  const undone = stepsVector('an Undo of an act an older registry journaled restores only the fields the registry declares',
    { device: journaled, steps: [{ op: 'requestInverse', actId: 'g1', deviceNow: 7000 }, { op: 'push', deviceNow: 7000 }] });
  const [, undoPush] = undone.expect.returns;
  assert.deepEqual(undoPush.intents[0].cmd.args.operations.map(({ kind, slot }) => [kind, slot.name]), [['field', 'title']]);

  const cancelled = keptByOlderBuild(act({ hold: true, gestureId: 'g9' }), { op: 'requestInverse', actId: 'g9', deviceNow: 5100 });
  const [cancellation] = cancelled.replicas[0].cancellations;
  assert.deepEqual([cancellation.inverseActId, ...cancellation.units.map((unit) => unit.target?.slot.name ?? unit.redoValues.f)],
    ['g1', 'mood', 'title', { title: 'Three', mood: 'glad' }]);
  const redone = stepsVector('a Redo of a cancellation an older registry kept restores and recreates only what the registry declares',
    { device: cancelled, steps: [{ op: 'requestInverse', actId: 'g1', deviceNow: 7000 }, { op: 'push', deviceNow: 7000 }] });
  const [, redoPush] = redone.expect.returns;
  assert.ok(!holdsRetired(redoPush));
  assert.deepEqual(redoPush.intents[0].cmd.args.operations.map(({ kind }) => kind), ['field', 'createRecord']);
  return [undone, redone];
}

export function files() {
  return { 'push/conform.json': [...outboxes(), ...restores()] };
}
