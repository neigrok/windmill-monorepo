import test from 'node:test';
import assert from 'node:assert/strict';

import { renderHook } from '../../gym/harness.mjs';
import { useNoteField } from '../../../../src/products/roadmap/step/useNoteField.js';

test('a field opened again before the device\'s copy shows its save is typed over the words saved, and a save the copy did not take gives the note back', async (t) => {
  let held = 'Buy a rope.';
  const saves = [];
  const kept = [];
  const view = renderHook(t, () => useNoteField(held, (written) => {
    saves.push(written);
    return new Promise((resolve) => kept.push(resolve));
  }));
  const write = (text) => {
    view.tree.open();
    view.tree.write(text);
    const saved = view.tree.save();
    view.tree.close();
    return saved;
  };

  write('Buy a long rope.');
  const shownAtOnce = view.tree.note;
  const refused = write('Buy a long rope and a lamp.');
  const shownBeforeTheAnswer = view.tree.note;
  kept[1](false);
  await refused;
  const shownAfterRefusal = view.tree.note;

  held = 'Buy a long rope.';
  view.redraw();
  view.tree.open();
  held = 'Buy a long rope. Check the weather.';
  view.redraw();
  const untouched = view.tree.changed;

  assert.deepEqual({ saves, shownAtOnce, shownBeforeTheAnswer, shownAfterRefusal, untouched, shown: view.tree.note }, {
    saves: [{ opened: 'Buy a rope.', text: 'Buy a long rope.' }, { opened: 'Buy a long rope.', text: 'Buy a long rope and a lamp.' }],
    shownAtOnce: 'Buy a long rope.', shownBeforeTheAnswer: 'Buy a long rope and a lamp.', shownAfterRefusal: 'Buy a rope.',
    untouched: false, shown: 'Buy a long rope. Check the weather.',
  });
});
