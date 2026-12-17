// Talk in the journal room (docs/design/web/journal-talk.md, 03TW): the rail's Talk, which a pointer presses as it goes down and may
// hold, with the lock above it while it holds, and Stop in its place once a take goes on hands-free; the Talk line in the band's place
// from the press until the last words have settled; the line under today's words in a tab whose day another tab's take holds; and the
// room's band. The room's part in a take: Escape or a hidden tab ends it, a dialog over the room ends it as Stop does, leaving the room
// ends it with no band, and the room coming back recovers what a take left on the page. Nothing is announced while the microphone is
// open: the Talk line is no live region, and the band speaks only once the microphone has closed.

import React, { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';
import { AppWindow, ChevronUp, LoaderCircle, Lock, LockOpen, Mic, X } from 'lucide-react';
import { useAskSignal } from '../../../platform/ai-services/react.js';
import { useSyncReplica } from '../../../platform/sync/react.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { useAuth } from '../../../shell/auth/AuthProvider.jsx';
import { useSignInDoor } from '../../../shell/auth/SignInDoor.jsx';
import { talkDriverOf } from './driver.js';
import { TalkFinger } from './finger.js';
import { t } from '../i18n/index.js';

const RUNNING = new Set(['connecting', 'listening', 'bridging', 'ending']);
const STOPPABLE = new Set(['connecting', 'listening', 'bridging']);
const nothing = () => () => {};
const none = () => null;

// The page's Talk as the room reads it: the driver and what it published, whether another tab runs a take on today's page, and the
// room's part in a take.
export function useTalk({ today, covered }) {
  const engine = useSyncReplica('journal')?.engine ?? null;
  const driver = engine ? talkDriverOf(engine) : null;
  const snapshot = useSyncExternalStore(driver?.subscribe ?? nothing, driver?.getSnapshot ?? none, none);
  const [elsewhere, setElsewhere] = useState(false);
  const openSignInDoor = useSignInDoor();
  const { status, confirmed } = useAuth();
  const running = RUNNING.has(snapshot?.phase);

  useEffect(() => {
    if (!driver) return undefined;
    const onKey = (event) => { if (event.key === 'Escape') driver.end(); };
    const onVisibility = () => (document.visibilityState === 'hidden' ? driver.background() : driver.recover());
    window.addEventListener('keydown', onKey);
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      window.removeEventListener('keydown', onKey);
      document.removeEventListener('visibilitychange', onVisibility);
      driver.leaveRoom();
    };
  }, [driver]);
  useEffect(() => { if (covered) driver?.end(); }, [covered, driver]);
  // Signed out is the shell's to say: a press waits for an account the shell says is signed in, and opens the door only once it says
  // the browser is signed out.
  useEffect(() => {
    driver?.shellSays(status === 'signed-in' ? 'signedIn' : status === 'ghost' && confirmed ? 'signedOut' : null);
  }, [driver, status, confirmed]);
  useEffect(() => { driver?.timeChanged(); }, [today, driver]);
  useEffect(() => driver?.tabs.watch(today, setElsewhere), [driver, today]);
  // The room opened, or another tab let today's page go: a mark a take left standing is recovered (§5.6).
  useEffect(() => { if (!elsewhere) driver?.recover(); }, [elsewhere, driver]);

  // Signed out, a press opens the Shell's door in Talk's words and goes on to the checks once the account is bound.
  const refusal = snapshot?.refusal ?? null;
  useEffect(() => {
    if (refusal?.reason !== 'signedOut' || !driver) return;
    driver.pressOnceSignedIn(true);
    openSignInDoor({ reason: { title: t('journal.talk.windmillOne'), line: t('journal.talk.signInLine') },
      onDismissed: () => driver.pressOnceSignedIn(false) });
  }, [refusal, driver, openSignInDoor]);

  // The take's time, read again each second of a take.
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!running) return undefined;
    const timer = setInterval(() => setTick((tick) => tick + 1), 1_000);
    return () => clearInterval(timer);
  }, [running]);

  const holds = holdsOf(snapshot);
  // Another tab's take holding today's page holds it here too.
  return { driver, snapshot, elsewhere: elsewhere && !running, running, holdsPage: holds.page || elsewhere, holdsRail: holds.rail };
}

// What a press and its take hold, from what the driver published: while a press is checked, waits for the journal's copy or for the
// browser's question, or a take runs, the page takes no typing; from the press until the take's microphone has closed the rail holds
// Talk alone, held while the pointer holds it, else Stop. A take that ends is no press, though a quick one's check may still run under
// it: the rail's tools come back and its line finishes.
export function holdsOf(snapshot) {
  const pressing = snapshot !== null && snapshot.phase !== 'ending'
    && (Boolean(snapshot.checking) || snapshot.waiting === true || snapshot.asking === true);
  return { pressing, page: pressing || RUNNING.has(snapshot?.phase), rail: pressing || STOPPABLE.has(snapshot?.phase) };
}

// The pointer on Talk as the rail draws it: down or not, and a hold's press and rise; and the button's handlers, which act on what the
// button is when they run, `mode`. A key and a screen reader's click, which reach the button as a click the browser made (`detail`
// 0), press as a tap; a pointer's click after a touch the finger took is the finger's, and is let go. The browser taking the
// pointer, the window losing focus, or the button leaving the page under the pointer, take the touch (TalkFinger.taken).
function useTalkFinger(driver, mode) {
  const finger = useRef(null);
  const pointed = useRef(false);
  const [down, setDown] = useState(null);
  const show = () => {
    const now = finger.current;
    setDown(now === null ? null : { press: now.press, rise: now.rise, holds: now.holds });
  };
  const lift = (ending) => {
    const now = finger.current;
    if (now === null) return;
    finger.current = null;
    ending(now);
    show();
  };
  const taken = useRef(() => {});
  taken.current = () => lift((now) => now.taken());
  useEffect(() => {
    const onBlur = () => {
      pointed.current = false;
      taken.current();
    };
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('blur', onBlur);
      taken.current();
    };
  }, [driver]);

  const handlers = {
    onPointerDown: (event) => {
      pointed.current = false;
      if (event.button !== 0 || finger.current !== null || mode.current !== 'talk') return;
      pointed.current = true;
      event.currentTarget.setPointerCapture?.(event.pointerId);
      finger.current = new TalkFinger({ driver, y: event.clientY, held: show });
      show();
    },
    onPointerMove: (event) => {
      const now = finger.current;
      if (now === null || now.press !== 'hold') return;
      if (now.moved(event.clientY)) globalThis.navigator?.vibrate?.(10);
      show();
    },
    onPointerUp: () => lift((now) => now.lifted()),
    // No click follows a pointer the browser took; one follows the capture let go at every lift.
    onPointerCancel: () => {
      pointed.current = false;
      taken.current();
    },
    onLostPointerCapture: () => taken.current(),
    onContextMenu: (event) => { if (finger.current !== null) event.preventDefault(); },
    onKeyDown: (event) => {
      if (event.repeat && (event.key === 'Enter' || event.key === ' ')) event.preventDefault();
    },
    onClick: (event) => {
      const fingers = pointed.current && event.detail > 0;
      pointed.current = false;
      if (fingers) return;
      if (mode.current === 'stop') driver.end();
      if (mode.current === 'talk') driver.press();
    },
  };
  return { down, handlers };
}

// The rail's last button: Talk at rest; held, in the lamp's border, while a pointer holds a press or a take, with the lock above it
// once the hold is down HOLD_MIN; Stop once the take goes on hands-free or the browser asks; Talk disabled while a take finishes or
// another tab's take runs. One button throughout, so the pointer and the focus stay on it as it changes.
export function TalkTool({ talk }) {
  const { driver, snapshot, elsewhere, holdsRail } = talk;
  const resting = !driver || elsewhere || talk.running || Boolean(snapshot?.checking);
  const mode = useRef('talk');
  const button = useRef(null);
  const { down, handlers } = useTalkFinger(driver, mode);
  const askSignal = useAskSignal();
  const asksToTurnOn = snapshot?.asksToTurnOn === true;
  // A press that found Talk off asks once its pointer lifted, so the lift never lands on the dialog; the focus comes back to Talk.
  useEffect(() => {
    if (!asksToTurnOn || down !== null) return;
    driver.askToTurnOn(askSignal()).then(() => button.current?.focus());
  }, [asksToTurnOn, down, driver, askSignal]);
  const held = down !== null && (holdsRail || !down.holds);
  const current = held ? 'held' : holdsRail ? 'stop' : resting ? 'resting' : 'talk';
  mode.current = current === 'held' ? 'talk' : current;
  const microphone = holdsRail && snapshot.microphoneOpen ? takeTime(driver.now(), snapshot.listeningSince, snapshot.mustEndBy) : null;
  const lock = held && down.press !== 'tap' ? down : null;
  const stop = current === 'stop';
  return (
    <>
      {lock && (
        <div className={'journal-talk-lock' + (lock.press === 'lock' ? ' is-locked' : '')} aria-hidden="true"
          style={{ '--talk-rise': lock.rise / TalkFinger.lockTravel }}>
          <span className="journal-talk-lock-ring" />
          {lock.press === 'lock' ? <Lock size={18} strokeWidth={1.9} /> : <LockOpen size={18} strokeWidth={1.9} />}
          {lock.press !== 'lock' && <ChevronUp className="journal-talk-lock-chevron" size={16} strokeWidth={1.9} />}
        </div>
      )}
      <button ref={button} type="button" {...handlers}
        className={'journal-tool journal-talk-tool' + (stop ? ' is-stop' : '') + (held ? ' is-held' : '') + (elsewhere ? ' is-elsewhere' : '')}
        aria-label={stop ? t('journal.talk.stop') : t('journal.talk.title')}
        aria-description={stop ? microphone?.spoken : t('journal.talk.description')}
        aria-pressed={held ? true : undefined} aria-disabled={current === 'resting'}>
        {stop ? <span className="journal-talk-stop-mark" aria-hidden="true" /> : <Mic size={18} strokeWidth={1.9} aria-hidden="true" />}
      </button>
    </>
  );
}

// The take's state in the band's place, from the press until its last words have settled: while the microphone is open, the
// microphone in the lamp, the level of what it just heard and the take's time, all of it ink-dim and the level flat while a bridge
// holds the audio; while it is closed, one icon alone: the microphone's outline while the browser asks, the spinner while connecting
// and finishing. The state is its accessible name and is never written; the time is its description.
export function TalkTake({ talk }) {
  const { driver, snapshot } = talk;
  if (!snapshot || talk.elsewhere) return null;
  const phase = snapshot.asking ? 'asking' : snapshot.microphoneOpen ? snapshot.phase : holdsOf(snapshot).pressing ? 'connecting'
    : snapshot.phase;
  const states = {
    asking: t('journal.talk.waiting'),
    connecting: snapshot.microphoneOpen ? t('journal.talk.listening') : t('journal.talk.connecting'),
    listening: t('journal.talk.listening'),
    bridging: t('journal.talk.listening'),
    ending: t('journal.talk.finishing'),
  };
  const label = states[phase];
  if (!label) return null;
  if (!snapshot.microphoneOpen) {
    return (
      <div className="journal-take is-closed" role="img" aria-label={label}>
        {phase === 'asking' ? <Mic className="journal-take-asking" size={22} strokeWidth={1.9} aria-hidden="true" />
          : <LoaderCircle className="journal-take-turning" size={22} strokeWidth={1.9} aria-hidden="true" />}
      </div>
    );
  }
  const bridging = phase === 'bridging';
  const time = takeTime(driver.now(), snapshot.listeningSince, snapshot.mustEndBy);
  return (
    <div className={'journal-take' + (bridging ? ' is-bridging' : '')} role="img" aria-label={label} aria-description={time.spoken}>
      <Mic className="journal-take-microphone" size={22} strokeWidth={1.9} aria-hidden="true" />
      <TakeLevel trace={snapshot.trace} flat={bridging} />
      <span className="journal-take-time" aria-hidden="true">{time.shown}</span>
    </div>
  );
}

const BAR = 3;
const BAR_GAP = 2;
const LEVEL_HEIGHT = 28;
const STILL = typeof window === 'undefined' ? null : window.matchMedia?.('(prefers-reduced-motion: reduce)') ?? null;

// The level: a bar for each frame the microphone heard, the newest at the right, as tall as its energy; drawn only from real frames,
// so a moving level is the proof that Talk listens. A bridge draws it flat across the width, and reduced motion holds it flat.
function TakeLevel({ trace, flat }) {
  const canvas = useRef(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const element = canvas.current;
    const observer = new ResizeObserver(() => setWidth(element.clientWidth));
    observer.observe(element);
    setWidth(element.clientWidth);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    const element = canvas.current;
    const scale = window.devicePixelRatio || 1;
    element.width = Math.round(width * scale);
    element.height = Math.round(LEVEL_HEIGHT * scale);
    const context = element.getContext('2d');
    if (!context) return;
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, LEVEL_HEIGHT);
    context.fillStyle = getComputedStyle(element).color;
    const bars = Math.floor((width + BAR_GAP) / (BAR + BAR_GAP));
    const still = flat || STILL?.matches === true;
    const heights = still ? Array(bars).fill(BAR) : trace.slice(-bars).map((energy) => BAR + levelOf(energy) * (LEVEL_HEIGHT - BAR));
    heights.forEach((height, index) => {
      const x = width - (heights.length - index) * (BAR + BAR_GAP) + BAR_GAP;
      const y = (LEVEL_HEIGHT - height) / 2;
      if (typeof context.roundRect !== 'function') return context.fillRect(x, y, BAR, height);
      context.beginPath();
      context.roundRect(x, y, BAR, height, BAR / 2);
      return context.fill();
    });
  }, [trace, flat, width]);
  return <canvas ref={canvas} className="journal-take-level" aria-hidden="true" />;
}

// The line under today's words in a tab whose day another tab's take holds: why this page takes no typing, read in place.
export function TalkElsewhere({ talk }) {
  if (!talk.elsewhere) return null;
  return (
    <div className="journal-talk-line">
      <span className="journal-talk-icon" aria-hidden="true"><AppWindow size={18} strokeWidth={1.9} /></span>
      <span className="journal-talk-line-words">
        <span className="journal-talk-line-state">{t('journal.talk.elsewhere')}</span>
        <span className="journal-talk-line-note">{t('journal.talk.elsewhereNote')}</span>
      </span>
    </div>
  );
}

// The room's band: one sentence and at most one control, at the foot of the canvas. It stands in a polite live region that holds
// nothing while the microphone is open. While another tab's take holds today's page, Undo is not offered; the band keeps its dismiss.
// Reload and Start are steps of a flow, told as the band's; a band dismissed tells nothing.
export function TalkBand({ talk, today }) {
  const { driver, snapshot, elsewhere } = talk;
  const band = snapshot ? bandOf(snapshot, today) : null;
  const control = band?.control === 'undo' && elsewhere ? 'dismiss' : band?.control;
  const controls = {
    undo: <button type="button" className="journal-band-action" onClick={() => driver.undo()}>{t('journal.talk.act.undo')}</button>,
    reload: (
      <button type="button" className="journal-band-action" onClick={() => { driver.followBand('reload'); window.location.reload(); }}>
        {t('journal.talk.act.reload')}
      </button>
    ),
    start: (
      <button type="button" className="journal-band-action" onClick={() => { driver.followBand('start'); driver.press(); }}>
        {t('journal.talk.act.start')}
      </button>
    ),
    dismiss: (
      <button type="button" className="journal-band-dismiss" onClick={() => driver.dismiss()} aria-label={t('journal.talk.act.dismiss')}>
        <X size={18} strokeWidth={1.9} aria-hidden="true" />
      </button>
    ),
  };
  return (
    <div role="status" aria-live="polite">
      {band && (
        <div className="journal-band">
          <p className="journal-band-sentence">{band.sentence}</p>
          {controls[control]}
        </div>
      )}
    </div>
  );
}

// What the band says, from what the driver published: a refusal is what the last press met and wins over an earlier take's end;
// signed out the door speaks instead. An Undo that wrote takes the band with it; one that wrote nothing and is no longer offered met
// a page changed elsewhere. A take the person ended before a word says nothing, any other take that wrote nothing says why with the
// dismiss, and one that wrote offers Undo; an Undo still offered for an earlier take is not this take's, which began nothing. A new
// day takes the band, but for a take the day's end itself ended.
function bandOf({ band, refusal, ended, endedWhy, stop, offersUndo, undone }, today) {
  if (band === null || (band.day !== today && ended?.end.cause !== 'dayEnd')) return null;
  if (refusal !== null) return refused(refusal);
  if (undone === true) return null;
  if (undone === false && !offersUndo) return { sentence: t('journal.talk.undoFailed'), control: 'dismiss' };
  if (ended === null) return null;
  if (!ended.started && ended.end.cause === 'pageFull') return { sentence: t('journal.talk.refused.pageFull'), control: 'dismiss' };
  if (!ended.started && ended.end.cause === 'dayEnd') return { sentence: t('journal.talk.refused.afterMidnight'), control: 'dismiss' };
  const undoes = offersUndo && ended.started;
  if (ended.end.cause === 'person' && !undoes) return null;
  return { sentence: endedBecause(ended.end, endedWhy, stop), control: undoes ? 'undo' : 'dismiss' };
}

// Why Talk cannot start, by the row of §4 that held, or the browser's answer on the microphone.
function refused(refusal) {
  switch (refusal.reason) {
    case 'signedOut': return null;
    case 'offline': return { sentence: t('journal.talk.refused.offline'), control: 'dismiss' };
    case 'updateRequired': return { sentence: t('journal.talk.refused.updateRequired'), control: 'reload' };
    // The store door the design opens here does not exist: until it does, the band says what Talk is part of.
    case 'noWindmillOne': return { sentence: t('journal.talk.windmillOne'), control: 'dismiss' };
    case 'notFunded': return { sentence: t('journal.talk.refused.notFunded'), control: 'dismiss' };
    case 'allowanceUsed': return { sentence: allowanceUsed(refusal.returnsAt), control: 'dismiss' };
    case 'anotherRequest': return { sentence: t('journal.talk.refused.anotherRequest'), control: 'dismiss' };
    case 'busy': return { sentence: t('journal.talk.refused.busy'), control: 'dismiss' };
    case 'microphone': return { sentence: t('journal.talk.refused.microphoneBlocked'), control: 'dismiss' };
    case 'noMicrophone': return { sentence: t('journal.talk.refused.noMicrophone'), control: 'dismiss' };
    case 'microphoneInUse': return { sentence: t('journal.talk.refused.microphoneInUse'), control: 'dismiss' };
    case 'needsPress': return { sentence: t('journal.talk.refused.needsPress'), control: 'start' };
    case 'unsupported': return { sentence: t('journal.talk.refused.unsupported'), control: 'dismiss' };
    default: return { sentence: t('journal.talk.refused.unavailable'), control: 'dismiss' };
  }
}

// Why a take ended, by its cause; one the service ended, by the row its code reads as, or a cut Talk has no sentence for.
function endedBecause(end, why, stop) {
  switch (end.cause) {
    case 'person': return t('journal.talk.ended.person');
    case 'limit': return t('journal.talk.ended.limit');
    case 'dayEnd': return t('journal.talk.ended.dayEnd');
    case 'background': return t('journal.talk.ended.background');
    case 'microphone': return stop === 'gone' ? t('journal.talk.ended.microphoneGone') : t('journal.talk.ended.microphoneTaken');
    case 'capture': return t('journal.talk.ended.capture');
    case 'pageFull': return t('journal.talk.ended.pageFull');
    case 'bridge': return t('journal.talk.ended.bridge');
    case 'defect': return t('journal.talk.refused.unavailable');
    default:
      if (why?.reason === 'allowanceUsed') return allowanceUsed(why.returnsAt);
      if (why?.reason === 'notFunded') return t('journal.talk.refused.notFunded');
      if (why?.reason === 'off' || why?.reason === 'defect') return t('journal.talk.refused.unavailable');
      if (why?.reason === 'busy') return t('journal.talk.refused.busy');
      if (why === null && end.code === 'idle') return t('journal.talk.ended.idle');
      return t('journal.talk.ended.cut');
  }
}

const RETURN_DAY = new Intl.DateTimeFormat(FORMAT_LOCALE, { day: 'numeric', month: 'long' });

// The allowance used, with the day its budget returns on this browser's calendar; with no day, the first sentence alone.
function allowanceUsed(returnsAt) {
  if (returnsAt === null) return t('journal.talk.refused.allowanceUsed');
  return t('journal.talk.refused.allowanceReturns', { day: RETURN_DAY.format(new Date(returnsAt)) });
}

const MINUTES = new Intl.NumberFormat(FORMAT_LOCALE);
const SECONDS = new Intl.NumberFormat(FORMAT_LOCALE, { minimumIntegerDigits: 2 });
const LENGTH = typeof Intl.DurationFormat === 'function' ? new Intl.DurationFormat(FORMAT_LOCALE, { style: 'long' }) : null;

// The take's time, on the take's own clock: elapsed since its microphone opened, and in the last minute before the take must end, the
// time left; shown as a clock, and spoken as a length where the browser can spell one.
function takeTime(now, since, mustEndBy) {
  const remaining = mustEndBy - now;
  const left = remaining <= 60_000;
  const seconds = left ? Math.ceil(Math.max(0, remaining) / 1_000) : Math.floor(Math.max(0, now - since) / 1_000);
  const clock = `${MINUTES.format(Math.floor(seconds / 60))}:${SECONDS.format(seconds % 60)}`;
  const length = LENGTH?.format({ minutes: Math.floor(seconds / 60), seconds: seconds % 60 }) ?? clock;
  return { shown: left ? t('journal.talk.left', { time: clock }) : clock, spoken: left ? t('journal.talk.left', { time: length }) : length };
}

// A frame's energy, the mean of its samples' squares, as the level's height from 0 to 1: from 60 dB below full scale to 10 below.
function levelOf(energy) {
  if (!energy) return 0;
  const decibels = 10 * Math.log10(energy / 0x40000000);
  return Math.min(1, Math.max(0, (decibels + 60) / 50));
}
