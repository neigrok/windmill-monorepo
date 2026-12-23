// @ts-check
// layer: domain
// file: seedExercises.js
// product: gym
// expect: 8: import '../../../../../packages/api-contract/gym/domain/catalogue-actions.json' is not a domain import
// expect: 9: import '../../../../../packages/api-contract/journal/movements.json' is not a domain import
import movements from '../../../../../packages/api-contract/gym/movements.json' with { type: 'json' };
import vectors from '../../../../../packages/api-contract/gym/domain/catalogue-actions.json' with { type: 'json' };
import theirs from '../../../../../packages/api-contract/journal/movements.json' with { type: 'json' };
export const read = [movements, vectors, theirs];
