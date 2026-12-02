// The roadmap room: repository -> domain -> layout -> scene, with the Board and chrome around the canvas; room/ owns each concern.

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import './skilltree.css';
import { useAuth } from '../../shell/auth/AuthProvider.jsx';
import { useSignInDoor } from '../../shell/auth/SignInDoor.jsx';
import { readNavigation, requestNavigation, updateNavigationState } from '../../shell/navigation.js';
import { focusRoomAction } from '../../shell/roomActions.jsx';
import { Button, ErrorBoundary } from '../../design-system';
import { track } from '../../telemetry/beacon.js';
import { ActivityPanel, ActivitySheet } from './activity/ActivityRows.jsx';
import { ActorAvatar, EventSentence } from './activity/grammar.jsx';
import { useActivity } from './activity/useActivity.js';
import { BoardQuery } from './board/Board.js';
import { BoardToast } from './board/BoardToast.jsx';
import BoardView from './board/BoardView.jsx';
import { HeldDeletion } from './identity/HeldDeletion.js';
import { RoadmapIdentity, RoadmapIdentityFallback } from './identity/RoadmapIdentity.jsx';
import { GuideEntry } from './guide/GuideEntry.jsx';
import { GuideNote } from './guide/GuideNote.jsx';
import { useRoomGuide } from './guide/useGuide.js';
import { StepComposer } from './step/StepComposer.jsx';
import { useStepDraft } from './step/StepDraftProvider.jsx';
import { useInlineStepEditor, UnavailableStepDraft } from './step/InlineStepEditor.jsx';
import { SkillTree } from './model/SkillTree.js';
import { makeRenderable } from './model/renderableGraph.js';
import { StepDetail } from './step/StepDetail.jsx';
import { RefusedSync } from './sync/SyncNotices.jsx';
import { deletable } from './board/acts.js';
import { domainReading, readEffects } from './model/domainReads.js';
import { ASK_AI_PLACEHOLDER, GRAPH_LOAD, GRAPH_UNAVAILABLE, LOAD_ERROR, forkedToast, landingNote } from './copy.js';
import { t } from './i18n/index.js';
import { hashWithStep, useStepAddress } from './step/stepAddress.js';
import { useBoardActs } from './board/useBoardActs.js';
import { roomHashOf } from './coach/coachAddress.js';
import { COACH_ON } from './coach/coachSwitch.js';
import { RoomCoach } from './coach/RoomCoach.jsx';
import { useRoomCoach } from './coach/useRoomCoach.js';
import { useRoomProposals } from './coach/proposal/useRoomProposals.jsx';
import { CoachChip } from './demo/CoachChip.jsx';
import { COACHED_NODE_ID } from './demo/demoStage.js';
import { useDemoCoach } from './demo/useDemoCoach.js';
import { useGraphEditing } from './graph/useGraphEditing.js';
import { useGraphStructure } from './graph/useGraphStructure.js';
import { kindName, kindOptions, withCounts } from './model/Legend.js';
import { emptyWorkspace } from './model/NodeWorkspace.js';
import { PasteComposer } from './paste/PasteComposer.jsx';
import { PresenceLayer } from './presence/PresenceLayer.jsx';
import { listServerTrees, readTreeCard } from './persistence/TreeRegistry.js';
import { listDeviceTrees, readDeviceTreeCard } from './sync/localTrees.js';
import { reportRoadmapFailure } from './reportFailure.js';
import { toastSeat, useRoadmapToast } from './room/useRoadmapToast.js';
import { useRoomAuthority, useRoomHolder } from './room/useRoomAuthority.js';
import { Landed, useRoomLanding } from './room/useRoomLanding.js';
import { useRoomLoad } from './room/useRoomLoad.js';
import { useRoomProgress } from './room/useRoomProgress.js';
import { useRoomScene } from './room/useRoomScene.js';
import { CHOSEN_VIEW, useRoomView } from './room/useRoomView.js';
import { useHeadVerbs } from './room/useHeadVerbs.js';
import { useRowVerbs } from './room/useRowVerbs.js';
import { useStepPage } from './room/useStepPage.js';
import { TreeDoor, readTreeVisit, useTreeVisit } from './room/useTreeVisit.js';
import { bulkKindChoice } from './model/bulkSelection.js';
import { useGraphSelection } from './graph/useGraphSelection.js';
import { ForkDoor } from './share/ForkDoor.jsx';
import { ShareDialog, treeShareUrl } from './share/ShareDialog.jsx';
import { ShareStats } from './share/ShareStats.js';
import { ShortcutsDialog } from './shortcuts/ShortcutsDialog.jsx';
import { useRoadmapKeys } from './shortcuts/useRoadmapKeys.js';
import { useRoomSyncNotices } from './sync/useRoomSyncNotices.js';
import { TendBar } from './tending/TendBar.jsx';
import { TendToast } from './tending/TendToast.jsx';
import { useRoomTend } from './tending/useTend.js';
import { EmptyGraphCard, GraphChrome, GraphSelectionBar } from './graph/GraphChrome.jsx';
import { GraphDocks } from './graph/GraphDocks.jsx';
import { StatusChip, VisitorNotice } from './room/HonestyChrome.jsx';
import { Minimap } from './graph/Minimap.jsx';
import { RecoveryTreeSwitcher } from './identity/RecoveryTreeSwitcher.jsx';
import { LocalTreeRegistry } from './persistence/LocalTreeRegistry.js';
import { TreeSwitcher } from './identity/TreeSwitcher.jsx';
import { useTabletEditing } from './graph/tablet/useTabletEditing.js';
import { KindLegend } from './graph/tree/KindLegend.jsx';
import { useGraphOverlays } from './graph/useGraphOverlays.js';
import { BoardDisplay, GraphDisplay } from './display/Display.jsx';
import { useLegend } from './graph/tree/useLegend.js';
import { useWorkspace } from './graph/tree/useWorkspace.js';
import { useGraphGeometry } from './graph/useGraphGeometry.js';
import { editorOf, useViewMode } from './room/useViewMode.js';
import { frontierTarget } from './graph/viewport.js';

const handle = () => ({ current: null });
// What the seams reach for after render: the live objects, the chrome's DOM, and what the camera has been asked to frame.
const roomHandles = () => ({ sceneRef: handle(), sessionRef: handle(), replicaRef: handle(), projectionRef: handle(), treeRef: handle(), standingTreeRef: handle(), viewRef: handle(), seedRef: handle(), peersRef: { current: new Map() } });
const chromeAnchors = () => ({ canvasRef: handle(), rootRef: handle(), identityRef: handle(), boardLayerRef: handle(), legendDockRef: handle() });
const cameraFraming = () => ({ insetsRef: handle(), firstFrameRef: handle(), graphRevealRef: handle() });

const leavesWithItsView = (toast) => toast.surface === 'board' || toast.surface === 'graph';

// `replica` reads the roadmap from the device's copy through the sync engine (room/ReplicaReading.js); the route table
// turns it on only where the build says so.
export function SkillTreeView({ treeId, demo = false, replica = false }) {
  const openSignInDoor = useSignInDoor();
  const draftHost = useStepDraft();
  const { status, refresh, account, confirmed: accountConfirmed, lapsed: sessionLapsed } = useAuth();
  const [room] = useState(roomHandles);
  const [anchors] = useState(chromeAnchors);
  const [framing] = useState(cameraFraming);
  const { breakpoint, fullDesktop, windowBand, shared } = useViewMode(anchors.rootRef);
  const { sceneRef, sessionRef, projectionRef, peersRef } = room;
  const { canvasRef, rootRef, identityRef, boardLayerRef, legendDockRef } = anchors;
  const activationRef = useRef(null);
  const activateGraphNode = useCallback((id) => activationRef.current?.(id), []);

  // Who is looking, and what this device keeps for them.
  const knownReaderRef = useRef(false);
  const { lapsed, demotion, setDemotion, claims, sharedWritesAllowed } = useRoomAuthority({ treeId, status, account, refresh, knownReaderRef, room });
  const placeKept = !shared && breakpoint === 'desktop';
  const desktopEditorRef = useRef(false);
  const phone = breakpoint === 'phone';

  // What the room holds and does, whichever view it stands on.
  const selection = useGraphSelection(sceneRef);
  const { selectedId, selectedIds, selectedEdges, selectedIdRef, selectedIdsRef, selectedEdgesRef, setSelectedId, selectAll, clearEdges, collapse } = selection;
  const { toast, showToast, toastShown, pauseToast, dismissToast, dismissToastIf, runToastAction } = useRoadmapToast();
  const legendKit = useLegend(room);
  const { legend, legendRef, highlightedKindId, highlightedKindIdRef, clearHighlightedKind } = legendKit;
  const { workspaceByNode, hydrateWorkspaces, adoptWorkspaces, pushArcs, ...workspaceActions } = useWorkspace(room);
  const activity = useActivity({ sceneRef, selectedId });
  const { emit, ticker, feedVisible, feedSummonedRef, closeActivity } = activity;
  const { coachAllowed, demoCompletions, ctaEcho, noteCompletion } = useDemoCoach({ demo, status, replica });
  // What the history entry said of a tree visit as the room opened: a return to it is a step reached by going back.
  const [arrival] = useState(readTreeVisit);
  const stepAddress = useStepAddress(arrival.through === null ? 'link' : 'back', roomHashOf);
  // Share hangs from the head's control that chose it, and stands as a dialog for every other door.
  const [share, setShare] = useState(null);
  const [forkOpen, setForkOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const openShare = useCallback((anchor = null) => setShare({ anchor }), []);
  // Closing Share leaves focus where it went, or, where it went nowhere, on the head's control for Share: its icon, or the
  // ⋯ that holds it once a narrowing head has folded the icon away.
  const closeShare = useCallback(() => {
    setShare(null);
    requestAnimationFrame(() => {
      if (document.activeElement === document.body) focusRoomAction('share');
    });
  }, []);
  const openFork = useCallback(() => setForkOpen(true), []);
  // Where the tree sits, once the load has read it: the hooks that come before the load read it here. A subtree is shared
  // as its root is, so it offers no share of its own.
  const placeRef = useRef(null);
  const { progress, progressActs } = useRoomProgress({ ...room, treeId, demo, shared, demotion, emit, showToast, noteCompletion, openShare: placeRef.current?.subtree ? null : openShare, band: breakpoint });
  const { completed, completedAt } = progress;
  const structure = useGraphStructure({ room, progressActs, showToast, syncLegendFromTree: legendKit.syncLegendFromTree });
  const { tree, renderModel, bounds, setBounds } = structure;
  const editing = useGraphEditing({ room, legendRef, desktopEditorRef, selection, emit, showToast });
  const { undo, redo, bulkDelete, deleteSelected, handleDeleteEdge, handleCreateRoot, graftImported, bulkRecolor, composerOpen, closeComposer, openComposer } = editing;

  // The canvas, then the tree it draws.
  const { scene, graphAvailability, panning, hoveredId } = useRoomScene({ anchors, sceneRef, desktopEditorRef, breakpoint, editing, selection, reorderHint: structure.reorderHint, onPickNothing: closeActivity, onNodeActivate: activateGraphNode, showToast });
  const graphUnavailable = graphAvailability === 'unavailable';
  const landing = useRoomLanding({ room, treeId });
  const load = useRoomLoad({
    treeId, accountId: account?.id ?? null, demo, shared, demotion, replica, breakpoint, placeKept, room, scene, framing, structure, progressActs, activity,
    legend: legendKit, workspace: { hydrateWorkspaces, adoptWorkspaces, pushArcs }, selection, showToast, dismissToast, desktopEditorRef,
    onRemoteProgress: (remote) => {
      const marking = coach?.marking() ?? null;
      const said = progressActs.adoptRemote(remote, marking?.treeId === treeId ? marking : null);
      if (!said) return;
      if (view.boardActive) showToast(said);
      else sceneRef.current?.announceCeremony(said);
    },
    onLanding: landing.adopt,
  });
  const { loading, loadError, syncSession, treeVisibility, setTreeVisibility, treeMine, treePlace } = load;
  placeRef.current = treePlace;
  const inSubtree = treePlace?.subtree === true;
  // A roadmap that loaded as someone else's reads as a share does, whichever address opened it.
  const knownReader = !loading && Boolean(tree) && !treeMine;
  knownReaderRef.current = knownReader;

  // Who this roadmap takes them for, and the editor their window gives them: the window's, not the room's layout's.
  const owner = treeMine && !shared && !demo && !demotion;
  const reader = Boolean(tree) && !demo && (!treeMine || Boolean(demotion));
  const editor = editorOf(windowBand, { shared, demotion, knownReader, owner });
  const desktopEditor = editor === 'desktop';
  const tabletEditor = editor === 'tablet';
  desktopEditorRef.current = desktopEditor;
  const who = { owner, reader, role: demo ? 'demo' : owner ? 'owner' : 'reader', demo, shared, phone, breakpoint, desktopEditor, tabletEditor };
  useEffect(() => { if (knownReader) sceneRef.current?.setReadOnly?.(); }, [knownReader, scene]);
  const states = useMemo(() => (tree ? domainReading(tree, progress).states : new Map()), [tree, progress]);
  useEffect(() => { sceneRef.current?.applyStates(states); }, [states]);
  const shareStats = useMemo(() => (tree ? ShareStats.from(tree, states) : null), [tree, states]);
  const nodesById = tree?.nodesById ?? new Map();
  const selectedNode = selectedId ? nodesById.get(selectedId) ?? null : null;
  const selectedState = selectedId ? states.get(selectedId) ?? 'locked' : null;
  const bulkChoice = useMemo(() => bulkKindChoice(tree, [...selectedIds], legend), [tree, selectedIds, legend]);
  const { canTend, tendOpen, setTendOpen, tendDraft, setTendDraft, tendWorking, tendFailure, submitTend } = useRoomTend({ treeId, treeMine: treeMine && !COACH_ON, status, shared, demo, demotion, room, showToast });
  const tablet = useTabletEditing({ tabletEditor, scene, tree, nodesById, selectedNode, projectionRef, selection, editing, onActivate: activateGraphNode });
  const { stopEditing } = tablet;

  // The view: Board or Graph.
  const [boardComposer, setBoardComposer] = useState(null);
  const onLeaveView = useCallback(() => {
    framing.graphRevealRef.current = null;
    dismissToastIf(leavesWithItsView, 'left');
    setBoardComposer(null);
  }, [dismissToastIf]);
  const onViewSwitched = useCallback((next) => {
    if (next === 'board') closeComposer();
    stopEditing();
    collapse();
  }, [closeComposer, stopEditing, collapse]);
  const holder = useRoomHolder({ owner, treeId, account, confirmed: accountConfirmed, lapsed, claims, replica });
  const treeVisit = useTreeVisit({ room, arrival, holder, heldCard: load.card, visitor: !demo && !owner, place: treePlace, route: shared ? '#/t/' : '#/app/', role: loading ? null : who.role, band: breakpoint });
  const view = useRoomView({ treeId, tree, loading, loadError, who, linkedStep: stepAddress.id, carried: treeVisit, scene, graphAvailability, anchors, onLeave: onLeaveView, onSwitched: onViewSwitched });
  const { decidedView, boardActive, canvasView, shownView, boardFacts, boardAwaitsRoadmap, switchView, onSwitchView } = view;
  room.viewRef.current = shownView;

  const graphMulti = canvasView && (selection.multiMode || selectedIds.size + selectedEdges.size > 1);
  const graphMultiRef = useRef(false);
  useEffect(() => {
    if (graphMulti === graphMultiRef.current) return;
    graphMultiRef.current = graphMulti;
    track('roadmap_board_select', { step: graphMulti ? 'start' : 'end', view: 'graph' });
  }, [graphMulti]);
  useEffect(() => { setBoardComposer(null); }, [shownView]);
  useEffect(() => {
    if (decidedView === null || !load.takeForkNote()) return;
    showToast(forkedToast({ count: tree.nodes.length }), { surface: decidedView === 'board' ? 'board' : 'graph', act: 'fork' });
  }, [decidedView]);
  // An Undo of this roadmap's deletion returns here, which says so once its view stands, and once (flow 51).
  const [undoneDeletion] = useState(() => HeldDeletion.of(readNavigation().state));
  useEffect(() => {
    if (decidedView === null || !undoneDeletion?.undone || undoneDeletion.treeId !== treeId) return;
    showToast(t('roadmap.deletion.undone'), { surface: decidedView === 'board' ? 'board' : 'graph', act: 'notice' });
    updateNavigationState(HeldDeletion.without);
  }, [decidedView]);

  // The Board's query, its acts and what a held delete projects.
  const [boardQuery, setBoardQuery] = useState(() => new BoardQuery());
  const [boardQuiet, setBoardQuiet] = useState(0);
  const [boardReveal, setBoardReveal] = useState(null);
  const [boardSelect, setBoardSelect] = useState(null);
  const selectRequestTaken = useCallback((key) => {
    setBoardSelect((current) => current?.key === key ? null : current);
  }, []);
  const crashBoard = useCallback((error) => {
    setBoardSelect(null);
    view.crashBoard(error);
  }, [view.crashBoard]);
  const boardSelectionOpen = phone && boardActive && owner;
  const [boardOverall, setBoardOverall] = useState(null);
  useEffect(() => { setBoardComposer(null); setBoardOverall(null); setBoardReveal(null); setBoardSelect(null); }, [treeId, load.reloadKey]);
  const { syncSnapshot, deviceLine, refusal } = useRoomSyncNotices({ treeId, syncSession, owner, status, lapsed: sessionLapsed || lapsed, phone, openSignInDoor, setBoardQuiet });
  const guide = useRoomGuide({ treeId, tree, who, holder, deviceLine, sessionRef, replica, held: load.guides });
  // The guide's door: an owner's title menu from 744px and roadmap sheet on a phone; a visitor's icon by the title from 744px
  // and row below the head on a phone.
  const switcherShown = owner && !phone && !boardAwaitsRoadmap && !inSubtree;
  const guideDoor = switcherShown ? 'menu' : phone && owner ? 'sheet' : 'icon';
  const guideEntry = guide && !boardAwaitsRoadmap ? (
    <ErrorBoundary fallback={null} onCrash={(error) => reportRoadmapFailure('roadmap-guide', error)}>
      <GuideEntry guide={guide} band={breakpoint} view={boardActive ? 'board' : 'graph'} door={guideDoor} />
    </ErrorBoundary>
  ) : null;
  const revealOnGraph = useCallback((id) => {
    if (selectedIdRef.current !== id) framing.graphRevealRef.current = id;
    else sceneRef.current?.revealNode(id);
    setSelectedId(id);
  }, [setSelectedId]);
  const readEditAuthority = () => {
    const session = sessionRef.current;
    const currentSession = !loading && session?.treeId === treeId && !session.closed ? session : null;
    const ready = Boolean(currentSession?.ready);
    const currentTree = currentSession ? new SkillTree(makeRenderable(currentSession.treeData()).tree) : null;
    const onDevice = holder?.place === 'device' && (replica || new LocalTreeRegistry().onDevice(treeId) !== null);
    const editable = owner && sharedWritesAllowed() && (onDevice || session?.reach !== 'reader') && !session?.closed;
    return { tree: currentTree, ready, editable, session, savingBlocked: !ready || Boolean(session?.rebaselining || session?.discardPending) };
  };
  const { held: boardHeld, acts: boardActs } = useBoardActs({
    readEditAuthority, readInlineDraft: () => draftHost?.store.getSnapshot()?.draft,
    active: boardActive, graphActive: canvasView, owner, treeId, tree,
    progress, query: boardQuery, session: sessionRef.current,
    completeStep: (id, options) => progressActs.complete(id, { ...options, tree: boardTree }),
    restoreStep: (id, snapshot) => progressActs.restore(id, snapshot),
    showToast, setQuery: setBoardQuery, now: Date.now,
    receiptVersion: syncSnapshot?.receiptVersion,
    syncReady: syncSession?.ready,
    dismissInvalidatedToast: () => dismissToastIf((shown) => shown.action?.receipt),
    clearBoardToast: () => dismissToastIf((shown) => shown.surface === 'board' || (shown.surface === 'graph' && shown.act === 'delete')),
    onGraphReveal: revealOnGraph, graphFocusTarget: boardComposer?.opener,
    onReveal: (id) => setBoardReveal((current) => ({ id, key: (current?.key ?? 0) + 1 })),
    onQuiet: () => setBoardQuiet((current) => current + 1),
    openTree: treeVisit.open,
    place: holder?.place ?? null,
    band: breakpoint,
    track, emit, report: reportRoadmapFailure,
  });
  // Attaching, changing and detaching the tree a step opens: the holder's, while the session can take a write, among the
  // trees where the holder's lives (the device's copy where the room reads it, else the server's or this device's). A
  // chosen tree's row stands at once from what the picker knew of it, and a read the server refuses for want of a
  // session is the room's lapse, as a refused write is.
  const pickerTrees = load.heldTrees
    ?? (holder?.place === 'device' ? { list: listDeviceTrees, read: readDeviceTreeCard } : { list: listServerTrees, read: readTreeCard });
  const treeActs = holder !== null && syncSession?.ready && !syncSnapshot?.rebaselining ? {
    view: boardActive ? 'board' : 'graph',
    trees: holder.place === 'device' ? { place: 'device', signedIn: status === 'signed-in', ...pickerTrees } : { place: 'account', ...pickerTrees },
    set: (id, chosen) => {
      if (chosen) load.knowTree(id, chosen);
      return boardActs.setTree(id, chosen?.id ?? '');
    },
    lapsed: () => window.dispatchEvent(new CustomEvent('wm-edit-forbidden', { detail: { code: 'sign-in-required' } })),
  } : null;
  // Coming back from a step's tree lands on that step once the roadmap and its view stand: selected and in view on either one.
  const landedRef = useRef(false);
  useEffect(() => {
    if (landedRef.current || decidedView === null || !tree) return;
    landedRef.current = true;
    if (!tree.nodesById.has(treeVisit.through)) return;
    if (decidedView === 'board') setBoardReveal((current) => ({ id: treeVisit.through, key: (current?.key ?? 0) + 1 }));
    else revealOnGraph(treeVisit.through);
  }, [decidedView, tree]);
  const explainGraphUnavailable = useCallback(() => {
    track('roadmap_graph_unavailable', { band: breakpoint });
    if (phone && !boardHeld) showToast(GRAPH_UNAVAILABLE);
  }, [breakpoint, phone, boardHeld, showToast]);
  const boardTree = useMemo(() => (boardHeld && tree ? boardHeld.projected(tree) : tree), [boardHeld, tree]);
  room.standingTreeRef.current = boardTree;
  const heldGraphModel = useMemo(() => {
    if (!canvasView || !boardHeld || !boardTree || !renderModel) return renderModel;
    const positions = new Map(renderModel.nodes.map((node) => [node.id, { x: node.x, y: node.y }]));
    return boardTree.toRenderModel(positions, domainReading(boardTree, progress).states);
  }, [canvasView, boardHeld, boardTree, renderModel, progress]);
  const graphHeldRef = useRef(false);
  useEffect(() => {
    const held = canvasView && boardHeld !== null;
    if (!held && !graphHeldRef.current) return;
    graphHeldRef.current = held;
    if (heldGraphModel) sceneRef.current?.applyModel(heldGraphModel);
  }, [canvasView, boardHeld, heldGraphModel]);
  const boardStats = useMemo(() => (boardTree ? ShareStats.from(boardTree, domainReading(boardTree, progress).states) : null), [boardTree, progress]);
  const shownStats = boardActive ? { ...boardStats, ...(boardOverall ?? {}) } : shareStats;

  // A step open over either view, and the composer that writes one.
  const stepPage = useStepPage({
    treeId, tree, loading, address: stepAddress, setSelectedId, view, anchors, sceneRef, boardActs, boardTree, setBoardQuery, setBoardSelect,
    viewBranch: (id) => setBoardQuery((query) => query.inBranch(id)),
    onGraphStepOpen: () => { framing.firstFrameRef.current = null; },
  });
  const { detailId, focusLayer } = stepPage;
  const inlineEditor = useInlineStepEditor({ treeId, tree: boardTree, owner, loading, readAuthority: readEditAuthority,
    acts: boardActs, legend, completed, stepId: stepAddress.id });
  const shownDetailId = detailId !== null && boardTree?.nodesById.has(detailId) ? detailId : null;
  // Coach, where the switch has it: in Ask AI's place for an owner, and reading alone for a reader. The demo has none.
  const coach = useRoomCoach(COACH_ON && !demo ? { treeId, tree: boardTree, progress, owner, ready: !loading && Boolean(boardTree), band: breakpoint,
    handles: room, rootRef, held: boardHeld, emit, showToast, openStep: (id) => stepAddress.open(id, 'link'), listTrees: load.listTrees, signIn: openSignInDoor } : null);
  // A proposal's card, its Preview over the Board or the Graph and its review: while Preview stands the room takes no edit.
  const proposals = useRoomProposals(coach, { scene, engine: structure.layoutRef.current?.engine ?? null, leaveStep: () => { if (shownDetailId !== null) stepPage.close(); } });
  const newStepFromBoard = useCallback((door = 'verbs', opener = document.activeElement) => {
    if (!owner || proposals.previewing) return;
    setBoardComposer({ door, view: boardActive ? 'board' : 'tree', opener });
    track('roadmap_board_create', { step: 'open', door, view: boardActive ? 'board' : 'graph' });
  }, [boardActive, owner, proposals.previewing]);
  const shownComposer = owner && boardComposer?.view === (canvasView ? 'tree' : 'board') ? boardComposer : null;
  if (boardComposer !== null && shownComposer === null) setBoardComposer(null);
  const stepCovering = detailId !== null || boardComposer !== null;
  // The owner's landing lines (only their own roadmap's reading has any) on the Board, which says one is shown only while
  // it stands uncovered, and on the open step's page.
  const boardLanded = useMemo(() => ({
    lines: landing.lines,
    shown: boardActive && !stepCovering ? (step) => landing.shown(step, 'board') : null,
  }), [landing, boardActive, stepCovering]);
  const detailLanded = landing.lines.has(shownDetailId) ? landingNote(landing.lines.get(shownDetailId)) : null;
  activationRef.current = (id) => {
    if (!canvasView || stepCovering || selection.multiMode || tablet.aim || !boardTree?.nodesById.has(id)) return;
    sceneRef.current?.claimActivationClick?.();
    stepPage.openFromGraph(id);
  };
  useEffect(() => {
    if (!scene) return;
    if (stepCovering || boardActive) scene.stop();
    else scene.start();
  }, [scene, stepCovering, boardActive]);
  // A step's link opens for anyone only where the roadmap itself does: public, on the server.
  const stepShareUrl = !demo && treeVisibility === 'public' ? treeShareUrl(treeId) : null;

  // The identity row and Graph chrome.
  const phoneGraph = phone && canvasView;
  useEffect(() => {
    if (phoneGraph && selectedId) sceneRef.current?.revealNode(selectedId);
  }, [phoneGraph, selectedId]);
  const forkPresent = (reader || demo) && !demotion?.cardOpen && !inSubtree;
  const forkPillShown = forkPresent && phoneGraph;
  const openGraphFork = () => {
    track('roadmap_verb', { verb: 'fork', door: 'pill', view: 'graph', band: 'phone' });
    setForkOpen(true);
  };
  const verbs = useRowVerbs({ treeId, tree, boardTree, shownStats, view, boardQuery, setBoardQuery, progress, revealOnGraph, room, listTrees: load.listTrees });
  const headVerbs = useHeadVerbs({
    treeId, standing: !loading && Boolean(tree), who, view, shareable: Boolean(tree) && !inSubtree, forkable: !owner && forkPresent,
    canAddStep: owner && boardFacts.loaded, coach, canTend: canTend && owner, graphUnavailable,
    openShare, openFork, openTend: () => setTendOpen(true), openShortcuts: () => setShortcutsOpen(true),
    newStep: (anchor) => newStepFromBoard('verbs', anchor ?? document.activeElement),
    activity, address: stepAddress, graphStepReturnRef: stepPage.graphStepReturnRef, setSelectedId,
    projectionRef, boardTree, completed, showToast, shareOpen: share !== null, tendOpen,
  });
  // What Display shows and narrows: the Board's kinds worn, the Graph's kinds in use, and the Graph's overlays.
  const legendWithCounts = useMemo(() => withCounts(legend, tree?.nodes ?? []), [legend, tree]);
  const kindsWorn = useMemo(() => (boardTree ? kindOptions(boardTree, legend) : []), [boardTree, legend]);
  const kindsInUse = useMemo(() => legendWithCounts.filter((kind) => kind.count > 0).map((kind) => ({ id: kind.id, hue: kind.hue, label: kindName(kind) })), [legendWithCounts]);
  const overlays = useGraphOverlays({ treeId, band: breakpoint });
  const legendShown = canvasView && overlays.legend;
  const minimapShown = canvasView && overlays.minimap;
  const highlightKind = (id) => {
    if (id === null) clearHighlightedKind();
    else if (id !== highlightedKindId) legendKit.onHighlightKind(id);
  };
  const activityOpen = owner && feedVisible;
  const namingStep = Boolean(selectedNode && selectedId === editing.autoFocusNameId && !selectedNode.label.trim());
  const tabletTool = tabletEditor && ['bulk', 'aim', 'remove'].includes(tablet.surface);
  const dockOpen = !phone && (composerOpen || (canvasView && (namingStep || activityOpen || tabletTool)));
  const geometry = useGraphGeometry({
    breakpoint, canvasView, dockOpen, refusal, forkPillShown, graphStepShown: false, scene, selectedId, renderModel,
    toastKey: toast?.key ?? null, tendOpen, activityOpen, legendShown, minimapShown, anchors, framing,
  });
  const { topbarBottom, setTopbarBottom, insets } = geometry;

  // The room's toast, wherever it stands.
  const seat = toastSeat(toast, { canvasView, stepOpen: shownDetailId !== null || Boolean(coach?.covers) });
  useEffect(() => {
    if (toast?.surface === 'graph' && !canvasView) dismissToast();
  }, [toast?.surface, canvasView, dismissToast]);
  const revealGraphToast = () => {
    if (!toast?.reveal) return;
    track('roadmap_board_toast_reveal', { act: toast.act, view: 'graph' });
    revealOnGraph(toast.reveal);
  };
  const undoGraphToast = useCallback(() => {
    const origin = toast?.focusTarget;
    runToastAction(toast);
    requestAnimationFrame(() => {
      if (document.activeElement !== document.body) return;
      if (origin !== document.body && origin?.isConnected && !origin.closest('[inert]')) {
        origin.focus({ preventScroll: true });
        if (document.activeElement === origin) return;
      }
      identityRef.current?.querySelector(CHOSEN_VIEW)?.focus({ preventScroll: true });
    });
  }, [toast, runToastAction]);

  const focusCamera = () => {
    if (scene && tree) scene.focusWorking(selectedIdRef.current ?? frontierTarget(tree, { completed, completedAt }));
  };
  const showAllSteps = () => {
    if (!scene) return;
    scene.fitToView();
    setBounds(scene.getBounds());
  };
  const keyboardCovered = useCallback(() => stepCovering || composerOpen || document.querySelector('[aria-modal="true"]') !== null, [stepCovering, composerOpen]);
  useRoadmapKeys({
    coach, previewing: proposals.previewing, canTend, tendOpen, setTendOpen, desktopEditor, boardActive, band: breakpoint, undo, redo, focusCamera, showAllSteps,
    activityEnabled: headVerbs.activityEnabled && !phone, openActivity: headVerbs.openActivity,
    covered: keyboardCovered,
    activateStep: (event) => {
      if (!canvasView || event.target !== canvasRef.current || selectedIds.size !== 1 || selectedEdges.size !== 0 || selection.multiMode || tablet.aim || tablet.removing || sceneRef.current?.selectedEdge) return false;
      if (!selectedId || !boardTree?.nodesById.has(selectedId)) return false;
      stepPage.openFromGraph(selectedId);
      return true;
    },
    // G follows the switch from 744px, for either role.
    switchViews: !graphUnavailable && !phone && onSwitchView ? () => switchView(boardActive ? 'tree' : 'board') : null,
    toggleShortcuts: () => setShortcutsOpen((visible) => !visible),
    toggleOverlay: (overlay) => overlays.toggle(overlay, 'key'),
    openComposer,
    selectEveryStep: () => selectAll(projectionRef.current?.nodes.map((node) => node.id) ?? []),
    focusFind: () => {
      const find = identityRef.current?.querySelector('.st-board-find-input');
      const folded = identityRef.current?.querySelector('.st-board-find-toggle');
      if (find) find.focus();
      else folded?.click();
      return Boolean(find || folded);
    },
    stepBack: () => {
      if (highlightedKindIdRef.current) clearHighlightedKind();
      else if (selectedIdsRef.current.size > 0 || selectedEdgesRef.current.size > 0) setSelectedId(null);
      else if (sceneRef.current?.selectedEdge) sceneRef.current.selectEdge(null);
      else if (feedSummonedRef.current) headVerbs.closeActivity();
    },
    deleteSelection: () => {
      const edge = sceneRef.current?.selectedEdge;
      if (selectedIdsRef.current.size + selectedEdgesRef.current.size > 1) bulkDelete();
      else if (selectedIdRef.current) deleteSelected();
      else if (edge) {
        handleDeleteEdge(edge.from, edge.to);
        clearEdges();
      } else return false;
      return true;
    },
  });

  const recovery = useMemo(() => {
    if (breakpoint !== 'tablet' || !boardActive || !loadError || shared || demo) return null;
    if (status === 'signed-in' && account?.id) return { place: 'account' };
    if (status !== 'ghost') return null;
    if (replica) return load.card(treeId) ? { place: 'device' } : null;
    try {
      return new LocalTreeRegistry().readList(null).some((row) => row.id === treeId && !row.claimed) ? { place: 'device' } : null;
    } catch (error) {
      return { error };
    }
  }, [breakpoint, boardActive, loadError, shared, demo, status, account?.id, treeId]);
  useEffect(() => {
    if (recovery?.error) reportRoadmapFailure('roadmap-recovery-list', recovery.error, { place: 'device', reason: 'index' });
  }, [recovery]);

  const activityPanel = activityOpen && breakpoint === 'tablet' ? (
    <ActivityPanel top={geometry.activityPanelTop} groups={activity.activityGroups} nodesById={nodesById} onClose={headVerbs.closeActivity} onOpenStep={headVerbs.openActivityStep} />
  ) : null;
  return (
    <TreeDoor.Provider value={treeVisit.open}>
    <div className={`st-root ${panning ? 'panning' : ''}`} ref={rootRef}>
      <div className="st-product-canvas" inert={stepCovering ? '' : undefined} style={{ position: 'absolute', inset: 0, visibility: stepCovering ? 'hidden' : undefined }}>
      <canvas
        tabIndex={canvasView ? 0 : -1}
        data-graph-focus
        aria-label={t('roadmap.step.graphCanvas')}
        ref={canvasRef}
        className={`st-canvas ${hoveredId ? 'st-canvas--hover' : ''} ${decidedView !== null ? 'st-canvas--layer' : ''}`}
        style={boardActive ? { opacity: 0, pointerEvents: 'none' } : undefined}
      />

      {desktopEditor && !replica && (
        <PresenceLayer peersRef={peersRef} scene={scene} canvasRef={canvasRef} sessionRef={sessionRef} selection={selectedId} />
      )}

      {desktopEditor && tree && tree.nodes.length === 0 && !boardActive && <EmptyGraphCard onAddFirstStep={handleCreateRoot} />}

      <div className="st-roadmap-identity-host" ref={identityRef}>
        <ErrorBoundary
          fallback={<RoadmapIdentityFallback view={boardActive ? 'board' : 'tree'} phone={phone} onSwitchView={onSwitchView} graphUnavailable={graphUnavailable} onGraphUnavailable={explainGraphUnavailable} onBottom={setTopbarBottom} />}
          onCrash={(error) => reportRoadmapFailure('roadmap-identity', error)}
        >
          <RoadmapIdentity
            band={breakpoint}
            fullDesktop={fullDesktop}
            view={boardActive ? 'board' : 'tree'}
            role={who.role}
            title={boardAwaitsRoadmap ? undefined : tree?.title}
            loading={boardAwaitsRoadmap && !loadError}
            back={treeVisit.from === null ? null : { title: treeVisit.from.title, onBack: treeVisit.back }}
            switcher={switcherShown ? <TreeSwitcher {...verbs.switcher} guide={guideEntry} /> : null}
            recovery={recovery?.place && <RecoveryTreeSwitcher key={`${account?.id ?? 'device'}:${treeId}`} place={recovery.place} listHeld={load.heldTrees?.list ?? null}
              onPickTree={verbs.identitySheet.onPickTree} onNew={verbs.identitySheet.onNewRoadmap} onBrowse={verbs.identitySheet.onBrowse} />}
            progress={boardAwaitsRoadmap || !shownStats ? null : { done: shownStats.done, total: shownStats.total }}
            onSwitchView={onSwitchView}
            guide={guideDoor === 'icon' && !phone ? guideEntry : null}
            sheetGuide={guideDoor === 'sheet' ? guideEntry : null}
            guideOpen={Boolean(guide?.opened)}
            graphUnavailable={graphUnavailable}
            onGraphUnavailable={explainGraphUnavailable}
            find={!phone && boardFacts.loaded && !boardFacts.empty ? verbs.identityFind : null}
            display={phone || !boardFacts.loaded || boardFacts.empty ? null : (
              <ErrorBoundary key={boardActive ? 'board' : 'graph'} fallback={null} onCrash={(error) => reportRoadmapFailure('roadmap-display', error)}>
                {boardActive
                  ? <BoardDisplay query={boardQuery} worn={kindsWorn} onQuery={setBoardQuery} />
                  : <GraphDisplay kinds={kindsInUse} highlighted={highlightedKindId} onHighlight={highlightKind} overlays={overlays} band={breakpoint} />}
              </ErrorBoundary>
            )}
            sheet={phone && owner && boardFacts.loaded && !inSubtree ? verbs.identitySheet : null}
            onBottom={setTopbarBottom}
          />
        </ErrorBoundary>
      </div>

      {view.boardMounted && (
        <div ref={boardLayerRef} className={`st-view-layer st-view-layer--board ${boardActive ? 'is-active' : ''}`}>
          <ErrorBoundary fallback={graphUnavailable ? undefined : null} onCrash={crashBoard}>
            <Landed.Provider value={boardLanded}>
            <BoardView
              tree={proposals.board?.tree ?? boardTree}
              completed={proposals.board?.completed ?? completed}
              preview={proposals.board?.marks ?? null}
              completedAt={completedAt}
              loading={loading}
              failed={loadError}
              selectedId={selectedId}
              onSelect={stepPage.openFromBoard}
              onAnchor={setSelectedId}
              refusal={stepCovering ? null : refusal}
              deviceLine={phone ? deviceLine : null}
              guide={phone && !owner && boardActive ? guideEntry : null}
              onFork={phone && forkPresent ? openFork : null}
              breakpoint={breakpoint}
              topInset={topbarBottom}
              active={boardActive}
              onRetry={load.retryLoad}
              onShare={owner && !inSubtree ? openShare : undefined}
              onNewStep={owner ? newStepFromBoard : undefined}
              onComplete={owner ? (id, door) => boardActs.complete(id, door) : undefined}
              editable={boardActive && owner}
              onRecolor={owner ? (ids, hue) => boardActs.recolor(ids, hue) : undefined}
              onDelete={owner ? (ids, door) => boardActs.delete(ids, door) : undefined}
              quiet={boardQuiet}
              onDisplayedOverall={setBoardOverall}
              reveal={boardReveal}
              wake={treeVisit.view === 'board' ? treeVisit.through : null}
              selectionOpen={boardSelectionOpen}
              selectRequest={stepAddress.id === null ? boardSelect : null}
              onSelectRequestTaken={selectRequestTaken}
              toast={seat === 'board' ? toast : null}
              onToastShown={toastShown}
              onToastReveal={() => boardActs.revealToast(toast)}
              onToastUndo={() => { runToastAction(toast); focusLayer(); }}
              query={boardQuery}
              onQuery={setBoardQuery}
              legend={legend}
            />
            </Landed.Provider>
          </ErrorBoundary>
          {boardActive && activityPanel}
        </div>
      )}

      {geometry.graphRefusalShown && !stepCovering && (
        <div ref={geometry.attachGraphRefusal} className={`st-graph-refusal${phone ? ' st-graph-refusal--phone' : ''}`}
          style={geometry.graphRefusalStyle}>
          <RefusedSync band={breakpoint} {...refusal} />
        </div>
      )}

      <GraphChrome band={breakpoint} view={canvasView ? 'tree' : 'board'} rowBottom={topbarBottom}
        onTopBottom={geometry.setGraphChromeBottom}
        step={null}
        ctaEcho={demo && ctaEcho}
        onOpenStep={stepPage.openFromGraph}
        onBarBottom={geometry.setGraphBarBottom}
        deviceLine={phone ? deviceLine : null}
        guide={phone && !owner && canvasView ? guideEntry : null}
        cameraRight={phone || !canvasView ? undefined : insets.blocks.at(-1)?.right}
        cameraBottom={phone || !canvasView ? undefined : insets.blocks.at(-1)?.bottom}
        onZoomIn={() => sceneRef.current?.zoomBy(1.2)}
        onZoomOut={() => sceneRef.current?.zoomBy(1 / 1.2)}
        onFocus={focusCamera}
        onShowAll={showAllSteps}
        next={verbs.upNext}
        onFork={forkPresent && phoneGraph ? openGraphFork : undefined} />

      {/* After the Graph's chrome, so the entry the note opens over is already in place when it measures it. */}
      {guide?.opened && (
        <ErrorBoundary fallback={null} onCrash={(error) => {
          reportRoadmapFailure('roadmap-guide', error);
          guide.close();
        }}>
          <GuideNote guide={guide} band={breakpoint} />
        </ErrorBoundary>
      )}

      {canTend && tendOpen && (
        <TendBar
          presentation={phone ? 'docked' : 'overlay'}
          topInset={geometry.tendTopInset}
          working={tendWorking}
          value={tendDraft}
          onChange={setTendDraft}
          failure={tendFailure}
          placeholder={tree?.nodes.length > 0 ? (phone ? ASK_AI_PLACEHOLDER.phone : ASK_AI_PLACEHOLDER.wide) : ASK_AI_PLACEHOLDER.empty}
          examples={tree?.nodes.length > 0 ? [t('roadmap.askAI.exampleRealistic'), t('roadmap.askAI.exampleMissing')] : []}
          onSubmit={submitTend}
          onDismiss={() => setTendOpen(false)}
          portalTarget={rootRef.current?.closest('.wm-shell') ?? document.body}
        />
      )}

      {minimapShown && <Minimap
        nodes={heldGraphModel?.nodes ?? []}
        states={states}
        bounds={bounds}
        subscribeViewport={scene?.subscribeViewport ?? null}
        onPanTo={(x, y) => sceneRef.current?.panTo(x, y)}
      />}

      {legendShown && (
        <div ref={legendDockRef} className={`st-legend-dock${minimapShown ? ' st-legend-dock--over-minimap' : ''}`}>
          <KindLegend
            kinds={legendWithCounts}
            onHide={() => overlays.toggle('legend', 'card')}
            selectedId={highlightedKindId}
            onHighlight={legendKit.onHighlightKind}
            {...(desktopEditor ? {
              onRename: legendKit.onRenameKind,
              onRecolor: legendKit.onRecolorKind,
              onAdd: legendKit.onAddKind,
              onRemove: legendKit.onRemoveKind,
              onDescribe: legendKit.onDescribeKind,
            } : {})}
          />
        </div>
      )}

      {canvasView && activityPanel}
      {activityOpen && phone && <ActivitySheet groups={activity.activityGroups} nodesById={nodesById} onClose={headVerbs.closeActivity} onOpenStep={headVerbs.openActivityStep} />}

      <GraphDocks
        namingStep={namingStep}
        who={who}
        open={dockOpen}
        top={geometry.dockTop}
        canvasView={canvasView}
        tree={tree}
        standingTree={boardTree}
        states={states}
        selection={selection}
        selectedNode={selectedNode}
        selectedState={selectedState}
        progress={progress}
        legend={legend}
        editing={editing}
        progressActs={progressActs}
        tablet={tablet}
        bulkChoice={bulkChoice}
        composer={composerOpen && editing.draftParse ? (
          <PasteComposer
            append
            text={editing.draft}
            onTextChange={editing.setDraft}
            kinds={editing.draftKinds}
            onKindsChange={editing.setDraftKinds}
            parse={editing.draftParse}
            planting={false}
            onClose={closeComposer}
            onPlant={(parse) => graftImported(parse, canvasView ? 'graph' : 'board')}
          />
        ) : null}
        activity={activity}
        onCloseActivity={headVerbs.closeActivity}
        workspaceByNode={workspaceByNode}
        workspaceActions={workspaceActions}
        onJump={revealOnGraph}
        sceneRef={sceneRef}
        hoveredId={hoveredId}
        onLegendPicker={() => overlays.show('legend', 'picker')}
      />

      {demotion && !demotion.cardOpen && (
        <div style={{ position: 'absolute', top: 'calc(max(env(safe-area-inset-top, 0px), 44px) + 8px)', left: '50%', transform: 'translateX(-50%)', zIndex: 21 }}>
          <StatusChip>
            {demotion.edits > 0 ? t('roadmap.demotion.readOnlyKept', { count: demotion.edits }) : t('roadmap.demotion.readOnly')}
          </StatusChip>
        </div>
      )}

      {demotion?.cardOpen && (
        <VisitorNotice
          edits={demotion.edits}
          author={tree?.author}
          onFork={() => {
            track('roadmap_verb', { verb: 'fork', door: 'notice', view: canvasView ? 'graph' : 'board', band: breakpoint });
            setDemotion((d) => d && { ...d, cardOpen: false });
            setForkOpen(true);
          }}
          onDismiss={() => setDemotion((d) => d && { ...d, cardOpen: false })}
          onSignIn={openSignInDoor}
        />
      )}

      {(reader || demo) && (
        <ForkDoor open={forkOpen} presentation={phone ? 'sheet' : 'dialog'} treeId={treeId} signedIn={status === 'signed-in'} stepCount={shareStats?.total} onClose={() => setForkOpen(false)} />
      )}

      {demo && coachAllowed && scene && canvasView && tree && (
        <CoachChip
          scene={scene}
          nodeId={COACHED_NODE_ID}
          onMarkDone={() => {
            track('roadmap_board_complete', { door: 'coach' });
            progressActs.complete(COACHED_NODE_ID);
          }}
          completionCount={demoCompletions}
          covered={keyboardCovered}
          bottomChrome={geometry.phoneGraphBottom}
        />
      )}

      {canvasView && desktopEditor && selectedIds.size + selectedEdges.size > 1 && (
        <GraphSelectionBar
          stepCount={selectedIds.size}
          linkCount={selectedEdges.size}
          choice={bulkChoice}
          onPreviewKind={(hue) => sceneRef.current?.previewKindSet([...selectedIdsRef.current], hue)}
          onRestoreKind={() => sceneRef.current?.restoreKindSet([...selectedIdsRef.current])}
          onRecolor={(hue) => bulkRecolor(hue, { silent: true })}
          onMarkDone={() => progressActs.markDone(selectedIdsRef.current)}
          onPreviewDelete={() => sceneRef.current?.previewDeleteCostSet([...selectedIdsRef.current])}
          onClearDelete={() => sceneRef.current?.clearDeleteCost()}
          onDelete={readEffects(boardTree, [...selectedIds])?.takesEveryStart ? null : bulkDelete}
        />
      )}

      {toast?.surface === 'tend' && (
        <TendToast key={toast.key} toast={toast} overCanvas={canvasView} style={geometry.graphToastStyle}
          onShown={toastShown} onPause={pauseToast} onAct={() => runToastAction(toast)} />
      )}

      {canvasView && ticker.length > 0 && (
        <div className="st-ticker" role="status" aria-live="polite">
          {ticker.map((event) => (
            <div className="st-ticker-item" key={event.id}>
              <ActorAvatar event={event} size={20} />
              <span><EventSentence event={event} node={nodesById.get(event.nodeId) ?? null} /></span>
            </div>
          ))}
        </div>
      )}

      <ShortcutsDialog open={shortcutsOpen} onClose={() => setShortcutsOpen(false)} readOnly={!desktopEditor} owner={owner} view={boardActive ? 'board' : 'graph'} graphAvailable={!graphUnavailable} coach={coach !== null} />

      <ShareDialog
        key={treeId}
        treeId={treeId}
        open={share !== null}
        anchor={share?.anchor ?? null}
        onClose={closeShare}
        visibility={treeVisibility}
        mine={treeMine}
        title={tree?.title ?? ''}
        subtrees={tree?.nodes.some((step) => step.opening?.owned) ?? false}
        onStanceChange={setTreeVisibility}
        writeVisibility={replica ? (id, visibility) => sessionRef.current.setVisibility(visibility) : undefined}
      />

      {loading && !loadError && !boardActive && <div className="st-loading"><span className="st-loading-msg">{GRAPH_LOAD.planting}</span></div>}
      {loadError && !boardActive && (
        <div className="st-load-error">
          <p className="st-loading-msg">{LOAD_ERROR.title}. {LOAD_ERROR.body}</p>
          <div className="st-load-error-actions">
            <Button onClick={load.retryLoad}>{LOAD_ERROR.action}</Button>
            <a href="#/app" className="st-load-error-link">{GRAPH_LOAD.home}</a>
          </div>
        </div>
      )}
      </div>
      {seat === 'room' && (
        <div className={`st-graph-toast${phone ? ' st-graph-toast--phone' : ''}`} style={shownDetailId === null ? geometry.graphToastStyle : undefined}>
          <BoardToast toast={toast} phone={phone} blocked={phone && Boolean(refusal)} onToastShown={toastShown} onToastReveal={revealGraphToast}
            onToastUndo={undoGraphToast} />
        </div>
      )}

      {inlineEditor?.unavailable && <UnavailableStepDraft editor={inlineEditor} phone={phone} onClose={inlineEditor.host.cancel} />}
      {shownDetailId !== null && !inlineEditor?.unavailable && (
        <ErrorBoundary fallback={null} onCrash={stepPage.crash}>
          <StepDetail
            tree={boardTree}
            completed={completed}
            completedAt={completedAt}
            address={stepAddress}
            breakpoint={breakpoint}
            roadmapTitle={tree.title}
            cameFrom={stepAddress.fromPage ? t('roadmap.coach.title') : null}
            editable={owner}
            refusal={refusal}
            landed={detailLanded}
            onLandedShown={() => landing.shown(shownDetailId, 'step')}
            progressBlocked={Boolean(syncSnapshot?.progressBlocked)}
            deletable={deletable(boardTree, [detailId])}
            inlineEditor={owner ? inlineEditor : null}
            treeActs={treeActs}
            stepLink={stepShareUrl && `${stepShareUrl}${hashWithStep('', detailId)}`}
            kindLabel={legend.find((kind) => kind.hue === boardTree.nodesById.get(detailId)?.color)?.label}
            workspace={owner ? workspaceByNode[detailId] ?? emptyWorkspace() : undefined}
            workspaceActions={owner ? workspaceActions : undefined}
            history={activity.selectedHistory}
            onOpenStep={(id, door = 'step') => stepAddress.open(id, door)}
            onBack={stepAddress.back}
            onClose={stepPage.close}
            onComplete={(id) => progressActs.complete(id, { quiet: true })}
            onReset={(id) => progressActs.reset(id)}
            onRestore={(id, snapshot) => {
              setBoardQuiet((current) => current + 1);
              return progressActs.restore(id, snapshot);
            }}
            onOpenInGraph={!graphUnavailable ? stepPage.openInGraph : null}
            onSelect={boardSelectionOpen && deletable(boardTree, [detailId]) ? stepPage.select : null}
            onViewBranch={stepPage.viewBranch}
            onDelete={stepPage.deleteStep}
            onDeletePrompt={(step) => boardActs.deletePrompt(step)}
            onAddStep={tabletEditor ? (id) => requestNavigation({ key: `step:add:${id}`, run: async (tx) => {
              if (await stepAddress.close(tx) === false) return;
              tablet.addStepUnder(id);
            } }) : undefined}
            onConnect={tabletEditor ? (id) => requestNavigation({ key: `step:connect:${id}`, run: async (tx) => {
              if (await stepAddress.close(tx) === false) return;
              tablet.enterAim(id);
            } }) : undefined}
            onNotify={showToast}
            onWithdraw={dismissToastIf}
            onAskCoach={coach ? (id, opener) => coach.summon('step', { stepId: id, opener }) : undefined}
          />
        </ErrorBoundary>
      )}

      {shownComposer !== null && (
        <ErrorBoundary fallback={null} onCrash={(error) => {
          reportRoadmapFailure('roadmap-board-composer', error);
          setBoardComposer(null);
          focusLayer();
        }}>
          <StepComposer key="create" tree={boardTree} completed={completed} legend={legend} band={breakpoint}
            savingBlocked={Boolean(syncSnapshot?.rebaselining)}
            onCreate={(request) => boardActs.create(request)} onClose={() => setBoardComposer(null)} />
        </ErrorBoundary>
      )}

    </div>
    <RoomCoach coach={coach} proposals={proposals.slot} />
    {proposals.chrome}
    </TreeDoor.Provider>
  );
}
