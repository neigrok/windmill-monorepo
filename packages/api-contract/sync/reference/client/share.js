// The share some products have of a replica, told by the registry that reads it (§7.10, §7.13): their scopes, their
// entries, their notices, their device rows and their undo journal. A store owns the share its registry declares and
// leaves the rest alone, and a carry takes one product's.

import { Replica } from './replica.js';

const PULLED = ['confirmed', 'spentIds', 'cursors', 'staging', 'known'];
const byScope = (records, keeps) => Object.fromEntries(Object.entries(records).filter(([scope]) => keeps(scope)));

export class ProductShare {
  constructor(registry, products) {
    this.registry = registry;
    this.products = new Set(products);
  }

  static declaredBy(registry) {
    return new ProductShare(registry, Object.keys(registry.products));
  }

  holdsScope(scope) {
    return this.products.has(this.registry.productOfRef(scope));
  }

  // An entry goes whole: one scope it predicts outside the share leaves all of it out.
  holdsEntry(entry) {
    return this.holdsScope(entry.scope) && (entry.predictions ?? []).every(({ scope }) => this.holdsScope(scope));
  }

  // Whether the replica holds anything of the share, and anything outside it.
  isHeldBy(replica) {
    return !this.takeFrom(replica.clone(), replica.meta).holdsNothing();
  }

  isOutgrownBy(replica) {
    const rest = replica.clone();
    this.takeFrom(rest, rest.meta);
    return !rest.holdsNothing();
  }

  // Drops what a server told the replica of the share: `parts` of its rows, spent ids, cursors, staging and known scopes.
  dropPulled(replica, parts = PULLED) {
    for (const part of parts) replica[part] = byScope(replica[part], (scope) => !this.holdsScope(scope));
  }

  // Takes the share out of `replica` into a replica of its own under `meta`.
  takeFrom(replica, meta) {
    const taken = new Replica({ meta });
    for (const part of PULLED) taken[part] = byScope(replica[part], (scope) => this.holdsScope(scope));
    this.dropPulled(replica);
    const split = (records, holds) => [records.filter(holds), records.filter((record) => !holds(record))];
    const actedHere = ({ sourceEntries, slots }) => (sourceEntries ?? slots).every(({ originScope }) => this.holdsScope(originScope));
    [taken.outbox, replica.outbox] = split(replica.entries(), (entry) => this.holdsEntry(entry));
    [taken.notices, replica.notices] = split(replica.notices, ({ scope }) => this.holdsScope(scope));
    [taken.journal, replica.journal] = split(replica.journal, actedHere);
    [taken.inverses, replica.inverses] = split(replica.inverses, actedHere);
    [taken.cancellations, replica.cancellations] = split(replica.cancellations, actedHere);
    for (const product of Object.keys(replica.device)) {
      if (!this.products.has(product)) continue;
      taken.device[product] = replica.device[product];
      delete replica.device[product];
    }
    return taken;
  }
}
