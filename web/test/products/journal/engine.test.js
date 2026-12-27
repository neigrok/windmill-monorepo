import test from 'node:test';
import assert from 'node:assert/strict';
import { BrowserSyncEngine, ReplicaChanged } from '../../../src/platform/sync/engine.js';
import { emptyPage, journalRunner, pagesOf, retireInvitation, savePage, SCOPE } from '../../../src/products/journal/pages.js';
import { PageDocument } from '../../../src/products/journal/domain/page.js';
import { Talk } from '../../../src/products/journal/domain/talk.js';
import { HeldPage } from '../../../src/products/journal/domain/talkWriting.js';
import { registry } from '../../../src/products/journal/registry.js';
import { exportedPages, journalMarkdown } from '../../../src/products/journal/settings/journalExport.js';
import { environment, leading, until } from '../../platform/sync/fakes.js';
import { signIn } from '../../platform/sync/signIn.js';
import { JournalProduct } from '../../../../packages/api-contract/sync/reference/journal/product.js';
import { Refusal } from '../../../../packages/api-contract/sync/reference/server/admit.js';
import { ServerState } from '../../../../packages/api-contract/sync/reference/server/state.js';
import { hello, pull } from '../../../../packages/api-contract/sync/reference/server/pull.js';
import { push } from '../../../../packages/api-contract/sync/reference/server/push.js';

const day = '2026-09-27';

// The web's engine over the reference server, which holds the accounts A and B; `product` judges what it admits.
async function setup() {
  const env = environment();
  const product = new JournalProduct();
  env.timers.time = Date.parse(`${day}T12:00:00Z`);
  let state = ServerState.empty({ epoch: 'ep-1', accounts: { A: {}, B: {} } });
  env.options.registry = registry;
  env.transport.request = async (endpoint, request) => {
    const at = env.timers.time;
    let response;
    if (endpoint === 'hello') response = hello({ state, registry, account: env.transport.account, serverTime: at });
    else {
      const result = (endpoint === 'push' ? push : pull)({ state, registry, product,
        account: env.transport.account, request, serverNow: at });
      state = result.state; response = result.response;
    }
    return { response, timing: { send: { wall: at, mono: at, boot: 'test' }, recv: { wall: at, mono: at, boot: 'test' } } };
  };
  const engine = await BrowserSyncEngine.open(env.options);
  engine.observe(SCOPE);
  await engine.start();
  await leading(engine);
  return { env, engine, product };
}

async function converge(engine) {
  await leading(engine);
  for (let i = 0; i < 12; i++) { await engine.send(); await engine.pull(); }
  await until(() => engine.device.activeReplica.entries(SCOPE).length === 0);
}

// The day's page as an editor of this browser opens it, saved with what is typed or answered in it.
const opened = (engine) => pagesOf(engine).find((page) => page.day === day) ?? emptyPage(day);
const type = (engine, fields) => {
  const page = opened(engine);
  return savePage(engine, { ...page, document: new PageDocument({ ...page.document.fields(), ...fields }) });
};
const accountsPage = (engine) => {
  const row = engine.device.activeReplica.confirmedRow(SCOPE, 'page', day);
  return { body: row.x?.body.text ?? '', mood: row.f?.mood?.[0] ?? null, energy: row.f?.energy?.[0] ?? null, source: row.f?.source?.[0] ?? 'typed' };
};
const speaking = (engine) => engine.observe(SCOPE).getSnapshot().notices.filter((notice) => !notice.dismissed).map((notice) => notice.code);

// A save comes due after the seat moved, as one the back/forward cache held while another tab signed in: the sign-in that
// binds the anon replica in place keeps its id, so only the binding tells that the words were typed under another seat.
test('a save planned under the signed-out seat that comes due after a sign-in bound its replica in place lands in no seat', async () => {
  const { env, engine } = await setup();
  await type(engine, { body: 'typed earlier, signed out' });
  const planned = { replica: engine.activeReplica(), binding: engine.activeBinding() };
  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A')).complete, true);

  const told = env.events.length;
  const late = { ...opened(engine), document: new PageDocument({ body: 'typed before the seat moved' }) };
  await assert.rejects(savePage(engine, late, planned.binding), ReplicaChanged);
  assert.deepEqual({ sameReplica: engine.activeReplica() === planned.replica, account: engine.getSnapshot().account,
    owed: engine.device.activeReplica.entries(SCOPE).length, pages: pagesOf(engine).map((page) => page.document.body),
    commits: env.events.slice(told).filter((event) => event.name === 'sync-commit'), failures: env.failures },
  { sameReplica: true, account: 'A', owed: 1, pages: ['typed earlier, signed out'],
    commits: [{ name: 'sync-commit', props: { outcome: 'not-writable' } }], failures: [] });
  engine.close();
});

test('signed out, one write a day waits for a sign-in and keeps the latest page through a restart', async () => {
  const { engine, env } = await setup();
  await type(engine, { body: 'first' });
  await type(engine, { body: 'latest', mood: 0 });
  assert.equal(engine.device.activeReplica.entries(SCOPE).length, 1);
  engine.close();

  env.options.navigator.onLine = false;
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.deepEqual(pagesOf(reopened).map((page) => page.document.fields()), [{ body: 'latest', mood: 0, energy: null, source: 'typed' }]);
  reopened.close();
});

test('two tabs signed out keep both one\'s words and the other\'s, each typed over the page it held', async () => {
  const { engine } = await setup();
  await type(engine, { body: 'Morning.' });
  const elsewhere = opened(engine);
  await type(engine, { body: 'Morning.\n\nTyped here.' });
  await savePage(engine, { ...elsewhere, document: new PageDocument({ body: 'Good Morning.', mood: 4 }) });
  assert.deepEqual(pagesOf(engine).map((page) => page.document.fields()),
    [{ body: 'Good Morning.\n\nTyped here.', mood: 4, energy: null, source: 'typed' }]);
  assert.equal(engine.device.activeReplica.entries(SCOPE).length, 1);
  engine.close();
});

test('words typed behind a sent save join what the account holds once, through a restart', async () => {
  const { engine, env } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await leading(engine);
  await type(engine, { body: 'Sent words.' });
  const transport = env.transport.request;
  let release;
  env.transport.request = async (endpoint, request) => {
    const answer = await transport(endpoint, request);
    return endpoint === 'push' && !release ? new Promise((resolve) => { release = () => resolve(answer); }) : answer;
  };
  const sending = engine.send(); await until(() => release !== undefined);
  await type(engine, { body: 'Sent words. Typed since.' });
  release(); await sending;
  engine.close();

  const reopened = await BrowserSyncEngine.open(env.options);
  reopened.observe(SCOPE);
  await reopened.start(); await leading(reopened);
  assert.equal(opened(reopened).document.body, 'Sent words. Typed since.');
  await converge(reopened);
  assert.equal(accountsPage(reopened).body, 'Sent words. Typed since.');
  reopened.close();
});

test('writing before the first account pull joins unseen prose instead of replacing it', async () => {
  const { engine, env } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  await type(engine, { body: 'already in the account', mood: 6 }); await converge(engine);
  engine.setOnline(false); await engine.finishSignOut({ choice: 'discard' });
  await signIn(engine, 'A');
  assert.equal(engine.observe(SCOPE).getSnapshot().firstPullComplete, false);
  assert.deepEqual(pagesOf(engine), []);

  await type(engine, { body: 'written before the read' });
  engine.setOnline(true); await converge(engine);
  assert.deepEqual(accountsPage(engine), { body: 'already in the account\n\nwritten before the read', mood: 6, energy: null, source: 'typed' });
  engine.close();
});

test('Keep hides an account\'s unsent pages from another account and resumes them only for their owner', async () => {
  const { engine, env } = await setup();
  await type(engine, { body: 'signed out' });
  env.transport.account = 'A'; await signIn(engine, 'A');
  await type(engine, { body: 'signed out, then edited by A' }); engine.setOnline(false);
  const question = await engine.beginSignOut();
  assert.equal(question.unsent, 2);
  await engine.finishSignOut({ choice: 'keep', counted: question.counted });
  assert.deepEqual(pagesOf(engine), []);

  env.transport.account = 'B'; await signIn(engine, 'B');
  assert.deepEqual(pagesOf(engine), []);
  await engine.finishSignOut({ choice: 'keep' });
  env.transport.account = 'A'; await signIn(engine, 'A');
  assert.equal(opened(engine).document.body, 'signed out, then edited by A');
  engine.close();
});

// The account's two saves were made before its first pull, and wait in its set-aside replica while the same day is written
// signed out; the sign-in adds that page behind them.
test('words saved under an account, kept at its sign-out, all stand beside those written signed out that day', async () => {
  const { engine, env } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  await type(engine, { body: 'Written on the phone.' }); await converge(engine);
  engine.setOnline(false); await engine.finishSignOut({ choice: 'discard' });

  await signIn(engine, 'A');
  await type(engine, { body: 'First word.' });
  await type(engine, { body: 'First word. Second word.', mood: 7 });
  await engine.finishSignOut({ choice: 'keep' });
  await type(engine, { body: 'Signed-out word.' });
  assert.deepEqual(pagesOf(engine).map((page) => page.document.body), ['Signed-out word.']);

  assert.equal((await signIn(engine, 'A', { decisions: { journal: 'add' } })).complete, true);
  engine.setOnline(true); await converge(engine);
  assert.deepEqual({ page: accountsPage(engine), speaking: speaking(engine) },
    { page: { body: 'Written on the phone.\n\nFirst word. Second word.\n\nSigned-out word.', mood: 7, energy: null, source: 'typed' }, speaking: [] });
  engine.close();
});

// The room draws a page's mood and energy nowhere and asks for neither, so nothing a person sees would tell of one lost.
test('a mood and an energy stay on their page through typing, a sign-in, another device\'s words, a Talk take and an export', async () => {
  const { env, engine } = await setup();
  await type(engine, { body: 'Signed out.', mood: 0, energy: 7 });
  await type(engine, { body: 'Signed out. Typed on.' });
  const signedOut = opened(engine).document.fields();

  env.transport.account = 'A';
  assert.equal((await signIn(engine, 'A', { decisions: { journal: 'add' } })).complete, true);
  await converge(engine);
  const signedIn = accountsPage(engine);

  const elsewhere = opened(engine);
  await type(engine, { body: 'Signed out. Typed on. And here.' });
  await savePage(engine, { ...elsewhere, document: new PageDocument({ ...elsewhere.document.fields(), body: 'Elsewhere. Signed out. Typed on.' }) });
  await converge(engine);
  const merged = accountsPage(engine);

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
  await converge(engine);
  const spoken = accountsPage(engine);
  await take({ kind: 'undo' });
  await converge(engine);

  assert.deepEqual({ signedOut, signedIn, merged, spoken, undone: accountsPage(engine) }, {
    signedOut: { body: 'Signed out. Typed on.', mood: 0, energy: 7, source: 'typed' },
    signedIn: { body: 'Signed out. Typed on.', mood: 0, energy: 7, source: 'typed' },
    merged: { body: 'Elsewhere. Signed out. Typed on. And here.', mood: 0, energy: 7, source: 'typed' },
    spoken: { body: 'Elsewhere. Signed out. Typed on. And here.\n\nSpoken.', mood: 0, energy: 7, source: 'spoken' },
    undone: { body: 'Elsewhere. Signed out. Typed on. And here.', mood: 0, energy: 7, source: 'typed' },
  });
  assert.equal(journalMarkdown(await exportedPages(engine)),
    `# Windmill journal\n\n## ${day}\n\n_mood 0/10 · energy 7/10_\n\nElsewhere. Signed out. Typed on. And here.\n`);
  engine.close();
});

// Each of the two is within the page's bound and the page they join is past it, which only the server can tell.
test('a page the server refused stands on the screen through a reload, and a corrected save takes its notice back', async () => {
  const { engine, env } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  const phone = 'a'.repeat(100_000), browser = 'b'.repeat(40_000);
  await type(engine, { body: phone }); await converge(engine);
  engine.setOnline(false); await engine.finishSignOut({ choice: 'discard' });
  await signIn(engine, 'A');
  await type(engine, { body: browser, mood: 2 });
  engine.setOnline(true); await converge(engine);
  assert.deepEqual({ speaking: speaking(engine), shown: opened(engine).document.fields(), account: accountsPage(engine).body },
    { speaking: ['too-large'], shown: { body: `${phone}\n\n${browser}`, mood: 2, energy: null, source: 'typed' }, account: phone });
  engine.close();

  const reopened = await BrowserSyncEngine.open(env.options);
  reopened.observe(SCOPE);
  await reopened.start(); await leading(reopened);
  assert.equal(opened(reopened).document.body, `${phone}\n\n${browser}`);
  await type(reopened, { body: `Shorter.\n\n${browser}` });
  assert.deepEqual(speaking(reopened), []);
  await converge(reopened);
  assert.deepEqual(accountsPage(reopened), { body: `Shorter.\n\n${browser}`, mood: 2, energy: null, source: 'typed' });
  reopened.close();
});

test('a sign-out counts a page the server refused, and a Discard that did not count it is asked again', async () => {
  const { engine, env } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  await type(engine, { body: 'a'.repeat(100_000) }); await converge(engine);
  engine.setOnline(false); await engine.finishSignOut({ choice: 'discard' });
  await signIn(engine, 'A');
  await type(engine, { body: 'b'.repeat(40_000) });
  engine.setOnline(true); await converge(engine);

  const uncounted = await engine.finishSignOut({ choice: 'discard', counted: [] });
  const [notice] = engine.observe(SCOPE).getSnapshot().notices;
  assert.deepEqual(uncounted, { complete: false, unsent: 1, ready: 0, sent: 0, counted: [notice.id], refused: 1 });

  const counted = await engine.finishSignOut({ choice: 'discard', counted: uncounted.counted });
  assert.deepEqual({ complete: counted.complete, state: engine.device.activeReplica.meta.state }, { complete: true, state: 'anon' });
  engine.close();
});

// Three saves of a page near its bound: the account refuses the first, and the second, typed over it, still stands in the device's
// page as the person types the third. The refused words are in that page then, and the account has none of them.
test('words of a refused save go with the next one, though a save typed over them still draws them as it is typed', async () => {
  const { engine, env } = await setup();
  const phone = environment();
  phone.timers.time = env.timers.time;
  Object.assign(phone.options, { registry, newActor: () => 'r_bbbbbbbbbbbb', newReplicaId: () => `rp_${'b'.repeat(32)}` });
  phone.transport.request = (endpoint, request) => env.transport.request(endpoint, request);
  const elsewhere = await BrowserSyncEngine.open(phone.options);
  elsewhere.observe(SCOPE);
  await elsewhere.start(); await leading(elsewhere);

  env.transport.account = 'A';
  for (const each of [engine, elsewhere]) { await signIn(each, 'A'); await converge(each); }
  const long = 'a'.repeat(130_850), cut = 'b'.repeat(100);
  await type(engine, { body: `${cut} ${long}` }); await converge(engine);
  elsewhere.kickPull(); await converge(elsewhere);

  engine.setOnline(false);
  await type(engine, { body: `${cut} ${long} Refused.` });
  await type(elsewhere, { body: `${cut} ${'c'.repeat(115)} ${long}` }); await converge(elsewhere);
  engine.setOnline(true);
  await type(engine, { body: `Second. ${long} Refused.` });
  const transport = env.transport.request;
  let isFirstAnswered = false;
  env.transport.request = async (endpoint, request) => {
    if (endpoint === 'push' && isFirstAnswered) throw new TypeError('offline');
    isFirstAnswered = isFirstAnswered || endpoint === 'push';
    return transport(endpoint, request);
  };
  await engine.send();
  await until(() => speaking(engine).length === 1);
  const waiting = engine.device.activeReplica.entries(SCOPE).length;

  await type(engine, { body: `Third. ${opened(engine).document.body}` });
  env.transport.request = transport;
  await converge(engine);
  assert.deepEqual({ waiting, speaking: speaking(engine), account: accountsPage(engine).body.replace(/a{9,}/, 'a…').replace(/c{9,}/, 'c…') },
    { waiting: 1, speaking: [], account: 'Third. Second. c… a… Refused.' });
  for (const each of [engine, elsewhere]) each.close();
});

// The person typed on while the first save was on its way, so the second, typed over it, draws the words the account refused.
test('a save that writes none of the words it shows leaves the refused one speaking, and the words typed next carry them all', async () => {
  const { engine, env, product } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  product.check = () => { delete product.check; throw new Refusal('too-large'); };
  const first = await type(engine, { body: 'Morning.' }); await converge(engine);
  engine.setOnline(false);
  await savePage(engine, { ...emptyPage(day), document: new PageDocument({ body: 'Morning. Evening.' }), typedOver: first });

  await type(engine, {});
  const asItStood = speaking(engine);
  const typedOver = await type(engine, { mood: 4 });
  const answered = speaking(engine);
  engine.setOnline(true); await converge(engine);
  assert.deepEqual({ asItStood, answered, shown: opened(engine).document.fields(), account: accountsPage(engine).body }, {
    asItStood: ['too-large'], answered: ['too-large'],
    shown: { body: 'Evening.\n\nMorning.', mood: 4, energy: null, source: 'typed' }, account: 'Evening.' });

  await savePage(engine, { ...opened(engine), document: new PageDocument({ body: 'Morning. Evening. Night.', mood: 4 }), typedOver });
  await converge(engine);
  assert.deepEqual({ speaking: speaking(engine), account: accountsPage(engine) },
    { speaking: [], account: { body: 'Morning. Evening. Night.', mood: 4, energy: null, source: 'typed' } });
  engine.close();
});

test('taking a refused save\'s words away takes its notice back, though the page left is the device\'s own', async () => {
  const { engine, env, product } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  await type(engine, { body: 'Morning.' }); await converge(engine);
  product.check = () => { delete product.check; throw new Refusal('too-large'); };
  await type(engine, { body: 'Morning. Evening.' }); await converge(engine);
  const shown = { speaking: speaking(engine), body: opened(engine).document.body };

  await type(engine, { body: 'Morning.' });
  assert.deepEqual({ shown, speaking: speaking(engine), left: opened(engine).document.body },
    { shown: { speaking: ['too-large'], body: 'Morning. Evening.' }, speaking: [], left: 'Morning.' });
  engine.close();
});

test('a page past its bound reaches no store and leaves the day\'s earlier save', async () => {
  const { engine } = await setup();
  await type(engine, { body: 'earlier words' });
  const before = structuredClone(engine.device.activeReplica.entries(SCOPE));
  await assert.rejects(type(engine, { body: 'x'.repeat(131_073) }), (error) => error.refusal.violation.reason.kind === 'tooLong');
  assert.deepEqual(engine.device.activeReplica.entries(SCOPE), before);
  assert.deepEqual(pagesOf(engine).map((page) => page.document.body), ['earlier words']);
  engine.close();
});

test('keeping the first page leaves its scale invitation due until an answer or dismissal', async () => {
  const { engine, env } = await setup();
  const state = () => {
    const { f } = engine.observe(SCOPE).getSnapshot().drawn.find((row) => row.t === 'journalState');
    return Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value]));
  };
  env.transport.account = 'A'; await signIn(engine, 'A');
  await type(engine, { body: 'first page' }); await converge(engine);
  await type(engine, { body: 'more words' });
  assert.deepEqual(state(), { placeholder: 'retired', privacyLine: 'retired', firstPage: 'retired' });
  await type(engine, { mood: 0 }); await converge(engine);
  assert.deepEqual(state(), { placeholder: 'retired', privacyLine: 'retired', firstPage: 'retired', scales: 'retired' });
  engine.close();
});

test('the editor typing over a spoken page keeps it spoken, and an emptied page goes typed', async () => {
  const { engine, env } = await setup();
  env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine);
  await type(engine, { body: 'Morning.\n\nSpoken words.', source: 'spoken' }); await converge(engine);
  await type(engine, { body: 'Morning.\n\nSpoken words. Typed after.' }); await converge(engine);
  const typedOver = accountsPage(engine);
  await type(engine, { body: ' \n' }); await converge(engine);
  const emptied = accountsPage(engine);
  await type(engine, { body: 'New words.' }); await converge(engine);
  assert.deepEqual({ typedOver, emptied, written: accountsPage(engine) }, {
    typedOver: { body: 'Morning.\n\nSpoken words. Typed after.', mood: null, energy: null, source: 'spoken' },
    emptied: { body: '', mood: null, energy: null, source: 'typed' },
    written: { body: 'New words.', mood: null, energy: null, source: 'typed' },
  });
  engine.close();
});

for (const anonymous of [true, false]) test(`a save the store aborts leaves ${anonymous ? 'the signed-out day\'s save' : 'the account\'s page'} as it was, and is saved again whole`, async () => {
  const { engine, env } = await setup();
  if (!anonymous) { env.transport.account = 'A'; await signIn(engine, 'A'); await converge(engine); }
  await type(engine, { body: 'durable page', mood: 5 });
  if (!anonymous) await converge(engine);
  engine.setOnline(false);
  const stored = async () => {
    const replica = (await engine.store.read()).device.activeReplica;
    return { entries: structuredClone(replica.entries(SCOPE)), hlc: replica.meta.hlc };
  };
  const before = await stored();
  const transact = engine.store.transact.bind(engine.store);
  engine.store.transact = (change, options) => {
    engine.store.transact = transact;
    return transact((device) => { change(device); throw new DOMException('quota', 'QuotaExceededError'); }, options);
  };
  const latest = { body: 'latest page', mood: null, energy: 0 };
  await assert.rejects(type(engine, latest), (error) => error.kind === 'store');
  assert.deepEqual(await stored(), before);
  assert.equal(opened(engine).document.body, 'durable page');

  await type(engine, latest);
  assert.equal((await stored()).entries.length, 1);
  engine.close();
  const reopened = await BrowserSyncEngine.open(env.options);
  assert.deepEqual(pagesOf(reopened).map((page) => page.document.fields()), [{ ...latest, source: 'typed' }]);
  reopened.close();
});

test('a retired invitation writes no page', async () => {
  const { engine } = await setup();
  await retireInvitation(engine, 'placeholder');
  assert.deepEqual(pagesOf(engine), []);
  assert.deepEqual(engine.observe(SCOPE).getSnapshot().drawn.map((row) => [row.t, Object.entries(row.f).map(([name, [value]]) => `${name} ${value}`)]),
    [['journalState', ['placeholder retired']]]);
  engine.close();
});
