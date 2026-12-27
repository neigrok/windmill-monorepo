// A take of Talk, run in the browser (journal-talk.md §5): a press saves the room's typing and runs the check of §4, a slow open before
// its take and its microphone, a quick one (D-7) while its take's microphone keeps what it hears from the touch; from then on each
// input goes to the journal domain's `Talk` with the page as the store holds it, and the step it
// gives is carried out whole before the next input is read: its saves in order until one does not commit, then its frames, then its
// orders, then the store's word on a save that did not commit. Inputs are read one at a time, in the order they came. A take is timed
// on the store's clock read at its press and run on by the page's monotonic clock; each step reads the day by the browser's offset at
// its instant. A take runs in the one tab that holds the day's lock (§7), keeps the screen awake while it runs (R-11), and ends when
// the tab is hidden (R-5). The room draws what it publishes. Nothing it holds or tells carries a word, a level, audio, a callId or a
// pass (INV-1, INV-4).

import { AiClient } from '../../../platform/ai/client.js';
import { HttpAiTransport } from '../../../platform/ai/wire.js';
import { pageAiServices } from '../../../platform/ai-services/aiServices.js';
import { ReplicaChanged } from '../../../platform/sync/engine.js';
import { API_BASE } from '../../../shell/apiBase.js';
import { Talk } from '../domain/talk.js';
import { Take } from '../domain/take.js';
import { HeldPage } from '../domain/talkWriting.js';
import { journalRunner, SCOPE } from '../pages.js';
import { localDay } from '../../../platform/localDay.js';
import { TALK_USE, TalkAccess, TalkRefusal, TalkTelemetry } from './access.js';
import { MicrophoneCapture } from './capture.js';

// LIVENESS (§11), the live connection's own check.
const LIVENESS = 2_000;
// A take's length from the press to its microphone's last close, as `journal_talk_ended` buckets it: each bucket's last second.
const LENGTHS = [[10, '0-10'], [30, '11-30'], [60, '31-60'], [120, '61-120'], [300, '121-300'], [Infinity, '301-600']];
// The wait from the touch to the first `started`, as `journal_talk_started` buckets it: each bucket's last millisecond.
const WAITS = [[500, '0-0.5'], [1_000, '0.5-1'], [2_000, '1-2'], [5_000, '2-5'], [10_000, '5-10'], [Infinity, '10+']];
// The door's codes that say what a check's reads would: Talk unfunded, or the allowance used; the account's next press opens slow.
const UNFUNDED = new Set(['funding_required', 'subject_exhausted']);
// The energies the open microphone heard last, the newest last, which the Talk line draws.
const TRACE = 128;

// Captured frames not yet sent, by their number in the take, the oldest first: a quick open's before its first `started` and a
// bridge's after it, BRIDGE_WAIT of them at most, as much as the service reads ahead of a `started` (§5.1, §5.5 step 1).
class HeldFrames {
  static holds = Take.bridgeWait / Take.frame;

  constructor() { this.frames = []; }

  hold(bytes, number) {
    this.frames.push({ number, bytes });
    if (this.frames.length > HeldFrames.holds) this.frames.splice(0, this.frames.length - HeldFrames.holds);
  }

  // The frames a send names, taken out in order, and whether it named one no longer held.
  take(first, last) {
    const taken = this.frames.filter(({ number }) => number >= first && number <= last);
    this.frames = this.frames.filter(({ number }) => number < first || number > last);
    return { frames: taken.map(({ bytes }) => bytes), missing: taken.length < last - first + 1 };
  }
}

// A take's clock: the store's clock read at its press, and the monotonic clock then; each instant after is the first plus the time
// the second has run since, in the whole milliseconds an instant is. A store's clock read later than it moves it on to that.
class Timing {
  constructor(store, monotonic) {
    this.store = store;
    this.monotonic = monotonic;
  }

  now(monotonic) { return this.store + Math.floor(monotonic - this.monotonic); }

  // The monotonic instant at which this clock reads `instant`.
  at(instant) { return this.monotonic + instant - this.store; }

  reach(store, monotonic) {
    if (store <= this.now(monotonic)) return;
    this.store = store;
    this.monotonic = monotonic;
  }
}

// What has been told of the take in memory: that its first session said `started`, that it ended, whether the browser ever opened its
// microphone, the browser's row where a quick open's microphone would not open, the row §4's check refused a quick open with, which the
// check told itself, whether a send found its audio gone, what began each bridge, the sessions fed `started`, those whose result was
// once answered gone and those whose result stood unknown or gone and was reported, how many reads of the store failed, the capture's
// stop and the allowance the message with its code gave.
class Told {
  constructor() {
    this.began = false;
    this.ended = false;
    this.microphoneOpened = false;
    this.overflowed = false;
    this.unopened = null;
    this.checked = null;
    this.bridges = [];
    this.started = new Set();
    this.goneOnce = new Set();
    this.gone = new Set();
    this.unread = 0;
    this.stop = null;
    this.allowance = null;
  }
}

// A recovery as the driver counts it for its end (§10): the sessions its mark named, those that answered with their words, those once
// answered gone and those whose result stood unknown or gone, its writes of the page that committed; whether a save of the room's
// typing before an answer failed and was reported; and whether its end has been told.
class Recovering {
  constructor(sessions = 0, told = false) {
    this.sessions = sessions;
    this.answered = new Set();
    this.goneOnce = new Set();
    this.gone = new Set();
    this.written = 0;
    this.typingUnsaved = false;
    this.told = told;
  }

  properties(cause) {
    return { cause, sessions: String(this.sessions), answered: String(this.answered.size), gone: String(this.gone.size), written: String(this.written) };
  }
}

// The day's lock among this browser's tabs (§7): the tab that runs a take or a recovery holds `journal-talk:<day>` for the take, its
// ending and its recovery, and says so on the `journal-talk` channel; every other tab learns it from the lock's holders and the channel.
// A browser without locks runs a take in each tab that asks.
export class TabLock {
  constructor({ locks = globalThis.navigator?.locks, Channel = globalThis.BroadcastChannel, timers = globalThis } = {}) {
    Object.assign(this, { locks, timers });
    this.channel = typeof Channel === 'function' ? new Channel('journal-talk') : null;
    this.releasing = null;
    this.listeners = new Set();
    this.watching = null;
    this.poll = null;
    if (this.channel) this.channel.onmessage = () => this.look();
  }

  static nameOf(day) { return `journal-talk:${day}`; }

  hold(day) {
    if (!this.locks) return Promise.resolve(true);
    return new Promise((answer) => {
      this.locks.request(TabLock.nameOf(day), { ifAvailable: true }, (lock) => {
        if (lock === null) { answer(false); return undefined; }
        answer(true);
        this.channel?.postMessage('changed');
        return new Promise((release) => { this.releasing = release; });
      }).catch(() => answer(true));
    });
  }

  release() {
    if (this.releasing === null) return;
    this.releasing();
    this.releasing = null;
    this.timers.setTimeout(() => this.channel?.postMessage('changed'), 0);
  }

  // Whether another tab runs a take on `day`'s page, told to `listener` now and whenever it changes, looked at again every two seconds
  // while it does, since a tab that closes says nothing.
  watch(day, listener) {
    this.watching = day;
    this.listeners.add(listener);
    this.look();
    return () => {
      this.listeners.delete(listener);
      if (this.listeners.size === 0) {
        this.watching = null;
        if (this.poll !== null) this.timers.clearInterval(this.poll);
        this.poll = null;
      }
    };
  }

  async look() {
    const day = this.watching;
    if (day === null || !this.locks?.query) return;
    let elsewhere = false;
    try {
      const { held = [] } = await this.locks.query();
      elsewhere = this.releasing === null && held.some((lock) => lock.name === TabLock.nameOf(day));
    } catch { elsewhere = false; }
    if (elsewhere && this.poll === null) this.poll = this.timers.setInterval(() => this.look(), 2_000);
    if (!elsewhere && this.poll !== null) {
      this.timers.clearInterval(this.poll);
      this.poll = null;
    }
    for (const listener of this.listeners) listener(elsewhere);
  }
}

// The screen kept awake for exactly a running take (R-11), where the browser has a wake lock; nothing is shown where it has none.
export class ScreenAwake {
  constructor({ wakeLock = globalThis.navigator?.wakeLock } = {}) {
    this.wakeLock = wakeLock;
    this.kept = false;
    this.sentinel = null;
  }

  keep(kept) {
    this.kept = kept;
    if (!kept) {
      this.sentinel?.release().catch(() => {});
      this.sentinel = null;
      return;
    }
    this.wakeLock?.request('screen').then((sentinel) => {
      if (this.kept && this.sentinel === null) this.sentinel = sentinel;
      else sentinel.release().catch(() => {});
    }).catch(() => {});
  }
}

// What the room draws: the acting part's phase and page; whether a running take's microphone is open, since when on the take's clock,
// and the energies it heard last; why the last press opened no take, or the door refused one; how the last take ended, the row of its
// code and the capture's stop that ended it; whether its Undo is offered and what the last Undo did; when the take must end by; a press
// checked, waiting for the journal's copy or for the browser's question on the microphone; and the band's day.
const EMPTY = Object.freeze({ phase: null, page: null, microphoneOpen: false, listeningSince: null, trace: Object.freeze([]), refusal: null,
  ended: null, endedWhy: null, stop: null, offersUndo: false, undone: null, mustEndBy: null, checking: false, waiting: false, asking: false,
  asksToTurnOn: false, band: null });

export class TalkDriver {
  constructor({ store, access, aiServices, capture, client, telemetry, tabs, awake, clock = defaultClock(), mint = mintCallId,
    offsetSeconds = (at) => -new Date(at).getTimezoneOffset() * 60, recoversEndedTakes = true,
    connected = () => globalThis.navigator?.onLine !== false }) {
    Object.assign(this, { store, access, aiServices, capture, client, telemetry, tabs, awake, clock, mint, offsetSeconds, recoversEndedTakes,
      connected });
    this.room = null;
    // What the shell says of the account: `signedIn`, `signedOut`, or null until it has settled.
    this.shell = null;
    // A press waiting for the journal's copy looks again when this is called.
    this.looked = null;
    this.talk = new Talk();
    this.doors = new Map();
    this.reads = new Map();
    this.unsent = new HeldFrames();
    this.timer = null;
    this.seat = null;
    // The replica a take or a recovery began on: its reads and saves are that replica's, and refused once the seat has moved.
    this.binding = null;
    this.current = null;
    this.held = null;
    this.leftRoom = false;
    this.timing = null;
    this.awakeNow = false;
    this.holdsLock = false;
    this.locking = false;
    // The press in flight, `{ number, quick }`; the number of the press that began the take in memory; how that press was made (D-6);
    // the monotonic instant of the pointer's last touch on Talk, and of the touch of the press in flight, from which its wait for
    // `started` is counted; the browser's microphone a quick open asks for at the touch, answering whether it opened; and the frames
    // waiting behind a step that has not ended.
    this.pressing = null;
    this.presses = 0;
    this.takePress = null;
    this.pressedAs = 'tap';
    this.lastTouchAt = 0;
    this.touchedAt = 0;
    this.opening = Promise.resolve(true);
    this.framesWaiting = 0;
    this.told = new Told();
    this.counted = new Recovering(0, true);
    this.toldWaiting = new Set();
    this.recoveredOnce = false;
    this.seatChanging = false;
    this.signingIn = false;
    this.waitsToRecover = false;
    this.undoing = false;
    // Bumped whenever everything is let go, so a door, a read or an input that answers after belongs to nothing.
    this.generation = 0;
    this.queue = Promise.resolve();
    this.listeners = new Set();
    this.snapshot = EMPTY;
  }

  subscribe = (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  getSnapshot = () => this.snapshot;

  // The room while it is open: `settle()` saves its typing and answers whether it was saved, `takeBegan()` hears a take that opened.
  attach(room) {
    this.room = room;
    return () => { if (this.room === room) this.room = null; };
  }

  get running() { return this.talk.take !== null && this.talk.take.phase !== 'ended'; }
  get recovering() { return this.talk.recovery?.phase === 'recovering'; }

  // The take's clock while a take runs; the store's clock otherwise.
  now() {
    if (this.timing !== null && this.running) return this.timing.now(this.clock.now());
    try { return this.store.read(this.bound).at; } catch { return this.timing?.now(this.clock.now()) ?? Date.now(); }
  }

  takeNow() { return this.timing?.now(this.clock.now()) ?? 0; }

  get bound() { return this.binding ?? this.store.binding(); }

  // A press of Talk, made in the person's gesture: none while a take runs or still ends, while a press is checked, or while the seat
  // changes. A quick one (D-7) opens its take at the touch, its microphone keeping what it hears, and is let go with that take; a slow
  // one opens its take once it has passed. Then the room's typing handed over, the journal's copy waited for, the check, the browser's
  // microphone on a slow open, and the day's lock: a slow press's take opens after them, and a quick one's take hears their answer. A
  // quick press whose microphone does not open reads no check. A press that is stepped forgets what the last Undo did, so its own end
  // speaks for it. A press let go tells nothing more: no refusal, no event, and a lock it is granted after is let go. A pointer's press
  // is `touched`, its wait counted from its touch; a key's, a screen reader's and the band's from now.
  press({ touched = false } = {}) {
    if (this.pressing !== null || this.running || this.seatChanging) return;
    this.capture.prepare();
    const quick = this.aiServices.asksAt('press-talk') === null && this.access.opensQuick();
    const number = ++this.presses;
    this.pressing = { number, quick };
    this.pressedAs = 'tap';
    this.touchedAt = touched ? this.lastTouchAt : this.clock.now();
    this.signingIn = false;
    this.leftRoom = false;
    this.publish({ refusal: null, undone: null, band: null, checking: true });
    const current = () => this.pressing?.number === number;
    // A row that holds, told unless the check told it, as quick where this press's take opened the microphone at the touch: a quick
    // press's take hears it as its check's answer and drops what it kept, and a slow press's band says it.
    const refuse = (refusal, told = true) => {
      const opened = quick && this.takePress === number && this.told.microphoneOpened;
      if (told) this.telemetry.refused(refusal, 'before', { quick: opened });
      if (this.talk.take?.awaitsCheck) return this.checked(number, refusal);
      this.publish({ refusal, band: { day: localDay() } });
      return undefined;
    };
    (async () => {
      if (quick) {
        this.seat = this.store.session()?.account ?? null;
        this.binding = this.store.binding();
        if ((await this.feed({ kind: 'listen' })) === null) return refuse(new TalkRefusal('busy'));
        if (!this.running || !(await this.opening) || !current()) return undefined;
      }
      const saved = await this.room?.settle() ?? true;
      if (!current()) return undefined;
      if (!saved) return quick ? refuse(new TalkRefusal('busy')) : undefined;
      // The room's typing saved, a quick take reads the page again, so it shows and writes after that typing.
      if (quick) this.feed({ kind: 'clock' });
      const copy = await this.copyReady(current);
      if (!current()) return undefined;
      if (copy !== 'ready') return refuse(new TalkRefusal(copy));
      const refused = await this.access.check({ quick, current });
      if (!current()) return undefined;
      if (refused !== null) return refuse(refused, false);
      const session = this.store.session();
      if (session === null) return refuse(new TalkRefusal('signedOut'));
      this.seat = session.account;
      if (!quick) {
        // Talk turned on (D-7), read once the account's answers came: a press that finds it off opens no take, and the room asks.
        await this.aiServices.settled();
        if (!current()) return undefined;
        if (this.aiServices.asksAt('press-talk') !== null) {
          this.publish({ asksToTurnOn: true });
          return undefined;
        }
        this.publish({ asking: true });
        const microphone = await this.capture.acquire();
        if (!current()) return undefined;
        this.publish({ asking: false });
        if (microphone !== null) return refuse(new TalkRefusal(microphone));
      }
      const held = await this.holdDay();
      if (!current()) return undefined;
      if (!held) return refuse(new TalkRefusal('busy'));
      if (quick) return this.checked(number, null);
      this.binding = this.store.binding();
      const committed = await this.feed({ kind: 'press' });
      if (!current()) return undefined;
      if (committed === null) return refuse(new TalkRefusal('busy'));
      if (this.running) this.room?.takeBegan();
      return undefined;
    })().catch(() => {
      this.telemetry.failure('journal-talk-access', 'unexpected');
    }).finally(() => {
      if (current()) {
        this.pressing = null;
        this.publish({ checking: false, waiting: false, asking: false });
      }
      if (!this.running) this.letTakeGo();
      this.letLockGo();
    });
  }

  // §4's answer to a quick open, heard only while its press is in flight and its take waits for it: refused, the take drops what it
  // kept and the band says the row; passed, the take writes its mark, opens its door and begins. A pass the page cannot be read for
  // is busy, told as the driver's own refusal, and the take drops what it kept.
  async checked(number, refusal) {
    const waits = () => this.pressing?.number === number && this.talk.take?.awaitsCheck === true;
    if (!waits()) return;
    this.told.checked = refusal;
    const stepped = await this.feed({ kind: 'checked', passed: refusal === null });
    if (refusal !== null) return;
    if (stepped !== null) {
      if (this.running) this.room?.takeBegan();
      return;
    }
    if (!waits()) return;
    this.told.checked = new TalkRefusal('busy');
    this.telemetry.refused(this.told.checked, 'before', { quick: this.told.microphoneOpened });
    await this.feed({ kind: 'checked', passed: false });
  }

  // The ask a press that found Talk off left for the room once its pointer lifted: true once Talk is on, for the next press.
  askToTurnOn(signal) {
    this.publish({ asksToTurnOn: false });
    return this.aiServices.ask('press-talk', { signal });
  }

  // A pointer's touch on Talk, before its press: its instant, the audio context made in the gesture, and whether the browser lets audio
  // start while the pointer is still down (§7).
  touched() {
    this.lastTouchAt = this.clock.now();
    this.capture.prepare();
    return this.capture.startsWhileDown;
  }

  // How the press was made (D-6), as the pointer on Talk tells it: a hold, a hold locked, or a hold the browser's question on the
  // microphone took, which goes on as a tap. `journal_talk_ended` names it.
  pressed(as) { this.pressedAs = as; }

  // How long a press waits for the journal's copy (§4): until the account is bound and the journal's scope has been pulled whole since
  // this page loaded, its head read only after, while Talk shows what connecting shows. It answers `ready`; `signedOut` once the shell
  // says the browser is signed out; `offline` with no connection, or with no copy within OPEN_WAIT; `cancelled` for a press let go.
  async copyReady(current) {
    const deadline = this.clock.now() + Take.openWait;
    for (let copy = this.copy(); ; copy = this.copy()) {
      if (copy !== 'waiting') return copy;
      if (!this.connected() || this.clock.now() >= deadline) return 'offline';
      this.publish({ waiting: true });
      await new Promise((resolve) => {
        const timer = this.clock.setTimeout(resolve, deadline - this.clock.now());
        this.looked = () => { this.clock.clearTimeout(timer); resolve(); };
      });
      this.looked = null;
      if (!current()) return 'cancelled';
    }
  }

  // The journal's copy as a press finds it: `signedOut` as the shell says; `waiting` while no account is bound, or its scope has not
  // been pulled whole since this page loaded; `ready` otherwise, a session the server refused and a store that cannot be read among it,
  // which the check and the take's own read tell.
  copy() {
    if (this.shell === 'signedOut') return 'signedOut';
    const session = this.store.session();
    if (session === null) return 'waiting';
    if (session.paused) return 'ready';
    try { return this.store.read(this.store.binding()).whole ? 'ready' : 'waiting'; } catch { return 'ready'; }
  }

  // What the shell says of the account, as the room reads it; a press waiting for the copy looks again.
  shellSays(state) {
    this.shell = state;
    this.looked?.();
  }

  // A press the sign-in door interrupted: it goes on to the checks once the account is bound, unless the door was closed first.
  pressOnceSignedIn(waiting) { this.signingIn = waiting; }

  // A slow press let go while it waits for the copy, is checked, or the browser asks for the microphone: it opens nothing. Stop, Escape
  // and the lift of a hold tell the step the person left it at; the tab hidden or the room left, as the iPhone's app left, tell
  // nothing. A quick press is its take's, which its own end lets go.
  cancelPress({ told = false } = {}) {
    if (this.pressing === null || this.pressing.quick) return;
    const step = this.snapshot.asking ? 'asking' : this.snapshot.waiting ? 'waiting' : 'checking';
    this.pressing = null;
    this.looked?.();
    this.letTakeGo();
    this.letLockGo();
    this.publish({ checking: false, waiting: false, asking: false });
    if (told) this.telemetry.event('journal_talk_cancelled', { step });
  }

  // Whether an input that ends a take is the take's: one runs, or a quick press's take opens at an input still to be read, after which
  // the end is read.
  get ends() { return this.running || this.pressing?.quick === true; }

  // Stop, Escape, the lift of a hold or a dialog over the room: a take that runs ends, a quick press's among them, and a slow press
  // whose take has not opened is let go, so a hold lifted that soon ends silently.
  end() {
    if (this.ends) {
      this.feed({ kind: 'end' });
      return;
    }
    this.cancelPress({ told: true });
  }

  // The room was left (R-15): a take ends as Stop ends it, and its band and Undo go with the room.
  leaveRoom() {
    this.leftRoom = this.ends;
    this.signingIn = false;
    this.cancelPress();
    if (this.ends) this.feed({ kind: 'end' });
    this.publish({ band: null });
  }

  dismiss() { this.publish({ band: null, refusal: null }); }

  // The band's Reload or Start, told as the iPhone tells its band's Update and Open Settings.
  followBand(step) { this.telemetry.event('journal_talk_band', { step, door: 'band' }); }

  // The browser's offset changed, or a day ended: a running take, an ended one whose Undo is offered, or a recovery under way is stepped
  // at once.
  timeChanged() {
    if (this.running || this.talk.offersUndo || this.recovering) this.feed({ kind: 'clock' });
  }

  // The room's word that today's page may hold a take's mark (§5.6): the room opened or came back, the journal's scope was pulled, or
  // another tab let the day's page go. A recovery holds the day's lock as a take does, so no two tabs recover one page and none
  // recovers a take another tab runs; a tab that cannot take it is told again when the lock is let go.
  async recover() {
    if (this.pressing !== null || this.running || this.recovering || this.seatChanging || this.locking) return;
    this.waitsToRecover = false;
    let marked = false;
    try { marked = this.store.read(this.store.binding()).held.mark !== null; } catch { /* Nothing is recovered from a store that cannot be read. */ }
    if (!marked) return;
    if (!this.holdsLock) {
      this.locking = true;
      const held = await this.holdDay();
      this.locking = false;
      if (!held) return;
      if (this.pressing !== null || this.running || this.recovering || this.seatChanging) {
        this.letLockGo();
        return;
      }
    }
    await this.feed({ kind: 'recover' });
  }

  // The engine published: a press waiting for the journal's copy looks again, and a recovery that waited for the journal's scope or the
  // session is tried again.
  published() {
    this.looked?.();
    if (this.waitsToRecover) this.recover();
  }

  // An Undo while one is offered, told with what it came to: its write committed; the page had changed, so the offer went; the store did
  // not take it, so the offer stands; or another tab runs a take on the page (§7), so the Undo is busy and writes nothing. It holds the
  // day's lock while it writes, as a take does.
  async undo() {
    if (!this.talk.offersUndo || this.undoing) return;
    this.undoing = true;
    try {
      if (!(await this.holdDay())) {
        this.telemetry.event('journal_talk_undone', { outcome: 'busy' });
        this.publish({ refusal: new TalkRefusal('busy'), band: this.snapshot.band ?? { day: localDay() } });
        return;
      }
      const committed = await this.feed({ kind: 'undo' });
      const wrote = committed?.some((save) => save.whilePage !== null) ?? false;
      const outcome = wrote ? 'removed' : this.talk.offersUndo ? 'not_saved' : 'page_changed';
      this.telemetry.event('journal_talk_undone', { outcome });
      this.publish({ undone: wrote, band: wrote ? null : this.snapshot.band ?? { day: localDay() } });
    } finally {
      this.undoing = false;
      this.letLockGo();
    }
  }

  // R-5: the tab was hidden. The take ends and sends no audio after, a quick open dropping what it kept, and a press in flight is let
  // go.
  background() {
    this.cancelPress();
    if (this.ends) this.feed({ kind: 'background' });
  }

  // The account changes or signs out: the take's end is saved and told, as one the change forgot, and a recovery under way told as
  // one the change forgot; then everything is let go, and nothing begins until the seat is settled. A mark left standing is that
  // account's, for its recovery. The end is read in its turn among the inputs, after every one before it, and none after it is stepped.
  async seatWillChange() {
    this.seatChanging = true;
    if (this.recovering && !this.counted.told) {
      this.counted.told = true;
      this.telemetry.event('journal_talk_recovered', this.counted.properties('seat'));
    }
    const ending = this.queue.then(async () => {
      this.generation += 1;
      if (!this.running) return;
      const held = this.stored()?.held ?? this.held;
      if (held !== null) {
        const at = this.takeNow();
        for (const save of this.talk.step({ kind: 'end' }, at, this.offsetSeconds(at), held, this.mint).saves) await this.run(save);
      }
      const take = this.talk.take;
      if (take !== null) this.telemetry.event('journal_talk_ended', this.endedProperties('seat', take, null));
    }).catch(() => this.telemetry.failure('journal-talk-step', 'unexpected'));
    this.queue = ending;
    await ending;
    this.letGo();
    this.client.clearPass();
    this.talk = new Talk();
    this.takePress = null;
    this.seat = null;
    this.binding = null;
    this.held = null;
    this.timing = null;
    this.told = new Told();
    this.snapshot = EMPTY;
    this.publish({});
  }

  seatSettled() { this.seatChanging = false; }

  // One input, read after every input before it. A step that throws is reported here, once, and answers as one not stepped.
  feed(input, { frame = null, bridgedBy = null } = {}) {
    const generation = this.generation;
    if (frame !== null) this.framesWaiting += 1;
    const stepped = this.queue.then(() => {
      if (frame !== null) this.framesWaiting -= 1;
      return generation === this.generation ? this.step(input, frame, bridgedBy) : null;
    })
      .catch(() => {
        this.telemetry.failure('journal-talk-step', 'unexpected');
        return null;
      })
      .finally(() => { if (generation === this.generation) this.letLockGo(); });
    this.queue = stepped;
    return stepped;
  }

  // One input carried out whole. A press, an Undo and a check passed read the page, so one whose read fails is not stepped; the store's
  // word on a save, any other input of a running take, and a recovery's answer or wake are stepped over the page as last held. Answers
  // the saves that committed, or null where the input was not stepped.
  async step(given, frame, bridgedBy) {
    const timed = this.running;
    const reading = this.recovering;
    let input = given;
    const pressing = input.kind === 'press' || input.kind === 'listen';
    const overLastHeld = pressing || input.kind === 'undo' || (input.kind === 'checked' && input.passed) ? false
      : input.kind === 'unsaved' ? true
        : input.kind === 'result' || input.kind === 'clock' ? timed || reading : timed;
    const begins = input.kind === 'recover';
    if (begins) this.binding = this.store.binding();
    const read = this.stored(begins);
    if (begins) {
      const session = read?.held.mark ? this.store.session() : null;
      if (read === null || read.held.mark === null || session === null) return null;
      const waiting = (reason) => {
        this.waitsToRecover = true;
        if (this.recoveredOnce || this.toldWaiting.has(reason)) return;
        this.toldWaiting.add(reason);
        this.telemetry.event('journal_talk_recovery_waiting', { reason });
      };
      if (!read.whole) { waiting('scope'); return null; }
      if (session.paused) { waiting('session'); return null; }
      this.seat = session.account;
      this.counted = new Recovering(read.held.mark.sessions.length);
      this.recoveredOnce = true;
      this.told.unread = 0;
    }
    let at;
    let held;
    if (read !== null) {
      at = timed ? this.takeNow() : read.at;
      held = read.held;
    } else if (overLastHeld && this.held !== null) {
      at = this.now();
      held = this.held;
      // A recovery's answer whose read of the store failed, a quick take waiting for its check beside it or not, is stepped as a read
      // that failed: it writes nothing, and the result is read again RESULT_POLL later.
      if (reading && input.kind === 'result') input = { ...input, answer: { kind: 'unread' } };
    } else return null;
    if (pressing) {
      this.timing = new Timing(at, this.clock.now());
      this.told = new Told();
      this.current = null;
      this.takePress = this.pressing?.number ?? null;
    }
    const numbered = this.talk.take?.captured;
    const step = this.talk.step(input, at, this.offsetSeconds(at), held, this.mint);
    if (reading && input.kind === 'result' && input.answer.kind === 'message') this.counted.answered.add(input.callId);
    const take = this.talk.take;
    if (frame !== null && take !== null && take.captured !== numbered) this.unsent.hold(frame, take.captured);
    const committed = [];
    for (const save of step.saves) {
      if (!(await this.run(save))) break;
      committed.push(save);
    }
    // A recovery's own write of the page, made while it read, whatever part acts; an Undo's being the Undo's.
    const rewrote = input.kind !== 'undo' && reading && committed.some((save) => save.edit !== null);
    if (rewrote) this.counted.written += 1;
    this.send(step.frames);
    for (const order of step.orders) this.carryOut(order, bridgedBy);
    this.publishStep(step, input.kind === 'frames' ? input.energies : []);
    this.arm(step.wakeAt, at);
    if (committed.length < step.saves.length) await this.step({ kind: 'unsaved' }, null, null);
    // A recovery that ended here lets its reads go and its end is told. A take that ended here with its mark standing is recovered at
    // once.
    if (reading && !this.recovering) this.reads.clear();
    const recovered = this.talk.recovery?.recovered;
    if (!this.counted.told && !this.recovering && recovered) {
      this.counted.told = true;
      this.telemetry.event('journal_talk_recovered', this.counted.properties(recovered.cause));
    }
    const standing = committed.length > 0 ? committed.at(-1).mark !== null : this.held?.mark != null;
    if (this.recoversEndedTakes && timed && !this.running && standing && this.pressing === null && !this.seatChanging) {
      await this.step({ kind: 'recover' }, null, null);
    }
    return committed;
  }

  // The store's moment and the page and the mark as it holds them now, kept as the page last held, and a running take's clock moved on
  // to that moment where it is later. A read that fails is counted for the take's end, and the first since a press or a recovery's start
  // is reported.
  stored(askingWhole = false) {
    try {
      const read = this.store.read(this.bound);
      this.held = read.held;
      if (this.running) this.timing?.reach(read.at, this.clock.now());
      return read;
    } catch (error) {
      if (askingWhole) return null;
      this.told.unread += 1;
      if (this.told.unread === 1 && !(error instanceof ReplicaChanged)) this.telemetry.failure('journal-talk-read', 'unexpected');
      return null;
    }
  }

  // One save as the journal's action. A refusal and a failure are reported; a write its digest guards that found the page changed is
  // the race §5.6 expects, told as a refused save.
  async run(save) {
    try {
      const outcome = await this.store.run(save, this.bound);
      if (outcome.kind === 'committed') return true;
      if (outcome.kind === 'unchanged') this.telemetry.event('journal_save_refused', { reason: 'page_changed' });
      else this.telemetry.failure('journal-talk-save', 'refusal', { reason: outcome.refusal?.kind ?? 'other' });
    } catch (error) {
      if (!(error instanceof ReplicaChanged)) this.telemetry.failure('journal-talk-save', 'unexpected');
    }
    return false;
  }

  // The step's frames on the current session's connection: the audio it names from the frames held, a commit, an end.
  send(frames) {
    const connection = this.current === null ? null : this.doors.get(this.current)?.connection ?? null;
    if (connection === null) return;
    for (const sending of frames) {
      if (sending.kind === 'commit') connection.commit();
      if (sending.kind === 'end') connection.end();
      if (sending.kind !== 'audio') continue;
      const { frames: audio, missing } = this.unsent.take(sending.first, sending.last);
      if (missing && !this.told.overflowed) {
        this.told.overflowed = true;
        this.telemetry.failure('journal-talk-send', 'overflow');
      }
      for (const bytes of audio) {
        try { connection.send(bytes); } catch { this.telemetry.failure('journal-talk-send', 'malformed'); }
      }
    }
  }

  carryOut(order, bridgedBy) {
    switch (order.kind) {
      case 'microphone':
        if (order.state === 'open') this.listen();
        else this.letCaptureGo();
        return;
      case 'close':
        this.doors.get(order.callId)?.close();
        this.doors.delete(order.callId);
        return;
      case 'open': return this.open(order.callId, bridgedBy);
      case 'read': return this.readResult(order.callId);
    }
  }

  // The one timer, armed again whenever the wake, or the monotonic instant the take's clock reads it at, moved.
  arm(wakeAt, at) {
    const deadline = wakeAt === null ? null : this.running && this.timing !== null ? this.timing.at(wakeAt) : this.clock.now() + wakeAt - at;
    if (this.timer?.wakeAt === wakeAt && this.timer?.deadline === deadline) return;
    if (this.timer !== null) this.clock.clearTimeout(this.timer.handle);
    this.timer = null;
    if (wakeAt === null || deadline === null) return;
    const handle = this.clock.setTimeout(() => {
      this.timer = null;
      this.feed({ kind: 'clock' });
    }, Math.max(0, deadline - this.clock.now()));
    this.timer = { wakeAt, deadline, handle };
  }

  // The live door of a session under Talk's use (§5.1 step 2): what its opening comes to is one input, and once started, each of its
  // messages is one, until its last.
  open(callId, bridgedBy) {
    if (this.current !== null && this.current !== callId && bridgedBy !== null) this.told.bridges.push(bridgedBy);
    this.current = callId;
    this.doors.get(callId)?.close();
    this.doors.delete(callId);
    if (this.seat === null) return;
    const generation = this.generation;
    const controller = new AbortController();
    const door = { connection: null, close() { controller.abort(); this.connection?.close(); } };
    this.doors.set(callId, door);
    this.client.openLive({ callId, ...TALK_USE, liveness: LIVENESS, signal: controller.signal }).then((opening) => {
      if (controller.signal.aborted || generation !== this.generation || this.doors.get(callId) !== door) {
        if (opening.kind === 'started') opening.connection.close();
        return;
      }
      this.doors.delete(callId);
      if (opening.kind === 'started') {
        this.told.started.add(callId);
        door.connection = opening.connection;
        this.doors.set(callId, door);
      }
      if (opening.kind === 'failed') this.told.allowance = opening.end.allowance;
      if (opening.kind === 'refused') this.told.allowance = opening.failure.allowance;
      const input = TalkDriver.openingInput(opening, callId);
      if (input !== null) this.feed(input, { bridgedBy: opening.kind === 'dropped' ? opening.loss : null });
      if (opening.kind === 'started') this.readMessages(callId, door);
    });
  }

  async readMessages(callId, door) {
    const generation = this.generation;
    for (;;) {
      const message = await door.connection.next();
      if (generation !== this.generation || this.doors.get(callId) !== door) return;
      const input = TalkDriver.messageInput(message, callId);
      if (message.type === 'end' || message.type === 'lost') {
        this.doors.delete(callId);
        if (message.type === 'end') this.told.allowance = message.end.allowance;
        // A last message bridges only as the provider's failure while listening.
        if (input !== null) this.feed(input, { bridgedBy: message.type === 'end' ? 'provider_failed' : message.loss });
        return;
      }
      if (input !== null) this.feed(input);
    }
  }

  // A lost session's result (§5.5 step 5, §5.6): its answer is one input; a read the seat change, the take or the end of a recovery let
  // go is none. A session fed `started` in this page whose result stands unknown or gone is a defect reported, once a session. A recovery
  // saves typing that waits unsaved before it steps an answer with words (R-16); where that save does not commit, the answer is a read
  // that failed.
  readResult(callId) {
    if (this.seat === null) return;
    const generation = this.generation;
    const token = {};
    this.reads.set(callId, token);
    this.client.liveResult({ callId, ...TALK_USE }).then(async (result) => {
      if (generation !== this.generation || this.reads.get(callId) !== token) return;
      this.reads.delete(callId);
      let answer = TalkDriver.resultAnswer(result);
      const counted = this.recovering ? this.counted : this.told;
      const stands = answer.kind === 'callUnknown' || (answer.kind === 'resultGone' && counted.goneOnce.has(callId));
      if (answer.kind === 'resultGone') counted.goneOnce.add(callId);
      if (stands && this.told.started.has(callId) && !this.told.gone.has(callId)) {
        this.told.gone.add(callId);
        this.telemetry.failure('journal-talk-recover', 'refusal', { code: answer.kind === 'callUnknown' ? 'call_unknown' : 'result_gone' });
      }
      if (this.recovering) {
        if (stands) this.counted.gone.add(callId);
        if (answer.kind === 'message' && !(await this.room?.settle() ?? true)) {
          answer = { kind: 'unread' };
          if (!this.counted.typingUnsaved) {
            this.counted.typingUnsaved = true;
            this.telemetry.failure('journal-talk-recover', 'unsaved');
          }
        }
      }
      if (generation === this.generation) this.feed({ kind: 'result', callId, answer });
    });
  }

  // The microphone's frames, each with its one energy, and its stop. A slow open's microphone is open already; a quick open's is asked
  // of the browser here, at the touch, and one that does not open ends the take as capture failing ends one, with the browser's row
  // in the band. `opening` answers whether it opened.
  listen() {
    this.capture.listen((event) => {
      // A frame waiting behind a step that has not ended keeps its audio while BRIDGE_WAIT of them wait, as the frames held do; past
      // that only its energy is read, and a send that names it finds it gone.
      if (event.kind === 'frame') {
        this.feed({ kind: 'frames', energies: [event.energy] }, { frame: this.framesWaiting < HeldFrames.holds ? event.bytes : null });
        return;
      }
      this.told.stop = event.stop;
      this.feed({ kind: event.stop === 'failed' ? 'captureFailed' : 'microphoneTaken' });
    });
    if (this.capture.open) {
      this.told.microphoneOpened = true;
      this.opening = Promise.resolve(true);
      return;
    }
    const take = this.talk.take;
    this.opening = this.capture.acquire().then((answer) => {
      if (this.talk.take !== take || !this.running) return false;
      if (answer === null) this.told.microphoneOpened = true;
      if (answer === null || answer === 'cancelled') return answer === null;
      this.told.unopened = new TalkRefusal(answer);
      this.telemetry.refused(this.told.unopened, 'before');
      this.feed({ kind: 'captureFailed' });
      return false;
    });
  }

  // The take's microphone let go. A slow press in flight holds the microphone it asked for until it opens a take or lets go, so no step
  // of a recovery or of the take before it closes that one; a quick press's microphone is its take's.
  letCaptureGo() {
    if (this.pressing !== null && !this.pressing.quick) return;
    this.capture.release();
  }

  // Once no take runs: the microphone and the frames held for it let go.
  letTakeGo() {
    this.unsent = new HeldFrames();
    this.letCaptureGo();
  }

  // The day's lock, held already or taken now; false while another tab holds it. One granted to a press, an Undo or a recovery that was
  // let go meanwhile is let go by its own end.
  async holdDay() {
    if (!this.holdsLock) this.holdsLock = await this.tabs.hold(localDay());
    return this.holdsLock;
  }

  // The day's lock let go once nothing of Talk holds it: no press, no take, no recovery and no Undo, a take's own recovery of its mark
  // included.
  letLockGo() {
    if (!this.holdsLock || this.pressing !== null || this.running || this.recovering || this.undoing) return;
    this.tabs.release();
    this.holdsLock = false;
  }

  publish(patch) {
    this.snapshot = Object.freeze({ ...this.snapshot, ...patch });
    for (const listener of this.listeners) listener();
  }

  // What the room draws after a step; the screen awake for exactly a running take; the microphone and the frames held let go once it
  // has ended, and a quick press whose take ended let go with it, never a press after it; the microphone's opening and what it heard
  // since; and its start and its end told once each.
  publishStep(step, energies) {
    const take = this.talk.take;
    const running = this.running;
    if (running !== this.awakeNow) {
      this.awakeNow = running;
      this.awake.keep(running);
    }
    if (!running) {
      this.letTakeGo();
      if (this.pressing !== null && this.pressing.number === this.takePress) {
        this.pressing = null;
        this.looked?.();
        this.letLockGo();
        this.publish({ checking: false, waiting: false, asking: false });
      }
    }
    if (take?.hasStarted && !this.told.began) {
      this.told.began = true;
      const wait = this.clock.now() - this.touchedAt;
      this.telemetry.event('journal_talk_started', { open: take.quick ? 'quick' : 'slow', wait: WAITS.find(([upTo]) => wait <= upTo)[1] });
    }
    const patch = { phase: step.phase, page: step.page, offersUndo: this.talk.offersUndo, ...this.heard(energies),
      mustEndBy: running ? take.mustEndBy : null };
    const end = take?.takeEnd ?? null;
    if (end === null) {
      this.publish({ ...patch, ended: null, endedWhy: null, stop: null });
      return;
    }
    // The row of the end's code; a take the door refused is told as a refusal, a defect where no row names its code; a quick open the
    // check refused, by the check's row, and one whose microphone would not open, by the browser's.
    const row = end.code === null ? null : TalkRefusal.endCode(end.code, this.told.allowance);
    const why = this.told.unopened ?? this.told.checked
      ?? (end.cause === 'refused' ? row ?? new TalkRefusal(end.code === null ? 'busy' : 'defect') : row);
    const ended = { end, started: take.hasStarted };
    const stop = end.cause === 'microphone' || end.cause === 'capture' ? this.told.stop : null;
    if (this.told.ended) {
      this.publish({ ...patch, ended, endedWhy: why, stop });
      return;
    }
    this.told.ended = true;
    this.telemetry.event('journal_talk_ended', this.endedProperties(end.cause, take, end));
    // A refusal the door or the wait for `started` made: before the take while no door had opened, as a quick open's wait that ran out
    // during its check; during it once one had. The check and the browser tell their own, before the take's end.
    if (this.told.unopened === null && this.told.checked === null && end.cause === 'refused') {
      this.telemetry.refused(why, this.current === null ? 'before' : 'during', { code: end.code, quick: take.quick });
    }
    // The door found Talk unfunded or the allowance used, as a check would have: the account's next press opens slow.
    if (end.code !== null && UNFUNDED.has(end.code) && this.seat !== null) this.access.standing.keep(this.seat, false);
    const band = this.leftRoom ? null : { day: take.day.text };
    this.leftRoom = false;
    const refused = end.cause === 'refused' || this.told.unopened !== null;
    this.publish({ ...patch, ended, endedWhy: why, stop, band, refusal: refused ? why : this.snapshot.refusal });
  }

  // Whether the running take's microphone is open, a quick open's from its touch while the browser hands it over; since when on the
  // take's clock; and what it heard last with `energies` the newest.
  heard(energies) {
    const microphoneOpen = this.running && this.talk.take.microphoneOpen;
    if (!microphoneOpen) return { microphoneOpen, listeningSince: null, trace: EMPTY.trace };
    const opened = !this.snapshot.microphoneOpen;
    return { microphoneOpen, listeningSince: opened ? this.takeNow() : this.snapshot.listeningSince,
      trace: Object.freeze([...(opened ? [] : this.snapshot.trace), ...energies].slice(-TRACE)) };
  }

  // `journal_talk_ended`'s properties: how the take was pressed and opened and how it ended, its length as a bucket where the browser
  // ever opened its microphone, what began each bridge and how many reads of the store failed; and the logic's code and counts where
  // the take ended, none for one a change of seat forgot.
  endedProperties(cause, take, end) {
    const properties = { pressed: this.pressedAs, open: take.quick ? 'quick' : 'slow', cause, bridges: String(this.told.bridges.length),
      reads_failed: String(this.told.unread) };
    if (end !== null) {
      properties.turns = String(end.turns);
      properties.commits = String(end.commits);
      properties.bridges = String(end.bridges);
      if (end.code !== null) properties.code = TalkRefusal.label(end.code);
    }
    if (this.told.microphoneOpened && take.microphoneClosedAt !== null) {
      const seconds = Math.floor((take.microphoneClosedAt - take.pressedAt) / 1_000);
      properties.seconds = LENGTHS.find(([upTo]) => seconds <= upTo)[1];
    }
    if (end?.cause === 'microphone' && this.told.stop !== null) properties.microphone = this.told.stop === 'gone' ? 'gone' : 'taken';
    this.told.bridges.forEach((bridge, index) => { properties[`bridge_${index + 1}`] = bridge; });
    return properties;
  }

  // The press in flight, every door, read, the microphone, the timer, the screen's wake and the day's lock let go.
  letGo() {
    this.generation += 1;
    this.pressing = null;
    this.looked?.();
    for (const door of this.doors.values()) door.close();
    this.doors.clear();
    this.reads.clear();
    this.current = null;
    this.letTakeGo();
    if (this.holdsLock) this.tabs.release();
    this.holdsLock = false;
    if (this.timer !== null) this.clock.clearTimeout(this.timer.handle);
    this.timer = null;
    if (this.awakeNow) this.awake.keep(false);
    this.awakeNow = false;
    this.queue = Promise.resolve();
  }

  // A live door's opening as Talk reads it: a refusal with a code, that code; an upgrade refused twice, `upgrade_refused`, which reads as
  // busy; a door that never opened, offline; one that opened and was lost before its first message, lost, or unreadable where that
  // message could not be read. A cancellation the driver made is none.
  static openingInput(opening, callId) {
    switch (opening.kind) {
      case 'started': return { kind: 'heard', callId, message: { type: 'started' } };
      case 'failed': return { kind: 'heard', callId, message: { type: 'failed', code: opening.end.code ?? '', text: opening.end.text } };
      case 'refused': return { kind: 'unopened', callId, code: opening.failure.code ?? 'offline' };
      case 'lost':
        if (opening.loss === 'cancelled') return null;
        return { kind: 'unopened', callId, code: opening.loss === 'refused' ? 'upgrade_refused' : 'offline' };
      default:
        if (opening.loss === 'cancelled') return null;
        return opening.loss === 'wire' ? { kind: 'unreadable', callId } : { kind: 'lost', callId };
    }
  }

  // A message of an open session, a second `started` among them: a wire defect is unreadable, a loss the driver did not cause is lost.
  static messageInput(message, callId) {
    switch (message.type) {
      case 'started': return { kind: 'heard', callId, message: { type: 'started' } };
      case 'text': return { kind: 'heard', callId, message: { type: 'text', turn: message.turn, delta: message.delta } };
      case 'turn': return { kind: 'heard', callId, message: { type: 'turn', turn: message.turn, text: message.text } };
      case 'end':
        if (message.end.stop === 'failed') return { kind: 'heard', callId, message: { type: 'failed', code: message.end.code ?? '', text: message.end.text } };
        return { kind: 'heard', callId, message: { type: 'ended', code: message.end.code, text: message.end.text } };
      default:
        if (message.loss === 'cancelled') return null;
        return message.loss === 'wire' ? { kind: 'unreadable', callId } : { kind: 'lost', callId };
    }
  }

  // A session's result as the service read it: its last message's words, still open, gone, unknown, or not read.
  static resultAnswer(result) {
    switch (result.kind) {
      case 'answered': return { kind: 'message', text: result.end.text };
      case 'open': return { kind: 'conflict' };
      case 'gone': return { kind: 'resultGone' };
      case 'unknown': return { kind: 'callUnknown' };
      default: return { kind: 'unread' };
    }
  }
}

function defaultClock() {
  return { now: () => performance.now(), setTimeout: (callback, ms) => globalThis.setTimeout(callback, ms), clearTimeout: (handle) => globalThis.clearTimeout(handle) };
}

// A callId of 128 random bits, base64url.
function mintCallId() {
  const bytes = globalThis.crypto.getRandomValues(new Uint8Array(16));
  return btoa(String.fromCharCode(...bytes)).replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');
}

// The page's one Talk over the shell's sync engine: its store the journal's runner fenced on the seat a take began under, its check and
// its live door on the API's origin with its own AI client, the browser's microphone, the day's lock among tabs and the screen's wake.
const drivers = new WeakMap();
export function talkDriverOf(engine) {
  let driver = drivers.get(engine);
  if (driver) return driver;
  const telemetry = new TalkTelemetry();
  const client = new AiClient({ transport: new HttpAiTransport({ base: API_BASE }), telemetry: telemetry.ai });
  const session = () => {
    const meta = engine.device?.activeReplica.meta;
    return meta?.state === 'bound' ? { account: meta.account, paused: meta.authPaused === true } : null;
  };
  const store = {
    session,
    binding: () => engine.activeBinding(),
    read: (binding) => {
      if (engine.activeBinding() !== binding) throw new ReplicaChanged();
      // Whole once the journal's scope has been pulled whole since this page loaded: a copy stored before it may be stale (§5.6).
      return journalRunner(engine, binding).read(SCOPE, (read) => ({ at: read.moment.now.ms, held: HeldPage.read(read),
        whole: engine.pulledSinceStart(SCOPE) }));
    },
    run: (save, binding) => journalRunner(engine, binding).run(save),
  };
  driver = new TalkDriver({ store, client, telemetry, access: new TalkAccess({ session, client, telemetry }),
    aiServices: pageAiServices(API_BASE),
    capture: new MicrophoneCapture({ report: (step) => telemetry.failure('journal-talk-capture', step) }),
    tabs: new TabLock(), awake: new ScreenAwake() });
  // A change of seat lets everything go, but in a driver that holds nothing of a seat yet, such as a press waiting for the account to
  // bind; then a press the sign-in door interrupted goes on, and otherwise a mark is recovered. A press waiting for the journal's copy,
  // or a recovery that waited, looks again whenever the engine publishes.
  let binding = engine.activeBinding();
  engine.observeEngine(() => {
    if (engine.activeBinding() === binding) return driver.published();
    binding = engine.activeBinding();
    const seated = driver.seat !== null || driver.running || driver.recovering;
    const settled = seated ? driver.seatWillChange().then(() => driver.seatSettled()) : Promise.resolve();
    return settled.then(() => {
      if (driver.signingIn && session() !== null) return driver.press();
      driver.published();
      return driver.recover();
    });
  });
  drivers.set(engine, driver);
  return driver;
}

// The journal's hook before the seat changes: a take running in this page ends and is saved under the seat it began under.
export async function talkSeatWillChange(engine) {
  const driver = drivers.get(engine);
  if (!driver?.running && !driver?.recovering) return;
  await driver.seatWillChange();
  driver.seatSettled();
}
