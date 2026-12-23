// §6.2 push and §6.6 faults: `budget` counts admissions before `retry` (PUSH_WORK_MS as a count), and
// `faultOf(replica, n)` injects a transient or a deterministic fault. Ordinary results fill a batch within
// PUSH_RESPONSE_MAX_BYTES, each n with all its copies, the first n whatever its size (§6.2 step 5).

import { CONSTANTS } from '../core/constants.js';
import { jcs } from '../core/jcs.js';
import { bodyBytes, intentDigest, pushResponseBytes } from '../core/wire.js';
import { credentialFails } from './credentials.js';
import { admit } from './admit.js';
import { liveEventsOf } from './pull.js';

function isObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

// §7.7 step 1: the refusals a client recovers from, sending the write again.
const RECOVERED = ['clock-skew', 'base-unknown', 'out-of-turn'];
const PUSH_KEYS = ['account', 'ackThrough', 'intents', 'replica'];
const REPLICA_ID = /^rp_[0-9a-f]{32}$/;

// §9.3: exactly {replica, account, ackThrough, intents}, with a replica id of D-3's pattern, a string
// account and safe integers (§9.1).
function isWellFormed(request) {
  return isObject(request)
    && Object.keys(request).sort().join() === PUSH_KEYS.join()
    && typeof request.replica === 'string' && REPLICA_ID.test(request.replica)
    && typeof request.account === 'string'
    && Number.isSafeInteger(request.ackThrough) && request.ackThrough >= 0
    && Array.isArray(request.intents)
    && request.intents.every((intent) => isObject(intent) && Number.isSafeInteger(intent.n) && intent.n >= 1);
}

// Each text an intent writes, by its scope, record and field.
function textsOf({ scope, d }) {
  return (Array.isArray(d) ? d : []).filter(isObject).flatMap(({ t, id, x }) => Object.keys(isObject(x) ? x : {}).map((name) => jcs([scope, t, id, name])));
}

// Answers {state, response, live, frames}: `live` is every admission's change frame and death events in
// order (§6.8), `frames` its change frames alone. The envelope is checked in §9.1's order; the body as
// received is `jcs(request)`, measured before its shape. `account` is the account the request is served
// as, as pull takes it, and every answer carries it as `as`; a 401 carries null.
export function push({ state, registry, product, account = null, credential, request, serverNow, budget = Infinity, faultOf = () => null, limits = CONSTANTS }) {
  const head = { serverTime: serverNow, epoch: state.epoch, as: account };
  const answer = (status, error, as = account) => ({ state, response: { status, body: { ...head, as, error } }, live: [], frames: [] });
  if (credentialFails(account, credential) || account === null) return answer(401, 'unauthenticated', null);
  if (bodyBytes(request) > limits.PUSH_MAX_BYTES) return answer(413, 'request-too-large');
  if (!isWellFormed(request)) return answer(400, 'malformed');
  if (request.intents.length > limits.PUSH_MAX_INTENTS) return answer(413, 'request-too-large');
  const { replica } = request;
  if (request.account !== account) return answer(409, 'account-mismatch');
  const bound = state.replicas[replica];
  if (bound && bound.account !== request.account) return answer(409, 'replica-foreign');

  let work = state.clone();
  work.replicas[replica] ??= { account: request.account, lastN: 0 };
  const results = [];
  const comingAgain = new Set();
  const live = [];
  const conflict = (error) => {
    if (!bound && work.replicas[replica].lastN === 0) delete work.replicas[replica];
    return { state: work, response: { status: 409, body: { ...head, error } }, live, frames: live.filter((event) => event.frame) };
  };
  let retry;
  let admitted = 0;
  let scopedResult = false;
  const intents = [...request.intents].sort((a, b) => a.n - b.n);
  const responseBound = Math.min(limits.PUSH_RESPONSE_MAX_BYTES, CONSTANTS.PUSH_RESPONSE_MAX_BYTES);
  // §6.2 step 5: carries an intent's result with every copy while they fit or it comes first, else stops before it (false).
  const carry = (intent, result) => {
    const { n } = intent;
    const copies = intents.filter((each) => each.n === n).map(() => ({ n, ...result }));
    const follows = results.length === 0 || results.at(-1).n === n;
    if (!follows && pushResponseBytes([...results, ...copies], state.epoch, account) > responseBound) {
      retry = { n, retryAfterMs: 0 };
      return false;
    }
    results.push({ n, ...result });
    if (RECOVERED.includes(result.code)) for (const text of textsOf(intent)) comingAgain.add(text);
    return true;
  };
  for (const intent of intents) {
    const { n } = intent;
    const digest = intentDigest(intent);
    const binding = work.replicas[replica];
    if (n > binding.lastN + 1) return conflict('gap');
    const scoped = registry.command(intent.cmd?.name)?.scopedEffects === true;
    if (scopedResult && n === results[0].n) {
      if (work.resultOf(replica, n)?.digest !== digest) return conflict('replica-forked');
      continue;
    }
    if (scopedResult || (scoped && results.length)) {
      retry = { n, retryAfterMs: 0 };
      break;
    }
    scopedResult = scoped;
    if (n <= binding.lastN) {
      const stored = work.resultOf(replica, n);
      if (!stored || stored.result === null || stored.digest !== digest) return conflict('replica-forked');
      if (!carry(intent, stored.result)) break;
      continue;
    }
    if (n > binding.lastN + 1) return conflict('gap');
    if (admitted >= budget) {
      retry = { n, retryAfterMs: 0 };
      break;
    }
    admitted += 1;
    const fault = faultOf(replica, n);
    if (fault === 'transient') {
      retry = { n, retryAfterMs: 1000 };
      break;
    }
    if (fault === 'fault') {
      const previous = work.resultOf(replica, n);
      const faults = (previous?.digest === digest ? previous.faults : 0) + 1;
      if (faults < limits.K_POISON) {
        work.putResult(replica, { n, digest, result: null, faults });
        retry = { n, retryAfterMs: 0 };
        break;
      }
      const poisoned = { s: 'refused', code: 'internal' };
      work.putResult(replica, { n, digest, result: poisoned, faults });
      binding.lastN = n;
      if (!carry(intent, poisoned)) break;
      continue;
    }
    // §6.2 step 4: a write whose text's earlier write comes again comes again after it.
    const overtakes = textsOf(intent).some((text) => comingAgain.has(text));
    const outcome = overtakes ? { result: { s: 'refused', code: 'out-of-turn' }, state: work, writes: [], killed: [] }
      : admit({ state: work, registry, product, origin: { kind: 'replica', account, replica, n }, intent, serverNow, limits });
    work = outcome.state;
    work.putResult(replica, { n, digest, result: outcome.result, faults: 0 });
    work.replicas[replica].lastN = n;
    live.push(...liveEventsOf(work, outcome, limits));
    if (!carry(intent, outcome.result)) break;
  }
  work.pruneResults(replica, Math.min(request.ackThrough, work.replicas[replica].lastN));
  const body = { ...head, lastN: work.replicas[replica].lastN, results };
  if (retry) body.retry = retry;
  return { state: work, response: { status: 200, body }, live, frames: live.filter((event) => event.frame) };
}
