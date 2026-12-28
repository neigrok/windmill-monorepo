import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);
const { roadmapGroups } = await import('../../../../src/products/roadmap/folders/RoadmapGroups.jsx');

test('a list’s rows group by folder: the first row’s leads, the others follow by name with no folder last, and each keeps the list’s order', () => {
  const art = { id: 'f_1', name: 'Art' };
  const water = { id: 'f_2', name: 'Water' };
  const work = { id: 'f_3', name: 'Work' };
  const row = (title, folder) => ({ tree: { title, folder } });
  const read = (groups) => groups.map(({ folder, rows }) => [folder?.name ?? null, rows.map(({ tree }) => tree.title)]);

  assert.deepEqual(read(roadmapGroups([
    row('Learn to sail', water), row('Run a 10k', null), row('Ship the site', work), row('Draw daily', art), row('Learn to row', water),
  ])), [['Water', ['Learn to sail', 'Learn to row']], ['Art', ['Draw daily']], ['Work', ['Ship the site']], [null, ['Run a 10k']]]);
  assert.equal(roadmapGroups([row('Run a 10k', null)]), null);
});
