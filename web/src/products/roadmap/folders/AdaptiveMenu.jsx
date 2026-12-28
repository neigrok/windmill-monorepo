import React, { useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { RoomMenu } from '../RoomMenu.jsx';
import { MenuSheet } from './MenuSheet.jsx';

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
