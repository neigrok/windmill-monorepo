// `locate` takes an occurrence index, not an offset: a span indexes the UTF-16 string the browser holds.

import test from 'node:test';
import assert from 'node:assert/strict';

import { arrivals, locate, passageKey, standingPages } from '../../../../src/products/journal/echoes/echoPages.js';

test('locate — a passage that is still in the body comes back as its span', () => {
  assert.deepEqual(locate('slept badly. i like c++ now.', 'i like c++ now.', 0), [13, 28]);
  assert.deepEqual(locate('i like c++ now.', 'i like c++ now.', 0), [0, 15]);
});

test('locate — the hint picks WHICH "i don\'t know." the passage is', () => {
  assert.deepEqual(locate("i don't know. and then i don't know.", "i don't know.", 0), [0, 13]);
  assert.deepEqual(locate("i don't know. and then i don't know.", "i don't know.", 1), [23, 36]);
});

test('locate — no hint, or a hint the server declined to send, is the first occurrence', () => {
  assert.deepEqual(locate("i don't know. and then i don't know.", "i don't know.", undefined), [0, 13]);
  assert.deepEqual(locate("i don't know. and then i don't know.", "i don't know.", -1), [0, 13]);
  assert.deepEqual(locate("i don't know. and then i don't know.", "i don't know.", null), [0, 13]);
});

test('locate — a hint that over-counts falls back to the first occurrence', () => {
  assert.deepEqual(locate("i don't know. and then i don't know.", "i don't know.", 5), [0, 13]);
  assert.deepEqual(locate('i like c++ now.', 'i like c++ now.', 2), [0, 15]);
});

test('locate — text the page no longer holds is not shown, and neither is nothing at all', () => {
  assert.equal(locate('slept badly.', 'i like c++ now.', 0), null);
  assert.equal(locate('', 'i like c++ now.', 0), null);
  assert.equal(locate('slept badly.', '', 0), null);
  assert.equal(locate(undefined, 'i like c++ now.', 0), null);
  assert.equal(locate('slept badly.', undefined, 0), null);
});

test('locate — the span it returns slices the passage back out, accents and emoji included', () => {
  const accented = 'j’étais fatigué. et puis j’étais fatigué encore.';
  const span = locate(accented, 'j’étais fatigué encore.', 0);
  assert.deepEqual(span, [25, 48]);
  assert.equal(accented.slice(span[0], span[1]), 'j’étais fatigué encore.');

  const emoji = 'good day 🌙 and then a bad one 🌙 after it';
  const found = locate(emoji, '🌙', 1);
  assert.deepEqual(found, [31, 33]);
  assert.equal(emoji.slice(found[0], found[1]), '🌙');
});

test('a page keeps the passages its device still holds, less the refused, and leaves with its last', () => {
  const bodies = new Map([['2026-05-02', 'Older words. Older words.'], ['2026-01-19', 'Edited since.']]);
  const kept = { day: '2026-05-02', text: 'Older words.', occurrenceHint: 1 };
  const edited = { day: '2026-01-19', text: 'Words before the edit.' };
  const unheld = { day: '2025-01-01', text: 'A page this device does not hold.' };
  const pages = [
    { day: '2026-08-11', matches: [kept, edited] },
    { day: '2026-08-12', matches: [kept] },
    { day: '2026-08-13', matches: [edited, unheld] },
  ];

  const standing = standingPages(pages, (day) => bodies.get(day) ?? '', new Set([passageKey('2026-08-12', kept)]));

  assert.deepEqual([...standing], [['2026-08-11', { day: '2026-08-11', matches: [kept] }]]);
});

test('an arrival is a passage not known yet beside its page, and one spelled another way in Unicode is known', () => {
  const cafe = { day: '2026-05-02', text: 'the cafe\u0301' };
  const river = { day: '2026-01-19', text: 'the river' };
  const standing = new Map([
    ['2026-08-11', { day: '2026-08-11', matches: [{ ...cafe, text: 'the café' }, river] }],
    ['2026-08-12', { day: '2026-08-12', matches: [river] }],
  ]);
  const known = new Set([passageKey('2026-08-11', cafe)]);

  const landed = arrivals(standing, known);
  assert.deepEqual(landed, {
    passages: [passageKey('2026-08-11', river), passageKey('2026-08-12', river)],
    days: ['2026-08-12', '2026-08-11'],
  });

  assert.equal(arrivals(standing, new Set([...known, ...landed.passages])), null);
});
