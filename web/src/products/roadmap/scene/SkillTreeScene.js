// Orchestrator for the hand-rolled WebGL2 renderer: the GL context, the 2D camera, the node/connector batches and the DOM overlays above them.
import { ARRIVAL_MIN_STEPS, NODE_SIZE, WORKING_ZOOM, nodeTier, TIER_COMPLETE, DEFAULT_NODE_COLOR, sceneTheme, isNightFor } from '../theme.js';
import { SpatialGrid } from '../model/SpatialGrid.js';
import { CeremonyDirector } from '../ceremony/CeremonyDirector.js';
import { Camera2D } from './Camera2D.js';
import { familyCentre, focusFrame } from './framing.js';
import { NodeBatch } from './NodeBatch.js';
import { ConnectorBatch } from './ConnectorBatch.js';
import { IconAtlas } from './IconAtlas.js';
import { LabelOverlay, IconOverlay, ICON_DOM_START, ICON_DOM_FULL } from './NodeOverlay.js';
import { AffordanceLayer } from './AffordanceLayer.js';
import { ArrivalChevron } from './ArrivalChevron.js';
import { EdgeChrome } from './EdgeChrome.js';
import { MarqueeOverlay } from './MarqueeOverlay.js';
import { ReorderSlot } from './ReorderSlot.js';
import { reorderPlan, seatOn } from './input/reorderGeometry.js';
import { edgeKey } from './edgeKey.js';
import { createTextureFromCanvas } from './glcore.js';
import { hitTest as pickAt } from './picking.js';
import { InputController } from './input/InputController.js';
import { NavigateTool, PreviewTool, ReadOnlyTool } from './input/tools.js';
import { ProposalMarks } from './ProposalMarks.js';

const SPATIAL_CELL_SIZE = NODE_SIZE * 2;
const PAN_SETTLE_MS = 200;
const EDGE_PICK_RADIUS = 12; // screen px
const MAX_FRAME_DELTA = 0.1;
const ICON_ZOOM_START = 0.5;
const ICON_ZOOM_FULL = WORKING_ZOOM; // the baked glyph is whole exactly at the working view
const SETTLE_MS = 520;
const SETTLE_MIN_DELTA = 2; // world units
const SETTLE_STAGGER_MS = 120;
const AUTO_FRAME_IDLE_S = 2;
const AUTO_FRAME_EXPIRY_S = 10;
const AUTO_FRAME_MAX_ZOOM_OUT = 0.82;
const AUTO_FRAME_PAD = NODE_SIZE * 2; // world units
const PREVIEW_AIR = NODE_SIZE * 2; // world units a marked step keeps from the view's edge under a preview

function hexRgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

export class GraphUnavailable extends Error {}

export class SkillTreeScene {
  constructor(canvas, options = {}) {
    this.canvas = canvas;
    this.options = options;
    this.readOnly = true; // until `takeUpEditing`

    const gl = canvas.getContext('webgl2', { antialias: true, alpha: false, premultipliedAlpha: false });
    if (!gl) throw new GraphUnavailable('WebGL2 is not available');
    this.gl = gl;
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.theme = sceneTheme(isNightFor(canvas));
    this.clearColor = hexRgb(this.theme.BACKGROUND.canvas);

    this.camera = new Camera2D({ workingZoom: options.workingZoom });
    this.nodeBatch = new NodeBatch(gl, this.theme);
    this.connectorBatch = new ConnectorBatch(gl, this.theme);
    this.labelOverlay = new LabelOverlay(canvas, this.theme);
    this.iconOverlay = new IconOverlay(canvas, this.theme);
    this.affordanceLayer = null;
    this.edgeChrome = null;
    this.marqueeOverlay = null;
    this.reorderSlot = null;
    this.reorder = null; // { id, centre, radius, homeAngle, siblings, homeX, homeY }
    this.reorderHint = options.reorderHint ?? 'none'; // the active layout engine's static hint; 'ring' and 'parent-arc' arm the angular gesture

    // The room's data-theme can flip live (the appearance setting, or a room that pins its own); every cached colour follows.
    this.themeObserver = new MutationObserver(() => this.applyTheme());
    this.themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'], subtree: true });

    this.motionQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
    this.motion = this.motionQuery.matches ? 0 : 1;
    this.applyMotion = () => { this.motion = this.motionQuery.matches ? 0 : 1; };
    this.motionQuery.addEventListener('change', this.applyMotion);

    this.renderModel = null;
    this.nodesById = new Map();
    this.spatialGrid = null;
    this.iconAtlas = null;
    this.iconTexture = null;
    this.selectedId = null; // size<=1 projection of selectedIds
    this.selectedIds = new Set();
    this.hoveredId = null;
    this.selectedEdge = null;
    this.selectedEdges = new Set(); // edge keys
    this.hoveredEdge = null;
    this.lastArcs = new Map();

    this.viewportListeners = new Set();
    this.panning = false;
    this.panSettleTimer = null;
    this.running = false;
    this.elapsedSeconds = 0;
    this.lastFrameTime = null;
    this.rafHandle = null;
    this.overlaysDirty = false;

    this.director = new CeremonyDirector({
      nodes: this.nodeBatch,
      edges: this.connectorBatch,
      camera: this.camera,
      speak: (message, opts) => this.options.onCeremonyToast && this.options.onCeremonyToast(message, opts),
      clock: () => this.elapsedSeconds,
      motion: () => this.motion,
    });
    this.nodeStates = new Map(); // diff baseline
    this.arrivalSummary = null; // one-shot; an arrival nobody announced lands in silence
    this.arrivalSuppressed = false; // one-shot intent, latched into arrivalSkipped by the next setModel
    this.arrivalSkipped = false;
    this.returnRecap = null; // { sinceIds, summary } | null
    this.pendingSummary = null;
    this.pendingAction = null; // { label, run } | null
    this.settle = null; // { startAt, moves }
    this.pendingFrame = null; // { nodes, at }
    this.underPreview = null; // { model, states, viewpoint }: the room's picture while a proposal is drawn over it
    this.proposalMarks = null;
    this.lastInputAt = 0;
    this.notePointer = () => { this.lastInputAt = this.elapsedSeconds; };
    canvas.addEventListener('pointermove', this.notePointer, { passive: true });
    this.arrivalChevron = new ArrivalChevron(canvas, {
      theme: this.theme,
      onReveal: (x, y) => {
        this.pendingFrame = null;
        this.director.yieldToInput();
        this.camera.glideTo(x, y);
      },
    });

    this.editTap = null;
    this.longPress = null;

    this.toolContext = {
      camera: this.camera,
      pick: (x, y, pointerType) => this.pick(x, y, pointerType),
      zoomIntoCrowd: (x, y, pointerType) => this.zoomIntoCrowd(x, y, pointerType),
      pickEdge: (x, y) => this.pickEdge(x, y),
      // A handler present takes the picked step (or null) and consumes the tap by returning true; absent, false lets it through.
      editTap: (x, y, id) => this.editTap ? (this.editTap(x, y, id), true) : false,
      // Returning true makes the InputController swallow the lift, so no tap follows the hold.
      onLongPress: (id) => (id != null && this.longPress && !this.underPreview ? (this.longPress(id), true) : false),
      select: (id) => this.select(id),
      activate: (id) => this.options.onNodeActivate?.(id),
      selectEdge: (edge) => { this.selectEdge(edge); this.options.onEdgePick?.(edge); },
      hover: (id) => this.hover(id),
      hoverEdge: (edge) => this.hoverEdge(edge),
      onInteract: () => {
        this.lastInputAt = this.elapsedSeconds;
        this.pendingFrame = null;
        this.director.yieldToInput();
        this.finishSettle();
      },
      onPan: () => this.reportPan(),
      press: (id) => this.setPress(id),
    };
    this.input = new InputController(canvas, this.toolContext, new ReadOnlyTool(this.toolContext));
    if (!options.readOnly) this.setReadOnly(false);

    this.resize();
    this.input.bind();
  }

  // ---- public API -----------------------------------------------------

  claimActivationClick() { this.input.claimActivationClick(); }

  // Full load: fit the camera and clear selection.
  setModel(renderModel) {
    if (this.underPreview) this.endPreview();
    this.director.cancel();
    this.settle = null;
    this.pendingFrame = null;
    this.arrivalSkipped = this.arrivalSuppressed;
    this.arrivalSuppressed = false;
    this.arrivalChevron.clear();
    this.nodeStates = new Map();
    this.lastArcs = new Map();
    this.installModel(renderModel);
    this.selectedId = null;
    this.hoveredId = null;
    this.selectedEdge = null;
    this.selectedEdges = new Set();
    this.syncCaptionContext();
    this.fitToView();
    // Pre-dim before the first paint: a return-recap darkens only the steps it replays, any other first paint the whole tree.
    if (this.returnRecap) {
      const dimmed = new Map();
      for (const id of this.returnRecap.sinceIds) dimmed.set(id, 'locked');
      this.nodeBatch.setStates(dimmed);
      this.connectorBatch.setStates(dimmed, this.elapsedSeconds);
    } else if (this.arrivalLikely()) {
      const dimmed = new Map(renderModel.nodes.map((node) => [node.id, 'locked']));
      this.nodeBatch.setStates(dimmed);
      this.connectorBatch.setStates(dimmed, this.elapsedSeconds);
    }
  }

  // A re-derived model, keeping the camera and any still-present selection; a selected edge survives only if the new model
  // carries it. Under a preview it is kept for the preview's end.
  applyModel(renderModel) {
    if (this.underPreview) this.underPreview.model = renderModel;
    else this.redraw(renderModel);
  }

  redraw(renderModel) {
    const previous = this.nodesById;
    const selected = this.selectedId;
    const hovered = this.hoveredId;
    const selectedEdge = this.selectedEdge;
    this.installModel(renderModel);
    this.selectedId = this.nodesById.has(selected) ? selected : null;
    this.selectedIds = new Set([...this.selectedIds].filter((id) => this.nodesById.has(id)));
    this.hoveredId = this.nodesById.has(hovered) ? hovered : null;
    this.selectedEdge = selectedEdge
      ? renderModel.edges.find((edge) => edge.from === selectedEdge.from && edge.to === selectedEdge.to) ?? null
      : null;
    const survivingEdges = new Set(renderModel.edges.map((edge) => edgeKey(edge.from, edge.to)));
    this.selectedEdges = new Set([...this.selectedEdges].filter((key) => survivingEdges.has(key)));
    this.connectorBatch.setSelectedEdges(this.selectedEdges);
    this.connectorBatch.setInSetEdges(this.selectedIds);
    // The node highlight tracks the SET, not the size<=1 projection: a mixed node+edge selection has one node with selectedId null.
    if (this.readOnly) {
      if (this.selectedIds.size > 0) this.nodeBatch.setSelectedSet(this.selectedIds);
      else this.nodeBatch.setSelected(this.hoveredId ?? this.selectedId);
    } else this.nodeBatch.setSelectedSet(this.selectedIds);
    this.affordanceLayer?.setSelected(this.selectedId);
    this.edgeChrome?.setSelectedEdge(this.selectedEdge);
    this.syncCaptionContext();
    this.overlaysDirty = true;
    const arrivals = renderModel.nodes.filter((node) => !previous.has(node.id));
    this.beginSettle(previous, arrivals);
    this.noteArrivals(arrivals);
  }

  isPointerActive() {
    return this.input.activePointerId !== null;
  }

  // Whether the canvas takes gestures that write. It follows the room's editor under a standing picture, as a tablet is
  // turned, a window widened or a roadmap loads as someone else's: the camera and the room's selection stay as they are.
  setReadOnly(readOnly) {
    if (readOnly === this.readOnly) return;
    this.readOnly = readOnly;
    if (readOnly) this.putDownEditing();
    else this.takeUpEditing();
    this.holdTool();
    if (!this.renderModel) return;
    this.camera.setPanBounds(readOnly ? this.renderModel.bounds : null);
    this.refreshHighlight();
  }

  // The tool the pointer drives: a preview's while one is drawn, else the reader's or the editor's.
  holdTool() {
    if (this.underPreview) { this.input.setTool(new PreviewTool(this.toolContext)); return; }
    this.input.setTool(this.readOnly ? new ReadOnlyTool(this.toolContext) : new NavigateTool(this.toolContext));
  }

  // The edit chrome over the canvas, and the hooks NavigateTool gates its marquee and reorder branches on.
  takeUpEditing() {
    this.marqueeOverlay = new MarqueeOverlay(this.canvas);
    this.reorderSlot = new ReorderSlot(this.canvas);
    this.affordanceLayer = new AffordanceLayer(this.canvas, {
      camera: this.camera,
      pick: (x, y) => this.pick(x, y),
      loopsOf: (id) => this.options.loopsOf?.(id) ?? null,
      onCreate: (id) => this.options.onCreateChild && this.options.onCreateChild(id),
      onConnect: (sourceId, targetId) => this.options.onConnectNodes && this.options.onConnectNodes(sourceId, targetId),
      onReconnect: (oldFrom, oldTo, newFrom, newTo) => this.options.onReconnectEdge && this.options.onReconnectEdge(oldFrom, oldTo, newFrom, newTo),
      onFadeNodes: (ids) => this.nodeBatch.setFaded(ids),
      onRestoreNodes: () => this.nodeBatch.clearFaded(),
    });
    this.edgeChrome = new EdgeChrome(this.canvas, {
      onDeleteEdge: (from, to) => { this.selectEdge(null); if (this.options.onDeleteEdge) this.options.onDeleteEdge(from, to); },
      onReconnectStart: (edge, end, event) => this.affordanceLayer.connectGesture.startReconnect(edge, end, event),
    });

    this.toolContext.toggleSelect = (id) => this.toggleSelect(id);
    this.toolContext.toggleEdge = (edge) => this.toggleEdge(edge);
    this.toolContext.beginMarquee = (x0, y0) => this.marqueeOverlay.show(x0, y0);
    this.toolContext.updateMarquee = (x0, y0, x1, y1) => this.updateMarquee(x0, y0, x1, y1);
    this.toolContext.cancelMarquee = () => { this.marqueeOverlay.hide(); this.nodeBatch.setMarqueePreview(new Set()); };
    this.toolContext.commitMarquee = (x0, y0, x1, y1, additive) => this.commitMarquee(x0, y0, x1, y1, additive);
    this.setReorderHint(this.reorderHint);

    if (!this.renderModel) return;
    this.affordanceLayer.setModel(this.renderModel);
    this.affordanceLayer.setSelected(this.selectedId);
    this.edgeChrome.setModel(this.renderModel);
    this.edgeChrome.setSelectedEdge(this.selectedEdge);
    this.showChrome(!this.underPreview);
  }

  putDownEditing() {
    this.hoverEdge(null);
    delete this.toolContext.toggleSelect;
    delete this.toolContext.toggleEdge;
    delete this.toolContext.beginMarquee;
    delete this.toolContext.updateMarquee;
    delete this.toolContext.cancelMarquee;
    delete this.toolContext.commitMarquee;
    this.disarmReorder();
    this.cancelReorder();
    this.marqueeOverlay.dispose();
    this.marqueeOverlay = null;
    this.reorderSlot.dispose();
    this.reorderSlot = null;
    this.affordanceLayer.connectGesture.end();
    this.affordanceLayer.clear();
    const retiring = [this.affordanceLayer, this.edgeChrome];
    this.affordanceLayer = null;
    this.edgeChrome = null;
    for (const layer of retiring) {
      layer.container.style.transition = 'opacity 280ms var(--ease-standard)';
      layer.container.style.opacity = '0';
      layer.container.style.pointerEvents = 'none';
      setTimeout(() => layer.dispose(), 280);
    }
  }

  showChrome(shown) {
    for (const chrome of [this.affordanceLayer, this.edgeChrome]) if (chrome) chrome.container.style.visibility = shown ? '' : 'hidden';
  }

  // Glide every displaced node to its new seat; an in-flight settle retargets, and brand-new nodes never glide in.
  beginSettle(previous, arrivals) {
    this.settle = null;
    if (this.motion === 0) return;
    const moves = [];
    for (const node of this.renderModel.nodes) {
      const before = previous.get(node.id);
      if (!before) continue;
      if (Math.hypot(node.x - before.x, node.y - before.y) < SETTLE_MIN_DELTA) continue;
      moves.push({ id: node.id, fromX: before.x, fromY: before.y, toX: node.x, toY: node.y, delayMs: 0 });
    }
    if (moves.length === 0) return;

    const anchor = centroid(arrivals.length > 0 ? arrivals : moves.map((move) => ({ x: move.toX, y: move.toY })));
    moves.sort((a, b) => Math.hypot(a.toX - anchor.x, a.toY - anchor.y) - Math.hypot(b.toX - anchor.x, b.toY - anchor.y));
    moves.forEach((move, index) => { move.delayMs = (SETTLE_STAGGER_MS * index) / Math.max(1, moves.length - 1); });

    this.moveNodes(moves.map((move) => ({ id: move.id, x: move.fromX, y: move.fromY })));
    this.settle = { startAt: this.elapsedSeconds, moves };
  }

  advanceSettle() {
    const elapsedMs = (this.elapsedSeconds - this.settle.startAt) * 1000;
    const moving = [];
    let settling = false;
    for (const move of this.settle.moves) {
      const t = (elapsedMs - move.delayMs) / SETTLE_MS;
      if (t < 0) { settling = true; continue; }
      const eased = t >= 1 ? 1 : easeInOutCubic(t);
      moving.push({ id: move.id, x: move.fromX + (move.toX - move.fromX) * eased, y: move.fromY + (move.toY - move.fromY) * eased });
      if (t < 1) settling = true;
    }
    this.moveNodes(moving);
    if (!settling) this.settle = null;
  }

  finishSettle() {
    if (!this.settle) return;
    this.moveNodes(this.settle.moves.map((move) => ({ id: move.id, x: move.toX, y: move.toY })));
    this.settle = null;
  }

  // Births outside the viewport never move the camera: the chevron points the way and one idle auto-frame may follow.
  noteArrivals(arrivals) {
    if (arrivals.length === 0) return;
    const viewport = this.camera.getViewport();
    const offscreen = arrivals.filter((node) =>
      node.x < viewport.minX || node.x > viewport.maxX || node.y < viewport.minY || node.y > viewport.maxY);
    if (offscreen.length === 0) return;
    this.arrivalChevron.announce(offscreen);
    this.pendingFrame = { nodes: offscreen, at: this.elapsedSeconds };
  }

  maybeAutoFrame() {
    if (this.elapsedSeconds - this.pendingFrame.at > AUTO_FRAME_EXPIRY_S) { this.pendingFrame = null; return; }
    if (this.settle || this.camera.isGliding()) return;
    if (this.motion === 0 || this.selectedId !== null) return;
    if (this.elapsedSeconds - this.lastInputAt < AUTO_FRAME_IDLE_S) return;

    const viewport = this.camera.getViewport();
    let minX = viewport.minX;
    let maxX = viewport.maxX;
    let minY = viewport.minY;
    let maxY = viewport.maxY;
    for (const node of this.pendingFrame.nodes) {
      minX = Math.min(minX, node.x - AUTO_FRAME_PAD);
      maxX = Math.max(maxX, node.x + AUTO_FRAME_PAD);
      minY = Math.min(minY, node.y - AUTO_FRAME_PAD);
      maxY = Math.max(maxY, node.y + AUTO_FRAME_PAD);
    }
    const required = Math.min(this.camera.viewportWidth / (maxX - minX), this.camera.viewportHeight / (maxY - minY));
    const zoom = Math.min(Math.max(required, this.camera.zoom * AUTO_FRAME_MAX_ZOOM_OUT), this.camera.zoom);
    this.camera.glideTo((minX + maxX) / 2, (minY + maxY) / 2, zoom);
    this.pendingFrame = null;
  }

  installModel(renderModel) {
    this.renderModel = renderModel;
    this.nodesById = new Map(renderModel.nodes.map((node) => [node.id, node]));
    this.spatialGrid = new SpatialGrid(renderModel.nodes, SPATIAL_CELL_SIZE);
    this.hoveredEdge = null;
    this.camera.setFitBounds(renderModel.bounds);

    this.syncIconAtlas(renderModel.nodes);
    this.nodeBatch.setInstances(renderModel.nodes, this.iconAtlas);
    this.nodeBatch.setArcs(this.lastArcs, this.elapsedSeconds);
    this.connectorBatch.setModel(renderModel);
    this.labelOverlay.setModel(renderModel, this.spatialGrid);
    this.iconOverlay.setModel(renderModel, this.spatialGrid);
    this.affordanceLayer?.setModel(renderModel);
    this.edgeChrome?.setModel(renderModel);
    if (this.readOnly) this.camera.setPanBounds(renderModel.bounds);
  }

  // The first push paints the resting look silently; later pushes diff against it. Under a preview they are kept for its end.
  applyStates(statesMap) {
    if (this.underPreview) { this.underPreview.states = new Map(statesMap); return; }
    this.iconOverlay.setStates(statesMap);
    this.labelOverlay.setStates(statesMap);

    // A stopped scene must never arm the director: the settle poll would spin on a frozen clock and burst stale beats on resume.
    if (!this.running) {
      this.nodeStates = new Map(statesMap);
      this.nodeBatch.setStates(statesMap);
      this.connectorBatch.setStates(statesMap, this.elapsedSeconds);
      this.pendingSummary = null;
      this.pendingAction = null;
      return;
    }

    if (this.nodeStates.size === 0) {
      if (this.returnRecap) { this.playReturnRecap(statesMap); return; }
      this.nodeStates = new Map(statesMap);
      if (this.shouldAnimateArrival(statesMap)) { this.playArrival(statesMap); return; }
      this.nodeBatch.setStates(statesMap);
      this.connectorBatch.setStates(statesMap, this.elapsedSeconds);
      return;
    }

    const changeset = this.buildChangeset(statesMap);
    for (const fall of changeset.fell) this.nodeBatch.igniteNode(fall.id, this.elapsedSeconds, fall.toTier, { durationMs: 280, blossom: false });
    if (changeset.fell.length > 0) this.connectorBatch.setStates(statesMap, this.elapsedSeconds);
    this.nodeStates = new Map(statesMap);

    changeset.summary = this.pendingSummary;
    changeset.action = this.pendingAction;
    this.pendingSummary = null;
    this.pendingAction = null;
    this.director.celebrate(changeset);
  }

  buildChangeset(statesMap) {
    const risen = [];
    const fell = [];
    const completedNow = new Set();
    for (const [id, state] of statesMap) {
      const from = this.nodeStates.get(id) ?? 'locked';
      const toTier = nodeTier(state);
      const fromTier = nodeTier(from);
      const node = this.nodesById.get(id);
      if (toTier > fromTier && node) {
        risen.push({ id, fromTier, toTier, x: node.x, y: node.y });
      } else if (toTier < fromTier) {
        fell.push({ id, toTier });
      }
      if (state === 'complete' && from !== 'complete') completedNow.add(id);
    }

    const risenById = new Map(risen.map((r) => [r.id, r]));
    const litEdges = [];
    const wakeByEdge = {};
    if (completedNow.size > 0) {
      for (const edge of this.renderModel.edges) {
        if (!completedNow.has(edge.from)) continue;
        litEdges.push({ from: edge.from, to: edge.to });
        const child = risenById.get(edge.to);
        if (child) wakeByEdge[`${edge.from}|${edge.to}`] = child;
      }
    }

    const frontier = risen.filter((r) => r.toTier === 1).map((r) => r.id);
    const focusNode = risen.find((r) => r.toTier === TIER_COMPLETE) ?? risen[0] ?? null;
    const focus = focusNode ? { x: focusNode.x, y: focusNode.y } : null;
    return { focus, risen, fell, litEdges, wakeByEdge, frontier, summary: null, action: null };
  }

  announceCeremony(summary, opts = {}) {
    this.pendingSummary = summary;
    this.pendingAction = opts.action ?? null;
  }

  // arcMap is Map<nodeId, fraction in [0,1]>; a node absent from it shows no arc.
  setArcs(arcMap) {
    this.lastArcs = arcMap;
    this.nodeBatch.setArcs(arcMap, this.elapsedSeconds);
  }

  // ---- arrival cascade --------------------------------------------------

  arrivalLikely() {
    return !this.arrivalSkipped && !!this.renderModel && this.renderModel.nodes.length >= ARRIVAL_MIN_STEPS;
  }

  shouldAnimateArrival(statesMap) {
    if (!this.arrivalLikely()) return false;
    for (const state of statesMap.values()) if (nodeTier(state) >= 1) return true;
    return false;
  }

  playArrival(statesMap) {
    const dimmed = new Map();
    for (const id of statesMap.keys()) dimmed.set(id, 'locked');
    this.nodeBatch.setStates(dimmed);
    this.connectorBatch.setStates(dimmed, this.elapsedSeconds);
    this.director.arrival(this.buildArrivalPlan(statesMap));
  }

  // Depth rings by BFS from the crowned root(s); each node carries its resting tier.
  buildArrivalPlan(statesMap) {
    const nodes = this.renderModel.nodes;
    const children = new Map();
    for (const edge of this.renderModel.edges) {
      if (!children.has(edge.from)) children.set(edge.from, []);
      children.get(edge.from).push(edge.to);
    }
    const depth = new Map();
    const queue = [];
    for (const node of nodes) if (node.emphasis === 1) { depth.set(node.id, 0); queue.push(node.id); }
    if (queue.length === 0 && nodes.length > 0) { depth.set(nodes[0].id, 0); queue.push(nodes[0].id); }
    for (let i = 0; i < queue.length; i += 1) {
      const next = depth.get(queue[i]) + 1;
      for (const child of children.get(queue[i]) ?? []) if (!depth.has(child)) { depth.set(child, next); queue.push(child); }
    }
    let maxDepth = 0;
    for (const node of nodes) { if (!depth.has(node.id)) depth.set(node.id, 0); maxDepth = Math.max(maxDepth, depth.get(node.id)); }

    const rings = Array.from({ length: maxDepth + 1 }, () => []);
    for (const node of nodes) rings[depth.get(node.id)].push({ id: node.id, tier: nodeTier(statesMap.get(node.id) ?? 'locked'), x: node.x, y: node.y });
    const litEdgesByRing = Array.from({ length: maxDepth + 1 }, () => []);
    for (const edge of this.renderModel.edges) {
      if ((statesMap.get(edge.from) ?? 'locked') === 'complete') litEdgesByRing[depth.get(edge.from) ?? 0].push({ from: edge.from, to: edge.to });
    }
    const summary = this.arrivalSummary;
    this.arrivalSummary = null;
    return { rings, litEdgesByRing, summary };
  }

  // Replay the steps completed since the last visit: the since-nodes are painted back down to locked and the growth ceremony blooms them. One-shot.
  playReturnRecap(statesMap) {
    const recap = this.returnRecap;
    this.returnRecap = null;
    const priorStates = new Map(statesMap);
    for (const id of recap.sinceIds) if (priorStates.has(id)) priorStates.set(id, 'locked');
    this.nodeBatch.setStates(priorStates);
    this.connectorBatch.setStates(priorStates, this.elapsedSeconds);
    this.nodeStates = priorStates;

    const changeset = this.buildChangeset(statesMap);
    this.nodeStates = new Map(statesMap);

    // The director reads e.wave: depth within the since-only subgraph orders the replay parent->child.
    const depth = this.sinceDepths(recap.sinceIds);
    for (const edge of changeset.litEdges) edge.wave = depth.get(edge.from) ?? 0;

    changeset.summary = recap.summary;
    this.director.celebrate(changeset);
  }

  // Longest-path depth of each since-node within the since-only subgraph; 0 for a cascade root.
  sinceDepths(sinceIds) {
    const edges = this.renderModel.edges.filter((e) => sinceIds.has(e.from) && sinceIds.has(e.to));
    const depth = new Map();
    for (const id of sinceIds) depth.set(id, 0);
    let changed = true;
    while (changed) {
      changed = false;
      for (const e of edges) {
        const next = depth.get(e.from) + 1;
        if (next > depth.get(e.to)) { depth.set(e.to, next); changed = true; }
      }
    }
    return depth;
  }

  setArrivalSummary(text) { this.arrivalSummary = text; }
  // The owner's first view opens on the frontier at the working zoom; the crown-outward arrival would play off screen.
  suppressArrival() { this.arrivalSuppressed = true; }

  // Armed before the model installs: the first applyStates push replays these ids.
  armReturnRecap(sinceIds, summary) { this.returnRecap = { sinceIds: new Set(sinceIds), summary }; }

  moveNode(id, x, y) {
    this.moveNodes([{ id, x, y }]);
  }

  // A batch of movers — a settle frame, or one dragged node: the model, the grid and both GPU batches, then the
  // captions, which re-place from the live positions on the same frame rather than hanging where the discs were.
  moveNodes(moves) {
    for (const move of moves) {
      const node = this.nodesById.get(move.id);
      if (!node) continue;
      node.x = move.x;
      node.y = move.y;
      this.spatialGrid.move(move.id, move.x, move.y);
    }
    this.nodeBatch.moveInstances(moves);
    this.connectorBatch.moveNodes(moves);
    this.labelOverlay.markMoved();
    this.overlaysDirty = true;
  }

  previewKind(id, kind) { this.nodeBatch.setColor(id, kind); }
  restoreKind(id) { const node = this.nodesById.get(id); if (node) this.nodeBatch.setColor(id, node.color); }
  previewDeleteCost(id) { this.nodeBatch.setFaded(new Set([id])); }
  clearDeleteCost() { this.nodeBatch.clearFaded(); }

  previewKindSet(ids, kind) { for (const id of ids) this.nodeBatch.setColor(id, kind); }
  restoreKindSet(ids) { for (const id of ids) { const node = this.nodesById.get(id); if (node) this.nodeBatch.setColor(id, node.color); } }
  previewDeleteCostSet(ids) { this.nodeBatch.setFaded(new Set(ids)); }
  setFaded(ids) { this.nodeBatch.setFaded(ids); }
  clearFaded() { this.nodeBatch.clearFaded(); }

  // ---- Roadmap Coach's Preview --------------------------------------------

  // Draw a proposal over the picture (`ProposalPreview.scene`): its union as the model, every step in the state it would
  // stand in, a step it removes faded and its marks over them, with the whole of it brought into view where a mark
  // stands outside. While it is drawn the picture takes no pick, edit or activation, and the models and states the room
  // hands the scene are kept for `clearPreview`.
  showPreview(preview) {
    this.finishSettle();
    this.director.cancel();
    this.cancelReorder();
    this.toolContext.cancelMarquee?.();
    this.underPreview ??= { model: this.renderModel, states: new Map(this.nodeStates), viewpoint: this.getViewpoint() };
    this.underPreview.preview = preview;
    this.redraw(preview.model);
    this.paintStates(preview.states);
    this.pendingFrame = null;
    this.arrivalChevron.clear();

    const removed = new Set([...preview.marks].filter(([, mark]) => mark === 'removed').map(([id]) => id));
    this.nodeBatch.setFaded(removed);
    this.nodeBatch.setSelectedSet(new Set());
    this.connectorBatch.setSelectedEdges(new Set());
    this.connectorBatch.setInSetEdges(new Set());
    this.labelOverlay.setMarks(preview.marks);
    this.proposalMarks ??= new ProposalMarks(this.canvas);
    this.proposalMarks.setModel(preview, this.nodesById);
    this.holdTool();
    this.showChrome(false);

    // A marked step stands in view with the room its caption takes, or the whole picture is fitted.
    const view = this.camera.visibleViewport();
    const marked = [...preview.marks.keys(), ...preview.links.flatMap((link) => [link.from, link.to])].map((id) => this.nodesById.get(id));
    if (marked.some((node) => node && (node.x < view.minX + PREVIEW_AIR || node.x > view.maxX - PREVIEW_AIR || node.y < view.minY + PREVIEW_AIR || node.y > view.maxY - PREVIEW_AIR))) this.fitToView();
    this.proposalMarks.update(this.camera);
    this.overlaysDirty = true;
  }

  // The proposal drawn over the picture, or null: a full load ends it (`setModel`), so whoever loads under it draws it again.
  get preview() { return this.underPreview?.preview ?? null; }

  // End the preview: the picture, its states, its tools and its view as they would stand had no proposal been drawn.
  clearPreview() {
    if (!this.underPreview) return;
    const { model, states, viewpoint } = this.underPreview;
    this.finishSettle();
    this.endPreview();
    this.redraw(model);
    this.paintStates(states);
    this.nodeStates = new Map(states);
    this.pendingFrame = null;
    this.arrivalChevron.clear();
    this.restoreViewpoint(viewpoint);
  }

  endPreview() {
    this.underPreview = null;
    this.proposalMarks.dispose();
    this.proposalMarks = null;
    this.labelOverlay.setMarks(new Map());
    this.nodeBatch.clearFaded();
    this.holdTool();
    this.showChrome(true);
  }

  // Every step in `statesMap`'s state at once, with no ceremony.
  paintStates(statesMap) {
    this.iconOverlay.setStates(statesMap);
    this.labelOverlay.setStates(statesMap);
    this.nodeBatch.setStates(statesMap);
    this.connectorBatch.setStates(statesMap, this.elapsedSeconds);
  }

  // All steps: the whole tree inside the visible area, capped at the working zoom.
  fitToView() {
    if (!this.renderModel) return;
    this.camera.fitToView(this.renderModel.bounds);
  }

  // Focus: the working zoom over `id`'s family, else over the current selection's. Returns whether there was a step
  // to go to.
  focusWorking(id = null, { instant = false } = {}) {
    const node = this.nodesById.get(id ?? this.selectedId);
    if (!node) return false;
    this.pendingFrame = null;
    this.director.yieldToInput();
    this.finishSettle();
    if (instant) {
      const frame = focusFrame(this.camera, this.renderModel.edges, this.nodesById, node);
      this.camera.restore(frame.x, frame.y, frame.zoom);
      return true;
    }
    const zoom = this.camera.workingZoom;
    const target = familyCentre(this.camera, this.renderModel.edges, this.nodesById, node, zoom);
    this.camera.glideTo(target.x, target.y, zoom, { force: true });
    return true;
  }

  setWorkingZoom(zoom) { this.camera.setWorkingZoom(zoom); }

  // Chrome-covered px per side; the camera centres inside the rest and the captions keep clear of it.
  setViewportInsets(insets) {
    this.camera.setInsets(insets);
    this.labelOverlay.setInsets(insets);
  }

  getViewpoint() { return { x: this.camera.x, y: this.camera.y, zoom: this.camera.zoom }; }
  restoreViewpoint({ x, y, zoom }) { this.camera.restore(x, y, zoom); }

  focusNode(id) {
    const node = this.nodesById.get(id);
    if (!node) return;
    this.selectedId = id;
    this.selectedIds = new Set([id]);
    this.nodeBatch.setSelected(id);
    this.syncCaptionContext();
    this.camera.focus(node.x, node.y);
  }

  panTo(x, y) { this.camera.panTo(x, y); }
  zoomBy(factor) { this.camera.zoomBy(factor); }

  frameNodes(ids) {
    const points = [];
    for (const id of ids) {
      const node = this.nodesById.get(id);
      if (node) points.push(node);
    }
    if (!points.length) return;
    const cx = points.reduce((sum, node) => sum + node.x, 0) / points.length;
    const cy = points.reduce((sum, node) => sum + node.y, 0) / points.length;
    this.camera.focus(cx, cy);
  }

  // Debounced pan signal: one `true` on a gesture’s first move, one `false` ~200ms after the last.
  reportPan() {
    if (!this.options.onPanStateChange) return;
    if (!this.panning) { this.panning = true; this.options.onPanStateChange(true); }
    clearTimeout(this.panSettleTimer);
    this.panSettleTimer = setTimeout(() => {
      this.panning = false;
      this.options.onPanStateChange(false);
    }, PAN_SETTLE_MS);
  }

  // ---- activity feed hooks ----------------------------------------------

  pulseNode(id) { this.nodeBatch.pulse(id, this.elapsedSeconds); }

  // Light one node + its branches and dim the rest; null restores the resting look.
  spotlightNode(id) {
    if (id == null) {
      this.nodeBatch.clearFaded();
      this.connectorBatch.setSpotlight(null);
      this.refreshHighlight();
      return;
    }
    const rest = new Set();
    for (const nodeId of this.nodesById.keys()) if (nodeId !== id) rest.add(nodeId);
    this.nodeBatch.setFaded(rest);
    this.nodeBatch.setSelected(id);
    this.connectorBatch.setSpotlight(id);
  }

  // Hold every node of one kind and fade the rest; null clears back to the resting look.
  highlightKind(hue) {
    if (hue == null) {
      this.nodeBatch.clearFaded();
      this.connectorBatch.setSpotlight(null);
      this.refreshHighlight();
      return;
    }
    const rest = new Set();
    for (const [id, node] of this.nodesById) if ((node.color ?? DEFAULT_NODE_COLOR) !== hue) rest.add(id);
    this.nodeBatch.setFaded(rest);
  }

  revealNode(id) {
    const node = this.nodesById.get(id);
    if (node) this.camera.glideTo(node.x, node.y);
  }

  // Fires now with the current viewport and again on every frame the camera moves; returns an unsubscribe.
  subscribeViewport = (listener) => {
    this.viewportListeners.add(listener);
    listener(this.getViewport());
    return () => this.viewportListeners.delete(listener);
  };

  getBounds() { return this.renderModel ? this.renderModel.bounds : { minX: 0, minY: 0, maxX: 0, maxY: 0 }; }
  getViewport() { return this.camera.getViewport(); }

  // World -> screen pixels, so a DOM overlay can anchor itself to a node across pan/zoom.
  projectToScreen(worldX, worldY) {
    return {
      x: (worldX - this.camera.x) * this.camera.zoom + this.camera.viewportWidth / 2,
      y: (worldY - this.camera.y) * this.camera.zoom + this.camera.viewportHeight / 2,
    };
  }

  settleProgress() { return this.camera.settleProgress(); }

  resize() {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const width = this.canvas.clientWidth || 1;
    const height = this.canvas.clientHeight || 1;
    this.canvas.width = Math.round(width * dpr);
    this.canvas.height = Math.round(height * dpr);
    this.gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    this.camera.resize(width, height);
  }

  start() {
    if (this.running) return;
    this.running = true;
    this.lastFrameTime = null;
    this.rafHandle = requestAnimationFrame(this.tick);
  }

  // Answered from the director, not `running`: a paused scene still runs its beats on plain timers.
  ceremonyBusy() { return this.director.busy(); }

  stop() {
    this.running = false;
    if (this.rafHandle !== null) cancelAnimationFrame(this.rafHandle);
    this.rafHandle = null;
  }

  dispose() {
    this.stop();
    this.director.cancel();
    this.input.unbind();
    clearTimeout(this.panSettleTimer);
    this.motionQuery.removeEventListener('change', this.applyMotion);
    this.themeObserver.disconnect();
    this.canvas.removeEventListener('pointermove', this.notePointer);
    this.nodeBatch.dispose();
    this.connectorBatch.dispose();
    this.labelOverlay.dispose();
    this.iconOverlay.dispose();
    this.arrivalChevron.dispose();
    this.proposalMarks?.dispose();
    this.affordanceLayer?.dispose();
    this.edgeChrome?.dispose();
    this.marqueeOverlay?.dispose();
    this.reorderSlot?.dispose();
    if (this.iconTexture) this.gl.deleteTexture(this.iconTexture);
  }

  // ---- theme ------------------------------------------------------------

  applyTheme() {
    const theme = sceneTheme(isNightFor(this.canvas));
    if (theme === this.theme) return;
    this.theme = theme;
    this.clearColor = hexRgb(theme.BACKGROUND.canvas);
    this.nodeBatch.setTheme(theme);
    this.connectorBatch.setTheme(theme);
    this.labelOverlay.setTheme(theme);
    this.iconOverlay.setTheme(theme);
    this.arrivalChevron.setTheme(theme);
  }

  // ---- render loop ------------------------------------------------------

  tick = (now) => {
    if (!this.running) return;
    if (this.lastFrameTime === null) this.lastFrameTime = now;
    const dt = Math.min((now - this.lastFrameTime) / 1000, MAX_FRAME_DELTA);
    this.lastFrameTime = now;
    this.elapsedSeconds += dt;
    if (this.settle) this.advanceSettle();
    if (this.pendingFrame) this.maybeAutoFrame();

    const moved = this.camera.update(dt);
    if (moved || this.overlaysDirty) {
      this.labelOverlay.update(this.camera);
      this.iconOverlay.update(this.camera);
      this.arrivalChevron.update(this.camera);
      this.proposalMarks?.update(this.camera);
      this.affordanceLayer?.update(this.camera);
      this.edgeChrome?.update(this.camera);
      this.overlaysDirty = false;
    }
    if (moved) this.viewportListeners.forEach((listener) => listener(this.getViewport()));

    const gl = this.gl;
    gl.clearColor(this.clearColor[0], this.clearColor[1], this.clearColor[2], 1);
    gl.clear(gl.COLOR_BUFFER_BIT);

    this.connectorBatch.draw(this.camera, this.elapsedSeconds, this.motion);
    const zoom = this.camera.zoom;
    const iconOpacity = smoothstep(zoom, ICON_ZOOM_START, ICON_ZOOM_FULL) * (1 - smoothstep(zoom, ICON_DOM_START, ICON_DOM_FULL));
    this.nodeBatch.draw(this.camera, this.elapsedSeconds, this.motion, iconOpacity);

    this.rafHandle = requestAnimationFrame(this.tick);
  };

  // ---- icon atlas -------------------------------------------------------

  // Kept whenever it already knows every icon the model names — a name with no glyph included, or the atlas would be
  // rebuilt on every edit for a tree that carries one.
  syncIconAtlas(nodes) {
    if (this.iconAtlas && nodes.every((node) => this.iconAtlas.knows(node.icon))) return;
    this.buildIconAtlas(nodes);
  }

  buildIconAtlas(nodes) {
    const gl = this.gl;
    if (this.iconTexture) gl.deleteTexture(this.iconTexture);
    this.iconAtlas = new IconAtlas(nodes.map((node) => node.icon));
    this.iconTexture = createTextureFromCanvas(gl, this.iconAtlas.canvas);
    this.nodeBatch.setIconAtlas(this.iconTexture, this.iconAtlas.cols, this.iconAtlas.rows);
    this.iconAtlas.onReady(() => {
      gl.bindTexture(gl.TEXTURE_2D, this.iconTexture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, this.iconAtlas.canvas);
      gl.bindTexture(gl.TEXTURE_2D, null);
    });
  }

  // ---- scene-state hooks the active tool drives -------------------------

  // select() drives selection from the canvas and notifies the shell; setSelection() mirrors one the shell already made, without clearing the edge or echoing back.
  select(id) {
    this.selectedIds = id ? new Set([id]) : new Set();
    this.setSelection(id);
    this.refreshHighlight();
    this.selectEdge(null);
    if (this.options.onNodePick) this.options.onNodePick(id);
  }

  // Drives only the GPU highlight; the single-select chrome still tracks selectedId.
  setSelectedSet(idSet) {
    this.selectedIds = idSet;
    this.refreshHighlight();
  }

  toggleSelect(id) {
    if (this.options.onSelectionToggle) this.options.onSelectionToggle(id);
  }

  // Mirror the edge multi-selection into the connector highlight; EdgeChrome is driven separately via selectEdge.
  setSelectedEdges(keySet) {
    this.selectedEdges = keySet;
    this.connectorBatch.setSelectedEdges(keySet);
  }

  toggleEdge(edge) {
    if (this.options.onEdgeToggle) this.options.onEdgeToggle(edge);
  }

  // The enclosure must stay the same node-centre test commitMarquee uses, or preview and commit disagree.
  updateMarquee(x0, y0, x1, y1) {
    this.marqueeOverlay?.update(x0, y0, x1, y1);
    if (!this.spatialGrid) return;
    const a = this.camera.screenToWorld(x0, y0);
    const b = this.camera.screenToWorld(x1, y1);
    const ids = this.spatialGrid.within(Math.min(a.x, b.x), Math.min(a.y, b.y), Math.max(a.x, b.x), Math.max(a.y, b.y));
    this.nodeBatch.setMarqueePreview(new Set(ids));
  }

  commitMarquee(x0, y0, x1, y1, additive) {
    this.marqueeOverlay?.hide();
    this.nodeBatch.setMarqueePreview(new Set());
    if (!this.spatialGrid) return;
    const a = this.camera.screenToWorld(x0, y0);
    const b = this.camera.screenToWorld(x1, y1);
    const ids = this.spatialGrid.within(Math.min(a.x, b.x), Math.min(a.y, b.y), Math.max(a.x, b.x), Math.max(a.y, b.y));
    if (this.options.onMarqueeSelect) this.options.onMarqueeSelect(ids, additive);
  }

  // ---- Angular reorder ----------------------------------------------------
  // The gesture rides the dragged node round an arc, so only the two engine families whose siblings sweep one arm
  // it: 'ring' turns about the world origin, 'parent-arc' about the node's own trunk parent.
  setReorderHint(hint) {
    this.reorderHint = hint;
    if (this.readOnly || (hint !== 'ring' && hint !== 'parent-arc')) { this.disarmReorder(); return; }
    this.toolContext.beginReorder = (id, sx, sy) => this.beginReorder(id, sx, sy);
    this.toolContext.updateReorder = (sx, sy) => this.updateReorder(sx, sy);
    this.toolContext.commitReorder = (sx, sy) => this.commitReorder(sx, sy);
    this.toolContext.cancelReorder = () => this.cancelReorder();
  }

  disarmReorder() {
    delete this.toolContext.beginReorder;
    delete this.toolContext.updateReorder;
    delete this.toolContext.commitReorder;
    delete this.toolContext.cancelReorder;
  }

  // The centre the dragged node turns about: the world origin on a ring, its trunk parent's seat on a parent arc —
  // and a root has no such parent, so nothing there is draggable into a new order.
  reorderCentre(id) {
    if (this.reorderHint === 'ring') return { x: 0, y: 0 };
    const inEdge = this.renderModel?.edges.find((edge) => edge.to === id && edge.kind === 'trunk');
    const parent = inEdge ? this.nodesById.get(inEdge.from) : null;
    return parent ? { x: parent.x, y: parent.y } : null;
  }

  // The view supplies the siblings and their order keys via reorderContext; the scene reports the chosen fractional key through onSetNodeOrder on release.
  beginReorder(id, sx, sy) {
    this.finishSettle();
    const node = this.nodesById.get(id);
    const context = this.options.reorderContext?.(id);
    if (!node || !context) { this.reorder = null; return; }
    const centre = this.reorderCentre(id);
    if (!centre) { this.reorder = null; return; }
    const siblings = context.siblings
      .filter((s) => s.id !== id)
      .map((s) => { const n = this.nodesById.get(s.id); return n ? { id: s.id, order: s.order, x: n.x, y: n.y } : null; })
      .filter(Boolean);
    if (siblings.length === 0) { this.reorder = null; return; }
    // On a parent arc the siblings sweep an open fan, so the node's own seat marks where that fan ends.
    const homeAngle = this.reorderHint === 'ring' ? null : Math.atan2(node.y - centre.y, node.x - centre.x);
    this.reorder = { id, centre, radius: Math.hypot(node.x - centre.x, node.y - centre.y), homeAngle, siblings, homeX: node.x, homeY: node.y };
    this.nodeBatch.setMarqueePreview(new Set([id]));
    this.updateReorder(sx, sy); // the first move decides whether this drop has a slot to offer
  }

  updateReorder(sx, sy) {
    if (!this.reorder) return;
    const { id, centre, radius, homeAngle, siblings, homeX, homeY } = this.reorder;
    const world = this.camera.screenToWorld(sx, sy);
    const plan = reorderPlan(siblings, world, { centre, homeAngle });
    if (!plan) { // off the fan: the node waits in the seat it left and no slot is offered
      this.moveNode(id, homeX, homeY);
      this.reorderSlot?.hide();
      return;
    }
    const ride = seatOn(centre, radius, Math.atan2(world.y - centre.y, world.x - centre.x)); // arc: radius pinned
    this.moveNode(id, ride.x, ride.y);
    const slot = seatOn(centre, radius, plan.slotAngle);
    const screen = this.camera.worldToScreen(slot.x, slot.y);
    this.reorderSlot?.show();
    this.reorderSlot?.moveTo(screen.x, screen.y, 1.3 * NODE_SIZE * this.camera.zoom);
  }

  commitReorder(sx, sy) {
    if (!this.reorder) return;
    const { id, centre, homeAngle, siblings } = this.reorder;
    const plan = reorderPlan(siblings, this.camera.screenToWorld(sx, sy), { centre, homeAngle });
    if (!plan) { this.cancelReorder(); return; } // a drop off the fan belongs to no gap: nothing is written
    this.clearReorder();
    this.options.onSetNodeOrder?.(id, plan.key);
  }

  cancelReorder() {
    if (!this.reorder) return;
    const { id, homeX, homeY } = this.reorder;
    this.clearReorder();
    this.moveNode(id, homeX, homeY); // no dispatch: snap back to the seat it left
  }

  clearReorder() {
    this.nodeBatch.setMarqueePreview(new Set());
    this.reorderSlot?.hide();
    this.reorder = null;
  }

  setSelection(id) {
    if (id === this.selectedId) return;
    this.selectedId = id;
    this.affordanceLayer?.setSelected(id);
    this.syncCaptionContext();
    this.overlaysDirty = true;
    this.refreshHighlight();
  }

  syncCaptionContext() {
    this.labelOverlay.setContext({ selectedId: this.selectedId, hoveredId: this.hoveredId });
  }

  selectEdge(edge) {
    if (edge && this.selectedIds.size > 0) this.select(null);
    this.selectedEdge = edge ?? null;
    this.edgeChrome?.setSelectedEdge(this.selectedEdge);
    this.overlaysDirty = true;
  }

  // The shell must drive the single-edge projection through here: selectEdge would fire a node-clear off lagging scene state and wipe a still-selected edge.
  projectEdge(edge) {
    this.selectedEdge = edge ?? null;
    this.edgeChrome?.setSelectedEdge(this.selectedEdge);
    this.overlaysDirty = true;
  }

  hover(id) {
    if (id === this.hoveredId) return;
    this.hoveredId = id;
    this.nodeBatch.setHover(id, this.elapsedSeconds);
    this.syncCaptionContext();
    this.overlaysDirty = true;
    if (this.options.onNodeHover) this.options.onNodeHover(id);
  }

  setPress(id) { this.nodeBatch.setPress(id, this.elapsedSeconds); }

  // null restores the tool’s default select.
  setEditTap(fn) { this.editTap = fn; }

  // null disarms the hold.
  setLongPress(fn) { this.longPress = fn; }

  hoverEdge(edge) {
    const next = edge ?? null;
    if (next === this.hoveredEdge) return;
    this.hoveredEdge = next;
    this.connectorBatch.setHovered(next);
    this.canvas.style.cursor = next ? 'pointer' : '';
  }

  refreshHighlight() {
    if (this.readOnly) {
      if (this.selectedIds.size > 0) this.nodeBatch.setSelectedSet(this.selectedIds);
      else this.nodeBatch.setSelected(this.selectedId);
      this.connectorBatch.setInSetEdges(this.selectedIds);
      return;
    }
    this.nodeBatch.setSelectedSet(this.selectedIds);
    this.connectorBatch.setInSetEdges(this.selectedIds);
  }

  pick(x, y, pointerType = 'mouse') {
    return this.hitTest(x, y, pointerType).id;
  }

  // A tap among nodes too crowded to tell apart glides the working view in around the tapped point instead of
  // missing; true when it did. At the working view the disc itself is the target, so there is nothing to zoom into.
  zoomIntoCrowd(x, y, pointerType = 'mouse') {
    if (!this.hitTest(x, y, pointerType).crowded) return false;
    if (this.camera.zoom >= this.camera.workingZoom) return false;
    this.camera.glideZoomAround(x, y, this.camera.workingZoom);
    return true;
  }

  hitTest(x, y, pointerType) {
    return pickAt(this.spatialGrid, this.nodesById, this.camera, x, y, pointerType, this.selectedIds.size < 2 ? this.selectedId : null);
  }

  // Nearest branch to the cursor within EDGE_PICK_RADIUS, or null; only meaningful off-node.
  pickEdge(sx, sy) {
    if (!this.renderModel) return null;
    const world = this.camera.screenToWorld(sx, sy);
    const maxDist = EDGE_PICK_RADIUS / this.camera.zoom;
    let best = null;
    let bestDist = maxDist;
    for (const edge of this.renderModel.edges) {
      const from = this.nodesById.get(edge.from);
      const to = this.nodesById.get(edge.to);
      if (!from || !to) continue; // an edge can briefly outrun its endpoints mid-rebuild
      const d = distanceToSegment(world.x, world.y, from.x, from.y, to.x, to.y);
      if (d < bestDist) { bestDist = d; best = edge; }
    }
    return best;
  }
}

function smoothstep(x, edge0, edge1) {
  const t = Math.max(0, Math.min(1, (x - edge0) / (edge1 - edge0)));
  return t * t * (3 - 2 * t);
}

function easeInOutCubic(t) {
  return t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2;
}

function centroid(points) {
  let x = 0;
  let y = 0;
  for (const point of points) { x += point.x; y += point.y; }
  return { x: x / points.length, y: y / points.length };
}

function distanceToSegment(px, py, ax, ay, bx, by) {
  const dx = bx - ax;
  const dy = by - ay;
  const lenSq = dx * dx + dy * dy || 1;
  const t = Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / lenSq));
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}
