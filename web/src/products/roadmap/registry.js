// Roadmap's composition: the types and commands its replica and the roadmap service sync.

import composition from '../../../../packages/api-contract/roadmap/sync/composition.json' with { type: 'json' };
import roadmap from '../../../../packages/api-contract/roadmap/sync/roadmap.registry.json' with { type: 'json' };
import { composeRegistry } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

export const registry = new Registry(composeRegistry(composition, { 'roadmap.registry.json': roadmap }));
