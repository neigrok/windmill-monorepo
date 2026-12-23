// Gym's composition: the types and commands its replica and the gym service sync.

import composition from '../../../../packages/api-contract/gym/sync/composition.json' with { type: 'json' };
import gym from '../../../../packages/api-contract/gym/sync/gym.registry.json' with { type: 'json' };
import { composeRegistry } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

export const registry = new Registry(composeRegistry(composition, { 'gym.registry.json': gym }));
