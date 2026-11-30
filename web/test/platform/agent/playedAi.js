// A played AI service and the engine's runtime for a product's Coach tests: no test calls the AI service or a provider.

// An allowance that lets a question through.
export const okAllowance = Object.freeze({ tier: 'free', period: 'calendar_month_utc', limit: '1', used: '0', reserved: '0', remaining: '1', resetsAt: null,
  budgetResetsAt: null, code: 'ok', capabilities: { text: { large: 'large', medium: 'medium', small: 'small' }, transcription: false } });

// A round's `ended` event: how it stopped and the assistant message's parts.
export const ended = (stop, parts) => ({ id: 9, event: 'ended', data: { stop, message: { role: 'assistant', parts, carry: 'c' }, charged: '0', allowance: null } });

// The AI client a turn calls: each round answers the next of `rounds`, a function of the request that may stream text
// first, and a recovery reads `result`. `requests` keeps what each round was asked.
export function playedAi(rounds, { result = null, allowance = okAllowance } = {}) {
  const requests = [];
  return {
    requests,
    connected: () => true,
    clearPass() {},
    allowance: async () => allowance,
    text: async (options) => {
      requests.push(options);
      const round = rounds.shift();
      if (!round) throw new Error('no round left to play');
      return round(options);
    },
    result: async (options) => result(options),
  };
}

// The engine's runtime with a clock at 0, serial call ids of 22 characters, and a lock that grants unless `withLock` says
// otherwise.
export function runtime(withLock = (id, options, body) => body(true)) {
  let serial = 0;
  return { now: () => 0, newId: () => `call${String(++serial).padStart(18, '0')}`, withLock };
}
