// Gym's rails (gym-service.md §6.1): their corpus replays under the rails registry and gym's binding, version 16 answers
// every case of it as version 17 does but a create that lacks a register, and a proposal reads whole whatever became of
// its conversation.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { onPullResponse, pullRequest } from '../../client/puller.js';
import { Replica } from '../../client/replica.js';
import { drawn } from '../../client/views.js';
import { steadyTiming } from '../../core/clock.js';
import { CONSTANTS } from '../../core/constants.js';
import { jcs } from '../../core/jcs.js';
import { admit } from '../../server/admit.js';
import { pull } from '../../server/pull.js';
import { ServerState } from '../../server/state.js';
import { windmill } from '../../vectors/fixtures.js';
import { gymProduct, gymRailsProduct, gymRailsRegistry } from '../../vectors/gym.js';

const load = (url) => JSON.parse(readFileSync(new URL(url, import.meta.url), 'utf8'));
const admissions = load('../../../../gym/sync/corpus/admit.json');
const admitUnder = (registry, product, { input }) => {
  const outcome = admit({ state: new ServerState(input.state), registry, product, origin: input.origin, intent: input.intent,
    serverNow: input.serverNow, limits: CONSTANTS });
  return { result: outcome.result, state: outcome.state.toJSON() };
};

test('gym/sync/corpus/admit.json replays through admit under the rails registry and gym\'s binding', () => {
  for (const sample of admissions) assert.equal(jcs(admitUnder(gymRailsRegistry, gymRailsProduct, sample)), jcs(sample.expect), sample.name);
});

test('every shared gym case runs first on the rails and lands as it does on the shared registry', () => {
  const shared = load('../../../corpus/gym/admit.json');
  assert.equal(jcs(admissions.slice(0, shared.length)), jcs(shared));
});

test('version 16 answers every case of the rails with the same result, rows and digest, but admits a create that lacks a register', () => {
  assert.deepEqual([windmill.version, gymRailsRegistry.version], [16, 17]);
  const differing = admissions.flatMap((sample) => {
    const answered = admitUnder(windmill, gymProduct, sample);
    return jcs(answered) === jcs(sample.expect) ? [] : [[sample.name, answered.result.s]];
  });
  assert.deepEqual(differing, [
    ['a set created without its reps is refused invalid', 'ok'],
    ['a movement created without its pattern is refused invalid', 'ok'],
    ['a routine created without a name is refused invalid', 'ok'],
  ]);
});

test('a proposal whose conversation is gone is pulled and drawn whole, at version 17 as at 16', () => {
  const names = ['a proposal minted in a conversation the account never held is admitted', 'a workout proposal minted in a conversation the account never held is admitted'];
  const served = admissions.filter(({ name }) => names.includes(name)).map(({ input, expect }) => ({ state: expect.state, serverNow: input.serverNow }));
  const readUnder = (registry, product) => served.map(({ state, serverNow }) => {
    const replica = Replica.fresh({ replica: 'rp_00000000000000000000000000000001', state: 'bound', account: 'A' });
    const request = pullRequest(replica, registry, ['self/gym']);
    const { response } = pull({ state: new ServerState(state), registry, product, account: 'A', request, serverNow });

    const ctx = { registry, actor: 'r_aaaaaaaaaaaa', deviceNow: serverNow, ended: [], telemetry: [], events: [] };
    onPullResponse(replica, ctx, request, response, steadyTiming(serverNow, serverNow));
    const records = [...drawn(replica, registry, 'self/gym').values()].filter(({ f }) => f?.threadId !== undefined);
    return { response, records: records.map(({ t, id, f }) => [t, id, f.threadId[0]]) };
  });

  const atSeventeen = readUnder(gymRailsRegistry, gymRailsProduct);
  assert.deepEqual(atSeventeen.map(({ records }) => records), [
    [['proposal', 'proposal003', 'thread000404']],
    [['workoutProposal', 'wproposal02', 'thread000404']],
  ]);
  assert.deepEqual(readUnder(windmill, gymProduct), atSeventeen);
});
