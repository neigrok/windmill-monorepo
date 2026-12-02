// Board ⇄ Graph as I.01 and I.02 draw it: a radiogroup named View, each view's glyph and its name from 744px and the glyphs
// alone below. One tab stop, the view shown; the arrow keys move between the views and show the one they reach. The canvas
// view is 'tree'. A Graph this browser cannot draw stays in the group, says why, and is never chosen.

import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { CircleAlert, Kanban } from 'lucide-react';
import { GRAPH_UNAVAILABLE, VIEW_SWITCH } from '../copy.js';
import { roomWidth } from '../room/useViewMode.js';

// The view shown, for whatever hands focus back to the row.
export const CHOSEN_VIEW = '.st-view-switch-option[aria-checked="true"]';

const TOOLTIP_LEFT_OFFSET = 84;
const TOOLTIP_ROW_GAP = 10;
const TOOLTIP_VIEWPORT_GUTTER = 16;
const ARROWS = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

// The room's tree at 16px, the Graph's glyph wherever the room names its views.
function TreeGlyph() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.33333" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <circle cx="8" cy="3.33333" r="1.66667" />
      <circle cx="4" cy="12" r="1.66667" />
      <circle cx="12" cy="12" r="1.66667" />
      <path d="M8 5V7.33333M8 7.33333L5 10.6667M8 7.33333L11 10.6667" />
    </svg>
  );
}

const OPTIONS = [
  { view: 'board', label: VIEW_SWITCH.board, glyph: <Kanban size={16} strokeWidth={1.33333} aria-hidden /> },
  { view: 'tree', label: VIEW_SWITCH.graph, glyph: <TreeGlyph /> },
];

export function ViewSwitch({ view, onSwitch, phone = false, graphUnavailable = false, onGraphUnavailable }) {
  const move = (event, index) => {
    const step = ARROWS[event.key];
    if (!step) return;
    event.preventDefault();
    const next = OPTIONS[(index + step + OPTIONS.length) % OPTIONS.length];
    event.currentTarget.closest('[role="radiogroup"]').querySelectorAll('[role="radio"]')[OPTIONS.indexOf(next)].focus();
    if (next.view !== view && !(next.view === 'tree' && graphUnavailable)) onSwitch(next.view);
  };
  return (
    <div className={`st-view-switch st-view-switch--${phone ? 'phone' : 'wide'}`} role="radiogroup" aria-label={VIEW_SWITCH.group}>
      {OPTIONS.map((option, index) => {
        if (option.view === 'tree' && graphUnavailable) {
          return <UnavailableGraph key={option.view} phone={phone} onPress={onGraphUnavailable} onKeyDown={(event) => move(event, index)} />;
        }
        return (
          <button
            key={option.view}
            type="button"
            role="radio"
            className="st-view-switch-option"
            aria-label={option.label}
            aria-checked={view === option.view}
            tabIndex={view === option.view ? 0 : -1}
            onClick={() => { if (view !== option.view) onSwitch(option.view); }}
            onKeyDown={(event) => move(event, index)}
          >
            {option.glyph}
            {!phone && <span aria-hidden>{option.label}</span>}
          </button>
        );
      })}
    </div>
  );
}

function UnavailableGraph({ phone, onPress, onKeyDown }) {
  const reasonId = useId();
  const root = useRef(null);
  const button = useRef(null);
  const reason = useRef(null);
  const [open, setOpen] = useState(false);
  const [position, setPosition] = useState({ left: TOOLTIP_VIEWPORT_GUTTER, top: 0 });
  const shown = open && !phone;

  useLayoutEffect(() => {
    if (!shown) return undefined;
    const place = () => {
      const box = button.current.getBoundingClientRect();
      const width = reason.current.getBoundingClientRect().width;
      const rightmostLeft = roomWidth() - width - TOOLTIP_VIEWPORT_GUTTER;
      const left = Math.max(TOOLTIP_VIEWPORT_GUTTER, Math.min(box.left - TOOLTIP_LEFT_OFFSET, rightmostLeft));
      setPosition({ left, top: box.bottom + TOOLTIP_ROW_GAP });
    };
    place();
    window.addEventListener('resize', place);
    return () => window.removeEventListener('resize', place);
  }, [shown]);

  useEffect(() => {
    if (!shown) return undefined;
    const outside = (event) => {
      if (!root.current.contains(event.target)) setOpen(false);
    };
    const escape = (event) => {
      if (event.key !== 'Escape') return;
      if (event.target === button.current) event.stopPropagation();
      setOpen(false);
    };
    document.addEventListener('pointerdown', outside);
    document.addEventListener('keydown', escape, true);
    return () => {
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('keydown', escape, true);
    };
  }, [shown]);

  return (
    <span ref={root} className="st-graph-unavailable" onMouseLeave={() => setOpen(false)}>
      <button ref={button} type="button" role="radio" className="st-view-switch-option" aria-label={VIEW_SWITCH.graph}
        aria-checked={false} aria-disabled="true" aria-describedby={reasonId} tabIndex={-1}
        onMouseEnter={() => setOpen(true)} onFocus={() => setOpen(true)} onBlur={() => setOpen(false)}
        onKeyDown={onKeyDown}
        onClick={() => { setOpen(true); onPress?.(); }}>
        <TreeGlyph />
        {!phone && <span aria-hidden>{VIEW_SWITCH.graph}</span>}
      </button>
      <span ref={reason} id={reasonId} role={phone ? undefined : 'tooltip'} className={phone ? undefined : 'st-graph-unavailable-reason'}
        hidden={phone || !shown} style={phone ? undefined : position}>
        {!phone && <CircleAlert size={20} aria-hidden />}
        <span>{GRAPH_UNAVAILABLE}</span>
      </span>
    </span>
  );
}
