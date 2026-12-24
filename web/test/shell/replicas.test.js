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

test('each replica speaks its product\'s registry alone, its types and commands in the order the contract lists them', () => {
  const contracts = Object.fromEntries(PRODUCTS.map(({ id }) => [id, JSON.parse(readFileSync(new URL(`../../../packages/api-contract/${id}/sync/${id}.registry.json`, import.meta.url)))]));

  const spoken = PRODUCTS.map(({ id, rails: { registry } }) => ({ id, registry: registry.document.registry, products: Object.keys(registry.document.products), version: registry.version,
    minVersion: registry.document.minVersion, types: [...registry.types.keys()], commands: [...registry.commands.keys()] }));
  assert.deepEqual(spoken, PRODUCTS.map(({ id }) => ({ id, registry: id, products: [id], version: contracts[id].version, minVersion: contracts[id].minVersion,
    types: contracts[id].types.map(({ type }) => type), commands: contracts[id].commands.map(({ name }) => name) })));
});
