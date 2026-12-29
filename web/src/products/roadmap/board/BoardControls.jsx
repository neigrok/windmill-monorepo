// What narrows the Board and what the Board's surfaces share: Find a step, the branch scope, the acts that change the
// Board's query, the phone's chips over the panes, what an emptied column says, New step, the bulk bar and the sheet the
// phone's surfaces open in. Sort and Filter by kind are Display's (`display/Display.jsx`).

import React, { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Check, ChevronDown, Search, Trash2, X } from 'lucide-react';
import './controls.css';
import { readNavigation, subscribeNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { Button, Tooltip } from '../../../design-system';
import { KIND_CSS, prefersReducedMotion } from '../theme.js';
import { focusableElements, wrapTab } from '../../../design-system/feedback/dialogFocus.js';
import {
  BULK, COMPOSER, LABELS, SORT_LABELS, branchChip, deleteStepsAction, emptyColumn, removeChip, removeFilter, selectedCount,
} from '../copy.js';

export { dismissOverlayOutside } from '../popoverDismissal.js';

const MENU_STEPS = { ArrowDown: 1, ArrowUp: -1 };
const RECOLOR_PULSE_MS = 120;
const RECOLOR_FADE_MS = 150;
const RECOLOR_PULSE_SCALE = 1.04;
const RECOLOR_FADE_OPACITY = 0.6;

export function handleMenuKey(event, { root, selector = '[role="menuitem"]', onEscape, onTab }) {
  if (event.key === 'Escape' && onEscape) {
    event.preventDefault();
    event.stopPropagation();
    onEscape();
    return;
  }
  if (event.key === 'Tab') {
    onTab?.();
    return;
  }
  const direction = MENU_STEPS[event.key];
  if (!direction) return;
  event.preventDefault();
  const options = [...root.querySelectorAll(selector)];
  const current = options.indexOf(root.ownerDocument.activeElement);
  options[(current + direction + options.length) % options.length]?.focus();
}

export function KindChoice({ kinds, value, onChoose, label, follow = true, onPreview, onRestore }) {
  const tabStop = kinds.some((kind) => kind.hue === value) ? value : kinds[0]?.hue;
  return (
    <div role="radiogroup" aria-label={label}>
      {kinds.map((kind, index) => (
        <button
          key={kind.hue}
          type="button"
          role="radio"
          aria-checked={value === kind.hue}
          tabIndex={kind.hue === tabStop ? 0 : -1}
          className="st-board-draft-kind-choice"
          style={{ '--draft-kind': KIND_CSS[kind.hue].base, '--draft-kind-ring': KIND_CSS[kind.hue].ring }}
          onClick={() => onChoose(kind.hue)}
          onPointerEnter={onPreview && (() => onPreview(kind.hue))}
          onPointerLeave={onRestore}
          onKeyDown={(event) => {
            const direction = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
            if (!direction) return;
            event.preventDefault();
            const nextIndex = (index + direction + kinds.length) % kinds.length;
            if (follow) onChoose(kinds[nextIndex].hue);
            event.currentTarget.parentElement.querySelectorAll('[role="radio"]')[nextIndex].focus();
          }}
        >
          <span>
            <i aria-hidden />
            {kind.label}
            {value === kind.hue && <Check size={14} strokeWidth={2} aria-hidden />}
          </span>
        </button>
      ))}
    </div>
  );
}

export function BulkBar({ count, kinds, sharedKind, onKinds, onRecolor, onDelete, onDone }) {
  const [open, setOpen] = useState(false);
  const reasonId = useId();
  const reason = useRef(null);
  const openRef = useRef(open);
  openRef.current = open;
  const bar = useRef(null);
  const recolor = useRef(null);
  const applying = useRef(null);
  const latestRecolor = useRef(onRecolor);
  latestRecolor.current = onRecolor;

  useEffect(() => () => clearTimeout(applying.current), []);

  useEffect(() => {
    if (!open) return;
    (bar.current.querySelector('[aria-checked="true"]') ?? bar.current.querySelector('[role="radio"]'))?.focus();
  }, [open]);

  useEffect(() => {
    const back = () => {
      const expanded = Boolean(readNavigation().state?.boardSelection?.kinds);
      clearTimeout(applying.current);
      applying.current = null;
      setOpen(expanded);
      if (openRef.current && !expanded) recolor.current?.focus();
    };
    return subscribeNavigation(back);
  }, []);

  const toggle = () => {
    if (!onKinds(!open)) return;
    clearTimeout(applying.current);
    applying.current = null;
    if (!open) track('roadmap_board_bulk', { step: 'kinds' });
    setOpen(!open);
  };

  const choose = (hue) => {
    if (applying.current !== null) return;
    const reduced = prefersReducedMotion();
    const chip = bar.current.querySelectorAll('[role="radio"]')[kinds.findIndex((kind) => kind.hue === hue)];
    const duration = reduced ? RECOLOR_FADE_MS : RECOLOR_PULSE_MS;
    chip.animate(reduced
      ? [{ opacity: 1 }, { opacity: RECOLOR_FADE_OPACITY }, { opacity: 1 }]
      : [{ transform: 'scale(1)' }, { transform: `scale(${RECOLOR_PULSE_SCALE})` }, { transform: 'scale(1)' }], { duration });
    applying.current = setTimeout(() => {
      applying.current = null;
      latestRecolor.current(hue);
    }, duration);
  };

  return (
    <div ref={bar} role="region" aria-label={BULK.region} className={`st-board-bulk${open ? ' is-open' : ''}${!onDelete ? ' is-delete-refused' : ''}`}>
      <div className="st-board-bulk-summary">
        <h2 className="st-board-bulk-heading">{selectedCount({ count })}</h2>
        {!onDelete && <p ref={reason} id={reasonId} className="st-board-bulk-reason">{BULK.keepRoot}</p>}
      </div>
      <button className="st-board-bulk-done" type="button" onClick={onDone}>{BULK.done}</button>
      <div className="st-board-bulk-kinds" inert={!open ? '' : undefined} aria-hidden={!open}>
        <KindChoice kinds={kinds} value={sharedKind} label={COMPOSER.kind} follow={false} onChoose={choose} />
      </div>
      <div className="st-board-bulk-actions">
        <button ref={recolor} type="button" className="st-board-bulk-recolor" aria-expanded={open} onClick={toggle}>
          <span>{BULK.recolor}</span>
          {open && <ChevronDown size={16} aria-hidden />}
        </button>
        <button type="button" className="st-board-bulk-delete"
          aria-disabled={!onDelete || undefined} aria-describedby={!onDelete ? reasonId : undefined}
          onClick={() => {
            if (onDelete) {
              onDelete();
              return;
            }
            track('roadmap_board_bulk', { step: 'delete_refused', reason: 'last_root' });
            const reduced = prefersReducedMotion();
            reason.current.getAnimations().forEach((animation) => animation.cancel());
            reason.current.animate(reduced
              ? [{ opacity: 1 }, { opacity: 0.6 }, { opacity: 1 }]
              : [{ transform: 'translateX(0)' }, { transform: 'translateX(3px)' }, { transform: 'translateX(0)' }],
            { duration: reduced ? 150 : 280 });
          }}>
          <Trash2 size={16} aria-hidden />
          <span>{deleteStepsAction({ count })}</span>
        </button>
      </div>
    </div>
  );
}

// `primary` on an empty or completed roadmap, `dock` at the phone's right thumb.
export function NewStep({ variant = 'primary', onClick }) {
  return (
    <button
      type="button"
      className={`st-board-new-step st-board-new-step--${variant}`}
      aria-label={LABELS.newStep}
      onClick={onClick}
    >
      <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.66667" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <path d="M4.16667 10H15.8333" />
        <path d="M10 4.16667V15.8333" />
      </svg>
      <span>{LABELS.newStep}</span>
    </button>
  );
}

// Each change a reader makes emits once, with bounded labels only, then reaches the host's query.
export function sortBy(query, onQuery, sort) {
  if (sort === query.sort) return;
  track('roadmap_board_sort', { sort });
  onQuery((current) => current.sortedBy(sort));
}

export function toggleKind(query, onQuery, hue) {
  track('roadmap_board_filter', { count: query.toggledKind(hue).kinds.length });
  onQuery((current) => current.toggledKind(hue));
}

// `what` is 'search', 'kinds' or 'both'; `from` is the door: 'field' or 'empty'.
function clear(onQuery, what, from) {
  track('roadmap_board_clear', { what, from });
  onQuery((current) => current.without(what));
}

// Find uses the full field from 1280px, a folded icon at 744–1279px, and the phone dock's field.
// Escape clears before leaving; Enter or blur commits one content-free search event.
export function FindStep({ query, onQuery, phone = false, folded = false, tooltip = true, onExpand }) {
  const input = useRef(null);
  const toggle = useRef(null);
  const focusExpanded = useRef(false);
  const setToggle = useCallback((node) => {
    if (!node && toggle.current === document.activeElement) focusExpanded.current = true;
    toggle.current = node;
  }, []);
  const [expanded, setExpanded] = useState(false);
  const committed = useRef('');
  const pressing = useRef(false);
  const closeOnRelease = useRef(false);
  const typed = query.search !== '';

  useLayoutEffect(() => {
    if (!input.current || !focusExpanded.current) return;
    focusExpanded.current = false;
    input.current.focus();
  }, [folded, expanded, typed]);

  // A press that takes the focus lands before a folded field closes: closing under it would move the row out from under the press.
  useEffect(() => {
    if (!folded) return undefined;
    const press = () => { pressing.current = true; };
    const release = () => {
      pressing.current = false;
      if (!closeOnRelease.current) return;
      closeOnRelease.current = false;
      setTimeout(() => { if (document.activeElement !== input.current) setExpanded(false); });
    };
    window.addEventListener('mousedown', press, true);
    window.addEventListener('mouseup', release, true);
    return () => {
      window.removeEventListener('mousedown', press, true);
      window.removeEventListener('mouseup', release, true);
    };
  }, [folded]);

  const commit = () => {
    const asked = query.search.trim();
    if (asked === '' || asked === committed.current) return;
    committed.current = asked;
    track('roadmap_board_search');
  };

  const clearSearch = () => {
    if (folded) setExpanded(true);
    committed.current = '';
    clear(onQuery, 'search', 'field');
  };

  const onKeyDown = (event) => {
    if (event.key === 'Enter') commit();
    if (event.key !== 'Escape') return;
    event.preventDefault();
    event.stopPropagation();
    if (typed) {
      clearSearch();
      return;
    }
    if (folded) {
      flushSync(() => setExpanded(false));
      toggle.current?.focus();
      return;
    }
    input.current.blur();
  };

  // Its key is named in its tooltip, where the room shows one, and only while the field waits for a press.
  const named = (control) => (tooltip && !phone ? <Tooltip label={LABELS.findStep} keys="/" side="bottom" disabled={expanded || typed}>{control}</Tooltip> : control);

  if (folded && !expanded && !typed) {
    return named(
      <button
        ref={setToggle}
        type="button"
        className="st-board-find-toggle"
        aria-label={LABELS.findStep}
        aria-keyshortcuts="/"
        onClick={() => {
          flushSync(() => setExpanded(true));
          input.current?.focus();
          onExpand?.();
        }}
      >
        <Search className="st-board-find-glyph" size={16} strokeWidth={1.33333} aria-hidden />
      </button>,
    );
  }

  return named(
    <div className={`st-board-find ${phone ? 'st-board-find--phone' : 'st-board-find--wide'} ${typed ? 'is-typed' : ''}`}>
      <Search className="st-board-find-glyph" size={16} strokeWidth={1.33333} aria-hidden />
      <input
        ref={input}
        className="st-board-find-input"
        type="search"
        value={query.search}
        placeholder={LABELS.findStep}
        aria-label={LABELS.findStep}
        aria-keyshortcuts="/"
        enterKeyHint="search"
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => onQuery((current) => current.searchingFor(event.target.value))}
        onKeyDown={onKeyDown}
        onFocus={() => {
          closeOnRelease.current = false;
          setExpanded(true);
        }}
        onBlur={() => {
          commit();
          if (pressing.current) closeOnRelease.current = true;
          else setExpanded(false);
        }}
      />
      {typed && (
        <button
          type="button"
          className="st-board-find-clear"
          aria-label={LABELS.clearSearch}
          onClick={() => {
            clearSearch();
            input.current.focus();
          }}
        >
          <X size={16} strokeWidth={1.33333} aria-hidden />
        </button>
      )}
    </div>,
  );
}

// The branch the Board is scoped to: the title returns to its anchor step, × clears only the scope. From 744px it stands
// in a strip over the columns while a branch is in scope; on the phone over the panes.
export function BranchScope({ step, onQuery, onAnchor }) {
  const anchor = () => {
    track('roadmap_board_branch', { action: 'anchor' });
    onAnchor(step.id);
  };
  const clearBranch = () => {
    track('roadmap_board_branch', { action: 'clear' });
    onQuery((current) => current.without('branch'));
  };
  return (
    <div className="st-board-branch">
      <button type="button" className="st-board-branch-anchor" aria-label={branchChip({ step: step.label })} onClick={anchor}>
        <BranchGlyph />
        <span className="st-board-branch-label">
          <span className="st-board-branch-kicker">{LABELS.branch}</span>
          <span className="st-board-branch-step">{step.label}</span>
        </span>
      </button>
      <button type="button" className="st-board-branch-clear" aria-label={LABELS.clearBranch} onClick={clearBranch}>
        <CloseGlyph />
      </button>
    </div>
  );
}

// From 744px an emptied column names its way out under its heading; when every column is empty only Up next says so.
export function ColumnEmpty({ query, onQuery }) {
  const { title, action } = emptyColumn({ recovery: query.recovery, search: query.search });
  return (
    <div className="st-board-column-empty" role="status">
      <p className="st-board-column-empty-title">{title}</p>
      <button type="button" className="st-board-column-empty-action" onClick={() => clear(onQuery, query.recovery, 'empty')}>{action}</button>
    </div>
  );
}

// On the phone an emptied pane says it in its middle, its title giving way.
export function PaneEmpty({ query, onQuery }) {
  const { title, action } = emptyColumn({ recovery: query.recovery, search: query.search });
  const byKind = query.recovery === 'kinds';
  return (
    <div className="st-board-pane-empty" role="status">
      {byKind ? <FilterStateGlyph /> : <SearchStateGlyph />}
      <p className="st-board-pane-empty-title">{title}</p>
      <Button variant="secondary" full={!byKind} onClick={() => clear(onQuery, query.recovery, 'empty')}>{action}</Button>
    </div>
  );
}

// Over the phone's panes: the branch in scope, then a removable chip per kind on and for an order other than Roadmap order.
export function ActiveFilters({ board, worn, query, onQuery, onAnchor, following }) {
  const chips = useRef(null);
  const handOff = useFocusHandoff(() => [...(chips.current?.children ?? []), following.current]);
  const on = worn.filter((kind) => query.kinds.includes(kind.hue));
  const sorted = query.sort !== 'roadmap';
  if (board.branch === null && on.length === 0 && !sorted) return null;
  const removable = [
    ...on.map((kind) => ({ key: kind.hue, name: removeFilter({ kind: kind.label }), label: kind.label, remove: () => toggleKind(query, onQuery, kind.hue) })),
    ...(sorted ? [{ key: 'sort', name: removeChip({ label: SORT_LABELS[query.sort] }), label: SORT_LABELS[query.sort], remove: () => sortBy(query, onQuery, 'roadmap') }] : []),
  ];
  return (
    <div className="st-board-active">
      {board.branch && <BranchScope step={board.branch} onQuery={onQuery} onAnchor={onAnchor} />}
      {removable.length > 0 && (
        <div ref={chips} className="st-board-active-chips">
          {removable.map((chip, index) => (
            <RemovableChip key={chip.key} name={chip.name} label={chip.label} onRemove={() => {
              chip.remove();
              handOff(index);
            }} />
          ))}
        </div>
      )}
    </div>
  );
}

// A removed chip hands focus to what now stands in its place among `after()`: the chip that slid in, else the control
// after the chips.
export function useFocusHandoff(after) {
  const [place, setPlace] = useState(null);
  useLayoutEffect(() => {
    if (place === null) return;
    setPlace(null);
    after()[place]?.focus();
  }, [place]);
  return setPlace;
}

// The whole 44px row height removes it.
function RemovableChip({ name, label, onRemove }) {
  return (
    <button type="button" className="st-board-chip" aria-label={name} onClick={onRemove}>
      <span className="st-board-chip-surface">
        <span className="st-board-chip-label">{label}</span>
        <span className="st-board-chip-remove"><ChipCrossGlyph /></span>
      </span>
    </button>
  );
}

// The sheet covers its host surface; scrim, × and Escape dismiss it, while Tab stays inside.
export function Sheet({ host, variant, title, onClose, children, style, className = '', headingStart, role = 'dialog', onPointerDownCapture, onClickCapture }) {
  const sheet = useRef(null);
  const titleId = useId();

  useEffect(() => {
    focusableElements(sheet.current)[0]?.focus();
  }, []);

  const onKeyDown = (event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onClose('escape');
      return;
    }
    wrapTab(event, sheet.current);
  };

  return createPortal(
    <div className="st-board-sheet-layer" style={style} onKeyDown={onKeyDown}
      onPointerDownCapture={onPointerDownCapture} onClickCapture={onClickCapture}>
      <div className="st-board-sheet-scrim" aria-hidden onClick={() => onClose('scrim')} />
      <div ref={sheet} className={`st-board-sheet st-board-sheet--${variant}${className ? ` ${className}` : ''}`} tabIndex={-1} role={role} aria-modal="true" aria-labelledby={titleId}>
        <span className="st-board-sheet-grabber" aria-hidden />
        <div className="st-board-sheet-heading">
          {headingStart}
          <h2 id={titleId} className="st-board-sheet-title">{title}</h2>
          <button type="button" className="st-board-sheet-close" aria-label={LABELS.close} onClick={() => onClose('close')}><CloseGlyph /></button>
        </div>
        {children}
      </div>
    </div>,
    host,
  );
}

// Lucide geometry from the Board icons, stroked in currentColor.
function CloseGlyph() {
  return (
    <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.41667" strokeLinecap="round" aria-hidden>
      <path d="M5 5L15 15M15 5L5 15" />
    </svg>
  );
}

function ChipCrossGlyph() {
  return (
    <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.28333" strokeLinecap="round" aria-hidden>
      <path d="M3.5 3.5L10.5 10.5M10.5 3.5L3.5 10.5" />
    </svg>
  );
}

function BranchGlyph() {
  return (
    <svg className="st-board-branch-glyph" width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.33333" strokeLinecap="round" aria-hidden>
      <path d="M5 5.83333V10M5 10V14.1667M5 10H10.8333C11.3805 10 11.9223 9.89223 12.4278 9.68283C12.9334 9.47344 13.3927 9.16652 13.7796 8.77961C14.1665 8.3927 14.4734 7.93337 14.6828 7.42785C14.8922 6.92232 15 6.38051 15 5.83333" />
      <path d="M7.08333 3.75C7.08333 4.90059 6.15059 5.83333 5 5.83333C3.84941 5.83333 2.91667 4.90059 2.91667 3.75C2.91667 2.59941 3.84941 1.66667 5 1.66667C6.15059 1.66667 7.08333 2.59941 7.08333 3.75Z" />
      <path d="M7.08333 16.25C7.08333 17.4006 6.15059 18.3333 5 18.3333C3.84941 18.3333 2.91667 17.4006 2.91667 16.25C2.91667 15.0994 3.84941 14.1667 5 14.1667C6.15059 14.1667 7.08333 15.0994 7.08333 16.25Z" />
      <path d="M17.0833 3.75C17.0833 4.90059 16.1506 5.83333 15 5.83333C13.8494 5.83333 12.9167 4.90059 12.9167 3.75C12.9167 2.59941 13.8494 1.66667 15 1.66667C16.1506 1.66667 17.0833 2.59941 17.0833 3.75Z" />
    </svg>
  );
}

function FilterStateGlyph() {
  return (
    <svg className="st-board-pane-empty-glyph st-board-pane-empty-glyph--filter" width="32" height="32" viewBox="0 0 32 32" fill="none" stroke="currentColor" strokeWidth="2.66667" strokeLinecap="round" aria-hidden>
      <path d="M5.33333 9.33333H26.6667M9.33333 16H22.6667M13.3333 22.6667H18.6667" />
    </svg>
  );
}

function SearchStateGlyph() {
  return (
    <svg className="st-board-pane-empty-glyph st-board-pane-empty-glyph--search" width="36" height="36" viewBox="0 0 36 36" fill="none" stroke="currentColor" strokeWidth="2.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d="M28.5 16.5C28.5 23.1274 23.1274 28.5 16.5 28.5C9.87258 28.5 4.5 23.1274 4.5 16.5C4.5 9.87258 9.87258 4.5 16.5 4.5C23.1274 4.5 28.5 9.87258 28.5 16.5Z" />
      <path d="M31.5 31.5L25.05 25.05" />
    </svg>
  );
}
