import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const oracle = fileURLToPath(new URL('../../server/oracle.js', import.meta.url));

const answered = (lines) => {
  const run = spawnSync(process.execPath, [oracle], { input: lines.map((line) => `${line}\n`).join(''), encoding: 'utf8' });
  return { status: run.status, answers: run.stdout.trimEnd().split('\n').map((line) => JSON.parse(line)) };
};

test('the oracle answers every line with one line, a request it cannot serve with an error naming it', () => {
  const state = { epoch: 'ep-1', clock: { ms: 0, counter: 0 }, accounts: { A: { name: 'Ann' } } };
  const notJson = (() => {
    try {
      return JSON.parse('not json');
    } catch (error) {
      return error.message;
    }
  })();

  const { status, answers } = answered([
    'not json',
    JSON.stringify({ op: 'hello', account: 'A', serverNow: 1000 }),
    JSON.stringify({ op: 'seed', state }),
    JSON.stringify({ op: 'push', account: 'A', serverNow: 1000 }),
    JSON.stringify({ op: 'nope' }),
    JSON.stringify({ op: 'dump' }),
  ]);

  assert.equal(status, 0);
  assert.deepEqual(answers, [
    { op: null, error: `the line is not JSON: ${notJson}` },
    { op: 'hello', error: 'hello: no state is seeded yet' },
    { op: 'seed', seeded: true },
    { op: 'push', error: 'push: not a JSON value: undefined' },
    { op: 'nope', error: 'nope: no such request' },
    { op: 'dump', state: { accounts: { A: { name: 'Ann' } }, clock: { counter: 0, ms: 0 }, epoch: 'ep-1' } },
  ]);
});
