// @ts-check
// What a Coach turn reads of the person's records around its acts: the earlier conversation, the picture a device keeps,
// the turns a replica still writes, and the device rows a sign-out takes. On a real engine against roadmap's reference
// server.

import test from 'node:test';
import assert from 'node:assert/strict';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Id } from '../../../../src/platform/domain-kit/entities.js';
import { CoachMessage, CoachPicture, CoachPictureRow, CoachThread, CoachTurnBounds, Conversation, EndTurn, OpenTurn }
  from '../../../../src/products/roadmap/domain/conversation.js';
import { RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { BeginRound, RunningMark, coachRowsAtSignOut, turnsStillWritten } from '../../../../src/products/roadmap/domain/turnRecords.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { Contract } from '../../../platform/domain-kit/vectors.js';
import { roadmapRegistry } from './vectors.js';

/** @param {import('../../../../src/platform/domain-kit/acts.js').ActOutcome<any, any>} outcome */
function committed(outcome) {
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return outcome.result;
}

const phone = () => Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });

/** @param {{ thread: string, person: string, coach: string }} opened */
const turnOf = (opened) => ({ thread: new Id(opened.thread, CoachThread), person: new Id(opened.person, CoachMessage), coach: new Id(opened.coach, CoachMessage) });

test('the earlier conversation is the last 24 turns before the turn\'s own, oldest first', async () => {
  const a = await phone();
  try {
    /** @type {Id<any> | null} */
    let thread = null;
    const said = [];
    for (let index = 0; index < 26; index += 1) {
      const opened = committed(await a.runner.runAct(new OpenTurn(thread === null ? { about: { treeId: null }, question: `Question ${index}` } : { thread, question: `Question ${index}` })));
      const turn = turnOf(opened);
      thread = turn.thread;
      committed(await a.runner.runAct(new EndTurn(turn.coach, { state: index % 2 ? 'completed' : 'failed', text: `Answer ${index}` })));
      said.push(`Question ${index}`, `Answer ${index}`);
      await a.advance(1);
    }
    assert.ok(thread !== null);
    const asking = turnOf(committed(await a.runner.runAct(new OpenTurn({ thread, question: 'And now?' }))));
    const earlier = a.runner.read(RoadmapScopes.account, (read) => Conversation.read(read, asking.thread)?.earlier(asking).map((message) => message.text));
    assert.deepEqual(earlier, said.slice(-CoachTurnBounds.historyTurns * 2));
    assert.deepEqual({ turns: CoachTurnBounds.historyTurns, bytes: CoachTurnBounds.historyBytes }, { turns: 24, bytes: 24_000 });
  } finally {
    a.close();
  }
});

test('the earlier conversation holds every turn that ended, but one the provider declined', async () => {
  const a = await phone();
  try {
    const first = turnOf(committed(await a.runner.runAct(new OpenTurn({ about: { treeId: null }, question: 'Big task?' }))));
    const { thread } = first;
    committed(await a.runner.runAct(new EndTurn(first.coach, { state: 'completed', text: 'Do it.' })));
    for (const [question, state, text] of /** @type {const} */ ([['Failed task?', 'failed', 'Half'], ['Stopped task?', 'stopped', ''], ['Declined task?', 'declined', 'No.']])) {
      await a.advance(1);
      const turn = turnOf(committed(await a.runner.runAct(new OpenTurn({ thread, question }))));
      committed(await a.runner.runAct(new EndTurn(turn.coach, { state, text })));
    }
    await a.advance(1);
    const asking = turnOf(committed(await a.runner.runAct(new OpenTurn({ thread, question: 'Next task?' }))));

    const earlier = a.runner.read(RoadmapScopes.account, (read) => Conversation.read(read, thread)?.earlier(asking).map((message) => [message.text, message.isUnfinished]));

    assert.deepEqual(earlier, [['Big task?', false], ['Do it.', false], ['Failed task?', false], ['Half', true], ['Stopped task?', false], ['', true]]);
  } finally {
    a.close();
  }
});

test('a picture\'s row is the shape a turn\'s opening keeps, its original and the model\'s copy within gym\'s bounds, and a row in any other shape is no picture', () => {
  const kept = /** @type {any[]} */ (Contract.json('roadmap/domain/conversation-actions.json'))
    .find((/** @type {any} */ scene) => scene.name.startsWith('a picture this device keeps is written in its row')).input.input.kept.picture1;
  const original = { mediaType: 'image/png', width: 4, height: 3, data: 'iVBORw0KGgo=' };
  const model = { mediaType: 'image/jpeg', width: 4, height: 3, data: '/9j/4AAQ' };
  const row = CoachPictureRow.of('picture1', original, model);
  assert.deepEqual({ json: row.json, picture: row.picture, read: CoachPictureRow.decode('picture1', kept) },
    { json: kept, picture: new CoachPicture('picture1', 'image/png', true), read: row });
  assert.deepEqual([CoachPictureRow.bytes('iVBORw0KGgo='), CoachPictureRow.bytes('/9j/4AAQ'), CoachPictureRow.bytes('')], [8, 6, 0]);
  assert.deepEqual([null, 'photo', [], { ...kept, model: 7 }, { ...kept, original: 'not base64!' }, { ...kept, width: 1.5 }].map((value) => CoachPictureRow.decode('picture1', value)),
    [null, null, null, null, null, null]);
  const megabyte = 'A'.repeat((1024 * 1024 * 4) / 3 + 4);
  assert.throws(() => CoachPictureRow.of('picture1', { ...original, width: CoachTurnBounds.pictureEdge + 1 }, model), /keeps its original within its bounds/);
  assert.throws(() => CoachPictureRow.of('picture1', { ...original, data: megabyte.repeat(5) }, model), /keeps its original within its bounds/);
  assert.throws(() => CoachPictureRow.of('picture1', original, { ...model, height: CoachTurnBounds.modelPictureEdge + 1 }), /sends its model copy within its bounds/);
  assert.throws(() => CoachPictureRow.of('picture1', original, { ...model, data: megabyte }), /sends its model copy within its bounds/);
  assert.deepEqual({ edge: CoachTurnBounds.pictureEdge, bytes: CoachTurnBounds.pictureBytes, modelEdge: CoachTurnBounds.modelPictureEdge, modelBytes: CoachTurnBounds.modelPictureBytes },
    { edge: 4096, bytes: 5 * 1024 * 1024, modelEdge: 1568, modelBytes: 1024 * 1024 });
});

test('the turns a replica still writes are those it marks whose writer has not ended them, each with its round, and an ended or withdrawn turn is none', async () => {
  const a = await phone();
  try {
    const first = turnOf(committed(await a.runner.runAct(new OpenTurn({ about: { treeId: null }, question: 'Where do I start?' }))));
    const second = turnOf(committed(await a.runner.runAct(new OpenTurn({ about: { treeId: null }, question: 'And then?' }))));
    committed(await a.runner.runAct(new BeginRound(second.coach, { callId: 'call000000000000000001', text: '' })));
    const read = () => a.runner.read(RoadmapScopes.account, (reader) => ({
      marks: RunningMark.all(reader).map((mark) => mark.json),
      written: turnsStillWritten(reader).map(({ mark, message }) => [mark.message.json, message.threadId.json, message.state]),
    }));
    const [one, two] = [first, second].sort((x, y) => Id.compare(x.coach, y.coach));
    const round = (/** @type {typeof first} */ turn) => (turn === second ? { callId: 'call000000000000000001', bytesBefore: 0 } : { callId: null, bytesBefore: 0 });
    assert.deepEqual(read(), {
      marks: [one, two].map((turn) => ({ message: turn?.coach.json, ...round(/** @type {typeof first} */ (turn)) })),
      written: [one, two].map((turn) => [turn?.coach.json, turn?.thread.json, 'running']),
    });
    committed(await a.runner.runAct(new EndTurn(first.coach, { state: 'completed', text: 'Read the wind.' })));
    assert.deepEqual(read(), { marks: [{ message: second.coach.json, ...round(second) }], written: [[second.coach.json, second.thread.json, 'running']] });
  } finally {
    a.close();
  }
});

test('a sign-out takes every turn\'s mark and every picture but those a question the server has not taken names', async () => {
  const a = await phone();
  try {
    const row = (/** @type {string} */ id) => CoachPictureRow.of(id, { mediaType: 'image/jpeg', width: 4, height: 3, data: '/9j/4AAQ' }, { width: 4, height: 3, data: '/9j/4AAQ' });
    const sent = row('picture0001');
    const first = turnOf(committed(await a.runner.runAct(new OpenTurn({ about: { treeId: null }, question: 'What is this knot?', pictures: [sent.picture],
      kept: { [sent.id]: sent.json } }))));
    committed(await a.runner.runAct(new EndTurn(first.coach, { state: 'completed', text: 'A bowline.' })));
    await a.sync();
    const unsent = row('picture0002');
    const second = turnOf(committed(await a.runner.runAct(new OpenTurn({ thread: first.thread, question: 'And this one?', pictures: [unsent.picture],
      kept: { [unsent.id]: unsent.json } }))));
    assert.deepEqual(a.runner.read(RoadmapScopes.account, coachRowsAtSignOut), [CoachPicture.rowKey(sent.id), `runningTurn:${second.coach.record}`]);
    assert.deepEqual(a.runner.read(RoadmapScopes.account, (read) => [sent, unsent].map(({ id }) => CoachPictureRow.decode(id, read.device(CoachPicture.rowKey(id))))),
      [sent, unsent]);
  } finally {
    a.close();
  }
});
