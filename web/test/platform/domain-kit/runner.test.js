// @ts-check
// The runner over the real browser engine (fake IndexedDB, the probe registry): what the vectors cannot
// pin, because they run over a commit double.

import assert from 'node:assert/strict';
import test from 'node:test';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { ZERO_DIGEST } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { Registry } from '../../../src/platform/domain-kit/core/registry.js';
import { Cursor } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { ProbeProduct } from '../../../../packages/api-contract/sync/reference/probe/product.js';
import { ReplicaChanged } from '../../../src/platform/sync/engine.js';
import { ActDecision, ActPlan, ScopedPlan } from '../../../src/platform/domain-kit/acts.js';
import { Decision } from '../../../src/platform/domain-kit/actions.js';
import { Draft } from '../../../src/platform/domain-kit/drafts.js';
import { Id } from '../../../src/platform/domain-kit/entities.js';
import { Plan, PlanError, Prediction, UndoRecipe, UndoTarget } from '../../../src/platform/domain-kit/plans.js';
import { Placement, Reader, Views } from '../../../src/platform/domain-kit/reading.js';
import { ActionRunner, EngineReplica } from '../../../src/platform/domain-kit/runner.js';
import { Remove } from '../../../src/platform/domain-kit/standardActions.js';
import { FixedZone } from '../../../src/platform/domain-kit/time.js';
import { Valid } from '../../../src/platform/domain-kit/validation.js';
import { Fault, Path, Violation } from '../../../src/platform/domain-kit/values.js';
import { openEngine } from '../sync/face.js';
import { environment } from '../sync/fakes.js';
import { signIn } from '../sync/signIn.js';
import { OTHER, product, productScope, row, serverState, st, treeScope } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { Harness } from './harness.js';
import { PROBE_SCOPE, PROBE_TREE, Probe, ProbeRefusals, probeCommand, probeValue } from './probe.js';
import { Contract, momentOf, probeRegistry, viewRecords } from './vectors.js';

/** @typedef {import('./probe.js').ProbeRefusal} ProbeRefusal */

/** @param {Record<string, unknown>} [options] */
async function open(options = {}) {
  const env = environment();
  const engine = await openEngine({ ...env.options, ...options });
  const runner = new ActionRunner(new EngineReplica(engine), probeRegistry, new FixedZone(0));
  return { env, engine, runner };
}

// Whether anything holds `scope` observed in the tab: whoever observes a held scope shares its snapshot, and the last release
// drops it.
/** @param {any} engine @param {string} scope */
function isObserved(engine, scope) {
  const [first, second] = [1, 2].map(() => {
    const hold = engine.observe(scope);
    const snapshot = hold.getSnapshot();
    hold.release();
    return snapshot;
  });
  return first === second;
}

/**
 * @template T
 * @param {string} scope
 * @param {(read: import('../../../src/platform/domain-kit/reading.js').Reader) => T} body
 * @param {(loaded: T) => import('../../../src/platform/domain-kit/actions.js').Decision<T, ProbeRefusal>} decide
 * @returns {import('../../../src/platform/domain-kit/actions.js').Decider<T, T, ProbeRefusal>}
 */
const action = (scope, body, decide) => ({ scope, refusals: ProbeRefusals, load: body, decide });

test('view reference indexes preserve stored holds, drawn changes, visibility and independent result arrays', () => {
  const rows = viewRecords([
    { t: 'run', id: 'run00001', born: '1:0:srv', life: ['alive', '1:0:srv'], f: { label: ['group', '1:0:srv'] } },
    { t: 'lap', id: 'lap00002', born: '1:0:srv', life: ['alive', '1:0:srv'], f: { runId: ['run00001', '1:0:srv'] } },
    { t: 'lap', id: 'lap00001', born: '1:0:srv', life: ['alive', '1:0:srv'], f: { runId: ['run00001', '1:0:srv'] } },
    { t: 'lap', id: 'lap_dead', born: '1:0:srv', life: ['dead', '1:0:srv'], f: { runId: ['run00001', '1:0:srv'] } },
    { t: 'unknown', id: 'unknown1', born: '1:0:srv', life: ['alive', '1:0:srv'] },
  ]);
  const drawn = rows.map((row) => row.id === 'lap00001' ? { ...row, life: /** @type {['dead', string]} */ (['dead', '2:0:srv']) }
    : row.id === 'lap00002' ? { ...row, f: { runId: /** @type {[string, string]} */ (['run00002', '2:0:srv']) } } : row);
  const views = Views.ofRecords(probeRegistry, { drawn, stored: rows });
  const reader = new Reader(views, PROBE_SCOPE, momentOf({}));
  const laps = reader.repository(Probe.lap);
  const first = new Id('run00001', Probe.run);
  const second = new Id('run00002', Probe.run);
  const ids = (/** @type {{ id: Id<any> }[]} */ values) => values.map((value) => value.id.record);
  assert.deepEqual(ids(laps.children(first, 'runId', 'stored')), ['lap00001', 'lap00002']);
  assert.deepEqual(ids(laps.children(first, 'runId', 'drawn')), []);
  assert.deepEqual(ids(laps.children(second, 'runId', 'drawn')), ['lap00002']);
  assert.deepEqual(ids(laps.children(second, 'runId', 'stored')), []);
  assert.deepEqual(ids(laps.children(new Id('absent00', Probe.run), 'runId', 'stored')), []);
  assert.deepEqual(views.visible('stored', 'unknown'), []);
  assert.deepEqual(views.visible('stored', 'tag'), []);
  assert.deepEqual(ids(reader.repository(Probe.run).children(new Id('group', Probe.run), 'label', 'stored')), ['run00001']);
  const visible = views.visible('stored', 'lap');
  visible.reverse(); visible.pop();
  const referencing = views.referencing('stored', 'lap', 'runId', first.record);
  referencing.splice(0);
  const children = laps.children(first, 'runId', 'stored');
  children.pop();
  assert.deepEqual(views.visible('stored', 'lap').map((row) => row.id), ['lap00002', 'lap00001']);
  assert.deepEqual(views.referencing('stored', 'lap', 'runId', first.record).map((row) => row.id), ['lap00002', 'lap00001']);
  assert.deepEqual(ids(laps.children(first, 'runId', 'stored')), ['lap00001', 'lap00002']);
});

test('a view built again from another view\'s own values keeps its spent ids, as a product that narrows a view builds one', () => {
  const views = Views.ofRecords(probeRegistry, { drawn: [], stored: [], spent: [{ t: 'tag', id: 'oak', born: '1000:0:r_aaaaaaaaaaaa' }] });
  const again = new Views(probeRegistry, /** @type {any} */ ({ ...views, drawn: new Map() }));
  assert.deepEqual([again.spentBorn('tag', 'oak'), again.spentBorn('tag', 'elm')], ['1000:0:r_aaaaaaaaaaaa', null]);
});

test('view reference indexes compare tuple references by JCS and exclude absent fields', () => {
  const schema = /** @type {any} */ (Contract.json('sync/probe.registry.json'));
  schema.types.find((/** @type {{ type: string }} */ type) => type.type === 'tag').fields.linkId = { kind: 'const', writer: 'client', ref: 'link' };
  const registry = new Registry(schema);
  const rows = viewRecords([
    { t: 'tag', id: 'tag-a', born: '1:0:srv', life: ['alive', '1:0:srv'], f: { linkId: [['left', 'right'], '1:0:srv'] } },
    { t: 'tag', id: 'tag-b', born: '1:0:srv', life: ['alive', '1:0:srv'], f: { linkId: [['right', 'left'], '1:0:srv'] } },
    { t: 'tag', id: 'tag-c', born: '1:0:srv', life: ['alive', '1:0:srv'], f: { label: ['Unlinked', '1:0:srv'] } },
  ]);
  const views = Views.ofRecords(registry, { drawn: rows, stored: rows });
  const tags = new Reader(views, PROBE_TREE, momentOf({})).repository(Probe.tag);
  assert.deepEqual(tags.children(new Id(['left', 'right'], Probe.link), 'linkId', 'stored').map((tag) => tag.id.record), ['tag-a']);
  assert.deepEqual(tags.children(new Id(['right', 'left'], Probe.link), 'linkId', 'stored').map((tag) => tag.id.record), ['tag-b']);
  assert.deepEqual(tags.children(new Id('["left","right"]', Probe.link), 'linkId', 'stored'), []);
  assert.deepEqual(tags.children(new Id(['left', 'missing'], Probe.link), 'linkId', 'stored'), []);
});

test('a new card saves through the engine, its removal is held with its releaseAt, and Undo brings it back', async () => {
  const { env, engine, runner } = await open();
  const cards = () => runner.read(PROBE_SCOPE, (read) => ({ drawn: read.repository(Probe.card).all('drawn'), stored: read.repository(Probe.card).all('stored') }));
  const id = runner.mint(Probe.card);
  const draft = Draft.new(probeValue(Probe.card, id.record), Placement.bottom).edit((card) => probeValue(Probe.card, id.record, { ...card.fields(), title: '  Plan  ' }));

  const saved = await runner.save(draft, ProbeRefusals);
  assert.equal(saved.result.kind, 'saved');
  assert.equal(saved.result.kind === 'saved' && saved.result.receipt?.localIds.length, 1);
  assert.equal(saved.result.kind === 'saved' && saved.result.receipt?.releaseAt, null);
  assert.equal(saved.draft.isNew, false);
  assert.deepEqual(saved.draft.base.fields(), { title: 'Plan', body: '', size: null, claim: null, tier: 'draft' });
  assert.deepEqual(cards().drawn.map((card) => card.fields().title), ['Plan']);

  const again = await runner.save(saved.draft, ProbeRefusals);
  assert.deepEqual(again.result, { kind: 'saved', receipt: null });

  const removed = await runner.run(new Remove(id, ProbeRefusals));
  assert.equal(removed.kind, 'committed');
  const receipt = removed.kind === 'committed' ? removed.receipt : assert.fail('not committed');
  assert.equal(receipt.releaseAt, env.timers.time + CONSTANTS.HOLD_MS);
  assert.deepEqual(cards(), { drawn: [], stored: cards().stored });
  assert.equal(cards().stored.length, 1);

  assert.equal(await runner.cancelHeld(receipt.gestureId), true);
  assert.equal(cards().drawn.length, 1);
  assert.equal(engine.observe(PROBE_SCOPE).getSnapshot().drawn.length, 1);
  engine.close();
});

test('a read leaves no hold on the scope it reads: one the app observes keeps its holders, and any other is let go', async () => {
  const { engine, runner } = await open();
  const observed = engine.observe(PROBE_SCOPE);
  for (const scope of [PROBE_SCOPE, PROBE_SCOPE, PROBE_TREE]) runner.read(scope, (read) => read.firstPullComplete());
  assert.equal(isObserved(engine, PROBE_SCOPE), true);
  assert.equal(isObserved(engine, PROBE_TREE), false);
  observed.release();
  assert.equal(isObserved(engine, PROBE_SCOPE), false);
  engine.close();
});

// A follower tab holds no observation of the tree and reads it through the kit: first when the leader's pull
// brings the tree to the device after the follower opened, then after the leader pulls another device's edit.
test('a follower tab reads a scope nothing holds there as the device last stored it, one born after the tab opened included', async () => {
  const env = environment();
  /** @type {any} */ (env).state = new ServerState(serverState(/** @type {any} */ ({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'tag', id: 'oak', born: st(1), life: ['alive', st(1)], f: { label: ['Oak', st(1)] }, seq: 1 })] },
  })));
  const pulls = env.transport.hold('pull');
  const leader = await openEngine(env.options);
  await leader.start();
  await env.pass();
  /** @type {any} */ (env.transport).account = 'A';
  await signIn(leader, 'A');
  const follower = await openEngine(env.tab().options);
  await follower.start();
  await env.pass();
  const runner = new ActionRunner(new EngineReplica(follower), probeRegistry, new FixedZone(0));
  const labels = () => runner.read(PROBE_TREE, (read) => read.repository(Probe.tag).all('drawn').map((tag) => tag.fields().label));
  // The first pull brings the board, and the next its tree.
  const pulled = async () => {
    for (let round = 0; round < 3; round++) {
      env.page.show();
      await env.pass();
    }
  };
  try {
    assert.deepEqual({ leader: leader.leader, follower: Boolean(follower.leader), scopes: Object.keys((await env.device()).activeReplica.confirmed) },
      { leader: true, follower: false, scopes: [] });
    pulls.release();
    await pulled();
    assert.deepEqual(labels(), ['Oak']);
    /** @type {any} */ (env).state = push(/** @type {any} */ ({ state: /** @type {any} */ (env).state, registry: env.options.registry, product,
      account: 'A', serverNow: env.timers.time, request: { replica: 'rp_0000000000000000000000000000000b', account: 'A', ackThrough: 0,
        intents: [{ n: 1, scope: PROBE_TREE, d: [{ t: 'tag', id: 'oak', born: st(1), f: { label: ['Elm', st(2, 0, OTHER)] } }] }] } })).state;
    await pulled();
    assert.deepEqual({ labels: labels(), observed: isObserved(follower, PROBE_TREE) }, { labels: ['Elm'], observed: false });
  } finally { follower.close(); leader.close(); }
});

// A port that publishes a scope without its stored rows breaks the engine's rule (engine §7.8): the read faults and lets
// go of its hold, rather than answering the scope empty.
test('a read of a snapshot that is not loaded faults rather than answering the scope empty', () => {
  let released = 0;
  const engine = { observe: () => ({ getSnapshot: () => ({ drawn: [], stored: [], loaded: false }), release: () => { released += 1; } }) };
  const runner = new ActionRunner(new EngineReplica(engine), probeRegistry, new FixedZone(0));
  assert.throws(() => runner.read(PROBE_TREE, (read) => read.repository(Probe.tag).all('drawn')),
    (error) => error instanceof Fault && error.message === 'the engine published a scope without its stored rows');
  assert.equal(released, 1);
});

// An observation's first hold folds the scope from the published replica, which holds every scope's rows; its last
// release only drops the fold. Subscriptions and pulls follow the replica's scopes, never an observation.
test('reads of a scope nobody holds, on a started and signed-in engine, ask the network nothing and schedule nothing', async () => {
  const env = environment();
  const engine = await openEngine(env.options);
  engine.observe(PROBE_SCOPE);
  await engine.start();
  await env.pass();
  /** @type {any} */ (env.transport).account = 'A';
  await signIn(engine, 'A');
  const runner = new ActionRunner(new EngineReplica(engine), probeRegistry, new FixedZone(0));
  // The scopes the page pulls as it is looked at again.
  const pulling = async () => {
    const said = env.requests.length;
    env.page.show();
    await env.pass();
    return env.requests.slice(said).filter((/** @type {any} */ { endpoint }) => endpoint === 'pull')
      .map((/** @type {any} */ { request }) => request.scopes.map((/** @type {any} */ each) => each.scope));
  };
  const scopes = await pulling();
  const before = { requests: env.requests.length, timers: [...env.timers.tasks.keys()] };
  for (let read = 0; read < 5; read++) runner.read(PROBE_TREE, (reader) => reader.repository(Probe.tag).all('drawn'));
  await env.pass();
  assert.deepEqual({ requests: env.requests.length, timers: [...env.timers.tasks.keys()], observed: isObserved(engine, PROBE_TREE), scopes: await pulling() },
    { ...before, observed: false, scopes });
  engine.close();
});

test('a device write commits with no record and is read back inside the next run, with the first-pull state', async () => {
  const { engine, runner } = await open();
  const written = await runner.run(action(PROBE_SCOPE, () => null, () => {
    const plan = new Plan();
    plan.device('rack', { n: 1 });
    return Decision.write(plan, null);
  }));
  assert.equal(written.kind, 'committed');
  assert.deepEqual(written.kind === 'committed' && written.receipt.localIds, []);

  const read = await runner.run(action(PROBE_SCOPE, (reader) => ({ rack: reader.device('rack'), pulled: reader.firstPullComplete(), today: reader.moment.today.text }),
    (loaded) => Decision.unchanged(loaded)));
  assert.deepEqual(read, { kind: 'unchanged', result: { rack: { n: 1 }, pulled: engine.observe(PROBE_SCOPE).getSnapshot().firstPullComplete, today: runner.moment().today.text } });
  assert.deepEqual(runner.read(PROBE_SCOPE, (reader) => reader.device('rack')), { n: 1 });
  engine.close();
});

test('a commit reads the current tab transaction, including confirmed values beneath predictions and scoped device metadata', async () => {
  const { env, engine, runner } = await open();
  const run = { t: 'run', id: 'run00001', life: ['alive', st(1)], born: st(1), f: { startedAt: [1, st(1)], label: ['Confirmed', st(1)] }, seq: 5 };
  Object.assign(env.transport, { account: 'A', state: new ServerState(serverState(/** @type {any} */ ({
    scopes: { 'acct:A/probe': productScope('A') }, rows: { 'acct:A/probe': [row(run)] } }))) });
  const peer = await openEngine(env.tab().options);
  const peerRunner = new ActionRunner(new EngineReplica(peer), probeRegistry, new FixedZone(0));
  const id = new Id('run00001', Probe.run);
  const command = probeCommand('probe.start', { id: id.record, label: 'Pending', startedAt: 1000, join: false });
  /** @param {import('../../../src/platform/domain-kit/reading.js').Reader} read */
  const metadata = (read) => ({ confirmed: read.confirmed(Probe.run, id),
    drawn: read.repository(Probe.run).find(id, 'drawn')?.fields() ?? null, devices: read.devices('picture:'),
    commands: read.commands(), checkpoint: read.checkpoint(), actor: read.actor,
    isAnonymous: read.isAnonymous, complete: read.firstPullComplete() });
  // The peer pulls the account's run. The first tab, which no tab tells anything, reads the store once more before it does.
  const pulls = env.transport.hold('pull');
  await peer.start();
  await env.pass();
  await signIn(peer, 'A');
  await env.pass();
  await engine.refresh();
  const before = runner.read(PROBE_SCOPE, metadata);
  pulls.release();
  await env.pass();

  // Its command is answered, and the pull that would bring what it wrote is still on its way.
  env.transport.on('pull', () => null);
  env.transport.on('push', async (/** @type {any} */ serve) => {
    const answer = await serve();
    return { ...answer, response: { status: 200, body: { ...answer.response.body, results: [{ n: 1, s: 'ok', seq: 6 }] } } };
  });
  const queued = await peerRunner.run(action(PROBE_SCOPE, () => null, () => {
    const plan = Plan.running(command, [Prediction.update(id, { label: 'Pending' })]);
    plan.device('picture:abcdefgh', { kept: true });
    plan.device('rack', { excluded: true });
    return Decision.write(plan, null);
  }));
  const receipt = queued.kind === 'committed' ? queued.receipt : assert.fail('not committed');
  await env.pass();
  assert.deepEqual(runner.read(PROBE_SCOPE, metadata), before, 'the first tab has received no peer refresh');
  const loaded = await runner.run(action(PROBE_SCOPE, metadata, (value) => Decision.unchanged(value)));
  assert.deepEqual(loaded, { kind: 'unchanged', result: {
    confirmed: { ...run, rc: 5000, ru: 5000 },
    drawn: { startedAt: 1, label: 'Pending' },
    devices: { 'picture:abcdefgh': { kept: true } },
    commands: [{ gestureId: receipt.gestureId, command: { name: command.name, args: command.args }, canSupersede: false, isAdmitted: true }],
    checkpoint: { epoch: 'ep-1', cleanSeq: 5 }, actor: 'r_aaaaaaaaaaaa', isAnonymous: false, complete: true,
  } });
  await engine.refresh();
  assert.deepEqual(runner.read(PROBE_SCOPE, metadata), loaded.kind === 'unchanged' && loaded.result);
  engine.close(); peer.close();
});

test('a checkpoint covers only a complete same-epoch live pull with no staging or failed digest', async () => {
  /** @param {import('../../../src/platform/domain-kit/reading.js').Reader} read */
  const metadata = (read) => ({ checkpoint: read.checkpoint(), complete: read.firstPullComplete() });
  const signedOut = await open();
  assert.deepEqual(signedOut.runner.read(PROBE_SCOPE, metadata), { checkpoint: { epoch: null, cleanSeq: null }, complete: true });
  signedOut.engine.close();

  const live = Cursor.encode({ e: 'ep-current', m: 'live', s: 5 });
  const cases = [
    { name: 'never pulled', booted: false },
    { name: 'boot', cursor: Cursor.encode({ e: 'ep-current', m: 'boot', s: 0, a: 5 }), booted: false },
    { name: 'complete', cursor: live, cleanSeq: 5 },
    { name: 'partial transaction', cursor: Cursor.encode({ e: 'ep-current', m: 'live', s: 5, k: ['run', 'run00001'] }) },
    { name: 'wrong epoch', cursor: Cursor.encode({ e: 'ep-old', m: 'live', s: 5 }) },
    { name: 'behind', cursor: live, behind: true },
    { name: 'staging', cursor: live, staging: true },
    { name: 'digest reset', cursor: live, mismatchReset: true },
    { name: 'digest stop', cursor: live, digestStop: '1' },
    { name: 'no cursor', cursor: null },
  ];
  for (const { name, staging = false, cleanSeq = null, booted = true, ...record } of cases) {
    const env = environment();
    const device = env.fresh({ state: 'bound', account: 'A', serverEpoch: 'ep-current' });
    const replica = device.activeReplica;
    if (record.cursor !== undefined) replica.cursors[PROBE_SCOPE] = { digest: ZERO_DIGEST, booted, ...record };
    if (staging) replica.staging[PROBE_SCOPE] = { digest: ZERO_DIGEST, rows: {} };
    await env.seed(device);
    const engine = await openEngine(env.options);
    const runner = new ActionRunner(new EngineReplica(engine), probeRegistry, new FixedZone(0));

    const expected = { checkpoint: { epoch: 'ep-current', cleanSeq }, complete: booted };
    assert.deepEqual(runner.read(PROBE_SCOPE, metadata), expected, name);
    assert.deepEqual(await runner.run(action(PROBE_SCOPE, metadata, (value) => Decision.unchanged(value))),
      { kind: 'unchanged', result: expected }, name);
    engine.close();
  }
});

test('a checkpoint taken in one epoch covers nothing in the next, which a push\'s answer names before a pull brings its rows', async () => {
  const { env, engine, runner } = await open();
  /** @param {import('../../../src/platform/domain-kit/reading.js').Reader} read */
  const metadata = (read) => ({ checkpoint: read.checkpoint(), complete: read.firstPullComplete() });
  env.transport.account = 'A';
  await engine.start();
  await env.pass();
  await signIn(engine, 'A');
  await env.pass();
  assert.deepEqual(runner.read(PROBE_SCOPE, metadata), { checkpoint: { epoch: 'ep-1', cleanSeq: 0 }, complete: true });

  env.state = ServerState.empty({ epoch: 'ep-next', accounts: { A: { name: 'A' } } });
  env.transport.on('pull', () => null);
  await engine.commit(PROBE_SCOPE, [{ op: 'create', t: 'card', id: 'card0001', f: { title: 'Small task' } }]);
  await env.pass();
  assert.deepEqual(runner.read(PROBE_SCOPE, metadata), { checkpoint: { epoch: 'ep-next', cleanSeq: null }, complete: true });
  engine.close();
});

test('anonymous command replacement and its device snapshot survive an aborted commit unchanged, then supersede together', async () => {
  const { env, engine, runner } = await open();
  /** @param {string} label */
  const save = (label) => action(PROBE_SCOPE, (read) => read.commands(), (commands) => {
    const plan = Plan.running(probeCommand('probe.start', { id: 'run00001', label, startedAt: 1000, join: false }));
    plan.supersede(commands.filter((queued) => queued.canSupersede).map((queued) => queued.gestureId));
    plan.device('rack', { label });
    return Decision.write(plan, commands);
  });
  const first = await runner.run(save('First'));
  const firstReceipt = first.kind === 'committed' ? first.receipt : assert.fail('not committed');
  const before = (await env.device()).toJSON();
  env.storage.on('commit', (/** @type {any} */ transaction) => {
    env.storage.on('commit', null);
    transaction.abort();
  });
  await assert.rejects(runner.run(save('Latest')));
  assert.deepEqual((await env.device()).toJSON(), before);
  const reopened = await openEngine(env.tab().options);
  reopened.close();
  assert.deepEqual((await env.device()).toJSON(), before);
  const second = await runner.run(save('Latest'));
  const secondReceipt = second.kind === 'committed' ? second.receipt : assert.fail('not committed');
  assert.deepEqual(secondReceipt.superseded, [firstReceipt.gestureId]);
  assert.deepEqual(second.kind === 'committed' && second.result, [{ gestureId: firstReceipt.gestureId,
    command: { name: 'probe.start', args: { id: 'run00001', label: 'First', startedAt: 1000, join: false } }, canSupersede: true, isAdmitted: false }]);
  assert.deepEqual((await env.device()).activeReplica.entries(PROBE_SCOPE).map((/** @type {any} */ entry) => entry.intent.cmd),
    [{ name: 'probe.start', args: { id: 'run00001', label: 'Latest', startedAt: 1000, join: false } }]);
  assert.deepEqual(runner.read(PROBE_SCOPE, (read) => read.device('rack')), { label: 'Latest' });
  const removed = await runner.run(action(PROBE_SCOPE, () => null, () => {
    const plan = new Plan();
    plan.supersede([secondReceipt.gestureId]);
    return Decision.write(plan, null);
  }));
  assert.equal(removed.kind, 'committed');
  assert.deepEqual(removed.kind === 'committed' && { localIds: removed.receipt.localIds, superseded: removed.receipt.superseded },
    { localIds: [], superseded: [secondReceipt.gestureId] });
  engine.close();
});

test('a copy signed out answers the writes of a record that wait to be sent, oldest first, and a copy an account holds answers none', async () => {
  const { env, engine, runner } = await open();
  const card = runner.mint(Probe.card);
  const other = new Id('othercard0000001', Probe.card);
  /** @param {Id<any>} id @param {string} title */
  const written = (id, title) => runner.run(action(PROBE_SCOPE, (read) => read.repository(Probe.card).find(id, 'drawn'), (held) => {
    const plan = new Plan();
    const valid = new Valid(probeValue(Probe.card, id.record, { title }), momentOf({}));
    if (held === null) plan.insert(valid, null);
    else plan.update(valid, { fields: ['title'] });
    return Decision.write(plan, held);
  }));
  /** @param {any} outcome */
  const gesture = (outcome) => outcome.kind === 'committed' ? outcome.receipt.gestureId : assert.fail('not committed');
  const waiting = () => runner.read(PROBE_SCOPE, (read) => read.unsentWrites(card));

  const made = gesture(await written(card, 'Small task'));
  await written(other, 'Another task');
  const renamed = gesture(await written(card, 'Big task'));
  const signedOut = waiting();
  Object.assign(env.transport, { account: 'A' });
  await signIn(engine, 'A');

  assert.deepEqual({ signedOut, bound: waiting() }, { signedOut: [made, renamed], bound: [] });
  engine.close();
});

test('opaque ids are minted at the engine boundary and retained with the same device commit', async () => {
  const { engine, runner } = await open();
  const saved = await runner.run({ scope: PROBE_SCOPE, refusals: ProbeRefusals, load: () => null,
    decide: (_loaded, ids) => {
      const opaque = [ids.opaqueID(), ids.opaqueID()];
      const plan = new Plan();
      plan.device('rack', opaque);
      return Decision.write(plan, opaque);
    } });
  assert.equal(saved.kind, 'committed');
  if (saved.kind !== 'committed') return;
  assert.deepEqual(runner.read(PROBE_SCOPE, (read) => read.device('rack')), saved.result);
  assert.equal(new Set([...saved.result, saved.receipt.gestureId]).size, 3);
  for (const opaque of saved.result) assert.match(opaque, /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/);
  engine.close();
});

for (const phase of ['load', 'decide', 'refusal']) for (const operation of ['run', 'save']) for (const shared of [true, false]) {
  test(`a nested ${operation} in ${phase} on ${shared ? 'the same' : 'another'} runner cannot queue a write after the outer fault`, async () => {
    const { env, engine, runner } = await open();
    const inner = shared ? runner : new ActionRunner(new EngineReplica(engine), probeRegistry, new FixedZone(0));
    const draft = Draft.new(probeValue(Probe.card, runner.mint(Probe.card).record, { title: 'Nested' }), Placement.bottom);
    const write = action(PROBE_SCOPE, () => null, () => {
      const plan = new Plan();
      plan.device('rack', { unexpected: 'persisted' });
      return Decision.write(plan, null);
    });
    const before = (await env.device()).toJSON();
    /** @type {Promise<unknown> | undefined} */
    let nested;
    const enter = () => {
      nested = operation === 'run' ? inner.run(write) : inner.save(draft, ProbeRefusals);
      void nested.catch(() => {});
      return nested;
    };
    const outer = action(PROBE_SCOPE, phase === 'load' ? enter : () => null,
      /** @type {any} */ (phase === 'decide' ? enter : () => {
        if (phase !== 'refusal') return Decision.unchanged(null);
        const plan = new Plan();
        plan.remove(draft.current.id);
        return Decision.write(plan, null);
      }));
    if (phase === 'refusal') outer.refusals = { ...ProbeRefusals, ofRefused: () => {
      enter();
      throw new Fault('the outer refusal failed');
    } };
    const [outerResult] = await Promise.allSettled([runner.run(outer)]);
    assert.ok(nested);
    const [innerResult] = await Promise.allSettled([nested]);
    const after = (await env.device()).toJSON();
    engine.close();
    const reopened = await openEngine(env.options);
    reopened.close();
    const restored = (await env.device()).toJSON();
    assert.deepEqual(after, before);
    assert.deepEqual(restored, before);
    assert.equal(outerResult?.status, 'rejected');
    assert.ok(outerResult?.status === 'rejected' && outerResult.reason instanceof Fault);
    assert.equal(innerResult?.status, 'rejected');
    assert.ok(innerResult?.status === 'rejected' && innerResult.reason instanceof Fault);
    assert.equal(innerResult?.status === 'rejected' && innerResult.reason.message, 'a run cannot enter inside a run');
  });
}

test('independent queued runs commit and a decider that awaits writes nothing', async () => {
  const { engine, runner } = await open();
  const outcomes = await Promise.all([1, 2].map((n) => runner.run(action(PROBE_SCOPE, () => null, () => {
    const plan = new Plan();
    plan.device('rack', n);
    return Decision.write(plan, null);
  }))));
  assert.deepEqual(outcomes.map((outcome) => outcome.kind), ['committed', 'committed']);
  assert.equal(runner.read(PROBE_SCOPE, (reader) => reader.device('rack')), 2);
  const awaiting = action(PROBE_SCOPE, async () => null, () => Decision.unchanged(null));
  await assert.rejects(runner.run(/** @type {any} */ (awaiting)), Fault);
  assert.deepEqual(engine.observe(PROBE_SCOPE).getSnapshot().drawn, []);
  engine.close();
});

test('mapping an engine refusal cannot queue an inner write after the outer fault', async () => {
  const { env, engine, runner } = await open({ limits: { PUSH_MAX_BYTES: 64 } });
  const draft = Draft.new(probeValue(Probe.card, runner.mint(Probe.card).record, { title: 'Plan' }), Placement.bottom);
  /** @type {Promise<unknown> | undefined} */
  let nested;
  const refusals = { ...ProbeRefusals, ofRefused: () => {
    nested = runner.run(action(PROBE_SCOPE, () => null, () => {
      const plan = new Plan();
      plan.device('rack', { unexpected: 'persisted' });
      return Decision.write(plan, null);
    }));
    void nested.catch(() => {});
    throw new Fault('the outer refusal failed');
  } };
  await assert.rejects(runner.save(draft, refusals), Fault);
  assert.ok(nested);
  const [inner] = await Promise.allSettled([nested]);
  const [after] = (await env.device()).toJSON().replicas;
  engine.close();
  const reopened = await openEngine(env.options);
  reopened.close();
  const [restored] = (await env.device()).toJSON().replicas;
  for (const replica of [after, restored]) {
    assert.equal(replica.device, undefined);
    assert.equal(replica.outbox, undefined);
    assert.equal(replica.notices?.length, 1);
    assert.equal(replica.notices?.[0].dismissed, true);
  }
  assert.equal(inner?.status, 'rejected');
  assert.ok(inner?.status === 'rejected' && inner.reason instanceof Fault);
});

test('a too-large commit is refused once, with the record as its subject, and its notice is dismissed', async () => {
  const { engine, runner } = await open({ limits: { PUSH_MAX_BYTES: 64 } });
  const id = runner.mint(Probe.card);
  const draft = Draft.new(probeValue(Probe.card, id.record, { title: 'Plan' }), Placement.bottom);
  const { result, draft: after } = await runner.save(draft, ProbeRefusals);
  assert.equal(result.kind, 'refused');
  const refusal = result.kind === 'refused' ? result.refusal : assert.fail('not refused');
  assert.equal(refusal.kind, 'rejected');
  if (refusal.kind !== 'rejected') return;
  assert.deepEqual({ code: refusal.refused.code, subject: refusal.refused.subject, path: refusal.refused.path },
    { code: 'too-large', subject: { t: 'card', id: id.record }, path: 'predicted' });
  assert.equal(after, draft);
  const notices = engine.observe(PROBE_SCOPE).getSnapshot().notices;
  assert.equal(notices.length, 1);
  assert.equal(notices[0].dismissed, true);
  engine.close();
});

test('dynamic drafts persist independently by scope and a scoped held removal undoes only its tree', async () => {
  const { engine, runner } = await open();
  try {
    await engine.commit(PROBE_SCOPE, [
      { op: 'create', t: 'board', id: 'b_00000001', f: {} },
      { op: 'create', t: 'board', id: 'b_00000002', f: {} },
    ]);
    for (const [scope, title] of [['tree/b_00000001', 'First'], ['tree/b_00000002', 'Second']]) {
      assert.ok(scope && title);
      const draft = runner.openOrNew(Probe.meta, new Id('meta', Probe.meta), probeValue(Probe.meta, 'meta'), scope)
        .edit((meta) => probeValue(Probe.meta, meta.id.record, { title }));
      const saved = await runner.save(draft, ProbeRefusals);
      assert.equal(saved.result.kind, 'saved');
      assert.equal(saved.draft.scope, scope);
      const twice = await runner.save(saved.draft.edit((meta) => probeValue(Probe.meta, meta.id.record, { title: `${title} twice` })), ProbeRefusals);
      assert.equal(twice.result.kind, 'saved');
      assert.equal(twice.draft.scope, scope);
      await engine.commit(scope, [{ op: 'put', t: 'link', id: ['left', 'right'], present: true, f: { strength: 2 } }]);
    }
    assert.deepEqual(['tree/b_00000001', 'tree/b_00000002'].map((scope) => runner.open(Probe.meta, new Id('meta', Probe.meta), scope)?.current.fields()),
      [{ title: 'First twice' }, { title: 'Second twice' }]);
    const id = new Id(['left', 'right'], Probe.link);
    const removed = await runner.run(new Remove(id, ProbeRefusals, 'tree/b_00000002'));
    assert.equal(removed.kind, 'committed');
    const receipt = removed.kind === 'committed' ? removed.receipt : assert.fail('not committed');
    assert.ok(receipt.releaseAt !== null);
    const counts = () => ['tree/b_00000001', 'tree/b_00000002'].map((scope) => runner.read(scope, (read) => ({
      drawn: read.repository(Probe.link).all('drawn').length,
      stored: read.repository(Probe.link).all('stored').length,
    })));
    assert.deepEqual(counts(), [{ drawn: 1, stored: 1 }, { drawn: 0, stored: 1 }]);
    assert.equal(await runner.cancelHeld(receipt.gestureId), true);
    assert.deepEqual(counts(), [{ drawn: 1, stored: 1 }, { drawn: 1, stored: 1 }]);
    assert.throws(() => runner.open(Probe.meta, new Id('meta', Probe.meta)), Fault);
    assert.throws(() => runner.mint(Probe.card, 'tree/b_00000001'), Fault);
  } finally { engine.close(); }
});

// Engine §7.1 Ordered local acts: an act planned under one binding commits only while it stands. A sign-in or a sign-out
// in between, the sign-in that binds the anon replica in place included, rejects the run before the act loads.
/** @type {Record<string, { before: (engine: any) => Promise<unknown>, change: (engine: any) => Promise<{ complete: boolean }> }>} */
const bindingChanges = {
  'a sign-in to a new replica': { before: async () => {}, change: (engine) => signIn(engine, 'A') },
  'a sign-in that binds the anon replica in place': {
    before: (engine) => engine.commit(PROBE_SCOPE, [{ op: 'create', t: 'card', id: 'card0009', f: { title: 'made signed out' } }]),
    change: (engine) => signIn(engine, 'A') },
  'a sign-out': { before: (engine) => signIn(engine, 'A'), change: (engine) => engine.finishSignOut({ choice: 'keep' }) },
};
for (const [name, { before, change }] of Object.entries(bindingChanges)) for (const run of ['runAct', 'runComposed']) {
  test(`${run} planned before ${name} throws ReplicaChanged before it loads and writes nothing, and runs under the new binding`, async () => {
    const { env, engine, runner } = await open();
    /** @type {any} */ (env.transport).account = 'A';
    await before(engine);
    const planned = engine.activeBinding();
    assert.equal((await change(engine)).complete, true);
    let loads = 0;
    /** @type {import('../../../src/platform/domain-kit/acts.js').ActAction<import('../../../src/platform/domain-kit/time.js').Moment, null, ProbeRefusal>} */
    const board = { refusals: ProbeRefusals,
      load: (read) => {
        loads++;
        read.inScope(PROBE_SCOPE, () => null);
        return read.moment;
      },
      decide: (moment) => {
        const plan = new Plan();
        plan.create(new Valid(probeValue(Probe.board, 'b_00000002', {}), moment));
        return ActDecision.write(new ActPlan([new ScopedPlan(PROBE_SCOPE, plan)]), null);
      } };
    const commit = (/** @type {string | null} */ binding) => run === 'runAct' ? runner.runAct(board, { binding }) : runner.runComposed([board], { binding });
    const stored = (await env.device()).toJSON();
    await assert.rejects(commit(planned), ReplicaChanged);
    assert.deepEqual({ loads, device: (await env.device()).toJSON(), failures: env.failures }, { loads: 0, device: stored, failures: [] });
    assert.equal((await commit(engine.activeBinding())).kind, 'committed');
    assert.deepEqual(runner.read(PROBE_SCOPE, (read) => read.repository(Probe.board).all('drawn').map((each) => each.id.record)), ['b_00000002']);
    engine.close();
  });
}

// K-3 an act's Undo with the checks its plan names, over the real engine and the reference server: a card's title written
// with its Undo, which a check reads before anything is asked of the engine.
async function titled() {
  const phone = await Harness.open({ registry: probeRegistry, product: new ProbeProduct(), scope: PROBE_SCOPE });
  const card = new Id('card0001', Probe.card);
  /** @param {string} title @param {import('../../../src/platform/domain-kit/plans.js').UndoCheck[]} checks */
  const write = (title, checks) => phone.runner.runAct({ refusals: ProbeRefusals, load: () => null, decide: () => {
    const plan = new Plan();
    const value = probeValue(Probe.card, 'card0001', { title, claim: '' });
    if (title === 'Old') {
      plan.insert(new Valid(value, phone.runner.moment()), null);
    } else {
      plan.update(new Valid(value, phone.runner.moment(), ['title']));
      plan.undoBy(UndoRecipe.fields('probe.restore', [UndoTarget.field(card, 'title')]));
    }
    for (const check of checks) plan.undoCheckedBy(check);
    return ActDecision.write(new ActPlan([new ScopedPlan(PROBE_SCOPE, plan)]), null);
  } });
  const title = () => phone.runner.read(PROBE_SCOPE, (read) => read.repository(Probe.card).find(card, 'drawn')?.fields().title ?? null);
  // A check that refuses while `refusing.now` holds, or fails as a store would where `failing` is set, counting its reads.
  const refusing = { now: false, failing: /** @type {Error | null} */ (null), reads: 0 };
  /** @type {import('../../../src/platform/domain-kit/plans.js').UndoCheck} */
  const check = { scope: PROBE_SCOPE, check: (read) => {
    refusing.reads += 1;
    read.repository(Probe.card).all('drawn');
    if (refusing.failing) throw refusing.failing;
    if (refusing.now) throw new Violation('card.title.taken', new Path('title'), { kind: 'custom', custom: 'taken' });
  } };
  assert.equal((await write('Old', [])).kind, 'committed');
  await phone.sync();
  return { phone, write, title, check, refusing };
}

test('an Undo whose check refuses what stands answers unavailable, refused, and writes nothing; once it stands the Undo runs', async () => {
  const { phone, write, title, check, refusing } = await titled();
  try {
    const wrote = await write('New', [check]);
    assert.equal(wrote.kind, 'committed');
    const act = /** @type {any} */ (wrote).receipt.undo;
    assert.deepEqual({ actId: act.actId, checks: act.checks }, { actId: /** @type {any} */ (wrote).receipt.gestureId, checks: [check] });
    refusing.now = true;
    assert.deepEqual(await phone.runner.undo(act), { kind: 'unavailable', requestId: null, reason: 'refused' });
    await phone.sync();
    assert.equal(title(), 'New');
    refusing.now = false;
    assert.deepEqual({ ...(await phone.runner.undo(act)), requestId: '', inverseActId: '' }, { kind: 'pending', requestId: '', inverseActId: '', localChanged: true });
    assert.deepEqual({ title: title(), reads: refusing.reads }, { title: 'Old', reads: 2 });
  } finally { phone.close(); }
});

test('an error a check throws that is no violation propagates from the Undo, and nothing is asked of the engine', async () => {
  const { phone, write, title, check, refusing } = await titled();
  try {
    const wrote = /** @type {any} */ (await write('New', [check]));
    refusing.failing = new Error('the store could not be read');
    await assert.rejects(phone.runner.undo(wrote.receipt.undo), /the store could not be read/);
    assert.equal(title(), 'New');
  } finally { phone.close(); }
});

test('an act that names no check is undone as the engine undoes it', async () => {
  const { phone, write, title } = await titled();
  try {
    const wrote = /** @type {any} */ (await write('New', []));
    assert.deepEqual(wrote.receipt.undo.checks, []);
    assert.equal((await phone.runner.undo(wrote.receipt.undo)).kind, 'pending');
    await phone.sync();
    assert.equal(title(), 'Old');
  } finally { phone.close(); }
});

test('a Redo answers the Undo of the act it wrote, with the checks of the act it took back', async () => {
  const { phone, write, title, check, refusing } = await titled();
  try {
    const wrote = /** @type {any} */ (await write('New', [check]));
    const undone = /** @type {any} */ (await phone.runner.undo(wrote.receipt.undo));
    await phone.sync();
    const { result, undo } = await phone.runner.redo(undone.requestId, wrote.receipt.undo);
    assert.equal(result.kind, 'pending');
    assert.deepEqual({ actId: undo?.actId, checks: undo?.checks }, { actId: /** @type {any} */ (result).inverseActId, checks: [check] });
    await phone.sync();
    refusing.now = true;
    assert.deepEqual(await phone.runner.undo(/** @type {any} */ (undo)), { kind: 'unavailable', requestId: null, reason: 'refused' });
    assert.equal(title(), 'New');
  } finally { phone.close(); }
});

test('a reversible device row goes with its act\'s Undo and comes back with its Redo, and a product slot writes its own instead', async () => {
  const { phone } = await titled();
  try {
    const card = new Id('card0001', Probe.card);
    /** @param {import('../../../src/platform/domain-kit/plans.js').Plan} plan */
    const titledNew = (plan) => {
      plan.update(new Valid(probeValue(Probe.card, 'card0001', { title: 'New', claim: '' }), phone.runner.moment(), ['title']));
      plan.undoBy(UndoRecipe.fields('probe.restore', [UndoTarget.field(card, 'title')]));
      return plan;
    };
    const rack = () => phone.runner.read(PROBE_SCOPE, (read) => read.device('rack'));
    /** @param {import('../../../src/platform/domain-kit/plans.js').Plan} plan */
    const act = (plan) => phone.runner.runAct({ refusals: ProbeRefusals, load: () => null,
      decide: () => ActDecision.write(new ActPlan([new ScopedPlan(PROBE_SCOPE, plan)]), null) });
    const racked = titledNew(new Plan());
    racked.device('rack', { shelf: 1 }, { reversible: true });
    const wrote = /** @type {any} */ (await act(racked));
    const undone = /** @type {any} */ (await phone.runner.undo(wrote.receipt.undo));
    const afterUndo = rack();
    await phone.sync();
    const redone = await phone.runner.redo(undone.requestId, wrote.receipt.undo);
    const afterRedo = rack();
    await phone.sync();
    const again = /** @type {any} */ (await phone.runner.undo(/** @type {any} */ (redone.undo)));
    await phone.sync();
    const slot = new Plan();
    slot.undoBy(UndoRecipe.fields('probe.restore', [UndoTarget.field(card, 'title')]));
    slot.device('rack', { shelf: 2 });
    await phone.runner.redo(again.requestId, /** @type {any} */ (redone.undo), [{ index: 0, scope: PROBE_SCOPE, plan: slot }]);
    assert.deepEqual({ afterUndo, afterRedo, slotted: rack() }, { afterUndo: null, afterRedo: { shelf: 1 }, slotted: { shelf: 2 } });

    const unopted = new Plan();
    unopted.update(new Valid(probeValue(Probe.card, 'card0001', { title: 'Newer', claim: '' }), phone.runner.moment(), ['title']));
    unopted.device('rack', { shelf: 3 }, { reversible: true });
    await assert.rejects(act(unopted), (error) => error instanceof PlanError && error.rule === 12);
  } finally { phone.close(); }
});

test('a plan that checks an Undo it does not opt into is a plan fault', async () => {
  const { phone, check } = await titled();
  try {
    const plan = new Plan();
    plan.update(new Valid(probeValue(Probe.card, 'card0001', { title: 'New' }), phone.runner.moment(), ['title']));
    plan.undoCheckedBy(check);
    await assert.rejects(phone.runner.runAct({ refusals: ProbeRefusals, load: () => null,
      decide: () => ActDecision.write(new ActPlan([new ScopedPlan(PROBE_SCOPE, plan)]), null) }), /plan rule 11/);
  } finally { phone.close(); }
});
