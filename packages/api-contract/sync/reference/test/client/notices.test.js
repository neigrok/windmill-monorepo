// §7.6 and D-17: one product's notices in every scope, read whole from the replica, whether or not the device still
// holds or observes their scope, but a dismissed one until content folds into it again.

import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { test } from 'node:test';
import { Device, freshMeta } from '../../client/replica.js';
import { decodesAsNotice, dismiss, noticesInScope, noticesOfProduct, unreadNotices } from '../../client/refusal.js';
import { composeRegistry } from '../../core/composition.js';
import { Registry } from '../../core/registry.js';
import { pull } from '../../server/pull.js';
import { push } from '../../server/push.js';
import { ServerState } from '../../server/state.js';
import { overlayScope, product, productScope, registry, row, serverState, st, treeScope } from '../../vectors/fixtures.js';
import { runSteps, settle } from '../../vectors/steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';
const BOARD = 'b_00000001';
const TREE = `tree/${BOARD}`;
const OVERLAY = `self/overlay/${BOARD}`;
const corpus = (path) => JSON.parse(readFileSync(new URL(`../../../corpus/${path}`, import.meta.url), 'utf8'));
const replicaOf = (out) => new Device(out.device).activeReplica;

test('a product\'s notices hold a tree\'s scope-dead notices whole once the device has forgotten the tree: no scope it still holds names them', () => {
  const board = (life) => row({ t: 'board', id: BOARD, life, born: st(900), seq: life[0] === 'dead' ? 2 : 1 });
  const tag = row({ t: 'tag', id: 'oak', life: ['alive', st(1000)], born: st(1000), f: { label: ['Oak', st(1000)] }, seq: 1 });
  let server = new ServerState(serverState({
    scopes: {
      'acct:A/probe': productScope('A'),
      [`tree:${BOARD}`]: treeScope('A', BOARD, { state: 'dead', deadAt: 4000 }),
      [`acct:A/overlay/${BOARD}`]: overlayScope('A', BOARD, { state: 'dead', deadAt: 4000 }),
    },
    rows: { 'acct:A/probe': [board(['dead', st(4000, 0, 'r_cccccccccccc')])], [`tree:${BOARD}`]: [tag] },
  }));
  const input = {
    device: settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': [board(['alive', st(900)])], [TREE]: [tag] } }] }),
    steps: [
      { op: 'commit', scope: TREE, changes: [{ op: 'update', t: 'tag', id: 'oak', f: { label: 'Old oak' } }], deviceNow: 5000 },
      { op: 'commit', scope: OVERLAY, changes: [{ op: 'write', t: 'mark', id: 'oak', f: { done: true } }], deviceNow: 5001 },
      { op: 'push', deviceNow: 5002 },
    ],
  };
  const answer = (op, serve, deviceNow) => {
    const request = runSteps(input).returns.at(-1);
    const out = serve({ state: server, registry, product, account: 'A', request, serverNow: deviceNow });
    server = out.state;
    input.steps.push({ op, response: out.response, deviceNow, tSend: deviceNow, tRecv: deviceNow });
  };
  answer('pushResponse', push, 5002);
  input.steps.push({ op: 'pull', scopes: [TREE], deviceNow: 5003 });
  answer('pullResponse', pull, 5003);

  const replica = replicaOf(runSteps(input));
  assert.deepEqual({ known: replica.known[TREE], held: Object.keys(replica.confirmed), codes: replica.notices.map(({ scope, code }) => [scope, code]) },
    { known: 'gone', held: ['self/probe'], codes: [[TREE, 'scope-dead'], [OVERLAY, 'scope-dead']] });
  assert.deepEqual(noticesOfProduct(replica, registry, 'probe'), replica.notices);
  assert.deepEqual(noticesOfProduct(replica, registry, 'probe')[0].content.d.map(({ t, id, f }) => [t, id, f.label[0]]), [['tag', 'oak', 'Old oak']]);
});

test('a dismissed notice is not read, and an orphan\'s refusal folding content into it reads it again', () => {
  const fold = corpus('refusal/fold.json').find((vector) => vector.name.startsWith('content folding into a dismissed notice shows it again'));
  const dismissed = fold.input.steps.findIndex((step) => step.op === 'dismiss');
  const before = noticesOfProduct(replicaOf(runSteps({ ...fold.input, steps: fold.input.steps.slice(0, dismissed + 1) })), registry, 'probe');
  const after = noticesOfProduct(replicaOf(runSteps(fold.input)), registry, 'probe');
  assert.deepEqual(before, []);
  assert.deepEqual(after.map(({ id, dismissed, content }) => ({ id, dismissed, dependents: content.dependents.length })),
    [{ id: 'notice:g1/0', dismissed: undefined, dependents: 2 }]);
  assert.deepEqual(after, new Device(fold.expect.device).activeReplica.notices);
});

test('in the composition a product reads the notices of its own scopes, its trees and overlays among them, and no other product\'s', () => {
  const manifest = JSON.parse(readFileSync(new URL('../../../composition.json', import.meta.url), 'utf8'));
  const documents = Object.fromEntries(manifest.registries.map((file) => [file, JSON.parse(readFileSync(new URL(`../../../${file}`, import.meta.url), 'utf8'))]));
  const composed = new Registry(composeRegistry(manifest, documents));
  const notice = (n, scope) => ({ id: `notice:g${n}/0`, scope, code: 'scope-dead', content: { d: [] }, at: 5000 });
  const replica = new Device(settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), notices: [
    notice(1, 'self/gym'), notice(2, 'tree/t_0000000000000001'), notice(3, 'self/journal'), notice(4, 'self/overlay/t_0000000000000001'), notice(5, 'self/roadmap'),
  ] }] })).activeReplica;
  assert.deepEqual(Object.fromEntries(['roadmap', 'gym', 'journal'].map((name) => [name, noticesOfProduct(replica, composed, name).map(({ id }) => id)])), {
    roadmap: ['notice:g2/0', 'notice:g4/0', 'notice:g5/0'],
    gym: ['notice:g1/0'],
    journal: ['notice:g3/0'],
  });
});

test('each folded dependent names the scope it was committed in, and a scope reads the dependents committed in it', () => {
  const fold = corpus('refusal/fold.json').find((vector) => vector.name.startsWith('a refused tag create folds a link keyed by it and a mark in another scope'));
  const replica = replicaOf(runSteps(fold.input));
  const [notice] = replica.notices;
  const keys = (content) => (content?.d ?? []).map(({ t, id }) => [t, id]);
  assert.deepEqual(notice.content.dependents.map((dependent) => [dependent.scope, keys(dependent)]),
    [[TREE, [['link', ['oak', 'elm']]]], [OVERLAY, [['mark', 'oak']]]]);
  const projected = (scope) => noticesInScope(replica, registry, scope).map(({ id, content }) => [id, keys(content), content.dependents?.map(keys) ?? []]);
  assert.deepEqual(projected(TREE), [['notice:g1/0', [['tag', 'oak']], [[['link', ['oak', 'elm']]]]]]);
  assert.deepEqual(projected(OVERLAY), [['notice:g1/0', [], [[['mark', 'oak']]]]]);
});

test('a stored notice that does not decode, a scope of no product the registry declares among them, hides only itself from every read, which counts it and leaves it as stored', () => {
  const tag = { t: 'tag', id: 'oak', born: st(5000), life: ['alive', st(5000)], f: { label: ['Oak', st(5000)] } };
  const good = { id: 'notice:g1/0', scope: TREE, code: 'invalid', content: { d: [tag], dependents: [{ scope: OVERLAY, d: [{ t: 'mark', id: 'oak', f: { done: [true, st(5001)] } }] }] }, at: 5002 };
  const stored = [
    good,
    { ...good, id: 'notice:g2/0', content: { d: [tag], dependents: 5 } },
    { ...good, id: 'notice:g3/0', content: { d: [tag], predictions: [{ scope: OVERLAY }] } },
    { ...good, id: 'notice:g4/0', content: { cmd: { args: {} } } },
    { id: 'notice:g5/0', scope: TREE, code: 'invalid', at: 5002 },
    { ...good, id: 'notice:g6/0', at: '5002' },
    { ...good, id: 'notice:g8/0', scope: 'self/nope' },
    { ...good, id: 'notice:g9/0', content: { d: [tag], dependents: [{ scope: 'nonsense', d: [] }] } },
    null,
    '{"id":"notice:g7/0"',
  ];
  const replica = new Device(settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), notices: stored }] })).activeReplica;
  const ids = (notices) => notices.map(({ id }) => id);

  assert.deepEqual({ product: ids(noticesOfProduct(replica, registry, 'probe')), tree: ids(noticesInScope(replica, registry, TREE)), overlay: ids(noticesInScope(replica, registry, OVERLAY)), unread: unreadNotices(replica, registry) },
    { product: ['notice:g1/0'], tree: ['notice:g1/0'], overlay: ['notice:g1/0'], unread: 9 });
  assert.deepEqual([dismiss(replica, registry, 'notice:g2/0'), replica.carriesGesture('g5'), replica.carriesGesture('g7')], [false, true, false]);
  assert.deepEqual(replica.notices, stored);
});

// Every notice a vector's run writes, the ones it carries from its input aside, decodes under the registry the vector runs
// under: the decoder never hides a notice the engine itself writes.
test('every notice a corpus run writes decodes', () => {
  const registryOf = (file) => {
    const product = ['roadmap', 'gym', 'journal'].find((name) => file.startsWith(`${name}/`));
    return product ? new Registry(JSON.parse(readFileSync(new URL(`../../../${product}.registry.json`, import.meta.url), 'utf8'))) : registry;
  };
  const files = readdirSync(new URL('../../../corpus/', import.meta.url), { recursive: true }).filter((file) => file.endsWith('.json'));
  const written = [], hidden = [];
  for (const file of files) {
    const vectors = [JSON.parse(readFileSync(new URL(`../../../corpus/${file}`, import.meta.url), 'utf8'))].flat();
    for (const vector of vectors) {
      const stored = (device) => (device?.replicas ?? []).flatMap((replica) => replica.notices ?? []);
      const given = new Set(stored(vector?.input?.device).map((notice) => JSON.stringify(notice)));
      for (const notice of stored(vector?.expect?.device)) {
        if (given.has(JSON.stringify(notice))) continue;
        written.push(notice.id);
        if (!decodesAsNotice(notice, registryOf(file))) hidden.push(`${file} · ${vector.name} · ${notice.id}`);
      }
    }
  }
  assert.ok(written.length > 20, `the corpus writes ${written.length} notices`);
  assert.deepEqual(hidden, []);
});
