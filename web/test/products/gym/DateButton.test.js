import test from 'node:test';
import assert from 'node:assert/strict';

import { browserWith, elementsOf, loadScreen, renderHook } from './harness.mjs';

const fieldOf = (tree) => elementsOf(tree).find((each) => each.type === 'input');
const buttonOf = (tree) => elementsOf(tree).find((each) => each.type === 'button') ?? null;

test('a field cleared to nothing changes no day, and a day it holds is handed on', async (t) => {
  browserWith();
  const { DateButton } = await loadScreen('products/gym/DateButton.jsx');
  const changed = [];
  const view = renderHook(t, () => DateButton({ value: '2026-11-28', max: '2026-12-01', label: 'Date: Sat 28 Nov', onChange: (day) => changed.push(day) }));
  fieldOf(view.tree).props.onChange({ target: { value: '' } });
  fieldOf(view.tree).props.onChange({ target: { value: '2026-11-20' } });
  assert.deepEqual(changed, ['2026-11-20']);
});

test('where the browser cannot open its picker, the field takes the words’ place, named, in the tab order and focused', async (t) => {
  browserWith();
  const { DateButton } = await loadScreen('products/gym/DateButton.jsx');
  const view = renderHook(t, () => DateButton({ value: '2026-12-01', max: '2026-12-01', label: 'Date: Today', onChange: () => {} }));
  const quiet = fieldOf(view.tree);
  assert.deepEqual([quiet.props['aria-hidden'], quiet.props['aria-label'], quiet.props.tabIndex, buttonOf(view.tree).props['aria-label']],
    ['true', undefined, -1, 'Date: Today'], 'behind the words the field is unseen and unnamed');
  // The harness holds no DOM: the field has no picker to open, as a browser without showPicker has none.
  buttonOf(view.tree).props.onClick();
  const shown = fieldOf(view.tree);
  assert.deepEqual([buttonOf(view.tree), shown.props['aria-hidden'], shown.props['aria-label'], shown.props.tabIndex, elementsOf(view.tree)[0].props.className],
    [null, undefined, 'Date: Today', 0, 'gym-date-button is-native']);
});
