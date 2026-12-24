// @ts-check
// A record as the engine's views hold it (engine §7.6, §9.1): its key, whether it is there, its registers, and the id a
// caller seeds (D-8).

import { jcs } from './jcs.js';

/** @typedef {import('./jcs.js').Json} Json */
/** @typedef {string | Json[]} RecordID a tuple-keyed type's id is an array, whose JCS is its identity */
/** @typedef {{ t: string, id: RecordID }} RecordRef */
/**
 * The engine's view record: lattice registers `[value, stamp]`, texts as plain strings, serials as numbers; a confirmed
 * record also keeps its row's `seq`.
 * @typedef {{ t: string, id: RecordID, life?: [string, string], born?: string, f?: Record<string, [Json, string]>,
 *   x?: Record<string, string>, v?: Record<string, number>, seq?: number, rc?: number }} ViewRecord
 */
/** @typedef {Pick<ViewRecord, 'life' | 'born' | 'f'>} Lattice */

/**
 * @param {string} type
 * @param {RecordID} id
 */
export function recordKey(type, id) {
  return jcs([type, id]);
}

// Engine §7.6: a singleton always; a record of a type with life while it is alive; any other while a `visibleWhen` field
// holds a value or a text that is not blank, or while it holds any field where its type names none. A record of a type the
// registry does not know never is.
/**
 * @param {import('./registry.js').TypeDef | undefined} type
 * @param {ViewRecord} record
 */
export function isVisible(type, record) {
  if (type === undefined) return false;
  if (type.identity === 'singleton') return true;
  if (type.life) return record.life?.[0] === 'alive';
  if (!type.visibleWhen) return Object.keys(record.f ?? {}).length + Object.keys(record.x ?? {}).length > 0;

  return type.visibleWhen.some((name) => {
    const text = record.x?.[name];
    if (text !== undefined) return text.trim() !== '';
    const value = record.f?.[name]?.[0];
    return value !== undefined && value !== null && value !== '';
  });
}

// A record's registers without its texts: what two views agree on when a record is drawn as it is confirmed.
/**
 * @param {ViewRecord} record
 * @returns {Lattice}
 */
export function latticeOf(record) {
  /** @type {Lattice} */
  const lattice = {};
  if (record.life !== undefined) lattice.life = record.life;
  if (record.born !== undefined) lattice.born = record.born;
  if (record.f && Object.keys(record.f).length > 0) lattice.f = record.f;
  return lattice;
}

// The `n`th id a seed makes, `<seed>-<n>` (D-8): the same for the same seed, on any device.
/**
 * @param {import('./registry.js').TypeDef | undefined} type
 * @param {string} seed
 * @param {number} n
 */
export function seededId(type, seed, n) {
  if (type?.seeded === undefined || type.idPattern === undefined) throw new Error(`${type?.type ?? 'an undeclared type'} does not seed ids`);
  const pattern = new RegExp(type.idPattern, 'u');
  if (seed.length > type.seeded.seedMax || !pattern.test(seed)) {
    throw new Error(`seed ${JSON.stringify(seed)} is not an id of at most ${type.seeded.seedMax} characters`);
  }
  if (!Number.isInteger(n) || n < 1 || n > type.seeded.ordinalMax) throw new Error(`ordinal ${n} is outside 1..${type.seeded.ordinalMax}`);

  const id = `${seed}-${n}`;
  if (!pattern.test(id)) throw new Error(`${id} does not match ${type.idPattern}`);
  return id;
}
