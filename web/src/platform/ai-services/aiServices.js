import { track as beaconTrack } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';
import { AccountDoorFailure, AiServicesIn, AnswerOut, HttpAccountDoor } from './accountDoor.js';
import { DeviceCopy, FEATURES } from './answers.js';

// The device copy's one name in the browser's storage; no product's `forgetDevice` takes it.
const KEY = 'windmill:ai-services';

// The device copy as the browser's storage keeps it: `{ answers, givenSignedOut, pending }`, the answers in the wire's form.
export class StoredCopyIn {
  constructor(json) {
    if (json === null || typeof json !== 'object' || !Array.isArray(json.givenSignedOut)) {
      throw new RangeError('a stored copy is {answers, givenSignedOut, pending}');
    }
    const pending = json.pending;
    if (pending !== null && (typeof pending !== 'object' || !Array.isArray(pending.features))) {
      throw new RangeError('pending answers are {account, features}');
    }

    const waiting = pending === null ? null : { account: pending.account, features: pending.features };
    this.copy = new DeviceCopy(new AiServicesIn(json.answers).answers, json.givenSignedOut, waiting);
  }
}

export class StoredCopyOut {
  constructor(copy) {
    this.answers = Object.fromEntries(FEATURES.map((feature) => [feature, new AnswerOut(copy.answers.answer(feature))]));
    this.givenSignedOut = [...copy.givenSignedOut];
    this.pending = copy.pending === null ? null : { account: copy.pending.account, features: [...copy.pending.features] };
  }
}

// The browser's storage, looked up at each use: a page that withholds it keeps the answers in memory alone.
const browserStorage = {
  getItem: (key) => globalThis.localStorage.getItem(key),
  setItem: (key, value) => globalThis.localStorage.setItem(key, value),
};

// The page's answers: the device copy kept in step with the account's door, the asks uses raise one at a time, and their events.
export class AiServices {
  #door;
  #storage;
  #clock;
  #track;
  #report;
  #copy;
  #mirrorsSession;
  #account = undefined;
  #firstRead;
  #firstSettled;
  #standing = null;
  #queued = [];
  #requests = Promise.resolve();
  #readWaits = false;
  #listeners = new Set();
  #snapshot;

  constructor({ door, storage = browserStorage, events = globalThis.window, clock = () => Date.now(), track = beaconTrack,
    report = (operation, tags, stack = '') => captureError('ai-services', operation, stack, '/ai-services', tags) }) {
    this.#door = door;
    this.#storage = storage;
    this.#clock = clock;
    this.#track = track;
    this.#report = report;
    this.#restore();
    this.#firstRead = new Promise((resolve) => { this.#firstSettled = resolve; });
    this.#snapshot = this.#drawn();

    events?.addEventListener?.('focus', () => this.#readAgain());
    events?.addEventListener?.('online', () => this.#readAgain());
    events?.addEventListener?.('storage', (event) => {
      if (event.key !== KEY) return;
      this.#restore();
      this.#publish();
    });
  }

  subscribe = (listener) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  getSnapshot = () => this.#snapshot;

  // The session's account or null: a page opening on the session the copy mirrors keeps it, any other keeps signed-out answers.
  signedInAs(account) {
    if (account === this.#account) return;
    const opensMirroredSession = this.#account === undefined && this.#mirrorsSession;
    this.#account = account;
    this.#publish();

    if (account === null && this.#mirrorsSession) this.#keep(this.#copy, false);
    if (account !== null && !opensMirroredSession) {
      const { copy, dropped } = this.#copy.merged(account, null);
      this.#keep(copy, false);
      for (const lost of dropped) this.#track('ai_consent_dropped', { feature: lost });
    }

    this.#firstRead = account === null ? Promise.resolve() : this.#queueRead(account);
    this.#firstSettled();
  }

  // A sign-in starts, Google's or a link's: whatever account it brings, the copy mirrors no session until that account is read.
  signInStarts() {
    if (this.#mirrorsSession) this.#keep(this.#copy, false);
  }

  // Once the account the shell settled last has been read, answered or not.
  async settled() {
    const read = this.#firstRead;
    await read;
    if (read !== this.#firstRead) await this.settled();
  }

  // The ask a use would raise now, or null where it goes ahead, from the copy as it stands.
  asksAt(use) { return this.#copy.answers.asksAt(use); }

  // True once the use's feature is on, false where it is not; one ask stands at a time, and aborting `signal` withdraws this use's.
  async ask(use, { signal = null } = {}) {
    await this.settled();
    if (signal?.aborted) return false;

    const ask = this.#copy.answers.asksAt(use);
    if (ask === null) return true;

    const joined = [this.#standing, ...this.#queued].find((entry) => entry?.ask.feature === ask.feature);
    if (joined) return joined.answered;

    let resolve;
    const answered = new Promise((done) => { resolve = done; });
    const entry = { use, ask, answered, resolve };
    signal?.addEventListener('abort', () => this.#withdraw(entry), { once: true });
    this.#queued.push(entry);
    this.#standNext();
    return answered;
  }

  // The person's choice in the standing ask: `turn_on`, `not_now`, `dismissed` or `leave_off`.
  answer(choice) {
    const entry = this.#standing;
    if (entry === null) return;

    const value = entry.ask.answerFor(choice);
    this.#standing = null;
    this.#track('ai_consent_answered', { feature: entry.ask.feature, answer: choice });
    if (value !== null) this.#change(entry.ask.feature, value, 'ask');

    entry.resolve(value === 'on');
    this.#standNext();
  }

  // A switch Settings turned, saved at once.
  set(feature, on) { this.#change(feature, on ? 'on' : 'off', 'settings'); }

  // Once every request of the door queued so far, and every one they queued, has been answered.
  async idle() {
    for (let requests = null; requests !== this.#requests;) {
      requests = this.#requests;
      await requests;
    }
  }

  #standNext() {
    while (this.#standing === null && this.#queued.length > 0) {
      const entry = this.#queued.shift();
      const ask = this.#copy.answers.asksAt(entry.use);
      if (ask === null) {
        entry.resolve(true);
        continue;
      }

      entry.ask = ask;
      this.#standing = entry;
      this.#track('ai_consent_shown', { feature: ask.feature });
    }
    this.#publish();
  }

  #withdraw(entry) {
    if (this.#standing === entry) {
      this.#standing = null;
      entry.resolve(false);
      this.#standNext();
      return;
    }

    const index = this.#queued.indexOf(entry);
    if (index === -1) return;
    this.#queued.splice(index, 1);
    entry.resolve(false);
  }

  #change(feature, value, where) {
    const account = typeof this.#account === 'string' ? this.#account : null;
    const { copy, write, dropped } = this.#copy.answered(feature, value, this.#clock(), account);
    this.#keep(copy);

    this.#track('ai_consent_changed', { feature, to: value, where });
    for (const lost of dropped) this.#track('ai_consent_dropped', { feature: lost });
    if (write !== null) this.#queueWrite(account, write.feature);
  }

  #readAgain() {
    if (typeof this.#account !== 'string' || this.#readWaits) return;
    this.#queueRead(this.#account);
  }

  #queueRead(account) {
    this.#readWaits = true;
    return this.#enqueue('ai-services-read', async () => {
      this.#readWaits = false;
      const held = await this.#door.read();
      if (this.#account !== account) return;

      const { copy, writes, dropped } = this.#copy.merged(account, held);
      this.#keep(copy, true);

      for (const lost of dropped) this.#track('ai_consent_dropped', { feature: lost });
      for (const { feature } of writes) this.#queueWrite(account, feature);
    });
  }

  // A write sends the feature's answer as it stands when its turn comes, and only while it still waits for its account.
  #queueWrite(account, feature) {
    this.#enqueue('ai-services-write', async () => {
      const waits = this.#copy.pending?.account === account && this.#copy.pending.features.includes(feature);
      if (this.#account !== account || !waits) return;

      const written = { feature, answer: this.#copy.answers.answer(feature) };
      const reply = await this.#door.write(written);
      if (this.#account !== account) return;

      this.#keep(this.#copy.adopted(account, written, reply), true);
    });
  }

  #enqueue(operation, work) {
    const done = this.#requests.then(work).catch((error) => this.#failed(operation, error));
    this.#requests = done;
    return done;
  }

  // A lost request and an ended session are quiet, the answer waiting on the device; any other failure is reported.
  #failed(operation, error) {
    if (!(error instanceof AccountDoorFailure)) {
      this.#report(operation, { failure_kind: 'defect' }, error?.stack ?? '');
      return;
    }

    switch (error.kind) {
      case 'lost':
        return;
      case 'refused':
        if (error.status !== 401) this.#report(operation, { failure_kind: 'refused', status: String(error.status) });
        return;
      case 'unreadable':
        this.#report(operation, { failure_kind: 'unreadable' });
        return;
      default:
        throw new RangeError(`no door failure is ${error.kind}`);
    }
  }

  // The copy as the browser's storage keeps it, and whether it mirrors the session's account: once a read of it has landed.
  #restore() {
    this.#copy = DeviceCopy.empty();
    this.#mirrorsSession = false;

    let held;
    try {
      held = this.#storage.getItem(KEY);
    } catch {
      return;
    }
    if (held === null) return;

    try {
      const json = JSON.parse(held);
      this.#copy = new StoredCopyIn(json).copy;
      this.#mirrorsSession = json.mirrorsSession === true;
    } catch {
      this.#report('ai-services-storage', { failure_kind: 'unreadable' });
    }
  }

  // The copy kept and drawn; a browser that withholds its storage keeps it in the page alone.
  #keep(copy, mirrorsSession = this.#mirrorsSession) {
    this.#copy = copy;
    this.#mirrorsSession = mirrorsSession;
    try {
      this.#storage.setItem(KEY, JSON.stringify({ ...new StoredCopyOut(copy), mirrorsSession }));
    } catch (error) {
      if (error?.name !== 'SecurityError') this.#report('ai-services-storage', { failure_kind: 'write' });
    }
    this.#publish();
  }

  #drawn() { return Object.freeze({ answers: this.#copy.answers, asking: this.#standing?.ask ?? null }); }

  #publish() {
    this.#snapshot = this.#drawn();
    for (const listener of this.#listeners) listener();
  }
}

// The page's one store for an API base: the shell's sign-in, its dialog and Settings, and every product's use meet in it.
const pages = new Map();
export function pageAiServices(base) {
  if (!pages.has(base)) pages.set(base, new AiServices({ door: new HttpAccountDoor({ base }) }));
  return pages.get(base);
}
