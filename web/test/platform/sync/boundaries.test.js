// The shell and the products reach the sync engine's state only through the engine's own calls (engine.md §2.5, §7.10,
// §7.12): no shell file writes through the engine's transaction or edits the device's metadata itself, and no product
// reaches into a replica's device rows or the device's replicas.

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { asked } from './face.js';

const SUITE = path.dirname(fileURLToPath(import.meta.url));
const SRC = path.resolve(SUITE, '../../../src');
const TESTS = path.resolve(SUITE, '../..');

function sourceFiles(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) return sourceFiles(full);
    return /\.(js|jsx|mjs)$/.test(entry.name) ? [full] : [];
  });
}

// Every line of the files under `directory` that matches one of `shapes`, as `file:line`.
function linesMatching(directory, shapes) {
  return sourceFiles(directory).flatMap((file) => fs.readFileSync(file, 'utf8').split('\n').flatMap((line, index) =>
    shapes.some((shape) => shape.test(line)) ? [`${path.relative(SRC, file)}:${index + 1}`] : []));
}

test('no shell file writes the engine\'s state: it asks the engine', () => {
  assert.deepEqual(linesMatching(path.join(SRC, 'shell'), [
    /\bengine\.write\(/,
    /\bmeta\.[A-Za-z]+\s*=[^=]/,
    /\bdelete\s+[\w.?]*\bmeta\./,
  ]), []);
});

test('products reach device rows and replicas only through the engine', () => {
  assert.deepEqual(linesMatching(path.join(SRC, 'products'), [/\.deviceRows\??\.?\(/, /\bdevice\.replicas\b/]), []);
});

// A product writes the device through its domain's actions and the engine's own calls.
test('no product writes the engine\'s device itself', () => {
  assert.deepEqual(linesMatching(path.join(SRC, 'products'), [/\bengine\.write\(/, /\bmeta\.[A-Za-z]+\s*=[^=]/, /\bdelete\s+[\w.?]*\bmeta\./]), []);
});

// Only the engine's own files read the memory it holds: the rest of the app asks it by a name that says what is asked, which is
// what the client library answers in its place (docs/foundation/sync-client.md §3.7).
test('nothing outside the engine\'s own files reaches into its memory', () => {
  const memory = [
    /\bengine\??\.(device|store|write)\b/,
    /\{[^{}]*\b(device|store|write)\b[^{}]*\}\s*=\s*[^;]*\bengine\b(?!\??\.)/,
    /\bactiveReplica\b/,
    /\bserverOffsetMs\b/,
  ];
  const reaching = ['const replica = session.engine?.device.activeReplica;', 'const { device } = this.engine;', 'await engine.write(null, forget);',
    'const now = Date.now() + replica.meta.serverOffsetMs;', 'const { id } = held.activeReplica;'];
  assert.deepEqual(reaching.filter((line) => !memory.some((shape) => shape.test(line))), []);

  const engines = /^platform\/sync\/(?!session\.js|react\.js)/;
  assert.deepEqual(linesMatching(SRC, memory).filter((line) => !engines.test(line)), []);
});

// The suite holds an engine as the app does (docs/foundation/sync-client.md §9.7). The roadmap's layout has an engine of its
// own, which lays a tree out.
test('the face a test holds an engine by answers what the app asks of one, and nothing else', () => {
  const holds = (file) => !/^products\/roadmap\/(layout|graph)\//.test(file)
    && (!file.startsWith('platform/sync/') || ['platform/sync/session.js', 'platform/sync/react.js'].includes(file));
  const names = sourceFiles(SRC).filter((file) => holds(path.relative(SRC, file))).flatMap((file) => {
    const code = fs.readFileSync(file, 'utf8').replaceAll(/\/\/.*$/gm, '');
    return [...code.matchAll(/(?<!\/)\bengine\??\.(\w+)/g)].map(([, name]) => name);
  });
  assert.deepEqual([...new Set(names)].sort(), asked);
});

// The two boundary tests hold such a line as the text of a case.
test('a test opens an engine by its face and reaches into none, but for the mechanisms that leave with today\'s engine', () => {
  const holding = (shape) => sourceFiles(TESTS).filter((file) => shape.test(fs.readFileSync(file, 'utf8')))
    .map((file) => path.relative(TESTS, file)).sort();

  assert.deepEqual({ opening: holding(/\bBrowserSyncEngine(\.open)?\(/), reaching: holding(/\bengine\??\.(device|store|write)\b/) }, {
    opening: ['platform/sync/face.js', 'platform/sync/mechanisms.test.js'],
    reaching: ['platform/sync/boundaries.test.js', 'platform/sync/mechanisms.test.js', 'products/roadmap/room/engineBoundary.test.js'],
  });
});
