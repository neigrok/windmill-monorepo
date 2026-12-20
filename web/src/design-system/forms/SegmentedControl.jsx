import React, { useLayoutEffect, useRef, useState } from 'react';
import { Icon } from '../Icon.jsx';

// A two-or-three-way choice drawn as one bar: `options` are `{ value, label, icon?, ariaLabel? }`,
// `value` the chosen one. A radiogroup for the keyboard — arrows move the choice, one tab stop for
// the bar — and the chosen segment's card slides between them unless motion is reduced. A segment is
// as wide as its icon and word; a bar given more room shares it out, and a bar given less lets the
// words give way to an ellipsis while every icon keeps its size. The card is measured off the chosen
// segment and follows it as a font arrives or the bar resizes. The bar is named by `label`, or by the
// element `labelledBy` points at; a segment is named by its `label` text unless `ariaLabel` names it,
// for a label the caller hides at some width. A value no option carries checks nothing.
export function SegmentedControl({ label, labelledBy, options, value, onChange }) {
  const buttons = useRef([]);
  const [card, setCard] = useState(null);
  const index = options.findIndex((option) => option.value === value);
  const reduced = typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

  useLayoutEffect(() => {
    const chosen = buttons.current[index];
    if (!chosen) {
      setCard(null);
      return undefined;
    }
    const measure = () => {
      const left = chosen.offsetLeft;
      const width = chosen.offsetWidth;
      setCard((was) => (was?.left === left && was?.width === width ? was : { left, width }));
    };
    measure();
    const resized = new ResizeObserver(measure);
    buttons.current.filter(Boolean).forEach((button) => resized.observe(button));
    return () => resized.disconnect();
  }, [index, options.length]);

  const move = (event, from) => {
    const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    const jump = { Home: 0, End: options.length - 1 }[event.key];
    if (step === undefined && jump === undefined) return;
    event.preventDefault();
    const to = jump ?? (from + step + options.length) % options.length;
    onChange?.(options[to].value);
    buttons.current[to]?.focus();
  };

  return (
    <div
      className="wm-segmented"
      role="radiogroup"
      aria-label={labelledBy ? undefined : label}
      aria-labelledby={labelledBy}
    >
      <style>{SEGMENTED_CSS}</style>
      {card && (
        <span
          className="wm-segmented-thumb"
          aria-hidden="true"
          style={{
            width: `${card.width}px`,
            transform: `translateX(${card.left}px)`,
            transition: reduced ? 'none' : 'transform var(--duration-fast) var(--ease-standard), width var(--duration-fast) var(--ease-standard)',
          }}
        />
      )}
      {options.map((option, i) => {
        const checked = i === index;
        return (
          <button
            key={option.value}
            ref={(el) => { buttons.current[i] = el; }}
            type="button"
            role="radio"
            aria-checked={checked}
            aria-label={option.ariaLabel}
            tabIndex={checked || (index < 0 && i === 0) ? 0 : -1}
            onClick={() => onChange?.(option.value)}
            onKeyDown={(event) => move(event, i)}
            className="wm-segmented-segment"
            style={{ transition: reduced ? 'none' : 'color var(--duration-fast) var(--ease-standard)' }}
          >
            {option.icon && <Icon name={option.icon} size={14} />}
            <span className="wm-segmented-word">{option.label}</span>
          </button>
        );
      })}
    </div>
  );
}

// The hover, the checked ink and the family's focus ring are pseudo-class work, so the bar carries
// its own sheet; every value is a token.
const SEGMENTED_CSS = `
.wm-segmented { position: relative; display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, auto); gap: 2px;
  box-sizing: border-box; height: 28px; padding: 2px; border: none; border-radius: var(--radius-pill); background: var(--surface-sunken);
  font-family: var(--font-text); }
.wm-segmented-thumb { position: absolute; top: 2px; left: 0; height: 24px; box-sizing: border-box; border-radius: var(--radius-pill);
  background: var(--surface-card); border: 1px solid var(--border-subtle); box-shadow: var(--shadow-xs); }
.wm-segmented-segment { position: relative; display: inline-flex; align-items: center; justify-content: center; gap: 5px; min-width: 0;
  height: 24px; padding: 0 10px 0 8px; border: none; border-radius: var(--radius-pill); background: transparent; outline: none;
  color: var(--text-tertiary); font-family: inherit; font-size: 13px; font-weight: 400; line-height: 18px; cursor: pointer; }
.wm-segmented-segment svg { flex: none; }
.wm-segmented-word { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.wm-segmented-segment:hover { background: var(--surface-hover); color: var(--text-secondary); }
.wm-segmented-segment[aria-checked="true"] { color: var(--text-primary); }
.wm-segmented-segment[aria-checked="true"]:hover { background: transparent; }
.wm-segmented-segment[aria-checked="true"] svg { color: var(--text-link); }
.wm-segmented-segment:focus-visible { box-shadow: var(--focus-ring); }
`;

export default SegmentedControl;
