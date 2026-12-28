// The person's roadmaps as the device's copy holds them, in their folders (`folders/RoadmapFolders.jsx`), one row each
// leading into it (flow 51), listed once the device can say what each is, however late its copy opens; until then the page
// is its title alone, and a copy that does not open within its bound, or cannot open, is told as a room tells it
// (`roadmap_load`). A deletion of the open roadmap lands here with its Undo standing for the rest of its nine-second hold,
// with no countdown and a polite word that moves no focus; Undo returns the person to the roadmap, which says the deletion
// was undone. A folder's delete or ungroup stands the same way, and again where the page is come back to within its hold.

import React, { useEffect, useRef, useState } from 'react';
import { FolderPlus } from 'lucide-react';
import { useSyncSession } from '../../../platform/sync/react.js';
import { readNavigation, requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { BoardToast } from '../board/BoardToast.jsx';
import { LABELS } from '../copy.js';
import { FolderActs } from '../folders/FolderActs.js';
import { FolderNameForm } from '../folders/FolderNameForm.jsx';
import { HeldFolder } from '../folders/HeldFolder.js';
import { RoadmapFolders } from '../folders/RoadmapFolders.jsx';
import { useLanding } from '../folders/useLanding.js';
import { t } from '../i18n/index.js';
import { ReplicaReading } from '../room/ReplicaReading.js';
import { useRoadmapToast } from '../room/useRoadmapToast.js';
import { useWindowBand } from '../room/useViewMode.js';
import { HeldDeletion } from './HeldDeletion.js';
import './identity.css';

export function YourRoadmaps() {
  const session = useSyncSession('roadmap');
  const phone = useWindowBand() === 'phone';
  const [groups, setGroups] = useState(null);
  const [held] = useState(() => HeldDeletion.of(readNavigation().state));
  const [naming, setNaming] = useState(null); // the new folder being named: `{ roadmap }`, the one it is made for or null
  const readingRef = useRef(null);
  const { toast, showToast, toastShown, runToastAction } = useRoadmapToast();
  const [acts] = useState(() => new FolderActs({ reading: () => readingRef.current, say: showToast }));
  const { landing, land } = useLanding(groups);

  useEffect(() => {
    const wanted = new AbortController();
    const reading = new ReplicaReading({ treeId: null, session });
    readingRef.current = reading;
    let first = true;
    reading.followRoadmaps({ signal: wanted.signal, onUnread: (outcome) => reading.unshown(outcome), onList: (list) => {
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
  }, [session]);

  // The deletion's Undo, for what is left of its hold. Once the hold has ended the deletion is permanent, and an Undo
  // that comes too late takes nothing back.
  useEffect(() => {
    const holding = held?.undone === false ? held.remainingAt(Date.now()) : 0;
    if (holding === 0) return;
    showToast(t('roadmap.deletion.held'), { act: 'delete', holdMs: holding, action: { label: LABELS.undo, run: () => requestNavigation({
      key: `roadmap:undelete:${held.treeId}`,
      run: async (transaction) => {
        const back = await readingRef.current?.writes?.undeleteRoadmap(held) ?? false;
        track('roadmap_deletion', { step: 'undo', outcome: back ? 'cancelled' : 'released' });
        if (back) held.returnTo(transaction);
      },
    }) } });
    track('roadmap_deletion', { step: 'held' });
  }, [held, showToast]);

  // A folder's hold this page was left with, later than any roadmap's deletion it was reached by.
  useEffect(() => {
    const folder = HeldFolder.standing(Date.now());
    if (folder) acts.sayHeld(folder);
  }, [acts]);

  const create = async (name) => {
    const { roadmap } = naming;
    const { folder, reason } = await acts.create({ name, roadmap, door: 'row' });
    if (reason === null) land({ folder, mark: 'arrived', roadmaps: roadmap === null ? [] : [roadmap] });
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
        <FolderNameForm phone={phone} title={t('roadmap.folder.new')} action={t('roadmap.folder.create')} named={(name) => acts.named(name)}
          onSave={create} onClose={() => setNaming(null)} />
      )}
    </div>
  );
}

export default YourRoadmaps;
