import React from 'react';
import { BookOpen, Ellipsis, Folder, FolderOutput, FolderPlus, Pencil, Trash2 } from 'lucide-react';
import { GUIDE, formatCount } from '../copy.js';
import { guideExcerpt, hasGuide } from '../guide/GuideDraft.js';
import { t } from '../i18n/index.js';
import { AdaptiveMenu } from './AdaptiveMenu.jsx';
import './folders.css';

// A folder's ⋯: its name, its guide, Ungroup, which only a folder with roadmaps offers, and Delete folder. `onGuide` hears
// whether a key chose it.
export function FolderMenu({ folder, phone, onOpen, onRename, onGuide, onUngroup, onDelete }) {
  const count = folder.roadmaps.length;
  const shown = formatCount(count);
  const written = hasGuide(folder.guide);
  const sections = [
    { id: 'folder', rows: [
      { id: 'rename', role: 'menuitem', label: t('roadmap.folder.rename'), icon: Pencil, run: onRename },
      { id: 'guide', role: 'menuitem', label: written ? t('roadmap.guide.edit') : GUIDE.add, detail: written ? guideExcerpt(folder.guide) : null, icon: BookOpen, run: onGuide },
      ...(count > 0 ? [{ id: 'ungroup', role: 'menuitem', label: t('roadmap.folder.ungroup'), detail: t('roadmap.folder.ungroupDetail', { count, shown }), icon: FolderOutput, run: onUngroup }] : []),
    ] },
    { id: 'delete', rows: [
      { id: 'delete', role: 'menuitem', label: t('roadmap.folder.delete'), detail: count > 0 ? t('roadmap.folder.deleteDetail', { count, shown }) : null, icon: Trash2, tone: 'danger', run: onDelete },
    ] },
  ];
  return (
    <AdaptiveMenu phone={phone} label={t('roadmap.folder.actions')} title={<>{folder.name} <span className="st-folder-count">{shown}</span></>} icon={Folder}
      sections={sections} onOpen={onOpen} opener={({ open, ...wiring }) => (
        <button type="button" className={`st-folder-more${open ? ' is-open' : ''}`} aria-label={t('roadmap.folder.actions')} {...wiring}>
          <Ellipsis size={phone ? 20 : 16} aria-hidden />
        </button>
      )} />
  );
}

// Where a roadmap can be filed, as every Move to folder lists it, a row's menu, a phone's sheet or a page of the head's ⋯:
// the folders by name, No folder, and New folder. The place it is in, `current` (null for no folder), is the checked one,
// and choosing it changes nothing; any other moves the roadmap at once and closes the menu.
export function moveSections({ folders, current, heading = null, onMove, onNew }) {
  const place = ({ id, to, label, icon }) => ({
    id, role: 'menuitemradio', closes: true, checked: (to?.id ?? null) === current, label, icon,
    run: () => { if ((to?.id ?? null) !== current) onMove(to); },
  });
  const places = [
    { id: 'folders', rows: folders.map(({ id, name }) => place({ id, to: { id, name }, label: name, icon: Folder })) },
    { id: 'none', rows: [place({ id: 'none', to: null, label: t('roadmap.folder.none'), icon: FolderOutput })] },
    { id: 'new', rows: [{ id: 'new', role: 'menuitem', label: t('roadmap.folder.new'), icon: FolderPlus, run: onNew }] },
  ].filter(({ rows }) => rows.length > 0);
  return places.map((section, index) => (index === 0 && heading ? { ...section, heading } : section));
}
