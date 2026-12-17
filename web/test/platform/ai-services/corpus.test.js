import assert from 'node:assert/strict';
import test from 'node:test';
import { jcs } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { AiServicesIn, AnswerOut } from '../../../src/platform/ai-services/accountDoor.js';
import { StoredCopyIn, StoredCopyOut } from '../../../src/platform/ai-services/aiServices.js';
import { Answer, Ask } from '../../../src/platform/ai-services/answers.js';
import { Contract } from '../domain-kit/vectors.js';

const writeOut = (write) => ({ feature: write.feature, ...new AnswerOut(write.answer) });
const writeIn = (json) => ({ feature: json.feature, answer: new Answer(json.answer, json.answeredAt) });
const deviceIn = (json) => new StoredCopyIn(json).copy;
const deviceOut = (copy) => ({ ...new StoredCopyOut(copy) });
const answersIn = (json) => new AiServicesIn(json).answers;

const handlers = {
  'ai-services/answering.json': ({ device, account, feature, answer, at }) => {
    const { copy, write, dropped } = deviceIn(device).answered(feature, answer, at, account);
    return { device: deviceOut(copy), write: write === null ? null : writeOut(write), dropped };
  },
  'ai-services/sign-in-merge.json': ({ device, account }) => {
    const { copy, writes, dropped } = deviceIn(device).merged(account.id, account.answers === null ? null : answersIn(account.answers));
    return { device: deviceOut(copy), writes: writes.map(writeOut), dropped };
  },
  'ai-services/put-replies.json': ({ device, account, written, reply }) => ({
    device: deviceOut(deviceIn(device).adopted(account, writeIn(written), answersIn(reply))),
  }),
  'ai-services/asks.json': ({ answers, use }) => {
    const ask = answersIn(answers).asksAt(use);
    return { ask: ask === null ? null : { feature: ask.feature, kind: ask.kind } };
  },
  'ai-services/choices.json': ({ ask, choice }) => {
    const raised = new Ask(ask.feature, ask.kind);
    return raised.offers(choice) ? { answer: raised.answerFor(choice) } : { error: true };
  },
  'ai-services/settings.json': ({ answers }) => ({ switches: answersIn(answers).switches() }),
};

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
