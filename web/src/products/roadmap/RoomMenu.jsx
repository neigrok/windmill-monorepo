// The room's menus: Display ⌄ on the row and Focus ⌄ on the camera, and the same rows inside a phone's sheet. A menu is
// its sections, each an optional heading over its rows; a row is an act (`menuitem`), one choice of several
// (`menuitemradio`) or a switch (`menuitemcheckbox`, a check or a switch `mark`), with an optional `icon` or kind dot
// (`hue`), a detail line, the danger `tone` and the key that reaches it (`keys`, as `aria-keyshortcuts` writes it). The
// keyboard is the design system's Menu's: opened by Enter, Space or ArrowDown it starts on its first row (ArrowUp, its
// last), the arrows go round the rows, Home and End reach the ends, Escape closes it back to the opener, and Tab closes
// it and moves on from the opener. A pointer's opening puts focus on the opener, so the arrows enter the list; a press
// or focus landing outside closes it where it landed, and a press inside moves no focus, in every browser alike. A
// heading is its group's name alone. A choice or a switch keeps the menu open on what it changed, but for a choice that
// `closes` it; an act runs with the menu closed and focus on the opener. `onOpen` hears each opening, and `onClose`
// each closing that took no act: Escape, Tab, a press or focus outside, the opener pressed again, or the menu leaving
// the page. The popover grows to the window's edge, and a list taller than that scrolls, fading the edge it hides rows
// behind and keeping the keyboard's row clear of the fade.

import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Check } from 'lucide-react';
import { keyMark } from '../../design-system/core/keyMark.js';
import { KIND_CSS } from './theme.js';
import './roomMenu.css';

const ROWS = '[role="menuitem"], [role="menuitemradio"], [role="menuitemcheckbox"]';
const WINDOW_EDGE = 12;
const FEWEST_PX = 120;

// Focus a row. In a list that scrolls, scroll that list alone until the row stands clear of its scroll padding, the fade,
// and all the way to an end the row stands within that padding of, its heading with it; a list that does not scroll, as a
// sheet holds it, leaves the scrolling to the browser.
function reach(row) {
  if (!row) return;
  const list = row.closest('[role="menu"]');
  if (list.scrollHeight <= list.clientHeight) {
    row.focus();
    return;
  }
  row.focus({ preventScroll: true });
  const clear = parseFloat(getComputedStyle(list).scrollPaddingTop);
  const rowBox = row.getBoundingClientRect();
  const listBox = list.getBoundingClientRect();
  const last = list.scrollHeight - list.clientHeight;
  let top = list.scrollTop;
  if (rowBox.top < listBox.top + clear) top -= listBox.top + clear - rowBox.top;
  else if (rowBox.bottom > listBox.bottom - clear) top += rowBox.bottom - (listBox.bottom - clear);
  list.scrollTop = top < clear ? 0 : top > last - clear ? last : top;
}

export function RoomMenu({ label, sections, opener, place = 'below', onOpen = null, onClose = null, className = '' }) {
  const [open, setOpen] = useState(false);
  const [room, setRoom] = useState(null);
  const box = useRef(null);
  const popover = useRef(null);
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
    if (!open) return undefined;
    const fit = () => {
      const edge = popover.current.getBoundingClientRect();
      setRoom(Math.max(FEWEST_PX, Math.floor(place === 'above' ? edge.bottom - WINDOW_EDGE : window.innerHeight - edge.top - WINDOW_EDGE)));
    };
    fit();
    window.addEventListener('resize', fit);
    return () => window.removeEventListener('resize', fit);
  }, [open, place]);

  useLayoutEffect(() => {
    if (!open || !start.current || room === null) return;
    const rows = rowsOf();
    reach(start.current === 'last' ? rows.at(-1) : rows[0]);
    start.current = null;
  }, [open, room]);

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
      if (open) reach(rowsOf()[event.key === 'ArrowUp' ? rowsOf().length - 1 : 0]);
      else openAt(event.key === 'ArrowUp' ? 'last' : 'first');
    },
  };
  return (
    <span ref={box} className={`st-room-menu st-room-menu--${place}${className ? ` ${className}` : ''}`}>
      {opener({ ...wiring, open })}
      {open && (
        <div ref={popover} className="st-room-menu-popover" style={room === null ? undefined : { maxHeight: room }}>
          <MenuList label={label} sections={sections} beforeAct={closeToOpener} onTab={dismissToOpener} />
        </div>
      )}
    </span>
  );
}

// The rows alone: a menu's list, as the popover drops it or a sheet holds it. `beforeAct` runs before an act's own run.
// `data-hides` names the edges a list taller than its room hides rows behind.
export function MenuList({ label, sections, className = '', beforeAct = null, onTab = null }) {
  const list = useRef(null);
  const ids = useId();
  const [hides, setHides] = useState('');
  const look = () => {
    const { scrollTop, clientHeight, scrollHeight } = list.current;
    setHides([scrollTop > 0 && 'above', scrollTop + clientHeight < scrollHeight - 1 && 'below'].filter(Boolean).join(' '));
  };
  useLayoutEffect(look);
  const walk = (event) => {
    const rows = [...list.current.querySelectorAll(ROWS)];
    const at = rows.indexOf(document.activeElement);
    const to = { ArrowDown: (at + 1) % rows.length, ArrowUp: (at - 1 + rows.length) % rows.length, Home: 0, End: rows.length - 1 }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      reach(rows[to]);
      return;
    }
    if (event.key === 'Tab') onTab?.();
  };
  const press = (row) => {
    if (row.role === 'menuitem' || row.closes) beforeAct?.();
    row.run();
  };
  return (
    <div ref={list} className={`st-room-menu-list${className ? ` ${className}` : ''}`} role="menu" aria-label={label} onKeyDown={walk}
      data-hides={hides || undefined} onScroll={look} onMouseDown={(event) => event.preventDefault()}>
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
      className={`st-room-menu-row${row.tone === 'danger' ? ' is-danger' : ''}`}
      onClick={onPress}
    >
      {row.icon && <row.icon className="st-room-menu-icon" strokeWidth={1.67} absoluteStrokeWidth aria-hidden />}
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
