// @ts-check
// The journal's writes (engine A.3): a page saved over the one it was typed over, a page deleted, a first-run invitation retired.

import { diff3 } from '../../../../../packages/api-contract/sync/reference/core/textmerge.js';
import { Decision } from '../../../platform/domain-kit/actions.js';
import { Fields, Id } from '../../../platform/domain-kit/entities.js';
import { Plan } from '../../../platform/domain-kit/plans.js';
import { Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation } from '../../../platform/domain-kit/values.js';
import { JOURNAL_SCOPE, JournalState, JournalStateValue, Page, PageDocument, PageValue, STATE_FIELDS } from './page.js';
import { JournalRefusals } from './journalRules.js';

/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {import('../../../platform/domain-kit/time.js').LocalDay} LocalDay */
/** @typedef {import('../../../platform/domain-kit/time.js').Moment} Moment */
/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('./journalRules.js').JournalRefusal} JournalRefusal */
/** @typedef {{ text: string, base: { text?: string, rev?: number } }} TextWrite */
/** @typedef {import('../../../platform/domain-kit/actions.js').Decision<null, JournalRefusal>} JournalDecision */

const ANSWERS = Object.freeze(/** @type {const} */ (['mood', 'energy']));

// What a save changes: a page beside the one it was typed over, the document its editor saved last or took from the store last.
export class PageEdit {
  /** @param {PageDocument} typed @param {PageDocument} typedOver */
  constructor(typed, typedOver) {
    this.document = typed;
    this.typedOver = typedOver;
    // Whitespace over a page without writing is no words.
    this.changesWords = typed.body !== typedOver.body && (typed.isWritten || typedOver.isWritten);
    Object.freeze(this);
  }

  // The edit of a save the server refused, read from its change as the notice keeps it. A text write names the text it was typed
  // over, or that text's version where it was `confirmed`, the account's own; its answers stand beside `page`'s.
  /** @param {{ f?: Record<string, [Json, string]>, x?: { body: TextWrite } }} change @param {{ text: string, rev: number } | undefined} confirmed
   *  @param {PageDocument} page */
  static refused(change, confirmed, page) {
    const answered = Object.fromEntries(Object.entries(change.f ?? {}).map(([name, [value]]) => [name, value]));
    const write = change.x?.body;
    if (write === undefined) return new PageEdit(new PageDocument({ ...page.fields(), ...answered }), page);

    const typedOver = write.base.text ?? (confirmed !== undefined && write.base.rev === confirmed.rev ? confirmed.text : '');
    return new PageEdit(new PageDocument({ ...page.fields(), ...answered, body: write.text }), new PageDocument({ ...page.fields(), body: typedOver }));
  }

  // The fields it writes; the source is the words' own, so it goes with them alone.
  get changed() {
    return this.document.changedFrom(this.typedOver).filter((name) => this.changesWords || (name !== 'body' && name !== 'source'));
  }

  // The first-run fields it retires.
  get retires() {
    const keepsWords = this.changesWords && this.document.isWritten;
    const answers = ANSWERS.some((name) => this.changed.includes(name) && this.document[name] !== null);
    return [...(keepsWords ? ['placeholder', 'privacyLine', 'firstPage'] : []), ...(answers ? ['scales'] : [])];
  }

  // Whether `page`, the device's own, draws the words it changes already: a save then writes none of them, and those of a refused
  // save among them stand in its notice alone.
  /** @param {PageDocument} page */
  isDrawnIn(page) {
    return this.changesWords && this.document.body === page.body;
  }

  // A page with this edit in it, whatever has come to it since: its words join by the engine's one text merge (engine §6.11),
  // and each register the edit writes takes the edit's value.
  /** @param {PageDocument} page */
  joinedTo(page) {
    const { changed } = this;
    const written = Object.fromEntries(Object.entries(this.document.fields()).filter(([name]) => changed.includes(name)));
    if (this.changesWords) written.body = diff3(this.typedOver.body, page.body, this.document.body).text;
    return new PageDocument({ ...page.fields(), ...written });
  }

  // `page` without this edit's words, whichever of them it holds.
  /** @param {PageDocument} page */
  removedFrom(page) {
    if (!this.changesWords) return page;
    return new PageDocument({ ...page.fields(), body: diff3(this.document.body, page.body, this.typedOver.body).text });
  }
}

// A day as the device holds it in the write's own transaction: its page, and, signed out, where no server joins two edits, the
// day's saves that wait for a sign-in and what the first run has retired.
export class HeldDay {
  /** @param {Reader} read @param {LocalDay} day */
  constructor(read, day) {
    this.day = day;
    this.moment = read.moment;
    this.page = PageDocument.drawn(read, day);
    this.isAnonymous = read.isAnonymous;
    this.waitingSaves = read.unsentWrites(Id.ofDay(day, Page));
    this.retired = JournalStateValue.drawn(read).retired;
    Object.freeze(this);
  }

  // The write of an edit, or null where it changes nothing. Signed in, its words go with the text they were typed over and the
  // engine merges them with whatever has come since. Signed out, the day is written whole over an empty page in the place of its
  // earlier saves, with everything the device holds retired, so one write a day waits for a sign-in.
  /** @param {PageEdit} edit @returns {Plan | null} */
  plan(edit) {
    const { changed } = edit;
    if (changed.length === 0) return null;
    const plan = new Plan();
    const typed = new Valid(new PageValue(this.day, edit.document), this.moment, changed);
    if (!this.isAnonymous) {
      plan.update(typed, { from: new PageValue(this.day, edit.typedOver) });
      retire(edit.retires, plan, this.moment);
      return plan;
    }

    const joined = edit.joinedTo(this.page);
    if (joined.changedFrom(this.page).length === 0) return null;
    const whole = joined.changedFrom(new PageDocument());
    if (whole.length > 0) plan.create(new Valid(new PageValue(this.day, joined), this.moment, whole), { fields: whole });
    retire([...this.retired, ...edit.retires], plan, this.moment);
    plan.supersede(this.waitingSaves);
    return plan;
  }
}

// The first-run fields a write retires; the engine drops one retired before.
/** @param {string[]} names @param {Plan} plan @param {Moment} moment */
function retire(names, plan, moment) {
  if (names.length === 0) return;
  const state = JournalState.decode(Fields.values(JournalState.type, 'journalState', Object.fromEntries(names.map((name) => [name, 'retired']))));
  plan.create(new Valid(state, moment, names), { fields: names });
}

// A page saved as its editor holds it, on the day its words were typed. One left without writing where there was some is deleted:
// it saves the empty page, whatever its answers.
export class SavePage {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ day: LocalDay, document: PageDocument, typedOver: PageDocument }} input */
  constructor(input) {
    const isDeleted = input.typedOver.isWritten && !input.document.isWritten;
    this.day = input.day;
    this.edit = new PageEdit(isDeleted ? new PageDocument() : input.document, input.typedOver);
  }

  /** @param {Reader} read */
  load(read) { return new HeldDay(read, this.day); }

  /** @param {HeldDay} held @returns {JournalDecision} */
  decide(held) {
    const plan = held.plan(this.edit);
    return plan === null ? Decision.unchanged(null) : Decision.write(plan, null);
  }
}

// The empty page saved over the one the device draws, which one without writing already is.
export class DeletePage {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ day: LocalDay }} input */
  constructor({ day }) { this.day = day; }

  /** @param {Reader} read */
  load(read) { return new HeldDay(read, this.day); }

  /** @param {HeldDay} held @returns {JournalDecision} */
  decide(held) {
    if (!held.page.isWritten) return Decision.unchanged(null);
    return new SavePage({ day: this.day, document: new PageDocument(), typedOver: held.page }).decide(held);
  }
}

export class RetireJournalInvitation {
  scope = JOURNAL_SCOPE;
  refusals = JournalRefusals;

  /** @param {{ field: string }} input */
  constructor({ field }) { this.field = field; }

  /** @param {Reader} read */
  load(read) { return read.moment; }

  /** @param {Moment} moment @returns {JournalDecision} */
  decide(moment) {
    if (!STATE_FIELDS.includes(this.field)) throw new Violation('journalState', new Path(this.field), { kind: 'custom', custom: 'unknownState' });
    const plan = new Plan();
    retire([this.field], plan, moment);
    return Decision.write(plan, null);
  }
}
