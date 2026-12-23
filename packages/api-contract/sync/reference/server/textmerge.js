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

// ends[changes][deletes]: the most words the ends of both texts keep by that many changes, that many of them deletes.
function scriptEnds(from, to, limits) {
  const ends = [];
  let fewer = [0];
  for (let changes = 0; changes <= limits.MERGE_CHANGES; changes += 1) {
    const row = new Int32Array(changes + 1);
    for (let deletes = 0; deletes <= changes; deletes += 1) {
      let kept = Math.max(fewer[deletes - 1] ?? 0, fewer[deletes] ?? 0);
      let fromAt = from.length - 1 - kept - deletes;
      let toAt = to.length - 1 - kept - (changes - deletes);
      while (fromAt >= 0 && toAt >= 0 && from[fromAt] === to[toAt]) {
        kept += 1;
        fromAt -= 1;
        toAt -= 1;
      }
      row[deletes] = kept;
    }
    ends.push(row);
    fewer = row;

    const deletes = row.findIndex((kept, among) => kept + among >= from.length && kept + changes - among >= to.length);
    if (deletes !== -1) return { ends, deletes };
  }
  return null;
}

// The lexicographically least shortest script under keep < delete < insert.
function leastScript(from, to, { ends, deletes }) {
  const script = [];
  let changes = ends.length - 1;
  let kept = ends[changes][deletes];
  let fromAt = 0;
  let toAt = 0;
  while (fromAt < from.length || toAt < to.length) {
    if (fromAt < from.length && from[fromAt] === to[toAt]) {
      script.push({ op: 'keep', word: from[fromAt] });
      kept -= 1;
      fromAt += 1;
      toAt += 1;
      continue;
    }

    changes -= 1;
    if (deletes > 0 && ends[changes][deletes - 1] >= kept) {
      script.push({ op: 'delete', word: from[fromAt] });
      deletes -= 1;
      fromAt += 1;
    } else {
      script.push({ op: 'insert', word: to[toAt] });
      toAt += 1;
    }
  }
  return script;
}

// The common beginning is kept, then the common end; between them runs the least script, or all gives way.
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
  const ends = scriptEnds(taken, put, limits);
  const between = ends ? leastScript(taken, put, ends) : [...steps('delete', taken), ...steps('insert', put)];
  return [...steps('keep', from.slice(0, start)), ...between, ...steps('keep', from.slice(fromEnd))];
}

// One side's edit of the base. `kept[k]` is the base word its word k stands for, or null where the side put it in.
class Edit {
  constructor(side, base, text, limits) {
    const { words, gaps } = splitWords(text);
    this.side = side;
    this.base = base;
    this.words = words;
    this.gaps = gaps;
    this.kept = [];

    let position = 0;
    for (const { op } of editScript(base.words, words, limits)) {
      if (op !== 'delete') this.kept.push(op === 'keep' ? position : null);
      if (op !== 'insert') position += 1;
    }
  }

  // Maximal runs of changes: the base words [start, end) gave way to `run`, each word with its index in this text.
  hunks() {
    const hunks = [];
    let start = 0;
    let first = 0;
    const close = (end, last) => {
      const run = this.words.slice(first, last).map((word, k) => ({ word, [this.side]: first + k }));
      if (end > start || last > first) hunks.push({ side: this.side, start, end, run });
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

// The longer of two runs where it begins with the shorter whole, or else ends with it; the shared words are in both texts.
function sharedRun(heads, mines) {
  const [longer, shorter] = heads.length < mines.length ? [mines, heads] : [heads, mines];
  const starts = [0, longer.length - shorter.length];
  const start = starts.find((at) => shorter.every(({ word }, k) => word === longer[at + k].word));
  return start === undefined ? undefined : longer.map((word, k) => ({ ...word, ...shorter[k - start] }));
}

// The words put in at a place: one run for both sides, or head's, then mine's apart from them.
function putIn({ start, end, hunks }) {
  const [heads, mines] = ['head', 'mine'].map((side) => hunks.filter((hunk) => hunk.side === side).flatMap((hunk) => hunk.run));
  const isOneRange = hunks.every((hunk) => hunk.start === start && hunk.end === end);
  const shared = isOneRange ? sharedRun(heads, mines) : undefined;
  if (shared) return shared;

  if (heads.length > 0 && mines.length > 0) mines[0].apart = true;
  return [...heads, ...mines];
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

  const standing = base.words.map((word, position) => ({ word, base: position }));
  for (const { side, kept } of [head, mine]) {
    kept.forEach((position, index) => {
      if (position !== null) standing[position][side] = index;
    });
  }

  let result = [];
  let position = 0;
  for (const place of findPlaces([...head.hunks(), ...mine.hunks()])) {
    result = result.concat(standing.slice(position, place.start), putIn(place));
    position = place.end;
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
  return { text: parts.join(''), conflict: result.some((word) => word.apart === true) };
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
