import React from 'react';
import { keyMark } from '../core/keyMark.js';

// `keys`, a shortcut as `aria-keyshortcuts` writes it, is named after the words as the Menu marks it on a row. It shows
// under a hovering pointer and on a keyboard's focus (`:focus-visible`), and hides as either leaves; Escape hides it, and
// that Escape goes no further. `disabled` keeps it aside, as while what its control opened stands; `open` takes it over,
// Escape included.
export function Tooltip({ children, label, keys = null, side = 'top', disabled = false, open, align = 'center' }) {
  const [show, setShow] = React.useState(false);
  const visible = open ?? show;
  const position = align === 'end' ? { right: 0 } : { left: '50%', transform: 'translateX(-50%)' };
  const pos = {
    top: { bottom: '100%', ...position, marginBottom: 8 },
    bottom: { top: '100%', ...position, marginTop: 8 },
  }[side] || {};
  return (
    <span
      style={{ position: 'relative', display: 'inline-flex' }}
      onMouseEnter={() => setShow(true)}
      onMouseLeave={() => setShow(false)}
      onFocus={(event) => { if (event.target.matches(':focus-visible')) setShow(true); }}
      onBlur={() => setShow(false)}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || open !== undefined || !show || disabled) return;
        event.stopPropagation();
        setShow(false);
      }}
    >
      {children}
      {visible && !disabled && (
        <span
          role={open === undefined ? undefined : 'tooltip'}
          style={{
            position: 'absolute',
            ...pos,
            padding: '6px 10px',
            background: 'var(--surface-inverse)',
            color: 'var(--neutral-0)',
            fontFamily: 'var(--font-text)',
            fontSize: 'var(--text-xs)',
            fontWeight: 600,
            borderRadius: 'var(--radius-mark)',
            whiteSpace: 'nowrap',
            boxShadow: 'var(--shadow-md)',
            animation: 'wm-fade-in-up var(--duration-fast) var(--ease-soft)',
            zIndex: 20,
          }}
        >
          {label}
          {keys && <kbd aria-hidden="true" style={{ marginLeft: 8, font: 'inherit', opacity: 0.7 }}>{keyMark(keys)}</kbd>}
        </span>
      )}
    </span>
  );
}
