// A folder's delete or ungroup while it is held, nine seconds, and its Undo stands. It rides in the history entry of the
// person's roadmaps, so a page left and come back to within the hold offers the Undo again, as a roadmap's deletion does
// (`identity/HeldDeletion.js`).

import { readNavigation, updateNavigationState } from '../../../shell/navigation.js';
import { YOUR_ROADMAPS } from '../identity/HeldDeletion.js';

const KEY = 'roadmapFolderHeld';

export class HeldFolder {
  // `act` is `delete` or `ungroup`; `roadmaps` how many roadmaps the folder held, and `openers` what the question said of
  // the steps elsewhere that open them, as the Undo's event says it.
  constructor({ folder, name, act, roadmaps, openers = 'none', actId, releaseAt }) {
    Object.assign(this, { folder, name, act, roadmaps, openers, actId, releaseAt });
    Object.freeze(this);
  }

  // The hold the page's history entry carries while it still stands, or null.
  static standing(now) {
    const held = readNavigation().state?.[KEY];
    return typeof held?.actId === 'string' && held.releaseAt > now ? new HeldFolder(held) : null;
  }

  static clear() {
    updateNavigationState((state) => {
      const rest = { ...state };
      delete rest[KEY];
      return rest;
    });
  }

  remainingAt(now) {
    return Math.max(0, this.releaseAt - now);
  }

  // The page's entry keeps the hold, unless the person has left the page meanwhile.
  keep() {
    if (readNavigation().hash !== YOUR_ROADMAPS) return;
    updateNavigationState((state) => ({ ...state, [KEY]: { ...this } }));
  }
}
