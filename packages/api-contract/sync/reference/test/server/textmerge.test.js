import assert from 'node:assert/strict';
import test from 'node:test';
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
  const rng = new Rng(611);
  let compared = 0;
  for (let i = 0; i < 900; i += 1) {
    const a = splitWords(textOf(rng, rng.int(6))).words;
    const b = splitWords(textOf(rng, rng.int(6))).words;
    if (a[0] === b[0] || a.at(-1) === b.at(-1)) continue;

    const script = editScript(a, b).map((step) => SYMBOL[step.op]).join('');
    assert.equal(script, allShortest(a, b)[0], JSON.stringify([a, b]));
    compared += 1;
  }
  assert.ok(compared > 400);
});

test('an edit script rebuilds both sides, within MERGE_WORK_CELLS and past it', () => {
  const rng = new Rng(612);
  for (let i = 0; i < 400; i += 1) {
    const base = splitWords(textOf(rng, 1 + rng.int(8))).words;
    const side = splitWords(editOf(rng, base.join(' '))).words;
    for (const limits of [undefined, { MERGE_WORK_CELLS: 6 }]) {
      const script = editScript(base, side, limits);
      assert.deepEqual(script.filter((step) => step.op !== 'insert').map((step) => step.word), base);
      assert.deepEqual(script.filter((step) => step.op !== 'delete').map((step) => step.word), side);
    }
  }
});

// The runs of words a side's script puts in.
function runsOf(base, side) {
  const runs = [[]];
  for (const { op, word } of editScript(splitWords(base).words, splitWords(side).words)) {
    if (op === 'insert') runs.at(-1).push(word);
    if (op === 'keep') runs.push([]);
  }
  return runs.filter((run) => run.length > 0);
}

test('INV-12: every run of words a side put in stands whole in the merge', () => {
  const rng = new Rng(12);
  for (let i = 0; i < 3000; i += 1) {
    const base = textOf(rng, rng.int(9));
    const sides = [editOf(rng, base), editOf(rng, base)];
    const merged = ` ${splitWords(diff3(base, sides[0], sides[1]).text).words.join(' ')} `;
    for (const run of sides.flatMap((side) => runsOf(base, side))) {
      assert.ok(merged.includes(` ${run.join(' ')} `), JSON.stringify({ base, sides, run, merged }));
    }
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
