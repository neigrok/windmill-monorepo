// @ts-check
// Stamps as product code reads them (engine D-1, §3.1, §10.1): the text `ms:counter:actor` in its parts, and the order
// of two. The engine alone writes one.

const COUNTER_LIMIT = 2 ** 32;
const MS_LIMIT = 2 ** 53;
const DECIMAL = /^(0|[1-9][0-9]*)$/;
const ACTOR = /^[\x20-\x7e]{1,64}$/;
const UNSET = '0:0:';

export class StampError extends Error {}

export const Stamp = Object.freeze({
  UNSET,

  /**
   * @param {unknown} text
   * @returns {{ ms: number, counter: number, actor: string }}
   */
  parse(text) {
    if (typeof text !== 'string') throw new StampError(`stamp is not a string: ${JSON.stringify(text)}`);
    if (text === UNSET) return { ms: 0, counter: 0, actor: '' };

    const first = text.indexOf(':');
    const second = first < 0 ? -1 : text.indexOf(':', first + 1);
    if (second < 0) throw new StampError(`stamp lacks two colons: ${text}`);

    const msText = text.slice(0, first);
    const counterText = text.slice(first + 1, second);
    if (!DECIMAL.test(msText) || !DECIMAL.test(counterText)) throw new StampError(`stamp numbers are not plain decimal: ${text}`);

    const ms = Number(msText);
    const counter = Number(counterText);
    if (!(ms < MS_LIMIT)) throw new StampError(`stamp ms is not below 2^53: ${text}`);
    if (!(counter < COUNTER_LIMIT)) throw new StampError(`stamp counter is not below 2^32: ${text}`);

    const actor = text.slice(second + 1);
    if (!ACTOR.test(actor)) throw new StampError(`stamp actor is not 1-64 printable ASCII bytes: ${text}`);
    return { ms, counter, actor };
  },

  /** @param {unknown} text */
  isValid(text) {
    try {
      Stamp.parse(text);
      return true;
    } catch (error) {
      if (error instanceof StampError) return false;
      throw error;
    }
  },

  /**
   * @param {string} a
   * @param {string} b
   */
  compare(a, b) {
    const x = Stamp.parse(a);
    const y = Stamp.parse(b);
    if (x.ms !== y.ms) return x.ms < y.ms ? -1 : 1;
    if (x.counter !== y.counter) return x.counter < y.counter ? -1 : 1;
    if (x.actor === y.actor) return 0;
    return x.actor < y.actor ? -1 : 1;
  },
});
