import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { elementsOf, renderHook } from '../../../gym/harness.mjs';

register('../../../../jsxLoader.mjs', import.meta.url);
const { NodeWorkspace } = await import('../../../../../src/products/roadmap/graph/tree/NodeWorkspace.jsx');
const { Checklist } = await import('../../../../../src/products/roadmap/graph/tree/Checklist.jsx');
const { Icon } = await import('../../../../../src/design-system/Icon.jsx');

const note = '**Read** the *wind*\nUse [charts](https://example.test/chart?x=1&y=2) and [email](mailto:coach@example.test).\n\n- Watch <water>\n- [Blocked](javascript:alert)\n\n[Relative](/local) [Data](data:text/html,unsafe) [HTTP](HTTP://example.test)';
const noteMarkup = '<p><strong>Read</strong> the <em>wind</em><br/>Use <a href="https://example.test/chart?x=1&amp;y=2" target="_blank" rel="noopener noreferrer">charts</a> and <a href="mailto:coach@example.test" target="_blank" rel="noopener noreferrer">email</a>.</p>'
  + '<ul><li>Watch &lt;water&gt;</li><li>Blocked</li></ul>'
  + '<p>Relative Data <a href="HTTP://example.test" target="_blank" rel="noopener noreferrer">HTTP</a></p>';
const addMarkup = '<div class="st-ws-add"><button type="button" class="st-ws-add-btn" aria-haspopup="menu" aria-expanded="false">'
  + renderToStaticMarkup(React.createElement(Icon, { name: 'plus', size: 14 }))
  + 'Add to this step</button></div>';

test('the Graph workspace draws its note at rest in the roadmap\'s Markdown inside its controls', () => {
  const markup = renderToStaticMarkup(React.createElement(NodeWorkspace, {
    nodeId: 'wind', workspace: { note: `## Before launch\n${note}\n\n> Check the \`forecast\``, subtasks: [], links: [] }, hue: 'sky',
  }));
  assert.equal(markup, '<div><div class="st-step-heading">Note</div><div class="st-note-body"><div class="md"><h3>Before launch</h3>'
    + noteMarkup + '<blockquote><p>Check the <code>forecast</code></p></blockquote></div></div></div>' + addMarkup);
});

test('a note written in the Graph\'s dock is saved over the note its field opened on, as the field is left and as the dock turns to another step', async (t) => {
  const saves = [];
  let note = 'Buy a rope.';
  const dock = renderHook(t, () => NodeWorkspace({ nodeId: 'wind', workspace: { note, subtasks: [], links: [] }, hue: 'sky',
    onSetNote: async (step, written) => {
      saves.push([step, written]);
      note = written.text;
      return true;
    } }));
  const control = (className) => elementsOf(dock.tree).find((element) => element.props.className === className).props;
  const opens = () => control('st-note-body').onClick({ target: { closest: () => null } });

  opens();
  note = 'Buy a rope. Check the weather.';
  dock.redraw();
  control('st-note-edit').onChange({ target: { value: 'Buy a rope. Call Ann. ' } });
  control('st-note-edit').onBlur();
  dock.redraw();
  opens();
  control('st-note-edit').onBlur();
  opens();
  control('st-note-edit').onChange({ target: { value: 'Buy a rope. Call Ann. Pack.' } });
  dock.unmount();

  assert.deepEqual(saves, [
    ['wind', { opened: 'Buy a rope.', text: 'Buy a rope. Call Ann.' }],
    ['wind', { opened: 'Buy a rope. Call Ann.', text: 'Buy a rope. Call Ann. Pack.' }],
  ]);
});

test('an empty Graph workspace offers its bootstrap', () => {
  assert.equal(renderToStaticMarkup(React.createElement(NodeWorkspace, {
    nodeId: 'wind', workspace: { note: '', subtasks: [], links: [] }, hue: 'sky',
  })), addMarkup);
});

test('the Graph workspace names its list Subtasks, tallies it and offers Add subtask (04.05, 13:6)', () => {
  const icon = (name, size) => renderToStaticMarkup(React.createElement(Icon, { name, size }));
  const markup = renderToStaticMarkup(React.createElement(Checklist, {
    items: [{ id: 'halyard', label: 'Identify the halyard', done: true }, { id: 'sheets', label: 'Name the sheets', done: false }],
    hue: { base: 'var(--kind-sky)', ring: 'var(--kind-sky-ring)' },
  }));
  assert.equal(markup, [
    '<div><div class="st-check-head"><span class="st-step-heading">Subtasks</span><span class="st-check-count">1 of 2</span></div>',
    '<div class="st-check-list" style="--chk-base:var(--kind-sky);--chk-ring:var(--kind-sky-ring)">',
    `<div class="st-check-row"><span class="st-check-box st-check-box--done">${icon('check', 12).replace('stroke="currentColor"', 'stroke="var(--text-on-accent)"')}</span>`,
    '<span class="st-check-label st-check-label--done">Identify the halyard</span>',
    `<button type="button" class="st-check-del" aria-label="Remove subtask">${icon('x', 13)}</button></div>`,
    '<div class="st-check-row"><span class="st-check-box "></span><span class="st-check-label ">Name the sheets</span>',
    `<button type="button" class="st-check-del" aria-label="Remove subtask">${icon('x', 13)}</button></div>`,
    `<button type="button" class="st-check-add">${icon('plus', 13)}Add subtask</button></div></div>`,
  ].join(''));
});
