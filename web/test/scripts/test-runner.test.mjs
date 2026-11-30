import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { availableParallelism } from 'node:os';
import { basename, join } from 'node:path';
import test from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

test('CLI caps actual worker overlap, executes every case, each in exactly one shard of a total, gives each run one directory that goes when it exits, and rejects invalid settings before execution', { timeout: 90000 }, async (t) => {
  const scratch = fileURLToPath(new URL('../../../.claude/scratch/concurrency/', import.meta.url));
  await mkdir(scratch, { recursive: true });
  const directory = await mkdtemp(join(scratch, 'runner-'));
  const temporary = await mkdtemp(join(scratch, 'temporary-'));
  const trace = join(directory, 'events.ndjson');
  const children = new Set();
  t.after(async () => {
    for (const child of children) process.kill(-child.pid, 'SIGKILL');
    await rm(directory, { recursive: true, force: true });
    await rm(temporary, { recursive: true, force: true });
  });

  // ordinary-2 lies in a folder named as ordinary-1's file begins: the folder is found before that file and sorts after it.
  await mkdir(join(directory, 'ordinary-1'));
  for (const stage of ['ordinary', 'performance']) {
    for (let file = 0; file < (stage === 'ordinary' ? 4 : 2); file += 1) {
      const name = `${stage}-${file}${stage === 'performance' ? '.perf' : ''}.test.mjs`;
      await writeFile(join(directory, name === 'ordinary-2.test.mjs' ? 'ordinary-1' : '', name), `
import assert from 'node:assert/strict';
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { setTimeout } from 'node:timers/promises';

for (let index = 0; index < 2; index += 1) {
  const name = '${stage}-${file}-' + index;
  test(name, async () => {
    const event = (phase) => appendFileSync(process.env.WM_RUNNER_TRACE,
      JSON.stringify({ stage: '${stage}', name, phase, pid: process.pid,
        runDirectory: process.env.WM_TEST_RUN_DIR, held: existsSync(process.env.WM_TEST_RUN_DIR ?? '') }) + '\\n');
    event('start');
    try {
      if ('${stage}' === 'ordinary') {
        const deadline = Date.now() + 2500;
        while ((readFileSync(process.env.WM_RUNNER_TRACE, 'utf8').match(/"phase":"start"/g) ?? []).length < Number(process.env.WM_RUNNER_STARTS)) {
          assert.ok(Date.now() < deadline, 'synthetic expected workers did not overlap');
          await setTimeout(10);
        }
      }
      await setTimeout(60);
      if (process.env.WM_RUNNER_FAIL === '1' && name === 'ordinary-0-1') assert.fail('synthetic runner failure');
    } finally {
      event('end');
    }
  });
}
`);
    }
  }

  // The child is handed a run directory that is not its own, as it is when this file runs under the runner.
  const run = async ({ setting, shard, fail = false, TMPDIR = temporary }) => {
    await writeFile(trace, '');
    const expected = Math.min(Number(setting ?? 4), Math.max(1, availableParallelism() - 1));
    const env = { ...process.env, WM_RUNNER_TRACE: trace, WM_RUNNER_STARTS: String(expected), WM_RUNNER_FAIL: fail ? '1' : '0',
      TMPDIR, WM_TEST_RUN_DIR: join(temporary, 'inherited') };
    delete env.NODE_TEST_CONTEXT;
    delete env.WM_TEST_CONCURRENCY;
    delete env.WM_TEST_SHARD;
    if (setting !== undefined) env.WM_TEST_CONCURRENCY = setting;
    if (shard !== undefined) env.WM_TEST_SHARD = shard;
    const child = spawn(process.execPath, [fileURLToPath(new URL('../../scripts/test.mjs', import.meta.url)), directory],
      { env, detached: true, stdio: ['ignore', 'pipe', 'pipe'] });
    children.add(child);
    let output = '';
    child.stdout.on('data', (chunk) => { output += chunk; });
    child.stderr.on('data', (chunk) => { output += chunk; });
    let expired = false;
    const timer = setTimeout(() => {
      expired = true;
      process.kill(-child.pid, 'SIGKILL');
    }, 15000);
    try {
      const result = await new Promise((resolve, reject) => {
        child.once('error', reject);
        child.once('close', (code, signal) => resolve({ code, signal }));
      });
      assert.equal(expired, false, `test runner child exceeded 15 seconds\n${output}`);
      const events = (await readFile(trace, 'utf8')).split('\n').filter(Boolean).map((line) => JSON.parse(line));
      const runDirectories = [...new Set(events.map((event) => event.runDirectory))];
      assert.deepEqual({ shared: runDirectories.length <= 1, held: events.every((event) => event.held), left: await readdir(temporary) },
        { shared: true, held: true, left: [] });
      return { ...result, output, events, expected, runDirectory: runDirectories[0] };
    } finally {
      clearTimeout(timer);
      children.delete(child);
    }
  };

  const runDirectories = [];
  for (const setting of ['1', '2', '3', '4', undefined]) {
    const result = await run({ setting });
    runDirectories.push(result.runDirectory);
    assert.equal(result.code, 0, result.output);
    assert.equal(result.signal, null);
    assert.doesNotMatch(result.output, /^shard /m);
    const active = new Set();
    const peak = { ordinary: 0, performance: 0 };
    for (const event of result.events) {
      if (event.phase === 'start') {
        active.add(event.pid);
        peak[event.stage] = Math.max(peak[event.stage], active.size);
      } else {
        active.delete(event.pid);
      }
    }
    assert.deepEqual(peak, { ordinary: result.expected, performance: 1 });
    assert.deepEqual([...active], []);
    for (const phase of ['start', 'end']) {
      assert.deepEqual(result.events.filter((event) => event.phase === phase).map((event) => event.name).sort(), [
        'ordinary-0-0', 'ordinary-0-1', 'ordinary-1-0', 'ordinary-1-1',
        'ordinary-2-0', 'ordinary-2-1', 'ordinary-3-0', 'ordinary-3-1',
        'performance-0-0', 'performance-0-1', 'performance-1-0', 'performance-1-1',
      ]);
    }
  }

  const failure = await run({ setting: '2', fail: true });
  runDirectories.push(failure.runDirectory);
  assert.deepEqual(runDirectories.map((path) => path.startsWith(join(temporary, 'windmill-test-run-'))), [true, true, true, true, true, true]);
  assert.equal(new Set(runDirectories).size, 6);
  assert.equal(failure.code, 1, failure.output);
  assert.equal(failure.signal, null);
  assert.match(failure.output, /synthetic runner failure/);
  assert.deepEqual(failure.events.filter((event) => event.phase === 'end').map((event) => event.name).sort(), [
    'ordinary-0-0', 'ordinary-0-1', 'ordinary-1-0', 'ordinary-1-1',
    'ordinary-2-0', 'ordinary-2-1', 'ordinary-3-0', 'ordinary-3-1',
    'performance-0-0', 'performance-0-1', 'performance-1-0', 'performance-1-1',
  ]);

  // These runs' TMPDIR does not exist, so a runner that made its directory before refusing would print mkdtemp's error.
  for (const setting of ['', '0', '5', '01', '1.0', '+1', ' 1', '1 ', '2\n', 'NaN']) {
    const result = await run({ setting, TMPDIR: join(temporary, 'absent') });
    assert.equal(result.code, 1);
    assert.equal(result.signal, null);
    assert.equal(result.output, 'WM_TEST_CONCURRENCY must be exactly 1, 2, 3, or 4\n');
    assert.deepEqual(result.events, []);
  }

  const shards = [];
  for (const shard of ['1/4', '2/4', '3/4', '4/4']) {
    const result = await run({ setting: '1', shard });
    assert.equal(result.code, 0, result.output);
    assert.equal(result.signal, null);
    shards.push({ said: result.output.split('\n', 1)[0], ran: result.events.filter((event) => event.phase === 'end').map((event) => event.name).sort() });
  }
  assert.deepEqual(shards, [
    { said: 'shard 1/4: 2 of 6 files', ran: ['ordinary-0-0', 'ordinary-0-1', 'performance-0-0', 'performance-0-1'] },
    { said: 'shard 2/4: 2 of 6 files', ran: ['ordinary-1-0', 'ordinary-1-1', 'performance-1-0', 'performance-1-1'] },
    { said: 'shard 3/4: 1 of 6 files', ran: ['ordinary-2-0', 'ordinary-2-1'] },
    { said: 'shard 4/4: 1 of 6 files', ran: ['ordinary-3-0', 'ordinary-3-1'] },
  ]);
  const beyond = await run({ setting: '1', shard: '7/7' });
  assert.deepEqual({ code: beyond.code, signal: beyond.signal, output: beyond.output, events: beyond.events },
    { code: 0, signal: null, output: 'shard 7/7: 0 of 6 files\n', events: [] });

  for (const shard of ['', '0/4', '5/4', '1/0', '01/4', '1/4 ', 'a/b', '2', '-1/4']) {
    const result = await run({ shard, TMPDIR: join(temporary, 'absent') });
    assert.equal(result.code, 1);
    assert.equal(result.signal, null);
    assert.equal(result.output, 'WM_TEST_SHARD must be shard/total with 1 <= shard <= total, such as 2/4\n');
    assert.deepEqual(result.events, []);
  }
});

test('CLI told to stop by an interrupt, a termination or a hangup exits and takes its run directory with it', { timeout: 60000 }, async (t) => {
  const scratch = fileURLToPath(new URL('../../../.claude/scratch/concurrency/', import.meta.url));
  await mkdir(scratch, { recursive: true });
  const directory = await mkdtemp(join(scratch, 'stopped-'));
  const temporary = await mkdtemp(join(scratch, 'temporary-'));
  const groups = new Set();
  t.after(async () => {
    for (const group of groups) {
      try { process.kill(-group, 'SIGKILL'); } catch { /* every process of the group has gone */ }
    }
    await rm(directory, { recursive: true, force: true });
    await rm(temporary, { recursive: true, force: true });
  });
  await writeFile(join(directory, 'held.test.mjs'), `
import { renameSync, writeFileSync } from 'node:fs';
import test from 'node:test';
import { setTimeout } from 'node:timers/promises';

test('held', async () => {
  writeFileSync(process.env.WM_RUNNER_MARK + '.partial', process.env.WM_TEST_RUN_DIR);
  renameSync(process.env.WM_RUNNER_MARK + '.partial', process.env.WM_RUNNER_MARK);
  await setTimeout(20000);
});
`);

  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    const mark = join(directory, `${signal}.mark`);
    const env = { ...process.env, TMPDIR: temporary, WM_RUNNER_MARK: mark };
    delete env.NODE_TEST_CONTEXT;
    delete env.WM_TEST_CONCURRENCY;
    delete env.WM_TEST_SHARD;
    const child = spawn(process.execPath, [fileURLToPath(new URL('../../scripts/test.mjs', import.meta.url)), directory],
      { env, detached: true, stdio: 'ignore' });
    groups.add(child.pid);
    const closed = new Promise((resolve, reject) => {
      child.once('error', reject);
      child.once('close', (code, by) => resolve({ code, signal: by }));
    });
    const deadline = Date.now() + 15000;
    let runDirectory;
    while (!(runDirectory = await readFile(mark, 'utf8').catch(() => null))) {
      assert.ok(Date.now() < deadline, 'the synthetic case did not start within 15 seconds');
      await delay(20);
    }
    assert.deepEqual(await readdir(temporary), [basename(runDirectory)]);
    child.kill(signal);
    assert.deepEqual({ ...await closed, left: await readdir(temporary) }, { code: 1, signal: null, left: [] });
  }
});
