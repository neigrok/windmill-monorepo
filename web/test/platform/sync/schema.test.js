import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { registry } from '../../../src/platform/sync/schema.js';
import { roadmapRails } from '../../../src/products/roadmap/rails.js';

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

test('the shared composition keeps roadmap at the version the C++ hello serves, beside roadmap\'s own rails at the version whose hello names them', () => {
  const described = [registry, roadmapRails({ position: 'own' }).registry].map((each) => ({ composition: each.name, version: each.version,
    minVersion: each.minVersion, products: Object.keys(each.products), governs: each.governingType?.type ?? null }));

  assert.deepEqual(described, [
    { composition: 'windmill', version: 16, minVersion: 16, products: ['gym', 'journal', 'roadmap'], governs: 'tree' },
    { composition: 'roadmap', version: 18, minVersion: 17, products: ['roadmap'], governs: 'tree' },
  ]);
});
