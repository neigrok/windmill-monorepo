// @ts-check
import { Id, compareText } from '../../../platform/domain-kit/entities.js';
import { dropKey, isOrderKey } from '../../../../../packages/api-contract/sync/reference/core/fracindex.js';
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { Stamp } from '../../../../../packages/api-contract/sync/reference/core/stamp.js';
import { HUES, RoadmapScopes, folderNameKey } from './roadmapRules.js';

/** @typedef {{id:string, present?:boolean, born?:string|null, rc?:number|null, ru?:number|null, label?:string, icon?:string, color?:string, ord?:string, status?:string, description?:string, links?:{url:string,label:string}[], branch?:string|null, branchStamp?:string|null}} StepInput */
/** @typedef {{id:string, present?:boolean, born?:string|null, hue:string, label?:string, description?:string, ord?:string}} KindInput */
/** @typedef {{from:string,to:string,present:boolean}} Edge */
/** @typedef {{node:string,status:string,outOfOrder?:boolean,recordedAt:number|null,deviceAt:number|null,stamp?:string|null}} MarkInput */
/** @typedef {{node:string,present:boolean,opens:string,setAt?:string|null}} Pointer */
/** @typedef {{tree:string,step:string}} Parent */
/** @typedef {{title:string,guide:string,guideInherited:boolean,root:string,depth:number,visibility:string,reach:string,forkedFrom:string|null}} Metadata */
/** @typedef {{id:string,present?:boolean,read?:'loaded'|'unread',own?:boolean,folder?:string|null,updatedAt?:number|null,stampedAt?:number|null,parent?:Parent|null,meta?:Partial<Metadata>|null,nodes?:StepInput[],edges?:Edge[],kinds?:KindInput[],marks?:MarkInput[],pointers?:Pointer[]}} TreeInput */
/** @typedef {{id:string,present?:boolean,born?:string|null,name?:string,guide?:string}} FolderInput */

export class Step {
  /** @param {StepInput} input */
  constructor(input) {
    this.id = input.id;
    this.present = input.present ?? true;
    this.born = input.born ?? Stamp.UNSET;
    this.rc = input.rc ?? null;
    this.ru = input.ru ?? null;
    this.label = input.label ?? '';
    this.icon = input.icon ?? '';
    this.color = input.color ?? 'terracotta';
    this.ord = input.ord ?? '';
    this.status = input.status ?? 'none';
    this.description = input.description ?? '';
    this.links = (input.links ?? []).map((link) => ({ ...link }));
    this.branch = input.branch ?? null;
    this.branchStamp = input.branchStamp ?? null;
  }

  // When the person made the step: its birth stamp's time, the device's, else the server's receipt of its create where its
  // birth holds no time (an unset birth, or one at the epoch).
  /** @returns {number|null} */
  get createdAt() {
    const born = Stamp.parse(this.born).ms;
    return born > 0 ? born : this.rc;
  }
}

// A person's `progress` mark on a step: the time the server received it, the device's, and its stamp.
export class Mark {
  /** @param {MarkInput} input */
  constructor(input) {
    this.node = input.node;
    this.status = input.status;
    this.outOfOrder = input.outOfOrder ?? false;
    this.recordedAt = input.recordedAt ?? null;
    this.deviceAt = input.deviceAt ?? null;
    this.stamp = input.stamp ?? null;
  }

  // When the person made it: its device's time, else the server's receipt where the mark holds no device time.
  /** @returns {number|null} */
  get at() {
    return this.deviceAt ? this.deviceAt : this.recordedAt;
  }
}

export class Kind {
  /** @param {KindInput} input */
  constructor(input) {
    this.id = input.id;
    this.present = input.present ?? true;
    this.born = input.born ?? Stamp.UNSET;
    this.hue = input.hue;
    this.label = input.label ?? '';
    this.description = input.description ?? '';
    this.ord = input.ord ?? '';
  }
}

// A tree's records by slot: its present steps first, each at its slot in authored order, then every other id a live
// link names, in link order, with each vertex's parents and children over the live links; and which present steps
// the tree's own marks complete, and when, a step that owns a subtree or opens a roadmap taking none. A tree derives
// it once and every read over the tree shares it.
export class TreeIndex {
  /** @param {Step[]} nodes @param {Edge[]} edges @param {Map<string,Mark>} marks @param {Map<string,Pointer>} pointers */
  constructor(nodes, edges, marks, pointers) {
    this.nodes = nodes.filter((node) => node.present);
    this.ids = this.nodes.map((node) => node.id);
    this.slot = new Map(this.ids.map((id, index) => [id, index]));
    this.edges = edges.filter((edge) => edge.present);
    /** @type {string[]} */
    this.rawIds = [...this.ids];
    /** @type {Map<string,number>} */
    this.rawSlot = new Map(this.slot);
    /** @type {number[][]} */
    this.parents = this.ids.map(() => []);
    /** @type {number[][]} */
    this.children = this.ids.map(() => []);
    /** @type {(id: string) => number} */
    const vertexOf = (id) => {
      const known = this.rawSlot.get(id);
      if (known !== undefined) return known;
      this.rawSlot.set(id, this.rawIds.length);
      this.rawIds.push(id);
      this.parents.push([]);
      this.children.push([]);
      return this.rawIds.length - 1;
    };
    for (const edge of this.edges) {
      const from = vertexOf(edge.from);
      const to = vertexOf(edge.to);
      this.parents[to]?.push(from);
      this.children[from]?.push(to);
    }
    // Which present steps take the person's mark: none that owns a subtree or holds a pointer, whatever it opens.
    this.takesMark = Uint8Array.from(this.nodes, (node) => (node.branch || pointers.get(node.id)?.present ? 0 : 1));
    this.markedDone = new Uint8Array(this.ids.length);
    /** @type {(number|null)[]} */
    this.markedAt = this.ids.map(() => null);
    for (const mark of marks.values()) {
      const slot = this.slot.get(mark.node);
      if (slot === undefined) continue;
      this.markedAt[slot] = mark.at;
      if (mark.status === 'complete' && this.takesMark[slot] === 1) this.markedDone[slot] = 1;
    }
  }

  // The steps a present step is linked from over live links that the tree holds no present step of: the absent steps
  // it follows through (D-5). None for a step that is not present.
  /** @param {string} id */
  absentParents(id) {
    const slot = this.slot.get(id);
    if (slot === undefined) return [];
    return (this.parents[slot] ?? []).map((vertex) => this.rawIds[vertex] ?? '').filter((from) => !this.slot.has(from));
  }
}

// A roadmap's normalized records. `own` says it is in the person's own list; `folder` is the folder its
// record is filed in, null for none, which the account reads for a root alone; `updatedAt` is when the server last received
// any record of it, null where it has received none; `stampedAt` is the time of the newest engine stamp the device holds of
// it, null where it holds none; `meta` is null while its tree scope holds no meta, and its `forkedFrom` names the roadmap a
// fork was copied from, null for one that is no fork.
export class RoadmapTree {
  /** @param {TreeInput} input */
  constructor(input) {
    this.id = input.id;
    this.present = input.present ?? true;
    this.read = input.read ?? 'loaded';
    this.own = input.own ?? false;
    this.folder = input.folder ?? null;
    this.updatedAt = input.updatedAt ?? null;
    this.stampedAt = input.stampedAt ?? null;
    this.parent = input.parent ? { ...input.parent } : null;
    this.meta = input.meta === null ? null
      : { title: '', guide: '', guideInherited: false, root: input.id, depth: 0, visibility: 'private', reach: 'private', forkedFrom: null, ...input.meta };
    this.nodes = (input.nodes ?? []).map((node) => new Step(node)).sort(authoredOrder);
    this.nodesById = new Map(this.nodes.map((node) => [node.id, node]));
    this.edges = (input.edges ?? []).map((edge) => ({ ...edge })).sort(edgeOrder);
    this.kinds = (input.kinds ?? []).map((kind) => new Kind(kind)).sort(authoredOrder);
    this.marks = new Map((input.marks ?? []).map((mark) => [mark.node, new Mark(mark)]));
    this.pointers = new Map((input.pointers ?? []).map((pointer) => [pointer.node, { ...pointer }]));
    this.index = new TreeIndex(this.nodes, this.edges, this.marks, this.pointers);
    if (this.nodesById.size !== this.nodes.length || new Set(this.kinds.map((kind) => kind.id)).size !== this.kinds.length) {
      throw new TypeError('Duplicate normalized roadmap identity');
    }
  }

  // The hue most of its present steps wear, as the server's list names a roadmap (`dominantKind`): the one hue worn most,
  // or, where hues tie, the hue of the present step of the smallest id, which the server's list reads with no links; a
  // colour no hue names is worn as terracotta. Null with no present step.
  /** @returns {string | null} */
  get wornHue() {
    const present = this.nodes.filter((node) => node.present);
    if (present.length === 0) return null;
    const hueOf = (/** @type {Step} */ step) => (HUES.includes(step.color) ? step.color : 'terracotta');
    const worn = new Map(HUES.map((hue) => [hue, 0]));
    for (const step of present) worn.set(hueOf(step), (worn.get(hueOf(step)) ?? 0) + 1);
    const most = Math.max(...worn.values());
    const leaders = HUES.filter((hue) => worn.get(hue) === most);
    if (leaders.length === 1) return leaders[0] ?? null;
    return hueOf(present.reduce((first, step) => (compareText(step.id, first.id) < 0 ? step : first)));
  }

  // The tree as the plain data it is constructed from, every field spelled, and its folder where it is filed in one.
  /** @returns {TreeInput & {meta: Metadata|null}} */
  get json() {
    return {
      id: this.id, present: this.present, read: /** @type {'loaded'|'unread'} */ (this.read), own: this.own,
      ...(this.folder === null ? {} : { folder: this.folder }), updatedAt: this.updatedAt,
      stampedAt: this.stampedAt,
      parent: this.parent && { ...this.parent }, meta: this.meta && { ...this.meta },
      nodes: this.nodes.map((step) => ({ ...step, links: step.links.map((link) => ({ ...link })) })),
      edges: this.edges.map((edge) => ({ ...edge })),
      kinds: this.kinds.map((kind) => ({ ...kind })),
      marks: [...this.marks.values()].map((mark) => ({ ...mark })),
      pointers: [...this.pointers.values()].map((pointer) => ({ ...pointer })),
    };
  }
}

// A folder of the person's roadmaps, normalized: `present` while its record is alive, `born` its engine stamp, unset where
// nothing says.
export class RoadmapFolder {
  /** @param {FolderInput} input */
  constructor({ id, present = true, born = null, name = '', guide = '' }) {
    this.id = id;
    this.present = present;
    this.born = born ?? Stamp.UNSET;
    this.name = name;
    this.guide = guide;
    Object.freeze(this);
  }
}

// The person's folders as they are read (roadmap-service.md §5.5): the present ones, a deleted folder being none. Folders
// whose names collide (`folderNameKey`) are twins, made on two devices before either saw the other's, and read as one: the
// one born first, then by id, under its own name and guide.
export class Folders {
  /** @param {FolderInput[]} folders */
  constructor(folders = []) {
    if (new Set(folders.map((folder) => folder.id)).size !== folders.length) throw new TypeError('Duplicate normalized folder identity');
    const present = folders.map((folder) => new RoadmapFolder(folder)).filter((folder) => folder.present)
      .sort((a, b) => Stamp.compare(a.born, b.born) || compareText(a.id, b.id));
    // Each name's folders, the eldest first, then its younger twins in the order they were born.
    /** @type {Map<string, RoadmapFolder[]>} */
    this.byName = new Map();
    for (const folder of present) {
      const key = folderNameKey(folder.name);
      this.byName.set(key, [...this.byName.get(key) ?? [], folder]);
    }
    this.groupOf = new Map([...this.byName.values()].flatMap((group) => group.map((folder) => /** @type {const} */ ([folder.id, group]))));
    Object.freeze(this);
  }

  // The folders read as one with `id`, the eldest first; none where it is deleted or not held.
  /** @param {string | null} id @returns {readonly RoadmapFolder[]} */
  group(id) { return this.groupOf.get(id ?? '') ?? []; }

  // The folder `id` is read as, null where it is deleted, not held, or names none.
  /** @param {string | null} id */
  readAs(id) { return this.group(id)[0] ?? null; }

  // The folder that holds a name, null where it is free.
  /** @param {string} name */
  named(name) { return this.byName.get(folderNameKey(name))?.[0] ?? null; }

  // The other folder that holds a name, for the folder `own`, whose name it may be already, or a twin's, or for a new one
  // (null); null where the name is free to it.
  /** @param {string} name @param {string | null} own */
  takenBy(name, own) {
    const holder = this.named(name);
    return holder === this.readAs(own) ? null : holder;
  }

  // The folders as the person's list shows them, by name in byte order, then id.
  listed() {
    return [...this.byName.values()].flatMap(([eldest]) => eldest ?? []).sort((a, b) => compareText(a.name, b.name) || compareText(a.id, b.id));
  }

  // Each listed folder that has twins, with the younger ones in the order they were born.
  twins() {
    return this.listed().flatMap((folder) => {
      const [, ...younger] = this.group(folder.id);
      return younger.length === 0 ? [] : [{ folder: folder.id, twins: younger.map((twin) => twin.id) }];
    });
  }
}

/** @param {{id:string,ord:string,born:string}} a @param {{id:string,ord:string,born:string}} b */
export function authoredOrder(a, b) {
  return compareText(a.ord, b.ord) || Stamp.compare(a.born, b.born) || compareText(a.id, b.id);
}

// The list a drop lands in, as the roadmap draws it: the present records among `siblings` that hold an order key, and the
// moved record even where the device holds it deleted. Two records may hold one key, as the first steps under two parents
// do, and once a link brings both under one parent their births order them. So whether a record already stands where it was
// dropped is asked of the drawn order and not of the keys.
export class DropList {
  /**
   * @param {import('../../../platform/domain-kit/reading.js').Repository<any>} repository
   * @param {string} moved
   * @param {string[]} siblings
   */
  constructor(repository, moved, siblings) {
    const present = siblings.filter((id) => id !== moved && repository.find(new Id(id, repository.type), 'drawn') !== null);
    this.moved = moved;
    this.drawn = [moved, ...present].flatMap((id) => {
      const record = repository.record(id, 'drawn');
      const ord = record?.f?.ord?.[0];
      return typeof ord === 'string' && isOrderKey(ord) ? [{ id, ord, born: record?.born ?? Stamp.UNSET }] : [];
    }).sort(authoredOrder);
    this.members = this.drawn.filter(({ id }) => id !== moved).map(({ id, ord }) => ({ id, key: ord }));
    Object.freeze(this);
  }

  /** @param {string} id */
  has(id) {
    return this.members.some((member) => member.id === id);
  }

  // Whether the moved record is drawn right below `below`, or first where that is null. One without a key stands nowhere.
  /** @param {string | null} below */
  standsBelow(below) {
    const place = this.drawn.findIndex(({ id }) => id === this.moved);
    return place >= 0 && (this.drawn[place - 1]?.id ?? null) === below;
  }

  /** @param {string | null} below */
  keyBelow(below) {
    return dropKey({ stored: this.members, drawn: this.members, moved: this.moved, above: below });
  }
}

/** @param {{from:string,to:string}} a @param {{from:string,to:string}} b */
export function edgeOrder(a, b) {
  return compareText(a.from, b.from) || compareText(a.to, b.to);
}

// The names a note keeps at most, one for each step a roadmap holds at most (§4); the oldest goes first.
const NAMES_KEPT = 10_000;

// The order the device knows of a roadmap's writes (§6), as `landingOrder` reads it: whether the write of a step or a
// link of the device's own has landed, and whether a link met the delete of the step it comes from, the server having
// taken the delete before the link.
/** @typedef {{ step(id: string): boolean, link(from: string, to: string): boolean, met(from: string, to: string): boolean }} LandingOrder */

// The device's own note of what it made and revived in one roadmap (§6), held in its `landing:<tree>` row
// until the person has been told, or until it can tell nothing: its new steps, its new links, the steps its changes
// brought back, and the name of each step a link it still notes comes from, as it was when the device made the link.
// The device keeps nothing of a step deleted elsewhere (engine.md §7.5), so a line that names one reads it here. The
// row never leaves the device.
export class LandingNote {
  /** @param {{nodes?:string[],edges?:string[][],revived?:string[],names?:{id:string,name:string}[]}} note */
  constructor({ nodes = [], edges = [], revived = [], names = [] } = {}) {
    this.nodes = Object.freeze([...nodes]);
    this.edges = Object.freeze(edges.map(([from = '', to = '']) => Object.freeze([from, to])));
    this.revived = Object.freeze([...revived]);
    const linkedFrom = new Set(this.edges.map(([from]) => from));
    this.names = Object.freeze(names.filter(({ id }) => linkedFrom.has(id)).map(({ id, name }) => Object.freeze({ id, name })));
    Object.freeze(this);
  }

  /** @param {unknown} json */
  static of(json) {
    if (json === null || typeof json !== 'object' || Array.isArray(json)) return new LandingNote();
    const note = /** @type {{nodes?:unknown,edges?:unknown,revived?:unknown,names?:unknown}} */ (json);
    const strings = (/** @type {unknown} */ list) => Array.isArray(list) ? list.filter((item) => typeof item === 'string') : [];
    const pairs = Array.isArray(note.edges) ? note.edges.filter((edge) => Array.isArray(edge) && edge.length === 2).map((edge) => strings(edge)) : [];
    const names = Array.isArray(note.names) ? note.names.flatMap((entry) => (entry !== null && typeof entry === 'object'
      && typeof entry.id === 'string' && typeof entry.name === 'string' ? [{ id: entry.id, name: entry.name }] : [])) : [];
    return new LandingNote({ nodes: strings(note.nodes), edges: pairs.filter((edge) => edge.length === 2), revived: strings(note.revived), names });
  }

  // The note with what the device made or revived added; a step's newer name replaces the one noted before.
  /** @param {{nodes?:string[],edges?:string[][],revived?:string[],names?:{id:string,name:string}[]}} made */
  adding({ nodes = [], edges = [], revived = [], names = [] }) {
    const key = (/** @type {readonly string[]} */ edge) => jcs([...edge]);
    const known = new Set(this.edges.map(key));
    const named = new Map([...this.names, ...names].map(({ id, name }) => [id, name]));
    return new LandingNote({
      nodes: [...this.nodes, ...nodes.filter((id, index) => !this.nodes.includes(id) && nodes.indexOf(id) === index)],
      edges: [...this.edges.map((edge) => [...edge]), ...edges.filter((edge) => !known.has(key(edge)) && known.add(key(edge)))],
      revived: [...this.revived, ...revived.filter((id, index) => !this.revived.includes(id) && revived.indexOf(id) === index)],
      names: [...named].map(([id, name]) => ({ id, name })).slice(-NAMES_KEPT),
    });
  }

  // The note less what was told.
  /** @param {{nodes?:string[],edges?:string[][],revived?:string[]}} told */
  clearing({ nodes = [], edges = [], revived = [] }) {
    const key = (/** @type {readonly string[]} */ edge) => jcs([...edge]);
    const toldEdges = new Set(edges.map(key));
    return new LandingNote({
      nodes: this.nodes.filter((id) => !nodes.includes(id)),
      edges: this.edges.filter((edge) => !toldEdges.has(key(edge))).map((edge) => [...edge]),
      revived: this.revived.filter((id) => !revived.includes(id)),
      names: [...this.names],
    });
  }

  // The links whose lines the note says of `tree` as it now stands: each link it notes, and each into a step it notes,
  // that is read through a step the server took the delete of before it took the link (`order.met`).
  /**
   * @param {RoadmapTree} tree
   * @param {LandingOrder} order
   */
  saying(tree, order) {
    const { index } = tree;
    /** @type {Map<string, string[]>} */
    const links = new Map();
    for (const to of this.nodes) for (const from of index.absentParents(to)) links.set(jcs([from, to]), [from, to]);
    for (const [from = '', to = ''] of this.edges) if (index.absentParents(to).includes(from)) links.set(jcs([from, to]), [from, to]);
    return [...links.values()].filter(([from = '', to = '']) => order.met(from, to));
  }

  // The note less each entry whose write has landed and that says nothing of `tree` as it now stands: a step or a link of
  // the device's through which no line is said (`saying`), and a step its change brought back that is absent again. A
  // line is said only of a delete the server took before the write, and once the write has landed the device holds every
  // such delete, so an entry let go of could never say more.
  /**
   * @param {RoadmapTree} tree
   * @param {LandingOrder} order
   */
  settled(tree, order) {
    const said = this.saying(tree, order);
    const saidLinks = new Set(said.map((link) => jcs(link)));
    const saidInto = new Set(said.map(([, to]) => to));
    return new LandingNote({
      nodes: this.nodes.filter((id) => !order.step(id) || saidInto.has(id)),
      edges: this.edges.filter(([from = '', to = '']) => !order.link(from, to) || saidLinks.has(jcs([from, to]))).map((edge) => [...edge]),
      revived: this.revived.filter((id) => !order.step(id) || tree.nodesById.get(id)?.present === true),
      names: [...this.names],
    });
  }

  // The name the note keeps of a step, or null.
  /** @param {string} id */
  nameOf(id) { return this.names.find((entry) => entry.id === id)?.name ?? null; }

  get isEmpty() { return !this.nodes.length && !this.edges.length && !this.revived.length; }

  get json() {
    return { nodes: [...this.nodes], edges: this.edges.map((edge) => [...edge]), revived: [...this.revived],
      names: this.names.map(({ id, name }) => ({ id, name })) };
  }
}

// Roadmap's hooks for engine.md §7.7 write map step 1's keys: a subtree the server joined to the one another device planted
// under the same step first. The device's note of what it added there follows to the joined subtree, where its steps
// went, and where a note of the joined subtree stands already the two become one, so the device still tells of each step
// it added; its row saying it made the subtree goes, as this device did not make the joined one and reads it as read only
// once it has pulled it.
/** @param {string} product @param {string} key @param {string} type @param {unknown} from @param {unknown} to @returns {string | null} */
export function renameDeviceKey(product, key, type, from, to) {
  if (product !== 'roadmap' || type !== 'tree' || typeof from !== 'string' || typeof to !== 'string') return key;
  if (key === RoadmapScopes.made(from)) return null;
  return key === RoadmapScopes.landing(from) ? RoadmapScopes.landing(to) : key;
}

/** @param {string} product @param {string} key @param {unknown} kept @param {unknown} moved @returns {unknown} */
export function mergeDeviceRow(product, key, kept, moved) {
  if (product !== 'roadmap' || !key.startsWith(RoadmapScopes.landing(''))) return kept;
  return LandingNote.of(kept).adding(LandingNote.of(moved).json).json;
}
