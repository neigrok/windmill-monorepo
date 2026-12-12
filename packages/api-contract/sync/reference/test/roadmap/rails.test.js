// Roadmap's rails (roadmap-service.md §6.1): their corpus replays under the rails registry and roadmap's binding, every
// shared roadmap case lands there as it lands on the shared composition, and folders keep §5.5's rules.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { CONSTANTS } from '../../core/constants.js';
import { jcs } from '../../core/jcs.js';
import { admit } from '../../server/admit.js';
import { ServerState } from '../../server/state.js';
import { runSteps } from '../../vectors/steps.js';
import { railsRegistry, roadmapProduct, roadmapRegistry } from '../../vectors/roadmap.js';

const load = (url) => JSON.parse(readFileSync(new URL(url, import.meta.url), 'utf8'));
const admissions = load('../../../../roadmap/sync/corpus/admit.json');
const named = (name) => {
  const found = admissions.find((sample) => sample.name === name);
  assert.ok(found, name);
  return found;
};
const R = 't_0000000000000001';
const S = 't_0000000000000002';
const Y = 't_0000000000000004';
const WORK = 'f_0000000000000001';
const NEWF = 'f_00000000000000a1';
const ACCOUNT = 'acct:A/roadmap';
const rowOf = (state, t, id) => state.rows[ACCOUNT].find((row) => row.t === t && row.id === id);
const folderOf = (state, tree) => rowOf(state, 'tree', tree)?.f?.folder?.[0] ?? null;
const admitUnder = (registry, { input }) => admit({ state: new ServerState(input.state), registry, product: roadmapProduct, origin: input.origin, intent: input.intent,
  serverNow: input.serverNow, limits: CONSTANTS });

test('roadmap/sync/corpus/admit.json replays through admit under the rails registry and roadmap\'s binding', () => {
  for (const sample of admissions) {
    const outcome = admitUnder(railsRegistry, sample);
    assert.equal(jcs(outcome.result), jcs(sample.expect.result), sample.name);
    assert.equal(jcs(outcome.state.toJSON()), jcs(sample.expect.state), sample.name);
  }
});

test('roadmap/sync/corpus/client.json replays through the client steps under the rails registry', () => {
  for (const { name, input, expect } of load('../../../../roadmap/sync/corpus/client.json')) {
    const { returns, device, ended, telemetry, events } = runSteps(input, railsRegistry);
    assert.equal(jcs({ returns, device, ended, ...(telemetry.length ? { telemetry } : {}), ...(events.length ? { events } : {}) }), jcs(expect), name);
  }
});

test('every shared roadmap case runs first on the rails and lands as it does on the shared composition', () => {
  const shared = load('../../../corpus/roadmap/admit.json');
  assert.equal(jcs(admissions.slice(0, shared.length)), jcs(shared));
});

test('a folder holds a name and a guide, and admission refuses no colliding name', () => {
  const created = named('a folder is created with its name, its guide unset').expect;
  assert.deepEqual([created.result, rowOf(created.state, 'folder', NEWF).f], [{ s: 'ok', seq: 7 }, { name: ['Reading', '5000:0:r_aaaaaaaaaaaa'] }]);

  const renamed = named('a folder is renamed').expect.state;
  const guided = named('a folder\'s guide is rewritten').expect.state;
  assert.deepEqual([renamed, guided].map((state) => rowOf(state, 'folder', WORK).f), [
    { name: ['Deep work', '5000:0:r_aaaaaaaaaaaa'], guide: ['Weekdays only.', '1800:0:r_aaaaaaaaaaaa'] },
    { name: ['Work', '1800:0:r_aaaaaaaaaaaa'], guide: ['Mornings first.', '5000:0:r_aaaaaaaaaaaa'] },
  ]);

  const colliding = named('a folder whose name equals an alive one\'s after trimming and folding ASCII case is admitted: an offline creation always lands').expect.state;
  assert.deepEqual(colliding.rows[ACCOUNT].filter((row) => row.t === 'folder').map((row) => [row.id, row.life[0], row.f.name[0]]),
    [[WORK, 'alive', 'Work'], [NEWF, 'alive', ' WORK ']]);

  assert.deepEqual(named('a folder named with no characters is refused invalid').expect.result, { s: 'refused', code: 'invalid' });
});

test('only a root takes a folder, and one whose folder is gone still lands', () => {
  assert.equal(folderOf(named('a root moved into a folder is admitted').expect.state, R), WORK);

  const subtree = named('a folder on a subtree is refused not-a-root');
  assert.deepEqual(subtree.expect.result, { s: 'refused', code: 'not-a-root' });
  assert.equal(jcs(subtree.expect.state), jcs(subtree.input.state));

  const dangling = named('a roadmap moved into a folder deleted elsewhere is admitted, and reads as in no folder').expect.state;
  assert.deepEqual([folderOf(dangling, R), rowOf(dangling, 'folder', WORK).life[0]], [WORK, 'dead']);
});

test('a folder\'s death is final and takes exactly the roadmaps the device names in its intent', () => {
  const deleted = named('a folder deleted with the roadmaps the device saw in it kills exactly those, in one intent: a roadmap another device moved in stays, its folder gone').expect.state;
  assert.deepEqual([rowOf(deleted, 'folder', WORK), rowOf(deleted, 'tree', Y).life[0], deleted.scopes[`tree:${Y}`].state, rowOf(deleted, 'tree', R).life[0], folderOf(deleted, R)],
    [{ t: 'folder', id: WORK, life: ['dead', '5000:0:r_aaaaaaaaaaaa'], born: '1800:0:r_aaaaaaaaaaaa', seq: 10, rc: 700, ru: 10000 }, 'dead', 'dead', 'alive', WORK]);

  const ungrouped = named('ungroup kills only the folder: its roadmaps stay, naming the folder gone, and read as in no folder');
  assert.deepEqual([rowOf(ungrouped.expect.state, 'folder', WORK).life[0], rowOf(ungrouped.expect.state, 'tree', Y)], ['dead', rowOf(ungrouped.input.state, 'tree', Y)]);

  assert.deepEqual(named('a deleted folder is not revived: its delete is final').expect.result, { s: 'refused', code: 'id-spent' });
});

test('an Undo of a folder\'s creation or change is the engine\'s restore', () => {
  const uncreated = named('an Undo of a folder\'s creation kills it while nothing has changed it since').expect;
  const unrenamed = named('an Undo of a folder\'s rename writes its earlier name back').expect;
  assert.deepEqual([uncreated, unrenamed].map(({ result }) => result.detail.command), [
    { inverse: { outcomes: [{ index: 0, s: 'applied' }] } },
    { inverse: { outcomes: [{ index: 0, s: 'applied' }] } },
  ]);
  assert.deepEqual([rowOf(uncreated.state, 'folder', NEWF).life, rowOf(unrenamed.state, 'folder', WORK).f], [
    ['dead', '10000:0:srv'],
    { name: ['Work', '10000:0:srv'], guide: ['Weekdays only.', '1800:0:r_aaaaaaaaaaaa'] },
  ]);
});

test('an account holds at most 200 folders', () => {
  assert.deepEqual(named('a 201st folder is refused cap').expect.result, { s: 'refused', code: 'cap', detail: { type: 'folder', cap: 200 } });
});

test('the shared registry declares no folder, so a tree\'s folder is refused invalid there before any rule of the rails', () => {
  const outcomes = ['a root moved into a folder is admitted', 'a folder on a subtree is refused not-a-root'].map((name) => admitUnder(roadmapRegistry, named(name)).result);
  assert.deepEqual(outcomes, [{ s: 'refused', code: 'invalid' }, { s: 'refused', code: 'invalid' }]);
});
