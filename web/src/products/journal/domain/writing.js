// @ts-check

import { Decision } from '../../../platform/domain-kit/actions.js';
import { Fields, Id, compareText, uniqueInByteOrder } from '../../../platform/domain-kit/entities.js';
import { Plan, Prediction } from '../../../platform/domain-kit/plans.js';
import { LocalDay } from '../../../platform/domain-kit/time.js';
import { Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation } from '../../../platform/domain-kit/values.js';
import { claimBody, isDocumentStamp, nextDocumentStamp } from '../../../platform/sync/core/content.js';
import { hashText } from '../../../platform/sync/core/encoding.js';
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { EDITOR_DRAFT_KEY, EDITOR_RECOVERY_PREFIX, JOURNAL_SCOPE, JournalState, JournalStateValue, Page, PageDocument, STATE_FIELDS } from './page.js';
import { ClaimPageSpecs, JournalRefusals, JournalRules, SavePageSpecs } from './journalRules.js';

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {import('../../../platform/domain-kit/actions.js').IDSource} IDSource */
/** @typedef {import('../../../platform/domain-kit/time.js').Moment} Moment */
/** @typedef {import('./page.js').DocumentFields} DocumentFields */
/** @typedef {import('./journalRules.js').JournalRefusal} JournalRefusal */
/** @typedef {LocalDay | string} DayInput */
/** @typedef {{ day: DayInput, document: PageDocument | DocumentFields, retiring?: string[], typedOver?: PageDocument | DocumentFields | null }} SaveInput */

/** @param {DayInput} value */
function dayOf(value) {
  const day = typeof value === 'string' ? LocalDay.parse(value) : value instanceof LocalDay ? LocalDay.parse(value.text) : null;
  if (day === null) throw new TypeError('invalid journal day');
  return day;
}

/** @param {PageDocument | DocumentFields} value */
function documentOf(value) { return value instanceof PageDocument ? value : PageDocument.fromJSON(value); }

export const ContentClock = Object.freeze({
  /** @param {Json} stamp */
  valid: (stamp) => isDocumentStamp(stamp),
  /** @param {{ clock?: Json | null, observed?: Json | null, now: number, actor: string }} input */
  advance({ clock = null, observed = null, now, actor }) {
    const fields = Fields.object(clock ?? { ms: 0, counter: 0 }, 'contentClock');
    const pair = { ms: fields.int('ms'), counter: fields.int('counter') };
    return /** @type {{ ms: number, counter: number, actor: string }} */ (nextDocumentStamp({ pair, observed, now, actor }));
  },
  /** @param {{ ms: number, counter: number }} stamp */
  pair: (stamp) => ({ ms: stamp.ms, counter: stamp.counter }),
});

export class SavePageCommand {
  static command = 'journal.savePage';
  static body = SavePageSpecs.body;
  static source = SavePageSpecs.source;
  static actor = SavePageSpecs.actor;

  /** @param {DocumentFields & { day: DayInput, stamp: Json }} args */
  constructor(args) {
    const day = dayOf(args.day);
    const doc = PageDocument.fromJSON({ body: args.body, mood: args.mood, energy: args.energy, source: args.source });
    if (!Object.hasOwn(args, 'stamp')) throw new TypeError('missing journal stamp');
    JournalRules.check(doc);
    const { stamp } = args;
    if (stamp !== null && typeof stamp === 'object' && !Array.isArray(stamp) && typeof stamp.actor === 'string') {
      SavePageSpecs.actor.apply(stamp.actor, new Path('stamp.actor'));
    }
    if (!ContentClock.valid(stamp)) throw new Violation('journal.documentStamp', new Path('stamp'), { kind: 'custom', custom: 'invalidStamp' });
    this.name = SavePageCommand.command;
    this.specs = Object.values(SavePageSpecs);
    this.args = { day: day.text, ...doc.fields(), stamp };
    Object.freeze(this);
  }
}

export class ClaimPageCommand {
  static command = 'journal.claimPage';
  static body = ClaimPageSpecs.body;
  static source = ClaimPageSpecs.source;
  static claimId = ClaimPageSpecs.claimId;

  /** @param {DocumentFields & { day: DayInput, claimId: string }} args */
  constructor(args) {
    const day = dayOf(args.day);
    const doc = PageDocument.fromJSON({ body: args.body, mood: args.mood, energy: args.energy, source: args.source });
    if (typeof args.claimId !== 'string') throw new TypeError('missing journal claim id');
    JournalRules.check(doc, ClaimPageSpecs);
    ClaimPageSpecs.claimId.apply(args.claimId, new Path('claimId'));
    this.name = ClaimPageCommand.command;
    this.specs = Object.values(ClaimPageSpecs);
    this.args = { day: day.text, ...doc.fields(), claimId: args.claimId };
    Object.freeze(this);
  }
}

// Typing kept until a save takes it, and the page it was typed over: null where that was the account's own. A row that
// says none, an older build's included, was typed over an empty page, so its words join whatever page stands.
export class EditorDraft {
  static key = EDITOR_DRAFT_KEY;
  static recoveryPrefix = EDITOR_RECOVERY_PREFIX;

  /** @param {{ day: DayInput, document: PageDocument | DocumentFields, typedOver?: PageDocument | DocumentFields | null }} input */
  constructor({ day, document: doc, typedOver = new PageDocument() }) {
    this.day = dayOf(day);
    this.document = documentOf(doc);
    this.typedOver = typedOver === null ? null : documentOf(typedOver);
    Object.freeze(this);
  }

  /** @param {Json} json */
  static fromJSON(json) {
    const fields = Fields.object(json, 'editorDraft');
    const typedOver = fields.json('typedOver');
    return new EditorDraft({ day: fields.string('day'), document: PageDocument.fromJSON(fields.present('document')),
      ...(typedOver === undefined ? {} : { typedOver: typedOver === null ? null : PageDocument.fromJSON(typedOver) }) });
  }

  // What tells one draft from another.
  get words() { return { day: this.day.text, document: this.document.fields() }; }
  get json() {
    return this.typedOver?.equals(new PageDocument()) ? this.words : { ...this.words, typedOver: this.typedOver?.fields() ?? null };
  }

  /** @param {EditorDraft | null} incoming @param {EditorDraft | null} current */
  static adopt(incoming, current) {
    const distinct = incoming !== null && current !== null
      && (incoming.day.text !== current.day.text || !incoming.document.equals(current.document));
    return { current: current ?? incoming, recovered: distinct ? incoming : null };
  }

  get recoveryKey() { return `${EditorDraft.recoveryPrefix}${hashText(jcs(this.words))}`; }

  /** @param {Record<string, Json>} rows @param {EditorDraft} draft */
  static retain(rows, draft) { rows[draft.recoveryKey] = draft.json; }
}

export class PreserveEditorDraft {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ day: DayInput, document: PageDocument | DocumentFields, typedOver?: PageDocument | DocumentFields | null }} input */
  constructor(input) { this.draft = new EditorDraft(input); }
  /** @param {Reader} read */
  load(read) { return null; }
  /** @param {null} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    const plan = new Plan();
    plan.device(EditorDraft.key, this.draft.json);
    return Decision.write(plan, null);
  }
}

export class PendingClaim {
  /** @param {{ day: DayInput, claimId: string, document: PageDocument | DocumentFields, retirements?: Record<string, Json> }} input */
  constructor({ day, claimId, document: doc, retirements = {} }) {
    this.day = dayOf(day);
    this.claimId = claimId;
    this.base = documentOf(doc);
    this.latest = this.base;
    /** @type {string[]} */
    this.touched = [];
    this.retirements = { ...retirements };
    /** @type {{ epoch: string, seq: number } | null} */
    this.claimResult = null;
    /** @type {Json | null} */
    this.refusal = null;
  }

  // The claims among the journal's device rows, in key order: the editor's drafts share the claims' prefix and are none.
  /** @param {Record<string, Json>} rows */
  static of(rows) {
    return Object.entries(rows)
      .filter(([key]) => key.startsWith('pendingClaim:') && key !== EditorDraft.key && !key.startsWith(EditorDraft.recoveryPrefix))
      .sort(([a], [b]) => compareText(a, b)).map(([, value]) => PendingClaim.fromJSON(value));
  }

  /** @param {Json} json */
  static fromJSON(json) {
    const fields = Fields.object(json, 'pendingClaim');
    const pending = new PendingClaim({ day: fields.string('day'), claimId: fields.string('claimId'),
      document: PageDocument.fromJSON(fields.present('base')),
      retirements: Fields.object(fields.present('retirements'), 'pendingClaim', 'retirements').values });
    pending.latest = PageDocument.fromJSON(fields.present('latest'));
    const touched = fields.present('touched');
    if (!Array.isArray(touched) || touched.some((value) => typeof value !== 'string')) throw fields.failure('touched', 'not string fields');
    pending.touched = uniqueInByteOrder(/** @type {string[]} */ (touched));
    if (!fields.isAbsent('claimResult')) {
      const result = Fields.object(fields.present('claimResult'), 'pendingClaim', 'claimResult');
      pending.claimResult = { epoch: result.string('epoch'), seq: result.int('seq') };
    }
    pending.refusal = fields.json('refusal') ?? null;
    return pending;
  }

  get key() { return `pendingClaim:${this.claimId}`; }
  get json() {
    return { day: this.day.text, claimId: this.claimId, base: this.base.fields(), latest: this.latest.fields(),
      touched: uniqueInByteOrder(this.touched), retirements: { ...this.retirements }, claimResult: this.claimResult, refusal: this.refusal };
  }

  /** @param {PageDocument | DocumentFields} value @param {Record<string, Json>} [retiring] */
  edit(value, retiring = {}) {
    const doc = documentOf(value);
    this.touched = uniqueInByteOrder([...this.touched, ...doc.changedFrom(this.latest)]);
    this.latest = doc;
    this.retirements = { ...this.retirements, ...retiring };
    return this;
  }

  /** @param {string} joined @param {string} base @param {string} latest */
  static reconcileBody(joined, base, latest) {
    if (joined === base) return latest;
    const suffix = `\n\n${base.trimStart()}`;
    if (base.trim() !== '' && joined.endsWith(suffix)) return claimBody(joined.slice(0, -suffix.length), latest);
    return claimBody(joined, latest);
  }

  // The page the account's day holds with a claim's edits worked in: the words joined account first, each other field as it was
  // touched here, `latest`'s differences from `base` unless told, or as the account has it. A page left without words is the
  // emptied one.
  /** @param {PageDocument} account @param {{ base: PageDocument, latest: PageDocument, touched?: string[] }} edits */
  static reconcile(account, { base, latest, touched = latest.changedFrom(base) }) {
    const reconciled = new PageDocument({
      body: touched.includes('body') ? PendingClaim.reconcileBody(account.body, base.body, latest.body) : account.body,
      mood: touched.includes('mood') ? latest.mood : account.mood,
      energy: touched.includes('energy') ? latest.energy : account.energy,
      source: touched.includes('source') ? latest.source : account.source,
    });
    return reconciled.hasText ? reconciled.keepingSpoken(account) : new PageDocument();
  }
}

export class JournalWriteState {
  /** @param {Reader} read @param {LocalDay} day */
  constructor(read, day) {
    this.moment = read.moment;
    this.actor = read.actor;
    this.anonymous = read.isAnonymous;
    this.clock = read.device('contentClock');
    this.page = read.confirmed(Page, Id.ofDay(day, Page));
    this.state = read.repository(JournalState).find(new Id('journalState', JournalState), 'drawn') ?? new JournalStateValue();
    const devices = read.devices('pendingClaim:');
    this.pending = PendingClaim.of(devices);
    // The day's page as the device holds it: its pending claim's latest, else the drawn page.
    this.held = this.pending.find((claim) => claim.day.text === day.text)?.latest
      ?? read.repository(Page).find(Id.ofDay(day, Page), 'drawn')?.document ?? null;
    const draft = devices[EditorDraft.key] === undefined ? null : EditorDraft.fromJSON(devices[EditorDraft.key] ?? null);
    this.editorDraft = draft?.day.text === day.text ? draft : null;
    this.claimStands = this.pending.some((claim) => claim.day.text === day.text);
    // Whether a save of the day is a contribution the account joins to its own page: written signed out, or on a day the first
    // pull has not brought yet and this device holds nothing for, no save of its own on the way included.
    this.contributes = this.anonymous || (!read.firstPullComplete() && this.held === null);
    this.commands = read.commands();
    this.checkpoint = read.checkpoint();
  }

  // The day's page as an editor draws it where it is not the account's own: its claim's, or one the account has yet to join.
  /** @returns {PageDocument | null} */
  get claimed() { return this.claimStands || this.contributes ? this.held ?? new PageDocument() : null; }

  // The page what is typed next in an editor of the day stands over, null where that is the account's own: the one its kept
  // draft was typed over, else the claimed page it draws.
  /** @returns {PageDocument | null} */
  get typedOver() { return this.editorDraft === null ? this.claimed : this.editorDraft.typedOver; }
}

// The day's claims written signed out, none sent, which a newer claim replaces and a delete takes back.
class UnsentClaims {
  /** @param {LocalDay} day @param {JournalWriteState} loaded */
  constructor(day, loaded) {
    const queued = loaded.commands.filter(({ command }) => command.name === ClaimPageCommand.command && command.args.day === day.text);
    if (queued.some((entry) => !entry.canSupersede)) throw new Violation('journal.claim', new Path('day'), { kind: 'custom', custom: 'claimInFlight' });
    this.gestures = queued.map((entry) => entry.gestureId);
    this.claims = loaded.pending.filter((claim) => claim.day.text === day.text);
  }

  // The invitations the claims retired, which outlive them.
  /** @returns {Record<string, Json>} */
  get retirements() { return Object.assign({}, ...this.claims.map((claim) => claim.retirements)); }

  /** @param {Plan} plan */
  withdraw(plan) {
    plan.supersede(this.gestures);
    for (const claim of this.claims) plan.device(claim.key, null);
  }
}

// What a save of a day's page answers: the claim that holds its words, null where the account's page takes them, and the page
// the next words are typed over, these words themselves, null where that is the account's own.
/** @typedef {{ claimId: string | null, typedOver: PageDocument | null }} SavedPage */

// The day's page saved whole. `typedOver` is the page the words were typed over where that was not the account's own; they
// are worked into the page that stands now as edits of that one, so a page the editor never showed, the account's read only
// now or another claim's, keeps its words.
export class SavePage {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {SaveInput} input */
  constructor({ day, document: doc, retiring = [], typedOver = null }) {
    this.day = dayOf(day);
    this.document = documentOf(doc);
    this.retiring = [...retiring];
    this.typedOver = typedOver === null ? null : documentOf(typedOver);
  }

  /** @param {Reader} read */
  load(read) { return new JournalWriteState(read, this.day); }

  /** @param {JournalWriteState} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    if (this.day.text !== loaded.moment.today.text) throw new Violation('journal.day', new Path('day'), { kind: 'custom', custom: 'readOnlyDay' });
    const typed = this.document.hasText ? this.document : new PageDocument();
    const joined = this.typedOver === null || loaded.held === null ? null
      : PendingClaim.reconcile(loaded.held, { base: this.typedOver, latest: typed });
    const normalized = joined ?? typed;
    /** @param {string | null} claimId @returns {SavedPage} */
    const saved = (claimId) => ({ claimId, typedOver: loaded.claimed === null && this.typedOver === null ? null : typed });
    JournalRules.check(normalized, loaded.contributes ? ClaimPageSpecs : SavePageSpecs);
    const retiring = Object.fromEntries(Object.entries(loaded.state.fields()).filter(([, value]) => value === 'retired'));
    for (const field of this.retiring) {
      if (!STATE_FIELDS.includes(field)) throw new Violation('journalState', new Path(field), { kind: 'custom', custom: 'unknownState' });
      retiring[field] = 'retired';
    }
    // Nothing to save: words that leave the page they join as it is, emptied again before it was read, or none over a day this
    // device holds none for, which would only write over another device's, not yet pulled.
    const joinsNothing = loaded.claimed === null && loaded.held !== null && joined?.equals(loaded.held) === true;
    const nothingOverNothing = !normalized.isWritten && loaded.held?.isWritten !== true && !loaded.claimStands
      && !loaded.commands.some(({ command }) => command.args.day === this.day.text);
    if (joinsNothing || nothingOverNothing) {
      const plan = new Plan();
      if (loaded.editorDraft !== null) plan.device(EditorDraft.key, null);
      JournalWriting.retire(retiring, plan, loaded.moment);
      return JournalWriting.write(plan, saved(null));
    }

    if (normalized.hasText) retiring.placeholder = 'retired';
    if (normalized.isWritten) { retiring.privacyLine = 'retired'; retiring.firstPage = 'retired'; }
    if (normalized.mood !== null || normalized.energy !== null) retiring.scales = 'retired';
    const pending = loaded.pending.find((claim) => claim.day.text === this.day.text);
    if (!loaded.anonymous && pending) {
      pending.edit(normalized, retiring);
      const plan = new Plan();
      plan.device(pending.key, pending.json);
      if (loaded.editorDraft !== null) plan.device(EditorDraft.key, null);
      return JournalWriting.write(plan, saved(pending.claimId));
    }
    if (loaded.contributes) {
      const unsent = new UnsentClaims(this.day, loaded);
      Object.assign(retiring, unsent.retirements);
      if (!normalized.isWritten) {
        const plan = new Plan();
        unsent.withdraw(plan);
        if (loaded.editorDraft !== null) plan.device(EditorDraft.key, null);
        JournalWriting.retire(retiring, plan, loaded.moment);
        return JournalWriting.write(plan, saved(null));
      }
      const claimId = ids.opaqueID();
      const plan = JournalWriting.claimPlan({ day: this.day, document: normalized, claimId, retirements: retiring }, loaded.moment);
      unsent.withdraw(plan);
      if (loaded.editorDraft !== null) plan.device(EditorDraft.key, null);
      return JournalWriting.write(plan, saved(claimId));
    }
    const plan = JournalWriting.savePlan(this.day, normalized, loaded);
    if (loaded.editorDraft !== null) plan.device(EditorDraft.key, null);
    JournalWriting.retire(retiring, plan, loaded.moment);
    return JournalWriting.write(plan, saved(null));
  }
}

// Words alone over the day's page as the device holds it: its ratings, another surface's included, and its source when spoken; an emptied page goes whole.
export class SaveWords {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ day: DayInput, body: string, source?: string, retiring?: string[], typedOver?: PageDocument | DocumentFields | null }} input */
  constructor({ day, body, source = 'typed', retiring = [], typedOver = null }) {
    this.day = dayOf(day);
    this.body = body;
    this.source = source;
    this.retiring = [...retiring];
    this.typedOver = typedOver;
  }

  /** @param {Reader} read */
  load(read) { return new JournalWriteState(read, this.day); }

  /** @param {JournalWriteState} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    const { held } = loaded;
    const doc = new PageDocument({ body: this.body, mood: held?.mood ?? null, energy: held?.energy ?? null, source: this.source }).keepingSpoken(held);
    return new SavePage({ day: this.day, document: doc, retiring: this.retiring, typedOver: this.typedOver }).decide(loaded, ids);
  }
}

// A day's page removed whole, today's or an earlier day's: to the account, the save of an emptied page (engine A.3).
export class DeletePage {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ day: DayInput }} input */
  constructor({ day }) { this.day = dayOf(day); }
  /** @param {Reader} read */
  load(read) { return new JournalWriteState(read, this.day); }

  /** @param {JournalWriteState} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    if (LocalDay.compare(this.day, loaded.moment.today) > 0) throw new Violation('journal.day', new Path('day'), { kind: 'custom', custom: 'future' });
    const pageStands = loaded.held?.isWritten === true;
    if (!pageStands && loaded.editorDraft === null) return Decision.unchanged(null);

    const claims = loaded.pending.filter((claim) => claim.day.text === this.day.text);
    let plan = new Plan();
    /** @type {Record<string, Json>} */
    const retiring = {};
    if (loaded.anonymous) {
      const unsent = new UnsentClaims(this.day, loaded);
      unsent.withdraw(plan);
      Object.assign(retiring, unsent.retirements);
    } else if (claims.length === 0) {
      if (pageStands) plan = JournalWriting.savePlan(this.day, new PageDocument(), loaded);
    } else {
      // Words the account refused stand on this device alone, so they go with their claim.
      for (const claim of claims.filter(({ refusal }) => refusal !== null)) {
        plan.device(claim.key, null);
        Object.assign(retiring, claim.retirements);
      }
      // A claim on its way to the account keeps its record, edited to the emptied page its reconciliation saves.
      for (const claim of claims.filter(({ refusal }) => refusal === null)) {
        claim.edit(new PageDocument());
        plan.device(claim.key, claim.json);
      }
    }

    if (loaded.editorDraft !== null) plan.device(EditorDraft.key, null);
    JournalWriting.retire(retiring, plan, loaded.moment);
    return JournalWriting.write(plan, null);
  }
}

export class ClaimPage {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {SaveInput} input */
  constructor(input) { this.save = new SavePage(input); }
  /** @param {Reader} read */
  load(read) { return this.save.load(read); }
  /** @param {JournalWriteState} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    if (!loaded.anonymous) throw new Violation('journal.claim', new Path('day'), { kind: 'custom', custom: 'boundClaim' });
    return this.save.decide(loaded, ids);
  }
}

// A claim the account has answered, worked into its day's page. Typing no save has taken, `unsaved` in the editor or kept as
// the day's draft, is the claim's own: the claim stays until it is saved.
export class ReconcileClaim {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ day: DayInput, claimId: string, unsaved?: boolean }} input */
  constructor({ day, claimId, unsaved = false }) { this.day = dayOf(day); this.claimId = claimId; this.unsaved = unsaved; }
  /** @param {Reader} read */
  load(read) { return new JournalWriteState(read, this.day); }
  /** @param {JournalWriteState} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    const pending = loaded.pending.find((claim) => claim.claimId === this.claimId && claim.day.text === this.day.text);
    if (!pending) return Decision.unchanged(false);
    const unsaved = this.unsaved || loaded.editorDraft !== null;
    if (pending.refusal !== null) {
      // A refused claim holds its day for the words this device alone keeps; emptied, it holds none, and leaves.
      if (!JournalWriting.editorTakesPage(pending.latest, unsaved)) return Decision.unchanged(false);
      const plan = new Plan();
      JournalWriting.retire(pending.retirements, plan, loaded.moment);
      plan.device(pending.key, null);
      return JournalWriting.write(plan, true);
    }

    if (unsaved || pending.claimResult === null) return Decision.unchanged(false);
    const { epoch, seq } = pending.claimResult;
    if (loaded.checkpoint.epoch !== null && loaded.checkpoint.epoch !== epoch) {
      const outstanding = loaded.commands.some(({ command }) => command.name === ClaimPageCommand.command && command.args.claimId === pending.claimId);
      const plan = outstanding ? new Plan() : Plan.running(new ClaimPageCommand({ day: pending.day, ...pending.base.fields(), claimId: pending.claimId }));
      pending.claimResult = null;
      plan.device(pending.key, pending.json);
      return JournalWriting.write(plan, false);
    }
    const row = loaded.page;
    if (loaded.checkpoint.epoch !== epoch || loaded.checkpoint.cleanSeq === null || loaded.checkpoint.cleanSeq < seq || row === null) return Decision.unchanged(false);
    let plan = new Plan();
    if (pending.touched.length) {
      const doc = PendingClaim.reconcile(Page.decode(Fields.record(row)).document, pending);
      plan = JournalWriting.savePlan(this.day, doc, loaded);
    }
    JournalWriting.retire(pending.retirements, plan, loaded.moment);
    plan.device(pending.key, null);
    return JournalWriting.write(plan, true);
  }
}

export class RetireJournalInvitation {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ field: string }} input */
  constructor({ field }) { this.field = field; }
  /** @param {Reader} read */
  load(read) { return new JournalWriteState(read, read.moment.today); }
  /** @param {JournalWriteState} loaded @param {IDSource} ids */
  decide(loaded, ids) {
    if (!STATE_FIELDS.includes(this.field)) throw new Violation('journalState', new Path(this.field), { kind: 'custom', custom: 'unknownState' });
    const plan = new Plan();
    const pending = loaded.pending.find((claim) => claim.day.text === loaded.moment.today.text);
    if (pending) {
      pending.retirements[this.field] = 'retired';
      plan.device(pending.key, pending.json);
    } else JournalWriting.retire({ [this.field]: 'retired' }, plan, loaded.moment);
    return JournalWriting.write(plan, null);
  }
}

export const JournalWriting = Object.freeze({
  /** @template T @param {Plan} plan @param {T} result */
  write(plan, result) {
    plan.deviceWrites.sort((a, b) => compareText(a.key, b.key));
    return Decision.write(plan, result);
  },
  /** @param {Record<string, Json>} fields @param {Plan} plan @param {Moment} moment */
  retire(fields, plan, moment) {
    const names = Object.keys(fields);
    if (!names.length) return;
    for (const name of names) if (!STATE_FIELDS.includes(name)) throw new Violation('journalState', new Path(name), { kind: 'custom', custom: 'unknownState' });
    const state = JournalState.decode(Fields.values(JournalState.type, 'journalState', fields));
    plan.create(new Valid(state, moment, names), { fields: names });
  },
  /** @param {LocalDay} day @param {PageDocument} doc @param {Json | null} [stamp] */
  prediction(day, doc, stamp = null) {
    const { body, ...values } = doc.fields();
    return Prediction.write(Id.ofDay(day, Page), stamp === null ? values : { ...values, documentStamp: stamp }, { body });
  },
  /** @param {{ day: DayInput, document: PageDocument | DocumentFields, claimId: string, retirements?: Record<string, Json> }} input @param {Moment} [moment] */
  claimPlan({ day, document: doc, claimId, retirements = {} }, moment) {
    const pending = new PendingClaim({ day, claimId, document: doc, retirements });
    const plan = Plan.running(new ClaimPageCommand({ day: pending.day, ...pending.base.fields(), claimId }), [JournalWriting.prediction(pending.day, pending.base)]);
    plan.device(pending.key, pending.json);
    if (Object.keys(retirements).length) {
      if (moment === undefined) throw new TypeError('journal retirement needs the commit moment');
      JournalWriting.retire(retirements, plan, moment);
    }
    return plan;
  },
  // The day's page saved whole to the account, stamped past the page and the clock this device has observed.
  /** @param {LocalDay} day @param {PageDocument} doc @param {JournalWriteState} loaded */
  savePlan(day, doc, loaded) {
    let stamp;
    try {
      stamp = ContentClock.advance({ clock: loaded.clock, observed: loaded.page?.f?.documentStamp?.[0] ?? null, now: loaded.moment.now.ms, actor: loaded.actor });
    } catch { throw new Violation('journal.contentClock', new Path('stamp'), { kind: 'custom', custom: 'exhausted' }); }
    const plan = Plan.running(new SavePageCommand({ day, ...doc.fields(), stamp }), [JournalWriting.prediction(day, doc, stamp)]);
    plan.device('contentClock', ContentClock.pair(stamp));
    return plan;
  },
  // An editor takes the page the store holds for its day exactly when it holds no writing and nothing typed in it is unsaved.
  // What is typed next is saved over the whole page, so an account's page that stands is the one on the screen.
  /** @param {PageDocument} doc @param {boolean} unsaved */
  editorTakesPage(doc, unsaved) { return !unsaved && !doc.hasText; },
  // A refused claim's notice keeps speaking after a later save of its day: the account has not taken those words.
  /** @param {Record<string, Json>} rows the journal's device rows @param {DayInput} day */
  keepsRefusalNotices(rows, day) {
    const text = dayOf(day).text;
    return PendingClaim.of(rows).some((claim) => claim.day.text === text && claim.refusal !== null);
  },
  /** @param {string} product @param {Record<string, Json>} rows */
  pendingWork(product, rows) {
    if (product !== 'journal') return [];
    return Object.entries(rows).filter(([key, value]) => {
      if (key === EditorDraft.key || key.startsWith(EditorDraft.recoveryPrefix)) return true;
      if (!key.startsWith('pendingClaim:')) return false;
      const pending = PendingClaim.fromJSON(value);
      return pending.touched.length > 0 || Object.keys(pending.retirements).length > 0;
    }).map(([key]) => key).sort(compareText);
  },
  reconcileBody: PendingClaim.reconcileBody,
  claimBody,
});
