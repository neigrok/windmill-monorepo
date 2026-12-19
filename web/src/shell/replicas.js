// The replicas this build syncs, one per composition: the shared store first, which holds the seat, and at `own` roadmap's beside it.

import { ROADMAP_RAILS, roadmapRegistry, sharedRegistries } from '../platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../platform/sync/session.js';
import { StoreName } from '../platform/sync/store.js';
import { API_BASE, ROADMAP_API_BASE } from './apiBase.js';
import { PRODUCTS } from './products.js';

export function deviceReplicas(rails = ROADMAP_RAILS) {
  const products = PRODUCTS.map((product) => product.id);
  if (rails === 'shared')
    return new SyncReplicas([new SyncSession({ registry: sharedRegistries.shared, storeName: StoreName.shared(), base: API_BASE, products })]);

  return new SyncReplicas([
    new SyncSession({ registry: sharedRegistries.own, storeName: StoreName.shared(), base: API_BASE,
      products: products.filter((product) => product !== 'roadmap') }),
    new SyncSession({ registry: roadmapRegistry, storeName: new StoreName('roadmap'), base: `${ROADMAP_API_BASE}/roadmap`,
      products: ['roadmap'] }),
  ]);
}
