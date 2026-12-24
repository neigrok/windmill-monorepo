// What this tab has typed on today's page and the store does not hold yet, one editor for each engine. It stands outside the
// room, so what is unsaved outlives a move to another one; the room subscribes to it and draws (`usePages.js`).
//
// It holds at most one unsaved writing: a day, the document on the screen and the page it was typed over. A writing is
// `staged` until typing pauses, `sent` until its save is answered, then `saved`, or `failed` and unsaved until the person's
// next change. The device's page is the one on the screen whenever nothing is unsaved.
//
// A writing belongs to the seat it was typed under, its binding, and lands in no other by itself. The one exception is a
// writing typed while no account held the replica, which goes on to the seat that stands, as all that replica held does.

import { ReplicaChanged } from '../../platform/sync/engine.js';
import { captureError } from '../../telemetry/sentry.js';
import { track } from '../../telemetry/beacon.js';
import { PageDocument } from './domain/page.js';
import { watchLocalDay } from './localDay.js';
import { LocalRefusal, savePage } from './pages.js';

const TYPING_PAUSE_MS = 600;

const editors = new WeakMap();

// This tab's editor over `engine`.
export function pageEditor(engine) {
  if (!editors.has(engine)) editors.set(engine, new PageEditor(engine));
  return editors.get(engine);
}

export class PageEditor {
  constructor(engine, { timers = globalThis, window = globalThis.window, document = globalThis.document, watchDay = watchLocalDay } = {}) {
    Object.assign(this, { engine, timers, window, document, watchDay });
    this.writing = null;
    this.pause = null;
    // Why words are not saved, from a save that failed until one lands, also while the person types on.
    this.failure = null;
    // How many of its saves have landed.
    this.landed = 0;
    this.stopListening = null;
    this.listeners = new Set();
    this.publish();
  }

  subscribe = (listener) => { this.listeners.add(listener); return () => this.listeners.delete(listener); };
  getSnapshot = () => this.snapshot;

  // `{ writing, failure, landed }`, the writing null while nothing is unsaved.
  publish() {
    this.snapshot = Object.freeze({ writing: this.isUnsaved() ? this.writing : null, failure: this.failure, landed: this.landed });
    for (const listener of this.listeners) listener();
  }

  isUnsaved() {
    return this.writing !== null && this.writing.phase !== 'saved';
  }

  // The person changed `field` of `shown`, the writing or the device's page their screen drew, under the seat it drew
  // (`useSyncReplica`). Words wait for the typing to pause; an answer is saved at once.
  change(field, value, shown, { binding, state }) {
    // A writing drawn is changed as it stands now, saved since or typed on since; so is one typed since the page was drawn.
    const isWriting = shown.phase !== undefined || this.isUnsaved();
    const { day, document, refusals, typedOver, next } = isWriting ? this.writing : shown;
    const changed = { day, refusals, binding, isAnonymous: state === 'anon', phase: 'staged',
      document: new PageDocument({ ...document.fields(), [field]: value }), typedOver: next ?? typedOver };
    if (field !== 'body') {
      this.send(changed);
      return;
    }

    this.hold(changed);
    this.timers.clearTimeout(this.pause);
    this.pause = this.timers.setTimeout(() => this.flush(), TYPING_PAUSE_MS);
  }

  // Saves words still waiting for a pause.
  flush() {
    if (this.writing?.phase === 'staged') this.send(this.writing);
  }

  // Saves all that is unsaved, a save that failed tried once more, and answers whether nothing is left. A writing another
  // seat's person typed waits for a change of theirs.
  async settle() {
    if (this.writing?.phase === 'failed' && !this.writing.awaitsPerson) this.send(this.writing);
    for (;;) {
      this.flush();
      if (this.writing?.phase !== 'sent') return !this.isUnsaved();
      await this.writing.next;
    }
  }

  // Its `next` is the page the words typed after it are typed over, once its save is answered.
  send(writing) {
    const sent = { ...writing, phase: 'sent' };
    sent.next = this.save(sent);
    this.hold(sent);
  }

  // Saves `sent` once the save before it is answered, and answers the page the words typed next are typed over (`savePage`), or
  // the one it was typed over itself where it was not saved.
  async save(sent) {
    const typedOver = await sent.typedOver;
    let next;
    try {
      next = await savePage(this.engine, { ...sent, typedOver }, sent.binding);
    } catch (error) {
      await this.fail(sent, typedOver, error);
      return typedOver;
    }

    this.landed += 1;
    this.failure = null;
    this.hold(this.writing === sent ? { ...sent, phase: 'saved' } : this.writing);
    return next;
  }

  // The save of `sent` over `typedOver` did not land. Words typed since hold its own too.
  async fail(sent, typedOver, error) {
    // Another tab may have moved the seat before this one read the move.
    if (error instanceof ReplicaChanged) await this.engine.refresh().catch(() => {});
    else if (error instanceof LocalRefusal) track('sync_commit', { outcome: 'refused' });
    else captureError('journal', 'journal-save', error?.stack ?? '', '/journal');

    const binding = this.engine.activeBinding();
    const isSeatMoved = binding !== sent.binding;
    const standing = { ...sent, binding, isAnonymous: this.engine.device.activeReplica.meta.state === 'anon', typedOver };
    if (isSeatMoved && sent.isAnonymous) {
      if (this.writing === sent) this.send(standing);
      return;
    }

    this.failure = this.unsavedBecause(error);
    this.hold(this.writing === sent ? { ...standing, phase: 'failed', awaitsPerson: isSeatMoved } : this.writing);
  }

  // Why the save that threw `error` did not land, in the words of the line beside the day (`SavedNote`).
  unsavedBecause(error) {
    if (this.engine.superseded) return 'updated';
    if (error instanceof ReplicaChanged) return 'accountChanged';
    if (error instanceof LocalRefusal && error.isTooLong) return 'tooLong';
    return error?.cause?.name === 'QuotaExceededError' ? 'noRoom' : 'unsaved';
  }

  hold(writing) {
    this.writing = writing;
    if (this.isUnsaved()) this.stopListening ??= this.listen();
    else {
      this.stopListening?.();
      this.stopListening = null;
    }
    this.publish();
  }

  // Hears what cannot wait for the typing to pause, while a writing is unsaved: the page hiding or going, the seat moving and
  // the day ending.
  listen() {
    const hide = () => { if (this.document.visibilityState === 'hidden') this.flush(); };
    // A page that goes is gone before a save begun then lands, so the browser asks first; whoever stays finds the words saved.
    const leave = (event) => {
      event.preventDefault();
      this.flush();
    };
    const moveSeat = () => { if (this.writing.binding !== this.engine.activeBinding()) this.flush(); };
    let { day } = this.writing;
    const turnDay = (today) => {
      if (today === day) return;
      day = today;
      this.endDay(today);
    };

    this.document.addEventListener('visibilitychange', hide);
    this.window.addEventListener('beforeunload', leave);
    const stops = [this.engine.observeEngine(moveSeat), this.watchDay(turnDay)];
    return () => {
      this.document.removeEventListener('visibilitychange', hide);
      this.window.removeEventListener('beforeunload', leave);
      for (const stop of stops) stop();
    };
  }

  // A writing of a day that has ended is settled before the page of `today` opens; one another seat's person typed waits for a
  // change of theirs.
  endDay(today) {
    const { phase, day, awaitsPerson } = this.writing;
    const isUnsent = phase === 'staged' || phase === 'failed';
    if (isUnsent && day !== today && !awaitsPerson) this.send(this.writing);
  }
}
