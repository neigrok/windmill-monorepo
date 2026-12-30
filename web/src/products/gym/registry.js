// Gym's registry: the types and commands its replica and the gym service sync.

import gym from '../../../../packages/api-contract/gym/sync/gym.registry.json' with { type: 'json' };
import { Registry } from '../../platform/domain-kit/core/registry.js';

export const registry = new Registry(gym);
