// The roadmap's Markdown (step page, P.10): one small subset, read the same way for a step's description, the owner's note
// and Coach's answers, into a tree of allowlisted blocks and inlines that a renderer builds element by element. The rules,
// and the cases every surface reproduces, are packages/api-contract/roadmap/markdown/. Pure: no React, no DOM, no I/O.
//
// Every scan moves forward over the text once, so 16,000 characters read in a few milliseconds whatever they hold, and
// nesting is capped: quotes and lists two deep, words five.

export const STEP_LINK = '?step=';
const QUOTE_DEPTH = 2;
const LIST_DEPTH = 2;
const WORDS_DEPTH = 5;
const PUNCTUATION = '!"#$%&\'()*+,-./:;<=>?@[\\]^_`{|}~';
const WHITESPACE = /\s/;
const LETTER_OR_DIGIT = /[\p{L}\p{N}]/u;
const WEB_ADDRESS = /^https?:\/\//i;
const OPENS_APART = /^(https?:\/\/|mailto:)/i;
const CONTROL = /[\u0000-\u001F\u007F-\u009F]/;
const DIRECTION_CONTROL = /[\u202A-\u202E\u2066-\u2069]/;
const DIRECTION_CONTROLS = /[\u202A-\u202E\u2066-\u2069]/g;
const BEFORE_ADDRESS = '(*_~';
const AFTER_ADDRESS = '.,:;!?\'"*_~';

// The blocks a text holds: `{ type: 'paragraph', inlines }`, `{ type: 'heading', level: 1 | 2, inlines }`,
// `{ type: 'list', ordered, start, items: Block[][] }`, `{ type: 'quote', blocks }`, `{ type: 'code', text }` and
// `{ type: 'rule' }`. An inline is `{ type: 'text', text }`, `{ type: 'strong' | 'em' | 'strike', children }`,
// `{ type: 'code', text }`, `{ type: 'link', href, children }` or `{ type: 'break' }`.
export function parseMarkdown(source) {
  return new Reading(source).blocks;
}

// The text with its marks taken out, as one line: link words kept, blocks joined by a space. The Board card's excerpt, the
// Graph's About and any name that quotes the text read this.
export function markdownText(source) {
  const words = [];
  const say = (blocks) => {
    for (const block of blocks) {
      if (block.type === 'paragraph' || block.type === 'heading') words.push(inlineText(block.inlines));
      else if (block.type === 'list') block.items.forEach(say);
      else if (block.type === 'quote') say(block.blocks);
      else if (block.type === 'code') words.push(block.text);
    }
  };
  say(parseMarkdown(source));
  return words.join(' ').replace(/\s+/g, ' ').trim();
}

// The text cut where its syntax starts and stops: joining every `text` gives the source back exactly, and `marker` is
// true for the characters a reader does not see at rest (`#` and its space, bullets and numbers, `**`, `*`, `_`, `~~`,
// backticks and fences, `>`, rules, a link's `[`, `](`, address, title and `)` and the direction characters its words
// lose, an angle address's `<` and `>`, escaping backslashes).
export function sourceSegments(source) {
  const { text, markers } = new Reading(source);
  const segments = [];
  let from = 0;
  for (let at = 1; at <= text.length; at += 1) {
    if (at < text.length && markers[at] === markers[from]) continue;
    segments.push({ text: text.slice(from, at), marker: markers[from] === 1 });
    from = at;
  }
  return segments;
}

// Whether a link's address opens apart: `http://`, `https://` or `mailto:` in any case, holding no control character and no
// character that turns the direction of text. `SAFE_URL` alone would let `https:/path` and `https:host` resolve against
// the app's own origin.
export function opensApart(href) {
  return OPENS_APART.test(href) && !CONTROL.test(href) && !DIRECTION_CONTROL.test(href);
}

function inlineText(inlines) {
  return inlines.map((inline) => {
    if (inline.type === 'text' || inline.type === 'code') return inline.text;
    if (inline.type === 'break') return ' ';
    return inlineText(inline.children);
  }).join('');
}

// A line as a block reads it: [start, end) of the source without its line ending. A quote moves `start` past its `>`.
class Line {
  constructor(start, end) {
    this.start = start;
    this.end = end;
  }
}

// The whole text read once: its blocks, and which of its characters are syntax.
class Reading {
  constructor(source) {
    this.text = typeof source === 'string' ? source : '';
    this.markers = new Uint8Array(this.text.length);
    this.blocks = this.blocksOf(linesOf(this.text), 0, 0);
  }

  mark(start, end) {
    this.markers.fill(1, start, end);
  }

  // `quotes` and `lists` count the quotes and the lists the lines stand in.
  blocksOf(lines, quotes, lists) {
    const blocks = [];
    let at = 0;
    while (at < lines.length) {
      const opening = this.openingOf(lines[at], quotes, lists);
      if (opening?.kind === 'blank') {
        at += 1;
        continue;
      }
      const { block, next } = this.blockAt(opening, lines, at, quotes, lists);
      blocks.push(block);
      at = next;
    }
    return blocks;
  }

  blockAt(opening, lines, at, quotes, lists) {
    switch (opening?.kind) {
      case 'fence': return this.code(lines, at, opening);
      case 'heading': return this.heading(opening, at);
      case 'rule': return this.rule(lines[at], opening, at);
      case 'quote': return this.quote(lines, at, quotes, lists);
      case 'item': return this.list(lines, at, opening, quotes, lists + 1);
      default: return this.paragraph(lines, at, quotes, lists);
    }
  }

  // What a line opens, read past up to three spaces of indent: `blank`, `fence`, `heading`, `rule`, `quote` or `item`;
  // null where it holds words that continue or start a paragraph. Inside a second-level list an item is words, and a line
  // that would end a paragraph above it (`interrupting`) opens a numbered list only at 1, so a year starting a line stays
  // words.
  openingOf(line, quotes, lists, { interrupting = false } = {}) {
    const indent = indentOf(this.text, line);
    if (indent.at === line.end) return { kind: 'blank' };
    if (indent.width > 3) return null;
    const item = lists < LIST_DEPTH ? itemOf(this.text, line, indent) : null;
    return fenceOf(this.text, line, indent) ?? headingOf(this.text, line, indent) ?? ruleOf(this.text, line, indent)
      ?? (quotes < QUOTE_DEPTH && this.text[indent.at] === '>' ? { kind: 'quote' } : null)
      ?? (item && !(interrupting && item.ordered && item.start !== 1) ? item : null);
  }

  // A fenced block: its lines as written up to a fence of at least as many backticks, or to the end of the text. Each
  // line loses as many leading spaces as the opening fence was indented.
  code(lines, at, fence) {
    this.mark(fence.at, lines[at].end);
    const text = [];
    let next = at + 1;
    for (; next < lines.length; next += 1) {
      const line = lines[next];
      const indent = indentOf(this.text, line);
      if (closesFence(this.text, line, indent, fence)) {
        this.mark(indent.at, line.end);
        next += 1;
        break;
      }
      let start = line.start;
      while (start < line.end && start - line.start < fence.indent && this.text[start] === ' ') start += 1;
      text.push(this.text.slice(start, line.end));
    }
    return { block: { type: 'code', text: text.join('\n') }, next };
  }

  heading(opening, at) {
    this.mark(opening.at, opening.words.start);
    return { block: { type: 'heading', level: opening.level, inlines: this.inlinesOf(opening.words) }, next: at + 1 };
  }

  rule(line, opening, at) {
    this.mark(opening.at, line.end);
    return { block: { type: 'rule' }, next: at + 1 };
  }

  // The run of lines that start with `>`, each without it and one space after it, read again as blocks a level deeper.
  quote(lines, at, quotes, lists) {
    const inner = [];
    let next = at;
    for (; next < lines.length; next += 1) {
      const line = lines[next];
      const indent = indentOf(this.text, line);
      if (indent.width > 3 || indent.at === line.end || this.text[indent.at] !== '>') break;
      this.mark(indent.at, indent.at + 1);
      const start = indent.at + 1 < line.end && this.text[indent.at + 1] === ' ' ? indent.at + 2 : indent.at + 1;
      inner.push(new Line(start, line.end));
    }
    return { block: { type: 'quote', blocks: this.blocksOf(inner, quotes + 1, lists) }, next };
  }

  // A list of one kind from its first item, at `level` 1 or 2. An item holds the words after its marker and the lines that
  // follow: each line indented to those words' column, a blank line before such a line, and a line of words straight after
  // another of its lines that opens nothing; its lines are read again as its blocks, so a paragraph, a fence or a list
  // inside it stays inside it. A line indented less that opens an item of the same kind starts the next item; any other line ends the
  // list, as does a blank line that the item's next line or the list's next item does not follow. In a second-level list
  // every item, however far it is indented, is one more of its own: lists go two deep.
  list(lines, at, first, quotes, level) {
    const items = [];
    let item = null;
    let next = at;
    const blank = (line) => indentOf(this.text, line).at === line.end;
    const sibling = (line) => {
      const opened = this.itemIn(line);
      if (opened === null || opened.ordered !== first.ordered) return null;
      return item === null || level === LIST_DEPTH || opened.indent < item.column ? opened : null;
    };
    const inside = (line) => item !== null && indentOf(this.text, line).width >= item.column;
    while (next < lines.length) {
      const line = lines[next];
      if (blank(line)) {
        let ahead = next + 1;
        while (ahead < lines.length && blank(lines[ahead])) ahead += 1;
        if (ahead === lines.length || (sibling(lines[ahead]) === null && !inside(lines[ahead]))) break;
        if (sibling(lines[ahead]) === null) item.lines.push(...lines.slice(next, ahead));
        next = ahead;
        continue;
      }
      const opened = sibling(line);
      if (opened) {
        this.mark(opened.at, opened.markerEnd);
        item = { column: opened.indent + (opened.words.start - opened.at), lines: [new Line(opened.words.start, line.end)] };
        items.push(item);
      } else if (inside(line) || (!blank(lines[next - 1]) && this.itemIn(line) === null
        && this.openingOf(line, quotes, level - 1, { interrupting: true }) === null)) {
        item.lines.push(outdented(this.text, line, item.column));
      } else {
        break;
      }
      next += 1;
    }
    return {
      block: { type: 'list', ordered: first.ordered, start: first.start, items: items.map((each) => this.blocksOf(each.lines, quotes, level)) },
      next,
    };
  }

  // The item a line inside a list opens, at any indent, or null; a rule is never an item.
  itemIn(line) {
    const indent = indentOf(this.text, line);
    if (indent.width <= 3 && ruleOf(this.text, line, indent)) return null;
    return itemOf(this.text, line, indent);
  }

  // Lines of words up to a blank line or a line that opens another block, each line's words a break apart.
  paragraph(lines, at, quotes, lists) {
    const words = [trimmed(this.text, lines[at].start, lines[at].end)];
    let next = at + 1;
    while (next < lines.length && this.openingOf(lines[next], quotes, lists, { interrupting: true }) === null) {
      words.push(trimmed(this.text, lines[next].start, lines[next].end));
      next += 1;
    }
    return { block: { type: 'paragraph', inlines: this.linesOfWords(words) }, next };
  }

  linesOfWords(ranges) {
    return ranges.flatMap((range, index) => (index === 0 ? this.inlinesOf(range) : [{ type: 'break' }, ...this.inlinesOf(range)]));
  }

  // One line's words: its tokens, then its delimiter runs paired, then the inlines they make.
  inlinesOf({ start, end }) {
    return new Words(this, this.tokensOf(start, end, new LineIndex(this.text, start, end), false)).inlines;
  }

  // The words of [start, end) as tokens, left to right: an escape, a code span, an image (kept as written), a link, an
  // address in angle brackets, a bare web address, a run of `*`, `_` or `~`, or text. Inside a link's words there are no
  // links and no addresses.
  tokensOf(start, end, index, inLink) {
    const text = this.text;
    const tokens = [];
    const ticks = new TickRuns(text, start, end);
    let plain = start;
    const flush = (at) => {
      if (at > plain) pushText(tokens, text.slice(plain, at));
    };
    let at = start;
    while (at < end) {
      const char = text[at];
      if (char === '\\' && at + 1 < end && PUNCTUATION.includes(text[at + 1])) {
        flush(at);
        this.mark(at, at + 1);
        pushText(tokens, text[at + 1]);
        at += 2;
        plain = at;
        continue;
      }
      if (char === '`') {
        const length = runLength(text, at, end, '`');
        const close = ticks.after(at + length, length);
        if (close !== -1) {
          flush(at);
          this.mark(at, at + length);
          this.mark(close, close + length);
          tokens.push({ kind: 'inline', inline: { type: 'code', text: text.slice(at + length, close) } });
          at = close + length;
          plain = at;
        } else {
          at += length;
        }
        continue;
      }
      if (char === '!' && at + 1 < end && text[at + 1] === '[') {
        const image = linkAt(text, at + 1, end, index);
        at = image ? image.end : at + 1;
        continue;
      }
      if (char === '[' && !inLink) {
        const link = linkAt(text, at, end, index);
        if (link) {
          flush(at);
          tokens.push(this.linkToken(link, index));
          at = link.end;
          plain = at;
          continue;
        }
      }
      if (char === '<' && !inLink) {
        const address = angledAt(text, at, end);
        if (address) {
          flush(at);
          this.mark(at, at + 1);
          this.mark(at + 1 + address.length, at + 2 + address.length);
          tokens.push({ kind: 'inline', inline: { type: 'link', href: address, children: [{ type: 'text', text: address.replace(WEB_ADDRESS, '') }] } });
          at += address.length + 2;
          plain = at;
          continue;
        }
      }
      if ((char === 'h' || char === 'H') && !inLink) {
        const address = addressAt(text, at, start, end);
        if (address) {
          flush(at);
          tokens.push({ kind: 'inline', inline: { type: 'link', href: address, children: [{ type: 'text', text: address.replace(WEB_ADDRESS, '') }] } });
          at += address.length;
          plain = at;
          continue;
        }
      }
      if (char === '*' || char === '_' || char === '~') {
        const run = runOf(text, at, start, end);
        if (run) {
          flush(at);
          tokens.push(run);
          plain = at + run.length;
        }
        at += runLength(text, at, end, char);
        continue;
      }
      at += 1;
    }
    flush(end);
    return tokens;
  }

  // A link's marks are syntax whether or not it opens anything: an address the room does not open leaves its words. A
  // link's words lose any character that turns the direction of text, so they cannot read as another address.
  linkToken(link, index) {
    this.mark(link.at, link.at + 1);
    this.mark(link.close, link.end);
    const words = new Words(this, this.tokensOf(link.at + 1, link.close, index, true)).inlines;
    if (!opensApart(link.href) && !link.href.startsWith(STEP_LINK)) return { kind: 'inlines', inlines: words };
    for (let at = link.at + 1; at < link.close; at += 1) if (DIRECTION_CONTROL.test(this.text[at])) this.mark(at, at + 1);
    const children = withoutDirectionControls(words);
    return children.length > 0 ? { kind: 'inline', inline: { type: 'link', href: link.href, children } } : { kind: 'inlines', inlines: [] };
  }
}

// One line's tokens as inlines. A run closes the nearest open run of the same character and length, and the runs still
// open between them stay text; `*` makes emphasis, `**` strong, `***` both, `_` emphasis and `~~` a strike.
class Words {
  constructor(reading, tokens) {
    this.reading = reading;
    this.tokens = tokens;
    this.partners = pairsOf(tokens);
    this.inlines = this.inlinesBetween(0, tokens.length, 0);
  }

  inlinesBetween(from, to, depth) {
    const inlines = [];
    for (let index = from; index < to; index += 1) {
      const token = this.tokens[index];
      if (token.kind === 'run' && this.partners.has(index) && depth < WORDS_DEPTH) {
        const closer = this.partners.get(index);
        this.reading.mark(token.at, token.at + token.length);
        this.reading.mark(this.tokens[closer].at, this.tokens[closer].at + token.length);
        inlines.push(wrapped(token, this.inlinesBetween(index + 1, closer, depth + 1)));
        index = closer;
      } else if (token.kind === 'run') pushInline(inlines, { type: 'text', text: token.char.repeat(token.length) });
      else if (token.kind === 'text') pushInline(inlines, { type: 'text', text: token.text });
      else if (token.kind === 'inlines') token.inlines.forEach((inline) => pushInline(inlines, inline));
      else pushInline(inlines, token.inline);
    }
    return inlines;
  }
}

function wrapped(run, children) {
  if (run.char === '~') return { type: 'strike', children };
  if (run.char === '_' || run.length === 1) return { type: 'em', children };
  if (run.length === 2) return { type: 'strong', children };
  return { type: 'em', children: [{ type: 'strong', children }] };
}

// Which run closes which, by token index. Each character and length keeps its own stack of open runs, so a closer finds
// its opener at once, and the runs left open above that opener are dropped from theirs.
function pairsOf(tokens) {
  const partners = new Map();
  const open = [];
  const waiting = new Map();
  const keyOf = (run) => run.char + run.length;
  tokens.forEach((token, index) => {
    if (token.kind !== 'run') return;
    const same = waiting.get(keyOf(token)) ?? [];
    waiting.set(keyOf(token), same);
    if (token.closes && same.length > 0) {
      const position = same.pop();
      while (open.length - 1 > position) waiting.get(keyOf(tokens[open.pop()])).pop();
      partners.set(open.pop(), index);
      return;
    }
    if (token.opens) {
      same.push(open.length);
      open.push(index);
    }
  });
  return partners;
}

function pushText(tokens, text) {
  const last = tokens.at(-1);
  if (last?.kind === 'text') last.text += text;
  else tokens.push({ kind: 'text', text });
}

function pushInline(inlines, inline) {
  const last = inlines.at(-1);
  if (inline.type === 'text' && last?.type === 'text') inlines[inlines.length - 1] = { type: 'text', text: last.text + inline.text };
  else inlines.push(inline);
}

// The text's lines, a `\r` before a newline not among their words; the newline that ends the text starts no line.
function linesOf(text) {
  const lines = [];
  let start = 0;
  do {
    const newline = text.indexOf('\n', start);
    const stop = newline === -1 ? text.length : newline;
    lines.push(new Line(start, stop > start && text[stop - 1] === '\r' ? stop - 1 : stop));
    start = stop + 1;
  } while (start < text.length);
  return lines;
}

const isSpace = (char) => char === ' ' || char === '\t';
const isDigit = (char) => char >= '0' && char <= '9';

// Where a line's words begin past its spaces and tabs, and how wide that indent is, a tab four.
function indentOf(text, line) {
  let at = line.start;
  let width = 0;
  while (at < line.end && isSpace(text[at])) {
    width += text[at] === '\t' ? 4 : 1;
    at += 1;
  }
  return { at, width };
}

function trimmed(text, start, end) {
  let from = start;
  let to = end;
  while (from < to && isSpace(text[from])) from += 1;
  while (to > from && isSpace(text[to - 1])) to -= 1;
  return { start: from, end: to };
}

// How many characters in a row from `at` are `char`: one character, or a test each must pass.
// A line less up to `column` of its indent: the part of it an item holds, read from the item's own column.
function outdented(text, line, column) {
  let start = line.start;
  let width = 0;
  while (start < line.end && width < column && isSpace(text[start])) {
    width += text[start] === '\t' ? 4 : 1;
    start += 1;
  }
  return new Line(start, line.end);
}

function runLength(text, at, end, char) {
  const holds = typeof char === 'function' ? char : (each) => each === char;
  let stop = at;
  while (stop < end && holds(text[stop])) stop += 1;
  return stop - at;
}

// Three or more backticks; the rest of the line, the info string, is ignored and holds no backtick.
function fenceOf(text, line, indent) {
  const length = runLength(text, indent.at, line.end, '`');
  if (length < 3 || text.slice(indent.at + length, line.end).includes('`')) return null;
  return { kind: 'fence', at: indent.at, length, indent: indent.width };
}

function closesFence(text, line, indent, fence) {
  if (indent.width > 3) return false;
  const length = runLength(text, indent.at, line.end, '`');
  return length >= fence.length && trimmed(text, indent.at + length, line.end).start === line.end;
}

// One to six `#`, a space, then words: `#` and `##` a heading, `###` and deeper a minor heading.
function headingOf(text, line, indent) {
  const hashes = runLength(text, indent.at, line.end, '#');
  if (hashes < 1 || hashes > 6 || !isSpace(text[indent.at + hashes]) || indent.at + hashes >= line.end) return null;
  const words = trimmed(text, indent.at + hashes, line.end);
  if (words.start === words.end) return null;
  return { kind: 'heading', at: indent.at, level: hashes <= 2 ? 1 : 2, words };
}

// Three or more `-`, or three or more `*`, with nothing but spaces between them.
function ruleOf(text, line, indent) {
  const mark = text[indent.at];
  if (mark !== '-' && mark !== '*') return null;
  let count = 0;
  for (let at = indent.at; at < line.end; at += 1) {
    if (text[at] === mark) count += 1;
    else if (!isSpace(text[at])) return null;
  }
  return count >= 3 ? { kind: 'rule', at: indent.at } : null;
}

// `-`, `*` or `+`, or up to five digits and `.` or `)`, then a space and words: a longer number would draw outside the
// text. A task item's `[ ]` is among its words.
function itemOf(text, line, indent) {
  let at = indent.at;
  const ordered = isDigit(text[at]);
  if (ordered) {
    const digits = runLength(text, at, line.end, isDigit);
    if (digits > 5 || (text[at + digits] !== '.' && text[at + digits] !== ')')) return null;
    at += digits + 1;
  } else if (text[at] === '-' || text[at] === '*' || text[at] === '+') {
    at += 1;
  } else {
    return null;
  }
  if (at >= line.end || !isSpace(text[at])) return null;
  const words = trimmed(text, at, line.end);
  if (words.start === words.end) return null;
  return { kind: 'item', at: indent.at, markerEnd: at, indent: indent.width, ordered, start: ordered ? Number(text.slice(indent.at, at - 1)) : null, words };
}

// The runs of backticks in a stretch of words, by length, read once, so the run that closes a code span is found without
// scanning ahead again for every run that opens one.
class TickRuns {
  constructor(text, start, end) {
    this.byLength = new Map();
    this.passed = new Map();
    for (let at = text.indexOf('`', start); at !== -1 && at < end;) {
      const length = runLength(text, at, end, '`');
      if (!this.byLength.has(length)) this.byLength.set(length, []);
      this.byLength.get(length).push(at);
      at = text.indexOf('`', at + length);
    }
  }

  // The first run of exactly `length` backticks at or after `from`, or -1; `from` only moves forward.
  after(from, length) {
    const runs = this.byLength.get(length) ?? [];
    let index = this.passed.get(length) ?? 0;
    while (index < runs.length && runs[index] < from) index += 1;
    this.passed.set(length, index);
    return index < runs.length ? runs[index] : -1;
  }
}

// Inlines with every character that turns the direction of text taken out, and any text left empty dropped.
function withoutDirectionControls(inlines) {
  return inlines.flatMap((inline) => {
    if (inline.type === 'text' || inline.type === 'code') {
      const text = inline.text.replace(DIRECTION_CONTROLS, '');
      return text === '' ? [] : [{ ...inline, text }];
    }
    return inline.children ? [{ ...inline, children: withoutDirectionControls(inline.children) }] : [inline];
  });
}

// What a line's links are found by, read once: each `(` by the `)` that closes it where no white space stands between
// them, where the next white space stands from each place, and the quotes a title looked for and did not find.
class LineIndex {
  constructor(text, start, end) {
    this.text = text;
    this.start = start;
    this.end = end;
    this.closes = new Map();
    this.spaces = new Int32Array(end - start + 1);
    const open = [];
    this.spaces[end - start] = end;
    for (let at = end - 1; at >= start; at -= 1) this.spaces[at - start] = WHITESPACE.test(text[at]) ? at : this.spaces[at - start + 1];
    for (let at = start; at < end; at += 1) {
      const char = text[at];
      if (char === '(') open.push(at);
      else if (char === ')') {
        if (open.length > 0) this.closes.set(open.pop(), at);
      } else if (WHITESPACE.test(char)) open.length = 0;
    }
    this.unquoted = new Map();
  }

  // Where the first white space at or after `at` stands, or the line's end.
  spaceFrom(at) {
    return this.spaces[at - this.start];
  }

  // The next `quote` on the line at or after `at`, or -1.
  quoteFrom(quote, at) {
    if (at >= (this.unquoted.get(quote) ?? Infinity)) return -1;
    const found = this.text.indexOf(quote, at);
    if (found !== -1 && found < this.end) return found;
    this.unquoted.set(quote, at);
    return -1;
  }
}

// `[words](address)` from the `[` at `at`: words with no unescaped bracket and something besides spaces, then an address
// with no white space whose parentheses balance, and after it perhaps white space and a title in quotes, which is
// dropped. Null where the text does not hold one.
function linkAt(text, at, end, index) {
  let close = at + 1;
  while (close < end && text[close] !== ']') {
    if (text[close] === '[') return null;
    close += text[close] === '\\' && close + 1 < end && PUNCTUATION.includes(text[close + 1]) ? 2 : 1;
  }
  if (close + 1 >= end || text[close + 1] !== '(' || trimmed(text, at + 1, close).start === close) return null;
  const from = close + 2;
  const last = index.closes.get(close + 1);
  if (last !== undefined && last < end) return last === from ? null : { at, close, href: text.slice(from, last), end: last + 1 };
  const addressEnd = index.spaceFrom(from);
  let quote = addressEnd;
  while (quote < end && isSpace(text[quote])) quote += 1;
  if (addressEnd === from || quote >= end || (text[quote] !== '"' && text[quote] !== "'")) return null;
  const titleEnd = index.quoteFrom(text[quote], quote + 1);
  if (titleEnd === -1 || titleEnd >= end) return null;
  let paren = titleEnd + 1;
  while (paren < end && isSpace(text[paren])) paren += 1;
  return paren < end && text[paren] === ')' ? { at, close, href: text.slice(from, addressEnd), end: paren + 1 } : null;
}

// An address in angle brackets from the `<` at `at`, `<https://example.org>`, under the rule a link's address keeps, or
// null: what is between holds no white space and no other bracket, and more than its scheme.
function angledAt(text, at, end) {
  let close = at + 1;
  while (close < end && text[close] !== '>' && text[close] !== '<' && !WHITESPACE.test(text[close])) close += 1;
  if (close >= end || text[close] !== '>') return null;
  const address = text.slice(at + 1, close);
  return opensApart(address) && address.replace(OPENS_APART, '') !== '' ? address : null;
}

// A bare `http://` or `https://` address at the start of the words, after white space or one of `(*_~`, up to the
// next white space, `<`, `>`, control character or character that turns the direction of text, less the punctuation that
// ends a sentence and a `)` it does not open.
function addressAt(text, at, start, end) {
  if (at > start && !WHITESPACE.test(text[at - 1]) && !BEFORE_ADDRESS.includes(text[at - 1])) return null;
  const scheme = WEB_ADDRESS.exec(text.slice(at, at + 8));
  if (!scheme) return null;
  let stop = at + scheme[0].length;
  let opened = 0;
  let closed = 0;
  while (stop < end && !WHITESPACE.test(text[stop]) && text[stop] !== '<' && text[stop] !== '>' && !CONTROL.test(text[stop])
    && !DIRECTION_CONTROL.test(text[stop])) {
    if (text[stop] === '(') opened += 1;
    if (text[stop] === ')') closed += 1;
    stop += 1;
  }
  while (stop > at + scheme[0].length) {
    const last = text[stop - 1];
    if (AFTER_ADDRESS.includes(last)) stop -= 1;
    else if (last === ')' && closed > opened) {
      closed -= 1;
      stop -= 1;
    } else break;
  }
  return stop > at + scheme[0].length ? text.slice(at, stop) : null;
}

// A run of delimiters: `*` once to three times, `_` once, `~` twice; any other run is text. It opens before words and
// closes after them; `_` also needs no letter or digit outside it, so snake_case stays as written.
function runOf(text, at, start, end) {
  const char = text[at];
  const length = runLength(text, at, end, char);
  const valid = char === '*' ? length <= 3 : char === '_' ? length === 1 : length === 2;
  if (!valid) return null;
  const before = at > start ? text[at - 1] : null;
  const after = at + length < end ? text[at + length] : null;
  const opens = after !== null && !WHITESPACE.test(after) && (char !== '_' || before === null || !LETTER_OR_DIGIT.test(before));
  const closes = before !== null && !WHITESPACE.test(before) && (char !== '_' || after === null || !LETTER_OR_DIGIT.test(after));
  return { kind: 'run', char, length, at, opens, closes };
}
