// The person's folders on the device's copy (roadmap-service.md §5.5), written from the list's reading: what each write
// answers its surface, the hold of a delete and an ungroup, and the twins the list settles as it is read.

import test from 'node:test';
import assert from 'node:assert/strict';
import { CONSTANTS } from '../../../../../packages/api-contract/sync/reference/core/constants.js';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { until } from '../../../platform/sync/fakes.js';
import { roadmapRegistry } from '../domain/vectors.js';
import { CreateFolder, FileRoadmap } from '../../../../src/products/roadmap/domain/folders.js';
import { CreateRoadmap } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { ReplicaReading } from '../../../../src/products/roadmap/room/ReplicaReading.js';
import { BoundaryFailure } from '../../../../src/products/roadmap/reportFailure.js';

const committed = (outcome) => {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return outcome.result;
};

// The device whose person holds the roadmaps `titles` names, each read whole.
async function device(titles) {
  const a = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
  const trees = [];
  for (const title of titles) trees.push(committed(await a.runner.runAct(new CreateRoadmap(title))).tree);
  for (const tree of trees) for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) a.observe(scope);
  await a.sync();
  return { a, trees };
}

// The person's list as a surface follows it, with what its writes tell, and the list it draws: each folder's name with its
// roadmaps' titles, then the loose ones'.
async function listing(a) {
  const snapshot = { engine: a.engine, ready: true, online: true, error: false };
  const said = [];
  const reading = new ReplicaReading({ treeId: null, timers: a.env.timers, say: (words) => said.push(words), session: { getSnapshot: () => snapshot, subscribe: () => () => {} } });
  await reading.followRoadmaps({ signal: new AbortController().signal, onList: () => {}, onUnread: () => assert.fail('the copy stood') });
  const told = { said, events: [], reports: [] };
  reading.writes.track = (name, props) => told.events.push([name, props]);
  reading.writes.report = (operation, error, tags) => told.reports.push([operation, tags]);
  const drawn = () => {
    const { folders, loose } = reading.groupedList();
    const titles = (rows) => rows.map((row) => row.title).sort();
    return { ...Object.fromEntries(folders.map((folder) => [folder.name, titles(folder.roadmaps)])), loose: titles(loose) };
  };
  return { reading, folders: reading.writes.folders, told, drawn };
}

test('a folder is made with a roadmap in it, renamed, and a roadmap filed and taken out; a refusal comes back to the surface, unsaid', async () => {
  const { a, trees: [sail, row] } = await device(['Sail', 'Row']);
  try {
    const { reading, folders, told, drawn } = await listing(a);
    const made = await folders.create({ name: ' Sea ', roadmap: sail });
    const sea = made.result.folder;
    assert.deepEqual({ made, drawn: drawn() }, { made: { complete: true, result: { folder: sea, was: null }, refusal: null }, drawn: { Sea: ['Sail'], loose: ['Row'] } });

    await folders.change(sea, { name: 'Water' });
    const filed = await folders.file(row, sea);
    const out = await folders.file(sail, null);
    assert.deepEqual({ filed: filed.result, out: out.result, drawn: drawn() }, { filed: null, out: sea, drawn: { Water: ['Row'], loose: ['Sail'] } });

    const taken = await folders.create({ name: 'WATER' });
    a.failNextCommit();
    const failed = await folders.change(sea, { guide: 'Go slowly.' });
    assert.deepEqual({ taken: [taken.complete, taken.refusal.kind, taken.refusal.violation.rule], failed, told }, {
      taken: [false, 'invalid', 'folder.name.taken'],
      failed: { complete: false, result: null, refusal: null },
      told: { said: [], events: [['roadmap_write_refused', { write: 'createFolder', refusal: 'invalid' }]], reports: [['roadmap-replica-write', { write: 'changeFolder' }]] },
    });
    reading.close();
  } finally {
    a.close();
  }
});

test('a delete takes the folder and its roadmaps and an ungroup the folder alone, each taken back whole within its nine seconds and permanent after', async () => {
  const { a, trees: [sail] } = await device(['Sail', 'Row']);
  try {
    const { reading, folders, told, drawn } = await listing(a);
    const { result: { folder: sea } } = await folders.create({ name: 'Sea', roadmap: sail });
    await a.sync();

    const deletion = await folders.delete(sea, [sail]);
    const deleted = { folder: deletion.folder, holds: deletion.releaseAt - a.world.now, drawn: drawn() };
    const restored = { answer: await folders.restore(deletion), drawn: drawn() };
    assert.deepEqual({ deleted, restored }, {
      deleted: { folder: sea, holds: CONSTANTS.HOLD_MS, drawn: { loose: ['Row'] } },
      restored: { answer: true, drawn: { Sea: ['Sail'], loose: ['Row'] } },
    });

    const ungrouping = await folders.ungroup(sea);
    await a.advance(CONSTANTS.HOLD_MS);
    await a.sync();
    assert.deepEqual({ late: await folders.restore(ungrouping), again: await folders.ungroup(sea), drawn: drawn() },
      { late: false, again: null, drawn: { loose: ['Row', 'Sail'] } });

    const { result: { folder: lake } } = await folders.create({ name: 'Lake' });
    a.failNextCommit();
    await assert.rejects(folders.delete(lake, []), BoundaryFailure);
    assert.deepEqual(told, { said: [], events: [], reports: [['roadmap-replica-write', { write: 'deleteFolder' }]] });
    reading.close();
  } finally {
    a.close();
  }
});

test('a roadmap another device moves in while the question stands is not deleted with the folder, and an Undo brings back exactly what went', async () => {
  const { a, trees: [sail, row] } = await device(['Sail', 'Row']);
  const b = await a.device();
  try {
    const { reading, folders, drawn } = await listing(a);
    const { result: { folder: sea } } = await folders.create({ name: 'Sea', roadmap: sail });
    await a.sync();
    await b.sync();

    const named = reading.groupedList().folders[0].roadmaps.map((roadmap) => roadmap.id);
    committed(await b.runner.runAct(new FileRoadmap(row, sea)));
    await b.sync();
    await a.sync();
    const arrived = drawn();
    const deletion = await folders.delete(sea, named);
    const deleted = drawn();
    const restored = { answer: await folders.restore(deletion), drawn: drawn() };
    assert.deepEqual({ arrived, deleted, restored }, {
      arrived: { Sea: ['Row', 'Sail'], loose: [] },
      deleted: { loose: ['Row'] },
      restored: { answer: true, drawn: { Sea: ['Row', 'Sail'], loose: [] } },
    });

    await folders.delete(sea, named);
    await a.advance(CONSTANTS.HOLD_MS);
    await a.sync();
    await b.sync();
    const alive = b.engine.observe(RoadmapScopes.account).getSnapshot().stored.filter((record) => record.life[0] === 'alive');
    assert.deepEqual({ drawn: drawn(), alive: alive.map((record) => record.id) }, { drawn: { loose: ['Row'] }, alive: [row] });
    reading.close();
  } finally {
    b.close();
    a.close();
  }
});

test('folders two devices made under one name read as one, and following the list settles them into the eldest, silently', async () => {
  const { a, trees: [sail] } = await device(['Sail']);
  const b = await a.device();
  try {
    await a.sync();
    const { folder: eldest } = committed(await a.runner.runAct(new CreateFolder('Sea')));
    await a.advance(1000);
    committed(await b.runner.runAct(new CreateFolder('sea', { guide: 'Go slowly.', roadmap: sail })));
    await a.sync();

    const { reading, told } = await listing(a);
    const grouped = () => reading.groupedList().folders.map(({ id, name, guide, roadmaps }) => ({ id, name, guide, roadmaps: roadmaps.map((row) => row.id) }));
    const settled = [{ id: eldest, name: 'Sea', guide: 'Go slowly.', roadmaps: [sail] }];
    await until(() => reading.roadmap().account.folders.twins().length === 0, 1000);
    assert.deepEqual(grouped(), settled);

    await a.advance(CONSTANTS.HOLD_MS);
    await a.sync();
    const alive = a.engine.observe(RoadmapScopes.account).getSnapshot().stored.filter((record) => record.t === 'folder' && record.life[0] === 'alive');
    assert.deepEqual({ grouped: grouped(), alive: alive.map((record) => record.id), told }, { grouped: settled, alive: [eldest], told: { said: [], events: [], reports: [] } });
    reading.close();
  } finally {
    b.close();
    a.close();
  }
});
