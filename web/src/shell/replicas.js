// The replicas this build syncs: one for each rails its products declare, serving the products that declare them.

import { SyncReplicas, SyncSession } from '../platform/sync/session.js';
import { PRODUCTS } from './products.js';

// The rails of the shared store come first, whichever product declares them: that store holds the seat.
export function deviceReplicas(products = PRODUCTS) {
  const declared = new Set(products.map((product) => product.rails));
  const seat = [...declared].find((rails) => rails.storeName.isShared());
  if (!seat) throw new Error('no product declares the shared store, which holds the seat');

  const seatFirst = new Set([seat, ...declared]);

  const sessions = [...seatFirst].map((rails) => {
    const served = products.filter((product) => product.rails === rails).map((product) => product.id);
    return new SyncSession({ ...rails, products: served });
  });
  return new SyncReplicas(sessions);
}
