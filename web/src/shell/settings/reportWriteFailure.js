// The Sentry report of an account write the server failed with a 5xx: its static operation, the page's route family and the
// answer's status, and nothing a person wrote nor the exception's text. A refusal (a 4xx: a name not taken, a session that has
// lapsed) is the person's to act on, and a request lost on the way is the connection's: neither is an Issue.

import { routeFamily } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';

export function reportWriteFailure(operation, error) {
  const status = error?.status ?? 0;
  if (status < 500) return;
  captureError('account', operation, '', routeFamily(window.location), { status: String(status) });
}
