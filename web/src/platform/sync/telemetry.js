import { track } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';

// The engine's step events and failure operations, each with its row in web/OBSERVABILITY.md.
export const EVENTS = new Set(['sync-start', 'sync-commit', 'sync-release', 'sync-undo', 'sync-inverse', 'sync-signin',
  'sync-signout', 'sync-auth-paused', 'sync-upgrade', 'sync-persist', 'sync-leader',
  'sync-digest-mismatch', 'sync-push-malformed', 'sync-refused', 'sync-writer', 'sync-store-cleared']);
export const OPERATIONS = new Set(['storage', 'store-version', 'store-upgrade', 'transport', 'live', 'leadership', 'observer', 'auth', 'joined', 'hook',
  'orphan-origin-gone', 'composition']);
const STOPS = new Set(['composition-missing', 'composition-mismatch']);
const COMPOSITION_NAME = /^[a-z][a-z0-9-]{0,63}$/;
const OUTCOMES = new Set(['ok', 'denied', 'unavailable', 'pending', 'settled', 'paused', 'failed', 'acquired', 'released',
  'superseded', 'reloaded', 'not-writable']);

// The first `limit` reports of one kind in each minute, at most 100.
function allowance(now, limit) {
  const most = Math.min(100, Math.max(0, limit));
  let start = now(), used = 0;
  return () => {
    if (now() - start >= 60_000) { start = now(); used = 0; }
    return used++ < most;
  };
}

// Failures, step events and writer timings each spend their own allowance; writer timings sample each minute's first writes.
// A store of a product's own rails names them, `rails`, on each event and failure; the shared store names none.
export function syncTelemetry({ event = (name, props) => track(name.replaceAll('-', '_'), props),
  failure = (operation, tags) => captureError('sync', `sync-${operation}`, '', '/sync', tags),
  now = Date.now, limit = 30, writerLimit = 10, rails = null } = {}) {
  const failures = allowance(now, limit), steps = allowance(now, limit), writers = allowance(now, writerLimit);
  return {
    event(name, props = {}) {
      if (!EVENTS.has(name) || !(name === 'sync-writer' ? writers : steps)()) return;
      const safe = {};
      if (['product', 'tree', 'overlay', 'device'].includes(props.scopeKind)) safe.scopeKind = props.scopeKind;
      for (const key of ['durationMs', 'queueMs']) if (Number.isSafeInteger(props[key]) && props[key] >= 0) safe[key] = Math.min(60_000, props[key]);
      for (const key of ['applied', 'skipped', 'waiting']) if (Number.isSafeInteger(props[key]) && props[key] >= 0) safe[key] = Math.min(1_000, props[key]);
      if (Number.isSafeInteger(props.ageMs) && props.ageMs >= 0) safe.ageMs = Math.min(2_592_000_000, props.ageMs);
      if (OUTCOMES.has(props.outcome)) safe.outcome = props.outcome;
      if (Number.isSafeInteger(props.seq) && props.seq >= 0) safe.seq = props.seq;
      if (rails !== null) safe.rails = rails;
      try { event(name, safe); } catch { /* telemetry must not stop sync */ }
    },
    // `readsFailed`: how many stored records a read could not decode, the count alone. `stopped` and `served`: why a hello
    // stopped the store and the composition it named, a composition's name alone. True when the report went out.
    failure(operation, { readsFailed, stopped, served } = {}) {
      if (!OPERATIONS.has(operation) || !failures()) return false;
      const tags = {};
      if (Number.isSafeInteger(readsFailed) && readsFailed > 0) tags.reads_failed = String(Math.min(1_000, readsFailed));
      if (STOPS.has(stopped)) tags.stopped = stopped;
      if (typeof served === 'string' && COMPOSITION_NAME.test(served)) tags.served = served;
      if (rails !== null) tags.rails = rails;
      try { failure(operation, tags); return true; } catch { return false; }
    },
  };
}
