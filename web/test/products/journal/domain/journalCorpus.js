// @ts-check

import { DecodeError } from '../../../../src/platform/domain-kit/entities.js';
import { Reader, Views } from '../../../../src/platform/domain-kit/reading.js';
import { Plan } from '../../../../src/platform/domain-kit/plans.js';
import { Fault, Violation } from '../../../../src/platform/domain-kit/values.js';
import { checkDomain } from '../../../../../packages/api-contract/sync/reference/core/values.js';
import { PageDocument } from '../../../../src/products/journal/domain/page.js';
import { JournalRules } from '../../../../src/products/journal/domain/journalRules.js';
import { ClaimPageCommand, ContentClock, EditorDraft, JournalWriting, PendingClaim, SavePageCommand } from '../../../../src/products/journal/domain/writing.js';
import { ProductCorpus } from '../../../platform/domain-kit/productCorpus.js';
import { ContractError, momentOf, viewRecords } from '../../../platform/domain-kit/vectors.js';

/** @typedef {import('../../../platform/domain-kit/vectors.js').Vector} Vector */

// The journal's scenes add the engine's device rows, claim queue and confirmed checkpoint to the kit's records.
export class JournalCorpus extends ProductCorpus {
  /** @param {Vector} vector @param {string} scope */
  reader(vector, scope) {
    const input = vector.input;
    const records = input.records;
    const ids = [...(input.ids ?? [])];
    const views = Views.ofRecords(this.book.registry, {
      drawn: viewRecords(records.drawn), stored: viewRecords(records.stored ?? records.drawn),
      confirmed: viewRecords(records.confirmed ?? records.stored ?? records.drawn),
      devices: input.devices ?? {}, firstPullComplete: input.firstPullComplete ?? true,
      actor: input.actor, isAnonymous: input.anonymous ?? false,
      commands: input.commands ?? [], checkpoint: input.checkpoint ?? { epoch: null, cleanSeq: null },
      opaqueID: () => {
        const id = ids.shift();
        if (typeof id !== 'string') throw new Fault('the journal vector has no opaque id left');
        return id;
      },
    });
    return new Reader(views, scope, momentOf(input));
  }

  /** @param {Vector} vector */
  runValue(vector) {
    const input = vector.input;
    if (input.spec || input.entity) return super.value(vector);
    try {
      switch (input.op) {
        case 'command': {
          if (!['SavePage', 'ClaimPage'].includes(input.command)) throw new ContractError(`unclaimed command ${input.command}`);
          const command = input.command === 'SavePage' ? new SavePageCommand(input.args) : new ClaimPageCommand(input.args);
          return { args: Plan.running(command).command?.args ?? null };
        }
        case 'ContentClock.valid': return { valid: ContentClock.valid(input.stamp) };
        case 'ContentClock.advance':
          try { return { stamp: ContentClock.advance(input) }; }
          catch { return { error: true }; }
        case 'EditorDraft.adopt': {
          const incoming = input.incoming === null ? null : EditorDraft.fromJSON(input.incoming);
          const current = input.current === null ? null : EditorDraft.fromJSON(input.current);
          const adopted = EditorDraft.adopt(incoming, current);
          return { current: adopted.current?.json ?? null, recovered: adopted.recovered?.json ?? null };
        }
        case 'EditorDraft.typedOver': return { typedOver: EditorDraft.fromJSON(input.draft).typedOver?.fields() ?? null };
        case 'deviceRow': {
          const row = this.book.registry.products.journal.device[input.row];
          if (!row?.value) throw new ContractError(`the journal registry declares no value of a device row ${input.row}`);
          return { admitted: checkDomain(row.value, input.value) === null };
        }
        case 'JournalWriting.editorTakesPage':
          return { takes: JournalWriting.editorTakesPage(PageDocument.fromJSON(input.document), input.unsaved) };
        case 'PendingClaim.reconcileBody': return { body: PendingClaim.reconcileBody(input.joined, input.base, input.latest) };
        case 'PendingClaim.edit': {
          const pending = PendingClaim.fromJSON(input.pending);
          pending.edit(input.document, Object.fromEntries(input.retiring.map((/** @type {string} */ name) => [name, 'retired'])));
          return { pending: pending.json };
        }
        default: throw new ContractError(`unclaimed journal value ${input.op}`);
      }
    } catch (error) {
      if (error instanceof Violation) return { violation: error.json };
      if (error instanceof DecodeError || error instanceof TypeError) return { error: true };
      throw error;
    }
  }
}

export const corpus = new JournalCorpus(JournalRules.book, JournalRules.spec);
