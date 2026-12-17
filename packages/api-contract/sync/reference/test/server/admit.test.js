import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import test from 'node:test';
import { CONSTANTS } from '../../core/constants.js';
import { jcs } from '../../core/jcs.js';
import { Registry } from '../../core/registry.js';
import { latticeOf } from '../../core/rows.js';
import { admit } from '../../server/admit.js';
import { serverCall } from '../../server/requests.js';
import { ServerState } from '../../server/state.js';
import { EffectPlanProduct } from '../../vectors/effect-plan.js';
import { Rng, overlayScope, product, productScope, registry, row, serverState, treeScope } from '../../vectors/fixtures.js';

const CORPUS = new URL('../../../corpus/admit/', import.meta.url);

test('generated effects reject NUL in text and its base', () => {
  const { input } = JSON.parse(readFileSync(new URL('cross-scope.json', CORPUS), 'utf8'))[0];
  const scope = 'acct:A/overlay/b_00000001';
  const results = ['command', 'check'].flatMap((phase) => [
    { text: 'a\u0000b', base: { text: '' } }, { text: 'text', base: { text: 'a\u0000b' } },
  ].map((memo) => {
    const effectPlan = { declared: [scope], command: { 'acct:A/probe': input.effectPlan.command['acct:A/probe'] } };
    effectPlan[phase] = { ...effectPlan[phase], [scope]: [{ t: 'mark', id: 'oak', x: { memo } }] };
    const outcome = admit({ ...input, state: new ServerState(input.state), registry, product: new EffectPlanProduct(effectPlan) });
    return { result: outcome.result, unchanged: jcs(outcome.state.toJSON()) === jcs(input.state) };
  }));
  assert.deepEqual(results, Array.from({ length: 4 }, () => ({ result: { s: 'refused', code: 'invalid' }, unchanged: true })));
});

test('raw and normalized replacements share the exact canonical effect budget', () => {
  const { input } = JSON.parse(readFileSync(new URL('cross-scope.json', CORPUS), 'utf8'))[0];
  const scope = 'acct:A/overlay/b_00000001';
  const raw = { t: 'mark', id: 'oak', x: { memo: { text: 'one two', replace: true } } };
  const normalized = structuredClone(raw);
  Object.assign(normalized.x.memo, { archiveNonempty: false, archive: {} });
  const results = [raw, normalized].map((delta) => [116, 152, 153].map((bytes) => {
    const product = new EffectPlanProduct({ declared: [scope], command: { [scope]: [delta] } });
    const outcome = admit({ ...input, state: new ServerState(input.state), registry, product, limits: { ...CONSTANTS, EFFECT_MAX_BYTES: bytes } });
    return outcome.result.code ?? outcome.result.s;
  }));
  assert.deepEqual(results, [['too-large', 'too-large', 'ok'], ['too-large', 'too-large', 'ok']]);
});

test('the effect encoding budget accommodates ten thousand maximal Unicode node ids', () => {
  const prefix = '\u{1f332}'.repeat(127);
  const born = `9007199254740991:4294967295:r_${'a'.repeat(32)}`;
  let bytes = 0;
  for (let i = 0; i < 10_000; i += 1) {
    const id = prefix + String.fromCodePoint(0x10000 + i);
    assert.equal([...id].length, 128);
    assert.equal(Buffer.byteLength(id), 512);
    bytes += Buffer.byteLength(jcs({ scope: 'tree:t_0000000000000001', delta: { t: 'node', id, born, f: { color: ['#ff0088', null] } } }));
  }
  assert.equal(bytes, 6_790_000);
  assert.ok(bytes > CONSTANTS.PUSH_MAX_BYTES);
  assert.ok(bytes < CONSTANTS.EFFECT_MAX_BYTES);
});

for (const file of readdirSync(CORPUS).filter((name) => name.endsWith('.json') && name !== 'requests.json').sort()) {
  test(`admit/${file} replays through admit`, () => {
    for (const { name, input, expect } of JSON.parse(readFileSync(new URL(file, CORPUS), 'utf8'))) {
      const limits = { ...CONSTANTS, ...(input.limits ?? {}) };
      const state = new ServerState(input.state);
      const run = () => admit({ state, registry, product: input.effectPlan ? new EffectPlanProduct(input.effectPlan) : product, origin: input.origin, intent: input.intent, serverNow: input.serverNow, limits });
      if (expect.fault) {
        assert.throws(run, /undeclared effect target|local check spans multiple scopes|an inverse command reports no outcome/, name);
        assert.equal(jcs(state.toJSON()), jcs(expect.state), name);
        continue;
      }
      const outcome = run();
      assert.equal(jcs(outcome.result), jcs(expect.result), name);
      assert.equal(jcs(outcome.state.toJSON()), jcs(expect.state), name);
    }
  });
}

test('admit/requests.json replays through serverCall', () => {
  for (const { name, input, expect } of JSON.parse(readFileSync(new URL('requests.json', CORPUS), 'utf8'))) {
    let state = new ServerState(input.state);
    const results = input.calls.map((call) => {
      const out = serverCall({ state, registry, product, ...call });
      state = out.state;
      return out.result ?? null;
    });
    assert.equal(jcs(results), jcs(expect.results), name);
    assert.equal(jcs(state.toJSON()), jcs(expect.state), name);
  }
});

test('an unbranch skips scope-changed once its caller wrote into its overlay of the board it would kill', () => {
  const { input } = JSON.parse(readFileSync(new URL('restore.json', CORPUS), 'utf8'))
    .find(({ name }) => name === 'an unbranch whose evidence holds kills the created board and its tree and takes back the parent title');
  const answers = [0, 1].map((seq) => {
    const state = structuredClone(input.state);
    state.scopes['acct:A/overlay/b_00000002'] = { kind: 'overlay', owner: 'A', state: 'alive', seq, counters: {}, digest: '0'.repeat(64), governedBy: 'tree:b_00000002' };
    const outcome = admit({ state: new ServerState(state), registry, product, origin: input.origin, intent: input.intent, serverNow: input.serverNow });
    return outcome.result.detail.command.inverse.outcomes[0];
  });
  assert.deepEqual(answers, [{ index: 0, s: 'applied' }, { index: 0, s: 'skipped', code: 'scope-changed' }]);
});

test('admission never changes the state it was given', () => {
  const state = serverState({ scopes: { 'acct:A/probe': productScope('A') } });
  const before = jcs(state);
  const input = new ServerState(state);
  admit({ state: input, registry, product, origin: { kind: 'replica', account: 'A' }, serverNow: 5000, intent: { scope: 'self/probe', d: [{ t: 'card', id: 'card0001', born: '10:0:r_a', life: ['alive', '10:0:r_a'], f: { title: ['T', '10:0:r_a'] } }] } });
  assert.equal(jcs(input.toJSON()), before);
});

// §11.2 #4: the lattice fields after admitting a set of intents of one record without a guard or a
// command, none of them refused, are the same in every order. The records exist beforehand; revives and deletes of a tag interleave freely.
test('any permutation of non-refused one-record intents without guards or commands yields equal lattice fields', () => {
  const board = 'b_00000001';
  const born = '100:0:r_seed';
  const base = serverState({
    scopes: { 'acct:A/probe': productScope('A'), [`tree:${board}`]: treeScope('A', board), [`acct:A/overlay/${board}`]: overlayScope('A', board) },
    rows: {
      'acct:A/probe': ['card0001', 'card0002'].map((id, i) => row({ t: 'card', id, life: ['alive', born], born, f: { title: ['T', born] }, seq: i + 1 })),
      [`tree:${board}`]: [
        row({ t: 'meta', id: 'meta', f: { title: ['M', born] }, seq: 1 }),
        row({ t: 'tag', id: 'oak', life: ['alive', born], born, seq: 2 }),
        row({ t: 'tag', id: 'ash', life: ['alive', born], born, seq: 3 }),
      ],
    },
  });
  const actors = ['r_aaaaaaaaaaaa', 'r_bbbbbbbbbbbb', 'srvlike'];
  const values = { title: ['a', 'b', 'c'], claim: ['x', 'y'], tier: ['draft', 'review', 'done', 'dropped'], size: [1, 2.5, null] };
  for (let seed = 1; seed <= 60; seed += 1) {
    const rng = new Rng(seed);
    const stamp = () => `${200 + rng.int(4)}:${rng.int(2)}:${rng.pick(actors)}`;
    const intents = [];
    for (let i = 0; i < 9; i += 1) {
      const kind = rng.int(5);
      if (kind === 0) {
        const field = rng.pick(Object.keys(values));
        intents.push({ scope: 'self/probe', d: [{ t: 'card', id: rng.pick(['card0001', 'card0002']), born, f: { [field]: [rng.pick(values[field]), stamp()] } }] });
      } else if (kind === 1) {
        intents.push({ scope: `tree/${board}`, d: [{ t: 'tag', id: rng.pick(['oak', 'ash']), born, life: [rng.pick(['alive', 'dead']), stamp()] }] });
      } else if (kind === 2) {
        intents.push({ scope: `tree/${board}`, d: [{ t: 'link', id: [rng.pick(['oak', 'ash']), rng.pick(['oak', 'ash'])], life: [rng.pick(['alive', 'dead']), stamp()] }] });
      } else if (kind === 3) {
        intents.push({ scope: `self/overlay/${board}`, d: [{ t: 'mark', id: rng.pick(['oak', 'ash']), f: { done: [rng.pick([true, false, null]), stamp()] } }] });
      } else {
        intents.push({ scope: `tree/${board}`, d: [{ t: 'meta', id: 'meta', f: { title: [rng.pick(values.title), stamp()] } }] });
      }
    }
    const lattice = (order) => {
      let state = new ServerState(base);
      for (const index of order) {
        const outcome = admit({ state, registry, product, origin: { kind: 'replica', account: 'A' }, intent: intents[index], serverNow: 10_000 });
        assert.equal(outcome.result.s, 'ok', `seed ${seed}: ${jcs(intents[index])} was refused ${outcome.result.code}`);
        state = outcome.state;
      }
      const out = {};
      for (const [scope, map] of Object.entries(state.rows)) {
        for (const record of Object.values(map)) out[jcs([scope, record.t, record.id])] = latticeOf(record);
      }
      return jcs(out);
    };
    const identity = intents.map((_, index) => index);
    const expected = lattice(identity);
    for (let k = 0; k < 6; k += 1) {
      const order = [...identity];
      for (let i = order.length - 1; i > 0; i -= 1) {
        const j = rng.int(i + 1);
        [order[i], order[j]] = [order[j], order[i]];
      }
      assert.equal(lattice(order), expected, `seed ${seed}, order ${order.join(',')}`);
    }
  }
});

test('§4.3: a delete onto dead = joins, so two deletes and a revive between them land alike in any order', () => {
  const board = 'b_00000001';
  const born = '100:0:r_seed';
  const base = serverState({
    scopes: { 'acct:A/probe': productScope('A'), [`tree:${board}`]: treeScope('A', board) },
    rows: { [`tree:${board}`]: [row({ t: 'tag', id: 'oak', life: ['alive', born], born, seq: 1 })] },
  });
  const tag = (life) => ({ scope: `tree/${board}`, d: [{ t: 'tag', id: 'oak', born, life }] });
  const late = tag(['dead', '202:0:r_aaaaaaaaaaaa']);
  const early = tag(['dead', '200:0:r_bbbbbbbbbbbb']);
  const revive = tag(['alive', '201:0:r_cccccccccccc']);
  const lifeAfter = (order) => {
    let state = new ServerState(base);
    for (const intent of order) state = admit({ state, registry, product, origin: { kind: 'replica', account: 'A' }, intent, serverNow: 10_000 }).state;
    return state.row(`tree:${board}`, 'tag', 'oak').life;
  };
  for (const order of [[early, late, revive], [late, early, revive], [revive, early, late], [early, revive, late]]) {
    assert.deepEqual(lifeAfter(order), ['dead', '202:0:r_aaaaaaaaaaaa']);
  }
});

// No registry keeps a `time` on a keyed type yet, so the probe's day is given one here.
test('§6.4: the times a restore creates and revives a record with are clamped past the skew bound', () => {
  const document = JSON.parse(readFileSync(new URL('../../../probe.registry.json', import.meta.url), 'utf8'));
  document.types.find(({ type }) => type === 'day').fields.wokeAt = { kind: 'time', writer: 'client' };
  const spent = ['2000-01-01', '2000-01-02'].map((id) => ({ t: 'day', id, lifeStamp: '5000:0:srv', seq: 1 }));
  const state = serverState({ scopes: { 'acct:A/probe': productScope('A', { seq: 1 }) }, spent: { 'acct:A/probe': spent } });
  const create = (id, startedAt) => ({ kind: 'createRecord', t: 'run', id, values: { f: { startedAt } } });
  const revive = (id, wokeAt) => ({
    kind: 'field', t: 'day', id, slot: { kind: 'life' }, expected: { kind: 'stamp', stamp: '5000:0:srv' }, before: 'alive', values: { f: { wokeAt } },
  });
  const operations = [create('run00001', 1_300_000), create('run00002', 1_300_001), revive('2000-01-01', 1_300_000), revive('2000-01-02', 1_300_001)];
  const intent = { scope: 'self/probe', cmd: { name: 'probe.restore', args: { expectedEpoch: 'ep-1', operations } } };

  const outcome = admit({
    state: new ServerState(state), registry: new Registry(document), product, origin: { kind: 'replica', account: 'A' }, intent, serverNow: 1_000_000,
  });

  assert.equal(outcome.result.s, 'ok');
  const times = outcome.state.toJSON().rows['acct:A/probe'].map(({ id, f }) => [id, (f.startedAt ?? f.wokeAt)[0]]);
  assert.deepEqual(times.sort(), [['2000-01-01', 1_300_000], ['2000-01-02', 1_000_000], ['run00001', 1_300_000], ['run00002', 1_000_000]]);
});
