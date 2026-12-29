import { useCallback, useRef } from 'react';
import { LABELS } from '../copy.js';
import { heldActs } from './heldActs.js';

// The Undo of what the engine holds, in the page's toast for as long as the engine offers it (`ReplicaReading.undoOffers`):
// the newest act stands there, and the one before it once that one is undone or permanent. It answers what the page runs as
// an act is held and as each change reaches its reading, which `readingRef` holds. `undoOf` answers how a held act is
// offered: the toast's `words` and `act`, `run`, which answers whether the act was taken back, `late`, said where it could
// not be any more, and `shown` and `back`, told as the toast stands and as the act is back. An Undo that failed while the
// engine still holds the act offers it again.
export function useHeldUndo({ readingRef, undoOf, showToast, endToastIf, say }) {
  const latest = useRef(undoOf);
  latest.current = undoOf;
  const offered = useRef(null);

  return useCallback(function offerUndo() {
    const newest = heldActs.newest(readingRef.current.undoOffers());
    if (newest === offered.current) return;
    offered.current = newest;
    if (newest === null) return endToastIf((standing) => standing.holdsDelete);

    const { words, act, run, late, shown, back } = latest.current(newest);
    const undo = async () => {
      heldActs.drop(newest);
      offerUndo();
      const undone = await run();
      if (undone) return back?.();
      if (readingRef.current === null) return;
      if (!readingRef.current.undoOffers().has(newest.actId)) return say(late, { act: 'notice' });
      heldActs.keep(newest);
      offerUndo();
    };
    showToast(words, { act, holdMs: Infinity, holdsDelete: true, action: { label: LABELS.undo, run: undo } });
    shown?.();
  }, [readingRef, showToast, endToastIf, say]);
}
