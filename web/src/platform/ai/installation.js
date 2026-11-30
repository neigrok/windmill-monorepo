import { INSTALLATION_HEADER, PassRefusal, TransportFailure } from './wire.js';
import { captureError } from '../../telemetry/sentry.js';

// The browser's copy of the credential, the lock every tab issues and binds it under, and the marks beside it go by one name.
const NAME = 'windmill:ai-installation';
const SETTLED = `${NAME}:settled`;
const PROBE = `${NAME}:probe`;
const CREDENTIAL = /^[A-Za-z0-9_-]{43}$/;

// What each refusal of the issue route leaves the signed-out seat that asked, as the code Coach engine §7 reads: the
// network's limit by its own name (sign in), switched off, or did not answer. A defect is reported.
const ISSUE_REFUSALS = {
  installation_rate_limited: { status: 429, reads: 'installation_rate_limited' },
  anonymous_ai_unavailable: { status: 503, reads: 'anonymous_ai_unavailable' },
  ai_accounting_unavailable: { status: 503, reads: 'unavailable' },
  unavailable: { status: 503, reads: 'unavailable' },
  invalid_client_address: { status: 400, reads: 'invalid_request', defect: true },
  installation_already_present: { status: 409, reads: 'invalid_request', defect: true },
  invalid_request: { status: 400, reads: 'invalid_request', defect: true },
};
// A bind the backend will never answer otherwise: the credential is another account's for good, or none it issued.
const BIND_SETTLED = { installation_bound: 409, invalid_installation: 401 };
// A bind refused as expected, which files no Issue: this server keeps no installations, or the session ended meanwhile.
const BIND_QUIET = { anonymous_ai_unavailable: 503, unauthenticated: 401 };

// The browser's own storage and locks, looked up at each use: a page that blocks storage fails where it is asked, not
// as it loads, and a browser without Web Locks runs unlocked.
const browserStorage = {
  getItem: (key) => globalThis.localStorage.getItem(key),
  setItem: (key, value) => globalThis.localStorage.setItem(key, value),
  removeItem: (key) => globalThis.localStorage.removeItem(key),
};
const browserLocks = { request: (name, options, run) => (globalThis.navigator?.locks?.request ? globalThis.navigator.locks.request(name, options, run) : run()) };

// The browser's installation: the credential the AI service's anonymous allowance belongs to. It is the browser's, not
// an account's or a product's: it is issued once, for a signed-out question, and it outlives every sign-in and sign-out.
export class Installation {
  constructor({ base = '', fetch = (...request) => globalThis.fetch(...request), storage = browserStorage, locks = browserLocks, telemetry, timers = globalThis } = {}) {
    Object.assign(this, { base, fetch, storage, locks, timers });
    // `kind` says what failed: `issue`, `bind`, or the browser's `storage` of the credential.
    this.report = (kind, error) => {
      try {
        if (telemetry) telemetry.failure('ai-installation', error, kind);
        else captureError('ai', 'ai-installation', '', '/coach', { failure_kind: kind });
      } catch { /* Reporting cannot interrupt a question or a sign-in. */ }
    };
    this.issuing = null;
    this.account = null;
  }

  // The credential this browser holds, or null: also where its storage cannot be read or holds no credential's shape.
  current() {
    try {
      const held = this.storage.getItem(NAME) ?? null;
      return held !== null && CREDENTIAL.test(held) ? held : null;
    } catch { return null; }
  }

  // What a pass request presents (`HttpAiTransport`'s `installation`): the credential held, and for a signed-out question
  // (`issue`) one issued on the spot where the browser holds none. An issue under way is the page's one, and no caller's
  // to cut: who stops waiting leaves it running, and the credential it brings is kept for the next question.
  credential = async ({ issue = false } = {}) => {
    const held = this.current();
    if (held || !issue) return held;
    this.issuing ??= this.exclusively(() => this.current() ?? this.issue()).finally(() => { this.issuing = null; });
    return this.issuing;
  };

  // Who the browser is signed in as, an account's id or null, as the shell settles it. An account that arrives is bound
  // the credential the browser holds, asked once while it stays, or again once a request found no answer. It never rejects.
  async signedInAs(account) {
    if (account === this.account) return;
    this.account = account;
    if (account === null) return;
    let answered = true;
    try { answered = await this.exclusively(() => this.bind()); }
    catch (error) { this.report('bind', error); }
    if (!answered && this.account === account) this.account = null;
  }

  // One tab at a time issues or binds, so a bind finds the credential an issue under way brings.
  async exclusively(run) {
    return this.locks?.request ? this.locks.request(NAME, {}, run) : run();
  }

  // Binds the credential the browser holds to the account its cookie names, for good, and answers whether the backend
  // answered. A bind that settled is marked beside the credential, so no later page asks; one refused is reported.
  async bind() {
    const credential = this.current();
    let settled;
    try { settled = this.storage.getItem(SETTLED) !== null; } catch { settled = false; }
    if (!credential || settled) return true;
    let answer;
    try { answer = await this.post('/v1/ai/installations/bind', { credentials: 'include', headers: { [INSTALLATION_HEADER]: credential }, timeoutMs: 10_000 }); }
    catch (error) {
      if (error instanceof TransportFailure) return false;
      throw error;
    }
    const { status, body } = answer;
    if ((status === 200 && body?.bound === true) || BIND_SETTLED[body?.code] === status) {
      try { this.storage.setItem(SETTLED, '1'); } catch { /* A later page asks again, and the backend answers the same. */ }
    } else if (BIND_QUIET[body?.code] !== status) this.report('bind');
    return true;
  }

  // A browser that cannot keep a credential is issued none: it proves it can, with a value of a credential's size,
  // before it asks. One whose copy is unreadable is not issued another.
  async issue() {
    let kept;
    try {
      kept = this.storage.getItem(NAME) ?? null;
      this.storage.setItem(PROBE, '0'.repeat(43));
      this.storage.removeItem(PROBE);
    } catch { throw new PassRefusal('installation-unkeepable'); }
    if (kept !== null) { this.report('storage'); throw new PassRefusal('invalid_installation'); }
    const { status, body } = await this.post('/v1/ai/installations', { credentials: 'omit', headers: {}, timeoutMs: 30_000 });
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
    try {
      this.storage.removeItem(SETTLED);
      this.storage.setItem(NAME, body.credential);
    } catch (error) {
      this.report('storage', error);
      throw new PassRefusal('installation-unkeepable');
    }
    return body.credential;
  }

  // One of the installation routes, asked with an empty JSON object and cut by its own limit alone. A request that found
  // no answer in its time is a lost connection, as the pass door's is; an answer that is no JSON keeps its status alone.
  async post(path, { credentials, headers, timeoutMs }) {
    const controller = new AbortController();
    const timer = this.timers.setTimeout(() => controller.abort(), timeoutMs);
    let response;
    try {
      try {
        response = await this.fetch(`${this.base}${path}`, { method: 'POST', credentials, cache: 'no-store', redirect: 'manual', signal: controller.signal,
          headers: { 'Content-Type': 'application/json', ...headers }, body: '{}' });
      } catch { throw new TransportFailure(globalThis.navigator?.onLine === false ? 'offline' : 'lost'); }
      try { return { status: response.status, body: await response.json() }; }
      catch {
        if (controller.signal.aborted) throw new TransportFailure('lost');
        return { status: response.status, body: null };
      }
    } finally {
      this.timers.clearTimeout(timer);
      controller.abort();
      try { await response?.body?.cancel?.(); } catch { /* A consumed body can retain its reader lock. */ }
    }
  }
}

// The page's one installation for an API base: the shell's sign-in and every product's ask meet in it.
const pages = new Map();
export function installationOf(base) {
  if (!pages.has(base)) pages.set(base, new Installation({ base }));
  return pages.get(base);
}
