// §9 encodings both roles compute: the §6.2 intent digest, a request body's size (§9.1), a body as the server
// parses it, the account id form (§9.1), the widest body of an intent pushed alone (§7.1 step 8), a push response's
// size as §9.3 bounds it, the §9.4 cursor as unpadded base64url of jcs({e, m, s, k?, a?}), and the string rule both
// check an intent by (§6.1 step 2, §7.1 step 7).

import { utf8, hashText, encode64, decode64 } from './encoding.js';
import { CONSTANTS } from './constants.js';
import { holdsLoneSurrogate, jcs } from './jcs.js';

export function intentDigest(intent) {
  return hashText(jcs(intent));
}

// A request body's bytes as the server measures them: a client sends the request's jcs (§7.4).
export function bodyBytes(request) {
  return utf8(jcs(request)).length;
}

// The most arrays and objects a body may nest.
const BODY_MAX_DEPTH = 1000;

const NUMBER = /-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?/y;

// A body's value, or undefined when the body is malformed: not JSON, a key repeated in one object, arrays and
// objects nested deeper than BODY_MAX_DEPTH, a number literal that is not a finite double or a nonzero one that rounds
// to zero, or a string holding a lone surrogate. A key compares as the string it decodes to, so `"a"` and `"\u0061"`
// repeat one key. A cursor's JSON is read the same way.
export function parseBody(text) {
  let value;
  try {
    value = JSON.parse(text);
  } catch {
    return undefined;
  }
  const open = [];
  let expectsKey = false;
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at];
    if (char === '"') {
      let end = at + 1;
      while (text[end] !== '"') end += text[end] === '\\' ? 2 : 1;
      const string = JSON.parse(text.slice(at, end + 1));
      if (holdsLoneSurrogate(string)) return undefined;
      if (expectsKey) {
        const keys = open[open.length - 1];
        if (keys.has(string)) return undefined;
        keys.add(string);
      }
      expectsKey = false;
      at = end;
    } else if (char === '-' || (char >= '0' && char <= '9')) {
      NUMBER.lastIndex = at;
      const [literal] = NUMBER.exec(text);
      const number = Number(literal);
      const nonzeroDigits = /[1-9]/.test(literal.split(/[eE]/)[0]);
      if (!Number.isFinite(number) || (number === 0 && nonzeroDigits)) return undefined;
      at += literal.length - 1;
    } else if (char === '{' || char === '[') {
      open.push(char === '{' ? new Set() : null);
      if (open.length > BODY_MAX_DEPTH) return undefined;
      expectsKey = char === '{';
    } else if (char === '}' || char === ']') {
      open.pop();
    } else if (char === ',') {
      expectsKey = open[open.length - 1] !== null;
    }
  }
  return value;
}

// §9.1: an account id is at most ACCOUNT_ID_BYTES bytes of UTF-8, holding no character jcs escapes and no `/`.
export function isAccountId(id) {
  return typeof id === 'string' && utf8(id).length <= CONSTANTS.ACCOUNT_ID_BYTES && jcs(id) === `"${id}"` && !id.includes('/');
}

// §7.1 step 8: the body of `intent` pushed alone by a replica at its widest: `n` and `ackThrough` at
// 2^53 − 1, and the replica's account, or, for an anon replica (no account yet), an account of
// ACCOUNT_ID_BYTES. An entry that fits it fits any request alone.
export function widestAloneBytes({ replica, account }, intent) {
  const widest = Number.MAX_SAFE_INTEGER;
  return bodyBytes({ replica, account: account ?? 'a'.repeat(CONSTANTS.ACCOUNT_ID_BYTES), ackThrough: widest, intents: [{ ...intent, n: widest }] });
}

// §9.3: the bytes of a push's 200 carrying `results`, each under its `n`, with serverTime, lastN and retry at
// 2^53 − 1, as the account it is served as in the epoch it answers from.
export function pushResponseBytes(results, epoch, account) {
  const widest = Number.MAX_SAFE_INTEGER;
  return utf8(jcs({ serverTime: widest, epoch, as: account, lastN: widest, results, retry: { n: widest, retryAfterMs: widest } })).length;
}

// §6.1 step 16: the bytes of that response carrying one result alone, under the widest `n`.
export function aloneResponseBytes(result, epoch, account) {
  return pushResponseBytes([{ n: Number.MAX_SAFE_INTEGER, ...result }], epoch, account);
}

// Any string of the value, a key or a value at any depth, holding U+0000.
export function holdsNul(value) {
  if (typeof value === 'string') return value.includes('\u0000');
  if (Array.isArray(value)) return value.some(holdsNul);
  if (value !== null && typeof value === 'object') return Object.entries(value).some(([key, inner]) => key.includes('\u0000') || holdsNul(inner));
  return false;
}

const CURSOR_KEYS = new Set(['e', 'm', 's', 'k', 'a']);

// A record id: a string, or a tuple key, a nonempty array of record ids, which nests when a part is itself a tuple key.
function isRecordId(id) {
  return typeof id === 'string' || (Array.isArray(id) && id.length > 0 && id.every(isRecordId));
}

// e a string; m boot or live; s a seq; k absent or [type, record id]; a present iff booting, at least s.
function isCursor(cursor) {
  if (cursor === null || typeof cursor !== 'object' || Array.isArray(cursor)) return false;
  if (Object.keys(cursor).some((key) => !CURSOR_KEYS.has(key))) return false;
  if (typeof cursor.e !== 'string' || !['boot', 'live'].includes(cursor.m)) return false;
  if (!Number.isSafeInteger(cursor.s) || cursor.s < 0) return false;
  if (cursor.k !== undefined && !(Array.isArray(cursor.k) && cursor.k.length === 2 && typeof cursor.k[0] === 'string' && isRecordId(cursor.k[1]))) return false;
  if (cursor.m === 'live') return cursor.a === undefined;
  return Number.isSafeInteger(cursor.a) && cursor.a >= cursor.s;
}

export const Cursor = {
  encode(cursor) {
    return encode64(jcs(cursor));
  },

  // A text that is not unpadded base64url of a cursor's JSON, read as a body is, or that does not re-encode to itself,
  // decodes to no cursor.
  decode(text) {
    if (typeof text !== 'string') return null;
    let json;
    try {
      json = decode64(text);
    } catch {
      return null;
    }
    const cursor = parseBody(json);
    return isCursor(cursor) && Cursor.encode(cursor) === text ? cursor : null;
  },
};
