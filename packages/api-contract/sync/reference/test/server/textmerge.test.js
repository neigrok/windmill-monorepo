import assert from 'node:assert/strict';
import test from 'node:test';
import { CONSTANTS } from '../../core/constants.js';
import { diff3, editScript, mergeText, splitWords } from '../../server/textmerge.js';
import { Rng } from '../../vectors/fixtures.js';

const WORDS = ['a', 'b', 'c', 'dd', 'e', 'fox'];
const SPACES = [' ', ' ', ' ', '  ', '\n', '\n\n'];

function textOf(rng, length) {
  const parts = [];
  for (let i = 0; i < length; i += 1) parts.push(rng.pick(WORDS), rng.pick(SPACES));
  return parts.join('').slice(0, rng.chance(0.5) ? undefined : -1);
}

// An edit of `base` by word: deletions, replacements and insertions at random places.
function editOf(rng, base, fresh = () => rng.pick(WORDS)) {
  const { words, gaps } = splitWords(base);
  const out = [];
  words.forEach((word, index) => {
    const gap = gaps[index] || rng.pick(SPACES);
    const roll = rng.next();
    if (roll >= 0.1) out.push(gap, roll < 0.2 ? fresh() : word);
    if (rng.chance(0.1)) out.push(rng.pick(SPACES), fresh());
  });
  return rng.chance(0.1) ? '' : out.slice(rng.int(2)).join('');
}

// Every list of up to `length` words over three letters.
function wordLists(length) {
  const longest = length === 0 ? [[]] : wordLists(length - 1);
  return [...longest, ...longest.filter((words) => words.length === length - 1).flatMap((words) => ['a', 'b', 'c'].map((word) => [...words, word]))];
}

function lcs(a, b) {
  const table = Array.from({ length: a.length + 1 }, () => new Array(b.length + 1).fill(0));
  for (let i = a.length - 1; i >= 0; i -= 1) {
    for (let j = b.length - 1; j >= 0; j -= 1) table[i][j] = a[i] === b[j] ? 1 + table[i + 1][j + 1] : Math.max(table[i + 1][j], table[i][j + 1]);
  }
  return table[0][0];
}

const SYMBOL = { keep: 'a', delete: 'b', insert: 'c' };

// Every shortest script, spelled keep a < delete b < insert c, by exhaustive search on tiny inputs.
function allShortest(a, b) {
  const target = a.length + b.length - 2 * lcs(a, b);
  const found = [];
  const walk = (i, j, edits, spelled) => {
    if (edits > target) return;
    if (i === a.length && j === b.length) {
      if (edits === target) found.push(spelled);
      return;
    }
    if (i < a.length) walk(i + 1, j, edits + 1, `${spelled}b`);
    if (j < b.length) walk(i, j + 1, edits + 1, `${spelled}c`);
    if (i < a.length && j < b.length && a[i] === b[j]) walk(i + 1, j + 1, edits, `${spelled}a`);
  };
  walk(0, 0, 0, '');
  return found.sort();
}

test('§6.11: between the common ends the script is the lexicographically least shortest one (keep < delete < insert)', () => {
  const texts = wordLists(4);
  let compared = 0;
  for (const a of texts) {
    for (const b of texts.filter((text) => a.length > 0 && text.length > 0 && a[0] !== text[0] && a.at(-1) !== text.at(-1))) {
      const [least] = allShortest(a, b);
      const changes = [...least].filter((symbol) => symbol !== SYMBOL.keep).length;
      const spelled = (limit) => editScript(a, b, { MERGE_CHANGES: limit }).map((step) => SYMBOL[step.op]).join('');

      assert.equal(spelled(CONSTANTS.MERGE_CHANGES), least, JSON.stringify([a, b]));
      assert.equal(spelled(changes), least, JSON.stringify([a, b]));
      assert.equal(spelled(changes - 1), SYMBOL.delete.repeat(a.length) + SYMBOL.insert.repeat(b.length), JSON.stringify([a, b]));
      compared += 1;
    }
  }
  assert.equal(compared, 6_402);
});

test('an edit script rebuilds both sides, within MERGE_CHANGES and past it', () => {
  const rng = new Rng(612);
  for (let i = 0; i < 400; i += 1) {
    const base = splitWords(textOf(rng, 1 + rng.int(8))).words;
    const side = splitWords(editOf(rng, base.join(' '))).words;
    for (const limits of [undefined, { MERGE_CHANGES: 2 }]) {
      const script = editScript(base, side, limits);
      assert.deepEqual(script.filter((step) => step.op !== 'insert').map((step) => step.word), base);
      assert.deepEqual(script.filter((step) => step.op !== 'delete').map((step) => step.word), side);
    }
  }
});

// What a side's script says: the base positions it keeps, and the run it puts in for each range that gave way.
function readScript(base, side) {
  const kept = new Set();
  const runs = new Map();
  let start = 0;
  let end = 0;
  let run = [];
  for (const { op, word } of [...editScript(base, side), { op: 'keep' }]) {
    if (op === 'insert') run.push(word);
    if (op === 'delete') end += 1;
    if (op !== 'keep') continue;

    if (end > start || run.length > 0) runs.set(`${start}-${end}`, run);
    if (end < base.length) kept.add(end);
    end += 1;
    start = end;
    run = [];
  }
  return { kept, runs };
}

// The runs INV-12 says a merge holds: every one put in, but of two for one range the longer where it begins or ends with the other.
function runsDue(head, mine) {
  return [...new Set([...head.runs.keys(), ...mine.runs.keys()])].flatMap((range) => {
    const runs = [head, mine].flatMap((side) => (side.runs.has(range) ? [side.runs.get(range)] : []));
    const [shorter, longer] = runs.sort((x, y) => x.length - y.length);
    const spelled = (words) => JSON.stringify(words);
    const isShared = longer && [longer.slice(0, shorter.length), longer.slice(longer.length - shorter.length)].map(spelled).includes(spelled(shorter));
    return isShared ? [longer] : runs;
  });
}

function assertMergeKeepsText(baseText, headText, mineText) {
  const [base, headWords, mineWords] = [baseText, headText, mineText].map((text) => splitWords(text).words);
  const head = readScript(base, headWords);
  const mine = readScript(base, mineWords);
  const runs = runsDue(head, mine);
  const standing = base.filter((_, position) => head.kept.has(position) && mine.kept.has(position));

  const merged = splitWords(diff3(baseText, headText, mineText).text).words;
  const said = () => JSON.stringify({ baseText, headText, mineText, merged });
  assert.deepEqual(merged.toSorted(), [...standing, ...runs.flat()].sort(), said());
  for (const run of runs.filter((words) => words.length > 0)) assert.ok(` ${merged.join(' ')} `.includes(` ${run.join(' ')} `), said());
}

test('INV-12: a merge holds each word of every small text as often as both scripts say, and every run whole', () => {
  const texts = wordLists(3).map((words) => words.join(' '));
  for (const base of texts) {
    for (const head of texts) {
      for (const mine of texts) assertMergeKeepsText(base, head, mine);
    }
  }
});

test('INV-12: a merge holds each word of a longer text as often as both scripts say, and every run whole', () => {
  const rng = new Rng(12);
  for (let i = 0; i < 6000; i += 1) {
    const base = textOf(rng, rng.int(24));
    assertMergeKeepsText(base, editOf(rng, base), editOf(rng, base));
  }
});

test('INV-12: a merge holds the words both sides kept, each word one of them put in, and nothing else', () => {
  const rng = new Rng(13);
  for (let i = 0; i < 1500; i += 1) {
    const base = Array.from({ length: rng.int(9) }, (_, index) => `kept${index}`).join(' ');
    let minted = 0;
    const [head, mine] = ['head', 'mine'].map((side) => editOf(rng, base, () => `${side}${(minted += 1)}`));

    const [inBase, inHead, inMine] = [base, head, mine].map((text) => splitWords(text).words);
    const standing = inBase.filter((word) => inHead.includes(word) && inMine.includes(word));
    const put = [...inHead, ...inMine].filter((word) => !inBase.includes(word));
    const merged = splitWords(diff3(base, head, mine).text).words;
    assert.deepEqual(merged.sort(), [...standing, ...put].sort(), JSON.stringify({ base, head, mine }));
  }
});

test('a merge holds runs of 60 000 words without overflowing the stack', () => {
  const mine = 'word '.repeat(60_000).trimEnd();
  assert.deepEqual(diff3('base', 'head', mine), { text: `head\n\n${mine}`, conflict: true });
  assert.deepEqual(diff3('base', `${mine} head`, `${mine} mine`), { text: `${mine} head\n\n${mine} mine`, conflict: true });
  assert.deepEqual(diff3('base', `${mine} head`, mine), { text: `${mine} head`, conflict: false });
});

test('a merge with a side that changed nothing, or with the same change, is the other text to the letter', () => {
  const rng = new Rng(3);
  for (let i = 0; i < 1500; i += 1) {
    const base = textOf(rng, rng.int(7));
    const side = editOf(rng, base);
    assert.deepEqual(diff3(base, side, base), { text: side, conflict: false });
    assert.deepEqual(diff3(base, base, side), { text: side, conflict: false });
    assert.deepEqual(diff3(base, side, side), { text: side, conflict: false });
  }
});

test('§6.11 step 1: a base is the head at its rev, a kept revision or the text it carries', () => {
  const stored = { text: 'x y', rev: 5, merged: false };
  const revisionText = (rev) => (rev === 2 ? 'x' : undefined);
  assert.deepEqual(mergeText({ stored, base: { rev: 9 }, mine: 'z', revisionText }), { refuse: 'base-unknown' });
  assert.deepEqual(mergeText({ stored, base: { rev: 5 }, mine: 'z', revisionText }), { text: 'z', conflict: false, baseText: 'x y' });
  assert.deepEqual(mergeText({ stored, base: { rev: 2 }, mine: 'w x', revisionText }), { text: 'w x y', conflict: false, baseText: 'x' });
  assert.deepEqual(mergeText({ stored, base: { text: 'y' }, mine: 'y z', revisionText }), { text: 'x y z', conflict: false, baseText: 'y' });
});
