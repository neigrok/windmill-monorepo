import React, { useEffect } from 'react';
import { replaceLocation } from '../../shell/navigation.js';
import { SkillTreeView } from './SkillTreeView.jsx';
import { NewTreeBirth } from './paste/NewTreeBirth.jsx';
import { QuestShelf } from './quests/QuestShelf.jsx';
import { listAllTrees } from './persistence/TreeRegistry.js';
import { ReplicaReading } from './room/ReplicaReading.js';

// The roadmap door with no roadmap named goes to the person's newest roadmap, or to the quests where they have none: as the
// replica lists them where the room reads the device's copy, once it can say what each is, else as the server and this
// device's index do, in place of the door's own entry, so Back does not return to it. Where the device's copy does not
// open within its bound the reading tells why (`roadmap_load`) and the door waits on it, going once it opens, however
// late; where it cannot open at all the door cannot say which, so it stays.
export function SkillTreeApp({ treeId, birth, start, demo = false, replica = false }) {
  useEffect(() => {
    if (birth || start || treeId) return undefined;
    const wanted = new AbortController();
    const go = (trees) => replaceLocation(trees.length > 0 ? `#/app/${trees[0].id}` : '#/app/start');
    if (!replica) {
      listAllTrees().then((trees) => { if (!wanted.signal.aborted) go(trees); });
      return () => wanted.abort();
    }
    const reading = new ReplicaReading({ treeId: null });
    reading.followRoadmaps({ signal: wanted.signal, onUnread: (outcome) => reading.unshown(outcome), onList: (trees) => {
      reading.close();
      if (!wanted.signal.aborted) go(trees);
    } });
    return () => {
      wanted.abort();
      reading.close();
    };
  }, [treeId, birth, start]);

  if (start) return <QuestShelf replica={replica} />;
  if (birth) return <NewTreeBirth replica={replica} />;
  if (!treeId) return <Resolving />;
  // Keyed by treeId so per-tree state dies with the tree instead of leaking across.
  return <SkillTreeView key={treeId} treeId={treeId} demo={demo} replica={replica} />;
}

export default SkillTreeApp;

function Resolving() {
  return (
    <div style={{ position: 'fixed', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', background: 'var(--surface-canvas)', color: 'var(--text-tertiary)', fontFamily: 'var(--font-text)', fontWeight: 800, fontSize: 'var(--text-xl)', letterSpacing: 'var(--tracking-wide)' }}>
      Windmill
    </div>
  );
}
