// @ts-check

import { Decision } from '../../../platform/domain-kit/actions.js';
import { sameJson } from '../../../platform/domain-kit/core/jcs.js';
import { Id } from '../../../platform/domain-kit/entities.js';
import { Plan, Prediction } from '../../../platform/domain-kit/plans.js';
import { Refused } from '../../../platform/domain-kit/refusals.js';
import { Remove } from '../../../platform/domain-kit/standardActions.js';
import { Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation, precondition } from '../../../platform/domain-kit/values.js';
import { Catalogue } from './catalogue.js';
import { CommandSpecs, GymRefusals } from './gymRules.js';
import { PlanSnapshot, Routine } from './routines.js';
import { Session, SessionRules, SessionValue, SetRules, TrainingSet, TrainingSetValue } from './training.js';

/** @typedef {import('../../../platform/domain-kit/values.js').Json} Json */
/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {import('../../../platform/domain-kit/time.js').Instant} Instant */
/** @typedef {import('./catalogue.js').ExerciseValue} ExerciseValue */
/** @typedef {import('./routines.js').RoutineValue} RoutineValue */
/** @typedef {import('../../../platform/domain-kit/actions.js').IDSource} IDSource */
/** @typedef {import('./gymRules.js').GymRefusal} GymRefusal */

export const MAX_SESSION_SETS = 200;

export class TrainingState {
  /** @param {Reader} read */
  constructor(read) {
    this.drawn = Object.freeze(read.repository(Session).all('drawn'));
    this.stored = Object.freeze(read.repository(Session).all('stored'));
    this.sets = Object.freeze(read.repository(TrainingSet).all('stored'));
    this.drawnSets = Object.freeze(read.repository(TrainingSet).all('drawn'));
    this.catalogue = new Catalogue(read, 'stored');
    this.moment = read.moment;
    Object.freeze(this);
  }

  /** @param {Id<SessionValue>} id */
  session(id) { return this.stored.find((session) => session.id.equals(id)) ?? this.drawn.find((session) => session.id.equals(id)) ?? null; }
}

// A decider through which a person enters loads now. It decides as the log decides a replay of the same facts, then
// holds the loads the person entered to their movements' floors. `recorded` is that replay, for facts already recorded,
// on this phone signed out or by an older build: the action's checks, the load bound and its write, never the floor. The
// recorded decider's other members, such as an import's own checks, are the action's too. `entered` names each set the
// write enters, at its path, beside the log state that recorded what it held.
/**
 * @template L, T
 * @template {import('../../../platform/domain-kit/actions.js').Decider<L, T, GymRefusal>} D
 * @param {D} action
 * @param {(loaded: L) => { state: TrainingState, sets: ReadonlyArray<readonly [TrainingSetValue, Path]> }} entered
 */
function EntersLoads(action, entered) {
  /** @param {D} decider @param {(set: TrainingSetValue, state: TrainingState, path: Path) => void} rule */
  const holding = (decider, rule) => Object.freeze({
    ...decider,
    /** @param {L} loaded @param {IDSource} ids */
    decide(loaded, ids) {
      const decision = decider.decide(loaded, ids);
      if (decision.kind !== 'write') return decision;
      const { state, sets } = entered(loaded);
      for (const [set, path] of sets) rule(set, state, path);
      return decision;
    },
  });
  const recorded = holding(action, (set, state, path) => SetRules.bounded(set, state.sets, path));
  return Object.freeze({ ...holding(recorded, (set, state, path) => SetRules.floored(set, state.sets, state.catalogue, path)), recorded });
}

// A client's start never joins another device's open workout: the account refuses it `session-open` (engine A.2 `gym.start`).
/** @param {Id<SessionValue>} id @param {Id<RoutineValue> | null} routineId @param {Instant} startedAt */
export function startSessionCommand(id, routineId, startedAt) {
  return { name: 'gym.start', args: { id: id.json, startedAt: startedAt.ms, joinOpenSession: false,
    ...(routineId === null ? {} : { routineId: routineId.json }) }, specs: [] };
}

// One open workout per account: a start beside a workout the account will hold open is refused here, open by the stale
// rule over the stored sets since a held delete is not yet sent; a start that loses a race with another device's is
// refused `session-open` by the account, its sets folded into that notice.
/** @param {{ id: Id<SessionValue>, routineId?: Id<RoutineValue> | null, startedAt?: Instant | null }} input */
export function StartSession({ id, routineId = null, startedAt = null }) {
  return Object.freeze({
    scope: Session.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) {
      return { state: new TrainingState(read), routine: routineId === null ? null : read.repository(Routine).find(routineId, 'drawn'),
        prior: read.repository(Session).record(id.record, 'stored') !== undefined };
    },
    /** @param {{ state: TrainingState, routine: RoutineValue | null, prior: boolean }} loaded */
    decide({ state, routine, prior }) {
      if (prior) return Decision.unchanged(id);
      if (state.drawn.some((session) => SessionRules.drawn(session, state.sets, state.moment.now).isOpen)) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('session-open', id.ref, null, 'predicted')));
      }
      const at = startedAt ?? state.moment.now;
      SessionRules.instant(at, 'session.startedAt', new Path('startedAt'));
      const predicted = new SessionValue(id, at, null, null, routine?.id ?? null, routine?.id ?? null,
        routine === null ? null : PlanSnapshot.fromRoutine(routine));
      return Decision.write(Plan.running(startSessionCommand(id, routineId, at), [Prediction.create(id, predicted.fields())]), id);
    },
  });
}

/** @param {{ id: Id<SessionValue>, finishedAt?: Instant | null }} input */
export function FinishSession({ id, finishedAt = null }) {
  return Object.freeze({
    scope: Session.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) { return new TrainingState(read); },
    /** @param {TrainingState} loaded */
    decide(loaded) {
      const session = loaded.session(id);
      if (session === null || !loaded.drawn.some((drawn) => drawn.id.equals(id))) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('unknown-record', id.ref, null, 'predicted')));
      }
      const lastActivity = SessionRules.lastActivity(session, loaded.sets);
      const at = finishedAt ?? (loaded.moment.now.ms < lastActivity.ms ? lastActivity : loaded.moment.now);
      if (!SessionRules.canFinishAt(session, loaded.sets, at)) return Decision.refuse(GymRefusals.ofRefused(new Refused('bad-instant', id.ref, null, 'predicted')));
      const finished = SessionRules.finish(session, loaded.sets, at);
      if (sameJson(finished.fields(), session.fields())) return Decision.unchanged(null);
      precondition(finished.finishedAt !== null, 'a finished session has a finish instant');
      const command = { name: 'gym.finish', args: { sessionId: id.json, finishedAt: at.ms }, specs: [] };
      return Decision.write(Plan.running(command, [Prediction.update(id, { finishedAt: finished.finishedAt.ms, closedBy: 'finish' })]), null);
    },
  });
}

/** @param {TrainingSetValue} value */
export function AppendSet(value) {
  const action = Object.freeze({
    scope: TrainingSet.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) { return new TrainingState(read); },
    /** @param {TrainingState} loaded */
    decide(loaded) {
      const valid = new Valid(value, loaded.moment);
      const session = loaded.session(value.sessionId);
      if (session === null || !loaded.drawn.some((drawn) => drawn.id.equals(value.sessionId))) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('unknown-record', value.sessionId.ref, null, 'predicted')));
      }
      const refused = AppendSet.refusal(valid, session, loaded);
      if (refused !== null) return Decision.refuse(refused);
      const plan = new Plan();
      plan.create(valid);
      return Decision.write(plan, value.id);
    },
  });
  return EntersLoads(action, /** @param {TrainingState} state */ (state) => ({ state, sets: [[value, new Path('weightKg')]] }));
}

// The phone's checks before a set joins a session: the session still takes a set at that time, the catalogue knows its
// movement, its identity is fresh and a number is left for it. `planned` are the sets the same plan appends before it. A
// recorded set's load stands as recorded.
/**
 * @param {Valid<TrainingSetValue>} valid @param {SessionValue} session @param {TrainingState} state
 * @param {readonly TrainingSetValue[]} [planned]
 * @returns {GymRefusal | null}
 */
AppendSet.refusal = (valid, session, state, planned = []) => {
  const value = valid.value;
  if (!SessionRules.lateSetLands(session, value.completedAt)) return GymRefusals.ofRefused(new Refused('session-finished', value.id.ref, null, 'predicted'));
  if (state.catalogue.find(value.exerciseId) === null) return GymRefusals.ofRefused(new Refused('unknown-exercise', value.id.ref, null, 'predicted'));
  if ([...state.sets, ...planned].some((set) => set.id.equals(value.id))) return GymRefusals.ofRefused(new Refused('id-taken', value.id.ref, null, 'predicted'));
  const numbered = planned.filter((set) => set.sessionId.equals(value.sessionId) && set.exerciseId.equals(value.exerciseId)).length;
  const next = SetRules.nextNumber(state.sets, value.sessionId, value.exerciseId);
  if (next === null || next + numbered > SetRules.maxNumber) {
    throw new Violation('set.setNumber', new Path('setNumber'), { kind: 'above', max: SetRules.maxNumber });
  }
  return null;
};

/** @param {TrainingSetValue} value @param {TrainingSetValue | null} original */
export function CorrectSet(value, original = null) {
  const action = Object.freeze({
    scope: TrainingSet.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) { return new TrainingState(read); },
    /** @param {TrainingState} loaded */
    decide(loaded) {
      const old = loaded.sets.find((set) => set.id.equals(value.id));
      if (old === undefined || !loaded.drawnSets.some((drawn) => drawn.id.equals(value.id))) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('unknown-record', value.id.ref, null, 'predicted')));
      }
      /** @type {Array<'weightKg' | 'reps' | 'note'>} */
      const fields = ['weightKg', 'reps', 'note'];
      let correction = value;
      if (original !== null) {
        if (!original.id.equals(value.id) || !original.sessionId.equals(value.sessionId) || !original.exerciseId.equals(value.exerciseId)
          || original.completedAt.ms !== value.completedAt.ms || original.setNumber !== value.setNumber) {
          throw new Violation('set.identity', new Path('id'), { kind: 'custom', custom: 'immutable' });
        }
        if (!old.sessionId.equals(original.sessionId) || !old.exerciseId.equals(original.exerciseId)
          || fields.some((field) => old.fields()[field] !== original.fields()[field])) {
          return Decision.refuse(GymRefusals.ofRefused(new Refused('stale', value.id.ref, null, 'predicted')));
        }
        correction = new TrainingSetValue(old.id, old.sessionId, old.exerciseId, value.weightKg, value.reps,
          old.completedAt, value.note, old.setNumber);
      }
      if (!old.sessionId.equals(correction.sessionId) || !old.exerciseId.equals(correction.exerciseId)
        || old.completedAt.ms !== correction.completedAt.ms || old.setNumber !== correction.setNumber) {
        throw new Violation('set.identity', new Path('id'), { kind: 'custom', custom: 'immutable' });
      }
      const valid = new Valid(correction, loaded.moment, fields);
      const changed = fields.filter((field) => valid.value.fields()[field] !== old.fields()[field]);
      if (changed.length === 0) return Decision.unchanged(null);
      const plan = new Plan();
      plan.update(valid, { fields: changed });
      return Decision.write(plan, null);
    },
  });
  return EntersLoads(action, /** @param {TrainingState} state */ (state) => ({ state, sets: [[value, new Path('weightKg')]] }));
}

/** @param {Id<TrainingSetValue>} id */
export function DeleteSet(id) { return new Remove(id, GymRefusals); }

/** @param {Id<SessionValue>} id */
export function DiscardSession(id) {
  return Object.freeze({
    scope: Session.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) { return new TrainingState(read); },
    /** @param {TrainingState} loaded */
    decide(loaded) {
      const session = loaded.session(id);
      if (session === null || !loaded.drawn.some((drawn) => drawn.id.equals(id))) return Decision.unchanged(null);
      if (session.isOpen && SessionRules.autoCloseAt(session, loaded.sets, loaded.moment.now) === null) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('session-open', id.ref, null, 'predicted')));
      }
      const plan = new Plan();
      plan.remove(id);
      return Decision.write(plan, null);
    },
  });
}

export class ImportedSet {
  /**
   * @param {{ id: Id<TrainingSetValue>, exerciseId: Id<ExerciseValue>, weightKg: number, reps: number,
   *   completedAt: Instant, note?: string | null }} input
   */
  constructor({ id, exerciseId, weightKg, reps, completedAt, note = null }) {
    this.id = id;
    this.exerciseId = exerciseId;
    this.weightKg = weightKg;
    this.reps = reps;
    this.completedAt = completedAt;
    this.note = note;
    Object.freeze(this);
  }

  /** @param {Id<SessionValue>} sessionId */
  value(sessionId) {
    return new TrainingSetValue(this.id, sessionId, this.exerciseId, this.weightKg, this.reps,
      this.completedAt, this.note ?? '');
  }

  /** @returns {Record<string, Json>} */
  get json() {
    return { id: this.id.json, exerciseId: this.exerciseId.json, weightKg: this.weightKg, reps: this.reps, completedAt: this.completedAt.ms,
      ...(this.note === null ? {} : { note: this.note }) };
  }
}

/**
 * @param {{ id: Id<SessionValue>, startedAt: Instant, finishedAt: Instant, sets: readonly ImportedSet[],
 *   routineId?: Id<RoutineValue> | null }} input
 */
export function ImportSession({ id, startedAt, finishedAt, sets, routineId = null }) {
  const imported = Object.freeze([...sets]);
  const action = Object.freeze({
    scope: Session.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) {
      return { state: new TrainingState(read), routine: routineId === null ? null : read.repository(Routine).find(routineId, 'drawn') };
    },
    // The import's own checks, before the account's: instants in bounds, at most 200 distinct sets, every set inside the
    // window and valid.
    /** @param {import('../../../platform/domain-kit/time.js').Moment} moment @returns {{ refusal: GymRefusal } | { sets: TrainingSetValue[] }} */
    checked(moment) {
      try {
        SessionRules.instant(startedAt, 'session.startedAt', new Path('startedAt'));
        SessionRules.instant(finishedAt, 'session.finishedAt', new Path('finishedAt'));
        if (imported.length > MAX_SESSION_SETS || imported.some((set, index) => imported.slice(0, index).some((prior) => prior.id.equals(set.id)))) {
          throw new Violation('session.sets', new Path('sets'), { kind: 'custom', custom: 'invalid' });
        }
        if (finishedAt.ms < startedAt.ms || imported.some((set) => set.completedAt.ms < startedAt.ms || set.completedAt.ms > finishedAt.ms)) {
          return { refusal: GymRefusals.ofRefused(new Refused('bad-instant', id.ref, null, 'predicted')) };
        }
        return { sets: imported.map((set) => new Valid(set.value(id), moment).value) };
      } catch (error) {
        if (error instanceof Violation) return { refusal: GymRefusals.ofViolation(error) };
        throw error;
      }
    },
    /** @param {{ state: TrainingState, routine: RoutineValue | null }} loaded */
    decide({ state, routine }) {
      const verdict = this.checked(state.moment);
      if ('refusal' in verdict) return Decision.refuse(verdict.refusal);
      const checked = verdict.sets;
      const predicted = new SessionValue(id, startedAt, finishedAt, 'finish', routine?.id ?? null, routine?.id ?? null,
        routine === null ? null : PlanSnapshot.fromRoutine(routine));
      const command = { name: 'gym.importSession', args: { id: id.json, startedAt: startedAt.ms, finishedAt: finishedAt.ms,
        sets: imported.map((set) => set.json), ...(routineId === null ? {} : { routineId: routineId.json }) },
      specs: CommandSpecs.filter((spec) => spec.path.startsWith('gym.importSession.')) };
      const predictions = [Prediction.create(id, predicted.fields()), ...checked.map((set) => Prediction.create(set.id, set.fields()))];
      return Decision.write(Plan.running(command, predictions), id);
    },
  });
  return EntersLoads(action, /** @param {{ state: TrainingState, routine: RoutineValue | null }} loaded */ ({ state }) =>
    ({ state, sets: imported.map((set, at) => [set.value(id), new Path('sets').plus(at).plus('weightKg')]) }));
}

export class CorrectedSet {
  /**
   * @param {{ id: Id<TrainingSetValue>, exerciseId: Id<ExerciseValue>, setNumber: number, weightKg: number, reps: number,
   *   completedAt: Instant, note?: string | null }} input
   */
  constructor({ id, exerciseId, setNumber, weightKg, reps, completedAt, note = null }) {
    this.id = id;
    this.exerciseId = exerciseId;
    this.setNumber = setNumber;
    this.weightKg = weightKg;
    this.reps = reps;
    this.completedAt = completedAt;
    this.note = note;
    Object.freeze(this);
  }

  /** @param {Id<SessionValue>} sessionId */
  value(sessionId) {
    return new TrainingSetValue(this.id, sessionId, this.exerciseId, this.weightKg, this.reps,
      this.completedAt, this.note ?? '', this.setNumber);
  }

  /** @returns {Record<string, Json>} */
  get json() {
    return { id: this.id.json, exerciseId: this.exerciseId.json, setNumber: this.setNumber, weightKg: this.weightKg,
      reps: this.reps, completedAt: this.completedAt.ms, ...(this.note === null ? {} : { note: this.note }) };
  }
}

/**
 * @param {{ id: Id<SessionValue>, requestId: string, startedAt: Instant, finishedAt: Instant, routineName: string | null,
 *   sets: readonly CorrectedSet[], preserveOtherSets?: boolean }} input
 */
export function CorrectSession({ id, requestId, startedAt, finishedAt, routineName, sets, preserveOtherSets = false }) {
  const corrected = Object.freeze([...sets]);
  const action = Object.freeze({
    scope: Session.scope,
    refusals: GymRefusals,
    /** @param {Reader} read */
    load(read) { return new TrainingState(read); },
    /** @param {TrainingState} loaded */
    decide(loaded) {
      if (requestId.length < 8 || requestId.length > 64 || /[^A-Za-z0-9_-]/.test(requestId)) {
        throw new Violation('session.requestId', new Path('requestId'), { kind: 'custom', custom: 'invalid' });
      }
      SessionRules.instant(startedAt, 'session.startedAt', new Path('startedAt'));
      SessionRules.instant(finishedAt, 'session.finishedAt', new Path('finishedAt'));
      if (corrected.length < 1 || corrected.length > MAX_SESSION_SETS || corrected.some((set, index) => !Number.isInteger(set.setNumber)
        || set.setNumber < 1 || set.setNumber > SetRules.maxNumber || corrected.slice(0, index).some((prior) =>
          prior.id.equals(set.id) || (prior.exerciseId.equals(set.exerciseId) && prior.setNumber === set.setNumber)))) {
        throw new Violation('session.sets', new Path('sets'), { kind: 'custom', custom: 'invalid' });
      }
      if (finishedAt.ms < startedAt.ms || corrected.some((set) => set.completedAt.ms < startedAt.ms || set.completedAt.ms > finishedAt.ms)) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('bad-instant', id.ref, null, 'predicted')));
      }
      const old = loaded.sets.filter((set) => set.sessionId.equals(id));
      const retained = preserveOtherSets ? old.filter((prior) => !corrected.some((set) => set.id.equals(prior.id))) : [];
      if (retained.some((set) => set.completedAt.ms < startedAt.ms || set.completedAt.ms > finishedAt.ms)) {
        return Decision.refuse(GymRefusals.ofRefused(new Refused('bad-instant', id.ref, null, 'predicted')));
      }
      if (corrected.some((named) => retained.some((set) => set.exerciseId.equals(named.exerciseId) && set.setNumber === named.setNumber))) {
        throw new Violation('session.sets', new Path('sets'), { kind: 'custom', custom: 'invalid' });
      }
      const checked = corrected.map((set) => {
        const previous = loaded.sets.find((prior) => prior.id.equals(set.id));
        const value = new TrainingSetValue(set.id, id, set.exerciseId, set.weightKg, set.reps, set.completedAt,
          set.note ?? previous?.note ?? '', set.setNumber);
        return new Valid(value, loaded.moment).value;
      });
      const session = loaded.session(id);
      const predicted = session === null ? null : new SessionValue(id, startedAt, finishedAt, 'finish', session.routineId,
        session.historyRoutineId, session.plan, routineName, session.unreadablePlan);
      const command = { name: 'gym.correctSession', args: { sessionId: id.json, requestId, startedAt: startedAt.ms,
        finishedAt: finishedAt.ms, routineName, sets: corrected.map((set) => set.json), ...(preserveOtherSets ? { preserveOtherSets: true } : {}) },
      specs: CommandSpecs.filter((spec) => spec.path.startsWith('gym.correctSession.')) };
      const predictions = [
        ...(predicted === null ? [] : [Prediction.update(id, predicted.fields())]),
        ...checked.map((set) => old.some((prior) => prior.id.equals(set.id)) ? Prediction.update(set.id, set.fields()) : Prediction.create(set.id, set.fields())),
        ...(preserveOtherSets ? [] : old.filter((prior) => !checked.some((set) => set.id.equals(prior.id))).map((set) => Prediction.remove(set.id))),
      ];
      return Decision.write(Plan.running(command, predictions), null);
    },
  });
  return EntersLoads(action, /** @param {TrainingState} state */ (state) =>
    ({ state, sets: corrected.map((set, at) => [set.value(id), new Path('sets').plus(at).plus('weightKg')]) }));
}
