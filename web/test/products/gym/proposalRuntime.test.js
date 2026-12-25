import assert from 'node:assert/strict';
import test from 'node:test';
import { Refusal } from '../../../../packages/api-contract/sync/reference/server/admit.js';
import { Decision } from '../../../src/platform/domain-kit/actions.js';
import { Id } from '../../../src/platform/domain-kit/entities.js';
import { Plan } from '../../../src/platform/domain-kit/plans.js';
import { Valid } from '../../../src/platform/domain-kit/validation.js';
import { isVisible } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { registry } from '../../../src/products/gym/registry.js';
import { GymRefusals } from '../../../src/products/gym/domain/gymRules.js';
import { EntryTargets, Proposal, ProposalValue, ProposeRoutine, REMOVAL_RECEIPTS, RoutineChange } from '../../../src/products/gym/domain/proposals.js';
import { Routine, RoutineEntry, SetTarget } from '../../../src/products/gym/domain/routines.js';
import { Exercise } from '../../../src/products/gym/domain/catalogue.js';
import { isStoreFailure } from '../../../src/products/gym/errors.js';
import { GymPhone } from './harness.mjs';

const scope = 'self/gym';
const routineId = 'routine0001';
const proposalId = 'proposal001';
const routine = { id: routineId, name: 'Lower A', position: 0,
  entries: [{ exerciseId: 'back-squat', sets: [{ reps: 5, weightKg: 80 }], restSeconds: 120 }] };

// A gym phone whose account holds one routine and a proposal to remove it, or with `removing` false to change it.
async function open(t, { removing = true } = {}) {
  const a = await GymPhone.open(t);
  await prepare(a, { removing });
  a.events.length = 0;
  return a;
}

async function prepare(a, { id = proposalId, parent = routineId, removing = true } = {}) {
  await a.api.createRoutine({ ...routine, id: parent });
  await a.sync();
  const proposed = await a.phone.runner.run(ProposeRoutine({
    id: new Id(id, Proposal), routineId: new Id(parent, Routine), name: removing ? '' : 'Lower B',
    entries: removing ? [] : [new RoutineEntry(new Id('back-squat', Exercise), [new SetTarget(3, 85)], 180)],
    summary: removing ? 'Remove this routine.' : 'Heavier triples next time.', removing,
  }));
  assert.equal(proposed.kind, 'committed');
  await a.sync();
}

const receipts = (a) => a.engine.readDeviceRows('gym')[REMOVAL_RECEIPTS] ?? {};
const visible = (a, type) => a.phone.published(scope).drawn.filter((row) => row.t === type && isVisible(registry.type(type), row));

test('an offline removal keeps one pending receipt and one command across repeat Apply and reopen', async (t) => {
  const a = await open(t);
  const before = await a.api.proposal(proposalId);
  const owner = a.engine.activeBinding();
  a.env.connect(false);
  const requests = a.env.requests.length;
  const expected = { ...before, removalOutcome: 'pending', removalOwner: owner };
  assert.deepEqual(await Promise.all([a.api.applyProposal(proposalId), a.api.applyProposal(proposalId)]),
    [{ proposal: expected }, { proposal: expected }]);
  const queued = await a.entries();
  assert.equal(queued.length, 1);
  assert.deepEqual(queued[0].intent.cmd, { name: 'gym.applyProposal', args: { proposalId } });
  assert.deepEqual(visible(a, 'routine'), []);
  await a.pass();
  assert.equal(a.env.requests.length, requests);
  assert.deepEqual(await a.entries(), queued);
  assert.deepEqual(await a.api.removalReceipts(), [expected]);
  await a.api.removalReceiptShown(proposalId, owner);
  assert.equal(receipts(a)[proposalId].status, 'pending');
  await a.restart();
  assert.deepEqual(await a.api.removalReceipts(), [expected]);
  assert.deepEqual(await a.api.applyProposal(proposalId), { proposal: expected });
  assert.equal((await a.entries()).length, 1);
  assert.deepEqual(a.failures, []);
  assert.deepEqual(a.env.failures, []);
  assert.deepEqual(a.events.slice(0, 2).sort((left, right) => left.outcome < right.outcome ? -1 : left.outcome > right.outcome ? 1 : 0), [
    { operation: 'proposal-apply', outcome: 'saved-local' },
    { operation: 'proposal-apply', outcome: 'unchanged' },
  ]);
  assert.deepEqual(a.events.slice(2), [{ operation: 'proposal-apply', outcome: 'unchanged' }]);
});

test('a failed Apply stores neither its prediction nor receipt, and retry commits both', async (t) => {
  const a = await open(t);
  const before = (await a.env.device()).toJSON();
  const proposal = await a.api.proposal(proposalId);
  a.phone.failNextCommit();
  await assert.rejects(a.api.applyProposal(proposalId), isStoreFailure);
  assert.deepEqual((await a.env.device()).toJSON(), before);
  assert.deepEqual(await a.api.proposal(proposalId), proposal);
  assert.deepEqual(await a.api.removalReceipts(), []);
  assert.deepEqual(a.events, [{ operation: 'proposal-apply', outcome: 'failed' }]);
  assert.deepEqual(a.failures, []);
  assert.deepEqual(a.env.failures, ['storage']);
  assert.equal((await a.api.applyProposal(proposalId)).proposal.removalOutcome, 'pending');
  assert.equal((await a.entries()).length, 1);
  assert.equal(receipts(a)[proposalId].status, 'pending');
  assert.deepEqual(visible(a, 'routine'), []);
});

test('acceptance stays pending until pull, and the cascaded removal survives cold reopen until shown', async (t) => {
  const a = await open(t);
  const pending = (await a.api.applyProposal(proposalId)).proposal;
  const pulled = a.env.transport.hold('pull');
  assert.equal(await a.send(), true);
  assert.deepEqual((await a.entries()).map(({ state }) => state), ['acked']);
  assert.equal(receipts(a)[proposalId].status, 'applied');
  assert.deepEqual(await a.api.removalReceipts(), [pending]);
  await a.api.removalReceiptShown(proposalId, pending.removalOwner);
  assert.equal(receipts(a)[proposalId].status, 'applied');
  await a.restart();
  assert.deepEqual(await a.api.removalReceipts(), [pending]);
  pulled.release();
  await a.hear();
  assert.deepEqual(await a.entries(), []);
  assert.deepEqual(visible(a, 'routine'), []);
  assert.deepEqual(visible(a, 'proposal'), []);
  const applied = await a.api.proposal(proposalId);
  assert.equal(applied.removalOutcome, 'applied');
  assert.equal(applied.state, 'applied');
  assert.equal(applied.baseName, 'Lower A');
  assert.deepEqual(applied.changes, pending.changes);
  await a.restart();
  assert.deepEqual(await a.api.removalReceipts(), [applied]);
  const persisted = structuredClone(receipts(a));
  a.phone.failNextCommit();
  await assert.rejects(a.api.removalReceiptShown(proposalId, applied.removalOwner), isStoreFailure);
  assert.deepEqual(receipts(a), persisted);
  assert.deepEqual(await a.api.removalReceipts(), [applied]);
  await a.api.removalReceiptShown(proposalId, applied.removalOwner);
  assert.deepEqual(receipts(a), {});
  assert.deepEqual(await a.api.removalReceipts(), []);
  assert.deepEqual(await a.api.proposal(proposalId), applied, 'the mounted review retains its shown receipt');
  await a.restart();
  assert.deepEqual(await a.api.removalReceipts(), []);
  assert.equal(await a.api.proposal(proposalId), null);
});

test('a refused removal restores the routine and keeps the refusal through reopen, then retry replaces it', async (t) => {
  const a = await open(t);
  const { product } = a.env.transport;
  const apply = product.applyProposal.bind(product);
  let refuse = true;
  product.applyProposal = (...args) => {
    if (refuse) { refuse = false; throw new Refusal('proposal-superseded', { reason: 'routine-changed' }); }
    return apply(...args);
  };
  await a.api.applyProposal(proposalId);
  await a.sync();
  const refused = await a.api.proposal(proposalId);
  assert.equal(refused.removalOutcome, 'refused');
  assert.equal(refused.removalRefusal, 'That proposal has been superseded.');
  assert.deepEqual(visible(a, 'routine').map(({ id }) => id), [routineId]);
  assert.equal(receipts(a)[proposalId].status, 'refused');
  assert.equal(receipts(a)[proposalId].code, 'proposal-superseded');
  assert.deepEqual(receipts(a)[proposalId].detail, { reason: 'routine-changed' });
  await a.restart();
  assert.deepEqual(await a.api.removalReceipts(), [refused]);
  const retried = (await a.api.applyProposal(proposalId)).proposal;
  assert.equal(retried.removalOutcome, 'pending');
  assert.equal(retried.removalRefusal, undefined);
  assert.deepEqual(Object.keys(receipts(a)[proposalId]).sort(), ['snapshot', 'status']);
  assert.equal((await a.entries()).length, 1);
  await a.sync();
  const applied = await a.api.proposal(proposalId);
  assert.equal(applied.removalOutcome, 'applied');
  const accepted = structuredClone(receipts(a));
  await a.api.removalReceiptShown(proposalId, refused.removalOwner, refused.removalOutcome);
  assert.deepEqual(receipts(a), accepted, 'an observer of the old refusal cannot consume the retry’s applied receipt');
  assert.deepEqual(await a.api.removalReceipts(), [applied]);
  await a.api.removalReceiptShown(proposalId, applied.removalOwner, applied.removalOutcome);
  assert.deepEqual(receipts(a), {});
  assert.deepEqual(a.failures, []);
  assert.deepEqual(a.env.failures, []);
});

test('a failed push result transaction keeps the pending receipt and replays the accepted command after reopen', async (t) => {
  const a = await open(t);
  const pending = (await a.api.applyProposal(proposalId)).proposal;
  const snapshot = structuredClone(receipts(a));
  await a.sendLosingResults(new DOMException('the disk is full', 'QuotaExceededError'));
  const sent = a.env.requests.filter(({ endpoint }) => endpoint === 'push').at(-1).request.intents;
  assert.deepEqual((await a.entries()).map(({ state }) => state), ['sent']);
  assert.deepEqual(receipts(a), snapshot);
  assert.deepEqual((await a.env.device()).activeReplica.deviceRows('gym')[REMOVAL_RECEIPTS], snapshot);
  assert.deepEqual(await a.api.removalReceipts(), [pending]);
  assert.deepEqual(visible(a, 'routine'), []);
  assert.deepEqual(a.env.failures, ['storage']);
  await a.restart();
  assert.deepEqual(await a.api.applyProposal(proposalId), { proposal: pending });
  a.env.transport.on('push', null);
  await a.sync();
  assert.deepEqual(a.env.requests.filter(({ endpoint }) => endpoint === 'push').at(-1).request.intents, sent);
  assert.equal((await a.api.proposal(proposalId)).removalOutcome, 'applied');
  assert.deepEqual(visible(a, 'routine'), []);
  assert.deepEqual(visible(a, 'proposal'), []);
});

for (const applying of [true, false]) test(`${applying ? 'revising' : 'dismissing a removal'} predicts once and creates no removal receipt`, async (t) => {
  const a = await open(t, { removing: !applying });
  const decide = () => applying ? a.api.applyProposal(proposalId) : a.api.dismissProposal(proposalId);
  const state = applying ? 'applied' : 'dismissed';
  const first = await decide();
  assert.equal(first.proposal.state, state);
  assert.deepEqual(await decide(), first);
  assert.equal((await a.entries()).length, 1);
  assert.deepEqual(receipts(a), {});
  assert.deepEqual(await a.api.removalReceipts(), []);
  await a.sync();
  assert.equal((await a.api.proposal(proposalId)).state, state);
  assert.deepEqual(visible(a, 'routine').map((row) => row.f.name[0]), [applying ? 'Lower B' : 'Lower A']);
  assert.deepEqual(a.events, [
    { operation: applying ? 'proposal-apply' : 'proposal-dismiss', outcome: 'saved-local' },
    { operation: applying ? 'proposal-apply' : 'proposal-dismiss', outcome: 'unchanged' },
  ]);
});

test('receipt acknowledgement from a previous account cannot clear the new account’s removal', async (t) => {
  const a = await open(t);
  await a.api.applyProposal(proposalId);
  await a.sync();
  const oldRuntime = a.api;
  const oldReplica = (await a.env.device()).activeReplica.id;
  const kept = async () => (await a.env.device()).replicas.find((replica) => replica.id === oldReplica).deviceRows('gym')[REMOVAL_RECEIPTS];
  const oldOwner = a.engine.activeBinding();
  const oldReceipt = structuredClone(receipts(a));
  await a.switchAccount('B');
  assert.deepEqual(await a.api.removalReceipts(), []);
  assert.deepEqual(await kept(), oldReceipt);
  await prepare(a, { id: 'proposal002', parent: 'routine0002' });
  await a.api.applyProposal('proposal002');
  await a.sync();
  const current = structuredClone(receipts(a));
  assert.notEqual(a.engine.activeBinding(), oldOwner);
  await assert.rejects(oldRuntime.removalReceiptShown(proposalId, oldOwner), { code: 'not-writable' });
  await a.api.removalReceiptShown('proposal002', oldOwner);
  assert.deepEqual(receipts(a), current);
  await a.api.removalReceiptShown('proposal002', a.engine.activeBinding());
  assert.deepEqual(receipts(a), {});
  assert.deepEqual(await kept(), oldReceipt);
});

test('an Apply under the barbell’s load floor is a refusal event naming the floor, never a failure', async (t) => {
  const a = await open(t, { removing: false });
  const squat = new Id('back-squat', Exercise);
  const proposal = new ProposalValue({ id: new Id('proposal002', Proposal), routineId: new Id(routineId, Routine), intent: 'revise',
    proposedName: 'Lower A', summary: 'Lighter.', changes: [new RoutineChange('retargeted', squat,
      new EntryTargets([new SetTarget(5, 80)], 120), new EntryTargets([new SetTarget(5, -10)], 120))] });
  const stored = await a.phone.runner.run({ scope, refusals: GymRefusals, load: (read) => read.moment,
    decide: (moment) => {
      const plan = new Plan();
      plan.create(new Valid(proposal, moment));
      return Decision.write(plan, null);
    } });
  assert.equal(stored.kind, 'committed');
  const owed = await a.entries();
  await assert.rejects(a.api.applyProposal('proposal002'), { name: 'GymRefusal', code: 'load-floor', sentence: 'Load, 0 or more.' });
  assert.deepEqual(await a.entries(), owed, 'nothing is written');
  assert.equal((await a.api.proposal('proposal002')).state, 'pending');
  assert.deepEqual(a.events, [{ operation: 'proposal-apply', outcome: 'refused' }]);
  assert.deepEqual(a.failures, []);
});

for (const method of ['applyProposal', 'dismissProposal']) test(`${method} reports unexpected failures using only its operation`, async (t) => {
  const a = await open(t);
  const operation = method === 'applyProposal' ? 'proposal-apply' : 'proposal-dismiss';
  const before = (await a.env.device()).toJSON();
  const broken = Object.create(a.engine, { commit: { value: async () => { throw new Error('SECRET proposal content'); } } });
  await assert.rejects(a.composed(broken)[method](proposalId), { message: 'SECRET proposal content' });
  assert.deepEqual((await a.env.device()).toJSON(), before);
  assert.deepEqual(a.failures, [operation]);
  assert.deepEqual(a.events, [{ operation, outcome: 'failed' }]);
  assert.deepEqual(a.env.failures, []);
});
