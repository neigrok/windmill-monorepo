// @ts-check
// Roadmap Coach §5: what a turn has read of the person's roadmaps, as its tool host keeps it, for the two rules its writes
// and its proposals are held to by it. The stamps of the registers its reads returned (`seen`): a proposal stands on none
// that has moved since (§7). And each step's words as its reads answered them (`words`), the description and the web links a
// write replaces whole: none is replaced that the turn has not read in full as it stands (§6, rule 9). What the turn wrote
// itself is noted as read.

import { sameJson } from '../../../../platform/domain-kit/core/jcs.js';
import { RoadmapKind } from '../kinds.js';
import { StepMark } from '../progress.js';
import { RoadmapScopes } from '../roadmapRules.js';
import { RoadmapLink, RoadmapStep } from '../steps.js';
import { SUMMARY_SCALARS } from './standing.js';

/** @typedef {import('../../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('./answers.js').RoomAct} RoomAct */
/** @typedef {import('./standing.js').RecordStamps} RecordStamps */
/** @typedef {import('./standing.js').Standing} Standing */
/** @typedef {import('./standing.js').StandingRoadmap} StandingRoadmap */
/** @typedef {{ description?: string, links?: Json[] }} Words a step's description and web links, each where a read answered it or a write sends it */
/** @typedef {Words & { tree: string, step: string }} StepWords */
/** @typedef {Words & { id: string, summary?: string, part?: number }} StepLine a step as a read answers it (§5.1), whole or in part (§5.2) */

const REPLACED = Object.freeze(/** @type {const} */ (['description', 'links']));

export class TurnReads {
  /** @type {Map<string, StepWords>} */
  #words;

  /** @param {{ seen?: readonly RecordStamps[], words?: readonly StepWords[] }} [read] */
  constructor({ seen = [], words = [] } = {}) {
    this.seen = [...seen];
    this.#words = new Map(words.map((each) => [TurnReads.key(each.tree, each.step), each]));
  }

  /** @param {string} treeId @param {string} step */
  static key(treeId, step) { return `${treeId} ${step}`; }

  // The words the turn has read, a step each, in the order it first read of them.
  get words() { return [...this.#words.values()]; }

  // One read of the roadmap `treeId`, noted. Of each step it answered, in a line of `steps` or as a completion: the stamps of
  // its record's life and every field, of its mark and of the life of each link into it, and its words. Of a roadmap whose
  // header it answered, its kinds' stamps. The stamps are the copy's, in the order it holds them. A read of no one roadmap
  // notes nothing.
  /** @param {Standing} standing @param {string | null} treeId @param {Record<string, any>} answer */
  note(standing, treeId, answer) {
    if (treeId === null) return;
    /** @type {StepLine[]} */
    const lines = ['steps', 'completed'].flatMap((key) => (Array.isArray(answer[key]) ? answer[key] : []));
    const steps = new Set(lines.map((line) => line.id));
    const header = answer.tree !== undefined;
    const tree = RoadmapScopes.tree(treeId);
    const overlay = RoadmapScopes.overlay(treeId);
    this.seen.push(...(standing.stamps ?? []).filter((record) => {
      if (record.scope === overlay) return record.t === StepMark.type && steps.has(/** @type {string} */ (record.id));
      if (record.scope !== tree) return false;
      if (record.t === RoadmapStep.type) return steps.has(/** @type {string} */ (record.id));
      if (record.t === RoadmapLink.type) return Array.isArray(record.id) && steps.has(/** @type {string} */ (record.id.at(-1)));
      return record.t === RoadmapKind.type && header;
    }));
    for (const line of lines) this.noteWords(treeId, line);
  }

  // The words one line gives of a step: a value sent in parts goes on from the parts before it, and a summary that is not cut
  // is the whole description.
  /** @param {string} treeId @param {StepLine} line */
  noteWords(treeId, { id, part = 1, summary, description, links }) {
    const key = TurnReads.key(treeId, id);
    const held = this.#words.get(key) ?? { tree: treeId, step: id };
    const words = { ...held };
    if (summary !== undefined && [...summary].length <= SUMMARY_SCALARS) words.description = summary;
    if (description !== undefined) words.description = part === 1 ? description : (held.description ?? '') + description;
    if (links !== undefined) words.links = part === 1 ? links : [...held.links ?? [], ...links];
    if (REPLACED.some((field) => words[field] !== undefined)) this.#words.set(key, words);
  }

  // A direct write of the turn that landed, noted as a read of the step it wrote, over the roadmaps as it left them: its acts
  // hold the words it wrote as the domain stores them.
  /** @param {Standing} standing @param {string} treeId @param {string} step @param {readonly RoomAct[]} acts */
  noteWritten(standing, treeId, step, acts) {
    const [words = {}] = /** @type {Words[]} */ (acts.flatMap(({ action, input }) => {
      if (action === 'ChangeStep') return [input.changes];
      return action === 'CreateStep' ? [input.step] : [];
    }));
    this.note(standing, treeId, { steps: [{ id: step, description: words.description, links: words.links }] });
  }

  // §6 rule 9: whether a write that gives a step of `roadmap` these words replaces some that stand and that the turn has not
  // read in full as they stand.
  /** @param {StandingRoadmap} roadmap @param {string} step @param {Words} words */
  replacesUnread(roadmap, step, words) {
    const stands = /** @type {Required<Words>} */ (/** @type {unknown} */ (roadmap.step(step, REPLACED)));
    const read = this.#words.get(TurnReads.key(roadmap.id, step));
    return REPLACED.some((field) => words[field] !== undefined && stands[field].length > 0
      && !sameJson(/** @type {Json} */ (words[field]), stands[field]) && !sameJson(read?.[field] ?? null, stands[field]));
  }
}
