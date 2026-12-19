// The build's one switch of roadmap's rails, as the page reads it and as vite refuses a build that names neither position.

import test from 'node:test';
import assert from 'node:assert/strict';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { resolveConfig } from 'vite';
import { parsedRoadmapRails } from '../../src/shell/roadmapRails.js';

test('the build says roadmap syncs on the shared composition or on its own rails, and any other word stops it', () => {
  assert.deepEqual([parsedRoadmapRails(undefined), parsedRoadmapRails('shared'), parsedRoadmapRails('own')], ['shared', 'shared', 'own']);

  assert.throws(() => parsedRoadmapRails('service'),
    { message: 'VITE_ROADMAP_RAILS is "service", where roadmap syncs on the "shared" composition or on its "own" rails' });
  assert.throws(() => parsedRoadmapRails(''), { message: 'VITE_ROADMAP_RAILS is "", where roadmap syncs on the "shared" composition or on its "own" rails' });
});

test('vite resolves no build whose VITE_ROADMAP_RAILS names neither position, and resolves one that leaves it unset', async () => {
  const configFile = fileURLToPath(new URL('../../vite.config.js', import.meta.url));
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
