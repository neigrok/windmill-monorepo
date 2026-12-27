// The Board is one tab stop with roving focus; Enter is the focused stop's own button, so on a card it opens the step.
// A stop is { column, id }: a step id, SHOW_ALL for the row ending a folded Done, or RAIL for a tablet rail's Show.

import { useEffect, useRef, useState } from 'react';
import { boardKey } from '../shortcuts/shortcutMap.js';

export const SHOW_ALL = Symbol('Show all');
export const RAIL = Symbol('rail Show');

const COLUMN_STEPS = { ArrowLeft: -1, ArrowRight: 1 };
const COLUMN_ORDER = ['upNext', 'locked', 'done'];
// A step's own button and the ring beside it, which share its stop: Tab goes from one to the other, and every key acts alike.
const STEP_CONTROLS = '.st-board-card, .st-board-ring';

// An element focus can land on: enabled, shown, uncovered and not on its way out.
function standing(element, excludeId = null) {
  return !element.disabled && !element.closest('[inert], .is-leaving, .st-board-phone-pane:not(.is-shown)')
    && element.getClientRects().length > 0
    && getComputedStyle(element).visibility === 'visible'
    && (excludeId === null || element.closest('[data-step-id]')?.dataset.stepId !== excludeId);
}

// The view of the Board's scroller around an element, less the sticky heading and the margin its scroll padding keeps clear.
function viewOf(element) {
  const scroller = element.closest('[data-board-scroller]');
  if (!scroller) return null;
  const box = scroller.getBoundingClientRect();
  const style = getComputedStyle(scroller);
  return { top: box.top + (parseFloat(style.scrollPaddingTop) || 0), bottom: box.bottom - (parseFloat(style.scrollPaddingBottom) || 0) };
}

const middleOf = (element) => {
  const box = element.getBoundingClientRect();
  return (box.top + box.bottom) / 2;
};

function inView(element) {
  const view = viewOf(element);
  return view !== null && middleOf(element) >= view.top && middleOf(element) <= view.bottom;
}

// The Board's scroller that is shown, for focus to rest on when no stop is in view: keys then have no card to act on.
function shownScroller(root) {
  return [root, ...root.querySelectorAll('[data-board-scroller]')]
    .find((element) => element.matches('[data-board-scroller]') && standing(element)) ?? null;
}

// The stop a hand-off the person did not steer lands on, so the Board never moves for it: one already in the scroller's
// view, nearest the height `y` (the view's top when unknown), in `column` while it stands full, else in Up next, else in
// any column. Null when no stop is in view.
export function stopInView(root, { column = null, y = null, excludeId = null } = {}) {
  if (!root) return null;
  for (const name of new Set([column, ...COLUMN_ORDER].filter(Boolean))) {
    const shown = [...root.querySelectorAll(`:is(.st-board-columns-column, .st-board-phone-pane)[data-column="${name}"] :is(.st-board-card, .st-board-show-all)`)]
      .filter((element) => standing(element, excludeId) && inView(element))
      .map((element) => ({ element, middle: middleOf(element), view: viewOf(element) }));
    if (shown.length === 0) continue;
    const at = y ?? shown[0].view.top;
    return shown.reduce((best, candidate) => (Math.abs(candidate.middle - at) < Math.abs(best.middle - at) ? candidate : best)).element;
  }
  return null;
}

// Where focus goes back to on the Board, never a card out of view: the card asked for while it is in view, the roving stop
// while it is, else the stop in view nearest `near` ({ column, y }: where the card asked for or let go of stood), else the
// phone's column tab, the columns' scroller, then the Board's other controls.
export function boardFocusTarget(root, { preferredId = null, excludeId = null, cards = true, near = null } = {}) {
  if (!root) return null;
  const first = (selector) => [...root.querySelectorAll(selector)].find((element) => standing(element, excludeId)) ?? null;
  const preferred = preferredId === null ? null : first(`.st-board-card[data-step-id="${CSS.escape(preferredId)}"]`);
  if (preferred && (!cards || inView(preferred))) return preferred;
  if (cards) {
    const stop = first('[data-column] [tabindex="0"], [data-column][tabindex="0"]');
    if (stop && inView(stop)) return stop;
    const leaving = excludeId === null ? null : root.querySelector(`.st-board-card[data-step-id="${CSS.escape(excludeId)}"]`);
    const place = near ?? (leaving?.getClientRects().length ? { column: leaving.closest('[data-column]')?.dataset.column, y: middleOf(leaving) } : {});
    const nearby = stopInView(root, { ...place, excludeId });
    if (nearby) return nearby;
  }
  const segment = first('.st-board-phone-segment[aria-selected="true"]');
  if (segment) return segment;
  if (cards && shownScroller(root)) return shownScroller(root);
  for (const selector of ['.st-board-find-input', '.st-board-state button', '[aria-busy="true"][tabindex]']) {
    const target = first(selector);
    if (target) return target;
  }
  if (root.closest('[inert]') || root.getClientRects().length === 0 || getComputedStyle(root).visibility !== 'visible') return null;
  if (root.getAttribute('tabindex') !== '-1') root.tabIndex = -1;
  return root;
}

export function columnStops({ cards, folded }) {
  return [...cards.map((card) => card.id), ...(folded ? [SHOW_ALL] : [])];
}

// Tab enters on the last focused stop while it stands, else a column's own remembered stop, else the first Up next card.
// `layout` lists the columns in reading order as { name, stops }; `memory` is { last, byColumn } from the focus.
export function entryStop(layout, memory, recoveryLayout = layout) {
  // Regroup retains old cards; a removed stop yields to the current entry wherever its card is still displayed.
  if (recoveryLayout !== layout) {
    const stop = entryStop(layout, memory);
    const currentIds = new Set(recoveryLayout.flatMap((column) => column.stops));
    if (stop === null || currentIds.has(stop.id)) return stop;
    const recovery = entryStop(recoveryLayout, memory);
    const displayed = layout.find((column) => column.stops.includes(recovery?.id));
    if (displayed) return { column: displayed.name, id: recovery.id };
    return entryStop(layout.map((column) => ({
      ...column, stops: column.stops.filter((id) => currentIds.has(id)),
    })), memory);
  }
  const upNextFirst = [...layout].sort((a, b) => (b.name === 'upNext') - (a.name === 'upNext'));
  const remembering = [layout.find((column) => column.name === memory.last), ...upNextFirst]
    .find((column) => column?.stops.includes(memory.byColumn[column.name]));
  if (remembering) return { column: remembering.name, id: memory.byColumn[remembering.name] };
  const first = upNextFirst.find((column) => column.stops.length > 0);
  return first ? { column: first.name, id: first.stops[0] } : null;
}

// Up and Down step within a column, Home and End jump to its ends, Left and Right cross to the neighbouring column,
// skipping an empty one, and land on the stop `nearest` picks there. Null when the key moves nowhere.
export function moveStop(layout, from, key, nearest = (column) => column.stops[0]) {
  const columnIndex = layout.findIndex((column) => column.name === from.column);
  if (columnIndex === -1) return null;
  const { stops } = layout[columnIndex];
  const index = stops.indexOf(from.id);
  const within = (to) => (to === index || to < 0 || to >= stops.length ? null : { column: from.column, id: stops[to] });
  if (key === 'ArrowUp') return within(index - 1);
  if (key === 'ArrowDown') return within(index + 1);
  if (key === 'Home') return within(0);
  if (key === 'End') return within(stops.length - 1);
  if (!(key in COLUMN_STEPS)) return null;
  const ahead = COLUMN_STEPS[key] > 0 ? layout.slice(columnIndex + 1) : layout.slice(0, columnIndex).reverse();
  const neighbour = ahead.find((column) => column.stops.length > 0);
  return neighbour ? { column: neighbour.name, id: neighbour.stops.length === 1 ? neighbour.stops[0] : nearest(neighbour) } : null;
}

// The candidate whose middle sits closest to `y`; the earlier one on a tie.
export function nearestStop(y, candidates) {
  let best = null;
  for (const candidate of candidates) {
    const distance = Math.abs((candidate.top + candidate.bottom) / 2 - y);
    if (best === null || distance < best.distance) best = { id: candidate.id, distance };
  }
  return best?.id ?? null;
}

// A stop focus is moving to waits until its card renders, and lets go once its step is gone.
export function pendingStop(layout, pending, existingIds) {
  if (pending === null) return null;
  const exists = existingIds ? existingIds.has(pending.id) : layout.some((column) => column.stops.includes(pending.id));
  return exists ? pending : null;
}

function stopOfElement(element) {
  const column = element.closest('[data-column]')?.dataset.column;
  if (!column) return null;
  if (element.matches('.st-board-show-all')) return { column, id: SHOW_ALL };
  if (element.matches('.st-board-columns-show')) return { column, id: RAIL };
  if (element.matches(STEP_CONTROLS)) return { column, id: element.closest('[data-step-id]').dataset.stepId };
  return null;
}

function elementOfStop(container, { column, id }) {
  const home = container.querySelector(`[data-column="${column}"]`);
  if (id === SHOW_ALL) return home?.querySelector('.st-board-show-all') ?? null;
  if (id === RAIL) return home?.querySelector('.st-board-columns-show') ?? null;
  return home?.querySelector(`.st-board-card[data-step-id="${CSS.escape(id)}"]`) ?? null;
}

function focusInView(element) {
  element.focus({ preventScroll: true });
  element.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}

// Holds the roving stop for a container of columns. A card not yet rendered is pinned as pending until it can take focus.
// A focused stop that unmounts (C, Delete, a sync, a column folding to a rail) hands focus to the stop in view nearest
// where it stood (`stopInView`), else to `fallback`, else to the shown scroller, never to a stop out of view, and never
// moves the Board to do so.
export function useRovingFocus(layout, { onComplete, onDelete, existingIds, recoveryLayout = layout, fallback = () => null } = {}) {
  const ref = useRef(null);
  const focused = useRef(null);
  const place = useRef(null);
  const [memory, setMemory] = useState({ last: null, byColumn: {} });
  const [pending, setPending] = useState(null);
  const stop = entryStop(layout, memory, recoveryLayout);
  const following = pendingStop(layout, pending, existingIds);
  if (following !== pending) setPending(following);

  useEffect(() => {
    if (pending === null) return;
    const element = elementOfStop(ref.current, pending);
    if (!element) return;
    setPending(null);
    focusInView(element);
  }, [pending, layout]);

  useEffect(() => {
    const lost = focused.current;
    if (pending !== null || lost === null || lost.isConnected) return;
    focused.current = null;
    if (document.activeElement !== null && document.activeElement !== document.body) return;
    const left = place.current;
    const y = left?.scroller.isConnected ? left.scroller.getBoundingClientRect().top - left.scroller.scrollTop + left.depth : null;
    const element = stopInView(ref.current, { column: left?.column, y }) ?? fallback() ?? shownScroller(ref.current);
    element?.focus({ preventScroll: true });
  });

  // Where the focused stop stands, as its middle's depth into its scroller's content, which no scrolling changes.
  const onFocus = (event) => {
    const at = stopOfElement(event.target);
    if (at === null) return;
    focused.current = event.target;
    const scroller = event.target.closest('[data-board-scroller]');
    place.current = scroller
      ? { column: at.column, scroller, depth: middleOf(event.target) - scroller.getBoundingClientRect().top + scroller.scrollTop }
      : null;
    if (memory.last === at.column && memory.byColumn[at.column] === at.id) return;
    setMemory({ last: at.column, byColumn: { ...memory.byColumn, [at.column]: at.id } });
  };

  // Focus leaving on purpose lets go of the element; one that left because its element unmounted is caught above.
  const onBlur = (event) => {
    const element = event.target;
    queueMicrotask(() => {
      if (element.isConnected && focused.current === element) focused.current = null;
    });
  };

  const onKeyDown = (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const from = stopOfElement(event.target);
    if (from === null || event.defaultPrevented) return;
    const action = boardKey(event, {
      typing: Boolean(event.target.closest('input, textarea, select, [contenteditable="true"]')),
      covered: Boolean(event.target.closest('[inert]') || document.querySelector('[aria-modal="true"]')),
    });
    if (action === 'delete') {
      if (!onDelete || !event.target.matches(STEP_CONTROLS)) return;
      event.preventDefault();
      onDelete([from.id], 'key');
      return;
    }
    if (action === 'complete') {
      if (from.column !== 'upNext' || !onComplete || !event.target.matches(STEP_CONTROLS)) return;
      event.preventDefault();
      onComplete(from.id, 'key');
      return;
    }
    const box = event.target.getBoundingClientRect();
    const y = (box.top + box.bottom) / 2;
    const nearest = (column) => nearestStop(y, [...ref.current.querySelectorAll(`[data-column="${column.name}"] :is(.st-board-card, .st-board-show-all)`)]
      .map((element) => ({ id: stopOfElement(element).id, ...element.getBoundingClientRect().toJSON() }))) ?? column.stops[0];
    const to = moveStop(layout, from, event.key, nearest);
    if (to === null) return;
    event.preventDefault();
    const element = elementOfStop(ref.current, to);
    if (element) focusInView(element);
    else setPending(to);
  };

  const stopIn = (column) => (stop?.column === column ? stop.id : undefined);
  const pendingIn = (column) => (pending?.column === column ? pending.id : undefined);

  return { ref, stopIn, pendingIn, onFocus, onBlur, onKeyDown };
}
