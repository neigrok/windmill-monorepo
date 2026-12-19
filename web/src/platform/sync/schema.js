import composition from '../../../../packages/api-contract/sync/composition.json' with { type: 'json' };
import gym from '../../../../packages/api-contract/sync/gym.registry.json' with { type: 'json' };
import journal from '../../../../packages/api-contract/sync/journal.registry.json' with { type: 'json' };
import roadmap from '../../../../packages/api-contract/sync/roadmap.registry.json' with { type: 'json' };
import railsComposition from '../../../../packages/api-contract/roadmap/sync/composition.json' with { type: 'json' };
import railsRoadmap from '../../../../packages/api-contract/roadmap/sync/roadmap.registry.json' with { type: 'json' };
import { composeRegistry } from '../../../../packages/api-contract/sync/reference/core/composition.js';
import { Registry } from '../../../../packages/api-contract/sync/reference/core/registry.js';

// The shared composition whole, as the C++ server composes it: its store speaks all of it, whichever products it serves.
const registries = { 'gym.registry.json': gym, 'journal.registry.json': journal, 'roadmap.registry.json': roadmap };
export const registry = new Registry(composeRegistry(composition, registries));

// Roadmap's own rails' composition, built only by a build whose roadmap syncs there; its JSON is in every page bundle, never in the engine's.
export function roadmapRailsRegistry() {
  return new Registry(composeRegistry(railsComposition, { 'roadmap.registry.json': railsRoadmap }));
}
