// One step on the Board. Up next is the one column of cards: the title, the reason line and a two-line excerpt, its
// description's Markdown read as plain words, led by the ring that completes the step beside its own button. The kind's
// dot stands in the ring's place where nothing here completes it: for a reader, and for a step that opens a tree, which
// wears the tree's pill between the reason and the excerpt, and the pill opens the tree. A Locked or Done step is a row:
// its column's glyph, its name and, while locked, the steps to go; its state and what it needs are heard, not seen.
// Under Roadmap Coach's Preview a step wears its `mark` (07 · NOTE): a dashed ghost for a step a proposal adds, struck
// for one it removes, a dot for one it changes, and none where it keeps the step. A step with a mark opens nothing.

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Check, ChevronRight, Lock } from 'lucide-react';
import { Tooltip } from '../../../design-system';
import { SwipeGesture, SWIPE_REVEAL } from './gestures.js';
import { useLight } from './lighting.js';
import { HoldGesture, HOLD_MS } from '../input/HoldGesture.js';
import { hueOf } from '../theme.js';
import { useMarkdownText } from '../markdown/Markdown.jsx';
import { OpeningBar, OpeningGlyph } from '../OpeningMarks.jsx';
import { AROUND, COLUMN_TITLES, STEP_DETAIL, TREE, completeStepAction, openTreeAction, reasonLine, stepsToGo, treeLine } from '../copy.js';
import { t } from '../i18n/index.js';

const SWIPE_ACTION_GAP = 8;
const SWIPE_HAPTIC_MS = 8;

// The glyph a step's row wears for its column, and the rail's deck with it.
export const COLUMN_GLYPHS = { locked: Lock, done: Check };

export const StepCard = React.memo(function StepCard({ card, selected = false, arrived = false, tabIndex = 0, onSelect, swipe = false, open = false, onSwipe, onComplete, onOpenTree: openTree = null, completing = false, dimmed = false, selecting = false, checked = false, onHold, mark = null }) {
  const proposed = mark === null || mark === 'kept' ? null : {
    added: t('roadmap.coach.change.addedSubtitle'),
    removed: t('roadmap.coach.change.removedSubtitle'),
    changed: t('roadmap.coach.proposal.changedStep'),
  }[mark];
  const upNext = card.column === 'upNext';
  const led = card.opening?.leadBeside(card.step);
  const pill = upNext && card.opening && treeLine(card.opening, led.lead, led.home);
  const leads = Boolean(pill && openTree) && card.opening.leads;
  const completes = Boolean(upNext && onComplete && !card.opening && !selecting && !mark);
  const said = proposed && <span className="st-board-card-proposed"><span className="st-board-card-proposed-dot" aria-hidden />{proposed}</span>;
  const cardButton = (
    <button
      type="button"
      className={`st-board-card st-board-card--${card.column}${arrived ? ' is-arrived' : ''}${dimmed ? ' is-restored' : ''}${checked ? ' is-selected' : ''}${mark ? ` is-proposed is-proposed-${mark}` : ''}`}
      data-step-id={card.id}
      tabIndex={tabIndex}
      aria-current={selected ? 'true' : undefined}
      aria-pressed={selecting ? checked : undefined}
      aria-disabled={mark ? 'true' : undefined}
      onClick={(event) => {
        if (mark) return;
        if (leads && !selecting && event.target.closest('.st-board-tree-pill')) openTree(card.id, 'pill');
        else onSelect(card.id);
      }}
    >
      {upNext
        ? <CardFace card={card} dotted={!completes} said={said} pill={pill} leads={leads} />
        : <RowFace card={card} said={said} />}
    </button>
  );
  // An Up next card's swipe reveals what the card is for: Complete, the ring's own act, or Open where its completion is its tree's.
  const reveal = card.opening
    ? card.opening.leads && openTree && { label: TREE.openShort, name: openTreeAction({ step: card.step.label, owned: card.opening.owned }), glyph: <OpeningGlyph face="open" size={24} />, run: () => openTree(card.id, 'swipe') }
    : completes && {
      label: STEP_DETAIL.complete, name: completeStepAction({ step: card.step.label }), standsAside: true, run: () => onComplete(card.id, 'swipe'),
      glyph: <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden><path d="m5 12 4 4 10-10" /></svg>,
    };
  const ring = completes
    ? <CompleteRing name={completeStepAction({ step: card.step.label })} pressed={completing} tabIndex={tabIndex} named={!swipe} onPress={() => onComplete(card.id, 'ring')} />
    : null;
  return <InteractiveCard card={card} ring={ring} onHold={onHold} selecting={selecting}
    reveal={swipe && upNext ? reveal : null} open={open} onSwipe={onSwipe} tabIndex={tabIndex}>{cardButton}</InteractiveCard>;
});

function CardFace({ card, dotted, said, pill, leads }) {
  const reason = reasonLine(card);
  return (
    <>
      <span className="st-board-card-mark" aria-hidden>{dotted && <span className="st-board-card-dot" />}</span>
      <span className="st-board-card-content">
        <span className="st-board-card-title">{card.step.label}</span>
        {said}
        {reason && <span className="st-board-card-reason">{reason}</span>}
        {pill && (
          <span className={`st-board-tree-pill st-board-tree-pill--${card.opening.face}${leads ? ' st-board-tree-pill--leads' : ''}`}>
            <span className="st-board-tree-pill-glyph"><OpeningGlyph face={card.opening.face} size={14} check /></span>
            <span className="st-board-tree-pill-label">{pill}</span>
            {card.opening.face === 'open' && <OpeningBar opening={card.opening} />}
            {leads && <span className="st-board-tree-pill-chevron"><ChevronRight size={12} strokeWidth={1.66667} absoluteStrokeWidth aria-hidden /></span>}
          </span>
        )}
        <Excerpt description={card.step.description ?? ''} />
      </span>
    </>
  );
}

function RowFace({ card, said }) {
  const Glyph = COLUMN_GLYPHS[card.column];
  const heard = [COLUMN_TITLES[card.column], reasonLine(card)].filter(Boolean).join(' · ');
  return (
    <>
      <span className="st-board-card-mark" aria-hidden><Glyph size={16} /></span>
      <span className="st-board-card-content">
        <span className="st-board-card-title">{card.step.label}</span>
        {said}
        <span className="st-board-spoken">{heard}</span>
      </span>
      {card.needs && <span className="st-board-card-to-go" aria-hidden>{stepsToGo(card)}</span>}
    </>
  );
}

// The ring that completes an Up next step without opening it: its check shows under the pointer and on focus, with its name
// and the C key in a tooltip where a pointer can hover (`named`), and it stands filled while the completed step leaves.
function CompleteRing({ name, pressed, tabIndex, named, onPress }) {
  const ring = (
    <button type="button" className={`st-board-ring${pressed ? ' is-pressed' : ''}`} tabIndex={tabIndex} aria-label={name} onClick={onPress}>
      <Check size={12} aria-hidden />
    </button>
  );
  return <span className="st-board-ring-place">{named ? <Tooltip label={STEP_DETAIL.complete} keys="C">{ring}</Tooltip> : ring}</span>;
}

// The description's Markdown as plain words, none where it holds no words.
function Excerpt({ description }) {
  const excerpt = useMarkdownText(description);
  return excerpt ? <span className="st-board-card-excerpt">{excerpt}</span> : null;
}

function InteractiveCard({ card, ring, onHold, selecting, reveal, open, onSwipe, tabIndex, children }) {
  const hold = useRef(null);
  const timer = useRef(null);
  const scroller = useRef(null);
  const swallowed = useRef(false);
  const callbacks = useRef({ onHold, onSwipe });
  callbacks.current = { onHold, onSwipe };
  const cancelHold = useCallback(() => {
    clearTimeout(timer.current);
    timer.current = null;
    hold.current?.cancel();
    scroller.current?.removeEventListener('scroll', cancelHold);
    scroller.current = null;
  }, []);
  const holdEnabled = Boolean(onHold);
  useEffect(() => cancelHold, [holdEnabled, cancelHold]);
  const startHold = (event) => {
    cancelHold();
    hold.current = null;
    swallowed.current = false;
    if (event.pointerType !== 'touch' || event.isPrimary === false) return;
    const gesture = new HoldGesture({ x: event.clientX, y: event.clientY, at: performance.now() });
    hold.current = gesture;
    const deadline = gesture.at + HOLD_MS;
    scroller.current = event.currentTarget.closest('[data-board-scroller]');
    scroller.current?.addEventListener('scroll', cancelHold, { passive: true });
    timer.current = setTimeout(() => {
      if (!gesture.advance(deadline)) return;
      swallowed.current = true;
      callbacks.current.onSwipe?.(null);
      callbacks.current.onHold?.(card.id);
    }, HOLD_MS);
  };
  const button = React.cloneElement(children, {
    onPointerDown: startHold,
    onPointerMove: (event) => hold.current?.move(event.clientX, event.clientY),
    onPointerUp: () => {
      swallowed.current ||= hold.current?.release() ?? false;
      cancelHold();
    },
    onPointerCancel: cancelHold,
    onContextMenu: (event) => { if (onHold || selecting) event.preventDefault(); },
    onClick: (event) => {
      if (swallowed.current) {
        swallowed.current = false;
        event.preventDefault();
        return;
      }
      children.props.onClick(event);
    },
  });
  const light = useLight(card.id);
  const kind = hueOf(card.step.color);
  const kindStyle = { '--st-board-kind': kind.base, '--st-board-kind-ring': kind.ring };
  if (reveal) return <SwipeCard hold={hold} card={card} open={open} onSwipe={onSwipe} reveal={reveal} tabIndex={tabIndex} style={kindStyle}>{button}{ring}</SwipeCard>;
  return (
    <div className="st-board-step" style={kindStyle} data-light={light ?? undefined}>
      {button}
      {ring}
      {light !== null && light !== 'here' && (
        <span className={`st-board-around st-board-around--${card.column}`} aria-hidden>
          {AROUND[light]}
          {card.needs && <span className="st-board-around-to-go">{` · ${stepsToGo(card)}`}</span>}
        </span>
      )}
    </div>
  );
}

// A reveal that repeats the ring stands aside, unheard and out of the tab order, until a swipe opens it.
function SwipeCard({ hold, card, open, onSwipe, reveal, tabIndex, style, children }) {
  const gesture = useRef(null);
  const dragged = useRef(false);
  const [offset, setOffset] = useState(null);
  const aside = Boolean(reveal.standsAside && !open);
  const down = (event) => {
    if (event.pointerType === 'mouse' || event.target.closest('.st-board-swipe-complete')) return;
    gesture.current = new SwipeGesture({ x: event.clientX, y: event.clientY, width: window.innerWidth, open });
    dragged.current = false;
  };
  const move = (event) => {
    if (!gesture.current || hold.current?.fired) return;
    const next = gesture.current.move(event.clientX, event.clientY);
    if (!next.claimed) return;
    hold.current?.cancel();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragged.current = true;
    onSwipe(card.id);
    setOffset(next.offset);
    if (next.tick) navigator.vibrate?.(SWIPE_HAPTIC_MS);
  };
  const end = (cancelled) => {
    if (!gesture.current) return;
    onSwipe(!cancelled && !hold.current?.fired && gesture.current.release() ? card.id : null);
    gesture.current = null;
    setOffset(null);
  };
  return (
    <div className={`st-board-step st-board-swipe${open ? ' is-open' : ''}${offset !== null ? ' is-dragging' : ''}`}
      style={{ ...style, '--swipe-offset': `${offset ?? (open ? SWIPE_REVEAL + SWIPE_ACTION_GAP : 0)}px` }}
      onPointerDown={down} onPointerMove={move} onPointerUp={() => end(false)} onPointerCancel={() => end(true)}
      onClickCapture={(event) => {
        if (!dragged.current || event.target.closest('.st-board-swipe-complete')) return;
        event.preventDefault();
        event.stopPropagation();
        dragged.current = false;
      }}
      onBlur={(event) => { if (!event.currentTarget.contains(event.relatedTarget)) onSwipe(null); }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        event.preventDefault();
        onSwipe(null);
        event.currentTarget.querySelector('.st-board-card').focus();
      }}>
      {children}
      <button type="button" className="st-board-swipe-complete" tabIndex={aside ? -1 : tabIndex} aria-label={reveal.name} aria-hidden={aside || undefined}
        onFocus={() => onSwipe(card.id)} onClick={() => {
          onSwipe(null);
          reveal.run();
        }}>
        {reveal.glyph}
        <span>{reveal.label}</span>
      </button>
    </div>
  );
}
