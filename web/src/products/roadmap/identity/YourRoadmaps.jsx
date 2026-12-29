// The person's roadmaps as the device's copy holds them, in their folders (`folders/RoadmapFolders.jsx`), one row each
// leading into it (flow 51), listed once the device can say what each is, however late its copy opens; until then the page
// is its title alone, and a copy that does not open within its bound, or cannot open, is told as a room tells it
// (`roadmap_load`). A deletion of the open roadmap lands here with its Undo standing for the rest of its nine-second hold,
// with no countdown and a polite word that moves no focus; Undo returns the person to the roadmap, which says the deletion
// was undone. A folder's delete or ungroup stands the same way, and again where the page is come back to within its hold.
// Of several held at once the newest shows, and the one before it once that one is undone or permanent (`heldActs.js`).

import React, { useCallback, useEffect, useRef, useState } from 'react';
import { FolderPlus } from 'lucide-react';
import { useSyncSession } from '../../../platform/sync/react.js';
import { requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { BoardToast } from '../board/BoardToast.jsx';
import { FolderActs } from '../folders/FolderActs.js';
import { FolderNameForm } from '../folders/FolderNameForm.jsx';
import { RoadmapFolders } from '../folders/RoadmapFolders.jsx';
import { NEW_FOLDER, headOf, moveOf, useLanding } from '../folders/useLanding.js';
import { t } from '../i18n/index.js';
import { ReplicaReading } from '../room/ReplicaReading.js';
import { useRoadmapToast } from '../room/useRoadmapToast.js';
import { useWindowBand } from '../room/useViewMode.js';
import { HeldDeletion, heldActs } from './heldActs.js';
import { useHeldUndo } from './useHeldUndo.js';
import './identity.css';

export function YourRoadmaps() {
  const session = useSyncSession('roadmap');
  const phone = useWindowBand() === 'phone';
  const [groups, setGroups] = useState(null);
  const [naming, setNaming] = useState(null); // the new folder being named: `{ roadmap }`, the one it is made for or null
  const readingRef = useRef(null);
  const { toast, showToast, toastShown, endToastIf, runToastAction } = useRoadmapToast();
  const { landing, land } = useLanding(groups);
  const say = useCallback((words, options) => showToast(words, { ...options, waits: true }), [showToast]);
  const [acts] = useState(() => new FolderActs({ reading: () => readingRef.current, say, hold: (held) => {
    heldActs.keep(held);
    offerUndo();
  } }));

  // A held act as `useHeldUndo` offers it.
  const undoOf = (held) => (held instanceof HeldDeletion ? {
    shown: () => track('roadmap_deletion', { step: 'held' }), act: 'delete', words: t('roadmap.deletion.held'), late: t('roadmap.deletion.late'),
    run: async () => {
      let back = false;
      await requestNavigation({ key: `roadmap:undelete:${held.treeId}`, run: async (transaction) => {
        back = await readingRef.current.writes.undeleteRoadmap(held);
        track('roadmap_deletion', { step: 'undo', outcome: back ? 'cancelled' : 'released' });
        if (back) held.returnTo(transaction);
      } });
      return back;
    },
  } : { ...acts.undoOf(held), back: () => land({ focus: [headOf(held.folder)] }) });

  const offerUndo = useHeldUndo({ readingRef, undoOf, showToast, endToastIf, say });

  useEffect(() => {
    const wanted = new AbortController();
    const reading = new ReplicaReading({ treeId: null, session });
    readingRef.current = reading;
    let first = true;
    reading.followRoadmaps({ signal: wanted.signal, onUnread: (outcome) => reading.unshown(outcome), onOffers: offerUndo, onList: (list) => {
      const grouped = reading.groupedList();
      setGroups(grouped);
      if (!first) return;
      first = false;
      track('roadmap_your_roadmaps', { step: 'shown', count: countBucket(list.length), folders: countBucket(grouped.folders.length) });
    } });
    return () => {
      wanted.abort();
      reading.close();
      readingRef.current = null;
    };
  }, [session, offerUndo]);

  const create = async (name) => {
    const { roadmap } = naming;
    const { folder, reason } = await acts.create({ name, roadmap, door: roadmap === null ? 'page' : 'row' });
    if (reason === null) land({ folder, mark: 'arrived', roadmaps: roadmap === null ? [] : [roadmap], focus: roadmap === null ? [] : [moveOf(roadmap), headOf(folder)] });
    return reason;
  };

  const newFolder = groups && (
    <button type="button" className="st-roadmaps-new" onClick={() => setNaming({ roadmap: null })}>
      <FolderPlus size={16} aria-hidden />
      {t('roadmap.folder.new')}
    </button>
  );

  return (
    <div className="st-roadmaps">
      <div className="st-roadmaps-page">
        <header className="st-roadmaps-head">
          <h1 className="st-roadmaps-title">{t('roadmap.yourRoadmaps.title')}</h1>
          {!phone && newFolder}
        </header>
        {groups && <RoadmapFolders groups={groups} acts={acts} phone={phone} landing={landing} land={land} onNewFolder={(roadmap) => setNaming({ roadmap })} />}
      </div>
      <div className="st-roadmaps-foot">
        {phone && newFolder}
        <BoardToast toast={toast} onToastShown={toastShown} onToastUndo={() => runToastAction(toast)} />
      </div>
      {naming && (
        <FolderNameForm phone={phone} title={t('roadmap.folder.new')} action={t('roadmap.folder.create')}
          opener={naming.roadmap === null ? NEW_FOLDER : moveOf(naming.roadmap)} holderOf={(name) => acts.holderOf(name)}
          onSave={create} onClose={() => setNaming(null)} />
      )}
    </div>
  );
}

export default YourRoadmaps;
