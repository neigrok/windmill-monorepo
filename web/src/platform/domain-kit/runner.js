// @ts-check
// §9.2 the runner: the one kit object that holds the replica port, and the kit's one impure file. It runs
// an action as one engine commit, opens and saves drafts, and binds the browser engine through
// `EngineReplica`. The commit body stays synchronous; only the transaction's completion is awaited.

import { mintId } from '../../../../packages/api-contract/sync/reference/core/derive.js';
import { recordKey } from '../../../../packages/api-contract/sync/reference/core/rows.js';
import { ActReader, ActIDSource, ActPrediction, ActDecision, scopedAct } from './acts.js';
import { IDSource, Outcome, decision, firstGone, refusalSubject } from './actions.js';
import { Draft, SaveDraft, SaveResult } from './drafts.js';
import { DecodeError, Id } from './entities.js';
import { PlanError } from './plans.js';
import { Reader, Views } from './reading.js';
import { Refused } from './refusals.js';
import { Instant, Moment } from './time.js';
import { translate, translateUndo } from './translation.js';
import { Fault, Violation, precondition } from './values.js';

let insideRun = false;

// The token only this file holds, so only the runner makes an Undo handle.
const MINTED = Symbol('an Undo handle the runner made');

// K-3: an act's Undo as the product's stack keeps it: the act the engine journals and what its Undo must find standing
// where it is asked, the checks its plans named (`Plan.undoCheckedBy`). A commit's receipt carries it and a Redo answers
// one; the runner makes no other, so no Undo is asked without its act's checks.
export class UndoHandle {
  /**
   * @param {symbol} token
   * @param {string} actId
   * @param {readonly import('./plans.js').UndoCheck[]} checks
   */
  constructor(token, actId, checks) {
    precondition(token === MINTED, 'only the runner makes an Undo handle');
    this.actId = actId;
    this.checks = Object.freeze([...checks]);
    Object.freeze(this);
  }
}

// The Undo of an act of these segments, with every check their plans name.
/**
 * @param {string} actId
 * @param {readonly { plan: import('./plans.js').Plan }[]} segments
 */
function undoOf(actId, segments) {
  return new UndoHandle(MINTED, actId, segments.flatMap(({ plan }) => plan.undoChecks));
}

/** @typedef {import('./values.js').Json} Json */
/** @typedef {import('./entities.js').RecordID} RecordID */
/** @typedef {import('./entities.js').ViewRecord} ViewRecord */
/** @typedef {import('./actions.js').CommitReceipt} CommitReceipt */
/** @typedef {import('./translation.js').Gesture} Gesture */
/**
 * What a replica hands a read or a commit body: the scope's views and reconciliation metadata,
 * all read from the same replica; a commit adds its `now`.
 * @typedef {{ drawn: Map<string, ViewRecord>, stored: Map<string, ViewRecord>, confirmed?: import('./reading.js').ConfirmedRows } & import('./reading.js').ViewMetadata} ReadViews
 * @typedef {ReadViews & { now: number }} CommitViews
 * @typedef {{ receipt: Omit<CommitReceipt, 'undo'> } | { refused: { code: string, detail: Json | null, notice: string | null } }} CommitOutcome
 */
/**
 * @typedef {{ receipt: Omit<import('./acts.js').ActReceipt, 'undo'> } | { refused: { segment: number, code: string, detail: Json | null } }} ActCommitOutcome
 */
/**
 * The binding an act was planned under, read from the engine's `activeBinding()` before the awaits that came between:
 * the engine commits the act only while it stands (engine §7.1 Ordered local acts).
 * @typedef {{ binding?: string | null }} ActGuard
 */
/**
 * A scope's views without their records, as a write reads them: what decides whether a notice still speaks.
 * @typedef {Omit<ReadViews, 'drawn' | 'stored'>} ScopeMetadata
 */
/**
 * K-3 (engine §7.3 Undo of an act): what an Undo or a Redo answers.
 * @typedef {{ kind: 'cancelled', requestId: string, inverseActId: string, changed: boolean }
 *   | { kind: 'pending', requestId: string, inverseActId: string, localChanged: boolean }
 *   | { kind: 'settled', requestId: string, inverseActId: string, changed: boolean, appliedCount: number, skippedCount: number }
 *   | { kind: 'unavailable', requestId: string | null, reason: string }} InverseResult
 */
/**
 * The replica port (D-18, ER-2): `commit` runs its synchronous body in one local transaction and
 * answers after it; a body returning no gesture writes nothing. `EngineReplica` is the browser engine's.
 * @typedef {{
 *   commit<T>(scope: string, body: (views: CommitViews) => { gesture: Gesture | null, value: T }): Promise<{ outcome: CommitOutcome | null, value: T }> | { outcome: CommitOutcome | null, value: T },
 *   commitAct<T>(prepare: (context: import('./acts.js').ActContext) => { request: import('./acts.js').ActRequest | null, value: T }, segment: (value: T, index: number, views: CommitViews) => Gesture, guard?: ActGuard): Promise<{ outcome: ActCommitOutcome | null, value: T }> | { outcome: ActCommitOutcome | null, value: T },
 *   read(scope: string): ReadViews,
 *   cancelHeld(gestureId: string): Promise<boolean> | boolean,
 *   requestInverse?(actId: string, slots?: { index: number, recipes: Json[] }[]): Promise<InverseResult> | InverseResult,
 *   readInverseResult?(requestId: string): InverseResult,
 *   releaseReversibleAct?(actId: string): Promise<boolean> | boolean,
 *   mintId(type: string, taken: Set<string>): RecordID,
 *   opaqueID?(): string,
 *   physNow(): number,
 *   dismissNotice(id: string): Promise<boolean> | boolean,
 *   dismissNotices?(scope: string, ids: string[], when: (metadata: ScopeMetadata) => boolean): Promise<boolean> | boolean,
 * }} Replica
 */

/** @param {unknown} value */
function isThenable(value) {
  return typeof value === 'object' && value !== null && 'then' in value && typeof value.then === 'function';
}

// The ids a type already holds in a view, so a mint never draws one of them.
/**
 * @param {Map<string, ViewRecord>} drawn
 * @param {string} type
 */
function takenIn(drawn, type) {
  return new Set([...drawn.values()].filter((record) => record.t === type && typeof record.id === 'string').map((record) => /** @type {string} */ (record.id)));
}

export class ActionRunner {
  /**
   * @param {Replica} replica
   * @param {import('../../../../packages/api-contract/sync/reference/core/registry.js').Registry} registry
   * @param {import('./time.js').Zone} zone
   */
  constructor(replica, registry, zone) {
    this.replica = replica;
    this.registry = registry;
    this.zone = zone;
  }

  /**
   * @template L, T, R
   * @param {import('./actions.js').Decider<L, T, R>} action
   * @returns {Promise<import('./actions.js').Outcome<T, R>>}
   */
  async run(action) {
    if (action.reversible !== true) return this.perform(action);
    const outcome = await this.runAct(scopedAct(action));
    if (outcome.kind !== 'committed') return outcome;
    const { gestureId, segments: [segment], retired, superseded, releaseAt, undo } = outcome.receipt;
    precondition(segment !== undefined, 'a reversible action commits one segment');
    return Outcome.committed(outcome.result, { gestureId, localIds: segment.localIds, retired, ...(superseded.length ? { superseded } : {}), releaseAt, undo });
  }

  // `guard.binding`, when given, commits the act only while the binding it was planned under stands; otherwise the
  // engine's `ReplicaChanged` rejects the run and nothing is written.
  /**
   * @template L, T, R
   * @param {import('./acts.js').ActAction<L, T, R>} action
   * @param {ActGuard} [guard]
   * @returns {Promise<import('./acts.js').ActOutcome<T, R>>}
   */
  async runAct(action, guard = {}) {
    precondition(!insideRun, 'a run cannot enter inside a run');
    /** @typedef {{ done: import('./acts.js').ActOutcome<T, R> } | { writing: { plan: import('./acts.js').ActPlan, result: T } }} Step */
    try {
      const committed = await this.replica.commitAct(/** @returns {{ request: import('./acts.js').ActRequest | null, value: Step }} */ (context) => {
        insideRun = true;
        try {
          const decided = this.decideAct(action, context, new Moment(new Instant(context.now), this.zone));
          if (decided.kind === 'refuse') return { request: null, value: { done: { kind: 'refused', refusal: decided.refusal } } };
          if (decided.kind === 'unchanged') return { request: null, value: { done: { kind: 'unchanged', result: decided.result } } };
          return { request: this.actRequest(decided.plan.segments), value: { writing: decided } };
        } finally { insideRun = false; }
      }, (value, index, input) => {
        precondition('writing' in value, 'an act segment requires a plan');
        const scoped = value.writing.plan.segments[index];
        precondition(scoped !== undefined, 'the act segment index is in its plan');
        return this.segmentOf(scoped.scope, scoped.plan, input);
      }, guard);
      const { outcome, value } = committed;
      if ('done' in value) return value.done;
      if (outcome === null) return { kind: 'unchanged', result: value.writing.result };
      if ('receipt' in outcome) {
        const receipt = { ...outcome.receipt, undo: undoOf(outcome.receipt.gestureId, value.writing.plan.segments) };
        return { kind: 'committed', result: value.writing.result, receipt };
      }
      const { segment, code, detail } = outcome.refused;
      const scoped = value.writing.plan.segments[segment];
      precondition(scoped !== undefined, 'the refused segment index is in its plan');
      return { kind: 'refused', refusal: this.refusalOf(action, this.refusedBy(scoped.plan, code, detail)) };
    } catch (error) {
      if (error instanceof ActPrediction) return { kind: 'refused', refusal: this.refusalOf(action, error.refusal) };
      if (error instanceof Error && 'kind' in error && error.kind === 'malformed') throw new Fault(`a malformed act is a programming fault: ${error.message}`);
      throw error;
    }
  }

  // §9.7: several acts as one. Each part loads through the segments of the parts before it, which the engine stages
  // on the act's tentative copy, and then decides. A refusal of any part, a failed check, a gone record or a segment
  // the engine refuses refuses the whole act before anything is written. The parts' segments then commit as one act:
  // one gesture id, one hold (held when any part's plan holds) and one Undo carrying every part's recipes. `guard` is
  // `runAct`'s.
  /**
   * @param {import('./acts.js').ActAction<any, any, any>[]} parts
   * @param {ActGuard} [guard]
   * @returns {Promise<import('./acts.js').ComposedOutcome>}
   */
  async runComposed(parts, guard = {}) {
    precondition(!insideRun, 'a run cannot enter inside a run');
    precondition(parts.length > 0, 'a composed act has parts');
    /** @typedef {{ part: number, scope: string, plan: import('./plans.js').Plan }} PartSegment */
    /** @typedef {{ done: import('./acts.js').ComposedOutcome } | { writing: { segments: PartSegment[], results: unknown[] } }} Step */
    const refused = (/** @type {number} */ part, /** @type {import('./refusals.js').Refused} */ refusal) => {
      const action = parts[part];
      precondition(action !== undefined, 'the refusing part is one of the act\'s');
      return { kind: /** @type {const} */ ('refused'), part, refusal: this.refusalOf(action, refusal) };
    };
    try {
      const committed = await this.replica.commitAct(/** @returns {{ request: import('./acts.js').ActRequest | null, value: Step }} */ (context) => {
        insideRun = true;
        try {
          const moment = new Moment(new Instant(context.now), this.zone);
          /** @type {unknown[]} */
          const results = [];
          /** @type {PartSegment[]} */
          const segments = [];
          for (const [part, action] of parts.entries()) {
            if (part > 0) context.beginPart();
            const decided = this.decideAct(action, context, moment);
            if (decided.kind === 'refuse') return { request: null, value: { done: { kind: 'refused', part, refusal: decided.refusal } } };
            results.push(decided.result);
            if (decided.kind === 'unchanged') continue;
            for (const { scope, plan } of decided.plan.segments) {
              let staged;
              try { staged = context.stage(scope, (input) => this.segmentOf(scope, plan, input)); }
              catch (error) {
                if (error instanceof ActPrediction) return { request: null, value: { done: refused(part, error.refusal) } };
                throw error;
              }
              if (staged !== null) return { request: null, value: { done: refused(part, this.refusedBy(plan, staged.code, staged.detail)) } };
              segments.push({ part, scope, plan });
            }
          }
          if (segments.length === 0) return { request: null, value: { done: { kind: 'unchanged', results } } };
          return { request: this.actRequest(segments), value: { writing: { segments, results } } };
        } finally { insideRun = false; }
      }, (value, index, input) => {
        precondition('writing' in value, 'an act segment requires a plan');
        const segment = value.writing.segments[index];
        precondition(segment !== undefined, 'the act segment index is in its plan');
        try { return this.segmentOf(segment.scope, segment.plan, input); }
        catch (error) {
          if (error instanceof ActPrediction) throw new ActPrediction(error.refusal, segment.part);
          throw error;
        }
      }, guard);
      const { outcome, value } = committed;
      if ('done' in value) return value.done;
      if (outcome === null) return { kind: 'unchanged', results: value.writing.results };
      if ('receipt' in outcome) {
        const receipt = { ...outcome.receipt, undo: undoOf(outcome.receipt.gestureId, value.writing.segments) };
        return { kind: 'committed', results: value.writing.results, receipt };
      }
      const { segment, code, detail } = outcome.refused;
      const refusedSegment = value.writing.segments[segment];
      precondition(refusedSegment !== undefined, 'the refused segment index is in its plan');
      return refused(refusedSegment.part, this.refusedBy(refusedSegment.plan, code, detail));
    } catch (error) {
      if (error instanceof ActPrediction) return refused(error.part, error.refusal);
      if (error instanceof Error && 'kind' in error && error.kind === 'malformed') throw new Fault(`a malformed act is a programming fault: ${error.message}`);
      throw error;
    }
  }

  // An act's load through its reader and its decision, a failed check refusing it.
  /**
   * @template L, T, R
   * @param {import('./acts.js').ActAction<L, T, R>} action
   * @param {import('./acts.js').ActContext} context
   * @param {Moment} moment
   * @returns {import('./acts.js').ActDecision<T, R>}
   */
  decideAct(action, context, moment) {
    const reader = new ActReader(context, this.registry, moment);
    let loaded;
    try { loaded = action.load(reader); precondition(!isThenable(loaded), 'an act loads synchronously'); }
    finally { reader.end(); }
    let decided;
    try { decided = action.decide(loaded, new ActIDSource(context)); }
    catch (error) {
      if (!(error instanceof Violation)) throw error;
      decided = ActDecision.refuse(action.refusals.ofViolation(error));
    }
    precondition(!isThenable(decided), 'an act decides synchronously');
    return decided;
  }

  // The engine's request for an act's segments: their scopes in order, one hold when any plan holds, each opted
  // segment's Undo recipes by its index, and the device rows the act's Undo takes back.
  /** @param {readonly { scope: string, plan: import('./plans.js').Plan }[]} segments */
  actRequest(segments) {
    const opted = segments.flatMap(({ scope, plan }, index) => {
      const recipes = translateUndo(plan, scope);
      return recipes === null ? [] : [{ index, recipes }];
    });
    const local = [...new Set(segments.flatMap(({ plan }) => plan.deviceWrites.filter((write) => write.reversible).map((write) => write.key)))];
    if (local.length > 0 && opted.length === 0) throw new PlanError(12, 'a reversible device row needs its act to opt into Undo');
    return { scopes: segments.map((item) => item.scope), hold: segments.some((item) => item.plan.isHeld),
      ...(opted.length ? { undo: { version: /** @type {const} */ (1), segments: opted, ...(local.length ? { local } : {}) } } : {}) };
  }

  // One segment's gesture over the views through the act's earlier segments, a gone record refusing it.
  /**
   * @param {string} scope
   * @param {import('./plans.js').Plan} plan
   * @param {CommitViews} input
   */
  segmentOf(scope, plan, input) {
    insideRun = true;
    try {
      const gone = firstGone(plan, this.viewsOf(scope, input), scope, this.registry);
      if (gone) throw new ActPrediction(gone);
      return translate(plan, scope, this.registry);
    } finally { insideRun = false; }
  }

  // An engine refusal of a plan's segment, as the kit names it.
  /**
   * @param {import('./plans.js').Plan} plan
   * @param {string} code
   * @param {Json | null} detail
   */
  refusedBy(plan, code, detail) {
    insideRun = true;
    try { return new Refused(code, refusalSubject(plan, code, detail, this.registry), detail, 'predicted'); }
    finally { insideRun = false; }
  }

  // A refusal in the words of the act that met it.
  /**
   * @template R
   * @param {{ refusals: import('./refusals.js').Refusals<R> }} action
   * @param {import('./refusals.js').Refused} refusal
   */
  refusalOf(action, refusal) {
    insideRun = true;
    try { return action.refusals.ofRefused(refusal); }
    finally { insideRun = false; }
  }

  // Steps 2–7 of §9.2: one commit whose body loads, decides, checks for gone records and translates.
  /**
   * @template L, T, R
   * @param {import('./actions.js').Decider<L, T, R>} decider
   * @returns {Promise<import('./actions.js').Outcome<T, R>>}
   */
  async perform(decider) {
    precondition(!insideRun, 'a run cannot enter inside a run');
    const scope = decider.scope;
    /** @typedef {{ done: import('./actions.js').Outcome<T, R> } | { writing: { plan: import('./plans.js').Plan, result: T } }} Step */
    /** @type {{ outcome: CommitOutcome | null, value: Step }} */
    let committed;
    try {
      committed = await this.replica.commit(scope, /** @returns {{ gesture: Gesture | null, value: Step }} */ (input) => {
        insideRun = true;
        try {
          const views = this.viewsOf(scope, input);
          const reader = new Reader(views, scope, new Moment(new Instant(input.now), this.zone));
          const loaded = decider.load(reader);
          precondition(!isThenable(loaded), 'a decider loads synchronously');
          const decided = decision(decider, loaded, new IDSource(views));
          precondition(!isThenable(decided), 'a decider decides synchronously');
          if (decided.kind === 'refuse') return { gesture: null, value: { done: Outcome.refused(decided.refusal) } };
          if (decided.kind === 'unchanged') return { gesture: null, value: { done: Outcome.unchanged(decided.result) } };
          if (decided.plan.undo !== null) throw new PlanError(10, 'only a reversible action opts its plan into Undo');
          const gone = firstGone(decided.plan, views, scope, this.registry);
          if (gone) return { gesture: null, value: { done: Outcome.refused(decider.refusals.ofRefused(gone)) } };
          return { gesture: translate(decided.plan, scope, this.registry), value: { writing: { plan: decided.plan, result: decided.result } } };
        } finally { insideRun = false; }
      });
    } catch (error) {
      if (error instanceof Error && 'kind' in error && error.kind === 'malformed') throw new Fault(`a malformed commit is a programming fault: ${error.message}`);
      throw error;
    }
    const { outcome, value } = committed;
    if ('done' in value) return value.done;
    const { plan, result } = value.writing;
    precondition(outcome !== null, 'the engine answered a gesture without an outcome');
    if ('refused' in outcome) {
      const { code, detail, notice } = outcome.refused;
      if (notice !== null) await this.replica.dismissNotice(notice);
      insideRun = true;
      try { return Outcome.refused(decider.refusals.ofRefused(new Refused(code, refusalSubject(plan, code, detail, this.registry), detail, 'predicted'))); }
      finally { insideRun = false; }
    }
    const { receipt } = outcome;
    const wroteNothing = receipt.localIds.length === 0 && receipt.retired.length === 0
      && (receipt.superseded?.length ?? 0) === 0 && plan.deviceWrites.length === 0;
    return wroteNothing ? Outcome.unchanged(result) : Outcome.committed(result, { ...receipt, undo: undoOf(receipt.gestureId, []) });
  }

  /**
   * @param {string} scope
   * @param {ReadViews} input
   */
  viewsOf(scope, input) {
    const opaqueID = input.opaqueID ?? this.replica.opaqueID?.bind(this.replica);
    return new Views(this.registry, { ...input, ...(opaqueID ? { opaqueID } : {}),
      mintId: (type) => this.replica.mintId(type, takenIn(input.drawn, type)) });
  }

  // A derived read outside any commit, over the replica's current views.
  /**
   * @template T
   * @param {string} scope
   * @param {(read: Reader) => T} body
   */
  read(scope, body) {
    return body(new Reader(this.viewsOf(scope, this.replica.read(scope)), scope, this.moment()));
  }

  // §7.3: cancels a gesture while every entry of it is still held; true iff it did.
  /** @param {string} gestureId */
  async cancelHeld(gestureId) {
    return this.replica.cancelHeld(gestureId);
  }

  // D-17: the notices `ids` names dismissed in one write, while `when` holds over the scope's metadata as that write reads
  // it, so the rule that keeps a notice speaking is read where it is acted on; true iff any was dismissed.
  /**
   * @param {string} scope
   * @param {string[]} ids
   * @param {(metadata: ScopeMetadata) => boolean} when
   */
  async dismissNotices(scope, ids, when) {
    return this.port('dismissNotices')(scope, ids, when);
  }

  // K-3 (engine §7.3 Undo of an act): the inverse of an act opted into Undo, by the handle its receipt carries. Each check
  // its act named is read first, and one that refuses what stands writes nothing and answers unavailable (`refused`). A
  // wholly held act is cancelled in place; otherwise the inverse is reserved at once and settles as its sources do.
  /**
   * @param {UndoHandle} act
   * @returns {Promise<InverseResult>}
   */
  async undo(act) {
    precondition(act instanceof UndoHandle, 'an Undo takes the handle its act\'s receipt carries');
    for (const undoCheck of act.checks) {
      try {
        this.read(undoCheck.scope, (read) => undoCheck.check(read));
      } catch (error) {
        if (error instanceof Violation) return { kind: 'unavailable', requestId: null, reason: 'refused' };
        throw error;
      }
    }
    return this.port('requestInverse')(act.actId);
  }

  // The inverse of the Undo `requestId` of `act`, restoring only what it applied, or what `productSlots` (by source
  // ordinal, with the scope each source wrote) name instead, as a product's Redo of a terminal creation does, each slot's
  // plan writing its device rows in place of those the act's Undo took back. It answers the Redo's result and the Undo of
  // the act the Redo wrote, checked as `act`'s was; none where the Redo is unavailable.
  /**
   * @param {string} requestId
   * @param {UndoHandle} act
   * @param {{ index: number, scope: string, plan: import('./plans.js').Plan }[]} [productSlots]
   * @returns {Promise<{ result: InverseResult, undo: UndoHandle | null }>}
   */
  async redo(requestId, act, productSlots) {
    precondition(act instanceof UndoHandle, 'a Redo takes the handle of the act its Undo took back');
    const undone = this.inverseResult(requestId);
    if (undone.kind === 'unavailable') return { result: undone, undo: null };
    const slots = productSlots?.map(({ index, scope, plan }) => ({ index, recipes: translateUndo(plan, scope) ?? [],
      ...(plan.deviceWrites.length ? { local: Object.fromEntries(plan.deviceWrites.map((write) => [write.key, write.value])) } : {}) }));
    const result = await this.port('requestInverse')(undone.inverseActId, slots);
    return { result, undo: result.kind === 'unavailable' ? null : new UndoHandle(MINTED, result.inverseActId, act.checks) };
  }

  /**
   * @param {string} requestId
   * @returns {InverseResult}
   */
  inverseResult(requestId) {
    return this.port('readInverseResult')(requestId);
  }

  // The product's stack no longer needs the act: its journal record and values go.
  /** @param {string} actId */
  async release(actId) {
    return this.port('releaseReversibleAct')(actId);
  }

  /**
   * @template {'requestInverse' | 'readInverseResult' | 'releaseReversibleAct' | 'dismissNotices'} K
   * @param {K} name
   * @returns {NonNullable<Replica[K]>}
   */
  port(name) {
    const method = this.replica[name];
    precondition(typeof method === 'function', `the replica port has no ${name}`);
    return /** @type {any} */ (method).bind(this.replica);
  }

  /**
   * @template E
   * @param {import('./entities.js').EntityType<E>} type
   * @param {string | null} [scope]
   */
  mint(type, scope = type.scope) {
    const actual = type.boundScope(scope);
    return this.read(actual, (read) => {
      read.repository(type);
      return new Id(this.replica.mintId(type.type, takenIn(read.views.drawn, type.type)), type);
    });
  }

  moment() {
    return new Moment(new Instant(this.replica.physNow()), this.zone);
  }

  // §10.1: the draft of a record the person sees, or null.
  /**
   * @template {import('./entities.js').Writable<any>} E
   * @param {import('./entities.js').EntityType<E>} type
   * @param {import('./entities.js').Id<E>} id
   * @param {string | null} [scope]
   */
  open(type, id, scope = type.scope) {
    const actual = type.boundScope(scope);
    const found = this.read(actual, (read) => read.repository(type).find(id, 'drawn'));
    return found === null ? null : Draft.opening(found, actual);
  }

  // A keyed or singleton record's draft, or a new draft of its blank.
  /**
   * @template {import('./entities.js').Writable<any>} E
   * @param {import('./entities.js').EntityType<E>} type
   * @param {import('./entities.js').Id<E>} id
   * @param {E} blank
   * @param {string | null} [scope]
   */
  openOrNew(type, id, blank, scope = type.scope) {
    const actual = type.boundScope(scope);
    precondition(blank.id.equals(id), 'the blank must name the opened record');
    const identity = this.registry.type(type.type)?.identity;
    precondition(identity === 'keyed' || identity === 'singleton', 'open with a blank requires a keyed or singleton type');
    return this.open(type, id, actual) ?? Draft.new(blank, null, actual);
  }

  // The draft's one door (INV-14): its save as one commit, answering the result and the draft after it. A type
  // that saves reversibly saves through the act path, so the receipt's gesture id is the act an Undo names.
  /**
   * @template {import('./entities.js').Writable<any>} E
   * @template R
   * @param {Draft<E>} draft
   * @param {import('./refusals.js').Refusals<R>} refusals
   * @param {string} [scope]
   * @returns {Promise<{ result: import('./drafts.js').SaveResult<R>, draft: Draft<E> }>}
   */
  async save(draft, refusals, scope = draft.scope) {
    const save = SaveDraft.ofDraft(draft, refusals, scope);
    /** @type {import('./actions.js').Outcome<import('./drafts.js').Saved, R>} */
    let outcome;
    try {
      outcome = await this.run(save);
    } catch (error) {
      if (error instanceof Fault || error instanceof PlanError || error instanceof DecodeError) throw error;
      return { result: SaveResult.failed(error), draft };
    }
    if (outcome.kind === 'refused') return { result: SaveResult.refused(outcome.refusal), draft };
    const after = draft.take(outcome.result);
    return { result: SaveResult.saved(outcome.kind === 'committed' ? outcome.receipt : null), draft: after };
  }
}

// The port over the browser engine (`platform/sync/engine.js`): the kit's gesture becomes the engine's
// `{changes, opts}`, the engine's outcome the kit's receipt, and a `too-large` refusal names the notice
// the commit wrote so the runner can dismiss it.
export class EngineReplica {
  /** @param {any} engine a started `BrowserSyncEngine` */
  constructor(engine) {
    this.engine = engine;
  }

  /**
   * @template T
   * @param {string} scope
   * @param {(views: CommitViews) => { gesture: Gesture | null, value: T }} body
   * @returns {Promise<{ outcome: CommitOutcome | null, value: T }>}
   */
  async commit(scope, body) {
    const gestureId = this.engine.newGestureId();
    const { outcome, value } = await this.engine.commit(scope, (/** @type {CommitViews} */ views) => {
      const decided = body(views);
      if (decided.gesture === null) return { gesture: null, value: decided.value };
      const { changes, atomic, hold, guards, retire, cmd, predict, scopedPredict, local, supersede } = decided.gesture;
      const opts = { gestureId, atomic, hold, guard: guards, retire, predict, ...(scopedPredict ? { scopedPredict } : {}),
        ...(supersede?.length ? { supersede } : {}), local: Object.fromEntries(local.map((write) => [write.key, write.value])) };
      return { gesture: { changes, opts: cmd === null ? opts : { ...opts, cmd } }, value: decided.value };
    });
    if (outcome === null) return { outcome: null, value };
    if (outcome.refused !== undefined) {
      const notice = outcome.refused === 'too-large' ? `notice:${gestureId}/0` : null;
      return { outcome: { refused: { code: outcome.refused, detail: outcome.detail ?? null, notice } }, value };
    }
    const entry = outcome.localIds.length ? this.engine.device.activeReplica.entry(outcome.localIds[0]) : undefined;
    const releaseAt = entry?.state === 'held' ? entry.releaseAt : null;
    return { outcome: { receipt: { gestureId, localIds: outcome.localIds, retired: outcome.retired,
      ...(outcome.superseded?.length ? { superseded: outcome.superseded } : {}), releaseAt } }, value };
  }

  /**
   * @template T
   * @param {(context: import('./acts.js').ActContext) => { request: import('./acts.js').ActRequest | null, value: T }} prepare
   * @param {(value: T, index: number, views: CommitViews) => Gesture} segment
   * @param {ActGuard} [guard]
   * @returns {Promise<{ outcome: ActCommitOutcome | null, value: T }>}
   */
  async commitAct(prepare, segment, guard = {}) {
    const engineGesture = (/** @type {Gesture} */ { changes, atomic, hold, guards, retire, cmd, predict, scopedPredict, local, supersede }) => {
      const opts = { atomic, hold, guard: guards, retire, predict, ...(scopedPredict ? { scopedPredict } : {}),
        ...(supersede?.length ? { supersede } : {}), local: Object.fromEntries(local.map((write) => [write.key, write.value])) };
      return { changes, opts: cmd === null ? opts : { ...opts, cmd } };
    };
    const { outcome, value } = await this.engine.commitAct((/** @type {any} */ context) => prepare({ ...context,
      stage: (/** @type {string} */ scope, /** @type {(views: CommitViews) => Gesture} */ body) => {
        const refused = context.stage(scope, (/** @type {CommitViews} */ input) => engineGesture(body(input)));
        return refused === null ? null : { code: refused.refused, detail: refused.detail ?? null };
      } }), (/** @type {T} */ value, /** @type {number} */ index, /** @type {CommitViews} */ input) => engineGesture(segment(value, index, input)), guard);
    if (outcome === null) return { outcome: null, value };
    if (outcome.refused !== undefined) return { outcome: { refused: { segment: outcome.segment, code: outcome.refused, detail: outcome.detail ?? null } }, value };
    return { outcome: { receipt: outcome }, value };
  }

  // The scope's views as its observation folds them now, through a hold let go at once, so a read keeps no scope
  // observed that the app does not. A snapshot without its stored rows breaks engine §7.8 and faults.
  /**
   * @param {string} scope
   * @returns {ReadViews}
   */
  read(scope) {
    const hold = this.engine.observe(scope);
    try {
      const snapshot = hold.getSnapshot();
      precondition(snapshot.loaded === true, 'the engine published a scope without its stored rows');
      const keyed = (/** @type {ViewRecord[]} */ records) => new Map(records.map((record) => [recordKey(record.t, record.id), record]));
      return {
        drawn: keyed(snapshot.drawn),
        stored: keyed(snapshot.stored),
        ...this.engine.readMetadata(scope),
      };
    } finally {
      hold.release();
    }
  }

  /** @param {string} gestureId */
  cancelHeld(gestureId) {
    return this.engine.undo(gestureId);
  }

  /**
   * @param {string} actId
   * @param {{ index: number, recipes: Json[] }[]} [slots]
   */
  requestInverse(actId, slots) {
    return this.engine.requestInverse(actId, slots);
  }

  /** @param {string} requestId */
  readInverseResult(requestId) {
    return this.engine.readInverseResult(requestId);
  }

  /** @param {string} actId */
  releaseReversibleAct(actId) {
    return this.engine.releaseReversibleAct(actId);
  }

  // D-8: a CSPRNG id by the type's mint, drawn again while a drawn record holds it.
  /**
   * @param {string} type
   * @param {Set<string>} taken
   * @returns {RecordID}
   */
  mintId(type, taken) {
    const definition = this.engine.registry.type(type);
    precondition(definition?.mint !== undefined, `${type} mints no ids`);
    let id = mintId(definition, this.engine.draw);
    while (taken.has(id)) id = mintId(definition, this.engine.draw);
    return id;
  }

  opaqueID() {
    return this.engine.newGestureId();
  }

  // The commit's own clock: the device clock corrected by the server offset (engine §10.4).
  physNow() {
    return this.engine.now() + this.engine.device.activeReplica.meta.serverOffsetMs;
  }

  /** @param {string} id */
  dismissNotice(id) {
    return this.engine.dismissNotice(id);
  }

  // D-17 in one write: `when` is asked of the scope's metadata as that write reads it, and while it holds, every notice of
  // `ids` the replica holds is dismissed; true iff any was. One the replica does not hold is left alone.
  /**
   * @param {string} scope
   * @param {string[]} ids
   * @param {(metadata: ScopeMetadata) => boolean} when
   * @returns {Promise<boolean>}
   */
  dismissNotices(scope, ids, when) {
    return this.engine.write(null, (/** @type {any} */ device) => {
      const replica = device.activeReplica;
      if (!when(this.engine.readMetadata(scope, replica))) return false;
      const dismissed = replica.notices.filter((/** @type {{ id: string }} */ notice) => ids.includes(notice.id));
      for (const notice of dismissed) notice.dismissed = true;
      return dismissed.length > 0;
    }, [scope]);
  }
}
