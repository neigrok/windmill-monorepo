// @ts-check

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {{ t: string, id: string }} Subject */
/** @typedef {'pastBound' | 'capFilled' | 'roadmapDeleted' | 'accessEnded'} KeptReason */
/** @typedef {{ id: string, reason: KeptReason, subject: Subject, values: Record<string, Json>, named: string }} Kept */
/**
 * A refusal the carry-over placed a roadmap after: its notice; whether the notice may go; each part of it the kept list has
 * cleared, by the part's id, with the roadmap it became, null where it was discarded; and each stage of the carry's act
 * that could not apply what the notice holds (`edits` or `coach`).
 * @typedef {{ notice: string, settles: boolean, cleared?: Readonly<Record<string, string | null>>, unapplied?: readonly string[] }} CarryRefusal
 */

// Whether one stamp `ms:counter:actor` of the old bundle's clock is newer than another.
/** @param {string} a @param {string} b */
function newer(a, b) {
  const [msA = 0, counterA = 0] = a.split(':').map(Number);
  const [msB = 0, counterB = 0] = b.split(':').map(Number);
  return msA !== msB ? msA > msB : counterA > counterB;
}

// §8.2 The ledger of what the carry-over carried of one old roadmap, a device row of the replica it went to
// (`carry:<old id>`), written in the act that carried it. `to` is the roadmap it became, null where it was not carried
// (not the person's); `created` whether the carry-over made `to` itself, so the old stores stay until the server takes
// that creation; `frontier` the newest stamp of each writer of the old bundle whose changes it carried, so a change an
// old tab makes after it is carried again and nothing before it twice; `items` each workspace item carried, by its old
// key, with a digest of what it held; `marks` a digest of the marks left undrained it carried; `kept` each record it set
// aside for §6's one list, with its reason and its words. The row never leaves the device.
export class CarryLedger {
  /**
   * @param {{ to?: string | null, created?: boolean, frontier?: Record<string, string>, items?: Record<string, string>, marks?: string | null, kept?: readonly Kept[],
   *   refusal?: CarryRefusal | null }} ledger
   */
  constructor({ to = null, created = false, frontier = {}, items = {}, marks = null, kept = [], refusal = null } = {}) {
    this.to = to;
    this.created = created;
    this.frontier = Object.freeze({ ...frontier });
    this.items = Object.freeze({ ...items });
    this.marks = marks;
    this.kept = Object.freeze([...kept]);
    // The refusal of a creation the carry-over made, after which it placed the roadmap again: its notice, whether the
    // notice may go, every Coach record it holds written again, and what of it the kept list has cleared.
    this.refusal = refusal === null ? null : Object.freeze({ notice: refusal.notice, settles: refusal.settles,
      ...(Object.keys(refusal.cleared ?? {}).length === 0 ? {} : { cleared: Object.freeze({ ...refusal.cleared }) }),
      ...(refusal.unapplied?.length ? { unapplied: Object.freeze([...refusal.unapplied]) } : {}) });
    Object.freeze(this);
  }

  /** @param {string} old */
  static key(old) { return `carry:${old}`; }

  /** @param {string} key */
  static isLedger(key) { return key.startsWith('carry:'); }

  /** @param {unknown} json */
  static of(json) {
    if (json === null || typeof json !== 'object' || Array.isArray(json)) return new CarryLedger();
    const row = /** @type {Record<string, any>} */ (json);
    const strings = (/** @type {unknown} */ value) => (value !== null && typeof value === 'object' && !Array.isArray(value)
      ? Object.fromEntries(Object.entries(value).filter(([, each]) => typeof each === 'string')) : {});
    const said = row.refusal;
    const refusal = said !== null && typeof said === 'object' && typeof said.notice === 'string'
      ? { notice: said.notice, settles: said.settles === true,
        cleared: said.cleared !== null && typeof said.cleared === 'object' && !Array.isArray(said.cleared)
          ? Object.fromEntries(Object.entries(said.cleared).filter(([, to]) => to === null || typeof to === 'string')) : {},
        unapplied: Array.isArray(said.unapplied) ? said.unapplied.filter((/** @type {unknown} */ stage) => typeof stage === 'string') : [] } : null;
    return new CarryLedger({ to: typeof row.to === 'string' ? row.to : null, created: row.created === true, frontier: strings(row.frontier), items: strings(row.items),
      marks: typeof row.marks === 'string' ? row.marks : null, kept: Array.isArray(row.kept) ? row.kept.map((each) => ({ ...each, named: typeof each?.named === 'string' ? each.named : '' })) : [],
      refusal });
  }

  // The ledger with another carry's entry added: its roadmap where it names one, and whether the carry-over made it, each
  // writer's newer stamp, its items and marks, each record it kept that this one does not hold, and the refusal it placed
  // the roadmap after where it names one. Of the same notice it keeps every part the kept list cleared and every stage
  // either names as unapplied, and the notice settles where either says so while no such stage is left uncleared.
  /** @param {CarryLedger} entry */
  merging(entry) {
    const frontier = { ...this.frontier };
    for (const [actor, stamp] of Object.entries(entry.frontier)) if (frontier[actor] === undefined || newer(stamp, frontier[actor] ?? '')) frontier[actor] = stamp;
    const known = new Set(this.kept.map((each) => each.id));
    const [held, given] = [this.refusal, entry.refusal];
    const refusal = held !== null && given !== null && given.notice === held.notice ? CarryLedger.settling({ notice: given.notice,
      settles: held.settles || given.settles, cleared: { ...held.cleared, ...given.cleared }, unapplied: [...new Set([...held.unapplied ?? [], ...given.unapplied ?? []])] })
      : given ?? held;
    return new CarryLedger({ to: entry.to ?? this.to, created: entry.to === null ? this.created : entry.created, frontier, items: { ...this.items, ...entry.items },
      marks: entry.marks ?? this.marks,
      kept: [...this.kept, ...entry.kept.filter((each) => !known.has(each.id))], refusal });
  }

  // The ledger with one part of its refusal's notice cleared, as the roadmap `to` it became, null where it was discarded;
  // the notice may go once `left` parts of it are none.
  /** @param {string} part @param {string | null} to @param {number} left */
  clearing(part, to, left) {
    const refusal = this.refusal === null ? null : CarryLedger.settling({ ...this.refusal, settles: left === 0, cleared: { ...this.refusal.cleared, [part]: to } });
    return new CarryLedger({ to: this.to, created: this.created, frontier: this.frontier, items: this.items, marks: this.marks, kept: this.kept, refusal });
  }

  // Whether the ledger names the roadmap `tree`: as the roadmap it became, or as one a part of its refusal's notice became.
  /** @param {string} tree */
  names(tree) { return this.to === tree || Object.values(this.refusal?.cleared ?? {}).includes(tree); }

  // The ledger with the roadmap `from` named `to` wherever it names it.
  /** @param {string} from @param {string} to */
  renaming(from, to) {
    const named = (/** @type {string | null} */ tree) => (tree === from ? to : tree);
    const refusal = this.refusal === null ? null : { ...this.refusal,
      cleared: Object.fromEntries(Object.entries(this.refusal.cleared ?? {}).map(([part, tree]) => [part, named(tree)])) };
    return new CarryLedger({ to: named(this.to), created: this.created, frontier: this.frontier, items: this.items, marks: this.marks, kept: this.kept, refusal });
  }

  // A refusal that settles only while every stage it names as unapplied is cleared: what could not apply is never hidden.
  /** @param {CarryRefusal} refusal @returns {CarryRefusal} */
  static settling(refusal) {
    return { ...refusal, settles: refusal.settles && (refusal.unapplied ?? []).every((stage) => Object.hasOwn(refusal.cleared ?? {}, stage)) };
  }

  // The ledger less one record it set aside.
  /** @param {string} id */
  without(id) {
    return new CarryLedger({ to: this.to, created: this.created, frontier: this.frontier, items: this.items, marks: this.marks,
      kept: this.kept.filter((each) => each.id !== id), refusal: this.refusal });
  }

  // Whether the old bundle's change under `stamp` was carried.
  /** @param {string} stamp */
  carried(stamp) {
    const [, , ...actor] = stamp.split(':');
    const seen = this.frontier[actor.join(':')];
    return seen !== undefined && !newer(stamp, seen);
  }

  get json() {
    /** @type {Json} */
    const json = { to: this.to, created: this.created, frontier: { ...this.frontier }, items: { ...this.items }, marks: this.marks,
      kept: this.kept.map((each) => ({ id: each.id, reason: each.reason, subject: { ...each.subject }, values: each.values, named: each.named })),
      ...(this.refusal === null ? {} : { refusal: { notice: this.refusal.notice, settles: this.refusal.settles,
        ...(this.refusal.cleared === undefined ? {} : { cleared: { ...this.refusal.cleared } }),
        ...(this.refusal.unapplied === undefined ? {} : { unapplied: [...this.refusal.unapplied] }) } }) };
    return json;
  }
}

// Roadmap's hook for engine.md §7.7 write map step 1: a roadmap the server joined to another, the sub-roadmap someone
// planted under the same step since, renamed in each carry ledger, so the ledger names where the person's work went. No
// other roadmap device row names a roadmap in its value.
/** @param {string} product @param {string} key @param {Json} value @param {string} type @param {Json} from @param {Json} to @returns {Json} */
export function rewriteDeviceValue(product, key, value, type, from, to) {
  if (product !== 'roadmap' || type !== 'tree' || !CarryLedger.isLedger(key) || typeof from !== 'string' || typeof to !== 'string') return value;
  const ledger = CarryLedger.of(value);
  return ledger.names(from) ? ledger.renaming(from, to).json : value;
}
