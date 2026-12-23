import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ReplicaChanged } from '../../platform/sync/engine.js';
import { useSyncRecords, useSyncReplica, useSyncSession } from '../../platform/sync/react.js';
import { captureError } from '../../telemetry/sentry.js';
import { track } from '../../telemetry/beacon.js';
import { localDay, watchLocalDay } from './localDay.js';
import { holdClaims, isWritten, journalRoom, pagesOf, pageTypedOver, recoveredDrafts, retireInvitation, savePage, SCOPE } from './pages.js';
import { PageDocument } from './domain/page.js';
import { EditorDraft, JournalWriting } from './domain/writing.js';

export function useToday() {
  const [today, setToday] = useState(localDay);
  useEffect(() => watchLocalDay(setToday), []);
  return today;
}

// The journal draws the replica this tab draws (`useSyncReplica`): nothing of another seat's while the shell catches up.
// What is typed belongs to the seat it was typed under, its binding, which a re-identify keeps: a save that comes due after
// a sign-in or a sign-out moved the seat is refused (`ReplicaChanged`), told as the engine tells it, and lands in no other.
// Words typed while no account held the replica go on to the seat that stands, as all it held does when a sign-in binds it,
// and join the page of the day there; those typed under an account stay on the screen, unsaved, until the person changes them.
export function usePages() {
  const journal = useSyncSession('journal');
  const session = useSyncExternalStore(journal.subscribe, journal.getSnapshot, journal.getSnapshot);
  const replica = useSyncReplica('journal');
  const records = useSyncRecords('journal', SCOPE);
  const today = useToday();
  const [editor, setEditor] = useState(null);
  const [failure, setFailure] = useState(false);
  const [saveTick, setSaveTick] = useState(0);
  const drafts = useRef(new Map());
  const staged = useRef(null);
  const binding = replica?.binding ?? null;
  const account = replica?.account ?? null;
  const engine = replica?.engine ?? null;
  const pages = engine ? pagesOf(engine, records) : [];
  const held = pages.find((page) => page.day === today) ?? { day: today, body: '', mood: null, energy: null };
  // Words typed while no account held the replica, on their way to the seat that stands now: still the ones on the screen.
  const moving = Boolean(editor) && editor.binding !== binding && editor.account === null && !editor.saved && !editor.failed;
  const unsaved = moving || editor?.binding === binding && !editor.saved && !editor.recovered;
  const shown = unsaved ? editor.doc : held;
  const show = useCallback((writing) => {
    clearTimeout(staged.current?.timer);
    drafts.current.set(writing.binding, writing);
    setEditor(writing); setFailure(false);
  }, []);
  // What a save that did not land leaves. A seat change may refuse words before this tab has read the move, so it reads the
  // store first. Words typed while no account held the replica are answered as the writing to save next, under the seat that
  // stands, unless they have been typed on there. Those typed under an account stay on the screen, unsaved, for the person's
  // next change (spec §7), which joins the page of the seat that stands, never shown under them, unless that seat holds a
  // writing of its own.
  const refused = useCallback(async (writing, error, typedOver) => {
    if (error instanceof ReplicaChanged) await engine.refresh().catch(() => {});
    const standing = engine.activeBinding();
    if (!(error instanceof ReplicaChanged) || standing === writing.binding) {
      writing.failed = true;
      if (drafts.current.get(writing.binding) === writing && standing === writing.binding) setFailure(true);
      if (!(error instanceof ReplicaChanged)) captureError('journal', 'journal-save', error?.stack ?? '', '/journal');
      return null;
    }

    if (drafts.current.get(writing.binding) !== writing) return null;
    drafts.current.delete(writing.binding);
    if (writing.account === null) {
      return { binding: standing, account: engine.device.activeReplica.meta.account ?? null, doc: writing.doc, saved: false,
        carriedFrom: writing.carriedFrom, priorDraft: writing.priorDraft, typedOver: Promise.resolve(typedOver) };
    }

    if (drafts.current.has(standing)) return null;
    const kept = { binding: standing, account: writing.account, doc: writing.doc, saved: false, failed: true,
      typedOver: Promise.resolve(typedOver ?? new PageDocument()), typedUnder: writing.binding };
    drafts.current.set(standing, kept);
    setEditor(kept); setFailure(true);
    return null;
  }, [engine]);
  // Sends a writing once the save it follows has settled. Its `saving` settles to the claimed page the next words are typed
  // over (`savePage`): its own words once they are saved, else the page they were typed over themselves.
  const persist = useCallback(function send(writing, previous = null) {
    show(writing);
    staged.current = null;
    const save = async (typedOver) => {
      if (engine.activeBinding() !== writing.binding) {
        track('sync_commit', { outcome: 'not-writable' });
        throw new ReplicaChanged();
      }
      const retained = engine.readDeviceRows('journal')[EditorDraft.key];
      let priorDraft = writing.priorDraft ?? null;
      if (priorDraft && previous?.saved && !retained) priorDraft = null;
      const previousDocument = previous && { body: previous.doc.body, mood: previous.doc.mood, energy: previous.doc.energy, source: previous.doc.source };
      const matchesPrevious = previousDocument && Object.entries(previousDocument).every(([field, value]) => retained?.document[field] === value);
      if (priorDraft && retained?.day === writing.doc.day && matchesPrevious) priorDraft = null;
      if (!priorDraft && retained && writing.carriedFrom && retained.day === writing.carriedFrom) {
        if (!matchesPrevious) throw new Error('journal-draft-changed');
        priorDraft = retained;
      }
      return savePage(engine, writing.doc, { binding: writing.binding, priorDraft, typedOver });
    };
    const settled = (next) => {
      writing.saved = true;
      if (drafts.current.get(writing.binding) === writing) {
        drafts.current.delete(writing.binding);
        if (engine.activeBinding() === writing.binding) { setEditor(null); setFailure(false); }
      }
      setSaveTick((tick) => tick + 1);
      return next;
    };
    writing.pending = true;
    writing.saving = Promise.resolve(writing.typedOver).then(async (typedOver) => {
      try {
        return settled(await save(typedOver));
      } catch (error) {
        const next = await refused(writing, error, typedOver);
        if (next) send(next);
        return typedOver;
      } finally { writing.pending = false; }
    });
  }, [engine, show, refused]);
  // A staged writing shows at once and reaches the engine 600 ms after the last keystroke, or on the next flush.
  const flush = useCallback(() => {
    if (staged.current) persist(staged.current.writing, staged.current.previous);
  }, [persist]);
  // A writing staged under a seat that no longer stands goes to the engine at once, which refuses it, so its words are
  // settled under the seat that stands without the 600 ms of that seat's own page between.
  useEffect(() => {
    if (engine && staged.current && staged.current.writing.binding !== binding) flush();
  }, [engine, binding, flush]);
  const stage = useCallback((writing, previous) => {
    show(writing);
    staged.current = { writing, previous, timer: setTimeout(flush, 600) };
  }, [show, flush]);
  // The last writing the engine was given: a staged one was never sent, so the one it is staged behind.
  const sentBefore = useCallback((writing) => (writing && staged.current?.writing === writing ? staged.current.previous : writing), []);
  // What was typed, handed over before Talk writes the page: the staged writing sent, and whether the last one sent was saved. A draft
  // recovered from storage was never typed here and holds nothing back.
  const settle = useCallback(async () => {
    flush();
    const writing = drafts.current.get(binding) ?? (moving ? editor : undefined);
    if (!writing || writing.recovered) return true;
    if (writing.pending) await writing.saving;
    return writing.saved === true;
  }, [binding, editor, moving, flush]);
  const change = useCallback((field, value) => {
    if (!engine) return;
    // The writing on the screen: one saved since the last render is still the one typed on.
    const previous = moving ? editor : drafts.current.get(binding) ?? (unsaved ? editor : undefined);
    if (moving) drafts.current.delete(editor.binding);
    const retained = engine.readDeviceRows('journal')[EditorDraft.key];
    const current = previous && !previous.recovered ? previous.doc
      : retained && retained.day !== today ? { day: retained.day, ...retained.document }
      : pagesOf(engine).find((page) => page.day === today) ?? held;
    const carried = current.day !== today;
    const carriedFrom = carried ? current.day : previous?.carriedFrom;
    const priorDraft = carried && retained?.day === current.day ? retained
      : retained?.day === today ? null : previous?.priorDraft ?? null;
    const doc = { day: today, body: current.body, mood: current.mood, energy: current.energy, source: 'typed', [field]: value };
    // Words of another day stood over none of today's page, and words typed before a page that came is drawn stand over those
    // still shown, so their save, after the one they follow, joins them to today's page.
    const before = previous?.saving ?? previous?.typedOver;
    const undrawn = field === 'body' && current.body !== shown.body;
    const stoodOver = new PageDocument({ body: carried ? '' : shown.body });
    const typedOver = carried || undrawn ? Promise.resolve(before).then(() => stoodOver)
      : before ?? Promise.resolve(pageTypedOver(engine, today));
    const writing = { binding, account, doc, saved: false, carriedFrom, priorDraft, typedOver };
    if (field === 'body') stage(writing, sentBefore(previous));
    else persist(writing, sentBefore(previous));
  }, [engine, binding, account, today, held.body, held.mood, held.energy, shown.body, editor, moving, unsaved, stage, persist, sentBefore]);
  useEffect(() => {
    if (!engine || moving) return;
    let writing = drafts.current.get(binding);
    const retained = engine.readDeviceRows('journal')[EditorDraft.key];
    if (writing?.recovered && writing.recovered !== retained) {
      drafts.current.delete(binding);
      writing = null;
    }
    if (!writing && retained) {
      const saved = EditorDraft.fromJSON(retained);
      writing = { binding, account, doc: { day: saved.day.text, ...saved.document.fields() }, saved: false, failed: true, recovered: retained };
      drafts.current.set(binding, writing);
    }
    if (writing && !writing.pending && !writing.typedUnder && writing.doc.day !== today) {
      const destination = pagesOf(engine).find((page) => page.day === today) ?? { body: '' };
      const doc = { ...writing.doc, day: today, body: JournalWriting.claimBody(destination.body, writing.doc.body) };
      const standing = pageTypedOver(engine, today);
      persist({ binding, account, doc, saved: false, carriedFrom: writing.doc.day,
        typedOver: Promise.resolve(writing.typedOver).then(() => standing),
        priorDraft: retained?.day === writing.doc.day ? retained : null }, sentBefore(writing));
      return;
    }
    if (editor !== (writing ?? null)) {
      setEditor(writing ?? null);
      setFailure(Boolean(writing?.failed));
    }
  }, [engine, binding, account, records, today, editor, moving, failure, saveTick, persist, sentBefore]);
  // The page's claims wait for what is typed, so a claim leaves with nothing on the screen that would be saved over the page
  // the account holds.
  useEffect(() => {
    if (!engine) return;
    holdClaims(engine, unsaved);
    return () => holdClaims(engine, false);
  }, [engine, unsaved]);
  useEffect(() => {
    const hide = () => { if (document.visibilityState === 'hidden') flush(); };
    document.addEventListener('visibilitychange', hide);
    return () => {
      document.removeEventListener('visibilitychange', hide);
      flush();
    };
  }, [flush]);
  const hasPending = engine?.device.activeReplica.entries(SCOPE).length > 0
    || Object.keys(engine?.readDeviceRows('journal') ?? {}).some((key) => key.startsWith('pendingClaim:'));
  const room = engine ? journalRoom(engine, records) : null;
  const retainedDraft = engine?.readDeviceRows('journal')[EditorDraft.key];
  const retire = (field) => {
    if (engine) retireInvitation(engine, field, binding)
      .catch((error) => { if (!(error instanceof ReplicaChanged)) captureError('journal', 'journal-invitation', error?.stack ?? '', '/journal'); });
  };
  const readState = !engine ? 'loading' : engine.device.activeReplica.meta.state === 'anon' ? 'device'
    : records.firstPullComplete ? 'ready' : 'failed';
  const saveState = records.notices.some((notice) => !notice.dismissed) ? 'refused' : failure || retainedDraft ? 'unsaved' : !session.online ? 'offline'
    : engine?.device.activeReplica.meta.state === 'anon' || hasPending ? 'device' : 'saved';
  return { today, history: pages.filter((page) => page.day < today && isWritten(page)), recoveries: recoveredDrafts(engine),
    loading: !engine, readState,
    firstRun: room?.firstRunKnown && !pages.some(isWritten) && room.state.placeholder !== 'retired',
    scalesInvitation: room?.scaleInvitationDue ?? false, retire, settle,
    body: shown.body, mood: shown.mood, energy: shown.energy, saveState, saveTick,
    setBody: (value) => change('body', value), setMood: (value) => change('mood', value), setEnergy: (value) => change('energy', value),
  };
}
