// @ts-check
import { compareText } from '../../../platform/domain-kit/entities.js';
import { Stamp } from '../../../../../packages/api-contract/sync/reference/core/stamp.js';
import { RoadmapTree } from './records.js';
import { FollowGraph } from './graph.js';
import { HUES } from './roadmapRules.js';

// A roadmap's legend, read from its kinds and the colours its steps wear: a RoadmapTree's, or any roadmap's held so.
export class LegendRead {
  /** @param {{kinds: import('./records.js').Kind[], nodes: {present: boolean, color: string}[]}} roadmap */
  constructor(roadmap) {
    this.kinds = roadmap.kinds.filter((kind) => kind.present);
    /** @type {Map<string,import('./records.js').Kind[]>} */
    this.byHue = new Map();
    for (const kind of this.kinds) {
      if (!this.byHue.has(kind.hue)) this.byHue.set(kind.hue, []);
      this.byHue.get(kind.hue)?.push(kind);
    }
    for (const kinds of this.byHue.values()) kinds.sort((a, b) => Stamp.compare(a.born, b.born) || compareText(a.id, b.id));
    /** @type {Map<string, number>} */
    const worn = new Map();
    for (const node of roadmap.nodes) if (node.present) worn.set(node.color, (worn.get(node.color) ?? 0) + 1);
    // The legend a roadmap shows, which a paste reads its text over: each hue's owner in the kinds' order, then each hue
    // a present step wears that no kind claims, in the palette's order, with no kind; each with the present steps that
    // wear it.
    /** @type {{hue: string, kind: import('./records.js').Kind | null, steps: number}[]} */
    this.shown = [
      ...this.kinds.filter((kind) => this.byHue.get(kind.hue)?.[0] === kind).map((kind) => ({ hue: kind.hue, kind, steps: worn.get(kind.hue) ?? 0 })),
      ...HUES.filter((hue) => worn.has(hue) && !this.byHue.has(hue)).map((hue) => ({ hue, kind: null, steps: worn.get(hue) ?? 0 })),
    ];
    const named = this.shown.filter(({ kind }) => kind !== null && kind.label !== '');
    // The six kinds a step may wear: the named ones in the legend's order, then each hue none of them has, in the
    // palette's order.
    this.choices = [...named.map(({ hue, kind }) => ({ hue, kind })),
      ...HUES.filter((hue) => !named.some((entry) => entry.hue === hue)).map((hue) => ({ hue, kind: null }))];
    // The hue a kind added takes: the first of the palette no entry of the legend has.
    this.free = HUES.find((hue) => !this.shown.some((entry) => entry.hue === hue)) ?? null;
    // The kinds the Board's filter offers: the entries present steps wear, none where they wear fewer than two hues.
    const wearing = this.shown.filter(({ steps }) => steps > 0);
    this.filters = wearing.length < 2 ? [] : wearing;
    // The kinds that may be removed: those whose hue no present step wears, in the kinds' order.
    this.removable = this.kinds.filter((kind) => !worn.has(kind.hue));
  }

  result() {
    const hues = [...this.byHue].sort((a, b) => compareText(a[0], b[0]));
    /** @param {{hue: string, kind: import('./records.js').Kind | null}} entry */
    const named = ({ hue, kind }) => ({ hue, id: kind?.id ?? null });
    return { ids: this.kinds.map((kind) => kind.id), owners: hues.map(([hue, kinds]) => ({ hue, id: kinds[0]?.id ?? '' })),
      collisions: hues.filter(([, kinds]) => kinds.length > 1).map(([hue, kinds]) => ({ hue, owner: kinds[0]?.id ?? '', others: kinds.slice(1).map((kind) => kind.id).sort(compareText) })),
      shown: this.shown.map((entry) => ({ ...named(entry), steps: entry.steps })), choices: this.choices.map(named), free: this.free,
      filters: this.filters.map(named), removable: this.removable.map((kind) => kind.id),
    };
  }
}

/** @param {string} text */
function asciiLower(text) { return text.replace(/[A-Z]/g, (letter) => letter.toLowerCase()); }

// Roadmap Coach §5.1: a text with the case of every letter folded, in any alphabet, as the iPhone folds it: in upper case and
// then in lower case, each letter by Unicode's full mapping alone. JavaScript writes a sigma that ends a word as `ς`, the one
// letter it maps by where it stands, so that one is put back.
/** @param {string} text */
export function foldedCase(text) { return text.toUpperCase().toLowerCase().replaceAll('ς', 'σ'); }

// The present steps a filter keeps, the best match of its query first, as the server's own search ranks them. `folded` is
// how the query and the words it is looked for in are read: ASCII letters alone in one case, as the server's search reads
// them, unless the caller reads them otherwise.
/** @param {RoadmapTree} tree @param {{query?:string,color?:string,kind?:string}} filter @param {(text: string) => string} folded */
export function selectNodes(tree, filter = {}, folded = asciiLower) {
  const kind = filter.kind === undefined ? null : tree.kinds.find((item) => item.present && item.id === filter.kind);
  if (filter.kind !== undefined && !kind) return [];
  const needle = folded(filter.query ?? '');
  const ranked = [];
  for (const node of tree.nodes) {
    if (!node.present || (filter.color !== undefined && node.color !== filter.color) || (kind && node.color !== kind.hue)) continue;
    const id = folded(node.id);
    const rank = needle === '' ? 5 : id === needle ? 0 : id.startsWith(needle) ? 1 : folded(node.label).includes(needle) ? 2
      : id.includes(needle) ? 3 : folded(node.description).includes(needle) ? 4 : -1;
    if (rank >= 0) ranked.push({ id: node.id, rank });
  }
  return ranked.sort((a, b) => a.rank - b.rank).map((match) => match.id);
}

/** @typedef {{sort?:'roadmap'|'newest'|'oldest',kinds?:string[],search?:string,branch?:string|null,doneExpanded?:boolean,reveal?:string|null}} BoardQuery */

// A Board query's parts over a graph, each as it keeps the step at a slot: the branch it stays in, the hues it keeps and
// the words it finds in a label or a description.
/** @param {FollowGraph} graph @param {BoardQuery} query */
function queryParts(graph, query) {
  const branch = graph.branch(query.branch ?? '');
  const needle = (query.search ?? '').trim().toLowerCase();
  const hues = new Set(query.kinds ?? []);
  const nodeAt = (/** @type {number} */ slot) => /** @type {import('./records.js').Step} */ (graph.nodes[slot]);
  return { branch, needle, hues, keeps: {
    kinds: (/** @type {number} */ slot) => !hues.size || hues.has(nodeAt(slot).color),
    search: (/** @type {number} */ slot) => !needle || nodeAt(slot).label.toLowerCase().includes(needle) || nodeAt(slot).description.toLowerCase().includes(needle),
    branch: (/** @type {number} */ slot) => branch === null || branch.has(nodeAt(slot).id),
  } };
}

// The parts of a query that alone hide the step it reveals, each as it reads cleared; null where it reveals none or the
// step is not present.
/** @param {FollowGraph} graph @param {BoardQuery} query @param {ReturnType<typeof queryParts>} parts */
function revealed(graph, query, parts) {
  const slot = graph.slot.get(query.reveal ?? '');
  if (slot === undefined) return null;
  /** @type {Record<string, string[]|string|null>} */
  const cleared = { kinds: [], search: '', branch: null };
  return Object.fromEntries(Object.entries(parts.keeps).filter(([, keeps]) => !keeps(slot)).map(([part]) => [part, cleared[part] ?? null]));
}

export class BoardRead {
  /** @param {FollowGraph} graph @param {BoardQuery} query */
  constructor(graph, query = {}) {
    this.graph = graph;
    this.sort = query.sort ?? 'roadmap';
    if (!['roadmap', 'newest', 'oldest'].includes(this.sort)) throw new TypeError('Unknown Board sort');
    const parts = queryParts(graph, query);
    const { branch, needle, hues } = parts;
    this.branch = branch === null ? null : query.branch ?? null;
    this.recovery = needle ? hues.size ? 'both' : 'search' : hues.size ? 'kinds' : null;
    this.expanded = query.doneExpanded ?? false;
    this.overall = { done: graph.stateAt.reduce((done, state) => done + (state === 2 ? 1 : 0), 0), total: graph.ids.length };
    const { toGo } = graph.owedIndex();
    /** @type {{id:string,column:string,needs:{first:string|null,extra:number,toGo:number}|null,unlocks:{first:string,extra:number}|null,unlockCount:number}[]} */
    this.cards = [];
    // Each card's slot in the graph, so a sort reads its keys by index.
    /** @type {number[]} */
    this.slots = [];
    this.revealing = revealed(graph, query, parts);
    const { kinds: ofKind, search: found, branch: inBranch } = parts.keeps;
    for (let slot = 0; slot < graph.nodes.length; slot++) {
      const node = /** @type {import('./records.js').Step} */ (graph.nodes[slot]);
      if (!inBranch(slot) || !ofKind(slot) || !found(slot)) continue;
      const state = graph.states.valueAt(slot);
      const unlocked = state === 'complete' ? [] : graph.unlocksAt(slot);
      this.slots.push(slot);
      this.cards.push({ id: node.id, column: state === 'complete' ? 'done' : state === 'locked' ? 'locked' : 'upNext',
        needs: state === 'locked' ? { first: graph.ids[graph.firstUnmet[slot] ?? -1] ?? null, extra: (graph.unmetCount[slot] ?? 0) - 1, toGo: toGo[slot] ?? 0 } : null,
        unlocks: state === 'available' && unlocked.length ? { first: unlocked[0] ?? '', extra: unlocked.length - 1 } : null, unlockCount: unlocked.length,
      });
    }
  }

  // The parts of `query` that alone hide the step it reveals, read without the Board's cards.
  /** @param {FollowGraph} graph @param {BoardQuery} query */
  static revealing(graph, query) { return revealed(graph, query, queryParts(graph, query)); }

  result() {
    const graph = this.graph;
    /** @type {Record<string, number[]>} */
    const byColumn = { locked: [], upNext: [], done: [] };
    for (let index = 0; index < this.cards.length; index++) byColumn[this.cards[index]?.column ?? '']?.push(index);
    const columns = ['locked', 'upNext', 'done'].map((name) => {
      const members = byColumn[name] ?? [];
      const slotOf = (/** @type {number} */ index) => this.slots[index] ?? 0;
      const cardOf = (/** @type {number} */ index) => /** @type {(typeof this.cards)[number]} */ (this.cards[index]);
      members.sort((a, b) => {
        if (name === 'done') return dateOrder(graph.dateAt[slotOf(a)] ?? null, graph.dateAt[slotOf(b)] ?? null, true);
        if (this.sort === 'roadmap') return (cardOf(a).needs?.toGo ?? 0) - (cardOf(b).needs?.toGo ?? 0) || cardOf(b).unlockCount - cardOf(a).unlockCount;
        return dateOrder(graph.nodes[slotOf(a)]?.createdAt ?? null, graph.nodes[slotOf(b)]?.createdAt ?? null, this.sort === 'newest');
      });
      const cards = members.map(cardOf);
      const ids = cards.map((card) => card.id);
      const folded = name === 'done' && !this.expanded && ids.length > 12;
      return { name, count: ids.length, ids, shown: folded ? ids.slice(0, 12) : ids, folded };
    });
    return { overall: this.overall, sort: this.sort, branch: this.branch, recovery: this.recovery, columns, cards: this.cards, revealing: this.revealing };
  }
}

// A roadmap's Activity, or with `step` that step's History (spec §3, R-11): each present step's creation and completion
// that the copy holds a time for, newest first. At one time a completion stands before a creation, then the roadmap's
// authored order reversed, the last authored step first. A completion is the graph's, so a step that opens or owns a
// roadmap is completed, and dated, as the Board's Done has it.
export class ActivityRead {
  /** @param {FollowGraph} graph @param {string|null} step */
  constructor(graph, step = null) {
    /** @type {{kind:'created'|'completed', step:string, at:number, slot:number}[]} */
    const rows = [];
    for (let slot = 0; slot < graph.nodes.length; slot++) {
      const node = /** @type {import('./records.js').Step} */ (graph.nodes[slot]);
      if (step !== null && node.id !== step) continue;
      const completedAt = graph.done[slot] ? graph.dateAt[slot] ?? null : null;
      if (completedAt !== null) rows.push({ kind: 'completed', step: node.id, at: completedAt, slot });
      if (node.createdAt !== null) rows.push({ kind: 'created', step: node.id, at: node.createdAt, slot });
    }
    rows.sort((a, b) => b.at - a.at || Number(a.kind === 'created') - Number(b.kind === 'created') || b.slot - a.slot);
    this.rows = rows.map(({ kind, step: id, at }) => ({ kind, step: id, at }));
  }

  result() { return this.rows; }
}

/** @param {number|null} a @param {number|null} b @param {boolean} newest */
function dateOrder(a, b, newest) {
  if (a === null || b === null) return Number(a === null) - Number(b === null);
  return newest ? b - a : a - b;
}

/** @param {FollowGraph} graph @param {string[][]} edges the device's own links, `[from, to]` */
export function landingFacts(graph, edges) {
  const linked = new Map();
  for (const [from, to] of edges) {
    if (!linked.has(to)) linked.set(to, new Set());
    linked.get(to).add(from);
  }
  return graph.ids.flatMap((node) => {
    if (!linked.has(node)) return [];
    const sources = new Set(graph.tree.index.absentParents(node).filter((from) => linked.get(node).has(from)));
    if (!sources.size) return [];
    const incoming = [...sources].sort(compareText).map((from) => [from, node]);
    const followed = graph.followed(node).flatMap((entry) => {
      const through = entry.incoming.filter(([from]) => sources.has(from ?? ''));
      return through.length ? [{ ...entry, incoming: through }] : [];
    });
    return [{ node, incoming, followed }];
  });
}

// A draft's two sides of one step: the steps it would require and the steps it would open.
/** @typedef {{requires: string[], opens: string[], roadmap?: string|null}} StepLinks */
/** @typedef {{imported: {steps: {key: string, label?: string, color?: string}[], links: [string, string][]}, under: string|null, done?: string[]}} Graft */

// What deleting `ids`, resetting one, attaching a roadmap to one or linking one would do (the corpus README's
// `effects`); each fact past the starting steps walks the graph when asked. `links` are a draft's sides of the one step,
// by default what it follows and what follows it as stored; `attach` is a roadmap attached to it, complete or not.
export class EffectsRead {
  /** @type {FollowGraph} */
  #graph;
  /** @type {number[]} */
  #chosen;
  /** @type {number} */
  #only;
  /** @type {string|null} */
  #drafted;
  /** @type {StepLinks|null} */
  #links;
  /** @type {{complete: boolean}|null} */
  #attach;
  /** @type {Graft|null} */
  #graft;
  /** @type {import('./account.js').RoadmapAccount|null} */
  #account;

  /** @param {FollowGraph} graph @param {string[]} ids @param {{links?: StepLinks|null, attach?: {complete: boolean}|null, graft?: Graft|null, account?: import('./account.js').RoadmapAccount|null}} [asked] */
  constructor(graph, ids, { links = null, attach = null, graft = null, account = null } = {}) {
    const slots = ids.flatMap((id) => {
      const slot = graph.slot.get(id);
      return slot === undefined ? [] : [slot];
    });
    const chosen = new Set(slots);
    const present = slots.length === ids.length;
    this.#graph = graph;
    this.#chosen = [...chosen];
    this.#only = present && chosen.size === 1 ? this.#chosen[0] ?? -1 : -1;
    this.#drafted = new Set(ids).size === 1 ? ids[0] ?? null : null;
    this.#links = links;
    this.#attach = attach;
    this.#graft = graft;
    // The account `graph` was read from, which says what a roadmap a draft opens comes to; with none it is unresolved.
    this.#account = account;
    this.kept = graph.starting.length === 1 ? graph.starting[0] ?? null : null;
    this.under = graph.starting[0] ?? null;
    this.takesEveryStart = graph.starting.length > 0 && graph.starting.every((id) => chosen.has(graph.slot.get(id) ?? -1));
    this.deletable = ids.length > 0 && present && !this.takesEveryStart;
  }

  get follow() {
    const graph = this.#graph;
    // A present step stops the walk: what follows it follows it, not the selection.
    const passed = new Set(this.#chosen);
    const pending = [...this.#chosen];
    /** @type {number[]} */
    const followers = [];
    for (let vertex = pending.pop(); vertex !== undefined; vertex = pending.pop()) {
      for (const next of graph.children[vertex] ?? []) {
        if (passed.has(next)) continue;
        passed.add(next);
        if (next < graph.ids.length) followers.push(next);
        else pending.push(next);
      }
    }
    return followers.sort((a, b) => a - b).map((slot) => graph.ids[slot] ?? '');
  }

  // Whether the one step holds a complete mark, counted or set aside.
  get #marked() { return this.#only >= 0 && this.#graph.tree.marks.get(this.#graph.ids[this.#only] ?? '')?.status === 'complete'; }

  // The followers that stand Up next only while the one step stands complete.
  get #upNextFollowers() { return this.follow.filter((id) => this.#graph.states.get(id) === 'available'); }

  get relocks() {
    const counted = this.#only >= 0 && this.#graph.done[this.#only] === 1 && this.#graph.tree.index.markedDone[this.#only] === 1;
    return counted ? this.#upNextFollowers : [];
  }

  // A complete mark the graph does not count, because the step opens or owns a roadmap that is not complete: the steps
  // it alone would open, which lock while it stands aside.
  get setAside() {
    const only = this.#only;
    if (!this.#marked || this.#graph.tree.index.markedDone[only] === 1 || this.#graph.done[only] === 1) return null;
    return this.#graph.unlocksAt(only);
  }

  // Whether Complete and Reset write the one step's mark: not on a step that owns a subtree or holds a pointer.
  get marks() { return this.#only < 0 ? null : this.#graph.tree.index.takesMark[this.#only] === 1; }

  // What attaching a roadmap does to the steps after a marked step: a roadmap that is not complete sets the mark aside,
  // so the steps that stood Up next by the step's completion lock again.
  get attachRelocks() {
    if (this.#attach === null || !this.#marked) return null;
    return this.#attach.complete || this.#graph.done[this.#only] !== 1 ? [] : this.#upNextFollowers;
  }

  // The present steps a new link of the one step would close a loop with: `requires`, the steps it may not come to
  // follow, are itself and every step reached onward from the steps it opens; `opens`, the steps it may not come to
  // lead to, are itself and every step reached back from the steps it requires. Live links are walked through absent
  // steps, never through the step itself. A step the roadmap does not hold yet is read by a draft's sides alone.
  get loops() {
    const graph = this.#graph;
    const own = graph.rawSlot.get(this.#drafted ?? '');
    if (this.#only < 0 && (this.#links === null || this.#drafted === null)) return null;
    /** @param {string[]|undefined} sides @param {number[][]} onward */
    const reached = (sides, onward) => {
      const passed = new Set(own === undefined ? [] : [own]);
      const pending = sides === undefined ? [...(onward[own ?? -1] ?? [])] : sides.flatMap((side) => {
        const slot = graph.slot.get(side);
        return slot === undefined ? [] : [slot];
      });
      for (let vertex = pending.pop(); vertex !== undefined; vertex = pending.pop()) {
        if (passed.has(vertex)) continue;
        passed.add(vertex);
        pending.push(...(onward[vertex] ?? []));
      }
      return [...passed].filter((vertex) => vertex < graph.ids.length).sort((a, b) => a - b).map((slot) => graph.ids[slot] ?? '');
    };
    return { requires: reached(this.#links?.opens, graph.children), opens: reached(this.#links?.requires, graph.parents) };
  }

  // Where the one step lands once its draft is written: Done where it would stand complete, as the graph counts it where
  // the draft leaves its roadmap as stored (`roadmap` left out), by its own mark where the draft opens none, and, where it
  // opens a roadmap, as the account reads the step once it points there, a roadmap no account resolves leaving it not
  // done; else Locked while a step it would require is not done, else Up next.
  get lands() {
    const links = this.#links;
    const drafted = this.#drafted;
    if (links === null || drafted === null) return null;
    const graph = this.#graph;
    const slot = graph.slot.get(drafted);
    const unmet = links.requires.filter((required) => {
      const at = graph.slot.get(required);
      return at !== undefined && graph.done[at] !== 1;
    });
    const { roadmap } = links;
    const complete = roadmap === undefined ? slot !== undefined && graph.done[slot] === 1
      : roadmap === null ? slot !== undefined && graph.tree.marks.get(drafted)?.status === 'complete'
        : this.#pointedDone(drafted, roadmap);
    if (complete) return { column: 'done', unmet };
    return { column: unmet.length === 0 ? 'upNext' : 'locked', unmet };
  }

  // Whether `step` stands complete once it points at `target`, as the account reads it; not where no account resolves it.
  /** @param {string} step @param {string} target */
  #pointedDone(step, target) {
    const pointed = this.#account?.pointing(step, this.#graph.tree.id, target).graph(this.#graph.tree.id) ?? null;
    const slot = pointed?.slot.get(step);
    return pointed !== null && slot !== undefined && pointed.done[slot] === 1;
  }

  // Each step a graft brings, in its order, in the state it lands in: read over the roadmap as the graft would leave it,
  // each step no other step of the graft leads to following `under`, the roadmap's own steps complete as the graph
  // counts them, and the graft's steps by the marks it brings, as none of them opens a roadmap.
  get pasted() {
    if (this.#graft === null) return null;
    const { imported, under, done = [] } = this.#graft;
    const graph = this.#graph;
    const tree = graph.tree.json;
    const led = new Set(imported.links.map(([, to]) => to));
    const rooted = under === null ? [] : imported.steps.filter((step) => !led.has(step.key)).map((step) => ({ from: under, to: step.key, present: true }));
    const grafted = new RoadmapTree({
      ...tree,
      nodes: [...tree.nodes ?? [], ...imported.steps.map(({ key, label = '', color }) => (color === undefined ? { id: key, label } : { id: key, label, color }))],
      edges: [...tree.edges ?? [], ...rooted, ...imported.links.map(([from, to]) => ({ from, to, present: true }))],
    });
    const complete = new Set([...graph.ids.filter((_, slot) => graph.done[slot] === 1), ...done]);
    const states = new FollowGraph(grafted, complete).states;
    return imported.steps.map((step) => ({ key: step.key, state: states.get(step.key) ?? 'available' }));
  }

  result() {
    return { kept: this.kept, under: this.under, takesEveryStart: this.takesEveryStart, deletable: this.deletable, follow: this.follow,
      marks: this.marks, relocks: this.relocks, setAside: this.setAside, attachRelocks: this.attachRelocks, loops: this.loops, lands: this.lands, pasted: this.pasted };
  }
}
