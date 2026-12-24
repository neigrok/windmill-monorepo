import { CODES, frames, kindOf } from '../../../platform/agent/telemetry.js';
import { track as trackEvent } from '../../../telemetry/beacon.js';
import { captureError } from '../../../telemetry/sentry.js';

const OTHER = 'other';
const ROUTE = '/app/roadmap';

// Why a question could not be asked, as `roadmap_coach_ask_refused` names it: an access state of Coach engine §7, in
// the labels the iPhone tells, or the page's own.
const ASK_REFUSALS = Object.freeze({ offline: 'offline', busy: 'busy', allowance: 'allowanceUsed', capacity: 'capacityUsed', 'sign-in': 'signIn',
  update: 'update', off: 'switchedOff', 'did-not-answer': 'didNotAnswer', 'too-long': 'tooLong', unsaved: 'unsaved',
  'account-changing': 'accountChanging', 'no-room': 'noRoom', gone: 'conversationGone' });
const FAULTS = new Set(['storage', 'settle', 'sweep', 'refusal']);
// The failures the engine, the AI client and the installation report through here, and what the installation says failed.
const OPERATIONS = new Set(['ai-call', 'ai-pass', 'ai-installation', 'agent-host']);
const FAILURE_KINDS = new Set(['issue', 'bind', 'storage']);
// What a turn's own record can refuse its write with (`TurnRecordRefused`): roadmap's refusal kinds, and the sync
// engine's codes (engine §9.6) for a refusal roadmap has no kind for.
const RECORD_REFUSALS = new Set(['invalid', 'taken', 'tooLarge', 'full', 'roadmapGone', 'unreachable', 'notARoot', 'stepOpensARoadmap', 'depthLimit',
  'not-found', 'scope-dead', 'forbidden', 'too-large', 'clock-skew', 'id-taken', 'id-spent', 'unknown-record', 'record-dead', 'parent-dead', 'stale',
  'cap', 'base-unknown', 'out-of-turn', 'request-conflict', 'request-running', 'internal', 'target-merged']);

// What a roadmap turn tells (Roadmap Coach §13), from the engine's telemetry port, the AI client's diagnostics and the
// page's Coach: every value is a catalog name, a known code, a closed label or a number, so no question, answer, step,
// title, input, result, pass or id leaves through here. `outcomes` are the codes a call may be refused with, the words'
// own keys, and `truncated` says whether the turn the engine just ended was cut short, which its port does not carry.
export class RoadmapTurnTelemetry {
  constructor({ catalog, outcomes, truncated = () => false, event = trackEvent, capture = captureError }) {
    this.catalog = catalog;
    this.outcomes = new Set(outcomes);
    this.truncated = truncated;
    this.track = (name, props) => { try { event(name, props); } catch { /* telling cannot stop a turn */ } };
    this.capture = (...args) => { try { capture(...args); } catch { /* telling cannot stop a turn */ } };
  }

  turn({ state, seat, code, rounds, abilityCalls, refusals, answerBytes, durationMs }) {
    const said = code === null ? undefined : CODES.has(code) ? code : OTHER;
    this.track('roadmap_coach_turn', { state, seat, truncated: this.truncated() ? 'true' : 'false', code: said, rounds, abilityCalls, refusals, answerBytes,
      durationMs: Math.round(durationMs) });
  }

  ability({ name, outcome, code }) {
    const offered = this.catalog.ability(name) ? name : OTHER;
    const came = outcome === 'ok' ? 'ok' : this.outcomes.has(code) ? code : OTHER;
    this.track('roadmap_coach_ability', { name: offered, outcome: came });
  }

  // `ai-call`, `ai-pass`, `ai-installation` and `agent-host`, each a static operation, with the error that raised it
  // where there is one. `kind` is what the installation says failed: a closed label. A name that is none of the four is a
  // fault of roadmap's own.
  failure(operation, error, kind) {
    if (!OPERATIONS.has(operation)) return this.fault(OTHER, error);
    return this.capture(kindOf(error), operation, frames(error), ROUTE, { operation,
      ...(kind === undefined ? {} : { failure_kind: FAILURE_KINDS.has(kind) ? kind : OTHER }) });
  }

  // A fault of roadmap's own around the turn: its store, a record that refused its own write, which tells its `code`, a
  // closed label, or a settling that threw.
  fault(kind, error) {
    const label = FAULTS.has(kind) ? kind : OTHER;
    this.capture(kindOf(error), 'roadmap-coach-turn', frames(error), ROUTE, { failure_kind: label,
      ...(error?.name === 'TurnRecordRefused' ? { code: RECORD_REFUSALS.has(error.code) ? error.code : OTHER } : {}) });
  }

  // A question that could not be asked, with why.
  askRefused(state) {
    const reason = ASK_REFUSALS[state] ?? OTHER;
    this.track('roadmap_coach_ask_refused', { reason });
  }

  stopped() { this.track('roadmap_coach_stopped'); }
}
