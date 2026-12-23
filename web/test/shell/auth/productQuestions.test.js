import test from 'node:test';
import assert from 'node:assert/strict';

import { ProductQuestions } from '../../../src/shell/auth/productQuestions.js';
import { joinedSignOut } from '../../../src/shell/auth/replicaTransitions.js';

// The replica of `product` as the questions reach it, its engine `engine`.
function replica(product, engine = {}) {
  return { product, engine, pushedReplicaKey: `${product}Replica`, subscribe: () => () => {}, getSnapshot: () => ({}) };
}

test('a product hook that throws is asked of as one that says nothing, and each throw reports the question it was asked and the product', async () => {
  const thrown = new Error('the product chunk did not load');
  const broken = { id: 'broken', sync: {
    signedOutWork: { type: 'page', counted: (count) => `${count} ${count === 1 ? 'page' : 'pages'}`, many: 'pages' },
    adoptionAnswer: async () => { throw thrown; },
    adoptionCount: () => { throw thrown; },
    signInWords: async () => { throw thrown; },
    signInWork: async () => { throw thrown; },
    signOutBegins: async () => { throw thrown; },
    signOutForgets: async () => { throw thrown; },
    signOutWords: () => { throw thrown; },
  } };
  const reported = [];
  const session = replica('broken');
  const questions = new ProductQuestions([broken], (question, product, error) => reported.push([question, product, error]));
  const part = { session, question: { kind: 'signed-out', product: 'broken', count: { page: 1 }, counted: ['p1'] } };
  const signOut = joinedSignOut([{ session, question: { complete: false, unsent: 0, ready: 0, sent: 0, counted: [] } }]);

  const answer = await questions.adoptionAnswer(part);
  const { onStep, ...words } = await questions.signInWords([part]);
  await questions.signOutBegins(session);
  const forgets = await questions.signOutForgets(session);

  assert.deepEqual({ answer, words, told: typeof onStep, forgets, signOut: await questions.signOutWords(signOut) }, {
    answer: undefined,
    words: { title: 'Add to your account?', lead: 'This browser has 1 page from before you signed in. Your account already has pages.',
      items: [{ label: '1 page' }], note: 'Add it, or discard it from this browser.',
      discard: { title: 'Discard 1 page?', body: 'It is deleted from this browser. You can’t undo this.' } },
    told: 'function',
    forgets: {},
    signOut,
  });
  assert.deepEqual(reported, ['adoption', 'signin', 'signin', 'signin', 'begin', 'forget', 'signout'].map((question) => [question, 'broken', thrown]));
});

test('a product whose sign-out notice or whose words\' steps throw is heard as one that says nothing there, and each throw reports the question it was asked and the product', async () => {
  const thrown = new Error('the product chunk did not load');
  const notice = { line: 'A draft only this tab holds will be discarded.', download: { label: 'Download draft' } };
  const steps = [], reported = [];
  const broken = { id: 'broken', signOutNotice: () => { throw thrown; },
    sync: { signInWords: async () => ({ title: 'Add?', onStep: () => { throw thrown; } }) } };
  const drafting = { id: 'drafting', signOutNotice: () => notice,
    sync: { signOutWords: async () => ({ title: 'Sign out?', onStep: (step) => steps.push(step) }) } };
  const questions = new ProductQuestions([broken, drafting, { id: 'quiet', signOutNotice: () => null }],
    (question, product, error) => reported.push([question, product, error]));

  const notices = questions.signOutNotices();
  const signIn = await questions.signInWords([{ session: replica('broken'), question: { kind: 'signed-out', product: 'broken', count: {}, counted: [] } }]);
  const signOut = await questions.signOutWords(joinedSignOut([{ session: replica('drafting'), question: { unsent: 0, counted: [] } }]));
  signIn.onStep('shown');
  signOut.words.onStep('keep');

  assert.deepEqual({ notices, steps, reported, titles: [signIn.title, signOut.words.title] },
    { notices: [notice], steps: ['keep'], reported: [['notice', 'broken', thrown], ['step', 'broken', thrown]], titles: ['Add?', 'Sign out?'] });
});

test('what products say passes through unchanged, asked with their own replica\'s engine, each step told back to it, and a product with no hook leaves the question to the engine and the shell', async () => {
  const steps = [], asked = [], reported = [];
  const said = { title: 'Add your pages?' };
  const journal = { id: 'journal', sync: {
    adoptionAnswer: (engine, question) => { asked.push(['adoption', engine, question.counted]); return 'add'; },
    signInWords: async (engine, question) => { asked.push(['signin', engine, question.counted]); return { ...said, onStep: (step) => steps.push(step) }; },
  } };
  const questions = new ProductQuestions([journal, { id: 'gym' }], (question) => reported.push(question));
  const part = (product) => ({ session: replica(product, `${product} engine`), question: { kind: 'signed-out', product, count: {}, counted: ['one'] } });
  const signOut = joinedSignOut([{ session: replica('journal'), question: { unsent: 0, counted: [] } }]);

  const { onStep, ...words } = await questions.signInWords([part('journal')]);
  onStep('shown');
  const { onStep: quiet, ...shell } = await questions.signInWords([part('gym')]);
  quiet('shown');

  assert.deepEqual({
    journal: [await questions.adoptionAnswer(part('journal')), words],
    gym: [await questions.adoptionAnswer(part('gym')), shell],
    signOut: await questions.signOutWords(signOut),
    steps, asked, reported,
  }, {
    journal: ['add', said],
    gym: [undefined, { title: 'Add to your account?',
      lead: 'This browser has 1 change from before you signed in. Your account already has work of its own.', items: [{ label: '1 change' }],
      note: 'Add it, or discard it from this browser.', discard: { title: 'Discard 1 change?', body: 'It is deleted from this browser. You can’t undo this.' } }],
    signOut, steps: ['shown'], asked: [['signin', 'journal engine', ['one']], ['adoption', 'journal engine', ['one']]], reported: [],
  });
});

test('the shell asks in 7d’s words around what products count: kind by kind with what names each, by a product\'s one noun beside its unsaved changes, and all of it together where several products ask', async () => {
  const steps = [];
  const gym = { id: 'gym', sync: { signInWork: () => ({ total: 6, held: 'training', onStep: (step) => steps.push(step), items: [
    { label: '1 workout', detail: 'Push day · today' }, { label: '2 routines', detail: 'Push day · Pull day' }, { label: '3 weigh-ins', detail: 'since 18 Nov' }] }) } };
  const journal = { id: 'journal', sync: { adoptionCount: () => 2,
    signedOutWork: { type: 'page', counted: (count) => `${count} ${count === 1 ? 'page' : 'pages'}`, many: 'pages' },
    signInWords: async () => null } };
  const questions = new ProductQuestions([gym, journal]);
  const training = { session: replica('gym'), question: { kind: 'signed-out', product: 'gym', count: {}, counted: ['g1'] } };
  const writing = { session: replica('journal'), question: { kind: 'signed-out', product: 'journal', count: { page: 3 }, counted: ['j1', 'd1'], pending: 1 } };

  const { onStep: _, ...counted } = await questions.signInWords([training]);
  const { onStep: __, ...pages } = await questions.signInWords([writing]);
  const { onStep, ...both } = await questions.signInWords([writing, training]);
  onStep('add');
  const { joins } = await questions.signInWords([writing], [training]);
  const nothing = { session: replica('journal'), question: { kind: 'signed-out', product: 'journal', count: {}, counted: ['d1'] } };
  journal.sync.adoptionCount = () => 0;
  const quiet = await questions.signInWords([training], [nothing]);

  assert.deepEqual({ counted, pages, both, steps, joins, quiet: 'joins' in quiet }, {
    joins: 'Either way, 1 workout, 2 routines, and 3 weigh-ins will join your account.',
    quiet: false,
    counted: { title: 'Add to your account?',
      lead: 'This browser has 1 workout, 2 routines, and 3 weigh-ins from before you signed in. Your account already has training.',
      items: [{ label: '1 workout', detail: 'Push day · today' }, { label: '2 routines', detail: 'Push day · Pull day' }, { label: '3 weigh-ins', detail: 'since 18 Nov' }],
      note: 'Add them, or discard them from this browser.',
      discard: { title: 'Discard 1 workout, 2 routines, and 3 weigh-ins?', body: 'They are deleted from this browser. You can’t undo this.' } },
    pages: { title: 'Add to your account?',
      lead: 'This browser has 2 pages and 1 unsaved change from before you signed in. Your account already has pages.',
      items: [{ label: '2 pages' }, { label: '1 unsaved change' }], note: 'Add them, or discard them from this browser.',
      discard: { title: 'Discard 2 pages and 1 unsaved change?', body: 'They are deleted from this browser. You can’t undo this.' } },
    both: { title: 'Add to your account?',
      lead: 'This browser has 2 pages, 1 unsaved change, 1 workout, 2 routines, and 3 weigh-ins from before you signed in. Your account already has work of its own.',
      items: [{ label: '2 pages' }, { label: '1 unsaved change' }, { label: '1 workout', detail: 'Push day · today' }, { label: '2 routines', detail: 'Push day · Pull day' },
        { label: '3 weigh-ins', detail: 'since 18 Nov' }], note: 'Add them, or discard them from this browser.',
      discard: { title: 'Discard 2 pages, 1 unsaved change, 1 workout, 2 routines, and 3 weigh-ins?', body: 'They are deleted from this browser. You can’t undo this.' } },
    steps: ['add'],
  });
});

test('a sign-out reaching two replicas asks once for the work they hold together, in the words of the product whose replica holds it all', async () => {
  const worded = [];
  const wording = (id) => ({ id, sync: { signOutWords: (engine, question) => {
    worded.push([engine, question.counted]);
    return { title: `Sign out of ${id}?` };
  } } });
  const questions = new ProductQuestions([wording('journal'), wording('gym')]);
  const pages = { session: replica('journal', 'journal engine'), question: { complete: false, unsent: 2, ready: 1, sent: 1, counted: ['j1', 'j2'], pending: 1 } };
  const training = (unsent) => ({ session: replica('gym', 'gym engine'), question: { complete: false, unsent, ready: unsent, sent: 0, counted: unsent ? ['g1'] : [] } });

  const both = await questions.signOutWords(joinedSignOut([pages, training(1)]));
  const pagesAlone = await questions.signOutWords(joinedSignOut([pages, training(0)]));

  assert.deepEqual({
    both: { ...both, parts: both.parts.length },
    pagesAlone: { title: pagesAlone.words.title, unsent: pagesAlone.unsent, counted: pagesAlone.counted },
    worded,
  }, {
    both: { complete: false, unsent: 3, ready: 2, sent: 1, counted: ['j1', 'j2', 'g1'], pending: 1, parts: 2 },
    pagesAlone: { title: 'Sign out of journal?', unsent: 2, counted: ['j1', 'j2'] },
    worded: [['journal engine', ['j1', 'j2']]],
  });
});
