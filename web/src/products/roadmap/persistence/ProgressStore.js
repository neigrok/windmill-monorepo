// Reads the localStorage progress keys that browsers still hold from before roadmap's own sync; nothing writes them. The
// carry-over (roadmap-on-the-engine.md §8.2) carries them into the replica and clears each key once carried.

import { localStorageOrNothing } from './browserStorage.js';

const KEY_PREFIX = 'windmill:progress:';

export class ProgressStore {
  constructor(storage = localStorageOrNothing()) {
    this.storage = storage;
  }

  // What a tree's key holds, or null where it holds nothing that reads.
  load(treeId) {
    try {
      const text = this.storage.getItem(KEY_PREFIX + treeId);
      return text ? JSON.parse(text) : null;
    } catch {
      return null;
    }
  }

  // The marks a key held: each completed step complete and each step begun and not completed none, stamped by the
  // instant it recorded under a `legacy` actor; a mark with no instant gets the smallest stamp and loses to everything.
  static marksOf(saved) {
    const completed = saved?.completed ?? [];
    return [
      ...completed.map((id) => ({ node: id, status: 'complete', at: `${saved.completedAt?.[id] ?? 1}:0:legacy` })),
      ...(saved?.inProgress ?? []).filter((id) => !completed.includes(id)).map((id) => ({ node: id, status: 'none', at: `${saved.startedAt?.[id] ?? 1}:0:legacy` })),
    ];
  }

  // Residue for a tree the device index never knew is reachable only through the keys.
  treeIds() {
    try {
      return Object.keys(this.storage).filter((key) => key.startsWith(KEY_PREFIX)).map((key) => key.slice(KEY_PREFIX.length));
    } catch {
      return [];
    }
  }

  clear(treeId) {
    try {
      this.storage.removeItem(KEY_PREFIX + treeId);
    } catch {
    }
  }

  // The carry-over's delete: the key goes only while it still holds `seen`, as `load` read it. Answers whether it went.
  clearIfStill(treeId, seen) {
    try {
      if (this.storage.getItem(KEY_PREFIX + treeId) !== JSON.stringify(seen)) return false;
      this.storage.removeItem(KEY_PREFIX + treeId);
      return this.storage.getItem(KEY_PREFIX + treeId) === null;
    } catch {
      return false;
    }
  }
}
