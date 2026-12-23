// What a Roadmap Coach turn does as the room, the seat and the browser's tabs move under it, and what it leaves on its
// record: each on a real browser engine against roadmap's reference server, with a played AI and Web Locks.

import assert from 'node:assert/strict';
import test from 'node:test';
import { browserLocks, called, coachOver, done, labelOf, marks, messageOf, openRoom, sailing, settle, until, wait } from './coachRig.js';
import { signIn } from '../../../platform/sync/signIn.js';

const { CoachMessage, CoachProposal, CoachThread, CoachWriteFate } = await import('../../../../src/products/roadmap/domain/conversation.js');
const { coachSignOutBegins } = await import('../../../../src/products/roadmap/coach/roadmapCoach.js');
const { receiptLine } = await import('../../../../src/products/roadmap/coach/receiptLine.js');
const { RoadmapScopes } = await import('../../../../src/products/roadmap/domain/roadmapRules.js');
const { turnsStillWritten } = await import('../../../../src/products/roadmap/domain/turnRecords.js');
const { ended, okAllowance, playedAi } = await import('../../../platform/agent/playedAi.js');

test('a step the Board puts under its held delete while a turn runs is neither read nor written by that turn (§6 rule 1, coach/README "The room hands itself over")', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let reenter = null;
  let results = null;
  const ai = playedAi([
    async () => {
      // The person deletes "Tie a bowline" on the Board while Coach answers: `boardHeld` changes, so the room's effect
      // takes the room back and hands it over again, as the README's `useEffect` does.
      reenter();
      return ended('tool_calls', [called('get_tree', { treeId: tree, fields: ['label'] }, 'c1'),
        called('update_node', { treeId: tree, nodeId: steps.knot, label: 'Tie a cleat hitch' }, 'c2')]);
    },
    async ({ request }) => { results = request.messages.at(-1).results; return ended('completed', [{ text: 'Done.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  const room = await openRoom(t, a, tree);
  let leave = coach.enterRoom(room);
  reenter = () => { leave(); leave = coach.enterRoom({ ...room, held: () => [steps.knot] }); };
  await coach.send({ question: 'Rename the knot step', about: { treeId: tree } });
  await settle(coach);
  const [read, write] = results;
  assert.deepEqual({ read: JSON.parse(read.content).steps?.map((step) => step.label), write: [write.isError, JSON.parse(write.content).code ?? null], label: labelOf(a, tree, steps.knot) },
    { read: ['Leave the dock', 'Sail with an instructor'], write: [true, 'roadmap-not-ready'], label: 'Tie a bowline' });
});

test('a change of anything the room handed over (the README\'s effect runs again) keeps the Undo of a write whose session still holds it', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]),
    async () => ended('completed', [{ text: 'Marked.' }]),
  ]);
  const { coach } = coachOver(a, ai);
  const room = await openRoom(t, a, tree);
  let leave = coach.enterRoom(room);
  await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await settle(coach);
  const offered = coach.getSnapshot().writes.length;
  // The person deletes another step on the Board inside the six seconds of the band: the same room, the same session.
  leave();
  leave = coach.enterRoom({ ...room, held: () => [steps.knot] });
  assert.deepEqual({ offered, after: coach.getSnapshot().writes.length, sessionStillHolds: room.session().kept.length, closed: room.session().closed },
    { offered: 1, after: 1, sessionStillHolds: 1, closed: false });
});

test('a turn about a roadmap is stopped once the room open on it has left: it keeps its words so far, runs no call after and leaves no Undo of a session that closed', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let leaveRoom = null;
  const ai = playedAi([
    async ({ onText }) => {
      await onText('Let me mark it. ');
      // The person leaves the roadmap while Coach answers: the room takes itself back and closes its reading and session.
      leaveRoom();
      return ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]);
    },
  ]);
  const { coach, told } = coachOver(a, ai);
  const room = await openRoom(t, a, tree);
  const leave = coach.enterRoom(room);
  const session = room.session();
  leaveRoom = () => { leave(); room.reading.close(); };
  const turn = await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ closed: session.closed, done: done(a, tree, steps.dock), offeredAfterLeaving: coach.getSnapshot().writes.length, heldByClosedSession: session.kept.length,
    state: answer.state, text: answer.text, calls: answer.calls.map((call) => call.ability), rounds: ai.requests.length, stopping: coach.getSnapshot().stopping,
    told: told.events.map(([name, props]) => [name, props?.state]) },
  { closed: true, done: false, offeredAfterLeaving: 0, heldByClosedSession: 0, state: 'stopped', text: 'Let me mark it. ', calls: ['context'], rounds: 1, stopping: false,
    told: [['roadmap_coach_turn', 'stopped']] });
});

test('a call the gate admitted writes nothing once the room has left: it is refused roadmap-not-ready in its own task, and a conversation about all roadmaps goes on with no room', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' }, 'c1'),
    called('propose_roadmap_change', { treeId: tree, changes: [{ op: 'rename', nodeId: steps.knot, label: 'Tie a cleat hitch' }] }, 'c2')])]);
  const { coach } = coachOver(a, ai);
  const room = await openRoom(t, a, tree);
  const leave = coach.enterRoom(room);
  // The room leaves in the very task the admitted call begins in, after every rule of the gate has passed it.
  const execute = coach.host.execute.bind(coach.host);
  const answered = [];
  coach.host.execute = async (lease, identity, call) => {
    leave();
    room.reading.close();
    const outcome = await execute(lease, identity, call);
    answered.push([call.id, outcome]);
    return outcome;
  };
  const turn = await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ answered, done: done(a, tree, steps.dock), proposals: a.drawn(CoachProposal).length, state: answer.state, receipts: answer.receipts,
    calls: answer.calls.slice(1), offered: coach.getSnapshot().writes.length },
  { answered: [['c1', { ok: false, code: 'roadmap-not-ready' }]], done: false, proposals: 0, state: 'stopped', receipts: [],
    calls: [{ ability: 'set_progress', treeId: tree, outcome: 'roadmap-not-ready' }], offered: 0 });

  const said = async ({ onText }) => { await onText('One roadmap.'); return ended('completed', [{ text: 'One roadmap.' }]); };
  const every = coachOver(a, playedAi([async () => ended('tool_calls', [called('list_trees', {})]), said]));
  const beneath = every.coach.enterRoom(await openRoom(t, a, tree));
  const asked = await every.coach.send({ question: 'What am I working on?', about: { treeId: null } });
  beneath();
  await settle(every.coach);
  assert.deepEqual({ state: messageOf(a, asked.coach).state, calls: messageOf(a, asked.coach).calls.map((call) => [call.ability, call.outcome]) },
    { state: 'completed', calls: [['context', 'ok'], ['list_trees', 'ok']] });
});

test('an Undo pressed while the turn still answers records its receipt\'s fate, so the receipt reads Undone (§6, §9)', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const ai = playedAi([
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]),
    async ({ onText }) => { await onText('Marked. '); await answering; await onText('Anything else?'); return ended('completed', [{ text: 'x' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await until(() => coach.getSnapshot().writes.length === 1, 'the write offered in the band');
  const [write] = coach.getSnapshot().writes;
  const asked = coach.undo(write);
  let outcome = null;
  asked.then((came) => { outcome = came; });
  for (let round = 0; round < 5 && outcome === null; round += 1) await a.sync();
  finish();
  await settle(coach);
  await asked;
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ outcome, done: done(a, tree, steps.dock), receipts: answer.receipts.length, state: answer.state,
    fates: a.drawn(CoachWriteFate).map((fate) => [fate.receipt, fate.fate]) },
  { outcome: 'undone', done: false, receipts: 1, state: 'completed', fates: [[0, 'undone']] });
});

test('a turn whose tab closed after another tab looked at it is read back by the tab that stays, and its conversation takes the next question (Coach engine §5 "The process ends")', async (t) => {
  const { a, tree } = await sailing(t);
  const locks = browserLocks();
  const never = new Promise(() => {});
  const first = coachOver(a, playedAi([async ({ onText }) => { await onText('Read '); await never; }]), { runtime: locks.tab('A') });
  const said = (words) => async ({ onText }) => { await onText(words); return ended('completed', [{ text: words }]); };
  const second = coachOver(a, playedAi([said('Then tie a bowline.')], { result: async ({ onText }) => { await onText('the wind.'); return ended('completed', [{ text: 'the wind.' }]); } }),
    { runtime: locks.tab('B') });
  const room = await openRoom(t, a, tree);
  first.coach.enterRoom(room);
  second.coach.enterRoom(room);
  const turn = await first.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await until(() => messageOf(a, turn.coach).text === 'Read ', 'the first words');
  // The other tab opens Coach while the first answers: it looks at the mark, finds the turn's lock held, and leaves it,
  // never showing the turn as its own.
  const shown = [];
  second.coach.listen(() => shown.push(second.coach.getSnapshot().turn));
  second.coach.start();
  await wait(50);
  await a.sync();
  const whileAnswering = { state: messageOf(a, turn.coach).state, marks: marks(a).length, shownAsItsOwn: shown.filter((running) => running !== null).length };
  // The first tab is closed mid-answer: the browser lets go of its locks.
  locks.kill('A');
  await wait(50);
  // Everything the staying tab does by itself afterwards: its settle, and its minute sweep with thirty-one minutes passed.
  await second.coach.settleLeft();
  const changedAt = a.runner.read(RoadmapScopes.account, (read) => read.confirmed(CoachMessage, turn.coach))?.ru ?? 0;
  a.engine.freshness = () => ({ syncLive: true, serverNow: changedAt + 1_860_000 });
  await second.coach.endStale();
  await settle(second.coach);
  const stillAnswering = a.runner.read(RoadmapScopes.account, turnsStillWritten).length;
  const next = await second.coach.send({ question: 'And then?', thread: turn.thread });
  await settle(second.coach);
  assert.deepEqual({ whileAnswering, locksHeld: locks.held(), state: messageOf(a, turn.coach).state, marks: marks(a).length, stillAnswering,
    next: next === null ? second.coach.getSnapshot().refusal : 'asked' },
  { whileAnswering: { state: 'running', marks: 1, shownAsItsOwn: 0 }, locksHeld: [], state: messageOf(a, turn.coach).state === 'running' ? 'ended' : messageOf(a, turn.coach).state,
    marks: 0, stillAnswering: 0, next: 'asked' });
});

test('a page loaded afresh reads back the turn a closed tab left, though another tab looked at it while it was answered', async (t) => {
  const { a, tree } = await sailing(t);
  const locks = browserLocks();
  const never = new Promise(() => {});
  const first = coachOver(a, playedAi([async ({ onText }) => { await onText('Read '); await never; }]), { runtime: locks.tab('A') });
  const result = async ({ onText }) => { await onText('Read the wind.'); return ended('completed', [{ text: 'Read the wind.' }]); };
  const second = coachOver(a, playedAi([], { result }), { runtime: locks.tab('B') });
  first.coach.enterRoom(await openRoom(t, a, tree));
  const turn = await first.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await until(() => messageOf(a, turn.coach).text === 'Read ', 'the first words');
  second.coach.start();
  await wait(50);
  locks.kill('A');
  const reloaded = coachOver(a, playedAi([], { result }), { runtime: locks.tab('C') });
  reloaded.coach.start();
  await until(() => messageOf(a, turn.coach).state !== 'running', 'the turn read back');
  await settle(reloaded.coach);
  assert.deepEqual({ state: messageOf(a, turn.coach).state, text: messageOf(a, turn.coach).text, marks: marks(a) }, { state: 'completed', text: 'Read the wind.', marks: [] });
});

test('the sign-in state goes once the person has signed in again to the account the browser is bound to (a lapse keeps the seat)', async (t) => {
  const { a, tree } = await sailing(t);
  const refused = { failure: { source: 'pass', code: 'unauthenticated', status: 401, admission: 'none', allowance: null } };
  const { coach } = coachOver(a, playedAi([async () => refused, async ({ onText }) => { await onText('Read the wind.'); return ended('completed', [{ text: 'x' }]); }]));
  coach.enterRoom(await openRoom(t, a, tree));
  const seat = a.engine.activeBinding();
  await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(coach);
  const lapsed = coach.getSnapshot().refusal;
  // The session is restored for the same account: the shell signs the engine in again, which changes no seat.
  assert.equal((await signIn(a.engine, 'A')).complete, true);
  await wait(20);
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(coach);
  assert.deepEqual({ lapsed, sameSeat: a.engine.activeBinding() === seat, asked: turn !== null, refusal: coach.getSnapshot().refusal },
    { lapsed: { state: 'sign-in' }, sameSeat: true, asked: true, refusal: null });
});

test('a blank question is the person\'s to fix: refused with no report to Sentry', async (t) => {
  const { a, tree } = await sailing(t);
  const { coach, told } = coachOver(a, playedAi([]));
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: '   ', about: { treeId: tree } });
  assert.deepEqual({ turn, fault: coach.getSnapshot().fault, reports: told.reports.map((report) => [report[0], report[1], report[4]]), messages: a.drawn(CoachMessage).length },
    { turn: null, fault: 'unsaved', reports: [], messages: 0 });
});

test('a receipt names the step by its label after the write (§9), for a rename and for a new step', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('update_node', { treeId: tree, nodeId: steps.knot, label: 'Tie a cleat hitch', subtasks: ['Buy rope'] }, 'c1'),
      called('create_node', { treeId: tree, label: 'Reef the main', prerequisites: [steps.dock] }, 'c2'),
      called('connect', { treeId: tree, nodeId: steps.knot, prerequisiteId: steps.dock }, 'c3')]),
    async () => ended('completed', [{ text: 'Done.' }]),
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Rename the knot, add a reef step', about: { treeId: tree } });
  await settle(coach);
  const receipts = messageOf(a, turn.coach).receipts.map(({ ability, label, change, fields, items, prerequisites }) => ({ ability, label, change, fields, items, prerequisites }));
  assert.deepEqual(receipts, [
    { ability: 'update_node', label: 'Tie a cleat hitch', change: 'changed', fields: ['label'], items: ['Buy rope'], prerequisites: undefined },
    { ability: 'create_node', label: 'Reef the main', change: 'created', fields: undefined, items: undefined, prerequisites: ['Leave the dock'] },
    { ability: 'connect', label: 'Tie a cleat hitch', change: 'linked', fields: undefined, items: undefined, prerequisites: ['Leave the dock'] },
  ]);
});

test('a question asked under one seat opens nothing under another: a send that waited for the browser\'s opening lock while the seat left is refused', async (t) => {
  const { a } = await sailing(t);
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const asked = [];
  const ai = playedAi([async (options) => { asked.push(options.request.messages[0].parts.at(-1).text); await options.onText('Here.'); return ended('completed', [{ text: 'Here.' }]); }]);
  // Another tab holds the opening lock (it opens or settles a turn of its own) while this one asks.
  const runtime = { now: () => 0, newId: (() => { let n = 0; return () => `call${String(++n).padStart(18, '0')}`; })(),
    withLock: async (name, options, body) => { if (name === 'roadmap.coach.opening') await gate; return body(true); } };
  const { coach } = coachOver(a, ai, { runtime });
  const seat = a.engine.activeBinding();
  const sending = coach.send({ question: 'A question the signed-in person asked', about: { treeId: null } });
  // The account signs out of this browser meanwhile.
  a.engine.online = false;
  await a.engine.beginSignOut();
  await a.engine.finishSignOut({ choice: 'keep' });
  const signedOut = a.engine.activeBinding();
  release();
  const turn = await sending;
  await settle(coach);
  const kept = a.drawn(CoachMessage).map((message) => [message.role, message.text]);
  assert.deepEqual({ moved: seat !== signedOut, anonymous: a.engine.device.activeReplica.meta.state, turn, kept, asked, threads: a.runner.read(RoadmapScopes.account, (read) => read.repository(CoachThread).all('drawn').map((thread) => thread.title)) },
    { moved: true, anonymous: 'anon', turn: null, kept: [], asked: [], threads: [] });
});

test('a tab whose turn another tab\'s sign-out ended writes nothing after: the call that follows ends its turn there, as its record stands', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const ai = playedAi([async () => { await gate; return ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]); }]);
  const first = coachOver(a, ai);
  const second = coachOver(a, playedAi([]));
  first.coach.enterRoom(await openRoom(t, a, tree));
  const turn = await first.coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await until(() => ai.requests.length === 1, 'the round asked');
  // The person signs out in the other tab: its begin ends every turn the device marks, this tab's among them.
  await coachSignOutBegins(a.engine, second.coach);
  const begun = { state: messageOf(a, turn.coach).state, marks: marks(a) };
  release();
  await settle(first.coach);
  const answer = messageOf(a, turn.coach);
  const wrote = done(a, tree, steps.dock);
  assert.deepEqual({ begun, wrote, state: answer.state, receipts: wrote ? answer.receipts?.length ?? 'none recorded' : 0, offered: first.coach.getSnapshot().writes.length },
    { begun: { state: 'interrupted', marks: [] }, wrote, state: 'interrupted', receipts: wrote ? 1 : 0, offered: wrote ? 1 : 0 });
});

test('a question asked under the seat that came is not refused busy for the turn of the seat that left', async (t) => {
  const { a, tree } = await sailing(t);
  let release;
  const gate = new Promise((resolve) => { release = resolve; });
  const said = (words) => async ({ onText }) => { await onText(words); return ended('completed', [{ text: words }]); };
  const ai = playedAi([async ({ onText }) => { await onText('Read '); await gate; return ended('completed', [{ text: 'x' }]); }, said('Here.')]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await until(() => messageOf(a, turn.coach).text === 'Read ', 'the answer begun');
  // The seat leaves, its hook run first: the turn is ended interrupted on its record, and the provider's stream is read on.
  await coach.seatWillChange();
  a.engine.online = false;
  await a.engine.beginSignOut();
  await a.engine.finishSignOut({ choice: 'keep' });
  await wait(30);
  coach.start();
  const next = await coach.send({ question: 'Hello?', about: { treeId: null } });
  const asked = { turn: next === null ? null : 'opened', refusal: coach.getSnapshot().refusal, fault: coach.getSnapshot().fault, stillRunningHere: coach.running !== null,
    told: told.events.filter(([name]) => name === 'roadmap_coach_ask_refused').map(([, props]) => props.reason), reports: told.reports.map((report) => [report[0], report[1], report[4]]) };
  release();
  await settle(coach);
  assert.deepEqual(asked, { turn: 'opened', refusal: null, fault: null, stillRunningHere: asked.stillRunningHere, told: [], reports: [] });
});

test('a proposal counts toward the write cap as every ability that is not a read does: after six direct writes a turn\'s proposal is refused coach-turn-volume, and the refusal is a fact of the turn (§8, §9)', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let results = null;
  const describe = (n) => called('update_node', { treeId: tree, nodeId: steps.dock, description: `Draft ${n}` }, `w${n}`);
  const ai = playedAi([
    async () => ended('tool_calls', [...[1, 2, 3, 4, 5, 6].map(describe),
      called('propose_roadmap_change', { treeId: tree, changes: [{ op: 'rename', nodeId: steps.knot, label: 'Tie a cleat hitch' }] }, 'p1')]),
    async ({ request }) => { results = request.messages.at(-1).results; return ended('completed', [{ text: 'Done.' }]); },
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Describe it six times and propose a rename', about: { treeId: tree } });
  await settle(coach);
  const proposal = results.at(-1);
  assert.deepEqual({ proposal: proposal.isError ? JSON.parse(proposal.content).code : 'minted', proposals: a.drawn(CoachProposal).length, last: messageOf(a, turn.coach).calls.at(-1) },
    { proposal: 'coach-turn-volume', proposals: 0, last: { ability: 'propose_roadmap_change', treeId: tree, outcome: 'coach-turn-volume' } });
});

test('a receipt\'s fields are the fields the write changed (§9), not every field the call sent', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('update_node', { treeId: tree, nodeId: steps.dock, label: 'Leave the dock', description: 'Cast off the lines.' })]),
    async () => ended('completed', [{ text: 'Described.' }]),
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Describe the dock step', about: { treeId: tree } });
  await settle(coach);
  const [receipt] = messageOf(a, turn.coach).receipts;
  assert.deepEqual({ label: receipt.label, fields: receipt.fields, line: receiptLine(receipt) }, { label: 'Leave the dock', fields: ['description'], line: receiptLine({ ...receipt, fields: ['description'] }) });
});

test('a tab that started Coach before another tab asked settles, at its minute\'s sweep, the turn that tab left by closing, and the conversation takes the next question', async (t) => {
  const { a, tree } = await sailing(t);
  const locks = browserLocks();
  const never = new Promise(() => {});
  const result = async ({ onText }) => { await onText('Read the wind.'); return ended('completed', [{ text: 'Read the wind.' }]); };
  const said = async ({ onText }) => { await onText('Then tie a bowline.'); return ended('completed', [{ text: 'Then tie a bowline.' }]); };
  const second = coachOver(a, playedAi([said], { result }), { runtime: locks.tab('B') });
  const room = await openRoom(t, a, tree);
  second.coach.enterRoom(room);
  second.coach.start();
  await wait(30);
  const first = coachOver(a, playedAi([async ({ onText }) => { await onText('Read '); await never; }]), { runtime: locks.tab('A') });
  first.coach.enterRoom(room);
  const turn = await first.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await until(() => messageOf(a, turn.coach).text === 'Read ', 'the first words');
  await a.sync();
  locks.kill('A');
  await wait(30);
  // All the staying tab does by itself: its minute sweep, here with thirty-one minutes of server time passed.
  const changedAt = a.runner.read(RoadmapScopes.account, (read) => read.confirmed(CoachMessage, turn.coach))?.ru ?? 0;
  a.engine.freshness = () => ({ syncLive: true, serverNow: changedAt + 1_860_000 });
  await second.coach.endStale();
  await settle(second.coach);
  // The pass that read the turn back goes on to the next mark and the pictures, under the opening lock, and lets it go.
  await until(() => locks.held().length === 0, 'the locks let go');
  const settled = { locksHeld: locks.held(), state: messageOf(a, turn.coach).state, text: messageOf(a, turn.coach).text, marks: marks(a).length };
  const next = await second.coach.send({ question: 'And then?', thread: turn.thread });
  await settle(second.coach);
  assert.deepEqual({ settled, next: next === null ? second.coach.getSnapshot().refusal : messageOf(a, next.coach).text },
    { settled: { locksHeld: [], state: 'completed', text: 'Read the wind.', marks: 0 }, next: 'Then tie a bowline.' });
});

test('a refusal just shown stays until the next question: the allowance read as Coach opens does not wipe it', async (t) => {
  const { a, tree } = await sailing(t);
  let answer;
  const reading = new Promise((resolve) => { answer = resolve; });
  const { coach } = coachOver(a, { ...playedAi([]), allowance: () => reading }, { online: () => false });
  coach.enterRoom(await openRoom(t, a, tree));
  coach.start();
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  const shown = coach.getSnapshot().refusal;
  answer(okAllowance);
  await wait(20);
  assert.deepEqual({ turn, shown, after: coach.getSnapshot().refusal }, { turn: null, shown: { state: 'offline' }, after: { state: 'offline' } });
});

