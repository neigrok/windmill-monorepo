import { accessState } from './turn.js';

// Why a send could not go, in the access states of Coach engine §7, or the page's own: the answer running in another
// tab, a question past its bound. `resetsAt` is when a cap the AI service named ends.
/** @typedef {{ state: 'offline' | 'busy' | 'allowance' | 'capacity' | 'sign-in' | 'update' | 'off' | 'did-not-answer' | 'too-long', period?: 'day' | 'month', resetsAt?: number | null }} TurnRefusal */

// What one allowance or failure says to the person (Coach engine §7).
/** @param {{ source?: string, code: string | null, status?: number, allowance?: any }} failure @returns {TurnRefusal} */
export function refusalOf(failure) {
  const state = accessState(failure);
  if (state === 'allowance') return { state, resetsAt: failure.allowance?.resetsAt ?? null };
  if (state === 'capacity') return { state, period: failure.code === 'free_day_exhausted' ? 'day' : 'month', resetsAt: failure.allowance?.budgetResetsAt ?? null };
  return { state };
}

// The AI client the engine calls, which remembers the last failure it answered: the allowance a refusal carries, which
// says what holds a request and when a cap ends, is the product's to read, never the engine's.
export class Witnessed {
  constructor(client) {
    this.client = client;
    this.failure = null;
  }

  connected() { return this.client.connected(); }
  clearPass() { this.client.clearPass(); }
  allowance(options) { return this.client.allowance(options); }
  async text(options) { return this.witnessed(await this.client.text(options)); }
  async result(options) { return this.witnessed(await this.client.result(options)); }

  witnessed(answer) {
    this.failure = answer.failure ?? (answer.event === 'failed'
      ? { source: 'text', code: answer.data.code, admission: 'admitted', allowance: answer.data.allowance } : null);
    return answer;
  }
}
