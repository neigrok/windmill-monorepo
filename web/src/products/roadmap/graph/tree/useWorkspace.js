// A step's workspace: every edit goes through the replica's workspace door, and the sub-task gauges ride out to the scene
// as arcs. A roadmap the read gives no workspaces for is seated from what this device's old store holds of it.

import { useCallback, useEffect, useRef, useState } from 'react';
import { WorkspaceStore } from '../../persistence/WorkspaceStore.js';
import { arcFraction } from '../../model/NodeWorkspace.js';

export function useWorkspace({ sceneRef, treeRef, replicaRef }) {
  const [workspaceByNode, setWorkspaceByNode] = useState(() => ({})); // { nodeId: workspace } — sub-tasks, note, links
  const workspaceByNodeRef = useRef({}); // nodeId → workspace; the fresh read for arc pushes

  useEffect(() => { workspaceByNodeRef.current = workspaceByNode; }, [workspaceByNode]);

  // Nodes absent from the map mean no arc. Reads the fresh ref, so it can fire right after a commit. A step that opens a
  // tree gauges that tree in place of its sub-tasks, and draws none where there is nothing to count.
  const pushArcs = useCallback(() => {
    const arcs = new Map();
    for (const [nodeId, ws] of Object.entries(workspaceByNodeRef.current)) {
      const fraction = arcFraction(ws);
      if (fraction !== null) arcs.set(nodeId, fraction);
    }
    for (const step of treeRef.current?.nodes ?? []) {
      if (!step.opening) continue;
      if (step.opening.gauge === null) arcs.delete(step.id);
      else arcs.set(step.id, step.opening.gauge);
    }
    sceneRef.current?.setArcs?.(arcs);
  }, [sceneRef, treeRef]);

  // Seats the saved workspaces for a freshly-loaded tree; the caller pushes the arcs once the model is applied.
  const hydrateWorkspaces = useCallback((treeId) => {
    const saved = new WorkspaceStore().load(treeId) ?? {};
    workspaceByNodeRef.current = saved;
    setWorkspaceByNode(saved);
  }, []);

  // Seats the workspaces the replica holds, as it holds them now; the caller pushes the arcs.
  const adoptWorkspaces = useCallback((byNode) => {
    workspaceByNodeRef.current = byNode;
    setWorkspaceByNode(byNode);
  }, []);

  // Where an edit goes: the replica's workspace door, whose overlay the room then seats (none on a roadmap someone else
  // owns).
  const writes = useCallback(() => replicaRef.current?.writes?.workspace ?? null, []);

  // A check moves only the gauge: the step's progress is the person's own Complete, never the checklist's.
  const onAddSubtask = useCallback((nodeId, label) => { writes()?.addSubtask(nodeId, label); pushArcs(); }, [writes, pushArcs]);
  const onToggleSubtask = useCallback((nodeId, subtaskId) => { writes()?.toggleSubtask(nodeId, subtaskId); pushArcs(); }, [writes, pushArcs]);
  const onEditSubtask = useCallback((nodeId, subtaskId, label) => writes()?.editSubtask(nodeId, subtaskId, label), [writes]);
  const onDeleteSubtask = useCallback((nodeId, subtaskId) => { writes()?.deleteSubtask(nodeId, subtaskId); pushArcs(); }, [writes, pushArcs]);
  const onSetNote = useCallback((nodeId, markdown) => writes()?.setNote(nodeId, markdown), [writes]);
  const onAddLink = useCallback((nodeId, rawUrl) => writes()?.addLink(nodeId, rawUrl), [writes]);
  const onDeleteLink = useCallback((nodeId, linkId) => writes()?.deleteLink(nodeId, linkId), [writes]);

  return {
    workspaceByNode,
    hydrateWorkspaces,
    adoptWorkspaces,
    pushArcs,
    onAddSubtask,
    onToggleSubtask,
    onEditSubtask,
    onDeleteSubtask,
    onSetNote,
    onAddLink,
    onDeleteLink,
  };
}
