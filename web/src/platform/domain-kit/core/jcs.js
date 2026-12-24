// @ts-check
// Canonical JSON (RFC 8785, engine §3.2 `jcs`) and the orders of the law, which compare UTF-8 bytes: a text by its own,
// a value by its canonical text's.

/** @typedef {null | boolean | number | string | Json[] | {[key: string]: Json}} Json */

const LONE_SURROGATE = /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/;
const encoder = new TextEncoder();

export class JcsError extends Error {}

/**
 * @param {unknown} value
 * @returns {string}
 */
export function jcs(value) {
  if (value === null) return 'null';
  if (value === true) return 'true';
  if (value === false) return 'false';
  if (typeof value === 'number') {
    if (!Number.isFinite(value)) throw new JcsError(`not a finite number: ${value}`);
    return Object.is(value, -0) ? '0' : String(value);
  }
  if (typeof value === 'string') {
    if (LONE_SURROGATE.test(value)) throw new JcsError('string holds a lone surrogate');
    return JSON.stringify(value);
  }
  if (Array.isArray(value)) return `[${value.map(jcs).join(',')}]`;
  if (typeof value === 'object') {
    const members = /** @type {Record<string, unknown>} */ (value);
    const keys = Object.keys(members).filter((key) => members[key] !== undefined).sort();
    return `{${keys.map((key) => `${jcs(key)}:${jcs(members[key])}`).join(',')}}`;
  }
  throw new JcsError(`not a JSON value: ${typeof value}`);
}

/** @param {string} text */
export function utf8(text) {
  return encoder.encode(text);
}

/** @param {unknown} value */
export function jcsBytes(value) {
  return utf8(jcs(value));
}

// JSON equality by JCS; an absent value equals only an absent value.
/**
 * @param {Json | undefined} a
 * @param {Json | undefined} b
 */
export function sameJson(a, b) {
  if (a === undefined || b === undefined) return a === b;
  return jcs(a) === jcs(b);
}

// Text in the order of its UTF-8 bytes, read without encoding: UTF-8 orders as code points do, so the texts compare
// code point by code point, a lone surrogate reading as U+FFFD as the encoder writes it. As the encoder takes them, an
// absent text reads as empty and any other value as its string.
/**
 * @param {string} left
 * @param {string} right
 */
export function compareText(left, right) {
  const a = left === undefined ? '' : `${left}`;
  const b = right === undefined ? '' : `${right}`;
  const scalarAt = (/** @type {string} */ text, /** @type {number} */ index) => {
    const point = text.codePointAt(index) ?? 0;
    return point >= 0xd800 && point <= 0xdfff ? 0xfffd : point;
  };
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const x = scalarAt(a, i);
    const y = scalarAt(b, j);
    if (x !== y) return x < y ? -1 : 1;
    i += x > 0xffff ? 2 : 1;
    j += y > 0xffff ? 2 : 1;
  }
  return Number(i < a.length) - Number(j < b.length);
}

// Values in the order of their canonical texts, as records order by id: `a!` before `a`, whose text ends in a quote.
/**
 * @param {unknown} a
 * @param {unknown} b
 */
export function compareJcs(a, b) {
  return compareText(jcs(a), jcs(b));
}

/** @param {Iterable<string>} names */
export function uniqueInByteOrder(names) {
  return [...new Set(names)].sort(compareText);
}
