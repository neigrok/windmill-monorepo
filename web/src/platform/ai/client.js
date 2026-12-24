import { waitFor } from '../agent/runtime.js';
import { validateEvent, validateAllowance, validateRefusal, validatePassRefusal, PassRefusal, TransportFailure } from './wire.js';
import { AiLiveConnection, LiveEnd } from './live.js';
import { captureError } from '../../telemetry/sentry.js';

const TRANSIENT = new Set(['busy', 'paused', 'rate_limited', 'concurrency_exhausted', 'accounting_unavailable', 'provider_unavailable']);
const DEFECTS = new Set(['invalid_request', 'too_large', 'provider_rejected', 'funding_required', 'conflict', 'call_unknown', 'invalid-answer', 'untrusted-origin', 'unsupported-media-type']);
// What the allowance or a shared pool answers once it is spent. A pass states the plan the account held as it was signed, so one
// that met such an answer is not asked under again: the next request states the plan the account holds then.
const SPENT = new Set(['subject_exhausted', 'free_month_exhausted', 'free_day_exhausted']);
const uncertain = new Set(['busy', 'accounting_unavailable']);
const AFTER_LOSS = new Set(['rate_limited', 'busy', 'accounting_unavailable']);
const CALL_ID = /^[A-Za-z0-9_-]{22,64}$/;
// What the result door's refusals say of a live session: still open, its result gone, or a session it does not know.
const LIVE_STATES = { conflict: 'open', result_gone: 'gone', call_unknown: 'unknown' };

async function untilStopped(signal, operation) {
  if (!signal) return await operation();
  if (signal.aborted) throw new TransportFailure('stopped');
  let stop;
  const stopped = new Promise((resolve, reject) => {
    stop = () => reject(new TransportFailure('stopped'));
    signal.addEventListener('abort', stop, { once: true });
  });
  try {
    return await Promise.race([stopped, Promise.resolve().then(() => {
      if (signal.aborted) throw new TransportFailure('stopped');
      return operation();
    })]);
  } finally { signal.removeEventListener('abort', stop); }
}

export class AiClient {
  constructor({ transport, telemetry, now = () => performance.now(), wait = waitFor, connected = () => globalThis.navigator?.onLine !== false, client = 'web', timers = globalThis }) {
    Object.assign(this, { transport, now, wait, connected, client, timers });
    // A failure carries the error that raised it, where there is one, for the reporter to scrub and keep, and for a live session what failed.
    this.telemetry = { failure: (operation, error, kind) => {
      try {
        if (telemetry) telemetry.failure(operation, error, kind);
        else captureError('ai', operation, '', '/coach', kind ? { failure_kind: kind } : {});
      } catch { /* Reporting cannot interrupt the call. */ }
    } };
    this.generation = 0;
    this.pass = null;
    this.passTask = null;
    this.uploads = new Set();
    this.connections = new Set();
  }

  // The seat changed: no pass, upload or live session of the seat before outlives it.
  clearPass() {
    this.generation++; this.pass = null; this.passTask = null; this.uploads.clear();
    for (const connection of this.connections) connection.close();
    this.connections.clear();
  }

  // A pass kept from before states the plan the seat held then: the next ask fetches a new one, and nothing under way is fenced.
  forgetPass() { this.pass = null; this.passTask = null; }

  // `asking` says the pass is for a question not yet sent, the one request a signed-out seat's installation is issued for.
  async credential(use, version, generation, force = false, signal, asking = false) {
    if (generation !== this.generation) throw new TransportFailure('seat-changed');
    if (signal?.aborted) throw new TransportFailure('stopped');
    if (!force && this.pass?.use === use && this.pass?.version === version && this.pass.until - this.now() >= 60_000) return this.pass.value;
    const key = `${generation}:${use}:${version}:${asking}`;
    if (!force && this.passTask?.key === key && this.passTask.signal === signal) return this.passTask.promise;
    const promise = (async () => {
      let response;
      try { response = await this.transport.pass({ client: this.client, use, version }, { signal, asking }); }
      catch (error) {
        if (generation !== this.generation) throw new TransportFailure('seat-changed');
        if (signal?.aborted || error?.code === 'stopped') throw new TransportFailure('stopped');
        if (error instanceof TransportFailure && ['offline', 'lost'].includes(error.code))
          return { failure: { source: 'transport', code: null, admission: 'none', allowance: null } };
        if (error instanceof PassRefusal) return { failure: { source: 'pass', code: error.code, admission: 'none', allowance: null } };
        this.telemetry.failure('ai-pass', error);
        return { failure: { source: 'pass', code: null, admission: 'none', allowance: null } };
      }
      if (generation !== this.generation) throw new TransportFailure('seat-changed');
      if (signal?.aborted) throw new TransportFailure('stopped');
      if (response.status !== 200) {
        if (response.status === 404) return { failure: { source: 'pass', code: 'anonymous_ai_unavailable', admission: 'none', allowance: null } };
        // The door answered, so this is no lost connection: a body that is no refusal it knows says only that it did not answer.
        try { validatePassRefusal(response.body, response.status); }
        catch { return { failure: { source: 'pass', code: null, admission: 'none', allowance: null } }; }
        const code = response.body.code;
        if (DEFECTS.has(code)) this.telemetry.failure('ai-pass');
        return { failure: { source: 'pass', code, admission: 'none', allowance: null } };
      }
      if (typeof response.body?.pass !== 'string' || !response.body.pass || !Number.isSafeInteger(response.body.expiresIn) || response.body.expiresIn <= 0) {
        this.telemetry.failure('ai-pass');
        return { failure: { source: 'pass', code: 'invalid-answer', admission: 'none', allowance: null } };
      }
      this.pass = { value: response.body.pass, until: this.now() + response.body.expiresIn, use, version };
      return this.pass.value;
    })();
    this.passTask = { key, promise, signal };
    try { return await promise; }
    finally { if (this.passTask?.promise === promise) this.passTask = null; }
  }

  text(options) { return this.operation({ ...options, recover: false }); }
  result(options) { return this.operation({ ...options, recover: true }); }

  async allowance({ use, version }) {
    const generation = this.generation;
    try {
      let refreshed = false;
      while (true) {
        const pass = await this.credential(use, version, generation, refreshed);
        if (pass.failure) return pass;
        const response = await this.transport.request({ method: 'GET', path: '/v1/allowance', pass });
        if (generation !== this.generation) return { failure: { source: 'pass', code: null, admission: 'none', allowance: null } };
        if (response.status === 200) {
          validateAllowance(response.body);
          if (SPENT.has(response.body.code)) this.forgetPass();
          return response.body;
        }
        validateRefusal(response.body, response.status);
        if (response.body?.code === 'pass_expired' && !refreshed) { refreshed = true; continue; }
        return this.failure('text', response.body?.code ?? 'invalid-answer', 'none', response.body?.allowance ?? null);
      }
    } catch (error) {
      if (error instanceof TransportFailure && error.code === 'seat-changed')
        return { failure: { source: 'pass', code: null, admission: 'none', allowance: null } };
      return this.failure(error instanceof TransportFailure && error.code !== 'invalid-answer' ? 'transport' : 'wire', error instanceof TransportFailure && ['offline', 'lost'].includes(error.code) ? null : 'invalid-answer', 'none');
    }
  }

  // A live session of transcription under a use (AI service §6.6), opened under `callId` with the pass as its subprotocol: `started` with its
  // connection, the door's first `failed`, a refusal before the door was reached (`refused`), a door never opened (`lost`), or one that
  // opened and was lost before its first message (`dropped`). A browser cannot read why an upgrade failed, so a failed one is tried once more
  // under a new pass (journal-talk.md §4), and a second is reported as `upgrade`, as the iPhone reports its second 401. `signal` and a
  // seat change cancel it, and cancel nothing once it has opened.
  async openLive({ callId, use, version, label, liveness, signal }) {
    if (!CALL_ID.test(callId)) return { kind: 'refused', failure: this.liveDefect('invalid_request') };
    for (const connection of this.connections) if (connection.finished) this.connections.delete(connection);
    const generation = this.generation;
    const cancelled = { kind: 'lost', loss: 'cancelled' };
    for (let attempt = 0; ; attempt++) {
      let pass;
      try { pass = await this.credential(use, version, generation, attempt > 0, signal); }
      catch { return cancelled; }
      if (pass.failure) return pass.failure.source === 'transport' ? { kind: 'lost', loss: 'offline' } : { kind: 'refused', failure: pass.failure };
      let socket;
      try { socket = await this.transport.live(`/v1/calls/${callId}/transcription?label=${encodeURIComponent(label)}`, pass, { signal }); }
      catch (error) {
        if (generation !== this.generation || error?.code === 'stopped') return cancelled;
        if (error?.code === 'offline') return { kind: 'lost', loss: 'offline' };
        if (error?.code === 'refused' && attempt === 0) continue;
        if (error?.code === 'refused') {
          this.telemetry.failure('ai-live', undefined, 'upgrade');
          return { kind: 'lost', loss: 'refused' };
        }
        return { kind: 'refused', failure: this.liveDefect('invalid-answer') };
      }
      if (generation !== this.generation || signal?.aborted) {
        socket.close();
        return cancelled;
      }
      const connection = new AiLiveConnection({ socket, callId, liveness, now: this.now, timers: this.timers,
        report: (kind) => this.telemetry.failure('ai-live', undefined, kind) });
      this.connections.add(connection);
      const stop = () => connection.close();
      signal?.addEventListener('abort', stop, { once: true });
      const opening = await connection.opening;
      signal?.removeEventListener('abort', stop);
      if (opening.kind !== 'started') this.connections.delete(connection);
      if (generation !== this.generation || (opening.kind === 'dropped' && opening.loss === 'cancelled')) return cancelled;
      return opening;
    }
  }

  // A live session's result (§6.6): its last message once settled, or what the result door's refusal says of it, `open`, `gone` or `unknown`.
  // A read that failed any other way is `unread`, a defect among them reported.
  async liveResult({ callId, use, version }) {
    if (!CALL_ID.test(callId)) {
      this.telemetry.failure('ai-call', undefined, 'wire');
      return { kind: 'unread' };
    }
    const generation = this.generation;
    let refreshed = false;
    try {
      while (true) {
        const pass = await this.credential(use, version, generation, refreshed);
        if (pass.failure) return { kind: 'unread' };
        const response = await this.transport.request({ method: 'GET', path: `/v1/calls/${callId}/result`, pass });
        if (generation !== this.generation) return { kind: 'unread' };
        if (response.status === 200) {
          let end;
          try { end = new LiveEnd(response.body); }
          catch (error) {
            this.telemetry.failure('ai-call', error, 'wire');
            return { kind: 'unread' };
          }
          if (!end.isKnown(new Set([...LiveEnd.failures, ...LiveEnd.refusals]))) this.telemetry.failure('ai-call', undefined, 'code');
          return { kind: 'answered', end };
        }
        validateRefusal(response.body, response.status);
        const code = response.body.code;
        if (code === 'pass_expired' && !refreshed) { refreshed = true; continue; }
        if (Object.hasOwn(LIVE_STATES, code)) return { kind: LIVE_STATES[code] };
        if (DEFECTS.has(code) || code.startsWith('pass_')) this.telemetry.failure('ai-call', undefined, 'refusal');
        return { kind: 'unread' };
      }
    } catch (error) {
      if (error instanceof TransportFailure && error.code === 'invalid-answer') this.telemetry.failure('ai-call', error, 'wire');
      return { kind: 'unread' };
    }
  }

  liveDefect(code) {
    this.telemetry.failure('ai-live', undefined, 'wire');
    return { source: 'wire', code, admission: 'none', allowance: null };
  }

  failure(source, code, admission, allowance = null, error = undefined) {
    if (SPENT.has(code)) this.forgetPass();
    if (DEFECTS.has(code) || code?.startsWith('pass_') || code === 'picture_gone' || (source === 'transport' && code !== null)) this.telemetry.failure('ai-call', error);
    return { failure: { source, code, admission, allowance } };
  }

  async operation({ callId, request, pictures = [], label, use, version, signal, onText, recover }) {
    const generation = this.generation;
    const body = request === undefined ? undefined : JSON.stringify(request);
    let started = recover ? this.now() : null;
    let admission = recover ? 'admitted' : 'none';
    let uncertainDispatch = recover;
    let cursor = 0;
    let retry = 0;
    let refresh = false;
    let pictureRepair = false;
    let forcePass = false;
    let lastFailure = null;
    let retryDeadline = null;
    let callbackFailure;
    const promote = (value) => { if (['none', 'possible', 'admitted'].indexOf(value) > ['none', 'possible', 'admitted'].indexOf(admission)) admission = value; };
    const failed = (source, code, allowance = null, error = undefined) => recover && code === 'call_unknown'
      ? { failure: { source, code, admission, allowance } } : this.failure(source, code, admission, allowance, error);
    const deadlineFailure = () => {
      const now = this.now();
      if (started !== null && now >= started + 1_200_000) return failed('result', 'answer-timeout');
      if (retry > 0 && now >= retryDeadline) return lastFailure;
      return null;
    };
    operation: while (true) {
      if (generation !== this.generation) return { failure: { source: 'pass', code: null, admission, allowance: null } };
      if (signal?.aborted) return { failure: { source: 'result', code: 'stopped', admission, allowance: null } };
      const expired = deadlineFailure();
      if (expired) return expired;
      let preparation = true;
      let response;
      try {
        const pass = await untilStopped(signal, () => this.credential(use, version, generation, forcePass, signal, !recover && admission === 'none'));
        const expired = deadlineFailure();
        if (expired) return expired;
        if (pass.failure) {
          if (admission !== 'none' && (pass.failure.code === null || ['rate_limited', 'unavailable'].includes(pass.failure.code))) throw new TransportFailure('lost');
          return { failure: { ...pass.failure, admission } };
        }
        forcePass = false;
        for (const picture of pictures) {
          if (this.uploads.has(picture.pictureId)) continue;
          response = await untilStopped(signal, () => this.transport.request({ method: 'PUT', path: `/v1/pictures/${picture.pictureId}`, bytes: new Uint8Array(picture.bytes), mediaType: picture.mediaType, pass, signal }));
          if (generation !== this.generation) return { failure: { source: 'pass', code: null, admission, allowance: null } };
          const expired = deadlineFailure();
          if (expired) return expired;
          if (response.status !== 204) {
            validateRefusal(response.body, response.status);
            if (response.body?.code === 'pass_expired' && !refresh) { refresh = true; forcePass = true; continue operation; }
            return failed('text', response.body.code, response.body?.allowance ?? null);
          }
          this.uploads.add(picture.pictureId);
        }
        if (generation !== this.generation) return { failure: { source: 'pass', code: null, admission, allowance: null } };
        if (signal?.aborted) throw new TransportFailure('stopped');
        const read = recover || cursor > 0;
        const path = read ? `/v1/calls/${callId}/result${cursor ? `?after=${cursor}` : ''}` : `/v1/calls/${callId}/text?label=${encodeURIComponent(label)}`;
        const retrySignal = started === null ? undefined : signal;
        started ??= this.now();
        preparation = false;
        try { response = await this.transport.request({ method: read ? 'GET' : 'PUT', path, body: read ? undefined : body, pass, signal: retrySignal, events: true, timeoutMs: Math.max(1, started + 1_200_000 - this.now()) }); }
        catch (error) {
          if (error instanceof TransportFailure && error.code === 'stopped') throw error;
          promote('possible'); uncertainDispatch = true;
          if (!(error instanceof TransportFailure) || !['offline', 'lost'].includes(error.code)) return failed(error?.code === 'invalid-answer' ? 'wire' : 'transport', 'invalid-answer', null, error);
          throw error;
        }
        if (generation !== this.generation) return { failure: { source: 'pass', code: null, admission, allowance: null } };
        if (response.status !== 200) {
          try { validateRefusal(response.body, response.status); }
          catch (error) { promote('possible'); uncertainDispatch = true; throw error; }
          const code = response.body?.code;
          const allowance = response.body?.allowance ?? null;
          if (uncertain.has(code)) promote('possible');
          if (code === 'pass_expired' && !refresh) { refresh = true; forcePass = true; continue; }
          if (code === 'picture_gone' && !pictureRepair && pictures.length && !read) {
            pictureRepair = true; for (const picture of pictures) this.uploads.delete(picture.pictureId); continue;
          }
          const retryable = read ? AFTER_LOSS.has(code) : TRANSIENT.has(code);
          if (!retryable) return failed(read ? 'result' : 'text', code, allowance);
          const longRetry = uncertainDispatch && AFTER_LOSS.has(code);
          retryDeadline = started + (longRetry ? 1_200_000 : 30_000);
          lastFailure = longRetry ? failed('result', 'answer-timeout') : { failure: { source: read ? 'result' : 'text', code, admission, allowance } };
        } else {
          promote('possible');
          try {
            for await (const event of response.events) {
              if (generation !== this.generation) return { failure: { source: 'pass', code: null, admission, allowance: null } };
              validateEvent(event);
              if (event.id <= cursor) continue;
              cursor = event.id;
              promote('admitted');
              if (event.event === 'started' && event.data.callId !== callId) return failed('wire', 'invalid-answer');
              if (event.event === 'text') {
                try { await onText(event.data.delta); }
                catch (error) { callbackFailure = error; throw error; }
              }
              if (event.event === 'ended' || event.event === 'failed') {
                if (event.event === 'failed' && DEFECTS.has(event.data.code)) this.telemetry.failure('ai-call');
                return event;
              }
            }
          } catch (error) {
            if (!(error instanceof TransportFailure)) throw error;
            if (!['offline', 'lost'].includes(error.code)) return failed('wire', 'invalid-answer');
          }
          uncertainDispatch = true;
          throw new TransportFailure('lost');
        }
      } catch (error) {
        if (callbackFailure === error) throw error;
        if (error instanceof TransportFailure && error.code === 'seat-changed') return { failure: { source: 'pass', code: null, admission, allowance: null } };
        if (error instanceof TransportFailure && error.code === 'stopped') return { failure: { source: 'result', code: 'stopped', admission, allowance: null } };
        if (error?.name === 'HostUnavailable' || error?.reason === 'gone') throw error;
        if (preparation) {
          const expired = deadlineFailure();
          if (expired) return expired;
        }
        if (!(error instanceof TransportFailure) || !['offline', 'lost'].includes(error.code)) return failed('wire', 'invalid-answer', null, error);
        if (admission === 'none') return failed('transport', null);
        uncertainDispatch = true;
        retryDeadline = started + 1_200_000;
        lastFailure = failed('result', 'answer-timeout');
      } finally { await response?.dispose?.(); }
      const delay = Math.min(1000 * 2 ** Math.min(retry++, 3), Math.max(0, retryDeadline - this.now()));
      if (delay === 0) return lastFailure;
      if (!await this.wait(delay, signal)) return { failure: { source: 'result', code: 'stopped', admission, allowance: null } };
    }
  }
}
