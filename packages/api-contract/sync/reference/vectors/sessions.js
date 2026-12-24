// lineage/signout-session.json, lineage/session.json and lineage/binding.json: a sign-out as the session it is, with its
// row in a shared store (§2.5 A shared store, §7.10); the browser's own, a session the store keeps by its id (§2.5
// `DeviceMeta.session`); and the active binding (§7.12). Devices are built by running client steps on their replicas.

import { freshMeta } from '../client/replica.js';
import { row, st } from './fixtures.js';
import { helloStep, runSteps, settle, stepsVector } from './steps.js';

const ANON = 'rp_000000000000000000000000000000a0';
const BOUND = 'rp_000000000000000000000000000000a2';
const NEW = 'rp_000000000000000000000000000000c1';
const LATER = 'rp_000000000000000000000000000000c2';
const CARD = row({ t: 'card', id: 'card0001', life: ['alive', st(1000)], born: st(1000), f: { title: ['Plan', st(1000)] }, seq: 1 });

const rename = (title, deviceNow, opts) => ({ op: 'commit', scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title } }], ...(opts ? { opts } : {}), deviceNow });
const retier = (tier, deviceNow, opts) => ({ op: 'commit', scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { tier } }], ...(opts ? { opts } : {}), deviceNow });
const push = (deviceNow) => ({ op: 'push', deviceNow });
const acked = (deviceNow) => ({ op: 'pushResponse', deviceNow, response: { status: 200, body: { serverTime: deviceNow, epoch: 'ep-1', as: 'A', lastN: 1, results: [{ n: 1, s: 'ok', seq: 2 }] } } });

// A replica after `steps`, run alone on a device of its own.
function replicaAfter(meta, steps, extra = {}) {
  return runSteps({ device: settle({ active: meta.replica, replicas: [{ meta, ...extra }] }), steps }).device.replicas[0];
}

const boundAfter = (steps, meta = {}) => replicaAfter({ ...freshMeta(BOUND, 'bound', 'A'), ...meta }, steps, { confirmed: { 'self/probe': [CARD] } });
const anonAfter = (steps, meta = {}) => replicaAfter({ ...freshMeta(ANON, 'anon'), ...meta }, steps);
const offline = () => anonAfter([{ op: 'commit', scope: 'self/probe', changes: [{ op: 'create', t: 'card', id: 'card0009', f: { title: 'Offline' } }], deviceNow: 3000 }]);
const device = (active, replicas, meta) => ({ ...settle({ active, replicas }), ...(meta ? { meta } : {}) });
const shared = (name, input) => stepsVector(name, { shared: true, ...input });

function signOutSessions() {
  const begin = (deviceNow, extra = {}) => ({ op: 'beginSignOut', holder: 'tab-1', deviceNow, ...extra });
  const ask = (deviceNow) => ({ op: 'signOut', holder: 'tab-1', deviceNow });
  const finish = (choice, deviceNow, extra = {}) => ({ op: 'signOut', holder: 'tab-1', choice, deviceNow, ...extra });
  const unsent = () => device(BOUND, [boundAfter([rename('Unsent', 5000)])]);
  const held = () => device(BOUND, [boundAfter([rename('Held', 5000, { hold: true })])]);
  return [
    shared('a sign-out begun online releases every hold and opens at its flush, whose deadline is SIGNOUT_FLUSH_MS ahead', {
      device: held(), steps: [begin(6000)],
    }),
    shared('a sign-out begun offline opens at its decision: nothing flushes', {
      device: held(), steps: [begin(6000, { online: false }), push(6001)],
    }),
    shared('no second sign-out opens over the first', {
      device: unsent(), steps: [begin(6000), { op: 'beginSignOut', holder: 'tab-2', deviceNow: 6001 }],
    }),
    shared('no sign-out opens on a replica that is not bound', {
      device: device(ANON, [offline()]), steps: [begin(6000)],
    }),
    shared('the sender goes on numbering while the flush lasts, and stops at its deadline', {
      device: unsent(), steps: [begin(6000), push(6001), retier('draft', 6002), push(10999), push(11000)],
    }),
    shared('the flush ends once nothing is ready or sent, and the sender stops for whatever comes after', {
      device: unsent(), steps: [begin(6000), push(6001), acked(6002), { op: 'flushSignOut', deviceNow: 6003 }, retier('draft', 6004), push(6005)],
    }),
    shared('the flush ends at its deadline though work remains', {
      device: unsent(), steps: [begin(6000), { op: 'flushSignOut', deviceNow: 10999 }, { op: 'flushSignOut', deviceNow: 11000 }],
    }),
    shared('the question ends the flush and counts what is left', {
      device: unsent(), steps: [begin(6000), ask(6500), push(6501)],
    }),
    shared('Keep finishes the sign-out, and its row goes with it', {
      device: unsent(), ids: [NEW], steps: [begin(6000), ask(6500), finish('keep', 6600)],
    }),
    shared('a Discard whose counted work changed is asked again, and the sign-out stays open at its decision', {
      device: unsent(), ids: [NEW],
      steps: [begin(6000), ask(6500), retier('draft', 6501, { gestureId: 'late' }), finish('discard', 6600, { counted: ['g1/0'] }), finish('discard', 6700, { counted: ['g1/0', 'late/0'] })],
    }),
    shared('Cancel ends the sign-out with A signed in: the sender resumes, and the released holds stay released', {
      device: held(), steps: [begin(6000, { online: false }), push(6001), { op: 'cancelSignOut', deviceNow: 6002 }, push(6003)],
    }),
    shared('the finish of a sign-out a Cancel ended throws and changes nothing', {
      device: unsent(), steps: [begin(6000), { op: 'cancelSignOut', deviceNow: 6001 }, finish('keep', 6002)],
    }),
    shared('an instance that finds the holder gone ends that sign-out as a Cancel does, and no other holder\'s', {
      device: unsent(), steps: [begin(6000), { op: 'cancelSignOut', holder: 'tab-2', deviceNow: 6001 }, { op: 'cancelSignOut', holder: 'tab-1', deviceNow: 6002 }],
    }),
    shared('an open sign-out stands through an engine start, its deadline with it, until its holder is found gone', {
      device: unsent(), actors: ['r_cccccccccccc'],
      steps: [begin(6000), { op: 'engineStart', deviceNow: 7000 }, helloStep(7000), push(11000), { op: 'cancelSignOut', holder: 'tab-1', deviceNow: 11001 }, push(11002)],
    }),
    shared('no sign-in passes an open sign-out', {
      device: unsent(), steps: [begin(6000), { op: 'signIn', account: 'B', holdsRecords: { probe: false }, deviceNow: 6001 }],
    }),
    shared('a sign-out step that names no holder does not finish the one another began', {
      device: unsent(), steps: [begin(6000), { op: 'signOut', choice: 'keep', deviceNow: 6001 }],
    }),
    shared('a finish given a token records the cleanup it owes the device with the account it left, and only the clear that names the token removes it', {
      device: unsent(), ids: [NEW],
      steps: [begin(6000), finish('keep', 6600, { cleanup: 'cleanup-2' }), { op: 'clearCleanup', token: 'cleanup-1', deviceNow: 6700 }, { op: 'clearCleanup', token: 'cleanup-2', deviceNow: 6701 }],
    }),
    shared('a finish with no sign-out open is the whole sign-out, and records a cleanup the same way', {
      device: unsent(), ids: [NEW], steps: [{ op: 'signOut', choice: 'keep', cleanup: 'cleanup-1', deviceNow: 6000 }],
    }),
  ];
}

function sessions() {
  const session = (id, account, pushedReplica = null) => ({ id, account, pushedReplica });
  const hear = (read, deviceNow, extra = {}) => ({ op: 'hearSession', read, deviceNow, ...extra });
  const signIn = (id, deviceNow, extra = {}) => ({ op: 'signIn', session: id, holdsRecords: { probe: false }, deviceNow, ...extra });
  const held = (id, account, pushedReplica = null) => ({ session: { ...session(id, account, pushedReplica), state: 'held' } });
  const empty = () => device(ANON, [anonAfter([])]);
  const withWork = () => device(ANON, [offline()]);
  const boundA = (meta) => device(BOUND, [boundAfter([rename('Unsent', 5000)])], meta);
  const reidentifies = Array.from({ length: 33 }, (unused, k) => ({ op: 'reidentify', deviceNow: 6001 + k }));
  return [
    shared('a store keeps the session a read of the account found as held', {
      device: empty(), steps: [hear(session('s_1', 'A'), 6000)],
    }),
    shared('a read that says what the store knows changes nothing', {
      device: empty(), steps: [hear(session('s_1', 'A'), 6000), hear(session('s_1', 'A'), 6001)],
    }),
    shared('a bound replica pauses while the browser holds no session', {
      device: boundA(held('s_1', 'A')), steps: [hear(null, 6000)],
    }),
    shared('a bound replica pauses under another account\'s session, and resumes under one of its own', {
      device: boundA(held('s_1', 'A')), steps: [hear(session('s_2', 'B'), 6000), hear(session('s_3', 'A'), 6001)],
    }),
    shared('a paused anon replica stays paused under a session, and resumes once the browser holds none', {
      device: device(ANON, [anonAfter([], { authPaused: true })]), steps: [hear(session('s_1', 'A'), 6000), hear(null, 6001)],
    }),
    shared('a read another instance overtook changes nothing and answers false: the store has heard of another session since', {
      device: empty(), steps: [hear(session('s_1', 'A'), 6000), hear(session('s_2', 'B'), 6001), hear(session('s_1', 'A'), 6002, { since: 's_1' })],
    }),
    shared('a Cancel owes the session its end, and a read from before it says the session still', {
      device: withWork(), steps: [hear(session('s_1', 'A'), 6000), { op: 'cancelSignIn', session: 's_1', deviceNow: 6001 }, hear(session('s_1', 'A'), 6002)],
    }),
    shared('while the store owes a session its end, a read of another is overtaken', {
      device: withWork(), steps: [hear(session('s_1', 'A'), 6000), { op: 'cancelSignIn', session: 's_1', deviceNow: 6001 }, hear(session('s_2', 'B'), 6002)],
    }),
    shared('once the server has answered its end the session is ended, and the next read is heard', {
      device: withWork(),
      steps: [hear(session('s_1', 'A'), 6000), { op: 'cancelSignIn', session: 's_1', deviceNow: 6001 }, { op: 'endSession', session: 's_1', deviceNow: 6002 }, hear(session('s_2', 'B'), 6003)],
    }),
    shared('a sign-in by its session binds the store to the session\'s account', {
      device: withWork(), steps: [hear(session('s_1', 'A'), 6000), signIn('s_1', 6001)],
    }),
    shared('a sign-in by a session the store holds no longer binds nothing and answers superseded', {
      device: withWork(), steps: [hear(session('s_1', 'A'), 6000), hear(session('s_2', 'B'), 6001), signIn('s_1', 6002)],
    }),
    shared('a sign-in by a session a Cancel ended binds nothing', {
      device: withWork(), steps: [hear(session('s_1', 'A'), 6000), { op: 'cancelSignIn', session: 's_1', deviceNow: 6001 }, signIn('s_1', 6002)],
    }),
    shared('a sign-in by session keeps no pendingSignIn: left incomplete, it is asked again by the next read', {
      device: withWork(), steps: [hear(session('s_1', 'A'), 6000), signIn('s_1', 6001, { holdsRecords: { probe: true } })],
    }),
    shared('a sign-in that asks nothing more joins work that changed since its answer whole, what was answered Discard with it', {
      device: withWork(),
      steps: [hear(session('s_1', 'A'), 6000), signIn('s_1', 6001, { holdsRecords: { probe: true }, decisions: { probe: 'discard' }, counted: { probe: [] }, asks: false })],
    }),
    shared('a store bound to the session\'s account already is complete, and nothing is asked', {
      device: boundA(held('s_1', 'A')), steps: [signIn('s_1', 6000, { holdsRecords: { probe: true } })],
    }),
    shared('a store bound to another account does not bind for the session: its sign-out comes first', {
      device: boundA(held('s_1', 'A')), steps: [hear(session('s_2', 'B'), 6000), signIn('s_2', 6001)],
    }),
    shared('a Cancel on a store that is bound already changes nothing', {
      device: boundA(held('s_1', 'A')), steps: [{ op: 'cancelSignIn', session: 's_1', deviceNow: 6000 }],
    }),
    shared('a finished sign-out owes the session of its account its end, which the server\'s answer ends', {
      device: boundA(held('s_1', 'A')), ids: [NEW], steps: [{ op: 'signOut', choice: 'keep', deviceNow: 6000 }, { op: 'endSession', session: 's_1', deviceNow: 6001 }],
    }),
    shared('a finish given the session the store knew leaves a store that has heard of another since as it is', {
      device: boundA(held('s_1', 'A')), ids: [NEW],
      steps: [hear(session('s_3', 'A'), 6000), { op: 'signOut', choice: 'keep', knownSession: 's_1', deviceNow: 6001 }, { op: 'signOut', choice: 'keep', knownSession: 's_3', deviceNow: 6002 }],
    }),
    shared('a store the browser cleared tells it once: bound to the session\'s account, it neither holds nor let go of the replica that session last pushed for', {
      device: empty(), ids: [NEW],
      steps: [hear(session('s_1', 'A', BOUND), 6000), signIn('s_1', 6001), hear(session('s_1', 'A', BOUND), 6002)],
    }),
    shared('a replica id the store let go is still its own: a session that last pushed for one a re-identify replaced tells no clear', {
      device: boundA(held('s_1', 'A', BOUND)), ids: [NEW], actors: ['r_cccccccccccc'],
      steps: [{ op: 'reidentify', deviceNow: 6000 }, hear(session('s_1', 'A', BOUND), 6001)],
    }),
    shared('the store remembers the latest 32 ids it let go, and a session that last pushed for an older one tells a clear', {
      device: boundA(held('s_1', 'A', BOUND)),
      ids: reidentifies.map((unused, k) => `rp_${String(k + 1).padStart(32, '0')}`), actors: reidentifies.map((unused, k) => `r_${String(k + 1).padStart(12, '0')}`),
      steps: [...reidentifies, hear(session('s_1', 'A', BOUND), 7000)],
    }),
  ];
}

function bindings() {
  const binding = { op: 'binding' };
  const boundA = () => device(BOUND, [boundAfter([rename('Unsent', 5000)])]);
  return [
    stepsVector('a re-identify changes the replica\'s id and not its binding', {
      device: boundA(), ids: [NEW], actors: ['r_cccccccccccc'], steps: [binding, { op: 'reidentify', deviceNow: 6000 }, binding],
    }),
    stepsVector('the sign-in that binds the anon replica in place changes the binding, though its id stands', {
      device: device(ANON, [offline()]), steps: [binding, { op: 'signIn', account: 'A', holdsRecords: { probe: false }, deviceNow: 6000 }, binding],
    }),
    stepsVector('a sign-out changes the binding, and the dormant replica bound again has its own back', {
      device: boundA(), ids: [NEW],
      steps: [binding, { op: 'signOut', choice: 'keep', deviceNow: 6000 }, binding, { op: 'signIn', account: 'A', holdsRecords: { probe: false }, deviceNow: 6001 }, binding],
    }),
    stepsVector('a replica made after a Discard is never given the deleted one\'s handle', {
      device: boundA(), ids: [NEW, LATER],
      steps: [binding, { op: 'signOut', choice: 'discard', deviceNow: 6000 }, binding, { op: 'signIn', account: 'A', holdsRecords: { probe: false }, deviceNow: 6001 }, binding],
    }),
  ];
}

export function files() {
  return { 'lineage/signout-session.json': signOutSessions(), 'lineage/session.json': sessions(), 'lineage/binding.json': bindings() };
}
