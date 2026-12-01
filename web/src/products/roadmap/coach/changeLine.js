// @ts-check
// §7 A proposal's words as a person reads them (packages/api-contract/roadmap/coach/changes.json): each row of the review
// (`ProposalReview`) as the card's line and the review's section, its subtitle, the facts under it and its footer; the
// outcome a decided card says; and the counts the card, the review and the band say. Made from the review's facts and never
// from the model's text.

import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { AbilityCodes } from '../domain/abilities/answers.js';
import { t } from '../i18n/index.js';

/** @typedef {{ id: string, label: string, added: boolean }} Named */
/**
 * @typedef {{ subject: 'step' | 'kind', id: string, label: string, ops: string[], added: boolean, removed: boolean, renamed: string | null,
 *   described: { from: string, to: string } | null, linksChanged: boolean, kind: Named | null, requires: Named[], drops: Named[],
 *   status: string | null, merged: Named[], parts: Named[], hue: { from: string | null, to: string } | null,
 *   cost: { done: boolean, followers: { id: string, label: string, follows: Named[] }[] } | null, unlocks: number | null }} Row
 */

// Names as a list a person reads: one, two joined by and, more with commas.
const LIST = new Intl.ListFormat(FORMAT_LOCALE, { type: 'conjunction' });
/** @param {Named[]} steps */
const labels = (steps) => LIST.format(steps.map((step) => step.label));

// A row's line on the card and its section's subtitle, by the first of its facts a person reads first.
/** @param {Row} row @returns {{ line: string, subtitle: string }} */
function headline(row) {
  const step = row.label;
  if (row.subject === 'kind') {
    if (row.added) return { line: t('roadmap.coach.change.kindAdded', { kind: step }), subtitle: t('roadmap.coach.change.kindAddedSubtitle') };
    if (row.renamed !== null) return { line: t('roadmap.coach.change.kindRenamed', { from: row.renamed, kind: step }), subtitle: t('roadmap.coach.change.kindRenamedSubtitle') };
    return { line: t('roadmap.coach.change.kindRecolored', { kind: step }), subtitle: t('roadmap.coach.change.kindRecoloredSubtitle') };
  }
  if (row.added) return { line: t('roadmap.coach.change.added', { step }), subtitle: t('roadmap.coach.change.addedSubtitle') };
  if (row.parts.length) {
    return { line: t('roadmap.coach.change.split', { step, count: row.parts.length }), subtitle: t('roadmap.coach.change.splitSubtitle', { count: row.parts.length }) };
  }
  if (row.removed) return { line: t('roadmap.coach.change.removed', { step }), subtitle: t('roadmap.coach.change.removedSubtitle') };
  if (row.merged.length) {
    const merged = row.merged[0]?.label ?? '';
    return { line: t('roadmap.coach.change.merged', { merged, step }), subtitle: t('roadmap.coach.change.mergedSubtitle', { merged }) };
  }
  if (row.requires.length || row.drops.length) {
    const subtitle = t('roadmap.coach.change.requiresSubtitle');
    const [first] = row.requires;
    if (first && row.requires.length === 1) {
      const line = first.added ? t('roadmap.coach.change.followsNew', { step }) : t('roadmap.coach.change.follows', { step, prerequisite: first.label });
      return { line, subtitle };
    }
    if (row.requires.length === 2) return { line: t('roadmap.coach.change.followsBoth', { step }), subtitle };
    if (row.requires.length > 2) return { line: t('roadmap.coach.change.followsMany', { step, count: row.requires.length }), subtitle };
    const [drop] = row.drops;
    if (drop && row.drops.length === 1) return { line: t('roadmap.coach.change.unfollows', { step, prerequisite: drop.label }), subtitle };
    return { line: t('roadmap.coach.change.unfollowsMany', { step, count: row.drops.length }), subtitle };
  }
  if (row.renamed !== null) return { line: t('roadmap.coach.change.renamed', { from: row.renamed, step }), subtitle: t('roadmap.coach.change.renamedSubtitle') };
  if (row.described !== null) return { line: t('roadmap.coach.change.described', { step }), subtitle: t('roadmap.coach.change.describedSubtitle') };
  if (row.linksChanged) return { line: t('roadmap.coach.change.links', { step }), subtitle: t('roadmap.coach.change.linksSubtitle') };
  if (row.kind !== null) return { line: t('roadmap.coach.change.kind', { step, kind: row.kind.label }), subtitle: t('roadmap.coach.change.kindSubtitle') };
  if (row.status === 'complete') return { line: t('roadmap.coach.change.done', { step }), subtitle: t('roadmap.coach.change.doneSubtitle') };
  return { line: t('roadmap.coach.change.notDone', { step }), subtitle: t('roadmap.coach.change.notDoneSubtitle') };
}

// The facts under a row's section, each a label and its value, in the order a person reads them: every fact Apply writes that
// the row's line does not say already. A fact with no value of its own is its words alone, with an empty value.
/** @param {Row} row @returns {{ label: string, value: string }[]} */
function details(row) {
  const { subtitle } = headline(row);
  /** @type {{ label: string, value: string }[]} */
  const said = [];
  if (row.subject === 'kind') {
    const recolored = t('roadmap.coach.change.kindRecoloredSubtitle');
    if (!row.added && row.hue !== null && subtitle !== recolored) said.push({ label: recolored, value: '' });
    return said;
  }
  if (row.kind !== null) said.push({ label: t('roadmap.coach.change.kindLabel'), value: row.kind.label });
  if (row.requires.length) said.push({ label: t('roadmap.coach.change.requiresLabel'), value: labels(row.requires) });
  for (const drop of row.drops) said.push({ label: t('roadmap.coach.change.removesLabel'), value: t('roadmap.coach.change.linkFrom', { step: drop.label }) });
  if (row.renamed !== null) said.push({ label: t('roadmap.coach.change.wasLabel'), value: row.renamed });
  if (row.linksChanged && subtitle !== t('roadmap.coach.change.linksSubtitle')) said.push({ label: t('roadmap.coach.change.linksSubtitle'), value: '' });
  if (row.merged.length) said.push({ label: t('roadmap.coach.change.takesInLabel'), value: labels(row.merged) });
  if (row.parts.length) said.push({ label: t('roadmap.coach.change.becomesLabel'), value: labels(row.parts) });
  const marked = row.status === null ? null : row.status === 'complete' ? t('roadmap.coach.change.doneSubtitle') : t('roadmap.coach.change.notDoneSubtitle');
  if (marked !== null && subtitle !== marked) said.push({ label: t('roadmap.coach.change.progressLabel'), value: marked });
  if (row.cost?.done) said.push({ label: t('roadmap.coach.change.progressLabel'), value: t('roadmap.coach.change.markGoes') });
  for (const follower of row.cost?.followers ?? []) {
    const value = follower.follows.length ? t('roadmap.coach.change.followerFollows', { steps: labels(follower.follows) }) : t('roadmap.coach.change.followsNothing');
    said.push({ label: follower.label, value });
  }
  return said;
}

// What a row's section says under its facts: what removing a step leaves of the roadmap, or what removing a link costs.
/** @param {Row} row @param {{ done: number, total: number }} after @returns {string | null} */
function footer(row, after) {
  if (row.subject === 'step' && row.removed && row.cost !== null) return t('roadmap.coach.change.wouldRead', { done: after.done, total: after.total });
  if (row.drops.length === 0) return null;
  const loses = row.drops.length === 1 ? t('roadmap.coach.change.linkLosesNothing') : t('roadmap.coach.change.linksLoseNothing');
  if (row.unlocks === null) return loses;
  const unlocks = row.unlocks === 0 ? t('roadmap.coach.change.unlocksNothing', { step: row.label })
    : t('roadmap.coach.change.unlocks', { step: row.label, count: row.unlocks });
  return `${loses} ${unlocks}`;
}

/** @param {Row} row @param {{ done: number, total: number }} after */
export function changeWords(row, after) {
  return { ...headline(row), details: details(row), footer: footer(row, after) };
}

// What a decided card says, by the state the device shows it in, or Undone once its Undo took something back.
/** @param {'applied' | 'rejected' | 'stale' | 'replaced' | 'undone'} outcome */
export function outcomeLine(outcome) {
  return {
    applied: t('roadmap.coach.change.applied'),
    rejected: t('roadmap.coach.change.rejected'),
    stale: t('roadmap.coach.change.stale'),
    replaced: t('roadmap.coach.change.replaced'),
    undone: t('roadmap.coach.change.undone'),
  }[outcome];
}

// Boards 11.14b to 11.14d: why an Apply wrote nothing, said in the review's band, by the refusal's code: the roadmap still
// arriving, changes that fit only once a held delete is final, or the roadmap gone.
/** @param {string} refused */
export function refusedLine(refused) {
  return {
    [AbilityCodes.roadmapUnavailable]: t('roadmap.coach.change.arriving'),
    [AbilityCodes.roadmapNotReady]: t('roadmap.coach.change.heldDelete'),
    gone: t('roadmap.coach.change.roadmapGone'),
  }[refused];
}

// Board 11.11c: the steps deleted after a suggestion, which is why its review draws nothing.
/** @param {Named[]} deleted */
export function deletedLine(deleted) {
  if (deleted.length === 1) return t('roadmap.coach.change.deletedStep', { step: deleted[0]?.label ?? '' });
  return t('roadmap.coach.change.deletedSteps', { steps: labels(deleted) });
}

// The card's title and the review's subtitle, the card's rows past its third, and the band once applied.
/** @param {number} count */
export const changesCount = (count) => t('roadmap.coach.change.count', { count });
/** @param {number} count */
export const moreChanges = (count) => t('roadmap.coach.change.more', { count });
/** @param {number} count */
export const appliedChanges = (count) => t('roadmap.coach.change.appliedCount', { count });
