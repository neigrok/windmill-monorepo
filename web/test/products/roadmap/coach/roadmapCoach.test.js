// Roadmap Coach's turn in the browser, whole: the page's Coach over a real browser engine and roadmap's reference server,
// each turn run by the platform's `TurnRunner` with a played AI service, through the room's own doors.

import assert from 'node:assert/strict';
import test from 'node:test';
import { called, coachOver, committed, done, messageOf, openRoom, sailing, settle, until } from './coachRig.js';

const { Installation, installationOf } = await import('../../../../src/platform/ai/installation.js');
const { AiServices } = await import('../../../../src/platform/ai-services/aiServices.js');
const { Id } = await import('../../../../src/platform/domain-kit/entities.js');
const { API_BASE } = await import('../../../../src/shell/apiBase.js');
const { coachRowsToForget, coachSeatWillChange, coachSignOutBegins, roadmapCoachOf } = await import('../../../../src/products/roadmap/coach/roadmapCoach.js');
const { RoadmapTurn } = await import('../../../../src/products/roadmap/coach/turnHost.js');
const { CoachMessage, CoachProposal, CoachThread, CoachWriteFate, Conversation, OpenTurn } = await import('../../../../src/products/roadmap/domain/conversation.js');
const { CreateRoadmap } = await import('../../../../src/products/roadmap/domain/roadmaps.js');
const { RoadmapScopes } = await import('../../../../src/products/roadmap/domain/roadmapRules.js');
const { BeginRound } = await import('../../../../src/products/roadmap/domain/turnRecords.js');
const { HeldRoadmap, ReplicaRoadmap } = await import('../../../../src/products/roadmap/room/ReplicaRoadmap.js');
const { ended, okAllowance, playedAi } = await import('../../../platform/agent/playedAi.js');
const { roadmapRegistry } = await import('../domain/vectors.js');

const offered = (request) => request.tools.map((tool) => tool.name);
const READS = ['get_tree', 'get_nodes', 'find_nodes', 'get_progress', 'get_diagnostics'];
const WRITES = ['set_progress', 'update_node', 'create_node', 'connect'];

test('a turn starts with the earlier conversation, one line of setting and the question, and nothing of the roadmap; Coach reads what it needs, and the answer keeps the facts of what it read', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const started = [];
  const ai = playedAi([
    async ({ request }) => { started.push(structuredClone(request.messages)); return ended('tool_calls', [called('get_tree', { treeId: tree })]); },
    async ({ request, onText }) => {
      const [{ content, isError }] = request.messages.at(-1).results;
      assert.deepEqual({ isError, steps: JSON.parse(content).steps.map((step) => [step.label, step.state]) },
        { isError: false, steps: [['Leave the dock', 'available'], ['Tie a bowline', 'available'], ['Sail with an instructor', 'locked']] });
      await onText('Read ');
      await onText('the wind.');
      return ended('completed', [{ text: 'Read the wind.' }]);
    },
    async ({ request, onText }) => {
      started.push(structuredClone(request.messages));
      await onText('Then tie a bowline.');
      return ended('completed', [{ text: 'Then tie a bowline.' }]);
    },
  ]);
  const { coach, told, profile } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  coach.setDraft('Where do I start?');
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree, stepId: steps.dock } });
  assert.deepEqual({ running: coach.getSnapshot().turn, draft: coach.getSnapshot().draft }, { running: turn, draft: '' });
  await settle(coach);
  await a.advance(1000);
  const second = await coach.send({ question: 'And then?', thread: turn.thread });
  await settle(coach);

  const [first] = ai.requests;
  const setting = `This conversation is about: {"roadmap":{"id":"${tree}","title":"Learn to sail","yours":true},"step":{"id":"${steps.dock}","label":"Leave the dock"}}`;
  const earlier = `${profile.words.firstContent.earlierConversation.marker}\n[{"speaker":"person","text":"Where do I start?"},{"speaker":"coach","text":"Read the wind."}]`;
  assert.deepEqual(started, [
    [{ role: 'user', parts: [{ text: setting }, { text: 'Where do I start?' }] }],
    [{ role: 'user', parts: [{ text: earlier }, { text: setting }, { text: 'And then?' }] }],
  ]);
  assert.deepEqual({ tools: offered(first.request), counted: first.request.tools.some((tool) => 'countsAsWrite' in tool), label: first.label, use: first.use, version: first.version,
    system: first.request.system },
  { tools: [...READS, ...WRITES, 'propose_roadmap_change'], counted: false, label: 'roadmap.coach.turn', use: 'roadmap.coach', version: 1, system: [profile.words.prompt] });

  const recorded = ({ state, text, calls, receipts, refusal }) => ({ state, text, calls, receipts, refusal });
  assert.deepEqual([turn, second].map((each) => recorded(messageOf(a, each.coach))), [
    { state: 'completed', text: 'Read the wind.', calls: [{ ability: 'get_tree', treeId: tree, outcome: 'ok', steps: 3, fresh: 3, done: 0 }], receipts: [], refusal: null },
    { state: 'completed', text: 'Then tie a bowline.', calls: [], receipts: [], refusal: null },
  ]);
  assert.deepEqual(coach.getSnapshot(), { draft: '', turn: null, stopping: false, calling: null, refusal: null, fault: null, withdrawn: null, allowance: null, live: null, writes: [],
    askingFirst: false, seat: a.engine.activeBinding() });
  const told1 = { state: 'completed', seat: 'bound', truncated: 'false', code: undefined, refusals: 0, durationMs: 0 };
  assert.deepEqual(told, { events: [['roadmap_coach_ability', { name: 'get_tree', outcome: 'ok' }], ['roadmap_coach_turn', { ...told1, rounds: 2, abilityCalls: 1, answerBytes: 14 }],
    ['roadmap_coach_turn', { ...told1, rounds: 1, abilityCalls: 0, answerBytes: 19 }]], reports: [] });
});

test('of each read a turn records how many of its steps the turn had not read before', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('find_nodes', { treeId: tree, state: 'available' }, 'c1'), called('get_nodes', { treeId: tree, nodeIds: [steps.dock], fields: ['description'] }, 'c2')]),
    async () => ended('tool_calls', [called('get_tree', { treeId: tree }, 'c3')]),
    async () => ended('completed', [{ text: 'Leave the dock.' }]),
  ]);
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'What next?', about: { treeId: tree } });
  await settle(coach);
  assert.deepEqual(messageOf(a, turn.coach).calls, [
    { ability: 'find_nodes', treeId: tree, outcome: 'ok', steps: 2, fresh: 2 },
    { ability: 'get_nodes', treeId: tree, outcome: 'ok', steps: 1, fresh: 0, nodeIds: [steps.dock], fields: ['description'] },
    { ability: 'get_tree', treeId: tree, outcome: 'ok', steps: 3, fresh: 1, done: 0 },
  ]);
});

// Each Undo asked, once the engine has settled it: the server settles an Undo, so the phone syncs until it has.
async function undone(a, asked) {
  let settled = false;
  asked.then(() => { settled = true; });
  for (let round = 0; round < 5 && !settled; round += 1) await a.sync();
  assert.ok(settled, 'the Undo settled');
  return asked;
}

test('an owner\'s "mark it done" turn marks the step on the copy through the room\'s door and leaves one receipt; Undo takes the mark back and records the receipt\'s fate, and a second Undo of the same write is asked of nothing and told once', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]),
    async ({ request, onText }) => {
      assert.deepEqual(request.messages.at(-1), { role: 'tool', results: [{ id: 'c1', content: '{}', isError: false }] });
      await onText('Marked.');
      return ended('completed', [{ text: 'Marked.' }]);
    },
  ]);
  const { coach, told } = coachOver(a, ai);
  const room = await openRoom(t, a, tree);
  coach.enterRoom(room);
  const turn = await coach.send({ question: 'I left the dock today, mark it done', about: { treeId: tree } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  const receipt = { ability: 'set_progress', treeId: tree, nodeId: steps.dock, label: 'Leave the dock', change: 'completed' };
  const [write] = coach.getSnapshot().writes;
  assert.deepEqual({ state: answer.state, calls: answer.calls, receipts: answer.receipts, done: done(a, tree, steps.dock), offered: coach.getSnapshot().writes.length,
    write: { message: write.message, index: write.index, facts: write.facts.json }, kept: room.session().kept.length, stacked: room.session().undoStack.length }, {
    state: 'completed', calls: [{ ability: 'set_progress', treeId: tree, outcome: 'ok' }],
    receipts: [receipt], done: true, offered: 1, write: { message: turn.coach, index: 0, facts: receipt }, kept: 1, stacked: 0,
  });

  const asked = undone(a, coach.undo(write));
  assert.deepEqual(coach.getSnapshot().writes, [], 'a write asked back is offered no more');
  assert.equal(await asked, 'undone');
  const fates = () => a.drawn(CoachWriteFate).map((fate) => ({ message: fate.messageId, receipt: fate.receipt, fate: fate.fate }));
  assert.deepEqual({ done: done(a, tree, steps.dock), fates: fates() }, { done: false, fates: [{ message: turn.coach, receipt: 0, fate: 'undone' }] });
  assert.equal(await coach.undo(write), null);
  assert.deepEqual({ fates: fates().length, told: told.events }, { fates: 1, told: [
    ['roadmap_coach_ability', { name: 'set_progress', outcome: 'ok' }],
    ['roadmap_coach_turn', { state: 'completed', seat: 'bound', truncated: 'false', code: undefined, rounds: 2, abilityCalls: 1, refusals: 0, answerBytes: 7, durationMs: 0 }],
    ['roadmap_coach_write_undone', { ability: 'set_progress', outcome: 'undone' }],
  ] });
  assert.equal(JSON.stringify(told).includes('dock'), false, 'no word of the question, the answer or the step leaves in an event');
});

test('signed out, the browser\'s copy sends nothing, so no server ever settles an Undo: Undo of a new step and of a mark answers as the device draws it and records each receipt\'s fate, after the turn and while it answers', async (t) => {
  const { a, tree, steps } = await sailing(t, { anonymous: true });
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const ai = playedAi([
    async () => ended('tool_calls', [called('create_node', { treeId: tree, label: 'Read a tide table', prerequisites: [steps.dock] })]),
    async ({ onText }) => { await onText('Added.'); return ended('completed', [{ text: 'Added.' }]); },
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.knot, status: 'complete' })]),
    async ({ onText }) => { await onText('Marked. '); await answering; return ended('completed', [{ text: 'Marked.' }]); },
  ]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const added = await coach.send({ question: 'Add reading a tide table after the dock', about: { treeId: tree } });
  await settle(coach);
  const [step] = coach.getSnapshot().writes;
  const labels = () => a.runner.read(RoadmapScopes.tree(tree), (read) => read.views.visible('drawn', 'node').map((record) => record.f.label[0]));
  const before = labels().includes('Read a tide table');
  assert.equal(await coach.undo(step), 'undone');

  const marked = await coach.send({ question: 'I tied a bowline, mark it done', thread: added.thread });
  await until(() => coach.getSnapshot().writes.length === 1, 'the mark offered in the band');
  const [mark] = coach.getSnapshot().writes;
  const markUndone = await coach.undo(mark);
  finish();
  await settle(coach);
  const conversation = coach.records().read(RoadmapScopes.account, (read) => Conversation.read(read, added.thread));
  assert.deepEqual({ before, after: labels().includes('Read a tide table'), markUndone, done: done(a, tree, steps.knot), seat: a.engine.device.activeReplica.meta.state,
    fates: conversation.fates.map((fate) => [fate.messageId.equals(added.coach) ? 'added' : 'marked', fate.receipt, fate.fate]).sort(),
    undoneTold: told.events.filter(([name]) => name === 'roadmap_coach_write_undone').map(([, props]) => props) }, {
    before: true, after: false, markUndone: 'undone', done: false, seat: 'anon',
    fates: [['added', 0, 'undone'], ['marked', 0, 'undone']],
    undoneTold: [{ ability: 'create_node', outcome: 'undone' }, { ability: 'set_progress', outcome: 'undone' }],
  });
});

test('a turn that proposes mints a pending proposal naming its message, and a second proposal about the same roadmap in the turn is refused one-proposal', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const rename = (nodeId, label) => ({ treeId: tree, changes: [{ op: 'rename', nodeId, label }] });
  const ai = playedAi([
    async () => ended('tool_calls', [called('propose_roadmap_change', rename(steps.knot, 'Tie a cleat hitch'), 'c1'), called('propose_roadmap_change', rename(steps.dock, 'Cast off'), 'c2')]),
    async ({ request }) => {
      const [first, second] = request.messages.at(-1).results;
      assert.deepEqual([first.isError, JSON.parse(second.content).code, second.isError], [false, 'one-proposal', true]);
      return ended('completed', [{ text: 'I wrote a proposal.' }]);
    },
  ]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Rename the knot step', about: { treeId: tree } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  const [proposal] = a.drawn(CoachProposal);
  assert.deepEqual({ proposals: a.drawn(CoachProposal).length, state: proposal.state, treeId: proposal.treeId, thread: proposal.threadId, message: proposal.messageId,
    changes: proposal.changes, named: answer.proposalId, calls: answer.calls, receipts: answer.receipts, label: a.runner.read(RoadmapScopes.tree(tree), (read) =>
      read.views.visible('drawn', 'node').find((record) => record.id === steps.knot).f.label[0]) }, {
    proposals: 1, state: 'pending', treeId: tree, thread: turn.thread, message: turn.coach, changes: rename(steps.knot, 'Tie a cleat hitch').changes, named: proposal.id,
    calls: [{ ability: 'propose_roadmap_change', treeId: tree, outcome: 'ok' }, { ability: 'propose_roadmap_change', treeId: tree, outcome: 'one-proposal' }],
    receipts: [], label: 'Tie a bowline',
  });
  assert.deepEqual(told.events.map(([name, props]) => [name, props.outcome ?? props.state]),
    [['roadmap_coach_ability', 'ok'], ['roadmap_coach_ability', 'one-proposal'], ['roadmap_coach_turn', 'completed']]);
});

test('a reader\'s turn is offered the reads alone, and a write the model asks for anyway is refused, never run', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const hold = a.engine.observe(RoadmapScopes.tree(tree));
  const records = hold.getSnapshot().drawn;
  hold.release();
  // The room of someone who only reads the roadmap: its copy without the list's record, and the owner's marks as it read them.
  const reading = { subtrees: new Map(), roadmap: () => new ReplicaRoadmap(roadmapRegistry, tree, [new HeldRoadmap({ id: tree, record: null, tree: records })], { listRead: true }) };
  const ai = playedAi([
    async () => ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.knot, status: 'complete' }, 'c1'), called('get_progress', { treeId: tree }, 'c2')]),
    async ({ request }) => {
      const [write, read] = request.messages.at(-1).results;
      assert.deepEqual([JSON.parse(write.content).code, write.isError, JSON.parse(read.content)], ['not-offered', true, { completed: [{ id: steps.dock, at: 1_800_000_000_000 }] }]);
      return ended('completed', [{ text: 'You can only read this roadmap.' }]);
    },
  ]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom({ treeId: tree, owner: false, reading, session: () => null, held: () => [], activity() {},
    marks: () => ({ completed: new Set([steps.dock]), completedAt: { [steps.dock]: 1_800_000_000_000 } }) });
  const turn = await coach.send({ question: 'Mark the knot done', about: { treeId: tree } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ tools: offered(ai.requests[0].request), state: answer.state, calls: answer.calls, receipts: answer.receipts, done: done(a, tree, steps.knot) }, {
    tools: READS, state: 'completed', calls: [{ ability: 'unoffered', treeId: null, outcome: 'not-offered' },
      { ability: 'get_progress', treeId: tree, outcome: 'ok', steps: 1 }],
    receipts: [], done: false });
  assert.deepEqual(told.events.slice(0, 2), [['roadmap_coach_ability', { name: 'other', outcome: 'not-offered' }], ['roadmap_coach_ability', { name: 'get_progress', outcome: 'ok' }]]);

  // The host's own rules, were the engine to ask them of such a call: Owner as the room open on the roadmap says now, Scope
  // for an owner's direct write, and no call at all once that room has left.
  const lease = (owner) => new RoadmapTurn({ turn, about: tree, writes: owner === true, binding: a.engine.activeBinding(), room: () => (owner === null ? null : { owner }) });
  const other = committed(await a.runner.runAct(new CreateRoadmap('Learn to row'))).tree;
  const product = (owner, name, treeId) => coach.host.check(lease(owner), 'product', { id: 'c', name, input: { treeId } });
  assert.deepEqual([await product(false, 'set_progress', tree), await product(false, 'propose_roadmap_change', tree), await product(false, 'get_tree', tree),
    await product(true, 'set_progress', tree), await product(true, 'set_progress', other), await product(true, 'propose_roadmap_change', other),
    await product(true, 'set_progress', 't_00000000000000ff'), await coach.host.check(lease(true), 'shape', { id: 'c', name: 'set_progress', input: { treeId: tree } }),
    await product(null, 'get_tree', tree), await product(null, 'set_progress', tree)],
  ['not-owner', 'not-owner', null, null, 'out-of-scope', null, null, 'invalid-input', 'roadmap-not-ready', 'roadmap-not-ready']);
});

test('a conversation about all roadmaps needs no room: it is offered the reads, list_trees and the proposal, and no direct write; one about a roadmap is refused where no room is open on it', async (t) => {
  const { a, tree, steps } = await sailing(t);
  const ai = playedAi([
    async () => ended('tool_calls', [called('list_trees', {}, 'c1'), called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' }, 'c2')]),
    async ({ request }) => {
      const [listed, write] = request.messages.at(-1).results;
      assert.deepEqual([JSON.parse(listed.content).trees.map((row) => [row.id, row.title, row.counts.total]), JSON.parse(write.content).code], [[[tree, 'Learn to sail', 3]], 'not-offered']);
      return ended('completed', [{ text: 'You have one roadmap.' }]);
    },
    async () => ended('tool_calls', [called('get_tree', { treeId: tree, fields: ['label'] })]),
    async ({ request }) => {
      assert.deepEqual(JSON.parse(request.messages.at(-1).results[0].content).steps.map((step) => step.label), ['Leave the dock', 'Sail with an instructor']);
      return ended('completed', [{ text: 'Two steps stand.' }]);
    },
  ]);
  const { coach, told } = coachOver(a, ai);
  assert.equal(await coach.send({ question: 'Where do I start?', about: { treeId: tree } }), null);
  assert.deepEqual({ fault: coach.getSnapshot().fault, threads: a.drawn(CoachThread).length, told: told.events.splice(0) },
    { fault: 'no-room', threads: 0, told: [['roadmap_coach_ask_refused', { reason: 'noRoom' }]] });

  const turn = await coach.send({ question: 'What am I working on?', about: { treeId: null } });
  await settle(coach);
  const answer = messageOf(a, turn.coach);
  assert.deepEqual({ fault: coach.getSnapshot().fault, tools: offered(ai.requests[0].request), parts: ai.requests[0].request.messages[0].parts,
    state: answer.state, calls: answer.calls, done: done(a, tree, steps.dock), about: a.drawn(CoachThread).map((thread) => thread.treeId) }, {
    fault: null, tools: [...READS, 'list_trees', 'propose_roadmap_change'], parts: [{ text: 'This conversation is about all of the person\'s roadmaps.' }, { text: 'What am I working on?' }], state: 'completed',
    calls: [{ ability: 'list_trees', treeId: null, outcome: 'ok', steps: 1 },
      { ability: 'unoffered', treeId: null, outcome: 'not-offered' }], done: false, about: [null] });

  // The room beneath holds a Board delete of the knot: a conversation about all roadmaps reads that roadmap without it too.
  coach.enterRoom({ ...await openRoom(t, a, tree), held: () => [steps.knot] });
  const beneath = await coach.send({ question: 'What stands in it?', thread: turn.thread });
  await settle(coach);
  assert.deepEqual(messageOf(a, beneath.coach).calls.at(-1), { ability: 'get_tree', treeId: tree, outcome: 'ok', steps: 2, fresh: 2, fields: ['label'] });
});

test('a question asked with no connection opens nothing and stays in the field; one the engine finds no connection for is taken back to it', async (t) => {
  const { a, tree } = await sailing(t);
  const offline = coachOver(a, playedAi([]), { online: () => false });
  offline.coach.enterRoom(await openRoom(t, a, tree));
  offline.coach.setDraft('Still there?');
  assert.equal(await offline.coach.send({ question: 'Still there?', about: { treeId: tree } }), null);
  assert.deepEqual({ refusal: offline.coach.getSnapshot().refusal, draft: offline.coach.getSnapshot().draft, messages: a.drawn(CoachMessage).length, told: offline.told.events },
    { refusal: { state: 'offline' }, draft: 'Still there?', messages: 0, told: [['roadmap_coach_ask_refused', { reason: 'offline' }]] });

  const dropped = coachOver(a, { ...playedAi([]), connected: () => false });
  dropped.coach.enterRoom(await openRoom(t, a, tree));
  const turn = await dropped.coach.send({ question: 'Still there?', about: { treeId: tree } });
  await settle(dropped.coach);
  const { refusal, draft, withdrawn } = dropped.coach.getSnapshot();
  assert.deepEqual({ refusal, draft, withdrawn, messages: a.drawn(CoachMessage).length, threads: a.drawn(CoachThread).length, marks: a.runner.read(RoadmapScopes.account, coachRowsAtSignOutOf) }, {
    refusal: { state: 'offline' }, draft: 'Still there?', withdrawn: { question: 'Still there?', picture: null, thread: null, about: { treeId: tree, stepId: null } },
    messages: 0, threads: 0, marks: [] });
  assert.ok(turn);
  assert.deepEqual(dropped.told.events.map(([name, props]) => [name, props.reason ?? props.state]), [['roadmap_coach_turn', 'interrupted'], ['roadmap_coach_ask_refused', 'offline']]);
});

const coachRowsAtSignOutOf = (read) => Object.keys(read.devices('runningTurn:'));

test('an allowance the service says is used up takes the question back to the field, in the allowance state with the day it returns', async (t) => {
  const { a, tree } = await sailing(t);
  const allowance = { ...okAllowance, code: 'subject_exhausted', remaining: '0', resetsAt: 1_790_000_000_000 };
  const ai = playedAi([async () => ({ failure: { source: 'text', code: 'subject_exhausted', status: 402, admission: 'none', allowance } })]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(coach);
  const { refusal, draft, withdrawn, turn } = coach.getSnapshot();
  assert.deepEqual({ refusal, draft, question: withdrawn.question, turn, allowance: coach.getSnapshot().allowance, messages: a.drawn(CoachMessage).length },
    { refusal: { state: 'allowance', resetsAt: 1_790_000_000_000 }, draft: 'Where do I start?', question: 'Where do I start?', turn: null, allowance, messages: 0 });
  assert.deepEqual(told.events, [
    ['roadmap_coach_turn', { state: 'failed', seat: 'bound', truncated: 'false', code: 'subject_exhausted', rounds: 1, abilityCalls: 0, refusals: 0, answerBytes: 0, durationMs: 0 }],
    ['roadmap_coach_ask_refused', { reason: 'allowanceUsed' }],
  ]);
});

test('a refusal is said with the allowance its own request carried, though the allowance read after it answers another', async (t) => {
  const { a, tree } = await sailing(t);
  const refused = { ...okAllowance, code: 'subject_exhausted', remaining: '0', resetsAt: 1_790_000_000_000 };
  const later = { ...okAllowance, code: 'subject_exhausted', remaining: '0', resetsAt: 1_795_000_000_000 };
  const heard = [];
  const ai = { ...playedAi([async () => ({ failure: { source: 'text', code: 'subject_exhausted', status: 402, admission: 'none', allowance: refused } })]),
    allowance: async () => { heard.push(['read', later.resetsAt]); return later; } };
  const { coach } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  // The allowance is read again once the refusal has come and before the page says it, as Coach opened elsewhere reads it.
  const withdraw = coach.host.withdraw.bind(coach.host);
  coach.host.withdraw = async (lease) => { heard.push(['withdraw']); await coach.readAllowance(); return withdraw(lease); };
  await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await settle(coach);
  const { refusal, allowance } = coach.getSnapshot();
  assert.deepEqual({ refusal, allowance, heard }, { refusal: { state: 'allowance', resetsAt: 1_790_000_000_000 }, allowance: refused,
    heard: [['withdraw'], ['read', 1_795_000_000_000]] });
});

test('Stop ends a turn stopped before its next call; a turn whose page went away is read back where its round can be, and ended interrupted where it had none; and a turn no write has reached for thirty minutes of server time is ended interrupted', async (t) => {
  const { a, tree, steps } = await sailing(t);
  let stopping = null;
  const ai = playedAi([async () => { stopping.stop(); return ended('tool_calls', [called('set_progress', { treeId: tree, nodeId: steps.dock, status: 'complete' })]); }]);
  const first = coachOver(a, ai);
  stopping = first.coach;
  first.coach.enterRoom(await openRoom(t, a, tree));
  const stopped = await first.coach.send({ question: 'Mark the dock done', about: { treeId: tree } });
  await settle(first.coach);
  assert.deepEqual({ state: messageOf(a, stopped.coach).state, done: done(a, tree, steps.dock), told: first.told.events.map(([name, props]) => [name, props?.state]) },
    { state: 'stopped', done: false, told: [['roadmap_coach_stopped', undefined], ['roadmap_coach_turn', 'stopped']] });

  // Two turns a closed tab left: one in its first round, whose answer the service still holds, and one that never began one.
  const left = (question) => a.runner.runAct(new OpenTurn({ about: { treeId: tree }, question })).then(committed);
  const inRound = await left('Where do I start?');
  committed(await a.runner.runAct(new BeginRound(new Id(inRound.coach, CoachMessage), { callId: 'call000000000000000009', text: '' })));
  const unbegun = await left('And then?');
  const asked = [];
  const next = coachOver(a, playedAi([], { result: async ({ callId, onText }) => { asked.push(callId); await onText('Read the wind.'); return ended('completed', [{ text: 'Read the wind.' }]); } }));
  next.coach.start();
  const state = (id) => messageOf(a, new Id(id, CoachMessage)).state;
  while (state(inRound.coach) === 'running' || state(unbegun.coach) === 'running') await new Promise((resolve) => setTimeout(resolve, 5));
  await settle(next.coach);
  assert.deepEqual({ asked, read: [state(inRound.coach), messageOf(a, new Id(inRound.coach, CoachMessage)).text], unbegun: state(unbegun.coach),
    marks: a.runner.read(RoadmapScopes.account, coachRowsAtSignOutOf) }, { asked: ['call000000000000000009'], read: ['completed', 'Read the wind.'], unbegun: 'interrupted', marks: [] });

  const other = await a.device();
  const far = committed(await other.runner.runAct(new OpenTurn({ about: { treeId: null }, question: 'Left running?' })));
  await other.sync();
  const changedAt = a.runner.read(RoadmapScopes.account, (read) => read.confirmed(CoachMessage, new Id(far.coach, CoachMessage))).ru;
  a.engine.freshness = () => ({ syncLive: true, serverNow: changedAt + 1_800_000 - 1 });
  await next.coach.endStale();
  const early = state(far.coach);
  a.engine.freshness = () => ({ syncLive: false, serverNow: changedAt + 1_800_000 });
  await next.coach.endStale();
  const unsynced = state(far.coach);
  a.engine.freshness = () => ({ syncLive: true, serverNow: changedAt + 1_800_000 });
  await next.coach.endStale();
  assert.deepEqual([early, unsynced, state(far.coach)], ['running', 'running', 'interrupted']);
});

// The shell's sign-out on this page, as AuthProvider runs it: the products' begin, the engine's, the rows its finish takes.
async function signOut(a, coach, read) {
  await coachSignOutBegins(a.engine, coach);
  const begun = read();
  a.engine.online = false;
  await a.engine.beginSignOut();
  const forget = coachRowsToForget(a.engine);
  return { begun, forget, result: await a.engine.finishSignOut({ choice: 'keep', forgetDeviceRows: { roadmap: forget } }) };
}

const deviceRows = (a) => a.engine.device.replicas.flatMap((replica) => Object.keys(replica.device.roadmap ?? {})).filter((key) => /^(runningTurn|picture):/.test(key));

test('a sign-out ends the running turn interrupted while the account\'s replica still takes the write, and its finish takes the mark and the picture rows with the seat', async (t) => {
  const { a, tree } = await sailing(t);
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const ai = playedAi([async ({ pictures, onText }) => {
    assert.deepEqual(pictures.map((picture) => [picture.mediaType, [...picture.bytes]]), [['image/jpeg', [255, 216, 255, 224, 0, 16]]]);
    await onText('That is a ');
    await answering;
    return ended('completed', [{ text: 'That is a bowline.' }]);
  }]);
  const { coach, told } = coachOver(a, ai);
  coach.enterRoom(await openRoom(t, a, tree));
  const copy = { mediaType: 'image/jpeg', width: 4, height: 3, data: '/9j/4AAQ' };
  coach.setDraft('unsent words');
  const turn = await coach.send({ question: 'What knot is this?', picture: { original: copy, model: copy }, about: { treeId: tree } });
  while (messageOf(a, turn.coach).text === '') await new Promise((resolve) => setTimeout(resolve, 5));
  await a.sync();
  const before = deviceRows(a);
  const seat = a.engine.activeBinding();
  const { begun, forget, result } = await signOut(a, coach, () => ({ state: messageOf(a, turn.coach).state, text: messageOf(a, turn.coach).text,
    marks: a.runner.read(RoadmapScopes.account, coachRowsAtSignOutOf), seat: a.engine.activeBinding() }));
  finish();
  await settle(coach);
  assert.deepEqual({ before: before.map((key) => key.split(':')[0]).sort(), begun, forget: forget.map((key) => key.split(':')[0]), complete: result.complete, after: deviceRows(a),
    snapshot: coach.getSnapshot(), moved: a.engine.activeBinding() !== seat, told: told.events.map(([name, props]) => [name, props.state]) }, {
    before: ['picture', 'runningTurn'], begun: { state: 'interrupted', text: 'That is a ', marks: [], seat }, forget: ['picture'], complete: true, after: [],
    snapshot: { draft: '', turn: null, stopping: false, calling: null, refusal: null, fault: null, withdrawn: null, allowance: null, live: null, writes: [], askingFirst: false, seat: a.engine.activeBinding() }, moved: true,
    told: [['roadmap_coach_turn', 'interrupted']] });
});

test('a sign-out with no page running the turn ends every turn the device marks as its record holds it; a sign-in ends the turn a signed-out page runs before the seat is bound', async (t) => {
  const { a, tree } = await sailing(t);
  const left = committed(await a.runner.runAct(new OpenTurn({ about: { treeId: tree }, question: 'Where do I start?' })));
  await coachSignOutBegins(a.engine, undefined);
  assert.deepEqual({ state: messageOf(a, new Id(left.coach, CoachMessage)).state, marks: a.runner.read(RoadmapScopes.account, coachRowsAtSignOutOf) }, { state: 'interrupted', marks: [] });

  const out = await sailing(t, { anonymous: true });
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const { coach, told } = coachOver(out.a, playedAi([async ({ onText }) => { await onText('Read '); await answering; return ended('completed', [{ text: 'Read the wind.' }]); }]));
  coach.enterRoom(await openRoom(t, out.a, out.tree));
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: out.tree } });
  while (messageOf(out.a, turn.coach).text === '') await new Promise((resolve) => setTimeout(resolve, 5));
  await coachSeatWillChange(out.a.engine, coach);
  const answer = messageOf(out.a, turn.coach);
  finish();
  await settle(coach);
  assert.deepEqual({ state: answer.state, text: answer.text, after: messageOf(out.a, turn.coach).state, told: told.events.map(([name, props]) => [name, props.state, props.seat]) },
    { state: 'interrupted', text: 'Read ', after: 'interrupted', told: [['roadmap_coach_turn', 'interrupted', 'anon']] });
});

test('History\'s delete holds the conversation with its Undo, and one answering on this page stays; the conversation reads back as the records hold it', async (t) => {
  const { a, tree } = await sailing(t);
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const { coach } = coachOver(a, playedAi([async ({ onText }) => { await answering; await onText('Read the wind.'); return ended('completed', [{ text: 'Read the wind.' }]); }]));
  coach.enterRoom(await openRoom(t, a, tree));
  const turn = await coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  assert.deepEqual(await coach.deleteConversation(turn.thread), { kind: 'answering' });
  finish();
  await settle(coach);
  const read = () => coach.records().read(RoadmapScopes.account, (reader) => Conversation.read(reader, turn.thread)?.messages.map((message) => [message.role, message.text]) ?? null);
  assert.deepEqual(read(), [['person', 'Where do I start?'], ['coach', 'Read the wind.']]);
  const deleted = await coach.deleteConversation(turn.thread);
  assert.deepEqual({ kind: deleted.kind, read: read(), again: await coach.deleteConversation(turn.thread) }, { kind: 'deleted', read: null, again: { kind: 'gone' } });
  assert.equal(await deleted.undo(), true);
  assert.deepEqual(read(), [['person', 'Where do I start?'], ['coach', 'Read the wind.']]);
});

test('a page has one Coach for its engine, composed on the browser\'s locks and the AI client, which asks a pass with the installation it is given', async (t) => {
  const { a } = await sailing(t);
  const had = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { onLine: true, locks: { request: (name, options, body) => body({ name }) } } });
  t.after(() => { if (had) Object.defineProperty(globalThis, 'navigator', had); else delete globalThis.navigator; });
  const coach = roadmapCoachOf(a.engine, { installation: () => 'the installation credential' });
  assert.equal(roadmapCoachOf(a.engine), coach);
  assert.deepEqual({ snapshot: coach.getSnapshot(), installation: coach.ai.client.transport.installation(), seat: coach.seat }, {
    snapshot: { draft: '', turn: null, stopping: false, calling: null, refusal: null, fault: null, withdrawn: null, allowance: null, live: null, writes: [], askingFirst: false, seat: a.engine.activeBinding() },
    installation: 'the installation credential', seat: { kind: 'bound', key: a.engine.activeBinding() } });
});

test('the page\'s Coach tells its AI transport the seat that asks: signed out the pass request sends the installation and no cookie, signed in the cookie with the installation beside it; given none, it presents the page\'s one installation', async (t) => {
  const had = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { onLine: true, locks: { request: (name, options, body) => body({ name }) } } });
  const fetched = globalThis.fetch;
  const asked = [];
  globalThis.fetch = async (url, options) => {
    asked.push({ door: new URL(url, 'http://windmill.test').pathname, credentials: options.credentials, installation: options.headers['X-Windmill-Installation'] ?? null });
    return new Response(null, { status: 404 });
  };
  t.after(() => {
    globalThis.fetch = fetched;
    if (had) Object.defineProperty(globalThis, 'navigator', had); else delete globalThis.navigator;
  });
  const out = await sailing(t, { anonymous: true });
  const account = await sailing(t);
  const seats = [];
  for (const { a } of [out, account]) {
    const coach = roadmapCoachOf(a.engine, { installation: () => 'the installation credential' });
    seats.push(coach.seat.kind);
    await coach.ai.client.transport.pass({}, { asking: true });
  }
  assert.deepEqual({ seats, asked }, { seats: ['anon', 'bound'], asked: [
    { door: '/v1/ai/passes', credentials: 'omit', installation: 'the installation credential' },
    { door: '/v1/ai/passes', credentials: 'include', installation: 'the installation credential' },
  ] });
  const { a } = await sailing(t);
  assert.equal(roadmapCoachOf(a.engine).ai.client.transport.installation, installationOf(API_BASE).credential);
});

test('signed out, a question to a Coach that is not on asks first, and nothing leaves the browser, the installation\'s issue included, until the person turns Coach on', async (t) => {
  const had = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { onLine: true, locks: { request: (name, options, body) => body({ name }) } } });
  const fetched = globalThis.fetch;
  const asked = [];
  globalThis.fetch = async (url) => {
    asked.push(new URL(url, 'http://windmill.test').pathname);
    return new Response(null, { status: 404 });
  };
  t.after(() => {
    globalThis.fetch = fetched;
    if (had) Object.defineProperty(globalThis, 'navigator', had); else delete globalThis.navigator;
  });
  const { a, tree } = await sailing(t, { anonymous: true });
  const room = await openRoom(t, a, tree);

  const answers = new Map();
  const aiServices = new AiServices({ door: { read: async () => assert.fail('signed out, no account is read') }, events: null,
    storage: { getItem: (key) => answers.get(key) ?? null, setItem: (key, value) => answers.set(key, value) }, clock: () => 1797000000000,
    track() {}, report: (...args) => assert.fail(`reported ${args}`) });
  aiServices.signedInAs(null);
  const credentials = new Map();
  const installation = new Installation({ storage: { getItem: (key) => credentials.get(key) ?? null, setItem: (key, value) => credentials.set(key, value),
    removeItem: (key) => credentials.delete(key) }, locks: null, telemetry: { failure() {} } });
  const coach = roadmapCoachOf(a.engine, { installation: installation.credential, aiServices });
  coach.enterRoom(room);
  coach.setDraft('Where do I start?');

  const putOff = coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await until(() => aiServices.getSnapshot().asking !== null, 'the ask');
  aiServices.answer('not_now');
  assert.equal(await putOff, null);
  const before = { asked: [...asked], draft: coach.getSnapshot().draft, refusal: coach.getSnapshot().refusal, messages: a.drawn(CoachMessage).length };

  const sent = coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  await until(() => aiServices.getSnapshot().asking !== null, 'the second ask');
  aiServices.answer('turn_on');
  await sent;
  await settle(coach);
  assert.deepEqual({ before, after: asked }, {
    before: { asked: [], draft: 'Where do I start?', refusal: null, messages: 0 },
    after: ['/v1/ai/installations'],
  });
});

test('a conversation a turn of this browser still answers is busy in every tab, while another tab asks in another conversation; signed out with no credential to ask with, the question comes back in the sign-in state, which stands while the pass door answers so', async (t) => {
  const { a, tree } = await sailing(t);
  let finish;
  const answering = new Promise((resolve) => { finish = resolve; });
  const first = coachOver(a, playedAi([async ({ onText }) => { await answering; await onText('Read the wind.'); return ended('completed', [{ text: 'Read the wind.' }]); }]));
  const said = (words) => async ({ onText }) => { await onText(words); return ended('completed', [{ text: words }]); };
  const second = coachOver(a, playedAi([said('One.'), said('Then tie a bowline.')]));
  const room = await openRoom(t, a, tree);
  first.coach.enterRoom(room);
  second.coach.enterRoom(room);
  const turn = await first.coach.send({ question: 'Where do I start?', about: { treeId: tree } });
  assert.equal(await second.coach.send({ question: 'And then?', thread: turn.thread }), null);
  assert.deepEqual({ refusal: second.coach.getSnapshot().refusal, messages: a.drawn(CoachMessage).length, told: second.told.events },
    { refusal: { state: 'busy' }, messages: 2, told: [['roadmap_coach_ask_refused', { reason: 'busy' }]] });
  const elsewhere = await second.coach.send({ question: 'How many roadmaps have I?', about: { treeId: null } });
  await settle(second.coach);
  assert.deepEqual([messageOf(a, elsewhere.coach).state, messageOf(a, turn.coach).state, second.coach.getSnapshot().refusal], ['completed', 'running', null]);
  assert.deepEqual([await second.coach.deleteConversation(turn.thread), await first.coach.deleteConversation(turn.thread), a.drawn(CoachThread).length],
    [{ kind: 'answering' }, { kind: 'answering' }, 2], 'and no tab deletes it while it answers');
  finish();
  await settle(first.coach);
  const next = await second.coach.send({ question: 'And then?', thread: turn.thread });
  await settle(second.coach);
  assert.deepEqual([messageOf(a, next.coach).text, second.told.reports], ['Then tie a bowline.', []], 'once its answer ended, the conversation takes the next question');

  const out = await sailing(t, { anonymous: true });
  const refused = { failure: { source: 'pass', code: 'unauthenticated', status: 401, admission: 'none', allowance: null } };
  const { coach, told } = coachOver(out.a, { ...playedAi([async () => refused]), allowance: async () => refused });
  coach.enterRoom(await openRoom(t, out.a, out.tree));
  await coach.send({ question: 'Where do I start?', about: { treeId: out.tree } });
  await settle(coach);
  const asked = out.a.drawn(CoachMessage).length;
  assert.equal(await coach.send({ question: 'Where do I start?', about: { treeId: out.tree } }), null);
  assert.deepEqual({ refusal: coach.getSnapshot().refusal, draft: coach.getSnapshot().draft, asked, messages: out.a.drawn(CoachMessage).length,
    told: told.events.map(([name, props]) => [name, props.reason ?? [props.state, props.seat, props.code]]) }, {
    refusal: { state: 'sign-in' }, draft: 'Where do I start?', asked: 0, messages: 0,
    told: [['roadmap_coach_turn', ['failed', 'anon', 'unauthenticated']], ['roadmap_coach_ask_refused', 'signIn'], ['roadmap_coach_ask_refused', 'signIn']] });
});
