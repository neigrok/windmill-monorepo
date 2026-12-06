import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import test from 'node:test';
import { diff, generate } from '../generate.mjs';

test('regenerating the corpus reproduces every committed file byte for byte', () => {
  const first = generate();
  assert.deepEqual(diff(first), []);
  assert.deepEqual(generate(), first);
});

// Contract CI runs on a change under sync/; a file beyond it that the reference imports or reads must be among its paths
// too, under both triggers, or a change to that file regenerates nothing and tests nothing.
test('Contract CI runs on a change to every file beyond sync/ that the reference reads', () => {
  const sync = new URL('../../', import.meta.url);
  const repository = new URL('../../../', sync);
  const beyond = new Set();
  for (const file of readdirSync(new URL('reference/', sync), { recursive: true })) {
    if (!/\.m?js$/.test(file) || file.startsWith('test/')) continue;
    const module = new URL(`reference/${file}`, sync);
    for (const [, , target] of readFileSync(module, 'utf8').matchAll(/(?:from |new URL\()(['"])(\.\.?\/[^'"]+)\1/g)) {
      const read = new URL(target, module);
      if (!read.href.startsWith(sync.href)) beyond.add(read.href.slice(repository.href.length));
    }
  }
  assert.deepEqual([...beyond].sort(), ['packages/api-contract/genesis.js', 'packages/api-contract/gym/domain/coach-message.schema.json']);
  const workflow = readFileSync(new URL('.github/workflows/contract.yml', repository), 'utf8');
  for (const path of beyond) assert.equal(workflow.split(`- '${path}'`).length - 1, 2, `${path} under push and pull_request`);
});
