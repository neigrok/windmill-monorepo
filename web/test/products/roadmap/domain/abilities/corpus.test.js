// @ts-check
// The one runner of Roadmap Coach's ability vectors (`packages/api-contract/roadmap/abilities/`): each case's call through
// its ability over the case's roadmaps, its answer compared whole by canonical text; and each conversation's setting. A direct write and a proposal draw their new ids from the case's `ids`, in order; a proposal's record
// is folded again over the case's roadmaps for what it leaves (`folded`); a draft's fill runs over the case's draft.

import assert from 'node:assert/strict';
import test from 'node:test';
import { jcs, jcsBytes } from '../../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { Catalog, JsonSchema } from '../../../../../src/platform/domain-kit/abilities.js';
import { draftStep } from '../../../../../src/products/roadmap/domain/abilities/draftStep.js';
import { MAX_BYTES } from '../../../../../src/products/roadmap/domain/abilities/pages.js';
import { ProposalAbilities, ProposalFold } from '../../../../../src/products/roadmap/domain/abilities/proposals.js';
import { ReadAbilities } from '../../../../../src/products/roadmap/domain/abilities/reads.js';
import { StandingRoadmaps } from '../../../../../src/products/roadmap/domain/abilities/standing.js';
import { TurnReads } from '../../../../../src/products/roadmap/domain/abilities/turnReads.js';
import { WriteAbilities } from '../../../../../src/products/roadmap/domain/abilities/writes.js';
import { Contract } from '../../../../platform/domain-kit/vectors.js';

/** @typedef {import('../../../../../src/products/roadmap/domain/abilities/standing.js').Standing} Standing */
/** @typedef {import('../../../../../src/products/roadmap/domain/abilities/standing.js').RecordStamps} RecordStamps */
/** @typedef {import('../../../../../src/products/roadmap/domain/abilities/turnReads.js').StepWords} StepWords */
/** @typedef {import('../../../../../src/products/roadmap/domain/abilities/draftStep.js').StepDraft} StepDraft */
/** @typedef {{ case: string, about: string | null, given: Standing & { ids?: string[], seen?: RecordStamps[], words?: StepWords[], proposed?: string[], draft?: StepDraft | null }, call: { name: string, input: any }, expect: any }} AbilityCase */
/** @typedef {{ case: string, about: string | null, step: string | null, given: Standing, expect: any }} SettingCase */

const catalog = new Catalog(Contract.json('roadmap/catalog.json'));
const abilities = /** @type {Record<string, (standing: any, input: any, about: string | null, ids: () => string, reads: TurnReads, proposed: string[]) => any>} */ ({
  ...ReadAbilities, ...WriteAbilities, ...ProposalAbilities });
const files = Contract.files('roadmap/abilities').filter((path) => path.endsWith('.json'));
const claimed = Object.keys(abilities).map((name) => `roadmap/abilities/${name}.json`);
const settingFile = 'roadmap/abilities/setting.json';
const seenFile = 'roadmap/abilities/seen.json';
const draftFile = 'roadmap/abilities/draft_step.json';
const unclaimed = files.filter((path) => !claimed.includes(path) && ![settingFile, seenFile, draftFile].includes(path));

/** @param {string} path @returns {AbilityCase[]} */
function cases(path) {
  return /** @type {AbilityCase[]} */ (Contract.json(path));
}

test('every ability of the catalog runs or proposes on the copy or fills a form\'s draft, every read answers within its cap, and every file is claimed', () => {
  const runs = catalog.abilities.filter((ability) => ability.agent === 'runs');
  assert.deepEqual(catalog.abilities.filter((ability) => !['withheld', 'drafts'].includes(ability.agent)).map((ability) => ability.name).sort(), Object.keys(abilities).sort());
  assert.deepEqual(catalog.abilities.filter((ability) => ability.agent === 'drafts').map((ability) => ability.name), ['draft_step']);
  assert.deepEqual(Object.keys(ProposalAbilities), catalog.abilities.filter((ability) => ability.agent === 'proposes').map((ability) => ability.name));
  assert.deepEqual(Object.keys(ReadAbilities).sort(), runs.filter((ability) => ability.kind === 'read').map((ability) => ability.name).sort());
  const reads = catalog.abilities.filter((ability) => ability.kind === 'read');
  assert.deepEqual(reads.map((ability) => /** @type {{ maxBytes?: number }} */ (ability.result).maxBytes), reads.map(() => MAX_BYTES));
  assert.deepEqual(files.filter((path) => claimed.includes(path) || [settingFile, seenFile, draftFile].includes(path)), [...claimed, settingFile, seenFile, draftFile].sort());
  assert.deepEqual(unclaimed, [], 'every file is claimed');
});

for (const path of claimed) {
  for (const each of cases(path)) {
    test(`${path} · ${each.case}`, () => {
      const minted = [...(each.given.ids ?? [])];
      const ids = () => {
        const id = minted.shift();
        assert.ok(id !== undefined, 'the call draws no more ids than the case gives');
        return id;
      };
      const answered = abilities[each.call.name]?.(each.given, each.call.input, each.about, ids, new TurnReads(each.given), each.given.proposed ?? []);
      const answer = 'proposal' in answered ? { ...answered, folded: foldedAgain(each.given, each.call.input.treeId, answered.proposal.changes) } : answered;
      assert.equal(jcs(answer), jcs(each.expect));
      if (!('result' in answer)) return;
      const schema = /** @type {any} */ (catalog.ability(each.call.name)?.result);
      assert.equal(new JsonSchema(schema).fault(answer.result), null, 'the answer stands inside the ability\'s result schema');
      assert.ok(jcsBytes(answer.result).length <= (schema.maxBytes ?? MAX_BYTES));
    });
  }
}

// §6.2: each case's call over its draft, null for a form that has closed, the form's roadmap the conversation's.
for (const each of cases(draftFile)) {
  test(`${draftFile} · ${each.case}`, () => {
    const answer = draftStep(each.given, each.given.draft ?? null, each.call.input, each.about ?? '');
    assert.equal(jcs(answer), jcs(each.expect));
    if (!('result' in answer)) return;
    assert.equal(new JsonSchema(/** @type {any} */ (catalog.ability('draft_step')?.result)).fault(answer.result), null, 'the answer stands inside the ability\'s result schema');
  });
}

// A minted proposal's record folded again over the roadmaps it was minted over, as the review and Apply fold it: what its
// changes leave.
/** @param {Standing} standing @param {string} treeId @param {any[]} changes */
function foldedAgain(standing, treeId, changes) {
  const over = ProposalFold.over(standing, treeId, changes);
  assert.ok('fold' in over, `the record folds again: ${jcs(over)}`);
  return over.fold.folded;
}

// §5 What a read saw, as the tool host notes it: each case's read over the case's roadmaps, the stamps it notes, and the words
// the turn has read once it has.
for (const each of /** @type {(AbilityCase & { call: { name: string, input: any } })[]} */ (Contract.json(seenFile))) {
  test(`${seenFile} · ${each.case}`, () => {
    const { name, input } = each.call;
    const reads = new TurnReads(each.given);
    const answer = abilities[name]?.(each.given, input, each.about, () => '', reads, []);
    if ('result' in answer) reads.note(each.given, input.treeId ?? null, answer.result);
    assert.equal(jcs({ seen: reads.seen, words: reads.words }), jcs(each.expect));
  });
}

// D-8 Each conversation's setting, over the case's roadmaps.
for (const each of /** @type {SettingCase[]} */ (Contract.json(settingFile))) {
  test(`${settingFile} · ${each.case}`, () => {
    assert.equal(jcs({ setting: StandingRoadmaps.of(each.given).setting(each.about, each.step) }), jcs(each.expect));
  });
}

test('the corpus\'s cases, counted by ability', (t) => {
  const counted = claimed.map((path) => `${path.slice('roadmap/abilities/'.length, -'.json'.length)} ${cases(path).length}`);
  t.diagnostic(`roadmap abilities: ${claimed.length} files claimed (${counted.join(', ')}), and the draft's ${cases(draftFile).length} cases`);
});
