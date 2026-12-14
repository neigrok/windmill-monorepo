import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { versionRefusal } from '../../server/version.js';

test('envelope/versions.json replays through versionRefusal', () => {
  for (const { name, input, expect } of JSON.parse(readFileSync(new URL('../../../corpus/envelope/versions.json', import.meta.url), 'utf8'))) {
    assert.equal(versionRefusal(input.version, input.minSchema), expect.refusal, name);
  }
});
