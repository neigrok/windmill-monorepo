// Roadmap's registry: the types and commands its replica and the roadmap service sync.

import roadmap from '../../../../packages/api-contract/roadmap/sync/roadmap.registry.json' with { type: 'json' };
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

export const registry = new Registry(roadmap);
