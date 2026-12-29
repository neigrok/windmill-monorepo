// Roadmap Coach D-2: the standing roadmap as the room shows it, the plain data every ability reads. It is the device's
// copy as the room's reading holds it, less a step under a delete the person can still undo, with the marks the room
// shows. This is the one place the room and the abilities meet.

import { readStanding } from '../domain/abilities/standing.js';
import { folderInputs } from '../domain/roadmaps.js';
import { RoadmapStep } from '../domain/steps.js';
import { HeldRoadmap } from '../room/ReplicaRoadmap.js';

// What stands where no room is open on a roadmap: none the device can answer of.
export const NO_STANDING = Object.freeze({ trees: [], listRead: false });

// `reading` is a reading of the device's copy (`ReplicaReading`): the room's (its `replicaRef.current`), or one of every
// roadmap of the person's. `held` are the steps of the roadmap `heldIn`, the reading's own unless named, under the
// Board's delete while its Undo stands (`HeldDelete.ids`): the Board writes that delete only when its hold ends, so the
// copy still draws them and the room names them here, and they read as a step whose delete the copy itself holds.
// `marks` are the completed steps the room shows of a roadmap the person only reads, `{ completed, completedAt }` as it
// read them from the backend, joined by what that read said each subtree has come to (`reading.subtrees`); the person's
// own roadmap reads its marks from the copy.
export function roomStanding(reading, { held = [], heldIn = null, marks = null } = {}) {
  const roadmap = reading.roadmap();
  const hidden = new Set(held);
  const copies = [...roadmap.held.values()].map((each) => {
    if (each.id !== (heldIn ?? roadmap.treeId) || hidden.size === 0) return each.copy(roadmap.registry);
    const drawn = each.records.filter((record) => record.t !== RoadmapStep.type || !hidden.has(String(record.id)));
    return new HeldRoadmap({ id: each.id, record: each.record, tree: drawn, stored: each.stored, overlay: each.overlay, queued: each.queued, read: each.read, made: each.made })
      .copy(roadmap.registry);
  });
  const ownerMarks = marks === null || roadmap.mine ? new Map()
    : new Map([[roadmap.treeId, { completed: marks.completed, completedAt: marks.completedAt, subtrees: reading.subtrees }]]);
  return readStanding(copies, { listRead: roadmap.listRead, folders: folderInputs(roadmap.folders), ownerMarks });
}
