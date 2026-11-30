// @ts-check
// Roadmap Coach §6.2: `draft_step`, which fills the draft of the New step form a turn was asked from as the person's own
// hand fills it, and writes nothing to the roadmap: the person reviews the form, and its Create is the write. A pure
// function of the standing roadmap (D-2), the draft and the call, checked by the form's own rules, the kinds its Kind list
// offers, the steps its lists offer and the loops they refuse, the caps and the addresses its link form takes, in §6.2's
// order, the first failure refusing the call whole. The web offers no form that asks it; it claims the vectors.

import { sameJson } from '../../../../platform/domain-kit/entities.js';
import { TextSpec } from '../../../../platform/domain-kit/values.js';
import { EffectsRead } from '../reads.js';
import { HUES, RoadmapSpecs } from '../roadmapRules.js';
import { AbilityCodes, refusal, textRefusal } from './answers.js';
import { writable } from './writes.js';

/** @typedef {import('./standing.js').Standing} Standing */
/** @typedef {import('./standing.js').StandingRoadmap} StandingRoadmap */
/** @typedef {import('../graph.js').FollowGraph} FollowGraph */
/** @typedef {import('./answers.js').AbilityRefusal} AbilityRefusal */
/** @typedef {{ url: string, label: string }} SharedLink */
/**
 * @typedef {{ step: string, label: string, description: string, color: string, requires: string[], opens: string[], links: SharedLink[] }} StepDraft
 *   the New step form's draft: the id its new step takes, the name as typed, the description, the hue it wears, the steps it
 *   requires and opens in the order chosen, and the links it shares
 */
/**
 * @typedef {{ treeId: string, label?: string, description?: string, kind?: string, requires?: string[], opens?: string[],
 *   links?: { url: string, label?: string }[] }} DraftRequest
 */
/** @typedef {{ draft: StepDraft, result: { filled: string[] } } | { refused: AbilityRefusal }} DraftResponse */

// The fields a call fills, in the form's order and as the call names them.
const FIELDS = Object.freeze(['label', 'description', 'kind', 'requires', 'opens', 'links']);

// The first step the draft chose that closes a loop with `step`, `requires` before `opens`: the domain's `effects` read
// over the draft's two sides, as the form reads it, its step left out. A step on both sides closes one.
/** @param {FollowGraph} graph @param {string} step @param {{ requires: string[], opens: string[] }} sides @returns {string | undefined} */
function closing(graph, step, sides) {
  const loops = new EffectsRead(graph, [step], { links: sides }).loops;
  for (const side of /** @type {const} */ (['requires', 'opens'])) {
    const blocked = new Set((loops?.[side] ?? []).filter((id) => id !== step));
    const first = sides[side].find((id) => blocked.has(id));
    if (first !== undefined) return first;
  }
  return undefined;
}

// Whether the form's link form takes an address, as the domain stores it, trimmed: `http` or `https`, in any case, then a
// host, what comes before the first `/`, `?` or `#`, less a user's `…@` and a port, that is not empty and holds no white
// space and no `%`.
/** @param {string} url */
function takesAddress(url) {
  const scheme = ['https://', 'http://'].find((each) => url.slice(0, each.length).replace(/[A-Z]/g, (letter) => letter.toLowerCase()) === each);
  if (scheme === undefined) return false;
  const rest = url.slice(scheme.length);
  const end = rest.search(/[/?#]/);
  const authority = end === -1 ? rest : rest.slice(0, end);
  const host = authority.slice(authority.lastIndexOf('@') + 1).split(':')[0] ?? '';
  return host !== '' && !/[%\s]/u.test(host);
}

// The six kinds the form's Kind list offers (the legend's `choices`): each named kind the legend shows, by its id, then
// each other hue, by its name; and the hue each wears.
/** @param {StandingRoadmap} roadmap @returns {{ name: string, hue: string }[]} */
function choices(roadmap) {
  const named = roadmap.kinds.filter((kind) => kind.label !== '');
  return [...named.map((kind) => ({ name: kind.id, hue: kind.hue })),
    ...HUES.filter((hue) => !named.some((kind) => kind.hue === hue)).map((hue) => ({ name: hue, hue }))];
}

// `draft_step` over the standing roadmap and the draft of the form the turn was asked from, null once it has closed, the
// form's roadmap the conversation's.
/** @param {Standing} standing @param {StepDraft | null} draft @param {DraftRequest} input @param {string} about @returns {DraftResponse} */
export function draftStep(standing, draft, { treeId, label, description, kind, requires, opens, links }, about) {
  if (draft === null) return refusal(AbilityCodes.noDraft);
  const [needs, unlocks] = [requires, opens].map((ids) => (ids === undefined ? undefined : [...new Set(ids)]));
  const opened = writable(standing, treeId, about, [...(needs ?? []), ...(unlocks ?? [])]);
  if (!('roadmap' in opened)) return opened;
  const { roadmap } = opened;
  if ([label, description, kind, requires, opens, links].every((field) => field === undefined)) return refusal(AbilityCodes.invalidInput);
  if (label !== undefined && TextSpec.isBlank(label)) return refusal(AbilityCodes.invalidInput);
  const text = textRefusal([[label, RoadmapSpecs.label], [description, RoadmapSpecs.description],
    ...(links ?? []).flatMap(({ url, label: title }) => /** @type {[string | undefined, TextSpec][]} */ ([[url, RoadmapSpecs.linkUrl], [title, RoadmapSpecs.linkLabel]]))])
    ?? ((links ?? []).length > RoadmapSpecs.links.max ? AbilityCodes.overLimit : null);
  if (text !== null) return refusal(text);
  const shared = links?.map(({ url, label: title = '' }) => ({ url: RoadmapSpecs.linkUrl.normalised(url), label: title }));
  if (shared?.some(({ url }) => !takesAddress(url))) return refusal(AbilityCodes.addressNotAllowed);
  const color = kind === undefined ? draft.color : choices(roadmap).find((choice) => choice.name === kind)?.hue;
  if (color === undefined) return refusal(AbilityCodes.unknownKind, kind);
  const unknown = [...(needs ?? []), ...(unlocks ?? [])].find((id) => id === draft.step || roadmap.shown(id) === undefined);
  if (unknown !== undefined) return refusal(AbilityCodes.unknownStep, unknown);
  /** @type {StepDraft} */
  const after = { step: draft.step, label: label ?? draft.label, description: description ?? draft.description, color,
    requires: needs ?? draft.requires, opens: unlocks ?? draft.opens, links: shared ?? draft.links };
  const loop = closing(roadmap.graph, draft.step, after);
  if (loop !== undefined) return refusal(AbilityCodes.closesCycle, loop);
  const named = { label, description, kind, requires, opens, links };
  /** @param {StepDraft} each */
  const fields = (each) => ({ label: each.label, description: each.description, kind: each.color, requires: each.requires, opens: each.opens, links: each.links });
  const [now, before] = [fields(after), fields(draft)];
  const filled = FIELDS.filter((field) => named[/** @type {keyof typeof named} */ (field)] !== undefined
    && !sameJson(now[/** @type {keyof typeof now} */ (field)], before[/** @type {keyof typeof before} */ (field)]));
  if (filled.length === 0) return refusal(AbilityCodes.noChange);
  return { draft: after, result: { filled } };
}
