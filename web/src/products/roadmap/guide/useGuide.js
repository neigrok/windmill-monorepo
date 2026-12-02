import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { track } from '../../../telemetry/beacon.js';
import { t } from '../i18n/index.js';
import { BoundaryFailure, reportUnexpectedFailure } from '../reportFailure.js';
import { guideLengthBucket, hasGuide, saveFailureReason } from './GuideDraft.js';
import { guidesAbove } from './GuidesAbove.js';

const NONE_ABOVE = Object.freeze([]);

// The room's guide: whether this person sees one, whether its note stands open, the door a save takes and the beat a
// guide set elsewhere earns. Null where no guide shows: the shared reader's route and the demo, and a reader's tree
// without one. `opened` is null while the guide rests on the tree, else { writing: null | { offset }, keyboard }: a note
// opened to read, or to write from that offset, and whether a key opened it. `entry` holds the guide's control on the
// tree, which the note opens from and hands focus back to. `above` holds the guides of the holder's trees above this
// one, farthest first, each { treeId, title, text }: empty where there are none and for anyone but `holder`, who holds
// the room as its owner. They come with the roadmap from the device's copy (`held`, in the shape the guides' read answers,
// null until the roadmap is read).
export function useRoomGuide({ treeId, tree, who, holder, deviceLine, sessionRef, held = null }) {
  const text = tree?.guide ?? '';
  const { owner } = who;
  const [opened, setOpened] = useState(null);
  const [arrival, setArrival] = useState(0);
  const [read, setRead] = useState(null);
  const entry = useRef(null);
  const seen = useRef(null);
  const ownWrite = useRef(null);

  // A guide set in another tab or by an agent earns one beat; the first read and this room's own save earn none.
  useEffect(() => {
    if (!tree) return;
    const before = seen.current;
    seen.current = { treeId: tree.id, text };
    if (before?.treeId !== tree.id || before.text === text) return;
    if (ownWrite.current === text) {
      ownWrite.current = null;
      return;
    }
    setArrival((count) => count + 1);
  }, [tree, text]);

  // The room's session takes the guide, as a rename. A save over a guide that changed since writing began, last writer
  // winning, leaves a conflict beside it. It answers null once the session took the guide or nothing changed, else why it
  // did not: the reason its event carries and the note's line says.
  const save = useCallback(async (draft) => {
    const next = draft.saved;
    const length = guideLengthBucket(next ? draft.length : 0);
    if (!owner) {
      track('roadmap_guide', { step: 'save', outcome: 'failed', length, reason: 'not-owner' });
      return 'not-owner';
    }
    if (next === text) {
      track('roadmap_guide', { step: 'save', outcome: 'unchanged', length });
      return null;
    }
    ownWrite.current = next;
    try {
      const session = sessionRef.current;
      if (session?.treeId !== treeId || !session.setGuide(next)) throw new BoundaryFailure('The guide was not taken');
    } catch (error) {
      ownWrite.current = null;
      reportUnexpectedFailure('roadmap-guide-save', error);
      const reason = saveFailureReason(error, 'session', navigator.onLine !== false);
      track('roadmap_guide', { step: 'save', outcome: 'failed', length, reason });
      return reason;
    }
    track('roadmap_guide', { step: 'save', outcome: next ? 'saved' : 'cleared', length });
    if (draft.outdatedBy(text)) track('roadmap_guide', { step: 'conflict' });
    return null;
  }, [treeId, text, owner, sessionRef]);

  const above = useMemo(() => (holder && held ? guidesAbove(held, { treeId, untitled: t('roadmap.common.untitled') }).above : null),
    [treeId, holder, held]) ?? NONE_ABOVE;
  // The guides above come with the roadmap from the device's copy, so the room never waits on a read of them.
  const aboveUnread = false;

  const shown = Boolean(tree) && !who.shared && !who.demo && (who.owner || (who.reader && (hasGuide(text) || opened !== null)));
  const roadmapTitle = tree?.title?.trim() || t('roadmap.common.untitled');
  // The note closes when the tree changes or the guide stops being shown, so it never stands open without an open.
  useEffect(() => setOpened(null), [treeId, shown]);
  return useMemo(() => (shown ? {
    text,
    above,
    aboveUnread,
    owner: who.owner,
    deviceOnly: Boolean(deviceLine),
    roadmapTitle,
    arrival,
    entry,
    opened,
    open: (writing = null, keyboard = false) => setOpened({ writing, keyboard }),
    close: () => setOpened(null),
    save,
  } : null), [shown, text, above, aboveUnread, who.owner, deviceLine, roadmapTitle, arrival, opened, save]);
}

// The one crossfade a guide set elsewhere earns where it is read: none on a first showing, none under reduced motion.
export function useArrivalFade(shown, arrival) {
  const seen = useRef(arrival);
  useLayoutEffect(() => {
    if (arrival === seen.current) return;
    seen.current = arrival;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    shown.current?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: 'ease-out' });
  }, [arrival]);
}
