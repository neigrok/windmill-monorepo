import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);
const { Lighting } = await import('../../../../src/products/roadmap/board/lighting.js');
const { SkillTree } = await import('../../../../src/products/roadmap/model/SkillTree.js');
const { Board } = await import('../../../../src/products/roadmap/board/Board.js');

function sailing(completed) {
  const tree = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: [
    { id: 'course', label: 'Choose a course', prerequisites: [] },
    { id: 'wind', label: 'Read the wind', prerequisites: ['course'] },
    { id: 'rig', label: 'Rig the boat', prerequisites: ['course'] },
    { id: 'dock', label: 'Leave the dock', prerequisites: ['wind', 'rig'] },
    { id: 'solo', label: 'Sail solo', prerequisites: ['dock'] },
  ] });
  return new Board(tree, { completed: new Set(completed), completedAt: {} });
}

function lit(lighting) {
  return ['course', 'wind', 'rig', 'dock', 'solo'].filter((id) => lighting.lightOf(id)).map((id) => `${id} ${lighting.lightOf(id)}`);
}

test('Lighting — a step stood on lights the unfinished steps it needs and the ones right after it, and nothing further', () => {
  const lighting = new Lighting(sailing(['course', 'rig']));

  lighting.point('dock');
  assert.deepEqual(lit(lighting), ['wind needed', 'dock here', 'solo after']);

  lighting.point('course');
  assert.deepEqual(lit(lighting), ['course here', 'wind after', 'rig after']);

  lighting.point(null);
  assert.deepEqual(lit(lighting), []);
});

test('Lighting — the latest of pointer and keyboard lights the Board, and one that lets go leaves it to the other', () => {
  const lighting = new Lighting(sailing(['course']));
  let changes = 0;
  lighting.subscribe(() => { changes += 1; });

  lighting.focus('wind');
  lighting.point('solo');
  assert.deepEqual(lit(lighting), ['dock needed', 'solo here']);

  lighting.point('solo');
  assert.equal(changes, 2, 'a pointer that moves within one step says nothing');

  lighting.point(null);
  assert.deepEqual(lit(lighting), ['wind here', 'dock after']);
});

test('Lighting — a changed roadmap relights the step stood on, and a step that left its column goes dark', () => {
  const lighting = new Lighting(sailing(['course']));

  lighting.point('dock');
  lighting.follow(sailing(['course', 'rig']));
  assert.deepEqual(lit(lighting), ['wind needed', 'dock here', 'solo after']);

  lighting.follow(sailing(['course', 'rig', 'wind']));
  assert.deepEqual(lit(lighting), []);
});
