import composition from '../../../../packages/api-contract/sync/composition.json' with { type: 'json' };
import gym from '../../../../packages/api-contract/sync/gym.registry.json' with { type: 'json' };
import journal from '../../../../packages/api-contract/sync/journal.registry.json' with { type: 'json' };
import roadmap from '../../../../packages/api-contract/sync/roadmap.registry.json' with { type: 'json' };
import railsComposition from '../../../../packages/api-contract/roadmap/sync/composition.json' with { type: 'json' };
import railsRoadmap from '../../../../packages/api-contract/roadmap/sync/roadmap.registry.json' with { type: 'json' };
import { composeRegistry } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

// Where this build syncs roadmap: `shared`, the value unset, with gym and journal on the C++ server; `own`, on the roadmap service.
export function parsedRoadmapRails(value = 'shared') {
  if (value !== 'shared' && value !== 'own')
    throw new Error(`VITE_ROADMAP_RAILS is ${JSON.stringify(value)}, where roadmap syncs on the "shared" composition or on its "own" rails`);
  return value;
}

export const ROADMAP_RAILS = parsedRoadmapRails(import.meta.env?.VITE_ROADMAP_RAILS);

const sharedFiles = { 'gym.registry.json': gym, 'journal.registry.json': journal, 'roadmap.registry.json': roadmap };
const withoutRoadmap = { ...composition, registries: composition.registries.filter((file) => file !== 'roadmap.registry.json') };

// The shared store's registry at each position: at `own` the C++ server withholds roadmap, and the store speaks the rest at the same version.
export const sharedRegistries = Object.freeze({
  shared: new Registry(composeRegistry(composition, sharedFiles)),
  own: new Registry(composeRegistry(withoutRoadmap, sharedFiles)),
});

export const registry = sharedRegistries[ROADMAP_RAILS];

export const roadmapRegistry = new Registry(composeRegistry(railsComposition, { 'roadmap.registry.json': railsRoadmap }));
