// John Doe's account at the other end of the cable, for the drives that sign in: the way in by a letter, and what the person
// answered about each AI feature.

const unasked = { answer: 'unasked', answeredAt: null };

export const SESSION = 'session-of-john';
export const USER = { id: 'john-doe', email: 'john@example.com', name: 'John Doe' };
export const CODE = '123456';

export class Account {
  aiAnswers = { coach: unasked, talk: unasked, echoes: unasked };

  // None where it is asked for something that is not the account's.
  answer(method, path, body) {
    const request = `${method} ${path}`;
    if (request === 'POST /v1/auth/magic-link') return { status: 200, told: { ok: true } };
    if (request === 'POST /v1/auth/verify-code') return { status: 200, told: { session: SESSION, user: USER } };
    if (request === 'GET /v1/me/ai-services') return { status: 200, told: this.aiAnswers };

    const [, feature] = /^PUT \/v1\/me\/ai-services\/(coach|talk|echoes)$/.exec(request) ?? [];
    if (!feature) return null;

    this.aiAnswers[feature] = JSON.parse(body);
    return { status: 200, told: this.aiAnswers };
  }
}
