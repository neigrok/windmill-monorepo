import test from 'node:test';
import assert from 'node:assert/strict';
import { ReplicaChanged } from '../../../src/platform/sync/engine.js';
import { PageDocument } from '../../../src/products/journal/domain/page.js';
import { Talk } from '../../../src/products/journal/domain/talk.js';
import { HeldPage } from '../../../src/products/journal/domain/talkWriting.js';
import { emptyPage, journalRunner, pagesOf, retireInvitation, savePage, SCOPE } from '../../../src/products/journal/pages.js';
import { exportedPages, journalMarkdown } from '../../../src/products/journal/settings/journalExport.js';
import { signIn } from '../../platform/sync/signIn.js';
import { Refusal } from '../../../../packages/api-contract/sync/reference/server/admit.js';
import { openJournal } from './harness.mjs';

const day = '2026-09-27';

// The day's page as an editor of this browser opens it, saved with what is typed or answered in it.
const opened = ({ engine }) => pagesOf(engine).find((page) => page.day === day) ?? emptyPage(day);
const type = (phone, fields) => {
  const page = opened(phone);
  return savePage(phone.engine, { ...page, document: new PageDocument({ ...page.document.fields(), ...fields }) });
};
const drawn = ({ engine }) => pagesOf(engine).map((page) => page.document.fields());
const waiting = async ({ env }) => (await env.device()).activeReplica.entries(SCOPE);
const accountsPage = ({ server }) => {
  const row = server.row('acct:A/journal', 'page', day);
  return { body: row.x?.body.text ?? '', mood: row.f?.mood?.[0] ?? null, energy: row.f?.energy?.[0] ?? null, source: row.f?.source?.[0] ?? 'typed' };
};
const speaking = (phone) => phone.published(SCOPE).notices.filter((notice) => !notice.dismissed).map((notice) => notice.code);

// A save comes due after the seat moved, as one the back/forward cache held while another tab signed in: the sign-in that
// binds the anon replica in place keeps its id, so only the binding tells that the words were typed under another seat.
test('a save planned under the signed-out seat that comes due after a sign-in bound its replica in place lands in no seat', async (t) => {
  const phone = await openJournal(t, { day });
  const { env, engine } = phone;
  await type(phone, { body: 'typed earlier, signed out' });
  const planned = { replica: engine.getSnapshot().replica, binding: engine.activeBinding() };
  await phone.signIn('A');

  const told = env.events.length;
  const late = { ...opened(phone), document: new PageDocument({ body: 'typed before the seat moved' }) };
  await assert.rejects(savePage(engine, late, planned.binding), ReplicaChanged);
  assert.deepEqual({ sameReplica: engine.getSnapshot().replica === planned.replica, account: engine.getSnapshot().account,
    owed: (await waiting(phone)).length, pages: pagesOf(engine).map((page) => page.document.body),
    commits: env.events.slice(told).filter((event) => event.name === 'sync-commit'), failures: env.failures },
  { sameReplica: true, account: 'A', owed: 1, pages: ['typed earlier, signed out'],
    commits: [{ name: 'sync-commit', props: { outcome: 'not-writable' } }], failures: [] });
});

test('signed out, one write a day waits for a sign-in and keeps the latest page through a restart', async (t) => {
  const phone = await openJournal(t, { day });
  await type(phone, { body: 'first' });
  await type(phone, { body: 'latest', mood: 0 });
  assert.equal((await waiting(phone)).length, 1);

  phone.env.connect(false);
  await phone.restart();
  assert.deepEqual(drawn(phone), [{ body: 'latest', mood: 0, energy: null, source: 'typed' }]);
});

test('two tabs signed out keep both one\'s words and the other\'s, each typed over the page it held', async (t) => {
  const phone = await openJournal(t, { day });
  await type(phone, { body: 'Morning.' });
  const elsewhere = opened(phone);
  await type(phone, { body: 'Morning.\n\nTyped here.' });
  await savePage(phone.engine, { ...elsewhere, document: new PageDocument({ body: 'Good Morning.', mood: 4 }) });
  assert.deepEqual(drawn(phone), [{ body: 'Good Morning.\n\nTyped here.', mood: 4, energy: null, source: 'typed' }]);
  assert.equal((await waiting(phone)).length, 1);
});

test('words typed behind a sent save join what the account holds once, through a restart', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  await type(phone, { body: 'Sent words.' });
  const answer = phone.env.transport.hold('push');
  await phone.send();
  await type(phone, { body: 'Sent words. Typed since.' });
  answer.release();
  await phone.pass();

  await phone.restart();
  assert.equal(opened(phone).document.body, 'Sent words. Typed since.');
  await phone.sync();
  assert.equal(accountsPage(phone).body, 'Sent words. Typed since.');
});

test('writing before the first account pull joins unseen prose instead of replacing it', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  await type(phone, { body: 'already in the account', mood: 6 });
  await phone.sync();
  await phone.switchAccount('A', { choice: 'discard' });
  assert.equal(phone.published(SCOPE).firstPullComplete, false);
  assert.deepEqual(drawn(phone), []);

  await type(phone, { body: 'written before the read' });
  await phone.sync();
  assert.deepEqual(accountsPage(phone), { body: 'already in the account\n\nwritten before the read', mood: 6, energy: null, source: 'typed' });
});

test('Keep hides an account\'s unsent pages from another account and resumes them only for their owner', async (t) => {
  const phone = await openJournal(t, { day });
  const { env, engine } = phone;
  await type(phone, { body: 'signed out' });
  await phone.signIn('A');
  await type(phone, { body: 'signed out, then edited by A' });
  env.connect(false);
  const question = await engine.beginSignOut();
  assert.equal(question.unsent, 2);
  await engine.finishSignOut({ choice: 'keep', counted: question.counted });
  assert.deepEqual(drawn(phone), []);

  env.connect(true);
  await phone.signIn('B');
  assert.deepEqual(drawn(phone), []);
  await phone.switchAccount('A');
  assert.equal(opened(phone).document.body, 'signed out, then edited by A');
});

// The account's two saves were made before its first pull, and wait in its set-aside replica while the same day is written
// signed out; the sign-in adds that page behind them.
test('words saved under an account, kept at its sign-out, all stand beside those written signed out that day', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const { env, engine } = phone;
  await type(phone, { body: 'Written on the phone.' });
  await phone.sync();

  await phone.switchAccount('A', { choice: 'discard' });
  await type(phone, { body: 'First word.' });
  await type(phone, { body: 'First word. Second word.', mood: 7 });
  env.connect(false);
  await engine.finishSignOut({ choice: 'keep' });
  env.connect(true);
  await type(phone, { body: 'Signed-out word.' });
  assert.deepEqual(drawn(phone).map(({ body }) => body), ['Signed-out word.']);

  assert.equal((await signIn(engine, 'A', { decisions: { journal: 'add' } })).complete, true);
  await phone.sync();
  assert.deepEqual({ page: accountsPage(phone), speaking: speaking(phone) },
    { page: { body: 'Written on the phone.\n\nFirst word. Second word.\n\nSigned-out word.', mood: 7, energy: null, source: 'typed' }, speaking: [] });
});

// The room draws a page's mood and energy nowhere and asks for neither, so nothing a person sees would tell of one lost.
test('a mood and an energy stay on their page through typing, a sign-in, another device\'s words, a Talk take and an export', async (t) => {
  const phone = await openJournal(t, { day });
  const { engine } = phone;
  await type(phone, { body: 'Signed out.', mood: 0, energy: 7 });
  await type(phone, { body: 'Signed out. Typed on.' });
  const signedOut = opened(phone).document.fields();

  await phone.signIn('A');
  await phone.sync();
  const signedIn = accountsPage(phone);

  const elsewhere = opened(phone);
  await type(phone, { body: 'Signed out. Typed on. And here.' });
  await savePage(engine, { ...elsewhere, document: new PageDocument({ ...elsewhere.document.fields(), body: 'Elsewhere. Signed out. Typed on.' }) });
  await phone.sync();
  const merged = accountsPage(phone);

  const talk = new Talk();
  const runner = journalRunner(engine);
  const callId = '00000000-0000-4000-8000-000000000001';
  const take = async (input) => {
    const { saves } = talk.step(input, runner.moment().now.ms, 0, runner.read(SCOPE, HeldPage.read), () => callId);
    for (const save of saves) assert.equal((await runner.run(save)).kind, 'committed');
  };
  const heard = (message) => take({ kind: 'heard', callId, message });
  await take({ kind: 'press' });
  await heard({ type: 'started' });
  await heard({ type: 'turn', turn: 1, text: 'Spoken.' });
  await take({ kind: 'end' });
  await heard({ type: 'ended', code: null, text: 'Spoken.' });
  await phone.sync();
  const spoken = accountsPage(phone);
  await take({ kind: 'undo' });
  await phone.sync();

  assert.deepEqual({ signedOut, signedIn, merged, spoken, undone: accountsPage(phone) }, {
    signedOut: { body: 'Signed out. Typed on.', mood: 0, energy: 7, source: 'typed' },
    signedIn: { body: 'Signed out. Typed on.', mood: 0, energy: 7, source: 'typed' },
    merged: { body: 'Elsewhere. Signed out. Typed on. And here.', mood: 0, energy: 7, source: 'typed' },
    spoken: { body: 'Elsewhere. Signed out. Typed on. And here.\n\nSpoken.', mood: 0, energy: 7, source: 'spoken' },
    undone: { body: 'Elsewhere. Signed out. Typed on. And here.', mood: 0, energy: 7, source: 'typed' },
  });
  assert.equal(journalMarkdown(await exportedPages(engine)),
    `# Windmill journal\n\n## ${day}\n\n_mood 0/10 · energy 7/10_\n\nElsewhere. Signed out. Typed on. And here.\n`);
});

// Each of the two is within the page's bound and the page they join is past it, which only the server can tell.
test('a page the server refused stands on the screen through a reload, and a corrected save takes its notice back', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const earlier = 'a'.repeat(100_000), later = 'b'.repeat(40_000);
  await type(phone, { body: earlier });
  await phone.sync();
  await phone.switchAccount('A', { choice: 'discard' });
  await type(phone, { body: later, mood: 2 });
  await phone.sync();
  assert.deepEqual({ speaking: speaking(phone), shown: opened(phone).document.fields(), account: accountsPage(phone).body },
    { speaking: ['too-large'], shown: { body: `${earlier}\n\n${later}`, mood: 2, energy: null, source: 'typed' }, account: earlier });

  await phone.restart();
  assert.equal(opened(phone).document.body, `${earlier}\n\n${later}`);
  await type(phone, { body: `Shorter.\n\n${later}` });
  assert.deepEqual(speaking(phone), []);
  await phone.sync();
  assert.deepEqual(accountsPage(phone), { body: `Shorter.\n\n${later}`, mood: 2, energy: null, source: 'typed' });
});

test('a sign-out counts a page the server refused, and a Discard that did not count it is asked again', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const { engine } = phone;
  await type(phone, { body: 'a'.repeat(100_000) });
  await phone.sync();
  await phone.switchAccount('A', { choice: 'discard' });
  await type(phone, { body: 'b'.repeat(40_000) });
  await phone.sync();

  const uncounted = await engine.finishSignOut({ choice: 'discard', counted: [] });
  const [notice] = phone.published(SCOPE).notices;
  assert.deepEqual(uncounted, { complete: false, unsent: 1, ready: 0, sent: 0, counted: [notice.id], refused: 1 });

  const counted = await engine.finishSignOut({ choice: 'discard', counted: uncounted.counted });
  assert.deepEqual({ complete: counted.complete, state: engine.getSnapshot().state }, { complete: true, state: 'anon' });
});

// Three saves of a page near its bound: the account refuses the first, and the second, typed over it, still stands in the device's
// page as the person types the third. The refused words are in that page then, and the account has none of them.
test('words of a refused save go with the next one, though a save typed over them still draws them as it is typed', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const elsewhere = await phone.device();
  const long = 'a'.repeat(130_850), cut = 'b'.repeat(100);
  await type(phone, { body: `${cut} ${long}` });
  await phone.sync();

  await type(elsewhere, { body: `${cut} ${'c'.repeat(115)} ${long}` });
  await elsewhere.send();

  const { transport } = phone.env;
  await type(phone, { body: `${cut} ${long} Refused.` });
  await type(phone, { body: `Second. ${long} Refused.` });
  transport.on('pull', () => { throw new TypeError('offline'); });
  await phone.send();
  const refused = { speaking: speaking(phone), waiting: (await waiting(phone)).length };

  await type(phone, { body: `Third. ${opened(phone).document.body}` });
  transport.on('pull', null);
  await phone.sync();
  assert.deepEqual({ refused, speaking: speaking(phone), account: accountsPage(phone).body.replace(/a{9,}/, 'a…').replace(/c{9,}/, 'c…') },
    { refused: { speaking: ['too-large'], waiting: 1 }, speaking: [], account: 'Third. Second. c… a… Refused.' });
});

// The person typed on while the first save was on its way, so the second, typed over it, draws the words the account refused.
test('a save that writes none of the words it shows leaves the refused one speaking, and the words typed next carry them all', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const { engine, env } = phone;
  const { product } = env.transport;
  product.check = () => { delete product.check; throw new Refusal('too-large'); };
  const first = await type(phone, { body: 'Morning.' });
  await phone.sync();
  env.connect(false);
  await savePage(engine, { ...emptyPage(day), document: new PageDocument({ body: 'Morning. Evening.' }), typedOver: first });

  await type(phone, {});
  const asItStood = speaking(phone);
  const typedOver = await type(phone, { mood: 4 });
  const answered = speaking(phone);
  env.connect(true);
  await phone.sync();
  assert.deepEqual({ asItStood, answered, shown: opened(phone).document.fields(), account: accountsPage(phone).body }, {
    asItStood: ['too-large'], answered: ['too-large'],
    shown: { body: 'Evening.\n\nMorning.', mood: 4, energy: null, source: 'typed' }, account: 'Evening.' });

  await savePage(engine, { ...opened(phone), document: new PageDocument({ body: 'Morning. Evening. Night.', mood: 4 }), typedOver });
  await phone.sync();
  assert.deepEqual({ speaking: speaking(phone), account: accountsPage(phone) },
    { speaking: [], account: { body: 'Morning. Evening. Night.', mood: 4, energy: null, source: 'typed' } });
});

test('taking a refused save\'s words away takes its notice back, though the page left is the device\'s own', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const { product } = phone.env.transport;
  await type(phone, { body: 'Morning.' });
  await phone.sync();
  product.check = () => { delete product.check; throw new Refusal('too-large'); };
  await type(phone, { body: 'Morning. Evening.' });
  await phone.sync();
  const shown = { speaking: speaking(phone), body: opened(phone).document.body };

  await type(phone, { body: 'Morning.' });
  assert.deepEqual({ shown, speaking: speaking(phone), left: opened(phone).document.body },
    { shown: { speaking: ['too-large'], body: 'Morning. Evening.' }, speaking: [], left: 'Morning.' });
});

test('a page past its bound reaches no store and leaves the day\'s earlier save', async (t) => {
  const phone = await openJournal(t, { day });
  await type(phone, { body: 'earlier words' });
  const before = await waiting(phone);
  await assert.rejects(type(phone, { body: 'x'.repeat(131_073) }), (error) => error.refusal.violation.reason.kind === 'tooLong');
  assert.deepEqual(await waiting(phone), before);
  assert.deepEqual(drawn(phone).map(({ body }) => body), ['earlier words']);
});

test('keeping the first page leaves its scale invitation due until an answer or dismissal', async (t) => {
  const phone = await openJournal(t, { day });
  const state = () => {
    const { f } = phone.published(SCOPE).drawn.find((row) => row.t === 'journalState');
    return Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value]));
  };
  await phone.signIn('A');
  await type(phone, { body: 'first page' });
  await phone.sync();
  await type(phone, { body: 'more words' });
  assert.deepEqual(state(), { placeholder: 'retired', privacyLine: 'retired', firstPage: 'retired' });
  await type(phone, { mood: 0 });
  await phone.sync();
  assert.deepEqual(state(), { placeholder: 'retired', privacyLine: 'retired', firstPage: 'retired', scales: 'retired' });
});

test('the editor typing over a spoken page keeps it spoken, and an emptied page goes typed', async (t) => {
  const phone = await openJournal(t, { day, account: 'A' });
  const saved = async (fields) => {
    await type(phone, fields);
    await phone.sync();
    return accountsPage(phone);
  };
  await saved({ body: 'Morning.\n\nSpoken words.', source: 'spoken' });
  const typedOver = await saved({ body: 'Morning.\n\nSpoken words. Typed after.' });
  const emptied = await saved({ body: ' \n' });
  const written = await saved({ body: 'New words.' });
  assert.deepEqual({ typedOver, emptied, written }, {
    typedOver: { body: 'Morning.\n\nSpoken words. Typed after.', mood: null, energy: null, source: 'spoken' },
    emptied: { body: '', mood: null, energy: null, source: 'typed' },
    written: { body: 'New words.', mood: null, energy: null, source: 'typed' },
  });
});

for (const anonymous of [true, false]) test(`a save the store aborts leaves ${anonymous ? 'the signed-out day\'s save' : 'the account\'s page'} as it was, and is saved again whole`, async (t) => {
  const phone = await openJournal(t, { day, account: anonymous ? null : 'A' });
  await type(phone, { body: 'durable page', mood: 5 });
  if (!anonymous) await phone.sync();
  phone.env.connect(false);
  const kept = async () => {
    const { activeReplica } = await phone.env.device();
    return { entries: activeReplica.entries(SCOPE), hlc: activeReplica.meta.hlc };
  };
  const before = await kept();

  phone.failNextCommit();
  const latest = { body: 'latest page', mood: null, energy: 0 };
  await assert.rejects(type(phone, latest), (error) => error.kind === 'store');
  assert.deepEqual(await kept(), before);
  assert.equal(opened(phone).document.body, 'durable page');

  await type(phone, latest);
  assert.equal((await kept()).entries.length, 1);
  await phone.restart();
  assert.deepEqual(drawn(phone), [{ ...latest, source: 'typed' }]);
});

test('a retired invitation writes no page', async (t) => {
  const phone = await openJournal(t, { day });
  await retireInvitation(phone.engine, 'placeholder');
  assert.deepEqual(drawn(phone), []);
  assert.deepEqual(phone.published(SCOPE).drawn.map((row) => [row.t, Object.entries(row.f).map(([name, [value]]) => `${name} ${value}`)]),
    [['journalState', ['placeholder retired']]]);
});
