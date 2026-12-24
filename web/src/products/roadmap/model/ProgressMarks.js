// One account's marks on a roadmap, as the server's `/progress` answers them (`HttpTreeRepository`): one last-writer-wins
// register per node over `complete | none`. `none` is a value, not a deletion, so a step cleared elsewhere stays cleared
// instead of being resurrected by an older `complete`.
// Two clocks: `at` is the stamp and decides what wins; `markedAt` is when the mark was recorded,
// the server's instant, and the only one that may be shown to a person.

import { Stamp } from '../../../../../packages/api-contract/sync/reference/core/stamp.js';

const STATUSES = ['complete', 'none'];

export class ProgressLattice {
  constructor() {
    this.marks = new Map(); // nodeId -> { status, at, markedAt }
  }

  // Invalid rows are reported and skipped; every valid row in the frame still joins.
  join(frame, onInvalidMark = () => {}) {
    const rows = frame?.marks ?? [];
    if (!Array.isArray(rows)) {
      onInvalidMark();
      return;
    }

    for (const row of rows) {
      const identity = typeof row?.node === 'string' && row.node.length > 0;
      // The shared stamp rule: `0:0:`, the stamp a mark the server derives carries, reads as unset.
      if (!identity || !STATUSES.includes(row.status) || !Stamp.isValid(row.at)) {
        onInvalidMark();
        continue;
      }

      const held = this.marks.get(row.node);
      const order = held ? Stamp.compare(row.at, held.at) : 1; // a step not marked yet takes any mark, one at the unset stamp too
      if (order < 0) continue; // an older stamp changes nothing, its date included

      // Only the server puts a markedAt on the wire, so any that arrives is the receipt; a row with none leaves the mark
      // undated rather than guessing.
      const markedAt = Number.isFinite(row.markedAt) ? row.markedAt : null;
      if (order === 0) held.markedAt = markedAt ?? held.markedAt;
      else this.marks.set(row.node, { status: row.status, at: row.at, markedAt });
    }
  }

  overlay() {
    const completed = new Set();
    const completedAt = {};
    for (const [node, { status, markedAt }] of this.marks) {
      if (status !== 'complete') continue;
      completed.add(node);
      if (markedAt !== null) completedAt[node] = markedAt;
    }
    return { completed, completedAt };
  }
}
