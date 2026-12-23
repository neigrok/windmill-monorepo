// Measures what one pull chunk costs the browser engine as its scope fills: a first pull of a tree scope an observation
// holds, applied by `storePages` in chunks of a fixed size, on fake-indexeddb in Node. Each chunk is split into its write
// transaction and the publication after it (the store's read and the observations' refresh), by the rows the scope held
// before it. A chunk should cost what it brings, so the publication at 10,000 rows held is compared with its cost at 500.
// A measuring tool, not a gate: fake-indexeddb is not a browser's IndexedDB, and only the shape is comparable.
//
//   node scripts/benchmark-pull-chunks.mjs [--rows 10500] [--chunk 64] [--runs 3]

import { BrowserSyncEngine } from '../src/platform/sync/engine.js';
import { Cursor } from '../../packages/api-contract/sync/reference/core/wire.js';
import { scopeDigest } from '../../packages/api-contract/sync/reference/core/digest.js';
import { environment, until } from '../test/platform/sync/fakes.js';
import { signIn } from '../test/platform/sync/signIn.js';

const named = new Map();
for (let index = 2; index < process.argv.length; index += 2) named.set(process.argv[index].replace(/^--/, ''), Number(process.argv[index + 1]));
const ROWS = named.get('rows') ?? 10500;
const CHUNK = named.get('chunk') ?? 64;
const RUNS = named.get('runs') ?? 3;
const SCOPE = 'tree/b1';
const COMPARED = [500, 10000];
const BAND = 250;

const median = (values) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];
const round = (value) => Math.round(value * 100) / 100;

// One first pull of ROWS tag rows into the observed tree scope, each chunk timed by part.
async function pullOnce() {
  const env = environment();
  const engine = await BrowserSyncEngine.open(env.options);
  await engine.start();
  await until(() => engine.leader);
  env.transport.account = 'A';
  await signIn(engine, 'A');
  await until(() => engine.leader);
  env.transport.response = () => new Promise(() => {});
  await engine.subscribe(SCOPE);
  engine.observe(SCOPE);
  const rows = Array.from({ length: ROWS }, (_, index) => ({ t: 'tag', id: `t${String(index).padStart(6, '0')}`, seq: 1, rc: 1, ru: 1,
    life: ['alive', '1:0:srv'], f: { label: [`label ${index} `.repeat(4), '1:0:srv'] } }));
  const page = { scope: SCOPE, kind: 'rows', rows, cursor: Cursor.encode({ e: 'ep-1', m: 'live', s: 1 }), more: false, seq: 1, digest: scopeDigest(rows) };

  engine.pullChunk.size = CHUNK;
  engine.pullChunk.record = () => {};
  const chunks = [];
  let chunk = null;
  const timed = (owner, name, part) => {
    const original = owner[name].bind(owner);
    owner[name] = (...args) => {
      if (!chunk) return original(...args);
      const started = performance.now();
      const result = original(...args);
      const settle = () => { chunk[part(...args)] += performance.now() - started; };
      if (result?.then) return result.finally(settle);
      settle();
      return result;
    };
  };
  timed(engine.store, 'transact', (change, options = {}) => (options.readonly ? 'readMs' : 'writeMs'));
  timed(engine.views.get(SCOPE), 'refresh', () => 'observeMs');
  const write = engine.write.bind(engine);
  engine.write = async (...args) => {
    chunk = { held: Math.min(ROWS, chunks.length * CHUNK), writeMs: 0, readMs: 0, observeMs: 0 };
    try { return await write(...args); } finally { chunks.push(chunk); chunk = null; }
  };
  await engine.storePages(engine.device.activeReplica.storageHandle, [{ cursor: null, page }]);
  if (engine.views.get(SCOPE).snapshot.drawn.length !== ROWS) throw new Error('the pull did not land whole');
  engine.close();
  return chunks;
}

function report(runs) {
  const chunks = runs.flat();
  console.log(`${ROWS} rows in chunks of ${CHUNK}, ${runs.length} runs: per chunk, the median by tenth of the rows held (ms)`);
  console.log('     held     write      read   observe  publication');
  for (let tenth = 0; tenth < 10; tenth++) {
    const band = chunks.filter(({ held }) => Math.floor(held * 10 / ROWS) === tenth);
    if (!band.length) continue;
    const column = (pick) => String(round(median(band.map(pick)))).padStart(9);
    console.log(`${String(Math.round(median(band.map(({ held }) => held)))).padStart(9)} ${column((c) => c.writeMs)} ${column((c) => c.readMs)} ${column((c) => c.observeMs)} ${column((c) => c.readMs + c.observeMs)}`);
  }
  const publication = (held) => runs.map((run) => median(run.filter((c) => Math.abs(c.held - held) <= BAND).map((c) => c.readMs + c.observeMs)));
  const [low, high] = COMPARED.map(publication);
  const ratios = low.map((value, index) => high[index] / value);
  console.log(`publication at ${COMPARED[1]} rows held is ${round(median(ratios))}× its cost at ${COMPARED[0]} (runs: ${ratios.map(round).join(', ')})`);
}

const runs = [];
for (let run = 0; run < RUNS; run++) runs.push(await pullOnce());
report(runs);
