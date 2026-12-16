import assert from 'node:assert/strict';
import test from 'node:test';
import { jcs } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { AiServiceAnswers, Answer, Ask, DeviceCopy } from '../../../src/platform/ai-services/answers.js';
import { Contract } from '../domain-kit/vectors.js';

const writeJSON = (write) => ({ feature: write.feature, ...write.answer.toJSON() });
const writeOf = (json) => ({ feature: json.feature, answer: new Answer(json.answer, json.answeredAt) });

const handlers = {
  'ai-services/answering.json': ({ device, account, feature, answer, at }) => {
    const { copy, write } = DeviceCopy.fromJSON(device).answered(feature, answer, at, account);
    return { device: copy.toJSON(), write: write === null ? null : writeJSON(write) };
  },
  'ai-services/sign-in-merge.json': ({ device, account }) => {
    const { copy, writes } = DeviceCopy.fromJSON(device).merged(account.id, AiServiceAnswers.fromJSON(account.answers));
    return { device: copy.toJSON(), writes: writes.map(writeJSON) };
  },
  'ai-services/put-replies.json': ({ device, account, written, reply }) => ({
    device: DeviceCopy.fromJSON(device).adopted(account, writeOf(written), AiServiceAnswers.fromJSON(reply)).toJSON(),
  }),
  'ai-services/asks.json': ({ answers, use }) => ({ ask: AiServiceAnswers.fromJSON(answers).asksAt(use)?.toJSON() ?? null }),
  'ai-services/choices.json': ({ ask, choice }) => {
    try { return { answer: new Ask(ask.feature, ask.kind).answerFor(choice) }; }
    catch (error) {
      if (error instanceof RangeError) return { error: true };
      throw error;
    }
  },
  'ai-services/settings.json': ({ answers }) => ({ switches: AiServiceAnswers.fromJSON(answers).switches() }),
};

// One corpus, every client: a file under packages/api-contract/ai-services/ no handler here claims fails the suite.
test('the web claims every ai-services file', () => {
  const files = Contract.files('ai-services');

  assert.deepEqual(files, Object.keys(handlers).sort());
});

for (const [file, run] of Object.entries(handlers)) for (const vector of Contract.vectors(file)) {
  test(`${file} · ${vector.name}`, () => {
    const before = jcs(vector.input);

    assert.equal(jcs(run(vector.input)), jcs(vector.expect));
    assert.equal(jcs(vector.input), before, 'a pure rule leaves its input as it was');
  });
}
