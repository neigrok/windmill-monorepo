// How a write made on the settings page, Connect or a tool's consent page ended when it did not land, from the status the
// server answered (0 for a request lost on the way). `lapsed`: the session had ended (a 401), which signing in again mends,
// so the page says so and never asks to try again. `failed`: anything else. A 5xx among them also reports to Sentry, once,
// under the write's static operation with the page's route family and the answer's status, and nothing a person wrote nor the
// exception's text. A refusal (another 4xx: a name not taken) is the person's to act on and a request lost on the way is the
// connection's: neither is an Issue.

import { routeFamily } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';

export function writeFailure(operation, status = 0) {
  if (status === 401) return 'lapsed';
  if (status >= 500) captureError('account', operation, '', routeFamily(window.location), { status: String(status) });
  return 'failed';
}
