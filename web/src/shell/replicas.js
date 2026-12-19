// The replicas this build syncs, one per composition: the shared store first, which holds the seat, and at `own` roadmap's beside it.

import { registry, roadmapRailsRegistry } from '../platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../platform/sync/session.js';
import { StoreName } from '../platform/sync/store.js';
import { API_BASE, ROADMAP_API_BASE } from './apiBase.js';
import { PRODUCTS } from './products.js';
import { parsedRoadmapRails, ROADMAP_RAILS } from './roadmapRails.js';

// The shared store speaks its whole composition at either position and serves the products its session names.
export function deviceReplicas({ rails = ROADMAP_RAILS, api = API_BASE, roadmapApi = ROADMAP_API_BASE } = {}) {
  const products = PRODUCTS.map((product) => product.id);
  if (parsedRoadmapRails(rails) === 'shared')
    return new SyncReplicas([new SyncSession({ registry, storeName: StoreName.shared(), base: api, products })]);

  const sharedProducts = products.filter((product) => product !== 'roadmap');
  return new SyncReplicas([
    new SyncSession({ registry, storeName: StoreName.shared(), base: api, products: sharedProducts }),
    new SyncSession({ registry: roadmapRailsRegistry(), storeName: new StoreName('roadmap'), base: `${roadmapApi}/roadmap`,
      products: ['roadmap'] }),
  ]);
}
