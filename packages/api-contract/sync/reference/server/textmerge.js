// §6.11 the text merge: the base with both edits carried out, word by word.

import { CONSTANTS } from '../core/constants.js';

const TOKEN = /\s+|\S+/g;

export function tokenize(text) {
  return text.match(TOKEN) ?? [];
}

export function isBlank(text) {
  return text.trim() === '';
}

// A text's words and the whitespace around them: gaps[k] stands before word k, the last one after the last word.
export function splitWords(text) {
  const words = [];
  const gaps = [''];
  for (const token of tokenize(text)) {
    if (isBlank(token)) {
      gaps[gaps.length - 1] = token;
      continue;
    }
    words.push(token);
    gaps.push('');
  }
  return { words, gaps };
}

// The lexicographically least shortest script under keep < delete < insert.
function leastScript(from, to) {
  const n = from.length;
  const m = to.length;
  const rest = Array.from({ length: n + 1 }, () => new Int32Array(m + 1));
  for (let i = n; i >= 0; i -= 1) {
    for (let j = m; j >= 0; j -= 1) {
      if (i === n) rest[i][j] = m - j;
      else if (j === m) rest[i][j] = n - i;
      else if (from[i] === to[j]) rest[i][j] = rest[i + 1][j + 1];
      else rest[i][j] = 1 + Math.min(rest[i + 1][j], rest[i][j + 1]);
    }
  }

  const script = [];
  let i = 0;
  let j = 0;
  while (i < n || j < m) {
    if (i < n && j < m && from[i] === to[j]) {
      script.push({ op: 'keep', word: from[i] });
      i += 1;
      j += 1;
    } else if (i < n && rest[i + 1][j] + 1 === rest[i][j]) {
      script.push({ op: 'delete', word: from[i] });
      i += 1;
    } else {
      script.push({ op: 'insert', word: to[j] });
      j += 1;
    }
  }
  return script;
}

// The common beginning is kept, then the common end; what is between them takes the least script, or past
// MERGE_WORK_CELLS gives way whole.
export function editScript(from, to, limits = CONSTANTS) {
  let start = 0;
  while (start < from.length && start < to.length && from[start] === to[start]) start += 1;

  let fromEnd = from.length;
  let toEnd = to.length;
  while (fromEnd > start && toEnd > start && from[fromEnd - 1] === to[toEnd - 1]) {
    fromEnd -= 1;
    toEnd -= 1;
  }

  const steps = (op, words) => words.map((word) => ({ op, word }));
  const taken = from.slice(start, fromEnd);
  const put = to.slice(start, toEnd);
  const cells = (taken.length + 1) * (put.length + 1);
  const between = cells > limits.MERGE_WORK_CELLS ? [...steps('delete', taken), ...steps('insert', put)] : leastScript(taken, put);
  return [...steps('keep', from.slice(0, start)), ...between, ...steps('keep', from.slice(fromEnd))];
}

// One side's edit of the base. `kept[k]` is the base word its word k stands for, or null where the side put
// the word in; `told` holds the words it put in that the other side's text already has.
class Edit {
  constructor(side, base, text, limits) {
    const { words, gaps } = splitWords(text);
    this.side = side;
    this.base = base;
    this.words = words;
    this.gaps = gaps;
    this.kept = [];
    this.told = new Set();

    let position = 0;
    for (const { op } of editScript(base.words, words, limits)) {
      if (op !== 'delete') this.kept.push(op === 'keep' ? position : null);
      if (op !== 'insert') position += 1;
    }
  }

  // Maximal runs of changes: the base words [start, end) gave way to this side's words [first, last).
  hunks() {
    const hunks = [];
    let start = 0;
    let first = 0;
    const close = (end, last) => {
      if (end > start || last > first) hunks.push({ side: this.side, start, end, first, last });
    };

    this.kept.forEach((position, index) => {
      if (position === null) return;
      close(position, index);
      start = position + 1;
      first = index + 1;
    });
    close(this.base.words.length, this.words.length);
    return hunks;
  }

  // Where this text has `run` whole at the hunk's place, from `first` on, a word of it put in there; or -1.
  findRun(run, hunk, first) {
    const left = this.kept.findLastIndex((position) => position !== null && position < hunk.start);
    const right = this.kept.findIndex((position) => position !== null && position >= hunk.end);
    const last = Math.min(right === -1 ? this.words.length : right, this.words.length - run.length);
    for (let at = Math.max(first, left + 1 - run.length); at <= last; at += 1) {
      const isWhole = run.every((word, k) => word === this.words[at + k] && !this.told.has(at + k));
      if (isWhole && run.some((_, k) => this.kept[at + k] === null)) return at;
    }
    return -1;
  }

  // A run the other text already has is told there, by words that then all count as put in by the other.
  tellOnce(other) {
    let first = 0;
    for (const hunk of this.hunks()) {
      const run = this.words.slice(hunk.first, hunk.last);
      const at = run.length === 0 ? -1 : other.findRun(run, hunk, first);
      if (at === -1) continue;
      for (let k = 0; k < run.length; k += 1) {
        this.told.add(hunk.first + k);
        other.kept[at + k] = null;
      }
      first = at + run.length;
    }
  }

  // The words the hunks put in, each with its index in this text.
  put(hunks) {
    const words = [];
    for (const { first, last } of hunks) {
      for (let index = first; index < last; index += 1) {
        if (!this.told.has(index)) words.push({ word: this.words[index], [this.side]: index });
      }
    }
    return words;
  }
}

// Hunks by their base range, head's first; those that share a base word, lie inside one another or put words in
// at one point contend for one place.
function findPlaces(hunks) {
  const places = [];
  for (const hunk of hunks.sort((x, y) => x.start - y.start || x.end - y.end || (x.side === 'head' ? -1 : 1))) {
    const place = places.at(-1);
    if (place && (hunk.start < place.end || hunk.end === place.start)) {
      place.end = Math.max(place.end, hunk.end);
      place.hunks.push(hunk);
    } else {
      places.push({ start: hunk.start, end: hunk.end, hunks: [hunk] });
    }
  }
  return places;
}

// The whitespace between two neighbours of the result.
function gapBetween(before, after, texts) {
  const between = (name) => (after[name] === before[name] + 1 ? texts[name].gaps[after[name]] : undefined);
  const inHead = between('head');
  const inMine = between('mine');
  if (inHead !== undefined && inMine !== undefined) return inHead === between('base') ? inMine : inHead;
  if (inHead !== undefined || inMine !== undefined) return inHead ?? inMine;

  const preceded = ['head', 'mine'].find((name) => after[name] > 0);
  if (preceded) return texts[preceded].gaps[after[preceded]];
  const followed = ['head', 'mine'].find((name) => before[name] + 1 < texts[name].words.length);
  return texts[followed].gaps[before[followed] + 1];
}

export function diff3(baseText, headText, mineText, limits = CONSTANTS) {
  const base = splitWords(baseText);
  const head = new Edit('head', base, headText, limits);
  const mine = new Edit('mine', base, mineText, limits);
  mine.tellOnce(head);
  head.tellOnce(mine);

  const standing = base.words.map((word, position) => ({ word, base: position }));
  for (const { side, kept } of [head, mine]) {
    kept.forEach((position, index) => {
      if (position !== null) standing[position][side] = index;
    });
  }

  let result = [];
  let position = 0;
  let conflict = false;
  for (const { start, end, hunks } of findPlaces([...head.hunks(), ...mine.hunks()])) {
    const heads = head.put(hunks.filter((hunk) => hunk.side === 'head'));
    const mines = mine.put(hunks.filter((hunk) => hunk.side === 'mine'));
    if (heads.length > 0 && mines.length > 0) {
      mines[0].apart = true;
      conflict = true;
    }
    result = result.concat(standing.slice(position, start), heads, mines);
    position = end;
  }
  result = result.concat(standing.slice(position));

  const chosen = (inBase, inHead, inMine) => (inHead === inBase ? inMine : inHead);
  const parts = [chosen(base.gaps[0], head.gaps[0], mine.gaps[0])];
  result.forEach((word, index) => {
    if (word.apart) parts.push('\n\n');
    else if (index > 0) parts.push(gapBetween(result[index - 1], word, { base, head, mine }));
    parts.push(word.word);
  });
  if (result.length > 0) parts.push(chosen(base.gaps.at(-1), head.gaps.at(-1), mine.gaps.at(-1)));
  return { text: parts.join(''), conflict };
}

// `stored`: {text, rev, merged} of the field ('' at rev 0 when never written). `base`: {rev} or {text}.
// `revisionText(rev)`: a kept superseded head, or undefined. Answers {refuse} or {text, conflict, baseText}.
export function mergeText({ stored, base, mine, revisionText, limits = CONSTANTS }) {
  const kept = () => (base.rev === stored.rev ? stored.text : revisionText(base.rev));
  const baseText = Object.hasOwn(base, 'rev') ? kept() : base.text;
  if (baseText === undefined) return { refuse: 'base-unknown' };
  return { ...diff3(baseText, stored.text, mine, limits), baseText };
}

export function mergedFlag(stored, merge) {
  return merge.conflict || (stored.merged && merge.baseText !== stored.text);
}
