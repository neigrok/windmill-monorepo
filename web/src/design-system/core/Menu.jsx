import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { ArrowLeft, Check } from 'lucide-react';
import { keyMark } from './keyMark.js';

// An overflow menu: one opener and the short list of acts it holds. The opener is ⋯ unless `trigger` draws its words, as a
// heading that is also a menu does, or `opener` draws the whole button from the wiring the menu hands it and whether the
// list is `open`, as a head draws its ⋯ like its other icons. `label` names the opener for a screen reader; each item is
// `{ label, run }`, keyed by its `id` where labels can repeat, with an `icon` before its words, `tone: 'danger'` for a
// destructive act, `keys` as `aria-keyshortcuts` writes the shortcut ('A', '?', 'Meta+K'), drawn as a key mark at the
// row's end with its modifiers as symbols, a quiet `detail` line under its words, and `startsGroup` for a hairline above it
// unless it is first. An item with a `page` of items of its own opens them in place of the list, under a row that leads
// back, as ← and Escape do; a page's item that says whether it is `checked` is one choice of several. The menu closes on the
// act, on Escape, and on a pointer landing anywhere outside it, so a menu can never be left open behind the screen that
// opened it. An act runs with the list closed and focus on the opener, so what the act opens returns focus there, and an
// act that moves focus moves it from there. From the keyboard it is a menu button: opened by Enter, Space or ArrowDown it
// starts on its first row (ArrowUp, its last), the arrows go round the rows, Home and End reach the ends, Escape closes it
// back to the opener, and Tab or Shift+Tab closes it and moves on from the opener. `onOpen` hears each opening of the
// list. Styled by `.wm-menu-*` in styles/global.css off the shared roles, so it resolves into any room.

const ROWS = '[role="menuitem"], [role="menuitemradio"]';

export function Menu({ label, items, trigger = null, opener = null, onOpen = null }) {
  const [open, setOpen] = useState(false);
  const [pageId, setPageId] = useState(null);
  const page = open ? items.find((item) => item.id === pageId && item.page) : undefined;
  const back = page && { id: 'back', label: page.label, icon: <ArrowLeft size={16} aria-hidden="true" /> };
  const shown = page ? [back, ...page.page] : items;
  const box = useRef(null);
  // The row a keyboard opening starts on, 'first' or 'last', and the one a page opens or closes on, `chosen` or the item's
  // id; a pointer's opening leaves focus on the opener.
  const start = useRef(null);
  const openerOf = () => box.current?.querySelector('[aria-haspopup="menu"]');
  const rowsOf = () => [...(box.current?.querySelectorAll(ROWS) ?? [])];
  const toggle = (next) => {
    setPageId(null);
    setOpen(next);
  };
  const turnTo = (id) => {
    start.current = id === null ? { id: page.id } : 'chosen';
    setPageId(id);
  };
  const closeToOpener = () => {
    flushSync(() => setOpen(false));
    openerOf()?.focus();
  };

  useLayoutEffect(() => {
    if (!open || !start.current) return;
    const rows = rowsOf();
    const at = {
      last: () => rows.at(-1),
      first: () => rows[0],
      chosen: () => rows.find((row) => row.getAttribute('aria-checked') === 'true') ?? rows[1],
    }[start.current] ?? (() => rows[items.findIndex((item) => item.id === start.current.id)]);
    at()?.focus();
    start.current = null;
  }, [open, pageId]);

  useEffect(() => {
    if (!open) return undefined;
    const away = (event) => { if (!box.current?.contains(event.target)) setOpen(false); };
    const key = (event) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      if (page) turnTo(null);
      else if (box.current?.contains(document.activeElement)) closeToOpener();
      else setOpen(false);
    };
    window.addEventListener('pointerdown', away);
    document.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', away);
      document.removeEventListener('keydown', key);
    };
  }, [open, page?.id]);

  const choose = (item) => {
    if (item === back) return turnTo(null);
    if (item.page) return turnTo(item.id);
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
    if (event.key === 'ArrowLeft' && page) {
      event.preventDefault();
      turnTo(null);
      return;
    }
    if (event.key === 'Tab') closeToOpener();
  };

  const wiring = {
    'aria-label': label, 'aria-haspopup': 'menu', 'aria-expanded': open,
    onClick: (event) => {
      if (!open && event.detail === 0) start.current = 'first';
      if (!open) onOpen?.();
      toggle(!open);
    },
    onKeyDown: (event) => {
      if (open || (event.key !== 'ArrowDown' && event.key !== 'ArrowUp')) return;
      event.preventDefault();
      start.current = event.key === 'ArrowUp' ? 'last' : 'first';
      onOpen?.();
      toggle(true);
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
        <span className="wm-menu-list" role="menu" aria-label={page?.label} onKeyDown={walk}>
          {shown.map((item, index) => (
            <React.Fragment key={item.id ?? item.label}>
              {(item.startsGroup || (page && index === 1)) && index > 0 && <span className="wm-menu-separator" role="separator" />}
              <button
                type="button"
                role={item.checked === undefined ? 'menuitem' : 'menuitemradio'}
                aria-checked={item.checked}
                aria-haspopup={item.page ? 'menu' : undefined}
                className={`wm-menu-item${item.tone === 'danger' ? ' is-danger' : ''}${item === back ? ' is-back' : ''}`}
                aria-keyshortcuts={item.keys || undefined}
                onClick={() => choose(item)}
              >
                {item.icon ?? null}
                {item.detail || page ? (
                  <span className="wm-menu-words">
                    {item.label}
                    {item.detail && <span className="wm-menu-detail">{item.detail}</span>}
                  </span>
                ) : item.label}
                {item.keys ? <kbd className="wm-menu-key" aria-hidden="true">{keyMark(item.keys)}</kbd>
                  : item.checked ? <Check className="wm-menu-check" size={16} strokeWidth={2} aria-hidden="true" /> : null}
              </button>
            </React.Fragment>
          ))}
        </span>
      )}
    </span>
  );
}
