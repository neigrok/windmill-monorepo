import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { elementsOf, renderHook, textOf } from '../../products/gym/harness.mjs';

register('../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { Tooltip } = await import('../../../src/design-system/feedback/Tooltip.jsx');

test('Tooltip preserves its default wrapper and trigger when temporarily disabled', () => {
  const render = (props) => renderToStaticMarkup(React.createElement(Tooltip, { label: 'More', ...props },
    React.createElement('button', { type: 'button' }, 'More')));
  const markup = '<span style="position:relative;display:inline-flex"><button type="button">More</button></span>';
  assert.equal(render({}), markup);
  assert.equal(render({ disabled: false }), markup);
  assert.equal(render({ disabled: true }), markup);
});


test('Tooltip controlled opening uses the shared bubble and end-aligned bottom placement', () => {
  const child = React.createElement('button', { type: 'button' }, 'More');
  const markup = renderToStaticMarkup(React.createElement(Tooltip, {
    label: 'More detail', open: true, side: 'bottom', align: 'end',
  }, child));
  assert.equal(markup, '<span style="position:relative;display:inline-flex"><button type="button">More</button><span role="tooltip" style="position:absolute;top:100%;right:0;margin-top:8px;padding:6px 10px;background:var(--surface-inverse);color:var(--neutral-0);font-family:var(--font-text);font-size:var(--text-xs);font-weight:600;border-radius:var(--radius-mark);white-space:nowrap;box-shadow:var(--shadow-md);animation:wm-fade-in-up var(--duration-fast) var(--ease-soft);z-index:20">More detail</span></span>');
  for (const props of [{ open: false }, { open: true, disabled: true }]) {
    assert.equal(renderToStaticMarkup(React.createElement(Tooltip, { label: 'More detail', ...props }, child)),
      '<span style="position:relative;display:inline-flex"><button type="button">More</button></span>');
  }
});


test('Tooltip keeps its hover behavior by default and controlled opening ignores hover state', (t) => {
  const props = { label: 'More detail', children: React.createElement('button', null, 'More') };
  const view = renderHook(t, () => Tooltip(props));
  const bubbles = () => elementsOf(view.tree).filter((element) => element.props.style?.position === 'absolute').map(textOf);
  assert.deepEqual(bubbles(), []);
  view.tree.props.onMouseEnter();
  assert.deepEqual(bubbles(), ['More detail']);
  view.tree.props.onMouseLeave();
  assert.deepEqual(bubbles(), []);
  props.open = false;
  view.redraw();
  view.tree.props.onMouseEnter();
  assert.deepEqual(bubbles(), []);
  props.open = true;
  view.redraw();
  view.tree.props.onMouseLeave();
  assert.deepEqual(bubbles(), ['More detail']);
});

test('Tooltip names a shortcut after its words, drawn as the Menu marks one on a row', () => {
  const child = React.createElement('button', { type: 'button' }, 'Ask AI');
  const bubble = (keys) => /<span role="tooltip"[^>]*>(.*)<\/span><\/span>$/.exec(renderToStaticMarkup(React.createElement(Tooltip, {
    label: 'Ask AI', keys, open: true, side: 'bottom' }, child)))[1];
  assert.deepEqual(['Meta+K', '/', null].map(bubble), [
    'Ask AI<kbd aria-hidden="true" style="margin-left:8px;font:inherit;opacity:0.7">⌘K</kbd>',
    'Ask AI<kbd aria-hidden="true" style="margin-left:8px;font:inherit;opacity:0.7">/</kbd>',
    'Ask AI',
  ]);
});

test('Tooltip shows on a keyboard focus, not a pointer\'s, and hides on blur and on an Escape that it then keeps from the page', (t) => {
  const props = { label: 'Share roadmap', children: React.createElement('button', null, 'Share') };
  const view = renderHook(t, () => Tooltip(props));
  const bubbles = () => elementsOf(view.tree).filter((element) => element.props.style?.position === 'absolute').map(textOf);
  const focus = (visible) => view.tree.props.onFocus({ target: { matches: (selector) => selector === ':focus-visible' && visible } });
  const escape = () => {
    const pressed = { key: 'Escape', stopped: false, stopPropagation() { this.stopped = true; } };
    view.tree.props.onKeyDown(pressed);
    return pressed.stopped;
  };
  focus(false);
  assert.deepEqual(bubbles(), [], 'a pointer\'s focus shows nothing');
  focus(true);
  assert.deepEqual(bubbles(), ['Share roadmap']);
  view.tree.props.onBlur();
  assert.deepEqual(bubbles(), []);
  focus(true);
  assert.deepEqual([escape(), bubbles()], [true, []], 'Escape hides it and goes no further');
  assert.deepEqual([escape(), bubbles()], [false, []], 'with nothing shown, Escape goes on to the page');
  props.disabled = true;
  view.redraw();
  focus(true);
  assert.deepEqual(bubbles(), [], 'a tooltip set aside stays hidden');
  props.disabled = false;
  props.open = true;
  view.redraw();
  assert.deepEqual([escape(), bubbles()], [false, ['Share roadmap']], 'a tooltip its caller opens is the caller\'s to close');
});
