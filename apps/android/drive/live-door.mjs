// The AI service's door to live words, as far as a drive plays it: it counts the sounds that come, and says what the drive has
// it say. What a session ended with is there to be asked for afterwards.

import { createHash } from 'node:crypto';

const PROTOCOL = 'wm-live.v1';
// What a server adds to the caller's key, by the rules of WebSocket.
const JOINS = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';

const TEXT = 1;
const SOUND = 2;
const CLOSE = 8;
const PING = 9;
const PONG = 10;

const framed = (kind, body) => {
  const length = body.length < 126 ? Buffer.from([body.length]) : Buffer.from([126, body.length >> 8, body.length & 255]);
  return Buffer.concat([Buffer.from([128 | kind]), length, body]);
};

export class Session {
  sounds = 0;
  said = [];
  isClosed = false;
  last = null;
  #socket;
  #waiting = Buffer.alloc(0);

  constructor(call, socket) {
    this.call = call;
    this.#socket = socket;
    socket.on('data', (piece) => this.#read(piece));
    // An app that was killed closes its end alone, and Node leaves the other one open.
    socket.on('end', () => socket.end());
    socket.on('close', () => {
      this.isClosed = true;
      if (this.isEnded) return;

      const now = new Date().toISOString().slice(11, 23);
      console.log(`         at ${now} the app closed its line after ${this.sounds} sounds, and had not ended the take on it`);
    });
    // Whatever broke it, it is closed next.
    socket.on('error', () => {});
  }

  get isEnded() {
    return this.said.includes('end');
  }

  start() {
    this.#say({ type: 'started', callId: this.call, remainingSeconds: 600 });
  }

  // One turn is all that a take of the drive has, and the service counts them from one.
  write(text) {
    this.#say({ type: 'turn', turn: 1, text });
  }

  end(text) {
    this.last = { type: 'ended', stop: 'completed', code: null, text, seconds: 1, charged: '0', allowance: null };
    if (!this.isClosed) this.#say(this.last);
  }

  #say(message) {
    this.#socket.write(framed(TEXT, Buffer.from(JSON.stringify(message))));
  }

  // Whatever a caller sends is masked by four bytes before it. Its sounds are longer than 125 bytes and shorter than 65,536.
  #read(piece) {
    this.#waiting = Buffer.concat([this.#waiting, piece]);

    while (this.#waiting.length >= 6) {
      const short = this.#waiting[1] & 127;
      const head = short === 126 ? 8 : 6;
      if (this.#waiting.length < head) return;

      const length = short === 126 ? this.#waiting.readUInt16BE(2) : short;
      if (this.#waiting.length < head + length) return;

      const mask = this.#waiting.subarray(head - 4, head);
      const body = this.#waiting.subarray(head, head + length).map((byte, at) => byte ^ mask[at % 4]);
      const kind = this.#waiting[0] & 15;
      this.#waiting = this.#waiting.subarray(head + length);
      this.#hear(kind, Buffer.from(body));
    }
  }

  #hear(kind, body) {
    if (kind === SOUND) this.sounds += 1;
    if (kind === TEXT) this.said.push(JSON.parse(body.toString()).type);
    if (kind === PING) this.#socket.write(framed(PONG, body));
    if (kind === CLOSE) this.#socket.end(framed(CLOSE, body));
  }
}

export class LiveDoor {
  sessions = [];

  // False where somebody asks for another door.
  open(request, socket) {
    const [, call] = /^\/v1\/calls\/([^/]+)\/transcription\?label=talk$/.exec(request.url) ?? [];
    if (!call || request.headers['sec-websocket-protocol'] !== PROTOCOL) return false;

    const accepts = createHash('sha1').update(request.headers['sec-websocket-key'] + JOINS).digest('base64');
    const head = ['HTTP/1.1 101 Switching Protocols', 'Upgrade: websocket', 'Connection: Upgrade'];
    socket.write([...head, `Sec-WebSocket-Accept: ${accepts}`, `Sec-WebSocket-Protocol: ${PROTOCOL}`, '', ''].join('\r\n'));
    this.sessions.push(new Session(call, socket));
    return true;
  }

  // The words of a session that has not ended are not to be had yet. None for a call that is no session.
  result(call) {
    const session = this.sessions.find((each) => each.call === call);
    if (!session) return null;

    return session.last ? { status: 200, told: session.last } : { status: 409, told: { code: 'conflict', allowance: null } };
  }
}
