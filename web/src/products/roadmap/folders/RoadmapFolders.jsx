import React, { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { readNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import { DeleteFolder } from './DeleteFolder.jsx';
import { FolderGuide } from './FolderGuide.jsx';
import { FolderMenu } from './FolderMenu.jsx';
import { FolderNameField } from './FolderNameField.jsx';
import { FolderNameForm } from './FolderNameForm.jsx';
import { FolderSection } from './FolderSection.jsx';
import { FoldedFolders } from './FoldedFolders.js';
import { RoadmapRow } from './RoadmapRow.jsx';
import { folderInView } from './folderVisit.js';
import { placeOf, useFolderDrag } from './useFolderDrag.js';
import { NEW_FOLDER, headOf, moreOf, moveOf } from './useLanding.js';
import './folders.css';

// The folder something stands open for, as the list reads it now: it follows a twin to the folder the two are read as, and
// stays as it last was, `gone`, where the list holds it no more.
function useOpenedFolder(folders, acts) {
  const [opened, open] = useState(null);
  const standing = opened && (folders.find(({ id }) => id === opened.id) ?? folders.find(({ id }) => id === acts.holderOf(opened.name)?.id) ?? null);

  useEffect(() => {
    if (standing !== null) open(standing);
  }, [standing]);

  return { folder: standing ?? opened, gone: opened !== null && standing === null, open };
}

// The person's roadmaps by folder, folders by name and then those in none, under a No folder label where a folder stands
// (`groups`, as `ReplicaReading.groupedList` reads them), and what is done to one from here: folding it, which this device
// keeps, its ⋯, its name, its guide, the question before it goes with its roadmaps, and moving a row into another, by its
// Move to folder or, from 744px, carried there. `land`
// shows what an act changed (`useLanding`).
export function RoadmapFolders({ groups, acts, phone, landing, land, onNewFolder }) {
  const { folders, loose } = groups;
  const [store] = useState(() => new FoldedFolders());
  const [folded, setFolded] = useState(() => store.load());
  const renaming = useOpenedFolder(folders, acts);
  const asking = useOpenedFolder(folders, acts);
  const guiding = useOpenedFolder(folders, acts);
  const guideByKey = useRef(false);
  const nothingToAsk = asking.gone || asking.folder?.roadmaps.length === 0;

  // The folder a guide's name led here for.
  useEffect(() => {
    const folder = folderInView(readNavigation().state);
    if (folder !== null) land({ folder, focus: [headOf(folder)] });
  }, []);

  // The question goes with its folder, and where nothing is left in it to lose.
  useEffect(() => {
    if (!nothingToAsk) return;
    asking.open(null);
    land({ focus: [moreOf(asking.folder.id), NEW_FOLDER] });
  }, [nothingToAsk]);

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
    if (reason !== null) acts.refuse(reason);
  };

  const closeField = (folder, { refocus, kept }) => {
    flushSync(() => renaming.open(null));
    if (kept) land({ folder: folder.id });
    if (refocus) document.querySelector(headOf(folder.id))?.focus({ preventScroll: true });
  };

  const guide = (folder) => {
    track('roadmap_folder', { step: 'guide_open', door: 'page' });
    guideByKey.current = document.activeElement?.matches(':focus-visible') ?? false;
    flushSync(() => guiding.open(folder));
  };

  const ungroup = async (folder) => {
    if (await acts.ungroup(folder)) land({ mark: 'flashed', roadmaps: folder.roadmaps.map(({ id }) => id), focus: [NEW_FOLDER] });
  };

  const remove = async (question) => {
    if (await acts.delete(question)) land({ focus: [NEW_FOLDER] });
  };

  const ask = (folder) => (folder.roadmaps.length === 0 ? remove({ folder }) : asking.open(folder));

  const move = async (roadmap, to) => {
    if (await acts.move({ roadmap: roadmap.id, to, door: 'row' })) {
      land({ mark: 'arrived', roadmaps: [roadmap.id], focus: [moveOf(roadmap.id), ...(to ? [headOf(to.id)] : [])] });
    }
  };

  // One carried here arrives where it was let go, and a folded folder answers for the row it hides.
  const drag = useFolderDrag(async (roadmap, id) => {
    const to = id && folders.find((folder) => folder.id === id);
    if (await acts.move({ roadmap: roadmap.id, to, door: 'drag' })) land({ mark: 'arrived', roadmaps: [roadmap.id], folder: folded.has(id) ? id : null });
  });
  const looseShown = loose.length > 0 || drag.fromFolder;

  const nameProps = (folder) => ({ folder, holderOf: (name, own) => acts.holderOf(name, own), onTaken: () => track('roadmap_folder', { step: 'rename_taken', door: 'page' }) });
  const rowsOf = (roadmaps, folder) => roadmaps.map((roadmap) => (
    <RoadmapRow key={roadmap.id} roadmap={roadmap} folder={folder} folders={folders} phone={phone}
      drag={phone || folders.length === 0 ? null : drag}
      mark={landing.roadmaps.includes(roadmap.id) ? landing.mark : null}
      onMove={(to) => move(roadmap, to)} onNewFolder={() => onNewFolder(roadmap.id)} />
  ));

  return (
    <div className="st-folders">
      {folders.map((folder) => (
        <FolderSection key={folder.id} folder={folder} folded={folded.has(folder.id)} flashed={landing.folder === folder.id}
          over={drag.over === folder.id} phone={phone}
          onFold={() => fold(folder)} onRename={phone ? null : () => renaming.open(folder)}
          field={!phone && renaming.folder?.id === folder.id && (
            <FolderNameField {...nameProps(folder)} onSave={(name) => rename(folder, name)} onClose={(how) => closeField(folder, how)} />
          )}
          menu={<FolderMenu folder={folder} phone={phone} onOpen={() => track('roadmap_folder', { step: 'menu', door: 'page' })}
            onRename={() => renaming.open(folder)} onGuide={() => guide(folder)} onUngroup={() => ungroup(folder)} onDelete={() => ask(folder)} />}>
          {rowsOf(folder.roadmaps, folder.id)}
        </FolderSection>
      ))}
      {looseShown && (
        <section className={`st-folder${drag.over === placeOf(null) ? ' is-over' : ''}`} data-folder={placeOf(null)} aria-labelledby={folders.length > 0 ? 'st-no-folder' : undefined}>
          {folders.length > 0 && (
            <h2 id="st-no-folder" className="st-folder-none">{t('roadmap.folder.none')} <span className="st-folder-count">{formatCount(loose.length)}</span></h2>
          )}
          {loose.length > 0 ? <ul className="st-roadmaps-list">{rowsOf(loose, null)}</ul>
            : <p className="st-folder-empty">{t('roadmap.folder.dropHere')}</p>}
        </section>
      )}

      {phone && renaming.folder && (
        <FolderNameForm phone {...nameProps(renaming.folder)} opener={moreOf(renaming.folder.id)} title={t('roadmap.folder.rename')} action={t('roadmap.common.save')}
          onSave={(name) => acts.rename(renaming.folder.id, name)} onClose={() => renaming.open(null)} />
      )}
      {asking.folder && !nothingToAsk && (
        <DeleteFolder folder={asking.folder} acts={acts} phone={phone}
          onKeep={(question) => {
            acts.kept(question);
            asking.open(null);
          }}
          onDelete={(question) => {
            asking.open(null);
            remove(question);
          }} />
      )}
      {guiding.folder && (
        <FolderGuide folder={guiding.folder} gone={guiding.gone} acts={acts} keyboard={guideByKey.current} phone={phone} onClose={() => guiding.open(null)} />
      )}
    </div>
  );
}
