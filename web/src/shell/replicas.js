// The device's replicas: one for each product, on the rails it declares.

import { SyncReplicas, SyncSession } from '../platform/sync/session.js';
import { PRODUCTS } from './products.js';

export function deviceReplicas(products = PRODUCTS) {
  return new SyncReplicas(products.map((product) => new SyncSession({ product: product.id, ...product.rails })));
}
