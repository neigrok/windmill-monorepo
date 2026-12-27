import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { edgeKey, parseEdgeKey } from '../scene/edgeKey.js';

// The Graph's selection. The tablet's multi-select mode lives with it; the Board keeps its own in `useStepSelection`.
export function useGraphSelection(sceneRef) {
  const [selectedId, commitSelectedId] = useState(null);
  // Two sets: nodes and edge keys. selectedId / scene.selectedEdge are their size<=1 projections, null once the total exceeds one.
  const [selectedIds, setSelectedIds] = useState(() => new Set());
  const [selectedEdges, setSelectedEdges] = useState(() => new Set());
  const [multiMode, setMultiMode] = useState(false);
  const selectedIdRef = useRef(null);
  const selectedIdsRef = useRef(new Set());
  const selectedEdgesRef = useRef(new Set());
  const drawnRef = useRef(null); // the roadmap as the Graph last drew it

  // Must use projectEdge, not selectEdge: selectEdge's node-clear cascade reads lagging scene.selectedIds and would wipe a still-selected edge.
  const reconcileProjections = useCallback((nodeSet, edgeSet) => {
    const total = nodeSet.size + edgeSet.size;
    commitSelectedId(total === 1 && nodeSet.size === 1 ? [...nodeSet][0] : null);
    sceneRef.current?.projectEdge(total === 1 && edgeSet.size === 1 ? parseEdgeKey([...edgeSet][0]) : null);
  }, []);

  const setSelectedId = useCallback((id) => {
    const nodes = id ? new Set([id]) : new Set();
    setSelectedIds(nodes);
    setSelectedEdges(new Set());
    reconcileProjections(nodes, new Set());
  }, [reconcileProjections]);

  const onSelectionToggle = useCallback((id) => {
    const next = new Set(selectedIdsRef.current);
    if (next.has(id)) next.delete(id); else next.add(id);
    setSelectedIds(next);
    reconcileProjections(next, selectedEdgesRef.current);
  }, [reconcileProjections]);
  const onMarqueeSelect = useCallback((ids, additive) => {
    const next = additive ? new Set(selectedIdsRef.current) : new Set();
    for (const id of ids) next.add(id);
    const nextEdges = additive ? selectedEdgesRef.current : new Set();
    setSelectedIds(next);
    if (!additive) setSelectedEdges(new Set());
    reconcileProjections(next, nextEdges);
  }, [reconcileProjections]);

  const onEdgeToggle = useCallback((edge) => {
    const key = edgeKey(edge.from, edge.to);
    const next = new Set(selectedEdgesRef.current);
    if (next.has(key)) next.delete(key); else next.add(key);
    setSelectedEdges(next);
    reconcileProjections(selectedIdsRef.current, next);
  }, [reconcileProjections]);

  const onEdgePick = useCallback(() => {
    setSelectedIds(new Set());
    setSelectedEdges(new Set());
    commitSelectedId(null);
  }, []);

  const selectAll = useCallback((ids) => {
    const set = new Set(ids);
    setSelectedIds(set);
    setSelectedEdges(new Set());
    reconcileProjections(set, new Set());
  }, [reconcileProjections]);

  const clearEdges = useCallback(() => {
    setSelectedEdges(new Set());
    sceneRef.current?.projectEdge(null);
  }, []);

  const enterMulti = useCallback((id) => {
    setMultiMode(true);
    selectAll([id]);
  }, [selectAll]);

  // The selection as the tablet's editor holds it: its steps, as several where there is more than one, and no links, which
  // the several's bar does not count and its Delete would take.
  const holdSteps = useCallback(() => {
    const ids = [...selectedIdsRef.current];
    setMultiMode(ids.length > 1);
    selectAll(ids);
  }, [selectAll]);

  const endMulti = useCallback(() => setMultiMode(false), []);

  const leaveMulti = useCallback(() => {
    setMultiMode(false);
    setSelectedId(null);
  }, [setSelectedId]);

  const toggleMember = useCallback((id) => {
    if (id === null) {
      setSelectedIds(new Set());
      reconcileProjections(new Set(), new Set());
      return;
    }
    const next = new Set(selectedIdsRef.current);
    if (next.has(id)) next.delete(id); else next.add(id);
    if (next.size === 0) setMultiMode(false);
    setSelectedIds(next);
    reconcileProjections(next, selectedEdgesRef.current);
  }, [reconcileProjections]);

  // What leaves the roadmap the Graph draws leaves the selection, as if let go of by hand, and comes back unselected. A step
  // just added is selected before the roadmap holds it, so only a step that was drawn can leave.
  const follow = useCallback((tree) => {
    const drawn = drawnRef.current;
    drawnRef.current = tree;
    if (!drawn || !tree) return;

    const links = new Set(tree.edges.map((edge) => edgeKey(edge.from, edge.to)));
    const nextIds = new Set([...selectedIdsRef.current].filter((id) => tree.nodesById.has(id) || !drawn.nodesById.has(id)));
    const nextEdges = new Set([...selectedEdgesRef.current].filter((key) => links.has(key)));
    if (nextIds.size === selectedIdsRef.current.size && nextEdges.size === selectedEdgesRef.current.size) return;

    if (nextIds.size === 0) setMultiMode(false);
    setSelectedIds(nextIds);
    setSelectedEdges(nextEdges);
    reconcileProjections(nextIds, nextEdges);
  }, [reconcileProjections]);

  // Leaving the Graph ends a multi-select and folds a mixed selection back to its one step.
  const collapse = useCallback(() => {
    if (multiMode) {
      setMultiMode(false);
      setSelectedIds(new Set());
      reconcileProjections(new Set(), new Set());
      return;
    }
    if (selectedIdsRef.current.size + selectedEdgesRef.current.size > 1) setSelectedId(selectedIdRef.current);
  }, [multiMode, reconcileProjections, setSelectedId]);

  useLayoutEffect(() => { selectedIdRef.current = selectedId; }, [selectedId]);
  useLayoutEffect(() => { selectedIdsRef.current = selectedIds; }, [selectedIds]);
  useLayoutEffect(() => { selectedEdgesRef.current = selectedEdges; }, [selectedEdges]);

  // setSelectedSet sweeps the whole array: it is the authority for the GPU highlight.
  useEffect(() => {
    sceneRef.current?.setSelection(selectedId);
    sceneRef.current?.setSelectedSet(selectedIds);
    sceneRef.current?.setSelectedEdges(selectedEdges);
  }, [selectedId, selectedIds, selectedEdges]);

  return {
    selectedId, selectedIds, selectedEdges, multiMode,
    selectedIdRef, selectedIdsRef, selectedEdgesRef,
    setSelectedId, selectAll, clearEdges, onSelectionToggle, onMarqueeSelect, onEdgeToggle, onEdgePick,
    enterMulti, holdSteps, endMulti, leaveMulti, toggleMember, follow, collapse,
  };
}
