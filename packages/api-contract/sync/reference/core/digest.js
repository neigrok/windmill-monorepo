// §6.12 the scope digest: the sum, mod 2^256, of sha256(jcs(row)) over a scope's alive rows, each row
// exactly as a page carries it. The wire and the stores carry it as 64 lowercase hex characters.

import { hashText } from './encoding.js';
import { jcs } from './jcs.js';
import { isAlive } from './rows.js';

const MODULUS = 1n << 256n;

export const ZERO_DIGEST = '0'.repeat(64);

export function rowHash(row) {
  if (row === undefined || !isAlive(row)) return 0n;
  return BigInt(`0x${hashText(jcs(row))}`);
}

export function toHex(value) {
  return value.toString(16).padStart(64, '0');
}

export function fromHex(hex) {
  return BigInt(`0x${hex}`);
}

// One row change: `before` and `after` are the stored rows, undefined when absent, and `hash` takes a row's hash.
export function replaceRow(digestHex, before, after, hash = rowHash) {
  const next = (fromHex(digestHex) - hash(before) + hash(after)) % MODULUS;
  return toHex((next + MODULUS) % MODULUS);
}

// The hash of each stored row an engine hashed, kept with the row's object, as the client MAY keep it beside the row. A
// stored row is replaced, never changed in place (§3.4), so its hash stands while that object does: a change that replaces
// the object hashes it no second time, and the same row read again as another object is hashed again.
export class RowHashes {
  #hashes = new WeakMap();

  of(row) {
    if (row === undefined) return 0n;
    if (!this.#hashes.has(row)) this.#hashes.set(row, rowHash(row));
    return this.#hashes.get(row);
  }

  replace(digestHex, before, after) {
    return replaceRow(digestHex, before, after, (row) => this.of(row));
  }
}

export function scopeDigest(rows) {
  let sum = 0n;
  for (const row of rows) sum = (sum + rowHash(row)) % MODULUS;
  return toHex(sum);
}
