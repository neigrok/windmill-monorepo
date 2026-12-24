// @ts-check

import { DecodeError } from '../../../../src/platform/domain-kit/entities.js';
import { Reader, Views } from '../../../../src/platform/domain-kit/reading.js';
import { recordKey } from '../../../../../packages/api-contract/sync/reference/core/rows.js';
import { checkDomain } from '../../../../../packages/api-contract/sync/reference/core/values.js';
import { JournalRules } from '../../../../src/products/journal/domain/journalRules.js';
import { ProductCorpus } from '../../../platform/domain-kit/productCorpus.js';
import { ContractError, momentOf } from '../../../platform/domain-kit/vectors.js';

/** @typedef {import('../../../platform/domain-kit/vectors.js').Vector} Vector */

// A journal scene signed out adds the queued saves of its pages, and one of Talk's stories the mark, to the kit's records.
export class JournalCorpus extends ProductCorpus {
  /** @param {Vector} vector @param {string} scope */
  reader(vector, scope) {
    const { saves = [], devices = {} } = vector.input;
    const views = this.views(vector, scope, this.mints(vector));
    /** @type {Map<string, string[]>} */
    const unsentWrites = new Map();
    for (const { gestureId, day } of saves) {
      const key = recordKey('page', day);
      unsentWrites.set(key, [...(unsentWrites.get(key) ?? []), gestureId]);
    }
    return new Reader(new Views(this.book.registry, { drawn: views.drawn, stored: views.stored, isAnonymous: views.isAnonymous, devices, unsentWrites }),
      scope, momentOf(vector.input));
  }

  /** @param {Vector} vector */
  runValue(vector) {
    const { input } = vector;
    if (input.op === 'deviceRow') {
      const row = this.book.registry.document.products.journal?.device?.[input.row];
      if (!row?.value) throw new ContractError(`the journal registry declares no value of a device row ${input.row}`);
      return { admitted: checkDomain(row.value, input.value) === null };
    }

    try { return super.value(vector); }
    catch (error) {
      if (error instanceof DecodeError) return { error: true };
      throw error;
    }
  }
}

export const corpus = new JournalCorpus(JournalRules.book, JournalRules.spec);
