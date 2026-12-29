// A column's list of steps, Up next's as cards and Locked's and Done's as rows: only the ones in the Board scroller's view
// render, each measured as it paints, with a spacer standing in for every stretch skipped. A folded Done ends with Show
// all. Steps that arrive while the Board is mounted wake once. A step the room has a landing line for (§6) carries it
// under it, and says when the line is in view.

import React, { useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { regroup, DONE_RECENT_LIMIT } from './Board.js';
import { StepCard } from './StepCard.jsx';
import { SHOW_ALL } from './traversal.js';
import { landingNote, reasonLine, showAllDone } from '../copy.js';
import { prefersReducedMotion } from '../theme.js';
import { Landed } from '../room/useRoomLanding.js';
import { TreeDoor } from '../room/useTreeVisit.js';

export const WAKE_MS = 2400; // the Arrived edge settles over two 1200ms pulses
const REACH = 600; // the least the window reaches past the view on each side, in px
const FIRST_PAINT = { first: 0, last: 25 };
const FIRST_RUN = { gap: 0, width: 360, row: 36 };
const NOTHING_ARRIVED = new Set();
const NOTHING_LEAVING = new Map();

// A card's frame (padding and border above and below its text), the width its sides take (padding, border, the ring's place
// and its gap), a tree pill's height; a row's sides and the room its steps to go take; and each clamped line's height with
// an Inter glyph's average advance at its size and weight.
const CARD = { frame: 24, sides: 60, gap: 2, pill: 26 };
const ROW = { sides: 54, toGo: 54 };
const LINES = {
  title: { height: 20, advance: 6.5 },
  name: { height: 20, advance: 6.3 },
  reason: { height: 18, advance: 6.1 },
  excerpt: { height: 20, advance: 6.0 },
  landed: { height: 20, advance: 6.0 },
};
const LANDED_GAP = 4;

// The height `text` takes in `room` px, clamped to two lines.
function clampedHeight(text, line, room) {
  return Math.min(2, Math.max(1, Math.ceil((text.length * line.advance) / Math.max(1, room)))) * line.height;
}

// An unmeasured step's height in a run `width` wide: each of its texts wraps to one or two lines by its length, and a row
// of one line stands `row` px tall.
export function estimatedHeight(card, { width, row }) {
  if (card.column !== 'upNext') {
    const room = width - ROW.sides - (card.needs ? ROW.toGo : 0);
    return row - LINES.name.height + clampedHeight(card.step.label ?? '', LINES.name, room);
  }
  const texts = [
    [card.step.label ?? '', LINES.title],
    [reasonLine(card) ?? '', LINES.reason],
    [card.step.description?.trim() ?? '', LINES.excerpt],
  ].filter(([text], index) => index === 0 || text !== '');
  const lines = texts.map(([text, line]) => clampedHeight(text, line, width - CARD.sides));
  const rows = card.opening && card.opening.face !== 'unread' ? [...lines, CARD.pill] : lines;
  return CARD.frame + rows.reduce((sum, height) => sum + height, 0) + (rows.length - 1) * CARD.gap;
}

// An unmeasured landing line's height in a run `width` wide: its words wrap at the run's full width.
function estimatedLineHeight(words, width) {
  return Math.max(1, Math.ceil((words.length * LINES.landed.advance) / Math.max(1, width))) * LINES.landed.height;
}

// A column's cards stacked top to bottom with a gap between, in px from the run's top edge.
export class CardStack {
  constructor(heights, gap) {
    this.heights = heights;
    this.offsets = [];
    let top = 0;
    for (const height of heights) {
      this.offsets.push(top);
      top += height + gap;
    }
  }

  get count() { return this.heights.length; }

  // The cards any part of which lies between top and bottom.
  rangeIn(top, bottom) {
    if (this.count === 0) return { first: 0, last: -1 };
    const below = this.offsets.findIndex((offset, index) => offset + this.heights[index] > top);
    const first = below === -1 ? this.count - 1 : below;
    let last = first;
    while (last < this.count - 1 && this.offsets[last + 1] < bottom) last += 1;
    return { first, last };
  }

  // What the column renders, in order: the range, each pinned index, and one spacer per skipped stretch.
  window({ first, last }, pinned = []) {
    const shown = new Set(pinned.filter((index) => index >= 0 && index < this.count));
    for (let index = Math.max(0, first); index <= Math.min(this.count - 1, last); index += 1) shown.add(index);
    const items = [];
    let next = 0;
    for (const index of [...shown].sort((a, b) => a - b)) {
      if (index > next) items.push({ spacer: this.span(next, index - 1), from: next });
      items.push(index);
      next = index + 1;
    }
    if (next < this.count) items.push({ spacer: this.span(next, this.count - 1), from: next });
    return items;
  }

  span(from, to) {
    return this.offsets[to] + this.heights[to] - this.offsets[from];
  }
}

// One timeline owns the displayed cards, arrival counts, travel and wake across all columns.
export function useRegroup(board, { quiet = 0, phone = false, root } = {}) {
  const [state, setState] = useState({
    target: board, timeline: board, board, counts: board, quiet,
    arrived: NOTHING_ARRIVED, leaving: NOTHING_LEAVING, dimmed: NOTHING_ARRIVED,
    moved: [], phase: 'settled',
  });
  const positions = useRef(new Map());
  const animations = useRef([]);
  const reduced = prefersReducedMotion();

  if (board !== state.target) {
    const change = board && state.board
      ? regroup(state.board, board)
      : { arrived: NOTHING_ARRIVED, leaving: NOTHING_LEAVING, moved: [] };
    const reset = change.arrived.size === 0 && change.moved.some((move) => move.from === 'done');
    const continuingQuiet = state.phase === 'quiet' && quiet === state.quiet && board?.treeId === state.target?.treeId
      && change.arrived.size === 0 && change.leaving.size === 0;
    const downward = quiet !== state.quiet || reset || continuingQuiet;
    const moving = !downward && (change.arrived.size > 0 || change.leaving.size > 0);
    const dimmed = downward
      ? new Set([...change.arrived, ...change.moved.map(({ id }) => id)])
      : NOTHING_ARRIVED;
    let phase = 'settled';
    if (downward) phase = 'quiet';
    if (moving) phase = 'leaving';
    setState({
      target: board,
      timeline: continuingQuiet ? state.timeline : board,
      board: moving ? state.board : board,
      counts: moving ? state.counts : board,
      arrived: downward ? NOTHING_ARRIVED : change.arrived,
      leaving: downward ? NOTHING_LEAVING : change.leaving,
      moved: continuingQuiet ? state.moved : change.moved,
      dimmed: continuingQuiet ? state.dimmed : dimmed,
      phase,
      quiet,
    });
  } else if (quiet !== state.quiet) {
    setState({ ...state, quiet });
  }

  // A card stays rendered out of view only while it travels: one that moved between columns from where it was rendered as
  // the regroup began. A completion that unlocks a thousand steps renders none of them beyond the view.
  const pinned = useMemo(() => (state.phase === 'travelling'
    ? new Set(state.moved.map(({ id }) => id).filter((id) => positions.current.has(id)))
    : NOTHING_ARRIVED), [state.moved, state.phase]);

  useEffect(() => {
    if (state.phase === 'settled') return undefined;
    const timers = [];
    let fastForward = null;
    const finish = () => {
      for (const animation of animations.current) {
        if (animation.playState !== 'idle') animation.finish();
      }
      setState((current) => ({
        ...current, board: current.target, counts: current.target,
        leaving: NOTHING_LEAVING, phase: 'settled',
      }));
    };

    if (state.phase === 'quiet') {
      timers.push(setTimeout(finish, 280));
    } else if (reduced) {
      timers.push(setTimeout(finish, 150));
    } else if (phone) {
      if (state.arrived.size === 0) {
        timers.push(setTimeout(finish, 280));
      } else {
        timers.push(setTimeout(() => setState((current) => ({
          ...current, board: current.target, counts: current.target,
          leaving: NOTHING_LEAVING, phase: 'waking',
        })), 280));
        timers.push(setTimeout(finish, 760));
      }
    } else {
      const travels = state.moved.some((move) => state.arrived.has(move.id));
      if (travels) {
        timers.push(setTimeout(() => setState((current) => ({
          ...current, board: current.target, leaving: NOTHING_LEAVING, phase: 'travelling',
        })), 430));
        timers.push(setTimeout(finish, 750));
      } else {
        timers.push(setTimeout(finish, 430));
      }
    }

    const forward = () => {
      if (fastForward !== null) return;
      for (const timer of timers) clearTimeout(timer);
      fastForward = setTimeout(finish, 150);
    };
    for (const name of ['pointerdown', 'wheel', 'keydown']) window.addEventListener(name, forward, { passive: true });
    return () => {
      for (const timer of timers) clearTimeout(timer);
      clearTimeout(fastForward);
      for (const name of ['pointerdown', 'wheel', 'keydown']) window.removeEventListener(name, forward);
    };
  }, [state.timeline]);

  useLayoutEffect(() => {
    if (state.phase === 'leaving') {
      const cards = [...root.current?.querySelectorAll('.st-board-item') ?? []];
      positions.current = new Map(cards.map((element) => [element.dataset.stepId, element.getBoundingClientRect()]));
      const leaving = cards.filter((element) => state.leaving.has(element.dataset.stepId) && !state.arrived.has(element.dataset.stepId));
      animations.current = leaving.map((element) => {
        const box = positions.current.get(element.dataset.stepId);
        const frames = reduced ? [{ opacity: 1 }, { opacity: 0 }] : [
          { opacity: 1, height: `${box.height}px` },
          { opacity: 0, height: '0px', marginBottom: `-${getComputedStyle(element.closest('.st-board-cards')).rowGap}` },
        ];
        return element.animate(frames, {
          delay: phone || reduced ? 0 : 150,
          duration: reduced ? 150 : 280,
          fill: 'forwards',
          easing: getComputedStyle(element).getPropertyValue('--ease-standard').trim(),
        });
      });
    } else if (state.phase === 'travelling') {
      animations.current = state.moved.filter((move) => state.arrived.has(move.id)).flatMap(({ id }) => {
        const before = positions.current.get(id);
        const element = root.current?.querySelector(`.st-board-item[data-step-id="${CSS.escape(id)}"]`);
        if (!before || !element) return [];
        const after = element.getBoundingClientRect();
        const traveller = element.cloneNode(true);
        for (const named of [traveller, ...traveller.querySelectorAll('[data-step-id]')]) named.removeAttribute('data-step-id');
        traveller.inert = true;
        Object.assign(traveller.style, {
          position: 'fixed', zIndex: '5', pointerEvents: 'none', margin: '0',
          left: `${after.left}px`, top: `${after.top}px`, width: `${after.width}px`, height: `${after.height}px`,
        });
        root.current.appendChild(traveller);
        element.style.opacity = '0';
        const animation = traveller.animate([
          { transform: `translate(${before.left - after.left}px, ${before.top - after.top}px)`, opacity: 1 },
          { transform: 'translate(0, 0)', opacity: 1 },
        ], { duration: 320, easing: getComputedStyle(element).getPropertyValue('--ease-soft').trim() });
        const remove = () => {
          traveller.remove();
          element.style.removeProperty('opacity');
        };
        animation.onfinish = remove;
        animation.oncancel = remove;
        return [animation];
      });
    }
    return () => {
      for (const animation of animations.current) animation.cancel();
      animations.current = [];
    };
  }, [state.target, state.phase]);

  useEffect(() => {
    if (state.phase !== 'settled' || state.arrived.size === 0) return undefined;
    const timer = setTimeout(() => setState((current) => ({ ...current, arrived: NOTHING_ARRIVED })), WAKE_MS);
    return () => clearTimeout(timer);
  }, [state.phase, state.target]);
  const settle = (id) => setState((current) => {
    if (!current.arrived.has(id)) return current;
    return { ...current, arrived: new Set([...current.arrived].filter((candidate) => candidate !== id)) };
  });
  const arrived = state.phase === 'settled' || state.phase === 'waking' ? state.arrived : NOTHING_ARRIVED;
  return { ...state, arrived, pinned, settle };
}

// The run scrolls in the Board's scroller around it (`data-board-scroller`), which from 744px every column's run shares. The
// roving stop, a card focus is moving to and the selected step always render, so focus and a reveal from the Graph reach
// them wherever the Board has scrolled.
export function ColumnCards({ shown, stopId, pendingId, arrived = NOTHING_ARRIVED, selectedId, onSelect, onExpandDone, swipe = false, onComplete, selection = null, selectable, onHold, leaving = NOTHING_LEAVING, pinned = NOTHING_ARRIVED, dimmed = NOTHING_ARRIVED, marks = null }) {
  const [swiped, setSwiped] = useState(null);
  const openTree = useContext(TreeDoor);
  const landed = useContext(Landed);
  const listRef = useRef(null);
  const scrollerRef = useRef(null);
  const heights = useRef(new Map());
  const latest = useRef(null);
  const anchor = useRef(null);
  const laidOut = useRef(null); // the cards the window was last laid out with
  const shift = useRef(0);
  const depthSeen = useRef(0);
  const observer = useRef(null);
  const observed = useRef(new Set());
  const refocus = useRef(false);
  const [measured, setMeasured] = useState(0);
  const [run, setRun] = useState(FIRST_RUN);
  const [view, setView] = useState(null); // the view the window was last laid out for, none until the run is first seen
  const { cards, folded, total } = shown;

  // The landing line under a step's card, every one of its lines as one note; null where it has none.
  const lineOf = (id) => (landed.lines.has(id) ? landingNote(landed.lines.get(id)) : null);
  // A card and its landing line take one slot of the run, measured as one.
  const stack = useMemo(
    () => new CardStack(cards.map((card) => {
      const measuredHeight = heights.current.get(card.id);
      if (measuredHeight !== undefined) return measuredHeight;
      const line = lineOf(card.id);
      return estimatedHeight(card, run) + (line === null ? 0 : LANDED_GAP + estimatedLineHeight(line, run.width));
    }), run.gap),
    [cards, measured, run, landed.lines],
  );
  // The window is the cards within reach of the view it was last laid out for, in the run as it now stands, so a settle never
  // needs an effect to move it. It reaches a view's height past each side, never less than REACH: the browser scrolls on a
  // thread of its own while the page is busy, and a fast notch of the wheel moves the view that far before the page lays the
  // window out again.
  const range = useMemo(() => {
    if (view === null) return FIRST_PAINT;
    const reach = Math.max(REACH, view.bottom - view.top);
    return stack.rangeIn(view.top - reach, view.bottom + reach);
  }, [stack, view]);
  // While the column holds the cards it was laid out with, the card held still renders, and the view's worth of cards after
  // it: a change of the run's width re-estimates every card above the view, which can carry the window far past what is in
  // view, and the run is held still around that card with the view still filled until the window is laid out again. Once the
  // cards themselves change (a filter, a sort, a regroup), the held card can stand anywhere in the new run, and holding it
  // would stand the run off by that whole distance: the window follows the view as it stands.
  const items = useMemo(() => {
    const pins = new Set([stopId, pendingId, selectedId, ...pinned].filter((id) => typeof id === 'string'));
    const held = cards === laidOut.current && anchor.current?.id ? cards.findIndex((card) => card.id === anchor.current.id) : -1;
    const below = held === -1 ? null : stack.rangeIn(stack.offsets[held], stack.offsets[held] + (scrollerRef.current?.clientHeight ?? 0));
    const inView = below === null ? [] : Array.from({ length: below.last - below.first + 1 }, (_, step) => below.first + step);
    return stack.window(range, [...cards.flatMap((card, index) => (pins.has(card.id) ? [index] : [])), ...inView]);
  }, [stack, range, stopId, pendingId, selectedId, pinned]);
  latest.current = stack;

  // Where the scroller's view begins, in px from the run's top edge.
  const viewTop = () => scrollerRef.current.getBoundingClientRect().top - listRef.current.getBoundingClientRect().top;

  // The window follows the view, laying out again only when the view would bring other cards into it; a view that moved since
  // the anchor was marked (a programmatic scroll whose event is still to come) marks it first, so the cards the window brings
  // in settle around the card that is in view now.
  const follow = () => {
    if (anchor.current === null || Math.abs(scrollerRef.current.scrollTop - anchor.current.scrollTop) >= 1) markAnchor();
    const top = viewTop();
    const next = { top, bottom: top + scrollerRef.current.clientHeight };
    setView((current) => {
      if (current === null) return next;
      const shown = latest.current.rangeIn(current.top, current.bottom);
      const coming = latest.current.rangeIn(next.top, next.bottom);
      return shown.first === coming.first && shown.last === coming.last ? current : next;
    });
  };

  // The run stands `px` off its place: the room a settle above the view takes or gives back, so the cards in view hold
  // still without moving the scroll every column shares.
  const standOff = (px) => {
    shift.current = px;
    listRef.current.style.marginTop = px === 0 ? '' : `${px}px`;
  };

  // How far below the run's own place the view begins; above zero once the run's top has scrolled out of view.
  const depth = () => viewTop() + shift.current;

  // Where each of the run's cards stands in the view, counted down from the run's own top through what comes before it (a
  // spacer at the height React gave it) rather than read off the layout, which WebKit can still hold at a spacer's old height.
  const placesInView = () => {
    const list = listRef.current;
    const view = scrollerRef.current.getBoundingClientRect();
    const gap = parseFloat(getComputedStyle(list).rowGap) || 0;
    let top = list.getBoundingClientRect().top - view.top;
    const start = top;
    const places = [];
    for (const element of list.children) {
      const height = element.classList.contains('st-board-cards-spacer') ? parseFloat(element.style.height) || 0 : element.getBoundingClientRect().height;
      if (element.dataset.stepId) places.push({ id: element.dataset.stepId, top, bottom: top + height });
      top += height + gap;
    }
    return { places, height: view.height, run: Math.max(0, top - gap - start) };
  };

  // The first card in view and where it stands, as of the Board's last scroll; none when no card stands in the view, since a
  // card above or below it holds nothing a person sees still. The view begins below the sticky heading, where the scroller's
  // scroll padding ends: a card hidden under the heading holds nothing a person sees either.
  const markAnchor = () => {
    const { places, height } = placesInView();
    const clear = parseFloat(getComputedStyle(scrollerRef.current).scrollPaddingTop) || 0;
    const first = places.find((place) => place.bottom > clear && place.top < height);
    anchor.current = { id: first?.id ?? null, offset: first?.top ?? 0, scrollTop: scrollerRef.current.scrollTop };
  };

  // Cards above the anchor that settled to their measured height, or took a spacer's place, stand the run off by as much as
  // the anchor moved beyond the scroll since it was marked, which WebKit may not have announced yet, so the view holds still:
  // scroll anchoring done here, since the Board turns the browser's off and WebKit has none. Then the run holds the height it
  // has now as its least: mid-commit, with a spacer replaced and browsers laying out (as they do when the focused card is
  // removed), a run standing short would pull back the scroll the columns share. It lets go of that height once React is done.
  const keepAnchor = () => {
    const held = anchor.current;
    const now = held?.id && depth() > 0 ? placesInView().places.find((place) => place.id === held.id) : null;
    if (now) {
      const drift = now.top - held.offset + scrollerRef.current.scrollTop - held.scrollTop;
      if (Math.abs(drift) >= 0.5) standOff(shift.current - drift);
    }
    markAnchor();
    listRef.current.style.minHeight = `${placesInView().run}px`;
  };

  // As the view rises toward the run's top, the run eases back into its place in step with the scroll, and stands there by
  // the time its top comes into view.
  const easeBack = () => {
    const was = depthSeen.current;
    const now = depth();
    depthSeen.current = now;
    if (shift.current === 0 || now >= was) return;
    const eased = now <= 0 ? 0 : shift.current * (now / was);
    standOff(Math.abs(eased) < 1 ? 0 : eased);
  };

  // The scroller's size sets the view and the run's width, gap and row, which shape every estimate; a card's settled size replaces
  // its estimate. The run itself goes unobserved: it sets its own least height as cards settle.
  useLayoutEffect(() => {
    const list = listRef.current;
    const scroller = list.closest('[data-board-scroller]');
    scrollerRef.current = scroller;
    depthSeen.current = depth();
    observer.current = new ResizeObserver((entries) => {
      let changed = false;
      for (const { target, borderBoxSize } of entries) {
        if (target === scroller) {
          const style = getComputedStyle(list);
          const gap = parseFloat(style.rowGap) || 0;
          const row = parseFloat(style.getPropertyValue('--st-board-row')) || FIRST_RUN.row;
          setRun((current) => (current.gap === gap && current.width === list.clientWidth && current.row === row ? current : { gap, width: list.clientWidth, row }));
          continue;
        }
        const id = target.dataset.stepId;
        const height = borderBoxSize?.[0]?.blockSize ?? target.offsetHeight;
        if (height === 0 || heights.current.get(id) === height) continue;
        heights.current.set(id, height);
        changed = true;
      }
      if (changed) {
        keepAnchor();
        setMeasured((count) => count + 1);
      }
      follow();
    });
    observer.current.observe(scroller);
    // A scroll is laid out before the frame that shows it paints: laid out a task later, as React would, a busy machine can
    // draw a second notch of the wheel over a window still laid out for the first, past its reach in every column.
    const scrolled = () => flushSync(() => {
      setSwiped(null);
      easeBack();
      markAnchor();
      follow();
    });
    scroller.addEventListener('scroll', scrolled, { passive: true });
    return () => {
      observer.current.disconnect();
      observed.current = new Set();
      scroller.removeEventListener('scroll', scrolled);
    };
  }, []);

  // Before the window paints: hold the view still, then watch only the cards it newly rendered and let go of the dropped.
  useLayoutEffect(() => {
    keepAnchor();
    laidOut.current = cards;
    const rendered = new Set(listRef.current.querySelectorAll(':scope > .st-board-item'));
    for (const element of observed.current) if (!rendered.has(element)) observer.current.unobserve(element);
    for (const element of rendered) if (!observed.current.has(element)) observer.current.observe(element);
    observed.current = rendered;
  }, [items]);

  useEffect(() => setSwiped(null), [swipe]);

  // A landing line counts as shown once half of it is in view on a Board that stands uncovered.
  useEffect(() => {
    const shown = landed.shown;
    if (!shown) return undefined;
    const seen = new IntersectionObserver((entries) => {
      for (const entry of entries) if (entry.intersectionRatio >= 0.5) shown(entry.target.dataset.landedFor);
    }, { threshold: 0.5 });
    for (const element of listRef.current.querySelectorAll('.st-board-landed')) seen.observe(element);
    return () => seen.disconnect();
  }, [items, landed]);

  // A focused Show all unfolds into the card that took its place.
  useEffect(() => {
    if (folded || !refocus.current) return;
    refocus.current = false;
    listRef.current.querySelector(`.st-board-card[data-step-id="${CSS.escape(cards[DONE_RECENT_LIMIT].id)}"]`)?.focus();
  }, [folded]);

  const expand = (event) => {
    refocus.current = event.currentTarget === document.activeElement;
    onExpandDone();
  };

  return (
    <>
      <ol className="st-board-cards" ref={listRef}>
        {items.map((item) => {
          if (typeof item !== 'number') return <li key={`spacer-${item.from}`} className="st-board-cards-spacer" style={{ height: item.spacer }} aria-hidden />;
          const card = cards[item];
          const line = lineOf(card.id);
          return (
            <li key={card.id} className={leaving.has(card.id) ? 'st-board-item is-leaving' : 'st-board-item'} data-step-id={card.id} aria-setsize={cards.length} aria-posinset={item + 1}>
              <StepCard
                card={card}
                selected={card.id === selectedId}
                selecting={selection !== null}
                checked={selection?.ids.includes(card.id) ?? false}
                onHold={!selectable || selectable(card.id) ? onHold : undefined}
                arrived={arrived.has(card.id)}
                tabIndex={card.id === stopId ? 0 : -1}
                onSelect={onSelect}
                swipe={swipe}
                open={swiped === card.id}
                onSwipe={setSwiped}
                onComplete={onComplete}
                onOpenTree={openTree}
                completing={leaving.get(card.id) === 'done'}
                dimmed={dimmed.has(card.id)}
                mark={marks ? marks.get(card.id) ?? 'kept' : null}
              />
              {line !== null && <p className="st-board-landed" data-landed-for={card.id}>{line}</p>}
            </li>
          );
        })}
      </ol>
      {folded && (
        <button type="button" tabIndex={stopId === SHOW_ALL ? 0 : -1} className="st-board-show-all" onClick={expand}>
          {showAllDone({ total })}
        </button>
      )}
    </>
  );
}
