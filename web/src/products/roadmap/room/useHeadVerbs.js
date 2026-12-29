import { useCallback, useEffect, useMemo, useRef, useSyncExternalStore } from 'react';
import { Activity, Download, FolderInput, GitFork, Keyboard, Plus, Settings2, Share2, Sparkle } from 'lucide-react';
import { requestNavigation } from '../../../shell/navigation.js';
import { focusRoomAction, registerRoomActions } from '../../../shell/roomActions.jsx';
import { track } from '../../../telemetry/beacon.js';
import { LABELS, LINK_COPIED, ROADMAP_VERBS } from '../copy.js';
import { t } from '../i18n/index.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { buildRoadmapExport, downloadExport } from '../settings/exportArchive.js';
import { treeShareUrl } from '../share/ShareDialog.jsx';

// The settings page opened on the roadmap's own sections.
const ROADMAP_SETTINGS = '/app/settings#roadmap';

const finePointer = {
  query: () => window.matchMedia('(any-pointer: fine)'),
  subscribe: (listener) => {
    const media = finePointer.query();
    media.addEventListener('change', listener);
    return () => media.removeEventListener('change', listener);
  },
  read: () => finePointer.query().matches,
};

// The room's verbs in the Shell's head, published through its room-actions lease once the room stands on a roadmap it has
// read; each tells one `roadmap_verb`, `door: 'head'` from its own control and `'more'` from a row of the head's ⋯, whose
// opening tells `verb: 'more'` from the head. Share,
// ✦ and Activity say whether what they opened stands open (`shareOpen`, Coach's own, Activity's feed). Move to folder
// opens the places a roadmap can go in the ⋯'s own list (`folders`, `useRoomFolders`), and tells only the move.
export function useHeadVerbs({
  treeId, standing, who, view, shareable, forkable, canAddStep, coach, graphUnavailable,
  openShare, openFork, openShortcuts, newStep, activity, address, graphStepReturnRef, setSelectedId,
  projectionRef, boardTree, completed, showToast, shareOpen, folders,
}) {
  const { owner, breakpoint } = who;
  const { boardActive, canvasView, switchView } = view;
  const { feedVisible, openActivity: showActivity, closeActivity: hideActivity } = activity;
  const activityEnabled = owner && !(graphUnavailable && breakpoint === 'desktop');
  const pointerFine = useSyncExternalStore(finePointer.subscribe, finePointer.read, () => false);
  const shareRequestRef = useRef(0);
  const currentTreeIdRef = useRef(treeId);
  currentTreeIdRef.current = treeId;
  const graphViewRef = useRef(canvasView);
  graphViewRef.current = canvasView;
  useEffect(() => () => { shareRequestRef.current += 1; }, [treeId, canvasView]);

  // A visitor's Share copies the link and says so, unless the room moved on while the clipboard took it.
  const copyLink = useCallback(async () => {
    const url = treeShareUrl(treeId);
    if (!url) return;
    const graph = graphViewRef.current;
    const request = ++shareRequestRef.current;
    try {
      await navigator.clipboard.writeText(url);
      track('link_copy', {});
      if (request !== shareRequestRef.current || treeId !== currentTreeIdRef.current || graph !== graphViewRef.current) return;
      showToast(LINK_COPIED, { surface: graph ? 'graph' : 'board', act: 'link', holdMs: 6000 });
      if (graph) track('roadmap_graph_toast', { act: 'link', step: 'shown' });
    } catch {
      track('roadmap_graph_toast', { act: 'link', outcome: 'failed' });
    }
  }, [treeId, showToast]);

  const exportRoadmap = useCallback(() => {
    try {
      const projection = projectionRef.current;
      if (!projection || !boardTree) {
        track('roadmap_export', { outcome: 'failed', door: 'more' });
        return;
      }
      downloadExport(buildRoadmapExport({ ...projection, nodes: boardTree.nodes }, { completed }));
      track('roadmap_export', { outcome: 'done', door: 'more' });
    } catch (error) {
      reportRoadmapFailure('roadmap-export', error);
      track('roadmap_export', { outcome: 'failed', door: 'more' });
    }
  }, [completed, boardTree]);

  // Activity: desktop's in the Graph's dock, the tablet's panel over either view, the phone's sheet; it closes back to the ⋯.
  const closeActivity = useCallback(() => {
    hideActivity();
    requestAnimationFrame(() => focusRoomAction('activity'));
  }, [hideActivity]);
  const openActivity = useCallback((door) => {
    if (!activityEnabled) return;
    if (feedVisible) {
      if (door === 'key') track('roadmap_verb', { verb: 'activity', door: 'key', view: boardActive ? 'board' : 'graph', band: breakpoint });
      closeActivity();
      return;
    }
    return requestNavigation({ key: 'view:activity', run: (tx) => {
      if (door === 'key') track('roadmap_verb', { verb: 'activity', door: 'key', view: boardActive ? 'board' : 'graph', band: breakpoint });
      if (breakpoint === 'desktop' && boardActive) switchView('tree', { keepFocus: true, transaction: tx });
      setSelectedId(null);
      showActivity();
    } });
  }, [activityEnabled, feedVisible, closeActivity, breakpoint, boardActive, switchView, setSelectedId, showActivity]);
  const openActivityStep = useCallback((id, transaction) => {
    const run = (tx) => {
      hideActivity();
      if (canvasView) graphStepReturnRef.current = true;
      address.open(id, 'activity', tx);
    };
    if (transaction) return run(transaction);
    return requestNavigation({ key: `step:open:${id}`, run });
  }, [hideActivity, canvasView, address.open]);

  const latest = useRef(null);
  latest.current = { owner, boardActive, breakpoint, coach, openShare, copyLink, newStep, openFork, openActivity, exportRoadmap, openShortcuts, folders };
  // What each action does, the same function for as long as the room stands, so a publication changes only with its shape.
  const select = useMemo(() => {
    const told = (verb, anchor) => track('roadmap_verb', {
      verb, door: anchor ? 'head' : 'more', view: latest.current.boardActive ? 'board' : 'graph', band: latest.current.breakpoint,
    });
    return {
      share: (anchor) => {
        told('share', anchor);
        if (latest.current.owner) latest.current.openShare(anchor);
        else latest.current.copyLink();
      },
      // Coach tells its own opening; its door is the head's ✦, or the row of the ⋯ that held it.
      coach: (anchor) => latest.current.coach?.summon(anchor ? 'head' : 'more', anchor ? { opener: anchor } : {}),
      newStep: (anchor) => {
        told('newStep', anchor);
        latest.current.newStep(anchor);
      },
      fork: (anchor) => {
        told('fork', anchor);
        latest.current.openFork();
      },
      activity: (anchor) => {
        told('activity', anchor);
        latest.current.openActivity();
      },
      export: (anchor) => {
        told('export', anchor);
        latest.current.exportRoadmap();
      },
      folder: (anchor, place) => latest.current.folders.choose(place),
      settings: (anchor) => requestNavigation({ key: 'head:settings', run: (tx) => {
        told('settings', anchor);
        return tx.navigate(ROADMAP_SETTINGS);
      } }),
      shortcuts: (anchor) => {
        told('shortcuts', anchor);
        latest.current.openShortcuts();
      },
      // The head's ⋯ opening, at every width: it is the head's own control.
      more: () => told('more', true),
    };
  }, []);

  const lease = useRef(null);
  useEffect(() => {
    lease.current = registerRoomActions();
    return () => lease.current.release();
  }, []);
  const coachOn = coach !== null;
  const coachOpen = coach?.open === true;
  const filing = folders.head;
  // ✦ is Coach wherever the room has it, an owner's after Share and a reader's before it.
  useEffect(() => {
    const shareVerb = shareable && { id: 'share', label: ROADMAP_VERBS.shareRoadmap, icon: Share2, popup: 'dialog', expanded: shareOpen };
    const coachVerb = coachOn && { id: 'coach', label: t('roadmap.coach.title'), icon: Sparkle, keys: 'Meta+K', expanded: coachOpen };
    const verbs = owner ? [
      shareVerb,
      coachVerb,
      canAddStep && { id: 'newStep', label: LABELS.newStep, icon: Plus, labelled: true },
      activityEnabled && { id: 'activity', label: ROADMAP_VERBS.activity, icon: Activity, overflow: true, keys: 'A', expanded: feedVisible },
      canAddStep && { id: 'export', label: ROADMAP_VERBS.export, icon: Download, overflow: true },
      filing && { id: 'folder', label: t('roadmap.folder.move'), icon: FolderInput, overflow: true, detail: filing.detail, page: filing.page },
      { id: 'settings', label: ROADMAP_VERBS.settings, icon: Settings2, overflow: true },
      pointerFine && { id: 'shortcuts', label: ROADMAP_VERBS.keyboardShortcuts, icon: Keyboard, overflow: true, keys: '?' },
    ] : [
      coachVerb,
      shareVerb,
      forkable && { id: 'fork', label: ROADMAP_VERBS.fork, icon: GitFork, labelled: true },
    ];
    const actions = standing ? verbs.filter(Boolean) : [];
    lease.current.publish(actions.map((action) => ({ ...action, onSelect: select[action.id] })), { onOverflow: select.more });
  }, [standing, shareable, owner, coachOn, canAddStep, forkable, activityEnabled, pointerFine, shareOpen, coachOpen, feedVisible, filing]);

  return { activityEnabled, openActivity, closeActivity, openActivityStep };
}
