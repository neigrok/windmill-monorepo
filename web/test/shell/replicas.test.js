// The replicas a page opens: one for each product, on the rails it declares.

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { API_BASE } from '../../src/shell/apiBase.js';
import { PRODUCTS } from '../../src/shell/products.js';
import { deviceReplicas } from '../../src/shell/replicas.js';

test('each product syncs a store of its own with its own service, and roadmap holds the seat', () => {
  const replicas = deviceReplicas();

  const described = replicas.sessions.map(({ product, storeName, base, pushedReplicaKey }) => ({ product, database: storeName.database(), base, pushedReplicaKey }));
  assert.deepEqual({ described, seat: replicas.seat.product }, {
    described: [
      { product: 'roadmap', database: 'wm-sync/roadmap', base: `${API_BASE}/roadmap`, pushedReplicaKey: 'roadmapReplica' },
      { product: 'journal', database: 'wm-sync/journal', base: `${API_BASE}/journal`, pushedReplicaKey: 'journalReplica' },
      { product: 'gym', database: 'wm-sync/gym', base: `${API_BASE}/gym`, pushedReplicaKey: 'gymReplica' },
    ],
    seat: 'roadmap',
  });
});

test('each replica speaks its product\'s composition alone, its types and commands in the order the contract lists them', () => {
  const contract = (path) => JSON.parse(readFileSync(new URL(`../../../packages/api-contract/${path}`, import.meta.url)));
  const contracts = { roadmap: contract('roadmap/sync/roadmap.registry.json'), journal: contract('sync/journal.registry.json'), gym: contract('gym/sync/gym.registry.json') };

  const spoken = PRODUCTS.map(({ id, rails: { registry } }) => ({ id, composition: registry.name, products: Object.keys(registry.products), version: registry.version,
    minVersion: registry.minVersion, types: [...registry.types.keys()], commands: [...registry.commands.keys()] }));
  assert.deepEqual(spoken, PRODUCTS.map(({ id }) => ({ id, composition: id, products: [id], version: contracts[id].version, minVersion: contracts[id].minVersion,
    types: contracts[id].types.map(({ type }) => type), commands: contracts[id].commands.map(({ name }) => name) })));
});
