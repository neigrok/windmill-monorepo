// What products say into the shell's questions as the account changes, and the shell's own words around what they count.

import { FORMAT_LOCALE } from '../../platform/i18n/index.js';
import { t } from '../i18n/entry/index.js';

// The labels of what products count, as one list in a sentence.
const listed = (items) => new Intl.ListFormat(FORMAT_LOCALE, { type: 'conjunction' }).format(items.map((item) => item.label));

// The sign-in question in the shell's words (consistency 7d) around what a product counts of its signed-out work: `items`,
// each `{ label, detail? }`, the `total` they count, the noun `held` for what the account already holds where one product
// says it, and the product's `onStep`. Its Discard asks again before it deletes anything (`discard`).
function accountWords({ items, total, held = t('shell.syncDecisions.heldWork'), onStep }) {
  const work = listed(items);
  return {
    title: t('shell.syncDecisions.addTitle'),
    lead: t('shell.syncDecisions.addLead', { work, held }),
    items,
    note: t('shell.syncDecisions.addNote', { count: total }),
    discard: { title: t('shell.syncDecisions.discardTitle', { work }), body: t('shell.syncDecisions.discardBody', { count: total }) },
    onStep,
  };
}

// What products say into the account-change questions (engine.md §7.10): a sign-in question one answers by itself, the
// sign-in question in its own words or in the shell's around its count, the steps of that question told back to it, and
// the line on what signing out discards from this tab. A sign-in question is asked with the engine of the replica that
// asks it, and a sign-out's with the engine of each replica it reaches. Each product's hook is isolated: one that throws
// reports the question it was asked (`adoption`, `signin`, `begin`, `forget`, `signout`, `step` or `notice`) and the
// product asked, and the shell asks as it would of a product that says nothing, in its own words and the engine's count.
export class ProductQuestions {
  constructor(products, report = () => {}) {
    this.products = products;
    this.report = report;
  }

  // The answer a part's product gives by itself, or nothing for the person to give.
  adoptionAnswer({ session, question }) {
    return this.ask('adoption', question.product, () => this.syncOf(question.product)?.adoptionAnswer?.(session.engine, question));
  }

  // The sign-in question for the parts `due`, `{ session, question }` each, with the shell's sentence on the parts that join
  // the account whatever the person answers (`joining`), where those hold any work (`words.joins`).
  async signInWords(due, joining = []) {
    const words = await this.dueWords(due);
    const works = await Promise.all(joining.map((part) => this.signInWork(part)));
    const items = works.filter(({ total }) => total > 0).flatMap((work) => work.items);

    return items.length ? { ...words, joins: t('shell.syncDecisions.joins', { work: listed(items) }) } : words;
  }

  // The question itself: one product's in its own words where it has some (`sync.signInWords`), else in the shell's around
  // all the work the parts count. Each step is told to every product asked.
  async dueWords(parts) {
    const [{ session, question }] = parts;
    const own = parts.length === 1
      && await this.ask('signin', question.product, () => this.syncOf(question.product)?.signInWords?.(session.engine, question));
    if (own) return this.heard(own, question.product);

    const works = await Promise.all(parts.map((part) => this.signInWork(part)));
    return accountWords({
      items: works.flatMap(({ items }) => items),
      total: works.reduce((sum, { total }) => sum + total, 0),
      held: works.length === 1 ? works[0].held : undefined,
      onStep: (step) => works.forEach((work, index) => this.askNow('step', parts[index].question.product, () => work.onStep?.(step))),
    });
  }

  // The work one part counts: kind by kind (`sync.signInWork`), or by its product's one noun (`sync.signedOutWork`), counted
  // by its `adoptionCount` or the engine, beside the unsaved changes its device work holds (`question.pending`).
  async signInWork({ session, question }) {
    const work = await this.ask('signin', question.product, () => this.syncOf(question.product)?.signInWork?.(session.engine, question));
    return work ?? this.countedWork(session.engine, question);
  }

  async countedWork(engine, due) {
    const sync = this.syncOf(due.product);
    const noun = sync?.signedOutWork;
    if (!noun) {
      const total = due.counted.length;
      return { items: [{ label: t('shell.syncDecisions.changes', { count: total }) }], total };
    }
    const count = await this.ask('signin', due.product, () => sync.adoptionCount?.(engine)) ?? due.count?.[noun.type] ?? 0;
    const pending = due.pending ?? 0;
    const items = [count > 0 || pending === 0 ? { label: noun.counted(count) } : null,
      pending > 0 ? { label: t('shell.syncDecisions.unsaved', { count: pending }) } : null].filter(Boolean);
    return { items, total: count + pending, held: noun.many };
  }

  // What `session`'s product does as a sign-out begins there (`sync.signOutBegins`), before the engine sends what the device
  // holds: gym's Coach and roadmap's end their running turns there, so the account's record carries the end.
  async signOutBegins(session) {
    await this.ask('begin', session.product, () => this.syncOf(session.product)?.signOutBegins?.(session.engine));
  }

  // The device rows `session`'s product takes from the account's replica when its sign-out finishes (`sync.signOutForgets`),
  // read as the person decides it: `{ [product]: keys }`.
  async signOutForgets(session) {
    const keys = await this.ask('forget', session.product, () => this.syncOf(session.product)?.signOutForgets?.(session.engine));
    return Array.isArray(keys) && keys.length ? { [session.product]: keys } : {};
  }

  // The sign-out question (`joinedSignOut`) in the words of the product whose work it all is, where that product words its
  // own: asked with that product's own question.
  async signOutWords(question) {
    const holding = question.parts.length === 1 ? question.parts : question.parts.filter((part) => part.question.unsent > 0);
    if (holding.length !== 1) return question;

    const [{ session, question: own }] = holding;
    const words = await this.ask('signout', session.product, () => this.syncOf(session.product)?.signOutWords?.(session.engine, own));
    return words ? { ...question, words: this.heard(words, session.product) } : question;
  }

  // Every product's line on what signing out discards from this tab (`signOutNotice()`), asked as the question renders.
  signOutNotices() {
    return this.products.flatMap((product) => this.askNow('notice', product.id, () => product.signOutNotice?.()) ?? []);
  }

  // A product's words with each step the person takes told to it (`onStep`), a step it cannot hear dropped.
  heard(words, product) {
    return words && { ...words, onStep: (step) => this.askNow('step', product, () => words.onStep?.(step)) };
  }

  async ask(question, product, hook) {
    try {
      return await hook();
    } catch (error) {
      this.report(question, product, error);
      return undefined;
    }
  }

  askNow(question, product, hook) {
    try {
      return hook();
    } catch (error) {
      this.report(question, product, error);
      return undefined;
    }
  }

  syncOf(id) {
    return this.products.find((product) => product.id === id)?.sync;
  }
}
