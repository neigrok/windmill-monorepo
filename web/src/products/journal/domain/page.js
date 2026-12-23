// @ts-check

import { EntityType, Fields, Id } from '../../../platform/domain-kit/entities.js';
import { LocalDay } from '../../../platform/domain-kit/time.js';
import { Check } from '../../../platform/domain-kit/validation.js';
import { ChoiceSpec, NumberSpec, Path, TextSpec } from '../../../platform/domain-kit/values.js';

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {{ body: string, mood: number | null, energy: number | null, source: string }} DocumentFields */
/** @typedef {{ placeholder?: string, privacyLine?: string, firstPage?: string, scales?: string }} StateFields */

export const JOURNAL_SCOPE = 'self/journal';
export const STATE_FIELDS = Object.freeze(['placeholder', 'privacyLine', 'firstPage', 'scales']);

export const PageRules = Object.freeze({
  body: new TextSpec('page.body', { unit: 'bytes', min: 0, max: 131_072, trim: false, nfc: false }),
  mood: new NumberSpec('page.mood', { min: 0, max: 10, integer: true }),
  energy: new NumberSpec('page.energy', { min: 0, max: 10, integer: true }),
  source: new ChoiceSpec('page.source', ['typed', 'spoken']),
});

export const JournalStateRules = Object.freeze(STATE_FIELDS.map((name) => new ChoiceSpec(`journalState.${name}`, ['pending', 'retired'])));

export class PageDocument {
  /** @param {Partial<DocumentFields>} [fields] */
  constructor({ body = '', mood = null, energy = null, source = 'typed' } = {}) {
    this.body = body;
    this.mood = mood;
    this.energy = energy;
    this.source = source;
    Object.freeze(this);
  }

  // The day's page as the device draws it: one without writing keeps its answers, and a day with no page is an empty one.
  /** @param {Reader} read @param {LocalDay} day */
  static drawn(read, day) {
    const row = read.repository(Page).record(day.text, 'drawn');
    return row === undefined ? new PageDocument() : Page.decode(Fields.record(row)).document;
  }

  // Writing is a character that is no ECMAScript whitespace.
  get isWritten() { return this.body.trim() !== ''; }

  /** @returns {DocumentFields} */
  fields() { return { body: this.body, mood: this.mood, energy: this.energy, source: this.source }; }

  // The fields of this document that differ from `other`'s.
  /** @param {PageDocument} other @returns {string[]} */
  changedFrom(other) {
    const before = /** @type {Record<string, Json>} */ (other.fields());
    return Object.entries(this.fields()).filter(([name, value]) => value !== before[name]).map(([name]) => name);
  }
}

export class PageValue {
  /** @param {LocalDay} day @param {PageDocument} doc */
  constructor(day, doc) {
    this.id = Id.ofDay(day, Page);
    this.day = day;
    this.document = doc;
    Object.freeze(this);
  }

  fields() { return this.document.fields(); }
}

/** @type {EntityType<PageValue, string>} */
export const Page = new EntityType({
  type: 'page', scope: JOURNAL_SCOPE,
  decode: (fields) => {
    const day = LocalDay.parse(String(fields.id));
    if (day === null) throw fields.failure('id', 'no day of the Gregorian calendar');
    return new PageValue(day, new PageDocument({ body: fields.text('body'), mood: fields.optionalDouble('mood'),
      energy: fields.optionalDouble('energy'), source: fields.string('source', 'typed') }));
  },
  checks: [
    new Check('body', (page) => {
      PageRules.body.apply(page.document.body, new Path('body'));
      return page;
    }),
    new Check('mood', (page) => {
      PageRules.mood.applyOptional(page.document.mood, new Path('mood'));
      return page;
    }),
    new Check('energy', (page) => {
      PageRules.energy.applyOptional(page.document.energy, new Path('energy'));
      return page;
    }),
    new Check('source', (page) => {
      PageRules.source.apply(page.document.source, new Path('source'));
      return page;
    }),
  ],
});

export class JournalStateValue {
  /** @param {StateFields} [fields] */
  constructor({ placeholder = 'pending', privacyLine = 'pending', firstPage = 'pending', scales = 'pending' } = {}) {
    this.id = new Id('journalState', JournalState);
    this.placeholder = placeholder;
    this.privacyLine = privacyLine;
    this.firstPage = firstPage;
    this.scales = scales;
    Object.freeze(this);
  }

  // The state as the device draws it, every field pending where it holds none.
  /** @param {Reader} read */
  static drawn(read) { return read.repository(JournalState).find(new Id('journalState', JournalState), 'drawn') ?? new JournalStateValue(); }

  fields() { return { placeholder: this.placeholder, privacyLine: this.privacyLine, firstPage: this.firstPage, scales: this.scales }; }
  get retired() { return Object.entries(this.fields()).filter(([, value]) => value === 'retired').map(([name]) => name); }
  get scaleInvitationDue() { return this.firstPage === 'retired' && this.scales === 'pending'; }
}

/** @type {EntityType<JournalStateValue, string>} */
export const JournalState = new EntityType({
  type: 'journalState', scope: JOURNAL_SCOPE,
  decode: (fields) => new JournalStateValue(Object.fromEntries(STATE_FIELDS.map((name) => [name, fields.string(name, 'pending')]))),
  checks: JournalStateRules.map((spec) => {
    const name = spec.path.slice('journalState.'.length);
    return new Check(name, (value) => {
      spec.apply(/** @type {Record<string, string>} */ (value.fields())[name] ?? '', new Path(name));
      return value;
    });
  }),
});

// The journal as the device draws it: every day's page, a day answered without writing among them, and the first run.
export class JournalRoom {
  /** @param {Reader} read */
  constructor(read) {
    this.firstRunKnown = read.isAnonymous || read.firstPullComplete();
    this.state = JournalStateValue.drawn(read);
    const rows = [...read.views.drawn.values()].filter((row) => row.t === Page.type);
    this.pages = Object.freeze(rows.map((row) => Page.decode(Fields.record(row))).sort((a, b) => LocalDay.compare(a.day, b.day)));
    Object.freeze(this);
  }

  get holdsWriting() { return this.pages.some((page) => page.document.isWritten); }
  get scaleInvitationDue() { return this.firstRunKnown && this.holdsWriting && this.state.scaleInvitationDue; }
}
