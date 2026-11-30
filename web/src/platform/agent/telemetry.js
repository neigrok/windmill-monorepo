// What a product's telemetry adapter may say of a turn and of an error it met: closed lists and a stack with its message
// struck, so no question, answer, input, result, pass or id leaves through an event or a report.

// A turn's code: what the engine, the pass door or the AI service answered (Coach engine §7), or the device's own.
export const CODES = new Set(['subject_exhausted', 'free_day_exhausted', 'free_month_exhausted', 'concurrency_exhausted', 'rate_limited', 'busy',
  'paused', 'unauthenticated', 'invalid_installation', 'device_bound', 'installation_rate_limited', 'installation-unkeepable',
  'client-update-required', 'anonymous_ai_unavailable', 'unavailable',
  'provider_unavailable', 'provider_failed', 'provider_rejected', 'accounting_unavailable', 'result_gone', 'answer-timeout', 'model-call-limit',
  'invalid_request', 'invalid-answer', 'untrusted-origin', 'unsupported-media-type', 'too_large', 'funding_required', 'conflict',
  'call_unknown', 'picture_gone', 'pass_expired', 'pass_missing', 'pass_signature', 'pass_audience', 'pass_malformed', 'stopped',
  'host-fault']);

// The kinds of error a report may name, as the beacon's are; anything else reads `other`.
export const ERROR_KINDS = new Set(['Error', 'TypeError', 'RangeError', 'ReferenceError', 'SyntaxError', 'URIError', 'EvalError', 'AggregateError',
  'DOMException', 'HostUnavailable', 'TurnRecordRefused', 'TransportFailure', 'TimeoutError', 'AbortError']);
export const kindOf = (error) => (ERROR_KINDS.has(error?.name) ? error.name : 'other');

// The stack of an error the turn met, with its message struck wherever it stands, so the frames reach Sentry and nothing
// said does.
export function frames(error) {
  const stack = String(error?.stack ?? '');
  const message = typeof error?.message === 'string' ? error.message : '';
  return message ? stack.split(message).join('') : stack;
}
