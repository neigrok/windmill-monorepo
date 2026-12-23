import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import test from 'node:test';
import { diff, generate } from '../generate.mjs';

test('regenerating the corpus reproduces every committed file byte for byte', () => {
  const first = generate();
  assert.deepEqual(diff(first), []);
  assert.deepEqual(generate(), first);
});

// Contract CI runs on a change under sync/; a file or directory beyond it that the reference imports, reads or writes must
// be among its paths too, by name or under a `/**` path, under both triggers, or a change there regenerates nothing and
// tests nothing.
test('Contract CI runs on a change to every file beyond sync/ that the reference reads or writes', () => {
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
  assert.deepEqual([...beyond].sort(), ['packages/api-contract/genesis.js', 'packages/api-contract/gym/domain/coach-message.schema.json',
    'packages/api-contract/gym/sync/', 'packages/api-contract/gym/sync/corpus/', 'packages/api-contract/journal/sync/', 'packages/api-contract/journal/sync/corpus/',
    'packages/api-contract/roadmap/sync/', 'packages/api-contract/roadmap/sync/corpus/']);
  const workflow = readFileSync(new URL('.github/workflows/contract.yml', repository), 'utf8');
  const paths = [...workflow.matchAll(/^ +- '([^'!][^']*)'$/gm)].map(([, path]) => path);
  const covers = (path, read) => path === read || (path.endsWith('/**') && read.startsWith(path.slice(0, -'**'.length)));
  for (const read of beyond) assert.equal(paths.filter((path) => covers(path, read)).length, 2, `${read} under push and pull_request`);
});
