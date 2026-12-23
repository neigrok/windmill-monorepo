// @ts-check

import { Instant, LocalDay } from '../../../platform/domain-kit/time.js';
import { utf8 } from '../../../platform/sync/core/encoding.js';
import { PageDocument } from './page.js';
import { PAGE_MAX_BYTES, Passage, SaveSpoken, ShownPage, TalkMark, Words } from './talkWriting.js';

/** @typedef {import('./talk.js').Effects} Effects */
/** @typedef {import('./talk.js').TakeOrder} TakeOrder */
/** @typedef {import('./talk.js').TakePhase} TakePhase */
/** @typedef {import('./talk.js').TalkMessage} TalkMessage */
/** @typedef {import('./talk.js').ResultAnswer} ResultAnswer */
/** @typedef {'person' | 'limit' | 'dayEnd' | 'background' | 'microphone' | 'capture' | 'pageFull' | 'refused' | 'service' | 'bridge' | 'defect'} EndCause */
/** @typedef {{ cause: EndCause, code: string | null, heard: boolean, turns: number, commits: number, bridges: number }} TakeEnd how a take ended, §10's counts */
/** @typedef {{ cause: 'recovered' | 'dropped' | 'press' | 'undo', answered: number }} RecoveryEnd */
/** @typedef {'dayEnd' | 'limit' | 'openWait' | 'bridgeWait' | 'endWait' | 'expiry' | 'retry' | 'poll'} DeadlineKind */
/** @typedef {{ text: string, settled: boolean }} Turn */
/** @typedef {{ pressedAt: number, sessions: { saved: string, stored: Set<number>, lastStored: boolean }[], written: string, wrote: boolean, pageSaved: boolean }} Stash what a take's save replaced, which `unsaved` gives back */
/** @typedef {{ page: { body: string, source: string } | null, parts: string[], holdsText: boolean, fits: boolean }} Writing what a save writes now */

// §5.2 a session's counters, in whole numbers so two implementations agree to the frame.
export class PauseRule {
  static samples = 2_400;
  static pause = 7;
  static minTurn = 10;
  static speechMin = 10_737;

  constructor() {
    // The energies of the last ten whole blocks, and the frames of the block being filled.
    /** @type {number[]} */
    this.blocks = [];
    /** @type {number[]} */
    this.block = [];
    this.speech = 0;
    this.quiet = 0;
  }

  // A frame's energy: the sum of its samples' squares divided by 2,400, rounded down.
  /** @param {Iterable<number>} samples */
  static energy(samples) {
    let sum = 0;
    for (const sample of samples) sum += sample * sample;
    return Math.floor(sum / PauseRule.samples);
  }

  // §5.1: whether frames a quick open kept hold a speech frame, judged as a session's first frames would be.
  /** @param {number[]} energies */
  static holdsSpeech(energies) {
    const rule = new PauseRule();
    return energies.some((energy) => rule.speaks(energy));
  }

  // Takes one frame into the blocks, and answers whether it is speech: ten times the floor and SPEECH_MIN at least.
  /** @param {number} energy */
  speaks(energy) {
    const floor = this.blocks.length === 0 ? 0 : Math.min(...this.blocks);
    this.block.push(energy);
    if (this.block.length === 10) {
      this.blocks.push(Math.floor(this.block.reduce((sum, value) => sum + value, 0) / 10));
      this.block = [];
      if (this.blocks.length > 10) this.blocks.shift();
    }
    return energy >= 10 * floor && energy >= PauseRule.speechMin;
  }

  // Whether a commit follows this frame: the seventh in a row that is not speech, once ten speech frames have come since the last commit.
  /** @param {number} energy */
  commits(energy) {
    if (this.speaks(energy)) {
      this.speech += 1;
      this.quiet = 0;
    } else {
      this.quiet += 1;
    }
    if (this.quiet < PauseRule.pause || this.speech < PauseRule.minTurn) return false;
    this.speech = 0;
    this.quiet = 0;
    return true;
  }
}

// A deadline standing for a part. Two at one instant take effect in this order of kinds, then in the mark's order of sessions.
export class Deadline {
  static ranks = Object.freeze({ dayEnd: 0, limit: 1, openWait: 2, bridgeWait: 3, endWait: 4, expiry: 5, retry: 6, poll: 7 });

  /** @param {number} at @param {DeadlineKind} kind @param {{ callId?: string, session?: number }} [of] */
  constructor(at, kind, { callId = '', session = 0 } = {}) {
    this.at = at;
    this.kind = kind;
    this.callId = callId;
    this.session = session;
    Object.freeze(this);
  }

  /** @param {Deadline} a @param {Deadline} b */
  static compare(a, b) {
    return a.at - b.at || Deadline.ranks[a.kind] - Deadline.ranks[b.kind] || a.session - b.session;
  }

  // The first of them, of those due by an instant where one is given.
  /** @param {Deadline[]} deadlines @param {number} [by] @returns {Deadline | null} */
  static first(deadlines, by = Infinity) {
    return deadlines.filter((deadline) => deadline.at <= by).sort(Deadline.compare)[0] ?? null;
  }
}

// §5.4 step 4: what an ended take's Undo restores, and the page's text as the take or the recovery after it last saved it.
export class TakeUndo {
  /** @param {LocalDay} day @param {PageDocument | null} restores @param {string} saved @param {string[]} calls the take's own sessions */
  constructor(day, restores, saved, calls) {
    this.day = day;
    this.restores = restores;
    this.saved = saved;
    this.calls = calls;
  }

  // Undo is offered only while the page differs from the page the take found, byte for byte.
  get offered() { return this.saved !== (this.restores?.body ?? ''); }

  // A recovery is the take's, and moves its guard, only while every session it reads is one of the take's.
  /** @param {TakeRecovery} recovery */
  isRecoveredBy(recovery) {
    return recovery.mark?.sessions.every((session) => this.calls.includes(session.callId)) ?? false;
  }
}

class Session {
  /** @param {string} callId @param {number} heardAt */
  constructor(callId, heardAt) {
    this.callId = callId;
    this.heardAt = heardAt;
    this.door = true;
    this.started = false;
    this.lost = false;
    // It gave its last message or its result, or was given up: nothing more is read of it.
    this.answered = false;
    // Its unsettled words count as arrived, saved as they are.
    this.arrived = false;
    /** @type {string | null} */
    this.last = null;
    /** @type {Map<number, Turn>} */
    this.turns = new Map();
    this.rule = new PauseRule();
    this.commits = 0;
    this.saved = '';
    // The turns, and the last text, whose words the store holds.
    /** @type {Set<number>} */
    this.stored = new Set();
    this.lastStored = false;
  }

  get inOrder() { return [...this.turns].sort(([a], [b]) => a - b); }

  get words() {
    if (this.last !== null) return [new Words(this.last)];
    return this.inOrder.map(([, turn]) => new Words(turn.text, !turn.settled && !this.arrived));
  }

  // Words are shown settled only while the store holds them.
  get shownWords() {
    if (this.last !== null) return [new Words(this.last, !this.lastStored)];
    return this.inOrder.map(([number, turn]) => new Words(turn.text, !this.arrived && !(turn.settled && this.stored.has(number))));
  }
}

// A connection lost and the new session not yet started: its wait, and a retry of a refused opening.
class Bridge {
  /** @param {number} endsAt */
  constructor(endsAt) {
    this.endsAt = endsAt;
    /** @type {number | null} */
    this.retryAt = null;
    /** @type {string | null} */
    this.refusal = null;
  }
}

// Frames captured while no session can take them, a quick open's before its first `started` or a bridge's, and whether `end` follows them.
class Kept {
  constructor() {
    /** @type {{ number: number, energy: number }[]} */
    this.frames = [];
    this.endOwed = false;
  }
}

// One use of Talk, from the press until it ends (§5.1 to §5.5). A quick open (D-7) opens the microphone at the press and keeps
// what it captures until §4's check has passed and its first session says `started`.
export class Take {
  static takeMax = 600_000;
  static frame = 100;
  static openWait = 15_000;
  static bridgeWait = 10_000;
  static maxBridges = 3;
  static bridgeRetry = 2_000;
  static endWait = 15_000;
  // How long before the phone's midnight a take's day ends, so that a save ordered at its last deadline commits inside the day when its wake is late.
  static dayMargin = 5_000;

  // The press reads the page; refused by its day's end or the page's room, nothing opens and nothing is written. A slow open's door
  // opens with its mark; a quick open's microphone opens and its door waits for §4's check.
  /** @param {number} at @param {number} offsetSeconds @param {boolean} quick @param {() => string} mint @param {Effects} effects */
  constructor(at, offsetSeconds, quick, mint, effects) {
    /** @type {TakePhase} */
    this.phase = 'connecting';
    // Frames captured while the microphone was open, numbered from 1.
    this.captured = 0;
    this.pressedAt = at;
    // Opened quick (D-7): the microphone opened at the press, before §4's check.
    this.quick = quick;
    this.microphoneOpen = false;
    // When the microphone closed for good; null while it is open or before it opened.
    /** @type {number | null} */
    this.microphoneClosedAt = null;
    // The local day of its press, which its mark keeps, and the phone's offset at the latest step, by which its day's end is worked out.
    this.day = LocalDay.from(new Instant(at), offsetSeconds);
    this.offsetSeconds = offsetSeconds;
    // The page as the press found it, or as stored while no save of its own has written it: what Undo, and a passage emptied after a save, return to.
    /** @type {PageDocument | null} */
    this.found = null;
    this.before = '';
    // Whether the page it found was not the account's own, so that its words join the account's page wherever that has come since.
    this.claimed = false;
    /** @type {Session[]} */
    this.sessions = [];
    this.reading = new Reading();
    /** @type {Bridge | null} */
    this.bridge = null;
    this.kept = new Kept();
    /** @type {number | null} */
    this.endSentAt = null;
    /** @type {EndCause | null} */
    this.cause = null;
    /** @type {string | null} */
    this.code = null;
    this.bridges = 0;
    this.full = false;
    this.wrote = false;
    // Whether a save of its own has written the page; until one has, the store's word that a save did not land gives it its head again.
    this.pageSaved = false;
    // The Undo it offers once it has ended, which the room takes.
    /** @type {TakeUndo | null} */
    this.offer = null;
    // The page's text as the take last saved it, or found it before any save.
    this.written = '';
    // The page's text as the take last wrote it, shown once it has ended.
    this.shownAfter = '';
    this.reads(effects.held);
    const refusal = this.refusal(at);
    if (refusal !== null) {
      this.stop(refusal);
    } else if (quick) {
      this.openMicrophone(effects);
    } else {
      this.open(at, mint, effects);
      effects.save(new SaveSpoken({ day: this.day, body: null, mark: this.mark }));
    }
  }

  // §4's check of a quick open. Passed, the take reads the page only now, as a slow press does, writes its mark and opens its door;
  // refused, or with its day's end near or no room on the page, it drops what it kept.
  /** @param {boolean} passed @param {number} at @param {() => string} mint @param {Effects} effects */
  checked(passed, at, mint, effects) {
    if (!passed) return this.drop(at, 'refused', effects);
    this.reads(effects.held);
    const refusal = this.refusal(at);
    if (refusal !== null) return this.drop(at, refusal, effects);
    this.open(at, mint, effects);
    effects.save(new SaveSpoken({ day: this.day, body: null, mark: this.mark }));
  }

  // The page the take is written after, read at its press and again while no save of its own has written the page.
  /** @param {import('./talkWriting.js').HeldPage} held */
  reads(held) {
    this.found = held.page;
    this.before = held.text;
    this.claimed = held.claimed;
    this.written = this.before;
    this.shownAfter = this.before;
  }

  // A press's own refusals: within END_WAIT of its day's end, or on a page with no room for the blank line and one byte.
  /** @param {number} at @returns {EndCause | null} */
  refusal(at) {
    if (at >= this.dayEndsAt - Take.endWait) return 'dayEnd';
    const head = new Passage(this.before).head;
    if (head !== '' && utf8(head).length + 3 > PAGE_MAX_BYTES) return 'pageFull';
    return null;
  }

  // A quick open that §4's check has not answered.
  get awaitsCheck() { return this.quick && this.sessions.length === 0 && this.phase !== 'ended'; }

  // Whether its first session has said `started`: until then nothing it captured has reached the service.
  get hasStarted() { return this.sessions[0]?.started ?? false; }

  // The instant the take must end by: TAKE_MAX after the press, or END_WAIT before its day's end where that comes first.
  get mustEndBy() { return Math.min(this.pressedAt + Take.takeMax, this.dayEndsAt - Take.endWait); }

  // Its day's end: the phone's midnight that ends the day of its press, by the latest step's offset, less DAY_MARGIN.
  get dayEndsAt() { return (this.day.daysSinceEpoch + 1) * 86_400_000 - this.offsetSeconds * 1_000 - Take.dayMargin; }

  /** @returns {TakeEnd | null} */
  get takeEnd() {
    if (this.phase !== 'ended' || this.cause === null) return null;
    const last = this.sessions.at(-1);
    return {
      cause: this.cause,
      code: this.code,
      heard: last !== undefined && last.started && last.answered && !last.lost,
      turns: this.sessions.reduce((sum, session) => sum + [...session.turns.values()].filter((turn) => Passage.holdsText(turn.text)).length, 0),
      commits: this.sessions.reduce((sum, session) => sum + session.commits, 0),
      bridges: this.bridges,
    };
  }

  get current() {
    const session = this.sessions.at(-1);
    if (session === undefined) throw new RangeError('a take with no session has no current one');
    return session;
  }

  // The passage after the page's text; the page as found once a saved passage holds no text; no page while none was saved.
  /** @returns {Writing} */
  get writing() {
    const passage = new Passage(this.before, this.sessions.map((session) => this.full && session.last === null ? [new Words(session.saved)] : session.words));
    const text = passage.page;
    const page = text !== null ? { body: text, source: 'spoken' } : this.wrote ? { body: this.before, source: this.found?.source ?? 'typed' } : null;
    return { page, parts: passage.savedParts, holdsText: text !== null, fits: utf8(page?.body ?? '').length <= PAGE_MAX_BYTES };
  }

  // What its next save is spoken over, where that is not the account's page: its own page as it last saved it, or found it.
  /** @returns {PageDocument | null} */
  get typedOver() {
    return this.claimed ? new PageDocument({ body: this.written, source: this.wrote ? 'spoken' : this.found?.source ?? 'typed' }) : null;
  }

  get mark() {
    return new TalkMark({ day: this.day.text, bytesBefore: utf8(new Passage(this.before).head).length, pageDigest: TalkMark.digest(this.written),
      sessions: this.sessions.map((session) => ({ callId: session.callId, bytesSaved: utf8(session.saved).length, heardAt: session.heardAt })) });
  }

  // A quick open that has opened no session shows the page as held. Once it has ended, or the page is full, a take shows a page,
  // whose passage it lights only while that page is its own as it last saved it.
  /** @param {import('./talkWriting.js').HeldPage} held */
  shown(held) {
    if (this.quick && this.sessions.length === 0) return new ShownPage(held.text);
    const passage = new Passage(this.before, this.sessions.map((session) => session.shownWords));
    if (this.phase !== 'ended' && !this.full) return passage.shown;
    return new ShownPage(this.shownAfter, [], this.shownAfter === this.written ? passage.range(this.shownAfter) : null);
  }

  get deadlines() {
    if (this.phase === 'ended') return [];
    const due = this.reading.deadlines(this.sessions.map((session) => session.callId));
    if (this.phase !== 'ending') due.push(new Deadline(this.dayEndsAt - Take.endWait, 'dayEnd'), new Deadline(this.pressedAt + Take.takeMax, 'limit'));
    // A quick open waits BRIDGE_WAIT, no more audio than the service reads ahead of `started` (LIVE_BURST).
    if (!this.hasStarted) due.push(new Deadline(this.pressedAt + (this.quick ? Take.bridgeWait : Take.openWait), 'openWait'));
    if (this.bridge !== null) due.push(new Deadline(this.bridge.endsAt, 'bridgeWait'));
    if (this.bridge?.retryAt != null) due.push(new Deadline(this.bridge.retryAt, 'retry'));
    if (this.endSentAt !== null) due.push(new Deadline(Math.min(this.endSentAt + Take.endWait, this.dayEndsAt), 'endWait'));
    return due;
  }

  get wakeAt() { return Deadline.first(this.deadlines)?.at ?? null; }

  /** @param {string} callId */
  hears(callId) {
    const last = this.sessions.at(-1);
    return this.phase !== 'ended' && last !== undefined && last.callId === callId && last.last === null && !last.lost;
  }

  /** @param {number} at @param {() => string} mint @param {Effects} effects */
  open(at, mint, effects) {
    this.sessions.push(new Session(mint(), at));
    effects.orders.push({ kind: 'open', callId: this.current.callId });
  }

  /** @param {Effects} effects */
  openMicrophone(effects) {
    effects.orders.push({ kind: 'microphone', state: 'open' });
    this.microphoneOpen = true;
  }

  /** @param {number} at @param {Effects} effects */
  closeMicrophone(at, effects) {
    if (!this.microphoneOpen) return;
    effects.orders.push({ kind: 'microphone', state: 'closed' });
    this.microphoneOpen = false;
    this.microphoneClosedAt = at;
  }

  // A take that ends before its first `started` recorded nothing that reaches the page: the microphone closes, what it kept is
  // dropped unsent, an opening door closes and the mark it wrote is cleared. An end the person owed after the speech kept
  // is lost with it, so the drop speaks for the take.
  /** @param {number} at @param {EndCause} cause @param {Effects} effects @param {string | null} [code] */
  drop(at, cause, effects, code = null) {
    this.closeMicrophone(at, effects);
    if (this.kept.endOwed) this.cause = null;
    this.kept = new Kept();
    if (this.sessions.length > 0) {
      this.closeDoor(effects);
      this.current.door = false;
      effects.save(new SaveSpoken({ day: this.day, body: null, mark: null }));
    }
    this.stop(cause, code);
  }

  /** @param {EndCause} cause @param {string | null} [code] */
  stop(cause, code = null) {
    this.because(cause, code);
    this.phase = 'ended';
  }

  // The cause is what first ended the take; the code is the last that arrived.
  /** @param {EndCause} cause @param {string | null} [code] */
  because(cause, code = null) {
    this.cause = this.cause ?? cause;
    this.code = code ?? this.code;
  }

  // One save: the page and each part as `writing` gives them, and the mark or its clear; the caller has asked whether it fits.
  /** @param {Writing} writing @param {Effects} effects @param {{ clearing?: boolean }} [how] */
  save(writing, effects, { clearing = false } = {}) {
    /** @type {Stash} */
    const stash = { pressedAt: this.pressedAt, written: this.written, wrote: this.wrote, pageSaved: this.pageSaved,
      sessions: this.sessions.map((session) => ({ saved: session.saved, stored: new Set(session.stored), lastStored: session.lastStored })) };
    const { typedOver } = this;
    writing.parts.forEach((part, index) => {
      const session = this.sessions[index];
      if (session === undefined) return;
      session.saved = part;
      session.stored = new Set([...session.turns].filter(([, turn]) => turn.settled).map(([number]) => number));
      session.lastStored = session.last !== null;
    });
    if (writing.page !== null) {
      this.written = writing.page.body;
      this.wrote = writing.holdsText;
      this.pageSaved = true;
      this.shownAfter = Passage.holdsText(writing.page.body) ? writing.page.body : '';
    }
    effects.save(new SaveSpoken({ day: this.day, body: writing.page?.body ?? null, source: writing.page?.source ?? 'spoken', mark: clearing ? null : this.mark,
      typedOver }),
      { kind: 'take', stash });
  }

  /** @param {number} energy @param {Effects} effects */
  capture(energy, effects) {
    if (!this.microphoneOpen) return;
    this.captured += 1;
    if (this.phase === 'listening') return this.send(this.captured, energy, effects);
    this.kept.frames.push({ number: this.captured, energy });
  }

  /** @param {number} number @param {number} energy @param {Effects} effects */
  send(number, energy, effects) {
    effects.sendAudio(number);
    if (!this.current.rule.commits(energy)) return;
    effects.sent.push({ kind: 'commit' });
    this.current.commits += 1;
  }

  /** @param {TalkMessage} message @param {string} callId @param {number} at @param {() => string} mint @param {Effects} effects */
  heard(message, callId, at, mint, effects) {
    if (!this.hears(callId)) return;
    this.current.heardAt = at;
    switch (message.type) {
      case 'started': return this.started(at, effects);
      case 'text': {
        const turn = this.current.turns.get(message.turn) ?? { text: '', settled: false };
        if (!turn.settled) turn.text += message.delta;
        this.current.turns.set(message.turn, turn);
        return;
      }
      case 'turn': return this.settle(message.turn, message.text, at, effects);
      case 'ended':
      case 'failed': return this.lastMessage(message.code, message.text, at, mint, effects);
    }
  }

  // A slow open's microphone opens at its first `started`; a quick open's, and a bridge's, send what they kept, then `end` where one is owed.
  /** @param {number} at @param {Effects} effects */
  started(at, effects) {
    if (this.current.started) return this.defect(at, effects);
    this.current.started = true;
    this.bridge = null;
    if (this.sessions.length === 1 && !this.quick) {
      this.openMicrophone(effects);
      this.phase = 'listening';
      return;
    }
    const held = this.kept;
    this.kept = new Kept();
    for (const frame of held.frames) this.send(frame.number, frame.energy, effects);
    if (held.endOwed) return this.sendEnd(at, effects);
    this.phase = 'listening';
  }

  // A turn settles and is saved; a turn that would pass the page's size limit writes nothing, and the take ends with the page as saved.
  /** @param {number} number @param {string} text @param {number} at @param {Effects} effects */
  settle(number, text, at, effects) {
    this.current.turns.set(number, { text, settled: true });
    if (this.full) return;
    const writing = this.writing;
    if (!writing.fits) {
      this.full = true;
      return this.end(at, 'pageFull', effects);
    }
    this.save(writing, effects);
  }

  // A session's last message places its text; a provider's failure while listening is bridged, anything else after `started` ends the take.
  /** @param {string | null} code @param {string} text @param {number} at @param {() => string} mint @param {Effects} effects */
  lastMessage(code, text, at, mint, effects) {
    if (!this.current.started) return this.refused(code, at, effects);
    this.place(text, this.sessions.length - 1);
    if (code === 'provider_failed' && this.phase === 'listening') return this.bridgeAfterFailure(at, mint, effects);
    this.because('service', code);
    this.finish(at, effects);
  }

  // A session's last text replaces its part only when the page then fits; else its part stands as stored.
  /** @param {string} text @param {number} index */
  place(text, index) {
    const session = this.sessions[index];
    if (session === undefined) return;
    session.last = text;
    session.answered = true;
    session.lastStored = false;
    if (this.writing.fits) return;
    session.last = session.saved;
    session.lastStored = true;
  }

  // A bridge's session refused `concurrency_exhausted` is opened again BRIDGE_RETRY later; a retry at or past the wait's end never comes, the wait's end coming first.
  /** @param {string | null} code @param {number} at @param {Effects} effects */
  refused(code, at, effects) {
    this.current.door = false;
    if (code !== 'concurrency_exhausted' || this.sessions.length <= 1 || this.bridge === null) return this.giveUp(code, at, effects);
    this.bridge.refusal = code;
    this.bridge.retryAt = at + Take.bridgeRetry;
  }

  // A first session refused is dropped, since nothing was recorded; a bridge's ends the take with its words.
  /** @param {string | null} code @param {number} at @param {Effects} effects */
  giveUp(code, at, effects) {
    if (this.sessions.length <= 1) return this.drop(at, 'refused', effects, code);
    this.current.answered = true;
    this.because('bridge', code);
    this.finish(at, effects);
  }

  /** @param {string} callId @param {string} code @param {number} at @param {Effects} effects */
  unopened(callId, code, at, effects) {
    const last = this.sessions.at(-1);
    if (this.phase === 'ended' || last === undefined || last.callId !== callId || last.started) return;
    this.current.door = false;
    this.giveUp(code, at, effects);
  }

  /** @param {string} callId @param {number} at @param {Effects} effects */
  unreadable(callId, at, effects) {
    if (!this.hears(callId)) return;
    this.defect(at, effects);
  }

  // A defect closes the connection; before `started` the take is dropped, after it the words shown are saved and the mark stays.
  /** @param {number} at @param {Effects} effects */
  defect(at, effects) {
    if (!this.hasStarted) return this.drop(at, 'defect', effects);
    effects.orders.push({ kind: 'close', callId: this.current.callId });
    this.current.lost = true;
    this.because('defect');
    this.finish(at, effects);
  }

  /** @param {string} callId @param {number} at @param {() => string} mint @param {Effects} effects */
  lost(callId, at, mint, effects) {
    if (!this.hears(callId)) return;
    this.current.lost = true;
    this.current.door = false;
    if (!this.hasStarted) return this.drop(at, 'refused', effects);
    if (this.endSentAt !== null) return this.finish(at, effects);
    this.bridgeAfterLoss(at, mint, effects);
  }

  // §5.5: a lost session is read for its words, and the take bridges to a new session, which the mark gains in a write of its own.
  /** @param {number} at @param {() => string} mint @param {Effects} effects */
  bridgeAfterLoss(at, mint, effects) {
    const lost = this.current;
    if (!this.opensBridge(at, mint, effects)) return;
    this.reading.calls.push(lost.callId);
    effects.orders.push({ kind: 'read', callId: lost.callId });
    effects.save(new SaveSpoken({ day: this.day, body: null, mark: this.mark }));
  }

  // A provider's failure while listening gave the session's words in its last message: the take bridges, and saves them with the mark where the page fits.
  /** @param {number} at @param {() => string} mint @param {Effects} effects */
  bridgeAfterFailure(at, mint, effects) {
    if (!this.opensBridge(at, mint, effects)) return;
    const writing = this.writing;
    if (!writing.fits) return effects.save(new SaveSpoken({ day: this.day, body: null, mark: this.mark }));
    this.save(writing, effects);
  }

  // A new session under a new callId, MAX_BRIDGES times at most; a loss past them ends the take with its words.
  /** @param {number} at @param {() => string} mint @param {Effects} effects */
  opensBridge(at, mint, effects) {
    if (this.bridges >= Take.maxBridges) {
      this.because('bridge');
      this.finish(at, effects);
      return false;
    }
    this.bridges += 1;
    this.open(at, mint, effects);
    this.bridge = new Bridge(this.bridge?.endsAt ?? at + Take.bridgeWait);
    if (this.phase === 'listening') this.phase = 'bridging';
    return true;
  }

  // An end: the microphone closes and `end` is sent, after what was kept where a bridge or a quick open waits for `started`. Before
  // the first `started` a take is dropped unless it kept speech; leaving the foreground drops what it kept (INV-3, R-8).
  /** @param {number} at @param {EndCause} cause @param {Effects} effects */
  end(at, cause, effects) {
    if (cause === 'background' && this.bridge !== null) return this.leaveBridge(at, effects);
    if (cause === 'background' && !this.hasStarted && this.phase !== 'ended') return this.drop(at, cause, effects);
    if (this.phase === 'ending' || this.phase === 'ended') return;
    if (this.phase === 'connecting' && !PauseRule.holdsSpeech(this.kept.frames.map((frame) => frame.energy))) return this.drop(at, cause, effects);
    this.because(cause);
    this.closeMicrophone(at, effects);
    this.phase = 'ending';
    if (this.bridge !== null || !this.hasStarted) {
      this.kept.endOwed = true;
      return;
    }
    this.sendEnd(at, effects);
  }

  // INV-3, R-8: a bridge does not go on in the background; its kept frames are dropped, its opening closed, and the take ends with its words.
  /** @param {number} at @param {Effects} effects */
  leaveBridge(at, effects) {
    this.closeDoor(effects);
    this.current.lost = true;
    this.current.door = false;
    this.because('background');
    this.finish(at, effects);
  }

  /** @param {number} at @param {Effects} effects */
  sendEnd(at, effects) {
    effects.sent.push({ kind: 'end' });
    this.endSentAt = at;
  }

  // The take ends: every word shown is saved as it arrived, the mark clears once all have answered or stays for the recovery, and its Undo is offered.
  /** @param {number} at @param {Effects} effects */
  finish(at, effects) {
    this.closeMicrophone(at, effects);
    for (const session of this.sessions) session.arrived = true;
    this.phase = 'ended';
    this.bridge = null;
    this.kept = new Kept();
    this.endSentAt = null;
    this.reading = new Reading();
    const unanswered = this.sessions.some((session) => !session.answered);
    const writing = this.writing;
    if (writing.fits) this.save(writing, effects, { clearing: !unanswered });
    else effects.save(new SaveSpoken({ day: this.day, body: null, mark: unanswered ? this.mark : null }));
    this.offer = this.undo;
  }

  // Its Undo as it now stands.
  get undo() { return new TakeUndo(this.day, this.found, this.written, this.sessions.map((session) => session.callId)); }

  // A lost session's result, read as a recovery reads one: its text replaces its part, or its words stand as they arrived.
  /** @param {ResultAnswer} answer @param {string} callId @param {number} at @param {Effects} effects */
  result(answer, callId, at, effects) {
    const index = this.sessions.findIndex((session) => session.callId === callId);
    const session = this.sessions[index];
    if (this.phase === 'ended' || !this.reading.calls.includes(callId) || session === undefined) return;
    const outcome = this.reading.answer(answer, callId, at);
    if (outcome.kind === 'again') return;
    session.answered = true;
    session.arrived = true;
    if (outcome.kind === 'text') this.place(outcome.text, index);
    const writing = this.writing;
    if (writing.fits) this.save(writing, effects);
  }

  /** @param {Deadline} deadline @param {Effects} effects */
  fire(deadline, effects) {
    switch (deadline.kind) {
      case 'dayEnd': return this.end(deadline.at, 'dayEnd', effects);
      case 'limit': return this.end(deadline.at, 'limit', effects);
      case 'poll':
        effects.orders.push(this.reading.readAgain(deadline.callId));
        return;
      case 'retry':
        if (this.bridge !== null) {
          this.bridge.retryAt = null;
          this.bridge.refusal = null;
        }
        this.current.door = true;
        effects.orders.push({ kind: 'open', callId: this.current.callId });
        return;
      case 'openWait': return this.drop(deadline.at, 'refused', effects);
      case 'bridgeWait':
        this.closeDoor(effects);
        this.current.answered = true;
        this.because('bridge', this.bridge?.refusal ?? null);
        return this.finish(deadline.at, effects);
      case 'endWait':
        this.closeDoor(effects);
        this.current.lost = true;
        return this.finish(deadline.at, effects);
      case 'expiry': return;
    }
  }

  /** @param {Effects} effects */
  closeDoor(effects) {
    if (this.current.door) effects.orders.push({ kind: 'close', callId: this.current.callId });
  }

  // A step outside its day writes no page: a running or ending take ends there, `dayEnd`, waits for nothing, shows the page as stored, and clears its mark.
  /** @param {number} at @param {LocalDay} today @param {string} page @param {Effects} effects */
  leaveDay(at, today, page, effects) {
    if (this.phase === 'ended') return;
    if (this.sessions.length === 0) return this.drop(at, 'dayEnd', effects);
    this.because('dayEnd');
    this.closeMicrophone(at, effects);
    if (this.phase === 'listening') effects.sent.push({ kind: 'end' });
    this.closeDoor(effects);
    for (const session of this.sessions) session.arrived = true;
    this.phase = 'ended';
    this.bridge = null;
    this.kept = new Kept();
    this.endSentAt = null;
    this.reading = new Reading();
    effects.save(new SaveSpoken({ day: today, body: null, mark: null }));
    this.shownAfter = page;
  }

  // After an Undo the take shows the page as it was restored.
  /** @param {string} page */
  undone(page) {
    this.shownAfter = page;
  }

  // A save of the step before did not land: the take believes what the store held before its first save that did not, and shows the stored page.
  /** @param {import('./talkWriting.js').HeldPage} held @param {Stash | null} stash */
  unsaved(held, stash) {
    if (stash !== null) {
      stash.sessions.forEach((kept, index) => {
        const session = this.sessions[index];
        if (session === undefined) return;
        session.saved = kept.saved;
        session.stored = new Set(kept.stored);
        session.lastStored = kept.lastStored;
      });
      this.written = stash.written;
      this.wrote = stash.wrote;
      this.pageSaved = stash.pageSaved;
    }
    // A take that has saved no page of its own reads its head again from the page the store holds, as at its press.
    if (!this.pageSaved) this.reads(held);
    if (stash !== null && this.phase === 'ended') this.offer = this.undo;
    this.shownAfter = held.text;
  }
}

// §5.5 step 5: the sessions whose results are still to come, in the mark's order, when each is read again, and those once answered gone.
class Reading {
  constructor() {
    /** @type {string[]} */
    this.calls = [];
    /** @type {Map<string, number>} */
    this.polls = new Map();
    /** @type {Set<string>} */
    this.gone = new Set();
  }

  copy() {
    const copy = new Reading();
    copy.calls = [...this.calls];
    copy.polls = new Map(this.polls);
    copy.gone = new Set(this.gone);
    return copy;
  }

  // A message gives the text; `conflict` and a failed read are read again; a first `result_gone` once more; `call_unknown` and a second keep the part.
  /** @param {ResultAnswer} answer @param {string} callId @param {number} at @returns {{ kind: 'text', text: string } | { kind: 'kept' } | { kind: 'again' }} */
  answer(answer, callId, at) {
    if (answer.kind === 'message') {
      this.stop(callId);
      return { kind: 'text', text: answer.text };
    }
    if (answer.kind === 'callUnknown' || answer.kind === 'resultGone' && this.gone.has(callId)) {
      this.stop(callId);
      return { kind: 'kept' };
    }
    if (answer.kind === 'resultGone') this.gone.add(callId);
    this.polls.set(callId, at + TakeRecovery.resultPoll);
    return { kind: 'again' };
  }

  /** @param {string} callId */
  stop(callId) {
    this.calls = this.calls.filter((call) => call !== callId);
    this.polls.delete(callId);
  }

  /** @param {string} callId @returns {TakeOrder} */
  readAgain(callId) {
    this.polls.delete(callId);
    return { kind: 'read', callId };
  }

  /** @param {string[]} order */
  deadlines(order) {
    return [...this.polls].map(([callId, at]) => new Deadline(at, 'poll', { callId, session: Math.max(order.indexOf(callId), 0) }));
  }
}

// §5.6 a recovery of a mark with no take in memory, and the one home of the rules for reading a session's result.
export class TakeRecovery {
  static resultPoll = 5_000;
  static recoverFor = 600_000;

  // From the mark and the page as held: no mark does nothing; one of another day, of no session or that misfits is dropped; the rest are read, unless in flight.
  /** @param {number} at @param {number} offsetSeconds @param {Effects} effects @param {Set<string>} [inFlight] */
  constructor(at, offsetSeconds, effects, inFlight = new Set()) {
    /** @type {TakePhase} */
    this.phase = 'recovering';
    /** @type {RecoveryEnd | null} */
    this.recovered = null;
    // The phone's offset at the latest step, by which it reads the day.
    this.offsetSeconds = offsetSeconds;
    this.mark = effects.held.mark;
    this.reading = new Reading();
    this.answered = 0;
    const mark = this.mark;
    if (mark === null) {
      this.end('dropped');
      return;
    }
    const misfit = TalkMark.digest(effects.held.text) === mark.pageDigest && Passage.reading(effects.held.text, mark) === null;
    if (mark.day !== this.day(at).text || mark.sessions.length === 0 || misfit) {
      this.drop(at, effects);
      return;
    }
    for (const session of mark.sessions) {
      if (at >= session.heardAt + TakeRecovery.recoverFor) continue;
      this.reading.calls.push(session.callId);
      if (!inFlight.has(session.callId)) effects.orders.push({ kind: 'read', callId: session.callId });
    }
    this.settle(at, effects);
  }

  // The recovery as it stands, apart from this one: what a part believed before a save that may not land.
  /** @returns {TakeRecovery} */
  copy() {
    return Object.assign(Object.create(TakeRecovery.prototype), this, { reading: this.reading.copy() });
  }

  get deadlines() {
    const mark = this.mark;
    if (this.phase !== 'recovering' || mark === null) return [];
    const order = mark.sessions.map((session) => session.callId);
    return [...this.reading.deadlines(order), ...mark.sessions.flatMap((session, index) => this.reading.calls.includes(session.callId)
      ? [new Deadline(session.heardAt + TakeRecovery.recoverFor, 'expiry', { callId: session.callId, session: index })] : [])];
  }

  get wakeAt() { return Deadline.first(this.deadlines)?.at ?? null; }

  // A recovery shows the page as held, and where it is lit the take's passage, as its mark's head and lengths place it in that page.
  /** @param {import('./talkWriting.js').HeldPage} held @param {boolean} lit */
  shown(held, lit) {
    const passage = lit && this.mark !== null ? Passage.reading(held.text, this.mark) : null;
    if (passage === null) return new ShownPage(held.text);
    return new ShownPage(held.text, [], passage.range(held.text));
  }

  /** @param {number} at */
  day(at) { return LocalDay.from(new Instant(at), this.offsetSeconds); }

  /** @param {RecoveryEnd['cause']} cause */
  end(cause) {
    this.phase = 'recovered';
    this.reading = new Reading();
    this.recovered = { cause, answered: this.answered };
  }

  /** @param {number} at @param {Effects} effects */
  drop(at, effects) {
    effects.save(new SaveSpoken({ day: this.day(at), body: null, mark: null }));
    this.end('dropped');
  }

  /** @param {number} at @param {Effects} effects */
  settle(at, effects) {
    if (this.phase !== 'recovering' || this.reading.calls.length > 0) return;
    effects.save(new SaveSpoken({ day: this.day(at), body: null, mark: null }));
    this.end('recovered');
  }

  // Every step checks the day first, so an answer after midnight finds the mark cleared.
  /** @param {number} at @param {Effects} effects */
  checkDay(at, effects) {
    if (this.phase !== 'recovering' || this.mark === null || this.mark.day === this.day(at).text) return;
    this.drop(at, effects);
  }

  /** @param {Deadline} deadline @param {Effects} effects */
  fire(deadline, effects) {
    if (deadline.kind === 'poll') effects.orders.push(this.reading.readAgain(deadline.callId));
    if (deadline.kind === 'expiry') {
      this.reading.stop(deadline.callId);
      this.settle(deadline.at, effects);
    }
  }

  // A session's answer, and the page it wrote, if any; the mark's clearing after the last answer is a write of its own, under no guard.
  /** @param {ResultAnswer} answer @param {string} callId @param {number} at @param {Effects} effects @returns {string | null} */
  result(answer, callId, at, effects) {
    const mark = this.mark;
    if (this.phase !== 'recovering' || mark === null || !this.reading.calls.includes(callId)) return null;
    const outcome = this.reading.answer(answer, callId, at);
    if (outcome.kind !== 'text') {
      this.settle(at, effects);
      return null;
    }
    this.answered += 1;
    const written = this.replace(callId, outcome.text, mark, at, effects);
    this.settle(at, effects);
    return written;
  }

  // While the page has the mark's digest, the session's part is replaced by its text in a write guarded by that digest; a mark that does not fit is dropped.
  /** @param {string} callId @param {string} text @param {TalkMark} mark @param {number} at @param {Effects} effects */
  replace(callId, text, mark, at, effects) {
    const held = effects.held.text;
    const index = mark.sessions.findIndex((session) => session.callId === callId);
    if (TalkMark.digest(held) !== mark.pageDigest || index < 0) return null;
    const passage = Passage.reading(held, mark);
    if (passage === null) {
      this.drop(at, effects);
      return null;
    }
    passage.parts[index] = [new Words(text)];
    const page = passage.page;
    if (page === null || utf8(page).length > PAGE_MAX_BYTES) return null;
    const saved = mark.saving(page, passage.savedParts);
    effects.save(new SaveSpoken({ day: this.day(at), body: page, mark: saved, whilePage: mark.pageDigest }));
    this.mark = saved;
    return page;
  }

  // Whether a mark is the one it reads: the same sessions, each last heard at the same instant.
  /** @param {TalkMark} other */
  names(other) { return this.mark?.names(other) ?? false; }

  // The sessions it has ordered read and awaits, with no read again pending.
  get inFlight() { return new Set(this.reading.calls.filter((callId) => !this.reading.polls.has(callId))); }

  // A session whose answer was not written is read again at an instant.
  /** @param {string} callId @param {number} at */
  readAgain(callId, at) {
    this.reading.polls.set(callId, at);
  }
}
