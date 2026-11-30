import { INSTALLATION_HEADER, PassRefusal, TransportFailure } from './wire.js';
import { captureError } from '../../telemetry/sentry.js';

// The browser's copy of the credential and the lock every tab issues it under go by one name.
const NAME = 'windmill:ai-installation';
const CREDENTIAL = /^[A-Za-z0-9_-]{43}$/;

// What each refusal of the issue route leaves the signed-out seat that asked: the code the pass door answers a seat in
// that state, which Coach engine §7 reads as sign in (`unauthenticated`), switched off or did not answer. A defect is reported.
const ISSUE_REFUSALS = {
  installation_rate_limited: { status: 429, reads: 'unauthenticated' },
  anonymous_ai_unavailable: { status: 503, reads: 'anonymous_ai_unavailable' },
  ai_accounting_unavailable: { status: 503, reads: 'unavailable' },
  unavailable: { status: 503, reads: 'unavailable' },
  invalid_client_address: { status: 400, reads: 'invalid_request', defect: true },
  installation_already_present: { status: 409, reads: 'invalid_request', defect: true },
  invalid_request: { status: 400, reads: 'invalid_request', defect: true },
};
// A bind the backend will never answer otherwise: the credential is another account's for good, or none it issued.
const BIND_SETTLED = { installation_bound: 409, invalid_installation: 401 };
// A bind that waits for the next sign-in and files no Issue: this server keeps no installations.
const BIND_QUIET = { anonymous_ai_unavailable: 503 };

function browserStorage() {
  try { return globalThis.localStorage ?? null; } catch { return null; }
}

// The browser's installation: the credential the AI service's anonymous allowance belongs to. It is the browser's, not
// an account's or a product's: it is issued once, for a signed-out question, and it outlives every sign-in and sign-out.
export class Installation {
  constructor({ base = '', fetch = globalThis.fetch, storage = browserStorage(), locks = globalThis.navigator?.locks, telemetry, timers = globalThis } = {}) {
    Object.assign(this, { base, fetch: fetch.bind(globalThis), storage, locks, timers });
    // `kind` says what failed: `issue`, `bind`, or the browser's `storage` of the credential.
    this.report = (kind, error) => {
      try {
        if (telemetry) telemetry.failure('ai-installation', error, kind);
        else captureError('ai', 'ai-installation', '', '/coach', { failure_kind: kind });
      } catch { /* Reporting cannot interrupt a question or a sign-in. */ }
    };
    this.unsaved = null;
    this.boundTo = null;
  }

  // The credential this browser holds, or null: also where its storage cannot be read or holds no credential's shape.
  current() {
    if (this.unsaved) return this.unsaved;
    try {
      const held = this.storage?.getItem(NAME) ?? null;
      return held !== null && CREDENTIAL.test(held) ? held : null;
    } catch { return null; }
  }

  // What a pass request presents (`HttpAiTransport`'s `installation`): the credential held, and for a signed-out question
  // (`issue`) one issued on the spot where the browser holds none.
  credential = async ({ issue = false, signal } = {}) => {
    const held = this.current();
    if (held || !issue) return held;
    return this.exclusively(signal, () => this.current() ?? this.issue(signal));
  };

  // A sign-in binds the credential this browser holds to the account its cookie names, for good. It never rejects: a
  // bind that did not settle is reported, and the next sign-in asks again.
  async bind(account, { signal } = {}) {
    const credential = this.current();
    if (!credential || this.boundTo === `${account}:${credential}`) return;
    try {
      const { status, body } = await this.post('/v1/ai/installations/bind', { credentials: 'include', headers: { [INSTALLATION_HEADER]: credential }, signal, timeoutMs: 10_000 });
      const settled = (status === 200 && body?.bound === true) || BIND_SETTLED[body?.code] === status;
      if (settled) this.boundTo = `${account}:${credential}`;
      else if (BIND_QUIET[body?.code] !== status) this.report('bind');
    } catch (error) {
      if (!(error instanceof TransportFailure)) this.report('bind', error);
    }
  }

  // One tab at a time issues; a browser without Web Locks issues as it asks.
  async exclusively(signal, run) {
    if (!this.locks?.request) return run();
    try { return await this.locks.request(NAME, signal ? { signal } : {}, run); }
    catch (error) {
      if (signal?.aborted) throw new TransportFailure('stopped');
      throw error;
    }
  }

  // A browser that cannot keep a credential is issued none, and one whose copy is unreadable is not issued another.
  async issue(signal) {
    let kept;
    try { kept = this.storage ? this.storage.getItem(NAME) : undefined; } catch { kept = undefined; }
    if (kept === undefined) throw new PassRefusal('unauthenticated');
    if (kept !== null) { this.report('storage'); throw new PassRefusal('invalid_installation'); }
    const { status, body } = await this.post('/v1/ai/installations', { credentials: 'omit', headers: {}, signal, timeoutMs: 30_000 });
    if (status !== 201) {
      const refusal = typeof body?.code === 'string' && Object.hasOwn(ISSUE_REFUSALS, body.code) && ISSUE_REFUSALS[body.code].status === status
        ? ISSUE_REFUSALS[body.code] : null;
      if (refusal?.defect) this.report('issue');
      throw new PassRefusal(refusal?.reads ?? null);
    }
    if (typeof body?.credential !== 'string' || !CREDENTIAL.test(body.credential) || body.bound !== false) {
      this.report('issue');
      throw new PassRefusal('invalid-answer');
    }
    try { this.storage.setItem(NAME, body.credential); }
    catch (error) { this.unsaved = body.credential; this.report('storage', error); }
    return body.credential;
  }

  // One of the installation routes, asked with an empty JSON object. A request that found no answer in its time is a
  // lost connection, as the pass door's is; an answer that is no JSON keeps its status alone.
  async post(path, { credentials, headers, signal, timeoutMs }) {
    const controller = new AbortController();
    const stop = () => controller.abort();
    signal?.addEventListener('abort', stop, { once: true });
    const timer = this.timers.setTimeout(stop, timeoutMs);
    let response;
    try {
      if (signal?.aborted) throw new TransportFailure('stopped');
      try {
        response = await this.fetch(`${this.base}${path}`, { method: 'POST', credentials, cache: 'no-store', redirect: 'manual', signal: controller.signal,
          headers: { 'Content-Type': 'application/json', ...headers }, body: '{}' });
      } catch { throw new TransportFailure(signal?.aborted ? 'stopped' : globalThis.navigator?.onLine === false ? 'offline' : 'lost'); }
      try { return { status: response.status, body: await response.json() }; }
      catch {
        if (signal?.aborted) throw new TransportFailure('stopped');
        return { status: response.status, body: null };
      }
    } finally {
      signal?.removeEventListener('abort', stop);
      this.timers.clearTimeout(timer);
      controller.abort();
      try { await response?.body?.cancel?.(); } catch { /* A consumed body can retain its reader lock. */ }
    }
  }
}
