// @ts-check
// The text merge (engine §6.11): the base with both edits carried out, word by word.

/** @typedef {{ words: string[], gaps: string[] }} SplitText `gaps[k]` is the whitespace before word `k`, the last gap the one after the last word */
/** @typedef {{ op: 'keep' | 'delete' | 'insert', word: string }} Step */
/** @typedef {'head' | 'mine'} Side */
/** @typedef {{ word: string, base?: number, head?: number, mine?: number, apart?: boolean }} Placed a word, with its index in each text that holds it */
/** @typedef {{ side: Side, start: number, end: number, run: Placed[] }} Hunk */

const TOKEN = /\s+|\S+/g;
// The most words a script changes, deletes and inserts together; past it one text gives way to the other whole.
const MERGE_CHANGES = 2048;

/**
 * @param {string} text
 * @returns {SplitText}
 */
function splitWords(text) {
  /** @type {string[]} */
  const words = [];
  const gaps = [''];
  for (const token of text.match(TOKEN) ?? []) {
    if (token.trim() === '') {
      gaps[gaps.length - 1] = token;
      continue;
    }
    words.push(token);
    gaps.push('');
  }
  return { words, gaps };
}

// ends[changes][deletes]: the most words the ends of both texts keep by that many changes, that many of them deletes.
/**
 * @param {string[]} from
 * @param {string[]} to
 * @returns {{ ends: Int32Array[], deletes: number } | null}
 */
function scriptEnds(from, to) {
  /** @type {Int32Array[]} */
  const ends = [];
  let fewer = Int32Array.of(0);
  for (let changes = 0; changes <= MERGE_CHANGES; changes += 1) {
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
/**
 * @param {string[]} from
 * @param {string[]} to
 * @param {{ ends: Int32Array[], deletes: number }} found
 * @returns {Step[]}
 */
function leastScript(from, to, { ends, deletes }) {
  /** @type {Step[]} */
  const script = [];
  const keptBy = (/** @type {number} */ changes, /** @type {number} */ among) => ends[changes]?.[among] ?? -1;
  let changes = ends.length - 1;
  let kept = keptBy(changes, deletes);
  let fromAt = 0;
  let toAt = 0;
  while (fromAt < from.length || toAt < to.length) {
    const old = from[fromAt];
    const put = to[toAt];
    if (old !== undefined && old === put) {
      script.push({ op: 'keep', word: old });
      kept -= 1;
      fromAt += 1;
      toAt += 1;
      continue;
    }

    changes -= 1;
    if (old !== undefined && deletes > 0 && keptBy(changes, deletes - 1) >= kept) {
      script.push({ op: 'delete', word: old });
      deletes -= 1;
      fromAt += 1;
    } else {
      script.push({ op: 'insert', word: /** @type {string} */ (put) });
      toAt += 1;
    }
  }
  return script;
}

// The common beginning is kept, then the common end; between them runs the least script, or all gives way.
/**
 * @param {string[]} from
 * @param {string[]} to
 * @returns {Step[]}
 */
function editScript(from, to) {
  let start = 0;
  while (start < from.length && start < to.length && from[start] === to[start]) start += 1;

  let fromEnd = from.length;
  let toEnd = to.length;
  while (fromEnd > start && toEnd > start && from[fromEnd - 1] === to[toEnd - 1]) {
    fromEnd -= 1;
    toEnd -= 1;
  }

  const steps = (/** @type {Step['op']} */ op, /** @type {string[]} */ words) => words.map((word) => ({ op, word }));
  const taken = from.slice(start, fromEnd);
  const put = to.slice(start, toEnd);
  const ends = scriptEnds(taken, put);
  const changed = ends ? leastScript(taken, put, ends) : [...steps('delete', taken), ...steps('insert', put)];
  return [...steps('keep', from.slice(0, start)), ...changed, ...steps('keep', from.slice(fromEnd))];
}

// One side's edit of the base. `kept[k]` is the base word its word k stands for, or null where the side put it in.
class Edit {
  /**
   * @param {Side} side
   * @param {SplitText} base
   * @param {string} text
   */
  constructor(side, base, text) {
    const { words, gaps } = splitWords(text);
    this.side = side;
    this.base = base;
    this.words = words;
    this.gaps = gaps;
    /** @type {(number | null)[]} */
    this.kept = [];

    let position = 0;
    for (const { op } of editScript(base.words, words)) {
      if (op !== 'delete') this.kept.push(op === 'keep' ? position : null);
      if (op !== 'insert') position += 1;
    }
  }

  // Maximal runs of changes: the base words [start, end) gave way to `run`, each word with its index in this text.
  hunks() {
    /** @type {Hunk[]} */
    const hunks = [];
    let start = 0;
    let first = 0;
    const close = (/** @type {number} */ end, /** @type {number} */ last) => {
      const run = this.words.slice(first, last).map((word, k) => (this.side === 'head' ? { word, head: first + k } : { word, mine: first + k }));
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
/** @param {Hunk[]} hunks */
function findPlaces(hunks) {
  /** @type {{ start: number, end: number, hunks: Hunk[] }[]} */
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
/**
 * @param {Placed[]} heads
 * @param {Placed[]} mines
 * @returns {Placed[] | null}
 */
function sharedRun(heads, mines) {
  const [longer, shorter] = heads.length < mines.length ? [mines, heads] : [heads, mines];
  const starts = [0, longer.length - shorter.length];
  const start = starts.find((at) => shorter.every(({ word }, k) => word === longer[at + k]?.word));
  return start === undefined ? null : longer.map((word, k) => ({ ...word, ...shorter[k - start] }));
}

// The words put in at a place: one run for both sides, or head's, then mine's apart from them.
/**
 * @param {{ start: number, end: number, hunks: Hunk[] }} place
 * @returns {Placed[]}
 */
function putIn({ start, end, hunks }) {
  const heads = hunks.filter((hunk) => hunk.side === 'head').flatMap((hunk) => hunk.run);
  const mines = hunks.filter((hunk) => hunk.side === 'mine').flatMap((hunk) => hunk.run);
  const isOneRange = hunks.every((hunk) => hunk.start === start && hunk.end === end);
  const shared = isOneRange ? sharedRun(heads, mines) : null;
  if (shared) return shared;

  const apart = heads.length > 0;
  return [...heads, ...mines.map((word, index) => (apart && index === 0 ? { ...word, apart } : word))];
}

// The whitespace between two neighbours of the result.
/**
 * @param {Placed} before
 * @param {Placed} after
 * @param {{ base: SplitText, head: SplitText, mine: SplitText }} texts
 */
function gapBetween(before, after, texts) {
  const between = (/** @type {'base' | Side} */ name) => {
    const at = after[name];
    return at !== undefined && at - 1 === before[name] ? texts[name].gaps[at] : undefined;
  };
  const inHead = between('head');
  const inMine = between('mine');
  if (inHead !== undefined && inMine !== undefined) return inHead === between('base') ? inMine : inHead;
  if (inHead !== undefined || inMine !== undefined) return inHead ?? inMine;

  const sides = /** @type {const} */ (['head', 'mine']);
  for (const name of sides) {
    const at = after[name] ?? 0;
    if (at > 0) return texts[name].gaps[at];
  }
  for (const name of sides) {
    const at = before[name];
    if (at !== undefined && at + 1 < texts[name].words.length) return texts[name].gaps[at + 1];
  }
  throw new Error('two neighbours of a merge that no text sets apart');
}

/**
 * @param {string} baseText
 * @param {string} headText
 * @param {string} mineText
 * @returns {{ text: string, conflict: boolean }}
 */
export function diff3(baseText, headText, mineText) {
  const base = splitWords(baseText);
  const head = new Edit('head', base, headText);
  const mine = new Edit('mine', base, mineText);

  /** @type {Placed[]} */
  const standing = base.words.map((word, position) => ({ word, base: position }));
  for (const { side, kept } of [head, mine]) {
    kept.forEach((position, index) => {
      const word = position === null ? undefined : standing[position];
      if (word) word[side] = index;
    });
  }

  /** @type {Placed[]} */
  let result = [];
  let position = 0;
  for (const place of findPlaces([...head.hunks(), ...mine.hunks()])) {
    result = result.concat(standing.slice(position, place.start), putIn(place));
    position = place.end;
  }
  result = result.concat(standing.slice(position));

  const chosen = (/** @type {number} */ at) => {
    const inHead = head.gaps.at(at);
    return inHead === base.gaps.at(at) ? mine.gaps.at(at) : inHead;
  };
  const parts = [chosen(0)];
  result.forEach((word, index) => {
    const before = result[index - 1];
    if (word.apart) parts.push('\n\n');
    else if (before) parts.push(gapBetween(before, word, { base, head, mine }));
    parts.push(word.word);
  });
  if (result.length > 0) parts.push(chosen(-1));
  return { text: parts.join(''), conflict: result.some((word) => word.apart === true) };
}
