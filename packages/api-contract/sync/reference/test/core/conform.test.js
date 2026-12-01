import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { conform, declaredDelta } from '../../core/conform.js';
import { Registry, RegistryError } from '../../core/registry.js';

const json = (name) => JSON.parse(readFileSync(new URL(`../../../${name}`, import.meta.url), 'utf8'));
const read = (name) => new Registry(json(name));

test('§7.4: an import queued with the set field gym retires sends every set without it, and conforming again changes nothing', () => {
  const gym = read('gym.registry.json');
  const set = (id, extra = {}) => ({ id, exerciseId: 'dip', weightKg: 60, reps: 5, completedAt: 1500, ...extra });
  const queued = { scope: 'self/gym', cmd: { name: 'gym.importSession', args: { id: 'session0001', startedAt: 1000, finishedAt: 2000,
    sets: [set('set00000001', { rpe: 8 }), set('set00000002')] } }, gestureId: 'g1' };
  const conformed = conform(queued, gym);
  assert.deepEqual(conformed, { scope: 'self/gym', cmd: { name: 'gym.importSession', args: { id: 'session0001', startedAt: 1000, finishedAt: 2000,
    sets: [set('set00000001'), set('set00000002')] } }, gestureId: 'g1' });
  assert.deepEqual(conform(conformed, gym), conformed);
});

test('§7.4: only a retired name goes; one the registry does not know, an unknown type or command, and an engine command\'s arguments stay for admission', () => {
  const probe = read('probe.registry.json');
  const stamp = '2:0:r_aaaaaaaaaaaa';
  const intent = { scope: 'self/probe', n: 4,
    d: [{ t: 'gone', id: 'g0000001', f: { mood: ['calm', stamp] } }, { t: 'card', id: 'cardAAAA0001', born: stamp, f: { title: ['T', stamp], aside: ['a', stamp] } }],
    guard: [{ t: 'gone', id: 'g0000001', field: 'mood', stamp: null }, { t: 'card', id: 'cardAAAA0001', field: 'aside', stamp: null }],
    cmd: { name: 'probe.restore', args: { expectedEpoch: 'ep-1', operations: [{ kind: 'field', t: 'card', id: 'cardAAAA0001', slot: { kind: 'field', name: 'mood' } }] } } };
  assert.deepEqual(conform(intent, probe), intent);
  const unknown = { scope: 'self/probe', cmd: { name: 'probe.retired', args: { mood: 'calm' } } };
  assert.deepEqual(conform(unknown, probe), unknown);
  const unbranch = { scope: 'self/probe', cmd: { name: 'probe.unbranch', args: { input: { parent: 'b_00000001', child: 'b_00000002', title: 'T', colour: 'red', shade: 'dark' }, evidence: {}, reason: 'tidy' } } };
  assert.deepEqual(conform(unbranch, probe).cmd.args, { input: { parent: 'b_00000001', child: 'b_00000002', title: 'T', shade: 'dark' }, evidence: {}, reason: 'tidy' });
});

test('§2.4: a registry that retires a name it declares does not load, a type\'s field or an object domain\'s property', () => {
  const fieldBoth = json('probe.registry.json');
  fieldBoth.types.find(({ type }) => type === 'card').retired.push('title');
  assert.throws(() => new Registry(fieldBoth), (error) => error instanceof RegistryError && /card\.title: a field is either declared or retired/.test(error.message));
  const propertyBoth = json('gym.registry.json');
  propertyBoth.commands.find(({ name }) => name === 'gym.correctSession').args.sets.domain.items.retired.push('note');
  assert.throws(() => new Registry(propertyBoth), (error) => error instanceof RegistryError && /the property note is both declared and retired/.test(error.message));
});

test('§7.6: a delta draws its declared fields and texts only, and a delta of an unknown type draws as it was written', () => {
  const probe = read('probe.registry.json');
  const stamp = '3:0:r_aaaaaaaaaaaa';
  assert.deepEqual(declaredDelta({ t: 'mark', id: 'oak', f: { done: [true, stamp], mood: ['calm', stamp] }, x: { memo: { text: 'm', base: { rev: 0 } }, aside: { text: 'a', base: { rev: 0 } } } }, probe),
    { t: 'mark', id: 'oak', f: { done: [true, stamp] }, x: { memo: { text: 'm', base: { rev: 0 } } } });
  assert.deepEqual(declaredDelta({ t: 'card', id: 'cardAAAA0001', born: stamp, f: { mood: ['calm', stamp] } }, probe), { t: 'card', id: 'cardAAAA0001', born: stamp });
  const unknown = { t: 'gone', id: 'g0000001', f: { mood: ['calm', stamp] } };
  assert.deepEqual(declaredDelta(unknown, probe), unknown);
});
