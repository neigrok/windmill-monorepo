// @ts-check

import assert from 'node:assert/strict';
import test from 'node:test';
import movements from '../../../../../packages/api-contract/gym/movements.json' with { type: 'json' };
import { FixedZone, Instant, Moment } from '../../../../src/platform/domain-kit/time.js';
import { Valid } from '../../../../src/platform/domain-kit/validation.js';
import { SeedExercises } from '../../../../src/products/gym/domain/seedExercises.js';

test('every movement of the contract is one the app would take from a person, and states a count when it is lifted with dumbbells', () => {
  const at = new Moment(new Instant(0), new FixedZone(0));
  const admitted = SeedExercises.all.map((seed) => ({ id: seed.id.record, ...new Valid(seed, at).written,
    ...(seed.equipment === 'dumbbell' ? { loadCount: seed.loadCount } : {}) }));

  assert.deepEqual(admitted, movements);
  assert.equal(new Set(movements.map((movement) => movement.id)).size, movements.length);
});
