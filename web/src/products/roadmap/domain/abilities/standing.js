// @ts-check
// Roadmap Coach D-2, §3, §5: the standing roadmap, the roadmaps the room reads as it shows them, in the plain data every
// ability takes (`Standing`). `readStanding` makes it from the device's copies through the domain's reads, and
// `StandingRoadmaps` is what every ability reads of it: whether a call may read the roadmap it names, and each step,
// completion and diagnostic of that roadmap as the room shows it. It also says what a turn opens with, its setting (D-8).

import { compareText } from '../../../../platform/domain-kit/entities.js';
import { Reader, Views } from '../../../../platform/domain-kit/reading.js';
import { precondition } from '../../../../platform/domain-kit/values.js';
import limits from '../../../../../../packages/api-contract/roadmap/limits.json' with { type: 'json' };
import { RoadmapAccount } from '../account.js';
import { diagnose, pointerDiagnostics } from '../diagnostics.js';
import { FollowGraph } from '../graph.js';
import { RoadmapTree } from '../records.js';
import { LegendRead } from '../reads.js';
import { Roadmap, readRoadmap } from '../roadmaps.js';
import { RoadmapScopes } from '../roadmapRules.js';
import { RoadmapKind } from '../kinds.js';
import { RoadmapLink, RoadmapStep } from '../steps.js';
import { StepMark, StepPointer } from '../progress.js';
import { Subtask } from '../workspace.js';
import { AbilityCodes, refusal } from './answers.js';

/** @typedef {import('../../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../../platform/domain-kit/entities.js').ViewRecord} ViewRecord */
/** @typedef {import('../records.js').TreeInput} TreeInput */
/** @typedef {import('../records.js').MarkInput} MarkInput */
/** @typedef {import('../records.js').Mark} Mark */
/** @typedef {import('../account.js').Opening} Opening */
/** @typedef {import('./answers.js').AbilityResponse} AbilityResponse */
/** @typedef {import('./answers.js').AbilityRefusal} AbilityRefusal */
/** @typedef {import('./pages.js').JsonObject} JsonObject */
/** @typedef {Record<string, { entries: JsonObject[], omitted: number }>} DiagnosticLists get_diagnostics' lists by name, each its first 50 and how many it leaves off */
/** @typedef {Parameters<typeof readRoadmap>[1] & { id: string }} RoadmapCopy what the device holds of one roadmap, as `readRoadmap` reads it */
/**
 * What the room shows of a roadmap the person only reads, as it read it from the backend: the owner's completed steps,
 * the server's date of each, and by step what the server said the subtree it owns has come to, where it said (`read`).
 * @typedef {{ completed: Iterable<string>, completedAt: Record<string, number>,
 *   subtrees?: ReadonlyMap<string, { treeId: string, read: boolean, complete: boolean }> }} ShownMarks
 */
/** @typedef {{ scope: string, t: string, id: import('../../../../platform/domain-kit/entities.js').RecordID, life: string | null, f: Record<string, string> }} RecordStamps */
/** @typedef {{ tree: string, step: string, label: string, done: boolean }} ChecklistItem a subtask of the person's own workspace */
/**
 * The standing roadmap as plain data: every roadmap the device holds that the room reads, as the domain's pure reads take
 * it; the steps under a delete the person can still undo; the subtasks of the person's own roadmaps, each step's in its
 * checklist's order; whether the device holds the person's whole list (a vector's trees are that list, so it holds it
 * where `listRead` is left out); and the stamps of the registers they were read from. Nothing changes it once made: its
 * reading is made once (`StandingRoadmaps.of`).
 * @typedef {{ trees: TreeInput[], held?: { tree: string, step: string }[], subtasks?: ChecklistItem[], listRead?: boolean,
 *   stamps?: RecordStamps[] }} Standing
 */

// D-2 from the device's copy, as the room reads it: each roadmap through `readRoadmap`, a step the person deleted and can
// still bring back absent from it (`drawn` holds the delete, `stored` the step), and a roadmap the person only reads
// carrying what the room shows of the owner's marks (`ownerMarks`, which the room read from the backend), since the device
// holds none of them: each completed step's mark, and on a step whose subtree the server told of, a mark saying whether
// that subtree is complete. Each register the roadmaps were read from keeps its stamp: the life and fields of the
// person's list record, of every record of a roadmap's tree scope, and of the marks and pointers of the owner's overlay
// the device holds.
/**
 * @param {RoadmapCopy[]} copies
 * @param {{ listRead?: boolean, ownerMarks?: ReadonlyMap<string, ShownMarks> }} [room]
 * @returns {Required<Standing>}
 */
export function readStanding(copies, { listRead = true, ownerMarks = new Map() } = {}) {
  const trees = copies.map(({ id, ...copy }) => {
    const tree = readRoadmap(id, copy).json;
    const shown = ownerMarks.get(id);
    if (tree.own || shown === undefined) return tree;
    /** @type {Map<string, MarkInput>} */
    const marks = new Map([...shown.completed].map((node) => [node, { node, status: 'complete', outOfOrder: false,
      recordedAt: shown.completedAt[node] ?? null, deviceAt: null, stamp: null }]));
    for (const step of tree.nodes ?? []) {
      const told = shown.subtrees?.get(step.id);
      if (told?.read && told.treeId === step.branch) marks.set(step.id, { node: step.id, status: told.complete ? 'complete' : 'none',
        outOfOrder: false, recordedAt: null, deviceAt: null, stamp: null });
    }
    return { ...tree, marks: [...marks.values()].sort((a, b) => compareText(a.node, b.node)) };
  });
  const held = copies.flatMap(({ id, tree }) => {
    const shown = new Set(tree.views.visible('drawn', RoadmapStep.type).map((record) => String(record.id)));
    return tree.views.visible('stored', RoadmapStep.type).filter((record) => !shown.has(String(record.id)))
      .map((record) => ({ tree: id, step: String(record.id) }));
  });
  /** @param {string} scope @param {ViewRecord} record @returns {RecordStamps} */
  const stamped = (scope, record) => ({ scope, t: record.t, id: record.id, life: record.life?.[1] ?? null,
    f: Object.fromEntries(Object.entries(record.f ?? {}).map(([name, [, stamp]]) => [name, stamp])) });
  const stamps = copies.flatMap(({ listed = null, tree, overlay = null }) => [
    ...(listed ? [stamped(RoadmapScopes.account, listed)] : []),
    ...[...tree.views.drawn.values()].map((record) => stamped(tree.scope, record)),
    ...(overlay ? [...overlay.views.drawn.values()].filter((record) => record.t === StepMark.type || record.t === StepPointer.type)
      .map((record) => stamped(overlay.scope, record)) : []),
  ]);
  const subtasks = copies.flatMap(({ id, overlay = null }) => (overlay === null ? [] : overlay.repository(Subtask).all('drawn')
    .map((subtask) => ({ tree: id, step: subtask.step, label: subtask.label, done: subtask.done }))));
  return { trees, held, subtasks, listRead, stamps };
}

// D-2 of one roadmap of the person's own and of the roadmaps its reading reaches, from the device's copy through an act's
// reader, as `readStanding` reads them: the roadmaps above it and those its steps own or open, and theirs in turn, each
// where the person's list holds it. An act that reads one roadmap so reads none of the others the device holds. It carries no
// owner marks: those are what the room read from the backend of a roadmap the person only reads, which no reading of the
// person's own roadmap reaches.
/**
 * @param {import('../../../../platform/domain-kit/acts.js').ActReader} read
 * @param {string} treeId
 * @returns {Required<Standing>}
 */
export function readReached(read, treeId) {
  const { listed, listRead, made } = read.inScope(RoadmapScopes.account, (account) => ({
    listed: new Map([...account.views.drawn.values()].filter((record) => record.t === Roadmap.type).map((record) => [String(record.id), record])),
    listRead: account.firstPullComplete(),
    made: new Set(Object.keys(account.devices('made:')).map((key) => key.slice('made:'.length))),
  }));
  /** @param {string} scope @param {readonly ViewRecord[]} drawn @param {readonly ViewRecord[]} stored */
  const reader = (scope, drawn, stored) => new Reader(Views.ofRecords(read.registry, { drawn: [...drawn], stored: [...stored] }), scope, read.moment);
  /** @type {Map<string, RoadmapCopy>} */
  const copies = new Map();
  for (const pending = [treeId]; pending.length;) {
    const id = /** @type {string} */ (pending.pop());
    const record = listed.get(id);
    if (copies.has(id) || record === undefined) continue;
    const tree = read.inScope(RoadmapScopes.tree(id), (scope) => ({ drawn: [...scope.views.drawn.values()], stored: [...scope.views.stored.values()],
      read: scope.firstPullComplete() }));
    const overlay = read.inScope(RoadmapScopes.overlay(id), (scope) => ({ drawn: [...scope.views.drawn.values()], read: scope.firstPullComplete() }));
    const copy = { id, listed: record, tree: reader(RoadmapScopes.tree(id), tree.drawn, tree.stored),
      overlay: reader(RoadmapScopes.overlay(id), overlay.drawn, overlay.drawn), read: listRead && tree.read && overlay.read, made: made.has(id) };
    copies.set(id, copy);
    const roadmap = readRoadmap(id, copy);
    pending.push(...[roadmap.parent?.tree, roadmap.meta?.root, ...roadmap.nodes.map((node) => node.branch), ...[...roadmap.pointers.values()].map((pointer) => pointer.opens)]
      .filter((named) => typeof named === 'string'));
  }
  return readStanding([...copies.values()], { listRead });
}

// Each standing roadmap's reading, made the first time an ability reads it: a turn reads one standing many times, and
// every reading reads the device's every roadmap.
/** @type {WeakMap<Standing, StandingRoadmaps>} */
const readings = new WeakMap();

// What every ability reads of the standing roadmap: the account the domain reads over its trees, each roadmap's
// completed steps as the room shows them, the steps under a delete the person can still undo, and the roadmaps whose
// completion waits on one the device has not brought.
export class StandingRoadmaps {
  /** @type {Map<string, { completed: string[], dates: { node: string, at: number | null }[] }>} */
  #progress = new Map();
  /** @type {Map<string, StandingRoadmap>} */
  #roadmaps = new Map();
  /** @type {Set<string> | null} */
  #uncertain = null;

  /** @param {Standing} standing */
  static of(standing) {
    const known = readings.get(standing);
    if (known) return known;
    const reading = new StandingRoadmaps(standing);
    readings.set(standing, reading);
    return reading;
  }

  // `account` is the account the domain reads over the roadmaps, built of `trees` unless given.
  /** @param {Standing} standing @param {RoadmapAccount} [account] */
  constructor({ trees, held = [], subtasks = [], listRead = true }, account = new RoadmapAccount(trees.map((tree) => new RoadmapTree(tree)))) {
    this.account = account;
    this.held = held;
    this.subtasks = subtasks;
    this.listRead = listRead;
  }

  // These standing roadmaps with `tree` in place of the roadmap of its id, read among the roadmaps that roadmap's reading
  // reaches: those above it and those its steps open, and theirs in turn. A proposal's fold reads its scratch copy so, at
  // the cost of the roadmaps it reads rather than of every roadmap the device holds.
  /** @param {RoadmapTree} tree */
  replacing(tree) {
    /** @type {Map<string, RoadmapTree>} */
    const reached = new Map([[tree.id, tree]]);
    for (const pending = [tree]; pending.length;) {
      const next = /** @type {RoadmapTree} */ (pending.pop());
      const named = [next.parent?.tree, next.meta?.root, ...next.nodes.map((node) => node.branch), ...[...next.pointers.values()].map((pointer) => pointer.opens)];
      for (const id of named) {
        const held = id == null || reached.has(id) ? undefined : this.account.trees.get(id);
        if (held === undefined) continue;
        reached.set(held.id, held);
        pending.push(held);
      }
    }
    return new StandingRoadmaps({ trees: [], held: this.held, subtasks: this.subtasks, listRead: this.listRead }, new RoadmapAccount([...reached.values()]));
  }

  // §10, §6 rule 1: the roadmap a call names, where it is the conversation's (`about`) or one of the person's own and
  // the device holds it whole; else the refusal of the call. A roadmap that is neither is unknown once the device holds
  // the person's whole list, and one the device has not finished bringing, or that stands under one it has not, is
  // unavailable until it has. A roadmap that does not stand, deleted or never finished, is unknown.
  /** @param {string} treeId @param {string | null} about @returns {{ roadmap: StandingRoadmap } | { refused: AbilityRefusal }} */
  open(treeId, about) {
    const tree = this.account.trees.get(treeId);
    if (tree?.own !== true && treeId !== about) return refusal(this.listRead ? AbilityCodes.unknownRoadmap : AbilityCodes.roadmapUnavailable, treeId);
    if (tree === undefined || tree.read !== 'loaded') return refusal(AbilityCodes.roadmapUnavailable, treeId);
    const { standing } = this.account.locate(treeId);
    if (standing !== 'standing') return refusal(standing === 'unknown' ? AbilityCodes.roadmapUnavailable : AbilityCodes.unknownRoadmap, treeId);
    const known = this.#roadmaps.get(treeId);
    if (known) return { roadmap: known };
    const roadmap = new StandingRoadmap(this, tree);
    this.#roadmaps.set(treeId, roadmap);
    return { roadmap };
  }

  // D-8, §5 The setting of a conversation about `about`, which only the app can say as its turn opens: the roadmap by id and
  // title, null where the device holds none, and whether it is the person's own; and the step it started from, by id and
  // title, while the roadmap shows it. Null about all of the person's roadmaps, which have nothing to name.
  /** @param {string | null} about @param {string | null} step @returns {JsonObject | null} */
  setting(about, step) {
    precondition(about !== null || step === null, 'a conversation started from a step is about that step\'s roadmap');
    if (about === null) return null;
    const tree = this.account.trees.get(about);
    const started = tree?.nodes.find((node) => node.present && node.id === step);
    return { roadmap: { id: about, title: tree?.meta?.title ?? null, yours: tree?.own === true },
      ...(started ? { step: { id: started.id, label: started.label } } : {}) };
  }

  // §5 A roadmap's completed steps and their dates as the room shows them: the domain's `progress` read, where a step
  // that opens a roadmap is complete when that roadmap is; and on a roadmap the person only reads, a step that opens one
  // the device holds no whole copy of, complete where the mark the room shows of it says so, the server's word.
  /** @param {string} id */
  progress(id) {
    const known = this.#progress.get(id);
    if (known) return known;
    const tree = /** @type {RoadmapTree} */ (this.account.trees.get(id));
    const read = this.account.progress(id) ?? { completed: [], dates: [] };
    const told = (this.account.openings.get(id) ?? []).flatMap((opening) => {
      const mark = this.told(tree, opening);
      return mark?.status === 'complete' ? [{ node: opening.node, at: mark.at }] : [];
    });
    const progress = { completed: [...read.completed, ...told.map(({ node }) => node)], dates: [...read.dates, ...told] };
    this.#progress.set(id, progress);
    return progress;
  }

  // The mark the room shows of a step whose opening the device holds no whole copy of, on a roadmap the person only
  // reads: the server's word of the subtree it owns (`readStanding`). Null where the room shows none, or the device
  // reads the opening itself.
  /** @param {RoadmapTree} tree @param {Opening} opening @returns {Mark | null} */
  told(tree, opening) {
    return !tree.own && (opening.status === 'unread' || opening.status === 'unknown') ? tree.marks.get(opening.node) ?? null : null;
  }

  // §5.1, §10 The person's roadmaps as list_trees lists them, in the order of the domain's `list` read, newest first; while
  // the device does not hold their whole list, the refusal, so no roadmap of theirs goes unlisted.
  /** @returns {{ rows: { id: string, title: string | null }[] } | AbilityResponse} */
  list() {
    return this.listRead ? { rows: this.account.list() } : refusal(AbilityCodes.roadmapUnavailable);
  }

  // §5.1 list_trees' row of a roadmap the person owns: its title, its steps by state, the first titles of its frontier
  // and its newest completion's date. A roadmap the device has not finished bringing has its counts, frontier and date null, and
  // the title the device holds of it, null where it holds none.
  /** @param {{ id: string, title: string | null }} listed @returns {JsonObject} */
  row({ id, title }) {
    const opened = this.open(id, null);
    if (!('roadmap' in opened)) return { id, title: title ?? this.account.trees.get(id)?.meta?.title ?? null, counts: null, frontier: null, lastCompletedAt: null };
    const { roadmap } = opened;
    return { id, title, counts: roadmap.counts(), frontier: roadmap.frontier().slice(0, FRONTIER_TITLES).map((step) => roadmap.label(step)), lastCompletedAt: roadmap.lastCompletedAt };
  }

  // §5 Whether what an opening comes to waits on a roadmap the device has not brought: one it has not finished bringing
  // or holds nothing of, or one whose own completion waits on such a roadmap in turn; the room's word taken where it shows
  // one.
  /** @param {RoadmapTree} tree @param {Opening} opening */
  waitsOnUnbrought(tree, opening) {
    if (opening.status === 'dangling' || this.told(tree, opening) !== null) return false;
    return opening.status === 'unread' || opening.status === 'unknown' || this.uncertain.has(opening.tree);
  }

  // §5 The roadmaps whose completion waits on a roadmap the device has not brought: each that is not complete, and whose
  // every unfinished step opens one the device has not brought, or one of these in turn. Grown from those that wait on an
  // unbrought roadmap directly, so a loop of roadmaps that waits on none is plainly incomplete.
  get uncertain() {
    if (this.#uncertain) return this.#uncertain;
    /** @type {Map<string, Opening[]>} */
    const waiting = new Map();
    for (const [id, openings] of this.account.openings) {
      const tree = /** @type {RoadmapTree} */ (this.account.trees.get(id));
      const done = new Set(this.progress(id).completed);
      const opens = new Map(openings.map((opening) => [opening.node, opening]));
      const unfinished = tree.nodes.filter((node) => node.present && !done.has(node.id)).map((node) => opens.get(node.id));
      if (!unfinished.length || unfinished.some((opening) => opening === undefined || opening.status === 'dangling' || this.told(tree, opening))) continue;
      waiting.set(id, /** @type {Opening[]} */ (unfinished));
    }
    const uncertain = new Set();
    for (let grew = true; grew;) {
      grew = false;
      for (const [id, openings] of waiting) {
        if (uncertain.has(id) || !openings.every((opening) => opening.status === 'unread' || opening.status === 'unknown' || uncertain.has(opening.tree))) continue;
        uncertain.add(id);
        grew = true;
      }
    }
    this.#uncertain = uncertain;
    return uncertain;
  }
}

// §6 rule 4: the caps of a roadmap's steps, links and kinds, and of its owner's checklists' subtasks, as roadmap's limits state them.
export const RoadmapCaps = Object.freeze({
  steps: limits.limits.steps.max,
  links: limits.limits.links.max,
  kinds: limits.limits.kinds.max,
  subtasks: limits.limits.subtasks.max,
});

// §5.1 The fields a step comes with where a call names none, its line.
export const STEP_LINE = Object.freeze(['id', 'label', 'kind', 'state', 'prerequisites', 'unlockCount', 'summary']);
// §5.1 The titles of its frontier a row of list_trees gives: the rest `counts` counts, and find_nodes answers.
const FRONTIER_TITLES = 10;
// §5.1 A summary is the description's first 160 Unicode scalars, `…` added where it is longer.
const SUMMARY_SCALARS = 160;

// §5 What one read of a roadmap saw, as the tool host notes it for a proposal's base (§7): of each step the read answered,
// its record's life and every field, its mark and the life of each link into it, and of a roadmap whose header it
// answered, its kinds'. A read answers a step in a line of `steps` or as a completion; a read of no one roadmap, or one
// refused, saw nothing. The stamps are the copy's, in the order it holds them.
/** @param {Standing} standing @param {string | null} treeId @param {Record<string, any>} answer @returns {RecordStamps[]} */
export function seenStamps(standing, treeId, answer) {
  if (treeId === null) return [];
  const lines = ['steps', 'completed'].flatMap((key) => (Array.isArray(answer[key]) ? answer[key] : []));
  const steps = new Set(lines.flatMap((line) => (typeof line?.id === 'string' ? [line.id] : [])));
  const header = answer.tree !== undefined;
  const tree = RoadmapScopes.tree(treeId);
  const overlay = RoadmapScopes.overlay(treeId);
  return (standing.stamps ?? []).filter((record) => {
    if (record.scope === overlay) return record.t === StepMark.type && steps.has(/** @type {string} */ (record.id));
    if (record.scope !== tree) return false;
    if (record.t === RoadmapStep.type) return steps.has(/** @type {string} */ (record.id));
    if (record.t === RoadmapLink.type) return Array.isArray(record.id) && steps.has(/** @type {string} */ (record.id.at(-1)));
    return record.t === RoadmapKind.type && header;
  });
}

// One roadmap as the room shows it, read whole: its present steps in the room's order, what each follows through removed
// steps and what finishing it alone opens, the kind that owns each hue, what each step opens, each step's state, and the
// steps under a delete the person can still undo, which it does not show, and each step's checklist.
export class StandingRoadmap {
  /** @type {number[][] | null} */
  #follows = null;
  /** @type {string[] | null} */
  #order = null;

  /** @param {StandingRoadmaps} roadmaps @param {RoadmapTree} tree */
  constructor(roadmaps, tree) {
    this.roadmaps = roadmaps;
    this.tree = tree;
    this.id = tree.id;
    const progress = roadmaps.progress(tree.id);
    this.graph = new FollowGraph(tree, new Set(progress.completed), new Map(progress.dates.map(({ node, at }) => [node, at])));
    // The kinds the legend shows, and the one that owns each hue.
    this.kinds = new LegendRead(tree).shown.flatMap(({ kind }) => (kind ? [kind] : []));
    this.owners = new Map(this.kinds.map((kind) => [kind.hue, kind.id]));
    /** @type {Map<string, Opening>} */
    this.openings = new Map((roadmaps.account.openings.get(tree.id) ?? []).map((opening) => [opening.node, opening]));
    this.stateAt = this.states();
    this.held = new Set(roadmaps.held.filter((each) => each.tree === tree.id).map((each) => each.step));
    // Every subtask of the roadmap the person holds, a removed step's included, and each step's in order.
    const subtasks = roadmaps.subtasks.filter((each) => each.tree === tree.id);
    this.subtaskCount = subtasks.length;
    /** @type {Map<string, { label: string, done: boolean }[]>} */
    this.checklists = new Map();
    for (const { step, label, done } of subtasks) {
      const checklist = this.checklists.get(step) ?? [];
      checklist.push({ label, done });
      this.checklists.set(step, checklist);
    }
  }

  // §5: each present step's state by slot, the one the room shows, but `unknown` for an unfinished step whose opened
  // roadmap waits on one the device has not brought, and for every unfinished step that waits on such a step.
  /** @returns {('locked' | 'available' | 'complete' | 'unknown')[]} */
  states() {
    const { graph } = this;
    /** @type {('locked' | 'available' | 'complete' | 'unknown')[]} */
    const states = graph.ids.map((_, slot) => graph.states.valueAt(slot));
    const pending = [...this.openings.values()].flatMap((opening) => {
      const slot = graph.slot.get(opening.node);
      return slot !== undefined && !graph.done[slot] && this.roadmaps.waitsOnUnbrought(this.tree, opening) ? [slot] : [];
    });
    if (!pending.length) return states;
    const waiting = this.waiting();
    const reached = new Uint8Array(states.length);
    for (const slot of pending) reached[slot] = 1;
    while (pending.length) {
      const slot = /** @type {number} */ (pending.pop());
      states[slot] = 'unknown';
      for (const next of waiting[slot] ?? []) {
        if (reached[next] || graph.done[next]) continue;
        reached[next] = 1;
        pending.push(next);
      }
    }
    return states;
  }

  // What each present step follows, by slot, through removed steps, in the room's order (the graph's `followed`).
  follows() {
    this.#follows ??= this.graph.ids.map((id) => this.graph.followed(id).map((entry) => this.graph.slot.get(entry.id) ?? 0));
    return this.#follows;
  }

  // The steps that follow each present step, by slot.
  waiting() {
    /** @type {number[][]} */
    const waiting = this.graph.ids.map(() => []);
    for (const [slot, prerequisites] of this.follows().entries()) for (const prerequisite of prerequisites) waiting[prerequisite]?.push(slot);
    return waiting;
  }

  // §6 rule 4: whether more steps, links or subtasks would pass the caps of the roadmap, which counts what it holds alive
  // as the engine does: each step the room shows and each under a delete the person can still undo, until its hold ends,
  // each link, and each subtask of its checklists, a removed step's included.
  /** @param {{ steps?: number, links?: number, subtasks?: number }} adding */
  passesCaps({ steps = 0, links = 0, subtasks = 0 }) {
    return this.graph.ids.length + this.held.size + steps > RoadmapCaps.steps || this.graph.edges.length + links > RoadmapCaps.links
      || this.subtaskCount + subtasks > RoadmapCaps.subtasks;
  }

  // The step the room shows under `id`, undefined where it shows none: a step removed, or under a delete the person can
  // still undo, among them.
  /** @param {string} id */
  shown(id) {
    const slot = this.graph.slot.get(id);
    return slot === undefined ? undefined : this.graph.nodes[slot];
  }

  /** @param {string} id */
  state(id) {
    const slot = this.graph.slot.get(id);
    return slot === undefined ? null : this.stateAt[slot] ?? null;
  }

  // §5.1 A present step's title.
  /** @param {string} id */
  label(id) {
    return this.tree.nodesById.get(id)?.label ?? '';
  }

  // §5.1 The id of the kind that owns the hue of the step at `slot`; null where none does.
  /** @param {number} slot */
  kindAt(slot) {
    return this.owners.get(this.graph.nodes[slot]?.color ?? '') ?? null;
  }

  // §5.1 get_tree's order, as present step ids: each step after every step it follows, and of the steps that can come
  // next, the first in the room's order (its slot); a step on a loop, or after one, last, in id byte order.
  order() {
    if (this.#order) return this.#order;
    const { ids } = this.graph;
    const waits = Int32Array.from(this.follows(), (prerequisites) => prerequisites.length);
    const waiting = this.waiting();
    const ready = new SlotHeap(ids.flatMap((_, slot) => (waits[slot] === 0 ? [slot] : [])));
    const placed = new Uint8Array(ids.length);
    /** @type {string[]} */
    const order = [];
    for (let slot = ready.pop(); slot !== null; slot = ready.pop()) {
      placed[slot] = 1;
      order.push(ids[slot] ?? '');
      for (const next of waiting[slot] ?? []) {
        const left = (waits[next] ?? 0) - 1;
        waits[next] = left;
        if (left === 0) ready.push(next);
      }
    }
    this.#order = [...order, ...ids.filter((_, slot) => !placed[slot]).sort(compareText)];
    return this.#order;
  }

  // §5.1 The frontier: the available steps, in get_tree's order.
  frontier() {
    return this.order().filter((id) => this.state(id) === 'available');
  }

  get title() {
    return this.roadmaps.account.locate(this.id).title ?? '';
  }

  // §5.1 get_tree's header: the roadmap's title, its steps counted by state, and its kinds as the legend shows them, each
  // with its own steps counted so.
  get header() {
    return { title: this.title, counts: this.counts(),
      kinds: this.kinds.map(({ id, label, hue, description }) => ({ id, label, hue, description, counts: this.counts((slot) => this.kindAt(slot) === id) })) };
  }

  // §5.1 The guides Coach reads before it works the roadmap, as the server's get_tree gives them to an outside assistant: on a
  // roadmap of the person's own, those of their roadmaps above it and its own, farthest first, the domain's `guides` read; on
  // one they only read, its own alone. `yours` says the words are the person's own: written, not inherited, on a roadmap
  // that is theirs.
  /** @returns {{ treeId: string, title: string, text: string, yours: boolean }[]} */
  get guides() {
    const { account } = this.roadmaps;
    const text = this.tree.meta?.guide ?? '';
    if (!this.tree.own) return text === '' ? [] : [{ treeId: this.id, title: this.title, text, yours: false }];
    return account.guides(this.id).map((guide) => ({ treeId: guide.tree, title: guide.title, text: guide.text,
      yours: guide.own && account.trees.get(guide.tree)?.own === true }));
  }

  // §5.1 One present step with the fields asked for, `id` always and first.
  /** @param {string} id @param {readonly string[]} fields @returns {{ [field: string]: Json }} */
  step(id, fields) {
    const slot = this.graph.slot.get(id);
    precondition(slot !== undefined, `a step is read only where the roadmap shows it: ${id}`);
    const node = /** @type {import('../records.js').Step} */ (this.graph.nodes[slot]);
    /** @type {Record<string, () => Json>} */
    const field = {
      label: () => node.label,
      kind: () => this.kindAt(slot),
      state: () => this.stateAt[slot] ?? null,
      prerequisites: () => this.graph.followed(id).map((entry) => entry.id),
      unlockCount: () => this.graph.unlocksAt(slot).length,
      summary: () => {
        const scalars = [...node.description];
        return scalars.length > SUMMARY_SCALARS ? `${scalars.slice(0, SUMMARY_SCALARS).join('')}…` : node.description;
      },
      description: () => node.description,
      links: () => node.links.map(({ url, label }) => ({ url, label })),
      subtasks: () => (this.checklists.get(id) ?? []).map(({ label, done }) => ({ label, done })),
      opens: () => this.openings.get(id)?.tree ?? null,
    };
    return Object.fromEntries([['id', id], ...fields.filter((name) => name !== 'id' && field[name]).map((name) => [name, field[name]?.() ?? null])]);
  }

  // §5.1 list_trees' counts: the present steps `keep` takes, every one where it takes all, and how many stand in each state.
  counts(keep = (/** @type {number} */ slot) => true) {
    const counts = { total: 0, done: 0, available: 0, locked: 0, unknown: 0 };
    for (const [slot, state] of this.stateAt.entries()) {
      if (!keep(slot)) continue;
      counts.total++;
      counts[state === 'complete' ? 'done' : state]++;
    }
    return counts;
  }

  // §5.1 get_progress' completions: each step the person has completed as the room shows it, with the date the domain's
  // `progress` read gives it, null where it gives none; the newest first, then those of no date, in id byte order at one date.
  get completions() {
    const dates = new Map(this.roadmaps.progress(this.id).dates.map(({ node, at }) => [node, at]));
    return [...dates].map(([id, at]) => ({ id, at }))
      .sort((a, b) => (b.at ?? 0) - (a.at ?? 0) || compareText(a.id, b.id));
  }

  // §5.1 get_diagnostics' report: what is wrong with the roadmap's graph, from the domain's `diagnostics` read, and on a
  // roadmap of the person's own what the roadmaps its steps open come to, from its `pointers` read. Each answer builds its
  // own, so no caller holds what another answer reads.
  diagnostics() {
    const found = diagnose(this.graph);
    /** @type {DiagnosticLists} */
    const lists = {
      cycles: { entries: found.cycles.entries.map(({ count, named }) => ({ count, nodes: named })), omitted: found.cycles.omitted },
      dangling: { entries: found.missingEdges.entries.map(([from = '', to = '']) => ({ from, to })), omitted: found.missingEdges.omitted },
      selfEdges: { entries: found.selfEdges.entries.map(([from = '', to = '']) => ({ from, to })), omitted: found.selfEdges.omitted },
      smells: { omitted: 0, entries: [
        ...(found.legendEmpty ? [{ kind: 'empty-legend' }] : []),
        ...found.unclaimedHues.map(({ hue, nodes }) => ({ kind: 'unclaimed-hue', hue, count: nodes.count, nodes: nodes.named })),
        ...found.smells.map(({ kind, nodes }) => ({ kind, count: nodes.count, nodes: nodes.named })),
      ] },
    };
    if (this.tree.own) {
      const pointers = pointerDiagnostics(this.roadmaps.account, this.id);
      lists.treeLoops = { omitted: pointers.treeLoopsOmitted, entries: pointers.treeLoops.map(({ node, path, pathOmitted }) => ({ node,
        path: path.map(({ tree, title }) => ({ treeId: tree, title })), ...(pathOmitted > 0 ? { pathOmitted } : {}) })) };
      lists.danglingPointers = { omitted: pointers.danglingPointersOmitted, entries: pointers.danglingPointers.map(({ node, tree }) => ({ node, treeId: tree })) };
    }
    return lists;
  }

  // The newest date the roadmap's completions carry, or null where none carries one.
  get lastCompletedAt() {
    return this.roadmaps.progress(this.id).dates.reduce((latest, { at }) => (at !== null && (latest === null || at > latest) ? at : latest),
      /** @type {number | null} */ (null));
  }
}

// The present steps that can come next in get_tree's order, the first in the room's order (the lowest slot) first.
class SlotHeap {
  /** @param {number[]} slots in ascending order, so already a heap */
  constructor(slots) { this.slots = slots; }

  /** @param {number} slot */
  push(slot) {
    const { slots } = this;
    let at = slots.push(slot) - 1;
    while (at > 0) {
      const parent = (at - 1) >> 1;
      if ((slots[parent] ?? 0) <= slot) break;
      slots[at] = slots[parent] ?? 0;
      at = parent;
    }
    slots[at] = slot;
  }

  pop() {
    const { slots } = this;
    const first = slots[0];
    const last = slots.pop();
    if (first === undefined || last === undefined) return null;
    if (!slots.length) return first;
    let at = 0;
    for (;;) {
      const child = 2 * at + 1;
      if (child >= slots.length) break;
      const smaller = child + 1 < slots.length && (slots[child + 1] ?? 0) < (slots[child] ?? 0) ? child + 1 : child;
      if ((slots[smaller] ?? 0) >= last) break;
      slots[at] = slots[smaller] ?? 0;
      at = smaller;
    }
    slots[at] = last;
    return first;
  }
}
