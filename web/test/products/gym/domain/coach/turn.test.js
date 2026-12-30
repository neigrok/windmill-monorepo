// @ts-check

import assert from 'node:assert/strict';
import test from 'node:test';
import { GymProduct } from '../../../../../../packages/api-contract/sync/reference/gym/product.js';
import { Fields, Id } from '../../../../../src/platform/domain-kit/entities.js';
import { Fault } from '../../../../../src/platform/domain-kit/values.js';
import { Instant } from '../../../../../src/platform/domain-kit/time.js';
import { registry } from '../../../../../src/products/gym/registry.js';
import { AbilityCall, CoachBook, CoachMessage, CoachMessageValue, CoachRules, CoachThread, CoachThreadValue, Conversation, Picture } from '../../../../../src/products/gym/domain/coach/conversation.js';
import { BeginRound, CoachPictureRow, coachRowsAtSignOut, DeleteConversation, EndTurn, EndTurnAtSignOut, FailTurn, ForgetUnclaimedPictures, InterruptStaleTurn, KeepPicture,
  Mark, OpenTurn, PictureCopy, RecoverMark, StreamTurnText, WithdrawTurn } from '../../../../../src/products/gym/domain/coach/turn.js';
import { RegistryCheck } from '../../../../platform/domain-kit/checks.js';
import { Harness } from '../../../../platform/domain-kit/harness.js';
import { DEFAULT_NOW } from '../../../../platform/domain-kit/vectors.js';

/** @typedef {import('../../../../../src/products/gym/domain/coach/turn.js').Turn} Turn */

/** @param {import('node:test').TestContext} t */
async function phones(t) {
  const a = await Harness.open({ registry, product: new GymProduct(), scope: CoachMessage.scope });
  const b = await a.device();
  t.after(() => a.close());
  return { a, b };
}

/** @param {Harness} phone @param {any} action */
async function committed(phone, action) {
  const outcome = await phone.runner.run(action);
  assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
  return /** @type {any} */ (outcome).result;
}

/** @param {Harness} phone @param {string} [prefix] */
const rows = (phone, prefix = '') => phone.runner.read(CoachMessage.scope, (read) => read.devices(prefix));

/** @param {Harness} phone @param {string} [question] @param {Picture[]} [pictures] @returns {Promise<Turn>} */
const open = (phone, question = 'How heavy today?', pictures = []) => committed(phone, new OpenTurn({ question, pictures }));

const picture = new CoachPictureRow('picture00000001', new PictureCopy('image/jpeg', 4032, 3024, 'AAAA'), new PictureCopy('image/jpeg', 1568, 1176, 'AAA='));
const callId = 'call00000000000000000a';

test('the thread and the message agree with the registry, and an unknown state reads as running', () => {
  const thread = new Id('thread00000001', CoachThread);
  RegistryCheck.entity(CoachThread, new CoachThreadValue(thread, 'How heavy today?'), CoachBook.book);
  RegistryCheck.entity(CoachMessage, new CoachMessageValue({ id: new Id('coach000000001', CoachMessage), threadId: thread, role: 'coach',
    replica: 'rp_00000000000000000000000000000001', text: 'Add 5 kg.', state: 'completed', truncated: false, receipt: AbilityCall.receipt([]),
    calls: [new AbilityCall({ callId: 'call-1', name: 'list_notes', input: {}, outcome: 'ok' })], pictures: [new Picture('picture00000001', 'image/png', true)],
    at: new Instant(DEFAULT_NOW) }), CoachBook.book);
  const later = CoachMessage.decode(Fields.values('message', 'coach000000001', { threadId: 'thread00000001', role: 'coach', at: 1, state: 'thinking' }));
  assert.equal(later.state, 'running');
  assert.deepEqual(later.calls, []);
});

test('a message whose calls or receipt do not read is drawn with its text and pictures alone, as if it held no calls', () => {
  const read = { sessions: [], sets: [], weeks: [] };
  const receipt = { read: { sets: 0, sessions: 0, weeks: 0 }, results: [] };
  const malformed = {
    'calls an object': { calls: { evil: true }, receipt },
    'calls of strings': { calls: ['x'], receipt },
    'a call with no outcome': { calls: [{ callId: 5 }], receipt },
    'a created id that is a number': { calls: [{ callId: 'a', name: 'nope', input: {}, outcome: 'weird', created: [{ t: 'zzz', id: 1 }], read }], receipt },
    'a call with no read': { calls: [{ callId: 'a', name: 'list_notes', outcome: 'ok', created: [] }], receipt },
    'a round of another shape': { calls: [{ round: 'short', callId: 'a', name: 'list_notes', outcome: 'ok', created: [], read }], receipt },
    'a receipt string': { calls: [], receipt: 'x' },
    'a receipt number': { calls: [], receipt: 7 },
    'a receipt with no read': { calls: [], receipt: {} },
    'a receipt whose results are no list': { calls: [], receipt: { read: receipt.read, results: 'x' } },
  };
  for (const [name, held] of Object.entries(malformed)) {
    const message = CoachMessage.decode(Fields.values('message', 'coach000000001', { threadId: 'thread00000001', role: 'coach', at: 1, state: 'completed',
      text: 'Add 5 kg.', pictures: [{ id: 'picture00000001', mediaType: 'image/png' }], ...held }));
    assert.deepEqual([message.text, message.state, message.pictures.length, message.calls, message.receipt, message.callsUnreadable],
      ['Add 5 kg.', 'completed', 1, [], null, true], name);
  }
  const call = { round: 'roundAAAAAAAAAAAAAAAAA', callId: 'toolu_1', name: 'list_notes', outcome: 'ok', created: [], read };
  const readable = CoachMessage.decode(Fields.values('message', 'coach000000001', { threadId: 'thread00000001', role: 'coach', at: 1, state: 'completed',
    text: 'Add 5 kg.', calls: [call], receipt: { ...receipt, truncated: true } }));
  assert.deepEqual([readable.calls.map((each) => each.json), readable.receipt, readable.callsUnreadable],
    [[{ ...call }], { ...receipt, truncated: true }, false]);
});

test('a conversation holding a message with calls this build cannot read still reads, whole', async (t) => {
  const { a } = await phones(t);
  const turn = await open(a);
  await committed(a, new EndTurn(turn.coach, 'completed', 'Add 5 kg.'));
  // A shape a later build writes, which a server that admits it hands this one: the reference server admits only the shapes
  // of coach-message.schema.json, so the message is written on this replica.
  await a.engine.commit(CoachMessage.scope, [{ op: 'create', t: 'message', id: 'coach000000002', f: { threadId: turn.thread.record, role: 'coach',
    at: DEFAULT_NOW + 1, text: 'hi', replica: 'rp_99999999999999999999999999999999', state: 'completed', truncated: false, calls: [{ callId: 5 }],
    receipt: 'x' } }]);
  const conversation = new Conversation(a.runner.read(CoachMessage.scope, (read) => read.repository(CoachMessage).children(turn.thread, 'threadId', 'drawn')));
  assert.deepEqual(conversation.messages.map((message) => [message.text, message.calls.length, message.receipt === null, message.callsUnreadable]),
    [['How heavy today?', 0, true, false], ['Add 5 kg.', 0, false, false], ['hi', 0, true, true]]);
});

test('a conversation a phone wrote reads back in the browser, in the order it was said', async (t) => {
  const { a, b } = await phones(t);
  // The bytes a phone's OpenTurn and EndTurn write (gym/domain/coach-conversation-actions.json), committed raw.
  await b.engine.commit(CoachMessage.scope, [
    { op: 'create', t: 'thread', id: 'thread00000001', f: { title: 'How heavy today?' } },
    { op: 'create', t: 'message', id: 'lifter00000001', f: { threadId: 'thread00000001', role: 'lifter', at: DEFAULT_NOW, text: 'How heavy today?' } },
    { op: 'create', t: 'message', id: 'coach000000001', f: { threadId: 'thread00000001', role: 'coach', at: DEFAULT_NOW, text: '',
      replica: 'rp_99999999999999999999999999999999', state: 'running', truncated: false, calls: [] } },
  ], { atomic: true });
  await b.engine.commit(CoachMessage.scope, [{ op: 'update', t: 'message', id: 'coach000000001', f: { state: 'completed', text: 'Add 5 kg.',
    truncated: false, receipt: { read: { sets: 0, sessions: 0, weeks: 0 }, results: [] } } }]);
  await a.sync();
  assert.deepEqual(a.drawn(CoachThread).map((thread) => ({ id: thread.id.record, ...thread.fields() })), [{ id: 'thread00000001', title: 'How heavy today?' }]);
  const conversation = new Conversation(a.runner.read(CoachMessage.scope, (read) => read.repository(CoachMessage).children(new Id('thread00000001', CoachThread), 'threadId', 'drawn')));
  assert.deepEqual(conversation.messages.map((message) => ({ id: message.id.record, ...message.fields() })), [
    { id: 'lifter00000001', threadId: 'thread00000001', role: 'lifter', at: DEFAULT_NOW, text: 'How heavy today?' },
    { id: 'coach000000001', threadId: 'thread00000001', role: 'coach', at: DEFAULT_NOW, text: 'Add 5 kg.', replica: 'rp_99999999999999999999999999999999',
      state: 'completed', truncated: false, receipt: { read: { sets: 0, sessions: 0, weeks: 0 }, results: [] }, calls: [] },
  ]);
  assert.deepEqual(conversation.history(new Id('coach000000002', CoachMessage)).map((message) => message.id.record), ['lifter00000001', 'coach000000001']);
});

test('a question is told the turns before it however they ended, but one the provider declined or one still running', () => {
  const thread = new Id('thread00000001', CoachThread);
  /** @param {number} number @param {string} question @param {string} answer @param {import('../../../../../src/products/gym/domain/coach/conversation.js').MessageState} state */
  const turn = (number, question, answer, state) => {
    const at = new Instant(DEFAULT_NOW + number);
    return [
      new CoachMessageValue({ id: new Id(`lifter0000000${number}`, CoachMessage), threadId: thread, role: 'lifter', text: question, at }),
      new CoachMessageValue({ id: new Id(`coach00000000${number}`, CoachMessage), threadId: thread, role: 'coach', text: answer, state, at }),
    ];
  };
  const conversation = new Conversation([
    ...turn(1, 'Big task?', 'Do it.', 'completed'),
    ...turn(2, 'Failed task?', 'Half', 'failed'),
    ...turn(3, 'Stopped task?', '', 'stopped'),
    ...turn(4, 'Interrupted task?', 'Lost', 'interrupted'),
    ...turn(5, 'Declined task?', 'No.', 'declined'),
    ...turn(6, 'Running task?', 'So far', 'running'),
    ...turn(7, 'Next task?', '', 'running'),
  ]);

  const told = conversation.history(new Id('coach000000007', CoachMessage));

  assert.deepEqual(told.map((message) => [message.text, message.isUnfinished]), [['Big task?', false], ['Do it.', false], ['Failed task?', false], ['Half', true],
    ['Stopped task?', false], ['', true], ['Interrupted task?', false], ['Lost', true]]);
});

test('a turn opens with its mark, its rounds name it, and its end clears the turn and the round in one write', async (t) => {
  const { a, b } = await phones(t);
  await committed(a, new KeepPicture(picture));
  const turn = await open(a, 'This one?', [new Picture(picture.id, 'image/jpeg', true)]);
  assert.deepEqual(rows(a, 'running'), { runningTurn: turn.coach.record });
  await committed(a, new BeginRound(turn.coach, callId, 0));
  await committed(a, new StreamTurnText(turn.coach, 'Add 5'));
  assert.deepEqual(rows(a, 'running'), { runningTurn: turn.coach.record, runningRound: { message: turn.coach.record, callId, bytesBefore: 0 } });
  const mark = a.runner.read(CoachMessage.scope, Mark.read);
  assert.deepEqual([mark.turnId, mark.callId, mark.textBytesBeforeRound], [turn.coach.record, callId, 0]);
  await a.sync();
  assert.deepEqual(rows(b), {}, 'the mark and the picture never leave the browser');
  assert.equal(b.drawn(CoachMessage).find((message) => message.id.equals(turn.coach))?.text, 'Add 5');

  await committed(a, new EndTurn(turn.coach, 'completed', 'Add 5 kg.'));
  assert.deepEqual(rows(a, 'running'), {});
  assert.deepEqual(rows(a, 'picture:'), { [CoachPictureRow.key(picture.id)]: picture.json });
  const refused = await a.runner.run(new BeginRound(turn.coach, callId, 9));
  assert.equal(refused.kind, 'refused');
  assert.equal(CoachPictureRow.decode(picture.id, picture.json)?.model.bytes, 2);
});

test('a round row naming another message counts as no round and the recovery clears it', async (t) => {
  const { a } = await phones(t);
  const first = await open(a);
  await committed(a, new BeginRound(first.coach, callId, 12));
  await committed(a, new EndTurn(first.coach, 'completed', 'Done.'));
  const second = await open(a, 'And tomorrow?');
  await a.engine.commit(CoachMessage.scope, [], { local: { runningRound: { message: first.coach.record, callId, bytesBefore: 12 } } });
  const stale = a.runner.read(CoachMessage.scope, Mark.read);
  assert.deepEqual([stale.turnId, stale.callId, stale.textBytesBeforeRound, stale.roundIsStale], [second.coach.record, null, 0, true]);
  const recovered = await committed(a, new RecoverMark());
  assert.deepEqual([recovered.turnId, recovered.callId], [second.coach.record, null]);
  assert.deepEqual(rows(a, 'running'), { runningTurn: second.coach.record });
  await a.engine.commit(CoachMessage.scope, [], { local: { runningRound: { message: second.coach.record, callId: 'short', bytesBefore: 0 } } });
  assert.equal(a.runner.read(CoachMessage.scope, Mark.read).callId, null, 'a malformed round is no round');
  assert.equal((await a.runner.run(new RecoverMark())).kind, 'committed');
  assert.equal((await a.runner.run(new RecoverMark())).kind, 'unchanged');
});

test('a writer goes on answering a turn another device marked interrupted, and its end stands', async (t) => {
  const { a, b } = await phones(t);
  const turn = await open(a);
  await a.sync();
  await committed(b, new EndTurn(turn.coach, 'interrupted'));
  assert.equal((await b.runner.run(new StreamTurnText(turn.coach, 'Not mine'))).kind, 'unchanged', 'another replica writes no text');
  await b.sync();
  await committed(a, new StreamTurnText(turn.coach, 'Add 5 kg.'));
  await committed(a, new EndTurn(turn.coach, 'completed'));
  await a.sync();
  for (const phone of [a, b]) {
    const message = phone.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
    assert.deepEqual([message?.state, message?.text], ['completed', 'Add 5 kg.']);
  }
});

test('an answer past its bound streams and ends cut at the bound between two characters, truncated from the first cut, in the state it would have ended in', async (t) => {
  const { a, b } = await phones(t);
  const turn = await open(a);
  const bound = 'a'.repeat(131_070);
  await committed(a, new StreamTurnText(turn.coach, `${bound}😀 and on`));
  const streamed = a.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
  assert.deepEqual([streamed?.text, streamed?.truncated], [bound, true], 'the emoji would end past the bound, so the cut falls before it, in the write that says so');
  assert.equal((await a.runner.run(new StreamTurnText(turn.coach, `${bound}😀 and on and on`))).kind, 'unchanged');
  await committed(a, new EndTurn(turn.coach, 'declined', `${bound}é and on`));
  assert.deepEqual(rows(a, 'running'), {});
  await a.sync();
  for (const phone of [a, b]) {
    const message = phone.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
    assert.deepEqual([message?.state, message?.text, message?.truncated], ['declined', `${bound}é`, true]);
  }
  assert.deepEqual(CoachRules.held(bound), { text: bound, truncated: false });
});

test('a turn whose end the store refuses ends failed alone, with its mark cleared, and stays as its writer ended it', async (t) => {
  const { a } = await phones(t);
  const turn = await open(a);
  await committed(a, new BeginRound(turn.coach, callId, 0));
  await committed(a, new StreamTurnText(turn.coach, 'Half'));
  // Calls within their bound whose created ids pass the receipt's.
  const created = Array.from({ length: 600 }, (_, index) => ({ t: 'exercise', id: `exercise-${String(index).padStart(6, '0')}` }));
  await a.engine.commit(CoachMessage.scope, [{ op: 'update', t: 'message', id: turn.coach.record,
    f: { calls: [{ callId: 'stuffed', name: 'create_exercise', outcome: 'ok', created, read: { sessions: [], sets: [], weeks: [] } }] } }]);
  const refused = await a.runner.run(new EndTurn(turn.coach, 'completed', 'Half and done.'));
  assert.deepEqual(refused.kind === 'refused' && /** @type {any} */ (refused.refusal).violation?.rule, 'message.receipt');
  await committed(a, new FailTurn(turn.coach));
  const message = a.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
  assert.deepEqual([message?.state, message?.text, message?.receipt], ['failed', 'Half', null]);
  assert.deepEqual(rows(a, 'running'), {});
  assert.equal((await a.runner.run(new FailTurn(turn.coach))).kind, 'unchanged');
  assert.equal((await a.runner.run(new EndTurn(turn.coach, 'completed'))).kind, 'unchanged', 'a writer\'s failed is final');
  const gone = await a.runner.run(new FailTurn(new Id('coach000000009', CoachMessage)));
  assert.deepEqual(gone.kind === 'refused' && /** @type {any} */ (gone.refusal).kind, 'gone');
});

test('a writer that ended its own turn interrupted writes no more text, rounds or calls on it', async (t) => {
  const { a } = await phones(t);
  const turn = await open(a);
  await committed(a, new StreamTurnText(turn.coach, 'Half'));
  await committed(a, new EndTurn(turn.coach, 'interrupted'));
  assert.equal((await a.runner.run(new StreamTurnText(turn.coach, 'Half and more'))).kind, 'unchanged');
  const round = await a.runner.run(new BeginRound(turn.coach, callId, 4));
  assert.equal(round.kind === 'refused' && /** @type {any} */ (round.refusal).refused?.code, 'message-final');
  const message = a.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
  assert.deepEqual([message?.state, message?.text], ['interrupted', 'Half']);
});

test('a turn no write has reached for thirty minutes by the server\'s clock is ended interrupted by another device, state alone', async (t) => {
  const { a, b } = await phones(t);
  const turn = await open(a);
  await committed(a, new StreamTurnText(turn.coach, 'Half'));
  await a.sync();
  const changedAt = /** @type {any} */ (b.runner.read(CoachMessage.scope, (read) => read.confirmed(CoachMessage, turn.coach))).ru;
  assert.equal(typeof changedAt, 'number');
  assert.equal((await b.runner.run(new InterruptStaleTurn(turn.coach, changedAt + 1_799_999))).kind, 'unchanged');
  assert.equal((await a.runner.run(new InterruptStaleTurn(turn.coach, changedAt + 1_800_000))).kind, 'unchanged', 'the writer\'s own mark names it');
  assert.equal(await committed(b, new InterruptStaleTurn(turn.coach, changedAt + 1_800_000)), true);
  await b.sync();
  for (const phone of [a, b]) {
    const message = phone.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
    assert.deepEqual([message?.state, message?.text], ['interrupted', 'Half']);
  }
});

test('a withdrawn turn and a deleted conversation take their messages, pictures and the whole mark', async (t) => {
  const { a } = await phones(t);
  await committed(a, new KeepPicture(picture));
  const withdrawn = await open(a, 'This one?', [new Picture(picture.id, 'image/jpeg', true)]);
  await committed(a, new BeginRound(withdrawn.coach, callId, 0));
  assert.deepEqual(await committed(a, new WithdrawTurn(withdrawn)), [picture.id]);
  assert.deepEqual(rows(a), {});
  assert.deepEqual([a.drawn(CoachThread), a.drawn(CoachMessage)], [[], []]);

  const turn = await open(a);
  await committed(a, new BeginRound(turn.coach, callId, 0));
  assert.deepEqual(await committed(a, new DeleteConversation(turn.thread)), []);
  assert.deepEqual(rows(a), {});
  assert.deepEqual([a.drawn(CoachThread), a.drawn(CoachMessage)], [[], []]);
  assert.equal((await a.runner.run(new DeleteConversation(turn.thread))).kind, 'unchanged');
});

test('a picture no message claims goes once the replica is caught up with its log', async (t) => {
  const { a } = await phones(t);
  await committed(a, new KeepPicture(picture));
  await committed(a, new KeepPicture(new CoachPictureRow('picture00000002', picture.original, picture.model)));
  await open(a, 'This one?', [new Picture('picture00000002', 'image/jpeg', true)]);
  await a.sync();
  await committed(a, new ForgetUnclaimedPictures());
  assert.deepEqual(Object.keys(rows(a, 'picture:')), ['picture:picture00000002']);
});

/** @param {Harness} phone */
async function persisted(phone) { return JSON.stringify((await phone.engine.store.read()).device.toJSON()); }

/** @param {Harness} phone */
const forgottenAtSignOut = (phone) => ({ gym: phone.runner.read(CoachMessage.scope, coachRowsAtSignOut) });

for (const choice of /** @type {const} */ (['keep', 'discard'])) {
  test(`after a sign-out with ${choice}, nothing of Coach is left in the browser's storage`, async (t) => {
    const { a } = await phones(t);
    await committed(a, new KeepPicture(picture));
    const turn = await open(a, 'How heavy today?', [new Picture(picture.id, 'image/jpeg', true)]);
    await committed(a, new BeginRound(turn.coach, callId, 0));
    await committed(a, new StreamTurnText(turn.coach, 'Add 5 kg.'));
    await a.sync();
    assert.match(await persisted(a), /runningRound/);
    assert.equal(await committed(a, new EndTurnAtSignOut()), true);
    await a.sync(); // the sign-out's flush sends the turn's end before the replica goes
    a.engine.online = false;
    await a.engine.beginSignOut();
    assert.deepEqual(forgottenAtSignOut(a), { gym: [CoachPictureRow.key(picture.id)] });
    assert.equal((await a.engine.finishSignOut({ choice, forgetDeviceRows: forgottenAtSignOut(a) })).complete, true);
    const stored = await persisted(a);
    for (const residue of ['runningTurn', 'runningRound', 'picture:', picture.model.data + '"', 'How heavy today?', 'Add 5 kg.', String(turn.coach.record)]) {
      assert.equal(stored.includes(residue), false, `${residue} stayed in the browser`);
    }
  });
}

test('a sign-out cancelled after its turn ended keeps every picture and the conversation', async (t) => {
  const { a } = await phones(t);
  await committed(a, new KeepPicture(picture));
  const turn = await open(a, 'What is this?', [new Picture(picture.id, 'image/jpeg', true)]);
  await committed(a, new EndTurn(turn.coach, 'completed', 'A rack.'));
  await a.sync();
  assert.equal((await a.runner.run(new EndTurnAtSignOut())).kind, 'unchanged', 'no turn runs to end');
  a.engine.online = false;
  await a.engine.beginSignOut();
  await a.engine.cancelSignOut();
  assert.deepEqual(Object.keys(rows(a, 'picture:')), [CoachPictureRow.key(picture.id)]);
});

test('a picture an unsent question names stays with the unsent work a Keep keeps', async (t) => {
  const { a } = await phones(t);
  await committed(a, new KeepPicture(picture));
  await committed(a, new KeepPicture(new CoachPictureRow('picture00000002', picture.original, picture.model)));
  a.engine.online = false;
  const turn = await open(a, 'This one?', [new Picture(picture.id, 'image/jpeg', true)]);
  assert.equal(await committed(a, new EndTurnAtSignOut()), true);
  assert.equal((await a.engine.beginSignOut()).unsent, 2, 'the question and the end its turn took at sign-out');
  assert.deepEqual(forgottenAtSignOut(a), { gym: ['picture:picture00000002'] });
  assert.equal((await a.engine.finishSignOut({ choice: 'keep', forgetDeviceRows: forgottenAtSignOut(a) })).complete, true);
  const stored = await persisted(a);
  assert.equal(stored.includes(CoachPictureRow.key(picture.id)), true);
  assert.equal(stored.includes('picture:picture00000002'), false);
  assert.equal(stored.includes('runningTurn'), false);
  assert.equal(stored.includes(String(turn.coach.record)), true, 'the unsent turn waits for the next sign-in');
});

test('signing out ends this replica\'s running turn interrupted in the write that clears its mark', async (t) => {
  const { a, b } = await phones(t);
  const turn = await open(a);
  await committed(a, new BeginRound(turn.coach, callId, 0));
  await committed(a, new StreamTurnText(turn.coach, 'Add 5'));
  assert.equal(await committed(a, new EndTurnAtSignOut()), true);
  assert.deepEqual(rows(a), {});
  const message = a.drawn(CoachMessage).find((each) => each.id.equals(turn.coach));
  assert.deepEqual([message?.state, message?.text, message?.receipt], ['interrupted', 'Add 5', AbilityCall.receipt([])]);
  await a.sync();
  assert.equal(b.drawn(CoachMessage).find((each) => each.id.equals(turn.coach))?.state, 'interrupted');
  assert.equal((await b.runner.run(new EndTurnAtSignOut())).kind, 'unchanged', 'another replica ends no turn it does not run');
});

test('a picture id the registry refuses never reaches a message or a row, and both copies keep their bounds', async (t) => {
  const { a } = await phones(t);
  const refused = await a.runner.run(new OpenTurn({ question: 'This one?', pictures: [new Picture('pic.ture0001', 'image/jpeg', true)] }));
  assert.equal(refused.kind, 'refused');
  assert.deepEqual(/** @type {any} */ (refused).refusal.violation.json, { rule: 'message.pictures.id', path: 'pictures.0.id', reason: 'custom', custom: 'notAnId' });
  const copy = picture.model;
  assert.throws(() => new KeepPicture(new CoachPictureRow('pic.ture0001', copy, copy)), Fault);
  assert.throws(() => new KeepPicture(new CoachPictureRow(picture.id, new PictureCopy('image/jpeg', 4097, 10, 'AAAA'), copy)), Fault);
  assert.throws(() => new KeepPicture(new CoachPictureRow(picture.id, new PictureCopy('image/jpeg', 10, 10, 'A'.repeat(4 * 1024 * 1024 * 5 / 3 + 8)), copy)), Fault);
  assert.throws(() => new KeepPicture(new CoachPictureRow(picture.id, copy, new PictureCopy('image/jpeg', 1569, 10, 'AAAA'))), Fault);
  new KeepPicture(new CoachPictureRow(picture.id, new PictureCopy('image/jpeg', 4096, 3072, 'AAAA'), copy));
});
