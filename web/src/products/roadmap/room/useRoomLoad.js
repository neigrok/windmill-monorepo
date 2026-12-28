import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSyncSession } from '../../../platform/sync/react.js';
import { plantedToast, welcomeBackToast } from '../copy.js';
import { DEMO_TREE_ID } from '../demo/demoStage.js';
import { filedRoadmaps } from '../folders/roadmapGroups.js';
import { layoutNameFrom, loadLayoutEngine } from '../layout/index.js';
import { Openings } from '../model/Opening.js';
import { SkillTree } from '../model/SkillTree.js';
import { domainReading } from '../model/domainReads.js';
import { deviceOwner } from '../persistence/deviceOwner.js';
import { PlaceStore } from '../persistence/PlaceStore.js';
import { ReturnLedger } from '../persistence/ReturnLedger.js';
import { peekBorn, takePlantNote } from '../persistence/ViewPrefs.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { frontierTarget, opensOnFrontier, viewportInsets } from '../graph/viewport.js';
import { track } from '../../../telemetry/beacon.js';
import { OPENING_MARKS } from './openingMarks.js';
import { ReplicaReading } from './ReplicaReading.js';

// A saved camera the layout and its format still mean, and the step that place remembered if the tree still holds it.
function savedPlace(place, seed) {
  const returning = place?.treeId === seed.id ? place : null;
  const camera = returning?.camera && [returning.camera.x, returning.camera.y, returning.camera.zoom].every(Number.isFinite) ? returning.camera : null;
  const selection = returning?.selectedId && seed.nodes.some((node) => node.id === returning.selectedId) ? returning.selectedId : null;
  return { camera, selection };
}

// From the door to a live room: the reading of the device's copy through the sync engine (`ReplicaReading`), the demo as a
// reader's, then domain, layout and the first view, then the reading follows each change; a retry runs it again.
export function useRoomLoad({ treeId, accountId, demo, shared, breakpoint, placeKept, room, scene, framing, structure, progressActs, activity, legend, workspace, selection, showToast, dismissToast, desktopEditorRef, onRemoteProgress, onLanding }) {
  const { sceneRef, sessionRef, replicaRef, projectionRef, treeRef, seedRef } = room;
  const roadmap = useSyncSession('roadmap');
  const [placeStore] = useState(() => new PlaceStore());
  const [returnLedger] = useState(() => new ReturnLedger());
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);
  const [treeVisibility, setTreeVisibility] = useState(null); // 'private'|'public'|null
  const [treeMine, setTreeMine] = useState(false);
  const [treePlace, setTreePlace] = useState(null); // where the tree sits among the trees as its reading says; null where it says nothing
  const [syncSession, setSyncSession] = useState(null);
  const [guides, setGuides] = useState(null); // the guides above the tree as the replica holds them; null until read
  const [filed, setFiled] = useState(null); // the person's folders and the one the tree is in; null until read, and for a reader
  const accountAtLoad = useRef(null);
  const plantNoteRef = useRef(null); // null until read; survives StrictMode’s double effect
  const readingRef = useRef(null);
  const loadToldRef = useRef(false); // the visit has told why its roadmap cannot be shown (`roadmap_load`), whatever readings it runs
  const [reported] = useState(() => new Set()); // the server's reads of the roadmap that failed and reported this visit
  const latest = useRef(null);
  latest.current = { structure, onRemoteProgress, onLanding };
  const { layoutRef } = structure;
  const { selectedId, selectedIdRef, setSelectedId } = selection;

  useEffect(() => {
    let cancelled = false;
    const wanted = new AbortController();
    const { signal } = wanted;
    setLoading(true);
    setLoadError(false);
    setSelectedId(null);
    setTreeVisibility(null);
    setTreeMine(false);
    setTreePlace(null);
    setGuides(null);
    setFiled(null);
    framing.firstFrameRef.current = null;
    if (plantNoteRef.current === null) plantNoteRef.current = takePlantNote();
    const reading = new ReplicaReading({ treeId, demo, room, say: showToast, session: roadmap, toldRef: loadToldRef, reported });
    readingRef.current = reading;
    replicaRef.current = reading;

    async function loadTree() {
      await reading.settleHolder();
      if (cancelled) return;
      accountAtLoad.current = deviceOwner();
      const layoutName = layoutNameFrom(window.location);
      const layout = await loadLayoutEngine(layoutName);
      if (cancelled) return;
      layoutRef.current = { requestedName: layoutName, name: layout.constructor.layoutName, engine: layout };
      const read = await reading.read({ signal });
      if (cancelled) return;
      if (!read) {
        setLoadError(true);
        setLoading(false);
        return;
      }
      const { seed, overlay } = read;
      const owner = seed.mine === true && !shared && !demo;
      const sits = seed.place ?? null;
      const nextTree = new SkillTree(seed);
      const { states, completed } = domainReading(nextTree, overlay);

      const remembers = !demo && desktopEditorRef.current;
      const sinceIds = ReturnLedger.since(completed, remembers ? returnLedger.load(seed.id) : null, states);
      const born = owner && peekBorn(seed.id);
      // Where the person left this roadmap under a layout engine: the camera and the step that place remembered.
      const keptPlace = (layoutUsed) => savedPlace(placeKept ? placeStore.load(layoutUsed) : null, seed);
      const arrivalSummary = born
        ? plantedToast({ quest: plantNoteRef.current.quest, count: seed.nodes.length, done: [...states.values()].filter((state) => state === 'complete').length })
        : null;
      // The Graph's first picture of a tree, laid out and handed to the scene with the camera the room opens it on, the
      // place kept under the layout it used. Drawn after the Board painted, it hands the scene again what the room told it
      // while it held no picture (the states, the arcs, the selection and a Coach preview standing over it) and keeps the
      // step the person has open as the place's; answers the place it read.
      const drawGraph = (shown, marks, { late }) => {
        const shownStates = domainReading(shown, marks).states;
        const positions = structure.layoutPositions(shown);
        const place = keptPlace(layoutRef.current.name);
        const onFrontier = opensOnFrontier({ savedCamera: place.camera, owner, born, stepCount: seed.nodes.length });
        const model = shown.toRenderModel(positions, shownStates);
        const mountedScene = sceneRef.current;
        const preview = late ? mountedScene?.preview ?? null : null;
        if (sinceIds.length) mountedScene?.armReturnRecap(sinceIds, welcomeBackToast({ count: sinceIds.length }));
        if (onFrontier) mountedScene?.suppressArrival();
        if (arrivalSummary) mountedScene?.setArrivalSummary(arrivalSummary);
        mountedScene?.setModel(model);
        if (place.camera) mountedScene?.restoreViewpoint(place.camera);
        if (onFrontier && mountedScene) {
          const target = frontierTarget(shown, marks, { selectedId: place.selection });
          mountedScene.setViewportInsets(framing.insetsRef.current ?? viewportInsets({ breakpoint, dockOpen: !!place.selection && placeKept }));
          mountedScene.focusWorking(target, { instant: true });
          framing.firstFrameRef.current = { id: target, at: Date.now(), camera: mountedScene.getViewpoint() };
        }
        if (late && mountedScene) {
          mountedScene.applyStates(shownStates);
          workspace.pushArcs();
          mountedScene.setSelection(selection.selectedIdRef.current);
          mountedScene.setSelectedSet(selection.selectedIdsRef.current);
          mountedScene.setSelectedEdges(selection.selectedEdgesRef.current);
          if (preview) mountedScene.showPreview(preview);
        }
        const selectedId = late ? selection.selectedIdRef.current : place.selection;
        if (placeKept && mountedScene) placeStore.save({ treeId: seed.id, layout: layoutRef.current.name, camera: mountedScene.getViewpoint(), selectedId });
        performance.mark(OPENING_MARKS.graphLaidOut);
        return { picture: { model, bounds: mountedScene?.getBounds() ?? null }, place };
      };
      const boardFirst = room.opensRef.current?.({ owner, reader: !demo && seed.mine !== true, empty: nextTree.nodes.length === 0 }) === 'board';
      // A held picture that cannot be drawn stops the room as a load that fails does.
      structure.holdPicture(boardFirst ? () => {
        try {
          return drawGraph(treeRef.current, progressActs.snapshot, { late: true }).picture;
        } catch (error) {
          if (!cancelled) failed(error);
          return null;
        }
      } : null);
      const drawn = boardFirst ? null : drawGraph(nextTree, overlay, { late: false });
      const place = drawn?.place ?? keptPlace(layoutRef.current.name);

      projectionRef.current = seed;
      treeRef.current = nextTree;
      seedRef.current = seed;
      progressActs.adoptLoaded(overlay);
      activity.seedActivity({ tree: nextTree, states, completedAt: overlay.completedAt, serverActivity: read.serverActivity ?? [] });
      structure.install(nextTree, drawn?.picture ?? null);
      setTreeVisibility(seed.visibility ?? null);
      setTreeMine(seed.mine ?? false);
      setTreePlace(sits);
      setGuides(read.guides ?? null);
      setFiled(read.filed ?? null);
      workspace.adoptWorkspaces(read.workspace ?? {});
      legend.hydrateLegend(seed.id, nextTree.nodes, seed.kinds ?? null);
      workspace.pushArcs();
      if (place.selection) setSelectedId(place.selection);
      // A load that could not read a tree one of its steps opens does not know what stands complete, so it leaves the ledger as it was.
      if (remembers && Openings.known(nextTree.nodes) !== 'unread') returnLedger.save(seed.id, { completed: [...completed], at: Date.now() });
      setLoading(false);
      if (shared && seed.id === DEMO_TREE_ID) track('demo_open', { treeId: seed.id });

      reading.follow({
        onTree: (shown) => {
          latest.current.structure.onTreeChanged(shown);
          workspace.pushArcs();
        },
        onProgress: (remote) => latest.current.onRemoteProgress(remote),
        onWorkspace: (byNode) => {
          workspace.adoptWorkspaces(byNode);
          workspace.pushArcs();
        },
        onGuides: setGuides,
        onFiled: (next) => setFiled((held) => (JSON.stringify(held) === JSON.stringify(next) ? held : next)),
        onLanding: (lines) => latest.current.onLanding(lines),
        onActivity: activity.addServerActivity,
      });
      setSyncSession(reading.status);
    }

    // The repository reports its own transport failures; anything else that stops the load reports `roadmap-load`.
    function failed(error) {
      console.warn('[tree] load failed', treeId, error);
      reportRoadmapFailure('roadmap-load', error);
      setLoadError(true);
      setLoading(false);
    }
    loadTree().catch((error) => {
      if (!cancelled) failed(error);
    });
    return () => {
      // A room left before its held picture was drawn draws it as it goes, so the place it keeps is the one an opening
      // that drew it would have kept.
      structure.drawPicture();
      cancelled = true;
      wanted.abort();
      dismissToast('left');
      reading.close();
      readingRef.current = null;
      replicaRef.current = null;
      sessionRef.current?.close();
      sessionRef.current = null;
      setSyncSession(null);
    };
  }, [reloadKey, treeId, demo, dismissToast, roadmap]);

  useEffect(() => {
    if (!accountId) accountAtLoad.current = null;
  }, [accountId]);

  // A sign-in can arrive before or after the first unavailable read settles.
  useEffect(() => {
    if (loadError && accountId && accountAtLoad.current !== accountId) setReloadKey((key) => key + 1);
  }, [accountId, loadError]);

  useEffect(() => {
    if (!scene || !placeKept) return undefined;
    let timer = null;
    const unsubscribe = scene.subscribeViewport(() => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!seedRef.current || structure.pictureHeld()) return;
        placeStore.save({ treeId, layout: layoutRef.current.name, camera: scene.getViewpoint(), selectedId: selectedIdRef.current });
      }, 400);
    });
    return () => { clearTimeout(timer); unsubscribe(); };
  }, [scene, treeId, placeKept]);

  useEffect(() => {
    // A camera the Graph has not framed yet is no place to keep: the held picture keeps its own once drawn.
    if (!sceneRef.current || !placeKept || loading || !seedRef.current || structure.pictureHeld()) return;
    placeStore.save({ treeId, layout: layoutRef.current.name, camera: sceneRef.current?.getViewpoint?.() ?? null, selectedId });
  }, [selectedId, loading, treeId, placeKept]);

  // What the planting door left for a fresh fork, read once; the room says it when its view is decided.
  const takeForkNote = useCallback(() => {
    if (!plantNoteRef.current?.forked) return false;
    plantNoteRef.current = { ...plantNoteRef.current, forked: false };
    return true;
  }, []);

  // The account's roadmaps as the replica keeps them, the open room's switcher's list, each saying the folder it is in
  // (`filedTrees`), and Coach's (`listTrees`); and the person's roadmaps as the recovery switcher reads its list and
  // the tree picker the roadmaps a step may open: not authoritative before the device's copy opens, when it cannot say
  // which are theirs, the copy's failure already told. An address of one of them is read there, and any other from the
  // copy too, by a reading of its own that subscribes the roadmap while it reads it, as a reader's room does: one
  // reading an address at a time, whose answer every read of that address asks while it is out shares. What the death
  // of a roadmap takes from the others is read there too, null before the copy opens.
  const listTrees = useCallback(async () => readingRef.current?.list() ?? [], []);
  const filedTrees = useCallback(async () => {
    const grouped = readingRef.current?.groupedList();
    return grouped ? filedRoadmaps(grouped) : [];
  }, []);
  const card = useCallback((id) => readingRef.current?.card(id) ?? null, []);
  const heldTrees = useMemo(() => {
    const asked = new Map();
    const authoritative = (rows) => (rows === null ? { rows: [], authoritative: false } : { rows, authoritative: true });
    return {
      list: async () => authoritative(readingRef.current?.list() ?? null),
      openable: async (from) => authoritative(readingRef.current?.openable(from) ?? null),
      openersOf: (id) => readingRef.current?.openersOf(id) ?? null,
      read: async (id) => {
        const held = readingRef.current?.card(id) ?? null;
        if (held) return held;
        if (!asked.has(id)) {
          const address = new ReplicaReading({ treeId: id, session: roadmap });
          asked.set(id, address.readCard().finally(() => {
            asked.delete(id);
            address.close();
          }));
        }
        return asked.get(id);
      },
    };
  }, [roadmap]);

  return {
    loading, loadError, reloadKey, syncSession, treeVisibility, setTreeVisibility, treeMine, treePlace, takeForkNote, guides, filed,
    listTrees, filedTrees, card, heldTrees,
    retryLoad: useCallback(() => setReloadKey((key) => key + 1), []),
  };
}
