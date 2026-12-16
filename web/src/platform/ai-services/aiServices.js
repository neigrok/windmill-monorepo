import { track as beaconTrack } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';
import { AiServiceAnswers, DeviceCopy } from './answers.js';

// The device copy's one name in the browser's storage. It outlives every sign-in, sign-out and account change: no product's
// `forgetDevice` takes it.
const KEY = 'windmill:ai-services';

// A request of the account's door that brought no answers: `lost` where no answer came in time, `refused` with the status of
// any answer but 200, `unreadable` for a 200 that holds no answers.
export class AccountDoorFailure extends Error {
  constructor(kind, status = null) {
    super(`the ai-services door ${kind}`);
    this.name = 'AccountDoorFailure';
    this.kind = kind;
    this.status = status;
  }
}

// The account's answers over HTTP, session-authenticated as `/v1/me` is: `read()` what the account holds, and `write(write)` a
// person's answer, which the account answers with what it then holds. Each request is given up after `waitMs`.
export class HttpAccountDoor {
  constructor({ base = '', fetch = (...request) => globalThis.fetch(...request), timers = globalThis, waitMs = 10_000 } = {}) {
    Object.assign(this, { base, fetch, timers, waitMs });
  }

  read() { return this.request('GET', '/v1/me/ai-services', null); }

  write({ feature, answer }) { return this.request('PUT', `/v1/me/ai-services/${feature}`, answer.toJSON()); }

  async request(method, path, body) {
    const controller = new AbortController();
    const timer = this.timers.setTimeout(() => controller.abort(), this.waitMs);
    const sent = body === null ? {} : { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
    try {
      let response;
      try { response = await this.fetch(`${this.base}${path}`, { method, credentials: 'include', cache: 'no-store', signal: controller.signal, ...sent }); }
      catch { throw new AccountDoorFailure('lost'); }

      if (response.status !== 200) throw new AccountDoorFailure('refused', response.status);

      try { return AiServiceAnswers.fromJSON(await response.json()); }
      catch { throw new AccountDoorFailure(controller.signal.aborted ? 'lost' : 'unreadable', 200); }
    } finally {
      this.timers.clearTimeout(timer);
    }
  }
}

// The browser's storage, looked up at each use: a page that withholds it keeps the answers in memory alone.
const browserStorage = {
  getItem: (key) => globalThis.localStorage.getItem(key),
  setItem: (key, value) => globalThis.localStorage.setItem(key, value),
};

// The page's answers to whether Coach, Talk and Echoes may use an AI service (answers.js): the device's copy in the browser's
// storage, kept in step with the account's door while an account is signed in, the one ask standing for the shell's dialog,
// and the `ai_consent_*` events. A use asks through it; Settings turns its switches through it. `events` is the window, whose
// focus and return online read the account again, and whose `storage` brings another tab's answers.
export class AiServices {
  constructor({ door, storage = browserStorage, events = globalThis.window, clock = () => Date.now(), track = beaconTrack,
    report = (operation, tags, stack = '') => captureError('ai-services', operation, stack, '/ai-services', tags) }) {
    Object.assign(this, { door, storage, clock, track, report });
    this.copy = this.stored();
    // The account the shell settled, null signed out; undefined until it has settled once.
    this.account = undefined;
    // The first read of the account settled last, answered or not; the first settle answers the one made before it.
    this.firstRead = new Promise((resolve) => { this.firstSettled = resolve; });
    this.asking = null;
    this.queue = Promise.resolve();
    this.listeners = new Set();
    this.snapshot = this.drawn();
    events?.addEventListener?.('focus', () => this.readAgain());
    events?.addEventListener?.('online', () => this.readAgain());
    events?.addEventListener?.('storage', (event) => {
      if (event.key !== KEY) return;
      this.copy = this.stored();
      this.publish();
    });
  }

  subscribe = (listener) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = () => this.snapshot;

  // Who the browser is signed in as, an account's id or null, as the shell settles it. An account that arrives is read and
  // merged with the device's copy, and every ask waits for that first read, answered or not; signed out, the device's copy
  // answers at once.
  signedInAs(account) {
    if (account === this.account) return;
    this.account = account;
    this.publish();

    this.firstRead = account === null ? Promise.resolve() : this.enqueue('ai-services-read', () => this.read(account));
    this.firstSettled();
  }

  // Once the account the shell settled last has been read, whoever it is by then.
  async settled() {
    const read = this.firstRead;
    await read;
    if (read !== this.firstRead) await this.settled();
  }

  // The ask a use would raise now, or null where it goes ahead, from the copy as it stands.
  asksAt(use) { return this.copy.answers.asksAt(use); }

  // A use that may need an AI service, asked first where its feature is not on: true once the feature is on, false where the
  // person put it off or left it off. A second use of the feature being asked waits for the same answer; another feature's
  // use is put off while an ask stands. A use that leaves before the answer, as the journal does when the person leaves it,
  // aborts `signal`: its ask is taken down, answered nothing, and the use hears false.
  async ask(use, { signal = null } = {}) {
    await this.settled();
    if (signal?.aborted) return false;
    const ask = this.copy.answers.asksAt(use);
    if (ask === null) return true;
    if (this.asking !== null) return this.asking.ask.feature === ask.feature ? this.asking.answered : false;

    let resolve;
    const answered = new Promise((done) => { resolve = done; });
    const asking = { ask, answered, resolve };
    this.asking = asking;
    signal?.addEventListener('abort', () => {
      if (this.asking !== asking) return;
      this.asking = null;
      this.publish();
      resolve(false);
    }, { once: true });
    this.track('ai_consent_shown', { feature: ask.feature });
    this.publish();
    return answered;
  }

  // The person's choice in the standing ask, as its dialog closes: `turn_on`, `not_now`, `dismissed` or `leave_off`.
  answer(choice) {
    const asking = this.asking;
    if (asking === null) return;
    const value = asking.ask.answerFor(choice);
    this.asking = null;
    this.track('ai_consent_answered', { feature: asking.ask.feature, answer: choice });

    if (value === null) this.publish();
    else this.change(asking.ask.feature, value, 'ask');
    asking.resolve(value === 'on');
  }

  // A switch Settings turned, saved at once.
  set(feature, on) { this.change(feature, on ? 'on' : 'off', 'settings'); }

  change(feature, value, where) {
    const account = typeof this.account === 'string' ? this.account : null;
    const { copy, write } = this.copy.answered(feature, value, this.clock(), account);
    this.keep(copy);
    this.track('ai_consent_changed', { feature, to: value, where });
    if (write !== null) this.enqueue('ai-services-write', () => this.write(account, write));
  }

  readAgain() {
    const account = this.account;
    if (typeof account === 'string') this.enqueue('ai-services-read', () => this.read(account));
  }

  // The account's answers merged into the device's copy, and what the merge took from the device written to the account. An
  // answer read or written for an account that has left is dropped: the account that came reads its own.
  async read(account) {
    const held = await this.door.read();
    if (this.account !== account) return;

    const { copy, writes } = this.copy.merged(account, held);
    this.keep(copy);

    for (const write of writes) this.enqueue('ai-services-write', () => this.write(account, write));
  }

  async write(account, write) {
    const reply = await this.door.write(write);
    if (this.account !== account) return;

    this.keep(this.copy.adopted(account, write, reply));
  }

  // One request of the door at a time, each on the copy as the last one left it, its failure told under `operation`.
  enqueue(operation, work) {
    const done = this.queue.then(work).catch((error) => this.failed(operation, error));
    this.queue = done;
    return done;
  }

  // A door that brought no answer in time, or a session that has ended, is quiet: the answer waits on the device and the next
  // read sends it. Any other refusal, an answer that holds no answers and a defect are reported under the door's operation.
  failed(operation, error) {
    if (!(error instanceof AccountDoorFailure)) {
      this.report(operation, { failure_kind: 'defect' }, error?.stack ?? '');
      return;
    }
    switch (error.kind) {
      case 'lost': return;
      case 'refused':
        if (error.status !== 401) this.report(operation, { failure_kind: 'refused', status: String(error.status) });
        return;
      case 'unreadable':
        this.report(operation, { failure_kind: 'unreadable' });
        return;
      default: throw new RangeError(`no door failure is ${error.kind}`);
    }
  }

  // The copy the browser keeps, or an empty one where it keeps none or withholds its storage. A kept copy that is no copy is
  // reported and starts again unasked.
  stored() {
    let held;
    try { held = this.storage.getItem(KEY); }
    catch { return DeviceCopy.empty(); }
    if (held === null) return DeviceCopy.empty();

    try { return DeviceCopy.fromJSON(JSON.parse(held)); }
    catch {
      this.report('ai-services-storage', { failure_kind: 'unreadable' });
      return DeviceCopy.empty();
    }
  }

  // The copy as it now stands, kept in the browser's storage and drawn. A browser that withholds its storage keeps it in the
  // page alone; any other failure to keep it is reported.
  keep(copy) {
    this.copy = copy;
    try { this.storage.setItem(KEY, JSON.stringify(copy.toJSON())); }
    catch (error) { if (error?.name !== 'SecurityError') this.report('ai-services-storage', { failure_kind: 'write' }); }
    this.publish();
  }

  drawn() { return Object.freeze({ answers: this.copy.answers, asking: this.asking?.ask ?? null }); }

  publish() {
    this.snapshot = this.drawn();
    for (const listener of this.listeners) listener();
  }
}

// The page's one store for an API base: the shell's sign-in, its dialog and Settings, and every product's use meet in it.
const pages = new Map();
export function aiServicesOf(base) {
  if (!pages.has(base)) pages.set(base, new AiServices({ door: new HttpAccountDoor({ base }) }));
  return pages.get(base);
}
