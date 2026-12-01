import React, { useEffect, useRef, useState } from 'react';

// An overflow menu: one opener and the short list of acts it holds. The opener is ⋯ unless `trigger` draws its words, as a
// heading that is also a menu does, or `opener` draws the whole button from the wiring the menu hands it and whether the
// list is `open`, as a head draws its ⋯ like its other icons. `label` names the opener for a screen reader; each item is
// `{ label, run }`, keyed by its `id` where labels can repeat, with an `icon` before its words, `tone: 'danger'` for a
// destructive act, `keys` as `aria-keyshortcuts` writes the shortcut ('A', '?', 'Meta+K'), drawn as a key mark at the
// row's end with its modifiers as symbols, and `startsGroup` for a hairline above it unless it is first. It closes on the
// act, on Escape, and on a pointer landing anywhere outside it, so a menu can never be left open behind the screen that
// opened it; when an act leaves focus nowhere, focus returns to the opener. Styled by `.wm-menu-*` in styles/global.css
// off the shared roles, so it resolves into any room.
const KEY_MARKS = { Meta: '⌘', Control: '⌃', Alt: '⌥', Shift: '⇧' };

export function Menu({ label, items, trigger = null, opener = null }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  const returning = useRef(false);

  useEffect(() => {
    if (!open) return undefined;
    const away = (event) => { if (!box.current?.contains(event.target)) setOpen(false); };
    const key = (event) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
    };
    window.addEventListener('pointerdown', away);
    document.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', away);
      document.removeEventListener('keydown', key);
    };
  }, [open]);

  useEffect(() => {
    if (open || !returning.current) return;
    returning.current = false;
    const held = document.activeElement;
    if (held && held !== document.body && held.isConnected) return;
    box.current?.querySelector('[aria-haspopup="menu"]')?.focus();
  }, [open]);

  const wiring = { 'aria-label': label, 'aria-haspopup': 'menu', 'aria-expanded': open, onClick: () => setOpen((held) => !held) };
  return (
    <span className="wm-menu" ref={box}>
      {opener ? opener({ ...wiring, open }) : (
        <button type="button" className={trigger ? 'wm-menu-open is-labelled' : 'wm-menu-open'} {...wiring}>
          {trigger ?? '⋯'}
        </button>
      )}
      {open && (
        <span className="wm-menu-list" role="menu">
          {items.map((item, index) => (
            <React.Fragment key={item.id ?? item.label}>
              {item.startsGroup && index > 0 && <span className="wm-menu-separator" role="separator" />}
              <button
                type="button"
                role="menuitem"
                className={item.tone === 'danger' ? 'wm-menu-item is-danger' : 'wm-menu-item'}
                aria-keyshortcuts={item.keys || undefined}
                onClick={() => { returning.current = true; setOpen(false); item.run(); }}
              >
                {item.icon ?? null}
                {item.label}
                {item.keys ? <kbd className="wm-menu-key" aria-hidden="true">{item.keys.split('+').map((key) => KEY_MARKS[key] ?? key).join('')}</kbd> : null}
              </button>
            </React.Fragment>
          ))}
        </span>
      )}
    </span>
  );
}
