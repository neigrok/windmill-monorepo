// @ts-check

import movements from '../../../../../packages/api-contract/gym/movements.json' with { type: 'json' };
import { Id } from '../../../platform/domain-kit/entities.js';
import { Exercise, ExerciseValue } from './catalogue.js';

/** @type {readonly ExerciseValue[] | null} */
let seeds = null;

export const SeedExercises = Object.freeze({
  get all() {
    if (seeds === null) seeds = Object.freeze(movements.map((movement) => new ExerciseValue(new Id(movement.id, Exercise),
      movement.name, movement.pattern, movement.equipment, movement.stepKg, [], movement.loadCount)));
    return seeds;
  },
  /** @param {Id<ExerciseValue>} id */
  has(id) { return SeedExercises.all.some((seed) => seed.id.equals(id)); },
});
