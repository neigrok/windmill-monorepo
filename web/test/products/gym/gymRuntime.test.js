import test from 'node:test';
import assert from 'node:assert/strict';
import { BrowserSyncEngine } from '../../../src/platform/sync/engine.js';
import { registry } from '../../../src/products/gym/registry.js';
import { gym as engineRegistry } from '../../platform/sync/registries.js';
import { environment, FakeTimers, heldReplicas, tick, until } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { DeviceSeat, SEAT_WILL_CHANGE_MS } from '../../../src/shell/auth/deviceSeat.js';
import { hello } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { reidentify } from '../../../../packages/api-contract/sync/reference/client/lifecycle.js';
import { GymRefusal, isStoreFailure } from '../../../src/products/gym/errors.js';
import { Note } from '../../../src/products/gym/domain/notes.js';
import { createGymApi, gymLiveHint, signInWork, watchUnreadablePlans } from '../../../src/products/gym/gymRuntime.js';
import { StatsProgress } from '../../../src/products/gym/domain/trainingReads.js';
import { spellWeightsIn } from '../../../src/products/gym/units.js';
import { confirmed } from './harness.mjs';
import { GymProduct } from '../../../../packages/api-contract/sync/reference/gym/product.js';
import { Decision } from '../../../src/platform/domain-kit/actions.js';
import { Fields, Id } from '../../../src/platform/domain-kit/entities.js';
import { Plan, Prediction } from '../../../src/platform/domain-kit/plans.js';
import { Instant } from '../../../src/platform/domain-kit/time.js';
import { Exercise } from '../../../src/products/gym/domain/catalogue.js';
import { GymRefusals } from '../../../src/products/gym/domain/gymRules.js';
import { Session, SessionValue, TrainingSet, TrainingSetValue } from '../../../src/products/gym/domain/training.js';
import { AppendSet, FinishSession, ImportedSet, ImportSession, StartSession } from '../../../src/products/gym/domain/trainingActions.js';
import { SeedExercises } from '../../../src/products/gym/domain/seedExercises.js';
import { SignedOutWorkout } from '../../../src/products/gym/domain/workoutAdoption.js';
import { WorkoutProposal } from '../../../src/products/gym/domain/workoutProposals.js';
import { Routine } from '../../../src/products/gym/domain/routines.js';
import { Remove } from '../../../src/platform/domain-kit/standardActions.js';
import { gymRoutes } from '../../../src/products/gym/routes.js';
import { Harness } from '../../platform/domain-kit/harness.js';
import { DEFAULT_NOW } from '../../platform/domain-kit/vectors.js';

async function open(t) {
  const env = environment();
  env.options.registry = engineRegistry;
  env.transport.request = async () => ({ response: hello({ state: env.state, registry: engineRegistry, account: 'A', serverTime: env.timers.time }), timing: {
    send: { wall: env.timers.time, mono: env.timers.time, boot: 'test' }, recv: { wall: env.timers.time, mono: env.timers.time, boot: 'test' },
  } });
  let engine = await BrowserSyncEngine.open(env.options);
  assert.equal((await signIn(engine, 'A')).complete, true);
  const events = [], failures = [];
  const api = createGymApi(engine, { event: (operation, outcome) => events.push({ operation, outcome }), failure: (operation) => failures.push(operation) });
  t.after(() => engine.close());
  return { env, get engine() { return engine; }, api, events, failures, reopen: async () => { engine.close(); engine = await BrowserSyncEngine.open(env.options); return createGymApi(engine); } };
}
async function confirm(engine, admitted = []) {
  const rows = engine.observe('self/gym').getSnapshot().stored;
  await engine.write(null, (device) => {
    const replica = device.activeReplica;
    replica.outbox = [];
    rows.forEach((row, index) => replica.putConfirmed('self/gym', { ...row, rc: 1000, ru: 1000, seq: index + 1 }));
    admitted.forEach((row, index) => replica.putConfirmed('self/gym', { ...row, seq: rows.length + index + 1 }));
  }, ['self/gym']);
}
const routine = { id: 'routine00001', name: 'Lower A', position: 0, entries: [{ exerciseId: 'back-squat', sets: [{ reps: 5, weightKg: 60 }, { reps: 3, weightKg: 80 }] }] };
const trainingInput = { id: 'session00001', startedAt: 100, finishedAt: 900,
  sets: [{ id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 850 }] };

test('a reader-source failure reports only the static projection operation', async (t) => {
  const { api, engine, failures, events } = await open(t);
  const error = new Error('private reader detail');
  t.mock.method(engine, 'readMetadata', () => { throw error; });
  await assert.rejects(api.sessions(), (thrown) => thrown === error);
  assert.deepEqual(failures, ['projection']);
  assert.deepEqual(events, []);
});

test('local shared-history previews retain typed rep facts and partial-pull completeness', async (t) => {
  const { api, engine } = await open(t);
  const records = [confirmed('session', 'sessionPartial', { startedAt: 1000, finishedAt: 2000 }),
    confirmed('set', 'setHeavy', { sessionId: 'sessionPartial', exerciseId: 'pull-up', weightKg: 20, reps: 5, completedAt: 1100 }),
    confirmed('set', 'setReps', { sessionId: 'sessionPartial', exerciseId: 'pull-up', weightKg: 0, reps: 10, completedAt: 1200 })];
  await engine.write(null, (device) => {
    records.forEach((record, index) => device.activeReplica.putConfirmed('self/gym', { ...record, seq: index + 1 }));
    device.activeReplica.cursors['self/gym'] = { ...device.activeReplica.cursorOf('self/gym'), booted: false };
  }, ['self/gym']);
  const { progress } = await api.history({ projection: 'progress', timeZone: 'UTC' });
  assert.equal(progress instanceof StatsProgress, true);
  assert.equal(progress.isComplete, false);
  const movement = progress.sessions[0].movements[0];
  assert.deepEqual(movement.mostReps.json, { setId: 'setReps', weightKg: 0, reps: 10 });
  assert.equal(progress.movement(movement.exerciseId).best, null);
});

test('before its first pull of gym’s scope the copy reads no last time, and once the pull lands it reads the latest', async (t) => {
  const { api, engine } = await open(t);
  const land = (booted) => engine.write(null, (device) => {
    [confirmed('session', 'sessionPulled', { startedAt: 1000, finishedAt: 2000 }),
      confirmed('set', 'setPulled', { sessionId: 'sessionPulled', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 1100 })]
      .forEach((record, index) => device.activeReplica.putConfirmed('self/gym', { ...record, seq: index + 1 }));
    device.activeReplica.cursors['self/gym'] = { ...device.activeReplica.cursorOf('self/gym'), booted };
  }, ['self/gym']);
  await land(false);
  assert.deepEqual([await api.lastTime('bench-press'), await api.lastSets()], [null, []]);
  await land(true);
  assert.deepEqual(await api.lastSets(), [{ exerciseId: 'bench-press', weightKg: 60, reps: 5, at: 1000 }]);
  assert.deepEqual(await api.lastTime('bench-press'), { exerciseId: 'bench-press',
    session: { id: 'sessionPulled', startedAt: 1000, finishedAt: 2000 }, sets: (await api.session('sessionPulled')).sets });
});

test('a sign-in that binds the anon replica in place refuses the signed-out API in words that ask no one to sign in, and its step says so', async (t) => {
  const env = environment();
  env.options.registry = engineRegistry;
  env.transport.request = async () => ({ response: hello({ state: env.state, registry: engineRegistry, account: 'A', serverTime: env.timers.time }), timing: {
    send: { wall: env.timers.time, mono: env.timers.time, boot: 'test' }, recv: { wall: env.timers.time, mono: env.timers.time, boot: 'test' },
  } });
  const engine = await BrowserSyncEngine.open(env.options);
  t.after(() => engine.close());
  const events = [], failures = [];
  const signedOut = createGymApi(engine, { event: (operation, outcome, code) => events.push({ operation, outcome, ...(code ? { code } : {}) }),
    failure: (operation) => failures.push(operation) });
  await signedOut.saveBodyweight('1970-01-01', { weightKg: 82 });
  await assert.rejects(signedOut.saveBodyweight('1970-01-01', { weightKg: -5 }), { code: 'invalid' });
  const replica = engine.activeReplica();
  assert.equal((await signIn(engine, 'A')).complete, true);
  assert.deepEqual([engine.activeReplica(), engine.getSnapshot().state], [replica, 'bound']);
  const owed = structuredClone(engine.device.activeReplica.outbox);
  await assert.rejects(signedOut.saveBodyweight('1970-01-02', { weightKg: 83 }),
    { code: 'not-writable', sentence: 'That wasn’t saved — the account on this browser changed.' });
  assert.deepEqual(engine.device.activeReplica.outbox, owed);
  assert.deepEqual(events, [{ operation: 'bodyweight-save', outcome: 'saved-local' },
    { operation: 'bodyweight-save', outcome: 'refused', code: 'domain' }, { operation: 'bodyweight-save', outcome: 'refused', code: 'not-writable' }]);
  assert.deepEqual(failures, []);
});

test('a re-identify keeps the API on the account’s replica, and a sign-out then refuses it', async (t) => {
  const { api, engine, env, events, failures } = await open(t);
  const replica = engine.activeReplica();
  await engine.write(null, (device, context) => reidentify(device.activeReplica, context));
  assert.notEqual(engine.activeReplica(), replica, 'the replica answers the server under a new id');
  assert.deepEqual(await api.saveBodyweight('1970-01-01', { weightKg: 83 }), { dateLocal: '1970-01-01', weightKg: 83, recordedAt: env.timers.time });
  assert.deepEqual((await api.bodyweight()).entries.map(({ dateLocal, weightKg }) => [dateLocal, weightKg]), [['1970-01-01', 83]]);
  engine.setOnline(false);
  await engine.beginSignOut();
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);
  await assert.rejects(api.saveBodyweight('1970-01-01', { weightKg: 84 }), { code: 'not-writable' });
  await assert.rejects(api.bodyweight(), { code: 'not-writable' });
  assert.deepEqual(engine.device.activeReplica.outbox, [], 'the anon replica owes nothing');
  assert.deepEqual(events, [{ operation: 'bodyweight-save', outcome: 'saved-local' }, { operation: 'bodyweight-save', outcome: 'refused' }]);
  assert.deepEqual(failures, []);
});

test('a malformed stored plan preserves the session and is reported once for the page, whatever reads it', async (t) => {
  const { api, engine, failures, events } = await open(t);
  watchUnreadablePlans(engine, { failure: (operation) => failures.push(operation) });
  const row = { t: 'session', id: 'sessionPrivate', seq: 1, born: '1000:0:srv', life: ['alive', '1000:0:srv'],
    f: { startedAt: [1000, '1000:0:srv'], finishedAt: [2000, '1000:0:srv'], plan: [{ routine: 42, entries: [] }, '1000:0:srv'] } };
  await engine.write(null, (device) => device.activeReplica.putConfirmed('self/gym', row), ['self/gym']);
  assert.deepEqual(await api.session(row.id), { session: { id: row.id, startedAt: 1000, finishedAt: 2000 }, sets: [] });
  assert.deepEqual((await api.sessions()).map(({ id }) => id), [row.id]);
  assert.deepEqual(failures, ['projection']);
  assert.deepEqual(events, []);
  assert.deepEqual(engine.device.activeReplica.outbox, []);
  assert.deepEqual(engine.observe('self/gym').getSnapshot().stored[0].f.plan, row.f.plan);
});

test('unreadable frozen plans allow unrelated set fixes and held workout deletion, preserving their bytes and reported once', async (t) => {
  const { api, engine, failures, events } = await open(t);
  watchUnreadablePlans(engine, { failure: (operation) => failures.push(operation) });
  const malformed = { routine: 'PRIVATE_PLAN', entries: 'PRIVATE_BAD_ENTRIES' };
  const records = [
    confirmed('session', 'sessionValid', { startedAt: 100, finishedAt: 900 }),
    confirmed('session', 'sessionBroken', { startedAt: 1000, finishedAt: 1900, plan: malformed }),
    confirmed('set', 'set00000001', { sessionId: 'sessionValid', exerciseId: 'bench-press', weightKg: 60,
      reps: 5, completedAt: 850, setNumber: 1 }),
  ];
  await engine.write(null, (device) => records.forEach((row, index) => device.activeReplica.putConfirmed('self/gym', { ...row, seq: index + 1 })), ['self/gym']);
  assert.equal((await api.fixSet('sessionValid', 'set00000001', { reps: 9 })).reps, 9);
  const gesture = await api.holdDeath('session', 'sessionBroken');
  assert.equal(typeof gesture, 'string');
  assert.deepEqual(engine.device.activeReplica.entries().map(({ intent }) => intent.d.map(({ t, id, f, life }) => ({ t, id,
    fields: Object.keys(f ?? {}), ...(life ? { life: life[0] } : {}) }))), [
    [{ t: 'set', id: 'set00000001', fields: ['reps'] }],
    [{ t: 'session', id: 'sessionBroken', fields: [], life: 'dead' }],
  ]);
  assert.equal(await api.undoDeath(gesture), true);
  assert.deepEqual(engine.observe('self/gym').getSnapshot().stored.find((row) => row.id === 'sessionBroken').f.plan, records[1].f.plan);
  assert.deepEqual(failures, ['projection']);
  assert.deepEqual(events, [{ operation: 'set-correct', outcome: 'saved-local' }, { operation: 'delete', outcome: 'held' },
    { operation: 'delete', outcome: 'undone' }]);
});

test('authoritative gym fields and independent routine creation snapshots survive persisted engine restart', async (t) => {
  const opened = await open(t);
  const { api, engine, reopen } = opened;
  assert.equal(registry.version, 17);
  assert.equal(registry.document.minVersion, 17);
  const receipt = { id: routine.id, name: 'Original lower', position: 0, revision: 1, entries: [{ position: 1, exerciseId: 'bench-press' }] };
  const rows = [
    { t: 'routine', id: routine.id, born: '1000:0:srv', life: ['alive', '1000:0:srv'], fields: { name: routine.name, position: routine.position, entries: routine.entries, revision: 7, createdEntries: 3 } },
    { t: 'routineCreation', id: routine.id, fields: { snapshot: receipt } },
    { t: 'proposal', id: 'proposal0001', born: '1000:0:srv', life: ['alive', '1000:0:srv'], fields: { routineId: routine.id, baseRevision: 6, baseName: 'Frozen lower', changeCount: 2, intent: 'revise', proposedName: 'Next lower', door: 'ask', changes: [] } },
    { t: 'note', id: 'note000001', born: '1000:0:srv', life: ['alive', '1000:0:srv'], fields: { title: 'First', body: '', ord: 'a0', updatedAt: 500 } },
  ].map(({ fields, ...row }, index) => ({ ...row, rc: 1000, ru: 2000, seq: index + 1,
    f: Object.fromEntries(Object.entries(fields).map(([name, value]) => [name, [value, '1000:0:srv']])) }));
  await engine.write(null, (device) => rows.forEach((row) => device.activeReplica.putConfirmed('self/gym', row)), ['self/gym']);
  const original = await api.routine(routine.id);
  assert.equal(original.revision, 7);
  assert.equal(original.history.at(-1).movements, 3);
  assert.equal(original.pendingProposal.changeCount, 2);
  await api.replaceRoutine(routine.id, { ...original, name: 'Edited lower', createdEntries: 999 }, original);
  await api.saveNote('note000001', { title: 'Edited', body: '', updatedAt: 999 }, (await api.notes())[0]);
  const deltas = engine.device.activeReplica.entries().flatMap((entry) => entry.intent.d);
  assert.deepEqual(deltas.map(({ t, f }) => ({ t, fields: Object.keys(f).sort() })), [
    { t: 'routine', fields: ['name'] }, { t: 'note', fields: ['title'] },
  ]);
  const pending = structuredClone(engine.device.activeReplica.outbox);
  for (const [type, id, field, value] of [
    ['routine', routine.id, 'revision', 999], ['routine', routine.id, 'createdEntries', 999],
    ['proposal', 'proposal0001', 'baseRevision', 999], ['proposal', 'proposal0001', 'baseName', 'Forged'],
    ['proposal', 'proposal0001', 'changeCount', 999], ['note', 'note000001', 'updatedAt', 999],
    ['routineCreation', routine.id, 'snapshot', {}],
  ]) {
    await assert.rejects(engine.commit('self/gym', [{ op: type === 'routineCreation' ? 'write' : 'update', t: type, id, f: { [field]: value } }]), /written by the server/);
    assert.deepEqual(engine.device.activeReplica.outbox, pending);
  }
  const resumed = await reopen();
  const saved = await resumed.routine(routine.id);
  assert.equal(saved.revision, 7);
  assert.deepEqual(saved.history.at(-1), { kind: 'created', at: 1000, movements: 3 });
  const proposal = await resumed.proposal('proposal0001');
  assert.deepEqual({ baseRevision: proposal.baseRevision, baseName: proposal.baseName, changeCount: proposal.changeCount }, { baseRevision: 6, baseName: 'Frozen lower', changeCount: 2 });
  assert.deepEqual((await resumed.notes()).map(({ id, position, title, body, updatedAt }) => ({ id, position, title, body, updatedAt })), [{ id: 'note000001', position: 0, title: 'Edited', body: '', updatedAt: 500 }]);
  await resumed.holdDeath('routine', routine.id);
  assert.equal(opened.engine.observe('self/gym').getSnapshot().drawn.find((row) => row.t === 'routine').life[0], 'dead');
  assert.equal(await resumed.routine(routine.id), null, 'a held delete is absent from the drawn read');
  assert.equal(opened.engine.observe('self/gym').getSnapshot().stored.find((row) => row.t === 'routine').life[0], 'alive');
  assert.equal(registry.type('routineCreation').field('snapshot').writer, 'server');
  assert.deepEqual(opened.engine.observe('self/gym').getSnapshot().drawn.find((row) => row.t === 'routineCreation').f.snapshot[0], receipt);
  assert.equal(opened.engine.device.activeReplica.outbox.some((entry) => entry.intent.d.some((delta) => delta.t === 'routineCreation')), false);
});

test('routine saves persist schemes and guards; stale bases refuse without partial work', async (t) => {
  const { api, engine, failures } = await open(t);
  await api.createRoutine(routine);
  const base = await api.routine(routine.id);
  assert.deepEqual(base.entries[0].sets, routine.entries[0].sets);
  await api.replaceRoutine(routine.id, { ...routine, name: 'Lower B' }, base);
  assert.deepEqual(engine.device.activeReplica.entries()[1].intent.guard.map(({ field }) => field).sort(), ['name']);
  const before = structuredClone(engine.device.activeReplica.outbox);
  await assert.rejects(api.replaceRoutine(routine.id, { ...routine, name: 'Stale' }, base), { code: 'stale' });
  assert.deepEqual(engine.device.activeReplica.outbox, before);
  assert.deepEqual(failures, []);
});

test('notes append; a move writes only the moved note order register', async (t) => {
  const { api, engine } = await open(t);
  for (let n = 1; n <= 3; n++) await api.saveNote(`note00000${n}`, { title: String(n), body: '' });
  assert.deepEqual((await api.notes()).map(({ id }) => id), ['note000001', 'note000002', 'note000003']);
  await confirm(engine);
  assert.deepEqual((await api.moveNote('note000002', 'note000003')).map(({ id, position }) => [id, position]),
    [['note000001', 0], ['note000003', 1], ['note000002', 2]]);
  assert.deepEqual((await api.notes()).map(({ id }) => id), ['note000001', 'note000003', 'note000002']);
  const [delta] = engine.device.activeReplica.entries().at(-1).intent.d;
  assert.deepEqual([delta.id, Object.keys(delta.f)], ['note000002', ['ord']]);
  await api.moveNote('note000003', null);
  assert.deepEqual((await api.notes()).map(({ id }) => id), ['note000003', 'note000001', 'note000002']);
  const before = structuredClone(engine.device.activeReplica.outbox);
  await assert.rejects(api.moveNote('note000099', null), { code: 'record-dead' });
  await assert.rejects(api.moveNote('note000001', 'note000099'), { code: 'record-dead' });
  assert.deepEqual(engine.device.activeReplica.outbox, before);
});

test('note editor guards refuse changed content and preserve the original local draft', async (t) => {
  const { api, engine } = await open(t);
  await api.saveNote('note000001', { title: 'First', body: 'Context' });
  await confirm(engine);
  const base = (await api.notes())[0];
  await api.saveNote('note000001', { title: 'First', body: 'Changed' }, base);
  await assert.rejects(api.saveNote('note000001', { title: 'First', body: 'Stale' }, base), { code: 'stale' });
  assert.deepEqual(engine.device.activeReplica.entries().at(-1).intent.guard.map(({ field }) => field), ['body']);
});

test('held deaths survive process exit; Undo restores the drawn row', async (t) => {
  const { api, engine, reopen } = await open(t);
  await api.saveNote('note000001', { title: 'First', body: '' });
  const gesture = await api.holdDeath('note', 'note000001');
  assert.equal(engine.device.activeReplica.entries().at(-1).state, 'held');
  assert.equal(engine.observe('self/gym').getSnapshot().drawn[0].life[0], 'dead');
  assert.equal((await api.notes()).length, 0);
  assert.equal(api.read((read) => read.repository(Note).capacity().used), 1);
  const resumed = await reopen();
  assert.equal(await resumed.undoDeath(gesture), true);
  assert.equal((await resumed.notes())[0].title, 'First');
});

test('account polls and focus refreshes keep a gym delete held for its full nine seconds', async (t) => {
  const { api, engine, env } = await open(t);
  const endpoints = [], request = env.transport.request;
  env.transport.request = (...args) => { endpoints.push(args[0]); return request(...args); };
  await engine.start(); await until(() => engine.leader);
  await api.saveNote('note000001', { title: 'First', body: '' }); await confirm(engine);
  const first = await api.holdDeath('note', 'note000001');
  env.timers.advance(4000);
  for (let n = 0; n < 3; n++) {
    await signIn(engine, 'A'); await engine.send();
    assert.equal(engine.device.activeReplica.entries().at(-1).state, 'held');
  }
  assert.equal(endpoints.includes('push'), false);
  assert.equal(await api.undoDeath(first), true);
  await api.holdDeath('note', 'note000001');
  env.timers.advance(8999); await signIn(engine, 'A'); await engine.send();
  assert.equal(engine.device.activeReplica.entries().at(-1).state, 'held');
  assert.equal(endpoints.includes('push'), false);
  env.timers.advance(1);
  await until(() => engine.device.activeReplica.entries().at(-1).state === 'ready');
});

test('held note deaths occupy the cap slot and allow siblings to reorder', async (t) => {
  const { api } = await open(t);
  for (let n = 0; n < 10; n++) await api.saveNote(`note0000${String(n).padStart(2, '0')}`, { title: String(n), body: '' });
  await api.holdDeath('note', 'note000000');
  const order = (await api.notes()).map(({ id }) => id);
  [order[0], order[1]] = [order[1], order[0]];
  await api.moveNote('note000002', 'note000000');
  assert.deepEqual((await api.notes()).map(({ id }) => id), order);
  await assert.rejects(api.saveNote('note000099', { title: 'Extra', body: '' }), { code: 'cap', sentence: '10 of 10 notes. Delete one to add another.' });
});

test('weigh-in puts use the transaction clock and atomically retire a held death', async (t) => {
  const { api, engine, env } = await open(t);
  await api.saveBodyweight('1970-01-01', { weightKg: 80.25, recordedAt: 999999 });
  await api.holdDeath('weighin', '1970-01-01');
  env.timers.advance(100);
  const entry = await api.saveBodyweight('1970-01-01', { weightKg: 81, recordedAt: 1 });
  assert.equal(entry.recordedAt, env.timers.time);
  assert.equal(engine.device.activeReplica.outbox.some((entry) => entry.state === 'held'), false);
  assert.deepEqual((await api.bodyweight()).latest, entry);
});

test('imports and corrections use atomic commands; offline reload retains the pending workout', async (t) => {
  const { api, engine, reopen } = await open(t);
  const imported = { id: 'session00001', startedAt: 100, finishedAt: 900, sets: [{ id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 850 }] };
  await api.importSession(imported);
  assert.deepEqual(engine.device.activeReplica.entries().at(-1).intent.cmd, { name: 'gym.importSession', args: imported });
  const resumed = await reopen();
  assert.equal((await resumed.session(imported.id)).sets[0].reps, 5);
  assert.equal((await resumed.session(imported.id)).sets[0].setNumber, undefined, 'serials belong to server admission');
  await resumed.correctSession(imported.id, { requestId: 'request00001', startedAt: 100, finishedAt: 900, routineName: 'Bench', sets: [{ ...imported.sets[0], setNumber: 1, reps: 6 }] });
  assert.equal((await resumed.session(imported.id)).sets[0].reps, 6);
});

test('training writes keep kilograms, keep an omitted note and clear a note named empty', async (t) => {
  const { api, engine, events, failures } = await open(t);
  spellWeightsIn('lb');
  t.after(() => spellWeightsIn('kg'));
  const set = { ...trainingInput.sets[0], note: 'Original' };
  await api.importSession({ ...trainingInput, sets: [set] });
  const correction = { requestId: 'request00001', startedAt: 100, finishedAt: 900, routineName: null,
    sets: [{ ...trainingInput.sets[0], setNumber: 1, weightKg: 62.345 }] };
  await api.correctSession(trainingInput.id, correction);
  assert.deepEqual(engine.device.activeReplica.entries().at(-1).intent.cmd.args, { sessionId: trainingInput.id, ...correction,
    sets: [{ ...correction.sets[0], weightKg: 62.35 }] });
  assert.equal(correction.sets[0].weightKg, 62.345, 'the caller keeps the typed input');
  assert.deepEqual((await api.session(trainingInput.id)).sets, [{ ...set, weightKg: 62.35 }]);
  await api.fixSet(trainingInput.id, set.id, { weightKg: 65, note: '' });
  await api.fixSet(trainingInput.id, set.id, { weightKg: 65 });
  assert.deepEqual((await api.session(trainingInput.id)).sets, [{ ...trainingInput.sets[0], weightKg: 65, note: '' }]);
  assert.deepEqual(events, [
    { operation: 'session-import', outcome: 'saved-local' }, { operation: 'session-correct', outcome: 'saved-local' },
    { operation: 'set-correct', outcome: 'saved-local' }, { operation: 'set-correct', outcome: 'unchanged' },
  ]);
  assert.deepEqual(failures, []);
});

test('a fix under the movement’s load floor is a refusal event that names the kept load, never a failure', async (t) => {
  const { api, engine, events, failures } = await open(t);
  await api.importSession(trainingInput);
  const owed = engine.device.activeReplica.entries().length;
  await assert.rejects(api.fixSet(trainingInput.id, trainingInput.sets[0].id, { weightKg: -2.5 }),
    { name: 'GymRefusal', code: 'load-floor', sentence: 'Enter 0 or more, or cancel to keep 60' });
  assert.equal(engine.device.activeReplica.entries().length, owed, 'nothing is written');
  assert.deepEqual(events, [{ operation: 'session-import', outcome: 'saved-local' }, { operation: 'set-correct', outcome: 'refused' }]);
  assert.deepEqual(failures, []);
});

test('a set added to a finished workout comes after its movement’s last set and keeps every other set; a workout gone or still running refuses it in its own words, never reported', async (t) => {
  const { api, engine, events, failures } = await open(t);
  await api.importSession({ ...trainingInput, sets: [...trainingInput.sets,
    { id: 'set00000002', exerciseId: 'barbell-row', weightKg: 50, reps: 8, completedAt: 900 }] });
  await engine.write(null, (device) => device.activeReplica.putConfirmed('self/gym',
    { ...confirmed('session', 'session00002', { startedAt: 1000 }), seq: 1 }), ['self/gym']);
  const before = (await api.session(trainingInput.id)).sets;
  const added = await api.addSet(trainingInput.id, 'bench-press', { weightKg: 62.5, reps: 4 });
  assert.deepEqual(await api.session(trainingInput.id), { session: { id: trainingInput.id, startedAt: 100, finishedAt: 900, routineName: '' }, sets: [
    before[0], { id: added, exerciseId: 'bench-press', weightKg: 62.5, reps: 4, note: '', completedAt: 851 }, before[1]] });
  assert.deepEqual(before, [{ ...trainingInput.sets[0], note: '' }, { id: 'set00000002', exerciseId: 'barbell-row', weightKg: 50, reps: 8, note: '', completedAt: 900 }]);
  await assert.rejects(api.addSet('session99999', 'bench-press', { weightKg: 60, reps: 5 }),
    { name: 'GymRefusal', code: 'unknown-record', sentence: 'That workout isn’t in the log any more, so the set wasn’t added.' });
  await assert.rejects(api.addSet('session00002', 'bench-press', { weightKg: 60, reps: 5 }),
    { name: 'GymRefusal', code: 'session-open', sentence: 'That workout is still running. Finish it before editing it.' });
  assert.deepEqual(events, [{ operation: 'session-import', outcome: 'saved-local' }, { operation: 'session-correct', outcome: 'saved-local' },
    { operation: 'session-correct', outcome: 'refused' }, { operation: 'session-correct', outcome: 'refused' }]);
  assert.deepEqual(failures, []);
});

test('a past workout or a correction that enters a load under the floor is a refusal event naming the floor, never a failure', async (t) => {
  const { api, engine, events, failures } = await open(t);
  const below = { ...trainingInput.sets[0], weightKg: -2.5 };
  await assert.rejects(api.importSession({ ...trainingInput, sets: [below] }),
    { name: 'GymRefusal', code: 'load-floor', sentence: 'Load, 0 or more.' });
  assert.equal(engine.device.activeReplica.entries().length, 0, 'nothing is written');
  await api.importSession(trainingInput);
  const owed = engine.device.activeReplica.entries().length;
  const correction = { requestId: 'request00001', startedAt: 100, finishedAt: 900, routineName: null,
    sets: [{ ...trainingInput.sets[0], setNumber: 1, weightKg: -12.5 }] };
  await assert.rejects(api.correctSession(trainingInput.id, correction),
    { name: 'GymRefusal', code: 'load-floor', sentence: 'Load, 0 or more.' });
  assert.equal(engine.device.activeReplica.entries().length, owed, 'nothing is written');
  assert.deepEqual(events, [
    { operation: 'session-import', outcome: 'refused' }, { operation: 'session-import', outcome: 'saved-local' },
    { operation: 'session-correct', outcome: 'refused' },
  ]);
  assert.deepEqual(failures, []);
});

test('a load past ±2,000 kg is refused in the screen’s own words and written nowhere, never a failure; at the bound it lands', async (t) => {
  const { api, engine, events, failures } = await open(t);
  await assert.rejects(api.importSession({ ...trainingInput, sets: [{ ...trainingInput.sets[0], weightKg: 1e300 }] }),
    { name: 'GymRefusal', code: 'load-bound', sentence: 'The log wouldn’t take this change as written.' });
  assert.equal(engine.device.activeReplica.entries().length, 0, 'nothing is written');
  await api.importSession(trainingInput);
  const owed = engine.device.activeReplica.entries().length;
  await assert.rejects(api.fixSet(trainingInput.id, trainingInput.sets[0].id, { weightKg: 2000.01 }),
    { name: 'GymRefusal', code: 'load-bound', sentence: 'The log wouldn’t take this change as written.' });
  const correction = { requestId: 'request00001', startedAt: 100, finishedAt: 900, routineName: null,
    sets: [{ ...trainingInput.sets[0], setNumber: 1, weightKg: 2000.005 }] };
  await assert.rejects(api.correctSession(trainingInput.id, correction), { name: 'GymRefusal', code: 'load-bound', sentence: 'The log wouldn’t take this change as written.' });
  assert.equal(engine.device.activeReplica.entries().length, owed, 'nothing is written');
  await api.fixSet(trainingInput.id, trainingInput.sets[0].id, { weightKg: 2000 });
  assert.deepEqual((await api.session(trainingInput.id)).sets, [{ ...trainingInput.sets[0], weightKg: 2000, note: '' }]);
  assert.deepEqual(events, [
    { operation: 'session-import', outcome: 'refused' }, { operation: 'session-import', outcome: 'saved-local' },
    { operation: 'set-correct', outcome: 'refused' }, { operation: 'session-correct', outcome: 'refused' },
    { operation: 'set-correct', outcome: 'saved-local' },
  ]);
  assert.deepEqual(failures, []);
});

test('offline corrections retain named sets and keep confirmed serials until admission after restart', async (t) => {
  const { api, engine, reopen } = await open(t);
  const sets = [
    { id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 600 },
    { id: 'set00000002', exerciseId: 'back-squat', weightKg: 80, reps: 5, completedAt: 700 },
    { id: 'set00000003', exerciseId: 'bench-press', weightKg: 65, reps: 5, completedAt: 800 },
  ];
  await api.importSession({ id: 'session00001', startedAt: 100, finishedAt: 900, sets });
  assert.deepEqual((await api.session('session00001')).sets.map(({ id, setNumber }) => ({ id, setNumber })), [
    { id: 'set00000001', setNumber: undefined }, { id: 'set00000002', setNumber: undefined }, { id: 'set00000003', setNumber: undefined },
  ]);
  await confirm(engine, sets.map(({ id, ...set }, index) => confirmed('set', id, {
    ...set, sessionId: 'session00001', setNumber: index === 2 ? 2 : 1,
  })));
  await api.correctSession('session00001', { requestId: 'request00001', startedAt: 100, finishedAt: 900,
    routineName: 'Corrected', sets: [{ ...sets[2], setNumber: 1, reps: 6 }] });
  const resumed = await reopen();
  assert.deepEqual(await resumed.session('session00001'), {
    session: { id: 'session00001', startedAt: 100, finishedAt: 900, routineName: 'Corrected' },
    sets: [{ id: 'set00000003', exerciseId: 'bench-press', setNumber: 2, weightKg: 65, reps: 6, note: '', completedAt: 800 }],
  });
  assert.equal((await resumed.session('session00001')).sets.length, 1);
});

test('additive corrections retain unnamed sets through offline restart', async (t) => {
  const opened = await open(t);
  const { api, engine, reopen } = opened;
  const existing = { id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 600 };
  const unnamed = { id: 'set00000002', exerciseId: 'bench-press', weightKg: 80, reps: 3, completedAt: 700, note: 'Kept' };
  await api.importSession({ id: 'session00001', startedAt: 100, finishedAt: 900, sets: [existing, unnamed] });
  await confirm(engine, [existing, unnamed].map(({ id, ...set }, index) => confirmed('set', id, {
    ...set, sessionId: 'session00001', setNumber: index + 1,
  })));
  const before = engine.observe('self/gym').getSnapshot().drawn.find((row) => row.id === unnamed.id);
  const added = { id: 'set00000003', exerciseId: 'bench-press', setNumber: 3, weightKg: 40, reps: 8, completedAt: 800, note: 'Recovered' };
  await api.correctSession('session00001', { requestId: 'request00001', startedAt: 100, finishedAt: 900,
    routineName: 'Kept', sets: [{ ...existing, setNumber: 1, reps: 6 }, added], preserveOtherSets: true });
  const resumed = await reopen();
  const { sets } = await resumed.session('session00001');
  const { setNumber, ...pending } = added;
  assert.deepEqual(sets, [
    { ...existing, setNumber: 1, reps: 6, note: '' }, { ...unnamed, setNumber: 2 }, pending,
  ]);
  assert.equal(opened.engine.device.activeReplica.entries().at(-1).intent.cmd.args.sets[1].setNumber, setNumber);
  assert.deepEqual(opened.engine.observe('self/gym').getSnapshot().drawn.find((row) => row.id === unnamed.id), before);
});

test('additive correction refuses collisions and intervals excluding retained sets without partial work', async (t) => {
  const { api, engine } = await open(t);
  await api.importSession({ id: 'session00001', startedAt: 100, finishedAt: 900,
    sets: [{ id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 600 }] });
  await confirm(engine, [confirmed('set', 'set00000001', { sessionId: 'session00001', exerciseId: 'bench-press',
    weightKg: 60, reps: 5, completedAt: 600, setNumber: 1 })]);
  const before = structuredClone(engine.device.activeReplica.outbox);
  const correction = { requestId: 'request00001', startedAt: 100, finishedAt: 900, routineName: '', preserveOtherSets: true,
    sets: [{ id: 'set00000002', exerciseId: 'bench-press', setNumber: 1, weightKg: 60, reps: 5, completedAt: 800 }] };
  await assert.rejects(api.correctSession('session00001', correction), { code: 'invalid' });
  correction.startedAt = 700;
  correction.sets[0].setNumber = 2;
  await assert.rejects(api.correctSession('session00001', correction), { code: 'bad-instant' });
  assert.deepEqual(engine.device.activeReplica.outbox, before);
  assert.equal((await api.session('session00001')).sets.length, 1);
});

test('an offline removal proposal hides its routine durably before the authoritative pull', async (t) => {
  const { api, engine, reopen } = await open(t);
  await api.createRoutine(routine);
  await confirm(engine);
  await engine.write(null, (device) => device.activeReplica.putConfirmed('self/gym', {
    t: 'proposal', id: 'proposal0001', born: '1000:0:srv', life: ['alive', '1000:0:srv'], rc: 1000, ru: 1000, seq: 2,
    f: Object.fromEntries(Object.entries({ routineId: routine.id, intent: 'remove', proposedName: routine.name,
      summary: 'Remove', door: 'ask', changes: [] }).map(([field, value]) => [field, [value, '1000:0:srv']])),
  }), ['self/gym']);
  await api.applyProposal('proposal0001');
  const resumed = await reopen();
  assert.equal(await resumed.routine(routine.id), null);
  assert.deepEqual(await resumed.routines(), []);
  const proposal = await resumed.proposal('proposal0001');
  assert.deepEqual({ state: proposal.state, removalOutcome: proposal.removalOutcome }, { state: 'pending', removalOutcome: 'pending' });
});

test('a store that cannot commit leaves no partial write, is the device’s failure, and the engine alone reports it', async (t) => {
  const { api, engine, env, failures, events } = await open(t);
  t.mock.method(engine.store, 'transact', async () => { throw new Error('SECRET workout'); });
  await assert.rejects(api.createRoutine(routine), (error) => isStoreFailure(error) && error.message === 'the device store did not commit');
  assert.deepEqual(engine.device.activeReplica.outbox, []);
  assert.deepEqual(failures, []);
  assert.deepEqual(env.failures, ['storage']);
  assert.deepEqual(events, [{ operation: 'routine-create', outcome: 'failed' }]);
});

// What each display-name write commits: the record and the name it writes.
const namesWritten = (engine) => engine.device.activeReplica.entries()
  .flatMap(({ intent }) => intent.d.map(({ t, id, f }) => [t, id, f.name?.[0] ?? f.title?.[0]]));

test('a rename writes the name trimmed and composed, and a blank one is refused before anything is written', async (t) => {
  const { api, engine, events, failures } = await open(t);
  assert.deepEqual(await api.renameExercise('back-squat', '  Cafe\u0301 squat\u3000'),
    { id: 'back-squat', name: 'Café squat', pattern: 'squat', equipment: 'barbell', stepKg: 2.5, custom: false });
  assert.deepEqual(namesWritten(engine), [['exerciseName', 'back-squat', 'Café squat']]);
  for (const blank of ['   ', ' \u3000', '\u00a0\u3000\t', '\u2028\ufeff']) {
    await assert.rejects(api.renameExercise('back-squat', blank),
      (error) => error instanceof GymRefusal && error.code === 'invalid' && error.sentence === 'A movement needs a name.');
  }
  await assert.rejects(api.renameExercise('back-squat', 'ü'.repeat(61)),
    (error) => error instanceof GymRefusal && error.code === 'invalid' && error.sentence === 'A name runs to 60 characters.');
  assert.deepEqual(namesWritten(engine), [['exerciseName', 'back-squat', 'Café squat']], 'nothing refused was written');
  assert.deepEqual(events.map(({ outcome }) => outcome), ['saved-local', 'refused', 'refused', 'refused', 'refused', 'refused']);
  assert.deepEqual(failures, [], 'a refusal is expected, and reports nothing');
});

test('a rename to the name the store already holds writes nothing; an unknown movement is refused', async (t) => {
  const { api, engine, events } = await open(t);
  assert.deepEqual(await api.renameExercise('back-squat', ' Back Squat '),
    { id: 'back-squat', name: 'Back Squat', pattern: 'squat', equipment: 'barbell', stepKg: 2.5, custom: false });
  await assert.rejects(api.renameExercise('ex_unknown', 'New'), (error) => error instanceof GymRefusal && error.code === 'record-dead');
  assert.deepEqual(engine.device.activeReplica.outbox, []);
  assert.deepEqual(events, [{ operation: 'exercise-rename', outcome: 'unchanged' }, { operation: 'exercise-rename', outcome: 'refused' }]);
});

test('a movement, a routine and a note are each created with their name trimmed, and none is written blank', async (t) => {
  const { api, engine } = await open(t);
  await api.createExercise({ id: 'ex_custom01', name: ' Zercher squat ', pattern: 'isolation', equipment: 'barbell' });
  await api.renameExercise('ex_custom01', ' Zercher ');
  await api.createRoutine({ ...routine, name: '\u3000Lower A ' });
  await api.replaceRoutine(routine.id, { ...routine, name: ' Lower B' }, await api.routine(routine.id));
  await api.saveNote('note000001', { title: ' First\u00a0', body: '' });
  const refusals = [
    [() => api.createExercise({ id: 'ex_custom02', name: '\u3000', pattern: 'isolation', equipment: 'barbell' }), 'A movement needs a name.'],
    [() => api.createRoutine({ ...routine, id: 'routine00002', name: ' \t ' }), 'Name it to save it.'],
    [async () => api.replaceRoutine(routine.id, { ...routine, name: '\u00a0' }, await api.routine(routine.id)), 'Name it to save it.'],
    [() => api.saveNote('note000002', { title: '\u3000 ', body: '' }), 'a note needs a title'],
  ];
  for (const [write, sentence] of refusals) {
    await assert.rejects(write(), (error) => error instanceof GymRefusal && error.code === 'invalid' && error.sentence === sentence);
  }
  assert.deepEqual(namesWritten(engine), [
    ['exercise', 'ex_custom01', 'Zercher squat'],
    ['exercise', 'ex_custom01', 'Zercher'],
    ['routine', 'routine00001', 'Lower A'],
    ['routine', 'routine00001', 'Lower B'],
    ['note', 'note000001', 'First'],
  ]);
});

test('custom exercise creation preserves a supplied step and validates it before committing', async (t) => {
  const { api, engine, events, failures } = await open(t);
  assert.deepEqual(await api.createExercise({ id: 'ex_custom01', name: 'Carry', pattern: 'carry', equipment: 'dumbbell', stepKg: 2.125 }),
    { id: 'ex_custom01', name: 'Carry', pattern: 'carry', equipment: 'dumbbell', stepKg: 2.13, loadCount: 2, aliases: [], custom: true });
  const before = structuredClone(engine.device.activeReplica.outbox);
  await assert.rejects(api.createExercise({ id: 'ex_custom02', name: 'Carry', pattern: 'carry', equipment: 'dumbbell', stepKg: 0 }), { code: 'invalid' });
  assert.deepEqual(engine.device.activeReplica.outbox, before);
  assert.deepEqual(events, [{ operation: 'exercise-create', outcome: 'saved-local' }, { operation: 'exercise-create', outcome: 'refused' }]);
  assert.deepEqual(failures, []);
});

test('an adapter pinned to a previous replica cannot write into another account', async (t) => {
  const { api, engine } = await open(t);
  t.mock.method(engine, 'commit', async (scope, read) => read({ binding: '["rp_another","B"]' }));
  await assert.rejects(api.createRoutine(routine), { code: 'not-writable', sentence: 'That wasn’t saved — the account on this browser changed.' });
});

test('liveHint follows the phone session and expires after four idle hours', async (t) => {
  const { env, engine } = await open(t);
  await env.pass(5 * 3600_000);
  const now = engine.physNow();
  let rows = [{ t: 'session', id: 'session0001', born: '1000:0:srv', life: ['alive', '1000:0:srv'], f: { startedAt: [now - 1000, 's'] } }];
  t.mock.method(engine, 'observe', () => ({ getSnapshot: () => ({ drawn: rows, stored: rows }) }));
  assert.equal(gymLiveHint(engine), true);
  rows[0] = { ...rows[0], f: { startedAt: [now - 4 * 3600_000, 's'] } };
  assert.equal(gymLiveHint(engine), false);
  rows.push({ t: 'set', id: 'set0000001', born: '1000:0:srv', life: ['alive', '1000:0:srv'], f: { sessionId: ['session0001', 's'], exerciseId: ['bench-press', 's'], weightKg: [60, 's'], reps: [5, 's'], completedAt: [now, 's'] } });
  assert.equal(gymLiveHint(engine), true);
  rows = [];
  assert.equal(gymLiveHint(engine), false, 'no open workout, no live hint');
});

test('workout forms preflight overlap, future instants and live correction against the transaction', async (t) => {
  const { api, engine } = await open(t);
  const imported = { id: 'session00001', startedAt: 100, finishedAt: 900, sets: [{ id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 850 }] };
  await api.importSession(imported);
  await assert.rejects(api.importSession({ ...imported, id: 'session00002', sets: [{ ...imported.sets[0], id: 'set00000002' }] }), { code: 'session-overlap' });
  await assert.rejects(api.importSession({ ...imported, id: 'session00003', finishedAt: 2000, sets: [{ ...imported.sets[0], id: 'set00000003' }] }), { code: 'bad-instant' });
  await engine.commit('self/gym', [], { cmd: { name: 'gym.start', args: { id: 'phoneSession0', startedAt: 1000, joinOpenSession: true } },
    predict: [{ op: 'create', t: 'session', id: 'phoneSession0', f: { startedAt: 1000 } }] });
  await assert.rejects(api.correctSession('phoneSession0', { requestId: 'correction00', startedAt: 100, finishedAt: 900, routineName: '',
    sets: [{ ...imported.sets[0], id: 'set00000004', setNumber: 1 }] }), { code: 'session-open' });
  assert.deepEqual(engine.device.activeReplica.entries().map((entry) => entry.intent.cmd.name), [
    'gym.importSession', 'gym.start',
  ]);
});

test('a tombstoned set cannot be corrected as if its value were saved', async (t) => {
  const { api, engine } = await open(t);
  await api.importSession({ id: 'session00001', startedAt: 100, finishedAt: 900, sets: [{ id: 'set00000001', exerciseId: 'bench-press', weightKg: 60, reps: 5, completedAt: 850 }] });
  await api.holdDeath('set', 'set00000001');
  const before = structuredClone(engine.device.activeReplica.outbox);
  await assert.rejects(api.fixSet('session00001', 'set00000001', { reps: 6 }), { code: 'record-dead' });
  assert.deepEqual(engine.device.activeReplica.outbox, before);
});

test('domain preferences save only client fields, keep untouched registers, and report unchanged and refused outcomes', async (t) => {
  const { api, engine, events, failures } = await open(t);
  await api.savePreferences({ units: 'lb', confirmHaptic: false, restSeconds: 180, restSound: false });
  assert.deepEqual(engine.device.activeReplica.entries().map(({ intent }) => intent.d.map(({ f }) => Object.keys(f).sort())),
    [[['confirmHaptic', 'units']]]);
  assert.deepEqual(await api.preferences(), { units: 'lb', confirmHaptic: false, confirmSound: false, restSound: true });
  await api.savePreferences({ units: 'lb' });
  await assert.rejects(api.savePreferences({ units: 'stone' }), { code: 'invalid' });
  assert.deepEqual(events, [
    { operation: 'preferences-save', outcome: 'saved-local' },
    { operation: 'preferences-save', outcome: 'unchanged' },
    { operation: 'preferences-save', outcome: 'refused' },
  ]);
  assert.deepEqual(failures, []);
});

// Settings' rest rows (WD10): one write of the setting changed, told as gym_preference_changed with no value.
async function restSettings(t) {
  const opened = await open(t);
  const changed = [];
  const api = createGymApi(opened.engine, { event: (operation, outcome) => opened.events.push({ operation, outcome }),
    preferred: (setting, outcome) => changed.push({ setting, outcome }), failure: (operation) => opened.failures.push(operation) });
  return { ...opened, api, changed };
}

test('a rest setting writes itself alone and is told as saved, its value never', async (t) => {
  const { api, engine, events, failures, changed } = await restSettings(t);
  await api.savePreferences({ units: 'lb' });
  await api.saveRestSetting({ restSeconds: 90 });
  await api.saveRestSetting({ restSound: false });
  await api.saveRestSetting({ restSeconds: null });
  assert.deepEqual(engine.device.activeReplica.entries().map(({ intent }) => intent.d.map(({ f }) => Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value])))),
    [[{ units: 'lb' }], [{ restSeconds: 90 }], [{ restSound: false }], [{ restSeconds: null }]]);
  assert.deepEqual(await api.preferences(), { units: 'lb', confirmHaptic: true, confirmSound: false, restSound: false });
  assert.deepEqual(changed, [{ setting: 'rest_default', outcome: 'saved' }, { setting: 'rest_sound', outcome: 'saved' },
    { setting: 'rest_default', outcome: 'saved' }]);
  assert.deepEqual(events, [{ operation: 'preferences-save', outcome: 'saved-local' }], 'a rest setting is told once, by its own event');
  assert.deepEqual(failures, []);
});

test('a rest setting the store refuses is not_stored, the gym or a moved replica refuses is refused, and an unexpected failure is failed and an Issue', async (t) => {
  const { api, engine, failures, changed } = await restSettings(t);
  await assert.rejects(api.saveRestSetting({ restSeconds: 10 }), { code: 'invalid' });
  const transact = t.mock.method(engine.store, 'transact', async () => { throw new DOMException('storage refused', 'QuotaExceededError'); });
  await assert.rejects(api.saveRestSetting({ restSeconds: 120 }), isStoreFailure);
  transact.mock.restore();
  const commit = engine.commit.bind(engine);
  const moved = t.mock.method(engine, 'commit', (scope, build) => commit(scope, (views) => build({ ...views, binding: '["rp_another","B"]' })));
  await assert.rejects(api.saveRestSetting({ restSound: false }), { code: 'not-writable' });
  moved.mock.restore();
  t.mock.method(engine, 'commit', async () => { throw new Error('SECRET record values'); });
  await assert.rejects(api.saveRestSetting({ restSeconds: 60 }), /SECRET/);
  assert.deepEqual(changed, [{ setting: 'rest_default', outcome: 'refused' }, { setting: 'rest_default', outcome: 'not_stored' },
    { setting: 'rest_sound', outcome: 'refused' }, { setting: 'rest_default', outcome: 'failed' }]);
  assert.deepEqual(failures, ['rest-save']);
  assert.deepEqual(engine.device.activeReplica.outbox, []);
});

test('domain weigh-in refusals write nothing and emit no Sentry failures', async (t) => {
  const { api, engine, events, failures } = await open(t);
  for (const [day, weightKg] of [['1970-01-02', 80], ['1970-02-30', 80], ['1970-01-01', 19]]) {
    await assert.rejects(api.saveBodyweight(day, { weightKg }), { code: 'invalid' });
  }
  assert.equal(await api.deleteBodyweight('1970-01-01'), null);
  assert.deepEqual(engine.device.activeReplica.outbox, []);
  assert.deepEqual(events, [
    ...Array.from({ length: 3 }, () => ({ operation: 'bodyweight-save', outcome: 'refused' })),
    { operation: 'delete', outcome: 'unchanged' },
  ]);
  assert.deepEqual(failures, []);
});

for (const [operation, write] of [
  ['bodyweight-save', (api) => api.saveBodyweight('1970-01-01', { weightKg: 80 })],
  ['preferences-save', (api) => api.savePreferences({ units: 'lb' })],
  ['delete', (api) => api.deleteBodyweight('1970-01-01')],
  ['note-save', (api) => api.saveNote('note000001', { title: 'Kept', body: '' })],
  ['note-reorder', (api) => api.moveNote('note000001', null)],
  ['delete', (api) => api.deleteNote('note000001')],
  ['session-import', (api) => api.importSession(trainingInput)],
  ['session-correct', (api) => api.correctSession(trainingInput.id, { requestId: 'request00001', startedAt: 100, finishedAt: 900,
    routineName: null, sets: [{ ...trainingInput.sets[0], setNumber: 1 }] })],
  ['set-correct', (api) => api.fixSet(trainingInput.id, trainingInput.sets[0].id, { reps: 6 })],
  ['session-correct', (api) => api.addSet(trainingInput.id, 'bench-press', { weightKg: 60, reps: 5 })],
  ['delete', (api) => api.holdDeath('set', trainingInput.sets[0].id)],
]) {
  test(`${operation}: a failed store keeps all data and is reported only at the storage boundary`, async (t) => {
    const { api, engine, env, failures, events } = await open(t);
    await api.saveBodyweight('1970-01-01', { weightKg: 82 });
    const before = structuredClone(engine.device.activeReplica.toJSON());
    events.length = 0;
    t.mock.method(engine.store, 'transact', async () => { throw new Error('SECRET record values'); });
    await assert.rejects(write(api), isStoreFailure);
    assert.deepEqual(engine.device.activeReplica.toJSON(), before);
    assert.deepEqual(failures, []);
    assert.deepEqual(env.failures, ['storage']);
    assert.deepEqual(events, [{ operation, outcome: 'failed' }]);
  });
  test(`${operation}: unexpected boundary errors report only the static operation`, async (t) => {
    const { api, engine, failures, events } = await open(t);
    t.mock.method(engine, 'commit', async () => { throw new Error('SECRET record values'); });
    await assert.rejects(write(api));
    assert.deepEqual(failures, [operation]);
    assert.deepEqual(events, [{ operation, outcome: 'failed' }]);
  });
  test(`${operation}: an old account adapter refuses writes after a replica switch`, async (t) => {
    const { api, engine, failures, events } = await open(t);
    const commit = engine.commit.bind(engine);
    t.mock.method(engine, 'commit', (scope, build) => commit(scope, (views) => build({ ...views, binding: '["rp_another","B"]' })));
    await assert.rejects(write(api), { code: 'not-writable' });
    assert.deepEqual(engine.device.activeReplica.outbox, []);
    assert.deepEqual(failures, []);
    assert.deepEqual(events, [{ operation, outcome: 'refused' }]);
  });
}


test('rapid preference changes compare against the previous commit and keep the last choice', async (t) => {
  const { api, events, failures } = await open(t);
  await Promise.all([api.savePreferences({ units: 'lb' }), api.savePreferences({ units: 'kg' })]);
  assert.deepEqual(await api.preferences(), { units: 'kg', confirmHaptic: true, confirmSound: false, restSound: true });
  assert.deepEqual(events, [
    { operation: 'preferences-save', outcome: 'saved-local' },
    { operation: 'preferences-save', outcome: 'saved-local' },
  ]);
  assert.deepEqual(failures, []);
});

test('domain read handles cannot follow the engine into another account', async (t) => {
  const { api, engine, failures } = await open(t);
  const metadata = engine.readMetadata.bind(engine);
  t.mock.method(engine, 'readMetadata', (...args) => ({ ...metadata(...args), binding: '["rp_another","B"]' }));
  t.mock.method(engine, 'activeBinding', () => '["rp_another","B"]');
  await assert.rejects(api.preferences(), { code: 'not-writable' });
  await assert.rejects(api.bodyweight(), { code: 'not-writable' });
  await assert.rejects(api.notes(), { code: 'not-writable' });
  assert.throws(() => api.mintNote(), { code: 'not-writable' });
  assert.deepEqual(failures, []);
});

// A browser signed out, its gym on the anon replica, every write through the domain's own actions.
async function signedOutBrowser(t, { anonymous = true } = {}) {
  const browser = await Harness.open({ registry, product: new GymProduct(), scope: Session.scope, anonymous });
  t.after(() => browser.close());
  const run = async (action) => assert.equal((await browser.runner.run(action)).kind, 'committed');
  const events = [], failures = [];
  const told = { event: (operation, outcome, code) => events.push({ operation, outcome, ...(code ? { code } : {}) }),
    failure: (operation) => failures.push(operation) };
  return { browser, run, events, failures, told,
    saved: () => browser.runner.read(Session.scope, (read) => SignedOutWorkout.read(read))
      .map((copy) => [copy.session.id.record, copy.session.isOpen, copy.sets.map((set) => set.id.record)]),
    commands: () => browser.runner.read(Session.scope, (read) => read.commands())
      .map(({ command }) => [command.name, command.args.id ?? command.args.sessionId, command.args.joinOpenSession ?? null]),
    sets: () => browser.drawn(TrainingSet).map((set) => set.id.record).sort() };
}
const benchSet = (id, session, at, weightKg = 60) => new TrainingSetValue(new Id(id, TrainingSet), session, new Id('bench-press', Exercise), weightKg, 5, new Instant(at));

test('before the seat changes each signed-out workout is saved for adoption: a finished one as one import, an open one beside its start, which does not join; told once', async (t) => {
  const { browser, run, events, failures, told, saved, commands, sets } = await signedOutBrowser(t);
  const finished = new Id('session1', Session), open = new Id('session2', Session);
  await run(StartSession({ id: finished, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  await run(AppendSet(benchSet('set00001', finished, DEFAULT_NOW - 50_000)));
  await run(FinishSession({ id: finished, finishedAt: new Instant(DEFAULT_NOW - 40_000) }));
  await run(StartSession({ id: open, startedAt: new Instant(DEFAULT_NOW - 30_000) }));
  await run(AppendSet(benchSet('set00002', open, DEFAULT_NOW - 20_000, 80)));
  const api = createGymApi(browser.engine, told);
  await api.saveSignedOutWorkouts();
  assert.deepEqual({ saved: saved(), commands: commands(), sets: sets() }, {
    saved: [['session1', false, ['set00001']], ['session2', true, ['set00002']]],
    commands: [['gym.start', 'session2', false], ['gym.importSession', 'session1', null]],
    sets: ['set00001', 'set00002'],
  });
  await api.saveSignedOutWorkouts();
  assert.deepEqual({ events, failures }, { events: [{ operation: 'workout-adopt', outcome: 'saved-local' }], failures: [] }, 'a second pass saves nothing new');
});

test('each signed-out workout is saved in an act of its own: one the import refuses, past its 200 sets, leaves the next to land', async (t) => {
  const { browser, run, events, failures, told, saved, commands } = await signedOutBrowser(t);
  const crowded = new Id('session1', Session), next = new Id('session2', Session);
  await run(StartSession({ id: crowded, startedAt: new Instant(DEFAULT_NOW - 600_000) }));
  for (let index = 1; index <= 201; index++) {
    await run(AppendSet(benchSet(`set${String(index).padStart(5, '0')}`, crowded, DEFAULT_NOW - 600_000 + index * 1000)));
  }
  await run(FinishSession({ id: crowded, finishedAt: new Instant(DEFAULT_NOW - 390_000) }));
  await run(StartSession({ id: next, startedAt: new Instant(DEFAULT_NOW - 300_000) }));
  await run(AppendSet(benchSet('set99999', next, DEFAULT_NOW - 290_000)));
  await run(FinishSession({ id: next, finishedAt: new Instant(DEFAULT_NOW - 280_000) }));
  const before = commands().filter(([, session]) => session === 'session1');
  await createGymApi(browser.engine, told).saveSignedOutWorkouts();
  assert.deepEqual({ saved: saved(), crowded: commands().filter(([, session]) => session === 'session1'),
    next: commands().filter(([, session]) => session === 'session2'), events, failures }, {
    saved: [['session2', false, ['set99999']]],
    crowded: before,
    next: [['gym.importSession', 'session2', null]],
    events: [{ operation: 'workout-adopt', outcome: 'refused', code: 'domain' }, { operation: 'workout-adopt', outcome: 'saved-local' }],
    failures: [],
  });
});

test('the route table’s hook saves them, and a bound replica or an empty anon one has none to save', async (t) => {
  const signedOut = await signedOutBrowser(t);
  assert.equal(gymRoutes.sync.seatWillChange(signedOut.browser.engine), null, 'an anon replica holding no gym work reads nothing');
  const finished = new Id('session1', Session);
  await signedOut.run(StartSession({ id: finished, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  await signedOut.run(FinishSession({ id: finished, finishedAt: new Instant(DEFAULT_NOW - 40_000) }));
  await gymRoutes.sync.seatWillChange(signedOut.browser.engine);
  assert.deepEqual(signedOut.saved(), [['session1', false, []]]);

  const account = await signedOutBrowser(t, { anonymous: false });
  await account.run(StartSession({ id: finished, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  const owed = structuredClone(account.browser.engine.device.activeReplica.outbox);
  assert.equal(gymRoutes.sync.seatWillChange(account.browser.engine), null);
  await createGymApi(account.browser.engine, account.told).saveSignedOutWorkouts();
  assert.deepEqual({ saved: account.saved(), outbox: account.browser.engine.device.activeReplica.outbox, events: account.events },
    { saved: [], outbox: owed, events: [] });
});

test('an open workout an older build started joining keeps its sets: the start that replaces it does not join, and each set is recorded with it', async (t) => {
  const { browser, run, events, told, saved, commands, sets } = await signedOutBrowser(t);
  const open = new Id('session1', Session), startedAt = new Instant(DEFAULT_NOW - 30_000);
  await run({ scope: Session.scope, refusals: GymRefusals, load: () => null,
    decide: () => Decision.write(Plan.running({ name: 'gym.start', args: { id: open.json, startedAt: startedAt.ms }, specs: [] },
      [Prediction.create(open, new SessionValue(open, startedAt, null, null, null, null, null).fields())]), open) });
  await run(AppendSet(benchSet('set00001', open, DEFAULT_NOW - 20_000)));
  await run(AppendSet(benchSet('set00002', open, DEFAULT_NOW - 10_000, 62.5)));
  await createGymApi(browser.engine, told).saveSignedOutWorkouts();
  assert.deepEqual({ saved: saved(), commands: commands(), sets: sets(), events }, {
    saved: [['session1', true, ['set00001', 'set00002']]],
    commands: [['gym.start', 'session1', false]],
    sets: ['set00001', 'set00002'],
    events: [{ operation: 'workout-adopt', outcome: 'saved-local' }],
  });
});

// An older build's signed-out workouts each hold a set it stored past the load bound, and the open one's start is that
// build's, naming no joinOpenSession. At sign-in both are saved to `rack:adoption`: the finished one's import carries its
// set for the account to judge, and the open one's start, superseded by one that does not join, took its set with it, so
// the copy alone keeps it for the person to fix. The seat changes, and nothing is reported.
test('an older build\'s signed-out workouts holding sets past the load bound are saved to rack:adoption at sign-in, and the seat changes with nothing reported', async (t) => {
  const { browser, run, events, failures, told, saved, commands, sets } = await signedOutBrowser(t);
  const finished = new Id('session1', Session), open = new Id('session2', Session), startedAt = new Instant(DEFAULT_NOW - 30_000);
  await run(StartSession({ id: finished, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  await run(AppendSet(benchSet('set00001', finished, DEFAULT_NOW - 50_000)));
  await run(FinishSession({ id: finished, finishedAt: new Instant(DEFAULT_NOW - 40_000) }));
  await run({ scope: Session.scope, refusals: GymRefusals, load: () => null,
    decide: () => Decision.write(Plan.running({ name: 'gym.start', args: { id: open.json, startedAt: startedAt.ms }, specs: [] },
      [Prediction.create(open, new SessionValue(open, startedAt, null, null, null, null, null).fields())]), open) });
  await run(AppendSet(benchSet('set00002', open, DEFAULT_NOW - 20_000)));
  for (const id of ['set00001', 'set00002']) {
    await browser.engine.commit(Session.scope, () => ({ value: null, gesture: { changes: [{ op: 'update', t: 'set', id, f: { weightKg: 1e300 } }],
      opts: { gestureId: crypto.randomUUID(), atomic: false, hold: false, guard: [], retire: [], predict: [], local: {} } } }));
  }
  const reported = [];
  const products = [{ id: 'gym', sync: { seatWillChange: (moving) => createGymApi(moving, told).saveSignedOutWorkouts() } }];
  const replicas = heldReplicas(browser.engine);
  await new DeviceSeat(products, replicas, { timers: new FakeTimers(), reportWillChange: (product, outcome) => reported.push([product, outcome]) })
    .willChange(replicas.seat);
  assert.equal((await signIn(browser.engine, 'A')).complete, true);
  const adoption = browser.runner.read(Session.scope, (read) => read.device('rack:adoption'));
  assert.deepEqual({ reported, account: browser.engine.getSnapshot().account, adoption: Object.keys(adoption ?? {}).sort(), saved: saved(),
    commands: commands(), sets: sets(), events, failures }, {
    reported: [], account: 'A', adoption: ['session1', 'session2'],
    saved: [['session1', false, ['set00001']], ['session2', true, ['set00002']]],
    commands: [['gym.importSession', 'session1', null], ['gym.start', 'session2', false]],
    sets: ['set00001'],
    events: [{ operation: 'workout-adopt', outcome: 'saved-local' }],
    failures: [],
  });
});

// The seat's five seconds run out while the hook's writes wait on a slow store, and the sign-in binds the anon replica in
// place: the hook's one act lands whole before the seat changes, or not at all, and never leaves a set only in the rack.
for (const [stalled, lands] of [[1, false], [2, true]]) test(`a seat that changes while the hook's ${stalled === 1 ? 'first' : 'second'} write waits ${lands ? 'finds the workout saved whole' : 'finds it untouched'}`, async (t) => {
  const { browser, run, events, told, saved, commands, sets } = await signedOutBrowser(t);
  const open = new Id('session1', Session), startedAt = new Instant(DEFAULT_NOW - 30_000);
  await run({ scope: Session.scope, refusals: GymRefusals, load: () => null,
    decide: () => Decision.write(Plan.running({ name: 'gym.start', args: { id: open.json, startedAt: startedAt.ms }, specs: [] },
      [Prediction.create(open, new SessionValue(open, startedAt, null, null, null, null, null).fields())]), open) });
  await run(AppendSet(benchSet('set00001', open, DEFAULT_NOW - 20_000)));
  await run(AppendSet(benchSet('set00002', open, DEFAULT_NOW - 10_000, 62.5)));
  const { engine } = browser;
  const write = engine.write.bind(engine);
  let commits = 0, release;
  const slow = new Promise((resolve) => { release = resolve; });
  t.mock.method(engine, 'write', async (operation, ...rest) => {
    if (operation === 'sync-commit' && ++commits === stalled) await slow;
    return write(operation, ...rest);
  });
  const timers = new FakeTimers();
  const reported = [];
  const products = [{ id: 'gym', sync: { seatWillChange: (moving) => createGymApi(moving, told).saveSignedOutWorkouts() } }];
  const replicas = heldReplicas(engine);
  const changing = new DeviceSeat(products, replicas, { timers, reportWillChange: (product, outcome) => reported.push([product, outcome]) })
    .willChange(replicas.seat);
  await until(() => commits >= 1);
  for (let turn = 0; turn < 20; turn++) await tick();
  timers.advance(SEAT_WILL_CHANGE_MS);
  await changing;
  assert.equal((await signIn(engine, 'A')).complete, true);
  release();
  for (let turn = 0; turn < 50; turn++) await tick();
  assert.deepEqual({ reported, account: engine.getSnapshot().account, saved: saved(), commands: commands(), sets: sets(), events }, lands
    ? { reported: [], account: 'A', saved: [['session1', true, ['set00001', 'set00002']]], commands: [['gym.start', 'session1', false]],
      sets: ['set00001', 'set00002'], events: [{ operation: 'workout-adopt', outcome: 'saved-local' }] }
    : { reported: [['gym', 'timeout']], account: 'A', saved: [], commands: [['gym.start', 'session1', null]], sets: ['set00001', 'set00002'],
      events: [{ operation: 'workout-adopt', outcome: 'refused', code: 'not-writable' }] });
});

test('a seat that moved before the hook ran refuses it as not-writable, and a store that throws is a failure; each told once and neither stops the seat', async (t) => {
  const moved = await signedOutBrowser(t);
  const finished = new Id('session1', Session);
  await moved.run(StartSession({ id: finished, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  await moved.run(FinishSession({ id: finished, finishedAt: new Instant(DEFAULT_NOW - 40_000) }));
  const before = createGymApi(moved.browser.engine, moved.told);
  assert.equal((await signIn(moved.browser.engine, 'A')).complete, true);
  await before.saveSignedOutWorkouts();
  assert.deepEqual({ events: moved.events, failures: moved.failures },
    { events: [{ operation: 'workout-adopt', outcome: 'refused', code: 'not-writable' }], failures: [] });

  const failing = await signedOutBrowser(t);
  await failing.run(StartSession({ id: finished, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  const thrown = new Error('private detail');
  t.mock.method(failing.browser.engine, 'commitAct', async () => { throw thrown; });
  const reported = [];
  await createGymApi(failing.browser.engine, { ...failing.told, failure: (operation, error) => reported.push([operation, error]) }).saveSignedOutWorkouts();
  assert.deepEqual({ events: failing.events, reported }, { events: [{ operation: 'workout-adopt', outcome: 'failed' }], reported: [['workout-adopt', thrown]] });
});

// In this browser over the runtime: the copies saved for the account, each with its reason and its one answer, from a
// start that lost a race to the phone's through Keep as finished to the copy let go once the account holds it.
test('In this browser draws each copy with its reason and its one answer, and a kept copy is on its way until the account takes it', async (t) => {
  const minute = 60_000;
  const bench = new Id('bench-press', Exercise);
  const phone = await Harness.open({ registry, product: new GymProduct(), scope: Session.scope });
  t.after(() => phone.close());
  phone.server.product.seeds = Object.fromEntries(SeedExercises.all.map((seed) => [String(seed.id.record), seed.fields()]));
  const browser = await phone.device();
  const recovered = [], failures = [];
  const api = createGymApi(browser.engine, { recovered: (outcome, reason) => recovered.push([outcome, reason]), failure: (operation) => failures.push(operation) });
  await phone.sync();
  const landed = new SessionValue(new Id('landedL1', Session), new Instant(DEFAULT_NOW - 300 * minute), new Instant(DEFAULT_NOW - 240 * minute), 'finish');
  const landedSets = [0, 1].map((index) => new TrainingSetValue(new Id(`landedL1s${index}`, TrainingSet), landed.id, bench, 60, 5, new Instant(DEFAULT_NOW - (290 - index * 10) * minute)));
  const crossing = new SessionValue(new Id('crossC01', Session), new Instant(DEFAULT_NOW - 290 * minute), new Instant(DEFAULT_NOW - 250 * minute), 'finish');
  const crossingSet = new TrainingSetValue(new Id('crossC01s0', TrainingSet), crossing.id, bench, 50, 5, new Instant(DEFAULT_NOW - 280 * minute));
  const [first] = landedSets;
  assert.equal((await phone.runner.run(ImportSession({ id: landed.id, startedAt: landed.startedAt, finishedAt: landed.finishedAt,
    sets: [new ImportedSet({ id: first.id, exerciseId: bench, weightKg: 60, reps: 5, completedAt: first.completedAt, note: '' })] }))).kind, 'committed');
  await phone.sync();
  assert.equal((await browser.runner.run({ scope: Session.scope, refusals: GymRefusals, load: (read) => SignedOutWorkout.read(read),
    decide: (saved) => {
      const plan = new Plan();
      plan.device(SignedOutWorkout.key, SignedOutWorkout.saved(saved, [new SignedOutWorkout(landed, landedSets), new SignedOutWorkout(crossing, [crossingSet])]));
      return Decision.write(plan, null);
    } })).kind, 'committed');
  // Both start with no connection; the phone, which sends first, wins the race.
  const lost = new Id('lostS001', Session);
  assert.equal((await phone.runner.run(StartSession({ id: new Id('phoneOpen', Session), startedAt: new Instant(DEFAULT_NOW - 30 * minute) }))).kind, 'committed');
  assert.equal((await browser.runner.run(StartSession({ id: lost, startedAt: new Instant(DEFAULT_NOW - 20 * minute) }))).kind, 'committed');
  assert.equal((await browser.runner.run(AppendSet(new TrainingSetValue(new Id('lostS001s0', TrainingSet), lost, bench, 70, 5, new Instant(DEFAULT_NOW - 15 * minute))))).kind, 'committed');
  await phone.sync();
  const [notice] = browser.engine.observe(Session.scope).getSnapshot().notices;
  assert.equal(await api.saveRefusedStart(notice.id), 1);
  assert.equal(await api.saveRefusedStart(notice.id), 0, 'a copy already saved is said once');
  const drawn = () => api.browserCopies().map(({ id, title, sets, stranded, reason, answer }) => ({ id, title, sets, stranded, reason, answer }));
  assert.deepEqual(drawn(), [
    { id: 'landedL1', title: 'Free session', sets: 1, stranded: true, reason: 'unsent', answer: 'retry' },
    { id: 'crossC01', title: 'Free session', sets: 1, stranded: false, reason: 'session-overlap', answer: null },
    { id: 'lostS001', title: 'Free session', sets: 1, stranded: false, reason: 'session-open', answer: 'keep' },
  ]);
  assert.equal(await api.keepCopy('lostS001'), true);
  assert.equal(await api.retryCopy('landedL1'), true);
  assert.deepEqual(drawn().filter((copy) => copy.reason === null).map((copy) => copy.id).sort(), ['landedL1', 'lostS001'], 'on their way');
  await phone.sync();
  await api.settleBrowserCopies();
  assert.deepEqual({ copies: drawn(), recovered, failures, notices: browser.engine.observe(Session.scope).getSnapshot().notices.filter((each) => !each.dismissed).length }, {
    copies: [{ id: 'crossC01', title: 'Free session', sets: 1, stranded: false, reason: 'session-overlap', answer: null }],
    recovered: [['saved', 'session-open'], ['kept', 'session-open'], ['retried', 'unsent']], failures: [], notices: 0,
  });
});

// The sign-in question in gym's count (web-device-parity §3, consistency 7d): every kind of gym work the browser holds,
// each named, so the question names everything its Add joins and its Discard deletes.
test('the sign-in question names every kind of gym work the browser holds, movements and settings in words of their own, and work that draws none of them by its changes; each step is told', async (t) => {
  const { browser } = await signedOutBrowser(t);
  const api = createGymApi(browser.engine);
  await api.createRoutine({ id: 'rt_pushday1', name: 'Push day', position: 0, entries: [{ exerciseId: 'bench-press', sets: [{ reps: 8 }] }] });
  await api.createExercise({ id: 'ex_sledpush', name: 'Sled Push', pattern: 'press', equipment: 'machine' });
  await api.renameExercise('bench-press', 'Bench (browser)');
  await api.savePreferences({ units: 'lb' });
  const told = [];
  const work = signInWork(browser.engine, { counted: ['l1', 'l2', 'l3', 'l4', 'l5'] }, { told: (name, props) => told.push([name, props]) });
  for (const step of ['shown', 'discard', 'nothing else']) work.onStep(step);
  assert.deepEqual({ items: work.items, total: work.total, held: work.held, told }, {
    items: [{ label: '1 routine', detail: 'Push day' }, { label: '2 movements', detail: 'Bench (browser) · Sled Push' }, { label: 'your settings' }],
    total: 4, held: 'training',
    told: [['gym_signin_decision', { step: 'shown', count_bucket: '2-5' }], ['gym_signin_decision', { step: 'discard', count_bucket: '2-5' }]],
  });

  const deleted = await signedOutBrowser(t);
  const workout = new Id('session1', Session);
  await deleted.run(StartSession({ id: workout, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  await deleted.run(AppendSet(benchSet('set00001', workout, DEFAULT_NOW - 50_000)));
  await deleted.run(new Remove(workout, GymRefusals));
  const gone = signInWork(deleted.browser.engine, { counted: ['l1', 'l2', 'l3'] }, { told: () => {} });
  assert.deepEqual({ items: gone.items, total: gone.total }, { items: [{ label: '3 changes' }], total: 3 }, 'a workout made and deleted is counted by its changes');
});

// A start that lost a race with another device's whose workout was deleted before the refusal (spec §4): nothing to keep.
test('a start that lost the race after its workout was deleted saves nothing and says nothing, and the room hears nothing of its notice', async (t) => {
  const minute = 60_000;
  const phone = await Harness.open({ registry, product: new GymProduct(), scope: Session.scope });
  t.after(() => phone.close());
  phone.server.product.seeds = Object.fromEntries(SeedExercises.all.map((seed) => [String(seed.id.record), seed.fields()]));
  const browser = await phone.device();
  const recovered = [], failures = [];
  const api = createGymApi(browser.engine, { recovered: (outcome, reason) => recovered.push([outcome, reason]), failure: (operation) => failures.push(operation) });
  await phone.sync();
  const lost = new Id('lostS001', Session);
  assert.equal((await phone.runner.run(StartSession({ id: new Id('phoneOpen', Session), startedAt: new Instant(DEFAULT_NOW - 30 * minute) }))).kind, 'committed');
  assert.equal((await browser.runner.run(StartSession({ id: lost, startedAt: new Instant(DEFAULT_NOW - 20 * minute) }))).kind, 'committed');
  assert.equal((await browser.runner.run(AppendSet(benchSet('lostS001s0', lost, DEFAULT_NOW - 15 * minute)))).kind, 'committed');
  assert.equal((await browser.runner.run(new Remove(lost, GymRefusals))).kind, 'committed');
  await phone.sync();
  const [notice] = browser.engine.observe(Session.scope).getSnapshot().notices;
  assert.equal(notice.code, 'session-open');
  assert.deepEqual({ answers: api.recoveryAnswers(notice), sets: await api.saveRefusedStart(notice.id) }, { answers: true, sets: 0 });
  assert.deepEqual({ copies: api.browserCopies(), saved: browser.engine.readDeviceRows('gym')[SignedOutWorkout.key] ?? null, recovered, failures,
    notices: browser.engine.observe(Session.scope).getSnapshot().notices.filter((each) => !each.dismissed).length },
  { copies: [], saved: null, recovered: [], failures: [], notices: 0 });
});

// What the account takes from In this browser's copies once it holds their workouts, and what loses nothing if it goes.
test('a copy that holds no set is not offered and is let go, and a copy\'s proposal is issued again once the account holds its workout', async (t) => {
  const minute = 60_000;
  const phone = await Harness.open({ registry, product: new GymProduct(), scope: Session.scope });
  t.after(() => phone.close());
  phone.server.product.seeds = Object.fromEntries(SeedExercises.all.map((seed) => [String(seed.id.record), seed.fields()]));
  const browser = await phone.device();
  const api = createGymApi(browser.engine);
  const held = new Id('heldP001', Session);
  await createGymApi(phone.engine).createRoutine(routine);
  assert.equal((await phone.runner.run(StartSession({ id: held, routineId: new Id(routine.id, Routine), startedAt: new Instant(DEFAULT_NOW - 30 * minute) }))).kind, 'committed');
  await phone.sync();
  const empty = new SessionValue(new Id('emptyE01', Session), new Instant(DEFAULT_NOW - 20 * minute), null, null);
  const kept = new SessionValue(new Id('keptK001', Session), new Instant(DEFAULT_NOW - 300 * minute), new Instant(DEFAULT_NOW - 240 * minute), 'finish');
  const proposal = WorkoutProposal.decode(Fields.values(WorkoutProposal.type, 'wproposal1', { sessionId: 'heldP001', summary: 'Add bench',
    changes: [{ kind: 'added', exerciseId: 'bench-press', after: { sets: [{ reps: 5, weightKg: 60 }] } }] }));
  const heldSession = browser.runner.read(Session.scope, (read) => read.repository(Session).find(held, 'drawn'));
  assert.equal((await browser.runner.run({ scope: Session.scope, refusals: GymRefusals, load: (read) => SignedOutWorkout.read(read),
    decide: (saved) => {
      const plan = new Plan();
      plan.device(SignedOutWorkout.key, SignedOutWorkout.saved(saved, [new SignedOutWorkout(empty, []), new SignedOutWorkout(heldSession, [], [proposal]),
        new SignedOutWorkout(kept, [benchSet('keptK001s0', kept.id, DEFAULT_NOW - 280 * minute)])]));
      return Decision.write(plan, null);
    } })).kind, 'committed');
  assert.deepEqual(api.browserCopies().map((copy) => copy.id), ['keptK001'], 'a copy that holds no set is not offered');
  await api.settleBrowserCopies();
  await phone.sync();
  assert.deepEqual({
    saved: Object.keys(browser.engine.readDeviceRows('gym')[SignedOutWorkout.key] ?? {}).sort(),
    proposals: phone.drawn(WorkoutProposal).map((each) => [String(each.id.record), String(each.sessionId.record), each.summary]),
  }, { saved: ['keptK001'], proposals: [['wproposal1', 'heldP001', 'Add bench']] });
});

test('a workout deleted signed out after a cancelled sign-in saved it is let go at the next sign-in, so it never comes back', async (t) => {
  const { browser, run, events, told, saved } = await signedOutBrowser(t);
  const deleted = new Id('session1', Session), kept = new Id('session2', Session);
  await run(StartSession({ id: deleted, startedAt: new Instant(DEFAULT_NOW - 60_000) }));
  await run(AppendSet(benchSet('set00001', deleted, DEFAULT_NOW - 50_000)));
  await run(FinishSession({ id: deleted, finishedAt: new Instant(DEFAULT_NOW - 40_000) }));
  await run(StartSession({ id: kept, startedAt: new Instant(DEFAULT_NOW - 30_000) }));
  await run(AppendSet(benchSet('set00002', kept, DEFAULT_NOW - 20_000)));
  const api = createGymApi(browser.engine, told);
  await api.saveSignedOutWorkouts();
  await run(new Remove(deleted, GymRefusals));
  await api.saveSignedOutWorkouts();
  assert.deepEqual({ saved: saved(), events }, { saved: [['session2', true, ['set00002']]],
    events: [{ operation: 'workout-adopt', outcome: 'saved-local' }, { operation: 'workout-adopt', outcome: 'saved-local' }] });
});
