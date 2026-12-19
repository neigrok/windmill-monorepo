// The replicas a build syncs at each position of roadmap's rails (VITE_ROADMAP_RAILS).

import test from 'node:test';
import assert from 'node:assert/strict';
import { deviceReplicas } from '../../src/shell/replicas.js';

test('roadmap shares the seat\'s store under today\'s names, or, on its own rails, syncs a store of its own under /roadmap beside it', () => {
  const shared = deviceReplicas('shared');
  const own = deviceReplicas('own');

  assert.deepEqual([shared, own].map((replicas) => replicas.sessions.map((session) => ({ composition: session.registry.name,
    version: session.registry.version, products: session.products, database: session.storeName.database(), base: session.base,
    seat: replicas.seat === session }))), [
    [{ composition: 'windmill', version: 16, products: ['roadmap', 'journal', 'gym'], database: 'wm-sync', base: 'http://localhost:8088', seat: true }],
    [{ composition: 'windmill', version: 16, products: ['journal', 'gym'], database: 'wm-sync', base: 'http://localhost:8088', seat: true },
      { composition: 'roadmap', version: 17, products: ['roadmap'], database: 'wm-sync/roadmap', base: 'http://localhost:8088/roadmap', seat: false }],
  ]);
});
