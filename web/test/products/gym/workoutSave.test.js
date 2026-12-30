import assert from 'node:assert/strict';
import test from 'node:test';
import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { Refusal } from '../../../../packages/api-contract/sync/reference/server/admit.js';
import { GymRefusal, isStoreFailure } from '../../../src/products/gym/errors.js';
import * as gymRuntime from '../../../src/products/gym/gymRuntime.js';
import { gymRoutes } from '../../../src/products/gym/routes.js';
import { openEngine } from '../../platform/sync/face.js';
import { confirmed, GymPhone } from './harness.mjs';

const SAVES = 'rack:workoutDrafts';
const NOW = 1_800_000_000_000;
const draftKey = 'backfill';
const input = { id: 'session00001', startedAt: NOW - 60_000, finishedAt: NOW - 1_000,
  sets: [{ id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: NOW - 5_000 }] };
const rawDraft = { date: '2027-01-15', startTime: '07:59', duration: '  59 ', unit: 'kg', routineName: 'Private session',
  groups: [{ id: 'group1', exerciseId: 'bench-press', sets: [{ id: 'set00000001', weight: '060,000', reps: '05',
    note: ' Private e\u0301 words\n' }] }] };
const correction = { requestId: 'request00001', startedAt: input.startedAt, finishedAt: input.finishedAt, routineName: 'Corrected',
  sets: [{ ...input.sets[0], setNumber: 1, reps: 6 }] };

const open = (t, product) => GymPhone.open(t, { product, start: NOW });

function savedReceipt(api, key = draftKey) {
  const receipt = api.workoutSave(key);
  assert.ok(receipt);
  assert.equal(receipt instanceof Promise, false, 'the snapshot read is synchronous');
  return receipt;
}

const savedRows = (h) => h.engine.readDeviceRows('gym')[SAVES];
const told = (h) => JSON.stringify({ events: h.events, failures: h.failures, engineEvents: h.env.events, engineFailures: h.env.failures });

test('the gym route sends engine command results to the combined receipt hook', () => {
  assert.equal(typeof gymRuntime.gymCommandResult, 'function');
  assert.equal(gymRoutes.sync.onPushResult, gymRuntime.gymCommandResult);
});

test('workout input and its exact raw draft commit together and remain pending across reopen', async (t) => {
  const h = await open(t);
  const typed = structuredClone(rawDraft);
  await h.api.importSession(input, { draftKey, draft: typed });
  typed.groups[0].sets[0].note = 'Changed after submitting';
  const receipt = savedReceipt(h.api);
  const { error, ...value } = receipt;
  assert.equal(error, null);
  assert.deepEqual(value, { status: 'pending', sessionId: input.id, draft: rawDraft, command: { name: 'gym.importSession', args: input } });
  assert.deepEqual(savedRows(h), { [draftKey]: value });
  await h.api.clearWorkoutSave(draftKey);
  assert.deepEqual(savedReceipt(h.api), receipt, 'pending input cannot be acknowledged away');
  await h.restart();
  assert.deepEqual(savedReceipt(h.api), receipt);
  assert.deepEqual(await h.commands(), [receipt.command]);
});

test('two tabs sharing IndexedDB preflight overlapping backfills inside the write lock', async (t) => {
  const h = await open(t);
  const otherTab = await openEngine(h.env.tab().options);
  t.after(() => otherTab.close());
  otherTab.observe('self/gym');
  const other = { ...input, id: 'session00002', sets: [{ ...input.sets[0], id: 'set00000002' }] };
  const results = await Promise.allSettled([
    h.api.importSession(input, { draftKey: 'first', draft: rawDraft }),
    h.composed(otherTab).importSession(other, { draftKey: 'second', draft: { ...rawDraft, routineName: 'Second private workout' } }),
  ]);
  assert.equal(results.filter((result) => result.status === 'fulfilled').length, 1);
  const refused = results.find((result) => result.status === 'rejected');
  assert.ok(refused?.status === 'rejected' && refused.reason instanceof GymRefusal);
  assert.equal(refused.reason.code, 'session-overlap');
  await h.engine.refresh();
  await otherTab.refresh();
  assert.equal((await h.commands()).length, 1);
  assert.equal(Object.keys(savedRows(h)).length, 1);
  assert.deepEqual(otherTab.readDeviceRows('gym'), h.engine.readDeviceRows('gym'));
});

test('future workout times refuse before command or raw draft persistence', async (t) => {
  const h = await open(t);
  await assert.rejects(h.api.importSession({ ...input, finishedAt: NOW + 1 }, { draftKey, draft: rawDraft }), { code: 'bad-instant' });
  assert.deepEqual(await h.commands(), []);
  assert.equal(savedRows(h), undefined);
  assert.deepEqual(h.failures, []);
});

test('an identical pending save reuses its command and original draft while a different payload refuses', async (t) => {
  const h = await open(t);
  const first = await h.api.importSession(input, { draftKey, draft: rawDraft });
  const receipt = savedReceipt(h.api);
  const retried = await h.api.importSession(structuredClone(input), { draftKey, draft: { ...rawDraft, duration: 'changed after submit' } });
  assert.deepEqual(retried, first);
  assert.deepEqual(savedReceipt(h.api), receipt);
  assert.deepEqual(await h.commands(), [receipt.command]);
  await assert.rejects(h.api.importSession({ ...input, sets: [{ ...input.sets[0], reps: 8 }] }, { draftKey, draft: rawDraft }), { code: 'save-pending' });
  assert.deepEqual(savedReceipt(h.api), receipt);
  assert.deepEqual(await h.commands(), [receipt.command]);
});

test('server acceptance settles the durable receipt and acknowledgement cannot clear a newer submission', async (t) => {
  const h = await open(t);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  const pending = savedReceipt(h.api);
  await h.sync();
  const first = savedReceipt(h.api);
  assert.deepEqual(first, { ...pending, status: 'accepted' });
  assert.deepEqual(await h.commands(), []);
  await h.restart();
  assert.deepEqual(savedReceipt(h.api), first);
  const next = { id: 'session00002', startedAt: NOW - 120_000, finishedAt: NOW - 90_000,
    sets: [{ ...input.sets[0], id: 'set00000002', completedAt: NOW - 100_000 }] };
  await h.api.importSession(next, { draftKey, draft: { ...rawDraft, duration: '30' } });
  await h.sync();
  const second = savedReceipt(h.api);
  assert.equal(second.status, 'accepted');
  assert.equal(second.sessionId, next.id);
  await h.api.clearWorkoutSave(draftKey, first.command);
  assert.deepEqual(savedReceipt(h.api), second);
  await h.api.clearWorkoutSave(draftKey, second.command);
  assert.equal(h.api.workoutSave(draftKey), null);
  await h.restart();
  assert.equal(h.api.workoutSave(draftKey), null);
});

test('a late overlap refusal keeps exact raw input across restart and resolves the conflicting session document', async (t) => {
  const conflict = { id: 'session00002', startedAt: NOW - 50_000, finishedAt: NOW - 10_000, routineName: 'Another private session' };
  const h = await open(t);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  const before = savedReceipt(h.api);
  await h.land(confirmed('session', conflict.id, { startedAt: conflict.startedAt, finishedAt: conflict.finishedAt, closedBy: 'finish', displayName: conflict.routineName }));
  await h.sync();
  assert.deepEqual(await h.commands(), []);
  for (const reopened of [false, true]) {
    if (reopened) await h.restart();
    const { error, ...receipt } = savedReceipt(h.api);
    assert.deepEqual(receipt, { ...Object.fromEntries(Object.entries(before).filter(([key]) => key !== 'error')),
      status: 'refused', code: 'session-overlap', detail: { sessionId: conflict.id } });
    assert.ok(error instanceof GymRefusal);
    assert.equal(error.code, 'session-overlap');
    assert.deepEqual(error.overlapping, conflict);
  }
  assert.equal((await h.api.session(input.id)), null, 'a refused prediction leaves no phantom session');
  assert.equal(told(h).includes('Private'), false);
});

test('a refused correction retries its original request identity and opaque draft unchanged', async (t) => {
  const product = new GymProduct();
  const runCommand = product.runCommand.bind(product);
  let refuse = true;
  product.runCommand = (context, command) => {
    if (refuse && command.name === 'gym.correctSession') { refuse = false; throw new Refusal('session-overlap', { sessionId: 'session00002' }); }
    return runCommand(context, command);
  };
  const h = await open(t, product);
  await h.api.importSession(input);
  await h.sync();
  const key = `correction:${input.id}`;
  await h.api.correctSession(input.id, correction, { draftKey: key, draft: rawDraft });
  const pending = savedReceipt(h.api, key);
  assert.deepEqual(pending.command, { name: 'gym.correctSession', args: { sessionId: input.id, ...correction } });
  await h.sync();
  assert.equal(savedReceipt(h.api, key).status, 'refused');
  await h.restart();
  await h.api.correctSession(input.id, correction, { draftKey: key, draft: rawDraft });
  assert.deepEqual(savedReceipt(h.api, key), pending);
  assert.deepEqual(await h.commands(), [pending.command]);
  await h.api.correctSession(input.id, correction, { draftKey: key, draft: { ...rawDraft, duration: 'later typing' } });
  assert.deepEqual(await h.commands(), [pending.command]);
  assert.deepEqual(savedReceipt(h.api, key).draft, rawDraft);
  await h.sync();
  assert.equal(savedReceipt(h.api, key).status, 'accepted');
  assert.equal((await h.api.session(input.id)).sets[0].reps, 6);
});

test('refusals the engine recovers from leave the sent workout receipt pending', async (t) => {
  const h = await open(t);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  const before = savedReceipt(h.api);
  const recovered = ['clock-skew', 'base-unknown', 'out-of-turn'];
  const held = [];
  h.env.transport.on('push', (serve, request) => {
    held.push(savedReceipt(h.api));
    const code = recovered.shift();
    if (code === undefined) return serve();
    const at = { wall: h.phone.now, mono: h.phone.now, boot: 'test' };
    return { response: { status: 200, body: { epoch: h.phone.server.epoch, serverTime: h.phone.now, as: 'A', lastN: 0,
      results: [{ n: request.intents[0].n, s: 'refused', code }] } },
      timing: { send: at, recv: { ...at } } };
  });
  await h.send();
  await h.pass(60_000);
  await h.sync();
  assert.deepEqual(held, [before, before, before, before]);
  assert.equal(savedReceipt(h.api).status, 'accepted');
});

for (const [status, code] of [[400, 'invalid'], [413, 'too-large']]) test(`HTTP ${status} recovers a settled refusal from the durable notice without a result hook`, async (t) => {
  const h = await open(t);
  const weighted = { ...input, sets: [{ ...input.sets[0], weightKg: 60.125 }] };
  await h.api.importSession(weighted, { draftKey, draft: rawDraft });
  h.env.transport.on('push', () => {
    const at = { wall: NOW, mono: NOW, boot: 'test' };
    return { response: { status, body: { epoch: h.phone.server.epoch, serverTime: NOW } }, timing: { send: at, recv: { ...at } } };
  });
  await h.sync();
  assert.deepEqual(await h.commands(), []);
  await h.restart();
  const receipt = savedReceipt(h.api);
  assert.equal(receipt.status, 'refused');
  assert.equal(receipt.code, code);
  assert.equal(receipt.command.args.sets[0].weightKg, 60.125, 'the raw receipt matches its normalized command notice by identity');
  assert.deepEqual(receipt.draft, rawDraft);
  assert.ok(receipt.error instanceof GymRefusal);
  assert.equal(receipt.error.code, code);
  await h.api.clearWorkoutSave(draftKey, receipt.command);
  assert.equal(h.api.workoutSave(draftKey), null);
});

test('failed storage rolls back the receipt with its command and reports only bounded operation labels', async (t) => {
  const h = await open(t);
  const before = (await h.env.device()).toJSON();
  h.env.storage.on('commit', () => { throw new DOMException('Private session detail', 'QuotaExceededError'); });
  await assert.rejects(h.api.importSession(input, { draftKey, draft: rawDraft }), isStoreFailure);
  assert.deepEqual((await h.env.device()).toJSON(), before);
  assert.equal(h.api.workoutSave(draftKey), null);
  assert.deepEqual(await h.commands(), []);
  assert.deepEqual(h.env.failures, ['storage']);
  assert.deepEqual(h.failures, []);
  assert.deepEqual(h.events, [{ operation: 'session-import', outcome: 'failed' }]);
  h.env.storage.on('commit', null);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  assert.deepEqual(savedReceipt(h.api).draft, rawDraft);
  assert.equal(told(h).includes('Private'), false);
});

test('account changes retain the draft only for its owner and reject a stale account handle', async (t) => {
  const h = await open(t);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  const owner = h.api;
  const before = savedReceipt(owner);
  await h.switchAccount('B');
  assert.equal(h.api.workoutSave(draftKey), null);
  assert.throws(() => owner.workoutSave(draftKey), { code: 'not-writable' });
  await assert.rejects(owner.importSession(input, { draftKey, draft: rawDraft }), { code: 'not-writable' });
  await assert.rejects(owner.clearWorkoutSave(draftKey), { code: 'not-writable' });
  assert.deepEqual(await h.commands(), []);
  assert.equal(savedRows(h), undefined);
  await h.switchAccount('A');
  assert.deepEqual(savedReceipt(h.api), before);
  assert.deepEqual(await h.commands(), [before.command]);
});

test('a late accepted response settles the dormant owner receipt without exposing it to the active account', async (t) => {
  const h = await open(t);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  const pending = savedReceipt(h.api);
  const answer = h.env.transport.hold('push');
  assert.equal(await h.send(), true);
  await h.switchAccount('B');
  answer.release();
  await h.pass();
  assert.equal(h.api.workoutSave(draftKey), null);
  assert.deepEqual(await h.commands(), []);
  assert.equal(savedRows(h), undefined);
  await h.switchAccount('A');
  assert.deepEqual(savedReceipt(h.api), { ...pending, status: 'accepted' });
});

for (const mode of ['closed', 'open', 'pending']) test(`runtime preflight refuses a ${mode} overlapping workout without writing`, async (t) => {
  const h = await open(t);
  const conflict = { ...input, id: 'session00002', sets: [{ ...input.sets[0], id: 'set00000002' }] };
  if (mode === 'pending') await h.api.importSession(conflict);
  else await h.land(confirmed('session', conflict.id, { startedAt: conflict.startedAt,
    ...(mode === 'closed' ? { finishedAt: conflict.finishedAt, closedBy: 'finish' } : {}) }));
  const before = (await h.env.device()).toJSON();
  await assert.rejects(h.api.importSession(input, { draftKey, draft: rawDraft }), (error) => {
    assert.ok(error instanceof GymRefusal);
    assert.equal(error.code, 'session-overlap');
    assert.equal(error.overlapping?.id, conflict.id);
    return true;
  });
  assert.deepEqual((await h.env.device()).toJSON(), before);
  assert.equal(h.api.workoutSave(draftKey), null);
});

test('backfill preflight uses the same stale close as the workout shown in the log', async (t) => {
  const h = await open(t);
  const startedAt = NOW - 86_400_000;
  const completedAt = startedAt + 60_000;
  await h.land(confirmed('session', 'sessionStale', { startedAt }),
    confirmed('set', 'setStale0001', { sessionId: 'sessionStale', exerciseId: 'bench-press',
      setNumber: 1, weightKg: 60, reps: 5, completedAt }));
  assert.equal((await h.api.session('sessionStale')).session.finishedAt, completedAt);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  assert.deepEqual(await h.commands(), [{ name: 'gym.importSession', args: input }]);
  assert.equal(savedReceipt(h.api).status, 'pending');
  assert.equal((await h.api.session('sessionStale')).session.finishedAt, completedAt);
});

for (const target of ['missing', 'open']) test(`correction preflight requires an existing finished target: ${target}`, async (t) => {
  const h = await open(t);
  if (target === 'open') await h.land(confirmed('session', input.id, { startedAt: input.startedAt }));
  const before = (await h.env.device()).toJSON();
  await assert.rejects(h.api.correctSession(input.id, correction, { draftKey, draft: rawDraft }),
    { code: target === 'open' ? 'session-open' : 'unknown-record' });
  assert.deepEqual((await h.env.device()).toJSON(), before);
  assert.equal(h.api.workoutSave(draftKey), null);
});

test('correction preflight checks future times, interval geometry and overlaps while excluding its own session', async (t) => {
  const h = await open(t);
  await h.api.importSession(input);
  await h.sync();
  const other = { id: 'session00002', startedAt: NOW - 120_000, finishedAt: NOW - 90_000 };
  await h.land(confirmed('session', other.id, { startedAt: other.startedAt, finishedAt: other.finishedAt, closedBy: 'finish' }));
  for (const [changed, code] of [
    [{ ...correction, finishedAt: NOW + 1 }, 'bad-instant'],
    [{ ...correction, startedAt: NOW - 1, finishedAt: NOW - 2 }, 'bad-instant'],
    [{ ...correction, sets: [{ ...correction.sets[0], completedAt: input.finishedAt + 1 }] }, 'bad-instant'],
    [{ ...correction, startedAt: other.startedAt, finishedAt: other.finishedAt,
      sets: [{ ...correction.sets[0], completedAt: other.startedAt + 1 }] }, 'session-overlap'],
  ]) {
    const before = (await h.env.device()).toJSON();
    await assert.rejects(h.api.correctSession(input.id, changed, { draftKey, draft: rawDraft }), { code });
    assert.deepEqual((await h.env.device()).toJSON(), before);
    assert.equal(h.api.workoutSave(draftKey), null);
  }
  await h.api.correctSession(input.id, correction, { draftKey, draft: rawDraft });
  assert.equal(savedReceipt(h.api).status, 'pending');
});

test('receipt identity follows normalized import and correction commands without rewriting their raw inputs', async (t) => {
  const h = await open(t);
  const weighted = { ...input, sets: [{ ...input.sets[0], weightKg: 60.125 }] };
  await h.api.importSession(weighted, { draftKey, draft: rawDraft });
  const pendingImport = savedReceipt(h.api);
  assert.deepEqual(pendingImport.command.args, weighted);
  assert.deepEqual(await h.commands(), [{ name: 'gym.importSession', args: { ...weighted,
    sets: [{ ...weighted.sets[0], weightKg: 60.13 }] } }]);
  await h.api.importSession(weighted, { draftKey, draft: rawDraft });
  assert.equal((await h.commands()).length, 1);
  await h.sync();
  assert.deepEqual(savedReceipt(h.api), { ...pendingImport, status: 'accepted' });
  const corrected = { ...correction, sets: [{ ...correction.sets[0], weightKg: 62.345 }] };
  await h.api.correctSession(input.id, corrected, { draftKey, draft: rawDraft });
  const pendingCorrection = savedReceipt(h.api);
  assert.deepEqual(pendingCorrection.command.args, { sessionId: input.id, ...corrected });
  assert.deepEqual(await h.commands(), [{ name: 'gym.correctSession', args: { sessionId: input.id, ...corrected,
    sets: [{ ...corrected.sets[0], weightKg: 62.35 }] } }]);
  await h.sync();
  assert.deepEqual(savedReceipt(h.api), { ...pendingCorrection, status: 'accepted' });
});

test('a failed result transaction keeps the command sent and the raw receipt pending until its response retries', async (t) => {
  const h = await open(t);
  await h.api.importSession(input, { draftKey, draft: rawDraft });
  const pending = savedReceipt(h.api);
  await h.sendLosingResults(new DOMException('Private failed receipt detail', 'QuotaExceededError'));
  assert.deepEqual(savedReceipt(h.api), pending);
  assert.equal((await h.entries())[0].state, 'sent');
  await h.restart();
  assert.deepEqual(savedReceipt(h.api), pending);
  h.env.transport.on('push', null);
  await h.sync();
  assert.deepEqual(savedReceipt(h.api), { ...pending, status: 'accepted' });
  assert.deepEqual(await h.commands(), []);
  assert.deepEqual(h.env.failures, ['storage']);
  assert.equal(told(h).includes('Private'), false);
});
