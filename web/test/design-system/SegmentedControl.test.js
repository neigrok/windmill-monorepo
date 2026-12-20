import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { browserWith, elementsOf, loadScreen, renderHook, textOf } from '../products/gym/harness.mjs';

const DS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../src/design-system');

const OPTIONS = [
  { value: 'light', label: 'Light', icon: 'sun' },
  { value: 'dark', label: 'Dark', icon: 'moon' },
  { value: 'system', label: 'System', icon: 'monitor' },
];

const radios = (tree) => elementsOf(tree).filter((each) => each.props.role === 'radio');
const group = (tree) => elementsOf(tree).find((each) => each.props.role === 'radiogroup');
const thumb = (tree) => elementsOf(tree).find((each) => each.props.className === 'wm-segmented-thumb');

test('the bar is a radiogroup with one tab stop, on the chosen segment', async (t) => {
  browserWith();
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  const view = renderHook(t, () => SegmentedControl({ label: 'Appearance', options: OPTIONS, value: 'dark', onChange: () => {} }));

  assert.equal(group(view.tree).props['aria-label'], 'Appearance');
  assert.equal(group(view.tree).props['aria-labelledby'], undefined);
  assert.deepEqual(radios(view.tree).map((each) => [textOf(each), each.props['aria-checked'], each.props.tabIndex]), [
    ['Light', false, -1],
    ['Dark', true, 0],
    ['System', false, -1],
  ]);
});

test('named by an element instead, the bar carries aria-labelledby and no aria-label', async (t) => {
  browserWith();
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  const view = renderHook(t, () => SegmentedControl({ labelledBy: 'appearance-label', options: OPTIONS, value: 'dark', onChange: () => {} }));
  assert.equal(group(view.tree).props['aria-labelledby'], 'appearance-label');
  assert.equal(group(view.tree).props['aria-label'], undefined);
});

test('a click and an arrow both name the next choice, and the arrows wrap', async (t) => {
  browserWith();
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  const chosen = [];
  const view = renderHook(t, () => SegmentedControl({ label: 'Appearance', options: OPTIONS, value: 'system', onChange: (next) => chosen.push(next) }));
  const key = (name) => ({ key: name, preventDefault: () => {} });

  radios(view.tree)[0].props.onClick();
  radios(view.tree)[2].props.onKeyDown(key('ArrowRight'));
  radios(view.tree)[0].props.onKeyDown(key('ArrowLeft'));
  radios(view.tree)[2].props.onKeyDown(key('Home'));
  radios(view.tree)[0].props.onKeyDown(key('End'));
  radios(view.tree)[1].props.onKeyDown(key('Tab'));
  assert.deepEqual(chosen, ['light', 'light', 'system', 'light', 'system']);
});

// Each segment as wide as its icon and word, the room a bar is given beyond that shared out, and less than that taken
// from the words: the icons never shrink.
test('a segment hugs its icon and word, and a bar too narrow for its words lets them give way, never the icons', async (t) => {
  browserWith();
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  const view = renderHook(t, () => SegmentedControl({ label: 'Appearance', options: OPTIONS, value: 'system', onChange: () => {} }));
  assert.deepEqual(radios(view.tree).map((each) => elementsOf(each).find((part) => part.props.className === 'wm-segmented-word').props.children),
    ['Light', 'Dark', 'System']);
  const sheet = elementsOf(view.tree).find((each) => each.type === 'style').props.children;
  for (const rule of [
    '.wm-segmented { position: relative; display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, auto); gap: 2px;',
    'box-sizing: border-box; height: 28px; padding: 2px; border: none; border-radius: var(--radius-pill); background: var(--surface-sunken);',
    '.wm-segmented-thumb { position: absolute; top: 2px; left: 0; height: 24px;',
    'background: var(--surface-card); border: 1px solid var(--border-subtle); box-shadow: var(--shadow-xs); }',
    'height: 24px; padding: 0 10px 0 8px;',
    'font-family: inherit; font-size: 13px; font-weight: 400; line-height: 18px;',
    '.wm-segmented-segment svg { flex: none; }',
    '.wm-segmented-word { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }',
    '.wm-segmented-segment:hover { background: var(--surface-hover); color: var(--text-secondary); }',
    '.wm-segmented-segment[aria-checked="true"] { color: var(--text-primary); }',
    '.wm-segmented-segment[aria-checked="true"] svg { color: var(--text-link); }',
    '.wm-segmented-segment:focus-visible { box-shadow: var(--focus-ring); }',
  ]) assert.ok(sheet.includes(rule), rule);
  assert.equal(/#[0-9a-fA-F]{3,6}\b/.test(sheet), false, 'no hard-coded colour');
});

// Segments of three widths, as the words make them: the card stands on the chosen one's box, measured, and slides to the
// next one chosen.
test('the card takes the chosen segment\'s measured box and slides to the next one chosen', async (t) => {
  browserWith();
  globalThis.ResizeObserver = class { observe() {} disconnect() {} };
  t.after(() => { delete globalThis.ResizeObserver; });
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  let value = 'light';
  const view = renderHook(t, () => SegmentedControl({ label: 'Appearance', options: OPTIONS, value, onChange: () => {} }));
  const boxes = [{ offsetLeft: 2, offsetWidth: 68 }, { offsetLeft: 72, offsetWidth: 66 }, { offsetLeft: 140, offsetWidth: 83 }];
  radios(view.tree).forEach((radio, i) => radio.ref(boxes[i]));

  value = 'system';
  view.redraw();

  assert.equal(thumb(view.tree).props['aria-hidden'], 'true');
  assert.deepEqual(thumb(view.tree).props.style, {
    width: '83px',
    transform: 'translateX(140px)',
    transition: 'transform var(--duration-fast) var(--ease-standard), width var(--duration-fast) var(--ease-standard)',
  });
});

test('under reduced motion the card does not slide', async (t) => {
  browserWith();
  globalThis.window.matchMedia = () => ({ matches: true });
  globalThis.ResizeObserver = class { observe() {} disconnect() {} };
  t.after(() => { delete globalThis.ResizeObserver; });
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  let value = 'light';
  const view = renderHook(t, () => SegmentedControl({ label: 'Appearance', options: OPTIONS, value, onChange: () => {} }));
  radios(view.tree).forEach((radio, i) => radio.ref({ offsetLeft: 2 + i * 70, offsetWidth: 68 }));

  value = 'dark';
  view.redraw();

  assert.equal(thumb(view.tree).props.style.transition, 'none');
});

// A value no option carries — a stored choice from an older build, say — checks nothing rather than
// lying about the first segment, and the bar keeps one tab stop so the keyboard can still reach it.
test('a value that matches no option checks no segment and draws no thumb', async (t) => {
  browserWith();
  const { SegmentedControl } = await loadScreen('design-system/forms/SegmentedControl.jsx');
  const view = renderHook(t, () => SegmentedControl({ label: 'Appearance', options: OPTIONS, value: 'sepia', onChange: () => {} }));
  assert.deepEqual(radios(view.tree).map((each) => [each.props['aria-checked'], each.props.tabIndex]), [[false, 0], [false, -1], [false, -1]]);
  assert.equal(thumb(view.tree), undefined);
});

test('the design system exports it, and the three appearance icons are registered', () => {
  assert.ok(fs.readFileSync(path.join(DS, 'index.js'), 'utf8').includes("export { SegmentedControl } from './forms/SegmentedControl.jsx';"));
  const icons = fs.readFileSync(path.join(DS, 'Icon.jsx'), 'utf8');
  for (const name of ['sun: Sun', 'moon: Moon', 'monitor: Monitor']) assert.ok(icons.includes(name), `${name} is not in the Icon registry`);
});
