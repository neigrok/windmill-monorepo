import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { readNavigation, subscribeNavigation, pushEntry, replaceEntry, requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { StepSelection, deletable } from './acts.js';
import { stepOf } from '../step/stepAddress.js';
import { boardFocusTarget } from './traversal.js';
import { selectedCount, selectingAnnouncement } from '../copy.js';

const IDLE = { phase: 'idle', visit: null, ids: [], last: null, announcement: '', focus: null };
const SELECTING = new Set(['cards', 'kinds', 'closingKinds']);

export function selectionState(state, event) {
  switch (event.type) {
    case 'start':
      if (state.phase !== 'idle') return state;
      return { phase: 'cards', visit: event.visit, ids: [event.visit.id], last: event.visit.id, announcement: selectingAnnouncement({ count: 1 }), focus: 'start' };
    case 'toggle':
      if (!SELECTING.has(state.phase)) return state;
      return { ...state, ids: event.ids, last: event.id, announcement: selectedCount({ count: event.ids.length }) };
    case 'pruned': {
      if (!SELECTING.has(state.phase)) return state;
      const ids = state.ids.filter((id) => !event.ids.includes(id));
      return { ...state, ids, announcement: selectedCount({ count: ids.length }) };
    }
    case 'openKinds':
      if (state.phase !== 'cards') return state;
      return { ...state, phase: 'kinds' };
    case 'closeKinds':
      if (state.phase !== 'kinds') return state;
      return { ...state, phase: 'closingKinds' };
    case 'returned':
      if (!SELECTING.has(state.phase)) return state;
      return { ...state, phase: event.kinds ? 'kinds' : 'cards' };
    case 'end':
      if (!SELECTING.has(state.phase)) return state;
      return {
        ...state,
        phase: state.phase === 'closingKinds' ? 'endingKinds' : 'ending',
        focus: event.restore ? 'restore' : null,
        announcement: '',
      };
    case 'leaveKinds':
      if (state.phase !== 'endingKinds') return state;
      return { ...state, phase: 'ending' };
    case 'left':
      if (!['ending', 'endingKinds'].includes(state.phase)) return state;
      return { ...IDLE, visit: state.focus ? state.visit : null, last: state.focus ? state.last : null, focus: state.focus };
    case 'focused':
      if (!state.focus) return state;
      if (state.focus === 'restore' && state.phase !== 'idle') return state;
      return { ...state, visit: state.phase === 'idle' ? null : state.visit, last: state.phase === 'idle' ? null : state.last, focus: null };
    default:
      return state;
  }
}

export function useStepSelection({ tree, board, shown, doneExpanded, active, enabled, root, leaving, onSelect, onRecolor, onDelete }) {
  const [state, setState] = useState(IDLE);
  const current = useRef(null);
  const ownedTokens = useRef(new Set());
  const derived = useMemo(() => {
    const valid = enabled && board && state.visit?.treeId === tree?.treeId && state.visit?.column === shown;
    if (!SELECTING.has(state.phase) || !valid) return { selection: null, removed: [], valid };
    const pruned = new StepSelection(state.ids).prune(board, shown, { doneExpanded });
    const ids = pruned.ids.filter((id) => deletable(tree, [id]));
    const removed = state.ids.filter((id) => !ids.includes(id));
    return { selection: ids.length ? new StepSelection(ids) : null, removed, valid };
  }, [state.ids, state.visit, state.phase, enabled, board, shown, tree, doneExpanded]);
  current.current = { state, ...derived, tree, board, shown, doneExpanded, active, enabled, onSelect, onRecolor, onDelete };

  const transition = useCallback((event) => {
    const next = selectionState(current.current.state, event);
    if (next === current.current.state) return;
    current.current = { ...current.current, state: next };
    setState(next);
  }, []);

  const handlers = useMemo(() => {
    const end = (via, pop = true) => {
      const context = current.current;
      const present = context.state;
      if (!SELECTING.has(present.phase)) return;
      const sameRoadmap = !context.tree || context.tree.treeId === present.visit.treeId;
      const stillActive = context.active && sameRoadmap && readNavigation().href === present.visit.href;
      transition({ type: 'end', restore: via !== 'left' || stillActive });
      track('roadmap_board_select', { step: 'end', via });
      const entry = readNavigation().state?.boardSelection;
      const ownsEntry = entry?.token === present.visit.token && readNavigation().href === present.visit.href;
      if (!pop || !ownsEntry) {
        transition({ type: 'left' });
        return;
      }
      if (present.phase === 'closingKinds') return;
      requestNavigation({ key: 'selection:end', run: (tx) => tx.traverse(entry.kinds ? -2 : -1) });
    };

    const kinds = (open) => {
      const { state: present } = current.current;
      if (open && present.phase === 'cards') {
        transition({ type: 'openKinds' });
        pushEntry(readNavigation().href, { ...readNavigation().state, boardSelection: { token: present.visit.token, kinds: true } });
        return true;
      }
      if (!open && present.phase === 'kinds') {
        transition({ type: 'closeKinds' });
        requestNavigation({ key: 'selection:back', run: (tx) => tx.traverse(-1) });
        return true;
      }
      return false;
    };

    return {
      end,
      kinds,
      start(id) {
        const context = current.current;
        if (!context.enabled || context.state.phase !== 'idle' || stepOf(readNavigation().hash) !== null || !deletable(context.tree, [id])) return false;
        const candidate = new StepSelection([id]).prune(context.board, context.shown, { doneExpanded: context.doneExpanded });
        if (candidate.count === 0) return false;
        const visit = { token: crypto.randomUUID(), id, column: context.shown, treeId: context.tree.treeId, href: readNavigation().href };
        ownedTokens.current.add(visit.token);
        transition({ type: 'start', visit });
        pushEntry(readNavigation().href, { ...readNavigation().state, boardSelection: { token: visit.token, kinds: false } });
        track('roadmap_board_select', { step: 'start' });
        return true;
      },
      selectable(id) {
        return deletable(current.current.tree, [id]);
      },
      pick(id) {
        const context = current.current;
        if (context.state.phase === 'idle') {
          context.onSelect(id);
          return;
        }
        if (!['cards', 'kinds'].includes(context.state.phase) || !context.selection || !deletable(context.tree, [id])) return;
        const next = context.selection.toggle(id, context.board, context.shown, { doneExpanded: context.doneExpanded });
        transition({ type: 'toggle', id, ids: next.ids });
        if (next.count === 0) {
          end('emptied');
          return;
        }
      },
      recolor(hue) {
        const context = current.current;
        if (!['cards', 'kinds'].includes(context.state.phase) || !context.selection) return { ok: false };
        const result = context.onRecolor?.(context.selection.ids, hue) ?? { ok: false };
        if (!result.ok) return result;
        if (!result.changed) {
          kinds(false);
          return result;
        }
        end('acted');
        navigator.vibrate?.(8);
        return result;
      },
      deleteSelected() {
        const context = current.current;
        if (!['cards', 'kinds'].includes(context.state.phase) || !context.selection) return;
        const accepted = context.onDelete?.(context.selection.ids, 'bulk');
        if (!accepted) return;
        end('acted');
      },
      deleteFromKey(ids, door) {
        const context = current.current;
        if (!deletable(context.tree, ids)) return false;
        return context.onDelete?.(ids, door) ?? false;
      },
      done() { end('done'); },
      back() {
        const { state: present } = current.current;
        const entry = readNavigation().state?.boardSelection;
        if (present.phase === 'idle') {
          if (!ownedTokens.current.has(entry?.token)) return;
          const { boardSelection, ...rest } = readNavigation().state;
          replaceEntry(readNavigation().href, rest);
          return;
        }
        if (present.phase === 'endingKinds' && entry?.token === present.visit.token && readNavigation().href === present.visit.href) {
          transition({ type: 'leaveKinds' });
          requestNavigation({ key: 'selection:back', run: (tx) => tx.traverse(-1) });
          return;
        }
        if (present.phase === 'ending' || present.phase === 'endingKinds') {
          transition({ type: 'left' });
          return;
        }
        if (entry?.token !== present.visit.token) {
          end('back', false);
          return;
        }
        transition({ type: 'returned', kinds: entry.kinds });
      },
      escape(event) {
        const { phase } = current.current.state;
        if (!current.current.enabled || root.current?.closest('[inert]')) return;
        if (!SELECTING.has(phase) || event.key !== 'Escape' || event.defaultPrevented) return;
        if (document.querySelector('[aria-modal="true"]')) return;
        event.preventDefault();
        event.stopPropagation();
        if (phase === 'kinds') kinds(false);
        if (phase === 'cards') end('back');
      },
    };
  }, [transition]);

  useEffect(() => {
    const release = subscribeNavigation(handlers.back);
    window.addEventListener('keydown', handlers.escape, true);
    return () => {
      release();
      window.removeEventListener('keydown', handlers.escape, true);
      handlers.end('left');
      if (current.current.state.phase === 'endingKinds') {
        const releaseOnce = subscribeNavigation(() => { releaseOnce(); handlers.back(); });
      }
    };
  }, [handlers]);

  useEffect(() => {
    if (!SELECTING.has(state.phase)) return;
    if (!derived.valid) {
      handlers.end('left');
      return;
    }
    if (!derived.selection) {
      handlers.end('emptied');
      return;
    }
    if (derived.removed.length) transition({ type: 'pruned', ids: derived.removed });
  }, [state.phase, derived, handlers, transition]);

  useLayoutEffect(() => {
    if (!state.focus || !active || !state.visit) return;
    if (state.focus === 'restore' && state.phase !== 'idle') return;
    const { column } = state.visit;
    const id = state.focus === 'start' ? state.visit.id : state.last;
    const shownIds = board?.shownCards(column, { doneExpanded }).cards.map((card) => card.id) ?? [];
    const stillShown = shown === column && shownIds.includes(id) && !leaving.has(id);
    const starter = stillShown ? root.current?.querySelector(`.st-board-phone-pane.is-shown .st-board-item:not(.is-leaving) .st-board-card[data-step-id="${CSS.escape(id)}"]`) : null;
    const fallback = state.focus === 'restore' ? boardFocusTarget(root.current, { cards: false }) : null;
    const target = starter ?? fallback;
    if (!target) return;
    target.focus({ preventScroll: true });
    if (state.focus === 'restore') target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    transition({ type: 'focused' });
  }, [state.focus, state.phase, state.visit, state.last, active, board, shown, doneExpanded, leaving, root, transition]);

  const starterId = state.visit && SELECTING.has(state.phase) ? state.visit.id : null;
  const restoreId = state.visit && (SELECTING.has(state.phase) || state.focus) ? state.last : null;
  // The phone bar explains a missing delete handler as the selection taking every remaining root.
  const selectionDeletable = derived.selection !== null && deletable(tree, derived.selection.ids);
  return { selection: derived.selection, starterId, restoreId, announcement: state.announcement, ...handlers, deleteSelected: selectionDeletable ? handlers.deleteSelected : null };
}
