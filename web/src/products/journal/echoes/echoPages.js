// The echoes the canvas may draw, over the account's answer and the words the device holds. The wire carries a passage's
// text and which occurrence it is, never an offset, so a passage is found again in its page or it is not drawn. Pure.

import { locateEcho } from '../domain/echoes.js';

const graphemes = new Intl.Segmenter('und', { granularity: 'grapheme' });

// The span of a passage in `body`, or null where its words are gone.
export function locate(body, text, occurrenceHint) {
  return locateEcho(body, text, occurrenceHint, (value) => graphemes.segment(value));
}

// What a passage is: the page it stands beside, the day it came from and its words, however Unicode spells them.
export function passageKey(day, match) {
  return [day, match.day, match.text.normalize('NFC')].join('\u0000');
}

// The pages with an echo to draw, by day, each with the passages that still stand in `bodyOf(day)` and are none of the
// `refused`, whose keys the reader's "Not useful" gave.
export function standingPages(pages, bodyOf, refused) {
  const standing = new Map();
  for (const { day, matches } of pages) {
    const found = matches.filter((match) => !refused.has(passageKey(day, match))
      && locate(bodyOf(match.day), match.text, match.occurrenceHint) !== null);
    if (found.length > 0) standing.set(day, { day, matches: found });
  }
  return standing;
}

// The passages of `standing` that are none of `known`, or null where every one is: `{ passages, days }`, their keys and the
// days of the pages they stand beside, newest first.
export function arrivals(standing, known) {
  const passages = [];
  const days = [];
  for (const [day, { matches }] of standing) {
    const added = matches.map((match) => passageKey(day, match)).filter((key) => !known.has(key));
    if (added.length === 0) continue;
    passages.push(...added);
    days.push(day);
  }
  return days.length === 0 ? null : { passages, days: days.sort().reverse() };
}
