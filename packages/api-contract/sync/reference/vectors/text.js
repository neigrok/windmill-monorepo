// text/{tokens,script,diff3,merge}.json: the §6.11 text merge, from tokenization to base resolution.

import { diff3, editScript, mergeText, mergedFlag, splitWords, tokenize } from '../server/textmerge.js';
import { vector } from './fixtures.js';

const TOKENS = [
  ['empty text has no tokens', ''],
  ['a single space', ' '],
  ['one word', 'word'],
  ['words and a space', 'a b'],
  ['runs of whitespace are one token', '  a  \t b  '],
  ['tab, newline, vertical tab, form feed, carriage return', 'a\tb\nc\u000bd\u000ce\rf'],
  ['no-break space is whitespace', 'a b'],
  ['ogham space, en quad..hair space, narrow no-break space', 'a b c d e'],
  ['line and paragraph separators are whitespace', 'a b c'],
  ['medium mathematical space and ideographic space', 'a b　c'],
  ['the byte-order mark is whitespace', 'a﻿b'],
  ['zero-width space is not whitespace', 'a​b'],
  ['next line (U+0085) is not whitespace', 'a\u0085b'],
  ['mongolian vowel separator is not whitespace', 'a᠎b'],
  ['punctuation stays in its word', 'hello, world!'],
];

const SCRIPTS = [
  ['equal texts keep everything', 'a b', 'a b'],
  ['from empty: insert every word', '', 'x y'],
  ['to empty: delete every word', 'x y', ''],
  ['a replacement: the deletion comes first', 'a', 'b'],
  ['a replacement inside a sentence', 'a b c', 'a x c'],
  ['a doubled word: the common beginning is kept, so the insertion follows it', 'a b', 'a a b'],
  ['a doubled word: the common beginning is kept, so the deletion follows it', 'a a b', 'a b'],
  ['a repeated phrase: the kept copy comes first, the new one is appended', 'x y', 'x y x y'],
  ['the common end is kept, not an equal word before it', 'b a', 'a c a'],
  ['between the common ends an equal word is kept as early as it can be', 'p a q', 'r a a s'],
  ['a reorder', 'a b c', 'c b a'],
  ['whitespace is no word: a run that changes width keeps every word', 'a  b', 'a b'],
  ['leading and trailing whitespace are no words', ' a ', 'a'],
  ['a word appended', 'hello world', 'hello world again'],
  ['a word inserted in the middle', 'hello world', 'hello big world'],
  ['one word becomes two', 'x', 'y z'],
];

const DIFF3 = [
  ['nobody changed anything', 'a b c', 'a b c', 'a b c'],
  ['only head changed', 'a b c', 'a x c', 'a b c'],
  ['only mine changed', 'a b c', 'a b c', 'a b y'],
  ['changes far apart both apply', 'one two three four', 'ONE two three four', 'one two three FOUR'],
  ['changes to neighbouring words both apply', 'a b', 'x b', 'a y'],
  ['different changes to one word conflict', 'a b c', 'a x c', 'a y c'],
  ['both sides rewrite the same line', 'Mood: fine', 'Mood: great', 'Mood: tired'],
  ['both put different words in at one point: a conflict', 'a b', 'a x b', 'a y b'],
  ['words put in inside what the other side rewrote: a conflict', 'a b c d', 'a x d', 'a b y c d'],
  ['words put in before what the other side rewrote stand before it', 'a b c', 'a x c', 'a y b c'],
  ['words put in after what the other side rewrote stand after it', 'a b c', 'a x c', 'a b y c'],
  ['head appends while mine prepends', 'middle', 'middle end', 'start middle'],
  ['head takes out words mine wrote among: mine\'s new word alone stays', 'keep this part end', 'keep end', 'keep this PART end'],
  ['mine takes out words head wrote among: head\'s new word alone stays', 'keep this part end', 'keep THIS part end', 'keep end'],
  ['a page deleted by head keeps what mine added to it', 'Had tea. Read.', '', 'Had tea. Read. Went out.'],
  ['a page deleted by mine keeps what head added to it', 'Had tea. Read.', 'Had tea. Read. Went out.', ''],
  ['a page both sides rewrote goes where one of them deleted it', 'Had tea.', '', 'Read.'],
  ['each side takes out another word: nothing is left', 'a b', 'a', 'b'],
  ['the same change on both sides is made once', 'a b c', 'a x c', 'a x c'],
  ['both put the same words in at one point: once', 'a b', 'a x b', 'a x b'],
  ['words the other side put in with more around them are put in once', 'a', 'a b c', 'a b c d'],
  ['words head put in that mine has whole among its own are put in once', 'a d', 'a x y d', 'a w x y z d'],
  ['a run is put in once where the other side has it whole, not where it has a part of it', 'a', 'a b c d', 'a c d e'],
  ['words the other side has at another place are put in at both', 'a b c d', 'x a b c d', 'a b c d x'],
  ['a repeated word both sides put in at different places stays at both', 'a b c', 'a b b c', 'a b c b'],
  ['a write merged again over its own result changes nothing', 'Tea. Dinner.', 'Read. Tea. Dinner. Walk.', 'Tea. Dinner. Walk.'],
  ['head\'s whitespace stands where both changed it', 'a b', 'a  b', 'a\tb'],
  ['mine\'s whitespace stands where head left it', 'a b c', 'a x c', 'a b c\n'],
  ['whitespace mine changed stands beside words head changed elsewhere', 'a b c', 'x b c', 'a b\n\nc'],
  ['whitespace beside a word one side put in is that side\'s', 'a b c', 'a x c', 'a b  c'],
  ['a conflict\'s halves lose the whitespace at the seam', 'p q r', 'p X  r', 'p  Y r'],
  ['a conflict at the end of the text keeps the whitespace after it', 'p q', 'p x ', 'p y '],
  ['neighbours only the merge brought together take the whitespace before the second', 'a b\nc d', 'a c d', 'a b\nd'],
  ['a word that opened its text takes the whitespace after the one before it', 'a b', 'x\na b', 'y b'],
  ['a word put in after one the other side took out is not glued on', 'a b', 'a', 'a b c'],
  ['multi-line journal edits in different paragraphs', 'Walked.\n\nRead a book.', 'Walked far.\n\nRead a book.', 'Walked.\n\nRead a good book.'],
];

const STORED = { text: 'hello world', rev: 7, merged: false };
const REVISIONS = [{ rev: 3, text: 'hello' }];

// MERGE_WORK_CELLS is 2048²: between two texts of 2047 words that share neither end a script takes exactly the
// bound, and one more word takes it over.
const LONG = (first, count, last) => [first, ...Array(count).fill('w'), last].join(' ');
const LONG_BASE = LONG('b', 2045, 'b');
const LONG_HEAD = { text: `${LONG('b', 1000, 'x')} ${LONG('w', 1043, 'b')}`, rev: 9, merged: false };

function merge(name, stored, base, mine, revisions = []) {
  const outcome = mergeText({ stored, base, mine, revisionText: (rev) => revisions.find((revision) => revision.rev === rev)?.text });
  const expect = outcome.refuse
    ? { refuse: outcome.refuse }
    : { text: outcome.text, conflict: outcome.conflict, merged: mergedFlag(stored, outcome), baseText: outcome.baseText };
  return vector(name, { stored, base, mine, revisions }, expect);
}

export function files() {
  return {
    'text/tokens.json': TOKENS.map(([name, text]) => vector(name, { text }, { tokens: tokenize(text) })),
    'text/script.json': SCRIPTS.map(([name, a, b]) => vector(name, { a, b }, { script: editScript(splitWords(a).words, splitWords(b).words).map((step) => [step.op, step.word]) })),
    'text/diff3.json': DIFF3.map(([name, base, head, mine]) => vector(name, { base, head, mine }, diff3(base, head, mine))),
    'text/merge.json': [
      merge('a {rev} equal to the head rev: base is head, so mine wins', STORED, { rev: 7 }, 'hello there'),
      merge('a {rev} found among the revisions merges', STORED, { rev: 3 }, 'hi hello', REVISIONS),
      merge('a {rev} neither head nor kept is base-unknown', STORED, { rev: 2 }, 'hello there', REVISIONS),
      merge('a {text} base merges like a found rev', STORED, { text: 'hello' }, 'hi hello'),
      merge('an empty base, mine going on from the head: mine', { text: 'a b', rev: 4, merged: false }, { text: '' }, 'a b c'),
      merge('an empty base, the head going on from mine: head', { text: 'a b c', rev: 4, merged: false }, { text: '' }, 'a b'),
      merge('an empty base, neither going on from the other: both are put in, a conflict', { text: 'x', rev: 4, merged: false }, { text: '' }, 'y'),
      merge('mine equal to head: head', STORED, { rev: 3 }, 'hello world', REVISIONS),
      merge('base equal to mine: head', STORED, { text: 'hello' }, 'hello'),
      merge('a never-written field takes the first text', { text: '', rev: 0, merged: false }, { text: '' }, 'first'),
      merge('a {rev: 0} on a never-written field is the head', { text: '', rev: 0, merged: false }, { rev: 0 }, 'first'),
      merge('merged resets when the writer saw the head', { text: 'x\n\ny', rev: 9, merged: true }, { rev: 9 }, 'x and y'),
      merge('merged stays while the base is older than the head', { text: 'x\n\ny tail', rev: 9, merged: true }, { text: 'x\n\ny' }, 'START x\n\ny'),
      merge('a conflict sets merged', { text: 'a x c', rev: 9, merged: false }, { text: 'a b c' }, 'a y c'),
      merge('a script of exactly MERGE_WORK_CELLS cells is written word by word', LONG_HEAD, { text: LONG_BASE }, LONG('m', 2045, 'm')),
      merge('past MERGE_WORK_CELLS cells what is between the common ends gives way whole', LONG_HEAD, { text: LONG_BASE }, LONG('m', 2046, 'm')),
      merge('the common beginning and end of a text take no cells', { ...LONG_HEAD, text: LONG('h', 2100, 'b') }, { text: LONG('b', 2100, 'b') }, LONG('b', 2100, 'm')),
    ],
  };
}
