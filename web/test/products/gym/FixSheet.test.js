import test from 'node:test';
import assert from 'node:assert/strict';
import { spellWeightsIn } from '../../../src/products/gym/units.js';
import { browserWith, elementsOf, findByClass, loadScreen, renderHook, textOf } from './harness.mjs';

// Fix set on a phone, opened from a set of the log (WL.5 · 390): the cell it opens on, what it sends, and what it refuses.
async function sheet(t, { cell = {}, note = '', refused = null, exercise = { id: 'overhead-press', name: 'Overhead Press', equipment: 'barbell' } } = {}) {
  browserWith();
  const { FixSheet } = await loadScreen('products/gym/FixSheet.jsx');
  const saved = [];
  const view = renderHook(t, () => FixSheet({
    set: { setId: 'set_3', weightKg: 47.5, reps: 4, hasNote: Boolean(note), same: false, ...cell }, ordinal: 3, movement: 'Overhead Press', day: 'Sat 28 Nov',
    exercise, note, onSave: async (changes) => { saved.push(changes); return refused; }, onDelete() {}, onClose() {},
  }), { live: true });
  const field = (name) => elementsOf(view.tree).find((each) => each.type === 'input' && each.props.name === name);
  const type = (name, value) => field(name).props.onChange({ target: { value } });
  const submit = () => elementsOf(view.tree).find((each) => each.type === 'form').props.onSubmit({ preventDefault() {} });
  return { saved, tree: () => view.tree, field, type, submit, refusal: () => findByClass(view.tree, 'gym-fix-sheet-refusal').map(textOf) };
}

test('Fix set types its load in kilograms with the movement’s basis, and says what it reads in pounds', async (t) => {
  const kilograms = await sheet(t);
  assert.equal(kilograms.field('weightKg').props['aria-label'], 'Load in kg total');
  assert.equal(kilograms.field('weightKg').props.value, '47.5');
  assert.deepEqual(findByClass(kilograms.tree(), 'gym-fix-sheet-also'), []);
  spellWeightsIn('lb');
  try {
    const pounds = await sheet(t);
    assert.equal(pounds.field('weightKg').props.value, '47.5', 'the field is kilograms whatever the account reads');
    assert.deepEqual(findByClass(pounds.tree(), 'gym-fix-sheet-also').map(textOf), ['reads 104.7 lb in your log']);
  } finally { spellWeightsIn('kg'); }
});

test('Fix set sends what changed of load, reps and note and nothing else, so a stored rating stays as it is', async (t) => {
  const untouched = await sheet(t, { cell: { rpe: 8.5 }, note: 'felt heavy' });
  await untouched.submit();
  assert.deepEqual(untouched.saved, [{}]);
  const changed = await sheet(t, { cell: { rpe: 8.5 }, note: 'felt heavy' });
  changed.type('weightKg', '50');
  changed.type('reps', '5');
  changed.type('note', '');
  await changed.submit();
  assert.deepEqual(changed.saved, [{ weightKg: 50, reps: 5, note: '' }]);
});

test('Fix set refuses a note the log cannot hold, keeps the text and saves nothing until it is corrected', async (t) => {
  const view = await sheet(t);
  for (const [text, reason] of [['\0', 'Remove the unsupported character from this set note.'], ['é'.repeat(2001), 'A set note runs to 4000 bytes.']]) {
    view.type('note', text);
    await view.submit();
    assert.equal(view.field('note').props.value, text);
    assert.deepEqual(view.refusal(), [reason]);
    assert.deepEqual(view.saved, []);
  }
  view.type('note', 'paused');
  await view.submit();
  assert.deepEqual(view.saved, [{ note: 'paused' }]);
});

test('Fix set draws a refused load under its fields, the field marked and the typed text kept', async (t) => {
  const view = await sheet(t, { refused: 'Enter 0 or more, or cancel to keep 47.5' });
  view.type('weightKg', '-10');
  await view.submit();
  assert.deepEqual(view.saved, [{ weightKg: -10 }]);
  assert.equal(view.field('weightKg').props.value, '-10');
  assert.equal(view.field('weightKg').props['aria-invalid'], true);
  assert.equal(view.field('weightKg').props['aria-describedby'], 'gym-fix-sheet-refusal');
  assert.deepEqual(view.refusal(), ['Enter 0 or more, or cancel to keep 47.5']);
});
