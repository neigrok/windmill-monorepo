import './core/corpus.js';
import './client/corpus.js';
import './protocol.js';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { corpus, load, claim, claims } from './corpus-support.js';
import { CONSTANTS } from '../../../../packages/api-contract/sync/reference/core/constants.js';
import { jcs } from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { productRegistry } from '../../../../packages/api-contract/sync/reference/vectors/fixtures.js';
import { replayPullFaults } from '../../../../packages/api-contract/sync/reference/vectors/refusal.js';
import { runSteps } from '../../../../packages/api-contract/sync/reference/vectors/steps.js';

const productFile = (product, name = '') => new URL(`../../../../packages/api-contract/${product}/sync/corpus/${name}`, import.meta.url);

claim('constants.json', 1);
test('browser corpus constants.json', () => assert.equal(jcs(CONSTANTS), jcs(load('constants.json'))));

claim('refusal/pull-faults.json');
test('browser corpus refusal/pull-faults.json', () => {
  for (const { name, input, expect } of load('refusal/pull-faults.json')) assert.equal(jcs({ returns: replayPullFaults(input.events) }), jcs(expect), name);
});

for (const product of ['journal', 'roadmap']) {
  test(`browser corpus of ${product}: client.json replays under its own registry`, () => {
    for (const { name, input, expect } of JSON.parse(readFileSync(productFile(product, 'client.json'), 'utf8'))) {
      const { returns, device, ended, telemetry, events } = runSteps(input, productRegistry(product));
      const actual = { returns, device, ended, ...(telemetry.length ? { telemetry } : {}), ...(events.length ? { events } : {}) };
      assert.equal(jcs(actual), jcs(expect), name);
    }
  });
}

const server = new Set(['identity/table.json', 'envelope/bodies.json', 'envelope/credentials.json', 'envelope/versions.json',
  'push/serve.json', 'push/response-bound.json', 'pull/serve.json', 'pull/hello.json', 'live/death.json', 'machine/scope.json',
  'text/merge.json']);
function inventory(directory = corpus, prefix = '') {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => entry.isDirectory()
    ? inventory(new URL(`${entry.name}/`, directory), `${prefix}${entry.name}/`)
    : /\.jsonl?$/.test(entry.name) ? [`${prefix}${entry.name}`] : []);
}
test('every client/all corpus file is claimed; unknown files fail', (t) => {
  const required = inventory().filter((path) => !server.has(path) && !path.startsWith('admit/'));
  assert.deepEqual(required.filter((path) => !claims.has(path)), []);
  assert.deepEqual([...claims.keys()].filter((path) => !required.includes(path)), []);
  t.diagnostic(`${claims.size} client/all files; ${[...claims.values()].reduce((a, b) => a + b, 0)} vectors/transcript steps; zero unclaimed`);
});

test('of the products\' own corpora the browser replays each client.json; the rest is the server\'s', () => {
  const files = ['gym', 'journal', 'roadmap'].flatMap((product) => readdirSync(productFile(product))
    .filter((name) => name.endsWith('.json')).sort().map((name) => `${product}/${name}`));
  assert.deepEqual(files, ['gym/admit.json', 'journal/admit.json', 'journal/client.json', 'journal/hello.json', 'journal/revisions.json',
    'roadmap/admit.json', 'roadmap/client.json']);
});
