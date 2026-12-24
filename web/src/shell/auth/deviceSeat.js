// Who holds the browser, as the reads of the account find it and the stores remember it. The session owner confirms the
// account with the server, or restores an offline bound replica whose account matches the cached hint. A lapse retains that
// account's device work until sign-in; an explicit sign-out or a different account makes every product forget its device
// residue. Every account change reaches each of the device's replicas (`SyncReplicas`), in the order `ReplicaTransitions`
// keeps, and each product hears it with its own replica's engine.

// How long the seat waits on one product's `sync.seatWillChange` before it changes without it.
export const SEAT_WILL_CHANGE_MS = 5000;

// The account whose replica `engine` holds bound with no account change under way in it, or null.
export function restoredDeviceHolder(engine) {
  const meta = engine?.device?.meta;
  if (!engine || engine.closed || engine.signingOut || meta?.signOut || meta?.deviceCleanup || meta?.session?.state === 'owed' || meta?.closingAccount) return null;
  const replica = engine.device?.activeReplica?.meta;
  return replica?.state === 'bound' ? replica.account : null;
}

export class DeviceSeat {
  constructor(products, replicas, { reportCredential = () => {}, reportWillChange = () => {}, timers = globalThis } = {}) {
    this.account = null;
    this.previousAccount = null;
    // The products that forgot the previous account already, each as its own replica's cleanup ran.
    this.forgot = new Set();
    this.lapsed = false;
    this.confirmed = false;
    this.products = products;
    this.replicas = replicas;
    this.reportCredential = reportCredential;
    this.reportWillChange = reportWillChange;
    this.timers = timers;
    this.credentialReported = false;
  }

  // The product whose replica `session` is.
  productOf(session) {
    return this.products.find(({ id }) => id === session.product);
  }

  // What `session`'s product does before the seat changes there (`sync.seatWillChange(engine)`), before a sign-in binds the
  // replica to an account and before a sign-out finishes: awaited for at most SEAT_WILL_CHANGE_MS. A hook that throws or runs
  // past that is reported (`failed` or `timeout`) and the seat changes without it; a write it makes later is its own to fence
  // to the seat it began under.
  async willChange(session) {
    const product = this.productOf(session);
    const hook = product?.sync?.seatWillChange;
    if (!hook) return;

    let timer;
    const late = new Promise((resolve) => { timer = this.timers.setTimeout(() => resolve({ outcome: 'timeout' }), SEAT_WILL_CHANGE_MS); });
    const done = Promise.resolve().then(() => hook(session.engine)).then(() => null, (error) => ({ outcome: 'failed', error }));
    const missed = await Promise.race([done, late]);
    this.timers.clearTimeout(timer);
    if (missed) this.reportWillChange(product.id, missed.outcome, missed.error);
  }

  // The durable bound replica remembers the holder, without granting session authority. A holder this page settled stands;
  // settled with none, it takes the one another tab bound since.
  restoreHolder(engine) {
    if (this.confirmed && this.previousAccount) return;
    this.previousAccount = restoredDeviceHolder(engine);
  }

  // `session`'s product forgets what its finished sign-out leaves (`forgetDevice(change, engine)`).
  async finishDeviceCleanup(change, session) {
    await this.productOf(session)?.forgetDevice?.(change, session.engine);
    if (this.previousAccount === change.previous) this.forgot.add(session.product);
  }

  // The session each replica's store knows, for `tellSession` once the read of the account asked now is answered.
  knownSessions() {
    return this.replicas.sessions.map(({ engine }) => engine.knownSession());
  }

  // Tells every replica's engine which session the account's read found, with the replica that session last pushed for to its
  // service (engine.md §9.1): null for none, undefined for a blip. `known` is what the stores knew as the read was asked. It
  // answers `heard`, whether every store took note of it, and `overtaken`, that another tab's session or sign-out came between, so
  // only a new read says who is signed in. A tell that fails is reported once a page, and the read goes on.
  async tellSession(read, known) {
    let heard = true;
    for (const [index, session] of this.replicas.sessions.entries()) {
      const held = read?.user ? { id: read.session, account: read.user.id, pushedReplica: read.pushedReplicas[session.pushedReplicaKey] } : null;
      try {
        if (!await session.engine.hearSession(read === undefined ? undefined : held, known[index])) return { heard: false, overtaken: true };
      } catch (error) {
        heard = false;
        if (!this.credentialReported) this.reportCredential(error);
        this.credentialReported = true;
      }
    }
    return { heard, overtaken: false };
  }

  // Whether `me`, a read of the account, is the one that lapses the seat: no session, outside a sign-out, while the seat holds
  // an account and the engine's replica is still bound. The browser's cookie is then one no live session holds.
  lapses(me, engine, { signedOut = false } = {}) {
    return me === null && !signedOut && !this.lapsed && Boolean(this.previousAccount)
      && engine.device.activeReplica.meta.state === 'bound';
  }

  // `me` is a user, null for a real 401, undefined for a blip. Returns null when nothing changes.
  receive(me, { signedOut = false } = {}) {
    if (me === undefined) {
      if (this.confirmed) return null;
      return { status: 'ghost', user: null, account: null, confirmed: false };
    }

    const previous = this.previousAccount;
    const next = me?.id ?? null;
    this.account = me ?? null;
    this.lapsed = !me && !!previous && !signedOut;
    if (next || signedOut) this.previousAccount = next;
    this.confirmed = true;
    if (previous && previous !== next && (next || signedOut)) {
      for (const product of this.products) if (!this.forgot.has(product.id)) forget(product, { previous, next }, this.replicas.of(product.id).engine);
      this.forgot.clear();
    }
    return { status: me ? 'signed-in' : 'ghost', user: me ?? null, account: me ?? null, confirmed: true };
  }
}

// Guarded per product and never awaited: one hanging cleanup must not block the others.
function forget(product, change, engine) {
  try {
    const done = product.forgetDevice?.(change, engine);
    if (done && typeof done.then === 'function') done.catch((error) => complain(product, error));
  } catch (error) {
    complain(product, error);
  }
}

function complain(product, error) {
  console.error(`forgetDevice failed for product "${product?.id}" — its device residue may survive this account change`, error);
}
