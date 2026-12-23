// text/{tokens,script,diff3,merge}.json: the §6.11 text merge, from tokenization to base resolution.

import { CONSTANTS } from '../core/constants.js';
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
  ['one run begins with the other: the longer stands for both', 'a', 'a b c', 'a b c d'],
  ['mine\'s run ends with head\'s: mine\'s stands for both', 'a d', 'a x y d', 'a w x y d'],
  ['head\'s run ends with mine\'s: head\'s stands for both', 'a d', 'a w x y d', 'a x y d'],
  ['a run the other only holds inside its own is put in beside it: a conflict', 'a d', 'a x y d', 'a w x y z d'],
  ['runs that share a part of each other are both put in: a conflict', 'a', 'a b c d', 'a c d e'],
  ['a set logged on each device: both stand, though they share a word', 'Squats: 8', 'Squats: 8 5 10', 'Squats: 8 8 5'],
  ['a set logged on each device, the other way round', 'Squats: 8', 'Squats: 8 8 5', 'Squats: 8 5 10'],
  ['a word put in before and after the one the other side wrote stands at both', 'no', 'yes', 'yes no yes'],
  ['a word put in before and after the one the other side wrote, the other way round', 'no', 'yes no yes', 'yes'],
  ['a word put in stands though the other side\'s new sentence has an equal one', 'I will call Ann.', 'Rain all day and I did not sleep.', 'I will not call Ann.'],
  ['a new sentence over a word put in that it has too', 'I will call Ann.', 'I will not call Ann.', 'Rain all day and I did not sleep.'],
  ['a paragraph head moved stands though mine deleted it: a known limit', 'Had tea. Read.', 'Read. Had tea.', ''],
  ['a paragraph mine moved stands though head deleted it: a known limit', 'Had tea. Read.', '', 'Read. Had tea.'],
  ['words the other side has at another place are put in at both', 'a b c d', 'x a b c d', 'a b c d x'],
  ['a repeated word both sides put in at different places stays at both', 'a b c', 'a b b c', 'a b c b'],
  ['a write merged again over its own result changes nothing', 'Tea. Dinner.', 'Read. Tea. Dinner. Walk.', 'Tea. Dinner. Walk.'],
  ['head\'s side of a conflict merged again changes nothing', 'a b c', 'a x\n\ny c', 'a x c'],
  ['mine\'s side of a conflict merged again changes nothing', 'a b c', 'a x\n\ny c', 'a y c'],
  ['a write merged again inside what the other side rewrote stands twice: a known limit', 'a b c d', 'a x\n\ny d', 'a b y c d'],
  ['head\'s whitespace stands where both changed it', 'a b', 'a  b', 'a\tb'],
  ['mine\'s whitespace stands where head left it', 'a b c', 'a x c', 'a b c\n'],
  ['whitespace mine changed stands beside words head changed elsewhere', 'a b c', 'x b c', 'a b\n\nc'],
  ['whitespace beside a word one side put in is that side\'s', 'a b c', 'a x c', 'a b  c'],
  ['a word of a shared run is a neighbour in both texts: head\'s whitespace stands beside it', 'a b', 'a\tx\nb', 'a x y b'],
  ['a run that begins and ends with the other shares its beginning', 'a b', 'a\tx\nb', 'a x y x b'],
  ['a conflict\'s halves lose the whitespace at the seam', 'p q r', 'p X  r', 'p  Y r'],
  ['a conflict at the end of the text keeps the whitespace after it', 'p q', 'p x ', 'p y '],
  ['neighbours only the merge brought together take the whitespace before the second', 'a b\nc d', 'a c d', 'a b\nd'],
  ['a word that opened its text takes the whitespace after the one before it', 'a b', 'x\na b', 'y b'],
  ['a word put in after one the other side took out is not glued on', 'a b', 'a', 'a b c'],
  ['multi-line journal edits in different paragraphs', 'Walked.\n\nRead a book.', 'Walked far.\n\nRead a book.', 'Walked.\n\nRead a good book.'],
];

const STORED = { text: 'hello world', rev: 7, merged: false };
const REVISIONS = [{ rev: 3, text: 'hello' }];

// A head of LONG('i', LONG_COUNT) deletes the 1023 words `d` of LONG_BASE and puts in the rest of MERGE_CHANGES.
const LONG = (word, count) => `${`${word} `.repeat(count)}k ${word}`;
const LONG_BASE = LONG('d', 1022);
const LONG_COUNT = CONSTANTS.MERGE_CHANGES - 1023 - 1;

// A page of more words than MERGE_CHANGES, and the page with its first and last word written anew.
const PAGE = `Dawn. ${'w '.repeat(2_100)}Dusk.`;
const REWRITTEN = PAGE.replace('Dawn.', 'Morning.').replace('Dusk.', 'Night.');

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
      merge('a script of exactly MERGE_CHANGES changes keeps the word between them, so mine takes it out', { text: LONG('i', LONG_COUNT), rev: 9, merged: false }, { text: LONG_BASE }, LONG_BASE.replace('k ', '')),
      merge('past MERGE_CHANGES changes all the words between the common ends give way: a known limit', { text: LONG('i', LONG_COUNT + 1), rev: 9, merged: false }, { text: LONG_BASE }, LONG_BASE.replace('k ', '')),
      merge('a page head deleted stays deleted, however long: mine\'s new words alone stand', { text: '', rev: 9, merged: false }, { text: PAGE }, REWRITTEN),
      merge('a page mine deleted stays deleted, however long: head\'s new words alone stand', { text: REWRITTEN, rev: 9, merged: false }, { text: PAGE }, ''),
    ],
  };
}
