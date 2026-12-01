import React, { useEffect, useRef, useState } from 'react';

// A day shown as quiet words that open the browser's own date picker (Weigh in's day, Share log's range). The button
// carries the name and whatever its caller draws in it; the native field behind it holds the value, its bounds and the
// change. Where the browser cannot open its picker on request, the field itself takes the button's place, named and
// focused, for the keyboard or the phone to set. A field cleared to nothing changes no day: a day is always a day.
export function DateButton({ value, min = undefined, max = undefined, label, onChange, className = '', children }) {
  const field = useRef(null);
  const [native, setNative] = useState(false);
  useEffect(() => { if (native) field.current?.focus(); }, [native]);
  const open = () => {
    try { field.current.showPicker(); } catch { setNative(true); }
  };
  return (
    <span className={`gym-date-button${native ? ' is-native' : ''}${className ? ` ${className}` : ''}`}>
      {!native && <button type="button" aria-label={label} onClick={open}>{children}</button>}
      <input ref={field} className="gym-date-button-field" type="date" value={value} min={min} max={max}
        tabIndex={native ? 0 : -1} aria-hidden={native ? undefined : 'true'} aria-label={native ? label : undefined}
        onChange={(event) => { if (event.target.value) onChange(event.target.value); }} />
    </span>
  );
}
