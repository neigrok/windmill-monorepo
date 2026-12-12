// The tree picker's choices for one step: the person's roadmaps a step of the one they are in may open, each root followed
// by the roadmaps under it, which of them are opened to show their subtrees, the tree the step opens now, what Find a tree
// narrows the list to, and what a pasted roadmap address came to.

// A tree id as the server mints it: `t_` and sixteen lowercase hex characters.
const TREE_ID = /^t_[0-9a-f]{16}$/;

// The roadmap a text names: this app's share address `<origin>/t/<id>` or app address `<origin>/#/app/<id>`, with or
// without the scheme and with a step after it, or a bare tree id. Null for anything else, which only filters the list.
export function pastedTreeId(text, origin = globalThis.location?.origin ?? '') {
  const typed = text.trim();
  if (TREE_ID.test(typed)) return typed;
  let base;
  try {
    base = new URL(origin);
  } catch {
    return null;
  }
  const { protocol, host } = base;
  const address = typed.startsWith(`${protocol}//`) ? typed.slice(protocol.length + 2) : typed;
  if (!address.startsWith(`${host}/`)) return null;
  const match = /^(?:t\/|#\/app\/)(t_[0-9a-f]{16})(?:#?\?step=[^\s]*)?$/.exec(address.slice(host.length + 1));
  return match ? match[1] : null;
}

export class TreeChoices {
  // `rows` are `{ id, title, parent, depth, done, total, loops }` as `account.openable(from)` lists them: each root, then
  // the roadmaps under it depth first, `parent` naming the roadmap a subtree stands in and `loops` one a pointer from
  // `from` would close a loop with. `open` holds the roadmaps opened to show their subtrees; left out, it is those above
  // what a search found, or with none, those above the choice, so the choice is in view. `pasted` is what the read of an
  // address answered: `{ id, card }` with the roadmap's card or null where none can be read, or `{ id, failed: true }`.
  // `origin` is this app's, whose addresses name roadmaps.
  constructor({ rows, from = '', standing = '', chosen = standing, query = '', open = null, pasted = null, origin = globalThis.location?.origin ?? '' }) {
    this.rows = rows;
    this.from = from;
    this.standing = standing;
    this.query = query;
    this.origin = origin;
    this.byId = new Map(rows.map((row) => [row.id, row]));
    this.below = new Map();
    for (const row of rows) if (row.parent) this.below.set(row.parent.tree, [...this.below.get(row.parent.tree) ?? [], row]);
    this.address = pastedTreeId(query, origin);
    this.pasted = pasted?.id === this.address ? pasted : null;
    this.own = this.address === null ? null : this.byId.get(this.address) ?? null;
    this.chosen = this.byId.has(chosen) ? chosen : '';
    this.unresolved = this.address !== null && this.own === null && this.pasted === null;
    this.failed = this.pasted?.failed === true;
    const card = this.pasted?.card ?? null;
    this.blocked = card && !card.mine ? card : null;
    const asked = query.trim().toLowerCase();
    // What Find found: the address's own roadmap, or every roadmap whose title holds what is typed, at any depth.
    this.found = this.address !== null ? (this.own ? [this.own] : []) : asked ? rows.filter((row) => row.title.toLowerCase().includes(asked)) : null;
    this.open = open ?? new Set((this.found ?? [this.byId.get(this.chosen)].filter(Boolean)).flatMap((row) => this.above(row).map((up) => up.id)));
    // A search keeps what it found, the roadmaps above each, to hold it, and those under each, to open it to.
    const kept = this.found && new Set(this.found.flatMap((row) => [...this.above(row), row, ...this.under(row)].map((each) => each.id)));
    this.shown = rows.filter((row) => (!kept || kept.has(row.id)) && this.above(row).every((up) => this.open.has(up.id)));
    Object.freeze(this);
  }

  // The roadmaps above a row, its root first.
  above(row) {
    const path = [];
    for (let up = row.parent && this.byId.get(row.parent.tree); up; up = up.parent && this.byId.get(up.parent.tree)) path.unshift(up);
    return path;
  }

  // Every roadmap under a row, depth first.
  under(row) {
    return (this.below.get(row.id) ?? []).flatMap((child) => [child, ...this.under(child)]);
  }

  // Whether a row has subtrees to open it to.
  holds(row) { return this.below.has(row.id); }

  // Why a row would close a loop: it is the tree the step stands in, one of the trees above that, or one that opens it.
  // Null for a row the step may open.
  loop(row) {
    if (!row.loops) return null;
    if (row.id === this.from) return 'self';
    const home = this.byId.get(this.from);
    return home && this.above(home).some((up) => up.id === row.id) ? 'holds' : 'opens';
  }

  // What a pasted address came to, once known: one of the person's own roadmaps, one they can only read, or none they can read.
  get outcome() {
    if (this.address === null) return null;
    if (this.own || this.pasted?.card?.mine) return 'own';
    if (this.blocked) return 'readable';
    return this.pasted && !this.failed ? 'unreadable' : null;
  }

  get searched() { return this.query.trim() !== ''; }
  // What a search found, the blocked row of an address included.
  get count() { return (this.found?.length ?? this.shown.length) + (this.blocked ? 1 : 0); }
  // The trees at the top of the list.
  get trees() { return this.rows.filter((row) => row.parent === null).length; }
  // Whether the person has a tree beside the one the step stands in.
  get others() { return this.rows.some((row) => row.id !== this.from); }
  // Attach acts on a choice the person can see: the chosen row is on screen, closes no loop and is not the tree the step opens.
  get attachable() {
    return this.chosen !== '' && this.chosen !== this.standing && !this.chosenRow.loops && this.shown.some((row) => row.id === this.chosen);
  }
  get chosenRow() { return this.byId.get(this.chosen) ?? null; }

  with(changes) {
    const { rows, from, standing, chosen, query, open, pasted, origin } = this;
    return new TreeChoices({ rows, from, standing, chosen, query, open, pasted, origin, ...changes });
  }

  // A new search opens the list anew to what it finds; an address of one of the person's own roadmaps chooses its row, as
  // a press on it would.
  search(query) {
    const found = this.with({ query, open: null });
    return found.own ? found.choose(found.own.id) : found;
  }
  // A row that would close a loop takes no choice.
  choose(id) { return this.byId.get(id)?.loops ? this : this.with({ chosen: id }); }
  // Opens a row to its subtrees, or closes it.
  toggle(id) {
    const open = new Set(this.open);
    if (!open.delete(id)) open.add(id);
    return this.with({ open });
  }
  resolved(pasted) { return this.with({ pasted }); }

  // The list read again, as after a fork: the search is over and the choice stands where its row still does.
  listed(rows) { return this.with({ rows, query: '', open: null, pasted: null }); }
}
