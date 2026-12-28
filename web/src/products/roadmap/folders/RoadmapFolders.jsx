import React, { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { readNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import { DeleteFolder } from './DeleteFolder.jsx';
import { FOLDER_REASONS } from './FolderActs.js';
import { FolderGuide } from './FolderGuide.jsx';
import { FolderMenu } from './FolderMenu.jsx';
import { FolderNameField } from './FolderNameField.jsx';
import { FolderNameForm } from './FolderNameForm.jsx';
import { FolderSection } from './FolderSection.jsx';
import { FoldedFolders } from './FoldedFolders.js';
import { RoadmapRow } from './RoadmapRow.jsx';
import { folderInView } from './folderVisit.js';
import './folders.css';

const headOf = (folder) => `[data-folder="${CSS.escape(folder)}"] .st-folder-fold`;
const moreOf = (folder) => `[data-folder="${CSS.escape(folder)}"] .st-folder-more`;
const moveOf = (roadmap) => `[data-roadmap="${CSS.escape(roadmap)}"] .st-roadmaps-move`;
const NEW_FOLDER = '.st-roadmaps-new';

// The person's roadmaps by folder, folders by name and then those in none, under a No folder label where a folder stands
// (`groups`, as `ReplicaReading.groupedList` reads them), and what is done to one from here: folding it, which this device
// keeps, its ⋯, its name, its guide, the question before it goes with its roadmaps, and moving a row into another. `land`
// shows what an act changed (`useLanding`).
export function RoadmapFolders({ groups, acts, phone, landing, land, onNewFolder }) {
  const { folders, loose } = groups;
  const [store] = useState(() => new FoldedFolders());
  const [folded, setFolded] = useState(() => store.load());
  const [renaming, setRenaming] = useState(null);
  const [asking, setAsking] = useState(null);
  const [guiding, setGuiding] = useState(null);
  const guideEntry = useRef(null);
  const asked = folders.find((folder) => folder.id === asking) ?? null;
  const guided = folders.find((folder) => folder.id === guiding?.folder) ?? null;
  const renamed = folders.find((folder) => folder.id === renaming) ?? null;

  // The folder a guide's name led here for.
  useEffect(() => {
    const folder = folderInView(readNavigation().state);
    if (folder !== null) land({ folder, focus: [headOf(folder)] });
  }, []);

  const fold = (folder) => {
    const next = new Set(folded);
    if (!next.delete(folder.id)) next.add(folder.id);
    if (next.has(folder.id)) track('roadmap_folder', { step: 'fold' });
    else track('roadmap_folder', { step: 'unfold' });
    setFolded(next);
    store.save(next, folders.map(({ id }) => id));
  };

  const rename = async (folder, name) => {
    const reason = await acts.rename(folder.id, name);
    if (reason !== null) acts.say(FOLDER_REASONS[reason] ?? FOLDER_REASONS.failed, { act: 'notice' });
  };

  const closeField = (folder, { refocus, kept }) => {
    flushSync(() => setRenaming(null));
    if (kept) land({ folder: folder.id });
    if (refocus) document.querySelector(headOf(folder.id))?.focus({ preventScroll: true });
  };

  const guide = (folder) => {
    track('roadmap_folder', { step: 'guide_open', door: 'page' });
    guideEntry.current = document.querySelector(moreOf(folder.id));
    flushSync(() => setGuiding({ folder: folder.id, keyboard: document.activeElement?.matches(':focus-visible') ?? false }));
  };

  const ungroup = async (folder) => {
    if (await acts.ungroup(folder)) land({ mark: 'flashed', roadmaps: folder.roadmaps.map(({ id }) => id), focus: [NEW_FOLDER] });
  };

  const remove = async (folder, openers) => {
    if (await acts.delete(folder, openers)) land({ focus: [NEW_FOLDER] });
  };

  const ask = (folder) => {
    if (folder.roadmaps.length === 0) return remove(folder);
    acts.asked(folder);
    setAsking(folder.id);
  };

  const move = async (roadmap, to) => {
    if (await acts.move({ roadmap: roadmap.id, to, door: 'row' })) {
      land({ mark: 'arrived', roadmaps: [roadmap.id], focus: [moveOf(roadmap.id), ...(to ? [headOf(to.id)] : [])] });
    }
  };

  const nameProps = (folder) => ({ folder, named: (name) => acts.named(name), onTaken: () => track('roadmap_folder', { step: 'rename_taken', door: 'page' }) });
  const rowsOf = (roadmaps, folder) => roadmaps.map((roadmap) => (
    <RoadmapRow key={roadmap.id} roadmap={roadmap} folder={folder} folders={folders} phone={phone}
      mark={landing.roadmaps.includes(roadmap.id) ? landing.mark : null}
      onMove={(to) => move(roadmap, to)} onNewFolder={() => onNewFolder(roadmap.id)} />
  ));

  return (
    <div className="st-folders">
      {folders.map((folder) => (
        <FolderSection key={folder.id} folder={folder} folded={folded.has(folder.id)} flashed={landing.folder === folder.id}
          onFold={() => fold(folder)} onRename={phone ? null : () => setRenaming(folder.id)}
          field={!phone && renaming === folder.id && (
            <FolderNameField {...nameProps(folder)} onSave={(name) => rename(folder, name)} onClose={(how) => closeField(folder, how)} />
          )}
          menu={<FolderMenu folder={folder} phone={phone} onOpen={() => track('roadmap_folder', { step: 'menu', door: 'page' })}
            onRename={() => setRenaming(folder.id)} onGuide={() => guide(folder)} onUngroup={() => ungroup(folder)} onDelete={() => ask(folder)} />}>
          {rowsOf(folder.roadmaps, folder.id)}
        </FolderSection>
      ))}
      {loose.length > 0 && (
        <section className="st-folder" aria-labelledby={folders.length > 0 ? 'st-no-folder' : undefined}>
          {folders.length > 0 && (
            <h2 id="st-no-folder" className="st-folder-none">{t('roadmap.folder.none')} <span className="st-folder-count">{formatCount(loose.length)}</span></h2>
          )}
          <ul className="st-roadmaps-list">{rowsOf(loose, null)}</ul>
        </section>
      )}

      {phone && renamed && (
        <FolderNameForm phone {...nameProps(renamed)} title={t('roadmap.folder.rename')} action={t('roadmap.common.save')}
          onSave={(name) => acts.rename(renamed.id, name)} onClose={() => setRenaming(null)} />
      )}
      {asked && <FolderQuestion folder={asked} acts={acts} phone={phone} onClose={() => setAsking(null)} onDelete={(openers) => remove(asked, openers)} />}
      {guided && <FolderGuide folder={guided} acts={acts} entry={guideEntry} keyboard={guiding.keyboard} phone={phone} onClose={() => setGuiding(null)} />}
    </div>
  );
}

function FolderQuestion({ folder, acts, phone, onClose, onDelete }) {
  const taking = acts.taking(folder);
  return (
    <DeleteFolder folder={folder} taking={taking} phone={phone}
      onKeep={() => {
        acts.kept(folder, taking.openers);
        onClose();
      }}
      onDelete={() => {
        onClose();
        onDelete(taking.openers);
      }} />
  );
}
