import assert from 'node:assert/strict';
import test from 'node:test';
import { CONSTANTS } from '../../../../../packages/api-contract/sync/reference/core/constants.js';
import { row, st } from '../../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { openEngine } from '../face.js';
import { environment } from '../fakes.js';
import { signIn } from '../signIn.js';

for (const act of [false, true]) test(`${act ? 'act segment' : 'raw commit'} runs once when scoped predictions require later target hydration`, async () => {
  const env = environment();
  const origin = 'self/probe', target = 'tree/b_00000001';
  const device = env.fresh();
  device.activeReplica.putConfirmed(origin, row({ t: 'board', id: 'b_00000001', born: st(1000), life: ['alive', st(1000)], seq: 1 }));
  device.activeReplica.putConfirmed(target, row({ t: 'meta', id: 'meta', f: { title: ['Before', st(1000)] }, seq: 2 }));
  await env.seed(device);
  let engine = await openEngine(env.options);
  try {
    let decisions = 0, segments = 0, identities = 0;
    const gesture = () => {
      segments++;
      return { changes: [], opts: { hold: true, cmd: { name: 'probe.branch', args: { parent: 'b_00000001', child: 'b_00000002', title: 'Next' } },
        scopedPredict: [{ scope: target, changes: [{ op: 'write', t: 'meta', id: 'meta', f: { title: 'Next' } }] }] } };
    };
    const result = act ? await engine.commitAct((context) => {
      context.inScope(origin, () => {}); context.finishLoad(); decisions++;
      const id = context.opaqueID(); identities++;
      return { request: { scopes: [origin], hold: true }, value: id };
    }, () => gesture()) : await engine.commit(origin, () => { decisions++; return { gesture: gesture(), value: ++identities }; });
    assert.deepEqual([decisions, segments, identities], [1, 1, 1]);
    const snapshot = engine.observe(target).getSnapshot();
    assert.equal(snapshot.drawn[0].f.title[0], 'Next');
    assert.equal(snapshot.stored[0].f.title[0], 'Before');
    const gestureId = act ? result.outcome.gestureId : (await env.device()).activeReplica.outbox[0].gestureId;
    assert.deepEqual(snapshot.undoOffers, [{ id: gestureId, releaseAt: env.timers.time + CONSTANTS.HOLD_MS, records: [{ t: 'meta', id: 'meta' }] }]);
    assert.deepEqual(engine.readMetadata(target).commands, []);
    engine.close();
    engine = await openEngine(env.options);
    assert.equal(engine.observe(target).getSnapshot().drawn[0].f.title[0], 'Next');
    assert.equal(await engine.undo(gestureId), true);
    assert.equal(engine.observe(target).getSnapshot().drawn[0].f.title[0], 'Before');
    assert.deepEqual(env.failures, []);
  } finally { engine.close(); }
});

test('target observers receive scoped failures while retained notice content keeps origin and every projection', async () => {
  const env = environment(), origin = 'self/probe';
  const trees = ['tree/b_00000001', 'tree/b_00000002'];
  const device = env.fresh({ state: 'bound', account: 'A', serverEpoch: 'ep-1' });
  for (const scope of trees) {
    device.activeReplica.putConfirmed(origin, row({ t: 'board', id: scope.split('/')[1], born: st(1000), life: ['alive', st(1000)], seq: 1 }));
    device.activeReplica.putConfirmed(scope, row({ t: 'meta', id: 'meta', f: { title: ['Before', st(1000)] }, seq: 1 }));
  }
  await env.seed(device);
  const engine = await openEngine(env.options);
  try {
    const observed = trees.map((scope) => engine.observe(scope));
    const changes = [0, 0];
    observed.forEach((view, index) => view.subscribe(() => changes[index]++));
    await engine.commit(origin, [], { gestureId: 'branch', cmd: { name: 'probe.branch', args: { parent: 'b_00000001', child: 'b_00000002', title: 'Next' } },
      scopedPredict: trees.map((scope, index) => ({ scope, changes: [{ op: 'write', t: 'meta', id: 'meta', f: { title: `Target ${index}` } }] })) });

    env.transport.account = 'A';
    env.transport.on('pull', () => null);
    env.transport.on('push', async (serve) => {
      const answer = await serve();
      answer.response.body.results = [{ n: 1, s: 'refused', code: 'invalid' }];
      return answer;
    });
    const answered = env.transport.hold('push');
    await engine.start();
    await env.pass();
    const before = changes.slice();
    answered.release();
    await env.pass();

    const retained = (await env.device()).activeReplica.notices[0];
    assert.equal(retained.scope, origin);
    assert.deepEqual(retained.content.predictions.map(({ scope }) => scope), [origin, ...trees]);
    for (const [index, view] of observed.entries()) {
      assert.ok(changes[index] > before[index]);
      const notice = view.getSnapshot().notices[0];
      assert.deepEqual([notice.id, notice.scope], ['notice:branch/0', origin]);
      assert.equal(notice.content.cmd, undefined);
      assert.deepEqual(notice.content.d.map(({ t, id, f }) => [t, id, f.title[0]]), [['meta', 'meta', `Target ${index}`]]);
      assert.equal(view.getSnapshot().drawn[0].f.title[0], 'Before');
    }
    assert.equal(retained.id, 'notice:branch/0');
    assert.deepEqual(env.failures, []);
  } finally { engine.close(); }
});

test('a malformed private scoped receipt acknowledges its entry with no receipt and reports it with no content', async () => {
  const env = environment(), engine = await openEngine(env.options);
  try {
    await engine.start();
    env.transport.account = 'A';
    env.transport.on('pull', () => null);
    await signIn(engine, 'A');
    await env.pass();

    const reading = { wall: 1000, mono: 1000, boot: 'test' };
    env.transport.on('push', () => ({ response: { status: 200, body: {
      as: 'A', epoch: 'ep-1', serverTime: 9000, lastN: 1, results: [{ n: 1, s: 'ok', seq: 0, write: [],
        detail: { windmillKit: { v: 1, effects: [{ scope: 'tree/private-record-name', beforeSeq: null, seq: null, rows: [] }] } } }],
    } }, timing: { send: reading, recv: reading } }));
    await engine.commit('self/probe', [], { cmd: { name: 'probe.capture', args: {} } });
    await env.pass();

    const { activeReplica } = await env.device();
    assert.deepEqual(activeReplica.outbox, []);
    assert.equal(activeReplica.meta.ackThrough, 1);
    assert.deepEqual(engine.observe('self/probe').getSnapshot().outbox, { held: 0, ready: 0, sent: 0, acked: 0 });
    assert.deepEqual(env.failures, []);
    assert.deepEqual(env.events.filter(({ name }) => name === 'sync-push-malformed'), [{ name: 'sync-push-malformed', props: {} }]);
    assert.equal(JSON.stringify(env.events).includes('private-record-name'), false);
  } finally { engine.close(); }
});
