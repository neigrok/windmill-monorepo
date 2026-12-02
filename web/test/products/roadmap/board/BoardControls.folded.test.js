import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { FindStep } = await import('../../../../src/products/roadmap/board/BoardControls.jsx');
const { BoardQuery } = await import('../../../../src/products/roadmap/board/Board.js');

const render = (props) => renderToStaticMarkup(React.createElement(FindStep, { query: new BoardQuery(), onQuery: () => {}, ...props }))
  .replace(/<svg[^>]*>.*?<\/svg>/g, '<svg/>');

// Where the room shows tooltips, Find names itself and its key in one; a phone's field has none.
const named = (control) => `<span style="position:relative;display:inline-flex">${control}</span>`;

test('FindStep folded: an empty query renders the named 44px trigger', () => {
  const trigger = '<button type="button" class="st-board-find-toggle" aria-label="Find a step" aria-keyshortcuts="/"><svg/></button>';
  assert.equal(render({ folded: true }), named(trigger));
  assert.equal(render({ folded: true, tooltip: false }), trigger);
});

test('FindStep folded: an active query retains the ordinary field markup', () => {
  const query = new BoardQuery().searchingFor('sail');
  assert.equal(render({ query, folded: true }), render({ query }));
});

test('FindStep default: the wide field draws no key of its own, and the phone field keeps its markup', () => {
  assert.equal(render(), named('<div class="st-board-find st-board-find--wide "><svg/><input class="st-board-find-input" type="search" placeholder="Find a step" aria-label="Find a step" aria-keyshortcuts="/" enterKeyHint="search" autoComplete="off" spellcheck="false" value=""/></div>'));
  assert.equal(render({ phone: true }), '<div class="st-board-find st-board-find--phone "><svg/><input class="st-board-find-input" type="search" placeholder="Find a step" aria-label="Find a step" aria-keyshortcuts="/" enterKeyHint="search" autoComplete="off" spellcheck="false" value=""/></div>');
});
