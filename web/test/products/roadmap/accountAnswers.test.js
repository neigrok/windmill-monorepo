// Roadmap's part as the account changes on the device's copy (flow 50, Roadmap Coach 10.4): the words of the sign-in
// question, naming the roadmaps of the person's list the signed-out work changes, or counting them with its Coach
// conversations; the words of the sign-out question, where every unsent change is roadmap's; the work it lets the engine
// add without asking; what reaches the account, and a second browser, with each answer; and the sweep of the landing notes
// and told notices at sign-out.

import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { RoadmapProduct } from '../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Id } from '../../../src/platform/domain-kit/entities.js';
import { registry } from '../../../src/products/roadmap/registry.js';
import { CoachMessage, CoachPictureRow, CoachProposal, CoachThread, Conversation, EndTurn, MintProposal, OpenTurn, WithdrawTurn } from '../../../src/products/roadmap/domain/conversation.js';
import { RoadmapScopes } from '../../../src/products/roadmap/domain/roadmapRules.js';
import { CreateRoadmap, CreateSubtree, DeleteRoadmap, Roadmap, RoadmapMeta, SetVisibility, WriteRoadmap } from '../../../src/products/roadmap/domain/roadmaps.js';
import { ChangeStep } from '../../../src/products/roadmap/domain/steps.js';
import { Complete, MarkStep } from '../../../src/products/roadmap/domain/progress.js';
import { Harness } from '../../platform/domain-kit/harness.js';
import { tick } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { browserWith } from '../gym/harness.mjs';

// Coach's own code, loaded where the browser keeps a row of its, reads its prompt as Vite hands it over.
register('../../jsxLoader.mjs', import.meta.url);

const note = { nodes: ['n2'], edges: [['n1', 'n2']], revived: [], names: [{ id: 'n1', name: 'Read the wind' }] };

// A browser of the person's over the reference server, signed in as A or signed out.
async function open(t, { anonymous = false } = {}) {
  const phone = await Harness.open({ registry, product: new RoadmapProduct(), scope: RoadmapScopes.account, anonymous });
  t.after(() => phone.close());
  return phone;
}

// One signed out, whose server says whether the account A holds roadmaps, and neither takes nor gives a record.
async function device(t, { holdsRoadmaps }) {
  browserWith();
  const phone = await open(t, { anonymous: true });
  const { engine, runner, env: { transport } } = phone;
  transport.on('hello', async (serve) => {
    const answer = await serve();
    answer.response.body.holdsRecords.roadmap = holdsRoadmaps;
    return answer;
  });
  transport.on('push', () => null);
  transport.on('pull', () => null);

  const plant = async (title, steps = []) => {
    const outcome = await runner.runAct(new CreateRoadmap(title, { steps: steps.map((label) => ({ key: label, label })), links: [] }));
    assert.equal(outcome.kind, 'committed');
    return { tree: String(outcome.result.tree), steps: outcome.result.steps };
  };
  return { phone, engine, runner, plant };
}

// The person signs in on `phone` as `account`, with the `answers` given to what the sign-in asked before; what it answers.
function signsIn(phone, account, answers) {
  phone.account = account;
  phone.env.transport.account = account;
  return signIn(phone.engine, account, answers);
}

const roadmapDue = (result) => result.due.find((question) => question.product === 'roadmap');

test('signed out, the browser’s roadmaps meet an account that holds roadmaps: the question names each standing one, in the order they were made, and a subtree’s work is its root’s', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, runner, plant } = await device(t, { holdsRoadmaps: true });
  const sail = await plant('Learn to sail', ['Read the wind']);
  await plant('  ');
  const gone = await plant('Learn to row');
  assert.equal((await runner.runAct(new DeleteRoadmap(gone.tree))).kind, 'committed');
  assert.equal((await runner.runAct(new CreateSubtree(sail.tree, sail.steps['Read the wind']))).kind, 'committed');
  const result = await signsIn(phone, 'A');
  const due = roadmapDue(result);
  const told = [];
  const words = await accountAnswers.signInWords(engine, due, (name, props) => told.push([name, props]));
  words.onStep('shown');
  words.onStep('add');
  words.onStep('unknown');
  assert.deepEqual({ complete: result.complete, adoption: accountAnswers.adoptionAnswer(engine, due), words: { ...words, onStep: typeof words.onStep }, told }, {
    complete: false,
    adoption: null,
    words: {
      title: 'Add your roadmaps?',
      lead: '2 roadmaps on this browser can join your account.',
      items: ['Learn to sail', 'Untitled roadmap'],
      note: 'Choosing Discard removes these browser roadmaps.',
      onStep: 'function',
    },
    told: [['roadmap_signin', { step: 'shown', roadmaps: '2-5', conversations: '0' }], ['roadmap_signin', { step: 'add', roadmaps: '2-5', conversations: '0' }]],
  });
});

test('one roadmap is asked of in the singular, and work that changes no roadmap the list holds is added without asking', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const one = await device(t, { holdsRoadmaps: true });
  await one.plant('Learn to sail');
  const asked = roadmapDue(await signsIn(one.phone, 'A'));
  const words = await accountAnswers.signInWords(one.engine, asked, () => {});

  const none = await device(t, { holdsRoadmaps: true });
  const gone = await none.plant('Learn to row');
  assert.equal((await none.runner.runAct(new DeleteRoadmap(gone.tree))).kind, 'committed');
  const unseen = roadmapDue(await signsIn(none.phone, 'A'));
  assert.deepEqual({ lead: words.lead, items: words.items, note: words.note, asked: accountAnswers.adoptionAnswer(one.engine, asked),
    unseen: accountAnswers.adoptionAnswer(none.engine, unseen) }, {
    lead: '1 roadmap on this browser can join your account.', items: ['Learn to sail'], note: 'Choosing Discard removes this browser roadmap.',
    asked: null, unseen: 'add',
  });
});

// Signed out, a turn about `tree` (null for every roadmap) that Coach answered: the conversation and Coach's answer.
async function answered(runner, tree, question = 'Where do I start?') {
  const opened = await runner.runAct(new OpenTurn({ about: { treeId: tree }, question }));
  assert.equal(opened.kind, 'committed');
  const coach = new Id(opened.result.coach, CoachMessage);
  assert.equal((await runner.runAct(new EndTurn(coach, { state: 'completed', text: 'Read the wind.' }))).kind, 'committed');
  return { thread: new Id(opened.result.thread, CoachThread), coach };
}

test('signed out, Coach’s conversations beside the browser’s roadmaps: the question counts both in one sentence (10.4), one made and withdrawn is not counted, and each step is told with both counts', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, runner, plant } = await device(t, { holdsRoadmaps: true });
  const sail = await plant('Learn to sail', ['Read the wind']);
  await plant('Learn to row');
  await answered(runner, sail.tree);
  await answered(runner, null, 'What should I learn next?');
  const withdrawn = await runner.runAct(new OpenTurn({ about: { treeId: sail.tree }, question: 'Never asked' }));
  const { thread, person, coach } = withdrawn.result;
  const turn = { thread: new Id(thread, CoachThread), person: new Id(person, CoachMessage), coach: new Id(coach, CoachMessage) };
  assert.equal((await runner.runAct(new WithdrawTurn(turn))).kind, 'committed');
  const due = roadmapDue(await signsIn(phone, 'A'));
  const told = [];
  const words = await accountAnswers.signInWords(engine, due, (name, props) => told.push([name, props]));
  words.onStep('shown');
  words.onStep('discard');
  assert.deepEqual({ adoption: accountAnswers.adoptionAnswer(engine, due), words: { ...words, onStep: typeof words.onStep }, told }, {
    adoption: null,
    words: {
      title: 'Add to your account?',
      lead: 'This browser has 2 roadmaps and 2 conversations from before you signed in. Your account already has roadmaps. Add them, or discard them from this browser.',
      items: [],
      note: null,
      discard: { title: 'Discard 2 roadmaps and 2 conversations?', body: 'They are deleted from this browser. You can’t undo this.' },
      onStep: 'function',
    },
    told: [['roadmap_signin', { step: 'shown', roadmaps: '2-5', conversations: '2-5' }], ['roadmap_signin', { step: 'discard', roadmaps: '2-5', conversations: '2-5' }]],
  });
});

test('asked with another product’s work, roadmap counts its own kind by kind, its roadmaps by name; a roadmap made and deleted here is counted by its changes', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, runner, plant } = await device(t, { holdsRoadmaps: true });
  const gone = await plant('Learn to row');
  assert.equal((await runner.runAct(new DeleteRoadmap(gone.tree))).kind, 'committed');
  const deleted = await accountAnswers.signInWork(engine, roadmapDue(await signsIn(phone, 'A')), () => {});

  const sail = await plant('Learn to sail');
  await plant('Learn to swim');
  await answered(runner, sail.tree);
  const told = [];
  const work = await accountAnswers.signInWork(engine, roadmapDue(await signsIn(phone, 'A')), (name, props) => told.push([name, props]));
  work.onStep('shown');

  assert.deepEqual({ deleted: { items: deleted.items, total: deleted.total }, work: { items: work.items, total: work.total }, told }, {
    deleted: { items: [{ label: '2 changes' }], total: 2 },
    work: { items: [{ label: '2 roadmaps', detail: 'Learn to sail · Learn to swim' }, { label: '1 conversation' }], total: 3 },
    told: [['roadmap_signin', { step: 'shown', roadmaps: '2-5', conversations: '1' }]],
  });
});

test('signed out, work that holds conversations and no roadmap of the browser’s own is added without asking (roadmap-on-the-engine §5)', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, runner } = await device(t, { holdsRoadmaps: true });
  await answered(runner, null, 'What should I learn?');
  const due = roadmapDue(await signsIn(phone, 'A'));
  assert.deepEqual({ count: due.count, adoption: accountAnswers.adoptionAnswer(engine, due) }, { count: { coachMessage: 2, coachThread: 1 }, adoption: 'add' });
});

test('an account that holds no roadmaps takes the browser’s without a question', async (t) => {
  const { phone, plant } = await device(t, { holdsRoadmaps: false });
  await plant('Learn to sail');
  const result = await signsIn(phone, 'A');
  const { activeReplica } = await phone.env.device();
  assert.deepEqual({ complete: result.complete, due: result.due, state: activeReplica.meta.state,
    lineage: [...new Set(activeReplica.entries().map((entry) => entry.lineage))] },
  { complete: true, due: [], state: 'bound', lineage: ['A'] });
});

test('at sign-out the question counts the person’s unsent changes of roadmap’s, one an act, and names each roadmap they change with how many', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, runner, plant } = await device(t, { holdsRoadmaps: false });
  assert.equal((await signsIn(phone, 'A')).complete, true);
  const sail = await plant('Learn to sail', ['Read the wind']);
  const row = await plant('Learn to row');
  assert.equal((await runner.runAct(new ChangeStep(sail.tree, sail.steps['Read the wind'], { description: 'Watch the water' }))).kind, 'committed');
  assert.equal((await runner.runAct(new WriteRoadmap(row.tree, { guide: 'Start slow' }))).kind, 'committed');
  phone.env.connect(false);
  const question = await engine.beginSignOut();
  const told = [];
  const words = await accountAnswers.signOutWords(engine, question, (name, props) => told.push([name, props]));
  words.onStep('shown');
  words.onStep('keep');
  words.onStep('add');
  assert.deepEqual({ unsent: question.unsent, words: { ...words, onStep: typeof words.onStep }, told }, {
    unsent: 6,
    words: {
      title: 'Keep unsent changes?',
      lead: '4 changes haven’t reached your account.',
      items: ['Learn to sail · 2 changes', 'Learn to row · 2 changes'],
      note: 'Keep them for your next sign-in. Discard removes them from this browser.',
      onStep: 'function',
    },
    told: [['roadmap_signout', { step: 'shown', changes: '2-5' }], ['roadmap_signout', { step: 'keep', changes: '2-5' }]],
  });
});

test('a new roadmap is one change, its record and its first words one act, and so is a gesture composed over a roadmap’s steps and its marks', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, runner, plant } = await device(t, { holdsRoadmaps: false });
  assert.equal((await signsIn(phone, 'A')).complete, true);
  const sail = await plant('Learn to sail', ['Read the wind']);
  const step = sail.steps['Read the wind'];
  phone.env.connect(false);
  const made = await engine.beginSignOut();
  const madeWords = await accountAnswers.signOutWords(engine, made);
  await engine.cancelSignOut();
  const composed = await runner.runComposed([new ChangeStep(sail.tree, step, { description: 'Watch the water' }), new MarkStep(sail.tree, step, 'complete')]);
  const scopes = new Set((await phone.env.device()).activeReplica.entries().slice(2).map((entry) => entry.scope));
  const both = await engine.beginSignOut();
  const bothWords = await accountAnswers.signOutWords(engine, both);
  assert.deepEqual({ made: [made.unsent, madeWords.lead, madeWords.items], composed: composed.kind, scopes: scopes.size,
    both: [both.unsent, bothWords.lead, bothWords.items] }, {
    made: [2, '1 change hasn’t reached your account.', ['Learn to sail · 1 change']],
    composed: 'committed',
    scopes: 2,
    both: [4, '2 changes haven’t reached your account.', ['Learn to sail · 2 changes']],
  });
});

test('a sign-out question that counts nothing, or another product’s change, keeps the shell’s words', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const { phone, engine, plant } = await device(t, { holdsRoadmaps: false });
  assert.equal((await signsIn(phone, 'A')).complete, true);
  phone.env.connect(false);
  const clean = await engine.beginSignOut();
  const cleanWords = await accountAnswers.signOutWords(engine, clean);
  await engine.cancelSignOut();
  await plant('Learn to sail');
  const roadmapOnly = await engine.beginSignOut();
  const foreign = { ...roadmapOnly, unsent: roadmapOnly.unsent + 1, pending: 1, counted: [...roadmapOnly.counted, 'device:journal:claim:digest'] };
  assert.deepEqual({ clean: cleanWords, foreign: await accountAnswers.signOutWords(engine, foreign), mine: (await accountAnswers.signOutWords(engine, roadmapOnly))?.title },
    { clean: null, foreign: null, mine: 'Keep unsent changes?' });
});

for (const choice of ['keep', 'discard']) {
  test(`signing out with ${choice === 'keep' ? 'Keep' : 'Discard'} leaves no landing note, no row saying the device made a roadmap and no told notice on the device`, async (t) => {
    const { forgetReplicaRoom } = await import('../../../src/products/roadmap/accountAnswers.js');
    const { phone, engine } = await device(t, { holdsRoadmaps: false });
    await signsIn(phone, 'A');
    await engine.commit(RoadmapScopes.account, [], { local: { 'landing:t_0000000000000001': note, 'made:t_0000000000000001': {} } });
    globalThis.window.localStorage.setItem('windmill:roadmap:kept-told', JSON.stringify(['notice:g1/0']));
    await engine.finishSignOut({ choice });
    await engine.commit(RoadmapScopes.account, [], { local: { 'landing:t_0000000000000002': note, 'made:t_0000000000000002': {} } });
    const rowsOf = async () => (await phone.env.device()).replicas.map((replica) => [replica.meta.state, replica.device.roadmap ?? {}]);
    const before = await rowsOf();
    await forgetReplicaRoom(engine);
    assert.deepEqual({ before, after: await rowsOf(), told: globalThis.window.localStorage.getItem('windmill:roadmap:kept-told') }, {
      before: choice === 'keep'
        ? [['anon', { 'landing:t_0000000000000002': note, 'made:t_0000000000000002': {} }], ['dormant', { 'landing:t_0000000000000001': note, 'made:t_0000000000000001': {} }]]
        : [['anon', { 'landing:t_0000000000000002': note, 'made:t_0000000000000002': {} }]],
      after: choice === 'keep' ? [['anon', {}], ['dormant', {}]] : [['anon', {}]],
      told: null,
    });
  });
}

// The account sweep, on a browser whose localStorage lists its keys as a browser's does. Each account's other devices reach
// one server.

// A browser's localStorage, which lists its keys as a browser's does.
function keyedStorage() {
  const storage = {};
  Object.defineProperties(storage, {
    getItem: { value: (key) => (Object.hasOwn(storage, key) ? storage[key] : null) },
    setItem: { value: (key, value) => { storage[key] = String(value); } },
    removeItem: { value: (key) => { delete storage[key]; } },
    key: { value: (index) => Object.keys(storage)[index] ?? null },
    length: { get: () => Object.keys(storage).length },
  });
  return storage;
}

const titleOn = (phone, tree) => phone.drawn(RoadmapMeta, RoadmapScopes.tree(tree))[0]?.title ?? null;

// What the browser keeps beside each roadmap's records, planted for `trees`: the legend and both ledgers.
function plantResidue(trees) {
  for (const tree of trees) {
    globalThis.window.localStorage.setItem(`windmill:legend:${tree}`, JSON.stringify({ kinds: [{ id: 'build', label: 'Build' }] }));
    globalThis.window.localStorage.setItem(`windmill:return:${tree}`, JSON.stringify({ completed: ['wind'], at: 1 }));
    globalThis.window.localStorage.setItem(`windmill:milestones:${tree}`, JSON.stringify(['wind']));
  }
}

// The last place standing on `tree`, and what sharing left.
function plantPlace(tree) {
  globalThis.window.localStorage.setItem('windmill:last-place', JSON.stringify({ treeId: tree, layout: 'graph', cameraFormat: 'bubble-168-1', camera: null, selectedId: null, at: 1 }));
  globalThis.window.localStorage.setItem('windmill:shared:t_00000000000000cc', '{}');
  globalThis.window.localStorage.setItem('windmill:card:unit', 'cm');
}

// Every key of the browser's localStorage that holds a roadmap's residue, with each id written as its name.
function residue(names) {
  return Object.keys(globalThis.window.localStorage)
    .filter((key) => /^windmill:(legend|return|milestones|last-place|shared|card)/.test(key))
    .map((key) => Object.entries(names).reduce((text, [id, name]) => text.replace(id, name), key)).sort();
}

for (const answer of ['discard', 'add', 'cancel']) {
  test(`a sign-in answered ${answer === 'cancel' ? 'with Escape' : answer === 'add' ? 'Add' : 'Discard'} ${answer === 'discard' ? 'takes what the browser kept beside the roadmaps its Discard took, once the sign-in completes' : 'keeps what the browser kept beside its roadmaps'}, and leaves every other roadmap’s`, async (t) => {
    const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
    const { phone, engine, plant } = await device(t, { holdsRoadmaps: true });
    globalThis.window.localStorage = keyedStorage();
    const sail = await plant('Learn to sail', ['Read the wind']);
    const other = 't_00000000000000dd';
    plantResidue([sail.tree, other]);
    plantPlace(sail.tree);
    const due = roadmapDue(await signsIn(phone, 'A'));
    const words = await accountAnswers.signInWords(engine, due, () => {});
    words.onStep(answer);
    await tick();
    const asked = residue({ [sail.tree]: 'sail', [other]: 'other' });
    if (answer === 'cancel') await engine.cancelSignIn(engine.knownSession());
    else assert.equal((await signsIn(phone, 'A', { decisions: { roadmap: answer }, counted: { roadmap: due.counted } })).complete, true);
    const kept = ['windmill:card:unit', 'windmill:legend:other', 'windmill:milestones:other', 'windmill:return:other', 'windmill:shared:t_00000000000000cc'];
    const all = [...kept, 'windmill:last-place', 'windmill:legend:sail', 'windmill:milestones:sail', 'windmill:return:sail'].sort();
    assert.deepEqual({ asked, answered: residue({ [sail.tree]: 'sail', [other]: 'other' }), state: engine.getSnapshot().state },
      { asked: all, answered: answer === 'discard' ? kept : all, state: answer === 'cancel' ? 'anon' : 'bound' });
  });
}

for (const leaving of ['keep', 'discard', 'closure']) {
  test(`${leaving === 'closure' ? 'an account’s closure' : `a sign-out with ${leaving === 'keep' ? 'Keep' : 'Discard'}`} leaves no legend, ledger, last place or share residue of the account’s roadmaps in localStorage, and the anonymous roadmaps’ stay`, async (t) => {
    const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
    browserWith();
    globalThis.window.localStorage = keyedStorage();
    const phone = await open(t);
    const { engine, runner } = phone;
    phone.env.connect(false);
    const made = await runner.runAct(new CreateRoadmap('Learn to swim'));
    const mine = String(made.result.tree);
    plantResidue([mine, 't_00000000000000a1']);
    plantPlace(mine);
    const before = residue({ [mine]: 'mine', t_00000000000000a1: 'other' });

    if (leaving === 'closure') await engine.recordAccountClosure('A', 'session-a');
    assert.equal((await engine.finishSignOut({ choice: leaving === 'keep' ? 'keep' : 'discard' })).complete, true);
    const signedOut = await runner.runAct(new CreateRoadmap('Learn to float'));
    plantResidue([String(signedOut.result.tree)]);
    await accountAnswers.forgetReplicaRoom(engine);

    assert.deepEqual({ before, after: residue({ [mine]: 'mine', t_00000000000000a1: 'other', [String(signedOut.result.tree)]: 'float' }) }, {
      before: ['windmill:card:unit', 'windmill:last-place', 'windmill:legend:mine', 'windmill:legend:other', 'windmill:milestones:mine',
        'windmill:milestones:other', 'windmill:return:mine', 'windmill:return:other', 'windmill:shared:t_00000000000000cc'],
      after: ['windmill:legend:float', 'windmill:milestones:float', 'windmill:return:float'],
    });
  });
}

test('signed out, work on another’s public roadmap is named by its changes as this browser showed it, never by the name another account’s replica holds on this shared browser, and the Discard takes what it named', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const owner = await open(t);
  const made = await owner.runner.runAct(new CreateRoadmap('Open water', { steps: [{ key: 'float', label: 'Float' }], links: [] }));
  const tree = String(made.result.tree);
  assert.equal((await owner.runner.runAct(new SetVisibility(tree, 'public'))).kind, 'committed');
  await owner.send();

  const shared = await owner.device();
  const { engine, runner } = shared;
  await engine.subscribe(RoadmapScopes.tree(tree));
  await shared.hear();
  assert.equal(titleOn(shared, tree), 'Open water');
  shared.env.connect(false);
  assert.equal((await runner.runAct(new WriteRoadmap(tree, { title: 'Secret plan' }))).kind, 'committed');
  assert.equal((await engine.finishSignOut({ choice: 'keep' })).complete, true);

  shared.account = null;
  shared.env.connect(true);
  await engine.subscribe(RoadmapScopes.tree(tree));
  await shared.hear();
  assert.equal(titleOn(shared, tree), 'Open water');
  assert.equal((await runner.runAct(Complete(tree, made.result.steps.float))).kind, 'committed');
  assert.equal((await runner.runAct(new CreateRoadmap('Learn to sail'))).kind, 'committed');

  const other = await owner.device('B');
  assert.equal((await other.runner.runAct(new CreateRoadmap('Learn to knit'))).kind, 'committed');
  await other.send();

  const due = roadmapDue(await signsIn(shared, 'B'));
  const words = await accountAnswers.signInWords(engine, due, () => {});
  const { replicas } = await shared.env.device();
  assert.deepEqual({ dormant: replicas.some((replica) => replica.meta.state === 'dormant' && JSON.stringify(replica.outbox).includes('Secret plan')),
    adoption: accountAnswers.adoptionAnswer(engine, due), lead: words.lead, items: words.items, note: words.note, secret: JSON.stringify(words).includes('Secret plan') }, {
    dormant: true, adoption: null, lead: '1 roadmap on this browser can join your account.', items: ['Open water · 1 change', 'Learn to sail'],
    note: 'Choosing Discard removes this browser roadmap.', secret: false,
  });
  assert.equal((await signsIn(shared, 'B', { decisions: { roadmap: 'discard' }, counted: { roadmap: due.counted } })).complete, true);
  assert.deepEqual((await shared.env.device()).activeReplica.entries(), []);
});

// Coach's records, made signed out and taken through each answer to the account and a second browser of it.

// A pending proposal about `tree` on Coach's answer, minted as Coach's tool host mints one: a rename of `step`, its base
// left empty, since nothing here applies it.
/** @param {Harness['runner']} runner @param {string} tree @param {string} step @param {{ thread: Id<any>, coach: Id<any> }} turn */
function proposed(runner, tree, step, { thread, coach }) {
  return runner.runAct(new MintProposal({ proposal: runner.mint(CoachProposal), treeId: tree, thread, message: coach,
    changes: [{ op: 'rename', nodeId: step, label: 'Read the wind well' }], base: [] }));
}

// What a browser draws of Coach: each conversation, by what it is about, with who said what and the state Coach's turn
// stands in; each proposal with its roadmap and state; and how many turns this browser holds marked as running.
function coachOf(phone) {
  return phone.runner.read(RoadmapScopes.account, (read) => ({
    conversations: read.repository(CoachThread).all('drawn').map((thread) => ({ about: thread.treeId,
      said: Conversation.read(read, thread.id).messages.map((message) => [message.role, message.text, message.isCoach ? message.state : null]) }))
      .sort((a, b) => String(a.about).localeCompare(String(b.about))),
    proposals: read.repository(CoachProposal).all('drawn').map((proposal) => ({ about: proposal.treeId, state: proposal.state })),
    marks: Object.keys(read.devices('runningTurn:')).length,
  }));
}

for (const answer of ['add', 'discard']) {
  test(`signed out, a conversation and a pending proposal about a roadmap made here, and a turn still running: ${answer === 'add'
    ? 'Add takes them to the account, where a second browser draws them, the proposal still pending'
    : 'Discard takes them from the browser with the turn’s mark, and the account never holds them'}`, async (t) => {
    const other = await open(t);
    assert.equal((await other.runner.runAct(new CreateRoadmap('Learn to row'))).kind, 'committed');
    await other.send();

    const here = await other.device(null);
    const { runner } = here;
    const made = await runner.runAct(new CreateRoadmap('Learn to sail', { steps: [{ key: 'wind', label: 'Read the wind' }], links: [] }));
    const sail = String(made.result.tree);
    const turn = await answered(runner, sail);
    assert.equal((await proposed(runner, sail, String(made.result.steps.wind), turn)).kind, 'committed');
    assert.equal((await runner.runAct(new OpenTurn({ about: { treeId: null }, question: 'And after that?' }))).kind, 'committed');
    const before = coachOf(here);

    const due = roadmapDue(await signsIn(here, 'A'));
    assert.equal((await signsIn(here, 'A', { decisions: { roadmap: answer }, counted: { roadmap: due.counted } })).complete, true);
    await here.send();
    const second = await other.device();
    await second.hear();
    const none = { conversations: [], proposals: [], marks: 0 };
    assert.deepEqual({ before, here: coachOf(here), second: coachOf(second), listed: second.drawn(Roadmap).length }, {
      before: {
        conversations: [
          { about: null, said: [['person', 'And after that?', null], ['coach', '', 'running']] },
          { about: sail, said: [['person', 'Where do I start?', null], ['coach', 'Read the wind.', 'completed']] },
        ],
        proposals: [{ about: sail, state: 'pending' }],
        marks: 1,
      },
      here: answer === 'add' ? before : none,
      second: answer === 'add' ? { ...before, marks: 0 } : none,
      listed: answer === 'add' ? 2 : 1,
    });
  });
}

test('signed out, a conversation beside work on another’s public roadmap: the question counts the browser’s roadmaps, its conversations and the changes to another’s roadmap (10.4)', async (t) => {
  const accountAnswers = await import('../../../src/products/roadmap/accountAnswers.js');
  const owner = await open(t);
  const made = await owner.runner.runAct(new CreateRoadmap('Open water', { steps: [{ key: 'float', label: 'Float' }], links: [] }));
  const water = String(made.result.tree);
  assert.equal((await owner.runner.runAct(new SetVisibility(water, 'public'))).kind, 'committed');
  await owner.send();

  const here = await owner.device(null);
  const { engine, runner } = here;
  await engine.subscribe(RoadmapScopes.tree(water));
  await here.hear();
  assert.equal(titleOn(here, water), 'Open water');
  assert.equal((await runner.runAct(Complete(water, made.result.steps.float))).kind, 'committed');
  const sail = await runner.runAct(new CreateRoadmap('Learn to sail'));
  await answered(runner, String(sail.result.tree));

  const holder = await owner.device('B');
  assert.equal((await holder.runner.runAct(new CreateRoadmap('Learn to knit'))).kind, 'committed');
  await holder.send();

  const due = roadmapDue(await signsIn(here, 'B'));
  const words = await accountAnswers.signInWords(engine, due, () => {});
  assert.deepEqual({ lead: words.lead, items: words.items, note: words.note, discard: words.discard }, {
    lead: 'This browser has 1 roadmap, 1 conversation, and 1 change from before you signed in. Your account already has roadmaps. Add them, or discard them from this browser.',
    items: [],
    note: null,
    discard: { title: 'Discard 1 roadmap, 1 conversation, and 1 change?', body: 'They are deleted from this browser. You can’t undo this.' },
  });
});

// The device rows Coach keeps, by kind, in every replica of the browser, a dormant one's included.
const coachRows = async (phone) => (await phone.env.device()).replicas.flatMap((replica) => Object.keys(replica.device.roadmap ?? {}))
  .filter((key) => /^(runningTurn|picture):/.test(key)).map((key) => key.split(':')[0]).sort();

// A question asked with a photo, its turn left running: the turn's mark and the photo's row stand on the device.
async function askedWithPhoto(runner, tree) {
  const copy = { mediaType: 'image/jpeg', width: 4, height: 3, data: '/9j/4AAQ' };
  const row = CoachPictureRow.of('picture0001', copy, copy);
  const opened = await runner.runAct(new OpenTurn({ about: { treeId: tree }, question: 'What knot is this?', pictures: [row.picture], kept: { [row.id]: row.json } }));
  assert.equal(opened.kind, 'committed');
  return new Id(opened.result.coach, CoachMessage);
}

test('a sign-in’s Discard takes roadmap’s device rows from the browser with the signed-out work, a running turn’s mark and a photo’s row among them: no replica of the device keeps one (Roadmap Coach §11)', async (t) => {
  const other = await open(t);
  assert.equal((await other.runner.runAct(new CreateRoadmap('Learn to row'))).kind, 'committed');
  await other.send();

  const here = await other.device(null);
  const made = await here.runner.runAct(new CreateRoadmap('Learn to sail'));
  await askedWithPhoto(here.runner, String(made.result.tree));
  const before = await coachRows(here);

  const due = roadmapDue(await signsIn(here, 'A'));
  assert.equal((await signsIn(here, 'A', { decisions: { roadmap: 'discard' }, counted: { roadmap: due.counted } })).complete, true);
  assert.deepEqual({ before, after: await coachRows(here), seat: here.engine.getSnapshot().state, conversations: coachOf(here).conversations },
    { before: ['picture', 'runningTurn'], after: [], seat: 'bound', conversations: [] });
});

test('a sign-out ends each turn the browser marks before it sends what it holds, its finish takes Coach’s rows from the account’s replica, and a browser that keeps none loads nothing of Coach', async (t) => {
  const { roadmapRoutes: { sync } } = await import('../../../src/products/roadmap/routes.js');
  const phone = await open(t);
  const { engine, runner } = phone;
  const made = await runner.runAct(new CreateRoadmap('Learn to sail'));
  assert.deepEqual([sync.signOutForgets(engine), sync.signOutBegins(engine), sync.seatWillChange(engine)], [null, null, null],
    'with no row of Coach’s each hook answers at once, so none loads a module');
  const coach = await askedWithPhoto(runner, String(made.result.tree));
  await phone.send();
  await sync.seatWillChange(engine);
  const state = () => runner.read(RoadmapScopes.account, (read) => read.repository(CoachMessage).find(coach, 'drawn').state);
  const untouched = state();
  await sync.signOutBegins(engine);
  const forgets = await sync.signOutForgets(engine);
  assert.deepEqual({ untouched, ended: state(), rows: await coachRows(phone), forgets }, { untouched: 'running', ended: 'interrupted', rows: ['picture'], forgets: ['picture:picture0001'] },
    'no page runs the turn, so a seat about to change leaves it to the sign-out, which ends it as its record holds it');
  await phone.send();
  phone.env.connect(false);
  await engine.beginSignOut();
  assert.equal((await engine.finishSignOut({ choice: 'keep', forgetDeviceRows: { roadmap: forgets } })).complete, true);
  assert.deepEqual(await coachRows(phone), []);
});
