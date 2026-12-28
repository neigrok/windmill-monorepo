import React from 'react';
import { t } from '../i18n/index.js';
import { FolderNameForm } from './FolderNameForm.jsx';
import { MenuSheet } from './MenuSheet.jsx';

// What stands over a room while its roadmap is filed (`useRoomFolders`): on a phone the places it can go, as a sheet, and
// everywhere the name of a folder made for it.
export function RoomFolders({ standing: { layer, title, phone, sections, close, named, create, done } }) {
  if (layer === 'move') {
    return <MenuSheet title={t('roadmap.folder.move')} about={title} label={t('roadmap.folder.move')} sections={sections} onClose={close} />;
  }
  return <FolderNameForm phone={phone} title={t('roadmap.folder.new')} action={t('roadmap.folder.create')} named={named} onSave={create} onClose={done} />;
}
