import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { parsedRoadmapRails, registry, roadmapRegistry, sharedRegistries } from '../../../src/platform/sync/schema.js';

test('the browser schema preserves manifest member order and its exact interval', () => {
  const directory = new URL('../../../../packages/api-contract/sync/', import.meta.url);
  const manifest = JSON.parse(readFileSync(new URL('composition.json', directory)));
  const parts = manifest.registries.map((name) => JSON.parse(readFileSync(new URL(name, directory))));
  assert.equal(registry.name, manifest.composition);
  assert.deepEqual([...registry.types.keys()], parts.flatMap((part) => part.types.map((type) => type.type)));
  assert.deepEqual([...registry.commands.keys()], parts.flatMap((part) => part.commands.map((command) => command.name)));
  assert.deepEqual(Object.keys(registry.products), parts.flatMap((part) => Object.keys(part.products)));
  assert.deepEqual(parts.map((part) => [part.version, part.minVersion]), parts.map(() => [registry.version, registry.minVersion]));
});

test('on its own rails roadmap leaves the shared store at the version the C++ hello serves, which names no composition, for a store of its own whose hello names it', () => {
  const described = [sharedRegistries.shared, sharedRegistries.own, roadmapRegistry].map((each) => ({ composition: each.name,
    version: each.version, minVersion: each.minVersion, products: Object.keys(each.products), governs: each.governingType?.type ?? null }));
  const roadmapTypesShared = [...sharedRegistries.own.types.keys()].filter((type) => roadmapRegistry.type(type));

  assert.deepEqual({ described, roadmapTypesShared, testedPosition: registry === sharedRegistries.shared }, {
    described: [
      { composition: 'windmill', version: 16, minVersion: 16, products: ['gym', 'journal', 'roadmap'], governs: 'tree' },
      { composition: 'windmill', version: 16, minVersion: 16, products: ['gym', 'journal'], governs: null },
      { composition: 'roadmap', version: 17, minVersion: 17, products: ['roadmap'], governs: 'tree' },
    ],
    roadmapTypesShared: [],
    testedPosition: true,
  });
});

test('the build says roadmap syncs on the shared composition or on its own rails, and any other word stops it', () => {
  assert.deepEqual([parsedRoadmapRails(undefined), parsedRoadmapRails('shared'), parsedRoadmapRails('own')], ['shared', 'shared', 'own']);

  assert.throws(() => parsedRoadmapRails('service'),
    { message: 'VITE_ROADMAP_RAILS is "service", where roadmap syncs on the "shared" composition or on its "own" rails' });
  assert.throws(() => parsedRoadmapRails(''), { message: 'VITE_ROADMAP_RAILS is "", where roadmap syncs on the "shared" composition or on its "own" rails' });
});
