// Measures what one pull chunk costs the browser engine as its scope fills: a first pull of a tree an observation holds, from
// the reference server, which the engine stores in chunks, on fake-indexeddb in Node. Each chunk is split into its write
// transaction and the publication after it, which ends as the observation tells its holder, by the rows the scope held before
// it. A chunk should cost what it brings, so the publication at 10,000 rows held is compared with its cost at 500. The chunks
// are of the 64 rows the engine takes at the least, for its writer is left no time to take more. A measuring tool, not a gate:
// fake-indexeddb is not a browser's IndexedDB, and only the shape is comparable.
//
//   node scripts/benchmark-pull-chunks.mjs [--rows 10500] [--runs 3]

import { CONSTANTS } from '../../packages/api-contract/sync/reference/core/constants.js';
import { scopeDigest } from '../../packages/api-contract/sync/reference/core/digest.js';
import { openEngine } from '../test/platform/sync/face.js';
import { environment } from '../test/platform/sync/fakes.js';
import { signIn } from '../test/platform/sync/signIn.js';

const named = new Map();
for (let index = 2; index < process.argv.length; index += 2) named.set(process.argv[index].replace(/^--/, ''), Number(process.argv[index + 1]));
const ROWS = named.get('rows') ?? 10500;
const RUNS = named.get('runs') ?? 3;
const COMPARED = [500, 10000];
const BAND = 250;

const median = (values) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];
const round = (value) => Math.round(value * 100) / 100;

// One first pull of ROWS tags into the observed tree, each chunk timed by part.
async function pullOnce() {
  const env = environment();
  const rows = Array.from({ length: ROWS }, (_, index) => ({ t: 'tag', id: `t${String(index).padStart(6, '0')}`, seq: 1, rc: 1, ru: 1,
    life: ['alive', '1:0:srv'], f: { label: [`label ${index} `.repeat(4), '1:0:srv'] } }));
  env.state.insertScope('tree:b1', { kind: 'tree', owner: 'A', seq: 1, digest: scopeDigest(rows) });
  for (const row of rows) env.state.putRow('tree:b1', row);
  Object.assign(env.transport, { account: 'A', limits: { ...CONSTANTS, PULL_PAGE_BYTES: Infinity } });

  const engine = await openEngine({ ...env.options, limits: { WRITER_SLICE_MS: 0 } });
  await engine.start();
  await signIn(engine, 'A');
  await env.pass();
  const tags = engine.observe('tree/b1');

  const chunks = [];
  let begunAt, writtenAt, held = 0;
  env.storage.on('readwrite', () => { begunAt = performance.now(); });
  env.storage.on('commit', (transaction) => transaction.addEventListener('complete', () => { writtenAt = performance.now(); }));
  tags.subscribe(() => {
    const { length } = tags.getSnapshot().drawn;
    if (length === held) return;
    chunks.push({ held, writeMs: writtenAt - begunAt, publishMs: performance.now() - writtenAt });
    held = length;
  });
  await engine.subscribe('tree/b1');
  await env.pass();

  if (held !== ROWS) throw new Error('the pull did not land whole');
  engine.close();
  return chunks;
}

function report(runs) {
  const chunks = runs.flat();
  console.log(`${ROWS} rows, ${runs.length} runs: per chunk, the median by tenth of the rows held (ms)`);
  console.log('     held     write  publication');
  for (let tenth = 0; tenth < 10; tenth++) {
    const band = chunks.filter(({ held }) => Math.floor(held * 10 / ROWS) === tenth);
    if (!band.length) continue;
    const column = (pick) => String(round(median(band.map(pick)))).padStart(9);
    console.log(`${String(Math.round(median(band.map(({ held }) => held)))).padStart(9)} ${column((c) => c.writeMs)} ${column((c) => c.publishMs)}`);
  }
  const publication = (held) => runs.map((run) => median(run.filter((c) => Math.abs(c.held - held) <= BAND).map((c) => c.publishMs)));
  const [low, high] = COMPARED.map(publication);
  const ratios = low.map((value, index) => high[index] / value);
  console.log(`publication at ${COMPARED[1]} rows held is ${round(median(ratios))}× its cost at ${COMPARED[0]} (runs: ${ratios.map(round).join(', ')})`);
}

const runs = [];
for (let run = 0; run < RUNS; run++) runs.push(await pullOnce());
report(runs);
