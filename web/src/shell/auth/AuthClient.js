// The magic-link API. Every failure throws an AuthError whose `code` maps to copy and whose `said` is the
// server's own sentence, shown as received; fetchMe answers a `user` of null only for a real 401 and undefined for a blip,
// and clearLapsedCookie answers what it did.

import { API_BASE } from '../apiBase.js';

const LINK_SENT_KEY = 'windmill:link-sent';
const LINK_SENT_TTL_MS = 15 * 60 * 1000;
// One tab at a time changes the browser's session cookie: a sign-in that sets it (`verifyToken`) and the clearing of one no
// live session holds (`clearLapsedCookie`). A sign-in whose cookie arrives on a navigation, Google's callback, holds none, and
// a browser without Web Locks runs each change as it comes.
const COOKIE_LOCK = 'windmill:auth-cookie';
function holdingCookie(options, run) {
  const locks = globalThis.navigator?.locks;
  return locks ? locks.request(COOKIE_LOCK, options, run) : run();
}

export class AuthError extends Error {
  constructor(message, { code, detail, status, said }) {
    super(message);
    this.name = 'AuthError';
    this.code = code;
    this.detail = detail;
    this.status = status;
    this.said = said;
  }
}

export async function requestMagicLink(email, { forkOf } = {}) {
  const response = await send('/v1/auth/magic-link', forkOf ? { email, forkOf } : { email });
  if (!response.ok) throw await errorFrom(response);
  try { sessionStorage.setItem(LINK_SENT_KEY, JSON.stringify({ email, at: Date.now() })); } catch { /* storage unavailable */ }
  return response.json();
}

export function pendingMagicLink() {
  try {
    const record = JSON.parse(sessionStorage.getItem(LINK_SENT_KEY) ?? 'null');
    if (!record?.email || !record?.at) return null;
    const expiresAt = record.at + LINK_SENT_TTL_MS;
    if (Date.now() >= expiresAt) return null;
    return { email: record.email, at: record.at, expiresAt };
  } catch {
    return null;
  }
}

// Holds the cookie lock no longer than its request's 10 seconds.
export async function verifyToken(token) {
  return holdingCookie({}, async () => {
    const response = await send('/v1/auth/verify', { token }, AbortSignal.timeout(10000));
    if (response.ok) {
      const body = await response.json();
      return { user: body.user, forkedTree: body.forkedTree };
    }
    throw await errorFrom(response);
  });
}

// The browser's `session`, by its id, its `user`, and the replica it last pushed for under each of `pushedReplicaKeys`, null
// before then; `heard` hears an answer under 500. An answer that names a user and no session is a blip.
export async function fetchMe({ pushedReplicaKeys = [], heard = () => {} } = {}) {
  let response;
  try { response = await fetch(`${API_BASE}/v1/me`, { credentials: 'include', signal: AbortSignal.timeout(10000) }); }
  catch {
    heard(false);
    return undefined;
  }
  heard(response.status < 500);
  if (response.status === 401) return { user: null, session: null, pushedReplicas: {} };
  if (!response.ok) return undefined;
  try {
    const me = await response.json();
    if (typeof me.session !== 'string') return undefined;

    const pushedReplicas = Object.fromEntries(pushedReplicaKeys.map((key) => [key, typeof me[key] === 'string' ? me[key] : null]));
    return { user: me.user, session: me.session, pushedReplicas };
  } catch { return undefined; }
}

export async function logout() {
  try { sessionStorage.removeItem(LINK_SENT_KEY); } catch { /* storage unavailable */ }
  const response = await fetch(`${API_BASE}/v1/auth/logout`, { method: 'POST', credentials: 'include', signal: AbortSignal.timeout(10000) });
  if (!response.ok) throw new AuthError('Sign out failed', { code: 'unreachable', status: response.status });
}

// Ends the session `id`, whichever the browser holds now, so one it signed in to since stands. One that ended before, or that
// this browser can no longer prove, leaves nothing to end here.
export async function endSession(id) {
  try { sessionStorage.removeItem(LINK_SENT_KEY); } catch { /* storage unavailable */ }
  await holdingCookie({ signal: AbortSignal.timeout(10000) }, async () => {
    const response = await fetch(`${API_BASE}/v1/sessions/${encodeURIComponent(id)}`,
      { method: 'DELETE', credentials: 'include', signal: AbortSignal.timeout(10000) });
    if (response.ok || response.status === 401 || response.status === 404) return;
    throw new AuthError('Sign out failed', { code: 'unreachable', status: response.status });
  });
}

// Clears the cookie of a session the server no longer holds, once a lapse. JavaScript cannot see the HttpOnly cookie, so
// under the cookie lock `lapse.cleared()` first says whether a page or tab already cleared it (then nothing is sent and this
// answers null), and then `read`, the account's read, decides: no session still, and the logout expires the cookie and
// `lapse.record()` notes it (`cleared`); a sign-in another tab made meanwhile, which stays (`kept`); no answer, no lock within
// 10 s or a logout that fails (`failed`, the logout's `error` with it), noted nowhere, so the next page tries again. Answers
// the read made under the lock, undefined when there was none to take, so its caller keeps its own.
export async function clearLapsedCookie(read, lapse) {
  try {
    return await holdingCookie({ signal: AbortSignal.timeout(10000) }, async () => {
      if (lapse.cleared()) return null;
      const account = await read();
      if (account?.user !== null) return { read: account, outcome: account ? 'kept' : 'failed' };
      try { await logout(); } catch (error) { return { read: account, outcome: 'failed', error }; }
      lapse.record();
      return { read: account, outcome: 'cleared' };
    });
  } catch {
    return { read: undefined, outcome: 'failed' };
  }
}

async function send(path, body, signal) {
  try {
    return await fetch(`${API_BASE}${path}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
      credentials: 'include',
      ...(signal ? { signal } : {}),
    });
  } catch {
    throw new AuthError('Network request failed', { code: 'unreachable', status: 0 });
  }
}

async function errorFrom(response) {
  const body = await response.json().catch(() => ({}));
  return new AuthError(body.error ?? 'Request failed', {
    code: body.code,
    detail: body.detail,
    status: response.status,
  });
}
