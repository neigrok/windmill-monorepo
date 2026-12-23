// Gym's whole writes are judged alike at version 16 and at version 17 (gym-service.md §3): random histories of the corpus's
// intents, their proposals naming conversations that stand, are gone or have no id a thread could have, admitted side by
// side under the shared composition and gym's own. Every answer, row and digest agrees, and what each composition serves.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { onPullResponse, pullRequest } from '../../client/puller.js';
import { Replica } from '../../client/replica.js';
import { drawn } from '../../client/views.js';
import { steadyTiming } from '../../core/clock.js';
import { CONSTANTS } from '../../core/constants.js';
import { jcs } from '../../core/jcs.js';
import { isAlive } from '../../core/rows.js';
import { admit } from '../../server/admit.js';
import { pull } from '../../server/pull.js';
import { ServerState } from '../../server/state.js';
import { Rng, windmill } from '../../vectors/fixtures.js';
import { gymProduct, gymRailsProduct, gymRailsRegistry } from '../../vectors/gym.js';

// A tenth of the tier's runs: a step admits its intent twice and compares two whole states.
const runs = Math.ceil(Number(process.env.FUZZ_N ?? 400) / 10);
const steps = Number(process.env.FUZZ_STEPS ?? 60);
const first = Number(process.env.FUZZ_SEED ?? 1);
// Version 17 refuses a create that lacks a register before any other rule, so the one case of a set naming no movement is out.
const corpus = JSON.parse(readFileSync(new URL('../../../corpus/gym/admit.json', import.meta.url), 'utf8'))
  .filter(({ name }) => name !== 'a new set naming no movement is refused unknown-exercise').map(({ input }) => input);
const KEY = 'acct:A/gym';
const SERVER = { kind: 'server', account: 'A' };
const THREADS = ['thread000001', 'thread000002', 'thread000003'];
const MALFORMED = ['thread1', 'thread 00001', 't'.repeat(65), 7];
const CONVERSATIONS = [...THREADS, 'thread000404', null, ...MALFORMED];
const PROPOSALS = ['proposal', 'workoutProposal'];

// One step's intent and its origin: a conversation's birth or death, a server write linking a standing proposal to a
// conversation, or a corpus intent, its proposals under ids of their own and linked too.
function written(rng, state, serverNow) {
  const kind = rng.int(10);
  const alive = state.rowsOf(KEY).filter(isAlive);
  const threads = alive.filter((row) => row.t === 'thread');
  const proposals = alive.filter((row) => PROPOSALS.includes(row.t));
  const conversation = rng.pick(CONVERSATIONS);
  const byServer = (delta) => ({ origin: SERVER, intent: { scope: 'self/gym', d: [delta] } });
  if (kind === 0) return byServer({ t: 'thread', id: rng.pick(THREADS), born: null, life: ['alive', null], f: { title: ['How heavy today?', null] } });
  if (kind === 1 && threads.length) {
    const { t, id, born } = rng.pick(threads);
    return byServer({ t, id, born, life: ['dead', null] });
  }
  if (kind <= 3 && proposals.length) {
    const { t, id, born } = rng.pick(proposals);
    return byServer({ t, id, born, f: { threadId: [conversation, null] } });
  }

  const { origin, intent } = structuredClone(rng.pick(corpus));
  for (const delta of intent.d ?? []) {
    if (!PROPOSALS.includes(delta.t) || delta.f === undefined || rng.chance(0.2)) continue;
    delta.id = `${delta.t}${serverNow % 100_000}`;
    delta.f.threadId = [conversation, delta.f.summary?.[1] ?? null];
  }
  return { origin, intent };
}

// What a fresh device of A's pulls and draws of `state` under `registry` and `product`.
function served(state, registry, product, serverNow) {
  const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001', state: 'bound', account: 'A' });
  const request = pullRequest(replica, registry, ['self/gym']);
  const { response } = pull({ state, registry, product, account: 'A', request, serverNow });
  const ctx = { registry, actor: 'r_aaaaaaaaaaaa', deviceNow: serverNow, ended: [], telemetry: [], events: [] };
  onPullResponse(replica, ctx, request, response, steadyTiming(serverNow, serverNow));
  return { response, records: [...drawn(replica, registry, 'self/gym').values()], telemetry: ctx.telemetry };
}

function simulate(seed) {
  const rng = new Rng(seed);
  const seen = { ok: 0, refused: 0, standing: 0, gone: 0, malformed: 0, unlinked: 0 };
  let state = new ServerState(rng.pick(corpus).state);
  let serverNow = 1_760_036_000_000;
  for (let step = 1; step <= steps; step++) {
    serverNow += 1 + rng.int(60_000);
    const { origin, intent } = written(rng, state, serverNow);
    const [sixteen, seventeen] = [[windmill, gymProduct], [gymRailsRegistry, gymRailsProduct]].map(([registry, product]) =>
      admit({ state, registry, product, origin, intent, serverNow, limits: CONSTANTS }));
    assert.equal(jcs(seventeen.result), jcs(sixteen.result), jcs(intent));
    assert.equal(jcs(seventeen.state.toJSON()), jcs(sixteen.state.toJSON()), jcs(intent));

    const linked = (rows) => rows.filter((row) => PROPOSALS.includes(row.t) && typeof row.f?.threadId?.[0] === 'string');
    const before = linked(state.rowsOf(KEY));
    const after = linked(seventeen.state.rowsOf(KEY));
    const isStanding = (row) => seventeen.state.row(KEY, 'thread', row.f.threadId[0]) !== undefined;
    const named = (intent.d ?? []).map((delta) => delta.f?.threadId?.[0]);
    seen[seventeen.result.s] += 1;
    seen.standing += after.filter(isStanding).length;
    seen.gone += after.filter((row) => !isStanding(row)).length;
    seen.malformed += named.filter((id) => MALFORMED.includes(id)).length;
    seen.unlinked += intent.d?.[0]?.t === 'thread' ? before.length - after.length : 0;
    assert.ok(seventeen.result.s === 'refused' || !named.some((id) => MALFORMED.includes(id)), jcs(intent));

    state = seventeen.state;
    if (step % 10 === 0) assert.equal(jcs(served(state, gymRailsRegistry, gymRailsProduct, serverNow)), jcs(served(state, windmill, gymProduct, serverNow)));
  }
  return seen;
}

test(`gym is judged alike at 16 and 17: ${runs} histories of ${steps} writes from seed ${first}`, () => {
  const totals = {};
  for (let seed = first; seed < first + runs; seed++) {
    for (const [event, count] of Object.entries(simulate(seed))) totals[event] = (totals[event] ?? 0) + count;
  }
  if (runs >= 40 && steps >= 60) for (const [event, count] of Object.entries(totals)) assert.ok(count > 0, `gym event missing: ${event}`);
});
