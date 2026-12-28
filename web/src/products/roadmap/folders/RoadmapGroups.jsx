// The person's roadmaps by folder, as the title menu and the phone's sheet list them: the groups a list's rows make, and the
// words over each.

import React from 'react';
import { Folder, FolderOutput } from 'lucide-react';
import { compareText } from '../../../platform/domain-kit/entities.js';
import { t } from '../i18n/index.js';
import './folders.css';

// A list's rows, `{ tree }` each, in groups, one a folder and one for no folder (`folder` null), each keeping the rows'
// order. The group of the first row, the open roadmap's, leads; the others follow as the person's folders are listed, by
// name, and no folder last. Null where no row is in a folder, as a list with no folders has no groups.
export function roadmapGroups(rows) {
  if (!rows.some(({ tree }) => tree.folder)) return null;
  const groups = new Map();
  for (const row of rows) {
    const folder = row.tree.folder ?? null;
    if (!groups.has(folder?.id)) groups.set(folder?.id, { folder, rows: [] });
    groups.get(folder?.id).rows.push(row);
  }

  const [leading, ...others] = groups.values();
  const byName = others.filter(({ folder }) => folder !== null)
    .sort((a, b) => compareText(a.folder.name, b.folder.name) || compareText(a.folder.id, b.folder.id));
  return [leading, ...byName, ...others.filter(({ folder }) => folder === null)];
}

export function FolderLabel({ id, folder }) {
  const Glyph = folder ? Folder : FolderOutput;
  return (
    <div id={id} className="st-folder-label">
      <Glyph size={14} strokeWidth={1.67} absoluteStrokeWidth aria-hidden />
      <span>{folder ? folder.name : t('roadmap.folder.none')}</span>
    </div>
  );
}
