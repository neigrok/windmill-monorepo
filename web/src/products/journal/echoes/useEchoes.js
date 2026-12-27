// The account's echoes as the canvas draws them. The hook reads them again every LIVE_INTERVAL while the tab is visible, so
// one lands and leaves without a reload, and finds each passage again whenever the device's pages change (`echoPages.js`).
// Under PAGE_FLOOR pages nothing is drawn unless the server says `floorWaived`.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useSyncRecords, useSyncSession } from '../../../platform/sync/react.js';
import { track } from '../../../telemetry/beacon.js';
import { journalApi } from '../journalApi.js';
import { localDay } from '../localDay.js';
import { hopToHash } from '../openPosition.js';
import { corpus, SCOPE } from '../pages.js';
import { arrivals, locate, passageKey, standingPages } from './echoPages.js';

const PAGE_FLOOR = 20;
// The derivation behind an echo takes 10 to 17 seconds after a save, so this is the shortest wait that is not guessing.
const LIVE_INTERVAL = 15000;
// The width from which a note has room beside its page, and the only place that number lives: `JournalApp` wears the answer
// as `has-margin`, and journal.css reserves the space from that class.
const MARGIN_QUERY = '(min-width: 1240px)';

const NOTHING_ANSWERED = Object.freeze([]);
const NONE_REFUSED = new Set();
const NOTHING_ARRIVED = Object.freeze({ passages: new Set(), landings: new Map(), told: null });

function hasMarginRoom() {
  return globalThis.window?.matchMedia?.(MARGIN_QUERY).matches ?? false;
}

// The words of a day as this device holds them for `account`, and none for a day it does not hold.
function deviceBodies(session, account) {
  const bodies = new Map(corpus(session, { account }).map((page) => [page.day, page.body]));
  return (day) => bodies.get(day) ?? '';
}

// `bodyOf` answers a day's words: the device's, unless a caller hands its own.
export function useEchoes({ today = localDay(), account = null, onFly = () => {}, bodyOf = null } = {}) {
  const session = useSyncSession('journal');
  const records = useSyncRecords('journal', SCOPE);
  const [answer, setAnswer] = useState(NOTHING_ANSWERED);   // the pages the account answered, each with its matches
  const [refused, setRefused] = useState(NONE_REFUSED);     // the passages the reader found not useful, by key
  const [arrived, setArrived] = useState(NOTHING_ARRIVED);
  const [openDay, setOpenDay] = useState(null);             // the page whose echoes are open under it, where no note has room
  const [hops, setHops] = useState([]);                     // the walk, tonight first
  const [marginOpen, setMarginOpen] = useState(hasMarginRoom);

  const bodies = useMemo(() => bodyOf ?? deviceBodies(session, account), [bodyOf, session, account, records]);
  const standing = useMemo(() => standingPages(answer, bodies, refused), [answer, bodies, refused]);

  // Moves with the account and the day: a read that began before either did is dropped as it lands, so no account's words
  // are drawn on another's canvas.
  const era = useRef(0);
  // The passages that are no news: all the first answer held, and each one drawn since. Null until the account has answered.
  const known = useRef(null);
  const toldOpened = useRef(new Set());

  useEffect(() => {
    const query = window.matchMedia(MARGIN_QUERY);
    const measure = () => setMarginOpen(query.matches);
    measure();
    query.addEventListener('change', measure);
    return () => query.removeEventListener('change', measure);
  }, []);

  // Echoes are the account's, so a signed-out seat asks for none.
  const load = useCallback(() => {
    if (account === null) return;
    const mine = era.current;
    journalApi.echoes('0001-01-01', today)
      .then((reply) => {
        if (mine !== era.current) return;
        if (!reply.floorWaived && reply.pagesWritten < PAGE_FLOOR) {
          setAnswer(NOTHING_ANSWERED);
          return;
        }

        const pages = (reply.pages ?? []).filter((page) => page.matches?.length > 0);
        known.current ??= new Set(pages.flatMap(({ day, matches }) => matches.map((match) => passageKey(day, match))));
        setAnswer(pages);
      })
      .catch(() => { /* `journalApi` reports it, and what is drawn stands until the next read */ });
  }, [today, account]);

  // All of it is the account's own words, so another account or another day starts from nothing.
  useEffect(() => {
    era.current += 1;
    known.current = null;
    toldOpened.current = new Set();
    setAnswer(NOTHING_ANSWERED);
    setRefused(NONE_REFUSED);
    setArrived(NOTHING_ARRIVED);
    setOpenDay(null);
    setHops([]);
    load();
  }, [load]);

  useEffect(() => {
    if (account === null) return undefined;
    const again = () => { if (document.visibilityState === 'visible') load(); };
    const beat = setInterval(again, LIVE_INTERVAL);
    document.addEventListener('visibilitychange', again);
    window.addEventListener('focus', again);
    return () => {
      clearInterval(beat);
      document.removeEventListener('visibilitychange', again);
      window.removeEventListener('focus', again);
    };
  }, [account, load]);

  // Before the paint, so a passage that arrives is drawn as one from its first frame.
  useLayoutEffect(() => {
    const landed = known.current && arrivals(standing, known.current);
    if (!landed) return;
    landed.passages.forEach((key) => known.current.add(key));
    const [newest] = landed.days;
    setArrived(({ passages, landings }) => ({
      passages: new Set([...passages, ...landed.passages]),
      landings: new Map([...landings, ...landed.days.map((day) => [day, (landings.get(day) ?? 0) + 1])]),
      told: { day: newest, count: standing.get(newest).matches.length },
    }));
  }, [standing]);

  const pageOf = useCallback((day) => standing.get(day) ?? null, [standing]);
  const hasArrived = useCallback((day, match) => arrived.passages.has(passageKey(day, match)), [arrived]);
  // How many times something arrived beside a page since the room opened, so each arrival is drawn as one.
  const landingsOn = useCallback((day) => arrived.landings.get(day) ?? 0, [arrived]);

  // A page's echoes opened, told once a page however often a pointer crosses them.
  const tellOpened = useCallback((day) => {
    if (toldOpened.current.has(day)) return;
    toldOpened.current.add(day);
    track('journal_echo_ink', { action: 'open' });
  }, []);
  const openInk = useCallback((day) => {
    setOpenDay(day);
    tellOpened(day);
  }, [tellOpened]);
  const closeInk = useCallback(() => setOpenDay(null), []);

  // "Not useful" takes one passage off its page, and a refusal of the server's puts it back.
  const retireMatch = useCallback((day, match) => {
    track('journal_echo_dismissed');
    const key = passageKey(day, match);
    setRefused((keys) => new Set([...keys, key]));
    journalApi.dismissEcho(day, match.day).catch(() => {
      setRefused((keys) => new Set([...keys].filter((each) => each !== key)));
    });
  }, []);

  // Marked here first, and unmarked again if the server refused, since `useful` is served on the next read.
  const markUseful = useCallback((day, match) => {
    const mark = (useful) => setAnswer((pages) => pages.map((page) => (page.day !== day ? page : {
      ...page, matches: page.matches.map((each) => (each.day === match.day ? { ...each, useful } : each)),
    })));
    track('journal_echo_useful');
    mark(true);
    journalApi.echoUseful(day, match.day).catch(() => mark(false));
  }, []);

  // A position is a URL: the hop is a hash change, and the canvas loads the day and lights the passage. It goes through
  // `hopToHash` so the entry carries the hop mark, and a reload taken mid-walk opens on tonight.
  const walkTo = useCallback((triggerDay, match) => {
    const span = locate(bodies(match.day), match.text, match.occurrenceHint);
    if (!span) return;
    track('journal_echo_opened');
    journalApi.echoOpened(triggerDay, match.day).catch(() => { /* a lost signal changes nothing here */ });
    setHops((current) => {
      const trail = current.length ? current : [today];
      const seen = trail.indexOf(match.day);
      return seen >= 0 ? trail.slice(0, seen + 1) : [...trail, match.day];
    });
    setOpenDay(match.day);
    hopToHash(`#/journal/${match.day}`);
    onFly({ day: match.day, lo: span[0], hi: span[1] });
  }, [bodies, today, onFly]);

  // Stepping back onto a page already in the trail folds the trail rather than growing a loop.
  const standOn = useCallback((day) => {
    setHops((current) => {
      const seen = current.indexOf(day);
      return seen <= 0 ? [] : current.slice(0, seen + 1);
    });
    setOpenDay(null);
    hopToHash(day === today ? '#/journal' : `#/journal/${day}`);
    onFly({ day });
  }, [today, onFly]);
  const backToTonight = useCallback(() => standOn(today), [standOn, today]);

  return {
    today,
    // The space beside the column is reserved on width alone, whether or not anything stands in it: an empty margin costs a
    // reader nothing, and a canvas that moves as an echo lands costs the sentence being written (ruled 2026-09-02).
    marginOpen,
    pageOf,
    hasArrived,
    landingsOn,
    announce: arrived.told,
    // The read itself, so a test lands a reply without waiting out LIVE_INTERVAL.
    reread: load,
    openDay,
    openInk,
    closeInk,
    tellOpened,
    markUseful,
    retireMatch,
    walkTo,
    standOn,
    hops,
    backToTonight,
  };
}
