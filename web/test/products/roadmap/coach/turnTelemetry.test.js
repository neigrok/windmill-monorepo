// What Roadmap Coach's adapter reports for a failure the engine, the AI client or the installation hands it: an operation
// it names, and each label of a closed list.

import assert from 'node:assert/strict';
import { register } from 'node:module';
import test from 'node:test';

register('../../../jsxLoader.mjs', import.meta.url);

const { RoadmapProfile } = await import('../../../../src/products/roadmap/coach/profile.js');
const { TurnRecordRefused } = await import('../../../../src/products/roadmap/coach/turnHost.js');
const { RoadmapTurnTelemetry } = await import('../../../../src/products/roadmap/coach/turnTelemetry.js');
const { Installation } = await import('../../../../src/platform/ai/installation.js');

function adapter() {
  const reports = [];
  const profile = new RoadmapProfile();
  const telemetry = new RoadmapTurnTelemetry({ catalog: profile.catalog, outcomes: Object.keys(profile.words.refusals), event() {}, capture: (...args) => reports.push(args) });
  return { telemetry, reports, sent: () => reports.map(([kind, message, , route, tags]) => ({ kind, message, route, tags })) };
}

test('a failure is reported under an operation the adapter names, any other name as a fault of roadmap\'s own, with the installation\'s kind kept as a closed label', () => {
  const { telemetry, sent } = adapter();
  telemetry.failure('ai-call', new TypeError('where do I start?'));
  telemetry.failure('ai-pass');
  telemetry.failure('where do I start?', undefined);
  for (const kind of ['issue', 'bind', 'storage', 'where do I start?']) telemetry.failure('ai-installation', undefined, kind);
  assert.deepEqual(sent(), [
    { kind: 'TypeError', message: 'ai-call', route: '/app/roadmap', tags: { operation: 'ai-call' } },
    { kind: 'other', message: 'ai-pass', route: '/app/roadmap', tags: { operation: 'ai-pass' } },
    { kind: 'other', message: 'roadmap-coach-turn', route: '/app/roadmap', tags: { failure_kind: 'other' } },
    { kind: 'other', message: 'ai-installation', route: '/app/roadmap', tags: { operation: 'ai-installation', failure_kind: 'issue' } },
    { kind: 'other', message: 'ai-installation', route: '/app/roadmap', tags: { operation: 'ai-installation', failure_kind: 'bind' } },
    { kind: 'other', message: 'ai-installation', route: '/app/roadmap', tags: { operation: 'ai-installation', failure_kind: 'storage' } },
    { kind: 'other', message: 'ai-installation', route: '/app/roadmap', tags: { operation: 'ai-installation', failure_kind: 'other' } },
  ]);
});

test('an installation given the adapter reports what failed: a refused issue, a failed bind and a copy it cannot read arrive apart', async () => {
  const { telemetry, sent } = adapter();
  const browser = (held) => {
    const kept = new Map(Object.entries(held));
    return { storage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => { kept.set(key, value); }, removeItem: (key) => { kept.delete(key); } }, locks: null };
  };
  const answering = (status, body) => async () => new Response(JSON.stringify(body), { status });
  await new Installation({ ...browser({}), telemetry, fetch: answering(400, { error: 'Anonymous AI access could not be started.', code: 'invalid_client_address' }) }).credential({ issue: true }).catch(() => {});
  await new Installation({ ...browser({ 'windmill:ai-installation': 'not a credential' }), telemetry, fetch: answering(500, {}) }).credential({ issue: true }).catch(() => {});
  await new Installation({ ...browser({ 'windmill:ai-installation': 'A'.repeat(43) }), telemetry, fetch: answering(500, {}) }).signedInAs('account-a');
  assert.deepEqual(sent().map(({ message, tags }) => ({ message, tags })), [
    { message: 'ai-installation', tags: { operation: 'ai-installation', failure_kind: 'issue' } },
    { message: 'ai-installation', tags: { operation: 'ai-installation', failure_kind: 'storage' } },
    { message: 'ai-installation', tags: { operation: 'ai-installation', failure_kind: 'bind' } },
  ]);
});

test('a turn\'s record that refused its own write reports roadmap-coach-turn refusal with the refusal\'s code as a closed label, and no word of its message', () => {
  const { telemetry, reports, sent } = adapter();
  telemetry.fault('refusal', new TurnRecordRefused('stale'));
  telemetry.fault('refusal', new TurnRecordRefused('tooLarge'));
  telemetry.fault('refusal', new TurnRecordRefused('where do I start?'));
  telemetry.failure('agent-host', new TypeError('undefined is not a function'));
  assert.deepEqual({ sent: sent(), said: reports.some(([, , stack]) => /refused|where do I start/.test(stack)) }, { said: false, sent: [
    { kind: 'TurnRecordRefused', message: 'roadmap-coach-turn', route: '/app/roadmap', tags: { failure_kind: 'refusal', code: 'stale' } },
    { kind: 'TurnRecordRefused', message: 'roadmap-coach-turn', route: '/app/roadmap', tags: { failure_kind: 'refusal', code: 'tooLarge' } },
    { kind: 'TurnRecordRefused', message: 'roadmap-coach-turn', route: '/app/roadmap', tags: { failure_kind: 'refusal', code: 'other' } },
    { kind: 'TypeError', message: 'agent-host', route: '/app/roadmap', tags: { operation: 'agent-host' } },
  ] });
});
