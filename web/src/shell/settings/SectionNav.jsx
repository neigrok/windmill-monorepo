// The settings page's sections as a way through it: a rail beside the page from 744px, and under it a menu docked at the
// thumb that names the section in view. Both lead with the way back, list the sections in the page's order with the one
// in view marked current, and keep Danger last, after a hairline. A section is `{ id, label, icon, danger }`.

import React, { useEffect, useId, useRef, useState } from 'react';
import { Check, ChevronDown, ChevronUp, List } from 'lucide-react';
import { BackLink } from '../account/AccountChrome.jsx';
import { t } from '../i18n/settings/index.js';

// A choice is the section's anchor followed by the page's own scroll, so a pressed link never leaves an address behind.
const follow = (onJump, id, door) => (event) => {
  if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  onJump(id, door);
};

export function SectionRail({ sections, current, onJump }) {
  const listed = sections.filter((section) => !section.danger);
  const danger = sections.find((section) => section.danger);
  const link = ({ id, label, icon: Icon, danger: isDanger }) => (
    <a key={id} href={`#${id}`} className={isDanger ? 'is-danger' : undefined} aria-current={id === current ? 'true' : undefined}
      onClick={follow(onJump, id, 'rail')}>
      <Icon size={16} aria-hidden="true" />{label}
    </a>
  );
  return (
    <nav className="wm-settings-rail" aria-label={t('shell.settings.sections')}>
      <div className="wm-settings-rail-back"><BackLink /></div>
      {listed.map(link)}
      {danger && <><hr className="wm-settings-rail-rule" />{link(danger)}</>}
    </nav>
  );
}

// A menu button: Enter, Space or a tap opens it upward on the section in view; the arrows go round its rows, Home and End
// reach the ends, and Escape, Tab or a tap outside closes it back to the button, so Escape never leaves the page from here.
export function JumpMenu({ sections, current, onJump }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  const listId = useId();
  const inView = sections.find((section) => section.id === current) ?? sections[0];
  const rows = () => [...(box.current?.querySelectorAll('[role="menuitem"]') ?? [])];
  const opener = () => box.current?.querySelector('[aria-haspopup="menu"]');
  const close = () => { setOpen(false); opener()?.focus(); };

  useEffect(() => {
    if (!open) return undefined;
    (box.current.querySelector('[role="menuitem"][aria-current="true"]') ?? rows()[0])?.focus();
    const away = (event) => { if (!box.current?.contains(event.target)) setOpen(false); };
    window.addEventListener('pointerdown', away);
    return () => window.removeEventListener('pointerdown', away);
  }, [open]);

  const keys = (event) => {
    if (!open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
      return;
    }
    if (event.key === 'Tab') { setOpen(false); return; }
    const all = rows();
    const at = all.indexOf(document.activeElement);
    const to = { ArrowDown: (at + 1) % all.length, ArrowUp: (at - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    all[to]?.focus();
  };
  const choose = (id) => {
    setOpen(false);
    onJump(id, 'menu');
  };
  const item = ({ id, label, icon: Icon, danger }) => (
    <a key={id} role="menuitem" href={`#${id}`} className={danger ? 'is-danger' : undefined} aria-current={id === current ? 'true' : undefined}
      onClick={follow(choose, id)}>
      <Icon size={16} aria-hidden="true" />{label}
      {id === current && <Check size={16} className="wm-settings-check" aria-hidden="true" />}
    </a>
  );
  const Chevron = open ? ChevronDown : ChevronUp;

  return (
    <div className="wm-settings-jump" ref={box} onKeyDown={keys}>
      {open && (
        <div id={listId} className="wm-settings-jump-list" role="menu" aria-label={t('shell.settings.sections')}>
          <BackLink role="menuitem" />
          <hr />
          {sections.filter((section) => !section.danger).map(item)}
          {sections.some((section) => section.danger) && <><hr />{item(sections.find((section) => section.danger))}</>}
        </div>
      )}
      <button type="button" aria-haspopup="menu" aria-expanded={open} aria-controls={open ? listId : undefined}
        onClick={() => setOpen(!open)}>
        <List size={16} aria-hidden="true" />{inView.label}<Chevron size={16} aria-hidden="true" />
      </button>
    </div>
  );
}
