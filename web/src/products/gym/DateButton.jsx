import React, { useRef } from 'react';

// A day shown as quiet words that open the browser's own date picker (Weigh in's day, Share log's range). The button
// carries the name and whatever its caller draws in it; the native field behind it holds the value, its bounds and the
// change. Where the browser has no picker to open on request, the press focuses the field, and a phone opens it there.
export function DateButton({ value, min = undefined, max = undefined, label, onChange, className = '', children }) {
  const field = useRef(null);
  const open = () => {
    try { field.current.showPicker(); } catch { field.current?.focus(); }
  };
  return (
    <span className={`gym-date-button${className ? ` ${className}` : ''}`}>
      <button type="button" aria-label={label} onClick={open}>{children}</button>
      <input ref={field} className="gym-date-button-field" type="date" tabIndex={-1} aria-hidden="true" value={value} min={min} max={max}
        onChange={(event) => onChange(event.target.value)} />
    </span>
  );
}
