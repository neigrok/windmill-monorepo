// @ts-check

import assert from 'node:assert/strict';
import test from 'node:test';
import { Reader, Views } from '../../../../src/platform/domain-kit/reading.js';
import { registry } from '../../../../src/products/journal/registry.js';
import { JournalRoom, JOURNAL_SCOPE, PageDocument } from '../../../../src/products/journal/domain/page.js';
import { PageEdit } from '../../../../src/products/journal/domain/writing.js';
import { momentOf, viewRecords } from '../../../platform/domain-kit/vectors.js';

/** @param {{ drawn?: any[], complete?: boolean, anonymous?: boolean }} [input] */
function room({ drawn = [], complete = true, anonymous = false } = {}) {
  const { firstRunKnown, holdsWriting, scaleInvitationDue, state, pages } = new JournalRoom(new Reader(Views.ofRecords(registry, {
    drawn: viewRecords(drawn), stored: viewRecords(drawn), firstPullComplete: complete, isAnonymous: anonymous,
  }), JOURNAL_SCOPE, momentOf({ now: 1790812800000 })));
  return { firstRunKnown, holdsWriting, scaleInvitationDue, state: state.fields(),
    pages: pages.map((page) => ({ day: page.day.text, ...page.document.fields() })) };
}

const firstPageKept = { t: 'journalState', id: 'journalState', f: { placeholder: ['retired', '1:0:a'], privacyLine: ['retired', '1:0:a'], firstPage: ['retired', '1:0:a'] } };

test('an unread journal keeps first-run absence unknown', () => {
  const state = { placeholder: 'pending', privacyLine: 'pending', firstPage: 'pending', scales: 'pending' };
  assert.deepEqual(room({ complete: false }), { firstRunKnown: false, holdsWriting: false, scaleInvitationDue: false, state, pages: [] });
  assert.deepEqual(room({ complete: false, anonymous: true }), { firstRunKnown: true, holdsWriting: false, scaleInvitationDue: false, state, pages: [] });
});

test('a day answered without writing keeps its answer, and asks for no scale until a page is written', () => {
  const answered = { t: 'page', id: '2026-10-02', f: { mood: [0, '1:0:a'] } };
  const written = { t: 'page', id: '2026-10-01', f: { source: ['spoken', '1:0:a'] }, x: { body: { text: 'Written words', rev: 1, merged: false } } };
  const state = { placeholder: 'retired', privacyLine: 'retired', firstPage: 'retired', scales: 'pending' };
  const answer = { day: '2026-10-02', body: '', mood: 0, energy: null, source: 'typed' };

  assert.deepEqual(room({ drawn: [firstPageKept, answered] }),
    { firstRunKnown: true, holdsWriting: false, scaleInvitationDue: false, state, pages: [answer] });
  assert.deepEqual(room({ drawn: [firstPageKept, answered, written] }),
    { firstRunKnown: true, holdsWriting: true, scaleInvitationDue: true, state,
      pages: [{ day: '2026-10-01', body: 'Written words', mood: null, energy: null, source: 'spoken' }, answer] });
});

// What the room shows of a save the server refused: its words over the text they were typed over, and its answers, in the page
// as it stands since.
test('the words and answers of a refused save stand in the page that came after it', () => {
  const page = new PageDocument({ body: 'Account words.', mood: 3 });
  const shown = (/** @type {any} */ change, /** @type {any} */ confirmed) => PageEdit.refused(change, confirmed, page).joinedTo(page).fields();

  assert.deepEqual(shown({ f: { mood: [null, '1:0:a'] }, x: { body: { text: 'Early words.', base: { text: '' } } } }, undefined),
    { body: 'Account words.\n\nEarly words.', mood: null, energy: null, source: 'typed' });
  assert.deepEqual(shown({ x: { body: { text: 'Account words. And more.', base: { rev: 4 } } } }, { text: 'Account words.', rev: 4 }),
    { body: 'Account words. And more.', mood: 3, energy: null, source: 'typed' });
  assert.deepEqual(shown({ f: { energy: [9, '1:0:a'] } }, undefined),
    { body: 'Account words.', mood: 3, energy: 9, source: 'typed' });
});
