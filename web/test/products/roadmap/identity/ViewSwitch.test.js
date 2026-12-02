import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { ViewSwitch } = await import('../../../../src/products/roadmap/identity/ViewSwitch.jsx');

function options(props) {
  const html = renderToStaticMarkup(React.createElement(ViewSwitch, { onSwitch: () => {}, ...props }));
  const group = /<div class="([^"]+)" role="radiogroup" aria-label="([^"]+)">/.exec(html);
  const radios = [...html.matchAll(/<button type="button" role="radio" [^>]*aria-label="([^"]+)" aria-checked="(true|false)" tabindex="(-?\d)"/g)]
    .map((match) => `${match[1]} ${match[2]} ${match[3]}`);
  return [`${group[1]} · ${group[2]}`, ...radios];
}

test('ViewSwitch — a radiogroup named View, the view shown checked and its one tab stop, on both bands', () => {
  assert.deepEqual(options({ view: 'board', phone: true }), ['st-view-switch st-view-switch--phone · View', 'Board true 0', 'Graph false -1']);
  assert.deepEqual(options({ view: 'tree' }), ['st-view-switch st-view-switch--wide · View', 'Board false -1', 'Graph true 0']);
});

test('ViewSwitch — from 744px each view names itself beside its glyph, and a phone shows the glyphs alone', () => {
  const words = (props) => [...renderToStaticMarkup(React.createElement(ViewSwitch, { view: 'board', onSwitch: () => {}, ...props }))
    .matchAll(/<\/svg>(.*?)<\/button>/g)].map(([, after]) => after);
  assert.deepEqual(words({}), ['<span aria-hidden="true">Board</span>', '<span aria-hidden="true">Graph</span>']);
  assert.deepEqual(words({ graphUnavailable: true }), ['<span aria-hidden="true">Board</span>', '<span aria-hidden="true">Graph</span>']);
  assert.deepEqual(words({ phone: true }), ['', '']);
});

test('ViewSwitch — choosing the other view switches; choosing the one shown does nothing', () => {
  const chosen = [];
  const group = ViewSwitch({ view: 'board', phone: true, onSwitch: (view) => chosen.push(view) });
  const [board, graph] = group.props.children;
  board.props.onClick();
  graph.props.onClick();
  assert.deepEqual(chosen, ['tree']);
});

test('ViewSwitch — every band wears I.01\'s pair of 16px glyphs: lucide kanban for the Board, the room\'s branching tree for the Graph', async () => {
  const { Kanban } = await import('lucide-react');
  const kanban = renderToStaticMarkup(React.createElement(Kanban, { size: 16, strokeWidth: 1.33333, 'aria-hidden': true }));
  const tree = '<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.33333" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">'
    + '<circle cx="8" cy="3.33333" r="1.66667"></circle><circle cx="4" cy="12" r="1.66667"></circle><circle cx="12" cy="12" r="1.66667"></circle>'
    + '<path d="M8 5V7.33333M8 7.33333L5 10.6667M8 7.33333L11 10.6667"></path></svg>';
  const glyphs = (props) => [...renderToStaticMarkup(React.createElement(ViewSwitch, { view: 'board', onSwitch: () => {}, ...props })).matchAll(/<svg.*?<\/svg>/g)].map(([glyph]) => glyph);
  assert.deepEqual(glyphs({ phone: true }), [kanban, tree]);
  assert.deepEqual(glyphs({}), [kanban, tree]);
});

test('ViewSwitch — unavailable Graph stays in the group with a stable description on phone and wide, and is never chosen', async () => {
  const { GRAPH_UNAVAILABLE, VIEW_SWITCH } = await import('../../../../src/products/roadmap/copy.js');
  for (const phone of [true, false]) {
    const choices = [];
    const presses = [];
    const props = { view: 'board', phone, graphUnavailable: true, onSwitch: (view) => choices.push(view), onGraphUnavailable: () => presses.push('press') };
    const html = renderToStaticMarkup(React.createElement(ViewSwitch, props));
    const reasonId = /aria-describedby="([^"]+)"/.exec(html)[1];
    const ordinary = ViewSwitch({ view: 'board', phone, onSwitch: () => {} });
    const board = renderToStaticMarkup(ordinary.props.children[0]);
    const glyph = /<svg.*?<\/svg>/.exec(renderToStaticMarkup(ordinary.props.children[1]))[0];
    const { CircleAlert } = await import('lucide-react');
    const alert = renderToStaticMarkup(React.createElement(CircleAlert, { size: 20, 'aria-hidden': true }));
    const description = phone
      ? `<span id="${reasonId}" hidden=""><span>${GRAPH_UNAVAILABLE}</span></span>`
      : `<span id="${reasonId}" role="tooltip" class="st-graph-unavailable-reason" hidden="" style="left:16px;top:0">${alert}<span>${GRAPH_UNAVAILABLE}</span></span>`;
    const words = phone ? '' : `<span aria-hidden="true">${VIEW_SWITCH.graph}</span>`;
    assert.equal(html, `<div class="st-view-switch st-view-switch--${phone ? 'phone' : 'wide'}" role="radiogroup" aria-label="${VIEW_SWITCH.group}">${board}<span class="st-graph-unavailable"><button type="button" role="radio" class="st-view-switch-option" aria-label="${VIEW_SWITCH.graph}" aria-checked="false" aria-disabled="true" aria-describedby="${reasonId}" tabindex="-1">${glyph}${words}</button>${description}</span></div>`);
    const offered = ViewSwitch(props).props.children[1];
    offered.props.onPress();
    assert.deepEqual(presses, ['press']);
    assert.deepEqual(choices, []);
  }
});
