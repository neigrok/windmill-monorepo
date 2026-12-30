// §7.10 over several stores: which store takes which step next, from where each store stands and from the order its host
// keeps. It is pure and keeps nothing between two steps, so a change cut short after any store goes on from where the
// stores stand. The web's page and the iPhone keep the orders as code of their own (`ReplicaTransitions`, `SyncReplicas`)
// until they run the client library (sync-client.md §12).
//
// An order names its stores, the seat first, and what remembers a sign-in under way:
// - 'stores' (the browser): each store holds the browser's session, and they bind in their order, the seat first;
// - 'seat' (the iPhone and Android): the seat alone holds `pendingSignIn`, and it binds last.
// In both the seat leaves first.

// Where one store stands: all an account change reads of it, with the rows of the device's record as they are stored.
export function standing(device) {
  const { meta } = device.activeReplica;
  const dormant = device.replicas.filter((replica) => replica.meta.state === 'dormant');
  return {
    account: meta.state === 'bound' ? meta.account : null,
    authPaused: meta.authPaused,
    dormant: dormant.map((replica) => ({ replica: replica.id, account: replica.meta.account })).sort((a, b) => (a.replica < b.replica ? -1 : 1)),
    ...Object.fromEntries(['pendingSignIn', 'session', 'signOut', 'cleanupOwed'].filter((row) => device.meta[row]).map((row) => [row, device.meta[row]])),
  };
}

const named = (stores) => stores.map(({ name }) => name);

// `stores` is `[{name, standing}]` in the host's order, and `credentials` the accounts whose credential the host keeps
// itself; a browser keeps none. `next(change)` answers the step to take now, and is asked again once it is taken.
//
// A change is one of:
// - `{change: 'resume'}`: what an earlier change left undone;
// - `{change: 'signIn', account | session, question?}`;
// - `{change: 'cancelSignIn', account | session, asked}`: `asked` is the stores its question was put for;
// - `{change: 'signOut', account, question?, choice?}`;
// - `{change: 'close', account}`: the account is deleted, and this device keeps nothing of it.
// `question` is how far the one question for every store has come: absent until it was put, then
// `{asked, stands}`, the stores it was put for, and whether each was read again since the person answered and held no work
// the question did not count.
export class AccountStores {
  constructor({ remembers, stores, credentials = [] }) {
    this.remembers = remembers;
    this.stores = stores;
    this.seat = stores[0].standing;
    this.credentials = credentials;
  }

  next(change) {
    return this.refused(change)
      ?? this.turnedAway(change)
      ?? this.forgotten(change)
      ?? this.leftBehind(change)
      ?? this.uncleared()
      ?? this.ordered(change)
      ?? this.sessionOwed()
      ?? { step: 'done' };
  }

  // What a sign-in does not pass: a sign-out open in any store, and, of a sign-in as an account, another the seat holds,
  // which signs out first by the person's word.
  refused({ change, account }) {
    if (change !== 'signIn') return null;
    const open = this.stores.find(({ standing: { signOut } }) => signOut !== undefined);
    if (open) return { step: 'signOutOpen', store: open.name };

    const holds = this.seat.account;
    return account === undefined || holds === null || holds === account ? null : { step: 'signedIn', account: holds };
  }

  // The seat lets go of a pending sign-in first: one cancelled, one another account's replaces, a deleted account's.
  turnedAway({ change, account }) {
    const pending = this.seat.pendingSignIn?.account;
    if (pending === undefined || account === undefined) return null;
    const givesUp = change === 'signIn' ? account !== pending : (change === 'cancelSignIn' || change === 'close') && account === pending;
    return givesUp ? { step: 'cancelSignIn', store: this.stores[0].name, account: pending } : null;
  }

  // A credential is kept only while its account is bound, or signing in.
  forgotten({ change, account }) {
    const kept = [this.seat.account ?? this.seat.pendingSignIn?.account, ...(change === 'signIn' ? [account] : [])];
    const stray = this.credentials.find((credential) => !kept.includes(credential));
    return stray === undefined ? null : { step: 'forgetCredential', account: stray };
  }

  // A store beside the seat, bound to an account the seat does not hold, was on its way out: it follows. A browser's seat
  // that never heard of a session says nothing of the others, and a Cancel there leaves a store bound before as it stands.
  leftBehind(change) {
    if (this.remembers === 'stores' && (this.seat.session === undefined || change.change === 'cancelSignIn')) return null;
    const { account, pendingSignIn, session } = this.seat;
    const held = account ?? pendingSignIn?.account ?? (session?.state === 'held' ? session.account : null);
    const behind = this.stores.slice(1).find(({ standing: { account: bound } }) => bound !== null && bound !== held);
    return behind ? this.leaves(behind, change) : null;
  }

  // One store's sign-out: as the person answered where the question stands and was put for it, whole for a deleted account,
  // and with Keep otherwise. A Discard whose work changed since asks again, but not once the seat of a phone has left: what
  // no question counted is kept.
  leaves({ name, standing: { account } }, change) {
    const step = { step: 'signOut', store: name };
    if (change.account !== account) return { ...step, leaves: 'keep' };
    if (change.change === 'close') return { ...step, leaves: 'discardAll' };

    const answered = change.change === 'signOut' && change.question?.stands && change.question.asked.includes(name);
    if (!answered || change.choice === 'keep') return { ...step, leaves: 'keep' };
    return { ...step, leaves: 'discard', otherwise: this.remembers === 'seat' && this.seat.account !== account ? 'keep' : 'ask' };
  }

  // What a finished sign-out left the host to clear, before anybody is asked anything.
  uncleared() {
    const store = this.stores.find(({ standing: { cleanupOwed } }) => cleanupOwed !== undefined);
    return store ? { step: 'clear', store: store.name, ...store.standing.cleanupOwed } : null;
  }

  ordered(change) {
    switch (change.change) {
      case 'resume': return this.resumed();
      case 'signIn': return change.session === undefined ? this.signsIn(change.account, change) : this.signsInBySession(change);
      case 'cancelSignIn': return change.session === undefined ? null : this.cancelsBySession(change);
      case 'signOut': return this.signsOut(change);
      case 'close': return this.closes(change);
      default: throw new Error(`unknown change ${change.change}`);
    }
  }

  // The sign-in the seat remembers goes on with the stores left, and one that never joined the seat's account joins it, once
  // that account needs no re-authentication. A browser asks by its next read of the account.
  resumed() {
    if (this.remembers === 'stores') return null;
    const { account, authPaused, pendingSignIn } = this.seat;
    const signingIn = account === null ? pendingSignIn?.account : authPaused ? undefined : account;
    return signingIn === undefined ? null : this.asks(signingIn);
  }

  unbound() {
    return this.stores.filter(({ standing: { account } }) => account === null);
  }

  asks(account) {
    const stores = this.unbound();
    return stores.length ? { step: 'askSignIn', account, stores: named(stores) } : null;
  }

  // Every store of the browser names the session, or the page reads the account again. A cookie replaced elsewhere moves no
  // work to its successor: each store of another account leaves with Keep.
  signsInBySession(change) {
    const { session } = change;
    const holds = ({ standing: { session: known } }) => known?.id === session && known.state === 'held';
    if (!this.stores.every(holds)) return { step: 'overtaken' };

    const { account } = this.seat.session;
    const other = this.stores.find(({ standing: { account: bound } }) => bound !== null && bound !== account);
    return other ? this.leaves(other, change) : this.signsIn(account, change);
  }

  signsIn(account, { session, question }) {
    // The seat remembers the sign-in before any service is asked, and an account that signs in again resumes where it was.
    if (session === undefined) {
      const begins = this.stores.find(({ standing: store }, index) => (store.account === account ? store.authPaused : index === 0 && store.pendingSignIn?.account !== account));
      if (begins) return { step: 'beginSignIn', store: begins.name, account };
    }

    const left = this.unbound();
    if (left.length === 0) return null;
    if (!question || !left.every(({ name }) => question.asked.includes(name))) return this.asks(account);
    if (!question.stands) return { step: 'checkSignIn', account, stores: named(left) };

    // From the first bind on nothing is asked.
    const [next] = this.remembers === 'seat' ? [...left.filter(({ name }) => name !== this.stores[0].name), ...left] : left;
    return { step: 'signIn', store: next.name, account, asks: question.asked.every((name) => named(left).includes(name)) };
  }

  // The first store the sign-in would bind settles an answer in one tab against a Cancel in another.
  cancelsBySession({ session, asked }) {
    const joining = this.stores.filter(({ name }) => asked.includes(name));
    const settling = joining[0]?.standing;
    if (settling === undefined || settling.account !== null || settling.session?.id !== session) return { step: 'overtaken' };

    const next = joining.find(({ standing: { account, session: known } }) => account === null && known?.id === session && known.state === 'held');
    return next ? { step: 'cancelSignIn', store: next.name, session } : null;
  }

  signsOut(change) {
    const { account, question } = change;
    const bound = this.stores.filter(({ standing: store }) => store.account === account);
    if (bound.length === 0) return null;
    const unasked = bound.filter(({ name }) => !question?.asked.includes(name));
    if (unasked.length) return { step: 'beginSignOut', stores: named(unasked) };
    if (!question.stands) return { step: 'checkSignOut', stores: named(bound) };
    return this.leaves(bound[0], change);
  }

  // Nothing of a deleted account stays, not even what a sign-out cut short set aside with Keep.
  closes(change) {
    const bound = this.stores.find(({ standing: { account } }) => account === change.account);
    if (bound) return this.leaves(bound, change);

    for (const { name, standing: { dormant } } of this.stores) {
      const left = dormant.find(({ account }) => account === change.account);
      if (left) return { step: 'discardUnsent', store: name, replica: left.replica };
    }
    return null;
  }

  // The end of the browser's session is asked of a service, so it comes once every store has left.
  sessionOwed() {
    const store = this.stores.find(({ standing: { session } }) => session?.state === 'owed');
    return store ? { step: 'endSession', store: store.name, session: store.standing.session.id } : null;
  }
}
