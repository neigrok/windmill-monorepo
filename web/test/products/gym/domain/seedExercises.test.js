// @ts-check

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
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

// The backend's schema seeds the movements a second time, until the gym service answers from the contract's file.
test("schema.sql seeds the contract's movements, field for field and in its order", () => {
  const schema = readFileSync(new URL('../../../../../backend/db/schema.sql', import.meta.url), 'utf8');
  const [, inserted, ...insertedAgain] = schema.split('insert into gym_exercises (id, name, pattern, equipment, step_kg, load_count) values\n');
  const [, updated, ...updatedAgain] = schema.split('update gym_exercises set load_count=1 where created_by is null and id in\n');
  assert.ok(inserted && updated, 'schema.sql seeds the movements by an insert and sets their counts by an update');
  assert.deepEqual([insertedAgain, updatedAgain], [[], []]);

  const [rows = ''] = inserted.split('\non conflict (id) do nothing;');
  const [heldInOneHand = ''] = updated.split(';');
  const seeded = rows.split('\n').map((line) => {
    const row = /^ {2}\('([^']+)', +'([^']+)', +'([^']+)', +'([^']+)', +(\d+\.\d+), (null|[12])\),?$/.exec(line);
    assert.ok(row, `schema.sql seeds a row this test cannot read: ${line}`);
    const [, id, name, pattern, equipment, stepKg, count] = row;
    const stated = heldInOneHand.includes(`'${id}'`) ? 1 : count === 'null' ? null : Number(count);
    // The server answers a dumbbell row that states no count as a pair (backend/products/gym/domain/Training.cpp).
    const loadCount = stated === null && equipment === 'dumbbell' ? 2 : stated;
    return { id, name, pattern, equipment, stepKg: Number(stepKg), loadCount };
  });

  assert.deepEqual(seeded, movements.map((movement) => ({ ...movement, loadCount: movement.loadCount ?? null })));
});
