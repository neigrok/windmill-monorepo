import assert from 'node:assert/strict';
import test from 'node:test';
import { Device } from '../../../../../packages/api-contract/sync/reference/client/replica.js';
import { CONSTANTS } from '../../../../../packages/api-contract/sync/reference/core/constants.js';
import { scopeDigest } from '../../../../../packages/api-contract/sync/reference/core/digest.js';
import { compareRecords, isAlive, latticeOf } from '../../../../../packages/api-contract/sync/reference/core/rows.js';
import { admit } from '../../../../../packages/api-contract/sync/reference/server/admit.js';
import { frameFor, liveFrameOf, pull } from '../../../../../packages/api-contract/sync/reference/server/pull.js';
import { product, registry, Rng } from '../../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { openEngine } from '../face.js';
import { environment } from '../fakes.js';
import { signIn } from '../signIn.js';

// The gestures whose work the browser asked the server to take, in any push of it.
const pushedGestures = ({ requests }) => new Set(requests.filter(({ endpoint }) => endpoint === 'push')
  .flatMap(({ request }) => request.intents.map(({ gestureId }) => gestureId)));

for (let seed = 1; seed <= 10; seed++) {
  test(`IndexedDB runtime replay: seed ${seed}, 80 steps, request/reply loss, duplicate replies, reload, holds and auth expiry`, { timeout: 60_000 }, async (t) => {
    const coverage = { 'request lost': 0, 'reply lost': 0, 'duplicate reply': 0, 'reload': 0, 'hold undo': 0, 'auth expiry': 0 };
    const env = environment(), rng = new Rng(seed), kept = new Set();
    const open = async () => {
      const engine = await openEngine(env.options);
      engine.observe('self/probe');
      await engine.start();
      await env.pass();
      return engine;
    };
    // The page in the foreground pushes what the store holds and pulls what the server has.
    const sync = async (ms = 0) => {
      env.page.show();
      await env.pass(ms);
    };

    let engine = await open();
    t.after(() => engine.close());
    env.transport.account = 'A';
    await signIn(engine, 'A');
    await env.pass();
    for (let step = 0; step < 80; step++) {
      await env.pass(1000);
      const gestureId = engine.newGestureId();
      const result = await engine.commit('self/probe', [{ op: 'put', t: 'day', id: `2026-10-0${1 + rng.int(5)}`,
        present: true, f: { score: rng.int(11) } }], { hold: step % 9 === 0, gestureId });
      if (step % 9 !== 0 && result.localIds.length) kept.add(gestureId);
      if (step % 9 === 0 && result.localIds.length) {
        coverage['hold undo']++;
        assert.equal(await engine.undo(gestureId), true);
      }

      const fault = step % 13;
      env.transport.on('push', async (serve) => {
        if (fault === 0) { coverage['request lost']++; throw new Error('offline'); }
        const answer = await serve();
        if (fault === 1) { coverage['reply lost']++; throw new Error('lost reply'); }
        if (fault === 2) { coverage['duplicate reply']++; return serve(); }
        return answer;
      });
      await env.pass();
      env.transport.on('push', null);

      if (step % 17 === 0) {
        coverage['auth expiry']++;
        env.transport.account = null;
        await sync();
        assert.equal(engine.getSnapshot().authPaused, true);
        env.transport.account = 'A';
        await signIn(engine, 'A');
      }
      if (step % 19 === 0) { coverage.reload++; engine.close(); engine = await open(); }
    }
    for (let round = 0; round < 10 && (await env.device()).activeReplica.outbox.length; round++) await sync(300_000);

    const { activeReplica } = await env.device();
    assert.deepEqual(activeReplica.outbox, [], `seed ${seed}: pending work`);
    assert.deepEqual(pushedGestures(env), kept, `seed ${seed}: each gesture the person kept is pushed, and no other`);
    const actual = engine.observe('self/probe').getSnapshot().drawn;
    const expected = env.state.rowsOf('acct:A/probe').filter(isAlive).sort(compareRecords)
      .map((row) => ({ t: row.t, id: row.id, ...latticeOf(row), seq: row.seq, rc: row.rc, ru: row.ru }));
    assert.deepEqual(actual, expected, `seed ${seed}: convergence`);
    assert.equal(activeReplica.cursorOf('self/probe').digest, env.state.scope('acct:A/probe').digest);
    for (const [event, count] of Object.entries(coverage)) assert.ok(count > 0, `seed ${seed}: missing fault ${event}`);
    t.diagnostic(JSON.stringify({ seed, coverage }));
  });
}

const runtimeFaults = ['drop request', 'duplicate', 'delay', 'reorder', 'lost reply', 'local abort',
  'result death', 'chunk death', 'settling death', 'more with frame', 'clock ahead', 'clock behind', 'clock jump',
  'hold', 'undo', 'retire', 'supersede', 'leave', 'recreation', 'tabs', 'silent add', 'incomplete sign-in',
  'decision add', 'decision discard', 'sign-out keep', 'sign-out discard', '401', 'anonymous credential',
  'foreign credential', 'account mismatch', 'poison', 'epoch', 'snapshot restore', 'clone'];

// Every seed runs every fault below in this one order; the seed moves the values alone.
for (let seed = 1; seed <= 5; seed++) {
  test(`persisted runtime fault replay: seed ${seed} exercises every §11.3 fault, with per-reply isolation and durable restart checks`, { timeout: 60_000 }, async (t) => {
    const env = environment(), rng = new Rng(seed), observed = new Set();
    // The gestures the tabs recorded, those of them taken back before any push, and those the store has let go of.
    const committed = new Set(), takenBack = new Set(), left = new Set();
    let engine, second, skew = 0;
    // A slice of no time never grows, so a pulled page is stored 64 rows at a time.
    Object.assign(env.options, { now: () => env.timers.time + skew, limits: { WRITER_SLICE_MS: 0 } });
    const hit = (fault) => observed.add(fault);

    // The device the store holds: a gesture that left every outbox comes back to none.
    const stored = async () => {
      const device = await env.device();
      const queued = new Set(device.replicas.flatMap((replica) => replica.entries()).map(({ gestureId }) => gestureId));
      for (const id of committed) if (!queued.has(id)) left.add(id);
      assert.deepEqual([...queued].filter((id) => left.has(id)), [], `seed ${seed}: a gesture came back to an outbox`);
      return device;
    };
    const active = async () => (await stored()).activeReplica;
    const pulled = async () => {
      const { confirmed, cursors, known } = await active();
      return { confirmed, cursors, known };
    };

    let announced;
    const open = async (options = env.options) => {
      const next = await openEngine(options);
      next.observe('self/probe');
      announced = next.getSnapshot().replica;
      next.onEvent((event) => {
        assert.equal(event.previous, announced, `seed ${seed}: duplicate or skipped active event`);
        announced = event.replica;
      });
      await next.start();
      await env.pass();
      return next;
    };
    // The page in the foreground pushes what the store holds and pulls what the server has, as `ms` pass.
    const sync = async (ms = 0) => {
      env.page.show();
      await env.pass(ms);
      assert.equal(announced, engine.getSnapshot().replica, `seed ${seed}: missing active event`);
    };
    const restart = async () => { engine.close(); engine = await open(); hit('recreation'); };

    const commit = async (tab, changes, opts = {}) => {
      const gestureId = tab.newGestureId();
      const result = await tab.commit('self/probe', changes, { ...opts, gestureId });
      committed.add(gestureId);
      return { ...result, gestureId };
    };
    const put = async (score = rng.int(11), opts = {}) => {
      const drawn = engine.observe('self/probe').getSnapshot().drawn.find((row) => row.t === 'day' && row.id === '2026-10-04');
      if (drawn?.f?.score?.[0] === score) score = (score + 1) % 11;
      return commit(engine, [{ op: 'put', t: 'day', id: '2026-10-04', present: true, f: { score } }], opts);
    };

    // Every scope A may read, once its board is pulled: the product's, and each board's tree and overlay.
    const scopes = (replica) => ['self/probe', ...replica.confirmedRows('self/probe').filter(({ t }) => t === 'board')
      .flatMap(({ id }) => [`tree/${id}`, `self/overlay/${id}`])];
    const settled = (replica) => replica.outbox.length === 0 && scopes(replica).every((scope) => scope in replica.cursors || scope in replica.known);
    const drain = async () => {
      for (let round = 0; round < 50; round++) {
        await sync(300_000);
        if (settled(await active())) break;
      }

      const device = await stored(), replica = device.activeReplica;
      for (const { outbox } of device.replicas) assert.deepEqual(outbox, [], `seed ${seed}: pending intents`);
      assert.equal(replica.meta.authPaused, false);
      const actual = engine.observe('self/probe').getSnapshot().drawn;
      const expected = env.state.rowsOf('acct:A/probe').filter(isAlive).sort(compareRecords).map((row) => ({ t: row.t, id: row.id, ...latticeOf(row), seq: row.seq, rc: row.rc, ru: row.ru }));
      assert.deepEqual(actual, expected, `seed ${seed}: convergence`);
      assert.equal(replica.cursorOf('self/probe').digest, env.state.scope('acct:A/probe').digest);
      for (const scope of scopes(replica)) {
        const key = scope.startsWith('tree/') ? `tree:${scope.slice(5)}` : scope.startsWith('self/overlay/') ? `acct:A/overlay/${scope.split('/').at(-1)}` : `acct:A/${scope.slice(5)}`;
        assert.deepEqual(replica.confirmedRows(scope).sort(compareRecords), env.state.rowsOf(key).filter(isAlive).sort(compareRecords), `seed ${seed}: ${scope}`);
      }
      for (const [key, state] of Object.entries(env.state.scopes)) {
        const cards = env.state.rowsOf(key).filter((row) => row.t === 'card' && isAlive(row)).length;
        assert.equal(state.counters.card ?? 0, cards);
        assert.ok(cards <= 3);
      }
      for (const [scope, kind] of Object.entries(replica.known)) {
        const tree = env.state.scope(`tree:${scope.split('/').at(-1)}`);
        assert.ok(kind !== 'not-found' || tree?.state !== 'alive' || tree.owner !== 'A');
      }
      assert.ok(!env.events.some((event) => event.name === 'sync-digest-mismatch'));
    };
    // The server answers the next pull that each scope it asks for starts over.
    const startOver = () => env.transport.on('pull', async (serve) => {
      env.transport.on('pull', null);
      const answer = await serve();
      answer.response.body.pages = answer.response.body.pages.map(({ scope }) => ({ scope, kind: 'reset' }));
      return answer;
    });

    try {
      engine = await open();
      await put(0);
      const old = await put(6, { hold: true });
      await put(5, { supersede: [old.gestureId] }); hit('supersede');
      takenBack.add(old.gestureId);
      env.transport.account = 'A';
      assert.equal((await signIn(engine, 'A')).complete, true); hit('silent add');
      await drain();

      await put();
      env.transport.on('push', () => { hit('drop request'); throw new Error('dropped'); });
      await env.pass();
      assert.ok((await active()).outbox.some((entry) => entry.state === 'sent'));
      env.transport.on('push', async (serve) => { await serve(); hit('lost reply'); throw new Error('reply lost'); });
      await sync(60_000);
      env.transport.on('push', async (serve) => { await serve(); hit('duplicate'); return serve(); });
      await sync(60_000);
      env.transport.on('push', null);
      await drain();

      // A pull's answer is on its way as another tab takes the lead and pulls past it.
      second = await openEngine(env.tab().options);
      second.observe('self/probe');
      await second.start();
      await env.pass();
      const late = env.transport.hold('pull', 1);
      env.page.show();
      await env.pass();
      assert.equal(late.waiting, 1);
      env.page.hide();
      const theirs = await commit(second, [{ op: 'put', t: 'day', id: '2026-10-05', present: true, f: { score: 1 + rng.int(10) } }]);
      assert.ok((await active()).entry(theirs.localIds[0]));
      await env.pass();
      assert.ok(engine.observe('self/probe').getSnapshot().drawn.some(({ t, id }) => t === 'day' && id === '2026-10-05')); hit('tabs');
      const ahead = await pulled();
      late.release();
      await env.pass();
      assert.deepEqual(await pulled(), ahead); hit('reorder'); hit('delay');
      second.close();
      await drain();

      const beforeAbort = (await stored()).toJSON();
      env.storage.on('commit', () => { throw new DOMException('the disk is full', 'QuotaExceededError'); });
      await assert.rejects(put()); hit('local abort');
      env.storage.on('commit', null);
      assert.deepEqual((await stored()).toJSON(), beforeAbort);

      const held = await put(8, { hold: true }); hit('hold');
      assert.equal(await engine.undo(held.gestureId), true); hit('undo');
      const removed = await commit(engine, [{ op: 'put', t: 'day', id: '2026-10-04', present: false }], { hold: true });
      const { retired } = await put(7, { retire: [{ t: 'day', id: '2026-10-04' }] });
      assert.deepEqual(retired, [removed.gestureId]); hit('retire');
      for (const { gestureId } of [held, removed]) takenBack.add(gestureId);
      env.page.hide();
      await env.pass(CONSTANTS.LEAVE_DEBOUNCE_MS); hit('leave');
      await drain();

      for (const [fault, account] of [['401', null], ['foreign credential', 'B'], ['anonymous credential', null]]) {
        const before = await pulled();
        env.transport.account = account;
        if (fault === '401') env.transport.response = async () => ({ response: { status: 401, body: null }, timing: {} });
        await sync();
        assert.equal(engine.getSnapshot().authPaused, true);
        assert.deepEqual(await pulled(), before); hit(fault);
        env.transport.response = null;
        env.transport.account = 'A';
        await signIn(engine, 'A');
        await env.pass();
      }

      const beforeMismatch = await pulled();
      const unasked = env.transport.hold('pull');
      await put();
      env.transport.account = 'B';
      await env.pass();
      assert.equal(engine.getSnapshot().authPaused, true);
      assert.deepEqual(await pulled(), beforeMismatch); hit('account mismatch');
      unasked.release();
      await env.pass();
      env.transport.account = 'A';
      await signIn(engine, 'A');
      await drain();

      for (const [fault, delta] of [['clock ahead', 600_000], ['clock behind', -600_000]]) {
        skew = delta;
        await put(); hit(fault);
        skew = 0;
        await drain();
      }
      await env.pass(1_200_000);
      await put(); hit('clock jump');
      await drain();

      await put();
      env.transport.faultOf = () => 'fault';
      for (let round = 0; round < 4 && (await active()).outbox.length; round++) await sync(60_000);
      assert.ok((await active()).notices.some((notice) => notice.code === 'internal')); hit('poison');
      env.transport.faultOf = () => null;
      await drain();

      env.state.epoch = `ep-${seed + 1}`;
      const previous = engine.getSnapshot().replica;
      await sync();
      assert.notEqual(engine.getSnapshot().replica, previous); hit('epoch');
      await drain();

      // Admission results and settling slices are interrupted only after a durable commit.
      const unpulled = env.transport.hold('pull');
      for (let i = 0; i < 66; i++) await commit(engine, [{ op: 'put', t: 'day', id: `2026-11-${String(i).padStart(2, '0')}`, present: true, f: { score: rng.int(11) } }]);
      const answered = await env.heldAt(({ activeReplica }) => activeReplica.outbox.some((entry) => entry.state === 'acked'));
      engine.close(); hit('result death');
      answered.committed.release();
      await restart();
      for (let round = 0; round < 3; round++) await sync(60_000);
      assert.equal((await active()).outbox.filter((entry) => entry.state === 'acked').length, 66);

      const settling = await env.heldAt(({ activeReplica }) => activeReplica.outbox.length === 2, () => unpulled.release());
      engine.close(); hit('settling death');
      settling.committed.release();
      await restart();
      await drain();

      startOver();
      const chunked = await env.heldAt(({ activeReplica }) => Object.values(activeReplica.staging).some(({ rows }) => Object.keys(rows).length > 0), () => env.page.show());
      engine.close(); hit('chunk death');
      chunked.committed.release();
      await restart();
      await drain();

      startOver();
      env.transport.limits = { ...CONSTANTS, PULL_PAGE_BYTES: 600 };
      let onItsWay = env.transport.hold('pull', 1);
      env.page.show();
      await env.pass();
      // The tab hears that it starts over, then the first page; the second is on its way as the frame lands.
      for (let heard = 0; heard < 2; heard++) {
        const answered = onItsWay;
        onItsWay = env.transport.hold('pull', 1);
        answered.release();
        await env.pass();
      }
      assert.equal(onItsWay.waiting, 1);
      assert.ok(Object.keys((await active()).staging['self/probe'].rows).length > 0);
      const scope = env.state.scope('acct:A/probe');
      const frame = frameFor(env.state, { key: 'acct:A/probe', frame: liveFrameOf(env.state, 'acct:A/probe', env.state.rowsOf('acct:A/probe')) }, 'A');
      assert.equal(frame.op, 'change');
      const socket = env.sockets.at(-1);
      if (socket.readyState === 0) socket.opens();
      socket.says(frame); hit('more with frame');
      await env.pass();
      onItsWay.release();
      env.transport.limits = CONSTANTS;
      await drain();

      const beforeForeign = await pulled();
      env.sockets.at(-1).says({ op: 'change', scope: 'self/probe', as: 'B', epoch: env.state.epoch, seq: scope.seq + 1, rows: [] });
      await env.pass();
      assert.equal(engine.getSnapshot().authPaused, true);
      assert.deepEqual(await pulled(), beforeForeign);
      await signIn(engine, 'A');
      await env.pass();

      const snapshot = (await stored()).toJSON();
      await put();
      await drain();
      engine.close();
      await env.clear();
      await env.seed(new Device(snapshot)); hit('snapshot restore');
      await restart();
      await drain();

      const copied = environment({ transport: env.transport });
      copied.timers.advance(env.timers.time - copied.timers.time);
      await copied.seed(new Device(snapshot));
      const clone = await openEngine({ ...copied.options, newReplicaId: env.options.newReplicaId });
      clone.observe('self/probe');
      await clone.start();
      await commit(clone, [{ op: 'put', t: 'day', id: '2026-12-31', present: true, f: { score: 10 } }]);
      for (let round = 0; round < 10 && (await copied.device()).activeReplica.outbox.length; round++) {
        copied.page.show();
        await copied.pass(60_000);
      }
      assert.deepEqual((await copied.device()).activeReplica.outbox, []);
      clone.close(); hit('clone');
      await drain();

      await commit(engine, [{ op: 'create', t: 'card', id: 'carddecision', f: { title: 'fixture' } }]);
      await drain();
      await commit(engine, [{ op: 'update', t: 'card', id: 'carddecision', f: { title: 'guarded' } }], { guard: [{ t: 'card', id: 'carddecision', field: 'title' }] });
      const competing = admit({ state: env.state, registry, product, origin: { kind: 'server', account: 'A' }, serverNow: env.timers.time + 1,
        intent: { scope: 'self/probe', d: [{ t: 'card', id: 'carddecision', born: env.state.rowsOf('acct:A/probe').find((row) => row.id === 'carddecision').born,
          f: { title: ['competing', `${env.timers.time + 1}:0:srv`] } }] } });
      env.state = competing.state;
      await drain();
      assert.ok((await active()).notices.some((notice) => notice.code === 'stale'));

      await commit(engine, [{ op: 'create', t: 'card', id: 'cardterminal', f: { title: 'terminal' } }]);
      await drain();
      await commit(engine, [{ op: 'delete', t: 'card', id: 'cardterminal' }]);
      await drain();
      await commit(engine, [{ op: 'create', t: 'card', id: 'cardterminal', f: { title: 'resurrection' } }]);
      await drain();
      assert.ok(!env.state.rowsOf('acct:A/probe').some((row) => row.id === 'cardterminal' && isAlive(row)));

      const run = 'run00001';
      await commit(engine, [], { cmd: { name: 'probe.start', args: { id: run, label: 'fixture', startedAt: env.timers.time, join: true } },
        predict: [{ op: 'create', t: 'run', id: run, f: { startedAt: env.timers.time, label: 'fixture' } }] });
      await drain();
      await commit(engine, [], { cmd: { name: 'probe.start', args: { id: 'run00002', label: 'joined', startedAt: env.timers.time, join: true } },
        predict: [{ op: 'create', t: 'run', id: 'run00002', f: { startedAt: env.timers.time, label: 'joined' } }] });
      await drain();
      await commit(engine, [{ op: 'create', t: 'board', id: 'b_00000001' }]);
      await drain();
      const existence = ['tree/b_00000001', 'tree/b_99999999'].map((scope) => pull({ state: env.state, registry, product, account: 'B',
        request: { scopes: [{ scope, cursor: null }] }, serverNow: env.timers.time }).response.body.pages[0].kind);
      assert.deepEqual(existence, ['not-found', 'not-found']);

      for (const choice of ['add', 'discard']) {
        await engine.finishSignOut({ choice: 'discard' }); hit('sign-out discard');
        const { gestureId } = await put();
        if (choice === 'discard') takenBack.add(gestureId);
        const question = await signIn(engine, 'A');
        assert.equal(question.complete, false); hit('incomplete sign-in');
        assert.equal((await signIn(engine, 'A', { decisions: { probe: choice }, counted: { probe: question.due[0].counted } })).complete, true);
        hit(`decision ${choice}`);
        await drain();
      }
      await engine.finishSignOut({ choice: 'keep' }); hit('sign-out keep');
      await signIn(engine, 'A');
      await drain();

      const local = await active();
      assert.equal(scopeDigest(local.confirmedRows('self/probe')), env.state.scope('acct:A/probe').digest);
      assert.ok(!local.known['self/probe']);
      const pushed = pushedGestures(env);
      assert.deepEqual([...committed].filter((id) => !pushed.has(id)), [...takenBack], `seed ${seed}: each gesture is pushed or taken back`);
      for (const fault of runtimeFaults) assert.ok(observed.has(fault), `seed ${seed}: missing ${fault}`);
      t.diagnostic(JSON.stringify({ seed, faults: observed.size }));
    } finally { second?.close(); engine?.close(); }
  });
}
