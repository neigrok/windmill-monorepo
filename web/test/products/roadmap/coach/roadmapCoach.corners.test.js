// The corners of a Roadmap Coach turn: a seat that leaves at each moment of it, two tabs at once, recovery in each ending,
// Undo, the gate and its caps, held and arriving roadmaps, what its records hold, the earlier conversation, a picture's
// row, and the access states. On a real browser engine against roadmap's reference server, with a played AI.

import assert from 'node:assert/strict';
import test from 'node:test';
import { browserLocks, called, coachOver, committed, done, labelOf, marks, messageOf, openRoom, sailing, settle, until, wait } from './coachRig.js';

const { lengthIn } = await import('../../../../../packages/api-contract/sync/reference/core/values.js');
const { Id } = await import('../../../../src/platform/domain-kit/entities.js');
const { CoachMessage, CoachProposal, CoachThread, CoachWriteFate, EndTurn, OpenTurn, WithdrawTurn } = await import('../../../../src/products/roadmap/domain/conversation.js');
const { ApplyProposal, ApplyingRow } = await import('../../../../src/products/roadmap/domain/apply.js');
const { CreateRoadmap } = await import('../../../../src/products/roadmap/domain/roadmaps.js');
const { ChangeStep } = await import('../../../../src/products/roadmap/domain/steps.js');
const { RoadmapScopes } = await import('../../../../src/products/roadmap/domain/roadmapRules.js');
const { BeginRound, DeleteConversation, ForgetRunningTurn, RecordWriteFate, StreamTurnText } = await import('../../../../src/products/roadmap/domain/turnRecords.js');
const { HostUnavailable } = await import('../../../../src/platform/agent/turn.js');
const { RoadmapTurn } = await import('../../../../src/products/roadmap/coach/turnHost.js');
const { ended, okAllowance, playedAi } = await import('../../../platform/agent/playedAi.js');

const EMPTY = { draft: '', turn: null, stopping: false, calling: null, refusal: null, fault: null, withdrawn: null, allowance: null, live: null, writes: [], askingFirst: false };
const pictureRows = (a) => a.runner.read(RoadmapScopes.account, (read) => Object.keys(read.devices('picture:')));
// The seat leaves with no hook run first, as a session ended elsewhere leaves it.
async function seatLeaves(a) {
  a.engine.online = false;
  await a.engine.beginSignOut();
  return a.engine.finishSignOut({ choice: 'keep' });
}
async function seatReturns(a) {
  a.engine.online = true;
  assert.equal((await a.engine.signIn('A')).complete, true);
}
const newSeat = (a, coach) => ({ messages: a.drawn(CoachMessage).length, threads: a.drawn(CoachThread).length, marks: marks(a), unsent: a.engine.device.activeReplica.entries().length,
  snapshot: coach.getSnapshot() });
const nothingThere = (a) => ({ messages: 0, threads: 0, marks: [], unsent: 0, snapshot: { ...EMPTY, seat: a.engine.activeBinding() } });

test('a seat that leaves between rounds: the call after it runs nothing, nothing lands under the new seat, and the turn is ended when its seat returns', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([async () => { await seatLeaves(a); return ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]); }],
    { result: async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]) });
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  coach.setDraft('Mark the dock done');
  const turn = await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await settle(coach);
  assert.deepEqual({ ...newSeat(a, coach), rounds: ai.requests.length }, { ...nothingThere(a), rounds: 1 });
  await seatReturns(a);
  const back = { state: messageOf(a, turn.coach).state, marks: marks(a).length, done: done(a, tree, steps.dock) };
  coach.start();
  await until(() => messageOf(a, turn.coach).state !== 'running', 'the turn ended');
  await settle(coach);
  assert.deepEqual({ back, state: messageOf(a, turn.coach).state, marks: marks(a), done: done(a, tree, steps.dock), reports: told.reports },
    { back: { state: 'running', marks: 1, done: false }, state: 'interrupted', marks: [], done: false, reports: [] });
});

test('a seat that leaves as an ability writes, and as the end is written: nothing lands under the new seat and no record is left running once the seat returns', async (t) => {
  for (const point of ['write', 'end']) {
    const { a, tree, steps } = await sailing(t);
    let leaving = null;
    const leave = () => { leaving = seatLeaves(a); };
    const ai = playedAi([
      async () => { if (point === 'write') leave(); return ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]); },
      async ({ onText }) => { await onText('Marked.'); if (point === 'end') leave(); return ended('completed', [{ text: 'Marked.' }]); },
    ], { result: async () => ended('tool_calls', []) });
    const { coach, told } = coachOver(a, ai);
    coach.enterRoom(await openRoom(t, a, tree));
    const turn = await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
    await settle(coach);
    await until(() => leaving !== null, 'the seat leaving');
    await leaving;
    await wait(30);
    await settle(coach);
    assert.deepEqual(newSeat(a, coach), nothingThere(a), point);
    await seatReturns(a);
    coach.start();
    await until(() => messageOf(a, turn.coach).state !== 'running', 'the turn ended');
    await settle(coach);
    assert.deepEqual({ marks: marks(a), reports: told.reports, ended: messageOf(a, turn.coach).state !== 'running' }, { marks: [], reports: [], ended: true }, point);
  }
});

test('a seat that leaves during recovery: the turn read back writes nothing under the new seat', async (t) => {
  const { a, tree } = await sailing(t);
  const left = committed(await a.runner.runAct(new OpenTurn({ about: { treeId: tree }, question: 'Where do I start?' })));
  committed(await a.runner.runAct(new BeginRound(new Id(left.coach, CoachMessage), { callId: 'call000000000000000009', text: '' })));
  const recovering = coachOver(a, playedAi([], { result: async ({ onText }) => { await seatLeaves(a); await onText('Read the wind.'); return ended('completed', [{ text: 'x' }]); } }));
  recovering.coach.start();
  await until(() => a.engine.device.activeReplica.meta.state !== 'bound', 'the seat leaving');
  await wait(30);
  await settle(recovering.coach);
  assert.deepEqual(newSeat(a, recovering.coach), nothingThere(a));

});

test('a question taken back as the seat leaves reaches no other seat\'s field', async (t) => {
  const allowance = { ...okAllowance, code: 'subject_exhausted', remaining: '0', resetsAt: 1_790_000_000_000 };
  for (const awaited of [true, false]) {
    const second = await sailing(t);
    let leaving = null;
    const ai = playedAi([async () => {
      leaving = seatLeaves(second.a);
      if (awaited) await leaving;
      return { failure: { source: 'text', code: 'subject_exhausted', status: 402, admission: 'none', allowance } };
    }]);
    const { coach } = coachOver(second.a, ai);
    coach.enterRoom(await openRoom(t, second.a, second.tree));
    coach.setDraft('A private question');
    await coach.send({ question: 'A private question', about: { treeId: second.tree } });
    await settle(coach);
    await leaving;
    await wait(30);
    await settle(coach);
    assert.deepEqual(newSeat(second.a, coach), nothingThere(second.a), `awaited ${awaited}`);
  }
});

test('two tabs asking at once in one conversation open one turn, a tab asking while the other recovers is busy, and a recovery never takes a fresh turn', async (t) => {
  const { a, tree } = await sailing(t);
  const locks = browserLocks();
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const said = (words, hold = null) => async ({ onText }) => { await onText(words); if (hold) await hold; return ended('completed', [{ text: words }]); };
  const first = coachOver(a, playedAi([said('One.'), said('Two.', answering)]), { runtime: locks.tab('A') });
  const second = coachOver(a, playedAi([said('Other.', answering)]), { runtime: locks.tab('B') });
  const room = await openRoom(t, a, tree);
  first.coach.enterRoom(room);
  second.coach.enterRoom(room);
  const opened = await first.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(first.coach);
  const [one, two] = await Promise.all([first.coach.send({ question: 'And then?', thread: opened.thread }), second.coach.send({ question: 'And after?', thread: opened.thread })]);
  const asked = [one, two].filter((turn) => turn !== null);
  const busy = [first, second].map(({ coach }) => coach.getSnapshot().refusal?.state ?? null).filter((state) => state !== null);
  assert.deepEqual({ asked: asked.length, busy, messages: a.drawn(CoachMessage).length, marks: marks(a).length }, { asked: 1, busy: ['busy'], messages: 4, marks: 1 });
  // A third tab starts Coach while that turn answers: its recovery finds the lock held and ends nothing.
  const third = coachOver(a, playedAi([], { result: async () => assert.fail('a turn another tab answers is not read back') }), { runtime: locks.tab('C') });
  third.coach.start();
  await wait(50);
  assert.deepEqual({ state: messageOf(a, asked[0].coach).state, marks: marks(a).length }, { state: 'running', marks: 1 });
  finish();
  await settle(first.coach);
  await settle(second.coach);
  assert.deepEqual({ state: messageOf(a, asked[0].coach).state, marks: marks(a), locks: locks.held() }, { state: 'completed', marks: [], locks: [] });

  // A turn a closed tab left is read back by one tab while another asks in its conversation: busy until it is settled.
  const left = committed(await a.runner.runAct(new OpenTurn({ thread: opened.thread, question: 'Left running' })));
  committed(await a.runner.runAct(new BeginRound(new Id(left.coach, CoachMessage), { callId: 'call000000000000000077', text: '' })));
  let read;
  const reading = new Promise((resolve) => { read = resolve; });
  const fourth = coachOver(a, playedAi([], { result: async ({ onText }) => { await reading; await onText('Back.'); return ended('completed', [{ text: 'Back.' }]); } }), { runtime: locks.tab('D') });
  const fifth = coachOver(a, playedAi([said('Next.')]), { runtime: locks.tab('E') });
  fifth.coach.enterRoom(room);
  fourth.coach.start();
  await until(() => fourth.coach.running !== null, 'the recovery');
  fifth.coach.start();
  const refused = await fifth.coach.send({ question: 'Now?', thread: opened.thread });
  assert.deepEqual({ refused, refusal: fifth.coach.getSnapshot().refusal, state: messageOf(a, new Id(left.coach, CoachMessage)).state }, { refused: null, refusal: { state: 'busy' }, state: 'running' });
  read();
  await settle(fourth.coach);
  const next = await fifth.coach.send({ question: 'Now?', thread: opened.thread });
  await settle(fifth.coach);
  assert.deepEqual({ recovered: messageOf(a, new Id(left.coach, CoachMessage)).state, next: messageOf(a, next.coach).text, marks: marks(a), locks: locks.held() },
    { recovered: 'completed', next: 'Next.', marks: [], locks: [] });
});

test('recovery: a mark naming an ended message or a message gone is let go; an answer that ends in calls, one the service lost and one that failed end interrupted, interrupted and failed; a truncated one completes truncated after the bytes before its round', async (t) => {
  const { a, tree } = await sailing(t);
  const left = async (question, round) => {
    const turn = committed(await a.runner.runAct(new OpenTurn({ about: { treeId: tree }, question })));
    if (round) committed(await a.runner.runAct(new BeginRound(new Id(turn.coach, CoachMessage), round)));
    return new Id(turn.coach, CoachMessage);
  };
  const calls = await left('calls', { callId: 'call00000000000000000a', text: '' });
  const lost = await left('lost', { callId: 'call00000000000000000b', text: '' });
  const failed = await left('failed', { callId: 'call00000000000000000c', text: '' });
  const cut = await left('cut', { callId: 'call00000000000000000d', text: 'Kept é. ' });
  const answers = {
    call00000000000000000a: async () => ended('tool_calls', [called('get_tree', { treeId: tree })]),
    call00000000000000000b: async () => ({ failure: { source: 'result', code: 'result_gone', status: 410, admission: 'admitted', allowance: null } }),
    call00000000000000000c: async () => ({ id: 3, event: 'failed', data: { code: 'provider_failed', allowance: null } }),
    call00000000000000000d: async ({ onText }) => { await onText('Cut sh'); return ended('truncated', [{ text: 'Cut sh' }]); },
  };
  // A mark whose message its writer ended elsewhere (the end and the mark's row in two writes), and one whose message is gone.
  const endedTurn = await left('ended', null);
  const goneTurn = await left('gone', null);
  const rows = a.engine.device.activeReplica.device.roadmap;
  const endedMark = rows[`runningTurn:${endedTurn.record}`];
  committed(await a.runner.runAct(new EndTurn(endedTurn, { state: 'completed', text: 'Ended.' })));
  await a.sync();
  const { coach, told } = coachOver(a, playedAi([], { result: (options) => answers[options.callId](options) }));
  await a.engine.write(null, (device) => { device.activeReplica.device.roadmap[`runningTurn:${endedTurn.record}`] = endedMark; device.activeReplica.device.roadmap['runningTurn:zzzzzzzzzzzzzzzz'] = { callId: null, bytesBefore: 0 }; });
  void goneTurn;
  coach.start();
  const state = (id) => messageOf(a, id).state;
  await until(() => [calls, lost, failed, cut, goneTurn].every((id) => state(id) !== 'running') && marks(a).length === 0, 'every left turn settled', 800);
  await settle(coach);
  const read = (id) => { const message = messageOf(a, id); return [message.state, message.text, message.truncated, message.refusal, message.calls, message.receipts]; };
  assert.deepEqual({ calls: read(calls), lost: read(lost), failed: read(failed), cut: read(cut), ended: read(endedTurn), unbegun: state(goneTurn), marks: marks(a), reports: told.reports }, {
    calls: ['interrupted', '', false, null, null, null], lost: ['interrupted', '', false, null, null, null], failed: ['failed', '', false, 'provider-failed', null, null],
    cut: ['completed', 'Kept é. Cut sh', true, null, null, null], ended: ['completed', 'Ended.', false, null, null, null], unbegun: 'interrupted', marks: [], reports: [] });
});

test('Undo of a direct write: asked twice at once it runs once and records one fate; skipped after a later write of the same field and unavailable once the room let the write go, it records none', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const rename = (label, id) => called('update_node', { treeId: tree, nodeId: steps.knot, label }, id);
  const ai = playedAi([
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' }, 'c1'), rename('Tie a cleat hitch', 'c2'), rename('Tie a reef knot', 'c3'),
      called('update_node', { treeId: tree, nodeId: steps.dock, subtasks: ['Check the wind'] }, 'c4')]),
    async () => ended('completed', [{ text: 'Done.' }]),
  ]);
  const { coach, told } = coachOver(a, ai);
  const room = await openRoom(t, a, tree);
  coach.enterRoom(room);
  const turn = await coach.send({ question: 'Mark the dock, rename the knot twice', about: { treeId: tree } });
  await settle(coach);
  const [mark, first, second, item] = coach.getSnapshot().writes;
  const settled = async (asked) => { let came; asked.then((value) => { came = value; }); for (let round = 0; round < 6 && came === undefined; round += 1) await a.sync(); return asked; };
  const twice = await settled(Promise.all([coach.undo(mark), coach.undo(mark)]));
  const earlier = await settled(coach.undo(first));
  room.session().forget(item.receipt.room);
  const letGo = await settled(coach.undo(item));
  const fates = () => a.drawn(CoachWriteFate).map((fate) => [fate.messageId.record, fate.receipt, fate.fate]);
  assert.deepEqual({ twice, earlier, letGo, done: done(a, tree, steps.dock), label: labelOf(a, tree, steps.knot), fates: fates(), offered: coach.getSnapshot().writes.length },
    { twice: ['undone', null], earlier: 'skipped', letGo: 'unavailable', done: false, label: 'Tie a reef knot', fates: [[turn.coach.record, 0, 'undone']], offered: 1 });
  assert.equal(await settled(coach.undo(second)), 'undone');
  assert.deepEqual({ label: labelOf(a, tree, steps.knot), fates: fates().length, undone: told.events.filter(([name]) => name === 'roadmap_coach_write_undone').map(([, props]) => props.outcome) },
    { label: 'Tie a cleat hitch', fates: 2, undone: ['undone', 'skipped', 'unavailable', 'undone'] });
  // A fate is the receipt's first: the same asked of the record again changes nothing, and a receipt the message never held is gone.
  const again = await a.runner.runAct(new RecordWriteFate(turn.coach, { receipt: 0, fate: 'refused', code: 'over-limit' }));
  const past = await a.runner.runAct(new RecordWriteFate(turn.coach, { receipt: 4, fate: 'undone' }));
  assert.deepEqual([again.kind, past.kind, fates().length], ['unchanged', 'refused', 2]);
});

test('an Undo asked after the seat left takes nothing back under the new seat and records no fate there', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]),
    async () => ended('completed', [{ text: 'Marked.' }]),
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await settle(coach);
  await a.sync();
  const [write] = coach.getSnapshot().writes;
  await seatLeaves(a);
  assert.deepEqual({ offered: coach.getSnapshot().writes, asked: await coach.undo(write), fates: a.drawn(CoachWriteFate).length, unsent: a.engine.device.activeReplica.entries().length },
    { offered: [], asked: null, fates: 0, unsent: 0 });
});

test('the gate: a write naming another roadmap, an unknown one, an input outside the schema, an ability not offered and a proposal about a roadmap not the person\'s write nothing, and the model reads each refusal with its sentence', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const row = committed(await a.runner.runAct(new CreateRoadmap('Learn to row', { steps: [{ key: 'oar', label: 'Hold an oar' }], links: [] })));
  for (const scope of [RoadmapScopes.tree(row.tree), RoadmapScopes.overlay(row.tree)]) a.observe(scope);
  await a.sync();
  const strange = 't_00000000000000ff';
  let results = null;
  const ai = playedAi([
    async () => ended('tool_calls', [
      called('update_node', { treeId: row.tree, nodeId: row.steps.oar, label: 'Row' }, 'c1'),
      called('set_progress', { treeId: row.tree, nodeId: row.steps.oar, status: 'complete' }, 'c2'),
      called('set_progress', { treeId: strange, nodeId: steps.dock, status: 'complete' }, 'c3'),
      called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete', force: true }, 'c4'),
      called('set_progress', { treeId: tree, nodeId: steps.dock }, 'c5'),
      called('get_nodes', { treeId: tree, nodeIds: [] }, 'c6'),
      called('list_trees', {}, 'c7'),
      called('delete_node', { treeId: tree, nodeId: steps.dock }, 'c8'),
      called('propose_roadmap_change', { treeId: strange, changes: [{ op: 'rename', nodeId: steps.dock, label: 'Cast off' }] }, 'c9'),
      called('propose_roadmap_change', { treeId: tree, changes: [{ op: 'rename', nodeId: steps.dock, label: 'Cast off', extra: 1 }] }, 'c10'),
      called('set_progress', null, 'c11'),
    ]),
    async ({ request }) => { results = request.messages.at(-1).results; return ended('completed', [{ text: 'Nothing changed.' }]); },
  ]);
  const { coach, told, profile } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Change everything', about: { treeId: tree } });
  await settle(coach);
  const read = results.map((result) => { const { code, message } = JSON.parse(result.content); return [result.id, result.isError, code, message === profile.words.refusals[code]]; });
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ read, written: { oar: labelOf(a, row.tree, row.steps.oar), rowed: done(a, row.tree, row.steps.oar), dock: done(a, tree, steps.dock), label: labelOf(a, tree, steps.dock),
    proposals: a.drawn(CoachProposal).length, receipts: answer.receipts, offered: coach.getSnapshot().writes.length }, state: answer.state, reports: told.reports }, {
    read: [['c1', true, 'out-of-scope', true], ['c2', true, 'out-of-scope', true], ['c3', true, 'unknown-roadmap', true], ['c4', true, 'invalid-input', true], ['c5', true, 'invalid-input', true],
      ['c6', true, 'invalid-input', true], ['c7', true, 'not-offered', true], ['c8', true, 'not-offered', true], ['c9', true, 'unknown-roadmap', true], ['c10', true, 'invalid-input', true],
      ['c11', true, 'invalid-input', true]],
    written: { oar: 'Hold an oar', rowed: false, dock: false, label: 'Leave the dock', proposals: 0, receipts: [], offered: 0 }, state: 'completed', reports: [] });
});

test('the caps: the thirteenth call and the seventh write of a turn are refused coach-turn-volume, and the turn keeps six receipts', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let results = null;
  const describe = (n) => called('update_node', { treeId: tree, nodeId: steps.dock, description: `Draft ${n}` }, `w${n}`);
  const ai = playedAi([
    async () => ended('tool_calls', [1, 2, 3, 4, 5, 6, 7].map(describe).concat([1, 2, 3, 4, 5, 6, 7].map((n) => called('get_progress', { treeId: tree }, `r${n}`)))),
    async ({ request }) => { results = request.messages.at(-1).results; return ended('completed', [{ text: 'Done.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Describe it seven times', about: { treeId: tree } });
  await settle(coach);
  const refused = results.filter((result) => result.isError).map((result) => [result.id, JSON.parse(result.content).code]);
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ refused, receipts: answer.receipts.length, offered: coach.getSnapshot().writes.map((write) => write.index), calls: answer.calls.length },
    { refused: [['w7', 'coach-turn-volume'], ['r7', 'coach-turn-volume']], receipts: 6, offered: [0, 1, 2, 3, 4, 5], calls: 15 });
  assert.deepEqual(answer.calls.filter((call) => call.outcome !== 'ok'), [{ ability: 'update_node', treeId: tree, outcome: 'coach-turn-volume' },
    { ability: 'get_progress', treeId: tree, outcome: 'coach-turn-volume' }], 'a call the gate refused is a fact of the turn too');
});

test('a step under the Board\'s held delete as the turn opens is in no context and no read, takes no write and no proposal', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let results = null;
  const ai = playedAi([
    async () => ended('tool_calls', [called('get_nodes', { treeId: tree, nodeIds: [steps.knot] }, 'c1'), called('find_nodes', { treeId: tree, query: 'bowline' }, 'c2'),
      called('update_node', { treeId: tree, nodeId: steps.knot, label: 'Tie a cleat hitch' }, 'c3'), called('set_progress', { treeId: tree, nodeId: steps.knot, status: 'complete' }, 'c4'),
      called('connect', { treeId: tree, nodeId: steps.knot, prerequisiteId: steps.dock }, 'c5'),
      called('propose_roadmap_change', { treeId: tree, changes: [{ op: 'rename', nodeId: steps.knot, label: 'Tie a cleat hitch' }] }, 'c6')]),
    async ({ request }) => { results = request.messages.at(-1).results; return ended('completed', [{ text: 'It is being deleted.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom({ ...await openRoom(t, a, tree), held: () => [steps.knot] });
  const turn = await coach.send({ question: 'Rename the knot', about: { treeId: tree } });
  await settle(coach);
  const context = JSON.parse(ai.requests[0].request.messages[0].parts[0].text.split('\n')[1]).steps.map((step) => step.label);
  const read = results.map((result) => (result.isError ? JSON.parse(result.content).code : JSON.parse(result.content).steps.length));
  assert.deepEqual({ context, read, label: labelOf(a, tree, steps.knot), done: done(a, tree, steps.knot), proposals: a.drawn(CoachProposal).length, receipts: messageOf(a, turn.coach).receipts },
    { context: ['Leave the dock', 'Sail with an instructor'], read: ['unknown-step', 0, 'roadmap-not-ready', 'roadmap-not-ready', 'roadmap-not-ready', 'roadmap-not-ready'],
      label: 'Tie a bowline', done: false, proposals: 0, receipts: [] });
});

test('a roadmap the device has not finished bringing: its row says so, and a read or a proposal about it is refused roadmap-unavailable', async (t) => {
  const { a, tree } = await sailing(t);
  const other = await a.device();
  await other.sync();
  const row = committed(await other.runner.runAct(new CreateRoadmap('Learn to row', { steps: [{ key: 'oar', label: 'Hold an oar' }], links: [] })));
  // The other device sends it, and this one pulls its list alone: the roadmap's own scope has not arrived.
  for (let pushes = 0; pushes < 20 && await other.senderStep(); pushes += 1);
  for (let pages = 0; pages < 20 && await a.pullerStep(); pages += 1);
  let results = null;
  const ai = playedAi([
    async () => ended('tool_calls', [called('list_trees', {}, 'c1'), called('get_tree', { treeId: row.tree }, 'c2'),
      called('propose_roadmap_change', { treeId: row.tree, changes: [{ op: 'rename', nodeId: row.steps.oar, label: 'Row' }] }, 'c3')]),
    async ({ request }) => { results = request.messages.at(-1).results; return ended('completed', [{ text: 'It is still arriving.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  await coach.send({ question: 'What is in my rowing roadmap?', about: { treeId: null } });
  await settle(coach);
  const rows = JSON.parse(results[0].content).trees.map((each) => [each.id === row.tree ? 'row' : each.id === tree ? 'sail' : 'other', each.title, each.counts?.total ?? null, each.frontier]);
  assert.deepEqual({ rows: rows.sort(), read: JSON.parse(results[1].content).code, propose: JSON.parse(results[2].content).code, proposals: a.drawn(CoachProposal).length },
    { rows: [['row', null, null, null], ['sail', 'Learn to sail', 3, ['Leave the dock', 'Tie a bowline']]], read: 'roadmap-unavailable', propose: 'roadmap-unavailable', proposals: 0 });
});

test('a turn\'s records hold facts alone: no word a call answered, no carry; and once ended its text, calls and receipts take no later write', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('update_node', { treeId: tree, nodeId: steps.dock, description: 'ZEBRA-SECRET in the description' }, 'c1')]),
    async ({ request }) => {
      assert.equal(request.messages.at(-2).carry, 'c', 'the working conversation keeps the carry');
      return ended('tool_calls', [called('get_nodes', { treeId: tree, nodeIds: [steps.dock], fields: ['description', 'label'] }, 'c2')]);
    },
    async ({ request, onText }) => {
      assert.ok(request.messages.at(-1).results[0].content.includes('ZEBRA-SECRET'), 'the model reads the description');
      await onText('It is described.');
      return ended('completed', [{ text: 'It is described. HIDDEN-PART' }]);
    },
  ]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Describe the dock', about: { treeId: tree } });
  await settle(coach);
  await a.sync();
  const hold = a.engine.observe(RoadmapScopes.account);
  const stored = JSON.stringify(hold.getSnapshot().drawn);
  hold.release();
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ secret: stored.includes('ZEBRA-SECRET'), carry: stored.includes('carry'), parts: stored.includes('HIDDEN-PART'), told: JSON.stringify(told).includes('ZEBRA'), text: answer.text,
    calls: answer.calls, receipts: answer.receipts }, { secret: false, carry: false, parts: false, told: false, text: 'It is described.',
    calls: [{ ability: 'context', treeId: tree, outcome: 'ok', steps: 3, done: 0 }, { ability: 'update_node', treeId: tree, outcome: 'ok' },
      { ability: 'get_nodes', treeId: tree, outcome: 'ok', steps: 1, nodeIds: [steps.dock], fields: ['description', 'label'] }],
    receipts: [{ ability: 'update_node', treeId: tree, nodeId: steps.dock, label: 'Leave the dock', change: 'changed', fields: ['description'] }] });
  const later = [
    await a.runner.runAct(new StreamTurnText(turn.coach, 'Rewritten')),
    await a.runner.runAct(new EndTurn(turn.coach, { state: 'failed', text: 'Rewritten', refusal: 'host-fault', calls: [], receipts: [] })),
    await a.runner.runAct(new BeginRound(turn.coach, { callId: 'call000000000000000099', text: 'Rewritten' })),
    await coach.host.records(a.engine.activeBinding()).act(new EndTurn(turn.coach, { state: 'interrupted' })),
  ].map((outcome) => outcome.kind);
  const after = messageOf(a, turn.coach);
  assert.deepEqual({ later, state: after.state, text: after.text, calls: after.calls, receipts: after.receipts, marks: marks(a) },
    { later: ['unchanged', 'unchanged', 'refused', 'unchanged'], state: 'completed', text: 'It is described.', calls: answer.calls, receipts: answer.receipts, marks: [] });
});

test('an end its record refuses ends the turn failed, its state alone with its mark cleared, told as its record holds it and reported once; the conversation takes the next question', async (t) => {
  const { a, tree } = await sailing(t);
  // Words that wait for the round's next second, so only the end carries the answer, past the 131,072 bytes a message holds.
  const ai = playedAi([
    async ({ onText }) => { await onText('x'.repeat(140_000)); return ended('completed', [{ text: 'x' }]); },
    async ({ onText }) => { await onText('Then tie a bowline.'); return ended('completed', [{ text: 'Then tie a bowline.' }]); },
  ]);
  const { coach, told } = coachOver(a, ai, { textEvery: 1_000 });
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Tell me everything', about: { treeId: tree } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ state: answer.state, text: answer.text, refusal: answer.refusal, calls: answer.calls, marks: marks(a), fault: coach.getSnapshot().fault,
    turns: told.events.filter(([name]) => name === 'roadmap_coach_turn').map(([, props]) => [props.state, props.code, props.answerBytes]),
    reports: told.reports.map(([kind, operation, , , tags]) => [kind, operation, tags]) }, {
    state: 'failed', text: '', refusal: null, calls: null, marks: [], fault: 'no-answer', turns: [['failed', 'host-fault', 0]],
    reports: [['TurnRecordRefused', 'roadmap-coach-turn', { failure_kind: 'refusal', code: 'invalid' }]] });
  const next = await coach.send({ question: 'And then?', thread: turn.thread });
  await settle(coach);
  assert.equal(messageOf(a, next.coach).state, 'completed');
});

test('an end the record refuses, and its failed after it, lets go of the turn: its mark clears for another device\'s sweep, reported once', async (t) => {
  const { a, tree } = await sailing(t);
  const opened = committed(await a.runner.runAct(new OpenTurn({ about: { treeId: tree }, question: 'Stuck?' })));
  const turn = { thread: new Id(opened.thread, CoachThread), person: new Id(opened.person, CoachMessage), coach: new Id(opened.coach, CoachMessage) };
  const { coach, told } = coachOver(a, playedAi([]));
  const lease = new RoadmapTurn({ turn, binding: a.engine.activeBinding() });
  const seated = coach.host.records.bind(coach.host);
  const ran = [];
  // Records that refuse every write of the turn but the mark's.
  coach.host.records = (binding) => {
    const records = seated(binding);
    return { read: (scope, body) => records.read(scope, body), act: async (action) => {
      ran.push(action.constructor.name);
      return action instanceof ForgetRunningTurn ? records.act(action) : { kind: 'refused', refusal: { kind: 'other', refused: { code: 'too-large' } } };
    } };
  };
  await assert.rejects(coach.host.end(lease, { state: 'completed', text: 'Done.', truncated: false, code: null }),
    (error) => error instanceof HostUnavailable && error.reason === 'let-go');
  assert.deepEqual({ ran, state: messageOf(a, turn.coach).state, marks: marks(a), reports: told.reports.map(([kind, operation, , , tags]) => [kind, operation, tags]) },
    { ran: ['EndTurn', 'FailTurn', 'ForgetRunningTurn'], state: 'running', marks: [],
      reports: [['TurnRecordRefused', 'roadmap-coach-turn', { failure_kind: 'refusal', code: 'too-large' }]] });
});

test('a text write a pause left that the record refuses is reported once, as the turn\'s refusal and never also as storage', async (t) => {
  const { a, tree } = await sailing(t);
  // Words past the 131,072 bytes a message holds, written by the round's next second while the round still runs.
  const ai = playedAi([async ({ onText }) => {
    await onText('x'.repeat(140_000));
    await wait(1_300);
    return ended('completed', [{ text: 'x' }]);
  }]);
  const { coach, told } = coachOver(a, ai, { textEvery: 1_000 });
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Tell me everything', about: { treeId: tree } });
  await settle(coach);
  assert.deepEqual({ state: messageOf(a, turn.coach).state, marks: marks(a), reports: told.reports.map(([kind, operation, , , tags]) => [kind, operation, tags]) },
    { state: 'failed', marks: [], reports: [['TurnRecordRefused', 'roadmap-coach-turn', { failure_kind: 'refusal', code: 'invalid' }]] });
});

test('a turn refused before its answer began whose taking back the record refuses stands, failed, its state alone with its mark cleared: its question stays in the conversation, its refusal is said, and it is reported once', async (t) => {
  const { a, tree } = await sailing(t);
  const allowance = { ...okAllowance, code: 'subject_exhausted', remaining: '0', resetsAt: 1_790_000_000_000 };
  const { coach, told } = coachOver(a, playedAi([async () => ({ failure: { source: 'text', code: 'subject_exhausted', status: 402, admission: 'none', allowance } })]));
  coach.enterRoom(await openRoom(t, a, tree));
  const seated = coach.host.records.bind(coach.host);
  coach.host.records = (binding) => {
    const records = seated(binding);
    const act = records.act.bind(records);
    records.act = (action) => (action instanceof WithdrawTurn ? Promise.resolve({ kind: 'refused', refusal: { kind: 'other', refused: { code: 'stale' } } }) : act(action));
    return records;
  };
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(coach);
  const { refusal, draft, withdrawn } = coach.getSnapshot();
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ person: messageOf(a, turn.person)?.text, state: answer.state, recorded: answer.refusal, marks: marks(a), refusal, draft, withdrawn,
    turns: told.events.filter(([name]) => name === 'roadmap_coach_turn').map(([, props]) => [props.state, props.code]),
    reports: told.reports.map(([kind, operation, , , tags]) => [kind, operation, tags]) }, {
    person: 'Where do I start?', state: 'failed', recorded: null, marks: [], refusal: { state: 'allowance', resetsAt: 1_790_000_000_000 }, draft: '', withdrawn: null,
    turns: [['failed', 'subject_exhausted']], reports: [['TurnRecordRefused', 'roadmap-coach-turn', { failure_kind: 'refusal', code: 'stale' }]] });
});

test('a turn whose opening throws after its records opened is taken back; where the record refuses that it stands, failed, its mark cleared, and the refusal is reported once, by the host, and never also as storage', async (t) => {
  const { a, tree } = await sailing(t);
  const { coach, told } = coachOver(a, playedAi([]));
  coach.enterRoom(await openRoom(t, a, tree));
  const broken = new TypeError('the roadmap could not be read');
  const open = coach.host.open.bind(coach.host);
  coach.host.open = async (input) => {
    coach.host.next.tools.context = () => { throw broken; };
    return open(input);
  };
  const seated = coach.host.records.bind(coach.host);
  coach.host.records = (binding) => {
    const records = seated(binding);
    const act = records.act.bind(records);
    records.act = (action) => (action instanceof WithdrawTurn ? Promise.resolve({ kind: 'refused', refusal: { kind: 'other', refused: { code: 'stale' } } }) : act(action));
    return records;
  };
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(coach);
  const { fault, draft, withdrawn } = coach.getSnapshot();
  assert.deepEqual({ person: messageOf(a, turn.person)?.text, state: messageOf(a, turn.coach).state, marks: marks(a), fault, draft, withdrawn,
    reports: told.reports.map(([kind, operation, , , tags]) => [kind, operation, tags]) }, {
    person: 'Where do I start?', state: 'failed', marks: [], fault: 'no-answer', draft: '', withdrawn: null,
    reports: [['TypeError', 'agent-host', { operation: 'agent-host' }], ['TurnRecordRefused', 'roadmap-coach-turn', { failure_kind: 'refusal', code: 'stale' }]] });
});

test('the earlier conversation a turn carries: its last 24 turns, oldest first, within 24,000 bytes, without the turn\'s own messages and without a turn taken back', async (t) => {
  const { a, tree } = await sailing(t);
  let thread = null;
  const turns = [];
  for (let n = 0; n < 30; n += 1) {
    const opened = committed(await a.runner.runAct(new OpenTurn(thread === null ? { about: { treeId: tree }, question: `Q${n}.` } : { thread, question: `Q${n}.` })));
    thread = new Id(opened.thread, CoachThread);
    const turn = { thread, person: new Id(opened.person, CoachMessage), coach: new Id(opened.coach, CoachMessage) };
    committed(await a.runner.runAct(new EndTurn(turn.coach, { state: 'completed', text: `A${n}.` })));
    turns.push(turn);
    await a.advance(1000);
  }
  const said = (words) => async ({ onText }) => { await onText(words); return ended('completed', [{ text: words }]); };
  const ai = playedAi([said('Now.'), said('Again.'), said('Big.')]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  await coach.send({ question: 'The question now', thread });
  await settle(coach);
  const history = (request) => request.request.messages[0].parts[0].text;
  const messagesIn = (text) => JSON.parse(text.slice(text.indexOf('\n') + 1));
  const people = (text) => messagesIn(text).filter((message) => message.speaker === 'person').map((message) => message.text.replace(/\.$/, ''));
  const last = (text, count) => messagesIn(text).slice(-count);
  assert.deepEqual({ people: people(history(ai.requests[0])), own: history(ai.requests[0]).includes('The question now'), last: last(history(ai.requests[0]), 1) },
    { people: Array.from({ length: 24 }, (_, n) => `Q${n + 6}`), own: false, last: [{ speaker: 'coach', text: 'A29.' }] });
  // A turn taken back leaves the conversation: the next turn's history holds neither of its messages.
  committed(await a.runner.runAct(new WithdrawTurn(turns[29])));
  await a.advance(1000);
  await coach.send({ question: 'Again', thread });
  await settle(coach);
  assert.deepEqual({ withdrawn: history(ai.requests[1]).includes('Q29.') || history(ai.requests[1]).includes('A29.'), turns: people(history(ai.requests[1])).length,
    carries: last(history(ai.requests[1]), 2) }, { withdrawn: false, turns: 24, carries: [{ speaker: 'person', text: 'The question now' }, { speaker: 'coach', text: 'Now.' }] });
  // Long answers: whole messages leave from the oldest until the block fits its bytes.
  let big = null;
  for (let n = 0; n < 8; n += 1) {
    await a.advance(1000);
    const opened = committed(await a.runner.runAct(new OpenTurn(big === null ? { about: { treeId: tree }, question: `Long${n}.` } : { thread: big, question: `Long${n}.` })));
    big = new Id(opened.thread, CoachThread);
    committed(await a.runner.runAct(new EndTurn(new Id(opened.coach, CoachMessage), { state: 'completed', text: `${n}${'é'.repeat(2500)}` })));
  }
  await a.advance(1000);
  await coach.send({ question: 'And the long one', thread: big });
  await settle(coach);
  const block = history(ai.requests[2]);
  assert.deepEqual({ within: lengthIn('bytes', block) <= 24_000, kept: people(block), whole: last(block, 1) },
    { within: true, kept: ['Long4', 'Long5', 'Long6', 'Long7'], whole: [{ speaker: 'coach', text: `7${'é'.repeat(2500)}` }] });
});

test('a picture\'s row is kept with the open and sent as the turn\'s picture alone; a turn taken back, a conversation deleted and a conversation deleted elsewhere each forget it', async (t) => {
  const { a, tree } = await sailing(t);
  const copy = { mediaType: 'image/jpeg', width: 4, height: 3, data: '/9j/4AAQ' };
  const picture = { original: copy, model: { ...copy, data: '/9j/4AAR' } };
  const said = (words) => async ({ onText }) => { await onText(words); return ended('completed', [{ text: words }]); };
  const ai = playedAi([said('A bowline.'), said('Yes.'), said('A cleat hitch.')]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const first = await coach.send({ question: 'What knot is this?', picture, about: { treeId: tree } });
  await settle(coach);
  await a.advance(1000);
  await coach.send({ question: 'Sure?', thread: first.thread });
  await settle(coach);
  const sent = ai.requests.map((request) => request.pictures.map((each) => [each.mediaType, [...each.bytes].join()]));
  const named = messageOf(a, first.person).pictures.map((each) => each.id);
  assert.deepEqual({ sent, rows: pictureRows(a), told: /9j|AAQ|AAR/.test(JSON.stringify(told)), inRequest: JSON.stringify(ai.requests.map((request) => request.request)).includes('/9j/') },
    { sent: [[['image/jpeg', '255,216,255,224,0,17']], []], rows: named.map((id) => `picture:${id}`), told: false, inRequest: false });

  // Taken back before it began: the row goes with the records.
  // Its own ids: the played runtime counts from one in every Coach, and a picture's id is the runtime's.
  let serial = 500;
  const ids = { now: () => 0, newId: () => `call${String(++serial).padStart(18, '0')}`, withLock: (id, options, body) => body(true) };
  const dropped = coachOver(a, { ...playedAi([]), connected: () => false }, { runtime: ids });
  dropped.coach.enterRoom(await openRoom(t, a, tree));
  await dropped.coach.send({ question: 'And this?', picture, about: { treeId: tree } });
  await settle(dropped.coach);
  assert.deepEqual({ rows: pictureRows(a).length, withdrawn: dropped.coach.getSnapshot().withdrawn.picture === picture }, { rows: 1, withdrawn: true });

  // Deleted here: the row goes at once, and the Undo brings back the conversation, not the photo.
  const deleted = await coach.deleteConversation(first.thread);
  const atOnce = pictureRows(a).length;
  assert.equal(await deleted.undo(), true);
  assert.deepEqual({ atOnce, afterUndo: pictureRows(a).length, back: a.drawn(CoachThread).length }, { atOnce: 0, afterUndo: 0, back: 1 });

  // Deleted on another device: the row no message names is swept as Coach starts.
  await a.advance(1000);
  const third = await coach.send({ question: 'And this one?', picture, about: { treeId: tree } });
  await settle(coach);
  await a.sync();
  const other = await a.device();
  await other.sync();
  committed(await other.runner.runAct(new DeleteConversation(new Id(third.thread.record, CoachThread))));
  await a.advance(10_000);
  await a.sync();
  const before = pictureRows(a).length;
  const fresh = coachOver(a, playedAi([]));
  fresh.coach.start();
  await until(() => pictureRows(a).length === 0, 'the sweep');
  assert.deepEqual({ before, gone: messageOf(a, third.person) === undefined, rows: pictureRows(a), reports: fresh.told.reports }, { before: 1, gone: true, rows: [], reports: [] });
});

test('the states the builder did not run: a truncated turn, the shared capacity used up, a server with no Coach, a build that may no longer ask, an allowance read as used up, and a round that fails mid-turn', async (t) => {
  const { a, tree } = await sailing(t);
  const room = await openRoom(t, a, tree);
  const ask = async (ai, options = {}) => {
    const made = coachOver(a, ai, options);
    made.coach.enterRoom(room);
    const turn = await made.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
    await settle(made.coach);
    return { ...made, turn };
  };
  const cut = await ask(playedAi([async ({ onText }) => { await onText('Read the w'); return ended('truncated', [{ text: 'Read the w' }]); }]));
  const answer = messageOf(a, cut.turn.coach);
  assert.deepEqual({ state: answer.state, truncated: answer.truncated, text: answer.text, told: cut.told.events.at(-1)[1].truncated, refusal: cut.coach.getSnapshot().refusal },
    { state: 'completed', truncated: true, text: 'Read the w', told: 'true', refusal: null });

  const before = a.drawn(CoachMessage).length;
  const allowance = { ...okAllowance, code: 'free_day_exhausted', budgetResetsAt: 1_790_000_000_000 };
  const full = await ask(playedAi([async () => ({ failure: { source: 'text', code: 'free_day_exhausted', status: 429, admission: 'none', allowance } }),
    async ({ onText }) => { await onText('Read the wind.'); return ended('completed', [{ text: 'x' }]); }]));
  const capacity = { refusal: full.coach.getSnapshot().refusal, draft: full.coach.getSnapshot().draft, messages: a.drawn(CoachMessage).length - before };
  const again = await full.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(full.coach);
  assert.deepEqual({ capacity, again: messageOf(a, again.coach).state, refusal: full.coach.getSnapshot().refusal },
    { capacity: { refusal: { state: 'capacity', period: 'day', resetsAt: 1_790_000_000_000 }, draft: 'Where do I start?', messages: 0 }, again: 'completed', refusal: null });

  for (const [failure, state, reason] of [[{ source: 'pass', code: null, status: 404, admission: 'none', allowance: null }, 'off', 'switchedOff'],
    [{ source: 'pass', code: 'client-update-required', status: 410, admission: 'none', allowance: null }, 'update', 'update']]) {
    const count = a.drawn(CoachMessage).length;
    // What the pass door answers an allowance read with: the same refusal while the state stands, then an open allowance.
    let door = { failure };
    const stands = await ask({ ...playedAi([async () => ({ failure }), async ({ onText }) => { await onText('Read the wind.'); return ended('completed', [{ text: 'x' }]); }]),
      allowance: async () => door });
    const next = await stands.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
    assert.deepEqual({ refusal: stands.coach.getSnapshot().refusal, next, messages: a.drawn(CoachMessage).length - count, draft: stands.coach.getSnapshot().draft,
      told: stands.told.events.filter(([name]) => name === 'roadmap_coach_ask_refused').map(([, props]) => props.reason), reports: stands.told.reports },
    { refusal: { state }, next: null, messages: 0, draft: 'Where do I start?', told: [reason, reason], reports: [] });
    door = okAllowance;
    const healed = await stands.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
    await settle(stands.coach);
    assert.deepEqual({ state: messageOf(a, healed.coach).state, refusal: stands.coach.getSnapshot().refusal }, { state: 'completed', refusal: null },
      'the seat\'s own refusal heals at the next question once the allowance reads open');
  }

  const used = { ...okAllowance, code: 'subject_exhausted', remaining: '0', resetsAt: 1_790_000_000_000 };
  const read = coachOver(a, playedAi([async ({ onText }) => { await onText('Read the wind.'); return ended('completed', [{ text: 'x' }]); }], { allowance: used }));
  read.coach.enterRoom(room);
  read.coach.start();
  await until(() => read.coach.getSnapshot().allowance !== null, 'the allowance');
  const said = read.coach.getSnapshot().refusal;
  const through = await read.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(read.coach);
  assert.deepEqual({ said, through: messageOf(a, through.coach).state }, { said: { state: 'allowance', resetsAt: 1_790_000_000_000 }, through: 'completed' });

  const broke = await ask(playedAi([async ({ onText }) => { await onText('Let me look. '); return ended('tool_calls', [called('get_progress', { treeId: tree })]); },
    async () => ({ id: 4, event: 'failed', data: { code: 'provider_failed', allowance: null } })]));
  const failed = messageOf(a, broke.turn.coach);
  assert.deepEqual({ state: failed.state, refusal: failed.refusal, text: failed.text, calls: failed.calls.length, snapshot: broke.coach.getSnapshot().refusal, draft: broke.coach.getSnapshot().draft },
    { state: 'failed', refusal: 'provider-failed', text: 'Let me look. ', calls: 2, snapshot: null, draft: '' });
});

test('an Apply\'s Undo on an account\'s copy answers once its server has settled it: a rename another device sent meanwhile stands, and the Undo took nothing back', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('propose_roadmap_change', { treeId: tree, changes: [{ op: 'rename', nodeId: steps.dock, label: 'Cast off' }] })]),
    async ({ onText }) => { await onText('Suggested.'); return ended('completed', [{ text: 'Suggested.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  await coach.send({ question: 'Rename the first step', about: { treeId: tree } });
  await settle(coach);
  const [proposal] = a.drawn(CoachProposal);
  const applied = await coach.records().act(new ApplyProposal(proposal.id));
  committed(applied);
  await a.sync();

  // Another device renames the step and sends it; this one has not pulled it when its Undo is asked.
  const b = await a.device();
  while (await b.pullerStep());
  committed(await b.runner.runAct(new ChangeStep(tree, steps.dock, { label: 'Push off' })));
  await b.senderStep();

  const asked = coach.records().undo(applied.receipt.undo);
  await until(() => a.engine.device.activeReplica.inverses.length > 0, 'the Undo\'s request');
  const drawn = labelOf(a, tree, steps.dock);
  await a.senderStep();
  const undone = await asked;
  await a.sync();
  assert.deepEqual({ drawn, undone: { kind: undone.kind, appliedCount: undone.appliedCount, skippedCount: undone.skippedCount }, label: labelOf(a, tree, steps.dock) },
    { drawn: 'Leave the dock', undone: { kind: 'settled', appliedCount: 0, skippedCount: 1 }, label: 'Push off' });
});

test('a row found applying is settled as the room mounts on a seat: its Apply landed in a tab that closed before it could say so, and the proposal reads applied', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('propose_roadmap_change', { treeId: tree, changes: [{ op: 'rename', nodeId: steps.dock, label: 'Cast off' }] })]),
    async ({ onText }) => { await onText('Suggested.'); return ended('completed', [{ text: 'Suggested.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  await coach.send({ question: 'Rename the first step', about: { treeId: tree } });
  await settle(coach);
  const [proposal] = a.drawn(CoachProposal);
  // The tab applies and closes before it settles the row.
  committed(await coach.records().act(new ApplyProposal(proposal.id)));
  const row = () => a.runner.read(RoadmapScopes.account, (read) => read.device(ApplyingRow.key(proposal.id)) !== null);
  const left = { state: a.drawn(CoachProposal)[0].state, row: row() };

  const { coach: next, told } = coachOver(a, playedAi([]));
  await next.settleApplying();
  assert.deepEqual({ left, settled: { state: a.drawn(CoachProposal)[0].state, row: row() }, label: labelOf(a, tree, steps.dock), reports: told.reports },
    { left: { state: 'pending', row: true }, settled: { state: 'applied', row: false }, label: 'Cast off', reports: [] });
});
