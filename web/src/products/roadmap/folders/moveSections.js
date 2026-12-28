import { Folder, FolderOutput, FolderPlus } from 'lucide-react';
import { t } from '../i18n/index.js';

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
