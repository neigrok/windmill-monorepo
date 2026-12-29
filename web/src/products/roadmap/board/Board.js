// Three columns of the domain's Board (`BoardRead`): filter, search and branch narrow the cards, never the states or
// progress.

import { COLUMN_OF_STATE, domainReading, readBoard, readRevealing } from '../model/domainReads.js';

export const BOARD_SORTS = ['roadmap', 'newest', 'oldest'];
export const DONE_RECENT_LIMIT = 12;


// A card of the domain's Board with its step: what a Locked card needs and an Up next card opens, by step.
class BoardCard {
  constructor(tree, card) {
    this.step = tree.nodesById.get(card.id);
    this.opening = this.step.opening ?? null;
    this.column = card.column;
    this.unlockCount = card.unlockCount;
    this.needs = card.needs && { need: tree.nodesById.get(card.needs.first), extra: card.needs.extra, toGo: card.needs.toGo };
    this.unlocks = card.unlocks && { first: tree.nodesById.get(card.unlocks.first), extra: card.unlocks.extra };
  }

  get id() { return this.step.id; }
  get toGo() { return this.needs?.toGo ?? 0; }
}

class BoardColumn {
  constructor(name, cards, shown) {
    this.name = name;
    this.cards = cards;
    this.shown = shown;
  }

  get count() { return this.cards.length; }
}

// What narrows and orders the Board: the sort, the kinds on (OR), the search text and the branch in scope. Every change
// returns a new query. Clearing filters takes the kinds and the search and leaves the branch, which clears on its own.
export class BoardQuery {
  constructor({ sort = 'roadmap', kinds = [], search = '', branch = null } = {}) {
    if (!BOARD_SORTS.includes(sort)) throw new Error(`Unknown board sort "${sort}"`);
    this.sort = sort;
    this.kinds = kinds;
    this.search = search;
    this.branch = branch;
    Object.freeze(this);
  }

  get searching() { return this.search.trim() !== ''; }

  // The way out an emptied column names: the search, the kinds, both, or none while only the branch narrows.
  get recovery() {
    const kinds = this.kinds.length > 0;
    if (this.searching && kinds) return 'both';
    if (this.searching) return 'search';
    if (kinds) return 'kinds';
    return null;
  }

  with(change) {
    return new BoardQuery({ ...this, ...change });
  }

  // The query with each part that alone hides `step` cleared, as the domain reads them; itself where none does.
  revealing(step, tree) {
    const cleared = readRevealing(tree, { ...this, reveal: step.id }) ?? {};
    if (Object.keys(cleared).length === 0) return this;
    return this.with(cleared);
  }

  sortedBy(sort) { return this.with({ sort }); }
  searchingFor(search) { return this.with({ search }); }
  inBranch(branch) { return this.with({ branch }); }

  toggledKind(hue) {
    return this.with({ kinds: this.kinds.includes(hue) ? this.kinds.filter((kind) => kind !== hue) : [...this.kinds, hue] });
  }

  // `what` is 'search', 'kinds', 'both', 'sort' or 'branch'.
  without(what) {
    if (what === 'search') return this.with({ search: '' });
    if (what === 'kinds') return this.with({ kinds: [] });
    if (what === 'both') return this.with({ search: '', kinds: [] });
    if (what === 'sort') return this.with({ sort: 'roadmap' });
    if (what === 'branch') return this.with({ branch: null });
    throw new Error(`Unknown board query part "${what}"`);
  }

  // Kinds narrow only among the hues a filter offers, so a kind with no control left on screen never hides a step.
  among(hues) {
    const kinds = this.kinds.filter((kind) => hues.includes(kind));
    return kinds.length === this.kinds.length ? this : this.with({ kinds });
  }
}

// The domain's Board of the room's roadmap, its cards by step.
export class Board {
  #tree;
  #graph;

  constructor(tree, progress, options = new BoardQuery()) {
    const query = options instanceof BoardQuery ? options : new BoardQuery(options);
    const read = readBoard(tree, progress, { sort: query.sort, kinds: query.kinds, search: query.search, branch: query.branch }).result();
    const cards = new Map(read.cards.map((card) => [card.id, new BoardCard(tree, card)]));

    this.treeId = tree.id;
    const reading = domainReading(tree, progress);
    this.#tree = tree;
    this.#graph = reading.graph;
    this.states = reading.states;
    this.overall = read.overall;
    this.sort = read.sort;
    this.branch = read.branch === null ? null : tree.nodesById.get(read.branch);
    const columns = new Map(read.columns.map((column) => [column.name, new BoardColumn(column.name, column.ids.map((id) => cards.get(id)), column.shown.length)]));
    this.locked = columns.get('locked');
    this.upNext = columns.get('upNext');
    this.done = columns.get('done');
  }

  get columns() { return [this.locked, this.upNext, this.done]; }

  columnOf(id) {
    return COLUMN_OF_STATE[this.states.get(id)] ?? null;
  }

  // The steps one step still needs first and the ones that come right after it, by id.
  around(id) {
    if (!this.states.has(id)) return { needed: [], after: [] };
    return { needed: this.#graph.unmet(id), after: this.#tree.childrenOf(id).map((step) => step.id) };
  }

  // The cards a column shows: above twelve, Done folds to its twelve newest completions and a Show all row until expanded.
  shownCards(name, { doneExpanded = false } = {}) {
    const column = this[name];
    const folded = !doneExpanded && column.shown < column.count;
    return { cards: folded ? column.cards.slice(0, column.shown) : column.cards, folded, total: column.count };
  }

  recentDone() {
    return this.shownCards('done');
  }
}

// `leaving` holds each step that leaves its column with the column it goes to, null where the roadmap no longer holds it.
export function regroup(previous, next) {
  const arrived = new Set();
  const leaving = new Map();
  const moved = [];
  if (previous.treeId !== next.treeId) return { arrived, leaving, moved };
  for (const [id, state] of next.states) {
    const before = previous.states.get(id);
    if (state === 'available' && before === 'locked') arrived.add(id);
    if (state !== 'complete' && before === undefined) arrived.add(id);
    if (before !== undefined && state !== before) {
      const to = next.columnOf(id);
      leaving.set(id, to);
      moved.push({ id, from: previous.columnOf(id), to });
    }
  }
  for (const id of previous.states.keys()) if (!next.states.has(id)) leaving.set(id, null);
  return { arrived, leaving, moved };
}
