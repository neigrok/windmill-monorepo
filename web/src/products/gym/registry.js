// Gym's registry: the types and commands its replica and the gym service sync.

import gym from '../../../../packages/api-contract/gym/sync/gym.registry.json' with { type: 'json' };
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

export const registry = new Registry(gym);
