// The build's one switch of roadmap's rails, as the page reads it and as vite refuses a build that names neither position.

import test from 'node:test';
import assert from 'node:assert/strict';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createServer, resolveConfig } from 'vite';
import { parsedRoadmapRails, roadmapRails } from '../../../src/products/roadmap/rails.js';
import { SHARED_RAILS } from '../../../src/shell/sharedRails.js';

test('the build says roadmap syncs on the shared composition or on its own rails, and any other word stops it', () => {
  assert.deepEqual([parsedRoadmapRails(undefined), parsedRoadmapRails('shared'), parsedRoadmapRails('own')], ['shared', 'shared', 'own']);

  assert.throws(() => parsedRoadmapRails('service'),
    { message: 'VITE_ROADMAP_RAILS is "service", where roadmap syncs on the "shared" composition or on its "own" rails' });
  assert.throws(() => parsedRoadmapRails(''), { message: 'VITE_ROADMAP_RAILS is "", where roadmap syncs on the "shared" composition or on its "own" rails' });
});

test('a build that leaves the switch unset syncs roadmap on the shared rails, and at own under the service\'s address on the composition its hello names', () => {
  const { registry, storeName, ...address } = roadmapRails({ position: 'own', api: 'https://roadmap.test' });

  assert.deepEqual([roadmapRails(), roadmapRails({ position: 'shared' })].map((rails) => rails === SHARED_RAILS), [true, true]);
  assert.deepEqual({ composition: registry.name, version: registry.version, database: storeName.database(), ...address },
    { composition: 'roadmap', version: 18, database: 'wm-sync/roadmap', base: 'https://roadmap.test/roadmap', pushedReplicaKey: 'roadmapReplica' });
  assert.throws(() => roadmapRails({ position: 'service' }),
    { message: 'VITE_ROADMAP_RAILS is "service", where roadmap syncs on the "shared" composition or on its "own" rails' });
});

test('the build\'s two values reach the page: the switch puts roadmap on its own rails, and the address is where its service answers', async (t) => {
  const root = fileURLToPath(new URL('../../../', import.meta.url));
  process.env.VITE_ROADMAP_RAILS = 'own';
  process.env.VITE_ROADMAP_API_BASE_URL = 'https://roadmap.test';
  t.after(() => {
    delete process.env.VITE_ROADMAP_RAILS;
    delete process.env.VITE_ROADMAP_API_BASE_URL;
  });
  const server = await createServer({ configFile: false, root, logLevel: 'silent', server: { middlewareMode: true, ws: false }, optimizeDeps: { noDiscovery: true } });
  t.after(() => server.close());

  const page = await server.ssrLoadModule('/src/products/roadmap/rails.js');

  assert.deepEqual({ address: page.ROADMAP_API_BASE, base: page.roadmapRails().base }, { address: 'https://roadmap.test', base: 'https://roadmap.test/roadmap' });
});

test('vite resolves no build whose VITE_ROADMAP_RAILS names neither position, and resolves one that leaves it unset', async () => {
  const configFile = fileURLToPath(new URL('../../../vite.config.js', import.meta.url));
  const build = { configFile, root: dirname(configFile), logLevel: 'silent' };

  process.env.VITE_ROADMAP_RAILS = 'bogus';
  const bogus = await resolveConfig(build, 'build').then(() => 'resolved', (error) => error.message);

  process.env.VITE_ROADMAP_RAILS = '';
  const empty = await resolveConfig(build, 'build').then(() => 'resolved', (error) => error.message);

  delete process.env.VITE_ROADMAP_RAILS;
  const unset = await resolveConfig(build, 'build').then(() => 'resolved', (error) => error.message);

  assert.deepEqual({ bogus, empty, unset }, {
    bogus: 'VITE_ROADMAP_RAILS is "bogus", where roadmap syncs on the "shared" composition or on its "own" rails',
    empty: 'VITE_ROADMAP_RAILS is "", where roadmap syncs on the "shared" composition or on its "own" rails',
    unset: 'resolved',
  });
});
