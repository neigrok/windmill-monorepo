import test from 'node:test';
import assert from 'node:assert/strict';

import { DeviceSeat, SEAT_WILL_CHANGE_MS, restoredDeviceHolder } from '../../../src/shell/auth/deviceSeat.js';
import { SyncReplicas } from '../../../src/platform/sync/session.js';
import { FakeTimers, tick, until } from '../../platform/sync/fakes.js';

const A = { id: 'u_A', email: 'a@example.com' };
const B = { id: 'u_B', email: 'b@example.com' };

function recorder(id) {
  const calls = [];
  return { product: { id, forgetDevice: (change) => calls.push(change) }, calls };
}

// The replica of `product` as the seat reaches it, its engine `engine`.
function replica(product, engine = {}) {
  return { product, engine, pushedReplicaKey: `${product}Replica`, subscribe: () => () => {}, getSnapshot: () => ({}) };
}

// The device's replicas, one for each of `products`, or the seat's alone where there are none.
function replicasOf(products) {
  return new SyncReplicas(products.length ? products.map(({ id }) => replica(id)) : [replica('seat')]);
}

test('a cold boot that cannot reach the server is nobody — no account, and not confirmed', () => {
  const seat = new DeviceSeat([], replicasOf([]));

  assert.deepEqual(seat.receive(undefined), { status: 'ghost', user: null, account: null, confirmed: false });
  assert.equal(seat.account, null);
  assert.equal(seat.confirmed, false);
});

test('one successful answer confirms the load, and that is when the account exists', () => {
  const seat = new DeviceSeat([], replicasOf([]));

  seat.receive(undefined);
  assert.deepEqual(seat.receive(A), { status: 'signed-in', user: A, account: A, confirmed: true });
  assert.equal(seat.account, A);
  assert.equal(seat.confirmed, true);
});

test('a blip after confirmation changes nothing at all — the confirmed account stays', () => {
  const seat = new DeviceSeat([], replicasOf([]));
  seat.receive(A);

  assert.equal(seat.receive(undefined), null);
  assert.equal(seat.account, A);
  assert.equal(seat.confirmed, true);
});

test('a real 401 removes session authority and retains the previous device owner', () => {
  const seat = new DeviceSeat([], replicasOf([]));
  seat.receive(A);

  assert.deepEqual(seat.receive(null), { status: 'ghost', user: null, account: null, confirmed: true });
  assert.equal(seat.account, null);
  assert.equal(seat.previousAccount, 'u_A');
  assert.equal(seat.lapsed, true);
});

test('a sign-out forgets the device — every product hears the same change', () => {
  const roadmap = recorder('roadmap');
  const journal = recorder('journal');
  const seat = new DeviceSeat([roadmap.product, journal.product], replicasOf([roadmap.product, journal.product]));
  seat.receive(A);

  seat.receive(null, { signedOut: true });
  assert.deepEqual(roadmap.calls, [{ previous: 'u_A', next: null }]);
  assert.deepEqual(journal.calls, [{ previous: 'u_A', next: null }]);
});

test('an account switch this tab only learned about forgets the device too', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));
  seat.receive(A);

  seat.receive(B);
  assert.deepEqual(roadmap.calls, [{ previous: 'u_A', next: 'u_B' }]);
});

test('ghost → signed-in is the claim, not a change — nothing is forgotten', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));

  seat.receive(null);
  seat.receive(A);
  assert.deepEqual(roadmap.calls, []);
});

test('the same account answering again is not a change', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));

  seat.receive(A);
  seat.receive(A);
  seat.receive(A);
  assert.deepEqual(roadmap.calls, []);
});

test('a boot with no network, then a real answer, forgets nothing — no account was ever handed out', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));

  seat.receive(undefined);
  seat.receive(B);
  assert.deepEqual(roadmap.calls, []);
});

test('a blip between two confirmed answers does not break the change that follows it', () => {
  const roadmap = recorder('roadmap');
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));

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
  const seat = new DeviceSeat(products, replicasOf(products));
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
  const seat = new DeviceSeat([{ id: 'nothing-to-forget' }], replicasOf([{ id: 'nothing-to-forget' }]));
  seat.receive(A);
  assert.deepEqual(seat.receive(B), { status: 'signed-in', user: B, account: B, confirmed: true });
});

for (const returning of [A, B]) {
  test(`a lapse retains unsynced device work until ${returning.id} signs in`, () => {
    const roadmap = recorder('roadmap');
    const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));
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
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));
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
  const seat = new DeviceSeat([roadmap.product], replicasOf([roadmap.product]));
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

for (const guard of ['none', 'anon', 'dormant', 'closed', 'signingOut', 'signOut', 'deviceCleanup', 'closingAccount', 'a session owed its end']) {
  test(`the shell's restored-holder rule excludes ${guard} from device authority`, () => {
    let engine = { device: { meta: {}, activeReplica: { meta: { state: 'bound', account: A.id } } } };
    if (guard === 'none') engine = null;
    else if (guard === 'anon' || guard === 'dormant') engine.device.activeReplica.meta.state = guard;
    else if (guard === 'closed' || guard === 'signingOut') engine[guard] = true;
    else if (guard === 'a session owed its end') engine.device.meta.session = { id: 'ses_1', account: A.id, pushedReplica: null, state: 'owed' };
    else engine.device.meta[guard] = { account: A.id };
    const seat = new DeviceSeat([], replicasOf([]));
    seat.restoreHolder(engine);
    assert.equal(restoredDeviceHolder(engine), null);
    assert.deepEqual({ previous: seat.previousAccount, account: seat.account, confirmed: seat.confirmed, lapsed: seat.lapsed },
      { previous: null, account: null, confirmed: false, lapsed: false });
  });
}

test('the seat tells every replica\'s engine the session each read found beside what its store knew as the read was asked, and a tell that throws is reported once a page while the reads go on', async () => {
  const told = [], reported = [];
  let answer;
  const engine = (product) => ({ knownSession: () => `ses_${product}`, hearSession: async (read, since) => {
    told.push([product, read, since]);
    return answer(product);
  } });
  const replicas = new SyncReplicas([replica('journal', engine('journal')), replica('gym', engine('gym'))]);
  const seat = new DeviceSeat([], replicas, { reportCredential: (error) => reported.push(error.message) });
  const known = seat.knownSessions();
  const read = { user: A, session: 'ses_1', pushedReplicas: { journalReplica: 'rp_1', gymReplica: null } };

  answer = () => true;
  const outcomes = { signedIn: await seat.tellSession(read, known), blip: await seat.tellSession(undefined, known), signedOut: await seat.tellSession({ user: null }, known) };
  const heardWell = told.splice(0);

  answer = (product) => { if (product === 'journal') throw new Error('the write failed'); return true; };
  outcomes.unheard = [await seat.tellSession(read, known), await seat.tellSession(read, known)];
  answer = () => false;
  told.length = 0;
  outcomes.overtaken = await seat.tellSession(read, known);

  assert.deepEqual({ heardWell, outcomes, told, reported }, {
    heardWell: [
      ['journal', { id: 'ses_1', account: 'u_A', pushedReplica: 'rp_1' }, 'ses_journal'], ['gym', { id: 'ses_1', account: 'u_A', pushedReplica: null }, 'ses_gym'],
      ['journal', undefined, 'ses_journal'], ['gym', undefined, 'ses_gym'],
      ['journal', null, 'ses_journal'], ['gym', null, 'ses_gym'],
    ],
    outcomes: {
      signedIn: { heard: true, overtaken: false }, blip: { heard: true, overtaken: false }, signedOut: { heard: true, overtaken: false },
      unheard: [{ heard: false, overtaken: false }, { heard: false, overtaken: false }],
      overtaken: { heard: false, overtaken: true },
    },
    told: [['journal', { id: 'ses_1', account: 'u_A', pushedReplica: 'rp_1' }, 'ses_journal']],
    reported: ['the write failed'],
  });
});

test('each product hears an account change with its own replica\'s engine, and a replica\'s cleanup reaches its product alone', async () => {
  const heard = [];
  const product = (id) => ({ id, forgetDevice: (change, engine) => heard.push([id, change.next, engine]) });
  const roadmap = replica('roadmap', 'roadmap engine');
  const gym = replica('gym', 'gym engine');
  const seat = new DeviceSeat([product('roadmap'), product('gym')], new SyncReplicas([roadmap, gym]));
  seat.receive(A);

  seat.receive(B);
  await seat.finishDeviceCleanup({ previous: 'u_B', next: null }, gym);

  assert.deepEqual(heard, [['roadmap', 'u_B', 'roadmap engine'], ['gym', 'u_B', 'gym engine'], ['gym', null, 'gym engine']]);
});

test('before a replica\'s seat changes its own product\'s hook runs with its engine; one that throws or outlasts its bound is reported and the seat changes on', async () => {
  const timers = new FakeTimers();
  const ran = [], reported = [], changed = [];
  const ending = (product, outcome) => ({ id: product, sync: { seatWillChange: (engine) => { ran.push(engine); return outcome(); } } });
  const products = [{ id: 'quiet' }, ending('journal', async () => { throw new Error('journal hook'); }), ending('hanging', () => new Promise(() => {})), ending('gym', () => {})];
  const replicas = new SyncReplicas(products.map(({ id }) => replica(id, `${id} engine`)));
  const seat = new DeviceSeat(products, replicas, { timers, reportWillChange: (product, outcome, error) => reported.push([product, outcome, error?.message ?? null]) });

  const changing = replicas.sessions.map((session) => seat.willChange(session).then(() => changed.push(session.product)));
  await until(() => changed.length === 3);
  timers.advance(SEAT_WILL_CHANGE_MS - 1);
  for (let turn = 0; turn < 10; turn++) await tick();
  const waiting = [...changed].sort();
  timers.advance(1);
  await Promise.all(changing);

  assert.deepEqual({ ran, waiting, last: changed.at(-1), reported, pending: timers.tasks.size }, {
    ran: ['journal engine', 'hanging engine', 'gym engine'],
    waiting: ['gym', 'journal', 'quiet'],
    last: 'hanging',
    reported: [['journal', 'failed', 'journal hook'], ['hanging', 'timeout', null]],
    pending: 0,
  });
});
