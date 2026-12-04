import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { layoutTree } from '../layout/index.js';
import { SkillTree } from '../model/SkillTree.js';
import { domainReading } from '../model/domainReads.js';
import { makeRenderable } from '../model/renderableGraph.js';
import { GRAPH_TOAST, cycleToast } from '../copy.js';

const NO_BOUNDS = { minX: 0, minY: 0, maxX: 0, maxY: 0 };
// How long a held picture waits for an idle moment, from the Board's first paint, before it is drawn all the same.
const IDLE_PICTURE_MS = 2000;

// From a changed roadmap to the picture: validate the DAG, lay it out and hand the scene its model. A room that opens on the
// Board holds the Graph's first picture (`holdPicture`) and draws it once the Board has painted (`drawWhenIdle`), or at
// once where the Graph is shown first (`drawPicture`); until then a change reaches the tree, and the picture drawn later
// is the tree's as it stands.
export function useGraphStructure({ room, progressActs, showToast, syncLegendFromTree }) {
  const { projectionRef, sceneRef, treeRef } = room;
  const [tree, setTree] = useState(null);
  const [renderModel, setRenderModel] = useState(null);
  const [bounds, setBounds] = useState(NO_BOUNDS);
  const layoutRef = useRef(null); // the requested engine, and the name of the engine that produced the current picture
  const layoutCacheRef = useRef({ signature: '', result: null });
  const invalidRef = useRef(false);
  const pictureRef = useRef(null); // the Graph's first picture of the open tree, while it is held
  const drawByRef = useRef(null); // the moment a held picture is drawn by, however often the tree changes meanwhile

  // Everything a layout reads: the engine, the DAG and order (the trunk), color and createdAt (trunk election and
  // sibling ties) — and the label only for an engine that reserves each caption's box, so a rename never re-runs the
  // others.
  const layoutPositions = useCallback((nextTree) => {
    const { requestedName, engine } = layoutRef.current;
    const readsCaptions = engine.constructor.readsCaptions;
    const rows = nextTree.allNodes.map((node) => JSON.stringify([
      node.id, [...node.prerequisites].sort(), node.order ?? '', node.color ?? '', node.createdAt ?? null,
      readsCaptions ? node.label : '',
    ]));
    const signature = `${requestedName}|${rows.sort().join('|')}`;
    if (layoutCacheRef.current.signature !== signature) {
      layoutCacheRef.current = { signature, result: layoutTree(engine, nextTree) };
    }
    const result = layoutCacheRef.current.result;
    layoutRef.current.name = result.name;
    sceneRef.current?.setReorderHint(result.engine.constructor.reorder);
    return new Map(result.positions);
  }, []);

  // Every structural edit and undo/redo funnels through here; new SkillTree re-validates the DAG.
  const syncStructure = useCallback(() => {
    const projection = projectionRef.current;
    const sceneNow = sceneRef.current;
    if (!projection) return;

    // A concurrent edit can leave a cycle: render without those edges and surface it.
    let nextTree;
    let cycles = null;
    try {
      nextTree = new SkillTree(projection);
    } catch {
      const renderable = makeRenderable(projection);
      nextTree = new SkillTree(renderable.tree);
      cycles = renderable.cycles;
    }

    // A held picture is drawn from the tree as it stands then. A tree no engine can lay out keeps the picture it has: the
    // edit lives on the device's copy and the next one retries.
    if (!pictureRef.current) {
      let positions;
      try {
        positions = layoutPositions(nextTree);
      } catch (error) {
        console.error('[layout] the edit could not be laid out; the picture is one step behind', error);
        showToast(GRAPH_TOAST.undrawnEdit, { act: 'notice' });
        return;
      }
      const nextStates = domainReading(nextTree, progressActs.snapshot).states;
      const model = nextTree.toRenderModel(positions, nextStates);
      sceneNow?.applyModel(model);
      setRenderModel(model);
      setBounds(sceneNow?.getBounds() ?? null);
    }
    treeRef.current = nextTree;
    setTree(nextTree);

    const invalid = !!(cycles && cycles.length > 0);
    if (invalid && !invalidRef.current) {
      const labelOf = (id) => projection.nodes.find((n) => n.id === id)?.label || id;
      const ring = cycles[0];
      console.log('[loose] rendering invalid graph, cycles:', cycles);
      showToast(cycleToast({ ring: [...ring, ring[0]].map(labelOf) }), { act: 'notice' });
    }
    invalidRef.current = invalid;
  }, [layoutPositions, showToast]);

  const onTreeChanged = useCallback((treeData) => {
    if (!projectionRef.current) return;
    projectionRef.current = treeData;
    syncStructure();
    syncLegendFromTree(treeData);
  }, [syncStructure, syncLegendFromTree]);

  // The tree the room opened and the Graph's picture of it, `{ model, bounds }`, or null while that picture is held.
  const install = useCallback((nextTree, picture) => {
    setTree(nextTree);
    setRenderModel(picture?.model ?? null);
    setBounds(picture ? picture.bounds : NO_BOUNDS);
  }, []);

  // `draw` draws the Graph's first picture of the tree as it then stands and answers `{ model, bounds }`, or null where it
  // could not, which it has said.
  const holdPicture = useCallback((draw) => {
    pictureRef.current = draw;
    drawByRef.current = null;
  }, []);

  const pictureHeld = useCallback(() => pictureRef.current !== null, []);

  const drawPicture = useCallback(() => {
    const draw = pictureRef.current;
    if (!draw) return;
    pictureRef.current = null;
    const picture = draw();
    if (!picture) return;
    setRenderModel(picture.model);
    setBounds(picture.bounds);
  }, []);

  // Draws a held picture once the page is idle after the Board's paint, and at most `IDLE_PICTURE_MS` after the first time
  // it was asked; answers how to call it off.
  const drawWhenIdle = useCallback(() => {
    if (!pictureRef.current) return undefined;
    drawByRef.current ??= performance.now() + IDLE_PICTURE_MS;
    const timeout = Math.max(0, drawByRef.current - performance.now());
    if (globalThis.requestIdleCallback) {
      const idle = requestIdleCallback(drawPicture, { timeout });
      return () => cancelIdleCallback(idle);
    }
    let timer = null;
    const frame = requestAnimationFrame(() => { timer = setTimeout(drawPicture, 0); });
    return () => { cancelAnimationFrame(frame); clearTimeout(timer); };
  }, [drawPicture]);

  // A room that leaves draws its held picture first, while its scene still stands: the room's hooks after this one take
  // the scene down as they leave.
  useLayoutEffect(() => () => drawPicture(), [drawPicture]);

  const reorderHint = useCallback(() => layoutCacheRef.current.result?.engine.constructor.reorder ?? 'none', []);

  return { tree, renderModel, bounds, setBounds, layoutRef, layoutPositions, reorderHint, install, holdPicture, pictureHeld, drawPicture, drawWhenIdle, onTreeChanged };
}
