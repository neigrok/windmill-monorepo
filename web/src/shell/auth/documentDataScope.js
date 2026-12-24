// Whose data this document holds in its memory, beside the stores: what a product keeps there (`routes.session`) stands only
// while the scope is ready for the owner it was kept under.

export class DocumentDataScope {
  constructor({ invalidate = () => {}, report = () => {} } = {}) {
    this.snapshot = Object.freeze({ epoch: 0, phase: 'pending', owner: null });
    this.listeners = new Set();
    this.invalidate = invalidate;
    this.report = report;
    this.ticket = null;
    this.read = Object.freeze({
      getSnapshot: () => this.snapshot,
      subscribe: (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); },
    });
  }

  publish(snapshot) {
    this.snapshot = Object.freeze(snapshot);
    for (const listener of this.listeners) listener();
  }

  // A store leaves its holder for `owner`: the change that began already goes on, and data that is that owner's already needs
  // none, so the stores that leave after the one it belongs to begin nothing.
  turnTo(owner) {
    if (this.snapshot.phase === 'changing') return this.ticket;
    return this.sameOwner(this.snapshot.owner, owner) ? this.ticket : this.begin(owner);
  }

  begin(owner) {
    const target = Object.freeze({ ...owner });
    const ticket = Object.freeze({ epoch: this.snapshot.epoch + 1, owner: target });
    this.ticket = ticket;
    this.snapshot = Object.freeze({ epoch: ticket.epoch, phase: 'changing', owner: target });
    try { this.invalidate(); } catch { this.report(); }
    for (const listener of this.listeners) listener();
    return ticket;
  }

  // The document's data is ready for the owner every replica's engine (`engines`) holds once each has settled and they all
  // name the same one: an account's replica bound, or the anon replica.
  reconcile(engines, ticket = this.ticket) {
    const owners = engines.map((engine) => (engine && !engine.restoring ? engine.settledHolder() : null));
    if (!owners.length || owners.includes(null)) return false;
    const [owner] = owners;
    if (!owners.every((each) => this.sameOwner(each, owner))) return false;
    if (this.snapshot.phase === 'changing') {
      if (ticket !== this.ticket || ticket.epoch !== this.snapshot.epoch || !this.sameOwner(owner, ticket.owner)) return false;
      this.publish({ ...this.snapshot, phase: 'ready' });
      return true;
    }
    if (this.snapshot.phase === 'ready') return this.sameOwner(owner, this.snapshot.owner);
    this.publish({ ...this.snapshot, phase: 'ready', owner: Object.freeze(owner) });
    return true;
  }

  sameOwner(left, right) { return left?.kind === right?.kind && left?.id === right?.id; }
}
