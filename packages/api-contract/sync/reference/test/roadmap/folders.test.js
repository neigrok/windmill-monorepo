// Roadmap's folders keep the rules of roadmap-service.md §5.5.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { jcs } from '../../core/jcs.js';

const admissions = JSON.parse(readFileSync(new URL('../../../../roadmap/sync/corpus/admit.json', import.meta.url), 'utf8'));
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
