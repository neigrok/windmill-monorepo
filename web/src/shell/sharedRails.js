// The shared composition's rails, the C++ server's, for each product with no rails of its own.

import { registry } from '../platform/sync/schema.js';
import { StoreName } from '../platform/sync/store.js';
import { API_BASE } from './apiBase.js';

export const SHARED_RAILS = {
  registry,
  storeName: StoreName.shared(),
  base: API_BASE,
  pushedReplicaKey: 'syncReplica',
};
