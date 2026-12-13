// The replicas this build syncs, one per composition, each serving its products. Until a product moves to rails of its
// own, one replica holds the shared composition under today's store names and serves them all.

import { registry } from '../platform/sync/schema.js';
import { SyncReplicas, SyncSession } from '../platform/sync/session.js';
import { StoreName } from '../platform/sync/store.js';
import { API_BASE } from './apiBase.js';
import { PRODUCTS } from './products.js';

export function deviceReplicas() {
  return new SyncReplicas([
    new SyncSession({ registry, storeName: StoreName.shared(), base: API_BASE, products: PRODUCTS.map((product) => product.id) }),
  ]);
}
