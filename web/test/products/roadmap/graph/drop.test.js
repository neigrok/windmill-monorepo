// A step dragged along its parent's arc, from the pointer to the drawing: the scene plans the slot it shows, the graph hands the
// drop on, the action decides over the device's copy, and the graph draws the steps in their order again.

import test from 'node:test';
import assert from 'node:assert/strict';
import { SkillTree } from '../../../../src/products/roadmap/model/SkillTree.js';
import { useGraphEditing } from '../../../../src/products/roadmap/graph/useGraphEditing.js';
import { reorderPlan } from '../../../../src/products/roadmap/scene/input/reorderGeometry.js';
import { renderHook } from '../../gym/harness.mjs';
import { runAction } from '../domain/vectors.js';

const TREE = 't_0000000000000001';

// The steps under one parent as the graph draws them.
const treeOf = (steps) => new SkillTree({ id: TREE, title: 'Sail', nodes: [{ id: 'parent', label: 'Parent', prerequisites: [] },
  ...steps.map(({ id, key, born }) => ({ id, label: id, prerequisites: ['parent'], order: key, createdAt: { ms: born, counter: 0, actor: 'r_aaaaaaaaaaaa' } }))] });
const drawnIds = (steps) => [...treeOf(steps).trunk.trunkChildrenOf('parent')];

// The key each step holds once the graph's gesture is written, and whether it wrote.
function written(steps, { id, below, siblings }) {
  const drawn = steps.map(({ id, key, born }) => {
    const stamp = `${born}:0:r_aaaaaaaaaaaa`;
    return { t: 'node', id, seq: 1, born: stamp, life: ['alive', stamp], f: { label: [id, stamp], ord: [key, stamp] } };
  });
  const { decision } = runAction({ name: 'a drop', input: { action: 'MoveStep', input: { tree: TREE, step: id, below, siblings },
    scopes: { [`tree/${TREE}`]: { drawn } }, now: 1800000000000, offsetSeconds: 0 }, expect: {} });
  if (decision.unchanged) return { wrote: false, steps };

  const [{ f: { ord } }] = decision.write.segments[0].gesture.changes;
  return { wrote: true, steps: steps.map((step) => (step.id === id ? { ...step, key: ord } : step)) };
}

const orders = (list) => (list.length < 2 ? [list] : list.flatMap((each, index) => orders(list.toSpliced(index, 1)).map((rest) => [each, ...rest])));

// Every list of two to four steps, their keys from two values and their births in every order.
const lists = [2, 3, 4].flatMap((size) => {
  const ids = ['a', 'b', 'c', 'd'].slice(0, size);
  const keys = Array.from({ length: 2 ** size }, (_, bits) => ids.map((_, index) => (bits & (1 << index) ? 'a1' : 'a0')));
  return keys.flatMap((held) => orders(ids.map((_, index) => 1000 * (index + 1)))
    .map((births) => ids.map((id, index) => ({ id, key: held[index], born: births[index] }))));
});

test('a step dropped into a slot the graph shows is drawn in that slot, and one dropped where it stands writes nothing', (t) => {
  let gesture = null;
  const treeRef = { current: null };
  const refs = { current: null };
  const editing = renderHook(t, () => useGraphEditing({
    room: { sessionRef: { current: { dispatch: (dropped) => { gesture = dropped; return null; } } }, projectionRef: refs, sceneRef: refs, treeRef, standingTreeRef: refs },
    legendRef: refs, desktopEditorRef: refs, selection: {}, emit() {}, showToast() {},
  }));

  const wrong = [];
  let drops = 0;
  for (const steps of lists) {
    treeRef.current = treeOf(steps);
    const before = drawnIds(steps);
    const angles = new Map(before.map((id, index) => [id, 0.2 * (index + 1)]));

    for (const dragged of before) {
      const siblings = editing.tree.reorderContext(dragged).siblings.filter(({ id }) => id !== dragged)
        .map((sibling) => ({ ...sibling, x: Math.cos(angles.get(sibling.id)), y: Math.sin(angles.get(sibling.id)) }));
      const seats = siblings.map(({ id }) => angles.get(id));
      const pointers = [seats[0] - 0.1, ...seats.slice(1).map((seat, index) => (seats[index] + seat) / 2), seats.at(-1) + 0.1];

      // Between two steps of one key no slot is shown: it stands past them (reorderGeometry.test.js).
      for (const angle of pointers) {
        const slot = reorderPlan(siblings, { x: Math.cos(angle), y: Math.sin(angle) }, { homeAngle: angles.get(dragged) });
        editing.tree.handleSetNodeOrder(dragged, slot.key);
        const after = written(steps, gesture);

        const shown = siblings.map(({ id }) => id).toSpliced(slot.index, 0, dragged);
        const drawn = drawnIds(after.steps);
        const isMove = before.join() !== shown.join();
        if (drawn.join() !== shown.join() || after.wrote !== isMove) {
          wrong.push({ steps: before.map((id) => `${id} ${steps.find((step) => step.id === id).key}`), dragged, shown, drawn, wrote: after.wrote });
        }
        drops += 1;
      }
    }
  }
  assert.deepEqual({ drops, wrong: wrong.length, first: wrong[0] }, { drops: 6608, wrong: 0, first: undefined });
});
