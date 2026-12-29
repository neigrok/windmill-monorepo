// The open roadmap's folder in its room: what the head's ⋯ and the phone's sheet show of it, the row that opens its places,
// and what stands over the room while it is moved.

import React, { useCallback, useMemo, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { ChevronRight, Folder } from 'lucide-react';
import { t } from '../i18n/index.js';
import { MenuSheet } from './AdaptiveMenu.jsx';
import { FolderActs } from './FolderActs.js';
import { moveSections } from './FolderMenu.jsx';
import { FolderNameForm } from './FolderNameForm.jsx';
import './folders.css';

// The open roadmap's folder, for its owner, where the roadmap is a root (`movable`): `head`, Move to folder for the head's
// ⋯ from 744px, which says where the roadmap is and opens the places in the menu's own list; `row`, the phone's `FolderEntry`,
// which opens the same places as a sheet; `shelf`, the person's folders in the title menu, where one is made and a roadmap is
// carried to another; and `standing`, what stands over the room meanwhile (`RoomFolders`). `filed`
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
    detail: place === null ? t('roadmap.folder.none') : t('roadmap.folder.in', { folder: place }),
    page: sections.flatMap(({ rows }, index) => rows.map(({ id, label, icon, checked }, at) => ({ id, label, icon, checked, startsGroup: index > 0 && at === 0 }))),
  } : null), [sections, phone, place]);
  const choose = useCallback((id) => sections?.flatMap(({ rows }) => rows).find((row) => row.id === id)?.run(), [sections]);

  const listed = filed?.folders ?? null;
  const shelf = useMemo(() => (listed === null ? null : {
    folders: listed,
    holderOf: (name) => acts.holderOf(name),
    create: async (name) => {
      const { folder, reason } = await acts.create({ name, door: 'switcher' });
      if (reason !== null) acts.refuse(reason);
      return folder;
    },
    move: (roadmap, to) => acts.move({ roadmap, to, door: 'switcher' }),
  }), [listed, acts]);

  const open = useCallback(() => {
    opener.current = document.activeElement;
    setLayer('move');
  }, []);
  const close = useCallback(() => {
    flushSync(() => setLayer(null));
    opener.current?.focus({ preventScroll: true });
  }, []);

  return {
    head, choose, shelf,
    row: sections && phone ? { place, open } : null,
    standing: sections && layer ? {
      layer, title, phone, sections, close,
      holderOf: (name) => acts.holderOf(name),
      create: async (name) => (await acts.create({ name, roadmap: treeId, door })).reason,
      done: () => setLayer(null),
    } : null,
  };
}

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

// What stands over a room while its roadmap is filed (`useRoomFolders`): on a phone the places it can go, as a sheet, and
// everywhere the name of a folder made for it.
export function RoomFolders({ standing: { layer, title, phone, sections, close, holderOf, create, done } }) {
  if (layer === 'move') {
    return <MenuSheet title={t('roadmap.folder.move')} about={title} label={t('roadmap.folder.move')} sections={sections} onClose={close} />;
  }
  return <FolderNameForm phone={phone} title={t('roadmap.folder.new')} action={t('roadmap.folder.create')} holderOf={holderOf} onSave={create} onClose={done} />;
}
