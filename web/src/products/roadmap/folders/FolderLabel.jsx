import React from 'react';
import { Folder, FolderOutput } from 'lucide-react';
import { t } from '../i18n/index.js';
import './folders.css';

// The words over one folder's roadmaps where the person's roadmaps are listed in groups; none is No folder.
export function FolderLabel({ id, folder }) {
  const Glyph = folder ? Folder : FolderOutput;
  return (
    <div id={id} className="st-folder-label">
      <Glyph size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
      <span>{folder ? folder.name : t('roadmap.folder.none')}</span>
    </div>
  );
}
