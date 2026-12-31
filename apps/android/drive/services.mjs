// Windmill's service and the AI service at the other end of the cable, as far as Coach asks either of them, and as far as a
// drive plays more of them itself.

import { createServer } from 'node:http';

export const SERVICES_PORT = 8972;

const event = (id, name, data) => `id: ${id}\nevent: ${name}\ndata: ${JSON.stringify(data)}\n\n`;
const words = (id, delta) => event(id, 'text', { delta });
const ended = (id, stop, parts) =>
  event(id, 'ended', { stop, message: { role: 'assistant', parts, carry: 'wm-carry.v1.one' }, charged: '0.01', allowance: null });

// What comes after a question: an answer that is there at once, one that only begins until `end` says the rest, or one more
// ability that Coach asks the phone for.
export const says = (text) => ({ whole: words(2, text) + ended(3, 'completed', [{ text }]) });
export const begins = (text) => ({ beginning: text });
export const calls = (id, name, input) => ({ whole: ended(2, 'tool_calls', [{ toolCall: { id, name, input } }]) });

export class Services {
  sent = [];
  results = [];
  reports = [];
  events = [];
  #answers;
  #others;
  #live;
  #open = null;
  #unknown = new Set();
  #server = createServer((request, response) => {
    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('end', () => this.#answer(request, Buffer.concat(chunks).toString(), response));
  });

  // `answers` is asked with all that was said so far, and has one of the three above: none where nobody asks Coach. `others`
  // is asked for whatever Coach has nothing to do with, by its method, its address, its body and its headers, and has a status
  // and what is told: none where it knows of nothing there. `live` is the door to live words, for a drive that speaks.
  constructor(answers, others = () => null, live = null) {
    this.#answers = answers;
    this.#others = others;
    this.#live = live;
    this.#server.on('upgrade', (request, socket) => {
      if (live?.open(request, socket)) return;

      const { status } = this.#playedByOthers(request, '');
      socket.end(`HTTP/1.1 ${status} Refused\r\nContent-Length: 0\r\n\r\n`);
    });
  }

  listen() {
    return new Promise((resolve, reject) => {
      this.#server.once('error', reject).listen(SERVICES_PORT, '127.0.0.1', resolve);
    });
  }

  close() {
    this.#server.closeAllConnections();
    this.#server.close();
  }

  end(text, whole) {
    const response = this.#open;
    this.#open = null;
    response.end(words(3, text) + ended(4, 'completed', [{ text: whole }]));
  }

  // What the app told of itself, and what a person reported in it.
  get told() {
    return [...this.events, ...this.reports].map((each) => JSON.stringify(each));
  }

  // What a drive forgot to play looks to the app like a service that fails, so it is said, and once however often it is asked for.
  #playedByOthers({ method, url, headers }, body) {
    const answer = this.#others(method, url, body, headers);
    if (answer) return answer;

    const asked = `${method} ${url.split('?')[0]}`;
    if (!this.#unknown.has(asked)) console.log(`         the app asked for ${asked}, which this drive does not play`);
    this.#unknown.add(asked);
    return { status: 404, told: { error: 'not-found' } };
  }

  #answer(request, body, response) {
    const json = (status, told) => response.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(told));
    const path = request.url.split('?')[0];
    if (path === '/v1/ai/installations') return json(201, { allowance: null, bound: false, credential: 'i'.repeat(43) });
    if (path === '/v1/ai/passes') return json(200, { expiresIn: 600_000, pass: 'pass' });

    if (path === '/v1/feedback') {
      this.reports.push(JSON.parse(body));
      return json(202, { ok: true });
    }

    if (path === '/v1/events') {
      const { events } = JSON.parse(body);
      this.events.push(...events);
      return json(202, { accepted: events.length });
    }

    const [, call, kind] = /^\/v1\/calls\/([^/]+)\/(\w+)$/.exec(path) ?? [];
    if (!call) {
      const { status, told } = this.#playedByOthers(request, body);
      return json(status, told);
    }

    const spoken = kind === 'result' ? this.#live?.result(call) : null;
    if (spoken) return json(spoken.status, spoken.told);

    response.writeHead(200, { 'content-type': 'text/event-stream' });
    const began = event(1, 'started', { callId: call, served: 'small', maxTokens: 100 });
    if (kind !== 'text') {
      this.results.push(call);
      response.end(began + words(2, 'Big ') + words(3, 'answer') + ended(4, 'completed', [{ text: 'Big answer' }]));
      return;
    }

    this.sent.push(call);
    const { whole, beginning } = this.#answers(body.replaceAll(/\\+"/g, '"'));
    if (whole) return response.end(began + whole);

    response.write(began + words(2, beginning));
    this.#open = response;
  }
}
