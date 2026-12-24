import assert from 'node:assert/strict';
import test from 'node:test';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { Cursor } from '../../../../packages/api-contract/sync/reference/core/wire.js';
import { scopeDigest } from '../../../../packages/api-contract/sync/reference/core/digest.js';
import { compareRecords, recordKey } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { effectsOf } from '../../../../packages/api-contract/sync/reference/client/projections.js';
import { drawn, stored } from '../../../../packages/api-contract/sync/reference/client/views.js';
import { undoOffers } from '../../../../packages/api-contract/sync/reference/client/hold.js';
import { noticesOfProduct } from '../../../../packages/api-contract/sync/reference/client/refusal.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { openEngine } from './face.js';
import { environment } from './fakes.js';
import { signIn } from './signIn.js';
import { WholeObservation } from './oracle-adapters/wholeObservation.js';
import { overlayScope, product, productScope, registry, row, Rng, serverState, st, treeScope } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';

const tree = 'tree/b_00000001', overlay = 'self/overlay/b_00000001';
const names = ['oak', 'ash', 'elm', 'yew', 'fir', 'a-b', 'a', 'ab', 'z9'];

const QUEUED = ['held', 'ready', 'sent', 'acked'];
const reaches = (entry, scope) => effectsOf(entry, { active: true }).some((effect) => effect.scope === scope);

function pendingKeys(replica, scope) {
  return new Set(replica.entries().filter((entry) => QUEUED.includes(entry.state))
    .flatMap((entry) => effectsOf(entry, { active: true }).filter((effect) => effect.scope === scope).flatMap(({ d }) => d))
    .map((delta) => recordKey(delta.t, delta.id)));
}

function outboxOf(replica, scope) {
  const entries = replica.entries().filter((entry) => entry.scope === scope || reaches(entry, scope));
  return Object.fromEntries(QUEUED.map((state) => [state, entries.filter((entry) => entry.state === state).length]));
}

function reference(replica, scope, view) {
  return [...view(replica, registry, scope).values()].sort(compareRecords).map((record) => {
    const envelope = replica.confirmedRow(scope, record.t, record.id);
    return { ...record, ...Object.fromEntries(['seq', 'rc', 'ru'].filter((name) => envelope?.[name] !== undefined).map((name) => [name, envelope[name]])) };
  });
}

// Of the first twenty seeds, 2, 4, 11 and 12 alone tell entries folded out of the order they were recorded in.
for (const seed of [1, 2, 4, 9, 11, 12]) test(`scope observations equal the reference views and the whole-diff observation after every commit, scoped prediction, hold, undo, push, peer pull and reopen: seed ${seed}`, async () => {
  const env = environment(), peer = environment({ transport: env.transport }), rng = new Rng(seed);
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001'), 'acct:A/overlay/b_00000001': overlayScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })] },
  }));
  env.transport.account = 'A';
  const open = async (options) => {
    const engine = await openEngine(options);
    for (const scope of [tree, overlay]) engine.observe(scope);
    await engine.start();
    return engine;
  };
  // A browser in the foreground pushes what it holds and pulls what the server has.
  const sync = async (browser) => { browser.page.show(); await browser.pass(); };
  let engine = await open(env.options);
  const writer = await open(peer.options);
  const wholes = new Map([tree, overlay].map((scope) => [scope, new WholeObservation(scope, registry, { firstPullComplete: () => true })]));
  const check = async (step) => {
    const replica = (await env.device()).activeReplica;
    for (const scope of [tree, overlay]) {
      const snapshot = engine.observe(scope).getSnapshot();
      const whole = wholes.get(scope);
      whole.refresh(replica);
      for (const name of ['drawn', 'stored', 'pending', 'outbox', 'loaded', 'notices', 'undoOffers'])
        assert.deepEqual(snapshot[name], whole.snapshot[name], `step ${step}: ${name} ${scope} against the whole-diff observation`);
      assert.deepEqual(snapshot.drawn, reference(replica, scope, drawn), `step ${step}: drawn ${scope}`);
      assert.deepEqual(snapshot.stored, reference(replica, scope, stored), `step ${step}: stored ${scope}`);
      assert.deepEqual(snapshot.undoOffers, undoOffers(replica, scope), `step ${step}: undo offers ${scope}`);
      const pending = pendingKeys(replica, scope);
      assert.deepEqual(snapshot.pending, snapshot.drawn.filter((record) => pending.has(recordKey(record.t, record.id))), `step ${step}: pending ${scope}`);
      assert.deepEqual(snapshot.outbox, outboxOf(replica, scope), `step ${step}: outbox ${scope}`);
      assert.equal(snapshot.loaded, true, `step ${step}: loaded ${scope}`);
    }
  };
  try {
    await signIn(engine, 'A');
    await signIn(writer, 'A');
    // The first pull brings the board, the next its tree.
    for (const browser of [env, env, peer, peer]) await sync(browser);
    const alive = (source) => source.observe(tree).getSnapshot().drawn.filter((record) => record.t === 'tag' && record.life?.[0] === 'alive').map((record) => record.id);
    const pick = (list) => list[rng.int(list.length)];
    for (let step = 0; step < 60; step++) {
      env.timers.time += 1000; peer.timers.time += 1000;
      const tags = alive(engine);
      const kind = rng.int(10);
      if (kind === 0 || tags.length < 2) await engine.commit(tree, [{ op: 'create', t: 'tag', id: pick(names), f: { label: `L${step}` } }], { hold: rng.int(3) === 0 });
      else if (kind === 1) await engine.commit(tree, [{ op: 'update', t: 'tag', id: pick(tags), f: { label: `U${step}` } }], { hold: rng.int(3) === 0 });
      else if (kind === 2) await engine.commit(tree, [{ op: 'delete', t: 'tag', id: pick(tags) }], { hold: rng.int(2) === 0 });
      else if (kind === 3) await engine.commit(tree, [{ op: 'put', t: 'link', id: [pick(tags), pick(tags)], present: rng.int(4) > 0, f: { strength: rng.int(10) } }]);
      else if (kind === 4 && rng.int(2)) await engine.commit(overlay, [{ op: 'write', t: 'mark', id: pick(tags), x: { memo: `m${step}` }, f: { done: rng.int(2) === 0 } }], { hold: rng.int(3) === 0 });
      else if (kind === 4) await engine.commit('self/probe', [], { hold: rng.int(2) === 0,
        cmd: { name: 'probe.branch', args: { parent: 'b_00000001', child: 'b_00000002', title: `B${step}` } },
        scopedPredict: [{ scope: tree, changes: [{ op: 'write', t: 'meta', id: 'meta', f: { title: `B${step}` } }] }] });
      else if (kind === 5) {
        const offers = engine.observe(tree).getSnapshot().undoOffers;
        if (offers.length) await engine.undo(offers.at(-1).id);
      } else if (kind === 6) {
        await env.pass(CONSTANTS.HOLD_MS);
      } else if (kind === 7) {
        const theirs = alive(writer);
        await writer.commit(tree, theirs.length && rng.int(2) ? [{ op: 'update', t: 'tag', id: pick(theirs), f: { label: `P${step}` } }]
          : [{ op: 'create', t: 'tag', id: pick(names), f: { label: `P${step}` } }]);
        await sync(peer);
        await sync(env);
      } else if (kind === 8) {
        engine.close();
        engine = await open(env.options);
      } else {
        await sync(peer);
        await sync(env);
      }
      await check(step);
    }
    assert.deepEqual(env.failures, []);
  } finally { engine.close(); writer.close(); }
});

test('a pulled page opens only its writes, its answer\'s and each chunk\'s: no publication and no idle sender round reads the store, and each keeps the records it left alone', async () => {
  const env = environment();
  // A slice of no time never grows, so a chunk takes 64 rows.
  env.options.limits = { WRITER_SLICE_MS: 0 };
  const engine = await openEngine(env.options);
  await engine.start();
  await env.pass();

  const rows = Array.from({ length: 192 }, (_, index) => ({ t: 'tag', id: `t${String(191 - index).padStart(3, '0')}`, seq: 1, rc: 1, ru: 1,
    life: ['alive', '1:0:srv'], f: { label: [`label ${index}`, '1:0:srv'] } }));
  const page = { scope: 'tree/b1', kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), more: false, seq: 1, digest: scopeDigest(rows) };
  env.transport.on('pull', async (serve) => {
    const answer = await serve();
    answer.response = { status: 200, body: { ...answer.response.body, pages: [page] } };
    env.storage.transactions.length = 0;
    return answer;
  });
  await engine.subscribe('tree/b1');
  const hold = engine.observe('tree/b1');
  const published = [hold.getSnapshot()];
  hold.subscribe(() => published.push(hold.getSnapshot()));
  await env.pass();

  assert.deepEqual(env.storage.transactions, ['readwrite', 'readwrite', 'readwrite', 'readwrite']);
  const drawn = published.map((snapshot) => snapshot.drawn).filter((records, index, all) => records !== all[index - 1]);
  const ids = (records) => records.map(({ id }) => id);
  assert.deepEqual(drawn.map(ids), [0, 64, 128, 192].map((count) => rows.slice(0, count).map(({ id }) => id).sort()));
  for (const [index, records] of drawn.slice(1).entries()) for (const record of drawn[index]) assert.equal(records.find(({ id }) => id === record.id), record);
  assert.equal(hold.getSnapshot().stored, hold.getSnapshot().drawn);

  hold.release();
  engine.close();
});

test('a product\'s notices are observed in every scope: a tree\'s scope-dead notice the device never observed, gone once dismissed, and back once content folds in', async () => {
  const env = environment(), peer = environment({ transport: env.transport });
  env.state = new ServerState(serverState({
    scopes: { 'acct:A/probe': productScope('A'), 'tree:b_00000001': treeScope('A', 'b_00000001'), 'acct:A/overlay/b_00000001': overlayScope('A', 'b_00000001') },
    rows: { 'acct:A/probe': [row({ t: 'board', id: 'b_00000001', life: ['alive', st(1)], born: st(1), seq: 1 })],
      'tree:b_00000001': [row({ t: 'tag', id: 'oak', life: ['alive', st(1)], born: st(1), f: { label: ['Oak', st(1)] }, seq: 1 })] },
  }));
  env.transport.account = 'A';
  const open = async (options) => { const engine = await openEngine(options); await engine.start(); return engine; };
  // A browser in the foreground pushes what it holds and pulls what the server has.
  const sync = async (browser) => { browser.page.show(); await browser.pass(); };
  let peerIds = 100;
  const engine = await open(env.options), writer = await open({ ...peer.options, newReplicaId: () => `rp_${String(++peerIds).padStart(32, '0')}` });
  const notices = engine.observeNotices('probe');
  let told = 0;
  notices.subscribe(() => { told += 1; });
  const read = async () => noticesOfProduct((await env.device()).activeReplica, registry, 'probe');
  const shown = () => notices.getSnapshot().notices.map(({ scope, code, dismissed, content }) => ({ scope, code, dismissed, dependents: content.dependents?.length ?? 0 }));
  try {
    await signIn(engine, 'A');
    await signIn(writer, 'A');
    // The first pull brings the board, the next its tree.
    for (const browser of [env, env, peer, peer]) await sync(browser);
    const quiet = notices.getSnapshot();
    await engine.commit(tree, [{ op: 'update', t: 'tag', id: 'oak', f: { label: 'Old oak' } }]);
    assert.equal(notices.getSnapshot(), quiet, 'a write that changes no notice keeps the snapshot');

    await writer.commit('self/probe', [{ op: 'delete', t: 'board', id: 'b_00000001' }]);
    await sync(peer);
    await sync(env);
    const { confirmed, known } = (await env.device()).activeReplica;
    assert.deepEqual({ shown: shown(), held: Object.keys(confirmed).includes(tree), known: known[tree] },
      { shown: [{ scope: tree, code: 'scope-dead', dismissed: undefined, dependents: 0 }], held: false, known: 'gone' });
    assert.deepEqual(notices.getSnapshot().notices, await read());

    const dead = notices.getSnapshot().notices[0].id;
    const asked = [];
    const kept = await engine.dismissNotices([dead], { scope: 'self/probe', when: ({ binding }) => { asked.push(binding); return false; } });
    assert.deepEqual({ kept, asked, shown: shown().length }, { kept: false, asked: [engine.activeBinding()], shown: 1 });
    assert.equal(await engine.dismissNotices(['notice:gone/0', dead]), true);
    assert.deepEqual(shown(), []);

    await engine.commit('self/probe', [{ op: 'create', t: 'card', id: 'card0009', f: { title: 'Thirteen char' } }]);
    await engine.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0009', f: { title: 'Fixed' } }, { op: 'create', t: 'card', id: 'card0010', f: { title: 'Fourth' } }], { atomic: true });
    // The server's budget covers the first intent, and it asks for the next a minute later.
    env.transport.on('push', (serve, request) => {
      const out = push({ state: env.state, registry, product, account: 'A', request, serverNow: env.timers.time, budget: 1 });
      env.state = out.state;
      if (out.response.body.retry) out.response.body.retry.retryAfterMs = 60_000;
      const at = { wall: env.timers.time, mono: env.timers.time, boot: 'test' };
      return { response: out.response, timing: { send: at, recv: at } };
    });
    await sync(env);
    const refused = notices.getSnapshot().notices.find((notice) => notice.code === 'invalid').id;
    await engine.dismissNotices([refused]);
    assert.deepEqual(shown(), []);

    await engine.commit('self/probe', [{ op: 'update', t: 'card', id: 'card0010', f: { title: 'Edited' } }]);
    const before = told;
    await env.pass(60_000);
    assert.deepEqual(shown(), [{ scope: 'self/probe', code: 'invalid', dismissed: undefined, dependents: 2 }]);
    assert.deepEqual(notices.getSnapshot().notices, await read());
    assert.ok(told > before, 'the fold told the holder');

    notices.release();
    const released = told;
    await engine.dismissNotices([refused]);
    assert.equal(told, released, 'a released hold is told nothing');
    assert.deepEqual(engine.observeNotices('probe').getSnapshot().notices, []);
    assert.deepEqual(env.failures, []);
  } finally { engine.close(); writer.close(); }
});
