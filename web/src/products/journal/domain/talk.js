// @ts-check

import { Instant, LocalDay } from '../../../platform/domain-kit/time.js';
import { Deadline, Take, TakeRecovery } from './take.js';
import { SaveSpoken, TalkMark } from './talkWriting.js';

/** @typedef {import('./talkWriting.js').HeldPage} HeldPage */
/** @typedef {import('./talkWriting.js').ShownPage} ShownPage */
/** @typedef {import('./take.js').TakeUndo} TakeUndo */
/** @typedef {import('./take.js').Stash} Stash */
/** @typedef {'connecting' | 'listening' | 'bridging' | 'ending' | 'ended' | 'recovering' | 'recovered'} TakePhase */
/**
 * A message of the live door as a take reads it: its type, turn, words and code, nothing else.
 * @typedef {{ type: 'started' } | { type: 'text', turn: number, delta: string } | { type: 'turn', turn: number, text: string }
 *   | { type: 'ended', code: string | null, text: string } | { type: 'failed', code: string, text: string }} TalkMessage
 */
/**
 * What a read of a session's result answered (§5.5 step 5): its last message's text, the result door's refusal, or a read that failed another way.
 * @typedef {{ kind: 'message', text: string } | { kind: 'conflict' | 'resultGone' | 'callUnknown' | 'unread' }} ResultAnswer
 */
/**
 * One input of a step, by the stories' names: the person's, the device's, the service's, the connection's, a result read's, the room's or the clock's.
 * `press` is a slow open's, once §4's check has passed and the room has saved the page; `listen` is a quick open's touch (D-7), and `checked` its check.
 * `frames` are captured frames as their energies, each its own input 100 ms after the one before; `unsaved` is the store's word that a save the step
 * before ordered did not commit, the step being given the page and the mark as the store now holds them.
 * @typedef {{ kind: 'press' | 'listen' | 'end' | 'undo' | 'background' | 'microphoneTaken' | 'captureFailed' | 'recover' | 'clock' | 'unsaved' }
 *   | { kind: 'checked', passed: boolean } | { kind: 'frames', energies: number[] } | { kind: 'heard', callId: string, message: TalkMessage } | { kind: 'lost' | 'unreadable', callId: string }
 *   | { kind: 'unopened', callId: string, code: string } | { kind: 'result', callId: string, answer: ResultAnswer }} TakeInput
 */
/** @typedef {{ kind: 'microphone', state: 'open' | 'closed' } | { kind: 'close' | 'open' | 'read', callId: string }} TakeOrder the driver's orders, listed in this order of kinds */
/** @typedef {{ kind: 'audio', first: number, last: number } | { kind: 'commit' } | { kind: 'end' }} CallerFrame a frame sent on the current session's connection: captured frames by their number in the take from 1, a commit, or the end */
/**
 * What one step of Talk gives the driver: the acting part's phase, what to do and send, the page to show, the saves to run in order, and when to wake.
 * @typedef {{ phase: TakePhase | null, orders: TakeOrder[], frames: CallerFrame[], page: ShownPage | null, saves: SaveSpoken[], wakeAt: number | null }} TakeStep
 */
/**
 * What a save changed in what a part believes, which the store's word that it did not land takes back: a take's save, what the take believed the store
 * held before it; an Undo's, the offer it spent and the recovery it ended as that recovery was; a recovery's write of an answer, the recovery as it was
 * before the answer and the Undo's guard before the write moved it.
 * @typedef {{ kind: 'take', stash: Stash } | { kind: 'undo', offer: TakeUndo, ended: TakeRecovery | null }
 *   | { kind: 'answer', callId: string, before: TakeRecovery, guarded: string | null }} Belief
 */

const ORDER_RANKS = Object.freeze({ microphone: 0, close: 1, open: 2, read: 3 });

/** @param {TakeOrder} a @param {TakeOrder} b */
const sameOrder = (a, b) => a.kind === b.kind && (a.kind === 'microphone' ? b.kind === 'microphone' && a.state === b.state : b.kind !== 'microphone' && a.callId === b.callId);

// A step's saves as the store's word on them reads them: what each leaves standing, and what each changed in what a part believes.
export class Ledger {
  constructor() {
    /** @type {HeldPage[]} */
    this.leaves = [];
    /** @type {{ save: number, belief: Belief }[]} */
    this.changes = [];
  }

  /** @param {Belief} belief @param {number} save */
  note(belief, save) {
    this.changes.push({ save, belief });
  }

  // What the saves that did not land changed, the latest first; those that landed are every save up to the last that leaves the store as it is held.
  /** @param {HeldPage} held */
  takenBack(held) {
    let landed = this.leaves.length;
    while (landed > 0 && !this.leaves[landed - 1]?.same(held)) landed -= 1;
    return this.changes.filter((change) => change.save >= landed).reverse().map((change) => change.belief);
  }
}

// What one step orders, sends and saves, and the page and the mark as those saves leave them.
export class Effects {
  /** @param {HeldPage} held */
  constructor(held) {
    /** @type {TakeOrder[]} */
    this.orders = [];
    /** @type {CallerFrame[]} */
    this.sent = [];
    /** @type {SaveSpoken[]} */
    this.saves = [];
    this.held = held;
    this.ledger = new Ledger();
  }

  // One save, and what it changes in what a part believes, which the store's word that it did not land takes back.
  /** @param {SaveSpoken} save @param {Belief | null} [belief] */
  save(save, belief = null) {
    if (belief !== null) this.ledger.note(belief, this.saves.length);
    this.saves.push(save);
    this.held = this.held.applying(save);
    this.ledger.leaves.push(this.held);
  }

  /** @param {number} number */
  sendAudio(number) {
    const last = this.sent.at(-1);
    if (last?.kind === 'audio' && last.last === number - 1) this.sent[this.sent.length - 1] = { kind: 'audio', first: last.first, last: number };
    else this.sent.push({ kind: 'audio', first: number, last: number });
  }

  // The step's orders by kind, each once; an open and a close of one callId cancel, so no door opens for a session the same step closed.
  get listed() {
    const callIds = (/** @type {'open' | 'close'} */ kind) => new Set(this.orders.flatMap((order) => order.kind === kind ? [order.callId] : []));
    const opened = callIds('open');
    const closed = callIds('close');
    /** @type {TakeOrder[]} */
    const kept = [];
    for (const order of this.orders) {
      if (kept.some((other) => sameOrder(order, other))) continue;
      if ((order.kind === 'open' || order.kind === 'close') && opened.has(order.callId) && closed.has(order.callId)) continue;
      kept.push(order);
    }
    return kept.map((order, index) => ({ order, index }))
      .sort((a, b) => ORDER_RANKS[a.order.kind] - ORDER_RANKS[b.order.kind] || a.index - b.index).map(({ order }) => order);
  }
}

// Talk in the journal room: the take a press began, the recovery of a mark, the Undo an ended take offers, which part acts, and the one step of every input.
export class Talk {
  constructor() {
    /** @type {Take | null} */
    this.take = null;
    /** @type {TakeRecovery | null} */
    this.recovery = null;
    // The device's offset at the step being taken, which every part reads the day by.
    this.offsetSeconds = 0;
    /** @type {'take' | 'recovery' | null} */
    this.acting = null;
    /** @type {TakeUndo | null} */
    this.undoOffer = null;
    // The step before's saves, which the store's word on them reads.
    this.ledger = new Ledger();
  }

  // Whether an Undo would be heard: an ended take's page, as it or the recovery after it last saved it, differs from the page it found.
  get offersUndo() { return this.undoOffer?.offered ?? false; }

  // One input at its instant and the device's offset then: the store's word on the step before, the take's day, the deadlines due in their order, the input.
  /** @param {TakeInput} input @param {number} at @param {number} offsetSeconds @param {HeldPage} held @param {() => string} mint @returns {TakeStep} */
  step(input, at, offsetSeconds, held, mint) {
    const effects = new Effects(held);
    this.offsetSeconds = offsetSeconds;
    if (this.take !== null) this.take.offsetSeconds = offsetSeconds;
    if (this.recovery !== null) this.recovery.offsetSeconds = offsetSeconds;
    if (input.kind === 'unsaved') this.takeBack(at, effects);
    this.keepToDay(at, effects);
    this.advance(at, effects);
    this.hand(input, at, mint, effects);
    this.handBack();
    this.takeUndo();
    this.ledger = effects.ledger;
    const wakes = [this.take?.wakeAt ?? null, this.recovery?.wakeAt ?? null].filter((at) => at !== null);
    const step = { orders: effects.listed, frames: effects.sent, saves: effects.saves, wakeAt: wakes.length === 0 ? null : Math.min(...wakes) };
    if (this.acting === 'take' && this.take !== null) return { ...step, phase: this.take.phase, page: this.take.shown(effects.held) };
    if (this.acting === 'recovery' && this.recovery !== null) {
      return { ...step, phase: this.recovery.phase, page: this.recovery.shown(effects.held, this.lightsPassage(effects.held)) };
    }
    return { ...step, phase: null, page: null };
  }

  // Every part's deadlines take effect, the take's before the recovery's at one instant: a quick open keeps while a recovery still reads.
  /** @param {number} at @param {Effects} effects */
  advance(at, effects) {
    this.recovery?.checkDay(at, effects);
    for (let due = this.due(at); due !== null; due = this.due(at)) due.part.fire(due.deadline, effects);
    this.takeUndo();
    this.handBack();
  }

  // The first deadline due by an instant, of the take's and the recovery's, the take's first at one instant.
  /** @param {number} at */
  due(at) {
    /** @type {{ part: Take | TakeRecovery, deadline: Deadline } | null} */
    let first = null;
    for (const part of [this.take, this.recovery]) {
      const deadline = part === null ? null : Deadline.first(part.deadlines, at);
      if (part !== null && deadline !== null && (first === null || Deadline.compare(deadline, first.deadline) < 0)) first = { part, deadline };
    }
    return first;
  }

  // A save of the step before did not land: what each save that did not land changed is taken back, the latest first; then a recovery reads by the stored mark.
  /** @param {number} at @param {Effects} effects */
  takeBack(at, effects) {
    const held = effects.held;
    /** @type {Stash | null} */
    let restoring = null;
    let returned = false;
    for (const belief of this.ledger.takenBack(held)) {
      if (belief.kind === 'take') restoring = belief.stash;
      if (belief.kind === 'undo') {
        this.undoOffer = belief.offer;
        returned = true;
        if (belief.ended !== null) this.recovery = belief.ended;
      }
      if (belief.kind === 'answer') {
        const before = belief.before.copy();
        before.readAgain(belief.callId, at + TakeRecovery.resultPoll);
        this.recovery = before;
        if (belief.guarded !== null && this.undoOffer !== null) this.undoOffer.saved = belief.guarded;
      }
    }
    const take = this.take;
    take?.unsaved(held, restoring !== null && restoring.pressedAt === take.pressedAt ? restoring : null);
    this.takeUndo();
    if (returned && this.undoOffer !== null && TalkMark.digest(held.text) !== TalkMark.digest(this.undoOffer.saved)) this.undoOffer = null;
    const reading = this.recovery;
    if (reading === null || reading.phase !== 'recovering') return;
    if (held.mark !== null && reading.names(held.mark)) reading.mark = held.mark;
    else this.recovery = new TakeRecovery(at, this.offsetSeconds, effects, reading.inFlight);
  }

  // A step outside the take's day writes no page: a take running or ending ends there, and its Undo is offered no more.
  /** @param {number} at @param {Effects} effects */
  keepToDay(at, effects) {
    const today = LocalDay.from(new Instant(at), this.offsetSeconds);
    if (this.undoOffer !== null && this.undoOffer.day.text !== today.text) this.undoOffer = null;
    if (this.take !== null && this.take.day.text !== today.text) this.take.leaveDay(at, today, effects.held.text, effects);
  }

  // A recovery lights the take's passage while it is the take's own, the take's Undo is offered, and the page is as the take or that recovery last saved it.
  /** @param {HeldPage} held */
  lightsPassage(held) {
    const offer = this.undoOffer;
    if (offer === null || this.recovery === null || !offer.offered || !offer.isRecoveredBy(this.recovery)) return false;
    return held.text === offer.saved;
  }

  // An ended take hands the room its Undo.
  takeUndo() {
    if (this.take?.offer == null) return;
    this.undoOffer = this.take.offer;
    this.take.offer = null;
  }

  // A take that ended having opened no session hands the room back to a recovery that still reads.
  handBack() {
    const take = this.take;
    if (take === null || take.phase !== 'ended' || take.sessions.length > 0 || this.recovery?.phase !== 'recovering') return;
    this.acting = 'recovery';
  }

  /** @param {TakeInput} input @param {number} at @param {() => string} mint @param {Effects} effects */
  hand(input, at, mint, effects) {
    const take = this.take;
    switch (input.kind) {
      case 'press': return this.press(at, false, mint, effects);
      case 'listen': return this.press(at, true, mint, effects);
      case 'checked':
        if (!take?.awaitsCheck) return;
        take.checked(input.passed, at, mint, effects);
        return this.takeOver();
      case 'recover': return this.recover(at, effects);
      case 'undo': return this.undo(effects);
      case 'frames':
        input.energies.forEach((energy, index) => {
          if (index > 0) this.advance(at + Take.frame * index, effects);
          this.take?.capture(energy, effects);
        });
        return;
      case 'result': return this.recovery?.phase === 'recovering' ? this.answer(input.callId, input.answer, at, effects) : take?.result(input.answer, input.callId, at, effects);
      case 'end': return take?.end(at, 'person', effects);
      case 'background': return take?.end(at, 'background', effects);
      case 'microphoneTaken': return take?.end(at, 'microphone', effects);
      case 'captureFailed': return take?.end(at, 'capture', effects);
      case 'heard': return take?.heard(input.message, input.callId, at, mint, effects);
      case 'lost': return take?.lost(input.callId, at, mint, effects);
      case 'unopened': return take?.unopened(input.callId, input.code, at, effects);
      case 'unreadable': return take?.unreadable(input.callId, at, effects);
      case 'clock':
      case 'unsaved': return;
    }
  }

  // A recovery's answer moves the Undo's guard to the page it wrote while the recovery is the take's.
  /** @param {string} callId @param {ResultAnswer} answer @param {number} at @param {Effects} effects */
  answer(callId, answer, at, effects) {
    const recovery = this.recovery;
    if (recovery === null) return;
    const before = recovery.copy();
    const save = effects.saves.length;
    const guarded = this.undoOffer?.saved ?? null;
    const page = recovery.result(answer, callId, at, effects);
    if (page === null) return;
    if (this.undoOffer?.isRecoveredBy(before)) this.undoOffer.saved = page;
    effects.ledger.note({ kind: 'answer', callId, before, guarded }, save);
  }

  // A press during a take is none, and one that opens no take changes nothing else but what acts; a take that opens acts, and takes over once its door opens.
  /** @param {number} at @param {boolean} quick @param {() => string} mint @param {Effects} effects */
  press(at, quick, mint, effects) {
    if (this.take !== null && this.take.phase !== 'ended') return;
    const pressed = new Take(at, this.offsetSeconds, quick, mint, effects);
    this.take = pressed;
    if (pressed.phase === 'ended') {
      if (this.acting !== 'recovery') this.acting = 'take';
      return;
    }
    this.acting = 'take';
    this.takeOver();
  }

  // §5.1 step 2: a take whose door opens withdraws Undo and ends a recovery under way; a quick open's opens once its check has passed.
  takeOver() {
    if (this.take === null || this.take.sessions.length === 0) return;
    this.undoOffer = null;
    if (this.recovery?.phase === 'recovering') this.recovery.end('press');
  }

  // A recovery never starts while a take runs or a recovery reads, and a `recover` with no mark standing changes nothing once a part acts.
  /** @param {number} at @param {Effects} effects */
  recover(at, effects) {
    if (this.take !== null && this.take.phase !== 'ended') return;
    if (this.recovery?.phase === 'recovering') return;
    if (effects.held.mark === null && this.acting !== null) return;
    this.recovery = new TakeRecovery(at, this.offsetSeconds, effects);
    this.acting = 'recovery';
  }

  // §5.4 step 4: heard while offered and taken once, it writes only while the page is as the take or its recovery last saved it, and ends a recovery.
  /** @param {Effects} effects */
  undo(effects) {
    const offer = this.undoOffer;
    if (offer === null || !offer.offered) return;
    this.undoOffer = null;
    const digest = TalkMark.digest(offer.saved);
    if (TalkMark.digest(effects.held.text) !== digest) return;
    const ended = this.recovery?.phase === 'recovering' ? this.recovery.copy() : null;
    effects.save(new SaveSpoken({ day: offer.day, body: offer.restores?.body ?? '', source: offer.restores?.source ?? 'typed', mark: null, whilePage: digest,
      typedOver: effects.held.page ?? undefined }), { kind: 'undo', offer, ended });
    this.take?.undone(effects.held.text);
    if (ended !== null) this.recovery?.end('undo');
  }
}
