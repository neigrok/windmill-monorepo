import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { conform, conformDelta } from '../../core/conform.js';
import { Registry } from '../../core/registry.js';

const read = (name) => new Registry(JSON.parse(readFileSync(new URL(`../../../${name}`, import.meta.url), 'utf8')));

test('§7.4: an import queued with a set field gym no longer declares sends every set without it, and conforming again changes nothing', () => {
  const gym = read('gym.registry.json');
  const set = (id, extra = {}) => ({ id, exerciseId: 'dip', weightKg: 60, reps: 5, completedAt: 1500, ...extra });
  const queued = { scope: 'self/gym', cmd: { name: 'gym.importSession', args: { id: 'session0001', startedAt: 1000, finishedAt: 2000,
    sets: [set('set00000001', { rpe: 8 }), set('set00000002')], effort: 'hard' } }, gestureId: 'g1' };
  const conformed = conform(queued, gym);
  assert.deepEqual(conformed, { scope: 'self/gym', cmd: { name: 'gym.importSession', args: { id: 'session0001', startedAt: 1000, finishedAt: 2000,
    sets: [set('set00000001'), set('set00000002')] } }, gestureId: 'g1' });
  assert.deepEqual(conform(conformed, gym), conformed);
});

test('§7.4: what the registry does not declare at all, and an engine command\'s fixed arguments, are left for admission', () => {
  const probe = read('probe.registry.json');
  const intent = { scope: 'self/probe', n: 4,
    d: [{ t: 'gone', id: 'g0000001', f: { mood: ['calm', '1:0:r_aaaaaaaaaaaa'] } }, { t: 'card', id: 'cardAAAA0001', born: '1:0:r_aaaaaaaaaaaa', f: { title: ['T', '2:0:r_aaaaaaaaaaaa'] } }],
    guard: [{ t: 'gone', id: 'g0000001', field: 'mood', stamp: null }],
    cmd: { name: 'probe.restore', args: { expectedEpoch: 'ep-1', operations: [{ kind: 'field', t: 'card', id: 'cardAAAA0001', slot: { kind: 'field', name: 'mood' } }] } } };
  assert.deepEqual(conform(intent, probe), intent);
  const undeclared = { scope: 'self/probe', cmd: { name: 'probe.retired', args: { mood: 'calm' } } };
  assert.deepEqual(conform(undeclared, probe), undeclared);
});

test('§7.6: a delta draws its declared fields and texts only, and a delta of an unknown type draws as it was written', () => {
  const probe = read('probe.registry.json');
  const stamp = '3:0:r_aaaaaaaaaaaa';
  assert.deepEqual(conformDelta({ t: 'mark', id: 'oak', f: { done: [true, stamp], mood: ['calm', stamp] }, x: { memo: { text: 'm', base: { rev: 0 } }, aside: { text: 'a', base: { rev: 0 } } } }, probe),
    { t: 'mark', id: 'oak', f: { done: [true, stamp] }, x: { memo: { text: 'm', base: { rev: 0 } } } });
  assert.deepEqual(conformDelta({ t: 'card', id: 'cardAAAA0001', born: stamp, f: { mood: ['calm', stamp] } }, probe), { t: 'card', id: 'cardAAAA0001', born: stamp });
  const unknown = { t: 'gone', id: 'g0000001', f: { mood: ['calm', stamp] } };
  assert.deepEqual(conformDelta(unknown, probe), unknown);
});
