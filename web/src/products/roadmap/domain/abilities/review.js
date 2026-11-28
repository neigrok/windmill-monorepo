// @ts-check
// Roadmap Coach §7, the review: what a proposal's record would do to its roadmap as the copy stands now, as plain facts the
// review draws and words (packages/api-contract/roadmap/domain/proposal-review.json). The union of the roadmap as it stands
// and as the set leaves it, so a step or a link the set removes keeps its place in the picture: each step with its mark and
// the fields the set changes, and each link it follows with its own; the kinds the set adds or changes; one row for each
// step or kind the set touches, which is what a person counts as a change; each removal's cost; and the roadmap's counts
// after.

import { jcs } from '../../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { touchedBy } from '../conversation.js';
import { ProposalFold, givenBy, stepsNamed } from './proposals.js';
import { RoadmapTree } from '../records.js';
import { StandingRoadmaps } from './standing.js';

/** @typedef {import('./standing.js').Standing} Standing */
/** @typedef {import('./standing.js').StandingRoadmap} StandingRoadmap */
/** @typedef {import('./answers.js').AbilityResponse} AbilityResponse */
/** @typedef {{ id: string, label: string, added: boolean }} Named */

export class ProposalReview {
  // A record's changes reviewed over the standing roadmap as it is now, or the refusal of the first change that no longer
  // folds.
  /** @param {Standing} standing @param {string} treeId @param {Record<string, any>[]} changes @returns {{ review: ProposalReview } | AbilityResponse} */
  static over(standing, treeId, changes) {
    const folded = ProposalFold.over(standing, treeId, changes);
    if (!('fold' in folded)) return folded;
    const opened = StandingRoadmaps.of(standing).open(treeId, treeId);
    if (!('roadmap' in opened)) return opened;
    return { review: new ProposalReview(folded.fold.roadmap, opened.roadmap, changes) };
  }

  // A record's rows read from the record and the copy as it stands, without folding: what the card says of a proposal the
  // copy no longer folds, applied among them, and what the review lists of one whose changes no longer fold or whose roadmap
  // is still arriving or gone. A row names a step by the label the changes give it or the copy holds of it, whole or not, and
  // states no cost.
  /** @param {Standing} standing @param {string} treeId @param {Record<string, any>[]} changes @returns {{ rows: any[] }} */
  static recorded(standing, treeId, changes) {
    const roadmaps = StandingRoadmaps.of(standing);
    const opened = roadmaps.open(treeId, treeId);
    return { rows: reviewRows(changes, 'roadmap' in opened ? opened.roadmap.tree : roadmaps.account.trees.get(treeId) ?? new RoadmapTree({ id: treeId }), null) };
  }

  // Board 11.11c: the steps a record's changes name that were deleted after it, those the copy holds a record of but no
  // longer shows, each once, in the order the changes first name them; a step the changes themselves add is none of them.
  // Of a roadmap the device cannot open, none.
  /** @param {Standing} standing @param {string} treeId @param {Record<string, any>[]} changes @returns {{ deleted: Named[] }} */
  static deleted(standing, treeId, changes) {
    const opened = StandingRoadmaps.of(standing).open(treeId, treeId);
    if (!('roadmap' in opened)) return { deleted: [] };
    const before = opened.roadmap;
    const given = new Set(changes.flatMap((change) => givenBy(/** @type {any} */ (change)).map((each) => each.id)));
    const named = [...new Set(changes.flatMap((change) => stepsNamed(/** @type {any} */ (change))))];
    return { deleted: named.filter((id) => !given.has(id) && before.shown(id) === undefined && before.tree.nodesById.has(id))
      .map((id) => ({ id, label: before.tree.nodesById.get(id)?.label ?? '', added: false })) };
  }

  /** @param {StandingRoadmap} after @param {StandingRoadmap} before @param {Record<string, any>[]} changes */
  constructor(after, before, changes) {
    /** @param {StandingRoadmap} roadmap @param {string} id */
    const present = (roadmap, id) => roadmap.shown(id) !== undefined;
    /** @param {StandingRoadmap} roadmap @param {string} id @returns {string[]} */
    const followed = (roadmap, id) => (present(roadmap, id) ? roadmap.graph.followed(id).map((entry) => entry.id) : []);

    const kept = before.tree.nodes.filter((node) => node.present).map((node) => node.id);
    const came = after.tree.nodes.filter((node) => node.present && !present(before, node.id)).map((node) => node.id);
    this.steps = [...kept, ...came].map((id) => {
      const was = before.shown(id);
      const now = after.shown(id);
      const shown = /** @type {NonNullable<typeof was>} */ (now ?? was);
      const fields = was && now ? [...differing(was, now), ...((before.state(id) === 'complete') !== (after.state(id) === 'complete') ? ['status'] : [])].sort() : [];
      const mark = was === undefined ? 'added' : now === undefined ? 'removed' : fields.length ? 'changed' : 'kept';
      const old = followed(before, id);
      const fresh = followed(after, id);
      const follows = [...fresh.map((each) => ({ id: each, mark: old.includes(each) ? 'kept' : 'added' })),
        ...old.filter((each) => !fresh.includes(each)).map((each) => ({ id: each, mark: 'removed' }))];
      return { id, label: shown.label, color: shown.color, ord: shown.ord, mark, fields,
        done: (now === undefined ? before.state(id) : after.state(id)) === 'complete', follows };
    });

    const kindsBefore = new Map(before.tree.kinds.filter((kind) => kind.present).map((kind) => [kind.id, kind]));
    this.kinds = after.tree.kinds.filter((kind) => kind.present).flatMap((kind) => {
      const was = kindsBefore.get(kind.id);
      if (was === undefined) return [{ id: kind.id, label: kind.label, hue: kind.hue, mark: 'added', fields: [] }];
      const fields = [['description', was.description !== kind.description], ['hue', was.hue !== kind.hue], ['label', was.label !== kind.label]]
        .filter(([, differs]) => differs).map(([name]) => /** @type {string} */ (name));
      return fields.length ? [{ id: kind.id, label: kind.label, hue: kind.hue, mark: 'changed', fields }] : [];
    });

    this.rows = reviewRows(changes, before.tree, { before, after });
    const shown = after.tree.nodes.filter((node) => node.present).map((node) => node.id);
    this.after = { done: shown.filter((id) => after.state(id) === 'complete').length, total: shown.length };
    Object.freeze(this);
  }

  get json() {
    return { steps: this.steps, kinds: this.kinds, rows: this.rows, after: this.after };
  }
}

// The fields of a step the set writes otherwise than the copy holds them, by name.
/** @param {{ color: string, description: string, label: string, links: readonly any[] }} was @param {typeof was} now */
function differing(was, now) {
  return /** @type {[string, boolean][]} */ ([['color', was.color !== now.color], ['description', was.description !== now.description],
    ['label', was.label !== now.label], ['links', jcs(was.links.map(({ url, label }) => ({ url, label }))) !== jcs(now.links.map(({ url, label }) => ({ url, label })))]])
    .filter(([, differs]) => differs).map(([name]) => name);
}

// One row for each step or kind the changes touch, in the order they first touch it, with what its changes do to it, read
// over `tree`, the roadmap as the copy holds it, and, where the set folds, over the standing roadmap `before` and `after` it.
// Unfolded, a step or kind is named by the label the changes give it or the copy holds, and no cost or count after is stated.
/** @param {readonly Record<string, any>[]} changes @param {RoadmapTree} tree @param {{ before: StandingRoadmap, after: StandingRoadmap } | null} folded */
export function reviewRows(changes, tree, folded) {
  /** @param {StandingRoadmap} roadmap @param {string} id */
  const present = (roadmap, id) => roadmap.shown(id) !== undefined;
  /** @type {Map<string, string>} */
  const given = new Map();
  /** @type {Map<string, string>} */
  const givenKinds = new Map();
  for (const change of changes) {
    if (['add_step', 'rename', 'merge'].includes(change.op) && change.label !== undefined) given.set(change.nodeId, change.label);
    for (const part of change.op === 'split' ? change.parts : []) given.set(part.nodeId, part.label);
    if (['add_kind', 'rename_kind'].includes(change.op)) givenKinds.set(change.kind, change.label);
  }
  /** @param {string} id */
  const label = (id) => folded?.after.shown(id)?.label ?? given.get(id) ?? tree.nodesById.get(id)?.label ?? '';
  // A step is new where the changes give it, so a record read once applied still names its new step new.
  const made = new Set(changes.flatMap((change) => givenBy(change)).filter((given) => given.type === 'node').map((given) => given.id));
  /** @param {string} id @returns {Named} */
  const named = (id) => ({ id, label: label(id), added: made.has(id) });
  /** @param {StandingRoadmap} roadmap @param {string} id @returns {string[]} */
  const followed = (roadmap, id) => (present(roadmap, id) ? roadmap.graph.followed(id).map((entry) => entry.id) : []);
  const kept = tree.nodes.filter((node) => node.present).map((node) => node.id);
  /** @param {string} id */
  const kindLabel = (id) => folded?.after.tree.kinds.find((kind) => kind.id === id)?.label ?? givenKinds.get(id) ?? tree.kinds.find((kind) => kind.id === id)?.label ?? '';
  /** @param {string} id */
  const kindBefore = (id) => tree.kinds.find((kind) => kind.id === id);
  // The steps that followed `id` as the proposal means them: those that did in the copy `before`, and those it adds after it.
  /** @param {string} id @param {StandingRoadmap} before */
  const followersOf = (id, before) => [...kept.filter((each) => followed(before, each).includes(id)),
    ...changes.filter((change) => (change.op === 'add_step' && (change.prerequisites ?? []).includes(id)) || (change.op === 'connect' && change.prerequisiteId === id && made.has(change.nodeId)))
      .map((change) => change.nodeId)].filter((each, at, all) => all.indexOf(each) === at);
  // §7 11.11b: what a step going costs, read after the whole proposal: its Done mark, and of each step that followed it and
  // stays, what it follows then. The step a merge folds `into` is none of them.
  /** @param {string} id @param {string | null} into @param {{ before: StandingRoadmap, after: StandingRoadmap }} roadmaps */
  const cost = (id, into, { before, after }) => ({ done: before.state(id) === 'complete', followers: followersOf(id, before).filter((each) => each !== into && present(after, each))
    .map((follower) => ({ id: follower, label: label(follower), follows: followed(after, follower).map(named) })) });
  /** @type {any[]} */
  const rows = [];
  for (const change of changes) {
    const { subject, id } = touchedBy(change);
    let row = rows.find((each) => each.subject === subject && each.id === id);
    if (row === undefined) {
      row = { subject, id, label: subject === 'kind' ? kindLabel(id) : label(id), ops: [], added: false, removed: false, renamed: null, described: null,
        linksChanged: false, kind: null, requires: [], drops: [], status: null, merged: [], parts: [], hue: null, cost: null, unlocks: null };
      rows.push(row);
    }
    if (!row.ops.includes(change.op)) row.ops.push(change.op);
    switch (change.op) {
      case 'add_step':
        row.added = true;
        row.requires.push(...(folded === null ? change.prerequisites ?? [] : followed(folded.after, id)).map(named));
        if (change.kind !== undefined) row.kind = { id: change.kind, label: kindLabel(change.kind), added: false };
        break;
      case 'remove_step':
        row.removed = true;
        if (folded !== null) row.cost = cost(id, null, folded);
        break;
      case 'rename': row.renamed ??= tree.nodesById.get(id)?.label ?? null; break;
      case 'describe':
        if (change.description !== undefined) row.described = { from: tree.nodesById.get(id)?.description ?? '', to: folded?.after.shown(id)?.description ?? change.description };
        if (change.links !== undefined) row.linksChanged = true;
        break;
      case 'set_kind': row.kind = { id: change.kind, label: kindLabel(change.kind), added: false }; break;
      case 'connect': row.requires.push(named(change.prerequisiteId)); break;
      case 'disconnect': row.drops.push(named(change.prerequisiteId)); break;
      case 'merge':
        row.merged.push({ id: change.removeId, label: tree.nodesById.get(change.removeId)?.label ?? '', added: false });
        if (folded !== null) row.cost = cost(change.removeId, id, folded);
        if (change.label !== undefined) row.renamed ??= tree.nodesById.get(id)?.label ?? null;
        if (change.description !== undefined) row.described = { from: tree.nodesById.get(id)?.description ?? '', to: folded?.after.shown(id)?.description ?? change.description };
        break;
      case 'split':
        row.removed = true;
        row.parts = change.parts.map((/** @type {{ nodeId: string }} */ part) => named(part.nodeId));
        break;
      case 'set_progress': row.status = change.status; break;
      case 'add_kind':
        row.added = true;
        row.hue = { from: null, to: change.hue };
        break;
      case 'rename_kind': row.renamed ??= kindBefore(id)?.label ?? null; break;
      default: row.hue = { from: row.hue?.from ?? kindBefore(id)?.hue ?? null, to: change.hue };
    }
    if (row.drops.length && folded !== null) row.unlocks = present(folded.after, id) ? folded.after.graph.unlocks(id).length : 0;
  }
  return rows;
}
