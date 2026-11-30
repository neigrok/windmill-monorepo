// Coach in the roadmap room: the room hands itself to the page's Coach while it stands, every door of the room opens one
// conversation in the frame the window gives it, and each direct write Coach lands is offered its Undo in the room's band.
// `RoomCoach.jsx` draws what this holds.

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { HostUnavailable } from '../../../platform/agent/turn.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { useSyncReplica } from '../../../platform/sync/react.js';
import { readNavigation, requestNavigation, subscribeNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { CoachThread, Conversation } from '../domain/conversation.js';
import { RoadmapScopes } from '../domain/roadmapRules.js';
import { t } from '../i18n/index.js';
import { hashWithStep, stepOf } from '../step/stepAddress.js';
import { coachHashOf, onCoachPage, roomHashOf } from './coachAddress.js';
import { receiptLine } from './receiptLine.js';
import { roadmapCoachOf } from './roadmapCoach.js';

// The window's width from which Coach docks beside the room; narrower it is a bottom sheet over the room, and in the
// room's phone band a page.
export const DOCKS_FROM = 1440;

const docking = {
  query: () => window.matchMedia(`(min-width: ${DOCKS_FROM}px)`),
  subscribe: (listener) => {
    const media = docking.query();
    media.addEventListener('change', listener);
    return () => media.removeEventListener('change', listener);
  },
  docks: () => docking.query().matches,
};
const address = { subscribe: subscribeNavigation, hash: () => readNavigation().hash };
const NO_STEPS = Object.freeze([]);

// `room` is the room as it stands, or null where the room has no Coach: `{ treeId, tree, progress, owner, ready, band,
// handles, rootRef, held, emit, showToast, openStep, listTrees, signIn }`, `ready` once the room has read its roadmap,
// `handles` its bag of live objects, `held` the Board's held delete. It answers what the room's doors, keys and layout
// ask of Coach, and what Coach's screens draw.
export function useRoomCoach(room) {
  const replica = useSyncReplica();
  const engine = room ? replica?.engine ?? null : null;
  const turns = useMemo(() => (engine ? roadmapCoachOf(engine) : null), [engine]);
  const latest = useRef(room);
  latest.current = room;

  const docks = useSyncExternalStore(docking.subscribe, docking.docks, () => false);
  const hash = useSyncExternalStore(address.subscribe, address.hash, address.hash);
  const paged = room !== null && onCoachPage(hash);
  // What the room of another roadmap handed this one as it brought it up: the conversation to show and the proposal to
  // review (§10).
  const carried = useRef(readNavigation().state?.roadmapCoach ?? null).current;
  const [held, setHeld] = useState(() => Boolean(carried?.thread));
  const [chat, setChat] = useState(() => ({ thread: carried?.thread ?? null, stepId: paged ? stepOf(hash) : null }));
  const [asked, setAsked] = useState(0);
  const opener = useRef(null);
  // The page's address as the room mounted: a link to it, told as opened once the page shows.
  const arrived = useRef(paged);
  const frame = room?.band === 'phone' ? 'page' : docks ? 'docked' : 'sheet';
  const open = room !== null && room.ready && turns !== null && (held || paged);

  // A conversation is a seat's: the one held goes with the seat that left.
  const binding = replica?.binding ?? null;
  const seat = useRef(binding);
  useEffect(() => {
    if (seat.current === binding) return;
    seat.current = binding;
    setChat((shown) => (shown.thread === null ? shown : { thread: null, stepId: null }));
  }, [binding]);

  // The room hands itself over while it stands on a roadmap it has read, and takes itself back as it leaves.
  const reading = room?.ready ? room.handles.replicaRef.current : null;
  const treeId = room?.treeId ?? null;
  const owner = room?.owner === true;
  useEffect(() => {
    if (!turns || !reading) return undefined;
    return turns.enterRoom({
      treeId, owner, reading,
      session: () => latest.current.handles.sessionRef.current,
      held: () => latest.current.held?.ids ?? [],
      marks: () => (owner ? null : latest.current.progress),
      activity: (row, options) => latest.current.emit(row, options),
    });
  }, [turns, reading, treeId, owner]);

  // The band (W-10): each direct write Coach lands on this page says its receipt in the room's one toast slot with its
  // Undo, wherever the person stands, and lets go of the Undo as the line leaves.
  useEffect(() => {
    if (!turns) return undefined;
    let offered = turns.getSnapshot().writes;
    const undo = async (write) => {
      let outcome;
      try { outcome = await turns.undo(write); }
      catch { outcome = 'unavailable'; }
      if (outcome === null) return;
      latest.current?.showToast(outcome === 'undone' ? t('roadmap.coach.receipt.undone') : t('roadmap.coach.band.notUndone'), { act: 'coach' });
    };
    return turns.listen(() => {
      const { writes } = turns.getSnapshot();
      if (writes === offered) return;
      const landed = writes.filter((write) => !offered.includes(write));
      offered = writes;
      for (const write of landed) {
        latest.current?.showToast(receiptLine(write.facts.json), { act: 'coach',
          action: { label: t('roadmap.common.undo'), run: () => undo(write) }, onLeave: () => turns.release(write) });
      }
    });
  }, [turns]);

  // Where Coach closes, focus returns to what opened it, or to the row's Coach button, its More or its title.
  const wasOpen = useRef(false);
  useEffect(() => {
    if (open === wasOpen.current) return undefined;
    wasOpen.current = open;
    if (open && arrived.current) track('roadmap_coach_opened', { entry: 'link', frame });
    arrived.current = false;
    if (open) return undefined;
    const frameId = requestAnimationFrame(() => {
      const from = opener.current;
      const row = latest.current?.rootRef.current?.querySelector('[data-roadmap-coach], [data-roadmap-more], .st-roadmap-title-button');
      const target = from?.isConnected && !from.closest('[inert]') ? from : row;
      target?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frameId);
  }, [open]);

  // Whether the conversation held still asks something of the person: its turn runs on this page, or a change it
  // proposed waits on them. Any other gives way to a fresh chat as Coach opens.
  const continues = useCallback((shown) => {
    if (shown.thread === null || !turns) return false;
    if (turns.getSnapshot().turn?.thread.record === shown.thread) return true;
    try {
      const conversation = turns.records().read(RoadmapScopes.account, (read) => Conversation.read(read, new Id(shown.thread, CoachThread)));
      return conversation?.proposals.some((proposal) => proposal.state === 'pending') ?? false;
    } catch (error) {
      if (error instanceof HostUnavailable) return false;
      throw error;
    }
  }, [turns]);

  // A door of the room opens Coach: the row, ⌘K, the tablet's More, the phone's sheet (`entry`), or a step's menu with
  // the step to ask about. Open already, it returns to the field. On a phone the page takes an address of its own.
  const summon = useCallback((entry, { stepId = null, opener: from = document.activeElement, transaction = null } = {}) => {
    const now = latest.current;
    if (!now?.ready || !turns) return;
    if (!open) {
      opener.current = from;
      track('roadmap_coach_opened', { entry, frame });
    }
    if (stepId !== null) setChat((shown) => (shown.thread === null && shown.stepId === stepId ? shown : { thread: null, stepId }));
    else if (!open) setChat((shown) => (continues(shown) ? shown : { thread: null, stepId: null }));
    setAsked((count) => count + 1);
    const push = (tx) => {
      const location = tx.read();
      if (onCoachPage(location.hash)) return undefined;
      const page = coachHashOf(location.hash);
      if (page === null) return setHeld(true);
      const { boardStep, ...state } = location.state ?? {};
      return tx.pushEntry(`${location.pathname}${location.search}${hashWithStep(page, stepId)}`, { ...state, roadmapCoach: { pushed: true } });
    };
    if (frame !== 'page') setHeld(true);
    else if (transaction?.pushEntry) push(transaction);
    else requestNavigation({ key: 'coach:open', run: push });
  }, [turns, open, frame, continues]);

  // Close, Esc and the page's Back: the page leaves its address, by the entry that pushed it where one did.
  const close = useCallback(() => {
    setHeld(false);
    if (!onCoachPage(readNavigation().hash)) return;
    requestNavigation({ key: 'coach:close', run: (tx) => {
      const location = tx.read();
      if (!onCoachPage(location.hash)) return undefined;
      if (location.state?.roadmapCoach?.pushed) return tx.traverse(-1);
      const { roadmapCoach, ...state } = location.state ?? {};
      return tx.replaceEntry(`${location.pathname}${location.search}${roomHashOf(location.hash)}`, state);
    } });
  }, []);

  // A step an answer names opens in the room in place: beside a docked Coach, and from under a sheet or a page, which
  // give way to it.
  const openStep = useCallback((id) => {
    if (frame !== 'docked') setHeld(false);
    latest.current.openStep(id);
  }, [frame]);

  // A proposal about another roadmap brings that roadmap's room up, Coach open on the conversation it carries (§10).
  const openRoadmap = useCallback((id, handed) => {
    requestNavigation({ key: 'coach:roadmap', run: (tx) => {
      const location = tx.read();
      const there = `#/app/${id}`;
      return tx.pushEntry(`${location.pathname}${location.search}${frame === 'page' ? coachHashOf(there) : there}`, { roadmapCoach: { ...handed, pushed: frame === 'page' } });
    } });
  }, [frame]);

  if (room === null) return null;
  return {
    turns, frame, open, chat, asked, summon, close, openStep, openRoadmap, carried, reading, held: room.held?.ids ?? NO_STEPS,
    docked: open && frame === 'docked',
    covers: open && frame !== 'docked',
    underDialog: () => document.querySelector('[aria-modal="true"]:not(.st-coach)') !== null,
    show: (thread) => setChat({ thread, stepId: null }),
    treeId: room.treeId, tree: room.tree, progress: room.progress, owner: room.owner, listTrees: room.listTrees, showToast: room.showToast,
    signIn: room.signIn, rootRef: room.rootRef,
  };
}
