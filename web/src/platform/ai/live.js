import { TransportFailure, isMoney, shaped, validateAllowance } from './wire.js';

// A live session's last message, `ended` or `failed`, as the door sends it and its result door keeps it (AI service §6.6).
// `opening` reads a session's first message, which is only ever `failed` and has charged and written nothing.
export class LiveEnd {
  // The codes an `ended` `cut` carries, a `failed` after `started` carries, and a first `failed` carries.
  static cuts = new Set(['subject_exhausted', 'funding_required', 'paused', 'session_limit', 'idle', 'went_away', 'restarting']);
  static failures = new Set(['provider_failed', 'provider_unavailable', 'accounting_unavailable', 'invalid_request', 'funding_required']);
  static refusals = new Set(['invalid_request', 'conflict', 'rate_limited', 'busy', 'accounting_unavailable', 'funding_required',
    'concurrency_exhausted', 'subject_exhausted', 'paused', 'provider_unavailable']);
  // A first failure that is the caller's own defect, and one after which the `callId` may be offered again.
  static defects = new Set(['invalid_request', 'conflict']);
  static freeing = new Set(['concurrency_exhausted', 'subject_exhausted', 'funding_required', 'paused']);

  constructor(value, { opening = false } = {}) {
    const ended = value?.type === 'ended';
    if (!ended && value?.type !== 'failed') throw new TransportFailure('invalid-answer');
    shaped(value, ended ? 'type stop code text seconds charged allowance' : 'type code text seconds charged allowance');
    const { code, text, seconds, charged, allowance } = value;
    if (code !== null && !LiveEnd.isCode(code)) throw new TransportFailure('invalid-answer');
    if (typeof text !== 'string' || !Number.isSafeInteger(seconds) || seconds < 0) throw new TransportFailure('invalid-answer');
    if (charged !== null && !isMoney(charged)) throw new TransportFailure('invalid-answer');
    if (allowance !== null) validateAllowance(allowance);
    if (ended && (opening || !['completed', 'cut'].includes(value.stop) || (value.stop === 'completed') !== (code === null))) {
      throw new TransportFailure('invalid-answer');
    }
    if (!ended && (code === null || (opening && !([null, '0'].includes(charged) && seconds === 0 && text === '')))) {
      throw new TransportFailure('invalid-answer');
    }
    this.stop = ended ? value.stop : 'failed';
    this.code = code;
    this.text = text;
    this.seconds = seconds;
    this.charged = charged;
    this.allowance = allowance;
  }

  // A code as the service writes one: lowercase words joined by `_`, 64 bytes at most.
  static isCode(value) {
    return typeof value === 'string' && value.length <= 64 && value.split('_').every((word) => /^[a-z]+$/.test(word));
  }

  isKnown(failures) {
    if (this.code === null) return true;
    return this.stop === 'failed' ? failures.has(this.code) : LiveEnd.cuts.has(this.code);
  }
}

// One live session's open connection (AI service §6.6): the caller's audio, `commit` and `end` out, the door's messages in, one at a time
// through `next()`, and the last of them, an end or a loss, answered to every read after. Its own check that it is alive is the audio waiting
// to be sent: a browser cannot ping, so a send still in the socket's buffer `liveness` after it was made loses the connection (`backlog`).
// It holds no pass, and reports carry its operation and kind alone.
export class AiLiveConnection {
  static maxAudio = 65_536;

  constructor({ socket, callId, liveness, now = () => performance.now(), timers = globalThis, report = () => {} }) {
    Object.assign(this, { socket, callId, liveness, now, timers, report });
    this.remainingSeconds = 0;
    this.started = false;
    this.ending = false;
    // Every send not yet seen to leave the buffer: when it was made, and the bytes sent through it.
    this.sending = [];
    this.sent = 0;
    this.timer = null;
    this.unread = [];
    this.readers = [];
    this.last = null;
    this.errored = false;
    this.answered = false;
    // The first message, answered as an opening: `started`, the door's `failed`, or the connection dropped before either.
    this.opening = new Promise((resolve) => { this.open = resolve; });
    socket.onmessage = (event) => this.receive(event.data);
    socket.onerror = () => { this.errored = true; };
    socket.onclose = (event) => this.closed(event);
  }

  get finished() { return this.last !== null; }

  // One frame of audio: 16-bit little-endian PCM, mono, 24 kHz, an even count of bytes no more than the door takes. Nothing is sent once the
  // session has ended or been told to end.
  send(audio) {
    if (!(audio instanceof Uint8Array) || audio.byteLength === 0 || audio.byteLength % 2 !== 0 || audio.byteLength > AiLiveConnection.maxAudio) {
      throw new TransportFailure('invalid_request');
    }
    if (this.last !== null || this.ending) return;
    this.put(audio, audio.byteLength);
  }

  commit() { this.control('commit'); }

  end() {
    this.control('end');
    this.ending = true;
  }

  close() { this.finish({ type: 'lost', loss: 'cancelled' }); }

  next() {
    if (this.unread.length > 0) return Promise.resolve(this.unread.shift());
    if (this.last !== null) return Promise.resolve(this.last);
    return new Promise((resolve) => this.readers.push(resolve));
  }

  control(type) {
    if (this.last !== null || this.ending) return;
    const text = JSON.stringify({ type });
    this.put(text, new TextEncoder().encode(text).byteLength);
  }

  put(data, bytes) {
    this.socket.send(data);
    this.sent += bytes;
    this.sending.push({ at: this.now(), through: this.sent });
    if (this.timer === null) this.check();
  }

  // The sends the buffer has let go of are forgotten; the oldest still held past `liveness` loses the connection, and the check waits for the
  // instant the oldest would pass it.
  check() {
    this.timer = null;
    if (this.last !== null) return;
    const flushed = this.sent - (this.socket.bufferedAmount ?? 0);
    while (this.sending.length > 0 && this.sending[0].through <= flushed) this.sending.shift();
    const oldest = this.sending[0];
    if (oldest === undefined) return;
    const due = oldest.at + this.liveness;
    if (this.now() >= due) {
      this.finish({ type: 'lost', loss: 'backlog' });
      return;
    }
    this.timer = this.timers.setTimeout(() => this.check(), Math.max(0, due - this.now()));
  }

  receive(data) {
    if (this.last !== null) return;
    if (!this.started) {
      this.first(data);
      return;
    }
    let message;
    try { message = this.read(data); }
    catch {
      this.report('wire');
      this.finish({ type: 'lost', loss: 'wire' });
      return;
    }
    if (message.type === 'end') {
      this.reportEnd(message.end, LiveEnd.failures);
      this.finish(message);
      return;
    }
    // A second `started` is the session's defect, and reaches its reader as itself.
    if (message.type === 'started') this.report('wire');
    const reader = this.readers.shift();
    if (reader) reader(message);
    else this.unread.push(message);
  }

  // The first message: `started` for this session's `callId` opens it; `failed` is the door's refusal; anything else is unreadable.
  first(data) {
    let end = null;
    try {
      const value = typeof data === 'string' ? JSON.parse(data) : null;
      if (value?.type === 'failed') end = new LiveEnd(value, { opening: true });
      else {
        const message = this.read(data);
        if (message.type !== 'started' || message.callId !== this.callId) throw new TransportFailure('invalid-answer');
        this.remainingSeconds = message.remainingSeconds;
      }
    } catch {
      this.report('wire');
      this.finish({ type: 'lost', loss: 'wire' });
      return;
    }
    if (end !== null) {
      this.reportEnd(end, LiveEnd.refusals);
      this.answer({ kind: 'failed', end, callIdFree: LiveEnd.freeing.has(end.code) });
      this.finish({ type: 'end', end });
      return;
    }
    this.started = true;
    this.answer({ kind: 'started', connection: this });
  }

  answer(opening) {
    if (this.answered) return;
    this.answered = true;
    this.open(opening);
  }

  read(data) {
    if (typeof data !== 'string') throw new TransportFailure('invalid-answer');
    let value;
    try { value = JSON.parse(data); }
    catch { throw new TransportFailure('invalid-answer'); }
    const count = (number, least) => Number.isSafeInteger(number) && number >= least;
    switch (value?.type) {
      case 'started':
        shaped(value, 'type callId remainingSeconds');
        if (typeof value.callId !== 'string' || !count(value.remainingSeconds, 0)) throw new TransportFailure('invalid-answer');
        return { type: 'started', callId: value.callId, remainingSeconds: value.remainingSeconds };
      case 'text':
        shaped(value, 'type turn delta');
        if (!count(value.turn, 1) || typeof value.delta !== 'string') throw new TransportFailure('invalid-answer');
        return { type: 'text', turn: value.turn, delta: value.delta };
      case 'turn':
        shaped(value, 'type turn text');
        if (!count(value.turn, 1) || typeof value.text !== 'string') throw new TransportFailure('invalid-answer');
        return { type: 'turn', turn: value.turn, text: value.text };
      default: return { type: 'end', end: new LiveEnd(value) };
    }
  }

  reportEnd(end, failures) {
    if (!end.isKnown(failures)) this.report('code');
    if (end.stop === 'failed' && LiveEnd.defects.has(end.code)) this.report('refusal');
  }

  // The socket closed without a last message: cleanly, `closed`; with an error, `offline` where the browser knows it has no connection, else
  // `transport`. None is reported: a browser cannot tell a dropped network from another socket error, and the iPhone reports no dropped
  // network, so each is a loss its caller counts.
  closed(event) {
    if (this.last !== null) return;
    const failed = this.errored || event?.wasClean === false;
    if (failed && globalThis.navigator?.onLine === false) return this.finish({ type: 'lost', loss: 'offline' });
    return this.finish({ type: 'lost', loss: failed ? 'transport' : 'closed' });
  }

  finish(message) {
    if (this.last !== null) return;
    this.last = message;
    if (this.timer !== null) this.timers.clearTimeout(this.timer);
    this.timer = null;
    this.sending = [];
    this.socket.onmessage = null;
    this.socket.onerror = null;
    this.socket.onclose = null;
    try { this.socket.close(); } catch { /* A socket still connecting closes as it opens. */ }
    if (message.type === 'lost') this.answer({ kind: 'dropped', loss: message.loss });
    for (const reader of this.readers.splice(0)) reader(message);
  }
}
