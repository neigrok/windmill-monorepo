// view/declared.json: a store may hold what another registry wrote, a newer tab's under an older leader or an older
// build's after an update. Views draw only the fields and texts the replica's own registry declares (§7.6), an Undo or a
// Redo restores only those (§7.3 Materialize), and a push carries every write as it was committed (§7.4). The steps run
// under the probe registry; what the store holds was written under WIDER, which declares a card's `aside` besides.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { freshMeta } from '../client/replica.js';
import { Registry } from '../core/registry.js';
import { ServerState } from '../server/state.js';
import { productScope, row, serverState, st } from './fixtures.js';
import { Session, settle, stepsVector } from './steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';
const CARD = 'cardAAAA0001';

const WIDER = (() => {
  const json = JSON.parse(readFileSync(new URL('../../probe.registry.json', import.meta.url), 'utf8'));
  json.types.find(({ type }) => type === 'card').fields.aside = { kind: 'lww', writer: 'client', domain: { type: 'string' } };
  return new Registry(json);
})();

const cardRow = row({ t: 'card', id: CARD, born: st(1100), life: ['alive', st(1100)], f: { title: ['Old', st(1100)], aside: ['quiet', st(1100)] }, seq: 1 });
const target = (name) => ({ scope: 'self/probe', t: 'card', id: CARD, slot: { kind: 'field', name } });

// The device a build of WIDER left: its steps run under WIDER against a server of the same, each push answered there.
function keptByWider(steps, { flushed = true } = {}) {
  const world = {
    device: settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': [cardRow] } }] }),
    state: new ServerState(serverState({ scopes: { 'acct:A/probe': productScope('A') }, rows: { 'acct:A/probe': [cardRow] } })),
  };
  const session = new Session(world, {}, WIDER).local(...steps);
  if (flushed) session.flush();
  return session.run().device;
}

// An act over the card's title and aside, opted into Undo of both; held, it also creates a card and can undo that.
function act({ hold = false, gestureId } = {}) {
  const created = { scope: 'self/probe', t: 'card', id: 'cardAAAA0003' };
  return { op: 'commitAct', deviceNow: 5000,
    segments: [{ scope: 'self/probe', opts: { hold }, changes: [{ op: 'update', t: 'card', id: CARD, f: { title: 'New', aside: 'calm' } },
      ...(hold ? [{ op: 'create', t: 'card', id: created.id, f: { title: 'Three', aside: 'glad' } }] : [])] }],
    opts: { ...(gestureId ? { gestureId } : {}), undo: { version: 1, segments: [{ index: 0, recipes: [
      { kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: target('title') }, { target: target('aside') }] },
      ...(hold ? [{ kind: 'createdRecord', restoreCommand: 'probe.restore', record: created }] : [])] }] } } };
}

function queued() {
  const change = { op: 'commit', scope: 'self/probe', deviceNow: 5000, changes: [{ op: 'update', t: 'card', id: CARD, f: { title: 'New', aside: 'calm' } }] };
  const device = keptByWider([change], { flushed: false });
  const sample = stepsVector('a view draws of a write only the fields the registry declares, and the push carries it as it was committed',
    { device, steps: [{ op: 'view', scope: 'self/probe', withHeld: true, deviceNow: 6000 }, { op: 'push', deviceNow: 6000 }] });
  const [drawn, request] = sample.expect.returns;
  assert.deepEqual(drawn.records.find(({ id }) => id === CARD).f, { title: ['New', st(5000)], aside: ['quiet', st(1100)] });
  assert.deepEqual(request.intents[0].d[0].f, { title: ['New', st(5000)], aside: ['calm', st(5000)] });
  return [sample];
}

function restores() {
  const journaled = keptByWider([act()]);
  const [source] = journaled.replicas[0].journal[0].sourceEntries;
  assert.deepEqual(source.attempts[0].acceptedEffects[0].rows[0].slots.map(({ slot }) => slot.name), ['aside', 'title']);
  const undone = stepsVector('an Undo of an act another registry journaled restores only the fields the registry declares',
    { device: journaled, steps: [{ op: 'requestInverse', actId: 'g1', deviceNow: 7000 }, { op: 'push', deviceNow: 7000 }] });
  const [, undoPush] = undone.expect.returns;
  assert.deepEqual(undoPush.intents[0].cmd.args.operations.map(({ kind, slot }) => [kind, slot.name]), [['field', 'title']]);

  const cancelled = keptByWider([act({ hold: true, gestureId: 'g9' }), { op: 'requestInverse', actId: 'g9', deviceNow: 5100 }]);
  const [cancellation] = cancelled.replicas[0].cancellations;
  assert.deepEqual([cancellation.inverseActId, ...cancellation.units.map((unit) => unit.target?.slot.name ?? unit.redoValues.f)],
    ['g1', 'aside', 'title', { title: 'Three', aside: 'glad' }]);
  const redone = stepsVector('a Redo of a cancellation another registry kept restores and recreates only what the registry declares',
    { device: cancelled, steps: [{ op: 'requestInverse', actId: 'g1', deviceNow: 7000 }, { op: 'push', deviceNow: 7000 }] });
  const [, redoPush] = redone.expect.returns;
  assert.ok(!JSON.stringify(redoPush).includes('"aside"'));
  assert.deepEqual(redoPush.intents[0].cmd.args.operations.map(({ kind }) => kind), ['field', 'createRecord']);
  return [undone, redone];
}

export function files() {
  return { 'view/declared.json': [...queued(), ...restores()] };
}
