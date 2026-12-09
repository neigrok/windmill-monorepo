import { AiClient } from '../../platform/ai/client.js';
import { HttpAiTransport } from '../../platform/ai/wire.js';
import { routeFamily } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';
import { API_BASE } from '../apiBase.js';

// What the AI client could not read, by the door that answered it: `pass` for the backend's pass door, `answer` for the
// AI service's allowance.
function reportAllowanceFailure(reason) {
  const route = typeof window === 'undefined' ? '' : routeFamily(window.location);
  captureError('billing', 'allowance.read', new Error('allowance.read').stack, route, { reason });
}

// The account's AI allowance as the AI service answers it (AI service §6.3), read under a pass for `use`: the service
// answers the account's allowance whatever use names the pass. A client of its own asks a new pass each read, so the
// answer is of the plan the account holds now. `disabled` where this Windmill runs no AI, its pass door absent, so the
// meter is absent rather than $0; `error` for every other failure, of which the client reports what it could not read.
export async function fetchAllowance(use, report = reportAllowanceFailure) {
  const telemetry = { failure: (operation) => report(operation === 'ai-pass' ? 'pass' : 'answer') };
  const ai = new AiClient({ transport: new HttpAiTransport({ base: API_BASE }), telemetry });
  const answer = await ai.allowance({ use: use.name, version: use.version });
  if (!answer.failure) return { status: 'ready', allowance: answer };
  if (answer.failure.code === 'anonymous_ai_unavailable') return { status: 'disabled', allowance: null };
  return { status: 'error', allowance: null };
}
