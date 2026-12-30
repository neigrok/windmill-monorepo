// §9.1's wire types, as every engine's decoder reads them: a scope ref's shapes, a record id, a stamped register and life,
// a text write, a delta and a command, with the combinators a stored record's shape is told by.

import { Stamp } from './stamp.js';

export const isObject = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);
export const optional = (value, decodes) => value === undefined || decodes(value);
export const arrayOf = (value, decodes) => Array.isArray(value) && value.every(decodes);
export const membersOf = (value, decodes) => isObject(value) && Object.values(value).every(decodes);
export const isText = (value) => typeof value === 'string';
export const PRINTABLE = /^[\x20-\x7e]+$/;

export function isScopeRef(value) {
  if (!isText(value) || !PRINTABLE.test(value)) return false;
  const parts = value.split('/');
  if (parts.some((part) => part === '')) return false;
  if (parts[0] === 'self') return parts.length === 2 || (parts.length === 3 && parts[1] === 'overlay');
  return parts.length === 2 && (parts[0] === 'tree' || parts[0] === 'device');
}
export const isRecordId = (id) => isText(id) || (Array.isArray(id) && id.length > 0 && id.every(isText));
export const isRegister = (pair) => Array.isArray(pair) && pair.length === 2 && Stamp.isValid(pair[1]);
export const isLife = (pair) => isRegister(pair) && (pair[0] === 'alive' || pair[0] === 'dead');
export const isTextBase = (base) => isObject(base) && (base.rev !== undefined ? Number.isSafeInteger(base.rev) : isText(base.text));
export const isTextWrite = (write) => isObject(write) && isText(write.text) && isTextBase(write.base);
export const isDelta = (delta) => isObject(delta) && isText(delta.t) && isRecordId(delta.id)
  && optional(delta.life, isLife) && optional(delta.born, Stamp.isValid)
  && optional(delta.f, (f) => membersOf(f, isRegister) && Object.keys(f).every((name) => PRINTABLE.test(name)))
  && optional(delta.x, (x) => membersOf(x, isTextWrite)) && optional(delta.v, isObject);
export const isCommand = (cmd) => isObject(cmd) && isText(cmd.name) && cmd.args !== undefined;
export const isProjection = (projection) => isObject(projection) && isScopeRef(projection.scope) && arrayOf(projection.d, isDelta);
