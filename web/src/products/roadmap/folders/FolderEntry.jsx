import React from 'react';
import { ChevronRight, Folder } from 'lucide-react';
import { t } from '../i18n/index.js';
import './folders.css';

// The phone's Roadmap sheet's Folder row: the folder the open roadmap is in, `place`, and the way to move it.
export function FolderEntry({ place, onOpen }) {
  return (
    <button type="button" className="st-folder-entry" aria-haspopup="dialog" onClick={onOpen}>
      <Folder size={20} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
      <span>{t('roadmap.folder.row')}</span>
      <span className="st-folder-entry-place">{place ?? t('roadmap.folder.rowNone')}</span>
      <ChevronRight size={20} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
    </button>
  );
}
