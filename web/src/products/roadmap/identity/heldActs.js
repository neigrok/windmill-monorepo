// What the person deleted or ungrouped that the engine still holds, nine seconds, and that the page of their roadmaps offers
// to undo (roadmap-on-the-engine.md §5, R-7): a roadmap's deletion (`HeldDeletion`), and a folder's delete or ungroup
// (`FolderActs`). The engine alone says which still stand (`ReplicaReading.undoOffers`): it ends a hold early as the last tab
// goes out of sight, and as the first one starts. They are kept for this document alone, never in the history, so no name
// of a folder outlives its hold there.

export const YOUR_ROADMAPS = '#/app/roadmaps';

const UNDONE = 'roadmapDeletionUndone';

export class HeldDeletion {
  constructor({ treeId, actId }) {
    this.treeId = treeId;
    this.actId = actId;
    Object.freeze(this);
  }

  // Undone: back in the roadmap, whose history entry says so, so its room can.
  returnTo(transaction) {
    transaction.navigate(`#/app/${this.treeId}`);
    transaction.updateState((state) => ({ ...state, [UNDONE]: this.treeId }));
  }

  // The roadmap whose deletion a history entry says was undone, or null.
  static undoneIn(state) {
    return typeof state?.[UNDONE] === 'string' ? state[UNDONE] : null;
  }

  // The entry's state once its room has said so.
  static said(state) {
    const rest = { ...state };
    delete rest[UNDONE];
    return rest;
  }
}

export class HeldActs {
  #held = [];

  keep(held) {
    this.#held.push(held);
  }

  drop(held) {
    this.#held = this.#held.filter((other) => other !== held);
  }

  // The newest act the engine still offers to undo (`offers`, act ids), or null. One it does not offer is permanent, and is
  // forgotten.
  newest(offers) {
    this.#held = this.#held.filter(({ actId }) => offers.has(actId));
    return this.#held.at(-1) ?? null;
  }

  forget() {
    this.#held = [];
  }
}

export const heldActs = new HeldActs();
