import test from 'node:test';
import assert from 'node:assert/strict';
import { useGraphSelection } from '../../../../src/products/roadmap/graph/useGraphSelection.js';
import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { renderHook } from '../../gym/harness.mjs';

const sailing = (...steps) => new SkillTree({ id: 'sail', nodes: steps.map((id) => ({ id, label: id, color: 'terracotta', prerequisites: id === 'course' ? [] : ['course'] })) });

test('a step just added stays selected while another change is drawn before it, and leaves once it was drawn and is gone', (t) => {
  const scene = { projectEdge() {}, setSelection() {}, setSelectedSet() {}, setSelectedEdges() {} };
  const selection = renderHook(t, () => useGraphSelection({ current: scene }));
  const selectedAfter = (tree) => {
    selection.tree.follow(tree);
    return [selection.tree.selectedId, [...selection.tree.selectedIds]];
  };
  selection.tree.follow(sailing('course'));
  selection.tree.setSelectedId('knots');

  assert.deepEqual(selectedAfter(sailing('course', 'wind')), ['knots', ['knots']]);
  assert.deepEqual(selectedAfter(sailing('course', 'wind', 'knots')), ['knots', ['knots']]);
  assert.deepEqual(selectedAfter(sailing('course', 'wind')), [null, []]);
  assert.deepEqual(selectedAfter(sailing('course', 'wind', 'knots')), [null, []]);
});
