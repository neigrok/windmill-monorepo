// @ts-check
// The kit's core against the engine's law. The corpus files its functions claim run here as `sync_core` and the JS
// reference run them, compared by the reference's `jcs`; what has no file of its own answers as the reference does.

import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';
import { viewRecord } from '../../../../packages/api-contract/sync/reference/client/views.js';
import { compareBytes } from '../../../../packages/api-contract/sync/reference/core/encoding.js';
import * as oracleJcs from '../../../../packages/api-contract/sync/reference/core/jcs.js';
import { Registry as OracleRegistry } from '../../../../packages/api-contract/sync/reference/core/registry.js';
import { creatableFault } from '../../../../packages/api-contract/sync/reference/core/restore.js';
import * as oracleRows from '../../../../packages/api-contract/sync/reference/core/rows.js';
import * as oracleValues from '../../../../packages/api-contract/sync/reference/core/values.js';
import { doubleOf } from '../../../../packages/api-contract/sync/reference/vectors/jcs.js';
import { between, compareMembers, dropKey } from '../../../src/platform/domain-kit/core/fracindex.js';
import { compareJcs, compareText, jcs, utf8 } from '../../../src/platform/domain-kit/core/jcs.js';
import { isVisible, latticeOf, seededId } from '../../../src/platform/domain-kit/core/records.js';
import { Registry } from '../../../src/platform/domain-kit/core/registry.js';
import { hashText, sha256 } from '../../../src/platform/domain-kit/core/sha256.js';
import { Stamp } from '../../../src/platform/domain-kit/core/stamp.js';
import { diff3 } from '../../../src/platform/domain-kit/core/textmerge.js';
import { lengthIn, roundToQuantum } from '../../../src/platform/domain-kit/values.js';
import { Contract } from './vectors.js';

/** @typedef {import('./vectors.js').Vector} Vector */

// Every vector's answer beside what it expects; one that expects an error gets whatever its input threw.
/**
 * @param {Vector[]} vectors
 * @param {(input: any) => unknown} run
 */
function replay(vectors, run) {
  assert.ok(vectors.length > 0, 'a claimed file holds vectors');
  for (const { name, input, expect } of vectors) {
    const refuses = oracleJcs.jcs(expect) === '{"error":true}';
    if (refuses) assert.throws(() => run(input), name);
    else assert.equal(oracleJcs.jcs(run(input)), oracleJcs.jcs(expect), name);
  }
}

const documents = () => /** @type {any[]} */ (['sync/probe', 'journal/sync/journal', 'roadmap/sync/roadmap', 'gym/sync/gym']
  .map((path) => Contract.json(`${path}.registry.json`)));

// Whole numbers below a bound, the same ones every run.
function draws() {
  let state = 7;
  return (/** @type {number} */ bound) => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state % bound;
  };
}

test('corpus jcs/values.json', () => {
  replay(Contract.vectors('sync/corpus/jcs/values.json'),
    (input) => ({ jcs: jcs(input.bits !== undefined ? doubleOf(input.bits) : JSON.parse(input.json)) }));
});

test('corpus stamp/order.json', () => {
  replay(Contract.vectors('sync/corpus/stamp/order.json'), ({ a, b }) => ({ order: Stamp.compare(a, b) }));
});

test('corpus stamp/codec.json, read: the kit writes no stamp', () => {
  replay(Contract.vectors('sync/corpus/stamp/codec.json'),
    ({ text }) => (Stamp.isValid(text) ? { valid: true, ...Stamp.parse(text) } : { valid: false }));
});

test('corpus fracindex/between.json', () => {
  replay(Contract.vectors('sync/corpus/fracindex/between.json'), ({ a, b }) => ({ key: between(a, b) }));
});

test('corpus fracindex/drop.json', () => {
  replay(Contract.vectors('sync/corpus/fracindex/drop.json'), ({ stored, drawn, moved, above }) => {
    const key = dropKey({ stored, drawn, moved, above });
    const order = (/** @type {{ id: string, key: string }[]} */ list) => list
      .map((member) => (member.id === moved ? { ...member, key } : member)).sort(compareMembers).map((member) => member.id);
    const drawnAfter = drawn.some((/** @type {{ id: string }} */ member) => member.id === moved) ? drawn : [...drawn, { id: moved, key }];
    return { key, drawn: order(drawnAfter), stored: order(stored) };
  });
});

test('corpus text/diff3.json', () => {
  replay(Contract.vectors('sync/corpus/text/diff3.json'), ({ base, head, mine }) => diff3(base, head, mine));
});

test('corpus identity/seeded.json, but for its 8 vectors that take a seeded id apart, which no product does', () => {
  const registry = new Registry(/** @type {any} */ (Contract.json('sync/probe.registry.json')));
  const vectors = Contract.vectors('sync/corpus/identity/seeded.json');
  const made = vectors.filter(({ input }) => input.op === 'make');
  const parsed = vectors.filter(({ input }) => input.op === 'parse');
  assert.deepEqual([made.length, parsed.length, vectors.length], [9, 8, 17]);

  replay(made, ({ type, seed, n }) => {
    const definition = registry.type(type);
    assert.ok(definition, type);
    return { id: seededId(definition, seed, n) };
  });
});

test('a type of the kit declares what the reference reads of it, in every registry the repository ships', () => {
  const facts = (/** @type {any} */ type) => ({ type: type.type, scope: type.scope, identity: type.identity, life: type.life === true,
    revivable: type.revivable === true, wholePut: type.wholePut === true, cap: type.cap, singletonId: type.singletonId, hasBorn: type.hasBorn,
    fields: type.fields, clientLattice: type.clientLatticeFieldNames, texts: type.textFieldNames });

  for (const document of documents()) {
    const registry = new Registry(document);
    const oracle = new OracleRegistry(document);
    assert.deepEqual([...registry.types.values()].map(facts), [...oracle.types.values()].map(facts));
    assert.deepEqual([...registry.types.values()].map((type) => type.canUndoCreation),
      [...oracle.types.values()].map((type) => creatableFault(type) === null));
    assert.deepEqual([...registry.types.values()].map((type) => Object.keys(type.fields).filter((name) => type.isLattice(name))),
      [...oracle.types.values()].map((type) => type.latticeFieldNames));
    assert.deepEqual([registry.version, [...registry.commands]], [oracle.version, [...oracle.commands]]);
  }
});

test('a scope names its kind as the reference reads it, and a text that names none names none', () => {
  const scopes = ['self/probe', 'self/gym', 'self/overlay', 'self/overlay/b_00000001', 'self/overlay/', 'self/overlay/b_00000001/x', 'self/probe/x',
    'self/', 'self', '', 'tree/b_00000001', 'tree/', 'tree/b_0000\u000001', 'self/overlay/b_0000\u000001', 'tree/b_00000001/x', 'device/probe',
    'device/gym', 'device/probe/x', 'other/probe', 'self/constructor'];
  for (const document of documents()) {
    const registry = new Registry(document);
    const oracle = new OracleRegistry(document);
    assert.deepEqual(scopes.map((scope) => [scope, registry.scopeKindOf(scope)]), scopes.map((scope) => [scope, oracle.scopeKindOf(scope)]));
  }
});

test('a record is visible, and its registers read, as the reference has them, over every confirmed row of the view vectors', () => {
  const [probe] = documents();
  const registry = new Registry(probe);
  const oracle = new OracleRegistry(probe);
  const rows = ['drawn', 'stored'].flatMap((view) => Contract.vectors(`sync/corpus/view/${view}.json`))
    .flatMap(({ input }) => Object.values(input.replica.confirmed).flat());
  const note = { t: 'note', id: 'note0001', seq: 1 };
  const records = [...rows, note, { ...note, x: { body: { text: ' \n', rev: 1, merged: false } } }].map((row) => /** @type {any} */ (viewRecord(row)));

  assert.ok(records.length > 20);
  assert.deepEqual(records.map((record) => [record.id, isVisible(registry.type(record.t), record), latticeOf(record)]),
    records.map((record) => [record.id, oracleRows.isVisible(oracle.type(record.t), record), oracleRows.latticeOf(record)]));
});

test('a number rounds to a quantum, and a text measures, as the engine has them', () => {
  const draw = draws();
  const quanta = [1, 5, 0.5, 0.25, 0.1, 0.01, 0.001, 1 / 3];
  const values = [0, -0, 1.005, 10.235, -10.235, 2.5, -2.5, 1e-7, 1e21, 1e308, Number.MAX_VALUE, Number.NaN, Number.POSITIVE_INFINITY,
    ...Array.from({ length: 2000 }, () => (draw(2_000_001) - 1_000_000) / (10 ** draw(6)))];
  for (const quantum of quanta) {
    const rounded = (/** @type {(value: number, quantum: number) => number} */ round) => values.map((value) => [value, round(value, quantum)]);
    assert.deepEqual(rounded(roundToQuantum), rounded(oracleValues.roundToQuantum), `quantum ${quantum}`);
  }

  const texts = ['', 'abc', 'e\u0301', 'Ж', '\u{1f600}', '\ud800'];
  const measured = (/** @type {(unit: 'chars' | 'bytes', text: string) => number} */ measure) => texts.map((text) => [text, measure('chars', text), measure('bytes', text)]);
  assert.deepEqual(measured(lengthIn), measured(oracleValues.lengthIn));
});

test('SHA-256 agrees with Node over every padding, over a view into other bytes, and over any text', () => {
  const bytes = Uint8Array.from({ length: 400 }, (_, index) => index & 255);
  const lengths = Array.from({ length: 260 }, (_, length) => length);
  const views = lengths.map((length) => bytes.subarray(1, length + 1));
  assert.deepEqual(views.map(sha256), views.map((view) => createHash('sha256').update(view).digest('hex')));

  const texts = ['', 'abc', '\0é€\u{1f600}', 'e\u0301', '\ud800', 'a\ud800b', 'a'.repeat(100_000)];
  assert.deepEqual(texts.map(hashText), texts.map((text) => createHash('sha256').update(text, 'utf8').digest('hex')));
});

test('text compares as its UTF-8 bytes where code-unit order differs, a lone surrogate as U+FFFD, any value as the encoder reads it', () => {
  /** @type {[any, any, number][]} */
  const cases = [
    ['', '', 0],
    ['', 'a', -1],
    ['\uffff', '\u{10000}', -1],
    ['\ue000', '\u{1f600}', -1],
    ['\ud800', '\ufffd', 0],
    ['\udc00', '\ufffd', 0],
    ['\ud800x', '\u{10000}', -1],
    ['\ud800', '\u{10000}', -1],
    ['\udc00\ud800', '\ufffd\ufffd', 0],
    ['\u{10000}', '\u{10000}a', -1],
    ['\u{10ffff}', '\ufffd', 1],
    [undefined, '', 0],
    [undefined, 'a', -1],
    [null, 'null', 0],
    [7, '7', 0],
  ];
  assert.deepEqual(cases.map(([a, b]) => [a, b, compareText(a, b)]), cases);
  assert.deepEqual(cases.map(([a, b]) => [a, b, compareBytes(utf8(a), utf8(b))]), cases);
});

test('text order agrees with the encoder\'s byte order over random BMP, astral and lone-surrogate text and its prefixes', () => {
  const pieces = ['a', 'z', '0', '~', '\u0000', '\u007f', '\u0080', '\u00e9', '\u07ff', '\u0800', '\u4e2d', '\ud7ff', '\ue000',
    '\ufffd', '\uffff', '\u{10000}', '\u{1f600}', '\u{10ffff}', '\ud800', '\udbff', '\udc00', '\udfff'];
  const draw = draws();
  const texts = Array.from({ length: 4000 }, () => Array.from({ length: draw(9) }, () => pieces[draw(pieces.length)]).join(''));
  const pairs = texts.flatMap((text, index) => [
    [text, texts[(index + 1) % texts.length] ?? ''],
    ...Array.from({ length: text.length }, (_, end) => [text.slice(0, end), text]),
    ...Array.from({ length: text.length }, (_, end) => [text, text.slice(0, end)]),
  ]);

  const disagreements = pairs.filter(([a = '', b = '']) => compareText(a, b) !== compareBytes(utf8(a), utf8(b)));
  assert.ok(pairs.length > 30000);
  assert.deepEqual(disagreements, []);
  assert.deepEqual([...texts].sort(compareText), [...texts].sort((a, b) => compareBytes(utf8(a), utf8(b))));
});

test('values order by the bytes of their canonical text, whose closing quote puts a longer text first where it goes on below one', () => {
  const ids = ['a', 'a!', 'a"', 'a b', 'ab', ['a', 'b'], ['a'], '\u{1f600}', '\uffff'];
  const ordered = (/** @type {(a: any, b: any) => number} */ compare) => [...ids].sort(compare);
  assert.deepEqual(ordered(compareJcs), ordered(oracleJcs.compareJcs));
  assert.deepEqual(['a', 'a!', 'a b'].sort(compareJcs), ['a b', 'a!', 'a']);
});
