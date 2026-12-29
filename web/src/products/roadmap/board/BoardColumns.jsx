// From 744px: Locked · Up next · Done side by side in one scroller, each heading sticking to the scroller's top as the
// columns scroll together. At 1024px and up all three stand; below it one side column folds to a rail that stays in view,
// and Show swaps which one, Up next never folds. The step a pointer or the keyboard stands on lights the steps around it.

import React, { useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import './columns.css';
import { track } from '../../../telemetry/beacon.js';
import { ColumnCards } from './ColumnCards.jsx';
import { UpNextRest } from './BoardStates.jsx';
import { ColumnEmpty } from './BoardControls.jsx';
import { BoardQuery } from './Board.js';
import { COLUMN_GLYPHS } from './StepCard.jsx';
import { Lighting, Lights } from './lighting.js';
import { RAIL, columnStops, useRovingFocus } from './traversal.js';
import { COLUMN_TITLES, LABELS, columnHeadingLabel, formatCount, showColumn } from '../copy.js';

export const DEFAULT_RAIL = 'done';
const RAIL_DECK_DEPTH = 3;

const stepUnder = (element) => element.closest('.st-board-item')?.dataset.stepId ?? null;

export function columnStage({ band, railed = DEFAULT_RAIL }) {
  if (band !== 'tablet') return { locked: 'full', upNext: 'full', done: 'full' };
  return { locked: railed === 'locked' ? 'rail' : 'full', upNext: 'full', done: railed === 'done' ? 'rail' : 'full' };
}

export function swapRail(railed) {
  return railed === 'done' ? 'locked' : 'done';
}

// Revealing a step that sits in the rail stands its column and folds the other side column instead.
export function railToReveal(railed, column) {
  return column === railed ? swapRail(railed) : railed;
}

// A rail offers Show only while its column holds something to show.
function railStops(column) {
  return column.count > 0 ? [RAIL] : [];
}

// The columns are one tab stop: the arrow keys rove across every card, the Show all row and a rail's Show. A column the
// query emptied names its way out; when every column is empty, only Up next does. Their scroller is never a tab stop of its
// own (Chromium otherwise makes a scroller with nothing tabbable inside it keyboard-focusable).
export function BoardColumns({
  board, focusBoard = board, band, railed, onShowRail, selectedId, onSelect, doneExpanded, onExpandDone, query = new BoardQuery(), onQuery, onComplete, onDelete, arrived = new Set(), leaving = new Map(), dimmed = new Set(), pinned = new Set(), settle, counts = board, marks = null,
}) {
  const showPressedAt = useRef(null);
  const [scrolled, setScrolled] = useState(false);
  const stage = columnStage({ band, railed });
  const upNextRest = useContext(UpNextRest);
  const shown = useMemo(
    () => Object.fromEntries(board.columns.map((column) => [column.name, board.shownCards(column.name, { doneExpanded })])),
    [board, doneExpanded],
  );
  const layout = useMemo(() => board.columns.map((column) => ({
    name: column.name,
    stops: stage[column.name] === 'rail' ? railStops(counts[column.name]) : columnStops(shown[column.name]),
  })), [shown, counts, band, railed]);
  const recoveryLayout = useMemo(() => {
    if (focusBoard === board) return layout;
    return focusBoard.columns.map((column) => ({
      name: column.name,
      stops: stage[column.name] === 'rail' ? railStops(focusBoard[column.name]) : columnStops(focusBoard.shownCards(column.name, { doneExpanded })),
    }));
  }, [focusBoard, board, layout, doneExpanded, band, railed]);
  const roving = useRovingFocus(layout, { recoveryLayout, existingIds: focusBoard.states, onDelete, onComplete });
  const [lighting] = useState(() => new Lighting(board));
  const everyEmpty = board.columns.every((column) => column.count === 0);

  useEffect(() => lighting.follow(board), [lighting, board]);

  // The rail that was pressed has stood up and a new rail took its place. The Board stays where Show was pressed, which
  // WebKit forgets when the swap shrinks the Board, and focus moves to the new rail's Show, which stays in view.
  useLayoutEffect(() => {
    const scrollTop = showPressedAt.current;
    if (scrollTop === null) return;
    showPressedAt.current = null;
    const scroller = roving.ref.current;
    scroller.scrollTop = Math.min(scrollTop, scroller.scrollHeight - scroller.clientHeight);
    scroller.querySelector('.st-board-columns-show')?.focus({ preventScroll: true });
  }, [railed]);

  const show = (column) => {
    track('roadmap_board_rail', { column });
    showPressedAt.current = roving.ref.current.scrollTop;
    onShowRail();
  };

  const expandDone = () => {
    track('roadmap_board_done_expand', { band });
    onExpandDone();
  };

  // A touch lights nothing, and neither does a card a scroll brings under a pointer that stands still.
  return (
    <Lights.Provider value={marks ? null : lighting}>
      <div className="st-board-columns" ref={roving.ref} data-board-scroller="" tabIndex={-1}
        onScroll={(event) => setScrolled(event.currentTarget.scrollTop > 0)}
        onPointerMove={(event) => { if (event.pointerType !== 'touch') lighting.point(stepUnder(event.target)); }}
        onPointerLeave={() => lighting.point(null)}
        onFocus={(event) => {
          roving.onFocus(event);
          settle?.(stepUnder(event.target));
          lighting.focus(event.target.matches(':focus-visible') ? stepUnder(event.target) : null);
        }}
        onBlur={(event) => {
          roving.onBlur(event);
          lighting.focus(null);
        }}
        onKeyDown={roving.onKeyDown}>
        {board.columns.map((column) => {
          if (stage[column.name] === 'rail') return (
            <ColumnRail
              key={`${column.name}-rail`}
              column={counts[column.name]}
              tabIndex={roving.stopIn(column.name) === RAIL ? 0 : -1}
              onShow={() => show(column.name)}
            />
          );
          const resting = column.name === 'upNext' && upNextRest !== null;
          const empty = column.count === 0 && query.recovery !== null && (column.name === 'upNext' || !everyEmpty);
          return (
            <section key={column.name} className={`st-board-columns-column st-board-columns-column--${column.name}`} data-column={column.name}>
              <ColumnHeading column={counts[column.name]} scrolled={scrolled} />
              {resting && upNextRest}
              {!resting && empty && <ColumnEmpty query={query} onQuery={onQuery} />}
              {!resting && !empty && (
                <ColumnCards
                  shown={shown[column.name]}
                  stopId={roving.stopIn(column.name)}
                  pendingId={roving.pendingIn(column.name)}
                  arrived={arrived}
                  leaving={leaving}
                  dimmed={dimmed}
                  pinned={pinned}
                  selectedId={selectedId}
                  onSelect={onSelect}
                  onExpandDone={expandDone}
                  onComplete={onComplete}
                  marks={marks}
                />
              )}
            </section>
          );
        })}
      </div>
    </Lights.Provider>
  );
}

// A column's name and count, Up next's led by its dot. `className` is the heading's own look, the phone's its other.
export function ColumnHeading({ column, id, className = 'st-board-columns-heading', scrolled = false, compact = false }) {
  return (
    <h2
      id={id}
      className={`${className} ${className}--${column.name}${scrolled ? ' is-scrolled' : ''}`}
      aria-label={columnHeadingLabel({ column: column.name, count: column.count })}
    >
      {column.name === 'upNext' && <span className="st-board-columns-accent" aria-hidden />}
      <span className="st-board-columns-title">{COLUMN_TITLES[column.name]}</span>
      <span className="st-board-columns-count">{formatCount(column.count, { compact })}</span>
    </h2>
  );
}

// The rail keeps the column's count, compact as the phone's, and its first steps in view: the first in front, under the
// column's glyph, the next two peeking behind. Its face stays in view as the columns beside it scroll.
function ColumnRail({ column, tabIndex, onShow }) {
  const headingId = useId();
  const Glyph = COLUMN_GLYPHS[column.name];
  const deck = column.cards.slice(0, RAIL_DECK_DEPTH).reverse();
  return (
    <section className={`st-board-columns-rail st-board-columns-rail--${column.name}`} aria-labelledby={headingId} data-column={column.name}>
      <div className="st-board-columns-rail-face">
        <ColumnHeading column={column} id={headingId} compact />
        {deck.length > 0 && (
          <div className="st-board-columns-deck" aria-hidden>
            {deck.map((card, index) => {
              const behind = deck.length - 1 - index;
              return (
                <span key={card.id} className={`st-board-columns-deck-layer st-board-columns-deck-layer--behind-${behind}`}>
                  <span className="st-board-columns-deck-card">
                    <Glyph size={16} aria-hidden />
                    {behind === 0 && <span className="st-board-columns-deck-title">{card.step.label}</span>}
                  </span>
                </span>
              );
            })}
          </div>
        )}
        {column.count > 0 && (
          <button type="button" className="st-board-columns-show" tabIndex={tabIndex} onClick={onShow}>
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <path d="M6 9l6 6 6-6" />
            </svg>
            <span aria-hidden>{LABELS.show}</span>
            <span className="st-board-spoken">{showColumn({ column: column.name })}</span>
          </button>
        )}
      </div>
    </section>
  );
}
