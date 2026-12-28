// account-changes/order.json: one account change over several stores (§7.10), in the browser's order, the iPhone's and
// Android's. Each vector is one point of a change: where every store stands, and the step the order takes next. The points
// are reached by taking the steps, each store's by the client steps of its own device; at every point the change is also
// cut short, and goes on as the next start finds it.
// account-changes/steps.json: the client steps a change over several stores adds to a store's own.

import { AccountStores, standing } from '../client/account-change.js';
import { Device, freshMeta } from '../client/replica.js';
import { runSteps, settle, stepsVector } from './steps.js';

const HOSTS = {
  browser: { remembers: 'stores', stores: ['roadmap', 'journal', 'gym'] },
  iphone: { remembers: 'seat', stores: ['roadmap', 'gym', 'journal'] },
  android: { remembers: 'seat', stores: ['roadmap', 'journal', 'gym'] },
};
const DIGIT = { roadmap: '1', journal: '2', gym: '3' };
const SESSIONS = { A: 'session-a', B: 'session-b' };
const id = (store, kind) => `rp_${'0'.repeat(30)}${kind}${DIGIT[store]}`;

const create = (card, title, deviceNow) => ({ op: 'commit', scope: 'self/probe', changes: [{ op: 'create', t: 'card', id: card, f: { title } }], gestureId: card, deviceNow });
const deviceOf = (meta, steps, deviceMeta) => {
  const { device } = runSteps({ device: settle({ active: meta.replica, replicas: [{ meta }] }), steps });
  return deviceMeta ? { meta: deviceMeta, ...device } : device;
};

// A store nobody is signed in to, with a card made in it or none; one bound to an account, the same.
const signedOut = (store, title, meta) => deviceOf(freshMeta(id(store, 'a'), 'anon'), title ? [create('card0001', title, 3000)] : [], meta);
const signedIn = (store, account, title, meta) => deviceOf(freshMeta(id(store, 'b'), 'bound', account), title ? [create('card0002', title, 3000)] : [], meta);

// The stores of a host while a change is made of them, with the credentials the host keeps itself. It takes a step as a host
// does, and answers how far the change's question has come after it.
class Host {
  constructor(name, devices, credentials) {
    this.order = HOSTS[name];
    this.devices = devices;
    this.credentials = credentials;
    this.minted = 0;
  }

  copy() {
    const copy = Object.assign(Object.create(Host.prototype), this);
    copy.devices = { ...this.devices };
    return copy;
  }

  stand() {
    const stores = this.order.stores.map((name) => ({ name, standing: standing(new Device(this.devices[name])) }));
    return { remembers: this.order.remembers, stores, credentials: this.credentials };
  }

  // One client step of a store, `shared` where several instances open it. What it mints is the store's own.
  run(store, step) {
    const ids = [`rp_${'0'.repeat(29)}${DIGIT[store]}c${(this.minted += 1)}`];
    const { device, returns } = runSteps({ device: this.devices[store], ids, steps: [{ deviceNow: 6000, ...step }], shared: this.order.remembers === 'stores' });
    if (returns[0]?.throws) throw new Error(`${store} refuses ${step.op}`);
    this.devices[store] = device;
    return returns[0];
  }

  take(step, change) {
    const answered = { asked: step.stores, stands: false };
    switch (step.step) {
      case 'cancelSignIn':
        this.run(step.store, { op: 'cancelSignIn', ...(step.session === undefined ? { account: step.account } : { session: step.session }) });
        return change;
      case 'forgetCredential':
        this.credentials = this.credentials.filter((account) => account !== step.account);
        return change;
      case 'signOut': {
        const choice = step.leaves === 'keep' ? 'keep' : 'discard';
        const holder = new Device(this.devices[step.store]).meta.signOut?.holder;
        this.run(step.store, { op: 'signOut', choice, holder, cleanup: `clear-${step.store}` });
        return change;
      }
      case 'clear':
        this.run(step.store, { op: 'clearCleanup', token: step.token });
        return change;
      case 'beginSignIn':
        this.run(step.store, { op: 'beginSignIn', account: step.account });
        return change;
      case 'askSignIn':
        for (const store of step.stores) this.run(store, { op: 'askSignIn', holdsRecords: { probe: true } });
        return { change: 'signIn', ...(change.change === 'resume' ? { account: step.account } : change), question: answered };
      case 'checkSignIn':
      case 'checkSignOut':
        return { ...change, question: { ...change.question, stands: true } };
      case 'signIn':
        this.run(step.store, { op: 'signIn', holdsRecords: { probe: true }, decisions: { probe: 'add' }, asks: step.asks,
          ...(change.session === undefined ? { account: step.account } : { session: change.session }) });
        return change;
      case 'beginSignOut':
        for (const store of step.stores) {
          if (this.order.remembers === 'stores') this.run(store, { op: 'beginSignOut', holder: 'tab-1', online: false });
          else this.run(store, { op: 'releaseAll' });
        }
        return { ...change, question: { ...answered, asked: [...(change.question?.asked ?? []), ...step.stores] } };
      case 'discardUnsent':
        this.run(step.store, { op: 'discardUnsent', replica: step.replica });
        return change;
      case 'endSession':
        this.run(step.store, { op: 'endSession', session: step.session });
        return change;
      default:
        return null;
    }
  }

  // The process ends, and the next page finds a holder gone: its sign-out ends as a Cancel ends it.
  die() {
    for (const store of this.order.stores) {
      if (new Device(this.devices[store]).meta.signOut) this.run(store, { op: 'cancelSignOut' });
    }
  }
}

const spoken = ({ step, store, stores, account }) => [step, store ?? stores?.join(' and ') ?? account].filter(Boolean).join(' ');

// Every point of `change` from where `host` stands, and at each what a start goes on with instead.
function points(name, host, change, cuts = true) {
  const found = [];
  let after = 'as it begins';
  for (let now = change; now !== null;) {
    const input = { ...host.stand(), change: now };
    const step = new AccountStores(input).next(now);
    found.push([`${name}, ${after}`, input, step]);
    const cut = host.copy();
    now = host.take(step, now);
    if (now === null) break;

    after = `after ${spoken(step)}`;
    if (!cuts) continue;
    cut.die();
    found.push(...points(`${name}, cut short before ${spoken(step)}`, cut, { change: 'resume' }, false));
  }
  return found;
}

function changes(host) {
  const isBrowser = HOSTS[host].remembers === 'stores';
  const held = (account, state = 'held') => (isBrowser ? { session: { id: SESSIONS[account], account, pushedReplica: null, state } } : undefined);
  const as = (account) => (isBrowser ? { session: SESSIONS[account] } : { account });
  const stores = HOSTS[host].stores;
  const all = (of) => Object.fromEntries(stores.map((store, index) => [store, of(store, index)]));
  const on = (devices, credentials = []) => new Host(host, devices, isBrowser ? [] : credentials);

  const working = (account) => all((store) => signedOut(store, `Work in ${store}`, held(account)));
  const bound = (account, meta = held(account)) => all((store) => signedIn(store, account, `Work in ${store}`, meta));
  // A sign-in as A whose first bind is made: the next asks nothing more.
  const begun = { change: 'signIn', ...as('A'), question: { asked: stores, stands: true } };
  const cut = on(working('A'), ['A']);
  if (!isBrowser) cut.run(stores[0], { op: 'beginSignIn', account: 'A' });
  cut.take(new AccountStores(cut.stand()).next(begun), begun);

  // The account's stores once its seat alone has left.
  const left = () => {
    const leaving = on(bound('A'), ['A']);
    leaving.run(stores[0], { op: 'signOut', choice: 'discard' });
    return leaving;
  };

  return [
    ['a sign-in with work in every store', on(working('A'), ['A']), { change: 'signIn', ...as('A') }],
    ['a Cancel at the question of a sign-in', (() => {
      const asked = on(working('A'), ['A']);
      if (!isBrowser) asked.run(stores[0], { op: 'beginSignIn', account: 'A' });
      return asked;
    })(), { change: 'cancelSignIn', ...as('A'), asked: stores }],
    ['a Cancel of a sign-in cut short between two binds', cut.copy(), { change: 'cancelSignIn', ...as('A'), asked: isBrowser ? stores.slice(1) : stores }],
    ['a Cancel that an answer overtook', cut.copy(), { change: 'cancelSignIn', ...as('A'), asked: stores }],
    ['a sign-in whose question named the seat alone', on(working('A'), ['A']), { change: 'signIn', ...as('A'), question: { asked: stores.slice(0, 1), stands: true } }],
    ['a sign-in as B in place of a pending one as A', cut.copy(), { change: 'signIn', ...as('B') }],
    ['a sign-out that keeps the work', on(bound('A'), ['A']), { change: 'signOut', account: 'A', choice: 'keep' }],
    ['a sign-out that discards the work', on(bound('A'), ['A']), { change: 'signOut', account: 'A', choice: 'discard' }],
    ['a sign-out that a store bound since the question joins', (() => {
      const asked = on(bound('A'), ['A']);
      if (isBrowser) for (const store of stores.slice(0, 2)) asked.run(store, { op: 'beginSignOut', holder: 'tab-1', online: false });
      return asked;
    })(), { change: 'signOut', account: 'A', choice: 'discard', question: { asked: stores.slice(0, 2), stands: true } }],
    ['a deletion of the account', on(bound('A'), ['A']), { change: 'close', account: 'A' }],
    ['a deletion taken up again once a start kept what the seat left', (() => {
      const kept = on(bound('A'), ['A']);
      kept.run(stores[0], { op: 'signOut', choice: 'discard' });
      kept.run(stores[1], { op: 'signOut', choice: 'keep' });
      return kept;
    })(), { change: 'close', account: 'A' }],
    ['a deletion of an account whose sign-in is pending', cut.copy(), { change: 'close', account: 'A' }],
    ['a sign-in as B while A is signed in', on(bound('A', held('B')), ['A']), { change: 'signIn', ...as('B') }],
    ['a sign-in as the account signed in, which is paused', on(all((store) => {
      const device = signedIn(store, 'A', undefined, held('A'));
      device.replicas[0].meta.authPaused = true;
      return device;
    }), ['A']), { change: 'signIn', ...as('A') }],
    ['a store that never joined the account', on({ ...bound('A'), [stores[2]]: signedOut(stores[2], 'New work', held('A')) }, ['A']), { change: 'resume' }],
    ['a store that never joined an account that is paused', (() => {
      const paused = on({ ...bound('A'), [stores[2]]: signedOut(stores[2], undefined, held('A')) }, ['A']);
      const seat = structuredClone(paused.devices[stores[0]]);
      seat.replicas[0].meta.authPaused = true;
      paused.devices[stores[0]] = seat;
      return paused;
    })(), { change: 'resume' }],
    ['a sign-in while a sign-out is open in one store', on({ ...bound('A'), [stores[0]]: signedIn(stores[0], 'A', undefined, { ...held('A'), signOut: { holder: 'tab-2', phase: 'decision' } }),
      [stores[1]]: signedOut(stores[1], undefined, held('A')) }, ['A']), { change: 'signIn', ...as('A') }],
    ['a sign-in one store no longer holds the session of', on({ ...working('A'), [stores[1]]: signedOut(stores[1], undefined, held('A', 'owed')) }, ['A']), { change: 'signIn', ...as('A') }],
    ['a seat that never heard of a session, beside a bound store', on({ ...bound('A'), [stores[0]]: signedOut(stores[0]) }), { change: 'resume' }],
    ['a credential no store holds the account of', on(working('A'), ['B']), { change: 'resume' }],
    ['a deletion of another account than the one signed in', on(bound('B'), ['B']), { change: 'close', account: 'A' }],
    ['a deletion of an account while the stores of another one follow their seat out', (() => {
      const leaving = on(bound('B'), ['B']);
      leaving.run(stores[0], { op: 'signOut', choice: 'keep' });
      return leaving;
    })(), { change: 'close', account: 'A' }],
    ['a deletion of an account while another one\'s sign-in is pending', (() => {
      const pending = on(working('B'), ['B']);
      if (!isBrowser) pending.run(stores[0], { op: 'beginSignIn', account: 'B' });
      return pending;
    })(), { change: 'close', account: 'A' }],
    ['a Cancel beside a store another account stayed in', on({ ...working('A'), [stores[2]]: signedIn(stores[2], 'B', 'Unsent', held('A')) }), { change: 'cancelSignIn', ...as('A'), asked: stores.slice(0, 2) }],
    ['a seat that never joined the account the stores beside it hold', on({ ...bound('A'), [stores[0]]: signedOut(stores[0], 'New work', held('A')) }), { change: 'resume' }],
    ['a sign-out whose question is to be read again once the seat left', left(), { change: 'signOut', account: 'A', choice: 'discard', question: { asked: stores, stands: false } }],
    ['a sign-out whose question named the seat alone', left(), { change: 'signOut', account: 'A', choice: 'discard', question: { asked: stores.slice(0, 1), stands: true } }],
    ['a sign-out that discards, beside a store another account stayed in', (() => {
      const beside = left();
      beside.devices[stores[2]] = signedIn(stores[2], 'B', 'Unsent', held('A'));
      return beside;
    })(), { change: 'signOut', account: 'A', choice: 'discard', question: { asked: stores, stands: true } }],
    ['nothing to do', on(all((store) => signedOut(store))), { change: 'resume' }],
  ];
}

// The steps of one store: what a sign-in over several stores asks of it before it binds, and what it leaves there.
function storeSteps() {
  const anon = () => signedOut('roadmap', 'Offline');
  const heldDelete = { op: 'commit', scope: 'self/probe', changes: [{ op: 'delete', t: 'card', id: 'card0001' }], opts: { hold: true }, deviceNow: 5000 };
  const paused = () => {
    const device = signedIn('roadmap', 'A', 'Unsent');
    device.replicas[0].meta.authPaused = true;
    return device;
  };
  const open = { signOut: { holder: 'tab-1', phase: 'decision' } };
  const ask = { op: 'askSignIn', holdsRecords: { probe: true }, deviceNow: 6000 };
  const begin = (account) => ({ op: 'beginSignIn', account, deviceNow: 6000 });
  return [
    stepsVector('a sign-in begun is remembered, and a start resumes it', {
      device: anon(), actors: ['r_cccccccccccc'], steps: [begin('A'), { op: 'engineStart', deviceNow: 7000 }],
    }),
    stepsVector('a sign-in begun as another account takes the place of the one remembered', {
      device: anon(), steps: [begin('A'), begin('B')],
    }),
    stepsVector('the account signed in signs in again, which ends its pause', { device: paused(), steps: [begin('A')] }),
    stepsVector('a sign-in as another account than the one signed in throws', { device: paused(), steps: [begin('B')] }),
    stepsVector('no sign-in begins while a sign-out is open', { device: signedIn('roadmap', 'A', 'Unsent', open), steps: [begin('A')], shared: true }),
    stepsVector('what a sign-in would ask is counted once every hold has ended, and nothing is remembered', {
      device: anon(), steps: [heldDelete, ask],
    }),
    stepsVector('a store without work asks nothing, and so does work in a product the account holds no records of', {
      device: anon(), steps: [{ ...ask, holdsRecords: { probe: false } }, { ...ask, holdsRecords: {} }],
    }),
    stepsVector('a store an account is signed in to is asked nothing: it throws', { device: paused(), steps: [ask] }),
    stepsVector('a sign-in as an account that asks nothing more takes work no answer covers whole, the discarded with it', {
      device: anon(),
      steps: [begin('A'), { op: 'signIn', account: 'A', holdsRecords: { probe: true }, decisions: { probe: 'discard' }, counted: { probe: ['other/0'] }, asks: false, deviceNow: 6000 }],
    }),
    stepsVector('a sign-in as an account that asks nothing more discards what its answer covers', {
      device: anon(), ids: [id('roadmap', 'c')],
      steps: [begin('A'), { op: 'signIn', account: 'A', holdsRecords: { probe: true }, decisions: { probe: 'discard' }, counted: { probe: ['card0001/0'] }, asks: false, deviceNow: 6000 }],
    }),
    stepsVector('a store says where it stands: whose it is, whose sign-in waits, and who left work here', {
      device: anon(), ids: [id('roadmap', 'c')], steps: [
        { op: 'standing' }, begin('A'), { op: 'standing' },
        { op: 'signIn', account: 'A', holdsRecords: {}, deviceNow: 6000 }, { op: 'standing' },
        { op: 'signOut', choice: 'keep', cleanup: 'clear-1', deviceNow: 7000 }, { op: 'standing' },
      ],
    }),
    stepsVector('a store says who left work here in the order of their replicas\' ids', {
      device: signedIn('roadmap', 'B', 'Unsent'), ids: [id('roadmap', 'a'), id('roadmap', 'c')], steps: [
        { op: 'signOut', choice: 'keep', deviceNow: 5000 },
        { op: 'commit', scope: 'self/probe', changes: [{ op: 'create', t: 'card', id: 'card0003', f: { title: 'Offline' } }], deviceNow: 5500 },
        { op: 'signIn', account: 'A', holdsRecords: {}, deviceNow: 6000 },
        { op: 'signOut', choice: 'keep', deviceNow: 7000 }, { op: 'standing' },
      ],
    }),
    stepsVector('a store whose sign-out is open is asked no question of a sign-in', {
      device: { ...signedOut('roadmap', 'New work'), meta: { signOut: { holder: 'tab', phase: 'decision' } } }, steps: [
        { op: 'askSignIn', holdsRecords: { probe: true }, deviceNow: 5000 }, { op: 'standing' },
      ],
    }),
    stepsVector('a browser\'s store says its session and its open sign-out too', {
      device: signedIn('roadmap', 'A', 'Unsent'), shared: true, steps: [
        { op: 'hearSession', read: { id: SESSIONS.A, account: 'A', pushedReplica: null }, deviceNow: 5000 },
        { op: 'beginSignOut', holder: 'tab-1', deviceNow: 6000 }, { op: 'standing' },
      ],
    }),
  ];
}

export function files() {
  const seen = new Set();
  const order = Object.keys(HOSTS).flatMap((host) => changes(host).flatMap(([name, stores, change]) => points(`${host}: ${name}`, stores, change)))
    .filter(([, input]) => {
      const key = JSON.stringify(input);
      return !seen.has(key) && seen.add(key);
    })
    .map(([name, input, step]) => ({ name, input, expect: { step } }));
  return { 'order.json': order, 'steps.json': storeSteps() };
}
