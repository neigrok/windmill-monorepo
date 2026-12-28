import React from 'react';
import { Sheet } from '../board/BoardControls.jsx';
import { MenuList } from '../RoomMenu.jsx';
import './folders.css';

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
