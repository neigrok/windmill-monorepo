// Talk in the journal room (docs/design/web/journal-talk.md, 03W): the rail's Talk and Stop, the Talk line under today's words and
// the room's band, drawn from what the page's one Talk publishes; and the room's part in a take: Escape or a hidden tab ends it, a
// dialog over the room ends it as Stop does, leaving the room ends it with no band, and the room coming back recovers what a take
// left on the page. Nothing here is announced while the microphone is open: the Talk line is no live region, and the band speaks
// only once the microphone has closed.

import React, { useEffect, useState, useSyncExternalStore } from 'react';
import { AppWindow, AudioLines, LoaderCircle, Mic, X } from 'lucide-react';
import { useSyncReplica } from '../../../platform/sync/react.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { useAuth } from '../../../shell/auth/AuthProvider.jsx';
import { useSignInDoor } from '../../../shell/auth/SignInDoor.jsx';
import { talkDriverOf } from './driver.js';
import { t } from '../i18n/index.js';

const RUNNING = new Set(['connecting', 'listening', 'bridging', 'ending']);
const STOPPABLE = new Set(['connecting', 'listening', 'bridging']);
const nothing = () => () => {};
const none = () => null;

// The page's Talk as the room reads it: the driver and what it published, whether another tab runs a take on today's page, and the
// room's part in a take.
export function useTalk({ today, covered }) {
  const engine = useSyncReplica()?.engine ?? null;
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

  // Stop's time, read again each second of a take.
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!running) return undefined;
    const timer = setInterval(() => setTick((tick) => tick + 1), 1_000);
    return () => clearInterval(timer);
  }, [running]);

  const asking = snapshot?.asking === true;
  return {
    driver, snapshot, elsewhere: elsewhere && !running, running,
    // While a press is checked, the browser asks, a take runs, or another tab's take holds today's page, the page takes no typing.
    holdsPage: Boolean(snapshot?.checking) || asking || running || elsewhere,
    // While a press waits for the journal's copy, the browser asks and a take listens, the rail holds Stop alone.
    holdsRail: snapshot?.waiting === true || asking || STOPPABLE.has(snapshot?.phase),
  };
}

// The rail's last button: Talk at rest, Stop with the take's time while one runs or the browser asks, Talk disabled while a take
// finishes, a press is checked, or another tab's take runs.
export function TalkTool({ talk }) {
  const { driver, snapshot, elsewhere, holdsRail } = talk;
  if (holdsRail) {
    const time = snapshot.phase === 'listening' || snapshot.phase === 'bridging' ? takeTime(driver.now(), snapshot.pressedAt, snapshot.mustEndBy) : null;
    return (
      <button type="button" className={'journal-tool journal-talk-tool is-stop' + (time ? ' has-time' : '')}
        onClick={() => driver.end()} aria-label={t('journal.talk.stop')} aria-description={time?.spoken}>
        {time && <span className="journal-talk-time" aria-hidden="true">{time.shown}</span>}
        <span className="journal-talk-stop-mark" aria-hidden="true" />
      </button>
    );
  }
  const held = !driver || elsewhere || Boolean(snapshot?.checking) || talk.running;
  return (
    <button type="button" className={'journal-tool journal-talk-tool' + (elsewhere ? ' is-elsewhere' : '')}
      onClick={() => { if (!held) driver.press(); }} aria-disabled={held} aria-busy={Boolean(snapshot?.checking)}
      aria-label={t('journal.talk.title')} aria-description={t('journal.talk.description')}>
      <Mic size={18} strokeWidth={1.9} aria-hidden="true" />
    </button>
  );
}

// One line under today's words while the browser asks or a take runs, and as connecting while a press waits for the journal's copy:
// its icon is the state, which assistive technology reads as its label. Another tab's take adds the words that say why this page takes
// no typing.
export function TalkLine({ talk }) {
  const { snapshot, elsewhere } = talk;
  if (elsewhere) {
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
  const phase = snapshot?.asking ? 'asking' : snapshot?.waiting ? 'connecting' : snapshot?.phase;
  const states = {
    asking: { label: t('journal.talk.waiting'), look: 'is-turning' },
    connecting: { label: t('journal.talk.connecting'), look: 'is-turning' },
    listening: { label: t('journal.talk.listening'), look: 'is-level' },
    bridging: { label: t('journal.talk.listening'), look: 'is-level is-still' },
    ending: { label: t('journal.talk.finishing'), look: 'is-turning' },
  };
  const state = states[phase];
  if (!state) return null;
  const Icon = state.look === 'is-turning' ? LoaderCircle : AudioLines;
  return (
    <div className="journal-talk-line">
      <span className={`journal-talk-icon ${state.look}`} role="img" aria-label={state.label} style={{ '--talk-level': levelOf(snapshot.level) }}>
        <Icon size={18} strokeWidth={1.9} aria-hidden="true" />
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
// dismiss, and one that wrote offers Undo. A new day takes the band, but for a take the day's end itself ended.
function bandOf({ band, refusal, ended, endedWhy, stop, offersUndo, undone }, today) {
  if (band === null || (band.day !== today && ended?.end.cause !== 'dayEnd')) return null;
  if (refusal !== null) return refused(refusal);
  if (undone === true) return null;
  if (undone === false && !offersUndo) return { sentence: t('journal.talk.undoFailed'), control: 'dismiss' };
  if (ended === null) return null;
  if (!ended.opened && ended.end.cause === 'pageFull') return { sentence: t('journal.talk.refused.pageFull'), control: 'dismiss' };
  if (!ended.opened && ended.end.cause === 'dayEnd') return { sentence: t('journal.talk.refused.afterMidnight'), control: 'dismiss' };
  if (ended.end.cause === 'person' && !offersUndo) return null;
  return { sentence: endedBecause(ended.end, endedWhy, stop), control: offersUndo ? 'undo' : 'dismiss' };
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

// The take's time in Stop, on the take's own clock: elapsed since the press, and in the last minute before the take must end, the
// time left; shown as a clock, and spoken as a length where the browser can spell one.
function takeTime(now, pressedAt, mustEndBy) {
  const remaining = mustEndBy - now;
  const left = remaining <= 60_000;
  const seconds = left ? Math.ceil(Math.max(0, remaining) / 1_000) : Math.floor(Math.max(0, now - pressedAt) / 1_000);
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
