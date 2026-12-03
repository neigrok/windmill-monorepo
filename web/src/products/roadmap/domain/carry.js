// @ts-check

import { ActDecision, ActPlan, ScopedPlan } from '../../../platform/domain-kit/acts.js';
import { Id, compareText } from '../../../platform/domain-kit/entities.js';
import { Placement } from '../../../platform/domain-kit/reading.js';
import { Plan } from '../../../platform/domain-kit/plans.js';
import { Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation } from '../../../platform/domain-kit/values.js';
import { hashText } from '../../../platform/sync/core/encoding.js';
import { between, isOrderKey } from '../../../../../packages/api-contract/sync/reference/core/fracindex.js';
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { Stamp } from '../../../../../packages/api-contract/sync/reference/core/stamp.js';
import { CoachMessage, CoachProposal, CoachThread, CoachWriteFate } from './conversation.js';
import { RoadmapKind, RoadmapKindValue } from './kinds.js';
import { StepMark, StepMarkValue, StepPointer } from './progress.js';
import { HUES, HeldRecord, RoadmapRefusals, RoadmapScopes, RoadmapSpecs, gone, writeIn } from './roadmapRules.js';
import { Roadmap, RoadmapMeta, RoadmapMetaValue, RoadmapValue, SubtreePlace } from './roadmaps.js';
import { ImportUnit, RoadmapLink, RoadmapLinkValue, RoadmapStep, RoadmapStepValue, importChunks } from './steps.js';
import { StepLink, StepNote, StepNoteValue, Subtask } from './workspace.js';

/** @typedef {import('../../../platform/domain-kit/acts.js').ActReader} ActReader */
/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/time.js').Moment} Moment */
/** @typedef {import('../../../../../packages/api-contract/sync/reference/core/registry.js').Registry} Registry */
/** @typedef {{ t: string, id: string }} Subject */
/** @typedef {{ id: string, hue: string, label: string, description: string }} OldKind */
/** @typedef {{ id: string, label: string, icon: string, color: string, description: string, links: { url: string, label: string }[], order: string }} OldStep */
/** @typedef {{ title: string, guide: string, kinds: OldKind[], steps: OldStep[], links: string[][] }} OldRoadmap */
/** @typedef {'pastBound' | 'capFilled' | 'roadmapDeleted' | 'accessEnded'} KeptReason */
/** @typedef {{ id: string, reason: KeptReason, subject: Subject, values: Record<string, Json>, named: string }} Kept */
/**
 * A refusal the carry-over placed a roadmap after: its notice; whether the notice may go; each part of it the kept list has
 * cleared, by the part's id, with the roadmap it became, null where it was discarded; and each stage of the carry's act
 * that could not apply what the notice holds (`edits` or `coach`).
 * @typedef {{ notice: string, settles: boolean, cleared?: Readonly<Record<string, string | null>>, unapplied?: readonly string[] }} CarryRefusal
 */

// §8.2 What a browser holds: the rules the carry-over follows as it moves what roadmap's old bundle kept into the
// replica. Only a browser that ran the old bundle holds its stores, so these rules are the web's alone.

// The id a carried thing takes, derived from its old one, so carrying twice writes nothing twice: a roadmap the server
// holds for someone else, or as spent, takes a fresh roadmap id, and each workspace item its own.
export const CarriedIds = Object.freeze({
  /** @param {string} old */
  roadmap: (old) => `t_${hashText(jcs(['roadmap', old])).slice(0, 16)}`,
  /** @param {string} type @param {string} tree @param {string} step @param {string} old */
  item: (type, tree, step, old) => hashText(jcs([type, tree, step, old])).slice(0, 32),
});

// A carried roadmap's steps keep their order: each old key that still sorts after the one before it stands, and every
// other step takes a key in its place, as production's move does (§8.1). `keys` are in the old bundle's order.
/** @param {string[]} keys */
export function carriedOrds(keys) {
  /** @type {string[]} */
  const ords = [];
  /** @type {string | null} */
  let previous = null;
  const stands = (/** @type {string | undefined} */ key, /** @type {string | null} */ after) => key !== undefined && isOrderKey(key) && (after === null || key > after);
  keys.forEach((key, index) => {
    if (stands(key, previous)) {
      ords.push(key);
      previous = key;
      return;
    }
    const next = keys.slice(index + 1).find((later) => stands(later, previous)) ?? null;
    const placed = between(previous, next);
    ords.push(placed);
    previous = placed;
  });
  return ords;
}

// A record set aside whole, in the words it held, rather than cut short (§8.2): it goes to §6's one list, named by its
// own words or, where it has none that name it, by what it belongs to (`named`, a step's or a roadmap's name).
/**
 * @param {string} old
 * @param {KeptReason} reason
 * @param {Subject} subject
 * @param {Record<string, Json>} values
 * @param {string} [named]
 * @returns {Kept}
 */
export function kept(old, reason, subject, values, named = '') {
  return Object.freeze({ id: hashText(jcs([old, subject, values])).slice(0, 16), reason, subject, values, named });
}

// The bounds of §4 a workspace item the old bundle kept is held to, by its type: each field and its spec.
/** @type {Readonly<Record<'subtask' | 'stepLink' | 'stepNote', [string, import('../../../platform/domain-kit/values.js').TextSpec][]>>} */
const ITEM_BOUNDS = Object.freeze({
  subtask: [['label', RoadmapSpecs.subtask]],
  stepLink: [['url', RoadmapSpecs.url], ['title', RoadmapSpecs.linkTitle]],
  stepNote: [['text', RoadmapSpecs.note]],
});

// §8.2 Whether a workspace item the old bundle kept stands within the bounds of §4. One past a bound is set aside whole
// before the act that carries the rest, as `CarriedRoadmap` sets aside a record, so that act is never refused for it.
/**
 * @param {'subtask' | 'stepLink' | 'stepNote'} type
 * @param {Record<string, Json>} values
 */
export function withinBounds(type, values) {
  try {
    for (const [field, spec] of ITEM_BOUNDS[type]) spec.apply(String(values[field] ?? ''), new Path(field));
    return true;
  } catch (error) {
    if (!(error instanceof Violation)) throw error;
    return false;
  }
}

// What a roadmap the old bundle kept comes to as the engine's records: its words, its kinds in their order, its steps
// in theirs and the links among them. A colour the engine does not know reads as terracotta and a link with no address
// carries nothing, as the old server read them. A record that fails its type's checks, or that would pass its type's
// cap, is set aside in `kept`, and with a step every link that touches it.
export class CarriedRoadmap {
  /**
   * @param {string} old the roadmap's id in the old store
   * @param {OldRoadmap} roadmap
   * @param {Registry} registry
   * @param {Moment} moment
   */
  constructor(old, { title, guide, kinds, steps, links }, registry, moment) {
    /** @type {Kept[]} */
    this.kept = [];
    const cap = (/** @type {string} */ type) => registry.type(type)?.cap ?? Infinity;
    /** @type {(subject: Subject, values: Record<string, Json>, make: () => any) => any} */
    const checked = (subject, values, make) => {
      try {
        return make();
      } catch (error) {
        if (!(error instanceof Violation)) throw error;
        this.kept.push(kept(old, 'pastBound', subject, values));
        return null;
      }
    };
    const blank = RoadmapMetaValue.blank();
    this.meta = checked({ t: RoadmapMeta.type, id: 'meta' }, { title, guide }, () => new Valid(blank.with({ title, guide }), moment, ['title', 'guide']))
      ?? new Valid(blank, moment, ['title', 'guide']);
    const kindOrds = carriedOrds(kinds.map(() => ''));
    this.kinds = this.capped(old, RoadmapKind.type, cap(RoadmapKind.type), kinds.flatMap((kind, index) => {
      const values = { hue: kind.hue, label: kind.label, description: kind.description };
      const made = checked({ t: RoadmapKind.type, id: kind.id }, values,
        () => new Valid(new RoadmapKindValue(new Id(kind.id, RoadmapKind), { ...values, ord: kindOrds[index] ?? null }), moment));
      return made === null ? [] : [made];
    }));
    const ords = carriedOrds(steps.map((step) => step.order));
    /** @type {Valid<RoadmapStepValue>[]} */
    const made = this.capped(old, RoadmapStep.type, cap(RoadmapStep.type), steps.flatMap((step, index) => {
      const values = { label: step.label, icon: step.icon, color: HUES.includes(step.color) ? step.color : 'terracotta', description: step.description,
        links: step.links.filter((link) => link.url.trim() !== '').map((link) => ({ url: link.url, label: link.label })) };
      const valid = checked({ t: RoadmapStep.type, id: step.id }, values,
        () => new Valid(new RoadmapStepValue(new Id(step.id, RoadmapStep), { ...values, ord: ords[index] ?? null }), moment));
      return valid === null ? [] : [valid];
    }));
    const held = new Set(made.map((step) => String(step.id.record)));
    const linked = new Set();
    /** @type {Valid<RoadmapLinkValue>[]} */
    const among = links.filter(([from = '', to = '']) => from !== to && held.has(from) && held.has(to) && !linked.has(jcs([from, to])) && linked.add(jcs([from, to])))
      .map(([from = '', to = '']) => new Valid(new RoadmapLinkValue(from, to), moment));
    const into = new Map(made.map((step) => [String(step.id.record), /** @type {Valid<RoadmapLinkValue>[]} */ ([])]));
    for (const link of among.slice(0, cap('edge'))) into.get(link.value.to)?.push(link);
    this.units = made.map((step) => new ImportUnit(step, into.get(String(step.id.record)) ?? []));
    Object.freeze(this);
  }

  // The first `cap` of `made`, each one after it set aside.
  /**
   * @template {Valid<any>} V
   * @param {string} old
   * @param {string} type
   * @param {number} cap
   * @param {V[]} made
   * @returns {V[]}
   */
  capped(old, type, cap, made) {
    for (const over of made.slice(cap)) this.kept.push(kept(old, 'capFilled', { t: type, id: String(over.id.record) }, over.written));
    return made.slice(0, cap);
  }
}

// §8.2 A roadmap made signed out, or one carried under a new id, becomes a creation that keeps its ids: the `tree`
// record, then its tree scope with its words, its kinds, and its steps and links in chunks as an import's. The device
// notes that it made the roadmap in its `made:<tree>` row, as `CreateRoadmap` does, so it reads as read while its scopes
// boot. A roadmap the account already holds, or knows as spent, is not made again. The carry-over keeps no Undo of it.
export class CarryRoadmap {
  /**
   * @param {string} tree the id the roadmap takes
   * @param {CarriedRoadmap} carried
   */
  constructor(tree, carried) {
    this.id = new Id(tree, Roadmap);
    this.carried = carried;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const roadmaps = account.repository(Roadmap);
      return { held: roadmaps.record(this.id.record, 'stored') !== undefined || roadmaps.spentBorn(this.id) !== null, moment: account.moment };
    });
  }

  /** @param {{ held: boolean, moment: Moment }} loaded */
  decide({ held, moment }) {
    const result = { tree: String(this.id.record) };
    if (held) return ActDecision.unchanged(result);
    const scope = RoadmapScopes.tree(String(this.id.record));
    const { meta, kinds, units } = this.carried;
    const account = new Plan();
    account.create(new Valid(new RoadmapValue(this.id), moment));
    account.device(RoadmapScopes.made(String(this.id.record)), {});
    const opening = new Plan();
    opening.create(meta, { fields: meta.value.guide === '' ? ['title'] : ['title', 'guide'] });
    for (const kind of kinds) opening.create(kind);
    const [first = [], ...later] = importChunks(units, 1 + kinds.length);
    for (const unit of first) unit.writeTo(opening, false);
    const segments = later.map((chunk) => {
      const plan = new Plan();
      for (const unit of chunk) unit.writeTo(plan, false);
      return new ScopedPlan(scope, plan);
    });
    return ActDecision.write(new ActPlan([new ScopedPlan(RoadmapScopes.account, account), new ScopedPlan(scope, opening), ...segments]), result);
  }
}

// A mark the carry-over found where no gesture made it, from a step's seed or a mark left undrained from before roadmap's
// own sync: it stands only where the person's overlay holds no mark of the step, so a mark the server has is never
// overwritten by an older one.
export class CarryMark {
  /**
   * @param {string} tree
   * @param {string} step
   */
  constructor(tree, step) {
    this.tree = tree;
    this.step = step;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    const known = read.inScope(RoadmapScopes.tree(this.tree), (tree) => HeldRecord.read(tree.repository(RoadmapStep), new Id(this.step, RoadmapStep)).known);
    return read.inScope(RoadmapScopes.overlay(this.tree), (overlay) => ({
      known, marked: overlay.repository(StepMark).record(this.step, 'stored') !== undefined, moment: overlay.moment,
    }));
  }

  /** @param {{ known: boolean, marked: boolean, moment: Moment }} loaded */
  decide({ known, marked, moment }) {
    if (!known) return gone(RoadmapStep.type, this.step);
    if (marked) return ActDecision.unchanged(null);
    const plan = new Plan();
    plan.create(new Valid(new StepMarkValue(new Id(this.step, StepMark), 'complete', false), moment), { fields: ['mark'] });
    return writeIn(RoadmapScopes.overlay(this.tree), plan, null);
  }
}

// A step's note the old bundle kept on this device: written where the step holds no note, and after the note it holds
// where it holds another, so neither is lost; a note that already ends with it writes nothing. A note past its bound is
// refused as the note's own save is, and so set aside.
export class CarryStepNote {
  /**
   * @param {string} tree
   * @param {string} step
   * @param {string} text
   */
  constructor(tree, step, text) {
    this.tree = tree;
    this.step = step;
    this.text = text;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    const known = read.inScope(RoadmapScopes.tree(this.tree), (tree) => HeldRecord.read(tree.repository(RoadmapStep), new Id(this.step, RoadmapStep)).known);
    return read.inScope(RoadmapScopes.overlay(this.tree), (overlay) => ({
      known, note: overlay.repository(StepNote).find(new Id(this.step, StepNote), 'drawn') ?? new StepNoteValue(new Id(this.step, StepNote)), moment: overlay.moment,
    }));
  }

  /** @param {{ known: boolean, note: StepNoteValue, moment: Moment }} loaded */
  decide({ known, note, moment }) {
    if (!known) return gone(RoadmapStep.type, this.step);
    const held = note.text;
    if (this.text === '' || held === this.text || held.endsWith(`\n\n${this.text}`)) return ActDecision.unchanged(null);
    const valid = new Valid(new StepNoteValue(note.id, held === '' ? this.text : `${held}\n\n${this.text}`), moment);
    const plan = new Plan();
    plan.create(valid, { fields: ['text'], from: note });
    return writeIn(RoadmapScopes.overlay(this.tree), plan, null);
  }
}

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

// The carry-over's ledger of one old roadmap with an entry added, written through the account's scope, which any
// roadmap's end leaves writable; the last part of every act that carries, so the ledger and what it records land
// together.
export class RecordCarry {
  /**
   * @param {string} old
   * @param {CarryLedger} entry
   */
  constructor(old, entry) {
    this.key = CarryLedger.key(old);
    this.entry = entry;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) { return read.inScope(RoadmapScopes.account, (account) => CarryLedger.of(account.device(this.key))); }

  /** @param {CarryLedger} held */
  decide(held) {
    const next = held.merging(this.entry);
    if (jcs(next.json) === jcs(held.json)) return ActDecision.unchanged(null);
    const plan = new Plan();
    plan.device(this.key, next.json);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// §6 A record the carry-over set aside, discarded from the one list: its ledger keeps everything else it records.
// Answers whether the ledger still held it.
export class DiscardKept {
  /**
   * @param {string} old
   * @param {string} id
   */
  constructor(old, id) {
    this.key = CarryLedger.key(old);
    this.id = id;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) { return read.inScope(RoadmapScopes.account, (account) => CarryLedger.of(account.device(this.key))); }

  /** @param {CarryLedger} held */
  decide(held) {
    if (!held.kept.some((each) => each.id === this.id)) return ActDecision.unchanged(false);
    const plan = new Plan();
    plan.device(this.key, held.without(this.id).json);
    return writeIn(RoadmapScopes.account, plan, true);
  }
}

// How the account's list holds a roadmap: `alive`, `spent` where it held one under the id, or null where it never did.
/**
 * @param {import('../../../platform/domain-kit/reading.js').Reader} read a reader of the account's scope
 * @param {string} id
 * @returns {'alive' | 'spent' | null}
 */
export function listedAs(read, id) {
  const roadmaps = read.repository(Roadmap);
  const record = roadmaps.record(id, 'stored');
  if (record?.life?.[0] === 'alive') return 'alive';
  return record !== undefined || roadmaps.spentBorn(new Id(id, Roadmap)) !== null ? 'spent' : null;
}

// The ledger of one old roadmap as the replica holds it.
/**
 * @param {import('../../../platform/domain-kit/reading.js').Reader} read a reader of the account's scope
 * @param {string} old
 */
export function carryLedgerOf(read, old) {
  return CarryLedger.of(read.device(CarryLedger.key(old)));
}

// Every record the carry-over set aside, each with the old roadmap whose ledger holds it, in the order of their ledgers,
// from roadmap's device rows.
/** @param {Record<string, Json>} rows */
export function carriedKept(rows) {
  return Object.entries(rows).filter(([key]) => CarryLedger.isLedger(key)).sort(([a], [b]) => compareText(a, b))
    .flatMap(([key, row]) => CarryLedger.of(row).kept.map((each) => ({ old: key.slice('carry:'.length), ...each })));
}

/** @typedef {import('../../../platform/domain-kit/entities.js').EntityType<any, any>} NoticedType */
/** @typedef {[Json, string]} Register */
/** @typedef {import('../../../platform/domain-kit/refusals.js').NoticeContent} NoticeContent */
/** @typedef {import('../../../platform/domain-kit/refusals.js').NoticeDelta} NoticeDelta */
/**
 * A record as a refusal's notice holds it: its newest life, the newest register of each field it wrote and the last text
 * of each text field, whether it made the record, and the scope it was written in, null where the notice does not say.
 * @typedef {{ type: NoticedType, id: string, record: import('../../../platform/domain-kit/entities.js').RecordID, scope: string | null,
 *   made: boolean, life: [string, string] | null, registers: Record<string, Register>, texts: Record<string, string> }} NoticedRecord
 */

// §8.2 What a refusal's notice holds, record by record, of the types asked for, read from its deltas and its predictions
// alike, the refused entry's first and then each dependent depth first. A record's scope is the notice's for the refused
// entry itself, a prediction's, or the one a dependent names (engine §7.7 step 4); a dependent folded before dependents
// named their scope names one only beside predictions, and its records' scope is null. One id in two scopes is two
// records (a sub-roadmap's genesis kinds beside its roadmap's); a sighting of unsaid scope is the record of its id seen
// in one scope, and takes that scope. A record the notice made is
// nowhere else, but for one in `landed`, made by an entry the refusal made an orphan and the server then took.
// `commands` are the commands it holds.
export class NoticeRecords {
  /** @param {readonly NoticedRecord[]} records @param {readonly { name: string, args: Record<string, Json> }[]} commands */
  constructor(records, commands) {
    this.records = Object.freeze([...records]);
    this.commands = Object.freeze([...commands]);
    Object.freeze(this);
  }

  /**
   * @param {import('../../../platform/domain-kit/refusals.js').Notice} notice
   * @param {readonly NoticedType[]} types
   * @param {readonly Subject[]} [landed]
   */
  static of(notice, types, landed = []) {
    const took = new Set(landed.map(({ t, id }) => jcs([t, id])));
    /** @type {Map<string, NoticedRecord>} */
    const found = new Map();
    /** @type {{ name: string, args: Record<string, Json> }[]} */
    const commands = [];
    const newest = (/** @type {string | undefined} */ a, /** @type {string} */ b) => a === undefined || Stamp.compare(b, a) >= 0;
    /** @param {NoticeDelta} delta @param {string | null} scope */
    const take = (delta, scope) => {
      const type = types.find((each) => each.type === delta.t);
      if (type === undefined) return;
      const sightings = [...found.entries()].filter(([, record]) => record.type === type && jcs(record.record) === jcs(delta.id));
      const [key] = sightings.find(([, record]) => record.scope === scope)
        ?? (sightings.length === 1 && (scope === null || sightings[0]?.[1].scope === null) ? sightings[0] ?? [] : [jcs([delta.t, delta.id, scope, found.size])]);
      const held = found.get(key) ?? { type, id: String(delta.id), record: delta.id, scope, made: false, life: null, registers: {}, texts: {} };
      const registers = { ...held.registers };
      for (const [name, register] of Object.entries(delta.f ?? {})) if (newest(registers[name]?.[1], register[1])) registers[name] = register;
      const texts = { ...held.texts };
      for (const [name, text] of Object.entries(delta.x ?? {})) texts[name] = typeof text === 'string' ? text : text.text;
      const life = delta.life !== undefined && newest(held.life?.[1], delta.life[1]) ? delta.life : held.life;
      const making = delta.life?.[0] === 'alive' && delta.born === delta.life[1] && !took.has(jcs([delta.t, delta.id]));
      found.set(key, { ...held, scope: held.scope ?? scope, made: held.made || making, life, registers, texts });
    };
    /** @param {NoticeContent & { scope?: string, predictions?: { scope: string, d: NoticeDelta[] }[] }} content @param {string | null} scope */
    const walk = (content, scope) => {
      const here = content.scope ?? scope;
      for (const delta of content.d ?? []) take(delta, here);
      for (const prediction of content.predictions ?? []) for (const delta of prediction.d ?? []) take(delta, prediction.scope ?? null);
      if (content.cmd) commands.push(content.cmd);
      for (const dependent of content.dependents ?? []) walk(dependent, null);
    };
    walk(notice.content, notice.scope);
    return new NoticeRecords([...found.values()], commands);
  }
}

// Coach's record types, in the order a write makes them: a conversation before its messages, a message before the
// proposal and the write fates that name it.
const COACH_TYPES = Object.freeze([CoachThread, CoachMessage, CoachProposal, CoachWriteFate]);

// The Coach records (roadmap-coach.md §9) a refused creation's notice holds about the roadmap `tree` it would have
// created: each conversation and proposal that names it, each message of those conversations or carrying one of those
// proposals, and the write fates of those messages. `others` are the Coach records it holds about anything else.
export class CarriedConversations {
  /** @param {readonly NoticedRecord[]} records @param {readonly NoticedRecord[]} others */
  constructor(records, others) {
    this.records = Object.freeze([...records]);
    this.others = Object.freeze([...others]);
    Object.freeze(this);
  }

  // How many of `others` a reader of the person's scope does not draw: the records only the notice holds.
  /** @param {import('../../../platform/domain-kit/reading.js').Reader} read */
  unheld(read) { return this.others.filter(({ type, id }) => read.repository(type).find(new Id(id, type), 'drawn') === null).length; }

  /**
   * @param {import('../../../platform/domain-kit/refusals.js').Notice} notice
   * @param {string} tree
   * @param {readonly Subject[]} [landed]
   */
  static of(notice, tree, landed = []) {
    const all = [...NoticeRecords.of(notice, COACH_TYPES, landed).records];
    const value = (/** @type {NoticedRecord} */ record, /** @type {string} */ name) => record.registers[name]?.[0];
    const about = (/** @type {NoticedType} */ type) => new Set(all.filter((record) => record.type === type && value(record, 'treeId') === tree).map((record) => record.id));
    const threads = about(CoachThread);
    const proposals = about(CoachProposal);
    const messages = new Set(all.filter((record) => record.type === CoachMessage
      && (threads.has(String(value(record, 'threadId'))) || proposals.has(String(value(record, 'proposalId'))))).map((record) => record.id));
    /** @type {Map<NoticedType, Set<string>>} */
    const carriedOf = new Map(/** @type {[NoticedType, Set<string>][]} */ ([[CoachThread, threads], [CoachProposal, proposals], [CoachMessage, messages]]));
    const ours = (/** @type {NoticedRecord} */ record) => carriedOf.get(record.type)?.has(record.id) ?? messages.has(String(value(record, 'messageId')));
    const rank = (/** @type {NoticedType} */ type) => COACH_TYPES.indexOf(type);
    const ordered = all.sort((a, b) => rank(a.type) - rank(b.type) || compareText(a.id, b.id));
    return new CarriedConversations(ordered.filter(ours), ordered.filter((record) => !ours(record)));
  }
}

// A roadmap's own record types: those of its tree scope, and those of its owner's overlay.
const TREE_TYPES = Object.freeze([RoadmapMeta, RoadmapKind, RoadmapStep, RoadmapLink]);
const OVERLAY_TYPES = Object.freeze([StepMark, StepPointer, StepNote, Subtask, StepLink]);

// §8.2 The roadmap's own records a refused creation's notice holds about the roadmap `old` it would have created: the
// carry-over's own creation of it, and every edit made to it signed out since, each in the scope the notice names. A
// notice written before dependents named their scope leaves some records' scope unsaid (`NoticeRecords`): of those, one
// of a tree-scope type is the roadmap's, and one of an overlay type is where its step is one the roadmap holds (`steps`,
// the old stores', or one the notice made), so a pointer in another roadmap that opens this one is not. `subtree` says
// the notice holds a subtree made under the roadmap, which is not placed again, so the notice keeps it; a record whose
// scope such a notice does not say may be the subtree's, and none of them is the roadmap's.
export class RefusedRoadmap {
  /** @param {readonly NoticedRecord[]} tree @param {readonly NoticedRecord[]} overlay @param {boolean} subtree */
  constructor(tree, overlay, subtree) {
    this.tree = Object.freeze([...tree]);
    this.overlay = Object.freeze([...overlay]);
    this.subtree = subtree;
    Object.freeze(this);
  }

  /**
   * @param {import('../../../platform/domain-kit/refusals.js').Notice} notice
   * @param {string} old
   * @param {readonly string[]} steps
   * @param {readonly Subject[]} [landed]
   */
  static of(notice, old, steps, landed = []) {
    const { records, commands } = NoticeRecords.of(notice, [...TREE_TYPES, ...OVERLAY_TYPES], landed);
    const subtree = commands.some((command) => command.name === 'roadmap.createSubtree' && command.args.tree === old);
    const told = (/** @type {NoticedRecord} */ record, /** @type {string} */ scope) => record.scope === scope || (record.scope === null && !subtree);
    const tree = records.filter((record) => TREE_TYPES.includes(record.type) && told(record, RoadmapScopes.tree(old)));
    const held = new Set([...steps, ...tree.filter((record) => record.type === RoadmapStep && record.made).map((record) => record.id)]);
    const stepOf = (/** @type {NoticedRecord} */ record) => String(record.registers.step?.[0] ?? record.id);
    const overlay = records.filter((record) => OVERLAY_TYPES.includes(record.type) && told(record, RoadmapScopes.overlay(old)) && (record.scope !== null || held.has(stepOf(record))));
    return new RefusedRoadmap(tree, overlay, subtree);
  }
}

// §8.2 A refused creation's own records, what `RefusedRoadmap` holds, written where the carry-over placed the roadmap
// again, `to`, after the old stores' parts of the same act. A register is written where the notice wrote it later than
// the server's register of the record at `to`: at a fresh id the server holds none, so the notice's value stands over
// what the old stores wrote, even where a tab still on the old bundle wrote that field after the carry (the two writes
// share no clock, and the notice is the later work but for that case); at an id the account holds, a later write from
// another device stands. A record the device holds in no way, which the notice made and left alive, is made again, an
// ordered workspace item below those the overlay holds, and one the device holds keeps its place; one the device holds dead or spent stays so; one the notice ends
// later than the server's life is removed, held removals in a segment of their own. A note's text is the notice's where
// the server holds no note, or where it goes on from the note the device holds, and goes after that note otherwise, as
// `CarryStepNote` writes one. A pointer opens the roadmap `opened` names for what it opened. It answers how many records
// it wrote.
export class CarryRefusedRoadmap {
  /** @param {RefusedRoadmap} refused @param {string} to @param {(tree: string) => string} opened */
  constructor(refused, to, opened) {
    this.refused = refused;
    this.to = to;
    this.opened = opened;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    const holding = (/** @type {import('../../../platform/domain-kit/reading.js').Reader} */ scope) => (/** @type {NoticedRecord} */ record) => {
      const id = new Id(record.record, record.type);
      const repository = scope.repository(record.type);
      const held = repository.record(record.record, 'stored') !== undefined || repository.spentBorn(id) !== null;
      return { record, id, value: repository.find(id, 'drawn'), held, confirmed: scope.confirmed(record.type, id) };
    };
    const tree = read.inScope(RoadmapScopes.tree(this.to), (scope) => this.refused.tree.map(holding(scope)));
    return read.inScope(RoadmapScopes.overlay(this.to), (scope) => ({ tree, overlay: this.refused.overlay.map(holding(scope)), moment: scope.moment,
      bottom: new Map([Subtask, StepLink].map((type) => [type.type, scope.repository(/** @type {NoticedType} */ (type)).anchor(Placement.bottom)])) }));
  }

  // What `load` reads at a roadmap the act itself plants, of which the device holds nothing yet but what the planting
  // leaves standing (`standing`, by type and id: its meta and its genesis kinds).
  /**
   * @param {RefusedRoadmap} refused
   * @param {readonly (RoadmapMetaValue | RoadmapKindValue)[]} standing
   * @param {Moment} moment
   * @returns {ReturnType<CarryRefusedRoadmap['load']>}
   */
  static planted(refused, standing, moment) {
    const values = new Map(standing.map((value) => [jcs([value.id.entity.type, String(value.id.record)]), value]));
    const holding = (/** @type {NoticedRecord} */ record) => ({ record, id: new Id(record.record, record.type),
      value: values.get(jcs([record.type.type, record.id])) ?? null, held: false, confirmed: null });
    return { tree: refused.tree.map(holding), overlay: refused.overlay.map(holding), moment, bottom: new Map([[Subtask.type, null], [StepLink.type, null]]) };
  }

  /** @param {ReturnType<CarryRefusedRoadmap['load']>} loaded */
  decide({ tree, overlay, moment, bottom }) {
    let written = 0;
    const segments = [[RoadmapScopes.tree(this.to), tree], [RoadmapScopes.overlay(this.to), overlay]].flatMap(([scope, held]) => {
      const plan = new Plan();
      const removals = new Plan();
      const below = new Map(bottom);
      const made = [];
      for (const { record, id, value, held: holding, confirmed } of /** @type {ReturnType<CarryRefusedRoadmap['load']>['tree']} */ (held)) {
        const later = (/** @type {string} */ stamp, /** @type {string | undefined} */ server) => Stamp.compare(stamp, server ?? Stamp.UNSET) > 0;
        const values = Object.fromEntries(Object.entries(record.registers).map(([name, [each]]) => [name, each]));
        const aimed = (/** @type {Record<string, Json>} */ fields) => (record.type === StepPointer && typeof fields.opens === 'string' ? { ...fields, opens: this.opened(fields.opens) } : fields);
        if (record.type === StepNote) {
          const text = record.texts.text;
          const now = value?.text ?? '';
          if (text === undefined || holding && value === null) continue;
          const next = confirmed === null || now === '' || text.startsWith(now) ? text : now.endsWith(`\n\n${text}`) ? now : `${now}\n\n${text}`;
          if (next === now) continue;
          plan.create(new Valid(new StepNoteValue(/** @type {Id<StepNoteValue>} */ (id), next), moment), { fields: ['text'], ...(value === null ? {} : { from: value }) });
        } else if (value === null) {
          // A link is a pair with a life and nothing else, never born: one the notice holds alive is one it made.
          if (holding || !(record.made || record.type === RoadmapLink) || record.life?.[0] !== 'alive') continue;
          const valid = new Valid(record.type.decoding(id, aimed(values)), moment);
          if (record.type.isOrdered) made.push({ valid, ord: String(values.ord ?? '') });
          else plan.create(valid);
        } else if (record.life?.[0] === 'dead' && later(record.life[1], confirmed?.life?.[1])) {
          (record.type.heldRemoval === true ? removals : plan).remove(id);
        } else {
          const now = value.fields();
          const changes = aimed(Object.fromEntries(Object.entries(values).filter(([name]) => later(record.registers[name]?.[1] ?? Stamp.UNSET, confirmed?.f?.[name]?.[1]))));
          const entity = record.type.decoding(id, { ...now, ...changes });
          const changed = Object.keys(changes).filter((name) => Object.hasOwn(now, name) && jcs(entity.fields()[name] ?? null) !== jcs(now[name] ?? null));
          if (changed.length === 0) continue;
          plan.update(new Valid(entity, moment, changed), { fields: changed });
        }
        written += 1;
      }
      for (const { valid } of made.sort((a, b) => compareText(a.ord, b.ord))) {
        plan.insert(valid, below.get(valid.id.entity.type) ?? null);
        below.set(valid.id.entity.type, valid.id.record);
      }
      return [plan, removals].filter((each) => each.writing.length > 0).map((each) => new ScopedPlan(String(scope), each));
    });
    if (written === 0) return ActDecision.unchanged(0);
    return ActDecision.write(new ActPlan(segments), written);
  }
}

// §8.2 A refused creation's Coach records written again where the carry-over placed its roadmap again, `to`, in one write
// of the person's records, register by register: a record the device holds in no way, which the notice made and left
// alive, is made again under its own id; of one the device draws, each field the notice wrote later than the device's
// register takes the notice's value, and a death the notice holds later than its life removes it. Every conversation and
// proposal about `from` comes to name `to`. A record the device holds dead, spent or with its removal held is left as
// the device holds it. It answers how many conversations it wrote to.
export class CarryConversations {
  /** @param {CarriedConversations} carried @param {string} from @param {string} to */
  constructor(carried, from, to) {
    this.carried = carried;
    this.from = from;
    this.to = to;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const holding = (/** @type {NoticedRecord} */ record) => {
        const repository = account.repository(record.type);
        const drawn = repository.record(record.id, 'drawn');
        const held = repository.record(record.id, 'stored') !== undefined || repository.spentBorn(new Id(record.id, record.type)) !== null;
        return { record, drawn: drawn?.life?.[0] === 'alive' ? drawn : undefined, held };
      };
      return { held: this.carried.records.map(holding), moment: account.moment };
    });
  }

  /** @param {ReturnType<CarryConversations['load']>} loaded */
  decide({ held, moment }) {
    const plan = new Plan();
    // A removal of Coach's is held (§9), and a held plan holds removals alone.
    const removals = new Plan();
    /** @type {Set<string>} */
    const conversations = new Set();
    let written = 0;
    const aimed = (/** @type {Record<string, Json>} */ values) => (values.treeId === this.from ? { ...values, treeId: this.to } : values);
    for (const { record: { type, id, made, life, registers }, drawn, held: holding } of held) {
      const record = new Id(id, type);
      /** @type {Record<string, Json>} */
      let value;
      if (drawn === undefined) {
        if (holding || !made || life?.[0] !== 'alive') continue;
        value = aimed(Object.fromEntries(Object.entries(registers).map(([name, [each]]) => [name, each])));
        plan.create(new Valid(type.decoding(record, value), moment));
      } else if (life?.[0] === 'dead' && Stamp.compare(life[1], drawn.life?.[1] ?? Stamp.UNSET) > 0) {
        value = Object.fromEntries(Object.entries(drawn.f ?? {}).map(([name, [each]]) => [name, each]));
        removals.remove(record);
      } else {
        const now = Object.fromEntries(Object.entries(drawn.f ?? {}).map(([name, [each]]) => [name, each]));
        const later = Object.entries(registers).filter(([name, [, stamp]]) => Stamp.compare(stamp, drawn.f?.[name]?.[1] ?? Stamp.UNSET) > 0);
        value = aimed({ ...now, ...Object.fromEntries(later.map(([name, [each]]) => [name, each])) });
        const entity = type.decoding(record, value);
        const writes = entity.fields();
        const changed = Object.keys(value).filter((name) => Object.hasOwn(writes, name) && jcs(value[name] ?? null) !== jcs(now[name] ?? null));
        if (changed.length === 0) continue;
        plan.update(new Valid(entity, moment, changed), { fields: changed });
      }
      written += 1;
      const thread = type === CoachThread ? id : value.threadId;
      if (thread !== undefined && thread !== null) conversations.add(String(thread));
    }
    if (written === 0) return ActDecision.unchanged(0);
    const segments = [plan, removals].filter((each) => each.writing.length > 0).map((each) => new ScopedPlan(RoadmapScopes.account, each));
    return ActDecision.write(new ActPlan(segments), conversations.size);
  }
}

/** @typedef {{ inScope<T>(scope: string, body: (read: import('../../../platform/domain-kit/reading.js').Reader) => T): T }} ScopesReader */
/** @typedef {'roadmapGone' | 'stepGone' | 'stepTaken' | 'depthLimit'} TakenReason */
/** @typedef {'unscoped' | 'parentKept'} HeldBack */

// A register's value as a notice holds it, a text one where it holds the field as text.
/** @param {NoticedRecord | undefined} record @param {string} name */
function noticed(record, name) {
  const value = record?.registers[name]?.[0] ?? record?.texts[name];
  return typeof value === 'string' ? value : '';
}

// §6 flow 56: a sub-roadmap made signed out under a roadmap whose creation the server refused, kept in that refusal's
// notice. `made` is the notice's `roadmap.createSubtree` (`tree`, `step`, `subtree`); `records` its own records, in its
// tree scope and its owner's overlay; `conversations` the Coach records about it, which go wherever it goes. `place` is
// the step it was made under, as the account holds it now, null where that roadmap is not in the account (it was never
// placed, or was discarded). It goes back under that step where nothing takes the step (`act` `addBack`), and else
// becomes a roadmap of its own (`addAsRoadmap`, `why` naming what took it). Neither act is offered for one made under a
// sub-roadmap the notice still keeps (`parentKept`, until that one is placed), nor of a notice that does not say each
// record's scope, which cannot tell its records from its roadmap's (`unscoped`).
export class KeptSubroadmap {
  /**
   * @param {{ tree: string, step: string, subtree: string }} made
   * @param {RefusedRoadmap} records
   * @param {CarriedConversations} conversations
   * @param {SubtreePlace | null} place
   * @param {{ scoped: boolean, waiting: boolean, title: string, parent: string }} said
   */
  constructor(made, records, conversations, place, { scoped, waiting, title, parent }) {
    this.id = made.subtree;
    this.made = made;
    this.records = records;
    this.conversations = conversations;
    this.place = place;
    /** @type {TakenReason | HeldBack | null} */
    this.why = !scoped ? 'unscoped' : waiting ? 'parentKept' : place === null ? 'roadmapGone' : place.taken;
    this.title = title;
    this.parent = parent;
    Object.freeze(this);
  }

  get act() {
    if (this.why === 'unscoped' || this.why === 'parentKept') return null;
    return this.why === null ? 'addBack' : 'addAsRoadmap';
  }

  get steps() { return this.records.tree.filter((record) => record.type === RoadmapStep && record.life?.[0] === 'alive').length; }

  get row() {
    return { part: 'subroadmap', id: this.id, title: this.title, parent: this.parent, steps: this.steps, act: this.act, why: this.why };
  }
}

// §6 flow 56: what a notice the carry-over kept holds that no act wrote again, part by part, less each part the kept
// list cleared: each sub-roadmap made signed out under its roadmap (`KeptSubroadmap`), each Coach chat about another
// roadmap only the notice holds (by its conversation, with how many messages), and each stage of the carry's act that
// could not apply what the notice holds (`edits` or `coach`, with how many records). A notice is kept where a carry
// ledger names it as a refusal that does not settle; any other reads as null. `opened` aims a pointer at what each
// roadmap the carry-over or the list moved became.
export class KeptNotice {
  /**
   * @param {{ old: string, ledger: CarryLedger, subroadmaps: KeptSubroadmap[], chats: { id: string, about: string, messages: number }[],
   *   unapplied: { id: string, count: number }[], opened: (tree: string) => string }} kept
   */
  constructor({ old, ledger, subroadmaps, chats, unapplied, opened }) {
    this.old = old;
    this.ledger = ledger;
    this.subroadmaps = Object.freeze([...subroadmaps]);
    this.chats = Object.freeze([...chats]);
    this.unapplied = Object.freeze([...unapplied]);
    this.opened = opened;
    Object.freeze(this);
  }

  get left() { return this.subroadmaps.length + this.chats.length + this.unapplied.length; }

  // The parts as the kept list shows them: sub-roadmaps, then Coach chats, then what could not apply.
  get rows() {
    return [...this.subroadmaps.map((part) => part.row), ...this.chats.map((chat) => ({ part: 'coachChat', ...chat })),
      ...this.unapplied.map((stage) => ({ part: 'notApplied', ...stage }))];
  }

  /** @param {string} id */
  subroadmap(id) { return this.subroadmaps.find((part) => part.id === id) ?? null; }

  /**
   * @param {ScopesReader} read
   * @param {import('../../../platform/domain-kit/refusals.js').Notice} notice
   */
  static read(read, notice) {
    const ledgers = read.inScope(RoadmapScopes.account, (account) => Object.entries(account.devices('carry:'))
      .sort(([a], [b]) => compareText(a, b)).map(([key, row]) => /** @type {[string, CarryLedger]} */ ([key.slice('carry:'.length), CarryLedger.of(row)])));
    const [old, ledger] = ledgers.find(([, each]) => each.refusal?.notice === notice.id) ?? [];
    if (old === undefined || ledger === undefined || ledger.refusal === null || ledger.refusal.settles) return null;
    const cleared = ledger.refusal.cleared ?? {};
    const refused = String((notice.content?.d ?? []).find((delta) => delta.t === Roadmap.type)?.id ?? '');
    const moved = new Map(ledgers.flatMap(([from, each]) => (each.to === null ? [] : [[from, each.to]])));
    if (ledger.to !== null) moved.set(refused, ledger.to);
    const opened = (/** @type {string} */ tree) => moved.get(tree) ?? cleared[tree] ?? tree;
    const { records, commands } = NoticeRecords.of(notice, [...TREE_TYPES, ...OVERLAY_TYPES]);
    const scoped = records.every((record) => record.scope !== null);
    const made = commands.filter((command) => command.name === 'roadmap.createSubtree')
      .map(({ args }) => ({ tree: String(args.tree), step: String(args.step), subtree: String(args.subtree) }));
    const subtrees = new Set(made.map(({ subtree }) => subtree));
    const noticedIn = (/** @type {string} */ tree, /** @type {NoticedType} */ type, /** @type {string} */ id) =>
      records.find((record) => record.type === type && record.id === id && record.scope === RoadmapScopes.tree(tree));
    // A roadmap's title as the account holds it: its own, else, for a subtree, its step's label.
    const titleOf = (/** @type {SubtreePlace} */ place) => place.meta.title || (place.meta.parent === null ? ''
      : read.inScope(RoadmapScopes.tree(place.meta.parent.tree), (scope) => scope.repository(RoadmapStep).find(new Id(place.meta.parent?.step ?? '', RoadmapStep), 'drawn')?.label ?? ''));
    /** @type {Map<string, string>} */
    const titles = new Map();
    const subroadmaps = made.filter(({ subtree }) => !Object.hasOwn(cleared, subtree)).map((each) => {
      const waiting = subtrees.has(each.tree) && !Object.hasOwn(cleared, each.tree);
      const placed = each.tree === refused ? ledger.to : subtrees.has(each.tree) ? cleared[each.tree] ?? null : each.tree;
      const place = waiting || placed === null ? null : SubtreePlace.read(read, placed, each.step);
      const step = place?.held.holdsValues ? place.held.value.label : noticed(noticedIn(each.tree, RoadmapStep, each.step), 'label');
      const title = noticed(noticedIn(each.subtree, RoadmapMeta, 'meta'), 'title') || step;
      titles.set(each.subtree, title);
      const parent = waiting ? titles.get(each.tree) ?? ''
        : place === null || place.roadmap === null ? noticed(noticedIn(each.tree, RoadmapMeta, 'meta'), 'title') : titleOf(place);
      return new KeptSubroadmap(each, RefusedRoadmap.of(notice, each.subtree, []), CarriedConversations.of(notice, each.subtree), place,
        { scoped, waiting, title, parent });
    });
    const others = CarriedConversations.of(notice, refused).others;
    const value = (/** @type {NoticedRecord | undefined} */ record, /** @type {string} */ name) => record?.registers[name]?.[0];
    const threadOf = (/** @type {NoticedRecord} */ record) => {
      if (record.type === CoachThread) return record.id;
      if (record.type !== CoachWriteFate) return String(value(record, 'threadId') ?? '');
      return String(value(others.find((each) => each.type === CoachMessage && each.id === value(record, 'messageId')), 'threadId') ?? '');
    };
    const unheld = read.inScope(RoadmapScopes.account, (account) => new Set(others
      .filter(({ type, id }) => account.repository(type).find(new Id(id, type), 'drawn') === null).map(threadOf)));
    const threads = [...new Set(others.map(threadOf))].filter((thread) => thread !== '' && unheld.has(thread) && !Object.hasOwn(cleared, thread)).sort(compareText);
    const chats = threads.flatMap((thread) => {
      const held = others.filter((record) => threadOf(record) === thread);
      const about = String(value(held.find((record) => record.type === CoachThread), 'treeId') ?? value(held.find((record) => record.type === CoachProposal), 'treeId') ?? '');
      return subtrees.has(about) ? [] : [{ id: thread, about, messages: held.filter((record) => record.type === CoachMessage).length }];
    });
    // An edit is a record the person wrote: its life, a text, or a field the client writes; a step's `branch` a
    // sub-roadmap's planting predicted is none.
    const edited = (/** @type {NoticedRecord} */ record) => record.life !== null || Object.keys(record.texts).length > 0
      || Object.keys(record.registers).some((name) => Object.hasOwn(record.type.decoding(new Id(record.record, record.type), {}).fields(), name));
    const edits = RefusedRoadmap.of(notice, refused, []);
    const counts = { edits: [...edits.tree, ...edits.overlay].filter(edited).length, coach: CarriedConversations.of(notice, refused).records.length };
    const unapplied = (ledger.refusal.unapplied ?? []).filter((stage) => stage === 'edits' || stage === 'coach').filter((stage) => !Object.hasOwn(cleared, stage))
      .map((stage) => ({ id: stage, count: counts[/** @type {'edits' | 'coach'} */ (stage)] }));
    return new KeptNotice({ old, ledger, subroadmaps, chats, unapplied, opened });
  }
}

// §6 flow 56 Add back and Add as roadmap: a kept sub-roadmap placed in the account in one act, so no empty sub-roadmap is
// ever left behind, its records then written into it as `CarryRefusedRoadmap` writes a refused roadmap's at a fresh id,
// a pointer in it aimed as the carry-over aims one, and the Coach records about it written again about it; and the part
// cleared from its notice in the carry ledger, which says the notice may go once nothing is left. Add back plants it
// under the step it was made under (`SubtreePlace`); Add as roadmap makes it a roadmap of its own, titled as the list
// shows it. A part the notice no longer holds, or that the act cannot place, writes nothing and answers why: `cleared`,
// `unscoped`, `parentKept`, or for Add back what took its step. It answers the roadmap it became and how many parts are
// left. Like the carry-over's acts it keeps no Undo: the sub-roadmap is the person's to change or delete.
class PlaceKept {
  /**
   * @param {import('../../../platform/domain-kit/refusals.js').Notice} notice
   * @param {string} subtree
   */
  constructor(notice, subtree) {
    this.notice = notice;
    this.subtree = subtree;
    this.refusals = RoadmapRefusals;
  }

  // What keeps this act from placing the part, null where nothing does.
  /** @param {KeptSubroadmap} part @returns {TakenReason | HeldBack | null} */
  refusing(part) { throw new Error(`${part.id}: each placing says what refuses it`); }

  // The segments that plant the roadmap `tree` the part becomes, and what they leave standing in its tree scope.
  /** @param {KeptSubroadmap} part @param {string} tree @param {Moment} moment @returns {{ planting: ScopedPlan[], standing: (RoadmapMetaValue | RoadmapKindValue)[] }} */
  planting(part, tree, moment) { throw new Error(`${part.id} as ${tree} at ${moment.now.ms}: each placing plants its own`); }

  /** @param {ActReader} read */
  load(read) {
    const kept = KeptNotice.read(read, this.notice);
    const part = kept?.subroadmap(this.subtree) ?? null;
    const conversations = part === null ? null : new CarryConversations(part.conversations, part.id, part.id).load(read);
    return { kept, part, conversations, moment: read.moment };
  }

  /**
   * @param {ReturnType<PlaceKept['load']>} loaded
   * @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids
   */
  decide({ kept, part, conversations, moment }, ids) {
    if (kept === null || part === null || conversations === null) return ActDecision.unchanged({ tree: null, why: 'cleared' });
    const why = this.refusing(part);
    if (why !== null) return ActDecision.unchanged({ tree: null, why });
    const tree = String(ids.mint(Roadmap, RoadmapScopes.account).record);
    const { planting, standing } = this.planting(part, tree, moment);
    const written = (/** @type {ActDecision<unknown, unknown>} */ decided) => (decided.kind === 'write' ? decided.plan.segments : []);
    const records = written(new CarryRefusedRoadmap(part.records, tree, kept.opened).decide(CarryRefusedRoadmap.planted(part.records, standing, moment)));
    const chats = written(new CarryConversations(part.conversations, part.id, tree).decide(conversations));
    const left = kept.left - 1;
    const ledger = new Plan();
    ledger.device(CarryLedger.key(kept.old), kept.ledger.clearing(part.id, tree, left).json);
    return ActDecision.write(new ActPlan([...planting, ...records, ...chats, new ScopedPlan(RoadmapScopes.account, ledger)]), { tree, left });
  }
}

export class AddBack extends PlaceKept {
  constructor(/** @type {ConstructorParameters<typeof PlaceKept>} */ ...given) {
    super(...given);
    Object.freeze(this);
  }

  /** @param {KeptSubroadmap} part */
  refusing(part) { return part.why; }

  /** @param {KeptSubroadmap} part @param {string} tree */
  planting(part, tree) {
    const place = /** @type {SubtreePlace} */ (part.place);
    return { planting: [new ScopedPlan(RoadmapScopes.account, place.planting(tree))], standing: [RoadmapMetaValue.blank(), ...RoadmapKindValue.genesis()] };
  }
}

export class AddAsRoadmap extends PlaceKept {
  constructor(/** @type {ConstructorParameters<typeof PlaceKept>} */ ...given) {
    super(...given);
    Object.freeze(this);
  }

  /** @param {KeptSubroadmap} part */
  refusing(part) { return part.act === null ? part.why : null; }

  /** @param {KeptSubroadmap} part @param {string} tree @param {Moment} moment */
  planting(part, tree, moment) {
    const account = new Plan();
    account.create(new Valid(new RoadmapValue(new Id(tree, Roadmap)), moment));
    account.device(RoadmapScopes.made(tree), {});
    const meta = new Valid(RoadmapMetaValue.blank().with({ title: part.title }), moment, ['title']);
    const opening = new Plan();
    opening.create(meta, { fields: ['title'] });
    for (const kind of RoadmapKindValue.genesis()) opening.create(new Valid(kind, moment));
    return { planting: [new ScopedPlan(RoadmapScopes.account, account), new ScopedPlan(RoadmapScopes.tree(tree), opening)], standing: [meta.value, ...RoadmapKindValue.genesis()] };
  }
}

// §8.2 The refusals the carry-over settles: of each creation it made, the server's refusal of that roadmap as taken or
// spent, which it places again; and each refusal a ledger names, which it placed the roadmap after. No list shows one of
// them and none is a failure: the carry-over reports what it cannot write again. `rows` are roadmap's device rows.
export class CarriedRefusals {
  static CODES = Object.freeze(['id-taken', 'id-spent']);

  /** @param {readonly string[]} created @param {readonly string[]} notices */
  constructor(created, notices) {
    this.created = new Set(created);
    this.notices = new Set(notices);
    Object.freeze(this);
  }

  /** @param {Record<string, Json>} rows */
  static of(rows) {
    const ledgers = Object.entries(rows).filter(([key]) => CarryLedger.isLedger(key)).map(([, row]) => CarryLedger.of(row));
    return new CarriedRefusals(ledgers.flatMap((ledger) => (ledger.created && ledger.to !== null ? [ledger.to] : [])),
      ledgers.flatMap((ledger) => (ledger.refusal === null ? [] : [ledger.refusal.notice])));
  }

  // Whether `notice` refuses the creation of the roadmap `tree` as taken or spent.
  /** @param {import('../../../platform/domain-kit/refusals.js').Notice} notice @param {string} tree */
  static refuses(notice, tree) {
    return notice.scope === RoadmapScopes.account && CarriedRefusals.CODES.includes(notice.code)
      && (notice.content?.d ?? []).some((delta) => delta.t === Roadmap.type && String(delta.id) === tree);
  }

  /** @param {import('../../../platform/domain-kit/refusals.js').Notice} notice */
  settles(notice) {
    return this.notices.has(notice.id) || [...this.created].some((tree) => CarriedRefusals.refuses(notice, tree));
  }
}
