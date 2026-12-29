import { useRef, useState } from 'react';
import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { DEMO_COPY, LABELS, completedStepsToast, completedToast } from '../copy.js';
import { t } from '../i18n/index.js';
import { COACHED_NODE_ID } from '../demo/demoStage.js';
import { MilestoneLedger } from '../persistence/MilestoneLedger.js';
import { ReturnLedger } from '../persistence/ReturnLedger.js';
import { detectMilestones } from '../model/milestones.js';
import { advanceProgress, milestoneAnnouncement, progressChanges } from '../model/progress.js';
import { domainReading, takesMark } from '../model/domainReads.js';
import { Openings } from '../model/Opening.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { markDoneTargets } from '../model/bulkSelection.js';

const NO_PROGRESS = Object.freeze({ completed: new Set(), completedAt: {} });

// Every mark on a step, from any surface or device; the snapshot is always the freshest, so a held Undo restores no stale marks.
export class RoomProgress {
  constructor(collaborators) {
    this.update(collaborators);
    this.snapshot = NO_PROGRESS;
    // The person's own marks the device's copy is still writing, oldest first: the room shows each at once.
    this.writing = new Set();
  }

  update(collaborators) { this.collaborators = collaborators; }

  commit(next) {
    this.snapshot = next;
    this.collaborators.onChange(next);
  }

  // A demo or a shared view marks nothing that belongs to the reader.
  get ownMarks() {
    const { demo, shared, seedRef } = this.collaborators;
    return !demo && !shared && Boolean(seedRef.current?.mine);
  }

  // What stands complete under these marks: the marks themselves until the roadmap has loaded.
  completedUnder(progress) {
    const tree = this.collaborators.treeRef.current;
    return tree ? domainReading(tree, progress).completed : progress.completed;
  }

  // What stands complete goes to the return ledger, so the next visit recaps only what happened since. A roadmap that
  // could not read a tree one of its steps opens does not know that set: it adds the person's own `marked` steps to
  // what the ledger holds and recomputes nothing.
  witness(next, marked = null) {
    if (!this.ownMarks) return;
    const { seedRef, treeRef, returnLedger } = this.collaborators;
    const treeId = seedRef.current.id;
    if (!treeRef.current || Openings.known(treeRef.current.nodes) !== 'unread') {
      returnLedger.save(treeId, { completed: [...this.completedUnder(next)], at: Date.now() });
      return;
    }
    const held = returnLedger.load(treeId);
    if (!held || !marked) return;
    const completed = new Set(held.completed);
    for (const id of marked.ids) {
      if (marked.target === 'complete') completed.add(id);
      else completed.delete(id);
    }
    returnLedger.save(treeId, { completed: [...completed], at: Date.now() });
  }

  // A step that opens a tree takes no mark: no door offers one, and a call that reaches here for one changes and sends nothing.
  // A mark the session refuses (the device's copy decides first) changes nothing either.
  mark(ids, target, wire = ids, at = Date.now()) {
    if (!this.collaborators.demo && !this.ownMarks) return false;
    const tree = this.collaborators.treeRef.current;
    if (ids.some((id) => !takesMark(tree, id))) return false;
    const next = advanceProgress(this.snapshot, ids, target, at);
    const { demo, sessionRef } = this.collaborators;
    const written = demo ? null : sessionRef.current?.markProgress(wire, target);
    if (written === false) return false;
    this.hold({ ids, target, at }, written);
    this.commit(next);
    this.witness(next, { ids, target });
    return next;
  }

  // Two quick marks land one after the other, and the copy drawn between them holds only the first: a mark is laid over
  // what the copy says until its own write has settled, so nothing the person did comes back for a moment.
  hold(mark, written) {
    this.writing.add(mark);
    Promise.resolve(written).then(() => this.writing.delete(mark));
  }

  withMarksBeingWritten({ completed, completedAt }) {
    return [...this.writing].reduce((progress, { ids, target, at }) => advanceProgress(progress, ids, target, at), { completed: new Set(completed), completedAt });
  }

  announceChanges(changes) {
    const { emit, treeRef } = this.collaborators;
    for (const [verb, ids] of [['completed', changes.completed], ['unlocked', changes.unlocked]]) {
      for (const id of ids) {
        const node = treeRef.current?.nodesById.get(id);
        emit({ verb, nodeId: id, label: node?.label, kind: node?.color }, { silent: true });
      }
    }
  }

  // Once ever per milestone: the ledger survives reloads and an undo and re-complete. A room with no share of its own, a
  // subtree's, offers none.
  milestoneOffer(before, after) {
    const { treeId, treeRef, milestoneLedger, openShare, track: trackEvent, band } = this.collaborators;
    if (!this.ownMarks || !treeRef.current || !openShare) return null;
    const fresh = detectMilestones(treeRef.current, this.completedUnder(before), this.completedUnder(after))
      .filter((milestone) => !milestoneLedger.has(treeId, milestone.id));
    const announcement = milestoneAnnouncement(fresh);
    if (!announcement) return null;
    for (const milestone of fresh) milestoneLedger.markOffered(treeId, milestone.id);
    return { summary: announcement.summary, action: { label: announcement.label, run: () => {
      trackEvent('roadmap_verb', { verb: 'share', door: 'ceremony', view: 'graph', band });
      openShare();
    } } };
  }

  // The detail says its outcome in place; `tree` is what the caller shows, which a held delete may have projected.
  complete(id, { quiet = false, door, at = Date.now(), tree } = {}) {
    const c = this.collaborators;
    const before = this.snapshot;
    const shown = tree ?? c.treeRef.current;
    const next = this.mark([id], 'complete', id, at);
    if (next === false) return false;
    const changes = progressChanges(shown, before, next);
    this.announceChanges({ completed: [id], unlocked: changes.unlocked });
    if (quiet || door === 'board') return next;
    c.noteCompletion(id);
    const offer = this.milestoneOffer(before, next);
    if (offer) {
      c.sceneRef.current?.announceCeremony(offer.summary, { action: offer.action });
      return next;
    }
    const nodes = c.treeRef.current?.nodesById;
    const summary = c.demo && id === COACHED_NODE_ID
      ? DEMO_COPY.unlockToast
      : completedToast({ step: nodes?.get(id)?.label?.trim() || t('roadmap.step.fallbackName'), unlocked: changes.unlocked.map((otherId) => nodes?.get(otherId)?.label || t('roadmap.step.fallbackName')) });
    c.showToast(summary, {
      surface: 'graph', act: 'complete', holdMs: 6000, focusTarget: document.activeElement,
      action: { label: LABELS.undo, run: () => {
        const current = this.collaborators;
        if (!current.demo && !this.ownMarks) return;
        try {
          if (this.restore(id, before) === false) return;
          current.track('roadmap_graph_toast', { act: 'complete', step: 'undo' });
        } catch (error) {
          current.report('roadmap-step-restore', error);
        }
      } },
    });
    c.track('roadmap_graph_toast', { act: 'complete', step: 'shown' });
    return next;
  }

  markDone(selectedIds) {
    const targets = markDoneTargets(this.collaborators.treeRef.current, selectedIds, this.snapshot.completed);
    if (!targets.length) return;
    const before = this.snapshot;
    const next = this.mark(targets, 'complete');
    if (next === false) return;
    this.collaborators.track('roadmap_board_complete', { door: 'bulk', count: countBucket(targets.length) });
    this.announceChanges({ completed: targets, unlocked: progressChanges(this.collaborators.treeRef.current, before, next).unlocked });
    const offer = this.milestoneOffer(before, next);
    if (offer) this.collaborators.sceneRef.current?.announceCeremony(offer.summary, { action: offer.action });
  }

  reset(id) {
    if (!id) return false;
    return this.mark([id], 'none', id);
  }

  // The mark goes back with no ceremony or activity, but each mark is dated as it is made: an Undo of Reset completes
  // at the Undo's time.
  restore(id, snapshot) {
    return this.mark([id], snapshot.completed.has(id) ? 'complete' : 'none', id);
  }

  adoptLoaded(overlay) {
    this.writing.clear();
    const next = { completed: new Set(overlay.completed), completedAt: overlay.completedAt };
    this.commit(next);
    return next;
  }

  // A viewer keeps the owner's displayed progress; an owner adopts their private lane and is told what moved. `quiet`,
  // `{ nodeId, status }`, is a mark said elsewhere (Coach's receipt says the mark it writes): what it moved is left out of
  // what the room is told.
  adoptRemote(overlay, quiet = null) {
    const tree = this.collaborators.treeRef.current;
    if (!this.ownMarks || !tree) return null;
    const next = this.withMarksBeingWritten(overlay);
    const changes = progressChanges(tree, this.snapshot, next);
    const said = quiet === null ? changes : progressChanges(tree, advanceProgress(this.snapshot, [quiet.nodeId], quiet.status === 'complete' ? 'complete' : 'none', Date.now()), next);
    this.commit(next);
    this.witness(next);
    this.announceChanges(changes);
    if (said.completed.length === 0) return null;
    if (said.completed.length > 1) return completedStepsToast({ count: said.completed.length, unlocked: said.unlocked.length });
    return completedToast({
      step: tree.nodesById.get(said.completed[0])?.label?.trim() || t('roadmap.step.fallbackName'),
      unlocked: said.unlocked.map((id) => tree.nodesById.get(id)?.label || t('roadmap.step.fallbackName')),
    });
  }
}

export function useRoomProgress(collaborators) {
  const [progress, setProgress] = useState(NO_PROGRESS);
  const [returnLedger] = useState(() => new ReturnLedger());
  const [milestoneLedger] = useState(() => new MilestoneLedger());
  const acts = useRef(null);
  const args = { track, report: reportRoadmapFailure, returnLedger, milestoneLedger, ...collaborators, onChange: setProgress };
  if (!acts.current) acts.current = new RoomProgress(args);
  acts.current.update(args);
  return { progress, progressActs: acts.current };
}
