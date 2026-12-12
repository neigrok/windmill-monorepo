// @ts-check
import { compareText } from '../../../platform/domain-kit/entities.js';
import { Stamp } from '../../../../../packages/api-contract/sync/reference/core/stamp.js';
import { RoadmapFolder, RoadmapTree } from './records.js';
import { folderNameKey } from './roadmapRules.js';
import { components, FollowGraph } from './graph.js';

/** @typedef {{root:string,parent:import('./records.js').Parent|null,path:{tree:string,step:string,title:string|null}[],depth:number}} Place */
/** @typedef {{standing:'standing'|'hidden'|'unknown',place:Place|null,title:string|null}} Location */
/** @typedef {{stamp:string,at:number|null}} LatestMark */
/** @typedef {{node:string,kind:'subtree'|'pointer',tree:string,status:'loaded'|'unread'|'unknown'|'dangling'}} Opening */
/** @typedef {{tree:string,done:number,total:number}} Told */
/** @typedef {{tree:string,title:string,text:string,own:boolean}} TreeGuide */
/** @typedef {{folder:string,title:string,text:string,own:true}} FolderGuide */

// What stands complete in one roadmap whose openings are known: a present step that opens or owns a roadmap, where its
// opening does not dangle, exactly when that roadmap is complete, whatever its mark; any other present step, one whose
// pointer dangles included, by its mark.
/** @param {RoadmapTree} tree @param {(node: string) => {dangling: boolean, complete: boolean} | null | undefined} openingOf */
export function completedOf(tree, openingOf) {
  return new Set(tree.nodes.filter((node) => {
    if (!node.present) return false;
    const opening = openingOf(node.id);
    if (opening && !opening.dangling) return opening.complete;
    return tree.marks.get(node.id)?.status === 'complete';
  }).map((node) => node.id));
}

export class RoadmapAccount {
  // `told` is what a read elsewhere says roadmaps have come to, as a reader's progress answer names its subtrees: one the
  // device holds no read copy of counts as it is told, and completes once it has steps and every one is done. `folders` are
  // the person's folders; a deleted one files nothing, as one the account does not hold. Present folders whose names
  // collide (`folderNameKey`) are twins, read as one: the one born first, then by id, which `elders` names for each.
  /** @param {RoadmapTree[]} trees @param {{told?: Told[], folders?: import('./records.js').FolderInput[]}} [elsewhere] */
  constructor(trees, { told = [], folders = [] } = {}) {
    this.trees = new Map([...trees].sort((a, b) => compareText(a.id, b.id)).map((tree) => [tree.id, tree]));
    if (this.trees.size !== trees.length) throw new TypeError('Duplicate normalized tree identity');
    if (new Set(folders.map((folder) => folder.id)).size !== folders.length) throw new TypeError('Duplicate normalized folder identity');
    /** @type {Map<string,RoadmapFolder>} */
    this.foldersById = new Map(folders.map((folder) => new RoadmapFolder(folder)).filter((folder) => folder.present)
      .sort((a, b) => Stamp.compare(a.born, b.born) || compareText(a.id, b.id)).map((folder) => [folder.id, folder]));
    /** @type {Map<string,string>} */
    const elderByName = new Map();
    /** @type {Map<string,string>} */
    this.elders = new Map();
    for (const folder of this.foldersById.values()) {
      const key = folderNameKey(folder.name);
      if (!elderByName.has(key)) elderByName.set(key, folder.id);
      this.elders.set(folder.id, /** @type {string} */ (elderByName.get(key)));
    }
    /** @type {Map<string,Location>} */
    this.locations = new Map();
    for (const id of this.trees.keys()) this.locate(id);
    /** @type {Map<string,{done:number,total:number}>} */
    this.told = new Map(told.filter(({ tree }) => this.locations.get(tree)?.standing !== 'hidden'
      && !(this.trees.get(tree)?.read === 'loaded' && this.locations.get(tree)?.standing === 'standing'))
      .map(({ tree, done, total }) => [tree, { done, total }]));
    /** @type {Map<string,Opening[]>} */
    this.openings = new Map();
    /** @type {Map<string,{node:string,tree:string}[]>} */
    this.staleBranches = new Map();
    /** @type {Map<string,{tree:string,node:string}[]>} */
    this.openers = new Map();
    /** @type {Map<string,number>} */
    this.pending = new Map();
    /** @type {Set<string>} */
    this.complete = new Set();
    /** @type {Map<string,LatestMark|null>} */
    this.latestMarks = new Map();
    const ready = [];
    for (const [id, tree] of this.trees) {
      const location = this.locations.get(id);
      if (location?.standing !== 'standing' || tree.read !== 'loaded') continue;
      const nodes = tree.nodes.filter((node) => node.present);
      const openings = [];
      const stale = [];
      let pending = nodes.length;
      let latest = /** @type {LatestMark|null} */ (null);
      for (const node of nodes) {
        const pointer = tree.pointers.get(node.id);
        let branch = node.branch;
        if (branch !== null) {
          const child = this.trees.get(branch);
          const place = this.locations.get(branch);
          if (child && (place?.standing === 'hidden' || (child.read === 'loaded' && (child.parent?.tree !== id || child.parent.step !== node.id)))) {
            stale.push({ node: node.id, tree: branch });
            branch = null;
          }
        }
        const target = branch ?? (pointer?.present ? pointer.opens : null);
        if (target !== null) {
          const kind = branch === null ? 'pointer' : 'subtree';
          const opened = this.trees.get(target);
          const standing = this.locations.get(target)?.standing;
          let status = /** @type {Opening['status']} */ ('unknown');
          if (opened && standing === 'hidden') status = 'dangling';
          else if (opened && standing === 'standing') status = opened.read;
          openings.push({ node: node.id, kind: /** @type {Opening['kind']} */ (kind), tree: target, status });
          if (status !== 'dangling') {
            if (status === 'loaded' || status === 'unread' || (status === 'unknown' && this.told.has(target))) {
              if (!this.openers.has(target)) this.openers.set(target, []);
              this.openers.get(target)?.push({ tree: id, node: node.id });
            }
            continue;
          }
        }
        const mark = tree.marks.get(node.id);
        if (mark?.status !== 'complete') continue;
        pending--;
        if (mark.stamp && mark.stamp !== Stamp.UNSET) latest = laterMark(latest, { stamp: mark.stamp, at: mark.at });
      }
      this.openings.set(id, openings);
      this.staleBranches.set(id, stale);
      this.pending.set(id, pending);
      this.latestMarks.set(id, latest);
      if (nodes.length && pending === 0) ready.push(id);
    }
    for (const [id, { done, total }] of this.told) if (total > 0 && done === total) ready.push(id);
    while (ready.length) {
      const id = ready.pop();
      if (id === undefined || this.complete.has(id)) continue;
      this.complete.add(id);
      for (const opener of this.openers.get(id) ?? []) {
        const remaining = (this.pending.get(opener.tree) ?? 0) - 1;
        this.pending.set(opener.tree, remaining);
        this.latestMarks.set(opener.tree, laterMark(this.latestMarks.get(opener.tree) ?? null, this.latestMarks.get(id) ?? null));
        if (remaining === 0) ready.push(opener.tree);
      }
    }
    const ids = [...this.trees.keys()].filter((id) => this.locations.get(id)?.standing === 'standing');
    const slots = new Map(ids.map((id, slot) => [id, slot]));
    const adjacency = ids.map((id) => (this.openers.get(id) ?? []).flatMap((opener) => {
      const slot = slots.get(opener.tree);
      return slot === undefined ? [] : [slot];
    }));
    this.loops = components(adjacency).groups.filter((group) => group.length > 1 || (adjacency[group[0] ?? 0] ?? []).includes(group[0] ?? 0))
      .map((group) => group.map((slot) => ids[slot] ?? '').sort(compareText)).sort((a, b) => compareText(a[0] ?? '', b[0] ?? ''));
    this.loopOf = new Map(this.loops.flatMap((loop, index) => loop.map((id) => [id, index])));
  }

  /** @param {string} id @returns {Location} */
  locate(id) {
    const known = this.locations.get(id);
    if (known) return known;
    /** @type {RoadmapTree[]} */
    const path = [];
    const seen = new Set();
    let current = id;
    let base = /** @type {Location} */ ({ standing: 'unknown', place: null, title: null });
    while (!seen.has(current)) {
      seen.add(current);
      const location = this.locations.get(current);
      if (location) { base = location; break; }
      const tree = this.trees.get(current);
      if (!tree) break;
      // D-3: a root stands once its tree scope holds its meta; one read without it (a creation or a fork under way) does not.
      if (!tree.present || (tree.parent === null && tree.read === 'loaded' && tree.meta === null)) {
        base = { standing: 'hidden', place: null, title: null };
        this.locations.set(current, base);
        break;
      }
      if (tree.parent === null) {
        base = { standing: 'standing', place: { root: tree.id, parent: null, path: [], depth: 0 }, title: tree.read === 'loaded' ? tree.meta?.title ?? null : null };
        this.locations.set(current, base);
        break;
      }
      path.push(tree);
      current = tree.parent.tree;
    }
    for (const tree of path.reverse()) {
      const parent = tree.parent;
      const parentTree = parent ? this.trees.get(parent.tree) : undefined;
      const step = parent ? parentTree?.nodesById.get(parent.step) : undefined;
      if (base.standing === 'standing' && parentTree?.read !== 'loaded') base = { standing: 'unknown', place: null, title: null };
      else if (base.standing === 'standing' && !step?.present) base = { standing: 'hidden', place: null, title: null };
      else if (base.place && parent && step) base = { standing: 'standing', title: step.label, place: {
        root: base.place.root, parent, path: [...base.place.path, { ...parent, title: base.title }], depth: base.place.depth + 1,
      } };
      this.locations.set(tree.id, base);
    }
    return this.locations.get(id) ?? base;
  }

  /** @param {string} id */
  counts(id) {
    const tree = this.trees.get(id);
    if (!tree || tree.read !== 'loaded' || this.locations.get(id)?.standing !== 'standing') return this.told.get(id) ?? null;
    const total = tree.nodes.filter((node) => node.present).length;
    return { done: total - (this.pending.get(id) ?? total), total };
  }

  /** @param {string} id */
  completedNodes(id) {
    const tree = this.trees.get(id);
    if (!tree) return new Set();
    const openings = new Map((this.openings.get(id) ?? []).map((opening) => [opening.node, opening]));
    return completedOf(tree, (node) => {
      const opening = openings.get(node);
      return opening && { dangling: opening.status === 'dangling', complete: this.complete.has(opening.tree) };
    });
  }

  // The account as a pointer from `step` in roadmap `tree` to `target` would leave it: the pointer replaces any the step
  // holds, and a step the roadmap holds no record of stands in it. What the step comes to is then the account's own rule:
  // a pointer at a roadmap that stands, a root or a subtree, follows that roadmap, one at a hidden roadmap dangles and
  // leaves the step its mark.
  /** @param {string} step @param {string} tree @param {string} target */
  pointing(step, tree, target) {
    const trees = [...this.trees.values()].map((held) => {
      if (held.id !== tree) return held;
      const json = held.json;
      const nodes = held.nodesById.has(step) ? json.nodes ?? [] : [...json.nodes ?? [], { id: step }];
      return new RoadmapTree({ ...json, nodes, pointers: [...json.pointers ?? [], { node: step, present: true, opens: target }] });
    });
    return new RoadmapAccount(trees, { told: [...this.told].map(([id, { done, total }]) => ({ tree: id, done, total })), folders: [...this.foldersById.values()] });
  }

  /** @param {string} id */
  graph(id) {
    const tree = this.trees.get(id);
    if (!tree || this.locations.get(id)?.standing !== 'standing' || tree.read !== 'loaded') return null;
    const progress = this.progress(id);
    return new FollowGraph(tree, this.completedNodes(id), new Map((progress?.dates ?? []).map((date) => [date.node, date.at])));
  }

  /** @param {string} id */
  progress(id) {
    const tree = this.trees.get(id);
    if (!tree || tree.read !== 'loaded' || this.locations.get(id)?.standing !== 'standing') return null;
    const completed = [...this.completedNodes(id)];
    const openings = new Map((this.openings.get(id) ?? []).map((opening) => [opening.node, opening]));
    const dates = completed.map((node) => {
      const mark = tree.marks.get(node);
      const opening = openings.get(node);
      if (!opening || opening.status === 'dangling') return { node, at: mark?.at ?? null };
      if (mark?.status === 'complete' && (this.told.has(opening.tree) || (mark.stamp && mark.stamp !== Stamp.UNSET))) return { node, at: mark.at };
      const setAt = opening.kind === 'subtree' ? tree.nodesById.get(node)?.branchStamp : tree.pointers.get(node)?.setAt;
      const pointer = setAt && setAt !== Stamp.UNSET ? { stamp: setAt, at: Stamp.parse(setAt).ms } : null;
      return { node, at: laterMark(this.latestMarks.get(opening.tree) ?? null, pointer)?.at ?? null };
    });
    return { completed, dates };
  }

  /** @param {string} target */
  waysBack(target) {
    /** @type {Map<string,{distance:number,next:string|null}>} */
    const ways = new Map();
    if (this.locations.get(target)?.standing !== 'standing') return ways;
    ways.set(target, { distance: 0, next: null });
    let level = [target];
    let distance = 0;
    while (level.length) {
      distance++;
      const above = [];
      for (const below of level) {
        for (const opener of this.openers.get(below) ?? []) {
          const old = ways.get(opener.tree);
          if (!old) { ways.set(opener.tree, { distance, next: below }); above.push(opener.tree); }
          else if (old.distance === distance && old.next !== null && compareText(below, old.next) < 0) old.next = below;
        }
      }
      level = above;
    }
    return ways;
  }

  // The guides above a roadmap that stands and its own: the nearest eight roadmaps' that are not empty, farthest first;
  // before them, outside the eight, the guide of the folder it is in, where that is not empty.
  /** @param {string} id @returns {(FolderGuide | TreeGuide)[]} */
  guides(id) {
    if (this.locations.get(id)?.standing !== 'standing') return [];
    const candidates = [...this.waysBack(id)].flatMap(([treeId, way]) => {
      const tree = this.trees.get(treeId);
      if (!tree || tree.read !== 'loaded' || !tree.meta || tree.meta.guide === '') return [];
      return [{ tree: treeId, title: this.locations.get(treeId)?.title ?? '', text: tree.meta.guide, own: !tree.meta.guideInherited, distance: way.distance }];
    });
    candidates.sort((a, b) => a.distance - b.distance || compareText(a.tree, b.tree));
    const folder = this.foldersById.get(this.folderOf(id) ?? '');
    return [
      ...(folder === undefined || folder.guide === '' ? [] : [{ folder: folder.id, title: folder.name, text: folder.guide, own: /** @type {const} */ (true) }]),
      ...candidates.slice(0, 8).sort((a, b) => b.distance - a.distance || compareText(a.tree, b.tree)).map(({ distance, ...guide }) => guide),
    ];
  }

  // The folder a roadmap that stands is in: its root's, while that folder is present, read as the eldest of its twins. A
  // subtree is where its root is, so the folder its own record names is never read; a root filed in a deleted folder, or
  // one the account does not hold, is in none.
  /** @param {string} id @returns {string | null} */
  folderOf(id) {
    const root = this.locate(id).place?.root;
    const folder = root === undefined ? null : this.trees.get(root)?.folder ?? null;
    return folder === null ? null : this.elders.get(folder) ?? null;
  }

  // The person's folders as their list shows them: each present one that is no younger twin, by name in byte order, then
  // id, under its own name and guide, with the roadmaps of `list` in it or in its twins, in that order.
  folders() {
    const listed = this.list();
    return [...this.foldersById.values()].filter((folder) => this.elders.get(folder.id) === folder.id)
      .sort((a, b) => compareText(a.name, b.name) || compareText(a.id, b.id))
      .map(({ id, name, guide }) => ({ id, name, guide, roadmaps: listed.filter((row) => this.folderOf(row.id) === id).map((row) => row.id) }));
  }

  // The folders that have twins, as `folders` lists them, each with its younger twins in the order they were born.
  twins() {
    return this.folders().flatMap(({ id }) => {
      const [, ...twins] = this.sameFolder(id);
      return twins.length === 0 ? [] : [{ folder: id, twins }];
    });
  }

  // The present folders read as one with `folder`: the eldest, then its younger twins in the order they were born;
  // `folder` alone where it has none.
  /** @param {string} folder @returns {string[]} */
  sameFolder(folder) {
    const elder = this.elders.get(folder);
    return elder === undefined ? [folder] : [...this.elders].filter(([, of]) => of === elder).map(([id]) => id);
  }

  // What each step of one tree opens comes to, read without reading every tree: whether that tree is complete, how far
  // it is and whether it leads back to this one.
  /** @param {string} id */
  openingsOf(id) {
    return (this.openings.get(id) ?? []).map((opening) => ({ ...opening,
      complete: opening.status !== 'dangling' && this.complete.has(opening.tree),
      counts: opening.status === 'dangling' ? null : this.counts(opening.tree),
      loop: opening.status !== 'dangling' && opening.status !== 'unknown' && this.loopOf.has(id) && this.loopOf.get(id) === this.loopOf.get(opening.tree),
    }));
  }

  // The person's own roadmaps as their list shows them: each root of theirs that stands, newest first by when the server
  // last received a record of it, or, of a roadmap no server has received, by its newest stamp the device holds; one with
  // neither last, ties in id byte order.
  list() {
    const recency = (/** @type {RoadmapTree} */ tree) => tree.updatedAt ?? tree.stampedAt;
    return [...this.trees.values()]
      .filter((tree) => tree.own && this.locate(tree.id).standing === 'standing' && this.locate(tree.id).place?.parent === null)
      .sort((a, b) => Number(recency(a) === null) - Number(recency(b) === null) || (recency(b) ?? 0) - (recency(a) ?? 0) || compareText(a.id, b.id))
      .flatMap((tree) => this.listing(tree.id) ?? []);
  }

  // A roadmap that stands, whoever owns it, as a list shows it: what a reader names a roadmap someone else shared by, and
  // the hue most of its steps wear, null while the device has not read it. Null for one that does not stand.
  /** @param {string} id */
  listing(id) {
    const tree = this.trees.get(id);
    if (!tree || this.locate(id).standing !== 'standing') return null;
    return { id, title: this.locate(id).title, counts: this.counts(id), updatedAt: tree.updatedAt, hue: tree.read === 'loaded' ? tree.wornHue : null };
  }

  // The roadmaps a step of `from` may be pointed at: the person's own that stand, each root in the list's order followed
  // by the roadmaps under it, depth first, a roadmap's subtrees in the authored order of the steps that own them. `loops`
  // marks each a pointer from `from` would close a loop with: `from` itself and every roadmap it is reached from.
  /** @param {string} from */
  openable(from) {
    const reached = this.waysBack(from);
    // The subtrees that stand under each step, by the roadmap that holds the step.
    /** @type {Map<string,Map<string,string[]>>} */
    const subtrees = new Map();
    for (const id of this.trees.keys()) {
      const { standing, place } = this.locate(id);
      if (standing !== 'standing' || !place?.parent) continue;
      const steps = subtrees.get(place.parent.tree) ?? new Map();
      steps.set(place.parent.step, [...steps.get(place.parent.step) ?? [], id]);
      subtrees.set(place.parent.tree, steps);
    }
    /** @type {{id:string,title:string|null,parent:import('./records.js').Parent|null,depth:number,counts:{done:number,total:number}|null,loops:boolean}[]} */
    const rows = [];
    const visit = (/** @type {string} */ id) => {
      const { title, place } = this.locate(id);
      rows.push({ id, title, parent: place?.parent ?? null, depth: place?.depth ?? 0, counts: this.counts(id), loops: reached.has(id) });
      const steps = subtrees.get(id);
      if (!steps) return;
      for (const step of this.trees.get(id)?.nodes ?? []) for (const subtree of steps.get(step.id) ?? []) visit(subtree);
    };
    for (const { id } of this.list()) visit(id);
    return rows;
  }

  // What goes with the roadmap `id` when it dies: for it and every roadmap under it, the present steps of the person's
  // other alive roadmaps outside that branch, standing or hidden, whose pointer opens one of them, roadmaps in id byte
  // order, steps in authored order. A step that owns a subtree is none of them: its pointer is not read.
  /** @param {string} id */
  openersOf(id) {
    const branch = new Set([id]);
    for (const holder of branch) {
      for (const tree of this.trees.values()) if (tree.present && tree.parent?.tree === holder) branch.add(tree.id);
    }
    return [...this.trees.values()].flatMap((tree) => {
      if (branch.has(tree.id) || !tree.present) return [];
      const steps = tree.nodes.filter((node) => {
        const pointer = tree.pointers.get(node.id);
        return node.present && node.branch === null && pointer?.present && branch.has(pointer.opens);
      }).map((node) => node.id);
      return steps.length ? [{ tree: tree.id, steps }] : [];
    });
  }

  result() {
    return { trees: [...this.trees].map(([id, tree]) => {
      const location = this.locate(id);
      return { id, ...location, read: tree.read, counts: this.counts(id), complete: this.complete.has(id), openings: this.openingsOf(id) };
    }), loops: this.loops };
  }
}

/** @param {LatestMark|null} a @param {LatestMark|null} b */
function laterMark(a, b) {
  if (a === null) return b;
  if (b === null) return a;
  return Stamp.compare(a.stamp, b.stamp) < 0 ? b : a;
}
