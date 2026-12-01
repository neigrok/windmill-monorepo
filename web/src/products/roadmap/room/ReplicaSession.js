// The room's writes on the device's copy (roadmap-on-the-engine.md §5, §8.4): the slice of roadmap's own session that the
// room's write paths call, each write one of the domain's acts on the kit's runner, so every control, toast and event
// stays the room's own. A gesture is decided before anything is written: one the domain refuses applies nothing, as a
// gesture nothing applies to with the switch off, and is said in that room's words; one it takes is written, and its
// receipt says once it has landed, so the room shows a success only for what was written. A gesture made of several of
// the domain's acts is one composed act (domain-kit.md §9.7): each part reads what the parts before it plan, a refusal
// of any part writes nothing, and its one Undo takes back every part. The keyboard's Undo and Redo walk the room's own
// stack of those receipts (§5 Undo). It decides nothing itself: what a write is and what it refuses are the domain's.

import { ActDecision } from '../../../platform/domain-kit/acts.js';
import { firstGone } from '../../../platform/domain-kit/actions.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { track as trackEvent } from '../../../telemetry/beacon.js';
import { REFUSED_CAPACITY } from '../copy.js';
import { t } from '../i18n/index.js';
import { InadmissibleGuide, admitsGuide } from '../guide/GuideDraft.js';
import { workspaceLink } from '../model/NodeWorkspace.js';
import { BoundaryFailure, reportRoadmapFailure } from '../reportFailure.js';
import { ChangeKind, CreateKind, DeleteKind, RecolourKind } from '../domain/kinds.js';
import { ClearPointer, Complete, Reset, SetPointer } from '../domain/progress.js';
import { RoadmapChecks, RoadmapRefusals, RoadmapScopes } from '../domain/roadmapRules.js';
import { DeleteRoadmap, SetVisibility, WriteRoadmap } from '../domain/roadmaps.js';
import { HeldDeletion } from '../identity/HeldDeletion.js';
import { ChangePrerequisites, ChangeStep, CreateStep, DeleteStep, ImportSteps, MoveStep, RoadmapStep } from '../domain/steps.js';
import { AddStepLink, AddSubtask, ChangeSubtask, DeleteStepLink, DeleteSubtask, StepNote, StepNoteValue, Subtask } from '../domain/workspace.js';

// An Undo or a Redo of a gesture that wrote nothing, or whose Undo had nothing to take back.
const NOTHING_TO_TAKE_BACK = Object.freeze({ kind: 'unavailable' });

// The fields of a step a gesture that changes it may carry, each written whole: its web links among them.
const STEP_FIELDS = Object.freeze(['label', 'description', 'color', 'links']);

// A write's receipt, `{ act, undo, landed }`: the id of the act it wrote and that act's Undo handle, once it has (null
// where it wrote nothing), and its parts' results once it was taken (null where it was not).
function receiptOf(written) {
  return Object.freeze({ act: written.then(({ act }) => act), undo: written.then(({ receipt }) => receipt?.undo ?? null),
    landed: written.then(({ complete, results }) => (complete ? results : null)) });
}

// §5 Undo: what an Undo or a Redo came to, once the engine answers: `applied` where it changed what the device holds,
// `skipped` where it changed nothing, a write the device had not seen standing in its way, `unavailable` where there was
// nothing to take back, and `pending` while the server still settles it. A copy whose Undos no server settles (`settles`
// false), a signed-out one, which sends nothing, has its Undo final as the device draws it.
function inverseOutcome(result, settles) {
  if (result === null || result.kind === 'unavailable') return 'unavailable';
  if (result.kind === 'pending' && settles) return 'pending';
  const applied = result.kind === 'settled' ? result.appliedCount > 0 : result.kind === 'pending' ? result.localChanged : result.changed;
  return applied ? 'applied' : 'skipped';
}

// What the room says of a write the domain refused where it was made, in the words it says them today: a roadmap at its
// cap and a link that would close a loop. Any other refusal says nothing, as a write that found nothing to change.
function limitWords(refusal) {
  if (refusal.kind === 'full') return REFUSED_CAPACITY.title;
  if (refusal.kind === 'invalid' && refusal.violation.rule === RoadmapChecks.cycle) return t('roadmap.connect.loop');
  return null;
}

// A step in the room's shape (a paste's, a quest's or a birth's) as the domain imports one: a web link a pasted plan or a
// quest names by its bare address is that address with no label, and one with no address carries nothing.
export function importedStep(step) {
  const links = (step.links ?? []).map((link) => (typeof link === 'string' ? { url: link, label: '' } : { url: link?.url ?? '', label: link?.label ?? '' }))
    .filter((link) => link.url.trim() !== '');
  return { key: step.id, label: step.label ?? '', icon: step.icon ?? '', color: step.color ?? 'terracotta',
    ...(step.description ? { description: step.description } : {}), ...(links.length > 0 ? { links } : {}) };
}

export class ReplicaSession {
  // `roadmap` reads the room's roadmap as the replica holds it now (`ReplicaRoadmap`); `say` shows the room's toast;
  // `onStatus` tells the room's status line that its receipts changed; `settles` answers whether a server settles the
  // Undos of the copy the room writes, which it does of an account's and not of the signed-out browser's own.
  constructor({ treeId, runner, roadmap, say, settles, onStatus = () => {}, report = reportRoadmapFailure, track = trackEvent }) {
    this.treeId = treeId;
    this.runner = runner;
    this.settles = settles;
    this.roadmap = roadmap;
    this.say = say;
    this.onStatus = onStatus;
    this.report = report;
    this.track = track;
    this.ready = true;
    this.closed = false;
    this.receiptVersion = 0;
    // Each gesture's receipt (`receiptOf`).
    this.undoStack = [];
    // Each write of the person's own overlay whose maker keeps its Undo (`markUndoably`, `keepUndoably`), out of the stack.
    this.kept = [];
    // Each gesture taken back, `{ inverse, undo }`: its act's Undo once asked (null where there was none), and the Undo
    // handle it was asked with, which its Redo takes.
    this.redoStack = [];
    // Each Undo or Redo the engine is still settling, by its request: what it was (`undo` or `redo`), and how to hand on
    // its result once it has settled.
    this.settling = new Map();
    // What each receipt's Undo came to, by the receipt, once the engine has settled it (`trackInverse`).
    this.undone = new WeakMap();
    // The act of each Undo a revert waits on, kept until the engine settles it: the engine forgets an Undo whose act it
    // let go of.
    this.reverting = new Set();
    this.heldAct = null;
    // The last picture of the roadmap the room was shown (`treeData`).
    this.shown = null;
    this.workspace = new ReplicaWorkspace(this);
  }

  // Runs one write's acts as one composed act and answers the act it wrote (null where it wrote nothing), its receipt,
  // each part's result, and whether it was taken. A refusal of any part writes nothing and is said, in the words the
  // room says it today; a failure is reported under the write's name, the one report it gets.
  async write(acts, what) {
    let outcome;
    try {
      outcome = await this.runner.runComposed(acts);
    } catch (error) {
      this.report('roadmap-replica-write', error, { write: what });
      return { act: null, receipt: null, results: [], complete: false };
    }
    if (outcome.kind === 'refused') {
      this.refused(outcome.refusal, what);
      return { act: null, receipt: null, results: [], complete: false };
    }
    const receipt = outcome.kind === 'committed' ? outcome.receipt : null;
    return { act: receipt?.gestureId ?? null, receipt, results: outcome.results, complete: true };
  }

  // An act's decision over what the replica holds now, before anything is written (plan time), as the kit's runner
  // decides it (`decideAct`), with a record a segment names that the replica no longer draws as its refusal. Each part of
  // a gesture is decided on its own here; the composed commit decides them again in order. A mint here is spent on nothing.
  decide(act) {
    const { replica, registry } = this.runner;
    const moment = this.runner.moment();
    const context = {
      now: moment.now.ms,
      inScope: (scope, body) => body({ ...replica.read(scope), now: moment.now.ms }),
      finishLoad: () => {},
      mintID: (type) => replica.mintId(type, new Set()),
      opaqueID: () => replica.opaqueID(),
    };
    const decided = this.runner.decideAct(act, context, moment);
    if (decided.kind !== 'write') return decided;
    for (const { scope, plan } of decided.plan.segments) {
      const missing = firstGone(plan, this.runner.viewsOf(scope, replica.read(scope)), scope, registry);
      if (missing) return ActDecision.refuse(act.refusals.ofRefused(missing));
    }
    return decided;
  }

  // The first of the acts the domain refuses at plan time, said in the switch-off room's words, or null where it takes
  // them all.
  refusedOf(acts, what) {
    const refused = acts.map((act) => this.decide(act)).find((decided) => decided.kind === 'refuse');
    if (!refused) return null;
    this.refused(refused.refusal, what);
    return refused.refusal;
  }

  refused(refusal, what) {
    this.track('roadmap_write_refused', { write: what, refusal: refusal.kind });
    const words = limitWords(refusal);
    if (words) this.say(words, { act: 'notice' });
  }

  // A write no stack holds: its act's Undo is never asked, so the engine keeps nothing of it.
  async settle(acts, what) {
    const written = await this.write(acts, what);
    await this.release(written.act);
    return written;
  }

  async release(act) {
    if (act === null) return;
    try {
      await this.runner.release(act);
    } catch (error) {
      this.report('roadmap-replica-write', error, { write: 'release' });
    }
  }

  // One of the room's gestures as the domain's acts, decided first and then written as one composed act; its receipt is
  // on the Undo stack at once, and its Undo waits for the act to be written. A gesture none of the acts applies to, or
  // one the domain refuses, is null, as a gesture nothing applies to is today.
  dispatch(gesture) {
    const receipt = this.receipted(this.actsOf(gesture), gesture.kind, this.undoStack);
    if (receipt !== null) this.dropRedo();
    return receipt;
  }

  // One of the room's gestures whose maker keeps its Undo out of the stack (Roadmap Coach's write of the person's own
  // checklist alone, as the room's own workspace edits never enter the stack): decided and written as `dispatch` does,
  // its receipt kept until it is reverted or forgotten, or the room closes.
  keepUndoably(gesture) {
    return this.receipted(this.actsOf(gesture), gesture.kind, this.kept);
  }

  // A write's acts, decided first and then written as one composed act, its receipt held where its Undo is asked:
  // `held`, the stack or the receipts kept out of it. Null where no act applies or the domain refuses one.
  receipted(acts, what, held) {
    if (acts.length === 0 || this.refusedOf(acts, what)) return null;
    const receipt = receiptOf(this.write(acts, what));
    held.push(receipt);
    return receipt;
  }

  // The domain's acts that make one of the room's gestures, the parts of its one act in order. A gesture that changes a
  // step carries any of its fields (`STEP_FIELDS`), and an edit the labels of new items for the end of its checklist, the
  // person's own (`subtasks`); a gesture on several steps is the act on each in turn; links to remove are each step's
  // prerequisites, one act a step; a paste's steps arrive with the marks its plan brings done, and its new kinds follow
  // its steps, whose colours name their hues.
  actsOf(gesture) {
    const tree = this.treeId;
    const fields = (names) => Object.fromEntries(names.filter((name) => name in gesture).map((name) => [name, gesture[name]]));
    const unlinking = (links) => [...new Set(links.map((link) => link.to))]
      .map((to) => new ChangePrerequisites(tree, to, { remove: links.filter((link) => link.to === to).map((link) => link.from) }));
    switch (gesture.kind) {
      case 'CreateNode': return [new CreateStep(tree, { label: gesture.label ?? '', icon: gesture.icon ?? '', color: gesture.color ?? 'terracotta',
        ...(gesture.description ? { description: gesture.description } : {}) }, gesture.prerequisites ?? (gesture.parentId ? [gesture.parentId] : []), gesture.id)];
      case 'RenameNode':
      case 'DescribeNode':
      case 'SetNodeColor': return [new ChangeStep(tree, gesture.id, fields(STEP_FIELDS))];
      case 'EditNode': {
        const changes = fields(STEP_FIELDS);
        const prerequisites = { add: gesture.addPrerequisites ?? [], remove: gesture.removePrerequisites ?? [] };
        return [
          ...(Object.keys(changes).length ? [new ChangeStep(tree, gesture.id, changes)] : []),
          ...(prerequisites.add.length || prerequisites.remove.length ? [new ChangePrerequisites(tree, gesture.id, prerequisites)] : []),
          ...(gesture.subtasks ?? []).map((label) => AddSubtask(tree, gesture.id, label)),
        ];
      }
      case 'SetNodeOrder': return [new MoveStep(tree, gesture.id, gesture.below, gesture.siblings)];
      case 'AddEdge': return [new ChangePrerequisites(tree, gesture.to, { add: [gesture.from] })];
      case 'RemoveEdge': return unlinking([gesture]);
      case 'ReconnectEdge': return gesture.oldTo === gesture.newTo
        ? [new ChangePrerequisites(tree, gesture.newTo, { add: [gesture.newFrom], remove: [gesture.oldFrom] })]
        : [...unlinking([{ from: gesture.oldFrom, to: gesture.oldTo }]), new ChangePrerequisites(tree, gesture.newTo, { add: [gesture.newFrom] })];
      case 'DeleteNode': return [new DeleteStep(tree, gesture.id)];
      case 'BulkDelete': {
        const doomed = new Set(gesture.nodeIds);
        return [...gesture.nodeIds.map((id) => new DeleteStep(tree, id)),
          ...unlinking((gesture.edges ?? []).filter((link) => !doomed.has(link.from) && !doomed.has(link.to)))];
      }
      case 'BulkRecolor': return gesture.nodeIds.map((id) => new ChangeStep(tree, id, { color: gesture.color }));
      case 'ImportSubgraph': {
        const keys = new Set(gesture.nodes.map((step) => step.id));
        const imported = {
          steps: gesture.nodes.map(importedStep),
          links: gesture.edges.filter((link) => keys.has(link.from)).map((link) => [link.from, link.to]),
        };
        const done = gesture.nodes.filter((step) => step.status === 'complete').map((step) => step.id);
        return [new ImportSteps(tree, imported, gesture.edges.find((link) => !keys.has(link.from))?.from ?? null, done),
          ...(gesture.kinds ?? []).map((kind) => new CreateKind(tree, { hue: kind.hue, label: kind.label ?? '', description: kind.description ?? '' }))];
      }
      case 'SetNodeTree': return [gesture.opens ? SetPointer(tree, gesture.id, gesture.opens) : ClearPointer(tree, gesture.id)];
      case 'AddKind': return [new CreateKind(tree, { hue: gesture.hue })];
      case 'RenameKind':
      case 'DescribeKind': return [new ChangeKind(tree, gesture.id, fields(['label', 'description']))];
      case 'RecolorKind': return [new RecolourKind(tree, gesture.id, gesture.hue)];
      case 'RemoveKind': return [new DeleteKind(tree, gesture.id)];
      default: return [];
    }
  }

  // Each step's Complete or Reset. A step whose pointer opens a standing roadmap is read so from the account, as the
  // domain asks of its caller.
  marksOf(nodeIds, status) {
    const roadmap = this.roadmap();
    const opening = new Map(roadmap.account.openingsOf(this.treeId).map((each) => [each.node, each]));
    const opensStanding = (id) => opening.get(id)?.kind === 'pointer' && roadmap.account.locate(opening.get(id).tree).standing === 'standing';
    return nodeIds.map((id) => (status === 'complete' ? Complete(this.treeId, id, { opensStanding: opensStanding(id) }) : Reset(this.treeId, id)));
  }

  // The owner's marks, out of the Undo stack, decided first; false where the domain refuses one, so the room marks nothing.
  markProgress(nodeIds, status) {
    const acts = this.marksOf(Array.isArray(nodeIds) ? nodeIds : [nodeIds], status);
    if (this.refusedOf(acts, 'mark')) return false;
    this.settle(acts, 'mark');
    return true;
  }

  // One step's mark whose maker keeps its Undo (Roadmap Coach's direct write): decided and written as the owner's marks
  // are, out of the Undo stack, its receipt kept until it is reverted or forgotten, or the room closes. Null where the
  // domain refuses it.
  markUndoably(nodeId, status) {
    return this.receipted(this.marksOf([nodeId], status), 'mark', this.kept);
  }

  // A roadmap's name, out of the Undo stack as a rename is today. A subtree's name is its owning step's label, so a
  // subtree is renamed there.
  renameTree(title) {
    const next = title.trim();
    if (next) this.renameRoadmap(this.treeId, next);
    return true;
  }

  // Any roadmap of the account renamed, answering whether the name landed.
  async renameRoadmap(id, title) {
    const parent = this.roadmap().account.locate(id).place?.parent ?? null;
    const act = parent === null ? new WriteRoadmap(id, { title }) : new ChangeStep(parent.tree, parent.step, { label: title });
    const { complete } = await this.settle([act], 'title');
    return complete;
  }

  // A root's deletion, held nine seconds and permanent once the hold ends (R-7), out of the Undo stack: its one Undo is
  // `undeleteRoadmap` within the hold. Answers the deletion while it is held, null where the roadmap was gone already;
  // where it was not written, throws what this door has already reported or said.
  async deleteRoadmap(id) {
    const { receipt, complete } = await this.write([new DeleteRoadmap(id)], 'deleteRoadmap');
    if (!complete) throw new BoundaryFailure('The roadmap was not deleted');
    return receipt ? new HeldDeletion({ treeId: id, actId: receipt.gestureId, releaseAt: receipt.releaseAt }) : null;
  }

  // Answers whether the deletion was taken back: only while every entry of it is still held.
  async undeleteRoadmap(deletion) {
    try {
      return await this.runner.cancelHeld(deletion.actId);
    } catch (error) {
      this.report('roadmap-replica-write', error, { write: 'undeleteRoadmap' });
      return false;
    }
  }

  // The guide, out of the Undo stack as today. Text a guide may not hold never reaches the replica.
  setGuide(guide) {
    if (!admitsGuide(guide)) throw new InadmissibleGuide();
    this.settle([new WriteRoadmap(this.treeId, { guide })], 'guide');
    return true;
  }

  // A root's visibility, settled before the share dialog says so; a write that did not land throws, as a refused
  // request does, what this door has already reported or said.
  async setVisibility(visibility) {
    const { complete } = await this.settle([new SetVisibility(this.treeId, visibility)], 'visibility');
    if (!complete) throw new BoundaryFailure('The visibility was not written');
  }

  // A held delete is the last act though nothing is written yet: the next Undo takes it back.
  holdAct(cancel) {
    this.heldAct = cancel;
  }

  endHeldAct() {
    this.heldAct = null;
  }

  // The last gesture on the stack, taken back by its act's Undo; it waits on the Redo stack.
  undo() {
    if (this.heldAct) {
      this.heldAct();
      return;
    }
    const done = this.undoStack.pop();
    if (!done) return;
    this.bump();
    this.redoStack.push(Object.freeze({ inverse: this.inverse(done), undo: done.undo }));
  }

  redo() {
    const undone = this.redoStack.pop();
    if (!undone) return;
    this.bump();
    const undo = this.reapply(undone);
    this.undoStack.push(Object.freeze({ act: undo.then((act) => act?.actId ?? null), undo }));
  }

  // Takes back what the receipt wrote, leaving alone anything written since, and lets the receipt go; Redo cannot bring
  // it back. False where the room holds no such receipt, else what its Undo came to once the engine has settled it
  // (`inverseOutcome`): one the server settles waits for the server, and one of a copy no server settles is final as the
  // device draws it. Its act is kept while the engine still settles it, or until the room closes.
  revert(receipt) {
    if (!this.letGo(receipt)) return false;
    return this.inverse(receipt).then(async (inverse) => {
      const act = inverse?.inverseActId ?? null;
      if (act !== null) this.reverting.add(act);
      const outcome = (await this.undone.get(receipt)) ?? 'unavailable';
      const settling = inverse?.kind === 'pending' && this.runner.inverseResult(inverse.requestId).kind === 'pending';
      if (!settling && this.reverting.delete(act)) await this.release(act);
      return outcome;
    });
  }

  // A receipt whose write wrote nothing, let go, so the next Undo reaches the act before it.
  forget(receipt) {
    if (this.letGo(receipt)) receipt.act.then((act) => this.release(act));
  }

  // A receipt out of the stack, or out of the marks kept for their Undo: false where the room holds it in neither.
  letGo(receipt) {
    const stacked = this.undoStack.indexOf(receipt);
    if (stacked !== -1) {
      this.undoStack.splice(stacked, 1);
      this.dropRedo();
      return true;
    }
    const kept = this.kept.indexOf(receipt);
    if (kept === -1) return false;
    this.kept.splice(kept, 1);
    return true;
  }

  // A gesture's act taken back by the Undo its receipt carries, answering it (null where it wrote nothing or has none);
  // the act itself leaves the engine's journal once its Undo is asked.
  async inverse(done) {
    const act = await done.undo;
    if (act === null) {
      this.trackInverse('undo', NOTHING_TO_TAKE_BACK);
      return null;
    }
    let result = null;
    try {
      result = await this.runner.undo(act);
    } catch (error) {
      this.report('roadmap-replica-write', error, { write: 'undo' });
    }
    if (result) this.undone.set(done, this.trackInverse('undo', result));
    await this.release(act.actId);
    return result?.kind === 'unavailable' ? null : result;
  }

  // A gesture taken back, written again: answers the Undo of the act its Redo wrote, checked as the gesture's was.
  async reapply(undone) {
    const inverse = await undone.inverse;
    if (inverse === null) {
      this.trackInverse('redo', NOTHING_TO_TAKE_BACK);
      return null;
    }
    let redone = null;
    try {
      redone = await this.runner.redo(inverse.requestId, await undone.undo);
    } catch (error) {
      this.report('roadmap-replica-write', error, { write: 'redo' });
    }
    if (redone) this.trackInverse('redo', redone.result);
    await this.release(inverse.inverseActId);
    return redone?.undo ?? null;
  }

  // §5 Undo: what an Undo or a Redo came to (`inverseOutcome`), told to the intake once the engine knows, as soon as it
  // is asked, so one the server still settles is followed from then on and told once it has; answers its outcome once
  // settled. The person is shown nothing of a skip yet.
  trackInverse(action, result) {
    const outcome = inverseOutcome(result, this.settles());
    if (outcome === 'pending') return new Promise((resolve) => this.settling.set(result.requestId, { action, resolve }));
    this.track('roadmap_undo', { action, outcome });
    return Promise.resolve(outcome);
  }

  // The replica changed: each Undo or Redo that has settled since it was asked is told.
  followInverses() {
    for (const [requestId, { action, resolve }] of this.settling) {
      const result = this.runner.inverseResult(requestId);
      if (result.kind === 'pending') continue;
      this.settling.delete(requestId);
      resolve(this.trackInverse(action, result));
    }
  }

  dropRedo() {
    const dropped = this.redoStack.splice(0);
    for (const undone of dropped) undone.inverse.then((inverse) => this.release(inverse?.inverseActId ?? null));
  }

  bump() {
    this.receiptVersion += 1;
    this.onStatus();
  }

  // Every step the roadmap holds, present or deleted, so a new step never takes one's id.
  knownNodeIds() {
    return this.roadmap().account.trees.get(this.treeId)?.nodes.map((step) => step.id) ?? [];
  }

  // A new step's id, minted as the domain mints one, from the engine's random source, and none the roadmap holds.
  mintStepId() {
    return String(this.runner.mint(RoadmapStep, RoadmapScopes.tree(this.treeId)).record);
  }

  // The roadmap as the room's tree data, as the replica holds it now; one that stopped standing while the room is open
  // keeps its last picture, as the room does.
  treeData() {
    this.shown = this.roadmap().seed ?? this.shown;
    return this.shown;
  }

  // The engine keeps what was written in the device's store; nothing waits on the page to flush.
  leavePage() {}

  close() {
    this.closed = true;
    this.ready = false;
    this.heldAct = null;
    for (const done of [...this.undoStack.splice(0), ...this.kept.splice(0)]) done.act.then((act) => this.release(act));
    for (const act of this.reverting) this.release(act);
    this.reverting.clear();
    this.dropRedo();
  }
}

// The owner's workspace of a step on the device's copy (R-3): subtasks and links by the domain's actions, and the note
// through the kit's one draft of it, saved in place. Nothing here enters the Undo stack, as nothing of the workspace
// does today.
export class ReplicaWorkspace {
  constructor(session) {
    this.session = session;
    this.notes = new Map();
  }

  get treeId() { return this.session.treeId; }

  addSubtask(step, label) {
    const text = label.trim();
    if (text) this.session.settle([AddSubtask(this.treeId, step, text)], 'workspace');
  }

  toggleSubtask(step, subtask) {
    const scope = RoadmapScopes.overlay(this.treeId);
    const held = this.session.runner.read(scope, (read) => read.repository(Subtask).find(new Id(subtask, Subtask), 'drawn'));
    if (held) this.session.settle([ChangeSubtask(this.treeId, subtask, { done: !held.done })], 'workspace');
  }

  editSubtask(step, subtask, label) {
    const text = label.trim();
    if (text) this.session.settle([ChangeSubtask(this.treeId, subtask, { label: text })], 'workspace');
  }

  deleteSubtask(step, subtask) {
    this.session.settle([DeleteSubtask(this.treeId, subtask)], 'workspace');
  }

  // A link as the room reads an address today, its title the person's own words where they gave any.
  addLink(step, value) {
    const link = workspaceLink(value);
    if (link) this.session.settle([AddStepLink(this.treeId, step, { url: link.url, title: link.title })], 'workspace');
  }

  deleteLink(step, link) {
    this.session.settle([DeleteStepLink(this.treeId, link)], 'workspace');
  }

  // The step's one note draft, opened again while it holds nothing unsaved so it starts from what the replica holds.
  async setNote(step, text) {
    const scope = RoadmapScopes.overlay(this.treeId);
    const id = new Id(step, StepNote);
    const held = this.notes.get(step);
    const open = held?.isDirty ? held : this.session.runner.openOrNew(StepNote, id, new StepNoteValue(id), scope);
    const draft = open.edit((note) => new StepNoteValue(note.id, text));
    this.notes.set(step, draft);
    const { result, draft: after } = await this.session.runner.save(draft, RoadmapRefusals, scope);
    if (this.notes.get(step) === draft) this.notes.set(step, after);
    if (result.kind === 'failed') this.session.report('roadmap-replica-write', result.error, { write: 'note' });
    if (result.kind === 'refused') this.session.refused(result.refusal, 'note');
    if (result.kind === 'saved' && result.receipt) await this.session.release(result.receipt.gestureId);
  }
}
