import test from 'node:test';
import assert from 'node:assert/strict';

import { DeviceSeat, ProductQuestions, SEAT_WILL_CHANGE_MS, restoredDeviceHolder } from '../../../src/shell/auth/accountChange.js';
import { joinedSignOut } from '../../../src/shell/auth/replicaTransitions.js';
import { SyncReplicas } from '../../../src/platform/sync/session.js';
import { StoreName } from '../../../src/platform/sync/store.js';
import { FakeTimers, tick, until } from '../../platform/sync/fakes.js';

const A = { id: 'u_A', email: 'a@example.com' };
const B = { id: 'u_B', email: 'b@example.com' };

function recorder(id) {
  const calls = [];
  return { product: { id, forgetDevice: (change) => calls.push(change) }, calls };
}

// One replica of the device as the seat and the questions reach it: serving the products `served`, its engine `engine`.
function replica(served, engine = {}) {
  return { products: served, engine, storeName: new StoreName(served.join('-') || 'nothing'), serves: (product) => served.includes(product),
    subscribe: () => () => {}, getSnapshot: () => ({}) };
}

// The device's replicas when one replica serves every one of `products`.
function servingAll(products, engine) {
  return new SyncReplicas([replica(products.map((product) => product.id), engine)]);
}

test('a cold boot that cannot reach the server is nobody — no account, and not confirmed', () => {
  const seat = new DeviceSeat([], servingAll([]));

  assert.deepEqual(seat.receive(undefined), { status: 'ghost', user: null, account: null, confirmed: false });
  assert.equal(seat.account, null);
  assert.equal(seat.confirmed, false);
});

test('one successful answer confirms the load, and that is when the account exists', () => {
  const seat = new DeviceSeat([], servingAll([]));

  seat.receive(undefined);
  assert.deepEqual(seat.receive(A), { status: 'signed-in', user: A, account: A, confirmed: true });
  assert.equal(seat.account, A);
  assert.equal(seat.confirmed, true);
});

test('a blip after confirmation changes nothing at all — the confirmed account stays', () => {
  const seat = new DeviceSeat([], servingAll([]));
  seat.receive(A);

  assert.equal(seat.receive(undefined), null);
  assert.equal(seat.account, A);
  assert.equal(seat.confirmed, true);
});

test('a real 401 removes session authority and retains the previous device owner', () => {
  const seat = new DeviceSeat([], servingAll([]));
  seat.receive(A);

  assert.deepEqual(seat.receive(null), { status: 'ghost', user: null, account: null, confirmed: true });
  assert.equal(seat.account, null);
  assert.equal(seat.previousAccount, 'u_A');
  assert.equal(seat.lapsed, true);
});

test('a sign-out forgets the device — every product hears the same change', () => {
  const roadmap = recorder('roadmap');
  const journal = recorder('journal');
  const seat = new DeviceSeat([roadmap.product, journal.product], servingAll([roadmap.product, journal.product]));
  seat.receive(A);

  seat.receive(null, { signedOut: true });
  assert.deepEqual(roadmap.calls, [{ previous: 'u_A', next: null }]);
  assert.deepEqual(journal.calls, [{ previous: 'u_A', next: null }]);
});

test('an account switch this tab only learned about forgets the device too', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));
  seat.receive(A);

  seat.receive(B);
  assert.deepEqual(roadmap.calls, [{ previous: 'u_A', next: 'u_B' }]);
});

test('ghost → signed-in is the claim, not a change — nothing is forgotten', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));

  seat.receive(null);
  seat.receive(A);
  assert.deepEqual(roadmap.calls, []);
});

test('the same account answering again is not a change', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));

  seat.receive(A);
  seat.receive(A);
  seat.receive(A);
  assert.deepEqual(roadmap.calls, []);
});

test('a boot with no network, then a real answer, forgets nothing — no account was ever handed out', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));

  seat.receive(undefined);
  seat.receive(B);
  assert.deepEqual(roadmap.calls, []);
});

test('a blip between two confirmed answers does not break the change that follows it', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));

  seat.receive(A);
  seat.receive(undefined);
  seat.receive(null, { signedOut: true });
  assert.deepEqual(roadmap.calls, [{ previous: 'u_A', next: null }]);
});

test('one product throwing neither stops the others nor throws at the caller — sign-out completes', async () => {
  const broken = { id: 'broken', forgetDevice: () => { throw new Error('indexedDB is gone'); } };
  const rejecting = { id: 'rejecting', forgetDevice: async () => { throw new Error('deleteDatabase blocked'); } };
  const hanging = { id: 'hanging', forgetDevice: () => new Promise(() => {}) };
  const roadmap = recorder('roadmap');
  const products = [broken, rejecting, hanging, roadmap.product];
  const seat = new DeviceSeat(products, servingAll(products));
  seat.receive(A);

  const complaints = [];
  const realError = console.error;
  console.error = (...args) => complaints.push(args[0]);
  try {
    assert.deepEqual(seat.receive(null, { signedOut: true }), { status: 'ghost', user: null, account: null, confirmed: true });
    await Promise.resolve();  // the rejected cleanup is caught a microtask later, not inline
    await Promise.resolve();
  } finally {
    console.error = realError;
  }
  assert.deepEqual(roadmap.calls, [{ previous: 'u_A', next: null }]);
  assert.equal(complaints.length, 2);
});

test('a product that keeps nothing on the device is simply skipped', () => {
  const seat = new DeviceSeat([{ id: 'nothing-to-forget' }], servingAll([{ id: 'nothing-to-forget' }]));
  seat.receive(A);
  assert.deepEqual(seat.receive(B), { status: 'signed-in', user: B, account: B, confirmed: true });
});

for (const returning of [A, B]) {
  test(`a lapse retains unsynced device work until ${returning.id} signs in`, () => {
    const roadmap = recorder('roadmap');
    const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));
    seat.receive(A);
    seat.receive(null);
    seat.receive(null);
    seat.receive(undefined);
    assert.deepEqual(roadmap.calls, []);
    assert.equal(seat.lapsed, true);
    assert.equal(seat.previousAccount, A.id);
    assert.deepEqual(seat.receive(returning), { status: 'signed-in', user: returning, account: returning, confirmed: true });
    assert.deepEqual(roadmap.calls, returning === A ? [] : [{ previous: A.id, next: B.id }]);
    assert.equal(seat.lapsed, false);
  });
}

test('explicit sign-out after a lapse clears the remembered account and forgets once', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));
  seat.receive(A);
  seat.receive(null);
  seat.receive(null, { signedOut: true });
  seat.receive(null);
  assert.deepEqual(roadmap.calls, [{ previous: A.id, next: null }]);
  assert.equal(seat.previousAccount, null);
  assert.equal(seat.lapsed, false);
});


test('restoring the durable holder grants no session authority and cannot replace a confirmed answer', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], servingAll([roadmap.product]));
  seat.restoreHolder({ device: { meta: {}, activeReplica: { meta: { state: 'bound', account: A.id } } } });
  assert.deepEqual({ previous: seat.previousAccount, account: seat.account, confirmed: seat.confirmed, lapsed: seat.lapsed },
    { previous: A.id, account: null, confirmed: false, lapsed: false });
  assert.deepEqual(seat.receive(undefined), { status: 'ghost', user: null, account: null, confirmed: false });
  assert.deepEqual(roadmap.calls, []);
  seat.receive(A);
  seat.restoreHolder({ device: { meta: {}, activeReplica: { meta: { state: 'bound', account: B.id } } } });
  assert.equal(seat.previousAccount, A.id);
  assert.equal(seat.account, A);
  assert.deepEqual(roadmap.calls, []);
});

for (const guard of ['none', 'anon', 'dormant', 'closed', 'signingOut', 'signOut', 'deviceCleanup', 'clearCredential', 'closingAccount']) {
  test(`the shell's restored-holder rule excludes ${guard} from device authority`, () => {
    let engine = { device: { meta: {}, activeReplica: { meta: { state: 'bound', account: A.id } } } };
    if (guard === 'none') engine = null;
    else if (guard === 'anon' || guard === 'dormant') engine.device.activeReplica.meta.state = guard;
    else if (guard === 'closed' || guard === 'signingOut') engine[guard] = true;
    else engine.device.meta[guard] = { account: A.id };
    const seat = new DeviceSeat([], servingAll([]));
    seat.restoreHolder(engine);
    assert.equal(restoredDeviceHolder(engine), null);
    assert.deepEqual({ previous: seat.previousAccount, account: seat.account, confirmed: seat.confirmed, lapsed: seat.lapsed },
      { previous: null, account: null, confirmed: false, lapsed: false });
  });
}

test('the seat tells every replica\'s engine whose credential each read found, and a tell that throws is reported once a page while the reads go on', async () => {
  const told = [], reported = [];
  let failing = false;
  const engine = (name) => ({ credentialHeld: async (held) => {
    told.push([name, held]);
    if (failing) throw new Error('store closed');
  } });
  const replicas = new SyncReplicas([replica(['journal'], engine('shared')), replica(['probe'], engine('probe'))]);
  const seat = new DeviceSeat([], replicas, { reportCredential: (error) => reported.push(error.message) });

  await seat.tellCredential(A);
  await seat.tellCredential(undefined);
  failing = true;
  await seat.tellCredential(null);
  await seat.tellCredential(B);

  assert.deepEqual({ told, reported }, {
    told: [['shared', 'u_A'], ['probe', 'u_A'], ['shared', undefined], ['probe', undefined], ['shared', null], ['probe', null],
      ['shared', 'u_B'], ['probe', 'u_B']],
    reported: ['store closed'],
  });
});

test('each product hears an account change with its own replica\'s engine, and a replica\'s cleanup reaches only its products', async () => {
  const heard = [];
  const product = (id) => ({ id, forgetDevice: (change, engine) => heard.push([id, change.next, engine]) });
  const products = [product('roadmap'), product('journal'), product('probe')];
  const shared = replica(['roadmap', 'journal'], 'shared engine');
  const rails = replica(['probe'], 'probe engine');
  const seat = new DeviceSeat(products, new SyncReplicas([shared, rails]));
  seat.receive(A);

  seat.receive(B);
  await seat.finishDeviceCleanup({ previous: 'u_B', next: null }, rails);

  assert.deepEqual(heard, [
    ['roadmap', 'u_B', 'shared engine'], ['journal', 'u_B', 'shared engine'], ['probe', 'u_B', 'probe engine'],
    ['probe', null, 'probe engine'],
  ]);
});

test('before a replica\'s seat changes the hooks of the products it serves run in rail order, one at a time; one that throws or outlasts its bound is reported and the seat changes on', async () => {
  const timers = new FakeTimers();
  const ran = [], reported = [];
  const products = [
    { id: 'roadmap' },
    { id: 'journal', sync: { seatWillChange: async (engine) => { ran.push(['journal', engine]); throw new Error('journal hook'); } } },
    { id: 'hanging', sync: { seatWillChange: (engine) => { ran.push(['hanging', engine]); return new Promise(() => {}); } } },
    { id: 'gym', sync: { seatWillChange: (engine) => { ran.push(['gym', engine]); } } },
    { id: 'probe', sync: { seatWillChange: (engine) => { ran.push(['probe', engine]); } } },
  ];
  const changing = replica(['roadmap', 'journal', 'hanging', 'gym'], 'engine');
  const replicas = new SyncReplicas([changing, replica(['probe'], 'probe engine')]);
  const seat = new DeviceSeat(products, replicas, { timers, reportWillChange: (product, outcome, error) => reported.push([product, outcome, error?.message ?? null]) });
  let changed = false;
  const willChange = seat.willChange(changing).then(() => { changed = true; });
  await until(() => ran.length === 2);
  timers.advance(SEAT_WILL_CHANGE_MS - 1);
  for (let turn = 0; turn < 10; turn++) await tick();
  assert.deepEqual({ ran, changed }, { ran: [['journal', 'engine'], ['hanging', 'engine']], changed: false }, 'the next waits on the one before');
  timers.advance(1);
  await willChange;
  assert.deepEqual({ ran, reported, pending: timers.tasks.size }, {
    ran: [['journal', 'engine'], ['hanging', 'engine'], ['gym', 'engine']],
    reported: [['journal', 'failed', 'journal hook'], ['hanging', 'timeout', null]],
    pending: 0,
  });
});

test('a product hook that throws is asked of as one that says nothing, and each throw reports the question it was asked and the product', async () => {
  const thrown = new Error('the product chunk did not load');
  const broken = { id: 'broken', sync: {
    signedOutWork: { type: 'page', counted: (count) => `${count} ${count === 1 ? 'page' : 'pages'}`, many: 'pages' },
    adoptionAnswer: async () => { throw thrown; },
    adoptionCount: () => { throw thrown; },
    signInWords: async () => { throw thrown; },
    signOutWords: () => { throw thrown; },
  } };
  const wording = { id: 'wording', sync: { signOutWords: async () => ({ title: 'Sign out?' }) } };
  const reported = [];
  const replicas = servingAll([broken, wording]);
  const questions = new ProductQuestions([broken, wording], (question, product, error) => reported.push([question, product, error]));
  const due = { kind: 'signed-out', product: 'broken', count: { page: 1 }, counted: ['p1'] };
  const question = joinedSignOut([{ session: replicas.seat, question: { complete: false, unsent: 0, ready: 0, sent: 0, counted: [] } }]);
  const answer = await questions.adoptionAnswer({}, due);
  const { onStep: told, ...words } = await questions.signInWords({}, due);
  const { words: { onStep, ...worded }, ...signOut } = await questions.signOutWords(question);
  const alone = new ProductQuestions([broken], (asked, product, error) => reported.push([asked, product, error]));
  assert.deepEqual({
    answer, words, told: typeof told,
    signOut: { ...signOut, words: worded, told: typeof onStep },
    alone: await alone.signOutWords(question),
  }, { answer: undefined, told: 'function',
    words: { title: 'Add to your account?', lead: 'This browser has 1 page from before you signed in. Your account already has pages.',
      items: [{ label: '1 page' }], note: 'Add it, or discard it from this browser.',
      discard: { title: 'Discard 1 page?', body: 'It is deleted from this browser. You can’t undo this.' } },
    signOut: { ...question, words: { title: 'Sign out?' }, told: 'function' }, alone: question });
  assert.deepEqual(reported, [['adoption', 'broken', thrown], ['signin', 'broken', thrown], ['signin', 'broken', thrown], ['signout', 'broken', thrown],
    ['signout', 'broken', thrown]]);
});

test('a product whose sign-out notice or whose words\' steps throw is heard as one that says nothing there, and each throw reports the question it was asked and the product', async () => {
  const thrown = new Error('the product chunk did not load');
  const notice = { line: 'A draft only this tab holds will be discarded.', download: { label: 'Download draft' } };
  const steps = [];
  const broken = { id: 'broken', signOutNotice: () => { throw thrown; },
    sync: { signInWords: async () => ({ title: 'Add?', onStep: () => { throw thrown; } }) } };
  const drafting = { id: 'drafting', signOutNotice: () => notice,
    sync: { signOutWords: async () => ({ title: 'Sign out?', onStep: (step) => steps.push(step) }) } };
  const reported = [];
  const products = [broken, drafting, { id: 'quiet', signOutNotice: () => null }];
  const replicas = servingAll(products);
  const questions = new ProductQuestions(products, (question, product, error) => reported.push([question, product, error]));
  const notices = questions.signOutNotices();
  const signIn = await questions.signInWords({}, { kind: 'signed-out', product: 'broken', count: {}, counted: [] });
  const signOut = await questions.signOutWords(joinedSignOut([{ session: replicas.seat, question: { unsent: 0, counted: [] } }]));
  signIn.onStep('shown');
  signOut.words.onStep('keep');
  assert.deepEqual({ notices, steps, reported, titles: [signIn.title, signOut.words.title] },
    { notices: [notice], steps: ['keep'], reported: [['notice', 'broken', thrown], ['step', 'broken', thrown]], titles: ['Add?', 'Sign out?'] });
});

test('what products say passes through unchanged, each step told back to it, and a product with no hook leaves the question to the engine and the shell', async () => {
  const steps = [];
  const said = { title: 'Add your pages?' };
  const journal = { id: 'journal', sync: { adoptionAnswer: () => 'add', signInWords: async () => ({ ...said, onStep: (step) => steps.push(step) }) } };
  const reported = [];
  const replicas = servingAll([journal, { id: 'gym' }]);
  const questions = new ProductQuestions([journal, { id: 'gym' }], (question) => reported.push(question));
  const due = (product) => ({ kind: 'signed-out', product, count: {}, counted: ['one'] });
  const signedOut = joinedSignOut([{ session: replicas.seat, question: { unsent: 0, counted: [] } }]);
  const { onStep, ...words } = await questions.signInWords({}, due('journal'));
  onStep('shown');
  const { onStep: quiet, ...shell } = await questions.signInWords({}, due('gym'));
  quiet('shown');
  assert.deepEqual({
    journal: [await questions.adoptionAnswer({}, due('journal')), words],
    gym: [await questions.adoptionAnswer({}, due('gym')), shell],
    signOut: await questions.signOutWords(signedOut),
    steps,
    reported,
  }, {
    journal: ['add', said],
    gym: [undefined, { title: 'Add to your account?',
      lead: 'This browser has 1 change from before you signed in. Your account already has work of its own.', items: [{ label: '1 change' }],
      note: 'Add it, or discard it from this browser.', discard: { title: 'Discard 1 change?', body: 'It is deleted from this browser. You can’t undo this.' } }],
    signOut: signedOut, steps: ['shown'], reported: [],
  });
});

test('the shell asks in 7d’s words around what a product counts: kind by kind with what names each, or by its one noun beside its unsaved changes', async () => {
  const steps = [];
  const gym = { id: 'gym', sync: { signInWork: () => ({ total: 6, held: 'training', onStep: (step) => steps.push(step), items: [
    { label: '1 workout', detail: 'Push day · today' }, { label: '2 routines', detail: 'Push day · Pull day' }, { label: '3 weigh-ins', detail: 'since 18 Nov' }] }) } };
  const journal = { id: 'journal', sync: { adoptionCount: () => 2,
    signedOutWork: { type: 'page', counted: (count) => `${count} ${count === 1 ? 'page' : 'pages'}`, many: 'pages' } } };
  const questions = new ProductQuestions([gym, journal]);
  const { onStep, ...counted } = await questions.signInWords({}, { kind: 'signed-out', product: 'gym', count: {}, counted: ['g1'] });
  onStep('add');
  const { onStep: _, ...pages } = await questions.signInWords({}, { kind: 'signed-out', product: 'journal', count: { page: 3 }, counted: ['j1', 'd1'], pending: 1 });
  assert.deepEqual({ counted, pages, steps }, {
    counted: { title: 'Add to your account?',
      lead: 'This browser has 1 workout, 2 routines, and 3 weigh-ins from before you signed in. Your account already has training.',
      items: [{ label: '1 workout', detail: 'Push day · today' }, { label: '2 routines', detail: 'Push day · Pull day' }, { label: '3 weigh-ins', detail: 'since 18 Nov' }],
      note: 'Add them, or discard them from this browser.',
      discard: { title: 'Discard 1 workout, 2 routines, and 3 weigh-ins?', body: 'They are deleted from this browser. You can’t undo this.' } },
    pages: { title: 'Add to your account?',
      lead: 'This browser has 2 pages and 1 unsaved change from before you signed in. Your account already has pages.',
      items: [{ label: '2 pages' }, { label: '1 unsaved change' }], note: 'Add them, or discard them from this browser.',
      discard: { title: 'Discard 2 pages and 1 unsaved change?', body: 'They are deleted from this browser. You can’t undo this.' } },
    steps: ['add'],
  });
});

test('a sign-out reaching two replicas asks once for the work they hold together, in the words of the product whose replica holds it all', async () => {
  const worded = [];
  const journal = { id: 'journal', sync: { signOutWords: (engine, question) => {
    worded.push([engine, question.counted]);
    return { title: 'Sign out of your pages?' };
  } } };
  const probe = { id: 'probe', sync: { signOutWords: (engine, question) => {
    worded.push([engine, question.counted]);
    return { title: 'Sign out of the probe?' };
  } } };
  const shared = replica(['journal'], 'shared engine');
  const rails = replica(['probe'], 'probe engine');
  const questions = new ProductQuestions([journal, probe]);
  const sharedWork = { complete: false, unsent: 2, ready: 1, sent: 1, counted: ['j1', 'j2'], pending: 1 };
  const railsWork = (unsent) => ({ complete: false, unsent, ready: unsent, sent: 0, counted: unsent ? ['p1'] : [] });

  const both = await questions.signOutWords(joinedSignOut([{ session: shared, question: sharedWork }, { session: rails, question: railsWork(1) }]));
  const sharedAlone = await questions.signOutWords(joinedSignOut([{ session: shared, question: sharedWork }, { session: rails, question: railsWork(0) }]));

  assert.deepEqual({
    both: { ...both, parts: both.parts.length },
    sharedAlone: { title: sharedAlone.words.title, unsent: sharedAlone.unsent, counted: sharedAlone.counted },
    worded,
  }, {
    both: { complete: false, unsent: 3, ready: 2, sent: 1, counted: ['j1', 'j2', 'p1'], pending: 1, parts: 2 },
    sharedAlone: { title: 'Sign out of your pages?', unsent: 2, counted: ['j1', 'j2'] },
    worded: [['shared engine', ['j1', 'j2']]],
  });
});
