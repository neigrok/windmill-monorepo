import { track } from '../../../telemetry/beacon.js';
import { captureError } from '../../../telemetry/sentry.js';
import { CODES, frames, kindOf } from '../../../platform/agent/telemetry.js';

const OTHER = 'other';
const ROUTE = '/app/gym';

const ABILITY_OUTCOMES = new Set(['ok', 'not-offered', 'seat-required', 'invalid-input', 'invalid-arguments', 'refused', 'load-floor',
  'result-too-large', 'coach-turn-volume', 'one-proposal', 'one-note', 'stopped', 'product-refused']);
const FAULTS = new Set(['storage', 'share', 'refusal', 'settle', 'picture', 'decode']);
// The Coach messages this page has reported unreadable, by id: each is reported once while the page lives.
const unreadable = new Set();
const ASK_OUTCOMES = new Set(['answered', 'cancelled', 'refused', 'failed', 'interrupted', 'gone', 'capped', 'offline', 'absent']);
// What a turn tells (gym Coach on the AI service §11), from the engine's telemetry port and from the host: every value
// is a catalog name, a known code or a number, so no question, answer, input, result, pass or id leaves through here.
export class GymTurnTelemetry {
  constructor({ catalog, event = track, report = captureError }) {
    this.catalog = catalog;
    this.event = (name, props) => { try { event(name, props); } catch { /* telling cannot stop a turn */ } };
    this.report = (...args) => { try { report(...args); } catch { /* telling cannot stop a turn */ } };
  }

  turn({ state, seat, code, rounds, abilityCalls, refusals, answerBytes, durationMs }) {
    this.event('coach_turn', { state, seat, ...(code === null ? {} : { code: CODES.has(code) ? code : OTHER }), rounds,
      ability_calls: abilityCalls, refusals, answer_bytes: answerBytes, duration_ms: Math.round(durationMs) });
  }

  ability({ name, outcome, code }) {
    const said = outcome === 'ok' ? 'ok' : code;
    this.event('coach_ability', { name: this.catalog.ability(name) ? name : OTHER, outcome: ABILITY_OUTCOMES.has(said) ? said : OTHER });
  }

  // `ai-call`, `ai-pass` and `agent-host`, each a static operation, with the error that raised it where there is one.
  failure(operation, error) {
    this.report(kindOf(error), operation, frames(error), ROUTE, { operation });
  }

  // A fault of gym's own around the turn: its store, a record that refused its own write, or the Share door.
  fault(kind, error) {
    const label = FAULTS.has(kind) ? kind : OTHER;
    this.report(kindOf(error), 'gym-coach-turn', frames(error), ROUTE, { failure_kind: label });
  }

  // A Coach message whose calls or receipt this build cannot read, drawn without them: a decode failure of Coach's store,
  // reported once a message, with nothing of the message.
  unreadable(message) {
    if (unreadable.has(message.record)) return;
    unreadable.add(message.record);
    this.fault('decode', new Error('a Coach message holds calls or a receipt this build cannot read'));
  }

  started() { this.event('gym_ask_started', { screen: 'coach' }); }

  // A conversation deleted from History: `deleted`, `answering` (its turn runs here), `refused` or `failed`.
  deleted(outcome) { this.event('coach_conversation_delete', { outcome: ['deleted', 'answering', 'refused', 'failed'].includes(outcome) ? outcome : OTHER }); }

  // A picture chosen for a question: `attached`, or `failed` when the browser could not prepare it.
  picture(outcome) { this.event('coach_picture', { outcome: outcome === 'attached' ? 'attached' : 'failed' }); }

  // How a send settled, as the lifter met it: `answered`, `cancelled`, `refused`, `failed`, `interrupted` (the seat changed
  // under it), `gone` (its conversation was deleted elsewhere), `capped` (the allowance or the shared capacity), `offline`
  // or `absent` (no Coach on this server).
  asked(outcome, durationMs = null) {
    this.event('gym_ask_outcome', { screen: 'coach', outcome: ASK_OUTCOMES.has(outcome) ? outcome : OTHER,
      ...(durationMs === null ? {} : { duration_ms: Math.round(durationMs) }) });
  }
}
