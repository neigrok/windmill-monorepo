import { useCallback, useEffect, useRef, useState } from 'react';
import { requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { coverBeneath, useCoveredLayer } from '../step/composerFocus.js';
import { ViewPrefs, boardCanShow, clearBorn, initialView, peekBorn, viewToShow } from '../persistence/ViewPrefs.js';
import { Openings } from '../model/Opening.js';
import { reportRoadmapFailure } from '../reportFailure.js';

// The view the row's switch shows chosen, for whatever hands focus back to the row.
export const CHOSEN_VIEW = '.st-view-switch-option[aria-checked="true"]';

// Availability and the loaded tree decide the view; explicit switches are remembered per tree.
export function useRoomView({ treeId, tree, loading, loadError, who, linkedStep, carried = null, scene, graphAvailability = 'available', anchors, onLeave, onSwitched }) {
  const { identityRef, boardLayerRef } = anchors;
  const { owner, reader, role, demo, shared, breakpoint } = who;
  const [viewPrefs] = useState(() => new ViewPrefs());
  const [view, setView] = useState(null); // 'tree' | 'board' | null when undecided
  const [boardCrashed, setBoardCrashed] = useState(false);
  const initialDecisionRef = useRef(null);
  const viewOpenedRef = useRef(null);
  const switchFocusRef = useRef(false);
  const switchOptionRef = useRef(null);
  const boardShownRef = useRef(false);

  const graphAvailable = graphAvailability === 'available';
  const graphSettled = graphAvailability !== 'pending';

  const decide = (facts) => initialView({ saved: viewPrefs.lastView(treeId), owner: facts.owner, reader: facts.reader, empty: facts.empty, born: peekBorn(treeId), carried, linkedStep, canAddFirstStep: facts.owner, graphAvailable });
  if (view === null && tree && graphSettled) {
    const decision = decide({ owner, reader, empty: tree.nodes.length === 0 });
    setView(decision.view);
    // An owner's room also says what it knows of the trees its steps open, so a release that reads none shows.
    initialDecisionRef.current = owner ? { ...decision, trees: Openings.known(tree.nodes) } : decision;
  }
  useEffect(() => {
    if (view !== null) clearBorn(treeId);
  }, [view, treeId]);
  useEffect(() => {
    const decision = initialDecisionRef.current;
    if (!decision || viewOpenedRef.current === treeId) return;
    viewOpenedRef.current = treeId;
    if (decision.trees) track('roadmap_view_open', { view: decision.view === 'board' ? 'board' : 'graph', band: breakpoint, role, door: decision.door, trees: decision.trees });
    else track('roadmap_view_open', { view: decision.view === 'board' ? 'board' : 'graph', band: breakpoint, role, door: decision.door });
  }, [treeId, view, breakpoint, role]);

  // Until the tree arrives, the skeleton or load error stands where the Board would open: the saved choice, or the owner's default.
  const openingView = view ?? initialView({ saved: viewPrefs.lastView(treeId), owner: !shared && !demo, reader, empty: false, born: peekBorn(treeId), carried, linkedStep, graphAvailable }).view;
  const boardFacts = {
    crashed: boardCrashed,
    loaded: !loading && !loadError && !!tree,
    empty: tree?.nodes.length === 0,
    canAddFirstStep: owner,
  };
  const shownView = viewToShow(openingView, boardFacts, graphAvailable);
  const boardActive = shownView === 'board';

  // The Board retains its fold through reloads; without a Graph, a crash retains the Board's boundary.
  if (boardActive && graphSettled) boardShownRef.current = true;
  const boardMounted = (!boardCrashed || graphAvailability === 'unavailable') && boardShownRef.current;
  useCoveredLayer(boardLayerRef, boardMounted && !boardActive);
  useEffect(() => (boardActive && boardMounted ? coverBeneath(boardLayerRef.current) : undefined), [boardActive, boardMounted]);

  // stop() only cancels the RAF; applyModel runs fine while stopped and renders on the first frame after start().
  useEffect(() => {
    if (!scene) return;
    if (boardActive) scene.stop(); else scene.start();
  }, [scene, boardActive]);

  const switchView = useCallback((next, { keepFocus = false, transaction = null } = {}) => {
    const run = () => {
      if (next === 'tree' && !graphAvailable) return;
      if (next !== shownView) onLeave();
      if (next === 'board') setBoardCrashed(false);
      setView(next);
      viewPrefs.setLastView(treeId, next);
      track('roadmap_view_switch', { view: next === 'board' ? 'board' : 'graph' });
      onSwitched(next);
      switchFocusRef.current = !keepFocus;
      const active = document.activeElement;
      switchOptionRef.current = active?.classList.contains('st-view-switch-option') ? active : null;
    };
    if (transaction) return run();
    return requestNavigation({ key: `view:${next}`, run });
  }, [treeId, shownView, onLeave, onSwitched, viewPrefs, graphAvailable]);

  // A switch keeps focus on the option it chose; a key or a crash lands on the option the row now shows chosen.
  useEffect(() => {
    if (!switchFocusRef.current) return;
    switchFocusRef.current = false;
    const option = switchOptionRef.current;
    switchOptionRef.current = null;
    if (option?.isConnected && option.matches(CHOSEN_VIEW) && !option.closest('[inert]')) {
      option.focus();
      return;
    }
    identityRef.current?.querySelector(CHOSEN_VIEW)?.focus();
  }, [shownView]);

  const crashBoard = useCallback((error) => {
    reportRoadmapFailure('roadmap-board', error);
    setBoardCrashed(true);
    if (graphAvailable) setView('tree');
  }, [graphAvailable]);
  useEffect(() => {
    if (boardCrashed) identityRef.current?.querySelector(CHOSEN_VIEW)?.focus();
  }, [boardCrashed]);

  // The view a roadmap the load has read will show, as the decision above will take it once the tree arrives: a load that
  // opens on the Board holds the Graph's picture until the Board has painted. Null while the Graph may yet be unavailable.
  const opensOn = (facts) => {
    if (!graphSettled) return null;
    return viewToShow(view ?? decide(facts).view, { crashed: boardCrashed, loaded: true, empty: facts.empty, canAddFirstStep: facts.owner }, graphAvailable);
  };

  return {
    decidedView: view, shownView, boardActive, canvasView: !boardActive, boardFacts, boardMounted, switchView, crashBoard, opensOn,
    // A Board standing in for an unloaded roadmap names nothing; a failed load offers no Graph, whose error would cover the row.
    boardAwaitsRoadmap: boardActive && !boardFacts.loaded,
    onSwitchView: (!graphAvailable || boardCanShow({ ...boardFacts, crashed: false })) && !(boardActive && loadError) ? switchView : null,
  };
}
