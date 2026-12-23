// @ts-check

import assert from 'node:assert/strict';
import test from 'node:test';
import { Fields } from '../../../../src/platform/domain-kit/entities.js';
import { LocalDay } from '../../../../src/platform/domain-kit/time.js';
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { JournalRefusals, JournalRules, refusalForm } from '../../../../src/products/journal/domain/journalRules.js';
import { PageDocument } from '../../../../src/products/journal/domain/page.js';
import { ClaimPage, DeletePage, PreserveEditorDraft, ReconcileClaim, RetireJournalInvitation, SavePage, SaveWords } from '../../../../src/products/journal/domain/writing.js';
import { SaveSpoken, TalkMark } from '../../../../src/products/journal/domain/talkWriting.js';
import { RegistryCheck, RuleBookCheck, RuleBookParity } from '../../../platform/domain-kit/checks.js';
import { Contract, ContractError, withRecordsReversed } from '../../../platform/domain-kit/vectors.js';
import { locateEcho } from '../../../../src/products/journal/domain/echoes.js';
import { corpus } from './journalCorpus.js';

/** @typedef {import('../../../platform/domain-kit/vectors.js').Vector} Vector */

const rulesFile = 'journal/domain/rules.json';
const valuesFile = 'journal/domain/values.json';
const actionsFile = 'journal/domain/page-actions.json';
const echoesFile = 'journal/domain/echo-quotes.json';
const spokenFile = 'journal/talk/saves.json';
// talk.test.js runs Talk's pause rule and its stories.
const talkRuns = ['journal/talk/pauses.json', 'journal/talk/takes/'];
// The sync rails' composition, registry and corpus are the engine's: the sync reference reads and replays them.
const rails = Contract.files('journal/sync');
const graphemes = new Intl.Segmenter('und', { granularity: 'grapheme' });

/** @type {Record<string, (vector: Vector) => unknown>} */
const handlers = {
  [echoesFile]: ({ input }) => ({ range: locateEcho(input.body, input.text, input.occurrenceHint,
    (value) => graphemes.segment(value)) }),
  [valuesFile]: (vector) => corpus.runValue(vector),
  [actionsFile]: (vector) => {
    const input = vector.input;
    /** @type {import('../../../../src/platform/domain-kit/actions.js').Decider<any, any, import('../../../../src/products/journal/domain/journalRules.js').JournalRefusal>} */
    let action;
    switch (input.action) {
      case 'SavePage': action = new SavePage(input.input); break;
      case 'SaveWords': action = new SaveWords(input.input); break;
      case 'DeletePage': action = new DeletePage(input.input); break;
      case 'ClaimPage': action = new ClaimPage(input.input); break;
      case 'ReconcileClaim': action = new ReconcileClaim(input.input); break;
      case 'PreserveEditorDraft': action = new PreserveEditorDraft(input.input); break;
      case 'RetireJournalInvitation': action = new RetireJournalInvitation(input.input); break;
      default: throw new ContractError(`unclaimed journal action ${input.action}`);
    }
    const saves = ['SavePage', 'SaveWords', 'ClaimPage'].includes(input.action);
    return corpus.decision(action, vector, (result) => (saves ? { ...result, typedOver: result.typedOver?.fields() ?? null } : result), refusalForm);
  },
  [spokenFile]: (vector) => {
    const { action, input } = vector.input;
    if (action !== 'SaveSpoken') throw new ContractError(`unclaimed Talk action ${action}`);
    assert.deepEqual(Object.keys(input).filter((key) => key !== 'typedOver').sort(), ['body', 'day', 'mark', 'source', 'whilePage']);
    const day = LocalDay.parse(input.day);
    if (day === null) throw new ContractError(`${vector.name}: no day`);
    const save = new SaveSpoken({ day, body: input.body, source: input.source, mark: input.mark === null ? null : TalkMark.fromJSON(input.mark), whilePage: input.whilePage,
      typedOver: input.typedOver === undefined ? null : new PageDocument(input.typedOver) });
    return corpus.decision(save, vector, (result) => result, refusalForm);
  },
};

// One corpus, every runner: a file under packages/api-contract/journal/ that no runner here claims fails the suite.
test('the web claims every journal file', (t) => {
  const files = Contract.files('journal');
  const claims = (/** @type {string} */ file) => file === rulesFile || Object.hasOwn(handlers, file) || rails.includes(file)
    || talkRuns.some((entry) => entry.endsWith('/') ? file.startsWith(entry) : file === entry);
  assert.deepEqual(files.filter((file) => !claims(file)), []);
  assert.deepEqual(talkRuns.filter((entry) => !files.some((file) => entry.endsWith('/') ? file.startsWith(entry) : file === entry)), []);
  assert.deepEqual(Object.keys(handlers).filter((file) => !files.includes(file)), []);
  t.diagnostic(`journal corpus: ${files.length - rails.length} files claimed, ${rails.length} of the sync rails, ${1 + Object.keys(handlers).reduce((sum, file) => sum + Contract.vectors(file).length, 0)} comparisons here`);
});

test('the two-entity journal book equals the pinned bytes', () => RuleBookParity.check(JournalRules.book, rulesFile));
test('every journal rule has shared coverage and maps both refusal paths', () => RuleBookCheck.check(JournalRules.book, JournalRefusals, valuesFile, [actionsFile]));
test('journal declarations agree with the registry', () => {
  const vectors = Contract.vectors(valuesFile);
  for (const entity of JournalRules.book.entities) {
    const sample = vectors.find((vector) => vector.input.entity === entity.type);
    RegistryCheck.entity(entity, entity.isWritable && sample ? entity.decode(Fields.values(entity.type, sample.input.id, sample.input.fields)) : null, JournalRules.book);
  }
});

for (const [file, run] of Object.entries(handlers)) for (const vector of Contract.vectors(file)) {
  test(`${file} · ${vector.name}`, () => {
    const before = jcs(vector.input);
    assert.equal(jcs(run(vector)), jcs(vector.expect));
    assert.equal(jcs(vector.input), before, 'a pure decision preserves its input');
    const reversed = withRecordsReversed(vector.input);
    if (reversed.records?.confirmed) reversed.records.confirmed.reverse();
    assert.equal(jcs(run({ ...vector, input: reversed })), jcs(vector.expect), 'reversed records');
  });
}
