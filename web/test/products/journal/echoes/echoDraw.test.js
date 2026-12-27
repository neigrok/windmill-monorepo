// An echo as it is drawn at rest, beside its page and on its date line, and opened under it.

import test from 'node:test';
import assert from 'node:assert/strict';
import React from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

import { elementsOf, loadScreen } from '../../gym/harness.mjs';

const { EchoNote } = await loadScreen('products/journal/echoes/EchoNote.jsx');
const { EchoCount, EchoInk } = await loadScreen('products/journal/echoes/PageEchoes.jsx');

const drawn = (element) => renderToStaticMarkup(element);

// The hook's answers as a page asks them, with nothing open and nothing new.
function echoesWith(answers = {}) {
  return {
    openDay: null, hasArrived: () => false, landingsOn: () => 0, ...answers,
  };
}

test('a note at rest is its newest passage and a count of the rest, with nothing to answer', () => {
  const page = {
    day: '2026-08-11',
    matches: [{ day: '2026-05-02', text: 'Older words.' }, { day: '2026-01-19', text: 'Oldest words.' }],
  };
  assert.equal(drawn(React.createElement(EchoNote, { echoes: echoesWith(), page, textRef: { current: null } })), [
    '<aside role="note" class="je-note" aria-label="What you wrote before" style="--je-lines:2">',
    '<div class="je-passage"><p class="je-passage-date"><span>02 MAY · 3 MO</span><span class="je-note-more">1 more</span></p>',
    '<button type="button" class="je-passage-open"><span class="je-passage-text">Older words.</span></button></div>',
    '</aside>',
  ].join(''));
});

test('a passage that says where it came from gives that line the room of one of its own', () => {
  const page = { day: '2026-08-11', matches: [{ day: '2026-05-02', text: 'Older words.', source: 'spoken' }] };
  const html = drawn(React.createElement(EchoNote, { echoes: echoesWith(), page, textRef: { current: null } }));
  assert.match(html, /--je-lines:1"/);
  assert.match(html, /<span class="je-passage-note">from your voice note<\/span>/);
});

test('the count on the date line opens and closes its page, and says which it does', () => {
  const page = {
    day: '2026-08-11',
    matches: [{ day: '2026-05-02', text: 'Older words.' }, { day: '2026-01-19', text: 'Oldest words.' }],
  };
  const pressed = [];
  const actions = { openInk: (day) => pressed.push(`open ${day}`), closeInk: () => pressed.push('close') };

  const closed = EchoCount({ echoes: echoesWith(actions), page });
  const open = EchoCount({ echoes: echoesWith({ ...actions, openDay: '2026-08-11' }), page });
  for (const each of [closed, open]) elementsOf(each).find(({ type }) => type === 'button').props.onClick();

  assert.equal(drawn(closed), '<button type="button" class="je-count" aria-expanded="false" aria-label="2 passages you wrote before">'
    + '<span class="je-count-face" aria-hidden="true">2</span></button>');
  assert.equal(drawn(open), drawn(closed).replace('aria-expanded="false"', 'aria-expanded="true"'));
  assert.deepEqual(pressed, ['open 2026-08-11', 'close']);
});

test('an arrival is drawn as one on the count, and beside the page on the passage or on the count of the rest', () => {
  const older = { day: '2026-05-02', text: 'Older words.' };
  const oldest = { day: '2026-01-19', text: 'Oldest words.' };
  const page = { day: '2026-08-11', matches: [older, oldest] };
  const arrivedWith = (landed) => echoesWith({ landingsOn: () => 1, hasArrived: (day, match) => match === landed });
  const drawnNew = (element) => [...drawn(element).matchAll(/class="([^"]*) je-new"/g)].map(([, name]) => name);
  const note = (landed) => React.createElement(EchoNote, { echoes: arrivedWith(landed), page, textRef: { current: null } });

  assert.deepEqual(drawnNew(React.createElement(EchoCount, { echoes: arrivedWith(oldest), page })), ['je-count']);
  assert.deepEqual(drawnNew(note(older)), ['je-passage']);
  assert.deepEqual(drawnNew(note(oldest)), ['je-note-more']);
});

test('opened under its page an echo gives every passage whole with its two answers', () => {
  const page = {
    day: '2026-08-11',
    matches: [{ day: '2026-05-02', text: 'Older words.', useful: true }, { day: '2025-01-19', text: 'Copied words.', isSelf: false }],
  };
  const answers = (held) => `<span class="je-verdict"><button type="button" class="je-verdict-mark${held ? ' is-held' : ''}" aria-pressed="${held}">Useful</button>`
    + '<button type="button" class="je-verdict-mark">Not useful</button></span>';

  assert.equal(drawn(React.createElement(EchoInk, { echoes: echoesWith(), page })), [
    '<div class="je-ink">',
    '<div class="je-passage"><p class="je-passage-date"><span>02 MAY · 3 MO</span></p>',
    '<button type="button" class="je-passage-open"><span class="je-passage-text">Older words.</span></button>',
    answers(true), '</div>',
    '<div class="je-passage"><p class="je-passage-date"><span>19 JAN · 1 Y 7</span></p>',
    '<button type="button" class="je-passage-open"><span class="je-passage-text">Copied words.</span>',
    '<span class="je-passage-note">something you copied down</span></button>',
    answers(false), '</div></div>',
  ].join(''));
});
