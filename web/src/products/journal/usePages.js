import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ReplicaChanged } from '../../platform/sync/engine.js';
import { useSyncRecords, useSyncReplica, useSyncSession } from '../../platform/sync/react.js';
import { captureError } from '../../telemetry/sentry.js';
import { track } from '../../telemetry/beacon.js';
import { localDay, watchLocalDay } from './localDay.js';
import { PageDocument } from './domain/page.js';
import { emptyPage, journalRoom, LocalRefusal, registerEditor, pagesOf, retireInvitation, savePage, SCOPE, writtenPages } from './pages.js';

const TYPING_PAUSE_MS = 600;

export function useToday() {
  const [today, setToday] = useState(localDay);
  useEffect(() => watchLocalDay(setToday), []);
  return today;
}

// Today's page and the days before it, from the replica this tab draws (`useSyncReplica`): nothing of another seat's while the
// shell catches up.
//
// What the editor holds and the store does not is one writing: a day, the document on the screen and the page it was typed
// over. It is `staged` until typing pauses, `sent` until its save is answered, then `saved`, or `failed` and still on the
// screen. The editor takes the store's page whenever nothing is unsaved, and settles a writing on the day it was typed on
// before it opens another.
//
// A writing belongs to the seat it was typed under, its binding, and lands in no other by itself. The one exception is a
// writing typed while no account held the replica, which goes on to the seat that stands, as all that replica held does.
export function usePages() {
  const journal = useSyncSession('journal');
  const session = useSyncExternalStore(journal.subscribe, journal.getSnapshot, journal.getSnapshot);
  const replica = useSyncReplica('journal');
  const records = useSyncRecords('journal', SCOPE);
  const today = useToday();
  const engine = replica?.engine ?? null;
  const binding = replica?.binding ?? null;
  const [unsaved, setUnsaved] = useState(null);
  const [saveTick, setSaveTick] = useState(0);
  const latest = useRef(null);
  const pause = useRef(null);
  const pages = engine ? pagesOf(engine, records) : [];
  const day = unsaved?.day ?? today;
  const page = pages.find((each) => each.day === day) ?? emptyPage(day);
  const shown = unsaved ?? page;

  const hold = useCallback((writing) => {
    clearTimeout(pause.current);
    latest.current = writing;
    setUnsaved(writing.phase === 'saved' ? null : writing);
  }, []);
  // Saves a writing once the save before it is answered. Its `next` settles to the page the words after it are typed over:
  // the document it saved, or the page it was typed over itself where it was not saved.
  const send = useCallback((writing) => {
    const sent = { ...writing, phase: 'sent' };
    sent.next = (async () => {
      const typedOver = await writing.typedOver;
      try {
        const document = await savePage(engine, { ...writing, typedOver }, writing.binding);
        if (latest.current === sent) hold({ ...sent, phase: 'saved' });
        setSaveTick((tick) => tick + 1);
        return document;
      } catch (error) {
        // Another tab may have moved the seat before this one read the move.
        if (error instanceof ReplicaChanged) await engine.refresh().catch(() => {});
        else if (error instanceof LocalRefusal) track('sync_commit', { outcome: 'refused' });
        else captureError('journal', 'journal-save', error?.stack ?? '', '/journal');
        // Words typed since hold these too.
        if (latest.current !== sent) return typedOver;

        const { meta } = engine.device.activeReplica;
        const standing = { ...writing, binding: engine.activeBinding(), isAnonymous: meta.state === 'anon', typedOver };
        const seatMoved = standing.binding !== writing.binding;
        if (seatMoved && writing.isAnonymous) {
          send(standing);
          return typedOver;
        }

        hold({ ...standing, phase: 'failed', awaitsPerson: seatMoved, isTooLong: error instanceof LocalRefusal && error.isTooLong });
        setSaveTick((tick) => tick + 1);
        return typedOver;
      }
    })();
    hold(sent);
  }, [engine, hold]);
  const flush = useCallback(() => {
    if (latest.current?.phase === 'staged') send(latest.current);
  }, [send]);

  const change = useCallback((field, value) => {
    if (!engine) return;
    // The writing this render shows, saved since or not, or one typed since; otherwise the store's page.
    const before = unsaved !== null || latest.current?.phase !== 'saved' ? latest.current : null;
    const { day: typedOn, document, refusals } = before ?? page;
    const writing = { binding, isAnonymous: replica.state === 'anon', day: typedOn, refusals, phase: 'staged',
      document: new PageDocument({ ...document.fields(), [field]: value }), typedOver: before?.next ?? (before ?? page).typedOver };
    if (field !== 'body') return send(writing);
    hold(writing);
    pause.current = setTimeout(flush, TYPING_PAUSE_MS);
  }, [engine, replica, binding, unsaved, page, hold, send, flush]);

  // A writing staged under a seat that no longer stands is settled at once, under the seat that does.
  useEffect(() => {
    if (engine && latest.current?.binding !== binding) flush();
  }, [engine, binding, flush]);
  // A writing of a day that has ended is settled before the next day's page opens; one another seat's person typed waits for a
  // change of theirs.
  useEffect(() => {
    const writing = latest.current;
    const isUnsent = writing?.phase === 'staged' || writing?.phase === 'failed';
    if (engine && isUnsent && writing.day !== today && !writing.awaitsPerson) send(writing);
  }, [engine, today, send]);
  useEffect(() => {
    const hide = () => { if (document.visibilityState === 'hidden') flush(); };
    document.addEventListener('visibilitychange', hide);
    return () => {
      document.removeEventListener('visibilitychange', hide);
      flush();
    };
  }, [flush]);
  // A page that goes is gone before a save begun then lands, so the browser asks first; whoever stays finds the words saved.
  const isUnsaved = unsaved !== null;
  useEffect(() => {
    if (!isUnsaved) return undefined;
    const leave = (event) => {
      event.preventDefault();
      flush();
    };
    window.addEventListener('beforeunload', leave);
    return () => window.removeEventListener('beforeunload', leave);
  }, [isUnsaved, flush]);

  // Saves what is typed before Talk writes the page or this tab changes its seat: whether all of it was saved.
  const settle = useCallback(async () => {
    for (;;) {
      flush();
      if (latest.current?.phase !== 'sent') return latest.current?.phase !== 'failed';
      await latest.current.next;
    }
  }, [flush]);
  useEffect(() => (engine ? registerEditor(engine, settle) : undefined), [engine, settle]);
  const retire = (field) => {
    if (engine) retireInvitation(engine, field, binding)
      .catch((error) => { if (!(error instanceof ReplicaChanged)) captureError('journal', 'journal-invitation', error?.stack ?? '', '/journal'); });
  };

  const room = engine ? journalRoom(engine, records) : null;
  const isAnonymous = replica?.state === 'anon';
  const readState = !engine ? 'loading' : isAnonymous ? 'device' : records.firstPullComplete ? 'ready' : 'failed';
  const written = writtenPages(pages);
  const { mood, energy, body } = shown.document;
  return { today: day, history: written.filter((each) => each.day < day), loading: !engine, readState,
    firstRun: room?.firstRunKnown && written.length === 0 && room.state.placeholder !== 'retired',
    scalesInvitation: room?.scaleInvitationDue ?? false, retire, settle,
    body, mood, energy, saveTick,
    saveState: saveState({ unsaved, records, isOnline: session.online, isAnonymous, isPending: engine?.device.activeReplica.entries(SCOPE).length > 0 }),
    setBody: (value) => change('body', value), setMood: (value) => change('mood', value), setEnergy: (value) => change('energy', value),
  };
}

// Where the words on the screen are, for the note beside the day.
function saveState({ unsaved, records, isOnline, isAnonymous, isPending }) {
  if (unsaved?.phase === 'failed') return unsaved.isTooLong ? 'tooLong' : 'unsaved';
  if (records.notices.some((notice) => !notice.dismissed)) return 'refused';
  if (!isOnline) return 'offline';
  return isAnonymous || isPending ? 'device' : 'saved';
}
