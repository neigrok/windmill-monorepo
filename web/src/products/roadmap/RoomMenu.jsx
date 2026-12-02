// The room's menus: Display ⌄ on the row and Focus ⌄ on the camera, and the same rows inside a phone's sheet. A menu is its
// sections, each an optional heading over its rows; a row is an act (`menuitem`), one choice of several (`menuitemradio`) or
// a switch (`menuitemcheckbox`, a check or a switch `mark`), with an optional kind dot (`hue`), a detail line and the key
// that reaches it (`keys`, as `aria-keyshortcuts` writes it). The keyboard is the design system's Menu's: opened by Enter,
// Space or ArrowDown it starts on its first row (ArrowUp, its last), the arrows go round the rows, Home and End reach the
// ends, Escape closes it back to the opener, and Tab closes it and moves on from the opener. A pointer's opening puts focus
// on the opener, so the arrows enter the list; a press or focus landing outside closes it where it landed, and a press
// inside moves no focus, in every browser alike. A heading is its group's name alone. A choice or a switch keeps the menu
// open on what it changed; an act runs with the menu closed and focus on the opener. `onOpen` hears each opening, and
// `onClose` each closing that took no act: Escape, Tab, a press or focus outside, the opener pressed again, or the menu
// leaving the page.

import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Check } from 'lucide-react';
import { keyMark } from '../../design-system/core/keyMark.js';
import { KIND_CSS } from './theme.js';
import './roomMenu.css';

const ROWS = '[role="menuitem"], [role="menuitemradio"], [role="menuitemcheckbox"]';

export function RoomMenu({ label, sections, opener, place = 'below', onOpen = null, onClose = null, className = '' }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  const start = useRef(null);
  const closing = useRef(onClose);
  closing.current = onClose;
  const openRef = useRef(open);
  openRef.current = open;
  const openerOf = () => box.current?.querySelector('[aria-haspopup="menu"]');
  const rowsOf = () => [...(box.current?.querySelectorAll(ROWS) ?? [])];
  const dismiss = () => {
    if (!openRef.current) return;
    openRef.current = false;
    setOpen(false);
    closing.current?.();
  };
  const closeToOpener = () => {
    flushSync(() => setOpen(false));
    openerOf()?.focus();
  };
  const dismissToOpener = () => {
    closeToOpener();
    closing.current?.();
  };
  const openAt = (row) => {
    start.current = row;
    onOpen?.();
    setOpen(true);
  };

  useLayoutEffect(() => {
    if (!open || !start.current) return;
    const rows = rowsOf();
    (start.current === 'last' ? rows.at(-1) : rows[0])?.focus();
    start.current = null;
  }, [open]);

  useEffect(() => () => { if (openRef.current) closing.current?.(); }, []);

  useEffect(() => {
    if (!open) return undefined;
    const away = (event) => { if (!box.current?.contains(event.target)) dismiss(); };
    const key = (event) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      dismissToOpener();
    };
    window.addEventListener('pointerdown', away);
    document.addEventListener('focusin', away);
    document.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', away);
      document.removeEventListener('focusin', away);
      document.removeEventListener('keydown', key);
    };
  }, [open]);

  const wiring = {
    'aria-haspopup': 'menu', 'aria-expanded': open,
    onClick: (event) => {
      if (open) {
        dismiss();
        return;
      }
      event.currentTarget.focus({ preventScroll: true });
      openAt(event.detail === 0 ? 'first' : null);
    },
    onKeyDown: (event) => {
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      event.preventDefault();
      if (open) rowsOf()[event.key === 'ArrowUp' ? rowsOf().length - 1 : 0]?.focus();
      else openAt(event.key === 'ArrowUp' ? 'last' : 'first');
    },
  };
  return (
    <span ref={box} className={`st-room-menu st-room-menu--${place}${className ? ` ${className}` : ''}`}>
      {opener({ ...wiring, open })}
      {open && (
        <MenuList label={label} sections={sections} className="st-room-menu-popover" beforeAct={closeToOpener}
          onTab={dismissToOpener} />
      )}
    </span>
  );
}

// The rows alone: a menu's list, as the popover drops it or a sheet holds it. `beforeAct` runs before an act's own run.
export function MenuList({ label, sections, className = '', beforeAct = null, onTab = null }) {
  const list = useRef(null);
  const ids = useId();
  const walk = (event) => {
    const rows = [...list.current.querySelectorAll(ROWS)];
    const at = rows.indexOf(document.activeElement);
    const to = { ArrowDown: (at + 1) % rows.length, ArrowUp: (at - 1 + rows.length) % rows.length, Home: 0, End: rows.length - 1 }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      rows[to]?.focus();
      return;
    }
    if (event.key === 'Tab') onTab?.();
  };
  const press = (row) => {
    if (row.role === 'menuitem') beforeAct?.();
    row.run();
  };
  return (
    <div ref={list} className={`st-room-menu-list${className ? ` ${className}` : ''}`} role="menu" aria-label={label} onKeyDown={walk}
      onMouseDown={(event) => event.preventDefault()}>
      {sections.map((section, index) => (
        <React.Fragment key={section.id}>
          {index > 0 && <div className="st-room-menu-separator" role="separator" />}
          {section.heading && <div id={`${ids}${section.id}`} className="st-room-menu-heading" aria-hidden="true">{section.heading}</div>}
          <div role="group" aria-labelledby={section.heading ? `${ids}${section.id}` : undefined} className="st-room-menu-group">
            {section.rows.map((row) => <MenuRow key={row.id} row={row} onPress={() => press(row)} />)}
          </div>
        </React.Fragment>
      ))}
    </div>
  );
}

function MenuRow({ row, onPress }) {
  const checkable = row.role !== 'menuitem';
  return (
    <button
      type="button"
      role={row.role}
      aria-checked={checkable ? row.checked : undefined}
      aria-keyshortcuts={row.keys || undefined}
      className="st-room-menu-row"
      onClick={onPress}
    >
      {row.hue && <span className="st-room-menu-dot" style={{ '--st-room-menu-dot': KIND_CSS[row.hue].base }} aria-hidden />}
      <span className="st-room-menu-text">
        <span className="st-room-menu-label">{row.label}</span>
        {row.detail && <span className="st-room-menu-detail">{row.detail}</span>}
      </span>
      {row.keys && <kbd className="st-room-menu-key" aria-hidden="true">{keyMark(row.keys)}</kbd>}
      {row.mark === 'switch' && <span className={`st-room-menu-switch${row.checked ? ' is-on' : ''}`} aria-hidden />}
      {checkable && row.mark !== 'switch' && row.checked && <Check className="st-room-menu-check" size={16} strokeWidth={2} aria-hidden />}
    </button>
  );
}
