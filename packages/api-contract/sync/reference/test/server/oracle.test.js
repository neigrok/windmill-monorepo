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

test('a schema the server refuses is answered before the request is served, with no as and no live events', () => {
  const state = { epoch: 'ep-1', clock: { ms: 0, counter: 0 }, accounts: { A: { name: 'Ann' } } };

  const { answers } = answered([
    JSON.stringify({ op: 'seed', state }),
    JSON.stringify({ op: 'push', account: 'A', schema: '1', serverNow: 1000, request: {} }),
    JSON.stringify({ op: 'pull', account: 'A', schema: '06', serverNow: 2000, request: {} }),
    JSON.stringify({ op: 'hello', account: 'A', schema: '6', serverNow: 3000 }),
  ]);

  assert.deepEqual(answers.slice(1, 3), [
    { op: 'push', response: { status: 426, body: { serverTime: 1000, epoch: 'ep-1', error: 'upgrade-required' } }, live: [] },
    { op: 'pull', response: { status: 400, body: { serverTime: 2000, epoch: 'ep-1', error: 'malformed' } }, live: [] },
  ]);
  assert.equal(answers[3].response.status, 200);
});

test('the ticks of a refused admission stay in the oracle\'s clock, as in the Rust engine\'s', () => {
  const state = { epoch: 'ep-1', clock: { ms: 0, counter: 0 }, accounts: { A: { name: 'Ann' } } };
  const card = (id) => ({ scope: 'self/probe', d: [{ t: 'card', id, born: null, life: ['alive', null], f: { title: ['Big task', null] } }] });

  const { answers } = answered([
    JSON.stringify({ op: 'seed', state }),
    JSON.stringify({ op: 'call', account: 'A', tool: 'probe.fuzz', args: {}, intents: ['card0001', 'card0002', 'card0003', 'card0004'].map(card), serverNow: 1000 }),
    JSON.stringify({ op: 'dump' }),
  ]);

  assert.deepEqual([answers[1].result, answers[2].state.clock], [{ s: 'refused', code: 'cap', detail: { cap: 3, type: 'card' } }, { ms: 1000, counter: 3 }]);
});
