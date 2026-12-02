import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { keyMark } from './keyMark.js';

// An overflow menu: one opener and the short list of acts it holds. The opener is ⋯ unless `trigger` draws its words, as a
// heading that is also a menu does, or `opener` draws the whole button from the wiring the menu hands it and whether the
// list is `open`, as a head draws its ⋯ like its other icons. `label` names the opener for a screen reader; each item is
// `{ label, run }`, keyed by its `id` where labels can repeat, with an `icon` before its words, `tone: 'danger'` for a
// destructive act, `keys` as `aria-keyshortcuts` writes the shortcut ('A', '?', 'Meta+K'), drawn as a key mark at the
// row's end with its modifiers as symbols, and `startsGroup` for a hairline above it unless it is first. It closes on the
// act, on Escape, and on a pointer landing anywhere outside it, so a menu can never be left open behind the screen that
// opened it. An act runs with the list closed and focus on the opener, so what the act opens returns focus there, and an
// act that moves focus moves it from there. From the keyboard it is a menu button: opened by Enter, Space or ArrowDown it
// starts on its first row (ArrowUp, its last), the arrows go round the rows, Home and End reach the ends, Escape closes it
// back to the opener, and Tab or Shift+Tab closes it and moves on from the opener. `onOpen` hears each opening of the
// list. Styled by `.wm-menu-*` in styles/global.css off the shared roles, so it resolves into any room.

export function Menu({ label, items, trigger = null, opener = null, onOpen = null }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  // The row a keyboard opening starts on, 'first' or 'last'; a pointer's opening leaves focus on the opener.
  const start = useRef(null);
  const openerOf = () => box.current?.querySelector('[aria-haspopup="menu"]');
  const rowsOf = () => [...(box.current?.querySelectorAll('[role="menuitem"]') ?? [])];
  const closeToOpener = () => {
    flushSync(() => setOpen(false));
    openerOf()?.focus();
  };

  useLayoutEffect(() => {
    if (!open || !start.current) return;
    const rows = rowsOf();
    (start.current === 'last' ? rows.at(-1) : rows[0])?.focus();
    start.current = null;
  }, [open]);

  useEffect(() => {
    if (!open) return undefined;
    const away = (event) => { if (!box.current?.contains(event.target)) setOpen(false); };
    const key = (event) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      if (box.current?.contains(document.activeElement)) closeToOpener();
      else setOpen(false);
    };
    window.addEventListener('pointerdown', away);
    document.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', away);
      document.removeEventListener('keydown', key);
    };
  }, [open]);

  const choose = (item) => {
    closeToOpener();
    item.run();
  };

  // Tab leaves from the opener once the list is gone, so the browser moves on past the menu, either way.
  const walk = (event) => {
    const rows = rowsOf();
    const at = rows.indexOf(document.activeElement);
    const to = { ArrowDown: (at + 1) % rows.length, ArrowUp: (at - 1 + rows.length) % rows.length, Home: 0, End: rows.length - 1 }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      rows[to]?.focus();
      return;
    }
    if (event.key === 'Tab') closeToOpener();
  };

  const wiring = {
    'aria-label': label, 'aria-haspopup': 'menu', 'aria-expanded': open,
    onClick: (event) => {
      if (!open && event.detail === 0) start.current = 'first';
      if (!open) onOpen?.();
      setOpen(!open);
    },
    onKeyDown: (event) => {
      if (open || (event.key !== 'ArrowDown' && event.key !== 'ArrowUp')) return;
      event.preventDefault();
      start.current = event.key === 'ArrowUp' ? 'last' : 'first';
      onOpen?.();
      setOpen(true);
    },
  };
  return (
    <span className="wm-menu" ref={box}>
      {opener ? opener({ ...wiring, open }) : (
        <button type="button" className={trigger ? 'wm-menu-open is-labelled' : 'wm-menu-open'} {...wiring}>
          {trigger ?? '⋯'}
        </button>
      )}
      {open && (
        <span className="wm-menu-list" role="menu" onKeyDown={walk}>
          {items.map((item, index) => (
            <React.Fragment key={item.id ?? item.label}>
              {item.startsGroup && index > 0 && <span className="wm-menu-separator" role="separator" />}
              <button
                type="button"
                role="menuitem"
                className={item.tone === 'danger' ? 'wm-menu-item is-danger' : 'wm-menu-item'}
                aria-keyshortcuts={item.keys || undefined}
                onClick={() => choose(item)}
              >
                {item.icon ?? null}
                {item.label}
                {item.keys ? <kbd className="wm-menu-key" aria-hidden="true">{keyMark(item.keys)}</kbd> : null}
              </button>
            </React.Fragment>
          ))}
        </span>
      )}
    </span>
  );
}
