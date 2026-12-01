// Coach in the roadmap room: the room hands itself to the page's Coach while it stands, every door of the room opens one
// conversation in the frame the window gives it, and the direct writes a turn lands are offered their Undo in the room's
// band. `RoomCoach.jsx` draws what this holds.

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { Id } from '../../../platform/domain-kit/entities.js';
import { useSyncReplica } from '../../../platform/sync/react.js';
import { readNavigation, requestNavigation, subscribeNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { CoachThread, Conversation } from '../domain/conversation.js';
import { t } from '../i18n/index.js';
import { hashWithStep, stepOf } from '../step/stepAddress.js';
import { coachHashOf, onCoachPage, roomHashOf } from './coachAddress.js';
import { receiptLine, undoneLine } from './receiptLine.js';
import { roadmapCoachOf } from './roadmapCoach.js';

// The window's width from which Coach docks beside the room: the room keeps 744px beside the 416px panel, and lays out
// for the width it has. Narrower, Coach is a bottom sheet over the room, and in the room's phone band a page.
const DOCKS_FROM = 1160;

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
  // The page's address as the room mounted: a link to it, told as opened once the page shows. `told` holds while a door
  // of the room has told the opening it asked for.
  const arrived = useRef(paged);
  const told = useRef(false);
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

  // The room mounts on a seat: a row found `applying` names an Apply that landed in a tab that closed, and is settled now.
  useEffect(() => { turns?.settleApplying(); }, [turns, binding]);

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

  // The band: the direct writes a turn lands on this page stand as one line in the room's one toast slot, wherever
  // the person stands: one write's receipt, or how many changes the turn has made, its six seconds starting again as
  // each lands. Its Undo takes every one of them back, the latest first, and as the line leaves the Undo is let go. It
  // never takes the slot from a band that holds a delete.
  useEffect(() => {
    if (!turns) return undefined;
    let offered = turns.getSnapshot().writes;
    // The band standing for each turn's writes, by its Coach message.
    const bands = new Map();
    const undo = async (turn, made) => {
      bands.delete(turn);
      const outcomes = [];
      for (const write of [...made].reverse()) {
        try { outcomes.push(await turns.undo(write)); }
        catch { outcomes.push('unavailable'); }
      }
      const asked = outcomes.filter((outcome) => outcome !== null);
      if (asked.length === 0) return;
      const undone = asked.filter((outcome) => outcome === 'undone').length;
      latest.current?.showToast(undoneLine(undone, asked.length), { act: 'coach', waits: true });
    };
    return turns.listen(() => {
      const { writes } = turns.getSnapshot();
      if (writes === offered) return;
      const landed = writes.filter((write) => !offered.includes(write));
      offered = writes;
      for (const turn of new Set(landed.map((write) => write.message.record))) {
        const made = writes.filter((write) => write.message.record === turn);
        const band = {};
        bands.set(turn, band);
        latest.current?.showToast(made.length === 1 ? receiptLine(made[0].facts.json) : t('roadmap.coach.band.changes', { count: made.length }), { act: 'coach', waits: true,
          action: { label: t('roadmap.common.undo'), run: () => undo(turn, made) },
          onLeave: () => {
            if (bands.get(turn) !== band) return;
            bands.delete(turn);
            for (const write of made) turns.release(write);
          } });
      }
    });
  }, [turns]);

  // Where Coach closes, focus returns to what opened it, or to the row's Coach button, its More or its title. The return
  // waits for the room to have measured itself again: a panel that leaves gives the room its width back, and with it the
  // band whose row holds the button the panel's docking had folded into More.
  const wasOpen = useRef(false);
  useEffect(() => {
    if (open === wasOpen.current) return undefined;
    wasOpen.current = open;
    // An opening no door of the room asked for came by the page's address: a link to it, or the browser's Back or Forward.
    if (open && paged && !told.current) track('roadmap_coach_opened', { entry: arrived.current ? 'link' : 'traverse', frame });
    arrived.current = false;
    told.current = false;
    const root = latest.current?.rootRef.current;
    if (open || !root) return undefined;
    const measured = new ResizeObserver(() => {
      measured.disconnect();
      const from = opener.current;
      const row = root.querySelector('[data-roadmap-coach], [data-roadmap-more], .st-roadmap-title-button');
      const target = from?.isConnected && !from.closest('[inert]') ? from : row;
      target?.focus({ preventScroll: true });
    });
    measured.observe(root);
    return () => measured.disconnect();
  }, [open]);

  // The page takes its address over the room's, about `stepId` where its conversation is about a step; a room with no
  // hash of its own to stand on, as a share opened by its path has none, holds the page in state.
  const pushPage = (tx, stepId) => {
    const location = tx.read();
    if (onCoachPage(location.hash)) return undefined;
    const page = coachHashOf(location.hash);
    if (page === null) return setHeld(true);
    const { boardStep, ...state } = location.state ?? {};
    return tx.pushEntry(`${location.pathname}${location.search}${hashWithStep(page, stepId)}`, { ...state, roadmapCoach: { pushed: true } });
  };
  // The page's address gives way to the room's, by the entry that pushed it where one did.
  const leavePage = () => {
    if (!onCoachPage(readNavigation().hash)) return;
    requestNavigation({ key: 'coach:close', run: (tx) => {
      const location = tx.read();
      if (!onCoachPage(location.hash)) return undefined;
      if (location.state?.roadmapCoach?.pushed) return tx.traverse(-1);
      const { roadmapCoach, ...state } = location.state ?? {};
      return tx.replaceEntry(`${location.pathname}${location.search}${roomHashOf(location.hash)}`, state);
    } });
  };

  // Whether the conversation held still asks something of the person: its turn runs on this page, or a change it
  // proposed waits on them. Any other gives way to a fresh chat as Coach opens.
  const continues = useCallback((shown) => {
    if (shown.thread === null || !turns) return false;
    if (turns.getSnapshot().turn?.thread.record === shown.thread) return true;
    const conversation = turns.drawn((read) => Conversation.read(read, new Id(shown.thread, CoachThread)));
    return conversation?.proposals.some((proposal) => proposal.state === 'pending') ?? false;
  }, [turns]);

  // A door of the room opens Coach: the row, ⌘K, the tablet's More, the phone's sheet (`entry`), or a step's menu with
  // the step to ask about. Open already, it returns to the field. On a phone the page takes an address of its own. A
  // press in the room's first moment, before it has read its roadmap, is kept and answered once it has.
  const early = useRef(null);
  const summon = useCallback((entry, { stepId = null, opener: from = document.activeElement, transaction = null } = {}) => {
    if (!latest.current?.ready || !turns) {
      early.current = { entry, options: { stepId, opener: from } };
      return;
    }
    if (!open) {
      opener.current = from;
      told.current = true;
      track('roadmap_coach_opened', { entry, frame });
    }
    if (stepId !== null) setChat((shown) => (shown.thread === null && shown.stepId === stepId ? shown : { thread: null, stepId }));
    else if (!open) setChat((shown) => (continues(shown) ? shown : { thread: null, stepId: null }));
    setAsked((count) => count + 1);
    if (frame !== 'page') setHeld(true);
    else if (transaction?.pushEntry) pushPage(transaction, stepId);
    else requestNavigation({ key: 'coach:open', run: (tx) => pushPage(tx, stepId) });
  }, [turns, open, frame, continues]);
  const answers = room?.ready === true && turns !== null;
  useEffect(() => {
    if (!answers || early.current === null) return;
    const { entry, options } = early.current;
    early.current = null;
    summon(entry, options);
  }, [answers]);

  // Close, Esc and the page's Back: the page leaves its address with them.
  const close = useCallback(() => {
    setHeld(false);
    leavePage();
  }, []);

  // The frame and the address keep step under an open Coach. A panel and a sheet stand on no address: one that shows on
  // the page's, a link opened in a wide window or a window widened over the page, is held and leaves it. A page stands
  // on its address: a window narrowed under a panel or a sheet pushes it, and where the address leaves the page, by the
  // browser's Back as by a step's link, the page closes.
  const wasPaged = useRef(paged);
  useEffect(() => {
    const left = wasPaged.current && !paged;
    wasPaged.current = paged;
    if (!open) return;
    if (frame !== 'page') {
      if (!paged) return;
      setHeld(true);
      leavePage();
    } else if (!paged) {
      if (left) setHeld(false);
      else requestNavigation({ key: 'coach:page', run: (tx) => pushPage(tx, chat.stepId) });
    }
  }, [frame, paged, open]);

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
    covers: open && frame !== 'docked',
    // The mark this page's Coach is writing now, `{ treeId, nodeId, status }`, else null: its receipt's band says it, so
    // the room says nothing of that mark.
    marking: () => turns?.marking() ?? null,
    underDialog: () => document.querySelector('[aria-modal="true"]:not(.st-coach)') !== null,
    show: (thread) => setChat({ thread, stepId: null }),
    treeId: room.treeId, tree: room.tree, progress: room.progress, owner: room.owner, listTrees: room.listTrees, showToast: room.showToast,
    signIn: room.signIn, rootRef: room.rootRef,
  };
}
