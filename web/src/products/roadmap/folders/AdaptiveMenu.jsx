import React, { useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Sheet } from '../board/BoardControls.jsx';
import { MenuList, RoomMenu } from '../RoomMenu.jsx';
import './folders.css';

// One control's menu: a popover under it from 744px, and on a phone a sheet that closes back to it. `opener` draws the
// control from the wiring it is handed and whether the menu stands `open`; `title`, `icon` and `about` head the sheet.
export function AdaptiveMenu({ phone, label, title, icon, about, sections, opener, onOpen = null }) {
  const [open, setOpen] = useState(false);
  const box = useRef(null);
  if (!phone) return <RoomMenu className="st-folder-menu" label={label} sections={sections} opener={opener} onOpen={onOpen} />;

  const close = () => {
    flushSync(() => setOpen(false));
    box.current?.querySelector('[aria-haspopup]')?.focus({ preventScroll: true });
  };
  const show = () => {
    onOpen?.();
    setOpen(true);
  };
  return (
    <span ref={box} className="st-folder-menu">
      {opener({ 'aria-haspopup': 'dialog', 'aria-expanded': open, onClick: show, open })}
      {open && <MenuSheet title={title} icon={icon} about={about} label={label} sections={sections} onClose={close} />}
    </span>
  );
}

// A menu's rows as a phone's sheet, under a title and a quiet line saying what they are about. An act or a choice closes
// the sheet and then runs.
export function MenuSheet({ title, icon: Glyph = null, about = null, label, sections, onClose }) {
  return (
    <Sheet host={document.body} variant="menu" className="st-folder-sheet" title={title} onClose={onClose}
      headingStart={Glyph && <Glyph className="st-folder-sheet-glyph" size={20} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />}>
      {about && <p className="st-folder-sheet-about">{about}</p>}
      <MenuList label={label} sections={sections} beforeAct={onClose} />
    </Sheet>
  );
}
