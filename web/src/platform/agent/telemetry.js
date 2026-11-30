// What a product's telemetry adapter may say of a turn and of an error it met: closed lists and the frames of a stack,
// so no question, answer, input, result, pass or id leaves through an event or a report.

// A turn's code: what the engine, the pass door or the AI service answered (Coach engine §7), or the device's own.
export const CODES = new Set(['subject_exhausted', 'free_day_exhausted', 'free_month_exhausted', 'concurrency_exhausted', 'rate_limited', 'busy',
  'paused', 'unauthenticated', 'invalid_installation', 'device_bound', 'installation_rate_limited', 'installation-unkeepable',
  'client-update-required', 'anonymous_ai_unavailable', 'unavailable',
  'provider_unavailable', 'provider_failed', 'provider_rejected', 'accounting_unavailable', 'result_gone', 'answer-timeout', 'model-call-limit',
  'invalid_request', 'invalid-answer', 'untrusted-origin', 'unsupported-media-type', 'too_large', 'funding_required', 'conflict',
  'call_unknown', 'picture_gone', 'pass_expired', 'pass_missing', 'pass_signature', 'pass_audience', 'pass_malformed', 'stopped',
  'host-fault']);

// The kinds of error a report may name, as the beacon's are, and the names a store's failure carries: those the
// browser's storage, its locks and IndexedDB raise, and the sync engine's own. Anything else reads `other`.
export const ERROR_KINDS = new Set(['Error', 'TypeError', 'RangeError', 'ReferenceError', 'SyntaxError', 'URIError', 'EvalError', 'AggregateError',
  'DOMException', 'HostUnavailable', 'TurnRecordRefused', 'TransportFailure', 'TimeoutError', 'AbortError',
  'QuotaExceededError', 'SecurityError', 'InvalidStateError', 'InvalidAccessError', 'NotFoundError', 'NotSupportedError', 'NotReadableError',
  'TransactionInactiveError', 'ReadOnlyError', 'DataError', 'DataCloneError', 'ConstraintError', 'VersionError', 'UnknownError', 'ReplicaChanged']);
export const kindOf = (error) => (ERROR_KINDS.has(error?.name) ? error.name : 'other');

// The frames of what a turn threw and nothing else of it: from the end of its stack, the lines that name a place in the
// code, as Sentry reads them. The message a stack opens with, whatever it says now or said when it was made, stays
// behind, and so does the text of a thrown value that is no error.
const FRAME = /^(?:\s+at\s|[^\s@]*(?: code)?@)/;
const PLACE = /:\d+:\d+\)?\s*$/;
export function frames(error) {
  const lines = typeof error?.stack === 'string' ? error.stack.trimEnd().split('\n') : [];
  let first = lines.length;
  while (first > 0 && FRAME.test(lines[first - 1])) first -= 1;
  return lines.slice(first).filter((line) => PLACE.test(line)).join('\n');
}
