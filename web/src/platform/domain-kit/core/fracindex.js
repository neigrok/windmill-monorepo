// @ts-check
// Fractional order keys (engine D-25): jitterless base-62 keys that sort bytewise, a list's order, and the key a drop
// writes.

import { compareJcs } from './jcs.js';

/** @typedef {{ id: import('./records.js').RecordID, key: string }} ListMember */

const DIGITS = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';
const ZERO = '0';
const LAST = 'z';
const SMALLEST_INTEGER = `A${ZERO.repeat(26)}`;

export class OrderKeyError extends Error {}

/** @param {string} head */
function integerLength(head) {
  if (head >= 'a' && head <= 'z') return head.charCodeAt(0) - 'a'.charCodeAt(0) + 2;
  if (head >= 'A' && head <= 'Z') return 'Z'.charCodeAt(0) - head.charCodeAt(0) + 2;
  throw new OrderKeyError(`invalid order-key head: ${head}`);
}

/** @param {string} key */
function integerPart(key) {
  const length = integerLength(key.charAt(0));
  if (length > key.length) throw new OrderKeyError(`invalid order key: ${key}`);
  return key.slice(0, length);
}

/** @param {unknown} key */
function checkKey(key) {
  if (typeof key !== 'string' || key === '' || key === SMALLEST_INTEGER) throw new OrderKeyError(`invalid order key: ${key}`);
  if ([...key].some((char) => !DIGITS.includes(char))) throw new OrderKeyError(`invalid order-key digit: ${key}`);
  const integer = integerPart(key);
  if (key.slice(integer.length).endsWith(ZERO)) throw new OrderKeyError(`invalid order key (trailing zero): ${key}`);
}

/** @param {unknown} key */
export function isOrderKey(key) {
  try {
    checkKey(key);
    return true;
  } catch (error) {
    if (error instanceof OrderKeyError) return false;
    throw error;
  }
}

/**
 * @param {string} a
 * @param {string | null} b
 * @returns {string}
 */
function midpoint(a, b) {
  if (b !== null && a >= b) throw new OrderKeyError(`${a} >= ${b}`);
  if (a.endsWith(ZERO) || (b !== null && b.endsWith(ZERO))) throw new OrderKeyError('trailing zero');
  if (b !== null) {
    let shared = 0;
    while ((a.charAt(shared) || ZERO) === b.charAt(shared)) shared += 1;
    if (shared > 0) return b.slice(0, shared) + midpoint(a.slice(shared), b.slice(shared));
  }

  const digitA = a ? DIGITS.indexOf(a.charAt(0)) : 0;
  const digitB = b !== null ? DIGITS.indexOf(b.charAt(0)) : DIGITS.length;
  // The middle digit, the upper of two.
  if (digitB - digitA > 1) return DIGITS.charAt((digitA + digitB + 1) >> 1);
  if (b !== null && b.length > 1) return b.slice(0, 1);
  return DIGITS.charAt(digitA) + midpoint(a.slice(1), null);
}

// The integer one step up (`+1`) or down (`-1`), or null past the last one.
/**
 * @param {string} integer
 * @param {1 | -1} direction
 */
function stepInteger(integer, direction) {
  const head = integer.charAt(0);
  const digits = integer.slice(1).split('');
  const overflowDigit = direction > 0 ? ZERO : LAST;
  let carry = true;
  for (let i = digits.length - 1; carry && i >= 0; i -= 1) {
    const next = DIGITS.indexOf(digits[i] ?? ZERO) + direction;
    carry = next === DIGITS.length || next === -1;
    digits[i] = carry ? overflowDigit : DIGITS.charAt(next);
  }
  if (!carry) return head + digits.join('');

  if (direction > 0) {
    if (head === 'Z') return `a${ZERO}`;
    if (head === 'z') return null;
    const next = String.fromCharCode(head.charCodeAt(0) + 1);
    if (next > 'a') digits.push(ZERO);
    else digits.pop();
    return next + digits.join('');
  }
  if (head === 'a') return `Z${LAST}`;
  if (head === 'A') return null;
  const previous = String.fromCharCode(head.charCodeAt(0) - 1);
  if (previous < 'Z') digits.push(LAST);
  else digits.pop();
  return previous + digits.join('');
}

// A key above `a` and below `b`; null is the list's end on that side.
/**
 * @param {string | null} a
 * @param {string | null} b
 * @returns {string}
 */
export function between(a, b) {
  if (a !== null) checkKey(a);
  if (b !== null) checkKey(b);
  if (a !== null && b !== null && a >= b) throw new OrderKeyError(`${a} >= ${b}`);

  if (a === null && b === null) return `a${ZERO}`;
  if (a === null) return keyBelow(/** @type {string} */ (b));

  const integer = integerPart(a);
  const fraction = a.slice(integer.length);
  const higher = stepInteger(integer, 1);
  if (b === null) return higher === null ? integer + midpoint(fraction, null) : higher;

  const integerB = integerPart(b);
  if (integer === integerB) return integer + midpoint(fraction, b.slice(integerB.length));
  if (higher === null) throw new OrderKeyError('cannot increment any more');
  return higher < b ? higher : integer + midpoint(fraction, null);
}

/** @param {string} key */
function keyBelow(key) {
  const integer = integerPart(key);
  if (integer === SMALLEST_INTEGER) return integer + midpoint('', key.slice(integer.length));
  if (integer < key) return integer;
  const lower = stepInteger(integer, -1);
  if (lower === null) throw new OrderKeyError('cannot decrement any more');
  return lower === SMALLEST_INTEGER ? lower + midpoint('', null) : lower;
}

// A list's order: by key, and members with equal keys as records order, by their ids.
/**
 * @param {ListMember} x
 * @param {ListMember} y
 */
export function compareMembers(x, y) {
  if (x.key !== y.key) return x.key < y.key ? -1 : 1;
  return compareJcs(x.id, y.id);
}

// The key a drop writes. `stored` and `drawn` are the list's visible members in each view; `above` is the member right
// above the drop point, looked up in `drawn`, then in `stored`, or null at the top.
/** @param {{ stored: readonly ListMember[], drawn: readonly ListMember[], moved: string, above: string | null }} drop */
export function dropKey({ stored, drawn, moved, above }) {
  const storedOrder = stored.filter((member) => member.id !== moved).sort(compareMembers);
  if (above === null) return between(null, storedOrder[0]?.key ?? null);

  const anchor = drawn.find((member) => member.id === above) ?? storedOrder.find((member) => member.id === above);
  if (!anchor) throw new OrderKeyError(`drop anchor ${above} is not in the list`);
  const successor = storedOrder.find((member) => member.key > anchor.key);
  return between(anchor.key, successor?.key ?? null);
}
