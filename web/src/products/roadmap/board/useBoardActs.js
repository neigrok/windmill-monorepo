import { useEffect, useRef, useState } from 'react';
import { HeldDelete, StepSelection, completionOutcome, creationOutcome, deletable, editGesture, onceLanded, receiptUndo, recolorOutcome } from './acts.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { sharedKind } from '../model/bulkSelection.js';
import { SkillTree } from '../model/SkillTree.js';
import { domainReading, takesMark } from '../model/domainReads.js';
import { LABELS, SAVE_FAILURE, TREE_TOAST, deleteFailedToast, openTreeLabel, treeBand } from '../copy.js';
import { fieldValue, sameFieldValue } from '../step/InlineStepDraft.js';
import { BoardQuery } from './Board.js';

export class BoardActs {
  constructor(collaborators) {
    this.update(collaborators);
    this.held = null;
    this.pending = null;
  }

  update(collaborators) { this.collaborators = collaborators; }

  recolor(ids, hue) {
    const c = this.collaborators;
    if (!c.active || !c.owner || !c.tree) return { ok: false };
    const tree = this.held ? this.held.projected(c.tree) : c.tree;
    const selection = new StepSelection(ids.filter((id) => tree.nodesById.has(id)));
    if (selection.count === 0 || sharedKind(tree, selection.ids) === hue) return { ok: true, changed: false };
    if (!c.session) {
      c.report('roadmap-board-recolor', new Error('Missing Board session'));
      return { ok: false };
    }
    let receipt;
    try {
      receipt = c.session.dispatch({ kind: 'BulkRecolor', nodeIds: selection.ids, color: hue });
    } catch (error) {
      c.report('roadmap-board-recolor', error);
      return { ok: false };
    }
    if (!receipt) return { ok: false };
    onceLanded(receipt, () => {
      const outcome = recolorOutcome(selection.ids);
      c.showToast(outcome.message, {
        surface: 'board', act: 'recolor', reveal: null, holdMs: 6000,
        action: receiptUndo({
          session: c.session, receipt,
          before: () => this.collaborators.onQuiet(),
          onReverted: () => this.collaborators.track('roadmap_board_undo', { act: 'recolor' }),
          onFailure: (error) => this.collaborators.report('roadmap-board-recolor', error),
        }),
      });
      c.track('roadmap_board_bulk', { step: 'recolor', count: countBucket(selection.count) });
    });
    return { ok: true, changed: true };
  }

  edit(request) {
    const c = this.collaborators;
    const authority = c.readEditAuthority?.() ?? { tree: c.tree, editable: c.owner, session: c.session };
    if ((!c.active && !c.graphActive) || !authority.editable || !authority.tree) return { ok: false, ...(request.field ? { reason: 'unavailable' } : {}) };
    if (request.field && authority.savingBlocked) return { ok: false, reason: 'blocked' };
    const tree = this.held ? this.held.projected(authority.tree) : authority.tree;
    const id = request.stepId ?? request.id;
    const step = tree.nodesById.get(id);
    if (!step) return { ok: false, ...(request.field ? { reason: 'unavailable' } : {}) };
    if (request.field && !request.matches(c.readInlineDraft?.())) return { ok: false, reason: 'stale' };
    if (request.field && sameFieldValue(request.field, request.value, fieldValue(step, request.field))) return { ok: true, changed: false };
    if (request.field && !sameFieldValue(request.field, request.expectedCurrentValue, fieldValue(step, request.field)))
      return { ok: false, reason: 'conflict', currentValue: fieldValue(step, request.field) };
    const gesture = editGesture(tree, request.field ? request.sparse : request);
    if (gesture === false) return { ok: false };
    if (!gesture) return { ok: true };
    if (!authority.session) {
      c.report('roadmap-board-edit', new Error('Missing Board session'));
      return { ok: false };
    }
    let receipt;
    try {
      c.onQuiet();
      receipt = authority.session.dispatch(gesture);
    } catch (error) {
      c.report('roadmap-board-edit', error);
      return { ok: false };
    }
    if (!receipt) return { ok: false };
    onceLanded(receipt, () => {
      if ('label' in gesture) {
        try {
          c.emit({ verb: 'renamed', nodeId: id, label: gesture.label, kind: gesture.color ?? step.color }, { silent: true });
        } catch (error) {
          c.report('roadmap-board-edit', error);
        }
      }
      try {
        c.track('roadmap_board_edit', {
          step: 'saved', name: 'label' in gesture, description: 'description' in gesture,
          kind: 'color' in gesture, prerequisites: (gesture.addPrerequisites?.length ?? 0) > 0 || (gesture.removePrerequisites?.length ?? 0) > 0,
        });
      } catch (error) {
        c.report('roadmap-board-edit', error);
      }
    });
    return { ok: true };
  }

  complete(id, door) {
    const c = this.collaborators;
    if (!c.active || !c.owner || !c.tree || !['swipe', 'key', 'ring'].includes(door)) return false;
    const tree = this.held ? this.held.projected(c.tree) : c.tree;
    if (domainReading(tree, c.progress).states.get(id) !== 'available') return false;
    const step = tree.nodesById.get(id);
    if (!takesMark(tree, id)) {
      this.sayTreeCompletes(step);
      return false;
    }
    const before = c.progress;
    const after = c.completeStep(id, { door: 'board', at: c.now() });
    if (after === false) return false;
    const outcome = completionOutcome(tree, before, after, id);
    c.showToast(outcome.message, {
      surface: 'board', act: 'complete', reveal: outcome.reveal, holdMs: 6000,
      action: { label: LABELS.undo, run: () => {
        const current = this.collaborators;
        try {
          current.onQuiet();
          if (current.restoreStep(id, before) === false) return;
          current.onReveal(id);
          current.track('roadmap_board_undo', { act: 'complete' });
        } catch (error) {
          current.report('roadmap-step-restore', error);
        }
      } },
    });
    c.track('roadmap_board_complete', { door });
    return true;
  }

  // A step that opens a tree completes nothing by hand: the toast says what does, and offers the way in where there is one.
  sayTreeCompletes(step) {
    const c = this.collaborators;
    const said = treeBand(step.opening, { column: 'upNext' });
    if (!said) return;
    c.showToast(said, {
      surface: 'board', act: 'tree', reveal: null, holdMs: 6000,
      ...(step.opening.leads && c.openTree ? { action: { label: openTreeLabel(step.opening), run: () => c.openTree(step.id, 'toast') } } : {}),
    });
  }

  // Sets the tree a step opens from its page over either view, `''` for none, and says so with its Undo; its events say
  // where the room's holder acts (`place`), and an attach or a change whether the tree is a top-level one or a subtree,
  // as `target` says of the tree `opens` names. A mark the step holds is set aside while the pointer stands and is back
  // once it goes. A step that opens that tree already, as when a peer set it meanwhile, takes nothing and is told nothing.
  setTree(id, opens, target = 'root') {
    const c = this.collaborators;
    if ((!c.active && !c.graphActive) || !c.owner || !c.tree) return { ok: false };
    const tree = this.held ? this.held.projected(c.tree) : c.tree;
    const step = tree.nodesById.get(id);
    if (!step) return { ok: false };
    if ((step.opens ?? '') === opens) return { ok: true };
    const view = c.active ? 'board' : 'graph';
    const mark = c.progress.completed.has(id) ? 'kept' : 'none';
    let receipt = null;
    let failed = false;
    try {
      c.onQuiet();
      receipt = c.session?.dispatch({ kind: 'SetNodeTree', id, opens }) ?? null;
    } catch (error) {
      failed = true;
      c.report('roadmap-tree-attach', error);
    }
    if (!receipt) {
      c.showToast(TREE_TOAST.failed, { act: 'notice' });
      if (opens) {
        c.track('roadmap_tree_attach', { step: step.opens ? 'change' : 'attach', band: c.band, view, place: c.place, mark,
          target: target === 'subtree' ? 'subtree' : 'root', outcome: failed ? 'failed' : 'refused' });
      } else {
        c.track('roadmap_tree_attach', { step: 'detach', band: c.band, view, place: c.place, mark, outcome: failed ? 'failed' : 'refused' });
      }
      return { ok: false };
    }
    const detached = mark === 'kept' ? TREE_TOAST.detachedMarkBack : TREE_TOAST.detached;
    onceLanded(receipt, () => {
      c.showToast(opens ? TREE_TOAST.attached : detached, {
        act: opens ? 'attach' : 'detach', reveal: null, holdMs: 6000,
        action: receiptUndo({
          session: c.session, receipt,
          before: () => this.collaborators.onQuiet(),
          onReverted: () => this.collaborators.track('roadmap_tree_attach', { step: 'undo', band: this.collaborators.band, view, place: this.collaborators.place }),
          onFailure: (error) => this.collaborators.report('roadmap-tree-attach', error),
        }),
      });
      if (opens) c.track('roadmap_tree_attach', { step: step.opens ? 'change' : 'attach', band: c.band, view, place: c.place, mark, target: target === 'subtree' ? 'subtree' : 'root' });
      else c.track('roadmap_tree_attach', { step: 'detach', band: c.band, view, place: c.place, mark });
    });
    return { ok: true };
  }

  create(request) {
    const c = this.collaborators;
    if ((!c.active && !c.graphActive) || !c.owner || !c.tree) return { ok: false };
    const graph = !c.active && c.graphActive;
    if (!c.session) {
      c.report('roadmap-board-create', new Error('Missing Board session'));
      return { ok: false };
    }
    let receipt;
    let outcome;
    try {
      const tree = this.held ? this.held.projected(c.tree) : c.tree;
      const nextTree = new SkillTree({ id: tree.id, title: tree.title, author: tree.author,
        nodes: [...tree.nodes, { ...request, prerequisites: [...request.prerequisites] }] });
      outcome = creationOutcome(nextTree, c.progress, graph ? new BoardQuery() : c.query, request.id);
      receipt = c.session.dispatch({ kind: 'CreateNode', ...request });
    } catch (error) {
      c.report('roadmap-board-create', error);
      return { ok: false };
    }
    if (!receipt) return { ok: false };
    onceLanded(receipt, () => {
      if (outcome.filterCleared) c.setQuery(outcome.query);
      const reveal = graph ? c.onGraphReveal : c.onReveal;
      reveal(outcome.reveal);
      c.showToast(outcome.message, {
        surface: graph ? 'graph' : 'board', act: 'create', reveal: outcome.reveal, holdMs: 6000,
        ...(graph ? { focusTarget: c.graphFocusTarget } : {}),
        action: receiptUndo({
          session: c.session, receipt,
          onReverted: () => {
            const current = this.collaborators;
            current.onQuiet();
            if (graph) current.track('roadmap_graph_toast', { act: 'create', step: 'undo' });
            else current.track('roadmap_board_undo', { act: 'create' });
          },
          onFailure: (error) => this.collaborators.report('roadmap-board-create', error),
        }),
      });
      if (graph) c.track('roadmap_graph_toast', { act: 'create', step: 'shown' });
      c.track('roadmap_board_create', { step: 'saved', column: outcome.column, filterCleared: outcome.filterCleared });
    });
    return { ok: true };
  }

  deletePrompt(step) {
    if (step !== 'confirm' && step !== 'cancel') return;
    const c = this.collaborators;
    const view = c.active ? 'board' : 'graph';
    c.track('roadmap_board_delete', { step, view });
  }

  delete(ids, door = 'menu') {
    const c = this.collaborators;
    const selected = [...new Set(ids)];
    if ((!c.active && !c.graphActive) || !c.owner || !c.tree || !['menu', 'key', 'bulk'].includes(door)) return false;
    const graph = !c.active && c.graphActive;
    if (graph && door !== 'menu') return false;
    const surface = graph ? 'graph' : 'board';
    const tree = this.held ? this.held.projected(c.tree) : c.tree;
    if (!deletable(tree, selected)) return false;
    this.release('replaced');
    const held = new HeldDelete(selected, tree.nodesById.get(selected[0]).label);
    if (!c.session?.ready) {
      this.deleteFailed(held, { door, surface, outcome: 'not_ready' });
      return false;
    }
    this.held = held;
    this.pending = { held, session: c.session, surface, door };
    c.session.holdAct(() => {
      this.cancelHold(held, graph);
      this.collaborators.clearBoardToast?.();
    });
    c.onHeld(held);
    c.showToast(held.message, {
      surface, act: 'delete', reveal: null, holdMs: 9000, holdsDelete: true,
      onLeave: (via) => { if (this.held === held) this.release(via); },
      action: { label: LABELS.undo, run: () => this.cancelHold(held, graph) },
    });
    if (graph) c.track('roadmap_graph_toast', { act: 'delete', step: 'shown' });
    c.track('roadmap_board_delete', { step: 'held', door, view: surface });
    if (door === 'bulk') c.track('roadmap_board_bulk', { step: 'delete', count: countBucket(selected.length) });
    return true;
  }

  // Toast Undo and ⌘Z both end here: nothing was written, so nothing is sent and the stack is as it was.
  cancelHold(held, graph) {
    if (this.held !== held) return;
    this.pending.session.endHeldAct();
    this.held = null;
    this.pending = null;
    const current = this.collaborators;
    current.onQuiet();
    current.onHeld(null);
    if (graph) {
      current.onGraphReveal(held.ids[0]);
      current.track('roadmap_graph_toast', { act: 'delete', step: 'undo' });
      return;
    }
    current.onReveal(held.ids[0]);
    current.track('roadmap_board_undo', { act: 'delete' });
  }

  release(via = 'left') {
    const pending = this.pending;
    if (!pending) return;
    this.pending = null;
    this.held = null;
    pending.session.endHeldAct();
    const c = this.collaborators;
    let outcome = null;
    try {
      const receipt = pending.session.dispatch({ kind: 'BulkDelete', nodeIds: pending.held.ids });
      if (receipt) onceLanded(receipt, () => c.track('roadmap_board_delete', { step: 'sent', via, view: pending.surface }));
      if (!receipt) c.onQuiet();
      if (!receipt && !pending.session.ready) outcome = 'not_ready';
    } catch (error) {
      c.onQuiet();
      c.report('roadmap-board-delete', error);
      outcome = 'error';
    }
    c.onHeld(null);
    if (outcome) this.deleteFailed(pending.held, { door: pending.door, surface: pending.surface, outcome, say: via === 'timer' });
  }

  // The step stands, and the person is told while their toast is the one to tell them: a replacing or left toast says nothing.
  deleteFailed(held, { door, surface, outcome, say = true }) {
    const c = this.collaborators;
    if (outcome === 'not_ready') console.warn('[sync] a delete could not land: the session is not ready');
    c.track('roadmap_board_delete', { step: 'failed', outcome, view: surface });
    if (!say) return;
    c.showToast(deleteFailedToast({ step: held.subject, count: held.ids.length }), {
      surface, act: 'delete', reveal: null,
      action: { label: SAVE_FAILURE.retry, run: () => {
        this.collaborators.track('roadmap_board_delete', { step: 'retry', view: surface });
        this.delete(held.ids, door);
      } },
    });
  }

  // The page is going: the session turns synchronous first, so the release lands before the document does.
  leavePage() {
    this.pending?.session.leavePage();
    this.release('left');
  }

  revealToast(toast) {
    if (!toast?.reveal || !['complete', 'create'].includes(toast.act)) return;
    const c = this.collaborators;
    const tree = this.held ? this.held.projected(c.tree) : c.tree;
    const step = tree?.nodesById.get(toast.reveal);
    if (!step) return;
    const query = c.query.revealing(step, tree);
    if (query !== c.query) c.setQuery(query);
    c.onReveal(toast.reveal);
    c.track('roadmap_board_toast_reveal', { act: toast.act });
  }
}

export function useBoardActs(collaborators) {
  const [held, setHeld] = useState(null);
  const controller = useRef(null);
  const args = { ...collaborators, onHeld: setHeld };
  if (!controller.current) controller.current = new BoardActs(args);
  controller.current.update(args);
  const acts = controller.current;
  const receiptRef = useRef({ session: collaborators.session, version: collaborators.receiptVersion });
  useEffect(() => {
    const previous = receiptRef.current;
    receiptRef.current = { session: collaborators.session, version: collaborators.receiptVersion };
    if (previous.session !== collaborators.session || previous.version == null || collaborators.receiptVersion <= previous.version) return;
    acts.collaborators.dismissInvalidatedToast?.();
  }, [acts, collaborators.session, collaborators.receiptVersion]);
  useEffect(() => {
    const surface = collaborators.active ? 'board' : collaborators.graphActive ? 'graph' : null;
    if (collaborators.owner && surface && (!acts.pending || acts.pending.surface === surface)) {
      if (!collaborators.active) collaborators.clearBoardToast?.();
      return;
    }
    acts.release('left');
    collaborators.clearBoardToast?.();
  }, [acts, collaborators.active, collaborators.graphActive, collaborators.owner]);
  useEffect(() => () => acts.release('left'), [acts, collaborators.treeId]);
  useEffect(() => {
    const leave = () => {
      acts.leavePage();
      acts.collaborators.clearBoardToast?.();
    };
    window.addEventListener('pagehide', leave);
    return () => { window.removeEventListener('pagehide', leave); acts.release('left'); };
  }, [acts]);
  return { held, acts };
}
