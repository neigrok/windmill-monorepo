// @ts-check

import { Decision } from '../../../platform/domain-kit/actions.js';
import { utf8 } from '../../../platform/domain-kit/core/jcs.js';
import { hashText } from '../../../platform/domain-kit/core/sha256.js';
import { Plan } from '../../../platform/domain-kit/plans.js';
import { JOURNAL_SCOPE, PageDocument, PageRules } from './page.js';
import { JournalRefusals } from './journalRules.js';
import { HeldDay, PageEdit } from './writing.js';

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {import('../../../platform/domain-kit/time.js').LocalDay} LocalDay */
/** @typedef {import('./journalRules.js').JournalRefusal} JournalRefusal */
/** @typedef {[number, number]} Span a half-open range of UTF-16 offsets */
/** @typedef {{ callId: string, bytesSaved: number, heardAt: number }} MarkSession */

const strict = new TextDecoder('utf-8', { fatal: true });

/** @param {Uint8Array} bytes */
function decoded(bytes) {
  try { return strict.decode(bytes); } catch { return null; }
}

/** @param {Uint8Array} a @param {Uint8Array} b */
function sameBytes(a, b) {
  return a.length === b.length && a.every((byte, index) => byte === b[index]);
}

// D-5 the device row `talkTake`: the take in progress, written at the press, with each save and at each bridge, and read by
// its recovery.
export class TalkMark {
  static key = 'talkTake';

  /** @param {{ day: string, bytesBefore: number, pageDigest: string, sessions: MarkSession[] }} fields */
  constructor({ day, bytesBefore, pageDigest, sessions }) {
    this.day = day;
    this.bytesBefore = bytesBefore;
    this.pageDigest = pageDigest;
    this.sessions = Object.freeze(sessions.map((session) => Object.freeze({ ...session })));
    Object.freeze(this);
  }

  // A row that is no mark throws an error that quotes nothing of it, since a mark holds callIds.
  /** @param {Json} json */
  static fromJSON(json) {
    /** @param {Json} value @param {string[]} keys */
    const object = (value, keys) => {
      if (value === null || typeof value !== 'object' || Array.isArray(value) || Object.keys(value).sort().join() !== [...keys].sort().join()) return null;
      return value;
    };
    /** @param {Json | undefined} value */
    const count = (value) => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
    const mark = object(json, ['day', 'bytesBefore', 'pageDigest', 'sessions']);
    const sessions = mark !== null && Array.isArray(mark.sessions) ? mark.sessions.map((session) => object(session, ['callId', 'bytesSaved', 'heardAt'])) : null;
    if (mark === null || typeof mark.day !== 'string' || count(mark.bytesBefore) === null || typeof mark.pageDigest !== 'string' || sessions === null
      || sessions.some((session) => session === null || typeof session.callId !== 'string' || count(session.bytesSaved) === null || count(session.heardAt) === null)) {
      throw new TypeError(`the device row ${TalkMark.key} is not a mark`);
    }
    return new TalkMark({ day: mark.day, bytesBefore: Number(mark.bytesBefore), pageDigest: mark.pageDigest,
      sessions: sessions.map((session) => ({ callId: String(session?.callId), bytesSaved: Number(session?.bytesSaved), heardAt: Number(session?.heardAt) })) });
  }

  /** @returns {Json} */
  get json() {
    return { day: this.day, bytesBefore: this.bytesBefore, pageDigest: this.pageDigest,
      sessions: this.sessions.map(({ callId, bytesSaved, heardAt }) => ({ callId, bytesSaved, heardAt })) };
  }

  // The first 16 lowercase hexadecimal characters of the SHA-256 of the text's UTF-8 bytes.
  /** @param {string} text */
  static digest(text) { return hashText(text).slice(0, 16); }

  // A recovery's write: the same day, lengths before, callIds and times heard, with the page it saved and each part's length.
  /** @param {string} page @param {string[]} parts */
  saving(page, parts) {
    return new TalkMark({ day: this.day, bytesBefore: this.bytesBefore, pageDigest: TalkMark.digest(page),
      sessions: this.sessions.slice(0, parts.length).map((session, index) => ({ ...session, bytesSaved: utf8(parts[index] ?? '').length })) });
  }

  /** @param {TalkMark | null} other */
  equals(other) {
    return other !== null && this.day === other.day && this.bytesBefore === other.bytesBefore && this.pageDigest === other.pageDigest
      && this.sessions.length === other.sessions.length && this.sessions.every((session, index) => {
        const theirs = other.sessions[index];
        return theirs !== undefined && session.callId === theirs.callId && session.bytesSaved === theirs.bytesSaved && session.heardAt === theirs.heardAt;
      });
  }

  // Whether another mark names the same sessions, each last heard at the same instant.
  /** @param {TalkMark} other */
  names(other) {
    return this.sessions.length === other.sessions.length
      && this.sessions.every((session, index) => session.callId === other.sessions[index]?.callId && session.heardAt === other.sessions[index]?.heardAt);
  }
}

// Today's page and the mark as the device holds them, which every step of Talk is given. A page that holds no text is no
// page: its text is empty.
export class HeldPage {
  /** @param {PageDocument | null} page @param {TalkMark | null} mark @param {boolean} [isAnonymous] */
  constructor(page, mark, isAnonymous = false) {
    this.page = page?.isWritten ? page : null;
    this.mark = mark;
    this.isAnonymous = isAnonymous;
    Object.freeze(this);
  }

  // Today's page as the device draws it, and the device row `talkTake`.
  /** @param {Reader} read */
  static read(read) {
    const row = read.device(TalkMark.key);
    return new HeldPage(PageDocument.drawn(read, read.moment.today), row === null ? null : TalkMark.fromJSON(row), read.isAnonymous);
  }

  get text() { return this.page?.body ?? ''; }

  // Whether two holdings are one: the page's text byte for byte, and the same mark.
  /** @param {HeldPage} other */
  same(other) {
    return this.text === other.text && (this.mark === null ? other.mark === null : this.mark.equals(other.mark));
  }

  // What a save leaves on the device, as SaveSpoken writes it: nothing where its guard fails, else its mark and its page. Signed
  // out its words join the page the device drew; signed in the device draws the save's own until the account has joined them.
  /** @param {SaveSpoken} save */
  applying(save) {
    if (!save.admits(this)) return this;
    if (save.edit === null) return new HeldPage(this.page, save.mark, this.isAnonymous);
    const page = this.isAnonymous ? save.edit.joinedTo(this.page ?? new PageDocument()) : save.edit.document;
    return new HeldPage(page, save.mark, this.isAnonymous);
  }
}

// A turn's words, or a session's last text: unsettled words are shown and never saved.
export class Words {
  /** @param {string} text @param {boolean} [unsettled] */
  constructor(text, unsettled = false) {
    this.text = text;
    this.unsettled = unsettled;
    Object.freeze(this);
  }
}

// What a part shows: the page's text, a UTF-16 range for each turn shown and not saved, and the range of the take's
// passage, null where none is shown.
export class ShownPage {
  /** @param {string} text @param {Span[]} [unsettled] @param {Span | null} [passage] */
  constructor(text, unsettled = [], passage = null) {
    this.text = text;
    this.unsettled = Object.freeze(unsettled);
    this.passage = passage;
    Object.freeze(this);
  }
}

// D-4 the span of today's page a take writes: each session's words, in the order the sessions opened, after the page's
// text before the take.
export class Passage {
  /** @param {string} before @param {Words[][]} [parts] @param {string} [head] */
  constructor(before, parts = [], head = before.trimEnd()) {
    this.before = before;
    // What the passage follows after a blank line: the page's text before the take with its trailing whitespace removed.
    this.head = head;
    this.parts = parts;
  }

  // Text holds text when it has a character that is not whitespace, as the journal decides that a page holds text.
  /** @param {string} text */
  static holdsText(text) { return text.trim() !== ''; }

  // D-5: a page read by the mark's lengths, its head, a blank line and each part one space after another; null where the
  // mark does not fit the page.
  /** @param {string} page @param {TalkMark} mark */
  static reading(page, mark) {
    const bytes = utf8(page);
    const { bytesBefore } = mark;
    let cursor = bytesBefore + (bytesBefore > 0 && mark.sessions.some((session) => session.bytesSaved > 0) ? 2 : 0);
    /** @type {[number, number][]} */
    const spans = [];
    for (const session of mark.sessions) {
      if (session.bytesSaved > 0 && spans.some(([from, to]) => to > from)) cursor += 1;
      spans.push([cursor, cursor + session.bytesSaved]);
      cursor += session.bytesSaved;
    }
    if (bytesBefore > bytes.length || cursor > bytes.length) return null;
    const head = decoded(bytes.subarray(0, bytesBefore));
    const tail = decoded(bytes.subarray(bytesBefore));
    if (head === null || tail === null) return null;
    /** @type {Words[][]} */
    const parts = [];
    for (const [from, to] of spans) {
      const part = decoded(bytes.subarray(from, to));
      if (part === null) return null;
      parts.push([new Words(part)]);
    }
    // It fits only the page it gives back byte for byte: the head, the blank line and the parts that have bytes one space
    // apart, or, while none has, the head and whitespace.
    const pieces = spans.filter(([from, to]) => to > from).map(([from, to]) => bytes.subarray(from, to));
    if (pieces.length === 0) return Passage.holdsText(tail) ? null : new Passage(head, parts, head);
    const rebuilt = [...bytes.subarray(0, bytesBefore), ...(bytesBefore > 0 ? utf8('\n\n') : []),
      ...pieces.flatMap((piece, index) => index > 0 ? [0x20, ...piece] : [...piece])];
    return sameBytes(Uint8Array.from(rebuilt), bytes) ? new Passage(head, parts, head) : null;
  }

  // Each session's part as a save writes it: its settled words that hold text, joined by one space.
  get savedParts() {
    return this.parts.map((words) => words.filter((word) => !word.unsettled && Passage.holdsText(word.text)).map((word) => word.text).join(' '));
  }

  // The page as saved: the parts that hold text after the head and a blank line, or alone on a page that had none; null
  // while no part holds text.
  get page() {
    const passage = this.savedParts.filter(Passage.holdsText).join(' ');
    if (passage === '') return null;
    return this.head === '' ? passage : `${this.head}\n\n${passage}`;
  }

  // The page as shown: every word that holds text, the unsettled ones and the whole passage marked by UTF-16 offsets; the
  // page as it was while none has arrived.
  get shown() {
    const words = this.parts.flat().filter((word) => Passage.holdsText(word.text));
    if (words.length === 0) return new ShownPage(this.before);
    let text = this.head === '' ? '' : `${this.head}\n\n`;
    const start = text.length;
    /** @type {Span[]} */
    const unsettled = [];
    words.forEach((word, index) => {
      if (index > 0) text += ' ';
      if (word.unsettled) unsettled.push([text.length, text.length + word.text.length]);
      text += word.text;
    });
    return new ShownPage(text, unsettled, [start, text.length]);
  }

  // Where a page this passage's take saved holds the passage: after the head and its blank line, to the end, when text
  // follows; null for the page as it was.
  /** @param {string} page @returns {Span | null} */
  range(page) {
    const opening = this.head === '' ? '' : `${this.head}\n\n`;
    if (!page.startsWith(opening) || !Passage.holdsText(page.slice(opening.length))) return null;
    return [opening.length, page.length];
  }
}

// §5.3 the one write of a take and of a recovery: the page the words were spoken over with their text and source in it, and the
// mark, in one local write. Words that leave the page without writing take out the passage and leave its answers.
export class SaveSpoken {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /**
   * @param {{ day: LocalDay, body: string | null, source?: string, mark: TalkMark | null, whilePage?: string | null, typedOver?: PageDocument | undefined }} input `body` null leaves the
   *   page as it is and writes the mark alone; `mark` null clears it; `whilePage` is the digest the page's text must have for anything to be written,
   *   null to write whatever the page holds; `typedOver` is the page the words were spoken over, as the take or the recovery last saved it or, before that,
   *   as it found it, an empty page where it found none.
   */
  constructor({ day, body, source = 'spoken', mark, whilePage = null, typedOver = new PageDocument() }) {
    this.day = day;
    this.edit = body === null ? null : new PageEdit(new PageDocument({ ...typedOver.fields(), body, source }), typedOver);
    this.mark = mark;
    this.whilePage = whilePage;
  }

  /** @param {Reader} read */
  load(read) { return new HeldDay(read, this.day); }

  /** @param {HeldDay} held @returns {import('../../../platform/domain-kit/actions.js').Decision<null, JournalRefusal>} */
  decide(held) {
    if (!this.admits(new HeldPage(held.page, null))) return Decision.unchanged(null);
    const plan = (this.edit === null ? null : held.plan(this.edit)) ?? new Plan();
    plan.device(TalkMark.key, this.mark?.json ?? null);
    return Decision.write(plan, null);
  }

  // The guard, read against the page's text as the device holds it.
  /** @param {HeldPage} held */
  admits(held) { return this.whilePage === null || this.whilePage === TalkMark.digest(held.text); }
}

export const PAGE_MAX_BYTES = PageRules.body.max;
