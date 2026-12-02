// Each editing gesture becomes a list of stamped writes — a partial subgraph — computed against
// the current lattice, all sharing one HLC stamp so the gesture is atomic on the wire.

import { hlcText } from '../model/ProgressMarks.js';
import { keyBetween, nKeysBetween } from './fractionalIndex.js';

// The links a delete of `doomedIds` makes on the lattice: a step every prerequisite of which is doomed follows the
// steps those prerequisites followed that survive.
export function respliceEdges(nodes, doomedIds) {
  const doomed = new Set(doomedIds);
  const byId = new Map(nodes.map((step) => [step.id, step]));
  const edges = [];
  for (const child of nodes) {
    if (doomed.has(child.id)) continue;
    if (!child.prerequisites.some((id) => doomed.has(id))) continue;
    if (child.prerequisites.some((id) => !doomed.has(id))) continue;
    const survivors = new Set();
    const seen = new Set();
    const stack = [...child.prerequisites];
    while (stack.length > 0) {
      const id = stack.pop();
      if (seen.has(id)) continue;
      seen.add(id);
      for (const parent of byId.get(id)?.prerequisites ?? []) {
        if (doomed.has(parent)) stack.push(parent);
        else survivors.add(parent);
      }
    }
    for (const parent of survivors) if (parent !== child.id) edges.push({ from: parent, to: child.id });
  }
  return edges;
}

function node(id, at, fields) {
  const entry = { id };
  const s = hlcText(at);
  if (fields.created) entry.createdAt = s;
  if (fields.deleted) entry.deletedAt = s;
  if ('label' in fields) { entry.label = fields.label; entry.labelAt = s; }
  if ('icon' in fields) { entry.icon = fields.icon; entry.iconAt = s; }
  if ('color' in fields) { entry.color = fields.color; entry.colorAt = s; }
  if ('order' in fields) { entry.order = fields.order; entry.orderAt = s; }
  if ('status' in fields) { entry.status = fields.status; entry.statusAt = s; }
  if ('description' in fields) { entry.description = fields.description; entry.descriptionAt = s; }
  if ('links' in fields) { entry.links = fields.links; entry.linksAt = s; }
  if ('opens' in fields) { entry.opens = fields.opens; entry.opensAt = s; }
  return entry;
}

const addEdge = (from, to, at) => ({ from, to, addedAt: hlcText(at) });
const removeEdge = (from, to, at) => ({ from, to, removedAt: hlcText(at) });

function kind(id, at, fields) {
  const entry = { id };
  const s = hlcText(at);
  if (fields.created) entry.createdAt = s;
  if (fields.deleted) entry.deletedAt = s;
  if ('hue' in fields) { entry.hue = fields.hue; entry.hueAt = s; }
  if ('label' in fields) { entry.label = fields.label; entry.labelAt = s; }
  if ('description' in fields) { entry.description = fields.description; entry.descriptionAt = s; }
  if ('rank' in fields) { entry.rank = fields.rank; entry.rankAt = s; }
  return entry;
}

// gesture: { kind, ...payload } → { nodes, edges, kinds }, a partial subgraph the caller stamps
// with a frameId/actor, then joins and sends.
export function materialize(gesture, lattice, clock) {
  const at = clock.tick(Date.now());
  const data = lattice.toTreeData();
  const nodes = [];
  const edges = [];
  const kinds = [];
  const g = gesture;

  switch (g.kind) {
    case 'CreateNode': {
      // Slot the new node after its last-ordered sibling, so a create appends rather than renumbers.
      if (g.prerequisites && lattice.nodes.has(g.id)) break;
      const prerequisites = g.prerequisites ? [...new Set(g.prerequisites)] : (g.parentId ? [g.parentId] : []);
      const parentId = prerequisites[0] ?? null;
      const siblings = data.nodes.filter((n) => (parentId ? n.prerequisites.includes(parentId) : n.prerequisites.length === 0));
      let lastOrder = null;
      for (const sibling of siblings) if (sibling.order && (lastOrder === null || sibling.order > lastOrder)) lastOrder = sibling.order;
      const order = keyBetween(lastOrder, null);
      nodes.push(node(g.id, at, { created: true, label: g.label ?? '', icon: g.icon ?? '', color: g.color ?? 'terracotta', order, ...(g.description ? { description: g.description } : {}), ...(g.links?.length ? { links: g.links } : {}) }));
      for (const parent of prerequisites) edges.push(addEdge(parent, g.id, at));
      break;
    }
    // The whole pasted subgraph lands as one gesture: one stamp, one persist, one undo entry.
    case 'ImportSubgraph': {
      // Seed order so a graft appends after the parent's children; an empty order sorts first.
      const primaryParent = new Map();
      for (const e of g.edges) if (!primaryParent.has(e.to)) primaryParent.set(e.to, e.from);
      const needKeys = new Map();
      for (const n of g.nodes) {
        if (n.order) continue;
        const parentId = primaryParent.get(n.id) ?? '';
        if (!needKeys.has(parentId)) needKeys.set(parentId, []);
        needKeys.get(parentId).push(n.id);
      }
      const seeded = new Map();
      for (const [parentId, ids] of needKeys) {
        const siblings = data.nodes.filter((nd) => (parentId ? nd.prerequisites.includes(parentId) : nd.prerequisites.length === 0));
        let lastOrder = null;
        for (const sibling of siblings) if (sibling.order && (lastOrder === null || sibling.order > lastOrder)) lastOrder = sibling.order;
        nKeysBetween(lastOrder, null, ids.length).forEach((key, i) => seeded.set(ids[i], key));
      }
      for (const n of g.nodes) {
        nodes.push(node(n.id, at, {
          created: true,
          label: n.label ?? '',
          icon: n.icon ?? '',
          color: n.color ?? 'terracotta',
          order: n.order ?? seeded.get(n.id) ?? '',
          ...(n.status ? { status: n.status } : {}),
          ...(n.description ? { description: n.description } : {}),
          ...(n.links?.length ? { links: n.links } : {}),
        }));
      }
      for (const e of g.edges) edges.push(addEdge(e.from, e.to, at));
      const baseRank = lattice.nextRank();
      (g.kinds ?? []).forEach((k, i) => kinds.push(kind(k.id, at, {
        created: true, hue: k.hue, label: k.label ?? '', description: k.description ?? '', rank: baseRank + i,
      })));
      break;
    }
    case 'ResurrectNode': nodes.push(node(g.id, at, { created: true })); break;  // life only; the tombstoned fields survive
    case 'RenameNode': nodes.push(node(g.id, at, { label: g.label })); break;
    case 'DescribeNode': nodes.push(node(g.id, at, { description: g.description })); break;
    case 'SetNodeColor': nodes.push(node(g.id, at, { color: g.color })); break;
    // The tree a step opens, '' for none. A step the tree does not hold, or one that opens that tree already, writes nothing.
    case 'SetNodeTree': {
      const step = data.nodes.find((entry) => entry.id === g.id);
      if (step && (step.opens ?? '') !== g.opens) nodes.push(node(g.id, at, { opens: g.opens }));
      break;
    }
    case 'EditNode': {
      if (!data.nodes.some((entry) => entry.id === g.id)) break;
      const fields = {};
      for (const field of ['label', 'description', 'color']) {
        if (field in g) fields[field] = g[field];
      }
      if (Object.keys(fields).length > 0) nodes.push(node(g.id, at, fields));
      for (const id of g.addPrerequisites ?? []) edges.push(addEdge(id, g.id, at));
      for (const id of g.removePrerequisites ?? []) edges.push(removeEdge(id, g.id, at));
      break;
    }
    case 'SetNodeOrder': nodes.push(node(g.id, at, { order: g.order })); break;  // one register write; siblings re-sort, none renumber
    case 'AddEdge': edges.push(addEdge(g.from, g.to, at)); break;
    case 'RemoveEdge': edges.push(removeEdge(g.from, g.to, at)); break;
    case 'ReconnectEdge':
      edges.push(removeEdge(g.oldFrom, g.oldTo, at));
      edges.push(addEdge(g.newFrom, g.newTo, at));
      break;
    case 'DeleteNode':
    case 'BulkDelete': {
      const present = new Set(data.nodes.map((entry) => entry.id));
      const ids = g.kind === 'DeleteNode' ? [g.id] : g.nodeIds;
      const doomed = new Set(ids.filter((id) => present.has(id)));
      for (const id of doomed) nodes.push(node(id, at, { deleted: true }));
      for (const edge of respliceEdges(data.nodes, doomed)) edges.push(addEdge(edge.from, edge.to, at));
      for (const edge of lattice.presentEdges()) {
        if (doomed.has(edge.from) || doomed.has(edge.to)) edges.push(removeEdge(edge.from, edge.to, at));
      }
      for (const edge of g.edges ?? []) {
        if (doomed.has(edge.from) || doomed.has(edge.to)) continue;
        edges.push(removeEdge(edge.from, edge.to, at));
      }
      break;
    }
    // Every step that opens the tree `from` opens `to` instead, as when a claim must give that tree a fresh id.
    case 'Repoint': {
      for (const step of data.nodes) if (step.opens === g.from) nodes.push(node(step.id, at, { opens: g.to }));
      break;
    }
    // Steps a removal elsewhere takes, as the server's delete with prune does: each tombstoned with every edge touching
    // it, nothing respliced.
    case 'PruneNodes': {
      const present = new Set(data.nodes.map((entry) => entry.id));
      const doomed = new Set(g.nodeIds.filter((id) => present.has(id)));
      for (const id of doomed) nodes.push(node(id, at, { deleted: true }));
      for (const edge of lattice.presentEdges()) {
        if (doomed.has(edge.from) || doomed.has(edge.to)) edges.push(removeEdge(edge.from, edge.to, at));
      }
      break;
    }
    case 'BulkRecolor': {
      const present = new Set(data.nodes.map((n) => n.id));
      for (const id of g.nodeIds) if (present.has(id)) nodes.push(node(id, at, { color: g.color }));
      break;
    }
    case 'RenameKind': kinds.push(kind(g.id, at, { label: g.label })); break;
    case 'DescribeKind': kinds.push(kind(g.id, at, { description: g.description })); break;
    case 'AddKind':
      kinds.push(kind(g.id, at, { created: true, hue: g.hue, rank: lattice.nextRank() }));
      break;
    case 'RemoveKind': kinds.push(kind(g.id, at, { deleted: true })); break;
    case 'ReorderKinds':
      g.order.forEach((id, i) => kinds.push(kind(id, at, { rank: i })));
      break;
    case 'RecolorKind': {
      const target = data.kinds.find((k) => k.id === g.id);
      const oldHue = target?.hue;
      kinds.push(kind(g.id, at, { hue: g.hue }));
      if (!oldHue) break;
      // Every node holding the old hue moves with its kind, the deleted ones too, as the server's RecolorKind does.
      for (const n of data.nodes) if (n.color === oldHue) nodes.push(node(n.id, at, { color: g.hue }));
      for (const id of lattice.deletedNodesWithColor(oldHue)) nodes.push(node(id, at, { color: g.hue }));
      break;
    }
    default: break;
  }

  return { nodes, edges, kinds };
}
