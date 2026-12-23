// Journal's rails: what its replica syncs, the store it keeps, the service it syncs with, and the key under which `/v1/me`
// names the replica the account's session last pushed for there.

import { StoreName } from '../../platform/sync/store.js';
import { API_BASE } from '../../shell/apiBase.js';
import { registry } from './registry.js';

export const JOURNAL_RAILS = {
  registry,
  storeName: new StoreName('journal'),
  base: `${API_BASE}/journal`,
  pushedReplicaKey: 'journalReplica',
};
