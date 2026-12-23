import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ReplicaChanged } from '../../platform/sync/engine.js';
import { useSyncRecords, useSyncReplica, useSyncSession } from '../../platform/sync/react.js';
import { captureError } from '../../telemetry/sentry.js';
import { track } from '../../telemetry/beacon.js';
import { localDay, watchLocalDay } from './localDay.js';
import { holdClaims, isWritten, journalRoom, pagesOf, recoveredDrafts, retireInvitation, savePage, SCOPE } from './pages.js';
import { EditorDraft, JournalWriting, PendingClaim } from './domain/writing.js';

export function useToday() {
  const [today, setToday] = useState(localDay);
  useEffect(() => watchLocalDay(setToday), []);
  return today;
}

// The journal draws the replica this tab draws (`useSyncReplica`): nothing of another seat's while the shell catches up.
// What is typed belongs to the seat it was typed under, its binding, which a re-identify keeps: a save that comes due after
// a sign-in or a sign-out moved the seat is refused (`ReplicaChanged`), told as the engine tells it, and lands in no other.
// Its words stay on the screen, unsaved, until the person changes them under the seat that stands.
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
  const engine = replica?.engine ?? null;
  const pages = engine ? pagesOf(engine, records) : [];
  const held = pages.find((page) => page.day === today) ?? { day: today, body: '', mood: null, energy: null };
  const unsaved = editor?.binding === binding && !editor.saved && !editor.recovered;
  const shown = unsaved ? editor.doc : held;
  const show = useCallback((writing) => {
    clearTimeout(staged.current?.timer);
    drafts.current.set(writing.binding, writing);
    setEditor(writing); setFailure(false);
  }, []);
  // A save that did not land. Words a seat change refused stay on the screen under the seat that now stands, unsaved (spec §7):
  // nothing saves them there but the person's next change, so words typed under one seat reach another only by their hand. A
  // writing the standing seat already holds is its own, and stays.
  const refused = useCallback((writing, error) => {
    writing.failed = true;
    if (!(error instanceof ReplicaChanged)) {
      if (drafts.current.get(writing.binding) === writing && engine.activeBinding() === writing.binding) setFailure(true);
      captureError('journal', 'journal-save', error?.stack ?? '', '/journal');
      return;
    }
    if (drafts.current.get(writing.binding) !== writing) return;
    drafts.current.delete(writing.binding);
    const standing = engine.activeBinding();
    if (drafts.current.has(standing)) return;
    const kept = { binding: standing, doc: writing.doc, saved: false, failed: true, typedOver: writing.typedOver, typedUnder: writing.binding };
    drafts.current.set(standing, kept);
    setEditor(kept); setFailure(true);
  }, [engine]);
  // Sends a writing once the save it follows has settled. Its `saving` settles to the claimed page the next words are typed
  // over (`savePage`): its own words once they are saved, else the page they were typed over themselves.
  const persist = useCallback((writing, previous = null) => {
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
        refused(writing, error);
        return typedOver;
      } finally { writing.pending = false; }
    });
  }, [engine, show, refused]);
  // A staged writing shows at once and reaches the engine 600 ms after the last keystroke, or on the next flush.
  const flush = useCallback(() => {
    if (staged.current) persist(staged.current.writing, staged.current.previous);
  }, [persist]);
  // A writing staged under a seat that no longer stands goes to the engine at once, which refuses it, so its words come
  // back on the screen without the 600 ms of the seat's own page between.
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
    const writing = drafts.current.get(binding);
    if (!writing || writing.recovered) return true;
    if (writing.pending) await writing.saving;
    return writing.saved === true;
  }, [binding, flush]);
  const change = useCallback((field, value) => {
    if (!engine) return;
    // The writing on the screen: one saved since the last render is still the one typed on.
    const previous = drafts.current.get(binding) ?? (unsaved ? editor : undefined);
    const rows = engine.readDeviceRows('journal');
    const retained = rows[EditorDraft.key];
    const destination = pagesOf(engine).find((page) => page.day === today) ?? held;
    const current = previous && !previous.recovered ? previous.doc
      : retained && retained.day !== today ? { day: retained.day, ...retained.document } : destination;
    const carriedFrom = current.day !== today ? current.day : previous?.carriedFrom;
    const priorDraft = current.day !== today && retained?.day === current.day ? retained
      : retained?.day === today ? null : previous?.priorDraft ?? null;
    const doc = { day: today, body: current.body, mood: current.mood, energy: current.energy, source: 'typed',
      ...(current.day !== today ? { body: JournalWriting.claimBody(destination.body, current.body) } : {}), [field]: value };
    const claim = PendingClaim.of(rows).find((pending) => pending.day.text === today);
    const sent = sentBefore(previous);
    const typedOver = sent?.saving ?? previous?.typedOver ?? Promise.resolve(claim ? { day: today, ...claim.latest.fields() } : null);
    const writing = { binding, doc, saved: false, carriedFrom, priorDraft, typedOver };
    if (field === 'body') stage(writing, sent);
    else persist(writing, sent);
  }, [engine, binding, today, held.body, held.mood, held.energy, editor, unsaved, stage, persist, sentBefore]);
  useEffect(() => {
    if (!engine) return;
    let writing = drafts.current.get(binding);
    const retained = engine.readDeviceRows('journal')[EditorDraft.key];
    if (writing?.recovered && writing.recovered !== retained) {
      drafts.current.delete(binding);
      writing = null;
    }
    if (!writing && retained) {
      const saved = EditorDraft.fromJSON(retained);
      writing = { binding, doc: { day: saved.day.text, ...saved.document.fields() }, saved: false, failed: true, recovered: retained };
      drafts.current.set(binding, writing);
    }
    if (writing && !writing.pending && !writing.typedUnder && writing.doc.day !== today) {
      const destination = pagesOf(engine).find((page) => page.day === today) ?? { body: '' };
      const doc = { ...writing.doc, day: today, body: JournalWriting.claimBody(destination.body, writing.doc.body) };
      persist({ binding, doc, saved: false, carriedFrom: writing.doc.day, typedOver: writing.typedOver,
        priorDraft: retained?.day === writing.doc.day ? retained : null }, sentBefore(writing));
      return;
    }
    if (editor !== (writing ?? null)) {
      setEditor(writing ?? null);
      setFailure(Boolean(writing?.failed));
    }
  }, [engine, binding, records, today, editor, failure, saveTick, persist, sentBefore]);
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
