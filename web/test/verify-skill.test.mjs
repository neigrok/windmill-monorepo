import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

const skill = readFileSync(new URL('../../.claude/skills/verify/SKILL.md', import.meta.url), 'utf8');
const section = skill.split('## Backend suites\n')[1].split('\n## ')[0];
const recipes = [...section.matchAll(/```sh\n([\s\S]*?)```/g)].map((match) => match[1]);

function execute(recipe, failure = '') {
  const directory = mkdtempSync(join(tmpdir(), 'verify-recipe-'));
  try {
    const log = join(directory, 'calls.jsonl');
    for (const program of ['cmake', 'ctest', 'createdb', 'psql', 'dropdb']) {
      const path = join(directory, program);
      writeFileSync(path, `#!${process.execPath}\n` + `
        const fs = require('node:fs');
        fs.appendFileSync(process.env.RECIPE_LOG, JSON.stringify({
          program: ${JSON.stringify(program)}, args: process.argv.slice(2),
          postgres: process.env.WM_PG_TEST ?? null,
          database: process.env.DATABASE_URL ?? null,
        }) + '\\n');
        if (process.env.RECIPE_FAILURE === ${JSON.stringify(program)}) process.exitCode = 1;
      `);
      chmodSync(path, 0o755);
    }
    const result = spawnSync('sh', ['-eu', '-c', recipe], { encoding: 'utf8', env: {
      ...process.env, PATH: `${directory}:${process.env.PATH}`, RECIPE_LOG: log,
      WM_VERIFY_DB: 'cf_recipe', WM_PG_TEST: '', DATABASE_URL: '',
      CTEST_PARALLEL_LEVEL: '8',
      RECIPE_FAILURE: failure,
    } });
    assert.equal(result.status, failure ? 1 : 0, result.stderr);
    return readFileSync(log, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  } finally { rmSync(directory, { recursive: true, force: true }); }
}

test('verify skill configures and runs the complete non-Postgres gate explicitly', () => {
  const calls = execute(recipes[0]);
  assert.deepEqual(calls.filter(({ program }) => program === 'cmake').map(({ args }) => args), [
    ['-S', 'backend', '-B', 'backend/build'], ['--build', 'backend/build', '-j8'],
  ]);
  assert.deepEqual(calls.filter(({ program }) => program === 'ctest'), [{
    program: 'ctest', args: ['--test-dir', 'backend/build', '--parallel', '1', '-V'],
    postgres: null, database: null,
  }]);
});

test('verify skill drops its database when a suite fails', () => {
  const calls = execute(recipes[1], 'ctest');
  assert.deepEqual(calls.filter(({ program }) => program === 'dropdb').map(({ args }) => args), [['-h', '/tmp', 'cf_recipe']]);
});

test('verify skill gives the Postgres suites one initialized database and drops it', () => {
  const calls = execute(recipes[1]);
  assert.deepEqual(calls.filter(({ program }) => program !== 'cmake').map(({ program, args }) => [program, args]), [
    ['createdb', ['-h', '/tmp', 'cf_recipe']],
    ['psql', ['postgresql:///cf_recipe?host=/tmp', '-v', 'ON_ERROR_STOP=1', '-f', 'backend/db/schema.sql']],
    ['ctest', ['--test-dir', 'backend/build', '--parallel', '1', '-V']],
    ['dropdb', ['-h', '/tmp', 'cf_recipe']],
  ]);

  const suites = calls.find(({ program }) => program === 'ctest');
  assert.deepEqual([suites.postgres, suites.database], ['1', 'postgresql:///cf_recipe?host=/tmp']);
});
