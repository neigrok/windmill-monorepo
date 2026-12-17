import { AiServiceAnswers, Answer, FEATURES } from './answers.js';

// A request of the account's door that brought no answers: `lost`, `refused` with the answer's status, or `unreadable`.
export class AccountDoorFailure extends Error {
  constructor(kind, status = null) {
    super(`the ai-services door ${kind}`);
    this.name = 'AccountDoorFailure';
    this.kind = kind;
    this.status = status;
  }
}

// The account's answers as `GET /v1/me/ai-services` and every `PUT` reply carry them; a feature this client does not know is passed over.
export class AiServicesIn {
  constructor(json) {
    if (json === null || typeof json !== 'object') throw new RangeError('the answers are an object');

    const byFeature = {};
    for (const feature of FEATURES) {
      const held = json[feature];
      if (held === null || typeof held !== 'object') throw new RangeError(`the answers hold no answer for ${feature}`);
      byFeature[feature] = new Answer(held.answer, held.answeredAt);
    }
    this.answers = new AiServiceAnswers(byFeature);
  }
}

// One answer as `PUT /v1/me/ai-services/{feature}` takes it, and as the device copy keeps it.
export class AnswerOut {
  constructor(answer) {
    this.answer = answer.value;
    this.answeredAt = answer.answeredAt;
  }
}

// The account's door over HTTP, session-authenticated as `/v1/me` is; each request is given up after `waitMs`.
export class HttpAccountDoor {
  constructor({ base = '', fetch = (...request) => globalThis.fetch(...request), timers = globalThis, waitMs = 10_000 } = {}) {
    Object.assign(this, { base, fetch, timers, waitMs });
  }

  read() { return this.request('GET', '/v1/me/ai-services', null); }

  write({ feature, answer }) { return this.request('PUT', `/v1/me/ai-services/${feature}`, new AnswerOut(answer)); }

  // The account's answers, or an AccountDoorFailure; a 404 the door did not word as `unknown-feature` is a door not yet there, so lost.
  async request(method, path, body) {
    const controller = new AbortController();
    const timer = this.timers.setTimeout(() => controller.abort(), this.waitMs);
    const sent = body === null ? {} : { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) };
    try {
      let response;
      try {
        response = await this.fetch(`${this.base}${path}`, { method, credentials: 'include', cache: 'no-store', signal: controller.signal, ...sent });
      } catch {
        throw new AccountDoorFailure('lost');
      }

      if (response.status !== 200) {
        const refusal = await response.json().catch(() => null);
        if (response.status === 404 && refusal?.code !== 'unknown-feature') throw new AccountDoorFailure('lost', 404);
        throw new AccountDoorFailure('refused', response.status);
      }

      try {
        return new AiServicesIn(await response.json()).answers;
      } catch {
        throw new AccountDoorFailure(controller.signal.aborted ? 'lost' : 'unreadable', 200);
      }
    } finally {
      this.timers.clearTimeout(timer);
    }
  }
}
