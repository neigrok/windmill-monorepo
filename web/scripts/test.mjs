import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { availableParallelism, tmpdir } from 'node:os';
import { join, resolve, sep } from 'node:path';
import { run } from 'node:test';
import { spec } from 'node:test/reporters';

// `npm run build` holds production's DSN for its bundle. Tests that report inject their own, so a failure a test provokes never reaches production's Sentry project.
delete process.env.VITE_SENTRY_DSN;
// A suite tests the roadmap rails it names, never the build's: `npm run build` at `own` runs the same tests as at `shared`.
delete process.env.VITE_ROADMAP_RAILS;
delete process.env.VITE_ROADMAP_API_BASE_URL;

const requestedConcurrency = process.env.WM_TEST_CONCURRENCY;
if (requestedConcurrency !== undefined && !['1', '2', '3', '4'].includes(requestedConcurrency)) {
  console.error('WM_TEST_CONCURRENCY must be exactly 1, 2, 3, or 4');
  process.exit(1);
}

const shardOfTotal = /^([1-9]\d*)\/([1-9]\d*)$/.exec(process.env.WM_TEST_SHARD ?? '1/1');
const shard = Number(shardOfTotal?.[1]);
const total = Number(shardOfTotal?.[2]);
if (!shardOfTotal || shard > total) {
  console.error('WM_TEST_SHARD must be shard/total with 1 <= shard <= total, such as 2/4');
  process.exit(1);
}

// One directory for the run, where test files leave what one of them builds for the rest (WM_TEST_RUN_DIR). A runner
// told to stop exits, so the directory goes then too.
const runDirectory = mkdtempSync(join(tmpdir(), 'windmill-test-run-'));
process.env.WM_TEST_RUN_DIR = runDirectory;
process.on('exit', () => rmSync(runDirectory, { recursive: true, force: true }));
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => process.exit(1));

const files = [];
function discover(directory) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) discover(path);
    else if (/\.test\.(js|mjs)$/.test(entry.name)) files.push(path);
  }
}
const selected = process.argv[2] ?? 'test';
discover(selected);
if (resolve(selected).startsWith(resolve('test/platform/sync') + sep)) files.push('test/platform/sync/corpus.test.js');
// Every shard of a total deals the same sorted list, so each file runs in exactly one of them: a folder is not read
// in the same order on every machine.
const shardFiles = files.sort().filter((_, index) => index % total === shard - 1);
if (process.env.WM_TEST_SHARD !== undefined) console.log(`shard ${shard}/${total}: ${shardFiles.length} of ${files.length} files`);
const performanceFiles = shardFiles.filter((file) => /\.perf\.test\.(js|mjs)$/.test(file));
const runtimeFuzzFiles = shardFiles.filter((file) => file.endsWith('platform/sync/fuzz/runtime.test.js'));
const ordinaryFiles = shardFiles.filter((file) => !performanceFiles.includes(file) && !runtimeFuzzFiles.includes(file));
if (ordinaryFiles.length) {
  const concurrency = Math.min(Number(requestedConcurrency ?? 4), Math.max(1, availableParallelism() - 1));
  const runner = run({ files: ordinaryFiles, concurrency, timeout: 120000 });
  runner.on('test:fail', () => { process.exitCode = 1; });
  for await (const chunk of runner.compose(spec())) process.stdout.write(chunk);
}
if (runtimeFuzzFiles.length) {
  const runner = run({ files: runtimeFuzzFiles, concurrency: false, timeout: 300000 });
  runner.on('test:fail', () => { process.exitCode = 1; });
  for await (const chunk of runner.compose(spec())) process.stdout.write(chunk);
}
// Run the large training fixtures after the parallel workers have exited.
if (performanceFiles.length) {
  const result = spawnSync(process.execPath,
    ['--test', '--test-concurrency=1', '--test-timeout=120000', ...performanceFiles], { stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exitCode = 1;
}
