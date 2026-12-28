import { useCallback, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { t } from '../i18n/index.js';
import { FolderActs } from './FolderActs.js';
import { moveSections } from './moveSections.js';

// The open roadmap's folder, for its owner, where the roadmap is a root (`movable`): `head`, Move to folder for the head's
// ⋯ from 744px, which says where the roadmap is and opens the places in the menu's own list; `row`, the phone's Folder row,
// which opens the same places as a sheet; and `standing`, what stands over the room meanwhile (`RoomFolders.jsx`). `filed`
// is the person's folders and the one the roadmap is in (`ReplicaRoadmap.filed`), and the acts go through `replicaRef`.
export function useRoomFolders({ treeId, title, movable, phone, filed, replicaRef, showToast }) {
  const [acts] = useState(() => new FolderActs({ reading: () => replicaRef.current, say: showToast }));
  const [layer, setLayer] = useState(null);
  const opener = useRef(null);
  const door = phone ? 'sheet' : 'more';

  const sections = useMemo(() => (movable && filed ? moveSections({
    folders: filed.folders, current: filed.folder,
    onMove: (to) => acts.move({ roadmap: treeId, to, door }),
    onNew: () => setLayer('new'),
  }) : null), [movable, filed, acts, treeId, door]);
  const place = filed?.folders.find(({ id }) => id === filed.folder)?.name ?? null;

  const head = useMemo(() => (sections && !phone ? {
    detail: place ?? t('roadmap.folder.none'),
    page: sections.flatMap(({ rows }, index) => rows.map(({ id, label, icon, checked }, at) => ({ id, label, icon, checked, startsGroup: index > 0 && at === 0 }))),
  } : null), [sections, phone, place]);
  const choose = useCallback((id) => sections?.flatMap(({ rows }) => rows).find((row) => row.id === id)?.run(), [sections]);

  const open = useCallback(() => {
    opener.current = document.activeElement;
    setLayer('move');
  }, []);
  const close = useCallback(() => {
    flushSync(() => setLayer(null));
    opener.current?.focus({ preventScroll: true });
  }, []);

  return {
    head, choose,
    row: sections && phone ? { place, open } : null,
    standing: sections && layer ? {
      layer, title, phone, sections, close,
      named: (name) => acts.named(name),
      create: async (name) => (await acts.create({ name, roadmap: treeId, door })).reason,
      done: () => setLayer(null),
    } : null,
  };
}
