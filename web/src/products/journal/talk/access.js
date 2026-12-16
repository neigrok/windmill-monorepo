// Who may talk (journal-talk.md §4): the check a press of Talk runs before the microphone opens, the refusal it answers, and Talk's
// telemetry. It reads the account's Windmill One from the backend and the allowance from the AI service, together, and stops at
// the first row that holds. The browser's own answers on the microphone come after, from the capture (capture.js).

import { API_BASE } from '../../../shell/apiBase.js';
import { readSubscription } from '../../../shell/billing/subscription.js';
import { track } from '../../../telemetry/beacon.js';
import { captureError } from '../../../telemetry/sentry.js';
import { TalkStanding } from './standing.js';

// Talk's use of the AI service (§3).
export const TALK_USE = Object.freeze({ use: 'journal.talk', version: 1, label: 'talk' });

// Why Talk cannot start, or why the service ended a take: one row of §4, said in the room's band in one sentence (R-12). The
// browser's own rows follow the account's: its microphone blocked, none found, one in use, a press it still needs, or no way to
// capture at all.
export class TalkRefusal {
  static reasons = new Set(['signedOut', 'offline', 'updateRequired', 'noWindmillOne', 'notFunded', 'allowanceUsed', 'microphone',
    'noMicrophone', 'microphoneInUse', 'needsPress', 'unsupported', 'anotherRequest', 'busy', 'off', 'defect']);

  // The codes a refusal's event and report name: the AI service's, the pass door's, the AI client's own, and the browser's
  // `upgrade_refused` for a live door's upgrade refused twice, whose status no browser can read (§10).
  static codes = new Set(['busy', 'rate_limited', 'paused', 'funding_required', 'subject_exhausted', 'concurrency_exhausted',
    'accounting_unavailable', 'provider_unavailable', 'provider_failed', 'invalid_request', 'conflict', 'too_large', 'idle', 'went_away',
    'session_limit', 'restarting', 'pass_missing', 'pass_signature', 'pass_audience', 'pass_malformed', 'pass_expired',
    'client-update-required', 'unauthenticated', 'invalid_installation', 'device_bound', 'unavailable', 'anonymous_ai_unavailable',
    'not-found', 'invalid-answer', 'offline', 'upgrade_refused']);

  // `returnsAt`, for an allowance used, is when the budget it names returns (AI service §6.3 `budgetResetsAt`), or null.
  constructor(reason, { returnsAt = null } = {}) {
    if (!TalkRefusal.reasons.has(reason)) throw new RangeError(`no row of §4 is ${reason}`);
    this.reason = reason;
    this.returnsAt = returnsAt;
    Object.freeze(this);
  }

  // A code as telemetry names it: one of `codes`, or `other` for a code the client does not know, never itself.
  static label(code) { return TalkRefusal.codes.has(code) ? code : 'other'; }

  // A take refused after it opened: the live door's first `failed` (§5.1), or its code ending a session (§5.4).
  static firstFailure(code, allowance) {
    switch (code) {
      case 'funding_required': return new TalkRefusal('notFunded');
      case 'subject_exhausted': return new TalkRefusal('allowanceUsed', { returnsAt: allowance?.budgetResetsAt ?? null });
      case 'concurrency_exhausted': return new TalkRefusal('anotherRequest');
      case 'busy': case 'rate_limited': case 'accounting_unavailable': case 'upgrade_refused': return new TalkRefusal('busy');
      case 'provider_unavailable': case 'paused': case 'restarting': return new TalkRefusal('off');
      default: return new TalkRefusal('defect');
    }
  }

  // A refusal of the pass door as §4's rows read it: this build retired, a session refused, or no AI for Talk; null for a code its
  // rows read another way. The check and a take the door refused read it alike.
  static passDoor(code) {
    switch (code) {
      case 'client-update-required': return new TalkRefusal('updateRequired');
      case 'unauthenticated': case 'invalid_installation': return new TalkRefusal('signedOut');
      case 'not-found': case 'unavailable': case 'anonymous_ai_unavailable': return new TalkRefusal('off');
      default: return null;
    }
  }

  // The row of the code a take ended with, with the allowance that came with it; null for a cut a band tells by its code (`idle`,
  // `went_away`, `session_limit`) and for a code the client does not know.
  static endCode(code, allowance) {
    if (['idle', 'went_away', 'session_limit'].includes(code)) return null;
    if (code === 'offline') return new TalkRefusal('offline');
    if (!TalkRefusal.codes.has(code)) return null;
    return TalkRefusal.passDoor(code) ?? TalkRefusal.firstFailure(code, allowance);
  }
}

// Talk's telemetry: events through the first-party intake and failures to Sentry under static names, with allowlisted labels only
// (INV-4), and how many failures have been filed under each operation, so a defect its read has already reported is not reported again.
export class TalkTelemetry {
  constructor({ event = track, report = (operation, tags) => captureError('journal', operation, '', '/journal', tags) } = {}) {
    this.send = event;
    this.report = report;
    this.filed = new Map();
  }

  event(name, properties = {}) {
    try { this.send(name, properties); } catch { /* Telemetry never interrupts Talk. */ }
  }

  failure(operation, kind, properties = {}) {
    this.filed.set(operation, (this.filed.get(operation) ?? 0) + 1);
    try { this.report(operation, { room: 'journal', ...(kind ? { failure_kind: kind } : {}), ...properties }); } catch { /* As above. */ }
  }

  // The AI client's reports, under its own operations, with what failed and never the error it caught.
  get ai() { return { failure: (operation, _error, kind) => this.failure(operation, kind ?? null) }; }

  // One `journal_talk_refused`: the row, when it came, the code that made it hold, bounded, and whether the press opened quick, its
  // microphone open from the touch, or slow (D-7).
  refused(refusal, phase, { code = null, quick = false } = {}) {
    this.event('journal_talk_refused', { reason: refusal.reason, phase, ...(code ? { code: TalkRefusal.label(code) } : {}),
      open: quick ? 'quick' : 'slow' });
  }
}

// The row that held, the code its event names, and what Talk files for it unless the read it came from has already filed in this press.
// A report names the door that failed by a label Sentry keeps: `pass`, `allowance` or `subscription`.
class Held {
  static ai = ['ai-pass', 'ai-call'];

  constructor(reason, { code = null, refusal = new TalkRefusal(reason), report = null } = {}) {
    this.refusal = refusal;
    this.code = code;
    this.report = report;
  }

  // An AI read that failed, as Busy, Talk is off and A defect read it: a door too busy, or one the client could not read while the
  // backend answered, is busy; the pass door with no AI for Talk, off; anything else, a defect.
  static failed(failure) {
    const door = failure.source === 'pass' ? 'pass' : 'allowance';
    const code = failure.code;
    if (['busy', 'rate_limited', 'accounting_unavailable'].includes(code)) return new Held('busy', { code });
    if (code === 'answer-timeout') return new Held('busy');
    if (code === null) return new Held('busy', { report: { kind: 'transport', properties: { door }, filedUnder: Held.ai } });
    if (failure.source === 'pass' && TalkRefusal.passDoor(code)?.reason === 'off') return new Held('off', { code });
    return new Held('defect', { code, report: { kind: 'refusal', properties: { door, code: TalkRefusal.label(code) }, filedUnder: Held.ai } });
  }

  // A subscription the backend did not answer as one, beside no allowance read with transcription true (Standing unknown): its 429 or
  // 5xx is busy, and anything else a defect.
  static unread(failure) {
    if (failure.status === 429 || failure.status >= 500) return new Held('busy');
    const properties = { door: 'subscription', ...(failure.status ? { status: String(failure.status) } : {}) };
    return new Held('defect', { report: { kind: failure.kind === 'unreadable' ? 'decode' : 'http', properties, filedUnder: ['subscription_read'] } });
  }

  // An allowance read whole whose code no row names (A defect).
  static unnamed(code) {
    return new Held('defect', { code, report: { kind: 'refusal', properties: { door: 'allowance', code: TalkRefusal.label(code) }, filedUnder: Held.ai } });
  }
}

// The backend's `GET /v1/subscription` as Talk reads it, with its cookie and a deadline: the subscription, or how the read failed —
// `offline` with no answer, `timedOut`, `signedOut` for a 401, `refused` with its status, or `unreadable`. A failure no one expects
// is reported under `subscription_read`.
export async function fetchSubscription({ fetch = globalThis.fetch.bind(globalThis), base = API_BASE, timers = globalThis, wait = 10_000, report } = {}) {
  const controller = new AbortController();
  const timer = timers.setTimeout(() => controller.abort(), wait);
  try {
    let response;
    try { response = await fetch(`${base}/v1/subscription`, { credentials: 'include', cache: 'no-store', signal: controller.signal }); }
    catch { return { failure: { kind: controller.signal.aborted ? 'timedOut' : 'offline', status: null } }; }
    if (response.status === 401) return { failure: { kind: 'signedOut', status: 401 } };
    if (!response.ok) {
      if (response.status >= 500 && response.status !== 503) report?.('http', response.status);
      return { failure: { kind: 'refused', status: response.status } };
    }
    const subscription = readSubscription(await response.json().catch(() => null));
    if (subscription !== null) return { answer: subscription };
    report?.('decode', response.status);
    return { failure: { kind: 'unreadable', status: response.status } };
  } finally { timers.clearTimeout(timer); }
}

// The browser's word on the microphone (§7): `granted`, `denied` or `prompt` as `navigator.permissions` last answered it, and kept as it
// changes; null where the browser does not answer, so no press opens quick there.
export class MicrophonePermission {
  constructor({ permissions = globalThis.navigator?.permissions } = {}) {
    this.permissions = permissions;
    this.state = null;
    this.read();
  }

  async read() {
    try {
      const status = await this.permissions.query({ name: 'microphone' });
      this.state = status.state;
      status.onchange = () => { this.state = status.state; };
    } catch { this.state = null; }
    return this.state;
  }
}

// The check a press runs (§4): who is signed in, the connection, Windmill One and the allowance read together, and the microphone's
// standing where the browser tells it. Nil when a take may open, else the first row that holds. A press made while another's check
// runs waits for that check's answer: one set of reads, one event, which names how the first press opened. What both reads found for
// the account is kept as its standing, which decides whether its next press opens quick (D-7). A check no press waits on any longer
// stops at its next step and tells, keeps and reads nothing more. Whether the person has turned Talk on is asked of the page's
// answers (`aiServices`, platform/ai-services) after the check, and a quick open needs it too.
export class TalkAccess {
  // `session()` answers who is signed in and whether the server refused that session, or null signed out; `permission` the browser's
  // word on the microphone; `standing` where this browser keeps the last check's standing; `aiServices` the page's answers to whether
  // Talk may use its AI service.
  constructor({ session, client, telemetry, aiServices,
    subscription = () => fetchSubscription({ report: (kind, status) => telemetry.failure('subscription_read', kind, { status: String(status) }) }),
    permission = new MicrophonePermission(), standing = new TalkStanding(), connected = () => globalThis.navigator?.onLine !== false,
    timers = globalThis, wait = 10_000 }) {
    Object.assign(this, { session, client, telemetry, aiServices, subscription, permission, standing, connected, timers, wait });
    this.seen = session()?.account ?? null;
    this.running = null;
  }

  // Whether a press now opens quick (D-7): Talk turned on, signed in with a session the server takes, the browser's microphone granted
  // already, this browser's last check for the account found Talk funded, and a connection. Any other press opens slow.
  opensQuick() {
    if (this.talkIsOff()) return false;
    const session = this.session();
    if (session === null || session.paused || !this.connected() || this.permission.state !== 'granted') return false;
    return this.standing.opensQuick(session.account);
  }

  // Whether the person has not turned Talk on (D-7): a press that passed its check then opens no take, and asks them to.
  talkIsOff() { return this.aiServices.asksAt('press-talk') !== null; }

  // The shell's ask to turn Talk on: true once it is on.
  turnOn() { return this.aiServices.ask('press-talk'); }

  // A press's check, quick or slow, which waits on it while `current()` holds. A press after every press of the running check has
  // gone starts its own.
  check({ quick = false, current = () => true } = {}) {
    if (this.running?.waited()) {
      this.running.presses.push(current);
      return this.running.answer;
    }
    const presses = [current];
    const running = { presses, waited: () => presses.some((waits) => waits()) };
    this.running = running;
    running.answer = this.decide(quick, running.waited).finally(() => { if (this.running === running) this.running = null; });
    return running.answer;
  }

  // Answers that the account changed while the reads were in flight start the check over once; a second time it is busy. A read
  // that found the account signed out keeps no standing.
  async decide(quick, waited) {
    for (let attempt = 0; attempt < 2; attempt++) {
      if (!waited()) return null;
      const session = this.session();
      if ((session?.account ?? null) !== this.seen) {
        this.seen = session?.account ?? null;
        this.client.clearPass();
      }
      // A pass kept from an earlier press states the plan the account held then: each press reads its allowance under a new one.
      this.client.forgetPass();
      if (session === null || session.paused) return this.refuse(new Held('signedOut'), quick);
      if (!this.connected()) return this.refuse(new Held('offline'), quick);
      const filed = new Map(this.telemetry.filed);
      const [subscription, allowance, microphone] = await Promise.all([this.subscription(), this.allowance(), this.permission.read()]);
      if (!waited()) return null;
      if (this.session()?.account !== session.account) continue;
      const read = allowance.answer;
      const funded = read !== undefined && read.transcription && read.code !== 'subject_exhausted';
      const passDoor = allowance.failure?.source === 'pass' ? TalkRefusal.passDoor(allowance.failure.code) : null;
      const signedOut = subscription.failure?.kind === 'signedOut' || passDoor?.reason === 'signedOut';
      if (!signedOut) this.standing.keep(session.account, subscription.answer?.windmillOne === true && funded);
      const held = this.held(subscription, allowance, microphone);
      if (held === null) return null;
      const report = held.report;
      if (report !== null && report.filedUnder.every((operation) => this.telemetry.filed.get(operation) === filed.get(operation))) {
        this.telemetry.failure('journal-talk-access', report.kind, report.properties);
      }
      return this.refuse(held, quick);
    }
    return waited() ? this.refuse(new Held('busy'), quick) : null;
  }

  // The allowance under Talk's use, its pass fetched first, given up once `wait` has passed.
  async allowance() {
    let timer;
    const late = new Promise((resolve) => {
      timer = this.timers.setTimeout(() => resolve({ failure: { source: 'transport', code: 'answer-timeout' } }), this.wait);
    });
    try {
      const read = await Promise.race([this.client.allowance(TALK_USE), late]);
      if (read.failure) return read;
      return { answer: { transcription: read.capabilities.transcription === true, code: read.code, returnsAt: read.budgetResetsAt ?? null } };
    } finally { this.timers.clearTimeout(timer); }
  }

  // §4's rows over what both reads answered, in order, with the connection and the microphone as they stand: the first that holds.
  held(subscription, allowance, microphone) {
    const windmillOne = subscription.answer?.windmillOne;
    const read = allowance.answer ?? null;
    const failure = allowance.failure ?? null;
    const unread = subscription.failure ?? null;
    const passRow = failure?.source === 'pass' && failure.code ? TalkRefusal.passDoor(failure.code) : null;
    if (unread?.kind === 'offline' || unread?.kind === 'timedOut' || !this.connected()) return new Held('offline');
    if (passRow?.reason === 'updateRequired') return new Held('updateRequired', { code: failure.code });
    if (unread?.kind === 'signedOut') return new Held('signedOut');
    if (passRow?.reason === 'signedOut') return new Held('signedOut', { code: failure.code });
    if (windmillOne === false) return new Held('noWindmillOne');
    if (windmillOne === true && read?.transcription === false) return new Held('notFunded');
    // Windmill One unknown and no funded allowance read: no row below may promise a date or point to the browser's settings.
    if (unread !== null && read?.transcription !== true) return failure !== null ? Held.failed(failure) : Held.unread(unread);
    if (read?.code === 'subject_exhausted') {
      return new Held('allowanceUsed', { code: read.code, refusal: new TalkRefusal('allowanceUsed', { returnsAt: read.returnsAt }) });
    }
    if (read?.code === 'concurrency_exhausted') return new Held('anotherRequest', { code: read.code });
    if (failure !== null) return Held.failed(failure);
    if (read !== null && read.code !== 'ok') return Held.unnamed(read.code);
    if (microphone === 'denied') return new Held('microphone');
    return null;
  }

  refuse(held, quick) {
    this.telemetry.refused(held.refusal, 'before', { code: held.code, quick });
    return held.refusal;
  }
}
