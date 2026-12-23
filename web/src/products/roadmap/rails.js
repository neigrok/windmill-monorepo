// Where this build syncs roadmap, and where the roadmap service answers.

import composition from '../../../../packages/api-contract/roadmap/sync/composition.json' with { type: 'json' };
import roadmap from '../../../../packages/api-contract/roadmap/sync/roadmap.registry.json' with { type: 'json' };
import { composeRegistry } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { StoreName } from '../../platform/sync/store.js';
import { API_BASE } from '../../shell/apiBase.js';
import { SHARED_RAILS } from '../../shell/sharedRails.js';

// The service's own paths, `/roadmap/v1`, `/v1/trees`, `/v1/gallery` and `/og`: the same host, where Caddy routes them.
export const ROADMAP_API_BASE = import.meta.env?.VITE_ROADMAP_API_BASE_URL ?? API_BASE;

// The build's position (VITE_ROADMAP_RAILS): `shared`, the value unset, with gym and journal on the C++ server; `own`, on the roadmap service.
export function parsedRoadmapRails(value = 'shared') {
  if (value !== 'shared' && value !== 'own')
    throw new Error(`VITE_ROADMAP_RAILS is ${JSON.stringify(value)}, where roadmap syncs on the "shared" composition or on its "own" rails`);
  return value;
}

export function roadmapRails({ position = import.meta.env?.VITE_ROADMAP_RAILS, api = ROADMAP_API_BASE } = {}) {
  if (parsedRoadmapRails(position) === 'shared') return SHARED_RAILS;

  return {
    registry: new Registry(composeRegistry(composition, { 'roadmap.registry.json': roadmap })),
    storeName: new StoreName('roadmap'),
    base: `${api}/roadmap`,
    pushedReplicaKey: 'roadmapReplica',
  };
}
