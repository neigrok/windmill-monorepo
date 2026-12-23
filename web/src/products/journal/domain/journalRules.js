// @ts-check

import { Rule, RuleBook } from '../../../platform/domain-kit/rules.js';
import { registry } from '../registry.js';
import { JournalState, JournalStateRules, Page, PageRules } from './page.js';

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/values.js').Violation} Violation */
/** @typedef {import('../../../platform/domain-kit/refusals.js').Refused} Refused */
/** @typedef {{ kind: 'invalid', violation: Violation } | { kind: 'tooLarge' } | { kind: 'other', refused: Refused }} JournalRefusal */

/** @type {import('../../../platform/domain-kit/refusals.js').Refusals<JournalRefusal>} */
export const JournalRefusals = Object.freeze({
  ofViolation: (violation) => Object.freeze({ kind: 'invalid', violation }),
  ofRefused: (refused) => (refused.code === 'too-large' ? Object.freeze({ kind: 'tooLarge' }) : Object.freeze({ kind: 'other', refused })),
  isGeneric: (refusal) => refusal.kind === 'other',
});

/** @param {JournalRefusal} refusal @returns {Json} */
export function refusalForm(refusal) {
  if (refusal.kind === 'invalid') return { invalid: refusal.violation.json };
  if (refusal.kind === 'tooLarge') return { tooLarge: true };
  const { code, subject, detail, path } = refusal.refused;
  return { other: { code, subject, detail, path } };
}

const specs = Object.freeze([...Object.values(PageRules), ...JournalStateRules]);

export const JournalRules = Object.freeze({
  /** @param {string} path */
  spec: (path) => specs.find((spec) => spec.path === path) ?? null,
  book: new RuleBook(registry, [Page, JournalState], [
    ...specs.map((spec) => Rule.localSpec(spec)),
    Rule.localCheck('journalState', JournalState.type),
  ]),
});
