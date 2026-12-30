// Gym's commands and joined-record checks, including R118's server-authored metadata.

import { readFileSync } from 'node:fs';
import { jcs, sameJson } from '../core/jcs.js';
import { ownValue, setOwn } from '../core/maps.js';
import { isAlive } from '../core/rows.js';
import { lengthIn } from '../core/values.js';
import { Refusal } from '../server/admit.js';

export const STALE_MS = 4 * 3_600_000;
export const MAX_ALIASES = 5;
// Gym Coach §9.1 and Appendix A: a lifter message's text bound, the states a writer ends a turn in, the
// registers only a Coach message carries, and the registers final once the writer has ended its turn.
export const MAX_QUESTION_BYTES = 8000;
export const WRITER_TERMINAL = ['completed', 'declined', 'failed', 'stopped'];
const COACH_REGISTERS = ['replica', 'state', 'truncated', 'receipt', 'calls'];
const FINAL_REGISTERS = ['state', 'text', 'receipt', 'calls'];
// The shapes a Coach message's calls and receipt take, as every client writes them (gym/domain/README.md).
const COACH_MESSAGE_SHAPES = acyclic(JSON.parse(readFileSync(new URL('../../../gym/domain/coach-message.schema.json', import.meta.url), 'utf8')));
// A.2 "Whole creates": the registers gym reads a record by, which its create carries.
const NEEDED = {
  routine: ['name', 'entries'],
  exercise: ['name', 'pattern', 'equipment', 'stepKg'],
  session: ['startedAt'],
  set: ['sessionId', 'exerciseId', 'weightKg', 'reps', 'completedAt'],
  note: ['title'],
  proposal: ['routineId', 'intent', 'door', 'changes'],
  workoutProposal: ['sessionId', 'door', 'changes'],
  thread: ['title'],
  message: ['threadId', 'role', 'at'],
};
const DAY_MS = 86_400_000;
const MAX_SET_NUMBER = 2_147_483_647;
const MAX_REVISION = 2_147_483_647;
const MAX_LOAD_KG = 2000;

function valueOf(record, field) {
  return record?.f?.[field]?.[0];
}

function isSet(value) {
  return value !== undefined && value !== null;
}

// A proposal's state: unset reads as `pending`, the registry's default.
function stateOf(proposal) {
  return valueOf(proposal, 'state') ?? 'pending';
}

// The product state's book of one kind for the intent's scope: receipts and projections.
function book(ctx, name) {
  ctx.productState[name] ??= {};
  ctx.productState[name][ctx.scopeKey] ??= {};
  return ctx.productState[name][ctx.scopeKey];
}

function isOpen(session) {
  return session !== undefined && isAlive(session) && !isSet(valueOf(session, 'finishedAt'));
}

// A session's last activity: its last alive set's completedAt, else its startedAt.
function lastActivity(ctx, session) {
  const done = ctx.rowsOf('set')
    .filter((set) => isAlive(set) && valueOf(set, 'sessionId') === session.id)
    .map((set) => valueOf(set, 'completedAt'));
  return done.length ? Math.max(...done) : valueOf(session, 'startedAt');
}

function isStale(ctx, session) {
  return ctx.serverNow - lastActivity(ctx, session) >= STALE_MS;
}

// A session that takes no plan revision: finished, or open 4 h or more past its last activity.
function isClosed(ctx, session) {
  return isSet(valueOf(session, 'finishedAt')) || isStale(ctx, session);
}

// A.2 `gym.closeStale`: the open session whose last activity is 4 h or more before serverNow closes at it.
function staleClose(ctx) {
  const open = ctx.rowsOf('session').find(isOpen);
  if (!open || !isStale(ctx, open)) return [];
  return [{ t: 'session', id: open.id, born: open.born, f: { finishedAt: [lastActivity(ctx, open), null], closedBy: ['stale', null] } }];
}

// The session plan a start freezes: the routine's name and its entries as they stand.
function planOf(routine) {
  return { routine: valueOf(routine, 'name'), entries: valueOf(routine, 'entries') };
}

// The session registers a start or an import takes from the routine it names: its id, the plan and the
// routine revision the plan froze at. A routine the owner cannot read leaves the session with neither.
function routineFields(ctx, routineId) {
  const routine = ctx.stored('routine', routineId);
  if (routine === undefined || !isAlive(routine)) return { routineId: [null, null], plan: [null, null] };
  const f = { routineId: [routineId, null], plan: [planOf(routine), null], historyRoutineId: [routineId, null] };
  if (isSet(valueOf(routine, 'revision'))) f.routineRevision = [valueOf(routine, 'revision'), null];
  return f;
}

function utcDay(ms) {
  return new Date(ms).toISOString().slice(0, 10);
}

// A session's span, an empty one taking up its first instant, as gym's crossedBy reads it.
function spanOf(startedAt, finishedAt) {
  return [startedAt, Math.max(finishedAt ?? startedAt, startedAt + 1)];
}

// A.2's diff of a proposed document against its base: each proposed line matched to the first unmatched
// base line of its movement, then the base lines left unmatched.
function proposalChanges(base, proposed) {
  const matched = new Set();
  const side = ({ exerciseId, ...targets }) => targets;
  const changes = proposed.map((entry) => {
    const at = base.findIndex((line, i) => !matched.has(i) && line.exerciseId === entry.exerciseId);
    const after = side(entry);
    if (at === -1) return { kind: 'added', exerciseId: entry.exerciseId, after };
    matched.add(at);
    const before = side(base[at]);
    return { kind: sameJson(before, after) ? 'kept' : 'retargeted', exerciseId: entry.exerciseId, before, after };
  });
  base.forEach((entry, i) => {
    if (!matched.has(i)) changes.push({ kind: 'removed', exerciseId: entry.exerciseId, before: side(entry) });
  });
  return changes;
}

// The document a diff proposes: every line but the removed ones, in order.
function documentOf(changes) {
  return changes.filter((change) => change.kind !== 'removed').map((change) => ({ exerciseId: change.exerciseId, ...change.after }));
}

// The kept and retargeted lines a diff moved, each matched to the first unmatched base entry of its exercise in proposed
// order. A line at the same place in both never moved. Of the rest, a line that crosses one of those moved; of what is
// left, the longest run that keeps the base's order stands, the one whose places come first of equal runs, and every other
// line moved. Added and removed lines take no part in the order, though the places count them.
function movedLines(base, changes) {
  const matched = new Set();
  const retained = [];
  changes.filter((change) => change.kind !== 'removed').forEach((change, to) => {
    if (change.kind === 'added') return;
    const from = base.findIndex((entry, at) => !matched.has(at) && entry.exerciseId === change.exerciseId);
    if (from === -1) return;
    matched.add(from);
    retained.push({ change, from, to });
  });
  const placed = retained.filter((line) => line.from === line.to);
  const left = retained.filter((line) => line.from !== line.to);
  const candidates = left.filter((line) => placed.every((other) => (line.to < other.to) === (line.from < other.from)));
  const longest = candidates.map(() => 1);
  for (let i = candidates.length - 1; i >= 0; i -= 1) {
    for (let j = i + 1; j < candidates.length; j += 1) if (candidates[j].from > candidates[i].from) longest[i] = Math.max(longest[i], longest[j] + 1);
  }
  const standing = new Set();
  let previous = -1;
  let start = 0;
  for (let length = Math.max(0, ...longest); length > 0; length -= 1) {
    let next = -1;
    for (let i = start; i < candidates.length; i += 1) {
      if (candidates[i].from > previous && longest[i] === length && (next === -1 || candidates[i].from < candidates[next].from)) next = i;
    }
    standing.add(candidates[next]);
    previous = candidates[next].from;
    start = next + 1;
  }
  return left.filter((line) => !standing.has(line));
}

// The apply count of a diff, what a card, a sheet and a receipt say: every line not kept and every kept line that moved.
function changeCountOf(base, changes) {
  return changes.filter((change) => change.kind !== 'kept').length + movedLines(base, changes).filter((line) => line.change.kind === 'kept').length;
}

// The movements of a session holding an alive set, among the rows given.
function loggedMovements(sets, sessionId) {
  return new Set(sets.filter((set) => isAlive(set) && valueOf(set, 'sessionId') === sessionId).map((set) => valueOf(set, 'exerciseId')));
}

// A.2's logged-movement rule: the first logged movement, in the order the two plans name movements, whose
// entries differ between them. A movement with a logged set keeps its plan.
function changedLoggedMovement(before, after, logged) {
  const entriesOf = (entries, exerciseId) => entries.filter((entry) => entry.exerciseId === exerciseId);
  return [...before, ...after].map((entry) => entry.exerciseId)
    .find((exerciseId) => logged.has(exerciseId) && !sameJson(entriesOf(before, exerciseId), entriesOf(after, exerciseId)));
}

// A.2's plan revision rules, shared by a plan write and a workout proposal: no empty set scheme, known
// movements, and no second entry of a movement the plan held once or not at all.
function checkPlanShape(ctx, { before, after, current }) {
  if (after.some((entry) => entry.sets !== undefined && entry.sets.length === 0)) throw new Refusal('invalid');
  if (after.some((entry) => !exerciseKnown(ctx, entry.exerciseId, current))) throw new Refusal('unknown-exercise');
  const count = (entries, exerciseId) => entries.filter((entry) => entry.exerciseId === exerciseId).length;
  if (after.some((entry) => count(after, entry.exerciseId) > Math.max(count(before, entry.exerciseId), 1))) throw new Refusal('invalid');
}

// A movement's load floor (A.2): a barbell or a pair of dumbbells carries 0 kg or more; every other loading keeps
// its sign, an assisted machine's included. A movement the account cannot name has no floor here.
function floored(ctx, exerciseId, current) {
  const name = current('exerciseName', exerciseId);
  const seed = ownValue(ctx.productState.seeds, exerciseId);
  const equipment = valueOf(name, 'equipment') ?? valueOf(current('exercise', exerciseId), 'equipment') ?? seed?.equipment;
  const loadCount = valueOf(name, 'loadCount') ?? seed?.loadCount ?? 2;
  return equipment === 'barbell' || (equipment === 'dumbbell' && loadCount !== 1);
}

// A.2's load rules judge only what a write of targets sets: an entry a write leaves as it stood keeps what it held.
function heldAsItStood(before, entry) {
  return before.some((line) => line.exerciseId === entry.exerciseId && sameJson(line.sets ?? null, entry.sets ?? null));
}

// A.2's load bound: every load lies within ±2,000 kg.
function withinLoadBound(weightKg) {
  return weightKg >= -MAX_LOAD_KG && weightKg <= MAX_LOAD_KG;
}

function checkLoadBound({ before, after }) {
  for (const entry of after) {
    if (heldAsItStood(before, entry)) continue;
    if ((entry.sets ?? []).some((set) => typeof set.weightKg === 'number' && !withinLoadBound(set.weightKg))) throw new Refusal('invalid');
  }
}

// A.2's load floor over a write of targets: an entry it sets takes its movement's floor.
function checkLoadFloor(ctx, { before, after, current }) {
  for (const entry of after) {
    if (heldAsItStood(before, entry) || !floored(ctx, entry.exerciseId, current)) continue;
    if ((entry.sets ?? []).some((set) => set.weightKg !== undefined && set.weightKg < 0)) throw new Refusal('invalid');
  }
}

// A.2's logged-movement rule over the intent's joined sets: a net plan change, whatever wrote it, and a
// workout proposal's document keep every logged movement's entries.
function checkLoggedKept({ before, after, sessionId, rowsOf }) {
  const logged = changedLoggedMovement(before, after, loggedMovements(rowsOf('set'), sessionId));
  if (logged !== undefined) throw new Refusal('plan-logged', { exerciseId: logged });
}

export class GymProduct {
  constructor() {
    this.revisionsKept = 1;
  }

  // §2.3 `elsewhere`: a seed exercise is held outside every scope, so its id is `foreign` to every account.
  elsewhere(productState, t, id) {
    return t === 'exercise' && Object.hasOwn(productState.seeds ?? {}, id);
  }

  isReplay(ctx, cmd) {
    switch (cmd.name) {
      case 'gym.start':
        return Object.hasOwn(book(ctx, 'starts'), cmd.args.id);
      case 'gym.importSession':
        return Object.hasOwn(book(ctx, 'imports'), cmd.args.id);
      case 'gym.correctSession':
        return Object.hasOwn(book(ctx, 'corrections'), cmd.args.requestId);
      case 'gym.applyProposal':
        return Object.hasOwn(book(ctx, 'proposalApplies'), cmd.args.proposalId);
      case 'gym.applyWorkoutProposal':
        return Object.hasOwn(book(ctx, 'workoutProposalApplies'), cmd.args.proposalId);
      default:
        return false;
    }
  }

  runCommand(ctx, cmd) {
    switch (cmd.name) {
      case 'gym.start':
        return this.start(ctx, cmd.args);
      case 'gym.importSession':
        return this.importSession(ctx, cmd.args);
      case 'gym.correctSession':
        return this.correctSession(ctx, cmd.args);
      case 'gym.finish':
        return this.finish(ctx, cmd.args);
      case 'gym.applyProposal':
        return this.applyProposal(ctx, cmd.args);
      case 'gym.dismissProposal':
        return this.dismissProposal(ctx, cmd.args);
      case 'gym.applyWorkoutProposal':
        return this.applyWorkoutProposal(ctx, cmd.args);
      case 'gym.dismissWorkoutProposal':
        return this.dismissWorkoutProposal(ctx, cmd.args);
      case 'gym.closeStale':
        return { deltas: staleClose(ctx), write: [] };
      default:
        throw new Refusal('invalid');
    }
  }

  // A receipt for `id`, or the caller's own session under `id`, answers first; then the open session,
  // joined or refused; then the create, whose identity §4.3 decides.
  start(ctx, args) {
    const deltas = staleClose(ctx);
    const closed = new Set(deltas.map((delta) => delta.id));
    const starts = book(ctx, 'starts');
    const resolved = ownValue(starts, args.id) ?? (ctx.stored('session', args.id) ? args.id : undefined);
    if (resolved !== undefined) {
      const session = ctx.stored('session', resolved);
      if (!session || !isAlive(session)) return { deltas, write: [] };
      const entry = { t: 'session', id: resolved, born: session.born };
      if (resolved !== args.id) entry.from = args.id;
      return { deltas, write: [entry] };
    }
    const open = ctx.rowsOf('session').find((session) => isOpen(session) && !closed.has(session.id));
    if (open) {
      if (args.joinOpenSession !== true) throw new Refusal('session-open');
      setOwn(starts, args.id, open.id);
      return { deltas, write: [{ t: 'session', id: open.id, from: args.id, born: open.born }] };
    }
    const f = { startedAt: [args.startedAt, null], ...(args.routineId !== undefined ? routineFields(ctx, args.routineId) : {}) };
    setOwn(starts, args.id, args.id);
    const written = Object.fromEntries(Object.keys(f).map((name) => [name, null]));
    return {
      deltas: [...deltas, { t: 'session', id: args.id, life: ['alive', null], born: null, f }],
      write: [{ t: 'session', id: args.id, born: null, f: written }],
    };
  }

  // The write map of a replayed session command: the session and its sets, those still alive.
  replayWrite(ctx, sessionId, setIds) {
    const write = [];
    const session = ctx.stored('session', sessionId);
    if (session && isAlive(session)) write.push({ t: 'session', id: sessionId, born: session.born });
    for (const id of setIds) {
      const set = ctx.stored('set', id);
      if (set && isAlive(set)) write.push({ t: 'set', id, born: set.born });
    }
    return write;
  }

  // The finished session a crossing names: the earliest other finished session whose span crosses.
  crossing(ctx, sessionId, startedAt, finishedAt) {
    const [start, end] = spanOf(startedAt, finishedAt);
    const crossed = ctx.rowsOf('session')
      .filter((session) => isAlive(session) && session.id !== sessionId && isSet(valueOf(session, 'finishedAt')))
      .filter((session) => {
        const [otherStart, otherEnd] = spanOf(valueOf(session, 'startedAt'), valueOf(session, 'finishedAt'));
        return otherStart < end && start < otherEnd;
      })
      .sort((a, b) => valueOf(a, 'startedAt') - valueOf(b, 'startedAt') || (a.id < b.id ? -1 : 1));
    return crossed[0];
  }

  checkSetIds(sets) {
    const ids = sets.map((set) => set.id);
    if (new Set(ids).size !== ids.length) throw new Refusal('invalid');
  }

  importSession(ctx, args) {
    const deltas = staleClose(ctx);
    const imports = book(ctx, 'imports');
    if (Object.hasOwn(imports, args.id)) {
      if (!sameJson(imports[args.id], args)) throw new Refusal('payload-conflict');
      return { deltas, write: this.replayWrite(ctx, args.id, args.sets.map((set) => set.id)) };
    }
    const state = ctx.idState('session', args.id);
    if (state.state === 'alive' || state.state === 'dead') throw new Refusal('payload-conflict');
    if (state.state === 'foreign') throw new Refusal('id-taken');
    this.checkSetIds(args.sets);
    if (args.finishedAt < args.startedAt || args.finishedAt > ctx.serverNow) throw new Refusal('bad-instant');
    if (args.sets.some((set) => set.completedAt < args.startedAt || set.completedAt > args.finishedAt)) throw new Refusal('bad-instant');
    const crossed = this.crossing(ctx, args.id, args.startedAt, args.finishedAt);
    if (crossed) throw new Refusal('session-overlap', { sessionId: crossed.id });
    const f = {
      startedAt: [args.startedAt, null], finishedAt: [args.finishedAt, null], closedBy: ['finish', null],
      ...(args.routineId !== undefined ? routineFields(ctx, args.routineId) : {}),
    };
    setOwn(imports, args.id, structuredClone(args));
    const setDeltas = args.sets.map((set) => ({ t: 'set', id: set.id, life: ['alive', null], born: null, f: this.setFields(args.id, set) }));
    return {
      deltas: [...deltas, { t: 'session', id: args.id, life: ['alive', null], born: null, f }, ...setDeltas],
      write: [
        { t: 'session', id: args.id, born: null, f: Object.fromEntries(Object.keys(f).map((name) => [name, null])) },
        ...setDeltas.map((delta) => ({ t: 'set', id: delta.id, born: null, f: Object.fromEntries(Object.keys(delta.f).map((name) => [name, null])) })),
      ],
    };
  }

  setFields(sessionId, set) {
    return {
      sessionId: [sessionId, null],
      exerciseId: [set.exerciseId, null],
      weightKg: [set.weightKg, null],
      reps: [set.reps, null],
      note: [set.note ?? '', null],
      completedAt: [set.completedAt, null],
    };
  }

  // Corrects a finished workout; preserveOtherSets keeps the sets it leaves out.
  correctSession(ctx, args) {
    const state = ctx.idState('session', args.sessionId);
    if (state.state === 'none' || state.state === 'foreign') throw new Refusal('unknown-record');
    if (state.state === 'dead') throw new Refusal('record-dead');
    const corrections = book(ctx, 'corrections');
    if (Object.hasOwn(corrections, args.requestId)) {
      const receipt = corrections[args.requestId];
      if (receipt.sessionId !== args.sessionId || !sameJson(receipt.args, args)) throw new Refusal('payload-conflict');
      return { deltas: [], write: this.replayWrite(ctx, args.sessionId, args.sets.map((set) => set.id)) };
    }
    const session = ctx.stored('session', args.sessionId);
    if (!isSet(valueOf(session, 'finishedAt'))) throw new Refusal('session-open');
    if (args.sets.length === 0) throw new Refusal('invalid');
    this.checkSetIds(args.sets);
    const numbers = args.sets.map((set) => `${set.exerciseId}#${set.setNumber}`);
    if (new Set(numbers).size !== numbers.length) throw new Refusal('invalid');
    if (args.finishedAt < args.startedAt || args.finishedAt > ctx.serverNow) throw new Refusal('bad-instant');
    if (args.sets.some((set) => set.completedAt < args.startedAt || set.completedAt > args.finishedAt)) throw new Refusal('bad-instant');
    const crossed = this.crossing(ctx, args.sessionId, args.startedAt, args.finishedAt);
    if (crossed) throw new Refusal('session-overlap', { sessionId: crossed.id });
    const standing = new Map(ctx.rowsOf('set')
      .filter((set) => isAlive(set) && valueOf(set, 'sessionId') === args.sessionId)
      .map((set) => [set.id, set]));
    const named = new Set(args.sets.map((set) => set.id));
    if (args.preserveOtherSets === true) {
      for (const [id, set] of standing) {
        if (named.has(id)) continue;
        if (valueOf(set, 'completedAt') < args.startedAt || valueOf(set, 'completedAt') > args.finishedAt) throw new Refusal('bad-instant');
        const number = `${valueOf(set, 'exerciseId')}#${set.v.setNumber}`;
        if (numbers.includes(number)) throw new Refusal('invalid');
        numbers.push(number);
      }
    }
    const deltas = [];
    const write = [];
    const sessionFields = {
      startedAt: [args.startedAt, null],
      finishedAt: [args.finishedAt, null],
      closedBy: ['finish', null],
      displayName: [args.routineName, null],
    };
    deltas.push({ t: 'session', id: args.sessionId, born: session.born, f: sessionFields });
    write.push({ t: 'session', id: args.sessionId, f: Object.fromEntries(Object.keys(sessionFields).map((name) => [name, null])) });
    for (const set of args.sets) {
      const prior = standing.get(set.id);
      if (prior) {
        if (valueOf(prior, 'exerciseId') !== set.exerciseId) throw new Refusal('invalid');
        const f = { weightKg: [set.weightKg, null], reps: [set.reps, null], completedAt: [set.completedAt, null] };
        if (set.note !== undefined) f.note = [set.note, null];
        deltas.push({ t: 'set', id: set.id, born: prior.born, f, v: { setNumber: set.setNumber } });
        write.push({ t: 'set', id: set.id, f: Object.fromEntries(Object.keys(f).map((name) => [name, null])) });
      } else {
        const f = this.setFields(args.sessionId, set);
        deltas.push({ t: 'set', id: set.id, life: ['alive', null], born: null, f, v: { setNumber: set.setNumber } });
        write.push({ t: 'set', id: set.id, born: null, f: Object.fromEntries(Object.keys(f).map((name) => [name, null])) });
      }
    }
    if (args.preserveOtherSets !== true) for (const [id, set] of standing) {
      if (!named.has(id)) deltas.push({ t: 'set', id, born: set.born, life: ['dead', null] });
    }
    setOwn(corrections, args.requestId, { sessionId: args.sessionId, args: structuredClone(args) });
    return { deltas, write };
  }

  finish(ctx, { sessionId, finishedAt }) {
    const state = ctx.idState('session', sessionId);
    if (state.state === 'none' || state.state === 'foreign') throw new Refusal('unknown-record');
    if (state.state === 'dead') throw new Refusal('record-dead');
    const session = ctx.stored('session', sessionId);
    // A finish lands no earlier than the workout's last activity, its last alive set or else its start: a clamped future
    // `finishedAt` reads serverNow, which a set stamped, or a start named, by a clock ahead of the server can outrun.
    const landing = Math.max(finishedAt, lastActivity(ctx, session));
    if (landing === 0 || landing < valueOf(session, 'startedAt')) throw new Refusal('bad-instant');
    const stored = valueOf(session, 'finishedAt');
    if (isSet(stored) && valueOf(session, 'closedBy') !== 'stale') return { deltas: [], write: [] };
    const at = !isSet(stored) ? landing : landing > stored + STALE_MS ? stored : Math.max(stored, landing);
    return {
      deltas: [{ t: 'session', id: sessionId, born: session.born, f: { finishedAt: [at, null], closedBy: ['finish', null] } }],
      write: [{ t: 'session', id: sessionId, f: { finishedAt: null, closedBy: null } }],
    };
  }

  // Why a superseded proposal was superseded, in today's order: a newer proposal replaced it; else its
  // routine's revision moved past its base; else it was superseded before either was recorded.
  supersededReason(ctx, proposal) {
    if (isSet(valueOf(proposal, 'supersededBy'))) return 'replaced';
    const routineId = valueOf(proposal, 'routineId');
    if (valueOf(ctx.stored('routine', routineId), 'revision') !== valueOf(proposal, 'baseRevision')) return 'routine-changed';
    return 'superseded';
  }

  settleable(ctx, t, proposalId) {
    const state = ctx.idState(t, proposalId);
    if (state.state === 'none' || state.state === 'foreign') throw new Refusal('unknown-record');
    if (state.state === 'dead') throw new Refusal('record-dead');
    return ctx.stored(t, proposalId);
  }

  applyProposal(ctx, { proposalId }) {
    const receipts = book(ctx, 'proposalApplies');
    if (Object.hasOwn(receipts, proposalId)) return { deltas: [], write: [] };
    const proposal = this.settleable(ctx, 'proposal', proposalId);
    const state = stateOf(proposal);
    if (state === 'applied') {
      setOwn(receipts, proposalId, true);
      return { deltas: [], write: [] };
    }
    if (state === 'dismissed') throw new Refusal('proposal-settled', { state });
    if (state === 'superseded') throw new Refusal('proposal-superseded', { reason: this.supersededReason(ctx, proposal) });
    const routineId = valueOf(proposal, 'routineId');
    if (valueOf(ctx.stored('routine', routineId), 'revision') !== valueOf(proposal, 'baseRevision')) throw new Refusal('proposal-superseded', { reason: 'routine-changed' });
    const routine = ctx.stored('routine', routineId);
    setOwn(receipts, proposalId, true);
    const settle = { t: 'proposal', id: proposalId, born: proposal.born, f: { state: ['applied', null], settledAt: [ctx.serverNow, null] } };
    if (valueOf(proposal, 'intent') === 'remove') {
      return { deltas: [settle, { t: 'routine', id: routineId, born: routine.born, life: ['dead', null] }], write: [] };
    }
    const entries = documentOf(valueOf(proposal, 'changes'));
    return {
      deltas: [settle, { t: 'routine', id: routineId, born: routine.born, f: { name: [valueOf(proposal, 'proposedName'), null], entries: [entries, null] } }],
      write: [
        { t: 'proposal', id: proposalId, f: { state: null, settledAt: null } },
        { t: 'routine', id: routineId, f: { name: null, entries: null } },
      ],
    };
  }

  dismissProposal(ctx, { proposalId }) {
    return this.dismiss(ctx, 'proposal', this.settleable(ctx, 'proposal', proposalId), (proposal) => this.supersededReason(ctx, proposal));
  }

  // A dismissal of either kind of proposal: dismissed is done, applied is settled, superseded names its reason.
  dismiss(ctx, t, proposal, reasonOf) {
    const state = stateOf(proposal);
    if (state === 'dismissed') return { deltas: [], write: [] };
    if (state === 'applied') throw new Refusal('proposal-settled', { state });
    if (state === 'superseded') throw new Refusal('proposal-superseded', { reason: reasonOf(proposal) });
    return {
      deltas: [{ t, id: proposal.id, born: proposal.born, f: { state: ['dismissed', null], settledAt: [ctx.serverNow, null] } }],
      write: [{ t, id: proposal.id, f: { state: null, settledAt: null } }],
    };
  }

  // Why a workout proposal cannot apply, in this order: a newer proposal replaced it; its workout finished;
  // the workout's plan moved past its base; a movement it changes has been logged since. Undefined: it applies.
  workoutReason(ctx, proposal) {
    if (isSet(valueOf(proposal, 'supersededBy'))) return 'replaced';
    const session = ctx.stored('session', valueOf(proposal, 'sessionId'));
    if (isClosed(ctx, session)) return 'workout-finished';
    if (stateOf(proposal) === 'superseded' || (valueOf(session, 'planRevision') ?? 1) !== valueOf(proposal, 'baseRevision')) return 'workout-changed';
    const logged = loggedMovements(ctx.rowsOf('set'), session.id);
    if (changedLoggedMovement(valueOf(session, 'plan').entries ?? [], documentOf(valueOf(proposal, 'changes')), logged) !== undefined) return 'workout-moved';
    return undefined;
  }

  applyWorkoutProposal(ctx, { proposalId }) {
    const receipts = book(ctx, 'workoutProposalApplies');
    if (Object.hasOwn(receipts, proposalId)) return { deltas: [], write: [] };
    const proposal = this.settleable(ctx, 'workoutProposal', proposalId);
    const state = stateOf(proposal);
    if (state === 'applied') {
      setOwn(receipts, proposalId, true);
      return { deltas: [], write: [] };
    }
    if (state === 'dismissed') throw new Refusal('proposal-settled', { state });
    const reason = this.workoutReason(ctx, proposal);
    if (reason !== undefined) throw new Refusal('proposal-superseded', { reason });
    const session = ctx.stored('session', valueOf(proposal, 'sessionId'));
    const plan = { routine: valueOf(session, 'plan').routine, entries: documentOf(valueOf(proposal, 'changes')) };
    checkLoadBound({ before: valueOf(session, 'plan').entries ?? [], after: plan.entries });
    checkLoadFloor(ctx, { before: valueOf(session, 'plan').entries ?? [], after: plan.entries, current: (t, id) => ctx.stored(t, id) });
    setOwn(receipts, proposalId, true);
    return {
      deltas: [
        { t: 'workoutProposal', id: proposalId, born: proposal.born, f: { state: ['applied', null], settledAt: [ctx.serverNow, null] } },
        { t: 'session', id: session.id, born: session.born, f: { plan: [plan, null] } },
      ],
      write: [
        { t: 'workoutProposal', id: proposalId, f: { state: null, settledAt: null } },
        { t: 'session', id: session.id, f: { plan: null } },
      ],
    };
  }

  dismissWorkoutProposal(ctx, { proposalId }) {
    return this.dismiss(ctx, 'workoutProposal', this.settleable(ctx, 'workoutProposal', proposalId), (proposal) => this.workoutReason(ctx, proposal));
  }

  // Product rules on the joined records, record by record in intent order; the deltas they append are
  // the rules' server writes and the consequences of a death (§2.2).
  check(ctx, records) {
    for (const { original, after } of records) {
      if (!isAlive(after) || (original !== undefined && isAlive(original))) continue;
      const unset = (NEEDED[after.t] ?? []).find((field) => !isSet(valueOf(after, field)));
      if (unset !== undefined) throw new Refusal(unset === 'exerciseId' ? 'unknown-exercise' : 'invalid');
    }

    const metadata = {
      routine: ['revision', 'createdEntries'], proposal: ['baseRevision', 'baseName', 'changeCount'], note: ['updatedAt'],
      session: ['planRevision', 'routineRevision'], workoutProposal: ['baseRevision', 'changeCount'],
    };
    for (const delta of ctx.deltas) {
      if (delta.t === 'routineCreation' || (metadata[delta.t] ?? []).some((field) => Object.hasOwn(delta.f ?? {}, field))) throw new Refusal('invalid');
    }
    const key = (t, id) => `${t}|${JSON.stringify(id)}`;
    const joined = new Map(records.map((record) => [key(record.type.type, record.after.id), structuredClone(record.after)]));
    const current = (t, id) => joined.get(`${t}|${JSON.stringify(id)}`) ?? ctx.stored(t, id);
    const rowsOf = (t) => {
      const rows = new Map(ctx.rowsOf(t).map((row) => [key(t, row.id), current(t, row.id)]));
      for (const [id, row] of joined) if (row.t === t) rows.set(id, row);
      return [...rows.values()];
    };
    const appended = [];
    const proposals = ['proposal', 'workoutProposal'];
    const futureProposals = new Set(records.filter((record) => proposals.includes(record.after.t) && created(record)).map((record) => record.after.id));
    const numbered = [];
    const append = (delta) => {
      appended.push(delta);
      const row = structuredClone(current(delta.t, delta.id) ?? { t: delta.t, id: delta.id });
      if (delta.life) row.life = delta.life;
      row.f = { ...row.f, ...delta.f };
      joined.set(key(delta.t, delta.id), row);
    };
    for (const record of records.filter((record) => record.after.t === 'routine' && isAlive(record.after))) {
      const isNew = created(record);
      if (!isNew && !changed(record, 'name') && !changed(record, 'entries')) continue;
      const revision = isNew ? 1 : valueOf(record.original, 'revision') + 1;
      if (!Number.isInteger(revision) || revision > 2_147_483_647) throw new Refusal('invalid');
      const f = { revision: [revision, null] };
      if (isNew) f.createdEntries = [valueOf(record.after, 'entries')?.length, null];
      append({ t: 'routine', id: record.after.id, born: record.after.born, f });
    }
    for (const record of records) {
      if (proposals.includes(record.after.t)) futureProposals.delete(record.after.id);
      const rule = RULES[record.type.type];
      if (rule) rule(ctx, record, { current, rowsOf, append, futureProposals, numbered, product: this });
    }
    return appended;
  }
}

function created(record) {
  return isAlive(record.after) && (record.original === undefined || !isAlive(record.original));
}

function died(record) {
  return !isAlive(record.after) && record.original !== undefined && isAlive(record.original);
}

function changed(record, field) {
  return isAlive(record.after) && record.original !== undefined && isAlive(record.original)
    && !sameJson(valueOf(record.original, field), valueOf(record.after, field));
}

// The registers of a record that the intent itself carries, none of its command's.
function sentRegisters(ctx, { t, id }) {
  return Object.assign({}, ...ctx.deltas.filter((delta) => delta.t === t && delta.id === id).map((delta) => delta.f ?? {}));
}

// Whether the intent writes a register: it carries it, and the join left it otherwise than it stood, if only at a later
// stamp. What already stands is no write, so an intent sent again (§7.11) meets no rule about writing it.
function writes(ctx, record, field) {
  return Object.hasOwn(sentRegisters(ctx, record.after), field) && !sameJson(record.original?.f?.[field] ?? null, record.after.f?.[field] ?? null);
}

function exerciseKnown(ctx, id, current = ctx.stored) {
  if (typeof id !== 'string') return false;
  if (Object.hasOwn(ctx.productState.seeds ?? {}, id)) return true;
  const own = current('exercise', id);
  return own !== undefined && isAlive(own);
}

// A rename's aliases (A.2): the name it replaces goes first, the new name leaves the list, and the oldest
// beyond MAX_ALIASES go.
function renamed(aliases, before, after) {
  return [before, ...(aliases ?? []).filter((name) => name !== before && name !== after)].slice(0, MAX_ALIASES);
}

// `schema` as it loads, refused when a chain of its `$ref`s and `anyOf` branches comes back to a definition without
// reading into the value: a check of it would never end (platform/adapters/json/JsonSchema.h).
export function acyclic(schema) {
  const definitions = schema.$defs ?? {};
  const sameValue = (node) => node === null || typeof node !== 'object' ? [] : [
    ...(typeof node.$ref === 'string' && node.$ref.startsWith('#/$defs/') ? [node.$ref.slice('#/$defs/'.length)] : []),
    ...(Array.isArray(node.anyOf) ? node.anyOf.flatMap(sameValue) : []),
  ];
  const settled = new Set();
  const visit = (name, path) => {
    if (path.includes(name)) throw new Error(`#/$defs/${name} refers back to itself`);
    const definition = ownValue(definitions, name);
    if (settled.has(name) || definition === undefined) return;
    for (const next of sameValue(definition)) visit(next, [...path, name]);
    settled.add(name);
  };
  for (const name of Object.keys(definitions)) visit(name, []);
  return schema;
}

// Whether `value` takes `schema`'s shape, under the JSON Schema subset the backend reads (platform/adapters/json/JsonSchema.h),
// over a `root` that `acyclic` has read.
function conforms(schema, value, root = schema) {
  if (schema === null || typeof schema !== 'object') return true;
  if (typeof schema.$ref === 'string') {
    const target = schema.$ref.startsWith('#/$defs/') ? ownValue(root.$defs ?? {}, schema.$ref.slice('#/$defs/'.length)) : undefined;
    if (target === undefined || !conforms(target, value, root)) return false;
  }
  if (Array.isArray(schema.anyOf) && !schema.anyOf.some((branch) => conforms(branch, value, root))) return false;
  const kind = value === null ? 'null' : Array.isArray(value) ? 'array' : typeof value === 'number' ? 'number' : typeof value === 'boolean' ? 'boolean' : typeof value;
  const admits = (declared) => declared === kind || (declared === 'integer' && Number.isInteger(value));
  if (schema.type !== undefined && !(Array.isArray(schema.type) ? schema.type : [schema.type]).some(admits)) return false;
  if (Array.isArray(schema.enum) && !schema.enum.some((allowed) => sameJson(allowed, value))) return false;
  if (kind === 'string') {
    const length = lengthIn('bytes', value);
    if (length < (schema.minLength ?? 0) || length > (schema.maxLength ?? Infinity)) return false;
    if (typeof schema.pattern === 'string' && !new RegExp(schema.pattern).test(value)) return false;
  }
  if (kind === 'number') {
    if (value < (schema.minimum ?? -Infinity) || value > (schema.maximum ?? Infinity)) return false;
    if (schema.multipleOf > 0 && Math.abs(value / schema.multipleOf - Math.round(value / schema.multipleOf)) > 1e-9) return false;
  }
  if (kind === 'array') {
    if (value.length < (schema.minItems ?? 0) || value.length > (schema.maxItems ?? Infinity)) return false;
    if (schema.uniqueItems === true && new Set(value.map(jcs)).size !== value.length) return false;
    if (schema.items !== undefined && !value.every((item) => conforms(schema.items, item, root))) return false;
  }
  if (kind === 'object') {
    const properties = schema.properties ?? {};
    if ((schema.required ?? []).some((name) => !Object.hasOwn(value, name))) return false;
    for (const [name, member] of Object.entries(value)) {
      if (!Object.hasOwn(properties, name)) {
        if (schema.additionalProperties === false) return false;
        continue;
      }
      if (!conforms(properties[name], member, root)) return false;
    }
  }
  return true;
}

// A.2 display names: a new register holding only whitespace is invalid; untouched historical names stand.
function blankNamed(record, field) {
  const name = valueOf(record.after, field);
  return isAlive(record.after) && typeof name === 'string' && /^\s*$/.test(name)
    && (created(record) || !sameJson(record.original?.f?.[field] ?? null, record.after.f?.[field]));
}

const RULES = {
  set(ctx, record, { current, append, numbered }) {
    const { after } = record;
    if (isAlive(after) && after.v?.setNumber !== undefined
      && (!Number.isInteger(after.v.setNumber) || after.v.setNumber < 1 || after.v.setNumber > MAX_SET_NUMBER)) throw new Refusal('invalid');
    const load = valueOf(after, 'weightKg');
    if ((created(record) || changed(record, 'weightKg')) && typeof load === 'number' && !withinLoadBound(load)) throw new Refusal('invalid');
    if (!created(record)) {
      if (record.original !== undefined && writes(ctx, record, 'completedAt')) throw new Refusal('invalid');
      return;
    }
    const sessionId = valueOf(after, 'sessionId');
    const session = current('session', sessionId);
    if (!record.createdBy.includes('command') && session && isAlive(session)) {
      const finishedAt = valueOf(session, 'finishedAt');
      if (isSet(finishedAt)) {
        const completedAt = valueOf(after, 'completedAt');
        if (valueOf(session, 'closedBy') !== 'stale' || completedAt > finishedAt + STALE_MS) throw new Refusal('session-finished');
        if (completedAt > finishedAt) append({ t: 'session', id: sessionId, born: session.born, f: { finishedAt: [completedAt, null] } });
      }
    }
    if (!exerciseKnown(ctx, valueOf(after, 'exerciseId'), current)) throw new Refusal('unknown-exercise');
    if (record.isNew) {
      const peers = [...ctx.rowsOf('set'), ...numbered].filter((row) => isAlive(row) && row.id !== after.id
        && valueOf(row, 'sessionId') === sessionId && valueOf(row, 'exerciseId') === valueOf(after, 'exerciseId'));
      const number = after.v?.setNumber ?? 1 + Math.max(0, ...peers.map((row) => row.v?.setNumber ?? 0));
      if (!Number.isInteger(number) || number < 1 || number > MAX_SET_NUMBER) throw new Refusal('invalid');
      numbered.push({ ...after, v: { ...after.v, setNumber: number } });
    }
  },

  // A session's death kills its sets and workout proposals; a plan write is held to the plan revision rules,
  // and a net plan change, a delta's or an apply's, keeps its logged movements, moves planRevision and
  // supersedes the workout's pending proposals, every door's.
  session(ctx, record, { current, rowsOf, append }) {
    if (created(record)) {
      if (record.createdBy.some((source) => source !== 'command')) throw new Refusal('invalid');
      return;
    }
    const { original, after } = record;
    if (died(record)) {
      if (!isSet(valueOf(original, 'finishedAt')) && !isStale({ ...ctx, rowsOf }, original)) throw new Refusal('session-open');
      for (const set of rowsOf('set')) {
        if (isAlive(set) && valueOf(set, 'sessionId') === original.id) append({ t: 'set', id: set.id, born: set.born, life: ['dead', null] });
      }
      for (const proposal of rowsOf('workoutProposal')) {
        if (isAlive(proposal) && valueOf(proposal, 'sessionId') === original.id) append({ t: 'workoutProposal', id: proposal.id, born: proposal.born, life: ['dead', null] });
      }
      return;
    }
    if (!isAlive(after)) return;
    if (writes(ctx, record, 'plan')) {
      // Whether the guard holds is the engine's to say, and it has said so (§6.1 step 7).
      const guarded = ctx.guards.some((guard) => guard.t === 'session' && guard.id === after.id && guard.field === 'plan');
      if (ctx.origin === 'replica' && !guarded) throw new Refusal('invalid');
      const before = valueOf(original, 'plan');
      const plan = valueOf(after, 'plan');
      if (!isSet(before) || !isSet(plan) || !sameJson(plan.routine, before.routine)) throw new Refusal('invalid');
      if (isClosed({ ...ctx, rowsOf }, original)) throw new Refusal('session-finished');
      checkPlanShape(ctx, { before: before.entries ?? [], after: plan.entries, current });
      checkLoadBound({ before: before.entries ?? [], after: plan.entries });
    }
    if (sameJson(valueOf(original, 'plan') ?? null, valueOf(after, 'plan') ?? null)) return;
    checkLoggedKept({ before: valueOf(original, 'plan')?.entries ?? [], after: valueOf(after, 'plan')?.entries ?? [], sessionId: after.id, rowsOf });
    const revision = (valueOf(original, 'planRevision') ?? 1) + 1;
    if (revision > MAX_REVISION) throw new Refusal('invalid');
    append({ t: 'session', id: after.id, born: after.born, f: { planRevision: [revision, null] } });
    for (const proposal of rowsOf('workoutProposal')) {
      if (!isAlive(proposal) || valueOf(proposal, 'sessionId') !== after.id || stateOf(proposal) !== 'pending') continue;
      append({ t: 'workoutProposal', id: proposal.id, born: proposal.born, f: { state: ['superseded', null], settledAt: [ctx.serverNow, null] } });
    }
  },

  routine(ctx, record, { current, rowsOf, append }) {
    const { after } = record;
    if (died(record)) {
      for (const proposal of rowsOf('proposal')) {
        if (isAlive(proposal) && valueOf(proposal, 'routineId') === after.id) append({ t: 'proposal', id: proposal.id, born: proposal.born, life: ['dead', null] });
      }
      for (const session of rowsOf('session')) {
        if (isAlive(session) && valueOf(session, 'routineId') === after.id) append({ t: 'session', id: session.id, born: session.born, f: { routineId: [null, null] } });
      }
      return;
    }
    if (!isAlive(after)) return;
    if (blankNamed(record, 'name')) throw new Refusal('invalid');
    const isNew = created(record);
    const moved = !isNew && (changed(record, 'name') || changed(record, 'entries'));
    if (isNew || changed(record, 'entries')) {
      const entries = valueOf(after, 'entries');
      if (!Array.isArray(entries) || entries.length === 0 || entries.some((entry) => entry.sets !== undefined && entry.sets.length === 0)) throw new Refusal('invalid');
      if (entries.some((entry) => !exerciseKnown(ctx, entry.exerciseId, current))) throw new Refusal('unknown-exercise');
      const before = isNew ? [] : valueOf(record.original, 'entries') ?? [];
      checkLoadBound({ before, after: entries });
      checkLoadFloor(ctx, { before, after: entries, current });
    }
    if (isNew && valueOf(after, 'createdDoor') === 'ask') {
      if (current('routineCreation', after.id)) throw new Refusal('invalid');
      const snapshot = { id: after.id, name: valueOf(after, 'name'), position: valueOf(after, 'position') ?? 0,
        entries: valueOf(after, 'entries').map((entry, i) => ({ ...entry, position: i + 1 })), revision: 1 };
      append({ t: 'routineCreation', id: after.id, f: { snapshot: [snapshot, null] } });
    }
    if (!moved) return;
    for (const proposal of rowsOf('proposal')) {
      if (!isAlive(proposal) || valueOf(proposal, 'routineId') !== after.id || stateOf(proposal) !== 'pending') continue;
      append({ t: 'proposal', id: proposal.id, born: proposal.born, f: { state: ['superseded', null], settledAt: [ctx.serverNow, null] } });
    }
  },

  exercise(ctx, record, { append }) {
    const { after } = record;
    if (died(record)) throw new Refusal('invalid');
    if (created(record) && !isSet(valueOf(after, 'stepKg'))) throw new Refusal('invalid');
    if (blankNamed(record, 'name')) throw new Refusal('invalid');
    if (changed(record, 'name')) {
      const aliases = renamed(valueOf(after, 'aliases'), valueOf(record.original, 'name'), valueOf(after, 'name'));
      append({ t: 'exercise', id: after.id, born: after.born, f: { aliases: [aliases, null] } });
    }
  },

  // A seed's line carries its name and equipment; a custom movement's carries only equipment, its name lives on the exercise.
  exerciseName(ctx, record, { rowsOf, append }) {
    const { after } = record;
    const seed = ownValue(ctx.productState.seeds, after.id);
    if (!seed) {
      const custom = rowsOf('exercise').find((row) => row.id === after.id && isAlive(row));
      if (!custom || Object.hasOwn(after.f ?? {}, 'name')) throw new Refusal('invalid');
      return;
    }
    if (blankNamed(record, 'name')) throw new Refusal('invalid');
    const before = valueOf(record.original, 'name') ?? seed.name;
    const now = valueOf(after, 'name') ?? seed.name;
    if (before === now) return;
    append({ t: 'exerciseName', id: after.id, f: { aliases: [renamed(valueOf(after, 'aliases'), before, now), null] } });
  },

  weighin(ctx, record) {
    if (isAlive(record.after) && record.after.id > utcDay(ctx.serverNow + DAY_MS)) throw new Refusal('bad-instant');
  },

  note(ctx, record, { append }) {
    if (blankNamed(record, 'title')) throw new Refusal('invalid');
    if (created(record) || changed(record, 'title') || changed(record, 'body')) {
      append({ t: 'note', id: record.after.id, born: record.after.born, f: { updatedAt: [ctx.serverNow, null] } });
    }
  },

  // A conversation (gym Coach §9.1): its death kills its messages and unlinks the proposals of both kinds naming it.
  thread(ctx, record, { rowsOf, append }) {
    if (created(record) && !isSet(valueOf(record.after, 'title'))) throw new Refusal('invalid');
    if (!died(record)) return;
    for (const message of rowsOf('message')) {
      if (isAlive(message) && valueOf(message, 'threadId') === record.after.id) append({ t: 'message', id: message.id, born: message.born, life: ['dead', null] });
    }
    for (const proposal of [...rowsOf('proposal'), ...rowsOf('workoutProposal')]) {
      if (isAlive(proposal) && valueOf(proposal, 'threadId') === record.after.id) append({ t: proposal.t, id: proposal.id, born: proposal.born, f: { threadId: [null, null] } });
    }
  },

  // A lifter message carries its text alone, within MAX_QUESTION_BYTES; a Coach message names its writer, and its calls
  // and receipt take their shapes. Once the writer has ended its turn, its state, text, receipt and calls are final (§9.1).
  message(ctx, record) {
    const { after } = record;
    if (!isAlive(after)) return;
    // A register is final for whatever is sent otherwise than it stands, also a state whose rank the join would pass over.
    const sent = Object.entries(sentRegisters(ctx, after));
    const written = Object.fromEntries(sent.filter(([field, register]) => !sameJson(register, record.original?.f?.[field] ?? null)));
    if (created(record) && (!isSet(valueOf(after, 'role')) || !isSet(valueOf(after, 'at')))) throw new Refusal('invalid');
    if (valueOf(after, 'role') === 'lifter') {
      if (COACH_REGISTERS.some((field) => Object.hasOwn(written, field))) throw new Refusal('invalid');
      if (lengthIn('bytes', valueOf(after, 'text') ?? '') > MAX_QUESTION_BYTES) throw new Refusal('invalid');
    } else if (created(record) && !isSet(valueOf(after, 'replica'))) throw new Refusal('invalid');
    const values = Object.fromEntries(Object.entries(written).map(([field, [value]]) => [field, value]));
    if (!conforms(COACH_MESSAGE_SHAPES, values)) throw new Refusal('invalid');
    const ended = record.original !== undefined && isAlive(record.original) && WRITER_TERMINAL.includes(valueOf(record.original, 'state'));
    if (ended && FINAL_REGISTERS.some((field) => Object.hasOwn(written, field))) throw new Refusal('message-final');
  },

  proposal(ctx, record, { current, rowsOf, append, futureProposals }) {
    const { after } = record;
    if (!created(record)) return;
    if (ctx.origin === 'replica') {
      const empty = (field) => (valueOf(after, field) ?? '') === '';
      if (valueOf(after, 'door') !== 'ask' || !empty('connection') || !empty('agent')) throw new Refusal('invalid');
    }
    const routineId = valueOf(after, 'routineId');
    const routine = current('routine', routineId);
    if (routine === undefined || !isAlive(routine)) throw new Refusal('unknown-record');
    if (ctx.origin === 'replica') {
      for (const field of ['entries', 'name']) {
        if (!ctx.guards.some((guard) => guard.t === 'routine' && guard.id === routineId && guard.field === field
          && guard.stamp === (routine.f?.[field]?.[1] ?? null))) throw new Refusal('invalid');
      }
    }
    const changes = valueOf(after, 'changes');
    const proposed = documentOf(changes);
    const removing = valueOf(after, 'intent') === 'remove';
    if ((removing ? proposed.length !== 0 : proposed.length === 0 || proposed.length > 50
      || /^\s*$/.test(valueOf(after, 'proposedName') ?? '') || proposed.some((entry) => entry.sets !== undefined && entry.sets.length === 0))
      || !sameJson(changes, proposalChanges(valueOf(routine, 'entries'), proposed))) throw new Refusal('invalid');
    if (proposed.some((entry) => !exerciseKnown(ctx, entry.exerciseId, current))) throw new Refusal('unknown-exercise');
    checkLoadBound({ before: valueOf(routine, 'entries'), after: proposed });
    checkLoadFloor(ctx, { before: valueOf(routine, 'entries'), after: proposed, current });
    const name = valueOf(routine, 'name');
    const count = changeCountOf(valueOf(routine, 'entries'), changes) + (name === valueOf(after, 'proposedName') ? 0 : 1);
    append({ t: 'proposal', id: after.id, born: after.born, f: {
      baseRevision: [valueOf(routine, 'revision'), null], baseName: [name, null], changeCount: [count, null],
    } });
    for (const other of rowsOf('proposal')) {
      if (other.id === after.id || futureProposals.has(other.id) || !isAlive(other) || stateOf(other) !== 'pending' || valueOf(other, 'routineId') !== routineId) continue;
      if (valueOf(other, 'door') !== valueOf(after, 'door') || (valueOf(other, 'connection') ?? '') !== (valueOf(after, 'connection') ?? '')) continue;
      append({ t: 'proposal', id: other.id, born: other.born, f: { state: ['superseded', null], supersededBy: [after.id, null], settledAt: [ctx.serverNow, null] } });
    }
  },

  // A change to the open workout's plan an agent proposes (gym Coach §5 G-4): the whole plan, diffed against
  // the plan as it stands and held to the rules a lifter's own plan write is.
  workoutProposal(ctx, record, { current, rowsOf, append, futureProposals }) {
    const { after } = record;
    if (!created(record)) return;
    const sessionId = valueOf(after, 'sessionId');
    const session = current('session', sessionId);
    if (ctx.origin === 'replica') {
      const empty = (field) => (valueOf(after, field) ?? '') === '';
      if (valueOf(after, 'door') !== 'ask' || !empty('connection') || !empty('agent')) throw new Refusal('invalid');
      if (!ctx.guards.some((guard) => guard.t === 'session' && guard.id === sessionId && guard.field === 'plan'
        && guard.stamp === (session?.f?.plan?.[1] ?? null))) throw new Refusal('invalid');
    }
    if (session === undefined || !isAlive(session)) throw new Refusal('unknown-record');
    const plan = valueOf(session, 'plan');
    if (!isSet(plan)) throw new Refusal('invalid');
    if (isClosed({ ...ctx, rowsOf }, session)) throw new Refusal('session-finished');
    const base = plan.entries ?? [];
    const changes = valueOf(after, 'changes');
    const proposed = documentOf(changes);
    if (proposed.length > 50 || !sameJson(changes, proposalChanges(base, proposed))) throw new Refusal('invalid');
    checkPlanShape(ctx, { before: base, after: proposed, current });
    checkLoggedKept({ before: base, after: proposed, sessionId, rowsOf });
    checkLoadBound({ before: base, after: proposed });
    checkLoadFloor(ctx, { before: base, after: proposed, current });
    append({ t: 'workoutProposal', id: after.id, born: after.born, f: {
      baseRevision: [valueOf(session, 'planRevision') ?? 1, null], changeCount: [changeCountOf(base, changes), null],
    } });
    for (const other of rowsOf('workoutProposal')) {
      if (other.id === after.id || futureProposals.has(other.id) || !isAlive(other) || stateOf(other) !== 'pending' || valueOf(other, 'sessionId') !== sessionId) continue;
      if (valueOf(other, 'door') !== valueOf(after, 'door') || (valueOf(other, 'connection') ?? '') !== (valueOf(after, 'connection') ?? '')) continue;
      append({ t: 'workoutProposal', id: other.id, born: other.born, f: { state: ['superseded', null], supersededBy: [after.id, null], settledAt: [ctx.serverNow, null] } });
    }
  },
};
