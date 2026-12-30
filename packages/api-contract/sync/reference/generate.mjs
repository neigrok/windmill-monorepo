#!/usr/bin/env node
// Generates the golden corpora from the reference model: the engine's (../corpus), that of an account change over several
// stores (../account-changes) and each product's (../../<product>/sync/corpus). `--check` writes nothing and exits 1 when any file on disk differs
// from what the reference generates, or is no longer generated.

import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CONSTANTS } from './core/constants.js';
import * as accountChangeVectors from './vectors/account-changes.js';
import * as admitVectors from './vectors/admit.js';
import * as actVectors from './vectors/acts.js';
import * as commitVectors from './vectors/commit.js';
import * as bodiesVectors from './vectors/bodies.js';
import * as versionsVectors from './vectors/versions.js';
import * as credentialsVectors from './vectors/credentials.js';
import * as declaredVectors from './vectors/declared.js';
import * as digestVectors from './vectors/digest.js';
import * as deriveVectors from './vectors/derive.js';
import * as fracindexVectors from './vectors/fracindex.js';
import * as gymVectors from './vectors/gym.js';
import * as journalVectors from './vectors/journal.js';
import * as hlcVectors from './vectors/hlc.js';
import * as holdVectors from './vectors/hold.js';
import * as identityVectors from './vectors/identity.js';
import * as jcsVectors from './vectors/jcs.js';
import * as joinVectors from './vectors/join.js';
import * as lineageVectors from './vectors/lineage.js';
import * as liveVectors from './vectors/live.js';
import * as machineVectors from './vectors/machine.js';
import * as pagesVectors from './vectors/pages.js';
import * as protocolVectors from './vectors/protocol.js';
import * as pushAnswerVectors from './vectors/push-answers.js';
import * as pushVectors from './vectors/push.js';
import * as pullVectors from './vectors/pull.js';
import * as refusalVectors from './vectors/refusal.js';
import * as referenceVectors from './vectors/references.js';
import * as registryVectors from './vectors/registry.js';
import * as restoreVectors from './vectors/restore.js';
import * as roadmapVectors from './vectors/roadmap.js';
import * as stampVectors from './vectors/stamp.js';
import * as scopedPredictionVectors from './vectors/scoped-predictions.js';
import * as sessionVectors from './vectors/sessions.js';
import * as sharedStoreVectors from './vectors/shared-store.js';
import * as textVectors from './vectors/text.js';
import * as undecodableVectors from './vectors/undecodable.js';
import * as undoVectors from './vectors/undo.js';
import * as viewVectors from './vectors/view.js';
import * as writeVectors from './vectors/write.js';

const BUILDERS = [
  scopedPredictionVectors,
  stampVectors, hlcVectors, jcsVectors, joinVectors, deriveVectors, identityVectors, fracindexVectors, digestVectors, machineVectors, textVectors, admitVectors, bodiesVectors, versionsVectors, credentialsVectors, pushVectors, pullVectors, liveVectors, pagesVectors, viewVectors, commitVectors, declaredVectors, actVectors, holdVectors, refusalVectors, referenceVectors, registryVectors, writeVectors, lineageVectors, protocolVectors, undoVectors, restoreVectors,
  sharedStoreVectors, sessionVectors, pushAnswerVectors, undecodableVectors,
];

// Each corpus: its directory, and the builders of its files, each naming them relative to that directory.
const CORPORA = [
  { dir: fileURLToPath(new URL('../corpus/', import.meta.url)), builders: [() => ({ 'constants.json': CONSTANTS }), ...BUILDERS.map((builder) => builder.files)] },
  // A corpus of its own, which the client library's runner claims: the clients that keep an order of their own do not (its README).
  { dir: fileURLToPath(new URL('../account-changes/', import.meta.url)), builders: [accountChangeVectors.files] },
  { dir: fileURLToPath(new URL('../../gym/sync/corpus/', import.meta.url)), builders: [gymVectors.files] },
  { dir: fileURLToPath(new URL('../../journal/sync/corpus/', import.meta.url)), builders: [journalVectors.files] },
  { dir: fileURLToPath(new URL('../../roadmap/sync/corpus/', import.meta.url)), builders: [roadmapVectors.files] },
];

// Every file's text, by its absolute path.
export function generate() {
  const texts = {};
  for (const { dir, builders } of CORPORA) {
    for (const builder of builders) {
      for (const [name, content] of Object.entries(builder())) {
        const path = join(dir, name);
        if (Object.hasOwn(texts, path)) throw new Error(`two builders write ${path}`);
        texts[path] = name.endsWith('.jsonl') ? `${content.map((line) => JSON.stringify(line)).join('\n')}\n` : `${JSON.stringify(content, null, 2)}\n`;
      }
    }
  }
  return texts;
}

function onDisk(dir) {
  if (!existsSync(dir)) return [];
  const found = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) found.push(...onDisk(path));
    else if (/\.jsonl?$/.test(entry.name)) found.push(path);
  }
  return found;
}

const everyOnDisk = () => CORPORA.flatMap(({ dir }) => onDisk(dir));

export function diff(texts) {
  const problems = [];
  for (const [path, text] of Object.entries(texts)) {
    let current = null;
    try {
      current = readFileSync(path, 'utf8');
    } catch {
      problems.push(`${relative(process.cwd(), path)}: missing`);
      continue;
    }
    if (current !== text) problems.push(`${relative(process.cwd(), path)}: differs`);
  }
  for (const path of everyOnDisk()) if (!Object.hasOwn(texts, path)) problems.push(`${relative(process.cwd(), path)}: no longer generated`);
  return problems;
}

function write(texts) {
  for (const path of everyOnDisk()) if (!Object.hasOwn(texts, path)) rmSync(path);
  for (const [path, text] of Object.entries(texts)) {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const texts = generate();
  if (process.argv.includes('--check')) {
    const problems = diff(texts);
    for (const problem of problems) console.error(problem);
    process.exit(problems.length ? 1 : 0);
  }
  write(texts);
  const count = (text, path) => (path.endsWith('.jsonl') ? text.trim().split('\n').length : Array.isArray(JSON.parse(text)) ? JSON.parse(text).length : 1);
  for (const [path, text] of Object.entries(texts).sort()) console.log(`${String(count(text, path)).padStart(5)}  ${relative(process.cwd(), path)}`);
}
