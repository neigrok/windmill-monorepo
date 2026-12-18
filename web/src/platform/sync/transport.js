import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { jcs } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { utf8 } from '../../../../packages/api-contract/sync/reference/core/encoding.js';

const LIVE_QUEUE_FRAMES = 64;
const LIVE_QUEUE_BYTES = 1_048_576;

export class HttpTransport {
  constructor({ schema, base = '', fetch = globalThis.fetch, socket = (url) => new WebSocket(url),
    origin = globalThis.location?.origin, reading, timers = globalThis, limits = CONSTANTS, scopedCommands = [] }) {
    Object.assign(this, { schema, base, fetch: fetch.bind(globalThis), socketFactory: socket, origin, reading, timers, limits });
    this.scopedCommands = new Set(scopedCommands);
  }

  async request(endpoint, body, { signal, keepalive = false, anonymous = false } = {}) {
    const controller = new AbortController();
    const abort = () => controller.abort();
    signal?.addEventListener('abort', abort, { once: true });
    if (signal?.aborted) controller.abort();
    const timeout = this.timers.setTimeout(abort, this.limits.REQUEST_TIMEOUT_MS);
    const send = this.reading();
    try {
      const response = await this.fetch(`${this.base}/v1/sync/${endpoint}`, {
        method: body === undefined ? 'GET' : 'POST',
        credentials: anonymous ? 'omit' : 'include',
        headers: { 'Sync-Schema': String(this.schema), ...(body === undefined ? {} : { 'Content-Type': 'application/json' }) },
        ...(body === undefined ? {} : { body: jcs(body) }),
        signal: controller.signal,
        keepalive,
        cache: 'no-store',
      });
      const text = await response.text();
      if (utf8(text).length > this.responseMaxBytes(endpoint, body)) throw new Error('sync response too large');
      let parsed = null;
      if (text) {
        try { parsed = JSON.parse(text); }
        catch { if (![400, 413, 426, 501].includes(response.status)) throw new Error('invalid sync response'); }
      }
      return { response: { status: response.status, body: parsed }, timing: { send, recv: this.reading() } };
    } finally {
      this.timers.clearTimeout(timeout);
      signal?.removeEventListener('abort', abort);
    }
  }

  // A hello is answered within HELLO_RESPONSE_MAX_BYTES (§9.2). A push carrying an opted command (§2.4) may be answered
  // with whole receipts up to SCOPED_RESPONSE_MAX_BYTES, any other push within PUSH_RESPONSE_MAX_BYTES (§9.7); a test's
  // limits may only shrink these.
  responseMaxBytes(endpoint, body) {
    const shrunk = (name) => Math.min(this.limits[name] ?? CONSTANTS[name], CONSTANTS[name]);
    if (endpoint === 'hello') return shrunk('HELLO_RESPONSE_MAX_BYTES');
    if (endpoint !== 'push') return 2 * this.limits.PULL_PAGE_BYTES * this.limits.PULL_MAX_SCOPES;
    const scoped = body?.intents?.some((intent) => this.scopedCommands.has(intent.cmd?.name));
    return shrunk(scoped ? 'SCOPED_RESPONSE_MAX_BYTES' : 'PUSH_RESPONSE_MAX_BYTES');
  }

  openLive() {
    const url = new URL(`${this.base}/v1/sync/live`, this.origin);
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
    url.searchParams.set('schema', String(this.schema));
    return this.socketFactory(url.href);
  }
}

// One live socket at a time, following the scopes it is given. `binding()` names what the socket is opened for, and each
// frame reaches `onFrame` with the binding its socket opened under, so its owner can tell a frame of a socket it outlived.
export class LiveChannel {
  constructor({ transport, onFrame, onReconnect, onFailure, onFollowing = () => {}, binding = () => null, timers = globalThis,
    now = () => performance.now(), draw = (bound) => Math.random() * bound, limits = CONSTANTS }) {
    Object.assign(this, { transport, onFrame, onReconnect, onFailure, onFollowing, binding, timers, now, draw, limits });
    this.running = false;
    this.k = 0;
    this.following = new Set();
    this.wanted = new Set();
    this.frames = [];
    this.queuedBytes = 0;
    this.activeBytes = 0;
    this.draining = false;
  }

  start() {
    if (this.running) return;
    this.running = true;
    this.connect();
  }

  connect() {
    if (!this.running) return;
    let socket;
    const opened = this.binding();
    try { socket = this.transport.openLive(); }
    catch { this.ended(); return; }
    this.socket = socket;
    socket.onopen = () => {
      if (this.socket !== socket) return;
      this.openedAt = this.now();
      this.lastReceived = this.now();
      this.following.clear();
      this.follow();
      this.pingLater();
    };
    socket.onmessage = ({ data }) => {
      if (this.socket !== socket) return;
      if (typeof data !== 'string' || data.length > this.limits.LIVE_FRAME_BYTES
        || this.frames.length + Number(this.draining) >= LIVE_QUEUE_FRAMES) {
        this.breakSocket(socket);
        return;
      }
      const bytes = new TextEncoder().encode(data).length;
      if (bytes > this.limits.LIVE_FRAME_BYTES || this.queuedBytes + this.activeBytes + bytes > LIVE_QUEUE_BYTES) {
        this.breakSocket(socket);
        return;
      }
      this.lastReceived = this.now();
      this.timers.clearTimeout(this.pongTimer);
      this.pingLater();
      this.frames.push({ socket, opened, data, bytes });
      this.queuedBytes += bytes;
      this.drain();
    };
    socket.onerror = () => this.breakSocket(socket);
    socket.onclose = () => { if (this.socket === socket) this.ended(); };
  }

  async drain() {
    if (this.draining) return;
    this.draining = true;
    try {
      while (this.frames.length) {
        const { socket, opened, data, bytes } = this.frames.shift();
        this.queuedBytes -= bytes;
        this.activeBytes = bytes;
        try {
          if (this.socket !== socket) continue;
          const frame = JSON.parse(data);
          if (frame.op === 'pong') continue;
          if (frame.op === 'gone' || frame.op === 'not-found') {
            const previous = new Set(this.following);
            this.following.delete(frame.scope);
            this.onFollowing(this.following, previous);
          }
          await this.onFrame(frame, opened);
        } catch { this.breakSocket(socket); }
        finally { this.activeBytes = 0; }
      }
    } finally { this.draining = false; }
  }

  breakSocket(socket) {
    if (this.socket !== socket) return;
    this.detach();
    this.ended();
  }

  pingLater() {
    this.timers.clearTimeout(this.pingTimer);
    if (!this.running) return;
    this.pingTimer = this.timers.setTimeout(() => {
      if (this.socket?.readyState !== 1) return;
      try { this.socket.send(jcs({ op: 'ping' })); }
      catch { this.breakSocket(this.socket); return; }
      this.pongTimer = this.timers.setTimeout(() => this.breakSocket(this.socket), this.limits.LIVE_PONG_MS);
    }, this.limits.LIVE_PING_MS);
  }

  setScopes(scopes) {
    this.wanted = new Set(scopes);
    this.follow();
  }

  follow() {
    if (this.socket?.readyState !== 1) return;
    const removed = [...this.following].filter((scope) => !this.wanted.has(scope));
    const added = [...this.wanted].filter((scope) => !this.following.has(scope));
    try {
      for (const [op, scopes] of [['unsub', removed], ['sub', added]]) {
        for (let i = 0; i < scopes.length; i += this.limits.PULL_MAX_SCOPES)
          this.socket.send(jcs({ op, scopes: scopes.slice(i, i + this.limits.PULL_MAX_SCOPES) }));
      }
      const previous = this.following;
      this.following = new Set(this.wanted);
      this.onFollowing(this.following, previous);
    } catch { this.breakSocket(this.socket); }
  }

  ended() {
    this.detach();
    if (!this.running) return;
    if (this.openedAt !== undefined && this.now() - this.openedAt >= 30_000) this.k = 0;
    this.openedAt = undefined;
    this.onFailure('live');
    this.onReconnect();
    const delay = this.draw(Math.min(this.limits.BACKOFF_LIVE_CEILING_MS, this.limits.BACKOFF_BASE_MS * 2 ** Math.min(30, this.k++)));
    this.reconnectTimer = this.timers.setTimeout(() => this.connect(), delay);
  }

  detach() {
    const socket = this.socket;
    this.socket = null;
    this.frames = [];
    this.queuedBytes = 0;
    if (socket) {
      socket.onopen = socket.onmessage = socket.onclose = socket.onerror = null;
      try { socket.close(); } catch { /* already closed */ }
    }
    const previous = this.following;
    this.following = new Set();
    this.onFollowing(this.following, previous);
    this.timers.clearTimeout(this.pingTimer);
    this.timers.clearTimeout(this.pongTimer);
  }

  stop({ reset = false } = {}) {
    this.running = false;
    this.timers.clearTimeout(this.reconnectTimer);
    this.detach();
    if (reset) this.k = 0;
  }
}
