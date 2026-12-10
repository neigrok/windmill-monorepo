import { AiClient } from '../../platform/ai/client.js';
import { HttpAiTransport } from '../../platform/ai/wire.js';
import { routeFamily } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';
import { API_BASE } from '../apiBase.js';

// A failure of the read, under the door it reached: `pass` for the backend's pass door, `answer` for the AI service's
// allowance, with the status that door answered, none where it did not.
function reportAllowanceFailure(reason, status) {
  const route = typeof window === 'undefined' ? '' : routeFamily(window.location);
  captureError('billing', 'allowance.read', new Error('allowance.read').stack, route, { reason, ...(status ? { status: String(status) } : {}) });
}

// The account's AI allowance as the AI service answers it (AI service §6.3), read under a pass for `use`, the AI use the
// registry names, since the service answers the account's allowance whatever use names the pass. A client of its own asks
// a new pass each read, so the answer is of the plan the account holds now. `disabled` where this Windmill runs no AI (no
// use named, or the pass door absent), so the meter is absent rather than $0; `error` for every other failure. What the
// client could not read is reported, and so is an answer of 5xx with no refusal the client knows, an outage of that door;
// a refusal either door explains and a request lost report nothing.
export async function fetchAllowance(use, report = reportAllowanceFailure) {
  if (!use) return { status: 'disabled', allowance: null };
  const reached = { reason: null, status: null };
  const fetch = async (url, init) => {
    Object.assign(reached, { reason: String(url).endsWith('/v1/ai/passes') ? 'pass' : 'answer', status: null });
    const response = await globalThis.fetch(url, init);
    reached.status = response.status;
    return response;
  };
  let reported = false;
  const telemetry = { failure: (operation) => {
    reported = true;
    report(operation === 'ai-pass' ? 'pass' : 'answer', reached.status);
  } };
  const ai = new AiClient({ transport: new HttpAiTransport({ base: API_BASE, fetch }), telemetry });
  const answer = await ai.allowance({ use: use.name, version: use.version });
  if (!answer.failure) return { status: 'ready', allowance: answer };
  if (answer.failure.code === 'anonymous_ai_unavailable') return { status: 'disabled', allowance: null };
  if (!reported && answer.failure.code === null && reached.status >= 500) report(reached.reason, reached.status);
  return { status: 'error', allowance: null };
}
